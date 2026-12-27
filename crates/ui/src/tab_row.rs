//! A page's row in the sidebar's list: a tab, a kept link, a finished download.
//!
//! A `TabRow` is told once how its page stands, and hands out parts that all read it: the mark, the
//! title, the key, the close button. The caller puts in the ones it wants, in its own order, and
//! says what each does.

use rune::{Color, Cursor, El, Icon, Transition, el, icon, row, text};

use crate::sidebar::{active_fill, button_hover, glyph_ink, hover, ink, quiet_glyph, regular};
use crate::{Edges, Look, color, icons, mix_oklab};

/// What the mark at the start of a row does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    /// Goes back to a kept page's own address, once it has gone to another.
    Back,
    /// Lets go of a kept page.
    Release,
    /// Keeps the page.
    Keep,
    /// None shows.
    None,
}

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

    /// No page is running behind it: a kept link at rest, or a tab that sleeps.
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

    /// What its `mark` does.
    pub fn marks(&self) -> Mark {
        match (self.kept, self.away) {
            (true, true) => Mark::Back,
            (true, false) => Mark::Release,
            _ if self.lit() && !self.busy => Mark::Keep,
            _ => Mark::None,
        }
    }

    /// The button at the start: a full bookmark for a kept page, an outline to keep one while the row
    /// is lit, an arrow back to a kept page's own address. With none of them, only its room, so
    /// titles line up.
    pub fn mark(&self) -> El {
        let l = self.l;
        let ink = if self.private { private_ink(l) } else { glyph_ink(l) };
        let glyph = match self.marks() {
            Mark::None => return el().size(21.0, 23.0).shrink_by(0.0),
            Mark::Keep => quiet_glyph(l, &icons::BOOKMARK, 13.0, glyph_ink(l)),
            Mark::Release => quiet_glyph(l, &icons::BOOKMARK_FILLED, 13.0, ink.alpha(match (self.lit(), self.asleep) {
                (true, _) => 1.0,
                (false, true) => 0.55,
                (false, false) => 0.72,
            })),
            Mark::Back => icon(&icons::RETURN_ORIGIN, 13.5).color(match (self.private, l.dark) {
                (true, _) => ink,
                (false, true) => l.ink,
                (false, false) => l.ink.alpha(0.85),
            }),
        };
        row().size(21.0, 23.0).center().radius(6.0).role("button").focusable(true).press_on_return().hover_group().hover_fill(button_hover(l)).cursor(Cursor::Pointer).shrink_by(0.0).child(glyph)
    }

    /// The page's icon, then its title, in the room that is left. The icon fades while no page is
    /// there to see.
    pub fn title(&self, icon: El, words: impl Into<String>) -> El {
        let fade = match (self.asleep, self.loading || self.half && self.failed) {
            (true, _) => Some(0.48),
            (false, true) => Some(0.45),
            (false, false) => None,
        };
        self.title_after(if let Some(o) = fade { icon.opacity(o) } else { icon }, words)
    }

    /// The title after something that is not the page's icon, such as its speaker.
    pub fn title_after(&self, lead: El, words: impl Into<String>) -> El {
        let l = self.l;
        let font = match (self.half, self.active, l.dark) {
            (true, on, _) => l.font(12.0, if on { 600.0 } else { 450.0 }),
            (_, true, _) => l.strong(),
            (_, false, true) => l.body(),
            (_, false, false) => regular(l),
        };
        let gap = if self.half { 6.0 } else { 8.0 };
        let r = row().grow(1.0).min_w(0.0).gap(gap).center_y();
        // As tall as the half, which starts on a whole point: its middle does not.
        let r = if self.half { r.h_full() } else { r };
        r.child(lead.shrink_by(0.0)).child(text(words.into()).font(font).color(self.title_ink()).truncate().grow(1.0))
    }

    fn title_ink(&self) -> Color {
        let l = self.l;
        if self.failed {
            l.muted
        } else if self.asleep {
            l.muted.alpha(if l.dark { 0.76 } else { 0.84 })
        } else if self.active || !l.dark && (self.pointed || self.chosen) {
            if self.half && l.dark { l.ink.alpha(0.96) } else { l.ink }
        } else if l.dark {
            l.ink.alpha(0.78)
        } else if self.half {
            tray_ink(l)
        } else {
            ink(l)
        }
    }

    /// The button that closes the page, while it has one and the row is lit or on screen: a cross, or
    /// a line for a kept one, whose row stays. Quiet until the row is lit.
    pub fn close(&self) -> Option<El> {
        let l = self.l;
        // Half a row has room for it only while it is lit.
        if self.busy || !self.open || !(self.lit() || self.active && !self.half) {
            return None;
        }
        let ink = if !l.dark && !self.lit() { l.muted.alpha(0.68) } else { l.muted };
        let (w, h, glyph, radius) = if self.half { (18.0, 18.0, 11.0, 5.0) } else { (22.0, 23.0, 14.0, 6.0) };
        let glyph = icon(if self.kept { &icons::MINUS } else { &icons::CLOSE }, glyph).color(ink);
        Some(row()
            .size(w, h)
            .center()
            .radius(radius)
            .role("button")
            .focusable(true)
            .press_on_return()
            .hover_group()
            .hover_fill(button_hover(l))
            .child(if l.dark { glyph } else { glyph.group_color(l.ink) }))
    }

    /// The close button's room, for a row that has something before it, which then stays in place.
    pub fn no_close(&self) -> El {
        el().size(22.0, 23.0).shrink_by(0.0)
    }

    /// The key that goes to the tab (`⌘3`), while ⌘ is held: in the close button's place, so nothing
    /// moves.
    pub fn number(&self, keys: &str) -> El {
        row().h(23.0).min_w(22.0).shrink_by(0.0).center().child(number_text(self.l, keys))
    }

    /// The short mark at the edge of a picked row.
    fn picked_mark(&self) -> El {
        let l = self.l;
        let ink = match (self.private, l.dark) {
            (true, _) => private_mark(l).alpha(0.82),
            (false, true) => l.ink.alpha(0.64),
            (false, false) => color("#596570"),
        };
        let row_h = l.t.layout.row_height;
        let row_h = if self.half { (row_h - 4.0).max(20.0) } else { row_h };
        let h = 16.0_f32.min((row_h - 4.0).max(8.0));
        el().w(2.0).h(h).radius(1.5).fill(ink).absolute(0.0, ((row_h - h) * 0.5).max(0.0)).transition(Transition::none())
    }

    /// The row, with `parts` in it from the start to the end. One that is `None` is left out.
    pub fn view(&self, parts: impl IntoIterator<Item = impl Into<Option<El>>>) -> El {
        let l = self.l;
        let r = if self.half {
            row().w(0.0).grow(1.0).h_full().px(7.0).gap(6.0).center_y().radius((l.t.radius.control - 1.0).max(2.0))
        } else {
            shell(l)
        };
        let parts = self.picked.then(|| self.picked_mark()).into_iter().chain(parts.into_iter().filter_map(Into::into));
        let r = self.lights(r.children(parts.collect::<Vec<_>>()));
        let r = if self.picked { r.checked(true) } else { r };
        if self.keys { keys_on(r, l, self.active) } else { r }
    }

    /// The fill and the edge of its state. The first that is true wins.
    fn lights(&self, r: El) -> El {
        let (l, half) = (self.l, self.half);
        // Half a row stands on the pair's tray, not on the window.
        let white = |alpha: f32| Color::WHITE.alpha(alpha);
        if self.over {
            held_over(l, r, if l.dark { l.wash(0.11) } else { l.ink.alpha(0.06) }, self.private)
        } else if self.active && self.private {
            let m = private_mark(l);
            r.fill(m.alpha(if half && l.dark { 0.22 } else { 0.16 })).border(1.0, m.alpha(if half { 0.45 } else { 0.35 }))
        } else if self.active {
            r.fill(if l.dark { l.ink.alpha(if half { 0.14 } else { 0.11 }) } else { active_fill() }).shade(l.shadow_tab).edge(l.border_tab)
        } else if self.picked {
            r.fill(match (self.private, l.dark) {
                (true, true) => white(0.095),
                (false, true) => l.ink.alpha(0.11),
                (_, false) => mix_oklab(color("#DEE2E5"), l.frame, 0.22),
            })
        } else if self.chosen {
            r.fill(match (half, l.dark) {
                (true, true) => l.wash(0.10),
                (true, false) => white(0.55),
                (false, true) => l.wash(0.08),
                (false, false) => l.ink.alpha(0.05),
            })
        } else if self.previewed {
            r.fill(match (half, l.dark) {
                (true, true) => l.wash(0.10),
                (true, false) => white(0.75),
                (false, _) => highlight(l),
            })
        } else if half {
            r.hover_fill(if l.dark { l.wash(0.08) } else { white(0.52) })
        } else {
            rest(l, r)
        }
    }
}

