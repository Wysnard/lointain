//! Native Page Zoom badge & anchored popover (approved `target/zoom-review/zoom.html`).
//!
//! - Small clickable percentage pill at the trailing edge of the sidebar address field ONLY when
//!   Chromium's actual reported page zoom differs from 100% (never faked).
//! - Compact `232pt` rounded popover anchored strictly inside the `252pt` sidebar (`10pt` inset,
//!   `6pt` below the `36pt` address field) with `−`, actual percentage (tabular numerals), `+`,
//!   `Reset`, and `×`. Zero layout shift; works on left/right sidebars, focused mode/peek,
//!   compact `720×480` windows, Air light, and Private Night.
//! - Keyboard shortcuts (`⌘+` / `⌘=`, `⌘−`, `⌘0`) briefly reveal the popover and auto-dismiss
//!   after `1.5s` of inactivity, restarting the timer on repeat and staying open while hovered
//!   or keyboard-focused. Badge click toggles manually. Escape and outside clicks dismiss.

use std::time::Duration;

use lointain_core::TabId;
use lointain_engine::Command;
use lointain_engine::seam::Host;
use rune::{Color, Cursor, El, Key, KeyEvent, Transition, Tx, col, icon, row, spacer, text};

use crate::icons;
use crate::look::{Edges, Look, color};
use crate::state::State;

/// Exact top offset inside the docked `252pt` sidebar: `38pt` top row + `10pt` gap + `36pt` address + `6pt` gap.
pub const PANEL_TOP: f32 = 90.0;
/// Exact top offset inside the peeking sidebar (omits 38pt top row): `8pt` top pad + `36pt` address + `6pt` gap.
pub const PANEL_TOP_PEEK: f32 = 50.0;
/// Horizontal inset inside the `252pt` sidebar (`252 - 10 - 10 = 232pt` panel width).
pub const PANEL_INSET_X: f32 = 10.0;
/// Expected compact popover width matching `zoom.html` (`232pt`).
pub const PANEL_WIDTH: f32 = 232.0;
/// Auto-dismiss inactivity timeout after keyboard shortcut reveal (`1.5s`).
pub const AUTO_DISMISS_SECS: f64 = 1.5;

/// Real zoom state reported by Chromium for one tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoomLevel {
    pub percent: u32,
    pub can_in: bool,
    pub can_out: bool,
}

impl Default for ZoomLevel {
    fn default() -> Self {
        Self { percent: 100, can_in: true, can_out: true }
    }
}

impl ZoomLevel {
    pub fn is_default(self) -> bool {
        self.percent == 100 && self.can_in && self.can_out
    }
}

/// Transient state for the open Zoom popover.
#[derive(Clone, Debug, PartialEq)]
pub struct ZoomPopover {
    pub tab: TabId,
    /// True when opened by a keyboard shortcut (auto-dismisses after `AUTO_DISMISS_SECS` of inactivity).
    /// False when opened manually via badge click or page right-click menu.
    pub auto_dismiss: bool,
    /// Virtual clock deadline (seconds) for auto-dismissal when `auto_dismiss` is true.
    pub dismiss_at: Option<f64>,
    /// Pointer is currently inside the popover card.
    pub hovered: bool,
    /// User interacted with controls inside the popover via keyboard.
    pub keyboard_active: bool,
    /// True when opening the popover temporarily revealed the peeking sidebar in focused mode,
    /// so closing the popover cleanly dismisses peek too.
    pub revealed_peek: bool,
}

/// Active tab's actual zoom level, or `None` when no non-native web tab is active.
pub fn active_zoom(s: &State) -> Option<(TabId, ZoomLevel)> {
    let id = s.b.current().active?;
    if s.is_native_tab(id) {
        return None;
    }
    Some((id, s.zoom_of(id)))
}

impl State {
    /// Returns Chromium's actual reported zoom state for `tab` (default 100% if unchanged).
    pub fn zoom_of(&self, tab: TabId) -> ZoomLevel {
        self.zoom.get(&tab).copied().unwrap_or_default()
    }

    /// Syncs `Host::ZoomPopoverOpen` only on open/close transitions (zero idle host calls).
    pub fn sync_zoom_host(&mut self) {
        let open = self.zoom_popover.is_some();
        if open != self.zoom_host_open {
            self.zoom_host_open = open;
            self.engine.host(Host::ZoomPopoverOpen(open));
        }
    }

