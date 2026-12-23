//! Native History Timeline tab (`lointain://history`), Variant 01 Timeline.
//!
//! Lives as a real browser tab in Rune's page card (including side-by-side and stacked splits)
//! without creating a Chromium process. Opened via `⌘Y`, the command bar (`History`), or typing
//! `lointain://history`.
//!
//! - Regular click opens a new regular tab in the current Space (no return button); filters,
//!   search, sort, grouping, and scroll position stay intact when switching back.
//! - Entries carry no bookmark icon; keep via right-click (`Keep in Space…`), bulk selection,
//!   or dragging directly onto the sidebar's horizontal Space dots, Kept section, or Kept folders.
//! - Visits have Unix timestamps; a page with none (an imported bookmark) is under "Earlier"; private browsing stays isolated and never writes to history.
//! - The rows come from the history database ([`Listing`]): asked for in [`poll`], [`PART`] at a
//!   time, and drawn once they are there. Nothing here waits for them.

mod view;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use lointain_core::history::{
    ClearRange, DateFilter, EPOCH_TIMESTAMP_MIN, HistoryGroup, HistoryQuery, HistoryRow, HistorySort,
    LocalDate, LocalStamp, Timeline, TimelineItem,
};
use lointain_core::history_sweep::Sweep;
use lointain_core::session::Gone;
use lointain_core::{FolderId, SpaceId, TabId, session, url};
use lointain_engine::Command;
use rune::{Key, KeyEvent, TextEdit, Tx};

use crate::drag::{Undo, UndoKind};
use crate::history_store::{Answer, Reach, take};
use crate::state::State;

pub(crate) use view::site_glyph;
pub use view::{seed_demo_scene, view};

/// Element key for the History search field (`⌘F` focuses it while History is active).
pub const SEARCH_KEY: &str = "history-search";
/// Element key for the scrollable Timeline list.
pub const LIST_KEY: &str = "history-list";
/// How many rows are read from the database at a time.
pub const PART: usize = 200;

/// Toolbar dropdown menu currently open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarMenu {
    Date,
    Sort,
    Group,
    Filters,
}

impl ToolbarMenu {
    fn idx(self) -> usize {
        match self {
            ToolbarMenu::Date => 0,
            ToolbarMenu::Sort => 1,
            ToolbarMenu::Group => 2,
            ToolbarMenu::Filters => 3,
        }
    }

