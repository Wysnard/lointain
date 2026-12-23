//! One overlay at a time: the command bar, Find, a confirmation, the switcher, the tab menu and the
//! page menu replace each other and clean up after themselves, whatever order they open in.

use crate::common::*;
use lointain::state::{BarMode, State};
use lointain_engine::Event;
use lointain_engine::seam::{Command, Replay};
use rune::{Key, KeyEvent, Mods, Tx};

#[test]
fn modal_collision_matrix_enforces_exclusivity_and_cleanup() {
    use lointain_engine::PageContextMenu;

    let kinds = ["bar", "find", "confirm", "switcher", "tab_menu", "page_menu"];
    for a in kinds {
        for b in kinds {
            let (engine, replay) = Replay::shared(vec![]);
            let mut rt = main_runtime(
                |s| {
                    s.engine = engine;
                },
                (1320.0, 860.0),
            );
            let active_tab = rt.state.b.current().active.unwrap();
            let active_space = rt.state.b.active_space;

            let open_modal = |rt: &mut rune::Runtime<State>, name: &str, req: u64| {
                let mut tx = Tx::default();
                match name {
                    "bar" => rt.state.open_bar(BarMode::NewTab, &mut tx),
                    "find" => {
                        lointain::find::open(&mut rt.state, &mut tx);
                        rt.state.bar.query = rune::TextEdit::new("needle");
                        rt.frame(1.0 / 60.0);
                    }
                    "confirm" => {
                        let _ = rt.state.open_archive_space_popup(active_space, None, &mut tx);
                    }
                    "switcher" => {
                        lointain::switcher::step(&mut rt.state, false, &mut tx);
                        rt.frame(0.0);
                        rt.frame(0.25);
                    }
                    "tab_menu" => {
                        right_click_key(rt, &format!("tab-{}", active_tab.0));
                    }
                    "page_menu" => {
                        let ctx = PageContextMenu {
                            req,
                            tab: active_tab.0,
                            pos: [300.0, 200.0],
                            page_x: 300,
                            page_y: 200,
                            private: false,
                            can_back: false,
                            can_forward: false,
                            is_loading: false,
                            zoom_percent: 100,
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
                        };
                        let _ = rt.state.open_page_menu(ctx, &mut tx);
                    }
                    _ => unreachable!(),
                }
                rt.frame(1.0 / 60.0);
            };

            open_modal(&mut rt, a, 1);
            open_modal(&mut rt, b, 2);
            let s = &rt.state;
            let opened = match b {
                "bar" => s.bar.open && s.bar.mode == BarMode::NewTab,
                "find" => s.bar.open && s.bar.mode == BarMode::Find,
                "confirm" => s.confirm.is_some(),
                "switcher" => s.switcher.is_visible(),
                // A real right-click: with one of these open it lands on that overlay, not on the row.
                "tab_menu" => s.tab_menu.is_some() || matches!(a, "bar" | "find" | "switcher" | "tab_menu"),
                _ => s.page_menu.is_some(),
            };
            assert!(opened, "{a} -> {b}: {b} must open");
            assert_state_invariants(&rt.state, &format!("{a} -> {b}"));

            // If a was page_menu and b replaced it, CEF callback req=1 MUST have been cancelled.
            if a == "page_menu" {
                assert!(
                    replay.borrow().sent.iter().any(|c| matches!(c, Command::PageMenuCancel { req: 1 })),
                    "{a} -> {b}: must cancel previous CEF page menu req=1"
                );
            }
            // If a was find and b is not find, StopFinding MUST have been sent for active_tab.
            if a == "find" && b != "find" {
                assert!(
                    replay.borrow().sent.iter().any(|c| matches!(c, Command::StopFinding(t) if *t == active_tab.0)),
                    "{a} -> {b}: must stop Find highlights on tab {}",
                    active_tab.0
                );
            }
        }
    }
}

/// Scenario 8: Overlay z-order & mutual exclusion when Site Info, Command Bar, Confirm, and
/// Sidebar Toggle collide.
#[test]
fn scenario_08_overlay_z_order_and_modal_exclusivity() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    let mut tx = Tx::default();

    // Open Site Info, then open Command Bar (Cmd+T) -> Site Info must close
    rt.state.toggle_site_info(&mut tx);
    rt.frame(1.0 / 60.0);
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    assert!(rt.state.bar.open);
    assert!(rt.state.site_info.is_none(), "opening Command Bar must close Site Info");
    assert_state_invariants(&rt.state, "scenario_08 after bar");

    let sp = rt.state.b.active_space;
    assert!(rt.state.open_archive_space_popup(sp, None, &mut tx), "archive confirm popup opens");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.confirm.is_some());
    assert!(!rt.state.bar.open, "confirm popup must close command bar");
    assert_state_invariants(&rt.state, "scenario_08 after confirm");

    // Toggle sidebar while confirm is open, then Escape to dismiss
    send_key(&mut rt, Key::Command('s'), Mods { cmd: true, ..Mods::default() });
    press(&mut rt, Key::Escape);
    assert!(rt.state.confirm.is_none(), "Escape must dismiss confirm modal cleanly");
    assert_state_invariants(&rt.state, "scenario_08 end");
}

