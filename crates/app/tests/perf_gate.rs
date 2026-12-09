//! The headless perf gate (run by the pre-commit hook): the browser UI shares the main thread
//! with Chromium's browser work and with every trackpad event on its way to the page, so any
//! work it does while a person scrolls or watches a video is a frame the page may drop. These
//! tests hold the frame loop to "no work unless something changed":
//! - an idle frame sends nothing to Chromium or AppKit and asks for no redraw;
//! - a page repeating the same news (title, loading state) costs no redraw;
//! - a frame of the loop stays well under a 120 Hz frame.
//! The live side (real Chromium, frame gaps while scrolling) is scripts/perf-audit.sh.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use lointain::state::State;
use lointain_core::Browser;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_engine::seam::{Replay, Step, World, read_trace};
use lointain_engine::Event;
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

fn app(steps: Vec<Step>) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(steps);
    replay.borrow_mut().world = World::default();
    let name = std::thread::current().name().unwrap_or("perf").replace("::", "-");
    let dir = std::env::temp_dir().join(format!("lointain-perf-gate-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = State::with(dir, Config::default(), Theme::default_dark(), Browser::first_run(&Config::default().spaces), vec![], Default::default(), engine);
    s.set_keymap(Default::default());
    s.bar_inline = true;
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    (rt, replay)
}

fn key(rt: &mut Runtime<State>, key: Key, cmd: bool) {
    rt.key(KeyEvent { key, mods: Mods { cmd, ..Default::default() } });
    rt.frame(1.0 / 60.0);
}

/// The opening of navigate.jsonl: a fixed page opened from the bar and loaded (through its
/// favicon fetch), recorded from real Chromium.
fn trace() -> Vec<Step> {
    let all = read_trace(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/traces/navigate.jsonl")).unwrap();
    let end = all.iter().position(|s| matches!(s, Step::Sent(lointain_engine::Command::FetchFavicon { .. }))).expect("the trace fetches a favicon");
    all[..=end].to_vec()
}

/// A page open and loaded (home.html from the fixed pages), the bar closed, everything settled.
fn page_open() -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (mut rt, replay) = app(trace());
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
    key(&mut rt, Key::Command('t'), true);
    for c in "127.0.0.1:47183/home.html".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    {
        let r = replay.borrow();
        assert!(r.mismatches.is_empty(), "the flow went off script: {:#?}", r.mismatches);
        assert!(r.finished(), "the page did not finish loading; next expected: {:?}", r.expected());
    }
    (rt, replay)
}

fn redraws() -> u64 {
    lointain::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws))
}

/// Mutation check: LOINTAIN_PERF_GATE_PLANT=redraw makes every poll report a change (as a
/// feature that redraws every frame would); the idle test must then fail.
fn planted() -> bool {
    std::env::var("LOINTAIN_PERF_GATE_PLANT").is_ok_and(|v| v == "redraw")
}

#[test]
fn an_idle_browser_does_no_work() {
    let (mut rt, replay) = page_open();
    let (sent, host) = {
        let r = replay.borrow();
        (r.sent.len(), r.host.len())
    };
    let before = redraws();
    for _ in 0..240 {
        if planted() {
            rt.state.dirty = true;
            rt.state.reload_files = true;
        }
        rt.frame(1.0 / 120.0);
    }
    let r = replay.borrow();
    assert_eq!(r.sent.len(), sent, "idle frames sent commands to Chromium: {:?}", &r.sent[sent..]);
    assert_eq!(r.host.len(), host, "idle frames moved windows or changed settings: {:?}", &r.host[host..]);
    assert_eq!(redraws() - before, 0, "idle frames asked for redraws: the browser UI drew while nothing changed");
}

#[test]
fn a_page_repeating_its_news_costs_no_redraw() {
    let (mut rt, replay) = page_open();
    let tab = rt.state.b.current().active.expect("a tab is open").0;
    let title = rt.state.b.tab(lointain_core::TabId(tab)).unwrap().title.clone();
    let loading = trace()
        .into_iter()
        .rev()
        .find_map(|s| match s {
            Step::Got(e @ Event::Loading { loading: false, .. }) => Some(e),
            _ => None,
        })
        .expect("the trace ends its load");
    let before = redraws();
    for _ in 0..50 {
        replay.borrow_mut().deliver(Event::Title(tab, title.clone()));
        replay.borrow_mut().deliver(loading.clone());
        rt.frame(1.0 / 120.0);
    }
    assert_eq!(redraws() - before, 0, "the same title and loading state, again, redrew the browser UI");
    assert!(!rt.state.dirty, "the same news again marked the session for saving");
    // A real change still shows: the gate does not pass by ignoring news.
    replay.borrow_mut().deliver(Event::Title(tab, "A new title".into()));
    rt.frame(1.0 / 120.0);
    assert_eq!(redraws() - before, 1, "a new title must redraw once");
    assert_eq!(rt.state.b.tab(lointain_core::TabId(tab)).unwrap().title, "A new title");
}

/// The frame loop's own work (Chromium's news, the page window's place, saving) stays far under
/// a 120 Hz frame (8.3 ms), even unoptimised as tests build it.
#[test]
fn a_frame_of_the_loop_is_cheap() {
    let (mut rt, _replay) = page_open();
    lointain::UI_PERF.with(|g| *g.borrow_mut() = None);
    for _ in 0..500 {
        rt.frame(1.0 / 120.0);
    }
    let g = lointain::UI_PERF.with(|g| g.borrow_mut().take());
    let p = g.as_ref().expect("polls ran");
    let mean_ms = p.poll_us as f64 / p.polls as f64 / 1000.0;
    let max_ms = p.poll_max_us as f64 / 1000.0;
    assert!(mean_ms < 0.5, "the frame loop takes {mean_ms:.3} ms a frame on average (budget 0.5 ms)");
    assert!(max_ms < 4.0, "a frame of the loop took {max_ms:.2} ms (budget 4 ms, half a 120 Hz frame)");
}
