//! Who owns the pointer: the browser window (Rune) or the page window over it. Pure, tested;
//! `mac::pointer_moved` applies it.

/// Which window an AppKit pointer or crossing event was aimed at while a page is on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowRole {
    /// The page window currently under the pointer.
    TargetPage,
    /// The main browser window (Rune chrome) behind the page.
    Browser,
    /// Another tab page window (e.g. the key sibling pane in a split view).
    OtherPage,
    /// A click-through overlay above the page (link status pill, hover preview, drag card).
    ClickThroughOverlay,
    /// An interactive overlay or popup above the page (command bar, toast, peek, menu, dialog).
    InteractiveOverlay,
}

/// Whether a move or crossing aimed at `role` must be dropped while the pointer is over a page.
///
/// The browser window underneath, a sibling split pane that happens to be key, and click-through
/// overlays above the page (whose `WinitView` still carries a tracking rect) must not handle moves
/// or cursor updates over the target page — otherwise AppKit resets the cursor to an arrow over
/// the page's pointing hand. Interactive overlays keep their own events.
pub fn should_drop_over_page(role: WindowRole) -> bool {
    matches!(role, WindowRole::Browser | WindowRole::OtherPage | WindowRole::ClickThroughOverlay)
}

/// Whether the browser window may enable or invalidate its cursor rects.
///
/// While the pointer is over a page (`over_page == true`), Rune's `CursorLeft` handling sees
/// `areCursorRectsEnabled == false` and tries to re-enable cursor rects and force the default
/// arrow cursor. Blocking that while over the page prevents the browser window's cursor rects
/// from coming back and fighting the page's cursor.
pub fn allow_parent_cursor_rects(over_page: bool) -> bool {
    !over_page
}

/// What to do with one pointer move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// The pointer is over the page after this move.
    pub over: bool,
    /// It just went onto the page (`Some(true)`: turn the browser window's cursor rects off and
    /// tell Rune the pointer left) or off it (`Some(false)`: turn them back on, tell Rune it came back).
    pub crossed: Option<bool>,
    /// Drop the move: it is aimed at the browser window, another page, or a click-through overlay
    /// while the pointer is over the page.
    pub drop: bool,
}

/// Whether `p` (screen points, bottom-left origin) is inside `r` (x, y, w, h).
pub fn inside(p: (f64, f64), r: [f64; 4]) -> bool {
    p.0 >= r[0] && p.0 < r[0] + r[2] && p.1 >= r[1] && p.1 < r[1] + r[3]
}

/// One move at `at` (screen points), with the page on screen at `page`, `was_over` from the last
/// move, and the [`WindowRole`] of the window the move was aimed at.
pub fn step_for(was_over: bool, at: (f64, f64), page: [f64; 4], role: WindowRole) -> Step {
    let over = inside(at, page);
    Step { over, crossed: (over != was_over).then_some(over), drop: over && should_drop_over_page(role) }
}

/// One move at `at` (screen points), with the page on screen at `page`, `was_over` from the last
/// move, and whether the move is aimed at the browser window.
pub fn step(was_over: bool, at: (f64, f64), page: [f64; 4], aimed_at_browser: bool) -> Step {
    let role = if aimed_at_browser { WindowRole::Browser } else { WindowRole::TargetPage };
    step_for(was_over, at, page, role)
}

/// An enter, exit or cursor-update event (a tracking area's) at `at`: dropped when it is aimed
/// at the browser window, another page, or a click-through overlay while the pointer is over the
/// page. AppKit answers each exit from one of those tracking areas by setting the arrow, over the
/// page's own cursor: the hand over a link flickered back to an arrow on every one.
pub fn drop_crossing_for(at: (f64, f64), page: [f64; 4], role: WindowRole) -> bool {
    should_drop_over_page(role) && inside(at, page)
}

/// Compatibility wrapper for [`drop_crossing_for`] with `Browser` vs `TargetPage`.
pub fn drop_crossing(at: (f64, f64), page: [f64; 4], aimed_at_browser: bool) -> bool {
    let role = if aimed_at_browser { WindowRole::Browser } else { WindowRole::TargetPage };
    drop_crossing_for(at, page, role)
}

/// Which of the pages on screen (a split shows two) is under `at`: the one a move, a cursor or a
/// crossing belongs to. `None` off every page.
pub fn pick(at: (f64, f64), pages: &[[f64; 4]]) -> Option<usize> {
    pages.iter().position(|r| inside(at, *r))
}

