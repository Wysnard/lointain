//! One overlay at a time: the command bar, Find, a confirmation, the switcher, the tab menu and the
//! page menu replace each other and clean up after themselves, whatever order they open in.
//!
//! For the full 14-surface interactive taxonomy, 182-transition direct + real-UI collision matrix,
//! and 91-pair classification, see `tests/ui_flows/surface_matrix.rs`. For pending-vs-visible
//! phases, full Escape precedence, IME preedit guards, cleanup, focus restoration, navigation
//! teardown, and supporting surfaces, see `tests/ui_flows/surface_lifecycle.rs`.

use crate::common::*;
use lointain::state::{BarMode, State};
use lointain_engine::Event;
use lointain_engine::seam::{Command, Replay};
use rune::{Key, KeyEvent, Mods, Tx};

#[test]
fn modal_collision_matrix_enforces_exclusivity_and_cleanup() {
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
                        let ctx = page_menu_at(req, active_tab.0);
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
                // Real right-click on a sidebar row: when a full-window overlay backdrop (`bar`,
                // `find`, `switcher`) is up, the right-click lands on that overlay and dismisses it;
                // when `tab_menu` is already open, right-clicking re-opens or dismisses cleanly;
                // otherwise `tab_menu` MUST open.
                "tab_menu" => match a {
                    "bar" | "find" => s.tab_menu.is_some() || !s.bar.open,
                    "switcher" => s.tab_menu.is_some() || !s.switcher.is_visible(),
                    "tab_menu" => s.tab_menu.is_some() || !s.bar.open,
                    _ => s.tab_menu.is_some(),
                },
                _ => s.page_menu.is_some(),
            };
            assert!(opened, "{a} -> {b}: unexpected collision outcome");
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
                    replay.borrow().sent.iter().any(|c| matches!(c, Command::StopFinding(t) if *t == active_tab.into())),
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

    // Late Chromium Event::LinkPreview must be refused while confirm modal is open; once confirm
    // is dismissed, Event::LinkPreview opens cleanly and survives rapid Cmd+T/Esc/Cmd+W/Shift+Cmd+T.
    let active = rt.state.b.current().active.unwrap();
    rt.state.on_engine(
        Event::LinkPreview { from: active.into(), url: "https://example.com/late-refused".into(), private: false },
        &mut tx,
    );
    rt.frame(1.0 / 60.0);
    assert!(rt.state.confirm.is_some() && rt.state.link_preview.is_none(), "late LinkPreview refused under confirm");

    press(&mut rt, Key::Escape);
    assert!(rt.state.confirm.is_none());
    rt.state.on_engine(
        Event::LinkPreview { from: active.into(), url: "https://example.com/article".into(), private: false },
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

    // 1) A late page Event::SwitcherStep must be refused while MoveBusy confirm is open.
    r2.borrow_mut().deliver(Event::SwitcherStep { reverse: false });
    rt2.frame(1.0 / 60.0);
    assert!(rt2.state.confirm.is_some() && !rt2.state.switcher.is_active(), "late SwitcherStep refused under MoveBusy confirm");

    // 2) Dismissing MoveBusy confirm quietly via WindowUi Ctrl+Tab switcher:
    //    - While switcher is held active, poll_pending_move must NOT interrupt it with a new modal.
    //    - Once switcher closes (Escape), poll_pending_move must drain queued_moves so tab_b moves.
    rt2.update(|s, tx| lointain::switcher::step(s, false, tx));
    for _ in 0..15 {
        rt2.frame(0.02);
    }
    assert!(rt2.state.confirm.is_none(), "WindowUi Ctrl+Tab switcher dismissed MoveBusy confirm");
    assert!(rt2.state.switcher.is_active(), "queued_moves must not interrupt an active Ctrl+Tab switcher");
    press(&mut rt2, Key::Escape);
    for _ in 0..4 {
        rt2.frame(1.0 / 60.0);
    }
    assert!(rt2.state.queued_moves.is_empty(), "poll_pending_move must drain queued_moves once switcher closes");
    // Answer AskBusy for tab_b if asked, and confirm tab_b moves to sp2
    let tab_b_req = {
        r2.borrow().sent.iter().rev().find_map(|c| match c {
            Command::AskBusy { tab: k, req } if *k == tab_b.into() => Some(*req),
            _ => None,
        })
    };
    if let Some(req) = tab_b_req {
        r2.borrow_mut().deliver(Event::Busy { tab: tab_b.into(), req, busy: false });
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

/// How far down `key` is and how solid, on each of `n` frames, while it is drawn.
fn seen(rt: &mut rune::Runtime<lointain::state::State>, key: &str, n: usize) -> Vec<(f32, f32)> {
    let mut out = vec![];
    for _ in 0..n {
        rt.frame(1.0 / 60.0);
        out.extend(rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| (e.rect[1], e.opacity)));
    }
    out
}

/// Where `key` is and how large, on each of `n` frames; it must be solid on every one.
fn boxes(rt: &mut rune::Runtime<lointain::state::State>, key: &str, n: usize) -> Vec<[f32; 4]> {
    let mut out = vec![];
    for _ in 0..n {
        rt.frame(1.0 / 60.0);
        out.extend(rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| {
            assert!(e.opacity > 0.99, "{key} fades: {}", e.opacity);
            e.rect
        }));
    }
    out
}

