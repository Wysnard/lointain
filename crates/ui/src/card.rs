//! What a page is laid out with: the card, the row with a control at its end, the line between two
//! things, and what a list says when it has nothing to show.

use crate::Text;
use rune::{El, Icon, col, el, icon, row, text};

use crate::Look;

// ---- Card ---------------------------------------------------------------------------------------

/// A sheet that holds what belongs together.
pub struct Card<'a> {
    l: &'a Look,
    title: Option<String>,
    padding: f32,
    gap: f32,
    inset: bool,
    error: bool,
    action: Option<El>,
    stacked: bool,
    list: Vec<El>,
    children: Vec<El>,
}

impl<'a> Card<'a> {
    /// An empty card.
    pub fn new(l: &'a Look) -> Self {
        Card { l, title: None, padding: 20.0, gap: 14.0, inset: false, error: false, action: None, stacked: false, list: Vec::new(), children: Vec::new() }
    }

    /// What the card is about, at its top.
    pub fn title(mut self, words: impl Into<String>) -> Self {
        self.title = Some(words.into());
        self
    }

    /// A control on the title's line: a button about all the card holds.
    pub fn action(mut self, control: impl Into<Option<El>>) -> Self {
        self.action = control.into();
        self
    }

    /// The control goes under the card's words, and over its list, where there is no room beside the
    /// title.
    pub fn stacked(mut self, stacked: bool) -> Self {
        self.stacked = stacked;
        self
    }

    /// The room between its edge and what it holds.
    pub fn padding(mut self, points: f32) -> Self {
        self.padding = points;
        self
    }

    /// The room between two things in it.
    pub fn gap(mut self, points: f32) -> Self {
        self.gap = points;
        self
    }

    /// For a card inside another one: the page's colour shows again, and its corners are tighter.
    pub fn inset(mut self, inset: bool) -> Self {
        self.inset = inset;
        self
    }

    /// Red, when what it should hold could not be had.
    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    /// One more thing in it, under the others.
    pub fn child(mut self, child: El) -> Self {
        self.children.push(child);
        self
    }

    /// Several more things in it.
    pub fn children(mut self, children: impl IntoIterator<Item = El>) -> Self {
        self.children.extend(children);
        self
    }

    /// A list from edge to edge, with a line between two rows, under whatever else it holds. The
    /// rows bring their own padding.
    pub fn rows(mut self, rows: impl IntoIterator<Item = El>) -> Self {
        self.list = rows.into_iter().collect();
        self
    }

    /// The card, as wide as what it is in.
    pub fn view(self) -> El {
        let l = self.l;
        let r = l.t.radius.control + if self.inset { 0.0 } else { 4.0 };
        let red = l.danger_ink;
        let (fill, edge) = if self.error {
            (l.tint(red), l.tint_edge(red))
        } else {
            (if self.inset { l.background } else { l.card }, l.border)
        };
        let title = self.title.map(|title| heading(l, title));
        let mut children = self.children;
        let head = match (title, self.action) {
            // Under the words, which say what it does.
            (title, Some(action)) if self.stacked => {
                children.push(action);
                title
            }
            // With no title the control keeps its end of the line.
            (title, Some(action)) => Some(row().w_full().min_w(0.0).gap(16.0).center_y().child(title.unwrap_or_else(el).grow(1.0).min_w(0.0)).child(action)),
            (title, None) => title,
        };
        let c = col().w_full().min_w(0.0).radius(r).fill(fill).border(1.0, edge);
        if self.list.is_empty() {
            return c.padding(self.padding).gap(self.gap).children(head).children(children);
        }
        // Keyed, so a row that comes or goes takes the place of none of them.
        let above = (head.is_some() || !children.is_empty())
            .then(|| col().key("card-above").w_full().min_w(0.0).padding(self.padding).gap(self.gap).children(head).children(children));
        let first = above.is_some();
        let mut c = c.clip_rounded(r).children(above);
        for (i, item) in self.list.into_iter().enumerate() {
            if i > 0 || first {
                c = c.child(hairline(l).key(format!("card-line-{i}")));
            }
            c = c.child(item);
        }
        c
    }
}

/// A card's title, for words that take its place.
pub fn heading(l: &Look, words: impl Into<String>) -> El {
    text(words.into()).font(l.font(Text::Body, 650.0)).color(l.foreground)
}

