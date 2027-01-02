//! The headless perf gate (run by the pre-commit hook): the browser UI shares the main thread
//! with Chromium's browser work and with every trackpad event on its way to the page, so any
//! work it does while a person scrolls or watches a video is a frame the page may drop. These
//! tests hold the frame loop to "no work unless something changed":
//! - an idle frame sends nothing to Chromium or AppKit and asks for no redraw;
//! - a page repeating the same news (title, loading state) costs no redraw;
//! - a switch of tab or space, or a new tab, sends and redraws no more than it needs.
//! They count work and never time it: a time limit fails on a busy Mac, whatever the change.
//! The live side (real Chromium, frame gaps while scrolling) is scripts/perf-audit.sh.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use lointain::history_store::HistoryStore;
use lointain::settings::{Feedback, FeedbackField};
use lointain::state::State;
use lointain_core::Browser;
use lointain_core::cli::{IpcRequest, WaitSpec};
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_engine::tab_page;
use lointain_engine::seam::{Replay, Step, World, read_trace};
use lointain_engine::Event;
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

fn app(steps: Vec<Step>) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(steps);
    replay.borrow_mut().world = World::default();
    let name = std::thread::current().name().unwrap_or("perf").replace("::", "-");
    let dir = std::env::temp_dir().join(format!("lointain-perf-gate-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = State::with(dir, Config::default(), Theme::default_theme(), Browser::new_profile(), vec![], engine);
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
            rt.state.sidebar = !rt.state.sidebar;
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
    rt.update(|_, tx| tx.animated());
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    let sent = replay.borrow().sent.len();
    let before = redraws();
    for _ in 0..240 {
        if planted() {
            rt.state.sidebar = !rt.state.sidebar;
        }
        rt.frame(1.0 / 120.0);
    }
    let drawn = redraws() - before;
    assert!((1..=3).contains(&drawn), "two seconds of a running agent asked for {drawn} redraws");
    assert_eq!(replay.borrow().sent.len(), sent, "and sent nothing to Chromium");
}

/// Past the longest wake asked for, how many of two seconds' frames have one due. A fixed delay
/// asked from `poll` with a plain `wake_after` has one due on every frame by then.
fn due(rt: &mut Runtime<State>) -> usize {
    for _ in 0..900 {
        rt.frame(1.0 / 120.0);
    }
    (0..240)
        .filter(|_| {
            rt.frame(1.0 / 120.0);
            rt.wake_deadline().is_some_and(|at| at - rt.clock() < 1.0 / 120.0)
        })
        .count()
}

/// A task handed to the agent asks for its next wake from `poll`, which runs every frame. One wake
/// stays pending: were one added per frame, they would come due on every frame and never stop.
#[test]
fn an_agents_task_wakes_the_app_only_when_something_is_due() {
    let (mut rt, _) = page_open();
    // Part way through a second, as a real task starts: its clock then changes off the frame clock's.
    let at = rt.clock() + 0.25;
    let fid = lointain::agent_task::ask(&mut rt.state, "Find the last ferry to Morrowmere", at).expect("a task");
    rt.update(|_, tx| tx.animated());
    let working = due(&mut rt);
    // Two seconds: up to two wakes around each change of the run's clock.
    assert!(working <= 6, "a working agent had a wake due on {working} of 240 frames");
    lointain::agent_task::tell(&mut rt.state, fid, lointain::agent_proc::Msg::Over(Ok("At 17:45.".into())));
    let answered = due(&mut rt);
    assert!(answered <= 1, "after the answer {answered} of 240 frames had a wake due");
}

/// The note under a saved setting is looked at again until it goes.
#[test]
fn a_settings_note_wakes_the_app_only_when_something_is_due() {
    let (mut rt, _) = page_open();
    let at = std::time::Instant::now() + std::time::Duration::from_secs(3600);
    rt.state.settings.feedback = Some(Feedback { field: FeedbackField::SearchUrl, msg: "Saved".into(), is_err: false, at });
    let due = due(&mut rt);
    assert!(due <= 1, "{due} of 240 frames had a wake due");
}

/// A command (an agent's, or the CLI's) waiting on a page is stepped from `poll`.
#[test]
fn a_command_waiting_on_a_page_wakes_the_app_only_when_something_is_due() {
    let (mut rt, _) = page_open();
    let tab = rt.state.b.current().active.map(|t| t.0);
    let spec = WaitSpec::Selector { selector: "#never".into() };
    let mut reply = None;
    rt.update(|s, tx| reply = Some(lointain::ipc::answer_later(s, tx, IpcRequest::Wait { tab, spec, timeout_ms: 600_000 }).0));
    let due = due(&mut rt);
    assert!(due <= 1, "{due} of 240 frames had a wake due");
    assert!(reply.expect("sent").try_recv().is_err(), "and it was still waiting");
}

/// A press that gave the card the keys is watched until it is let go.
#[test]
fn a_press_held_on_the_agents_card_wakes_the_app_only_when_something_is_due() {
    let (mut rt, replay) = page_open();
    let at = rt.clock();
    lointain::agent_task::ask(&mut rt.state, "Find the last ferry to Morrowmere", at).expect("a task");
    rt.update(|s, tx| lointain::agent_pill::open(s, tx));
    for _ in 0..60 {
        rt.frame(1.0 / 120.0);
    }
    replay.borrow_mut().world.button_held = true;
    rt.update(|s, tx| {
        lointain::agent_pill::on_focus(s, false, tx);
        lointain::agent_pill::on_focus(s, true, tx);
    });
    let due = due(&mut rt);
    // The task's clock runs beside it, as in the working agent above.
    assert!(due <= 6, "{due} of 240 frames had a wake due");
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
    rt.state.pages.attach_live(other, rt.state.b.tab_jar(other));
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
            rt.state.sidebar = !rt.state.sidebar;
        }
        if i % 20 == 0 {
            replay.borrow_mut().deliver(Event::PageFocused(first.into()));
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
        replay.borrow_mut().deliver(Event::Title(tab_page(tab), title.clone()));
        replay.borrow_mut().deliver(loading.clone());
        rt.frame(1.0 / 120.0);
    }
    assert_eq!(redraws() - before, 0, "the same title and loading state, again, redrew the browser UI");
    assert!(!rt.state.dirty, "the same news again marked the session for saving");
    // A real change still shows: the gate does not pass by ignoring news.
    replay.borrow_mut().deliver(Event::Title(tab_page(tab), "A new title".into()));
    rt.frame(1.0 / 120.0);
    assert_eq!(redraws() - before, 1, "a new title must redraw once");
    assert_eq!(rt.state.b.tab(lointain_core::TabId(tab)).unwrap().title, "A new title");
}

