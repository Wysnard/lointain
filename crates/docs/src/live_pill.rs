//! The agent's pill to use, on its own page: `lointain_ui::agent_pill` in a small window, over a
//! made-up task. Which shape it has is the browser's own rule (`lointain_core::agent_pill::Pill`),
//! so a question put off, an answer collapsed and an ending closed end as they do in the browser.
//! What the keys do on its card follows `crates/app/src/agent_pill.rs`.
//! Not here: a real agent (a button moves it on), runs from outside Lointain, what waits for the
//! agent to be free, and the wait before a press on a new question counts.

use lointain_core::agent_pill::{Phase, Pill, Shape};
use lointain_core::agent_row::elapsed;
use lointain_core::agent_task::Outcome;
use lointain_ui::agent_pill::{self, AgentPill, Says};
use lointain_ui::button::Button;
use lointain_ui::sidebar::{self, RowFill, TitleInk};
use lointain_ui::{Look, bar, icons};
use rune::{Cursor, El, Key, KeyEvent, TextEdit, Transition, Tx, col, el, row, spacer, text};

use crate::Docs;
use crate::parts::Width;

/// How tall the window around it is: the card and a line of the page over it.
const HEIGHT: f32 = 500.0;
const SIDE: f32 = 212.0;
/// Between the pill and the page's edges.
const MARGIN: f32 = 16.0;
const OPEN: &str = "⌥↵";

// ---- What the agents do -------------------------------------------------------------------------

struct Script {
    asked: &'static str,
    folder: &'static str,
    /// What it says it does: before its question, then after a yes, and after anything else.
    steps: [&'static str; 2],
    yes_step: &'static str,
    no_step: &'static str,
    question: &'static str,
    details: &'static str,
    yes: &'static str,
    no: &'static str,
    /// Its answer after a yes, and after anything else.
    done: [(&'static str, &'static str); 2],
    pages: [(&'static str, &'static str); 3],
}

const SCRIPTS: [Script; 2] = [
    Script {
        asked: "Find a hut near the lakes for two, 12 July",
        folder: "Hut near the lakes",
        steps: ["Comparing three huts", "Reading what Larch Hut includes"],
        yes_step: "Booking the room for two",
        no_step: "Checking the other two again",
        question: "Book Larch Hut for €148?",
        details: "One night for two, with dinner. Free to cancel.",
        yes: "Book it",
        no: "Not now",
        done: [
            ("Larch Hut is booked for two on 12 July.", "- €148 with dinner, paid when you arrive\n- Check in before 18:00\n- Free to cancel until 5 July"),
            ("Larch Hut is the best of the three, at €148.", "- Two beds are free on 12 July\n- Lake Hut is closer, but full that night\n- Nothing is booked"),
        ],
        pages: [("Lake Hut", "“full on 12 July”"), ("Stone Hut", "“no dinner, €96”"), ("Larch Hut", "“two beds free, €148”")],
    },
    Script {
        asked: "Which trail map covers the lakes?",
        folder: "Trail map",
        steps: ["Looking at two maps", "Checking the scale of the second"],
        yes_step: "Saving the map",
        no_step: "Noting where to find it",
        question: "Save the map to your downloads?",
        details: "A PDF of 4 MB, free to use.",
        yes: "Save it",
        no: "Not now",
        done: [("Sheet 7 covers all three lakes, and is saved.", "- Scale 1:25,000\n- It is in your downloads"), ("Sheet 7 covers all three lakes.", "- Scale 1:25,000\n- Nothing is saved")],
        pages: [("Map sheets", "“7 and 8 are close”"), ("Sheet 8", "“misses the north lake”"), ("Sheet 7", "“covers all three”")],
    },
];

/// The person's own page.
const YOURS: &str = "Packing list";

/// How the person answered.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Answer {
    Yes,
    No,
    Words,
}

/// One agent at work.
#[derive(Clone)]
struct Run {
    script: usize,
    /// `None` once the person stopped it.
    phase: Option<Phase>,
    pill: Pill,
    step: usize,
    added: Vec<String>,
    /// It has taken in what was added.
    heard: bool,
    answer: Option<Answer>,
    /// The last thing the person did was to answer: the pill says so until the next step.
    just: bool,
}

impl Run {
    fn new(script: usize) -> Run {
        Run { script, phase: Some(Phase::Works), pill: Pill::default(), step: 0, added: Vec::new(), heard: true, answer: None, just: false }
    }

