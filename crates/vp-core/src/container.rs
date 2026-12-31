//! iOS keeps an app's files in a container folder whose name can change with every app
//! update, so absolute paths saved earlier (source roots, recent bundles) go stale while the
//! files move along. Saved paths are read through [`current`].

const MARKER: &str = "/Containers/Data/Application/";

/// `path`, moved to the app's present container if it points into an earlier one (iOS only).
pub fn current(path: String) -> String {
    if !cfg!(target_os = "ios") {
        return path;
    }
    match std::env::var("HOME") {
        Ok(home) => rebase(&path, &home).unwrap_or(path),
        Err(_) => path,
    }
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
}
