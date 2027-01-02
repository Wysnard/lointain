//! Focused native regression tests for hidden-sidebar auto-reveal ("peek") in focused mode:
//! - 190ms outer 7pt edge dwell reveal, early-leave cancel, 310ms leave hide, and cancel on
//!   re-entering card, outer edge, or title-strip toggle button
//! - Unchanged 38pt focused title strip and page / CEF window geometry (single & split) on both
//!   left and right sidebar configurations, including custom `theme.layout.sidebar_width`
//! - Immediate hide on tab selection, Escape (Rune & CEF `PeekSignal::Escape`), outside page click
//!   (inline & `PeekSignal::OutsidePress`), command bar open, and window/app blur
//! - No accidental reveal while dragging / holding mouse button / resizing split divider
//! - Stays open for sidebar interactions (Space switch, Space overflow, drag/drop, `tab_menu`,
//!   Snapshot 02 `hover_preview`, Appearance, Site Info, inline folder editor) and obeys nested
//!   Escape priorities
//! - `⌘S` and `strip-sidebar` button pin from peek into ordinary docked layout, toggle otherwise
//! - Private Night solid surface + text-only preview + clean end-private teardown, Air frost +
//!   reduced transparency, reduced motion + accessibility labels/expanded state
//! - Zero persistent polling, zero idle redraws, and zero idle host calls in both focused & peek

use std::cell::RefCell;
use std::rc::Rc;

use lointain::copy_hint::{DOMAIN_KEY, TOOLTIP_KEY};
use lointain::hover_preview::PreviewTarget;
use lointain::sidebar_peek::{
    BOTTOM_INSET, CARD_RADIUS, EDGE_WIDTH, HIDE_DELAY_SECS, Phase, REVEAL_DELAY_SECS, SIDE_INSET, TOP_INSET,
    card_rect, palette,
};
use lointain::state::State;
use lointain_core::{Section, Side};
use lointain_engine::seam::{Host, Replay, Step, World};
use lointain_engine::{Event, PeekSignal};
use rune::{App, Env, Key, Mods, Runtime};

use crate::common::{assert_state_invariants, has_key, send_key};

fn runtime_with(size: (f32, f32), env: Env, tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(vec![Step::Got(Event::Ready)]);
    replay.borrow_mut().world = World {
        window_frame: Some([0.0, 0.0, size.0 as f64, size.1 as f64]),
        ..World::default()
    };
    let mut s = State::demo();
    s.engine = engine;
    s.bar_inline = true;
    s.sidebar = false;
    s.sidebar_shown = 0.0;
    tweak(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime(size, env);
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

fn click_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key);
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

fn step_ms(rt: &mut Runtime<State>, ms: u32) {
    let steps = (ms / 16).max(1);
    let dt = (ms as f64 / 1000.0) / steps as f64;
    for _ in 0..steps {
        rt.frame(dt);
    }
}

type ShowSnapshot = (Option<u64>, [f64; 4], Option<(u64, [f64; 4])>);

fn latest_show(replay: &Rc<RefCell<Replay>>) -> Option<ShowSnapshot> {
    replay.borrow().host.iter().rev().find_map(|h| match h {
        Host::Show(id, rect, partner) => Some((id.map(|k| k.tab().map_or(0, |t| t.0)), *rect, partner.map(|(k, r)| (k.tab().map_or(0, |t| t.0), r)))),
        _ => None,
    })
}

fn latest_peek_zone(replay: &Rc<RefCell<Replay>>) -> Option<lointain_engine::PeekZone> {
    replay
        .borrow()
        .host
        .iter()
        .rev()
        .find_map(|h| match h {
            Host::PeekZone(z) => Some(*z),
            _ => None,
        })
        .flatten()
}

#[test]
fn edge_dwell_190ms_reveals_and_early_leave_cancels() {
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |_| {});
    assert!(!rt.state.peek.is_visible());
    assert!(!has_key(&rt, "sidebar-peek"));

    // Hover outer 7pt edge (x = 3, y = 300), leave after 120ms (< 190ms) -> must NOT reveal.
    rt.pointer_move(3.0, 300.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.peek.is_pending_reveal());
    step_ms(&mut rt, 120);
    assert!(!rt.state.peek.is_visible(), "must stay hidden before 190ms");

    rt.pointer_move(400.0, 300.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.peek.phase, Phase::Hidden);
    step_ms(&mut rt, 150);
    assert!(!rt.state.peek.is_visible(), "leaving before 190ms must cancel reveal");

    // Re-enter outer 7pt edge and dwell >= 190ms -> reveals floating peek card.
    rt.pointer_move(3.0, 300.0);
    rt.frame(1.0 / 60.0);
    step_ms(&mut rt, 150);
    assert!(!rt.state.peek.is_visible(), "still hidden at 150ms");
    step_ms(&mut rt, 60);
    assert!(rt.state.peek.is_visible(), "must reveal after 190ms dwell");
    assert!(has_key(&rt, "sidebar-peek"));
    assert_eq!(EDGE_WIDTH, 7.0);
    assert!((REVEAL_DELAY_SECS - 0.190).abs() < 1e-6);
}

