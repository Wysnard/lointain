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
//! - Real history persistence with Unix timestamps and backwards-compatible fallback ("Earlier")
//!   for legacy saves; private browsing stays isolated and never writes to history.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use lointain_core::history::{
    ClearRange, DateFilter, EPOCH_TIMESTAMP_MIN, HistoryGroup, HistoryQuery, HistoryRow,
    HistorySection, HistorySort, LocalDate, LocalStamp, build_timeline, clear_urls, site_badge,
};
use lointain_core::{FolderId, SpaceId, TabId, session, url};
use lointain_engine::Command;
use rune::{
    Color, Cursor, El, Key, KeyEvent, PointerEvent, ScrollSpec, TextEdit, Transition, Tx, col, el,
    icon, row, spacer, text, text_input,
};

use crate::drag::{Drag, DragItem, Undo, UndoKind};
use crate::icons;
use crate::look::{Edges, Look, color, mix_oklab};
use crate::state::State;

/// Element key for the History search field (`⌘F` focuses it while History is active).
pub const SEARCH_KEY: &str = "history-search";
/// Element key for the scrollable Timeline list.
pub const LIST_KEY: &str = "history-list";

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
    pub selected: HashSet<String>,
    pub open_menu: Option<ToolbarMenu>,
    /// Keyboard-highlighted option index inside the open toolbar dropdown menu.
    pub menu_sel: Option<usize>,
    pub context: Option<RowContextMenu>,
    pub modal: Option<HistoryModal>,
    pub hovered_url: Option<String>,
    pub focused_url: Option<String>,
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
            selected: HashSet::new(),
            open_menu: None,
            menu_sel: None,
            context: None,
            modal: None,
            hovered_url: None,
            focused_url: None,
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

    fn on_filter_changed(&mut self) {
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

/// Computes the filtered, sorted, and grouped Timeline sections for `s`.
pub fn sections_for(s: &State) -> (u64, LocalDate, Vec<HistorySection>) {
    let (now, today) = now_and_today(s.history_ui.fixed_clock);
    let fixed = s.history_ui.fixed_clock;
    let from = LocalDate::parse_iso(&s.history_ui.from.text);
    let to = LocalDate::parse_iso(&s.history_ui.to.text);
    let query = HistoryQuery {
        search: &s.history_ui.search.text,
        date: s.history_ui.date,
        from,
        to,
        sort: s.history_ui.sort,
        group: s.history_ui.group,
    };
    let sections = build_timeline(&s.history, &query, today, |ts| resolve_timestamp(ts, fixed));
    (now, today, sections)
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
        if self.history_ui.multi && self.history_ui.selected.contains(primary_url) {
            let mut batch: Vec<(String, String)> = self
                .history
                .iter()
                .filter(|h| self.history_ui.selected.contains(&h.url))
                .map(|h| (h.url.clone(), lointain_core::history::display_title(h)))
                .collect();
            if !batch.is_empty() {
                // Keep most-recent-first order so dragged/kept batch preserves timeline order.
                batch.reverse();
                return batch;
            }
        }
        vec![(primary_url.to_string(), primary_title.to_string())]
    }

    /// Removes `urls` from history, saves session, and posts an Undo toast.
    pub fn remove_history_urls(&mut self, urls: Vec<String>) {
        let removed = session::remove_urls(&mut self.history, &urls);
        self.history_ui.modal = None;
        self.history_ui.context = None;
        self.history_ui.open_menu = None;
        self.history_ui.selected.clear();
        self.history_ui.multi = false;
        if removed.is_empty() {
            return;
        }
        let note = "Removed from history".to_string();
        self.undo = Some(Undo {
            kind: UndoKind::HistoryRemoved { entries: removed },
            note: note.clone(),
            landed: None,
        });
        self.notify_undo(note);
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

/// Applies any one-shot scroll restore/reset queued for the History list (`0` work when idle).
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    if !s.history_active() {
        return false;
    }
    if let Some(target_y) = s.history_ui.pending_scroll.take() {
        tx.scroll_to_y(LIST_KEY, target_y);
        return false;
    }
    false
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
        && let Some(url) = s.history_ui.focused_url.clone()
    {
        let title = s
            .history
            .iter()
            .find(|h| h.url == url)
            .map(|h| lointain_core::history::display_title(h))
            .unwrap_or_else(|| url.clone());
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

// ---- Visual helpers ----------------------------------------------------------------------------

fn quiet_line(l: &Look) -> Color {
    if l.dark { l.line } else { color("#ECECEE") }
}

fn control_border(l: &Look) -> Color {
    if l.dark { l.line } else { color("#E5E5E6") }
}

fn muted_ink(l: &Look) -> Color {
    if l.dark { mix_oklab(l.muted, l.ink, 0.22) } else { color("#72747A") }
}

fn row_hover_bg(l: &Look) -> Color {
    if l.dark { l.wash(0.08) } else { color("#F5F5F5") }
}

fn row_selected_bg(l: &Look) -> Color {
    if l.dark { l.space.alpha(0.14) } else { color("#F2F2F3") }
}

fn rail_color(l: &Look) -> Color {
    if l.dark { l.line } else { color("#E5E5E6") }
}

fn danger_solid_bg(l: &Look) -> Color {
    if l.dark { color("#C94A5A") } else { color("#A53527") }
}

fn danger_hover_bg(l: &Look) -> Color {
    if l.dark { l.danger_tone().fill } else { color("#FFF0ED") }
}

fn danger_hover_ink(l: &Look) -> Color {
    if l.dark { l.danger_tone().ink } else { color("#A1372A") }
}

/// Renders a 20×20 site glyph/favicon for a history row or drag badge.
pub(crate) fn site_glyph(s: &State, host: &str, size: f32) -> El {
    let radius = (size * 0.25).max(4.0);
    if let Some(px) = s.host_icons.get(host) {
        return el().size(size, size).radius(radius).pixels(px).shrink_by(0.0);
    }
    if let Some(px) = icons::host_pixels(host) {
        return icons::brand_el(px, size, radius).shrink_by(0.0);
    }
    let (letter, hex) = site_badge(host);
    row()
        .size(size, size)
        .center()
        .radius(radius)
        .fill(color(hex))
        .shrink_by(0.0)
        .child(text(letter).font(rune::TextStyle::new((size * 0.6).max(10.0), 650.0)).color(Color::WHITE))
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

// ---- Main view ---------------------------------------------------------------------------------

/// Renders the native History Timeline tab (`lointain://history`) inside the page card or split pane.
pub fn view(s: &State, l: &Look, width_override: Option<f32>, height_override: Option<f32>) -> El {
    let card_w = width_override.unwrap_or_else(|| {
        let measured = s.history_ui.card_size.get()[0];
        if measured > 100.0 {
            measured
        } else {
            s.slot.map(|r| r[2]).unwrap_or(1040.0)
        }
    });
    let card_h = height_override.unwrap_or_else(|| {
        let measured = s.history_ui.card_size.get()[1];
        if measured > 40.0 {
            measured
        } else {
            s.slot.map(|r| r[3]).unwrap_or(840.0)
        }
    });
    let compact = card_w < 580.0;
    let narrow = card_w < 440.0;
    let stacked_toolbar = card_w < 410.0;
    let short = card_h < 280.0;

    let (now, today, sections) = sections_for(s);
    let shown_urls: Vec<String> = sections.iter().flat_map(|sec| sec.rows.iter().map(|r| r.url.clone())).collect();
    let shown_count = shown_urls.len();

    let divider = quiet_line(l);
    let header = header_bar(s, l, compact, narrow, stacked_toolbar, short);
    let toolbar = toolbar_bar(s, l, compact, stacked_toolbar, short, today);
    let range_bar = (s.history_ui.date == DateFilter::Custom).then(|| custom_range_bar(s, l, compact, stacked_toolbar, short));

    let list_pad_x = if compact { 8.0 } else { 20.0 };
    let list_content = if sections.is_empty() {
        empty_state(s, l)
    } else {
        let mut group_els = Vec::with_capacity(sections.len());
        for sec in &sections {
            group_els.push(section_block(s, l, sec, compact, narrow, stacked_toolbar));
        }
        col().w_full().min_w(0.0).px(list_pad_x).pb(16.0).children(group_els)
    };

    let scroll_cell = s.history_ui.scroll_y.clone();
    let list_scroll = col()
        .key(LIST_KEY)
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .on_scroll_offset(move |pos| scroll_cell.set(pos.offset[1]))
        .child(list_content);

    let mut body = col()
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .min_h(0.0)
        .child(toolbar);
    if let Some(rb) = range_bar {
        body = body.child(rb);
    }
    if s.b.in_private() {
        body = body.child(private_notice(l, compact));
    }
    body = body.child(list_scroll);
    if s.history_ui.multi {
        body = body.child(bulk_footer(s, l, &shown_urls, shown_count, compact, stacked_toolbar, short));
    }

    let size_cell = s.history_ui.card_size.clone();
    let orig_cell = s.history_ui.root_origin.clone();
    let mut root = col()
        .key("history-root")
        .role("region")
        .label("History")
        .grow(1.0)
        .w_full()
        .min_w(0.0)
        .h_full()
        .radius(s.theme.radius.page)
        .clip_rounded(s.theme.radius.page)
        .fill(l.page)
        .shade(if s.b.in_private() { Some(crate::private::page_glow(l)) } else { l.shadow_page })
        .edge(if s.b.in_private() { crate::private::page_edge(l) } else { l.border_page })
        .on_layout(move |_s: &mut State, r: [f32; 4]| {
            size_cell.set([r[2], r[3]]);
            orig_cell.set([r[0], r[1]]);
        })
        .child(header)
        .child(el().w_full().h(1.0).fill(divider))
        .child(body);

    // Floating overlays inside the History card: toolbar dropdown, row context menu, modals.
    if let Some(menu) = s.history_ui.open_menu {
        root = root.child(toolbar_dropdown_layer(s, l, menu, compact, stacked_toolbar, short, card_w, card_h, today));
    }
    if let Some(ctx) = &s.history_ui.context {
        root = root.child(context_menu_layer(s, l, ctx));
    }
    if let Some(modal) = &s.history_ui.modal {
        root = root.child(modal_layer(s, l, modal, now, today, card_w, card_h));
    }
    root
}

fn header_bar(s: &State, l: &Look, compact: bool, narrow: bool, stacked: bool, short: bool) -> El {
    let badge_bg = if l.dark { l.space.alpha(0.24) } else { color("#F2F2F2") };
    let badge_fg = if l.dark { l.space } else { l.ink };
    let badge_sz = if short { 23.0 } else { 25.0 };
    let badge = row()
        .key("history-header-badge")
        .size(badge_sz, badge_sz)
        .center()
        .radius(7.0)
        .fill(badge_bg)
        .shrink_by(0.0)
        .child(icon(&icons::HISTORY, if short { 14.0 } else { 15.0 }).color(badge_fg));

    let search_bg = if l.dark { l.wash(0.07) } else { color("#F5F5F5") };
    let search_border = if l.dark { l.line } else { l.ink.alpha(0.06) };
    let mut search_box = row()
        .key("history-search-box")
        .h(if short { 28.0 } else { 31.0 })
        .px(10.0)
        .gap(7.0)
        .center_y()
        .radius(8.0)
        .fill(search_bg)
        .border(1.0, search_border)
        .child(icon(&icons::SEARCH, 14.0).color(muted_ink(l)).shrink_by(0.0))
        .child(
            text_input(&s.history_ui.search, l.font(12.0, 400.0))
                .key(SEARCH_KEY)
                .single_line()
                .label("Search history")
                .placeholder("Search history", muted_ink(l))
                .color(l.ink)
                .caret(l.accent, l.accent.alpha(0.3))
                .grow(1.0)
                .min_w(0.0)
                .h(if short { 24.0 } else { 27.0 })
                .align_y(rune::Align::Center)
                .on_edit(|s: &mut State| &mut s.history_ui.search)
                .on_input_change(|s: &mut State, tx| {
                    ensure_history_active(s);
                    s.history_ui.on_filter_changed();
                    tx.instant();
                })
                .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                    if ev.key == Key::Escape && !s.history_ui.search.text.is_empty() {
                        s.history_ui.search = TextEdit::new("");
                        s.history_ui.on_filter_changed();
                        tx.animated();
                        return true;
                    }
                    false
                }),
        );
    search_box = if stacked {
        search_box.w_full().min_w(0.0)
    } else if narrow {
        search_box.grow(1.0).min_w(100.0).max_w(190.0)
    } else if compact {
        search_box.grow(1.0).min_w(130.0).max_w(215.0)
    } else {
        search_box.w(240.0)
    };
    if !s.history_ui.search.text.is_empty() {
        search_box = search_box.child(
            row()
                .key("history-search-clear")
                .size(22.0, 22.0)
                .center()
                .radius(6.0)
                .role("button")
                .label("Clear search")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .hover_fill(l.wash(0.10))
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    s.history_ui.search = TextEdit::new("");
                    s.history_ui.on_filter_changed();
                    tx.animated();
                })
                .child(icon(&icons::CLOSE, 11.0).color(muted_ink(l))),
        );
    }

    let mut clear_btn = row()
        .key("history-clear-btn")
        .role("button")
        .label("Clear history")
        .focusable(true)
        .press_on_return()
        .h(if short { 28.0 } else { 31.0 })
        .px(if compact { 8.0 } else { 9.0 })
        .gap(6.0)
        .center()
        .radius(7.0)
        .cursor(Cursor::Pointer)
        .hover_fill(l.wash(0.06))
        .shrink_by(0.0)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            ensure_history_active(s);
            s.history_ui.open_menu = None;
            s.history_ui.menu_sel = None;
            s.history_ui.context = None;
            s.history_ui.modal = Some(HistoryModal::ClearHistory {
                range: ClearRange::LastHour,
                range_open: false,
            });
            tx.animated();
        })
        .child(icon(&icons::TRASH, 14.5).color(muted_ink(l)));
    if !compact {
        clear_btn = clear_btn.child(
            text("Clear history")
                .font(l.font(12.0, 450.0))
                .color(if l.dark { l.muted } else { color("#65666B") }),
        );
    }

    let title = text("History")
        .font(l.font(if compact { 14.0 } else { 15.0 }, 640.0).tracking(-0.25))
        .color(l.ink)
        .shrink_by(0.0);

    if stacked {
        let top_row = row()
            .w_full()
            .h(if short { 26.0 } else { 30.0 })
            .gap(7.0)
            .center_y()
            .child(badge)
            .child(title)
            .child(spacer())
            .child(clear_btn);
        return col()
            .key("history-header")
            .w_full()
            .px(10.0)
            .pt(if short { 6.0 } else { 10.0 })
            .pb(if short { 6.0 } else { 8.0 })
            .gap(if short { 5.0 } else { 8.0 })
            .shrink_by(0.0)
            .child(top_row)
            .child(search_box);
    }

    row()
        .key("history-header")
        .w_full()
        .h(if short { 40.0 } else { 53.0 })
        .px(if compact { 10.0 } else { 16.0 })
        .gap(if compact { 6.0 } else { 9.0 })
        .center_y()
        .shrink_by(0.0)
        .child(badge)
        .child(title)
        .child(spacer())
        .child(search_box)
        .child(clear_btn)
}

