//! Native History Timeline tab (`lointain://history`), Variant 01 Timeline.
//!
//! Lives as a real browser tab in Rune's page card (including side-by-side and stacked splits)
//! without creating a Chromium process. Opened via `⌘Y`, the command bar (`History`), or typing
//! `lointain://history`.
//!
//! - Regular click opens a new regular tab in the current Space (no return button); filters,
//!   search, sort, grouping, and scroll position stay intact when switching back.
//! - A row is a page on one day (By website, a page), and what is done to it is done to those
//!   visits only: "Remove all visits to this page" is the way to the others.
//! - Back-to-back visits to one site are one line (a fold) that opens in place. Search, Select and
//!   the other sorts and groups show every row.
//! - Entries carry no bookmark icon; keep via right-click (`Keep in Space…`), bulk selection,
//!   or dragging directly onto the sidebar's horizontal Space dots, Kept section, or Kept folders.
//! - Visits have Unix timestamps; a page with none (an imported bookmark) is under "Earlier"; private browsing stays isolated and never writes to history.
//! - The Shelf view (`shelf.rs`) lists the folders and Spaces let go, beside the pages.
//! - The rows come from the history database ([`Listing`]): asked for in [`poll`], [`PART`] at a
//!   time, and drawn once they are there. Nothing here waits for them.

pub mod shelf;
mod view;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use lointain_core::history::{
    ClearRange, DateFilter, EPOCH_TIMESTAMP_MIN, Fold, HistoryGroup, HistoryQuery, HistoryRow, HistorySort,
    LocalDate, LocalStamp, Timeline, TimelineItem, day_start,
};
use lointain_core::history_sweep::Sweep;
use lointain_core::session::Gone;
use lointain_core::{FolderId, SpaceId, TabId, session, url};
use lointain_engine::Command;
use lointain_ui::behaviour::{Hit, Item as ListItem, List, ListKeys, is_chord};
use rune::{Key, KeyEvent, Live, TextEdit, Tx};

use crate::drag::{Undo, UndoKind};
use crate::history_store::{Answer, Reach, take};
use crate::state::State;

pub(crate) use view::site_glyph;
pub use view::{BUSY_FOLD, seed_busy_scene, seed_demo_scene, view};

/// Element key for the History search field (`⌘F` focuses it while History is active).
pub const SEARCH_KEY: &str = "history-search";
/// Element key for the scrollable Timeline list.
pub const LIST_KEY: &str = "history-list";
/// How many rows are read from the database at a time.
pub const PART: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuEntry {
    Date(DateFilter),
    Sort(HistorySort),
    Group(HistoryGroup),
}

impl MenuEntry {
    fn label(self) -> &'static str {
        match self {
            MenuEntry::Date(opt) => opt.label(),
            MenuEntry::Sort(opt) => opt.label(),
            MenuEntry::Group(opt) => opt.label(),
        }
    }

    fn key(self) -> String {
        match self {
            MenuEntry::Date(opt) => format!("history-date-opt-{}", opt.label()),
            MenuEntry::Sort(opt) => format!("history-sort-opt-{}", opt.label()),
            MenuEntry::Group(opt) => format!("history-group-opt-{}", opt.label()),
        }
    }
}

/// The rows of the one Filters menu a narrow pane has, in place of three dropdowns.
fn filter_entries() -> Vec<MenuEntry> {
    let dates = DateFilter::ALL.into_iter().map(MenuEntry::Date);
    dates.chain(HistorySort::ALL.into_iter().map(MenuEntry::Sort)).chain(HistoryGroup::ALL.into_iter().map(MenuEntry::Group)).collect()
}

/// Right-click / keyboard context menu anchored over a History row.
#[derive(Clone, Debug, PartialEq)]
pub struct RowContextMenu {
    /// What it acts on: the line it was asked for on, a fold's rows too, or everything picked when
    /// that line is.
    pub rows: Vec<Picked>,
    /// The key of the line it was asked for on, which stays lit.
    pub on: String,
    /// The page has visits that row does not stand for, or may have some the date filter hides.
    pub other_visits: bool,
    /// Where it was asked for, `[x, y]` in card-local points.
    pub pos: [f32; 2],
    /// The key of the row it was asked for with the keys, which it then opens under.
    pub row: Option<String>,
    /// The item the keys or the pointer are on.
    pub keys: ListKeys,
}

