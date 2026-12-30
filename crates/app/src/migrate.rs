//! Off-thread macOS browser discovery and migration (Chrome, Arc, Safari, Brave, Firefox, Search).
//! Reads bookmarks and recent history without blocking the UI thread or locking live browser DBs.

use std::path::{Path, PathBuf};
use std::process::Command;

use lointain_core::bookmark_import::parse_bookmarks_file_str;
use lointain_core::import::{
    BrowserKind, ImportBundle, ImportedBookmark, ImportedSpace, SEARCH_HISTORY_LIMIT,
    parse_chromium_bookmarks, parse_safari_bookmarks_json, parse_search_archive,
    parse_search_bookmarks, parse_search_history, parse_search_pins_by_space,
    parse_search_session_tabs, parse_search_spaces, parse_search_spaces_json,
};

use crate::browser_db::BrowserDb;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedBrowser {
    pub kind: BrowserKind,
    pub installed: bool,
    pub profile_path: Option<PathBuf>,
    pub needs_permission: bool,
    pub note: String,
}

fn home_dir() -> PathBuf {
    std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("/tmp"))
}

/// Scans standard macOS browser profile locations. Fast filesystem checks only; still call off
/// the UI thread.
pub fn detect_browsers() -> Vec<DetectedBrowser> {
    let home = home_dir();
    let app_support = home.join("Library/Application Support");
    BrowserKind::ALL
        .into_iter()
        .map(|kind| match kind {
            BrowserKind::Chrome => detect_chromium(kind, app_support.join("Google/Chrome/Default")),
            BrowserKind::Arc => detect_chromium(kind, app_support.join("Arc/User Data/Default")),
            BrowserKind::Brave => detect_chromium(kind, app_support.join("BraveSoftware/Brave-Browser/Default")),
            BrowserKind::Firefox => detect_firefox(&app_support.join("Firefox/Profiles")),
            BrowserKind::Safari => detect_safari(&home.join("Library/Safari")),
            BrowserKind::Search => detect_search(app_support.join("Search")),
        })
        .collect()
}

fn detect_chromium(kind: BrowserKind, default_profile: PathBuf) -> DetectedBrowser {
    let has_bookmarks = default_profile.join("Bookmarks").is_file();
    let has_history = default_profile.join("History").is_file();
    if has_bookmarks || has_history {
        let note = match (has_bookmarks, has_history) {
            (true, true) => "Bookmarks and history ready".into(),
            (true, false) => "Bookmarks ready".into(),
            (false, true) => "History ready".into(),
            (false, false) => unreachable!(),
        };
        DetectedBrowser {
            kind,
            installed: true,
            profile_path: Some(default_profile),
            needs_permission: false,
            note,
        }
    } else {
        DetectedBrowser {
            kind,
            installed: false,
            profile_path: None,
            needs_permission: false,
            note: "Not found on this Mac".into(),
        }
    }
}

fn detect_firefox(profiles_dir: &Path) -> DetectedBrowser {
    let found = std::fs::read_dir(profiles_dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.join("places.sqlite").is_file())
        .max_by_key(|p| {
            let preferred = p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains("default-release"));
            let mtime = p.join("places.sqlite").metadata().and_then(|m| m.modified()).ok();
            (preferred, mtime)
        });
    if let Some(profile) = found {
        DetectedBrowser {
            kind: BrowserKind::Firefox,
            installed: true,
            profile_path: Some(profile),
            needs_permission: false,
            note: "Bookmarks and history ready".into(),
        }
    } else {
        DetectedBrowser {
            kind: BrowserKind::Firefox,
            installed: false,
            profile_path: None,
            needs_permission: false,
            note: "Not found on this Mac".into(),
        }
    }
}

fn detect_safari(safari_dir: &Path) -> DetectedBrowser {
    let plist = safari_dir.join("Bookmarks.plist");
    if std::fs::File::open(&plist).is_ok() {
        DetectedBrowser {
            kind: BrowserKind::Safari,
            installed: true,
            profile_path: Some(safari_dir.to_path_buf()),
            needs_permission: false,
            note: "Bookmarks and history ready".into(),
        }
    } else if Path::new("/Applications/Safari.app").exists() || Path::new("/System/Cryptexes/App/System/Applications/Safari.app").exists() {
        DetectedBrowser {
            kind: BrowserKind::Safari,
            installed: true,
            profile_path: Some(safari_dir.to_path_buf()),
            needs_permission: true,
            note: "Grant Full Disk Access or import a Bookmarks.plist".into(),
        }
    } else {
        DetectedBrowser {
            kind: BrowserKind::Safari,
            installed: false,
            profile_path: None,
            needs_permission: false,
            note: "Not found on this Mac".into(),
        }
    }
}