    fn trigger_key(self) -> &'static str {
        match self {
            ToolbarMenu::Date => "history-date-btn",
            ToolbarMenu::Sort => "history-sort-btn",
            ToolbarMenu::Group => "history-group-btn",
            ToolbarMenu::Filters => "history-filters-btn",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuEntry {
    Date(DateFilter),
    Sort(HistorySort),
    Group(HistoryGroup),
}

impl MenuEntry {
    fn key(self) -> String {
        match self {
            MenuEntry::Date(opt) => format!("history-date-opt-{}", opt.label()),
            MenuEntry::Sort(opt) => format!("history-sort-opt-{}", opt.label()),
            MenuEntry::Group(opt) => format!("history-group-opt-{}", opt.label()),
        }
    }
}

fn effective_menu(menu: ToolbarMenu, card_w: f32) -> ToolbarMenu {
    if card_w < 410.0 {
        ToolbarMenu::Filters
    } else {
        menu
    }
}

fn menu_entries(menu: ToolbarMenu) -> Vec<MenuEntry> {
    let mut out = Vec::new();
    match menu {
        ToolbarMenu::Date => out.extend(DateFilter::ALL.into_iter().map(MenuEntry::Date)),
        ToolbarMenu::Sort => out.extend(HistorySort::ALL.into_iter().map(MenuEntry::Sort)),
        ToolbarMenu::Group => out.extend(HistoryGroup::ALL.into_iter().map(MenuEntry::Group)),
        ToolbarMenu::Filters => {
            out.extend(DateFilter::ALL.into_iter().map(MenuEntry::Date));
            out.extend(HistorySort::ALL.into_iter().map(MenuEntry::Sort));
            out.extend(HistoryGroup::ALL.into_iter().map(MenuEntry::Group));
        }
    }
    out
}

/// Right-click / keyboard context menu anchored over a History row.
#[derive(Clone, Debug, PartialEq)]
pub struct RowContextMenu {
    /// Target entries as `(url, title)`. When opened on a row inside an active multi-selection,
    /// contains all selected entries; otherwise just the clicked row.
    pub entries: Vec<(String, String)>,
    /// URL of the row that was right-clicked (for row highlight and single-item Open).
    pub primary_url: String,
    /// Anchor position `[x, y]` in card-local points.
    pub pos: [f32; 2],
}

/// Active modal dialog inside the History tab.
#[derive(Clone, Debug)]
pub enum HistoryModal {
    /// Pick an existing Space (or "+ New Space…") to keep one or more history pages in.
    KeepInSpace { entries: Vec<(String, String)> },
    /// Create a new normal Space and immediately keep `entries` in it.
    NewSpace { entries: Vec<(String, String)>, name: TextEdit, error: Option<String> },
    /// Confirm bulk removal of selected history pages.
    ConfirmRemove { urls: Vec<String> },
    /// Clear history over a selected time range across all websites.
    ClearHistory { range: ClearRange, range_open: bool },
}

/// The rows of the History tab, read from the database for what the toolbar says.
#[derive(Default)]
pub struct Listing {
    /// On screen, until the answer to a newer question replaces it.
    pub shown: Option<Shown>,
    /// The last question, and the history's revision then.
    asked: Option<(HistoryQuery, LocalDate, u64)>,
    /// Its answer, on its way. A newer question drops it.
    answer: Option<Answer<(Timeline, Vec<HistoryRow>)>>,
    /// The next rows of `shown`.
    more: Option<Answer<Vec<HistoryRow>>>,
    /// With how many rows `more` was last asked for: a read that failed is not tried every frame.
    more_from: usize,
    /// The pages to select, of a group or all of them.
    picking: Option<Answer<Vec<HistoryRow>>>,
    /// One past the last list item on screen.
    seen: usize,
}

pub struct Shown {
    pub query: HistoryQuery,
    pub timeline: Timeline,
    /// The first rows of `timeline`, as far as they are read.
    pub rows: Vec<HistoryRow>,
    /// One more for every answer: the list's rows are not the ones before.
    pub version: u64,
}

impl Shown {
    /// What the list shows at `i`: a heading's group, or a row and its group.
    pub fn at(&self, i: usize) -> Option<(usize, Option<&HistoryRow>)> {
        if i >= self.timeline.items(self.rows.len()) {
            return None;
        }
        Some(match self.timeline.item(i) {
            TimelineItem::Heading(group) => (group, None),
            TimelineItem::Row { group, row } => (group, Some(&self.rows[row])),
        })
    }

    /// The element key of a row: a page is in the list once a group.
    pub fn row_key(&self, group: usize, row: &HistoryRow) -> String {
        format!("history-row-{}-{}", row.page, self.timeline.groups[group].key)
    }
}

/// How far the open Clear history dialog reaches.
pub struct ClearCount {
    range: ClearRange,
    /// From when the range was picked: what is counted is what goes, however long the dialog
    /// stays open.
    span: (u64, u64),
    revision: u64,
    answer: Option<Answer<Reach>>,
    pub reach: Option<Reach>,
}

/// A page picked in Select mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
    pub title: String,
    /// The visit it was picked by.
    pub at: u64,
}

/// Persistent in-session UI state for the `lointain://history` Timeline tab.
/// Retained across tab switches so returning to History keeps filters, search, and scroll.
pub struct HistoryUi {
    pub search: TextEdit,
    pub date: DateFilter,
    pub from: TextEdit,
    pub to: TextEdit,
    pub sort: HistorySort,
    pub group: HistoryGroup,
    pub multi: bool,
    /// By address: a page is picked on every day it is on.
    pub selected: HashMap<String, Picked>,
    pub listing: Listing,
    pub clear_count: Option<ClearCount>,
    pub open_menu: Option<ToolbarMenu>,
    /// Keyboard-highlighted option index inside the open toolbar dropdown menu.
    pub menu_sel: Option<usize>,
    pub context: Option<RowContextMenu>,
    pub modal: Option<HistoryModal>,
    /// The rows under the pointer and with the keyboard, by element key.
    pub hovered_row: Option<String>,
    pub focused_row: Option<String>,
    /// Live scroll offset of `LIST_KEY` (updated without view rebuilds during scrolling).
    pub scroll_y: Rc<Cell<f32>>,
    /// One-shot scroll offset restoration queued when switching back to History or resetting filters.
    pub pending_scroll: Option<f32>,
    /// Measured `[width, height]` of the History card for clamping overlays cleanly.
    pub card_size: Rc<Cell<[f32; 2]>>,
    /// Measured `[x, y]` origin of `history-root` in window coordinates for exact menu anchoring.
    pub root_origin: Rc<Cell<[f32; 2]>>,
    /// Measured `[x, y, w, h]` of `[Date, Sort, Group, Filters]` toolbar buttons in window coords.
    pub btn_rects: Rc<Cell<[[f32; 4]; 4]>>,
    /// Optional deterministic `(now_epoch_secs, tz_offset_secs)` for headless scenes & tests only.
    pub fixed_clock: Option<(u64, i64)>,
}

impl Default for HistoryUi {
    fn default() -> Self {
        Self {
            search: TextEdit::new(""),
            date: DateFilter::All,
            from: TextEdit::new(""),
            to: TextEdit::new(""),
            sort: HistorySort::MostRecent,
            group: HistoryGroup::ByDate,
            multi: false,
            selected: HashMap::new(),
            listing: Listing::default(),
            clear_count: None,
            open_menu: None,
            menu_sel: None,
            context: None,
            modal: None,
            hovered_row: None,
            focused_row: None,
            scroll_y: Rc::new(Cell::new(0.0)),
            pending_scroll: None,
            card_size: Rc::new(Cell::new([1040.0, 840.0])),
            root_origin: Rc::new(Cell::new([0.0, 0.0])),
            btn_rects: Rc::new(Cell::new([[0.0; 4]; 4])),
            fixed_clock: None,
        }
    }
}

impl HistoryUi {
    /// Resets filters and search to Timeline defaults and scrolls back to top.
    pub fn reset_filters(&mut self) {
        self.search = TextEdit::new("");
        self.date = DateFilter::All;
        self.sort = HistorySort::MostRecent;
        self.group = HistoryGroup::ByDate;
        self.selected.clear();
        self.open_menu = None;
        self.menu_sel = None;
        self.context = None;
        self.scroll_y.set(0.0);
        self.pending_scroll = Some(0.0);
    }

