//! Exact already-open URL handling for the command bar.
//!
//! When the user types the exact address of a page that is already open on the same side of the
//! private boundary, the bar never forces a switch: opening another copy stays row 0, and every
//! matching already-open tab appears directly below under `"Already open"` with its Space context.

use crate::commands::{Item, Kind, Target};
use crate::model::{Browser, Tab, TabId, TabKind};
use crate::url::{self, Typed};

/// Normalizes a URL for exact-page equality:
/// - strips Lointain's `#navpanes=0` PDF viewer fragment,
/// - folds `http` and `https` together while keeping other schemes distinct,
/// - lowercases the host and strips a leading `www.`,
/// - keeps path/query/fragment case-sensitive, stripping a trailing `/` only when no `?`/`#` is present.
pub fn same_exact_url(a: &str, b: &str) -> bool {
    exact_key(a) == exact_key(b)
}

/// The parts of a URL that `same_exact_url` compares, borrowed from it: the host keeps its case
/// and compares folding ASCII case, so building a key allocates nothing (a `file://` path aside).
struct ExactKey<'a> {
    scheme: SchemeKey<'a>,
    host: &'a str,
    path: std::borrow::Cow<'a, str>,
}

enum SchemeKey<'a> {
    /// No `://`: the whole address compares folding ASCII case.
    None,
    /// `http` and `https`, folded together.
    Web,
    Other(&'a str),
}

impl PartialEq for ExactKey<'_> {
    fn eq(&self, other: &Self) -> bool {
        let scheme_eq = match (&self.scheme, &other.scheme) {
            (SchemeKey::None, SchemeKey::None) | (SchemeKey::Web, SchemeKey::Web) => true,
            (SchemeKey::Other(a), SchemeKey::Other(b)) => a.eq_ignore_ascii_case(b),
            _ => false,
        };
        if !scheme_eq || !self.host.eq_ignore_ascii_case(other.host) {
            return false;
        }
        match self.scheme {
            SchemeKey::None => self.path.eq_ignore_ascii_case(&other.path),
            _ => self.path == other.path,
        }
    }
}

fn exact_key(raw: &str) -> ExactKey<'_> {
    let trimmed = raw.trim();
    // `url::strip_pdf_navpanes`, borrowed.
    let clean = match trimmed.strip_suffix("#navpanes=0") {
        Some(c) if url::is_pdf_url(trimmed) => c,
        _ => trimmed,
    };
    let Some((scheme, rest)) = clean.split_once("://") else {
        return ExactKey { scheme: SchemeKey::None, host: "", path: std::borrow::Cow::Borrowed(clean) };
    };
    let scheme = if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") {
        SchemeKey::Web
    } else if scheme.eq_ignore_ascii_case("file") {
        let path = match url::file_path_from_url(clean) {
            Some(p) => std::borrow::Cow::Owned(p.trim_end_matches('/').to_string()),
            None => std::borrow::Cow::Borrowed(rest.trim_end_matches('/')),
        };
        return ExactKey { scheme: SchemeKey::Other("file"), host: "", path };
    } else {
        SchemeKey::Other(scheme)
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = url::strip_www_ci(&rest[..end]);
    let tail = &rest[end..];
    let path = if tail.contains(['?', '#']) { tail } else { tail.trim_end_matches('/') };
    ExactKey { scheme, host, path: std::borrow::Cow::Borrowed(path) }
}

/// Concise Space context for an already-open tab row (e.g. `"Personal"`, `"Work · Italy trip"`,
/// `"Personal · Kept"`, `"Personal · Pinned"`, `"Private"`).
pub fn space_context(b: &Browser, tab: &Tab) -> String {
    let Some(sp) = b.space(tab.space) else {
        return String::new();
    };
    if let Some(folder) = sp.folders.iter().find(|f| f.tabs.contains(&tab.id)) {
        return format!("{} · {}", sp.name, folder.name);
    }
    match sp.tab_kind(tab.id) {
        Some(TabKind::Kept) => format!("{} · Kept", sp.name),
        Some(TabKind::Pinned) => format!("{} · Pinned", sp.name),
        Some(TabKind::Regular) | None => sp.name.clone(),
    }
}

