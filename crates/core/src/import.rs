//! Pure browser migration parsers and merge logic (Chrome, Brave, Arc, Firefox, Safari).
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
}

impl BrowserKind {
    pub const ALL: [BrowserKind; 5] = [
        BrowserKind::Chrome,
        BrowserKind::Arc,
        BrowserKind::Safari,
        BrowserKind::Brave,
        BrowserKind::Firefox,
    ];

    pub fn id(self) -> &'static str {
        match self {
            BrowserKind::Chrome => "chrome",
            BrowserKind::Brave => "brave",
            BrowserKind::Arc => "arc",
            BrowserKind::Firefox => "firefox",
            BrowserKind::Safari => "safari",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            BrowserKind::Chrome => "Google Chrome",
            BrowserKind::Brave => "Brave",
            BrowserKind::Arc => "Arc",
            BrowserKind::Firefox => "Firefox",
            BrowserKind::Safari => "Safari",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            BrowserKind::Chrome => "Chrome",
            BrowserKind::Brave => "Brave",
            BrowserKind::Arc => "Arc",
            BrowserKind::Firefox => "Firefox",
            BrowserKind::Safari => "Safari",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            BrowserKind::Chrome => "C",
            BrowserKind::Brave => "B",
            BrowserKind::Arc => "A",
            BrowserKind::Firefox => "F",
            BrowserKind::Safari => "S",
        }
    }

    /// Which colour of the palette (`Theme::spaces`) its dot has.
    pub fn swatch(self) -> usize {
        match self {
            BrowserKind::Chrome => 0,
            BrowserKind::Arc => 4,
            BrowserKind::Safari => 2,
            BrowserKind::Brave => 3,
            BrowserKind::Firefox => 1,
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportBundle {
    pub bookmarks: Vec<ImportedBookmark>,
    pub history: Vec<ImportedHistory>,
    /// What the browser has but could not be read: "bookmarks", "history".
    pub unread: Vec<&'static str>,
}

/// Summary of what was merged into Lointain from an `ImportBundle`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub bookmarks_added: usize,
    pub pinned_added: usize,
    pub history_added: usize,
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

    // 1. Pin up to `max_pins` unique bookmarks in the target space.
    let existing_urls: std::collections::HashSet<String> = b
        .space(space)
        .map(|sp| sp.ordered().filter_map(|id| b.tab(id)).map(|t| t.url.clone()).collect())
        .unwrap_or_default();
    let mut seen_pin = existing_urls;
    let mut pages = Vec::new();
    for bm in &bundle.bookmarks {
        if !is_importable_url(&bm.url) {
            continue;
        }
        summary.bookmarks_added += 1;
        pages.push(HistoryEntry { url: bm.url.clone(), title: bm.title.clone(), visits: 1, last: UNDATED });
        if summary.pinned_added < max_pins && seen_pin.insert(bm.url.clone()) {
            if let Ok(id) = b.new_tab(space, &bm.url) {
                if let Some(tab) = b.tab_mut(id) {
                    tab.title = bm.title.clone();
                    tab.loading = false;
                }
                if b.pin(id).is_ok() {
                    summary.pinned_added += 1;
                }
            }
        }
    }

    // 2. History entries (preserving visit counts and timestamps).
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
            unread: vec![],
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
            unread: vec![],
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
}
