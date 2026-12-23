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

use lointain::history_store::HistoryStore;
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
    let mut s = State::with(dir, Config::default(), Theme::default_theme(), Browser::first_run(&Config::default().spaces), vec![], Default::default(), engine);
    s.set_keymap(Default::default());
    s.bar_inline = true;
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    // Copy unchanged subtrees from the last paint, as a release build does. A debug build
    // otherwise paints them again to check the copy, which the replay tests still do.
    rt.set_paint_keep_copies(true);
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
            // A feature that has the frame loop report a change every frame.
            rt.state.reload_files = true;
        }
        rt.frame(1.0 / 120.0);
    }
    let r = replay.borrow();
    assert_eq!(redraws() - before, 0, "240 idle frames asked for {} redraws: the browser UI drew while nothing changed", redraws() - before);
    assert_eq!(r.sent.len(), sent, "240 idle frames sent {} commands to Chromium, first {:?}", r.sent.len() - sent, r.sent.get(sent));
    assert_eq!(r.host.len(), host, "240 idle frames made {} window or setting calls, first {:?}", r.host.len() - host, r.host.get(host));
}

/// An agent's run has a clock, the one thing in the sidebar that changes by itself: two seconds
/// of frames redraw it when its time reads differently, not every frame.
#[test]
fn a_running_agents_clock_redraws_only_when_its_time_changes() {
    let (mut rt, replay) = page_open();
    let sp = rt.state.b.active_space;
    let fid = rt.state.b.create_agent_folder(sp, "Hut availability", "claude").expect("a folder");
    rt.state.runs.start(fid, &[7; 32]);
    // One frame the folder's row is built in, as the run's command would have asked for.
    rt.state.reload_files = true;
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    let sent = replay.borrow().sent.len();
    let before = redraws();
    for _ in 0..240 {
        if planted() {
            rt.state.reload_files = true;
        }
        rt.frame(1.0 / 120.0);
    }
    let drawn = redraws() - before;
    assert!((1..=3).contains(&drawn), "two seconds of a running agent asked for {drawn} redraws");
    assert_eq!(replay.borrow().sent.len(), sent, "and sent nothing to Chromium");
}

/// Two pages on screen (a split) cost nothing more at rest: idle frames send nothing, place no
/// window and redraw nothing, and Chromium focusing a page whose window is not key (it does so
/// for a page it has just made) costs no redraw.
#[test]
fn an_idle_split_does_no_work() {
    let (mut rt, replay) = page_open();
    let first = rt.state.b.current().active.expect("a page is open");
    let space = rt.state.b.active_space;
    // A second page, already made (as if Chromium had it), beside the first.
    let other = rt.state.b.new_tab(space, "http://127.0.0.1:47183/next.html").unwrap();
    rt.state.created.insert(other);
    rt.state.b.split(first, other, lointain_core::Side::Right).unwrap();
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    let shown = rt.state.shown.expect("pages placed");
    assert_eq!(shown.2.map(|p| p.0), Some(first), "both pages on screen before measuring");
    let (sent, host) = {
        let r = replay.borrow();
        (r.sent.len(), r.host.len())
    };
    let before = redraws();
    for i in 0..240 {
        if planted() {
            rt.state.reload_files = true;
        }
        if i % 20 == 0 {
            replay.borrow_mut().deliver(Event::PageFocused(first.0));
        }
        rt.frame(1.0 / 120.0);
    }
    let r = replay.borrow();
    assert_eq!(redraws() - before, 0, "240 idle frames with a split asked for {} redraws", redraws() - before);
    assert_eq!(r.sent.len(), sent, "240 idle frames with a split sent {} commands, first {:?}", r.sent.len() - sent, r.sent.get(sent));
    assert_eq!(r.host.len(), host, "240 idle frames with a split made {} window calls, first {:?}", r.host.len() - host, r.host.get(host));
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
/// a 120 Hz frame (8.3 ms) on average, even unoptimised as tests build it.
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
    eprintln!("idle poll: {:.1} us/frame ({mean_ms:.4} ms)", mean_ms * 1000.0);
    // The mean only: a single frame's wall time is at the mercy of the machine (a judge saw
    // 3 slow frames in 190 quiet runs), and a flaky gate gets skipped.
    assert!(mean_ms < 0.5, "the frame loop takes {mean_ms:.3} ms a frame on average (budget 0.5 ms)");
}

