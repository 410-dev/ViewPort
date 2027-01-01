//! Services only the mobile OS provides, behind one interface for every platform:
//! storage access, hiding the system bars, a file browser for platforms without a
//! usable folder dialog, and (Android) video probing and frame grabs through the OS
//! media framework, which stands in for FFmpeg there (no conversion), and scaled decoding
//! of huge images for display.
//!
//! The Android side is `ViewPortPlugin.kt` in the generated Android project. Desktop
//! builds get answers that mean "nothing to do".

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::plugin::TauriPlugin;

use crate::error::{CmdError, CmdResult};

/// An image decoded and scaled by the OS (`scaled_image`).
#[derive(Debug, Clone)]
pub struct ScaledImage {
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// PNG (the image has transparency) rather than JPEG.
    pub png: bool,
}

/// What the OS media framework reports about a video.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OsProbe {
    pub container: String,
    pub duration_ms: Option<i64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    /// Whether this device can decode every stream in a container the WebView reads.
    pub playable: bool,
    #[serde(default)]
    pub frame_rate: Option<f64>,
}

impl OsProbe {
    pub fn to_probe(&self) -> vp_media::Probe {
        vp_media::Probe {
            container: self.container.clone(),
            duration_ms: self.duration_ms,
            width: self.width,
            height: self.height,
            video_codec: self.video_codec.clone(),
            audio_codec: self.audio_codec.clone(),
            frame_rate: self.frame_rate,
        }
    }
}

#[cfg(target_os = "android")]
mod imp {
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    use serde::Deserialize;
    use serde_json::json;
    use tauri::Wry;
    use tauri::plugin::PluginHandle;

    use super::OsProbe;

    static HANDLE: OnceLock<PluginHandle<Wry>> = OnceLock::new();

    pub fn set_handle(h: PluginHandle<Wry>) {
        let _ = HANDLE.set(h);
    }