    fn script(&self) -> &'static Script {
        &SCRIPTS[self.script]
    }

    /// What it is at and its shape, while there is anything to show.
    fn here(&self) -> Option<(Phase, Shape)> {
        let phase = self.phase?;
        let shape = self.pill.shape(phase);
        (shape != Shape::Hidden).then_some((phase, shape))
    }

    /// What it is doing, as its line says it.
    fn doing(&self) -> String {
        let s = self.script();
        let answered = match self.answer {
            Some(Answer::Yes) => s.yes,
            Some(Answer::No) => s.no,
            _ => "in your own words",
        };
        match self.answer {
            Some(Answer::Words) if self.just => "Answered in your own words".into(),
            Some(_) if self.just => format!("Answered: “{answered}”"),
            Some(Answer::Yes) => format!("“{}”", s.yes_step),
            Some(_) => format!("“{}”", s.no_step),
            None => format!("“{}”", s.steps[self.step.min(1)]),
        }
    }

    fn ending(&self) -> (&'static str, &'static str) {
        self.script().done[usize::from(self.answer != Some(Answer::Yes))]
    }

    fn time(&self) -> String {
        elapsed(28_000 + 41_000 * (self.step as u64 + self.answer.map_or(0, |_| 1 + u64::from(!self.just))))
    }
}

// ---- What the person does -----------------------------------------------------------------------

/// The agents, and what the person did with their pill.
pub struct LivePill {
    /// The one in front first.
    runs: Vec<Run>,
    card: bool,
    typed: TextEdit,
    sel: Option<usize>,
    /// The page on screen: the person's own, or one of the agent's.
    page: Option<usize>,
    /// The number of the last question.
    asked: u64,
    shown: Option<Show>,
    /// The width of the page, once it is laid out.
    room: Option<f32>,
}

/// What the page's buttons show.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show {
    Works,
    Asks,
    Answered,
    Failed,
    Card,
    Minimized,
    Two,
}

pub const SHOWS: [(Show, &str); 7] = [
    (Show::Works, "At work"),
    (Show::Asks, "A question"),
    (Show::Answered, "An answer"),
    (Show::Failed, "It could not run"),
    (Show::Card, "With the keys"),
    (Show::Minimized, "Minimized"),
    (Show::Two, "Two agents"),
];

/// A row of the card.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Row {
    Answer(Answer),
    Page(usize),
}

impl Default for LivePill {
    fn default() -> LivePill {
        LivePill { runs: vec![Run::new(0)], card: false, typed: TextEdit::new(""), sel: None, page: None, asked: 0, shown: Some(Show::Works), room: None }
    }
}

impl LivePill {
    pub fn show(&mut self, what: Show) {
        *self = LivePill { shown: Some(what), room: self.room, ..LivePill::default() };
        match what {
            Show::Works => {}
            Show::Asks => self.ask(),
            Show::Answered => {
                self.ask();
                self.answer(Answer::Yes);
                self.next();
                self.next();
            }
            Show::Failed => self.front_mut().phase = Some(Phase::Failed),
            Show::Card => self.open(),
            Show::Minimized => self.put_away(),
            Show::Two => self.runs.push(Run::new(1)),
        }
        self.shown = Some(what);
    }

    pub fn shown(&self) -> Option<Show> {
        self.shown
    }

    fn front(&self) -> &Run {
        &self.runs[0]
    }

    fn front_mut(&mut self) -> &mut Run {
        &mut self.runs[0]
    }

    fn here(&self) -> Option<(Phase, Shape)> {
        self.front().here()
    }

    /// The card is on screen.
    pub fn typing(&self) -> bool {
        self.card
    }

    /// The next step needs the person, not the agent.
    pub fn waits(&self) -> bool {
        matches!(self.here(), Some((Phase::Asks(_) | Phase::Failed, _)))
    }

    /// Nothing is left to show: another task can begin.
    pub fn is_over(&self) -> bool {
        self.here().is_none_or(|(p, _)| p.over())
    }

    fn ask(&mut self) {
        self.asked += 1;
        let id = self.asked;
        self.front_mut().phase = Some(Phase::Asks(id));
        self.sel = None;
    }

    /// Another agent is at work behind this one.
    pub fn has_another(&self) -> bool {
        self.runs.len() > 1
    }

    /// The agent's next step. Once it is over, the other agent, or the task again.
    pub fn next(&mut self) {
        self.shown = None;
        if self.is_over() {
            if self.has_another() {
                self.put_away();
                return;
            }
            let room = self.room;
            let script = self.front().script;
            *self = LivePill { runs: vec![Run::new(script)], room, asked: self.asked, shown: None, ..LivePill::default() };
            return;
        }
        let r = self.front_mut();
        if r.phase != Some(Phase::Works) {
            return;
        }
        r.heard = true;
        match (r.answer, r.just, r.step) {
            (Some(_), true, _) => r.just = false,
            (Some(_), false, _) => {
                r.phase = Some(Phase::Answered);
                self.sel = None;
            }
            (None, _, 0) => r.step = 1,
            (None, _, _) => self.ask(),
        }
    }

