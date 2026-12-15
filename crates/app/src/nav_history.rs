//! Native hover-driven Back/Forward tab history popover (approved `target/navigation-review/jump.html`).
//!
//! - Hover an enabled Back or Forward arrow for `350ms` to open its anchored `275pt` compact list
//!   of that tab's real Chromium navigation stack (`Page.getNavigationHistory`), nearest first.
//! - Switch between Back and Forward arrows in `140ms` while open; `190ms` leave grace cancelled
//!   on list entry or arrow re-entry.
//! - Ordinary click always navigates exactly one page immediately even if the list is visible,
//!   cancelling all timers with no stray menu. No press-and-hold or right-click trigger.
//! - Selecting an entry jumps directly in the same tab (`Page.navigateToHistoryEntry`), preserving
//!   both back and forward history without opening new tabs or simulating repeated clicks.
//! - Never reads global history (`State::history`) or leaks private entries/favicons outside source.
//! - Renders in a non-activating floating overlay window above CEF in live runs (and inline in
//!   headless runs), working with left/right sidebar, focused strip, peek, split, and short windows.

use std::cell::Cell;
use std::collections::HashMap;
use std::time::Duration;

use lointain_core::TabId;
use lointain_core::commands::Action;
use lointain_core::url;
use lointain_engine::seam::Host;
use lointain_engine::{Command, NavHistoryEntry};
use rune::{Color, Cursor, El, Key, KeyEvent, Pixels, ScrollSpec, Transition, Tx, col, el, row, text};

use crate::look::{Edges, Look, color};
use crate::state::State;

/// Hover delay before opening the Back/Forward history list (`350ms`).
pub const OPEN_DELAY_SECS: f64 = 0.35;
/// Hover delay when switching from one open arrow direction to the other (`140ms`).
pub const SWITCH_DELAY_SECS: f64 = 0.14;
/// Grace period after pointer leaves the arrow or list before dismissing (`190ms`).
pub const LEAVE_GRACE_SECS: f64 = 0.19;

/// Exact popover geometry matching approved `jump.html`.
pub const PANEL_WIDTH: f32 = 275.0;
pub const PANEL_PAD: f32 = 6.0;
pub const PANEL_RADIUS: f32 = 13.0;
pub const ROW_HEIGHT: f32 = 46.0;
pub const ROW_RADIUS: f32 = 8.0;
pub const CAPTION_HEIGHT: f32 = 22.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavDirection {
    Back,
    Forward,
}

impl NavDirection {
    pub fn idx(self) -> usize {
        match self {
            NavDirection::Back => 0,
            NavDirection::Forward => 1,
        }
    }

    pub fn caption(self) -> &'static str {
        match self {
            NavDirection::Back => "BACK",
            NavDirection::Forward => "FORWARD",
        }
    }

    pub fn menu_label(self) -> &'static str {
        match self {
            NavDirection::Back => "Back history",
            NavDirection::Forward => "Forward history",
        }
    }

    pub fn button_key(self, strip: bool) -> &'static str {
        match (self, strip) {
            (NavDirection::Back, false) => "nav-back",
            (NavDirection::Forward, false) => "nav-forward",
            (NavDirection::Back, true) => "strip-back",
            (NavDirection::Forward, true) => "strip-forward",
        }
    }

    pub fn action(self) -> Action {
        match self {
            NavDirection::Back => Action::Back,
            NavDirection::Forward => Action::Forward,
        }
    }
}

