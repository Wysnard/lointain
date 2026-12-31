//! Off-thread macOS browser discovery and migration (Chrome, Arc, Safari, Brave, Firefox, Search).
//! Reads what a browser keeps without blocking the UI thread or locking live browser DBs, each
//! part as the Lointain feature that does the same (`lointain_core::import`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use lointain_core::{SpaceId, session};
use lointain_core::bookmark_import::parse_bookmarks_file_str;
use lointain_core::import::{
    BrowserKind, FOLDERS_IN_SIGHT, HISTORY_LIMIT, ImportBundle, Origins, ImportSummary, ImportedBookmark, ImportedHistory, ImportedSpace, PlacedBookmark, apart, apply_import, plan_import, space_like, by_folder, not_web,
    keep_bookmarks, parse_safari_bookmarks_json, parse_search_archive, read_search_bookmarks, parse_search_history, parse_search_pins_by_space,
    parse_search_session_tabs, parse_search_spaces, parse_search_spaces_json, place_chromium_files, place_firefox_bookmarks, place_safari_bookmarks,
};
use lointain_core::import_sources::{
    ARC_ARCHIVE_LIMIT, ChromiumProfile, parse_arc_archive, parse_arc_sidebar, parse_chromium_profiles, parse_chromium_session, parse_firefox_containers,
    parse_firefox_profiles, parse_firefox_session, unpack_mozlz4,
};

use crate::state::State;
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
            BrowserKind::Chrome => detect_chromium(kind, &app_support.join("Google/Chrome")),
            BrowserKind::Arc => detect_chromium(kind, &app_support.join("Arc/User Data")),
            BrowserKind::Brave => detect_chromium(kind, &app_support.join("BraveSoftware/Brave-Browser")),
            BrowserKind::Firefox => detect_firefox(&app_support.join("Firefox/Profiles")),
            BrowserKind::Safari => detect_safari(&home.join("Library/Safari")),
            BrowserKind::Search => detect_search(app_support.join("Search")),
        })
        .collect()
}

/// `root` holds the browser's profiles. The one found is the first with something in it.
fn detect_chromium(kind: BrowserKind, root: &Path) -> DetectedBrowser {
    let has = |dir: &Path, name: &str| dir.join(name).is_file();
    let default_profile = chromium_profiles(root)
        .into_iter()
        .map(|p| root.join(p.dir))
        .find(|dir| BOOKMARK_FILES.iter().any(|f| has(dir, f.0)) || has(dir, "History"))
        .unwrap_or_else(|| root.join("Default"));
    let has_bookmarks = BOOKMARK_FILES.iter().any(|f| has(&default_profile, f.0)) || (kind == BrowserKind::Arc && arc_file(&default_profile, ARC_SIDEBAR).is_some());
    let has_history = has(&default_profile, "History");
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

/// The folders of Firefox's profiles that hold something.
fn firefox_profiles(dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.join("places.sqlite").is_file()).collect();
    all.sort();
    all
}

/// What `profiles.ini`, beside the folder of the profiles, says of them.
fn firefox_names(dir: &Path) -> (HashMap<String, String>, Vec<String>) {
    dir.parent().and_then(|d| std::fs::read_to_string(d.join("profiles.ini")).ok()).map(|src| parse_firefox_profiles(&src)).unwrap_or_default()
}

