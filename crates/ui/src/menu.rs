//! Menus: the card that floats, its rows, the line between groups and the word over one. The tab
//! and page menus, a dropdown's options and the lists behind a toolbar button are all made of these.

use rune::{Color, Cursor, El, Icon, KeyEvent, PointerEvent, ScrollSpec, Shadow, Transition, Tx, col, el, icon, row, text};

use crate::behaviour::{List, ListKeys};
use crate::{Edges, Look, color, contact_shadow, icons, mix_oklab};

/// The height of a row, of the line between two groups with the room around it, and the room
/// between the card's edge and its rows. A menu that must know its height before it is drawn adds
/// these up.
pub const ROW_H: f32 = 31.0;
pub const LINE_H: f32 = 11.0;
pub const PAD: f32 = 6.0;
pub const RADIUS: f32 = 12.0;

/// What a menu is drawn with.
pub struct Colors {
    pub fill: Color,
    /// The hairline around the card, and the lighter one just inside it.
    pub edge: Color,
    pub rim: Color,
    pub line: Color,
    pub ink: Color,
    pub muted: Color,
    pub lit: Color,
    pub danger_ink: Color,
    pub danger_lit: Color,
    pub far: (f32, f32, Color),
    pub near: Shadow,
}

/// The colours of a menu; `glass` when the system blurs what is behind it.
pub fn colors(l: &Look, glass: bool) -> Colors {
    let fill = (if l.dark { l.night_or(color("#201D2C"), l.surface) } else { l.on_surface(color("#FEFEFE")) }).alpha(if glass { 0.96 } else { 1.0 });
    if l.dark {
        Colors {
            fill,
            edge: l.bar_border_or(Color::WHITE.alpha(0.09)),
            rim: l.ink.alpha(0.06),
            line: Color::WHITE.alpha(0.09),
            ink: l.night_or(color("#EFECFA"), l.ink),
            muted: l.night_or(color("#BDB7D3"), mix_oklab(l.muted, l.ink, 0.22)),
            lit: l.raised(color("#383248"), 0.13),
            danger_ink: color("#FFAFA6"),
            danger_lit: l.night_or(color("#482C38"), mix_oklab(l.surface, color("#FFAFA6"), 0.16)),
            far: (10.0, 28.0, Color::BLACK.alpha(0.52)),
            near: contact_shadow(6.0, Color::BLACK.alpha(0.30)),
        }
    } else {
        Colors {
            fill,
            edge: Color::BLACK.alpha(0.09),
            rim: Color::WHITE.alpha(if glass { 0.65 } else { 0.45 }),
            line: Color::BLACK.alpha(0.09),
            ink: color("#212123"),
            muted: color("#606168"),
            lit: color("#171717").alpha(0.065),
            danger_ink: color("#AC3528"),
            danger_lit: l.on_surface(color("#FCECE8")),
            far: (7.0, 25.0, Color::BLACK.alpha(0.12)),
            near: contact_shadow(5.0, Color::BLACK.alpha(0.07)),
        }
    }
}

/// How solid a right-click menu's card is over the blur, at the window's transparency (`0.0` to
/// `0.65`): 96% at None, then 81%, 69% and 57%. The window's frame goes down to 38%, but a menu
/// lies over any page, and below 57% its words can't be read over a black one.
fn solidity(transparency: f32) -> f32 {
    (0.96 - 0.6 * transparency).max(0.57)
}

/// The frame's colour for a card `solid` this much. The card is more solid than the frame, so the
/// same tint would look deeper on it: the difference is the pale frost the frame lies over, and
/// the two look alike over a light page.
fn as_the_frame(l: &Look, transparency: f32, solid: f32) -> Color {
    let frame = l.frame_at(transparency);
    crate::wcag::blend(frame.alpha((frame.a / solid).min(1.0)), color("#F5F5F3")).alpha(solid)
}

