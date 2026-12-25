//! The command bar: the card (`CommandBar`), its rows (`ResultRow`) and the pieces that go in it.
//! How it looks only. The caller says what matches, what a row and a key do, and keeps the text
//! typed (the browser's `bar.rs`, the site's hero, the component docs).

use std::sync::atomic::{AtomicBool, Ordering};

use rune::{Color, Cursor, El, Icon, ScrollSpec, Shadow, Span, SystemMaterial, TextEdit, col, el, icon, rich, row, text, text_input};

use crate::{Edges, Look, ModeTone, icons};

// ---- Tokens -------------------------------------------------------------------------------------

/// A result row: one line, the detail beside the title.
pub const RESULT_ROW: f32 = 43.0;
/// A row of a scope: the detail under the title.
pub const SCOPED_ROW: f32 = 46.0;
/// The line you type in.
pub const HEAD_H: f32 = 58.0;
/// The line of hints at the foot.
pub const FOOT_H: f32 = 36.0;
/// One line that hands what is typed to the person's agent.
const AGENT_H: f32 = 42.0;
/// The hairline over a group: its margins above and below, 1 pt itself.
const RULE: (f32, f32) = (7.0, 5.0);
const SCOPED_RULE: (f32, f32) = (4.0, 2.0);

/// The room above and below the rows, and between two of them.
pub const fn list_spacing(scoped: bool) -> (f32, f32) {
    if scoped { (6.0, 1.0) } else { (9.0, 2.0) }
}

/// How tall a group's [`heading`] is.
pub const fn heading_h(scoped: bool) -> f32 {
    if scoped { 22.0 } else { 24.0 }
}

/// How much room the [`divider`] over a group takes.
pub const fn divider_h(scoped: bool) -> f32 {
    let (above, below) = if scoped { SCOPED_RULE } else { RULE };
    above + 1.0 + below
}

/// How tall the [`agent_strip`] is with this many lines.
pub fn agent_h(lines: usize) -> f32 {
    if lines == 0 { 0.0 } else { AGENT_H + (lines - 1) as f32 * (AGENT_H - 8.0) }
}

/// The height of the buttons for the tab on screen.
pub const HERE_H: f32 = crate::button::Size::Medium.height();

/// Subtle hairline used inside the command bar (header bottom, section dividers).
pub fn line(l: &Look) -> Color {
    if l.dark { l.line } else { l.ink.alpha(0.07) }
}

/// Soft slate-charcoal tint for neutral bar icons on Air light, matching the refined palette.
pub fn icon_ink(l: &Look) -> Color {
    if l.dark { l.muted } else { l.ink.alpha(0.75) }
}

/// Lighter secondary metadata colour for result subtitles and counts, keeping >= 4.5:1 WCAG AA
/// contrast on both unselected and selected rows in Air and Private Night.
pub fn meta(l: &Look, selected: bool) -> Color {
    if l.dark {
        if selected { l.muted } else { l.muted.alpha(0.86) }
    } else {
        l.muted.alpha(0.92)
    }
}

/// Selected row wash: quiet soft ink tint (`#17171710` on Air light, subtle lift on dark).
pub fn selected_wash(l: &Look) -> Color {
    if l.dark { l.wash(0.085) } else { l.ink.alpha(0.063) }
}

/// A result row's corner radius under a bar of radius `bar_radius`.
pub fn row_radius(bar_radius: f32) -> f32 {
    (bar_radius - 6.0).max(4.0)
}

// ---- Key caps -----------------------------------------------------------------------------------

/// The cap's fill, rim and ink at rest.
fn cap_colors(l: &Look) -> (Color, Color, Color) {
    if l.dark {
        (l.ink.alpha(0.08), l.line, l.muted)
    } else {
        (Color::WHITE.alpha(0.76), Color::BLACK.alpha(0.13), l.ink.alpha(0.80))
    }
}

fn cap(bg: Color, border: Color, child: El) -> El {
    row().h(20.0).px(5.5).center_y().radius(5.0).fill(bg).border(1.0, border).child(child)
}

