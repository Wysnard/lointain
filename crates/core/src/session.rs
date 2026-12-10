//! History and the saved session, as plain data the app writes to disk off the UI thread.

use serde::{Deserialize, Serialize};

use crate::commands::HistoryEntry;
use crate::model::{Browser, SpaceId};

/// Adds a visit. Same URL bumps its count; the list keeps the `cap` most recent.
/// The same page whatever the trailing slash on a bare host: `https://a.b` and `https://a.b/`.
fn same_page(a: &str, b: &str) -> bool {
    let trim = |u: &str| -> String {
        let t = u.strip_suffix('/').unwrap_or(u);
        // Only a bare origin's slash folds: `/docs/` and `/docs` can be different pages.
        if t.matches('/').count() <= 2 { t.to_string() } else { u.to_string() }
    };
    a == b || trim(a) == trim(b)
}

/// Drops a page from history (one that failed to load).
pub fn forget(history: &mut Vec<HistoryEntry>, url: &str) {
    history.retain(|h| !same_page(&h.url, url));
}

pub fn visit(history: &mut Vec<HistoryEntry>, url: &str, title: &str, now: u64, cap: usize) {
    if url.is_empty() || url.starts_with("about:") || url.starts_with("data:") {
        return;
    }
    if let Some(h) = history.iter_mut().find(|h| same_page(&h.url, url)) {
        h.visits += 1;
        h.last = now;
        if !title.is_empty() {
            h.title = title.into();
        }
    } else {
        history.push(HistoryEntry { url: url.into(), title: title.into(), visits: 1, last: now });
    }
    if history.len() > cap {
        history.sort_by_key(|h| std::cmp::Reverse(h.last));
        history.truncate(cap);
    }
}

/// Whether history already holds `title` for `url` (or has no entry for it): retitling it would
/// change nothing.
pub fn titled(history: &[HistoryEntry], url: &str, title: &str) -> bool {
    history.iter().find(|h| same_page(&h.url, url)).is_none_or(|h| h.title == title)
}

