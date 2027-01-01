//! iOS: what the native side (`ios/native.m`) offers, in Rust types, and the places outside
//! the app the user picked ([`places`]).

use std::ffi::{CStr, CString, c_char, c_int, c_long, c_longlong, c_void};
use std::path::Path;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::platform::{OsProbe, ScaledImage};

unsafe extern "C" {
    fn free(p: *mut c_void);
    fn vp_ios_pick(folder: bool) -> *mut c_char;
    fn vp_ios_reopen(bookmark: *const c_char) -> *mut c_char;
    fn vp_ios_start_color(webview: *mut c_void, dark: u32, light: u32);
    fn vp_ios_photos_access(ask: bool) -> c_int;
    fn vp_ios_photo_count(album: *const c_char) -> c_long;
    fn vp_ios_photo_albums() -> *mut c_char;
    fn vp_ios_photo_list(album: *const c_char) -> *mut c_char;
    fn vp_ios_photo_ids(album: *const c_char) -> *mut c_char;
    fn vp_ios_photo_version(id: *const c_char) -> c_longlong;
    fn vp_ios_photo_duration(id: *const c_char) -> c_longlong;
    fn vp_ios_photo_file(
        id: *const c_char,
        copy: *const c_char,
        network: bool,
        progress: extern "C" fn(*mut c_void, f64) -> bool,
        ctx: *mut c_void,
    ) -> *mut c_char;
    fn vp_ios_photo_preview(id: *const c_char, edge: c_int, quality: c_int, len: *mut usize, w: *mut c_int, h: *mut c_int) -> *mut c_void;
    fn vp_ios_scaled_image(
        path: *const c_char,
        edge: c_int,
        quality: c_int,
        len: *mut usize,
        w: *mut c_int,
        h: *mut c_int,
        png: *mut bool,
    ) -> *mut c_void;
    fn vp_ios_probe(path: *const c_char) -> *mut c_char;
    fn vp_ios_frame(path: *const c_char, at_ms: c_longlong, edge: c_int, quality: c_int, exact: bool, len: *mut usize) -> *mut c_void;
}

fn c(s: &str) -> Option<CString> {
    CString::new(s).ok()
}

fn c_path(p: &Path) -> Option<CString> {
    c(p.to_str()?)
}

/// Parses and frees a JSON string from the native side.
fn json<T: DeserializeOwned>(p: *mut c_char) -> Option<T> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the native functions return NULL or a NUL-terminated malloc'd string we own.
    unsafe {
        let v = serde_json::from_slice(CStr::from_ptr(p).to_bytes()).ok();
        free(p.cast());
        v
    }
}

fn bytes(p: *mut c_void, len: usize) -> Option<Vec<u8>> {
    if p.is_null() {
        return None;
    }
    // SAFETY: `p` is a malloc'd buffer of `len` bytes we own.
    unsafe {
        let v = std::slice::from_raw_parts(p.cast::<u8>(), len).to_vec();
        free(p);
        Some(v)
    }
}

// SAFETY of the calls below: pointers outlive the call, which blocks until it is done.

pub fn scaled_image(path: &Path, edge: u32, quality: u8) -> Option<ScaledImage> {
    let (path, mut len, mut w, mut h, mut png) = (c_path(path)?, 0, 0, 0, false);
    let p = unsafe { vp_ios_scaled_image(path.as_ptr(), edge as c_int, quality.into(), &mut len, &mut w, &mut h, &mut png) };
    Some(ScaledImage { data: bytes(p, len)?, width: w as u32, height: h as u32, png })
}

pub fn probe(path: &Path) -> Option<OsProbe> {
    let path = c_path(path)?;
    json(unsafe { vp_ios_probe(path.as_ptr()) })
}

pub fn frame(path: &Path, at_ms: i64, edge: u32, quality: u8, exact: bool) -> Option<Vec<u8>> {
    let (path, mut len) = (c_path(path)?, 0);
    let p = unsafe { vp_ios_frame(path.as_ptr(), at_ms, edge as c_int, quality.into(), exact, &mut len) };
    bytes(p, len)
}

/// Background of the dark and the light theme (`--bg` in `app.css`).
const BG: (u32, u32) = (0x12141a, 0xf7f8fa);

/// Shows the theme's background instead of white while the page loads.
pub fn start_color(window: &tauri::WebviewWindow, theme: &str) {
    let (dark, light) = match theme {
        "light" => (BG.1, BG.1),
        "system" => BG,
        _ => (BG.0, BG.0),
    };
    // SAFETY: runs on the main thread with the live WKWebView, a UIView.
    let _ = window.with_webview(move |w| unsafe { vp_ios_start_color(w.inner().cast(), dark, light) });
}

pub mod library {
    //! The photo library.
    use super::*;

