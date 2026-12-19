//! Battle-testing Lointain's interactive state machines: Cmd+T spam, bar/overlay/modal
//! collisions, Find/Confirm/Switcher transitions, and randomized rapid-input stress sequences.

use crate::common::*;
use lointain::state::{BarMode, State};
use lointain_engine::seam::{Command, Replay};
use rune::{Key, KeyEvent, Mods, Tx};

fn cmd(c: char) -> KeyEvent {
    KeyEvent {
        key: Key::Command(c),
        mods: Mods { cmd: true, ..Mods::default() },
    }
}

fn cmd_shift(c: char) -> KeyEvent {
    KeyEvent {
        key: Key::Command(c),
        mods: Mods { cmd: true, shift: true, ..Mods::default() },
    }
}

fn cmd_alt(c: char) -> KeyEvent {
    KeyEvent {
        key: Key::Command(c),
        mods: Mods { cmd: true, alt: true, ..Mods::default() },
    }
}

/// Asserts core structural invariants on `State` that must hold after ANY sequence of inputs.
fn assert_invariants(s: &State, step: usize, desc: &str) {
    // 1. Active space always exists.
    assert!(
        s.b.space(s.b.active_space).is_some(),
        "step {step} ({desc}): active_space {:?} missing",
        s.b.active_space
    );
    // 2. Every space's active tab (if any) exists in browser tabs and belongs to that space.
    for sp in &s.b.spaces {
        if let Some(a) = sp.active {
            assert!(
                s.b.tab(a).is_some(),
                "step {step} ({desc}): space {:?} active tab {:?} missing from browser.tabs",
                sp.id,
                a
            );
            assert!(
                sp.contains(a),
                "step {step} ({desc}): space {:?} active tab {:?} not in space",
                sp.id,
                a
            );
        }
        // 3. Splits in every space reference distinct existing tabs in that space.
        for pair in &sp.splits {
            assert_ne!(pair.a, pair.b, "step {step} ({desc}): degenerate split pair {:?}", pair);
            assert!(sp.contains(pair.a) && sp.contains(pair.b), "step {step} ({desc}): split {:?} references tab outside space {:?}", pair, sp.id);
            assert!(s.b.tab(pair.a).is_some() && s.b.tab(pair.b).is_some(), "step {step} ({desc}): split {:?} references missing tab", pair);
        }
    }
    // 4. Bar-overlay modal exclusivity: at most one of bar / confirm / switcher(visible) / tab_menu / page_menu is open.
    let bar_users = [
        ("bar", s.bar.open),
        ("confirm", s.confirm.is_some()),
        ("switcher", s.switcher.is_visible()),
        ("tab_menu", s.tab_menu.is_some()),
        ("page_menu", s.page_menu.is_some()),
    ];
    let active_users: Vec<&str> = bar_users.iter().filter(|(_, on)| *on).map(|(n, _)| *n).collect();
    assert!(
        active_users.len() <= 1,
        "step {step} ({desc}): overlapping bar-overlay modals: {active_users:?}"
    );
}

#[test]
fn bar_window_on_key_does_not_swallow_cmd_t_when_bar_is_closed() {
    let mut s = State::demo();
    s.bar.open = false;
    let mut tx = Tx::default();
    let handled = lointain::bar::on_key(&mut s, &cmd('t'), &mut tx);
    assert!(handled, "Cmd+T on bar_window while closed should be handled");
    assert!(s.bar.open, "Cmd+T landing on bar_window while bar is closed must OPEN the bar, not swallow it as a no-op close");
}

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
fn open_bar_dismisses_active_confirm_modal() {
    let mut s = State::demo();
    let mut tx = Tx::default();
    let sp = s.b.active_space;
    assert!(s.open_archive_space_popup(sp, None, &mut tx), "confirm popup opens");
    assert!(s.confirm.is_some());

    s.open_bar(BarMode::NewTab, &mut tx);
    assert!(s.bar.open);
    assert!(s.confirm.is_none(), "opening the command bar must dismiss any active confirm modal");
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

#[test]
fn rapid_cmd_t_spam_toggles_cleanly_50_times() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    for i in 0..50 {
        let expect_open = i % 2 == 0;
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
        assert_eq!(
            rt.state.bar.open,
            expect_open,
            "Cmd+T press #{i}: expected bar.open={expect_open}"
        );
        assert_invariants(&rt.state, i, "cmd+t spam");
    }
}

