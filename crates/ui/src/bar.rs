//! The command bar: the card (`CommandBar`), the parts of it that change with how it stands
//! (`BarParts`) and the pieces that do not. Its rows are in `result_row.rs`.
//! How it looks only. The caller says what matches, what a row and a key do, and keeps the text
//! typed (the browser's `bar.rs`, the site's hero, the component docs).

use crate::Text;
use std::sync::atomic::{AtomicBool, Ordering};

use lointain_core::theme::Theme;
use rune::{Color, Cursor, El, Icon, ScrollSpec, Span, SystemMaterial, TextEdit, auto_grow, col, el, icon, rich, row, text, text_input};

use crate::result_row::{beside_field, lead_slot, one_line};
use crate::{Edges, Look, ModeTone, icons};

// ---- Tokens -------------------------------------------------------------------------------------

/// A result row: one line, the detail beside the title.
pub const RESULT_ROW: f32 = 43.0;
/// A row of a scope: the detail under the title.
pub const SCOPED_ROW: f32 = 46.0;
/// The line you type in, while it is one line.
pub const HEAD_H: f32 = 58.0;
/// How far above and below its lines the field takes a click.
const FIELD_PAD: f32 = 18.0;
/// The most lines it grows to. Longer text scrolls in them.
pub const FIELD_LINES: usize = 4;
/// The line of hints at the foot.
pub const FOOT_H: f32 = 36.0;
/// One line that hands what is typed to the person's agent.
const AGENT_H: f32 = 42.0;

/// How tall the [`agent_strip`] is with this many lines.
pub fn agent_h(l: &Look, lines: usize) -> f32 {
    let one = l.tall(AGENT_H);
    if lines == 0 { 0.0 } else { one + (lines - 1) as f32 * (one - 8.0) }
}

/// The height of the buttons for the tab on screen.
pub const HERE_H: f32 = crate::button::Size::Medium.height();

/// A result row's corner radius under a bar of radius `bar_radius`.
pub fn row_radius(bar_radius: f32) -> f32 {
    (bar_radius - 6.0).max(4.0)
}

// ---- Key caps -----------------------------------------------------------------------------------

/// The cap's fill, rim and ink at rest.
fn cap_colors(l: &Look) -> (Color, Color, Color) {
    (l.raised_quiet, l.border, l.muted_foreground)
}

fn cap(l: &Look, bg: Color, border: Color, child: El) -> El {
    row().h(l.tall(20.0)).px(5.5).center_y().radius(5.0).fill(bg).border(1.0, border).child(child)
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
    let words = |keys: &str| text(keys.to_string()).font(l.font(Text::Note, 500.0)).color(ink);
    match keys.strip_suffix('↵').filter(|_| RETURN_ICON.load(Ordering::Relaxed)) {
        None => cap(l, bg, border, words(keys)),
        Some("") => cap(l, bg, border, icon(&icons::RETURN, l.sign(12.0)).color(ink)),
        Some(held) => cap(l, bg, border, row().center_y().gap(1.0).child(words(held)).child(icon(&icons::RETURN, l.sign(12.0)).color(ink))),
    }
}

/// The Return cap at the end of the selected row, in the danger tone when Enter destroys something.
/// `chord` writes the keys held with it ("⌘↵") in place of the glyph.
pub fn return_cap(l: &Look, danger: bool, chord: Option<&str>) -> El {
    let (bg, border, ink) = if danger {
        let dt = l.danger_tone();
        (dt.fill, dt.border, dt.ink)
    } else {
        cap_colors(l)
    };
    cap(
        l,
        bg,
        border,
        match chord {
            Some(keys) => text(keys.to_string()).font(l.font(Text::Note, 500.0)).color(ink),
            None => icon(&icons::RETURN, l.sign(12.0)).color(ink),
        },
    )
}

