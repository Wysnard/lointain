//! The agent's pill: one line over the page that says how the person's agent is doing. It opens
//! into a card for a question, an answer, or once the person wants to look or type, and is one
//! line again when they make it small. Which of the two it is, is `lointain_core::agent_pill`;
//! this is how each is drawn. Either is moved by its line or its head.

use crate::Text;
use lointain_core::agent_pill::Phase;
use rune::{Align, Cursor, Easing, El, LoopSpec, ScrollSpec, Spring, TextEdit, Tx, col, el, icon, row, text, text_input};

use crate::button::{Button, IconButton, Variant};
use crate::result_row::{ResultRow, beside_field};
use crate::{Edges, Look, bar, icons, mix_oklab, notice};

/// The corners of the pill, and of the card it opens into.
pub const RADIUS: f32 = 14.0;
/// The head of the card.
pub const HEAD_H: f32 = 40.0;
/// The widest the pill and the card get. The card stays open over a page that is being read, so it
/// is a column of text wide and no more.
pub const PILL_W: f32 = 460.0;
pub const CARD_W: f32 = 460.0;
/// How it grows into the card, and back.
pub const GROW: Spring = Spring::new(0.24, 0.0);
/// The size of the pill's words, and of the same words on the card.
pub const MIN_H: f32 = 42.0;
const LINE: Text = Text::Body;
const SENTENCE: Text = Text::Field;

/// How much larger the card says the pill's words.
fn larger(l: &Look) -> f32 {
    l.points(SENTENCE) / l.points(LINE)
}

/// How tall the pill is.
fn min_h(l: &Look) -> f32 {
    l.tall(MIN_H)
}

/// How far the card's first line is under the pill's line, from the upper edge of either: the card
/// opens around those words, its head coming down over them by as much.
pub fn line_down(l: &Look) -> f32 {
    let line = l.points(SENTENCE) * 1.42;
    (HEAD_H + 2.5 + (line - min_h(l)) * 0.5).round()
}

/// The middle of the mark from the upper left corner, on the pill and on the card, and its size.
/// One that grows takes its mark from here, over a face with an empty one, so that it stays with the
/// corner while what is beside it moves.
pub const MARK_ON_PILL: ([f32; 2], f32) = ([23.5, 21.0], 17.0);
pub const MARK_ON_CARD: ([f32; 2], f32) = ([25.0, 26.0], 18.0);

/// The words the pill and the card both say, `k` times their size: they grow and shrink with the box.
fn scaled(words: El, k: f32) -> El {
    words.origin(0.0, 0.5).scale(k).scale_motion(GROW)
}

/// As [`scaled`], the card's sentence at the size of the pill's line.
pub fn small(l: &Look, sentence: El) -> El {
    scaled(sentence, 1.0 / larger(l))
}

/// The light over the words of an agent at work: the seconds from one to the next, how much of
/// their ink it leaves, and how often a second it moves. It is soft enough for less than a screen's
/// rate, at less of the cost.
const SHINE_SECS: f64 = 2.2;
const SHINE_INK: f32 = 0.35;
const SHINE_FPS: f32 = 30.0;

/// What it is drawn with: a solid notice's colours.
pub fn colors(l: &Look) -> notice::Colors {
    notice::colors(l, 0.0)
}

/// How a person's agent is doing, in one line.
pub struct AgentPill<'a> {
    l: &'a Look,
    mark: El,
    words: String,
    time: Option<&'a str>,
    keys: &'a str,
    waits: bool,
    shines: bool,
    large: bool,
    buttons: Vec<El>,
    width: f32,
    room: f32,
}

