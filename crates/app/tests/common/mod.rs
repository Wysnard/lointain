//! Harness helpers the UI flow files (`ui_flows/*.rs`) each carried as identical copies: element
//! lookups, key and pointer drivers, and the headless runtime. A file whose helper differs (other
//! frames, another panic message) keeps its own.

use lointain_core::HeldPage;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use lointain::state::State;
use lointain::{INITIAL, SCENES, spec};
use lointain_core::config::Config;
use lointain_engine::seam::Replay;
use lointain_engine::{Command, Event};
use rune::{App, ElementInfo, Env, Key, KeyEvent, Mods, Runtime, Tx};

/// The smallest window, and an everyday one.
pub const COMPACT: (f32, f32) = (720.0, 480.0);
pub const STANDARD: (f32, f32) = (1320.0, 860.0);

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

/// Like [`texts_in`], but panics when `key` is missing so a test cannot pass on a silent `vec![]`.
#[allow(dead_code)]
pub fn texts_in_present(rt: &Runtime<State>, key: &str) -> Vec<String> {
    let all = rt.elements();
    let box_el = all
        .iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .unwrap_or_else(|| panic!("expected container element {key:?} to be present"));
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

/// Moves the clock on by a delta, so that the next click is no second half of a double click.
pub fn a_while_later(rt: &mut Runtime<State>) {
    rt.frame(2.0);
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

/// What closing `tab` sends when it has a page: its page waits, hidden, the `n`th to do so.
pub fn hold(tab: u64, n: u64) -> Command {
    Command::HoldTab { tab: tab_page(tab), hold: lointain_engine::PageKey::Held(HeldPage(n)), req: n }
}

pub fn cmd(c: char) -> KeyEvent {
    KeyEvent {
        key: Key::Command(c),
        mods: Mods { cmd: true, ..Mods::default() },
    }
}

pub fn cmd_shift(c: char) -> KeyEvent {
    KeyEvent {
        key: Key::Command(c),
        mods: Mods { cmd: true, shift: true, ..Mods::default() },
    }
}

/// What must hold after any input: all browser model invariants (`s.b.check()`), active Space and
/// tab integrity, sound splits, and at most one modal overlay open.
pub fn assert_state_invariants(s: &State, ctx: &str) {
    let errs = s.b.check();
    assert!(errs.is_empty(), "{ctx}: Browser::check() failed: {errs:?}");
    assert!(s.b.space(s.b.active_space).is_some(), "{ctx}: active_space missing");
    for sp in &s.b.spaces {
        if let Some(a) = sp.active {
            assert!(s.b.tab(a).is_some(), "{ctx}: space {:?} active tab {:?} missing", sp.id, a);
            assert!(sp.contains(a), "{ctx}: space {:?} active tab {:?} not in space", sp.id, a);
        }
        for pair in &sp.splits {
            assert_ne!(pair.a, pair.b, "{ctx}: degenerate split pair {:?}", pair);
            assert!(sp.contains(pair.a) && sp.contains(pair.b), "{ctx}: split outside space");
            assert!(s.b.tab(pair.a).is_some() && s.b.tab(pair.b).is_some(), "{ctx}: split missing tab");
        }
    }
    let bar_users = [
        ("bar", s.bar.open),
        ("confirm", s.confirm.is_some()),
        ("switcher", s.switcher.is_visible()),
        ("tab_menu", s.tab_menu.is_some()),
        ("page_menu", s.page_menu.is_some()),
    ];
    let active: Vec<&str> = bar_users.iter().filter(|(_, on)| *on).map(|(n, _)| *n).collect();
    assert!(active.len() <= 1, "{ctx}: overlapping bar-overlay modals: {active:?}");
    assert!(
        s.downloads_drawer.open || s.downloads_drawer.dragging_id.is_none(),
        "{ctx}: downloads drawer dragging while drawer is closed"
    );
}

/// Deletes its folder when dropped.
pub struct TempDirGuard(pub PathBuf);

impl TempDirGuard {
    pub fn new(tag: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("lointain-test-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A first-run state on an empty replay, as when Chromium is ready, in a folder of its own.
pub fn replay_state() -> (State, Rc<RefCell<Replay>>, TempDirGuard) {
    let (engine, replay) = Replay::shared(vec![]);
    let tag = std::thread::current().name().unwrap_or("test").replace("::", "-");
    let guard = TempDirGuard::new(&format!("break-{tag}"));
    let mut s = State::with(
        guard.0.clone(),
        Config::default(),
        lointain_core::theme::Theme::default_theme(),
        lointain_core::Browser::new_profile(),
        vec![],
        engine,
    );
    s.set_keymap(Default::default());
    s.bar_inline = true;
    // Simulate Chromium finished booting so page creation & jar commands fire normally.
    let mut tx = Tx::default();
    s.on_engine(Event::Ready, &mut tx);
    (s, replay, guard)
}

/// The demo state with `scene_names` set up in order, then `tweak`, two frames in.
pub fn run_scenes(scene_names: &[&str], size: (f32, f32), tweak: impl FnOnce(&mut State)) -> Runtime<State> {
    let mut s = State::demo();
    for scene_name in scene_names {
        let (_, setup) = SCENES
            .iter()
            .find(|(n, _)| *n == *scene_name)
            .unwrap_or_else(|| panic!("unknown scene {scene_name}"));
        setup(&mut s);
    }
    tweak(&mut s);
    INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.set_system_reduced_motion(true);
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    rt
}

pub fn run_scene(scene_name: &str, size: (f32, f32), tweak: impl FnOnce(&mut State)) -> Runtime<State> {
    run_scenes(&[scene_name], size, tweak)
}

/// A scene after a second of frames, so what moves has come to rest.
pub fn settled_scene(name: &str, size: (f32, f32)) -> Runtime<State> {
    let mut s = State::demo();
    let (_, setup) = SCENES.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("unknown scene {name}"));
    setup(&mut s);
    INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.set_system_reduced_motion(true);
    let mut t = 0.0;
    for _ in 0..30 {
        rt.frame(t);
        t += 1.0 / 30.0;
    }
    rt
}

pub fn maybe_el<'a>(els: &'a [ElementInfo], key: &str) -> Option<&'a ElementInfo> {
    els.iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

pub fn find_el<'a>(els: &'a [ElementInfo], key: &str) -> &'a ElementInfo {
    maybe_el(els, key).unwrap_or_else(|| panic!("missing element key '{key}'"))
}

pub fn rects_overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    let eps = 0.5;
    a[0] + eps < b[0] + b[2]
        && b[0] + eps < a[0] + a[2]
        && a[1] + eps < b[1] + b[3]
        && b[1] + eps < a[1] + a[3]
}

