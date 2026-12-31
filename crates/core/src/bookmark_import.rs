//! Pure bookmark-folder import for Settings → General.
//!
//! Parses Netscape HTML, Chromium JSON, Safari JSON, and Firefox TSV bookmarks into
//! selectable folder previews, then creates kept folders and resting (`open = false`)
//! kept links inside a chosen normal Space without opening pages, duplicating links,
//! clobbering existing tabs/folders, or touching Private Spaces.

use std::collections::{HashMap, HashSet};

use crate::import::{
    ImportedBookmark, distinct_name, is_importable_url, label_folders, parse_chromium_bookmarks, parse_safari_bookmarks_json,
    parse_search_bookmarks,
};
use crate::model::{Browser, FolderId, MAX_FOLDER_NAME, Section, SpaceId};

/// A single bookmark folder ready for preview and selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderPreview {
    pub name: String,
    pub bookmarks: Vec<ImportedBookmark>,
    pub selected: bool,
}

impl FolderPreview {
    pub fn len(&self) -> usize {
        self.bookmarks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bookmarks.is_empty()
    }
}

/// Grouped, deduplicated folder preview produced from a browser profile or bookmark file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BookmarkPreview {
    pub folders: Vec<FolderPreview>,
    /// Sources that could not be read alongside the folders shown (e.g. `"pins"`, `"bookmarks"`).
    pub unread: Vec<&'static str>,
}

impl BookmarkPreview {
    pub fn is_empty(&self) -> bool {
        self.folders.is_empty()
    }

    pub fn total_links(&self) -> usize {
        self.folders.iter().map(FolderPreview::len).sum()
    }

    pub fn selected_links(&self) -> usize {
        self.folders.iter().filter(|f| f.selected).map(FolderPreview::len).sum()
    }

    pub fn selected_folder_count(&self) -> usize {
        self.folders.iter().filter(|f| f.selected && !f.is_empty()).count()
    }

    pub fn can_import(&self) -> bool {
        self.selected_links() > 0
    }

    pub fn toggle_folder(&mut self, index: usize) {
        if let Some(f) = self.folders.get_mut(index) {
            f.selected = !f.selected;
        }
    }

    pub fn select_all(&mut self) {
        for f in &mut self.folders {
            f.selected = true;
        }
    }

    pub fn clear_all(&mut self) {
        for f in &mut self.folders {
            f.selected = false;
        }
    }
}

/// Per-folder result after applying an import into a Space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedFolderOutcome {
    pub folder_id: Option<FolderId>,
    pub name: String,
    pub added: usize,
    pub skipped: usize,
    pub created_folder: bool,
}

/// Summary of an applied bookmark-folder import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookmarkImportOutcome {
    pub space: SpaceId,
    pub space_name: String,
    pub source_label: String,
    pub folders: Vec<ImportedFolderOutcome>,
    pub links_added: usize,
    pub duplicates_skipped: usize,
    pub folders_created: usize,
    pub folders_reused: usize,
    pub unread: Vec<&'static str>,
}

/// Refusal reasons when applying a bookmark-folder import.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookmarkImportError {
    NoSuchSpace,
    PrivateSpace,
    NoFoldersSelected,
}

impl BookmarkImportError {
    pub fn message(self) -> &'static str {
        match self {
            Self::NoSuchSpace => "Choose a destination Space before importing.",
            Self::PrivateSpace => "Bookmarks cannot be imported into a Private Space.",
            Self::NoFoldersSelected => "Select at least one folder to import.",
        }
    }
}

/// Normalizes a URL for deduplication within a preview batch.
pub(crate) fn canonical_url_key(url: &str) -> String {
    let trimmed = url.trim();
    let without_slash = trimmed.strip_suffix('/').unwrap_or(trimmed);
    // Lowercase scheme and host while preserving path/query case.
    if let Some(scheme_end) = without_slash.find("://") {
        let scheme = without_slash[..scheme_end].to_ascii_lowercase();
        let rest = &without_slash[scheme_end + 3..];
        let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let host = rest[..host_end].to_ascii_lowercase();
        let tail = &rest[host_end..];
        format!("{scheme}://{host}{tail}")
    } else {
        without_slash.to_ascii_lowercase()
    }
}