fn toolbar_bar(s: &State, l: &Look, compact: bool, stacked: bool, short: bool, today: LocalDate) -> El {
    let btn_h = if short { 28.0 } else { 30.0 };
    let select_btn = |key: &'static str, aria: &'static str, label: &'static str, which: ToolbarMenu, open: bool| {
        let bg = if open {
            if l.dark { l.wash(0.10) } else { color("#F2F2F3") }
        } else {
            l.surface
        };
        let rects = s.history_ui.btn_rects.clone();
        let idx = which.idx();
        row()
            .key(key)
            .role("button")
            .label(aria)
            .expanded(open)
            .focusable(true)
            .press_on_return()
            .h(btn_h)
            .px(if compact { 7.0 } else { 9.0 })
            .gap(if compact { 4.0 } else { 6.0 })
            .center_y()
            .radius(7.0)
            .fill(bg)
            .border(1.0, control_border(l))
            .hover_fill(if l.dark { l.wash(0.08) } else { color("#F6F6F7") })
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .on_layout(move |_s: &mut State, r: [f32; 4]| {
                let mut arr = rects.get();
                arr[idx] = r;
                rects.set(arr);
            })
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                ensure_history_active(s);
                s.history_ui.context = None;
                if s.history_ui.open_menu == Some(which) {
                    s.history_ui.open_menu = None;
                    s.history_ui.menu_sel = None;
                } else {
                    s.history_ui.open_menu = Some(which);
                    if tx.focus_visible() {
                        let entries = menu_entries(which);
                        if let Some(first) = entries.first() {
                            s.history_ui.menu_sel = Some(0);
                            tx.focus_when_shown(first.key(), true);
                        } else {
                            s.history_ui.menu_sel = None;
                        }
                    } else {
                        s.history_ui.menu_sel = None;
                    }
                }
                let _ = today;
                tx.animated();
            })
            .child(
                text(label)
                    .font(l.font(if compact { 11.0 } else { 12.0 }, 450.0))
                    .color(l.ink),
            )
            .child(icon(&icons::CHEVRON_DOWN, 12.0).color(muted_ink(l)))
    };

    let multi = s.history_ui.multi;
    let mut toggle_sel = row()
        .key("history-select-btn")
        .role("button")
        .label(if multi { "Done" } else { "Select" })
        .focusable(true)
        .press_on_return()
        .h(btn_h)
        .px(if compact { 8.0 } else { 10.0 })
        .center()
        .radius(7.0)
        .hover_fill(l.wash(0.07))
        .cursor(Cursor::Pointer)
        .shrink_by(0.0)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            ensure_history_active(s);
            s.history_ui.open_menu = None;
            s.history_ui.menu_sel = None;
            s.history_ui.context = None;
            s.history_ui.multi = !s.history_ui.multi;
            s.history_ui.selected.clear();
            tx.animated();
        })
        .child(
            text(if multi { "Done" } else { "Select" })
                .font(l.font(if compact { 11.0 } else { 12.0 }, 500.0))
                .color(if multi { l.ink } else if l.dark { l.muted } else { color("#505157") }),
        );
    if multi {
        toggle_sel = toggle_sel.fill(if l.dark { l.wash(0.12) } else { color("#EEEEEE") });
    }

    if stacked {
        let open = s.history_ui.open_menu.is_some();
        let active_count = usize::from(s.history_ui.date != DateFilter::All)
            + usize::from(s.history_ui.sort != HistorySort::MostRecent)
            + usize::from(s.history_ui.group != HistoryGroup::ByDate);
        let bg = if open {
            if l.dark { l.wash(0.10) } else { color("#F2F2F3") }
        } else {
            l.surface
        };
        let aria = format!(
            "Filters: {}, {}, {}",
            s.history_ui.date.label(),
            s.history_ui.sort.label(),
            s.history_ui.group.label()
        );
        let rects = s.history_ui.btn_rects.clone();
        let idx = ToolbarMenu::Filters.idx();
        let mut filters_btn = row()
            .key("history-filters-btn")
            .role("button")
            .label(aria)
            .expanded(open)
            .focusable(true)
            .press_on_return()
            .h(btn_h)
            .px(8.0)
            .gap(5.0)
            .center_y()
            .radius(7.0)
            .fill(bg)
            .border(1.0, control_border(l))
            .hover_fill(if l.dark { l.wash(0.08) } else { color("#F6F6F7") })
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .on_layout(move |_s: &mut State, r: [f32; 4]| {
                let mut arr = rects.get();
                arr[idx] = r;
                rects.set(arr);
            })
            .on_press(|s: &mut State, tx: &mut rune::Tx| {
                ensure_history_active(s);
                s.history_ui.context = None;
                if s.history_ui.open_menu.is_some() {
                    s.history_ui.open_menu = None;
                    s.history_ui.menu_sel = None;
                } else {
                    s.history_ui.open_menu = Some(ToolbarMenu::Filters);
                    if tx.focus_visible() {
                        let entries = menu_entries(ToolbarMenu::Filters);
                        if let Some(first) = entries.first() {
                            s.history_ui.menu_sel = Some(0);
                            tx.focus_when_shown(first.key(), true);
                        } else {
                            s.history_ui.menu_sel = None;
                        }
                    } else {
                        s.history_ui.menu_sel = None;
                    }
                }
                tx.animated();
            })
            .child(text("Filters").font(l.font(11.5, 500.0)).color(l.ink));
        if active_count > 0 {
            let pill_bg = if l.dark { l.space.alpha(0.24) } else { l.ink.alpha(0.08) };
            filters_btn = filters_btn.child(
                row()
                    .key("history-filters-count")
                    .h(16.0)
                    .px(5.0)
                    .center()
                    .radius(8.0)
                    .fill(pill_bg)
                    .shrink_by(0.0)
                    .child(text(active_count.to_string()).font(l.font(10.0, 620.0)).color(l.ink)),
            );
        }
        filters_btn = filters_btn.child(icon(&icons::CHEVRON_DOWN, 12.0).color(muted_ink(l)));

        return row()
            .key("history-toolbar")
            .w_full()
            .px(10.0)
            .pt(if short { 4.0 } else { 8.0 })
            .pb(if short { 4.0 } else { 6.0 })
            .gap(6.0)
            .center_y()
            .shrink_by(0.0)
            .child(filters_btn)
            .child(spacer())
            .child(toggle_sel);
    }

    row()
        .key("history-toolbar")
        .w_full()
        .px(if compact { 10.0 } else { 20.0 })
        .pt(if short { 4.0 } else if compact { 10.0 } else { 12.0 })
        .pb(if short { 4.0 } else if compact { 6.0 } else { 8.0 })
        .gap(if compact { 5.0 } else { 7.0 })
        .center_y()
        .shrink_by(0.0)
        .child(select_btn(
            "history-date-btn",
            "Date filter",
            s.history_ui.date.label(),
            ToolbarMenu::Date,
            s.history_ui.open_menu == Some(ToolbarMenu::Date),
        ))
        .child(select_btn(
            "history-sort-btn",
            "Sort history",
            s.history_ui.sort.label(),
            ToolbarMenu::Sort,
            s.history_ui.open_menu == Some(ToolbarMenu::Sort),
        ))
        .child(select_btn(
            "history-group-btn",
            "Group history",
            s.history_ui.group.label(),
            ToolbarMenu::Group,
            s.history_ui.open_menu == Some(ToolbarMenu::Group),
        ))
        .child(spacer())
        .child(toggle_sel)
}