/// What the context menu offers, in order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ContextAct {
    Open,
    Keep,
    Remove,
    RemovePage,
}

impl RowContextMenu {
    /// Opening is for one page only.
    fn acts(&self) -> &'static [ContextAct] {
        use ContextAct::*;
        match self.rows.len() {
            1 if self.other_visits => &[Open, Keep, Remove, RemovePage],
            1 => &[Open, Keep, Remove],
            _ => &[Keep, Remove],
        }
    }

    /// What each of `acts` says.
    fn said(&self) -> Vec<String> {
        self.acts().iter().map(|a| self.words(*a)).collect()
    }

    fn words(&self, act: ContextAct) -> String {
        match act {
            ContextAct::Open => "Open page".into(),
            ContextAct::Keep if self.rows.len() > 1 => match links(&self.rows).len() {
                1 => "Keep in Space…".into(),
                n => format!("Keep {n} pages in Space…"),
            },
            ContextAct::Keep => "Keep in Space…".into(),
            ContextAct::Remove if self.rows.len() > 1 => format!("Remove {} pages from history", self.rows.len()),
            ContextAct::Remove if self.rows[0].day.is_none() && !self.other_visits => "Remove all visits to this page".into(),
            ContextAct::Remove if self.other_visits && self.rows[0].day.is_some() => "Remove this day’s visits".into(),
            ContextAct::Remove if self.other_visits => "Remove the visits listed".into(),
            ContextAct::Remove => "Remove from history".into(),
            ContextAct::RemovePage => "Remove all visits to this page".into(),
        }
    }
}

/// Runs one item of the open context menu, which closes.
fn run_context(s: &mut State, act: ContextAct, tx: &mut Tx) {
    let Some(ctx) = s.history_ui.context.take() else { return };
    match act {
        ContextAct::Open => {
            s.open_new_tab(&ctx.rows[0].url);
        }
        ContextAct::Keep => s.history_ui.modal = Some(HistoryModal::KeepInSpace { entries: links(&ctx.rows) }),
        ContextAct::Remove if ctx.rows.len() > 1 => s.history_ui.modal = Some(HistoryModal::ConfirmRemove { rows: ctx.rows }),
        ContextAct::Remove | ContextAct::RemovePage => {
            let page = (act == ContextAct::RemovePage).then(|| ctx.rows[0].url.clone());
            if tx.by_keys() {
                tx.focus_when_shown(s.history_ui.row_beside(&ctx.on, page.as_deref()).unwrap_or(SEARCH_KEY.into()), true);
            }
            match page {
                Some(url) => s.remove_history_urls(vec![url]),
                None => s.remove_history_rows(&ctx.rows),
            }
        }
    }
    tx.animated();
}

/// What the context menu says, as the keys and its rows both take it.
fn context_lines(said: &[String]) -> List<'_> {
    List::menu(said.iter().map(|w| ListItem { words: w, ..ListItem::default() }))
}

/// The keys of the context menu. What it has no use for goes on, a shortcut of the browser too.
fn on_context_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(ctx) = &mut s.history_ui.context else { return false };
    if is_chord(ev) && ev.key != Key::Escape {
        return false;
    }
    let (acts, said) = (ctx.acts(), ctx.said());
    match ctx.keys.press(ev, tx.clock(), &context_lines(&said)) {
        Hit::Moved(_) => tx.instant(),
        Hit::Pick(i) => run_context(s, acts[i], tx),
        Hit::Close => {
            s.history_ui.context = None;
            tx.animated();
        }
        _ => return false,
    }
    true
}