/// One resolved row in the Back or Forward history popover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavItem {
    pub entry_id: i32,
    pub url: String,
    pub title: String,
    pub host: String,
    pub monogram: String,
    pub badge_hex: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PendingOpen {
    pub tab: TabId,
    pub dir: NavDirection,
    pub anchor: [f32; 4],
    pub strip: bool,
    pub due_at: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OpenNavMenu {
    pub tab: TabId,
    pub dir: NavDirection,
    pub req: u64,
    pub anchor: [f32; 4],
    pub strip: bool,
    pub items: Vec<NavItem>,
    pub loading: bool,
    pub selected: Option<usize>,
    pub keyboard_driven: bool,
    pub popover_hovered: bool,
    pub arrow_hovered: Option<NavDirection>,
}

/// All transient state for the Back/Forward history popover.
pub struct NavHistoryState {
    pub open: Option<OpenNavMenu>,
    pub pending_open: Option<PendingOpen>,
    pub leave_due: Option<f64>,
    pub next_req: u64,
    /// Last measured layout rects `[x, y, w, h]` for `[Back, Forward]` in the active chrome.
    pub button_rects: [Option<[f32; 4]>; 2],
    /// Last `Host::NavHistoryOpen` sent to the engine (avoids idle host calls).
    pub host_open: bool,
    /// Live floating overlay window above CEF (`None` in headless mode).
    pub overlay_window: Option<rune::WindowHandle>,
    pub overlay_excluded: bool,
    pub overlay_rect: Option<[f64; 4]>,
    pub overlay_attached: bool,
    /// Strictly per-tab in-memory favicon cache for private tabs (never shared or persisted).
    pub private_host_icons: HashMap<(TabId, String), Pixels>,
    /// Last observed main window size `(w, h)` in points (for overlay clamping).
    pub win_size: Cell<(f32, f32)>,
    /// Ignores a synthetic `hover(true)` right after toggling the sidebar when the collapsed strip
    /// appears directly under the stationary cursor that just clicked "Hide sidebar".
    pub suppress_until_leave: bool,
}

impl Default for NavHistoryState {
    fn default() -> Self {
        Self {
            open: None,
            pending_open: None,
            leave_due: None,
            next_req: 0,
            button_rects: [None, None],
            host_open: false,
            overlay_window: None,
            overlay_excluded: false,
            overlay_rect: None,
            overlay_attached: false,
            private_host_icons: HashMap::new(),
            win_size: Cell::new(crate::WINDOW),
            suppress_until_leave: false,
        }
    }
}

impl NavHistoryState {
    /// True when the popover is open AND has loaded entries to display.
    pub fn is_visible(&self) -> bool {
        self.open.as_ref().is_some_and(|m| !m.loading && !m.items.is_empty())
    }

    /// True when a popover is open (visible or awaiting Chromium's stack response).
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// True when the popover is visibly expanded for `dir` on `tab`.
    pub fn is_expanded_for(&self, tab: Option<TabId>, dir: NavDirection) -> bool {
        self.open
            .as_ref()
            .is_some_and(|m| Some(m.tab) == tab && m.dir == dir && !m.loading && !m.items.is_empty())
    }

    /// Clears all timers and closes any open menu. Returns `true` if anything was open or pending.
    pub fn clear(&mut self) -> bool {
        let had = self.open.is_some() || self.pending_open.is_some() || self.leave_due.is_some();
        self.open = None;
        self.pending_open = None;
        self.leave_due = None;
        had
    }

    pub fn forget_tab(&mut self, tab: TabId) {
        self.private_host_icons.retain(|(t, _), _| *t != tab);
        if self.open.as_ref().is_some_and(|m| m.tab == tab) {
            self.open = None;
            self.leave_due = None;
        }
        if self.pending_open.as_ref().is_some_and(|p| p.tab == tab) {
            self.pending_open = None;
        }
    }

    pub fn clear_private_icons(&mut self) {
        self.private_host_icons.clear();
    }

    pub fn record_private_icon(&mut self, tab: TabId, host: String, px: Pixels) {
        self.private_host_icons.insert((tab, host), px);
    }

    /// Seeds a deterministic open Back/Forward menu for headless scenes and tests.
    pub fn seed_open(&mut self, tab: TabId, dir: NavDirection, anchor: [f32; 4], strip: bool, entries: Vec<NavHistoryEntry>, current_index: usize) {
        self.next_req = self.next_req.wrapping_add(1);
        let items = extract_direction_entries(dir, current_index, &entries);
        self.pending_open = None;
        self.leave_due = None;
        self.open = Some(OpenNavMenu {
            tab,
            dir,
            req: self.next_req,
            anchor,
            strip,
            items,
            loading: false,
            selected: None,
            keyboard_driven: false,
            popover_hovered: false,
            arrow_hovered: Some(dir),
        });
    }
}

/// Curated WCAG-AA high-contrast badge colours (>= 4.5:1 with pure white text) matching `jump.html`.
const BADGE_PALETTE: &[&str] = &[
    "#376489",
    "#397264",
    "#A04C36",
    "#494949",
    "#202625",
    "#5B4D8A",
    "#2F6F73",
    "#8E5921",
];

fn badge_color_for(seed: &str) -> &'static str {
    let mut h: u32 = 2166136261;
    for b in seed.as_bytes() {
        h ^= u32::from(*b);
        h = h.wrapping_mul(16777619);
    }
    BADGE_PALETTE[(h as usize) % BADGE_PALETTE.len()]
}