#[test]
fn leave_delay_310ms_hides_and_reenter_card_edge_or_toggle_cancels() {
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |_| {});

    // Reveal via 7pt edge dwell and let the 190ms enter spring settle.
    rt.pointer_move(3.0, 300.0);
    step_ms(&mut rt, 420);
    assert!(rt.state.peek.is_visible());

    // Move into card, then leave to page -> starts 310ms hide delay.
    rt.pointer_move(120.0, 300.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.peek.in_card);

    rt.pointer_move(500.0, 300.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.peek.is_pending_hide());

    // Still visible at 240ms; re-entering card cancels hide.
    step_ms(&mut rt, 240);
    assert!(rt.state.peek.is_visible(), "must stay visible before 310ms");
    rt.pointer_move(120.0, 300.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.peek.phase, Phase::Visible);
    step_ms(&mut rt, 400);
    assert!(rt.state.peek.is_visible(), "re-entering card must cancel hide");

    // Leave again, re-enter outer 7pt edge before 310ms -> cancels hide.
    rt.pointer_move(500.0, 300.0);
    rt.frame(1.0 / 60.0);
    step_ms(&mut rt, 180);
    rt.pointer_move(2.0, 300.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.peek.phase, Phase::Visible);
    step_ms(&mut rt, 400);
    assert!(rt.state.peek.is_visible(), "re-entering outer 7pt edge must cancel hide");

    // Leave again, re-enter focused title-strip sidebar toggle button before 310ms -> cancels hide.
    rt.pointer_move(500.0, 300.0);
    rt.frame(1.0 / 60.0);
    step_ms(&mut rt, 180);
    let tr = rect_of(&rt, "strip-sidebar");
    rt.pointer_move(tr[0] + tr[2] * 0.5, tr[1] + tr[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.peek.phase, Phase::Visible);
    step_ms(&mut rt, 400);
    assert!(rt.state.peek.is_visible(), "hovering strip-sidebar button must cancel hide");

    // Finally leave to page and wait past 310ms -> hides cleanly.
    rt.pointer_move(500.0, 300.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.peek.is_pending_hide());
    step_ms(&mut rt, 350);
    assert_eq!(rt.state.peek.phase, Phase::Hidden);
    assert!(!has_key(&rt, "sidebar-peek"));
    assert!((HIDE_DELAY_SECS - 0.310).abs() < 1e-6);
}

