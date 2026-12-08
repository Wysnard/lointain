//! The Rune side of the engine seam, headless: the whole Lointain UI (its keymap, command bar,
//! poll loop and sidebar) driven by keys, with Chromium played back from a trace. No window
//! opens and no Chromium starts.

use std::path::Path;

use lointain::state::State;
use lointain_core::Browser;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_engine::seam::{Replay, Step, read_trace};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

/// Replay handed to the app, kept reachable so the test can read what the app sent.
struct Shared(std::rc::Rc<std::cell::RefCell<Replay>>);

impl lointain_engine::Engine for Shared {
    fn send(&mut self, c: lointain_engine::Command) {
        self.0.borrow_mut().send(c)
    }
    fn take_events(&mut self) -> Vec<lointain_engine::Event> {
        self.0.borrow_mut().take_events()
    }
}

fn trace(name: &str) -> Vec<Step> {
    read_trace(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/traces").join(name)).unwrap()
}

/// A fresh browser (no tabs, default keys) whose engine is the given trace.
fn app(steps: Vec<Step>) -> (Runtime<State>, std::rc::Rc<std::cell::RefCell<Replay>>) {
    let replay = std::rc::Rc::new(std::cell::RefCell::new(Replay::new(steps)));
    let mut s = State::with(std::env::temp_dir().join("lointain-engine-replay"), Config::default(), Theme::default_dark(), Browser::new("Personal"), vec![], Default::default());
    s.set_keymap(Default::default());
    s.bar_inline = true; // the bar draws in the main window, as in headless snapshots
    s.engine = Box::new(Shared(replay.clone()));
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    (rt, replay)
}

fn key(rt: &mut Runtime<State>, key: Key, cmd: bool) {
    rt.key(KeyEvent { key, mods: Mods { cmd, ..Default::default() } });
    rt.frame(1.0 / 60.0);
}

/// Frames until the replay has nothing left to deliver (a few are enough: each poll drains all).
fn settle(rt: &mut Runtime<State>) {
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
}

fn texts(rt: &Runtime<State>) -> Vec<String> {
    rt.elements().into_iter().filter_map(|e| e.text).collect()
}

/// ⌘T, type an address, Enter: the flow every test here plays.
fn open_from_bar(rt: &mut Runtime<State>, address: &str) {
    settle(rt); // Ready arrives
    key(rt, Key::Command('t'), true);
    assert!(rt.state.bar.open, "⌘T opens the command bar");
    for c in address.chars() {
        key(rt, Key::Text(c.to_string()), false);
    }
    assert_eq!(rt.state.bar.query.text, address, "typing reaches the bar's field");
    key(rt, Key::Enter, false);
    settle(rt);
}

#[test]
fn open_a_page_and_get_its_title() {
    let (mut rt, replay) = app(trace("open-page.jsonl"));
    open_from_bar(&mut rt, "example.com");
    let r = replay.borrow();
    assert!(r.mismatches.is_empty(), "the app went off script: {:#?}\nsent: {:#?}", r.mismatches, r.sent);
    assert!(r.finished(), "the trace was not played to its end; next expected: {:?}", r.expected());
    assert!(!rt.state.bar.open, "Enter closes the bar");
    let shown = texts(&rt);
    assert!(shown.iter().any(|t| t == "Example Domain"), "the sidebar shows the page's title; it shows {shown:?}");
}

/// Proof the test can fail: the same flow against a trace whose page title differs must not
/// show "Example Domain".
#[test]
fn a_different_title_in_the_trace_shows_that_title() {
    let mut steps = trace("open-page.jsonl");
    for s in &mut steps {
        if let Step::Got(lointain_engine::Event::Title(_, t)) = s {
            *t = "Something Else".into();
        }
    }
    let (mut rt, replay) = app(steps);
    open_from_bar(&mut rt, "example.com");
    assert!(replay.borrow().mismatches.is_empty());
    let shown = texts(&rt);
    assert!(!shown.iter().any(|t| t == "Example Domain"), "a title the trace never sent is on screen: {shown:?}");
    assert!(shown.iter().any(|t| t == "Something Else"), "{shown:?}");
}

/// Proof the test can fail: when the app sends a command the trace does not expect next (here
/// another address), the replay says where it went off script and releases nothing.
#[test]
fn a_command_the_trace_does_not_expect_is_caught() {
    let (mut rt, replay) = app(trace("open-page.jsonl"));
    open_from_bar(&mut rt, "example.org");
    let r = replay.borrow();
    assert_eq!(r.mismatches.len(), 1, "sent: {:#?}", r.sent);
    assert!(matches!(&r.mismatches[0].got, lointain_engine::Command::CreateTab { url, .. } if url.contains("example.org")));
    assert!(!r.finished());
    assert!(!texts(&rt).iter().any(|t| t == "Example Domain"), "no answer was played for the wrong command");
}
