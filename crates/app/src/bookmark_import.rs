//! Settings → General inline bookmark-folder importer (`revisions.html` item 12).
//!
//! Reads real browser profiles (Safari, Chrome, Firefox, Arc, Brave) or exported
//! bookmark files (Netscape HTML, Chromium Bookmarks JSON, Safari `.plist`) off the
//! UI thread, previews folders and link counts, lets the user select folders and a
//! normal destination Space, and creates kept folders + resting (`open = false`) kept
//! links without opening pages, duplicating links, or leaking Private data. **Bring everything**
//! there does the welcome's whole import, for whoever skipped it or changes browser later.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;

use lointain_core::SpaceId;
use lointain_core::bookmark_import::{
    BookmarkImportOutcome, BookmarkPreview, FolderPreview, apply_bookmark_import, group_bookmarks,
    parse_bookmarks_file_str,
};
use lointain_core::import::{
    BrowserKind, ImportBundle, ImportSummary, ImportedBookmark, Origins, Part, by_folder, parse_chromium_bookmarks, parse_safari_bookmarks_json,
};
use lointain_ui::button::Button;
use lointain_ui::card::{self, Card};
use lointain_ui::dropdown::{Choice, Dropdown};
use lointain_ui::inputs::Checkbox;
use lointain_ui::labels::Message;
use rune::{Color, Cursor, El, Key, KeyEvent, Tx, col, icon, row, text};

use crate::browser_db::BrowserDb;
use crate::icons;
use crate::look::Look;
use crate::migrate::{self, DetectedBrowser};
use crate::state::State;

/// Selected bookmark source inside Settings → General → Import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportSource {
    Browser(BrowserKind),
    File { name: String, path: Option<PathBuf> },
}

impl Default for ImportSource {
    fn default() -> Self {
        Self::Browser(BrowserKind::Safari)
    }
}

impl ImportSource {
    pub fn label(&self) -> &str {
        match self {
            Self::Browser(k) => k.short(),
            Self::File { name, .. } => name.as_str(),
        }
    }

    pub fn section_heading(&self) -> String {
        match self {
            Self::Browser(k) => format!("{} folders", k.short()),
            Self::File { name, .. } => format!("{name} folders"),
        }
    }
}

enum WorkerMsg {
    Detected {
        generation: u64,
        browsers: Vec<DetectedBrowser>,
        initial_source: BrowserKind,
        preview: Result<BookmarkPreview, String>,
    },
    PreviewLoaded {
        generation: u64,
        source: ImportSource,
        preview: Result<BookmarkPreview, String>,
    },
    Everything {
        generation: u64,
        kind: BrowserKind,
        result: Result<ImportBundle, String>,
    },
    FilePicked {
        generation: u64,
        picked: Result<Option<(String, PathBuf, BookmarkPreview)>, String>,
    },
}

/// A whole import that is done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    pub kind: BrowserKind,
    pub summary: ImportSummary,
    pub unread: Vec<&'static str>,
}

/// Transient UI and background-worker state for Settings → General → Import.
pub struct BookmarkImportState {
    pub active: bool,
    pub browsers: Vec<DetectedBrowser>,
    pub scanned: bool,
    pub source: ImportSource,
    pub dest_space: Option<SpaceId>,
    pub loading: bool,
    pub preview: BookmarkPreview,
    pub error: Option<String>,
    pub outcome: Option<BookmarkImportOutcome>,
    /// Everything is being read from the browser chosen.
    pub moving: bool,
    pub moved: Option<Moved>,
    /// Where earlier imports went, read when the page opens.
    pub origins: Origins,
    generation: u64,
    rx: Option<mpsc::Receiver<WorkerMsg>>,
}

impl Default for BookmarkImportState {
    fn default() -> Self {
        Self {
            active: false,
            browsers: Vec::new(),
            scanned: false,
            source: ImportSource::default(),
            dest_space: None,
            loading: false,
            preview: BookmarkPreview::default(),
            error: None,
            outcome: None,
            moving: false,
            moved: None,
            origins: Origins::default(),
            generation: 0,
            rx: None,
        }
    }
}

// ---- off-thread readers (bookmarks only, never touches history/passwords/cookies) ---------------

/// Reads only bookmarks (preserving folder names) from a browser profile directory.
pub fn read_browser_bookmarks(kind: BrowserKind, profile: &Path) -> Result<BookmarkPreview, String> {
    let raw = match kind {
        BrowserKind::Arc => migrate::arc_links(profile)?,
        BrowserKind::Chrome | BrowserKind::Brave => {
            let bm = profile.join("Bookmarks");
            if !bm.is_file() {
                return Err(format!("No bookmarks file found in {}.", kind.short()));
            }
            let src = std::fs::read_to_string(&bm).map_err(|e| format!("Could not read Bookmarks: {e}"))?;
            parse_chromium_bookmarks(&src)?
        }
        BrowserKind::Safari => {
            let plist = profile.join("Bookmarks.plist");
            if std::fs::File::open(&plist).is_err() {
                return Err(
                    "Safari bookmarks are protected by macOS. Grant Full Disk Access in System Settings or choose an exported bookmarks file."
                        .into(),
                );
            }
            parse_safari_bookmarks_json(&migrate::plist_json(&plist)?)?
        }
        BrowserKind::Firefox => {
            let places = profile.join("places.sqlite");
            if !places.is_file() {
                return Err("Firefox places.sqlite not found.".into());
            }
            BrowserDb::open(&places)
                .and_then(|db| migrate::firefox_bookmarks(&db))
                .map(by_folder)
                .map_err(|e| format!("Could not read Firefox bookmarks: {e}"))?
        }
        BrowserKind::Search => {
            let pins_path = profile.join("pins.json");
            let bm_path = profile.join("bookmarks.json");
            if !pins_path.is_file() && !bm_path.is_file() {
                return Err(format!("No bookmarks file found in {}.", kind.short()));
            }
            let (mut pins, bookmarks, unread) = migrate::read_search_pins_and_bookmarks(profile);
            pins.extend(bookmarks);
            let mut preview = group_bookmarks(pins);
            if preview.is_empty() {
                if !unread.is_empty() {
                    return Err(format!("Could not read {} from {}.", unread.join(" and "), kind.short()));
                }
                return Err(format!("No web bookmarks found in {}.", kind.short()));
            }
            preview.unread = unread;
            return Ok(preview);
        }
    };
    let preview = group_bookmarks(raw);
    if preview.is_empty() {
        return Err(format!("No web bookmarks found in {}.", kind.short()));
    }
    Ok(preview)
}