/// Extracts a clean display host for a navigation entry URL.
pub fn display_host(raw: &str) -> String {
    if let Some(h) = url::host(raw) {
        return h.strip_prefix("www.").unwrap_or(&h).to_string();
    }
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("file://") {
        let name = rest.rsplit('/').find(|s| !s.is_empty()).unwrap_or("Local file");
        return name.to_string();
    }
    if let Some(rest) = trimmed.strip_prefix("lointain://") {
        return format!("lointain://{}", rest.trim_matches('/'));
    }
    trimmed.to_string()
}

fn monogram_for(host: &str, title: &str) -> String {
    let source = if !host.is_empty() { host } else { title };
    source
        .chars()
        .find(|c| c.is_ascii_alphanumeric())
        .or_else(|| source.chars().find(|c| c.is_alphanumeric()))
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "•".into())
}

/// Extracts the entries in `dir` from Chromium's per-tab navigation stack, nearest first.
pub fn extract_direction_entries(dir: NavDirection, current_index: usize, entries: &[NavHistoryEntry]) -> Vec<NavItem> {
    if entries.is_empty() {
        return Vec::new();
    }
    let cur = current_index.min(entries.len() - 1);
    let ordered: Vec<&NavHistoryEntry> = match dir {
        NavDirection::Back => entries[..cur].iter().rev().collect(),
        NavDirection::Forward => {
            if cur + 1 < entries.len() {
                entries[cur + 1..].iter().collect()
            } else {
                Vec::new()
            }
        }
    };
    ordered
        .into_iter()
        .map(|e| {
            let host = display_host(&e.url);
            let title = {
                let t = e.title.trim();
                if !t.is_empty() {
                    t.to_string()
                } else if !host.is_empty() {
                    host.clone()
                } else {
                    e.url.clone()
                }
            };
            let monogram = monogram_for(&host, &title);
            let badge_hex = badge_color_for(if !host.is_empty() { &host } else { &title });
            NavItem {
                entry_id: e.id,
                url: e.url.clone(),
                title,
                host,
                monogram,
                badge_hex,
            }
        })
        .collect()
}

/// Computes the anchored popover rect `[x, y, w, h]` in browser-window top-left content points.
/// Works with sidebar on left/right, focused strip, peek, split, and short windows (`720×480`).
pub fn compute_panel_rect(anchor: [f32; 4], item_count: usize, win_size: (f32, f32)) -> [f32; 4] {
    let (win_w, win_h) = (win_size.0.max(320.0), win_size.1.max(240.0));
    let w = PANEL_WIDTH.min((win_w - 16.0).max(200.0));
    let raw_x = if anchor[2] > 0.0 { anchor[0] - 6.0 } else { 8.0 };
    let x = raw_x.clamp(8.0, (win_w - w - 8.0).max(8.0));
    let top = if anchor[3] > 0.0 {
        (anchor[1] + anchor[3] + 3.0).max(36.0)
    } else {
        38.0
    };
    let rows = item_count.max(1) as f32;
    let natural_h = PANEL_PAD * 2.0 + CAPTION_HEIGHT + rows * ROW_HEIGHT;
    let max_h = (win_h - top - 8.0).clamp(PANEL_PAD * 2.0 + CAPTION_HEIGHT + ROW_HEIGHT, 420.0);
    let h = natural_h.min(max_h);
    [x.round(), top.round(), w.round(), h.round()]
}

fn can_navigate(s: &State, tab: TabId, dir: NavDirection) -> bool {
    if s.is_native_tab(tab) || s.is_recovery_tab(tab) {
        return false;
    }
    let nav = s.nav.get(&tab).copied().unwrap_or_default();
    match dir {
        NavDirection::Back => nav.back,
        NavDirection::Forward => nav.forward,
    }
}