/// The colours of a right-click menu: a menu's, on a card in the sidebar's own colour. With
/// `glass`, the blur is behind it and the card lets through as much as that transparency says.
/// A dark card is a menu's, tinted by the Space: Private Night's frame is nearly black.
pub fn colors_in_space(l: &Look, glass: Option<f32>) -> Colors {
    let mut c = colors(l, glass.is_some());
    if !l.dark {
        // The Space's colour is deeper than a menu's near white: its grey and red are too.
        c.muted = color("#505158");
        c.danger_ink = color("#962A1F");
    }
    // A dark card stays as it is: a white page behind it would take its pale words.
    if let Some(t) = glass.filter(|t| *t > 0.0 && !l.dark) {
        c.fill = c.fill.alpha(solidity(t));
        // Grey and red need a nearly white card.
        c.muted = c.ink;
        c.danger_ink = color("#5E0D07");
    }
    if l.dark {
        let tint = |on: Color| mix_oklab(on.alpha(1.0), l.wash, 0.14).alpha(on.a);
        Colors { fill: tint(c.fill), lit: tint(c.lit), danger_lit: tint(c.danger_lit), ..c }
    } else {
        // A lit row is ink over the card, so it takes the colour from under it. The red one too:
        // its pale red would not show on a pink card.
        Colors { fill: as_the_frame(l, glass.unwrap_or(0.0), c.fill.a), danger_lit: c.danger_ink.alpha(0.13), ..c }
    }
}

/// One row of a menu.
pub struct MenuItem<'a> {
    l: &'a Look,
    words: String,
    lead: Option<El>,
    glyph: Option<&'static Icon>,
    keys: String,
    checked: bool,
    submenu: bool,
    danger: bool,
    disabled: bool,
    lit: bool,
    /// On a card tinted by the active Space, and its transparency when the blur is behind it.
    in_space: Option<Option<f32>>,
}

impl<'a> MenuItem<'a> {
    /// A row that says `words`.
    pub fn new(l: &'a Look, words: impl Into<String>) -> Self {
        MenuItem { l, words: words.into(), lead: None, glyph: None, keys: String::new(), checked: false, submenu: false, danger: false, disabled: false, lit: false, in_space: None }
    }

    /// An icon before the words.
    pub fn icon(mut self, glyph: &'static Icon) -> Self {
        self.glyph = Some(glyph);
        self
    }

    /// Something else before the words: a Space's dot, or a page's icon.
    pub fn lead(mut self, lead: El) -> Self {
        self.lead = Some(lead);
        self
    }

    /// The keyboard shortcut that does the same, or another quiet word, at the end of the row.
    pub fn keys(mut self, keys: impl Into<String>) -> Self {
        self.keys = keys.into();
        self
    }

    /// A check mark: this is the picked one, or it is on.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// An arrow: it leads to more rows.
    pub fn submenu(mut self, submenu: bool) -> Self {
        self.submenu = submenu;
        self
    }

    /// Turns red when it is pointed at, for an action that destroys something.
    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }

    /// Faded, and can't be pressed.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Lit, when the arrow keys have moved to it.
    pub fn lit(mut self, lit: bool) -> Self {
        self.lit = lit;
        self
    }

    /// On a card tinted by the active Space.
    fn in_space(mut self, glass: Option<f32>) -> Self {
        self.in_space = Some(glass);
        self
    }

    /// Only what is seen, with its role and name: for a menu that has the keys itself.
    pub fn face(self) -> El {
        let MenuItem { l, .. } = self;
        let c = self.in_space.map_or_else(|| colors(l, false), |glass| colors_in_space(l, glass));
        let lit = self.lit && !self.disabled;
        let hot = if self.danger { c.danger_ink } else { c.ink };
        let shade = |rest: Color| if lit && self.danger { hot } else { rest };
        let end = |g: &'static Icon| icon(g, 13.0).color(shade(c.muted)).group_color(if self.danger { hot } else { c.muted }).shrink_by(0.0);
        let mut r = row()
            .role("menuitem")
            .label(self.words.clone())
            .aria_disabled(self.disabled)
            .w_full()
            .h(ROW_H)
            .px(9.0)
            .gap(10.0)
            .center_y()
            .shrink_by(0.0)
            .radius(RADIUS - PAD)
            .fill(match (lit, self.danger) {
                (false, _) => Color::TRANSPARENT,
                (true, false) => c.lit,
                (true, true) => c.danger_lit,
            });
        if let Some(lead) = self.lead {
            r = r.child(lead);
        } else if let Some(g) = self.glyph {
            r = r.child(icon(g, 15.0).color(shade(c.muted)).group_color(if self.danger { hot } else { c.muted }).shrink_by(0.0));
        }
        // The words take the room themselves: a spacer would cost the row a second gap, and cut
        // "Let go of Space…" short of its key.
        r = r.child(text(self.words).font(l.font(12.5, 450.0)).color(shade(c.ink)).group_color(hot).truncate().min_w(0.0).grow(1.0));
        if self.checked {
            r = r.child(end(&icons::CHECK));
        }
        // After the check, so the words at the ends of the rows line up.
        if !self.keys.is_empty() {
            r = r.child(text(self.keys).font(l.font(12.0, 400.0)).color(shade(c.muted)).group_color(if self.danger { hot } else { c.muted }).shrink_by(0.0));
        }
        if self.submenu {
            r = r.child(end(&icons::CHEVRON_RIGHT));
        }
        if self.disabled { r.opacity(0.45).cursor(Cursor::Default) } else { r }
    }

    /// The row, which runs `f`: a click, Return or Space.
    pub fn press<S: 'static>(self, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        let c = colors(self.l, false);
        let (hover, disabled) = (if self.danger { c.danger_lit } else { c.lit }, self.disabled);
        let r = self.face().focusable(!disabled);
        if disabled { r } else { r.hover_group().press_on_return().hover_fill(hover).cursor(Cursor::Pointer).on_press(f) }
    }
}