    /// Initializes the Custom range inputs (`from` = 7 days ago, `to` = today) when empty.
    pub fn ensure_custom_bounds(&mut self, today: LocalDate) {
        if self.from.text.trim().is_empty() {
            self.from = TextEdit::new(&today.sub_days(7).format_iso());
        }
        if self.to.text.trim().is_empty() {
            self.to = TextEdit::new(&today.format_iso());
        }
    }

    /// What the toolbar asks for.
    fn query(&self) -> HistoryQuery {
        let custom = |t: &TextEdit| if self.date == DateFilter::Custom { LocalDate::parse_iso(&t.text) } else { None };
        HistoryQuery {
            search: HistoryQuery::searching(&self.search.text),
            date: self.date,
            from: custom(&self.from),
            to: custom(&self.to),
            sort: self.sort,
            group: self.group,
        }
    }

    /// The page of the row the keyboard is on.
    fn focused(&self) -> Option<(String, String)> {
        let key = self.focused_row.as_ref()?;
        let shown = self.listing.shown.as_ref()?;
        let rows = (0..shown.timeline.items(shown.rows.len())).filter_map(|i| shown.at(i).and_then(|(g, r)| Some((g, r?))));
        rows.into_iter().find(|(g, r)| shown.row_key(*g, r) == *key).map(|(_, r)| (r.url.clone(), r.title.clone()))
    }

