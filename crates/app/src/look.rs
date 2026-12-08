//! The theme's tokens as Rune colours and styles, built once per view run.

use lointain_core::theme::{Theme, parse_hex};
use rune::{Color, TextStyle};

#[derive(Clone)]
pub struct Look {
    pub t: Theme,
    pub dark: bool,
    pub frame: Color,
    pub surface: Color,
    pub ink: Color,
    pub muted: Color,
    pub line: Color,
    pub accent: Color,
    pub page: Color,
    pub scrim: Color,
    /// The active space's colour.
    pub space: Color,
    pub size: f32,
}

pub fn color(hex: &str) -> Color {
    debug_assert!(parse_hex(hex).is_some(), "theme colours are checked when the theme loads");
    rune::color::hex(hex).unwrap_or(Color { r: 1.0, g: 0.0, b: 1.0, a: 1.0 })
}

impl Look {
    pub fn new(t: &Theme, space_hue: usize) -> Look {
        let space = color(t.space_color(space_hue));
        let base = color(&t.colors.frame);
        Look {
            dark: t.dark(),
            frame: mix_oklab(base, space, t.colors.tint.clamp(0.0, 1.0)),
            surface: color(&t.colors.surface),
            ink: color(&t.colors.ink),
            muted: color(&t.colors.muted),
            line: color(&t.colors.line),
            accent: color(&t.colors.accent),
            page: color(&t.colors.page),
            scrim: color(&t.colors.scrim),
            space,
            size: t.font.size,
            t: t.clone(),
        }
    }

    pub fn space_color(&self, hue: usize) -> Color {
        color(self.t.space_color(hue))
    }

    /// Text at `size` and `weight` in the theme's `[font] family` (the system font when empty).
    pub fn font(&self, size: f32, weight: f32) -> TextStyle {
        let t = TextStyle::new(size, weight);
        match family(&self.t.font.family) {
            Some(f) => t.family(f),
            None => t,
        }
    }

    pub fn body(&self) -> TextStyle {
        self.font(self.size, 450.0)
    }
    pub fn strong(&self) -> TextStyle {
        self.font(self.size, 600.0)
    }
    pub fn small(&self) -> TextStyle {
        self.font(self.size - 1.5, 500.0)
    }
    pub fn label(&self) -> TextStyle {
        self.font(self.size - 2.5, 650.0).tracking(0.06 * (self.size - 2.5))
    }
    pub fn big(&self) -> TextStyle {
        self.font(self.size + 5.0, 500.0).tracking(-0.01 * (self.size + 5.0))
    }

    /// A soft wash of ink for hover and selection.
    pub fn wash(&self, strength: f32) -> Color {
        self.ink.alpha(if self.dark { strength } else { strength * 0.8 })
    }

    /// Text that sits on a filled space colour.
    pub fn on_space(&self) -> Color {
        if self.space.luminance() > 0.45 { color("#121016") } else { Color::WHITE }
    }
}

/// A named family for Rune, which keeps family names for the life of the app: each distinct name
/// is kept once, so editing the theme back and forth does not grow memory.
fn family(name: &str) -> Option<rune::Family> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    thread_local! { static NAMES: RefCell<HashMap<String, &'static str>> = RefCell::new(HashMap::new()); }
    let kept = NAMES.with(|n| *n.borrow_mut().entry(name.to_string()).or_insert_with(|| Box::leak(name.to_string().into_boxed_str())));
    Some(rune::Family::Named(kept))
}

/// Mixes in Oklab, so a tint keeps its hue instead of going muddy.
pub fn mix_oklab(a: Color, b: Color, t: f32) -> Color {
    let (x, y) = (a.to_oklab(), b.to_oklab());
    Color::from_oklab(std::array::from_fn(|i| x[i] + (y[i] - x[i]) * t))
}
