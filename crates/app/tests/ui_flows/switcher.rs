//! Focused headless tests for Study 06: lightweight Ctrl+Tab MRU tab switcher.
//!
//! Verifies:
//! - Quick cycling (`Ctrl+Tab` + immediate Control release before hold delay) with zero overlay flash
//! - Hold to preview (overlay appears after `HOLD_DELAY_SECS`), forward/reverse cycling, arrow keys
//! - Reverse `Ctrl+Shift+Tab`
//! - Release Control commits, Escape cancels without changing active tab
//! - CEF focus support (`Event::SwitcherStep`, `Event::SwitcherCommit`, `Event::SwitcherCancel`,
//!   and `Host::SwitcherActive(true/false)` transitions)
//! - Cached previews only: zero `Command::Cdp` captures, zero private screenshots, zero sleeping
//!   tab wakes while previewing or canceling (only wakes on commit)
//! - Desktop 3-column grid vs compact vertical row layout

use std::cell::RefCell;
use std::rc::Rc;

use lointain::state::State;
use lointain::switcher::HOLD_DELAY_SECS;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_core::{Browser, TabId};
use lointain_engine::seam::{Host, Replay, Step, World};
use lointain_engine::{Command, Event};
use rune::{App, Env, Key, KeyEvent, Mods, Pixels, Runtime};

use crate::common::{assert_state_invariants, main_runtime, press, send_key};

fn make_app(
    size: (f32, f32),
    tweak: impl FnOnce(&mut State) -> Vec<TabId>,
) -> (Runtime<State>, Rc<RefCell<Replay>>, Vec<TabId>) {
    let (engine, replay) = Replay::shared(vec![Step::Got(Event::Ready)]);
    replay.borrow_mut().world = World::default();
    let dir = std::path::PathBuf::from("/nonexistent");
    let mut s = State::with(
        dir,
        Config::default(),
        Theme::default_theme(),
        Browser::new_profile(),
        vec![],
        engine,
    );
    s.set_keymap(Default::default());
    s.bar_inline = true;
    let tabs = tweak(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.frame(0.0);
    (rt, replay, tabs)
}

fn three_open_tabs(s: &mut State) -> Vec<TabId> {
    let sp = s.b.active_space;
    let t1 = s.b.new_tab(sp, "https://fieldnotes.co/dolomites").unwrap();
    s.b.tab_mut(t1).unwrap().title = "The Dolomites".into();
    s.b.tab_mut(t1).unwrap().loading = false;
    s.pages.attach_live(t1, s.b.tab_jar(t1));

    let t2 = s.b.new_tab(sp, "https://www.trenitalia.com/bolzano").unwrap();
    s.b.tab_mut(t2).unwrap().title = "Train to Bolzano".into();
    s.b.tab_mut(t2).unwrap().loading = false;
    s.pages.attach_live(t2, s.b.tab_jar(t2));

    let t3 = s.b.new_tab(sp, "https://fieldnotes.co/trail-conditions").unwrap();
    s.b.tab_mut(t3).unwrap().title = "Trail conditions".into();
    s.b.tab_mut(t3).unwrap().loading = false;
    s.pages.attach_live(t3, s.b.tab_jar(t3));

    // MRU order: t3 (active), t2 (previous), t1 (oldest).
    let _ = s.b.select_tab(t1);
    let _ = s.b.select_tab(t2);
    let _ = s.b.select_tab(t3);
    vec![t1, t2, t3]
}

fn press_ctrl_tab(rt: &mut Runtime<State>, shift: bool) {
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods { ctrl: true, shift, ..Default::default() },
    });
    rt.frame(1.0 / 60.0);
}

fn deliver(rt: &mut Runtime<State>, replay: &Rc<RefCell<Replay>>, ev: Event) {
    replay.borrow_mut().deliver(ev);
    rt.frame(1.0 / 60.0);
}

fn rect_of(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements()
        .into_iter()
        .find(|e| e.path.ends_with(&format!("/{key}")) || e.path == key)
        .map(|e| e.rect)
}