static RETURN_ICON: AtomicBool = AtomicBool::new(false);

/// From now on `↵` is drawn as an icon in key caps. For a web page that has icons: the letters it
/// starts with have every key's sign but this one, and it would fetch all of Inter for it (890 KB).
pub fn draw_return_as_icon() {
    RETURN_ICON.store(true, Ordering::Relaxed);
}

/// A small tactile key cap ("esc", "⌘T", "↵").
pub fn key_cap(l: &Look, keys: &str) -> El {
    let (bg, border, ink) = cap_colors(l);
    let words = |keys: &str| text(keys.to_string()).font(l.font(11.0, 500.0)).color(ink);
    match keys.strip_suffix('↵').filter(|_| RETURN_ICON.load(Ordering::Relaxed)) {
        None => cap(bg, border, words(keys)),
        Some("") => cap(bg, border, icon(&icons::RETURN, 12.0).color(ink)),
        Some(held) => cap(bg, border, row().center_y().gap(1.0).child(words(held)).child(icon(&icons::RETURN, 12.0).color(ink))),
    }
}

/// The Return cap at the end of the selected row, in the danger tone when Enter destroys something.
/// `chord` writes the keys held with it ("⌘↵") in place of the glyph.
pub fn return_cap(l: &Look, danger: bool, chord: Option<&str>) -> El {
    let (bg, border, ink) = if danger {
        let dt = l.danger_tone();
        (if l.dark { dt.fill } else { Color::WHITE.alpha(0.80) }, dt.border, dt.ink)
    } else {
        cap_colors(l)
    };
    cap(
        bg,
        border,
        match chord {
            Some(keys) => text(keys.to_string()).font(l.font(11.0, 500.0)).color(ink),
            None => icon(&icons::RETURN, 12.0).color(ink),
        },
    )
}

/// The digit that runs a row ("⌘3"), at its trailing edge: plain and in one column, so it never
/// reads as the command's own shortcut, which is a key cap. `lit` while ⌘ is held: the digit is
/// all that is left to press.
pub fn row_number(l: &Look, n: usize, lit: bool) -> El {
    let (weight, ink) = if lit { (650.0, l.ink) } else { (450.0, meta(l, false)) };
    row().w(22.0).shrink_by(0.0).center_y().child(text(format!("⌘{n}")).font(l.font(11.5, weight).features("'tnum' 1")).color(ink))
}

/// A footer hint: a key cap and what it does.
pub fn hint(l: &Look, keys: &str, what: &str) -> El {
    row()
        .key(format!("foot-{keys}"))
        .gap(6.0)
        .center_y()
        .child(key_cap(l, keys))
        .child(text(what.to_string()).font(l.font(12.0, 450.0)).color(l.muted))
}

// ---- The card -----------------------------------------------------------------------------------

/// What is behind the card.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Glass {
    #[default]
    Opaque,
    /// The system blurs what is behind the window: the bar in a window of its own.
    Window,
    /// The page around it is blurred: the bar drawn in the same window.
    Inline,
}

/// Air's frosted glass tint (`rgba(252, 253, 255, 0.86)`).
const AIR_GLASS: Color = Color { r: 252.0 / 255.0, g: 253.0 / 255.0, b: 1.0, a: 0.86 };
/// Air's soft contact shadow under the card (`#1421350C`).
const AIR_CONTACT_SHADOW: Color = Color { r: 20.0 / 255.0, g: 33.0 / 255.0, b: 53.0 / 255.0, a: 12.0 / 255.0 };

/// The whole command bar: the line you type in, what was found, and what the keys do.
pub struct CommandBar<'a> {
    l: &'a Look,
    width: Option<f32>,
    glass: Glass,
    head: Option<El>,
    list: Option<El>,
    agent: Option<El>,
    foot: Option<El>,
}

impl<'a> CommandBar<'a> {
    pub fn new(l: &'a Look) -> Self {
        CommandBar { l, width: None, glass: Glass::Opaque, head: None, list: None, agent: None, foot: None }
    }

