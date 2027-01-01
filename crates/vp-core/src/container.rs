//! iOS keeps an app's files in a container folder whose name can change with every app
//! update, so absolute paths saved earlier (source roots, recent bundles) go stale while the
//! files move along. So can the place of a folder outside the app, such as a USB drive
//! plugged in again ([`moved`]). Saved paths are read through [`current`].

use std::sync::RwLock;

/// (earlier path, present path) of folders outside the container.
static MOVED: RwLock<Vec<(String, String)>> = RwLock::new(Vec::new());

const MARKER: &str = "/Containers/Data/Application/";

/// Records that what was at `from` is now at `to` (the same path: it is there again).
pub fn moved(from: &str, to: &str) {
    let mut m = MOVED.write().unwrap_or_else(|e| e.into_inner());
    m.retain(|(f, _)| f != from);
    if from != to {
        m.push((from.into(), to.into()));
    }
}

/// Where the saved `path` is now (iOS; elsewhere paths stay as they are).
pub fn current(path: String) -> String {
    if !cfg!(target_os = "ios") {
        return path;
    }
    if let Some(p) = std::env::var("HOME").ok().and_then(|home| rebase(&path, &home)) {
        return p;
    }
    follow(&path, &MOVED.read().unwrap_or_else(|e| e.into_inner())).unwrap_or(path)
}

/// Whether `path` is outside the app's own storage (iOS): on a drive or another app's
/// storage, where files can vanish at any time and shared memory files are unreliable.
pub fn is_external(path: &std::path::Path) -> bool {
    cfg!(target_os = "ios") && !path.to_string_lossy().contains(MARKER)
}

fn follow(path: &str, moved: &[(String, String)]) -> Option<String> {
    let inside = |from: &str| path.strip_prefix(from).filter(|r| r.is_empty() || r.starts_with('/')).map(str::to_string);
    let (from, to) = moved.iter().filter(|(f, _)| inside(f).is_some()).max_by_key(|(f, _)| f.len())?;
    Some(format!("{to}{}", inside(from)?))
}

/// The same place under `home`, for a path inside any app container.
fn rebase(path: &str, home: &str) -> Option<String> {
    let (_, rest) = path.split_once(MARKER)?;
    let inside = rest.split_once('/').map_or("", |(_, p)| p);
    let home = home.trim_end_matches('/');
    Some(if inside.is_empty() { home.to_string() } else { format!("{home}/{inside}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_container_paths_only() {
        let home = "/var/mobile/Containers/Data/Application/NEW";
        let moved = |p: &str| rebase(p, home);
        assert_eq!(moved("/var/mobile/Containers/Data/Application/OLD/Documents/사진").unwrap(), format!("{home}/Documents/사진"));
        assert_eq!(moved("/private/var/mobile/Containers/Data/Application/OLD/Documents").unwrap(), format!("{home}/Documents"));
        assert_eq!(moved("/var/mobile/Containers/Data/Application/OLD").unwrap(), home);
        assert_eq!(moved(&format!("{home}/Documents/a")).unwrap(), format!("{home}/Documents/a"));
        assert_eq!(moved("/var/mobile/Containers/Shared/AppGroup/X/a"), None);
        assert_eq!(moved("shards/a.vpshard"), None);
        assert_eq!(moved("smb://nas/photos"), None);
    }

    #[test]
    fn follows_the_most_specific_folder() {
        let m = [("/v/USB".to_string(), "/v/USB 1".to_string()), ("/v/USB/사진".into(), "/w/사진".into())];
        assert_eq!(follow("/v/USB/a.vpbun", &m).unwrap(), "/v/USB 1/a.vpbun");
        assert_eq!(follow("/v/USB/사진/b", &m).unwrap(), "/w/사진/b");
        assert_eq!(follow("/v/USB", &m).unwrap(), "/v/USB 1");
        assert_eq!(follow("/v/USB2/a", &m), None);
    }
}