    pub fn pick(&mut self, row: &HistoryRow) {
        self.selected.insert(row.url.clone(), Picked { title: row.title.clone(), at: row.at });
    }

    /// The picked pages as `(url, title)`, the latest first.
    pub fn picked(&self) -> Vec<(String, String)> {
        let mut all: Vec<_> = self.selected.iter().collect();
        all.sort_unstable_by(|a, b| b.1.at.cmp(&a.1.at).then_with(|| a.0.cmp(b.0)));
        all.into_iter().map(|(url, p)| (url.clone(), p.title.clone())).collect()
    }

    /// Every page of the list is picked.
    pub fn all_picked(&self) -> bool {
        self.listing.shown.as_ref().is_some_and(|l| l.timeline.pages > 0 && self.selected.len() >= l.timeline.pages)
    }

    fn on_filter_changed(&mut self) {
        self.listing.picking = None;
        self.selected.clear();
        self.context = None;
        self.scroll_y.set(0.0);
        self.pending_scroll = Some(0.0);
    }
}

// ---- Local timezone conversion (real macOS localtime_r, deterministic override in tests) --------

#[cfg(unix)]
#[repr(C)]
struct PosixTm {
    tm_sec: i32,
    tm_min: i32,
    tm_hour: i32,
    tm_mday: i32,
    tm_mon: i32,
    tm_year: i32,
    tm_wday: i32,
    tm_yday: i32,
    tm_isdst: i32,
    tm_gmtoff: isize,
    tm_zone: *const i8,
}

#[cfg(unix)]
unsafe extern "C" {
    fn localtime_r(timep: *const i64, result: *mut PosixTm) -> *mut PosixTm;
}

/// Converts a Unix epoch timestamp into the user's local calendar date & `HH:MM` clock time.
/// Returns `None` for legacy small counter values (`< EPOCH_TIMESTAMP_MIN`).
pub fn resolve_timestamp(ts: u64, fixed_clock: Option<(u64, i64)>) -> Option<LocalStamp> {
    if ts < EPOCH_TIMESTAMP_MIN {
        return None;
    }
    if let Some((_, tz)) = fixed_clock {
        return LocalStamp::from_epoch_offset(ts, tz);
    }
    #[cfg(unix)]
    {
        let raw = ts as i64;
        let mut out = PosixTm {
            tm_sec: 0,
            tm_min: 0,
            tm_hour: 0,
            tm_mday: 1,
            tm_mon: 0,
            tm_year: 70,
            tm_wday: 0,
            tm_yday: 0,
            tm_isdst: 0,
            tm_gmtoff: 0,
            tm_zone: std::ptr::null(),
        };
        // SAFETY: `localtime_r` writes only to our stack-allocated `PosixTm` and reads `&raw`.
        let ptr = unsafe { localtime_r(&raw, &mut out) };
        if !ptr.is_null()
            && let Some(date) = LocalDate::new(out.tm_year + 1900, (out.tm_mon + 1) as u8, out.tm_mday as u8)
        {
            return Some(LocalStamp {
                date,
                hour: out.tm_hour.clamp(0, 23) as u8,
                minute: out.tm_min.clamp(0, 59) as u8,
            });
        }
    }
    LocalStamp::from_epoch_offset(ts, 0)
}

/// Current `(now_epoch_secs, today_local_date)` using either `fixed_clock` or wall-clock local time.
pub fn now_and_today(fixed_clock: Option<(u64, i64)>) -> (u64, LocalDate) {
    let now = fixed_clock.map(|(n, _)| n).unwrap_or_else(session::unix_now_secs);
    let today = resolve_timestamp(now, fixed_clock)
        .map(|s| s.date)
        .unwrap_or_else(|| LocalDate::from_days_since_epoch((now / 86_400) as i64));
    (now, today)
}

// ---- State methods & lifecycle -----------------------------------------------------------------

impl State {
    /// Opens or focuses the native History tab (`lointain://history`) in the current Space.
    /// Never creates duplicate History tabs in the same Space; retains filters & scroll on return.
    pub fn open_history(&mut self) -> Option<TabId> {
        self.close_appearance();
        self.close_site_info();
        self.dismiss_tab_menu_quiet();
        let existing = self.b.current().ordered().find(|&id| self.is_history_tab(id));
        if let Some(existing) = existing {
            self.select(existing);
            return Some(existing);
        }
        self.engine.send(Command::ClosePopover);
        self.open_new_tab(url::HISTORY_URL)
    }

