//! The shelf: what left the sidebar and can come back. Folders and Spaces let go wait in
//! [`Browser::archived_folders`](crate::Browser) and [`Browser::archived`](crate::Browser), which
//! the session saves, for as long as `[shelf] keep_days` says
//! ([`Browser::past_their_time`](crate::Browser)); closed tabs are [`ClosedTab`]s, in memory only.

use std::borrow::Cow;

use crate::commands::{self, Kind};
use crate::model::{ArchiveId, ArchivedTab, Browser, Section, SpaceId, Tab, TabKind};
use crate::scope::{self, FollowupItem, FollowupTarget};
use crate::url;

/// Closed tabs remembered for ⇧⌘T and the shelf, newest kept. In memory only: quitting forgets
/// them, so their number costs no disk, and more would bury the folders and Spaces beside them.
pub const MAX_CLOSED: usize = 100;

/// A tab that was closed, as it was: its address, title, Space and kept origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosedTab {
    /// Its own number: a tab reopened and closed again is another closed tab.
    pub id: u64,
    pub tab: Tab,
    /// Its Space's name when it closed.
    pub space_name: String,
    /// Pinned, kept or regular, as it was.
    pub kind: TabKind,
    /// Only its page closed: a pinned or kept tab whose link is still in the sidebar. Listed for
    /// as long as its page waits with what was typed in it.
    pub row_stays: bool,
    pub closed_at: u64,
    /// The next id the browser would have given then: orders it among folders and Spaces let go
    /// in the same second.
    pub order: u64,
    /// The Undo it was closed with.
    pub offer: u64,
    /// Its live page, while one waits (`held.rs` in the app).
    pub page: Option<crate::HeldPage>,
    /// Its Space was let go since: it waits with that Space, and comes back with it.
    pub with_space: Option<ArchiveId>,
}

const DAY: u64 = 86_400;

/// Something on the shelf.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShelfId {
    Folder(ArchiveId),
    Space(ArchiveId),
    /// A closed tab, by its own number.
    Tab(u64),
}

/// How long ago `at` was, in the words of a list: "just now", "5 min ago", "3 h ago", "2 days ago",
/// "3 months ago". `None` when it was never recorded.
pub fn ago(at: u64, now: u64) -> Option<Cow<'static, str>> {
    if at == 0 {
        return None;
    }
    let s = now.saturating_sub(at);
    let some = |n: u64, one: &str, many: &str| Cow::Owned(format!("{n} {} ago", if n == 1 { one } else { many }));
    Some(match s {
        0..60 => Cow::Borrowed("just now"),
        60..3_600 => some(s / 60, "min", "min"),
        3_600..DAY => some(s / 3_600, "h", "h"),
        _ if s < 30 * DAY => some(s / DAY, "day", "days"),
        _ if s < 365 * DAY => some(s / (30 * DAY), "month", "months"),
        _ => some(s / (365 * DAY), "year", "years"),
    })
}

/// What orders the shelf: when a thing left, then what tells apart those that left in the same
/// second. A folder or Space let go took its id then; a closed tab took none, only the id that
/// was next, so with the same number the tab left first.
type Left = (u64, u64, usize);

fn left_shelved(at: u64, id: ArchiveId) -> Left {
    (at, id.0, usize::MAX)
}

fn left_closed(c: &ClosedTab, i: usize) -> Left {
    (c.closed_at, c.order, i)
}

/// The last thing that left and can come back, for ⇧⌘T: a tab, a folder or a Space. A tab closed in
/// a Space let go since comes back after that Space. Private browsing reaches only the tabs closed
/// in it, and nothing outside it reaches those.
pub fn last(b: &Browser, closed: &[ClosedTab]) -> Option<ShelfId> {
    let private = b.private_space();
    let within = b.in_private();
    let tabs = closed.iter().enumerate().filter(|(_, c)| c.with_space.is_none() && (Some(c.tab.space) == private) == within);
    let tabs = tabs.map(|(i, c)| (left_closed(c, i), ShelfId::Tab(c.id)));
    let folders = b.archived_folders.iter().map(|a| (left_shelved(a.archived_at, a.id), ShelfId::Folder(a.id)));
    let spaces = b.archived.iter().map(|a| (left_shelved(a.archived_at, a.id), ShelfId::Space(a.id)));
    tabs.chain(folders.chain(spaces).filter(|_| !within)).max_by_key(|(at, _)| *at).map(|(_, id)| id)
}

