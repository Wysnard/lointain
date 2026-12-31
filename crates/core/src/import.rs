//! Pure browser migration parsers and merge logic (Chrome, Brave, Arc, Firefox, Safari, Search).
//! Finding the browsers and reading their files is `crates/app/src/migrate.rs`; everything
//! here is deterministic and unit-tested.

use serde_json::Value;

use crate::commands::HistoryEntry;
use crate::model::{Browser, Section, Side, SpaceColor, SpaceId, TabId};

// ---- Browsers, and what comes from one -------------------------------------------------------------

/// Supported browsers for first-run migration on macOS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BrowserKind {
    Chrome,
    Brave,
    Arc,
    Firefox,
    Safari,
    Search,
}

impl BrowserKind {
    pub const ALL: [BrowserKind; 6] = [
        BrowserKind::Chrome,
        BrowserKind::Safari,
        BrowserKind::Arc,
        BrowserKind::Brave,
        BrowserKind::Firefox,
        BrowserKind::Search,
    ];

    pub fn id(self) -> &'static str {
        match self {
            BrowserKind::Chrome => "chrome",
            BrowserKind::Brave => "brave",
            BrowserKind::Arc => "arc",
            BrowserKind::Firefox => "firefox",
            BrowserKind::Safari => "safari",
            BrowserKind::Search => "search",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            BrowserKind::Chrome => "Google Chrome",
            BrowserKind::Brave => "Brave",
            BrowserKind::Arc => "Arc",
            BrowserKind::Firefox => "Firefox",
            BrowserKind::Safari => "Safari",
            BrowserKind::Search => "Search Browser",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            BrowserKind::Chrome => "Chrome",
            BrowserKind::Brave => "Brave",
            BrowserKind::Arc => "Arc",
            BrowserKind::Firefox => "Firefox",
            BrowserKind::Safari => "Safari",
            BrowserKind::Search => "Search Browser",
        }
    }

    /// What an import brings from it, as a person of that browser names it.
    pub fn brings(self) -> &'static str {
        match self {
            BrowserKind::Arc => "Spaces, favorites, folders, tabs, splits and history",
            BrowserKind::Chrome | BrowserKind::Brave => "Profiles, bookmarks, tab groups, open tabs and history",
            BrowserKind::Firefox => "Bookmarks, containers, tab groups, open tabs and history",
            BrowserKind::Safari => "Favorites, bookmarks, Reading List and history",
            BrowserKind::Search => "Pins, folders, open and closed tabs, Spaces, history",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedBookmark {
    pub title: String,
    pub url: String,
    pub folder: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedHistory {
    pub url: String,
    pub title: String,
    pub visits: u32,
    pub last: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedTab {
    pub title: String,
    pub url: String,
}

/// Open tabs that were grouped: a regular folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedGroup {
    pub name: String,
    pub colour: Option<SpaceColor>,
    pub tabs: Vec<ImportedTab>,
}

/// Two pages shown at once, by their addresses: `a` on the left, or on top when `stacked`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedSplit {
    pub a: String,
    pub b: String,
    pub stacked: bool,
}

/// What goes into one Space, each part under the Lointain feature that does the same.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportedSpace {
    /// Empty for the Space the person imports into.
    pub name: String,
    pub colour: Option<SpaceColor>,
    /// Sites pinned in the other browser (Arc's favorites, pinned tabs): pins.
    pub pins: Vec<ImportedBookmark>,
    /// Links always in sight there (Arc's pinned tabs, the bookmarks bar): loose kept links.
    pub kept: Vec<ImportedBookmark>,
    /// Bookmarks by folder: kept folders. One with no folder goes in "Bookmarks".
    pub bookmarks: Vec<ImportedBookmark>,
    /// Groups of open tabs: regular folders.
    pub groups: Vec<ImportedGroup>,
    /// The other open tabs: tabs.
    pub tabs: Vec<ImportedTab>,
    /// Pages of the lists above that were shown side by side: splits.
    pub splits: Vec<ImportedSplit>,
}

impl ImportedSpace {
    pub fn is_empty(&self) -> bool {
        self.pins.is_empty() && self.kept.is_empty() && self.bookmarks.is_empty() && self.groups.is_empty() && self.tabs.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportBundle {
    /// What goes into the Space the person imports into.
    pub home: ImportedSpace,
    /// What had a place of its own there (an Arc or Search Browser Space, another Chrome profile, a
    /// Firefox container) and gets a Space.
    pub spaces: Vec<ImportedSpace>,
    pub history: Vec<ImportedHistory>,
    /// Tabs the browser had put away, saved in a permanent kept folder (`archive_name`).
    pub archive: Vec<ImportedTab>,
    pub archive_name: &'static str,
    /// What the browser has but could not be read: "pins", "bookmarks", "history", "tabs", "archive".
    pub unread: Vec<&'static str>,
}

/// Summary of what was merged into Lointain from an `ImportBundle`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub bookmarks_added: usize,
    pub pinned_added: usize,
    pub history_added: usize,
    pub tabs_added: usize,
    pub archived_added: usize,
    pub spaces_added: usize,
    /// Kept folders and regular folders made.
    pub folders_added: usize,
}

impl ImportSummary {
    /// How much came, part by part in Lointain's own words, leaving out what did not.
    pub fn parts(&self) -> Vec<(Part, String)> {
        let count = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        [
            (Part::Spaces, self.spaces_added, "Space", "Spaces"),
            (Part::Pins, self.pinned_added, "pin", "pins"),
            (Part::Bookmarks, self.bookmarks_added, "kept link", "kept links"),
            (Part::Folders, self.folders_added, "folder", "folders"),
            (Part::Tabs, self.tabs_added, "tab", "tabs"),
            (Part::Archive, self.archived_added, "closed tab", "closed tabs"),
            (Part::History, self.history_added, "page of history", "pages of history"),
        ]
        .into_iter()
        .filter(|p| p.1 > 0)
        .map(|(part, n, one, many)| (part, count(n, one, many)))
        .collect()
    }
}

/// A line of an [`ImportSummary`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Spaces,
    Pins,
    Bookmarks,
    Folders,
    Tabs,
    Archive,
    History,
}

/// True for normal web URLs worth importing (skips internal browser pages, javascript: links,
/// empty hosts, and control/whitespace characters).
pub fn is_importable_url(url: &str) -> bool {
    let u = url.trim();
    if u.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let has_http = u.len() > 8 && u.as_bytes()[..8].eq_ignore_ascii_case(b"https://")
        || u.len() > 7 && u.as_bytes()[..7].eq_ignore_ascii_case(b"http://");
    has_http && crate::url::host_str(u).is_some()
}

// ---- Bookmarks of Chrome, Safari and Firefox -------------------------------------------------------

/// A bookmark as it stood in the other browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedBookmark {
    pub title: String,
    pub url: String,
    /// The folders it is in, outermost first; for a loose one the name of its list, if it has one.
    pub path: Vec<String>,
    /// Loose on the bookmarks bar.
    pub on_bar: bool,
}

/// More links than this on a bookmarks bar go in a kept folder: loose, they would push the tabs out
/// of sight.
pub const LOOSE_BAR_LINKS: usize = 12;

/// Every bookmark under its folder's name.
pub fn by_folder(all: Vec<PlacedBookmark>) -> Vec<ImportedBookmark> {
    label_folders(all.into_iter().map(|b| (b.title, b.url, b.path)).collect())
}

/// Bookmarks as Lointain keeps them: what was loose on the bar, in sight all the time, as loose kept
/// links, and the rest by folder.
pub fn keep_bookmarks(all: Vec<PlacedBookmark>) -> (Vec<ImportedBookmark>, Vec<ImportedBookmark>) {
    if all.iter().filter(|b| b.on_bar).count() > LOOSE_BAR_LINKS {
        return (vec![], by_folder(all));
    }
    let (bar, rest): (Vec<_>, Vec<_>) = all.into_iter().partition(|b| b.on_bar);
    (bar.into_iter().map(|b| ImportedBookmark { title: b.title, url: b.url, folder: None }).collect(), by_folder(rest))
}

/// Parses a Chromium `Bookmarks` JSON file (Chrome, Brave, Arc), each bookmark under its folder.
pub fn parse_chromium_bookmarks(src: &str) -> Result<Vec<ImportedBookmark>, String> {
    place_chromium_bookmarks(src).map(by_folder)
}

