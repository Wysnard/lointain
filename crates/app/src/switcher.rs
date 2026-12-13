//! Lightweight Ctrl+Tab MRU tab switcher (Study 06 in `target/air-twelve/review.html`).
//!
//! Gesture semantics:
//! - Quick `Ctrl+Tab` (or `Ctrl+Shift+Tab`) tap + Control release within [`HOLD_DELAY_SECS`]
//!   switches immediately in MRU order with zero overlay flash.
//! - Holding `Control` past [`HOLD_DELAY_SECS`] reveals a compact floating preview panel above the
//!   page (`bar_window` live, inline layer in headless mode).
//! - Subsequent `Tab` / `Shift+Tab` / arrow keys step through the current space's open tabs in MRU
//!   order; releasing `Control`, pressing `Enter`, or clicking a card commits the selection.
//! - `Escape`, clicking the scrim, or app deactivation cancels without changing the active tab.
//! - Previews strictly read already-cached thumbnails from [`crate::hover_preview`]: never triggers
//!   CDP screenshots, never shows private page thumbnails, and never wakes sleeping tabs.

use std::time::Duration;

use lointain_core::{SpaceId, TabId};
use lointain_engine::Command;
use lointain_engine::seam::Host;
use rune::{
    Align, Color, Cx, El, Key, KeyEvent, SurfaceFit, TextStyle, Tx, col, el, row, spacer, text,
};

use crate::look::{Edges, Look, color};
use crate::state::State;
use crate::view::{address_of, favicon, look};

/// Hold duration before revealing the visual preview panel (`140ms`). Releasing `Control` before
/// this threshold commits the quick cycle immediately with no overlay flash.
pub const HOLD_DELAY_SECS: f64 = 0.140;

/// Blur grace window (matches `bar::BLUR_GRACE` / `tab_menu::BLUR_GRACE`) so a transient Chromium
/// focus handoff does not prematurely cancel the switcher while Lointain remains active.
const BLUR_GRACE: Duration = Duration::from_millis(60);

/// Maximum number of cards rendered at once so the switcher stays lightweight and never overflows.
pub const MAX_VISIBLE_CARDS: usize = 6;

/// Breakpoint below which the switcher switches from the 3-column desktop grid to compact
/// horizontal rows (matching `@media(max-width:660px)` in `review.html`).
pub const COMPACT_BREAKPOINT: f32 = 660.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Idle,
    /// `Ctrl+Tab` was pressed; waiting for `HOLD_DELAY_SECS` before showing the overlay.
    Armed { since: f64 },
    /// Preview panel is visible.
    Visible { blurred: Option<f64> },
}

/// Complete Ctrl+Tab switcher controller held on [`State`].
pub struct Switcher {
    phase: Phase,
    /// MRU-ordered snapshot of open tabs in the active space (active tab at index 0).
    tabs: Vec<TabId>,
    /// Currently highlighted index into `tabs`.
    sel: usize,
    /// Active tab when the switcher session began (restored unchanged on cancel).
    original: Option<TabId>,
    /// Space in which the session began (cancels automatically if the space changes).
    space: Option<SpaceId>,
}

impl Default for Switcher {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            tabs: Vec::new(),
            sel: 0,
            original: None,
            space: None,
        }
    }
}

impl Switcher {
    /// True while a Ctrl+Tab session is either armed (waiting for hold threshold) or visible.
    pub fn is_active(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }

    /// True only when the visual switcher panel is on screen.
    pub fn is_visible(&self) -> bool {
        matches!(self.phase, Phase::Visible { .. })
    }

    /// Currently highlighted tab id, if active.
    pub fn selected_tab(&self) -> Option<TabId> {
        self.is_active().then(|| self.tabs.get(self.sel).copied()).flatten()
    }

    /// Snapshot of candidate tabs currently in the switcher session.
    pub fn candidates(&self) -> &[TabId] {
        &self.tabs
    }

    /// Current selected index into [`Self::candidates`].
    pub fn selected_index(&self) -> usize {
        self.sel
    }
}