/// One thing on the shelf, before it is drawn.
struct Entry<'a> {
    id: ShelfId,
    kind: Kind,
    name: Cow<'a, str>,
    at: Left,
    /// What it is ("Shelved folder"), where it came from, and what is in it.
    what: &'static str,
    from: Option<&'a str>,
    holds: String,
    /// The titles and addresses inside, searched after the name.
    tabs: Vec<(&'a str, &'a str)>,
    /// The Space it came from, when it is still there.
    space: Option<SpaceId>,
}

fn inside(t: &ArchivedTab) -> (&str, &str) {
    (&t.title, url::display_str(&t.url))
}

/// One thing on the shelf, as a list of it says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shelved {
    pub id: ShelfId,
    pub kind: Kind,
    pub name: String,
    /// When it left (unix seconds).
    pub left: u64,
    /// "Shelved folder".
    pub what: &'static str,
    /// The name of the Space it came from, and that Space when it is still there.
    pub from: Option<String>,
    pub space: Option<SpaceId>,
    /// What is in it ("3 tabs"), or a tab's address.
    pub holds: String,
    /// What still waits with it ("Text kept for now").
    pub waiting: Option<&'static str>,
    /// The tab inside that a search found, when the name was not it.
    pub found: Option<String>,
}

/// What is on the shelf: folders and Spaces let go and closed tabs, in one list, newest first,
/// found by name, by the title of a tab inside and by its address. `waiting` says what still
/// waits with one. Empty in private browsing, which neither sees the shelf nor reaches it.
pub fn list(b: &Browser, closed: &[ClosedTab], waiting: &dyn Fn(ShelfId) -> Option<&'static str>, filter: &str) -> Vec<Shelved> {
    if b.in_private() {
        return vec![];
    }
    let mut all: Vec<Entry> = Vec::with_capacity(b.archived.len() + b.archived_folders.len() + closed.len());
    all.extend(b.archived.iter().map(|a| Entry {
        id: ShelfId::Space(a.id),
        kind: Kind::Space,
        name: Cow::Borrowed(&a.name),
        at: left_shelved(a.archived_at, a.id),
        what: "Shelved Space",
        from: None,
        holds: a.counts_label(),
        tabs: a.ordered().map(inside).collect(),
        space: None,
    }));
    all.extend(b.archived_folders.iter().map(|a| {
        let n = a.folder.tabs.len();
        let one = if a.folder.section == Section::Kept { "kept link" } else { "tab" };
        Entry {
            id: ShelfId::Folder(a.id),
            kind: Kind::Command,
            name: Cow::Borrowed(&a.folder.name),
            at: left_shelved(a.archived_at, a.id),
            what: "Shelved folder",
            // Under the name its Space has now, when it is still here.
            from: Some(b.space(a.space).map_or(a.space_name.as_str(), |s| s.name.as_str())),
            holds: format!("{n} {one}{}", if n == 1 { "" } else { "s" }),
            tabs: a.folder.tabs.iter().map(inside).collect(),
            space: b.space(a.space).map(|s| s.id),
        }
    }));
    let private = b.private_space();
    all.extend(closed.iter().enumerate().filter(|(_, c)| c.with_space.is_none() && Some(c.tab.space) != private).map(|(i, c)| Entry {
        id: ShelfId::Tab(c.id),
        kind: Kind::Tab,
        name: c.tab.label_cow(),
        at: left_closed(c, i),
        what: if c.row_stays { "Page of a kept tab" } else { "Shelved tab" },
        from: Some(b.space(c.tab.space).map_or(c.space_name.as_str(), |s| s.name.as_str())),
        holds: url::display(&c.tab.url),
        tabs: vec![],
        space: b.space(c.tab.space).map(|s| s.id),
    }));
    // A kept tab's link is still in the sidebar: only what waits in its page makes it worth a row.
    all.retain(|e| !matches!(e.id, ShelfId::Tab(id) if closed.iter().any(|c| c.id == id && c.row_stays)) || waiting(e.id).is_some());
    all.sort_by_key(|e| std::cmp::Reverse(e.at));
    let q = filter.trim();
    // The tab inside that matched best, when the name itself did not.
    let hit = |e: &Entry| -> Option<(i64, Option<usize>)> {
        let by = |text: &str| commands::score(q, text).map(|(s, _)| s);
        let name = if e.kind == Kind::Tab {
            by(&e.name).max(by(&e.holds)).filter(|s| *s >= commands::WORD)
        } else {
            by(&e.name)
        };
        // Letters scattered over a long title or address are no match.
        let tab = e.tabs.iter().enumerate().filter_map(|(i, (t, u))| by(t).max(by(u)).filter(|s| *s >= commands::WORD).map(|s| (s, i))).max_by_key(|(s, i)| (*s, std::cmp::Reverse(*i)));
        match (name, tab) {
            (Some(n), Some((t, _))) if n >= t => Some((n, None)),
            (Some(n), None) => Some((n, None)),
            (_, Some((t, i))) => Some((t - 100, Some(i))),
            (None, None) => None,
        }
    };
    let hits: Vec<(Entry, Option<usize>)> = if q.is_empty() {
        all.into_iter().map(|e| (e, None)).collect()
    } else {
        let mut found: Vec<(i64, Entry, Option<usize>)> = all.into_iter().filter_map(|e| hit(&e).map(|(s, i)| (s, e, i))).collect();
        found.sort_by_key(|(s, ..)| std::cmp::Reverse(*s));
        found.into_iter().map(|(_, e, i)| (e, i)).collect()
    };
    hits.into_iter()
        .map(|(e, tab)| Shelved {
            id: e.id,
            kind: e.kind,
            left: e.at.0,
            what: e.what,
            from: e.from.filter(|f| !f.is_empty()).map(String::from),
            space: e.space,
            waiting: waiting(e.id),
            found: tab.map(|i| e.tabs[i]).map(|(title, address)| if title.trim().is_empty() { address } else { title }.to_string()),
            name: e.name.into_owned(),
            holds: e.holds,
        })
        .collect()
}

