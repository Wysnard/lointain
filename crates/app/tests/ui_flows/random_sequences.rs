//! Invariants of the whole browser under seeded random sequences that cross features on purpose:
//! after every step the active Space and tab exist, splits are sound, one overlay at most is open
//! and nothing private is kept.

use std::collections::VecDeque;

use crate::common::*;
use lointain_core::model::Side;
use lointain_engine::Event;
use lointain_engine::seam::Command;
use rune::{Key, KeyEvent, Mods, Tx};

fn cmd_alt(c: char) -> KeyEvent {
    KeyEvent {
        key: Key::Command(c),
        mods: Mods { cmd: true, alt: true, ..Mods::default() },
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
        assert_state_invariants(&rt.state, &format!("step {step} ({desc})"));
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

#[test]
fn stretch_seeded_cross_feature_fuzz_500_steps() {
    let (mut s, replay, _guard) = replay_state();
    s.config.tabs.sleep_after = 1; // 1 minute so sleeping tabs actually trigger during fuzzing
    let mut rt = runtime_for(s, (1320.0, 860.0));
    let mut tx = Tx::default();
    let mut seed: u64 = 0xC0FFEE_100F_A55E;
    let mut next = || -> u64 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };

    let mut splits_seen = 0usize;
    let mut tabs_slept = 0usize;
    let mut recent_ops: VecDeque<(usize, u64)> = VecDeque::with_capacity(10);

    for step in 0..500 {
        let created_before = rt.state.created.len();
        let op = next() % 18;
        if recent_ops.len() == 10 {
            recent_ops.pop_front();
        }
        recent_ops.push_back((step, op));
        match op {
            0 => send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() }),
            1 => send_key(&mut rt, Key::Command('l'), Mods { cmd: true, ..Mods::default() }),
            2 => send_key(&mut rt, Key::Command('f'), Mods { cmd: true, ..Mods::default() }),
            3 => send_key(&mut rt, Key::Command('w'), Mods { cmd: true, ..Mods::default() }),
            4 => send_key(&mut rt, Key::Command('t'), Mods { cmd: true, shift: true, ..Mods::default() }),
            5 => send_key(&mut rt, Key::Command('s'), Mods { cmd: true, ..Mods::default() }),
            6 => press(&mut rt, Key::Escape),
            7 => {
                if rt.state.b.spaces.len() < 6 {
                    send_key(&mut rt, Key::Command('n'), Mods { cmd: true, ..Mods::default() });
                } else {
                    send_key(&mut rt, Key::Right, Mods { cmd: true, alt: true, ..Mods::default() });
                }
            }
            8 => {
                if rt.state.b.in_private() {
                    rt.state.end_private();
                } else {
                    send_key(&mut rt, Key::Command('n'), Mods { cmd: true, shift: true, ..Mods::default() });
                }
            }
            9 => {
                if let Some(active) = rt.state.b.current().active {
                    let priv_now = rt.state.b.in_private();
                    rt.state.on_engine(
                        Event::LinkPreview { from: active.0, url: "https://fuzz.example/item".into(), private: priv_now },
                        &mut tx,
                    );
                }
            }
            10 => {
                let _ = rt.state.promote_link_preview(&mut tx);
            }
            11 => {
                let _ = rt.state.dismiss_link_preview(&mut tx);
            }
            12 => {
                let sp = rt.state.b.active_space;
                if !rt.state.b.in_private() {
                    rt.state.open_archive_space_popup(sp, None, &mut tx);
                }
            }
            13 => {
                send_key(&mut rt, Key::Tab, Mods { ctrl: true, ..Mods::default() });
            }
            14 => {
                let url = if rt.state.b.in_private() {
                    format!("https://fuzz-priv-{step}.example/")
                } else {
                    format!("https://fuzz-{step}.example/")
                };
                rt.state.open_tab(&url);
                if let Some(t) = rt.state.b.current().active {
                    replay.borrow_mut().deliver(Event::Loading {
                        tab: t.0,
                        loading: false,
                        back: false,
                        forward: false,
                        secure: true,
                    });
                }
            }
            15 => {
                // Create a split via real Opt+Cmd+T (split.new_tab) or pair two tabs in space
                send_key(&mut rt, Key::Command('t'), Mods { cmd: true, alt: true, ..Mods::default() });
                if rt.state.b.current().splits.is_empty() {
                    let sp = rt.state.b.active_space;
                    let tabs: Vec<_> = rt.state.b.current().tabs.iter().copied().take(2).collect();
                    if tabs.len() == 2 {
                        let _ = rt.state.b.split(tabs[0], tabs[1], Side::Right);
                    }
                    let _ = sp;
                }
            }
            16 => {
                // Advance clock by 45s and answer any AskBusy questions so idle tabs actually sleep
                rt.frame(45.0);
                let asks: Vec<(u64, u64)> = replay
                    .borrow()
                    .sent
                    .iter()
                    .rev()
                    .take(8)
                    .filter_map(|c| match c {
                        Command::AskBusy { tab, req } => Some((*tab, *req)),
                        _ => None,
                    })
                    .collect();
                for (tab, req) in asks {
                    replay.borrow_mut().deliver(Event::Busy { tab, req, busy: false });
                }
                rt.frame(3.0);
            }
            _ => {
                send_key(&mut rt, Key::Command('\\'), Mods { cmd: true, alt: true, ..Mods::default() });
            }
        }
        rt.frame(1.0 / 60.0);
        if !rt.state.b.current().splits.is_empty() {
            splits_seen += 1;
        }
        if op == 16 && rt.state.created.len() < created_before && !rt.state.b.in_private() {
            tabs_slept += created_before - rt.state.created.len();
        }
        assert!(
            !rt.state.history.iter().any(|h| h.url.contains("fuzz-priv-")),
            "fuzz step {step} (recent={recent_ops:?}): private URL leaked into persistent history"
        );
        assert_state_invariants(&rt.state, &format!("fuzz step {step} (recent={recent_ops:?})"));
    }
    assert!(splits_seen > 0, "fuzz must actually exercise Split View (got 0 steps with splits)");
    assert!(tabs_slept > 0, "fuzz must actually exercise sleeping tabs (got 0 tabs slept)");
}