/// The repeated-title shortcut must not cost history its titles: a new address whose page has
/// the same title as the last one is still saved with that title.
#[test]
fn a_new_address_with_the_same_title_keeps_its_title_in_history() {
    let (mut rt, replay) = page_open();
    let tab = rt.state.b.current().active.expect("a tab is open").0;
    let title = rt.state.b.tab(lointain_core::TabId(tab)).unwrap().title.clone();
    let url = "http://127.0.0.1:47183/home.html#same-title";
    replay.borrow_mut().deliver(Event::Url(tab, url.into()));
    replay.borrow_mut().deliver(Event::Title(tab, title.clone()));
    rt.frame(1.0 / 120.0);
    let h = rt.state.history.iter().find(|h| h.url == url).expect("the new address is in history");
    assert_eq!(h.title, title, "the new address was saved without its title");
}

/// A full redraw of the browser UI with 200 tabs in the sidebar (view and layout, headless: no
/// GPU paint, which no gate here sees) stays far under a 120 Hz frame on average: a feature that makes every redraw slow fails here, not only one that
/// redraws too often. Each frame gets a new title, so each frame redraws.
#[test]
fn a_redraw_of_the_browser_ui_is_cheap() {
    let (mut rt, replay) = page_open();
    let tab = rt.state.b.current().active.expect("a tab is open").0;
    // A heavy sidebar: 200 tabs in this space, so a cost that grows with the tab count shows.
    let space = rt.state.b.active_space;
    for i in 0..200 {
        let _ = rt.state.b.new_tab(space, &format!("http://127.0.0.1:47183/home.html?{i}"));
    }
    let _ = rt.state.b.select_tab(lointain_core::TabId(tab));
    for i in 0..20 {
        replay.borrow_mut().deliver(Event::Title(tab, format!("warm {i}")));
        rt.frame(1.0 / 120.0);
    }
    let before = redraws();
    let n = 200;
    let start = std::time::Instant::now();
    for i in 0..n {
        replay.borrow_mut().deliver(Event::Title(tab, format!("Title {i}")));
        rt.frame(1.0 / 120.0);
    }
    let mean_ms = start.elapsed().as_secs_f64() * 1000.0 / n as f64;
    assert_eq!(redraws() - before, n as u64, "every frame was meant to redraw");
    // 1.3 ms: about twice today's cost, and under the 2.0 ms a redraw cost before the memoized
    // sidebar rows (#42), so losing that win fails here.
    let budget = std::env::var("LOINTAIN_PERF_REDRAW_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(1.3);
    eprintln!("200 tabs: full redraw {mean_ms:.3} ms");
    // Rune's memo check (`RUNE_VERIFY_MEMO`, `RUNE_MEMO_AUDIT`) rebuilds every reused row to
    // compare it, so the time is then the checker's (about 1.7 ms), not the app's.
    let on = |v: &str| std::env::var(v).is_ok_and(|v| !matches!(v.to_ascii_lowercase().as_str(), "" | "0" | "off" | "false"));
    if on("RUNE_VERIFY_MEMO") || on("RUNE_MEMO_AUDIT") {
        return;
    }
    assert!(mean_ms < budget, "a redraw of the browser UI with 200 tabs takes {mean_ms:.2} ms on average (budget {budget} ms; about 0.65 ms today, 2.0 ms before the memoized rows, 0.1 ms with one tab)");
}

/// The worst case of the redraw above: the space's colour flips every frame, so the look changes
/// and none of the 200 sidebar rows can be reused. Still well under a 120 Hz frame.
#[test]
fn a_full_200_tab_rebuild_on_space_colour_change_is_cheap() {
    let (mut rt, _replay) = page_open();
    let space = rt.state.b.active_space;
    for i in 0..200 {
        let _ = rt.state.b.new_tab(space, &format!("http://127.0.0.1:47183/home.html?{i}"));
    }
    for i in 0..10 {
        let _ = rt.state.b.set_color(space, lointain_core::SpaceColor::Palette(i % 2));
        rt.update(|_, tx| tx.animated());
        rt.frame(1.0 / 120.0);
    }
    let n = 40;
    let start = std::time::Instant::now();
    for i in 0..n {
        let _ = rt.state.b.set_color(space, lointain_core::SpaceColor::Palette(i % 2));
        rt.update(|_, tx| tx.animated());
        rt.frame(1.0 / 120.0);
    }
    let mean_ms = start.elapsed().as_secs_f64() * 1000.0 / n as f64;
    let budget = std::env::var("LOINTAIN_PERF_REBUILD_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(5.0);
    eprintln!("200 tabs (all rows rebuilt): {mean_ms:.3} ms");
    assert!(mean_ms < budget, "a full 200-tab rebuild takes {mean_ms:.2} ms on average (budget {budget} ms)");
}

// ---- switching: tabs, spaces, a new tab -------------------------------------------------------
//
// What each switch costs the main thread: the commands it sends to Chromium, the window and
// setting calls (`Host`), the redraws, and the wall time of its frames. Chromium's answers are
// not needed (the page windows exist once created), so these run against a replay that only
// says Chromium is ready.

fn ready_app() -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (mut rt, replay) = app(vec![Step::Got(Event::Ready)]);
    for _ in 0..5 {
        rt.frame(1.0 / 120.0);
    }
    (rt, replay)
}

fn chord(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1.0 / 120.0);
}

