//! A page's row in the sidebar's list: a tab, a kept link, a finished download.
//!
//! A `TabRow` is told once how its page stands, and hands out parts that all read it: the mark, the
//! title, the key, the close button. The caller puts in the ones it wants, in its own order, and
//! says what each does.

use crate::Text;
use rune::{Color, Cursor, El, Icon, Transition, el, icon, row, text};

use crate::sidebar::regular;
use crate::{Edges, Look, icons};

/// One page in the sidebar's list.
#[derive(Clone, Copy)]
pub struct TabRow<'a> {
    l: &'a Look,
    active: bool,
    pointed: bool,
    focused: bool,
    chosen: bool,
    previewed: bool,
    keys: bool,
    kept: bool,
    away: bool,
    open: bool,
    busy: bool,
    asleep: bool,
    loading: bool,
    failed: bool,
    picked: bool,
    over: bool,
    private: bool,
    half: bool,
}

impl<'a> TabRow<'a> {
    /// A row at rest.
    pub fn new(l: &'a Look) -> Self {
        TabRow { l, active: false, pointed: false, focused: false, chosen: false, previewed: false, keys: false, kept: false, away: false, open: true, busy: false, asleep: false, loading: false, failed: false, picked: false, over: false, private: false, half: false }
    }

    /// Its page is on screen: the row is lifted and its title semibold.
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// The mouse is on it: its buttons show.
    pub fn pointed(mut self, pointed: bool) -> Self {
        self.pointed = pointed;
        self
    }

    /// The focus is in it: its buttons show.
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Its context menu is open.
    pub fn chosen(mut self, chosen: bool) -> Self {
        self.chosen = chosen;
        self
    }

    /// Its hover preview is showing.
    pub fn previewed(mut self, previewed: bool) -> Self {
        self.previewed = previewed;
        self
    }

    /// The keyboard is on it, while the sidebar has the keys: a frame nothing else wears. It keeps
    /// the look of the tab on screen under it, so the two stay apart and one row can be both.
    pub fn has_keys(mut self, keys: bool) -> Self {
        self.keys = keys;
        self
    }

    /// Its Space keeps it: closing the page leaves the row.
    pub fn kept(mut self, kept: bool) -> Self {
        self.kept = kept;
        self
    }

    /// It is kept, and its page has gone to another address.
    pub fn away(mut self, away: bool) -> Self {
        self.away = away;
        self
    }

    /// It has a page that can be closed.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// Something is being dragged: no button comes or goes under it.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    /// Its page let go of its memory. A kept link with no page looks the same by itself.
    pub fn asleep(mut self, asleep: bool) -> Self {
        self.asleep = asleep;
        self
    }

    /// Its page is on the way.
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// Its page did not load.
    pub fn failed(mut self, failed: bool) -> Self {
        self.failed = failed;
        self
    }

    /// It is one of several picked together.
    pub fn picked(mut self, picked: bool) -> Self {
        self.picked = picked;
        self
    }

    /// Another tab is held over it, and would be paired with it.
    pub fn over(mut self, over: bool) -> Self {
        self.over = over;
        self
    }

    /// It is in the private Space: what is white or grey elsewhere takes that Space's colour.
    pub fn private(mut self, private: bool) -> Self {
        self.private = private;
        self
    }

    /// Half of the row of a pair that is on screen together: smaller, with no room for a mark.
    pub fn half(mut self, half: bool) -> Self {
        self.half = half;
        self
    }

    /// Its buttons show: the mouse or the focus is on it, or its menu is open.
    pub fn lit(&self) -> bool {
        self.pointed || self.focused || self.chosen
    }

    /// No page is running behind it: it sleeps, or it is a kept link at rest.
    fn rests(&self) -> bool {
        self.asleep || self.kept && !self.open
    }

    /// It is kept and its page has gone to another address: a press on its `mark` goes back.
    fn goes_back(&self) -> bool {
        self.kept && self.away
    }

    /// The arrow back to a kept page's own address, once it has gone to another. It goes after the
    /// title, before the close button. Half a row has no room for one.
    pub fn mark(&self) -> Option<El> {
        if self.half || !self.goes_back() {
            return None;
        }
        let l = self.l;
        let glyph = icon(&icons::RETURN_ORIGIN, l.sign(13.5)).color(match (self.private, l.dark) {
            (true, _) => l.private_ink,
            (false, true) => l.foreground,
            (false, false) => l.foreground,
        });
        Some(rune_headless::Button::new(row().size(21.0, 23.0).center().radius(6.0).hover_group().hover_fill(l.accent).cursor(Cursor::Pointer).shrink_by(0.0).child(glyph)).build())
    }