fn custom_range_bar(s: &State, l: &Look, compact: bool, stacked: bool, short: bool) -> El {
    let from_bad = !s.history_ui.from.text.trim().is_empty() && LocalDate::parse_iso(&s.history_ui.from.text).is_none();
    let to_bad = !s.history_ui.to.text.trim().is_empty() && LocalDate::parse_iso(&s.history_ui.to.text).is_none();
    let input_w = if compact { 102.0 } else { 116.0 };

    let make_field = |key: &'static str, label: &'static str, edit: &TextEdit, bad: bool, is_from: bool| {
        let mut r = row()
            .h(if short { 26.0 } else { 29.0 })
            .px(if stacked { 6.0 } else { 8.0 })
            .center_y()
            .radius(7.0)
            .fill(l.surface)
            .border(1.0, if bad { danger_hover_ink(l) } else { control_border(l) });
        r = if stacked { r.grow(1.0).min_w(0.0) } else { r.w(input_w) };
        r.child(
            text_input(edit, l.font(if compact { 11.0 } else { 12.0 }, 450.0))
                .key(key)
                .single_line()
                .label(label)
                .placeholder("YYYY-MM-DD", muted_ink(l))
                .color(l.ink)
                .caret(l.accent, l.accent.alpha(0.3))
                .grow(1.0)
                .min_w(0.0)
                .h(if short { 22.0 } else { 25.0 })
                .align_y(rune::Align::Center)
                .on_edit(move |s: &mut State| {
                    if is_from { &mut s.history_ui.from } else { &mut s.history_ui.to }
                })
                .on_input_change(|s: &mut State, tx| {
                    ensure_history_active(s);
                    s.history_ui.on_filter_changed();
                    tx.instant();
                }),
        )
    };

    if stacked {
        let inputs = row()
            .w_full()
            .gap(5.0)
            .center_y()
            .child(make_field("history-from-input", "From date", &s.history_ui.from, from_bad, true))
            .child(text("to").font(l.font(11.0, 450.0)).color(muted_ink(l)).shrink_by(0.0))
            .child(make_field("history-to-input", "To date", &s.history_ui.to, to_bad, false));
        let mut wrap = col()
            .key("history-range-bar")
            .w_full()
            .px(10.0)
            .pb(if short { 4.0 } else { 6.0 })
            .gap(4.0)
            .shrink_by(0.0)
            .child(inputs);
        if from_bad || to_bad {
            wrap = wrap.child(text("Use YYYY-MM-DD").font(l.font(11.0, 450.0)).color(danger_hover_ink(l)));
        }
        return wrap;
    }

    let mut bar = row()
        .key("history-range-bar")
        .w_full()
        .px(if compact { 10.0 } else { 20.0 })
        .pb(if short { 4.0 } else { 6.0 })
        .gap(8.0)
        .center_y()
        .shrink_by(0.0)
        .child(make_field("history-from-input", "From date", &s.history_ui.from, from_bad, true))
        .child(text("to").font(l.font(12.0, 450.0)).color(muted_ink(l)))
        .child(make_field("history-to-input", "To date", &s.history_ui.to, to_bad, false));
    if from_bad || to_bad {
        bar = bar.child(text("Use YYYY-MM-DD").font(l.font(11.0, 450.0)).color(danger_hover_ink(l)));
    }
    bar
}

fn private_notice(l: &Look, compact: bool) -> El {
    row()
        .key("history-private-note")
        .w_full()
        .px(if compact { 10.0 } else { 20.0 })
        .pb(6.0)
        .gap(6.0)
        .center_y()
        .shrink_by(0.0)
        .child(icon(&icons::MASK, 13.0).color(crate::private::mark(l)).shrink_by(0.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text("History from regular browsing")
                        .key("history-private-heading")
                        .font(l.font(12.0, 600.0))
                        .color(l.ink)
                        .wrap(),
                )
                .child(
                    text("Private visits aren’t saved.")
                        .key("history-private-sub")
                        .font(l.font(11.5, 450.0))
                        .color(muted_ink(l))
                        .wrap(),
                ),
        )
}

fn section_block(s: &State, l: &Look, sec: &HistorySection, compact: bool, narrow: bool, stacked: bool) -> El {
    let count = sec.rows.len();
    let count_text = if count == 1 { "1 page".to_string() } else { format!("{count} pages") };

    let make_select_group = || {
        let group_urls: Vec<String> = sec.rows.iter().map(|r| r.url.clone()).collect();
        row()
            .key(format!("history-select-group-{}", sec.key))
            .role("button")
            .label(format!("Select group {}", sec.label))
            .focusable(true)
            .press_on_return()
            .px(7.0)
            .py(if stacked { 3.0 } else { 4.0 })
            .radius(6.0)
            .hover_fill(l.wash(0.07))
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                for u in &group_urls {
                    s.history_ui.selected.insert(u.clone());
                }
                tx.animated();
            })
            .child(text("Select group").font(l.font(11.5, 500.0)).color(l.ink))
    };

    let head = if s.history_ui.multi && stacked {
        // In narrow split panes (< 410pt), give the group/domain heading the full row width so
        // website hosts stay legible instead of truncating to a few characters beside "Select group".
        col()
            .key(format!("history-group-{}", sec.key))
            .w_full()
            .pt(12.0)
            .pb(6.0)
            .px(4.0)
            .gap(3.0)
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .child(
                        text(sec.label.clone())
                            .font(l.font(12.0, 620.0).tracking(-0.2))
                            .color(l.ink)
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(text(count_text).font(l.font(11.5, 400.0)).color(muted_ink(l)).shrink_by(0.0)),
            )
            .child(row().w_full().child(make_select_group().ml(-7.0)))
    } else {
        let mut h = row()
            .key(format!("history-group-{}", sec.key))
            .w_full()
            .pt(14.0)
            .pb(8.0)
            .px(4.0)
            .gap(8.0)
            .center_y()
            .child(
                text(sec.label.clone())
                    .font(l.font(if compact { 12.0 } else { 13.0 }, 620.0).tracking(-0.2))
                    .color(l.ink)
                    .truncate()
                    .min_w(0.0)
                    .shrink(),
            )
            .child(text(count_text).font(l.font(11.5, 400.0)).color(muted_ink(l)).shrink_by(0.0));
        if s.history_ui.multi {
            h = h.child(spacer()).child(make_select_group());
        }
        h
    };

    let show_rail = s.history_ui.group == HistoryGroup::ByDate
        && !s.history_ui.multi
        && !narrow
        && sec.rows.len() > 1;
    let mut row_els = Vec::with_capacity(sec.rows.len() + 1);
    if show_rail {
        // Continuous 1px vertical timeline rail running down the center of the 41px time column
        // (5px row left pad + 20.5px half of 41px = 25.5px; rounded to 25px matching prototype).
        row_els.push(
            el().key(format!("history-rail-{}", sec.key))
                .inert()
                .w(1.0)
                .pin(Some(25.0), Some(14.0), None, Some(14.0))
                .fill(rail_color(l)),
        );
    }
    for item in &sec.rows {
        row_els.push(history_row(s, l, item, compact, narrow, show_rail));
    }

    col()
        .key(format!("history-sec-{}", sec.key))
        .w_full()
        .min_w(0.0)
        .child(head)
        .child(col().w_full().min_w(0.0).children(row_els))
}