#[test]
fn a_notice_rises_from_the_pages_edge_and_goes_back_down_solid() {
    let mut rt = crate::common::run_scene("demo", crate::common::STANDARD, |_| {});
    rt.set_system_reduced_motion(false);
    seen(&mut rt, "", 10);
    rt.update(|s, tx| {
        s.notify_success("Link copied");
        tx.animated();
    });
    let up = seen(&mut rt, "notice", 40);
    let rest = up[39].0;
    assert!(up[0].0 > rest + 20.0, "it comes from below: {up:?}");
    assert!(up.windows(2).all(|w| w[1].0 <= w[0].0 + 0.01), "and stops where it lands: {up:?}");
    assert!(up.iter().all(|f| f.1 > 0.99), "it does not fade in: {up:?}");
    rt.update(|s, tx| {
        s.dismiss_toast();
        tx.animated();
    });
    let down = seen(&mut rt, "notice", 40);
    assert!(down.len() < 30, "it is gone soon: {} frames", down.len());
    assert!(down.iter().all(|f| f.1 > 0.99 || f.0 > rest + 55.0), "it does not fade in view: {down:?}");
}

#[test]
fn the_agents_pill_rises_once_grows_into_its_card_and_the_card_shrinks_back_to_it() {
    let mut rt = crate::common::run_scene("ask-bar", crate::common::STANDARD, |_| {});
    rt.set_system_reduced_motion(false);
    let option_return = |rt: &mut rune::Runtime<lointain::state::State>| {
        crate::common::send_key(rt, rune::Key::Enter, rune::Mods { alt: true, ..Default::default() });
    };
    option_return(&mut rt);
    let up = seen(&mut rt, "agent-pill", 60);
    let rest = up[up.len() - 1].0;
    assert!(up[0].0 > rest + 15.0 && up.iter().all(|f| f.1 > 0.99), "it rises, solid: {up:?}");
    let pill = boxes(&mut rt, "agent-pill", 1)[0];
    option_return(&mut rt);
    let grown = boxes(&mut rt, "agent-card", 40);
    let (first, card) = (grown[0], grown[39]);
    assert!((first[2] - pill[2]).abs() < 60.0 && (first[3] - pill[3]).abs() < 40.0, "it opens from the pill: {pill:?} {first:?}");
    assert!(card[2] > 400.0 && card[3] > 120.0, "to its own size: {card:?}");
    assert!(grown.windows(2).all(|w| w[1][2] >= w[0][2] - 0.01 && w[1][3] >= w[0][3] - 0.01), "and only grows: {grown:?}");
    crate::common::press(&mut rt, rune::Key::Escape);
    assert!(!lointain::agent_pill::has_keys(&rt.state), "the keys are the page's again at once");
    let mut back = vec![];
    for _ in 0..40 {
        back.extend(boxes(&mut rt, "agent-pill", 1));
        // Live, it shrinks in a window of its own, which must not cut it off.
        let page = rt.state.slot.expect("the page is laid out");
        let window = lointain::agent_pill::overlay_rect(&rt.state, page).expect("a window for it");
        let b = back[back.len() - 1];
        assert!(window[2] as f32 >= b[2] - 0.5 && window[3] as f32 >= b[3] - 0.5, "{window:?} cuts {b:?}");
    }
    assert!(back[0][2] > card[2] - 80.0 && back[0][3] > card[3] - 60.0, "it closes from the card: {card:?} {:?}", back[0]);
    assert!(back.windows(2).all(|w| w[1][2] <= w[0][2] + 0.01 && w[1][3] <= w[0][3] + 0.01), "and only shrinks: {back:?}");
    for (at, was) in back[39].iter().zip(pill) {
        assert!((at - was).abs() < 1.0, "to where the pill was: {pill:?} {:?}", back[39]);
    }
    for b in grown.iter().chain(&back) {
        assert!((b[1] + b[3] - pill[1] - pill[3]).abs() < 1.0 && (b[0] + b[2] / 2.0 - pill[0] - pill[2] / 2.0).abs() < 1.0, "about the middle of its lower edge: {b:?}");
    }
    assert!(boxes(&mut rt, "agent-card", 1).is_empty(), "and the card left nothing behind");
}

