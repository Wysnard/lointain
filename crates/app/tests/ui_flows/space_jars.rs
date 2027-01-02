//! Each Space's cookie jar, seen from the UI: a tab moved, closed and reopened keeps to its Space's
//! jar, and a deleted Space's jar is never handed out again. The jars' flows against Chromium are in
//! `engine_replay/space_jars.rs`.

use lointain_core::HeldPage;
use crate::common::*;
use lointain_core::commands::Action;
use lointain_engine::Event;
use lointain_engine::seam::Command;
use rune::{Key, Mods, Tx};

/// Scenario 3: Space Cookie Jar cross-contamination during mid-load moves and undo close.
#[test]
fn scenario_03_space_cookie_jar_move_and_undo() {
    let (s, replay, _guard) = replay_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));
    let sp1 = rt.state.b.active_space;
    let jar1 = rt.state.b.space_jar(sp1).unwrap();

    // Switch to Space 2 (first_run starts with 2 spaces)
    let sp2 = rt.state.b.spaces[1].id;
    let jar2 = rt.state.b.space_jar(sp2).unwrap();
    assert_ne!(sp1, sp2);
    assert_ne!(jar1, jar2, "each Space must have its own cookie jar");

    // Open a tab in Space 1 via real Command Bar input (Cmd+T -> URL -> Enter)
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    type_text(&mut rt, "https://work-mail.example/inbox");
    press(&mut rt, Key::Enter);
    let tab = rt.state.b.current().active.expect("tab created");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.tab_jar(tab), Some(jar1));

    // Move tab to Space 2 via the real Command Bar ("Move tab to <Space 2>") so hold_move ->
    // AskBusy -> run_move -> rehome_pages runs end-to-end.
    let sp2_name = rt.state.b.space(sp2).unwrap().name.clone();
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    type_text(&mut rt, &format!("Move tab to {sp2_name}"));
    press(&mut rt, Key::Enter);
    rt.frame(1.0 / 60.0);
    // Answer the AskBusy question (not busy) so the real move completes
    let ask_req = {
        replay.borrow().sent.iter().rev().find_map(|c| match c {
            Command::AskBusy { tab: k, req } if *k == tab.into() => Some(*req),
            _ => None,
        })
    };
    if let Some(req) = ask_req {
        replay.borrow_mut().deliver(Event::Busy { tab: tab.into(), req, busy: false });
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
    }
    assert_eq!(rt.state.b.tab(tab).unwrap().space, sp2, "Command Bar Move tab must move tab into Space 2");
    assert_eq!(rt.state.b.tab_jar(tab), Some(jar2));

    // Switch to Space 2 via Ctrl+Cmd+Right so the rehomed tab is shown and recreated in jar2
    if rt.state.b.active_space != sp2 {
        send_key(&mut rt, Key::Right, Mods { cmd: true, ctrl: true, ..Mods::default() });
    }
    rt.state.select(tab);
    rt.frame(1.0 / 60.0);

    {
        let sent = &replay.borrow().sent;
        assert!(
            sent.iter().any(|c| matches!(c, Command::CreateTab { tab: k, jar, .. } if *k == tab.into() && *jar == jar2.0)),
            "rehome_pages + select must recreate the page in Space 2's jar ({:?}), sent: {:?}",
            jar2,
            sent
        );
    }

    // Close the moved tab in Space 2, switch to Space 1 via Ctrl+Cmd+Left, reopen with Shift+Cmd+T
    send_key(&mut rt, Key::Command('w'), Mods { cmd: true, ..Mods::default() });
    send_key(&mut rt, Key::Left, Mods { cmd: true, ctrl: true, ..Mods::default() });
    assert_eq!(rt.state.b.active_space, sp1);
    let sent_before_reopen = replay.borrow().sent.len();
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, shift: true, ..Mods::default() });
    rt.frame(1.0 / 60.0);
    let reopened = rt.state.b.current().active.expect("reopened tab exists");
    let reopened_space = rt.state.b.tab(reopened).unwrap().space;
    let expected_jar = rt.state.b.space_jar(reopened_space).unwrap();
    assert_eq!(
        rt.state.b.tab_jar(reopened),
        Some(expected_jar),
        "reopened tab must always match its containing Space's jar"
    );
    {
        let new_cmds = &replay.borrow().sent[sent_before_reopen..];
        assert!(
            new_cmds.contains(&Command::PromoteTab { from: lointain_engine::PageKey::Held(HeldPage(1)), to: reopened.into() })
                && rt.state.pages.jar(reopened) == Some(Some(expected_jar)),
            "reopened tab must take its own page back, in its Space's jar ({:?}), got: {:?}",
            expected_jar,
            new_cmds
        );
    }
    assert_state_invariants(&rt.state, "scenario_03");
}

/// Scenario 4: Deleting a Space must retire its jar forever so a newly created Space with the same
/// name gets a fresh jar and never inherits the deleted Space's logins.
#[test]
fn scenario_04_space_delete_retires_jar_and_never_reuses() {
    let (s, replay, _guard) = replay_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));
    let mut tx = Tx::default();

    send_key(&mut rt, Key::Command('n'), Mods { cmd: true, ..Mods::default() });
    let sp2 = rt.state.b.active_space;
    let sp2_name = rt.state.b.current().name.clone();
    let jar2 = rt.state.b.space_jar(sp2).unwrap();
    rt.state.open_tab("https://banking.example/account");
    rt.frame(1.0 / 60.0);

    // Delete Space 2
    rt.state.run(Action::DeleteSpace, &mut tx);
    assert!(rt.state.b.space(sp2).is_some());
    assert!(rt.state.accept_confirm(&mut tx));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.b.space(sp2).is_none(), "Space 2 must be deleted");
    assert!(
        replay.borrow().sent.iter().any(|c| matches!(c, Command::DropJar(j) if *j == jar2.0)),
        "deleting Space 2 must send DropJar({:?})",
        jar2
    );

    // Create a new Space with the exact same name -> must get a strictly newer jar
    let sp3 = rt.state.b.new_space(&sp2_name);
    let jar3 = rt.state.b.space_jar(sp3).unwrap();
    assert_ne!(jar3, jar2, "new Space must never reuse a deleted Space's jar");
    assert_state_invariants(&rt.state, "scenario_04");
}
