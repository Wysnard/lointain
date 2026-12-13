//! Auto-reveal floating sidebar ("peek") for focused mode (approved `auto-reveal.html`).
//!
//! When the sidebar is hidden (`!s.sidebar`), hovering the configured outer 7pt edge for 190ms
//! reveals a temporary interactive sidebar card floating above the page without changing the
//! 38pt focused title strip or page / CEF window geometry.
//!
//! Live macOS runs render the floating card in a dedicated non-activating child `NSPanel`
//! (`overlay::PEEK_KEY`) ordered above every CEF child `NSWindow`, paired with `Host::PeekZone`
//! and `Event::Peek(PeekSignal)` so edge hover, hover routing into the card, outside page-click
//! dismissal, Escape while a CEF page holds focus, and reliable leave detection all work cleanly
//! above live web pages with zero idle polling. Headless snapshots and tests (`s.bar_inline`)
//! draw the identical card inline in the main window.

use std::time::Duration;

use lointain_engine::seam::Host;
use lointain_engine::{PeekSignal, PeekZone};
use rune::{Color, Cx, El, KeyEvent, PointerEvent, Shadow, Spring, SystemMaterial, Transition, Tx, col, el};

use crate::look::{Look, color, mix_oklab};
use crate::state::State;
use crate::view::{look, sidebar_on_right};

/// Outer edge hover trigger width in window points.
pub const EDGE_WIDTH: f32 = 7.0;
/// Top inset below the 38pt focused title strip.
pub const TOP_INSET: f32 = 38.0;
/// Bottom inset above the window bottom edge.
pub const BOTTOM_INSET: f32 = 7.0;
/// Horizontal inset from the configured outer window edge.
pub const SIDE_INSET: f32 = 6.0;
/// Corner radius of the floating peek card.
pub const CARD_RADIUS: f32 = 13.0;
/// Dwell time on the outer 7pt edge before revealing the floating card (`190ms`).
pub const REVEAL_DELAY_SECS: f64 = 0.190;
/// Delay after leaving the peek card / edge / strip toggle before hiding (`310ms`).
pub const HIDE_DELAY_SECS: f64 = 0.310;
/// Exit fade grace duration for the live native overlay panel (`140ms`).
pub const EXIT_FADE_SECS: f64 = 0.140;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Phase {
    #[default]
    Hidden,
    /// Pointer is dwelling on the outer 7pt edge waiting out `REVEAL_DELAY_SECS`.
    PendingReveal { since: f64 },
    /// Floating interactive sidebar card is visible and active.
    Visible,
    /// Pointer left the peek zone while visible; waiting out `HIDE_DELAY_SECS`.
    PendingHide { since: f64 },
}

/// Complete hidden-sidebar auto-reveal controller stored on [`State`].
#[derive(Clone, Debug, Default)]
pub struct SidebarPeek {
    pub phase: Phase,
    pub in_edge: bool,
    pub in_card: bool,
    pub in_toggle: bool,
    /// Keeps peek open when opened programmatically (e.g. headless tooling scene) until the
    /// pointer enters and leaves, or an explicit dismissal occurs.
    pub sticky: bool,
    /// Laid-out rect of the focused title-strip sidebar toggle button (`strip-sidebar`).
    pub toggle_rect: Option<[f32; 4]>,
    /// Last overlay rect sent to `Host::PeekOverlay` (live macOS panel).
    pub overlay_rect: Option<[f64; 4]>,
    /// Whether the live `peek_window` is currently attached above CEF page windows.
    pub overlay_attached: bool,
    /// Whether `Host::ExcludeFromParent` has been sent for `peek_window`.
    pub excluded: bool,
    /// Virtual clock deadline (seconds) to keep the live overlay panel mounted while its 140ms
    /// exit transition finishes before ordering it out.
    pub exit_until: Option<f64>,
    /// Last hit zone sent via `Host::PeekZone`, so idle frames send zero host calls.
    pub sent_zone: Option<PeekZone>,
    /// Cached `system_reduced_motion` observed during view so exit fade skips cleanly under
    /// reduced motion.
    pub reduced_motion: std::cell::Cell<bool>,
}

impl SidebarPeek {
    /// True while the floating peek card is logically open (`Visible` or `PendingHide`).
    pub fn is_visible(&self) -> bool {
        matches!(self.phase, Phase::Visible | Phase::PendingHide { .. })
    }

