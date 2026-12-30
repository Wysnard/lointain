//! Pure browser migration parsers and merge logic (Chrome, Brave, Arc, Firefox, Safari, Search).
//! Finding the browsers and reading their files is `crates/app/src/migrate.rs`; everything
//! here is deterministic and unit-tested.

use serde_json::Value;

use crate::commands::HistoryEntry;
use crate::model::{Browser, SpaceId};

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedSpace {
    pub name: String,
    pub colour: Option<usize>,
    pub pins: Vec<ImportedBookmark>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportBundle {
    /// Explicit pinned sites from browsers that distinguish pins (e.g. Search Browser `pins.json`).
    /// When non-empty, `apply_import` pins all of them and does not guess pins from `bookmarks`.
    pub pins: Vec<ImportedBookmark>,
    pub bookmarks: Vec<ImportedBookmark>,
    pub history: Vec<ImportedHistory>,
    /// Open non-pinned tabs (e.g. Search Browser `session.json`).
    pub tabs: Vec<ImportedTab>,
    /// Recently closed/archived tabs (e.g. Search Browser `archive.json`), saved in a permanent
    /// kept folder (`"Search Browser Archive"`).
    pub archive: Vec<ImportedTab>,
    /// Additional Spaces from multi-space browsers (e.g. Search Browser `icloud.json` + `pins.json`).
    pub extra_spaces: Vec<ImportedSpace>,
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

/// Parses a Chromium `Bookmarks` JSON file (Chrome, Brave, Arc).
pub fn parse_chromium_bookmarks(src: &str) -> Result<Vec<ImportedBookmark>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Chromium bookmarks JSON: {e}"))?;
    let mut out = Vec::new();
    let Some(roots) = root.get("roots").and_then(Value::as_object) else {
        return Ok(out);
    };
    for (_key, node) in roots {
        walk_chromium_node(node, None, &mut out);
    }
    Ok(out)
}

fn walk_chromium_node(node: &Value, folder: Option<&str>, out: &mut Vec<ImportedBookmark>) {
    let kind = node.get("type").and_then(Value::as_str).unwrap_or("");
    if kind == "url" {
        if let Some(url) = node.get("url").and_then(Value::as_str)
            && is_importable_url(url)
        {
            let title = node.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
            out.push(ImportedBookmark {
                title,
                url: url.trim().to_string(),
                folder: folder.map(str::to_string),
            });
        }
        return;
    }
    let next_folder = node
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(folder);
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for child in children {
            walk_chromium_node(child, next_folder, out);
        }
    }
}

/// Parses Safari's `Bookmarks.plist` after conversion to JSON (`plutil -convert json -o -`).
pub fn parse_safari_bookmarks_json(src: &str) -> Result<Vec<ImportedBookmark>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Safari bookmarks JSON: {e}"))?;
    let mut out = Vec::new();
    walk_safari_node(&root, None, &mut out);
    Ok(out)
}