impl<'a> AgentPill<'a> {
    /// The agent's mark, and what it is doing or the answer it gave.
    pub fn new(l: &'a Look, mark: El, words: impl Into<String>) -> Self {
        AgentPill { l, mark, words: words.into(), time: None, keys: "", waits: false, shines: false, large: false, buttons: Vec::new(), width: PILL_W, room: 0.0 }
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

    /// It is at work: a light goes over its words until it stops. Off when the Mac reduces motion.
    pub fn shines(mut self, on: bool) -> Self {
        self.shines = on;
        self
    }

    /// Its words at the size they have on the card, which it is about to take the place of: they
    /// shrink to their own from there.
    pub fn large(mut self, on: bool) -> Self {
        self.large = on;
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

    /// The least it takes, whatever it says: a line that changes every few seconds moves nothing
    /// while there is room for it. What is at its end stays there.
    pub fn room(mut self, points: f32) -> Self {
        self.room = points;
        self
    }

    /// Only the line, for a box that is on its way to another size.
    pub fn face(self) -> El {
        let (l, c) = (self.l, colors(self.l));
        let font = l.font(LINE, if self.waits { 640.0 } else { 560.0 });
        let line = |ink| text(self.words.clone()).font(font.clone()).color(ink).min_w(0.0).truncate();
        let ink = if self.waits { l.command_tone().ink } else { c.ink };
        let words = row().min_w(0.0).shrink_by(1.0).clip_x().child(line(ink).key("agent-line").shrink_by(1.0))
            .children(self.shines.then(|| shine(line(mix_oklab(c.fill, c.ink, SHINE_INK)).w_full(), c.fill, self.words.chars().count())));
        let words = if self.room > 0.0 { row().min_w(0.0).shrink_by(1.0).grow(1.0).child(words) } else { words };
        let mut r = row().min_h(min_h(l)).py(5.0).min_w(self.room.min(self.width)).max_w(self.width).pl(15.0).pr(8.0).gap(11.0).center_y().cursor(Cursor::Pointer).child(self.mark).child(scaled(words, if self.large { larger(l) } else { 1.0 }));
        // Out of the way of words that are larger.
        let aside = if self.large { self.words.chars().count() as f32 * 2.5 } else { 0.0 };
        let end = |e: El| e.offset(aside, 0.0).offset_motion(GROW);
        if let Some(t) = self.time {
            r = r.child(end(clock(l, t).key("agent-time").color(c.muted)));
        }
        if !self.keys.is_empty() && self.width >= 300.0 {
            r = r.child(end(bar::key_cap(l, self.keys)));
        }
        if self.buttons.is_empty() {
            r = r.child(end(icon(&icons::CHEVRON_UP, 15.0).color(c.muted).shrink_by(0.0)));
        }
        r.children(self.buttons.into_iter().map(end))
    }

    /// The pill in its box. One that grows takes `face` instead.
    pub fn view(self) -> El {
        let l = self.l;
        shell(l, self.face()).role("status").label("Your agent")
    }
}

/// A soft-edged window that goes over the words, with a `pale` copy of them on the pill's own
/// colour in it. The copy goes back as the window goes on, so it stays on the words.
fn shine(pale: El, fill: rune::Color, letters: usize) -> El {
    let slide = |from: f32| LoopSpec::slide(SHINE_SECS, [from, 0.0], [-from, 0.0]).easing(Easing::LINEAR).fps(SHINE_FPS);
    // As wide as the words, and soft to near its middle. A guess at their width is enough for that.
    let soft = (letters as f32 * 3.2).clamp(12.0, 110.0);
    let copy = row().key("agent-shine-copy").absolute(0.0, 0.0).w_full().h_full().fill(fill).looping(slide(1.0)).child(pale);
    el().key("agent-shine").absolute(0.0, 0.0).w_full().h_full().clip_fade(soft, 0.0, soft, 0.0).inert().looping(slide(-1.0)).child(copy)
}

fn clock(l: &Look, time: &str) -> El {
    text(time.to_string()).font(l.font(Text::Note, 450.0).features("'tnum' 1")).shrink_by(0.0)
}

// ---- What every shape shares --------------------------------------------------------------------

/// The box around the pill, and around what it grows into. It has no shadow of its own.
pub fn shell(l: &Look, inside: El) -> El {
    let c = colors(l);
    inside.radius(RADIUS).fill(c.fill).border(1.0, c.edge)
}

/// The shadow under it. The card has the keys, so it stands `higher`.
pub fn lifted(l: &Look, shell: El, higher: bool) -> El {
    shell.shade(if higher { l.shadow_dialog } else { l.shadow_float })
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
    typing: bool,
    unsaid: bool,
}

impl<'a> AgentCard<'a> {
    /// The card of a task at `phase`, `width` points wide, without the keyboard.
    pub fn new(l: &'a Look, phase: Phase, width: f32) -> Self {
        AgentCard { l, phase, width, typing: false, unsaid: false }
    }

    /// The question keeps its place and is not written: the pill that closes over it says its own
    /// words there.
    pub fn unsaid(mut self, on: bool) -> Self {
        self.unsaid = on;
        self
    }

    /// Highlight the field while the card has the keyboard.
    pub fn typing(mut self, typing: bool) -> Self {
        self.typing = typing;
        self
    }

    fn words(&self, said: impl Into<String>, size: Text, weight: f32) -> El {
        let l = self.l;
        text(said.into()).font(l.font(size, weight).lh((l.points(size) * 1.42).round())).color(colors(l).ink).wrap().wrap_anywhere().w_full()
    }

    /// The question, or why there is no answer: the largest words on it.
    fn question(&self, said: impl Into<String>) -> El {
        let words = self.words(said, Text::Field, 600.0);
        if self.unsaid { words.opacity(0.0) } else { words }
    }

    /// The top of the card, which it is moved by: the mark, what was asked of the agent, how long it
    /// has worked, and the buttons.
    pub fn head(&self, mark: El, asked: impl Into<String>, time: Option<&str>, buttons: impl IntoIterator<Item = El>) -> El {
        let (l, c) = (self.l, colors(self.l));
        let mut r = row().w_full().pl(16.0).pr(10.0).pt(12.0).gap(8.0).center_y().child(mark);
        r = r.child(text(asked.into()).key("agent-asked").font(l.font(Text::Body, 450.0)).color(c.muted).truncate().grow(1.0).min_w(0.0));
        if let Some(t) = time {
            r = r.child(clock(l, t).color(c.muted));
        }
        r.children(buttons)
    }

    /// The answer in a sentence, or what the agent is doing.
    pub fn sentence(&self, said: impl Into<String>) -> El {
        scaled(self.words(said, SENTENCE, 600.0), 1.0)
    }

    /// A quiet sentence under the others.
    pub fn note(&self, said: impl Into<String>) -> El {
        self.words(said, Text::Body, 440.0).color(colors(self.l).muted)
    }

    /// What was `added` to the task while the agent works, the last of it, and whether it has taken
    /// that in.
    pub fn added(&self, added: &[String], heard: bool) -> Option<El> {
        let last = added.last()?;
        let more = if added.len() > 1 { format!(" and {} more", added.len() - 1) } else { String::new() };
        let status = if heard { "Received" } else { "Queued for next step" };
        Some(self.note(format!("{status} · “{last}”{more}")).key("agent-added").max_lines(2))
    }

    /// The question, and what there is to know about it. Its answers are rows (`choice`).
    pub fn asks(&self, said: impl Into<String>, about: impl Into<String>) -> El {
        col().w_full().gap(4.0).child(self.question(said).key("agent-question")).child(self.note(about))
    }

    /// The answer: its `sentence`, then the rest of it. A line of that which starts with `- ` is an
    /// item of a list.
    pub fn answer(&self, sentence: El, more: Option<&str>) -> El {
        let more = more.map(|m| {
            let said = m.lines().map(|line| line.strip_prefix("- ").map_or_else(|| line.to_string(), |item| format!("•  {item}"))).collect::<Vec<_>>().join("\n");
            self.words(said, Text::Body, 430.0).key("agent-answer-rest").selectable(true)
        });
        col().w_full().gap(6.0).child(sentence.key("agent-answer").selectable(true).max_lines(4)).children(more)
    }

    /// Why there is no answer, what to do about it, what the agent said last, and the buttons that
    /// mend it.
    pub fn failed(&self, why: &str, next: &str, detail: Option<&str>, buttons: impl IntoIterator<Item = El>) -> El {
        col().w_full().gap(4.0)
            .child(self.question(why).key("agent-failed"))
            .child(self.note(format!("{next} Your request is kept.")))
            .children(detail.map(|d| self.note(format!("“{d}”")).max_lines(3)))
            .child(row().w_full().pt(8.0).gap(8.0).center_y().children(buttons))
    }

    /// One thing to choose: an answer, or a page the agent used.
    pub fn choice(&self, title: &str, detail: &str, mark: El, selected: bool) -> El {
        let l = self.l;
        let r = ResultRow::new(l, title).selected(selected).ink(colors(l).ink).height(l.tall(38.0));
        beside_field(r.face([r.lead(mark), r.words(detail)]).radius(bar::row_radius(RADIUS)).hover_fill(l.accent)).build()
    }

    /// What typing here does, for its empty field.
    pub fn prompt(&self) -> &'static str {
        match self.phase {
            Phase::Works => "Add instructions",
            Phase::Asks(_) => "Or answer in your own words",
            Phase::Answered => "Ask a follow-up",
            Phase::Failed => "Or ask something else",
        }
    }

    /// Where you type. The caller adds its key, what it edits and what its keys do.
    pub fn field(&self, typed: &TextEdit, placeholder: &'static str) -> El {
        let (l, c) = (self.l, colors(self.l));
        text_input(typed, l.font(Text::Body, 450.0)).label(placeholder).placeholder(placeholder, c.muted).color(c.ink).caret(l.primary, l.caret_trail())
            .single_line().grow(1.0).min_w(0.0).h(l.tall(30.0)).align_y(Align::Center)
    }

    /// Stop ongoing work from an empty field. A draft always gets the send arrow.
    pub fn say<S: 'static>(&self, field: El, draft: &TextEdit, send: impl Fn(&mut S, &mut Tx) + 'static, stop: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        let l = self.l;
        let button = if self.phase == Phase::Works && draft.text.is_empty() && draft.preedit().is_none() {
            self.stop(stop)
        } else {
            let disabled = draft.text.trim().is_empty() || draft.preedit().is_some();
            IconButton::new(l, &icons::ARROW_UP, "Send message").variant(Variant::Primary)
                .disabled(disabled).press(send).key("agent-send").radius(IconButton::SIDE / 2.0).help("Send message")
        };
        let edge = if self.typing { l.ring } else { colors(l).edge };
        let input = row().w_full().h(l.tall(40.0)).pl(12.0).pr(6.0).gap(8.0).center_y()
            .fill(l.card).border(1.0, edge).radius(11.0).child(field).child(button);
        col().w_full().h(l.tall(40.0) + 10.0).px(10.0).child(input)
    }