/// Builds the MRU-ordered list of switchable (open) tabs in the current space, with the currently
/// active tab pinned at index 0 so stepping forward selects the most recently used other tab.
pub fn mru_candidates(s: &State) -> Vec<TabId> {
    let active = s.b.current().active;
    let mut items: Vec<(usize, u64, TabId)> = s
        .b
        .current()
        .ordered()
        .enumerate()
        .filter_map(|(ord, id)| {
            let t = s.b.tab(id)?;
            t.open.then_some((ord, t.last_active, id))
        })
        .collect();
    items.sort_by(|a, b| {
        let a_active = Some(a.2) == active;
        let b_active = Some(b.2) == active;
        b_active
            .cmp(&a_active)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.0.cmp(&b.0))
    });
    items.into_iter().map(|(_, _, id)| id).collect()
}

/// Starts or advances the Ctrl+Tab switcher by one step (`reverse = false` for `Ctrl+Tab`,
/// `reverse = true` for `Ctrl+Shift+Tab`).
pub fn step(s: &mut State, reverse: bool, tx: &mut Tx) {
    if !s.switcher.is_active() {
        start(s, reverse, tx);
        return;
    }
    if s.switcher.space != Some(s.b.active_space) {
        cancel(s, tx);
        return;
    }
    prune_closed(s);
    let len = s.switcher.tabs.len();
    if len < 2 {
        cancel(s, tx);
        return;
    }
    if reverse {
        s.switcher.sel = (s.switcher.sel + len - 1) % len;
    } else {
        s.switcher.sel = (s.switcher.sel + 1) % len;
    }
    if s.switcher.is_visible() {
        tx.animated();
    }
}

fn start(s: &mut State, reverse: bool, tx: &mut Tx) {
    let tabs = mru_candidates(s);
    if tabs.len() < 2 {
        s.engine.host(Host::SwitcherActive(false));
        return;
    }
    // Dismiss competing transient overlays cleanly before arming the switcher.
    s.hover_preview.dismiss_hard();
    s.dismiss_tab_menu_quiet();
    s.close_zoom_popover();
    s.close_nav_history();
    s.close_site_info();
    if s.bar.open {
        s.close_bar(tx);
    }

    let len = tabs.len();
    let sel = if reverse { len - 1 } else { 1 };
    s.switcher = Switcher {
        phase: Phase::Armed { since: f64::NAN },
        tabs,
        sel,
        original: s.b.current().active,
        space: Some(s.b.active_space),
    };
    s.engine.host(Host::SwitcherActive(true));
    tx.wake_after(Duration::from_secs_f64(HOLD_DELAY_SECS));
}

/// Immediately reveals the switcher overlay if it is currently armed (used for arrow keys while
/// holding Control, or when the hold threshold elapses).
fn reveal(s: &mut State, tx: &mut Tx) {
    if !matches!(s.switcher.phase, Phase::Armed { .. }) {
        return;
    }
    s.switcher.phase = Phase::Visible { blurred: None };
    if !s.bar_inline
        && let Some(w) = &s.bar_window
    {
        crate::overlay::show(s.engine.as_mut(), w, true); // sweep: allow, needs the overlay window (bar_window), which a headless run has none of
    }
    tx.animated();
}

/// Commits the currently highlighted tab and closes the switcher.
///
/// Works from both `Armed` (quick `Ctrl+Tab` tap + Control release) and `Visible` (hold-to-preview
/// + Control release / `Enter`).
pub fn commit(s: &mut State, tx: &mut Tx) {
    if !s.switcher.is_active() {
        return;
    }
    let target = s.switcher.tabs.get(s.switcher.sel).copied();
    let original = s.switcher.original;
    let was_visible = s.switcher.is_visible();
    reset_overlay(s, was_visible);

    if let Some(id) = target
        && s.b.tab(id).is_some()
        && s.b.current().contains(id)
    {
        if Some(id) != original || s.b.current().active != Some(id) {
            s.select(id);
        } else if was_visible && !s.bar_inline {
            focus_active_target(s);
        }
    } else if was_visible && !s.bar_inline {
        focus_active_target(s);
    }
    tx.animated();
}

