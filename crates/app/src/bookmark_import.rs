//! Settings → General inline bookmark-folder importer (`revisions.html` item 12).
//!
//! Reads real browser profiles (Safari, Chrome, Firefox, Arc, Brave) or exported
//! bookmark files (Netscape HTML, Chromium Bookmarks JSON, Safari `.plist`) off the
//! UI thread, previews folders and link counts, lets the user select folders and a
//! normal destination Space, and creates kept folders + resting (`open = false`) kept
//! links without opening pages, duplicating links, or leaking Private data. **Move in**
//! there does the welcome's whole import, for whoever skipped it or changes browser later: `move_in.rs`.

use crate::look::Text;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;

use lointain_core::SpaceId;
use lointain_core::bookmark_import::{
    BookmarkImportOutcome, BookmarkPreview, FolderPreview, apply_bookmark_import, group_bookmarks,
    parse_bookmarks_file_str,
};
use lointain_core::import::{
    BrowserKind, ImportBundle, ImportSummary, ImportedBookmark, Origins, by_folder, parse_safari_bookmarks_json,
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
        found: Result<ImportBundle, String>,
    },
    PreviewLoaded {
        generation: u64,
        source: ImportSource,
        preview: Result<BookmarkPreview, String>,
        found: Result<ImportBundle, String>,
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
    pub locked: Vec<&'static str>,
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
    /// Everything the browser has, read when it is chosen, or why it could not be.
    pub found: Option<Result<ImportBundle, String>>,
    /// What moving in will do.
    pub plan: Option<ImportSummary>,
    /// Where what had no Space there goes, as the plan has it.
    pub rest: Option<migrate::Rest>,
    /// The list of folders is open, for whoever wants bookmarks only.
    pub only_bookmarks: bool,
    /// The browser that was chosen when the person took a file instead.
    pub file_of: Option<BrowserKind>,
    /// The person asked for a new Space for what has none.
    pub dest_new: bool,
    pub moved: Option<Moved>,
    /// Where earlier imports went, read when the page opens.
    pub origins: Origins,
    /// What they were before the last one, while it can be taken back.
    pub origins_before: Option<Origins>,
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
            found: None,
            plan: None,
            rest: None,
            only_bookmarks: false,
            dest_new: false,
            file_of: None,
            moved: None,
            origins: Origins::default(),
            origins_before: None,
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
        BrowserKind::Chrome | BrowserKind::Brave => match migrate::chromium_bookmarks(profile) {
            (placed, Some(e)) if placed.is_empty() => return Err(format!("Could not read the bookmarks of {}: {e}", kind.short())),
            (placed, _) => by_folder(placed),
        },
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
        let content = migrate::file_text(path)?;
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

/// The menu of browsers and files to import from.
pub(crate) const SOURCE_KEY: &str = "settings-import-source";

/// Opens the inline Import bookmarks view inside Settings → General.
pub fn open(s: &mut State) {
    s.bookmark_import.active = true;
    s.bookmark_import.outcome = None;
    s.bookmark_import.moved = None;
    s.open_menu.close();
    s.bookmark_import.dest_space = None;
    s.bookmark_import.origins = migrate::load_origins(&s.dir);
    s.bookmark_import.dest_new = false;
    s.bookmark_import.only_bookmarks = false;
    // Read anew each time: the other browser may have gone on. Only in the real app: a scene or a
    // test never looks at the browsers of whoever runs it.
    if s.engine_live {
        start_initial_scan(s);
    }
}

/// Closes the inline Import subview back to Settings → General. What is still being read is dropped:
/// nothing comes after Cancel.
pub fn close(s: &mut State) {
    s.bookmark_import.generation = s.bookmark_import.generation.wrapping_add(1);
    s.bookmark_import.rx = None;
    s.bookmark_import.loading = false;
    s.bookmark_import.found = None;
    s.bookmark_import.plan = None;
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
    let last = match (s.bookmark_import.scanned, &s.bookmark_import.source) {
        (true, ImportSource::Browser(kind)) => Some(*kind),
        _ => None,
    };
    std::thread::spawn(move || {
        let browsers = migrate::detect_browsers();
        let ready = |b: &DetectedBrowser| b.installed && !b.needs_permission;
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
        let initial = [last, default_kind]
            .into_iter()
            .flatten()
            .find_map(|kind| browsers.iter().find(|b| b.kind == kind && ready(b)))
            .or_else(|| browsers.iter().find(|b| ready(b)))
            .or_else(|| browsers.iter().find(|b| b.installed))
            .map(|b| b.kind)
            .unwrap_or(BrowserKind::Safari);
        let found = match browsers.iter().find(|b| b.kind == initial && ready(b)).and_then(|b| b.profile_path.as_ref()) {
            Some(p) => migrate::import_browser(initial, p),
            None => Err(format!("{} was not found on this Mac.", initial.short())),
        };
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
            found,
        });
        crate::hover_preview::wake_ui();
    });
}

