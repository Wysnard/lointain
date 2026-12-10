//! Who owns the pointer: the browser window (Rune) or the page window over it. Pure, tested;
//! `mac::pointer_moved` applies it.

/// What to do with one pointer move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// The pointer is over the page after this move.
    pub over: bool,
    /// It just went onto the page (`Some(true)`: turn the browser window's cursor rects off and
    /// tell Rune the pointer left) or off it (`Some(false)`: turn them back on, tell Rune it came back).
    pub crossed: Option<bool>,
    /// Drop the move: it is aimed at the browser window while the pointer is over the page.
    pub drop: bool,
}

/// Whether `p` (screen points, bottom-left origin) is inside `r` (x, y, w, h).
pub fn inside(p: (f64, f64), r: [f64; 4]) -> bool {
    p.0 >= r[0] && p.0 < r[0] + r[2] && p.1 >= r[1] && p.1 < r[1] + r[3]
}

/// One move at `at` (screen points), with the page on screen at `page`, `was_over` from the last
/// move, and whether the move is aimed at the browser window.
pub fn step(was_over: bool, at: (f64, f64), page: [f64; 4], aimed_at_browser: bool) -> Step {
    let over = inside(at, page);
    Step { over, crossed: (over != was_over).then_some(over), drop: over && aimed_at_browser }
}

/// An enter, exit or cursor-update event (a tracking area's) at `at`: dropped when it is aimed
/// at the browser window while the pointer is over the page. AppKit answers each exit from one of
/// the browser window's tracking areas by setting the arrow, over the page's own cursor: the
/// hand over a link flickered back to an arrow on every one.
pub fn drop_crossing(at: (f64, f64), page: [f64; 4], aimed_at_browser: bool) -> bool {
    aimed_at_browser && inside(at, page)
}

/// Which of the pages on screen (a split shows two) is under `at`: the one a move, a cursor or a
/// crossing belongs to. `None` off every page.
pub fn pick(at: (f64, f64), pages: &[[f64; 4]]) -> Option<usize> {
    pages.iter().position(|r| inside(at, *r))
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
}