fn history_row(s: &State, l: &Look, item: &HistoryRow, compact: bool, narrow: bool, has_rail: bool) -> El {
    let multi = s.history_ui.multi;
    let checked = multi && s.history_ui.selected.contains(&item.url);
    let targeted = s.history_ui.context.as_ref().is_some_and(|c| c.primary_url == item.url);
    let hovered = s.history_ui.hovered_url.as_deref() == Some(item.url.as_str()) && s.drag.is_none();
    let dragging_this = s.drag.is_some_and(|d| matches!(d.item, DragItem::History(_)))
        && s.history_drag.iter().any(|(u, _)| u == &item.url);

    let bg = if checked || targeted {
        row_selected_bg(l)
    } else if hovered {
        row_hover_bg(l)
    } else {
        l.page
    };

    let url_click = item.url.clone();
    let url_hover = item.url.clone();
    let url_focus = item.url.clone();
    let url_ctx = item.url.clone();
    let title_ctx = item.title.clone();
    let url_remove = item.url.clone();
    let url_drag_payload = item.url.clone();
    let url_drag_start = item.url.clone();
    let title_drag_start = item.title.clone();

    let mut r = row()
        .key(format!("history-row-{}", item.source_index))
        .role("button")
        .label(format!("{} — {}", item.title, item.host))
        .focusable(true)
        .press_on_return()
        .w_full()
        .min_w(0.0)
        .h(if compact { 41.0 } else { 42.0 })
        .px(5.0)
        .gap(if compact { 5.0 } else { 7.0 })
        .center_y()
        .radius(8.0)
        .cursor(if s.drag.is_some() { Cursor::Grabbing } else { Cursor::Pointer })
        .on_hover_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
            if inside {
                if s.history_ui.hovered_url.as_deref() != Some(url_hover.as_str()) {
                    s.history_ui.hovered_url = Some(url_hover.clone());
                    tx.instant();
                }
            } else if s.history_ui.hovered_url.as_deref() == Some(url_hover.as_str()) {
                s.history_ui.hovered_url = None;
                tx.instant();
            }
        })
        .on_focus_within_change(move |s: &mut State, inside: bool, _tx: &mut Tx| {
            if inside {
                s.history_ui.focused_url = Some(url_focus.clone());
            } else if s.history_ui.focused_url.as_deref() == Some(url_focus.as_str()) {
                s.history_ui.focused_url = None;
            }
        })
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            ensure_history_active(s);
            s.history_ui.open_menu = None;
            s.history_ui.context = None;
            if s.history_ui.multi {
                if !s.history_ui.selected.remove(&url_click) {
                    s.history_ui.selected.insert(url_click.clone());
                }
                tx.animated();
            } else {
                // Regular click opens a NEW regular tab in the current Space (no return button).
                s.open_new_tab(&url_click);
                tx.animated();
            }
        })
        .on_secondary_press_local(move |s: &mut State, p: PointerEvent, tx: &mut Tx| {
            ensure_history_active(s);
            s.history_ui.open_menu = None;
            let entries = s.history_batch_for(&url_ctx, &title_ctx);
            let card_origin = s.slot.map(|r| [r[0], r[1]]).unwrap_or([0.0, 0.0]);
            let pos = [(p.window_x - card_origin[0]).max(8.0), (p.window_y - card_origin[1]).max(8.0)];
            s.history_ui.context = Some(RowContextMenu {
                entries,
                primary_url: url_ctx.clone(),
                pos,
            });
            tx.animated();
        });

    if checked || targeted {
        r = r.fill(row_selected_bg(l));
    } else if hovered {
        r = r.fill(row_hover_bg(l));
    } else {
        r = r.hover_fill(row_hover_bg(l));
    }

    // 1. Multi-select checkbox (only in Select mode).
    if multi {
        let cb_fill = if checked {
            if l.dark { l.accent } else { color("#313238") }
        } else {
            l.surface
        };
        let cb_border = if checked {
            cb_fill
        } else if l.dark {
            l.muted.alpha(0.6)
        } else {
            color("#B6B7BC")
        };
        let mut cb = row()
            .key(format!("history-check-{}", item.source_index))
            .size(15.0, 15.0)
            .mx(2.0)
            .center()
            .radius(4.0)
            .fill(cb_fill)
            .border(1.25, cb_border)
            .shrink_by(0.0);
        if checked {
            let mark_c = if l.dark { color("#12101A") } else { Color::WHITE };
            cb = cb.child(icon(&icons::CHECK, 10.5).color(mark_c));
        }
        r = r.child(cb);
    }

    // 2. Timestamp column (sits on top of the vertical timeline rail with solid chip bg).
    if !narrow {
        let time_str = item.stamp.map(|st| st.time_hhmm()).unwrap_or_default();
        let mut time_el = row()
            .w(41.0)
            .h(20.0)
            .center()
            .radius(4.0)
            .shrink_by(0.0)
            .child(text(time_str).font(l.font(11.0, 450.0)).color(muted_ink(l)));
        if has_rail {
            time_el = time_el.fill(bg);
        }
        r = r.child(time_el);
    }

    // 3. Site glyph / cached favicon (20×20 desktop, 18×18 compact).
    let glyph_sz = if compact { 18.0 } else { 20.0 };
    r = r.child(site_glyph(s, &item.host, glyph_sz));

    // 4. Title + optional host (By date only, omitted in By website & compact). NO bookmark icon!
    let show_host = s.history_ui.group == HistoryGroup::ByDate && !compact && !item.host.is_empty();
    let mut link = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(9.0)
        .center_y()
        .child(
            text(item.title.clone())
                .font(l.font(if compact { 12.0 } else { 12.5 }, 480.0))
                .color(l.ink)
                .truncate()
                .shrink(),
        );
    if show_host {
        link = link.child(
            text(item.host.clone())
                .font(l.font(11.5, 400.0))
                .color(muted_ink(l))
                .truncate()
                .shrink_by(0.5),
        );
    }
    r = r.child(link);

    // 5. Direct remove `×` action (hidden at rest, revealed on hover/focus/context-target like prototype).
    let focused = s.history_ui.focused_url.as_deref() == Some(item.url.as_str());
    let show_remove = hovered || targeted || focused;
    let remove_btn = row()
        .key(format!("history-remove-{}", item.source_index))
        .role("button")
        .label("Remove from history")
        .focusable(true)
        .press_on_return()
        .size(26.0, 26.0)
        .center()
        .radius(6.0)
        .hover_group()
        .hover_fill(danger_hover_bg(l))
        .cursor(Cursor::Pointer)
        .shrink_by(0.0)
        .opacity(if show_remove { 1.0 } else { 0.0 })
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            ensure_history_active(s);
            s.remove_history_urls(vec![url_remove.clone()]);
            tx.animated();
        })
        .child(
            icon(&icons::CLOSE, 13.0)
                .color(muted_ink(l))
                .group_color(danger_hover_ink(l)),
        );
    r = r.child(remove_btn);

    if dragging_this {
        r = r.opacity(0.45);
    }

    // Drag source: drag history entry (or selected batch) onto horizontal Space dots, Kept section,
    // or Kept folders in the sidebar.
    r.drag_threshold(crate::drag::THRESHOLD)
        .on_drag_payload(move |s: &State| {
            let count = if s.history_ui.multi && s.history_ui.selected.contains(&url_drag_payload) {
                s.history_ui.selected.len().max(1)
            } else {
                1
            };
            Some(rune::DragPayload::new(DragItem::History(count)))
        })
        .drag_preview_opacity(0.0)
        .on_payload_drag_start(move |s: &mut State, _p: &rune::DragPayload, tx: &mut Tx| {
            let entries = s.history_batch_for(&url_drag_start, &title_drag_start);
            let count = entries.len().max(1);
            s.history_drag = entries;
            let info = tx.active_app_drag();
            let at = info.as_ref().and_then(|d| d.pointer());
            let grab = info.map(|d| d.grab_offset()).unwrap_or([0.0, 0.0]);
            s.drag = Some(Drag {
                item: DragItem::History(count),
                tab: TabId(0),
                over: None,
                last: None,
                at,
                grab,
            });
            s.history_ui.context = None;
            s.history_ui.open_menu = None;
            s.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(true));
            s.dismiss_tab_menu_quiet();
            s.space_dot_rects.clear();
            s.spaces_footer.on_drag_start();
            s.pin_slot_rect = None;
            s.hovered = None;
            s.hovered_folder = None;
            s.landed = None;
            s.drag_folder_hover = None;
            tx.animated();
        })
        .on_payload_drag_end(|s: &mut State, _o, tx: &mut Tx| {
            s.cancel_drag();
            tx.animated();
        })
}