fn fallback_anchor(s: &State, dir: NavDirection, strip: bool) -> [f32; 4] {
    if let Some(r) = s.nav_history.button_rects[dir.idx()]
        && r[2] > 0.0
    {
        return r;
    }
    let x = if strip {
        match dir {
            NavDirection::Back => 105.0,
            NavDirection::Forward => 134.0,
        }
    } else if crate::view::sidebar_on_right(s) {
        let win_w = s.nav_history.win_size.get().0;
        match dir {
            NavDirection::Back => win_w - 94.0,
            NavDirection::Forward => win_w - 64.0,
        }
    } else {
        match dir {
            NavDirection::Back => 162.0,
            NavDirection::Forward => 192.0,
        }
    };
    [x, 5.0, 28.0, 28.0]
}

impl State {
    /// Syncs `Host::NavHistoryOpen` only on open/close transitions (zero idle host calls).
    pub fn sync_nav_history_host(&mut self) {
        let open = self.nav_history.is_visible();
        if open != self.nav_history.host_open {
            self.nav_history.host_open = open;
            self.engine.host(Host::NavHistoryOpen(open));
        }
    }

    /// Closes the Back/Forward history popover and cancels all armed timers.
    pub fn close_nav_history(&mut self) -> bool {
        let changed = self.nav_history.clear();
        self.sync_nav_history_host();
        changed
    }

    /// Applies Chromium's `Event::NavHistory` response with strict stale guards.
    pub fn on_nav_history_event(&mut self, tab: u64, req: u64, current_index: usize, entries: Vec<NavHistoryEntry>) -> bool {
        let id = TabId(tab);
        let Some((open_tab, open_req, open_dir)) = self.nav_history.open.as_ref().map(|m| (m.tab, m.req, m.dir)) else {
            return false;
        };
        if open_tab != id || open_req != req {
            return false;
        }
        if self.b.current().active != Some(id) || self.is_native_tab(id) || self.is_recovery_tab(id) {
            self.close_nav_history();
            return true;
        }
        let items = extract_direction_entries(open_dir, current_index, &entries);
        if items.is_empty() {
            self.close_nav_history();
            return true;
        }
        if let Some(open) = &mut self.nav_history.open {
            open.items = items;
            open.loading = false;
            if open.keyboard_driven {
                open.selected = Some(0);
            }
        }
        self.sync_nav_history_host();
        true
    }
}

/// Requests Chromium's true per-tab navigation stack and opens the menu for `dir`.
pub fn open(s: &mut State, dir: NavDirection, anchor: [f32; 4], strip: bool, keyboard_driven: bool, tx: &mut Tx) {
    let Some(tab) = s.b.current().active else {
        s.close_nav_history();
        return;
    };
    if s.drag.is_some() || s.divider_held || s.bar.open || !can_navigate(s, tab, dir) {
        s.close_nav_history();
        return;
    }

    // Dismiss competing transient popovers so overlays never stack.
    s.dismiss_tab_menu_quiet();
    s.close_appearance();
    s.close_site_info();
    s.close_zoom_popover();
    s.private_info_open = false;
    s.hover_preview.dismiss_hard();

    s.nav_history.pending_open = None;
    s.nav_history.leave_due = None;
    s.nav_history.next_req = s.nav_history.next_req.wrapping_add(1);
    let req = s.nav_history.next_req;

    s.nav_history.open = Some(OpenNavMenu {
        tab,
        dir,
        req,
        anchor,
        strip,
        items: Vec::new(),
        loading: true,
        selected: if keyboard_driven { Some(0) } else { None },
        keyboard_driven,
        popover_hovered: false,
        arrow_hovered: if keyboard_driven { None } else { Some(dir) },
    });
    s.engine.send(Command::NavHistory { tab: tab.0, req });
    s.sync_nav_history_host();
    tx.animated();
}

