//! Lets extensions reach the Mac apps they work with (Bitwarden's and 1Password's own apps, for
//! Touch ID). Such an app leaves a small file (a native messaging manifest) in the folder of each
//! browser it knows, and Chromium looks for it only in this profile's own folder, which no app
//! knows. So each start links the files left for other browsers into it, before Chromium runs.
//!
//! Links, not copies: an app that moves or takes its file back is followed. This opens an app to
//! no new extension: Chromium still starts it only for the extensions its file names.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

const FOLDER: &str = "NativeMessagingHosts";

/// The browsers' folders in `~/Library/Application Support`. When two hold a file of the same
/// name, the first one's is used.
const BROWSERS: [&str; 6] = ["Google/Chrome", "Chromium", "Microsoft Edge", "BraveSoftware/Brave-Browser", "Vivaldi", "Arc/User Data"];

/// Where an app installed for every user of this Mac leaves Chrome's file.
const EVERY_USER: &str = "/Library/Google/Chrome";

/// The folders to look in, for the person whose home folder is `home`.
pub fn sources(home: &Path) -> Vec<PathBuf> {
    let support = home.join("Library/Application Support");
    BROWSERS.iter().map(|b| support.join(b)).chain([PathBuf::from(EVERY_USER)]).map(|b| b.join(FOLDER)).collect()
}

/// Makes the links in `profile` match what is in `sources` now. A file or a link that is not one
/// of ours is left alone, and wins over a browser's of the same name.
pub fn link(profile: &Path, sources: &[PathBuf]) -> std::io::Result<()> {
    let mut wanted: BTreeMap<OsString, PathBuf> = BTreeMap::new();
    for entry in sources.iter().filter_map(|s| std::fs::read_dir(s).ok()).flatten().flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "json") && path.is_file() {
            wanted.entry(entry.file_name()).or_insert(path);
        }
    }
    let folder = profile.join(FOLDER);
    for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
        let Ok(target) = std::fs::read_link(entry.path()) else { continue };
        let ours = target.parent().is_some_and(|p| sources.iter().any(|s| s == p));
        if ours && wanted.get(&entry.file_name()) != Some(&target) {
            std::fs::remove_file(entry.path())?;
        }
    }
    if wanted.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(&folder)?;
    for (name, target) in wanted {
        match std::os::unix::fs::symlink(target, folder.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_files_are_linked_followed_and_let_go() {
        let root = std::env::temp_dir().join(format!("lointain-native-apps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (chrome, edge, profile) = (root.join("chrome"), root.join("edge"), root.join("Profile"));
        let sources = [chrome.clone(), edge.clone(), root.join("not installed")];
        std::fs::create_dir_all(&chrome).unwrap();
        std::fs::create_dir_all(&edge).unwrap();
        let read = |name: &str| std::fs::read_to_string(profile.join(FOLDER).join(name)).ok();

        link(&profile, &sources).unwrap();
        assert!(!profile.exists(), "no app: nothing is made");

        std::fs::write(chrome.join("vault.json"), "chrome's").unwrap();
        std::fs::write(edge.join("vault.json"), "edge's").unwrap();
        std::fs::write(edge.join("own.json"), "edge's").unwrap();
        std::fs::write(edge.join("notes.txt"), "").unwrap();
        std::fs::create_dir_all(profile.join(FOLDER)).unwrap();
        std::fs::write(profile.join(FOLDER).join("own.json"), "the person's").unwrap();
        for _ in 0..2 {
            link(&profile, &sources).unwrap();
            assert_eq!(read("vault.json").as_deref(), Some("chrome's"), "the first browser's");
            assert_eq!(read("own.json").as_deref(), Some("the person's"), "a file already there stays");
            assert_eq!(read("notes.txt"), None);
        }

        std::fs::remove_file(chrome.join("vault.json")).unwrap();
        link(&profile, &sources).unwrap();
        assert_eq!(read("vault.json").as_deref(), Some("edge's"), "a link whose file went is made again");

        std::fs::remove_file(edge.join("vault.json")).unwrap();
        link(&profile, &sources).unwrap();
        assert!(profile.join(FOLDER).join("vault.json").symlink_metadata().is_err(), "the app took its file back");
        assert_eq!(read("own.json").as_deref(), Some("the person's"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