/// The repeated-title shortcut must not cost history its titles: a new address whose page has
/// the same title as the last one is still saved with that title.
#[test]
fn a_new_address_with_the_same_title_keeps_its_title_in_history() {
    let (mut rt, replay) = page_open();
    let tab = rt.state.b.current().active.expect("a tab is open").0;
    let title = rt.state.b.tab(lointain_core::TabId(tab)).unwrap().title.clone();
    let url = "http://127.0.0.1:47183/home.html#same-title";
    replay.borrow_mut().deliver(Event::Url(tab_page(tab), url.into()));
    replay.borrow_mut().deliver(Event::Title(tab_page(tab), title.clone()));
    rt.frame(1.0 / 120.0);
    let h = rt.state.history.iter().find(|h| h.url == url).expect("the new address is in history");
    assert_eq!(h.title, title, "the new address was saved without its title");
}

// ---- switching: tabs, spaces, a new tab -------------------------------------------------------
//
// What each switch asks of the main thread: the commands it sends to Chromium, the window and
// setting calls (`Host`), and the redraws. Chromium's answers are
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

/// (commands, host calls, redraws) per switch, over `n` switches made by `switch`, and the first few.
fn cost(rt: &mut Runtime<State>, replay: &Rc<RefCell<Replay>>, n: usize, mut switch: impl FnMut(&mut Runtime<State>, usize)) -> (f64, f64, f64, Vec<String>) {
    let (sent0, host0) = {
        let r = replay.borrow();
        (r.sent.len(), r.host.len())
    };
    let red0 = redraws();
    for i in 0..n {
        switch(rt, i);
        rt.frame(1.0 / 120.0);
    }
    let r = replay.borrow();
    let sample: Vec<String> = r.sent[sent0..].iter().take(6).map(|c| format!("{c:?}")).chain(r.host[host0..].iter().take(6).map(|h| format!("{h:?}"))).collect();
    let n = n as f64;
    ((r.sent.len() - sent0) as f64 / n, (r.host.len() - host0) as f64 / n, (redraws() - red0) as f64 / n, sample)
}