pub(crate) fn detect_search(profile_dir: PathBuf) -> DetectedBrowser {
    let has_bookmarks = profile_dir.join("bookmarks.json").is_file() || profile_dir.join("pins.json").is_file();
    let has_history = profile_dir.join("history.json").is_file();
    let has_tabs = profile_dir.join("session.json").is_file() || profile_dir.join("archive.json").is_file();
    if has_bookmarks || has_history || has_tabs {
        let note = match (has_bookmarks, has_tabs, has_history) {
            (true, true, true) => "Bookmarks, tabs and history ready".into(),
            (true, false, true) => "Bookmarks and history ready".into(),
            (true, true, false) => "Bookmarks and tabs ready".into(),
            (true, false, false) => "Bookmarks ready".into(),
            (false, true, true) => "Tabs and history ready".into(),
            (false, true, false) => "Tabs ready".into(),
            (false, false, true) => "History ready".into(),
            (false, false, false) => unreachable!(),
        };
        DetectedBrowser {
            kind: BrowserKind::Search,
            installed: true,
            profile_path: Some(profile_dir),
            needs_permission: false,
            note,
        }
    } else {
        DetectedBrowser {
            kind: BrowserKind::Search,
            installed: false,
            profile_path: None,
            needs_permission: false,
            note: "Not found on this Mac".into(),
        }
    }
}

/// Imports bookmarks and recent history from a detected browser profile. When only one of the two
/// can be read, it comes alone and `ImportBundle::unread` names the other.
pub fn import_browser(kind: BrowserKind, profile: &Path) -> Result<ImportBundle, String> {
    match kind {
        BrowserKind::Chrome | BrowserKind::Arc | BrowserKind::Brave => import_chromium(profile),
        BrowserKind::Firefox => import_firefox(profile),
        BrowserKind::Safari => import_safari(profile),
        BrowserKind::Search => import_search(profile),
    }
}

/// Shared read-only loader for Search Browser's `pins.json` and `bookmarks.json`.
/// Returns `(pins, bookmarks, unread)` where `unread` names `"pins"` and/or `"bookmarks"` if a
/// present file could not be read or parsed.
pub(crate) fn read_search_pins_and_bookmarks(
    profile: &Path,
) -> (Vec<ImportedBookmark>, Vec<ImportedBookmark>, Vec<&'static str>) {
    let (groups, bookmarks, unread) = read_search_pins_by_space_and_bookmarks(profile);
    let mut seen = std::collections::HashSet::new();
    let mut pins = Vec::new();
    for (_, group) in groups {
        for pin in group {
            if seen.insert(pin.url.clone()) {
                pins.push(pin);
            }
        }
    }
    (pins, bookmarks, unread)
}

fn read_search_pins_by_space_and_bookmarks(
    profile: &Path,
) -> (Vec<(String, Vec<ImportedBookmark>)>, Vec<ImportedBookmark>, Vec<&'static str>) {
    let mut unread = Vec::new();
    let mut pin_groups = Vec::new();
    let mut bookmarks = Vec::new();

    let pins_path = profile.join("pins.json");
    if pins_path.is_file() {
        let parsed = std::fs::read_to_string(&pins_path)
            .map_err(|e| format!("Could not read pins.json: {e}"))
            .and_then(|raw| parse_search_pins_by_space(&raw));
        pin_groups = or_unread(parsed, "pins", &mut unread);
    }

    let bm_path = profile.join("bookmarks.json");
    if bm_path.is_file() {
        let parsed = std::fs::read_to_string(&bm_path)
            .map_err(|e| format!("Could not read bookmarks.json: {e}"))
            .and_then(|raw| parse_search_bookmarks(&raw));
        bookmarks = or_unread(parsed, "bookmarks", &mut unread);
    }

    (pin_groups, bookmarks, unread)
}