#[test]
fn randomized_rapid_browser_stress_preserves_invariants() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    // Deterministic xorshift64 PRNG so any failure is 100% reproducible.
    let mut rng: u64 = 0x5EED_CAFE_BABE_1234;
    let mut next_u64 = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };

    for step in 0..300 {
        let op = next_u64() % 20;
        let desc = match op {
            0 | 1 => {
                rt.key(cmd('t'));
                "Cmd+T"
            }
            2 => {
                rt.key(cmd('l'));
                "Cmd+L"
            }
            3 => {
                rt.key(cmd('f'));
                "Cmd+F"
            }
            4 => {
                rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
                "Escape"
            }
            5 => {
                rt.key(cmd('w'));
                "Cmd+W"
            }
            6 => {
                rt.key(cmd_shift('t'));
                "Cmd+Shift+T"
            }
            7 => {
                rt.key(cmd('s'));
                "Cmd+S"
            }
            8 => {
                rt.key(cmd_shift('n'));
                "Cmd+Shift+N"
            }
            9 => {
                rt.key(cmd(','));
                "Cmd+,"
            }
            10 => {
                rt.key(cmd('y'));
                "Cmd+Y"
            }
            11 => {
                rt.key(KeyEvent { key: Key::Tab, mods: Mods { ctrl: true, ..Mods::default() } });
                "Ctrl+Tab"
            }
            12 => {
                rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
                "Enter"
            }
            13 => {
                rt.key(KeyEvent { key: Key::Text("a".into()), mods: Mods::default() });
                "type 'a'"
            }
            14 => {
                rt.key(KeyEvent { key: Key::Down, mods: Mods::default() });
                "Down"
            }
            15 => {
                rt.key(KeyEvent { key: Key::Tab, mods: Mods::default() });
                "Tab"
            }
            16 => {
                rt.key(cmd_alt('t'));
                "Opt+Cmd+T"
            }
            17 => {
                rt.key(cmd('1'));
                "Cmd+1"
            }
            18 => {
                let sp = rt.state.b.active_space;
                let mut tx = Tx::default();
                let _ = rt.state.open_archive_space_popup(sp, None, &mut tx);
                "open_archive_confirm"
            }
            _ => {
                let mut tx = Tx::default();
                let _ = rt.state.cancel_confirm(&mut tx);
                "cancel_confirm"
            }
        };
        rt.frame(1.0 / 60.0);
        assert_invariants(&rt.state, step, desc);
    }

    // Liveness: after 300 chaotic steps, Escape + Escape + Cmd+T must reliably open the bar!
    send_key(&mut rt, Key::Escape, Mods::default());
    send_key(&mut rt, Key::Escape, Mods::default());
    if rt.state.bar.open {
        send_key(&mut rt, Key::Escape, Mods::default());
    }
    assert!(!rt.state.bar.open, "bar should be closed after Escape");
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    assert!(rt.state.bar.open, "Cmd+T must still open the command bar after 300 chaotic steps");
}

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
            assert_invariants(&rt.state, 0, &format!("{a} -> {b}"));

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

#[test]
fn unicode_and_multibyte_input_never_panics_in_bar_and_find() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    let samples = ["🚀🔥✨", "日本語テスト", "café naïve résumé", "e\u{0301}a\u{0300}", "https://例え.jp/パス?q=🔍"];

    for sample in samples {
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
        assert!(rt.state.bar.open);
        type_text(&mut rt, sample);
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Down);
        press(&mut rt, Key::Backspace);
        press(&mut rt, Key::Right);
        press(&mut rt, Key::Escape);
        if rt.state.bar.open {
            press(&mut rt, Key::Escape);
        }
        assert!(!rt.state.bar.open);

        send_key(&mut rt, Key::Command('f'), Mods { cmd: true, ..Mods::default() });
        type_text(&mut rt, sample);
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Enter);
        press(&mut rt, Key::Escape);
        assert!(!rt.state.bar.open);
    }
}

#[test]
fn stale_bar_scopes_survive_underlying_space_or_folder_deletion_without_panic() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    let sp2 = rt.state.b.new_space("Temp Space");
    let fid = rt.state.b.create_folder(sp2, "Temp Folder", lointain_core::Section::Regular, &[]).unwrap();
    rt.state.b.switch_space(sp2).unwrap();
    rt.frame(1.0 / 60.0);

    // Enter Folder scope, then delete the folder behind the bar's back.
    {
        let mut tx = Tx::default();
        rt.state.open_bar(BarMode::NewTab, &mut tx);
        assert!(rt.state.enter_folder_scope(fid));
    }
    let _ = rt.state.b.remove_folder_and_tabs(sp2, fid);
    rt.frame(1.0 / 60.0);
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Enter);
    press(&mut rt, Key::Escape);
    if rt.state.bar.open {
        press(&mut rt, Key::Escape);
    }

    // Enter Space scope for sp2, then close sp2 behind the bar's back.
    {
        let mut tx = Tx::default();
        rt.state.open_bar(BarMode::NewTab, &mut tx);
        assert!(rt.state.enter_space_scope(sp2));
    }
    let _ = rt.state.b.close_space(sp2);
    rt.frame(1.0 / 60.0);
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Enter);
    press(&mut rt, Key::Escape);
    if rt.state.bar.open {
        press(&mut rt, Key::Escape);
    }
    assert_invariants(&rt.state, 0, "stale scopes");
}

