//! Tauri commands called by the UI.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use vp_core::settings::Settings;
use vp_db::{Db, MediaBrief, NewSource, SourceRow};
use vp_query::{FieldRegistry, QueryError, ast::Span};

use crate::AppState;
use crate::error::{CmdError, CmdResult};
use crate::recent;
use crate::workspace::{BundleSummary, ViewSort, Workspace, now_ms};

fn workspace(state: &AppState) -> CmdResult<Arc<Workspace>> {
    state.workspace.read().unwrap().clone().ok_or_else(|| CmdError::new("no_bundle", "no bundle is open"))
}

pub(crate) async fn blocking<T: Send + 'static>(f: impl FnOnce() -> CmdResult<T> + Send + 'static) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| CmdError::new("internal", e))?
}

// ---------------------------------------------------------------- bundles

/// Closes a workspace: stops its background work, writes what is buffered, and waits
/// (briefly) for other holders to let go so its files are closed. Returns false if
/// something still holds it after the wait.
fn retire(ws: Arc<Workspace>) -> bool {
    ws.closed.store(true, Ordering::Relaxed);
    for cancel in ws.scans.lock().unwrap().values() {
        cancel.store(true, Ordering::Relaxed);
    }
    for cancel in ws.converts.lock().unwrap().values() {
        cancel.store(true, Ordering::Relaxed);
    }
    crate::shard_props::flush_all(&ws);
    ws.flush();
    for _ in 0..100 {
        if Arc::strong_count(&ws) == 1 {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

pub(crate) fn install(app: &AppHandle, state: &AppState, ws: Workspace) -> CmdResult<BundleSummary> {
    let summary = ws.summary();
    let ws = Arc::new(ws);
    ws.start_background(state.drivers.clone());
    if ws.autosave() {
        crate::video::spawn_probe_backfill(app, ws.clone());
        crate::shard_props::start(ws.clone());
        crate::mirror::start(app, ws.clone());
        crate::watch::sync(app, &ws);
    }
    let old = state.workspace.write().unwrap().replace(ws);
    // Extra windows belong to the previous bundle.
    crate::windows::close_secondary(app);
    if let Some(old) = old {
        std::thread::spawn(move || retire(old));
    }
    recent::push(app, &summary.path);
    if let Some(ws) = state.workspace.read().unwrap().clone()
        && ws.autosave()
        && ws.settings.read().unwrap().scan.rescan_on_open
    {
        rescan_all(app, ws);
    }
    Ok(summary)
}

/// Scans every enabled, connected source (`scan.rescan_on_open`): sources on different
/// storage devices side by side, those sharing one (a disk, a server) one after another so
/// they do not compete for it.
fn rescan_all(app: &AppHandle, ws: Arc<Workspace>) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let offline = ws.offline_sources();
        let sources = ws.read_db.lock().unwrap().sources().unwrap_or_default();
        let mut groups: Vec<(String, Vec<SourceRow>)> = Vec::new();
        for source in sources.into_iter().filter(|s| s.enabled && !offline.contains(&s.id)) {
            let key = storage_key(&ws, &source);
            match groups.iter_mut().find(|(k, _)| *k == key) {
                Some((_, list)) => list.push(source),
                None => groups.push((key, vec![source])),
            }
        }
        std::thread::scope(|sc| {
            for (_, list) in groups {
                let (app, ws) = (&app, &ws);
                sc.spawn(move || {
                    for source in list {
                        if ws.closed.load(Ordering::Relaxed) {
                            return;
                        }
                        let _ = scan_now(app, ws.clone(), source);
                    }
                });
            }
        });
    });
}

/// Which storage a source lives on: the device of a local folder, the server of a share.
fn storage_key(ws: &Workspace, source: &SourceRow) -> String {
    if source.driver == "smb" {
        let host = source.config.get("host").and_then(|h| h.as_str()).unwrap_or_default();
        return format!("smb:{}", host.trim().to_lowercase());
    }
    let path = if source.driver == crate::workspace::BUNDLE_DRIVER {
        Some(ws.bundle.root.clone())
    } else if source.driver == crate::shards::DRIVER {
        ws.shard_root(source).ok()
    } else if source.driver == "local" {
        Some(PathBuf::from(&source.root))
    } else {
        None
    };
    match path {
        Some(p) => device_of(&p).unwrap_or_else(|| format!("path:{}", p.display())),
        None => format!("source:{}", source.id),
    }
}

#[cfg(unix)]
fn device_of(path: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| format!("dev:{}", m.dev()))
}

#[cfg(windows)]
fn device_of(path: &Path) -> Option<String> {
    // The drive or share the path is on.
    match path.components().next()? {
        std::path::Component::Prefix(p) => Some(format!("dev:{}", p.as_os_str().to_string_lossy().to_lowercase())),
        _ => None,
    }
}

#[tauri::command]
pub async fn create_bundle(app: AppHandle, path: String, name: String) -> CmdResult<BundleSummary> {
    let mut path = PathBuf::from(path);
    if path.extension().is_none_or(|e| e != vp_bundle::EXTENSION) {
        path.set_extension(vp_bundle::EXTENSION);
    }
    let ws = blocking(move || Workspace::create(&path, &name)).await?;
    install(&app, &app.state::<AppState>(), ws)
}

/// A bundle given as an archive is extracted next to it first; returns the folder to open.
fn resolve_bundle_path(path: &str) -> CmdResult<PathBuf> {
    let p = PathBuf::from(path);
    if p.is_file() { crate::archive::extract_bundle(&p) } else { Ok(p) }
}

/// Opens a bundle folder or archive. Fails with `bundle_too_new` for a bundle newer than
/// this build unless `allow_newer` (then autosave is off), and with `locked` for a locked
/// bundle (see `unlock_bundle`). Error details carry the folder actually used.
#[tauri::command]
pub async fn open_bundle(app: AppHandle, path: String, allow_newer: bool) -> CmdResult<BundleSummary> {
    let ws = blocking(move || {
        let dir = resolve_bundle_path(&path)?;
        Workspace::open(&dir, allow_newer).map_err(|e| e.with_path(&dir))
    })
    .await?;
    install(&app, &app.state::<AppState>(), ws)
}

/// Opens a locked bundle with its password (and key file, if it was locked with one).
/// With `remember`, the password is kept on this device for the next time (`vault.rs`).
#[tauri::command]
pub async fn unlock_bundle(
    app: AppHandle,
    path: String,
    password: String,
    keyfile: Option<String>,
    allow_newer: bool,
    remember: Option<bool>,
) -> CmdResult<BundleSummary> {
    let handle = app.clone();
    let ws = blocking(move || {
        let kf = keyfile.as_deref().filter(|k| !k.is_empty()).map(std::fs::read).transpose()?;
        let dir = PathBuf::from(path);
        let ws = Workspace::open_locked(&dir, allow_newer, &password, kf.as_deref())?;
        if remember == Some(true) {
            let name = ws.name.read().unwrap().clone();
            if let Err(e) = crate::vault::remember(&handle, &ws.bundle.info.id, &name, &dir, &password, keyfile.as_deref()) {
                crate::applog::warn("vault", format!("remembering the bundle password failed: {}", e.message));
            }
        }
        Ok(ws)
    })
    .await?;
    install(&app, &app.state::<AppState>(), ws)
}

#[tauri::command]
pub async fn close_bundle(app: AppHandle) {
    crate::windows::close_secondary(&app);
    let ws = app.state::<AppState>().workspace.write().unwrap().take();
    if let Some(ws) = ws {
        let _ = tauri::async_runtime::spawn_blocking(move || retire(ws)).await;
    }
}

/// Encrypts the open bundle with a password (and optional key file), then reopens it.
#[tauri::command]
pub async fn set_lock(app: AppHandle, password: String, keyfile: Option<String>) -> CmdResult<BundleSummary> {
    let state = app.state::<AppState>();
    let ws = workspace(&state)?;
    let root = ws.bundle.root.clone();
    let (ws, key) = blocking(move || {
        let kf = keyfile.filter(|k| !k.is_empty()).map(std::fs::read).transpose()?;
        let key = ws.enable_lock(&password, kf.as_deref())?;
        Ok((ws, key))
    })
    .await?;
    state.workspace.write().unwrap().take();
    let next = blocking(move || {
        if !retire(ws) {
            return Err(CmdError::new("busy", "the bundle is still in use; plaintext files were kept"));
        }
        crate::workspace::remove_files(&root, true)?;
        Workspace::open_with_key(&root, key)
    })
    .await?;
    install(&app, &state, next)
}

/// Removes encryption from the open (locked) bundle, then reopens it.
#[tauri::command]
pub async fn remove_lock(app: AppHandle) -> CmdResult<BundleSummary> {
    let state = app.state::<AppState>();
    let ws = workspace(&state)?;
    let root = ws.bundle.root.clone();
    let ws = blocking(move || {
        ws.disable_lock()?;
        Ok(ws)
    })
    .await?;
    state.workspace.write().unwrap().take();
    let next = blocking(move || {
        if !retire(ws) {
            return Err(CmdError::new("busy", "the bundle is still in use; encrypted files were kept"));
        }
        crate::workspace::remove_files(&root, false)?;
        Workspace::open(&root, false)
    })
    .await?;
    install(&app, &state, next)
}

/// Saves a bundle opened in manual-save mode. Does nothing in autosave mode.
#[tauri::command]
pub async fn save_bundle(app: AppHandle) -> CmdResult<()> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || ws.save()).await
}

/// Renames the open bundle.
#[tauri::command]
pub async fn rename_bundle(app: AppHandle, name: String) -> CmdResult<BundleSummary> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || {
        ws.rename(&name)?;
        Ok(ws.summary())
    })
    .await
}

#[tauri::command]
pub fn current_bundle(state: State<'_, AppState>) -> Option<BundleSummary> {
    state.workspace.read().unwrap().as_ref().map(|w| w.summary())
}

#[derive(Serialize)]
pub struct RecentBundle {
    pub path: String,
    /// Whether the bundle folder (or archive) is still there.
    pub exists: bool,
    /// Locked bundles (folders only): its id, whether a key file is needed too.
    pub locked: bool,
    pub id: String,
    pub requires_keyfile: bool,
}

