//! A popup: something that floats by what opened it until it is closed.

use rune::{El, OverlayTarget, Transition, Tx};
use rune_headless::{Dismiss, FloatingPlacement, Placement};

/// Where a page lets popups float: the root of every window that has one is this target, so a menu
/// is never cut off by the card it opens from.
pub const MENUS: OverlayTarget = OverlayTarget::new("menus");

/// Places a card by the element that opened it, over a layer that closes it when it is pressed.
/// The card is keyed `key-menu` and the layer `key-away`.
pub struct Popup {
    anchor: String,
    anchor_rect: Option<[f32; 4]>,
    place: FloatingPlacement,
}

impl Popup {
    /// Under the element keyed `key`, their left edges in line. It goes over it, or to the side,
    /// where there is no room.
    pub fn under(key: impl Into<String>) -> Self {
        Popup { anchor: key.into(), anchor_rect: None, place: FloatingPlacement::new(Placement::BottomStart).gap(4.0) }
    }

    /// Right at the element keyed `key`, which marks a point that was pressed.
    pub fn at(key: impl Into<String>) -> Self {
        Popup { anchor: key.into(), anchor_rect: None, place: FloatingPlacement::new(Placement::BottomStart).gap(0.0).margin(6.0) }
    }

    /// Places the card relative to an explicit rectangle instead of the anchor element's own
    /// layout rect (e.g. when a sticky header pins the opener while the document is scrolled).
    pub fn from_rect(mut self, rect: [f32; 4]) -> Self {
        self.anchor_rect = Some(rect);
        self
    }

    /// The key of an element it stays inside, such as half of a split: a web page beside it would
    /// cover the rest. The whole window otherwise.
    pub fn within(mut self, key: impl Into<String>) -> Self {
        self.place = self.place.boundary(key);
        self
    }

    /// `card` in its place, there at once and gone at once. Mounting and closing it is the
    /// caller's: for a card that takes every press itself, such as a `Menu`.
    pub fn place(&self, card: El) -> El {
        let card = card.transition(Transition::none());
        match self.anchor_rect {
            Some(rect) => self.place.apply_rect(card, rect),
            None => self.place.apply(card, &self.anchor),
        }
    }

    /// `opener` with `card` floating by it. `close` runs for Escape and for a press elsewhere. The
    /// focus goes back to the opener when the card goes with the focus in it.
    pub fn mount<S: 'static>(self, opener: El, card: El, close: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        let card = self.place(card).key(format!("{}-menu", self.anchor)).focus_return(self.anchor.clone());
        let mut away = Vec::new();
        let card = Dismiss::non_modal_tx(format!("{}-away", self.anchor), close).mount_anchored(card, &self.anchor, &mut away);
        // In a portal each, so neither is cut off by what the opener is in.
        away.into_iter().chain([card]).fold(opener, |opener, layer| opener.portal(MENUS, layer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Key, KeyEvent, Mods, Runtime, el, row};

    struct Shown {
        open: bool,
        at: bool,
    }

    fn view(s: &Shown, _: &mut Cx<Shown>) -> El {
        let opener = el().key("opener").focusable(true).size(40.0, 20.0).on_press(|s: &mut Shown| s.open = true);
        let card = el().key("card").size(100.0, 50.0).child(el().key("in").focusable(true).size(20.0, 20.0));
        let opener = if s.open {
            let popup = if s.at { Popup::at("opener") } else { Popup::under("opener") };
            popup.mount(opener, card, |s: &mut Shown, _| s.open = false)
        } else {
            opener
        };
        let other = el().key("other").focusable(true).size(20.0, 20.0);
        row().size(400.0, 300.0).padding(100.0).child(opener).child(other).overlay_target(MENUS)
    }

    fn focus(rt: &Runtime<Shown>) -> Option<String> {
        rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key)
    }

    fn shown(at: bool) -> Runtime<Shown> {
        let mut rt = Runtime::new(Shown { open: false, at }, view, (400.0, 300.0), Env::new(false, 1.0));
        rt.frame(0.1);
        rt.click("opener");
        // The focus comes from somewhere else, as when a script or a hover opened it.
        for key in ["other", "in"] {
            rt.frame(0.1);
            rt.update(move |_, tx| tx.focus(key, true));
        }
        rt.frame(0.1);
        assert_eq!(focus(&rt).as_deref(), Some("in"));
        rt
    }

    #[test]
    fn it_floats_by_its_opener_and_gives_the_focus_back() {
        for (at, gap) in [(false, 4.0), (true, 0.0)] {
            let mut rt = shown(at);
            let (o, m) = (rt.presented("opener").unwrap().0, rt.presented("opener-menu").unwrap().0);
            assert_eq!([m[0], m[1]], [o[0], o[1] + o[3] + gap]);
            rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
            rt.frame(0.1);
            assert_eq!((rt.state.open, focus(&rt).as_deref()), (false, Some("opener")), "Escape");

            let mut rt = shown(at);
            rt.pointer_move(380.0, 280.0);
            rt.pointer_down(380.0, 280.0);
            rt.pointer_up(380.0, 280.0);
            rt.frame(0.1);
            assert!(!rt.state.open, "a press elsewhere");

            let mut rt = shown(at);
            rt.pointer_move(380.0, 280.0);
            rt.secondary_down(380.0, 280.0);
            rt.frame(0.1);
            rt.secondary_up(380.0, 280.0);
            rt.frame(0.1);
            assert!(!rt.state.open, "a right press elsewhere, as in a menu of the Mac");
        }
    }
}
