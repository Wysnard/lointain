//! Space cookie jars on disk, before Chromium starts: where each lives, removing the folders of
//! deleted spaces, and the upgrade's copy of the original profile's logins.
//!
//! Jar 0 is the original profile (`<profile>/Default`, Chromium's global context). Jar `n` is
//! `<profile>/Jar-n`, beside it: CEF wants a profile's cache path inside the root cache path.
//! Chromium holds a jar's files open while it runs, so its folder is only ever removed or
//! made here, before `initialize`.

use std::path::{Path, PathBuf};

/// Jars whose upgrade copy failed at this start (they start signed out): the app says so.
static FAILED: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());

/// The jars whose copy of the original logins failed at this start, once.
pub fn take_seed_failures() -> Vec<u64> {
    std::mem::take(&mut *FAILED.lock().unwrap())
}

/// What a jar folder's name starts with.
const PREFIX: &str = "Jar-";

/// What of the original profile an upgraded space starts with: what keeps a person signed in
/// (cookies, site storage, saved logins, site settings, extension storage). Caches, service
/// workers and Chromium's signed preferences stay behind.
const SEED: &[&str] = &[
    "Cookies",
    "Cookies-journal",
    "Network",
    "Local Storage",
    "IndexedDB",
    "Login Data",
    "Login Data-journal",
    "Login Data For Account",
    "Login Data For Account-journal",
    "Web Data",
    "Web Data-journal",
    "Preferences",
    "Local Extension Settings",
    "Extension State",
];

/// The folder of jar `jar` under the profile root `root`.
pub(crate) fn folder(root: &Path, jar: u64) -> PathBuf {
    if jar == 0 { root.join("Default") } else { root.join(format!("{PREFIX}{jar}")) }
}

/// What of the original profile goes once no space uses it (its space was signed out or
/// deleted): the stores that hold only web sites' logins and traces. Local Storage and IndexedDB
/// stay: extensions keep their own state there too, and no space reads them any more.
/// The cookie store: a reset of the first Space empties it at once (`DropJar(0)`), so the
/// next start leaves it alone.
const COOKIE_STORE: &[&str] = &["Cookies", "Cookies-journal", "Network"];

const ORIGINAL_SITE_DATA: &[&str] = &[
    "Cookies",
    "Cookies-journal",
    "Network",
    "Login Data",
    "Login Data-journal",
    "Login Data For Account",
    "Login Data For Account-journal",
    "Web Data",
    "Web Data-journal",
    "Session Storage",
    "Service Worker",
    "Cache",
    "Code Cache",
    "File System",
];

