//! Small parts: pill buttons, links, tags and hairlines that export as semantic HTML.

use rune::{El, TextStyle, row, text};

use crate::look::{Bp, Look};

#[derive(Clone, Copy, PartialEq)]
pub enum Button {
    /// Near-black pill: the primary action.
    Primary,
    /// Soft grey pill: the quiet secondary action.
    Quiet,
}

/// A pill button that is a real `<a href>` link, with a 44px touch target on every viewport.
pub fn button(key: &str, label: &str, href: &str, kind: Button, look: &Look, _bp: Bp) -> El {
    let (fill, hover, ink) = match kind {
        Button::Primary => (look.ink, look.ink.alpha(0.84), look.surface),
        Button::Quiet => (look.card, look.wash(0.08), look.ink),
    };
    row().key(key).href(href).h(44.0).px(18.0).center_y().radius(22.0).fill(fill)
        .hover(hover).press_scale(0.98)
        .child(text(label.to_owned()).font(TextStyle::new(13.5, 500.0)).color(ink))
}

/// A compact visual pill button (34px) inside a 44px touch target for the top navigation bar.
pub fn button_sm(key: &str, label: &str, href: &str, look: &Look, _bp: Bp) -> El {
    row().key(key).href(href).h(44.0).center_y().press_scale(0.98)
        .child(row().h(34.0).px(14.0).center_y().radius(17.0).fill(look.ink).hover(look.ink.alpha(0.84))
            .child(text(label.to_owned()).font(TextStyle::new(13.0, 500.0)).color(look.surface)))
}

/// A quiet text link with a 44px hit target.
pub fn link(key: &str, label: &str, href: &str, look: &Look, _bp: Bp) -> El {
    row().key(key).href(href).h(44.0).px(10.0).center_y().radius(8.0).hover(look.wash(0.045)).hover_group()
        .child(text(label.to_owned()).font(look.small_medium()).color(look.muted).group_color(look.ink))
}

/// A soft grey pill tag for section eyebrows.
pub fn tag(key: &str, label: &str, look: &Look) -> El {
    row().key(key).h(26.0).px(11.0).center_y().radius(13.0).fill(look.card)
        .child(text(label.to_owned()).font(look.label()).color(look.muted))
}

pub fn hairline(key: &str, look: &Look) -> El {
    rune::el().key(key).w_full().h(1.0).fill(look.wash(0.08)).a11y_hidden()
}