/// The digit that runs a row ("⌘3"), at its trailing edge: plain and in one column, so it never
/// reads as the command's own shortcut, which is a key cap. `lit` while ⌘ is held: the digit is
/// all that is left to press.
pub fn row_number(l: &Look, n: usize, lit: bool) -> El {
    let (weight, ink) = if lit { (650.0, l.foreground) } else { (450.0, l.quiet) };
    row().w(l.tall(22.0)).shrink_by(0.0).center_y().child(text(format!("⌘{n}")).font(l.font(Text::Note, weight).features("'tnum' 1")).color(ink))
}

/// A footer hint: a key cap and what it does.
pub fn hint(l: &Look, keys: &str, what: &str) -> El {
    row()
        .key(format!("foot-{keys}"))
        .gap(6.0)
        .center_y()
        .child(key_cap(l, keys))
        .child(text(what.to_string()).font(l.font(Text::Detail, 450.0)).color(l.muted_foreground))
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
        let fill = if blur { l.glass(l.card) } else { l.card };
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
            content = content.child(head.key("bar-head")).child(el().key("bar-sep").w_full().h(1.0).fill(l.border));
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
        let layer = col().w_full().radius(r).clip_rounded(r).border(1.0, l.rim).child(content);
        let layer = match self.glass {
            Glass::Opaque => layer,
            Glass::Window => layer.system_material(SystemMaterial::Popover),
            Glass::Inline => layer.backdrop_blur(16.0),
        };
        let card = col().radius(r).shade(l.shadow_bar);
        let mut card = match self.width {
            Some(w) => card.w(w),
            None => card.w_full().max_w(l.t.layout.bar_width),
        };
        card = card.child(layer);
        if l.shadow_bar.is_some() {
            card = card.shade(l.shadow_near);
        }
        if l.border_bar.0 > 0.0 {
            card = card.outline(l.border_bar.0, 0.0, l.border_bar.1);
        }
        rune_headless::Dialog::new("bar").content_key("bar").label("Command bar").content(card).build_panel()
    }
}

// ---- What follows from how it stands ------------------------------------------------------------

/// The room things take in the bar's list, for a caller that must know where a row stands before it
/// is drawn. The rows of a scope have two lines, and stand closer together.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spacing {
    /// Above the first row and below the last.
    pub pad: f32,
    /// Between two things.
    pub gap: f32,
    /// A row.
    pub row: f32,
    /// The heading of a group.
    pub heading: f32,
    /// Above and below the hairline over a group, 1 pt itself.
    rule: (f32, f32),
}

impl Spacing {
    pub fn of(t: &Theme, scoped: bool) -> Self {
        if scoped {
            Spacing { pad: 6.0, gap: 1.0, row: t.tall(SCOPED_ROW), heading: t.tall(22.0), rule: (4.0, 2.0) }
        } else {
            Spacing { pad: 9.0, gap: 2.0, row: t.tall(RESULT_ROW), heading: t.tall(24.0), rule: (7.0, 5.0) }
        }
    }

    /// The hairline over a group, with its room.
    pub fn divider(&self) -> f32 {
        self.rule.0 + 1.0 + self.rule.1
    }
}

/// The parts of the bar that change with how it stands: narrowed to one place or not, and whether
/// Return destroys something. Said here once, for all of them.
#[derive(Clone, Copy)]
pub struct BarParts<'a> {
    l: &'a Look,
    scoped: bool,
    danger: bool,
    one_line: bool,
}

impl<'a> BarParts<'a> {
    /// The parts of a bar that looks everywhere, and destroys nothing.
    pub fn new(l: &'a Look) -> Self {
        BarParts { l, scoped: false, danger: false, one_line: false }
    }

    /// It is narrowed to one thing, which a `chip` names: rows of two lines, closer together.
    pub fn scoped(mut self, scoped: bool) -> Self {
        self.scoped = scoped;
        self
    }