    pub fn is_pending_reveal(&self) -> bool {
        matches!(self.phase, Phase::PendingReveal { .. })
    }

    pub fn is_pending_hide(&self) -> bool {
        matches!(self.phase, Phase::PendingHide { .. })
    }

    pub fn is_active(&self) -> bool {
        !matches!(self.phase, Phase::Hidden)
    }

    /// Immediately resets all peek state to `Hidden`. Returns `true` if the card was visible.
    pub fn hide_now(&mut self) -> bool {
        let was_visible = self.is_visible();
        self.phase = Phase::Hidden;
        self.in_edge = false;
        self.in_card = false;
        self.in_toggle = false;
        self.sticky = false;
        was_visible
    }

    /// Directly shows the floating peek card (for deterministic headless scenes and tests).
    pub fn show_sticky(&mut self) {
        self.phase = Phase::Visible;
        self.sticky = true;
        self.exit_until = None;
    }
}

/// Computes `[x, y, w, h]` (window points) of the floating peek card.
pub fn card_rect(win_w: f32, win_h: f32, sidebar_w: f32, on_right: bool) -> [f32; 4] {
    let w = sidebar_w.min((win_w - SIDE_INSET * 2.0).max(160.0));
    let h = (win_h - TOP_INSET - BOTTOM_INSET).max(120.0);
    let x = if on_right {
        (win_w - SIDE_INSET - w).max(SIDE_INSET)
    } else {
        SIDE_INSET
    };
    [x, TOP_INSET, w, h]
}

/// Computes `[x, y, w, h]` (window points) of the 7pt outer edge hover trigger.
pub fn edge_rect(win_w: f32, win_h: f32, on_right: bool) -> [f32; 4] {
    let h = (win_h - TOP_INSET - BOTTOM_INSET).max(0.0);
    let x = if on_right { (win_w - EDGE_WIDTH).max(0.0) } else { 0.0 };
    [x, TOP_INSET, EDGE_WIDTH, h]
}

/// Default collapsed-strip sidebar button rect before `on_layout` measures it.
pub fn default_toggle_rect() -> [f32; 4] {
    [76.0, 5.5, 27.0, 27.0]
}

/// Current browser window `(width, height)` in logical points.
pub fn window_size(s: &State) -> (f32, f32) {
    if let Some([_, _, w, h]) = s.engine.window_frame() {
        return (w as f32, h as f32);
    }
    if let Some(laid) = s.slot {
        let g = s.theme.layout.gutter;
        let v = s.sidebar_shown.clamp(0.0, 1.0);
        let right_pad = if sidebar_on_right(s) {
            s.theme.layout.sidebar_width * v + g * (1.0 - v)
        } else {
            g
        };
        return (laid[0] + laid[2] + right_pad, laid[1] + laid[3] + g);
    }
    crate::WINDOW
}

/// Origin offset `[dx, dy]` to convert `peek_window`-local coordinates into main browser window
/// coordinates. Zero when drawn inline or docked.
pub fn overlay_offset(s: &State) -> [f32; 2] {
    if !s.bar_inline
        && s.peek.is_visible()
        && let Some([x, y, _, _]) = s.peek.overlay_rect
    {
        return [x as f32, y as f32];
    }
    [0.0, 0.0]
}

/// Translates a window-local rect `[x, y, w, h]` into main browser window coordinates when the
/// sidebar is rendering inside the live `peek_window` overlay.
pub fn to_main_rect(s: &State, rect: [f32; 4]) -> [f32; 4] {
    let [dx, dy] = overlay_offset(s);
    [rect[0] + dx, rect[1] + dy, rect[2], rect[3]]
}

/// Translates a window-local point `[x, y]` into main browser window coordinates when the sidebar
/// is rendering inside the live `peek_window` overlay.
pub fn to_main_point(s: &State, pt: [f32; 2]) -> [f32; 2] {
    let [dx, dy] = overlay_offset(s);
    [pt[0] + dx, pt[1] + dy]
}

