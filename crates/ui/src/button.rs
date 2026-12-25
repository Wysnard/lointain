//! The buttons: every text button in Lointain ([`Button`]), in three sizes and three
//! variants, each also in the destructive tone, and every button that is only an icon
//! ([`IconButton`]), in two sizes. A caller says what the button means and what it does; its size,
//! corners, colours and type are decided here and nowhere else.
//!
//! ```ignore
//! Button::new(l, "Cancel").press(|s: &mut State, tx| s.cancel(tx)).key("cancel")
//! Button::new(l, "Remove").primary().danger().press(remove)
//! ```

use rune::{Color, Cursor, El, Icon, Tx, icon, row, text};

use crate::wcag::wcag_contrast;
use crate::{Look, color, mix_oklab};

/// How big a button is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Size {
    /// In a row of a list, a toolbar or a small popover.
    Small,
    /// In dialogs, cards and pages: the usual one.
    #[default]
    Medium,
    /// The one step forward or back on a page of its own (the welcome).
    Large,
}

impl Size {
    pub const fn height(self) -> f32 {
        match self {
            Size::Small => 28.0,
            Size::Medium => 32.0,
            Size::Large => 42.0,
        }
    }

    pub(crate) fn pad(self) -> f32 {
        match self {
            Size::Small => 10.0,
            Size::Medium => 14.0,
            Size::Large => 18.0,
        }
    }

    pub(crate) fn text(self) -> f32 {
        match self {
            Size::Small => 12.0,
            Size::Medium => 12.5,
            Size::Large => 14.0,
        }
    }

    pub(crate) fn icon(self) -> f32 {
        match self {
            Size::Small => 13.0,
            Size::Medium => 14.0,
            Size::Large => 15.0,
        }
    }

    /// The theme's `[radius] control`, a point tighter or looser with the size.
    pub(crate) fn radius(self, control: f32) -> f32 {
        match self {
            Size::Small => (control - 1.0).max(0.0),
            Size::Medium => control,
            Size::Large => control + 1.0,
        }
    }
}

/// How much a button stands out.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Variant {
    /// What the person most likely came to do: solid. One to a dialog or card.
    Primary,
    /// Any other action: a soft fill.
    #[default]
    Secondary,
    /// An action that should stay out of the way: no fill until pointed at.
    Quiet,
}

/// What a button is drawn with.
#[derive(Clone, Copy, Debug)]
pub struct Colors {
    pub fill: Color,
    pub hover: Color,
    pub ink: Color,
}

/// The colours of a button of this variant, `danger` for one that destroys something.
pub fn colors(l: &Look, variant: Variant, danger: bool) -> Colors {
    let red = if danger { danger_ink(l) } else { l.ink };
    match variant {
        Variant::Primary if danger => {
            let (fill, hover) = if l.dark { ("#C5342B", "#B02B23") } else { ("#A6372A", "#8F2E22") };
            Colors { fill: color(fill), hover: color(hover), ink: Color::WHITE }
        }
        Variant::Primary => Colors { fill: l.accent, hover: mix_oklab(l.accent, l.surface, 0.12), ink: on_fill(l.accent) },
        Variant::Secondary => {
            // Red words need a fainter wash behind them on dark.
            let (rest, hover) = if !l.dark { (0.06, 0.11) } else if danger { (0.07, 0.12) } else { (0.10, 0.16) };
            Colors { fill: red.alpha(rest), hover: red.alpha(hover), ink: red }
        }
        Variant::Quiet => Colors { fill: Color::TRANSPARENT, hover: red.alpha(if l.dark { 0.10 } else { 0.06 }), ink: red },
    }
}

/// Red words on a page, card or dialog.
pub fn danger_ink(l: &Look) -> Color {
    color(if l.dark { "#FFAFA4" } else { "#A6372A" })
}

/// Near-black or white, whichever reads better on `fill` (a theme may pick any accent), and pure
/// black on the few mid greys where neither does.
fn on_fill(fill: Color) -> Color {
    let dark = color("#121016");
    let (on_dark, on_white) = (wcag_contrast(dark, fill), wcag_contrast(Color::WHITE, fill));
    if on_dark.max(on_white) < 4.5 {
        Color::BLACK
    } else if on_dark > on_white {
        dark
    } else {
        Color::WHITE
    }
}

/// A button being described: finish it with [`Button::press`], or [`Button::face`] when it is an
/// option of a list that has the keys itself.
pub struct Button<'a> {
    l: &'a Look,
    words: String,
    size: Size,
    variant: Variant,
    danger: bool,
    disabled: bool,
    selected: bool,
    lead: Option<&'static Icon>,
    trail: Option<&'static Icon>,
    keys: String,
}

impl<'a> Button<'a> {
    /// A medium, secondary button that says `words`.
    pub fn new(l: &'a Look, words: impl Into<String>) -> Self {
        Button { l, words: words.into(), size: Size::Medium, variant: Variant::Secondary, danger: false, disabled: false, selected: false, lead: None, trail: None, keys: String::new() }
    }

    /// Its height, and the size of its text.
    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    /// The small size.
    pub fn small(self) -> Self {
        self.size(Size::Small)
    }

    /// The large size.
    pub fn large(self) -> Self {
        self.size(Size::Large)
    }

    /// How much it stands out.
    pub fn variant(mut self, variant: Variant) -> Self {
        self.variant = variant;
        self
    }

    /// What the person most likely came to do.
    pub fn primary(self) -> Self {
        self.variant(Variant::Primary)
    }

    /// Primary while `on` (a Save with something to save), secondary otherwise.
    pub fn primary_if(self, on: bool) -> Self {
        if on { self.primary() } else { self }
    }