/// Reads bookmarks from an exported HTML, Chromium JSON, or Safari `.plist` file.
pub fn read_bookmarks_file(path: &Path) -> Result<BookmarkPreview, String> {
    if !path.is_file() {
        return Err("Selected file could not be opened.".into());
    }
    let filename = path.file_name().and_then(|n| n.to_str()).unwrap_or("bookmarks");
    let raw = if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("plist"))
    {
        parse_safari_bookmarks_json(&migrate::plist_json(path)?)?
    } else {
        let content = std::fs::read_to_string(path).map_err(|e| format!("Could not read file: {e}"))?;
        parse_bookmarks_file_str(filename, &content)?
    };
    let preview = group_bookmarks(raw);
    if preview.is_empty() {
        return Err("No web bookmarks found in this file.".into());
    }
    Ok(preview)
}

fn pick_bookmarks_file_dialog() -> Result<Option<(String, PathBuf, BookmarkPreview)>, String> {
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
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Bookmarks file")
        .to_string();
    let preview = read_bookmarks_file(&path)?;
    Ok(Some((name, path, preview)))
}

// ---- state transitions --------------------------------------------------------------------------

/// Normal (non-private) destination space: the person's pick, else where this browser went before,
/// else the Space on screen.
pub fn resolved_dest_space(s: &State) -> Option<SpaceId> {
    if let Some(id) = s.bookmark_import.dest_space
        && s.b.space(id).is_some_and(|sp| !sp.private)
    {
        return Some(id);
    }
    let st = &s.bookmark_import;
    if let ImportSource::Browser(kind) = st.source
        && let Some(profile) = st.browsers.iter().find(|b| b.kind == kind).and_then(|b| b.profile_path.as_ref())
        && let Some(id) = st.origins.space(&s.b, &migrate::home_source(kind, profile))
    {
        return Some(id);
    }
    if !s.b.in_private() {
        return Some(s.b.active_space);
    }
    s.b.spaces.iter().find(|sp| !sp.private).map(|sp| sp.id)
}

/// Opens the inline Import bookmarks view inside Settings → General.
pub fn open(s: &mut State) {
    s.bookmark_import.active = true;
    s.bookmark_import.outcome = None;
    s.bookmark_import.moved = None;
    s.open_menu.close();
    s.bookmark_import.dest_space = None;
    s.bookmark_import.origins = migrate::load_origins(&s.dir);
    if !s.bookmark_import.scanned && s.bookmark_import.preview.is_empty() && !s.bookmark_import.loading {
        start_initial_scan(s);
    }
}

/// Closes the inline Import subview back to Settings → General. What is still being read is dropped:
/// nothing comes after Cancel.
pub fn close(s: &mut State) {
    if std::mem::take(&mut s.bookmark_import.moving) {
        s.bookmark_import.generation = s.bookmark_import.generation.wrapping_add(1);
        s.bookmark_import.rx = None;
    }
    s.bookmark_import.active = false;
    s.open_menu.close();
    s.bookmark_import.outcome = None;
    s.bookmark_import.moved = None;
}

/// Starts off-thread browser detection and loads the first ready browser's bookmarks.
fn start_initial_scan(s: &mut State) {
    s.bookmark_import.generation = s.bookmark_import.generation.wrapping_add(1);
    let generation = s.bookmark_import.generation;
    s.bookmark_import.loading = true;
    s.bookmark_import.error = None;
    let (tx_ch, rx) = mpsc::channel();
    s.bookmark_import.rx = Some(rx);
    std::thread::spawn(move || {
        let browsers = migrate::detect_browsers();
        let has_bookmarks = |b: &DetectedBrowser| b.installed && b.note.contains("Bookmarks");
        let default_kind = match crate::default_browser::check_status() {
            crate::default_browser::DefaultBrowserStatus::Other { current_name: Some(name) } => {
                let lower = name.trim().to_ascii_lowercase();
                if lower.contains("chrome") {
                    Some(BrowserKind::Chrome)
                } else if lower == "search" || lower == "search.app" || lower.contains("search browser") || lower.contains("searchbrowser") {
                    Some(BrowserKind::Search)
                } else if lower.contains("arc") {
                    Some(BrowserKind::Arc)
                } else if lower.contains("safari") {
                    Some(BrowserKind::Safari)
                } else if lower.contains("brave") {
                    Some(BrowserKind::Brave)
                } else if lower.contains("firefox") {
                    Some(BrowserKind::Firefox)
                } else {
                    None
                }
            }
            _ => None,
        };
        let initial = default_kind
            .and_then(|dk| browsers.iter().find(|b| b.kind == dk && has_bookmarks(b) && !b.needs_permission))
            .or_else(|| browsers.iter().find(|b| has_bookmarks(b) && !b.needs_permission))
            .or_else(|| browsers.iter().find(|b| has_bookmarks(b)))
            .map(|b| b.kind)
            .unwrap_or(BrowserKind::Safari);
        let preview = match browsers.iter().find(|b| b.kind == initial) {
            Some(b) if b.installed && !b.needs_permission => {
                if let Some(p) = &b.profile_path {
                    read_browser_bookmarks(initial, p)
                } else {
                    Err(format!("{} bookmarks were not found on this Mac.", initial.short()))
                }
            }
            Some(b) if b.needs_permission => Err(
                "Safari bookmarks are protected by macOS. Grant Full Disk Access in System Settings or choose an exported bookmarks file."
                    .into(),
            ),
            _ => Err("No browser bookmarks detected on this Mac. Choose an exported bookmarks file.".into()),
        };
        let _ = tx_ch.send(WorkerMsg::Detected {
            generation,
            browsers,
            initial_source: initial,
            preview,
        });
        crate::hover_preview::wake_ui();
    });
}