#[test]
fn geometry_single_and_split_unchanged_while_peeking_on_left_and_right() {
    for (side, expected_x, edge_x) in [("left", 6.0_f32, 3.0_f32), ("right", 1022.0_f32, 1277.0_f32)] {
        // 1. Single-page focused mode
        let (mut rt, replay) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
            let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str(side.into()));
        });
        let strip_before = rect_of(&rt, "collapsed-strip");
        let page_before = rt.state.slot.expect("page slot laid out");
        let cef_before = latest_show(&replay);
        assert!((strip_before[3] - 38.0).abs() < 0.5);

        // Reveal via edge hover on configured side and settle enter spring.
        rt.pointer_move(edge_x, 300.0);
        step_ms(&mut rt, 800);
        assert!(rt.state.peek.is_visible(), "side={side} must reveal");

        let strip_during = rect_of(&rt, "collapsed-strip");
        let page_during = rt.state.slot.expect("page slot laid out");
        let cef_during = latest_show(&replay);
        let peek_rect = rect_of(&rt, "sidebar-peek");

        assert_eq!(strip_before, strip_during, "focused title strip must not shift on {side}");
        assert_eq!(page_before, page_during, "page slot geometry must not shift on {side}");
        assert_eq!(cef_before, cef_during, "CEF Host::Show geometry must not shift on {side}");
        assert_eq!(peek_rect, [expected_x, TOP_INSET, 252.0, 1024.0 - TOP_INSET - BOTTOM_INSET]);
        assert!(!has_key(&rt, "sidebar-toggle"), "peek card must omit duplicate top bar");

        let zone = latest_peek_zone(&replay).expect("Host::PeekZone emitted while hidden");
        assert_eq!(zone.card, Some(peek_rect.map(f64::from)));
        let want_edge_x = if side == "right" { 1280.0 - EDGE_WIDTH as f64 } else { 0.0 };
        assert_eq!(zone.edge[0], want_edge_x);
        assert_eq!(zone.edge[2], EDGE_WIDTH as f64);

        // 2. Split view focused mode
        let (mut rt_split, replay_split) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
            let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str(side.into()));
            let tabs: Vec<_> = s.b.current().ordered().collect();
            s.b.split(tabs[3], tabs[1], Side::Right).unwrap();
        });
        let split_strip_before = rect_of(&rt_split, "collapsed-strip");
        let split_page_before = rt_split.state.slot.expect("split page slot laid out");
        let split_cef_before = latest_show(&replay_split);
        assert!(
            split_cef_before.is_some_and(|(_, _, partner)| partner.is_some()),
            "split view must place both CEF panes"
        );

        rt_split.pointer_move(edge_x, 300.0);
        step_ms(&mut rt_split, 800);
        assert!(rt_split.state.peek.is_visible(), "split side={side} must reveal");

        assert_eq!(split_strip_before, rect_of(&rt_split, "collapsed-strip"));
        assert_eq!(split_page_before, rt_split.state.slot.expect("split page slot laid out"));
        assert_eq!(split_cef_before, latest_show(&replay_split));
        assert_eq!(rect_of(&rt_split, "sidebar-peek")[0], expected_x);
    }

    // Custom theme sidebar_width is respected.
    assert_eq!(card_rect(1280.0, 1024.0, 280.0, false), [SIDE_INSET, TOP_INSET, 280.0, 979.0]);
    assert_eq!(card_rect(1280.0, 1024.0, 280.0, true), [994.0, TOP_INSET, 280.0, 979.0]);
    assert_eq!(CARD_RADIUS, 13.0);
}

#[test]
fn immediate_hide_on_tab_select_escape_page_click_bar_and_blur() {
    // 1. Tab selection immediately hides peek.
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        s.peek.show_sticky();
    });
    let other = rt
        .state
        .b
        .current()
        .tabs
        .iter()
        .copied()
        .find(|&id| Some(id) != rt.state.b.current().active)
        .unwrap();
    click_key(&mut rt, &format!("tab-{}", other.0));
    assert_eq!(rt.state.b.current().active, Some(other));
    assert!(!rt.state.peek.is_visible(), "selecting a tab must hide peek immediately");

    // 2. Escape immediately hides peek (both Rune key and CEF PeekSignal::Escape).
    let (mut rt, replay) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        s.peek.show_sticky();
    });
    send_key(&mut rt, Key::Escape, Mods::default());
    assert!(!rt.state.peek.is_visible(), "Escape must hide peek immediately");

    rt.state.peek.show_sticky();
    rt.frame(1.0 / 60.0);
    replay.borrow_mut().deliver(Event::Peek(PeekSignal::Escape));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.peek.is_visible(), "CEF PeekSignal::Escape must hide peek immediately");

    // 3. Page click immediately hides peek (inline pointer_down AND PeekSignal::OutsidePress).
    let (mut rt, replay) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        s.peek.show_sticky();
    });
    rt.pointer_move(700.0, 500.0);
    rt.pointer_down(700.0, 500.0);
    rt.pointer_up(700.0, 500.0);
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.peek.is_visible(), "clicking page inline must hide peek immediately");

    rt.state.peek.show_sticky();
    rt.frame(1.0 / 60.0);
    replay.borrow_mut().deliver(Event::Peek(PeekSignal::OutsidePress));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.peek.is_visible(), "CEF OutsidePress must hide peek immediately");

    // 4. Opening command bar (⌘T) hides peek immediately.
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        s.peek.show_sticky();
    });
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    assert!(rt.state.bar.open);
    assert!(!rt.state.peek.is_visible(), "opening command bar must hide peek");

    // 5. Losing app focus hides peek immediately.
    let (mut rt, replay) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        s.peek.show_sticky();
    });
    replay.borrow_mut().world.app_active = false;
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.peek.is_visible(), "app deactivation must hide peek immediately");
}