/// Hover transition on a Back or Forward arrow button.
pub fn on_arrow_hover(s: &mut State, dir: NavDirection, inside: bool, enabled: bool, strip: bool, tx: &mut Tx) {
    if !inside {
        s.nav_history.suppress_until_leave = false;
        if let Some(p) = &s.nav_history.pending_open
            && p.dir == dir
        {
            s.nav_history.pending_open = None;
        }
        if let Some(m) = &mut s.nav_history.open {
            if m.arrow_hovered == Some(dir) {
                m.arrow_hovered = None;
            }
            if !m.popover_hovered && m.arrow_hovered.is_none() {
                s.nav_history.leave_due = Some(tx.clock() + LEAVE_GRACE_SECS);
                tx.wake_after(Duration::from_secs_f64(LEAVE_GRACE_SECS));
            }
        }
        return;
    }

    if s.nav_history.suppress_until_leave || s.sidebar_anim.is_some() {
        return;
    }

    // Pointer entered arrow: cancel any pending leave grace immediately.
    s.nav_history.leave_due = None;
    if !enabled || s.drag.is_some() || s.divider_held || s.bar.open {
        s.close_nav_history();
        return;
    }
    let Some(tab) = s.b.current().active else {
        s.close_nav_history();
        return;
    };
    if !can_navigate(s, tab, dir) {
        s.close_nav_history();
        return;
    }

    // Already open for this same direction on this tab: keep it open and cancel any pending switch.
    if let Some(m) = &mut s.nav_history.open
        && m.tab == tab
        && m.dir == dir
    {
        m.arrow_hovered = Some(dir);
        s.nav_history.pending_open = None;
        return;
    }

    let delay = if s.nav_history.is_visible() { SWITCH_DELAY_SECS } else { OPEN_DELAY_SECS };
    let anchor = fallback_anchor(s, dir, strip);
    s.nav_history.pending_open = Some(PendingOpen {
        tab,
        dir,
        anchor,
        strip,
        due_at: tx.clock() + delay,
    });
    tx.wake_after(Duration::from_secs_f64(delay));
}

/// Ordinary click on a Back or Forward arrow: always navigates exactly one page immediately
/// even if the history list is visible, cancelling all timers so no stray menu appears.
pub fn on_arrow_click(s: &mut State, dir: NavDirection, tx: &mut Tx) {
    s.nav_history.suppress_until_leave = false;
    s.close_nav_history();
    s.run(dir.action(), tx);
}

/// Keyboard handler attached directly to a focused Back or Forward arrow (`ArrowDown` opens).
/// When the history popover is already open, delegates menu keys (`ArrowDown`, `ArrowUp`, `Enter`,
/// `Space`, `Escape`) to [`on_key`] so `.press_on_return()` on the arrow never steals `Enter`.
pub fn on_arrow_key(s: &mut State, dir: NavDirection, enabled: bool, strip: bool, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.nav_history.is_visible() && on_key(s, ev, tx) {
        return true;
    }
    if ev.key == Key::Down && !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt && enabled {
        let anchor = fallback_anchor(s, dir, strip);
        open(s, dir, anchor, strip, true, tx);
        return true;
    }
    false
}

/// Hover transition on the open popover container itself.
pub fn on_popover_hover(s: &mut State, inside: bool, tx: &mut Tx) {
    let Some(m) = &mut s.nav_history.open else { return };
    m.popover_hovered = inside;
    if inside {
        s.nav_history.leave_due = None;
    } else if m.arrow_hovered.is_none() {
        s.nav_history.leave_due = Some(tx.clock() + LEAVE_GRACE_SECS);
        tx.wake_after(Duration::from_secs_f64(LEAVE_GRACE_SECS));
    }
}

/// Selects row `index` from the open Back/Forward list and jumps directly in the same tab.
pub fn select_entry(s: &mut State, index: usize, tx: &mut Tx) {
    let Some((tab, entry_id)) = s
        .nav_history
        .open
        .as_ref()
        .and_then(|m| m.items.get(index).map(|it| (m.tab, it.entry_id)))
    else {
        s.close_nav_history();
        return;
    };
    s.close_nav_history();
    if s.b.current().active != Some(tab) || s.is_native_tab(tab) || s.is_recovery_tab(tab) {
        return;
    }
    s.hover_preview.on_tab_navigated(tab);
    s.close_site_info();
    s.close_zoom_popover();
    s.engine.send(Command::NavHistoryJump { tab: tab.0, entry_id });
    tx.animated();
}

