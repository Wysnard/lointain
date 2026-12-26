//! Where the person put the agent's pill over the page: one place for every Space, kept across
//! restarts. It is held to the edges it is nearest to, so the card the pill opens into grows away
//! from them, and a window that changes size leaves it where a hand would look for it.
//!
//! Two rules hold whatever is kept and whatever the page's size: the box is wholly over the page
//! (or fills it, where it is larger), and a box dropped somewhere is there on the next frame.
//! Rects are `[x, y, width, height]` in points, top-left origin.

use serde::{Deserialize, Serialize};

/// The least there is between the box and the page's edges.
pub const MARGIN: f32 = 8.0;

/// What of the page the box is held to, from side to side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Across {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Down {
    Top,
    Bottom,
}

/// A place over the page: how far the box is from what it is held to.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub across: Across,
    pub x: f32,
    pub down: Down,
    pub y: f32,
}

impl Place {
    /// The middle of the page's foot, `up` points over its edge: where it is until it is moved.
    pub const fn foot(up: f32) -> Place {
        Place { across: Across::Middle, x: 0.0, down: Down::Bottom, y: up }
    }

    /// The place of a box that is at `rect` over `page`.
    pub fn of(rect: [f32; 4], page: [f32; 4]) -> Place {
        let ([x, y, w, h], [px, py, pw, ph]) = (rect, page);
        let (left, right) = (x - px, px + pw - x - w);
        let (top, bottom) = (y - py, py + ph - y - h);
        // How far its middle is from the page's.
        let off = (left - right) / 2.0;
        let (across, x) = if off.abs() <= pw / 6.0 {
            (Across::Middle, off)
        } else if left < right {
            (Across::Left, left)
        } else {
            (Across::Right, right)
        };
        let (down, y) = if top < bottom { (Down::Top, top) } else { (Down::Bottom, bottom) };
        Place { across, x, down, y }
    }

    /// This place for a box that is now at `rect`: still held to the same edges, however far.
    pub fn moved_to(self, rect: [f32; 4], page: [f32; 4]) -> Place {
        let ([x, y, w, h], [px, py, pw, ph]) = (rect, page);
        let (left, right) = (x - px, px + pw - x - w);
        let x = match self.across {
            Across::Left => left,
            Across::Middle => (left - right) / 2.0,
            Across::Right => right,
        };
        Place { x, y: if self.down == Down::Top { y - py } else { py + ph - y - h }, ..self }
    }

    /// Where a box of `size` is over `page`.
    pub fn rect(self, size: [f32; 2], page: [f32; 4]) -> [f32; 4] {
        let ([w, h], [px, py, pw, ph]) = (size, page);
        let x = match self.across {
            Across::Left => px + self.x,
            Across::Middle => px + (pw - w) / 2.0 + self.x,
            Across::Right => px + pw - self.x - w,
        };
        let y = match self.down {
            Down::Top => py + self.y,
            Down::Bottom => py + ph - self.y - h,
        };
        within([x, y, w, h], page)
    }

    /// This place, if it is one: a file can say anything.
    pub fn sound(self) -> Option<Place> {
        (self.x.is_finite() && self.y.is_finite()).then_some(self)
    }
}

