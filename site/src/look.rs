//! The page's tokens, all from Lointain's bundled default theme (Dusk) through
//! `lointain_core::theme`: the site wears the browser's own colours, radii and motion. Nothing
//! here names a colour of its own; `tests::no_colour_literals` keeps it that way.

use lointain_core::theme::{self, Theme};
use rune::{Color, TextStyle};

/// The theme as Rune colours. Built once per view (a parse of a small TOML string).
#[derive(Clone)]
pub struct Look {
    pub t: Theme,
    /// The window frame, tinted by the first space's colour as the app tints it.
    pub frame: Color,
    /// The page's background: the theme's untinted frame.
    pub bg: Color,
    pub surface: Color,
    pub ink: Color,
    pub muted: Color,
    pub line: Color,
    pub accent: Color,
    /// The page card's fill before a page paints.
    pub page: Color,
    pub scrim: Color,
    pub bar_edge: Color,
    pub bar_shadow: Color,
    pub page_shadow: Color,
}

/// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa` (as the theme checked it) to a Rune colour. Rune's
/// `Color` holds linear channels, so this goes through Rune's own sRGB reader, as the app does
/// (`crates/app/src/look.rs`); only `#rgba` needs spelling out first.
pub fn color(hex: &str) -> Color {
    let long;
    let hex = match hex.strip_prefix('#') {
        Some(h) if h.len() == 4 => {
            long = format!("#{}", h.chars().flat_map(|c| [c, c]).collect::<String>());
            long.as_str()
        }
        _ => hex,
    };
    // A theme that failed its own check never gets here; the frame colour stands in.
    rune::color::hex(hex).or_else(|| rune::color::hex(&Theme::default_theme().colors.frame)).unwrap_or_default()
}

/// Mixes in Oklab, as the app tints its frame.
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let (x, y) = (a.to_oklab(), b.to_oklab());
    Color::from_oklab(std::array::from_fn(|i| x[i] + (y[i] - x[i]) * t))
}

impl Look {
    /// Lointain's default look (kept as `dusk()` until the site redesign replaces it).
    pub fn dusk() -> Look {
        Look::new(Theme::default_theme())
    }

    pub fn new(t: Theme) -> Look {
        let bg = color(&t.colors.frame);
        let line = color(&t.colors.line);
        Look {
            frame: mix(bg, color(t.space_color(0)), t.colors.tint),
            bg,
            surface: color(&t.colors.surface),
            ink: color(&t.colors.ink),
            muted: color(&t.colors.muted),
            line,
            accent: color(&t.colors.accent),
            page: color(&t.colors.page),
            scrim: color(&t.colors.scrim),
            bar_edge: if t.borders.bar.color.is_empty() { line } else { color(&t.borders.bar.color) },
            bar_shadow: color(&t.shadows.bar.color),
            page_shadow: color(&t.shadows.page.color),
            t,
        }
    }

    pub fn space(&self, i: usize) -> Color {
        color(self.t.space_color(i))
    }

    /// The other bundled themes' accents and frames, for the themes feature.
    pub fn bundled() -> Vec<(String, Look)> {
        theme::BUNDLED
            .iter()
            .filter_map(|(_, src)| theme::parse(src).ok())
            .map(|t| (t.name.clone(), Look::new(t)))
            .collect()
    }

    /// The app's own text size (13 in Dusk) scaled up for a page meant to be read.
    pub fn body(&self) -> TextStyle {
        TextStyle::new(16.0, 400.0).lh(26.0)
    }
    pub fn small(&self) -> TextStyle {
        TextStyle::new(13.0, 400.0).lh(20.0)
    }
    /// The app's UI text: its theme size.
    pub fn ui(&self) -> TextStyle {
        TextStyle::new(self.t.font.size, 450.0)
    }
    pub fn ui_strong(&self) -> TextStyle {
        TextStyle::new(self.t.font.size, 600.0)
    }
    pub fn label(&self) -> TextStyle {
        let s = self.t.font.size - 2.0;
        TextStyle::new(s, 650.0).tracking(0.06 * s)
    }
}

/// The page's breakpoints. The tree is the same at every width; only styles change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Bp {
    pub at: u16,
}

impl Bp {
    pub const STEPS: [u16; 3] = [0, 760, 1040];

    pub fn of(width: f32) -> Bp {
        Bp { at: Self::STEPS.iter().rev().copied().find(|&s| width >= f32::from(s)).unwrap_or(0) }
    }
    pub fn phone(self) -> bool {
        self.at < 760
    }
    /// The hero's mock window goes under the text below this.
    pub fn stack(self) -> bool {
        self.at < 1040
    }
    pub fn gutter(self) -> f32 {
        if self.phone() { 16.0 } else { 32.0 }
    }
    pub fn h1(self) -> TextStyle {
        if self.phone() { TextStyle::new(36.0, 600.0).lh(42.0).tracking(-0.9) } else { TextStyle::new(52.0, 600.0).lh(58.0).tracking(-1.6) }
    }
    pub fn h2(self) -> TextStyle {
        if self.phone() { TextStyle::new(24.0, 600.0).lh(32.0).tracking(-0.4) } else { TextStyle::new(30.0, 600.0).lh(38.0).tracking(-0.6) }
    }
    pub fn lede(self) -> TextStyle {
        if self.phone() { TextStyle::new(17.0, 400.0).lh(26.0) } else { TextStyle::new(19.0, 400.0).lh(30.0) }
    }
}

/// The content column's width, before gutters.
pub const CONTENT: f32 = 1120.0;
/// Paragraphs stop here.
pub const MEASURE: f32 = 560.0;