fn bulk_footer(s: &State, l: &Look, shown_urls: &[String], shown_count: usize, compact: bool, stacked: bool, short: bool) -> El {
    let sel_count = s.history_ui.selected.len();
    let all_selected = shown_count > 0 && shown_urls.iter().all(|u| s.history_ui.selected.contains(u));
    let toggle_urls = shown_urls.to_vec();
    let act_h = if short { 28.0 } else { 32.0 };

    let select_all_btn = row()
        .key("history-select-all")
        .role("button")
        .label(if all_selected { "Deselect all" } else { "Select all" })
        .focusable(true)
        .press_on_return()
        .px(8.0)
        .py(if short { 4.0 } else { 6.0 })
        .radius(7.0)
        .hover_fill(l.wash(0.07))
        .cursor(Cursor::Pointer)
        .shrink_by(0.0)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            if all_selected {
                s.history_ui.selected.clear();
            } else {
                s.history_ui.selected = toggle_urls.iter().cloned().collect();
            }
            tx.animated();
        })
        .child(
            text(if all_selected { "Deselect all" } else { "Select all" })
                .font(l.font(12.0, 500.0))
                .color(l.ink),
        );
    let count_lbl = text(format!("{sel_count} selected"))
        .font(l.font(12.0, 450.0))
        .color(muted_ink(l))
        .shrink_by(0.0);

    let make_actions = || {
        let solid_bg = if l.dark { l.accent } else { color("#222222") };
        let solid_hover = if l.dark { l.accent.alpha(0.88) } else { color("#444444") };
        let solid_fg = if l.dark { color("#12101A") } else { Color::WHITE };
        let remove_btn = row()
            .key("history-bulk-remove")
            .role("button")
            .label("Remove selected")
            .focusable(true)
            .press_on_return()
            .size(act_h, act_h)
            .center()
            .radius(7.0)
            .hover_group()
            .hover_fill(danger_hover_bg(l))
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .on_press(|s: &mut State, tx: &mut rune::Tx| {
                let urls: Vec<String> = s.history_ui.selected.iter().cloned().collect();
                if !urls.is_empty() {
                    s.history_ui.modal = Some(HistoryModal::ConfirmRemove { urls });
                    tx.animated();
                }
            })
            .child(icon(&icons::TRASH, 15.0).color(muted_ink(l)).group_color(danger_hover_ink(l)));
        let mut keep_btn = row()
            .key("history-bulk-keep")
            .role("button")
            .label("Keep in Space")
            .focusable(true)
            .press_on_return()
            .h(act_h)
            .px(12.0)
            .center()
            .radius(7.0)
            .fill(solid_bg)
            .hover_fill(solid_hover)
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut State, tx: &mut rune::Tx| {
                let entries: Vec<(String, String)> = s
                    .history
                    .iter()
                    .filter(|h| s.history_ui.selected.contains(&h.url))
                    .map(|h| (h.url.clone(), lointain_core::history::display_title(h)))
                    .collect();
                if !entries.is_empty() {
                    s.history_ui.modal = Some(HistoryModal::KeepInSpace { entries });
                    tx.animated();
                }
            })
            .child(text("Keep in Space").font(l.font(12.0, 550.0)).color(solid_fg));
        if stacked {
            keep_btn = keep_btn.grow(1.0).min_w(0.0);
        } else {
            keep_btn = keep_btn.shrink_by(0.0);
        }
        (remove_btn, keep_btn)
    };

    let foot = if stacked {
        let mut c = col()
            .key("history-bulk-foot")
            .w_full()
            .px(10.0)
            .py(if short { 5.0 } else { 7.0 })
            .gap(if short { 4.0 } else { 6.0 })
            .fill(l.page)
            .shrink_by(0.0)
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .child(select_all_btn)
                    .child(spacer())
                    .child(count_lbl),
            );
        if sel_count > 0 {
            let (remove_btn, keep_btn) = make_actions();
            c = c.child(row().w_full().gap(6.0).center_y().child(remove_btn).child(keep_btn));
        }
        c
    } else {
        let mut r = row()
            .key("history-bulk-foot")
            .w_full()
            .min_h(if short { 36.0 } else { 44.0 })
            .px(if compact { 10.0 } else { 15.0 })
            .py(if short { 4.0 } else { 6.0 })
            .gap(8.0)
            .center_y()
            .fill(l.page)
            .shrink_by(0.0)
            .child(select_all_btn)
            .child(count_lbl)
            .child(spacer());
        if sel_count > 0 {
            let (remove_btn, keep_btn) = make_actions();
            r = r.child(remove_btn).child(keep_btn);
        }
        r
    };
    col()
        .w_full()
        .shrink_by(0.0)
        .child(el().w_full().h(1.0).fill(quiet_line(l)))
        .child(foot)
}

fn empty_state(s: &State, l: &Look) -> El {
    let truly_empty = s.history.is_empty();
    let has_search = !s.history_ui.search.text.trim().is_empty();
    let has_date_filter = s.history_ui.date != DateFilter::All;

    let mut box_el = col()
        .key("history-empty")
        .w_full()
        .pt(88.0)
        .pb(40.0)
        .px(24.0)
        .items_center()
        .gap(10.0)
        .child(
            icon(
                if !truly_empty && has_search { &icons::SEARCH } else { &icons::HISTORY },
                26.0,
            )
            .color(muted_ink(l).alpha(0.68)),
        )
        .child(
            text(if truly_empty { "No browsing history yet." } else { "No pages found" })
                .font(l.font(14.0, 560.0))
                .color(if truly_empty { muted_ink(l) } else { l.ink }),
        );
    if truly_empty {
        box_el = box_el.child(
            text("Pages you visit outside private browsing appear here.")
                .font(l.font(12.0, 400.0))
                .color(muted_ink(l).alpha(0.85)),
        );
    } else {
        let action_btn = |key: &'static str, label: &'static str, on_press: fn(&mut State, &mut Tx)| {
            row()
                .key(key)
                .role("button")
                .label(label)
                .focusable(true)
                .press_on_return()
                .h(30.0)
                .px(12.0)
                .center()
                .radius(7.0)
                .fill(if l.dark { l.wash(0.10) } else { color("#EEEEEE") })
                .hover_fill(if l.dark { l.wash(0.16) } else { color("#E4E4E6") })
                .cursor(Cursor::Pointer)
                .on_press(on_press)
                .child(text(label).font(l.font(12.0, 500.0)).color(l.ink))
        };
        let mut actions = row().gap(8.0).pt(4.0).flex_wrap().justify_center().center_y();
        if has_search {
            actions = actions.child(action_btn("history-clear-search", "Clear search", |s, tx| {
                s.history_ui.search = TextEdit::new("");
                s.history_ui.on_filter_changed();
                tx.animated();
            }));
        }
        if has_date_filter || !has_search {
            actions = actions.child(action_btn("history-reset-filters", "Reset filters", |s, tx| {
                s.history_ui.reset_filters();
                tx.animated();
            }));
        }
        box_el = box_el.child(actions);
    }
    box_el
}

// ---- Floating overlays: Toolbar dropdown, Context menu, Modals ---------------------------------

fn popover_shadow(l: &Look) -> (f32, f32, Color) {
    if l.dark {
        (12.0, 34.0, Color::BLACK.alpha(0.55))
    } else {
        (12.0, 34.0, color("#172331").alpha(0.14))
    }
}