/// Parses a Chromium `Bookmarks` JSON file (Chrome, Brave, Arc).
pub fn place_chromium_bookmarks(src: &str) -> Result<Vec<PlacedBookmark>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Chromium bookmarks JSON: {e}"))?;
    let mut out = Vec::new();
    for (key, node) in root.get("roots").and_then(Value::as_object).into_iter().flatten() {
        walk_chromium_node(node, &mut Vec::new(), key == "bookmark_bar", &mut out);
        let list = node.get("name").and_then(Value::as_str).unwrap_or("").trim();
        name_loose(&mut out, list);
    }
    Ok(out)
}

/// Gives the loose bookmarks that have none yet the name of the list they were in.
fn name_loose(out: &mut [PlacedBookmark], list: &str) {
    if !list.is_empty() {
        out.iter_mut().filter(|b| b.path.is_empty()).for_each(|b| b.path.push(list.to_string()));
    }
}

/// Walks the children of `node`, a list of bookmarks or a folder already in `path`.
fn walk_chromium_node(node: &Value, path: &mut Vec<String>, bar: bool, out: &mut Vec<PlacedBookmark>) {
    let title = |n: &Value| n.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if node.get("type").and_then(Value::as_str) == Some("url") {
        if let Some(url) = node.get("url").and_then(Value::as_str)
            && is_importable_url(url)
        {
            out.push(PlacedBookmark { title: title(node), url: url.trim().to_string(), path: path.clone(), on_bar: bar && path.is_empty() });
        }
        return;
    }
    for child in node.get("children").and_then(Value::as_array).into_iter().flatten() {
        let name = title(child);
        let folder = child.get("children").is_some() && !name.is_empty();
        if folder {
            path.push(name);
        }
        walk_chromium_node(child, path, bar, out);
        if folder {
            path.pop();
        }
    }
}

/// Parses Safari's `Bookmarks.plist` after conversion to JSON (`migrate::plist_json`), each
/// bookmark under its folder.
pub fn parse_safari_bookmarks_json(src: &str) -> Result<Vec<ImportedBookmark>, String> {
    place_safari_bookmarks(src).map(by_folder)
}

/// Parses Safari's `Bookmarks.plist` after conversion to JSON.
pub fn place_safari_bookmarks(src: &str) -> Result<Vec<PlacedBookmark>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Safari bookmarks JSON: {e}"))?;
    let mut out = Vec::new();
    for list in root.get("Children").and_then(Value::as_array).into_iter().flatten() {
        // Safari's own lists have names nobody sees.
        let (name, own) = match list.get("Title").and_then(Value::as_str).unwrap_or("").trim() {
            "BookmarksBar" => ("Favorites", true),
            "BookmarksMenu" => ("Bookmarks Menu", true),
            "com.apple.ReadingList" => ("Reading List", true),
            other => (other, false),
        };
        let mut path = if own || name.is_empty() { vec![] } else { vec![name.to_string()] };
        walk_safari_node(list, &mut path, name == "Favorites" && own, &mut out);
        if own {
            name_loose(&mut out, name);
        }
    }
    Ok(out)
}

fn walk_safari_node(node: &Value, path: &mut Vec<String>, bar: bool, out: &mut Vec<PlacedBookmark>) {
    if node.get("WebBookmarkType").and_then(Value::as_str) == Some("WebBookmarkTypeLeaf") {
        if let Some(url) = node.get("URLString").and_then(Value::as_str)
            && is_importable_url(url)
        {
            let title = node.pointer("/URIDictionary/title").and_then(Value::as_str).unwrap_or("").trim().to_string();
            out.push(PlacedBookmark { title, url: url.trim().to_string(), path: path.clone(), on_bar: bar && path.is_empty() });
        }
        return;
    }
    for child in node.get("Children").and_then(Value::as_array).into_iter().flatten() {
        let name = child.get("Title").and_then(Value::as_str).unwrap_or("").trim();
        if !name.is_empty() {
            path.push(name.to_string());
        }
        walk_safari_node(child, path, bar, out);
        if !name.is_empty() {
            path.pop();
        }
    }
}

/// A row of Firefox's `moz_bookmarks`, with the address of its page.
#[derive(Clone, Debug, Default)]
pub struct FirefoxBookmark {
    pub id: i64,
    pub parent: i64,
    pub folder: bool,
    pub title: String,
    pub url: String,
}

/// Puts the rows of `moz_bookmarks`, in the order they are to come, under their folders.
pub fn place_firefox_bookmarks(rows: &[FirefoxBookmark]) -> Vec<PlacedBookmark> {
    let folders: std::collections::HashMap<i64, &FirefoxBookmark> = rows.iter().filter(|r| r.folder).map(|r| (r.id, r)).collect();
    // Firefox's own lists are the folders right under the root, which has no name and no parent.
    let own = |f: &FirefoxBookmark| folders.get(&f.parent).is_some_and(|root| root.parent == 0 && root.title.is_empty());
    let mut out = Vec::new();
    for b in rows.iter().filter(|r| !r.folder && is_importable_url(&r.url)) {
        let (mut path, mut list, mut at) = (Vec::new(), "", b.parent);
        // Never more steps than folders: in a broken file two may each be in the other.
        for _ in 0..folders.len() {
            let Some(f) = folders.get(&at) else { break };
            if own(f) {
                list = f.title.as_str();
                break;
            }
            if !f.title.is_empty() {
                path.push(f.title.clone());
            }
            at = f.parent;
        }
        // Each tag holds its pages a second time.
        if list == "tags" {
            continue;
        }
        path.reverse();
        let on_bar = list == "toolbar" && path.is_empty();
        if path.is_empty() {
            path.extend(match list {
                "toolbar" => Some("Bookmarks Toolbar".to_string()),
                "menu" => Some("Bookmarks Menu".to_string()),
                "unfiled" => Some("Other Bookmarks".to_string()),
                "mobile" => Some("Mobile Bookmarks".to_string()),
                _ => None,
            });
        }
        out.push(PlacedBookmark { title: b.title.clone(), url: b.url.trim().to_string(), path, on_bar });
    }
    out
}

// ---- Search Browser --------------------------------------------------------------------------------

/// Seconds between the Unix epoch (1970-01-01) and Apple's Core Foundation reference date
/// (2001-01-01), used by SearchBrowser (`Date.timeIntervalSinceReferenceDate`) and Safari.
const APPLE_EPOCH_OFFSET: f64 = 978_307_200.0;

/// How many pages of history are brought from another browser, the last visited first.
pub const HISTORY_LIMIT: usize = 20_000;

/// Parses SearchBrowser's `bookmarks.json` (an array of bookmark leaves and recursive folders).
/// When two distinct nested folders share the same leaf name (e.g. `Work > Docs` and
/// `Personal > Docs`), both are disambiguated as `"Work / Docs"` and `"Personal / Docs"`.
pub fn parse_search_bookmarks(src: &str) -> Result<Vec<ImportedBookmark>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Search bookmarks JSON: {e}"))?;
    let Some(items) = root.as_array() else {
        return Err("Invalid Search bookmarks JSON: expected an array".into());
    };
    let mut raw: Vec<(String, String, Vec<String>)> = Vec::new();
    let mut path = Vec::new();
    for item in items {
        walk_search_bookmark(item, &mut path, &mut raw);
    }
    Ok(label_folders(raw))
}