    /// Return destroys something: the icon, the chip and the caret are red.
    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }

    /// What is typed stays on one line, and scrolls sideways: an address, or a bar with room for
    /// no more.
    pub fn one_line(mut self, one_line: bool) -> Self {
        self.one_line = one_line;
        self
    }

    fn tone(&self) -> ModeTone {
        if self.danger { self.l.danger_tone() } else { self.l.quiet_tone() }
    }

    fn field_font(&self) -> rune::TextStyle {
        self.l.font(Text::Field, 450.0).tracking(-0.2)
    }

    /// The room things take in the list.
    pub fn spacing(&self) -> Spacing {
        Spacing::of(&self.l.t, self.scoped)
    }

    /// The icon before the field, which says what Return is about to do: search, a command, a
    /// delete.
    pub fn lead(&self, glyph: &'static Icon) -> El {
        let l = self.l;
        let ink = match (self.danger, l.dark) {
            (true, _) => l.danger_tone().ink,
            (false, true) => l.primary,
            (false, false) => l.muted_foreground,
        };
        icon(glyph, 20.0).color(ink).shrink_by(0.0)
    }

    /// What the bar is narrowed to, in place of the `lead`: a Space, a command, a site to search.
    pub fn chip(&self, lead: ScopeLead, name: &str) -> El {
        scope_chip(self.l, self.tone(), lead, name)
    }

    /// Where you type. `label` is what a screen reader says it is. The caller adds its key, what it
    /// edits and what its keys do.
    pub fn field(&self, typed: &TextEdit, label: &str, placeholder: &str) -> El {
        let l = self.l;
        let font = self.field_font();
        let line = font.line_px();
        let caret = if self.danger { l.danger_tone().ink } else { l.primary };
        let field = text_input(typed, font.clone());
        // A long link in a sentence breaks where the line ends, and a space typed there goes to the
        // next, with the caret.
        let field = if self.one_line { field.single_line() } else { field.wrap_anywhere().wrap_trailing_spaces() };
        field
            .label(label.to_string())
            .placeholder(placeholder, l.muted_foreground)
            .placeholder_font(if self.scoped { l.font(Text::Title, 450.0) } else { font })
            .color(l.foreground)
            .caret(caret, l.caret_trail())
            .w_full()
            // The placeholder can be smaller than the words: it stands in the middle of their line.
            .min_h(line)
            .align_y(rune::Align::Center)
            // The room above and below the words is theirs too: a click there puts the caret.
            .hit_slop_xy(0.0, FIELD_PAD)
    }

    /// The rest of an address, faint after what is typed: Right takes it. On one line, cut where
    /// the field ends, so the field it goes with is a `one_line` one.
    pub fn completion(&self, typed: &str, rest: &str) -> El {
        let spans = vec![Span::new(0, typed.len()).color(Color::TRANSPARENT), Span::new(typed.len(), typed.len() + rest.len()).color(self.l.muted_foreground)];
        rich(format!("{typed}{rest}"), spans).key("bar-completion").font(self.field_font()).nowrap()
    }

    /// The list: the rows, their headings and the lines between groups go in as children.
    pub fn list(&self) -> El {
        let room = self.spacing();
        col().w_full().px(8.0).py(room.pad).gap(room.gap).role("listbox").label("Results")
    }

    /// What the rows under it are: "Tabs", drawn in capitals.
    pub fn heading(&self, words: &str) -> El {
        let l = self.l;
        let words = text(words.to_uppercase()).font(l.font(Text::Note, 600.0).tracking(0.9)).color(l.quiet);
        row().w_full().h(self.spacing().heading).px(12.0).center_y().child(words)
    }

    /// The hairline over every group but the first.
    pub fn divider(&self) -> El {
        let (above, below) = self.spacing().rule;
        el().w_full().h(1.0).mt(above).mb(below).fill(self.l.border)
    }
}

// ---- The line you type in -----------------------------------------------------------------------