    /// The page's icon, then its title, in the room that is left. The icon fades while no page is
    /// there to see, and a page that did not load has a sign in its place.
    pub fn title(&self, icon: El, words: impl Into<String>) -> Option<El> {
        if self.failed && !self.half {
            let l = self.l;
            let sign = row().size(16.0, 16.0).center().radius(4.0).fill(l.muted).child(text("!").font(l.fixed(11.0, 800.0)).color(l.primary));
            return self.title_after(if self.rests() { sign.opacity(0.48) } else if self.loading { sign.opacity(0.45) } else { sign }, words);
        }
        let fade = match (self.rests(), self.loading || self.failed) {
            (true, _) => Some(0.48),
            (false, true) => Some(0.45),
            (false, false) => None,
        };
        self.title_after(if let Some(o) = fade { icon.opacity(o) } else { icon }, words)
    }

    /// The title after something that is not the page's icon, such as its speaker.
    pub fn title_after(&self, lead: El, words: impl Into<String>) -> Option<El> {
        let l = self.l;
        let font = match (self.half, self.active, l.dark) {
            (true, on, _) => l.font(Text::Detail, if on { 600.0 } else { 450.0 }),
            (_, true, _) => l.strong(),
            (_, false, true) => l.body(),
            (_, false, false) => regular(l),
        };
        // The icon and the title stand on the columns of New tab's plus and words, as a folder's do.
        let (start, gap) = if self.half { (0.0, 6.0) } else { (6.0, 10.0) };
        let r = row().grow(1.0).min_w(0.0).pl(start).gap(gap).center_y();
        // As tall as the half, which starts on a whole point: its middle does not. Rune puts what is
        // in the middle of a box on whole pixels only when the box paints: this paints nothing you see.
        let r = if self.half { r.h_full().fill(l.foreground.alpha(0.001)) } else { r };
        Some(r.child(lead.shrink_by(0.0)).child(text(words.into()).font(font).color(self.title_ink()).truncate().grow(1.0)))
    }

    fn title_ink(&self) -> Color {
        if (self.failed || self.rests()) && !self.active { self.l.muted_foreground } else { self.l.foreground }
    }

    /// The button that closes the page, while it has one and the row is lit or on screen: a cross, or
    /// a line for a kept one, whose row stays. Quiet until the row is lit.
    pub fn close(&self) -> Option<El> {
        let l = self.l;
        // Half a row has room for it only while it is lit.
        if self.busy || !self.open || !(self.lit() || self.active && !self.half) {
            return None;
        }
        let ink = if !l.dark && !self.lit() { l.quiet } else { l.muted_foreground };
        let (w, h, glyph, radius) = if self.half { (18.0, 18.0, 11.0, 5.0) } else { (22.0, 23.0, 14.0, 6.0) };
        let glyph = icon(if self.kept { &icons::MINUS } else { &icons::CLOSE }, l.sign(glyph)).color(ink);
        Some(rune_headless::Button::new(
            row()
                .size(w, h)
                .center()
                .radius(radius)
                .hover_group()
                .hover_fill(l.accent)
                .child(if l.dark { glyph } else { glyph.group_color(l.foreground) }),
        ).build())
    }

    /// The close button's room, for a row that has something before it, which then stays in place.
    pub fn no_close(&self) -> Option<El> {
        Some(el().size(22.0, 23.0).shrink_by(0.0))
    }

    /// The key that goes to the tab (`⌘3`), while ⌘ is held: in the close button's place, so nothing
    /// moves.
    pub fn number(&self, keys: &str) -> Option<El> {
        Some(row().h(23.0).min_w(22.0).shrink_by(0.0).center().child(number_text(self.l, keys)))
    }

    /// The short mark at the edge of a picked row.
    fn picked_mark(&self) -> El {
        let l = self.l;
        let ink = match (self.private, l.dark) {
            (true, _) => l.private,
            (false, true) => l.muted_foreground,
            (false, false) => l.muted_foreground,
        };
        let row_h = l.t.layout.row_height;
        let row_h = if self.half { (row_h - 4.0).max(20.0) } else { row_h };
        let h = 16.0_f32.min((row_h - 4.0).max(8.0));
        el().w(2.0).h(h).radius(1.5).fill(ink).absolute(0.0, ((row_h - h) * 0.5).max(0.0)).transition(Transition::none())
    }