    /// Queues restoring the retained scroll offset when switching back to an open History tab.
    pub(crate) fn queue_history_scroll_restore(&mut self) {
        let saved = self.history_ui.scroll_y.get();
        if saved > 0.5 {
            self.history_ui.pending_scroll = Some(saved);
        }
    }

    /// Resolves the `(url, title)` batch for a row interaction (drag or right-click):
    /// if multi-select is active and `url` is selected, returns all selected entries; otherwise
    /// returns just `(url, title)`.
    pub fn history_batch_for(&self, primary_url: &str, primary_title: &str) -> Vec<(String, String)> {
        if self.history_ui.multi && self.history_ui.selected.contains_key(primary_url) {
            return self.history_ui.picked();
        }
        vec![(primary_url.to_string(), primary_title.to_string())]
    }

    /// Picks every page of the list, or of one of its groups: also those not read yet.
    pub(crate) fn pick_history(&mut self, group: Option<usize>) {
        let Some(shown) = &self.history_ui.listing.shown else { return };
        let t = &shown.timeline;
        let which = match group {
            Some(g) => t.groups.get(g).map(|g| t.rows[g.start..g.start + g.count].to_vec()).unwrap_or_default(),
            None => t.rows.clone(),
        };
        self.history_ui.listing.picking = Some(self.history_store.rows(which, self.history_ui.fixed_clock));
    }

    /// Removes `urls` from history, every day of them, and posts an Undo toast. Chromium's own
    /// copy of them goes once that Undo does.
    pub fn remove_history_urls(&mut self, urls: Vec<String>) {
        if !urls.is_empty() {
            let sweep = Sweep::pages(&urls);
            self.remove_history(Gone::pages(urls), sweep);
        }
    }

    /// Clears the visits in `range`, those the open dialog counted: as [`Self::remove_history_urls`],
    /// but a page visited at another time too stays, here and in Chromium's copy.
    pub fn clear_history(&mut self, range: ClearRange) {
        let fixed = self.history_ui.fixed_clock;
        let (now, today) = now_and_today(fixed);
        let counted = self.history_ui.clear_count.take().filter(|c| c.range == range);
        let span = counted.map_or_else(|| range.span(now, today, |ts| resolve_timestamp(ts, fixed)), |c| c.span);
        self.remove_history(Gone { urls: vec![], range: Some(span) }, Sweep::cleared(span, now));
    }

    fn remove_history(&mut self, gone: Gone, sweep: Sweep) {
        let removed = self.take_history(gone);
        self.history_ui.modal = None;
        self.history_ui.context = None;
        self.history_ui.open_menu = None;
        self.history_ui.selected.clear();
        self.history_ui.multi = false;
        let note = "Removed from history".to_string();
        self.undo = Some(Undo {
            kind: UndoKind::HistoryRemoved { removed },
            note: note.clone(),
            landed: None,
        });
        self.notify_undo(note);
        self.sweep_history(sweep);
        // Saves the session too: one written by an older Lointain still lists the pages.
        self.dirty = true;
    }