    /// The native plugin, for other modules' calls (`biometric.rs`).
    pub fn handle() -> Option<&'static PluginHandle<Wry>> {
        HANDLE.get()
    }

    #[derive(Deserialize)]
    struct Granted {
        granted: bool,
    }

    #[derive(Deserialize)]
    struct Roots {
        roots: Vec<super::StorageRoot>,
    }

    #[derive(Deserialize)]
    struct FramePath {
        path: PathBuf,
    }

    pub fn media_available() -> bool {
        HANDLE.get().is_some()
    }

    pub fn storage_granted() -> bool {
        HANDLE.get().and_then(|h| h.run_mobile_plugin::<Granted>("storageStatus", ()).ok()).is_some_and(|g| g.granted)
    }

    pub fn request_storage() -> bool {
        HANDLE.get().and_then(|h| h.run_mobile_plugin::<Granted>("requestStorage", ()).ok()).is_some_and(|g| g.granted)
    }

    pub fn storage_roots() -> Option<Vec<super::StorageRoot>> {
        HANDLE.get()?.run_mobile_plugin::<Roots>("storageRoots", ()).ok().map(|r| r.roots)
    }

    pub fn system_pick(mode: &str) -> Result<super::SystemPick, String> {
        let Some(h) = HANDLE.get() else { return Ok(super::SystemPick { cancelled: true, ..Default::default() }) };
        h.run_mobile_plugin("systemPick", json!({ "mode": mode })).map_err(|e| e.to_string())
    }

    pub fn set_fullscreen(on: bool) {
        if let Some(h) = HANDLE.get() {
            let _ = h.run_mobile_plugin::<serde_json::Value>("setFullscreen", json!({ "on": on }));
        }
    }

    pub fn system_bars(dark: bool, background: &str) {
        if let Some(h) = HANDLE.get() {
            let _ = h.run_mobile_plugin::<serde_json::Value>("systemBars", json!({ "dark": dark, "background": background }));
        }
    }

    pub fn probe(path: &Path) -> Option<OsProbe> {
        HANDLE.get()?.run_mobile_plugin("probe", json!({ "path": path })).ok()
    }

    #[derive(Deserialize)]
    struct Added {
        paths: Vec<String>,
        times: Vec<i64>,
    }

    pub fn media_added(root: &Path, since_s: Option<i64>) -> Option<Vec<(String, i64)>> {
        let out: Added = HANDLE.get()?.run_mobile_plugin("mediaAdded", json!({ "path": root, "since": since_s })).ok()?;
        Some(out.paths.into_iter().zip(out.times).collect())
    }

    pub fn frame(path: &Path, at_ms: i64, max_edge: u32, quality: u8, exact: bool) -> Option<Vec<u8>> {
        let args = json!({ "path": path, "atMs": at_ms, "maxEdge": max_edge, "quality": quality, "exact": exact });
        let out: FramePath = HANDLE.get()?.run_mobile_plugin("frame", args).ok()?;
        let data = std::fs::read(&out.path).ok();
        let _ = std::fs::remove_file(&out.path);
        data.filter(|d| !d.is_empty())
    }

    #[derive(Deserialize)]
    struct Scaled {
        path: PathBuf,
        width: u32,
        height: u32,
        png: bool,
    }

    pub fn scaled_image(path: &Path, max_edge: u32, quality: u8) -> Option<super::ScaledImage> {
        let args = json!({ "path": path, "maxEdge": max_edge, "quality": quality });
        let out: Scaled = HANDLE.get()?.run_mobile_plugin("scaledImage", args).ok()?;
        let data = std::fs::read(&out.path).ok();
        let _ = std::fs::remove_file(&out.path);
        let data = data.filter(|d| !d.is_empty())?;
        Some(super::ScaledImage { data, width: out.width, height: out.height, png: out.png })
    }

    #[derive(Deserialize)]
    struct Progress {
        progress: f64,
    }

    /// Edits a video with Media3 Transformer (H.264/AAC MP4 at `output`). Blocks until it
    /// is done; `progress` is polled meanwhile and `cancel` stops it.
    pub fn edit_video(
        input: &Path,
        output: &Path,
        spec: &vp_core::edit::EditSpec,
        progress: &mut dyn FnMut(f64),
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        let c = spec.crop.unwrap_or(vp_core::edit::Crop { x: 0.0, y: 0.0, w: 0.0, h: 0.0 });
        let args = json!({
            "input": input, "output": output, "rotateDeg": spec.rotate_deg,
            "cropX": c.x, "cropY": c.y, "cropW": c.w, "cropH": c.h,
            "startMs": spec.trim.map_or(0, |t| t.start_ms), "endMs": spec.trim.map_or(-1, |t| t.end_ms),
            // Blocks of the cut editor, joined in this order (empty: `startMs`/`endMs`).
            "cutStarts": spec.cuts.iter().map(|t| t.start_ms).collect::<Vec<_>>(),
            "cutEnds": spec.cuts.iter().map(|t| t.end_ms).collect::<Vec<_>>(),
            "speed": spec.speed,
        });
        export("editVideo", args, progress, cancel)
    }

    /// Renders a video project with Media3 (`renderProject`), like [`edit_video`].
    pub fn render_project(
        plan: &vp_core::project::RenderPlan,
        output: &Path,
        bitrate: u64,
        progress: &mut dyn FnMut(f64),
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        let plan = serde_json::to_string(plan).map_err(|e| e.to_string())?;
        export("renderProject", json!({ "plan": plan, "output": output, "bitrate": bitrate }), progress, cancel)
    }

    /// Runs one Media3 export command to its end.
    fn export(
        command: &'static str,
        args: serde_json::Value,
        progress: &mut dyn FnMut(f64),
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        let h = HANDLE.get().ok_or("no media framework")?.clone();
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let runner = {
            let (h, done) = (h.clone(), done.clone());
            std::thread::spawn(move || {
                let r = h.run_mobile_plugin::<serde_json::Value>(command, args).map(|_| ()).map_err(|e| e.to_string());
                done.store(true, std::sync::atomic::Ordering::Relaxed);
                r
            })
        };
        while !done.load(std::sync::atomic::Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(300));
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                // Settles the export call; the runner is not waited for, so a stuck
                // export cannot hold the task open.
                let _ = h.run_mobile_plugin::<serde_json::Value>("editCancel", ());
                return Err("cancelled".into());
            }
            if let Ok(p) = h.run_mobile_plugin::<Progress>("editProgress", ()) {
                if p.progress >= 0.0 {
                    progress(p.progress.clamp(0.0, 1.0));
                }
            }
        }
        runner.join().map_err(|_| "editor thread failed".to_string())?
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    use std::path::Path;

    #[cfg(not(target_os = "ios"))]
    use super::OsProbe;

    pub fn media_available() -> bool {
        cfg!(target_os = "ios")
    }

    pub fn storage_granted() -> bool {
        true
    }

    pub fn request_storage() -> bool {
        true
    }

    pub fn storage_roots() -> Option<Vec<super::StorageRoot>> {
        None
    }

    #[cfg(target_os = "ios")]
    pub fn system_pick(mode: &str) -> Result<super::SystemPick, String> {
        let path = crate::ios::places::pick(mode != "file");
        let readable = path.as_ref().is_some_and(|p| std::fs::File::open(p).is_ok());
        Ok(super::SystemPick { cancelled: path.is_none(), path, readable, copied: false })
    }

    #[cfg(not(target_os = "ios"))]
    pub fn system_pick(_mode: &str) -> Result<super::SystemPick, String> {
        Ok(super::SystemPick { cancelled: true, ..Default::default() })
    }

    pub fn set_fullscreen(_on: bool) {}

    pub fn system_bars(_dark: bool, _background: &str) {}

    #[cfg(target_os = "ios")]
    pub use crate::ios::{frame, probe, scaled_image};

    #[cfg(not(target_os = "ios"))]
    pub fn probe(_path: &Path) -> Option<OsProbe> {
        None
    }

    pub fn media_added(_root: &Path, _since_s: Option<i64>) -> Option<Vec<(String, i64)>> {
        None
    }

    #[cfg(not(target_os = "ios"))]
    pub fn frame(_path: &Path, _at_ms: i64, _max_edge: u32, _quality: u8, _exact: bool) -> Option<Vec<u8>> {
        None
    }

    #[cfg(not(target_os = "ios"))]
    pub fn scaled_image(_path: &Path, _max_edge: u32, _quality: u8) -> Option<super::ScaledImage> {
        None
    }

    pub fn edit_video(
        _input: &Path,
        _output: &Path,
        _spec: &vp_core::edit::EditSpec,
        _progress: &mut dyn FnMut(f64),
        _cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        Err("no media framework".into())
    }

    pub fn render_project(
        _plan: &vp_core::project::RenderPlan,
        _output: &Path,
        _bitrate: u64,
        _progress: &mut dyn FnMut(f64),
        _cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        Err("no media framework".into())
    }
}

