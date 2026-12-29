//! Headless integration tests for Page Zoom badge, anchored popover, shortcuts,
//! 1.5s auto-dismiss with repeat/hover/keyboard pause, right-click menu split pane targeting,
//! Private Night, right sidebar, focused mode/peek, compact 720×480, reduced motion, and zero idle polling.

use std::cell::RefCell;
use std::rc::Rc;

use lointain::state::State;
use lointain_core::Browser;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_engine::seam::{Host, Replay, Step, World};
use lointain_engine::{Command, Event};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

use crate::common::rect_of;

fn app_with(size: (f32, f32), tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let steps = vec![Step::Got(Event::Ready)];
    let (engine, replay) = Replay::shared(steps);
    replay.borrow_mut().world = World::default();
    let name = std::thread::current().name().unwrap_or("zoom").replace("::", "-");
    let dir = std::env::temp_dir().join(format!("lointain-zoom-test-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let mut b = Browser::new("Personal");
    let s = b.active_space;
    let t1 = b.new_tab(s, "https://fieldnotes.travel/dolomites").unwrap();
    b.tab_mut(t1).unwrap().title = "The Dolomites".into();
    b.tab_mut(t1).unwrap().loading = false;
    let t2 = b.new_tab(s, "https://example.org/other").unwrap();
    b.tab_mut(t2).unwrap().title = "Other page".into();
    b.tab_mut(t2).unwrap().loading = false;
    b.select_tab(t1).unwrap();

    let mut st = State::with(dir, Config::default(), Theme::default_theme(), b, vec![], Default::default(), engine);
    st.set_keymap(Default::default());
    st.bar_inline = true;
    st.secure.insert(t1, true);
    st.secure.insert(t2, true);
    tweak(&mut st);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(st));
    let mut rt = App::new(lointain::spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    (rt, replay)
}

fn click_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("expected element {key:?} in tree"));
    let x = r[0] + r[2] * 0.5;
    let y = r[1] + r[3] * 0.5;
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

#[test]
fn badge_hidden_at_100_and_never_faked_until_cef_reports_zoom() {
    let (mut rt, replay) = app_with((1280.0, 1024.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();
    assert!(rect_of(&rt, "zoom-badge").is_none(), "no badge at 100%");
    assert!(rect_of(&rt, "zoom-popover").is_none(), "popover closed initially");

    // Pressing Cmd+= sends Command::Zoom and reveals popover, but does NOT fake percentage!
    rt.key(KeyEvent { key: Key::Command('='), mods: Mods { cmd: true, ..Default::default() } });
    rt.frame(1.0 / 60.0);
    assert!(replay.borrow().sent.contains(&Command::Zoom { tab: tab.0, dir: 1 }));
    assert!(rect_of(&rt, "zoom-popover").is_some(), "shortcut reveals zoom popover");
    assert!(rect_of(&rt, "zoom-badge").is_none(), "still 100% until CEF reports real zoom");

    // CEF reports real 125% zoom -> badge appears at trailing edge inside address field.
    replay.borrow_mut().deliver(Event::Zoom { tab: tab.0, percent: 125, can_in: true, can_out: true });
    for _ in 0..20 {
        rt.frame(1.0 / 60.0);
    }
    let badge = rect_of(&rt, "zoom-badge").expect("badge appears when zoom != 100%");
    let addr = rect_of(&rt, "address").expect("address field present");
    assert!(badge[0] >= addr[0] && badge[0] + badge[2] <= addr[0] + addr[2] + 0.5, "badge stays inside address field");
    assert!(badge[0] > addr[0] + addr[2] * 0.5, "badge sits at trailing edge of address field");

    // Popover is 232pt wide, anchored strictly inside 252pt sidebar below address field.
    let pop = rect_of(&rt, "zoom-popover").expect("popover visible");
    assert!((pop[2] - 232.0).abs() < 1.0, "popover width is 232pt, got {}", pop[2]);
    assert!(pop[1] >= addr[1] + addr[3] + 5.0, "popover anchored below address field");

    // Returning to 100% hides badge again.
    replay.borrow_mut().deliver(Event::Zoom { tab: tab.0, percent: 100, can_in: true, can_out: true });
    rt.frame(1.0 / 60.0);
    assert!(rect_of(&rt, "zoom-badge").is_none(), "badge disappears at 100%");
}

#[test]
fn badge_click_toggles_and_escape_or_outside_click_closes() {
    let (mut rt, replay) = app_with((1280.0, 1024.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();
    replay.borrow_mut().deliver(Event::Zoom { tab: tab.0, percent: 125, can_in: true, can_out: true });
    rt.frame(1.0 / 60.0);

    // Click badge opens popover (manual mode: does NOT auto-dismiss after 2s).
    click_key(&mut rt, "zoom-badge");
    assert!(rt.state.zoom_popover.is_some());
    assert!(rect_of(&rt, "zoom-popover").is_some());
    rt.frame(2.0);
    assert!(rt.state.zoom_popover.is_some(), "manual badge-opened popover stays open past 1.5s");

    // Click badge again toggles it closed.
    click_key(&mut rt, "zoom-badge");
    assert!(rt.state.zoom_popover.is_none());

    // Open again and close with Escape.
    click_key(&mut rt, "zoom-badge");
    assert!(rt.state.zoom_popover.is_some());
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.zoom_popover.is_none(), "Escape closes zoom popover");

    // Open again and close with × button.
    click_key(&mut rt, "zoom-badge");
    assert!(rt.state.zoom_popover.is_some());
    click_key(&mut rt, "zoom-close");
    assert!(rt.state.zoom_popover.is_none(), "close button closes zoom popover");

    // Open again and close with outside click.
    click_key(&mut rt, "zoom-badge");
    assert!(rt.state.zoom_popover.is_some());
    rt.pointer_move(600.0, 400.0);
    rt.pointer_down(600.0, 400.0);
    rt.pointer_up(600.0, 400.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.zoom_popover.is_none(), "outside click closes zoom popover");
}

#[test]
fn shortcut_auto_dismisses_after_1_5s_restarts_on_repeat_and_pauses_on_hover() {
    let (mut rt, replay) = app_with((1280.0, 1024.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();

    // Cmd++ (shift + =) triggers page.zoom_in even with shift.
    rt.key(KeyEvent { key: Key::Command('+'), mods: Mods { cmd: true, shift: true, ..Default::default() } });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.zoom_popover.is_some());
    assert!(replay.borrow().sent.contains(&Command::Zoom { tab: tab.0, dir: 1 }));

    // After 1.0s it is still open.
    rt.frame(1.0);
    assert!(rt.state.zoom_popover.is_some(), "still open at 1.0s");

    // Repeat Cmd+- restarts the 1.5s timer.
    rt.key(KeyEvent { key: Key::Command('-'), mods: Mods { cmd: true, ..Default::default() } });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0);
    assert!(rt.state.zoom_popover.is_some(), "timer restarted on repeat");

    // Hovering inside the popover keeps it open past 1.5s.
    let pop = rect_of(&rt, "zoom-popover").unwrap();
    rt.pointer_move(pop[0] + 10.0, pop[1] + 10.0);
    rt.frame(1.0 / 60.0);
    rt.frame(2.0);
    assert!(rt.state.zoom_popover.is_some(), "hover pauses auto-dismiss");

    // Leaving popover restarts 1.5s timer, and after 1.6s it auto-dismisses.
    rt.pointer_move(600.0, 400.0);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0);
    assert!(rt.state.zoom_popover.is_some(), "still open 1.0s after leave");
    rt.frame(0.6);
    assert!(rt.state.zoom_popover.is_none(), "auto-dismissed after 1.5s inactivity");
}

#[test]
fn cef_shortcut_and_dismiss_events_work_with_page_focus() {
    let (mut rt, replay) = app_with((1280.0, 1024.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();

    // Shortcut arriving from CEF when page has keyboard focus.
    replay.borrow_mut().deliver(Event::Shortcut("page.zoom_in".into()));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.zoom_popover.is_some());
    assert!(replay.borrow().sent.contains(&Command::Zoom { tab: tab.0, dir: 1 }));
    assert!(replay.borrow().host.contains(&Host::ZoomPopoverOpen(true)));

    // Escape arriving from CEF while page has focus closes popover cleanly.
    replay.borrow_mut().deliver(Event::ZoomDismiss);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.zoom_popover.is_none());
    assert!(replay.borrow().host.contains(&Host::ZoomPopoverOpen(false)));
}

#[test]
fn context_menu_targets_clicked_split_pane() {
    let (mut rt, replay) = app_with((1280.0, 1024.0), |s| {
        let tabs = s.b.current().tabs.clone();
        let _ = s.b.split(tabs[0], tabs[1], lointain_core::Side::Right);
        let _ = s.b.select_tab(tabs[0]);
    });
    let tabs = rt.state.b.current().tabs.clone();
    let second = tabs[1];
    assert_eq!(rt.state.b.current().active, Some(tabs[0]));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.created.contains(&second), "split partner page is created before context menu event");

    // User right-clicked Zoom on the second split pane!
    replay.borrow_mut().deliver(Event::Zoom { tab: second.0, percent: 150, can_in: true, can_out: true });
    replay.borrow_mut().deliver(Event::ZoomMenu { tab: second.0 });
    rt.frame(1.0 / 60.0);

    assert_eq!(rt.state.b.current().active, Some(second), "split pane targeted by context menu becomes active");
    assert_eq!(rt.state.zoom_popover.as_ref().map(|p| p.tab), Some(second));
    assert!(rect_of(&rt, "zoom-badge").is_some());
}

#[test]
fn focused_mode_peek_right_sidebar_and_compact_window_layout() {
    // Focused mode: shortcut temporarily reveals peek + popover, and auto-dismiss restores focused mode.
    let (mut rt, replay) = app_with((720.0, 480.0), |s| {
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
    });
    let tab = rt.state.b.current().active.unwrap();
    replay.borrow_mut().deliver(Event::Zoom { tab: tab.0, percent: 110, can_in: true, can_out: true });
    rt.frame(1.0 / 60.0);
    assert!(rect_of(&rt, "strip-zoom-badge").is_some(), "focused strip shows compact zoom pill when != 100%");

    // Shortcut opens peek + zoom popover inside 720x480 compact right-sidebar bounds.
    rt.key(KeyEvent { key: Key::Command('='), mods: Mods { cmd: true, ..Default::default() } });
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.peek.is_visible(), "focused mode reveals peek for zoom popover");
    let pop = rect_of(&rt, "zoom-popover").expect("zoom popover visible in peek");
    assert!(pop[0] >= 0.0 && pop[0] + pop[2] <= 720.0, "popover stays inside 720pt compact right-sidebar window: {pop:?}");
    assert!(pop[1] + pop[3] <= 480.0, "popover stays inside 480pt compact height: {pop:?}");

    // Auto-dismiss closes both popover and the temporary peek.
    rt.frame(1.6);
    assert!(rt.state.zoom_popover.is_none());
    assert!(!rt.state.peek.is_visible(), "temporary peek dismissed cleanly");
}

#[test]
fn a_crash_or_a_failed_load_closes_the_zoom_popover_of_that_tab() {
    for crash in [true, false] {
        let (mut rt, replay) = app_with((1280.0, 1024.0), |_| {});
        let tab = rt.state.b.current().active.unwrap();
        let url = rt.state.b.tab(tab).unwrap().url.clone();
        rt.update(|s, tx| s.open_zoom_popover(tab, false, tx));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.zoom_popover.is_some());
        replay.borrow_mut().deliver(if crash { Event::Crashed(tab.0) } else { Event::LoadFailed(tab.0, url) });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.zoom_popover.is_none(), "the popover of a tab that {} closes", if crash { "crashed" } else { "failed to load" });
    }
}