#[test]
fn no_accidental_reveal_while_dragging_or_holding_button() {
    // 1. Sweeping onto the 7pt edge while holding the primary mouse button (e.g. text selection drag)
    //    must NEVER reveal peek.
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |_| {});
    rt.pointer_move(500.0, 300.0);
    rt.pointer_down(500.0, 300.0);
    rt.pointer_move(3.0, 300.0);
    step_ms(&mut rt, 300);
    assert!(!rt.state.peek.is_visible(), "held mouse button sweep onto edge must not reveal");
    assert_eq!(rt.state.peek.phase, Phase::Hidden);
    rt.pointer_up(3.0, 300.0);
    rt.frame(1.0 / 60.0);

    // 2. Active split divider drag suppresses reveal.
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        s.divider_held = true;
    });
    rt.pointer_move(3.0, 300.0);
    step_ms(&mut rt, 300);
    assert!(!rt.state.peek.is_visible(), "divider_held must suppress reveal");

    // 3. Active tab/folder/history drag suppresses reveal.
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        let t = s.b.current().tabs[0];
        s.drag = Some(lointain::drag::Drag::at(t, lointain::drag::Spot::Gap { pinned: false, gap: 0 }));
    });
    rt.pointer_move(3.0, 300.0);
    step_ms(&mut rt, 300);
    assert!(!rt.state.peek.is_visible(), "active drag must suppress reveal");
}