fn synthetic_thumb() -> (Pixels, usize) {
    let rgba = vec![120u8; 4 * 4 * 4];
    let bytes = rgba.len();
    (Pixels::from_rgba(4, 4, rgba), bytes)
}

#[test]
fn quick_ctrl_tab_cycles_mru_without_showing_overlay() {
    let (mut rt, replay, tabs) = make_app((1320.0, 860.0), three_open_tabs);
    let [_t1, t2, t3] = [tabs[0], tabs[1], tabs[2]];
    assert_eq!(rt.state.b.current().active, Some(t3));

    // Quick Ctrl+Tab tap + immediate Control release (< HOLD_DELAY_SECS).
    press_ctrl_tab(&mut rt, false);
    assert!(rt.state.switcher.is_active(), "switcher should be armed");
    assert!(!rt.state.switcher.is_visible(), "quick tap must not flash overlay before hold delay");
    assert!(rect_of(&rt, "switcher-panel").is_none());

    deliver(&mut rt, &replay, Event::SwitcherCommit);
    assert!(!rt.state.switcher.is_active());
    assert_eq!(rt.state.b.current().active, Some(t2), "quick Ctrl+Tab switches to previous MRU tab");

    // Another quick Ctrl+Tab + release bounces right back to t3.
    press_ctrl_tab(&mut rt, false);
    assert!(!rt.state.switcher.is_visible());
    deliver(&mut rt, &replay, Event::SwitcherCommit);
    assert_eq!(rt.state.b.current().active, Some(t3), "second quick Ctrl+Tab bounces back to MRU tab");
}

#[test]
fn hold_reveals_preview_reverse_shift_and_control_release_commits() {
    let (mut rt, replay, tabs) = make_app((1320.0, 860.0), three_open_tabs);
    let [t1, t2, t3] = [tabs[0], tabs[1], tabs[2]];

    // Press Ctrl+Tab and hold past HOLD_DELAY_SECS.
    press_ctrl_tab(&mut rt, false);
    assert_eq!(rt.state.switcher.selected_tab(), Some(t2));
    rt.frame(HOLD_DELAY_SECS + 0.05);
    assert!(rt.state.switcher.is_visible(), "holding Control past threshold reveals switcher");
    assert!(rect_of(&rt, "switcher-panel").is_some(), "switcher panel must be laid out");

    // Step forward -> t1.
    press_ctrl_tab(&mut rt, false);
    assert_eq!(rt.state.switcher.selected_tab(), Some(t1));

    // Reverse with Ctrl+Shift+Tab -> back to t2.
    press_ctrl_tab(&mut rt, true);
    assert_eq!(rt.state.switcher.selected_tab(), Some(t2));

    // Reverse again -> back to active t3, then reverse wraps to t1.
    press_ctrl_tab(&mut rt, true);
    assert_eq!(rt.state.switcher.selected_tab(), Some(t3));
    press_ctrl_tab(&mut rt, true);
    assert_eq!(rt.state.switcher.selected_tab(), Some(t1));

    // Active tab has NOT changed while browsing previews.
    assert_eq!(rt.state.b.current().active, Some(t3));

    // Release Control commits t1.
    deliver(&mut rt, &replay, Event::SwitcherCommit);
    assert!(!rt.state.switcher.is_active());
    assert_eq!(rt.state.b.current().active, Some(t1));
}

