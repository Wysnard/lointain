//! A page's row in the sidebar's list: a tab, a kept link, a finished download.
//!
//! A `TabRow` is told once how its page stands, and hands out parts that all read it: the mark, the
//! title, the key, the close button. The caller puts in the ones it wants, in its own order, and
//! says what each does.

use rune::{Color, Cursor, El, Icon, el, icon, row, text};

use crate::sidebar::{active_fill, button_hover, glyph_ink, hover, ink, quiet_glyph, regular};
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
    asleep: bool,
    loading: bool,
    failed: bool,
    fill: Option<(Color, Option<Color>)>,
}

impl<'a> TabRow<'a> {
    /// A row at rest.
    pub fn new(l: &'a Look) -> Self {
        TabRow { l, active: false, pointed: false, focused: false, chosen: false, previewed: false, keys: false, kept: false, asleep: false, loading: false, failed: false, fill: None }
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

    /// A fill of the caller's, and maybe an edge, over the one its state gives: a private Space's,
    /// or a place to drop on.
    pub fn fill(mut self, paint: Option<(Color, Option<Color>)>) -> Self {
        self.fill = paint;
        self
    }

    /// Its buttons show: the mouse or the focus is on it, or its menu is open.
    pub fn lit(&self) -> bool {
        self.pointed || self.focused || self.chosen
    }

    /// The mark of a kept page, a button that lets go of it: full when the row is lit, faint when
    /// no page is running. `ink` is a private Space's own.
    pub fn kept_mark(&self, ink: Option<Color>) -> El {
        let alpha = match (self.lit(), self.asleep) {
            (true, _) => 1.0,
            (false, true) => 0.55,
            (false, false) => 0.72,
        };
        self.mark(quiet_glyph(self.l, &icons::BOOKMARK_FILLED, 13.0, ink.unwrap_or(glyph_ink(self.l)).alpha(alpha))).hover_group()
    }

    /// The offer to keep it, for a row that is lit.
    pub fn keep_mark(&self) -> El {
        self.mark(quiet_glyph(self.l, &icons::BOOKMARK, 13.0, glyph_ink(self.l))).hover_group()
    }

    /// The same button around another glyph, such as the way back to a kept page's own address.
    pub fn mark(&self, glyph: El) -> El {
        row()
            .size(21.0, 23.0)
            .center()
            .radius(6.0)
            .role("button")
            .focusable(true)
            .press_on_return()
            .hover_fill(button_hover(self.l))
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .child(glyph)
    }

    /// The mark's room when none shows, so titles line up.
    pub fn no_mark(&self) -> El {
        el().size(21.0, 23.0).shrink_by(0.0)
    }

    /// The page's icon, then its title, in the room that is left.
    pub fn title(&self, icon: El, words: impl Into<String>) -> El {
        let l = self.l;
        let icon = if self.asleep || self.loading { icon.opacity(if self.asleep { 0.48 } else { 0.45 }) } else { icon };
        let font = match (self.active, l.dark) {
            (true, _) => l.strong(),
            (false, true) => l.body(),
            (false, false) => regular(l),
        };
        row().grow(1.0).min_w(0.0).gap(8.0).center_y().child(icon.shrink_by(0.0)).child(text(words.into()).font(font).color(self.title_ink()).truncate().grow(1.0))
    }

    fn title_ink(&self) -> Color {
        let l = self.l;
        if self.failed {
            l.muted
        } else if self.asleep {
            l.muted.alpha(if l.dark { 0.76 } else { 0.84 })
        } else if self.active || !l.dark && (self.pointed || self.chosen) {
            l.ink
        } else if l.dark {
            l.ink.alpha(0.78)
        } else {
            ink(l)
        }
    }

    /// The button that closes the page: a cross, or a line for a kept one, whose row stays. Quiet
    /// until the row is lit.
    pub fn close(&self) -> El {
        let l = self.l;
        let ink = if !l.dark && !self.lit() { l.muted.alpha(0.68) } else { l.muted };
        let glyph = icon(if self.kept { &icons::MINUS } else { &icons::CLOSE }, 14.0).color(ink);
        row()
            .size(22.0, 23.0)
            .center()
            .radius(6.0)
            .role("button")
            .focusable(true)
            .press_on_return()
            .hover_group()
            .hover_fill(button_hover(l))
            .child(if l.dark { glyph } else { glyph.group_color(l.ink) })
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

    /// The row, with `parts` in it from the start to the end. One that is `None` is left out.
    pub fn view(&self, parts: impl IntoIterator<Item = impl Into<Option<El>>>) -> El {
        let l = self.l;
        let r = shell(l).children(parts.into_iter().filter_map(Into::into).collect::<Vec<_>>());
        let r = match self.fill {
            Some((fill, edge)) => {
                let r = r.fill(fill);
                if let Some(c) = edge { r.border(1.0, c) } else { r }
            }
            None if self.active => r.fill(if l.dark { l.ink.alpha(0.11) } else { active_fill() }).shade(l.shadow_tab).edge(l.border_tab),
            None if self.chosen => r.fill(if l.dark { l.wash(0.08) } else { l.ink.alpha(0.05) }),
            None if self.previewed => r.fill(highlight(l)),
            None => rest(l, r),
        };
        if self.keys { keys_on(r, l, self.active) } else { r }
    }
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
    if l.dark { (colour.alpha(0.24), colour) } else { (crate::mix_oklab(l.surface, colour, 0.30).alpha(0.88), crate::mix_oklab(colour, l.ink, 0.58)) }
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