const CTRL_CMD: Mods = Mods { cmd: true, alt: false, ctrl: true, shift: false, logo: false };

#[test]
fn switching_tabs_is_cheap() {
    let (mut rt, replay) = ready_app();
    open(&mut rt, "127.0.0.1:47183/home.html");
    open(&mut rt, "127.0.0.1:47183/next.html");
    let (cmds, hosts, redraws, sample) = cost(&mut rt, &replay, 100, |rt, i| key(rt, Key::Command(if i % 2 == 0 { '1' } else { '2' }), true));
    eprintln!("tab switch: {cmds} commands, {hosts} host calls, {redraws} redraws; {sample:?}");
    assert!(cmds <= 1.0, "a tab switch sends {cmds} commands to Chromium (budget 1: focus the page); {sample:?}");
    assert!(hosts <= 2.0, "a tab switch makes {hosts} window calls (budget 2: find the window once, show the page); {sample:?}");
    assert!(redraws <= 2.0, "a tab switch redraws the UI {redraws} times (budget 2)");
}

#[test]
fn switching_spaces_is_cheap() {
    let (mut rt, replay) = ready_app();
    open(&mut rt, "127.0.0.1:47183/home.html");
    chord(&mut rt, Key::Right, CTRL_CMD);
    open(&mut rt, "127.0.0.1:47183/next.html");
    let (cmds, hosts, redraws, sample) = cost(&mut rt, &replay, 100, |rt, i| chord(rt, if i % 2 == 0 { Key::Left } else { Key::Right }, CTRL_CMD));
    eprintln!("space switch: {cmds} commands, {hosts} host calls, {redraws} redraws; {sample:?}");
    assert_eq!(cmds, 1.0, "a space switch must send exactly one command, the page's focus (it sent {cmds}); {sample:?}");
    assert!(replay.borrow().sent.iter().rev().take(10).all(|c| matches!(c, lointain_engine::Command::FocusPage(_))), "a space switch gives its page the keys");
    assert!(hosts <= 2.0, "a space switch makes {hosts} window calls (budget 2); {sample:?}");
    assert!(redraws <= 3.0, "a space switch redraws the UI {redraws} times (budget 3: the sidebar slides)");
}

#[test]
fn opening_a_new_tab_is_cheap() {
    let (mut rt, replay) = ready_app();
    open(&mut rt, "127.0.0.1:47183/home.html");
    let (cmds, hosts, redraws, sample) = cost(&mut rt, &replay, 20, |rt, i| open(rt, &format!("127.0.0.1:47183/next.html?{i}")));
    eprintln!("new tab: {cmds} commands, {hosts} host calls, {redraws} redraws; {sample:?}");
    assert!(cmds <= 6.0, "opening a tab sends {cmds} commands to Chromium (budget 6); {sample:?}");
    assert!(hosts <= 6.0, "opening a tab makes {hosts} window calls (budget 6); {sample:?}");
    assert!(redraws <= 4.0, "opening a tab redraws the UI {redraws} times (budget 4); {sample:?}");
}