/// Whether the sidebar is currently hidden and eligible to reveal via the outer 7pt edge.
pub fn can_reveal(s: &State) -> bool {
    !s.sidebar
        && s.sidebar_shown <= 0.001
        && !s.welcome.open
        && !s.bar.open
        && s.drag.is_none()
        && !s.spaces_footer.is_reordering()
        && !s.divider_held
        && s.popover.is_none()
        && s.history_ui.modal.is_none()
        && s.engine.app_active()
}

/// Whether an active sidebar interaction, pointer presence, drag, menu, Snapshot preview, or
/// nested sidebar panel keeps the peeking sidebar open (suppressing the 310ms hide timer).
pub fn is_held_open(s: &State) -> bool {
    s.peek.in_card
        || s.peek.in_edge
        || s.peek.in_toggle
        || s.peek.sticky
        || s.drag.is_some()
        || s.spaces_footer.is_reordering()
        || s.tab_menu.is_some()
        || s.appearance_open
        || s.site_info.is_some()
        || s.zoom_popover.is_some()
        || s.nav_history.is_open()
        || s.folder_editor.is_some()
        || s.renaming.is_some()
        || s.creating_space.is_some()
        || s.hover_preview.is_visible()
        || !s.tab_selection.is_empty()
}

fn schedule_hide(s: &mut State, tx: &mut Tx) {
    if !s.peek.is_visible() || is_held_open(s) {
        return;
    }
    if matches!(s.peek.phase, Phase::Visible) {
        s.peek.phase = Phase::PendingHide { since: tx.clock() };
        tx.wake_after(Duration::from_secs_f64(HIDE_DELAY_SECS));
    }
}

/// Pointer entered the outer 7pt edge trigger (with no mouse buttons held and non-touch).
pub fn on_edge_enter(s: &mut State, tx: &mut Tx) -> bool {
    s.peek.in_edge = true;
    match s.peek.phase {
        Phase::PendingHide { .. } => {
            s.peek.phase = Phase::Visible;
            false
        }
        Phase::Visible | Phase::PendingReveal { .. } => false,
        Phase::Hidden => {
            if !can_reveal(s) {
                return false;
            }
            s.peek.phase = Phase::PendingReveal { since: tx.clock() };
            tx.wake_after(Duration::from_secs_f64(REVEAL_DELAY_SECS));
            false
        }
    }
}

/// Pointer left the outer 7pt edge trigger.
pub fn on_edge_leave(s: &mut State, tx: &mut Tx) -> bool {
    s.peek.in_edge = false;
    match s.peek.phase {
        Phase::PendingReveal { .. } => {
            s.peek.phase = Phase::Hidden;
            false
        }
        Phase::Visible => {
            schedule_hide(s, tx);
            false
        }
        Phase::Hidden | Phase::PendingHide { .. } => false,
    }
}

/// Pointer entered the floating peek sidebar card.
pub fn on_card_enter(s: &mut State, _tx: &mut Tx) -> bool {
    s.peek.in_card = true;
    s.peek.sticky = false;
    if matches!(s.peek.phase, Phase::PendingHide { .. }) {
        s.peek.phase = Phase::Visible;
    }
    false
}

/// Pointer left the floating peek sidebar card.
pub fn on_card_leave(s: &mut State, tx: &mut Tx) -> bool {
    s.peek.in_card = false;
    if matches!(s.peek.phase, Phase::Visible) {
        schedule_hide(s, tx);
    }
    false
}

/// Pointer entered or left the collapsed title-strip sidebar toggle button (`strip-sidebar`).
pub fn on_toggle_hover(s: &mut State, inside: bool, tx: &mut Tx) -> bool {
    s.peek.in_toggle = inside;
    if inside {
        if matches!(s.peek.phase, Phase::PendingHide { .. }) {
            s.peek.phase = Phase::Visible;
        }
    } else if matches!(s.peek.phase, Phase::Visible) {
        schedule_hide(s, tx);
    }
    false
}

/// Reveals the floating peek card immediately (e.g. clicking the 7pt edge strip).
pub fn reveal_now(s: &mut State, sticky: bool, tx: &mut Tx) -> bool {
    if !can_reveal(s) {
        return false;
    }
    let was_visible = s.peek.is_visible();
    s.peek.phase = Phase::Visible;
    s.peek.sticky = sticky;
    s.peek.exit_until = None;
    if !was_visible {
        if s.peek.reduced_motion.get() {
            tx.instant();
        } else {
            tx.animated();
        }
        true
    } else {
        false
    }
}

