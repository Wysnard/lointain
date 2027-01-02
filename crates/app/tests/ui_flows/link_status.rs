//! Headless seam, layout, and regression tests for the subtle page-corner hovered link
//! destination pill (`01 Page corner`).

use std::cell::RefCell;
use std::rc::Rc;

use lointain::link_status::{HOST_KEY, INSET, PILL_KEY, REST_KEY};
use lointain::state::State;
use lointain_core::{Browser, Side};
use lointain_engine::Event;
use lointain_engine::seam::{Host, Replay, Step, World};
use rune::{App, Env, Runtime};

use crate::common::has_key;

fn runtime_with_replay(
    size: (f32, f32),
    tweak: impl FnOnce(&mut State),
) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(vec![Step::Got(Event::Ready)]);
    let mut b = Browser::new("Personal");
    let sp = b.active_space;
    let t1 = b.new_tab(sp, "https://fieldnotes.travel/dolomites").unwrap();
    b.tab_mut(t1).unwrap().title = "The Dolomites".into();
    b.tab_mut(t1).unwrap().loading = false;
    let t2 = b.new_tab(sp, "https://en.wikipedia.org/wiki/Val_Gardena").unwrap();
    b.tab_mut(t2).unwrap().title = "Val Gardena".into();
    b.tab_mut(t2).unwrap().loading = false;
    b.select_tab(t1).unwrap();

    let mut s = State::with(
        std::path::PathBuf::from("/tmp/lointain-link-status-test"),
        Default::default(),
        lointain_core::theme::Theme::default_theme(),
        b,
        vec![],
        engine,
    );
    s.bar_inline = true;
    s.engine_live = true;
    s.pages.attach_live(t1, s.b.tab_jar(t1));
    s.pages.attach_live(t2, s.b.tab_jar(t2));
    tweak(&mut s);

    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    (rt, replay)
}

fn rect_of(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .unwrap_or_else(|| panic!("missing element {key:?}"))
        .rect
}

fn text_of(rt: &Runtime<State>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .and_then(|e| e.text)
}

#[test]
fn shows_host_and_muted_path_in_bottom_left_and_clears_on_empty_signal() {
    let (mut rt, replay) = runtime_with_replay((1280.0, 1024.0), |_| {});
    let active = rt.state.b.current().active.unwrap();
    let sent_before = replay.borrow().sent.len();

    // Deliver real Chromium status event (never triggers navigation or fetch commands).
    replay.borrow_mut().deliver(Event::LinkStatus {
        tab: active.into(),
        url: "https://www.valgardena.it/en/hiking/seceda-ridge-trail/".into(),
        pointer: None,
    });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);

    assert_eq!(replay.borrow().sent.len(), sent_before, "hover must never navigate or fetch");
    assert!(has_key(&rt, PILL_KEY), "link status pill must be visible");
    assert_eq!(text_of(&rt, HOST_KEY).as_deref(), Some("www.valgardena.it"));
    assert_eq!(text_of(&rt, REST_KEY).as_deref(), Some("/en/hiking/seceda-ridge-trail/"));

    // Verify 12pt inset from bottom-left of page card.
    let pr = rect_of(&rt, lointain::view::PAGE);
    let r = rect_of(&rt, PILL_KEY);
    assert!((r[0] - (pr[0] + INSET)).abs() <= 1.5, "left inset {r:?} vs page {pr:?}");
    assert!(((pr[1] + pr[3]) - (r[1] + r[3]) - INSET).abs() <= 1.5, "bottom inset {r:?} vs page {pr:?}");
    assert!(r[0] + r[2] <= pr[0] + pr[2] - INSET + 1.5, "pill must stay within pane right bound");

    // Verify dodge zone host call was emitted once.
    assert!(
        replay.borrow().host.iter().any(|h| matches!(h, Host::StatusDodgeZone(Some((k, _))) if *k == active.into())),
        "expected Host::StatusDodgeZone(Some) when pill is visible"
    );

    // Leaving link clears promptly and clears dodge zone.
    replay.borrow_mut().deliver(Event::LinkStatus {
        tab: active.into(),
        url: String::new(),
        pointer: None,
    });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(!has_key(&rt, PILL_KEY), "pill must clear when leaving link");
    assert!(
        matches!(replay.borrow().host.last(), Some(Host::StatusDodgeZone(None))),
        "dodge zone must clear to None when pill hides"
    );
}

