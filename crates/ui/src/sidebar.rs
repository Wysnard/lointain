//! The sidebar whole: `Sidebar`, the column, and the pieces that go in it from the top down (the
//! toolbar, the address, the Space's name, the pinned tiles, the tab rows, the folders, the Spaces
//! at the foot). Each piece is the shell and styling only; the caller adds the key, the label and
//! what pressing, hovering or dragging does (the browser's `view/sidebar.rs`, `view/rows.rs`,
//! `view/pins.rs` and `spaces_footer.rs`, the site's hero, the docs).

use rune::{Color, Cursor, El, Icon, TextStyle, col, el, icon, row, spacer, text};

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

/// A quiet icon in the sidebar, dark themes included.
pub fn glyph_ink(l: &Look) -> Color {
    if l.dark { l.muted } else { icon_ink(l) }
}

/// `glyph` in the quiet ink, darker on Air while the pointer is on the control it is in.
fn quiet_glyph(l: &Look, glyph: &'static Icon, size: f32, ink: Color) -> El {
    let g = icon(glyph, size).color(ink);
    if l.dark { g } else { g.group_color(l.ink) }
}

/// The hover wash of a small button in a row (mark, close): lighter in dark themes.
fn button_hover(l: &Look) -> Color {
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
    el().w_full().px(4.0).child(el().w_full().h(1.0).fill(l.line))
}

// ---- Address ------------------------------------------------------------------------------------

/// The page's address: `site_button` or `address_icon`, then `address_words`, then any badge.
/// `site` is for the first of the two, which brings room of its own.
pub fn address(l: &Look, radius: f32, site: bool, badge: bool) -> El {
    row()
        .w_full()
        .h(36.0)
        .pl(if site { 4.0 } else { 10.0 })
        .pr(if badge { 5.0 } else { 10.0 })
        .gap(if site { 3.0 } else { 8.0 })
        .center_y()
        .radius(radius)
        .fill(if l.dark { l.wash(0.065) } else { Color::WHITE.alpha(0.68) })
        .hover_fill(if l.dark { l.wash(0.10) } else { Color::WHITE.alpha(0.86) })
        .hover_group()
}

/// The icon at the start of an address with nothing to say about its site.
pub fn address_icon(l: &Look, glyph: &'static Icon) -> El {
    quiet_glyph(l, glyph, 14.0, glyph_ink(l))
}

/// The lock at the start of an address, a button to what the site may do.
pub fn site_button(l: &Look, radius: f32, glyph: El, open: bool) -> El {
    let b = row()
        .size(26.0, 26.0)
        .center()
        .radius((radius - 3.0).max(4.0))
        .hover_group()
        .hover_fill(if l.dark { l.wash(0.12) } else { hover(l) })
        .shrink_by(0.0)
        .child(glyph);
    if open { b.fill(if l.dark { l.wash(0.14) } else { l.ink.alpha(0.09) }) } else { b }
}

/// The address itself, or, with no `page`, what to do here.
pub fn address_words(l: &Look, words: &str, page: bool) -> El {
    let t = text(words)
        .font(if l.dark { l.body() } else { regular(l) })
        .color(match page {
            false => l.muted,
            true if l.dark => l.ink,
            true => ink(l),
        })
        .truncate()
        .min_w(0.0)
        .shrink();
    if !l.dark && page { t.group_color(l.ink) } else { t }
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
        .hover_fill(if l.dark { l.wash(0.06) } else { l.ink.alpha(0.045) })
        .child(text(name.to_uppercase()).font(l.label()).color(l.ink.alpha(0.78)).truncate().shrink())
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
        .child(text(n.to_string()).font(l.font(11.5, 550.0)).color(l.ink))
        .child(icon(&icons::CHEVRON_DOWN, 12.0).color(l.ink))
}

/// The box a Space's name is typed in, in the title's place: a `Dot`, a text input and a
/// button to save it.
pub fn name_box(l: &Look, radius: f32, border: Color) -> El {
    let b = row().w_full().h(28.0).pl(6.0).pr(3.0).gap(6.0).center_y().radius(radius).fill(l.surface).border(1.0, border);
    if l.dark { b } else { b.shadow(1.0, 4.0, Color::BLACK.alpha(0.06)) }
}

// ---- Tab row ------------------------------------------------------------------------------------

/// The room over the first row of a list.
pub const ROW_TOP_FIRST: f32 = 6.0;
/// The room over and under every other row.
pub const ROW_PAD_Y: f32 = 1.0;

