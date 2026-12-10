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
    pub border_page: (f32, Color),
    pub border_bar: (f32, Color),
    pub border_notice: (f32, Color),
    pub border_tab: (f32, Color),
    pub shadow_page: Option<(f32, f32, Color)>,
    pub shadow_bar: Option<(f32, f32, Color)>,
    pub shadow_tab: Option<(f32, f32, Color)>,
    pub shadow_notice: Option<(f32, f32, Color)>,
}

pub fn color(hex: &str) -> Color {
    debug_assert!(parse_hex(hex).is_some(), "theme colours are checked when the theme loads");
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

/// A theme `[borders]` line: (width, colour); the line colour when the theme gives none.
fn edge(l: &lointain_core::theme::Line, line: Color) -> (f32, Color) {
    (l.width, if l.color.is_empty() { line } else { color(&l.color) })
}

/// A theme `[shadows]` entry, `None` when it draws nothing (no blur and no offset, or clear).
fn shade(s: &lointain_core::theme::Shade) -> Option<(f32, f32, Color)> {
    let c = color(&s.color);
    (c.a > 0.0 && (s.blur > 0.0 || s.y != 0.0)).then_some((s.y, s.blur, c))
}

impl Look {
    /// The look with `space` (a checked `#…` colour) as the active space's colour.
    pub fn new(t: &Theme, space: &str) -> Look {
        let space = color(space);
        let base = color(&t.colors.frame);
        let line = color(&t.colors.line);
        let mut frame = mix_oklab(base, space, t.colors.tint.clamp(0.0, 1.0));
        if !t.dark() {
            // Keep Air's light ink readable even when a space picks a very dark custom colour (#000).
            let mut lab = frame.to_oklab();
            if lab[0] < 0.72 {
                lab[0] = 0.72;
                frame = Color::from_oklab(lab);
            }
        }
        Look {
            border_page: edge(&t.borders.page, line),
            border_bar: edge(&t.borders.bar, line),
            border_notice: edge(&t.borders.notice, line),
            border_tab: edge(&t.borders.active_tab, line),
            shadow_page: shade(&t.shadows.page),
            shadow_bar: shade(&t.shadows.bar),
            shadow_tab: shade(&t.shadows.active_tab),
            shadow_notice: shade(&t.shadows.notice),
            dark: t.dark(),
            frame,
            surface: color(&t.colors.surface),
            ink: color(&t.colors.ink),
            muted: color(&t.colors.muted),
            line,
            accent: color(&t.colors.accent),
            page: color(&t.colors.page),
            scrim: color(&t.colors.scrim),
            space,
            size: t.font.size,
            t: t.clone(),
        }
    }

    /// A space's colour: the one it picked, else its palette colour.
    pub fn space_of(&self, sp: &lointain_core::Space) -> Color {
        color(sp.color(&self.t))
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