fn detect_firefox(profiles_dir: &Path) -> DetectedBrowser {
    // The profile an installed Firefox opens, before one that is only there: an order that does not
    // change with use, so that a second import puts each where the first did.
    let (_, opened) = firefox_names(profiles_dir);
    let found = firefox_profiles(profiles_dir).into_iter().min_by_key(|p| {
        let dir = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        (!opened.contains(&dir), !dir.contains("default-release"), dir)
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

/// Everything Lointain has a place for from a detected browser profile. What cannot be read is
/// named in `ImportBundle::unread`, and the rest comes without it.
pub fn import_browser(kind: BrowserKind, profile: &Path) -> Result<ImportBundle, String> {
    let mut bundle = read_browser(kind, profile)?;
    bundle.home.source = home_source(kind, profile);
    for space in &mut bundle.spaces {
        space.source = format!("{}/{}", kind.id(), space.source);
    }
    Ok(bundle)
}

/// What the browser's own profile is called in [`Origins`].
pub fn home_source(kind: BrowserKind, profile: &Path) -> String {
    format!("{}/{}", kind.id(), profile.file_name().unwrap_or_default().to_string_lossy())
}

fn read_browser(kind: BrowserKind, profile: &Path) -> Result<ImportBundle, String> {
    match kind {
        BrowserKind::Arc => import_arc(profile),
        BrowserKind::Chrome | BrowserKind::Brave => import_chromium(profile),
        BrowserKind::Firefox => import_firefox(profile),
        BrowserKind::Safari => import_safari(profile),
        BrowserKind::Search => import_search(profile),
    }
}

const ORIGINS: &str = "imports.json";

pub(crate) fn load_origins(dir: &Path) -> Origins {
    std::fs::read(dir.join(ORIGINS)).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default()
}

/// Where what had no Space in the other browser goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rest {
    In(SpaceId),
    /// A new Space, of this name.
    Apart(String),
}

/// Where it goes when the person says nothing: where it went before, else a Space of its own when more
/// folders would come into `space` than leave New tab in sight, else `space`.
pub fn rest_of(s: &State, kind: BrowserKind, bundle: &ImportBundle, origins: &Origins, space: SpaceId) -> Rest {
    if let Some(before) = origins.space(&s.b, &bundle.home.source).or_else(|| space_like(&s.b, &bundle.home, origins)) {
        return Rest::In(before);
    }
    let home = ImportBundle { home: bundle.home.clone(), ..Default::default() };
    let folders: usize = plan_import(&s.b, space, &home, origins).spaces.iter().map(|a| a.folders).sum();
    if folders > FOLDERS_IN_SIGHT { Rest::Apart(kind.short().to_string()) } else { Rest::In(space) }
}

/// A normal Space, for what must name one.
fn some_space(s: &State) -> SpaceId {
    s.b.spaces.iter().find(|sp| !sp.private && sp.id == s.b.active_space).or(s.b.spaces.iter().find(|sp| !sp.private)).map_or(s.b.active_space, |sp| sp.id)
}

fn placed(s: &State, rest: &Rest, bundle: &ImportBundle) -> (SpaceId, ImportBundle) {
    match rest {
        Rest::In(space) => (*space, bundle.clone()),
        Rest::Apart(name) => (some_space(s), bundle.clone().home_apart(name)),
    }
}

/// How many pages of history are not here yet. The list in memory says so exactly while it holds all
/// there is; past that, what came since the last import counts.
fn new_visits(s: &State, bundle: &ImportBundle, origins: &Origins) -> usize {
    if s.history.len() < session::HISTORY_CAP {
        let here: HashSet<&str> = s.history.iter().map(|h| session::page_key(&h.url)).collect();
        bundle.history.iter().filter(|h| !here.contains(session::page_key(&h.url))).count()
    } else {
        let last = origins.last_visit(&bundle.home.source);
        bundle.history.iter().filter(|h| h.last > last).count()
    }
}

/// What [`bring`] would do, without doing it.
pub fn plan(s: &State, rest: &Rest, bundle: &ImportBundle, origins: &Origins) -> ImportSummary {
    let visits = new_visits(s, bundle, origins);
    let (space, bundle) = placed(s, rest, bundle);
    ImportSummary { history_added: visits, ..plan_import(&s.b, space, &bundle, origins) }
}

fn save_origins(dir: &Path, origins: &Origins) {
    if let Err(e) = serde_json::to_vec_pretty(origins).map_err(std::io::Error::from).and_then(|json| std::fs::write(dir.join(ORIGINS), json)) {
        eprintln!("lointain: import: could not note where it went, so the next one may make its Spaces again: {e}");
    }
}

/// The person brought some bookmarks of `source` by themselves; from a `list` of all its Spaces, for Arc.
pub fn brought_by_hand<'a>(s: &mut State, source: &str, list: bool, urls: impl IntoIterator<Item = &'a str>) {
    let mut origins = load_origins(&s.dir);
    if list {
        origins.brought_as_list(source, urls);
    } else {
        origins.brought_by_hand(source, urls);
    }
    save_origins(&s.dir, &origins);
    s.bookmark_import.origins = origins;
}

/// Offers to take back what was just brought, where it was asked for (the page in Settings, the
/// welcome) and not in a notice. `undo` was made before it, and `origins` is what was remembered then.
pub fn offer_to_take_back(s: &mut State, mut undo: crate::drag::Undo, origins: Origins) {
    if let crate::drag::UndoKind::Snapshot { expected, .. } = &mut undo.kind {
        *expected = Some(Box::new(s.b.clone()));
    }
    s.undo = Some(undo);
    s.bookmark_import.origins_before = Some(origins);
}

/// The browser is as it was before the move: so is what is remembered of it.
pub(crate) fn taken_back(s: &mut State) {
    if let Some(origins) = s.bookmark_import.origins_before.take() {
        save_origins(&s.dir, &origins);
        s.bookmark_import.origins = origins;
    }
    s.bookmark_import.moved = None;
    s.bookmark_import.outcome = None;
}

/// Goes to a Space that came, and offers there to take the move back.
pub fn go_and_offer(s: &mut State, space: SpaceId) {
    let offer = can_take_back(s);
    s.switch_space(space);
    if offer && s.undo.as_ref().is_some_and(|u| u.note == UNDO_NOTE) {
        s.notify_undo(UNDO_NOTE);
    }
}

/// A Space got a new cookie jar, by which imports know it.
pub fn jar_renewed(dir: &Path, old: lointain_core::JarId, new: lointain_core::JarId) {
    let mut origins = load_origins(dir);
    if origins.jar_renewed(old, new) {
        save_origins(dir, &origins);
    }
}

/// Puts what was read in its place, and says how much of it was new.
pub fn bring(s: &mut State, rest: &Rest, bundle: &ImportBundle) -> ImportSummary {
    let mut origins = load_origins(&s.dir);
    let visits = new_visits(s, bundle, &origins);
    let source = bundle.home.source.clone();
    let (space, bundle) = placed(s, rest, bundle);
    let (undo, before) = (s.snapshot_undo(UNDO_NOTE, None), origins.clone());
    let (mut summary, pages) = apply_import(&mut s.b, space, &bundle, &mut origins);
    summary.history_added = visits;
    origins.visited(&source, bundle.history.iter().map(|h| h.last).max().unwrap_or(0));
    save_origins(&s.dir, &origins);
    s.bookmark_import.origins = origins;
    s.import_history(pages);
    s.dirty = true;
    if summary.spaces.iter().any(|a| a.fresh || a.pins + a.links + a.folders + a.tabs > 0) || summary.archived_added > 0 {
        offer_to_take_back(s, undo, before);
    }
    summary
}

/// What a move in is called while it can be taken back.
pub const UNDO_NOTE: &str = "Moved in";

/// Whether the last thing done is a move in that can still be taken back. Its history stays.
pub fn can_take_back(s: &State) -> bool {
    s.undo.as_ref().is_some_and(|u| u.note == UNDO_NOTE) && s.can_undo_move()
}

/// Shared read-only loader for Search Browser's `pins.json` and `bookmarks.json`.
/// Returns `(pins, bookmarks, unread)` where `unread` names `"pins"` and/or `"bookmarks"` if a
/// present file could not be read or parsed.
pub(crate) fn read_search_pins_and_bookmarks(
    profile: &Path,
) -> (Vec<ImportedBookmark>, Vec<ImportedBookmark>, Vec<&'static str>) {
    let (groups, bookmarks, unread, _) = read_search_pins_by_space_and_bookmarks(profile);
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
) -> (Vec<(String, Vec<ImportedBookmark>)>, Vec<ImportedBookmark>, Vec<&'static str>, usize) {
    let mut unread = Vec::new();
    let mut pin_groups = Vec::new();
    let (mut bookmarks, mut left_out) = (Vec::new(), 0);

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
            .and_then(|raw| read_search_bookmarks(&raw));
        (bookmarks, left_out) = or_unread(parsed, "bookmarks", &mut unread);
    }

    (pin_groups, bookmarks, unread, left_out)
}