/// Recently opened bundles, newest first. Existence is checked off the UI thread because
/// a path on a disconnected drive can take a while to answer.
#[tauri::command]
pub async fn recent_bundles(app: AppHandle) -> Vec<RecentBundle> {
    tauri::async_runtime::spawn_blocking(move || {
        recent::list(&app)
            .into_iter()
            .map(|path| {
                let info = vp_bundle::Bundle::read_info(Path::new(&path)).ok();
                let lock = info.as_ref().and_then(|i| i.lock.as_ref());
                RecentBundle {
                    exists: Path::new(&path).exists(),
                    locked: lock.is_some(),
                    id: info.as_ref().map(|i| i.id.clone()).unwrap_or_default(),
                    requires_keyfile: lock.is_some_and(|l| l.requires_keyfile),
                    path,
                }
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub fn forget_recent_bundle(app: AppHandle, path: String) {
    recent::remove(&app, &path);
}

/// Where a bundle was last browsed on this device (opaque UI state).
#[tauri::command]
pub fn last_view(app: AppHandle, path: String) -> Option<serde_json::Value> {
    recent::last_view(&app, &path)
}

#[tauri::command]
pub fn save_last_view(app: AppHandle, path: String, view: serde_json::Value) {
    recent::save_last_view(&app, &path, view);
}

// ---------------------------------------------------------------- settings

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> CmdResult<Settings> {
    Ok(workspace(&state)?.settings.read().unwrap().clone())
}

#[tauri::command]
pub fn save_settings(app: AppHandle, state: State<'_, AppState>, settings: Settings) -> CmdResult<()> {
    let ws = workspace(&state)?;
    ws.save_settings(settings)?;
    // Watching may have been switched on or off.
    crate::watch::sync(&app, &ws);
    Ok(())
}

#[tauri::command]
pub fn get_app_settings(app: AppHandle) -> vp_core::settings::AppSettings {
    recent::app_settings(&app)
}

#[tauri::command]
pub fn save_app_settings(app: AppHandle, mut settings: vp_core::settings::AppSettings) -> CmdResult<()> {
    // Volume and mute are live state owned by `audio`; a settings dialog opened earlier must
    // not roll them back.
    let live = crate::audio::current();
    settings.audio.volume = live.volume;
    settings.audio.muted = live.muted;
    let old_shortcut = recent::app_settings(&app).privacy.restore_shortcut;
    recent::save_app_settings(&app, &settings)?;
    if old_shortcut != settings.privacy.restore_shortcut {
        crate::windows::register_shortcut(&app, &settings.privacy.restore_shortcut);
    }
    let _ = app.emit("app-settings", ());
    Ok(())
}

// ---------------------------------------------------------------- sources

#[tauri::command]
pub async fn list_sources(app: AppHandle) -> CmdResult<Vec<SourceRow>> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.read_db.lock().unwrap().sources()?)).await
}

#[tauri::command]
pub async fn add_local_source(app: AppHandle, path: String) -> CmdResult<SourceRow> {
    let state = app.state::<AppState>();
    let ws = workspace(&state)?;
    let folder = PathBuf::from(&path);
    if !folder.is_dir() {
        return Err(CmdError::new("not_found", format!("'{path}' is not a folder")));
    }
    let (driver, root) = ws.source_root_for(&folder);
    let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.clone());
    let id = ws.write_db.lock().unwrap().add_source(&NewSource { name, driver, config: serde_json::json!({}), root })?;
    let source = ws.read_db.lock().unwrap().source(id)?.ok_or_else(|| CmdError::new("not_found", "source"))?;
    start_scan(&app, ws, source.clone());
    Ok(source)
}

/// Removes a source. For a shard, `delete_data` also deletes the shard folder itself.
#[tauri::command]
pub async fn remove_source(app: AppHandle, id: i64, delete_data: Option<bool>) -> CmdResult<()> {
    let ws = workspace(&app.state::<AppState>())?;
    let (app2, ws2) = (app.clone(), ws.clone());
    blocking(move || {
        if let Some(cancel) = ws.scans.lock().unwrap().get(&id) {
            cancel.store(true, Ordering::Relaxed);
        }
        let source = ws.read_db.lock().unwrap().source(id)?.ok_or_else(|| CmdError::new("not_found", "source"))?;
        let shard_root = (source.driver == crate::shards::DRIVER).then(|| ws.shard_root(&source)).transpose()?;
        ws.write_db.lock().unwrap().remove_source(id)?;
        ws.view_sorts.write().unwrap().retain(|k, _| k.0 != id);
        ws.shard_keys.lock().unwrap().remove(&id);
        ws.close_shard(id)?;
        if let Some(root) = shard_root.filter(|_| delete_data == Some(true))
            && vp_shard::Shard::read_info(&root).is_ok()
        {
            std::fs::remove_dir_all(&root)?;
        }
        crate::watch::sync(&app2, &ws2);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn scan_source(app: AppHandle, id: i64) -> CmdResult<()> {
    let ws = workspace(&app.state::<AppState>())?;
    let ws2 = ws.clone();
    let source = blocking(move || ws2.read_db.lock().unwrap().source(id)?.ok_or_else(|| CmdError::new("not_found", "source"))).await?;
    start_scan(&app, ws, source);
    Ok(())
}

#[tauri::command]
pub fn cancel_scan(state: State<'_, AppState>, id: i64) -> CmdResult<()> {
    if let Some(c) = workspace(&state)?.scans.lock().unwrap().get(&id) {
        c.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[derive(Clone, Serialize)]
struct ScanEvent {
    #[serde(flatten)]
    progress: vp_scan::ScanProgress,
    done: bool,
    error: Option<String>,
}

pub(crate) fn start_scan(app: &AppHandle, ws: Arc<Workspace>, source: SourceRow) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _ = scan_now(&app, ws, source);
    });
}

/// Scans a source on this thread and returns when done (or at once if a scan of it is
/// already running; a watched change being looked at is waited for instead).
pub(crate) fn scan_now(app: &AppHandle, ws: Arc<Workspace>, source: SourceRow) -> Result<vp_scan::ScanProgress, String> {
    scan_with(app, ws, source, None)
}

/// Looks at only `scopes` of a source (a watched change): no progress task, one event
/// when done. Fails with "busy" while a scan of the source runs (try again later).
pub(crate) fn scan_scoped(
    app: &AppHandle,
    ws: Arc<Workspace>,
    source: SourceRow,
    scopes: Vec<vp_scan::Scope>,
) -> Result<vp_scan::ScanProgress, String> {
    scan_with(app, ws, source, Some(scopes))
}

/// The scan settings that decide which files a scan records.
fn scan_kinds(s: &vp_core::settings::ScanSettings) -> String {
    format!("{:?}|{:?}|{}|{}", s.image_extensions, s.video_extensions, s.skip_hidden, s.include_nonmedia)
}

fn scan_with(
    app: &AppHandle,
    ws: Arc<Workspace>,
    source: SourceRow,
    scopes: Option<Vec<vp_scan::Scope>>,
) -> Result<vp_scan::ScanProgress, String> {
    let partial = scopes.is_some();
    let cancel = Arc::new(AtomicBool::new(false));
    let waited = std::time::Instant::now();
    loop {
        let mut scans = ws.scans.lock().unwrap();
        if !scans.contains_key(&source.id) {
            scans.insert(source.id, cancel.clone());
            if partial {
                ws.partial_scans.lock().unwrap().insert(source.id);
            }
            break;
        }
        // A watched change takes moments: a full scan waits for it.
        let behind_partial = ws.partial_scans.lock().unwrap().contains(&source.id);
        if partial || !behind_partial || waited.elapsed() > std::time::Duration::from_secs(60) {
            return Err(if partial { "busy".into() } else { "already scanning".into() });
        }
        drop(scans);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let registry = app.state::<AppState>().drivers.clone();
    let mut settings = ws.settings.read().unwrap().scan.clone();
    // The file browser of the Pro editor lists every file.
    settings.include_nonmedia |= crate::recent::cached_app_settings().pro.enabled;
    let task = (!partial).then(|| {
        crate::tasks::begin_with_cancel("scan", &source.name, crate::tasks::Unit::Items, None, Some(cancel.clone()))
    });
    let interval = std::time::Duration::from_millis(crate::recent::cached_app_settings().progress.emit_interval_ms);
    let mut last = std::time::Instant::now() - interval;
    let mut emit = |progress: &vp_scan::ScanProgress, done: bool, error: Option<String>| {
        if let Some(task) = &task {
            task.set(progress.files, None);
            task.detail(if progress.current.is_empty() { "/".to_string() } else { progress.current.clone() });
        }
        // Scans report every folder; the UI only needs a few updates per second. A watched
        // change says only when it is done.
        if done || (!partial && last.elapsed() >= interval) {
            last = std::time::Instant::now();
            let _ = app.emit("scan-progress", ScanEvent { progress: progress.clone(), done, error });
        }
    };
    let started_s = now_ms() / 1000;
    let mut asked_media_store = false;
    let result = ws.driver(&registry, &source).map_err(|e| e.message).and_then(|driver| {
        // A shard another instance writes to is open read-only here: catch up first.
        let shard = ws.shards.lock().unwrap().get(&source.id).cloned();
        if let Some(s) = shard {
            s.refresh().map_err(|e| e.to_string())?;
        }
        // Android keeps no birth times; the media store knows when files arrived. Only
        // files added since the last complete scan asked can be new to the library.
        let added_times = if source.driver == "local" {
            let since = ws.media_added_since.lock().unwrap().get(&source.id).filter(|(_, k)| *k == scan_kinds(&settings)).map(|(t, _)| *t);
            let root = driver.local_path("");
            asked_media_store = root.is_some();
            root.and_then(|root| crate::platform::media_added(&root, since))
        } else {
            None
        };
        let scanner = vp_scan::Scanner {
            db: &ws.write_db,
            driver: driver.as_ref(),
            settings: &settings,
            source_id: source.id,
            // A shard is a container: everything put into it is listed.
            include_nonmedia: settings.include_nonmedia || source.driver == crate::shards::DRIVER,
            now_ms: now_ms(),
            cancel: &cancel,
            added_times: added_times.as_ref(),
        };
        let run = |p: &mut dyn FnMut(&vp_scan::ScanProgress)| match &scopes {
            Some(s) => scanner.run_scoped(s, p),
            None => scanner.run(p),
        };
        run(&mut |p| emit(p, false, None)).map_err(|e| e.to_string())
    });
    let empty = vp_scan::ScanProgress { source_id: source.id, partial, ..Default::default() };
    match &result {
        Ok(p) => emit(p, true, None),
        Err(e) => emit(&empty, true, Some(e.clone())),
    }
    if let Some(task) = task {
        match &result {
            Ok(_) => task.finish(),
            Err(_) if cancel.load(Ordering::Relaxed) => task.cancelled(),
            Err(e) => task.fail(e.clone()),
        }
    }
    ws.scans.lock().unwrap().remove(&source.id);
    ws.partial_scans.lock().unwrap().remove(&source.id);
    let Ok(p) = &result else { return result };
    if asked_media_store && !partial && p.errors.is_empty() {
        // A minute of overlap: the media store counts in seconds and may lag the file.
        ws.media_added_since.lock().unwrap().insert(source.id, (started_s - 60, scan_kinds(&settings)));
    }
    if p.any_new_content() {
        ws.content_changed();
    }
    if !ws.autosave() {
        return result;
    }
    if !partial {
        match crate::shard_props::import(&ws, &source) {
            Ok(0) => {}
            // Faces and people may have come along.
            Ok(_) => crate::ml::notify(app),
            Err(e) => crate::applog::warn("props", format!("could not take in properties of '{}': {}", source.name, e.message)),
        }
    }
    if p.any_change() {
        crate::mirror::scanned(app, &ws, source.id);
    }
    // Backfills only when something is new to them or they have not caught up yet: after
    // a scan that changed nothing they would only look and find nothing.
    if !ws.settled(&ws.probe_settled) {
        crate::video::spawn_probe_backfill(app, ws.clone());
    }
    if settings.thumbnails_after_scan && !ws.settled(&ws.thumbs_settled) {
        crate::thumbs::spawn_backfill(app.clone(), ws.clone());
    }
    if crate::recent::cached_app_settings().ml.auto_analyze && !ws.settled(&ws.ml_settled) {
        crate::ml::start(app, ws.clone());
    }
    if !partial {
        crate::watch::sync(app, &ws);
    }
    result
}

// ---------------------------------------------------------------- search

#[derive(Serialize)]
pub struct SearchResult {
    pub ids: Vec<i64>,
    pub elapsed_ms: f64,
    pub sections: vp_db::Sections,
    /// The query text sorts by itself (so a folder's sort was only a tie-breaker).
    pub query_sorted: bool,
}

/// `sort asc(field)` / `sort desc(field)` as a parsed sort key.
fn view_sort_key(s: &ViewSort, reg: &vp_query::FieldRegistry) -> CmdResult<Vec<vp_query::Sort>> {
    let text = format!("{}({})", if s.desc { "sort desc" } else { "sort asc" }, s.field);
    Ok(vp_query::parse_query(&text, reg)?.sorts)
}

/// Runs a query. Empty text lists everything. `tz_offset_minutes` is the local offset
/// from UTC (JavaScript's `-getTimezoneOffset()`); query error spans are UTF-16 offsets.
#[tauri::command]
pub async fn search(
    app: AppHandle,
    query: String,
    source_id: Option<i64>,
    folder: Option<String>,
    recursive: Option<bool>,
    tz_offset_minutes: i32,
    sort: Option<ViewSort>,
    sort_over: Option<bool>,
) -> CmdResult<SearchResult> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || {
        let started = std::time::Instant::now();
        // Before taking the database lock: `offline_sources` takes it too.
        let offline = ws.offline_sources();
        let db = ws.read_db.lock().unwrap();
        let reg = db.field_registry()?;
        let replicas = db.replica_folders()?;
        let mut q = if query.trim().is_empty() {
            vp_query::Query::default()
        } else {
            vp_query::parse_query(&query, &reg).map_err(|e| utf16_error(e, &query))?
        };
        let query_sorted = !q.sorts.is_empty();
        // The folder's sort is what the listing is in, unless the query sorts by itself; it
        // goes over the query's own sort only when chosen while that query was shown.
        // A field that no longer exists is skipped.
        let view = sort.and_then(|s| view_sort_key(&s, &reg).ok());
        if !query_sorted {
            let default_sort = ws.settings.read().unwrap().grid.default_sort.clone();
            // An invalid default (e.g. naming a deleted field) just falls back to scan order.
            if let Ok(d) = vp_query::parse_query(&default_sort, &reg) {
                q.sorts = d.sorts;
            }
        }
        if let Some(v) = view
            && (!query_sorted || sort_over == Some(true))
        {
            // Last is most significant; the rest stay as tie-breakers.
            q.sorts.extend(v);
        }
        let scope =
            vp_db::Scope { source_id, folder, recursive: recursive.unwrap_or(false), exclude_sources: offline, exclude_folders: replicas };
        let ctx = vp_query::CompileContext { half_ratings: half_ratings(), ..Db::compile_context(now_ms(), tz_offset_minutes) };
        let (ids, sections) = db.search_sections(&q, &reg, &ctx, &scope)?;
        Ok(SearchResult { ids, elapsed_ms: started.elapsed().as_secs_f64() * 1000.0, sections, query_sorted })
    })
    .await
}

/// One folder's own sort, as the frontend sees it (`source_id` none: the "all media" view).
#[derive(Serialize)]
pub struct ViewSortEntry {
    pub source_id: Option<i64>,
    pub folder: String,
    #[serde(flatten)]
    pub sort: ViewSort,
}

/// Every folder's own sort, from memory (read when the bundle opened).
#[tauri::command]
pub fn view_sorts(state: State<'_, AppState>) -> CmdResult<Vec<ViewSortEntry>> {
    let ws = workspace(&state)?;
    let map = ws.view_sorts.read().unwrap();
    Ok(map
        .iter()
        .map(|((src, folder), sort)| ViewSortEntry { source_id: (*src != 0).then_some(*src), folder: folder.clone(), sort: sort.clone() })
        .collect())
}

/// Sets (or with `None` forgets, so it follows the folder above) one folder's own sort.
/// Memory and that one row of the library change together.
#[tauri::command]
pub async fn set_view_sort(app: AppHandle, source_id: Option<i64>, folder: String, sort: Option<ViewSort>) -> CmdResult<()> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || {
        let key = (source_id.unwrap_or(0), folder.trim_matches('/').to_string());
        if let Some(s) = &sort {
            let reg = ws.read_db.lock().unwrap().field_registry()?;
            view_sort_key(s, &reg)?;
        }
        if ws.view_sorts.read().unwrap().get(&key) == sort.as_ref() {
            return Ok(());
        }
        ws.write_db.lock().unwrap().set_view_sort(key.0, &key.1, sort.as_ref().map(|s| (s.field.as_str(), s.desc)))?;
        let mut map = ws.view_sorts.write().unwrap();
        match sort {
            Some(s) => map.insert(key, s),
            None => map.remove(&key),
        };
        Ok(())
    })
    .await
}