    /// Opens the Zoom popover for `tab`.
    /// - `auto_dismiss = true` (keyboard shortcuts): sets/restarts the 1.5s inactivity timer.
    /// - `auto_dismiss = false` (badge click / context menu): stays open until explicitly dismissed.
    pub fn open_zoom_popover(&mut self, tab: TabId, auto_dismiss: bool, tx: &mut Tx) {
        if self.is_native_tab(tab) {
            return;
        }
        self.dismiss_tab_menu_quiet();
        self.close_appearance();
        self.close_site_info();
        self.close_nav_history();
        self.private_info_open = false;

        let now = tx.clock();
        if let Some(pop) = &mut self.zoom_popover
            && pop.tab == tab
        {
            if !auto_dismiss {
                pop.auto_dismiss = false;
                pop.dismiss_at = None;
            } else if pop.auto_dismiss {
                pop.dismiss_at = Some(now + AUTO_DISMISS_SECS);
                tx.wake_after(Duration::from_secs_f64(AUTO_DISMISS_SECS));
            }
            self.sync_zoom_host();
            tx.animated();
            return;
        }

        let mut revealed_peek = false;
        if !self.sidebar && !self.peek.is_visible() {
            revealed_peek = crate::sidebar_peek::reveal_now(self, true, tx);
        }

        let dismiss_at = if auto_dismiss {
            tx.wake_after(Duration::from_secs_f64(AUTO_DISMISS_SECS));
            Some(now + AUTO_DISMISS_SECS)
        } else {
            None
        };
        self.zoom_popover = Some(ZoomPopover {
            tab,
            auto_dismiss,
            dismiss_at,
            hovered: false,
            keyboard_active: false,
            revealed_peek,
        });
        self.sync_zoom_host();
        tx.animated();
    }

    /// Toggles the Zoom popover for the active non-native tab (used by clicking the zoom badge).
    pub fn toggle_zoom_popover(&mut self, tx: &mut Tx) {
        if self.zoom_popover.is_some() {
            self.close_zoom_popover_with_tx(tx);
            if self.zoom_of_active_differs() {
                tx.focus("zoom-badge", tx.focus_visible());
            }
            return;
        }
        let Some((id, _)) = active_zoom(self) else { return };
        self.open_zoom_popover(id, false, tx);
    }

    fn zoom_of_active_differs(&self) -> bool {
        active_zoom(self).is_some_and(|(_, z)| z.percent != 100)
    }

    /// Closes the Zoom popover without a `Tx` (used by tab switches, bar open, etc.).
    /// Returns `true` if it was open.
    pub fn close_zoom_popover(&mut self) -> bool {
        let Some(pop) = self.zoom_popover.take() else {
            return false;
        };
        if pop.revealed_peek && !self.sidebar && self.peek.is_visible() {
            self.peek.hide_now();
        }
        self.sync_zoom_host();
        true
    }

    /// Closes the Zoom popover and restores peek / animation cleanly.
    pub fn close_zoom_popover_with_tx(&mut self, tx: &mut Tx) -> bool {
        let Some(pop) = self.zoom_popover.take() else {
            return false;
        };
        self.sync_zoom_host();
        if pop.revealed_peek && !self.sidebar && self.peek.is_visible() {
            crate::sidebar_peek::dismiss(self, tx);
        } else {
            tx.animated();
        }
        true
    }

    /// Dispatches a real CEF zoom step (`dir`: `1` = in, `-1` = out, `0` = reset) on the active
    /// non-native tab. When `reveal` is true (keyboard shortcut), briefly reveals the zoom popover
    /// and restarts its 1.5s inactivity timer.
    pub fn step_zoom(&mut self, dir: i32, reveal: bool, tx: &mut Tx) {
        let Some((id, _)) = active_zoom(self) else { return };
        self.engine.send(Command::Zoom { tab: id.0, dir });
        if reveal && !self.bar.open {
            self.open_zoom_popover(id, true, tx);
        } else if let Some(pop) = &mut self.zoom_popover
            && pop.tab == id
            && pop.auto_dismiss
        {
            pop.dismiss_at = Some(tx.clock() + AUTO_DISMISS_SECS);
            tx.wake_after(Duration::from_secs_f64(AUTO_DISMISS_SECS));
        }
    }