    /// Keeps one or more history `(url, title)` entries as resting kept links in `space` (and
    /// optionally inside a kept `folder` at `index`), staying on the History tab with Undo.
    pub fn keep_history_entries(
        &mut self,
        entries: &[(String, String)],
        space: SpaceId,
        folder: Option<FolderId>,
        index: Option<usize>,
    ) {
        if entries.is_empty() {
            return;
        }
        let Some(sp) = self.b.space(space) else { return };
        // Enforce private isolation: never cross the private browsing boundary.
        if sp.private != self.b.in_private() {
            return;
        }
        let dest_label = match folder.and_then(|fid| sp.folder(fid)) {
            Some(f) => f.name.clone(),
            None => sp.name.clone(),
        };
        let note = format!("Kept in {dest_label}");
        let snap = self.snapshot_undo(note.clone(), None);
        let mut cursor = index;
        let mut added_any = false;
        for (entry_url, entry_title) in entries {
            if self.b.add_kept_link(space, entry_url, entry_title, folder, cursor).is_ok() {
                added_any = true;
                if let Some(c) = &mut cursor {
                    *c += 1;
                }
            }
        }
        self.history_ui.modal = None;
        self.history_ui.context = None;
        self.history_ui.open_menu = None;
        self.history_ui.selected.clear();
        self.history_ui.multi = false;
        if added_any {
            self.undo = Some(snap);
            self.notify_undo(note);
            self.dirty = true;
        }
    }

    /// Creates a new normal Space (without leaving History) and keeps `entries` inside it, with Undo.
    pub fn create_space_and_keep_history(&mut self, name: &str, entries: &[(String, String)]) -> bool {
        if self.b.in_private() {
            return false;
        }
        let clean = name.trim();
        if clean.is_empty() {
            if let Some(HistoryModal::NewSpace { error, .. }) = &mut self.history_ui.modal {
                *error = Some("Enter a Space name.".into());
            }
            return false;
        }
        let clipped: String = clean.chars().take(24).collect();
        let note = format!("Kept in {clipped}");
        let snap = self.snapshot_undo(note.clone(), None);
        let new_sp = self.b.new_space_background(&clipped);
        for (entry_url, entry_title) in entries {
            let _ = self.b.add_kept_link(new_sp, entry_url, entry_title, None, None);
        }
        self.history_ui.modal = None;
        self.history_ui.context = None;
        self.history_ui.open_menu = None;
        self.history_ui.selected.clear();
        self.history_ui.multi = false;
        self.undo = Some(snap);
        self.notify_undo(note);
        self.dirty = true;
        true
    }

    /// Eligible destination Spaces for keeping history entries (strictly same side of private boundary).
    pub fn history_keep_spaces(&self) -> Vec<SpaceId> {
        let priv_mode = self.b.in_private();
        self.b
            .spaces
            .iter()
            .filter(|sp| sp.private == priv_mode)
            .map(|sp| sp.id)
            .collect()
    }
}

/// Asks the database for what the History tab on screen needs, takes what it answered, and applies
/// a scroll place once the rows it belongs to are there. True when the tab changed. Nothing to do
/// while no History tab is in view and none keeps rows.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let in_view = crate::sleep::in_view(s).into_iter().flatten().any(|id| s.is_history_tab(id));
    if !in_view {
        // The rows stay while the tab is open, for the way back.
        if s.history_ui.listing.asked.is_some() && !s.b.tabs.values().any(|t| url::is_history(&t.url)) {
            s.history_ui.listing = Listing::default();
        }
        return false;
    }
    let mut changed = ask_and_take(s);
    changed |= count_clear(s);
    let ui = &mut s.history_ui;
    let l = &ui.listing;
    let there = l.shown.as_ref().is_some_and(|sh| l.asked.as_ref().is_some_and(|a| a.0 == sh.query));
    if (there || l.answer.is_none())
        && let Some(target_y) = ui.pending_scroll.take()
    {
        tx.scroll_to_y(LIST_KEY, target_y);
    }
    changed
}

