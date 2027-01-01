//! Video projects of the Pro editor (`vp_core::project`): kept as one small file each in
//! the bundle's `projects/` folder (encrypted in a locked bundle), never as media items, so
//! the library does not list them. A project links to library items; only exporting one
//! copies files, into a folder that can be edited elsewhere and imported again.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, State};
use vp_core::MediaKind;
use vp_core::project::{Asset, AssetKind, PROJECT_VERSION, Project, TrackKind};
use vp_crypto::BundleKey;
use vp_db::MediaLocation;
use vp_driver::DriverRegistry;

use crate::AppState;
use crate::commands::blocking;
use crate::error::{CmdError, CmdResult};
use crate::tasks::{self, Unit};
use crate::workspace::{Workspace, now_ms};

const EXT: &str = "vproj";
const EXT_ENC: &str = "vproj.enc";
const LABEL: &[u8] = b"project";
/// Files of an exported project folder.
const EXPORT_FILE: &str = "project.json";
const EXPORT_MEDIA: &str = "media";
/// Longest edge of the copy a render makes of a picture.
const MAX_PICTURE_EDGE: f64 = if cfg!(target_os = "android") { 4096.0 } else { 8192.0 };

fn workspace(state: &AppState) -> CmdResult<Arc<Workspace>> {
    state.workspace.read().unwrap().clone().ok_or_else(|| CmdError::new("no_bundle", "no bundle is open"))
}

// ---------------------------------------------------------------- files

fn dir(root: &Path) -> PathBuf {
    root.join(vp_bundle::PROJECTS_DIR)
}

/// Uids name files, so only what [`new_uid`] makes is accepted.
fn check_uid(uid: &str) -> CmdResult<()> {
    if (8..=64).contains(&uid.len()) && uid.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(CmdError::new("invalid", "not a project id"))
    }
}

fn new_uid() -> CmdResult<String> {
    vp_crypto::random_hex(16).map_err(|e| CmdError::new("internal", e))
}

fn file_of(root: &Path, uid: &str, sealed: bool) -> PathBuf {
    dir(root).join(format!("{uid}.{}", if sealed { EXT_ENC } else { EXT }))
}

fn write_file(root: &Path, uid: &str, json: &[u8], key: Option<&BundleKey>) -> CmdResult<()> {
    std::fs::create_dir_all(dir(root))?;
    let data = match key {
        Some(k) => vp_crypto::seal(k, json, LABEL)?,
        None => json.to_vec(),
    };
    Ok(vp_driver::local::write_atomic(&file_of(root, uid, key.is_some()), &data)?)
}

fn read_file(root: &Path, uid: &str, key: Option<&BundleKey>) -> CmdResult<Vec<u8>> {
    let data = std::fs::read(file_of(root, uid, key.is_some())).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => CmdError::new("not_found", "the project is gone"),
        _ => e.into(),
    })?;
    match key {
        Some(k) => Ok(vp_crypto::open(k, &data, LABEL)?),
        None => Ok(data),
    }
}

/// Uids of the stored projects, plain or sealed.
fn uids(root: &Path, sealed: bool) -> Vec<String> {
    let suffix = format!(".{}", if sealed { EXT_ENC } else { EXT });
    let Ok(entries) = std::fs::read_dir(dir(root)) else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(&suffix)).map(str::to_string))
        .filter(|u| check_uid(u).is_ok())
        .collect()
}

/// Writes every project again for a lock change (sealed with `to`, or plain). The files
/// `from` could read stay until [`remove_files`].
pub fn convert_files(root: &Path, from: Option<&BundleKey>, to: Option<&BundleKey>) -> CmdResult<()> {
    for uid in uids(root, from.is_some()) {
        write_file(root, &uid, &read_file(root, &uid, from)?, to)?;
    }
    Ok(())
}

/// Removes the plain (or the sealed) project files a lock change left behind.
pub fn remove_files(root: &Path, plain: bool) -> std::io::Result<()> {
    for uid in uids(root, !plain) {
        std::fs::remove_file(file_of(root, &uid, !plain))?;
    }
    Ok(())
}

fn parse(json: &[u8]) -> CmdResult<Project> {
    let p: Project = serde_json::from_slice(json).map_err(|e| CmdError::new("invalid_project", e))?;
    if p.version > PROJECT_VERSION {
        return Err(CmdError::new("project_too_new", format!("project version {} is newer than this app supports", p.version)));
    }
    Ok(p)
}

fn load(ws: &Workspace, uid: &str) -> CmdResult<Project> {
    check_uid(uid)?;
    let mut p = parse(&read_file(&ws.bundle.root, uid, ws.key.as_ref())?)?;
    p.uid = uid.to_string();
    Ok(p)
}