    /// Applies an actual zoom readback from Chromium (`Event::Zoom`).
    /// Never fakes a percentage; returns `false` when unchanged so idle frames never redraw.
    pub fn on_zoom_event(&mut self, tab: u64, percent: u32, can_in: bool, can_out: bool) -> bool {
        let id = TabId(tab);
        let next = ZoomLevel { percent, can_in, can_out };
        let prev = self.zoom_of(id);
        if prev == next {
            return false;
        }
        if next.is_default() {
            self.zoom.remove(&id);
        } else {
            self.zoom.insert(id, next);
        }
        true
    }

    /// Handles a Zoom action triggered from `tab`'s native CEF right-click context menu.
    /// Focuses/selects the clicked split pane when needed and reveals the zoom popover.
    pub fn on_zoom_menu(&mut self, tab: u64, tx: &mut Tx) -> bool {
        let id = TabId(tab);
        if self.b.tab(id).is_none() || self.is_native_tab(id) {
            return false;
        }
        if self.b.current().active != Some(id) {
            self.page_focused(id);
        }
        self.open_zoom_popover(id, false, tx);
        true
    }

    /// Seeds real zoom state + optional open popover for deterministic headless scenes and tests.
    pub fn seed_zoom(&mut self, percent: u32, can_in: bool, can_out: bool, open: bool) {
        let Some((id, _)) = active_zoom(self) else { return };
        let level = ZoomLevel { percent, can_in, can_out };
        if level.is_default() {
            self.zoom.remove(&id);
        } else {
            self.zoom.insert(id, level);
        }
        if open {
            self.zoom_popover = Some(ZoomPopover {
                tab: id,
                auto_dismiss: false,
                dismiss_at: None,
                hovered: false,
                keyboard_active: false,
                revealed_peek: false,
            });
        } else {
            self.zoom_popover = None;
        }
    }
}

/// Advances the 1.5s auto-dismiss timer on Rune's virtual clock. Zero work when closed or manual.
pub fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let Some(pop) = &s.zoom_popover else {
        return false;
    };
    // Close if active tab changed away from the popover's tab.
    if s.b.current().active != Some(pop.tab) || s.is_native_tab(pop.tab) {
        return s.close_zoom_popover_with_tx(tx);
    }
    if !pop.auto_dismiss || pop.hovered || pop.keyboard_active {
        return false;
    }
    let Some(deadline) = pop.dismiss_at else {
        return false;
    };
    let rem = deadline - clock;
    if rem > 1e-6 {
        tx.wake_after(Duration::from_secs_f64(rem.max(0.001)));
        return false;
    }
    s.close_zoom_popover_with_tx(tx)
}

/// Handles Escape and keyboard interaction while the Zoom popover is open.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(pop) = s.zoom_popover.clone() else { return false };
    match ev.key {
        Key::Escape => {
            let show_badge = s.zoom_of(pop.tab).percent != 100;
            s.close_zoom_popover_with_tx(tx);
            if show_badge && tx.focus_visible() {
                tx.focus("zoom-badge", true);
            }
            true
        }
        Key::Tab => {
            if let Some(p) = &mut s.zoom_popover {
                p.keyboard_active = true;
                p.dismiss_at = None;
            }
            false
        }
        _ => false,
    }
}

/// Compact clickable zoom percentage badge for the trailing edge of the sidebar address field.
/// Returns `None` at 100% or on native tabs so 100% browsing has zero chrome clutter.
pub fn badge(s: &State, l: &Look) -> Option<El> {
    let (id, z) = active_zoom(s)?;
    if z.percent == 100 {
        return None;
    }
    let open = s.zoom_popover.as_ref().is_some_and(|p| p.tab == id);
    let label = format!("{}%", z.percent);
    let bg = if l.dark {
        if open { l.wash(0.18) } else { l.wash(0.11) }
    } else if open {
        l.ink.alpha(0.11)
    } else {
        color("#171717").alpha(0.055)
    };
    let hover_bg = if l.dark { l.wash(0.18) } else { l.ink.alpha(0.10) };

    Some(
        row()
            .key("zoom-badge")
            .role("button")
            .label(format!("Page zoom {label}"))
            .expanded(open)
            .controls("zoom-popover")
            .focusable(true)
            .press_on_return()
            .h(23.0)
            .px(7.0)
            .radius(6.0)
            .center()
            .shrink_by(0.0)
            .fill(bg)
            .hover_fill(hover_bg)
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut State, tx: &mut rune::Tx| s.toggle_zoom_popover(tx))
            .child(
                text(label)
                    .key("zoom-badge-text")
                    .font(l.font(11.0, 550.0).features("'tnum' 1"))
                    .color(l.ink),
            ),
    )
}

