//! Lointain's design tokens as Rune colours and text styles, shared by the browser
//! (`crates/app`) and the site (`site/`). Wasm-safe: no engine, no Chromium, no native-only
//! dependency, and Rune without its default features.

#![forbid(unsafe_code)]

pub mod agent_pill;
pub mod bar;
pub mod behaviour;
pub mod button;
pub mod card;
pub mod code;
pub mod color_picker;
pub mod dialog;
pub mod dropdown;
pub mod field;
pub mod folder_row;
pub mod horizontal_list;
pub mod icons;
pub mod inputs;
pub mod labels;
mod look;
pub mod menu;
pub mod notice;
pub mod pin_tile;
pub mod popover;
pub mod result_row;
pub mod sidebar;
pub mod space_dot;
pub mod tab_row;
pub mod window_buttons;

pub use look::{Look, ModeTone};

use rune::Color;

/// A checked theme colour (`#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`) as a Rune colour.
pub fn color(hex: &str) -> Color {
    debug_assert!(lointain_core::theme::parse_hex(hex).is_some(), "theme colours are checked when the theme loads");
    // Rune reads #rgb, #rrggbb and #rrggbbaa; a theme may also write #rgba.
    let long;
    let hex = match hex.strip_prefix('#') {
        Some(h) if h.len() == 4 => {
            long = format!("#{}", h.chars().flat_map(|c| [c, c]).collect::<String>());
            long.as_str()
        }
        _ => hex,
    };
    rune::color::hex(hex).unwrap_or(Color { r: 1.0, g: 0.0, b: 1.0, a: 1.0 })
}

/// Mixes in Oklab, so a tint keeps its hue instead of going muddy.
pub fn mix_oklab(a: Color, b: Color, t: f32) -> Color {
    let (x, y) = (a.to_oklab(), b.to_oklab());
    Color::from_oklab(std::array::from_fn(|i| x[i] + (y[i] - x[i]) * t))
}

/// The tight contact shadow right under a floating card (menus, hover preview, sidebar peek,
/// find): 2 pt down, no spread, `blur` wide, paired with the card's wider ambient shadow.
pub fn contact_shadow(blur: f32, color: Color) -> rune::Shadow {
    rune::Shadow { x: 0.0, y: 2.0, blur, spread: 0.0, color, inset: false }
}

/// Draws a theme border or shadow on an element (nothing for a zero width or no shadow).
pub trait Edges: Sized {
    fn edge(self, e: (f32, Color)) -> Self;
    fn shade(self, s: Option<(f32, f32, Color)>) -> Self;
}

impl Edges for rune::El {
    fn edge(self, (w, c): (f32, Color)) -> Self {
        if w > 0.0 { self.border(w, c) } else { self }
    }
    fn shade(self, s: Option<(f32, f32, Color)>) -> Self {
        match s {
            Some((y, blur, c)) => self.shadow(y, blur, c),
            None => self,
        }
    }
}

/// Colour arithmetic for checking WCAG contrast (the palette tests in Air and Private Night).
pub mod wcag {
    use rune::Color;

    /// WCAG 2 contrast ratio between two colours (`1.0..=21.0`), in either order; alpha is ignored,
    /// so [`blend`] a translucent colour over its background first.
    pub fn wcag_contrast(a: Color, b: Color) -> f32 {
        let la = a.luminance();
        let lb = b.luminance();
        let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    /// `fg` drawn over an opaque `bg` at `fg`'s alpha: the opaque colour a reader sees.
    pub fn blend(fg: Color, bg: Color) -> Color {
        Color {
            r: fg.r * fg.a + bg.r * (1.0 - fg.a),
            g: fg.g * fg.a + bg.g * (1.0 - fg.a),
            b: fg.b * fg.a + bg.b * (1.0 - fg.a),
            a: 1.0,
        }
    }
}