/// Switches the active browser source and loads its bookmark folders off-thread.
pub fn select_browser(s: &mut State, kind: BrowserKind) {
    s.open_menu.close();
    s.bookmark_import.moving = false;
    s.bookmark_import.outcome = None;
    s.bookmark_import.moved = None;
    s.bookmark_import.source = ImportSource::Browser(kind);
    s.bookmark_import.error = None;
    // Always bump generation and drop any previous worker channel so an in-flight scan from a
    // prior browser cannot overwrite this selection even when the new choice needs no worker.
    s.bookmark_import.generation = s.bookmark_import.generation.wrapping_add(1);
    s.bookmark_import.rx = None;

    let detected = s.bookmark_import.browsers.iter().find(|b| b.kind == kind).cloned();
    match detected {
        Some(b) if b.installed && !b.needs_permission => {
            if let Some(profile) = b.profile_path {
                let generation = s.bookmark_import.generation;
                s.bookmark_import.loading = true;
                s.bookmark_import.preview = BookmarkPreview::default();
                let (tx_ch, rx) = mpsc::channel();
                s.bookmark_import.rx = Some(rx);
                std::thread::spawn(move || {
                    let preview = read_browser_bookmarks(kind, &profile);
                    let _ = tx_ch.send(WorkerMsg::PreviewLoaded {
                        generation,
                        source: ImportSource::Browser(kind),
                        preview,
                    });
                    crate::hover_preview::wake_ui();
                });
            } else {
                s.bookmark_import.loading = false;
                s.bookmark_import.preview = BookmarkPreview::default();
                s.bookmark_import.error = Some(format!("{} bookmarks were not found on this Mac.", kind.short()));
            }
        }
        Some(b) if b.needs_permission => {
            s.bookmark_import.loading = false;
            s.bookmark_import.preview = BookmarkPreview::default();
            s.bookmark_import.error = Some(
                "Safari bookmarks are protected by macOS. Grant Full Disk Access in System Settings or choose an exported bookmarks file."
                    .into(),
            );
        }
        _ => {
            s.bookmark_import.loading = false;
            s.bookmark_import.preview = BookmarkPreview::default();
            s.bookmark_import.error = Some(format!(
                "{} was not found on this Mac. Choose another browser or pick an exported bookmarks file.",
                kind.short()
            ));
        }
    }
}

/// Brings everything Lointain has a place for from `kind`: read off-thread, then put in place.
pub fn bring_everything(s: &mut State, kind: BrowserKind) {
    s.open_menu.close();
    if s.bookmark_import.moving {
        return;
    }
    let found = s.bookmark_import.browsers.iter().find(|b| b.kind == kind && b.installed && !b.needs_permission);
    let Some(profile) = found.and_then(|b| b.profile_path.clone()) else {
        s.bookmark_import.error = Some(format!("{} was not found on this Mac.", kind.short()));
        return;
    };
    s.bookmark_import.generation = s.bookmark_import.generation.wrapping_add(1);
    let generation = s.bookmark_import.generation;
    s.bookmark_import.moving = true;
    s.bookmark_import.error = None;
    let (tx_ch, rx) = mpsc::channel();
    s.bookmark_import.rx = Some(rx);
    std::thread::spawn(move || {
        let _ = tx_ch.send(WorkerMsg::Everything { generation, kind, result: migrate::import_browser(kind, &profile) });
        crate::hover_preview::wake_ui();
    });
}

/// Launches the native macOS file picker off-thread to choose an HTML/JSON/plist bookmarks file.
pub fn pick_file(s: &mut State) {
    s.open_menu.close();
    s.bookmark_import.moving = false;
    s.bookmark_import.outcome = None;
    s.bookmark_import.moved = None;
    s.bookmark_import.generation = s.bookmark_import.generation.wrapping_add(1);
    let generation = s.bookmark_import.generation;
    s.bookmark_import.loading = true;
    s.bookmark_import.error = None;
    let (tx_ch, rx) = mpsc::channel();
    s.bookmark_import.rx = Some(rx);
    std::thread::spawn(move || {
        let picked = pick_bookmarks_file_dialog();
        let _ = tx_ch.send(WorkerMsg::FilePicked { generation, picked });
        crate::hover_preview::wake_ui();
    });
}

/// Selects a normal destination Space (refuses private spaces).
pub fn select_dest_space(s: &mut State, space: SpaceId) {
    s.open_menu.close();
    if s.b.space(space).is_some_and(|sp| !sp.private) {
        s.bookmark_import.dest_space = Some(space);
    }
}

/// Executes the bookmark import into the chosen normal Space without opening any pages.
pub fn run_import(s: &mut State) -> bool {
    s.open_menu.close();
    let Some(space) = resolved_dest_space(s) else {
        s.bookmark_import.error = Some("Choose a destination Space before importing.".into());
        return false;
    };
    let source_label = s.bookmark_import.source.label().to_string();
    match apply_bookmark_import(&mut s.b, space, &source_label, &s.bookmark_import.preview) {
        Ok(outcome) => {
            if outcome.links_added > 0 || outcome.folders_created > 0 {
                s.dirty = true;
            }
            s.bookmark_import.error = None;
            s.bookmark_import.outcome = Some(outcome);
            true
        }
        Err(err) => {
            s.bookmark_import.error = Some(err.message().to_string());
            false
        }
    }
}

