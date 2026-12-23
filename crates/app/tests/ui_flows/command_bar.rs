//! The command bar (`crates/app/src/bar.rs`): opening and closing it however fast the keys come,
//! typing anything into it, scopes whose folder or Space goes away, its Settings scope's sections,
//! and the heading over search suggestions.

use crate::common::*;
use lointain::state::{BarMode, State};
use lointain_core::scope::{BarScope, CommandScope};
use lointain_core::url as core_url;
use rune::{Key, Mods, Tx};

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
        assert_state_invariants(&rt.state, &format!("step {i} (cmd+t spam)"));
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
    assert_state_invariants(&rt.state, "stale scopes");
}

/// Scenario 16: Command Bar & URL parser fuzzing (huge UTF-8 paste, control chars, PDF fragments,
/// rapid Cmd+T / Cmd+W / Shift+Cmd+T spam).
#[test]
fn scenario_16_command_bar_and_url_parser_fuzzing() {
    // Huge multi-byte UTF-8 + control chars must not panic `interpret`, `display`, or `host_str`
    let huge = format!("https://example.com/{}", "🦀é\u{0301}/\0\r\n".repeat(4000));
    let _ = core_url::interpret(&huge);
    let _ = core_url::host_str(&huge);
    let _ = core_url::display(&huge);

    // PDF fragment handling must never duplicate `#navpanes=0`
    let pdf1 = core_url::with_pdf_navpanes_hidden("https://example.com/A.PDF");
    assert_eq!(pdf1, "https://example.com/A.PDF#navpanes=0");
    let pdf2 = core_url::with_pdf_navpanes_hidden(&pdf1);
    assert_eq!(pdf2, pdf1, "with_pdf_navpanes_hidden must be idempotent");
    assert_eq!(core_url::strip_pdf_navpanes(&pdf2), "https://example.com/A.PDF");

    // Rapid Cmd+T / type / Esc / Cmd+W / Shift+Cmd+T spam in headless runtime
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    for i in 0..25 {
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
        type_text(&mut rt, "example.com");
        press(&mut rt, Key::Escape);
        send_key(&mut rt, Key::Command('w'), Mods { cmd: true, ..Mods::default() });
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, shift: true, ..Mods::default() });
        assert_state_invariants(&rt.state, &format!("scenario_16 spam {i}"));
    }
}

#[test]
fn bar_settings_has_single_extensions_and_mods_section_unique_keys_and_working_keyboard_filter() {
    // M26 regression: repeated group heading keys receive unique occurrence suffixes.
    let (d0, h0) = lointain::bar::group_heading_keys("EXTENSIONS & MODS", 0);
    let (d1, h1) = lointain::bar::group_heading_keys("EXTENSIONS & MODS", 1);
    assert_eq!(d0, "group-div-EXTENSIONS & MODS");
    assert_eq!(h0, "group-EXTENSIONS & MODS");
    assert_ne!(d0, d1, "repeated group divider key must carry occurrence suffix");
    assert_ne!(h0, h1, "repeated group heading key must carry occurrence suffix");

    for size in [(1320.0, 860.0), (720.0, 480.0)] {
        let rt = run_scene("bar-settings", size, |_| {});
        let els = rt.elements();

        let ext_heads: Vec<_> = els
            .iter()
            .filter(|e| e.text.as_deref() == Some("EXTENSIONS & MODS") && !e.exiting)
            .collect();
        assert_eq!(ext_heads.len(), 1);

        let dups: Vec<_> = els
            .iter()
            .filter_map(|e| e.key.as_deref())
            .filter(|k| k.contains("#dup"))
            .collect();
        assert!(dups.is_empty(), "{size:?}: duplicate sibling keys found: {:?}", dups);
    }

    let mut rt = run_scene("bar-settings", (1320.0, 860.0), |_| {});
    let mut t = 0.1;

    // 1. Filter for "pinned" -> Enter enters SettingEdit("sidebar.pinned_extensions").
    type_text_at(&mut rt, "pinned", &mut t);
    press_key_at(&mut rt, Key::Enter, &mut t);
    assert_eq!(
        rt.state.bar.scope,
        Some(BarScope::Command(CommandScope::SettingEdit("sidebar.pinned_extensions")))
    );

    // Esc pops back to Settings scope.
    press_key_at(&mut rt, Key::Escape, &mut t);
    assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::Settings)));

    // 2. Filter for "luau" -> Enter toggles `mods.enabled`.
    let before_mods = rt.state.config.mods.enabled;
    type_text_at(&mut rt, "luau", &mut t);
    press_key_at(&mut rt, Key::Enter, &mut t);
    assert_eq!(rt.state.config.mods.enabled, !before_mods);

    // 3. Reopen bar-settings and filter for "unpacked" -> Enter opens SettingEdit("extensions").
    let mut rt = run_scene("bar-settings", (1320.0, 860.0), |_| {});
    let mut t = 0.1;
    type_text_at(&mut rt, "unpacked", &mut t);
    press_key_at(&mut rt, Key::Enter, &mut t);
    assert_eq!(
        rt.state.bar.scope,
        Some(BarScope::Command(CommandScope::SettingEdit("extensions")))
    );
}

#[test]
fn suggestions_name_their_provider_once() {
    for size in [COMPACT, STANDARD] {
        let rt = settled_scene("bar-suggest", size);
        let all = all_texts(&rt);
        assert_eq!(all.iter().filter(|t| *t == "Search DuckDuckGo").count(), 1, "{size:?}: provider only on the query row: {all:?}");
        assert!(all.iter().any(|t| t == "DUCKDUCKGO SUGGESTIONS"), "{size:?}: group heading names the provider");
        for q in ["rust async trait", "rust async await", "rust async runtime", "rust async book"] {
            assert!(all.iter().any(|t| t == q), "{size:?}: suggestion {q} still shown");
        }
        // The suggestions still search: their rows are Search rows aimed at the provider.
        let rows = rt.state.results();
        assert!(rows.iter().filter(|r| r.kind == lointain_core::commands::Kind::Search).count() >= 5);
    }
}