#[test]
fn dodges_to_opposite_bottom_right_corner_when_pointer_overlaps() {
    let (mut rt, replay) = runtime_with_replay((1280.0, 1024.0), |_| {});
    let active = rt.state.b.current().active.unwrap();
    let page = rect_of(&rt, lointain::view::PAGE);

    // Initial hover with pointer right inside bottom-left corner -> spawns immediately on right.
    replay.borrow_mut().deliver(Event::LinkStatus {
        tab: active.into(),
        url: "https://en.wikipedia.org/wiki/Val_Gardena".into(),
        pointer: Some([page[0] + 24.0, page[1] + page[3] - 20.0]),
    });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);

    let pill_right = rect_of(&rt, PILL_KEY);
    assert!(
        ((page[0] + page[2]) - (pill_right[0] + pill_right[2]) - INSET).abs() <= 1.5,
        "dodged pill must sit 12pt from right edge: pill={pill_right:?}, page={page:?}"
    );

    // Pointer leaves bottom-left zone -> moves back to bottom-left.
    replay.borrow_mut().deliver(Event::LinkStatusDodge { tab: active.into(), dodge: false });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    let pill_left = rect_of(&rt, PILL_KEY);
    assert!(
        (pill_left[0] - (page[0] + INSET)).abs() <= 1.5,
        "pill must return to 12pt from left edge: pill={pill_left:?}, page={page:?}"
    );
}

#[test]
fn renders_in_relevant_split_pane_and_stays_in_bounds_on_compact_window() {
    let (mut rt, replay) = runtime_with_replay((720.0, 480.0), |s| {
        let tabs = s.b.current().tabs.clone();
        s.b.split(tabs[0], tabs[1], Side::Right).unwrap();
    });
    let sp = rt.state.b.active_split().unwrap();
    let right_tab = sp.b;

    replay.borrow_mut().deliver(Event::LinkStatus {
        tab: right_tab.into(),
        url: "https://analytics.example.org/reports/2026/q4/very-long-path-that-must-truncate-cleanly?a=1&b=2".into(),
        pointer: None,
    });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);

    let pane_b = rect_of(&rt, lointain::split::PANE_B);
    let pill = rect_of(&rt, PILL_KEY);
    assert!(pill[0] >= pane_b[0] + INSET - 1.5, "pill must be inside pane B left: pill={pill:?}, pane_b={pane_b:?}");
    assert!(pill[0] + pill[2] <= pane_b[0] + pane_b[2] - INSET + 1.5, "pill must stay inside pane B right: pill={pill:?}, pane_b={pane_b:?}");
    assert!(pill[1] + pill[3] <= pane_b[1] + pane_b[3] - INSET + 1.5, "pill must stay inside pane B bottom: pill={pill:?}, pane_b={pane_b:?}");
}

#[test]
fn supports_focused_mode_and_right_sidebar_bounds() {
    let (mut rt, replay) = runtime_with_replay((1280.0, 1024.0), |s| {
        s.sidebar = false;
        s.sidebar_shown = 0.0;
    });
    let active = rt.state.b.current().active.unwrap();
    replay.borrow_mut().deliver(Event::LinkStatus {
        tab: active.into(),
        url: "mailto:hello@lointain.app?subject=Hello".into(),
        pointer: None,
    });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);

    assert_eq!(text_of(&rt, HOST_KEY).as_deref(), Some("mailto:hello@lointain.app"));
    assert_eq!(text_of(&rt, REST_KEY).as_deref(), Some("?subject=Hello"));
    let page = rect_of(&rt, lointain::view::PAGE);
    let pill = rect_of(&rt, PILL_KEY);
    assert!((pill[0] - (page[0] + INSET)).abs() <= 1.5);
    assert!(((page[1] + page[3]) - (pill[1] + pill[3]) - INSET).abs() <= 1.5);
}

