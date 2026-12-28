//! The sidebar whole: `Sidebar`, the column, and what is only there: the toolbar, the address, the
//! Space's name, New tab, the key list, the foot. What goes in its list has a file of its own:
//! `tab_row.rs`, `folder_row.rs`, `pin_tile.rs`, `space_dot.rs`. Each piece is the shell and styling
//! only; the caller adds the key, the label and what pressing, hovering or dragging does (the
//! browser's `view/sidebar.rs`, `view/rows.rs`, `view/pins.rs` and `spaces_footer.rs`, the site's
//! hero, the docs).

use rune::{Color, El, Icon, TextStyle, col, el, icon, row, spacer, text};

use crate::labels::Dot;
use crate::{Edges, Look, icons, mix_oklab};

// ---- Tokens -------------------------------------------------------------------------------------

/// Air Refined sidebar text at rest (light mode; dark and Private Night keep the theme's body).
pub fn regular(l: &Look) -> TextStyle {
    l.font(l.size, 400.0)
}

/// Opaque space-harmonized slate for inactive sidebar labels (~#343d49 on Personal Blue,
/// keeping >= 7:1 WCAG AAA contrast across every Space pastel tint in linear sRGB).
pub fn ink(l: &Look) -> Color {
    mix_oklab(l.foreground, l.sidebar, 0.20)
}

/// Opaque space-harmonized slate for quiet sidebar icons at rest (~#404957 on Personal Blue).
pub fn icon_ink(l: &Look) -> Color {
    mix_oklab(l.foreground, l.sidebar, 0.28)
}

/// A sidebar control's hover wash on Air.
pub fn hover(l: &Look) -> Color {
    l.foreground.alpha(0.075)
}

/// A pinned tile's resting fill on Air.
pub fn pin_fill(l: &Look) -> Color {
    l.foreground.alpha(0.05)
}

/// The active tab's or tile's lifted white on Air.
pub fn active_fill(l: &Look) -> Color {
    l.gloss.alpha(0.94)
}

/// A quiet icon in the sidebar, dark themes included.
pub fn glyph_ink(l: &Look) -> Color {
    if l.dark { l.muted_foreground } else { icon_ink(l) }
}

/// `glyph` in the quiet ink, darker on Air while the pointer is on the control it is in.
pub(crate) fn quiet_glyph(l: &Look, glyph: &'static Icon, size: f32, ink: Color) -> El {
    let g = icon(glyph, size).color(ink);
    if l.dark { g } else { g.group_color(l.foreground) }
}

/// The hover wash of a small button in a row (mark, close): lighter in dark themes.
pub(crate) fn button_hover(l: &Look) -> Color {
    if l.dark { l.wash(0.10) } else { hover(l) }
}

// ---- The column ---------------------------------------------------------------------------------

/// The room left and right of everything in the sidebar.
pub const PAD: f32 = 10.0;
/// The room between its parts.
pub const GAP: f32 = 10.0;

/// The sidebar: a column with the toolbar and the address on top, the Space's own part in the
/// middle, which takes the room left over, and the Spaces at the foot. Nothing in it has a fill:
/// it is drawn on the window's own colour.
pub struct Sidebar<'a> {
    l: &'a Look,
    floating: bool,
    toolbar: Option<El>,
    address: Option<El>,
    space: Option<El>,
    under: Vec<El>,
    foot: Option<El>,
    over: Vec<El>,
}

impl<'a> Sidebar<'a> {
    /// As wide as the theme's `sidebar_width`, its padding counted.
    pub fn new(l: &'a Look) -> Self {
        Sidebar { l, floating: false, toolbar: None, address: None, space: None, under: Vec::new(), foot: None, over: Vec::new() }
    }

    /// In a card that slides over the page: its own padding, and no toolbar.
    pub fn floating(mut self, floating: bool) -> Self {
        self.floating = floating;
        self
    }

    /// The line at the top, a `toolbar`.
    pub fn toolbar(mut self, toolbar: El) -> Self {
        self.toolbar = Some(toolbar);
        self
    }

    /// The address of the page on screen, an `address`.
    pub fn address(mut self, address: El) -> Self {
        self.address = Some(address);
        self
    }

    /// The Space's own part, a `space_pane`: its name, its pinned tiles and its `list`.
    pub fn space(mut self, space: El) -> Self {
        self.space = Some(space);
        self
    }

    /// A panel between the list and the foot, such as downloads. They stack in the order given.
    pub fn under(mut self, panel: Option<El>) -> Self {
        self.under.extend(panel);
        self
    }

