//! The seam between the app and Chromium, as data.
//!
//! The app sends [`Command`]s and drains [`Event`]s through the [`Engine`] trait. [`Cef`] is the
//! real one. [`Replay`] plays back a trace (what the app sent, what Chromium answered) so the
//! Rune side can be tested headlessly, with no Chromium and no window. [`Recorder`] wraps any
//! engine and writes the same trace format, so a live run produces the history a test replays.
//!
//! A trace is JSON lines, one step each, in the order they happened:
//!
//! ```text
//! {"got":"Ready"}
//! {"sent":{"CreateTab":{"tab":1,"url":"https://example.com/"}}}
//! {"got":{"Url":[1,"https://example.com/"]}}
//! {"got":{"Title":[1,"Example Domain"]}}
//! ```
//!
//! `got` lines before the first `sent` arrive at start. Each `sent` line is the command the app
//! must send next, and the `got` lines after it are Chromium's answer to it.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::{Event, TabKey};

/// What the app asks Chromium to do. Tab, navigation and find calls go through here so far;
/// focus, popups and window placement are still direct calls into this crate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    CreateTab { tab: TabKey, url: String },
    Navigate { tab: TabKey, url: String },
    CloseTab(TabKey),
    Back(TabKey),
    Forward(TabKey),
    Reload(TabKey),
    FetchFavicon { tab: TabKey, url: String },
    /// Light (`Some(false)`) or dark (`Some(true)`) pages, or `None` to follow the Mac.
    SetColorScheme(Option<bool>),
    /// Find in page: a new search (`next: false`), or the next or previous match of the same
    /// one. Empty text stops finding.
    Find { tab: TabKey, text: String, forward: bool, next: bool },
    /// Ends find in page and clears its highlights.
    StopFinding(TabKey),
}

/// Chromium as the app sees it: commands out, events in.
pub trait Engine {
    fn send(&mut self, command: Command);
    /// What Chromium reported since the last call.
    fn take_events(&mut self) -> Vec<Event>;
}

/// The real Chromium: each command is the same call into this crate the app made before.
#[derive(Default)]
pub struct Cef;

impl Engine for Cef {
    fn send(&mut self, command: Command) {
        match command {
            Command::CreateTab { tab, url } => crate::create_tab(tab, &url),
            Command::Navigate { tab, url } => crate::navigate(tab, &url),
            Command::CloseTab(tab) => crate::close_tab(tab),
            Command::Back(tab) => crate::back(tab),
            Command::Forward(tab) => crate::forward(tab),
            Command::Reload(tab) => crate::reload(tab),
            Command::FetchFavicon { tab, url } => crate::fetch_favicon(tab, &url),
            Command::SetColorScheme(dark) => crate::set_color_scheme(dark),
            Command::Find { tab, text, forward, next } => crate::find(tab, &text, forward, next),
            Command::StopFinding(tab) => crate::stop_finding(tab),
        }
    }

    fn take_events(&mut self) -> Vec<Event> {
        crate::take_events()
    }
}

/// One line of a trace.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    Sent(Command),
    Got(Event),
}

/// Reads a trace: one [`Step`] per line, blank lines and `#` comments skipped.
pub fn parse_trace(text: &str) -> Result<Vec<Step>, String> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .map(|(i, l)| serde_json::from_str(l).map_err(|e| format!("line {}: {e}", i + 1)))
        .collect()
}

pub fn read_trace(path: &Path) -> Result<Vec<Step>, String> {
    parse_trace(&std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?)
}

/// A command the app sent that the trace did not expect next.
#[derive(Clone, Debug, PartialEq)]
pub struct Mismatch {
    /// The `sent` step the trace expected, or `None` past the trace's end.
    pub expected: Option<Command>,
    pub got: Command,
}

/// Chromium played back from a trace. A command that matches the trace's next `sent` step
/// releases the `got` steps after it; any other command is kept as a [`Mismatch`] and moves
/// nothing, so a test sees exactly where the app went off script.
pub struct Replay {
    steps: Vec<Step>,
    /// Index of the next step not yet played.
    cursor: usize,
    queue: VecDeque<Event>,
    pub sent: Vec<Command>,
    pub mismatches: Vec<Mismatch>,
}

impl Replay {
    pub fn new(steps: Vec<Step>) -> Replay {
        let mut r = Replay { steps, cursor: 0, queue: VecDeque::new(), sent: vec![], mismatches: vec![] };
        r.release();
        r
    }

    /// Queues the `got` steps from the cursor up to the next `sent` step.
    fn release(&mut self) {
        while let Some(Step::Got(e)) = self.steps.get(self.cursor) {
            self.queue.push_back(e.clone());
            self.cursor += 1;
        }
    }