#[test]
fn keeps_open_during_sidebar_interactions_drag_space_overflow_and_overlays() {
    // 1. Active sidebar tab drag keeps peek open even if pointer leaves card.
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        s.peek.show_sticky();
    });
    rt.pointer_move(120.0, 300.0);
    rt.frame(1.0 / 60.0);
    let t = rt.state.b.current().tabs[1];
    rt.state.drag = Some(lointain::drag::Drag::at(t, lointain::drag::Spot::Gap { pinned: false, gap: 0 }));
    rt.pointer_move(500.0, 300.0);
    step_ms(&mut rt, 450);
    assert!(rt.state.peek.is_visible(), "active drag must hold peek open");

    // 2. Tab context menu keeps peek open even if pointer moves onto menu outside card.
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        s.peek.show_sticky();
    });
    rt.pointer_move(120.0, 300.0);
    rt.frame(1.0 / 60.0);
    let target = rt.state.b.current().tabs[1];
    rt.state.open_tab_menu_at(
        target,
        lointain::tab_menu::Section::Root,
        [16.0, 300.0, 232.0, 34.0],
        format!("tab-{}", target.0),
        false,
    );
    rt.pointer_move(320.0, 320.0);
    step_ms(&mut rt, 450);
    assert!(rt.state.peek.is_visible(), "tab_menu must hold peek open");
    assert!(rt.state.tab_menu.is_some());

    // 3. Snapshot 02 (hover_preview) keeps peek open and anchors cleanly outside peek card on both sides.
    for side in ["left", "right"] {
        let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
            let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str(side.into()));
            s.peek.show_sticky();
        });
        rt.pointer_move(if side == "right" { 1140.0 } else { 120.0 }, 300.0);
        rt.frame(1.0 / 60.0);
        let bg = rt
            .state
            .b
            .current()
            .tabs
            .iter()
            .copied()
            .find(|&id| Some(id) != rt.state.b.current().active)
            .unwrap();
        let anchor = if side == "right" { [1038.0, 360.0, 232.0, 34.0] } else { [16.0, 360.0, 232.0, 34.0] };
        rt.state.hover_preview.show_at(PreviewTarget::Tab(bg), bg, anchor);
        rt.pointer_move(640.0, 400.0);
        step_ms(&mut rt, 450);
        assert!(rt.state.peek.is_visible(), "Snapshot 02 preview must hold peek open on {side}");
        let peek_r = rect_of(&rt, "sidebar-peek");
        let prev_r = rect_of(&rt, "hover-preview");
        if side == "left" {
            assert!(prev_r[0] >= peek_r[0] + peek_r[2], "left Snapshot 02 must not overlap peek card");
        } else {
            assert!(prev_r[0] + prev_r[2] <= peek_r[0], "right Snapshot 02 must not overlap peek card");
        }
    }

    // 4. The Space's menu opens inside peek without docking the sidebar, and keeps peek open.
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        s.peek.show_sticky();
    });
    rt.pointer_move(120.0, 300.0);
    rt.frame(1.0 / 60.0);
    click_key(&mut rt, "space-name");
    assert!(rt.state.tab_menu.is_some());
    assert!(!rt.state.sidebar, "the Space's menu inside peek must not dock sidebar");
    assert!(rt.state.peek.is_visible());
    rt.pointer_move(600.0, 400.0);
    step_ms(&mut rt, 450);
    assert!(rt.state.peek.is_visible(), "an open Space menu must hold peek open");

    // 5. Clicking a Space dot inside peek switches Space and stays open even when CEF emits PageFocused.
    let (mut rt, replay) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        s.peek.show_sticky();
    });
    rt.pointer_move(120.0, 300.0);
    rt.frame(1.0 / 60.0);
    let work_id = rt.state.b.spaces[1].id;
    click_key(&mut rt, &format!("space-{}", work_id.0));
    assert_eq!(rt.state.b.active_space, work_id);
    if let Some(active) = rt.state.b.current().active {
        replay.borrow_mut().world.key_page = Some(active.into());
        replay.borrow_mut().deliver(Event::PageFocused(active.into()));
        rt.frame(1.0 / 60.0);
    }
    assert!(
        rt.state.peek.is_visible(),
        "switching Space inside peek must keep peek open while pointer is inside card"
    );

    // 6. Space overflow chevrons work inside peek without hiding peek.
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        for name in ["Reading", "Studio", "Kyoto", "Garden", "Music", "Writing"] {
            let _ = s.b.new_space(name);
        }
        s.peek.show_sticky();
    });
    rt.pointer_move(120.0, 900.0);
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, "spaces-next"));
    click_key(&mut rt, "spaces-next");
    assert!(rt.state.spaces_footer.scroll.first > 0);
    assert!(rt.state.peek.is_visible(), "Space overflow chevron click must keep peek open");
}