/// The database is another thread's work: with its file locked by another program, so that no
/// write can end, pages still open and clear, and idle frames still do nothing. Everything lands
/// once the lock is gone.
#[test]
fn history_on_disk_never_holds_up_the_browser_ui() {
    let (mut rt, replay) = ready_app();
    let dir = rt.state.dir.clone();
    std::fs::create_dir_all(&dir).unwrap();
    let store = HistoryStore::open(&dir);
    // No write gives up on the lock below, however long the work under it takes on a busy Mac.
    store.wait_for_lock(Duration::from_secs(600));
    rt.update(|s, _| {
        s.use_history(store);
        s.history_expiry = lointain::history_expiry::HistoryExpiry::start(Some(365));
    });
    let other = rusqlite::Connection::open(dir.join("history.db")).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    // The lock is held until the work says it is done. A UI that waited for the file would never
    // say so: after a minute the lock goes anyway, and the test fails.
    let (done, finished) = std::sync::mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        let waited = finished.recv_timeout(Duration::from_secs(60)).is_err();
        let written: i64 = other.query_row("SELECT count(*) FROM page", [], |r| r.get(0)).unwrap();
        other.execute_batch("COMMIT").unwrap();
        (waited, written)
    });
    cost(&mut rt, &replay, 20, |rt, i| {
        open(rt, &format!("127.0.0.1:47183/next.html?{i}"));
        if i == 9 {
            rt.update(|s, _| s.remove_history_urls(vec!["http://127.0.0.1:47183/next.html?3".into()]));
        }
    });
    for _ in 0..100 {
        rt.frame(0.1);
    }
    let before = redraws();
    for _ in 0..240 {
        rt.frame(1.0 / 120.0);
    }
    assert_eq!(redraws() - before, 0, "240 idle frames redrew with history on disk");
    let _ = done.send(());
    let (waited, written) = holder.join().unwrap();
    assert!(!waited, "the browser UI waited for a locked history file");
    assert_eq!(written, 0, "the lock held while all of the above ran");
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

/// A settled (answered) agent pill at rest asks for 0 redraws and sends 0 Chromium/host calls.
#[test]
fn an_idle_settled_agent_pill_does_no_work() {
    let (mut rt, replay) = page_open();
    let sp = rt.state.b.active_space;
    let fid = rt.state.b.create_agent_folder(sp, "Hut availability", "claude").expect("a folder");
    rt.state.runs.start(fid, &[7; 32]);
    rt.state.end_run(fid);
    lointain::agent_pill::ended(&mut rt.state, fid);
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert!(lointain::agent_pill::card_open(&rt.state), "settled ending shows on its card");

    let (sent, host) = {
        let r = replay.borrow();
        (r.sent.len(), r.host.len())
    };
    let before = redraws();
    for _ in 0..120 {
        if planted() {
            rt.state.sidebar = !rt.state.sidebar;
        }
        rt.frame(1.0 / 120.0);
    }
    let r = replay.borrow();
    assert_eq!(redraws() - before, 0, "120 idle frames with a settled agent pill asked for {} redraws", redraws() - before);
    assert_eq!(r.sent.len(), sent, "120 idle frames with a settled agent pill sent commands");
    assert_eq!(r.host.len(), host, "120 idle frames with a settled agent pill made host calls");
}