#[allow(clippy::too_many_arguments)]
fn toolbar_dropdown_layer(
    s: &State,
    l: &Look,
    menu: ToolbarMenu,
    compact: bool,
    stacked: bool,
    short: bool,
    card_w: f32,
    card_h: f32,
    today: LocalDate,
) -> El {
    let effective = if stacked { ToolbarMenu::Filters } else { menu };
    let base_x = if compact { 10.0 } else { 20.0 };
    let menu_w = if effective == ToolbarMenu::Filters {
        (card_w - 20.0).clamp(180.0, 224.0)
    } else {
        156.0
    };
    let br = s.history_ui.btn_rects.get()[effective.idx()];
    let orig = s.history_ui.root_origin.get();
    let raw_left: f32 = if br[2] > 0.0 {
        br[0] - orig[0]
    } else {
        match effective {
            ToolbarMenu::Date | ToolbarMenu::Filters => base_x,
            ToolbarMenu::Sort => base_x + if compact { 92.0 } else { 108.0 },
            ToolbarMenu::Group => base_x + if compact { 188.0 } else { 222.0 },
        }
    };
    let left = raw_left.clamp(8.0, (card_w - menu_w - 8.0).max(8.0));
    let fallback_top = if stacked {
        (if short { 65.0 } else { 87.0 }) + 1.0 + (if short { 36.0 } else { 44.0 })
    } else {
        (if short { 40.0 } else { 53.0 }) + 1.0 + (if short { 36.0 } else if compact { 44.0 } else { 48.0 })
    };
    let top = if br[3] > 0.0 {
        (br[1] + br[3] - orig[1] + 4.0).max(0.0)
    } else {
        fallback_top
    };

    let dense_menu = short || (effective == ToolbarMenu::Filters && card_h < 540.0);
    let item_h = if dense_menu { 24.0 } else { 29.0 };
    let trigger_key = effective.trigger_key();
    let push_date = |out: &mut Vec<El>| {
        for opt in DateFilter::ALL {
            let active = s.history_ui.date == opt;
            out.push(dropdown_item_h(
                l,
                format!("history-date-opt-{}", opt.label()),
                opt.label(),
                active,
                item_h,
                move |s, tx| {
                    s.history_ui.date = opt;
                    if opt == DateFilter::Custom {
                        s.history_ui.ensure_custom_bounds(today);
                    }
                    s.history_ui.open_menu = None;
                    s.history_ui.menu_sel = None;
                    s.history_ui.on_filter_changed();
                    if tx.focus_visible() {
                        tx.focus(trigger_key, true);
                    }
                    tx.animated();
                },
            ));
        }
    };
    let push_sort = |out: &mut Vec<El>| {
        for opt in HistorySort::ALL {
            let active = s.history_ui.sort == opt;
            out.push(dropdown_item_h(
                l,
                format!("history-sort-opt-{}", opt.label()),
                opt.label(),
                active,
                item_h,
                move |s, tx| {
                    s.history_ui.sort = opt;
                    s.history_ui.open_menu = None;
                    s.history_ui.menu_sel = None;
                    s.history_ui.on_filter_changed();
                    if tx.focus_visible() {
                        tx.focus(trigger_key, true);
                    }
                    tx.animated();
                },
            ));
        }
    };
    let push_group = |out: &mut Vec<El>| {
        for opt in HistoryGroup::ALL {
            let active = s.history_ui.group == opt;
            out.push(dropdown_item_h(
                l,
                format!("history-group-opt-{}", opt.label()),
                opt.label(),
                active,
                item_h,
                move |s, tx| {
                    s.history_ui.group = opt;
                    s.history_ui.open_menu = None;
                    s.history_ui.menu_sel = None;
                    s.history_ui.on_filter_changed();
                    if tx.focus_visible() {
                        tx.focus(trigger_key, true);
                    }
                    tx.animated();
                },
            ));
        }
    };
    let section_lbl = |key: &'static str, title: &'static str| {
        row()
            .key(key)
            .w_full()
            .px(9.0)
            .pt(if dense_menu { 2.0 } else { 4.0 })
            .pb(if dense_menu { 1.0 } else { 2.0 })
            .child(text(title).font(l.label()).color(muted_ink(l)))
    };

    let mut rows_el: Vec<El> = Vec::new();
    match effective {
        ToolbarMenu::Date => push_date(&mut rows_el),
        ToolbarMenu::Sort => push_sort(&mut rows_el),
        ToolbarMenu::Group => push_group(&mut rows_el),
        ToolbarMenu::Filters => {
            let div_my = if dense_menu { 2.0 } else { 3.0 };
            rows_el.push(section_lbl("history-filters-sec-date", "DATE"));
            push_date(&mut rows_el);
            rows_el.push(el().key("history-filters-div-sort").w_full().h(1.0).my(div_my).fill(quiet_line(l)));
            rows_el.push(section_lbl("history-filters-sec-sort", "SORT"));
            push_sort(&mut rows_el);
            rows_el.push(el().key("history-filters-div-group").w_full().h(1.0).my(div_my).fill(quiet_line(l)));
            rows_el.push(section_lbl("history-filters-sec-group", "GROUP"));
            push_group(&mut rows_el);
        }
    }

    let sh = popover_shadow(l);
    let max_h = (card_h - top - 6.0).max(48.0);
    let mut card = col()
        .key("history-toolbar-menu")
        .role("menu")
        .w(menu_w)
        .max_h(max_h)
        .padding(4.0)
        .radius(10.0)
        .fill(l.surface)
        .border(1.0, control_border(l))
        .shadow(sh.0, sh.1, sh.2)
        .transition(Transition::none())
        .children(rows_el)
        .pin(Some(left), Some(top), None, None);
    if effective == ToolbarMenu::Filters || short {
        card = card.scroll(ScrollSpec::default());
    }

    el().key("history-dropdown-backdrop")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.history_ui.open_menu = None;
            s.history_ui.menu_sel = None;
            tx.animated();
        })
        .child(card)
}

fn dropdown_item_h(
    l: &Look,
    key: String,
    label: &'static str,
    selected: bool,
    height: f32,
    on_pick: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let mut r = row()
        .key(key)
        .role("menuitem")
        .label(label)
        .focusable(true)
        .press_on_return()
        .w_full()
        .h(height)
        .px(9.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .hover_fill(l.wash(0.07))
        .cursor(Cursor::Pointer)
        .on_press(on_pick)
        .child(
            text(label)
                .font(l.font(12.0, if selected { 600.0 } else { 450.0 }))
                .color(l.ink)
                .grow(1.0),
        );
    if selected {
        r = r.child(icon(&icons::CHECK, 12.5).color(if l.dark { l.accent } else { l.ink }));
    }
    r
}

fn context_menu_layer(s: &State, l: &Look, ctx: &RowContextMenu) -> El {
    let menu_w = 208.0f32;
    let count = ctx.entries.len();
    let single = count == 1;
    let est_h = if single { 118.0 } else { 86.0 };
    let [cw, ch] = s.history_ui.card_size.get();
    let left = ctx.pos[0].clamp(6.0, (cw - menu_w - 6.0).max(6.0));
    let top = ctx.pos[1].clamp(6.0, (ch - est_h - 6.0).max(6.0));

    let open_url = ctx.primary_url.clone();
    let keep_entries = ctx.entries.clone();
    let remove_urls: Vec<String> = ctx.entries.iter().map(|(u, _)| u.clone()).collect();

    let mut items: Vec<El> = Vec::new();
    if single {
        items.push(context_item(
            l,
            "history-ctx-open",
            "Open page",
            &icons::CHEVRON_RIGHT,
            false,
            move |s, tx| {
                s.history_ui.context = None;
                s.open_new_tab(&open_url);
                tx.animated();
            },
        ));
    }
    let keep_label = if count > 1 {
        format!("Keep {count} in Space…")
    } else {
        "Keep in Space…".to_string()
    };
    items.push(context_item(
        l,
        "history-ctx-keep",
        &keep_label,
        &icons::PLUS,
        false,
        move |s, tx| {
            s.history_ui.context = None;
            s.history_ui.modal = Some(HistoryModal::KeepInSpace { entries: keep_entries.clone() });
            tx.animated();
        },
    ));
    items.push(el().w_full().h(1.0).my(4.0).fill(quiet_line(l)));
    items.push(context_item(
        l,
        "history-ctx-remove",
        "Remove from history",
        &icons::TRASH,
        true,
        move |s, tx| {
            s.history_ui.context = None;
            if remove_urls.len() > 1 {
                s.history_ui.modal = Some(HistoryModal::ConfirmRemove { urls: remove_urls.clone() });
            } else {
                s.remove_history_urls(remove_urls.clone());
            }
            tx.animated();
        },
    ));

    let sh = popover_shadow(l);
    let card = col()
        .key("history-context-menu")
        .role("menu")
        .w(menu_w)
        .padding(5.0)
        .radius(12.0)
        .fill(l.surface)
        .border(1.0, control_border(l))
        .shadow(sh.0, sh.1, sh.2)
        .transition(Transition::none())
        .children(items)
        .pin(Some(left), Some(top), None, None);

    el().key("history-context-backdrop")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.history_ui.context = None;
            tx.animated();
        })
        .child(card)
}

fn context_item(
    l: &Look,
    key: &'static str,
    label: &str,
    glyph: &'static rune::Icon,
    danger: bool,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let hover_bg = if danger { danger_hover_bg(l) } else { l.wash(0.07) };
    let hover_ink = if danger { danger_hover_ink(l) } else { l.ink };
    row()
        .key(key)
        .role("menuitem")
        .label(label.to_string())
        .focusable(true)
        .press_on_return()
        .w_full()
        .h(32.0)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(7.0)
        .hover_group()
        .hover_fill(hover_bg)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(icon(glyph, 14.5).color(muted_ink(l)).group_color(hover_ink))
        .child(text(label.to_string()).font(l.font(12.0, 450.0)).color(l.ink).group_color(hover_ink))
}