#[test]
fn nested_escape_priorities_inside_peek_including_cef_escape_signal() {
    // 1. tab_menu submenu -> root -> peek
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        s.peek.show_sticky();
        let target = s.b.current().tabs[1];
        s.open_tab_menu_at(
            target,
            lointain::tab_menu::Section::MoveToSpace,
            [16.0, 300.0, 232.0, 34.0],
            format!("tab-{}", target.0),
            true,
        );
    });
    send_key(&mut rt, Key::Escape, Mods::default());
    assert!(matches!(rt.state.tab_menu.as_ref().map(|m| m.section), Some(lointain::tab_menu::Section::Root)));
    assert!(rt.state.peek.is_visible());

    send_key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.tab_menu.is_none());
    assert!(rt.state.peek.is_visible(), "closing tab_menu must leave peek open");

    send_key(&mut rt, Key::Escape, Mods::default());
    assert!(!rt.state.peek.is_visible(), "third Escape closes peek");

    // 2. appearance custom picker -> popover -> peek (via CEF PeekSignal::Escape)
    let (mut rt, replay) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        s.peek.show_sticky();
        let id = s.b.active_space;
        s.open_space_menu_at(id, [16.0, 99.0, 220.0, 22.0], "space-name", false);
        let sp = s.b.active_space;
        s.appearance.open = true;
        s.appearance.space = Some(sp);
    });
    replay.borrow_mut().deliver(Event::Peek(PeekSignal::Escape));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.appearance.open);
    assert!(rt.state.tab_menu.is_some());
    assert!(rt.state.peek.is_visible());

    replay.borrow_mut().deliver(Event::Peek(PeekSignal::Escape));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.tab_menu.is_some());
    assert!(rt.state.peek.is_visible());

    replay.borrow_mut().deliver(Event::Peek(PeekSignal::Escape));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.peek.is_visible());

    // 3. site_info -> peek (opened by clicking the address pill's site-info-button inside peek)
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        if let Some(active) = s.b.current().active {
            s.pages.set_secure(active, true);
        }
        s.peek.show_sticky();
    });
    click_key(&mut rt, "site-info-button");
    assert!(rt.state.site_info.is_some());
    assert!(rt.state.peek.is_visible());
    send_key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.site_info.is_none());
    assert!(rt.state.peek.is_visible());
    send_key(&mut rt, Key::Escape, Mods::default());
    assert!(!rt.state.peek.is_visible());

    // 4. folder_editor -> peek
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        s.peek.show_sticky();
        s.folder_editor = Some(lointain::state::FolderEditor {
            space: s.b.active_space,
            folder: None,
            section: Section::Regular,
            initial_tabs: vec![],
            input: rune::TextEdit::new("Research"),
            error: None,
        });
    });
    send_key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.folder_editor.is_none());
    assert!(rt.state.peek.is_visible());
    send_key(&mut rt, Key::Escape, Mods::default());
    assert!(!rt.state.peek.is_visible());

    // 5. hover_preview -> peek
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        s.peek.show_sticky();
        let bg = s
            .b
            .current()
            .tabs
            .iter()
            .copied()
            .find(|&id| Some(id) != s.b.current().active)
            .unwrap();
        s.hover_preview.show_at(PreviewTarget::Tab(bg), bg, [16.0, 340.0, 232.0, 34.0]);
    });
    send_key(&mut rt, Key::Escape, Mods::default());
    assert!(!rt.state.hover_preview.is_visible());
    assert!(rt.state.peek.is_visible());
    send_key(&mut rt, Key::Escape, Mods::default());
    assert!(!rt.state.peek.is_visible());
}

#[test]
fn cmd_s_and_strip_button_pin_from_peek_and_toggle_otherwise() {
    // 1. ⌘S pins from peek into ordinary docked layout.
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        s.peek.show_sticky();
    });
    send_key(&mut rt, Key::Command('s'), Mods { cmd: true, ..Mods::default() });
    assert!(rt.state.sidebar, "⌘S while peeking must pin into docked layout");
    assert!(!rt.state.peek.is_visible());

    // Pressing ⌘S again hides normally.
    send_key(&mut rt, Key::Command('s'), Mods { cmd: true, ..Mods::default() });
    assert!(!rt.state.sidebar);
    assert!(!rt.state.peek.is_visible());

    // Pressing ⌘S when hidden (not peeking) shows normally.
    send_key(&mut rt, Key::Command('s'), Mods { cmd: true, ..Mods::default() });
    assert!(rt.state.sidebar);

    // 2. Clicking `strip-sidebar` while peeking pins into ordinary docked layout.
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        s.peek.show_sticky();
    });
    click_key(&mut rt, "strip-sidebar");
    assert!(rt.state.sidebar, "clicking strip-sidebar while peeking must pin");
    assert!(!rt.state.peek.is_visible());

    // Clicking `strip-sidebar` when hidden (not peeking) opens docked sidebar normally.
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |_| {});
    click_key(&mut rt, "strip-sidebar");
    assert!(rt.state.sidebar);
    assert!(!rt.state.peek.is_visible());
}