/// Hides the floating peek card immediately, closing any sidebar-nested popovers/menus/previews
/// attached to it, and returning keyboard focus to the active page when appropriate.
pub fn dismiss(s: &mut State, tx: &mut Tx) -> bool {
    let was_visible = s.peek.hide_now();
    let dismissed_hover = s.hover_preview.dismiss_hard();
    let closed_app = s.close_appearance();
    let closed_site = s.close_site_info();
    let closed_zoom = s.close_zoom_popover();
    let closed_nav = s.close_nav_history();
    let had_menu = s.tab_menu.is_some();
    if had_menu {
        s.dismiss_tab_menu_quiet();
    }
    let had_selection = s.clear_tab_selection();
    let had_reorder = s.cancel_space_reorder();
    let had_editor = s.folder_editor.take().is_some();
    let had_rename = s.renaming.take().is_some();
    let had_create = s.clear_new_space();
    if was_visible && !s.bar.open && !s.welcome.open {
        if let Some(t) = s.b.current().active
            && !s.is_native_tab(t)
        {
            s.engine.send(lointain_engine::Command::FocusPage(t.0));
        } else {
            s.engine.send(lointain_engine::Command::FocusUi);
        }
    }
    if was_visible || dismissed_hover || closed_app || closed_site || closed_zoom || closed_nav || had_menu || had_editor || had_rename || had_create || had_selection || had_reorder {
        if s.peek.reduced_motion.get() {
            tx.instant();
        } else {
            tx.animated();
        }
        true
    } else {
        false
    }
}

/// Handles a native AppKit / CEF [`PeekSignal`] delivered through `Event::Peek`.
/// Returns `true` only when UI state visibly changed (never redrawing on idle transitions).
pub fn on_signal(s: &mut State, sig: PeekSignal, tx: &mut Tx) -> bool {
    match sig {
        PeekSignal::EdgeEnter => on_edge_enter(s, tx),
        PeekSignal::EdgeLeave => on_edge_leave(s, tx),
        PeekSignal::CardEnter => on_card_enter(s, tx),
        PeekSignal::CardLeave => on_card_leave(s, tx),
        PeekSignal::ToggleEnter => on_toggle_hover(s, true, tx),
        PeekSignal::ToggleLeave => on_toggle_hover(s, false, tx),
        PeekSignal::OutsidePress => {
            // An outside click on a page immediately dismisses peek (unless a command bar or
            // tab context menu owns outside clicks in its own overlay).
            if s.bar.open || s.tab_menu.is_some() {
                return false;
            }
            if s.peek.is_visible() {
                dismiss(s, tx)
            } else {
                s.peek.hide_now()
            }
        }
        PeekSignal::Escape => {
            // Plain Escape received by a focused CEF page while peek is visible: obey the exact
            // same nested Escape priority chain as `crate::on_key`.
            let ev = KeyEvent {
                key: rune::Key::Escape,
                mods: rune::Mods::default(),
            };
            crate::on_key(s, &ev, tx)
        }
        PeekSignal::Cancel => {
            if s.peek.is_visible() {
                dismiss(s, tx)
            } else {
                s.peek.hide_now()
            }
        }
    }
}