/// Commits a specific clicked tab card immediately and closes the switcher.
pub fn commit_tab(s: &mut State, id: TabId, tx: &mut Tx) {
    if !s.switcher.is_active() {
        return;
    }
    let was_visible = s.switcher.is_visible();
    reset_overlay(s, was_visible);
    if s.b.tab(id).is_some() && s.b.current().contains(id) {
        if s.b.current().active != Some(id) {
            s.select(id);
        } else if was_visible && !s.bar_inline {
            focus_active_target(s);
        }
    } else if was_visible && !s.bar_inline {
        focus_active_target(s);
    }
    tx.animated();
}

/// Cancels the switcher without changing the active tab or waking any sleeping tab.
pub fn cancel(s: &mut State, tx: &mut Tx) {
    if !s.switcher.is_active() {
        return;
    }
    let was_visible = s.switcher.is_visible();
    reset_overlay(s, was_visible);
    if was_visible && !s.bar_inline {
        focus_active_target(s);
    }
    tx.animated();
}

/// Silently dismisses the switcher without touching page focus (used when a space switch or
/// command bar open supersedes it).
pub fn dismiss_quiet(s: &mut State) {
    if !s.switcher.is_active() {
        return;
    }
    let was_visible = s.switcher.is_visible();
    reset_overlay(s, was_visible);
}

fn reset_overlay(s: &mut State, was_visible: bool) {
    s.switcher = Switcher::default();
    s.engine.host(Host::SwitcherActive(false));
    if was_visible
        && !s.bar_inline
        && let Some(w) = &s.bar_window
    {
        crate::overlay::show(s.engine.as_mut(), w, false); // sweep: allow, needs the overlay window (bar_window), which a headless run has none of
    }
}

fn focus_active_target(s: &mut State) {
    if let Some(t) = s.b.current().active
        && !s.is_native_tab(t)
    {
        s.engine.send(Command::FocusPage(t.0));
    } else {
        s.engine.send(Command::FocusUi);
    }
}

fn prune_closed(s: &mut State) {
    let prev_target = s.switcher.tabs.get(s.switcher.sel).copied();
    s.switcher.tabs.retain(|&id| {
        s.b.current().contains(id) && s.b.tab(id).is_some_and(|t| t.open)
    });
    if s.switcher.tabs.is_empty() {
        s.switcher.sel = 0;
        return;
    }
    if let Some(prev) = prev_target
        && let Some(pos) = s.switcher.tabs.iter().position(|&id| id == prev)
    {
        s.switcher.sel = pos;
    } else {
        s.switcher.sel = s.switcher.sel.min(s.switcher.tabs.len() - 1);
    }
}

/// Opens the switcher directly in its visible state for headless scenes and visual snapshots.
pub fn show_for_scene(s: &mut State, sel: usize) {
    let tabs = mru_candidates(s);
    if tabs.is_empty() {
        return;
    }
    let idx = sel.min(tabs.len() - 1);
    s.switcher = Switcher {
        phase: Phase::Visible { blurred: None },
        tabs,
        sel: idx,
        original: s.b.current().active,
        space: Some(s.b.active_space),
    };
}

/// Checks whether a Rune key event is `Ctrl+Tab` or `Ctrl+Shift+Tab` bound to `tab.next`/`tab.prev`
/// (preserving any custom user override in `keys.toml`).
pub fn is_ctrl_tab_chord(s: &State, ev: &KeyEvent) -> Option<bool> {
    if ev.key != Key::Tab || !ev.mods.ctrl || ev.mods.cmd || ev.mods.alt {
        return None;
    }
    let chord = crate::chord_of(ev)?;
    match s.keymap.lookup(&chord) {
        Some("tab.next") | Some("tab.prev") => Some(ev.mods.shift),
        _ => None,
    }
}

