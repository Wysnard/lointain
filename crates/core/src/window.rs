//! Where the browser window goes at start: the place it had at quit, made to fit the screens
//! there are now. A frame is `[x, y, width, height]` in points, top-left origin, the same
//! coordinates for the frame and every screen's visible area (menu bar and Dock taken out).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Saved {
    pub fn rect(&self) -> [f64; 4] {
        [self.x, self.y, self.width, self.height]
    }
    pub fn from_rect([x, y, width, height]: [f64; 4]) -> Saved {
        Saved { x, y, width, height }
    }
}

fn overlap(a: [f64; 4], b: [f64; 4]) -> f64 {
    let w = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
    let h = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
    if w > 0.0 && h > 0.0 { w * h } else { 0.0 }
}

/// The title bar's height: the strip a person drags a window by.
pub const TITLE: f64 = 38.0;
/// How much of the title bar must be on a screen for the window to count as reachable.
pub const GRAB: f64 = 100.0;

/// Whether a person can still reach `frame` to drag it: a `GRAB`-wide piece of its title bar
/// lies on one of the screens.
pub fn reachable(frame: [f64; 4], screens: &[[f64; 4]]) -> bool {
    let bar = [frame[0], frame[1], frame[2], TITLE.min(frame[3])];
    screens.iter().any(|s| {
        let w = (bar[0] + bar[2]).min(s[0] + s[2]) - bar[0].max(s[0]);
        let top_on = bar[1] >= s[1] && bar[1] + bar[3] <= s[1] + s[3];
        top_on && w >= GRAB.min(frame[2])
    })
}