fn import_search(profile: &Path) -> Result<ImportBundle, String> {
    let (pin_groups, raw_bookmarks, mut unread) = read_search_pins_by_space_and_bookmarks(profile);

    // Space metadata: prefer `spaces.json` if present, otherwise fall back to `icloud.json`.
    // When multiple pin spaces exist and neither yields Space names, report `"Space names"` in `unread`.
    let mut loaded_spaces: Vec<(String, String, Option<usize>)> = Vec::new();
    let spaces_path = profile.join("spaces.json");
    let icloud_path = profile.join("icloud.json");
    if spaces_path.is_file() {
        match std::fs::read_to_string(&spaces_path)
            .map_err(|e| format!("Could not read spaces.json: {e}"))
            .and_then(|raw| parse_search_spaces_json(&raw))
        {
            Ok(spaces) => loaded_spaces = spaces,
            Err(e) => eprintln!("lointain: import: could not read Search spaces.json: {e}"),
        }
    }
    if loaded_spaces.is_empty() && icloud_path.is_file() {
        match std::fs::read_to_string(&icloud_path)
            .map_err(|e| format!("Could not read icloud.json: {e}"))
            .and_then(|raw| parse_search_spaces(&raw))
        {
            Ok(spaces) => loaded_spaces = spaces,
            Err(e) => eprintln!("lointain: import: could not read Search Space names: {e}"),
        }
    }
    if pin_groups.len() > 1 && loaded_spaces.is_empty() {
        unread.push("Space names");
    }

    let mut pins_by_id: std::collections::HashMap<String, Vec<ImportedBookmark>> =
        pin_groups.into_iter().collect();
    let mut ordered_space_ids: Vec<(String, String, Option<usize>)> = Vec::new();
    let mut seen_space_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (id, name, colour) in loaded_spaces {
        if seen_space_ids.insert(id.clone()) {
            ordered_space_ids.push((id, name, colour));
        }
    }
    let mut remaining_pin_ids: Vec<String> = pins_by_id
        .keys()
        .filter(|id| !seen_space_ids.contains(*id))
        .cloned()
        .collect();
    remaining_pin_ids.sort();
    for id in remaining_pin_ids {
        ordered_space_ids.push((id, String::new(), None));
    }

    // Route each Search Browser Space cleanly:
    // - When there is only one Space, its pins always go to Personal alongside bookmarks and tabs
    //   regardless of its name.
    // - With multiple Spaces, a Space named "Personal" (or the unnamed default Space) routes to
    //   Personal; every other Space (including empty named Spaces like "Travel") becomes its own
    //   `ImportedSpace` so pins from different Spaces never mix.
    let sole_space = ordered_space_ids.len() == 1;
    let mut pins = Vec::new();
    let mut extra_spaces = Vec::new();
    for (space_id, meta_name, colour) in ordered_space_ids {
        let group_pins = pins_by_id.remove(&space_id).unwrap_or_default();
        let is_personal = sole_space
            || meta_name.eq_ignore_ascii_case("personal")
            || (meta_name.is_empty() && space_id == "00000000-0000-0000-0000-000000000001");
        if is_personal {
            pins.extend(group_pins);
        } else {
            let name = if meta_name.is_empty() {
                format!("Search Space {}", extra_spaces.len() + 2)
            } else {
                meta_name
            };
            extra_spaces.push(ImportedSpace { name, colour, pins: group_pins });
        }
    }

    // Only exclude bookmarks already pinned in the primary Personal space so bookmarks pinned in
    // another Space stay in their Personal folder.
    let pin_urls: std::collections::HashSet<&str> = pins.iter().map(|p| p.url.as_str()).collect();
    let bookmarks = raw_bookmarks
        .into_iter()
        .filter(|bm| !pin_urls.contains(bm.url.as_str()))
        .collect();

    let mut bundle = ImportBundle {
        pins,
        bookmarks,
        history: Vec::new(),
        tabs: Vec::new(),
        archive: Vec::new(),
        extra_spaces,
        unread,
    };

    let hist_path = profile.join("history.json");
    if hist_path.is_file() {
        let history = std::fs::read_to_string(&hist_path)
            .map_err(|e| format!("Could not read history.json: {e}"))
            .and_then(|raw| parse_search_history(&raw, SEARCH_HISTORY_LIMIT));
        bundle.history = or_unread(history, "history", &mut bundle.unread);
    }

    let session_path = profile.join("session.json");
    if session_path.is_file() {
        let tabs = std::fs::read_to_string(&session_path)
            .map_err(|e| format!("Could not read session.json: {e}"))
            .and_then(|raw| parse_search_session_tabs(&raw));
        bundle.tabs = or_unread(tabs, "tabs", &mut bundle.unread);
    }

    let archive_path = profile.join("archive.json");
    if archive_path.is_file() {
        let archive = std::fs::read_to_string(&archive_path)
            .map_err(|e| format!("Could not read archive.json: {e}"))
            .and_then(|raw| parse_search_archive(&raw));
        bundle.archive = or_unread(archive, "archive", &mut bundle.unread);
    }

    unless_empty(bundle, "No bookmarks, tabs or history found in Search Browser.")
}