    /// The command the trace expects next, if any.
    pub fn expected(&self) -> Option<&Command> {
        match self.steps.get(self.cursor) {
            Some(Step::Sent(c)) => Some(c),
            _ => None,
        }
    }

    /// Every step played and every event taken.
    pub fn finished(&self) -> bool {
        self.cursor == self.steps.len() && self.queue.is_empty()
    }

    /// A replay to hand the app as its engine, and a handle the test keeps to read what the
    /// app sent.
    pub fn shared(steps: Vec<Step>) -> (Box<dyn Engine>, Rc<RefCell<Replay>>) {
        let r = Rc::new(RefCell::new(Replay::new(steps)));
        (Box::new(SharedReplay(r.clone())), r)
    }
}

struct SharedReplay(Rc<RefCell<Replay>>);

impl Engine for SharedReplay {
    fn send(&mut self, command: Command) {
        self.0.borrow_mut().send(command)
    }

    fn take_events(&mut self) -> Vec<Event> {
        self.0.borrow_mut().take_events()
    }
}

impl Engine for Replay {
    fn send(&mut self, command: Command) {
        self.sent.push(command.clone());
        if self.expected() == Some(&command) {
            self.cursor += 1;
            self.release();
        } else {
            self.mismatches.push(Mismatch { expected: self.expected().cloned(), got: command });
        }
    }

    fn take_events(&mut self) -> Vec<Event> {
        self.queue.drain(..).collect()
    }
}

/// Wraps an engine and writes every command and event to a trace, as they pass.
pub struct Recorder<E> {
    inner: E,
    out: Box<dyn Write>,
    /// A write already failed (and said so once).
    failed: bool,
}

impl<E: Engine> Recorder<E> {
    pub fn new(inner: E, out: Box<dyn Write>) -> Recorder<E> {
        Recorder { inner, out, failed: false }
    }

    fn write(&mut self, step: &Step) {
        // Favicon pixels are large and say nothing about the flow: leave them out of the trace.
        if matches!(step, Step::Got(Event::FaviconRgba(..))) {
            return;
        }
        let Ok(line) = serde_json::to_string(step) else { return };
        if let Err(e) = writeln!(self.out, "{line}").and_then(|_| self.out.flush())
            && !std::mem::replace(&mut self.failed, true)
        {
            eprintln!("lointain: the trace is incomplete from here, a write failed: {e}");
        }
    }
}

impl<E: Engine> Engine for Recorder<E> {
    fn send(&mut self, command: Command) {
        self.write(&Step::Sent(command.clone()));
        self.inner.send(command);
    }

    fn take_events(&mut self) -> Vec<Event> {
        let events = self.inner.take_events();
        for e in &events {
            self.write(&Step::Got(e.clone()));
        }
        events
    }
}

/// The live engine: [`Cef`], recorded to the file `LOINTAIN_TRACE` names when it is set. The
/// file must not exist yet, so a second run never overwrites a trace. A trace holds every
/// address visited, so check it for private ones before committing it.
pub fn live() -> Box<dyn Engine> {
    match std::env::var_os("LOINTAIN_TRACE").filter(|v| !v.is_empty()) {
        Some(path) => match std::fs::File::create_new(&path) {
            Ok(f) => Box::new(Recorder::new(Cef, Box::new(std::io::BufWriter::new(f)))),
            Err(e) => {
                eprintln!("lointain: cannot write trace {}: {e}", Path::new(&path).display());
                Box::new(Cef)
            }
        },
        None => Box::new(Cef),
    }
}

/// Events a trace check does not ask for: they come from a window being shown and clicked,
/// and the check keeps every window hidden.
pub fn window_only(e: &Event) -> bool {
    matches!(e, Event::PageFocused(_))
}

/// Where a trace check stopped: the event Chromium did not send (in time).
#[derive(Debug, Clone, PartialEq)]
pub struct Missing {
    /// The command it answers (`None`: what arrives before the first command).
    pub after: Option<Command>,
    pub expected: Event,
}

/// What a trace check found. `missing` is `None` when every event of the trace came back.
#[derive(Debug, Default)]
pub struct CheckReport {
    pub missing: Option<Missing>,
    /// Everything the engine sent, in order, including events the trace does not have.
    pub received: Vec<Event>,
}