fn open(rt: &mut Runtime<State>, address: &str) {
    key(rt, Key::Command('t'), true);
    for c in address.chars() {
        key(rt, Key::Text(c.to_string()), false);
    }
    key(rt, Key::Enter, false);
    for _ in 0..3 {
        rt.frame(1.0 / 120.0);
    }
}

/// (commands, host calls, redraws, wall ms) per switch, over `n` switches made by `switch`.
fn cost(rt: &mut Runtime<State>, replay: &Rc<RefCell<Replay>>, n: usize, mut switch: impl FnMut(&mut Runtime<State>, usize)) -> (f64, f64, f64, f64, Vec<String>) {
    let (sent0, host0) = {
        let r = replay.borrow();
        (r.sent.len(), r.host.len())
    };
    let red0 = redraws();
    let start = std::time::Instant::now();
    for i in 0..n {
        switch(rt, i);
        rt.frame(1.0 / 120.0);
    }
    let ms = start.elapsed().as_secs_f64() * 1000.0 / n as f64;
    let r = replay.borrow();
    let sample: Vec<String> = r.sent[sent0..].iter().take(6).map(|c| format!("{c:?}")).chain(r.host[host0..].iter().take(6).map(|h| format!("{h:?}"))).collect();
    let n = n as f64;
    ((r.sent.len() - sent0) as f64 / n, (r.host.len() - host0) as f64 / n, (redraws() - red0) as f64 / n, ms, sample)
}

const CMD_ALT: Mods = Mods { cmd: true, alt: true, ctrl: false, shift: false, logo: false };

#[test]
fn switching_tabs_is_cheap() {
    let (mut rt, replay) = ready_app();
    open(&mut rt, "127.0.0.1:47183/home.html");
    open(&mut rt, "127.0.0.1:47183/next.html");
    let (cmds, hosts, redraws, ms, sample) = cost(&mut rt, &replay, 100, |rt, i| key(rt, Key::Command(if i % 2 == 0 { '1' } else { '2' }), true));
    let _ = &sample;
    eprintln!("tab switch: {cmds} commands, {hosts} host calls, {redraws} redraws, {ms:.3} ms; {sample:?}");
    assert!(cmds <= 1.0, "a tab switch sends {cmds} commands to Chromium (budget 1: focus the page); {sample:?}");
    assert!(hosts <= 2.0, "a tab switch makes {hosts} window calls (budget 2: find the window once, show the page); {sample:?}");
    assert!(redraws <= 2.0, "a tab switch redraws the UI {redraws} times (budget 2)");
    assert!(ms < 2.0, "a tab switch takes {ms:.2} ms of the main thread in the browser UI (budget 2 ms)");
}

#[test]
fn switching_spaces_is_cheap() {
    let (mut rt, replay) = ready_app();
    open(&mut rt, "127.0.0.1:47183/home.html");
    chord(&mut rt, Key::Right, CMD_ALT);
    open(&mut rt, "127.0.0.1:47183/next.html");
    let (cmds, hosts, redraws, ms, sample) = cost(&mut rt, &replay, 100, |rt, i| chord(rt, if i % 2 == 0 { Key::Left } else { Key::Right }, CMD_ALT));
    eprintln!("space switch: {cmds} commands, {hosts} host calls, {redraws} redraws, {ms:.3} ms; {sample:?}");
    assert_eq!(cmds, 1.0, "a space switch must send exactly one command, the page's focus (it sent {cmds}); {sample:?}");
    assert!(replay.borrow().sent.iter().rev().take(10).all(|c| matches!(c, lointain_engine::Command::FocusPage(_))), "a space switch gives its page the keys");
    assert!(hosts <= 2.0, "a space switch makes {hosts} window calls (budget 2); {sample:?}");
    assert!(redraws <= 3.0, "a space switch redraws the UI {redraws} times (budget 3: the sidebar slides)");
    assert!(ms < 2.0, "a space switch takes {ms:.2} ms of the main thread in the browser UI (budget 2 ms)");
}