/// Handles keyboard events while the switcher is active (either in the main window or `bar_window`).
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.switcher.is_active() {
        return false;
    }
    match ev.key {
        Key::Escape => {
            cancel(s, tx);
            true
        }
        Key::Enter => {
            commit(s, tx);
            true
        }
        Key::Tab if !ev.mods.cmd && !ev.mods.alt => {
            step(s, ev.mods.shift, tx);
            true
        }
        Key::Left | Key::Up if !ev.mods.cmd && !ev.mods.alt => {
            if matches!(s.switcher.phase, Phase::Armed { .. }) {
                reveal(s, tx);
            }
            step(s, true, tx);
            true
        }
        Key::Right | Key::Down if !ev.mods.cmd && !ev.mods.alt => {
            if matches!(s.switcher.phase, Phase::Armed { .. }) {
                reveal(s, tx);
            }
            step(s, false, tx);
            true
        }
        _ => false,
    }
}

/// Tracks `bar_window` focus changes while the switcher panel is visible.
pub fn on_focus(s: &mut State, focused: bool, tx: &mut Tx) {
    let Phase::Visible { blurred } = &mut s.switcher.phase else { return };
    if focused {
        *blurred = None;
    } else {
        *blurred = Some(f64::NAN);
        tx.wake_after(BLUR_GRACE);
    }
}

/// Frame-loop step: fast-paths immediately when idle (zero overhead for the perf gate).
pub fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    match s.switcher.phase {
        Phase::Idle => false,
        Phase::Armed { since } => {
            if s.switcher.space != Some(s.b.active_space) {
                cancel(s, tx);
                return true;
            }
            if since.is_nan() {
                s.switcher.phase = Phase::Armed { since: clock };
                tx.wake_after(Duration::from_secs_f64(HOLD_DELAY_SECS));
                return false;
            }
            let elapsed = clock - since;
            if elapsed >= HOLD_DELAY_SECS {
                reveal(s, tx);
                true
            } else {
                tx.wake_after(Duration::from_secs_f64((HOLD_DELAY_SECS - elapsed).max(0.001)));
                false
            }
        }
        Phase::Visible { blurred } => {
            if s.switcher.space != Some(s.b.active_space) {
                cancel(s, tx);
                return true;
            }
            let Some(at) = blurred else { return false };
            if at.is_nan() {
                s.switcher.phase = Phase::Visible { blurred: Some(clock) };
                tx.wake_after(BLUR_GRACE);
                return false;
            }
            let waited = clock - at;
            if waited < BLUR_GRACE.as_secs_f64() {
                tx.wake_after(BLUR_GRACE - Duration::from_secs_f64(waited.max(0.0)));
                return false;
            }
            s.switcher.phase = Phase::Visible { blurred: None };
            if s.engine.app_active() {
                if !s.bar_inline
                    && let Some(w) = &s.bar_window
                {
                    crate::overlay::show(s.engine.as_mut(), w, true); // sweep: allow, needs the overlay window (bar_window), which a headless run has none of
                }
                false
            } else {
                cancel(s, tx);
                true
            }
        }
    }
}

/// Computes the slice `(start, end)` of visible cards around `sel`, capped at [`MAX_VISIBLE_CARDS`].
pub fn visible_window(total: usize, sel: usize) -> (usize, usize) {
    if total <= MAX_VISIBLE_CARDS {
        return (0, total);
    }
    let half = MAX_VISIBLE_CARDS / 2;
    let start = sel.saturating_sub(half).min(total - MAX_VISIBLE_CARDS);
    (start, start + MAX_VISIBLE_CARDS)
}

// ---------------------------------------------------------------------------
// View (matches Study 06 in `target/air-twelve/review.html` + Air / Private Night)
// ---------------------------------------------------------------------------

struct Palette {
    panel_bg: Color,
    panel_border: Color,
    panel_shadow: (f32, f32, Color),
    card_sel_bg: Color,
    card_hover_bg: Color,
    card_sel_border: Color,
    thumb_bg: Color,
    thumb_border: Color,
    thumb_heading: Color,
    thumb_bar: Color,
    foot_bg: Color,
    ink: Color,
    muted: Color,
}