/// Advances armed hover/leave timers on Rune's virtual clock. Zero work when idle.
pub fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    if s.nav_history.pending_open.is_none() && s.nav_history.leave_due.is_none() && s.nav_history.open.is_none() {
        return false;
    }
    let mut changed = false;

    // Suppress/dismiss if dragging, bar opened, or active tab changed away.
    let active = s.b.current().active;
    if s.drag.is_some() || s.divider_held || s.bar.open {
        return s.close_nav_history();
    }
    if let Some(open) = &s.nav_history.open
        && (active != Some(open.tab) || !can_navigate(s, open.tab, open.dir))
    {
        return s.close_nav_history();
    }
    if let Some(p) = &s.nav_history.pending_open
        && (active != Some(p.tab) || !can_navigate(s, p.tab, p.dir))
    {
        s.nav_history.pending_open = None;
    }

    if let Some(pending) = s.nav_history.pending_open.clone() {
        let rem = pending.due_at - clock;
        if rem <= 1e-6 {
            open(s, pending.dir, pending.anchor, pending.strip, false, tx);
            changed = true;
        } else {
            tx.wake_after(Duration::from_secs_f64(rem.max(0.001)));
        }
    }

    if let Some(due) = s.nav_history.leave_due {
        let rem = due - clock;
        if rem <= 1e-6 {
            changed |= s.close_nav_history();
        } else {
            tx.wake_after(Duration::from_secs_f64(rem.max(0.001)));
        }
    }

    changed
}

/// Keyboard navigation while the Back/Forward history popover is open.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(menu) = s.nav_history.open.clone() else {
        return false;
    };
    if ev.key == Key::Escape {
        let restore = menu.keyboard_driven;
        let btn_key = menu.dir.button_key(menu.strip);
        s.close_nav_history();
        if restore {
            tx.focus(btn_key, true);
        }
        return true;
    }
    if menu.loading || menu.items.is_empty() {
        return false;
    }
    let count = menu.items.len();
    match ev.key {
        Key::Down => {
            let next = match menu.selected {
                None => 0,
                Some(i) => (i + 1) % count,
            };
            if let Some(m) = &mut s.nav_history.open {
                m.selected = Some(next);
                m.keyboard_driven = true;
            }
            s.nav_history.leave_due = None;
            let row_key = format!("nav-history-row-{next}");
            tx.focus(row_key.clone(), true);
            tx.scroll_into_view(row_key);
            true
        }
        Key::Up => {
            let next = match menu.selected {
                None => count - 1,
                Some(i) => (i + count - 1) % count,
            };
            if let Some(m) = &mut s.nav_history.open {
                m.selected = Some(next);
                m.keyboard_driven = true;
            }
            s.nav_history.leave_due = None;
            let row_key = format!("nav-history-row-{next}");
            tx.focus(row_key.clone(), true);
            tx.scroll_into_view(row_key);
            true
        }
        Key::Enter => {
            if let Some(i) = menu.selected {
                select_entry(s, i, tx);
                return true;
            }
            false
        }
        Key::Text(ref t) if t == " " => {
            if let Some(i) = menu.selected {
                select_entry(s, i, tx);
                return true;
            }
            false
        }
        _ => false,
    }
}

/// Resolves a favicon `Pixels` for `item` respecting strict private-session isolation.
fn item_favicon(s: &State, tab: TabId, item: &NavItem) -> Option<Pixels> {
    if item.host.is_empty() {
        return None;
    }
    if s.b.is_private(tab) {
        return s.nav_history.private_host_icons.get(&(tab, item.host.clone())).cloned();
    }
    s.host_icons.get(&item.host).cloned()
}

