//! The popover: a small panel that floats beside what opened it.

use rune::{El, col};

use crate::{Edges, Look};

/// The roundness of a popover's corners, for a list inside that scrolls up to them.
pub const RADIUS: f32 = 12.0;

/// A panel with a few controls or facts, over the page. The caller places it and closes it.
pub struct Popover<'a> {
    l: &'a Look,
    label: String,
    body: Option<El>,
}

impl<'a> Popover<'a> {
    /// An empty panel. A screen reader says `label`.
    pub fn new(l: &'a Look, label: impl Into<String>) -> Self {
        Popover { l, label: label.into(), body: None }
    }

    /// What it holds, with its own padding.
    pub fn body(mut self, body: El) -> Self {
        self.body = Some(body);
        self
    }

    /// The panel, as wide as the caller makes it, and keyed as the caller likes.
    pub fn view(self) -> El {
        let l = self.l;
        let p = col().radius(RADIUS).fill(l.popover);
        let p = p.edge(l.border_float).shade(l.shadow_float).shade(l.shadow_near);
        // What it holds is there with it: left alone, Rune fades each part in.
        let p = if let Some(body) = self.body { p.child(body.instant_entrances()) } else { p };
        rune_headless::Dialog::new("popover").label(self.label).content(p).build_panel()
    }
}
