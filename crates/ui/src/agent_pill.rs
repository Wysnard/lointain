//! The agent's pill: one line over the page's foot that says how the person's agent is doing. It
//! grows into a box for a question or an answer, into a card with a field once the person wants to
//! type, and shrinks to a line in the sidebar or the top strip when it is out of the way. Which
//! shape it has is `lointain_core::agent_pill`; this is how each one is drawn.

use lointain_core::agent_pill::Phase;
use rune::{Align, Cursor, El, ScrollSpec, Spring, TextEdit, Transition, Tx, col, icon, row, spacer, text, text_input};

use crate::button::{Button, IconButton};
use crate::sidebar::{RowFill, tab_row_fill};
use crate::{Look, bar, icons, notice};

/// The corners of the pill, and of the box and the card it grows into.
pub const RADIUS: f32 = 14.0;
/// How tall the pill is.
pub const MIN_H: f32 = 42.0;
/// The head of the box and of the card.
pub const HEAD_H: f32 = 40.0;
/// How tall it is as a line at the sidebar's foot.
pub const LINE_H: f32 = 38.0;
/// The widest the pill, the box it grows into and the card get.
pub const PILL_W: f32 = 660.0;
pub const GROWN_W: f32 = 600.0;
pub const CARD_W: f32 = 640.0;
/// How long it takes to grow and shrink, as a spring's response.
pub const GROW_SPRING: f32 = 0.24;
/// How it grows into the box or the card, and back.
pub const GROW: Spring = Spring::new(GROW_SPRING, 0.0);

/// What it is drawn with: a solid notice's colours.
pub fn colors(l: &Look) -> notice::Colors {
    notice::colors(l.dark, l.wash, 0.0)
}

/// How a person's agent is doing, in one line.
pub struct AgentPill<'a> {
    l: &'a Look,
    mark: El,
    words: String,
    time: Option<&'a str>,
    keys: &'a str,
    buttons: Vec<El>,
    width: f32,
}

impl<'a> AgentPill<'a> {
    /// The agent's mark, and what it is doing or the answer it gave.
    pub fn new(l: &'a Look, mark: El, words: impl Into<String>) -> Self {
        AgentPill { l, mark, words: words.into(), time: None, keys: "", buttons: Vec::new(), width: PILL_W }
    }

    /// How long it has worked. Leave it out once it is over.
    pub fn time(mut self, time: Option<&'a str>) -> Self {
        self.time = time;
        self
    }

    /// The shortcut that opens it.
    pub fn keys(mut self, keys: &'a str) -> Self {
        self.keys = keys;
        self
    }

    /// What is at its end: `more`, then `put_away`.
    pub fn buttons(mut self, buttons: impl IntoIterator<Item = El>) -> Self {
        self.buttons.extend(buttons);
        self
    }

    /// The widest it gets. Longer words are cut.
    pub fn width(mut self, points: f32) -> Self {
        self.width = points;
        self
    }

    /// Only the line, for a box that is on its way to another size.
    pub fn face(self) -> El {
        let (l, c) = (self.l, colors(self.l));
        let mut r = row().min_h(MIN_H).py(5.0).max_w(self.width).pl(15.0).pr(8.0).gap(11.0).center_y().cursor(Cursor::Pointer).child(self.mark)
            .child(text(self.words).key("agent-line").font(l.font(13.5, 560.0)).color(c.ink).min_w(0.0).shrink_by(1.0).truncate());
        if let Some(t) = self.time {
            r = r.child(clock(l, t, 12.0).key("agent-time").color(c.muted));
        }
        if !self.keys.is_empty() {
            r = r.child(shortcut(l, self.keys));
        }
        r.children(self.buttons)
    }

    /// The pill in its box. One that grows takes `face` instead.
    pub fn view(self) -> El {
        let l = self.l;
        shell(l, self.face()).role("status").label("Your agent")
    }
}