/// Active modal dialog inside the History tab.
#[derive(Clone, Debug)]
pub enum HistoryModal {
    /// Pick an existing Space (or "+ New Space…") to keep one or more history pages in.
    KeepInSpace { entries: Vec<(String, String)> },
    /// Create a new normal Space and immediately keep `entries` in it.
    NewSpace { entries: Vec<(String, String)>, name: TextEdit, error: Option<String> },
    /// Confirm the removal of several rows.
    ConfirmRemove { rows: Vec<Picked> },
    /// Clear history over a selected time range across all websites.
    ClearHistory { range: ClearRange },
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
    /// The lines on screen, at least in part. Empty before the list is drawn.
    seen: std::ops::Range<usize>,
}

pub struct Shown {
    pub query: HistoryQuery,
    pub timeline: Timeline,
    /// The first rows of `timeline`, as far as they are read.
    pub rows: Vec<HistoryRow>,
    /// What the list shows, in order, of the rows read ([`Self::lay_out`]).
    lines: Vec<TimelineItem>,
    /// One more for every answer, and for a fold opened or closed: the list's lines are not the
    /// ones before.
    pub version: u64,
}

impl Shown {
    /// Works out the lines again, after rows were read or a fold or Select changed: with no folds in Select mode, where every row can be ticked.
    fn lay_out(&mut self, multi: bool, open: &OpenFolds) {
        let t = &self.timeline;
        self.lines = t.lines(self.rows.len(), !multi, |f| {
            let day = open.get(&t.groups[f.group].key);
            day.is_some_and(|pages| t.rows[f.start..f.start + f.count].iter().any(|(page, _)| pages.contains(page)))
        });
    }

    /// How many lines the list has.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// What the list shows at `i`.
    pub fn line(&self, i: usize) -> Option<TimelineItem> {
        self.lines.get(i).copied()
    }

    /// The row at `i`, and its group.
    pub fn at(&self, i: usize) -> Option<(usize, Option<&HistoryRow>)> {
        Some(match self.line(i)? {
            TimelineItem::Heading(group) => (group, None),
            TimelineItem::Row { group, row, .. } => (group, Some(&self.rows[row])),
            TimelineItem::Fold { .. } => return None,
        })
    }

    /// Whether the page of the row called `key` is in the list on another day too.
    fn on_other_days(&self, key: &str) -> bool {
        let page = self.rows.iter().find(|r| self.row_key(r) == key).map(|r| r.page);
        self.timeline.rows.iter().filter(|(p, _)| Some(*p) == page).nth(1).is_some()
    }

    /// Whether any row read was visited in a Space: imported ones were not.
    pub fn has_spaces(&self) -> bool {
        self.rows.iter().any(|r| r.jar.is_some())
    }

    /// Whether `row` is in one of the folds that just opened.
    fn is_unfolding(&self, row: usize, now: &Unfolding) -> bool {
        let folds = &self.timeline.folds;
        let next = folds.partition_point(|f| f.start <= row);
        next.checked_sub(1).map(|i| &folds[i]).is_some_and(|f| row < f.start + f.count && now.folds.contains(&f.start))
    }

    /// Where the group headings are.
    pub fn headings(&self) -> Vec<usize> {
        let at = |i: usize| matches!(self.lines[i], TimelineItem::Heading(_)).then_some(i);
        (0..self.len()).filter_map(at).collect()
    }

    /// The rows of `fold` read so far: the newest, and the most a line can name.
    pub fn of_fold(&self, fold: &Fold) -> &[HistoryRow] {
        &self.rows[fold.start..(fold.start + fold.count).min(self.rows.len())]
    }

    /// The element key of a line.
    pub fn line_key(&self, i: usize) -> Option<String> {
        Some(match self.line(i)? {
            TimelineItem::Heading(g) => self.timeline.groups[g].key.clone(),
            TimelineItem::Row { row, .. } => self.row_key(&self.rows[row]),
            TimelineItem::Fold { fold, .. } => self.timeline.folds[fold].key.clone(),
        })
    }

    /// How many rows the lines before `line` need.
    fn rows_to(&self, line: usize) -> usize {
        match self.lines.get(line) {
            Some(&l) => self.timeline.first_row(l),
            None => self.rows.len(),
        }
    }

    /// The element key of a row: a page is in the list once a group.
    pub fn row_key(&self, row: &HistoryRow) -> String {
        format!("history-row-{}-{}", row.page, row.group_key(self.query.group))
    }

