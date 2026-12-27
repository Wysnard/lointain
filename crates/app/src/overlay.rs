//! The command bar's window: a borderless, transparent Rune window that sits over the browser
//! window, above the page, so the system material can blur the live page behind the bar.

pub const KEY: &str = "command-bar";
pub const DRAG_KEY: &str = "drag-overlay";
pub const HOVER_KEY: &str = "hover-preview";
pub const STATUS_KEY: &str = "link-status";
pub const TOAST_KEY: &str = "toast-overlay";
pub const PEEK_KEY: &str = "sidebar-peek";
pub const PREVIEW_KEY: &str = "link-preview";
pub const QUICK_WINDOW_KEY: &str = "quick-preview";
pub const NAV_HISTORY_KEY: &str = "nav-history";
pub const AGENT_KEY: &str = "agent-pill";
pub const REPORT_KEY: &str = "report-card";

/// How long after hiding the command bar overlay natively (`Host::Overlay(n, false)`) we wait
/// before sending Rune's asynchronous `WindowHandle::hide()`. Deferring `w.hide()` prevents
/// rapid `Cmd+T` open/close/reopen bursts from racing a late async `Panel::hide()` (`orderOut` +
/// `alpha = 0` + `ignoresMouseEvents = true` + `first_frame` stall) against a synchronous reopen.
pub const BAR_HIDE_GRACE_SECS: f64 = 0.20;

/// Pure state machine for the shared command-bar overlay window (`bar_window`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BarOverlayState {
    /// Whether `Host::Overlay(n, true)` is currently active (attached above pages & key).
    pub shown_native: bool,
    /// Whether Rune's `WindowHandle` is currently in its shown state (`w.show()` sent, `w.hide()` not yet sent).
    pub rune_shown: bool,
    /// Virtual clock deadline (seconds) to send `w.hide()` once closed (`NaN` until stamped by `poll`).
    pub hide_due: Option<f64>,
    /// True when `want` was true while `bar_window` had no `window_number()` yet.
    pub pending_show: bool,
    /// Whether `Host::ExcludeFromParent(n)` has been sent for the current `bar_window`.
    pub excluded: bool,
}

/// Side effects requested by one step of [`step_bar_overlay`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BarOverlayEffects {
    /// Request lazy creation of `Overlay::Bar` (`ensure_overlay`).
    pub ensure_window: bool,
    /// Call `w.show()` on `bar_window`.
    pub rune_show: bool,
    /// Call `w.focus()` on `bar_window`.
    pub rune_focus: bool,
    /// Call `w.hide()` on `bar_window`.
    pub rune_hide: bool,
    /// Call `Host::ExcludeFromParent(n)`.
    pub exclude_from_parent: Option<u32>,
    /// Call `Host::Overlay(n, visible)`.
    pub host_overlay: Option<(u32, bool)>,
    /// Wake `poll` after this delay to complete a pending show or deferred `w.hide()`.
    pub wake_after: Option<std::time::Duration>,
}