    fn answer(&mut self, how: Answer) {
        let r = self.front_mut();
        if !matches!(r.phase, Some(Phase::Asks(_))) {
            return;
        }
        (r.phase, r.answer, r.just) = (Some(Phase::Works), Some(how), true);
        self.close();
    }

    fn open(&mut self) {
        if self.here().is_some() {
            self.front_mut().pill.expand();
            (self.card, self.sel) = (true, None);
        }
    }

    fn close(&mut self) {
        (self.card, self.sel) = (false, None);
    }

    /// Off the page: into the sidebar while it works or asks, closed once it is over.
    fn put_away(&mut self) {
        if let Some((phase, _)) = self.here() {
            self.front_mut().pill.put_away(phase);
        }
        self.close();
        self.bring_the_other();
    }

    /// With nothing left to say of the one in front, the other takes its place.
    fn bring_the_other(&mut self) {
        if self.here().is_none() && self.runs.len() > 1 {
            self.runs.remove(0);
            self.page = None;
        }
    }

    fn collapse(&mut self) {
        self.front_mut().pill.collapse(Phase::Answered);
        self.close();
    }

    fn stop(&mut self) {
        self.front_mut().phase = None;
        self.close();
        self.bring_the_other();
    }

    /// Shows the other agent, where this one stood.
    fn other(&mut self) {
        if self.runs.len() > 1 && self.front().phase == Some(Phase::Works) {
            let was = self.front().pill;
            self.runs.rotate_left(1);
            self.front_mut().pill = was;
            (self.sel, self.page) = (None, None);
        }
    }

    /// Runs the task again after what kept it from running.
    fn again(&mut self) {
        let script = self.front().script;
        *self.front_mut() = Run::new(script);
        self.close();
    }

    /// Escape on the card: back to the page from a task that goes on, and done with one that is
    /// over. Words still on the field keep it.
    fn dismiss(&mut self) {
        if self.typed.text.trim().is_empty() && self.here().is_some_and(|(p, _)| p.over()) {
            self.put_away();
        }
        self.close();
    }

    /// The words typed on the card: added while it works, the answer to its question, or something
    /// more to ask once it is over.
    fn send(&mut self) {
        let words = self.typed.text.trim().to_string();
        let Some((phase, _)) = self.here().filter(|_| !words.is_empty()) else { return };
        let focused = self.typed.focused;
        self.typed = TextEdit::new("");
        self.typed.focused = focused;
        match phase {
            Phase::Works => {
                let r = self.front_mut();
                r.added.push(words);
                r.heard = false;
            }
            Phase::Asks(_) => self.answer(Answer::Words),
            Phase::Answered | Phase::Failed => {
                self.again();
                let r = self.front_mut();
                r.added.push(words);
            }
        }
    }

    /// How many of its pages it has been on by now.
    fn seen(&self) -> usize {
        if self.front().answer.is_none() && self.front().step == 0 && self.front().phase == Some(Phase::Works) { 2 } else { 3 }
    }

    fn rows(&self) -> Vec<Row> {
        let pages = |from| (from..self.seen()).map(Row::Page).collect::<Vec<_>>();
        match self.here() {
            Some((Phase::Asks(_), _)) => [Row::Answer(Answer::Yes), Row::Answer(Answer::No)].into_iter().chain(pages(self.seen() - 1)).collect(),
            Some((Phase::Works | Phase::Answered, _)) => pages(0),
            _ => vec![],
        }
    }

    fn run_row(&mut self, r: Row) {
        match r {
            Row::Answer(a) => self.answer(a),
            Row::Page(p) => {
                self.page = Some(p);
                self.close();
            }
        }
    }

    /// A key while the focus is in the window. False leaves it to the page.
    fn key(&mut self, ev: &KeyEvent) -> bool {
        if ev.key == Key::Enter && ev.mods.alt {
            if self.card { self.put_away() } else { self.open() }
            return true;
        }
        if !self.card || self.typed.preedit().is_some() {
            return false;
        }
        let rows = self.rows();
        let n = rows.len();
        match ev.key {
            Key::Escape => self.dismiss(),
            Key::Enter => match self.sel.and_then(|i| rows.get(i).copied()) {
                Some(r) => self.run_row(r),
                None if !self.typed.text.trim().is_empty() => self.send(),
                None if self.front().phase == Some(Phase::Failed) => self.again(),
                None => {}
            },
            Key::Down if n > 0 => self.sel = Some(self.sel.map_or(0, |i| (i + 1) % n)),
            Key::Up if n > 0 => self.sel = Some(self.sel.map_or(n - 1, |i| (i + n - 1) % n)),
            _ if ev.is_command('.') && self.here().is_some_and(|(p, _)| !p.over()) => self.stop(),
            _ => match (0..n).find(|i| matches!(rows[*i], Row::Page(_)) && char::from_digit(number(&rows, *i) as u32, 10).is_some_and(|d| ev.is_command(d))) {
                Some(i) => self.run_row(rows[i]),
                None => return false,
            },
        }
        true
    }
}