/// The line at the top: a lead or a scope chip, the field, then what goes at its end.
/// Each but the field goes in [`beside`].
pub fn head() -> El {
    row().w_full().px(19.0).gap(13.0).items_start()
}

/// A place in the head next to the field, level with its first line however many it has. `key`
/// names it, as what is there comes and goes.
pub fn beside(l: &Look, key: &'static str, part: El) -> El {
    row().key(key).h(l.tall(HEAD_H)).shrink_by(0.0).center_y().child(part)
}

/// The room the field has, over its completion when there is one. Long text wraps, and the field
/// grows with it to [`FIELD_LINES`], then scrolls. Give the field its key and handlers first.
pub fn field_slot(l: &Look, field: El, completion: Option<El>) -> El {
    let head_h = l.tall(HEAD_H);
    let slot = col().key("input-slot").grow(1.0).shrink().min_w(0.0).min_h(head_h).justify_center();
    let line = field.text.as_ref().map_or(0.0, |t| t.style.line_px());
    let pad = (head_h - line) / 2.0;
    let most = FIELD_LINES as f32 * line + 2.0 * pad;
    // While all of it shows, the room above and below is inside, for a click there to reach the
    // field. Full, it is outside: the caret's line would scroll to the very edge.
    let full = rune::memo::layout_size("input-slot").is_some_and(|size| size[1] > most - 1.0);
    let (inside, outside) = if full { (0.0, pad) } else { (pad, 0.0) };
    let room = |h: f32| h - 2.0 * outside;
    let field = auto_grow(field, 1, FIELD_LINES).transition(rune::Transition::none()).py(inside).min_h(room(head_h)).max_h(room(most));
    let field = col().key("field-lines").w_full().py(outside).child(field);
    match completion {
        Some(c) => slot.child(col().key("field-rest").absolute(0.0, 0.0).w_full().h_full().clip_rounded(0.0).pt(pad).child(c)).child(field),
        None => slot.child(field),
    }
}

/// How many rows there are, at the end of the line: "8 results".
pub fn count(l: &Look, words: impl Into<String>) -> El {
    text(words.into()).font(l.font(Text::Detail, 400.0)).color(l.quiet).shrink_by(0.0)
}