/// Normalizes a raw folder name to fit Lointain's folder-name constraints (matching
/// `Browser::create_folder` by stripping control and bidi override characters).
pub(crate) fn normalize_folder_label(raw: Option<&str>) -> String {
    clean_folder_label(raw).chars().take(MAX_FOLDER_NAME).collect()
}

/// The same, however long.
pub(crate) fn clean_folder_label(raw: Option<&str>) -> String {
    let stripped: String = raw
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect();
    let collapsed: String = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() { "Bookmarks".to_string() } else { collapsed }
}

/// Groups a flat list of bookmarks into selectable folder previews, filtering out
/// non-http(s) URLs and deduplicating identical URLs within each folder.
pub fn group_bookmarks(bookmarks: Vec<ImportedBookmark>) -> BookmarkPreview {
    let mut folders: Vec<FolderPreview> = Vec::new();
    let mut seen_per_folder: Vec<HashSet<String>> = Vec::new();
    let mut place: HashMap<String, usize> = HashMap::new();

    for bm in bookmarks {
        let url = bm.url.trim();
        if !is_importable_url(url) {
            continue;
        }
        let folder_name = normalize_folder_label(bm.folder.as_deref());
        let title = {
            let t = bm.title.trim();
            if t.is_empty() {
                url.to_string()
            } else {
                t.to_string()
            }
        };
        let key = canonical_url_key(url);

        let idx = if let Some(&pos) = place.get(&folder_name.to_ascii_lowercase()) {
            pos
        } else {
            place.insert(folder_name.to_ascii_lowercase(), folders.len());
            folders.push(FolderPreview {
                name: folder_name.clone(),
                bookmarks: Vec::new(),
                selected: true,
            });
            seen_per_folder.push(HashSet::new());
            folders.len() - 1
        };

        if seen_per_folder[idx].insert(key) {
            let canonical_folder = folders[idx].name.clone();
            folders[idx].bookmarks.push(ImportedBookmark {
                title,
                url: url.to_string(),
                folder: Some(canonical_folder),
            });
        }
    }

    folders.retain(|f| !f.is_empty());
    BookmarkPreview { folders, unread: Vec::new() }
}

/// Parses an exported bookmark file from its text contents (Chromium JSON, Safari JSON,
/// or Netscape Bookmark HTML).
pub fn parse_bookmarks_file_str(filename: &str, src: &str) -> Result<Vec<ImportedBookmark>, String> {
    let trimmed = src.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err("This bookmarks file is empty.".into());
    }
    let ext = filename
        .rsplit('.')
        .next()
        .filter(|_| filename.contains('.'))
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    if ext == "html" || ext == "htm" || trimmed.starts_with('<') {
        return parse_netscape_html_bookmarks(trimmed);
    }

    if trimmed.starts_with('{') {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if val.get("roots").is_some() {
                return parse_chromium_bookmarks(trimmed);
            }
            if val.get("WebBookmarkType").is_some() || val.get("Children").is_some() {
                return parse_safari_bookmarks_json(trimmed);
            }
        }
        return Err("Unsupported JSON bookmark format. Expected Chrome/Arc/Brave Bookmarks, Search Browser bookmarks.json, or Safari JSON.".into());
    }

    if trimmed.starts_with('[') {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed)
            && val.as_array().is_some_and(|arr| arr.iter().all(|v| v.is_object()))
        {
            return parse_search_bookmarks(trimmed);
        }
        return Err("Unsupported JSON bookmark format. Expected Chrome/Arc/Brave Bookmarks, Search Browser bookmarks.json, or Safari JSON.".into());
    }

    Err("Unsupported bookmark file. Choose an exported HTML, Chromium/Search Browser Bookmarks JSON, or Safari .plist file.".into())
}