/// Scenario 10: Rapid multi-overlay teardown race (Find + Command Bar + Confirm + Link Preview + Close Tab).
#[test]
fn scenario_10_multi_overlay_teardown_race() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    let mut tx = Tx::default();

    // Open Find, then Confirm, then Link Preview
    send_key(&mut rt, Key::Command('f'), Mods { cmd: true, ..Mods::default() });
    assert!(rt.state.bar.open && rt.state.bar.mode == BarMode::Find);
    assert_state_invariants(&rt.state, "after find");

    let sp = rt.state.b.active_space;
    assert!(rt.state.open_archive_space_popup(sp, None, &mut tx), "archive confirm popup opens");
    rt.frame(1.0 / 60.0);
    assert_state_invariants(&rt.state, "after confirm");

    // Open Link Preview via real Event::LinkPreview and run rapid Cmd+T, Esc, Cmd+W, Shift+Cmd+T cascade
    let active = rt.state.b.current().active.unwrap();
    rt.state.on_engine(
        Event::LinkPreview { from: active.0, url: "https://example.com/article".into(), private: false },
        &mut tx,
    );
    rt.frame(1.0 / 60.0);
    assert!(rt.state.link_preview.is_some());
    assert_state_invariants(&rt.state, "after link_preview");

    for ev in [cmd('t'), KeyEvent { key: Key::Escape, mods: Mods::default() }, cmd('w'), cmd_shift('t')] {
        rt.key(ev);
        rt.frame(1.0 / 60.0);
        assert_state_invariants(&rt.state, "cascade");
    }

    // Verify dismissing a MoveBusy confirm quietly via real Ctrl+Tab switcher drains queued_moves
    // (previously stranded the queue across all 7 callers of dismiss_confirm_quiet!).
    let (s2, r2, _guard2) = replay_state();
    let mut rt2 = runtime_for(s2, (1320.0, 860.0));
    let sp2 = rt2.state.b.spaces[1].id;
    let sp2_name = rt2.state.b.space(sp2).unwrap().name.clone();
    rt2.state.open_tab("https://busy-a.example/");
    let tab_a = rt2.state.b.current().active.unwrap();
    rt2.state.open_tab("https://idle-b.example/");
    let tab_b = rt2.state.b.current().active.unwrap();
    rt2.frame(1.0 / 60.0);

    // Put tab_a behind a MoveBusy confirm and queue tab_b behind it
    rt2.state.confirm = Some(lointain::confirm::SpaceConfirm::MoveBusy {
        op: lointain::jars::MoveOp::Menu(tab_a, sp2),
        title: "Busy page".into(),
        dst: sp2_name,
        why: "typing".into(),
        others: 0,
    });
    rt2.state.queued_moves.push_back(lointain::jars::MoveOp::Menu(tab_b, sp2));

    // Trigger real Ctrl+Tab switcher from page focus (calls dismiss_confirm_quiet()):
    // 1) While switcher is held active, poll_pending_move must NOT interrupt it with a new modal.
    // 2) Once switcher closes (Escape), poll_pending_move must drain queued_moves so tab_b moves.
    r2.borrow_mut().deliver(Event::SwitcherStep { reverse: false });
    for _ in 0..15 {
        rt2.frame(0.02);
    }
    assert!(rt2.state.confirm.is_none(), "Ctrl+Tab switcher dismissed MoveBusy confirm");
    assert!(rt2.state.switcher.is_active(), "queued_moves must not interrupt an active Ctrl+Tab switcher");
    press(&mut rt2, Key::Escape);
    for _ in 0..4 {
        rt2.frame(1.0 / 60.0);
    }
    assert!(rt2.state.queued_moves.is_empty(), "poll_pending_move must drain queued_moves once switcher closes");
    // Answer AskBusy for tab_b if asked, and confirm tab_b moves to sp2
    let tab_b_req = {
        r2.borrow().sent.iter().rev().find_map(|c| match c {
            Command::AskBusy { tab: k, req } if *k == tab_b.0 => Some(*req),
            _ => None,
        })
    };
    if let Some(req) = tab_b_req {
        r2.borrow_mut().deliver(Event::Busy { tab: tab_b.0, req, busy: false });
        for _ in 0..4 {
            rt2.frame(1.0 / 60.0);
        }
    }
    assert_eq!(rt2.state.b.tab(tab_b).unwrap().space, sp2, "queued tab_b move must complete after Ctrl+Tab closes");
    assert_state_invariants(&rt2.state, "scenario_10 ctrl+tab queued_moves drained");

    // Verify another active confirmation (e.g. Archive) while queued_moves is non-empty does not spin idle frames
    let mut tx2 = Tx::default();
    let sp1 = rt2.state.b.spaces[0].id;
    assert!(rt2.state.open_archive_space_popup(sp1, None, &mut tx2));
    rt2.state.queued_moves.push_back(lointain::jars::MoveOp::Menu(tab_a, sp2));
    rt2.frame(1.0 / 60.0);
    let r_before = redraws();
    for _ in 0..10 {
        rt2.frame(1.0 / 60.0);
    }
    assert_eq!(redraws(), r_before, "idle frames with an unrelated confirm + queued_moves must not spin redraws");

    // Verify pressing Cmd+T and typing while a queued move is pending does NOT hijack the Command Bar
    rt2.state.dismiss_confirm_quiet();
    send_key(&mut rt2, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    type_text(&mut rt2, "git");
    for _ in 0..5 {
        rt2.frame(1.0 / 60.0);
    }
    assert!(rt2.state.bar.open, "queued_moves must not close or hijack an open Command Bar");
    assert_eq!(rt2.state.bar.query.text, "git", "typed Command Bar query must remain intact");
    assert!(rt2.state.confirm.is_none(), "MoveBusy must not pop over an open Command Bar");
    press(&mut rt2, Key::Escape);
    for _ in 0..4 {
        rt2.frame(1.0 / 60.0);
    }
    assert!(rt2.state.queued_moves.is_empty(), "queued_moves must drain once Command Bar closes");
    assert_state_invariants(&rt2.state, "scenario_10 cmd+t bar not hijacked");
}
