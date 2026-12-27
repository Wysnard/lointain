//! The agent's pill: one line over the page that says how the person's agent is doing. It opens
//! into a card for a question, an answer, or once the person wants to look or type, and is one
//! line again when they make it small. Which of the two it is, is `lointain_core::agent_pill`;
//! this is how each is drawn. Either is moved by its line or its head.

use lointain_core::agent_pill::Phase;
use rune::{Align, Cursor, El, ScrollSpec, Spring, TextEdit, Tx, col, icon, row, spacer, text, text_input};

use crate::button::{Button, IconButton};
use crate::result_row::ResultRow;
use crate::{Look, bar, icons, notice};

/// The corners of the pill, and of the card it opens into.
pub const RADIUS: f32 = 14.0;
/// How tall the pill is.
pub const MIN_H: f32 = 42.0;
/// The head of the card.
pub const HEAD_H: f32 = 40.0;
/// The widest the pill and the card get. The card stays open over a page that is being read, so it
/// is a column of text wide and no more.
pub const PILL_W: f32 = 460.0;
pub const CARD_W: f32 = 460.0;
/// How long it takes to grow and shrink, as a spring's response.
pub const GROW_SPRING: f32 = 0.24;
/// How it grows into the card, and back.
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
    waits: bool,
    buttons: Vec<El>,
    width: f32,
}

impl<'a> AgentPill<'a> {
    /// The agent's mark, and what it is doing or the answer it gave.
    pub fn new(l: &'a Look, mark: El, words: impl Into<String>) -> Self {
        AgentPill { l, mark, words: words.into(), time: None, keys: "", waits: false, buttons: Vec::new(), width: PILL_W }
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

    /// A question was made small: it stands out until it is answered.
    pub fn waits(mut self, on: bool) -> Self {
        self.waits = on;
        self
    }

    /// What is at its end: `more`, or `close` once it is over.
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
            .child(text(self.words).key("agent-line").font(l.font(13.5, if self.waits { 640.0 } else { 560.0 })).color(if self.waits { l.command_tone().ink } else { c.ink }).min_w(0.0).shrink_by(1.0).truncate());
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

/// Makes the card one line again.
pub fn shrink<S: 'static>(l: &Look, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
    IconButton::new(l, &icons::MINUS, "Make it small").press(f).key("agent-shrink").help("Make it small")
}

/// Done with it, once it is over.
pub fn close<S: 'static>(l: &Look, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
    // Its folder goes with it, and the button says so before it is pressed.
    let name = "Close and let its folder go";
    IconButton::new(l, &icons::CLOSE, name).press(f).key("agent-close").help(name)
}

/// How many other agents are at work, and a press to see the next one.
pub fn more<S: 'static>(l: &Look, others: usize, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
    Button::new(l, format!("{others} more")).small().quiet().press(f).key("agent-more").help("Show your next agent")
}

// ---- The card -------------------------------------------------------------------------------------

/// What the pill opens into. It is told once where the task stands, how wide it is and whether it
/// has the keyboard, and hands out parts that read it.
#[derive(Clone, Copy)]
pub struct AgentCard<'a> {
    l: &'a Look,
    phase: Phase,
    width: f32,
    keys: &'a str,
    typing: bool,
}

impl<'a> AgentCard<'a> {
    /// The card of a task at `phase`, `width` points wide, without the keyboard.
    pub fn new(l: &'a Look, phase: Phase, width: f32) -> Self {
        AgentCard { l, phase, width, keys: "", typing: false }
    }

    /// The shortcut that goes between the card and the page.
    pub fn keys(mut self, keys: &'a str) -> Self {
        self.keys = keys;
        self
    }

    /// It has the keyboard. Without it no key but `keys` is the card's, so none is shown.
    pub fn typing(mut self, typing: bool) -> Self {
        self.typing = typing;
        self
    }

    fn words(&self, said: impl Into<String>, size: f32, weight: f32) -> El {
        let l = self.l;
        text(said.into()).font(l.font(size, weight).lh((size * 1.42).round())).color(colors(l).ink).wrap().wrap_anywhere().w_full()
    }