/// Where the choice opens when it is not a new tab: "Beside this tab".
pub fn place_badge(l: &Look, glyph: &'static Icon, words: &str) -> El {
    row()
        .shrink_by(0.0)
        .h(l.tall(22.0))
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .fill(l.tint_lit(l.primary))
        .child(icon(glyph, 12.0).color(l.primary))
        .child(text(words.to_string()).font(l.font(Text::Note, 650.0)).color(l.primary))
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

fn scope_chip(l: &Look, tone: ModeTone, lead: ScopeLead, name: &str) -> El {
    let words = || text(name.to_string()).font(l.font(Text::Body, 650.0)).color(tone.ink).truncate();
    let rule = || el().w(1.0).h(l.tall(12.0)).fill(tone.border);
    let chip = |radius: f32, gap: f32| {
        row().label(format!("Scope: {name}")).shrink_by(0.0).h(l.tall(30.0)).max_w(260.0).px(10.0).gap(gap).center_y().radius(radius).fill(tone.fill).border(1.0, tone.border)
    };
    let leaves = |mark: El| {
        let cross = icon(&icons::CLOSE, 12.0).color(l.muted_foreground).shrink_by(0.0);
        beside_field(chip(12.0, 7.0).hover_fill(l.accent).cursor(Cursor::Pointer).child(mark).child(words()).child(cross)).build()
    };
    match lead {
        ScopeLead::Dot(c) => leaves(el().size(10.0, 10.0).radius(5.0).shrink_by(0.0).fill(c).border(1.0, l.border)),
        ScopeLead::Place(glyph) => leaves(icon(glyph, 14.0).color(tone.ink).shrink_by(0.0)),
        ScopeLead::Command(glyph) => chip(8.0, 6.0).child(icon(glyph, 14.0).color(tone.ink)).child(words()),
        ScopeLead::Picker { words: carried } => {
            let c = chip(999.0, 6.0).child(icon(&icons::SEARCH, 14.0).color(tone.ink));
            if carried { c.child(rule()).child(words()) } else { c }
        }
        ScopeLead::Search(mark) => {
            let c = chip(999.0, 6.0).label(format!("Scope: Search {name}")).child(icon(&icons::SEARCH, 14.0).color(tone.ink)).child(rule());
            c.child(mark.unwrap_or_else(words))
        }
    }
}

// ---- The list -----------------------------------------------------------------------------------

/// Keeps `list` to `room`, and scrolls the rest.
pub fn scroller(list: El, room: f32) -> El {
    col().w_full().max_h(room).scroll(ScrollSpec::default()).child(list)
}

/// What there is to do with the tab on screen, on an empty bar: `Button`s in one line of the list.
pub fn here(buttons: impl IntoIterator<Item = El>) -> El {
    buttons.into_iter().fold(row().w_full().px(5.0).gap(6.0).flex_wrap(), |r, b| r.child(b))
}

/// What the list says when it has no rows.
pub fn empty(l: &Look, words: impl Into<String>) -> El {
    row().h(l.tall(SCOPED_ROW)).px(12.0).center_y().child(text(words.into()).font(l.body()).color(l.muted_foreground))
}

/// The fine 2pt mark flush at the selected row's leading edge, on a row `h` tall.
pub fn marker(ink: Color, h: f32) -> El {
    el().key("row-marker").absolute(0.0, (h - 16.0) / 2.0).size(2.0, 16.0).radius(1.0).fill(ink)
}

// ---- The agent's line and the foot --------------------------------------------------------------

/// The lines for the person's agent, under the rows.
pub fn agent_strip(l: &Look, lines: Vec<El>) -> El {
    let strip = col().w_full().h(agent_h(l, lines.len())).px(8.0).justify_center().border_sides([1.0, 0.0, 0.0, 0.0], l.border);
    lines.into_iter().fold(strip, |s, e| s.child(e))
}

/// A button that hands what is typed to the person's agent, with its key if there is one. Not a row of the list,
/// so it has no number, and it is `lit` only while ⌥ is held.
pub fn agent_line(l: &Look, mark: El, name: &str, detail: Option<&str>, keys: &str, lit: bool) -> El {
    let title = text(name.to_string()).font(l.font(Text::Body, 580.0)).color(l.foreground).min_w(0.0).truncate();
    let detail = detail.filter(|d| !d.is_empty()).map(|d| text(d.to_string()).font(l.font(Text::Detail, 400.0)).color(l.quiet).truncate());
    let h = l.tall(AGENT_H) - 9.0;
    let button = row()
        .w_full()
        .h(h)
        // The columns of a result row. No fill until the pointer is on it: a filled row reads as
        // the selected one.
        .px(13.0)
        .gap(12.0)
        .center_y()
        .radius(9.0)
        .hover_fill(l.accent)
        .cursor(Cursor::Pointer)
        .child(lead_slot(mark, 20.0))
        .child(one_line(if detail.is_some() { title.shrink_by(0.0) } else { title }, detail));
    let button = if keys.is_empty() { button } else { button.shortcut_hint(keys.to_string()).child(key_cap(l, keys)) };
    let button = if lit { button.fill(l.accent).child(marker(l.primary, h)) } else { button };
    beside_field(button).label(name).build()
}

/// The line at the bottom that says what the keys do now: `hint`s, with the way out at its end.
pub fn foot(l: &Look) -> El {
    row().w_full().h(l.tall(FOOT_H)).px(16.0).gap(16.0).center_y().fill(l.muted).border_sides([1.0, 0.0, 0.0, 0.0], l.border)
}