    /// The Spaces, a `foot`.
    pub fn foot(mut self, foot: El) -> Self {
        self.foot = Some(foot);
        self
    }

    /// What floats over the column, such as a menu. It places itself.
    pub fn over(mut self, panel: Option<El>) -> Self {
        self.over.extend(panel);
        self
    }

    /// The sidebar.
    pub fn view(self) -> El {
        let c = col().w(self.l.t.layout.sidebar_width).h_full().px(PAD).pb(if self.floating { 6.0 } else { PAD }).gap(GAP);
        let c = if self.floating { c.pt(8.0) } else { c };
        let top = self.toolbar.filter(|_| !self.floating).into_iter().chain(self.address).chain(self.space);
        c.children(top.chain(self.under).chain(self.foot).chain(self.over).collect::<Vec<_>>())
    }
}

/// The line at the very top; its buttons go in as children and end at the right. `lights` leaves
/// room for the window's own buttons.
pub fn toolbar(lights: bool) -> El {
    let r = row().w_full().h(38.0).center_y().gap(2.0);
    if lights { r.child(el().w(74.0)).child(spacer()) } else { r.child(spacer()) }
}

/// The Space's own part, between the address and the foot: its name, its pinned tiles and its
/// list. It takes the room left over.
pub fn space_pane() -> El {
    col().w_full().min_h(0.0).grow(1.0).gap(GAP)
}

/// How far the list fades at an edge that hides rows; a tab brought into view stops clear of it.
pub const SCROLL_FADE: f32 = 16.0;

/// Everything under the pinned tiles, in one list with one scroll. Its edges fade while rows hide
/// under them.
pub fn list() -> El {
    col().w_full().min_h(0.0).grow(1.0).gap(GAP).scroll(rune::ScrollSpec::default()).scroll_edge_fade(SCROLL_FADE).scroll_margin(SCROLL_FADE)
}

/// A hairline between two parts of the list.
pub fn rule(l: &Look) -> El {
    el().w_full().px(4.0).child(el().w_full().h(1.0).fill(l.border))
}

// ---- Address ------------------------------------------------------------------------------------

/// The page's address: `site_button` or `address_icon`, then `address_words`, then any badge.
/// `site` is for the first of the two, which brings room of its own.
pub fn address(l: &Look, site: bool, badge: bool) -> El {
    row()
        .w_full()
        .h(36.0)
        .pl(if site { 4.0 } else { 10.0 })
        .pr(if badge { 5.0 } else { 10.0 })
        .gap(if site { 3.0 } else { 8.0 })
        .center_y()
        .radius(l.t.radius.control)
        .fill(if l.dark { l.wash(0.065) } else { l.gloss.alpha(0.68) })
        .hover_fill(if l.dark { l.wash(0.10) } else { l.gloss.alpha(0.86) })
        .hover_group()
}

/// The icon at the start of an address with nothing to say about its site.
pub fn address_icon(l: &Look, glyph: &'static Icon) -> El {
    quiet_glyph(l, glyph, 14.0, glyph_ink(l))
}

/// The lock at the start of an address, a button to what the site may do.
pub fn site_button(l: &Look, glyph: El, open: bool) -> El {
    let b = row()
        .size(26.0, 26.0)
        .center()
        .radius((l.t.radius.control - 3.0).max(4.0))
        .hover_group()
        .hover_fill(if l.dark { l.wash(0.12) } else { hover(l) })
        .shrink_by(0.0)
        .child(glyph);
    if open { b.fill(if l.dark { l.wash(0.14) } else { l.foreground.alpha(0.09) }) } else { b }
}

/// The address itself, or, with no `page`, what to do here.
pub fn address_words(l: &Look, words: &str, page: bool) -> El {
    let t = text(words)
        .font(if l.dark { l.body() } else { regular(l) })
        .color(match page {
            false => l.muted_foreground,
            true if l.dark => l.foreground,
            true => ink(l),
        })
        .truncate()
        .min_w(0.0)
        .shrink();
    if !l.dark && page { t.group_color(l.foreground) } else { t }
}

// ---- The Space's name ---------------------------------------------------------------------------

/// The line with the Space's name: its colour, then `space_name`.
pub fn space_title(l: &Look, colour: Color) -> El {
    row().w_full().h(22.0).pl(6.0).pr(3.0).gap(5.0).center_y().child(Dot::new(l, colour).view())
}