fn ask_and_take(s: &mut State) -> bool {
    let clock = s.history_ui.fixed_clock;
    let (_, today) = now_and_today(clock);
    let query = s.history_ui.query();
    let revision = s.history_store.revision();
    let mut changed = false;
    let l = &mut s.history_ui.listing;
    if !l.asked.as_ref().is_some_and(|(q, d, r)| *q == query && *d == today && *r == revision) {
        // The same question again (a page was visited): as many rows as there are now.
        let same = l.shown.as_ref().filter(|sh| sh.query == query).map_or(0, |sh| sh.rows.len());
        l.answer = Some(s.history_store.timeline(query.clone(), today, clock, same.max(PART)));
        l.asked = Some((query, today, revision));
    }
    if let Some((timeline, rows)) = take(&mut l.answer)
        && let Some((query, ..)) = l.asked.clone()
    {
        let another = l.shown.as_ref().is_some_and(|sh| sh.query != query);
        let version = l.shown.as_ref().map_or(0, |sh| sh.version + 1);
        l.shown = Some(Shown { query, timeline, rows, version });
        (l.more, l.more_from) = (None, 0);
        if another {
            // Picked in a list that is gone.
            l.picking = None;
            l.seen = 0;
            s.history_ui.selected.clear();
        }
        changed = true;
    }
    let l = &mut s.history_ui.listing;
    let Some(shown) = &mut l.shown else { return changed };
    if let Some(rows) = take(&mut l.more) {
        let wanted = shown.timeline.rows[shown.rows.len()..].iter().take(PART);
        // Fewer when a page went meanwhile: the whole list is on its way again then.
        if rows.iter().map(|r| (r.page, r.at)).eq(wanted.copied()) {
            shown.rows.extend(rows);
            changed = true;
        }
    }
    let read = shown.rows.len();
    if l.more.is_none() && l.answer.is_none() && l.more_from != read && read < shown.timeline.rows.len() && l.seen + PART / 2 > read {
        let next = shown.timeline.rows[read..].iter().take(PART).copied().collect();
        l.more = Some(s.history_store.rows(next, clock));
        l.more_from = read;
    }
    if let Some(rows) = take(&mut l.picking) {
        rows.iter().for_each(|r| s.history_ui.pick(r));
        changed = true;
    }
    changed
}

/// Counts what the Clear history dialog would take, while it is open.
fn count_clear(s: &mut State) -> bool {
    let Some(HistoryModal::ClearHistory { range, .. }) = s.history_ui.modal else {
        s.history_ui.clear_count = None;
        return false;
    };
    let revision = s.history_store.revision();
    let before = s.history_ui.clear_count.take().filter(|c| c.range == range);
    let mut c = match before {
        Some(c) if c.revision == revision => c,
        before => {
            let fixed = s.history_ui.fixed_clock;
            let (now, today) = now_and_today(fixed);
            let span = before.as_ref().map_or_else(|| range.span(now, today, |ts| resolve_timestamp(ts, fixed)), |c| c.span);
            ClearCount { range, span, revision, answer: Some(s.history_store.reach(span)), reach: before.and_then(|c| c.reach) }
        }
    };
    let new = take(&mut c.answer);
    let changed = new.is_some() && new != c.reach;
    c.reach = new.or(c.reach);
    s.history_ui.clear_count = Some(c);
    changed
}