/// The frame to open at. A saved place a person can still reach (its title bar on a screen)
/// comes back exactly as it was, even hanging off an edge, as macOS allows. Otherwise `saved`
/// is moved and, only if it must, shrunk so it lies wholly on the screen it overlaps most (the
/// first screen when it overlaps none), and no smaller than `min` unless that screen is. `None`
/// with no screens, or a saved frame that is not a real size.
pub fn fit(saved: [f64; 4], screens: &[[f64; 4]], min: (f64, f64)) -> Option<[f64; 4]> {
    if saved.iter().any(|v| !v.is_finite()) || saved[2] <= 0.0 || saved[3] <= 0.0 {
        return None;
    }
    let screens: Vec<[f64; 4]> = screens.iter().copied().filter(|s| s.iter().all(|v| v.is_finite()) && s[2] > 0.0 && s[3] > 0.0).collect();
    let first = *screens.first()?;
    if reachable(saved, &screens) && saved[2] >= min.0 && saved[3] >= min.1 {
        return Some(saved);
    }
    let screen = screens.iter().copied().max_by(|a, b| overlap(saved, *a).total_cmp(&overlap(saved, *b))).filter(|s| overlap(saved, *s) > 0.0).unwrap_or(first);
    let [sx, sy, sw, sh] = screen;
    let w = saved[2].max(min.0).min(sw);
    let h = saved[3].max(min.1).min(sh);
    // min then max, not clamp: rounding can put sx + sw - w a hair under sx, and clamp panics.
    let x = saved[0].min(sx + sw - w).max(sx);
    let y = saved[1].min(sy + sh - h).max(sy);
    Some([x, y, w, h])
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const MIN: (f64, f64) = (720.0, 480.0);
    const LAPTOP: [f64; 4] = [0.0, 25.0, 1512.0, 920.0];
    const LEFT: [f64; 4] = [-2560.0, -300.0, 2560.0, 1415.0];

    fn inside(r: [f64; 4], s: [f64; 4]) -> bool {
        r[0] >= s[0] - 1e-6 && r[1] >= s[1] - 1e-6 && r[0] + r[2] <= s[0] + s[2] + 1e-6 && r[1] + r[3] <= s[1] + s[3] + 1e-6
    }

    #[test]
    fn a_frame_on_screen_comes_back_as_it_was() {
        let f = [100.0, 80.0, 1320.0, 860.0];
        assert_eq!(fit(f, &[LAPTOP], MIN), Some(f));
        let g = [-2000.0, 0.0, 1400.0, 900.0];
        assert_eq!(fit(g, &[LAPTOP, LEFT], MIN), Some(g));
    }

    #[test]
    fn a_frame_on_a_screen_that_is_gone_comes_to_one_that_is_there() {
        let g = [-2000.0, 0.0, 1400.0, 900.0];
        let r = fit(g, &[LAPTOP], MIN).unwrap();
        assert!(inside(r, LAPTOP), "{r:?}");
        assert_eq!((r[2], r[3]), (1400.0, 895.0f64.min(920.0).max(900.0f64.min(920.0))));
    }

    #[test]
    fn a_frame_on_no_screen_opens_on_the_main_one() {
        // The main screen is listed first; a place on a display that is gone goes there, not to
        // whichever other display happens to be last.
        let r = fit([9000.0, 9000.0, 1200.0, 800.0], &[LAPTOP, LEFT], MIN).unwrap();
        assert!(inside(r, LAPTOP), "{r:?}");
    }

    #[test]
    fn half_off_the_edge_stays_where_it_was_left() {
        // Parked hanging off the right and bottom, title bar on screen: macOS allows it, so it
        // comes back exactly there.
        let f = [900.0, 300.0, 1100.0, 700.0];
        assert_eq!(fit(f, &[LAPTOP], MIN), Some(f));
    }

    #[test]
    fn a_title_bar_off_screen_slides_back_on() {
        let r = fit([1450.0, 800.0, 1320.0, 860.0], &[LAPTOP], MIN).unwrap();
        assert!(inside(r, LAPTOP));
        assert_eq!((r[2], r[3]), (1320.0, 860.0));
        let r = fit([100.0, -400.0, 1000.0, 700.0], &[LAPTOP], MIN).unwrap();
        assert!(inside(r, LAPTOP), "a title bar above the screen top cannot be grabbed: {r:?}");
    }

    #[test]
    fn nonsense_is_refused() {
        assert_eq!(fit([f64::NAN, 0.0, 100.0, 100.0], &[LAPTOP], MIN), None);
        assert_eq!(fit([0.0, 0.0, 0.0, 100.0], &[LAPTOP], MIN), None);
        assert_eq!(fit([0.0, 0.0, 800.0, 600.0], &[], MIN), None);
    }

    fn rect(lo: f64, hi: f64) -> impl Strategy<Value = [f64; 4]> {
        (lo..hi, lo..hi, 1.0..4000.0f64, 1.0..3000.0f64).prop_map(|(x, y, w, h)| [x, y, w, h])
    }

    proptest! {
        #[test]
        fn the_frame_always_lands_whole_on_a_present_screen(saved in rect(-10000.0, 10000.0), screens in proptest::collection::vec(rect(-5000.0, 5000.0).prop_map(|[x, y, w, h]| [x, y, w.max(400.0), h.max(300.0)]), 1..4)) {
            let r = fit(saved, &screens, MIN).unwrap();
            // Either kept as it was, because a person can still grab it, or wholly on a screen.
            if r == saved && reachable(saved, &screens) {
                prop_assert!(saved[2] >= MIN.0 && saved[3] >= MIN.1);
                return Ok(());
            }
            let on = screens.iter().find(|s| inside(r, **s));
            prop_assert!(on.is_some(), "{r:?} not inside any of {screens:?}");
            let s = on.unwrap();
            // As big as asked, up to the screen; never under the minimum unless the screen is.
            prop_assert!(r[2] >= MIN.0.min(s[2]) - 1e-6 && r[3] >= MIN.1.min(s[3]) - 1e-6);
            prop_assert!(r[2] <= saved[2].max(MIN.0) + 1e-6 && r[3] <= saved[3].max(MIN.1) + 1e-6);
        }

        #[test]
        fn a_frame_that_fits_is_never_moved(s in rect(-3000.0, 3000.0).prop_map(|[x, y, w, h]| [x, y, w.max(800.0), h.max(600.0)]), fx in 0.0..1.0f64, fy in 0.0..1.0f64, fw in 0.0..1.0f64, fh in 0.0..1.0f64) {
            let w = MIN.0 + (s[2] - MIN.0) * fw;
            let h = MIN.1 + (s[3] - MIN.1) * fh;
            let f = [s[0] + (s[2] - w) * fx, s[1] + (s[3] - h) * fy, w, h];
            prop_assert_eq!(fit(f, &[s], MIN), Some(f));
        }
    }
}