/// Compact clickable zoom percentage pill for the focused-mode collapsed top strip.
/// Returns `None` at 100% or on native tabs.
pub fn strip_badge(s: &State, l: &Look) -> Option<El> {
    let (id, z) = active_zoom(s)?;
    if z.percent == 100 {
        return None;
    }
    let open = s.zoom_popover.as_ref().is_some_and(|p| p.tab == id);
    let label = format!("{}%", z.percent);
    let bg = if l.dark {
        if open { l.wash(0.18) } else { l.wash(0.10) }
    } else if open {
        l.ink.alpha(0.11)
    } else {
        color("#171717").alpha(0.055)
    };
    let hover_bg = if l.dark { l.wash(0.16) } else { l.ink.alpha(0.09) };

    Some(
        row()
            .key("strip-zoom-badge")
            .role("button")
            .label(format!("Page zoom {label}"))
            .expanded(open)
            .controls("zoom-popover")
            .focusable(true)
            .press_on_return()
            .h(23.0)
            .px(7.0)
            .radius(6.0)
            .center()
            .shrink_by(0.0)
            .fill(bg)
            .hover_fill(hover_bg)
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut State, tx: &mut rune::Tx| s.toggle_zoom_popover(tx))
            .child(
                text(label)
                    .font(l.font(11.0, 550.0).features("'tnum' 1"))
                    .color(l.ink),
            ),
    )
}