/// Already-open tabs on the active space's side of the private boundary matching `url` exactly,
/// ordered with the active space first, then most recently active.
/// Closed kept/pinned references (`!t.open`) and tabs across the private boundary are excluded.
pub fn matching_open_tabs<'a>(b: &'a Browser, url: &str) -> Vec<&'a Tab> {
    let private = b.private_space();
    let inside = private.is_some_and(|p| p == b.active_space);
    let target = exact_key(url);
    let mut matches: Vec<&Tab> = b
        .tabs
        .values()
        .filter(|t| t.open && (Some(t.space) == private) == inside && exact_key(&t.url) == target)
        .collect();
    matches.sort_by(|a, c| {
        (c.space == b.active_space)
            .cmp(&(a.space == b.active_space))
            .then(c.last_active.cmp(&a.last_active))
            .then(a.id.cmp(&c.id))
    });
    matches
}

/// Returns the IDs of already-open tabs matching a typed exact URL in `query`, respecting private
/// isolation. Returns empty immediately for non-URL queries.
/// In edit mode (`exclude_active = true`), the currently active tab itself is omitted.
pub fn already_open_ids(b: &Browser, query: &str, exclude_active: bool) -> Vec<TabId> {
    let Some(Typed::Url(u)) = url::interpret(query) else {
        return Vec::new();
    };
    let active = exclude_active.then_some(b.current().active).flatten();
    matching_open_tabs(b, &u)
        .into_iter()
        .map(|t| t.id)
        .filter(|id| Some(*id) != active)
        .collect()
}

/// Inserts row 0 (`Kind::Open`) for a typed URL and, when exact already-open tabs exist on the
/// same side of the private boundary, places them immediately below row 0 with Space context
/// instead of forcing a switch.
pub fn apply_to_ranked(
    b: &Browser,
    url: String,
    open_title: String,
    open_sub: String,
    open_new_sub: String,
    out: &mut Vec<Item>,
) {
    let matches = matching_open_tabs(b, &url);
    if matches.is_empty() {
        out.insert(
            0,
            Item {
                kind: Kind::Open,
                title: open_title,
                subtitle: open_sub,
                target: Target::Open(url),
                score: i64::MAX,
                hits: vec![],
            },
        );
        return;
    }

    let match_ids: Vec<TabId> = matches.iter().map(|t| t.id).collect();
    out.retain(|it| !matches!(it.target, Target::Tab(id) if match_ids.contains(&id)));

    let open = Item {
        kind: Kind::Open,
        title: open_title,
        subtitle: open_new_sub,
        target: Target::Open(url),
        score: i64::MAX,
        hits: vec![],
    };
    out.insert(0, open);

    for (idx, t) in matches.into_iter().enumerate() {
        out.insert(
            1 + idx,
            Item {
                kind: Kind::Tab,
                title: t.label(),
                subtitle: space_context(b, t),
                target: Target::Tab(t.id),
                score: i64::MAX - 1,
                hits: vec![],
            },
        );
    }
}