/// Renders the `275pt` soft popover card with `BACK`/`FORWARD` caption and scrollable `46pt` rows.
/// When `inline` is true, positions absolutely inside the main window; when false, fills the
/// floating overlay window (which is already framed at `compute_panel_rect`).
pub fn panel(s: &State, l: &Look, win_size: (f32, f32), reduced_motion: bool, inline: bool) -> Option<El> {
    let menu = s.nav_history.open.as_ref()?;
    if menu.loading || menu.items.is_empty() {
        return None;
    }
    if s.b.current().active != Some(menu.tab) || s.is_native_tab(menu.tab) || s.is_recovery_tab(menu.tab) {
        return None;
    }

    let rect = compute_panel_rect(menu.anchor, menu.items.len(), win_size);
    let list_max_h = (rect[3] - PANEL_PAD * 2.0 - CAPTION_HEIGHT).max(ROW_HEIGHT);

    let bg = if l.dark {
        l.surface.alpha(0.97)
    } else {
        color("#FDFDFD").alpha(0.97)
    };
    let hover_bg = if l.dark { l.wash(0.11) } else { color("#171717").alpha(0.055) };
    let caption_color = if l.dark { l.muted } else { color("#67676A") };
    let host_color = if l.dark { l.muted } else { color("#69696E") };

    let caption = row()
        .key("nav-history-caption")
        .w_full()
        .h(CAPTION_HEIGHT)
        .px(10.0)
        .pt(3.0)
        .center_y()
        .child(
            text(menu.dir.caption())
                .font(l.font(10.0, 650.0).tracking(1.0))
                .color(caption_color),
        );

    let mut rows = col().w_full();
    for (idx, item) in menu.items.iter().enumerate() {
        let selected = menu.selected == Some(idx);
        let badge = match item_favicon(s, menu.tab, item) {
            Some(px) => el().size(18.0, 18.0).radius(5.0).shrink_by(0.0).pixels(&px),
            None => row()
                .size(18.0, 18.0)
                .radius(5.0)
                .center()
                .shrink_by(0.0)
                .fill(color(item.badge_hex))
                .child(text(item.monogram.clone()).font(l.font(11.5, 600.0)).color(Color::WHITE)),
        };

        let labels = col()
            .grow(1.0)
            .w(0.0)
            .gap(2.0)
            .child(
                text(item.title.clone())
                    .font(l.font(13.0, 500.0))
                    .color(l.ink)
                    .nowrap()
                    .truncate(),
            )
            .child(
                text(item.host.clone())
                    .font(l.font(11.0, 450.0))
                    .color(host_color)
                    .nowrap()
                    .truncate(),
            );

        let row_label = if item.host.is_empty() {
            item.title.clone()
        } else {
            format!("{} — {}", item.title, item.host)
        };
        let mut r = row()
            .key(format!("nav-history-row-{idx}"))
            .role("menuitem")
            .label(row_label)
            .focusable(true)
            .press_on_return()
            .w_full()
            .h(ROW_HEIGHT)
            .px(10.0)
            .gap(10.0)
            .center_y()
            .radius(ROW_RADIUS)
            .hover_fill(hover_bg)
            .cursor(Cursor::Pointer)
            .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut Tx| {
                if inside && let Some(m) = &mut s.nav_history.open {
                    m.selected = Some(idx);
                }
            })
            .on_press(move |s: &mut State, tx: &mut Tx| select_entry(s, idx, tx))
            .child(badge)
            .child(labels);
        if selected {
            r = r.fill(hover_bg);
        }
        rows = rows.child(r);
    }

    let list = col()
        .key("nav-history-list")
        .w_full()
        .max_h(list_max_h)
        .scroll(ScrollSpec::default())
        .child(rows);

    let mut card = col()
        .key("nav-history-popover")
        .role("menu")
        .label(menu.dir.menu_label())
        .w(rect[2])
        .padding(PANEL_PAD)
        .radius(PANEL_RADIUS)
        .fill(bg)
        .on_hover_change(|s: &mut State, inside: bool, tx: &mut Tx| on_popover_hover(s, inside, tx))
        .on_background_press(|_: &mut State| {})
        .transition(if reduced_motion {
            Transition::none()
        } else {
            Transition::offset(0.0, -4.0).combined(Transition::opacity())
        })
        .child(caption)
        .child(list);

    card = if inline {
        card.absolute(rect[0], rect[1])
    } else {
        card.w_full().h_full()
    };

    card = if l.dark {
        card.edge(l.border_notice)
            .shadow(14.0, 36.0, Color::BLACK.alpha(0.52))
            .shadow(2.0, 7.0, Color::BLACK.alpha(0.28))
    } else {
        card.border(1.0, Color::BLACK.alpha(0.07))
            .shadow(14.0, 36.0, color("#121B29").alpha(0.13))
            .shadow(2.0, 7.0, Color::BLACK.alpha(0.06))
    };

    Some(card)
}