/// The other side of [`Replay`]: plays a trace's commands into a real engine, and checks that
/// its events still come back. Each command is sent once the events before it have arrived.
/// The trace's events must arrive in their order; events between them are allowed (Chromium
/// sends a title twice, or a focus event), since a stricter rule fails on noise. `turn` lets
/// the engine work (pump Chromium) between polls; each answer gets `timeout` to arrive.
pub fn check(steps: &[Step], engine: &mut dyn Engine, mut turn: impl FnMut(), timeout: std::time::Duration) -> CheckReport {
    let mut report = CheckReport::default();
    let mut seen = 0; // events of `received` already matched or skipped
    let mut after = None;
    let mut i = 0;
    while i < steps.len() {
        match &steps[i] {
            Step::Sent(c) => {
                engine.send(c.clone());
                after = Some(c.clone());
            }
            Step::Got(want) if window_only(want) => {}
            Step::Got(want) => {
                let start = std::time::Instant::now();
                loop {
                    if let Some(at) = report.received[seen..].iter().position(|e| e == want) {
                        seen += at + 1;
                        break;
                    }
                    if start.elapsed() > timeout {
                        report.missing = Some(Missing { after, expected: want.clone() });
                        return report;
                    }
                    turn();
                    report.received.extend(engine.take_events().into_iter().filter(|e| !matches!(e, Event::FaviconRgba(..))));
                }
            }
        }
        i += 1;
    }
    report
}