fn utf16_error(mut e: QueryError, src: &str) -> QueryError {
    e.span = e.span.to_utf16(src);
    e
}

/// Sources whose storage is not connected (see [`Workspace::offline_sources`]).
#[tauri::command]
pub async fn offline_sources(app: AppHandle) -> CmdResult<Vec<i64>> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.offline_sources())).await
}

/// Checks that the files of `ids` still exist (after one failed to load). Items whose file
/// is gone are marked missing, so searches leave them out until a scan finds them again.
/// Returns the ids found missing.
#[tauri::command]
pub async fn check_media(app: AppHandle, ids: Vec<i64>) -> CmdResult<Vec<i64>> {
    let ws = workspace(&app.state::<AppState>())?;
    let registry = app.state::<AppState>().drivers.clone();
    blocking(move || {
        let offline = ws.offline_sources();
        let mut gone = Vec::new();
        for id in ids {
            let Some(loc) = ws.read_db.lock().unwrap().media_location(id)? else { continue };
            if offline.contains(&loc.source_id) {
                continue;
            }
            let Some(source) = ws.read_db.lock().unwrap().source(loc.source_id)? else { continue };
            let Ok(driver) = ws.driver(&registry, &source) else { continue };
            if let Err(vp_driver::DriverError::NotFound(_)) = driver.stat(&loc.rel_path) {
                gone.push(id);
            }
        }
        if !gone.is_empty() {
            ws.write_db.lock().unwrap().mark_missing(&gone)?;
        }
        Ok(gone)
    })
    .await
}

#[tauri::command]
pub async fn media_brief(app: AppHandle, ids: Vec<i64>) -> CmdResult<Vec<MediaBrief>> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.read_db.lock().unwrap().media_brief(&ids)?)).await
}

/// Result of checking query text in the editor. Spans are UTF-16 offsets for JavaScript.
#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum QueryCheck {
    Ok { normalized: String },
    Error { error: QueryError, span: Span },
}

#[tauri::command]
pub async fn check_query(app: AppHandle, src: String, locale: String) -> CmdResult<QueryCheck> {
    let ws = workspace(&app.state::<AppState>()).ok();
    blocking(move || {
        let reg = match ws {
            Some(ws) => ws.read_db.lock().unwrap().field_registry()?,
            None => FieldRegistry::with_base_fields(),
        };
        Ok(match vp_query::parse_query(&src, &reg) {
            Ok(q) => QueryCheck::Ok { normalized: vp_query::render(&q, &reg, &locale) },
            Err(e) => {
                let span = e.span.to_utf16(&src);
                QueryCheck::Error { error: e, span }
            }
        })
    })
    .await
}

// ---------------------------------------------------------------- cache and stats

/// Loads items into the memory cache in the background, in the given order, skipping
/// ones already cached. Used for carousel look-ahead and for videos being streamed.
pub fn spawn_prefetch<R: tauri::Runtime>(app: &AppHandle<R>, ws: &Arc<Workspace>, ids: Vec<i64>) {
    let drivers = app.state::<AppState>().drivers.clone();
    for id in ids {
        if ws.cache.contains(id) {
            continue;
        }
        // Every range request of a streamed video asks for it: load it once, not once per
        // worker (two whole reads of one video could evict everything else).
        let key = (Arc::as_ptr(ws) as usize, id);
        if !PREFETCHING.lock().unwrap().insert(key) {
            continue;
        }
        let (ws, drivers) = (ws.clone(), drivers.clone());
        tauri::async_runtime::spawn(async move {
            let _done = PrefetchDone(key);
            let Ok(_permit) = ws.prefetch_permits.clone().acquire_owned().await else { return };
            if ws.closed.load(Ordering::Relaxed) || ws.cache.contains(id) {
                return;
            }
            let _ = tauri::async_runtime::spawn_blocking(move || {
                crate::sched::run(crate::sched::Class::Viewer, || ws.load_into_cache(&drivers, id))
            })
            .await;
        });
    }
}

/// Items `spawn_prefetch` is loading, by workspace and id.
static PREFETCHING: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<(usize, i64)>>> =
    std::sync::LazyLock::new(Default::default);

/// Takes an item off `PREFETCHING` when its load ends, however it ends.
struct PrefetchDone((usize, i64));
impl Drop for PrefetchDone {
    fn drop(&mut self) {
        PREFETCHING.lock().unwrap().remove(&self.0);
    }
}

/// The page of `window` (re)loaded: viewers it had before are gone without saying so.
#[tauri::command]
pub fn viewer_reset(window: tauri::Window) {
    crate::sched::forget_window(window.label());
}

/// Numbers each look-ahead.
static LOOKAHEAD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// The look-ahead running for each viewer pane; a newer one for the same pane stops it.
static PANE_LOOKAHEAD: std::sync::LazyLock<std::sync::Mutex<HashMap<String, u64>>> = std::sync::LazyLock::new(Default::default);

fn lookahead_current(pane: &str, generation: u64) -> bool {
    PANE_LOOKAHEAD.lock().unwrap().get(pane) == Some(&generation)
}

/// Loads a viewer pane's look-ahead: `ids` in the order they are wanted (the current item
/// first), each as the viewer will ask for it in a window of `screen` device pixels,
/// until the scheduler's share of the cache (`HardwareSettings::prefetch_ratio`) is
/// taken — split evenly between the panes reading ahead. Items already cached count
/// against it and are marked recently used, so what is evicted for the rest is what lies
/// outside the look-ahead. Replaces the pane's previous one; an empty one ends it.
#[tauri::command]
pub fn prefetch_plan(
    app: AppHandle,
    state: State<'_, AppState>,
    ids: Vec<i64>,
    screen: Option<crate::media::Screen>,
    pane: Option<String>,
) -> CmdResult<()> {
    let ws = workspace(&state)?;
    let pane = pane.unwrap_or_default();
    let generation = LOOKAHEAD.fetch_add(1, Ordering::Relaxed) + 1;
    crate::sched::set_shown(&pane, ids.first().copied());
    let panes = {
        let mut running = PANE_LOOKAHEAD.lock().unwrap();
        if ids.is_empty() {
            running.remove(&pane);
            return Ok(());
        }
        running.insert(pane.clone(), generation);
        running.len().max(1) as u64
    };
    let c = ws.settings.read().unwrap().cache.clone();
    let ratio = recent::cached_app_settings().hardware.prefetch_ratio(c.prefetch_ratio);
    let budget = (ws.cache.capacity_bytes() as f64 * ratio as f64) as u64 / panes;
    let chunk = c.chunk_bytes.max(4096);
    let used = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let drivers = app.state::<AppState>().drivers.clone();
    let workers = c.prefetch_workers.max(1);
    tauri::async_runtime::spawn_blocking(move || {
        // One lookup for all of them: the viewer's requests then need no database.
        crate::media::remember_locations(&ws, &ids);
        let queue = Arc::new(std::sync::Mutex::new(std::collections::VecDeque::from(ids)));
        for _ in 0..workers {
            look_ahead(ws.clone(), drivers.clone(), queue.clone(), used.clone(), pane.clone(), generation, budget, chunk, screen);
        }
    });
    Ok(())
}

