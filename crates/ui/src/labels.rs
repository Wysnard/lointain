//! Small marks that say something about what is beside them: the badge, the message and the dot.

use rune::{Color, El, Icon, el, icon, row, text};

use crate::button::danger_ink;
use crate::inputs::{accent_words, active_accent, muted_fg};
use crate::{Look, icons, mix_oklab};

/// A word or a number beside a name: how many, which Space, or what state it is in.
pub struct Badge<'a> {
    l: &'a Look,
    words: String,
    dot: Option<Color>,
    strong: bool,
    large: bool,
}

impl<'a> Badge<'a> {
    /// A quiet badge that says `words`.
    pub fn new(l: &'a Look, words: impl Into<String>) -> Self {
        Badge { l, words: words.into(), dot: None, strong: false, large: false }
    }

    /// Tinted, for the one that should be noticed.
    pub fn strong(mut self, strong: bool) -> Self {
        self.strong = strong;
        self
    }

    /// A dot of colour before the words: a Space's.
    pub fn dot(mut self, colour: Color) -> Self {
        self.dot = Some(colour);
        self
    }

    /// Larger, to stand on its own, as at the top of a dialog.
    pub fn large(mut self, large: bool) -> Self {
        self.large = large;
        self
    }

    /// The badge.
    pub fn view(self) -> El {
        let Badge { l, large, .. } = self;
        let (h, px, size) = if large { (24.0, 9.0, 11.5) } else { (18.0, 6.0, 10.5) };
        let (ink, fill) = if self.strong { (accent_words(l), active_accent(l).alpha(if l.deep { 0.06 } else { 0.14 })) } else { (muted_fg(l), l.wash(0.06)) };
        let mut b = row().h(h).px(px).gap(6.0).center_y().radius(if large { 12.0 } else { 5.0 }).fill(fill).min_w(0.0);
        if let Some(c) = self.dot {
            b = b.child(el().size(8.0, 8.0).radius(4.0).fill(c).border(1.0, l.ink.alpha(0.12)).shrink_by(0.0));
        }
        b.child(text(self.words).font(l.font(size, 540.0)).color(ink).truncate().min_w(0.0))
    }
}

/// A sentence in the page, where it matters: something to know, or something that went wrong.
pub struct Message<'a> {
    l: &'a Look,
    words: String,
    icon: Option<&'static Icon>,
    error: bool,
    action: Option<El>,
}

impl<'a> Message<'a> {
    /// A message that says `words`.
    pub fn new(l: &'a Look, words: impl Into<String>) -> Self {
        Message { l, words: words.into(), icon: None, error: false, action: None }
    }

    /// Red, with a warning sign, when something went wrong. A screen reader says it at once.
    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    /// An icon before the words.
    pub fn icon(mut self, glyph: &'static Icon) -> Self {
        self.icon = Some(glyph);
        self
    }

    /// Buttons after the words: what to do about it, or a way to close it.
    pub fn action(mut self, buttons: El) -> Self {
        self.action = Some(buttons);
        self
    }

    /// The message, as wide as what it is in.
    pub fn view(self) -> El {
        let l = self.l;
        let (ink, fill, edge) = if self.error {
            let red = danger_ink(l);
            (red, red.alpha(if l.deep { 0.08 } else if l.dark { 0.14 } else { 0.08 }), red.alpha(if l.dark { 0.45 } else { 0.35 }))
        } else {
            (l.ink, l.wash(0.05), if l.dark { l.line } else { l.ink.alpha(0.10) })
        };
        let glyph = self.icon.or(self.error.then_some(&icons::ALERT));
        let mut m = row()
            .role(if self.error { "alert" } else { "status" })
            .w_full()
            .min_w(0.0)
            .px(12.0)
            .py(8.0)
            .gap(8.0)
            .flex_wrap()
            .center_y()
            .radius(l.t.radius.control)
            .fill(fill)
            .border(1.0, edge);
        if let Some(g) = glyph {
            m = m.child(icon(g, 14.5).color(if self.error { ink } else { active_accent(l) }).shrink_by(0.0));
        }
        m = m.child(text(self.words).font(l.font(12.5, 480.0)).color(ink).wrap().grow(1.0).w(0.0).min_w(120.0));
        if let Some(a) = self.action { m.child(a) } else { m }
    }
}

/// A dot in a Space's colour, beside its name or in its place.
pub struct Dot<'a> {
    l: &'a Look,
    colour: Color,
    size: f32,
}

impl<'a> Dot<'a> {
    /// A dot of `colour`.
    pub fn new(l: &'a Look, colour: Color) -> Self {
        Dot { l, colour: l.seen(colour), size: 8.0 }
    }

    /// How wide it is.
    pub fn size(mut self, points: f32) -> Self {
        self.size = points;
        self
    }

    /// The dot. On a light look a darker ring keeps a pale colour in sight.
    pub fn view(self) -> El {
        let ring = if self.l.dark { self.colour.alpha(0.0) } else { mix_oklab(self.colour, self.l.ink, 0.34) };
        el().size(self.size, self.size).radius(self.size * 0.5).fill(self.colour).border(1.0, ring).shrink_by(0.0)
    }
}