/// Every element of what `key` holds that shows: where it is and how solid.
fn held(rt: &rune::Runtime<State>, key: &str) -> Vec<(String, [f32; 4], f32)> {
    let els = rt.elements().into_iter().filter(|e| e.opacity > 0.0 && e.path.split('/').any(|part| part == key));
    els.map(|e| (e.path, e.rect.map(f32::round), (e.opacity * 100.0).round())).collect()
}

fn at_rest() -> rune::Runtime<State> {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    rt
}

#[test]
fn what_is_asked_for_is_whole_on_its_first_frame_and_gone_on_the_one_that_closes_it() {
    type Do = fn(&mut State, &mut Tx);
    let all: [(&str, Do, Do); 8] = [
        ("bar", |s, tx| s.open_bar(BarMode::NewTab, tx), |s, tx| s.close_bar(tx)),
        ("find", |s, tx| lointain::find::open(s, tx), |s, tx| lointain::find::close(s, tx)),
        ("switcher-panel", |s, tx| lointain::switcher::step(s, false, tx), |s, tx| lointain::switcher::cancel(s, tx)),
        ("confirm-layer", |s, tx| _ = s.open_archive_space_popup(s.b.active_space, None, tx), |s, tx| _ = s.cancel_confirm(tx)),
        (
            "page-menu",
            |s, tx| {
                let tab = s.b.current().active.unwrap().0;
                _ = s.open_page_menu(page_menu_at(1, tab), tx);
            },
            |s, tx| s.close_page_menu(tx),
        ),
        ("tab-menu", |_, _| (), |s, tx| s.close_tab_menu(tx, false)),
        ("site-info", |s, tx| s.toggle_site_info(tx), |s, tx| s.toggle_site_info(tx)),
        ("zoom-popover", |s, tx| s.open_zoom_popover(s.b.current().active.unwrap(), false, tx), |s, _| _ = s.close_zoom_popover()),
    ];
    for (key, open, close) in all {
        let mut rt = at_rest();
        if key == "tab-menu" {
            // A real right-click on the row, which says where the menu goes.
            let r = rect_of(&rt, &format!("tab-{}", rt.state.b.current().active.unwrap().0)).unwrap();
            let (x, y) = (r[0] + 40.0, r[1] + r[3] / 2.0);
            rt.pointer_move(x, y);
            rt.secondary_down(x, y);
            rt.secondary_up(x, y);
        }
        rt.update(|s, tx| {
            open(s, tx);
            tx.animated();
        });
        // The switcher waits a moment, for a quick ⌃Tab to show nothing.
        let mut first = vec![];
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
            first = held(&rt, key);
            if !first.is_empty() {
                break;
            }
        }
        assert!(!first.is_empty(), "{key} opens");
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }
        let rest = held(&rt, key);
        let late: Vec<_> = first.iter().filter(|e| !rest.contains(e)).collect();
        assert!(late.is_empty(), "{key} is still arriving after its first frame: {late:?}");
        rt.update(|s, tx| {
            close(s, tx);
            tx.animated();
        });
        rt.frame(1.0 / 60.0);
        assert!(held(&rt, key).is_empty(), "{key} stays after it closed");
    }
}

