//! The dot a Space is known by at the sidebar's foot, and the button around it.

use rune::{Color, El, el, icon, row};

use crate::labels::Dot;
use crate::sidebar::hover;
use crate::tab_row::{private_ink, private_mark};
use crate::{Edges, Look, icons, mix_oklab};

/// A Space's button, across.
pub const SPACE_SIDE: f32 = 28.0;

/// A Space, as a dot in its colour: full and in a ring for the one on screen, faint for the others.
pub struct SpaceDot<'a> {
    l: &'a Look,
    colour: Color,
    key: Option<String>,
    current: bool,
    over: bool,
    asks: bool,
    private: bool,
}

impl<'a> SpaceDot<'a> {
    /// The dot of a Space that is not on screen.
    pub fn new(l: &'a Look, colour: Color) -> Self {
        SpaceDot { l, colour, key: None, current: false, over: false, asks: false, private: false }
    }

    /// Names its parts on the page: `space-dot-` and what is given, and the same for its ring and
    /// for the sign that it asks something.
    pub fn key(mut self, id: impl ToString) -> Self {
        self.key = Some(id.to_string());
        self
    }

    /// It is the Space on screen.
    pub fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }

    /// A tab is held over it, and would go there: its button lights up in its colour.
    pub fn over(mut self, over: bool) -> Self {
        self.over = over;
        self
    }

    /// Something there waits for an answer.
    pub fn asks(mut self, asks: bool) -> Self {
        self.asks = asks;
        self
    }

    /// It is the private Space: a mask, in that Space's own colour.
    pub fn private(mut self, private: bool) -> Self {
        self.private = private;
        self
    }

    fn named(&self, part: &str, e: El) -> El {
        match &self.key {
            Some(id) => e.key(format!("space-{part}-{id}")),
            None => e,
        }
    }

    /// The dot, in its ring when it is the one on screen.
    pub fn mark(&self) -> El {
        let (l, colour) = (self.l, self.colour);
        if self.private {
            let (m, ink) = (private_mark(l), private_ink(l));
            let disc = row().size(18.0, 18.0).center().radius(9.0);
            // Away from it, the session is still open: a filled disc and a ring say so.
            return if self.current {
                self.ring(m, 25.0).child(disc.fill(m.alpha(0.22)).child(icon(&icons::MASK, 13.0).color(m)))
            } else {
                disc.fill(m.alpha(if l.dark { 0.16 } else { 0.30 })).border(1.4, ink.alpha(0.8)).child(icon(&icons::MASK, 12.0).color(ink))
            };
        }
        if self.current {
            return self.ring(ring_ink(l, colour), 20.0).child(self.named("dot", Dot::new(l, colour).size(12.0).view()));
        }
        let edge = if l.dark { colour.alpha(0.8) } else { mix_oklab(colour, l.ink, 0.34) };
        let dot = el()
            .size(10.0, 10.0)
            .radius(5.0)
            .fill(if self.over { colour } else { colour.alpha(if l.dark { 0.0 } else { 0.45 }) })
            .edge(if self.over { (1.0, edge) } else { (1.5, edge) });
        self.named("dot", dot)
    }

    /// The ring of the Space on screen, `size` across, held off what is in it by a gap.
    fn ring(&self, ink: Color, size: f32) -> El {
        self.named("ring", row().size(size, size).radius(size * 0.5).center().shrink_by(0.0).edge((1.5, ink)))
    }

    /// The button around `mark`, with the sign that something waits there.
    pub fn button(&self, mark: El) -> El {
        let l = self.l;
        let mark = if self.asks {
            let sign = el()
                .size(16.0, 16.0)
                .child(row().size(16.0, 16.0).center().child(mark).absolute(0.0, 0.0))
                .child(el().size(7.0, 7.0).radius(3.5).fill(l.command_tone().ink).border(1.5, l.page).absolute(10.0, 0.0));
            self.named("asks", sign)
        } else {
            mark
        };
        let b = row().size(SPACE_SIDE, SPACE_SIDE).center().radius(SPACE_SIDE * 0.5).shrink_by(0.0).child(mark);
        if !self.over {
            return b;
        }
        let edge = if l.dark { self.colour.alpha(0.78) } else { mix_oklab(self.colour, l.ink, 0.20).alpha(0.74) };
        b.fill(self.colour.alpha(if l.dark { 0.26 } else { 0.25 })).border(1.0, edge)
    }

    /// The whole button, with its dot.
    pub fn view(&self) -> El {
        self.button(self.mark())
    }
}

/// The ring's colour: a shade deeper than the Space's.
pub fn ring_ink(l: &Look, colour: Color) -> Color {
    mix_oklab(colour, l.ink, 0.48)
}

/// The hover wash of a Space's button.
pub fn space_hover(l: &Look) -> Color {
    if l.dark { l.wash(0.08) } else { hover(l) }
}