pub fn retitle(history: &mut [HistoryEntry], url: &str, title: &str) {
    if let Some(h) = history.iter_mut().find(|h| same_page(&h.url, url)) {
        h.title = title.into();
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Saved {
    pub spaces: Vec<SavedSpace>,
    pub active_space: usize,
    pub history: Vec<SavedVisit>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SavedSpace {
    pub name: String,
    pub hue: usize,
    pub pinned: Vec<SavedTab>,
    pub tabs: Vec<SavedTab>,
    pub active: Option<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SavedVisit {
    pub url: String,
    pub title: String,
    pub visits: u32,
    pub last: u64,
}

/// The session to write to disk. The private session is never in it: not its space, not its
/// tabs. While it is the current space, the save says the space it was opened from.
pub fn save(b: &Browser, history: &[HistoryEntry]) -> Saved {
    let tab = |id| {
        let t = b.tab(id).expect("listed tab exists");
        SavedTab { url: t.url.clone(), title: t.title.clone() }
    };
    let normal: Vec<_> = b.spaces.iter().filter(|s| !s.private).collect();
    let current = if b.in_private() { b.private_return.unwrap_or(normal[0].id) } else { b.active_space };
    Saved {
        spaces: normal
            .iter()
            .map(|s| SavedSpace {
                name: s.name.clone(),
                hue: s.hue,
                pinned: s.pinned.iter().map(|&i| tab(i)).collect(),
                tabs: s.tabs.iter().map(|&i| tab(i)).collect(),
                active: s.active.and_then(|a| s.ordered().position(|t| t == a)),
            })
            .collect(),
        active_space: normal.iter().position(|s| s.id == current).unwrap_or(0),
        history: history.iter().map(|h| SavedVisit { url: h.url.clone(), title: h.title.clone(), visits: h.visits, last: h.last }).collect(),
    }
}

/// Rebuilds a browser from a save. Returns `None` for a save with no spaces.
pub fn restore(saved: &Saved) -> Option<(Browser, Vec<HistoryEntry>)> {
    let first = saved.spaces.first()?;
    let mut b = Browser::new(&first.name);
    let mut ids: Vec<SpaceId> = vec![b.active_space];
    for s in &saved.spaces[1..] {
        ids.push(b.new_space(&s.name));
    }
    for (s, &sid) in saved.spaces.iter().zip(&ids) {
        let mut order = vec![];
        for t in s.pinned.iter().chain(&s.tabs) {
            let id = b.new_tab(sid, &t.url).ok()?;
            if let Some(tab) = b.tab_mut(id) {
                tab.title = t.title.clone();
                tab.loading = false;
            }
            order.push(id);
        }
        // new_tab inserts after the active tab; put them back in saved order.
        let sp = b.spaces.iter_mut().find(|x| x.id == sid)?;
        sp.hue = s.hue;
        sp.pinned = order[..s.pinned.len()].to_vec();
        sp.tabs = order[s.pinned.len()..].to_vec();
        sp.active = s.active.and_then(|i| order.get(i).copied());
    }
    let active = ids.get(saved.active_space).copied().unwrap_or(ids[0]);
    b.switch_space(active).ok()?;
    let history = saved.history.iter().map(|h| HistoryEntry { url: h.url.clone(), title: h.title.clone(), visits: h.visits, last: h.last }).collect();
    Some((b, history))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_round_trips() {
        let mut b = Browser::new("Personal");
        let s1 = b.active_space;
        let a = b.new_tab(s1, "https://a.example").unwrap();
        let c = b.new_tab(s1, "https://c.example").unwrap();
        b.pin(a).unwrap();
        b.select_tab(c).unwrap();
        let w = b.new_space("Work");
        b.new_tab(w, "https://w.example").unwrap();
        b.switch_space(s1).unwrap();
        let mut h = vec![];
        visit(&mut h, "https://a.example", "A", 1, 100);
        let saved = save(&b, &h);
        let (r, rh) = restore(&saved).unwrap();
        assert!(r.check().is_empty());
        assert_eq!(save(&r, &rh), saved);
        assert_eq!(r.current().name, "Personal");
        assert_eq!(r.active_tab().unwrap().url, "https://c.example");
    }

    /// Drops made by dragging (reorder, pin at a slot, move to another space) come back after a
    /// restart in the same places.
    #[test]
    fn dragged_places_survive_a_save() {
        let mut b = Browser::new("Personal");
        let home = b.active_space;
        let t: Vec<_> = ["a", "b", "c", "d"].iter().map(|n| b.new_tab(home, &format!("https://{n}.example")).unwrap()).collect();
        let work = b.new_space("Work");
        b.switch_space(home).unwrap();
        b.place_tab(t[3], home, false, 0).unwrap();
        b.place_tab(t[1], home, true, 0).unwrap();
        b.place_tab(t[0], home, true, 0).unwrap();
        b.place_tab(t[2], work, false, 0).unwrap();
        let urls = |b: &Browser, ids: &[crate::TabId]| ids.iter().map(|i| b.tab(*i).unwrap().url.clone()).collect::<Vec<_>>();
        let (r, _) = restore(&save(&b, &[])).unwrap();
        let (rh, rw) = (r.spaces[0].clone(), r.spaces[1].clone());
        assert_eq!(urls(&r, &rh.pinned), ["https://a.example", "https://b.example"]);
        assert_eq!(urls(&r, &rh.tabs), ["https://d.example"]);
        assert_eq!(urls(&r, &rw.tabs), ["https://c.example"]);
        assert_eq!(r.current().name, "Personal");
        assert!(r.check().is_empty());
    }

    #[test]
    fn visits_count_and_cap() {
        let mut h = vec![];
        for i in 0..5 {
            visit(&mut h, &format!("https://{i}.example"), "", i, 3);
        }
        visit(&mut h, "https://4.example", "Four", 9, 3);
        assert_eq!(h.len(), 3);
        assert_eq!(h.iter().find(|x| x.url == "https://4.example").unwrap().visits, 2);
        visit(&mut h, "about:blank", "", 10, 3);
        assert!(h.iter().all(|x| !x.url.starts_with("about:")));
    }

    #[test]
    fn a_bare_hosts_trailing_slash_is_the_same_page_and_failures_are_forgotten() {
        let mut h = Vec::new();
        visit(&mut h, "https://news.ycombinator.com", "", 1, 10);
        visit(&mut h, "https://news.ycombinator.com/", "Hacker News", 2, 10);
        visit(&mut h, "https://a.b/docs/", "", 3, 10);
        visit(&mut h, "https://a.b/docs", "", 4, 10);
        assert_eq!(h.len(), 3, "{h:?}");
        assert_eq!(h[0].visits, 2);
        forget(&mut h, "https://news.ycombinator.com/");
        assert_eq!(h.len(), 2);
    }

    #[test]
    fn titled_says_whether_retitling_would_change_anything() {
        let mut h = vec![];
        visit(&mut h, "https://a.example/x", "", 1, 10);
        assert!(!titled(&h, "https://a.example/x", "Page"), "a new address has no title yet");
        retitle(&mut h, "https://a.example/x", "Page");
        assert!(titled(&h, "https://a.example/x", "Page"));
        assert!(!titled(&h, "https://a.example/x", "Other"));
        assert!(titled(&h, "https://b.example/", "Anything"), "no entry: nothing to retitle");
        assert!(titled(&h, "https://a.example/x", "Page"));
    }
}