/// [`list`] as the bar's rows, or the one that says there is nothing.
pub fn rows(b: &Browser, closed: &[ClosedTab], waiting: &dyn Fn(ShelfId) -> Option<&'static str>, now: u64, filter: &str) -> Vec<FollowupItem> {
    let found = list(b, closed, waiting, filter);
    if found.is_empty() && !b.in_private() && list(b, closed, waiting, "").is_empty() {
        return vec![scope::back_row("The shelf is empty", "Folders and Spaces you let go of wait here, and tabs you close, until you quit")];
    }
    found
        .into_iter()
        .map(|e| {
            let mut sub: Vec<Cow<str>> = vec![e.what.into()];
            sub.extend(e.waiting.map(Cow::Borrowed));
            sub.extend(e.found.map(|f| format!("has “{f}”").into()));
            sub.extend(e.from.map(|f| format!("from {f}").into()));
            sub.extend(ago(e.left, now));
            sub.push(e.holds.into());
            FollowupItem::new(e.kind, e.name, sub.join(" · "), "Restore", FollowupTarget::Restore(e.id))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed(id: u64, space: SpaceId, title: &str, url: &str, at: u64, order: u64) -> ClosedTab {
        ClosedTab {
            id,
            tab: Tab {
                id: crate::model::TabId(id),
                url: url.into(),
                title: title.into(),
                space,
                loading: false,
                last_active: at,
                open: false,
                saved_url: None,
                saved_title: None,
            },
            space_name: "Personal".into(),
            kind: TabKind::Regular,
            row_stays: false,
            closed_at: at,
            order,
            offer: 0,
            page: None,
            with_space: None,
        }
    }

    #[test]
    fn ago_covers_every_unit_including_singular_month_and_year() {
        let now = 10_000 * DAY;
        assert_eq!(ago(0, now), None);
        assert_eq!(ago(now - 5, now).as_deref(), Some("just now"));
        assert_eq!(ago(now - 60, now).as_deref(), Some("1 min ago"));
        assert_eq!(ago(now - 300, now).as_deref(), Some("5 min ago"));
        assert_eq!(ago(now - 3_600, now).as_deref(), Some("1 h ago"));
        assert_eq!(ago(now - DAY, now).as_deref(), Some("1 day ago"));
        assert_eq!(ago(now - 29 * DAY, now).as_deref(), Some("29 days ago"));
        assert_eq!(ago(now - 30 * DAY, now).as_deref(), Some("1 month ago"));
        assert_eq!(ago(now - 60 * DAY, now).as_deref(), Some("2 months ago"));
        assert_eq!(ago(now - 365 * DAY, now).as_deref(), Some("1 year ago"));
        assert_eq!(ago(now - 730 * DAY, now).as_deref(), Some("2 years ago"));
    }

    #[test]
    fn last_respects_recency_tie_breaking_and_private_isolation() {
        let mut b = Browser::new("Personal");
        let p = b.active_space;
        let work = b.new_space("Work");
        let t = b.new_tab(work, "https://work.example").unwrap();
        let fid = b.create_folder(work, "Sprint", Section::Regular, &[t]).unwrap();
        let (folder_aid, _) = b.archive_folder(work, fid, 100).unwrap();
        // Closed tab in the same second with same `order` as folder_aid loses to folder_aid (usize::MAX).
        let c1 = closed(1, p, "Doc", "https://doc.example", 100, folder_aid.0);
        assert_eq!(last(&b, std::slice::from_ref(&c1)), Some(ShelfId::Folder(folder_aid)));
        // A newer closed tab wins.
        let c2 = closed(2, p, "Newer", "https://newer.example", 101, 1);
        assert_eq!(last(&b, &[c1.clone(), c2.clone()]), Some(ShelfId::Tab(2)));
        // A tab attached to a shelved space is hidden until the space comes back.
        let mut c3 = closed(3, p, "WithSpace", "https://ws.example", 999, 999);
        c3.with_space = Some(folder_aid);
        assert_eq!(last(&b, &[c2.clone(), c3]), Some(ShelfId::Tab(2)));

        // Private browsing sees only private closed tabs, never normal tabs/folders/spaces.
        let (priv_sp, _) = b.open_private("Private");
        assert_eq!(last(&b, std::slice::from_ref(&c2)), None);
        let cp = closed(4, priv_sp, "Secret", "https://secret.example", 50, 1);
        assert_eq!(last(&b, &[c2.clone(), cp.clone()]), Some(ShelfId::Tab(4)));
        assert!(list(&b, &[c2.clone(), cp.clone()], &|_| None, "").is_empty());
        // Outside private browsing, private closed tabs are invisible.
        b.switch_space(p).unwrap();
        assert_eq!(last(&b, &[c2, cp]), Some(ShelfId::Tab(2)));
    }

    #[test]
    fn list_scores_both_title_and_url_for_closed_tabs_and_rows_formats_empty() {
        let b = Browser::new("Personal");
        let p = b.active_space;
        // Empty shelf yields the back-row message.
        let empty = rows(&b, &[], &|_| None, 1_000, "");
        assert_eq!(empty.len(), 1);
        assert_eq!(empty[0].title, "The shelf is empty");

        // Title has a weak scattered match for "rust" ("R...u...s...t"), while URL has an exact match.
        let c = closed(10, p, "Reading unusual short tales", "https://rust-lang.org/learn", 500, 1);
        let found = list(&b, std::slice::from_ref(&c), &|_| None, "rust");
        assert_eq!(found.len(), 1, "strong URL match must not be dropped when title had a weak match");
        assert_eq!(found[0].id, ShelfId::Tab(10));

        // Kept tab whose row stays is hidden unless `waiting` reports a held page.
        let mut kept = closed(11, p, "Kept", "https://kept.example", 600, 2);
        kept.row_stays = true;
        assert!(list(&b, std::slice::from_ref(&kept), &|_| None, "").is_empty());
        assert_eq!(list(&b, std::slice::from_ref(&kept), &|_| Some("Text kept"), "").len(), 1);

        let r = rows(&b, &[c], &|_| Some("Text kept"), 560, "");
        assert_eq!(r.len(), 1);
        assert!(r[0].subtitle.contains("Text kept") && r[0].subtitle.contains("1 min ago"), "{}", r[0].subtitle);
    }
}
