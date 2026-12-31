//! The page's tokens, all from Lointain's one bundled look (Air) through `lointain_core::theme`:
//! the site wears the browser's own colours, radii and motion. Nothing here names a colour of its
//! own; `tests::no_colour_literals` keeps it that way. The hex reading and colour mixing come
//! from `lointain_ui`, the tokens crate the browser uses.

use lointain_core::theme::Theme;
use rune::{Color, TextStyle};

/// Air's design tokens as Rune colours.
#[derive(Clone)]
pub struct Look {
    pub t: Theme,
    /// The demo window frame, tinted by the first space's colour as the app tints it.
    pub frame: Color,
    // The theme's own roles (`Colors`, crates/core/src/derive.rs), for a grey Space.
    pub background: Color,
    pub sidebar: Color,
    pub card: Color,
    pub foreground: Color,
    pub muted_foreground: Color,
    pub quiet: Color,
    pub primary: Color,
    pub primary_foreground: Color,
    pub secondary: Color,
    pub accent: Color,
    pub selected: Color,
    pub border: Color,
    pub scrim: Color,
    pub page_shadow: Color,
    pub tab_shadow: Color,
}

// Hex to colour, shared with the browser so both read the theme alike.
pub use lointain_ui::{color, paint};

impl Look {
    /// Air, Lointain's one bundled look.
    pub fn air() -> Look {
        Look::new(Theme::default_theme())
    }

    pub fn new(t: Theme) -> Look {
        let c = &t.colors;
        Look {
            frame: lointain_ui::Look::new(&t, t.space_color(0)).sidebar,
            background: paint(c.background),
            sidebar: paint(c.sidebar),
            card: paint(c.card),
            foreground: paint(c.foreground),
            muted_foreground: paint(c.muted_foreground),
            quiet: paint(c.quiet),
            primary: paint(c.primary),
            primary_foreground: paint(c.primary_foreground),
            secondary: paint(c.secondary),
            accent: paint(c.accent),
            selected: paint(c.selected),
            border: paint(c.border),
            scrim: paint(t.colors.scrim),
            page_shadow: paint(t.shadows.page.color),
            tab_shadow: paint(t.shadows.active_tab.color),
            t,
        }
    }

    /// The `i`th space palette colour.
    pub fn space(&self, i: usize) -> Color {
        color(self.t.space_color(i))
    }

    /// The browser's own look with space `i`'s colour active: what the shared sidebar and bar
    /// pieces (`lointain_ui::sidebar`, `lointain_ui::bar`) draw with.
    pub fn browser(&self, i: usize) -> lointain_ui::Look {
        lointain_ui::Look::new(&self.t, self.t.space_color(i))
    }

    /// Air's window frame tinted by space `i`'s colour, exactly as the browser tints it (the
    /// colour first eased to a pastel wash).
    pub fn frame_for(&self, i: usize) -> Color {
        self.browser(i).sidebar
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
        TextStyle::new(self.t.font.detail, 400.0)
    }
    pub fn ui_medium(&self) -> TextStyle {
        TextStyle::new(self.t.font.detail, 500.0)
    }
    pub fn ui_strong(&self) -> TextStyle {
        TextStyle::new(self.t.font.detail, 600.0)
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
    pub const STEPS: [u16; 4] = [0, 360, 760, 1040];

    pub fn of(width: f32) -> Bp {
        Bp { at: Self::STEPS.iter().rev().copied().find(|&s| width >= f32::from(s)).unwrap_or(0) }
    }
    /// Extra-narrow fold phones (< 360px).
    pub fn narrow(self) -> bool {
        self.at < 360
    }
    pub fn phone(self) -> bool {
        self.at < 760
    }
    /// Feature text and cards stack below this width.
    pub fn stack(self) -> bool {
        self.at < 1040
    }
    pub fn gutter(self) -> f32 {
        if self.narrow() { 12.0 } else if self.phone() { 16.0 } else { 32.0 }
    }
    /// Modest editorial headline, Inter 500 (30px on phone, 38px on desktop).
    pub fn h1(self) -> TextStyle {
        if self.phone() {
            TextStyle::new(30.0, 500.0).lh(35.0).tracking(-0.75)
        } else {
            TextStyle::new(38.0, 500.0).lh(44.0).tracking(-1.0)
        }
    }
    pub fn h2(self) -> TextStyle {
        if self.phone() {
            TextStyle::new(20.0, 500.0).lh(26.0).tracking(-0.3)
        } else {
            TextStyle::new(26.0, 500.0).lh(33.0).tracking(-0.5)
        }
    }
    pub fn lede(self) -> TextStyle {
        if self.phone() {
            TextStyle::new(14.5, 400.0).lh(22.0)
        } else {
            TextStyle::new(17.0, 400.0).lh(27.0)
        }
    }
}

/// The content column's width, before gutters.
pub const CONTENT: f32 = 1080.0;
/// Paragraphs stop here.
pub const MEASURE: f32 = 496.0;