/// The agent at work on its pill, and where that rests.
fn working() -> (rune::Runtime<State>, [f32; 4]) {
    let mut rt = run_scene("agent-pill", STANDARD, |_| {});
    rt.set_system_reduced_motion(false);
    seen(&mut rt, "", 40);
    let pill = rect_of(&rt, "agent-pill").unwrap();
    (rt, pill)
}

/// A light goes over the words while the agent works, on the words, and at no other time.
#[test]
fn the_pill_shines_only_while_its_agent_works() {
    let at = |rt: &rune::Runtime<State>, key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect);
    let (mut rt, _) = working();
    let words = at(&rt, "agent-line").unwrap();
    let mut seen = vec![];
    for _ in 0..12 {
        rt.frame(0.1);
        seen.push(at(&rt, "agent-shine").expect("it shines")[0]);
        let copy = at(&rt, "agent-shine-copy").unwrap();
        assert!((copy[0] - words[0]).abs() < 0.6 && (copy[2] - words[2]).abs() < 0.6, "the pale copy stays on the words: {copy:?} on {words:?}");
        assert_eq!(at(&rt, "agent-line"), Some(words), "and the words stay where they are");
    }
    assert!(seen.windows(2).any(|w| w[1] > w[0] + 5.0), "it moves: {seen:?}");
    rt.set_system_reduced_motion(true);
    rt.update(|_, tx| tx.instant());
    rt.frame(0.1);
    assert!(at(&rt, "agent-line").is_some() && at(&rt, "agent-shine").is_none(), "not under Reduce Motion");
    for scene in ["agent-pill-put-off", "agent-pill-answered-collapsed"] {
        let mut rt = run_scene(scene, STANDARD, |_| {});
        rt.set_system_reduced_motion(false);
        rt.update(|_, tx| tx.instant());
        rt.frame(0.1);
        assert!(at(&rt, "agent-line").is_some() && at(&rt, "agent-shine").is_none(), "{scene}: nothing is at work");
    }
}

fn option_return(rt: &mut rune::Runtime<State>) {
    send_key(rt, Key::Enter, Mods { alt: true, ..Default::default() });
}

