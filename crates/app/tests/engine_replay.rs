//! The Rune side of the engine seam, headless: the whole Lointain UI (its keymap, command bar,
//! poll loop and sidebar) driven by keys, with Chromium played back from a trace. No window
//! opens and no Chromium starts.

use std::path::Path;

use lointain::state::State;
use lointain_core::Browser;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_core::TabId;
use lointain_engine::seam::{Replay, Step, read_trace};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

fn trace(name: &str) -> Vec<Step> {
    read_trace(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/traces").join(name)).unwrap()
}

/// A first run (default config, no session, default keys), as the live app starts, whose
/// engine is the given trace.
fn app(steps: Vec<Step>) -> (Runtime<State>, std::rc::Rc<std::cell::RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(steps);
    let mut s = State::with(std::env::temp_dir().join("lointain-engine-replay"), Config::default(), Theme::default_dark(), Browser::first_run(&Config::default().spaces), vec![], Default::default());
    s.set_keymap(Default::default());
    s.bar_inline = true; // the bar draws in the main window, as in headless snapshots
    s.engine = engine;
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

/// The texts drawn inside the sidebar row of a tab (the element keyed `tab-<id>`).
fn tab_row_texts(rt: &Runtime<State>, id: u64) -> Vec<String> {
    texts_in(rt, &format!("tab-{id}"))
}

/// The texts drawn inside the element with this key.
fn texts_in(rt: &Runtime<State>, key: &str) -> Vec<String> {
    let all = rt.elements();
    let Some(row) = all.iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting) else { return vec![] };
    let [x, y, w, h] = row.rect;
    let inside = |r: [f32; 4]| r[0] >= x && r[1] >= y && r[0] + r[2] <= x + w + 0.5 && r[1] + r[3] <= y + h + 0.5;
    all.iter().filter(|e| !e.exiting && inside(e.rect)).filter_map(|e| e.text.clone()).collect()
}

/// The page in open-page.jsonl, recorded from the real app.
const TAB: u64 = 3;
const TITLE: &str = "The GNU Operating System and the Free Software Movement";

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
    open_from_bar(&mut rt, "www.gnu.org");
    let r = replay.borrow();
    assert!(r.mismatches.is_empty(), "the app went off script: {:#?}\nsent: {:#?}", r.mismatches, r.sent);
    assert!(r.finished(), "the trace was not played to its end; next expected: {:?}", r.expected());
    assert!(!rt.state.bar.open, "Enter closes the bar");
    assert_eq!(rt.state.b.tab(TabId(TAB)).map(|t| t.title.as_str()), Some(TITLE));
    let row = tab_row_texts(&rt, TAB);
    assert!(row.iter().any(|t| t == TITLE), "the tab's sidebar row shows the page's title; it shows {row:?}");
    // LOINTAIN_REPLAY_SHOT=<file.png> saves the sidebar as the replay left it, to look at.
    if let Some(path) = std::env::var_os("LOINTAIN_REPLAY_SHOT") {
        let (w, h, rgba) = rt.capture_subtree_pixels("sidebar").unwrap().to_rgba().unwrap();
        let mut enc = png::Encoder::new(std::fs::File::create(path).unwrap(), w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&rgba).unwrap();
    }
}

/// Proof the test can fail: the same flow against a trace whose page title differs must not
/// show the recorded one.
#[test]
fn a_different_title_in_the_trace_shows_that_title() {
    let mut steps = trace("open-page.jsonl");
    for s in &mut steps {
        if let Step::Got(lointain_engine::Event::Title(_, t)) = s {
            *t = "Something Else".into();
        }
    }
    let (mut rt, replay) = app(steps);
    open_from_bar(&mut rt, "www.gnu.org");
    assert!(replay.borrow().mismatches.is_empty());
    assert!(!texts(&rt).iter().any(|t| t == TITLE), "a title the trace never sent is on screen");
    let row = tab_row_texts(&rt, TAB);
    assert!(row.iter().any(|t| t == "Something Else"), "{row:?}");
}

/// Proof the test can fail: when the app sends a command the trace does not expect next (here
/// another address), the replay says where it went off script and releases nothing.
#[test]
fn a_command_the_trace_does_not_expect_is_caught() {
    let (mut rt, replay) = app(trace("open-page.jsonl"));
    open_from_bar(&mut rt, "www.fsf.org");
    let r = replay.borrow();
    assert_eq!(r.mismatches.len(), 1, "sent: {:#?}", r.sent);
    assert!(matches!(&r.mismatches[0].got, lointain_engine::Command::CreateTab { url, .. } if url.contains("www.fsf.org")));
    assert!(!r.finished());
    assert!(!texts(&rt).iter().any(|t| t == TITLE), "no answer was played for the wrong command");
}

/// Find in page against Chromium's recorded answers: ⌘F, type, Enter for the next match, Esc.
#[test]
fn find_in_page_shows_chromiums_count_and_steps() {
    use lointain::find::Found;
    let (mut rt, replay) = app(trace("find.jsonl"));
    open_from_bar(&mut rt, "www.gnu.org");
    key(&mut rt, Key::Command('f'), true);
    assert_eq!(rt.state.bar.mode, lointain::state::BarMode::Find, "⌘F opens find");
    for c in "free".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    settle(&mut rt);
    assert_eq!(rt.state.find.found, Some(Found { count: 45, active: 0 }));
    let pill = texts_in(&rt, "find");
    assert!(pill.iter().any(|t| t == "1 of 45"), "the find pill shows Chromium's count; it shows {pill:?}");
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert_eq!(rt.state.find.found, Some(Found { count: 45, active: 1 }), "Enter asks for the next match");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(!rt.state.bar.open, "Esc closes find");
    assert_eq!(rt.state.find.found, None);
    let r = replay.borrow();
    assert!(r.mismatches.is_empty(), "the app went off script: {:#?}\nsent: {:#?}", r.mismatches, r.sent);
    assert!(r.finished(), "the trace was not played to its end; next expected: {:?}", r.expected());
}
