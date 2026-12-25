//! The sidebar's look: its tokens, the tab row and the pinned tile. Each piece is the shell and
//! styling only; the caller adds the key, the label and what pressing, hovering or dragging does
//! (the browser's `view/rows.rs` and `view/pins.rs`, the site's hero).

use rune::{Color, Cursor, El, Icon, TextStyle, el, icon, row, text};

use crate::{Edges, Look, mix_oklab};

// ---- Tokens -------------------------------------------------------------------------------------

/// Air Refined sidebar text at rest (light mode; dark and Private Night keep the theme's body).
pub fn regular(l: &Look) -> TextStyle {
    l.font(l.size, 400.0)
}

/// Opaque space-harmonized slate for inactive sidebar labels (~#343d49 on Personal Blue,
/// keeping >= 7:1 WCAG AAA contrast across every Space pastel tint in linear sRGB).
pub fn ink(l: &Look) -> Color {
    mix_oklab(l.ink, l.frame, 0.20)
}

/// Opaque space-harmonized slate for quiet sidebar icons at rest (~#404957 on Personal Blue).
pub fn icon_ink(l: &Look) -> Color {
    mix_oklab(l.ink, l.frame, 0.28)
}

/// A sidebar control's hover wash on Air.
pub fn hover(l: &Look) -> Color {
    l.ink.alpha(0.075)
}

/// A pinned tile's resting fill on Air.
pub fn pin_fill(l: &Look) -> Color {
    l.ink.alpha(0.05)
}

/// The active tab's or tile's lifted white on Air.
pub fn active_fill() -> Color {
    Color::WHITE.alpha(0.94)
}

/// The hover wash of a small button in a row (mark, close): lighter in dark themes.
fn button_hover(l: &Look) -> Color {
    if l.dark { l.wash(0.10) } else { hover(l) }
}

// ---- Tab row ------------------------------------------------------------------------------------

/// The tab row's shell at `height` with corner `radius`: the leading mark slot, the body and any
/// trailing buttons go in as children, in that order.
pub fn tab_row(height: f32, radius: f32) -> El {
    row().w_full().h(height).pl(4.0).pr(5.0).gap(3.0).center_y().radius(radius)
}

/// How a tab row is lit (the browser's private, selected and drop-target fills are its own).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RowFill {
    /// The tab on screen: lifted white with the theme's tab shadow and border.
    Active,
    /// Its context menu is open.
    Chosen,
    /// Its hover preview is showing.
    Highlighted,
    /// At rest: a wash on hover only.
    Rest,
}

/// Lights a tab row.
pub fn tab_row_fill(r: El, l: &Look, fill: RowFill) -> El {
    match fill {
        RowFill::Active => r.fill(if l.dark { l.ink.alpha(0.11) } else { active_fill() }).shade(l.shadow_tab).edge(l.border_tab),
        RowFill::Chosen => r.fill(if l.dark { l.wash(0.08) } else { l.ink.alpha(0.05) }),
        RowFill::Highlighted => r.fill(if l.dark { l.wash(0.08) } else { l.ink.alpha(0.055) }),
        RowFill::Rest => r.hover_fill(if l.dark { l.wash(0.06) } else { hover(l) }),
    }
}

/// The row (or tile) the keyboard is on while the sidebar has the keys: a 2pt accent frame, which
/// nothing else in the sidebar wears, over a wash. `current` keeps the look of the tab on screen
/// under the frame, so the two stay apart and one row can be both.
pub fn keys_on(r: El, l: &Look, current: bool) -> El {
    let r = if current { r } else { r.fill(l.ink.alpha(if l.dark { 0.10 } else { 0.06 })) };
    r.border(2.0, l.accent)
}

/// One key and its word, in the key list at the sidebar's foot.
pub fn key_hint(l: &Look, keys: &str, word: &str) -> El {
    row().gap(5.0).center_y().shrink_by(0.0).child(crate::bar::key_cap(l, keys)).child(text(word.to_string()).font(l.font(11.5, 450.0)).color(l.muted))
}

/// The leading 21×23 mark button (keep, release, return to the original address) around `glyph`.
pub fn mark_button(l: &Look, glyph: El) -> El {
    row()
        .size(21.0, 23.0)
        .center()
        .radius(6.0)
        .role("button")
        .focusable(true)
        .press_on_return()
        .hover_fill(button_hover(l))
        .cursor(Cursor::Pointer)
        .shrink_by(0.0)
        .child(glyph)
}

/// The mark slot's room when no mark shows, so titles line up.
pub fn mark_spacer() -> El {
    el().size(21.0, 23.0).shrink_by(0.0)
}

