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

/// The original profile's folder (jar 0).
pub(crate) const ORIGINAL: &str = "Default";

/// What a jar folder's name starts with.
const PREFIX: &str = "Jar-";

/// Prefix for folders and files renamed aside under the profile root before Chromium starts so
/// their recursive deletion runs on a background thread without stalling startup. Every start
/// also sweeps any leftovers a previous crash or quick exit left behind.
const TRASH_PREFIX: &str = ".lointain-trash-";

/// Monotonic counter so two trashed items in the same process never pick the same name.
static TRASH_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Background threads deleting trashed jar folders, joined at shutdown and in tests.
static TRASH_THREADS: std::sync::Mutex<Vec<std::thread::JoinHandle<()>>> = std::sync::Mutex::new(Vec::new());

/// A fresh path under `root` for an item moved aside for background deletion.
fn trash_path(root: &Path) -> PathBuf {
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    loop {
        let seq = TRASH_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = root.join(format!("{TRASH_PREFIX}{pid}-{nanos}-{seq}"));
        if std::fs::symlink_metadata(&p).is_err() {
            return p;
        }
    }
}

/// Removes a file, symlink or directory without following symlinks.
fn remove_path(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Atomically renames `path` aside under `root` and queues it for background deletion. Falls back
/// to synchronous removal if `rename` fails. Returns `false` if `path` did not exist or could not
/// be removed.
fn move_to_trash(root: &Path, path: &Path, trash: &mut Vec<PathBuf>) -> bool {
    if std::fs::symlink_metadata(path).is_err() {
        return false;
    }
    let dst = trash_path(root);
    match std::fs::rename(path, &dst) {
        Ok(()) => {
            trash.push(dst);
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => remove_path(path).is_ok(),
    }
}

/// Spawns a background thread to delete `paths` (or deletes them synchronously if spawning fails,
/// so dropped logins are never left behind on disk). Under `cfg(test)`, deletes synchronously so
/// parallel tests tearing down temp directories never race with a background deletion thread.
fn delete_in_background(paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    #[cfg(test)]
    {
        for p in paths {
            let _ = remove_path(&p);
        }
        return;
    }
    #[cfg(not(test))]
    {
        let fallback = paths.clone();
        match std::thread::Builder::new().name("lointain-jar-trash".into()).spawn(move || {
            for p in paths {
                let _ = remove_path(&p);
            }
        }) {
            Ok(handle) => {
                let mut threads = TRASH_THREADS.lock().unwrap_or_else(|e| e.into_inner());
                threads.retain(|h| !h.is_finished());
                threads.push(handle);
            }
            Err(_) => {
                for p in fallback {
                    let _ = remove_path(&p);
                }
            }
        }
    }
}

/// Waits for any background jar-trash deletion threads started by [`tidy`] to finish.
pub(crate) fn wait_for_trash_cleanup() {
    // Locked until they have finished: with the list emptied first, a second caller (tests run side
    // by side) would find nothing to wait for while its own deletion still ran.
    for h in TRASH_THREADS.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
        let _ = h.join();
    }
}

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
    if jar == 0 { root.join(ORIGINAL) } else { root.join(format!("{PREFIX}{jar}")) }
}

/// What of the original profile goes when its jar is let go (its space deleted): the stores that
/// hold only web sites' logins and traces. Local Storage, IndexedDB, Service Worker and File
/// System stay: extensions keep their own state there too.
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
    "Cache",
    "Code Cache",
];

/// What of the original profile goes at the start after its space was reset (it keeps the
/// profile: its extensions live there): saved passwords, autofill and caches. The cookie store
/// stays (the reset emptied it at once, through Chromium, and sign-ins made since must survive),
/// and so do Local Storage, IndexedDB, Service Worker and File System, which extensions share
/// with sites: the reset dialog says that sites' storage stays.
const ORIGINAL_RESET_DATA: &[&str] = &[
    "Login Data",
    "Login Data-journal",
    "Login Data For Account",
    "Login Data For Account-journal",
    "Web Data",
    "Web Data-journal",
    "Session Storage",
    "Cache",
    "Code Cache",
];