/// Switches the active browser source and loads its bookmark folders off-thread.
pub fn select_browser(s: &mut State, kind: BrowserKind) {
    s.open_menu.close();
    s.bookmark_import.outcome = None;
    s.bookmark_import.moved = None;
    s.bookmark_import.source = ImportSource::Browser(kind);
    s.bookmark_import.error = None;
    s.bookmark_import.found = None;
    s.bookmark_import.plan = None;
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
                    let found = migrate::import_browser(kind, &profile);
                    let preview = read_browser_bookmarks(kind, &profile);
                    let _ = tx_ch.send(WorkerMsg::PreviewLoaded {
                        generation,
                        source: ImportSource::Browser(kind),
                        preview,
                        found,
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

/// Launches the native macOS file picker off-thread to choose an HTML/JSON/plist bookmarks file.
pub fn pick_file(s: &mut State) {
    s.open_menu.close();
    if let ImportSource::Browser(kind) = s.bookmark_import.source {
        s.bookmark_import.file_of = Some(kind);
    }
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
        s.bookmark_import.dest_new = false;
        crate::move_in::replan(s);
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
    let undo = s.snapshot_undo(migrate::UNDO_NOTE, None);
    match apply_bookmark_import(&mut s.b, space, &source_label, &s.bookmark_import.preview) {
        Ok(outcome) => {
            // Moving in from the same browser later brings them no second time. A file counts as the
            // browser's only when that is the one way to read it: Safari without access.
            let (kind, file) = match s.bookmark_import.source {
                ImportSource::Browser(kind) => (Some(kind), false),
                ImportSource::File { .. } => (s.bookmark_import.file_of, true),
            };
            let found = kind.and_then(|kind| s.bookmark_import.browsers.iter().find(|b| b.kind == kind)).filter(|b| !file || b.needs_permission);
            let source = found.and_then(|b| Some(migrate::home_source(b.kind, b.profile_path.as_ref()?)));
            let before = s.bookmark_import.origins.clone();
            if let Some(source) = source {
                let urls: Vec<String> = s.bookmark_import.preview.folders.iter().filter(|f| f.selected).flat_map(|f| &f.bookmarks).map(|l| l.url.clone()).collect();
                migrate::brought_by_hand(s, &source, kind == Some(BrowserKind::Arc), urls.iter().map(String::as_str));
            }
            if outcome.links_added > 0 {
                migrate::offer_to_take_back(s, undo, before);
            }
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
            found,
        } => {
            if generation != s.bookmark_import.generation {
                return false;
            }
            s.bookmark_import.browsers = browsers;
            s.bookmark_import.scanned = true;
            s.bookmark_import.loading = false;
            s.bookmark_import.source = ImportSource::Browser(initial_source);
            match preview {
                Ok(mut p) => {
                    p.clear_all();
                    s.bookmark_import.preview = p;
                    s.bookmark_import.error = None;
                }
                Err(e) => {
                    s.bookmark_import.preview = BookmarkPreview::default();
                    s.bookmark_import.error = Some(e);
                }
            }
            s.bookmark_import.found = Some(found);
            crate::move_in::replan(s);
            tx.animated();
            true
        }
        WorkerMsg::PreviewLoaded {
            generation,
            source,
            preview,
            found,
        } => {
            if generation != s.bookmark_import.generation {
                return false;
            }
            s.bookmark_import.loading = false;
            s.bookmark_import.source = source;
            match preview {
                Ok(mut p) => {
                    p.clear_all();
                    s.bookmark_import.preview = p;
                    s.bookmark_import.error = None;
                }
                Err(e) => {
                    s.bookmark_import.preview = BookmarkPreview::default();
                    s.bookmark_import.error = Some(e);
                }
            }
            s.bookmark_import.found = Some(found);
            crate::move_in::replan(s);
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
    s.bookmark_import.only_bookmarks = true;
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
    seed_found(s);
}

/// The browser of a scene has the bookmarks the scene lists.
pub fn seed_found(s: &mut State) {
    let bookmarks = s.bookmark_import.preview.folders.iter().flat_map(|f| f.bookmarks.clone()).collect();
    let home = lointain_core::import::ImportedSpace { bookmarks, ..Default::default() };
    s.bookmark_import.found = Some(Ok(ImportBundle { home, ..Default::default() }));
    crate::move_in::replan(s);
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

pub(crate) fn tile_icon(l: &Look, ic: &'static rune::Icon) -> El {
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

fn bookmarks_label(n: usize) -> String {
    if n == 1 { "1 bookmark".to_string() } else { format!("{n} bookmarks") }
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
                .child(text("Move in from another browser").font(l.font(Text::Body, 600.0)).color(l.foreground))
                .child(
                    text("Spaces, pins, folders, tabs and history")
                        .font(l.font(Text::Detail, 450.0))
                        .color(l.muted_foreground)
                        .wrap(),
                ),
        );

    let import_btn = Button::new(l, "Move in…").press(|s: &mut State, tx| {
        open(s);
        tx.animated();
    }).key("settings-open-import");

    let body = if narrow {
        col().w_full().min_w(0.0).gap(12.0).child(info).child(import_btn)
    } else {
        row().w_full().min_w(0.0).gap(14.0).center_y().child(info).child(import_btn)
    };

    Some(
        Card::new(l).title("Another browser").padding(pad).child(body).view().key("settings-card-import-bookmarks"),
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
        root = root.child(crate::move_in::moved_view(s, l, moved, compact));
    } else if let Some(outcome) = &s.bookmark_import.outcome {
        root = root.child(done_view(l, outcome, compact, migrate::can_take_back(s)));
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
                .child(text("Move in from another browser").font(l.font(Text::Heading, 650.0).tracking(-0.5)).color(l.foreground))
                .child(
                    text("Each thing goes to its place in Lointain. No page is opened.")
                        .font(l.font(Text::Body, 450.0))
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
        ImportSource::Browser(_) => "Choose the browser you come from".to_string(),
        ImportSource::File { .. } => "Exported bookmarks file".to_string(),
    };

    let mut ordered_browsers = BrowserKind::ALL.to_vec();
    if st.scanned {
        ordered_browsers.sort_by_key(|&kind| {
            !st.browsers
                .iter()
                .find(|b| b.kind == kind)
                .is_some_and(|b| b.installed)
        });
    }
    let browsers = ordered_browsers.into_iter().map(|kind| {
        let det = st.browsers.iter().find(|b| b.kind == kind);
        let ready = det.is_some_and(|b| b.installed);
        let missing = st.scanned && !ready;
        let note = match det {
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
    let source_btn = Dropdown::new(l, SOURCE_KEY, "Import from")
        .options(browsers)
        .current(picked)
        .placeholder(st.source.label())
        .menu_min_w(248.0)
        .open(&s.open_menu)
        .within("settings-root")
        .pick(|s: &mut State| &mut s.open_menu, |s: &mut State, id, _| {
            if let Some(kind) = BrowserKind::ALL.into_iter().find(|k| k.id() == id) {
                select_browser(s, kind);
            }
        });

    let file_btn = Button::new(l, "Choose file…").press(|s: &mut State, tx| {
        pick_file(s);
        tx.animated();
    }).key("settings-import-file-btn");

    let source_controls = row().gap(8.0).center_y().child(source_btn);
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
                .child(text("Your other browser").font(l.font(Text::Body, 600.0)).color(l.foreground))
                .child(text(source_sub).font(l.font(Text::Note, 450.0)).color(l.muted_foreground).wrap()),
        );
    let source_row = row().w_full().min_w(0.0).gap(12.0).center_y().child(source_left).child(source_controls);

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
                .child(text("Destination").font(l.font(Text::Body, 600.0)).color(l.foreground))
                .child(text("The Space they go into").font(l.font(Text::Note, 450.0)).color(l.muted_foreground)),
        );
    let dest_row = if narrow {
        col().w_full().min_w(0.0).gap(10.0).child(dest_left).child(dest_btn)
    } else {
        row().w_full().min_w(0.0).gap(12.0).center_y().child(dest_left).child(dest_btn)
    };

    out = out.child(Card::new(l).padding(pad).view().key("settings-import-config-card").child(source_row));

    let file = matches!(st.source, ImportSource::File { .. });
    if let ImportSource::Browser(kind) = st.source {
        // One of the two at a time, so that two ways of importing never stand side by side.
        let open = st.only_bookmarks;
        if !open {
            out = out.child(crate::move_in::plan_card(s, l, kind, pad, narrow));
        }
        out = out.child(
            row().w_full().min_w(0.0).gap(8.0).center_y()
                .child(
                    Button::new(l, "Only bookmarks").quiet().trailing_icon(if open { &icons::CHEVRON_UP } else { &icons::CHEVRON_DOWN })
                        .press(move |s: &mut State, tx| {
                            s.bookmark_import.only_bookmarks = !open;
                            tx.animated();
                        })
                        .key("settings-import-only"),
                )
                .child(text(if open { "Close it to bring everything instead" } else { "Choose folders, or a file you exported" }).font(l.font(Text::Detail, 450.0)).color(l.muted_foreground).grow(1.0).min_w(0.0).truncate()),
        );
        if !open {
            return out;
        }
    }
    let words = match st.source {
        ImportSource::Browser(BrowserKind::Arc) => "The folders you tick become kept folders in one Space. Arc's Spaces, pins and tabs do not come this way.",
        _ => "The folders you tick become kept folders in one Space.",
    };
    out = out.child(
        Card::new(l).padding(pad).gap(12.0).view()
            .key("settings-import-only-card")
            .child(row().w_full().min_w(0.0).gap(12.0).center_y().child(text(words).font(l.font(Text::Detail, 450.0)).color(l.muted_foreground).wrap().grow(1.0).min_w(0.0)).child(file_btn))
            .child(card::hairline(l))
            .child(dest_row),
    );

    // Folders section
    let mut section_hdr = row()
        .w_full()
        .min_w(0.0)
        .center_y()
        .child(
            text(st.source.section_heading().to_uppercase())
                .font(l.font(Text::Note, 650.0).tracking(0.8))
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
                .child(text(toggle_label).font(l.font(Text::Note, 550.0)).color(l.muted_foreground)),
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
        // Having none is no fault.
        let failed = err.starts_with("Could not");
        let ink = if failed { l.danger_ink } else { l.muted_foreground };
        out = out.child(
            Card::new(l).padding(pad).gap(10.0).error(failed).view()
                .key("settings-import-error")
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(8.0)
                        .center_y()
                        .children(failed.then(|| icon(&icons::ALERT, 15.0).color(l.danger_ink)))
                        .child(text(err.clone()).font(l.small()).color(ink).wrap().grow(1.0).min_w(0.0)),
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
        format!("Import {}", bookmarks_label(selected_links))
    } else {
        "Import bookmarks".to_string()
    };
    let disabled = st.loading || !st.preview.can_import() || dest_id.is_none();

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
        .child(Button::new(l, import_label).primary_if(file).disabled(disabled).press(|s: &mut State, tx| {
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
                .font(l.font(Text::Body, if checked { 550.0 } else { 450.0 }))
                .color(if checked { l.foreground } else { l.muted_foreground })
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(text(links_label(folder.len())).font(l.font(Text::Detail, 450.0)).color(l.muted_foreground))
}

fn done_view(l: &Look, outcome: &BookmarkImportOutcome, compact: bool, undo: bool) -> El {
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
                        .child(text(f.name.clone()).font(l.font(Text::Body, 600.0)).color(l.foreground).truncate())
                        .child(text(detail).font(l.font(Text::Detail, 450.0)).color(l.muted_foreground)),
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
                        .font(l.font(Text::Heading, 650.0).tracking(-0.5))
                        .color(l.foreground),
                )
                .child(text(subtitle).font(l.font(Text::Body, 450.0)).color(l.muted_foreground).wrap()),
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
                .children(undo.then(|| {
                    Button::new(l, "Undo").press(|s: &mut State, tx| {
                        crate::move_in::take_back(s);
                        tx.animated();
                    }).key("settings-import-done-undo")
                }))
                .child(Button::new(l, "Done").primary().press(|s: &mut State, tx| {
                    close(s);
                    tx.animated();
                }).key("settings-import-done-btn")),
        )
}

fn partial_unread_message(source: &str, unread: &[&'static str]) -> String {
    match unread {
        ["bookmarks"] => format!("Your {source} bookmarks could not be read. Only your pins are listed."),
        ["pins"] => format!("Your {source} pins could not be read. Only your bookmarks are listed."),
        _ => format!("Your {source} {} could not be read.", unread.join(" and ")),
    }
}