    /// No fill until it is pointed at.
    pub fn quiet(self) -> Self {
        self.variant(Variant::Quiet)
    }

    /// Red, for an action that destroys something or leads to one.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// Faded, and can't be pressed.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Outlined, when the arrow keys have moved to it in a list.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// An icon before the words.
    pub fn icon(mut self, glyph: &'static Icon) -> Self {
        self.lead = Some(glyph);
        self
    }

    /// An icon after the words, for where the button leads.
    pub fn trailing_icon(mut self, glyph: &'static Icon) -> Self {
        self.trail = Some(glyph);
        self
    }

    /// The keyboard shortcut that does the same, shown after the words.
    pub fn keys(mut self, keys: impl Into<String>) -> Self {
        self.keys = keys.into();
        self
    }

    /// Only what is seen: no role, no focus, no press.
    pub fn face(self) -> El {
        let Button { l, size, .. } = self;
        let c = colors(l, self.variant, self.danger);
        let glyph = |g: &'static Icon| icon(g, size.icon()).color(c.ink).shrink_by(0.0);
        let mut b = row()
            .h(size.height())
            .px(size.pad())
            .gap(6.0)
            .center()
            .shrink_by(0.0)
            .radius(size.radius(l.t.radius.control))
            .fill(if self.selected { c.hover } else { c.fill });
        if self.selected {
            b = b.border(1.5, l.accent);
        }
        if let Some(g) = self.lead {
            b = b.child(glyph(g));
        }
        b = b.child(text(self.words).font(l.font(size.text(), if self.selected { 600.0 } else { 550.0 })).color(c.ink).truncate().min_w(0.0));
        if !self.keys.is_empty() {
            b = b.child(text(self.keys).font(l.font(size.text() - 1.0, 450.0)).color(crate::bar::meta(l, false)).shrink_by(0.0));
        }
        if let Some(g) = self.trail {
            b = b.child(glyph(g));
        }
        if self.disabled { b.opacity(0.45) } else { b }
    }

    /// The button, which runs `f`: a click, Return or Space. Its words are its label; a caller
    /// with more to say to a screen reader sets `.label` after.
    pub fn press<S: 'static>(self, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        let (hover, disabled, words) = (colors(self.l, self.variant, self.danger).hover, self.disabled, self.words.clone());
        let b = self.face().role("button").label(words).focusable(!disabled).aria_disabled(disabled);
        if disabled { b } else { b.press_on_return().hover_fill(hover).cursor(Cursor::Pointer).on_press(f) }
    }
}

// ---- Icon buttons -------------------------------------------------------------------------------

/// A button that is only an icon, named for a screen reader. Quiet unless told otherwise: the icon
/// darkens and a soft square appears when it is pointed at.
pub struct IconButton<'a> {
    l: &'a Look,
    glyph: &'static Icon,
    label: String,
    small: bool,
    variant: Variant,
    danger: bool,
    disabled: bool,
    open: bool,
}

impl<'a> IconButton<'a> {
    /// The side of the square, and of the small one.
    pub const SIDE: f32 = Size::Small.height();
    pub const SMALL: f32 = 22.0;

    /// A quiet button showing `glyph`; `label` is its name for a screen reader.
    pub fn new(l: &'a Look, glyph: &'static Icon, label: impl Into<String>) -> Self {
        IconButton { l, glyph, label: label.into(), small: false, variant: Variant::Quiet, danger: false, disabled: false, open: false }
    }

    /// The smaller size, for inside a field or a chip.
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// How much it stands out.
    pub fn variant(mut self, variant: Variant) -> Self {
        self.variant = variant;
        self
    }

    /// A soft fill at rest: the one thing to press where it stands.
    pub fn secondary(self) -> Self {
        self.variant(Variant::Secondary)
    }

    /// Turns red when pointed at, for an action that removes something.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// Faded, and can't be pressed.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Stays filled while the thing it opens is open.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// The button, which runs `f`: a click, Return or Space.
    pub fn press<S: 'static>(self, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        let l = self.l;
        let c = colors(l, self.variant, self.danger);
        // Red only once pointed at, so a list of them is not a column of red.
        let (rest, lit) = match self.variant {
            Variant::Primary => (c.ink, c.ink),
            _ if self.open => (l.ink, c.ink),
            _ => (if l.dark { l.ink.alpha(0.82) } else { crate::sidebar::icon_ink(l) }, c.ink),
        };
        let (side, size) = if self.small { (Self::SMALL, 12.0) } else { (Self::SIDE, 16.0) };
        let control = l.t.radius.control;
        let b = row()
            .size(side, side)
            .center()
            .shrink_by(0.0)
            .radius(if self.small { (control - 3.0).max(0.0) } else { Size::Small.radius(control) })
            .fill(if self.open { c.hover } else { c.fill })
            .role("button")
            .label(self.label)
            .focusable(!self.disabled)
            .aria_disabled(self.disabled)
            .child(icon(self.glyph, size).color(rest).group_color(if self.disabled { rest } else { lit }));
        if self.disabled { b.opacity(0.40) } else { b.hover_group().press_on_return().hover_fill(c.hover).cursor(Cursor::Pointer).on_press(f) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lointain_core::theme::Theme;

    #[test]
    fn a_primary_button_reads_on_any_accent() {
        for accent in ["#171717", "#B8A6FF", "#FF5500", "#FFFF00", "#0000FF", "#777777"] {
            let mut t = Theme::default_theme();
            t.colors.accent = accent.into();
            let c = colors(&Look::new(&t, "#C8C8C8"), Variant::Primary, false);
            assert!(wcag_contrast(c.ink, c.fill) >= 4.5, "{accent}: {:.2}", wcag_contrast(c.ink, c.fill));
        }
    }
}