    /// Exactly this wide. Without it, the bar fills its place up to the theme's `bar_width`.
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    /// What is behind it: solid, or the page blurred through it.
    pub fn glass(mut self, glass: Glass) -> Self {
        self.glass = glass;
        self
    }

    /// The line you type in: a `head` with a `lead`, a `field_slot` and what goes at its end.
    pub fn head(mut self, head: El) -> Self {
        self.head = Some(head);
        self
    }

    /// What was found: a `list` of rows, in a `scroller` when it can be longer than its room.
    pub fn list(mut self, list: El) -> Self {
        self.list = Some(list);
        self
    }

    /// The line under the rows that hands what is typed to the person's agent: an `agent_strip`.
    pub fn agent(mut self, strip: El) -> Self {
        self.agent = Some(strip);
        self
    }

    /// What the keys do now: a `foot` of `hint`s.
    pub fn foot(mut self, foot: El) -> Self {
        self.foot = Some(foot);
        self
    }

    /// The card. Opening, closing and where it goes are the caller's.
    pub fn view(self) -> El {
        let l = self.l;
        let r = l.t.radius.bar;
        let blur = self.glass != Glass::Opaque;
        let fill = if !blur {
            l.surface
        } else if l.dark {
            l.surface.alpha(0.88)
        } else if l.t.name == "Air" {
            AIR_GLASS
        } else {
            l.surface.alpha(0.86)
        };
        // Quiet: no mode stripe; the selected row and its verb say what Return does.
        let mut content = col().w_full().fill(fill);
        let mut foot = self.foot;
        // A web page is built without Rune's layers, which draw a rounded clip inside another: there
        // the fills round their own corners. Everywhere else the clip below does it.
        if cfg!(target_arch = "wasm32") {
            let r = (r - 1.0).max(0.0);
            content = content.radius(r);
            foot = foot.map(|f| f.corners([0.0, 0.0, r, r]));
        }
        if let Some(head) = self.head {
            content = content.child(head.key("bar-head")).child(el().key("bar-sep").w_full().h(1.0).fill(line(l)));
        }
        if let Some(list) = self.list {
            content = content.child(list.key("bar-list"));
        }
        for e in [self.agent, foot].into_iter().flatten() {
            content = content.child(e);
        }
        // The theme's tint on its own layer over the blur, so the bar takes the theme's colour
        // instead of the material's neutral grey. It is clipped to the bar's corners; the shell
        // around it carries the shadow and the edge, which a clip would cut off and the filled
        // content would cover.
        let rim = if l.dark { l.ink.alpha(0.06) } else { Color::WHITE.alpha(if blur { 0.60 } else { 0.45 }) };
        let layer = col().w_full().radius(r).clip_rounded(r).border(1.0, rim).child(content);
        let layer = match self.glass {
            Glass::Opaque => layer,
            Glass::Window => layer.system_material(SystemMaterial::Popover),
            Glass::Inline => layer.backdrop_blur(16.0),
        };
        let card = col().key("bar").role("dialog").label("Command bar").radius(r).shade(l.shadow_bar);
        let mut card = match self.width {
            Some(w) => card.w(w),
            None => card.w_full().max_w(l.t.layout.bar_width),
        };
        card = card.child(layer);
        if l.shadow_bar.is_some() {
            let color = if l.dark { Color::BLACK.alpha(0.28) } else { AIR_CONTACT_SHADOW };
            card = card.box_shadow(Shadow { x: 0.0, y: 3.0, blur: 10.0, spread: 0.0, color, inset: false });
        }
        if l.border_bar.0 > 0.0 {
            card = card.outline(l.border_bar.0, 0.0, l.border_bar.1);
        }
        card
    }
}

// ---- The line you type in -----------------------------------------------------------------------

/// The line at the top: a lead or a scope chip, the field, then what goes at its end.
pub fn head() -> El {
    row().w_full().px(19.0).gap(13.0).center_y()
}