/// Geometry of the hidden-sidebar auto-reveal zones, in parent top-left content-view points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PeekZone {
    /// Outer 7pt trigger edge (`[x, y, w, h]`).
    pub edge: [f64; 4],
    /// Floating peek sidebar card (`[x, y, w, h]`) while visible, else `None`.
    pub card: Option<[f64; 4]>,
    /// Collapsed title-strip sidebar button (`[x, y, w, h]`); hovering keeps peek open.
    pub toggle: [f64; 4],
}

/// Which auto-reveal region the pointer currently occupies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PeekRegion {
    #[default]
    Outside,
    Edge,
    Card,
    Toggle,
}

/// Classifies a pointer at `at` (parent top-left content-view points) against `zone`.
///
/// While any mouse button is held (`buttons_down == true`), the outer edge never triggers a new
/// reveal (`Edge` is suppressed when `card.is_none()`), preventing accidental reveal while
/// dragging or selecting text on the page.
pub fn peek_hit(at: (f64, f64), zone: &PeekZone, buttons_down: bool) -> PeekRegion {
    if let Some(card) = zone.card
        && inside(at, card)
    {
        return PeekRegion::Card;
    }
    if inside(at, zone.toggle) {
        return PeekRegion::Toggle;
    }
    if inside(at, zone.edge) && (!buttons_down || zone.card.is_some()) {
        return PeekRegion::Edge;
    }
    PeekRegion::Outside
}

/// Signals emitted when the pointer moves from `prev` to `next` (leave first, then enter).
/// Returns `(None, None)` when the region did not change so normal mouse motion over a page
/// emits zero events.
pub fn peek_transition(prev: PeekRegion, next: PeekRegion) -> (Option<crate::PeekSignal>, Option<crate::PeekSignal>) {
    use crate::PeekSignal as S;
    if prev == next {
        return (None, None);
    }
    let leave = match prev {
        PeekRegion::Outside => None,
        PeekRegion::Edge => Some(S::EdgeLeave),
        PeekRegion::Card => Some(S::CardLeave),
        PeekRegion::Toggle => Some(S::ToggleLeave),
    };
    let enter = match next {
        PeekRegion::Outside => None,
        PeekRegion::Edge => Some(S::EdgeEnter),
        PeekRegion::Card => Some(S::CardEnter),
        PeekRegion::Toggle => Some(S::ToggleEnter),
    };
    (leave, enter)
}

/// Lifecycle phase of a macOS scroll event, distilled for [`BarScrollLatch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollPhase {
    /// Discrete mouse wheel (no trackpad gesture or momentum phase).
    Discrete,
    /// Trackpad fingers touched down / gesture started (`MayBegin` or `Began`).
    Began,
    /// In-flight gesture or momentum (`Changed`, `Ended` before momentum, `Momentum::Began/Changed`).
    Active,
    /// Gesture cancelled or momentum finished (`Cancelled` or `Momentum::Ended/Cancelled`).
    Ended,
}

/// Decides whether a `ScrollWheel` event on the full-window command-bar/Find overlay should be
/// forwarded to the Chromium page underneath (`true`) or kept by the overlay (`false`).
///
/// Trackpad gestures that begin inside the floating bar card stay latched to the bar until the
/// gesture/momentum finishes, so scrolling the command bar's result list never bleeds into the
/// page underneath. Scrolls outside the bar card over a page are forwarded to Chromium.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BarScrollLatch {
    latched_to_bar: bool,
}

impl BarScrollLatch {
    pub const fn new() -> Self {
        Self { latched_to_bar: false }
    }

    pub fn reset(&mut self) {
        self.latched_to_bar = false;
    }

