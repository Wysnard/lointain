//! Settings → General inline bookmark-folder importer (`revisions.html` item 12).
//!
//! Reads real browser profiles (Safari, Chrome, Firefox, Arc, Brave) or exported
//! bookmark files (Netscape HTML, Chromium Bookmarks JSON, Safari `.plist`) off the
//! UI thread, previews folders and link counts, lets the user select folders and a
//! normal destination Space, and creates kept folders + resting (`open = false`) kept
//! links without opening pages, duplicating links, or leaking Private data.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;

use lointain_core::SpaceId;
use lointain_core::bookmark_import::{
    BookmarkImportOutcome, BookmarkPreview, FolderPreview, apply_bookmark_import, group_bookmarks,
    parse_bookmarks_file_str,
};
use lointain_core::import::{
    BrowserKind, ImportedBookmark, parse_chromium_bookmarks, parse_safari_bookmarks_json, parse_tsv_bookmarks,
};
use rune::{Color, Cursor, El, Key, KeyEvent, Tx, col, el, icon, row, text};

use crate::icons;
use crate::look::{Look, color};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropdown {
    Source,
    Destination,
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
    FilePicked {
        generation: u64,
        picked: Result<Option<(String, PathBuf, BookmarkPreview)>, String>,
    },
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
    pub open_dropdown: Option<Dropdown>,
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
            open_dropdown: None,
            generation: 0,
            rx: None,
        }
    }
}

// ---- off-thread readers (bookmarks only, never touches history/passwords/cookies) ---------------