/// The jars that have a folder under the profile root `root` (not 0, the original profile).
pub fn on_disk(root: &Path) -> Vec<u64> {
    let mut v: Vec<u64> = std::fs::read_dir(root)
        .map(|d| d.flatten().filter_map(|e| jar_of(&e.file_name().to_string_lossy())).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// The profiles whose history Chromium keeps on disk: the original one (0) and every jar that was
/// ever opened.
pub fn with_history(root: &Path) -> Vec<u64> {
    std::iter::once(0).chain(on_disk(root).into_iter().filter(|j| folder(root, *j).join("History").exists())).collect()
}

/// Removes Chromium's own saved session (`Sessions`) from the original profile and every jar on
/// disk. Chromium restores it after an unclean exit as windows of its own, outside Lointain's
/// window (a space's YouTube or Wikipedia tab, opened again beside the browser): Lointain
/// restores its tabs itself.
pub(crate) fn forget_chrome_sessions(root: &Path) {
    for j in std::iter::once(0).chain(on_disk(root)) {
        let _ = std::fs::remove_dir_all(folder(root, j).join("Sessions"));
    }
}

/// The jar a folder name belongs to (`Jar-3` is 3), or `None` for any other folder.
fn jar_of(name: &str) -> Option<u64> {
    name.strip_prefix(PREFIX).and_then(|n| n.parse().ok()).filter(|n| *n != 0)
}

/// Removes the folder of every jar in `dropped` (let go on purpose, as `Profile/jars.json`
/// records it) and a copy cut short, then starts each jar in `seed` that has no folder yet as a
/// copy of the original profile. A folder no space names is never removed for that alone.
///
/// Dropped jars, interrupted `.seeding` copies and wiped `Default/*` entries are renamed aside
/// atomically before Chromium starts and deleted on a background thread; any leftover trash from
/// a prior crash or quick exit is swept on the same background thread.
/// Returns the jars removed and the jars seeded, for the log and the tests.
pub(crate) fn tidy(root: &Path, dropped: &[u64], seed: &[u64], wipe_original: bool) -> (Vec<u64>, Vec<u64>) {
    let started = std::time::Instant::now();
    let mut removed = vec![];
    let mut trash = vec![];
    if let Ok(dir) = std::fs::read_dir(root) {
        for e in dir.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with(TRASH_PREFIX) {
                trash.push(e.path());
            } else if name.starts_with(PREFIX) && name.ends_with(".seeding") {
                let _ = move_to_trash(root, &e.path(), &mut trash);
            } else if let Some(j) = jar_of(&name)
                && dropped.contains(&j)
                && move_to_trash(root, &e.path(), &mut trash)
            {
                removed.push(j);
            }
        }
    }
    if !removed.is_empty() {
        forget_profiles(root, &removed);
    }
    let original = folder(root, 0);
    let items: &[&str] = if dropped.contains(&0) { ORIGINAL_SITE_DATA } else if wipe_original { ORIGINAL_RESET_DATA } else { &[] };
    for item in items {
        let _ = move_to_trash(root, &original.join(item), &mut trash);
    }
    let mut seeded = vec![];
    for &j in seed.iter().filter(|j| **j != 0 && !dropped.contains(j)) {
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
                !from.exists() || clone_or_copy(&from, &tmp.join(item)).is_ok()
            })
            && std::fs::rename(&tmp, &to).is_ok();
        if ok {
            seeded.push(j);
        } else {
            let _ = move_to_trash(root, &tmp, &mut trash);
            eprintln!("lointain: could not copy your logins into space jar {j}; that space starts signed out");
            FAILED.lock().unwrap().push(j);
        }
    }
    delete_in_background(trash);
    removed.sort();
    if !removed.is_empty() || !seeded.is_empty() {
        eprintln!("lointain: space jars: removed {removed:?}, started {seeded:?} from your logins in {} ms", started.elapsed().as_millis());
    }
    (removed, seeded)
}