/// Names the folder of each `(title, url, folders)`. Lointain's folders hold no folders, so a nested
/// one goes by its own name, and by its parents' too when another has the same.
pub(crate) fn label_folders(raw: Vec<(String, String, Vec<String>)>) -> Vec<ImportedBookmark> {
    // Build a unique display label for each distinct folder path, climbing ancestors when
    // leaf names collide and preserving the leaf's own name within `MAX_FOLDER_NAME`.
    let distinct_paths: std::collections::BTreeSet<Vec<String>> = raw
        .iter()
        .filter(|(_, _, p)| !p.is_empty())
        .map(|(_, _, p)| p.clone())
        .collect();
    let mut path_labels: std::collections::HashMap<Vec<String>, String> = std::collections::HashMap::new();
    let mut depth_for: std::collections::HashMap<Vec<String>, usize> =
        distinct_paths.iter().map(|p| (p.clone(), 1usize)).collect();
    // Increase suffix depth until all distinct paths have distinct case-insensitive labels (or reach full depth).
    loop {
        let mut by_label: std::collections::HashMap<String, Vec<Vec<String>>> = std::collections::HashMap::new();
        for p in &distinct_paths {
            let d = depth_for[p].min(p.len());
            let label = format_disambiguated_folder(&p[p.len() - d..]);
            by_label.entry(label.to_ascii_lowercase()).or_default().push(p.clone());
        }
        let mut grew = false;
        for group in by_label.values() {
            if group.len() > 1 {
                for p in group {
                    let cur = depth_for[p];
                    if cur < p.len() {
                        depth_for.insert(p.clone(), cur + 1);
                        grew = true;
                    }
                }
            }
        }
        if !grew {
            // Final collision pass: if two shortened labels still collide (e.g. long shared prefixes),
            // append a numeric disambiguator to the parent prefix so the leaf folder name stays intact.
            let mut used: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
            for p in &distinct_paths {
                let d = depth_for[p].min(p.len());
                let base = format_disambiguated_folder(&p[p.len() - d..]);
                let key = base.to_ascii_lowercase();
                let count = used.entry(key).or_insert(0);
                *count += 1;
                let final_label = if *count == 1 {
                    base
                } else {
                    disambiguate_colliding_label(&p[p.len() - d..], *count)
                };
                path_labels.insert(p.clone(), final_label);
            }
            break;
        }
    }
    raw.into_iter()
        .map(|(title, url, p)| {
            let folder = if p.is_empty() { None } else { path_labels.get(&p).cloned() };
            ImportedBookmark { title, url, folder }
        })
        .collect()
}

fn disambiguate_colliding_label(segs: &[String], index: usize) -> String {
    let max = crate::model::MAX_FOLDER_NAME;
    let leaf = segs.last().map(String::as_str).unwrap_or("");
    let suffix = format!(" ({index})");
    if segs.len() <= 1 {
        let keep = max.saturating_sub(suffix.chars().count());
        let head: String = leaf.chars().take(keep).collect();
        return format!("{head}{suffix}");
    }
    let sep = " / ";
    let leaf_len = leaf.chars().count();
    let needed = leaf_len + sep.len() + suffix.chars().count() + 2;
    if needed >= max {
        let keep = max.saturating_sub(suffix.chars().count());
        let head: String = leaf.chars().take(keep).collect();
        return format!("{head}{suffix}");
    }
    let budget = max - leaf_len - sep.len() - suffix.chars().count();
    let parent_joined = segs[..segs.len() - 1].join(" / ");
    let prefix: String = parent_joined.chars().take(budget.saturating_sub(1)).collect();
    format!("{}…{suffix}{sep}{leaf}", prefix.trim_end())
}

/// Joins path segments as `"Parent / Leaf"`, shortening ancestor prefixes first if needed so the
/// leaf folder's own name is preserved within `MAX_FOLDER_NAME`.
fn format_disambiguated_folder(segs: &[String]) -> String {
    let joined = segs.join(" / ");
    let max = crate::model::MAX_FOLDER_NAME;
    if joined.chars().count() <= max || segs.len() <= 1 {
        return joined;
    }
    let leaf = segs.last().unwrap();
    let leaf_len = leaf.chars().count();
    let sep = " / ";
    if leaf_len + sep.len() + 2 >= max {
        return leaf.chars().take(max).collect();
    }
    let budget = max - leaf_len - sep.len();
    let parent_joined = segs[..segs.len() - 1].join(" / ");
    let prefix: String = parent_joined.chars().take(budget.saturating_sub(1)).collect();
    format!("{}…{sep}{leaf}", prefix.trim_end())
}

fn walk_search_bookmark(
    node: &Value,
    path: &mut Vec<String>,
    out: &mut Vec<(String, String, Vec<String>)>,
) {
    if let Some(url) = node.get("url").and_then(Value::as_str)
        && is_importable_url(url)
    {
        let title = node.get("title").and_then(Value::as_str).unwrap_or("").trim().to_string();
        out.push((title, url.trim().to_string(), path.clone()));
    }
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        let name = node
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(n) = name {
            path.push(n.to_string());
        }
        for child in children {
            walk_search_bookmark(child, path, out);
        }
        if name.is_some() {
            path.pop();
        }
    }
}

/// Parses SearchBrowser's `pins.json` (`{ "<space-id>": [{ "home": "...", "title": "..." }] }`),
/// preserving per-space grouping in deterministic space-key order.
pub fn parse_search_pins_by_space(src: &str) -> Result<Vec<(String, Vec<ImportedBookmark>)>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Search pins JSON: {e}"))?;
    let Some(spaces) = root.as_object() else {
        return Err("Invalid Search pins JSON: expected an object".into());
    };
    let mut keys: Vec<&String> = spaces.keys().collect();
    keys.sort();
    let mut groups = Vec::new();
    for key in keys {
        let Some(pins) = spaces.get(key).and_then(Value::as_array) else {
            continue;
        };
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for pin in pins {
            let url = pin.get("home").and_then(Value::as_str).or_else(|| pin.get("url").and_then(Value::as_str));
            if let Some(url) = url
                && is_importable_url(url)
            {
                let trimmed = url.trim().to_string();
                if seen.insert(trimmed.clone()) {
                    let title = pin.get("title").and_then(Value::as_str).unwrap_or("").trim().to_string();
                    out.push(ImportedBookmark {
                        title,
                        url: trimmed,
                        folder: Some("Pinned".to_string()),
                    });
                }
            }
        }
        groups.push((key.clone(), out));
    }
    Ok(groups)
}

/// Parses SearchBrowser's `pins.json` (`{ "<space-id>": [{ "home": "...", "title": "..." }] }`).
/// Returned bookmarks are placed in the `"Pinned"` folder and deduplicated by URL in deterministic
/// space-key order.
pub fn parse_search_pins(src: &str) -> Result<Vec<ImportedBookmark>, String> {
    let groups = parse_search_pins_by_space(src)?;
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (_, pins) in groups {
        for pin in pins {
            if seen.insert(pin.url.clone()) {
                out.push(pin);
            }
        }
    }
    Ok(out)
}

/// Parses SearchBrowser's `session.json` (`{ "tabs": [{ "url": "...", "title": "...", "pinID": "..." }] }`).
/// Skips pinned tabs (which come from `pins.json`), filters to valid web URLs, and deduplicates by URL.
pub fn parse_search_session_tabs(src: &str) -> Result<Vec<ImportedTab>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Search session JSON: {e}"))?;
    let Some(obj) = root.as_object() else {
        return Err("Invalid Search session JSON: expected an object".into());
    };
    let Some(tabs) = obj.get("tabs").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for tab in tabs {
        let is_pinned = tab
            .get("pinID")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
            || tab
                .get("pin")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty());
        if is_pinned {
            continue;
        }
        let Some(url) = tab.get("url").and_then(Value::as_str) else {
            continue;
        };
        if !is_importable_url(url) {
            continue;
        }
        let trimmed = url.trim().to_string();
        if seen.insert(trimmed.clone()) {
            let title = tab.get("title").and_then(Value::as_str).unwrap_or("").trim().to_string();
            out.push(ImportedTab { title, url: trimmed });
        }
    }
    Ok(out)
}

/// Parses SearchBrowser's `archive.json` (`[{ "url": "...", "title": "...", "closed": "..." }]`).
/// Filters to valid web URLs and deduplicates by URL.
pub fn parse_search_archive(src: &str) -> Result<Vec<ImportedTab>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Search archive JSON: {e}"))?;
    let Some(items) = root.as_array() else {
        return Err("Invalid Search archive JSON: expected an array".into());
    };
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for item in items {
        let Some(url) = item.get("url").and_then(Value::as_str) else {
            continue;
        };
        if !is_importable_url(url) {
            continue;
        }
        let trimmed = url.trim().to_string();
        if seen.insert(trimmed.clone()) {
            let title = item.get("title").and_then(Value::as_str).unwrap_or("").trim().to_string();
            out.push(ImportedTab { title, url: trimmed });
        }
    }
    Ok(out)
}

/// Parses SearchBrowser's `spaces.json` (JSON array of `{ "id": "...", "name": "...", "colour": 0 }`).
/// Returns `(id, name, colour)` tuples.
pub fn parse_search_spaces_json(src: &str) -> Result<Vec<(String, String, Option<usize>)>, String> {
    let arr: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Search spaces JSON: {e}"))?;
    let Some(items) = arr.as_array() else {
        return Err("Invalid Search spaces JSON: expected an array".into());
    };
    let mut out = Vec::new();
    for item in items {
        let Some(id) = item.get("id").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let name = item.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let colour = item.get("colour").and_then(Value::as_u64).map(|c| c as usize);
        out.push((id.to_string(), name, colour));
    }
    Ok(out)
}