/// Advances [`BarOverlayState`] toward `want` visibility.
///
/// - `has_window`: whether `State::bar_window` is `Some(_)`.
/// - `window_number`: `bar_window.and_then(|w| w.window_number())`.
/// - `clock`: `Some(clock)` when called from `poll`, `None` when called from an immediate handler.
/// - `native_visible`: `engine.overlay_visible(n)` when `shown_native` is true (detects a late
///   async `Panel::hide()` clobbering a reopen right on the grace boundary).
/// - `force_refocus`: true when `settle_focus` wants to re-assert key focus on an already-shown bar.
pub fn step_bar_overlay(
    st: &mut BarOverlayState,
    want: bool,
    has_window: bool,
    window_number: Option<u32>,
    clock: Option<f64>,
    native_visible: bool,
    force_refocus: bool,
) -> BarOverlayEffects {
    let mut fx = BarOverlayEffects::default();
    if want {
        st.hide_due = None;
        if !has_window {
            fx.ensure_window = true;
            st.pending_show = true;
            fx.wake_after = Some(std::time::Duration::from_millis(8));
            return fx;
        }
        let was_rune_shown = st.rune_shown;
        if !st.rune_shown {
            st.rune_shown = true;
            fx.rune_show = true;
        }
        if let Some(n) = window_number {
            st.pending_show = false;
            if !st.excluded {
                st.excluded = true;
                fx.exclude_from_parent = Some(n);
            }
            if !st.shown_native || !native_visible || force_refocus {
                fx.host_overlay = Some((n, true));
                st.shown_native = true;
                if !was_rune_shown || !native_visible {
                    fx.rune_focus = true;
                }
            }
        } else {
            st.pending_show = true;
            fx.wake_after = Some(std::time::Duration::from_millis(8));
        }
        return fx;
    }

    st.pending_show = false;
    if st.shown_native {
        if let Some(n) = window_number {
            fx.host_overlay = Some((n, false));
        }
        st.shown_native = false;
    }
    if st.rune_shown {
        match (st.hide_due, clock) {
            (None, Some(c)) => {
                st.hide_due = Some(c + BAR_HIDE_GRACE_SECS);
                fx.wake_after = Some(std::time::Duration::from_secs_f64(BAR_HIDE_GRACE_SECS));
            }
            (None, None) => {
                st.hide_due = Some(f64::NAN);
                fx.wake_after = Some(std::time::Duration::from_secs_f64(BAR_HIDE_GRACE_SECS));
            }
            (Some(due), Some(c)) if due.is_nan() => {
                st.hide_due = Some(c + BAR_HIDE_GRACE_SECS);
                fx.wake_after = Some(std::time::Duration::from_secs_f64(BAR_HIDE_GRACE_SECS));
            }
            (Some(due), Some(c)) if c >= due => {
                st.hide_due = None;
                st.rune_shown = false;
                fx.rune_hide = true;
            }
            (Some(due), Some(c)) => {
                fx.wake_after = Some(std::time::Duration::from_secs_f64((due - c).max(0.008)));
            }
            (Some(_), None) => {}
        }
    }
    fx
}

pub fn show(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, visible: bool) {
    if visible {
        w.show();
    }
    if let Some(n) = w.window_number() {
        engine.host(lointain_engine::seam::Host::Overlay(n, visible));
    }
    if visible {
        w.focus();
    } else {
        w.hide();
    }
}

/// Shows or hides the click-through drag overlay above every page window without taking focus.
/// Returns whether the native overlay window was already created and attached.
pub fn show_drag(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, visible: bool) -> bool {
    if visible {
        w.show();
    }
    let attached = if let Some(n) = w.window_number() {
        engine.host(lointain_engine::seam::Host::DragOverlay(n, visible));
        true
    } else {
        false
    };
    if !visible {
        w.hide();
    }
    attached
}

/// Shows or hides the click-through hover preview overlay above every page window without taking
/// keyboard focus. Returns whether the native overlay window was already created and attached.
pub fn show_hover(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, visible: bool) -> bool {
    if visible {
        w.show();
    }
    let attached = if let Some(n) = w.window_number() {
        engine.host(lointain_engine::seam::Host::HoverOverlay(n, visible));
        true
    } else {
        false
    };
    if !visible {
        w.hide();
    }
    attached
}

/// Shows or hides the click-through link-status overlay above every page window without taking
/// keyboard focus. Returns whether the native overlay window was already created and attached.
pub fn show_status(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, visible: bool) -> bool {
    if visible {
        w.show();
    }
    let attached = if let Some(n) = w.window_number() {
        engine.host(lointain_engine::seam::Host::StatusOverlay(n, visible));
        true
    } else {
        false
    };
    if !visible {
        w.hide();
    }
    attached
}