#[test]
fn opening_a_new_tab_is_cheap() {
    let (mut rt, replay) = ready_app();
    open(&mut rt, "127.0.0.1:47183/home.html");
    let (cmds, hosts, redraws, ms, sample) = cost(&mut rt, &replay, 20, |rt, i| open(rt, &format!("127.0.0.1:47183/next.html?{i}")));
    eprintln!("new tab: {cmds} commands, {hosts} host calls, {redraws} redraws, {ms:.3} ms; {sample:?}");
    assert!(cmds <= 6.0, "opening a tab sends {cmds} commands to Chromium (budget 6); {sample:?}");
    assert!(hosts <= 6.0, "opening a tab makes {hosts} window calls (budget 6); {sample:?}");
    assert!(ms < 20.0, "opening a tab from the bar (⌘T, typing, Enter: ~30 frames) takes {ms:.2} ms of the main thread in the browser UI (budget 20 ms)");
}

/// The database is another thread's work: with its file locked by another program, so that no
/// write can end, opening pages and clearing them costs the browser UI what it always does, and
/// idle frames still do nothing. Everything lands once the lock is gone.
#[test]
fn history_on_disk_never_holds_up_the_browser_ui() {
    let (mut rt, replay) = ready_app();
    let dir = rt.state.dir.clone();
    std::fs::create_dir_all(&dir).unwrap();
    rt.update(|s, _| {
        s.use_history(HistoryStore::open(&dir));
        s.history_expiry = lointain::history_expiry::HistoryExpiry::start(Some(365));
    });
    let other = rusqlite::Connection::open(dir.join("history.db")).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let (_, _, _, ms, _) = cost(&mut rt, &replay, 20, |rt, i| {
        open(rt, &format!("127.0.0.1:47183/next.html?{i}"));
        if i == 9 {
            rt.update(|s, _| s.remove_history_urls(vec!["http://127.0.0.1:47183/next.html?3".into()]));
        }
    });
    eprintln!("new tab, history locked: {ms:.3} ms");
    assert!(ms < 20.0, "opening a tab with the history file locked takes {ms:.2} ms of the main thread (budget 20 ms, as without)");
    for _ in 0..100 {
        rt.frame(0.1);
    }
    let before = redraws();
    for _ in 0..240 {
        rt.frame(1.0 / 120.0);
    }
    assert_eq!(redraws() - before, 0, "240 idle frames redrew with history on disk");
    let written: i64 = other.query_row("SELECT count(*) FROM page", [], |r| r.get(0)).unwrap();
    assert_eq!(written, 0, "the lock held: nothing above waited for the file");
    other.execute_batch("COMMIT").unwrap();
    assert_eq!(rt.state.check_history(), Vec::<String>::new());
    assert_eq!(rt.state.history.len(), 19);
}

#[test]
fn scoped_bar_idles_with_zero_redraws_and_steps_cheaply() {
    let (mut rt, replay) = ready_app();
    open(&mut rt, "127.0.0.1:47183/home.html");

    // Open bar -> Right (SearchPicker) -> Enter (Google) -> type "rust" -> Esc (back to picker).
    key(&mut rt, Key::Command('t'), true);
    key(&mut rt, Key::Right, false);
    key(&mut rt, Key::Enter, false);
    for c in "rust".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Escape, false);
    for _ in 0..20 {
        rt.frame(1.0 / 60.0);
    }

    // Sitting idle with a scope chip open must ask for 0 redraws and send 0 commands/host calls.
    let (sent, host) = {
        let r = replay.borrow();
        (r.sent.len(), r.host.len())
    };
    let before = redraws();
    for _ in 0..120 {
        rt.frame(1.0 / 120.0);
    }
    let r = replay.borrow();
    assert_eq!(redraws() - before, 0, "120 idle frames with a scope open redrew {} times", redraws() - before);
    assert_eq!(r.sent.len(), sent, "120 idle frames with a scope open sent commands");
    assert_eq!(r.host.len(), host, "120 idle frames with a scope open made host calls");
}

#[test]
fn toast_expires_then_idles_with_zero_redraws_and_zero_host_calls() {
    let (mut rt, replay) = ready_app();
    open(&mut rt, "127.0.0.1:47183/home.html");

    rt.update(|s, _| s.notify_success("Link copied"));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.toast.active().is_some());

    // Advance virtual clock past 4s so the transient toast expires cleanly.
    for _ in 0..50 {
        rt.frame(0.1);
    }
    assert!(rt.state.toast.is_empty(), "transient toast must expire");

    let (sent, host) = {
        let r = replay.borrow();
        (r.sent.len(), r.host.len())
    };
    let before = redraws();
    for _ in 0..120 {
        rt.frame(1.0 / 120.0);
    }
    let r = replay.borrow();
    assert_eq!(redraws() - before, 0, "120 idle frames after toast expiry redrew {} times", redraws() - before);
    assert_eq!(r.sent.len(), sent, "120 idle frames after toast expiry sent commands");
    assert_eq!(r.host.len(), host, "120 idle frames after toast expiry made host calls");
}
