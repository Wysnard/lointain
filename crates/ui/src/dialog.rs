//! The dialog: a question that waits for an answer, over a faded page.

use crate::Text;
use rune::{El, Icon, Transition, Tx, col, el, icon, row, text};

use crate::{Edges, Look};

/// A question over the page. The caller's buttons answer it.
pub struct Dialog<'a> {
    l: &'a Look,
    key: String,
    title: String,
    about: Option<El>,
    icon: Option<&'static Icon>,
    danger: bool,
    tag: Option<El>,
    width: f32,
    compact: bool,
    scope: Option<String>,
    actions: Vec<El>,
}

impl<'a> Dialog<'a> {
    /// A dialog that asks `title`. `key` names it on the page: its card is `key-dialog`, the faded
    /// page `key-scrim`.
    pub fn new(l: &'a Look, key: impl Into<String>, title: impl Into<String>) -> Self {
        Dialog { l, key: key.into(), title: title.into(), about: None, icon: None, danger: false, tag: None, width: 398.0, compact: false, scope: None, actions: Vec::new() }
    }

    /// What will happen, in a sentence or two.
    pub fn words(self, words: impl Into<String>) -> Self {
        let (l, key) = (self.l, format!("{}-body", self.key));
        self.body(text(words.into()).key(key).font(l.font(Text::Body, 440.0)).color(l.muted_foreground).wrap().w_full())
    }

    /// Something other than words between the title and the buttons.
    pub fn body(mut self, body: El) -> Self {
        self.about = Some(body);
        self
    }

    /// A tile with an icon, over the title.
    pub fn icon(mut self, glyph: &'static Icon) -> Self {
        self.icon = Some(glyph);
        self
    }

    /// A red tile, when the answer destroys something.
    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }

    /// A badge beside the tile: what the question is about.
    pub fn tag(mut self, badge: El) -> Self {
        self.tag = Some(badge);
        self
    }

    /// How wide it is.
    pub fn width(mut self, points: f32) -> Self {
        self.width = points;
        self
    }

    /// Closer together, for a small window or half of a split.
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    /// Limits modal focus isolation to the container keyed `host` (e.g. a docs preview box).
    pub fn scope(mut self, host: impl Into<String>) -> Self {
        self.scope = Some(host.into());
        self
    }

    /// The buttons, the safe one first.
    pub fn actions(mut self, buttons: impl IntoIterator<Item = El>) -> Self {
        self.actions = buttons.into_iter().collect();
        self
    }

    /// The card alone, with nothing behind it.
    pub fn card(self) -> El {
        let Dialog { l, compact, .. } = self;
        let panel = rune_headless::Dialog::new(self.key.as_str()).label(self.title.clone());
        let mut c = col()
            .w(self.width)
            .padding(if compact { 12.0 } else { 18.0 })
            .gap(if compact { 7.0 } else { 10.0 })
            .radius(15.0)
            .fill(l.card)
            .edge(l.border_float)
            .shade(l.shadow_dialog);
        if self.icon.is_some() || self.tag.is_some() {
            let mut head = row().w_full().center_y().gap(10.0);
            if let Some(g) = self.icon {
                let (ink, fill) = if self.danger { (l.danger_ink, l.danger_fill) } else { (l.foreground, l.muted) };
                head = head.child(row().size(36.0, 36.0).center().radius(10.0).fill(fill).shrink_by(0.0).child(icon(g, 16.5).color(ink)));
            }
            c = c.child(if let Some(t) = self.tag { head.child(t) } else { head });
        }
        c = c.child(text(self.title).key(format!("{}-title", self.key)).font(l.font(if compact { Text::Body } else { Text::Title }, 620.0)).color(l.foreground).wrap().w_full().shrink_by(0.0));
        if let Some(body) = self.about {
            c = c.child(body);
        }
        if !self.actions.is_empty() {
            let bar = row().key(format!("{}-actions", self.key)).w_full().mt(if compact { 2.0 } else { 8.0 }).gap(8.0).center_y().shrink_by(0.0).child(el().grow(1.0));
            c = c.child(self.actions.into_iter().fold(bar, |b, a| b.child(a)));
        }
        panel.content(c).build_panel()
    }

    /// The dialog over the faded page. A press on the page or pressing Escape runs `close`,
    /// while focus stays trapped inside the modal card.
    pub fn over<S: 'static>(self, close: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        let (l, key, scope) = (self.l, format!("{}-scrim", self.key), self.scope.clone());
        let mut card = self
            .card()
            .modal_handler(true, rune::TxHandler::new(close))
            .on_press(|_: &mut S| {});
        if let Some(host) = scope {
            card = card.modal_scope(host);
        }
        col()
            .key(key)
            .w_full()
            .h_full()
            .center()
            .fill(l.scrim)
            .transition(Transition::none())
            .instant_entrances()
            .child(card)
    }
}