/// Parses a standard Netscape Bookmark HTML file (`<!DOCTYPE NETSCAPE-Bookmark-file-1>`)
/// exported by Safari, Chrome, Firefox, Arc, Brave, or Edge.
pub fn parse_netscape_html_bookmarks(src: &str) -> Result<Vec<ImportedBookmark>, String> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut out = Vec::new();
    // Each open list: its folder's name, and the names of the folders in it.
    let mut folder_stack: Vec<(Option<String>, HashSet<String>)> = Vec::new();
    let mut pending_folder: Option<String> = None;
    let mut saw_bookmark_markup = false;

    while i < len {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let Some(tag_end_gt) = find_tag_end(src, i) else { break };
        let tag_raw = &src[i + 1..tag_end_gt];
        let tag_end = tag_end_gt + 1;
        let tag_trim = tag_raw.trim();

        if tag_trim.is_empty() || tag_trim.starts_with('!') || tag_trim.starts_with('?') {
            if tag_trim.to_ascii_uppercase().contains("NETSCAPE-BOOKMARK") {
                saw_bookmark_markup = true;
            }
            i = tag_end;
            continue;
        }

        let closing = tag_trim.starts_with('/');
        let after_slash = if closing { tag_trim[1..].trim_start() } else { tag_trim };
        let name_end = after_slash
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(after_slash.len());
        let name = after_slash[..name_end].to_ascii_uppercase();
        let attrs = &after_slash[name_end..];

        match (closing, name.as_str()) {
            (false, "DL") => {
                saw_bookmark_markup = true;
                let pushed = pending_folder.take();
                folder_stack.push((pushed, HashSet::new()));
                i = tag_end;
            }
            (true, "DL") => {
                folder_stack.pop();
                pending_folder = None;
                i = tag_end;
            }
            (false, "H3") => {
                saw_bookmark_markup = true;
                if let Some((text, next_i)) = read_until_close_tag(src, tag_end, "H3") {
                    let clean = decode_html_entities(&strip_html_tags(text)).trim().to_string();
                    if !clean.is_empty() {
                        pending_folder = Some(match folder_stack.last_mut() {
                            Some((_, names)) => distinct_name(names, &clean),
                            None => clean,
                        });
                    }
                    i = next_i;
                } else {
                    i = tag_end;
                }
            }
            (false, "A") => {
                saw_bookmark_markup = true;
                let href = extract_attr(attrs, "HREF").map(|v| decode_html_entities(&v));
                let (title, next_i) = if let Some((text, next_i)) = read_until_close_tag(src, tag_end, "A") {
                    (decode_html_entities(&strip_html_tags(text)).trim().to_string(), next_i)
                } else {
                    (String::new(), tag_end)
                };
                if let Some(url) = href {
                    let url_trim = url.trim();
                    if is_importable_url(url_trim) {
                        let path: Vec<String> = folder_stack.iter().filter_map(|(f, _)| f.clone()).collect();
                        out.push((title, url_trim.to_string(), path));
                    }
                }
                i = next_i;
            }
            _ => {
                i = tag_end;
            }
        }
    }

    if !saw_bookmark_markup {
        return Err("This file does not look like an HTML bookmarks export.".into());
    }
    Ok(label_folders(out))
}

/// Finds the closing `>` of the HTML tag starting at `start` (`src[start] == '<'`), ignoring
/// `>` characters inside single- or double-quoted attribute values.
fn find_tag_end(src: &str, start: usize) -> Option<usize> {
    let bytes = src.as_bytes();
    let mut quote: Option<u8> = None;
    let mut j = start + 1;
    while j < bytes.len() {
        let b = bytes[j];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(j),
            None => {}
        }
        j += 1;
    }
    None
}