fn palette(l: &Look) -> Palette {
    if l.dark {
        Palette {
            panel_bg: color("#1A1724").alpha(0.96),
            panel_border: color("#B8A6FF").alpha(0.24),
            panel_shadow: (22.0, 56.0, Color::BLACK.alpha(0.58)),
            card_sel_bg: color("#B8A6FF").alpha(0.14),
            card_hover_bg: Color::WHITE.alpha(0.06),
            card_sel_border: l.accent,
            thumb_bg: color("#13111C"),
            thumb_border: Color::WHITE.alpha(0.11),
            thumb_heading: color("#F4F0FD"),
            thumb_bar: Color::WHITE.alpha(0.10),
            foot_bg: Color::WHITE.alpha(0.045),
            ink: l.ink,
            muted: l.muted,
        }
    } else {
        Palette {
            panel_bg: l.surface.alpha(0.96),
            panel_border: color("#121A20").alpha(0.10),
            panel_shadow: (18.0, 52.0, color("#142135").alpha(0.16)),
            card_sel_bg: color("#171717").alpha(0.055),
            card_hover_bg: color("#171717").alpha(0.035),
            card_sel_border: l.accent,
            thumb_bg: Color::WHITE,
            thumb_border: color("#13151B").alpha(0.10),
            thumb_heading: color("#282928"),
            thumb_bar: color("#13151B").alpha(0.08),
            foot_bg: color("#171717").alpha(0.04),
            ink: l.ink,
            muted: l.muted,
        }
    }
}

/// Distinct muted accent bar colour for text-only placeholder thumbnails (matches Study 06's
/// terracotta / sage / slate document bars without reading any private page pixels).
fn placeholder_bar_color(l: &Look, idx: usize) -> Color {
    if l.dark {
        return color("#B8A6FF").alpha(0.52);
    }
    const TONES: [&str; 4] = ["#3C635C", "#BE5444", "#58956D", "#506BA1"];
    color(TONES[idx % TONES.len()]).alpha(0.68)
}

/// Renders the lightweight Ctrl+Tab switcher overlay.
pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let l = look(s);
    cx.focus_ring(2.0, 2.0, l.accent);
    if !s.switcher.is_visible() || s.switcher.tabs.is_empty() {
        return col().w_full().h_full().key("switcher-empty");
    }

    let (win_w, win_h) = cx.window_size();
    let compact = win_w <= COMPACT_BREAKPOINT;
    let pal = palette(&l);
    let total = s.switcher.tabs.len();
    let (win_start, win_end) = visible_window(total, s.switcher.sel);
    let slice = &s.switcher.tabs[win_start..win_end];

    let panel_w = if compact {
        (win_w - 24.0).clamp(240.0, 560.0)
    } else {
        (win_w * 0.94).min(630.0)
    };
    let top_y = if compact {
        (win_h * 0.10).clamp(16.0, 72.0)
    } else {
        (win_h * 0.15).clamp(28.0, 140.0)
    };

    let cards_container = if compact {
        let mut list = col().key("switcher-grid").w_full().px(12.0).py(12.0).gap(8.0);
        for (offset, &id) in slice.iter().enumerate() {
            let abs_idx = win_start + offset;
            let selected = abs_idx == s.switcher.sel;
            list = list.child(card_compact(s, &l, &pal, id, abs_idx, selected));
        }
        list
    } else {
        // Desktop grid: up to 3 columns per row (exact 3-up Study 06 layout for 3 tabs,
        // 2 equal columns for 2 tabs, 2 rows of up to 3 for 4..=6 tabs).
        let cols = slice.len().min(3);
        let mut grid = col().key("switcher-grid").w_full().px(15.0).py(15.0).gap(10.0);
        for chunk in slice.chunks(cols).enumerate() {
            let (row_idx, ids) = chunk;
            let mut r = row().w_full().gap(10.0);
            for (col_idx, &id) in ids.iter().enumerate() {
                let abs_idx = win_start + row_idx * cols + col_idx;
                let selected = abs_idx == s.switcher.sel;
                r = r.child(card_desktop(s, &l, &pal, id, abs_idx, selected));
            }
            // Pad incomplete second row with invisible spacers so card widths stay identical.
            for _ in ids.len()..cols {
                r = r.child(el().grow(1.0).min_w(0.0));
            }
            grid = grid.child(r);
        }
        grid
    };

    let left_hint = if total > MAX_VISIBLE_CARDS {
        format!("Control + Tab  ·  {} of {}", s.switcher.sel + 1, total)
    } else {
        "Control + Tab".to_string()
    };

    let footer = row()
        .key("switcher-footer")
        .w_full()
        .px(if compact { 12.0 } else { 16.0 })
        .py(if compact { 8.0 } else { 9.0 })
        .gap(8.0)
        .align(Align::Center)
        .fill(pal.foot_bg)
        .child(
            text(left_hint)
                .font(l.font(12.0, 450.0))
                .color(pal.muted)
                .truncate(),
        )
        .child(spacer())
        .child(
            text("Release Control to switch")
                .font(l.font(12.0, 450.0))
                .color(pal.muted)
                .truncate(),
        );

    let (sh_y, sh_blur, sh_col) = pal.panel_shadow;
    let panel = col()
        .key("switcher-panel")
        .w(panel_w)
        .radius(15.0)
        .clip_rounded(15.0)
        .fill(pal.panel_bg)
        .border(1.0, pal.panel_border)
        .shadow(sh_y, sh_blur, sh_col)
        .edge(l.border_bar)
        .on_press(|_: &mut State| {})
        .child(cards_container)
        .child(el().w_full().h(1.0).fill(l.line))
        .child(footer);

    let left_x = ((win_w - panel_w) * 0.5).max(0.0);

    // Full-window scrim: clicking outside the panel cancels the switcher cleanly.
    el().key("switcher-root")
        .w(win_w)
        .h(win_h)
        .fill(l.scrim)
        .on_press(|s: &mut State, tx: &mut rune::Tx| cancel(s, tx))
        .child(panel.absolute(left_x, top_y))
}