fn clock(l: &Look, time: &str, size: f32) -> El {
    text(time.to_string()).font(l.font(size, 450.0).features("'tnum' 1")).shrink_by(0.0)
}

fn shortcut(l: &Look, keys: &str) -> El {
    text(keys.to_string()).font(l.font(11.5, 500.0)).color(colors(l).muted).shrink_by(0.0)
}

// ---- What every shape shares --------------------------------------------------------------------

/// The box around the pill, and around what it grows into. It has no shadow of its own.
pub fn shell(l: &Look, inside: El) -> El {
    let c = colors(l);
    inside.radius(RADIUS).fill(c.fill).border(1.0, c.edge)
}

/// The shadow under it. The card has the keys, so it stands `higher`.
pub fn lifted(l: &Look, shell: El, higher: bool) -> El {
    let (y, blur, c) = colors(l).shadow;
    if higher {
        shell.shadow(y * 5.0, blur * 4.5, c.alpha((c.a * 2.4).min(0.34)))
    } else {
        shell.shadow(y * 4.0, blur * 3.5, c.alpha((c.a * 2.0).min(0.3)))
    }
}

/// The mark of an agent that has none of its own.
pub fn spark(l: &Look, size: f32) -> El {
    icon(&icons::SPARK, size).color(l.command_tone().ink).shrink_by(0.0)
}

/// Takes it out of the way: into the sidebar while it works or asks, closed once it is `over`.
pub fn put_away<S: 'static>(l: &Look, over: bool, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
    // Its folder goes with it, and the button says so before it is pressed.
    let (glyph, name) = if over { (&icons::CLOSE, "Close and let its folder go") } else { (&icons::MINUS, "Minimize") };
    IconButton::new(l, glyph, name).press(f).key("agent-put-away").help(name)
}

/// Shrinks an answer back to the pill, without closing it.
pub fn collapse<S: 'static>(l: &Look, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
    IconButton::new(l, &icons::MINUS, "Collapse").press(f).key("agent-collapse")
}

/// How many other agents are at work, and a press to see the next one.
pub fn more<S: 'static>(l: &Look, others: usize, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
    Button::new(l, format!("{others} more")).small().quiet().press(f).key("agent-more").help("Show your next agent")
}

// ---- Grown --------------------------------------------------------------------------------------

/// The top of the box and of the card: the mark, what was asked of the agent, how long it has
/// worked, and the buttons.
pub fn head(l: &Look, mark: El, asked: impl Into<String>, time: Option<&str>, buttons: impl IntoIterator<Item = El>) -> El {
    let c = colors(l);
    let mut r = row().w_full().pl(16.0).pr(10.0).pt(12.0).gap(12.0).center_y().child(mark);
    r = r.child(text(asked.into()).key("agent-asked").font(l.font(13.0, 450.0)).color(c.muted).truncate().grow(1.0).min_w(0.0));
    if let Some(t) = time {
        r = r.child(clock(l, t, 12.0).color(c.muted));
    }
    r.children(buttons)
}

/// What is under the head, in line with its words.
pub fn body() -> El {
    col().w_full().pl(46.0).pr(18.0).pt(3.0)
}

fn words(l: &Look, said: impl Into<String>, size: f32, weight: f32) -> El {
    text(said.into()).font(l.font(size, weight).lh((size * 1.42).round())).color(colors(l).ink).wrap().wrap_anywhere().w_full()
}

/// The question, or why there is no answer: the largest words on it.
pub fn question(l: &Look, said: impl Into<String>) -> El {
    words(l, said, 19.0, 600.0)
}

/// The answer in a sentence, or what the agent is doing.
pub fn sentence(l: &Look, said: impl Into<String>) -> El {
    words(l, said, 18.0, 600.0)
}

/// The rest of the answer. A line that starts with `- ` is an item of a list.
pub fn rest(l: &Look, said: &str) -> El {
    let said = said.lines().map(|line| line.strip_prefix("- ").map_or_else(|| line.to_string(), |item| format!("•  {item}"))).collect::<Vec<_>>().join("\n");
    words(l, said, 14.0, 430.0)
}