/// Polls completed off-thread browser/file scans. Idle frames do zero work and return `false`.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let Some(rx) = s.bookmark_import.rx.as_ref() else {
        return false;
    };
    let msg = match rx.try_recv() {
        Ok(m) => m,
        Err(mpsc::TryRecvError::Empty) => return false,
        Err(mpsc::TryRecvError::Disconnected) => {
            s.bookmark_import.rx = None;
            s.bookmark_import.loading = false;
            s.bookmark_import.moving = false;
            return false;
        }
    };
    s.bookmark_import.rx = None;

    match msg {
        WorkerMsg::Detected {
            generation,
            browsers,
            initial_source,
            preview,
        } => {
            if generation != s.bookmark_import.generation {
                return false;
            }
            s.bookmark_import.browsers = browsers;
            s.bookmark_import.scanned = true;
            s.bookmark_import.loading = false;
            s.bookmark_import.source = ImportSource::Browser(initial_source);
            match preview {
                Ok(p) => {
                    s.bookmark_import.preview = p;
                    s.bookmark_import.error = None;
                }
                Err(e) => {
                    s.bookmark_import.preview = BookmarkPreview::default();
                    s.bookmark_import.error = Some(e);
                }
            }
            tx.animated();
            true
        }
        WorkerMsg::PreviewLoaded {
            generation,
            source,
            preview,
        } => {
            if generation != s.bookmark_import.generation {
                return false;
            }
            s.bookmark_import.loading = false;
            s.bookmark_import.source = source;
            match preview {
                Ok(p) => {
                    s.bookmark_import.preview = p;
                    s.bookmark_import.error = None;
                }
                Err(e) => {
                    s.bookmark_import.preview = BookmarkPreview::default();
                    s.bookmark_import.error = Some(e);
                }
            }
            tx.animated();
            true
        }
        WorkerMsg::Everything { generation, kind, result } => {
            if generation != s.bookmark_import.generation {
                return false;
            }
            s.bookmark_import.moving = false;
            match result {
                Ok(bundle) => {
                    if let Some(space) = resolved_dest_space(s) {
                        let summary = migrate::bring(s, space, &bundle);
                        s.bookmark_import.moved = Some(Moved { kind, summary, unread: bundle.unread });
                    }
                }
                Err(e) => s.bookmark_import.error = Some(e),
            }
            tx.animated();
            true
        }
        WorkerMsg::FilePicked { generation, picked } => {
            if generation != s.bookmark_import.generation {
                return false;
            }
            s.bookmark_import.loading = false;
            match picked {
                Ok(Some((name, path, preview))) => {
                    s.bookmark_import.source = ImportSource::File { name, path: Some(path) };
                    s.bookmark_import.preview = preview;
                    s.bookmark_import.error = None;
                }
                Ok(None) => {
                    // User cancelled file picker; keep previous state intact.
                }
                Err(e) => {
                    s.bookmark_import.error = Some(e);
                }
            }
            tx.animated();
            true
        }
    }
}

/// Handles Escape inside Settings → General → Import (closes dropdown first, then returns to General).
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.bookmark_import.active {
        return false;
    }
    if ev.key == Key::Escape {
        if s.open_menu.close() {
            tx.animated();
            return true;
        }
        close(s);
        tx.animated();
        return true;
    }
    false
}

// ---- deterministic fixture / demo loaders (never touch $HOME) -----------------------------------

/// Loads a fixture bookmark file synchronously into Settings → General → Import (for tests).
pub fn load_file_sync(s: &mut State, path: &Path) -> Result<(), String> {
    s.bookmark_import.active = true;
    s.bookmark_import.scanned = true;
    s.bookmark_import.loading = false;
    s.bookmark_import.outcome = None;
    s.bookmark_import.moved = None;
    s.open_menu.close();
    s.bookmark_import.dest_space = resolved_dest_space(s);
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Bookmarks file")
        .to_string();
    match read_bookmarks_file(path) {
        Ok(preview) => {
            s.bookmark_import.source = ImportSource::File {
                name,
                path: Some(path.to_path_buf()),
            };
            s.bookmark_import.preview = preview;
            s.bookmark_import.error = None;
            Ok(())
        }
        Err(e) => {
            s.bookmark_import.preview = BookmarkPreview::default();
            s.bookmark_import.error = Some(e.clone());
            Err(e)
        }
    }
}

/// Loads a fixture browser profile directory synchronously (for tests).
pub fn load_browser_profile_sync(s: &mut State, kind: BrowserKind, profile: &Path) -> Result<(), String> {
    s.bookmark_import.active = true;
    s.bookmark_import.scanned = true;
    s.bookmark_import.loading = false;
    s.bookmark_import.outcome = None;
    s.bookmark_import.moved = None;
    s.open_menu.close();
    s.bookmark_import.dest_space = resolved_dest_space(s);
    s.bookmark_import.source = ImportSource::Browser(kind);
    match read_browser_bookmarks(kind, profile) {
        Ok(preview) => {
            s.bookmark_import.preview = preview;
            s.bookmark_import.error = None;
            Ok(())
        }
        Err(e) => {
            s.bookmark_import.preview = BookmarkPreview::default();
            s.bookmark_import.error = Some(e.clone());
            Err(e)
        }
    }
}