// ---- How it is drawn ----------------------------------------------------------------------------

fn pill(s: &mut Docs) -> &mut LivePill {
    &mut s.play.pill
}

/// Puts the keys on the card once it is open, and back in the window once it closed.
pub fn focus(v: &LivePill, tx: &mut Tx) {
    tx.focus(if v.card { "pill-field" } else { "pill-window" }, false);
}

/// A press in it: it is no longer what the page's buttons showed.
fn act(f: impl Fn(&mut LivePill) + 'static) -> impl Fn(&mut Docs, &mut Tx) + 'static {
    move |s, tx| {
        let v = pill(s);
        v.shown = None;
        f(v);
        focus(v, tx);
        tx.animated();
    }
}

fn on_key(s: &mut Docs, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let v = pill(s);
    // A held Return answers nothing.
    if ev.key == Key::Enter && tx.key_repeat() {
        return v.card;
    }
    let was = v.card;
    let (from, to) = v.typed.range();
    if was && ev.is_command('c') && from == to && matches!(v.here(), Some((Phase::Answered, _))) {
        copy(s, tx);
        return true;
    }
    if !v.key(ev) {
        return false;
    }
    v.shown = None;
    if let Some(i) = v.sel {
        tx.scroll_into_view(format!("pill-row-{i}"));
    }
    if was != v.card {
        focus(v, tx);
        tx.animated();
    } else {
        tx.instant();
    }
    true
}

fn end_buttons(v: &LivePill, l: &Look, phase: Phase) -> Vec<El> {
    let mut all = Vec::new();
    if v.runs.len() > 1 && phase == Phase::Works {
        all.push(agent_pill::more(l, v.runs.len() - 1, act(LivePill::other)));
    }
    if phase == Phase::Answered && (v.card || v.here().is_some_and(|(_, s)| s == Shape::Grown)) {
        all.push(agent_pill::collapse(l, act(LivePill::collapse)));
    }
    all.push(agent_pill::put_away(l, phase.over(), act(LivePill::put_away)));
    all
}

/// Copies the answer, as the browser does.
fn copy(s: &mut Docs, tx: &mut Tx) {
    let (sentence, rest) = pill(s).front().ending();
    tx.copy_then(format!("{sentence}\n{rest}"), |_: &mut Docs, _, _| ());
}

/// The number that goes to row `i` while ⌘ is held: only the pages have one.
fn number(rows: &[Row], i: usize) -> usize {
    rows[..=i].iter().filter(|r| matches!(r, Row::Page(_))).count()
}

fn failure(l: &Look) -> El {
    let o = Outcome::NotSignedIn;
    let sign_in = Button::new(l, "Sign in").primary().press(act(LivePill::again)).key("pill-sign-in");
    let again = Button::new(l, "Run again").press(act(LivePill::again)).key("pill-again");
    agent_pill::failed(l, o.line(), o.next(), None, [sign_in, again])
}

/// The box with a question, an answer, or why there is none.
fn grown(v: &LivePill, l: &Look, phase: Phase, w: f32) -> El {
    let (r, sc) = (v.front(), v.front().script());
    let inner = match phase {
        Phase::Asks(id) => {
            let one = |words: &str, a: Answer, key: &'static str| Button::new(l, words).press(act(move |v: &mut LivePill| v.answer(a))).key(key);
            let last = v.seen() - 1;
            let see = (v.page != Some(last)).then(|| Button::new(l, "See the page").quiet().press(act(move |v: &mut LivePill| v.page = Some(last))).key("pill-see"));
            let answers = agent_pill::answers(format!("pill-answers-{id}"), w, [(sc.yes, one(sc.yes, Answer::Yes, "pill-yes")), (sc.no, one(sc.no, Answer::No, "pill-no"))], see);
            agent_pill::asks(l, format!("“{}”", sc.question), format!("“{}”", sc.details), Some(answers))
        }
        Phase::Answered => {
            let (sentence, rest) = r.ending();
            agent_pill::answer(l, agent_pill::sentence(l, sentence), Some(rest), None)
        }
        _ => failure(l),
    };
    let feet = match phase {
        Phase::Asks(_) => vec![agent_pill::asks_foot(l, OPEN)],
        Phase::Answered => vec![
            agent_pill::follow_up(l, &v.typed.text, OPEN).key("pill-follow-up").focusable(true).press_on_return().on_press(act(LivePill::open)),
            agent_pill::foot(l).child(agent_pill::copy(l, "", copy)),
        ],
        _ => vec![],
    };
    col().w(w).child(agent_pill::head(l, agent_pill::spark(l, 18.0), sc.asked, None, end_buttons(v, l, phase))).child(agent_pill::grown(w, inner, feet))
}

/// The card, with the keys on its field.
fn card(v: &LivePill, l: &Look, phase: Phase, w: f32) -> El {
    let (r, sc, rows) = (v.front(), v.front().script(), v.rows());
    let said: Vec<El> = match phase {
        Phase::Works => [agent_pill::sentence(l, r.doing()).key("pill-now").max_lines(2)].into_iter().chain(agent_pill::added(l, &r.added, r.heard)).collect(),
        Phase::Asks(_) => vec![agent_pill::asks(l, format!("“{}”", sc.question), format!("“{}”", sc.details), None)],
        Phase::Answered => {
            let (sentence, rest) = r.ending();
            vec![agent_pill::answer(l, agent_pill::sentence(l, sentence), Some(rest), None)]
        }
        Phase::Failed => vec![failure(l)],
    };
    let list = rows.iter().enumerate().map(|(i, row)| {
        let (title, detail, mark) = match *row {
            Row::Answer(a) => (if a == Answer::Yes { sc.yes } else { sc.no }, "", rune::icon(if a == Answer::Yes { &icons::CHECK } else { &icons::CLOSE }, 14.0).color(bar::icon_ink(l))),
            Row::Page(_) if matches!(phase, Phase::Asks(_)) => ("Look at the page first", "", page_icon(l)),
            Row::Page(p) => (sc.pages[p].0, sc.pages[p].1, page_icon(l)),
        };
        let number = matches!(row, Row::Page(_)).then(|| number(&rows, i));
        let row = *row;
        agent_pill::choice(l, title, detail, mark, v.sel == Some(i), number).key(format!("pill-row-{i}")).label(title).cursor(Cursor::Pointer).on_press(act(move |v: &mut LivePill| v.run_row(row)))
    });
    // A phone has room for a few words, and for one way out.
    let narrow = w < 380.0;
    let placeholder = if narrow && phase == Phase::Works { "Add something" } else { agent_pill::prompt(phase) };
    let field = agent_pill::field(l, &v.typed, placeholder).key("pill-field").on_edit(|s: &mut Docs| &mut s.play.pill.typed).on_input_change(|s: &mut Docs, tx: &mut Tx| {
        // What is typed now is the choice.
        pill(s).sel = None;
        tx.instant();
    }).on_input_key(on_key);
    let button = match phase {
        Phase::Works => Some(agent_pill::stop(l, act(LivePill::stop))),
        Phase::Answered => Some(agent_pill::copy(l, "⌘C", copy)),
        _ => None,
    };
    let enter = match (phase, v.sel.and_then(|i| rows.get(i))) {
        (Phase::Asks(_), Some(Row::Page(_))) => Some("Go there"),
        (Phase::Asks(_), Some(_)) => Some("Answer"),
        (Phase::Asks(_), None) if !v.typed.text.trim().is_empty() => Some("Answer"),
        (Phase::Failed, _) => Some("Sign in"),
        _ => None,
    };
    let foot = agent_pill::card_foot(l, phase, w, rows.len(), button, enter, (!narrow).then_some(OPEN));
    let time = (!phase.over()).then(|| r.time());
    col().w(w)
        .child(agent_pill::head(l, agent_pill::spark(l, 18.0), sc.asked, time.as_deref(), end_buttons(v, l, phase)))
        .child(agent_pill::card(w, HEIGHT - 170.0, said, list.collect(), Some(agent_pill::say(l, field)), foot))
}

/// The one box over the page: it grows and shrinks from one shape to the next.
fn over_the_page(v: &LivePill, l: &Look, room: f32) -> Option<El> {
    let (phase, shape) = v.here()?;
    let w = |most: f32| (room - 2.0 * MARGIN).min(most);
    let (face, inside) = match shape {
        _ if v.card => ("card", card(v, l, phase, w(agent_pill::CARD_W))),
        Shape::Grown => ("grown", grown(v, l, phase, w(agent_pill::GROWN_W))),
        Shape::Pill => {
            let r = v.front();
            // On a phone the words need the room of the shortcut, and of the time beside another agent.
            let (w, narrow) = (w(agent_pill::PILL_W), room < 372.0);
            let time = (phase == Phase::Works && !(narrow && v.has_another())).then(|| r.time());
            let line = if phase == Phase::Works { r.doing() } else { r.ending().0.to_string() };
            let open: fn(&mut LivePill) = if phase == Phase::Works { LivePill::open } else { |v| v.front_mut().pill.expand() };
            let keys = if narrow { "" } else { OPEN };
            ("line", AgentPill::new(l, agent_pill::spark(l, 17.0), line).time(time.as_deref()).keys(keys).buttons(end_buttons(v, l, phase)).width(w).face().key("pill-line").on_press(act(open)))
        }
        _ => return None,
    };
    let inside = el().key(format!("pill-face-{face}")).transition(Transition::none()).shrink_by(0.0).child(inside);
    // What is cut away is inside: the box's own shadow is not.
    let held = col().motion(agent_pill::GROW).clip_rounded(agent_pill::RADIUS).items_center().child_exit(Transition::none()).child(inside);
    let held = col().motion(agent_pill::GROW).instant_entrances().child(held);
    let role = if v.card { "group" } else { "status" };
    Some(agent_pill::lifted(l, agent_pill::shell(l, held), v.card).key("pill-box").role(role).label("Your agent").on_press(|_: &mut Docs, tx: &mut Tx| tx.live_only()))
}

/// Where it is once it is out of the way.
fn minimized<'a>(v: &LivePill, words: &'a mut (String, String)) -> Option<Says<'a>> {
    let (phase, _) = v.here().filter(|(_, shape)| *shape == Shape::Line && !v.card)?;
    if phase != Phase::Works {
        return Some(Says::NeedsYou);
    }
    *words = (v.front().doing(), v.front().time());
    Some(Says::Works { words: &words.0, time: &words.1 })
}