fn import_chromium(profile: &Path) -> Result<ImportBundle, String> {
    let mut bundle = ImportBundle::default();
    let bm_path = profile.join("Bookmarks");
    if bm_path.is_file() {
        let bookmarks = std::fs::read_to_string(&bm_path)
            .map_err(|e| format!("Could not read Bookmarks: {e}"))
            .and_then(|raw| parse_chromium_bookmarks(&raw));
        bundle.bookmarks = or_unread(bookmarks, "bookmarks", &mut bundle.unread);
    }
    let hist_path = profile.join("History");
    if hist_path.is_file() {
        let query = "SELECT url, title, visit_count, CAST((last_visit_time/1000000 - 11644473600) AS INTEGER) FROM urls WHERE url LIKE 'http%' ORDER BY last_visit_time DESC LIMIT 300;";
        let history = BrowserDb::open(&hist_path).and_then(|db| db.history(query));
        bundle.history = or_unread(history, "history", &mut bundle.unread);
    }
    unless_empty(bundle, "No bookmarks or history found in this profile.")
}

fn import_firefox(profile: &Path) -> Result<ImportBundle, String> {
    let places = profile.join("places.sqlite");
    if !places.is_file() {
        return Err("Firefox places.sqlite not found.".into());
    }
    let db = BrowserDb::open(&places).map_err(|e| format!("Could not read Firefox bookmarks and history: {e}"))?;
    let mut bundle = ImportBundle::default();
    let bm_q = "SELECT p.url, coalesce(b.title, p.title), NULL FROM moz_bookmarks b JOIN moz_places p ON b.fk = p.id WHERE b.type = 1 AND p.url LIKE 'http%' ORDER BY b.dateAdded DESC LIMIT 300;";
    bundle.bookmarks = or_unread(db.bookmarks(bm_q), "bookmarks", &mut bundle.unread);
    let hist_q = "SELECT url, title, coalesce(visit_count, 1), CAST(coalesce(last_visit_date, 0)/1000000 AS INTEGER) FROM moz_places WHERE url LIKE 'http%' AND visit_count > 0 ORDER BY last_visit_date DESC LIMIT 300;";
    bundle.history = or_unread(db.history(hist_q), "history", &mut bundle.unread);
    unless_empty(bundle, "No bookmarks or history found in Firefox.")
}

fn import_safari(safari_dir: &Path) -> Result<ImportBundle, String> {
    let mut bundle = ImportBundle::default();
    let plist = safari_dir.join("Bookmarks.plist");
    if std::fs::File::open(&plist).is_err() {
        return Err("Safari data is protected by macOS. Grant Full Disk Access in System Settings or pick an exported bookmarks file.".into());
    }
    let out = Command::new("plutil")
        .args(["-convert", "json", "-o", "-"])
        .arg(&plist)
        .output()
        .map_err(|e| format!("Could not read Safari bookmarks: {e}"))?;
    if out.status.success() {
        let json = String::from_utf8_lossy(&out.stdout);
        bundle.bookmarks = or_unread(parse_safari_bookmarks_json(&json), "bookmarks", &mut bundle.unread);
    } else {
        let why = String::from_utf8_lossy(&out.stderr).trim().to_string();
        bundle.bookmarks = or_unread(Err(why), "bookmarks", &mut bundle.unread);
    }
    let hist = safari_dir.join("History.db");
    if hist.is_file() {
        let q = "SELECT i.url, \
                 (SELECT v.title FROM history_visits v WHERE v.history_item = i.id ORDER BY v.visit_time DESC LIMIT 1), \
                 coalesce(i.visit_count, 1), \
                 CAST(coalesce((SELECT MAX(v.visit_time) FROM history_visits v WHERE v.history_item = i.id), 0) + 978307200 AS INTEGER) \
                 FROM history_items i \
                 WHERE i.url LIKE 'http%' \
                 ORDER BY (SELECT MAX(v.visit_time) FROM history_visits v WHERE v.history_item = i.id) DESC \
                 LIMIT 300;";
        let history = BrowserDb::open(&hist).and_then(|db| db.history(q));
        bundle.history = or_unread(history, "history", &mut bundle.unread);
    }
    unless_empty(bundle, "No Safari bookmarks or history found.")
}

