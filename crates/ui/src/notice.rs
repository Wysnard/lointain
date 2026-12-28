//! The notice: a pill that says what just happened, and offers to take it back.

use rune::{Color, Cursor, El, Icon, Tx, el, icon, row, text};

use crate::{Edges, Look, color, icons, mix_oklab};

pub const RADIUS: f32 = 13.0;
pub const MIN_H: f32 = 40.0;

/// What a notice is drawn with.
#[derive(Clone, Copy, Debug)]
pub struct Colors {
    pub fill: Color,
    pub edge: Color,
    pub ink: Color,
    pub muted: Color,
    pub action: Color,
    pub action_fill: Color,
    pub action_hover: Color,
    pub error: Color,
    pub shadow: (f32, f32, Color),
}

/// The colours of a notice, tinted by the Space; `glass` from 0 (solid) to 1.
pub fn colors(l: &Look, glass: f32) -> Colors {
    let glass = glass.clamp(0.0, 0.65);
    let wash = l.wash;
    if l.deep {
        Colors {
            // Lighter than the page and the frame, so it stands off either.
            fill: l.raised(l.surface, 0.06).alpha(1.0 - glass * 0.02),
            edge: Color::WHITE.alpha(0.18),
            ink: l.ink,
            muted: mix_oklab(l.muted, l.ink, 0.40),
            action: l.ink,
            action_fill: l.ink.alpha(0.03),
            action_hover: l.ink.alpha(0.08),
            error: color("#FF927C"),
            shadow: (2.0, 8.0, Color::BLACK.alpha(0.20)),
        }
    } else if l.dark {
        Colors {
            // Even a white page behind the notice must leave the coral sign legible.
            fill: mix_oklab(color("#1A1627"), wash, 0.14).alpha(1.0 - glass * 0.12),
            edge: Color::WHITE.alpha(0.18),
            ink: color("#FAF8FF"),
            muted: color("#D3CDE4"),
            action: color("#E4D9FF"),
            action_fill: color("#59516F").alpha(0.42),
            action_hover: color("#59516F").alpha(0.75),
            error: color("#FF927C"),
            shadow: (2.0, 8.0, Color::BLACK.alpha(0.20)),
        }
    } else {
        Colors {
            fill: mix_oklab(Color::WHITE, wash, 0.34).alpha(1.0 - glass * 0.38),
            edge: color("#282135").alpha(0.13),
            ink: color("#1D1C22"),
            muted: color("#48464F"),
            action: color("#24212C"),
            action_fill: Color::WHITE.alpha(0.48),
            action_hover: Color::WHITE.alpha(0.85),
            error: color("#A13020"),
            shadow: (2.0, 8.0, color("#181028").alpha(0.08)),
        }
    }
}

/// A short message that goes away by itself.
pub struct Notice<'a> {
    l: &'a Look,
    c: Colors,
    words: String,
    icon: Option<(&'static Icon, &'static str)>,
    error: bool,
    width: f32,
    action: Option<El>,
    action_w: f32,
    dismiss: Option<El>,
}

impl<'a> Notice<'a> {
    /// A notice that says `words`.
    pub fn new(l: &'a Look, words: impl Into<String>) -> Self {
        Notice { l, c: colors(l, 0.0), words: words.into(), icon: None, error: false, width: 540.0, action: None, action_w: 0.0, dismiss: None }
    }

    /// Other colours, for a window that lets the desktop show through.
    pub fn colors(mut self, c: Colors) -> Self {
        self.c = c;
        self
    }

    /// An icon before the words, and its name for a screen reader. Without one there is a dot.
    pub fn icon(mut self, glyph: &'static Icon, name: &'static str) -> Self {
        self.icon = Some((glyph, name));
        self
    }

    /// A red sign, when something went wrong. A screen reader says it at once.
    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    /// The widest it gets before its words take a second line.
    pub fn width(mut self, points: f32) -> Self {
        self.width = points;
        self
    }

    /// One thing to do about it, such as Undo.
    pub fn action<S: 'static>(mut self, words: &str, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        let c = self.c;
        self.action_w = 25.0 + words.chars().count() as f32 * 7.2;
        let b = row().h(28.0).px(8.0).fill(c.action_fill).hover_fill(c.action_hover).child(text(words.to_string()).font(self.l.font(12.5, 600.0)).color(c.action));
        self.action = Some(self.control(b, words, f).key("toast-action"));
        self
    }

    /// A cross that closes it.
    pub fn dismiss<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        let b = row().size(26.0, 28.0).hover_fill(self.c.action_fill).child(icon(&icons::CLOSE, 12.0).color(self.c.muted));
        self.dismiss = Some(self.control(b, "Dismiss", f).key("toast-dismiss"));
        self
    }

    fn control<S: 'static>(&self, b: El, name: &str, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        let face = b.center().radius(7.0).focus_ring(2.0, 1.0, self.c.action).tab_always(true).cursor(Cursor::Pointer).shrink_by(0.0);
        rune_headless::Button::new(face).label(name).on_press(f).build()
    }

    /// Changes the action's button, once there is one: its name for a screen reader, or who hears
    /// that it has the focus.
    pub fn with_action(mut self, f: impl FnOnce(El) -> El) -> Self {
        self.action = self.action.map(f);
        self
    }

    /// The same for the cross.
    pub fn with_dismiss(mut self, f: impl FnOnce(El) -> El) -> Self {
        self.dismiss = self.dismiss.map(f);
        self
    }

    /// The notice. `glass` puts the system's blur on it, for one in a window of its own.
    pub fn view(self, glass: Option<fn(El) -> El>) -> El {
        const GAP: f32 = 9.0;
        let (l, c) = (self.l, self.c);
        let (lead, lead_w) = match self.icon {
            _ if self.error => (icon(&icons::ALERT, 15.0).color(c.error).label("Error"), 15.0),
            Some((g, name)) => (icon(g, 15.0).color(c.muted).label(name), 15.0),
            None => (el().size(6.0, 6.0).radius(3.0).fill(c.muted), 6.0),
        };
        // What the buttons take is known before the words are measured, so a long message wraps
        // instead of pushing them out.
        let words_w = (self.width - 18.0 - lead_w - GAP - self.action_w - 26.0 - GAP).max(100.0);
        let mut p = row()
            .min_h(MIN_H)
            .max_w(self.width)
            .pl(12.0)
            .pr(if self.dismiss.is_some() || self.action.is_some() { 6.0 } else { 14.0 })
            .py(5.0)
            .gap(GAP)
            .center_y()
            .radius(RADIUS);
        p = match glass {
            // The system's material drops its element's own fill, so the tint, and the edge over
            // it, is a layer of its own over the glass, under the words.
            Some(behind) if c.fill.a < 1.0 => {
                let tint = el().key("toast-tint").w_full().h_full().absolute(0.0, 0.0).radius(RADIUS).continuous_corners().fill(c.fill).edge((1.0, c.edge));
                behind(p).child(tint)
            }
            Some(_) => p.fill(c.fill).edge((1.0, c.edge)),
            None => p.fill(c.fill).edge((1.0, c.edge)).shade(Some(c.shadow)),
        };
        p = p.child(lead.shrink_by(0.0)).child(text(self.words).font(l.font(13.0, 500.0)).color(c.ink).wrap().max_w(words_w).min_w(0.0));
        for b in [self.action, self.dismiss].into_iter().flatten() {
            p = p.child(b);
        }
        let toast = if self.error { rune_headless::Toast::alert("notice") } else { rune_headless::Toast::new("notice") };
        toast.content(p).build()
    }
}