fn page_icon(l: &Look) -> El {
    sidebar::page_icon(l, &icons::GLOBE, l.space, 16.0)
}

fn tab(v: &LivePill, l: &Look, title: &str, page: Option<usize>) -> El {
    let on = v.page == page;
    let r = sidebar::tab_row(l.t.layout.row_height, l.t.radius.control)
        .child(sidebar::tab_body(page_icon(l), title.to_string(), sidebar::title_font(l, on), sidebar::title_ink(l, if on { TitleInk::Strong } else { TitleInk::Rest })).pl(6.0));
    let r = sidebar::tab_row_fill(r, l, if on { RowFill::Active } else { RowFill::Rest });
    let key = page.map_or("pill-tab-yours".to_string(), |p| format!("pill-tab-{p}"));
    let r = r.key(key).role("tab").label(title.to_string()).checked(on).focusable(true).press_on_return().cursor(Cursor::Pointer).on_press(act(move |v: &mut LivePill| v.page = page));
    sidebar::tab_cell(r, false, page.is_some())
}

/// The tabs, the agent's in its folder, and the pill at the foot once it is minimized.
fn side(v: &LivePill, l: &Look) -> El {
    let mut c = col().w(SIDE).shrink_by(0.0).h_full().padding(8.0).gap(2.0).child(tab(v, l, YOURS, None));
    // The folder goes when its answer is closed.
    if v.front().phase.is_none() || v.here().is_some() {
        let sc = v.front().script();
        let tabs = sc.pages[..v.seen()].iter().enumerate().map(|(i, p)| tab(v, l, p.0, Some(i))).collect();
        let name = sidebar::tab_row(l.t.layout.row_height, l.t.radius.control).child(sidebar::folder_body(l, sc.folder, None, true, false));
        c = c.child(sidebar::tab_cell(name, false, false)).child(sidebar::folder_tabs(l, tabs, None));
    }
    let mut words = Default::default();
    let line = minimized(v, &mut words).map(|says| {
        let line = agent_pill::line(l, agent_pill::spark(l, 16.0), says, OPEN).key("pill-minimized").on_press(act(LivePill::open));
        // Beside the time, as in the browser.
        if v.runs.len() > 1 && matches!(says, Says::Works { .. }) { line.child(agent_pill::more(l, v.runs.len() - 1, act(LivePill::other))) } else { line }
    });
    c.child(spacer()).children(line)
}