fn store(ws: &Workspace, p: &mut Project) -> CmdResult<()> {
    if !ws.autosave() {
        return Err(CmdError::new("read_only", "projects cannot be changed in a bundle opened without autosave"));
    }
    if p.uid.is_empty() {
        p.uid = new_uid()?;
    }
    check_uid(&p.uid)?;
    p.version = PROJECT_VERSION;
    p.modified_ms = now_ms();
    if p.created_ms == 0 {
        p.created_ms = p.modified_ms;
    }
    write_file(&ws.bundle.root, &p.uid, &serde_json::to_vec(p)?, ws.key.as_ref())
}

// ---------------------------------------------------------------- links to library items

/// The library item an asset links to: the one at its path, or the same one after it was
/// moved or renamed in the app. Ids alone are not trusted: a deleted item's can be reused.
fn resolve(ws: &Workspace, a: &Asset) -> CmdResult<Option<(i64, MediaLocation)>> {
    let db = ws.read_db.lock().unwrap();
    if let Some(source) = a.source_id
        && let Some(id) = db.media_at(source, &a.rel_path)?
        && let Some(loc) = db.media_location(id)?
    {
        return Ok(Some((id, loc)));
    }
    if let Some(id) = a.media_id
        && let Some(loc) = db.media_location(id)?
        && loc.size == a.size
        && db.media_at(loc.source_id, &loc.rel_path)? == Some(id)
    {
        return Ok(Some((id, loc)));
    }
    Ok(None)
}

/// Points an asset at item `id`.
fn link(a: &mut Asset, id: i64, loc: &MediaLocation) {
    a.media_id = Some(id);
    a.source_id = Some(loc.source_id);
    a.rel_path = loc.rel_path.clone();
    a.name = crate::workspace::file_name(&loc.rel_path);
    a.size = loc.size;
}

/// Updates the links of moved items and returns the assets whose files are gone.
fn relink(ws: &Workspace, p: &mut Project) -> CmdResult<Vec<u32>> {
    let mut missing = Vec::new();
    for a in &mut p.assets {
        match resolve(ws, a)? {
            Some((id, loc)) => link(a, id, &loc),
            None => {
                a.media_id = None;
                missing.push(a.id);
            }
        }
    }
    Ok(missing)
}

fn is_audio(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    crate::recent::cached_app_settings().pro.audio_extensions.iter().any(|e| e.eq_ignore_ascii_case(&ext))
}

// ---------------------------------------------------------------- commands: list, load, save

#[derive(Serialize)]
pub struct ProjectRow {
    uid: String,
    name: String,
    created_ms: i64,
    modified_ms: i64,
    duration_ms: f64,
    width: u32,
    height: u32,
    clips: usize,
    /// Item whose thumbnail stands for the project.
    thumb: Option<i64>,
    /// The item the project was started from.
    origin: Option<i64>,
    /// Files that are gone.
    missing: usize,
    /// The file could not be read (a newer version, damaged): only listed.
    error: Option<String>,
}

fn row(ws: &Workspace, uid: &str) -> ProjectRow {
    let read = load(ws, uid).and_then(|mut p| relink(ws, &mut p).map(|m| (p, m.len())));
    match read {
        Ok((p, missing)) => {
            let media = |id: u32| p.asset(id).and_then(|a| a.media_id);
            let first = p.tracks.iter().filter(|t| t.kind == TrackKind::Visual).flat_map(|t| &t.clips);
            ProjectRow {
                uid: uid.into(),
                name: p.name.clone(),
                created_ms: p.created_ms,
                modified_ms: p.modified_ms,
                duration_ms: p.duration_ms(),
                width: p.output.width,
                height: p.output.height,
                clips: p.tracks.iter().map(|t| t.clips.len()).sum(),
                thumb: first.min_by(|a, b| a.start_ms.total_cmp(&b.start_ms)).and_then(|c| media(c.asset)),
                origin: p.origin.and_then(media),
                missing,
                error: None,
            }
        }
        Err(e) => ProjectRow {
            uid: uid.into(),
            name: String::new(),
            created_ms: 0,
            modified_ms: 0,
            duration_ms: 0.0,
            width: 0,
            height: 0,
            clips: 0,
            thumb: None,
            origin: None,
            missing: 0,
            error: Some(e.message),
        },
    }
}

/// Every project, last changed first.
#[tauri::command]
pub async fn project_list(state: State<'_, AppState>) -> CmdResult<Vec<ProjectRow>> {
    let ws = workspace(&state)?;
    blocking(move || {
        let mut rows: Vec<ProjectRow> = uids(&ws.bundle.root, ws.key.is_some()).iter().map(|u| row(&ws, u)).collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r.modified_ms));
        Ok(rows)
    })
    .await
}

#[derive(Serialize)]
pub struct LoadedProject {
    project: Project,
    /// Assets whose files are gone.
    missing: Vec<u32>,
}

#[tauri::command]
pub async fn project_load(state: State<'_, AppState>, uid: String) -> CmdResult<LoadedProject> {
    let ws = workspace(&state)?;
    blocking(move || {
        let mut project = load(&ws, &uid)?;
        let missing = relink(&ws, &mut project)?;
        Ok(LoadedProject { project, missing })
    })
    .await
}

