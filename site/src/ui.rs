//! Small parts: buttons and links that are real `<a href>` in the mirror and the export.

use rune::{El, row, text};

use crate::look::Look;

#[derive(Clone, Copy, PartialEq)]
pub enum Button {
    /// The theme's accent: the main action.
    Primary,
    /// A raised surface with a hairline.
    Quiet,
}

/// A pill button that is a link.
pub fn button(key: &str, label: &str, href: &str, kind: Button, look: &Look) -> El {
    let (fill, ink) = match kind {
        Button::Primary => (look.accent, look.bg),
        Button::Quiet => (look.surface, look.ink),
    };
    let b = row().key(key).href(href).h(42.0).px(18.0).center_y().radius(21.0).fill(fill)
        .hover(fill.alpha(0.85)).press_scale(0.98);
    let b = if kind == Button::Quiet { b.border(1.0, look.line) } else { b };
    b.child(text(label.to_owned()).font(rune::TextStyle::new(14.0, 600.0)).color(ink))
}

/// A quiet text link.
pub fn link(key: &str, label: &str, href: &str, look: &Look) -> El {
    row().key(key).href(href).hover_group()
        .child(text(label.to_owned()).font(look.small()).color(look.muted).group_color(look.ink))
}

pub fn hairline(key: &str, look: &Look) -> El {
    rune::el().key(key).w_full().h(1.0).fill(look.line).a11y_hidden()
}