#[test]
fn private_night_solid_surface_text_only_preview_and_end_private_cleanup() {
    let (mut rt, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |s| {
        let (priv_sp, _) = s.b.open_private("Private");
        let p = s.b.new_tab(priv_sp, "https://duckduckgo.com").unwrap();
        let _ = s.b.new_tab(priv_sp, "https://www.eff.org");
        let _ = s.b.select_tab(p);
        s.peek.show_sticky();
    });

    // Private Night palette must be solid (zero frost, alpha 1.0).
    let l = lointain::view::look(&rt.state);
    let pal = palette(&rt.state, &l, false);
    assert!(!pal.frost, "Private Night peek card must never be frosted");
    assert!((pal.bg.a - 1.0).abs() < 1e-6, "Private Night peek card must be solid opaque");

    // Snapshot 02 in Private Night while peeking remains strictly text-only.
    let bg = rt
        .state
        .b
        .current()
        .tabs
        .iter()
        .copied()
        .find(|&id| Some(id) != rt.state.b.current().active)
        .unwrap();
    rt.update(|s, _| {
        s.hover_preview
            .show_at(PreviewTarget::Tab(bg), bg, [16.0, 260.0, 232.0, 34.0]);
    });
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, "hover-preview"));
    assert!(!has_key(&rt, "hover-preview-shot"), "Private Night preview must stay text-only");

    // Ending private browsing hides peek cleanly.
    rt.state.end_private();
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.b.in_private());
    assert!(!rt.state.peek.is_visible(), "ending private browsing must hide peek");

    // Air light mode: frosted normally, solid opaque under reduced_transparency.
    let (rt_air, _) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |_| {});
    let l_air = lointain::view::look(&rt_air.state);
    let pal_frost = palette(&rt_air.state, &l_air, false);
    let pal_opaque = palette(&rt_air.state, &l_air, true);
    assert!(pal_frost.frost);
    assert!(!pal_opaque.frost);
    assert!((pal_opaque.bg.a - 1.0).abs() < 1e-6);
}

#[test]
fn reduced_motion_accessibility_and_native_seam_signals() {
    let (mut rt, replay) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |_| {});
    rt.set_system_reduced_motion(true);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.peek.reduced_motion.get());

    // Hidden state accessibility label on strip-sidebar.
    let btn_hidden = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("strip-sidebar"))
        .unwrap();
    assert_eq!(btn_hidden.label.as_deref(), Some("Show sidebar"));

    // Drive complete lifecycle through native AppKit seam `Event::Peek(PeekSignal)`.
    replay.borrow_mut().deliver(Event::Peek(PeekSignal::EdgeEnter));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.peek.is_pending_reveal());
    step_ms(&mut rt, 210);
    assert!(rt.state.peek.is_visible());

    let btn_peeking = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("strip-sidebar"))
        .unwrap();
    assert_eq!(btn_peeking.label.as_deref(), Some("Pin sidebar"));

    let peek_el = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("sidebar-peek"))
        .unwrap();
    assert_eq!(peek_el.label.as_deref(), Some("Sidebar"));

    replay.borrow_mut().deliver(Event::Peek(PeekSignal::CardEnter));
    rt.frame(1.0 / 60.0);
    replay.borrow_mut().deliver(Event::Peek(PeekSignal::EdgeLeave));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.peek.is_visible());

    replay.borrow_mut().deliver(Event::Peek(PeekSignal::CardLeave));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.peek.is_pending_hide());
    step_ms(&mut rt, 340);
    assert_eq!(rt.state.peek.phase, Phase::Hidden);
}

