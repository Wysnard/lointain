//! The command bar (`crates/app/src/bar.rs`): opening and closing it however fast the keys come,
//! typing anything into it, scopes whose folder or Space goes away, its Settings scope's sections,
//! and the heading over search suggestions.

use crate::common::*;
use lointain::state::{BarMode, State};
use lointain_core::commands::Kind;
use lointain_core::scope::{BarScope, CommandScope};
use lointain_core::url as core_url;
use rune::{Key, Mods, Runtime, Tx};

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
    let (d0, h0) = lointain::bar::group_heading_keys("SPACES AND LOGINS", 0);
    let (d1, h1) = lointain::bar::group_heading_keys("SPACES AND LOGINS", 1);
    assert_eq!(d0, "group-div-SPACES AND LOGINS");
    assert_eq!(h0, "group-SPACES AND LOGINS");
    assert_ne!(d0, d1, "repeated group divider key must carry occurrence suffix");
    assert_ne!(h0, h1, "repeated group heading key must carry occurrence suffix");

    for size in [(1320.0, 860.0), (720.0, 480.0)] {
        let rt = run_scene("bar-settings", size, |_| {});
        let els = rt.elements();

        let ext_heads: Vec<_> = els
            .iter()
            .filter(|e| e.text.as_deref() == Some("SPACES AND LOGINS") && !e.exiting)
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

    // 2. Reopen bar-settings and filter for "unpacked" -> Enter opens SettingEdit("extensions").
    let mut rt = run_scene("bar-settings", (1320.0, 860.0), |_| {});
    let mut t = 0.1;
    type_text_at(&mut rt, "unpacked", &mut t);
    press_key_at(&mut rt, Key::Enter, &mut t);
    assert_eq!(
        rt.state.bar.scope,
        Some(BarScope::Command(CommandScope::SettingEdit("extensions")))
    );
}