/// Advances the 190ms reveal and 310ms hide timers on Rune's virtual clock and enforces
/// suppression invariants. Zero work and zero redraws when idle.
pub fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    // 1. Sidebar docked or sliding in, or blocking full-window UI opened -> immediately hide.
    if s.sidebar || s.sidebar_shown > 0.001 || s.welcome.open || s.bar.open || s.history_ui.modal.is_some() {
        return s.peek.hide_now();
    }

    if !s.peek.is_active() {
        return false;
    }

    // 2. App lost focus (switched apps): hide immediately.
    if !s.engine.app_active() {
        return dismiss(s, tx);
    }

    match s.peek.phase {
        Phase::Hidden => false,
        Phase::PendingReveal { since } => {
            if !can_reveal(s) {
                s.peek.phase = Phase::Hidden;
                return false;
            }
            let elapsed = (clock - since).max(0.0);
            if elapsed + 1e-6 < REVEAL_DELAY_SECS {
                let rem = (REVEAL_DELAY_SECS - elapsed).max(0.001);
                tx.wake_after(Duration::from_secs_f64(rem));
                return false;
            }
            s.peek.phase = Phase::Visible;
            s.peek.exit_until = None;
            if s.peek.reduced_motion.get() {
                tx.instant();
            } else {
                tx.animated();
            }
            true
        }
        Phase::Visible => {
            // Once an interaction that held peek open ends (e.g. tab drag dropped on page,
            // context menu closed with pointer outside, Appearance closed), start the 310ms hide.
            if !is_held_open(s) {
                s.peek.phase = Phase::PendingHide { since: clock };
                tx.wake_after(Duration::from_secs_f64(HIDE_DELAY_SECS));
            }
            false
        }
        Phase::PendingHide { since } => {
            if is_held_open(s) {
                s.peek.phase = Phase::Visible;
                return false;
            }
            let elapsed = (clock - since).max(0.0);
            if elapsed + 1e-6 < HIDE_DELAY_SECS {
                let rem = (HIDE_DELAY_SECS - elapsed).max(0.001);
                tx.wake_after(Duration::from_secs_f64(rem));
                return false;
            }
            dismiss(s, tx)
        }
    }
}

/// Places or hides the live native `peek_window` panel above CEF page windows and updates
/// `Host::PeekZone` ONLY when geometry or visibility changes (zero host calls on idle frames).
pub fn place_overlay(s: &mut State, clock: f64, tx: &mut Tx) {
    let (win_w, win_h) = window_size(s);
    let on_right = sidebar_on_right(s);
    let visible = s.peek.is_visible() && !s.sidebar && !s.welcome.open;

    // 1. Sync native AppKit hit zones whenever the sidebar is hidden (even when `bar_inline` is
    //    true in replay tests, so tests can assert `Host::PeekZone` cleanly without idle churn).
    let want_zone = if !s.sidebar && s.sidebar_shown <= 0.001 && !s.welcome.open {
        let e = edge_rect(win_w, win_h, on_right);
        let c = visible.then(|| card_rect(win_w, win_h, s.theme.layout.sidebar_width, on_right));
        let t = s.peek.toggle_rect.unwrap_or_else(default_toggle_rect);
        Some(PeekZone {
            edge: e.map(f64::from),
            card: c.map(|r| r.map(f64::from)),
            toggle: t.map(f64::from),
        })
    } else {
        None
    };
    if want_zone != s.peek.sent_zone {
        s.peek.sent_zone = want_zone;
        s.engine.host(Host::PeekZone(want_zone));
    }

    // 2. Place or detach the live interactive `peek_window` (non-inline runs only).
    let active_want = if visible && !s.bar_inline {
        Some(card_rect(win_w, win_h, s.theme.layout.sidebar_width, on_right).map(f64::from))
    } else {
        None
    };
    let want = match active_want {
        Some(r) => {
            s.peek.exit_until = None;
            Some(r)
        }
        None => {
            if !s.peek.reduced_motion.get()
                && let Some(prev_rect) = s.peek.overlay_rect
            {
                let until = *s.peek.exit_until.get_or_insert(clock + EXIT_FADE_SECS);
                if clock < until {
                    let rem_ms = ((until - clock) * 1000.0).ceil().max(16.0) as u64;
                    tx.wake_after(Duration::from_millis(rem_ms));
                    Some(prev_rect)
                } else {
                    s.peek.exit_until = None;
                    None
                }
            } else {
                s.peek.exit_until = None;
                None
            }
        }
    };

    let need_attach = want.is_some() && !s.peek.overlay_attached;
    if want != s.peek.overlay_rect || need_attach {
        let attached = if let Some(w) = &s.peek_window {
            crate::overlay::show_peek(s.engine.as_mut(), w, want) // sweep: allow, needs the peek overlay window, which a headless run has none of
        } else {
            false
        };
        if want.is_some() {
            s.peek.overlay_attached = attached;
            if attached {
                s.peek.overlay_rect = want;
                // Keep click-through hover preview and toast pill ordered above the freshly
                // raised peek panel.
                if s.hover_overlay_shown {
                    s.hover_overlay_attached = false;
                }
                if s.toast_overlay_rect.is_some() {
                    s.toast_overlay_attached = false;
                }
            }
        } else {
            s.peek.overlay_attached = false;
            s.peek.overlay_rect = None;
        }
    }
}