fn card_desktop(s: &State, l: &Look, pal: &Palette, id: TabId, idx: usize, selected: bool) -> El {
    let title = s.b.tab(id).map(|t| t.label()).unwrap_or_default();
    let asleep = is_asleep(s, id);
    let thumb = thumb_box(s, l, pal, id, idx, false, asleep);
    let fav = card_favicon(s, l, id, asleep);

    let mut card = col()
        .key(format!("switcher-card-{idx}"))
        .grow(1.0)
        .min_w(0.0)
        .px(6.0)
        .py(6.0)
        .radius(9.0)
        .border(2.0, if selected { pal.card_sel_border } else { Color::TRANSPARENT })
        .cursor(rune::Cursor::Pointer)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| commit_tab(s, id, tx))
        .child(thumb)
        .child(
            row()
                .w_full()
                .mt(8.0)
                .gap(7.0)
                .align(Align::Center)
                .child(fav.shrink_by(0.0))
                .child(
                    text(title)
                        .key(format!("switcher-title-{idx}"))
                        .font(l.font(12.0, if selected { 600.0 } else { 500.0 }))
                        .color(pal.ink)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                ),
        );

    if selected {
        card = card.fill(pal.card_sel_bg);
    } else {
        card = card.hover_fill(pal.card_hover_bg);
    }
    card
}

fn card_compact(s: &State, l: &Look, pal: &Palette, id: TabId, idx: usize, selected: bool) -> El {
    let title = s.b.tab(id).map(|t| t.label()).unwrap_or_default();
    let host = s.b.tab(id).map(|t| address_of(s, &t.url)).unwrap_or_default();
    let asleep = is_asleep(s, id);
    let thumb = thumb_box(s, l, pal, id, idx, true, asleep);
    let fav = card_favicon(s, l, id, asleep);

    let meta = if asleep && !host.is_empty() {
        format!("{host} · Sleeping")
    } else if asleep {
        "Sleeping".to_string()
    } else {
        host
    };

    let mut card = row()
        .key(format!("switcher-card-{idx}"))
        .w_full()
        .px(6.0)
        .py(6.0)
        .gap(10.0)
        .align(Align::Center)
        .radius(9.0)
        .border(2.0, if selected { pal.card_sel_border } else { Color::TRANSPARENT })
        .cursor(rune::Cursor::Pointer)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| commit_tab(s, id, tx))
        .child(thumb.shrink_by(0.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    row()
                        .w_full()
                        .gap(7.0)
                        .align(Align::Center)
                        .child(fav.shrink_by(0.0))
                        .child(
                            text(title)
                                .key(format!("switcher-title-{idx}"))
                                .font(l.font(12.5, if selected { 600.0 } else { 500.0 }))
                                .color(pal.ink)
                                .truncate()
                                .grow(1.0)
                                .min_w(0.0),
                        ),
                )
                .child(
                    text(meta)
                        .font(l.font(11.5, 450.0))
                        .color(pal.muted)
                        .truncate()
                        .min_w(0.0),
                ),
        );

    if selected {
        card = card.fill(pal.card_sel_bg);
    } else {
        card = card.hover_fill(pal.card_hover_bg);
    }
    card
}

