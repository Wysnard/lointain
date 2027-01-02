//! The list of pages visited, and the saved session, as plain data the app writes to disk off the
//! UI thread (the session to `session.json`, history to its own database).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::agent_task::Task;
use crate::commands::HistoryEntry;
use crate::model::{
    ArchiveId, ArchivedFolder, ArchivedFolderEntry, ArchivedSpace, ArchivedSplit, ArchivedTab, Axis, Browser, Folder, FolderId, FolderOwner, Section, SpaceColor, SpaceId, Split, sidebar_order,
};

// ---- History list -------------------------------------------------------------------------------

/// How many pages the list in memory holds, whoever adds to it: browsing, or importing from
/// another browser. The bar, name completion and the start screen read this list; the database
/// (`history_store.rs` in the app) keeps every page and visit, and the History tab reads that.
/// One number on purpose: an import with a smaller one of its own deleted history.
pub const HISTORY_CAP: usize = 5000;

/// What makes two addresses one page: the address, without the slash of a bare host
/// (`https://a.b` and `https://a.b/`). The history database keeps one page per key.
pub fn page_key(url: &str) -> &str {
    let t = url.strip_suffix('/').unwrap_or(url);
    // Only a bare origin's slash folds: `/docs/` and `/docs` can be different pages.
    if t.matches('/').count() <= 2 { t } else { url }
}

fn same_page(a: &str, b: &str) -> bool {
    page_key(a) == page_key(b)
}

/// Current wall-clock Unix epoch time in seconds.
pub fn unix_now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Drops the visit just made to a page (its load failed), and the page if it had no other. When
/// the visit before was, only the database knows.
pub fn forget_visit(history: &mut Vec<HistoryEntry>, url: &str) {
    if let Some(i) = history.iter().position(|h| same_page(&h.url, url)) {
        if history[i].visits > 1 {
            history[i].visits -= 1;
        } else {
            history.remove(i);
        }
    }
}

/// What to take out of history.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gone {
    /// Pages, with every visit they had.
    pub urls: Vec<String>,
    /// Visits from the first second up to (not including) the second. A page left with none goes.
    pub range: Option<(u64, u64)>,
    /// Of one page, its visits in a span like `range`: its others stay. Left with none, it goes.
    pub visits: Vec<(String, (u64, u64))>,
}

impl Gone {
    pub const ALL: Gone = Gone { urls: Vec::new(), range: Some((0, u64::MAX)), visits: Vec::new() };

    pub fn pages(urls: Vec<String>) -> Gone {
        Gone { urls, ..Gone::default() }
    }

    /// Every visit in `span`, of any page.
    pub fn span(span: (u64, u64)) -> Gone {
        Gone { range: Some(span), ..Gone::default() }
    }

    /// Whether a visit to the page with `key`, or a pick of it, at `at` goes.
    pub fn takes(&self) -> impl Fn(&str, u64) -> bool + '_ {
        let named: HashSet<&str> = self.urls.iter().map(|u| page_key(u)).collect();
        let mut of: HashMap<&str, Vec<(u64, u64)>> = HashMap::new();
        self.visits.iter().for_each(|(u, span)| of.entry(page_key(u)).or_default().push(*span));
        move |key, at| {
            let within = |(from, to): &(u64, u64)| *from <= at && at < *to;
            named.contains(key) || self.range.iter().any(within) || of.get(key).is_some_and(|spans| spans.iter().any(within))
        }
    }
}

/// Takes out every page `gone` may leave with no visit. The list has only each page's last visit:
/// one that was also visited before the range comes back from the database.
pub fn remove(history: &mut Vec<HistoryEntry>, gone: &Gone) {
    let takes = gone.takes();
    history.retain(|h| !takes(page_key(&h.url), h.last));
}

/// Where each page is in `history`.
fn places(history: &[HistoryEntry]) -> HashMap<String, usize> {
    history.iter().enumerate().map(|(i, h)| (page_key(&h.url).to_string(), i)).collect()
}

/// Whether a visit to `url` belongs in history: not Lointain's own pages, nor ones with no address.
pub fn recordable(url: &str) -> bool {
    !(url.is_empty() || url.starts_with("about:") || url.starts_with("data:") || crate::url::is_internal(url))
}

/// Adds a visit. Same URL bumps its count; the list keeps the `cap` most recent.
pub fn visit(history: &mut Vec<HistoryEntry>, url: &str, title: &str, now: u64, cap: usize) {
    if !recordable(url) {
        return;
    }
    if let Some(pos) = history.iter().position(|h| same_page(&h.url, url)) {
        let mut h = if pos + 1 < history.len() {
            history.remove(pos)
        } else {
            let h = &mut history[pos];
            h.visits += 1;
            h.last = now;
            if !title.is_empty() {
                h.title = title.into();
            }
            return;
        };
        h.visits += 1;
        h.last = now;
        if !title.is_empty() {
            h.title = title.into();
        }
        history.push(h);
    } else {
        history.push(HistoryEntry { url: url.into(), title: title.into(), visits: 1, last: now });
    }
    keep_newest(history, cap);
}

fn keep_newest(history: &mut Vec<HistoryEntry>, cap: usize) {
    if history.len() > cap {
        history.sort_by_key(|h| std::cmp::Reverse(h.last));
        history.truncate(cap);
    }
}

/// Merges pages brought from another browser. A page already here keeps the later of the two
/// visits, the higher count and its title: importing is not visiting. Beyond [`HISTORY_CAP`] the
/// oldest visits go, as when browsing.
pub fn merge(history: &mut Vec<HistoryEntry>, pages: Vec<HistoryEntry>) {
    let mut at = places(history);
    for page in pages {
        if !recordable(&page.url) {
            continue;
        }
        match at.get(page_key(&page.url)) {
            Some(&i) => {
                let h = &mut history[i];
                if h.title.is_empty() {
                    h.title = page.title;
                }
                h.last = h.last.max(page.last);
                h.visits = h.visits.max(page.visits);
            }
            None => {
                at.insert(page_key(&page.url).to_string(), history.len());
                history.push(page);
            }
        }
    }
    keep_newest(history, HISTORY_CAP);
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

// ---- What a saved session holds -----------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Saved {
    pub spaces: Vec<SavedSpace>,
    pub active_space: usize,
    /// Archived spaces persisted out of active navigation. Older saves have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub archived: Vec<SavedArchivedSpace>,
    /// The jar the next new space gets ([`crate::model::JarId`]). Older saves have none: 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub next_jar: u64,
    /// The space on the original profile was reset: empty that profile at the next start.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wipe_original: bool,
    /// Folders archived on their own. Older saves have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub archived_folders: Vec<SavedArchivedFolder>,
    /// The latest time the shelf had seen ([`Browser::shelf_clock`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub shelf_clock: u64,
}

/// A folder archived on its own, with the name of the space it came from (space ids are not
/// kept across a restart, so the name finds it again).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SavedArchivedFolder {
    #[serde(default, skip_serializing_if = "is_zero")]
    pub id: u64,
    pub space: String,
    pub folder: SavedFolder,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub archived_at: u64,
    /// Where it sat among its space's folders. Older saves have none: last.
    #[serde(default)]
    pub position: Option<usize>,
    /// When its time on the shelf began ([`crate::model::ArchivedFolderEntry`]). Older saves have
    /// none, and an older build drops it: its time then starts at the next start of this one.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub since: u64,
}

fn default_true() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

