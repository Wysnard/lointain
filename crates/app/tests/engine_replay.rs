//! The Rune side of the engine seam, headless: the whole Lointain UI (its keymap, command bar,
//! poll loop and sidebar) driven by keys, with Chromium played back from a trace. No window
//! opens and no Chromium starts.

#[path = "engine_replay/agent_pages.rs"]
mod agent_pages;
#[path = "engine_replay/arguments_and_aftermath.rs"]
mod arguments_and_aftermath;
#[path = "engine_replay/core_flows.rs"]
mod core_flows;
#[path = "engine_replay/ext_mirror.rs"]
mod ext_mirror;
#[path = "engine_replay/held_pages.rs"]
mod held_pages;
#[path = "engine_replay/history_sweep.rs"]
mod history_sweep;
#[path = "engine_replay/incognito.rs"]
mod incognito;
#[path = "engine_replay/page_automation.rs"]
mod page_automation;
#[path = "engine_replay/prefs_notices_pdfs.rs"]
mod prefs_notices_pdfs;
#[path = "engine_replay/sidebar_moves.rs"]
mod sidebar_moves;
#[path = "engine_replay/space_jars.rs"]
mod space_jars;
#[path = "engine_replay/two_pages.rs"]
mod two_pages;
#[path = "engine_replay/ui_entry.rs"]
mod ui_entry;

use lointain_core::HeldPage;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use lointain::state::State;
use lointain_core::Browser;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_core::TabId;
use lointain_engine::seam::{Host, Replay, Step, World, read_trace};
use lointain_engine::{Command, Event, PopoverOver};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

/// Tab `n`'s page, as the engine names it.
fn tab_page(n: u64) -> lointain_engine::PageKey {
    lointain_core::TabId(n).into()
}

fn trace(name: &str) -> Vec<Step> {
    read_trace(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/traces").join(name)).unwrap()
}

/// A first run (default config, no session, default keys), as the live app starts, whose
/// engine is the given trace.
fn app(steps: Vec<Step>) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    app_with(steps, World::default(), |_| {})
}