    /// The question, or why there is no answer: the largest words on it.
    fn question(&self, said: impl Into<String>) -> El {
        self.words(said, 19.0, 600.0)
    }

    /// The top of the card, which it is moved by: the mark, what was asked of the agent, how long it
    /// has worked, and the buttons.
    pub fn head(&self, mark: El, asked: impl Into<String>, time: Option<&str>, buttons: impl IntoIterator<Item = El>) -> El {
        let (l, c) = (self.l, colors(self.l));
        let mut r = row().w_full().pl(16.0).pr(10.0).pt(12.0).gap(12.0).center_y().child(mark);
        r = r.child(text(asked.into()).key("agent-asked").font(l.font(13.0, 450.0)).color(c.muted).truncate().grow(1.0).min_w(0.0));
        if let Some(t) = time {
            r = r.child(clock(l, t, 12.0).color(c.muted));
        }
        r.children(buttons)
    }

    /// The answer in a sentence, or what the agent is doing.
    pub fn sentence(&self, said: impl Into<String>) -> El {
        self.words(said, 18.0, 600.0)
    }

    /// A quiet sentence under the others.
    pub fn note(&self, said: impl Into<String>, size: f32) -> El {
        self.words(said, size, 440.0).color(colors(self.l).muted)
    }

    /// What was `added` to the task while the agent works, the last of it, and whether it has taken
    /// that in.
    pub fn added(&self, added: &[String], heard: bool) -> Option<El> {
        let last = added.last()?;
        let more = if added.len() > 1 { format!(" and {} more", added.len() - 1) } else { String::new() };
        let heard = if heard { "It has this" } else { "It hears this at its next step" };
        Some(self.note(format!("You added: “{last}”{more}. {heard}"), 13.0).key("agent-added").max_lines(2))
    }

    /// The question, and what there is to know about it. Its answers are rows (`choice`).
    pub fn asks(&self, said: impl Into<String>, about: impl Into<String>) -> El {
        col().w_full().gap(4.0).child(self.question(said).key("agent-question")).child(self.note(about, 13.0))
    }

    /// The answer: its `sentence`, then the rest of it. A line of that which starts with `- ` is an
    /// item of a list.
    pub fn answer(&self, sentence: El, more: Option<&str>) -> El {
        let more = more.map(|m| {
            let said = m.lines().map(|line| line.strip_prefix("- ").map_or_else(|| line.to_string(), |item| format!("•  {item}"))).collect::<Vec<_>>().join("\n");
            self.words(said, 14.0, 430.0).key("agent-answer-rest").selectable(true)
        });
        col().w_full().gap(6.0).child(sentence.key("agent-answer").selectable(true).max_lines(4)).children(more)
    }

    /// Why there is no answer, what to do about it, what the agent said last, and the buttons that
    /// mend it.
    pub fn failed(&self, why: &str, next: &str, detail: Option<&str>, buttons: impl IntoIterator<Item = El>) -> El {
        col().w_full().gap(4.0)
            .child(self.question(why).key("agent-failed"))
            .child(self.note(format!("{next} Your request is kept."), 13.5))
            .children(detail.map(|d| self.note(format!("“{d}”"), 13.0).max_lines(3)))
            .child(row().w_full().pt(8.0).gap(8.0).center_y().children(buttons))
    }

    /// One thing to choose: an answer, or a page the agent used, with the `number` that goes to it.
    pub fn choice(&self, title: &str, detail: &str, mark: El, selected: bool, number: Option<usize>) -> El {
        let l = self.l;
        let r = ResultRow::new(l, title).selected(selected).ink(colors(l).ink).height(38.0);
        let number = number.filter(|_| self.typing).map(|n| bar::row_number(l, n, false));
        r.face([r.lead(mark), r.words(detail), number]).radius(bar::row_radius(RADIUS)).role("button").hover_fill(l.ink.alpha(0.05))
    }