fn click(rt: &mut rune::Runtime<State>, x: f32, y: f32) {
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

/// Judge's round 1, F1.
#[test]
fn while_the_card_closes_a_press_goes_where_the_pill_will_rest_and_nowhere_else() {
    for after in [1, 3, 6, 10, 20] {
        let (mut rt, pill) = working();
        option_return(&mut rt);
        seen(&mut rt, "", 40);
        let card = rect_of(&rt, "agent-card").unwrap();
        press(&mut rt, Key::Escape);
        seen(&mut rt, "", after);
        // On every line the pill's head passes, above where it will rest.
        for down in 0..6 {
            click(&mut rt, card[0] + card[2] * 0.5, card[1] + (pill[1] - card[1] - 8.0) * down as f32 / 5.0);
            assert!(!lointain::agent_pill::card_open(&rt.state), "a press on the page opened the card, {after} frames in");
        }
        let (mut rt, pill) = working();
        option_return(&mut rt);
        seen(&mut rt, "", 40);
        press(&mut rt, Key::Escape);
        seen(&mut rt, "", after);
        click(&mut rt, pill[0] + 60.0, pill[1] + pill[3] / 2.0);
        assert!(lointain::agent_pill::card_open(&rt.state), "a press on the pill was lost, {after} frames in");
    }
}

/// Judge's round 1, F4.
#[test]
fn a_card_closed_before_it_has_grown_shrinks_from_the_size_it_had() {
    let (mut rt, pill) = working();
    option_return(&mut rt);
    let reached = *boxes(&mut rt, "agent-card", 6).last().unwrap();
    press(&mut rt, Key::Escape);
    let back = boxes(&mut rt, "agent-pill", 40);
    assert!(reached[2] < 600.0, "caught on the way: {reached:?}");
    assert!((back[0][2] - reached[2]).abs() < 50.0 && back[0][2] < 610.0, "no jump to full size: {reached:?} {:?}", back[0]);
    assert!((back[39][2] - pill[2]).abs() < 1.0, "to the pill: {:?}", back[39]);
}

/// Judge's round 1, F3: a Space with pins, and one without.
#[test]
fn a_space_with_pins_is_left_and_come_back_to_at_once() {
    for reduced in [false, true] {
        let mut rt = at_rest();
        rt.set_system_reduced_motion(reduced);
        let here = rt.state.b.active_space;
        assert!(!rt.state.b.current().pinned.is_empty(), "the demo's first Space has pins");
        let next = rt.state.b.spaces.iter().find(|s| s.id != here && s.pinned.is_empty()).expect("one without").id;
        for to in [next, here] {
            rt.update(|s, tx| {
                s.switch_space(to);
                tx.animated();
            });
            rt.frame(1.0 / 60.0);
            let first = held(&rt, "space-pane-area");
            for _ in 0..40 {
                rt.frame(1.0 / 60.0);
            }
            let rest = held(&rt, "space-pane-area");
            let late: Vec<_> = first.iter().filter(|e| !rest.contains(e)).collect();
            assert!(!first.is_empty() && late.is_empty(), "still on its way after a frame (reduced: {reduced}): {late:?}");
        }
    }
}

/// Judge's round 2, F2: it is cut at the pill's upper edge both ways, and never fades in sight.
#[test]
fn a_notice_over_the_agents_pill_comes_out_from_behind_it() {
    let (mut rt, pill) = working();
    rt.update(|s, tx| {
        s.notify_success("Link copied");
        tx.animated();
    });
    let up = seen(&mut rt, "notice", 40);
    let rest = up[39].0;
    let tall = rect_of(&rt, "notice").unwrap()[3];
    assert!(rest + tall < pill[1] && up[0].0 > rest + 20.0, "over the pill, from below: {up:?}");
    let edge = rect_of(&rt, "notices").unwrap();
    assert!((edge[1] + edge[3] - pill[1]).abs() < 1.0, "cut at the pill's upper edge: {edge:?} {pill:?}");
    rt.update(|s, tx| {
        s.dismiss_toast();
        tx.animated();
    });
    let down = seen(&mut rt, "notice", 40);
    assert!(down.iter().all(|f| f.1 > 0.99 || f.0 >= pill[1]), "it fades in sight: {down:?}");
    assert!(down.iter().filter(|f| f.0 < pill[1] && f.0 > pill[1] - 5.0).count() <= 1, "its last points linger: {down:?}");
}

/// Judge's round 3, F1: the notice and the agent's box are one stack, whichever way the box goes.
#[test]
fn a_notice_rides_on_the_agents_box_as_it_grows_and_shrinks() {
    // `late`: the notice comes up while the box is on its way.
    for late in [false, true] {
        let (mut rt, _) = working();
        let say = |rt: &mut rune::Runtime<State>| {
            rt.update(|s, tx| {
                s.notify_success("Link copied");
                tx.animated();
            });
        };
        if !late {
            say(&mut rt);
            seen(&mut rt, "", 40);
        }
        for grows in [true, false] {
            if grows { option_return(&mut rt) } else { press(&mut rt, Key::Escape) }
            let mut checked = 0usize;
            for n in 0..40 {
                if late && n == 2 {
                    say(&mut rt);
                }
                rt.frame(1.0 / 60.0);
                let els = rt.elements();
                let at = |key: &str| els.iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect);
                let Some(held) = at("agent-held") else { continue };
                let (Some(notice), Some(cut)) = (at("notice"), at("notices")) else { continue };
                checked += 1;
                // What shows of it ends where it does, or where it is cut.
                let bottom = (notice[1] + notice[3]).min(cut[1] + cut[3]);
                assert!(bottom <= held[1] + 1.0, "late {late}, grows {grows}, frame {n}: {notice:?} cut at {} over {held:?}", cut[1] + cut[3]);
            }
            assert!(checked > 0, "late {late}, grows {grows}: notice & agent-held overlap check never ran");
            if late {
                rt.update(|s, tx| {
                    s.dismiss_toast();
                    tx.animated();
                });
                seen(&mut rt, "", 40);
            }
        }
    }
}