/// The light over a working agent's words moves by itself: it rebuilds and redraws nothing else.
#[test]
fn a_working_pills_light_asks_for_no_redraw() {
    let mut s = State::demo();
    let sp = s.b.active_space;
    let fid = s.b.create_agent_folder(sp, "Hut availability", "claude").expect("a folder");
    s.runs.start(fid, &[7; 32]);
    s.pills.begin(sp, fid);
    s.bar_inline = false;
    s.slot = Some([240.0, 8.0, 1072.0, 844.0]);
    thread_local!(static VIEWS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
    fn view(s: &State, cx: &mut rune::Cx<State>) -> rune::El {
        VIEWS.set(VIEWS.get() + 1);
        lointain::agent_pill::overlay_view(s, cx)
    }
    let mut rt = Runtime::new(s, view, (700.0, 480.0), Env::new(true, 1.0));
    rt.set_system_reduced_motion(false);
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let light = |rt: &Runtime<State>| rt.elements().into_iter().find(|e| e.key.as_deref() == Some("agent-shine")).expect("it shines").rect[0];
    let (before, was) = (VIEWS.get(), light(&rt));
    for _ in 0..60 {
        rt.frame(1.0 / 120.0);
    }
    assert!((light(&rt) - was).abs() > 5.0, "the light moved");
    assert_eq!(VIEWS.get() - before, 0, "and its pill was not built again");
}

/// Unrelated redraws must hit the agent pill's `rune::memo` caches (0 view rebuilds), and
/// same-second polls must hit `agent_rows`'s fingerprint cache (0 status/clock reformats).
/// Planted regression: `LOINTAIN_PERF_GATE_PLANT=pill-memo` busts the memo keys and fails this test.
#[test]
fn agent_pill_memo_and_poll_skip_unchanged_work() {
    // 1. Both closed pill and open card view memos survive 100 unrelated redraws with 0 rebuilds.
    for open_card in [false, true] {
        let mut s = State::demo();
        let sp = s.b.active_space;
        let fid = s.b.create_agent_folder(sp, "Hut availability", "claude").expect("a folder");
        s.runs.start(fid, &[7; 32]);
        s.pills.begin(sp, fid);
        s.bar_inline = false;
        s.slot = Some([240.0, 8.0, 1072.0, 844.0]);
        let mut rt = Runtime::new(s, lointain::agent_pill::overlay_view, (700.0, 480.0), Env::new(true, 1.0));
        rt.set_paint_keep_copies(true);
        rt.frame(0.0);
        if open_card {
            rt.update(|s, tx| lointain::agent_pill::open(s, tx));
        }
        for _ in 0..24 {
            rt.update(|s, tx| {
                let clock = tx.clock();
                lointain::agent_pill::poll(s, clock, tx);
                tx.live_only();
            });
            rt.frame(1.0 / 60.0);
        }
        rt.update(|_, tx| tx.instant());
        rt.frame(1.0 / 60.0);
        rt.update(|_, tx| tx.instant());
        rt.frame(1.0 / 60.0);
        let builds_before = lointain::agent_pill::view_builds();
        for _ in 0..100 {
            rt.update(|_, tx| tx.instant());
            rt.frame(1.0 / 60.0);
        }
        let builds = lointain::agent_pill::view_builds() - builds_before;
        // Strict/warn memo verification intentionally rebuilds every memo on every frame to diff it.
        let verifying_memo = std::env::var("RUNE_VERIFY_MEMO")
            .ok()
            .is_some_and(|v| !v.is_empty() && !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false"));
        if !verifying_memo {
            assert_eq!(builds, 0, "open_card={open_card}: 100 unrelated redraws rebuilt the agent pill {builds} times");
        }
    }

    // 2. Polling a running agent 100 frames within the same second reformats 0 times after frame 1.
    let mut s = State::demo();
    let sp = s.b.active_space;
    let fid = s.b.create_agent_folder(sp, "Hut availability", "claude").expect("a folder");
    s.runs.start(fid, &[7; 32]);
    s.pills.begin(sp, fid);
    let mut rt = Runtime::new(s, lointain::agent_pill::overlay_view, (700.0, 480.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.update(|s, tx| {
        lointain::agent_rows::poll(s, 1.0, tx);
        lointain::agent_pill::poll(s, 1.0, tx);
        tx.live_only();
    });
    let formats_before = lointain::agent_rows::poll_formats();
    rt.update(|s, tx| {
        for i in 1..=100 {
            let clock = 1.0 + (i as f64) * 0.005; // stays within [1.0s, 1.5s]
            lointain::agent_rows::poll(s, clock, tx);
            lointain::agent_pill::poll(s, clock, tx);
        }
        tx.live_only();
    });
    let formats = lointain::agent_rows::poll_formats() - formats_before;
    assert_eq!(formats, 0, "100 same-second polls reformatted the running agent {formats} times");
}