/// Writes a trace from a real engine: sends `commands` in order and keeps what comes back.
/// It waits for `Ready` first, then after each command until no event has come for `quiet`
/// (at most `max`), so every answer lands after the command it answers. `turn` lets the engine
/// work between polls. With the hidden Chromium of the trace check, this records a flow with
/// no window and no focus taken; the replay test then proves the app sends these commands.
pub fn record(commands: &[Command], engine: &mut dyn Engine, mut turn: impl FnMut(), quiet: std::time::Duration, max: std::time::Duration) -> Vec<Step> {
    fn settle(out: &mut Vec<Step>, engine: &mut dyn Engine, turn: &mut impl FnMut(), until_ready: bool, quiet: std::time::Duration, max: std::time::Duration) {
        let start = std::time::Instant::now();
        let mut last = start;
        let mut ready = !until_ready;
        while start.elapsed() < max && (!ready || last.elapsed() < quiet) {
            turn();
            for e in engine.take_events() {
                if matches!(e, Event::FaviconRgba(..)) {
                    continue;
                }
                ready |= e == Event::Ready;
                last = std::time::Instant::now();
                out.push(Step::Got(e));
            }
        }
    }
    let mut out = Vec::new();
    settle(&mut out, engine, &mut turn, true, quiet, max);
    for c in commands {
        out.push(Step::Sent(c.clone()));
        engine.send(c.clone());
        settle(&mut out, engine, &mut turn, false, quiet, max);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACE: &str = r#"
# an open-page flow
{"got":"Ready"}
{"sent":{"CreateTab":{"tab":1,"url":"https://example.com/"}}}
{"got":{"Url":[1,"https://example.com/"]}}
{"got":{"Title":[1,"Example Domain"]}}
{"sent":{"Reload":1}}
{"got":{"Loading":{"tab":1,"loading":false,"back":false,"forward":false}}}
"#;

    fn create() -> Command {
        Command::CreateTab { tab: 1, url: "https://example.com/".into() }
    }

    #[test]
    fn events_before_the_first_command_arrive_at_start() {
        let mut r = Replay::new(parse_trace(TRACE).unwrap());
        assert_eq!(r.take_events(), vec![Event::Ready]);
        assert_eq!(r.take_events(), vec![]);
        assert_eq!(r.expected(), Some(&create()));
    }

    #[test]
    fn the_expected_command_releases_exactly_its_answer_in_order() {
        let mut r = Replay::new(parse_trace(TRACE).unwrap());
        r.take_events();
        r.send(create());
        assert_eq!(r.take_events(), vec![Event::Url(1, "https://example.com/".into()), Event::Title(1, "Example Domain".into())]);
        assert!(!r.finished());
        r.send(Command::Reload(1));
        assert!(!r.finished(), "not finished while an answer waits to be taken");
        assert_eq!(r.take_events(), vec![Event::Loading { tab: 1, loading: false, back: false, forward: false }]);
        assert!(r.finished(), "every step played");
        assert!(r.mismatches.is_empty());
    }

    #[test]
    fn an_unexpected_command_is_a_mismatch_and_moves_nothing() {
        let mut r = Replay::new(parse_trace(TRACE).unwrap());
        r.take_events();
        r.send(Command::Back(1));
        assert_eq!(r.mismatches, vec![Mismatch { expected: Some(create()), got: Command::Back(1) }]);
        assert_eq!(r.take_events(), vec![], "nothing released");
        assert_eq!(r.expected(), Some(&create()), "cursor did not move");
        // Past the end, every command is a mismatch too.
        r.send(create());
        r.send(Command::Reload(1));
        r.send(Command::Reload(1));
        assert_eq!(r.mismatches.last(), Some(&Mismatch { expected: None, got: Command::Reload(1) }));
        assert_eq!(r.sent.len(), 4, "every command is kept");
    }

    #[test]
    fn a_recording_replays_to_the_same_steps() {
        // Record a replay of the trace, then read the recording back: the same steps.
        #[derive(Clone, Default)]
        struct Buf(std::rc::Rc<std::cell::RefCell<Vec<u8>>>);
        impl Write for Buf {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.borrow_mut().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let steps = parse_trace(TRACE).unwrap();
        let buf = Buf::default();
        let mut rec = Recorder::new(Replay::new(steps.clone()), Box::new(buf.clone()));
        rec.take_events();
        rec.send(create());
        rec.take_events();
        rec.send(Command::Reload(1));
        rec.take_events();
        let text = String::from_utf8(buf.0.borrow().clone()).unwrap();
        assert_eq!(parse_trace(&text).unwrap(), steps);
    }

    #[test]
    fn a_bad_line_names_its_line_number() {
        let e = parse_trace("{\"got\":\"Ready\"}\n{\"sent\":{\"Fly\":1}}").unwrap_err();
        assert!(e.starts_with("line 2:"), "{e}");
    }

    fn ms(n: u64) -> std::time::Duration {
        std::time::Duration::from_millis(n)
    }

    /// The engine under check gives back the trace itself: everything matches.
    #[test]
    fn check_passes_when_the_engine_answers_as_recorded() {
        let steps = parse_trace(TRACE).unwrap();
        let mut engine = Replay::new(steps.clone());
        let r = check(&steps, &mut engine, || {}, ms(50));
        assert_eq!(r.missing, None, "{:?}", r.received);
        assert!(engine.finished());
    }

    /// Extra events in between (a repeated title, a focus event) are noise, not a failure.
    #[test]
    fn check_allows_extra_events() {
        let steps = parse_trace(TRACE).unwrap();
        let mut noisy = steps.clone();
        noisy.insert(3, Step::Got(Event::PageFocused(1)));
        noisy.insert(3, Step::Got(Event::Title(1, "loading…".into())));
        let mut engine = Replay::new(noisy);
        assert_eq!(check(&steps, &mut engine, || {}, ms(50)).missing, None);
    }

    /// Chromium changed what it sends: the check names the event that never came, and after
    /// which command.
    #[test]
    fn check_names_the_event_that_did_not_come() {
        let steps = parse_trace(TRACE).unwrap();
        let mut changed = steps.clone();
        for s in &mut changed {
            if let Step::Got(Event::Title(_, t)) = s {
                *t = "Renamed".into();
            }
        }
        let mut engine = Replay::new(changed);
        let r = check(&steps, &mut engine, || {}, ms(50));
        let m = r.missing.expect("a changed title is caught");
        assert!(matches!(m.expected, Event::Title(1, ref t) if t == "Example Domain"));
        assert!(matches!(m.after, Some(Command::CreateTab { tab: 1, .. })));
        assert!(r.received.contains(&Event::Title(1, "Renamed".into())));
    }

    /// Events out of the trace's order do not count as matching it.
    #[test]
    fn check_holds_the_order() {
        let steps = parse_trace(TRACE).unwrap();
        let mut swapped = steps.clone();
        let (u, t) = (swapped.iter().position(|s| matches!(s, Step::Got(Event::Url(..)))).unwrap(), swapped.iter().position(|s| matches!(s, Step::Got(Event::Title(..)))).unwrap());
        swapped.swap(u, t);
        let mut engine = Replay::new(swapped);
        assert!(check(&steps, &mut engine, || {}, ms(50)).missing.is_some());
    }

    /// A focus event in the trace is not asked for: the check keeps windows hidden.
    #[test]
    fn check_does_not_ask_for_focus_events() {
        let mut steps = parse_trace(TRACE).unwrap();
        steps.push(Step::Got(Event::PageFocused(1)));
        let mut engine = Replay::new(parse_trace(TRACE).unwrap());
        assert_eq!(check(&steps, &mut engine, || {}, ms(50)).missing, None);
    }

    /// Recording a replayed trace gives the same trace back: each answer after its command.
    #[test]
    fn record_keeps_each_answer_after_its_command() {
        let steps = parse_trace(TRACE).unwrap();
        let commands: Vec<Command> = steps.iter().filter_map(|s| if let Step::Sent(c) = s { Some(c.clone()) } else { None }).collect();
        let mut engine = Replay::new(steps.clone());
        assert_eq!(record(&commands, &mut engine, || {}, ms(5), ms(200)), steps);
    }
}