    /// The row, with `parts` in it from the start to the end. One that is `None` is left out.
    pub fn view(&self, parts: impl IntoIterator<Item = Option<El>>) -> El {
        let l = self.l;
        let r = if self.half {
            row().w(0.0).grow(1.0).h_full().px(7.0).gap(6.0).center_y().radius((l.t.radius.control - 1.0).max(2.0))
        } else {
            shell(l)
        };
        let parts = self.picked.then(|| self.picked_mark()).into_iter().chain(parts.into_iter().flatten());
        let r = self.lights(r.children(parts.collect::<Vec<_>>()));
        let r = if self.picked { r.checked(true) } else { r };
        if self.keys { keys_on(r, l, self.active) } else { r }
    }

    /// The fill and the edge of its state. The first that is true wins.
    fn lights(&self, r: El) -> El {
        let (l, half) = (self.l, self.half);
        if self.over {
            held_over(l, r, l.accent, self.private)
        } else if self.active && self.private {
            r.fill(l.tint_lit(l.private)).border(1.0, l.tint_edge(l.private))
        } else if self.active {
            r.fill(l.raised).shade(l.shadow_tab).edge(l.border_tab)
        } else if self.picked {
            r.fill(l.selected)
        } else if self.chosen {
            // The first step only: two lit rows would be told apart by the weight of their words alone.
            r.fill(l.muted)
        } else if self.previewed {
            r.fill(l.accent)
        } else if half {
            // Half a row stands on the pair's tray, not on the window.
            r.hover_fill(l.raised_quiet)
        } else {
            rest(l, r)
        }
    }
}

/// The two halves of a pair that is on screen together, on their tray, as one row of the list.
/// `current`: one of them is on screen, so no line is needed between them.
pub fn pair(l: &Look, private: bool, current: bool, halves: [El; 2]) -> El {
    tray(l, private, current, halves, [l.t.layout.row_height, 16.0])
}

/// Two `halves` on a tray `h` tall, with a line `line_h` tall between them. `wash` is the fill in the
/// dark, and the last two how strong its edge is around the one on screen: private, and in the dark.
pub(crate) fn tray(l: &Look, private: bool, current: bool, [a, b]: [El; 2], [h, line_h]: [f32; 2]) -> El {
    let colour = if private { l.private } else { l.space };
    // In the dark the edge says it: one more step under the lit half would be too pale for its words.
    let fill = if private { l.tint(colour) } else if l.dark { Color::TRANSPARENT } else { l.muted };
    let edge = if current && (private || l.dark) { l.tint_edge(colour) } else { l.border };
    let line = (!current).then(|| el().w(1.0).h(line_h).fill(l.border));
    row().w_full().h(h).padding(2.0).gap(2.0).center_y().radius(l.t.radius.control + 1.0).fill(fill).border(1.0, edge).child(a).children(line).child(b)
}

/// The line that says where a held tab would land.
pub fn insert_line(l: &Look, private: bool) -> Color {
    if private { l.private } else { l.muted_foreground }
}

/// A row or a folder that a held tab would go to: `fill`, and an edge in the colour of that line.
pub(crate) fn held_over(l: &Look, r: El, fill: Color, private: bool) -> El {
    r.fill(fill).border(1.0, insert_line(l, private))
}

/// The shell of a row in the list, a folder's too.
pub(crate) fn shell(l: &Look) -> El {
    row().w_full().h(l.t.layout.row_height).pl(4.0).pr(5.0).gap(3.0).center_y().radius(l.t.radius.control)
}

/// A row at rest: a wash when it is pointed at.
pub(crate) fn rest(l: &Look, r: El) -> El {
    r.hover_fill(l.accent)
}

/// The frame of what the keyboard is on, over a wash. `current` keeps the look of the tab on screen
/// under it. For a shell of the caller's own: a `TabRow`, a `FolderRow` and a `PinTile` have it.
pub fn keys_on(r: El, l: &Look, current: bool) -> El {
    let r = if current { r } else { r.fill(l.secondary) };
    r.border(2.0, l.primary)
}