/// Keys reaching the live `peek_window` delegate straight to the main window key handler so
/// `⌘S`, `⌘T`, `Shift+F10`, and all nested `Escape` priorities behave identically.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    crate::on_key(s, ev, tx)
}

/// Focus changes on the live `peek_window`: if Lointain became inactive, dismiss peek cleanly.
pub fn on_focus(s: &mut State, focused: bool, tx: &mut Tx) {
    if !focused {
        if s.cancel_space_reorder() {
            tx.instant();
        }
        if !s.engine.app_active() && s.peek.is_visible() {
            dismiss(s, tx);
        }
    }
}

/// Focus changes on the main browser window: losing focus when Lointain deactivates cancels any
/// pending reveal and hides a visible peek card.
pub fn on_main_focus(s: &mut State, focused: bool, tx: &mut Tx) {
    if !focused && !s.engine.app_active() && s.peek.is_active() {
        dismiss(s, tx);
    }
}

// ---- Surface Tokens & Views --------------------------------------------------------------------

/// Visual tokens for the floating peek sidebar card:
/// - Air light: near-white frosted surface (`#F6F6F5`, lightly harmonized with the active Space),
///   subtle hairline border `#00000014`, soft ambient + contact shadows.
/// - Private Night / dark: solid opaque `#0B0A10` obsidian-violet frame with subtle dawn wash,
///   luminous lavender hairline border `#B8A6FF33`, zero translucency/blur.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub bg: Color,
    pub border: Color,
    pub shadow_far: (f32, f32, Color),
    pub shadow_near: Shadow,
    pub frost: bool,
    pub private_dawn: bool,
}

pub fn palette(s: &State, l: &Look, reduced_transparency: bool) -> Palette {
    if s.b.in_private() && crate::private::is_night(s) {
        return Palette {
            bg: l.frame,
            border: if l.border_bar.0 > 0.0 { l.border_bar.1 } else { l.line },
            shadow_far: (14.0, 40.0, Color::BLACK.alpha(0.55)),
            shadow_near: Shadow {
                x: 0.0,
                y: 2.0,
                blur: 8.0,
                spread: 0.0,
                color: Color::BLACK.alpha(0.32),
                inset: false,
            },
            frost: false,
            private_dawn: true,
        };
    }
    if l.dark {
        return Palette {
            bg: l.frame,
            border: if l.border_bar.0 > 0.0 { l.border_bar.1 } else { l.line },
            shadow_far: (14.0, 40.0, Color::BLACK.alpha(0.50)),
            shadow_near: Shadow {
                x: 0.0,
                y: 2.0,
                blur: 8.0,
                spread: 0.0,
                color: Color::BLACK.alpha(0.28),
                inset: false,
            },
            frost: false,
            private_dawn: s.b.in_private(),
        };
    }
    // Air light: near-white frost matching `#f6f6f5f7` in `auto-reveal.html`, softly tinted with
    // the active Space's frame colour while preserving >= 7:1 WCAG AAA contrast on every Space.
    let base = mix_oklab(color("#F6F6F5"), l.frame, 0.30);
    let frost = !reduced_transparency && s.theme.effects.bar_blur && !s.b.in_private();
    let alpha = if frost { 0.96 } else { 1.0 };
    Palette {
        bg: base.alpha(alpha),
        border: if s.b.in_private() {
            crate::private::mark(l).alpha(0.35)
        } else {
            Color::BLACK.alpha(0.08)
        },
        shadow_far: (12.0, 36.0, color("#172331").alpha(0.14)),
        shadow_near: Shadow {
            x: 0.0,
            y: 2.0,
            blur: 7.0,
            spread: 0.0,
            color: color("#172331").alpha(0.055),
            inset: false,
        },
        frost,
        private_dawn: s.b.in_private(),
    }
}