/// Whether the OS can cut and render videos here (without FFmpeg).
pub fn editing_available() -> bool {
    cfg!(target_os = "android") && media_available()
}

pub use imp::{edit_video, frame, media_available, probe, render_project, scaled_image};

/// Android: when the media store first saw each file under folder `root`, by path relative
/// to it (ms) — only files it saw at or after `since_s` (s), if given. The file system there
/// keeps no usable birth time. `None` elsewhere.
pub fn media_added(root: &Path, since_s: Option<i64>) -> Option<std::collections::HashMap<String, i64>> {
    // The media store names files by their canonical path (/storage/emulated/0/...).
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let prefix = format!("{}/", root.display().to_string().trim_end_matches('/'));
    let list = imp::media_added(&root, since_s)?;
    Some(list.into_iter().filter_map(|(p, secs)| Some((p.strip_prefix(&prefix)?.to_string(), secs * 1000))).collect())
}

#[cfg(target_os = "android")]
pub use imp::handle as android_handle;

/// The Tauri plugin that connects to the native side.
pub fn init() -> TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("viewport")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            imp::set_handle(_api.register_android_plugin("com.viewport.app", "ViewPortPlugin")?);
            Ok(())
        })
        .build()
}

// ---------------------------------------------------------------- commands

#[derive(Serialize)]
pub struct PlatformInfo {
    /// "android", "ios", "windows", "macos" or "linux".
    pub os: &'static str,
    pub mobile: bool,
    /// Whether the app may read and write shared storage (always true on desktop).
    pub storage_granted: bool,
    /// Video thumbnails and probing through the OS instead of FFmpeg.
    pub os_media: bool,
}

#[tauri::command]
pub async fn platform_info() -> PlatformInfo {
    tauri::async_runtime::spawn_blocking(|| PlatformInfo {
        os: std::env::consts::OS,
        mobile: cfg!(any(target_os = "android", target_os = "ios")),
        storage_granted: imp::storage_granted(),
        os_media: imp::media_available(),
    })
    .await
    .unwrap_or(PlatformInfo { os: std::env::consts::OS, mobile: false, storage_granted: false, os_media: false })
}

/// Asks for access to shared storage (Android: the "all files access" screen). Resolves
/// when the user comes back, with the result.
#[tauri::command]
pub async fn request_storage_access() -> bool {
    tauri::async_runtime::spawn_blocking(imp::request_storage).await.unwrap_or(false)
}

