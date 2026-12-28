//! The horizon: what says "this is Lointain" wherever it is drawn. A ring filled up to its middle,
//! a serif for a page's first title, and a far landscape. How much of it a place may show is in
//! `PLACES`, and nowhere else.

use rune::{Color, El, Family, TextStyle, col, el, row, text};

use crate::Look;

/// The serif of the titles. Gelasio is a free face as wide as Georgia, for where Georgia is not.
pub const SERIF: &str = "Georgia, Gelasio, serif";

/// The ring's line, for a ring one point across: `scripts/icon.swift` draws the app's icon with it.
const LINE: f32 = 1.5 / 20.16;

/// A place where Lointain shows itself, and how much of the horizon it shows.
pub struct Place {
    pub name: &'static str,
    /// How loud it is, in a word.
    pub volume: &'static str,
    pub ring: bool,
    pub serif: bool,
    pub landscape: bool,
    pub about: &'static str,
}

/// Every place, from the loudest to the most quiet.
pub const PLACES: [Place; 6] = [
    Place { name: "Website", volume: "Loud", ring: true, serif: true, landscape: true, about: "It has a few seconds to be remembered. The landscape fills the window." },
    Place { name: "Welcome", volume: "Clear", ring: true, serif: true, landscape: true, about: "The one time the browser introduces itself. It leaves with the last step." },
    Place { name: "Component docs", volume: "Quiet", ring: true, serif: true, landscape: false, about: "The components are what people came to see." },
    Place { name: "Path board", volume: "Quiet", ring: true, serif: true, landscape: false, about: "The pictures of the browser are what people came to see." },
    Place { name: "Empty tab", volume: "Faint", ring: false, serif: false, landscape: true, about: "No web page is open yet. The land fades into the page, under the way to the command bar." },
    Place { name: "Everyday browser", volume: "Silent", ring: false, serif: false, landscape: false, about: "The web page is what people came to see. The Space’s colour is all it wears." },
];

/// The ring filled up to its middle, `size` across: the earth meeting the sky.
pub fn mark(ink: Color, size: f32) -> El {
    let r = size * 0.5;
    // A whole disc in a box of half its height, which cuts it at the horizon.
    let lower = col().size(size, r).clip_rounded(0.0).justify_end().child(el().size(size, size).shrink_by(0.0).radius(r).fill(ink));
    col().size(size, size).shrink_by(0.0).radius(r).border((size * LINE).max(1.0), ink).justify_end().a11y_hidden().child(lower)
}

/// The mark and Lointain's name, for the top of a page. `size` is the name's.
pub fn wordmark(l: &Look, size: f32) -> El {
    let name = text("Lointain").font(serif(size, 700.0).tracking(-0.045 * size)).color(l.ink);
    row().gap(size * 0.32).center_y().child(mark(l.ink, (size * 0.8).round())).child(name)
}

/// A page's first title, `size` tall. What is under it stays in the look's own family.
pub fn title(size: f32) -> TextStyle {
    serif(size, 400.0).tracking(-0.04 * size)
}

fn serif(size: f32, weight: f32) -> TextStyle {
    let t = TextStyle::new(size, weight);
    match Family::try_intern(SERIF) {
        Some(f) => t.family(f),
        None => t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The browser of every day wears none of it, and the landscape shows only where no
    /// web page or component does.
    #[test]
    fn each_place_keeps_to_its_volume() {
        let everyday = PLACES.last().unwrap();
        assert!(everyday.volume == "Silent" && !everyday.ring && !everyday.serif && !everyday.landscape);
        let far: Vec<&str> = PLACES.iter().filter(|p| p.landscape).map(|p| p.name).collect();
        assert_eq!(far, ["Website", "Welcome", "Empty tab"]);
    }
}