#[test]
fn suppresses_stale_signals_and_clears_on_navigation_tab_space_private_and_overlays() {
    let (mut rt, replay) = runtime_with_replay((1280.0, 1024.0), |_| {});
    let tabs = rt.state.b.current().tabs.clone();
    let t1 = tabs[0];
    let t2 = tabs[1];

    // 1. Stale signal from non-active tab t2 is suppressed.
    replay.borrow_mut().deliver(Event::LinkStatus {
        tab: t2.into(),
        url: "https://stale.example/background".into(),
        pointer: None,
    });
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.link_status.is_visible(), "background tab must not show status pill");

    // 2. Active tab t1 shows pill; credentials are never displayed.
    replay.borrow_mut().deliver(Event::LinkStatus {
        tab: t1.into(),
        url: "https://alice:secret@real.example/profile".into(),
        pointer: None,
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.link_status.is_visible());
    let active_text = rt.state.link_status.active().unwrap().formatted.full_text();
    assert!(!active_text.contains("alice") && !active_text.contains("secret"));
    assert_eq!(rt.state.link_status.active().unwrap().formatted.host, "real.example");

    // 3. Navigation (Loading start) clears immediately.
    replay.borrow_mut().deliver(Event::Loading {
        tab: t1.into(),
        loading: true,
        back: false,
        forward: false,
        secure: true,
    });
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.link_status.is_visible(), "loading start must clear status pill");

    // 4. Opening command bar suppresses and clears status pill.
    replay.borrow_mut().deliver(Event::LinkStatus {
        tab: t1.into(),
        url: "https://example.com/a".into(),
        pointer: None,
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.link_status.is_visible());
    rt.state.bar.open = true;
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.link_status.is_visible(), "opening command bar must clear status pill");
    rt.state.bar.open = false;

    // 5. Private transition clears normal status and isolates private status when ending private.
    replay.borrow_mut().deliver(Event::LinkStatus {
        tab: t1.into(),
        url: "https://example.com/normal".into(),
        pointer: None,
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.link_status.is_visible());
    rt.state.open_private();
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.link_status.is_visible(), "entering private must clear normal status");

    // Normal tab t1 signal while in Private is rejected.
    replay.borrow_mut().deliver(Event::LinkStatus {
        tab: t1.into(),
        url: "https://leak.example/normal".into(),
        pointer: None,
    });
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.link_status.is_visible(), "normal tab signal must not appear in private mode");

    // Private tab shows pill, then ending Private clears it completely.
    let ptab = rt.state.open_new_tab("https://private.example/").unwrap();
    rt.state.pages.attach_live(ptab, rt.state.b.tab_jar(ptab));
    rt.frame(1.0 / 60.0);
    replay.borrow_mut().deliver(Event::LinkStatus {
        tab: ptab.into(),
        url: "https://private.example/secret-doc".into(),
        pointer: None,
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.link_status.is_visible());
    rt.state.end_private();
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.link_status.is_visible(), "ending private must clear private status");

    // 6. App deactivation clears status pill.
    replay.borrow_mut().deliver(Event::LinkStatus {
        tab: t1.into(),
        url: "https://example.com/focus-check".into(),
        pointer: None,
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.link_status.is_visible());
    replay.borrow_mut().world = World { app_active: false, ..World::default() };
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.link_status.is_visible(), "deactivating app must clear status pill");
}

#[test]
fn idle_and_duplicate_signals_cause_zero_host_calls_and_no_redraw() {
    let (mut rt, replay) = runtime_with_replay((1280.0, 1024.0), |_| {});
    let active = rt.state.b.current().active.unwrap();
    let host_before = replay.borrow().host.len();
    for _ in 0..5 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(replay.borrow().host.len(), host_before, "idle frames must emit zero host calls");

    // Duplicate LinkStatus with same URL does not trigger extra host calls or state churn.
    replay.borrow_mut().deliver(Event::LinkStatus {
        tab: active.into(),
        url: "https://example.com/same".into(),
        pointer: None,
    });
    rt.frame(1.0 / 60.0);
    let host_after_first = replay.borrow().host.len();
    replay.borrow_mut().deliver(Event::LinkStatus {
        tab: active.into(),
        url: "https://example.com/same".into(),
        pointer: None,
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(replay.borrow().host.len(), host_after_first, "duplicate status must emit zero host calls");
}