/// Handles keyboard shortcuts local to the History tab: full arrow/Tab/Home/End/Enter/Escape
/// navigation inside open toolbar dropdowns (`Date`, `Sort`, `Group`, `Filters`), plus Escape
/// dismissal for context menus, modals, multi-select, and search in priority order.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.history_active() {
        return false;
    }
    if let Some(raw_menu) = s.history_ui.open_menu {
        let card_w = s.history_ui.card_size.get()[0];
        let eff = effective_menu(raw_menu, card_w);
        let entries = menu_entries(eff);
        let count = entries.len();
        match ev.key {
            Key::Escape => {
                s.history_ui.open_menu = None;
                s.history_ui.menu_sel = None;
                tx.focus(eff.trigger_key(), true);
                tx.animated();
                return true;
            }
            Key::Down if count > 0 => {
                let next = match s.history_ui.menu_sel {
                    None => 0,
                    Some(i) => (i + 1) % count,
                };
                s.history_ui.menu_sel = Some(next);
                let key = entries[next].key();
                tx.focus(key.clone(), true);
                tx.scroll_into_view(key);
                tx.instant();
                return true;
            }
            Key::Up if count > 0 => {
                let next = match s.history_ui.menu_sel {
                    None => count - 1,
                    Some(i) => (i + count - 1) % count,
                };
                s.history_ui.menu_sel = Some(next);
                let key = entries[next].key();
                tx.focus(key.clone(), true);
                tx.scroll_into_view(key);
                tx.instant();
                return true;
            }
            Key::Tab if count > 0 => {
                let next = if ev.mods.shift {
                    match s.history_ui.menu_sel {
                        None => count - 1,
                        Some(i) => (i + count - 1) % count,
                    }
                } else {
                    match s.history_ui.menu_sel {
                        None => 0,
                        Some(i) => (i + 1) % count,
                    }
                };
                s.history_ui.menu_sel = Some(next);
                let key = entries[next].key();
                tx.focus(key.clone(), true);
                tx.scroll_into_view(key);
                tx.instant();
                return true;
            }
            Key::Home if count > 0 => {
                s.history_ui.menu_sel = Some(0);
                let key = entries[0].key();
                tx.focus(key.clone(), true);
                tx.scroll_into_view(key);
                tx.instant();
                return true;
            }
            Key::End if count > 0 => {
                let last = count - 1;
                s.history_ui.menu_sel = Some(last);
                let key = entries[last].key();
                tx.focus(key.clone(), true);
                tx.scroll_into_view(key);
                tx.instant();
                return true;
            }
            Key::Enter => {
                if let Some(i) = s.history_ui.menu_sel.filter(|&i| i < count) {
                    apply_menu_entry(s, entries[i]);
                    s.history_ui.open_menu = None;
                    s.history_ui.menu_sel = None;
                    tx.focus(eff.trigger_key(), true);
                    tx.animated();
                    return true;
                }
            }
            Key::Text(ref t) if t == " " => {
                if let Some(i) = s.history_ui.menu_sel.filter(|&i| i < count) {
                    apply_menu_entry(s, entries[i]);
                    s.history_ui.open_menu = None;
                    s.history_ui.menu_sel = None;
                    tx.focus(eff.trigger_key(), true);
                    tx.animated();
                    return true;
                }
            }
            _ => {}
        }
    }
    if ev.key == Key::Escape {
        if s.history_ui.open_menu.take().is_some() {
            s.history_ui.menu_sel = None;
            tx.animated();
            return true;
        }
        if s.history_ui.context.take().is_some() {
            tx.animated();
            return true;
        }
        if let Some(HistoryModal::ClearHistory { range_open: true, .. }) = &mut s.history_ui.modal {
            if let Some(HistoryModal::ClearHistory { range_open, .. }) = &mut s.history_ui.modal {
                *range_open = false;
            }
            tx.animated();
            return true;
        }
        if s.history_ui.modal.take().is_some() {
            tx.animated();
            return true;
        }
        if s.history_ui.multi {
            s.history_ui.multi = false;
            s.history_ui.selected.clear();
            tx.animated();
            return true;
        }
        if !s.history_ui.search.text.is_empty() {
            s.history_ui.search = TextEdit::new("");
            s.history_ui.on_filter_changed();
            tx.animated();
            return true;
        }
    }
    if ev.mods.shift && ev.key == Key::Function(10)
        && let Some((url, title)) = s.history_ui.focused()
    {
        let entries = s.history_batch_for(&url, &title);
        s.history_ui.open_menu = None;
        s.history_ui.context = Some(RowContextMenu {
            entries,
            primary_url: url,
            pos: [220.0, 148.0],
        });
        tx.animated();
        return true;
    }
    false
}

fn ensure_history_active(s: &mut State) {
    if !s.history_active() {
        let hist = s.b.current().ordered().find(|&id| s.is_history_tab(id));
        if let Some(id) = hist {
            s.select(id);
        }
    }
}

fn apply_menu_entry(s: &mut State, entry: MenuEntry) {
    match entry {
        MenuEntry::Date(opt) => {
            s.history_ui.date = opt;
            if opt == DateFilter::Custom {
                let (_, today) = now_and_today(s.history_ui.fixed_clock);
                s.history_ui.ensure_custom_bounds(today);
            }
        }
        MenuEntry::Sort(opt) => s.history_ui.sort = opt,
        MenuEntry::Group(opt) => s.history_ui.group = opt,
    }
    s.history_ui.on_filter_changed();
}