/// A quiet sentence under the others.
pub fn note(l: &Look, said: impl Into<String>, size: f32) -> El {
    words(l, said, size, 440.0).color(colors(l).muted)
}

/// The two answers to a question, in a box `width` wide, each with its words, and a button to look
/// at the page first. Too long for one line, they are one under the other.
pub fn answers(key: String, width: f32, [yes, no]: [(&str, El); 2], see: Option<El>) -> El {
    // Side by side they would leave the pill: one under the other.
    let count = (yes.0.chars().count() + no.0.chars().count()) as f32;
    let letters = 9.0 * count + 2.0 * 28.0 + 8.0;
    let long = letters > width - 64.0 || !(yes.0.is_ascii() && no.0.is_ascii());
    let both = if long { col().items_start() } else { row().center_y() };
    let r = both.key(key).w_full().gap(8.0).child(yes.1).child(no.1);
    let Some(see) = see else { return r };
    // About what the three take side by side: with long answers it has a line of its own.
    let wide = 7.6 * (count + 12.0) + 3.0 * 28.0 + 16.0;
    if !long && wide > width - 64.0 {
        return col().w_full().gap(6.0).child(r).child(row().child(see));
    }
    r.child(see)
}

/// The question, what there is to know about it, and its `answers` where they are buttons.
pub fn asks(l: &Look, said: impl Into<String>, about: impl Into<String>, answers: Option<El>) -> El {
    col().w_full().gap(4.0).child(question(l, said).key("agent-question")).child(note(l, about, 13.0)).children(answers.map(|a| a.pt(8.0)))
}

/// The answer: its `sentence`, then the rest of it, at most `lines` of it where it cannot scroll.
pub fn answer(l: &Look, sentence: El, more: Option<&str>, lines: Option<usize>) -> El {
    let more = more.map(|m| {
        let m = rest(l, m).key("agent-answer-rest").selectable(true);
        match lines {
            Some(n) => m.max_lines(n),
            None => m,
        }
    });
    col().w_full().gap(6.0).child(sentence.key("agent-answer").selectable(true).max_lines(4)).children(more)
}

/// Why there is no answer, what to do about it, what the agent said last, and the buttons that
/// mend it.
pub fn failed(l: &Look, why: &str, next: &str, detail: Option<&str>, buttons: impl IntoIterator<Item = El>) -> El {
    col().w_full().gap(4.0)
        .child(question(l, why).key("agent-failed"))
        .child(note(l, format!("{next} Your request is kept."), 13.5))
        .children(detail.map(|d| note(l, format!("“{d}”"), 13.0).max_lines(3)))
        .child(row().w_full().pt(8.0).gap(8.0).center_y().children(buttons))
}

/// The box under its head: what is `inside`, then the lines at its foot.
pub fn grown(width: f32, inside: El, feet: impl IntoIterator<Item = El>) -> El {
    col().w(width).child(body().pb(16.0).child(inside)).children(feet)
}

/// The foot of a question: the shortcut that opens the card to answer it.
pub fn asks_foot(l: &Look, keys: &str) -> El {
    foot(l).child(bar::hint(l, keys, "Answer with the keyboard"))
}

/// Copies the answer.
pub fn copy<S: 'static>(l: &Look, keys: &str, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
    Button::new(l, "Copy").small().quiet().keys(keys).press(f).key("agent-copy")
}

/// Stops the agent.
pub fn stop<S: 'static>(l: &Look, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
    Button::new(l, "Stop").small().quiet().keys("⌘.").press(f).key("agent-stop")
}