    /// The rows the line called `key` stands for: its own, or all of a fold's. None before a fold
    /// is read to its end: what is done to a fold is done to all of it.
    fn rows_of(&self, key: &str) -> Vec<Picked> {
        let by_date = self.query.group == HistoryGroup::ByDate;
        let i = (0..self.len()).find(|&i| self.line_key(i).as_deref() == Some(key));
        match i.and_then(|i| self.line(i)) {
            Some(TimelineItem::Row { row, .. }) => vec![Picked::new(&self.rows[row], by_date)],
            Some(TimelineItem::Fold { fold, .. }) => {
                let f = &self.timeline.folds[fold];
                let read = self.of_fold(f);
                read.iter().filter(|_| read.len() == f.count).map(|r| Picked::new(r, by_date)).collect()
            }
            _ => vec![],
        }
    }
}

/// The pages of the folds that are open, by the key of their day. A fold with any of them is open:
/// it stays so when some of its rows go, or new ones come.
pub type OpenFolds = HashMap<String, HashSet<i64>>;

/// Rows that show since a fold opened, or Select opened them all: they come in from no height, as
/// the list puts a new line in at its full one. Only those of folds on screen: the list draws rows
/// until they fill the window, so rows of no height out of sight are all drawn at once.
pub struct Unfolding {
    /// Where their folds start.
    folds: HashSet<usize>,
    /// The height of each: nothing in the frame they come in, then a row's.
    pub height: Live<f32>,
    /// How much of each is seen, with it.
    pub seen: Live<f32>,
    /// They were drawn once, at no height.
    drawn: bool,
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

/// A row to act on: one picked in Select mode, or the one a menu is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
    pub url: String,
    pub title: String,
    /// Its last visit.
    pub at: u64,
    /// The one day whose visits it stands for. By website, or with no date: all that are listed.
    pub day: Option<LocalDate>,
}

impl Picked {
    fn new(row: &HistoryRow, by_date: bool) -> Picked {
        let day = row.stamp.filter(|_| by_date).map(|st| st.date);
        Picked { url: row.url.clone(), title: row.title.clone(), at: row.at, day }
    }
}

/// The pages of `rows` as links to keep, each once.
fn links(rows: &[Picked]) -> Vec<(String, String)> {
    let mut seen = HashSet::new();
    rows.iter().filter(|r| seen.insert(r.url.as_str())).map(|r| (r.url.clone(), r.title.clone())).collect()
}

/// Persistent in-session UI state for the `lointain://history` Timeline tab.
/// Retained across tab switches so returning to History keeps filters, search, and scroll.
pub struct HistoryUi {
    /// The Shelf view is picked, not Pages (`shelf.rs`).
    pub on_shelf: bool,
    pub search: TextEdit,
    pub date: DateFilter,
    pub from: TextEdit,
    pub to: TextEdit,
    pub sort: HistorySort,
    pub group: HistoryGroup,
    pub multi: bool,
    /// By the key of its row: a page on two days is picked on the one clicked.
    pub selected: HashMap<String, Picked>,
    pub open_folds: OpenFolds,
    pub unfolding: Option<Unfolding>,
    pub listing: Listing,
    pub clear_count: Option<ClearCount>,
    /// The Filters menu of a narrow pane, while it is open.
    pub filters: Option<ListKeys>,
    /// The key of the row being dragged.
    pub dragged: Option<String>,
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
    /// Optional deterministic `(now_epoch_secs, tz_offset_secs)` for headless scenes & tests only.
    pub fixed_clock: Option<(u64, i64)>,
}