/// Where a state keeps the keys of a menu, while it is open. The mouse is at the place given.
pub type KeysOf<S> = fn(&mut S, [f32; 2]) -> Option<&mut ListKeys>;

/// A menu that has the focus itself, with one row lit: a right-click menu, over a page or a tab, in
/// the active Space's colour. The caller keeps its `ListKeys`, places it, and closes it.
pub struct Menu<'a, S> {
    l: &'a Look,
    key: &'static str,
    label: String,
    list: List<'a>,
    held: Option<usize>,
    keys: KeysOf<S>,
    glass: Option<fn(El) -> El>,
    transparency: f32,
    items: usize,
    rows: Vec<El>,
    /// What a screen reader is on, when that is a part of the line that is lit.
    within: Option<String>,
}

impl<'a, S: 'static> Menu<'a, S> {
    /// An empty menu for the lines of `list`, which the caller's keys go through too, with the one
    /// that `now` holds lit. `key` names it on the page, and its rows are `key-item-0` and on. A
    /// screen reader says `label`. `keys` says where the caller keeps them, and is told where the
    /// mouse is.
    pub fn new(l: &'a Look, key: &'static str, label: impl Into<String>, list: List<'a>, now: &ListKeys, keys: KeysOf<S>) -> Self {
        Menu { l, key, label: label.into(), list, held: now.held(), keys, glass: None, transparency: 0.0, items: 0, rows: Vec::new(), within: None }
    }

    /// Puts the system's blur on the layer under the rows, seen through the card as much as the
    /// window's `transparency` says. Call it before the first row, whose ink follows it.
    pub fn glass(mut self, behind: Option<fn(El) -> El>, transparency: f32) -> Self {
        debug_assert!(self.rows.is_empty(), "{}: glass after a row", self.key);
        self.glass = behind;
        self.transparency = transparency;
        self
    }

    fn see_through(&self) -> Option<f32> {
        self.glass.map(|_| self.transparency)
    }

    /// The line between two groups, before the next row.
    pub fn line(mut self) -> Self {
        self.rows.push(line(self.l).key(format!("{}-sep-{}", self.key, self.items)));
        self
    }

    /// The row of the next line, and what a press on it does. What it says, and whether it can be
    /// picked or leads on, is the line's; `dress` adds the rest: an icon, the keys at its end.
    pub fn item(mut self, dress: impl FnOnce(MenuItem<'a>) -> MenuItem<'a>, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        let keys = self.keys;
        let i = self.items;
        let Some(line) = self.list.item(i) else {
            debug_assert!(false, "{}: more rows than lines", self.key);
            return self;
        };
        let off = line.disabled;
        let item = dress(MenuItem::new(self.l, line.words).in_space(self.see_through()).disabled(off).submenu(line.submenu));
        let row = item.lit(self.held == Some(i)).face().key(format!("{}-item-{i}", self.key));
        self.items += 1;
        self.rows.push(if off {
            row
        } else {
            row.cursor(Cursor::Pointer)
                .on_pointer_move_local(move |s: &mut S, ev: PointerEvent, tx: &mut Tx| {
                    let pos = [ev.window_x, ev.window_y];
                    if keys(s, pos).is_some_and(|keys| keys.point(i, pos)) {
                        tx.instant();
                    }
                })
                .on_press(f)
        });
        self
    }

    /// The next line drawn by the caller, for one that is no plain row: a row of colours, or a few
    /// words and a button. `draw` is given the menu's colours and whether the keys are on the line,
    /// and answers with the key of the part they are on, if it has parts. What a press on it does
    /// is the caller's, and Return on it comes to the caller's keys as on any other line.
    pub fn own(mut self, draw: impl FnOnce(&Colors, bool) -> (El, Option<String>)) -> Self {
        let keys = self.keys;
        let i = self.items;
        debug_assert!(self.list.item(i).is_some(), "{}: more rows than lines", self.key);
        let lit = self.held == Some(i);
        let (part, within) = draw(&colors_in_space(self.l, self.see_through()), lit);
        if lit {
            self.within = within;
        }
        self.items += 1;
        self.rows.push(col().w_full().shrink_by(0.0).key(format!("{}-item-{i}", self.key)).child(part).on_pointer_move_local(move |s: &mut S, ev: PointerEvent, tx: &mut Tx| {
            let pos = [ev.window_x, ev.window_y];
            if keys(s, pos).is_some_and(|keys| keys.leave(pos)) {
                tx.instant();
            }
        }));
        self
    }

    /// The menu, there at once and gone at once. `on_key` hears every key, and `close` runs for
    /// Escape and for a press outside.
    pub fn view(self, on_key: impl Fn(&mut S, &KeyEvent, &mut Tx) -> bool + 'static, close: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        debug_assert!(self.list.item(self.items).is_none(), "{}: more lines than rows", self.key);
        let card = card_in(colors_in_space(self.l, self.see_through()), self.rows, self.glass)
            .key(self.key)
            .label(self.label)
            .focusable(true)
            .autofocus()
            .focus_ring(0.0, 0.0, Color::TRANSPARENT)
            .on_key(on_key)
            .on_press(|_: &mut S| {})
            .on_secondary_press(|_: &mut S, _, _| {})
            .modal_tx(true, close)
            .instant_changes()
            .transition(Transition::none());
        match self.held {
            Some(i) => card.active_descendant(self.within.unwrap_or_else(|| format!("{}-item-{i}", self.key))),
            None => card,
        }
    }
}