/// Adapts ranked results for `BarMode::Edit` (`⌘L`):
/// - removes the currently active tab from any `"Already open"` match (pressing `⌘L` on a page
///   should not offer to switch to the tab already being edited), and
/// - keeps row 0's subtitle accurate for in-tab navigation (`"Open"` instead of `"Open in a new tab"`).
pub fn adapt_for_edit(b: &Browser, query: &str, items: &mut Vec<Item>) {
    let Some(Typed::Url(u)) = url::interpret(query) else {
        return;
    };
    if let Some(active) = b.current().active
        && b.tab(active).is_some_and(|t| t.open && same_exact_url(&t.url, &u))
    {
        items.retain(|it| it.target != Target::Tab(active));
    }
    if let Some(first) = items.first_mut()
        && first.kind == Kind::Open
    {
        if first.subtitle == "Open in a new tab" {
            first.subtitle = "Open".into();
        } else if first.subtitle.starts_with("Preview PDF in a new tab") {
            first.subtitle = first.subtitle.replacen("Preview PDF in a new tab", "Preview PDF", 1);
        } else if first.subtitle.starts_with("Open file in a new tab") {
            first.subtitle = first.subtitle.replacen("Open file in a new tab", "Open file", 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{Sources, rank};
    use crate::model::Section;

    /// The borrowed key decides exactly as the owned tuple it replaced.
    #[test]
    fn borrowed_exact_key_matches_the_owned_one() {
        fn owned(raw: &str) -> (String, String, String) {
            let clean = url::strip_pdf_navpanes(raw.trim());
            let Some((scheme, rest)) = clean.split_once("://") else {
                return (String::new(), String::new(), clean.to_ascii_lowercase());
            };
            let scheme_norm = match scheme.to_ascii_lowercase().as_str() {
                "http" | "https" => "web".to_string(),
                other => other.to_string(),
            };
            if scheme_norm == "file" {
                let path = url::file_path_from_url(&clean).unwrap_or_else(|| rest.to_string());
                return (scheme_norm, String::new(), path.trim_end_matches('/').to_string());
            }
            let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
            let host = url::strip_www_ci(&rest[..end]).to_ascii_lowercase();
            let tail = &rest[end..];
            let path = if tail.contains(['?', '#']) { tail.to_string() } else { tail.trim_end_matches('/').to_string() };
            (scheme_norm, host, path)
        }
        let urls = [
            "https://fieldnotes.co/dolomites",
            "http://FieldNotes.co/dolomites/",
            "https://www.fieldnotes.co/dolomites",
            "https://WWW.fieldnotes.co/dolomites",
            "https://www.www.fieldnotes.co/dolomites",
            "https://fieldnotes.co/Dolomites",
            "https://fieldnotes.co/dolomites?day=2",
            "https://fieldnotes.co/dolomites?day=2/",
            "https://fieldnotes.co/dolomites#map",
            "HTTPS://fieldnotes.co",
            "https://example.com/report.pdf#navpanes=0",
            "https://example.com/report.pdf",
            "https://example.com/page#navpanes=0",
            "https://example.com/page",
            "file:///Users/me/Docs/a%20b.pdf",
            "FILE:///Users/me/Docs/a b.pdf/",
            "file:///Users/me/docs/a%20b.pdf",
            "ftp://Files.example.com/pub/",
            "FTP://files.example.com/pub",
            "chrome://version",
            "lointain://settings/",
            "about:blank",
            "About:Blank",
            "  https://fieldnotes.co/dolomites  ",
        ];
        for a in urls {
            for b in urls {
                assert_eq!(same_exact_url(a, b), owned(a) == owned(b), "{a:?} vs {b:?}");
            }
        }
    }

    fn src(b: &Browser) -> Sources<'_> {
        Sources {
            browser: b,
            history: &[],
            now: 0,
            picks: &[],
            mods: &[],
            search_template: "https://kagi.com/search?q={}",
            search_name: "Kagi",
            preview_pdfs: true,
        }
    }

    #[test]
    fn exact_url_matching_normalizes_scheme_host_and_trailing_slash_only() {
        assert!(same_exact_url("https://fieldnotes.co/dolomites", "https://fieldnotes.co/dolomites/"));
        assert!(same_exact_url("https://www.FieldNotes.co/dolomites", "http://fieldnotes.co/dolomites"));
        assert!(same_exact_url("https://WWW.FieldNotes.co/dolomites", "http://fieldnotes.co/dolomites"));
        assert!(!same_exact_url("https://www.com/", "https://com/"));
        assert!(!same_exact_url("https://www.www.example.com/", "https://example.com/"));
        assert!(same_exact_url("https://example.com/report.pdf#navpanes=0", "https://example.com/report.pdf"));
        assert!(!same_exact_url("https://fieldnotes.co/dolomites", "https://fieldnotes.co/Dolomites"));
        assert!(!same_exact_url("https://fieldnotes.co/dolomites", "https://fieldnotes.co/dolomites?day=2"));
        assert!(!same_exact_url("https://fieldnotes.co/dolomites", "https://fieldnotes.co/dolomites#map"));
        assert!(!same_exact_url("https://fieldnotes.co/dolomites", "https://fieldnotes.co/alps"));
    }

    #[test]
    fn exact_already_open_url_offers_open_another_copy_first_with_space_context() {
        let mut b = Browser::new("Personal");
        let personal = b.active_space;
        let t1 = b.new_tab(personal, "https://fieldnotes.co/dolomites").unwrap();
        b.tab_mut(t1).unwrap().title = "The Dolomites".into();

        let work = b.new_space("Work");
        let t2 = b.new_tab(work, "https://www.fieldnotes.co/dolomites/").unwrap();
        b.tab_mut(t2).unwrap().title = "The Dolomites (Work)".into();
        let _ = b.create_folder(work, "Italy trip", Section::Regular, &[t2]);

        b.switch_space(personal).unwrap();

        let r = rank("fieldnotes.co/dolomites", &src(&b));
        assert_eq!(r[0].kind, Kind::Open, "row 0 opens another copy: {r:#?}");
        assert_eq!(r[0].title, "fieldnotes.co/dolomites");
        assert_eq!(r[0].subtitle, "Open in a new tab");
        assert_eq!(r[0].target, Target::Open("https://fieldnotes.co/dolomites".into()));

        assert_eq!(r[1].kind, Kind::Tab);
        assert_eq!(r[1].target, Target::Tab(t1));
        assert_eq!(r[1].title, "The Dolomites");
        assert_eq!(r[1].subtitle, "Personal");

        assert_eq!(r[2].kind, Kind::Tab);
        assert_eq!(r[2].target, Target::Tab(t2));
        assert_eq!(r[2].title, "The Dolomites (Work)");
        assert_eq!(r[2].subtitle, "Work · Italy trip");

        assert_eq!(already_open_ids(&b, "fieldnotes.co/dolomites", false), vec![t1, t2]);
    }

    #[test]
    fn closed_kept_links_are_not_treated_as_already_open() {
        let mut b = Browser::new("Personal");
        let sp = b.active_space;
        let kept = b.add_kept_link(sp, "https://booking.com/dolomites", "Dolomites hotels", None, None).unwrap();
        assert!(!b.tab(kept).unwrap().open);

        assert!(already_open_ids(&b, "booking.com/dolomites", false).is_empty());
        let r = rank("booking.com/dolomites", &src(&b));
        assert_eq!(r[0].kind, Kind::Open);
        assert_eq!(r[0].subtitle, "Open", "no already-open copy so subtitle is plain Open");
    }

    #[test]
    fn private_isolation_holds_both_ways() {
        let mut b = Browser::new("Personal");
        let personal = b.active_space;
        let normal_tab = b.new_tab(personal, "https://fieldnotes.co/dolomites").unwrap();
        b.tab_mut(normal_tab).unwrap().title = "The Dolomites".into();

        let (priv_sp, _) = b.open_private("Private");
        // Inside private, normal tab is invisible.
        assert!(already_open_ids(&b, "fieldnotes.co/dolomites", false).is_empty());
        let r_priv_empty = rank("fieldnotes.co/dolomites", &src(&b));
        assert_eq!(r_priv_empty[0].kind, Kind::Open);
        assert_eq!(r_priv_empty[0].subtitle, "Open");
        assert!(r_priv_empty.iter().all(|it| it.target != Target::Tab(normal_tab)));

        // Open a private tab with the same URL: visible inside private, invisible outside.
        let priv_tab = b.new_tab(priv_sp, "https://fieldnotes.co/dolomites").unwrap();
        b.tab_mut(priv_tab).unwrap().title = "Private Dolomites".into();
        let r_priv = rank("fieldnotes.co/dolomites", &src(&b));
        assert_eq!(r_priv[0].kind, Kind::Open);
        assert_eq!(r_priv[0].subtitle, "Open in a new tab");
        assert_eq!(r_priv[1].target, Target::Tab(priv_tab));
        assert_eq!(r_priv[1].subtitle, "Private");
        assert!(r_priv.iter().all(|it| it.target != Target::Tab(normal_tab)));

        // Back in Personal: private tab is invisible, only normal tab appears.
        b.switch_space(personal).unwrap();
        let r_norm = rank("fieldnotes.co/dolomites", &src(&b));
        assert_eq!(r_norm[0].kind, Kind::Open);
        assert_eq!(r_norm[1].target, Target::Tab(normal_tab));
        assert!(r_norm.iter().all(|it| it.target != Target::Tab(priv_tab)));
    }

    #[test]
    fn edit_mode_adaptation_keeps_in_tab_navigation_and_omits_self() {
        let mut b = Browser::new("Personal");
        let sp = b.active_space;
        let t1 = b.new_tab(sp, "https://fieldnotes.co/dolomites").unwrap();
        b.tab_mut(t1).unwrap().title = "The Dolomites".into();
        let work = b.new_space("Work");
        let t2 = b.new_tab(work, "https://fieldnotes.co/dolomites").unwrap();
        b.tab_mut(t2).unwrap().title = "The Dolomites (Work)".into();
        b.switch_space(sp).unwrap();

        let mut items = rank("fieldnotes.co/dolomites", &src(&b));
        adapt_for_edit(&b, "fieldnotes.co/dolomites", &mut items);
        assert_eq!(items[0].kind, Kind::Open);
        assert_eq!(items[0].subtitle, "Open");
        assert!(items.iter().all(|it| it.target != Target::Tab(t1)), "active tab itself omitted in Edit mode");
        assert_eq!(items[1].target, Target::Tab(t2), "other open copy still offered");
        assert_eq!(already_open_ids(&b, "fieldnotes.co/dolomites", true), vec![t2]);
    }
}