/// How far a folder's tab stands in, clear of the folder's line.
pub const NESTED: f32 = 24.0;

/// A row in its place in the list. `first` is the list's first; `nested` is in a folder.
pub fn tab_cell(r: El, first: bool, nested: bool) -> El {
    let c = el().w_full().pt(if first { ROW_TOP_FIRST } else { ROW_PAD_Y }).pb(ROW_PAD_Y).child(r);
    if nested { c.pl(NESTED) } else { c }
}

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

/// The key list, a `key_hint` for each, at the sidebar's foot while it has the keys.
pub fn keys_foot(l: &Look, lines: Vec<Vec<El>>) -> El {
    let line = |hints: Vec<El>| row().w_full().gap(10.0).center_y().children(hints);
    col().w_full().h(KEYS_FOOT_H).pt(7.0).gap(6.0).border_sides([1.0, 0.0, 0.0, 0.0], l.line).children(lines.into_iter().map(line).collect::<Vec<_>>())
}

/// How tall the key list is.
pub const KEYS_FOOT_H: f32 = 58.0;

/// The icon of a page that has none of its own: `glyph` on the Space's colour.
pub fn page_icon(l: &Look, glyph: &'static Icon, colour: Color, size: f32) -> El {
    let (fill, ink) = if l.dark { (colour.alpha(0.24), colour) } else { (mix_oklab(l.surface, colour, 0.30).alpha(0.88), mix_oklab(colour, l.ink, 0.58)) };
    row().size(size, size).center().radius(size * 0.28).fill(fill).child(icon(glyph, (size * 0.72).max(11.0)).color(ink))
}