/// Takes the folders of `jars` out of Chromium's own list of profiles (`Local State`). It opens the
/// profiles it had open last at its next start, and would make an empty one again under the name of
/// a jar just removed, which then reads as logins no Space uses.
fn forget_profiles(root: &Path, jars: &[u64]) {
    let file = root.join("Local State");
    let Some(mut state) = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else { return };
    let Some(profile) = state.get_mut("profile").and_then(|p| p.as_object_mut()) else { return };
    let gone = |v: &serde_json::Value| v.as_str().and_then(jar_of).is_some_and(|j| jars.contains(&j));
    for list in ["last_active_profiles", "profiles_order"] {
        if let Some(l) = profile.get_mut(list).and_then(|l| l.as_array_mut()) {
            l.retain(|v| !gone(v));
        }
    }
    if let Some(known) = profile.get_mut("info_cache").and_then(|c| c.as_object_mut()) {
        known.retain(|name, _| !jar_of(name).is_some_and(|j| jars.contains(&j)));
    }
    if profile.get("last_used").is_some_and(gone) {
        profile.remove("last_used");
    }
    let tmp = root.join("Local State.lointain");
    if let Ok(json) = serde_json::to_vec(&state)
        && std::fs::write(&tmp, json).is_ok()
    {
        let _ = std::fs::rename(&tmp, &file);
    }
}