pub fn assert_inside_x(label: &str, outer: [f32; 4], inner: [f32; 4]) {
    assert!(
        inner[0] >= outer[0] - 0.5 && inner[0] + inner[2] <= outer[0] + outer[2] + 0.5,
        "{label}: rect {:?} overflows outer horizontal bounds {:?}",
        inner,
        outer
    );
}

pub fn assert_inside(label: &str, outer: [f32; 4], inner: [f32; 4]) {
    assert_inside_x(label, outer, inner);
    assert!(
        inner[1] >= outer[1] - 0.5 && inner[1] + inner[3] <= outer[1] + outer[3] + 0.5,
        "{label}: rect {:?} overflows outer vertical bounds {:?}",
        inner,
        outer
    );
}

// Drivers that advance a virtual clock `t` by per-frame deltas (`rt.frame(dt)` takes dt, not
// cumulative time).

pub fn click_key_at(rt: &mut Runtime<State>, key: &str, t: &mut f64) {
    rt.click(key);
    let dt = 1.0 / 60.0;
    *t += dt;
    rt.frame(dt);
    *t += dt;
    rt.frame(dt);
}

pub fn press_key_at(rt: &mut Runtime<State>, key: Key, t: &mut f64) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    let dt = 1.0 / 60.0;
    *t += dt;
    rt.frame(dt);
    *t += dt;
    rt.frame(dt);
}

pub fn type_text_at(rt: &mut Runtime<State>, s: &str, t: &mut f64) {
    let dt = 1.0 / 60.0;
    for ch in s.chars() {
        rt.key(KeyEvent { key: Key::Text(ch.to_string()), mods: Mods::default() });
        *t += dt;
        rt.frame(dt);
    }
}

/// Shared Chromium page context menu payload for overlay and surface coordination tests.
#[allow(dead_code)]
pub fn page_menu_at(req: u64, tab: u64) -> lointain_engine::PageContextMenu {
    lointain_engine::PageContextMenu {
        req,
        tab: tab_page(tab),
        pos: [300.0, 200.0],
        page_x: 300,
        page_y: 200,
        private: false,
        can_back: true,
        can_forward: false,
        is_loading: false,
        zoom_percent: 125,
        zoom_can_in: true,
        zoom_can_out: true,
        page_url: "https://example.com".into(),
        link_url: String::new(),
        source_url: String::new(),
        selection_text: String::new(),
        is_editable: false,
        has_image: false,
        media_type: 0,
        native_items: vec![],
    }
}

/// Shared Back/Forward history payload for navigation history popover tests.
#[allow(dead_code)]
pub fn nav_entries() -> Vec<lointain_engine::NavHistoryEntry> {
    vec![
        lointain_engine::NavHistoryEntry { id: 1, url: "https://prev.example/".into(), title: "Previous Page".into() },
        lointain_engine::NavHistoryEntry { id: 2, url: "https://current.example/".into(), title: "Current Page".into() },
    ]
}

/// Tab `n`'s page, as the engine names it.
#[allow(dead_code)] // each test target uses its own part of this module
pub fn tab_page(n: u64) -> lointain_engine::PageKey {
    lointain_core::TabId(n).into()
}
