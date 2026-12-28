//! A folder's row in the sidebar's list, what a closed one shows of its pages, and the line that
//! ties the tabs of an open one to it. Its parts read one state, as a `TabRow`'s do.

use rune::{Color, Cursor, El, col, el, icon, row, text};

use crate::sidebar::{button_hover, glyph_ink, icon_ink, ink};
use crate::tab_row::{held_over, highlight, keys_on, page_colours, rest, shell};
use crate::{Look, icons, mix_oklab};

/// The middle of the folder's icon, which the line under it hangs from.
const LINE_X: f32 = 18.0;

/// How many page icons a closed folder shows at most when more are left to count.
const PEEK_MAX: usize = 3;
/// How large each of them is.
pub const PEEK_ICON: f32 = 14.0;

/// A folder of pages in the sidebar's list.
#[derive(Clone, Copy)]
pub struct FolderRow<'a> {
    l: &'a Look,
    colour: Option<Color>,
    open: bool,
    pointed: bool,
    focused: bool,
    chosen: bool,
    keys: bool,
    busy: bool,
    over: bool,
    private: bool,
}

impl<'a> FolderRow<'a> {
    /// A closed folder at rest, in the sidebar's own ink.
    pub fn new(l: &'a Look) -> Self {
        FolderRow { l, colour: None, open: false, pointed: false, focused: false, chosen: false, keys: false, busy: false, over: false, private: false }
    }

    /// Its own colour, on its icon and on the line of its tabs.
    pub fn colour(mut self, colour: Option<Color>) -> Self {
        self.colour = colour.map(|c| self.l.seen(c));
        self
    }

    /// Its tabs show under it.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// The mouse is on it: the button to its menu shows.
    pub fn pointed(mut self, pointed: bool) -> Self {
        self.pointed = pointed;
        self
    }

    /// The focus is in it: the button shows on an open one, where no page icons stand in its way.
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Its context menu is open.
    pub fn chosen(mut self, chosen: bool) -> Self {
        self.chosen = chosen;
        self
    }

    /// The keyboard is on it, while the sidebar has the keys.
    pub fn has_keys(mut self, keys: bool) -> Self {
        self.keys = keys;
        self
    }

    /// Something is being dragged: no button comes under it.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    /// A tab is held over it, and would go in.
    pub fn over(mut self, over: bool) -> Self {
        self.over = over;
        self
    }

    /// It is in the private Space.
    pub fn private(mut self, private: bool) -> Self {
        self.private = private;
        self
    }

    /// Its button has a reason to show: the mouse or the focus is on it, or its menu is open.
    pub fn lit(&self) -> bool {
        self.pointed || self.chosen || self.focused && self.open
    }

    /// The icon, open or closed. Its colour is pulled toward the ink so a pastel still reads.
    fn icon(&self) -> El {
        let l = self.l;
        let rest = if l.dark { l.foreground } else { ink(l) };
        let tint = self.colour.map_or(glyph_ink(l), |c| mix_oklab(c, rest, if l.dark { 0.10 } else { 0.22 }));
        icon(if self.open { &icons::FOLDER_OPEN } else { &icons::FOLDER_CLOSED }, 18.0).color(tint).shrink_by(0.0)
    }

    /// The icon and the name, in the room that is left.
    pub fn name(&self, words: impl Into<String>) -> Option<El> {
        let l = self.l;
        let ink = match self.pointed || self.chosen {
            true => l.foreground,
            false if l.dark => l.foreground.alpha(0.86),
            false => ink(l),
        };
        // The icon and the name stand on the columns of New tab's plus and words.
        Some(row()
            .grow(1.0)
            .min_w(0.0)
            .pl(5.0)
            .gap(9.0)
            .center_y()
            .child(self.icon())
            .child(text(words.into()).font(l.font(l.size, 550.0)).color(ink).truncate().grow(1.0)))
    }

    /// The button that opens its menu, while the row is lit: at its end, before the page icons of a
    /// closed one.
    pub fn more(&self) -> Option<El> {
        let l = self.l;
        (self.lit() && !self.busy).then(|| row().size(22.0, 23.0).center().radius(6.0).hover_fill(button_hover(l)).cursor(Cursor::Pointer).shrink_by(0.0).child(icon(&icons::MORE_HORIZONTAL, 14.0).color(l.muted_foreground)))
    }

