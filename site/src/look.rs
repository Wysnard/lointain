//! The page's tokens, all from Lointain's one bundled look (Air) through `lointain_core::theme`:
//! the site wears the browser's own colours, radii and motion. Nothing here names a colour of its
//! own; `tests::no_colour_literals` keeps it that way.

use lointain_core::theme::Theme;
use rune::{Color, TextStyle};

/// Air's design tokens as Rune colours.
#[derive(Clone)]
pub struct Look {
    pub t: Theme,
    /// The demo window frame, tinted by the first space's colour as the app tints it.
    pub frame: Color,
    /// The marketing page's background: pure white (`t.colors.page`).
    pub bg: Color,
    /// Soft warm-grey card fill (`t.colors.frame`, `#F7F7F5`).
    pub card: Color,
    /// Elevated white surface (`t.colors.surface`, `#FFFFFF`).
    pub surface: Color,
    pub ink: Color,
    pub muted: Color,
    pub line: Color,
    pub accent: Color,
    /// The demo window's page card fill (`t.colors.page`).
    pub page: Color,
    pub scrim: Color,
    pub bar_edge: Color,
    pub bar_shadow: Color,
    pub page_shadow: Color,
    pub tab_shadow: Color,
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
    /// Air, Lointain's one bundled look.
    pub fn air() -> Look {
        Look::new(Theme::default_theme())
    }

    pub fn new(t: Theme) -> Look {
        let card = color(&t.colors.frame);
        let bg = color(&t.colors.page);
        let line = color(&t.colors.line);
        Look {
            frame: mix(card, color(t.space_color(0)), t.colors.tint),
            bg,
            card,
            surface: color(&t.colors.surface),
            ink: color(&t.colors.ink),
            muted: color(&t.colors.muted),
            line,
            accent: color(&t.colors.accent),
            page: bg,
            scrim: color(&t.colors.scrim),
            bar_edge: if t.borders.bar.color.is_empty() { line } else { color(&t.borders.bar.color) },
            bar_shadow: color(&t.shadows.bar.color),
            page_shadow: color(&t.shadows.page.color),
            tab_shadow: color(&t.shadows.active_tab.color),
            t,
        }
    }

    /// The `i`th space palette colour.
    pub fn space(&self, i: usize) -> Color {
        color(self.t.space_color(i))
    }

    /// Air's window frame tinted by space `i`'s pastel colour, as the app blends it.
    pub fn frame_for(&self, i: usize) -> Color {
        mix(self.card, self.space(i), self.t.colors.tint)
    }

    /// Soft ink wash for subtle interactive surfaces and borders.
    pub fn wash(&self, alpha: f32) -> Color {
        self.ink.alpha(alpha)
    }

    /// Large, quiet shadow colour for showcase cards and the floating demo window.
    pub fn soft_shadow(&self, alpha: f32) -> Color {
        self.ink.alpha(alpha)
    }

    /// Body copy: Inter 400, comfortable measure.
    pub fn body(&self) -> TextStyle {
        TextStyle::new(15.5, 400.0).lh(25.0)
    }
    pub fn small(&self) -> TextStyle {
        TextStyle::new(13.0, 400.0).lh(20.0)
    }
    pub fn small_medium(&self) -> TextStyle {
        TextStyle::new(13.0, 500.0).lh(20.0)
    }
    /// The app's UI text: its theme size at weight 400.
    pub fn ui(&self) -> TextStyle {
        TextStyle::new(self.t.font.size, 400.0)
    }
    pub fn ui_medium(&self) -> TextStyle {
        TextStyle::new(self.t.font.size, 500.0)
    }
    pub fn ui_strong(&self) -> TextStyle {
        TextStyle::new(self.t.font.size, 600.0)
    }
    /// Eyebrow and section tag text (weight 500, within Inter 400..=600).
    pub fn label(&self) -> TextStyle {
        TextStyle::new(12.0, 500.0).tracking(0.3)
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
    /// Feature text and cards stack below this width.
    pub fn stack(self) -> bool {
        self.at < 1040
    }
    pub fn gutter(self) -> f32 {
        if self.phone() { 16.0 } else { 32.0 }
    }
    /// Modest editorial headline, Inter 500.
    pub fn h1(self) -> TextStyle {
        if self.phone() {
            TextStyle::new(25.0, 500.0).lh(31.0).tracking(-0.6)
        } else {
            TextStyle::new(38.0, 500.0).lh(44.0).tracking(-1.0)
        }
    }
    pub fn h2(self) -> TextStyle {
        if self.phone() {
            TextStyle::new(22.0, 500.0).lh(29.0).tracking(-0.35)
        } else {
            TextStyle::new(26.0, 500.0).lh(33.0).tracking(-0.5)
        }
    }
    pub fn lede(self) -> TextStyle {
        if self.phone() {
            TextStyle::new(15.5, 400.0).lh(24.0)
        } else {
            TextStyle::new(17.0, 400.0).lh(27.0)
        }
    }
}

/// The content column's width, before gutters.
pub const CONTENT: f32 = 1080.0;
/// Paragraphs stop here.
pub const MEASURE: f32 = 540.0;