/// The line between two groups of rows.
pub fn line(l: &Look) -> El {
    el().w_full().px(7.0).py(5.0).shrink_by(0.0).child(el().w_full().h(1.0).fill(colors(l, false).line))
}

/// The word over a group of rows.
pub fn heading(l: &Look, words: &str) -> El {
    row().w_full().px(9.0).pt(4.0).pb(2.0).shrink_by(0.0).child(text(words.to_string()).font(l.label()).color(colors(l, false).muted))
}

/// The card that floats, around `rows`. It scrolls when it is given less height than it needs.
/// With `glass`, `behind` puts the blur on the layer under the rows.
pub fn card(l: &Look, rows: Vec<El>, glass: Option<fn(El) -> El>) -> El {
    card_in(colors(l, glass.is_some()), rows, glass)
}

fn card_in(c: Colors, rows: Vec<El>, glass: Option<fn(El) -> El>) -> El {
    let list = col().w_full().shrink().min_h(0.0).scroll(ScrollSpec::default()).child(col().w_full().children(rows));
    // The colour is on a layer of its own over the blur: macOS drops a fill on the element that
    // carries its material, and the menu would be the material's plain grey.
    let tint = col().w_full().shrink().min_h(0.0).padding(PAD).radius(RADIUS).fill(c.fill).border(1.0, c.rim).child(list);
    let layer = col().w_full().shrink().min_h(0.0).radius(RADIUS).clip_rounded(RADIUS).child(tint)
        // The rows are there with it, and another list takes their place at once: left alone,
        // Rune fades each of them.
        .instant_entrances()
        .instant_changes();
    let layer = match glass {
        Some(behind) => behind(layer),
        None => layer,
    };
    // Only around the card: under it, the shadow would show through and grey the middle.
    col().role("menu").radius(RADIUS).shade(Some(c.far)).box_shadow(c.near).shadow_outside().outline(1.0, 0.0, c.edge).child(layer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wcag::{blend, wcag_contrast};
    use lointain_core::theme::{Theme, night};

    #[test]
    fn a_menu_reads_in_both_looks_and_in_every_space_colour() {
        let air = Theme::default_theme();
        const STEPS: [u8; 6] = [0, 51, 102, 153, 204, 255];
        let mut spaces = air.spaces.clone();
        spaces.extend(STEPS.iter().flat_map(|r| STEPS.iter().flat_map(move |g| STEPS.iter().map(move |b| format!("#{r:02X}{g:02X}{b:02X}")))));
        let dark = night(&air);
        let mut looks: Vec<_> = spaces.iter().map(|hex| (Look::new(&air, hex), Color::WHITE)).collect();
        looks.push((Look::new(&dark, dark.space_color(0)), color("#12101A")));
        for (l, page) in &looks {
            for c in [colors(l, true), colors_in_space(l, Some(0.0))] {
                let fill = blend(c.fill, *page);
                for (what, ink, on, least) in [
                    ("words", c.ink, fill, 7.0),
                    ("words when lit", c.ink, blend(c.lit, fill), 4.5),
                    ("keys", c.muted, fill, 4.5),
                    ("keys when lit", c.muted, blend(c.lit, fill), 4.5),
                    ("red words", c.danger_ink, blend(c.danger_lit, fill), 4.5),
                ] {
                    assert!(wcag_contrast(ink, on) >= least, "{what} in {:?}: {:.2}", l.space, wcag_contrast(ink, on));
                }
                let seen = wcag_contrast(blend(c.danger_lit, fill), fill);
                assert!(seen >= 1.1, "lit red row in {:?}: {seen:.2}", l.space);
            }
        }
    }

    #[test]
    fn a_right_click_menu_takes_the_colour_of_its_space() {
        let air = Theme::default_theme();
        let fill = |i: usize| colors_in_space(&Look::new(&air, air.space_color(i)), None).fill;
        let (blue, pink) = (fill(0), fill(1));
        assert!(blue.b > blue.r + 0.03, "blue: {blue:?}");
        assert!(pink.r > pink.g + 0.03, "pink: {pink:?}");
    }

    #[test]
    fn a_right_click_menu_looks_like_the_sidebar_at_every_transparency() {
        let air = Theme::default_theme();
        let frost = color("#F5F5F3");
        for l in air.spaces.iter().map(|hex| Look::new(&air, hex)) {
            for (level, t) in lointain_core::config::TRANSPARENCY {
                let (side, menu) = (blend(l.frame_at(t), frost), blend(colors_in_space(&l, Some(t)).fill, frost));
                let off = (side.r - menu.r).abs().max((side.g - menu.g).abs()).max((side.b - menu.b).abs());
                assert!(off < 0.03, "{level} in {:?}: {side:?}, not {menu:?}", l.space);
            }
        }
    }

    #[test]
    fn the_colour_is_not_on_the_layer_that_carries_the_blur() {
        let l = Look::new(&Theme::default_theme(), "#E39AAB");
        // macOS drops a fill there, which no headless picture shows.
        card(&l, vec![], Some(|layer| {
            assert_eq!(layer.vis.fill.a, 0.0, "a fill under the system's material is never drawn");
            layer
        }));
    }

    #[test]
    fn a_right_click_menu_lets_more_through_at_each_transparency_and_still_reads() {
        let air = Theme::default_theme();
        const STEPS: [u8; 3] = [0, 128, 255];
        let mut spaces = air.spaces.clone();
        spaces.extend(STEPS.iter().flat_map(|r| STEPS.iter().flat_map(move |g| STEPS.iter().map(move |b| format!("#{r:02X}{g:02X}{b:02X}")))));
        for l in spaces.iter().map(|hex| Look::new(&air, hex)) {
            let mut last = f32::INFINITY;
            for (level, t) in lointain_core::config::TRANSPARENCY {
                let c = colors_in_space(&l, Some(t));
                assert!(c.fill.a < last, "{level}: {} after {last}", c.fill.a);
                last = c.fill.a;
                for page in [Color::WHITE, Color::BLACK] {
                    let fill = blend(c.fill, page);
                    for (what, ink, on, least) in [
                        ("words", c.ink, fill, 4.5),
                        ("words when lit", c.ink, blend(c.lit, fill), 4.0),
                        ("keys", c.muted, fill, 4.5),
                        ("red words", c.danger_ink, blend(c.danger_lit, fill), 3.0),
                    ] {
                        let got = wcag_contrast(ink, on);
                        assert!(got >= least, "{what} at {level} in {:?} over {page:?}: {got:.2}", l.space);
                    }
                }
            }
        }
        let dark = night(&air);
        let l = Look::new(&dark, dark.space_color(0));
        assert_eq!(colors_in_space(&l, Some(0.65)).fill, colors_in_space(&l, Some(0.0)).fill, "a dark card stays solid");
    }
}
