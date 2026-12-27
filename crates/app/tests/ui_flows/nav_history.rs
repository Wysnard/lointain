//! Headless integration tests for hover-driven Back/Forward tab history popover:
//! 350ms open delay, 140ms arrow switch, 190ms leave grace, cancel hide on list entry,
//! ordinary click immediate 1-page navigation with no stray menu, disabled/drag suppression,
//! true per-tab Chromium stack (nearest first, no global history), direct jump preserving stack,
//! private isolation, stale guards, keyboard ArrowDown/Up/Enter/Escape & a11y, and zero idle polling.

use std::cell::RefCell;
use std::rc::Rc;

use lointain::nav_history::NavDirection;
use lointain::state::{Nav, State};
use lointain_core::Browser;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_engine::seam::{Host, Replay, Step, World};
use lointain_engine::{Command, Event, NavHistoryEntry};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

use crate::common::rect_of;

fn sample_stack() -> Vec<NavHistoryEntry> {
    vec![
        NavHistoryEntry { id: 10, url: "https://notes.local/itinerary".into(), title: "South Tyrol itinerary".into() },
        NavHistoryEntry { id: 20, url: "https://suedtirolmobil.info/route".into(), title: "Bolzano to Ortisei".into() },
        NavHistoryEntry { id: 30, url: "https://en.wikipedia.org/wiki/Val_Gardena".into(), title: "Val Gardena".into() },
        NavHistoryEntry { id: 40, url: "https://fieldnotes.travel/dolomites".into(), title: "The Dolomites".into() },
        NavHistoryEntry { id: 50, url: "https://valgardena.it/seceda".into(), title: "Seceda ridge trail".into() },
        NavHistoryEntry { id: 60, url: "https://seceda.it/timetable".into(), title: "Cable car timetable".into() },
    ]
}

fn app_with(size: (f32, f32), tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let steps = vec![Step::Got(Event::Ready)];
    let (engine, replay) = Replay::shared(steps);
    replay.borrow_mut().world = World::default();
    let name = std::thread::current().name().unwrap_or("nav_history").replace("::", "-");
    let dir = std::env::temp_dir().join(format!("lointain-nav-history-test-{name}"));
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
    st.nav.insert(t1, Nav { back: true, forward: true });
    st.nav.insert(t2, Nav { back: false, forward: false });
    // Populate global history with unrelated entries to prove popover NEVER reads global history.
    lointain_core::session::visit(&mut st.history, "https://global-only.example/secret", "Global History Entry", 1, 100);
    tweak(&mut st);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(st));
    let mut rt = App::new(lointain::spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    (rt, replay)
}

fn center_of(rt: &Runtime<State>, key: &str) -> (f32, f32) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("expected element {key:?} in tree"));
    (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5)
}

fn advance(rt: &mut Runtime<State>, secs: f64) {
    let steps = ((secs * 60.0).ceil() as usize).max(1);
    let dt = secs / steps as f64;
    for _ in 0..steps {
        rt.frame(dt);
    }
}

fn last_nav_req(replay: &Rc<RefCell<Replay>>) -> Option<(u64, u64)> {
    replay.borrow().sent.iter().rev().find_map(|c| match c {
        Command::NavHistory { tab, req } => Some((*tab, *req)),
        _ => None,
    })
}