// ---- Divider ------------------------------------------------------------------------------------

/// A quiet line across, between two things in one card or page.
pub fn hairline(l: &Look) -> El {
    el().w_full().h(1.0).fill(l.border)
}

/// `items` with a line between each two, and none before the first or after the last.
pub fn divided(l: &Look, items: impl IntoIterator<Item = El>) -> Vec<El> {
    let mut out = Vec::new();
    for item in items {
        if !out.is_empty() {
            out.push(hairline(l));
        }
        out.push(item);
    }
    out
}

// ---- Control row --------------------------------------------------------------------------------

/// What a control is for, and the control at the end of the line.
pub struct ControlRow<'a> {
    l: &'a Look,
    title: String,
    note: Option<String>,
    stacked: bool,
}

impl<'a> ControlRow<'a> {
    /// A row named `title`.
    pub fn new(l: &'a Look, title: impl Into<String>) -> Self {
        ControlRow { l, title: title.into(), note: None, stacked: false }
    }

    /// A sentence under the name: what it changes, when the name does not say it all.
    pub fn note(mut self, words: impl Into<String>) -> Self {
        self.note = Some(words.into());
        self
    }

    /// The control under the words, where there is no room beside them.
    pub fn stacked(mut self, stacked: bool) -> Self {
        self.stacked = stacked;
        self
    }

    /// The row, with `control` at its end.
    pub fn control(self, control: El) -> El {
        let l = self.l;
        let font = if self.note.is_some() { l.font(Text::Body, 550.0) } else { l.body() };
        let mut words = col().min_w(0.0).gap(2.0).child(text(self.title).font(font).color(l.foreground).wrap());
        if let Some(note) = self.note {
            words = words.child(text(note).font(l.small()).color(l.muted_foreground).wrap());
        }
        if self.stacked {
            col().w_full().min_w(0.0).gap(8.0).child(words.w_full()).child(control)
        } else {
            row().w_full().min_w(0.0).gap(16.0).center_y().child(words.grow(1.0)).child(control)
        }
    }
}

// ---- Empty state --------------------------------------------------------------------------------

/// What stands where a list would be, when there is nothing to list.
pub struct EmptyState<'a> {
    l: &'a Look,
    title: String,
    icon: Option<&'static Icon>,
    words: Option<String>,
    compact: bool,
    actions: Vec<El>,
}

impl<'a> EmptyState<'a> {
    /// One that says `title`.
    pub fn new(l: &'a Look, title: impl Into<String>) -> Self {
        EmptyState { l, title: title.into(), icon: None, words: None, compact: false, actions: Vec::new() }
    }

    /// An icon above the title: what the list is of, or a magnifying glass for a search.
    pub fn icon(mut self, glyph: &'static Icon) -> Self {
        self.icon = Some(glyph);
        self
    }

    /// A sentence under the title: what will show here, or where else to look.
    pub fn words(mut self, words: impl Into<String>) -> Self {
        self.words = Some(words.into());
        self
    }

    /// Smaller, for a sidebar.
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    /// The ways out, such as clearing the search.
    pub fn actions(mut self, buttons: impl IntoIterator<Item = El>) -> Self {
        self.actions = buttons.into_iter().collect();
        self
    }

    /// The empty state, in the middle of the width it is given.
    pub fn view(self) -> El {
        let EmptyState { l, compact, .. } = self;
        let (gap, glyph, title, words) = if compact { (6.0, 22.0, Text::Body, Text::Note) } else { (10.0, 26.0, Text::Title, Text::Detail) };
        let mut c = col().w_full().min_w(0.0).items_center().gap(gap);
        if let Some(g) = self.icon {
            c = c.child(icon(g, glyph).color(l.quiet));
        }
        c = c.child(text(self.title).font(l.font(title, 560.0)).color(l.foreground).wrap());
        if let Some(w) = self.words {
            c = c.child(text(w).font(l.font(words, 430.0)).color(l.muted_foreground).wrap());
        }
        if self.actions.is_empty() {
            return c;
        }
        c.child(row().gap(8.0).pt(4.0).flex_wrap().justify_center().center_y().children(self.actions))
    }
}