fn modal_layer(s: &State, l: &Look, modal: &HistoryModal, now: u64, today: LocalDate, card_w: f32, card_h: f32) -> El {
    let dialog_w = 330.0f32.min((card_w - 16.0).max(180.0));
    let short_modal = card_h < 320.0;
    let max_dialog_h = (card_h - 12.0).max(120.0);
    let dialog_pad = if short_modal { 10.0 } else if card_w < 300.0 { 14.0 } else { 18.0 };
    let sh = if l.dark {
        (14.0, 44.0, Color::BLACK.alpha(0.60))
    } else {
        (14.0, 44.0, color("#172331").alpha(0.16))
    };

    let content = match modal {
        HistoryModal::KeepInSpace { entries } => keep_in_space_dialog(s, l, entries, short_modal, max_dialog_h),
        HistoryModal::NewSpace { entries, name, error } => new_space_dialog(l, entries, name, error.as_deref(), short_modal),
        HistoryModal::ConfirmRemove { urls } => confirm_remove_dialog(l, urls, short_modal),
        HistoryModal::ClearHistory { range, range_open } => clear_history_dialog(s, l, *range, *range_open, now, today, short_modal, dialog_w),
    };

    let card = col()
        .key("history-modal")
        .role("dialog")
        .w(dialog_w)
        .max_h(max_dialog_h)
        .padding(dialog_pad)
        .radius(15.0)
        .fill(l.surface)
        .border(1.0, control_border(l))
        .shadow(sh.0, sh.1, sh.2)
        .transition(Transition::none())
        // Absorb clicks on the dialog surface so they don't hit the backdrop closer.
        .on_press(|_s: &mut State| {})
        .child(content);

    let scrim = if l.dark { color("#050408").alpha(0.50) } else { color("#172331").alpha(0.15) };
    row()
        .key("history-modal-backdrop")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .fill(scrim)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.history_ui.modal = None;
            tx.animated();
        })
        .child(card)
}

fn keep_in_space_dialog(s: &State, l: &Look, entries: &[(String, String)], short_modal: bool, max_dialog_h: f32) -> El {
    let title = if entries.len() == 1 {
        "Keep page in Space".to_string()
    } else {
        format!("Keep {} pages in Space", entries.len())
    };
    let row_h = if short_modal { 28.0 } else { 36.0 };
    let spaces = s.history_keep_spaces();
    let mut list = col().w_full().gap(2.0);
    for sp_id in spaces {
        let Some(sp) = s.b.space(sp_id) else { continue };
        let dot_c = if sp.private { crate::private::mark(l) } else { l.space_of(sp) };
        let all_kept = !entries.is_empty() && entries.iter().all(|(u, _)| s.b.has_kept_url(sp_id, u));
        let batch = entries.to_vec();
        let mut r = row()
            .key(format!("history-keep-space-{}", sp_id.0))
            .role("button")
            .label(sp.name.clone())
            .focusable(true)
            .press_on_return()
            .w_full()
            .h(row_h)
            .px(9.0)
            .gap(10.0)
            .center_y()
            .radius(7.0)
            .hover_fill(l.wash(0.06))
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                s.keep_history_entries(&batch, sp_id, None, None);
                tx.animated();
            })
            .child(
                el().size(11.0, 11.0)
                    .radius(5.5)
                    .fill(dot_c)
                    .border(1.0, l.ink.alpha(0.12))
                    .shrink_by(0.0),
            )
            .child(text(sp.name.clone()).font(l.font(if short_modal { 12.5 } else { 13.0 }, 480.0)).color(l.ink).truncate().grow(1.0));
        if all_kept {
            r = r.child(text("Kept").font(l.font(11.5, 450.0)).color(muted_ink(l)).shrink_by(0.0));
        }
        list = list.child(r);
    }

    if !s.b.in_private() {
        let batch = entries.to_vec();
        list = list.child(
            row()
                .key("history-keep-new-space")
                .role("button")
                .label("New Space…")
                .focusable(true)
                .press_on_return()
                .w_full()
                .h(row_h)
                .px(9.0)
                .gap(10.0)
                .center_y()
                .radius(7.0)
                .hover_fill(l.wash(0.06))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    let mut name = TextEdit::new("");
                    name.focused = true;
                    s.history_ui.modal = Some(HistoryModal::NewSpace {
                        entries: batch.clone(),
                        name,
                        error: None,
                    });
                    tx.focus_when_shown("history-new-space-input", false);
                    tx.animated();
                })
                .child(icon(&icons::PLUS, 14.0).color(muted_ink(l)))
                .child(text("New Space…").font(l.font(if short_modal { 12.5 } else { 13.0 }, 480.0)).color(l.ink)),
        );
    }

    if short_modal {
        list = list
            .min_h(0.0)
            .max_h((max_dialog_h - 86.0).max(56.0))
            .shrink_by(1.0)
            .scroll(ScrollSpec::default());
    }

    col()
        .w_full()
        .gap(if short_modal { 6.0 } else { 10.0 })
        .child(text(title).font(l.font(if short_modal { 13.5 } else { 15.0 }, 620.0)).color(l.ink).shrink_by(0.0))
        .child(list)
        .child(
            row()
                .w_full()
                .pt(if short_modal { 2.0 } else { 4.0 })
                .shrink_by(0.0)
                .child(spacer())
                .child(modal_cancel_btn(l, short_modal)),
        )
}

fn new_space_dialog(l: &Look, entries: &[(String, String)], name: &TextEdit, error: Option<&str>, short_modal: bool) -> El {
    let batch_submit = entries.to_vec();
    let batch_btn = entries.to_vec();
    let solid_bg = if l.dark { l.accent } else { color("#222222") };
    let solid_hover = if l.dark { l.accent.alpha(0.88) } else { color("#444444") };
    let solid_fg = if l.dark { color("#12101A") } else { Color::WHITE };
    let btn_h = if short_modal { 28.0 } else { 32.0 };

    let input_box = row()
        .w_full()
        .h(if short_modal { 30.0 } else { 34.0 })
        .px(10.0)
        .center_y()
        .radius(7.0)
        .fill(l.surface)
        .border(1.0, if error.is_some() { danger_hover_ink(l) } else { control_border(l) })
        .child(
            text_input(name, l.font(13.0, 450.0))
                .key("history-new-space-input")
                .autofocus()
                .single_line()
                .label("Space name")
                .placeholder("Space name", muted_ink(l))
                .color(l.ink)
                .caret(l.accent, l.accent.alpha(0.3))
                .grow(1.0)
                .min_w(0.0)
                .h(if short_modal { 24.0 } else { 28.0 })
                .align_y(rune::Align::Center)
                .on_edit(|s: &mut State| match &mut s.history_ui.modal {
                    Some(HistoryModal::NewSpace { name, .. }) => name,
                    _ => &mut s.history_ui.search,
                })
                .on_input_change(|s: &mut State, tx| {
                    if let Some(HistoryModal::NewSpace { name, error, .. }) = &mut s.history_ui.modal {
                        if name.text.chars().count() > 24 {
                            let clipped: String = name.text.chars().take(24).collect();
                            let len = clipped.len();
                            *name = TextEdit::new(&clipped);
                            name.set_selection(len, len);
                            name.focused = true;
                        }
                        *error = None;
                    }
                    tx.instant();
                })
                .on_input_key(move |s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                    Key::Enter => {
                        let typed = match &s.history_ui.modal {
                            Some(HistoryModal::NewSpace { name, .. }) => name.text.clone(),
                            _ => String::new(),
                        };
                        s.create_space_and_keep_history(&typed, &batch_submit);
                        tx.animated();
                        true
                    }
                    Key::Escape => {
                        s.history_ui.modal = None;
                        tx.animated();
                        true
                    }
                    _ => false,
                }),
        );

    let mut c = col()
        .w_full()
        .gap(if short_modal { 6.0 } else { 10.0 })
        .child(text("New Space").font(l.font(if short_modal { 13.5 } else { 15.0 }, 620.0)).color(l.ink))
        .child(input_box);
    if let Some(err) = error {
        c = c.child(text(err.to_string()).font(l.font(11.5, 450.0)).color(danger_hover_ink(l)));
    }
    c.child(
        row()
            .w_full()
            .pt(if short_modal { 2.0 } else { 4.0 })
            .gap(6.0)
            .child(spacer())
            .child(modal_cancel_btn(l, short_modal))
            .child(
                row()
                    .key("history-new-space-submit")
                    .role("button")
                    .label("Create and keep")
                    .focusable(true)
                    .press_on_return()
                    .h(btn_h)
                    .px(12.0)
                    .center()
                    .radius(7.0)
                    .fill(solid_bg)
                    .hover_fill(solid_hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        let typed = match &s.history_ui.modal {
                            Some(HistoryModal::NewSpace { name, .. }) => name.text.clone(),
                            _ => String::new(),
                        };
                        s.create_space_and_keep_history(&typed, &batch_btn);
                        tx.animated();
                    })
                    .child(text("Create and keep").font(l.font(12.0, 550.0)).color(solid_fg)),
            ),
    )
}

fn confirm_remove_dialog(l: &Look, urls: &[String], short_modal: bool) -> El {
    let n = urls.len();
    let heading = if n == 1 { "Remove 1 page?".to_string() } else { format!("Remove {n} pages?") };
    let to_remove = urls.to_vec();
    let btn_h = if short_modal { 28.0 } else { 32.0 };
    col()
        .w_full()
        .gap(if short_modal { 8.0 } else { 12.0 })
        .child(text(heading).font(l.font(if short_modal { 13.5 } else { 15.0 }, 620.0)).color(l.ink))
        .child(
            text("Kept links stay in their Spaces.")
                .font(l.font(12.0, 420.0))
                .color(muted_ink(l))
                .wrap(),
        )
        .child(
            row()
                .w_full()
                .pt(if short_modal { 2.0 } else { 4.0 })
                .gap(6.0)
                .child(spacer())
                .child(modal_cancel_btn(l, short_modal))
                .child(
                    row()
                        .key("history-confirm-remove")
                        .role("button")
                        .label("Remove")
                        .focusable(true)
                        .press_on_return()
                        .h(btn_h)
                        .px(12.0)
                        .center()
                        .radius(7.0)
                        .fill(danger_solid_bg(l))
                        .hover_fill(danger_solid_bg(l).alpha(0.88))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                            s.remove_history_urls(to_remove.clone());
                            tx.animated();
                        })
                        .child(text("Remove").font(l.font(12.0, 550.0)).color(Color::WHITE)),
                ),
        )
}