    /// What typing here does, for its empty field.
    pub fn prompt(&self) -> &'static str {
        match self.phase {
            Phase::Works if self.width < 400.0 => "Add or change something",
            Phase::Works => "Add or change something: it keeps working",
            Phase::Asks(_) => "Or answer in your own words",
            Phase::Answered => "Ask a follow-up",
            Phase::Failed => "Or ask something else",
        }
    }

    /// Where you type. The caller adds its key, what it edits and what its keys do.
    pub fn field(&self, typed: &TextEdit, placeholder: &'static str) -> El {
        let (l, c) = (self.l, colors(self.l));
        text_input(typed, l.font(14.0, 450.0)).label(placeholder).placeholder(placeholder, c.muted).color(c.ink).caret(l.accent, l.accent.alpha(0.3))
            .single_line().grow(1.0).min_w(0.0).h(30.0).align_y(Align::Center)
    }

    /// The line to type in, around its `field`.
    pub fn say(&self, field: El) -> El {
        let l = self.l;
        row().w_full().h(46.0).pl(17.0).pr(14.0).gap(12.0).center_y().border_sides([1.0, 0.0, 0.0, 0.0], bar::line(l))
            .child(icon(&icons::RETURN, 14.0).color(colors(l).muted).shrink_by(0.0))
            .child(field)
    }

    /// Copies the answer.
    pub fn copy<S: 'static>(&self, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        Button::new(self.l, "Copy").small().quiet().keys(if self.typing { "⌘C" } else { "" }).press(f).key("agent-copy")
    }

    /// Stops the agent.
    pub fn stop<S: 'static>(&self, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        Button::new(self.l, "Stop").small().quiet().keys(if self.typing { "⌘." } else { "" }).press(f).key("agent-stop")
    }

    /// The last line: its `button`, how to go to one of its `tabs`, what Return does now (`enter`),
    /// and the ways out. Without the keyboard the button stays where it was.
    pub fn foot(&self, tabs: usize, button: Option<El>, enter: Option<&'static str>) -> El {
        let (l, width) = (self.l, self.width);
        let (roomy, asks) = (width >= 520.0, matches!(self.phase, Phase::Asks(_)));
        let mut f = row().w_full().h(36.0).px(16.0).gap(16.0).center_y().border_sides([1.0, 0.0, 0.0, 0.0], bar::line(l)).children(button);
        let go = |f: El, what: &str| if self.keys.is_empty() { f } else { f.child(bar::hint(l, self.keys, what)) };
        if !self.typing {
            return go(f.child(spacer()), if asks { "Answer with the keyboard" } else { "Type here" });
        }
        if self.phase == Phase::Works && tabs > 0 && roomy {
            f = f.child(bar::hint(l, &if tabs == 1 { "⌘1".to_string() } else { format!("⌘1–{tabs}") }, "Go to a tab"));
        }
        if asks {
            f = f.child(bar::hint(l, "↑↓", "Choose"));
        }
        f = f.children(enter.map(|what| bar::hint(l, "↵", what))).child(spacer());
        // A question's own keys are what matters on it.
        let words = width >= 420.0;
        if !asks {
            f = go(f, if words { "Back to the page" } else { "Page" });
        }
        f.child(bar::hint(l, "esc", if asks { "Later" } else if words { "Make it small" } else { "Small" }))
    }

    /// The card under its head, over what it may scroll in (`room`): what it says, the rows to
    /// choose from, the line to type in and the foot.
    pub fn view(&self, room: f32, said: impl IntoIterator<Item = El>, rows: Vec<El>, say: Option<El>, foot: El) -> El {
        // In line with the words of the head.
        let said = col().w_full().pl(46.0).pr(18.0).pt(3.0).pb(8.0).gap(4.0).children(said);
        let mut inside = col().key("agent-scroll").w_full().max_h(room).scroll(ScrollSpec::default()).scroll_edge_fade(12.0).child(said);
        if !rows.is_empty() {
            inside = inside.child(col().w_full().px(8.0).pb(6.0).children(rows));
        }
        col().w(self.width).child(inside).children(say).child(foot)
    }
}