/// A setting's value is words at its row's end; a shortcut's is a key cap for each of its keys, so
/// the number of the row is not read as one more of them.
#[test]
fn a_shortcut_is_drawn_as_keys_and_a_setting_as_words() {
    let scoped = |scope: CommandScope| {
        run_scene("bar-settings", (1320.0, 860.0), move |s| s.bar.scope = Some(BarScope::Command(scope)))
    };
    let in_row = |rt: &Runtime<State>, title: &str, key: &str| {
        let els = rt.elements();
        let row = els.iter().find(|e| !e.exiting && e.role == "option" && e.label.as_deref() == Some(title)).unwrap_or_else(|| panic!("no row {title}"));
        let within = format!("{}/", row.path);
        els.iter().filter(|e| !e.exiting && e.path.starts_with(&within) &&e.key.as_deref().is_some_and(|k| k.starts_with(key))).count()
    };
    let rt = scoped(CommandScope::Settings);
    assert_eq!((in_row(&rt, "Keep history for", "row-value"), in_row(&rt, "Keep history for", "row-keys")), (1, 0));
    let ends: Vec<f32> = rt.elements().iter().filter(|e| !e.exiting && e.key.as_deref() == Some("row-value")).skip(1).map(|e| e.rect[0] + e.rect[2]).collect();
    assert!(ends.len() > 12 && ends.iter().all(|x| (x - ends[0]).abs() < 0.5), "values stand in one column, numbered or not: {ends:?}");
    let rt = scoped(CommandScope::Shortcuts);
    assert_eq!((in_row(&rt, "Close tab", "row-value"), in_row(&rt, "Close tab", "row-keys")), (0, 1));
    assert_eq!(in_row(&rt, "Next tab", "row-keys"), 2, "every key of a command");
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

/// What a person picks for what they typed comes first for it next time, once they have picked it
/// a few times; only pages are remembered, none in private browsing, and clearing history
/// forgets them.
#[test]
fn the_page_picked_for_a_query_comes_first_next_time() {
    use lointain::history_store::HistoryStore;
    use lointain_core::commands::{Item, Kind, Target};
    use lointain_core::session::unix_now_secs;

    let mut s = State::demo();
    s.bar_inline = true;
    let page = |n: u32, visits| lointain_core::commands::HistoryEntry { url: format!("https://zebra{n}.example/"), title: format!("Zebra {n}"), visits, last: unix_now_secs() };
    s.use_history(HistoryStore::in_memory(&[page(1, 40), page(2, 20), page(3, 1)]));
    let mut rt = Runtime::new(s, lointain::bar::view, (1280.0, 1024.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    let open = |rt: &mut Runtime<State>, typed: &str| {
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.frame(1.0);
        type_text(rt, typed);
    };
    let pages = |rt: &Runtime<State>| rt.state.results().into_iter().filter(|i| i.kind == Kind::History).map(|i| i.title).collect::<Vec<_>>();
    let choose = |rt: &mut Runtime<State>, target: Target| {
        let at = rt.state.results().iter().position(|i| i.target == target).unwrap_or_else(|| panic!("{target:?} is listed"));
        (rt.state.bar.sel..at).for_each(|_| press(rt, Key::Down));
        press(rt, Key::Enter);
    };
    let third = || Target::Open("https://zebra3.example/".into());

    open(&mut rt, "Zeb");
    // The first row completes the most visited one.
    assert_eq!(pages(&rt), ["Zebra 2", "Zebra 3"]);
    for _ in 0..4 {
        choose(&mut rt, third());
        // Closed again, or its open tab stands for it.
        rt.update(|s, _| s.close(s.b.current().active.unwrap()));
        open(&mut rt, "zeb");
    }
    assert_eq!(pages(&rt), ["Zebra 3", "Zebra 2"]);
    assert_eq!(rt.state.inline_completion().map(|c| c.host).as_deref(), Some("zebra1.example"), "the completion goes by visits alone");
    let zeb = ("zeb".to_string(), "https://zebra3.example".to_string());
    let picks = |rt: &Runtime<State>| rt.state.picks.iter().map(|p| (p.typed.clone(), p.page.clone())).collect::<Vec<_>>();
    assert_eq!(picks(&rt), vec![zeb.clone(); 4]);
    assert_eq!(rt.state.check_history(), Vec::<String>::new());

    // A search, a command, and an address typed in full are no picks.
    let search = rt.state.results().into_iter().find(|i| i.kind == Kind::Search).unwrap().target;
    choose(&mut rt, search);
    open(&mut rt, "zebra2.example");
    press(&mut rt, Key::Enter);
    open(&mut rt, "reload");
    press(&mut rt, Key::Enter);
    // Nor is another page chosen while ⌘L still shows this one's address.
    rt.update(|s, tx| {
        s.open_bar(BarMode::Edit, tx);
        assert!(s.bar.query.text.contains("zebra2"));
        let other = Item { kind: Kind::History, title: String::new(), subtitle: String::new(), target: third(), score: 0, hits: vec![] };
        s.choose(Some(other), true, tx);
        s.close(s.b.current().active.unwrap());
    });
    assert_eq!(picks(&rt).len(), 4);
    // An open tab is a page too.
    let tab = rt.state.b.tabs.values().find(|t| t.url.contains("zebra2")).unwrap().id;
    open(&mut rt, "ze");
    choose(&mut rt, Target::Tab(tab));
    assert_eq!(picks(&rt).last(), Some(&("ze".into(), "https://zebra2.example".into())));

    rt.update(|s, _| s.open_private());
    open(&mut rt, "zeb");
    choose(&mut rt, third());
    assert_eq!(picks(&rt).len(), 5, "nothing typed in private browsing is kept");
    rt.update(|s, _| s.remove_history_urls(vec!["https://zebra2.example".into()]));
    assert_eq!(picks(&rt), vec![zeb; 4]);
    rt.update(|s, _| s.clear_history(lointain_core::history::ClearRange::All));
    assert_eq!((picks(&rt), rt.state.check_history()), (vec![], vec![]));
}

/// ⌘T, the words, Return.
fn run_words(rt: &mut Runtime<State>, words: &str) {
    rt.key(cmd('t'));
    rt.frame(1.0 / 60.0);
    type_text(rt, words);
    press(rt, Key::Enter);
    rt.frame(1.0 / 60.0);
}

/// The commands for everyday words lead to what the menus and buttons already do.
#[test]
fn everyday_words_run_what_the_buttons_do() {
    let mut rt = main_runtime(|_| {}, STANDARD);
    let on = rt.state.b.current().active.unwrap();
    run_words(&mut rt, "find in page");
    assert!(rt.state.bar.open && rt.state.bar.mode == BarMode::Find);
    press(&mut rt, Key::Escape);

    run_words(&mut rt, "mute");
    assert!(rt.state.audio.effective_muted(&rt.state, on));
    rt.key(cmd('t'));
    // The word for the other way round leads; this one only lists it, and Return does not undo it.
    type_text(&mut rt, "mute");
    assert!(rt.state.results()[0].kind == Kind::Search && rt.state.results()[1].title == "Unmute tab", "{:?}", rt.state.results());
    press(&mut rt, Key::Escape);
    run_words(&mut rt, "unmute");
    assert!(!rt.state.audio.effective_muted(&rt.state, on));
    rt.key(cmd('t'));
    type_text(&mut rt, "unmute");
    assert_eq!(rt.state.results()[0].kind, Kind::Search, "nothing is muted");
    press(&mut rt, Key::Escape);

    run_words(&mut rt, "new tab");
    assert!(rt.state.bar.open && rt.state.bar.mode == BarMode::NewTab && rt.state.bar.query.text.is_empty(), "the empty bar, as ⌘T");
    press(&mut rt, Key::Escape);

    run_words(&mut rt, "keyboard");
    assert!(rt.state.settings_active() && rt.state.settings.section == lointain::settings::Section::Shortcuts);
    run_words(&mut rt, "bookmarks");
    assert!(rt.state.settings.section == lointain::settings::Section::General && rt.state.bookmark_import.active);
    assert!(!rt.state.bookmark_import.loading, "a test looks at no real browser");
    rt.frame(0.1);
    assert!(info_of(&rt, "settings-import-source").unwrap().focused, "the keys go on from there");

    for words in ["dark", "dark mode", "dark theme", "light mode", "night mode"] {
        run_words(&mut rt, words);
        assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::SettingEdit("pages.scheme"))), "{words}");
        press(&mut rt, Key::Enter);
        assert_eq!(rt.state.config().pages.scheme, if words == "light mode" { "light" } else { "dark" }, "{words}: the one it names is selected");
    }
}

/// Clear history asks how much; Return pressed again clears nothing.
#[test]
fn clear_history_from_the_bar_only_asks() {
    let mut rt = main_runtime(|_| {}, STANDARD);
    let before = rt.state.history.len();
    assert!(before > 0);
    rt.update(|s, _| s.history_ui.on_shelf = true);
    run_words(&mut rt, "clear history");
    let asks = |s: &State| matches!(s.history_ui.modal, Some(lointain::history::HistoryModal::ClearHistory { .. }));
    assert!(rt.state.history_active() && asks(&rt.state) && has_key(&rt, "history-clear-confirm"));
    assert!(!rt.state.history_ui.on_shelf, "it is about the pages");
    press(&mut rt, Key::Enter);
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.history.len(), before);
}