/// The invisible 7pt outer-edge hover strip mounted on the main window while the sidebar is hidden.
/// Drives headless/native Rune edge hover, rejects held-button drags & touch, and opens on click.
pub fn edge_view(s: &State, win_w: f32, win_h: f32) -> El {
    let on_right = sidebar_on_right(s);
    let [x, y, w, h] = edge_rect(win_w, win_h, on_right);
    el().key("sidebar-peek-edge")
        .absolute(x, y)
        .size(w, h)
        .on_pointer_move_local(|s: &mut State, p: PointerEvent, tx: &mut Tx| {
            if p.pressing || p.touch() {
                if s.peek.is_pending_reveal() {
                    s.peek.phase = Phase::Hidden;
                }
                s.peek.in_edge = false;
                tx.live_only();
                return;
            }
            if !s.peek.in_edge || (!s.peek.is_active() && can_reveal(s)) {
                on_edge_enter(s, tx);
            }
            tx.live_only();
        })
        .on_hover_change(|s: &mut State, inside: bool, tx: &mut Tx| {
            if inside {
                // If the sliding card uncovered the 6pt outer gutter under a stationary pointer,
                // keep `in_edge` alive so peek never self-hides while resting on the edge.
                if s.peek.is_visible() {
                    on_edge_enter(s, tx);
                }
            } else {
                on_edge_leave(s, tx);
            }
        })
        .on_background_press(|s: &mut State, tx: &mut Tx| {
            reveal_now(s, false, tx);
        })
}

/// Renders the interactive floating peek sidebar card, shared identically by the inline headless
/// layer (`inline: true`) and the live `peek_window` overlay (`inline: false`).
pub fn card_view(s: &State, cx: &mut Cx<State>, inline: bool) -> El {
    let l = look(s);
    let reduced_transparency = cx.system_reduced_transparency();
    let reduced_motion = cx.system_reduced_motion();
    let pal = palette(s, &l, reduced_transparency);
    let on_right = sidebar_on_right(s);
    let (win_w, win_h) = if inline { cx.window_size() } else { window_size(s) };
    let [x, y, card_w, card_h] = card_rect(win_w, win_h, s.theme.layout.sidebar_width, on_right);

    let content = crate::view::sidebar_content(s, &l, reduced_transparency, card_h, reduced_motion, true);

    let mut surface = col()
        .key("sidebar-peek-surface")
        .w(card_w)
        .h(card_h)
        .radius(CARD_RADIUS)
        .clip_rounded(CARD_RADIUS);

    if pal.frost {
        if inline {
            surface = surface.fill(pal.bg).backdrop_blur(22.0);
        } else {
            // Live macOS panel: native material blurs the live CEF page behind the 13pt card.
            surface = surface
                .system_material(SystemMaterial::Popover)
                .child(el().w_full().h_full().fill(pal.bg.alpha(0.90)).absolute(0.0, 0.0));
        }
    } else if pal.private_dawn {
        surface = surface
            .fill(pal.bg)
            .child(crate::private::frame(&l).absolute(0.0, 0.0));
    } else {
        surface = surface.fill(pal.bg);
    }

    surface = surface.border(1.0, pal.border).child(content);

    let mut card = col()
        .key("sidebar-peek")
        .role("region")
        .label("Sidebar")
        .w(card_w)
        .h(card_h)
        .radius(CARD_RADIUS)
        .on_hover_change(|s: &mut State, inside: bool, tx: &mut Tx| {
            if inside {
                on_card_enter(s, tx);
            } else {
                on_card_leave(s, tx);
            }
        })
        .on_background_press(|s: &mut State| {
            s.close_appearance();
            s.close_site_info();
            s.close_zoom_popover();
            s.close_nav_history();
        })
        .child(surface);

    if inline {
        card = card
            .shadow(pal.shadow_far.0, pal.shadow_far.1, pal.shadow_far.2)
            .box_shadow(pal.shadow_near);
    }

    if reduced_motion {
        card = card.transition(Transition::none());
    } else if inline {
        let dx = if on_right { card_w + SIDE_INSET } else { -(card_w + SIDE_INSET) };
        let enter = Transition::offset(dx, 0.0).combined(Transition::opacity());
        let exit = Transition::offset(dx * 0.5, 0.0).combined(Transition::opacity());
        card = card
            .transition(Transition::asymmetric(enter, exit))
            .transition_motion(Spring::new(0.19, 0.0), Spring::new(0.14, 0.0));
    } else {
        card = card
            .transition(Transition::opacity())
            .transition_motion(Spring::new(0.14, 0.0), Spring::new(0.14, 0.0));
    }

    if inline {
        card.absolute(x, y)
    } else {
        card
    }
}