/// Parses SearchBrowser's `icloud.json` `values.spaces` (base64-encoded JSON array of
/// `{ "id": "...", "name": "...", "colour": 0 }`). Returns `(id, name, colour)` tuples.
pub fn parse_search_spaces(icloud_src: &str) -> Result<Vec<(String, String, Option<usize>)>, String> {
    let root: Value = serde_json::from_str(icloud_src).map_err(|e| format!("Invalid Search icloud JSON: {e}"))?;
    let Some(raw) = root.get("values").and_then(|v| v.get("spaces")).and_then(Value::as_str) else {
        return Ok(Vec::new());
    };
    let decoded = decode_base64(raw).ok_or_else(|| "Invalid base64 in Search icloud spaces".to_string())?;
    let text = String::from_utf8(decoded).map_err(|_| "Non-UTF-8 Search icloud spaces".to_string())?;
    parse_search_spaces_json(&text)
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut buf = Vec::with_capacity(input.len() * 3 / 4);
    let mut val = 0u32;
    let mut bits = 0u32;
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let d = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        val = (val << 6) | d as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            buf.push(((val >> bits) & 0xFF) as u8);
        }
    }
    Some(buf)
}

/// Parses SearchBrowser's `history.json` (`[{ "url": "...", "title": "...", "count": 3, "last": 820338481.0 }]`).
/// Converts Apple `CFAbsoluteTime` timestamps (`+ 978_307_200`) to Unix seconds, sorts newest-first,
/// and caps the result at `limit` entries (use `HISTORY_LIMIT` for standard migration).
pub fn parse_search_history(src: &str, limit: usize) -> Result<Vec<ImportedHistory>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Search history JSON: {e}"))?;
    let Some(items) = root.as_array() else {
        return Err("Invalid Search history JSON: expected an array".into());
    };
    let mut out = Vec::new();
    for item in items {
        let Some(url) = item.get("url").and_then(Value::as_str) else {
            continue;
        };
        if !is_importable_url(url) {
            continue;
        }
        let title = item.get("title").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let visits = item
            .get("count")
            .and_then(Value::as_u64)
            .map(|c| c.clamp(1, u32::MAX as u64) as u32)
            .unwrap_or(1);
        let last = item
            .get("last")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
            .map(|v| {
                let unix = (v + APPLE_EPOCH_OFFSET).floor();
                if unix > 0.0 && unix < u64::MAX as f64 { unix as u64 } else { 0 }
            })
            .unwrap_or(0);
        out.push(ImportedHistory {
            url: url.trim().to_string(),
            title,
            visits,
            last,
        });
    }
    out.sort_by(|a, b| b.last.cmp(&a.last).then_with(|| b.visits.cmp(&a.visits)).then_with(|| a.url.cmp(&b.url)));
    out.truncate(limit);
    Ok(out)
}

// ---- Putting it in its place -----------------------------------------------------------------------

/// When a page was last visited, for one with no visit to date (as old saves' small counters).
const UNDATED: u64 = 1;

fn key_of(url: &str) -> String {
    crate::bookmark_import::canonical_url_key(url)
}

/// Brings what another browser had into Lointain's, and says which pages to merge into its history
/// (the caller does: `session::merge`, and the database).
///
/// - `home` goes into `space`. Everything in `spaces` goes into the Space of its name, or into a new
///   one. When all the browser had was in Spaces and `space` was never used, the first of them
///   takes `space` over rather than leaving it empty beside them.
/// - Nothing is opened, and the active Space and tabs stay. Doing it twice adds nothing twice.
/// - Every page brought is returned for history, so it ranks in the `⌘T` command bar at once. A bookmark has
///   no visit to date, so it goes in as an undated page ("Earlier"): in a full history it never
///   pushes out a real visit.
pub fn apply_import(b: &mut Browser, space: SpaceId, bundle: &ImportBundle) -> (ImportSummary, Vec<HistoryEntry>) {
    let mut summary = ImportSummary::default();
    let mut pages = Vec::new();
    let active_space = b.active_space;

    // `home` has logins of its own, so another profile or container of the same name stays apart.
    let mut claimed: std::collections::HashSet<SpaceId> = std::collections::HashSet::new();
    if !bundle.home.is_empty() {
        claimed.insert(space);
    }
    let before: std::collections::HashSet<SpaceId> = b.spaces.iter().map(|sp| sp.id).collect();
    let named = |b: &Browser, name: &str| b.spaces.iter().find(|sp| !sp.private && sp.name.eq_ignore_ascii_case(name)).map(|sp| sp.id);

    let unused = b.space(space).is_some_and(|sp| sp.is_empty() && sp.folders.is_empty() && !sp.private);
    let takes_over = bundle.home.is_empty()
        && unused
        && bundle.spaces.first().is_some_and(|first| named(b, first.name.trim()).is_none())
        // Only under the name Lointain gave it: one the person named is theirs.
        && b.space(space).is_some_and(|sp| sp.name == "Personal" && !bundle.spaces.iter().any(|s| s.name.trim().eq_ignore_ascii_case(&sp.name)));

    fill_space(b, space, &bundle.home, &mut summary, &mut pages);
    for (i, from) in bundle.spaces.iter().enumerate() {
        let Ok(name) = Browser::normalize_space_name(&from.name) else { continue };
        let target = if i == 0 && takes_over {
            let _ = b.rename_space(space, &name);
            space
        } else {
            // Two of the same name stay two, "Work" and "Work 2", and are found again the next time.
            let mut n = 1usize;
            loop {
                let candidate = if n == 1 { name.clone() } else { format!("{name} {n}") };
                match named(b, &candidate) {
                    Some(id) if before.contains(&id) && !claimed.contains(&id) => break id,
                    Some(_) => n += 1,
                    None => {
                        summary.spaces_added += 1;
                        break b.new_space_background(&candidate);
                    }
                }
            }
        };
        claimed.insert(target);
        // A colour the person chose here stays: only one still as Lointain gave it changes.
        let given = match b.normal_space_order().iter().position(|id| *id == target) {
            Some(0) => crate::theme::DEFAULT_SPACE_HUE,
            at => at.unwrap_or_default(),
        };
        let new = !before.contains(&target);
        let plain = b.space(target).is_some_and(|sp| sp.is_empty() && sp.folders.is_empty() && sp.color.is_none() && (new || sp.hue == given));
        if plain && let Some(colour) = &from.colour {
            let _ = b.set_color(target, colour.clone());
        }
        fill_space(b, target, from, &mut summary, &mut pages);
    }

    // What the browser had put away -> a permanent kept folder, so that the shelf's 30 days never
    // delete it silently.
    if !bundle.archive.is_empty() {
        let name = if bundle.archive_name.is_empty() { "Archive" } else { bundle.archive_name };
        let links = bundle
            .archive
            .iter()
            .map(|t| ImportedBookmark { title: t.title.clone(), url: t.url.clone(), folder: Some(name.to_string()) })
            .collect();
        let preview = crate::bookmark_import::group_bookmarks(links);
        if let Ok(outcome) = crate::bookmark_import::apply_bookmark_import(b, space, "Import", &preview) {
            summary.archived_added += outcome.links_added;
        }
    }
    b.active_space = active_space;

    // History entries (preserving visit counts and timestamps).
    for item in &bundle.history {
        if !is_importable_url(&item.url) {
            continue;
        }
        pages.push(HistoryEntry { url: item.url.clone(), title: item.title.clone(), visits: item.visits, last: item.last.max(UNDATED) });
        summary.history_added += 1;
    }

    (summary, pages)
}