/// Renders the compact `232pt` rounded Zoom popover anchored inside the `252pt` sidebar
/// (`10pt` left/right inset, `6pt` below the `36pt` address pill).
pub fn panel(s: &State, l: &Look, reduced_motion: bool, peeking: bool) -> Option<El> {
    let pop = s.zoom_popover.as_ref()?;
    if s.b.current().active != Some(pop.tab) || s.is_native_tab(pop.tab) {
        return None;
    }
    let z = s.zoom_of(pop.tab);
    let at_default = z.percent == 100;
    let panel_top = if peeking { PANEL_TOP_PEEK } else { PANEL_TOP };
    let hover_bg = if l.dark { l.wash(0.10) } else { color("#171717").alpha(0.055) };
    let reset_bg = if l.dark { l.wash(0.08) } else { Color::BLACK.alpha(0.036) };
    let pct_text = format!("{}%", z.percent);

    let mut less_btn = row()
        .key("zoom-out")
        .role("button")
        .label("Zoom out")
        .aria_disabled(!z.can_out)
        .focusable(z.can_out)
        .press_on_return()
        .size(30.0, 28.0)
        .radius(6.0)
        .center()
        .shrink_by(0.0)
        .child(icon(&icons::MINUS, 15.0).color(l.ink));
    if z.can_out {
        less_btn = less_btn
            .hover_fill(hover_bg)
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut State, tx: &mut rune::Tx| s.step_zoom(-1, false, tx));
    } else {
        less_btn = less_btn.opacity(0.35);
    }

    let pct = row()
        .key("zoom-percent")
        .role("status")
        .label(format!("Page zoom {pct_text}"))
        .w(49.0)
        .h(28.0)
        .center()
        .shrink_by(0.0)
        .child(
            text(pct_text)
                .key("zoom-percent-text")
                .font(l.font(13.0, 550.0).features("'tnum' 1"))
                .color(l.ink),
        );

    let mut more_btn = row()
        .key("zoom-in")
        .role("button")
        .label("Zoom in")
        .aria_disabled(!z.can_in)
        .focusable(z.can_in)
        .press_on_return()
        .size(30.0, 28.0)
        .radius(6.0)
        .center()
        .shrink_by(0.0)
        .child(icon(&icons::PLUS, 15.0).color(l.ink));
    if z.can_in {
        more_btn = more_btn
            .hover_fill(hover_bg)
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut State, tx: &mut rune::Tx| s.step_zoom(1, false, tx));
    } else {
        more_btn = more_btn.opacity(0.35);
    }

    let mut reset_btn = row()
        .key("zoom-reset")
        .role("button")
        .label("Reset")
        .aria_disabled(at_default)
        .focusable(!at_default)
        .press_on_return()
        .h(28.0)
        .px(8.0)
        .radius(6.0)
        .center()
        .shrink_by(0.0)
        .fill(reset_bg)
        .child(text("Reset").font(l.font(12.0, 500.0)).color(l.ink));
    if !at_default {
        reset_btn = reset_btn
            .hover_fill(hover_bg)
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut State, tx: &mut rune::Tx| s.step_zoom(0, false, tx));
    } else {
        reset_btn = reset_btn.opacity(0.35);
    }

    let close_btn = row()
        .key("zoom-close")
        .role("button")
        .label("Close")
        .focusable(true)
        .press_on_return()
        .size(24.0, 28.0)
        .ml(5.0)
        .radius(6.0)
        .center()
        .shrink_by(0.0)
        .hover_fill(hover_bg)
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            let show_badge = s.zoom_of_active_differs();
            s.close_zoom_popover_with_tx(tx);
            if show_badge && tx.focus_visible() {
                tx.focus("zoom-badge", true);
            }
        })
        .child(icon(&icons::CLOSE, 13.0).color(l.muted));

    let inner = row()
        .key("zoom-controls")
        .w_full()
        .padding(8.0)
        .gap(2.0)
        .center_y()
        .child(less_btn)
        .child(pct)
        .child(more_btn)
        .child(spacer())
        .child(reset_btn)
        .child(close_btn);

    let mut card = col()
        .key("zoom-popover")
        .role("dialog")
        .label("Page zoom")
        .pin(Some(PANEL_INSET_X), Some(panel_top), Some(PANEL_INSET_X), None)
        .radius(12.0)
        .fill(l.surface)
        .on_hover_change(|s: &mut State, inside: bool, tx: &mut Tx| {
            if let Some(p) = &mut s.zoom_popover {
                p.hovered = inside;
                if !inside && p.auto_dismiss && !p.keyboard_active {
                    p.dismiss_at = Some(tx.clock() + AUTO_DISMISS_SECS);
                    tx.wake_after(Duration::from_secs_f64(AUTO_DISMISS_SECS));
                }
            }
        })
        .on_background_press(|_: &mut State| {})
        .transition(if reduced_motion {
            Transition::none()
        } else {
            Transition::offset(0.0, -4.0).combined(Transition::opacity())
        })
        .child(inner);

    card = if l.dark {
        card.edge(l.border_notice).shadow(8.0, 24.0, Color::BLACK.alpha(0.45))
    } else {
        card.border(1.0, Color::BLACK.alpha(0.075))
            .shadow(8.0, 24.0, color("#141E30").alpha(0.13))
            .shadow(2.0, 5.0, Color::BLACK.alpha(0.06))
    };
    Some(card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lointain_core::theme::Theme;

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
    fn zoom_badge_and_popover_keep_wcag_aa_on_air_and_private_night() {
        let air = Theme::default_theme();
        let night = crate::private::night(&air);
        for (name, theme) in [("air", &air), ("private-night", &night)] {
            let l = Look::new(theme, theme.space_color(0));
            assert!(wcag_contrast(l.ink, l.surface) >= 7.0, "{name}: popover ink vs surface");
            let reset_bg = blend(if l.dark { l.wash(0.08) } else { Color::BLACK.alpha(0.036) }, l.surface);
            assert!(wcag_contrast(l.ink, reset_bg) >= 4.5, "{name}: Reset button ink vs fill");
            let addr_bg = blend(if l.dark { l.wash(0.065) } else { Color::WHITE.alpha(0.68) }, l.frame);
            let badge_bg = blend(if l.dark { l.wash(0.11) } else { color("#171717").alpha(0.055) }, addr_bg);
            assert!(wcag_contrast(l.ink, badge_bg) >= 4.5, "{name}: badge ink vs fill");
        }
    }
}