/// Reads only bookmarks (preserving folder names) from a browser profile directory.
pub fn read_browser_bookmarks(kind: BrowserKind, profile: &Path) -> Result<BookmarkPreview, String> {
    let raw = match kind {
        BrowserKind::Chrome | BrowserKind::Arc | BrowserKind::Brave => {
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
            let out = Command::new("plutil")
                .args(["-convert", "json", "-o", "-"])
                .arg(&plist)
                .output()
                .map_err(|e| format!("Could not read Safari bookmarks: {e}"))?;
            if !out.status.success() {
                return Err("Could not decode Safari Bookmarks.plist.".into());
            }
            parse_safari_bookmarks_json(&String::from_utf8_lossy(&out.stdout))?
        }
        BrowserKind::Firefox => {
            let places = profile.join("places.sqlite");
            if !places.is_file() {
                return Err("Firefox places.sqlite not found.".into());
            }
            let sql = "SELECT p.url, replace(coalesce(b.title, p.title, ''), char(9), ' '), replace(coalesce(parent.title, ''), char(9), ' ') FROM moz_bookmarks b JOIN moz_places p ON b.fk = p.id LEFT JOIN moz_bookmarks parent ON b.parent = parent.id WHERE b.type = 1 AND p.url LIKE 'http%' ORDER BY parent.position ASC, b.position ASC;";
            let tsv = query_sqlite_copy(&places, sql)?;
            parse_tsv_bookmarks(&tsv)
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
        let out = Command::new("plutil")
            .args(["-convert", "json", "-o", "-"])
            .arg(path)
            .output()
            .map_err(|e| format!("Could not decode plist file: {e}"))?;
        if !out.status.success() {
            return Err("Could not decode Safari .plist file.".into());
        }
        parse_safari_bookmarks_json(&String::from_utf8_lossy(&out.stdout))?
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

fn query_sqlite_copy(db: &Path, sql: &str) -> Result<String, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("lointain-bm-import-{}-{stamp}.sqlite", std::process::id()));
    std::fs::copy(db, &tmp).map_err(|e| format!("Could not read Firefox database: {e}"))?;
    let out = Command::new("sqlite3")
        .args(["-readonly", "-separator", "\t"])
        .arg(&tmp)
        .arg(sql)
        .output();
    let _ = std::fs::remove_file(&tmp);
    let out = out.map_err(|e| format!("sqlite3 unavailable: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn pick_bookmarks_file_dialog() -> Result<Option<(String, PathBuf, BookmarkPreview)>, String> {
    let out = Command::new("osascript")
        .args([
            "-e",
            "POSIX path of (choose file with prompt \"Choose an exported bookmarks HTML, Chrome Bookmarks, or Safari .plist file\")",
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

/// Normal (non-private) destination space resolved from the user's pick or a safe default.
pub fn resolved_dest_space(s: &State) -> Option<SpaceId> {
    if let Some(id) = s.bookmark_import.dest_space
        && s.b.space(id).is_some_and(|sp| !sp.private)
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
    s.bookmark_import.open_dropdown = None;
    s.bookmark_import.dest_space = resolved_dest_space(s);
    if !s.bookmark_import.scanned && s.bookmark_import.preview.is_empty() && !s.bookmark_import.loading {
        start_initial_scan(s);
    }
}

/// Closes the inline Import subview back to Settings → General.
pub fn close(s: &mut State) {
    s.bookmark_import.active = false;
    s.bookmark_import.open_dropdown = None;
    s.bookmark_import.outcome = None;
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
        let initial = browsers
            .iter()
            .find(|b| b.installed && !b.needs_permission)
            .or_else(|| browsers.iter().find(|b| b.installed))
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
    });
}

/// Switches the active browser source and loads its bookmark folders off-thread.
pub fn select_browser(s: &mut State, kind: BrowserKind) {
    s.bookmark_import.open_dropdown = None;
    s.bookmark_import.outcome = None;
    s.bookmark_import.source = ImportSource::Browser(kind);
    s.bookmark_import.error = None;

    let detected = s.bookmark_import.browsers.iter().find(|b| b.kind == kind).cloned();
    match detected {
        Some(b) if b.installed && !b.needs_permission => {
            if let Some(profile) = b.profile_path {
                s.bookmark_import.generation = s.bookmark_import.generation.wrapping_add(1);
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
    s.bookmark_import.open_dropdown = None;
    s.bookmark_import.outcome = None;
    s.bookmark_import.generation = s.bookmark_import.generation.wrapping_add(1);
    let generation = s.bookmark_import.generation;
    s.bookmark_import.loading = true;
    s.bookmark_import.error = None;
    let (tx_ch, rx) = mpsc::channel();
    s.bookmark_import.rx = Some(rx);
    std::thread::spawn(move || {
        let picked = pick_bookmarks_file_dialog();
        let _ = tx_ch.send(WorkerMsg::FilePicked { generation, picked });
    });
}

/// Selects a normal destination Space (refuses private spaces).
pub fn select_dest_space(s: &mut State, space: SpaceId) {
    s.bookmark_import.open_dropdown = None;
    if s.b.space(space).is_some_and(|sp| !sp.private) {
        s.bookmark_import.dest_space = Some(space);
    }
}

/// Executes the bookmark import into the chosen normal Space without opening any pages.
pub fn run_import(s: &mut State) -> bool {
    s.bookmark_import.open_dropdown = None;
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
        if s.bookmark_import.open_dropdown.is_some() {
            s.bookmark_import.open_dropdown = None;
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
    s.bookmark_import.open_dropdown = None;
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
    s.bookmark_import.open_dropdown = None;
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
    s.bookmark_import.open_dropdown = None;
    s.bookmark_import.error = None;
    s.bookmark_import.source = ImportSource::Browser(BrowserKind::Safari);
    s.bookmark_import.dest_space = resolved_dest_space(s);
    s.bookmark_import.browsers = BrowserKind::ALL
        .into_iter()
        .map(|kind| DetectedBrowser {
            kind,
            installed: matches!(kind, BrowserKind::Safari | BrowserKind::Chrome | BrowserKind::Arc),
            profile_path: None,
            needs_permission: false,
            note: if matches!(kind, BrowserKind::Safari | BrowserKind::Chrome | BrowserKind::Arc) {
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
    };
}

/// Seeds deterministic post-import state matching `revisions.html` `start(12)` after clicking Import.
pub fn seed_demo_done(s: &mut State) {
    seed_demo_preview(s);
    run_import(s);
}

// ---- view helpers (matching Settings Air / Private Night tokens) --------------------------------

fn muted_fg(l: &Look) -> Color {
    if l.dark { l.ink.alpha(0.62) } else { l.ink.alpha(0.56) }
}

fn card_border(l: &Look) -> Color {
    if l.dark { l.ink.alpha(0.11) } else { l.ink.alpha(0.085) }
}

fn quiet_line(l: &Look) -> Color {
    if l.dark { l.ink.alpha(0.08) } else { l.ink.alpha(0.065) }
}

fn card_fill(l: &Look) -> Color {
    if l.dark { l.surface } else { l.page }
}

fn active_accent(l: &Look) -> Color {
    if l.dark { l.space } else { l.accent }
}

fn err_fg(l: &Look) -> Color {
    if l.dark { color("#F28B82") } else { color("#C5221F") }
}

fn err_bg(l: &Look) -> Color {
    err_fg(l).alpha(if l.dark { 0.14 } else { 0.08 })
}

fn err_border(l: &Look) -> Color {
    err_fg(l).alpha(if l.dark { 0.45 } else { 0.35 })
}

fn tile_icon(l: &Look, ic: &'static rune::Icon) -> El {
    row()
        .size(34.0, 34.0)
        .center()
        .radius(9.0)
        .fill(l.wash(0.065))
        .child(icon(ic, 17.0).color(l.ink.alpha(0.78)))
}

fn quiet_btn(l: &Look, r: f32, key: impl Into<String>, label: &str, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row()
        .key(key.into())
        .role("button")
        .focusable(true)
        .label(label.to_string())
        .h(32.0)
        .px(13.0)
        .center()
        .radius(r)
        .fill(l.wash(0.06))
        .hover_fill(l.wash(0.11))
        .border(1.0, card_border(l))
        .cursor(Cursor::Pointer)
        .on_press(f)
        .child(text(label.to_string()).font(l.font(12.5, 550.0)).color(l.ink))
}

fn solid_btn(
    l: &Look,
    r: f32,
    key: impl Into<String>,
    label: &str,
    disabled: bool,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let fg = if l.dark { color("#121016") } else { Color::WHITE };
    let mut btn = row()
        .key(key.into())
        .role("button")
        .focusable(!disabled)
        .label(label.to_string())
        .h(34.0)
        .px(15.0)
        .center()
        .radius(r)
        .fill(l.ink)
        .child(text(label.to_string()).font(l.font(12.5, 550.0)).color(fg));
    if disabled {
        btn = btn.opacity(0.42);
    } else {
        btn = btn
            .hover_fill(l.ink.alpha(0.88))
            .cursor(Cursor::Pointer)
            .on_press(f);
    }
    btn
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
pub fn general_entry_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool) -> Option<El> {
    if let Some(q) = query {
        let hay = "import bookmarks folders safari chrome firefox arc brave html plist space kept browsing general";
        if !q.split_whitespace().all(|w| hay.contains(w)) {
            return None;
        }
    }
    let r = s.theme.radius.control;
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
                .child(text("Import bookmarks").font(l.font(13.0, 600.0)).color(l.ink))
                .child(
                    text("Bring folders into a Space")
                        .font(l.font(12.0, 450.0))
                        .color(muted_fg(l))
                        .wrap(),
                ),
        );

    let import_btn = quiet_btn(l, r, "settings-open-import", "Import…", |s, tx| {
        open(s);
        tx.animated();
    });

    let body = if narrow {
        col().w_full().min_w(0.0).gap(12.0).child(info).child(import_btn)
    } else {
        row().w_full().min_w(0.0).gap(14.0).center_y().child(info).child(import_btn)
    };

    Some(
        col()
            .key("settings-card-import-bookmarks")
            .w_full()
            .min_w(0.0)
            .padding(pad)
            .gap(14.0)
            .radius(r + 4.0)
            .fill(card_fill(l))
            .border(1.0, card_border(l))
            .child(text("Bookmarks").font(l.font(13.5, 650.0)).color(l.ink))
            .child(body),
    )
}

// ---- Inline Import subview inside Settings → General --------------------------------------------

/// Renders the inline Import bookmarks flow (picker/preview or post-import confirmation) inside
/// Settings → General.
pub fn view(s: &State, l: &Look, compact: bool, narrow: bool) -> El {
    let r = s.theme.radius.control;
    let back_btn = row()
        .key("settings-import-back")
        .role("button")
        .focusable(true)
        .label("Back to General")
        .h(30.0)
        .px(8.0)
        .gap(5.0)
        .center_y()
        .radius(r)
        .hover_fill(l.wash(0.08))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            close(s);
            tx.animated();
        })
        .child(icon(&icons::BACK, 14.0).color(muted_fg(l)))
        .child(text("General").font(l.font(12.5, 550.0)).color(l.ink));

    let mut root = col()
        .key("settings-general-import")
        .w_full()
        .min_w(0.0)
        .gap(16.0)
        .child(row().w_full().child(back_btn));

    if let Some(outcome) = &s.bookmark_import.outcome {
        root = root.child(done_view(s, l, outcome, compact));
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
                .child(text("Import bookmarks").font(l.font(21.0, 650.0).tracking(-0.5)).color(l.ink))
                .child(
                    text("Each folder becomes a kept folder in the Space you choose.")
                        .font(l.font(13.0, 450.0))
                        .color(muted_fg(l))
                        .wrap(),
                ),
        );

    if s.b.in_private() {
        out = out.child(
            row()
                .key("settings-import-private-note")
                .w_full()
                .min_w(0.0)
                .px(12.0)
                .py(9.0)
                .gap(8.0)
                .center_y()
                .radius(r)
                .fill(l.wash(0.05))
                .border(1.0, card_border(l))
                .child(icon(&icons::MASK, 14.0).color(active_accent(l)))
                .child(
                    text("Private browsing stays separate. Imported folders go into a normal Space.")
                        .font(l.font(12.0, 450.0))
                        .color(muted_fg(l))
                        .wrap()
                        .grow(1.0)
                        .min_w(0.0),
                ),
        );
    }

    // Source & Destination card
    let source_label = st.source.label().to_string();
    let source_sub = match &st.source {
        ImportSource::Browser(_) => "Bookmarks only".to_string(),
        ImportSource::File { .. } => "Exported bookmarks file".to_string(),
    };

    let source_btn = row()
        .key("settings-import-source-btn")
        .role("button")
        .focusable(true)
        .label(format!("Import from {source_label}"))
        .h(32.0)
        .px(11.0)
        .gap(7.0)
        .center_y()
        .radius(r)
        .fill(l.wash(0.06))
        .hover_fill(l.wash(0.11))
        .border(1.0, card_border(l))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.bookmark_import.open_dropdown = match s.bookmark_import.open_dropdown {
                Some(Dropdown::Source) => None,
                _ => Some(Dropdown::Source),
            };
            tx.animated();
        })
        .child(text(source_label).font(l.font(12.5, 550.0)).color(l.ink).truncate())
        .child(icon(&icons::CHEVRON_DOWN, 12.0).color(muted_fg(l)));

    let file_btn = quiet_btn(l, r, "settings-import-file-btn", "Choose file…", |s, tx| {
        pick_file(s);
        tx.animated();
    });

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
                .child(text("Import from").font(l.font(13.0, 600.0)).color(l.ink))
                .child(text(source_sub).font(l.font(11.5, 450.0)).color(muted_fg(l)).truncate()),
        );
    let source_row = if narrow {
        col().w_full().min_w(0.0).gap(10.0).child(source_left).child(source_controls.flex_wrap())
    } else {
        row().w_full().min_w(0.0).gap(12.0).center_y().child(source_left).child(source_controls)
    };

    let dest_id = resolved_dest_space(s);
    let (dest_name, dest_hex) = dest_id
        .and_then(|id| s.b.space(id))
        .map(|sp| (sp.name.clone(), sp.color.as_deref().unwrap_or("#C8C8C8")))
        .unwrap_or_else(|| ("Personal".to_string(), "#C8C8C8"));

    let dest_btn = row()
        .key("settings-import-dest-btn")
        .role("button")
        .focusable(true)
        .label(format!("Destination Space {dest_name}"))
        .h(32.0)
        .px(11.0)
        .gap(7.0)
        .center_y()
        .radius(r)
        .fill(l.wash(0.06))
        .hover_fill(l.wash(0.11))
        .border(1.0, card_border(l))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.bookmark_import.open_dropdown = match s.bookmark_import.open_dropdown {
                Some(Dropdown::Destination) => None,
                _ => Some(Dropdown::Destination),
            };
            tx.animated();
        })
        .child(el().size(9.0, 9.0).radius(99.0).fill(color(dest_hex)))
        .child(text(dest_name).font(l.font(12.5, 550.0)).color(l.ink).truncate())
        .child(icon(&icons::CHEVRON_DOWN, 12.0).color(muted_fg(l)));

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
                .child(text("Destination").font(l.font(13.0, 600.0)).color(l.ink))
                .child(text("Kept links").font(l.font(11.5, 450.0)).color(muted_fg(l))),
        );
    let dest_row = if narrow {
        col().w_full().min_w(0.0).gap(10.0).child(dest_left).child(dest_btn)
    } else {
        row().w_full().min_w(0.0).gap(12.0).center_y().child(dest_left).child(dest_btn)
    };

    let mut config_card = col()
        .key("settings-import-config-card")
        .w_full()
        .min_w(0.0)
        .padding(pad)
        .gap(12.0)
        .radius(r + 4.0)
        .fill(card_fill(l))
        .border(1.0, card_border(l))
        .child(source_row);

    if st.open_dropdown == Some(Dropdown::Source) {
        config_card = config_card.child(source_dropdown_list(s, l, r));
    }

    config_card = config_card
        .child(el().w_full().h(1.0).fill(quiet_line(l)))
        .child(dest_row);

    if st.open_dropdown == Some(Dropdown::Destination) {
        config_card = config_card.child(dest_dropdown_list(s, l, r, dest_id));
    }

    out = out.child(config_card);

    // Folders section
    let mut section_hdr = row()
        .w_full()
        .min_w(0.0)
        .center_y()
        .child(
            text(st.source.section_heading().to_uppercase())
                .font(l.font(10.5, 650.0).tracking(0.8))
                .color(muted_fg(l))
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
                .hover_fill(l.wash(0.08))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    if all_selected {
                        s.bookmark_import.preview.clear_all();
                    } else {
                        s.bookmark_import.preview.select_all();
                    }
                    tx.animated();
                })
                .child(text(toggle_label).font(l.font(11.5, 550.0)).color(muted_fg(l))),
        );
    }

    out = out.child(section_hdr);

    if st.loading {
        out = out.child(
            row()
                .key("settings-import-loading")
                .w_full()
                .min_w(0.0)
                .padding(pad)
                .radius(r + 4.0)
                .fill(card_fill(l))
                .border(1.0, card_border(l))
                .child(text("Reading bookmark folders…").font(l.body()).color(muted_fg(l))),
        );
    } else if let Some(err) = &st.error {
        out = out.child(
            col()
                .key("settings-import-error")
                .w_full()
                .min_w(0.0)
                .padding(pad)
                .gap(10.0)
                .radius(r + 4.0)
                .fill(err_bg(l))
                .border(1.0, err_border(l))
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(8.0)
                        .center_y()
                        .child(icon(&icons::ALERT, 15.0).color(err_fg(l)))
                        .child(text(err.clone()).font(l.small()).color(err_fg(l)).wrap().grow(1.0).min_w(0.0)),
                )
                .child(row().child(quiet_btn(l, r, "settings-import-error-file", "Choose bookmarks file…", |s, tx| {
                    pick_file(s);
                    tx.animated();
                }))),
        );
    } else if st.preview.is_empty() {
        out = out.child(
            col()
                .key("settings-import-empty")
                .w_full()
                .min_w(0.0)
                .padding(pad)
                .gap(10.0)
                .radius(r + 4.0)
                .fill(card_fill(l))
                .border(1.0, card_border(l))
                .child(text("No bookmark folders found.").font(l.body()).color(muted_fg(l)))
                .child(row().child(quiet_btn(l, r, "settings-import-empty-file", "Choose bookmarks file…", |s, tx| {
                    pick_file(s);
                    tx.animated();
                }))),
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
    let disabled = st.loading || !st.preview.can_import() || dest_id.is_none();

    let actions = row()
        .key("settings-import-actions")
        .w_full()
        .min_w(0.0)
        .justify_end()
        .gap(8.0)
        .pt(4.0)
        .child(quiet_btn(l, r, "settings-import-cancel", "Cancel", |s, tx| {
            close(s);
            tx.animated();
        }))
        .child(solid_btn(l, r, "settings-import-confirm", &import_label, disabled, |s, tx| {
            run_import(s);
            tx.animated();
        }));

    out.child(actions)
}

fn source_dropdown_list(s: &State, l: &Look, r: f32) -> El {
    let mut list = col()
        .key("settings-import-source-menu")
        .w_full()
        .min_w(0.0)
        .padding(6.0)
        .gap(2.0)
        .radius(r + 2.0)
        .fill(l.wash(0.035))
        .border(1.0, card_border(l));

    for kind in BrowserKind::ALL {
        let selected = s.bookmark_import.source == ImportSource::Browser(kind);
        let det = s.bookmark_import.browsers.iter().find(|b| b.kind == kind);
        let note = match det {
            Some(b) if b.installed && !b.needs_permission => "Ready",
            Some(b) if b.needs_permission => "Needs access",
            Some(_) => "Not found",
            None => "",
        };
        let mut item = row()
            .key(format!("settings-import-source-{}", kind.id()))
            .role("option")
            .focusable(true)
            .label(kind.name())
            .w_full()
            .min_w(0.0)
            .h(34.0)
            .px(10.0)
            .gap(10.0)
            .center_y()
            .radius(r)
            .hover_fill(l.wash(0.08))
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                select_browser(s, kind);
                tx.animated();
            })
            .child(el().size(8.0, 8.0).radius(99.0).fill(color(kind.swatch())))
            .child(
                text(kind.short())
                    .font(l.font(12.5, if selected { 650.0 } else { 500.0 }))
                    .color(l.ink)
                    .grow(1.0)
                    .min_w(0.0),
            );
        if !note.is_empty() {
            item = item.child(text(note).font(l.font(11.0, 450.0)).color(muted_fg(l)));
        }
        if selected {
            item = item.fill(l.wash(0.07)).child(icon(&icons::CHECK, 13.0).color(active_accent(l)));
        }
        list = list.child(item);
    }

    list
}