#[test]
fn hover_350ms_opens_140ms_switches_190ms_leave_grace_and_cancel_on_list_entry() {
    let (mut rt, replay) = app_with((1280.0, 1024.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();
    let (bx, by) = center_of(&rt, "nav-back");
    let (fx, fy) = center_of(&rt, "nav-forward");

    // Hover Back arrow: must NOT open before 350ms.
    rt.pointer_move(bx, by);
    advance(&mut rt, 0.25);
    assert!(last_nav_req(&replay).is_none(), "must not query/open before 350ms");
    assert!(rect_of(&rt, "nav-history-popover").is_none());

    // Cross 350ms -> queries Chromium's true per-tab nav stack.
    advance(&mut rt, 0.15);
    let (req_tab, req1) = last_nav_req(&replay).expect("Command::NavHistory sent at 350ms");
    assert_eq!(req_tab, tab.0);

    // Deliver Chromium's real stack -> popover appears with Back entries nearest-first.
    replay.borrow_mut().deliver(Event::NavHistory {
        tab: tab.0,
        req: req1,
        current_index: 3,
        entries: sample_stack(),
    });
    advance(&mut rt, 0.05);
    assert!(rect_of(&rt, "nav-history-popover").is_some(), "Back popover visible");
    let items = &rt.state.nav_history.open.as_ref().unwrap().items;
    assert_eq!(items.iter().map(|i| i.entry_id).collect::<Vec<_>>(), vec![30, 20, 10]);
    // Never includes global history!
    assert!(!items.iter().any(|i| i.url.contains("global-only")));

    // Move pointer into popover list -> cancels leave grace and stays open well past 190ms.
    let (px, py) = center_of(&rt, "nav-history-row-0");
    rt.pointer_move(px, py);
    advance(&mut rt, 0.40);
    assert!(rect_of(&rt, "nav-history-popover").is_some(), "entering list cancels hide");

    // Hover Forward arrow while Back is open -> switches in 140ms (not 350ms!).
    rt.pointer_move(fx, fy);
    advance(&mut rt, 0.08);
    assert_eq!(rt.state.nav_history.open.as_ref().unwrap().dir, NavDirection::Back, "not yet switched at 80ms");
    advance(&mut rt, 0.10);
    let (_, req2) = last_nav_req(&replay).expect("second NavHistory query after 140ms switch");
    assert_ne!(req2, req1);
    replay.borrow_mut().deliver(Event::NavHistory {
        tab: tab.0,
        req: req2,
        current_index: 3,
        entries: sample_stack(),
    });
    advance(&mut rt, 0.05);
    let open = rt.state.nav_history.open.as_ref().unwrap();
    assert_eq!(open.dir, NavDirection::Forward);
    assert_eq!(open.items.iter().map(|i| i.entry_id).collect::<Vec<_>>(), vec![50, 60]);

    // Leave to neutral area -> stays open during 190ms grace, closes after 190ms.
    rt.pointer_move(600.0, 500.0);
    advance(&mut rt, 0.10);
    assert!(rect_of(&rt, "nav-history-popover").is_some(), "still open during 190ms grace");
    advance(&mut rt, 0.15);
    assert!(rect_of(&rt, "nav-history-popover").is_none(), "closed after 190ms grace");
}

#[test]
fn ordinary_click_navigates_one_page_immediately_even_when_open_with_no_stray_menu() {
    let (mut rt, replay) = app_with((1280.0, 1024.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();
    let (bx, by) = center_of(&rt, "nav-back");

    // Quick click before 350ms: navigates immediately and never opens a stray menu later.
    rt.pointer_move(bx, by);
    advance(&mut rt, 0.05);
    rt.pointer_down(bx, by);
    rt.pointer_up(bx, by);
    advance(&mut rt, 0.05);
    assert!(replay.borrow().sent.contains(&Command::Back(tab.0)), "ordinary click sent Command::Back");
    assert!(last_nav_req(&replay).is_none(), "quick click never queried nav history");
    advance(&mut rt, 0.50);
    assert!(rect_of(&rt, "nav-history-popover").is_none(), "no stray menu after quick click");

    // Now open the menu via hover, then click Back arrow directly while open:
    // must still navigate one page immediately and close the menu.
    rt.update(|s, tx| {
        s.nav_history.seed_open(tab, NavDirection::Back, [162.0, 5.0, 30.0, 28.0], false, sample_stack(), 3);
        tx.animated();
    });
    advance(&mut rt, 0.05);
    assert!(rect_of(&rt, "nav-history-popover").is_some());
    let prev_backs = replay.borrow().sent.iter().filter(|c| **c == Command::Back(tab.0)).count();
    rt.pointer_down(bx, by);
    rt.pointer_up(bx, by);
    advance(&mut rt, 0.05);
    let now_backs = replay.borrow().sent.iter().filter(|c| **c == Command::Back(tab.0)).count();
    assert_eq!(now_backs, prev_backs + 1, "click while open sends exactly one Command::Back");
    assert!(rect_of(&rt, "nav-history-popover").is_none(), "menu closed immediately on click");
}

#[test]
fn the_panel_is_whole_on_its_first_frame_and_gone_on_the_one_that_closes_it() {
    let (mut rt, _) = app_with((1280.0, 1024.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();
    let panel = |rt: &Runtime<State>| -> Vec<(String, [f32; 4], f32)> {
        let els = rt.elements().into_iter().filter(|e| e.opacity > 0.0 && e.path.contains("nav-history-popover"));
        els.map(|e| (e.path, e.rect, e.opacity)).collect()
    };
    rt.update(|s, tx| {
        s.nav_history.seed_open(tab, NavDirection::Back, [162.0, 5.0, 30.0, 28.0], false, sample_stack(), 3);
        tx.animated();
    });
    rt.frame(1.0 / 60.0);
    let first = panel(&rt);
    advance(&mut rt, 0.5);
    assert!(!first.is_empty());
    assert_eq!(first, panel(&rt));
    rt.update(|s, tx| {
        s.close_nav_history();
        tx.animated();
    });
    rt.frame(1.0 / 60.0);
    assert!(panel(&rt).is_empty());
}

#[test]
fn selecting_entry_jumps_directly_in_same_tab_preserving_stack() {
    let (mut rt, replay) = app_with((1280.0, 1024.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();
    let tab_count_before = rt.state.b.current().tabs.len();

    rt.update(|s, tx| {
        s.nav_history.seed_open(tab, NavDirection::Back, [162.0, 5.0, 30.0, 28.0], false, sample_stack(), 3);
        tx.animated();
    });
    advance(&mut rt, 0.05);

    // Row 2 is 3 pages back (entry_id = 10, "South Tyrol itinerary").
    let (rx, ry) = center_of(&rt, "nav-history-row-2");
    rt.pointer_move(rx, ry);
    rt.pointer_down(rx, ry);
    rt.pointer_up(rx, ry);
    advance(&mut rt, 0.05);

    let sent = &replay.borrow().sent;
    assert!(sent.contains(&Command::NavHistoryJump { tab: tab.0, entry_id: 10 }), "direct jump sent");
    assert!(!sent.contains(&Command::Back(tab.0)), "no simulated repeated Back clicks");
    assert_eq!(rt.state.b.current().tabs.len(), tab_count_before, "no new tab opened");
    assert!(rect_of(&rt, "nav-history-popover").is_none(), "popover closed after jump");
}

#[test]
fn disabled_direction_never_opens_and_stale_or_private_guards_hold() {
    let (mut rt, replay) = app_with((1280.0, 1024.0), |s| {
        let t = s.b.current().active.unwrap();
        s.nav.insert(t, Nav { back: true, forward: false });
    });
    let tab = rt.state.b.current().active.unwrap();
    let (fx, fy) = center_of(&rt, "nav-forward");

    // Hover disabled Forward arrow: never queries or opens.
    rt.pointer_move(fx, fy);
    advance(&mut rt, 0.50);
    assert!(last_nav_req(&replay).is_none(), "disabled arrow never queries");
    assert!(rect_of(&rt, "nav-history-popover").is_none());

    // Stale guard: mismatched req or wrong tab is ignored.
    let (bx, by) = center_of(&rt, "nav-back");
    rt.pointer_move(bx, by);
    advance(&mut rt, 0.40);
    let (_, req) = last_nav_req(&replay).expect("Back queried");
    replay.borrow_mut().deliver(Event::NavHistory {
        tab: tab.0,
        req: req + 999, // stale req
        current_index: 3,
        entries: sample_stack(),
    });
    replay.borrow_mut().deliver(Event::NavHistory {
        tab: tab.0 + 999, // wrong tab
        req,
        current_index: 3,
        entries: sample_stack(),
    });
    advance(&mut rt, 0.05);
    assert!(rect_of(&rt, "nav-history-popover").is_none(), "stale responses ignored");

    // Real response opens it, then switching tabs closes it immediately.
    replay.borrow_mut().deliver(Event::NavHistory {
        tab: tab.0,
        req,
        current_index: 3,
        entries: sample_stack(),
    });
    advance(&mut rt, 0.05);
    assert!(rect_of(&rt, "nav-history-popover").is_some());

    let other = rt.state.b.current().tabs[1];
    rt.update(|s, _tx| s.select(other));
    advance(&mut rt, 0.05);
    assert!(rect_of(&rt, "nav-history-popover").is_none(), "tab switch closes popover");

    // Private isolation: private icons/entries are cleared on EndPrivate and never leak to normal host_icons.
    rt.update(|s, _tx| {
        s.open_private();
        let psp = s.b.active_space;
        let pt = s.b.new_tab(psp, "https://private.example/a").unwrap();
        s.nav.insert(pt, Nav { back: true, forward: false });
        s.nav_history.record_private_icon(pt, "private.example".into(), rune::Pixels::from_rgba(1, 1, vec![255, 0, 0, 255]));
        s.nav_history.seed_open(pt, NavDirection::Back, [162.0, 5.0, 30.0, 28.0], false, sample_stack(), 2);
    });
    advance(&mut rt, 0.05);
    assert!(!rt.state.host_icons.contains_key("private.example"), "private icon never leaks to normal host_icons");
    rt.update(|s, _tx| s.end_private());
    advance(&mut rt, 0.05);
    assert!(rt.state.nav_history.private_host_icons.is_empty(), "private icons cleared on EndPrivate");
    assert!(!rt.state.nav_history.is_open(), "popover closed on EndPrivate");
}

#[test]
fn keyboard_arrow_down_navigation_enter_escape_and_a11y_roles() {
    let (mut rt, replay) = app_with((1280.0, 1024.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();

    // Focus Back button and press ArrowDown -> opens immediately without 350ms delay.
    rt.update(|_s, tx| tx.focus("nav-back", true));
    advance(&mut rt, 0.02);
    rt.key(KeyEvent { key: Key::Down, mods: Mods::default() });
    advance(&mut rt, 0.02);
    let (_, req) = last_nav_req(&replay).expect("ArrowDown on focused Back queries immediately");
    replay.borrow_mut().deliver(Event::NavHistory {
        tab: tab.0,
        req,
        current_index: 3,
        entries: sample_stack(),
    });
    advance(&mut rt, 0.05);
    assert!(rect_of(&rt, "nav-history-popover").is_some());
    assert_eq!(rt.state.nav_history.open.as_ref().unwrap().keys.held(), Some(0));

    // Verify a11y roles in element tree.
    let els = rt.elements();
    let menu = els.iter().find(|e| e.key.as_deref() == Some("nav-history-popover")).unwrap();
    assert_eq!(menu.role, "menu");
    let row0 = els.iter().find(|e| e.key.as_deref() == Some("nav-history-row-0")).unwrap();
    assert_eq!(row0.role, "menuitem");

    // ArrowDown moves selection to row 1, Enter jumps directly to entry 20.
    rt.key(KeyEvent { key: Key::Down, mods: Mods::default() });
    advance(&mut rt, 0.02);
    assert_eq!(rt.state.nav_history.open.as_ref().unwrap().keys.held(), Some(1));
    rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    advance(&mut rt, 0.05);
    assert!(replay.borrow().sent.contains(&Command::NavHistoryJump { tab: tab.0, entry_id: 20 }));
    assert!(rect_of(&rt, "nav-history-popover").is_none());

    // Escape dismisses open popover.
    rt.update(|s, tx| {
        s.nav_history.seed_open(tab, NavDirection::Back, [162.0, 5.0, 30.0, 28.0], false, sample_stack(), 3);
        tx.animated();
    });
    advance(&mut rt, 0.05);
    assert!(rect_of(&rt, "nav-history-popover").is_some());
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    advance(&mut rt, 0.05);
    assert!(rect_of(&rt, "nav-history-popover").is_none());
}

/// A list that opened by itself under the mouse takes the arrows only: letters, Tab, Home and End are
/// still the page's. Once the keys are in it, they are the list's, but never a shortcut.
#[test]
fn a_list_under_the_mouse_leaves_the_other_keys_alone() {
    let (mut rt, _) = app_with((1280.0, 1024.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();
    rt.update(|s, tx| {
        s.nav_history.seed_open(tab, NavDirection::Back, [162.0, 5.0, 30.0, 28.0], false, sample_stack(), 3);
        tx.animated();
    });
    advance(&mut rt, 0.05);
    let mut press = |key: Key, mods: Mods| {
        rt.key(KeyEvent { key, mods });
        advance(&mut rt, 0.02);
        rt.state.nav_history.open.as_ref().and_then(|m| m.keys.held())
    };
    let (none, ctrl) = (Mods::default(), Mods { ctrl: true, ..Mods::default() });
    for key in [Key::Text("b".into()), Key::Tab, Key::Home, Key::End] {
        assert_eq!(press(key.clone(), none), None, "{key:?}");
    }
    assert_eq!(press(Key::Down, none), Some(0));
    assert_eq!(press(Key::End, none), Some(2));
    assert_eq!(press(Key::Home, ctrl), Some(2));
    assert_eq!(press(Key::Text("b".into()), none), Some(1), "Bolzano to Ortisei");
    // Tab stays in it, with the focus on the lit row.
    assert_eq!(press(Key::Tab, none), Some(2));
    assert_eq!(press(Key::Tab, Mods { shift: true, ..none }), Some(1));
    assert_eq!(press(Key::Escape, ctrl), None);
    assert!(rt.state.nav_history.open.is_none(), "Escape closes it with a modifier held too");
}

#[test]
fn idle_frames_do_zero_work_and_send_no_host_calls() {
    let (mut rt, replay) = app_with((1280.0, 1024.0), |_| {});
    // Settle initial frames.
    advance(&mut rt, 0.10);
    let host_before = replay.borrow().host.len();
    let sent_before = replay.borrow().sent.len();

    // Run 30 idle frames: zero NavHistory commands or Host::NavHistoryOpen calls.
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(replay.borrow().host.len(), host_before, "zero idle host calls");
    assert_eq!(replay.borrow().sent.len(), sent_before, "zero idle commands");
    assert!(!replay.borrow().host.iter().any(|h| matches!(h, Host::NavHistoryOpen(true))));
}

#[test]
fn chromium_dismissing_the_menu_closes_it() {
    // Escape pressed in the page, or a click on the page, while the menu is open: the engine
    // says so with NavHistoryDismiss, and the menu must close rather than stay over the page.
    let (mut rt, replay) = app_with((1280.0, 1024.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();
    rt.update(|s, tx| {
        s.nav_history.seed_open(tab, NavDirection::Back, [162.0, 5.0, 30.0, 28.0], false, sample_stack(), 3);
        tx.animated();
    });
    advance(&mut rt, 0.05);
    assert!(rect_of(&rt, "nav-history-popover").is_some(), "menu open before the dismiss");
    replay.borrow_mut().deliver(Event::NavHistoryDismiss);
    advance(&mut rt, 0.05);
    assert!(!rt.state.nav_history.is_open(), "NavHistoryDismiss closes the menu");
    assert!(rect_of(&rt, "nav-history-popover").is_none(), "no menu drawn after the dismiss");
}

fn other_tab(rt: &Runtime<State>, tab: lointain_core::TabId) -> lointain_core::TabId {
    *rt.state.b.current().tabs.iter().find(|t| **t != tab).expect("a second tab")
}

#[test]
fn a_new_address_or_an_ended_load_closes_the_menu_of_that_tab_only() {
    // A page moving on (new address, or a load ending without taking the typed one) leaves its
    // back/forward menu pointing at entries that are gone: it closes. Another tab's news does not.
    for ev in ["url", "loaded"] {
        let (mut rt, replay) = app_with((1280.0, 1024.0), |_| {});
        let tab = rt.state.b.current().active.unwrap();
        let other = other_tab(&rt, tab);
        rt.update(|s, tx| {
            s.nav_history.seed_open(tab, NavDirection::Back, [162.0, 5.0, 30.0, 28.0], false, sample_stack(), 3);
            tx.animated();
        });
        advance(&mut rt, 0.05);
        let news = |k: lointain_core::TabId| match ev {
            "url" => Event::Url(k.0, "https://fieldnotes.travel/next".into()),
            _ => Event::Loading { tab: k.0, loading: false, back: true, forward: true, secure: true },
        };
        replay.borrow_mut().deliver(news(other));
        advance(&mut rt, 0.05);
        assert!(rt.state.nav_history.is_open(), "{ev} for another tab leaves the menu open");
        replay.borrow_mut().deliver(news(tab));
        advance(&mut rt, 0.05);
        assert!(!rt.state.nav_history.is_open(), "{ev} for the menu's tab closes it");
    }
}

#[test]
fn a_load_starting_in_the_menus_tab_closes_it_and_one_elsewhere_does_not() {
    let (mut rt, replay) = app_with((1280.0, 1024.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();
    let other = other_tab(&rt, tab);
    rt.update(|s, tx| {
        s.nav_history.seed_open(tab, NavDirection::Back, [162.0, 5.0, 30.0, 28.0], false, sample_stack(), 3);
        tx.animated();
    });
    advance(&mut rt, 0.05);
    replay.borrow_mut().deliver(Event::Loading { tab: other.0, loading: true, back: true, forward: true, secure: true });
    advance(&mut rt, 0.05);
    assert!(rt.state.nav_history.is_open(), "a load in another tab leaves the menu open");
    replay.borrow_mut().deliver(Event::Loading { tab: tab.0, loading: true, back: true, forward: true, secure: true });
    advance(&mut rt, 0.05);
    assert!(!rt.state.nav_history.is_open(), "a load in the menu's tab closes it");
}