/// The icon before the field, which says what Return is about to do: search, a command, a delete.
/// Red (`danger`) only when it destroys something.
pub fn lead(l: &Look, glyph: &'static Icon, danger: Option<ModeTone>) -> El {
    let ink = danger.map_or_else(|| if l.dark { l.accent } else { icon_ink(l) }, |t| t.ink);
    icon(glyph, 20.0).color(ink).shrink_by(0.0)
}

fn field_font(l: &Look, scoped: bool) -> rune::TextStyle {
    if scoped { l.font(17.0, 450.0).tracking(-0.15) } else { l.font(19.0, 450.0).tracking(-0.2) }
}

/// Where you type. `label` is what a screen reader says it is. A little smaller beside a scope
/// chip (`scoped`), with a red caret for something that destroys (`danger`). The caller adds its key, what it edits and what its keys do.
pub fn field(l: &Look, typed: &TextEdit, label: &str, placeholder: &str, scoped: bool, danger: Option<ModeTone>) -> El {
    let font = field_font(l, scoped);
    let caret = danger.map_or(l.accent, |t| t.ink);
    text_input(typed, font.clone())
        .single_line()
        .label(label.to_string())
        .placeholder(placeholder, l.muted)
        .placeholder_font(if scoped { l.font(15.5, 450.0) } else { font })
        .color(l.ink)
        .caret(caret, caret.alpha(0.3))
        .w_full()
        .h(HEAD_H)
        .align_y(rune::Align::Center)
}

/// The rest of an address, faint after what is typed: Right takes it.
pub fn completion(l: &Look, typed: &str, rest: &str) -> El {
    let spans = vec![Span::new(0, typed.len()).color(Color::TRANSPARENT), Span::new(typed.len(), typed.len() + rest.len()).color(l.muted)];
    rich(format!("{typed}{rest}"), spans).key("bar-completion").font(field_font(l, false)).w_full().h(HEAD_H).align_y(rune::Align::Center)
}

/// The room the field has, over its completion when there is one. Long text scrolls inside it
/// instead of pushing what is at the end of the line out of the bar.
pub fn field_slot(field: El, completion: Option<El>) -> El {
    let slot = el().key("input-slot").grow(1.0).shrink().h(HEAD_H);
    match completion {
        Some(c) => slot.child(c.absolute(0.0, 0.0)).child(field),
        None => slot.child(field),
    }
}

/// How many rows there are, at the end of the line: "8 results".
pub fn count(l: &Look, words: impl Into<String>) -> El {
    text(words.into()).font(l.font(12.0, 400.0)).color(meta(l, false)).shrink_by(0.0)
}