fn dest_dropdown_list(s: &State, l: &Look, r: f32, current: Option<SpaceId>) -> El {
    let mut list = col()
        .key("settings-import-dest-menu")
        .w_full()
        .min_w(0.0)
        .padding(6.0)
        .gap(2.0)
        .radius(r + 2.0)
        .fill(l.wash(0.035))
        .border(1.0, card_border(l));

    // Only list normal (non-private) Spaces.
    for sp in s.b.spaces.iter().filter(|sp| !sp.private) {
        let id = sp.id;
        let selected = current == Some(id);
        let mut item = row()
            .key(format!("settings-import-dest-{}", id.0))
            .role("option")
            .focusable(true)
            .label(sp.name.clone())
            .w_full()
            .min_w(0.0)
            .h(34.0)
            .px(10.0)
            .gap(10.0)
            .center_y()
            .radius(r)
            .hover_fill(l.wash(0.08))
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                select_dest_space(s, id);
                tx.animated();
            })
            .child(el().size(9.0, 9.0).radius(99.0).fill(color(sp.color.as_deref().unwrap_or("#C8C8C8"))))
            .child(
                text(sp.name.clone())
                    .font(l.font(12.5, if selected { 650.0 } else { 500.0 }))
                    .color(l.ink)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            );
        if selected {
            item = item.fill(l.wash(0.07)).child(icon(&icons::CHECK, 13.0).color(active_accent(l)));
        }
        list = list.child(item);
    }

    list
}