/// Shows (or hides) the non-activating toast overlay window tightly framed over `rect` (top-left
/// content-view coordinates), without ever stealing keyboard focus.
pub fn show_toast(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, rect: Option<[f64; 4]>) -> bool {
    if rect.is_some() {
        w.show();
    }
    let attached = if let Some(n) = w.window_number() {
        engine.host(lointain_engine::seam::Host::ToastOverlay(n, rect));
        true
    } else {
        false
    };
    if rect.is_none() {
        w.hide();
    }
    attached
}

/// Shows (or hides) the agent's window over `rect`, as [`show_toast`] does the notice's. One that is
/// up only moves, unless it is to be put back over a page that was just shown (`raise`).
pub fn show_agent(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, rect: Option<[f64; 4]>, raise: bool) -> bool {
    if rect.is_some() && raise {
        w.show();
    }
    let n = w.window_number();
    if let Some(window) = n {
        engine.host(lointain_engine::seam::Host::AgentOverlay { window, rect, raise });
    }
    if rect.is_none() {
        w.hide();
    }
    n.is_some()
}

/// Shows (or hides) the non-activating interactive sidebar peek panel tightly framed over `rect`
/// (top-left content-view coordinates) above every CEF page window, without stealing keyboard focus.
pub fn show_peek(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, rect: Option<[f64; 4]>) -> bool {
    if rect.is_some() {
        w.show();
    }
    let attached = if let Some(n) = w.window_number() {
        engine.host(lointain_engine::seam::Host::PeekOverlay(n, rect));
        true
    } else {
        false
    };
    if rect.is_none() {
        w.hide();
    }
    attached
}

/// Shows (or hides) the in-app Link Preview overlay above every normal CEF page window at `rect`
/// (top-left content-view coordinates of the browser window).
pub fn show_preview_overlay(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, rect: Option<[f64; 4]>) -> Option<u32> {
    if rect.is_some() {
        w.show();
    }
    let win_num = w.window_number();
    if let Some(n) = win_num {
        engine.host(lointain_engine::seam::Host::PreviewOverlay(n, rect));
    }
    if rect.is_none() {
        w.hide();
    }
    win_num
}

/// Shows (or hides) the standalone lightweight browser window for external macOS HTTP(S) URLs.
pub fn show_quick_window(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, rect: Option<[f64; 4]>) -> Option<u32> {
    if rect.is_some() {
        w.show();
    }
    let win_num = w.window_number();
    if let Some(n) = win_num {
        engine.host(lointain_engine::seam::Host::QuickWindow(n, rect));
    }
    if rect.is_none() {
        w.hide();
    }
    win_num
}

/// Shows (or hides) the non-activating interactive Back/Forward history popover tightly framed
/// over `rect` (top-left content-view coordinates) above every CEF page window, without stealing
/// keyboard focus.
pub fn show_nav_history(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, rect: Option<[f64; 4]>) -> bool {
    if rect.is_some() {
        w.show();
    }
    let attached = if let Some(n) = w.window_number() {
        engine.host(lointain_engine::seam::Host::NavHistoryOverlay(n, rect));
        true
    } else {
        false
    };
    if rect.is_none() {
        w.hide();
    }
    attached
}

#[cfg(test)]
mod bar_overlay_tests {
    use super::*;