/// Saves a project (a new one when its uid is empty) and returns its uid.
#[tauri::command]
pub async fn project_save(state: State<'_, AppState>, project: Project) -> CmdResult<String> {
    let ws = workspace(&state)?;
    blocking(move || {
        let mut p = project;
        store(&ws, &mut p)?;
        Ok(p.uid)
    })
    .await
}

#[tauri::command]
pub async fn project_delete(state: State<'_, AppState>, uid: String) -> CmdResult<()> {
    let ws = workspace(&state)?;
    blocking(move || {
        check_uid(&uid)?;
        if !ws.autosave() {
            return Err(CmdError::new("read_only", "projects cannot be deleted in a bundle opened without autosave"));
        }
        Ok(std::fs::remove_file(file_of(&ws.bundle.root, &uid, ws.key.is_some()))?)
    })
    .await
}

#[derive(Serialize)]
pub struct AssetInfo {
    asset: Asset,
    /// Frames per second of a video, when known.
    frame_rate: Option<f64>,
}

/// Library item `id` as something a project can use (its `id` is left for the caller).
/// Lengths and sizes nothing here can read stay empty; the UI then measures them.
#[tauri::command]
pub async fn project_asset(app: AppHandle, state: State<'_, AppState>, id: i64) -> CmdResult<AssetInfo> {
    let ws = workspace(&state)?;
    blocking(move || {
        let drivers = app.state::<AppState>().drivers.clone();
        asset_info(&ws, &drivers, id)
    })
    .await
}

fn asset_info(ws: &Workspace, drivers: &DriverRegistry, id: i64) -> CmdResult<AssetInfo> {
    let loc = ws.read_db.lock().unwrap().media_location(id)?.ok_or_else(|| CmdError::new("not_found", "item"))?;
    let brief = ws.read_db.lock().unwrap().media_brief(&[id])?.into_iter().next();
    let mut a = Asset::default();
    link(&mut a, id, &loc);
    let mut frame_rate = None;
    a.kind = match loc.kind {
        MediaKind::Image => AssetKind::Image,
        MediaKind::Video => AssetKind::Video,
        MediaKind::NonMedia if is_audio(&loc.rel_path) => AssetKind::Audio,
        MediaKind::NonMedia => return Err(CmdError::new("unsupported", "not a picture, video or sound file")),
    };
    if let Some(b) = &brief {
        (a.width, a.height, a.duration_ms) = (b.width, b.height, b.duration_ms.map(|d| d as f64));
    }
    let probe = match a.kind {
        AssetKind::Image => None,
        AssetKind::Video => ws.probe_video(drivers, id)?,
        AssetKind::Audio => match ws.ffmpeg() {
            Some(ff) => ff.probe(ws.media_input(drivers, &loc)?).ok(),
            None => ws.os_media_path(drivers, &loc)?.and_then(|p| crate::platform::probe(&p)).map(|p| p.to_probe()),
        },
    };
    match probe {
        Some(p) => {
            a.has_audio = p.audio_codec.is_some() || a.kind == AssetKind::Audio;
            a.duration_ms = p.duration_ms.map(|d| d as f64).or(a.duration_ms);
            if a.kind == AssetKind::Video {
                (a.width, a.height) = (p.width.or(a.width), p.height.or(a.height));
                frame_rate = p.frame_rate;
            }
        }
        None => a.has_audio = a.kind != AssetKind::Image,
    }
    Ok(AssetInfo { asset: a, frame_rate })
}

// ---------------------------------------------------------------- export and import

/// A name no file in `dir` has: `clip.mp4`, `clip (2).mp4`, ...
fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    let mut out = name.to_string();
    let mut n = 2;
    while taken(&out) {
        out = format!("{stem} ({n}){ext}");
        n += 1;
    }
    out
}

