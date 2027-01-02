//! The iOS photo library as a source (driver `photos`): one source per album, read-only. The
//! root is the album (see `vp_assets` in `ios/native.m`), a flat folder of its items.
//!
//! Items are named `<file name> <12 hex digits of the library's identifier>.<ext>`: names
//! repeat in a library (IMG_0001 comes round again), and the path is what tags and
//! statistics hang on, so it must not depend on what else the album holds.

use serde::Serialize;

pub const DRIVER: &str = "photos";
/// The Hidden album. iOS keeps it from apps while it is locked with Face ID (the default).
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub const HIDDEN: &str = "smart:205";

#[derive(Serialize)]
pub struct PhotoAlbum {
    /// The source root.
    pub id: String,
    /// The library's name for it; empty for the whole library.
    pub name: String,
    pub count: u64,
    pub hidden: bool,
}

#[derive(Serialize)]
pub struct PhotoAlbums {
    /// "denied", "limited" or "granted" ("ask": not iOS, or not asked).
    pub access: &'static str,
    pub albums: Vec<PhotoAlbum>,
}

/// Whether the album can be read now. An empty Hidden album counts as locked: iOS does not
/// say which it is, and taking it as emptied would mark every item missing.
#[cfg(target_os = "ios")]
pub fn available(root: &str) -> bool {
    use crate::ios::library;
    // Asked for with every search: the whole library need not be counted.
    matches!(library::access(false), "granted" | "limited")
        && (root.is_empty() || library::count(root).is_some_and(|n| n > 0 || root != HIDDEN))
}

#[cfg(not(target_os = "ios"))]
pub fn available(_root: &str) -> bool {
    false
}

/// Albums to choose from, after asking for access.
#[tauri::command]
pub async fn photo_albums() -> PhotoAlbums {
    #[cfg(target_os = "ios")]
    {
        tauri::async_runtime::spawn_blocking(|| {
            let access = crate::ios::library::access(true);
            let albums = if access == "denied" { Vec::new() } else { crate::ios::library::albums() };
            let albums = albums
                .into_iter()
                .map(|a| PhotoAlbum { hidden: a.id == HIDDEN, id: a.id, name: a.name, count: a.count })
                .collect();
            PhotoAlbums { access, albums }
        })
        .await
        .unwrap_or(PhotoAlbums { access: "denied", albums: Vec::new() })
    }
    #[cfg(not(target_os = "ios"))]
    PhotoAlbums { access: "ask", albums: Vec::new() }
}

/// `IMG_0001.HEIC` and an identifier → `IMG_0001 1A2B3C4D5E6F.HEIC`.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
fn item_name(name: &str, key: &str) -> String {
    let clean: String = name.chars().map(|c| if matches!(c, '/' | '\\' | ':') { '_' } else { c }).collect();
    match clean.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem} {key}.{ext}"),
        _ => format!("{clean} {key}"),
    }
}

/// The part of a library identifier (`UUID/L0/001`) that names an item.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
fn key_of_id(id: &str) -> String {
    id.chars().take_while(|c| *c != '/').filter(|c| c.is_ascii_alphanumeric()).take(12).collect::<String>().to_ascii_uppercase()
}

#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
fn key_of_name(path: &str) -> Option<&str> {
    let stem = match path.rsplit_once('.') {
        Some((stem, ext)) if !ext.contains(' ') => stem,
        _ => path,
    };
    stem.rsplit_once(' ').map(|(_, k)| k)
}

#[cfg(target_os = "ios")]
pub use driver::{Factory, init};

