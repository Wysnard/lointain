//! A pinned page: a tile with its icon only, in the grid over the sidebar's list. Its parts read one
//! state, as a `TabRow`'s do.

use rune::{Color, El, el, icon, row};

use crate::sidebar::{PAD, active_fill, hover, pin_fill};
use crate::tab_row::{keys_on, number_text, private_mark};
use crate::{Edges, Look, icons};

/// The least a tile's cell is wide, its room included: how many fit in a row follows from it.
pub const PIN_CELL: f32 = 54.0;
/// A tile's height.
pub const PIN_H: f32 = 42.0;

/// A page that is always there, as an icon.
#[derive(Clone, Copy)]
pub struct PinTile<'a> {
    l: &'a Look,
    active: bool,
    chosen: bool,
    asleep: bool,
    keys: bool,
    private: bool,
    half: bool,
}

impl<'a> PinTile<'a> {
    /// A tile at rest.
    pub fn new(l: &'a Look) -> Self {
        PinTile { l, active: false, chosen: false, asleep: false, keys: false, private: false, half: false }
    }

    /// Its page is on screen: lifted white, or ringed in the Space's colour in the dark.
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Its context menu is open.
    pub fn chosen(mut self, chosen: bool) -> Self {
        self.chosen = chosen;
        self
    }

    /// No page is running behind it.
    pub fn asleep(mut self, asleep: bool) -> Self {
        self.asleep = asleep;
        self
    }

    /// The keyboard is on it, while the sidebar has the keys.
    pub fn has_keys(mut self, keys: bool) -> Self {
        self.keys = keys;
        self
    }

    /// It is in the private Space: on screen, it is ringed in that Space's colour.
    pub fn private(mut self, private: bool) -> Self {
        self.private = private;
        self
    }

    /// Half of the tile of a pair that is on screen together, on the pair's own tray.
    pub fn half(mut self, half: bool) -> Self {
        self.half = half;
        self
    }

    /// The page's icon, 20 points large, fainter when no page is running.
    pub fn icon(&self, icon: El) -> El {
        if self.asleep { icon.opacity(0.45) } else { icon }
    }

    /// The key that goes to the page, in the bottom corner, on a chip: a narrow tile's icon reaches
    /// under it.
    pub fn number(&self, keys: &str) -> El {
        let l = self.l;
        row().pin(None, None, Some(2.0), Some(2.0)).h(15.0).px(3.0).center().radius(4.0).fill(if l.dark { l.surface } else { Color::WHITE }).child(number_text(l, keys))
    }

    /// The button in the top corner that closes the page, while the tile is pointed at. The tile
    /// stays.
    pub fn close(&self) -> El {
        let l = self.l;
        let on = if l.dark { l.surface } else { Color::WHITE };
        row().pin(None, Some(2.0), Some(2.0), None).size(17.0, 17.0).center().radius(5.0).fill(on.alpha(0.92)).hover_fill(on).child(icon(&icons::MINUS, 12.0).color(l.muted))
    }

    /// The tile, with `parts` in it. One that is `None` is left out.
    pub fn view(&self, parts: impl IntoIterator<Item = impl Into<Option<El>>>) -> El {
        let l = self.l;
        let t = row().center().children(parts.into_iter().filter_map(Into::into).collect::<Vec<_>>());
        let t = if self.half {
            t.w(0.0).grow(1.0).h_full().radius((l.t.radius.control - 1.0).max(2.0))
        } else {
            t.h(PIN_H).w_full().radius(l.t.radius.control).fill(match (self.asleep, l.dark) {
                (true, true) => l.wash(0.03),
                (true, false) => pin_fill(l).alpha(pin_fill(l).a * 0.45),
                (false, true) => l.wash(0.06),
                (false, false) => pin_fill(l),
            })
        };
        let t = match (self.active, self.chosen) {
            (true, _) if l.dark || self.private => {
                let m = if self.private { private_mark(l) } else { l.space };
                t.fill(m.alpha(0.22)).border(1.5, m.alpha(0.7))
            }
            (true, _) => t.fill(active_fill()).shade(l.shadow_tab).edge(l.border_tab),
            (_, true) => t.fill(if l.dark { l.wash(0.10) } else { l.ink.alpha(0.06) }).border(1.0, if l.dark { l.accent.alpha(0.55) } else { l.ink.alpha(0.14) }),
            _ => t.hover_fill(match (l.dark, self.half) {
                (true, _) => l.wash(0.10),
                (false, true) => Color::WHITE.alpha(0.52),
                (false, false) => hover(l),
            }),
        };
        if self.keys { keys_on(t, l, self.active) } else { t }
    }
}

/// The grid of pinned tiles in a sidebar `width` wide; each goes in as a `pin_cell`.
pub fn pins(width: f32) -> El {
    row().w(width - 2.0 * PAD + 6.0).flex_wrap().mx(-3.0).my(-3.0)
}

/// A tile in its place in the grid.
pub fn pin_cell(tile: El) -> El {
    el().grow(1.0).min_w(PIN_CELL).padding(3.0).child(tile)
}