/// Seeds deterministic preview data matching `revisions.html` `start(12)` for headless snapshots.
pub fn seed_demo_preview(s: &mut State) {
    s.bookmark_import.active = true;
    s.bookmark_import.scanned = true;
    s.bookmark_import.loading = false;
    s.bookmark_import.outcome = None;
    s.bookmark_import.moved = None;
    s.open_menu.close();
    s.bookmark_import.error = None;
    s.bookmark_import.source = ImportSource::Browser(BrowserKind::Safari);
    s.bookmark_import.dest_space = resolved_dest_space(s);
    s.bookmark_import.browsers = BrowserKind::ALL
        .into_iter()
        .map(|kind| DetectedBrowser {
            kind,
            installed: matches!(kind, BrowserKind::Safari | BrowserKind::Chrome | BrowserKind::Arc | BrowserKind::Search),
            profile_path: None,
            needs_permission: false,
            note: if matches!(kind, BrowserKind::Safari | BrowserKind::Chrome | BrowserKind::Arc | BrowserKind::Search) {
                "Bookmarks ready".into()
            } else {
                "Not found on this Mac".into()
            },
        })
        .collect();
    s.bookmark_import.preview = BookmarkPreview {
        folders: vec![
            FolderPreview {
                name: "Hiking routes".into(),
                bookmarks: (1..=8)
                    .map(|i| ImportedBookmark {
                        title: format!("Dolomites route {i}"),
                        url: format!("https://fieldnotes.co/routes/{i}"),
                        folder: Some("Hiking routes".into()),
                    })
                    .collect(),
                selected: true,
            },
            FolderPreview {
                name: "Hotels".into(),
                bookmarks: (1..=5)
                    .map(|i| ImportedBookmark {
                        title: format!("Alpine hotel {i}"),
                        url: format!("https://forestis.it/stay/{i}"),
                        folder: Some("Hotels".into()),
                    })
                    .collect(),
                selected: true,
            },
            FolderPreview {
                name: "Train tickets".into(),
                bookmarks: (1..=3)
                    .map(|i| ImportedBookmark {
                        title: format!("Trenitalia leg {i}"),
                        url: format!("https://trenitalia.com/leg/{i}"),
                        folder: Some("Train tickets".into()),
                    })
                    .collect(),
                selected: true,
            },
        ],
        unread: Vec::new(),
    };
}

/// Seeds a whole import of Arc that is done, for scenes.
pub fn seed_demo_moved(s: &mut State) {
    seed_demo_preview(s);
    s.bookmark_import.source = ImportSource::Browser(BrowserKind::Arc);
    let summary = ImportSummary { spaces_added: 3, pinned_added: 7, bookmarks_added: 32, folders_added: 4, tabs_added: 9, archived_added: 12, history_added: 4210, already: 0, left_out: 2 };
    s.bookmark_import.moved = Some(Moved { kind: BrowserKind::Arc, summary, unread: vec![] });
}

/// Seeds deterministic post-import state matching `revisions.html` `start(12)` after clicking Import.
pub fn seed_demo_done(s: &mut State) {
    seed_demo_preview(s);
    run_import(s);
}

// ---- view helpers (matching Settings Air / Private Night tokens) --------------------------------

fn card_fill(l: &Look) -> Color {
    l.card
}

fn tile_icon(l: &Look, ic: &'static rune::Icon) -> El {
    row()
        .size(34.0, 34.0)
        .center()
        .radius(9.0)
        .fill(l.muted)
        .child(icon(ic, 17.0).color(l.muted_foreground))
}

fn links_label(n: usize) -> String {
    if n == 1 {
        "1 link".to_string()
    } else {
        format!("{n} links")
    }
}

fn kept_links_label(n: usize) -> String {
    if n == 1 {
        "1 kept link".to_string()
    } else {
        format!("{n} kept links")
    }
}

// ---- Settings → General entry card --------------------------------------------------------------

/// Compact entry card rendered inside Settings → General (matching `revisions.html` item 12).
pub fn entry_card(l: &Look, query: Option<&str>, compact: bool, narrow: bool) -> Option<El> {
    if let Some(q) = query {
        let hay = "import from another browser bring everything migrate move switch bookmarks folders pins tabs history safari chrome firefox arc brave search html plist space kept browsing general";
        if !q.split_whitespace().all(|w| hay.contains(w)) {
            return None;
        }
    }
    let pad = if compact { 14.0 } else { 20.0 };

    let info = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(12.0)
        .center_y()
        .child(tile_icon(l, &icons::FOLDER))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text("Import from another browser").font(l.font(13.0, 600.0)).color(l.foreground))
                .child(
                    text("Spaces, pins, folders, tabs and history, or bookmarks only")
                        .font(l.font(12.0, 450.0))
                        .color(l.muted_foreground)
                        .wrap(),
                ),
        );

    let import_btn = Button::new(l, "Import…").press(|s: &mut State, tx| {
        open(s);
        tx.animated();
    }).key("settings-open-import");

    let body = if narrow {
        col().w_full().min_w(0.0).gap(12.0).child(info).child(import_btn)
    } else {
        row().w_full().min_w(0.0).gap(14.0).center_y().child(info).child(import_btn)
    };

    Some(
        Card::new(l).padding(pad).gap(14.0).view()
            .key("settings-card-import-bookmarks")
            .child(card::heading(l, "Import"))
            .child(body),
    )
}

// ---- Inline Import subview inside Settings → General --------------------------------------------

/// Renders the inline Import bookmarks flow (picker/preview or post-import confirmation) inside
/// Settings → General.
pub fn view(s: &State, l: &Look, compact: bool, narrow: bool) -> El {
    let back_btn = Button::new(l, "General").quiet().icon(&icons::BACK).press(|s: &mut State, tx: &mut rune::Tx| {
        close(s);
        tx.animated();
    }).key("settings-import-back").label("Back to General");

    let mut root = col()
        .key("settings-general-import")
        .w_full()
        .min_w(0.0)
        .gap(16.0)
        .child(row().w_full().child(back_btn));

    if let Some(moved) = &s.bookmark_import.moved {
        root = root.child(moved_view(l, moved, compact));
    } else if let Some(outcome) = &s.bookmark_import.outcome {
        root = root.child(done_view(l, outcome, compact));
    } else {
        root = root.child(picker_view(s, l, compact, narrow));
    }

    root
}