fn import_search(profile: &Path) -> Result<ImportBundle, String> {
    let (pin_groups, raw_bookmarks, mut unread, left_out) = read_search_pins_by_space_and_bookmarks(profile);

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

    let mut pins_by_id: HashMap<String, Vec<ImportedBookmark>> =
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
    for (space_id, meta_name, _) in ordered_space_ids {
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
            extra_spaces.push(ImportedSpace { source: space_id, name, pins: group_pins, ..Default::default() });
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
        home: ImportedSpace { pins, bookmarks, ..Default::default() },
        spaces: extra_spaces,
        archive_name: "Search Browser Archive",
        left_out,
        unread,
        ..Default::default()
    };

    let hist_path = profile.join("history.json");
    if hist_path.is_file() {
        let history = std::fs::read_to_string(&hist_path)
            .map_err(|e| format!("Could not read history.json: {e}"))
            .and_then(|raw| parse_search_history(&raw, HISTORY_LIMIT));
        bundle.history = or_unread(history, "history", &mut bundle.unread);
    }

    let session_path = profile.join("session.json");
    if session_path.is_file() {
        let tabs = std::fs::read_to_string(&session_path)
            .map_err(|e| format!("Could not read session.json: {e}"))
            .and_then(|raw| parse_search_session_tabs(&raw));
        bundle.home.tabs = or_unread(tabs, "tabs", &mut bundle.unread);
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

/// The profiles in the browser's folder, always in the same order. None when it does not say.
fn chromium_profiles(root: &Path) -> Vec<ChromiumProfile> {
    std::fs::read_to_string(root.join("Local State")).ok().and_then(|src| parse_chromium_profiles(&src).ok()).unwrap_or_default()
}

/// `profile` first, then the others beside it.
fn beside_profile(profile: &Path) -> Vec<(PathBuf, Option<ChromiumProfile>)> {
    let root = profile.parent().unwrap_or(profile);
    let others = chromium_profiles(root).into_iter().map(|p| (root.join(&p.dir), Some(p))).filter(|(dir, _)| dir != profile && dir.is_dir());
    std::iter::once((profile.to_path_buf(), None)).chain(others).collect()
}

/// Where a profile keeps its bookmarks, those of the signed-in account first, each with the file Chrome
/// encrypts them into (`components/bookmarks/common/bookmark_constants.cc`). It writes both for now.
const BOOKMARK_FILES: [(&str, &str); 2] = [("AccountBookmarks", "EncryptedAccountBookmarks2"), ("Bookmarks", "EncryptedBookmarks2")];

/// With what is wrong when a file could not be read; what the other has comes all the same.
pub(crate) fn chromium_bookmarks(profile: &Path) -> (Vec<PlacedBookmark>, Option<String>) {
    let mut trouble = None;
    let files = BOOKMARK_FILES.iter().map(|f| profile.join(f.0)).filter(|f| f.is_file());
    let files: Vec<String> = files.filter_map(|f| std::fs::read_to_string(f).map_err(|e| trouble = Some(format!("Could not read Bookmarks: {e}"))).ok()).collect();
    let (placed, broken) = place_chromium_files(&files);
    (placed, broken.or(trouble))
}

/// The same, with bookmarks named as unread when a file was.
fn bookmarks_of(profile: &Path, unread: &mut Vec<&'static str>) -> Vec<PlacedBookmark> {
    let (placed, trouble) = chromium_bookmarks(profile);
    or_unread(trouble.map_or(Ok(()), Err), "bookmarks", unread);
    placed
}

/// What the profile has in its encrypted form only.
fn chromium_locked(profile: &Path) -> Vec<&'static str> {
    let bookmarks = BOOKMARK_FILES.iter().any(|(plain, locked)| profile.join(locked).is_file() && !profile.join(plain).is_file());
    let tabs = !session_files(&profile.join("Sessions_Encrypted")).is_empty() && session_files(&profile.join("Sessions")).is_empty();
    [(bookmarks, "bookmarks"), (tabs, "open tabs")].into_iter().filter(|w| w.0).map(|w| w.1).collect()
}

fn chromium_history(profile: &Path) -> Result<Vec<ImportedHistory>, String> {
    let file = profile.join("History");
    if !file.is_file() {
        return Ok(vec![]);
    }
    let query = format!(
        "SELECT url, title, visit_count, CAST((last_visit_time/1000000 - 11644473600) AS INTEGER) FROM urls WHERE url LIKE 'http%' ORDER BY last_visit_time DESC LIMIT {HISTORY_LIMIT};"
    );
    BrowserDb::open(&file).and_then(|db| db.history(&query))
}

fn session_files(dir: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut files: Vec<PathBuf> = all.filter(|e| e.file_name().to_string_lossy().starts_with("Session_")).map(|e| e.path()).collect();
    files.sort();
    files
}

/// The windows as they are, or as they were when the browser quit. The newest file may hold only a
/// window that was opened since, with nothing in it, so the one before is looked at too.
fn chromium_session(profile: &Path) -> Result<ImportedSpace, String> {
    let mut trouble = None;
    for file in session_files(&profile.join("Sessions")).iter().rev().take(2) {
        match std::fs::read(file).map_err(|e| e.to_string()).and_then(|raw| parse_chromium_session(&raw)) {
            Ok(space) if !space.is_empty() => return Ok(space),
            Ok(_) => {}
            Err(e) => trouble = Some(e),
        }
    }
    trouble.map_or_else(|| Ok(ImportedSpace::default()), Err)
}

/// The history of several profiles as one, the last visited first.
fn newest_first(mut all: Vec<ImportedHistory>) -> Vec<ImportedHistory> {
    all.sort_by_key(|h| std::cmp::Reverse(h.last));
    let mut seen = HashSet::new();
    all.retain(|h| seen.insert(h.url.clone()));
    all.truncate(HISTORY_LIMIT);
    all
}

/// Chrome and Brave: another profile has its own logins, as a Space has, and becomes one.
fn import_chromium(profile: &Path) -> Result<ImportBundle, String> {
    let mut bundle = ImportBundle::default();
    let mut history = Vec::new();
    for (dir, info) in beside_profile(profile) {
        let mut space = or_unread(chromium_session(&dir), "open tabs", &mut bundle.unread);
        let bookmarks = bookmarks_of(&dir, &mut bundle.unread);
        bundle.left_out += not_web(&bookmarks);
        (space.kept, space.bookmarks) = keep_bookmarks(bookmarks);
        history.extend(or_unread(chromium_history(&dir), "history", &mut bundle.unread));
        for what in chromium_locked(&dir) {
            if !bundle.locked.contains(&what) {
                bundle.locked.push(what);
            }
        }
        match info {
            None => bundle.home = space,
            Some(p) if !space.is_empty() => bundle.spaces.push(ImportedSpace { source: p.dir, name: p.name, colour: p.colour, ..space }),
            Some(_) => {}
        }
    }
    bundle.history = newest_first(history);
    unless_empty(bundle, "No bookmarks or history found in this profile.")
}

const ARC_SIDEBAR: &str = "StorableSidebar.json";

/// A file of Arc's own, two folders above `profile` (`Arc/User Data/Default`).
fn arc_file(profile: &Path, name: &str) -> Option<PathBuf> {
    profile.parent().and_then(Path::parent).map(|arc| arc.join(name)).filter(|f| f.is_file())
}

/// Arc's Spaces, or nothing when it has no sidebar file.
fn arc_spaces(profile: &Path) -> Result<Vec<ImportedSpace>, String> {
    let Some(file) = arc_file(profile, ARC_SIDEBAR) else { return Ok(vec![]) };
    std::fs::read_to_string(file).map_err(|e| format!("Could not read {ARC_SIDEBAR}: {e}")).and_then(|src| parse_arc_sidebar(&src))
}

/// Arc keeps its Spaces, pins, folders and tabs in a file of its own, and only its history (and
/// bookmarks from before it had folders) as Chrome does.
fn import_arc(profile: &Path) -> Result<ImportBundle, String> {
    let mut bundle = ImportBundle { archive_name: "Arc Archive", ..Default::default() };
    bundle.spaces = or_unread(arc_spaces(profile), "Spaces", &mut bundle.unread);
    let mut history = Vec::new();
    let mut old = Vec::new();
    for (dir, _) in beside_profile(profile) {
        old.extend(bookmarks_of(&dir, &mut bundle.unread));
        history.extend(or_unread(chromium_history(&dir), "history", &mut bundle.unread));
    }
    bundle.history = newest_first(history);
    if let Some(file) = arc_file(profile, "StorableArchiveItems.json") {
        let archive = std::fs::read_to_string(file).map_err(|e| e.to_string()).and_then(|src| parse_arc_archive(&src, ARC_ARCHIVE_LIMIT));
        bundle.archive = or_unread(archive, "archive", &mut bundle.unread);
    }
    let in_sidebar: HashSet<String> = bundle
        .spaces
        .iter()
        .flat_map(|s| {
            let links = s.pins.iter().chain(&s.kept).chain(&s.bookmarks).map(|b| &b.url);
            links.chain(s.tabs.iter().chain(s.groups.iter().flat_map(|g| &g.tabs)).map(|t| &t.url)).cloned()
        })
        .collect();
    bundle.left_out += not_web(&old);
    old.retain(|b| !in_sidebar.contains(&b.url));
    match bundle.spaces.first_mut() {
        Some(first) => bundle.old = apart(&first.bookmarks, by_folder(old)),
        None => (bundle.home.kept, bundle.home.bookmarks) = keep_bookmarks(old),
    }
    unless_empty(bundle, "No Spaces, bookmarks or history found in Arc.")
}

/// What Settings lists of Arc: its favorites, the loose links of each Space under the Space's name, and
/// its folders.
pub(crate) fn arc_links(profile: &Path) -> Result<Vec<ImportedBookmark>, String> {
    let under = |links: Vec<ImportedBookmark>, name: &str| links.into_iter().map(|b| ImportedBookmark { folder: Some(name.to_string()), ..b }).collect::<Vec<_>>();
    let mut out = Vec::new();
    for (i, space) in arc_spaces(profile)?.into_iter().enumerate() {
        // The same in each Space.
        if i == 0 {
            out.extend(under(space.pins, "Favorites"));
        }
        for links in [under(space.kept, &space.name), space.bookmarks] {
            let links = apart(&out, links);
            out.extend(links);
        }
    }
    let old = apart(&out, by_folder(chromium_bookmarks(profile).0));
    out.extend(old);
    Ok(out)
}

pub(crate) fn firefox_bookmarks(db: &BrowserDb) -> Result<Vec<PlacedBookmark>, String> {
    db.firefox_bookmarks().map(|rows| place_firefox_bookmarks(&rows))
}

/// Firefox's windows, from the newest of the files it writes them to while open and when it quits.
fn firefox_session(profile: &Path) -> Result<(ImportedSpace, Vec<ImportedSpace>), String> {
    let mut files: Vec<_> = ["sessionstore.jsonlz4", "sessionstore-backups/recovery.jsonlz4", "sessionstore-backups/recovery.baklz4", "sessionstore-backups/previous.jsonlz4"]
        .iter()
        .map(|f| profile.join(f))
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f)))
        .collect();
    files.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let containers = std::fs::read_to_string(profile.join("containers.json")).ok().and_then(|src| parse_firefox_containers(&src).ok()).unwrap_or_default();
    let mut trouble = None;
    for (_, file) in files.iter() {
        match std::fs::read(file).map_err(|e| e.to_string()).and_then(|raw| parse_firefox_session(&unpack_mozlz4(&raw)?, &containers)) {
            Ok((home, spaces)) if !home.is_empty() || !spaces.is_empty() => return Ok((home, spaces)),
            Ok(_) => {}
            Err(e) => trouble = Some(e),
        }
    }
    trouble.map_or_else(|| Ok(Default::default()), Err)
}