/// View for the live non-activating `peek_window` panel (`overlay::PEEK_KEY`).
pub fn overlay_view(s: &State, cx: &mut Cx<State>) -> El {
    let l = look(s);
    cx.focus_ring(2.0, 2.0, l.accent);
    let reduced_motion = cx.system_reduced_motion();
    cx.reduced_motion(reduced_motion);
    cx.help_look(crate::spaces_footer::help_look(&l, reduced_motion));

    let mut root = el().w_full().h_full();
    if s.peek.is_visible() && !s.sidebar && !s.welcome.open {
        root = root.child(card_view(s, cx, false));
        // Draw lifted drag badge inside `peek_window` while dragging within the peeking sidebar
        // (once the badge crosses the peek edge toward the page, `drag_overlay` takes over).
        if s.drag.is_some()
            && (!s.drag_overlay_shown || !s.drag_overlay_attached)
            && let Some(badge) = crate::view::lifted_in_peek_overlay(s, &l, cx.active_app_drag().and_then(|d| d.pointer()))
        {
            root = root.child(badge);
        }
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wcag_contrast(a: Color, b: Color) -> f32 {
        let la = a.luminance();
        let lb = b.luminance();
        let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    fn blend(fg: Color, bg: Color) -> Color {
        Color {
            r: fg.r * fg.a + bg.r * (1.0 - fg.a),
            g: fg.g * fg.a + bg.g * (1.0 - fg.a),
            b: fg.b * fg.a + bg.b * (1.0 - fg.a),
            a: 1.0,
        }
    }

    #[test]
    fn card_and_edge_geometry_match_spec_on_left_right_and_compact() {
        assert_eq!(card_rect(1280.0, 1024.0, 252.0, false), [6.0, 38.0, 252.0, 979.0]);
        assert_eq!(card_rect(1280.0, 1024.0, 252.0, true), [1022.0, 38.0, 252.0, 979.0]);
        assert_eq!(edge_rect(1280.0, 1024.0, false), [0.0, 38.0, 7.0, 979.0]);
        assert_eq!(edge_rect(1280.0, 1024.0, true), [1273.0, 38.0, 7.0, 979.0]);
        // Custom theme sidebar width is honored.
        assert_eq!(card_rect(1280.0, 1024.0, 280.0, false), [6.0, 38.0, 280.0, 979.0]);
        assert_eq!(card_rect(1280.0, 1024.0, 280.0, true), [994.0, 38.0, 280.0, 979.0]);
        // Compact 720×480 fits cleanly inside window bounds.
        assert_eq!(card_rect(720.0, 480.0, 252.0, false), [6.0, 38.0, 252.0, 435.0]);
        assert_eq!(card_rect(720.0, 480.0, 252.0, true), [462.0, 38.0, 252.0, 435.0]);
    }

    #[test]
    fn air_frost_and_private_night_solid_palettes_keep_wcag_contrast() {
        let mut air_s = State::demo();
        let air_l = look(&air_s);
        let air_p = palette(&air_s, &air_l, false);
        assert!(air_p.frost, "Air peek card uses frosted near-white surface");
        assert!(air_p.bg.a < 1.0 && air_p.bg.a >= 0.90);
        let surf = blend(air_p.bg, Color::WHITE);
        assert!(wcag_contrast(air_l.ink, surf) >= 7.0, "Air peek ink contrast < 7.0");
        assert!(wcag_contrast(air_l.muted, surf) >= 4.5, "Air peek muted contrast < 4.5");

        // Reduced transparency makes Air peek fully opaque.
        let air_rt = palette(&air_s, &air_l, true);
        assert!(!air_rt.frost);
        assert_eq!(air_rt.bg.a, 1.0);

        // Private Night stays strictly solid with zero frost.
        air_s.b.open_private("Private");
        let priv_l = look(&air_s);
        let priv_p = palette(&air_s, &priv_l, false);
        assert!(!priv_p.frost, "Private Night peek card must stay solid");
        assert_eq!(priv_p.bg.a, 1.0);
        assert!(wcag_contrast(priv_l.ink, priv_p.bg) >= 7.0, "Private Night peek ink contrast < 7.0");
        assert!(wcag_contrast(priv_l.muted, priv_p.bg) >= 4.5, "Private Night peek muted contrast < 4.5");
    }
}