fn picker_view(s: &State, l: &Look, compact: bool, narrow: bool) -> El {
    let r = s.theme.radius.control;
    let pad = if compact { 14.0 } else { 18.0 };
    let st = &s.bookmark_import;

    let mut out = col()
        .w_full()
        .min_w(0.0)
        .gap(16.0)
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(text("Import from another browser").font(l.font(21.0, 650.0).tracking(-0.5)).color(l.foreground))
                .child(
                    text("Bring everything, or only the bookmark folders you choose.")
                        .font(l.font(13.0, 450.0))
                        .color(l.muted_foreground)
                        .wrap(),
                ),
        );

    if s.b.in_private() {
        out = out.child(
            Message::new(l, "Private browsing stays separate. Imported folders go into a normal Space.")
                .icon(&icons::MASK)
                .view()
                .key("settings-import-private-note"),
        );
    }

    // Source & Destination card
    let source_sub = match &st.source {
        ImportSource::Browser(_) => "The browser you come from".to_string(),
        ImportSource::File { .. } => "Exported bookmarks file".to_string(),
    };

    let mut ordered_browsers = BrowserKind::ALL.to_vec();
    if st.scanned {
        ordered_browsers.sort_by_key(|&kind| {
            !st.browsers
                .iter()
                .find(|b| b.kind == kind)
                .is_some_and(|b| b.installed && b.note.contains("Bookmarks"))
        });
    }
    let browsers = ordered_browsers.into_iter().map(|kind| {
        let det = st.browsers.iter().find(|b| b.kind == kind);
        let ready = det.is_some_and(|b| b.installed && b.note.contains("Bookmarks"));
        let missing = st.scanned && !ready;
        let note = match det {
            Some(b) if b.installed && !b.note.contains("Bookmarks") => "No bookmarks",
            Some(b) if b.installed && !b.needs_permission => "Ready",
            Some(b) if b.needs_permission => "Needs access",
            Some(_) => "Not found",
            None => "",
        };
        Choice::new(kind.id(), kind.short())
            .note(note)
            .mark(move || icons::brand_el(icons::browser_pixels(kind), 16.0, 4.0).opacity(if missing { 0.5 } else { 1.0 }))
    });
    let picked = match &st.source {
        ImportSource::Browser(kind) => kind.id(),
        ImportSource::File { .. } => "",
    };
    // A file is no choice of the list: its name stands where a browser's would.
    let source_btn = Dropdown::new(l, "settings-import-source", "Import from")
        .options(browsers)
        .current(picked)
        .placeholder(st.source.label())
        .menu_min_w(248.0)
        .disabled(st.moving)
        .open(&s.open_menu)
        .within("settings-root")
        .pick(|s: &mut State| &mut s.open_menu, |s: &mut State, id, _| {
            if let Some(kind) = BrowserKind::ALL.into_iter().find(|k| k.id() == id) {
                select_browser(s, kind);
            }
        });

    let file_btn = Button::new(l, "Choose file…").disabled(st.moving).press(|s: &mut State, tx| {
        pick_file(s);
        tx.animated();
    }).key("settings-import-file-btn");

    let source_controls = row().gap(8.0).center_y().child(source_btn).child(file_btn);
    let source_left = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(11.0)
        .center_y()
        .child(tile_icon(l, &icons::GLOBE))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text("Import from").font(l.font(13.0, 600.0)).color(l.foreground))
                .child(text(source_sub).font(l.font(11.5, 450.0)).color(l.muted_foreground).wrap()),
        );
    let source_row = if narrow || compact {
        col().w_full().min_w(0.0).gap(10.0).child(source_left).child(source_controls.flex_wrap())
    } else {
        row().w_full().min_w(0.0).gap(12.0).center_y().child(source_left).child(source_controls)
    };

    let dest_id = resolved_dest_space(s);
    // Private Spaces take no kept folders.
    let spaces = s.b.spaces.iter().filter(|sp| !sp.private);
    let dest_btn = Dropdown::new(l, "settings-import-dest", "Destination Space")
        .options(spaces.map(|sp| Choice::new(sp.id.0.to_string(), sp.name.clone()).dot(l.space_of(sp))))
        .current(dest_id.map(|id| id.0.to_string()).unwrap_or_default())
        .open(&s.open_menu)
        .within("settings-root")
        .pick(|s: &mut State| &mut s.open_menu, |s: &mut State, id, _| {
            if let Some(id) = s.b.spaces.iter().map(|sp| sp.id).find(|sp| sp.0.to_string() == id) {
                select_dest_space(s, id);
            }
        });

    let dest_left = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(11.0)
        .center_y()
        .child(tile_icon(l, &icons::FOLDER))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text("Destination").font(l.font(13.0, 600.0)).color(l.foreground))
                .child(text("For what has no Space of its own").font(l.font(11.5, 450.0)).color(l.muted_foreground)),
        );
    let dest_row = if narrow {
        col().w_full().min_w(0.0).gap(10.0).child(dest_left).child(dest_btn)
    } else {
        row().w_full().min_w(0.0).gap(12.0).center_y().child(dest_left).child(dest_btn)
    };

    let config_card = Card::new(l).padding(pad).gap(12.0).view()
        .key("settings-import-config-card")
        .child(source_row)
        .child(card::hairline(l))
        .child(dest_row);

    out = out.child(config_card);

    if let ImportSource::Browser(kind) = st.source
        && st.browsers.iter().any(|b| b.kind == kind && b.installed && !b.needs_permission)
    {
        out = out.child(everything_card(l, kind, st.moving, st.loading, pad, narrow));
    }

    // Folders section
    let mut section_hdr = row()
        .w_full()
        .min_w(0.0)
        .center_y()
        .child(
            text(st.source.section_heading().to_uppercase())
                .font(l.font(10.5, 650.0).tracking(0.8))
                .color(l.muted_foreground)
                .grow(1.0)
                .min_w(0.0),
        );

    if st.preview.folders.len() > 1 && !st.loading {
        let all_selected = st.preview.folders.iter().all(|f| f.selected);
        let toggle_label = if all_selected { "Clear all" } else { "Select all" };
        section_hdr = section_hdr.child(
            row()
                .key("settings-import-toggle-all")
                .role("button")
                .focusable(true)
                .label(toggle_label)
                .px(8.0)
                .py(3.0)
                .radius(6.0)
                .hover_fill(l.accent)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    if all_selected {
                        s.bookmark_import.preview.clear_all();
                    } else {
                        s.bookmark_import.preview.select_all();
                    }
                    tx.animated();
                })
                .child(text(toggle_label).font(l.font(11.5, 550.0)).color(l.muted_foreground)),
        );
    }

    out = out.child(section_hdr);

    if !st.loading && st.error.is_none() && !st.preview.unread.is_empty() {
        let notice = partial_unread_message(st.source.label(), &st.preview.unread);
        let mut msg = Message::new(l, notice).error(true).icon(&icons::ALERT);
        if let ImportSource::Browser(kind) = st.source {
            msg = msg.action(
                Button::new(l, "Try again")
                    .press(move |s: &mut State, tx| {
                        select_browser(s, kind);
                        tx.animated();
                    })
                    .key("settings-import-retry-btn"),
            );
        }
        out = out.child(msg.view().key("settings-import-partial-note"));
    }

    if st.loading {
        out = out.child(
            Card::new(l).padding(pad).view()
                .key("settings-import-loading")
                .child(text("Reading bookmark folders…").font(l.body()).color(l.muted_foreground)),
        );
    } else if let Some(err) = &st.error {
        out = out.child(
            Card::new(l).padding(pad).gap(10.0).error(true).view()
                .key("settings-import-error")
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(8.0)
                        .center_y()
                        .child(icon(&icons::ALERT, 15.0).color(l.danger_ink))
                        .child(text(err.clone()).font(l.small()).color(l.danger_ink).wrap().grow(1.0).min_w(0.0)),
                )
                .child(row().child(Button::new(l, "Choose bookmarks file…").press(|s: &mut State, tx| {
                    pick_file(s);
                    tx.animated();
                }).key("settings-import-error-file"))),
        );
    } else if st.preview.is_empty() {
        out = out.child(
            Card::new(l).padding(pad).gap(10.0).view()
                .key("settings-import-empty")
                .child(text("No bookmark folders found.").font(l.body()).color(l.muted_foreground))
                .child(row().child(Button::new(l, "Choose bookmarks file…").press(|s: &mut State, tx| {
                    pick_file(s);
                    tx.animated();
                }).key("settings-import-empty-file"))),
        );
    } else {
        let mut folders_col = col().key("settings-import-folders").w_full().min_w(0.0).gap(8.0);
        for (idx, folder) in st.preview.folders.iter().enumerate() {
            folders_col = folders_col.child(folder_choice_row(l, r, idx, folder));
        }
        out = out.child(folders_col);
    }

    // Bottom actions bar
    let selected_links = st.preview.selected_links();
    let import_label = if selected_links > 0 {
        format!("Import {}", links_label(selected_links))
    } else {
        "Import".to_string()
    };
    let disabled = st.loading || st.moving || !st.preview.can_import() || dest_id.is_none();

    let actions = row()
        .key("settings-import-actions")
        .w_full()
        .min_w(0.0)
        .justify_end()
        .gap(8.0)
        .pt(4.0)
        .child(Button::new(l, "Cancel").press(|s: &mut State, tx| {
            close(s);
            tx.animated();
        }).key("settings-import-cancel"))
        .child(Button::new(l, import_label).primary().disabled(disabled).press(|s: &mut State, tx| {
            run_import(s);
            tx.animated();
        }).key("settings-import-confirm"));

    out.child(actions)
}