fn is_zero(v: &u64) -> bool {
    *v == 0
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SavedArchivedSpace {
    #[serde(default, skip_serializing_if = "is_zero")]
    pub id: u64,
    pub name: String,
    pub hue: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub pinned: Vec<SavedTab>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<SavedTab>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<SavedFolder>,
    pub tabs: Vec<SavedTab>,
    pub active: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub splits: Vec<SavedSplit>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub archived_at: u64,
    /// When its time on the shelf began, as [`SavedArchivedFolder::since`].
    #[serde(default, skip_serializing_if = "is_zero")]
    pub since: u64,
    /// The space's cookie jar. Older saves have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jar: Option<u64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SavedSpace {
    pub name: String,
    pub hue: usize,
    /// A colour the space picked (`#rrggbb`), over its palette colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub pinned: Vec<SavedTab>,
    /// Loose preserved links between pinned tiles and regular tabs. Older saves have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<SavedTab>,
    /// Collapsible single-level folders in both kept and regular sections. Older saves have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<SavedFolder>,
    pub tabs: Vec<SavedTab>,
    pub active: Option<usize>,
    /// Tabs shown together, as places in `Space::ordered()` order. Older saves have none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub splits: Vec<SavedSplit>,
    /// The space's cookie jar ([`crate::model::JarId`]). Older saves have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jar: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SavedFolder {
    pub name: String,
    /// True for a regular-tabs folder, false for a kept-links folder.
    #[serde(default)]
    pub regular: bool,
    #[serde(default = "default_true")]
    pub open: bool,
    #[serde(default)]
    pub tabs: Vec<SavedTab>,
    /// A palette colour picked for the folder. Older saves have none: the space's colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hue: Option<usize>,
    /// A colour of its own (`#rrggbb`), over `hue`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// The agent run that owns the folder, until the person keeps it or lets it go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// That run handed the folder back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent_done: bool,
    /// The sentence that run handed back with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_result: Option<String>,
    /// The task the person handed to their agent from the bar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<SavedTask>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SavedTask {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub turns: Vec<(String, String)>,
    pub words: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sentence: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    /// [`crate::agent_task::Outcome::code`]; absent when it answered or is still running.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl Default for SavedFolder {
    fn default() -> Self {
        Self { name: String::new(), regular: false, open: true, tabs: vec![], hue: None, color: None, agent: None, agent_done: false, agent_result: None, task: None }
    }
}

impl SavedFolder {
    fn new(name: &str, section: Section, open: bool, tabs: Vec<SavedTab>, color: &Option<SpaceColor>, owner: &Option<FolderOwner>, task: &Option<Box<Task>>) -> Self {
        let (hue, color) = match color {
            None => (None, None),
            Some(SpaceColor::Palette(i)) => (Some(*i), None),
            Some(SpaceColor::Own(hex)) => (None, Some(hex.clone())),
        };
        SavedFolder {
            name: name.into(),
            regular: section == Section::Regular,
            open,
            tabs,
            hue,
            color,
            agent: owner.as_ref().map(|o| o.agent.clone()),
            agent_done: owner.as_ref().is_some_and(|o| o.done),
            agent_result: owner.as_ref().and_then(|o| o.result.clone()),
            task: task.as_ref().map(|t| SavedTask { turns: t.turns.clone(), words: t.words.clone(), added: t.added.clone(), sentence: t.sentence.clone(), answer: t.answer.clone(), outcome: t.outcome.map(|o| o.code().to_string()), detail: t.detail.clone() }),
        }
    }

    /// The folder's task as saved, cleaned again. One saved while it ran was cut off by the quit.
    fn folder_task(&self) -> Option<Box<Task>> {
        use crate::agent_task::{MAX_DETAIL, MAX_FULL_ANSWER, Outcome, agent_block};
        let saved = self.task.as_ref()?;
        let mut task = Task::new(&saved.words);
        task.sentence = saved.sentence.as_deref().map(|r| crate::agent_row::agent_text(r, crate::agent_row::MAX_RESULT)).filter(|r| !r.is_empty());
        task.turns = saved.turns.iter().map(|(q,a)| (crate::agent_task::clean_task(q), agent_block(a, MAX_FULL_ANSWER))).collect();
        task.added = saved.added.iter().map(|w| crate::agent_task::clean_task(w)).filter(|w| !w.is_empty()).collect();
        task.answer = saved.answer.as_deref().map(|a| agent_block(a, MAX_FULL_ANSWER)).filter(|a| !a.is_empty());
        task.outcome = saved.outcome.as_deref().map(|c| Outcome::from_code(c).unwrap_or(Outcome::Failed));
        task.detail = saved.detail.as_deref().map(|d| crate::agent_row::agent_text(d, MAX_DETAIL)).filter(|d| !d.is_empty());
        if self.agent.is_some() && !self.agent_done && task.outcome.is_none() {
            task.outcome = Some(Outcome::Interrupted);
        }
        Some(Box::new(task))
    }

    /// The folder's colour as saved; a broken `#hex` falls back to the palette pick, or none.
    fn folder_color(&self) -> Option<SpaceColor> {
        self.color
            .clone()
            .filter(|c| c.starts_with('#') && matches!(c.len(), 4 | 7) && crate::theme::parse_hex(c).is_some())
            .map(SpaceColor::Own)
            .or(self.hue.map(SpaceColor::Palette))
    }

    fn folder_owner(&self) -> Option<FolderOwner> {
        // The file is the person's to edit: names and sentences are cleaned again.
        let agent = crate::model::agent_name(self.agent.as_deref().filter(|a| !a.trim().is_empty())?);
        // A run cannot outlive the browser: after a restart its folder waits for an answer.
        let result = self.agent_result.as_deref().map(|r| crate::agent_row::agent_text(r, crate::agent_row::MAX_RESULT)).filter(|r| !r.is_empty());
        Some(FolderOwner { agent, done: true, result })
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SavedSplit {
    /// Left (or top).
    pub a: usize,
    /// Right (or bottom).
    pub b: usize,
    /// Stacked, not side by side.
    pub stacked: bool,
    /// The left (or top) page's share, in thousandths; 0 (older saves) is half.
    pub share: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
    /// Whether this tab has an open running page (`false` = closed/muted pinned or kept link).
    /// Defaults to `true` for older saves.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub open: bool,
    /// Preserved origin URL when navigated away from the original saved URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_url: Option<String>,
    /// Preserved origin title when navigated away from the original saved page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_title: Option<String>,
}

impl Default for SavedTab {
    fn default() -> Self {
        Self { url: String::new(), title: String::new(), open: true, saved_url: None, saved_title: None }
    }
}

// ---- Saving -------------------------------------------------------------------------------------

/// The session to write to disk. The private session is never in it: not its space, not its
/// tabs. While it is the current space, the save says the space it was opened from.
pub fn save(b: &Browser) -> Saved {
    let tab = |id, preserved: bool| {
        let t = b.tab(id).expect("listed tab exists");
        if preserved {
            let saved_url = t.saved_url.clone().filter(|u| u != &t.url);
            let saved_title = t.saved_title.clone().filter(|st| st != &t.title);
            SavedTab { url: t.url.clone(), title: t.title.clone(), open: t.open, saved_url, saved_title }
        } else {
            SavedTab { url: t.url.clone(), title: t.title.clone(), open: true, saved_url: None, saved_title: None }
        }
    };
    let normal: Vec<_> = b.spaces.iter().filter(|s| !s.private).collect();
    let current = if b.in_private() { b.private_return.unwrap_or(normal[0].id) } else { b.active_space };
    Saved {
        spaces: normal
            .iter()
            .map(|s| {
                // Save kept folders then regular folders (matching `Space::ordered()` order).
                let folders = s
                    .folders_in(Section::Kept)
                    .chain(s.folders_in(Section::Regular))
                    .map(|f| SavedFolder::new(&f.name, f.section, f.open, f.tabs.iter().map(|&i| tab(i, f.section == Section::Kept)).collect(), &f.color, &f.owner, &f.task))
                    .collect();
                SavedSpace {
                    name: s.name.clone(),
                    hue: s.hue,
                    color: s.color.clone(),
                    pinned: s.pinned.iter().map(|&i| tab(i, true)).collect(),
                    kept: s.kept.iter().map(|&i| tab(i, true)).collect(),
                    folders,
                    tabs: s.tabs.iter().map(|&i| tab(i, false)).collect(),
                    active: s.active.and_then(|a| s.ordered().position(|t| t == a)),
                    splits: s
                        .splits
                        .iter()
                        .filter_map(|sp| {
                            let at = |id| s.ordered().position(|t| t == id);
                            Some(SavedSplit { a: at(sp.a)?, b: at(sp.b)?, stacked: sp.axis == Axis::Column, share: sp.share })
                        })
                        .collect(),
                    jar: Some(s.jar.0),
                }
            })
            .collect(),
        active_space: normal.iter().position(|s| s.id == current).unwrap_or(0),
        archived: b
            .archived
            .iter()
            .map(|a| {
                let save_tab = |t: &ArchivedTab, preserved: bool| {
                    if preserved {
                        let saved_url = t.saved_url.clone().filter(|u| u != &t.url);
                        let saved_title = t.saved_title.clone().filter(|st| st != &t.title);
                        SavedTab { url: t.url.clone(), title: t.title.clone(), open: t.open, saved_url, saved_title }
                    } else {
                        SavedTab { url: t.url.clone(), title: t.title.clone(), open: true, saved_url: None, saved_title: None }
                    }
                };
                let folders = a
                    .folders
                    .iter()
                    .filter(|f| f.section == Section::Kept)
                    .chain(a.folders.iter().filter(|f| f.section == Section::Regular))
                    .map(|f| saved_archived_folder(f))
                    .collect();
                SavedArchivedSpace {
                    id: a.id.0,
                    name: a.name.clone(),
                    hue: a.hue,
                    color: a.color.clone(),
                    pinned: a.pinned.iter().map(|t| save_tab(t, true)).collect(),
                    kept: a.kept.iter().map(|t| save_tab(t, true)).collect(),
                    folders,
                    tabs: a.tabs.iter().map(|t| save_tab(t, false)).collect(),
                    active: a.active,
                    splits: a
                        .splits
                        .iter()
                        .map(|sp| SavedSplit { a: sp.a, b: sp.b, stacked: sp.axis == Axis::Column, share: sp.share })
                        .collect(),
                    archived_at: a.archived_at,
                    since: a.since,
                    jar: Some(a.jar.0),
                }
            })
            .collect(),
        next_jar: b.next_jar(),
        wipe_original: b.wipe_original,
        shelf_clock: b.shelf_clock(),
        archived_folders: b
            .archived_folders
            .iter()
            .map(|a| {
                // The space's name now, when it is still here: a rename since must not lose it.
                let space = b.space(a.space).map_or_else(|| a.space_name.clone(), |s| s.name.clone());
                SavedArchivedFolder { id: a.id.0, space, folder: saved_archived_folder(&a.folder), archived_at: a.archived_at, position: Some(a.position), since: a.since }
            })
            .collect(),
    }
}

fn saved_archived_tab(t: &ArchivedTab, preserved: bool) -> SavedTab {
    if preserved {
        let saved_url = t.saved_url.clone().filter(|u| u != &t.url);
        let saved_title = t.saved_title.clone().filter(|st| st != &t.title);
        SavedTab { url: t.url.clone(), title: t.title.clone(), open: t.open, saved_url, saved_title }
    } else {
        SavedTab { url: t.url.clone(), title: t.title.clone(), open: true, saved_url: None, saved_title: None }
    }
}

fn saved_archived_folder(f: &ArchivedFolder) -> SavedFolder {
    let tabs = f.tabs.iter().map(|t| saved_archived_tab(t, f.section == Section::Kept)).collect();
    SavedFolder::new(&f.name, f.section, f.open, tabs, &f.color, &f.owner, &f.task)
}

/// A saved folder as an archived one, or `None` when its name is empty.
fn archived_folder_of(sf: &SavedFolder) -> Option<ArchivedFolder> {
    let section = if sf.regular { Section::Regular } else { Section::Kept };
    let preserved = section == Section::Kept;
    let clean: String = sf.name.trim().chars().take(crate::model::MAX_FOLDER_NAME).collect();
    if clean.is_empty() {
        return None;
    }
    let tabs = sf
        .tabs
        .iter()
        .map(|st| ArchivedTab {
            url: st.url.clone(),
            title: st.title.clone(),
            open: !preserved || st.open,
            saved_url: if preserved { st.saved_url.clone().filter(|u| u != &st.url) } else { None },
            saved_title: if preserved { st.saved_title.clone().filter(|t| t != &st.title) } else { None },
        })
        .collect();
    let task = sf.folder_task();
    Some(ArchivedFolder { name: clean, section, open: sf.open, tabs, color: sf.folder_color(), owner: sf.folder_owner(), task })
}

// ---- Restoring ----------------------------------------------------------------------------------

/// Rebuilds a browser from a save. Returns `None` for a save with no spaces. Older saves also hold
/// a `history` list, which nothing reads any more.
pub fn restore(saved: &Saved) -> Option<Browser> {
    let first = saved.spaces.first()?;
    let mut b = Browser::new(&first.name);
    let mut ids: Vec<SpaceId> = vec![b.active_space];
    for s in &saved.spaces[1..] {
        ids.push(b.new_space(&s.name));
    }
    for (s, &sid) in saved.spaces.iter().zip(&ids) {
        let add_tab = |b: &mut Browser, st: &SavedTab, preserved: bool| -> Option<crate::TabId> {
            // A saved extension manager tab (Lointain's former `lointain://extensions`, or
            // Chromium's page) comes back as Settings, where extensions are managed now.
            let manager = crate::url::is_extensions(&st.url);
            let url = if manager { crate::url::SETTINGS_URL } else { st.url.as_str() };
            let id = b.new_tab(sid, url).ok()?;
            if let Some(tab) = b.tab_mut(id) {
                tab.title = if manager { "Settings".into() } else { st.title.clone() };
                tab.loading = false;
                if preserved {
                    tab.open = st.open;
                    tab.saved_url = st.saved_url.clone().or_else(|| Some(st.url.clone()));
                    tab.saved_title = st
                        .saved_title
                        .clone()
                        .or_else(|| (!st.title.trim().is_empty()).then(|| st.title.clone()));
                } else {
                    tab.open = true;
                    tab.saved_url = None;
                    tab.saved_title = None;
                }
            }
            Some(id)
        };

        let add_tabs =|b: &mut Browser, tabs: &[SavedTab], preserved: bool| -> Option<Vec<crate::TabId>> { tabs.iter().map(|t| add_tab(b, t, preserved)).collect() };

        let pinned_ids = add_tabs(&mut b, &s.pinned, true)?;
        let mut kept_ids = add_tabs(&mut b, &s.kept, true)?;

        // Restore the folders, skipping empty-named or duplicate-named ones cleanly (folding any
        // orphan tabs into their section's loose list so no tabs are ever lost from a damaged
        // save). `in_folders` has the tabs of all of them: what the saved places count.
        let mut in_folders = Vec::with_capacity(s.folders.len());
        let mut restored_folders: Vec<Folder> = vec![];
        let mut seen_names = std::collections::BTreeSet::new();
        let mut orphan_regular_ids = vec![];
        for (want_regular, section) in [(false, Section::Kept), (true, Section::Regular)] {
            for sf in s.folders.iter().filter(|f| f.regular == want_regular) {
                let preserved = section == Section::Kept;
                let f_tabs = add_tabs(&mut b, &sf.tabs, preserved)?;
                in_folders.push((section, sf.folder_owner().is_some(), f_tabs.clone()));
                let trimmed = sf.name.trim();
                let clean: String = trimmed.chars().take(crate::model::MAX_FOLDER_NAME).collect();
                if !clean.is_empty() && seen_names.insert(clean.to_ascii_lowercase()) {
                    let fid = FolderId(b.alloc_id());
                    restored_folders.push(Folder {
                        id: fid,
                        name: clean,
                        section,
                        open: sf.open,
                        tabs: f_tabs,
                        color: sf.folder_color(),
                        owner: sf.folder_owner(),
                        task: sf.folder_task(),
                    });
                } else if preserved {
                    kept_ids.extend(f_tabs);
                } else {
                    orphan_regular_ids.extend(f_tabs);
                }
            }
        }

        let loose = add_tabs(&mut b, &s.tabs, false)?;
        // `active` and `splits` are places in this order.
        let folders = in_folders.iter().map(|(section, agents, tabs)| (*section, *agents, &tabs[..]));
        let order: Vec<crate::TabId> = sidebar_order(&pinned_ids, &kept_ids[..s.kept.len()], folders, &loose).copied().collect();
        let mut regular_ids = orphan_regular_ids;
        regular_ids.extend(loose);

        // Put tabs back in saved order, preserving open/closed state.
        let active_candidate = s.active.and_then(|i| order.get(i).copied()).filter(|id| b.tab(*id).is_some_and(|t| t.open));
        let valid_splits: Vec<Split> = {
            let mut seen = std::collections::BTreeSet::new();
            s.splits
                .iter()
                .filter_map(|saved| {
                    let (&a, &b_id) = (order.get(saved.a)?, order.get(saved.b)?);
                    if a == b_id
                        || !b.tab(a).is_some_and(|t| t.open)
                        || !b.tab(b_id).is_some_and(|t| t.open)
                        || !seen.insert(a)
                        || !seen.insert(b_id)
                    {
                        return None;
                    }
                    let share = if saved.share == 0 { Split::EVEN } else { saved.share.clamp(Split::MIN, Split::MAX) };
                    Some(Split { a, b: b_id, axis: if saved.stacked { Axis::Column } else { Axis::Row }, share })
                })
                .collect()
        };

        let sp = b.spaces.iter_mut().find(|x| x.id == sid)?;
        sp.hue = s.hue;
        sp.color = s.color.clone().filter(|c| crate::theme::parse_hex(c).is_some());
        sp.pinned = pinned_ids;
        sp.kept = kept_ids;
        sp.folders = restored_folders;
        sp.tabs = regular_ids;
        sp.active = active_candidate;
        sp.splits = valid_splits;
    }
    let active = ids.get(saved.active_space).copied().unwrap_or(ids[0]);
    b.switch_space(active).ok()?;
    b.drop_agent_tabs();
    load_archives(&mut b, saved);
    let jars = saved.spaces.iter().map(|s| s.jar).collect();
    restore_jars(&mut b, saved, jars);
    Some(b)
}

/// [`restore`] with "Restore previous session" off: only the loose open tabs are left behind, and
/// no tab is selected. What a person set up stays: the spaces with their colours and logins,
/// folders with their tabs, pinned and kept tabs, and the shelf.
pub fn restore_without_open_tabs(saved: &Saved) -> Option<Browser> {
    let mut b = restore(saved)?;
    let loose: Vec<crate::TabId> = b.spaces.iter().flat_map(|s| s.tabs.iter().copied()).collect();
    for id in loose {
        // Ends a split the tab was in, too.
        let _ = b.close_tab(id);
    }
    for s in &mut b.spaces {
        s.active = None;
    }
    Some(b)
}

/// Puts back `spaces`, the jar each normal space takes (in order), and every archive's saved
/// jar (see [`Browser::restore_jars`]).
fn restore_jars(b: &mut Browser, saved: &Saved, spaces: Vec<Option<u64>>) {
    let mut s = spaces;
    s.resize(b.spaces.iter().filter(|s| !s.private).count(), None);
    let a: Vec<Option<u64>> = saved.archived.iter().map(|a| a.jar).collect();
    b.restore_jars(&s, &a, saved.next_jar);
    b.wipe_original = saved.wipe_original;
}

fn load_archives(b: &mut Browser, saved: &Saved) {
    for sf in &saved.archived_folders {
        let Some(folder) = archived_folder_of(&sf.folder) else { continue };
        // The space it came from, found again by name; a space gone since gives none, and
        // restoring then lands in the current space.
        let space = b.spaces.iter().find(|s| !s.private && s.name == sf.space).map(|s| s.id).unwrap_or(SpaceId(0));
        b.push_restored_folder_archive(ArchivedFolderEntry {
            id: ArchiveId(sf.id),
            space,
            space_name: sf.space.clone(),
            folder,
            archived_at: sf.archived_at,
            position: sf.position.unwrap_or(usize::MAX),
            since: sf.since,
        });
    }
    for sa in &saved.archived {
        let to_tab = |st: &SavedTab, preserved: bool| {
            if preserved {
                ArchivedTab {
                    url: st.url.clone(),
                    title: st.title.clone(),
                    open: st.open,
                    saved_url: st.saved_url.clone().filter(|u| u != &st.url),
                    saved_title: st.saved_title.clone().filter(|t| t != &st.title),
                }
            } else {
                ArchivedTab {
                    url: st.url.clone(),
                    title: st.title.clone(),
                    open: true,
                    saved_url: None,
                    saved_title: None,
                }
            }
        };
        // Tag each tab with its original sidebar_order index before orphan/duplicate folder folding,
        // so `active` and `splits` remap cleanly to the post-folding sidebar_order indices.
        let mut orig_idx = 0usize;
        let pinned_tagged: Vec<(usize, ArchivedTab)> = sa.pinned.iter().map(|t| { let i = orig_idx; orig_idx += 1; (i, to_tab(t, true)) }).collect();
        let mut kept_tagged: Vec<(usize, ArchivedTab)> = sa.kept.iter().map(|t| { let i = orig_idx; orig_idx += 1; (i, to_tab(t, true)) }).collect();
        // Assign original indices to folders in sidebar_order (kept folders, regular non-agent, regular agent)
        // matching `sidebar_order`.
        let mut folder_orig: Vec<Vec<usize>> = vec![Vec::new(); sa.folders.len()];
        let folder_groups = [
            (false, false), // Kept non-agent
            (false, true),  // Kept agent (should not occur, kept for completeness)
        ];
        for &(want_regular, want_agent) in &folder_groups {
            for (fi, sf) in sa.folders.iter().enumerate() {
                if sf.regular == want_regular && sf.folder_owner().is_some() == want_agent {
                    for _ in &sf.tabs {
                        folder_orig[fi].push(orig_idx);
                        orig_idx += 1;
                    }
                }
            }
        }
        // Regular non-agent folders come before loose tabs; regular agent folders come after loose tabs.
        for (fi, sf) in sa.folders.iter().enumerate() {
            if sf.regular && sf.folder_owner().is_none() {
                for _ in &sf.tabs {
                    folder_orig[fi].push(orig_idx);
                    orig_idx += 1;
                }
            }
        }
        let loose_tagged: Vec<(usize, ArchivedTab)> = sa.tabs.iter().map(|t| { let i = orig_idx; orig_idx += 1; (i, to_tab(t, false)) }).collect();
        for (fi, sf) in sa.folders.iter().enumerate() {
            if sf.regular && sf.folder_owner().is_some() {
                for _ in &sf.tabs {
                    folder_orig[fi].push(orig_idx);
                    orig_idx += 1;
                }
            }
        }

        let mut folders_tagged: Vec<(ArchivedFolder, Vec<usize>)> = Vec::new();
        let mut seen_names = std::collections::BTreeSet::new();
        let mut orphan_regular: Vec<(usize, ArchivedTab)> = Vec::new();
        for (want_regular, section) in [(false, Section::Kept), (true, Section::Regular)] {
            for (fi, sf) in sa.folders.iter().enumerate().filter(|(_, f)| f.regular == want_regular) {
                let preserved = section == Section::Kept;
                let f_tabs: Vec<ArchivedTab> = sf.tabs.iter().map(|t| to_tab(t, preserved)).collect();
                let origs = &folder_orig[fi];
                let clean: String = sf.name.trim().chars().take(crate::model::MAX_FOLDER_NAME).collect();
                if !clean.is_empty() && seen_names.insert(clean.to_ascii_lowercase()) {
                    folders_tagged.push((
                        ArchivedFolder { name: clean, section, open: sf.open, tabs: f_tabs, color: sf.folder_color(), owner: sf.folder_owner(), task: sf.folder_task() },
                        origs.clone(),
                    ));
                } else if preserved {
                    kept_tagged.extend(origs.iter().copied().zip(f_tabs));
                } else {
                    orphan_regular.extend(origs.iter().copied().zip(f_tabs));
                }
            }
        }
        let mut tabs_tagged = orphan_regular;
        tabs_tagged.extend(loose_tagged);

        // Compute final sidebar_order mapping: old index -> (new index, open).
        let mut remap: HashMap<usize, (usize, bool)> = HashMap::new();
        let mut new_idx = 0usize;
        for (oi, t) in &pinned_tagged {
            remap.insert(*oi, (new_idx, t.open));
            new_idx += 1;
        }
        for (oi, t) in &kept_tagged {
            remap.insert(*oi, (new_idx, t.open));
            new_idx += 1;
        }
        let kept_f_slice: Vec<_> = folders_tagged.iter().filter(|(f, _)| f.section == Section::Kept).collect();
        let reg_f_slice: Vec<_> = folders_tagged.iter().filter(|(f, _)| f.section == Section::Regular && f.owner.is_none()).collect();
        let agent_f_slice: Vec<_> = folders_tagged.iter().filter(|(f, _)| f.section == Section::Regular && f.owner.is_some()).collect();
        for (f, origs) in kept_f_slice {
            for (oi, t) in origs.iter().zip(&f.tabs) {
                remap.insert(*oi, (new_idx, t.open));
                new_idx += 1;
            }
        }
        for (f, origs) in reg_f_slice {
            for (oi, t) in origs.iter().zip(&f.tabs) {
                remap.insert(*oi, (new_idx, t.open));
                new_idx += 1;
            }
        }
        for (oi, t) in &tabs_tagged {
            remap.insert(*oi, (new_idx, t.open));
            new_idx += 1;
        }
        for (f, origs) in agent_f_slice {
            for (oi, t) in origs.iter().zip(&f.tabs) {
                remap.insert(*oi, (new_idx, t.open));
                new_idx += 1;
            }
        }

        let pinned: Vec<ArchivedTab> = pinned_tagged.into_iter().map(|(_, t)| t).collect();
        let kept: Vec<ArchivedTab> = kept_tagged.into_iter().map(|(_, t)| t).collect();
        let folders: Vec<ArchivedFolder> = folders_tagged.into_iter().map(|(f, _)| f).collect();
        let tabs: Vec<ArchivedTab> = tabs_tagged.into_iter().map(|(_, t)| t).collect();

        let active_idx = sa.active.and_then(|i| remap.get(&i).copied()).filter(|&(_, open)| open).map(|(ni, _)| ni);
        let mut seen_splits = std::collections::BTreeSet::new();
        let splits: Vec<ArchivedSplit> = sa
            .splits
            .iter()
            .filter_map(|sp| {
                let (a, a_open) = remap.get(&sp.a).copied()?;
                let (b, b_open) = remap.get(&sp.b).copied()?;
                if a == b || !a_open || !b_open || !seen_splits.insert(a) || !seen_splits.insert(b) {
                    return None;
                }
                let share = if sp.share == 0 { Split::EVEN } else { sp.share.clamp(Split::MIN, Split::MAX) };
                Some(ArchivedSplit {
                    a,
                    b,
                    axis: if sp.stacked { Axis::Column } else { Axis::Row },
                    share,
                })
            })
            .collect();
        let name = if sa.name.trim().is_empty() { "Unnamed Space".into() } else { sa.name.clone() };
        b.push_restored_archive(ArchivedSpace {
            id: ArchiveId(sa.id),
            name,
            hue: sa.hue,
            color: sa.color.clone().filter(|c| crate::theme::parse_hex(c).is_some()),
            pinned,
            kept,
            folders,
            tabs,
            active: active_idx,
            splits,
            archived_at: sa.archived_at,
            since: sa.since,
            jar: Default::default(),
        });
    }
    b.set_shelf_clock(saved.shelf_clock);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_tab_of_an_earlier_build_goes_and_its_folder_keeps_the_answer() {
        let json = r#"{"spaces":[{"name":"Personal","pinned":[{"url":"https://p.example","title":"P"}],"kept":[],"folders":[
            {"name":"Ferry","regular":true,"open":true,"tabs":[],"agent":"Claude Code","agent_done":true,"agent_result":"17:45.",
             "task":{"conversation":2,"turns":[["When?","At noon."]],"words":"The last one?","sentence":"17:45.","answer":"17:45.\nPier 2."}}],
            "tabs":[{"url":"https://a.example","title":"A"},{"url":"lointain://agent","title":"Agent"},{"url":"https://b.example","title":"B"}],"active":2,"splits":[{"a":1,"b":2,"stacked":false,"share":500}]}],"active_space":0}"#;
        let b = restore(&serde_json::from_str(json).unwrap()).unwrap();
        assert!(b.tabs.values().all(|t| t.url != "lointain://agent"));
        assert_eq!(b.current().tabs.len(), 2);
        assert!(b.current().active.is_some_and(|t| b.tab(t).is_some()) && b.current().splits.is_empty());
        let task = b.current().folders[0].task.as_deref().unwrap();
        assert_eq!((task.words.as_str(), task.answer.as_deref()), ("The last one?", Some("17:45.\nPier 2.")));
        assert_eq!(task.turns, [("When?".to_string(), "At noon.".to_string())]);
        assert!(b.check().is_empty(), "{:?}", b.check());
    }

    #[test]
    fn a_task_stays_with_its_folder_and_one_cut_off_by_a_quit_says_so() {
        use crate::agent_task::{Outcome, Task};
        let mut b = Browser::new_profile();
        let s = b.active_space;
        let mut folder = |name: &str, task: Task, done: bool| {
            let fid = b.create_agent_folder(s, name, "Claude Code").unwrap();
            b.set_task(fid, task).unwrap();
            if done {
                b.hand_back_folder(s, fid).unwrap();
            }
            fid
        };
        folder("running", Task::new("one"), false);
        folder("answered", Task { sentence: Some("17:45.".into()), answer: Some("17:45.\nFrom Pier 2.".into()), ..Task::new("two") }, true);
        folder("failed", Task { outcome: Some(Outcome::Offline), detail: Some("no route".into()), ..Task::new("three") }, true);
        let kept = folder("kept", Task { sentence: Some("Yes.".into()), ..Task::new("four") }, true);
        b.convert_folder(s, kept, Section::Kept).unwrap();
        let back = restore(&save(&b)).unwrap();
        let task = |name: &str| back.current().folders.iter().find(|f| f.name == name).unwrap().task.as_deref().cloned().unwrap();
        assert_eq!(task("running"), Task { outcome: Some(Outcome::Interrupted), ..Task::new("one") });
        assert_eq!(task("answered").answer.as_deref(), Some("17:45.\nFrom Pier 2."));
        assert_eq!((task("answered").sentence.as_deref(), task("answered").outcome), (Some("17:45."), None));
        assert_eq!((task("failed").outcome, task("failed").detail.as_deref()), (Some(Outcome::Offline), Some("no route")));
        assert_eq!(task("kept").sentence.as_deref(), Some("Yes."));
        assert_eq!(task("kept").outcome, None);
    }

    #[test]
    fn folder_colour_owner_and_archived_folders_round_trip_and_old_saves_load() {
        let mut b = Browser::new("Personal");
        let s1 = b.active_space;
        let a = b.new_tab(s1, "https://a.example").unwrap();
        let f = b.create_agent_folder(s1, "Run", "claude").unwrap();
        b.new_tab_in_folder(s1, f, "https://x.example").unwrap();
        b.hand_back_folder(s1, f).unwrap();
        b.set_folder_result(s1, f, "Two fares found.").unwrap();
        b.set_folder_color(s1, f, Some(SpaceColor::Own("#aabbcc".into()))).unwrap();
        let k = b.create_folder(s1, "Keep", Section::Kept, &[a]).unwrap();
        b.set_folder_color(s1, k, Some(SpaceColor::Palette(2))).unwrap();
        let t = b.new_tab(s1, "https://gone.example").unwrap();
        let g = b.create_folder(s1, "Gone", Section::Regular, &[t]).unwrap();
        b.archive_folder(s1, g, 7).unwrap();

        let json = serde_json::to_string(&save(&b)).unwrap();
        let r = restore(&serde_json::from_str(&json).unwrap()).unwrap();
        let mut damaged = save(&b);
        damaged.archived_folders[0].id = crate::model::ID_LIMIT;
        assert!(restore(&damaged).unwrap().archived_folders[0].id.0 < crate::model::ID_LIMIT, "no id the engine numbers other pages with");
        assert!(r.check().is_empty(), "{:?}", r.check());
        let sp = r.current();
        let run = sp.folders.iter().find(|x| x.name == "Run").unwrap();
        assert_eq!(run.owner, Some(FolderOwner { agent: "claude".into(), done: true, result: Some("Two fares found.".into()) }));
        assert_eq!(run.color, Some(SpaceColor::Own("#aabbcc".into())));
        let keep = sp.folders.iter().find(|x| x.name == "Keep").unwrap();
        assert_eq!((keep.color.clone(), keep.owner.clone()), (Some(SpaceColor::Palette(2)), None));
        assert_eq!(r.archived_folders.len(), 1);
        let af = &r.archived_folders[0];
        assert_eq!((af.space, af.space_name.as_str(), af.archived_at), (sp.id, "Personal", 7));
        assert_eq!(af.folder.tabs[0].url, "https://gone.example");

        // A run cannot outlive a restart: a running owner comes back handed back.
        let mut running = r.clone();
        let rs = running.active_space;
        let rf = running.create_agent_folder(rs, "Live run", "codex").unwrap();
        let after = restore(&serde_json::from_str(&serde_json::to_string(&save(&running)).unwrap()).unwrap()).unwrap();
        let live = after.current().folders.iter().find(|f| f.name == "Live run").unwrap();
        assert_eq!(live.owner, Some(FolderOwner { agent: "codex".into(), done: true, result: None }));
        let _ = rf;

        // A space renamed after archiving still finds its folder after a restart.
        let mut r2 = r.clone();
        let sid = r2.active_space;
        r2.rename_space(sid, "Office").unwrap();
        let r3 = restore(&serde_json::from_str(&serde_json::to_string(&save(&r2)).unwrap()).unwrap()).unwrap();
        assert_eq!(r3.archived_folders[0].space, r3.active_space);
        assert_eq!(r3.archived_folders[0].space_name, "Office");

        // A save from before folders had colours, owners or archives loads as before.
        let old = r#"{"spaces":[{"name":"P","hue":0,"pinned":[],"folders":[{"name":"F","regular":true,"tabs":[{"url":"https://o.example","title":"O"}]}],"tabs":[],"active":null}],"active_space":0,"history":[]}"#;
        let o = restore(&serde_json::from_str(old).unwrap()).unwrap();
        let f = &o.current().folders[0];
        assert_eq!((f.color.clone(), f.owner.clone()), (None, None));
        assert!(o.archived_folders.is_empty());
        // And a save with none of them writes none of their keys.
        let plain = serde_json::to_string(&save(&o)).unwrap();
        assert!(!plain.contains("agent") && !plain.contains("hue\":null") && !plain.contains("archived_folders"), "{plain}");
    }

    /// A session written by build 0.2.2 (`tests/fixtures/session-0.2.2.json`, made with the real
    /// app: folders and Spaces archived by its own commands) loads with nothing lost, says nothing
    /// new when saved again.
    #[test]
    fn a_session_with_archives_from_the_build_before_the_shelf_loads_whole() {
        let json = include_str!("../tests/fixtures/session-0.2.2.json");
        let saved: Saved = serde_json::from_str(json).unwrap();
        let mut b = restore(&saved).unwrap();
        assert!(b.check().is_empty(), "{:?}", b.check());
        let spaces: Vec<_> = b.archived.iter().map(|a| (a.name.as_str(), a.jar.0, a.total_tab_count(), a.archived_at)).collect();
        assert_eq!(spaces, [("Work", 1, 0, 1_797_984_968), ("Side", 2, 5, 1_797_984_990)]);
        assert_eq!((b.archived[1].splits.len(), b.archived[1].active, b.archived[1].hue), (1, Some(3), 2));
        let folders: Vec<_> = b.archived_folders.iter().map(|a| (a.folder.name.as_str(), a.folder.section, a.folder.tabs.len(), a.position, a.space == b.active_space)).collect();
        assert_eq!(folders, [("Reading", Section::Kept, 2, 0, true), ("Trip", Section::Regular, 2, 1, true), ("Agent run", Section::Regular, 1, 1, true)]);
        assert_eq!(b.archived_folders[0].folder.tabs[1].saved_title.as_deref(), Some("Home"), "a link keeps its origin");
        assert_eq!(b.archived_folders[1].folder.color, Some(SpaceColor::Own("#aabbcc".into())));
        assert_eq!(b.archived_folders[2].folder.owner, Some(FolderOwner { agent: "claude".into(), done: true, result: None }));

        assert_eq!(save(&b), saved, "and an older build reads back what it wrote");

        // It was promised to wait: its time starts at this build's first start, 400 days later, not
        // the day it was archived, and only once, however often the browser starts.
        const DAY: u64 = 86_400;
        let first = 1_797_984_990 + 400 * DAY;
        assert!(b.start_shelf_time(first));
        assert!(b.past_their_time(30, first).is_empty(), "nothing goes at the upgrade");
        let mut again = restore(&serde_json::from_str(&serde_json::to_string(&save(&b)).unwrap()).unwrap()).unwrap();
        assert!(!again.start_shelf_time(first + 29 * DAY), "a later start does not start it again");
        assert!(again.past_their_time(30, first + 30 * DAY - 1).is_empty());
        assert_eq!(again.past_their_time(30, first + 30 * DAY).len(), 5, "three folders and two Spaces");

        // Restored, each is whole again, the agent's folder waiting for an answer.
        let here = b.active_space;
        let run = b.archived_folders[2].id;
        let (_, f, _) = b.restore_archived_folder(run, here).unwrap();
        assert!(b.current().folder(f).unwrap().owner.as_ref().is_some_and(|o| o.done));
        let side = b.archived[1].id;
        let sid = b.restore_archived_space(side).unwrap();
        assert_eq!((b.space(sid).unwrap().jar.0, b.space(sid).unwrap().splits.len()), (2, 1));
        assert!(b.check().is_empty(), "{:?}", b.check());
    }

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
        b.set_color(w, crate::model::SpaceColor::Own("#A1B2C3".into())).unwrap();
        b.set_color(s1, crate::model::SpaceColor::Palette(3)).unwrap();
        b.switch_space(s1).unwrap();
        let saved = save(&b);
        let r = restore(&saved).unwrap();
        assert!(r.check().is_empty());
        assert_eq!(save(&r), saved);
        assert_eq!(r.spaces[1].color.as_deref(), Some("#A1B2C3"), "a picked colour comes back");
        assert_eq!((r.spaces[0].hue, r.spaces[0].color.as_deref()), (3, None), "and a palette pick");
        assert_eq!(r.current().name, "Personal");
        assert_eq!(r.active_tab().unwrap().url, "https://c.example");
    }

    /// Extensions are managed in Settings now: a saved `lointain://extensions` or
    /// `chrome://extensions` tab comes back as Settings, never as a tab of its own.
    #[test]
    fn saved_extension_manager_tabs_come_back_as_settings() {
        let saved = r#"{"spaces":[{"name":"Personal","hue":0,"pinned":[],"tabs":[
            {"url":"lointain://extensions","title":"Extensions"},
            {"url":"chrome://extensions/?id=cfgkpmnofieeifbffhinkhnpglkipllp","title":"Extensions"},
            {"url":"https://a.example","title":"A"}],"active":2}],"active_space":0,"history":[]}"#;
        let saved: Saved = serde_json::from_str(saved).unwrap();
        let r = restore(&saved).unwrap();
        assert!(r.check().is_empty());
        let urls: Vec<(&str, &str)> = r.current().ordered().filter_map(|id| r.tab(id)).map(|t| (t.url.as_str(), t.title.as_str())).collect();
        assert_eq!(urls, vec![(crate::url::SETTINGS_URL, "Settings"), (crate::url::SETTINGS_URL, "Settings"), ("https://a.example", "A")]);
    }

    #[test]
    fn saved_blue_palette_index_zero_is_never_remapped_to_grey() {
        let theme = crate::theme::Theme::default_theme();
        let legacy = r#"{"spaces":[{"name":"Personal","hue":0,"pinned":[],"tabs":[],"active":null},{"name":"Work","hue":1,"pinned":[],"tabs":[],"active":null}],"active_space":0,"history":[]}"#;
        let saved: Saved = serde_json::from_str(legacy).unwrap();
        let r = restore(&saved).unwrap();
        assert_eq!(r.spaces[0].hue, 0);
        assert_eq!(r.spaces[0].color(&theme), "#8FB3E6", "saved hue 0 remains Blue");
        assert_eq!(r.spaces[1].hue, 1);
        assert_eq!(r.spaces[1].color(&theme), "#E7A3B1", "saved hue 1 remains Pink");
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
        let r = restore(&save(&b)).unwrap();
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
        forget_visit(&mut h, "https://news.ycombinator.com/");
        assert_eq!((h.len(), h[0].visits), (3, 1), "only the visit that failed");
        forget_visit(&mut h, "https://news.ycombinator.com/");
        assert_eq!(h.len(), 2, "its only visit failed: no trace");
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

    #[test]
    fn history_skips_internal_urls_preserves_timestamps_and_removes_pages_and_ranges() {
        let mut h = vec![];
        visit(&mut h, "lointain://history", "History", 1_797_118_000, 100);
        visit(&mut h, "lointain://settings", "Settings", 1_797_118_001, 100);
        assert!(h.is_empty(), "internal lointain:// pages never enter history");

        visit(&mut h, "https://a.example", "A", 1_797_118_100, 100);
        visit(&mut h, "https://b.example", "B", 1_797_118_200, 100);
        visit(&mut h, "https://a.example/", "A updated", 1_797_118_200, 100);
        assert_eq!(h.len(), 2);
        assert_eq!(h[1].url, "https://a.example", "revisited entry moves to most-recent tail");
        assert_eq!(h[1].visits, 2);
        assert_eq!(h[1].title, "A updated");

        remove(&mut h, &Gone { urls: vec!["https://a.example/".into()], ..Gone::span((0, 1_797_118_200)) });
        assert_eq!(h.len(), 1, "the page named; b's last visit is just outside the range");
        remove(&mut h, &Gone::span((1_797_118_200, 1_797_118_201)));
        assert!(h.is_empty());
    }

    /// History is in a database of its own now: a save from before still brings its tabs back,
    /// and the next one holds no address that is only in history.
    #[test]
    fn an_old_save_with_history_in_it_still_restores_its_tabs() {
        let old = r#"{"spaces":[{"name":"P","hue":0,"pinned":[],"tabs":[{"url":"https://a.example","title":"A"}],"active":0}],"active_space":0,
            "history":[{"url":"https://visited.example/","title":"V","visits":3,"last":1797118200}]}"#;
        let b = restore(&serde_json::from_str(old).unwrap()).unwrap();
        assert_eq!(b.active_tab().unwrap().url, "https://a.example");
        let json = serde_json::to_string(&save(&b)).unwrap();
        assert!(!json.contains("history") && !json.contains("visited.example"), "{json}");
    }
}