/// The icon of a page that has none of its own where only icons stand, with no title beside them:
/// the first letter of its `site` on the Space's colour, so two of them can be told apart.
pub fn page_letter(l: &Look, site: &str, colour: Color, size: f32) -> El {
    let (fill, ink) = if l.dark { (colour.alpha(0.24), colour) } else { (mix_oklab(l.surface, colour, 0.30).alpha(0.88), mix_oklab(colour, l.ink, 0.58)) };
    let letter: String = site.trim_start_matches("www.").chars().next().into_iter().flat_map(char::to_uppercase).collect();
    row().size(size, size).center().radius(size * 0.28).fill(fill).child(text(letter).font(l.font(size * 0.68, 650.0)).color(ink))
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

/// The mark of a kept tab, for `mark_button`: full when its row is `lit`, faint when no page is
/// running behind it (`dim`). `ink` is `glyph_ink`, or the private Space's own.
pub fn kept_glyph(l: &Look, ink: Color, lit: bool, dim: bool) -> El {
    let alpha = match (lit, dim) {
        (true, _) => 1.0,
        (false, true) => 0.55,
        (false, false) => 0.72,
    };
    quiet_glyph(l, &icons::BOOKMARK_FILLED, 13.0, ink.alpha(alpha))
}

/// The offer to keep a tab, for `mark_button`, while its row is lit.
pub fn keep_glyph(l: &Look) -> El {
    quiet_glyph(l, &icons::BOOKMARK, 13.0, glyph_ink(l))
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

/// The line that opens a new tab, with the key that does it.
pub fn new_tab(l: &Look, height: f32, radius: f32, keys: &str) -> El {
    let quiet = if l.dark { l.muted } else { ink(l) };
    let words = text("New tab").font(if l.dark { l.body() } else { regular(l) }).color(quiet).grow(1.0);
    let r = row()
        .w_full()
        .h(height)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(radius)
        .hover_group()
        .hover_fill(if l.dark { l.wash(0.07) } else { hover(l) })
        .child(quiet_glyph(l, &icons::PLUS, 16.0, glyph_ink(l)))
        .child(if l.dark { words } else { words.group_color(l.ink) });
    match keys {
        "" => r,
        _ if l.dark => r.child(chord(l, keys)),
        _ => r.child(text(keys).font(l.font(11.0, 600.0)).color(l.muted.alpha(0.85))),
    }
}

/// Keys at the end of a line, in a thin outline.
pub fn chord(l: &Look, keys: &str) -> El {
    if keys.is_empty() {
        return el();
    }
    row().h(20.0).px(6.0).center_y().radius(5.0).border(1.0, l.line).child(text(keys.to_string()).font(l.font(11.0, 600.0)).color(l.muted))
}

// ---- Folder -------------------------------------------------------------------------------------
//
// A folder's row is a `tab_row` with `folder_body` and, when it is closed, `folder_peek`. Under an
// open one is `folder_tabs`, with a nested `tab_cell` for each tab.

/// The middle of the folder's icon, which the line under it hangs from.
const LINE_X: f32 = 18.0;

/// The tabs of an open folder, and the line that ties them to its icon, in the folder's `colour`
/// when it has one.
pub fn folder_tabs(l: &Look, rows: Vec<El>, colour: Option<Color>) -> El {
    let c = colour.unwrap_or(l.ink.alpha(if l.dark { 0.20 } else { 0.15 }));
    let line = el().key("folder-line").inert().w(2.0).radius(1.0).fill(c).pin(Some(LINE_X - 1.0), Some(1.0), None, Some(5.0));
    col().w_full().child(line).children(rows)
}

/// The folder's icon, open or closed. `colour` is its own, pulled toward the ink so a pastel still
/// reads.
fn folder_icon(l: &Look, colour: Option<Color>, open: bool) -> El {
    let rest = if l.dark { l.ink } else { ink(l) };
    let tint = colour.map_or(glyph_ink(l), |c| mix_oklab(c, rest, if l.dark { 0.10 } else { 0.22 }));
    icon(if open { &icons::FOLDER_OPEN } else { &icons::FOLDER_CLOSED }, 18.0).color(tint).shrink_by(0.0)
}

/// The folder's icon and its name; `lit` while it is pointed at or its menu is open.
pub fn folder_body(l: &Look, name: impl Into<String>, colour: Option<Color>, open: bool, lit: bool) -> El {
    let rest = if l.dark { l.ink } else { ink(l) };
    let ink = match lit {
        true => l.ink,
        false if l.dark => l.ink.alpha(0.86),
        false => rest,
    };
    // The icon and the name stand on the columns of New tab's plus and words.
    row()
        .grow(1.0)
        .min_w(0.0)
        .pl(5.0)
        .gap(9.0)
        .center_y()
        .child(folder_icon(l, colour, open))
        .child(text(name.into()).font(l.font(l.size, 550.0)).color(ink).truncate().grow(1.0))
}

/// How many page icons a closed folder shows at most when more are left to count.
const PEEK_MAX: usize = 3;
/// How large each of them is.
pub const PEEK_ICON: f32 = 14.0;

/// How many of a closed folder's `tabs` show their icon, in a row with `room` for the folder: up to
/// three, or all of four, which take no more room than three and "+1". The name comes first: they
/// give way, down to the bare count, so that it keeps the room it needs or about eleven letters.
pub fn peek_shown(name: &str, tabs: usize, room: f32) -> usize {
    // What the row spends besides the name and the icons: `folder_body`'s lead, the gap and the ends.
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

/// What a closed folder holds: the icons of its first tabs, 14 pt large, and how many `more` there
/// are. With no icon, only the count.
pub fn folder_peek(l: &Look, pages: Vec<El>, more: usize) -> El {
    let (fill, edge) = if l.dark { (mix_oklab(l.frame, l.ink, 0.14), l.ink.alpha(0.12)) } else { (l.surface, l.ink.alpha(0.09)) };
    let alone = pages.is_empty();
    let chip = |(i, page): (usize, El)| {
        let c = row().size(20.0, 20.0).center().radius(6.0).fill(fill).border(1.0, edge).shrink_by(0.0).child(page);
        // Over the one before by its margin only, so no icon is cut.
        if i > 0 { c.ml(-2.0) } else { c }
    };
    let r = row().center_y().shrink_by(0.0).mr(4.0).children(pages.into_iter().enumerate().map(chip).collect::<Vec<_>>());
    let count = |words: String| text(words).font(l.font(11.0, 500.0).features("'tnum' 1")).color(l.muted).shrink_by(0.0);
    match more {
        0 => r,
        n if alone => r.child(count(n.to_string())),
        n => r.child(count(format!("+{n}")).ml(4.0)),
    }
}

/// The button that opens a folder's menu, while the row is lit: at its end, before the page icons of
/// a closed one.
pub fn folder_more(l: &Look) -> El {
    row().size(22.0, 23.0).center().radius(6.0).hover_fill(button_hover(l)).cursor(Cursor::Pointer).shrink_by(0.0).child(icon(&icons::MORE_HORIZONTAL, 14.0).color(l.muted))
}

/// What an open folder with no tabs says. `over`: a tab is held over it.
pub fn folder_empty(l: &Look, over: bool) -> El {
    let ink = match (over, l.dark) {
        (true, true) => l.ink.alpha(0.86),
        (true, false) => ink(l),
        (false, true) => l.muted.alpha(0.75),
        (false, false) => icon_ink(l).alpha(0.78),
    };
    row().w_full().h(28.0).pl(36.0).center_y().radius(6.0).child(text("Drag tabs here").font(l.font(11.5, 440.0)).color(ink))
}

/// The box a folder's name is typed in, in its row's place: its icon as `folder_body` draws it, then
/// a text input and a button to save it.
pub fn folder_box(l: &Look, height: f32, radius: f32, border: Color, colour: Option<Color>, open: bool) -> El {
    row()
        .w_full()
        .h(height)
        .pl(9.0)
        .pr(5.0)
        .gap(9.0)
        .center_y()
        .radius(radius)
        .fill(l.surface)
        .border(1.0, border)
        .child(folder_icon(l, colour, open))
}

// ---- Pinned tile --------------------------------------------------------------------------------

/// The least a tile's cell is wide, its room included: how many fit in a row follows from it.
pub const PIN_CELL: f32 = 54.0;

/// The grid of pinned tiles in a sidebar `width` wide; each goes in as a `pin_cell`.
pub fn pins(width: f32) -> El {
    row().w(width - 2.0 * PAD + 6.0).flex_wrap().mx(-3.0).my(-3.0)
}

/// A tile in its place in the grid.
pub fn pin_cell(tile: El) -> El {
    el().grow(1.0).min_w(PIN_CELL).padding(3.0).child(tile)
}

/// The button in a tile's corner that closes its page, while the tile is pointed at. The tile stays.
pub fn pin_close(l: &Look) -> El {
    let on = if l.dark { l.surface } else { Color::WHITE };
    row().pin(None, Some(2.0), Some(2.0), None).size(17.0, 17.0).center().radius(5.0).fill(on.alpha(0.92)).hover_fill(on).child(icon(&icons::MINUS, 12.0).color(l.muted))
}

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

// ---- The foot: Spaces ---------------------------------------------------------------------------

/// The foot's height.
pub const FOOT_H: f32 = 32.0;
/// A Space's button, across.
pub const SPACE_SIDE: f32 = 28.0;

/// The line at the foot: a `space_button` for each Space, a spacer, and a few icon buttons.
pub fn foot() -> El {
    row().w_full().h(FOOT_H).center_y()
}

/// A Space's button around its `space_dot`.
pub fn space_button(dot: El) -> El {
    row().size(SPACE_SIDE, SPACE_SIDE).center().radius(SPACE_SIDE * 0.5).shrink_by(0.0).child(dot)
}

/// A Space's dot: full for the one on screen, which goes in a `space_ring`; faint for the others.
/// `over`: a tab is held over it.
pub fn space_dot(l: &Look, colour: Color, current: bool, over: bool) -> El {
    if current {
        return Dot::new(l, colour).size(12.0).view();
    }
    let edge = if l.dark { colour.alpha(0.8) } else { mix_oklab(colour, l.ink, 0.34) };
    el()
        .size(10.0, 10.0)
        .radius(5.0)
        .fill(if over { colour } else { colour.alpha(if l.dark { 0.0 } else { 0.45 }) })
        .edge(if over { (1.0, edge) } else { (1.5, edge) })
}

/// The ring around the dot of the Space on screen, `size` across, held off it by a gap.
pub fn space_ring(ink: Color, size: f32) -> El {
    row().size(size, size).radius(size * 0.5).center().shrink_by(0.0).edge((1.5, ink))
}

/// The ring's colour: a shade deeper than the Space's.
pub fn ring_ink(l: &Look, colour: Color) -> Color {
    mix_oklab(colour, l.ink, 0.48)
}

/// The dot of a Space where something waits for an answer.
pub fn space_asks(l: &Look, dot: El) -> El {
    el()
        .size(16.0, 16.0)
        .child(row().size(16.0, 16.0).center().child(dot).absolute(0.0, 0.0))
        .child(el().size(7.0, 7.0).radius(3.5).fill(l.command_tone().ink).border(1.5, l.page).absolute(10.0, 0.0))
}

/// The hover wash of a Space's button.
pub fn space_hover(l: &Look) -> Color {
    if l.dark { l.wash(0.08) } else { hover(l) }
}

/// Lights an icon button of the foot whose panel or page is open.
pub fn foot_open(b: El, l: &Look) -> El {
    b.fill(if l.dark { l.ink.alpha(0.14) } else { active_fill() }).shade(l.shadow_tab)
}
