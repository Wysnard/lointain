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

/// What the shared command-bar window (`bar_window`) was last told.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BarOverlayState {
    /// It is up over the pages, with the keys.
    pub up: bool,
    /// It was asked to show before it had a native window to place.
    pub coming: bool,
    /// Whether `Host::ExcludeFromParent(n)` has been sent for the current `bar_window`.
    pub excluded: bool,
    /// Where it was last put, in the browser window.
    pub over: Option<[f64; 4]>,
}

impl BarOverlayState {
    /// It is up, but no longer over the `whole` browser window, which changed size since.
    pub fn outgrown(&self, whole: [f64; 4]) -> bool {
        self.up && self.over != Some(whole)
    }
}

/// What one step of [`step_bar_overlay`] asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BarOverlayEffects {
    /// Make the window (`ensure_overlay`).
    pub ensure_window: bool,
    /// Send `Host::ExcludeFromParent(n)`.
    pub exclude_from_parent: Option<u32>,
    /// Put it over the pages (`true`) or take it away (`false`), with [`place`].
    pub place: Option<bool>,
    /// Come back after this long: its native window is still being made.
    pub wake_after: Option<std::time::Duration>,
}

/// Brings the bar's window to `want`. `window_number` is none until its native window is made, and
/// `refocus` gives it the keys again though it is up.
pub fn step_bar_overlay(st: &mut BarOverlayState, want: bool, has_window: bool, window_number: Option<u32>, refocus: bool) -> BarOverlayEffects {
    let mut fx = BarOverlayEffects::default();
    if !want {
        fx.place = (st.up || st.coming).then_some(false);
        (st.up, st.coming) = (false, false);
        return fx;
    }
    if window_number.is_none() {
        fx.ensure_window = !has_window;
        // Asked once: it is shown to be made, and placed when it is.
        fx.place = (has_window && !st.coming).then_some(true);
        st.coming |= has_window;
        fx.wake_after = Some(std::time::Duration::from_millis(8));
        return fx;
    }
    if !std::mem::replace(&mut st.excluded, true) {
        fx.exclude_from_parent = window_number;
    }
    st.coming = false;
    if !st.up || refocus {
        fx.place = Some(true);
        st.up = true;
    }
    fx
}

/// Places an overlay window at `rect` (points from the browser window's top left) over every page,
/// or takes it away. It never takes the keys. One that is up only moves, unless `raise` puts it back
/// over a page that was just shown. False while its native window is still being made: ask again.
pub fn place(w: &rune::WindowHandle, rect: Option<[f64; 4]>, raise: bool) -> bool {
    if w.window_number().is_none() {
        // Made hidden, it gets its native window the first time it is shown, wherever macOS puts it:
        // nothing of it is seen until it has been put in its own place (the first ⌘T jumped there).
        if rect.is_some() {
            w.set_opacity(0.0, None);
        }
        w.set_visible(rect.is_some());
        return false;
    }
    let placed = w.place_in_parent(rect.map(|r| r.map(|v| v as f32)));
    if placed && raise && rect.is_some() {
        w.raise();
    }
    if placed && rect.is_some() && w.opacity() < 1.0 {
        w.set_opacity(1.0, None);
    }
    placed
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

#[cfg(test)]
mod tests {
    use super::*;

    /// ⌘T pressed again and again: each press puts the window up or takes it away at once, and
    /// nothing is left to happen later.
    #[test]
    fn the_bar_follows_every_press_at_once() {
        let mut st = BarOverlayState::default();
        let first = step_bar_overlay(&mut st, true, true, Some(42), false);
        assert_eq!((first.exclude_from_parent, first.place), (Some(42), Some(true)));
        for _ in 0..50 {
            assert_eq!(step_bar_overlay(&mut st, false, true, Some(42), false), BarOverlayEffects { place: Some(false), ..Default::default() });
            assert_eq!(step_bar_overlay(&mut st, false, true, Some(42), false), BarOverlayEffects::default(), "taken away once");
            assert_eq!(step_bar_overlay(&mut st, true, true, Some(42), false), BarOverlayEffects { place: Some(true), ..Default::default() });
            assert_eq!(step_bar_overlay(&mut st, true, true, Some(42), false), BarOverlayEffects::default(), "put up once");
        }
        assert_eq!(step_bar_overlay(&mut st, true, true, Some(42), true).place, Some(true), "the keys again");
    }

    #[test]
    fn an_open_bar_follows_the_window_into_full_screen() {
        let (small, full) = ([0.0, 0.0, 1320.0, 860.0], [0.0, 0.0, 2560.0, 1080.0]);
        let mut st = BarOverlayState { up: true, over: Some(small), ..Default::default() };
        assert!(!st.outgrown(small), "nothing to do while the window stays as it is");
        assert!(st.outgrown(full));
        st.up = false;
        assert!(!st.outgrown(full), "closed, it is placed when it next opens");
    }

    #[test]
    fn a_bar_closed_and_opened_while_its_window_is_made_still_comes_up() {
        let mut st = BarOverlayState::default();
        assert!(step_bar_overlay(&mut st, true, false, None, false).ensure_window);
        let asked = step_bar_overlay(&mut st, true, true, None, false);
        assert!(asked.place == Some(true) && asked.wake_after.is_some());
        let waits = step_bar_overlay(&mut st, true, true, None, false);
        assert!(waits.place.is_none() && waits.wake_after.is_some(), "asked once");
        assert_eq!(step_bar_overlay(&mut st, false, true, None, false).place, Some(false), "closed, it must not come up later");
        assert_eq!(step_bar_overlay(&mut st, true, true, None, false).place, Some(true));
        let made = step_bar_overlay(&mut st, true, true, Some(99), false);
        assert_eq!((made.exclude_from_parent, made.place), (Some(99), Some(true)));
        assert!(st.up && !st.coming);
    }
}