/// The jars that have a folder under the profile root `root` (not 0, the original profile).
pub fn on_disk(root: &Path) -> Vec<u64> {
    let mut v: Vec<u64> = std::fs::read_dir(root)
        .map(|d| d.flatten().filter_map(|e| jar_of(&e.file_name().to_string_lossy())).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// The jar a folder name belongs to (`Jar-3` is 3), or `None` for any other folder.
fn jar_of(name: &str) -> Option<u64> {
    name.strip_prefix(PREFIX).and_then(|n| n.parse().ok()).filter(|n| *n != 0)
}

/// Removes every jar folder `keep` does not name (and a copy cut short), then starts each jar
/// in `seed` that has no folder yet as a copy of the original profile. Returns the jars removed
/// and the jars seeded, for the log and the tests.
pub(crate) fn tidy(root: &Path, keep: &[u64], seed: &[u64], wipe_original: bool) -> (Vec<u64>, Vec<u64>) {
    let mut removed = vec![];
    if let Ok(dir) = std::fs::read_dir(root) {
        for e in dir.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with(PREFIX) && name.ends_with(".seeding") {
                let _ = std::fs::remove_dir_all(e.path());
            } else if let Some(j) = jar_of(&name)
                && !keep.contains(&j)
                && std::fs::remove_dir_all(e.path()).is_ok()
            {
                removed.push(j);
            }
        }
    }
    let original = folder(root, 0);
    // No space uses the original profile any more: its sites' logins and caches go. Its space
    // was reset: the reset already deleted its cookies through Chromium, so the cookie store
    // stays (sign-ins made after the reset survive this start); the rest goes, with the sites'
    // own storage (Local Storage, IndexedDB, where some keep their sign-in). Extensions keep
    // their settings in their own folders.
    if !keep.contains(&0) || wipe_original {
        let unowned = !keep.contains(&0);
        let storage: &[&str] = if wipe_original { &["Local Storage", "IndexedDB"] } else { &[] };
        for item in ORIGINAL_SITE_DATA.iter().filter(|i| unowned || !COOKIE_STORE.contains(i)).chain(storage) {
            let p = original.join(item);
            let _ = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
        }
    }
    let mut seeded = vec![];
    for &j in seed.iter().filter(|j| **j != 0 && keep.contains(j)) {
        let to = folder(root, j);
        if to.exists() || !original.exists() {
            continue;
        }
        // Copied beside, then renamed: a start cut short leaves a `.seeding` folder, never a
        // half-copied jar.
        let tmp = root.join(format!("{PREFIX}{j}.seeding"));
        let ok = std::fs::create_dir_all(&tmp).is_ok()
            && SEED.iter().all(|item| {
                let from = original.join(item);
                !from.exists() || copy(&from, &tmp.join(item)).is_ok()
            })
            && std::fs::rename(&tmp, &to).is_ok();
        if ok {
            seeded.push(j);
        } else {
            let _ = std::fs::remove_dir_all(&tmp);
            eprintln!("lointain: could not copy your logins into space jar {j}; that space starts signed out");
            FAILED.lock().unwrap().push(j);
        }
    }
    removed.sort();
    if !removed.is_empty() || !seeded.is_empty() {
        eprintln!("lointain: space jars: removed {removed:?}, started {seeded:?} from your logins");
    }
    (removed, seeded)
}

/// Copies a file or a folder, recursively.
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy(&e.path(), &to.join(e.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        // One folder per call: tests run side by side, and a clock can give two the same time.
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("lointain-jars-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Default/Network")).unwrap();
        std::fs::write(d.join("Default/Network/Cookies"), "signed in").unwrap();
        std::fs::write(d.join("Default/Cookies"), "old cookies").unwrap();
        std::fs::create_dir_all(d.join("Default/Cache")).unwrap();
        std::fs::write(d.join("Default/Cache/blob"), "big").unwrap();
        d
    }

    #[test]
    fn jar_folders_sit_beside_the_original_profile() {
        let r = Path::new("/p");
        assert_eq!(folder(r, 0), Path::new("/p/Default"));
        assert_eq!(folder(r, 7), Path::new("/p/Jar-7"));
        assert_eq!((jar_of("Jar-7"), jar_of("Jar-0"), jar_of("Default"), jar_of("Jar-x")), (Some(7), None, None, None));
    }

    #[test]
    fn a_deleted_space_jar_folder_goes_and_the_others_stay() {
        let r = root();
        for j in [1, 2, 3] {
            std::fs::create_dir_all(folder(&r, j)).unwrap();
        }
        std::fs::create_dir_all(r.join("Jar-4.seeding")).unwrap();
        let (removed, seeded) = tidy(&r, &[0, 1, 3], &[], false);
        assert_eq!((removed, seeded), (vec![2], vec![]));
        assert!(folder(&r, 1).exists() && folder(&r, 3).exists() && !folder(&r, 2).exists());
        assert!(!r.join("Jar-4.seeding").exists(), "a copy cut short is cleared");
        assert!(r.join("Default/Network/Cookies").exists(), "the original profile is never touched");
        let _ = std::fs::remove_dir_all(r);
    }

    #[test]
    fn an_upgraded_space_starts_with_the_original_logins_once_and_without_caches() {
        let r = root();
        let (_, seeded) = tidy(&r, &[0, 1], &[1], false);
        assert_eq!(seeded, vec![1]);
        assert_eq!(std::fs::read_to_string(r.join("Jar-1/Network/Cookies")).unwrap(), "signed in");
        assert_eq!(std::fs::read_to_string(r.join("Jar-1/Cookies")).unwrap(), "old cookies");
        assert!(!r.join("Jar-1/Cache").exists(), "caches are not copied");
        // The jar has its own cookies now: a second start copies nothing over them.
        std::fs::write(r.join("Jar-1/Network/Cookies"), "other account").unwrap();
        let (_, again) = tidy(&r, &[0, 1], &[1], false);
        assert!(again.is_empty());
        assert_eq!(std::fs::read_to_string(r.join("Jar-1/Network/Cookies")).unwrap(), "other account");
        let _ = std::fs::remove_dir_all(r);
    }

    #[test]
    fn the_original_profiles_site_logins_go_once_no_space_uses_it() {
        let r = root();
        std::fs::create_dir_all(r.join("Default/Local Storage")).unwrap();
        std::fs::write(r.join("Default/Preferences"), "{}").unwrap();
        tidy(&r, &[0, 1], &[], false);
        assert!(r.join("Default/Network/Cookies").exists(), "still Personal's: kept");
        tidy(&r, &[1], &[], false);
        assert!(!r.join("Default/Network").exists() && !r.join("Default/Cookies").exists() && !r.join("Default/Cache").exists(), "logins and caches go");
        assert!(r.join("Default/Preferences").exists() && r.join("Default/Local Storage").exists(), "extensions' state stays");
        let _ = std::fs::remove_dir_all(r);
    }

    #[test]
    fn a_reset_of_the_original_profiles_space_empties_it_and_keeps_extensions() {
        let r = root();
        for d in ["Default/Local Storage", "Default/IndexedDB", "Default/Local Extension Settings"] {
            std::fs::create_dir_all(r.join(d)).unwrap();
        }
        std::fs::write(r.join("Default/Login Data"), "passwords").unwrap();
        std::fs::write(r.join("Default/Preferences"), "{}").unwrap();
        // Signed in again after the reset: those cookies are in the cookie store.
        std::fs::create_dir_all(r.join("Default/Network")).unwrap();
        std::fs::write(r.join("Default/Network/Cookies"), "signed in after the reset").unwrap();
        tidy(&r, &[0, 1], &[], true);
        for gone in ["Login Data", "Local Storage", "IndexedDB", "Cache"] {
            assert!(!r.join("Default").join(gone).exists(), "{gone} goes");
        }
        assert!(r.join("Default/Network/Cookies").exists(), "the reset emptied cookies already: new sign-ins stay");
        assert!(r.join("Default/Preferences").exists() && r.join("Default/Local Extension Settings").exists(), "extensions stay");
        let _ = std::fs::remove_dir_all(r);
    }

    #[test]
    fn the_jar_folders_on_disk_are_listed() {
        let r = root();
        for j in [3, 1] {
            std::fs::create_dir_all(folder(&r, j)).unwrap();
        }
        std::fs::create_dir_all(r.join("Jar-9.seeding")).unwrap();
        assert_eq!(on_disk(&r), vec![1, 3], "not the original profile, not a copy cut short");
        let _ = std::fs::remove_dir_all(r);
    }

    #[test]
    fn a_seed_for_a_jar_the_session_does_not_keep_is_ignored() {
        let r = root();
        assert_eq!(tidy(&r, &[0], &[5], false).1, Vec::<u64>::new());
        assert!(!folder(&r, 5).exists());
        let _ = std::fs::remove_dir_all(r);
    }
}
