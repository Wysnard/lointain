//! Off-thread macOS browser discovery and migration (Chrome, Arc, Safari, Brave, Firefox).
//! Reads bookmarks and recent history without blocking the UI thread or locking live browser DBs.

use std::path::{Path, PathBuf};
use std::process::Command;

use lointain_core::import::{
    BrowserKind, ImportBundle, parse_chromium_bookmarks, parse_safari_bookmarks_json, parse_tsv_bookmarks,
    parse_tsv_history,
};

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

/// Imports bookmarks and recent history from a detected browser profile.
pub fn import_browser(kind: BrowserKind, profile: &Path) -> Result<ImportBundle, String> {
    match kind {
        BrowserKind::Chrome | BrowserKind::Arc | BrowserKind::Brave => import_chromium(profile),
        BrowserKind::Firefox => import_firefox(profile),
        BrowserKind::Safari => import_safari(profile),
    }
}

fn import_chromium(profile: &Path) -> Result<ImportBundle, String> {
    let mut bundle = ImportBundle::default();
    let bm_path = profile.join("Bookmarks");
    if bm_path.is_file() {
        let raw = std::fs::read_to_string(&bm_path).map_err(|e| format!("Could not read Bookmarks: {e}"))?;
        bundle.bookmarks = parse_chromium_bookmarks(&raw)?;
    }
    let hist_path = profile.join("History");
    if hist_path.is_file() {
        let query = "SELECT url, replace(coalesce(title,''), char(9), ' '), visit_count, CAST((last_visit_time/1000000 - 11644473600) AS INTEGER) FROM urls WHERE url LIKE 'http%' ORDER BY last_visit_time DESC LIMIT 300;";
        if let Ok(tsv) = query_sqlite_copy(&hist_path, query) {
            bundle.history = parse_tsv_history(&tsv);
        }
    }
    if bundle.bookmarks.is_empty() && bundle.history.is_empty() {
        return Err("No bookmarks or history found in this profile.".into());
    }
    Ok(bundle)
}

fn import_firefox(profile: &Path) -> Result<ImportBundle, String> {
    let places = profile.join("places.sqlite");
    if !places.is_file() {
        return Err("Firefox places.sqlite not found.".into());
    }
    let mut bundle = ImportBundle::default();
    let bm_q = "SELECT p.url, replace(coalesce(b.title, p.title, ''), char(9), ' '), '' FROM moz_bookmarks b JOIN moz_places p ON b.fk = p.id WHERE b.type = 1 AND p.url LIKE 'http%' ORDER BY b.dateAdded DESC LIMIT 300;";
    if let Ok(tsv) = query_sqlite_copy(&places, bm_q) {
        bundle.bookmarks = parse_tsv_bookmarks(&tsv);
    }
    let hist_q = "SELECT url, replace(coalesce(title,''), char(9), ' '), coalesce(visit_count, 1), CAST(coalesce(last_visit_date, 0)/1000000 AS INTEGER) FROM moz_places WHERE url LIKE 'http%' AND visit_count > 0 ORDER BY last_visit_date DESC LIMIT 300;";
    if let Ok(tsv) = query_sqlite_copy(&places, hist_q) {
        bundle.history = parse_tsv_history(&tsv);
    }
    if bundle.bookmarks.is_empty() && bundle.history.is_empty() {
        return Err("No bookmarks or history found in Firefox.".into());
    }
    Ok(bundle)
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
        bundle.bookmarks = parse_safari_bookmarks_json(&json)?;
    }
    let hist = safari_dir.join("History.db");
    if std::fs::File::open(&hist).is_ok() {
        let q = "SELECT i.url, replace(coalesce(v.title,''), char(9), ' '), coalesce(i.visit_count, 1), CAST(coalesce(v.visit_time, 0) + 978307200 AS INTEGER) FROM history_items i LEFT JOIN history_visits v ON v.history_item = i.id WHERE i.url LIKE 'http%' GROUP BY i.id ORDER BY v.visit_time DESC LIMIT 300;";
        if let Ok(tsv) = query_sqlite_copy(&hist, q) {
            bundle.history = parse_tsv_history(&tsv);
        }
    }
    if bundle.bookmarks.is_empty() && bundle.history.is_empty() {
        return Err("No Safari bookmarks or history found.".into());
    }
    Ok(bundle)
}

/// Copies a SQLite database to a temporary file before querying so an open browser never causes
/// SQLITE_BUSY lock errors.
fn query_sqlite_copy(db: &Path, sql: &str) -> Result<String, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("lointain-import-{}-{stamp}.sqlite", std::process::id()));
    std::fs::copy(db, &tmp).map_err(|e| format!("copy db: {e}"))?;
    let out = Command::new("sqlite3")
        .args(["-readonly", "-separator", "\t"])
        .arg(&tmp)
        .arg(sql)
        .output();
    let _ = std::fs::remove_file(&tmp);
    let out = out.map_err(|e| format!("sqlite3: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Opens a native macOS file picker (via osascript) to choose an exported Chromium JSON or Safari
/// `.plist` bookmarks file when Safari's directory is protected.
pub fn pick_bookmarks_file() -> Result<Option<ImportBundle>, String> {
    let out = Command::new("osascript")
        .args([
            "-e",
            "POSIX path of (choose file with prompt \"Choose a Bookmarks.plist or Chromium Bookmarks file\")",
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
    if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("plist")) {
        let converted = Command::new("plutil")
            .args(["-convert", "json", "-o", "-"])
            .arg(&path)
            .output()
            .map_err(|e| format!("plutil failed: {e}"))?;
        if !converted.status.success() {
            return Err("Could not decode plist file.".into());
        }
        let bookmarks = parse_safari_bookmarks_json(&String::from_utf8_lossy(&converted.stdout))?;
        return Ok(Some(ImportBundle { bookmarks, history: vec![] }));
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("Could not read file: {e}"))?;
    let bookmarks = parse_chromium_bookmarks(&raw)?;
    Ok(Some(ImportBundle { bookmarks, history: vec![] }))
}