/// The Space's name, in capitals.
pub fn space_name(l: &Look, name: &str) -> El {
    row()
        .grow(1.0)
        .min_w(0.0)
        .h(22.0)
        .px(3.0)
        .center_y()
        .radius(5.0)
        .hover_fill(if l.dark { l.wash(0.06) } else { l.foreground.alpha(0.045) })
        .child(text(name.to_uppercase()).font(l.label()).color(l.foreground.alpha(0.78)).truncate().shrink())
}

/// How many Spaces there are, after the name, when their dots do not all fit at the foot.
pub fn spaces_count(l: &Look, n: usize) -> El {
    row()
        .h(22.0)
        .px(6.0)
        .gap(3.0)
        .center_y()
        .shrink_by(0.0)
        .radius(6.0)
        .fill(l.wash(0.045))
        .hover_fill(l.wash(0.09))
        .child(text(n.to_string()).font(l.font(11.5, 550.0)).color(l.foreground))
        .child(icon(&icons::CHEVRON_DOWN, 12.0).color(l.foreground))
}

/// The box a Space's name is typed in, in the title's place: a `Dot`, a text input and a
/// button to save it. `wrong`: the name can't be used.
pub fn name_box(l: &Look, wrong: bool) -> El {
    let border = match (wrong, l.dark) {
        (true, _) => l.danger_tone().ink,
        (_, true) => l.primary.alpha(0.65),
        _ => l.quiet,
    };
    let b = row().w_full().h(28.0).pl(6.0).pr(3.0).gap(6.0).center_y().radius(l.t.radius.control).fill(l.card).border(1.0, border);
    if l.dark { b } else { b.shade(l.shadow_control) }
}

// ---- New tab and the key list --------------------------------------------------------------------

/// One key and its word, in the key list at the sidebar's foot.
pub fn key_hint(l: &Look, keys: &str, word: &str) -> El {
    row().gap(5.0).center_y().shrink_by(0.0).child(crate::bar::key_cap(l, keys)).child(text(word.to_string()).font(l.font(11.5, 450.0)).color(l.muted_foreground))
}

/// The key list, a `key_hint` for each, at the sidebar's foot while it has the keys.
pub fn keys_foot(l: &Look, lines: Vec<Vec<El>>) -> El {
    let line = |hints: Vec<El>| row().w_full().gap(10.0).center_y().children(hints);
    col().w_full().h(KEYS_FOOT_H).pt(7.0).gap(6.0).border_sides([1.0, 0.0, 0.0, 0.0], l.border).children(lines.into_iter().map(line).collect::<Vec<_>>())
}

/// How tall the key list is.
pub const KEYS_FOOT_H: f32 = 58.0;

/// The line that opens a new tab, with the key that does it.
pub fn new_tab(l: &Look, keys: &str) -> El {
    let quiet = if l.dark { l.muted_foreground } else { ink(l) };
    let words = text("New tab").font(if l.dark { l.body() } else { regular(l) }).color(quiet).grow(1.0);
    let r = row()
        .w_full()
        .h(l.t.layout.row_height)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(l.t.radius.control)
        .hover_group()
        .hover_fill(if l.dark { l.wash(0.07) } else { hover(l) })
        .child(quiet_glyph(l, &icons::PLUS, 16.0, glyph_ink(l)))
        .child(if l.dark { words } else { words.group_color(l.foreground) });
    match keys {
        "" => r,
        _ if l.dark => r.child(chord(l, keys)),
        _ => r.child(text(keys).font(l.font(11.0, 600.0)).color(l.muted_foreground.alpha(0.85))),
    }
}

/// Keys at the end of a line, in a thin outline.
pub fn chord(l: &Look, keys: &str) -> El {
    if keys.is_empty() {
        return el();
    }
    row().h(20.0).px(6.0).center_y().radius(5.0).border(1.0, l.border).child(text(keys.to_string()).font(l.font(11.0, 600.0)).color(l.muted_foreground))
}

// ---- The foot: Spaces ---------------------------------------------------------------------------

/// The foot's height.
pub const FOOT_H: f32 = 32.0;
/// The line at the foot: a `SpaceDot` for each Space, a spacer, and a few icon buttons.
pub fn foot() -> El {
    row().w_full().h(FOOT_H).center_y()
}

/// Lights an icon button of the foot whose panel or page is open.
pub fn foot_open(b: El, l: &Look) -> El {
    b.fill(if l.dark { l.lift(0.14) } else { active_fill(l) }).shade(l.shadow_tab)
}