/// Adds to `space` what it does not have yet, and leaves its active tab as it was.
fn fill_space(b: &mut Browser, space: SpaceId, from: &ImportedSpace, summary: &mut ImportSummary, pages: &mut Vec<HistoryEntry>) {
    let Some(sp) = b.space(space) else { return };
    let active = sp.active;
    let keys = |b: &Browser, ids: &mut dyn Iterator<Item = TabId>| -> std::collections::HashSet<String> {
        ids.filter_map(|id| b.tab(id)).map(|t| key_of(&t.url)).collect()
    };
    let there = keys(b, &mut sp.ordered());
    // Compared with pins only: a page already kept in a folder can still become a pin.
    let mut pinned = keys(b, &mut sp.pinned.iter().copied());
    let mut open = there.clone();
    let mut note = |title: &str, url: &str| {
        let ok = is_importable_url(url);
        if ok {
            pages.push(HistoryEntry { url: url.to_string(), title: title.to_string(), visits: 1, last: UNDATED });
        }
        ok
    };
    let settle = |b: &mut Browser, id: TabId, title: &str| {
        if let Some(t) = b.tab_mut(id) {
            t.title = title.to_string();
            t.loading = false;
        }
    };

    for pin in &from.pins {
        if note(&pin.title, &pin.url) && pinned.insert(key_of(&pin.url)) {
            open.insert(key_of(&pin.url));
            if let Ok(id) = b.new_tab(space, &pin.url) {
                settle(b, id, &pin.title);
                summary.pinned_added += usize::from(b.pin(id).is_ok());
            }
        }
    }
    for link in &from.kept {
        if note(&link.title, &link.url) && !b.has_kept_url(space, &link.url) {
            summary.bookmarks_added += usize::from(b.add_kept_link(space, &link.url, &link.title, None, None).is_ok());
        }
    }
    let bookmarks: Vec<ImportedBookmark> = from.bookmarks.iter().filter(|bm| note(&bm.title, &bm.url)).cloned().collect();
    let preview = crate::bookmark_import::group_bookmarks(bookmarks);
    if let Ok(outcome) = crate::bookmark_import::apply_bookmark_import(b, space, "Import", &preview) {
        summary.bookmarks_added += outcome.links_added;
        summary.folders_added += outcome.folders_created;
    }

    // Folders of another import may take more tabs; two of this one never mix.
    let mut free: Vec<_> = b
        .space(space)
        .into_iter()
        .flat_map(|sp| sp.folders_in(Section::Regular).filter(|f| f.owner.is_none()).map(|f| (f.id, f.name.clone())))
        .collect();
    for group in &from.groups {
        let fresh: Vec<&ImportedTab> = group.tabs.iter().filter(|t| note(&t.title, &t.url) && open.insert(key_of(&t.url))).collect();
        if fresh.is_empty() {
            continue;
        }
        let (fid, unfolded) = match free.iter().position(|(_, name)| name.eq_ignore_ascii_case(group.name.trim())) {
            Some(i) => {
                let (fid, _) = free.swap_remove(i);
                (fid, b.space(space).and_then(|sp| sp.folder(fid)).is_some_and(|f| f.open))
            }
            None => {
                let name = crate::bookmark_import::unique_import_folder_name(b, space, &crate::bookmark_import::normalize_folder_label(Some(&group.name)));
                let Ok(fid) = b.create_folder(space, &name, Section::Regular, &[]) else { continue };
                let _ = b.set_folder_color(space, fid, group.colour.clone());
                summary.folders_added += 1;
                (fid, false)
            }
        };
        for tab in fresh {
            if let Ok(id) = b.new_tab_in_folder(space, fid, &tab.url) {
                settle(b, id, &tab.title);
                summary.tabs_added += 1;
            }
        }
        let _ = b.set_folder_open(space, fid, unfolded);
    }
    // After the active tab, in their order; not focused.
    for tab in &from.tabs {
        if note(&tab.title, &tab.url)
            && open.insert(key_of(&tab.url))
            && let Ok(id) = b.new_tab(space, &tab.url)
        {
            settle(b, id, &tab.title);
            summary.tabs_added += 1;
        }
    }
    for split in &from.splits {
        // Only between tabs that came now: a pair the person has taken apart since stays apart.
        let find = |url: &str| {
            let key = key_of(url);
            let sp = b.space(space).filter(|_| !there.contains(&key))?;
            sp.ordered().find(|&id| b.tab(id).is_some_and(|t| key_of(&t.url) == key) && sp.split_of(id).is_none())
        };
        if let (Some(one), Some(two)) = (find(&split.a), find(&split.b)) {
            let side = if split.stacked { Side::Bottom } else { Side::Right };
            let _ = b.split(one, two, side);
        }
    }
    if let Some(sp) = b.spaces.iter_mut().find(|sp| sp.id == space) {
        sp.active = active;
    }
}

