//! Find in page across the rest of the UI: the bar's keys while it is open, and its highlights when
//! the tab under it changes.

use crate::common::*;
use lointain::state::BarMode;
use lointain_engine::seam::{Command, Replay};
use rune::{Key, Mods};

#[test]
fn cmd_t_and_cmd_l_work_while_find_is_open() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    // Open Find (Cmd+F)
    send_key(&mut rt, Key::Command('f'), Mods { cmd: true, ..Mods::default() });
    assert!(rt.state.bar.open && rt.state.bar.mode == BarMode::Find, "Cmd+F opens Find");

    // Press Cmd+T while Find is open -> must switch to NewTab command bar!
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    assert!(
        rt.state.bar.open && rt.state.bar.mode == BarMode::NewTab,
        "Cmd+T while Find is open must open the command bar (got open={}, mode={:?})",
        rt.state.bar.open,
        rt.state.bar.mode
    );

    // Reopen Find, then press Cmd+L -> must switch to Edit command bar!
    send_key(&mut rt, Key::Escape, Mods::default());
    send_key(&mut rt, Key::Command('f'), Mods { cmd: true, ..Mods::default() });
    assert!(rt.state.bar.open && rt.state.bar.mode == BarMode::Find);
    send_key(&mut rt, Key::Command('l'), Mods { cmd: true, ..Mods::default() });
    assert!(
        rt.state.bar.open && rt.state.bar.mode == BarMode::Edit,
        "Cmd+L while Find is open must open the address bar (got open={}, mode={:?})",
        rt.state.bar.open,
        rt.state.bar.mode
    );
}

#[test]
fn find_clears_highlights_on_original_tab_when_switching_tabs() {
    let (engine, replay) = Replay::shared(vec![]);
    let mut rt = main_runtime(
        |s| {
            s.engine = engine;
        },
        (1320.0, 860.0),
    );
    let tabs = rt.state.b.current().tabs.clone();
    assert!(tabs.len() >= 2);
    let t1 = tabs[0];
    let t2 = tabs[1];
    rt.state.b.select_tab(t1).unwrap();
    rt.frame(1.0 / 60.0);

    // Open Find on t1 and type a search term.
    send_key(&mut rt, Key::Command('f'), Mods { cmd: true, ..Mods::default() });
    type_text(&mut rt, "hello");
    rt.frame(1.0 / 60.0);
    assert!(
        replay.borrow().sent.iter().any(|c| matches!(c, Command::Find { tab, text, .. } if *tab == t1.0 && text == "hello")),
        "Find started on t1"
    );

    // Switch to t2 while Find is open -> must stop Find on t1 AND immediately search t2.
    rt.state.select(t2);
    rt.frame(1.0 / 60.0);
    assert!(
        replay.borrow().sent.iter().any(|c| matches!(c, Command::Find { tab, text, .. } if *tab == t2.0 && text == "hello")),
        "switching to t2 while Find is open must re-run Find on t2 instead of sticking on Searching"
    );
    send_key(&mut rt, Key::Escape, Mods::default());
    rt.frame(1.0 / 60.0);

    assert!(
        replay.borrow().sent.iter().any(|c| matches!(c, Command::StopFinding(tab) if *tab == t1.0)),
        "StopFinding must be sent to t1 (where Find was active), not only to t2: {:?}",
        replay.borrow().sent
    );
}
