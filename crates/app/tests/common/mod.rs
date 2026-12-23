//! Harness helpers the UI flow files (`ui_flows/*.rs`) each carried as identical copies: element
//! lookups, key and pointer drivers, and the headless runtime. A file whose helper differs (other
//! frames, another panic message) keeps its own.

use std::time::{Duration, Instant};

use lointain::state::State;
use lointain_engine::Command;
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

pub fn rect_of(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect)
}

pub fn info_of(rt: &Runtime<State>, key: &str) -> Option<rune::ElementInfo> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

pub fn has_key(rt: &Runtime<State>, key: &str) -> bool {
    rt.elements().iter().any(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

pub fn texts_in(rt: &Runtime<State>, key: &str) -> Vec<String> {
    let all = rt.elements();
    let Some(box_el) = all.iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting) else { return vec![] };
    let [x, y, w, h] = box_el.rect;
    let inside = |r: [f32; 4]| r[0] >= x - 0.5 && r[1] >= y - 0.5 && r[0] + r[2] <= x + w + 0.5 && r[1] + r[3] <= y + h + 0.5;
    all.iter().filter(|e| !e.exiting && inside(e.rect)).filter_map(|e| e.text.clone()).collect()
}

pub fn all_texts(rt: &Runtime<State>) -> Vec<String> {
    rt.elements()
        .iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.text.clone())
        .collect()
}

pub fn press(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
}

pub fn press_key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
}

pub fn send_key(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1.0 / 60.0);
}

pub fn type_text(rt: &mut Runtime<State>, s: &str) {
    for c in s.chars() {
        press(rt, Key::Text(c.to_string()));
    }
}

pub fn click_point(rt: &mut Runtime<State>, x: f32, y: f32) {
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

pub fn right_click_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("missing element {key:?}"));
    let x = r[0] + r[2] * 0.5;
    let y = r[1] + r[3] * 0.5;
    rt.pointer_move(x, y);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

pub fn main_runtime(setup: impl FnOnce(&mut State), size: (f32, f32)) -> Runtime<State> {
    let mut s = State::demo();
    s.bar_inline = true;
    setup(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    rt
}

pub fn runtime_for(s: State, size: (f32, f32)) -> Runtime<State> {
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    rt
}

pub fn redraws() -> u64 {
    lointain::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws))
}

pub fn wait_for(timeout: Duration, mut f: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

/// What closing `tab` sends when it has a page: its page waits behind Undo, the `n`th to do so.
pub fn hold(tab: u64, n: u64) -> Command {
    Command::HoldTab { tab, hold: lointain_engine::HELD_BASE + n, req: n }
}

/// The `n`th page kept behind Undo is let go.
pub fn let_go(n: u64) -> Command {
    Command::CloseTab(lointain_engine::HELD_BASE + n)
}