/// Copies a stream, hashing it. `step` is told how much was copied and says whether to go on.
fn copy_hashed(from: &mut dyn Read, to: &mut dyn Write, step: &mut dyn FnMut(u64) -> bool) -> CmdResult<String> {
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = from.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        to.write_all(&buf[..n])?;
        if !step(n as u64) {
            return Err(CmdError::new("cancelled", "cancelled"));
        }
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Removes a folder being made unless it was finished.
struct Unfinished(Option<PathBuf>);

impl Drop for Unfinished {
    fn drop(&mut self) {
        if let Some(p) = &self.0 {
            let _ = std::fs::remove_dir_all(p);
        }
    }
}

#[derive(Serialize)]
pub struct ExportedProject {
    path: String,
    /// Names of files that are gone and could not be included.
    missing: Vec<String>,
}

/// Copies project `uid` with every file it uses into a new folder in `dest`.
#[tauri::command]
pub async fn project_export(app: AppHandle, state: State<'_, AppState>, uid: String, dest: String) -> CmdResult<ExportedProject> {
    let ws = workspace(&state)?;
    blocking(move || {
        let drivers = app.state::<AppState>().drivers.clone();
        export(&ws, &drivers, &uid, Path::new(&dest))
    })
    .await
}

fn export(ws: &Workspace, drivers: &DriverRegistry, uid: &str, dest: &Path) -> CmdResult<ExportedProject> {
    if !dest.is_dir() {
        return Err(CmdError::new("not_found", "the destination is not a folder"));
    }
    let mut p = load(ws, uid)?;
    let used: HashSet<u32> = p.tracks.iter().flat_map(|t| &t.clips).map(|c| c.asset).chain(p.origin).collect();
    p.assets.retain(|a| used.contains(&a.id));
    let mut found: HashMap<u32, (i64, MediaLocation)> = HashMap::new();
    let mut missing = Vec::new();
    for a in &p.assets {
        match resolve(ws, a)? {
            Some(f) => drop(found.insert(a.id, f)),
            None => missing.push(a.name.clone()),
        }
    }
    let name = crate::shards::safe_name(&p.name, "project");
    let folder = dest.join(free_name(&name, |n| dest.join(n).exists()));
    let media = folder.join(EXPORT_MEDIA);
    std::fs::create_dir_all(&media)?;
    let mut guard = Unfinished(Some(folder.clone()));
    let cancel = Arc::new(AtomicBool::new(false));
    let total = found.values().map(|(_, l)| l.size).sum();
    let task = tasks::begin_with_cancel("project_export", &p.name, Unit::Bytes, Some(total), Some(cancel.clone()));
    let _download = crate::cloud::allow(None);
    let result = (|| {
        // The same item used as two assets is copied once.
        let mut copied: HashMap<i64, (String, String)> = HashMap::new();
        for a in &mut p.assets {
            if let Some((id, loc)) = found.get(&a.id) {
                if !copied.contains_key(id) {
                    let base = crate::shards::safe_name(&crate::workspace::file_name(&loc.rel_path), "file");
                    let file = free_name(&base, |n| media.join(n).exists());
                    task.detail(file.clone());
                    let mut reader = vp_driver::ReaderStream::new(ws.open_media(drivers, loc)?);
                    let mut out = std::fs::File::create(media.join(&file))?;
                    let sha = copy_hashed(&mut reader, &mut out, &mut |n| {
                        task.add(n);
                        !cancel.load(Ordering::Relaxed)
                    })?;
                    out.sync_all()?;
                    copied.insert(*id, (format!("{EXPORT_MEDIA}/{file}"), sha));
                }
                let (file, sha) = copied[id].clone();
                (a.file, a.sha256) = (Some(file), Some(sha));
            }
            // Ids and paths mean nothing in another library.
            (a.media_id, a.source_id, a.rel_path) = (None, None, String::new());
        }
        p.uid.clear();
        vp_driver::local::write_atomic(&folder.join(EXPORT_FILE), &serde_json::to_vec_pretty(&p)?)?;
        Ok(())
    })();
    finish(&task, &result);
    result?;
    guard.0 = None;
    Ok(ExportedProject { path: folder.display().to_string(), missing })
}

fn finish<T>(task: &tasks::Task, r: &CmdResult<T>) {
    match r {
        Ok(_) => task.finish(),
        Err(e) if e.code == "cancelled" => task.cancelled(),
        Err(e) => {
            crate::applog::warn("projects", &e.message);
            task.fail(e.message.clone());
        }
    }
}

#[derive(Serialize)]
pub struct ImportedProject {
    uid: String,
    copied: usize,
    /// Files the library already had: linked instead of copied.
    linked: usize,
    missing: Vec<String>,
}

/// Imports an exported project folder. Its files are copied into `folder` of source
/// `source_id`, except those the library already has.
#[tauri::command]
pub async fn project_import(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    source_id: i64,
    folder: String,
) -> CmdResult<ImportedProject> {
    let ws = workspace(&state)?;
    blocking(move || {
        let drivers = app.state::<AppState>().drivers.clone();
        import(&ws, &drivers, Path::new(&path), source_id, &folder)
    })
    .await
}

/// A file named by an exported project, which may come from anywhere: only a plain file
/// inside the project's own folder.
fn inside(root: &Path, file: &str) -> CmdResult<Option<PathBuf>> {
    let mut p = root.to_path_buf();
    p.extend(vp_driver::checked_components(file)?);
    let (Ok(real), Ok(root)) = (std::fs::canonicalize(&p), std::fs::canonicalize(root)) else { return Ok(None) };
    Ok((real.starts_with(root) && real.is_file()).then_some(real))
}

fn import(ws: &Workspace, drivers: &DriverRegistry, path: &Path, source_id: i64, folder: &str) -> CmdResult<ImportedProject> {
    if !ws.autosave() {
        return Err(CmdError::new("read_only", "projects cannot be imported into a bundle opened without autosave"));
    }
    let json = std::fs::read(path.join(EXPORT_FILE)).map_err(|_| CmdError::new("not_a_project", "there is no exported project in this folder"))?;
    let mut p = parse(&json)?;
    let mut files = Vec::new();
    for a in &p.assets {
        files.push(match &a.file {
            Some(f) => inside(path, f)?,
            None => None,
        });
    }
    let source = ws.read_db.lock().unwrap().source(source_id)?.ok_or_else(|| CmdError::new("not_found", "source"))?;
    let driver = ws.driver(drivers, &source)?;
    let folder = vp_driver::checked_components(folder)?.join("/");
    let size = |f: &PathBuf| f.metadata().map(|m| m.len()).unwrap_or(0);
    let cancel = Arc::new(AtomicBool::new(false));
    let total = files.iter().flatten().map(size).sum::<u64>() * 2;
    let task = tasks::begin_with_cancel("project_import", &p.name, Unit::Bytes, Some(total), Some(cancel.clone()));
    let mut out = ImportedProject { uid: String::new(), copied: 0, linked: 0, missing: Vec::new() };
    let result = (|| {
        let step = |n: u64| {
            task.add(n);
            !cancel.load(Ordering::Relaxed)
        };
        for (a, file) in p.assets.iter_mut().zip(&files) {
            (a.media_id, a.source_id, a.rel_path) = (None, None, String::new());
            (a.file, a.sha256) = (None, None);
            let Some(file) = file else {
                out.missing.push(a.name.clone());
                continue;
            };
            task.detail(a.name.clone());
            let len = size(file);
            let sha = copy_hashed(&mut std::fs::File::open(file)?, &mut std::io::sink(), &mut { step })?;
            let mut id = None;
            let same = ws.read_db.lock().unwrap().media_of_size(len)?;
            for other in same {
                let Some(loc) = ws.read_db.lock().unwrap().media_location(other)? else { continue };
                // One that cannot be read now (a drive that is away) is not the same file.
                let Ok(reader) = ws.open_media(drivers, &loc) else { continue };
                let go = &mut |_| !cancel.load(Ordering::Relaxed);
                match copy_hashed(&mut vp_driver::ReaderStream::new(reader), &mut std::io::sink(), go) {
                    Ok(s) if s == sha => {
                        id = Some(other);
                        break;
                    }
                    Err(e) if e.code == "cancelled" => return Err(e),
                    _ => {}
                }
            }
            let id = match id {
                Some(id) => {
                    out.linked += 1;
                    task.add(len);
                    id
                }
                None => {
                    if !driver.capabilities().write {
                        return Err(CmdError::new("read_only", "this source cannot be written to"));
                    }
                    let base = crate::shards::safe_name(&crate::workspace::file_name(&a.name), "file");
                    let join = |n: &str| if folder.is_empty() { n.to_string() } else { format!("{folder}/{n}") };
                    let rel = join(&free_name(&base, |n| driver.stat(&join(n)).is_ok()));
                    match driver.local_path(&rel) {
                        Some(target) => {
                            if let Some(d) = target.parent() {
                                std::fs::create_dir_all(d)?;
                            }
                            let part = crate::edit::Temp::new(crate::edit::part_path(&target));
                            let mut w = std::fs::File::create(part.path())?;
                            copy_hashed(&mut std::fs::File::open(file)?, &mut w, &mut { step })?;
                            drop(w);
                            crate::edit::finish_part(part.path(), &target)?;
                        }
                        None => {
                            let data = std::fs::read(file)?;
                            driver.write(&rel, &data).map_err(|e| CmdError::new("driver", format!("{rel}: {e}")))?;
                            task.add(len);
                        }
                    }
                    out.copied += 1;
                    let kind = match a.kind {
                        AssetKind::Video => MediaKind::Video,
                        AssetKind::Image => MediaKind::Image,
                        AssetKind::Audio => MediaKind::NonMedia,
                    };
                    ws.write_db.lock().unwrap().add_written(source_id, &rel, kind, len, now_ms())?
                }
            };
            let loc = ws.read_db.lock().unwrap().media_location(id)?.ok_or_else(|| CmdError::new("not_found", "item"))?;
            link(a, id, &loc);
        }
        p.uid.clear();
        store(ws, &mut p)
    })();
    finish(&task, &result);
    result?;
    out.uid = p.uid;
    Ok(out)
}

// ---------------------------------------------------------------- rendering

/// Renders a project into an MP4 in `folder` of source `source_id` and returns the new item.
#[tauri::command]
pub async fn project_render(
    app: AppHandle,
    state: State<'_, AppState>,
    project: Project,
    source_id: i64,
    folder: String,
    name: String,
) -> CmdResult<i64> {
    let ws = workspace(&state)?;
    blocking(move || {
        // FFmpeg reads what is not a plain file through the loopback server.
        let _ = crate::media_server::start(&app);
        let drivers = app.state::<AppState>().drivers.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let task = tasks::begin_with_cancel("render", &project.name, Unit::Permille, Some(1000), Some(cancel.clone()));
        let r = render(&ws, &drivers, &project, source_id, &folder, &name, &task, &cancel);
        finish(&task, &r);
        r
    })
    .await
}

/// Where the renderer reads each asset; temporary copies live as long as this.
#[derive(Default)]
struct Inputs {
    urls: HashMap<u32, String>,
    blobs: Vec<crate::media_server::Blob>,
    temps: Vec<crate::edit::Temp>,
}

impl Inputs {
    fn get(&mut self, ws: &Workspace, drivers: &DriverRegistry, p: &Project, a: &Asset) -> CmdResult<String> {
        if let Some(u) = self.urls.get(&a.id) {
            return Ok(u.clone());
        }
        let (id, loc) = resolve(ws, a)?.ok_or_else(|| CmdError::new("missing_media", format!("{} is gone", a.name)))?;
        let url = if a.kind == AssetKind::Image {
            // Large enough for the clip that shows it largest.
            let frame = p.output.width.max(p.output.height) as f64;
            let clips = p.tracks.iter().flat_map(|t| &t.clips).filter(|c| c.asset == a.id);
            let largest = clips.map(|c| c.scale.max(1.0) / c.crop.map_or(1.0, |k| k.w.min(k.h).max(0.05))).fold(1.0, f64::max);
            let edge = (frame * largest).clamp(64.0, MAX_PICTURE_EDGE) as u32;
            let data = crate::media::still_image(ws, drivers, id, &loc, edge)?
                .ok_or_else(|| CmdError::new("decode_failed", format!("{} could not be read", a.name)))?;
            let blob = crate::media_server::Blob::new(data);
            let url = blob.url();
            self.blobs.push(blob);
            url.ok_or_else(|| CmdError::new("internal", "the media server is not running"))?
        } else {
            let source = ws.read_db.lock().unwrap().source(loc.source_id)?.ok_or_else(|| CmdError::new("not_found", "source"))?;
            let driver = ws.driver(drivers, &source)?;
            if let Some(path) = driver.local_path(&loc.rel_path) {
                path.display().to_string()
            } else if ws.shard_for(loc.source_id)?.is_some_and(|s| s.is_encrypted()) {
                // Never on the disk unencrypted. Media3 cannot read the server's pieces.
                if cfg!(target_os = "android") {
                    return Err(CmdError::new("unsupported", format!("{} is in an encrypted shard, which can only be rendered on a computer", a.name)));
                }
                let base = crate::media_server::base().ok_or_else(|| CmdError::new("internal", "the media server is not running"))?;
                format!("{base}/{id}")
            } else {
                let ext = loc.rel_path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
                let tmp = crate::edit::Temp::new(std::env::temp_dir().join(format!("viewport-render-{id}-{}.{ext}", now_ms())));
                let mut reader = vp_driver::ReaderStream::new(driver.open(&loc.rel_path)?);
                std::io::copy(&mut reader, &mut std::fs::File::create(tmp.path())?)?;
                let path = tmp.path().display().to_string();
                self.temps.push(tmp);
                path
            }
        };
        self.urls.insert(a.id, url.clone());
        Ok(url)
    }
}

#[allow(clippy::too_many_arguments)]
fn render(
    ws: &Workspace,
    drivers: &DriverRegistry,
    p: &Project,
    source_id: i64,
    folder: &str,
    name: &str,
    task: &tasks::Task,
    cancel: &AtomicBool,
) -> CmdResult<i64> {
    if !ws.autosave() {
        return Err(CmdError::new("read_only", "rendering is disabled for bundles opened without autosave"));
    }
    p.validate().map_err(|e| CmdError::new("invalid_project", e))?;
    if p.duration_ms() < 1.0 {
        return Err(CmdError::new("empty_project", "there is nothing on the tracks"));
    }
    let ff = ws.ffmpeg();
    if ff.is_none() && !crate::platform::editing_available() {
        return Err(CmdError::new("no_ffmpeg", "rendering needs FFmpeg"));
    }
    let source = ws.read_db.lock().unwrap().source(source_id)?.ok_or_else(|| CmdError::new("not_found", "source"))?;
    let driver = ws.driver(drivers, &source)?;
    if !driver.capabilities().write {
        return Err(CmdError::new("read_only", "this source cannot be written to"));
    }
    if ws.shard_for(source_id)?.is_some_and(|s| s.is_encrypted()) {
        return Err(CmdError::new("unsupported", "a render cannot be written into an encrypted shard"));
    }
    let mut inputs = Inputs::default();
    let plan = p.plan(|a| inputs.get(ws, drivers, p, a))?;
    let folder = vp_driver::checked_components(folder)?.join("/");
    let base = format!("{}.mp4", crate::shards::safe_name(name, "video"));
    let join = |n: &str| if folder.is_empty() { n.to_string() } else { format!("{folder}/{n}") };
    let rel = join(&free_name(&base, |n| driver.stat(&join(n)).is_ok()));
    let target = driver.local_path(&rel);
    let part = crate::edit::Temp::new(match &target {
        Some(t) => {
            if let Some(d) = t.parent() {
                std::fs::create_dir_all(d)?;
            }
            crate::edit::part_path(t)
        }
        None => std::env::temp_dir().join(format!("viewport-render-{}.mp4", now_ms())),
    });
    let settings = crate::recent::cached_app_settings();
    let bitrate = (settings.pro.bitrate_mbps.max(0.0) * 1e6) as u64;
    let mut progress = |f: f64| task.set((f * 1000.0) as u64, Some(1000));
    match ff {
        Some(ff) => {
            let encoders = if settings.hardware.video_encode { settings.hardware.encoders.clone() } else { Vec::new() };
            ff.render_project(&plan, part.path(), bitrate, &encoders, &mut progress, cancel).map_err(|e| match e {
                vp_media::MediaError::Cancelled => CmdError::new("cancelled", "cancelled"),
                e => CmdError::new("render_failed", e),
            })?;
        }
        None => crate::platform::render_project(&plan, part.path(), bitrate, &mut progress, cancel)
            .map_err(|e| if e == "cancelled" { CmdError::new("cancelled", e) } else { CmdError::new("render_failed", e) })?,
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(CmdError::new("cancelled", "cancelled"));
    }
    let size = part.path().metadata()?.len();
    match target {
        Some(t) => crate::edit::finish_part(part.path(), &t)?,
        None => {
            let data = std::fs::read(part.path())?;
            driver.write(&rel, &data).map_err(|e| CmdError::new("driver", format!("{rel}: {e}")))?;
        }
    }
    let size = driver.stat(&rel).map(|e| e.size).unwrap_or(size);
    Ok(ws.write_db.lock().unwrap().add_written(source_id, &rel, MediaKind::Video, size, now_ms())?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vp_core::project::{Clip, Output, Track};
    use vp_db::NewSource;

    /// A bundle with one local source holding `files`, scanned by hand.
    fn library(dir: &Path, files: &[(&str, &[u8])]) -> (Workspace, i64) {
        let media = dir.join("media");
        std::fs::create_dir_all(&media).unwrap();
        let ws = Workspace::create(&dir.join("lib.vpbun"), "lib").unwrap();
        let source = ws
            .write_db
            .lock()
            .unwrap()
            .add_source(&NewSource { name: "media".into(), driver: "local".into(), root: media.display().to_string(), config: serde_json::json!({}) })
            .unwrap();
        for (name, data) in files {
            std::fs::write(media.join(name), data).unwrap();
            ws.write_db.lock().unwrap().add_written(source, name, MediaKind::Video, data.len() as u64, 1).unwrap();
        }
        (ws, source)
    }

    fn project(ws: &Workspace, source: i64, names: &[&str]) -> Project {
        let mut p = Project { name: "Trip: day 1".into(), origin: Some(1), ..Default::default() };
        let mut clips = Vec::new();
        for (i, n) in names.iter().enumerate() {
            let id = ws.read_db.lock().unwrap().media_at(source, n).unwrap().unwrap();
            let loc = ws.read_db.lock().unwrap().media_location(id).unwrap().unwrap();
            let mut a = Asset { id: i as u32 + 1, ..Default::default() };
            link(&mut a, id, &loc);
            p.assets.push(a);
            clips.push(Clip { id: i as u32 + 1, asset: i as u32 + 1, start_ms: i as f64 * 1000.0, out_ms: 1000.0, ..Default::default() });
        }
        p.tracks.push(Track { id: 1, clips, ..Default::default() });
        store(ws, &mut p).unwrap();
        p
    }

    #[test]
    fn saved_projects_follow_the_lock_and_moved_files() {
        let tmp = tempfile::tempdir().unwrap();
        let (ws, source) = library(tmp.path(), &[("a.mp4", b"aaaa"), ("b.mp4", b"bb")]);
        let p = project(&ws, source, &["a.mp4", "b.mp4"]);
        let root = ws.bundle.root.clone();
        // Moved in the app: found by its id. Gone: reported.
        let (a, b) = (p.assets[0].media_id.unwrap(), p.assets[1].media_id.unwrap());
        ws.write_db.lock().unwrap().move_media(a, source, "sub/c.mp4").unwrap();
        ws.write_db.lock().unwrap().mark_missing(&[b]).unwrap();
        let mut back = load(&ws, &p.uid).unwrap();
        assert_eq!(relink(&ws, &mut back).unwrap(), [2]);
        assert_eq!(back.assets[0].rel_path, "sub/c.mp4");
        let r = row(&ws, &p.uid);
        assert_eq!((r.clips, r.missing, r.thumb, r.origin), (2, 1, Some(a), Some(a)));
        // Locking seals the files, unlocking restores them.
        let key = ws.enable_lock("pw", None).unwrap();
        drop(ws);
        crate::workspace::remove_files(&root, true).unwrap();
        assert!(!file_of(&root, &p.uid, false).exists());
        let sealed = std::fs::read(file_of(&root, &p.uid, true)).unwrap();
        assert!(!sealed.windows(4).any(|w| w == b"Trip"));
        let ws = Workspace::open_with_key(&root, key).unwrap();
        assert_eq!(load(&ws, &p.uid).unwrap().name, "Trip: day 1");
        ws.disable_lock().unwrap();
        drop(ws);
        crate::workspace::remove_files(&root, false).unwrap();
        let ws = Workspace::open(&root, false).unwrap();
        assert_eq!(load(&ws, &p.uid).unwrap().tracks, p.tracks);
        assert_eq!(uids(&root, true).len(), 0);
    }

    #[test]
    fn exports_with_its_files_and_imports_without_copying_twice() {
        let tmp = tempfile::tempdir().unwrap();
        let (ws, source) = library(&tmp.path().join("one"), &[("a.mp4", b"first file"), ("b.mp4", b"second")]);
        let p = project(&ws, source, &["a.mp4", "b.mp4"]);
        let drivers = DriverRegistry::with_builtin();
        let out = export(&ws, &drivers, &p.uid, tmp.path()).unwrap();
        let folder = PathBuf::from(&out.path);
        assert_eq!(folder.file_name().unwrap(), "Trip_ day 1");
        assert_eq!(std::fs::read(folder.join("media/a.mp4")).unwrap(), b"first file");
        let text = std::fs::read_to_string(folder.join(EXPORT_FILE)).unwrap();
        assert!(!text.contains("rel_path\": \"a.mp4") && text.contains("media/a.mp4"), "{text}");
        // Into the same library: both files are there already.
        let same = import(&ws, &drivers, &folder, source, "in").unwrap();
        assert_eq!((same.copied, same.linked), (0, 2));
        assert_ne!(same.uid, p.uid);
        // Into one that has only the second, under another name.
        let (other, target) = library(&tmp.path().join("two"), &[("x.mp4", b"second"), ("a.mp4", b"different!")]);
        let r = import(&other, &drivers, &folder, target, "").unwrap();
        assert_eq!((r.copied, r.linked, r.missing.len()), (1, 1, 0));
        let mut q = load(&other, &r.uid).unwrap();
        assert_eq!(relink(&other, &mut q).unwrap(), Vec::<u32>::new());
        assert_eq!(q.assets.iter().map(|a| a.rel_path.as_str()).collect::<Vec<_>>(), ["a (2).mp4", "x.mp4"]);
        assert_eq!(std::fs::read(tmp.path().join("two/media/a (2).mp4")).unwrap(), b"first file");
        assert_eq!(q.tracks, p.tracks);
    }

    #[test]
    fn imported_paths_stay_in_the_project_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("p");
        std::fs::create_dir_all(root.join("media")).unwrap();
        std::fs::write(tmp.path().join("secret"), b"x").unwrap();
        std::fs::write(root.join("media/a"), b"x").unwrap();
        assert!(inside(&root, "media/a").unwrap().is_some());
        assert!(inside(&root, "../secret").is_err());
        assert!(inside(&root, "media/none").unwrap().is_none());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(tmp.path().join("secret"), root.join("media/link")).unwrap();
            assert!(inside(&root, "media/link").unwrap().is_none());
        }
        for uid in ["", "../../etc", "abc", "0123456g"] {
            assert!(check_uid(uid).is_err(), "{uid}");
        }
        assert!(check_uid(&new_uid().unwrap()).is_ok());
    }

    /// Through the library, with a real FFmpeg (`VP_TEST_FFMPEG`).
    #[test]
    fn renders_into_the_library() {
        let Ok(dir) = std::env::var("VP_TEST_FFMPEG") else { return };
        let ff = vp_media::Ffmpeg::locate(&dir, &[]).expect("ffmpeg in VP_TEST_FFMPEG");
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("v.mp4");
        let status = std::process::Command::new(Path::new(&dir).join("ffmpeg"))
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x240:rate=10", "-t", "2", "-pix_fmt", "yuv420p"])
            .arg(&src)
            .status()
            .unwrap();
        assert!(status.success());
        let (ws, source) = library(tmp.path(), &[("v.mp4", &std::fs::read(&src).unwrap())]);
        *ws.ffmpeg.write().unwrap() = Some(ff);
        let drivers = DriverRegistry::with_builtin();
        let info = asset_info(&ws, &drivers, 1).unwrap();
        assert_eq!((info.asset.width, info.asset.has_audio, info.frame_rate), (Some(320), false, Some(10.0)));
        let mut p = project(&ws, source, &["v.mp4"]);
        p.output = Output { width: 160, height: 120, fps: 10.0, ..Default::default() };
        let task = tasks::begin("render", "", Unit::Permille, Some(1000));
        let id = render(&ws, &drivers, &p, source, "out", "My film", &task, &AtomicBool::new(false)).unwrap();
        let done = asset_info(&ws, &drivers, id).unwrap().asset;
        assert_eq!((done.rel_path.as_str(), done.width, done.height), ("out/My film.mp4", Some(160), Some(120)));
        assert!((done.duration_ms.unwrap() - 1000.0).abs() < 120.0);
        // Nothing half-made is left beside it.
        assert_eq!(std::fs::read_dir(tmp.path().join("media/out")).unwrap().count(), 1);
    }
}