#[test]
fn escape_cancels_without_switching_in_rune_and_cef_focus() {
    let (mut rt, replay, tabs) = make_app((1320.0, 860.0), three_open_tabs);
    let [_t1, t2, t3] = [tabs[0], tabs[1], tabs[2]];

    // Rune-focused Ctrl+Tab -> hold -> Escape cancels.
    press_ctrl_tab(&mut rt, false);
    rt.frame(HOLD_DELAY_SECS + 0.05);
    assert!(rt.state.switcher.is_visible());
    assert_eq!(rt.state.switcher.selected_tab(), Some(t2));
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.switcher.is_active());
    assert_eq!(rt.state.b.current().active, Some(t3), "Escape must keep original active tab");

    // CEF-focused SwitcherStep -> hold -> Event::SwitcherCancel cancels.
    deliver(&mut rt, &replay, Event::SwitcherStep { reverse: false });
    rt.frame(HOLD_DELAY_SECS + 0.05);
    assert!(rt.state.switcher.is_visible());
    deliver(&mut rt, &replay, Event::SwitcherCancel);
    assert!(!rt.state.switcher.is_active());
    assert_eq!(rt.state.b.current().active, Some(t3));

    // Verify Host::SwitcherActive(true) and Host::SwitcherActive(false) were reported.
    let hosts = replay.borrow().host.clone();
    assert!(hosts.contains(&Host::SwitcherActive(true)));
    assert!(hosts.contains(&Host::SwitcherActive(false)));
}

#[test]
fn cached_previews_only_no_cdp_no_private_thumbnails_no_waking_sleeping_tabs() {
    // 1. Ordinary tabs: one cached, one uncached, one sleeping -> zero CDP, zero CreateTab.
    let (mut rt, replay, tabs) = make_app((1320.0, 860.0), |s| {
        let sp = s.b.active_space;
        let t1 = s.b.new_tab(sp, "https://fieldnotes.co/dolomites").unwrap();
        s.b.tab_mut(t1).unwrap().title = "The Dolomites".into();
        s.b.tab_mut(t1).unwrap().loading = false;
        s.pages.attach_live(t1, s.b.tab_jar(t1));

        let t2 = s.b.new_tab(sp, "https://www.trenitalia.com/bolzano").unwrap();
        s.b.tab_mut(t2).unwrap().title = "Train to Bolzano".into();
        s.b.tab_mut(t2).unwrap().loading = false;
        s.pages.attach_live(t2, s.b.tab_jar(t2));

        let sleeping = s.b.new_tab(sp, "https://fieldnotes.co/trail-conditions").unwrap();
        s.b.tab_mut(sleeping).unwrap().title = "Trail conditions".into();
        s.b.tab_mut(sleeping).unwrap().loading = false;
        // Intentionally NOT live in s.pages => sleeping tab.

        let _ = s.b.select_tab(sleeping);
        let _ = s.b.select_tab(t2);
        let _ = s.b.select_tab(t1);

        let (px, bytes) = synthetic_thumb();
        s.hover_preview.seed_thumbnail(t1, "https://fieldnotes.co/dolomites", px, bytes);
        vec![t1, t2, sleeping]
    });
    let [t1, _t2, sleeping] = [tabs[0], tabs[1], tabs[2]];
    let sent_before = replay.borrow().sent.len();

    // Open switcher, hold to preview, step across all tabs including sleeping, then Escape.
    press_ctrl_tab(&mut rt, false);
    rt.frame(HOLD_DELAY_SECS + 0.05);
    assert!(rt.state.switcher.is_visible());
    assert!(rect_of(&rt, "switcher-thumb-img-0").is_some(), "cached ordinary tab renders image");
    assert!(rect_of(&rt, "switcher-thumb-placeholder-1").is_some(), "uncached tab renders placeholder");
    assert!(rect_of(&rt, "switcher-thumb-placeholder-2").is_some(), "sleeping tab renders placeholder");

    press_ctrl_tab(&mut rt, false);
    assert_eq!(rt.state.switcher.selected_tab(), Some(sleeping));
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(1.0 / 60.0);

    {
        let r = replay.borrow();
        let sent_after = &r.sent[sent_before..];
        assert!(
            !sent_after.iter().any(|c| matches!(c, Command::Cdp { .. })),
            "switcher must never trigger CDP screenshot captures: {sent_after:?}"
        );
        assert!(
            !sent_after.iter().any(|c| matches!(c, Command::CreateTab { tab, .. } if *tab == sleeping.into())),
            "previewing and canceling must never wake a sleeping tab: {sent_after:?}"
        );
    }
    assert!(!rt.state.pages.is_live(sleeping), "sleeping tab stays asleep after cancel");
    assert_eq!(rt.state.b.current().active, Some(t1));

    // Now actually commit the sleeping tab: only commit wakes it.
    press_ctrl_tab(&mut rt, true); // reverse wraps to sleeping
    assert_eq!(rt.state.switcher.selected_tab(), Some(sleeping));
    deliver(&mut rt, &replay, Event::SwitcherCommit);
    assert_eq!(rt.state.b.current().active, Some(sleeping));
    assert!(rt.state.pages.is_live(sleeping), "committing sleeping tab wakes it");

    // 2. Private space: even if a thumbnail were present, switcher never renders thumbnails.
    let (mut prt, preplay, _ptabs) = make_app((1320.0, 860.0), |s| {
        let (priv_sp, _) = s.b.open_private("Private");
        let p1 = s.b.new_tab(priv_sp, "https://example.org/one").unwrap();
        s.b.tab_mut(p1).unwrap().title = "Private One".into();
        s.b.tab_mut(p1).unwrap().loading = false;
        s.pages.attach_live(p1, s.b.tab_jar(p1));
        let p2 = s.b.new_tab(priv_sp, "https://example.org/two").unwrap();
        s.b.tab_mut(p2).unwrap().title = "Private Two".into();
        s.b.tab_mut(p2).unwrap().loading = false;
        s.pages.attach_live(p2, s.b.tab_jar(p2));
        let (px, bytes) = synthetic_thumb();
        s.hover_preview.seed_thumbnail(p1, "https://example.org/one", px.clone(), bytes);
        s.hover_preview.seed_thumbnail(p2, "https://example.org/two", px, bytes);
        vec![p1, p2]
    });
    let psent_before = preplay.borrow().sent.len();
    press_ctrl_tab(&mut prt, false);
    prt.frame(HOLD_DELAY_SECS + 0.05);
    assert!(prt.state.switcher.is_visible());
    assert!(rect_of(&prt, "switcher-thumb-img-0").is_none(), "private tab must never show thumbnail");
    assert!(rect_of(&prt, "switcher-thumb-img-1").is_none(), "private tab must never show thumbnail");
    assert!(rect_of(&prt, "switcher-thumb-placeholder-0").is_some());
    assert!(rect_of(&prt, "switcher-thumb-placeholder-1").is_some());
    assert!(
        !preplay.borrow().sent[psent_before..].iter().any(|c| matches!(c, Command::Cdp { .. })),
        "private switcher must never send CDP"
    );
}