/// Firefox: another profile has its own logins, as a container has, and becomes a Space like it.
fn import_firefox(profile: &Path) -> Result<ImportBundle, String> {
    if !profile.join("places.sqlite").is_file() {
        return Err("Firefox places.sqlite not found.".into());
    }
    let mut bundle = ImportBundle::default();
    let mut history = Vec::new();
    let dir = profile.parent().unwrap_or(profile);
    let (names, _) = firefox_names(dir);
    // Only what stands in Firefox's own folder of profiles.
    let others = if dir.ends_with("Profiles") { firefox_profiles(dir) } else { vec![] };
    let others = others.into_iter().filter(|p| p != profile);
    for (i, at) in std::iter::once(profile.to_path_buf()).chain(others).enumerate() {
        let (mut home, mut spaces) = or_unread(firefox_session(&at), "open tabs", &mut bundle.unread);
        let db = match BrowserDb::open(&at.join("places.sqlite")) {
            Ok(db) => db,
            Err(e) if i == 0 => return Err(format!("Could not read Firefox bookmarks and history: {e}")),
            Err(e) => {
                or_unread::<()>(Err(e), "bookmarks", &mut bundle.unread);
                continue;
            }
        };
        let bookmarks = or_unread(firefox_bookmarks(&db), "bookmarks", &mut bundle.unread);
        let left_out = not_web(&bookmarks);
        (home.kept, home.bookmarks) = keep_bookmarks(bookmarks);
        let visited = or_unread(db.history(&firefox_history()), "history", &mut bundle.unread);
        if i == 0 {
            bundle.home = home;
        } else {
            // Firefox makes profiles nobody opens, with its own few bookmarks in them.
            let mozillas = |b: &ImportedBookmark| lointain_core::url::host_str(&b.url).is_some_and(|h| h.ends_with("mozilla.org") || h.ends_with("firefox.com"));
            if visited.is_empty() && home.tabs.is_empty() && spaces.is_empty() && home.kept.iter().chain(&home.bookmarks).all(mozillas) {
                continue;
            }
            let id = at.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let name = names.get(&id).cloned().unwrap_or_else(|| id.split_once('.').map_or(id.as_str(), |(_, name)| name).to_string());
            for s in &mut spaces {
                s.source = format!("{id}/{}", s.source);
            }
            if !home.is_empty() {
                bundle.spaces.push(ImportedSpace { source: id, name, ..home });
            }
        }
        bundle.left_out += left_out;
        bundle.spaces.extend(spaces);
        history.extend(visited);
    }
    bundle.history = newest_first(history);
    unless_empty(bundle, "No bookmarks or history found in Firefox.")
}