/// [`app`] with the on-the-spot answers set (focus, the window's frame) and the state changed
/// before the first frame (a saved window place, an extension).
fn app_with(steps: Vec<Step>, world: World, tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(steps);
    replay.borrow_mut().world = world;
    // Each test its own folder (named after it), emptied first: nothing carries over.
    let name = std::thread::current().name().unwrap_or("replay").replace("::", "-");
    let dir = std::env::temp_dir().join(format!("lointain-engine-replay-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = State::with(dir, Config::default(), Theme::default_theme(), Browser::new_profile(), vec![], engine);
    s.set_keymap(Default::default());
    s.bar_inline = true; // the bar draws in the main window, as in headless snapshots
    tweak(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    (rt, replay)
}

/// A recorded trace with more commands the app must send at its end, which Chromium is not
/// asked to answer (they open a dialog or a window, or need an extension: app side only).
fn then_sent(name: &str, more: &[Command]) -> Vec<Step> {
    let mut steps = trace(name);
    steps.extend(more.iter().cloned().map(Step::Sent));
    steps
}

/// The checks every flow ends with: the app sent exactly the trace's commands, all of them.
/// (`LOINTAIN_REPLAY_SCRIPT=<dir>` writes what it sent, per test: see `seam::SharedReplay`.)
fn played_to_the_end(replay: &RefCell<Replay>, flow: &str) {
    let r = replay.borrow();
    assert!(r.mismatches.is_empty(), "{flow}: the app went off script: {:#?}\nsent: {:#?}", r.mismatches, r.sent);
    assert!(r.finished(), "{flow}: the trace was not played to its end; next expected: {:?}", r.expected());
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

/// The page in open-page.jsonl: a live https page, for the lock.
const TAB: u64 = 3;
const TITLE: &str = "The GNU Operating System and the Free Software Movement";
/// The fixed pages the other traces visit (crates/app/tests/pages, served by check-traces.sh).
const HOME: &str = "127.0.0.1:47183/home.html";
const NEXT: &str = "127.0.0.1:47183/next.html";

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

/// Click the element with this accessibility label, as a person would.
fn click_label(rt: &mut Runtime<State>, label: &str) {
    let r = rt.elements().into_iter().find(|e| e.label.as_deref() == Some(label) && !e.exiting).unwrap_or_else(|| panic!("nothing labelled {label:?} on screen")).rect;
    let (x, y) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

/// Opens the command bar, types, and picks the first row.
fn run_from_bar(rt: &mut Runtime<State>, words: &str) {
    key(rt, Key::Command('t'), true);
    for c in words.chars() {
        key(rt, Key::Text(c.to_string()), false);
    }
    key(rt, Key::Enter, false);
    settle(rt);
}

/// The open-page flow, then `events` delivered as Chromium (or the Mac) would send them.
fn after_open_page(more: &[Command], tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (mut rt, replay) = app_with(then_sent("open-page.jsonl", more), World::default(), tweak);
    open_from_bar(&mut rt, "www.gnu.org");
    (rt, replay)
}

fn deliver(rt: &mut Runtime<State>, replay: &RefCell<Replay>, e: Event) {
    replay.borrow_mut().deliver(e);
    settle(rt);
}

fn click_rect(rt: &mut Runtime<State>, r: [f32; 4]) {
    let (x, y) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

fn click_key(rt: &mut Runtime<State>, k: &str) {
    let r = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(k) && !e.exiting).unwrap_or_else(|| panic!("no element keyed {k:?}")).rect;
    click_rect(rt, r);
}

fn shortcut(rt: &mut Runtime<State>, replay: &RefCell<Replay>, id: &str) {
    deliver(rt, replay, Event::Shortcut(id.into()));
}

/// A restored session in the first space: these addresses as tabs 3, 4, ... (no page made
/// yet), the last one active.
fn session(urls: &[&str]) -> impl FnOnce(&mut State) {
    let urls: Vec<String> = urls.iter().map(|u| format!("http://{u}")).collect();
    move |s: &mut State| {
        let space = s.b.active_space;
        for u in &urls {
            s.b.new_tab(space, u).unwrap();
        }
    }
}

fn started(first_page: u64, url: &str) -> Vec<Step> {
    vec![Step::Got(Event::Ready), Step::Sent(Command::SetColorScheme(None)), Step::Sent(Command::CreateTab { tab: tab_page(first_page), url: format!("http://{url}"), jar: 0 })]
}

/// A move between Spaces of an open page: `before` is sent, then the move asks the page whether
/// it is busy (the first move's question, `jars.rs`) and the page says it is not, then `after`.
fn moved(steps: Vec<Step>, before: &[Command], tab: u64, after: &[Command]) -> Vec<Step> {
    let req = lointain::jars::MOVE_REQ_BASE + 1;
    let mut steps = with(steps, before);
    steps.push(Step::Sent(Command::AskBusy { tab: tab_page(tab), req }));
    steps.push(Step::Got(Event::Busy { tab: tab_page(tab), req, busy: false }));
    with(steps, after)
}

/// What closing `tab` sends when it has a page: its page waits, hidden, the `n`th to do so.
fn hold(tab: u64, n: u64) -> Command {
    Command::HoldTab { tab: tab_page(tab), hold: lointain_engine::PageKey::Held(HeldPage(n)), req: n }
}

/// The `n`th page kept behind Undo is let go.
fn let_go(n: u64) -> Command {
    Command::CloseTab(lointain_engine::PageKey::Held(HeldPage(n)))
}

/// Its answer: it holds nothing (`why` empty), or what it is busy with.
fn busy_with(n: u64, why: &str) -> Vec<Step> {
    let tab = lointain_engine::PageKey::Held(HeldPage(n));
    let reason = (!why.is_empty()).then(|| Step::Got(Event::BusyReason { tab, req: n, why: why.into() }));
    reason.into_iter().chain([Step::Got(Event::Busy { tab, req: n, busy: !why.is_empty() })]).collect()
}

fn with(mut steps: Vec<Step>, more: &[Command]) -> Vec<Step> {
    steps.extend(more.iter().cloned().map(Step::Sent));
    steps
}

/// A config folder for a test: the defaults, in a fresh temp folder.
fn config_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lointain-replay-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    lointain::files::ensure_defaults(&dir);
    dir
}

/// The app on a real config folder (for flows that read or write its files).
fn app_in(dir: &std::path::Path, steps: Vec<Step>) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(steps);
    let mut s = State::with(dir.to_path_buf(), Config::default(), Theme::default_theme(), Browser::new_profile(), vec![], engine);
    s.set_keymap(Default::default());
    s.bar_inline = true;
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    (rt, replay)
}

fn locked(rt: &Runtime<State>) -> bool {
    rt.elements().iter().any(|e| e.label.as_deref() == Some("Secure connection") && !e.exiting)
}

fn near(a: [f64; 4], b: [f64; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.6)
}

/// A restored space with two tabs, the first on screen (made at Ready), the second not made yet.
fn two_restored(s: &mut State) {
    let sp = s.b.active_space;
    for u in [HOME, NEXT] {
        let id = s.b.new_tab(sp, &format!("http://{u}")).unwrap();
        s.b.tab_mut(id).unwrap().loading = false;
    }
    let first = s.b.current().tabs[0];
    s.b.select_tab(first).unwrap();
}

const THIRD: &str = "127.0.0.1:47183/third.html";

fn rect_of(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).unwrap_or_else(|| panic!("no element keyed {key:?}")).rect
}

/// A point inside an element, as fractions of its width and height.
fn at(rt: &Runtime<State>, key: &str, fx: f32, fy: f32) -> (f32, f32) {
    let r = rect_of(rt, key);
    (r[0] + r[2] * fx, r[1] + r[3] * fy)
}

/// Presses on an element and moves far enough to lift it (a drag has begun when this returns).
fn lift(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = at(rt, key, 0.5, 0.5);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    for i in 1..=4 {
        rt.pointer_move(x + 3.0 * i as f32, y);
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.drag.is_some(), "moving 12 points from {key} lifts it");
}

/// Moves the lifted tab to a point (in a few steps, as a hand does) and lets go.
fn drop_at(rt: &mut Runtime<State>, (x, y): (f32, f32)) {
    let (sx, sy) = rt.pointer().unwrap();
    for i in 1..=4 {
        let t = i as f32 / 4.0;
        rt.pointer_move(sx + (x - sx) * t, sy + (y - sy) * t);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(x, y);
    settle(rt);
    assert!(rt.state.drag.is_none(), "letting go ends the drag");
}

/// Frames pass while the tab stays held (the pointer does not move).
fn settle_held(rt: &mut Runtime<State>) {
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
}

fn three_tabs() -> impl FnOnce(&mut State) {
    session(&[HOME, NEXT, THIRD])
}

/// ⇧⌘N as the keymap reads it.
fn private_key(rt: &mut Runtime<State>) {
    rt.key(KeyEvent { key: Key::Command('n'), mods: Mods { cmd: true, shift: true, ..Default::default() } });
    rt.frame(1.0 / 60.0);
}