#[test]
fn desktop_is_horizontal_grid_and_compact_is_vertical_stack() {
    // Desktop (1320x860): panel centered horizontally, 3 cards side-by-side.
    let (mut rt, _replay, _tabs) = make_app((1320.0, 860.0), three_open_tabs);
    press_ctrl_tab(&mut rt, false);
    rt.frame(HOLD_DELAY_SECS + 0.05);
    let panel = rect_of(&rt, "switcher-panel").expect("desktop panel");
    let center_x = panel[0] + panel[2] * 0.5;
    assert!((center_x - 660.0).abs() < 4.0, "desktop panel must be horizontally centered, got {panel:?}");
    let c0 = rect_of(&rt, "switcher-card-0").expect("card 0 laid out");
    let c1 = rect_of(&rt, "switcher-card-1").expect("card 1 laid out");
    let c2 = rect_of(&rt, "switcher-card-2").expect("card 2 laid out");
    assert!((c0[1] - c1[1]).abs() < 2.0 && (c1[1] - c2[1]).abs() < 2.0, "desktop cards share row y");
    assert!(c0[0] < c1[0] && c1[0] < c2[0], "desktop cards laid out left-to-right");

    // Compact (520x760): panel centered horizontally, cards stack vertically with 95x65 thumbnails.
    let (mut crt, _creplay, _ctabs) = make_app((520.0, 760.0), three_open_tabs);
    press_ctrl_tab(&mut crt, false);
    crt.frame(HOLD_DELAY_SECS + 0.05);
    let cpanel = rect_of(&crt, "switcher-panel").expect("compact panel");
    let ccenter_x = cpanel[0] + cpanel[2] * 0.5;
    assert!((ccenter_x - 260.0).abs() < 4.0, "compact panel must be horizontally centered, got {cpanel:?}");
    let cc0 = rect_of(&crt, "switcher-card-0").expect("compact card 0");
    let cc1 = rect_of(&crt, "switcher-card-1").expect("compact card 1");
    let t0 = rect_of(&crt, "switcher-thumb-0").expect("compact thumb 0");
    assert!(cc0[1] < cc1[1], "compact cards stack vertically");
    assert!((cc0[0] - cc1[0]).abs() < 2.0, "compact cards align left");
    assert!((t0[2] - 95.0).abs() < 2.0 && (t0[3] - 65.0).abs() < 2.0, "compact thumb is 95x65, got {t0:?}");
}