    /// Returns `true` when the scroll event should be forwarded to the Chromium page under `at`.
    pub fn should_forward(&mut self, at: (f64, f64), card: [f64; 4], over_page: bool, phase: ScrollPhase) -> bool {
        let in_card = inside(at, card);
        let keep_in_bar = match phase {
            ScrollPhase::Discrete => {
                self.latched_to_bar = false;
                in_card
            }
            ScrollPhase::Began => {
                self.latched_to_bar = in_card;
                in_card
            }
            ScrollPhase::Active => self.latched_to_bar || in_card,
            ScrollPhase::Ended => {
                let was = self.latched_to_bar;
                self.latched_to_bar = false;
                was || in_card
            }
        };
        !keep_in_bar && over_page
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PAGE: [f64; 4] = [100.0, 50.0, 800.0, 600.0];

    #[test]
    fn going_onto_the_page_hands_it_the_pointer() {
        assert_eq!(step(false, (500.0, 300.0), PAGE, true), Step { over: true, crossed: Some(true), drop: true });
    }

    #[test]
    fn moves_over_the_page_aimed_at_the_browser_are_dropped_and_the_page_keeps_its_own() {
        assert_eq!(step(true, (500.0, 300.0), PAGE, true), Step { over: true, crossed: None, drop: true });
        assert_eq!(step(true, (500.0, 300.0), PAGE, false), Step { over: true, crossed: None, drop: false });
    }

    #[test]
    fn leaving_the_page_gives_the_browser_its_pointer_back() {
        assert_eq!(step(true, (50.0, 300.0), PAGE, true), Step { over: false, crossed: Some(false), drop: false });
        assert_eq!(step(false, (50.0, 300.0), PAGE, true), Step { over: false, crossed: None, drop: false });
    }

    #[test]
    fn the_browser_windows_crossings_over_the_page_are_dropped() {
        assert!(drop_crossing((500.0, 300.0), PAGE, true), "would set the arrow over the page's hand");
        assert!(!drop_crossing((500.0, 300.0), PAGE, false), "the page's own crossings stay");
        assert!(!drop_crossing((50.0, 300.0), PAGE, true), "off the page the browser window keeps them");
    }

    #[test]
    fn a_split_hands_the_pointer_to_the_page_under_it() {
        let left = [100.0, 50.0, 395.0, 600.0];
        let right = [505.0, 50.0, 395.0, 600.0];
        assert_eq!(pick((300.0, 300.0), &[left, right]), Some(0));
        assert_eq!(pick((700.0, 300.0), &[left, right]), Some(1), "the right pane, not the first one shown");
        assert_eq!(pick((700.0, 300.0), &[right, left]), Some(0), "whatever order the windows come in");
        assert_eq!(pick((500.0, 300.0), &[left, right]), None, "the gap between them is the browser's");
        assert_eq!(pick((300.0, 300.0), &[]), None);
    }

    #[test]
    fn edges() {
        assert!(inside((100.0, 50.0), PAGE), "the page's own corner is on the page");
        assert!(!inside((900.0, 300.0), PAGE), "the right edge is just off it");
        assert!(!inside((500.0, 650.0), PAGE), "the top edge is just off it");
    }

    #[test]
    fn peek_hit_and_transitions_cover_left_right_drag_suppression_and_idle() {
        use crate::PeekSignal as S;
        let left_hidden = PeekZone {
            edge: [0.0, 38.0, 7.0, 815.0],
            card: None,
            toggle: [76.0, 5.5, 27.0, 27.0],
        };
        assert_eq!(peek_hit((3.0, 200.0), &left_hidden, false), PeekRegion::Edge);
        assert_eq!(peek_hit((3.0, 200.0), &left_hidden, true), PeekRegion::Outside, "held button suppresses edge reveal");
        assert_eq!(peek_hit((8.0, 200.0), &left_hidden, false), PeekRegion::Outside);
        assert_eq!(peek_hit((80.0, 15.0), &left_hidden, false), PeekRegion::Toggle);
        assert_eq!(peek_hit((3.0, 20.0), &left_hidden, false), PeekRegion::Outside, "title strip above y=38 is not the edge trigger");

        let right_visible = PeekZone {
            edge: [1273.0, 38.0, 7.0, 979.0],
            card: Some([1022.0, 38.0, 252.0, 979.0]),
            toggle: [76.0, 5.5, 27.0, 27.0],
        };
        // Overlap at x=1273.5 belongs to the floating card first.
        assert_eq!(peek_hit((1273.5, 300.0), &right_visible, false), PeekRegion::Card);
        assert_eq!(peek_hit((1276.0, 300.0), &right_visible, false), PeekRegion::Edge);
        assert_eq!(peek_hit((1021.0, 300.0), &right_visible, false), PeekRegion::Outside);

        assert_eq!(peek_transition(PeekRegion::Outside, PeekRegion::Outside), (None, None));
        assert_eq!(peek_transition(PeekRegion::Outside, PeekRegion::Edge), (None, Some(S::EdgeEnter)));
        assert_eq!(peek_transition(PeekRegion::Edge, PeekRegion::Card), (Some(S::EdgeLeave), Some(S::CardEnter)));
        assert_eq!(peek_transition(PeekRegion::Card, PeekRegion::Outside), (Some(S::CardLeave), None));
        assert_eq!(peek_transition(PeekRegion::Card, PeekRegion::Toggle), (Some(S::CardLeave), Some(S::ToggleEnter)));
    }

    #[test]
    fn bar_scroll_latch_forwards_outside_card_and_latches_bar_gestures() {
        let card = [340.0, 90.0, 600.0, 420.0];
        let mut latch = BarScrollLatch::new();

        // Trackpad scroll starting outside the card over a page forwards through its full lifecycle.
        assert!(latch.should_forward((120.0, 300.0), card, true, ScrollPhase::Began));
        assert!(latch.should_forward((120.0, 300.0), card, true, ScrollPhase::Active));
        assert!(latch.should_forward((120.0, 300.0), card, true, ScrollPhase::Ended));

        // Outside the card but not over a Chromium page (e.g. over the sidebar) never forwards.
        assert!(!latch.should_forward((120.0, 300.0), card, false, ScrollPhase::Began));

        // Trackpad scroll starting inside the bar card stays latched to the bar even if pointer drifts out.
        assert!(!latch.should_forward((500.0, 200.0), card, true, ScrollPhase::Began));
        assert!(!latch.should_forward((120.0, 300.0), card, true, ScrollPhase::Active));
        assert!(!latch.should_forward((120.0, 300.0), card, true, ScrollPhase::Ended));
        // Once ended, a fresh gesture outside the card forwards again.
        assert!(latch.should_forward((120.0, 300.0), card, true, ScrollPhase::Began));

        // Discrete mouse wheel evaluates inside/outside per tick without sticking.
        assert!(!latch.should_forward((500.0, 200.0), card, true, ScrollPhase::Discrete));
        assert!(latch.should_forward((120.0, 300.0), card, true, ScrollPhase::Discrete));
        assert!(!latch.should_forward((120.0, 300.0), card, false, ScrollPhase::Discrete));
    }

    #[test]
    fn click_through_overlays_and_sibling_split_panes_never_steal_cursor_over_page() {
        // Click-through overlays (link status pill, hover preview, drag card) sit above the page
        // with a WinitView tracking rect; their moves and CursorUpdate/MouseExited events over the
        // page must be dropped so they never reset the page's pointing-hand cursor back to an arrow.
        assert_eq!(
            step_for(true, (500.0, 300.0), PAGE, WindowRole::ClickThroughOverlay),
            Step { over: true, crossed: None, drop: true }
        );
        assert!(drop_crossing_for((500.0, 300.0), PAGE, WindowRole::ClickThroughOverlay));

        // In split view, when the sibling pane is key and the pointer moves over the other pane,
        // moves/crossings aimed at the sibling pane must be dropped (and forwarded to TargetPage).
        assert_eq!(
            step_for(true, (500.0, 300.0), PAGE, WindowRole::OtherPage),
            Step { over: true, crossed: None, drop: true }
        );
        assert!(drop_crossing_for((500.0, 300.0), PAGE, WindowRole::OtherPage));

        // Interactive overlays above the page (command bar, toast, peek, nav history, menus)
        // must keep their own moves and cursor updates.
        assert_eq!(
            step_for(true, (500.0, 300.0), PAGE, WindowRole::InteractiveOverlay),
            Step { over: true, crossed: None, drop: false }
        );
        assert!(!drop_crossing_for((500.0, 300.0), PAGE, WindowRole::InteractiveOverlay));
    }

    #[test]
    fn parent_cursor_rects_stay_blocked_while_pointer_is_over_page() {
        // Simulates moving from sidebar onto a link on the page:
        // 1. Entering page disables parent cursor rects.
        let enter = step_for(false, (500.0, 300.0), PAGE, WindowRole::Browser);
        assert_eq!(enter, Step { over: true, crossed: Some(true), drop: true });
        assert!(
            !allow_parent_cursor_rects(enter.over),
            "Rune's CursorLeft must not re-enable parent cursor rects over the page"
        );

        // 2. Subsequent hover moves and click-through status-pill crossings stay over the page
        //    with parent cursor rects blocked.
        let hover = step_for(enter.over, (505.0, 302.0), PAGE, WindowRole::TargetPage);
        assert_eq!(hover, Step { over: true, crossed: None, drop: false });
        assert!(!allow_parent_cursor_rects(hover.over));
        assert!(drop_crossing_for((505.0, 302.0), PAGE, WindowRole::ClickThroughOverlay));

        // 3. Leaving the page re-allows parent cursor rects.
        let leave = step_for(hover.over, (50.0, 300.0), PAGE, WindowRole::Browser);
        assert_eq!(leave, Step { over: false, crossed: Some(false), drop: false });
        assert!(allow_parent_cursor_rects(leave.over));
    }
}
