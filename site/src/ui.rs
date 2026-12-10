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

/// A pill button that is a real `<a href>` link. Touch breakpoints get 44px height.
pub fn button(key: &str, label: &str, href: &str, kind: Button, look: &Look, bp: Bp) -> El {
    let (fill, hover, ink) = match kind {
        Button::Primary => (look.ink, look.ink.alpha(0.84), look.surface),
        Button::Quiet => (look.card, look.wash(0.08), look.ink),
    };
    let h = if bp.stack() { 44.0 } else { 40.0 };
    row().key(key).href(href).h(h).px(18.0).center_y().radius(h / 2.0).fill(fill)
        .hover(hover).press_scale(0.98)
        .child(text(label.to_owned()).font(TextStyle::new(13.5, 500.0)).color(ink))
}

/// A compact pill button for the top navigation bar.
pub fn button_sm(key: &str, label: &str, href: &str, look: &Look, bp: Bp) -> El {
    let h = if bp.stack() { 44.0 } else { 34.0 };
    let px = if bp.stack() { 16.0 } else { 14.0 };
    row().key(key).href(href).h(h).px(px).center_y().radius(h / 2.0).fill(look.ink)
        .hover(look.ink.alpha(0.84)).press_scale(0.98)
        .child(text(label.to_owned()).font(TextStyle::new(13.0, 500.0)).color(look.surface))
}

/// A quiet text link with a comfortable hit target (44px tall on touch viewports).
pub fn link(key: &str, label: &str, href: &str, look: &Look, bp: Bp) -> El {
    let h = if bp.stack() { 44.0 } else { 36.0 };
    row().key(key).href(href).h(h).px(10.0).center_y().radius(8.0).hover(look.wash(0.045)).hover_group()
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