    #[derive(Debug, Clone, Deserialize, serde::Serialize)]
    pub struct Album {
        pub id: String,
        pub name: String,
        pub count: u64,
    }

    #[derive(Debug, Clone, Deserialize)]
    pub struct Asset {
        pub id: String,
        pub name: String,
        pub size: u64,
        pub width: u32,
        pub height: u32,
        pub created: Option<i64>,
        pub modified: Option<i64>,
    }

    #[derive(Deserialize)]
    struct FileResult {
        path: Option<String>,
        error: Option<String>,
        #[serde(default)]
        away: bool,
    }

    /// "ask", "denied", "limited" (only the photos the user chose) or "granted".
    pub fn access(ask: bool) -> &'static str {
        match unsafe { vp_ios_photos_access(ask) } {
            0 => "ask",
            3 => "granted",
            4 => "limited",
            _ => "denied",
        }
    }

    pub fn albums() -> Vec<Album> {
        json(unsafe { vp_ios_photo_albums() }).unwrap_or_default()
    }

    /// `None`: no such album.
    pub fn count(album: &str) -> Option<u64> {
        let album = c(album)?;
        u64::try_from(unsafe { vp_ios_photo_count(album.as_ptr()) }).ok()
    }

    pub fn list(album: &str) -> Option<Vec<Asset>> {
        let album = c(album)?;
        json(unsafe { vp_ios_photo_list(album.as_ptr()) })
    }

    pub fn ids(album: &str) -> Option<Vec<String>> {
        let album = c(album)?;
        json(unsafe { vp_ios_photo_ids(album.as_ptr()) })
    }

    /// Changes whenever the asset is edited (and sometimes when it is not).
    pub fn version(id: &str) -> i64 {
        c(id).map_or(0, |id| unsafe { vp_ios_photo_version(id.as_ptr()) })
    }

    /// Length of a video (ms); `None` when the item is gone.
    pub fn duration(id: &str) -> Option<i64> {
        let id = c(id)?;
        Some(unsafe { vp_ios_photo_duration(id.as_ptr()) }).filter(|d| *d >= 0)
    }

    pub enum FileError {
        /// Only in iCloud, and downloading was not allowed.
        Away,
        Failed(String),
    }

    /// Hears how far a download is (0..1); returning true gives up, where that is possible.
    pub type Progress<'a> = &'a (dyn Fn(f64) -> bool + Sync);

    extern "C" fn on_progress(ctx: *mut c_void, done: f64) -> bool {
        // SAFETY: `ctx` is the `Progress` `file` waits with; no call comes after its end.
        unsafe { (*ctx.cast::<Progress>())(done) }
    }

    /// Where the asset's file can be read; `copy` is written only if the library has no
    /// readable file of its own for it. Downloads from iCloud only with `download`.
    pub fn file(id: &str, copy: &Path, download: Option<Progress>) -> Result<String, FileError> {
        let (Some(id), Some(copy)) = (c(id), c_path(copy)) else { return Err(FileError::Failed("invalid path".into())) };
        #[cfg(target_abi = "sim")]
        pretend(id.to_str().unwrap_or_default(), download)?;
        let network = download.is_some();
        let mut progress: Progress = download.unwrap_or(&|_| false);
        let ctx = (&raw mut progress).cast::<c_void>();
        let r: Option<FileResult> = json(unsafe { vp_ios_photo_file(id.as_ptr(), copy.as_ptr(), network, on_progress, ctx) });
        match r {
            Some(FileResult { path: Some(p), .. }) => Ok(p),
            Some(FileResult { away: true, .. }) => Err(FileError::Away),
            r => Err(FileError::Failed(r.and_then(|r| r.error).unwrap_or_else(|| "failed".into()))),
        }
    }

    /// The simulator has no iCloud Photos. `VP_TEST_CLOUD=online` makes originals act as if
    /// they were only there until downloaded, `offline` as if that failed.
    #[cfg(target_abi = "sim")]
    fn pretend(id: &str, download: Option<Progress>) -> Result<(), FileError> {
        static HERE: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        let Ok(mode) = std::env::var("VP_TEST_CLOUD") else { return Ok(()) };
        if HERE.lock().unwrap().iter().any(|h| h == id) {
            return Ok(());
        }
        let Some(progress) = download else { return Err(FileError::Away) };
        for i in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if progress(i as f64 / 50.0) {
                return Err(FileError::Failed("given up".into()));
            }
            if mode == "offline" && i == 10 {
                return Err(FileError::Failed("offline".into()));
            }
        }
        crate::applog::info("photos", format!("test download of {id}"));
        HERE.lock().unwrap().push(id.into());
        Ok(())
    }

    pub fn preview(id: &str, edge: u32, quality: u8) -> Option<ScaledImage> {
        let (id, mut len, mut w, mut h) = (c(id)?, 0, 0, 0);
        let p = unsafe { vp_ios_photo_preview(id.as_ptr(), edge as c_int, quality.into(), &mut len, &mut w, &mut h) };
        Some(ScaledImage { data: bytes(p, len)?, width: w as u32, height: h as u32, png: false })
    }
}