/// The line under an answer that opens the card to ask more. `draft` is what was typed there and
/// not sent.
pub fn follow_up(l: &Look, draft: &str, keys: &str) -> El {
    let c = colors(l);
    let (words, ink) = if draft.is_empty() { ("Ask a follow-up", c.muted) } else { (draft, c.ink) };
    let r = say(l, text(words.to_string()).font(l.font(14.0, 450.0)).color(ink).truncate().grow(1.0).min_w(0.0));
    let r = r.role("button").label("Ask a follow-up").cursor(Cursor::Pointer).hover_fill(l.ink.alpha(0.04));
    if keys.is_empty() { r } else { r.child(shortcut(l, keys)) }
}

/// The card under its head, over what it may scroll in (`room`): what it says, the rows to choose
/// from, the line to type in and the foot.
pub fn card(width: f32, room: f32, said: impl IntoIterator<Item = El>, rows: Vec<El>, say: Option<El>, foot: El) -> El {
    let mut inside = col().key("agent-scroll").w_full().max_h(room).scroll(ScrollSpec::default()).child(body().pb(8.0).gap(4.0).children(said));
    if !rows.is_empty() {
        inside = inside.child(col().w_full().px(8.0).pb(6.0).children(rows));
    }
    col().w(width).child(inside).children(say).child(foot)
}

/// What was added to the task while the agent works, and whether it has taken that in.
pub fn added(l: &Look, words: &[String], heard: bool) -> Option<El> {
    let last = words.last()?;
    let more = if words.len() > 1 { format!(" and {} more", words.len() - 1) } else { String::new() };
    let heard = if heard { "It has this" } else { "It hears this at its next step" };
    Some(note(l, format!("You added: “{last}”{more}. {heard}"), 13.0).key("agent-added").max_lines(2))
}

/// What typing on the card does, for its empty field.
pub fn prompt(phase: Phase) -> &'static str {
    match phase {
        Phase::Works => "Add or change something: it keeps working",
        Phase::Asks(_) => "Or answer in your own words",
        Phase::Answered => "Ask a follow-up",
        Phase::Failed => "Or ask something else",
    }
}

/// The foot of a card `width` wide: how to go to one of its `tabs`, its `button`, what Return does
/// now, and the ways out. `keys` puts it away, and is left out where there is no room.
pub fn card_foot(l: &Look, phase: Phase, width: f32, tabs: usize, button: Option<El>, enter: Option<&'static str>, keys: Option<&str>) -> El {
    let narrow = width < 520.0;
    let mut f = foot(l);
    if phase == Phase::Works && tabs > 0 && !narrow {
        f = f.child(bar::hint(l, &if tabs == 1 { "⌘1".to_string() } else { format!("⌘1–{tabs}") }, "Go to a tab"));
    }
    if matches!(phase, Phase::Asks(_)) {
        f = f.child(bar::hint(l, "↑↓", "Choose"));
    }
    f = f.children(button).children(enter.map(|what| bar::hint(l, "↵", what))).child(spacer());
    if let Some(keys) = keys.filter(|_| !phase.over()) {
        f = f.child(bar::hint(l, keys, if phase == Phase::Works { "Minimize" } else { "Later" }));
    }
    f.child(bar::hint(l, "esc", if phase.over() { "Let go" } else if narrow { "Back" } else { "Back to your page" }))
}

/// The card's own line to type in, around its `field`.
pub fn say(l: &Look, field: El) -> El {
    row().w_full().h(46.0).pl(17.0).pr(14.0).gap(12.0).center_y().border_sides([1.0, 0.0, 0.0, 0.0], bar::line(l))
        .child(icon(&icons::RETURN, 14.0).color(colors(l).muted).shrink_by(0.0))
        .child(field)
}

/// Where you type on the card. The caller adds its key, what it edits and what its keys do.
pub fn field(l: &Look, typed: &TextEdit, placeholder: &'static str) -> El {
    let c = colors(l);
    text_input(typed, l.font(14.0, 450.0)).label(placeholder).placeholder(placeholder, c.muted).color(c.ink).caret(l.accent, l.accent.alpha(0.3))
        .single_line().grow(1.0).min_w(0.0).h(30.0).align_y(Align::Center)
}