/// One worker of [`prefetch_plan`].
#[allow(clippy::too_many_arguments)]
fn look_ahead(
    ws: Arc<Workspace>,
    drivers: Arc<vp_driver::DriverRegistry>,
    queue: Arc<std::sync::Mutex<std::collections::VecDeque<i64>>>,
    used: Arc<std::sync::atomic::AtomicU64>,
    pane: String,
    generation: u64,
    budget: u64,
    chunk: u64,
    screen: Option<crate::media::Screen>,
) {
    tauri::async_runtime::spawn_blocking(move || {
        loop {
            if !lookahead_current(&pane, generation) || ws.closed.load(Ordering::Relaxed) {
                return;
            }
            if used.load(Ordering::Relaxed) >= budget {
                return;
            }
            // The picture on screen comes first; neighbour preloads and this share the rest.
            crate::sched::wait_shown(std::time::Duration::from_secs(5));
            let Some(id) = queue.lock().unwrap().pop_front() else { return };
            let held = crate::sched::run(crate::sched::Class::Viewer, || crate::media::warm(&ws, &drivers, id, screen)).unwrap_or(0);
            // Whole chunks: that is what the item takes from the cache.
            used.fetch_add(held.div_ceil(chunk) * chunk, Ordering::Relaxed);
        }
    });
}

/// Applies the cache size settings now: grows or shrinks the memory cache in place
/// (reserving the memory again when `cache.preallocate` is on).
#[tauri::command]
pub fn cache_resize(state: State<'_, AppState>) -> CmdResult<vp_cache::CacheStats> {
    let ws = workspace(&state)?;
    let c = ws.settings.read().unwrap().cache.clone();
    let capacity = recent::cached_app_settings().hardware.cache_bytes(c.memory_bytes);
    ws.cache.resize(capacity, c.max_item_bytes);
    if c.preallocate {
        let ws = ws.clone();
        std::thread::spawn(move || {
            let total_bytes = ws.cache.capacity_bytes();
            let task = crate::tasks::begin("reserve", "", crate::tasks::Unit::Bytes, Some(total_bytes));
            ws.cache.preallocate_with(&ws.closed, &mut |done, total| {
                if let Some(per_chunk) = total_bytes.checked_div(total) {
                    task.set(per_chunk * done, None);
                }
            });
        });
    }
    Ok(ws.cache.stats())
}

/// Empties the memory cache (items being read go when their readers finish) and,
/// unless the memory is meant to stay reserved (`cache.preallocate`), returns it.
#[tauri::command]
pub fn cache_clear(state: State<'_, AppState>) -> CmdResult<vp_cache::CacheStats> {
    let ws = workspace(&state)?;
    ws.cache.clear();
    if !ws.settings.read().unwrap().cache.preallocate {
        ws.cache.trim();
    }
    Ok(ws.cache.stats())
}

#[tauri::command]
pub fn prefetch(app: AppHandle, state: State<'_, AppState>, ids: Vec<i64>) -> CmdResult<()> {
    spawn_prefetch(&app, &workspace(&state)?, ids);
    Ok(())
}

/// Records that an item was looked at for `view_ms`. Short glances are ignored.
#[tauri::command]
pub async fn record_view(app: AppHandle, id: i64, view_ms: i64) -> CmdResult<()> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || {
        let stats = ws.settings.read().unwrap().stats.clone();
        if view_ms < stats.min_view_ms as i64 {
            return Ok(());
        }
        let half_life_ms = stats.half_life_days * 86_400_000.0;
        ws.write_db.lock().unwrap().record_view(id, now_ms(), view_ms, half_life_ms)?;
        Ok(())
    })
    .await
}

#[tauri::command]
pub fn cache_stats(state: State<'_, AppState>) -> CmdResult<vp_cache::CacheStats> {
    Ok(workspace(&state)?.cache.stats())
}

// ---------------------------------------------------------------- fields and values

/// Whether this device shows ratings in halves; otherwise they read rounded down.
fn half_ratings() -> bool {
    recent::cached_app_settings().experimental.half_ratings
}

#[tauri::command]
pub async fn list_fields(app: AppHandle) -> CmdResult<Vec<vp_db::FieldInfo>> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.read_db.lock().unwrap().ext_fields()?)).await
}

#[tauri::command]
pub async fn create_field(
    app: AppHandle,
    names: Vec<(String, String)>,
    aliases: Vec<String>,
    ty: vp_query::FieldType,
) -> CmdResult<String> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.write_db.lock().unwrap().create_ext_field(&names, &aliases, ty)?)).await
}

#[tauri::command]
pub async fn rename_field(
    app: AppHandle,
    key: String,
    names: Vec<(String, String)>,
    aliases: Vec<String>,
) -> CmdResult<()> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.write_db.lock().unwrap().rename_ext_field(&key, &names, &aliases)?)).await
}

#[tauri::command]
pub async fn delete_field(app: AppHandle, key: String) -> CmdResult<()> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.write_db.lock().unwrap().delete_ext_field(&key)?)).await
}

#[tauri::command]
pub async fn media_detail(app: AppHandle, id: i64) -> CmdResult<Option<vp_db::MediaDetail>> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || {
        let mut d = ws.read_db.lock().unwrap().media_detail(id)?;
        if let Some(d) = d.as_mut().filter(|_| !half_ratings()) {
            vp_db::whole_ratings(&mut d.values);
        }
        Ok(d)
    })
    .await
}

/// The extension field values every item in `ids` shares (the info panel of a selection).
#[tauri::command]
pub async fn common_values(app: AppHandle, ids: Vec<i64>) -> CmdResult<vp_db::CommonValues> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.read_db.lock().unwrap().common_values(&ids, half_ratings())?)).await
}

#[tauri::command]
pub async fn set_values(app: AppHandle, ids: Vec<i64>, key: String, values: Vec<vp_db::ExtValue>) -> CmdResult<()> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.write_db.lock().unwrap().set_values_many(&ids, &key, &values, "user")?)).await
}

#[tauri::command]
pub async fn add_value(app: AppHandle, ids: Vec<i64>, key: String, value: vp_db::ExtValue) -> CmdResult<()> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.write_db.lock().unwrap().add_value_many(&ids, &key, &value, "user")?)).await
}

#[tauri::command]
pub async fn remove_value(app: AppHandle, ids: Vec<i64>, key: String, value: vp_db::ExtValue) -> CmdResult<()> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.write_db.lock().unwrap().remove_value_many(&ids, &key, &value)?)).await
}

/// Extension field values of a folder.
#[tauri::command]
pub async fn folder_values(
    app: AppHandle,
    source_id: i64,
    path: String,
) -> CmdResult<std::collections::BTreeMap<String, Vec<vp_db::ExtValue>>> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || {
        let mut values = ws.read_db.lock().unwrap().folder_values(source_id, &path)?;
        if !half_ratings() {
            vp_db::whole_ratings(&mut values);
        }
        Ok(values)
    })
    .await
}

/// Changes a field of a folder; `recursive` also applies it to everything inside
/// (merging multi-valued fields, replacing single values). Returns the items changed.
#[tauri::command]
pub async fn edit_folder_values(
    app: AppHandle,
    source_id: i64,
    path: String,
    key: String,
    edit: vp_db::FolderEdit,
    recursive: bool,
) -> CmdResult<usize> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.write_db.lock().unwrap().edit_folder_values(source_id, &path, &key, &edit, recursive)?)).await
}

#[tauri::command]
pub async fn suggest_values(app: AppHandle, key: String, prefix: String, limit: Option<u32>) -> CmdResult<Vec<String>> {
    let limit = limit.unwrap_or(crate::recent::cached_app_settings().ui.suggest_limit).max(1) as usize;
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || {
        let db = ws.read_db.lock().unwrap();
        // The `source` condition takes the names of the sources in use.
        if key == "source" {
            let prefix = prefix.to_lowercase();
            let names =
                db.sources()?.into_iter().filter(|s| s.enabled).map(|s| s.name).filter(|n| n.to_lowercase().starts_with(&prefix));
            return Ok(names.take(limit).collect());
        }
        Ok(db.suggest_values(&key, &prefix, limit)?)
    })
    .await
}

/// Values of a multi-valued field (tags), the most recently given first.
#[tauri::command]
pub async fn recent_values(app: AppHandle, key: String, limit: u32) -> CmdResult<Vec<String>> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.read_db.lock().unwrap().recent_values(&key, limit as usize)?)).await
}

/// Words the query editor offers as completions, in the given locale.
#[derive(Serialize)]
pub struct Vocabulary {
    pub fields: Vec<VocabField>,
    pub ops: Vec<VocabOp>,
    pub and: String,
    pub or: String,
    pub not: String,
    pub sort_asc: String,
    pub sort_desc: String,
    pub kinds: Vec<String>,
    /// Values of on/off fields.
    pub yes: String,
    pub no: String,
}

#[derive(Serialize)]
pub struct VocabField {
    pub key: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub ty: vp_query::FieldType,
    pub ext: bool,
}

#[derive(Serialize)]
pub struct VocabOp {
    pub op: vp_query::Op,
    pub name: String,
}

#[tauri::command]
pub async fn query_vocabulary(app: AppHandle, locale: String) -> CmdResult<Vocabulary> {
    use vp_query::lang;
    let reg = match workspace(&app.state::<AppState>()) {
        Ok(ws) => blocking(move || Ok(ws.read_db.lock().unwrap().field_registry()?)).await?,
        Err(_) => FieldRegistry::with_base_fields(),
    };
    let fields = reg
        .iter()
        .map(|d| VocabField {
            key: d.key.clone(),
            name: d.display_name(&locale).to_string(),
            aliases: d.names.iter().map(|(_, n)| n.clone()).chain(d.aliases.iter().cloned()).collect(),
            ty: d.ty,
            ext: matches!(d.source, vp_query::FieldSource::Ext { .. }),
        })
        .collect();
    let ops = vp_query::Op::ALL
        .into_iter()
        .map(|op| VocabOp { op, name: op.aliases().display(&locale).to_string() })
        .collect();
    Ok(Vocabulary {
        fields,
        ops,
        and: lang::AND.display(&locale).into(),
        or: lang::OR.display(&locale).into(),
        not: lang::NOT.display(&locale).into(),
        sort_asc: lang::SORT_ASC.display(&locale).into(),
        sort_desc: lang::SORT_DESC.display(&locale).into(),
        kinds: vp_core::MediaKind::ALL.into_iter().map(|k| lang::kind_aliases(k).display(&locale).to_string()).collect(),
        yes: lang::YES.display(&locale).into(),
        no: lang::NO.display(&locale).into(),
    })
}

// ---------------------------------------------------------------- saved queries

#[derive(Serialize)]
pub struct SavedQuery {
    pub id: i64,
    pub label: String,
    /// The query rendered in the requested locale. Fields that no longer exist are shown by key.
    pub text: String,
}

#[tauri::command]
pub async fn list_saved_queries(app: AppHandle, locale: String) -> CmdResult<Vec<SavedQuery>> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || {
        let db = ws.read_db.lock().unwrap();
        let reg = db.field_registry()?;
        Ok(db
            .saved_queries()?
            .into_iter()
            .map(|(id, label, q)| SavedQuery { id, label, text: vp_query::render(&q, &reg, &locale) })
            .collect())
    })
    .await
}