#[test]
fn browser_core_model_2000_step_fuzzer_and_session_roundtrip() {
    use lointain_core::{Browser, Section, Side, session};

    let mut b = Browser::first_run(&["Personal".into(), "Work".into()]);
    let mut rng: u64 = 0xDEAD_BEEF_1337_4242;
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };

    for step in 0..2000 {
        let cur = b.active_space;
        let tabs: Vec<_> = b.current().ordered().collect();
        let folders: Vec<_> = b.current().folders.iter().map(|f| f.id).collect();
        let spaces: Vec<_> = b.spaces.iter().map(|s| s.id).collect();

        match next() % 22 {
            0 | 1 => {
                let _ = b.new_tab(cur, &format!("https://example.com/{step}"));
            }
            2 => {
                if let Some(&t) = tabs.get((next() as usize) % tabs.len().max(1)) {
                    let _ = b.close_tab(t);
                }
            }
            3 => {
                if let Some(&t) = tabs.get((next() as usize) % tabs.len().max(1)) {
                    let _ = b.select_tab(t);
                }
            }
            4 => {
                if let Some(&t) = tabs.get((next() as usize) % tabs.len().max(1)) {
                    let _ = b.pin(t);
                }
            }
            5 => {
                if let Some(&t) = tabs.get((next() as usize) % tabs.len().max(1)) {
                    let _ = b.unpin(t);
                }
            }
            6 => {
                if let Some(&t) = tabs.get((next() as usize) % tabs.len().max(1)) {
                    let _ = b.keep_tab(t);
                }
            }
            7 => {
                if let Some(&t) = tabs.get((next() as usize) % tabs.len().max(1)) {
                    let _ = b.release_tab(t);
                }
            }
            8 => {
                let sec = if next() % 2 == 0 { Section::Kept } else { Section::Regular };
                let _ = b.create_folder(cur, &format!("F{step}"), sec, &[]);
            }
            9 => {
                if let Some(&f) = folders.first() {
                    let _ = b.new_tab_in_folder(cur, f, &format!("https://folder.example/{step}"));
                }
            }
            10 => {
                if let Some(&f) = folders.first() {
                    let _ = b.archive_folder(cur, f, step as u64);
                }
            }
            11 => {
                if let Some(a) = b.archived_folders.first().map(|a| a.id) {
                    let _ = b.restore_archived_folder(a, cur);
                }
            }
            12 => {
                if let Some(a) = b.archived_folders.first().map(|a| a.id) {
                    let _ = b.delete_archived_folder(a);
                }
            }
            13 => {
                if b.spaces.len() < 8 {
                    let _ = b.new_space(&format!("Sp{step}"));
                }
            }
            14 => {
                if let Some(&sp) = spaces.get((next() as usize) % spaces.len().max(1)) {
                    let _ = b.switch_space(sp);
                }
            }
            15 => {
                if b.spaces.len() > 2 {
                    let _ = b.archive_space(cur, step as u64);
                }
            }
            16 => {
                if let Some(a) = b.archived.first().map(|a| a.id) {
                    let _ = b.restore_archived_space(a);
                }
            }
            17 => {
                if let Some(a) = b.archived.first().map(|a| a.id) {
                    let _ = b.delete_archived_space(a);
                }
            }
            18 => {
                if tabs.len() >= 2 {
                    let side = if next() % 2 == 0 { Side::Right } else { Side::Bottom };
                    let _ = b.split(tabs[0], tabs[1], side);
                }
            }
            19 => {
                if let Some(a) = b.current().active {
                    let _ = b.unsplit(a);
                }
            }
            20 => {
                if !b.in_private() {
                    let _ = b.open_private("Private");
                } else {
                    let _ = b.end_private();
                }
            }
            _ => {
                if let Some(&t) = tabs.first() {
                    let _ = b.nudge_tab(t, if next() % 2 == 0 { 1 } else { -1 });
                }
            }
        }

        // Verify structural invariants at every single step.
        assert!(b.space(b.active_space).is_some(), "step {step}: active_space missing");
        for sp in &b.spaces {
            if let Some(a) = sp.active {
                assert!(b.tab(a).is_some() && sp.contains(a), "step {step}: dangling active tab {a:?}");
            }
            for pair in &sp.splits {
                assert_ne!(pair.a, pair.b);
                assert!(sp.contains(pair.a) && sp.contains(pair.b), "step {step}: dangling split {pair:?}");
            }
        }
        if step % 200 == 0 {
            let saved = session::save(&b, &[]);
            let (loaded, _) = session::restore(&saved).expect("session roundtrip must succeed");
            assert!(loaded.space(loaded.active_space).is_some(), "step {step}: loaded active_space missing");
            assert!(loaded.private_space().is_none(), "step {step}: private space must never leak into saved session");
        }
    }
}
