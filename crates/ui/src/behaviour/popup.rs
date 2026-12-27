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
    place: FloatingPlacement,
}

impl Popup {
    /// Under the element keyed `key`, their left edges in line. It goes over it, or to the side,
    /// where there is no room.
    pub fn under(key: impl Into<String>) -> Self {
        Popup { anchor: key.into(), place: FloatingPlacement::new(Placement::BottomStart).gap(4.0) }
    }

    /// Right at the element keyed `key`, which marks a point that was pressed.
    pub fn at(key: impl Into<String>) -> Self {
        Popup { anchor: key.into(), place: FloatingPlacement::new(Placement::BottomStart).gap(0.0).margin(6.0) }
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
        self.place.apply(card.transition(Transition::none()), &self.anchor)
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