/// The colour of the private Space.
pub fn private_mark(l: &Look) -> Color {
    if l.t.name == "Private" { l.accent } else { color("#8E74F0") }
}

/// The same for text and icons: on a light theme's own colours the lavender is too pale to read, so
/// it goes to a deep violet (the fills and edges keep the lavender).
pub fn private_ink(l: &Look) -> Color {
    if l.t.name != "Private" && !l.dark { color("#4B32B8") } else { private_mark(l) }
}

/// The line that says where a held tab would land.
pub fn insert_line(l: &Look, private: bool) -> Color {
    if private {
        private_mark(l).alpha(if l.dark { 0.85 } else { 0.78 })
    } else if l.dark {
        l.muted.alpha(0.90)
    } else {
        mix_oklab(l.muted, l.frame, 0.22)
    }
}

/// A row or a folder that a held tab would go to: `fill`, and an edge in the colour of that line.
pub(crate) fn held_over(l: &Look, r: El, fill: Color, private: bool) -> El {
    r.fill(fill).border(1.0, insert_line(l, private))
}

/// The Space's colour at lightness `target_l`, no stronger than `max_c`.
pub fn space_tone(space: Color, target_l: f32, max_c: f32) -> Color {
    let mut lab = space.to_oklab();
    let chroma = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
    if chroma > max_c && chroma > 1e-5 {
        let scale = max_c / chroma;
        lab[1] *= scale;
        lab[2] *= scale;
    }
    lab[0] = target_l;
    Color::from_oklab(lab)
}