fn read_until_close_tag<'a>(src: &'a str, start: usize, tag: &str) -> Option<(&'a str, usize)> {
    let rest = &src[start..];
    let bytes = rest.as_bytes();
    let needle = format!("</{tag}");
    let needle_bytes = needle.as_bytes();
    let mut pos = 0;
    while pos + needle_bytes.len() < bytes.len() {
        if bytes[pos] == b'<'
            && bytes[pos..pos + needle_bytes.len()].eq_ignore_ascii_case(needle_bytes)
        {
            let after = bytes[pos + needle_bytes.len()];
            if after == b'>' || after == b'/' || after.is_ascii_whitespace() {
                let close_gt = rest[pos + needle_bytes.len()..].find('>')?;
                let next_i = start + pos + needle_bytes.len() + close_gt + 1;
                return Some((&rest[..pos], next_i));
            }
        }
        pos += 1;
    }
    None
}

fn strip_html_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    let mut quote: Option<char> = None;
    for ch in s.chars() {
        if in_tag {
            match quote {
                Some(q) if ch == q => quote = None,
                Some(_) => {}
                None if ch == '"' || ch == '\'' => quote = Some(ch),
                None if ch == '>' => in_tag = false,
                None => {}
            }
        } else if ch == '<' {
            in_tag = true;
            quote = None;
        } else {
            out.push(ch);
        }
    }
    out
}

/// Quote-aware HTML attribute extraction: scans attribute tokens in order so `NAME=...` inside
/// another attribute's quoted value is never matched.
fn extract_attr(attrs: &str, name: &str) -> Option<String> {
    let bytes = attrs.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        while i < len && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= len {
            break;
        }
        let name_start = i;
        while i < len && !bytes[i].is_ascii_whitespace() && !matches!(bytes[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        let attr_name = &attrs[name_start..i];
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let value = if i < len && bytes[i] == b'=' {
            i += 1;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < len && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                i += 1;
                let val_start = i;
                while i < len && bytes[i] != q {
                    i += 1;
                }
                let val = &attrs[val_start..i];
                if i < len && bytes[i] == q {
                    i += 1;
                }
                Some(val)
            } else {
                let val_start = i;
                while i < len && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                Some(&attrs[val_start..i])
            }
        } else {
            None
        };
        if attr_name.eq_ignore_ascii_case(name) {
            return value.map(str::to_string);
        }
    }
    None
}

fn decode_html_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp + 1..];
        if let Some(semi) = rest.find(';').filter(|&p| p <= 10) {
            let ent = &rest[..semi];
            let decoded = match ent {
                "amp" => Some("&".to_string()),
                "lt" => Some("<".to_string()),
                "gt" => Some(">".to_string()),
                "quot" => Some("\"".to_string()),
                "apos" => Some("'".to_string()),
                "nbsp" => Some(" ".to_string()),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32).map(|c| c.to_string())
                }
                _ if ent.starts_with('#') => {
                    ent[1..].parse::<u32>().ok().and_then(char::from_u32).map(|c| c.to_string())
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push_str(&ch);
                rest = &rest[semi + 1..];
                continue;
            }
        }
        out.push('&');
    }
    out.push_str(rest);
    out
}

/// Finds a unique kept-folder name in `space` when a regular folder already uses `base`.
pub(crate) fn unique_import_folder_name(b: &Browser, space: SpaceId, base: &str) -> String {
    let Some(sp) = b.space(space) else { return base.to_string() };
    let taken = |cand: &str| sp.folders.iter().any(|f| f.name.eq_ignore_ascii_case(cand));
    if !taken(base) {
        return base.to_string();
    }
    for n in 2..=999 {
        let suffix = format!(" ({n})");
        let max_base = MAX_FOLDER_NAME.saturating_sub(suffix.chars().count());
        let prefix: String = base.chars().take(max_base).collect();
        let cand = format!("{prefix}{suffix}");
        if !taken(&cand) {
            return cand;
        }
    }
    base.to_string()
}