/// `rect` moved as little as it takes to be over `page`, with `MARGIN` around it.
pub fn within(rect: [f32; 4], page: [f32; 4]) -> [f32; 4] {
    let fit = |at: f32, size: f32, from: f32, room: f32| {
        // With no room for the margin on both sides, what room there is is shared.
        let margin = MARGIN.min((room - size) / 2.0).max(0.0);
        at.min(from + room - size - margin).max(from + margin)
    };
    let ([x, y, w, h], [px, py, pw, ph]) = (rect, page);
    [fit(x, w, px, pw), fit(y, h, py, ph), w, h]
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGES: [[f32; 4]; 4] = [[252.0, 8.0, 1060.0, 840.0], [8.0, 38.0, 704.0, 434.0], [0.0, 0.0, 500.0, 300.0], [252.0, 8.0, 2300.0, 1400.0]];
    const PILL: [f32; 2] = [420.0, 42.0];
    const CARD: [f32; 2] = [640.0, 380.0];

    fn inside([x, y, w, h]: [f32; 4], [px, py, pw, ph]: [f32; 4]) -> bool {
        const E: f32 = 0.01;
        x >= px - E && y >= py - E && (x + w <= px + pw + E || w > pw) && (y + h <= py + ph + E || h > ph)
    }

    /// Every place a grid of drops makes, past the page's edges too.
    fn drops(page: [f32; 4]) -> impl Iterator<Item = [f32; 4]> {
        (-2..=22).flat_map(move |i| (-2..=22).map(move |j| within([page[0] + page[2] * i as f32 / 20.0, page[1] + page[3] * j as f32 / 20.0, PILL[0], PILL[1]], page)))
    }

    #[test]
    fn it_stays_where_it_is_dropped_and_in_view_on_any_page() {
        for page in PAGES {
            for at in drops(page) {
                assert!(inside(at, page), "{at:?} in {page:?}");
                let place = Place::of(at, page);
                if place.across != Across::Middle {
                    assert!(place.x * 2.0 + PILL[0] <= page[2] + 0.01, "held to the side it is nearest to: {place:?} in {page:?}");
                }
                let back = place.rect(PILL, page);
                assert!(at.iter().zip(back).all(|(a, b)| (a - b).abs() < 0.01), "dropped at {at:?}, it is at {back:?}: {place:?}");
                for other in PAGES {
                    for size in [PILL, CARD, [660.0, 42.0], [200.0, 42.0]] {
                        let r = place.rect(size, other);
                        assert!(inside(r, other), "{place:?} {size:?} in {other:?}: {r:?}");
                    }
                }
                // A window made small and large again leaves it where it was.
                let saved: Place = serde_json::from_str(&serde_json::to_string(&place).unwrap()).unwrap();
                assert_eq!(saved, place);
            }
        }
    }

    /// The card opened from the pill, dragged and made small: its line is at the corner it came from.
    #[test]
    fn a_card_that_is_moved_keeps_the_corner_it_opened_from() {
        let page = PAGES[0];
        for at in drops(page) {
            let place = Place::of(at, page);
            let card = place.rect(CARD, page);
            for by in [[10.0, 0.0], [-300.0, 40.0], [5000.0, -5000.0]] {
                let to = within([card[0] + by[0], card[1] + by[1], CARD[0], CARD[1]], page);
                let moved = place.moved_to(to, page);
                assert_eq!((moved.across, moved.down), (place.across, place.down));
                let back = moved.rect(CARD, page);
                assert!(to.iter().zip(back).all(|(a, b)| (a - b).abs() < 0.01), "dropped at {to:?}, it is at {back:?}");
                let pill = moved.rect(PILL, page);
                assert!(pill[0] >= to[0] - 0.01 && pill[0] + pill[2] <= to[0] + to[2] + 0.01 && pill[1] >= to[1] - 0.01 && pill[1] + pill[3] <= to[1] + to[3] + 0.01, "{pill:?} in {to:?}");
            }
        }
    }

    #[test]
    fn with_no_room_for_the_margin_what_there_is_is_shared() {
        let tight = [100.0, 100.0, PILL[0] + 6.0, PILL[1] + 2.0];
        for at in [[0.0, 0.0], [900.0, 900.0]] {
            assert_eq!(within([at[0], at[1], PILL[0], PILL[1]], tight), [103.0, 101.0, PILL[0], PILL[1]]);
        }
    }

    /// The card grows away from the edge the pill is near: that edge does not move while there is
    /// room, however tall the card gets.
    #[test]
    fn the_card_grows_away_from_the_nearest_edge() {
        let page = PAGES[0];
        for at in drops(page) {
            let place = Place::of(at, page);
            for tall in [120.0, 260.0, 400.0] {
                let card = place.rect([PILL[0], tall], page);
                let (top, bottom) = (at[1], at[1] + at[3]);
                if at[1] - page[1] < page[1] + page[3] - bottom {
                    assert!((card[1] - top).abs() < 0.01, "down from {at:?}: {card:?}");
                } else {
                    assert!((card[1] + card[3] - bottom).abs() < 0.01, "up from {at:?}: {card:?}");
                }
            }
        }
    }

    #[test]
    fn until_it_is_moved_it_is_in_the_middle_of_the_pages_foot() {
        assert_eq!(Place::foot(24.0).rect(PILL, PAGES[0]), [572.0, 782.0, 420.0, 42.0]);
        assert_eq!(Place { x: f32::NAN, ..Place::foot(24.0) }.sound(), None);
        assert_eq!(Place { y: f32::INFINITY, ..Place::foot(24.0) }.sound(), None);
        assert_eq!(Place::foot(24.0).sound(), Some(Place::foot(24.0)));
    }
}