/// Saves query text under a label. The text is stored in locale-neutral form, so it
/// shows up in whatever language the UI uses later.
#[tauri::command]
pub async fn save_query(app: AppHandle, id: Option<i64>, label: String, text: String) -> CmdResult<i64> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || {
        let db = ws.write_db.lock().unwrap();
        let reg = db.field_registry()?;
        let q = if text.trim().is_empty() {
            vp_query::Query::default()
        } else {
            vp_query::parse_query(&text, &reg).map_err(|e| utf16_error(e, &text))?
        };
        let label = label.trim();
        if label.is_empty() {
            return Err(CmdError::new("invalid", "label is empty"));
        }
        Ok(db.save_query(id, label, &q, now_ms())?)
    })
    .await
}

#[tauri::command]
pub async fn delete_saved_query(app: AppHandle, id: i64) -> CmdResult<()> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.write_db.lock().unwrap().delete_saved_query(id)?)).await
}

// ---------------------------------------------------------------- temporary groups

#[derive(Serialize, Deserialize)]
pub struct TempGroup {
    pub id: String,
    pub name: String,
    pub ids: Vec<i64>,
}

/// Temporary groups kept in the library, so every device that opens it sees them.
#[tauri::command]
pub async fn list_temp_groups(app: AppHandle) -> CmdResult<Vec<TempGroup>> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || {
        let db = ws.read_db.lock().unwrap();
        Ok(db.temp_groups()?.into_iter().map(|(id, name, ids)| TempGroup { id, name, ids }).collect())
    })
    .await
}

/// Replaces the library's temporary groups with `groups` (in this order).
#[tauri::command]
pub async fn save_temp_groups(app: AppHandle, groups: Vec<TempGroup>) -> CmdResult<()> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || {
        let rows: Vec<_> = groups.into_iter().map(|g| (g.id, g.name, g.ids)).collect();
        Ok(ws.write_db.lock().unwrap().set_temp_groups(&rows)?)
    })
    .await
}

// ---------------------------------------------------------------- video pipeline

#[derive(Serialize)]
pub struct FfmpegStatus {
    pub available: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    /// Without FFmpeg, the OS media framework still probes videos and grabs frames
    /// (Android); conversion stays unavailable.
    pub os_media: bool,
}

#[tauri::command]
pub async fn ffmpeg_status(app: AppHandle) -> CmdResult<FfmpegStatus> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || {
        let ff = ws.ffmpeg();
        Ok(FfmpegStatus {
            available: ff.is_some(),
            path: ff.as_ref().map(|f| f.ffmpeg.display().to_string()),
            version: ff.and_then(|f| f.version()),
            os_media: crate::platform::media_available(),
        })
    })
    .await
}

#[tauri::command]
pub fn convert_media(app: AppHandle, state: State<'_, AppState>, ids: Vec<i64>) -> CmdResult<()> {
    crate::video::spawn_convert(&app, workspace(&state)?, ids);
    Ok(())
}

#[tauri::command]
pub fn cancel_convert(state: State<'_, AppState>, id: i64) -> CmdResult<()> {
    if let Some(c) = workspace(&state)?.converts.lock().unwrap().get(&id) {
        c.store(true, Ordering::Relaxed);
    }
    Ok(())
}

/// Probed videos that need conversion to play, for the settings notice.
#[tauri::command]
pub async fn incompatible_videos(app: AppHandle) -> CmdResult<Vec<i64>> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.read_db.lock().unwrap().incompatible_videos()?)).await
}

/// "Add this file to the ignore list": stop suggesting conversion for it.
#[tauri::command]
pub async fn set_ignore_warning(app: AppHandle, id: i64, ignore: bool) -> CmdResult<()> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.write_db.lock().unwrap().set_flag(id, vp_db::FLAG_IGNORE_PLAYBACK_WARNING, ignore)?)).await
}

/// Probes one video now (the viewer calls this when it opens an unprobed video).
#[tauri::command]
pub async fn probe_media(app: AppHandle, id: i64) -> CmdResult<Option<vp_db::MediaBrief>> {
    let ws = workspace(&app.state::<AppState>())?;
    let drivers = app.state::<AppState>().drivers.clone();
    blocking(move || {
        ws.probe_video(&drivers, id)?;
        Ok(ws.read_db.lock().unwrap().media_brief(&[id])?.pop())
    })
    .await
}

// ---------------------------------------------------------------- loop segments

#[tauri::command]
pub async fn loop_segments(app: AppHandle, id: i64) -> CmdResult<Vec<vp_db::LoopSegment>> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.read_db.lock().unwrap().loop_segments(id)?)).await
}

#[tauri::command]
pub async fn save_loop_segment(app: AppHandle, segment: vp_db::LoopSegment) -> CmdResult<i64> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.write_db.lock().unwrap().save_loop_segment(&segment)?)).await
}

#[tauri::command]
pub async fn delete_loop_segment(app: AppHandle, id: i64) -> CmdResult<()> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || Ok(ws.write_db.lock().unwrap().delete_loop_segment(id)?)).await
}

// ---------------------------------------------------------------- generic sources (drivers)

#[derive(Serialize)]
pub struct DriverKind {
    pub kind: String,
    pub fields: Vec<vp_driver::ConfigField>,
}

/// Network/remote drivers and the settings each needs (the UI builds its form from this).
#[tauri::command]
pub fn driver_kinds(state: State<'_, AppState>) -> Vec<DriverKind> {
    let mut kinds: Vec<DriverKind> = state
        .drivers
        .kinds()
        .filter(|k| *k != "local" && *k != crate::shards::DRIVER && *k != crate::photos::DRIVER)
        .filter_map(|k| state.drivers.get(k).ok().map(|f| DriverKind { kind: k.into(), fields: f.config_schema() }))
        .collect();
    kinds.sort_by(|a, b| a.kind.cmp(&b.kind));
    kinds
}

fn check_connect(drivers: &vp_driver::DriverRegistry, driver: &str, root: &str, config: &serde_json::Value) -> CmdResult<usize> {
    let d = drivers.get(driver)?.connect(root, config)?;
    if driver == crate::photos::DRIVER {
        // Connecting checked the album; listing a large one takes a while and the scan does it.
        return Ok(0);
    }
    Ok(d.list("")?.len())
}

/// Connects with the given settings and lists the root, without saving anything.
#[tauri::command]
pub async fn test_source(app: AppHandle, driver: String, root: String, config: serde_json::Value) -> CmdResult<usize> {
    let drivers = app.state::<AppState>().drivers.clone();
    blocking(move || check_connect(&drivers, &driver, &root, &config)).await
}

/// Adds a source for any driver after checking that it connects, then scans it.
#[tauri::command]
pub async fn add_source(
    app: AppHandle,
    driver: String,
    name: String,
    root: String,
    mut config: serde_json::Value,
) -> CmdResult<SourceRow> {
    let state = app.state::<AppState>();
    let ws = workspace(&state)?;
    let drivers = state.drivers.clone();
    let source = blocking(move || {
        check_connect(&drivers, &driver, &root, &config)?;
        let schema = drivers.get(&driver)?.config_schema();
        crate::secrets::stash(&driver, &mut config, &schema);
        let name = if name.trim().is_empty() { driver.clone() } else { name.trim().to_string() };
        let id = ws.write_db.lock().unwrap().add_source(&NewSource { name, driver, config, root })?;
        ws.read_db.lock().unwrap().source(id)?.ok_or_else(|| CmdError::new("not_found", "source"))
    })
    .await?;
    start_scan(&app, workspace(&state)?, source.clone());
    Ok(source)
}

/// The stored settings of a source with secrets redacted.
#[tauri::command]
pub async fn source_config(app: AppHandle, id: i64) -> CmdResult<serde_json::Value> {
    let ws = workspace(&app.state::<AppState>())?;
    let source = blocking(move || ws.read_db.lock().unwrap().source(id)?.ok_or_else(|| CmdError::new("not_found", "source"))).await?;
    let schema = app.state::<AppState>().drivers.get(&source.driver).map(|f| f.config_schema()).unwrap_or_default();
    Ok(crate::secrets::redact(&source.config, &schema))
}

/// Edits a source: rename, enable/disable, point at a moved folder or new server settings.
#[tauri::command]
pub async fn update_source(
    app: AppHandle,
    id: i64,
    name: String,
    root: String,
    config: Option<serde_json::Value>,
    enabled: bool,
) -> CmdResult<SourceRow> {
    let state = app.state::<AppState>();
    let ws = workspace(&state)?;
    let drivers = state.drivers.clone();
    let app = app.clone();
    blocking(move || {
        let old = ws.read_db.lock().unwrap().source(id)?.ok_or_else(|| CmdError::new("not_found", "source"))?;
        let mut config = match (&config, old.driver.as_str()) {
            (Some(c), d) if d != "local" && d != crate::workspace::BUNDLE_DRIVER && d != crate::shards::DRIVER => {
                let schema = drivers.get(d)?.config_schema();
                let merged = crate::secrets::merge_edit(&old.config, c, &schema);
                let mut revealed = crate::secrets::reveal(d, &merged, &schema);
                if enabled {
                    check_connect(&drivers, d, &root, &revealed)?;
                }
                crate::secrets::stash(d, &mut revealed, &schema);
                revealed
            }
            _ => old.config.clone(),
        };
        if config.is_null() {
            config = serde_json::json!({});
        }
        let name = if name.trim().is_empty() { old.name.clone() } else { name.trim().to_string() };
        // A shard pointed at a new folder: kept relative when that is inside the bundle.
        let mut root = root;
        if old.driver == crate::shards::DRIVER && root != old.root && std::path::Path::new(&root).is_absolute() {
            let (r, in_bundle) = ws.shard_location(std::path::Path::new(&root));
            root = r;
            config["in_bundle"] = serde_json::Value::Bool(in_bundle);
        }
        ws.write_db.lock().unwrap().update_source(id, &name, &root, &config, enabled)?;
        ws.close_shard(id)?;
        crate::watch::sync(&app, &ws);
        ws.read_db.lock().unwrap().source(id)?.ok_or_else(|| CmdError::new("not_found", "source"))
    })
    .await
}

#[derive(Serialize)]
pub struct FolderEntry {
    pub name: String,
    pub count: u64,
}

#[tauri::command]
pub async fn child_folders(app: AppHandle, source_id: i64, parent: String) -> CmdResult<Vec<FolderEntry>> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || {
        // A disconnected source shows nothing, like its items.
        if ws.offline_sources().contains(&source_id) {
            return Ok(Vec::new());
        }
        let rows = ws.read_db.lock().unwrap().child_folders(source_id, &parent)?;
        Ok(rows.into_iter().map(|(name, count)| FolderEntry { name, count }).collect())
    })
    .await
}

// ---------------------------------------------------------------- background tasks

#[tauri::command]
pub fn list_tasks() -> Vec<crate::tasks::TaskInfo> {
    crate::tasks::list()
}

#[tauri::command]
pub fn cancel_task(id: u64) -> bool {
    crate::tasks::cancel(id)
}

// ---------------------------------------------------------------- export

/// Moves the file of item `id` to `new_rel` within its source and records the new path
/// (the item keeps its id, tags and stats). Refuses to replace an existing file.
fn relocate(ws: &Workspace, registry: &vp_driver::DriverRegistry, id: i64, new_rel: &str) -> CmdResult<()> {
    let loc = ws.read_db.lock().unwrap().media_location(id)?.ok_or_else(|| CmdError::new("not_found", "item"))?;
    if loc.rel_path == new_rel {
        return Ok(());
    }
    let source = ws.read_db.lock().unwrap().source(loc.source_id)?.ok_or_else(|| CmdError::new("not_found", "source"))?;
    let driver = ws.driver(registry, &source)?;
    // Case-only renames on case-insensitive file systems stat as the same file.
    if !loc.rel_path.eq_ignore_ascii_case(new_rel) && driver.stat(new_rel).is_ok() {
        return Err(CmdError::new("exists", new_rel));
    }
    driver.rename(&loc.rel_path, new_rel).map_err(|e| match e {
        vp_driver::DriverError::Unsupported(_) => CmdError::new("unsupported", e),
        e => CmdError::from(e),
    })?;
    ws.write_db.lock().unwrap().move_media(id, loc.source_id, new_rel)?;
    Ok(())
}