// ---- Tests -----------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session;

    #[test]
    fn parses_chromium_bookmarks_recursively_and_skips_internal_urls() {
        let json = r#"{
            "roots": {
                "bookmark_bar": {
                    "name": "Bookmarks Bar",
                    "type": "folder",
                    "children": [
                        { "type": "url", "name": "Rust", "url": "https://www.rust-lang.org/" },
                        { "type": "url", "name": "Settings", "url": "chrome://settings" },
                        {
                            "type": "folder",
                            "name": "Reading",
                            "children": [
                                { "type": "url", "name": "HN", "url": "https://news.ycombinator.com/" }
                            ]
                        }
                    ]
                }
            }
        }"#;
        let bms = parse_chromium_bookmarks(json).unwrap();
        assert_eq!(bms.len(), 2);
        assert_eq!(bms[0].title, "Rust");
        assert_eq!(bms[0].folder.as_deref(), Some("Bookmarks Bar"));
        assert_eq!(bms[1].title, "HN");
        assert_eq!(bms[1].folder.as_deref(), Some("Reading"));
    }

    #[test]
    fn is_importable_url_rejects_control_whitespace_and_non_web_schemes() {
        assert!(is_importable_url("https://example.com/path?a=1"));
        assert!(is_importable_url("  HTTP://EXAMPLE.COM/  "));
        assert!(!is_importable_url("https://example.com/\nfoo"), "newline must be rejected");
        assert!(!is_importable_url("https://example.com/a\tb"), "tab must be rejected");
        assert!(!is_importable_url("https://example.com/a b"), "embedded space must be rejected");
        assert!(!is_importable_url("https://example.com/\u{0007}"), "control char must be rejected");
        assert!(!is_importable_url("javascript:alert(1)"));
        assert!(!is_importable_url("chrome://settings"));
        assert!(!is_importable_url("https://"));
    }

    #[test]
    fn parses_safari_bookmarks_json() {
        let json = r#"{
            "WebBookmarkType": "WebBookmarkTypeList",
            "Children": [
                {
                    "WebBookmarkType": "WebBookmarkTypeList",
                    "Title": "BookmarksBar",
                    "Children": [
                        {
                            "WebBookmarkType": "WebBookmarkTypeLeaf",
                            "URLString": "https://developer.apple.com/",
                            "URIDictionary": { "title": "Apple Developer" }
                        },
                        {
                            "WebBookmarkType": "WebBookmarkTypeLeaf",
                            "URLString": "javascript:void(0)",
                            "URIDictionary": { "title": "Bookmarklet" }
                        }
                    ]
                }
            ]
        }"#;
        let bms = parse_safari_bookmarks_json(json).unwrap();
        assert_eq!(bms.len(), 1);
        assert_eq!(bms[0].title, "Apple Developer");
        assert_eq!(bms[0].url, "https://developer.apple.com/");
    }

    #[test]
    fn merges_history_with_bookmarks() {
        let mut b = Browser::new("Personal");
        let sp = b.active_space;
        let mut h = Vec::new();
        let bundle = ImportBundle {
            home: ImportedSpace {
                kept: vec![
                    ImportedBookmark { title: "Rust".into(), url: "https://www.rust-lang.org/".into(), folder: None },
                    ImportedBookmark { title: "Docs".into(), url: "https://docs.rs/".into(), folder: None },
                ],
                ..Default::default()
            },
            history: vec![ImportedHistory { url: "https://github.com/".into(), title: "GitHub".into(), visits: 12, last: 1_700_000_000 }],
            ..Default::default()
        };
        let (summary, pages) = apply_import(&mut b, sp, &bundle);
        session::merge(&mut h, pages);
        assert_eq!(summary.bookmarks_added, 2);
        assert_eq!(summary.pinned_added, 0, "never invents pins");
        assert_eq!(summary.history_added, 1);
        assert_eq!(b.current().kept.len(), 2);
        assert!(h.iter().any(|x| x.url == "https://github.com/" && x.visits == 12));
    }

    /// Importing goes by the same rule as browsing: only the oldest pages beyond the cap go, and
    /// a bookmark, which nobody visited here, never takes the place of a visit.
    #[test]
    fn an_import_over_a_full_history_keeps_every_visit_newer_than_what_it_brings() {
        let cap = session::HISTORY_CAP;
        let full: Vec<HistoryEntry> = (0..cap as u64)
            .map(|i| HistoryEntry { url: format!("https://visited.example/{i}"), title: String::new(), visits: 3, last: 1_797_000_000 + i })
            .collect();
        let bundle = ImportBundle {
            home: ImportedSpace {
                bookmarks: vec![
                    ImportedBookmark { title: "New".into(), url: "https://bookmark.example/".into(), folder: None },
                    ImportedBookmark { title: "Known".into(), url: "https://visited.example/7".into(), folder: None },
                ],
                ..Default::default()
            },
            history: vec![
                ImportedHistory { url: "https://newer.example/".into(), title: "Newer".into(), visits: 2, last: 1_798_000_000 },
                ImportedHistory { url: "https://older.example/".into(), title: "Older".into(), visits: 9, last: 1_600_000_000 },
                ImportedHistory { url: "https://visited.example/9".into(), title: "Seen elsewhere".into(), visits: 1, last: 1_600_000_000 },
            ],
            ..Default::default()
        };
        let mut b = Browser::new("Personal");
        let sp = b.active_space;
        let mut h = full.clone();
        session::merge(&mut h, apply_import(&mut b, sp, &bundle).1);
        assert_eq!(h.len(), cap, "an import never cuts history below what browsing keeps");
        let has = |u: &str| h.iter().any(|x| x.url == u);
        assert!(has("https://newer.example/") && !has("https://visited.example/0"), "one newer visit takes the oldest one's place");
        assert!(has("https://visited.example/1"), "and only that one's");
        assert!(!has("https://older.example/") && !has("https://bookmark.example/"));
        for u in ["https://visited.example/7", "https://visited.example/9"] {
            let was = full.iter().find(|x| x.url == u).unwrap();
            let now = h.iter().find(|x| x.url == u).unwrap();
            assert_eq!((now.last, now.visits), (was.last, was.visits), "{u}: an import does not make a visit newer, older or more frequent");
        }
    }

    #[test]
    fn parses_search_bookmarks_recursively_and_skips_non_web_urls() {
        let json = r#"[
            { "id": "1", "title": "Root Link", "url": "https://root.example/" },
            { "id": "2", "title": "Bad", "url": "javascript:alert(1)" },
            {
                "id": "3",
                "title": "Work",
                "children": [
                    { "id": "4", "title": "Docs", "url": "https://docs.example/" },
                    {
                        "id": "5",
                        "title": "Deep",
                        "children": [
                            {
                                "id": "6",
                                "title": "Nested",
                                "children": [
                                    { "id": "7", "title": "Leaf", "url": "https://leaf.example/a" }
                                ]
                            }
                        ]
                    }
                ]
            }
        ]"#;
        let bms = parse_search_bookmarks(json).unwrap();
        assert_eq!(bms.len(), 3);
        assert_eq!((bms[0].title.as_str(), bms[0].folder.as_deref()), ("Root Link", None));
        assert_eq!((bms[1].title.as_str(), bms[1].folder.as_deref()), ("Docs", Some("Work")));
        assert_eq!((bms[2].title.as_str(), bms[2].folder.as_deref()), ("Leaf", Some("Nested")));
        assert!(parse_search_bookmarks(r#"{"not":"an array"}"#).is_err());

        // Duplicate nested folder names are disambiguated with their parent folder.
        let dup_json = r#"[
            { "id": "w", "title": "Work", "children": [
                { "id": "wd", "title": "Docs", "children": [{ "id": "1", "title": "A", "url": "https://a.example/" }] }
            ]},
            { "id": "p", "title": "Personal", "children": [
                { "id": "pd", "title": "Docs", "children": [{ "id": "2", "title": "B", "url": "https://b.example/" }] }
            ]}
        ]"#;
        let dups = parse_search_bookmarks(dup_json).unwrap();
        assert_eq!(dups[0].folder.as_deref(), Some("Work / Docs"));
        assert_eq!(dups[1].folder.as_deref(), Some("Personal / Docs"));

        // 3-level collisions climb ancestors until distinct, and long parents preserve the leaf name.
        let deep_dup = r#"[
            { "id": "c", "title": "Clients", "children": [
                { "id": "a1", "title": "Acme", "children": [
                    { "id": "d1", "title": "Docs", "children": [{ "id": "1", "title": "C", "url": "https://c.example/" }] }
                ]}
            ]},
            { "id": "ar", "title": "Archive", "children": [
                { "id": "a2", "title": "Acme", "children": [
                    { "id": "d2", "title": "Docs", "children": [{ "id": "2", "title": "A", "url": "https://ar.example/" }] }
                ]}
            ]},
            { "id": "l1", "title": "International partnerships team alpha", "children": [
                { "id": "k1", "title": "Contracts", "children": [{ "id": "3", "title": "K1", "url": "https://k1.example/" }] }
            ]},
            { "id": "l2", "title": "International partnerships office beta", "children": [
                { "id": "k2", "title": "Contracts", "children": [{ "id": "4", "title": "K2", "url": "https://k2.example/" }] }
            ]}
        ]"#;
        let deep_bms = parse_search_bookmarks(deep_dup).unwrap();
        assert_ne!(deep_bms[0].folder, deep_bms[1].folder, "3-level colliding folders must stay distinct");
        assert!(deep_bms[0].folder.as_deref().unwrap().ends_with("Docs"));
        assert!(deep_bms[1].folder.as_deref().unwrap().ends_with("Docs"));
        assert!(deep_bms[2].folder.as_deref().unwrap().ends_with("Contracts"), "leaf folder name must be preserved");
        assert!(deep_bms[3].folder.as_deref().unwrap().ends_with("Contracts"), "leaf folder name must be preserved");
        assert_ne!(deep_bms[2].folder, deep_bms[3].folder, "long colliding parent names must still produce distinct folder names");
    }

    #[test]
    fn parses_search_session_tabs_archive_and_icloud_spaces_and_applies_them() {
        let session_json = r#"{
            "tabs": [
                { "url": "https://pin.example/", "title": "Pin", "pinID": "p1", "pin": "P" },
                { "url": "https://open1.example/", "title": "Open 1", "pinID": "" },
                { "url": "https://open1.example/", "title": "Open 1 Dup" },
                { "url": "chrome://settings", "title": "Internal" },
                { "url": "https://open2.example/", "title": "Open 2" }
            ],
            "active": 1
        }"#;
        let tabs = parse_search_session_tabs(session_json).unwrap();
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].url, "https://open1.example/");
        assert_eq!(tabs[1].url, "https://open2.example/");

        let archive_json = r#"[
            { "id": "1", "url": "https://closed1.example/", "title": "Closed 1", "closed": "2026-12-26T22:29:25Z" },
            { "id": "2", "url": "javascript:void(0)", "title": "Bad", "closed": "2026-12-26T22:29:25Z" }
        ]"#;
        let archive = parse_search_archive(archive_json).unwrap();
        assert_eq!(archive.len(), 1);
        assert_eq!(archive[0].url, "https://closed1.example/");

        // Base64 of `[{"id":"s1","name":"Personal","colour":0},{"id":"s2","name":"Work","colour":2}]`
        let icloud_json = r#"{"values":{"spaces":"W3siaWQiOiJzMSIsIm5hbWUiOiJQZXJzb25hbCIsImNvbG91ciI6MH0seyJpZCI6InMyIiwibmFtZSI6IldvcmsiLCJjb2xvdXIiOjJ9XQ=="}}"#;
        let spaces = parse_search_spaces(icloud_json).unwrap();
        assert_eq!(spaces.len(), 2);
        assert_eq!(spaces[1], ("s2".into(), "Work".into(), Some(2)));

        let mut b = Browser::new("Personal");
        let sp = b.active_space;
        let active_before = b.current().active;
        let bundle = ImportBundle {
            home: ImportedSpace {
                pins: vec![ImportedBookmark { title: "Pin".into(), url: "https://pin.example/".into(), folder: Some("Pinned".into()) }],
                tabs,
                ..Default::default()
            },
            archive,
            archive_name: "Search Browser Archive",
            spaces: vec![ImportedSpace {
                name: "Work".into(),
                pins: vec![ImportedBookmark { title: "Work Pin".into(), url: "https://work.example/".into(), folder: Some("Pinned".into()) }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let (sum, _) = apply_import(&mut b, sp, &bundle);
        assert_eq!((sum.pinned_added, sum.tabs_added, sum.archived_added, sum.spaces_added), (2, 2, 1, 1));
        assert_eq!(b.active_space, sp, "active space stays on target space");
        assert_eq!(b.current().active, active_before, "active tab stays unchanged");
        assert!(b.current().folders.iter().any(|f| f.name == "Search Browser Archive"), "archive.json lands in a permanent kept folder");
        assert!(b.archived_folders.is_empty(), "archived tabs are not put on the auto-expiring 30-day Shelf");
        let work_sp = b.spaces.iter().find(|s| s.name == "Work").expect("Work space created");
        assert_eq!(work_sp.pinned.len(), 1);
        assert_eq!(work_sp.active, None, "extra Space active tab stays unset rather than jumping to last pin");

        // Retrying the exact same import must be idempotent (zero duplicate pins, bookmarks, tabs, archived links, or Spaces).
        let (sum_retry, _) = apply_import(&mut b, sp, &bundle);
        assert_eq!(
            (sum_retry.pinned_added, sum_retry.bookmarks_added, sum_retry.tabs_added, sum_retry.archived_added, sum_retry.spaces_added),
            (0, 0, 0, 0, 0)
        );
        assert_eq!(b.current().folders.iter().filter(|f| f.name == "Search Browser Archive").count(), 1);
    }

    #[test]
    fn parses_search_pins_across_spaces_and_deduplicates() {
        let json = r#"{
            "space-b": [
                { "id": "p2", "home": "https://dup.example/", "title": "Dup B", "letter": "D", "titled": true },
                { "id": "p3", "home": "https://b.example/", "title": "Beta", "letter": "B", "titled": true }
            ],
            "space-a": [
                { "id": "p1", "home": "https://dup.example/", "title": "Dup A", "letter": "D", "titled": true },
                { "id": "p4", "home": "about:blank", "title": "Blank" }
            ]
        }"#;
        let pins = parse_search_pins(json).unwrap();
        assert_eq!(pins.len(), 2);
        assert_eq!((pins[0].title.as_str(), pins[0].url.as_str(), pins[0].folder.as_deref()), ("Dup A", "https://dup.example/", Some("Pinned")));
        assert_eq!((pins[1].title.as_str(), pins[1].url.as_str(), pins[1].folder.as_deref()), ("Beta", "https://b.example/", Some("Pinned")));
        assert!(parse_search_pins("[]").is_err());
    }

    #[test]
    fn parses_search_history_converts_apple_epoch_sorts_and_caps() {
        let json = r#"[
            { "key": "a", "url": "https://older.example/", "title": "Older", "count": 2, "last": 800000000.9 },
            { "key": "b", "url": "https://newest.example/", "title": "Newest", "count": 0, "last": 820338481.5 },
            { "key": "c", "url": "chrome://settings", "title": "Internal", "count": 9, "last": 900000000.0 },
            { "key": "d", "url": "https://mid.example/", "title": "Mid", "count": 7, "last": 810000000.0 }
        ]"#;
        let h = parse_search_history(json, 2).unwrap();
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].url, "https://newest.example/");
        assert_eq!(h[0].visits, 1, "zero count clamps to 1");
        assert_eq!(h[0].last, 820_338_481 + 978_307_200, "Apple CFAbsoluteTime + 978307200 = Unix seconds");
        assert_eq!(h[1].url, "https://mid.example/");
        assert_eq!(h[1].visits, 7);
        assert!(parse_search_history("{}", 300).is_err());
    }

    #[test]
    fn apply_import_pins_all_explicit_pins_creates_kept_folders_and_preserves_active_tab() {
        // 1 explicit pin + 5 bookmarks -> only the 1 explicit pin is pinned, all 5 bookmarks land in kept folders,
        // and the active tab stays as it was before import.
        let mut b = Browser::new("Personal");
        let sp = b.active_space;
        let active_before = b.current().active;
        let bundle_one = ImportBundle {
            home: ImportedSpace {
                pins: vec![ImportedBookmark { title: "Only Pin".into(), url: "https://pin.example/1".into(), folder: Some("Pinned".into()) }],
                bookmarks: (1..=5)
                    .map(|i| ImportedBookmark { title: format!("BM {i}"), url: format!("https://bm.example/{i}"), folder: Some("Reading".into()) })
                    .collect(),
                ..Default::default()
            },
            ..Default::default()
        };
        let (sum1, _) = apply_import(&mut b, sp, &bundle_one);
        assert_eq!(sum1.pinned_added, 1);
        assert_eq!(sum1.bookmarks_added, 5);
        assert_eq!(b.current().pinned.len(), 1);
        assert_eq!(b.current().folders.len(), 1, "bookmarks become kept folders in the sidebar");
        assert_eq!(b.current().folders[0].name, "Reading");
        assert_eq!(b.current().active, active_before, "active tab is preserved after import");

        // 9 explicit pins -> all 9 are pinned.
        let mut b9 = Browser::new("Personal");
        let sp9 = b9.active_space;
        let bundle_nine = ImportBundle {
            home: ImportedSpace {
                pins: (1..=9)
                    .map(|i| ImportedBookmark { title: format!("Pin {i}"), url: format!("https://pin.example/{i}"), folder: Some("Pinned".into()) })
                    .collect(),
                ..Default::default()
            },
            ..Default::default()
        };
        let (sum9, _) = apply_import(&mut b9, sp9, &bundle_nine);
        assert_eq!(sum9.pinned_added, 9);
        assert_eq!(sum9.bookmarks_added, 0);
        assert_eq!(b9.current().pinned.len(), 9);

        // No pins + loose bookmarks + duplicate URLs across folders:
        // zero invented pins, loose bookmarks land in "Bookmarks" folder, and bookmarks_added counts only
        // actually added unique links.
        let mut b0 = Browser::new("Personal");
        let sp0 = b0.active_space;
        let bundle_nopins = ImportBundle {
            home: ImportedSpace { bookmarks: vec![
                ImportedBookmark { title: "Loose 1".into(), url: "https://loose.example/1".into(), folder: None },
                ImportedBookmark { title: "Loose 2".into(), url: "https://loose.example/2".into(), folder: None },
                ImportedBookmark { title: "Dup A".into(), url: "https://dup.example/".into(), folder: Some("A".into()) },
                ImportedBookmark { title: "Dup B".into(), url: "https://dup.example/".into(), folder: Some("B".into()) },
            ], ..Default::default() },
            ..Default::default()
        };
        let (sum0, _) = apply_import(&mut b0, sp0, &bundle_nopins);
        assert_eq!(sum0.pinned_added, 0, "never invent pins");
        assert_eq!(sum0.bookmarks_added, 3, "only unique links added to sidebar are counted");
        assert!(b0.current().pinned.is_empty());
        assert!(b0.current().folders.iter().any(|f| f.name == "Bookmarks"), "loose bookmarks land in Bookmarks folder");
    }

    fn link(url: &str) -> ImportedBookmark {
        ImportedBookmark { title: url.into(), url: format!("https://{url}.example/"), folder: None }
    }
    fn open(url: &str) -> ImportedTab {
        ImportedTab { title: url.into(), url: format!("https://{url}.example/") }
    }
    fn titles<'a>(b: &Browser, ids: impl IntoIterator<Item = &'a TabId>) -> Vec<String> {
        ids.into_iter().map(|&id| b.tab(id).unwrap().title.clone()).collect()
    }

    /// Every kind of thing lands under the feature that does the same, nothing is opened or
    /// selected, and doing it twice adds nothing.
    #[test]
    fn each_part_of_a_space_lands_under_the_feature_that_does_the_same() {
        let own = |hex: &str| Some(SpaceColor::Own(hex.into()));
        let bundle = ImportBundle {
            spaces: vec![
                ImportedSpace {
                    name: "Studio".into(),
                    colour: own("#ff8000"),
                    pins: vec![link("mail")],
                    kept: vec![link("board"), link("chat")],
                    bookmarks: vec![ImportedBookmark { folder: Some("Specs".into()), ..link("rfc") }],
                    groups: vec![
                        ImportedGroup { name: "Trip".into(), colour: Some(SpaceColor::Palette(2)), tabs: vec![open("train"), open("hotel")] },
                        ImportedGroup { name: "Trip".into(), colour: None, tabs: vec![open("boat")] },
                    ],
                    tabs: vec![open("one"), open("two")],
                    splits: vec![ImportedSplit { a: open("one").url, b: open("two").url, stacked: true }],
                },
                ImportedSpace { name: "Home".into(), tabs: vec![open("one")], ..Default::default() },
                ImportedSpace { name: "Home".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        let mut b = Browser::new_profile();
        let first = b.active_space;
        let (sum, pages) = apply_import(&mut b, first, &bundle);
        let names = |b: &Browser| b.spaces.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&b), ["Studio", "Work", "Home", "Home 2"], "the unused first Space is taken over, not left empty");
        assert_eq!((sum.spaces_added, sum.pinned_added, sum.bookmarks_added, sum.tabs_added, sum.folders_added), (2, 1, 3, 6, 3));
        let sp = b.space(first).unwrap();
        assert_eq!(sp.color.as_deref(), Some("#ff8000"));
        assert_eq!((titles(&b, &sp.pinned), titles(&b, &sp.kept), titles(&b, &sp.tabs)), (vec!["mail".to_string()], vec!["board".into(), "chat".into()], vec!["one".into(), "two".into()]));
        let folders: Vec<_> = sp.folders.iter().map(|f| (f.name.as_str(), f.section, f.color.clone(), f.open, titles(&b, &f.tabs))).collect();
        assert_eq!(
            folders,
            [
                ("Specs", Section::Kept, None, false, vec!["rfc".to_string()]),
                ("Trip", Section::Regular, Some(SpaceColor::Palette(2)), false, vec!["train".into(), "hotel".into()]),
                ("Trip (2)", Section::Regular, None, false, vec!["boat".into()]),
            ]
        );
        assert_eq!(sp.splits.len(), 1);
        assert_eq!((sp.splits[0].a, sp.splits[0].b, sp.splits[0].axis), (sp.tabs[0], sp.tabs[1], crate::model::Axis::Column));
        assert_eq!((b.active_space, b.active_tab()), (first, None));
        assert!(b.tabs.values().all(|t| !t.loading));
        assert_eq!(pages.len(), 10);
        assert_eq!(b.check(), Vec::<String>::new());

        let once = b.clone();
        assert_eq!(apply_import(&mut b, first, &bundle).0, ImportSummary::default());
        assert!(b.same_but_for_page_news(&once), "a second time changes nothing");
    }

    #[test]
    fn a_space_in_use_keeps_its_name_its_colour_and_its_tabs() {
        let mut b = Browser::new("Personal");
        let first = b.active_space;
        let mine = b.new_tab(first, "https://mine.example/").unwrap();
        let work = b.new_space_background("Work");
        b.set_color(work, SpaceColor::Own("#123456".into())).unwrap();
        let bundle = ImportBundle {
            spaces: vec![
                ImportedSpace { name: "Studio".into(), tabs: vec![open("a")], ..Default::default() },
                ImportedSpace { name: "work".into(), colour: Some(SpaceColor::Palette(3)), kept: vec![link("k")], ..Default::default() },
            ],
            ..Default::default()
        };
        apply_import(&mut b, first, &bundle);
        assert_eq!(b.spaces.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Personal", "Work", "Studio"]);
        assert_eq!((b.current().tabs.clone(), b.current().active), (vec![mine], Some(mine)));
        assert_eq!((b.space(work).unwrap().color.as_deref(), b.space(work).unwrap().kept.len()), (Some("#123456"), 1));
    }

    #[test]
    fn a_profile_named_like_the_space_imported_into_stays_apart_and_chosen_colours_stay() {
        let own = Some(SpaceColor::Own("#ff8000".into()));
        let bundle = ImportBundle {
            home: ImportedSpace { tabs: vec![open("work")], ..Default::default() },
            spaces: vec![
                ImportedSpace { name: "Personal".into(), tabs: vec![open("mine")], ..Default::default() },
                ImportedSpace { name: "Work".into(), colour: own.clone(), ..Default::default() },
            ],
            ..Default::default()
        };
        let mut b = Browser::new_profile();
        let (first, work) = (b.active_space, b.spaces[1].id);
        let mut picked = b.clone();
        apply_import(&mut b, first, &bundle);
        let once = b.clone();
        apply_import(&mut b, first, &bundle);
        assert!(b.same_but_for_page_news(&once));
        assert_eq!(b.spaces.iter().map(|s| (s.name.as_str(), titles(&b, &s.tabs))).collect::<Vec<_>>(), [("Personal", vec!["work".to_string()]), ("Work", vec![]), ("Personal 2", vec!["mine".into()])]);
        assert_eq!(b.space(work).unwrap().color.as_deref(), Some("#ff8000"), "an unused Space takes the colour");

        picked.set_color(work, SpaceColor::Palette(4)).unwrap();
        apply_import(&mut picked, first, &bundle);
        assert_eq!((picked.space(work).unwrap().color.clone(), picked.space(work).unwrap().hue), (None, 4), "but not over one that was picked");
    }

    #[test]
    fn a_short_bookmarks_bar_stays_in_sight_and_a_long_one_goes_in_a_folder() {
        let file = |n: usize| {
            let loose: Vec<Value> = (0..n).map(|i| serde_json::json!({ "type": "url", "name": format!("L{i}"), "url": format!("https://l{i}.example/") })).collect();
            let mut bar = loose;
            bar.push(serde_json::json!({ "type": "folder", "name": "Dev", "children": [{ "type": "url", "name": "D", "url": "https://d.example/" }] }));
            serde_json::json!({ "roots": {
                "bookmark_bar": { "type": "folder", "name": "Bookmarks bar", "children": bar },
                "other": { "type": "folder", "name": "Other bookmarks", "children": [{ "type": "url", "name": "O", "url": "https://o.example/" }] },
            } })
            .to_string()
        };
        let folders = |b: &[ImportedBookmark]| b.iter().map(|b| b.folder.clone().unwrap()).collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>();
        let (kept, rest) = keep_bookmarks(place_chromium_bookmarks(&file(LOOSE_BAR_LINKS)).unwrap());
        assert_eq!((kept.len(), folders(&rest)), (LOOSE_BAR_LINKS, vec!["Dev".to_string(), "Other bookmarks".into()]));
        let (kept, rest) = keep_bookmarks(place_chromium_bookmarks(&file(LOOSE_BAR_LINKS + 1)).unwrap());
        assert_eq!((kept.len(), folders(&rest)), (0, vec!["Bookmarks bar".to_string(), "Dev".into(), "Other bookmarks".into()]));
    }

    #[test]
    fn safaris_own_lists_go_by_names_a_person_knows() {
        let leaf = |t: &str| serde_json::json!({ "WebBookmarkType": "WebBookmarkTypeLeaf", "URLString": format!("https://{t}.example/"), "URIDictionary": { "title": t } });
        let src = serde_json::json!({ "Children": [
            { "Title": "BookmarksBar", "Children": [leaf("fav"), { "Title": "News", "Children": [leaf("paper")] }] },
            { "Title": "BookmarksMenu", "Children": [leaf("menu")] },
            { "Title": "com.apple.ReadingList", "Children": [leaf("later")] },
        ] })
        .to_string();
        let (kept, rest) = keep_bookmarks(place_safari_bookmarks(&src).unwrap());
        assert_eq!(kept.iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["fav"]);
        let rest: Vec<_> = rest.iter().map(|b| (b.title.as_str(), b.folder.as_deref().unwrap())).collect();
        assert_eq!(rest, [("paper", "News"), ("menu", "Bookmarks Menu"), ("later", "Reading List")]);
    }

    #[test]
    fn firefoxs_folders_keep_their_names_and_tags_bring_nothing_twice() {
        let row = |id, parent, title: &str| FirefoxBookmark { id, parent, folder: true, title: title.into(), url: String::new() };
        let page = |id, parent, title: &str| FirefoxBookmark { id, parent, folder: false, title: title.into(), url: format!("https://{title}.example/") };
        let rows = [
            row(1, 0, ""), row(2, 1, "menu"), row(3, 1, "toolbar"), row(4, 1, "tags"), row(5, 1, "unfiled"), row(6, 2, "Huts"), row(7, 6, "Alps"), row(8, 4, "a tag"), row(9, 9, "itself"), row(10, 11, ""), row(11, 10, ""),
            page(20, 3, "bar"), page(21, 7, "hut"), page(22, 8, "hut"), page(23, 5, "loose"), page(24, 9, "broken"), page(25, 77, "orphan"), page(26, 10, "ring"),
        ];
        let (kept, rest) = keep_bookmarks(place_firefox_bookmarks(&rows));
        assert_eq!(kept.iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["bar"]);
        let rest: Vec<_> = rest.iter().map(|b| (b.title.as_str(), b.folder.as_deref())).collect();
        assert_eq!(rest, [("hut", Some("Alps")), ("loose", Some("Other Bookmarks")), ("broken", Some("itself")), ("orphan", None), ("ring", None)]);
    }
}