/// What was read, or nothing with `what` noted as unread: the other half is still worth having.
fn or_unread<T>(read: Result<Vec<T>, String>, what: &'static str, unread: &mut Vec<&'static str>) -> Vec<T> {
    read.unwrap_or_else(|e| {
        eprintln!("lointain: import: could not read the {what}: {e}");
        unread.push(what);
        vec![]
    })
}

fn unless_empty(bundle: ImportBundle, nothing: &str) -> Result<ImportBundle, String> {
    if !bundle.pins.is_empty()
        || !bundle.bookmarks.is_empty()
        || !bundle.history.is_empty()
        || !bundle.tabs.is_empty()
        || !bundle.archive.is_empty()
        || !bundle.extra_spaces.is_empty()
    {
        Ok(bundle)
    } else if bundle.unread.is_empty() {
        Err(nothing.into())
    } else {
        Err(format!("Could not read the {}.", bundle.unread.join(" and ")))
    }
}

/// Opens a native macOS file picker (via osascript) to choose an exported HTML, Chromium/Search
/// Browser JSON, or Safari `.plist` bookmarks file.
pub fn pick_bookmarks_file() -> Result<Option<ImportBundle>, String> {
    let out = Command::new("osascript")
        .args([
            "-e",
            "POSIX path of (choose file with prompt \"Choose a bookmarks file from Chrome, Safari, Firefox or Search Browser.\")",
        ])
        .output()
        .map_err(|e| format!("Could not open file picker: {e}"))?;
    if !out.status.success() {
        return Ok(None);
    }
    let path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    if !path.is_file() {
        return Ok(None);
    }
    let bookmarks = if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("plist")) {
        let converted = Command::new("plutil")
            .args(["-convert", "json", "-o", "-"])
            .arg(&path)
            .output()
            .map_err(|e| format!("plutil failed: {e}"))?;
        if !converted.status.success() {
            return Err("Could not decode plist file.".into());
        }
        parse_safari_bookmarks_json(&String::from_utf8_lossy(&converted.stdout))?
    } else {
        let filename = path.file_name().and_then(|n| n.to_str()).unwrap_or("bookmarks");
        let raw = std::fs::read_to_string(&path).map_err(|e| format!("Could not read file: {e}"))?;
        parse_bookmarks_file_str(filename, &raw)?
    };
    unless_empty(ImportBundle { bookmarks, ..Default::default() }, "No web bookmarks found in this file.").map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn profile(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lointain-migrate-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const PLACES: &str = "CREATE TABLE moz_places(id INTEGER PRIMARY KEY, url TEXT, title TEXT, visit_count INTEGER, last_visit_date INTEGER);
        CREATE TABLE moz_bookmarks(id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER, parent INTEGER, position INTEGER, title TEXT, dateAdded INTEGER);";

    /// An open browser keeps its newest pages in the `-wal` beside the database, for as long as it
    /// likes, and holds a lock.
    #[test]
    fn pages_still_in_an_open_browsers_log_are_imported_and_its_files_left_alone() {
        let chromium = "CREATE TABLE urls(url TEXT, title TEXT, visit_count INTEGER, last_visit_time INTEGER);";
        let safari = "CREATE TABLE history_items(id INTEGER PRIMARY KEY, url TEXT, visit_count INTEGER);
            CREATE TABLE history_visits(history_item INTEGER, title TEXT, visit_time REAL);";
        let cases = [
            (BrowserKind::Chrome, "History", chromium, "INSERT INTO urls VALUES ('https://new.example/', 'New', 3, 13344473600000000);"),
            (
                BrowserKind::Firefox,
                "places.sqlite",
                PLACES,
                "INSERT INTO moz_places VALUES (1, 'https://new.example/', 'New', 3, 1700000000000000);
                 INSERT INTO moz_bookmarks VALUES (11, 1, 1, 10, 0, 'Kept', 1);",
            ),
            (
                BrowserKind::Safari,
                "History.db",
                safari,
                "INSERT INTO history_items VALUES (1, 'https://new.example/', 3); INSERT INTO history_visits VALUES (1, 'New', 721692800.5);",
            ),
        ];
        for (kind, file, tables, newest) in cases {
            // Safari's bookmarks go through plutil, which only a Mac has.
            if kind == BrowserKind::Safari && !cfg!(target_os = "macos") {
                continue;
            }
            let dir = profile(&format!("wal-{}", kind.id()));
            if kind == BrowserKind::Safari {
                std::fs::write(dir.join("Bookmarks.plist"), r#"<plist version="1.0"><dict/></plist>"#).unwrap();
            }
            let browser = Connection::open(dir.join(file)).unwrap();
            browser.execute_batch("PRAGMA locking_mode = EXCLUSIVE; PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;").unwrap();
            browser.execute_batch(tables).unwrap();
            browser.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
            browser.execute_batch(newest).unwrap();
            let files = || {
                let mut all: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).map(|p| (std::fs::read(&p).unwrap(), p)).collect();
                all.sort_by(|a, b| a.1.cmp(&b.1));
                all
            };
            let before = files();

            let got = import_browser(kind, &dir).unwrap();
            let page = &got.history[0];
            assert_eq!((page.url.as_str(), page.title.as_str(), page.visits, page.last), ("https://new.example/", "New", 3, 1_700_000_000), "{kind:?}");
            assert_eq!(got.unread, Vec::<&str>::new());
            if kind == BrowserKind::Firefox {
                assert_eq!(got.bookmarks[0].title, "Kept");
                assert_eq!(crate::bookmark_import::read_browser_bookmarks(kind, &dir).unwrap().folders[0].bookmarks[0].title, "Kept", "Settings too");
            }
            assert!(files() == before, "{kind:?}: nothing written to its files or beside them");
            drop(browser);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn a_half_that_cannot_be_read_is_named_and_the_other_half_still_comes() {
        let dir = profile("unread");
        std::fs::write(dir.join("History"), "not a database, but long enough to be looked at as one by SQLite".repeat(20)).unwrap();
        assert_eq!(import_browser(BrowserKind::Chrome, &dir).unwrap_err(), "Could not read the history.");
        std::fs::write(dir.join("Bookmarks"), r#"{"roots":{"other":{"type":"url","name":"A","url":"https://a.example/"}}}"#).unwrap();
        let got = import_browser(BrowserKind::Chrome, &dir).unwrap();
        assert_eq!((got.bookmarks.len(), got.unread), (1, vec!["history"]));

        let places = Connection::open(dir.join("places.sqlite")).unwrap();
        places.execute_batch(PLACES).unwrap();
        places.execute_batch("INSERT INTO moz_places VALUES (1, 'https://a.example/', 'A', 1, 1); DROP TABLE moz_bookmarks;").unwrap();
        let got = import_browser(BrowserKind::Firefox, &dir).unwrap();
        assert_eq!((got.history.len(), got.unread), (1, vec!["bookmarks"]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_migration_imports_pins_nested_bookmarks_history_and_reports_unread_without_mutating() {
        // Control: empty or missing directory reports not installed and returns Err.
        let empty = profile("search-empty");
        let det_empty = detect_search(empty.clone());
        assert!(!det_empty.installed);
        assert!(import_browser(BrowserKind::Search, &empty).is_err());
        let _ = std::fs::remove_dir_all(&empty);

        // Full profile: pins prioritized first, nested bookmarks preserved, Apple-epoch history converted.
        let dir = profile("search-full");
        std::fs::write(
            dir.join("pins.json"),
            r#"{"00000000-0000-0000-0000-000000000001":[{"id":"p1","home":"https://pin.example/","title":"Pinned Site","letter":"P","titled":true}]}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("bookmarks.json"),
            r#"[
                {"id":"b1","title":"Pinned Dup","url":"https://pin.example/"},
                {"id":"f1","title":"Work","children":[
                    {"id":"f2","title":"Specs","children":[
                        {"id":"b2","title":"RFC","url":"https://rfc.example/1"}
                    ]}
                ]},
                {"id":"b3","title":"Unsafe","url":"javascript:alert(1)"}
            ]"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("history.json"),
            r#"[
                {"key":"h1","url":"https://recent.example/","title":"Recent","count":4,"last":820338481.25},
                {"key":"h2","url":"chrome://settings","title":"Internal","count":9,"last":820338999.0}
            ]"#,
        )
        .unwrap();

        let snap = || {
            let mut all: Vec<_> = std::fs::read_dir(&dir)
                .unwrap()
                .map(|e| e.unwrap().path())
                .map(|p| (std::fs::read(&p).unwrap(), p))
                .collect();
            all.sort_by(|a, b| a.1.cmp(&b.1));
            all
        };
        let before = snap();

        let det = detect_search(dir.clone());
        assert!(det.installed);
        assert_eq!(det.note, "Bookmarks and history ready");

        let got = import_browser(BrowserKind::Search, &dir).unwrap();
        assert!(got.unread.is_empty());
        assert_eq!(got.pins.len(), 1);
        assert_eq!((got.pins[0].url.as_str(), got.pins[0].folder.as_deref()), ("https://pin.example/", Some("Pinned")));
        assert_eq!(got.bookmarks.len(), 1);
        assert_eq!((got.bookmarks[0].url.as_str(), got.bookmarks[0].folder.as_deref()), ("https://rfc.example/1", Some("Specs")));
        assert_eq!(got.history.len(), 1);
        assert_eq!((got.history[0].url.as_str(), got.history[0].visits, got.history[0].last), ("https://recent.example/", 4, 820_338_481 + 978_307_200));
        assert_eq!(snap(), before, "SearchBrowser files must never be modified");

        // Planted partial failure: corrupt history.json still imports pins & bookmarks and names history as unread.
        std::fs::write(dir.join("history.json"), "{broken json").unwrap();
        let partial = import_browser(BrowserKind::Search, &dir).unwrap();
        assert_eq!((partial.pins.len(), partial.bookmarks.len(), partial.history.len(), partial.unread), (1, 1, 0, vec!["history"]));

        // Planted partial failure: corrupt pins.json with valid bookmarks and history names only pins as unread.
        std::fs::write(dir.join("pins.json"), "bad json").unwrap();
        std::fs::write(dir.join("history.json"), r#"[{"url":"https://ok.example/","title":"Ok","count":2,"last":820000000.0}]"#).unwrap();
        let partial_pins = import_browser(BrowserKind::Search, &dir).unwrap();
        assert_eq!((partial_pins.pins.len(), partial_pins.bookmarks.len(), partial_pins.history.len(), partial_pins.unread), (0, 2, 1, vec!["pins"]));

        // Planted partial failure: corrupt bookmarks.json with valid history still imports history and names bookmarks as unread.
        std::fs::remove_file(dir.join("pins.json")).unwrap();
        std::fs::write(dir.join("bookmarks.json"), "not json").unwrap();
        let partial2 = import_browser(BrowserKind::Search, &dir).unwrap();
        assert_eq!((partial2.pins.len(), partial2.bookmarks.len(), partial2.history.len(), partial2.unread), (0, 0, 1, vec!["bookmarks"]));

        // Full multi-space + session.json + archive.json profile:
        let full = profile("search-all");
        std::fs::write(
            full.join("pins.json"),
            r#"{
                "00000000-0000-0000-0000-000000000001":[{"id":"p1","home":"https://home.example/","title":"Home"}],
                "00000000-0000-0000-0000-000000000002":[{"id":"p2","home":"https://work.example/","title":"Work"}]
            }"#,
        )
        .unwrap();
        std::fs::write(
            full.join("icloud.json"),
            r#"{"values":{"spaces":"W3siaWQiOiIwMDAwMDAwMC0wMDAwLTAwMDAtMDAwMC0wMDAwMDAwMDAwMDEiLCJuYW1lIjoiUGVyc29uYWwiLCJjb2xvdXIiOjB9LHsiaWQiOiIwMDAwMDAwMC0wMDAwLTAwMDAtMDAwMC0wMDAwMDAwMDAwMDIiLCJuYW1lIjoiV29yayIsImNvbG91ciI6Mn1d"}}"#,
        )
        .unwrap();
        std::fs::write(
            full.join("session.json"),
            r#"{"tabs":[{"url":"https://home.example/","pinID":"p1","title":"Home"},{"url":"https://tab1.example/","title":"Tab 1"}]}"#,
        )
        .unwrap();
        std::fs::write(
            full.join("archive.json"),
            r#"[{"id":"a1","url":"https://closed.example/","title":"Closed","closed":"2026-12-26T22:29:25Z"}]"#,
        )
        .unwrap();
        let det_all = detect_search(full.clone());
        assert!(det_all.installed);
        assert_eq!(det_all.note, "Bookmarks and tabs ready");
        let got_all = import_browser(BrowserKind::Search, &full).unwrap();
        assert!(got_all.unread.is_empty());
        assert_eq!(got_all.pins.len(), 1);
        assert_eq!(got_all.extra_spaces.len(), 1);
        assert_eq!(got_all.extra_spaces[0].name, "Work");
        assert_eq!(got_all.tabs.len(), 1);
        assert_eq!(got_all.archive.len(), 1);

        // Non-Personal first Space ("Work"), second Space ("Personal"), plus empty Space ("Travel"):
        // Work and Personal pins must never mix, and empty Travel Space must be preserved.
        let multi = profile("search-spaces-order");
        std::fs::write(
            multi.join("pins.json"),
            r#"{
                "sp-work":[{"id":"p1","home":"https://work.example/","title":"Work"}],
                "sp-personal":[{"id":"p2","home":"https://home.example/","title":"Home"}]
            }"#,
        )
        .unwrap();
        // Base64 of [{"id":"sp-work","name":"Work","colour":1},{"id":"sp-personal","name":"Personal","colour":0},{"id":"sp-travel","name":"Travel","colour":2}]
        std::fs::write(
            multi.join("icloud.json"),
            r#"{"values":{"spaces":"W3siaWQiOiJzcC13b3JrIiwibmFtZSI6IldvcmsiLCJjb2xvdXIiOjF9LHsiaWQiOiJzcC1wZXJzb25hbCIsIm5hbWUiOiJQZXJzb25hbCIsImNvbG91ciI6MH0seyJpZCI6InNwLXRyYXZlbCIsIm5hbWUiOiJUcmF2ZWwiLCJjb2xvdXIiOjJ9XQ=="}}"#,
        )
        .unwrap();
        let got_multi = import_browser(BrowserKind::Search, &multi).unwrap();
        assert_eq!(got_multi.pins.len(), 1);
        assert_eq!(got_multi.pins[0].url, "https://home.example/", "Personal pins route to Personal");
        assert_eq!(got_multi.extra_spaces.len(), 2, "Work and empty Travel both preserved");
        assert_eq!(got_multi.extra_spaces[0].name, "Work");
        assert_eq!(got_multi.extra_spaces[0].pins[0].url, "https://work.example/");
        assert_eq!(got_multi.extra_spaces[1].name, "Travel");
        assert!(got_multi.extra_spaces[1].pins.is_empty());
        let _ = std::fs::remove_dir_all(&multi);

        // Single Space named "Home" (not "Personal") via spaces.json: its pins still route to Personal.
        let single = profile("search-single-home");
        std::fs::write(
            single.join("pins.json"),
            r#"{"sp-home":[{"id":"p1","home":"https://home.example/","title":"Home"}]}"#,
        )
        .unwrap();
        std::fs::write(
            single.join("spaces.json"),
            r#"[{"id":"sp-home","name":"Home","colour":0}]"#,
        )
        .unwrap();
        let got_single = import_browser(BrowserKind::Search, &single).unwrap();
        assert_eq!(got_single.pins.len(), 1);
        assert_eq!(got_single.pins[0].url, "https://home.example/");
        assert!(got_single.extra_spaces.is_empty(), "single Space never splits pins from Personal");
        let _ = std::fs::remove_dir_all(&single);

        let _ = std::fs::remove_dir_all(&full);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