fn folder_choice_row(l: &Look, r: f32, idx: usize, folder: &FolderPreview) -> El {
    let checked = folder.selected;
    let checkbox = Checkbox::new(l, "").on(checked).face();

    row()
        .key(format!("settings-import-folder-{idx}"))
        .role("checkbox")
        .checked(checked)
        .focusable(true)
        .label(format!("{}, {}", folder.name, links_label(folder.len())))
        .w_full()
        .min_w(0.0)
        .px(13.0)
        .py(11.0)
        .gap(11.0)
        .center_y()
        .radius(r + 2.0)
        .fill(card_fill(l))
        .hover_fill(l.accent)
        .border(1.0, l.border)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            s.bookmark_import.preview.toggle_folder(idx);
            tx.animated();
        })
        .child(checkbox)
        .child(icon(&icons::FOLDER, 16.0).color(l.muted_foreground))
        .child(
            text(folder.name.clone())
                .font(l.font(13.0, if checked { 550.0 } else { 450.0 }))
                .color(if checked { l.foreground } else { l.muted_foreground })
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(text(links_label(folder.len())).font(l.font(12.0, 450.0)).color(l.muted_foreground))
}

fn done_view(l: &Look, outcome: &BookmarkImportOutcome, compact: bool) -> El {
    let pad = if compact { 14.0 } else { 18.0 };

    let subtitle = if outcome.links_added == 0 && outcome.duplicates_skipped > 0 {
        format!(
            "All {} from {} were already kept here.",
            links_label(outcome.duplicates_skipped),
            outcome.source_label
        )
    } else if outcome.duplicates_skipped > 0 {
        format!(
            "Imported from {} · {} already kept skipped",
            outcome.source_label,
            links_label(outcome.duplicates_skipped)
        )
    } else {
        format!("Imported from {}", outcome.source_label)
    };

    let mut list_card = Card::new(l).padding(pad).gap(12.0).view()
        .key("settings-import-done-list");

    for (idx, f) in outcome.folders.iter().enumerate() {
        if idx > 0 {
            list_card = list_card.child(card::hairline(l));
        }
        let detail = if f.added == 0 && f.skipped > 0 {
            format!("Already kept ({} skipped)", f.skipped)
        } else if f.skipped > 0 {
            format!("{} · {} already kept", kept_links_label(f.added), f.skipped)
        } else {
            kept_links_label(f.added)
        };
        list_card = list_card.child(
            row()
                .key(format!("settings-import-done-folder-{idx}"))
                .w_full()
                .min_w(0.0)
                .gap(11.0)
                .center_y()
                .child(tile_icon(l, &icons::FOLDER))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text(f.name.clone()).font(l.font(13.0, 600.0)).color(l.foreground).truncate())
                        .child(text(detail).font(l.font(12.0, 450.0)).color(l.muted_foreground)),
                ),
        );
    }

    let mut done_col = col()
        .key("settings-import-done")
        .w_full()
        .min_w(0.0)
        .gap(16.0)
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text(format!("Kept in {}", outcome.space_name))
                        .font(l.font(21.0, 650.0).tracking(-0.5))
                        .color(l.foreground),
                )
                .child(text(subtitle).font(l.font(13.0, 450.0)).color(l.muted_foreground).wrap()),
        );
    if !outcome.unread.is_empty() {
        done_col = done_col.child(
            Message::new(l, partial_unread_message(&outcome.source_label, &outcome.unread))
                .error(true)
                .icon(&icons::ALERT)
                .view()
                .key("settings-import-done-partial-note"),
        );
    }
    done_col
        .child(list_card)
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(8.0)
                .pt(4.0)
                .child(Button::new(l, "Import more").press(|s: &mut State, tx| {
                    s.bookmark_import.outcome = None;
                    tx.animated();
                }).key("settings-import-more"))
                .child(Button::new(l, "Done").primary().press(|s: &mut State, tx| {
                    close(s);
                    tx.animated();
                }).key("settings-import-done-btn")),
        )
}