fn firefox_history() -> String {
    format!(
        "SELECT url, title, coalesce(visit_count, 1), CAST(coalesce(last_visit_date, 0)/1000000 AS INTEGER) FROM moz_places WHERE url LIKE 'http%' AND visit_count > 0 ORDER BY last_visit_date DESC LIMIT {HISTORY_LIMIT};"
    )
}

fn import_safari(safari_dir: &Path) -> Result<ImportBundle, String> {
    let mut bundle = ImportBundle::default();
    let plist = safari_dir.join("Bookmarks.plist");
    if std::fs::File::open(&plist).is_err() {
        return Err("Safari data is protected by macOS. Grant Full Disk Access in System Settings or pick an exported bookmarks file.".into());
    }
    let bookmarks = plist_json(&plist).and_then(|json| place_safari_bookmarks(&json));
    let bookmarks = or_unread(bookmarks, "bookmarks", &mut bundle.unread);
    bundle.left_out = not_web(&bookmarks);
    (bundle.home.kept, bundle.home.bookmarks) = keep_bookmarks(bookmarks);
    let hist = safari_dir.join("History.db");
    if hist.is_file() {
        let q = format!("SELECT i.url, \
                 (SELECT v.title FROM history_visits v WHERE v.history_item = i.id ORDER BY v.visit_time DESC LIMIT 1), \
                 coalesce(i.visit_count, 1), \
                 CAST(coalesce((SELECT MAX(v.visit_time) FROM history_visits v WHERE v.history_item = i.id), 0) + 978307200 AS INTEGER) \
                 FROM history_items i \
                 WHERE i.url LIKE 'http%' \
                 ORDER BY (SELECT MAX(v.visit_time) FROM history_visits v WHERE v.history_item = i.id) DESC \
                 LIMIT {HISTORY_LIMIT};");
        let history = BrowserDb::open(&hist).and_then(|db| db.history(&q));
        bundle.history = or_unread(history, "history", &mut bundle.unread);
    }
    unless_empty(bundle, "No Safari bookmarks or history found.")
}

/// What was read, or nothing with `what` noted as unread: the rest is still worth having.
fn or_unread<T: Default>(read: Result<T, String>, what: &'static str, unread: &mut Vec<&'static str>) -> T {
    read.unwrap_or_else(|e| {
        eprintln!("lointain: import: could not read the {what}: {e}");
        if !unread.contains(&what) {
            unread.push(what);
        }
        T::default()
    })
}

fn unless_empty(bundle: ImportBundle, nothing: &str) -> Result<ImportBundle, String> {
    if !bundle.home.is_empty() || !bundle.old.is_empty() || !bundle.history.is_empty() || !bundle.archive.is_empty() || !bundle.spaces.is_empty()
    {
        Ok(bundle)
    } else if !bundle.locked.is_empty() {
        Err(format!("The browser keeps its {} encrypted, so no other app can read them. Export your bookmarks there, and choose the file under Only bookmarks.", bundle.locked.join(" and ")))
    } else if bundle.unread.is_empty() {
        Err(nothing.into())
    } else {
        Err(format!("Could not read the {}.", bundle.unread.join(" and ")))
    }
}

/// A property list, XML or binary, as JSON. Dates and bytes, which JSON has not and Safari puts on
/// its Reading List, are left out.
pub(crate) fn plist_json(file: &Path) -> Result<String, String> {
    fn json(v: plist::Value) -> Option<serde_json::Value> {
        Some(match v {
            plist::Value::Array(a) => a.into_iter().filter_map(json).collect(),
            plist::Value::Dictionary(d) => serde_json::Value::Object(d.into_iter().filter_map(|(k, v)| Some((k, json(v)?))).collect()),
            plist::Value::String(s) => s.into(),
            plist::Value::Boolean(b) => b.into(),
            _ => return None,
        })
    }
    let read = plist::Value::from_file(file).map_err(|e| format!("Could not decode the .plist file: {e}"))?;
    Ok(json(read).unwrap_or_default().to_string())
}