pub mod places {
    //! Folders and files outside the app the user picked (other apps, iCloud Drive, USB
    //! drives). iOS lets the app back in only through a bookmark made at that time, which is
    //! kept here. The path behind a bookmark can change (a drive plugged in again), so every
    //! path a place ever had leads to the present one (`vp_core::container::moved`).
    use std::path::PathBuf;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use serde::Serialize;

    use super::*;
    use crate::platform::StorageRoot;

    const FILE: &str = "places.json";
    /// Places that are away are tried again at most this often.
    const RETRY: Duration = Duration::from_secs(5);

    #[derive(Clone, Serialize, Deserialize)]
    struct Place {
        path: String,
        bookmark: String,
        /// Earlier paths of this place.
        #[serde(default)]
        was: Vec<String>,
    }

    #[derive(Default)]
    struct State {
        places: Vec<Place>,
        loaded: bool,
        tried: Option<Instant>,
    }

    static DIR: OnceLock<PathBuf> = OnceLock::new();
    static STATE: Mutex<State> = Mutex::new(State { places: Vec::new(), loaded: false, tried: None });

    #[derive(Deserialize)]
    struct Opened {
        path: Option<String>,
        bookmark: Option<String>,
    }

    fn there(path: &str) -> bool {
        let p = Path::new(path);
        if p.is_dir() { std::fs::read_dir(p).is_ok() } else { std::fs::File::open(p).is_ok() }
    }

    fn save(places: &[Place]) {
        let Some(dir) = DIR.get() else { return };
        let _ = std::fs::create_dir_all(dir);
        if let Ok(j) = serde_json::to_vec_pretty(places) {
            let _ = std::fs::write(dir.join(FILE), j);
        }
    }

    /// Reopens the remembered places in the background; whoever needs them waits in [`retry`].
    pub fn init(config_dir: PathBuf) {
        let _ = DIR.set(config_dir);
        std::thread::spawn(retry);
    }

    /// Reopens places that are not reachable. Returns whether any came back.
    pub fn retry() -> bool {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if !s.loaded {
            s.loaded = true;
            s.places = DIR
                .get()
                .and_then(|d| std::fs::read(d.join(FILE)).ok())
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
        } else if s.tried.is_some_and(|t| t.elapsed() < RETRY) {
            return false;
        }
        s.tried = Some(Instant::now());
        let (mut back, mut changed) = (false, false);
        for p in &mut s.places {
            if there(&p.path) {
                continue;
            }
            let Some(b) = c(&p.bookmark) else { continue };
            let Some(Opened { path: Some(path), bookmark }) = json(unsafe { vp_ios_reopen(b.as_ptr()) }) else { continue };
            if let Some(b) = bookmark {
                p.bookmark = b;
                changed = true;
            }
            if path != p.path {
                p.was.retain(|w| *w != path);
                p.was.push(std::mem::replace(&mut p.path, path));
                changed = true;
            }
            back |= there(&p.path);
        }
        for p in &s.places {
            // A former path may meanwhile be where another place is (two drives in turn).
            for w in p.was.iter().filter(|w| !s.places.iter().any(|o| o.path == **w)) {
                vp_core::container::moved(w, &p.path);
            }
        }
        if changed {
            save(&s.places);
        }
        back
    }

    /// Shows the system picker; the place stays open to the app from then on.
    pub fn pick(folder: bool) -> Option<String> {
        retry();
        let Opened { path: Some(path), bookmark } = json(unsafe { vp_ios_pick(folder) })? else { return None };
        // The app's own folder is always open, and listed already.
        if !vp_core::container::is_external(Path::new(&path)) {
            return Some(vp_core::container::current(path));
        }
        if let Some(bookmark) = bookmark {
            let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
            let was = s.places.iter().find(|p| p.path == path).map(|p| p.was.clone()).unwrap_or_default();
            s.places.retain(|p| p.path != path);
            for p in &mut s.places {
                p.was.retain(|w| *w != path);
            }
            s.places.insert(0, Place { path: path.clone(), bookmark, was });
            // What is there now is what this path means.
            vp_core::container::moved(&path, &path);
            save(&s.places);
        }
        Some(path)
    }

    /// Picked folders that can be read now.
    pub fn roots() -> Vec<StorageRoot> {
        retry();
        let s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        s.places
            .iter()
            .filter(|p| Path::new(&p.path).is_dir() && there(&p.path))
            .map(|p| StorageRoot {
                kind: "picked".into(),
                name: Path::new(&p.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                path: p.path.clone(),
            })
            .collect()
    }
}