    /// What a closed one holds: the icons of its first `pages`, `PEEK_ICON` large, and how many
    /// `more` there are. With no icon, only the count. An open one draws none of them.
    pub fn peek(&self, pages: impl IntoIterator<Item = El>, more: usize) -> Option<El> {
        if self.open {
            return None;
        }
        let l = self.l;
        let (fill, edge) = if l.dark { (mix_oklab(l.sidebar, l.foreground, if l.deep { 0.09 } else { 0.14 }), l.foreground.alpha(if l.deep { 0.08 } else { 0.12 })) } else { (l.card, l.foreground.alpha(0.09)) };
        let chip = |(i, page): (usize, El)| {
            let c = row().size(20.0, 20.0).center().radius(6.0).fill(fill).border(1.0, edge).shrink_by(0.0).child(page);
            // Over the one before by its margin only, so no icon is cut.
            if i > 0 { c.ml(-2.0) } else { c }
        };
        let chips: Vec<El> = pages.into_iter().enumerate().map(chip).collect();
        let alone = chips.is_empty();
        let r = row().center_y().shrink_by(0.0).mr(4.0).children(chips);
        let count = |words: String| text(words).font(l.font(11.0, 500.0).features("'tnum' 1")).color(l.muted_foreground).shrink_by(0.0);
        match more {
            0 if alone => None,
            0 => Some(r),
            n if alone => Some(r.child(count(n.to_string()))),
            n => Some(r.child(count(format!("+{n}")).ml(4.0))),
        }
    }

    /// The tabs of an open one, under its row, and the line that ties them to its icon.
    pub fn tabs(&self, rows: Vec<El>) -> El {
        let l = self.l;
        let c = match self.colour {
            // On the dark the whole colour outshines the tabs beside it.
            Some(c) if l.deep => c.alpha(DEEP_LINE),
            Some(c) => c,
            None => l.foreground.alpha(if l.deep { 0.14 } else if l.dark { 0.20 } else { 0.15 }),
        };
        let line = el().key("folder-line").inert().w(2.0).radius(1.0).fill(c).pin(Some(LINE_X - 1.0), Some(1.0), None, Some(5.0));
        col().w_full().child(line).children(rows)
    }

    /// What an open one with no tabs says, in their place.
    pub fn empty(&self) -> El {
        let l = self.l;
        let ink = match (self.over, l.dark) {
            (true, true) => l.foreground.alpha(0.86),
            (true, false) => ink(l),
            (false, true) => if l.deep { l.muted_foreground } else { l.muted_foreground.alpha(0.75) },
            (false, false) => icon_ink(l).alpha(0.78),
        };
        row().w_full().h(28.0).pl(36.0).center_y().radius(6.0).child(text("Drag tabs here").font(l.font(11.5, 440.0)).color(ink))
    }

    /// The box its name is typed in, in its row's place: the icon where the row has it, then a text
    /// input and a button to save it. `wrong`: the name can't be used.
    pub fn naming(&self, wrong: bool) -> El {
        let l = self.l;
        let border = match (wrong, self.private, l.dark) {
            (true, ..) => l.danger_tone().ink,
            (_, true, _) => l.private.alpha(0.75),
            (_, _, true) => l.primary.alpha(0.6),
            _ => l.quiet,
        };
        row().w_full().h(l.t.layout.row_height).pl(9.0).pr(5.0).gap(9.0).center_y().radius(l.t.radius.control).fill(l.card).border(1.0, border).child(self.icon())
    }

    /// The row, with `parts` in it from the start to the end. One that is `None` is left out.
    pub fn view(&self, parts: impl IntoIterator<Item = Option<El>>) -> El {
        let l = self.l;
        let r = shell(l).children(parts.into_iter().flatten().collect::<Vec<_>>());
        let r = if self.over {
            held_over(l, r, if l.dark { l.wash(0.10) } else { l.foreground.alpha(0.06) }, self.private)
        } else if self.chosen {
            r.fill(highlight(l))
        } else {
            rest(l, r)
        };
        if self.keys { keys_on(r, l, false) } else { r }
    }
}

/// How many of a closed folder's `tabs` show their icon, in a row with `room` for the folder: up to
/// three, or all of four, which take no more room than three and "+1". The name comes first: they
/// give way, down to the bare count, so that it keeps the room it needs or about eleven letters.
pub fn peek_shown(name: &str, tabs: usize, room: f32) -> usize {
    // What the row spends besides the name and the icons: the folder's icon, the gap and the ends.
    const AROUND: f32 = 48.0;
    let floor = (name.chars().count() as f32 * 8.0).min(88.0);
    let count = 4.0 + 7.5 * (tabs.to_string().len() + 1) as f32;
    let most = if tabs <= PEEK_MAX + 1 { tabs } else { PEEK_MAX };
    let fits = |n: usize| {
        let icons = if n == 0 { 0.0 } else { 2.0 + 18.0 * n as f32 };
        room - AROUND - icons - if n < tabs { count } else { 0.0 } >= floor
    };
    (1..=most).rev().find(|&n| fits(n)).unwrap_or(0)
}

/// How strong the line of an open folder with a colour is on Air in the dark.
const DEEP_LINE: f32 = 0.80;

/// The icon of a page that has none of its own where only icons stand, with no title beside them:
/// the first letter of its `site` on the Space's colour, so two of them can be told apart.
pub fn page_letter(l: &Look, site: &str, colour: Color, size: f32) -> El {
    let (fill, ink) = page_colours(l, colour);
    let letter: String = site.trim_start_matches("www.").chars().next().into_iter().flat_map(char::to_uppercase).collect();
    row().size(size, size).center().radius(size * 0.28).fill(fill).child(text(letter).font(l.font(size * 0.68, 650.0)).color(ink))
}