/// Renames the file of one item, in place. `name` is a file name, not a path.
#[tauri::command]
pub async fn rename_media(app: AppHandle, state: State<'_, AppState>, id: i64, name: String) -> CmdResult<()> {
    let ws = workspace(&state)?;
    let registry = app.state::<AppState>().drivers.clone();
    let name = name.trim().to_string();
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\']) {
        return Err(CmdError::new("invalid_name", name));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let loc = ws.read_db.lock().unwrap().media_location(id)?.ok_or_else(|| CmdError::new("not_found", "item"))?;
        let new_rel = match loc.rel_path.rsplit_once('/') {
            Some((dir, _)) => format!("{dir}/{name}"),
            None => name,
        };
        relocate(&ws, &registry, id, &new_rel)
    })
    .await
    .map_err(|e| CmdError::new("io", e))?
}

#[derive(Serialize)]
pub struct MoveReport {
    pub moved: usize,
    /// Items that could not be moved, as "name: reason".
    pub failed: Vec<String>,
}

/// Moves items into `folder` (relative to the source root, `""` = root) of their own
/// source: a folder of a local source, a share, or a shard. Names are kept.
#[tauri::command]
pub async fn move_media_to(app: AppHandle, state: State<'_, AppState>, ids: Vec<i64>, folder: String) -> CmdResult<MoveReport> {
    let ws = workspace(&state)?;
    let registry = app.state::<AppState>().drivers.clone();
    let folder = vp_driver::checked_components(&folder)?.join("/");
    tauri::async_runtime::spawn_blocking(move || {
        let task = crate::tasks::begin("move", "", crate::tasks::Unit::Items, Some(ids.len() as u64));
        let mut report = MoveReport { moved: 0, failed: Vec::new() };
        for id in ids {
            if ws.closed.load(Ordering::Relaxed) {
                break;
            }
            let one = (|| -> CmdResult<()> {
                let loc = ws.read_db.lock().unwrap().media_location(id)?.ok_or_else(|| CmdError::new("not_found", "item"))?;
                let name = crate::workspace::file_name(&loc.rel_path);
                task.detail(&name);
                let new_rel = if folder.is_empty() { name.clone() } else { format!("{folder}/{name}") };
                relocate(&ws, &registry, id, &new_rel).map_err(|e| CmdError::new(e.code, format!("{name}: {}", e.message)))
            })();
            match one {
                Ok(()) => report.moved += 1,
                Err(e) => report.failed.push(e.message),
            }
            task.add(1);
        }
        if report.failed.is_empty() { task.finish() } else { task.fail(format!("{} files failed", report.failed.len())) }
        report
    })
    .await
    .map_err(|e| CmdError::new("io", e))
}

#[derive(Serialize)]
pub struct DeleteReport {
    pub deleted: usize,
    /// Files that could not be deleted (their items stay), as "path: reason".
    pub failed: Vec<String>,
}

/// Deletes the files of `ids` through their sources' drivers and forgets the items.
/// A file that is already gone only drops its item. Converted copies in the bundle go too.
#[tauri::command]
pub async fn delete_media(app: AppHandle, state: State<'_, AppState>, ids: Vec<i64>) -> CmdResult<DeleteReport> {
    let ws = workspace(&state)?;
    let registry = app.state::<AppState>().drivers.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let task = crate::tasks::begin("delete", "", crate::tasks::Unit::Items, Some(ids.len() as u64));
        let mut report = DeleteReport { deleted: 0, failed: Vec::new() };
        for id in ids {
            if ws.closed.load(Ordering::Relaxed) {
                break;
            }
            match delete_one(&ws, &registry, id, &task) {
                Ok(()) => report.deleted += 1,
                Err(e) => report.failed.push(e.message),
            }
            task.add(1);
        }
        if report.failed.is_empty() { task.finish() } else { task.fail(format!("{} files failed", report.failed.len())) }
        report
    })
    .await
    .map_err(|e| CmdError::new("io", e))
}

/// Deletes the file of item `id` through its source's driver and forgets the item (a
/// file that is already gone only drops the item); its converted copy goes too.
pub(crate) fn delete_one(ws: &Workspace, registry: &vp_driver::DriverRegistry, id: i64, task: &crate::tasks::Task) -> CmdResult<()> {
    let Some(loc) = ws.read_db.lock().unwrap().media_location(id)? else { return Ok(()) };
    task.detail(crate::workspace::file_name(&loc.rel_path));
    let source = ws.read_db.lock().unwrap().source(loc.source_id)?.ok_or_else(|| CmdError::new("not_found", "source"))?;
    match ws.driver(registry, &source)?.delete(&loc.rel_path) {
        Ok(()) | Err(vp_driver::DriverError::NotFound(_)) => {}
        Err(e) => return Err(CmdError::new("driver", format!("{}: {e}", loc.rel_path))),
    }
    let variant = ws.read_db.lock().unwrap().variant(id)?;
    if let Some(rel) = variant.filter(|r| r != crate::shards::VARIANT_IN_SHARD) {
        if let Ok(parts) = vp_driver::checked_components(&rel) {
            let mut p = ws.bundle.root.clone();
            p.extend(parts);
            let _ = std::fs::remove_file(p);
        }
    }
    ws.write_db.lock().unwrap().delete_media(id)?;
    Ok(())
}

/// Saves the frame of video `id` at `at_ms` as a JPEG picture next to the video (same
/// folder, name with the time) and adds it to the library. Returns the new item's id.
#[tauri::command]
pub async fn save_video_frame(app: AppHandle, state: State<'_, AppState>, id: i64, at_ms: i64) -> CmdResult<i64> {
    let ws = workspace(&state)?;
    let registry = app.state::<AppState>().drivers.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let loc = ws.read_db.lock().unwrap().media_location(id)?.ok_or_else(|| CmdError::new("not_found", "item"))?;
        let source = ws.read_db.lock().unwrap().source(loc.source_id)?.ok_or_else(|| CmdError::new("not_found", "source"))?;
        let driver = ws.driver(&registry, &source)?;
        if !driver.capabilities().write {
            return Err(CmdError::new("read_only", "this source cannot be written to"));
        }
        let quality = crate::recent::cached_app_settings().viewer.frame_quality;
        let jpeg = ws.video_still(&registry, &loc, at_ms.max(0), quality)?;
        let rel = still_name(&loc.rel_path, at_ms.max(0), |p| driver.stat(p).is_ok());
        driver.write(&rel, &jpeg).map_err(|e| CmdError::new("driver", format!("{rel}: {e}")))?;
        let size = image::ImageReader::new(std::io::Cursor::new(&jpeg)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok());
        let new_id = ws.write_db.lock().unwrap().add_beside(
            id,
            &rel,
            vp_core::MediaKind::Image,
            jpeg.len() as u64,
            size.map(|s| s.0),
            size.map(|s| s.1),
            now_ms(),
        )?;
        Ok(new_id)
    })
    .await
    .map_err(|e| CmdError::new("io", e))?
}

/// `folder/clip.mp4` at 83.456 s → `folder/clip_00-01-23.456.jpg`, with ` (2)`, ` (3)`, ...
/// added while `taken` says the name is in use.
fn still_name(video: &str, at_ms: i64, taken: impl Fn(&str) -> bool) -> String {
    let stem = video.rsplit_once('.').map_or(video, |(s, _)| s);
    let (s, ms) = (at_ms / 1000, at_ms % 1000);
    let base = format!("{stem}_{:02}-{:02}-{:02}.{ms:03}", s / 3600, s / 60 % 60, s % 60);
    let mut name = format!("{base}.jpg");
    let mut n = 2;
    while taken(&name) {
        name = format!("{base} ({n}).jpg");
        n += 1;
    }
    name
}

// ---------------------------------------------------------------- folders

/// Thumbnails standing for each folder of a source (for folder tiles), in `folders` order.
#[tauri::command]
pub async fn folder_samples(app: AppHandle, source_id: i64, folders: Vec<String>, limit: u32) -> CmdResult<Vec<Vec<i64>>> {
    let ws = workspace(&app.state::<AppState>())?;
    blocking(move || {
        let db = ws.read_db.lock().unwrap();
        folders.iter().map(|f| Ok(db.folder_samples(source_id, f, limit.min(16))?)).collect()
    })
    .await
}

#[derive(Debug, Serialize)]
pub struct FolderMoveReport {
    pub moved: usize,
    /// Items that could not be moved, as "name: reason".
    pub failed: Vec<String>,
    /// Where the folder is now.
    pub path: String,
}

/// Moves folder `from` of a source to `to` (both relative to the source root). A local
/// folder moves as a whole (files the library does not list go with it); other sources
/// move file by file. Every item keeps its id, tags and stats.
fn relocate_folder(ws: &Workspace, registry: &vp_driver::DriverRegistry, source_id: i64, from: &str, to: &str) -> CmdResult<FolderMoveReport> {
    let mut report = FolderMoveReport { moved: 0, failed: Vec::new(), path: to.to_string() };
    if from == to {
        return Ok(report);
    }
    if to.starts_with(&format!("{from}/")) {
        return Err(CmdError::new("invalid_target", to));
    }
    let source = ws.read_db.lock().unwrap().source(source_id)?.ok_or_else(|| CmdError::new("not_found", "source"))?;
    let driver = ws.driver(registry, &source)?;
    if let (Some(src), Some(dst)) = (driver.local_path(from), driver.local_path(to)) {
        if src.is_dir() {
            // Case-only renames on case-insensitive file systems see the same folder.
            if !from.eq_ignore_ascii_case(to) && dst.exists() {
                return Err(CmdError::new("exists", to));
            }
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::rename(&src, &dst)?;
            report.moved = ws.write_db.lock().unwrap().move_folder(source_id, from, to)?;
            ws.reload_view_sorts();
            return Ok(report);
        }
    }
    let ids = ws.read_db.lock().unwrap().folder_media(source_id, from)?;
    let task = crate::tasks::begin("move", from, crate::tasks::Unit::Items, Some(ids.len() as u64));
    for id in ids {
        if ws.closed.load(Ordering::Relaxed) {
            break;
        }
        let one = (|| -> CmdResult<()> {
            let loc = ws.read_db.lock().unwrap().media_location(id)?.ok_or_else(|| CmdError::new("not_found", "item"))?;
            let name = crate::workspace::file_name(&loc.rel_path);
            task.detail(&name);
            let new_rel = format!("{to}{}", &loc.rel_path[from.len()..]);
            // A file that is already gone only moves its record.
            if matches!(driver.stat(&loc.rel_path), Err(vp_driver::DriverError::NotFound(_))) {
                ws.write_db.lock().unwrap().move_media(id, source_id, &new_rel)?;
                return Ok(());
            }
            relocate(ws, registry, id, &new_rel).map_err(|e| CmdError::new(e.code, format!("{name}: {}", e.message)))
        })();
        match one {
            Ok(()) => report.moved += 1,
            Err(e) => report.failed.push(e.message),
        }
        task.add(1);
    }
    ws.write_db.lock().unwrap().move_folder_values(source_id, from, to)?;
    ws.reload_view_sorts();
    if report.failed.is_empty() { task.finish() } else { task.fail(format!("{} files failed", report.failed.len())) }
    Ok(report)
}