/// The ink of what stands on the tray of a pair: its other half, and a split's own buttons.
pub fn tray_ink(l: &Look) -> Color {
    if l.dark { l.ink.alpha(0.88) } else { space_tone(l.space, 0.328, 0.034) }
}

/// The shell of a row in the list, a folder's too.
pub(crate) fn shell(l: &Look) -> El {
    row().w_full().h(l.t.layout.row_height).pl(4.0).pr(5.0).gap(3.0).center_y().radius(l.t.radius.control)
}

/// A row that stands out a little.
pub(crate) fn highlight(l: &Look) -> Color {
    if l.dark { l.wash(0.08) } else { l.ink.alpha(0.055) }
}

/// A row at rest: a wash when it is pointed at.
pub(crate) fn rest(l: &Look, r: El) -> El {
    r.hover_fill(if l.dark { l.wash(0.06) } else { hover(l) })
}

/// The frame of what the keyboard is on, over a wash. `current` keeps the look of the tab on screen
/// under it. For a shell of the caller's own: a `TabRow`, a `FolderRow` and a `PinTile` have it.
pub fn keys_on(r: El, l: &Look, current: bool) -> El {
    let r = if current { r } else { r.fill(l.ink.alpha(if l.dark { 0.10 } else { 0.06 })) };
    r.border(2.0, l.accent)
}

pub(crate) fn number_text(l: &Look, keys: &str) -> El {
    text(keys.to_string()).font(l.font(11.0, 650.0).features("'tnum' 1")).color(l.ink)
}

/// The room over the first row of a list.
pub const ROW_TOP_FIRST: f32 = 6.0;
/// The room over and under every other row.
pub const ROW_PAD_Y: f32 = 1.0;
/// How far a folder's tab stands in, clear of the folder's line.
pub const NESTED: f32 = 24.0;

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

/// The fill and the ink of a page's stand-in icon.
pub(crate) fn page_colours(l: &Look, colour: Color) -> (Color, Color) {
    if l.dark { (colour.alpha(0.24), colour) } else { (mix_oklab(l.surface, colour, 0.30).alpha(0.88), mix_oklab(colour, l.ink, 0.58)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lointain_core::theme::{Theme, night};

    /// In every state a row can be in, its title has the ink the browser's rows had when each caller
    /// worked it out: not loaded, then no page, then on screen or pointed at, then the rest.
    #[test]
    fn the_title_follows_the_state() {
        let air = Theme::default_theme();
        for theme in [air.clone(), night(&air)] {
            let l = Look::new(&theme, theme.space_color(0));
            for bits in 0..256u32 {
                let [active, pointed, focused, chosen, asleep, failed, kept, loading] = [0, 1, 2, 3, 4, 5, 6, 7].map(|i| bits >> i & 1 == 1);
                let r = TabRow::new(&l).active(active).pointed(pointed).focused(focused).chosen(chosen).asleep(asleep).failed(failed).kept(kept).loading(loading);
                let expect = match (failed, asleep) {
                    (true, _) => l.muted,
                    (_, true) => l.muted.alpha(if l.dark { 0.76 } else { 0.84 }),
                    _ if active || !l.dark && (pointed || chosen) => l.ink,
                    _ => if l.dark { l.ink.alpha(0.78) } else { ink(&l) },
                };
                assert_eq!(r.title_ink(), expect, "{bits:08b}");
                assert_eq!(r.lit(), pointed || focused || chosen);
            }
        }
    }
}