fn thumb_box(
    s: &State,
    l: &Look,
    pal: &Palette,
    id: TabId,
    idx: usize,
    compact: bool,
    asleep: bool,
) -> El {
    let private = s.b.in_private() || s.b.is_private(id);
    // Cached previews ONLY: never capture screenshots, never show private thumbnails, never wake.
    let cached = if private {
        None
    } else {
        crate::hover_preview::cached_thumbnail(s, id)
    };

    let mut frame = el()
        .key(format!("switcher-thumb-{idx}"))
        .radius(6.0)
        .clip_rounded(6.0)
        .fill(pal.thumb_bg)
        .border(1.0, pal.thumb_border);

    frame = if compact {
        frame.w(95.0).h(65.0)
    } else {
        frame.w_full().h(103.0)
    };

    if let Some(px) = cached {
        let shot = el()
            .key(format!("switcher-thumb-img-{idx}"))
            .w_full()
            .h_full()
            .pixels_fit(px, SurfaceFit::Fill)
            .surface_anchor(Align::Center, Align::Start)
            .opacity(if asleep { 0.62 } else { 1.0 });
        return frame.child(shot);
    }

    // Lightweight typographic preview placeholder (matching Study 06's `.thumb` document bars).
    let heading = s
        .b
        .tab(id)
        .map(|t| {
            let h = address_of(s, &t.url);
            if h.is_empty() { t.label() } else { h }
        })
        .unwrap_or_default();
    let pad = if compact { 7.0 } else { 11.0 };
    let bar_h = if compact { 4.0 } else { 5.0 };
    let accent_bar = placeholder_bar_color(l, idx);

    let mut content = col()
        .key(format!("switcher-thumb-placeholder-{idx}"))
        .w_full()
        .h_full()
        .px(pad)
        .py(pad)
        .gap(if compact { 4.0 } else { 6.0 })
        .child(
            text(heading)
                .font(TextStyle {
                    line_height: if compact { 13.0 } else { 16.0 },
                    ..l.font(if compact { 11.0 } else { 13.5 }, 600.0)
                })
                .color(pal.thumb_heading)
                .truncate()
                .min_w(0.0),
        )
        .child(el().w_full().h(bar_h).radius(2.0).fill(accent_bar))
        .child(el().w_full().h(bar_h).radius(2.0).fill(pal.thumb_bar))
        .child(el().w(if compact { 58.0 } else { 126.0 }).h(bar_h).radius(2.0).fill(pal.thumb_bar));

    if !compact {
        if asleep {
            content = content.child(
                text("Sleeping")
                    .font(l.font(10.5, 500.0))
                    .color(pal.muted)
                    .mt(2.0),
            );
        } else if private {
            content = content.child(
                text("Private")
                    .font(l.font(10.5, 500.0))
                    .color(pal.muted)
                    .mt(2.0),
            );
        } else {
            content = content.child(el().w(96.0).h(bar_h).radius(2.0).fill(pal.thumb_bar));
        }
    }

    if asleep {
        content = content.opacity(0.68);
    }

    frame.child(content)
}

fn card_favicon(s: &State, l: &Look, id: TabId, asleep: bool) -> El {
    let fav = favicon(s, l, id, 16.0);
    if asleep { fav.opacity(0.55) } else { fav }
}

fn is_asleep(s: &State, id: TabId) -> bool {
    crate::sleep::status_line(s, id).is_some()
}