fn folder_choice_row(l: &Look, r: f32, idx: usize, folder: &FolderPreview) -> El {
    let checked = folder.selected;
    let check_fg = if l.dark { color("#121016") } else { Color::WHITE };
    let mut checkbox = row().size(18.0, 18.0).center().radius(5.0);
    if checked {
        checkbox = checkbox
            .fill(l.ink)
            .child(icon(&icons::CHECK, 12.0).color(check_fg));
    } else {
        checkbox = checkbox.fill(Color::TRANSPARENT).border(1.25, card_border(l));
    }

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
        .hover_fill(l.wash(0.045))
        .border(1.0, card_border(l))
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            s.bookmark_import.preview.toggle_folder(idx);
            tx.animated();
        })
        .child(checkbox)
        .child(icon(&icons::FOLDER, 16.0).color(muted_fg(l)))
        .child(
            text(folder.name.clone())
                .font(l.font(13.0, if checked { 550.0 } else { 450.0 }))
                .color(if checked { l.ink } else { muted_fg(l) })
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(text(links_label(folder.len())).font(l.font(12.0, 450.0)).color(muted_fg(l)))
}

fn done_view(s: &State, l: &Look, outcome: &BookmarkImportOutcome, compact: bool) -> El {
    let r = s.theme.radius.control;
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

    let mut list_card = col()
        .key("settings-import-done-list")
        .w_full()
        .min_w(0.0)
        .padding(pad)
        .gap(12.0)
        .radius(r + 4.0)
        .fill(card_fill(l))
        .border(1.0, card_border(l));

    for (idx, f) in outcome.folders.iter().enumerate() {
        if idx > 0 {
            list_card = list_card.child(el().w_full().h(1.0).fill(quiet_line(l)));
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
                        .child(text(f.name.clone()).font(l.font(13.0, 600.0)).color(l.ink).truncate())
                        .child(text(detail).font(l.font(12.0, 450.0)).color(muted_fg(l))),
                ),
        );
    }

    col()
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
                        .color(l.ink),
                )
                .child(text(subtitle).font(l.font(13.0, 450.0)).color(muted_fg(l)).wrap()),
        )
        .child(list_card)
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(8.0)
                .pt(4.0)
                .child(quiet_btn(l, r, "settings-import-more", "Import more", |s, tx| {
                    s.bookmark_import.outcome = None;
                    tx.animated();
                }))
                .child(solid_btn(l, r, "settings-import-done-btn", "Done", false, |s, tx| {
                    close(s);
                    tx.animated();
                })),
        )
}