/// Hides or shows the system bars (mobile). The desktop viewer uses window fullscreen.
#[tauri::command]
pub async fn set_system_fullscreen(on: bool) {
    let _ = tauri::async_runtime::spawn_blocking(move || imp::set_fullscreen(on)).await;
}

/// Matches the system bars (mobile) to the UI theme: icon contrast and the color behind them.
#[tauri::command]
pub async fn set_system_bars(app: tauri::AppHandle, dark: bool, background: String) {
    #[cfg(target_os = "ios")]
    ios::system_bars(&app, dark, &background);
    let _ = &app;
    let _ = tauri::async_runtime::spawn_blocking(move || imp::system_bars(dark, &background)).await;
}

/// iOS: the WebView stays inside the safe areas; what shows around it (behind the status
/// bar and the home indicator) takes the theme's background, and the status bar text
/// follows the theme through the window's interface style.
#[cfg(target_os = "ios")]
mod ios {
    use objc2::MainThreadMarker;
    use objc2_ui_kit::{UIColor, UIUserInterfaceStyle, UIView};
    use tauri::Manager;

    pub fn system_bars(app: &tauri::AppHandle, dark: bool, background: &str) {
        let Some((r, g, b)) = parse_hex(background) else { return };
        let Some(window) = app.get_webview_window(crate::windows::MAIN) else { return };
        let _ = window.with_webview(move |wv| {
            let Some(_mtm) = MainThreadMarker::new() else { return };
            // SAFETY: on iOS `inner()` is the WKWebView, a UIView, alive while the window is.
            let view: &UIView = unsafe { &*(wv.inner() as *const UIView) };
            let color = UIColor::colorWithRed_green_blue_alpha(r, g, b, 1.0);
            view.setBackgroundColor(Some(&color));
            if let Some(parent) = view.superview() {
                parent.setBackgroundColor(Some(&color));
            }
            if let Some(win) = view.window() {
                win.setBackgroundColor(Some(&color));
                win.setOverrideUserInterfaceStyle(if dark { UIUserInterfaceStyle::Dark } else { UIUserInterfaceStyle::Light });
            }
        });
    }

    fn parse_hex(css: &str) -> Option<(f64, f64, f64)> {
        let hex = css.trim().strip_prefix('#')?;
        if hex.len() != 6 {
            return None;
        }
        let ch = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok().map(|v| v as f64 / 255.0);
        Some((ch(0)?, ch(2)?, ch(4)?))
    }
}

#[derive(Serialize, Deserialize)]
pub struct StorageRoot {
    /// "internal", "external", "app" (the app's own folder), "picked" (iOS: `system_pick`)
    /// or "home"; the UI names it.
    pub kind: String,
    pub name: String,
    pub path: String,
}

/// Where the in-app file browser starts: the device's shared storage volumes and, on
/// Android, the app's own folder, which needs no storage access. iOS: the app's Documents
/// folder and the folders picked with [`system_pick`] (the sandbox opens nothing else).
#[tauri::command]
pub async fn storage_roots() -> Vec<StorageRoot> {
    tauri::async_runtime::spawn_blocking(|| imp::storage_roots().unwrap_or_else(fallback_roots)).await.unwrap_or_default()
}

fn fallback_roots() -> Vec<StorageRoot> {
    let mut roots = Vec::new();
    if cfg!(target_os = "android") {
        // The primary volume is per user (`/storage/emulated/150` in a work profile or Samsung
        // Secure Folder); `/storage/self/primary` links to this user's one.
        let internal = std::fs::canonicalize("/storage/self/primary").unwrap_or_else(|_| PathBuf::from("/storage/emulated/0"));
        if internal.is_dir() {
            roots.push(StorageRoot { kind: "internal".into(), name: String::new(), path: internal.display().to_string() });
        }
        // Memory cards and USB drives mount as /storage/XXXX-XXXX.
        if let Ok(rd) = std::fs::read_dir("/storage") {
            let mut ext: Vec<_> = rd
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n != "emulated" && n != "self" && !n.starts_with('.'))
                .collect();
            ext.sort();
            for name in ext {
                let path = format!("/storage/{name}");
                if std::fs::read_dir(&path).is_ok() {
                    roots.push(StorageRoot { kind: "external".into(), name, path });
                }
            }
        }
    } else if cfg!(target_os = "ios") {
        // The app's Documents folder: the part of its container the Files app and Finder show.
        if let Some(home) = std::env::var_os("HOME") {
            let docs = PathBuf::from(home).join("Documents");
            let _ = std::fs::create_dir_all(&docs);
            roots.push(StorageRoot { kind: "app".into(), name: String::new(), path: docs.display().to_string() });
        }
        #[cfg(target_os = "ios")]
        roots.extend(crate::ios::places::roots());
    } else if let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        roots.push(StorageRoot { kind: "home".into(), name: String::new(), path: PathBuf::from(home).display().to_string() });
    }
    roots
}