#[allow(clippy::too_many_arguments)]
fn clear_history_dialog(
    s: &State,
    l: &Look,
    range: ClearRange,
    range_open: bool,
    now: u64,
    today: LocalDate,
    short_modal: bool,
    dialog_w: f32,
) -> El {
    let fixed = s.history_ui.fixed_clock;
    let targets = clear_urls(&s.history, range, now, today, |ts| resolve_timestamp(ts, fixed));
    let count = targets.len();
    let noun = if count == 1 { "1 page".to_string() } else { format!("{count} pages") };
    // From a private Space the list is regular browsing's: say which history goes, and that
    // there are no private visits to clear.
    let summary = if s.b.in_private() {
        format!(
            "Remove {noun} of regular browsing history across all websites, regardless of filters? Private visits aren’t saved. Kept links stay in their Spaces."
        )
    } else {
        format!("Remove {noun} across all websites, regardless of filters? Kept links stay in their Spaces.")
    };
    let btn_h = if short_modal { 28.0 } else { 32.0 };

    let trigger = row()
        .key("history-clear-range-btn")
        .role("button")
        .label("Clear range")
        .expanded(range_open)
        .focusable(true)
        .press_on_return()
        .w_full()
        .h(if short_modal { 28.0 } else { 34.0 })
        .px(10.0)
        .center_y()
        .radius(7.0)
        .fill(l.surface)
        .border(1.0, control_border(l))
        .hover_fill(l.wash(0.05))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            if let Some(HistoryModal::ClearHistory { range_open, .. }) = &mut s.history_ui.modal {
                *range_open = !*range_open;
            }
            tx.animated();
        })
        .child(text(range.label()).font(l.font(if short_modal { 12.0 } else { 12.5 }, 480.0)).color(l.ink).grow(1.0))
        .child(icon(&icons::CHEVRON_DOWN, 13.0).color(muted_ink(l)));

    let mut selector = col().w_full().gap(if short_modal { 3.0 } else { 4.0 }).child(trigger);
    if range_open {
        let make_opt = |opt: ClearRange, h: f32| {
            let sel = opt == range;
            dropdown_item_h(
                l,
                format!("history-clear-opt-{}", opt.label()),
                opt.label(),
                sel,
                h,
                move |s, tx| {
                    s.history_ui.modal = Some(HistoryModal::ClearHistory {
                        range: opt,
                        range_open: false,
                    });
                    tx.animated();
                },
            )
        };
        if short_modal && dialog_w >= 260.0 {
            // In short stacked split panes (~228pt tall), lay out the four time ranges in a 2×2
            // grid so all options, the summary, and Cancel/Clear history remain visible together.
            let r1 = row()
                .w_full()
                .gap(2.0)
                .child(make_opt(ClearRange::ALL[0], 24.0).grow(1.0).min_w(0.0))
                .child(make_opt(ClearRange::ALL[1], 24.0).grow(1.0).min_w(0.0));
            let r2 = row()
                .w_full()
                .gap(2.0)
                .child(make_opt(ClearRange::ALL[2], 24.0).grow(1.0).min_w(0.0))
                .child(make_opt(ClearRange::ALL[3], 24.0).grow(1.0).min_w(0.0));
            selector = selector.child(
                col()
                    .key("history-clear-range-list")
                    .w_full()
                    .padding(3.0)
                    .gap(2.0)
                    .radius(9.0)
                    .fill(l.surface)
                    .border(1.0, control_border(l))
                    .child(r1)
                    .child(r2),
            );
        } else {
            let opt_h = if short_modal { 22.0 } else { 29.0 };
            let mut opts = Vec::with_capacity(ClearRange::ALL.len());
            for opt in ClearRange::ALL {
                opts.push(make_opt(opt, opt_h));
            }
            let mut list_box = col()
                .key("history-clear-range-list")
                .w_full()
                .padding(4.0)
                .radius(9.0)
                .fill(l.surface)
                .border(1.0, control_border(l))
                .children(opts);
            if short_modal {
                list_box = list_box.max_h(64.0).scroll(ScrollSpec::default());
            }
            selector = selector.child(list_box);
        }
    }

    let enabled = count > 0;
    let confirm_btn = {
        let b = row()
            .key("history-clear-confirm")
            .role("button")
            .label("Clear history")
            .focusable(enabled)
            .press_on_return()
            .h(btn_h)
            .px(12.0)
            .center()
            .radius(7.0)
            .fill(if enabled { danger_solid_bg(l) } else { danger_solid_bg(l).alpha(0.35) })
            .child(
                text("Clear history")
                    .font(l.font(12.0, 550.0))
                    .color(if enabled { Color::WHITE } else { Color::WHITE.alpha(0.7) }),
            );
        if enabled {
            b.hover_fill(danger_solid_bg(l).alpha(0.88))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    s.remove_history_urls(targets.clone());
                    tx.animated();
                })
        } else {
            b
        }
    };

    col()
        .w_full()
        .gap(if short_modal { 6.0 } else { 12.0 })
        .child(text("Clear history").font(l.font(if short_modal { 13.5 } else { 15.0 }, 620.0)).color(l.ink).shrink_by(0.0))
        .child(selector)
        .child(
            text(summary)
                .key("history-clear-summary")
                .font(l.font(if short_modal { 11.5 } else { 12.0 }, 420.0))
                .color(muted_ink(l))
                .wrap(),
        )
        .child(
            row()
                .w_full()
                .pt(if short_modal { 2.0 } else { 4.0 })
                .gap(6.0)
                .shrink_by(0.0)
                .child(spacer())
                .child(modal_cancel_btn(l, short_modal))
                .child(confirm_btn),
        )
}

fn modal_cancel_btn(l: &Look, short_modal: bool) -> El {
    row()
        .key("history-modal-cancel")
        .role("button")
        .label("Cancel")
        .focusable(true)
        .press_on_return()
        .h(if short_modal { 28.0 } else { 32.0 })
        .px(11.0)
        .center()
        .radius(7.0)
        .hover_fill(l.wash(0.07))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.history_ui.modal = None;
            tx.animated();
        })
        .child(text("Cancel").font(l.font(12.0, 500.0)).color(l.ink))
}

/// Seeds the exact reference Timeline dataset (from `target/history-review/integrated.html`)
/// into a headless tooling scene ONLY. Never called in normal runtime.
pub fn seed_demo_scene(s: &mut State) {
    // Fixed deterministic clock: 2026-12-13 16:00:00 UTC (offset 0), matching integrated.html.
    let epoch = |day_offset: i64, hh: u8, mm: u8| -> u64 {
        let d = LocalDate::new(2026, 12, 13).unwrap().sub_days(day_offset);
        (d.days_since_epoch() * 86_400 + hh as i64 * 3600 + mm as i64 * 60) as u64
    };
    let now = epoch(0, 16, 0);
    s.history_ui.fixed_clock = Some((now, 0));
    s.history_ui.from = TextEdit::new("2026-12-06");
    s.history_ui.to = TextEdit::new("2026-12-13");

    let rows: [(&str, &str, u8, u8, u32, i64); 18] = [
        ("https://fieldwork.press/the-dolomites-fieldwork", "The Dolomites — Fieldwork", 15, 42, 3, 0),
        ("https://sbb.ch/zurich-hb-to-bolzano", "Zürich HB to Bolzano", 15, 35, 5, 0),
        ("https://komoot.com/lago-di-braies-loop", "Lago di Braies loop", 15, 28, 2, 0),
        ("https://notion.so/trip-notes-december", "Trip notes · December", 15, 9, 12, 0),
        ("https://figma.com/air-component-library", "Air · Component library", 10, 24, 17, 0),
        ("https://developer.apple.com/human-interface-guidelines", "Human Interface Guidelines", 10, 10, 8, 0),
        ("https://fonts.google.com/inter-google-fonts", "Inter — Google Fonts", 9, 55, 4, 0),
        ("https://forestis.it/forestis-rooms-and-suites", "Forestis — Rooms and suites", 18, 54, 3, 1),
        ("https://schgaguler.com/hotel-schgaguler", "Hotel Schgaguler", 18, 43, 2, 1),
        ("https://sbb.ch/train-timetable-to-brixen", "Train timetable to Brixen", 18, 24, 7, 1),
        ("https://github.com/lointain-issues", "Lointain · Issues", 11, 16, 21, 1),
        ("https://notion.so/spatial-browsing-notes", "Spatial browsing notes", 11, 3, 5, 1),
        ("https://are.na/sidebar-patterns", "Sidebar patterns", 10, 52, 2, 1),
        ("https://komoot.com/tre-cime-di-lavaredo", "Tre Cime di Lavaredo", 13, 5, 4, 3),
        ("https://komoot.com/alta-via-1", "Alta Via 1", 12, 48, 6, 3),
        ("https://fieldwork.press/a-guide-to-the-alps", "A guide to the Alps", 12, 23, 1, 3),
        ("https://are.na/designing-for-focus", "Designing for focus", 17, 11, 2, 8),
        ("https://fonts.google.com/typography-on-the-web", "Typography on the web", 17, 3, 3, 8),
    ];
    s.history = rows
        .into_iter()
        .map(|(u, t, hh, mm, visits, d)| lointain_core::commands::HistoryEntry {
            url: u.into(),
            title: t.into(),
            visits,
            last: epoch(d, hh, mm),
        })
        .collect();
}