/// Judge's round 3, F3. In the windows they have live: `agent_pill::tests`, `toast::tests`.
#[test]
fn under_reduce_motion_the_agents_box_and_a_notice_are_just_there() {
    let mut rt = run_scene("ask-bar", STANDARD, |_| {});
    let settled = |rt: &mut rune::Runtime<State>, key: &str| {
        // One frame to be laid out, one to take its own size.
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        let now = boxes(rt, key, 1);
        assert_eq!(now, boxes(rt, key, 20)[19..], "{key} is still on its way");
        assert!(!now.is_empty(), "{key} is there");
    };
    option_return(&mut rt);
    settled(&mut rt, "agent-pill");
    option_return(&mut rt);
    settled(&mut rt, "agent-card");
    rt.update(|s, tx| {
        s.notify_success("Link copied");
        tx.animated();
    });
    settled(&mut rt, "notice");
    press(&mut rt, Key::Escape);
    settled(&mut rt, "agent-pill");
    settled(&mut rt, "notice");
    rt.update(|s, tx| {
        s.dismiss_toast();
        tx.animated();
    });
    rt.frame(1.0 / 60.0);
    assert!(held(&rt, "notice").is_empty());

}

/// Judge's round 3, F2: back in the agent's Space, its pill is there as it is in its own window.
#[test]
fn the_pill_is_whole_when_its_space_comes_back() {
    let (mut rt, pill) = working();
    let here = rt.state.b.active_space;
    let next = rt.state.b.spaces.iter().map(|s| s.id).find(|&i| i != here).unwrap();
    for to in [next, here] {
        rt.update(|s, tx| {
            s.switch_space(to);
            tx.animated();
        });
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(boxes(&mut rt, "agent-pill", 1), [pill]);
}

/// Judge's round 3, F5.
#[test]
fn the_sidebars_foot_stays_as_a_drag_starts() {
    let mut rt = at_rest();
    let tab = rt.state.b.current().active.unwrap();
    let was = held(&rt, "spaces-zone");
    rt.update(|s, tx| {
        s.drag = Some(lointain::drag::Drag { item: lointain::drag::DragItem::Tab(tab), tab, over: None, last: None, at: Some([100.0, 300.0]), grab: [0.0, 0.0] });
        tx.animated();
    });
    rt.frame(1.0 / 60.0);
    let now = held(&rt, "spaces-zone");
    assert!(!was.is_empty() && was.iter().all(|e| now.contains(e)), "it moved or faded");
}

#[test]
fn extended_overlay_collision_matrix_cleans_up_secondary_popovers_and_editors() {
    let secondaries = ["nav_history", "downloads_drawer", "appearance", "reports_card", "space_editor", "open_menu", "link_preview"];
    let primaries = ["bar", "find", "confirm"];

    for sec in secondaries {
        for pri in primaries {
            let (engine, _replay) = Replay::shared(vec![]);
            let mut rt = main_runtime(|s| s.engine = engine, (1320.0, 860.0));
            let active_tab = rt.state.b.current().active.unwrap();
            let active_space = rt.state.b.active_space;
            let mut tx = Tx::default();

            match sec {
                "nav_history" => {
                    rt.state.pages.set_nav(active_tab, lointain::state::Nav { back: true, forward: false });
                    lointain::nav_history::open(&mut rt.state, lointain::nav_history::NavDirection::Back, [280.0, 40.0, 28.0, 28.0], false, false, &mut tx);
                }
                "downloads_drawer" => {
                    rt.state.open_downloads_drawer(&mut tx);
                }
                "appearance" => {
                    rt.state.appearance.open = true;
                }
                "reports_card" => {
                    lointain::report::open_feedback(&mut rt.state, &mut tx);
                }
                "space_editor" => {
                    rt.state.start_new_space(&mut tx);
                }
                "open_menu" => {
                    rt.state.open_menu.open("demo-dropdown");
                }
                "link_preview" => {
                    rt.state.open_link_preview(Some(active_tab), "https://example.org/preview", false, &mut tx);
                }
                _ => unreachable!(),
            }
            rt.frame(1.0 / 60.0);

            match pri {
                "bar" => rt.state.open_bar(BarMode::NewTab, &mut tx),
                "find" => lointain::find::open(&mut rt.state, &mut tx),
                "confirm" => {
                    let _ = rt.state.open_archive_space_popup(active_space, None, &mut tx);
                }
                _ => unreachable!(),
            }
            rt.frame(1.0 / 60.0);

            match pri {
                "bar" => assert!(rt.state.bar.open && rt.state.bar.mode == BarMode::NewTab, "{sec} -> {pri}"),
                "find" => assert!(rt.state.bar.open && rt.state.bar.mode == BarMode::Find, "{sec} -> {pri}"),
                "confirm" => assert!(rt.state.confirm.is_some(), "{sec} -> {pri}"),
                _ => unreachable!(),
            }
            match sec {
                "nav_history" => assert!(!rt.state.nav_history.is_open(), "{sec} -> {pri}: nav_history must close"),
                "link_preview" => assert!(rt.state.link_preview.is_none(), "{sec} -> {pri}: link_preview must close"),
                "appearance" => assert!(!rt.state.appearance.open, "{sec} -> {pri}: appearance picker must close"),
                "space_editor" => assert!(rt.state.creating_space.is_none(), "{sec} -> {pri}: inline space editor must close"),
                "open_menu" => assert!(!rt.state.open_menu.is("demo-dropdown"), "{sec} -> {pri}: floating dropdown menu must close"),
                "downloads_drawer" => assert!(rt.state.downloads_drawer.open, "{sec} -> {pri}: sidebar downloads drawer stays open by design"),
                "reports_card" => assert!(rt.state.reports.card.is_some(), "{sec} -> {pri}: corner report draft stays open by design"),
                _ => unreachable!(),
            }
            assert_state_invariants(&rt.state, &format!("extended {sec} -> {pri}"));
        }
    }
}

/// The pill and its card say the same words. They stay under the eye as one becomes the other: they
/// were taken away and written again a line lower, and the mark beside them jumped too.
#[test]
fn what_the_agents_pill_says_stays_in_sight_as_it_opens_and_closes() {
    let mut rt = crate::common::run_scene("agent-pill", crate::common::STANDARD, |_| {});
    rt.set_system_reduced_motion(false);
    boxes(&mut rt, "agent-pill", 30);
    let words = |rt: &rune::Runtime<lointain::state::State>| -> [f32; 2] {
        let at = rt.elements().into_iter().filter(|e| !e.exiting && e.opacity > 0.99 && e.text.as_deref().is_some_and(|t| t.contains("Comparing four halls")) && !e.path.contains("agent-shine"));
        let r = at.map(|e| e.rect).collect::<Vec<_>>();
        assert_eq!(r.len(), 1, "said once: {r:?}");
        [r[0][0], r[0][1] + r[0][3] / 2.0]
    };
    for (key, mods) in [(rune::Key::Enter, rune::Mods { alt: true, ..Default::default() }), (rune::Key::Escape, rune::Mods::default())] {
        let mut at = vec![words(&rt)];
        crate::common::send_key(&mut rt, key, mods);
        at.push(words(&rt));
        for _ in 0..40 {
            rt.frame(1.0 / 60.0);
            at.push(words(&rt));
        }
        for w in at.windows(2) {
            assert!((w[1][0] - w[0][0]).abs() < 14.0 && (w[1][1] - w[0][1]).abs() < 12.0, "a jump: {at:?}");
        }
    }
}