/// A document picked with the OS picker (`system_pick`).
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct SystemPick {
    #[serde(default)]
    pub cancelled: bool,
    /// The file system path of the pick, when the OS could name one.
    #[serde(default)]
    pub path: Option<String>,
    /// Whether the app can read that path (a folder: list it).
    #[serde(default)]
    pub readable: bool,
    /// A file the app could not read in place, copied into the app folder.
    #[serde(default)]
    pub copied: bool,
}

/// The OS document picker. Android (the Storage Access Framework): the last resort when the
/// in-app browser cannot read a folder. iOS: the way to folders outside the app. `mode` is "file" or "folder".
#[tauri::command]
pub async fn system_pick(mode: String) -> CmdResult<SystemPick> {
    tauri::async_runtime::spawn_blocking(move || imp::system_pick(&mode))
        .await
        .map_err(|e| CmdError::new("io", e))?
        .map_err(|e| CmdError::new("io", e))
}

#[derive(Serialize)]
pub struct DirEntry {
    pub name: String,
    pub dir: bool,
    pub size: u64,
}

#[derive(Serialize)]
pub struct DirListing {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<DirEntry>,
}

/// One folder for the in-app file browser: subfolders first, then files (only those
/// with one of `extensions` when given; none when `files` is false). Hidden entries
/// are skipped. Folders whose name ends in `.vpbun` are bundles and listed as folders.
#[tauri::command]
pub async fn browse_dir(path: String, files: bool, extensions: Vec<String>) -> CmdResult<DirListing> {
    tauri::async_runtime::spawn_blocking(move || list_dir(Path::new(&path), files, &extensions))
        .await
        .map_err(|e| CmdError::new("io", e))?
}

fn list_dir(path: &Path, files: bool, extensions: &[String]) -> CmdResult<DirListing> {
    let rd = std::fs::read_dir(path).map_err(|e| {
        let code = if e.kind() == std::io::ErrorKind::PermissionDenied { "permission" } else { "io" };
        CmdError::new(code, e)
    })?;
    let wanted = |name: &str| {
        extensions.is_empty()
            || name.rsplit_once('.').is_some_and(|(_, ext)| extensions.iter().any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(ext)))
    };
    let mut entries: Vec<DirEntry> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            // Follows symlinks, so linked folders browse like folders.
            let meta = std::fs::metadata(e.path()).ok()?;
            if meta.is_dir() {
                Some(DirEntry { name, dir: true, size: 0 })
            } else if files && wanted(&name) {
                Some(DirEntry { name, dir: false, size: meta.len() })
            } else {
                None
            }
        })
        .collect();
    entries.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(DirListing {
        path: path.display().to_string(),
        parent: path.parent().map(|p| p.display().to_string()).filter(|p| !p.is_empty()),
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_folders_first_and_filters_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("b")).unwrap();
        std::fs::create_dir(dir.path().join("A.vpbun")).unwrap();
        std::fs::create_dir(dir.path().join(".hidden")).unwrap();
        std::fs::write(dir.path().join("x.zip"), b"zip").unwrap();
        std::fs::write(dir.path().join("y.txt"), b"t").unwrap();

        let all = list_dir(dir.path(), true, &[]).unwrap();
        let names: Vec<_> = all.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["A.vpbun", "b", "x.zip", "y.txt"]);
        assert!(all.parent.is_some());

        let zips = list_dir(dir.path(), true, &[".ZIP".into()]).unwrap();
        let names: Vec<_> = zips.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["A.vpbun", "b", "x.zip"]);
        assert_eq!(zips.entries[2].size, 3);

        let dirs = list_dir(dir.path(), false, &[]).unwrap();
        assert!(dirs.entries.iter().all(|e| e.dir));
    }

    #[test]
    fn missing_folder_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(list_dir(&dir.path().join("nope"), true, &[]).is_err());
    }
}