pub(crate) fn number_text(l: &Look, keys: &str) -> El {
    text(keys.to_string()).font(l.font(Text::Note, 650.0).features("'tnum' 1")).color(l.foreground)
}

/// The room over the first row of a list.
pub const ROW_TOP_FIRST: f32 = 6.0;
/// The room over and under every other row.
pub const ROW_PAD_Y: f32 = 1.0;
/// How far a folder's tab stands in: its icon is under the folder's name.
pub const NESTED: f32 = 26.0;

/// A row in its place in the list. `first` is the list's first; `nested` is in a folder.
pub fn cell(r: El, first: bool, nested: bool) -> El {
    let c = el().w_full().pt(if first { ROW_TOP_FIRST } else { ROW_PAD_Y }).pb(ROW_PAD_Y).child(r);
    if nested { c.pl(NESTED) } else { c }
}

/// The icon of a page that has none of its own: `glyph` on the Space's colour.
pub fn page_icon(l: &Look, glyph: &'static Icon, colour: Color, size: f32) -> El {
    let (fill, ink) = page_colours(l, colour);
    row().size(size, size).center().radius(size * 0.28).fill(fill).child(icon(glyph, (size * 0.72).max(11.0)).color(ink))
}

/// The fill and the ink of a page's stand-in icon: neutral on Air in the dark, where a square of the
/// Space's colour is seen before the folders' own colours are.
pub(crate) fn page_colours(l: &Look, colour: Color) -> (Color, Color) {
    if l.deep { l.no_icon() } else { l.tile(colour) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder_row::FolderRow;
    use crate::pin_tile::PinTile;
    use lointain_core::theme::{Theme, night};

    /// Which buttons show in each state, as each caller had it before the row decided.
    #[test]
    fn the_buttons_follow_the_state() {
        let t = Theme::default_theme();
        let l = Look::new(&t, t.space_color(0));
        for bits in 0..1u32 << 9 {
            let [active, pointed, focused, chosen, kept, away, open, busy, half] = std::array::from_fn(|i| bits >> i & 1 == 1);
            let r = TabRow::new(&l).active(active).pointed(pointed).focused(focused).chosen(chosen).kept(kept).away(away).open(open).busy(busy).half(half);
            let lit = pointed || focused || chosen;
            assert_eq!(r.close().is_some(), open && !busy && (lit || active && !half), "close: {bits:b}");
            assert_eq!(r.mark().is_some(), kept && away && !half, "a half has no room for the arrow: {bits:b}");
            assert_eq!(r.goes_back(), kept && away, "only a kept page that wandered off has an arrow: {bits:b}");
            if kept && !open {
                assert_eq!(r.title_ink(), r.asleep(true).title_ink(), "a kept link with no page rests: {bits:b}");
            }

            let r = PinTile::new(&l).active(active).pointed(pointed).focused(focused).chosen(chosen).open(open).busy(busy).half(half);
            assert_eq!(r.close().is_some(), open && !busy && !half && lit, "a tile: {bits:b}");
            let r = FolderRow::new(&l).pointed(pointed).focused(focused).chosen(chosen).open(open).busy(busy);
            assert_eq!(r.more().is_some(), !busy && (pointed || chosen || focused && open), "a folder: {bits:b}");
            assert_eq!((r.peek([], 2).is_some(), r.peek([], 0).is_some()), (!open, false), "a folder's pages: {bits:b}");
        }
    }

    /// In every state a row can be in: a title is quieter when there is no page to see, but for the one on screen.
    #[test]
    fn the_title_follows_the_state() {
        let air = Theme::default_theme();
        for theme in [air.clone(), night(&air), Theme::dark_theme()] {
            let l = Look::new(&theme, theme.space_color(0));
            for bits in 0..256u32 {
                let [active, pointed, focused, chosen, asleep, failed, kept, loading] = [0, 1, 2, 3, 4, 5, 6, 7].map(|i| bits >> i & 1 == 1);
                let r = TabRow::new(&l).active(active).pointed(pointed).focused(focused).chosen(chosen).asleep(asleep).failed(failed).kept(kept).loading(loading);
                let expect = if (failed || asleep) && !active { l.muted_foreground } else { l.foreground };
                assert_eq!(r.title_ink(), expect, "{bits:08b}");
                assert_eq!(r.lit(), pointed || focused || chosen);
            }
        }
    }
}