/// A small window with a page in it, and the pill over the page.
pub fn view(v: &LivePill, l: &Look, w: Width) -> El {
    let small = matches!(w, Width::Phone | Width::Narrow);
    // Until it is laid out: the least there is at this width.
    let room = v.room.unwrap_or(match w {
        Width::Phone => 272.0,
        Width::Narrow => 480.0,
        Width::Wide | Width::Full => 440.0,
    });
    let (title, about) = match v.page {
        Some(p) => (v.front().script().pages[p].0, "A page your agent is using."),
        None if v.here().is_none() => (YOURS, "Nothing is over your page any more."),
        None => (YOURS, "Your page. Your agent works beside it."),
    };
    let page = col().w_full().px(24.0).pt(26.0).gap(4.0)
        .child(text(title).key("pill-page").font(l.font(19.0, 600.0)).color(l.ink).truncate())
        .child(text(about).key("pill-about").font(l.font(13.0, 400.0)).color(l.muted).wrap());
    let sheet = el().w(0.0).grow(1.0).min_w(0.0).h_full().radius(10.0).clip_rounded(10.0).fill(l.page)
        .on_layout(|s: &mut Docs, r: [f32; 4]| pill(s).room = Some(r[2]))
        .child(page)
        .child(col().absolute(0.0, 0.0).w_full().h_full().pb(MARGIN).justify_end().items_center().children(over_the_page(v, l, room)));
    // Beside the card, a press goes back to the page.
    let sheet = if v.card { sheet.on_press(act(LivePill::close)) } else { sheet };
    let mut inside = row().w_full().h(0.0).grow(1.0).min_h(0.0);
    if !small {
        inside = inside.child(side(v, l));
    }
    inside = inside.child(row().w(0.0).grow(1.0).min_w(0.0).h_full().pt(if small { 0.0 } else { 8.0 }).pb(8.0).pr(8.0).pl(if small { 8.0 } else { 0.0 }).child(sheet));
    let mut window = col().key("pill-window").w_full().h(HEIGHT).radius(12.0).clip_rounded(12.0).fill(l.frame).border(1.0, l.line).focusable(true).role("group").label("A window with your agent’s pill").on_key(on_key);
    if small {
        // With the sidebar hidden, it is in the strip over the page.
        let mut words = Default::default();
        let strip = minimized(v, &mut words).map(|says| agent_pill::strip(l, agent_pill::spark(l, 14.0), says, true).key("pill-minimized").on_press(act(LivePill::open)));
        window = window.child(row().w_full().h(40.0).px(10.0).center_y().shrink_by(0.0).child(rune::icon(&icons::SIDEBAR, 16.0).color(l.muted)).child(spacer()).children(strip));
    }
    window.child(inside)
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const ACTS: [(&str, fn(&mut LivePill)); 20] = [
        ("next", LivePill::next),
        ("yes", |v| v.answer(Answer::Yes)),
        ("no", |v| v.answer(Answer::No)),
        ("open", LivePill::open),
        ("put away", LivePill::put_away),
        ("collapse", LivePill::collapse),
        ("expand", |v| v.front_mut().pill.expand()),
        ("other", LivePill::other),
        ("stop", LivePill::stop),
        ("again", LivePill::again),
        ("type", |v| v.typed = TextEdit::new("two beds")),
        ("down", |v| _ = press(v, Key::Down, false)),
        ("up", |v| _ = press(v, Key::Up, false)),
        ("return", |v| _ = press(v, Key::Enter, false)),
        ("option return", |v| _ = press(v, Key::Enter, true)),
        ("command 1", |v| _ = command(v, '1')),
        ("command 0", |v| _ = command(v, '0')),
        ("command dot", |v| _ = command(v, '.')),
        ("press beside", LivePill::close),
        ("escape", |v| _ = press(v, Key::Escape, false)),
    ];

    fn press(v: &mut LivePill, key: Key, alt: bool) -> bool {
        v.key(&KeyEvent { key, mods: rune::Mods { alt, ..Default::default() } })
    }

    fn command(v: &mut LivePill, key: char) -> bool {
        v.key(&KeyEvent { key: Key::Command(key), mods: rune::Mods { cmd: true, ..Default::default() } })
    }

    fn copy(v: &LivePill) -> LivePill {
        LivePill { runs: v.runs.clone(), typed: TextEdit::new(&v.typed.text), ..*v }
    }

    /// Everything that decides what can happen next. Question numbers only count up, so what is
    /// kept of one is whether it was put off, and the page on screen changes nothing.
    fn state(v: &LivePill) -> String {
        let runs: Vec<_> = v.runs.iter().map(|r| {
            let phase = r.phase.map(|p| match p { Phase::Asks(_) => "asks".to_string(), p => format!("{p:?}") });
            let later = [Phase::Works, Phase::Answered, Phase::Failed].map(|p| r.pill.shape(p));
            (r.script, phase, r.here().map(|h| h.1), later, r.step, r.added.len().min(1), r.heard, r.answer, r.just)
        }).collect();
        format!("{runs:?} {} {} {:?}", v.card, v.typed.text, v.sel)
    }

    /// Every state that can be reached from the page's seven, by everything a person can do in it.
    #[test]
    fn whatever_is_pressed_what_waits_for_the_person_is_in_sight_and_there_is_a_way_on() {
        let mut todo: Vec<LivePill> = SHOWS.iter().map(|(show, _)| {
            let mut v = LivePill::default();
            v.show(*show);
            v
        }).collect();
        let mut seen: HashSet<String> = todo.iter().map(state).collect();
        while let Some(v) = todo.pop() {
            let said = state(&v);
            assert!(!v.card || v.here().is_some(), "{said}: a card about nothing");
            assert!(v.sel.is_none_or(|i| v.card && i < v.rows().len()), "{said}: a row that is not there is chosen");
            // Behind the one in front, an agent only works: whatever needs the person is in front.
            assert!(v.runs[1..].iter().all(|r| r.phase == Some(Phase::Works)), "{said}");
            if let Some(phase) = v.front().phase {
                assert!(matches!(phase, Phase::Answered | Phase::Failed) || v.here().is_some(), "{said}: a run or its question is out of sight");
            }
            // A way on: Escape, a yes and the next step always lead to an ending, then to a new task.
            let mut on = copy(&v);
            on.typed = TextEdit::new("");
            for _ in 0..8 {
                press(&mut on, Key::Escape, false);
                if on.is_over() {
                    break;
                }
                on.answer(Answer::Yes);
                on.next();
            }
            assert!(on.is_over(), "{said}: it never ends");
            on.next();
            assert_eq!((on.here().map(|h| h.0), on.runs.len()), (Some(Phase::Works), 1), "{said}: the other agent is in front, or a new task begins");
            assert!(v.here().is_some() || v.runs.len() == 1, "{said}: an agent at work is behind nothing");

            for (name, act) in ACTS {
                let mut to = copy(&v);
                let asked = matches!(v.here(), Some((Phase::Asks(_), _)));
                act(&mut to);
                match name {
                    "yes" | "no" if asked => assert_eq!((to.front().phase, to.card), (Some(Phase::Works), false), "{said}: {name}"),
                    "yes" | "no" => assert_eq!(state(&to), said, "{name} counts only on a question"),
                    "put away" if v.runs.len() == 1 => assert!(!to.card && to.here().is_none_or(|h| h.1 == Shape::Line), "{said}: it is off the page"),
                    "collapse" if v.here().is_some_and(|h| h.0 == Phase::Answered) => assert_eq!(to.here(), Some((Phase::Answered, Shape::Pill)), "{said}"),
                    "command 0" => assert_eq!(state(&to), said, "no row has this number"),
                    "command 1" if v.card && asked => assert_eq!((to.front().phase, to.page), (v.front().phase, Some(2)), "{said}: ⌘1 goes to the page, and never answers"),
                    "escape" | "option return" if v.card => assert!(!to.card, "{said}: {name} leads out"),
                    _ => {}
                }
                if seen.insert(state(&to)) {
                    todo.push(to);
                }
            }
        }
        assert!(seen.len() > 200, "the walk covers it: {}", seen.len());
    }

    /// A task told by its keys, from the first line to a follow-up.
    #[test]
    fn words_go_where_the_agent_is() {
        let mut v = LivePill::default();
        let say = |v: &mut LivePill, words: &str| {
            v.typed = TextEdit::new(words);
            press(v, Key::Enter, false);
        };
        press(&mut v, Key::Enter, true);
        say(&mut v, "with dinner");
        assert_eq!((v.front().added.as_slice(), v.front().heard, v.card, v.typed.text.as_str()), (&["with dinner".to_string()][..], false, true, ""), "added, and the keys stay");
        v.next();
        assert!(v.front().heard);
        v.next();
        assert!(v.card && v.waits(), "its question comes up on the open card, with nothing chosen: {:?}", v.sel);
        press(&mut v, Key::Enter, false);
        assert!(v.waits(), "a Return meant for something else answers nothing");
        say(&mut v, "only if it has a lake view");
        assert_eq!((v.front().answer, v.card), (Some(Answer::Words), false));
        v.next();
        v.next();
        assert_eq!(v.front().ending().1.lines().last(), Some("- Nothing is booked"), "only a yes books it");
        v.open();
        v.typed = TextEdit::new("and for three?");
        press(&mut v, Key::Escape, false);
        assert_eq!((v.here(), v.typed.text.as_str()), (Some((Phase::Answered, Shape::Grown)), "and for three?"), "words not sent keep the answer");
        v.open();
        press(&mut v, Key::Enter, false);
        assert_eq!(v.here(), Some((Phase::Works, Shape::Pill)), "a follow-up is a new run");
    }
}