fn walk_safari_node(node: &Value, folder: Option<&str>, out: &mut Vec<ImportedBookmark>) {
    let kind = node.get("WebBookmarkType").and_then(Value::as_str).unwrap_or("");
    if kind == "WebBookmarkTypeLeaf" {
        if let Some(url) = node.get("URLString").and_then(Value::as_str)
            && is_importable_url(url)
        {
            let title = node
                .get("URIDictionary")
                .and_then(|d| d.get("title"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            out.push(ImportedBookmark {
                title,
                url: url.trim().to_string(),
                folder: folder.map(str::to_string),
            });
        }
        return;
    }
    let next_folder = node
        .get("Title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "BookmarksBar" && *s != "BookmarksMenu")
        .or(folder);
    if let Some(children) = node.get("Children").and_then(Value::as_array) {
        for child in children {
            walk_safari_node(child, next_folder, out);
        }
    }
}

/// Seconds between the Unix epoch (1970-01-01) and Apple's Core Foundation reference date
/// (2001-01-01), used by SearchBrowser (`Date.timeIntervalSinceReferenceDate`) and Safari.
const APPLE_EPOCH_OFFSET: f64 = 978_307_200.0;

/// Maximum history entries kept from a SearchBrowser import, matching Chrome/Firefox/Safari.
pub const SEARCH_HISTORY_LIMIT: usize = 300;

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
    let out = raw
        .into_iter()
        .map(|(title, url, p)| {
            let folder = if p.is_empty() { None } else { path_labels.get(&p).cloned() };
            ImportedBookmark { title, url, folder }
        })
        .collect();
    Ok(out)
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
/// and caps the result at `limit` entries (use `SEARCH_HISTORY_LIMIT` for standard migration).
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

/// When a page was last visited, for one with no visit to date (as old saves' small counters).
const UNDATED: u64 = 1;

/// Brings imported bookmarks into Lointain's browser model, and says which pages to merge into
/// its history (the caller does: `session::merge`, and the database).
///
/// - Top bookmarks (up to `max_pins`) are added as pinned tabs in `space` if not already present.
/// - All imported bookmarks and history entries are returned as pages for history, so they rank
///   immediately in the `⌘T` command bar. A bookmark has no visit to date, so it goes in as an undated page
///   ("Earlier"): in a full history it never pushes out a real visit.
pub fn apply_import(
    b: &mut Browser,
    space: SpaceId,
    bundle: &ImportBundle,
    max_pins: usize,
) -> (ImportSummary, Vec<HistoryEntry>) {
    let mut summary = ImportSummary::default();

    // 1. Pin explicit pins (all of them) if the source has pins; otherwise pin up to `max_pins`
    //    unique bookmarks in the target space. Compare pins only against existing pinned tabs so
    //    a page already kept in a folder can still become a pin. Preserve the active tab.
    let active_before = b.space(space).and_then(|sp| sp.active);
    let existing_pins: std::collections::HashSet<String> = b
        .space(space)
        .map(|sp| {
            sp.pinned
                .iter()
                .filter_map(|&id| b.tab(id))
                .map(|t| crate::bookmark_import::canonical_url_key(&t.url))
                .collect()
        })
        .unwrap_or_default();
    let existing_open: std::collections::HashSet<String> = b
        .space(space)
        .map(|sp| {
            sp.ordered()
                .filter_map(|id| b.tab(id))
                .map(|t| crate::bookmark_import::canonical_url_key(&t.url))
                .collect()
        })
        .unwrap_or_default();
    let mut seen_pin = existing_pins;
    let mut seen_tab = existing_open;
    let mut pages = Vec::new();
    let has_explicit_pins = !bundle.pins.is_empty();
    for pin in &bundle.pins {
        if !is_importable_url(&pin.url) {
            continue;
        }
        pages.push(HistoryEntry { url: pin.url.clone(), title: pin.title.clone(), visits: 1, last: UNDATED });
        let key = crate::bookmark_import::canonical_url_key(&pin.url);
        if seen_pin.insert(key.clone()) {
            seen_tab.insert(key);
            if let Ok(id) = b.new_tab(space, &pin.url) {
                if let Some(tab) = b.tab_mut(id) {
                    tab.title = pin.title.clone();
                    tab.loading = false;
                }
                if b.pin(id).is_ok() {
                    summary.pinned_added += 1;
                }
            }
        }
    }
    let mut seen_batch_bm = std::collections::HashSet::new();
    let mut folder_bookmarks = Vec::new();
    for bm in &bundle.bookmarks {
        if !is_importable_url(&bm.url) {
            continue;
        }
        pages.push(HistoryEntry { url: bm.url.clone(), title: bm.title.clone(), visits: 1, last: UNDATED });
        let key = crate::bookmark_import::canonical_url_key(&bm.url);
        if !seen_batch_bm.insert(key.clone()) {
            continue;
        }
        if !has_explicit_pins && summary.pinned_added < max_pins && seen_pin.insert(key.clone()) {
            seen_tab.insert(key);
            if let Ok(id) = b.new_tab(space, &bm.url) {
                if let Some(tab) = b.tab_mut(id) {
                    tab.title = bm.title.clone();
                    tab.loading = false;
                }
                if b.pin(id).is_ok() {
                    summary.pinned_added += 1;
                    summary.bookmarks_added += 1;
                }
            }
        } else {
            folder_bookmarks.push(bm.clone());
        }
    }
    // Create kept folders (with resting links, no pages opened) for every unpinned bookmark
    // (including loose bookmarks, which land in "Bookmarks") so every counted bookmark is visible
    // in the sidebar after Welcome migration. Count only links actually added.
    if !folder_bookmarks.is_empty() {
        let preview = crate::bookmark_import::group_bookmarks(folder_bookmarks);
        if let Ok(outcome) = crate::bookmark_import::apply_bookmark_import(b, space, "Import", &preview) {
            summary.bookmarks_added += outcome.links_added;
        }
    }
    // 2. Open non-pinned tabs (resting, not stealing focus, deduplicated against open tabs & pins).
    for tab in &bundle.tabs {
        if !is_importable_url(&tab.url) {
            continue;
        }
        pages.push(HistoryEntry { url: tab.url.clone(), title: tab.title.clone(), visits: 1, last: UNDATED });
        let key = crate::bookmark_import::canonical_url_key(&tab.url);
        if seen_tab.insert(key)
            && let Ok(id) = b.new_tab(space, &tab.url)
        {
            if let Some(t) = b.tab_mut(id) {
                t.title = tab.title.clone();
                t.loading = false;
            }
            summary.tabs_added += 1;
        }
    }

    // 3. Archived/closed tabs -> saved in a permanent kept folder ("Search Browser Archive") so
    //    they are never silently deleted by the 30-day Shelf expiry and retries are idempotent.
    if !bundle.archive.is_empty() {
        let archive_bms: Vec<ImportedBookmark> = bundle
            .archive
            .iter()
            .filter(|t| is_importable_url(&t.url))
            .map(|t| ImportedBookmark {
                title: t.title.clone(),
                url: t.url.clone(),
                folder: Some("Search Browser Archive".to_string()),
            })
            .collect();
        if !archive_bms.is_empty() {
            let preview = crate::bookmark_import::group_bookmarks(archive_bms);
            if let Ok(outcome) = crate::bookmark_import::apply_bookmark_import(b, space, "Import", &preview) {
                summary.archived_added += outcome.links_added;
            }
        }
    }

    // 4. Extra Spaces (from multi-space profiles) with their own pins, preserving active space.
    //    Match only Spaces that existed before this import so two imported Spaces with the same
    //    name stay separate ("Work" and "Work 2"), and let Lointain choose the palette colour.
    let active_space_before = b.active_space;
    let pre_existing: std::collections::HashMap<String, SpaceId> = b
        .spaces
        .iter()
        .filter(|sp| !sp.private)
        .map(|sp| (sp.name.to_ascii_lowercase(), sp.id))
        .collect();
    let mut claimed_this_import: std::collections::HashSet<SpaceId> = std::collections::HashSet::new();
    for extra in &bundle.extra_spaces {
        let name = extra.name.trim();
        if name.is_empty() {
            continue;
        }
        let target_sp = if let Some(&existing) = pre_existing.get(&name.to_ascii_lowercase())
            && claimed_this_import.insert(existing)
        {
            existing
        } else {
            let mut cand = name.to_string();
            let mut n = 2usize;
            while b.spaces.iter().any(|sp| !sp.private && sp.name.eq_ignore_ascii_case(&cand)) {
                cand = format!("{name} {n}");
                n += 1;
            }
            let id = b.new_space(&cand);
            claimed_this_import.insert(id);
            summary.spaces_added += 1;
            id
        };
        let extra_active_before = b.space(target_sp).and_then(|sp| sp.active);
        let mut seen_extra: std::collections::HashSet<String> = b
            .space(target_sp)
            .map(|sp| {
                sp.pinned
                    .iter()
                    .filter_map(|&id| b.tab(id))
                    .map(|t| crate::bookmark_import::canonical_url_key(&t.url))
                    .collect()
            })
            .unwrap_or_default();
        for pin in &extra.pins {
            if !is_importable_url(&pin.url) {
                continue;
            }
            pages.push(HistoryEntry { url: pin.url.clone(), title: pin.title.clone(), visits: 1, last: UNDATED });
            let key = crate::bookmark_import::canonical_url_key(&pin.url);
            if seen_extra.insert(key)
                && let Ok(id) = b.new_tab(target_sp, &pin.url)
            {
                if let Some(t) = b.tab_mut(id) {
                    t.title = pin.title.clone();
                    t.loading = false;
                }
                if b.pin(id).is_ok() {
                    summary.pinned_added += 1;
                }
            }
        }
        if let Some(sp) = b.spaces.iter_mut().find(|sp| sp.id == target_sp) {
            sp.active = extra_active_before;
        }
    }
    b.active_space = active_space_before;
    if let Some(sp) = b.spaces.iter_mut().find(|sp| sp.id == space) {
        sp.active = active_before;
    }

    // 5. History entries (preserving visit counts and timestamps).
    for item in &bundle.history {
        if !is_importable_url(&item.url) {
            continue;
        }
        pages.push(HistoryEntry { url: item.url.clone(), title: item.title.clone(), visits: item.visits, last: item.last.max(UNDATED) });
        summary.history_added += 1;
    }

    (summary, pages)
}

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
            bookmarks: vec![
                ImportedBookmark { title: "Rust".into(), url: "https://www.rust-lang.org/".into(), folder: None },
                ImportedBookmark { title: "Docs".into(), url: "https://docs.rs/".into(), folder: None },
            ],
            history: vec![ImportedHistory { url: "https://github.com/".into(), title: "GitHub".into(), visits: 12, last: 1_700_000_000 }],
            ..Default::default()
        };
        let (summary, pages) = apply_import(&mut b, sp, &bundle, 4);
        session::merge(&mut h, pages);
        assert_eq!(summary.bookmarks_added, 2);
        assert_eq!(summary.pinned_added, 2);
        assert_eq!(summary.history_added, 1);
        assert_eq!(b.current().pinned.len(), 2);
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
            bookmarks: vec![
                ImportedBookmark { title: "New".into(), url: "https://bookmark.example/".into(), folder: None },
                ImportedBookmark { title: "Known".into(), url: "https://visited.example/7".into(), folder: None },
            ],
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
        session::merge(&mut h, apply_import(&mut b, sp, &bundle, 4).1);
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
            pins: vec![ImportedBookmark { title: "Pin".into(), url: "https://pin.example/".into(), folder: Some("Pinned".into()) }],
            tabs,
            archive,
            extra_spaces: vec![ImportedSpace {
                name: "Work".into(),
                colour: Some(2),
                pins: vec![ImportedBookmark { title: "Work Pin".into(), url: "https://work.example/".into(), folder: Some("Pinned".into()) }],
            }],
            ..Default::default()
        };
        let (sum, _) = apply_import(&mut b, sp, &bundle, 0);
        assert_eq!((sum.pinned_added, sum.tabs_added, sum.archived_added, sum.spaces_added), (2, 2, 1, 1));
        assert_eq!(b.active_space, sp, "active space stays on target space");
        assert_eq!(b.current().active, active_before, "active tab stays unchanged");
        assert!(b.current().folders.iter().any(|f| f.name == "Search Browser Archive"), "archive.json lands in a permanent kept folder");
        assert!(b.archived_folders.is_empty(), "archived tabs are not put on the auto-expiring 30-day Shelf");
        let work_sp = b.spaces.iter().find(|s| s.name == "Work").expect("Work space created");
        assert_eq!(work_sp.pinned.len(), 1);
        assert_eq!(work_sp.active, None, "extra Space active tab stays unset rather than jumping to last pin");

        // Retrying the exact same import must be idempotent (zero duplicate pins, bookmarks, tabs, archived links, or Spaces).
        let (sum_retry, _) = apply_import(&mut b, sp, &bundle, 0);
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
            pins: vec![ImportedBookmark { title: "Only Pin".into(), url: "https://pin.example/1".into(), folder: Some("Pinned".into()) }],
            bookmarks: (1..=5)
                .map(|i| ImportedBookmark { title: format!("BM {i}"), url: format!("https://bm.example/{i}"), folder: Some("Reading".into()) })
                .collect(),
            ..Default::default()
        };
        let (sum1, _) = apply_import(&mut b, sp, &bundle_one, 4);
        assert_eq!(sum1.pinned_added, 1);
        assert_eq!(sum1.bookmarks_added, 5);
        assert_eq!(b.current().pinned.len(), 1);
        assert_eq!(b.current().folders.len(), 1, "bookmarks become kept folders in the sidebar");
        assert_eq!(b.current().folders[0].name, "Reading");
        assert_eq!(b.current().active, active_before, "active tab is preserved after import");

        // 9 explicit pins -> all 9 are pinned (not capped at max_pins = 4).
        let mut b9 = Browser::new("Personal");
        let sp9 = b9.active_space;
        let bundle_nine = ImportBundle {
            pins: (1..=9)
                .map(|i| ImportedBookmark { title: format!("Pin {i}"), url: format!("https://pin.example/{i}"), folder: Some("Pinned".into()) })
                .collect(),
            ..Default::default()
        };
        let (sum9, _) = apply_import(&mut b9, sp9, &bundle_nine, 4);
        assert_eq!(sum9.pinned_added, 9);
        assert_eq!(sum9.bookmarks_added, 0);
        assert_eq!(b9.current().pinned.len(), 9);

        // No pins (max_pins = 0, as for Search Browser) + loose bookmarks + duplicate URLs across folders:
        // zero invented pins, loose bookmarks land in "Bookmarks" folder, and bookmarks_added counts only
        // actually added unique links.
        let mut b0 = Browser::new("Personal");
        let sp0 = b0.active_space;
        let bundle_nopins = ImportBundle {
            bookmarks: vec![
                ImportedBookmark { title: "Loose 1".into(), url: "https://loose.example/1".into(), folder: None },
                ImportedBookmark { title: "Loose 2".into(), url: "https://loose.example/2".into(), folder: None },
                ImportedBookmark { title: "Dup A".into(), url: "https://dup.example/".into(), folder: Some("A".into()) },
                ImportedBookmark { title: "Dup B".into(), url: "https://dup.example/".into(), folder: Some("B".into()) },
            ],
            ..Default::default()
        };
        let (sum0, _) = apply_import(&mut b0, sp0, &bundle_nopins, 0);
        assert_eq!(sum0.pinned_added, 0, "never invent pins when max_pins = 0");
        assert_eq!(sum0.bookmarks_added, 3, "only unique links added to sidebar are counted");
        assert!(b0.current().pinned.is_empty());
        assert!(b0.current().folders.iter().any(|f| f.name == "Bookmarks"), "loose bookmarks land in Bookmarks folder");
    }
}