#[cfg(test)]
mod split_tests {
    use super::*;
    use crate::model::Side;

    #[test]
    fn a_split_and_its_axis_round_trip() {
        let mut b = Browser::new("Personal");
        let s = b.active_space;
        let x = b.new_tab(s, "https://x.example").unwrap();
        let y = b.new_tab(s, "https://y.example").unwrap();
        let z = b.new_tab(s, "https://z.example").unwrap();
        b.pin(z).unwrap();
        b.split(x, z, Side::Bottom).unwrap();
        b.select_tab(y).unwrap();
        let saved = save(&b);
        assert_eq!(saved.spaces[0].splits, vec![SavedSplit { a: 1, b: 0, stacked: true, share: 500 }]);
        let r = restore(&saved).unwrap();
        assert!(r.check().is_empty());
        let sp = r.current().splits[0];
        assert_eq!((r.tab(sp.a).unwrap().url.as_str(), r.tab(sp.b).unwrap().url.as_str(), sp.axis), ("https://x.example", "https://z.example", Axis::Column));
        assert_eq!(save(&r), saved);
    }

    #[test]
    fn an_old_save_with_no_splits_loads_and_a_broken_split_is_dropped() {
        let old = r#"{"spaces":[{"name":"P","hue":0,"pinned":[],"tabs":[{"url":"https://a.example","title":""},{"url":"https://b.example","title":""}],"active":0}],"active_space":0,"history":[]}"#;
        let saved: Saved = serde_json::from_str(old).unwrap();
        let r = restore(&saved).unwrap();
        assert!(r.current().splits.is_empty());
        // A split saved before the divider existed has no share: it comes back even.
        let unshared = old.replace(r#""active":0}"#, r#""active":0,"splits":[{"a":0,"b":1,"stacked":false}]}"#);
        let r = restore(&serde_json::from_str(&unshared).unwrap()).unwrap();
        assert_eq!(r.current().splits[0].share, Split::EVEN);
        let mut bad = saved.clone();
        bad.spaces[0].splits = vec![SavedSplit { a: 0, b: 0, stacked: false, share: 0 }, SavedSplit { a: 0, b: 9, stacked: false, share: 0 }, SavedSplit { a: 1, b: 0, stacked: false, share: 9999 }];
        let r = restore(&bad).unwrap();
        assert!(r.check().is_empty());
        assert_eq!(r.current().splits.len(), 1, "only the good one stays");
        assert_eq!(r.current().splits[0].share, Split::MAX, "a damaged share is held to the range");
    }

    #[test]
    fn markers_folders_collapse_closed_and_original_url_round_trip_and_exclude_private() {
        let mut b = Browser::first_run(&["Dolomites".into(), "Work".into()]);
        let s = b.spaces[0].id;
        let pin_open = b.new_tab(s, "https://meteo.example/now").unwrap();
        b.tab_mut(pin_open).unwrap().title = "Meteo".into();
        b.pin(pin_open).unwrap();
        let pin_closed = b.new_tab(s, "https://maps.example/alps").unwrap();
        b.tab_mut(pin_closed).unwrap().title = "Topo Map".into();
        b.pin(pin_closed).unwrap();
        b.close_page(pin_closed).unwrap();

        let kept_away = b.new_tab(s, "https://rifugi.example/lagazuoi").unwrap();
        b.tab_mut(kept_away).unwrap().title = "Lagazuoi".into();
        b.keep_tab(kept_away).unwrap();
        b.tab_mut(kept_away).unwrap().url = "https://rifugi.example/lagazuoi/ridge".into();
        b.tab_mut(kept_away).unwrap().title = "Ridge Trail".into();

        let kept_in_folder_closed = b.new_tab(s, "https://huts.example/nuvolau").unwrap();
        b.tab_mut(kept_in_folder_closed).unwrap().title = "Nuvolau".into();
        let kept_in_folder_open = b.new_tab(s, "https://huts.example/averau").unwrap();
        b.tab_mut(kept_in_folder_open).unwrap().title = "Averau".into();
        let kf = b.create_folder(s, "Huts", Section::Kept, &[kept_in_folder_closed, kept_in_folder_open]).unwrap();
        b.close_page(kept_in_folder_closed).unwrap();
        b.set_folder_open(s, kf, false).unwrap();

        let reg_in_folder = b.new_tab(s, "https://gear.example/boots").unwrap();
        let rf = b.create_folder(s, "Packing", Section::Regular, &[reg_in_folder]).unwrap();
        b.set_folder_open(s, rf, true).unwrap();
        let reg_loose = b.new_tab(s, "https://trains.example/bolzano").unwrap();
        b.select_tab(kept_away).unwrap();

        // Add private kept links & folder — must NEVER leak to saved session.
        let (priv_id, _) = b.open_private("Private");
        let priv_tab = b.new_tab(priv_id, "https://secret.example").unwrap();
        b.keep_tab(priv_tab).unwrap();
        let _ = b.create_folder(priv_id, "SecretFolder", Section::Kept, &[priv_tab]).unwrap();
        b.switch_space(s).unwrap();

        let saved = save(&b);
        let json = serde_json::to_string(&saved).unwrap();
        assert!(!json.contains("secret.example"), "private kept link must never persist");
        assert!(!json.contains("SecretFolder"), "private folder must never persist");

        let parsed: Saved = serde_json::from_str(&json).unwrap();
        let r = restore(&parsed).unwrap();
        assert!(r.check().is_empty());
        let rs = &r.spaces[0];
        assert_eq!(rs.pinned.len(), 2);
        assert!(r.tab(rs.pinned[0]).unwrap().open);
        assert!(!r.tab(rs.pinned[1]).unwrap().open, "closed pin stays closed lazily");
        assert_eq!(rs.kept.len(), 1);
        let rk = r.tab(rs.kept[0]).unwrap();
        assert!(rk.is_away());
        assert_eq!(rk.url, "https://rifugi.example/lagazuoi/ridge");
        assert_eq!(rk.original_url(), "https://rifugi.example/lagazuoi");
        assert_eq!(rk.saved_title.as_deref(), Some("Lagazuoi"));
        assert_eq!(rs.folders.len(), 2);
        assert_eq!(rs.folders[0].name, "Huts");
        assert_eq!(rs.folders[0].section, Section::Kept);
        assert!(!rs.folders[0].open, "collapsed folder state persists");
        assert!(!r.tab(rs.folders[0].tabs[0]).unwrap().open, "closed kept member persists as closed");
        assert!(r.tab(rs.folders[0].tabs[1]).unwrap().open);
        assert_eq!(rs.folders[1].name, "Packing");
        assert_eq!(rs.folders[1].section, Section::Regular);
        assert!(rs.folders[1].open);
        assert_eq!(rs.tabs.len(), 1);
        assert_eq!(r.tab(rs.tabs[0]).unwrap().url, "https://trains.example/bolzano");
        assert_eq!(rs.active, Some(rs.kept[0]));
        assert_eq!(save(&r), parsed);
        let _ = reg_loose;
    }

    #[test]
    fn old_pre_markers_session_loads_cleanly_with_pin_saved_url() {
        let old = r#"{"spaces":[{"name":"Personal","hue":0,"pinned":[{"url":"https://mail.example","title":"Mail"}],"tabs":[{"url":"https://news.example","title":"News"}],"active":1}],"active_space":0,"history":[]}"#;
        let saved: Saved = serde_json::from_str(old).unwrap();
        let r = restore(&saved).unwrap();
        assert!(r.check().is_empty());
        let sp = &r.spaces[0];
        assert_eq!(sp.pinned.len(), 1);
        assert!(sp.kept.is_empty());
        assert!(sp.folders.is_empty());
        assert_eq!(sp.tabs.len(), 1);
        let pin = r.tab(sp.pinned[0]).unwrap();
        assert!(pin.open);
        assert_eq!(pin.saved_url.as_deref(), Some("https://mail.example"));
        assert_eq!(sp.active, Some(sp.tabs[0]));
    }

    #[test]
    fn archived_spaces_round_trip_losslessly_with_stable_identity_and_backward_compatibility() {
        let mut b = Browser::first_run(&["Personal".into(), "Dolomites".into(), "Work".into()]);
        let dolomites = b.spaces[1].id;
        b.set_color(dolomites, crate::model::SpaceColor::Own("#B3AA99".into())).unwrap();

        let pin_open = b.new_tab(dolomites, "https://meteo.example/now").unwrap();
        b.tab_mut(pin_open).unwrap().title = "Meteo".into();
        b.pin(pin_open).unwrap();
        let pin_closed = b.new_tab(dolomites, "https://maps.example/alps").unwrap();
        b.tab_mut(pin_closed).unwrap().title = "Topo Map".into();
        b.pin(pin_closed).unwrap();
        b.close_page(pin_closed).unwrap();

        let kept_away = b.new_tab(dolomites, "https://rifugi.example/lagazuoi").unwrap();
        b.tab_mut(kept_away).unwrap().title = "Lagazuoi".into();
        b.keep_tab(kept_away).unwrap();
        b.tab_mut(kept_away).unwrap().url = "https://rifugi.example/lagazuoi/ridge".into();
        b.tab_mut(kept_away).unwrap().title = "Ridge Trail".into();

        let kf_closed = b.new_tab(dolomites, "https://huts.example/nuvolau").unwrap();
        b.tab_mut(kf_closed).unwrap().title = "Nuvolau".into();
        let kf_open = b.new_tab(dolomites, "https://huts.example/averau").unwrap();
        b.tab_mut(kf_open).unwrap().title = "Averau".into();
        let kf = b.create_folder(dolomites, "Places to stay", Section::Kept, &[kf_closed, kf_open]).unwrap();
        b.close_page(kf_closed).unwrap();
        b.set_folder_open(dolomites, kf, false).unwrap();

        let reg_folder_tab = b.new_tab(dolomites, "https://gear.example/boots").unwrap();
        b.tab_mut(reg_folder_tab).unwrap().title = "Boots".into();
        let rf = b.create_folder(dolomites, "Packing", Section::Regular, &[reg_folder_tab]).unwrap();
        b.set_folder_open(dolomites, rf, true).unwrap();

        let reg_a = b.new_tab(dolomites, "https://sbb.ch/bolzano").unwrap();
        b.tab_mut(reg_a).unwrap().title = "Bolzano train".into();
        let reg_b = b.new_tab(dolomites, "https://fieldwork.press/dolomites").unwrap();
        b.tab_mut(reg_b).unwrap().title = "The Dolomites".into();
        b.split(reg_a, reg_b, Side::Bottom).unwrap();
        b.resize_split(reg_a, 640).unwrap();
        b.select_tab(reg_b).unwrap();

        let (arch_id, closed_ids, orig_idx) = b.archive_space(dolomites, 1_797_125_000).unwrap();
        assert_eq!(orig_idx, 1);
        assert_eq!(closed_ids.len(), 8);
        assert!(b.check().is_empty(), "check after archive: {:?}", b.check());
        assert!(b.spaces.iter().all(|s| s.name != "Dolomites"), "removed from active spaces");
        assert!(b.tabs.values().all(|t| t.space != dolomites), "archived tabs removed from active map");

        // Private space can never be archived; final normal space can never be archived.
        let (priv_id, _) = b.open_private("Private");
        assert_eq!(b.archive_space(priv_id, 1), Err(crate::Refused::AcrossPrivate));
        let work = b.spaces.iter().find(|s| s.name == "Work").unwrap().id;
        let _ = b.archive_space(work, 1_797_126_000).unwrap();
        let personal = b.spaces.iter().find(|s| s.name == "Personal").unwrap().id;
        assert_eq!(b.archive_space(personal, 1_797_127_000), Err(crate::Refused::LastSpace));

        // JSON round-trip preserves stable ArchiveId and every archived field, excluding private.
        let saved = save(&b);
        let json = serde_json::to_string(&saved).unwrap();
        assert!(!json.contains("Private"));
        let parsed: Saved = serde_json::from_str(&json).unwrap();
        let mut r = restore(&parsed).unwrap();
        assert!(r.check().is_empty(), "check after restore: {:?}", r.check());
        assert_eq!(r.archived.len(), 2);
        assert_eq!(r.archived[0].id, arch_id, "ArchiveId stays stable across restarts");
        assert_eq!(r.archived[0].archived_at, 1_797_125_000);
        // An id only a damaged file holds is not kept: tabs made after it would be numbered as
        // the engine's other pages.
        let mut damaged = parsed.clone();
        damaged.archived[0].id = crate::model::ID_LIMIT;
        let mut after = restore(&damaged).unwrap();
        assert!(after.archived[0].id.0 < crate::model::ID_LIMIT);
        assert!(after.new_tab(after.active_space, "https://after.example/").unwrap().0 < crate::model::ID_LIMIT);
        let no_tabs = restore_without_open_tabs(&parsed).unwrap();
        assert_eq!(save(&no_tabs).archived, parsed.archived, "the shelf survives a start without the open tabs");
        assert_eq!(save(&r), parsed);

        // Restoring the archived Space reproduces layout, URLs, metadata, open/closed, collapse, splits, colour, active.
        let restored_sid = r.restore_archived_space(arch_id).unwrap();
        assert!(r.check().is_empty(), "check after unarchive: {:?}", r.check());
        assert_eq!(r.active_space, restored_sid);
        let sp = r.space(restored_sid).unwrap();
        assert_eq!(sp.name, "Dolomites");
        assert_eq!(sp.color.as_deref(), Some("#B3AA99"));
        assert_eq!(sp.pinned.len(), 2);
        assert!(r.tab(sp.pinned[0]).unwrap().open);
        assert!(!r.tab(sp.pinned[1]).unwrap().open);
        assert_eq!(sp.kept.len(), 1);
        let rk = r.tab(sp.kept[0]).unwrap();
        assert!(rk.is_away());
        assert_eq!(rk.url, "https://rifugi.example/lagazuoi/ridge");
        assert_eq!(rk.original_url(), "https://rifugi.example/lagazuoi");
        assert_eq!(rk.saved_title.as_deref(), Some("Lagazuoi"));
        assert_eq!(sp.folders.len(), 2);
        assert_eq!(sp.folders[0].name, "Places to stay");
        assert_eq!(sp.folders[0].section, Section::Kept);
        assert!(!sp.folders[0].open);
        assert!(!r.tab(sp.folders[0].tabs[0]).unwrap().open);
        assert!(r.tab(sp.folders[0].tabs[1]).unwrap().open);
        assert_eq!(sp.folders[1].name, "Packing");
        assert_eq!(sp.folders[1].section, Section::Regular);
        assert!(sp.folders[1].open);
        assert_eq!(sp.tabs.len(), 2);
        assert_eq!(r.tab(sp.tabs[0]).unwrap().url, "https://sbb.ch/bolzano");
        assert_eq!(r.tab(sp.tabs[1]).unwrap().url, "https://fieldwork.press/dolomites");
        assert_eq!(sp.active, Some(sp.tabs[1]));
        assert_eq!(sp.splits.len(), 1);
        assert_eq!(sp.splits[0].axis, Axis::Column);
        assert_eq!(sp.splits[0].share, 640);
        assert_eq!((sp.splits[0].a, sp.splits[0].b), (sp.tabs[0], sp.tabs[1]));
        assert!(sp.ordered().all(|tid| !r.tab(tid).unwrap().loading), "all restored tabs start lazy/non-loading");

        // Backward compatibility: damaged archive JSON sanitizes cleanly.
        let damaged = r#"{"spaces":[{"name":"Personal","hue":0,"pinned":[],"tabs":[],"active":null}],"active_space":0,"history":[],"archived":[{"id":0,"name":"Old","hue":2,"color":"bad-hex","pinned":[],"kept":[],"folders":[{"name":"","regular":false,"open":false,"tabs":[{"url":"https://a.example","title":"A","open":false}]},{"name":"Dup","regular":true,"open":true,"tabs":[{"url":"https://b.example","title":"B"}]},{"name":"dup","regular":true,"open":true,"tabs":[{"url":"https://c.example","title":"C"}]}],"tabs":[],"active":0,"splits":[{"a":0,"b":1,"stacked":false,"share":9999}]}]}"#;
        let parsed_bad: Saved = serde_json::from_str(damaged).unwrap();
        let r_bad = restore(&parsed_bad).unwrap();
        assert!(r_bad.check().is_empty(), "sanitized damaged archive passes check: {:?}", r_bad.check());
        assert_eq!(r_bad.archived.len(), 1);
        assert_ne!(r_bad.archived[0].id.0, 0);
        assert!(r_bad.archived[0].color.is_none());
        assert!(r_bad.archived[0].active.is_none(), "closed tab cannot be active");
        assert!(r_bad.archived[0].splits.is_empty(), "split involving closed tab dropped");
    }

    /// Jars survive a save: each space and archive keeps its own, and the counter goes on.
    #[test]
    fn jars_round_trip_and_an_archive_keeps_its_jar() {
        use crate::model::JarId;
        let mut b = Browser::first_run(&["Personal".into(), "Work".into()]);
        let side = b.new_space("Side");
        b.archive_space(side, 5).unwrap();
        let work = b.spaces[1].id;
        b.renew_jar(work).unwrap();
        let json = serde_json::to_string(&save(&b)).unwrap();
        let r = restore(&serde_json::from_str(&json).unwrap()).unwrap();
        assert_eq!(r.spaces.iter().map(|s| s.jar).collect::<Vec<_>>(), vec![JarId(0), JarId(3)]);
        assert_eq!(r.archived[0].jar, JarId(2));
        assert_eq!(r.next_jar(), 4);
        assert!(r.jar_seeds.is_empty(), "a save with jars copies nothing");
        assert!(r.check().is_empty(), "{:?}", r.check());
    }

    /// The upgrade: a save from before jars keeps the original profile in the first space and
    /// starts every other space and archive as a copy of it, so nobody is signed out.
    #[test]
    fn a_save_from_before_jars_seeds_every_other_space_from_the_original_profile() {
        use crate::model::{JarId, JarPlan};
        let legacy = r#"{"spaces":[{"name":"Personal","hue":0,"pinned":[],"tabs":[],"active":null},{"name":"Work","hue":1,"pinned":[],"tabs":[],"active":null}],"active_space":0,"history":[],"archived":[{"id":9,"name":"Old","hue":2,"pinned":[],"tabs":[],"active":null}]}"#;
        let r = restore(&serde_json::from_str(legacy).unwrap()).unwrap();
        assert_eq!(r.jar_plan(), JarPlan { keep: vec![JarId(0), JarId(1), JarId(2)], seed: vec![JarId(1), JarId(2)], wipe_original: false });
        let again = serde_json::to_string(&save(&r)).unwrap();
        assert!(again.contains("\"next_jar\":3"), "{again}");
        let r2 = restore(&serde_json::from_str(&again).unwrap()).unwrap();
        assert!(r2.jar_seeds.is_empty(), "seeded once: the next start copies nothing");
    }

    /// "Restore previous session" off: the loose open tabs go, in every space, and nothing is
    /// selected. All the rest of the save comes back as it was.
    #[test]
    fn a_start_without_the_open_tabs_drops_only_the_loose_ones() {
        let mut b = Browser::first_run(&["Home".into(), "Work".into()]);
        let work = b.spaces[1].id;
        b.renew_jar(work).unwrap();
        let travel = b.new_space("Travel");
        b.spaces[2].color = Some("#1BA39C".into());
        let tab = |b: &mut Browser, s, n: &str| b.new_tab(s, &format!("https://{n}.example/")).unwrap();
        let (pin, kept) = (tab(&mut b, travel, "pin"), tab(&mut b, travel, "kept"));
        b.pin(pin).unwrap();
        b.keep_tab(kept).unwrap();
        let (stay, map, visa) = (tab(&mut b, travel, "stay"), tab(&mut b, travel, "map"), tab(&mut b, travel, "visa"));
        b.create_folder(travel, "Hotels", Section::Kept, &[stay]).unwrap();
        b.create_folder(travel, "Today", Section::Regular, &[map, visa]).unwrap();
        let (loose, other) = (tab(&mut b, travel, "loose"), tab(&mut b, travel, "other"));
        tab(&mut b, work, "mail");
        b.split(map, visa, crate::model::Side::Right).unwrap();
        b.split(loose, other, crate::model::Side::Right).unwrap();
        b.select_tab(loose).unwrap();
        let saved = save(&b);
        assert_eq!(saved.spaces[2].splits.len(), 2);

        let r = restore_without_open_tabs(&saved).unwrap();
        assert!(r.check().is_empty(), "{:?}", r.check());
        let mut expected = saved;
        for s in &mut expected.spaces {
            s.tabs.clear();
            s.active = None;
        }
        // The split of the two tabs in the folder stays, the one of the two loose tabs goes.
        expected.spaces[2].splits.truncate(1);
        assert_eq!(save(&r), expected);
        let mut urls: Vec<&str> = r.tabs.values().map(|t| t.url.as_str()).collect();
        urls.sort();
        assert_eq!(urls, ["https://kept.example/", "https://map.example/", "https://pin.example/", "https://stay.example/", "https://visa.example/"]);
        assert_eq!(r.current().name, "Travel", "it opens on the space left last");
    }

    /// An agent's folder is shown after the loose tabs, and saved so: splits and the selected tab
    /// come back on the tabs they were on, with and without the loose ones.
    #[test]
    fn splits_beside_an_agents_folder_come_back_on_their_own_tabs() {
        let mut b = Browser::first_run(&["Home".into()]);
        let home = b.active_space;
        let fid = b.create_agent_folder(home, "Flights", "claude").unwrap();
        let mut ids = vec![];
        for n in ["agent1", "agent2", "loose1", "loose2"] {
            ids.push(b.new_tab(home, &format!("https://{n}.example/")).unwrap());
        }
        for (i, &id) in ids[..2].iter().enumerate() {
            b.place_tab_at(id, home, crate::model::Placement::Folder(fid), i).unwrap();
        }
        b.split(ids[0], ids[1], crate::model::Side::Right).unwrap();
        b.split(ids[2], ids[3], crate::model::Side::Right).unwrap();
        b.select_tab(ids[2]).unwrap();
        let split_urls = |b: &Browser| -> Vec<(String, String)> {
            let url = |id| b.tab(id).unwrap().url.clone();
            b.current().splits.iter().map(|s| (url(s.a), url(s.b))).collect()
        };
        let saved = save(&b);

        let on = restore(&saved).unwrap();
        assert_eq!(split_urls(&on), split_urls(&b));
        assert_eq!(on.active_tab().unwrap().url, "https://loose1.example/");

        let off = restore_without_open_tabs(&saved).unwrap();
        assert_eq!(split_urls(&off), [("https://agent1.example/".to_string(), "https://agent2.example/".to_string())]);
        assert!(off.current().tabs.is_empty() && off.current().active.is_none());
        assert!(off.check().is_empty(), "{:?}", off.check());

        // The same from the shelf, straight away and after a restart.
        b.new_space("Other");
        let (aid, ..) = b.archive_space(home, 5).unwrap();
        for mut r in [b.clone(), restore(&save(&b)).unwrap()] {
            r.restore_archived_space(aid).unwrap();
            let mut got = split_urls(&r);
            got.sort();
            assert_eq!(got, [("agent1", "agent2"), ("loose1", "loose2")].map(|(a, b)| (format!("https://{a}.example/"), format!("https://{b}.example/"))));
            assert_eq!(r.active_tab().unwrap().url, "https://loose1.example/");
            assert!(r.check().is_empty(), "{:?}", r.check());
        }
    }
}