    /// Copies the answer.
    pub fn copy<S: 'static>(&self, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        IconButton::new(self.l, &icons::COPY, "Copy answer").press(f).key("agent-copy").help("Copy answer")
    }

    /// Stops the agent.
    pub fn stop<S: 'static>(&self, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        IconButton::new(self.l, &icons::STOP_SQUARE, "Stop agent").variant(Variant::Primary)
            .press(f).key("agent-stop").radius(IconButton::SIDE / 2.0).help("Stop agent")
    }

    /// Scroll the message and choices above the input, unkeyed so callers can memoize it.
    pub fn scroll_pane(&self, room: f32, said: impl IntoIterator<Item = El>, rows: Vec<El>) -> El {
        // In line with the words of the head.
        let said = col().w_full().pl(42.0).pr(18.0).pt(3.0).pb(8.0).gap(4.0).children(said);
        let mut inside = col().w_full().max_h(room).scroll(ScrollSpec::default()).scroll_edge_fade(12.0).child(said);
        if !rows.is_empty() {
            inside = inside.child(col().w_full().px(8.0).pb(6.0).children(rows));
        }
        inside
    }

    /// Wrap a pre-built scroll pane (e.g. memoized `"agent-scroll"`) and the input bar.
    pub fn view_with(&self, scroll: El, say: Option<El>) -> El {
        col().w(self.width).child(scroll).children(say)
    }

    /// Scroll the message and choices above the input.
    pub fn view(&self, room: f32, said: impl IntoIterator<Item = El>, rows: Vec<El>, say: Option<El>) -> El {
        self.view_with(self.scroll_pane(room, said, rows).key("agent-scroll"), say)
    }
}