/// Where the choice opens when it is not a new tab: "Beside this tab".
pub fn place_badge(l: &Look, glyph: &'static Icon, words: &str) -> El {
    row()
        .shrink_by(0.0)
        .h(22.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .fill(l.accent.alpha(0.18))
        .child(icon(glyph, 12.0).color(l.accent))
        .child(text(words.to_string()).font(l.font(11.0, 650.0)).color(l.accent))
}

/// What a scope chip starts with.
pub enum ScopeLead {
    /// A Space or a folder, by its colour. It is a button that leaves the scope, with a cross.
    Dot(Color),
    /// A place such as the shelf, by its icon. It is a button too.
    Place(&'static Icon),
    /// A command that asks for more.
    Command(&'static Icon),
    /// Choosing where to search, with the words to search for once there are some.
    Picker { words: bool },
    /// A search on one site: its mark, or its name without one.
    Search(Option<El>),
}

/// What the bar is narrowed to, before the field: a Space, a command, a site to search.
pub fn scope_chip(l: &Look, tone: ModeTone, lead: ScopeLead, name: &str) -> El {
    let words = || text(name.to_string()).font(l.font(13.0, 650.0)).color(tone.ink).truncate();
    let rule = || el().w(1.0).h(12.0).fill(tone.border);
    let chip = |radius: f32, gap: f32| {
        row().label(format!("Scope: {name}")).shrink_by(0.0).h(30.0).max_w(260.0).px(10.0).gap(gap).center_y().radius(radius).fill(tone.fill).border(1.0, tone.border)
    };
    let leaves = |mark: El| {
        let cross = icon(&icons::CLOSE, 12.0).color(l.muted).shrink_by(0.0);
        chip(12.0, 7.0).role("button").hover_fill(l.ink.alpha(0.11)).cursor(Cursor::Pointer).child(mark).child(words()).child(cross)
    };
    match lead {
        ScopeLead::Dot(c) => leaves(el().size(10.0, 10.0).radius(5.0).shrink_by(0.0).fill(c).border(1.0, l.line)),
        ScopeLead::Place(glyph) => leaves(icon(glyph, 14.0).color(tone.ink).shrink_by(0.0)),
        ScopeLead::Command(glyph) => chip(8.0, 6.0).child(icon(glyph, 14.0).color(tone.ink)).child(words()),
        ScopeLead::Picker { words: carried } => {
            let c = chip(999.0, 6.0).child(icon(&icons::SEARCH, 14.0).color(tone.ink));
            if carried { c.child(rule()).child(words()) } else { c }
        }
        ScopeLead::Search(mark) => {
            let c = chip(999.0, 6.0).label(format!("Scope: Search {name}")).child(icon(&icons::SEARCH, 14.0).color(tone.ink.alpha(0.84))).child(rule());
            c.child(mark.unwrap_or_else(words))
        }
    }
}

// ---- The list -----------------------------------------------------------------------------------

/// The rows, their headings and the lines between groups. `scoped` spaces them for the two-line
/// rows of a scope.
pub fn list(scoped: bool) -> El {
    let (pad, gap) = list_spacing(scoped);
    col().w_full().px(8.0).py(pad).gap(gap).role("listbox").label("Results")
}

/// Keeps `list` to `room`, and scrolls the rest.
pub fn scroller(list: El, room: f32) -> El {
    col().w_full().max_h(room).scroll(ScrollSpec::default()).child(list)
}

/// What the rows under it are: "Tabs", drawn in capitals. `scoped` as for the list.
pub fn heading(l: &Look, words: &str, scoped: bool) -> El {
    let words = text(words.to_uppercase()).font(l.font(10.0, 600.0).tracking(0.9)).color(meta(l, false));
    row().w_full().h(heading_h(scoped)).px(12.0).center_y().child(words)
}

/// The hairline over every group but the first. `scoped` as for the list.
pub fn divider(l: &Look, scoped: bool) -> El {
    let (above, below) = if scoped { SCOPED_RULE } else { RULE };
    el().w_full().h(1.0).mt(above).mb(below).fill(line(l))
}

/// What there is to do with the tab on screen, on an empty bar: `Button`s in one line of the list.
pub fn here(buttons: impl IntoIterator<Item = El>) -> El {
    buttons.into_iter().fold(row().w_full().px(5.0).gap(6.0).flex_wrap(), |r, b| r.child(b))
}

/// What the list says when it has no rows.
pub fn empty(l: &Look, words: impl Into<String>) -> El {
    row().h(SCOPED_ROW).px(12.0).center_y().child(text(words.into()).font(l.body()).color(l.muted))
}

/// One thing the bar found, and what Return does with it.
pub struct ResultRow<'a> {
    l: &'a Look,
    title: String,
    lead: Option<El>,
    detail: &'a str,
    hits: Option<&'a [usize]>,
    selected: bool,
    slides: bool,
    danger: bool,
    warned: bool,
    two_lines: bool,
    verb: Option<&'a str>,
    terse: bool,
    chord: Option<&'a str>,
    keys: &'a str,
    number: Option<usize>,
    lit: bool,
    note: Option<&'a str>,
    current: bool,
    options: Option<El>,
    extra: Option<El>,
    height: Option<f32>,
    ink: Option<Color>,
}

impl<'a> ResultRow<'a> {
    pub fn new(l: &'a Look, title: impl Into<String>) -> Self {
        ResultRow {
            l,
            title: title.into(),
            lead: None,
            detail: "",
            hits: None,
            selected: false,
            slides: false,
            danger: false,
            warned: false,
            two_lines: false,
            verb: None,
            terse: false,
            chord: None,
            keys: "",
            number: None,
            lit: false,
            note: None,
            current: false,
            options: None,
            extra: None,
            height: None,
            ink: None,
        }
    }

    /// What it is, before the title: an icon, a site's mark or a Space's dot.
    pub fn lead(mut self, mark: El) -> Self {
        self.lead = Some(mark);
        self
    }

    /// More about it, fainter: a site's address.
    pub fn detail(mut self, words: &'a str) -> Self {
        self.detail = words;
        self
    }

    /// The letters that matched, by their place in the title. They stay dark and the rest fades.
    pub fn hits(mut self, at: &'a [usize]) -> Self {
        self.hits = Some(at);
        self
    }

    /// Return runs this one: it has the wash, the mark at its edge and `verb`.
    pub fn selected(mut self, on: bool) -> Self {
        self.selected = on;
        self
    }

    /// The caller draws the wash and the mark, as one that slides from row to row.
    pub fn slides(mut self, on: bool) -> Self {
        self.slides = on;
        self
    }

    /// It destroys something: red once it is selected.
    pub fn danger(mut self, on: bool) -> Self {
        self.danger = on;
        self
    }

    /// Only its wash is red: a harmless row in a scope that destroys something.
    pub fn warned(mut self, on: bool) -> Self {
        self.warned = on;
        self
    }

    /// The detail goes under the title: the rows of a scope.
    pub fn two_lines(mut self, on: bool) -> Self {
        self.two_lines = on;
        self
    }

    /// What Return does with it, shown while it is selected.
    pub fn verb(mut self, words: &'a str) -> Self {
        self.verb = Some(words);
        self
    }

    /// Leaves out the verb's words and keeps its key, where there is no room.
    pub fn terse(mut self, on: bool) -> Self {
        self.terse = on;
        self
    }

    /// The keys held with Return, in place of its sign: "⌘↵".
    pub fn chord(mut self, keys: Option<&'a str>) -> Self {
        self.chord = keys;
        self
    }

    /// The command's own shortcut.
    pub fn keys(mut self, keys: &'a str) -> Self {
        self.keys = keys;
        self
    }

    /// The digit that runs it with ⌘, at its end until it is selected.
    pub fn number(mut self, n: Option<usize>) -> Self {
        self.number = n;
        self
    }

    /// ⌘ is held: the digit is all that is left to press.
    pub fn lit(mut self, on: bool) -> Self {
        self.lit = on;
        self
    }

    /// A word at its end until it is selected: "Switch to tab".
    pub fn note(mut self, words: Option<&'a str>) -> Self {
        self.note = words;
        self
    }

    /// It is what is set now: it says so, and Return has nothing to do.
    pub fn current(mut self, on: bool) -> Self {
        self.current = on;
        self
    }

    /// What Right does with it, while it is selected: an `options_cue`.
    pub fn options(mut self, cue: Option<El>) -> Self {
        self.options = cue;
        self
    }

    /// A button at its very end.
    pub fn extra(mut self, button: El) -> Self {
        self.extra = Some(button);
        self
    }

    /// Another height, for a list that is not the bar's own.
    pub fn height(mut self, h: f32) -> Self {
        self.height = Some(h);
        self
    }

    /// The title's colour on a card with colours of its own.
    pub fn ink(mut self, c: Color) -> Self {
        self.ink = Some(c);
        self
    }

    /// How it looks, for a caller that makes it something else than an option of a list.
    pub fn face(self) -> El {
        let l = self.l;
        let red = l.danger_tone();
        let ink = if self.danger && self.selected { red.ink } else { self.ink.unwrap_or(l.ink) };
        let font = l.font(14.0, if self.selected { 600.0 } else { 450.0 });
        let title = match self.hits {
            Some(at) => rich(self.title.clone(), spans(&self.title, at, l.ink)).font(font).color(l.muted),
            None => text(self.title.clone()).font(font).color(ink),
        };
        let title = title.truncate();
        let detail = || text(self.detail.to_string()).font(l.font(12.0, 400.0)).color(meta(l, self.selected)).truncate();
        let (h, px, slot) = if self.two_lines { (SCOPED_ROW, 12.0, 22.0) } else { (RESULT_ROW, 13.0, 20.0) };
        let h = self.height.unwrap_or(h);
        let words = if self.two_lines {
            let c = col().grow(1.0).min_w(0.0).gap(1.0).child(title);
            if self.detail.is_empty() { c } else { c.child(detail()) }
        } else {
            let title = title.min_w(0.0).shrink_by(1.0);
            one_line(title, (!self.detail.is_empty()).then(detail))
        };
        let mut r = row().cursor(Cursor::Pointer).w_full().h(h).px(px).gap(12.0).center_y().radius(row_radius(l.t.radius.bar));
        if let Some(mark) = self.lead {
            r = r.child(lead_slot(mark, slot));
        }
        r = r.child(words);
        if !self.selected && let Some(note) = self.note {
            let font = if self.two_lines { l.font(11.0, 500.0) } else { l.font(11.5, 480.0) };
            r = r.child(text(note.to_string()).font(font).color(l.muted).shrink_by(0.0));
        }
        if self.current && (self.two_lines || !self.selected) {
            r = r.child(current_pill(l));
        }
        if !self.keys.is_empty() {
            r = r.child(key_cap(l, self.keys).key("row-keys").shrink_by(0.0));
        }
        if let Some(n) = self.number {
            r = r.shortcut_hint(format!("⌘{n}"));
            // The selected row says ↵ there instead.
            if !self.selected {
                r = r.child(row_number(l, n, self.lit));
            }
        }
        if self.selected {
            if !self.slides {
                let wash = (self.danger || self.warned).then_some(red);
                r = r.fill(wash.map_or_else(|| selected_wash(l), |t| t.row_fill)).child(marker(l, wash.map_or(l.accent, |t| t.ink), h));
            }
            let both = self.options.is_some();
            if let Some(cue) = self.options {
                r = r.child(cue);
            }
            if self.current {
                if !self.two_lines {
                    r = r.child(icon(&icons::CHECK, 14.0).color(if l.dark { l.accent } else { l.ink.alpha(0.72) }));
                }
            } else if let Some(verb) = self.verb {
                if both {
                    r = r.child(el().w(1.0).h(12.0).fill(line(l)).shrink_by(0.0));
                }
                r = r.child(action_cue(l, verb, self.danger, !self.terse, self.chord));
            }
        }
        match self.extra {
            Some(button) => r.child(button),
            None => r,
        }
    }

    /// The row: an option of the list. What a press does is the caller's.
    pub fn view(self) -> El {
        let (title, selected) = (self.title.clone(), self.selected);
        self.face().role("option").label(title).checked(selected)
    }
}

/// The letters at `hits` of `title`, in `ink`, a span for each run of them.
fn spans(title: &str, hits: &[usize], ink: Color) -> Vec<Span> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (i, (at, ch)) in title.char_indices().enumerate() {
        if hits.contains(&i) {
            match runs.last_mut() {
                Some(run) if run.1 == at => run.1 = at + ch.len_utf8(),
                _ => runs.push((at, at + ch.len_utf8())),
            }
        }
    }
    runs.into_iter().map(|(a, b)| Span::new(a, b).color(ink)).collect()
}

/// The square a row's mark sits in.
fn lead_slot(mark: El, size: f32) -> El {
    row().size(size, size).shrink_by(0.0).center().child(mark)
}

/// A title, and its detail beside it when there is one. The detail gives way first.
fn one_line(title: El, detail: Option<El>) -> El {
    match detail {
        Some(d) => row().grow(1.0).min_w(0.0).gap(10.0).center_y().child(title).child(d.min_w(0.0).shrink_by(4.0)),
        None => title.grow(1.0),
    }
}

fn current_pill(l: &Look) -> El {
    row()
        .h(20.0)
        .px(7.0)
        .gap(4.0)
        .center_y()
        .radius(10.0)
        .fill(l.wash(0.06))
        .child(icon(&icons::CHECK, 11.0).color(l.muted))
        .child(text("Current").font(l.font(11.0, 600.0)).color(l.muted))
}

/// The fine 2pt mark flush at the selected row's leading edge, on a row `h` tall.
pub fn marker(l: &Look, ink: Color, h: f32) -> El {
    el().key("row-marker").absolute(0.0, (h - 16.0) / 2.0).size(2.0, 16.0).radius(1.0).fill(if l.dark { ink } else { ink.alpha(0.95) })
}

/// What Return does on the selected row: the verb (when there is room) and the Return cap.
fn action_cue(l: &Look, verb: &str, danger: bool, show_verb: bool, chord: Option<&str>) -> El {
    let mut cue = row().key("row-action").shrink_by(0.0).gap(8.0).center_y();
    if show_verb {
        let ink = if danger { l.danger_tone().ink } else { l.muted };
        cue = cue.child(text(verb.to_string()).font(l.font(12.0, if danger { 600.0 } else { 450.0 })).color(ink));
    }
    cue.child(return_cap(l, danger, chord))
}

/// Says that Right opens more to do with the selected row, `label` for a screen reader. A button:
/// a press on it does the same.
pub fn options_cue(l: &Look, label: &str) -> El {
    row()
        .role("button")
        .label(label.to_string())
        .shrink_by(0.0)
        .gap(5.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .child(key_cap(l, "→"))
        .child(text("Options").font(l.font(11.5, 450.0)).color(l.muted))
}

// ---- The agent's line and the foot --------------------------------------------------------------

/// The lines for the person's agent, under the rows.
pub fn agent_strip(l: &Look, lines: Vec<El>) -> El {
    let strip = col().w_full().h(agent_h(lines.len())).px(8.0).justify_center().border_sides([1.0, 0.0, 0.0, 0.0], line(l));
    lines.into_iter().fold(strip, |s, e| s.child(e))
}

/// A button that hands what is typed to the person's agent, with its key if there is one. Not a row of the list,
/// so it has no number, and it is `lit` only while ⌥ is held.
pub fn agent_line(l: &Look, mark: El, name: &str, detail: Option<&str>, keys: &str, lit: bool) -> El {
    let title = text(name.to_string()).font(l.font(13.5, 580.0)).color(l.ink).min_w(0.0).truncate();
    let detail = detail.filter(|d| !d.is_empty()).map(|d| text(d.to_string()).font(l.font(12.0, 400.0)).color(meta(l, lit)).truncate());
    let h = AGENT_H - 9.0;
    let button = row()
        .role("button")
        .label(name.to_string())
        .w_full()
        .h(h)
        // The columns of a result row. No fill until the pointer is on it: a filled row reads as
        // the selected one.
        .px(13.0)
        .gap(12.0)
        .center_y()
        .radius(9.0)
        .hover_fill(l.ink.alpha(if l.dark { 0.12 } else { 0.085 }))
        .cursor(Cursor::Pointer)
        .child(lead_slot(mark, 20.0))
        .child(one_line(if detail.is_some() { title.shrink_by(0.0) } else { title }, detail));
    let button = if keys.is_empty() { button } else { button.shortcut_hint(keys.to_string()).child(key_cap(l, keys)) };
    if lit { button.fill(selected_wash(l)).child(marker(l, l.accent, h)) } else { button }
}

/// The line at the bottom that says what the keys do now: `hint`s, with the way out at its end.
pub fn foot(l: &Look) -> El {
    let (fill, edge) = if l.dark { (0.035, l.line) } else { (0.025, l.ink.alpha(0.055)) };
    row().w_full().h(FOOT_H).px(16.0).gap(16.0).center_y().fill(l.ink.alpha(fill)).border_sides([1.0, 0.0, 0.0, 0.0], edge)
}