/// The text of a file the person chose, or what is wrong with it in their words.
pub(crate) fn file_text(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::InvalidData => "This is not a bookmarks file. Choose the .html file your browser exported; if it came in a zip, open that in Finder first.".into(),
        _ => format!("Could not read the file: {e}"),
    })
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
        parse_safari_bookmarks_json(&plist_json(&path)?)?
    } else {
        let filename = path.file_name().and_then(|n| n.to_str()).unwrap_or("bookmarks");
        parse_bookmarks_file_str(filename, &file_text(&path)?)?
    };
    unless_empty(ImportBundle { home: ImportedSpace { bookmarks, ..Default::default() }, ..Default::default() }, "No web bookmarks found in this file.").map(Some)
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
                assert_eq!(got.home.bookmarks[0].title, "Kept");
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
        assert_eq!((got.home.bookmarks.len(), got.unread), (1, vec!["history"]));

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
        assert_eq!(got.home.pins.len(), 1);
        assert_eq!((got.home.pins[0].url.as_str(), got.home.pins[0].folder.as_deref()), ("https://pin.example/", Some("Pinned")));
        assert_eq!(got.home.bookmarks.len(), 1);
        assert_eq!((got.home.bookmarks[0].url.as_str(), got.home.bookmarks[0].folder.as_deref()), ("https://rfc.example/1", Some("Specs")));
        assert_eq!(got.history.len(), 1);
        assert_eq!((got.history[0].url.as_str(), got.history[0].visits, got.history[0].last), ("https://recent.example/", 4, 820_338_481 + 978_307_200));
        assert_eq!(snap(), before, "SearchBrowser files must never be modified");

        // Planted partial failure: corrupt history.json still imports pins & bookmarks and names history as unread.
        std::fs::write(dir.join("history.json"), "{broken json").unwrap();
        let partial = import_browser(BrowserKind::Search, &dir).unwrap();
        assert_eq!((partial.home.pins.len(), partial.home.bookmarks.len(), partial.history.len(), partial.unread), (1, 1, 0, vec!["history"]));

        // Planted partial failure: corrupt pins.json with valid bookmarks and history names only pins as unread.
        std::fs::write(dir.join("pins.json"), "bad json").unwrap();
        std::fs::write(dir.join("history.json"), r#"[{"url":"https://ok.example/","title":"Ok","count":2,"last":820000000.0}]"#).unwrap();
        let partial_pins = import_browser(BrowserKind::Search, &dir).unwrap();
        assert_eq!((partial_pins.home.pins.len(), partial_pins.home.bookmarks.len(), partial_pins.history.len(), partial_pins.unread), (0, 2, 1, vec!["pins"]));

        // Planted partial failure: corrupt bookmarks.json with valid history still imports history and names bookmarks as unread.
        std::fs::remove_file(dir.join("pins.json")).unwrap();
        std::fs::write(dir.join("bookmarks.json"), "not json").unwrap();
        let partial2 = import_browser(BrowserKind::Search, &dir).unwrap();
        assert_eq!((partial2.home.pins.len(), partial2.home.bookmarks.len(), partial2.history.len(), partial2.unread), (0, 0, 1, vec!["bookmarks"]));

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
        assert_eq!(got_all.home.pins.len(), 1);
        assert_eq!(got_all.spaces.len(), 1);
        assert_eq!(got_all.spaces[0].name, "Work");
        assert_eq!(got_all.home.tabs.len(), 1);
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
        assert_eq!(got_multi.home.pins.len(), 1);
        assert_eq!(got_multi.home.pins[0].url, "https://home.example/", "Personal pins route to Personal");
        assert_eq!(got_multi.spaces.len(), 2, "Work and empty Travel both preserved");
        assert_eq!(got_multi.spaces[0].name, "Work");
        assert_eq!(got_multi.spaces[0].pins[0].url, "https://work.example/");
        assert_eq!(got_multi.spaces[1].name, "Travel");
        assert!(got_multi.spaces[1].pins.is_empty());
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
        assert_eq!(got_single.home.pins.len(), 1);
        assert_eq!(got_single.home.pins[0].url, "https://home.example/");
        assert!(got_single.spaces.is_empty(), "single Space never splits pins from Personal");
        let _ = std::fs::remove_dir_all(&single);

        let _ = std::fs::remove_dir_all(&full);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A session file with one tab: address, pinned.
    fn session(tabs: &[(&str, bool)]) -> Vec<u8> {
        let mut out = [b"SNSS".as_slice(), &3i32.to_le_bytes()].concat();
        let mut add = |id: u8, body: Vec<u8>| {
            out.extend(((body.len() + 1) as u16).to_le_bytes());
            out.push(id);
            out.extend(body);
        };
        for (i, (url, pinned)) in tabs.iter().enumerate() {
            let tab = 10 + i as i32;
            add(0, [1i32.to_le_bytes(), tab.to_le_bytes()].concat());
            add(2, [tab.to_le_bytes(), (i as i32).to_le_bytes()].concat());
            let mut page = [0i32, tab, 0, url.len() as i32].iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<_>>();
            page.extend(url.bytes());
            page.resize(page.len().next_multiple_of(4), 0);
            page.extend(0i32.to_le_bytes());
            add(6, page);
            add(12, [&tab.to_le_bytes()[..], &[u8::from(*pinned), 0, 0, 0]].concat());
        }
        out
    }

    fn history(dir: &Path, url: &str, at: u64) {
        let db = Connection::open(dir.join("History")).unwrap();
        db.execute_batch("CREATE TABLE urls(url TEXT, title TEXT, visit_count INTEGER, last_visit_time INTEGER);").unwrap();
        db.execute("INSERT INTO urls VALUES (?1, 'T', 2, ?2)", rusqlite::params![url, ((at + 11_644_473_600) * 1_000_000) as i64]).unwrap();
    }

    #[test]
    fn chromes_other_profiles_become_spaces_and_the_first_in_use_goes_home() {
        let root = profile("profiles");
        for dir in ["Default", "Profile 1", "Profile 2", "Profile 3"] {
            std::fs::create_dir_all(root.join(dir).join("Sessions")).unwrap();
        }
        std::fs::write(root.join("Local State"), r#"{"profile":{"last_used":"Profile 3","info_cache":{"Default":{"name":"Unused"},"Profile 1":{"name":"Me"},"Profile 2":{"name":"Empty"},"Profile 3":{"name":"Old me"}}}}"#).unwrap();
        history(&root.join("Profile 3"), "https://older.example/", 1_700_000_000);
        history(&root.join("Profile 1"), "https://newer.example/", 1_750_000_000);
        std::fs::write(root.join("Profile 3/Bookmarks"), r#"{"roots":{"bookmark_bar":{"type":"folder","name":"Bar","children":[{"type":"url","name":"B","url":"https://b.example/"}]}}}"#).unwrap();
        // The newest file holds an empty window: the one before counts.
        std::fs::write(root.join("Profile 1/Sessions/Session_1"), session(&[("https://pin.example/", true), ("https://tab.example/", false)])).unwrap();
        std::fs::write(root.join("Profile 1/Sessions/Session_2"), session(&[("chrome://newtab/", false)])).unwrap();

        let found = detect_chromium(BrowserKind::Chrome, &root);
        assert_eq!(found.profile_path, Some(root.join("Profile 1")));
        let got = import_browser(BrowserKind::Chrome, &root.join("Profile 1")).unwrap();
        assert_eq!((got.home.pins.len(), got.home.tabs.len(), got.unread.len()), (1, 1, 0));
        assert_eq!(got.spaces.iter().map(|s| (s.name.as_str(), s.kept.len())).collect::<Vec<_>>(), [("Old me", 1)], "a profile with nothing makes no Space");
        assert_eq!(got.history.iter().map(|h| h.url.as_str()).collect::<Vec<_>>(), ["https://newer.example/", "https://older.example/"]);

        // Bookmarks of the signed-in account are in a file of their own.
        std::fs::write(root.join("Profile 1/AccountBookmarks"), r#"{"roots":{"bookmark_bar":{"type":"folder","name":"Bar","children":[{"type":"url","name":"A","url":"https://account.example/"},{"type":"url","name":"JS","url":"javascript:0"}]}}}"#).unwrap();
        let got = import_browser(BrowserKind::Chrome, &root.join("Profile 1")).unwrap();
        assert_eq!((got.home.kept.len(), got.left_out, got.locked.len()), (1, 1, 0));
        assert_eq!(crate::bookmark_import::read_browser_bookmarks(BrowserKind::Chrome, &root.join("Profile 1")).unwrap().total_links(), 1);
        // What Chrome has in its encrypted form only is said: here the bookmarks of this Mac.
        std::fs::write(root.join("Profile 1/EncryptedBookmarks2"), "x").unwrap();
        std::fs::write(root.join("Profile 1/EncryptedAccountBookmarks2"), "x").unwrap();
        assert_eq!(import_browser(BrowserKind::Chrome, &root.join("Profile 1")).unwrap().locked, ["bookmarks"]);
        std::fs::create_dir_all(root.join("Profile 3/Sessions_Encrypted")).unwrap();
        std::fs::write(root.join("Profile 3/Sessions_Encrypted/Session_1"), "x").unwrap();
        assert_eq!(import_browser(BrowserKind::Chrome, &root.join("Profile 1")).unwrap().locked, ["bookmarks", "open tabs"]);

        // Encrypted windows are said, and the rest still comes.
        std::fs::write(root.join("Profile 1/Sessions/Session_2"), [b"SNSS".as_slice(), &5i32.to_le_bytes()].concat()).unwrap();
        std::fs::remove_file(root.join("Profile 1/Sessions/Session_1")).unwrap();
        assert_eq!(import_browser(BrowserKind::Chrome, &root.join("Profile 1")).unwrap().unread, ["open tabs"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn arc_comes_from_its_sidebar_and_its_old_bookmarks_only_where_they_add_something() {
        let arc = profile("arc");
        let dir = arc.join("User Data/Default");
        std::fs::create_dir_all(&dir).unwrap();
        let bookmarks = r#"{"roots":{"bookmark_bar":{"type":"folder","name":"Bookmarks Bar","children":[
            {"type":"url","name":"Kept","url":"https://kept.example/"},{"type":"url","name":"Old","url":"https://old.example/"}]}}}"#;
        std::fs::write(dir.join("Bookmarks"), bookmarks).unwrap();
        let sidebar = r#"{"sidebar":{"containers":[{"spaces":["s",{"id":"s","title":"Studio","containerIDs":["pinned","p"]}],"items":[
            "p",{"id":"p","data":{"itemContainer":{}},"childrenIds":["k"]},"k",{"id":"k","data":{"tab":{"savedURL":"https://kept.example/","savedTitle":"Kept"}},"childrenIds":[]}]}]}}"#;
        std::fs::write(arc.join(ARC_SIDEBAR), sidebar).unwrap();
        std::fs::write(arc.join("StorableArchiveItems.json"), r#"{"items":["a",{"archivedAt":1.0,"sidebarItem":{"data":{"tab":{"savedURL":"https://put-away.example/","savedTitle":"P"}}}}]}"#).unwrap();

        let got = import_browser(BrowserKind::Arc, &dir).unwrap();
        assert_eq!((got.spaces.len(), got.spaces[0].kept.len(), got.archive.len(), got.home.is_empty()), (1, 1, 1, true));
        assert_eq!(got.old.iter().map(|b| (b.title.as_str(), b.folder.as_deref())).collect::<Vec<_>>(), [("Old", Some("Bookmarks Bar"))]);
        let listed = crate::bookmark_import::read_browser_bookmarks(BrowserKind::Arc, &dir).unwrap();
        assert_eq!(listed.folders.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Studio", "Bookmarks Bar"], "Settings lists them too");

        // A sidebar that cannot be read is said, and the bookmarks come as before.
        std::fs::write(arc.join(ARC_SIDEBAR), "{").unwrap();
        let got = import_browser(BrowserKind::Arc, &dir).unwrap();
        assert_eq!((got.unread, got.home.kept.len()), (vec!["Spaces"], 2));
        let _ = std::fs::remove_dir_all(&arc);
    }

    #[test]
    fn a_dated_reading_list_does_not_cost_safaris_bookmarks() {
        let dir = profile("safari-dates");
        let leaf = |t: &str, more: &str| format!("<dict><key>WebBookmarkType</key><string>WebBookmarkTypeLeaf</string><key>URLString</key><string>https://{t}.example/</string><key>URIDictionary</key><dict><key>title</key><string>{t}</string></dict>{more}</dict>");
        let list = |name: &str, leaf: String| format!("<dict><key>Title</key><string>{name}</string><key>Children</key><array>{leaf}</array></dict>");
        let dated = "<key>ReadingList</key><dict><key>DateAdded</key><date>2026-01-02T03:04:05Z</date><key>Sync</key><data>AAEC</data></dict>";
        let src = format!("<plist version=\"1.0\"><dict><key>Children</key><array>{}{}</array></dict></plist>", list("BookmarksBar", leaf("fav", "")), list("com.apple.ReadingList", leaf("later", dated)));
        std::fs::write(dir.join("Bookmarks.plist"), src).unwrap();
        let got = import_browser(BrowserKind::Safari, &dir).unwrap();
        assert!(got.unread.is_empty());
        assert_eq!((got.home.kept[0].title.as_str(), got.home.bookmarks[0].title.as_str(), got.home.bookmarks[0].folder.as_deref()), ("fav", "later", Some("Reading List")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Firefox was started again and not restored: its two newest files hold a blank window.
    #[test]
    fn firefoxs_last_windows_are_found_behind_a_blank_one() {
        let dir = profile("firefox-blank");
        std::fs::create_dir_all(dir.join("sessionstore-backups")).unwrap();
        let write = |name: &str, url: &str, at: u64| {
            let json = format!(r#"{{"windows":[{{"tabs":[{{"entries":[{{"url":"{url}"}}],"index":1}}]}}]}}"#);
            let packed = [b"mozLz40\0".as_slice(), &(json.len() as u32).to_le_bytes(), &[0xf0, (json.len() - 15) as u8], json.as_bytes()].concat();
            let file = dir.join("sessionstore-backups").join(name);
            std::fs::write(&file, packed).unwrap();
            std::fs::File::open(&file).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(at)).unwrap();
        };
        write("recovery.jsonlz4", "about:blank", 3);
        write("recovery.baklz4", "about:blank", 2);
        write("previous.jsonlz4", "https://was-open.example/", 1);
        assert_eq!(firefox_session(&dir).unwrap().0.tabs[0].url, "https://was-open.example/");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `cargo test -p lointain --lib real_browsers -- --ignored --nocapture`: what an import of the
    /// browsers of this Mac would bring, in numbers only. Reads them and writes nothing.
    #[test]
    #[ignore = "reads the browsers of this Mac"]
    fn real_browsers_of_this_mac_in_numbers() {
        // All of them into one Lointain, twice: the second time brings nothing.
        let mut state = State::demo();
        state.b = lointain_core::Browser::new_profile();
        state.dir = profile("real-all");
        for turn in ["first", "second"] {
            for found in detect_browsers().into_iter().filter(|b| b.installed && !b.needs_permission) {
                let Ok(bundle) = import_browser(found.kind, &found.profile_path.unwrap()) else { continue };
                let rest = rest_of(&state, found.kind, &bundle, &load_origins(&state.dir), some_space(&state));
                let said = plan(&state, &rest, &bundle, &load_origins(&state.dir));
                let was = state.b.clone();
                let summary = bring(&mut state, &rest, &bundle);
                println!("{turn} {}: {} | elsewhere {} stay {}", found.kind.short(), summary.parts().into_iter().map(|p| p.1).collect::<Vec<_>>().join(", "), summary.elsewhere, summary.elsewhere_stay);
                assert_eq!((said, state.b.check()), (summary.clone(), vec![]));
                if turn == "second" {
                    assert!(summary.spaces.is_empty() && state.b.same_but_for_page_news(&was));
                }
            }
        }
        println!("Spaces: {}", state.b.spaces.len());
        let _ = std::fs::remove_dir_all(&state.dir);

        for found in detect_browsers().into_iter().filter(|b| b.installed && !b.needs_permission) {
            let start = std::time::Instant::now();
            let bundle = match import_browser(found.kind, &found.profile_path.unwrap()) {
                Ok(b) => b,
                Err(e) => {
                    println!("{}: {e}", found.kind.short());
                    continue;
                }
            };
            let read = start.elapsed();
            let mut b = lointain_core::Browser::new_profile();
            let space = b.active_space;
            let mut origins = Origins::default();
            let (summary, _) = apply_import(&mut b, space, &bundle, &mut origins);
            println!("{}: {} | unread {:?} | read in {read:?}", found.kind.short(), summary.parts().into_iter().map(|p| p.1).collect::<Vec<_>>().join(", "), bundle.unread);
            for sp in &b.spaces {
                println!(
                    "   Space: colour {} | {} pins, {} loose kept, {} folders, {} tabs, {} splits",
                    sp.color.is_some(), sp.pinned.len(), sp.kept.len(), sp.folders.len(), sp.tabs.len(), sp.splits.len()
                );
            }
            assert_eq!(b.check(), Vec::<String>::new());
            let again = apply_import(&mut b, space, &bundle, &mut origins).0;
            assert_eq!(again, ImportSummary { history_added: bundle.history.len(), already: again.already, left_out: again.left_out, ..Default::default() }, "a second time adds nothing");
        }
    }

    /// Each profile has its own logins, so each is a Space, but not one Firefox made and nobody opened.
    #[test]
    fn firefoxs_other_profiles_become_spaces_and_untouched_ones_do_not() {
        let root = profile("firefox-profiles");
        std::fs::write(
            root.join("profiles.ini"),
            "[Profile1]\nName=Client work\nPath=Profiles/b.work\n\n[Profile0]\nName=default-release\nPath=Profiles/a.default-release\n\n[Install1]\nDefault=Profiles/a.default-release\n",
        )
        .unwrap();
        let make = |dir: &str, url: &str, visits: u32| {
            let dir = root.join("Profiles").join(dir);
            std::fs::create_dir_all(&dir).unwrap();
            let db = Connection::open(dir.join("places.sqlite")).unwrap();
            db.execute_batch(PLACES).unwrap();
            db.execute_batch(&format!("INSERT INTO moz_places VALUES (1, '{url}', 'P', {visits}, 1700000000000000); INSERT INTO moz_bookmarks VALUES (10, 2, NULL, 1, 0, 'Folder', 1), (11, 1, 1, 10, 0, 'B', 1);")).unwrap();
            dir
        };
        let main = make("a.default-release", "https://a.example/", 1);
        make("b.work", "https://b.example/", 2);
        make("c.default", "https://support.mozilla.org/kb/get-started", 0);
        assert_eq!(detect_firefox(&root.join("Profiles")).profile_path, Some(main.clone()));
        let got = import_browser(BrowserKind::Firefox, &main).unwrap();
        assert_eq!((got.home.source.as_str(), got.home.bookmarks.len(), got.history.len()), ("firefox/a.default-release", 1, 2));
        assert_eq!(got.spaces.iter().map(|s| (s.source.as_str(), s.name.as_str(), s.bookmarks.len())).collect::<Vec<_>>(), [("firefox/b.work", "Client work", 1)]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