    #[test]
    fn rapid_cmd_t_spam_never_fires_async_rune_hide_between_toggles() {
        let mut st = BarOverlayState::default();
        let mut clock = 1.0;

        // First open: window exists with number 42 -> rune_show + exclude + host_overlay(true) + rune_focus.
        let fx = step_bar_overlay(&mut st, true, true, Some(42), Some(clock), true, false);
        assert!(fx.rune_show && fx.rune_focus && !fx.rune_hide);
        assert_eq!(fx.exclude_from_parent, Some(42));
        assert_eq!(fx.host_overlay, Some((42, true)));
        assert!(st.shown_native && st.rune_shown && st.hide_due.is_none());

        // Spam 50 rapid close/open pairs at 30ms intervals (< BAR_HIDE_GRACE_SECS = 200ms).
        for _ in 0..50 {
            clock += 0.03;
            let close_fx = step_bar_overlay(&mut st, false, true, Some(42), Some(clock), true, false);
            assert_eq!(close_fx.host_overlay, Some((42, false)), "close must detach/orderOut natively right away");
            assert!(!close_fx.rune_hide, "close must defer async w.hide() during spam window");
            assert!(!st.shown_native && st.rune_shown && st.hide_due.is_some());
            // A frame drawn before the reopen is still inside the grace.
            clock += 0.015;
            assert!(!step_bar_overlay(&mut st, false, true, Some(42), Some(clock), true, false).rune_hide, "hidden before the grace is over");

            clock += 0.015;
            let open_fx = step_bar_overlay(&mut st, true, true, Some(42), Some(clock), true, false);
            assert_eq!(open_fx.host_overlay, Some((42, true)), "reopen must attach/orderIn natively right away");
            assert!(!open_fx.rune_show && !open_fx.rune_hide, "Rune window stayed warm; no async show/hide race");
            assert!(st.shown_native && st.rune_shown && st.hide_due.is_none());
        }

        // Final close, then wait past BAR_HIDE_GRACE_SECS -> w.hide() fires cleanly once.
        clock += 0.03;
        let close_fx = step_bar_overlay(&mut st, false, true, Some(42), Some(clock), true, false);
        assert!(!close_fx.rune_hide);
        clock += BAR_HIDE_GRACE_SECS + 0.01;
        let settle_fx = step_bar_overlay(&mut st, false, true, Some(42), Some(clock), true, false);
        assert!(settle_fx.rune_hide, "after grace period, w.hide() stops Rune pacing");
        assert!(!st.rune_shown && st.hide_due.is_none());
    }

    #[test]
    fn lazy_window_close_and_reopen_before_window_number_still_shows_when_ready() {
        let mut st = BarOverlayState::default();
        // Open when no bar_window exists yet.
        let fx1 = step_bar_overlay(&mut st, true, false, None, None, true, false);
        assert!(fx1.ensure_window && st.pending_show);
        // Window handle exists, window_number still None.
        let fx2 = step_bar_overlay(&mut st, true, true, None, Some(1.0), true, false);
        assert!(fx2.rune_show && fx2.host_overlay.is_none() && st.pending_show);
        // Close before window_number resolves.
        let _ = step_bar_overlay(&mut st, false, true, None, Some(1.02), true, false);
        assert!(!st.pending_show);
        // Reopen STILL before window_number resolves -> pending_show MUST be re-armed!
        let fx3 = step_bar_overlay(&mut st, true, true, None, Some(1.04), true, false);
        assert!(st.pending_show && fx3.wake_after.is_some());
        // Native window number arrives -> Host::Overlay(99, true) fires!
        let fx4 = step_bar_overlay(&mut st, true, true, Some(99), Some(1.05), true, false);
        assert_eq!(fx4.exclude_from_parent, Some(99));
        assert_eq!(fx4.host_overlay, Some((99, true)));
        assert!(!st.pending_show && st.shown_native);
    }

    #[test]
    fn late_async_panel_hide_clobber_is_self_healed_on_poll() {
        let mut st = BarOverlayState::default();
        let _ = step_bar_overlay(&mut st, true, true, Some(77), Some(1.0), true, false);
        assert!(st.shown_native);
        // Simulate a late async Panel::hide() leaving the native window invisible/detached.
        let heal = step_bar_overlay(&mut st, true, true, Some(77), Some(1.01), false, false);
        assert_eq!(heal.host_overlay, Some((77, true)), "poll must re-assert Host::Overlay(true) if native window was hidden");
        assert!(heal.rune_focus);
    }
}