impl Default for HistoryUi {
    fn default() -> Self {
        Self {
            on_shelf: false,
            search: TextEdit::new(""),
            date: DateFilter::All,
            from: TextEdit::new(""),
            to: TextEdit::new(""),
            sort: HistorySort::MostRecent,
            group: HistoryGroup::ByDate,
            multi: false,
            selected: HashMap::new(),
            open_folds: OpenFolds::new(),
            unfolding: None,
            listing: Listing::default(),
            clear_count: None,
            filters: None,
            dragged: None,
            context: None,
            modal: None,
            hovered_row: None,
            focused_row: None,
            scroll_y: Rc::new(Cell::new(0.0)),
            pending_scroll: None,
            card_size: Rc::new(Cell::new([1040.0, 840.0])),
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
        self.filters = None;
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

    /// The key of the line that takes the place of the one called `on` once that is gone, or every
    /// row of `page` is: the next one, or the one before the last.
    fn row_beside(&self, on: &str, page: Option<&str>) -> Option<String> {
        let shown = self.listing.shown.as_ref()?;
        let lines: Vec<String> = (0..shown.len())
            .filter(|&i| match shown.line(i) {
                Some(TimelineItem::Row { row, .. }) => page.is_none_or(|p| shown.rows[row].url != p) || shown.line_key(i).as_deref() == Some(on),
                Some(TimelineItem::Fold { .. }) => true,
                _ => false,
            })
            .filter_map(|i| shown.line_key(i))
            .collect();
        let at = lines.iter().position(|k| k == on)?;
        lines.get(at + 1).or_else(|| lines.get(at.checked_sub(1)?)).cloned()
    }

    /// Opens the fold called `key`, or closes it.
    pub fn toggle_fold(&mut self, key: &str) {
        let Some(shown) = &self.listing.shown else { return };
        let t = &shown.timeline;
        let Some((fold, f)) = t.folds.iter().enumerate().take_while(|(_, f)| f.start < shown.rows.len()).find(|(_, f)| f.key == key) else { return };
        let pages = t.rows[f.start..f.start + f.count].iter().map(|r| r.0);
        let open = shown.lines.contains(&TimelineItem::Fold { fold, open: true });
        let day = self.open_folds.entry(t.groups[f.group].key.clone()).or_default();
        if open {
            for p in pages {
                day.remove(&p);
            }
        } else {
            day.extend(pages);
        }
        self.lay_out();
    }

    /// Works out the list's lines again, after what they follow changed.
    pub fn lay_out(&mut self) {
        if let Some(shown) = &mut self.listing.shown {
            let closed = |shown: &Shown, lines: &[TimelineItem]| -> HashSet<usize> {
                let start = |l: &TimelineItem| if let TimelineItem::Fold { fold, open: false } = l { Some(shown.timeline.folds[*fold].start) } else { None };
                lines.iter().filter_map(start).collect()
            };
            let before = closed(shown, shown.lines.get(self.listing.seen.clone()).filter(|l| !l.is_empty()).unwrap_or(&shown.lines));
            shown.lay_out(self.multi, &self.open_folds);
            let folds: HashSet<usize> = before.difference(&closed(shown, &shown.lines)).copied().collect();
            self.unfolding = (!folds.is_empty()).then(|| Unfolding { folds, height: Live::new(0.0), seen: Live::new(0.0), drawn: false });
            shown.version += 1;
        }
    }

    /// Turns Select mode on or off, with nothing picked.
    pub fn select_mode(&mut self, on: bool) {
        self.selected.clear();
        if self.multi != on {
            self.multi = on;
            self.lay_out();
        }
    }

    pub fn pick(&mut self, row: &HistoryRow) {
        if let Some(shown) = &self.listing.shown {
            let by_date = shown.query.group == HistoryGroup::ByDate;
            self.selected.insert(shown.row_key(row), Picked::new(row, by_date));
        }
    }

    /// The picked rows, the latest first.
    pub fn picked(&self) -> Vec<Picked> {
        let mut all: Vec<Picked> = self.selected.values().cloned().collect();
        all.sort_unstable_by(|a, b| b.at.cmp(&a.at).then_with(|| a.url.cmp(&b.url)));
        all
    }

    /// What acting on the line called `key` acts on: everything picked when it is picked too.
    pub fn batch(&self, key: &str) -> Vec<Picked> {
        if self.multi && self.selected.contains_key(key) {
            return self.picked();
        }
        self.listing.shown.as_ref().map(|sh| sh.rows_of(key)).unwrap_or_default()
    }

    /// Opens the menu of the line called `key`, at `pos`, or under the line when `by_keys` asked.
    pub fn open_menu(&mut self, key: &str, pos: [f32; 2], by_keys: bool) {
        let rows = self.batch(key);
        if rows.is_empty() {
            return;
        }
        self.filters = None;
        self.context = Some(RowContextMenu {
            other_visits: self.date != DateFilter::All || self.listing.shown.as_ref().is_some_and(|sh| sh.on_other_days(key)),
            rows,
            on: key.to_string(),
            pos,
            row: by_keys.then(|| key.to_string()),
            keys: if by_keys { ListKeys::on(0) } else { ListKeys::default() },
        });
    }

    /// Every row of the list is picked.
    pub fn all_picked(&self) -> bool {
        self.listing.shown.as_ref().is_some_and(|l| !l.timeline.rows.is_empty() && self.selected.len() >= l.timeline.rows.len())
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
        self.close_appearance_picker();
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

    /// Picks every row of the list, or of one of its groups: also those not read yet.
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

    /// Removes the visits `rows` stand for and no others, and posts an Undo toast. Chromium can
    /// only forget one page whole, so its own hidden copy of these pages goes with every visit.
    pub fn remove_history_rows(&mut self, rows: &[Picked]) {
        if rows.is_empty() {
            return;
        }
        let fixed = self.history_ui.fixed_clock;
        let (_, today) = now_and_today(fixed);
        let resolve = |ts| resolve_timestamp(ts, fixed);
        let listed = self.history_ui.query().span(today, resolve);
        let mut days: HashMap<LocalDate, (u64, u64)> = HashMap::new();
        let mut gone = Gone::default();
        for r in rows {
            let of_day = r.day.map(|d| *days.entry(d).or_insert_with(|| (day_start(d, resolve), day_start(d.sub_days(-1), resolve))));
            match of_day.or(listed) {
                Some(span) => gone.visits.push((r.url.clone(), span)),
                None => gone.urls.push(r.url.clone()),
            }
        }
        let urls: Vec<String> = links(rows).into_iter().map(|(url, _)| url).collect();
        self.remove_history(gone, Sweep::pages(&urls));
    }

    /// Clears the visits in `range`, those the open dialog counted: as [`Self::remove_history_urls`],
    /// but a page visited at another time too stays, here and in Chromium's copy.
    pub fn clear_history(&mut self, range: ClearRange) {
        let fixed = self.history_ui.fixed_clock;
        let (now, today) = now_and_today(fixed);
        let counted = self.history_ui.clear_count.take().filter(|c| c.range == range);
        let span = counted.map_or_else(|| range.span(now, today, |ts| resolve_timestamp(ts, fixed)), |c| c.span);
        self.remove_history(Gone::span(span), Sweep::cleared(span, now));
    }

    fn remove_history(&mut self, gone: Gone, sweep: Sweep) {
        let removed = self.take_history(gone);
        self.history_ui.modal = None;
        self.history_ui.context = None;
        self.history_ui.filters = None;
        self.history_ui.select_mode(false);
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
        self.history_ui.filters = None;
        self.history_ui.select_mode(false);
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
        self.history_ui.filters = None;
        self.history_ui.select_mode(false);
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
    // This runs before each frame is drawn: the first has them at no height.
    if let Some(u) = &mut s.history_ui.unfolding
        && std::mem::replace(&mut u.drawn, true)
    {
        u.height.set(view::ROW_H);
        u.seen.set(1.0);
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
        let mut shown = Shown { query, timeline, rows, lines: vec![], version };
        shown.lay_out(s.history_ui.multi, &s.history_ui.open_folds);
        l.shown = Some(shown);
        s.history_ui.unfolding = None;
        let l = &mut s.history_ui.listing;
        (l.more, l.more_from) = (None, 0);
        if another {
            // Picked in a list that is gone.
            l.picking = None;
            l.seen = 0..0;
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
            // The lines before are as they were: the list only grows.
            shown.lay_out(s.history_ui.multi, &s.history_ui.open_folds);
            changed = true;
        }
    }
    let read = shown.rows.len();
    if l.more.is_none() && l.answer.is_none() && l.more_from != read && read < shown.timeline.rows.len() && shown.rows_to(l.seen.end) + PART / 2 > read {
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
/// navigation inside the open Filters menu, plus Escape
/// dismissal for context menus, modals, multi-select, and search in priority order.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.history_active() {
        return false;
    }
    if let Some(keys) = &mut s.history_ui.filters {
        let entries = filter_entries();
        let items = entries.iter().map(|e| ListItem { words: e.label(), ..ListItem::default() });
        match keys.press(ev, tx.clock(), &List::pull_down(items)) {
            Hit::Moved(i) => {
                tx.focus(entries[i].key(), true);
                tx.scroll_into_view(entries[i].key());
                tx.instant();
                return true;
            }
            Hit::Pick(i) => {
                pick_filter(s, entries[i], tx);
                return true;
            }
            Hit::Close => {
                s.history_ui.filters = None;
                tx.focus("history-filters-btn", true);
                tx.animated();
                return true;
            }
            _ => {}
        }
    }
    if ev.key == Key::Escape {
        if s.history_ui.context.take().is_some() {
            tx.animated();
            return true;
        }
        if s.history_ui.modal.take().is_some() {
            tx.animated();
            return true;
        }
        if s.history_ui.multi {
            s.history_ui.select_mode(false);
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
    if s.history_ui.on_shelf {
        return shelf::on_key(s, ev, tx);
    }
    if on_line_key(s, ev, tx) {
        return true;
    }
    if ev.mods.shift && ev.key == Key::Function(10)
        && let Some(key) = s.history_ui.focused_row.clone()
    {
        s.history_ui.open_menu(&key, [0.0, 0.0], true);
        tx.animated();
        return true;
    }
    false
}

/// The keys of the line that has the focus: Up and Down go to the next line, Right opens a fold and
/// Left closes it, Delete removes a row as its × does.
fn on_line_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let ui = &mut s.history_ui;
    if is_chord(ev) || ev.mods.shift || ui.context.is_some() || ui.modal.is_some() || ui.filters.is_some() {
        return false;
    }
    let (Some(on), Some(shown)) = (ui.focused_row.clone(), &ui.listing.shown) else { return false };
    let Some(at) = (0..shown.len()).find(|&i| shown.line_key(i).as_ref() == Some(&on)) else { return false };
    let open = match shown.line(at) {
        Some(TimelineItem::Fold { open, .. }) => Some(open),
        _ => None,
    };
    let is_heading = |i: &usize| matches!(shown.line(*i), Some(TimelineItem::Heading(_)));
    let to = match ev.key {
        Key::Down => (at + 1..shown.len()).find(|i| !is_heading(i)),
        Key::Up => (0..at).rev().find(|i| !is_heading(i)),
        Key::Right | Key::Left if open == Some(ev.key == Key::Left) => {
            ui.toggle_fold(&on);
            tx.animated();
            return true;
        }
        // Only where the person sees the focus is: a dialog that closes can leave it on any row.
        Key::Delete | Key::Backspace if open.is_none() && !ui.multi && tx.focus_visible() => {
            let rows = shown.rows_of(&on);
            let next = ui.row_beside(&on, None);
            tx.focus_when_shown(next.unwrap_or(SEARCH_KEY.into()), true);
            s.remove_history_rows(&rows);
            tx.animated();
            return true;
        }
        _ => return false,
    };
    if let Some(key) = to.and_then(|i| shown.line_key(i)) {
        tx.scroll_into_view(key.clone());
        tx.focus_when_shown(key, true);
        tx.instant();
    }
    true
}

/// Reads the list at once, for a scene over a database in memory to pose it as a person would.
pub fn read_now(s: &mut State) {
    ask_and_take(s);
}

fn ensure_history_active(s: &mut State) {
    if !s.history_active() {
        let hist = s.b.current().ordered().find(|&id| s.is_history_tab(id));
        if let Some(id) = hist {
            s.select(id);
        }
    }
}

/// Picks a filter in the open menu, which closes.
fn pick_filter(s: &mut State, entry: MenuEntry, tx: &mut Tx) {
    apply_menu_entry(s, entry);
    s.history_ui.filters = None;
    tx.focus("history-filters-btn", tx.focus_visible());
    tx.animated();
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