/// Renames a folder in place.
#[tauri::command]
pub async fn rename_folder(app: AppHandle, state: State<'_, AppState>, source_id: i64, path: String, name: String) -> CmdResult<FolderMoveReport> {
    let ws = workspace(&state)?;
    let registry = app.state::<AppState>().drivers.clone();
    let name = name.trim().to_string();
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\']) {
        return Err(CmdError::new("invalid_name", name));
    }
    let from = vp_driver::checked_components(&path)?.join("/");
    if from.is_empty() {
        return Err(CmdError::new("invalid_target", path));
    }
    let to = match from.rsplit_once('/') {
        Some((dir, _)) => format!("{dir}/{name}"),
        None => name,
    };
    blocking(move || relocate_folder(&ws, &registry, source_id, &from, &to)).await
}

/// Moves a folder into `target` (relative to the source root, `""` = root) of the same source.
#[tauri::command]
pub async fn move_folder(app: AppHandle, state: State<'_, AppState>, source_id: i64, path: String, target: String) -> CmdResult<FolderMoveReport> {
    let ws = workspace(&state)?;
    let registry = app.state::<AppState>().drivers.clone();
    let from = vp_driver::checked_components(&path)?.join("/");
    let target = vp_driver::checked_components(&target)?.join("/");
    if from.is_empty() {
        return Err(CmdError::new("invalid_target", path));
    }
    let name = crate::workspace::file_name(&from);
    let to = if target.is_empty() { name } else { format!("{target}/{name}") };
    blocking(move || relocate_folder(&ws, &registry, source_id, &from, &to)).await
}

/// Deletes every listed file inside a folder and forgets the items. Local folders left
/// empty are removed; files the library does not list stay where they are.
#[tauri::command]
pub async fn delete_folder(app: AppHandle, state: State<'_, AppState>, source_id: i64, path: String) -> CmdResult<DeleteReport> {
    let ws = workspace(&state)?;
    let registry = app.state::<AppState>().drivers.clone();
    let folder = vp_driver::checked_components(&path)?.join("/");
    if folder.is_empty() {
        return Err(CmdError::new("invalid_target", path));
    }
    blocking(move || remove_folder(&ws, &registry, source_id, &folder)).await
}

fn remove_folder(ws: &Workspace, registry: &vp_driver::DriverRegistry, source_id: i64, folder: &str) -> CmdResult<DeleteReport> {
    let ids = ws.read_db.lock().unwrap().folder_media(source_id, folder)?;
    let task = crate::tasks::begin("delete", folder, crate::tasks::Unit::Items, Some(ids.len() as u64));
    let mut report = DeleteReport { deleted: 0, failed: Vec::new() };
    for id in ids {
        if ws.closed.load(Ordering::Relaxed) {
            break;
        }
        match delete_one(ws, registry, id, &task) {
            Ok(()) => report.deleted += 1,
            Err(e) => report.failed.push(e.message),
        }
        task.add(1);
    }
    ws.write_db.lock().unwrap().delete_folder_values(source_id, folder)?;
    ws.reload_view_sorts();
    let source = ws.read_db.lock().unwrap().source(source_id)?;
    if let Some(source) = source
        && let Some(dir) = ws.driver(registry, &source)?.local_path(folder)
    {
        remove_empty_dirs(&dir);
    }
    if report.failed.is_empty() { task.finish() } else { task.fail(format!("{} files failed", report.failed.len())) }
    Ok(report)
}

/// Removes `dir` and the folders under it that are (or become) empty.
fn remove_empty_dirs(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            remove_empty_dirs(&e.path());
        }
    }
    let _ = std::fs::remove_dir(dir);
}

/// Copies items (any kind, from any source) into a folder in the background. A name that
/// is already taken there gets a number.
#[tauri::command]
pub fn export_media(app: AppHandle, state: State<'_, AppState>, ids: Vec<i64>, dest: String) -> CmdResult<()> {
    let ws = workspace(&state)?;
    let dest = PathBuf::from(dest);
    if !dest.is_dir() {
        return Err(CmdError::new("not_found", "the destination is not a folder"));
    }
    std::thread::spawn(move || {
        let jobs = ids
            .iter()
            .filter_map(|id| ws.read_db.lock().unwrap().media_location(*id).ok().flatten())
            .map(|loc| (loc, dest.clone()))
            .collect();
        export_to(&app.state::<AppState>().drivers, &ws, "", jobs, Vec::new());
    });
    Ok(())
}

/// Exports every item inside folder `folder` of source `source_id` (any depth) into a new
/// folder of the same name in `dest`, keeping the subfolders.
#[tauri::command]
pub fn export_folder(app: AppHandle, state: State<'_, AppState>, source_id: i64, folder: String, dest: String) -> CmdResult<()> {
    let ws = workspace(&state)?;
    let dest = PathBuf::from(dest);
    if !dest.is_dir() {
        return Err(CmdError::new("not_found", "the destination is not a folder"));
    }
    std::thread::spawn(move || {
        let registry = app.state::<AppState>().drivers.clone();
        match folder_export_jobs(&ws, source_id, &folder, &dest) {
            Ok(e) => export_to(&registry, &ws, &e.top, e.jobs, e.dirs),
            Err(e) => crate::tasks::begin("export", folder, crate::tasks::Unit::Items, None).fail(e.message),
        }
    });
    Ok(())
}

/// Items to copy, each with the folder it goes to.
type ExportJobs = Vec<(vp_db::MediaLocation, PathBuf)>;
/// Folders made by an export, with the source folder each stands for (to copy its dates).
type ExportDirs = Vec<(PathBuf, i64, String)>;

struct FolderExport {
    /// The exported folder's name (the source's for its root).
    top: String,
    jobs: ExportJobs,
    dirs: ExportDirs,
}

/// What exporting `folder` into `dest` copies where, below a new folder that is not taken
/// yet.
fn folder_export_jobs(ws: &Workspace, source_id: i64, folder: &str, dest: &Path) -> CmdResult<FolderExport> {
    let folder = folder.trim_matches('/');
    let top = match folder.rsplit('/').next().filter(|s| !s.is_empty()) {
        Some(name) => name.to_string(),
        None => ws.read_db.lock().unwrap().source(source_id)?.map(|s| s.name).unwrap_or_default(),
    };
    let safe = crate::shards::safe_name(&top, "folder");
    let mut root = dest.join(&safe);
    let mut n = 2;
    while root.exists() {
        root = dest.join(format!("{safe} ({n})"));
        n += 1;
    }
    let ids = ws.read_db.lock().unwrap().folder_media(source_id, folder)?;
    let mut dirs: ExportDirs = vec![(root.clone(), source_id, folder.to_string())];
    let mut seen: HashSet<PathBuf> = HashSet::from([root.clone()]);
    let jobs = ids
        .iter()
        .filter_map(|id| ws.read_db.lock().unwrap().media_location(*id).ok().flatten())
        .map(|loc| {
            // Subfolders below `folder`, each made safe as a path component.
            let inner = loc.rel_path.strip_prefix(folder).unwrap_or(&loc.rel_path).trim_start_matches('/');
            let mut dir = root.clone();
            let mut rel = folder.to_string();
            if let Some((parents, _)) = inner.rsplit_once('/') {
                for c in parents.split('/') {
                    dir = dir.join(crate::shards::safe_name(c, "folder"));
                    rel = if rel.is_empty() { c.to_string() } else { format!("{rel}/{c}") };
                    if seen.insert(dir.clone()) {
                        dirs.push((dir.clone(), source_id, rel.clone()));
                    }
                }
            }
            (loc, dir)
        })
        .collect();
    Ok(FolderExport { top, jobs, dirs })
}

/// The modified and created dates of `path` in its source, when the driver knows them.
fn source_dates(ws: &Workspace, registry: &vp_driver::DriverRegistry, source_id: i64, path: &str) -> Option<(Option<i64>, Option<i64>)> {
    let source = ws.read_db.lock().unwrap().source(source_id).ok()??;
    let e = ws.driver(registry, &source).ok()?.stat(path).ok()?;
    Some((e.modified_ms, e.created_ms))
}

/// Sets the modified (and accessed) and, where the system keeps one, created date of a
/// file or folder.
fn set_dates(path: &Path, modified_ms: Option<i64>, created_ms: Option<i64>) -> std::io::Result<()> {
    let at = |ms: i64| u64::try_from(ms).ok().map(|ms| std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms));
    let mut times = std::fs::FileTimes::new();
    if let Some(t) = modified_ms.and_then(at) {
        times = times.set_modified(t).set_accessed(t);
    }
    #[cfg(windows)]
    if let Some(t) = created_ms.and_then(at) {
        use std::os::windows::fs::FileTimesExt;
        times = times.set_created(t);
    }
    #[cfg(target_os = "macos")]
    if let Some(t) = created_ms.and_then(at) {
        use std::os::macos::fs::FileTimesExt;
        times = times.set_created(t);
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = created_ms;
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_WRITE_ATTRIBUTES; FILE_FLAG_BACKUP_SEMANTICS opens folders too.
        std::fs::OpenOptions::new().access_mode(0x100).custom_flags(0x0200_0000).open(path)?
    };
    #[cfg(not(windows))]
    let file = if path.is_dir() { std::fs::File::open(path)? } else { std::fs::OpenOptions::new().write(true).open(path)? };
    file.set_times(times)
}

/// Copies each item into its folder (made as needed) as task `export`; a name already
/// taken gets a number. With `export.keep_dates` the copies, and then the folders in
/// `dirs`, take the originals' dates.
fn export_to(registry: &vp_driver::DriverRegistry, ws: &Workspace, label: &str, jobs: ExportJobs, dirs: ExportDirs) {
    let _download = crate::cloud::allow(None);
    let keep_dates = crate::recent::cached_app_settings().export.keep_dates;
    {
        let cancel = Arc::new(AtomicBool::new(false));
        let task = crate::tasks::begin_with_cancel("export", label, crate::tasks::Unit::Bytes, None, Some(cancel.clone()));
        task.set(0, Some(jobs.iter().map(|(l, _)| l.size).sum()));
        let mut failed = 0usize;
        let mut buf = vec![0u8; 1024 * 1024];
        for (loc, dir) in jobs {
            if cancel.load(Ordering::Relaxed) || ws.closed.load(Ordering::Relaxed) {
                return task.cancelled();
            }
            let name = crate::shards::safe_name(&crate::workspace::file_name(&loc.rel_path), "file");
            task.detail(&name);
            if std::fs::create_dir_all(&dir).is_err() {
                failed += 1;
                continue;
            }
            let (stem, ext) = match name.rsplit_once('.') {
                Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
                _ => (name.clone(), String::new()),
            };
            let mut target = dir.join(&name);
            let mut n = 2;
            while target.exists() {
                target = dir.join(format!("{stem} ({n}){ext}"));
                n += 1;
            }
            let one = (|| -> CmdResult<()> {
                let reader = ws.open_media(registry, &loc)?;
                let mut out = std::fs::File::create(&target)?;
                let mut off = 0u64;
                while off < reader.len() {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(CmdError::new("cancelled", "cancelled"));
                    }
                    let got = reader.read_full_at(off, &mut buf)?;
                    if got == 0 {
                        break;
                    }
                    std::io::Write::write_all(&mut out, &buf[..got])?;
                    off += got as u64;
                    task.add(got as u64);
                }
                drop(out);
                if keep_dates && let Some((modified, created)) = source_dates(ws, registry, loc.source_id, &loc.rel_path) {
                    // A date that cannot be set does not undo the copy.
                    let _ = set_dates(&target, modified, created);
                }
                Ok(())
            })();
            if let Err(e) = one {
                let _ = std::fs::remove_file(&target);
                if e.code == "cancelled" {
                    return task.cancelled();
                }
                failed += 1;
            }
        }
        // Last: copying into a folder changes its modified date.
        if keep_dates {
            for (dir, source_id, rel) in dirs {
                if dir.is_dir()
                    && let Some((modified, created)) = source_dates(ws, registry, source_id, &rel)
                {
                    let _ = set_dates(&dir, modified, created);
                }
            }
        }
        if failed > 0 { task.fail(format!("{failed} files failed")) } else { task.finish() }
    }
}