#[cfg(target_os = "ios")]
mod driver {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Condvar, Mutex, OnceLock};
    use std::time::{Duration, Instant, SystemTime};

    use vp_driver::{
        Capabilities, ConfigField, DriverError, DriverFactory, Entry, MediaDriver, MediaReader, Preview, Result, local::LocalDriver,
    };

    use super::{DRIVER, available, item_name, key_of_id, key_of_name};
    use crate::ios::library::{self, Asset, FileError};

    /// Copies of pictures read from the library (the OS may empty it).
    static COPIES: OnceLock<PathBuf> = OnceLock::new();
    /// Copies used this recently are never removed: something may be about to open them.
    const KEEP: Duration = Duration::from_secs(600);
    /// Items being read from the library now: one thread at a time each.
    static BUSY: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static FREED: Condvar = Condvar::new();

    struct Turn(String);

    impl Turn {
        /// Waits for the item's turn, or (`wait` false) gives up if it is not free soon.
        fn take(id: &str, wait: bool) -> Option<Turn> {
            let since = Instant::now();
            let mut busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
            while busy.iter().any(|b| b == id) {
                if !wait && since.elapsed() > Duration::from_secs(1) {
                    return None;
                }
                busy = FREED.wait_timeout(busy, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0;
            }
            busy.push(id.into());
            Some(Turn(id.into()))
        }
    }

    impl Drop for Turn {
        fn drop(&mut self) {
            BUSY.lock().unwrap_or_else(|e| e.into_inner()).retain(|b| *b != self.0);
            FREED.notify_all();
        }
    }

    pub fn init(cache_dir: PathBuf) {
        let _ = COPIES.set(cache_dir.join("photos"));
    }

    pub struct Factory;

    impl DriverFactory for Factory {
        fn kind(&self) -> &'static str {
            DRIVER
        }
        fn config_schema(&self) -> Vec<ConfigField> {
            Vec::new()
        }
        fn connect(&self, root: &str, _config: &serde_json::Value) -> Result<Arc<dyn MediaDriver>> {
            if !available(root) {
                return Err(DriverError::NotFound("the photo album cannot be read".into()));
            }
            Ok(Arc::new(Album { root: root.into(), known: Mutex::default(), ids: Mutex::default() }))
        }
    }

    struct Album {
        root: String,
        /// Items of the last listing, by name.
        known: Mutex<HashMap<String, Asset>>,
        /// Library identifiers by the key in an item's name, for use before any listing.
        ids: Mutex<HashMap<String, String>>,
    }

    impl Album {
        fn id(&self, path: &str) -> Result<String> {
            let missing = || DriverError::NotFound(path.into());
            if let Some(a) = self.known.lock().unwrap().get(path) {
                return Ok(a.id.clone());
            }
            let key = key_of_name(path).ok_or_else(missing)?;
            let mut ids = self.ids.lock().unwrap();
            if !ids.contains_key(key) {
                *ids = library::ids(&self.root).unwrap_or_default().into_iter().map(|id| (key_of_id(&id), id)).collect();
            }
            ids.get(key).cloned().ok_or_else(missing)
        }

        fn file(&self, path: &str) -> Result<PathBuf> {
            let id = self.id(path)?;
            let dir = COPIES.get().ok_or(DriverError::Unsupported(DRIVER))?;
            // An edited picture gets another copy. Asked each time: the last listing may
            // be older than the edit.
            let version = library::version(&id);
            let copy = dir.join(format!("{version}-{path}"));
            let download = crate::cloud::allowed();
            // While one thread downloads it, others that may not wait for that go without.
            let Some(_turn) = Turn::take(&id, download.is_some()) else { return Err(DriverError::Away(path.into())) };
            if let Ok(f) = std::fs::File::options().write(true).open(&copy) {
                let _ = f.set_modified(SystemTime::now());
                return Ok(copy);
            }
            std::fs::create_dir_all(dir)?;
            let part = dir.join(format!("{version}-{path}.part"));
            let _ = std::fs::remove_file(&part);
            let found = match (library::file(&id, &part, None), download) {
                (Err(FileError::Away), Some(media)) => {
                    // The attempt without the network may have left an empty file here.
                    let _ = std::fs::remove_file(&part);
                    fetch(&id, &part, path, media)
                }
                (r, _) => r,
            };
            let found = found.map_err(|e| match e {
                FileError::Away => DriverError::Away(path.into()),
                FileError::Failed(e) => DriverError::Io(std::io::Error::other(e)),
            })?;
            if Path::new(&found) != part {
                return Ok(found.into());
            }
            std::fs::rename(&part, &copy)?;
            trim(dir);
            Ok(copy)
        }
    }

    /// Downloads an original from iCloud, shown as task `icloud`. One the viewer no longer
    /// shows is given up.
    fn fetch(id: &str, part: &Path, path: &str, media: Option<i64>) -> std::result::Result<String, FileError> {
        let task = crate::tasks::begin("icloud", path, crate::tasks::Unit::Permille, Some(1000));
        let task = match media {
            Some(m) => task.media(m),
            None => task,
        };
        let given_up = || media.is_some_and(|m| !crate::sched::is_shown(m));
        let r = library::file(
            id,
            part,
            Some(&|done| {
                task.set((done.clamp(0.0, 1.0) * 1000.0) as u64, None);
                given_up()
            }),
        );
        match &r {
            Ok(_) => task.finish(),
            Err(_) if given_up() => task.cancelled(),
            Err(FileError::Failed(e)) => task.fail(e.clone()),
            Err(FileError::Away) => task.fail("in iCloud"),
        }
        r
    }

    /// Removes the copies unused the longest beyond `hardware.photo_copies_bytes`.
    fn trim(dir: &Path) {
        let limit = crate::recent::cached_app_settings().hardware.photo_copies_bytes;
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut files: Vec<_> = rd
            .flatten()
            .filter_map(|e| e.metadata().ok().and_then(|m| Some((m.modified().ok()?, m.len(), e.path()))))
            .collect();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        files.sort();
        for (used, size, path) in files {
            if total <= limit || used.elapsed().unwrap_or_default() < KEEP {
                break;
            }
            if std::fs::remove_file(path).is_ok() {
                total -= size;
            }
        }
    }

    fn entry(path: String, a: &Asset) -> Entry {
        Entry { path, is_dir: false, size: a.size, created_ms: a.created, modified_ms: a.modified, added_ms: a.created }
    }

    impl MediaDriver for Album {
        fn kind(&self) -> &'static str {
            DRIVER
        }

        fn capabilities(&self) -> Capabilities {
            Capabilities { write: false, watch: false, cheap_seek: true }
        }

        fn list(&self, dir: &str) -> Result<Vec<Entry>> {
            if !vp_driver::checked_components(dir)?.is_empty() {
                return Err(DriverError::NotFound(dir.into()));
            }
            // Access withdrawn or the Hidden album locked: an error, not an empty album.
            if !available(&self.root) {
                return Err(DriverError::NotFound("the photo album cannot be read".into()));
            }
            let assets = library::list(&self.root).ok_or_else(|| DriverError::NotFound(self.root.clone()))?;
            let known: HashMap<String, Asset> = assets.into_iter().map(|a| (item_name(&a.name, &key_of_id(&a.id)), a)).collect();
            let out = known.iter().map(|(n, a)| entry(n.clone(), a)).collect();
            *self.known.lock().unwrap() = known;
            Ok(out)
        }

        fn stat(&self, path: &str) -> Result<Entry> {
            if let Some(a) = self.known.lock().unwrap().get(path) {
                return Ok(entry(path.into(), a));
            }
            let m = std::fs::metadata(self.file(path)?)?;
            Ok(Entry { path: path.into(), is_dir: false, size: m.len(), created_ms: None, modified_ms: None, added_ms: None })
        }

        fn open(&self, path: &str) -> Result<Box<dyn MediaReader>> {
            let file = self.file(path)?;
            let (Some(dir), Some(name)) = (file.parent(), file.file_name().and_then(|n| n.to_str())) else {
                return Err(DriverError::NotFound(path.into()));
            };
            LocalDriver::new(dir).open(name)
        }

        fn local_path(&self, path: &str) -> Option<PathBuf> {
            self.file(path).ok()
        }

        fn delete(&self, _path: &str) -> Result<()> {
            Err(DriverError::Io(std::io::Error::other("photo albums are read-only; delete photos in the Photos app")))
        }

        fn image_size(&self, path: &str) -> Option<(u32, u32)> {
            self.known.lock().unwrap().get(path).filter(|a| a.width > 0 && a.height > 0).map(|a| (a.width, a.height))
        }

        fn duration_ms(&self, path: &str) -> Option<i64> {
            library::duration(&self.id(path).ok()?)
        }

        fn preview(&self, path: &str, edge: u32, quality: u8) -> Option<Preview> {
            // These can be transparent, which a JPEG preview would lose.
            let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
            if matches!(ext.as_str(), "png" | "gif" | "webp") && self.file(path).is_ok() {
                return None;
            }
            let p = library::preview(&self.id(path).ok()?, edge, quality)?;
            Some(Preview { jpeg: p.data, width: p.width, height: p.height })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_carry_the_identifier() {
        let key = key_of_id("1a2b3c4d-5E6F-7788-99AA-BBCCDDEEFF00/L0/001");
        assert_eq!(key, "1A2B3C4D5E6F");
        for (name, want) in [
            ("IMG_0001.HEIC", "IMG_0001 1A2B3C4D5E6F.HEIC"),
            ("여행 사진.v2.jpg", "여행 사진.v2 1A2B3C4D5E6F.jpg"),
            ("a/b:c.mov", "a_b_c 1A2B3C4D5E6F.mov"),
            ("noext", "noext 1A2B3C4D5E6F"),
            (".hidden", ".hidden 1A2B3C4D5E6F"),
        ] {
            let n = item_name(name, &key);
            assert_eq!(n, want);
            assert_eq!(key_of_name(&n), Some(key.as_str()), "{n}");
        }
        assert_eq!(key_of_name("plain.jpg"), None);
    }
}