/// Scenario 13: `Ctrl+Tab` switcher when target tab closes mid-switch or Escape cancels.
#[test]
fn scenario_13_ctrl_tab_switcher_tab_close_and_cancel() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    let sp = rt.state.b.active_space;
    let t1 = rt.state.b.new_tab(sp, "https://one.example/").unwrap();
    let t2 = rt.state.b.new_tab(sp, "https://two.example/").unwrap();
    let _ = rt.state.b.select_tab(t1);
    rt.frame(1.0 / 60.0);

    // Trigger Ctrl+Tab and hold past HOLD_DELAY_SECS so switcher becomes visible
    send_key(&mut rt, Key::Tab, Mods { ctrl: true, ..Mods::default() });
    for _ in 0..15 {
        rt.frame(0.02);
    }
    assert!(rt.state.switcher.is_active(), "Ctrl+Tab must activate switcher");

    // Background tab t2 closes itself while switcher is active!
    rt.state.close(t2);
    rt.frame(1.0 / 60.0);
    assert_state_invariants(&rt.state, "scenario_13 after close during switch");

    // Pressing Escape must always dismiss switcher without panic
    press(&mut rt, Key::Escape);
    assert!(!rt.state.switcher.is_active(), "Escape must cancel switcher");
    assert_state_invariants(&rt.state, "scenario_13 end");
}

#[test]
fn switcher_commit_handles_closed_tab_or_space_mid_switch() {
    // 1. Highlighted tab closed mid-switch -> SwitcherCommit must not panic and must settle cleanly.
    let (mut rt, replay, tabs) = make_app((1320.0, 860.0), three_open_tabs);
    let [_t1, t2, _t3] = [tabs[0], tabs[1], tabs[2]];
    press_ctrl_tab(&mut rt, false);
    rt.frame(HOLD_DELAY_SECS + 0.05);
    let highlighted = rt.state.switcher.selected_tab().expect("highlighted tab");
    assert_eq!(highlighted, t2);

    rt.state.close(highlighted);
    rt.frame(1.0 / 60.0);
    deliver(&mut rt, &replay, Event::SwitcherCommit);
    assert!(!rt.state.switcher.is_active(), "SwitcherCommit closes switcher even when target tab is gone");
    assert!(rt.state.b.tab(highlighted).is_none());
    assert!(rt.state.b.current().active.is_some_and(|id| rt.state.b.tab(id).is_some()));
    assert_state_invariants(&rt.state, "switcher commit after target tab closed");

    // 2. Active Space archived mid-switch -> SwitcherCommit settles cleanly without panic.
    let (mut rt2, replay2, _tabs2) = make_app((1320.0, 860.0), three_open_tabs);
    let sp = rt2.state.b.active_space;
    press_ctrl_tab(&mut rt2, false);
    rt2.frame(HOLD_DELAY_SECS + 0.05);
    assert!(rt2.state.switcher.is_active());

    rt2.state.archive_space(sp);
    rt2.frame(1.0 / 60.0);
    deliver(&mut rt2, &replay2, Event::SwitcherCommit);
    assert!(!rt2.state.switcher.is_active(), "SwitcherCommit closes switcher after Space archive");
    assert_ne!(rt2.state.b.active_space, sp);
    assert_state_invariants(&rt2.state, "switcher commit after space archived");
}