#[cfg(test)]
mod folder_tests {
    use super::*;
    use vp_driver::DriverRegistry;

    fn jpeg() -> Vec<u8> {
        let img = image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([x as u8, y as u8, 128]));
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
        out
    }

    /// A HEIF file that did not get a thumbnail, only with `VP_TEST_HEIC=<file>`: the
    /// thumbnail and display copy paths, step by step.
    #[test]
    fn heic_from_env_gets_a_thumbnail() {
        let Some(file) = std::env::var_os("VP_TEST_HEIC") else { return };
        let bytes = std::fs::read(&file).unwrap();
        eprintln!("built-in decoder: {:?}", vp_thumb::generate(&bytes, &Default::default()).err());
        eprintln!("looks like HEIF: {}", crate::heif::looks_like_heif(&bytes));
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Lib.vpbun");
        let ws = Workspace::create(&root, "Lib").unwrap();
        let media = root.join("media");
        std::fs::create_dir_all(media.join("a")).unwrap();
        std::fs::write(media.join("a/x.heic"), &bytes).unwrap();
        let registry = DriverRegistry::with_builtin();
        let (driver, rel) = ws.source_root_for(&media);
        let src = ws
            .write_db
            .lock()
            .unwrap()
            .add_source(&NewSource { name: "media".into(), driver, config: serde_json::json!({}), root: rel })
            .unwrap();
        let source = ws.read_db.lock().unwrap().source(src).unwrap().unwrap();
        let drv = ws.driver(&registry, &source).unwrap();
        let settings = ws.settings.read().unwrap().scan.clone();
        let cancel = AtomicBool::new(false);
        vp_scan::Scanner { db: &ws.write_db, driver: drv.as_ref(), settings: &settings, source_id: src, include_nonmedia: false, now_ms: 1, cancel: &cancel, added_times: None }
            .run(&mut |_| {})
            .unwrap();
        let id = ws.read_db.lock().unwrap().folder_media(src, "a").unwrap()[0];
        let loc = ws.read_db.lock().unwrap().media_location(id).unwrap().unwrap();
        eprintln!("kind {:?}, size {}, ffmpeg {:?}", loc.kind, loc.size, ws.ffmpeg().map(|f| f.ffmpeg));
        if let Some(ff) = ws.ffmpeg() {
            let r = ff.image(vp_media::Input::File(media.join("a/x.heic")));
            eprintln!("ffmpeg file: {:?}", r.as_ref().map(|b| b.len()).map_err(|e| e.to_string()));
            if let Ok(bmp) = r {
                eprintln!("bmp decode: {:?}", vp_thumb::generate(&bmp, &Default::default()).map(|t| (t.width, t.height)).err());
            }
            // Shares and shards hand FFmpeg a stream instead of a file.
            let reader = ws.open_media(&registry, &loc).unwrap();
            let r = ff.image(vp_media::Input::Stream(Box::new(vp_driver::ReaderStream::new(reader))));
            // Some HEIF files only open as a file (encrypted shards never give FFmpeg one).
            eprintln!("ffmpeg stream: {:?}", r.as_ref().map(|b| b.len()).map_err(|e| e.to_string()));
        }
        let t = ws.thumbnail(&registry, id);
        eprintln!("thumbnail: {:?}", t.as_ref().map(|o| o.as_ref().map(|(d, m)| (d.len(), m.clone()))).map_err(|e| e.message.clone()));
        assert!(matches!(t, Ok(Some(_))));
    }

    /// Folder rename, move and delete on a local folder; HEIC thumbnails when FFmpeg is found.
    #[test]
    fn folder_operations_and_heic() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Lib.vpbun");
        let ws = Workspace::create(&root, "Lib").unwrap();
        let media = root.join("media");
        std::fs::create_dir_all(media.join("trip/day1/deep")).unwrap();
        std::fs::write(media.join("trip/day1/a.jpg"), jpeg()).unwrap();
        std::fs::write(media.join("trip/day1/deep/b.jpg"), jpeg()).unwrap();
        std::fs::write(media.join("trip/day1/notes.txt"), b"not listed").unwrap();
        std::fs::write(media.join("trip/c.jpg"), jpeg()).unwrap();
        let heic = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../crates/vp-media/testdata/grid.heic")).unwrap();
        std::fs::write(media.join("trip/phone.heic"), heic).unwrap();

        let registry = DriverRegistry::with_builtin();
        let (driver, rel) = ws.source_root_for(&media);
        let src = ws
            .write_db
            .lock()
            .unwrap()
            .add_source(&NewSource { name: "media".into(), driver, config: serde_json::json!({}), root: rel })
            .unwrap();
        let source = ws.read_db.lock().unwrap().source(src).unwrap().unwrap();
        let drv = ws.driver(&registry, &source).unwrap();
        let settings = ws.settings.read().unwrap().scan.clone();
        let cancel = AtomicBool::new(false);
        vp_scan::Scanner {
            db: &ws.write_db,
            driver: drv.as_ref(),
            settings: &settings,
            source_id: src,
            include_nonmedia: false,
            now_ms: 1,
            cancel: &cancel,
            added_times: None,
        }
        .run(&mut |_| {})
        .unwrap();
        let ids = ws.read_db.lock().unwrap().folder_media(src, "trip/day1").unwrap();
        assert_eq!(ids.len(), 2);
        let tag = vp_db::FolderEdit::Add(vp_db::ExtValue::Text("trip".into()));
        ws.write_db.lock().unwrap().edit_folder_values(src, "trip/day1", "x.tags", &tag, true).unwrap();

        // HEIC (a tiled grid, like phone photos) gets a thumbnail through FFmpeg.
        if ws.ffmpeg().is_some() {
            let id = ws.read_db.lock().unwrap().folder_samples(src, "trip", 10).unwrap();
            let heic = id.into_iter().find(|i| {
                ws.read_db.lock().unwrap().media_location(*i).unwrap().unwrap().rel_path.ends_with(".heic")
            });
            let (data, mime) = ws.thumbnail(&registry, heic.expect("heic listed")).unwrap().expect("heic thumbnail");
            assert_eq!(mime, "image/jpeg");
            let t = image::load_from_memory(&data).unwrap();
            assert_eq!(t.width(), t.height(), "all four tiles");
        }

        // Export: a new folder named like the exported one, subfolders kept; again → "(2)".
        // The copies (and their folders) keep the originals' dates.
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000);
        set_dates(&media.join("trip/day1/a.jpg"), Some(1_500_000_000_000), Some(1_400_000_000_000)).unwrap();
        set_dates(&media.join("trip/day1/deep"), Some(1_500_000_000_000), None).unwrap();
        let out = tempfile::tempdir().unwrap();
        let e = folder_export_jobs(&ws, src, "trip", out.path()).unwrap();
        assert_eq!(e.top, "trip");
        export_to(&registry, &ws, &e.top, e.jobs, e.dirs);
        for f in ["trip/day1/a.jpg", "trip/day1/deep/b.jpg", "trip/c.jpg", "trip/phone.heic"] {
            assert!(out.path().join(f).is_file(), "{f} exported");
        }
        assert_eq!(std::fs::read(out.path().join("trip/day1/a.jpg")).unwrap(), jpeg());
        assert!(!out.path().join("trip/day1/notes.txt").exists(), "unlisted files stay");
        let copied = std::fs::metadata(out.path().join("trip/day1/a.jpg")).unwrap();
        assert_eq!(copied.modified().unwrap(), old);
        #[cfg(windows)]
        assert_eq!(copied.created().unwrap(), std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_400_000_000));
        assert_eq!(std::fs::metadata(out.path().join("trip/day1/deep")).unwrap().modified().unwrap(), old);
        let e = folder_export_jobs(&ws, src, "trip/day1", out.path()).unwrap();
        export_to(&registry, &ws, "day1", e.jobs, e.dirs);
        assert!(out.path().join("day1/deep/b.jpg").is_file());
        let e = folder_export_jobs(&ws, src, "trip/day1", out.path()).unwrap();
        export_to(&registry, &ws, "day1", e.jobs, e.dirs);
        assert!(out.path().join("day1 (2)/a.jpg").is_file());

        // Rename: the folder moves as a whole (unlisted files too); items keep their ids.
        let r = relocate_folder(&ws, &registry, src, "trip/day1", "trip/first").unwrap();
        assert_eq!(r.moved, 2);
        assert!(media.join("trip/first/notes.txt").is_file());
        assert!(!media.join("trip/day1").exists());
        let mut moved = ws.read_db.lock().unwrap().folder_media(src, "trip/first").unwrap();
        moved.sort();
        let mut before = ids.clone();
        before.sort();
        assert_eq!(moved, before);
        let deep = ws.read_db.lock().unwrap().media_location(before[1]).unwrap().unwrap();
        assert!(deep.rel_path.starts_with("trip/first/"));
        // Folder values follow, the subfolder's too.
        assert!(ws.read_db.lock().unwrap().folder_values(src, "trip/day1").unwrap().is_empty());
        assert_eq!(ws.read_db.lock().unwrap().folder_values(src, "trip/first/deep").unwrap()["x.tags"].len(), 1);

        // Never into itself; never over an existing folder.
        assert_eq!(relocate_folder(&ws, &registry, src, "trip", "trip/first/x").unwrap_err().code, "invalid_target");
        std::fs::create_dir_all(media.join("taken")).unwrap();
        assert_eq!(relocate_folder(&ws, &registry, src, "trip/first", "taken").unwrap_err().code, "exists");

        // Move to another parent.
        relocate_folder(&ws, &registry, src, "trip/first", "archive/first").unwrap();
        assert!(media.join("archive/first/deep/b.jpg").is_file());
        assert_eq!(ws.read_db.lock().unwrap().child_folders(src, "archive").unwrap(), [("first".to_string(), 2)]);

        // Delete: listed files and their items go, unlisted files and their folder stay.
        let r = remove_folder(&ws, &registry, src, "archive/first").unwrap();
        assert_eq!((r.deleted, r.failed.len()), (2, 0));
        assert!(ws.read_db.lock().unwrap().folder_media(src, "archive").unwrap().is_empty());
        assert!(ws.read_db.lock().unwrap().folder_values(src, "archive/first").unwrap().is_empty());
        assert!(!media.join("archive/first/deep").exists(), "emptied folders are removed");
        assert!(media.join("archive/first/notes.txt").is_file());
    }
}

#[cfg(test)]
mod still_tests {
    #[test]
    fn still_names() {
        assert_eq!(super::still_name("a/clip.mp4", 83_456, |_| false), "a/clip_00-01-23.456.jpg");
        assert_eq!(super::still_name("v.mkv", 3_600_000 + 5, |p| p == "v_01-00-00.005.jpg"), "v_01-00-00.005 (2).jpg");
    }
}