/// View for the live floating non-activating overlay window above CEF.
pub fn overlay_view(s: &State, cx: &mut rune::Cx<State>) -> El {
    let mut root = el().w_full().h_full();
    if s.nav_history.is_visible() {
        let l = crate::view::look(s);
        let reduced_motion = cx.system_reduced_motion();
        if let Some(card) = panel(s, &l, s.nav_history.win_size.get(), reduced_motion, false) {
            root = root.child(card);
        }
    } else if let Some(rail) = crate::split::controls(s, &crate::view::look(s), false, cx.system_reduced_motion(), cx.system_reduced_transparency()) {
        root = root.child(rail);
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;
    use lointain_core::theme::Theme;
    use crate::look::wcag::wcag_contrast;

    #[test]
    fn direction_entries_are_nearest_first_with_accurate_title_and_host() {
        let stack = vec![
            NavHistoryEntry { id: 1, url: "https://notes.local/itinerary".into(), title: "South Tyrol itinerary".into() },
            NavHistoryEntry { id: 2, url: "https://www.suedtirolmobil.info/route".into(), title: "Bolzano to Ortisei".into() },
            NavHistoryEntry { id: 3, url: "https://en.wikipedia.org/wiki/Val_Gardena".into(), title: "".into() },
            NavHistoryEntry { id: 4, url: "https://fieldnotes.travel/dolomites".into(), title: "The Dolomites".into() },
            NavHistoryEntry { id: 5, url: "https://valgardena.it/seceda".into(), title: "Seceda ridge trail".into() },
            NavHistoryEntry { id: 6, url: "https://seceda.it/timetable".into(), title: "Cable car timetable".into() },
        ];
        let back = extract_direction_entries(NavDirection::Back, 3, &stack);
        assert_eq!(back.iter().map(|i| i.entry_id).collect::<Vec<_>>(), vec![3, 2, 1]);
        assert_eq!(back[0].title, "en.wikipedia.org"); // empty title falls back to host
        assert_eq!(back[1].host, "suedtirolmobil.info"); // www. stripped

        let fwd = extract_direction_entries(NavDirection::Forward, 3, &stack);
        assert_eq!(fwd.iter().map(|i| i.entry_id).collect::<Vec<_>>(), vec![5, 6]);
        assert_eq!(fwd[0].title, "Seceda ridge trail");
        assert_eq!(fwd[1].host, "seceda.it");
    }

    #[test]
    fn panel_rect_clamps_on_left_right_strip_and_short_windows() {
        // Left sidebar desktop
        let r = compute_panel_rect([162.0, 5.0, 28.0, 28.0], 4, (1280.0, 1024.0));
        assert_eq!(r[0], 156.0);
        assert_eq!(r[2], PANEL_WIDTH);
        assert_eq!(r[3], PANEL_PAD * 2.0 + CAPTION_HEIGHT + 4.0 * ROW_HEIGHT);

        // Right sidebar: must stay inside window right edge with 8pt margin
        let r_right = compute_panel_rect([1190.0, 5.0, 28.0, 28.0], 3, (1280.0, 1024.0));
        assert!(r_right[0] + r_right[2] <= 1280.0 - 8.0);

        // Short 720x480 window with 14 entries: height clamped so it scrolls within viewport
        let r_short = compute_panel_rect([105.0, 5.0, 27.0, 27.0], 14, (720.0, 480.0));
        assert!(r_short[1] + r_short[3] <= 480.0 - 8.0);
        assert!(r_short[3] >= PANEL_PAD * 2.0 + CAPTION_HEIGHT + ROW_HEIGHT);
    }

    #[test]
    fn popover_keeps_wcag_aa_on_air_and_private_night_and_badges() {
        let air = Theme::default_theme();
        let night = crate::private::night(&air);
        for (name, theme) in [("air", &air), ("private-night", &night)] {
            let l = Look::new(theme, theme.space_color(0));
            let surface = if l.dark { l.surface } else { color("#FDFDFD") };
            assert!(wcag_contrast(l.ink, surface) >= 7.0, "{name}: title ink vs surface");
            let muted = if l.dark { l.muted } else { color("#67676A") };
            assert!(wcag_contrast(muted, surface) >= 4.5, "{name}: caption/host muted vs surface");
        }
        for hex in BADGE_PALETTE {
            assert!(wcag_contrast(Color::WHITE, color(hex)) >= 4.5, "badge {hex} vs white text");
        }
    }
}