#[test]
fn zero_persistent_polling_and_idle_redraws_in_focused_and_peeking_states() {
    // 1. Focused mode (sidebar hidden): 120 idle frames -> 0 redraws, 0 commands, 0 host calls.
    let (mut rt, replay) = runtime_with((1280.0, 1024.0), Env::new(true, 1.0), |_| {});
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
    let host_before = replay.borrow().host.len();
    let cmds_before = replay.borrow().sent.len();
    let mut redraws = 0u32;
    for _ in 0..120 {
        if rt.frame(1.0 / 60.0) {
            redraws += 1;
        }
    }
    assert_eq!(redraws, 0, "focused mode must do 0 idle redraws");
    assert_eq!(replay.borrow().host.len(), host_before, "focused mode must send 0 idle host calls");
    assert_eq!(replay.borrow().sent.len(), cmds_before, "focused mode must send 0 idle commands");

    // 2. Peeking sidebar open & settled: 120 idle frames -> 0 redraws, 0 commands, 0 host calls.
    rt.state.peek.show_sticky();
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    let host_before = replay.borrow().host.len();
    let cmds_before = replay.borrow().sent.len();
    let mut redraws = 0u32;
    for _ in 0..120 {
        if rt.frame(1.0 / 60.0) {
            redraws += 1;
        }
    }
    assert_eq!(redraws, 0, "settled peek sidebar must do 0 idle redraws");
    assert_eq!(replay.borrow().host.len(), host_before, "settled peek sidebar must send 0 idle host calls");
    assert_eq!(replay.borrow().sent.len(), cmds_before, "settled peek sidebar must send 0 idle commands");
}

/// Scenario 19: the peek card, a tab's hover preview and the copy hint are on screen when ⌘S pins
/// the peek or hides the docked sidebar; none stays behind.
#[test]
fn scenario_19_sidebar_peek_hover_and_copy_hint_trap() {
    let hover = |rt: &mut Runtime<State>, key: &str| {
        let r = rect_of(rt, key);
        rt.pointer_move(r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        rt.frame(1.0 / 60.0);
        step_ms(rt, 900);
    };
    let nothing_left = |rt: &Runtime<State>, when: &str| {
        assert!(!rt.state.peek.is_visible() && !has_key(rt, "sidebar-peek"), "{when}: peek stays");
        assert!(!rt.state.hover_preview.is_visible() && !has_key(rt, "hover-preview"), "{when}: hover preview stays");
        assert!(!rt.state.copy_hint.is_visible() && !has_key(rt, TOOLTIP_KEY), "{when}: copy hint stays");
        assert_state_invariants(&rt.state, when);
    };
    for over in ["tab row", "address"] {
        for docked in [false, true] {
            let when = format!("{over}, docked={docked}");
            let (mut rt, _) = runtime_with((1320.0, 860.0), Env::new(true, 1.0), |s| {
                if docked {
                    s.sidebar = true;
                    s.sidebar_shown = 1.0;
                }
            });
            if !docked {
                rt.pointer_move(3.0, 300.0);
                rt.frame(1.0 / 60.0);
                step_ms(&mut rt, 600);
                assert!(rt.state.peek.is_visible() && has_key(&rt, "sidebar-peek"), "{when}: the edge brings the peek");
            }
            if over == "tab row" {
                let space = rt.state.b.current();
                let row = space.tabs.iter().copied().find(|t| Some(*t) != space.active).unwrap();
                hover(&mut rt, &format!("tab-{}", row.0));
                assert!(rt.state.hover_preview.is_visible() && has_key(&rt, "hover-preview"), "{when}: the preview shows");
            } else {
                hover(&mut rt, DOMAIN_KEY);
                assert!(rt.state.copy_hint.is_visible() && has_key(&rt, TOOLTIP_KEY), "{when}: the hint shows");
            }
            assert_eq!(rt.state.peek.is_visible(), !docked, "{when}: the peek is still there beside it");

            send_key(&mut rt, Key::Command('s'), Mods { cmd: true, ..Mods::default() });
            assert_eq!(rt.state.sidebar, !docked, "{when}: ⌘S pins the peek, hides the docked sidebar");
            nothing_left(&rt, &format!("{when}, at once"));
            rt.pointer_move(1000.0, 400.0);
            rt.frame(1.0 / 60.0);
            step_ms(&mut rt, 1000);
            nothing_left(&rt, &format!("{when}, pointer away"));
        }
    }
}