/// Applies the selected folders from `preview` into `space` as kept folders and resting
/// (`open = false`) kept links.
///
/// Guarantees:
/// - Refuses Private spaces (`Err(BookmarkImportError::PrivateSpace)`).
/// - Never opens any page, switches the active tab/space, or creates running tabs.
/// - Never moves, overwrites, or deletes existing pinned tabs, kept links, or regular folders.
/// - Skips every page `space` kept already, wherever in it. A page that is in two of the folders
///   comes in both.
/// - Reuses an existing kept folder of the same name (preserving its links and open state);
///   disambiguates if a regular folder already uses that name.
pub fn apply_bookmark_import(
    b: &mut Browser,
    space: SpaceId,
    source_label: &str,
    preview: &BookmarkPreview,
) -> Result<BookmarkImportOutcome, BookmarkImportError> {
    merge_folders(b, space, source_label, preview, &kept_keys(b, space))
}

/// The pages `space` keeps (pinned, loose or in a kept folder), where each is kept and where it is now.
pub(crate) fn kept_keys(b: &Browser, space: SpaceId) -> HashSet<String> {
    b.space(space)
        .into_iter()
        .flat_map(|sp| sp.pinned.iter().chain(&sp.kept).chain(sp.folders_in(Section::Kept).flat_map(|f| &f.tabs)))
        .filter_map(|&id| b.tab(id))
        .flat_map(|t| [canonical_url_key(t.original_url()), canonical_url_key(&t.url)])
        .collect()
}