/// What a tab title says about its page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TitleInk {
    /// The page did not load.
    Failed,
    /// No page is running (a resting kept link, a sleeping tab).
    Dim,
    /// Active, or pointed at on Air.
    Strong,
    /// Everything else.
    Rest,
}

/// The title's colour.
pub fn title_ink(l: &Look, t: TitleInk) -> Color {
    match t {
        TitleInk::Failed => l.muted,
        TitleInk::Dim => {
            if l.dark {
                l.muted.alpha(0.76)
            } else {
                l.muted.alpha(0.84)
            }
        }
        TitleInk::Strong => l.ink,
        TitleInk::Rest => {
            if l.dark {
                l.ink.alpha(0.78)
            } else {
                ink(l)
            }
        }
    }
}

/// The title's type: semibold for the active tab.
pub fn title_font(l: &Look, active: bool) -> TextStyle {
    if active {
        l.strong()
    } else if l.dark {
        l.body()
    } else {
        regular(l)
    }
}

/// The row's body: the page's icon, then its title.
pub fn tab_body(lead: El, title: impl Into<String>, font: TextStyle, ink: Color) -> El {
    row().grow(1.0).min_w(0.0).gap(8.0).center_y().child(lead.shrink_by(0.0)).child(text(title.into()).font(font).color(ink).truncate().grow(1.0))
}

/// The trailing 22×23 close button. `quiet` dims it on Air while the row is lit but not pointed at.
pub fn close_button(l: &Look, glyph: &'static Icon, quiet: bool) -> El {
    let c = if !l.dark && quiet { l.muted.alpha(0.68) } else { l.muted };
    let mut g = icon(glyph, 14.0).color(c);
    if !l.dark {
        g = g.group_color(l.ink);
    }
    row()
        .size(22.0, 23.0)
        .center()
        .radius(6.0)
        .role("button")
        .focusable(true)
        .press_on_return()
        .hover_group()
        .hover_fill(button_hover(l))
        .child(g)
}

/// The key that goes to a tab (`⌘3`), while ⌘ is held: in the close button's place, so nothing moves.
pub fn tab_number(l: &Look, keys: &str) -> El {
    row().h(23.0).min_w(22.0).shrink_by(0.0).center().child(number_text(l, keys))
}

fn number_text(l: &Look, keys: &str) -> El {
    text(keys.to_string()).font(l.font(11.0, 650.0).features("'tnum' 1")).color(l.ink)
}

// ---- Pinned tile --------------------------------------------------------------------------------

/// A pinned tile's height.
pub const PIN_H: f32 = 42.0;

/// The pinned tile's shell: `PIN_H` tall, full width, at rest. `resting` (no page running) fades it.
pub fn pin_tile(tile: El, l: &Look, radius: f32, resting: bool) -> El {
    let pin_bg = pin_fill(l);
    tile.h(PIN_H).w_full().radius(radius).fill(if resting {
        if l.dark { l.wash(0.03) } else { pin_bg.alpha(pin_bg.a * 0.45) }
    } else if l.dark {
        l.wash(0.06)
    } else {
        pin_bg
    })
}

/// The tile on screen. `mark` is the private space's colour while browsing privately; dark themes
/// ring it in the space's colour, Air lifts it white.
pub fn pin_active(tile: El, l: &Look, mark: Option<Color>) -> El {
    if l.dark || mark.is_some() {
        let m = mark.unwrap_or(l.space);
        tile.fill(m.alpha(0.22)).border(1.5, m.alpha(0.7))
    } else {
        tile.fill(active_fill()).shade(l.shadow_tab).edge(l.border_tab)
    }
}

/// The same key in a tile's bottom corner, on a chip: a narrow tile's icon reaches under it.
pub fn pin_number(l: &Look, keys: &str) -> El {
    row().pin(None, None, Some(2.0), Some(2.0)).h(15.0).px(3.0).center().radius(4.0).fill(if l.dark { l.surface } else { Color::WHITE }).child(number_text(l, keys))
}

/// The tile whose context menu is open.
pub fn pin_chosen(tile: El, l: &Look) -> El {
    let ring = if l.dark { l.accent.alpha(0.55) } else { l.ink.alpha(0.14) };
    tile.fill(if l.dark { l.wash(0.10) } else { l.ink.alpha(0.06) }).border(1.0, ring)
}

/// A whole tile's hover wash.
pub fn pin_hover(l: &Look) -> Color {
    if l.dark { l.wash(0.10) } else { hover(l) }
}
