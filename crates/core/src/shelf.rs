//! The shelf: what left the sidebar and can come back. Folders and Spaces let go wait in
//! [`Browser::archived_folders`](crate::Browser) and [`Browser::archived`](crate::Browser), which
//! the session saves; closed tabs are [`ClosedTab`]s, kept in memory only.

use std::borrow::Cow;

use crate::commands::{self, Kind};
use crate::model::{ArchiveId, ArchivedTab, Browser, Section, Tab, TabKind};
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
    /// The key of its live page, while one waits (`held.rs` in the app).
    pub page: Option<u64>,
    /// Its Space was let go since: it waits with that Space, and comes back with it.
    pub with_space: Option<ArchiveId>,
}

/// How many days a let-go folder of regular tabs waits before it fades. Kept folders and Spaces
/// wait until the person deletes them.
pub const FADE_DAYS: u64 = 30;
/// How many of them wait at most, the newest kept, so a busy agent cannot fill the session file.
pub const MAX_FADING: usize = 100;

const DAY: u64 = 86_400;

/// Whole days left, rounded up, before what was let go at `at` fades: 0 when its time is up.
/// `None` when `at` was never recorded. A clock set back leaves it its full time.
pub fn fades_in(at: u64, now: u64) -> Option<u64> {
    (at > 0).then(|| (FADE_DAYS * DAY).saturating_sub(now.saturating_sub(at)).div_ceil(DAY))
}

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
        _ if s < 60 * DAY => some(s / DAY, "day", "days"),
        _ if s < 730 * DAY => some(s / (30 * DAY), "month", "months"),
        _ => some(s / (365 * DAY), "year", "years"),
    })
}

/// One thing on the shelf, before it is drawn.
struct Entry<'a> {
    id: ShelfId,
    kind: Kind,
    name: Cow<'a, str>,
    /// When it left, and what orders it among those that left in the same second.
    at: (u64, u64, usize),
    /// What it is ("Folder"), where it came from, and what is in it.
    what: &'static str,
    from: Option<&'a str>,
    holds: String,
    /// The titles and addresses inside, searched after the name.
    tabs: Vec<(&'a str, &'a str)>,
    fades: Option<u64>,
}

fn inside(t: &ArchivedTab) -> (&str, &str) {
    (&t.title, url::display_str(&t.url))
}

/// The shelf as the bar lists it: folders and Spaces let go and closed tabs, in one list, newest
/// first, found by name, by the title of a tab inside and by its address. `waiting` says what still
/// waits with one ("Text kept for now"). Empty in private browsing, which neither sees the shelf
/// nor reaches it.
pub fn rows(b: &Browser, closed: &[ClosedTab], waiting: &dyn Fn(ShelfId) -> Option<&'static str>, now: u64, filter: &str) -> Vec<FollowupItem> {
    if b.in_private() {
        return vec![];
    }
    let mut all: Vec<Entry> = Vec::with_capacity(b.archived.len() + b.archived_folders.len() + closed.len());
    all.extend(b.archived.iter().map(|a| Entry {
        id: ShelfId::Space(a.id),
        kind: Kind::Space,
        name: Cow::Borrowed(&a.name),
        at: (a.archived_at, a.id.0, 0),
        what: "Space",
        from: None,
        holds: a.counts_label(),
        tabs: a.ordered().map(inside).collect(),
        fades: None,
    }));
    all.extend(b.archived_folders.iter().map(|a| {
        let n = a.folder.tabs.len();
        let one = if a.folder.section == Section::Kept { "kept link" } else { "tab" };
        Entry {
            id: ShelfId::Folder(a.id),
            kind: Kind::Command,
            name: Cow::Borrowed(&a.folder.name),
            at: (a.archived_at, a.id.0, 0),
            what: "Folder",
            // Under the name its Space has now, when it is still here.
            from: Some(b.space(a.space).map_or(a.space_name.as_str(), |s| s.name.as_str())),
            holds: format!("{n} {one}{}", if n == 1 { "" } else { "s" }),
            tabs: a.folder.tabs.iter().map(inside).collect(),
            fades: if a.fades { fades_in(a.archived_at, now) } else { None },
        }
    }));
    let private = b.private_space();
    all.extend(closed.iter().enumerate().filter(|(_, c)| c.with_space.is_none() && Some(c.tab.space) != private).map(|(i, c)| Entry {
        id: ShelfId::Tab(c.id),
        kind: Kind::Tab,
        name: c.tab.label_cow(),
        at: (c.closed_at, c.order, i),
        what: if c.row_stays { "Page of a kept tab" } else { "Closed tab" },
        from: Some(b.space(c.tab.space).map_or(c.space_name.as_str(), |s| s.name.as_str())),
        holds: url::display(&c.tab.url),
        tabs: vec![],
        fades: None,
    }));
    // A kept tab's link is still in the sidebar: only what waits in its page makes it worth a row.
    all.retain(|e| !matches!(e.id, ShelfId::Tab(id) if closed.iter().any(|c| c.id == id && c.row_stays)) || waiting(e.id).is_some());
    if all.is_empty() {
        return vec![scope::back_row("The shelf is empty", "Folders and Spaces you let go of wait here, and tabs you close, until you quit")];
    }
    all.sort_by_key(|e| std::cmp::Reverse(e.at));
    let q = filter.trim();
    // The tab inside that matched best, when the name itself did not.
    let hit = |e: &Entry| -> Option<(i64, Option<usize>)> {
        let by = |text: &str| commands::score(q, text).map(|(s, _)| s);
        let name = by(&e.name).or_else(|| (e.kind == Kind::Tab).then(|| by(&e.holds)).flatten()).filter(|s| *s >= commands::WORD || e.kind != Kind::Tab);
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
        .map(|(e, tab)| {
            let mut sub: Vec<Cow<str>> = vec![e.what.into()];
            sub.extend(waiting(e.id).map(Cow::Borrowed));
            if let Some((title, address)) = tab.map(|i| e.tabs[i]) {
                sub.push(format!("has “{}”", if title.trim().is_empty() { address } else { title }).into());
            }
            sub.extend(e.from.filter(|f| !f.is_empty()).map(|f| format!("from {f}").into()));
            sub.extend(ago(e.at.0, now));
            // The last week of a folder that fades says so.
            sub.extend(e.fades.filter(|d| *d <= 7).map(|d| format!("fades in {d} day{}", if d == 1 { "" } else { "s" }).into()));
            sub.push(e.holds.into());
            FollowupItem::new(e.kind, e.name.into_owned(), sub.join(" · "), "Restore", FollowupTarget::Restore(e.id))
        })
        .collect()
}