/// [`apply_bookmark_import`], with the pages that were kept before the import began.
pub(crate) fn merge_folders(
    b: &mut Browser,
    space: SpaceId,
    source_label: &str,
    preview: &BookmarkPreview,
    before: &HashSet<String>,
) -> Result<BookmarkImportOutcome, BookmarkImportError> {
    let space_name = {
        let sp = b.space(space).ok_or(BookmarkImportError::NoSuchSpace)?;
        if sp.private {
            return Err(BookmarkImportError::PrivateSpace);
        }
        sp.name.clone()
    };

    let selected: Vec<&FolderPreview> = preview
        .folders
        .iter()
        .filter(|f| f.selected && !f.is_empty())
        .collect();
    if selected.is_empty() {
        return Err(BookmarkImportError::NoFoldersSelected);
    }

    let mut outcome = BookmarkImportOutcome {
        space,
        space_name,
        source_label: source_label.to_string(),
        folders: Vec::with_capacity(selected.len()),
        links_added: 0,
        duplicates_skipped: 0,
        folders_created: 0,
        folders_reused: 0,
        unread: preview.unread.clone(),
    };

    for folder in selected {
        // Partition links into new vs already preserved in `space`.
        let mut to_add: Vec<&ImportedBookmark> = Vec::new();
        let mut skipped = 0usize;
        for bm in &folder.bookmarks {
            let url = bm.url.trim();
            if !is_importable_url(url) {
                continue;
            }
            if before.contains(&canonical_url_key(url)) {
                skipped += 1;
            } else {
                to_add.push(bm);
            }
        }

        // Reuse an existing kept folder with the same name (case-insensitive) if present.
        let existing_kept = b.space(space).and_then(|sp| {
            sp.folders_in(Section::Kept)
                .find(|f| f.name.eq_ignore_ascii_case(&folder.name))
                .map(|f| (f.id, f.name.clone(), f.open))
        });

        let (fid_opt, final_name, created_folder, restore_open) = if let Some((fid, name, was_open)) = existing_kept {
            if !to_add.is_empty() {
                outcome.folders_reused += 1;
            }
            (Some(fid), name, false, Some(was_open))
        } else if to_add.is_empty() {
            // Every link in this folder was already kept in `space`; avoid creating an empty folder.
            (None, folder.name.clone(), false, None)
        } else {
            let unique_name = unique_import_folder_name(b, space, &folder.name);
            match b.create_folder(space, &unique_name, Section::Kept, &[]) {
                Ok(fid) => {
                    outcome.folders_created += 1;
                    (Some(fid), unique_name, true, Some(false))
                }
                Err(_) => (None, unique_name, false, None),
            }
        };

        let mut added = 0usize;
        if let Some(fid) = fid_opt {
            for bm in to_add {
                if b.insert_kept_link(space, bm.url.trim(), bm.title.trim(), Some(fid), None).is_ok() {
                    added += 1;
                }
            }
            if let Some(open) = restore_open {
                let _ = b.set_folder_open(space, fid, open);
            }
        }

        outcome.links_added += added;
        outcome.duplicates_skipped += skipped;
        outcome.folders.push(ImportedFolderOutcome {
            folder_id: fid_opt,
            name: final_name,
            added,
            skipped,
            created_folder,
        });
    }

    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_netscape_html_folders_entities_and_skips_unsafe_urls() {
        let html = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=UTF-8">
<TITLE>Bookmarks</TITLE>
<H1>Bookmarks</H1>
<DL><p>
    <DT><H3 ADD_DATE="1700000000">Hiking routes</H3>
    <DL><p>
        <DT><A HREF="https://fieldnotes.co/seceda?a=1&amp;b=2">Seceda &amp; Ridge</A>
        <DT><A HREF="javascript:alert(1)">Bookmarklet</A>
        <DT><A HREF="https://alpenverein.it/trail">Trail conditions</A>
    </DL><p>
    <DT><H3>Hotels</H3>
    <DL><p>
        <DT><A HREF="https://forestis.it/">Forestis</A>
        <DT><A HREF="https://forestis.it">Forestis Duplicate</A>
        <DT><A HREF="chrome://settings">Chrome Settings</A>
    </DL><p>
</DL><p>"#;

        let raw = parse_netscape_html_bookmarks(html).unwrap();
        assert_eq!(raw.len(), 4);
        assert_eq!(raw[0].title, "Seceda & Ridge");
        assert_eq!(raw[0].url, "https://fieldnotes.co/seceda?a=1&b=2");
        assert_eq!(raw[0].folder.as_deref(), Some("Hiking routes"));

        let preview = group_bookmarks(raw);
        assert_eq!(preview.folders.len(), 2);
        assert_eq!(preview.folders[0].name, "Hiking routes");
        assert_eq!(preview.folders[0].len(), 2);
        assert_eq!(preview.folders[1].name, "Hotels");
        // Trailing-slash duplicate inside Hotels collapsed cleanly.
        assert_eq!(preview.folders[1].len(), 1);
        assert_eq!(preview.total_links(), 3);
    }

    #[test]
    fn parse_bookmarks_file_str_sniffs_chromium_safari_and_html() {
        let chromium = r#"{"roots":{"bookmark_bar":{"name":"Bookmarks Bar","type":"folder","children":[{"type":"url","name":"Rust","url":"https://rust-lang.org"}]}}}"#;
        let safari = r#"{"WebBookmarkType":"WebBookmarkTypeList","Children":[{"WebBookmarkType":"WebBookmarkTypeList","Title":"Travel","Children":[{"WebBookmarkType":"WebBookmarkTypeLeaf","URLString":"https://dolomites.org","URIDictionary":{"title":"Dolomites"}}]}]}"#;
        let search = r#"[{"id":"1","title":"Reading","children":[{"id":"2","title":"Rust","url":"https://rust-lang.org"}]}]"#;
        assert_eq!(parse_bookmarks_file_str("Bookmarks", chromium).unwrap().len(), 1);
        assert_eq!(parse_bookmarks_file_str("Bookmarks.json", safari).unwrap().len(), 1);
        let search_bms = parse_bookmarks_file_str("bookmarks.json", search).unwrap();
        assert_eq!(search_bms.len(), 1);
        assert_eq!(search_bms[0].folder.as_deref(), Some("Reading"));
        assert!(parse_bookmarks_file_str("bad.json", "[1, 2, 3]").is_err());
        assert!(parse_bookmarks_file_str("bad.txt", "just plain text").is_err());
    }

    #[test]
    fn apply_import_creates_kept_folders_and_resting_links_without_opening_pages() {
        let mut b = Browser::new("Personal");
        let work = b.new_space("Work");
        let active_before = b.current().active;
        let active_space_before = b.active_space;

        let preview = group_bookmarks(vec![
            ImportedBookmark { title: "Seceda".into(), url: "https://fieldnotes.co/seceda".into(), folder: Some("Hiking routes".into()) },
            ImportedBookmark { title: "Alta Via".into(), url: "https://fieldnotes.co/altavia".into(), folder: Some("Hiking routes".into()) },
            ImportedBookmark { title: "Forestis".into(), url: "https://forestis.it".into(), folder: Some("Hotels".into()) },
        ]);
        let mut preview = preview;
        // Deselect Hotels -> only Hiking routes should be imported.
        preview.toggle_folder(1);
        assert_eq!(preview.selected_links(), 2);

        let out = apply_bookmark_import(&mut b, work, "Safari", &preview).unwrap();
        assert_eq!(out.links_added, 2);
        assert_eq!(out.duplicates_skipped, 0);
        assert_eq!(out.folders_created, 1);
        assert_eq!(b.active_space, active_space_before);
        assert_eq!(b.current().active, active_before);

        let sp = b.space(work).unwrap();
        let kept_folders: Vec<_> = sp.folders_in(Section::Kept).collect();
        assert_eq!(kept_folders.len(), 1);
        assert_eq!(kept_folders[0].name, "Hiking routes");
        assert!(!kept_folders[0].open, "newly imported folder starts collapsed");
        assert_eq!(kept_folders[0].tabs.len(), 2);
        for &tid in &kept_folders[0].tabs {
            let tab = b.tab(tid).unwrap();
            assert!(!tab.open, "imported kept links must not open pages");
            assert!(!tab.loading);
            assert_eq!(tab.saved_url.as_deref(), Some(tab.url.as_str()));
        }
    }

    #[test]
    fn apply_import_avoids_duplicates_preserves_existing_pins_and_disambiguates_regular_folders() {
        let mut b = Browser::new("Personal");
        let sp = b.active_space;
        // Existing pinned tab for https://forestis.it
        let pin_id = b.new_tab(sp, "https://forestis.it").unwrap();
        b.pin(pin_id).unwrap();
        // Existing regular folder named "Hotels"
        let reg_tab = b.new_tab(sp, "https://example.com/regular").unwrap();
        let reg_fid = b.create_folder(sp, "Hotels", Section::Regular, &[reg_tab]).unwrap();

        let preview = group_bookmarks(vec![
            ImportedBookmark { title: "Forestis".into(), url: "https://forestis.it/".into(), folder: Some("Hotels".into()) },
            ImportedBookmark { title: "Schgaguler".into(), url: "https://schgaguler.com".into(), folder: Some("Hotels".into()) },
        ]);

        let out = apply_bookmark_import(&mut b, sp, "Chrome", &preview).unwrap();
        assert_eq!(out.links_added, 1);
        assert_eq!(out.duplicates_skipped, 1);
        assert_eq!(out.folders_created, 1);
        // Existing pinned tab was NOT moved out of pinned!
        assert!(b.space(sp).unwrap().pinned.contains(&pin_id));
        // Existing regular folder was NOT touched!
        assert_eq!(b.space(sp).unwrap().folder(reg_fid).unwrap().section, Section::Regular);
        assert_eq!(b.space(sp).unwrap().folder(reg_fid).unwrap().tabs, vec![reg_tab]);
        // New kept folder disambiguated to "Hotels (2)".
        assert_eq!(out.folders[0].name, "Hotels (2)");

        // Re-running the same import adds 0 links and creates 0 new folders.
        let out2 = apply_bookmark_import(&mut b, sp, "Chrome", &preview).unwrap();
        assert_eq!(out2.links_added, 0);
        assert_eq!(out2.duplicates_skipped, 2);
        assert_eq!(out2.folders_created, 0);
    }

    #[test]
    fn deep_nesting_garbage_and_unsafe_links_are_survived() {
        let mut deep = String::from("<!DOCTYPE NETSCAPE-Bookmark-file-1>\n");
        for i in 0..500 {
            deep.push_str(&format!("<DT><H3>Folder {i}</H3><DL><p>\n"));
        }
        for url in ["https://safe.example/deep", "javascript:alert(1)", "file:///etc/passwd", "lointain://settings"] {
            deep.push_str(&format!("<DT><A HREF=\"{url}\">Link</A>\n"));
        }
        deep.push_str(&"</DL><p>\n".repeat(500));
        let preview = group_bookmarks(parse_bookmarks_file_str("bookmarks.html", &deep).expect("no stack overflow"));
        assert_eq!(preview.total_links(), 1, "only the web link is imported");
        assert_eq!(preview.folders[0].bookmarks[0].url, "https://safe.example/deep");

        assert!(parse_bookmarks_file_str("corrupt.json", "{not valid json\0\u{FFFF}").is_err());
    }

    #[test]
    fn apply_import_refuses_private_space() {
        let mut b = Browser::new("Personal");
        let (priv_sp, _) = b.open_private("Private");
        let preview = group_bookmarks(vec![
            ImportedBookmark { title: "Rust".into(), url: "https://rust-lang.org".into(), folder: Some("Dev".into()) },
        ]);
        let err = apply_bookmark_import(&mut b, priv_sp, "Safari", &preview).unwrap_err();
        assert_eq!(err, BookmarkImportError::PrivateSpace);
        assert!(b.space(priv_sp).unwrap().folders.is_empty());
    }

    #[test]
    fn html_parser_handles_quoted_gt_close_tag_boundaries_quoted_attrs_and_bidi_folders() {
        let html = "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<DL><p>\n\
            <DT><H3>\u{202E}\x07</H3>\n<DL><p>\n\
            <DT><A TITLE=\"HREF='https://evil.example' and a > b\" HREF=\"https://real.example/path\">Link <ADDRESS>addr</ADDRESS> tail</A>\n\
            </DL><p>\n</DL><p>";
        let parsed = parse_netscape_html_bookmarks(html).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].url, "https://real.example/path", "must ignore HREF= inside TITLE quotes and > inside quotes");
        assert_eq!(parsed[0].title, "Link addr tail", "must not stop at </ADDRESS> when closing <A>");

        let preview = group_bookmarks(parsed);
        assert_eq!(preview.folders.len(), 1);
        assert_eq!(preview.folders[0].name, "Bookmarks", "control/bidi-only folder name falls back cleanly");

        // Applying an import with a raw control/bidi folder name must never panic even if constructed directly.
        let mut b = Browser::new("Personal");
        let sp = b.active_space;
        let out = apply_bookmark_import(&mut b, sp, "HTML", &preview).unwrap();
        assert_eq!(out.links_added, 1);
        assert_eq!(out.folders_created, 1);

        let direct_bad = BookmarkPreview {
            folders: vec![FolderPreview {
                name: "\u{202E}\x07".into(),
                bookmarks: vec![ImportedBookmark { title: "X".into(), url: "https://x.example".into(), folder: None }],
                selected: true,
            }],
            unread: Vec::new(),
        };
        let out_bad = apply_bookmark_import(&mut b, sp, "HTML", &direct_bad).unwrap();
        assert_eq!(out_bad.folders_created, 0, "invalid direct folder name fails gracefully without panicking");

        // group_bookmarks itself must filter unsafe URLs even when callers bypass HTML/JSON parsers.
        let filtered = group_bookmarks(vec![
            ImportedBookmark { title: "JS".into(), url: "javascript:alert(1)".into(), folder: Some("Mixed".into()) },
            ImportedBookmark { title: "Internal".into(), url: "chrome://settings".into(), folder: Some("Mixed".into()) },
            ImportedBookmark { title: "Safe".into(), url: "https://safe.example/ok".into(), folder: Some("Mixed".into()) },
        ]);
        assert_eq!(filtered.total_links(), 1, "group_bookmarks must filter non-web URLs directly");
        assert_eq!(filtered.folders[0].bookmarks[0].url, "https://safe.example/ok");
    }
}