/// The whole import of a browser, over the list of its folders.
fn everything_card(l: &Look, kind: BrowserKind, moving: bool, loading: bool, pad: f32, narrow: bool) -> El {
    let words = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(11.0)
        .center_y()
        .child(icons::brand_el(icons::browser_pixels(kind), 34.0, 9.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(format!("Everything from {}", kind.short())).font(l.font(13.0, 600.0)).color(l.foreground))
                .child(text(kind.brings()).font(l.font(11.5, 450.0)).color(l.muted_foreground).wrap()),
        );
    let button = Button::new(l, if moving { "Bringing…" } else { "Bring everything" })
        .disabled(moving || loading)
        .press(move |s: &mut State, tx| {
            bring_everything(s, kind);
            tx.animated();
        })
        .key("settings-import-everything");
    let line = if narrow {
        col().w_full().min_w(0.0).gap(10.0).child(words).child(row().child(button))
    } else {
        row().w_full().min_w(0.0).gap(12.0).center_y().child(words).child(button)
    };
    Card::new(l).padding(pad).view().key("settings-import-everything-card").child(line)
}

fn were(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Where each part of a whole import is now.
fn moved_view(l: &Look, moved: &Moved, compact: bool) -> El {
    let from = moved.kind.short();
    let parts = moved.summary.parts();
    let mut subtitle = if parts.is_empty() {
        format!("Everything from {from} was already here.")
    } else if parts.iter().all(|(part, _)| *part == Part::History) {
        "Nothing new for the sidebar. Your history is up to date.".to_string()
    } else {
        "No page was opened. A tab loads when you go to it.".to_string()
    };
    if !parts.is_empty() && moved.summary.already > 0 {
        subtitle += &format!(" {} kept here before.", were(moved.summary.already, "bookmark was", "bookmarks were"));
    }
    if moved.summary.left_out > 0 {
        subtitle += &format!(" {} left behind: Lointain keeps web pages only, not bookmarklets or files.", were(moved.summary.left_out, "bookmark was", "bookmarks were"));
    }
    let mut out = col().key("settings-import-moved").w_full().min_w(0.0).gap(16.0).child(
        col()
            .w_full()
            .min_w(0.0)
            .gap(4.0)
            .child(text(format!("Moved in from {from}")).font(l.font(21.0, 650.0).tracking(-0.5)).color(l.foreground))
            .child(text(subtitle).font(l.font(13.0, 450.0)).color(l.muted_foreground).wrap()),
    );
    if !moved.unread.is_empty() {
        out = out.child(
            Message::new(l, format!("Your {from} {} could not be read.", moved.unread.join(" and ")))
                .error(true)
                .icon(&icons::ALERT)
                .view()
                .key("settings-import-moved-partial-note"),
        );
    }
    if !parts.is_empty() {
        let mut card = Card::new(l).padding(if compact { 14.0 } else { 18.0 }).gap(12.0).view().key("settings-import-moved-list");
        for (i, (part, words)) in parts.into_iter().enumerate() {
            let (mark, place) = match part {
                Part::Spaces => (&icons::SPACE, "At the bottom of the sidebar, each with its own logins: sign in once in each"),
                Part::Pins => (&icons::PIN, "At the top of their Space"),
                Part::Bookmarks => (&icons::BOOKMARK, "Above your tabs in the sidebar, loose or in their folder"),
                Part::Folders => (&icons::FOLDER, "Kept folders for bookmarks, regular ones for tab groups"),
                Part::Tabs => (&icons::GLOBE, "In their Space, asleep until you go to them"),
                Part::Archive => (&icons::ARCHIVE, "In a kept folder, so they are not deleted after 30 days"),
                Part::History => (&icons::HISTORY, "In the command bar and on the History page"),
            };
            if i > 0 {
                card = card.child(card::hairline(l));
            }
            card = card.child(
                row().w_full().min_w(0.0).gap(11.0).center_y().child(tile_icon(l, mark)).child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text(words).font(l.font(13.0, 600.0)).color(l.foreground))
                        .child(text(place).font(l.font(12.0, 450.0)).color(l.muted_foreground).wrap()),
                ),
            );
        }
        out = out.child(card);
    }
    out.child(
        row()
            .w_full()
            .justify_end()
            .gap(8.0)
            .pt(4.0)
            .child(Button::new(l, "Import more").press(|s: &mut State, tx| {
                s.bookmark_import.moved = None;
                tx.animated();
            }).key("settings-import-moved-more"))
            .child(Button::new(l, "Done").primary().press(|s: &mut State, tx| {
                close(s);
                tx.animated();
            }).key("settings-import-moved-done")),
    )
}

fn partial_unread_message(source: &str, unread: &[&'static str]) -> String {
    match unread {
        ["bookmarks"] => format!("Your {source} bookmarks could not be read. Only your pins are listed."),
        ["pins"] => format!("Your {source} pins could not be read. Only your bookmarks are listed."),
        _ => format!("Your {source} {} could not be read.", unread.join(" and ")),
    }
}