/// Copies a file or a folder: on APFS a clone (copy-on-write: instant, and no disk used until
/// either side changes), elsewhere a plain recursive copy.
fn clone_or_copy(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        unsafe extern "C" {
            fn clonefile(src: *const std::ffi::c_char, dst: *const std::ffi::c_char, flags: u32) -> std::ffi::c_int;
        }
        if let (Ok(a), Ok(b)) = (std::ffi::CString::new(from.as_os_str().as_bytes()), std::ffi::CString::new(to.as_os_str().as_bytes()))
            // SAFETY: two valid, NUL-terminated paths; clonefile reads them and writes `to` only.
            && unsafe { clonefile(a.as_ptr(), b.as_ptr(), 0) } == 0
        {
            return Ok(());
        }
    }
    copy(from, to)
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

    /// Chromium is not told to open a removed jar again, and every other word of its state stays.
    #[test]
    fn a_removed_jar_leaves_chromiums_list_of_profiles() {
        let d = root();
        for j in [2, 3] {
            std::fs::create_dir_all(folder(&d, j)).unwrap();
        }
        let file = d.join("Local State");
        std::fs::write(&file, r#"{"os_crypt":{"key":"k"},"profile":{"info_cache":{"Default":{},"Jar-2":{},"Jar-3":{"name":"x"}},"last_active_profiles":["Jar-2","Jar-3"],"last_used":"Jar-2","profiles_order":["Default","Jar-2","Jar-3"]}}"#).unwrap();
        assert_eq!(tidy(&d, &[2], &[], false).0, [2]);
        let now: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let want = serde_json::json!({"os_crypt":{"key":"k"},"profile":{"info_cache":{"Default":{},"Jar-3":{"name":"x"}},"last_active_profiles":["Jar-3"],"profiles_order":["Default","Jar-3"]}});
        assert_eq!(now, want);
        // A state that cannot be read is left alone.
        std::fs::write(&file, "not json").unwrap();
        tidy(&d, &[3], &[], false);
        assert_eq!(std::fs::read(&file).unwrap(), b"not json");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn jar_folders_sit_beside_the_original_profile() {
        let r = Path::new("/p");
        assert_eq!(folder(r, 0), Path::new("/p/Default"));
        assert_eq!(folder(r, 7), Path::new("/p/Jar-7"));
        assert_eq!((jar_of("Jar-7"), jar_of("Jar-0"), jar_of("Default"), jar_of("Jar-x")), (Some(7), None, None, None));
    }

    #[test]
    fn a_dropped_jar_folder_goes_and_every_other_stays() {
        let r = root();
        for j in [1, 2, 3] {
            std::fs::create_dir_all(folder(&r, j)).unwrap();
        }
        std::fs::create_dir_all(r.join("Jar-4.seeding")).unwrap();
        // Only jar 2 was let go: 1 and 3 stay, whether a session names them or not.
        let (removed, seeded) = tidy(&r, &[2], &[], false);
        assert_eq!((removed, seeded), (vec![2], vec![]));
        assert!(folder(&r, 1).exists() && folder(&r, 3).exists() && !folder(&r, 2).exists());
        assert!(!r.join("Jar-4.seeding").exists(), "a copy cut short is cleared");
        assert!(r.join("Default/Network/Cookies").exists(), "the original profile is never touched");
        let _ = std::fs::remove_dir_all(r);
    }

    #[test]
    fn an_upgraded_space_starts_with_the_original_logins_once_and_without_caches() {
        let r = root();
        let (_, seeded) = tidy(&r, &[], &[1], false);
        assert_eq!(seeded, vec![1]);
        assert_eq!(std::fs::read_to_string(r.join("Jar-1/Network/Cookies")).unwrap(), "signed in");
        assert_eq!(std::fs::read_to_string(r.join("Jar-1/Cookies")).unwrap(), "old cookies");
        assert!(!r.join("Jar-1/Cache").exists(), "caches are not copied");
        // The jar has its own cookies now: a second start copies nothing over them.
        std::fs::write(r.join("Jar-1/Network/Cookies"), "other account").unwrap();
        let (_, again) = tidy(&r, &[], &[1], false);
        assert!(again.is_empty());
        assert_eq!(std::fs::read_to_string(r.join("Jar-1/Network/Cookies")).unwrap(), "other account");
        let _ = std::fs::remove_dir_all(r);
    }

    #[test]
    fn the_original_profiles_site_logins_go_only_once_it_is_let_go() {
        let r = root();
        std::fs::create_dir_all(r.join("Default/Local Storage")).unwrap();
        std::fs::write(r.join("Default/Preferences"), "{}").unwrap();
        tidy(&r, &[], &[], false);
        assert!(r.join("Default/Network/Cookies").exists(), "named by no space, but not let go: kept");
        tidy(&r, &[0], &[], false);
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
        for d in ["Default/Service Worker", "Default/File System"] {
            std::fs::create_dir_all(r.join(d)).unwrap();
        }
        tidy(&r, &[], &[], true);
        for gone in ["Login Data", "Cache"] {
            assert!(!r.join("Default").join(gone).exists(), "{gone} goes");
        }
        assert!(r.join("Default/Network/Cookies").exists(), "the reset emptied cookies already: new sign-ins stay");
        // Finding 3 (review of e42fc20): extensions keep state in the storage they share with
        // sites, and the dialog says extensions stay: that storage stays, and the dialog says so.
        for kept in ["Preferences", "Local Extension Settings", "Local Storage", "IndexedDB", "Service Worker", "File System"] {
            assert!(r.join("Default").join(kept).exists(), "{kept} stays");
        }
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
        assert_eq!(tidy(&r, &[5], &[5], false).1, Vec::<u64>::new(), "a dropped jar is never seeded");
        assert!(!folder(&r, 5).exists());
        let _ = std::fs::remove_dir_all(r);
    }

    #[test]
    fn chromiums_saved_sessions_go_from_every_profile_and_nothing_else_does() {
        let r = root();
        for j in [0, 2] {
            std::fs::create_dir_all(folder(&r, j).join("Sessions")).unwrap();
            std::fs::write(folder(&r, j).join("Sessions/Session_1"), "youtube").unwrap();
        }
        std::fs::write(folder(&r, 2).join("Cookies"), "signed in").unwrap();
        forget_chrome_sessions(&r);
        assert!(!folder(&r, 0).join("Sessions").exists(), "the original profile's");
        assert!(!folder(&r, 2).join("Sessions").exists(), "a jar's: Chromium reopened its tabs in windows of its own");
        assert_eq!(std::fs::read_to_string(folder(&r, 2).join("Cookies")).unwrap(), "signed in");
        assert_eq!(std::fs::read_to_string(r.join("Default/Network/Cookies")).unwrap(), "signed in");
        let _ = std::fs::remove_dir_all(r);
    }

    #[test]
    fn leftover_trash_from_a_prior_crash_is_deleted_even_with_nothing_else_to_tidy() {
        let r = root();
        let leftover_dir = r.join(format!("{TRASH_PREFIX}99999-1-0"));
        let leftover_file = r.join(format!("{TRASH_PREFIX}99999-1-1"));
        std::fs::create_dir_all(leftover_dir.join("Network")).unwrap();
        std::fs::write(leftover_dir.join("Network/Cookies"), "old logins").unwrap();
        std::fs::write(&leftover_file, "old passwords").unwrap();
        assert!(on_disk(&r).is_empty(), "trash folders are never mistaken for jars");

        let (removed, seeded) = tidy(&r, &[], &[], false);
        assert!(removed.is_empty() && seeded.is_empty());
        wait_for_trash_cleanup();

        assert!(!leftover_dir.exists(), "leftover trash folder is deleted on the next start");
        assert!(!leftover_file.exists(), "leftover trash file is deleted on the next start");
        assert!(r.join("Default/Network/Cookies").exists(), "the active profile stays intact");
        let _ = std::fs::remove_dir_all(r);
    }

    #[test]
    fn dropped_jar_and_wiped_original_are_gone_immediately_and_trash_finishes_in_background() {
        let r = root();
        std::fs::create_dir_all(folder(&r, 2).join("Cache")).unwrap();
        std::fs::write(folder(&r, 2).join("Cache/blob"), "cached").unwrap();
        std::fs::write(r.join("Default/Login Data"), "passwords").unwrap();

        let (removed, _) = tidy(&r, &[2], &[], true);
        // Visible immediately before Chromium starts, without waiting for the background thread.
        assert_eq!(removed, vec![2]);
        assert!(!folder(&r, 2).exists());
        assert!(!r.join("Default/Cache").exists());
        assert!(!r.join("Default/Login Data").exists());
        assert!(!on_disk(&r).contains(&2));

        wait_for_trash_cleanup();
        let remaining_trash: Vec<_> = std::fs::read_dir(&r)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(TRASH_PREFIX))
            .collect();
        assert!(remaining_trash.is_empty(), "background thread deleted all trash: {remaining_trash:?}");
        let _ = std::fs::remove_dir_all(r);
    }

    #[test]
    fn repeated_wipes_do_not_collide_with_leftover_trash() {
        let r = root();
        let leftover = r.join(format!("{TRASH_PREFIX}1-0-0"));
        std::fs::create_dir_all(&leftover).unwrap();
        std::fs::write(leftover.join("stale"), "from crash").unwrap();
        std::fs::create_dir_all(r.join("Default/Local Storage")).unwrap();

        tidy(&r, &[], &[], true);
        assert!(!r.join("Default/Cache").exists());
        assert!(r.join("Default/Local Storage").exists());
        wait_for_trash_cleanup();
        assert!(!leftover.exists());

        // A second wipe on a later start also succeeds without colliding.
        std::fs::create_dir_all(r.join("Default/Cache")).unwrap();
        std::fs::write(r.join("Default/Cache/new"), "fresh").unwrap();
        tidy(&r, &[], &[], true);
        assert!(!r.join("Default/Cache").exists());
        wait_for_trash_cleanup();
        let _ = std::fs::remove_dir_all(r);
    }
}
