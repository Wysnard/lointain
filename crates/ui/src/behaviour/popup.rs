//! A popup: something that floats by what opened it until it is closed.

use rune::{Align, El, OverlayTarget, Side, Transition, Tx, el};

/// Where a page lets popups float: the root of every window that has one is this target, so a menu
/// is never cut off by the card it opens from.
pub const MENUS: OverlayTarget = OverlayTarget::new("menus");

/// How a popup was closed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// Escape.
    Escape,
    /// A press anywhere else.
    Away,
}

/// Places a card by the element that opened it, over a layer that closes it when it is pressed.
/// The card is keyed `key-menu` and the layer `key-away`.
pub struct Popup {
    key: String,
    anchor: String,
    gap: f32,
    within: String,
    margin: Option<f32>,
}

impl Popup {
    /// Under the element keyed `key`, their left edges in line. It goes over it, or to the side,
    /// where there is no room.
    pub fn under(key: impl Into<String>) -> Self {
        let key = key.into();
        Popup { anchor: key.clone(), key, gap: 4.0, within: String::new(), margin: None }
    }

    /// The key of an element it stays inside, such as half of a split: a web page beside it would
    /// cover the rest. The whole window otherwise.
    pub fn within(mut self, key: impl Into<String>) -> Self {
        self.within = key.into();
        self
    }

    /// How far from the edges it stays.
    pub fn margin(mut self, points: f32) -> Self {
        self.margin = Some(points);
        self
    }

    /// Right on the element, with no gap: for a point that was pressed.
    pub fn touching(mut self) -> Self {
        self.gap = 0.0;
        self
    }

    /// `card` in its place, there at once and gone at once. Mounting and closing it is the
    /// caller's: for a card that takes every press itself, such as a `Menu`.
    pub fn place(self, card: El) -> El {
        let card = card.transition(Transition::none()).anchored_fit(self.anchor, Side::Bottom, Align::Start, self.gap);
        let card = if self.within.is_empty() { card } else { card.anchored_in(self.within) };
        match self.margin {
            Some(m) => card.anchored_margin(m),
            None => card,
        }
    }

    /// `opener` with `card` floating by it. `close` runs for Escape and for a press elsewhere. The
    /// focus goes back to the opener when the card goes with the focus in it.
    pub fn mount<S: 'static>(self, opener: El, card: El, close: impl Fn(&mut S, Why, &mut Tx) + Copy + 'static) -> El {
        let (key, anchor) = (self.key.clone(), self.anchor.clone());
        let card = self
            .place(card)
            .key(format!("{key}-menu"))
            .focus_return(anchor.clone())
            .on_escape(move |s: &mut S, tx: &mut Tx| close(s, Why::Escape, tx));
        let away = el()
            .key(format!("{key}-away"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .anchored_backdrop(anchor)
            .on_press(move |s: &mut S, tx: &mut Tx| close(s, Why::Away, tx));
        opener.portal(MENUS, away).portal(MENUS, card)
    }
}