/// One thing to choose on the card: an answer, or a page the agent used, with the `number` that
/// goes to it while ⌘ is held.
pub fn choice(l: &Look, title: &str, detail: &str, mark: El, selected: bool, number: Option<usize>) -> El {
    let r = bar::ResultRow::new(l, title).detail(detail).lead(mark).selected(selected).ink(colors(l).ink).height(38.0).face();
    r.radius(bar::row_radius(RADIUS)).role("button").hover_fill(l.ink.alpha(0.05)).children(number.map(|n| bar::row_number(l, n, false)))
}

/// The last line: what the keys do, and the smaller buttons.
pub fn foot(l: &Look) -> El {
    row().w_full().h(36.0).px(16.0).gap(16.0).center_y().border_sides([1.0, 0.0, 0.0, 0.0], bar::line(l))
}

// ---- Out of the way -----------------------------------------------------------------------------

/// What it says once it is minimized.
#[derive(Clone, Copy, Debug)]
pub enum Says<'a> {
    /// What the agent is doing, and for how long it has worked.
    Works { words: &'a str, time: &'a str },
    /// A question was put off: it stands out until it is answered.
    NeedsYou,
}

impl Says<'_> {
    fn words(&self) -> String {
        match self {
            Says::Works { words, .. } => words.to_string(),
            Says::NeedsYou => "Needs you".into(),
        }
    }
}

/// The pill once it is minimized: a line at the sidebar's foot.
pub fn line(l: &Look, mark: El, says: Says, keys: &str) -> El {
    let r = row().transition(Transition::none()).instant_entrances().role("button").focusable(true).press_on_return().w_full().h(LINE_H).shrink_by(0.0).px(10.0).gap(9.0).center_y().radius(9.0)
        .cursor(Cursor::Pointer).child(mark);
    let words = text(says.words()).key("agent-line");
    match says {
        Says::Works { words: said, time } => r.label(format!("Your agent: {said}")).fill(l.ink.alpha(if l.dark { 0.08 } else { 0.05 })).hover_fill(l.ink.alpha(if l.dark { 0.14 } else { 0.09 }))
            .child(words.font(l.font(13.0, 500.0)).color(l.ink).truncate().grow(1.0).min_w(0.0))
            .child(clock(l, time, 11.0).color(l.muted)),
        Says::NeedsYou => tab_row_fill(r.label("Your agent needs you"), l, RowFill::Active)
            .child(words.font(l.font(13.0, 620.0)).color(l.command_tone().ink).grow(1.0))
            .child(text(keys.to_string()).font(l.font(11.0, 500.0)).color(l.muted).shrink_by(0.0)),
    }
}

/// The same in the top strip, while the sidebar is hidden. Where there is no room, `wide` off
/// leaves out what the agent is doing.
pub fn strip(l: &Look, mark: El, says: Says, wide: bool) -> El {
    let waits = matches!(says, Says::NeedsYou);
    let said = says.words();
    let mut r = row().transition(Transition::none()).instant_entrances().role("button").focusable(false).label(format!("Your agent: {said}")).h(26.0).px(8.0).gap(7.0).center_y().radius(7.0).shrink_by(0.0)
        .fill(l.ink.alpha(if l.dark { 0.09 } else { 0.055 })).hover_fill(l.ink.alpha(if l.dark { 0.15 } else { 0.10 })).cursor(Cursor::Pointer).child(mark);
    if wide || waits {
        r = r.child(text(said).key("agent-line").font(l.font(12.0, if waits { 620.0 } else { 500.0 })).color(if waits { l.command_tone().ink } else { l.ink }).truncate().max_w(220.0));
    }
    match says {
        Says::Works { time, .. } => r.child(clock(l, time, 11.0).color(l.muted)),
        Says::NeedsYou => r,
    }
}
