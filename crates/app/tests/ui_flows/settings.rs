//! The Settings tab's layout.

use lointain::settings::Section;
use lointain::state::State;
use rune::{Color, Env, Runtime, TextEdit};

use crate::common::*;

#[test]
fn split_settings_shows_every_transparency_label_in_full() {
    for size in [COMPACT, STANDARD] {
        let rt = settled_scene("settings-split", size);
        let els = rt.elements();
        for (val, label) in [("none", "None"), ("low", "Low"), ("medium", "Medium"), ("high", "High")] {
            let seg = maybe_el(&els, &format!("settings-glass-{val}")).unwrap_or_else(|| panic!("{size:?}: segment {val}"));
            let t = els
                .iter()
                .find(|e| !e.exiting && e.path.starts_with(&seg.path) && e.text.as_deref() == Some(label))
                .unwrap_or_else(|| panic!("{size:?}: {label} text"));
            assert!(!t.text_cut, "{size:?}: {label} is truncated");
        }
    }
}

/// Settings on `section`, tall enough to draw all of it, with every extension control there.
fn page(section: Section) -> Box<Runtime<State>> {
    let mut s = State::demo();
    lointain::ext_manager::seed_demo_extensions(&mut s, None, None);
    s.ext_bridge.snapshot = Some(lointain::ext_manager::demo_snapshot(&s, true));
    let first = s.extensions[0].id.clone();
    s.open_extensions_settings(Some(&first));
    s.open_settings_section(section);
    let mut rt = Box::new(Runtime::new(s, lointain::view::view, (1320.0, 4000.0), Env::new(true, 1.0)));
    rt.frame(0.0);
    rt.frame(1.0);
    rt
}

/// The key of the control that changes `setting`, or what it starts with.
fn control(setting: &str) -> &'static str {
    match setting {
        "downloads.folder" => "settings-downloads-folder",
        "downloads.sidebar" => "settings-toggle-downloads-sidebar",
        "downloads.preview_pdfs" => "settings-toggle-preview-pdfs",
        "history.keep_days" => "settings-keep-history-",
        "privacy.save_passwords" => "settings-toggle-save-passwords",
        "transparency" => "settings-glass-",
        "pages.scheme" => "settings-scheme-",
        "icon_labels" => "settings-toggle-icon-labels",
        "sidebar.side" => "settings-sidebar-side-",
        "sidebar.visible" => "settings-toggle-sidebar-visible",
        "search.name" => "settings-search-name",
        "search.url" => "settings-search-url",
        "search.suggest" => "settings-search-suggest-mode-",
        "restore_session" => "settings-toggle-restore",
        "tabs.sleep_after" => "settings-sleep-after-",
        "tabs.max_awake" => "settings-max-awake-",
        "shelf.keep_days" => "settings-keep-days-",
        "sidebar.swipe_spaces" => "settings-toggle-swipe-spaces",
        "agents.ask" => "settings-toggle-ask-agent",
        "agents.program" => "settings-agent-program-",
        "sidebar.extensions" => "settings-toggle-sidebar-ext",
        "sidebar.extension_open" => "settings-extension-open-",
        "sidebar.popup" => "settings-popup-side-",
        "sidebar.pinned_extensions" => "settings-ext-pin-",
        "extensions" => "settings-ext-load-unpacked",
        other => panic!("{other} has no control named here: say where Settings changes it"),
    }
}

fn draws(rt: &Runtime<State>, key: &str) -> bool {
    rt.elements().iter().any(|e| !e.exiting && e.key.as_deref().is_some_and(|k| if key.ends_with('-') { k.starts_with(key) } else { k == key }))
}

/// Every setting on offer is on one page, the one the bar and the CLI group it under, and a search
/// for its name, or for its page's, shows it.
#[test]
fn every_setting_is_on_its_own_page_only_and_the_search_finds_it() {
    let mut pages: Vec<_> = Section::ALL.iter().map(|&sec| (sec, page(sec))).collect();
    for spec in lointain_core::settings::offered() {
        let on: Vec<Section> = pages.iter().filter(|(_, rt)| draws(rt, control(spec.key))).map(|(sec, _)| *sec).collect();
        assert_eq!(on.len(), 1, "{} is on {on:?}", spec.key);
        assert_eq!(on[0].settings(), Some(spec.section), "{}", spec.key);
        // Searched for from a page that has none of them.
        let rt = &mut pages.iter_mut().find(|(sec, _)| *sec == Section::Shortcuts).unwrap().1;
        for words in [spec.title, spec.section.title()] {
            rt.update(|s, _| s.settings.search = TextEdit::new(words));
            rt.frame(2.0);
            assert!(draws(rt, control(spec.key)), "{} by {words:?}", spec.key);
        }
        rt.update(|s, _| s.settings.search = TextEdit::new(""));
        rt.frame(3.0);
    }
}

/// An address opens its section, by the names it has now and the ones it had before.
#[test]
fn an_address_opens_its_section_old_names_too() {
    for (addr, section) in [
        ("lointain://settings/appearance", Section::Look),
        ("lointain://settings/general", Section::General),
        ("lointain://settings/Look", Section::Look),
        ("lointain://settings/spaces", Section::Spaces),
        ("lointain://settings/agent", Section::Agent),
        ("lointain://settings/shortcuts", Section::Shortcuts),
        ("lointain://settings/extensions", Section::Extensions),
        ("chrome://extensions", Section::Extensions),
    ] {
        let mut s = State::demo();
        assert_eq!(s.settings.section, Section::ALL[0], "it opens on the first");
        s.open_settings_section(Section::Tabs);
        s.open_tab(addr);
        assert!(s.settings_active(), "{addr}");
        assert_eq!(s.settings.section, section, "{addr}");
    }
}

/// Every word the bookmark import draws reads on the page or its card: 4.5:1, light and night.
#[test]
fn the_import_s_words_read_on_their_card() {
    use lointain_ui::wcag::wcag_contrast;
    for night in [false, true] {
        let mut s = State::demo();
        if night {
            s.b.open_private("Private");
        }
        s.open_settings_section(Section::General);
        lointain::bookmark_import::seed_demo_preview(&mut s);
        let l = lointain::view::look(&s);
        assert_eq!(l.dark, night);
        let mut rt = Runtime::new(s, lointain::view::view, (1320.0, 1200.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);
        let els = rt.elements();
        let words: Vec<_> = els.iter().filter(|e| e.path.contains("/settings-general-import/") && e.text.is_some() && e.text_color.is_some()).collect();
        assert!(words.iter().any(|e| e.text.as_deref() == Some("Bookmarks only")), "the captions are drawn");
        // The one word on a dark button is the button's own.
        for e in words.iter().filter(|e| !e.text.as_deref().unwrap().starts_with("Import ") || e.text.as_deref() == Some("Import from")) {
            let ink = e.text_color.unwrap();
            for ground in [l.background, if night { l.card } else { l.background }] {
                let seen = Color { r: ground.r + (ink.r - ground.r) * ink.a, g: ground.g + (ink.g - ground.g) * ink.a, b: ground.b + (ink.b - ground.b) * ink.a, a: 1.0 };
                let ratio = wcag_contrast(seen, ground);
                assert!(ratio >= 4.5, "night={night}: {:?} at {ratio:.2}", e.text);
            }
        }
    }
}

/// The narrow bar of sections says each name in full, or shows its icon alone.
#[test]
fn a_narrow_pane_never_cuts_a_section_s_name() {
    for size in [COMPACT, STANDARD, (1100.0, 700.0), (1320.0, 860.0)] {
        let rt = settled_scene("settings-split", size);
        let els = rt.elements();
        let root = maybe_el(&els, "settings-root").expect("Settings").rect;
        for sec in Section::ALL {
            let tab = maybe_el(&els, &format!("settings-nav-{}", sec.id())).unwrap_or_else(|| panic!("{size:?}: {sec:?}"));
            assert!(tab.rect[0] >= root[0] && tab.rect[0] + tab.rect[2] <= root[0] + root[2], "{size:?}: {sec:?} is outside");
            for t in els.iter().filter(|e| !e.exiting && e.path.starts_with(&format!("{}/", tab.path)) && e.text.is_some()) {
                assert!(!t.text_cut && t.rect[2] <= tab.rect[2], "{size:?}: {:?} is cut", t.text);
            }
        }
    }
}

/// The keys that hand a task over show only where they work (or may: a look moves nothing), and a person hears of the paid
/// account before the button that installs.
#[test]
fn the_agent_page_is_true_in_every_state() {
    for (scene, keys, needs) in [
        ("settings-agent", true, false),
        ("settings-agent-unsure", true, true),
        ("settings-agent-looking", true, false),
        ("settings-agent-install", false, true),
        ("settings-agent-waiting", false, true),
        ("settings-agent-sign-in", false, true),
        ("settings-agent-trouble", false, true),
        ("settings-agent-private", false, false),
        ("settings-agent-off", false, false),
    ] {
        let rt = settled_scene(scene, STANDARD);
        assert_eq!(draws(&rt, "settings-agent-keys"), keys, "{scene}: the keys");
        assert_eq!(draws(&rt, "settings-agent-needs"), needs, "{scene}: the paid account");
        assert_eq!(draws(&rt, "settings-agent-private"), scene.ends_with("private"), "{scene}");
    }
}

/// The row of the ChatGPT account: only with Codex, and in each state the ways on that make sense
/// there, whole inside the card down to the narrowest pane.
#[test]
fn the_chatgpt_row_offers_what_can_be_done_now() {
    const ALL: [&str; 5] = ["settings-chatgpt-connect", "settings-chatgpt-another", "settings-chatgpt-cancel", "settings-chatgpt-usage", "settings-chatgpt-disconnect"];
    for (scene, buttons, trouble) in [
        ("settings-agent", &[][..], false),
        ("settings-agent-codex", &["settings-chatgpt-connect"], false),
        ("settings-agent-chatgpt-signing-in", &["settings-chatgpt-cancel"], false),
        ("settings-agent-chatgpt", &["settings-chatgpt-usage", "settings-chatgpt-disconnect"], false),
        ("settings-agent-chatgpt-ended", &["settings-chatgpt-connect", "settings-chatgpt-disconnect"], true),
        ("settings-agent-chatgpt-again", &["settings-chatgpt-connect", "settings-chatgpt-another"], true),
    ] {
        for size in [STANDARD, (720.0, 480.0)] {
            let rt = settled_scene(scene, size);
            let shown: Vec<&str> = ALL.into_iter().filter(|k| draws(&rt, k)).collect();
            assert_eq!(shown, ALL.into_iter().filter(|k| buttons.contains(k)).collect::<Vec<_>>(), "{scene}");
            assert_eq!(draws(&rt, "settings-chatgpt-trouble"), trouble, "{scene}");
            // One way to sign in at a time: an ended connection is not also Terminal's to mend.
            assert!(!draws(&rt, "settings-agent-setup"), "{scene}");
            let els = rt.elements();
            let card = find_el(&els, "settings-card-agent").rect;
            for key in &shown {
                let r = find_el(&els, key).rect;
                assert!(r[0] >= card[0] && r[0] + r[2] <= card[0] + card[2], "{scene} {size:?} {key}: {r:?} in {card:?}");
            }
        }
    }
}

/// What was found of Claude Code wraps inside its card in the narrowest pane.
#[test]
fn a_narrow_pane_wraps_the_agent_s_words() {
    let mut rt = settled_scene("settings-split", (720.0, 480.0));
    rt.update(|s, _| {
        s.open_settings_section(Section::Agent);
        s.welcome.agent = lointain_core::agent_setup::Setup::seeded(Some(lointain_core::agent_setup::Found::Unsure), false);
    });
    rt.frame(20.0);
    rt.frame(21.0);
    let els = rt.elements();
    let (card, note) = (find_el(&els, "settings-card-agent").rect, find_el(&els, "settings-agent-note").rect);
    assert!(note[0] + note[2] <= card[0] + card[2] - 8.0, "{note:?} in {card:?}");
}

/// A choice is never cut to an ellipsis, down to the narrowest pane of a split.
#[test]
fn a_narrow_pane_shows_every_choice_whole() {
    for size in [(900.0, 700.0), (720.0, 480.0)] {
        for section in [Section::General, Section::Tabs] {
            let mut rt = settled_scene("settings-split", size);
            rt.update(|s, _| s.open_settings_section(section));
            rt.frame(20.0);
            rt.frame(21.0);
            for e in rt.elements().iter().filter(|e| !e.exiting && ["/settings-sleep-after-", "/settings-max-awake-", "/settings-keep-"].iter().any(|k| e.path.contains(k)) && e.text.is_some()) {
                assert!(!e.text_cut, "{size:?} {section:?}: {:?} is cut", e.text);
            }
        }
    }
}

/// Recording a taken chord or resetting a shortcut whose default chord was stolen both prompt
/// inline in Settings, and clicking Replace updates `keys.toml` atomically in one write.
#[test]
fn shortcuts_recording_and_reset_conflict_prompts_replace_atomically() {
    use lointain_core::commands::Action;
    use lointain_core::keys::{Chord, Keymap};

    let dir = std::env::temp_dir().join(format!("lointain-ui-keys-conflict-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    lointain::files::ensure_defaults(&dir);

    let mut rt = page(Section::Shortcuts);
    rt.update(|s, _| {
        s.dir = dir.clone();
        lointain::settings::record_chord(s, "find.open", Chord::parse("cmd+s").unwrap());
    });
    rt.frame(2.0);
    rt.frame(3.0);

    // Recording conflict banner appears for find.open; keymap and disk are still untouched.
    assert!(draws(&rt, "settings-key-conflict-find.open"));
    assert!(draws(&rt, "settings-key-replace-find.open"));
    assert_eq!(rt.state.keymap().hint("find.open"), "⌘F");
    assert_eq!(rt.state.keymap().hint("sidebar.toggle"), "⌘S");

    // Clicking Replace steals ⌘S for find.open and unbinds sidebar.toggle atomically.
    let mut t = 4.0;
    click_key_at(&mut rt, "settings-key-replace-find.open", &mut t);
    assert!(!draws(&rt, "settings-key-conflict-find.open"));
    assert_eq!(rt.state.keymap().hint("find.open"), "⌘S");
    assert_eq!(rt.state.keymap().hint("sidebar.toggle"), "");

    // Clicking Reset on sidebar.toggle must prompt instead of silently leaving it unbound,
    // and must clear any active recording on another row.
    rt.update(|s, _| {
        s.settings.recording_key = Some("bar.edit".into());
    });
    assert!(draws(&rt, "settings-key-reset-sidebar.toggle"));
    click_key_at(&mut rt, "settings-key-reset-sidebar.toggle", &mut t);
    assert!(rt.state.settings.recording_key.is_none(), "reset conflict must end recording on other rows");
    assert!(draws(&rt, "settings-key-conflict-sidebar.toggle"));
    assert!(draws(&rt, "settings-key-replace-sidebar.toggle"));
    assert_eq!(rt.state.keymap().hint("sidebar.toggle"), "");
    assert_eq!(rt.state.keymap().hint("find.open"), "⌘S");

    // Confirming Replace restores sidebar.toggle to ⌘S and leaves find.open unbound.
    click_key_at(&mut rt, "settings-key-replace-sidebar.toggle", &mut t);
    assert!(!draws(&rt, "settings-key-conflict-sidebar.toggle"));
    assert_eq!(rt.state.keymap().hint("sidebar.toggle"), "⌘S");
    assert_eq!(rt.state.keymap().hint("find.open"), "");

    let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();
    let on_disk = std::fs::read_to_string(dir.join("keys.toml")).unwrap();
    let parsed = Keymap::parse(&on_disk, &actions).unwrap();
    assert_eq!(parsed.hint("sidebar.toggle"), "⌘S");
    assert_eq!(parsed.hint("find.open"), "");

    let _ = std::fs::remove_dir_all(&dir);
}

/// Command bar shortcut edits route through `change_keys`: reset refuses when the default chord is
/// taken unless `replace` is true, and `shortcut_edit_followups` surfaces the Replace row.
#[test]
fn command_bar_shortcut_reset_conflict_and_replace() {
    use lointain_core::scope::{FollowupTarget, shortcut_edit_followups};

    let dir = std::env::temp_dir().join(format!("lointain-ui-bar-keys-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    lointain::files::ensure_defaults(&dir);

    let mut s = State::demo();
    s.dir = dir.clone();

    lointain::settings::apply_shortcut_from_bar(&mut s, "find.open", Some(vec!["cmd+s".into()]), true).unwrap();
    assert_eq!(s.keymap().hint("find.open"), "⌘S");
    assert_eq!(s.keymap().hint("sidebar.toggle"), "");

    // Follow-ups for resetting sidebar.toggle offer a Replace conflict row.
    let rows = shortcut_edit_followups(s.keymap(), "sidebar.toggle", "reset");
    assert!(
        rows.iter().any(|r| matches!(r.target, FollowupTarget::SetShortcut { id: "sidebar.toggle", chords: None, replace: true })),
        "expected reset-replace followup row, got: {rows:?}"
    );

    // Non-replace reset refuses and names the current owner.
    let err = lointain::settings::apply_shortcut_from_bar(&mut s, "sidebar.toggle", None, false).unwrap_err();
    assert!(err.contains("Find in page"), "expected owner title in error: {err}");
    assert_eq!(s.keymap().hint("sidebar.toggle"), "");

    // Replace reset restores sidebar.toggle and unbinds find.open.
    lointain::settings::apply_shortcut_from_bar(&mut s, "sidebar.toggle", None, true).unwrap();
    assert_eq!(s.keymap().hint("sidebar.toggle"), "⌘S");
    assert_eq!(s.keymap().hint("find.open"), "");

    // Reset all restores everything to defaults.
    lointain::settings::reset_all_shortcuts_from_bar(&mut s).unwrap();
    assert_eq!(s.keymap().hint("find.open"), "⌘F");
    assert_eq!(s.keymap().hint("sidebar.toggle"), "⌘S");

    let _ = std::fs::remove_dir_all(&dir);
}

/// External `keys.toml` reloads and command bar shortcut edits both go through `State::set_keymap`,
/// clearing any stale `pending_conflict` banner in Settings.
#[test]
fn keymap_reload_and_bar_edit_clear_stale_pending_conflict() {
    use lointain_core::keys::Chord;

    let dir = std::env::temp_dir().join(format!("lointain-ui-keys-reload-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    lointain::files::ensure_defaults(&dir);

    let mut rt = page(Section::Shortcuts);
    rt.update(|s, _| {
        s.dir = dir.clone();
        lointain::settings::record_chord(s, "find.open", Chord::parse("cmd+s").unwrap());
    });
    rt.frame(2.0);
    assert!(rt.state.settings.pending_conflict.is_some());
    assert!(draws(&rt, "settings-key-conflict-find.open"));

    // External keys.toml edit + reload clears both the conflict banner and its stale inline error.
    std::fs::write(dir.join("keys.toml"), "\"sidebar.toggle\" = \"cmd+b\"\n").unwrap();
    rt.update(|s, _| {
        assert!(s.reload_keys());
    });
    rt.frame(3.0);
    assert!(rt.state.settings.pending_conflict.is_none());
    assert!(!draws(&rt, "settings-key-conflict-find.open"));
    assert!(
        !all_texts(&rt).iter().any(|t| t.contains("is already used by")),
        "stale conflict error text must be cleared on reload"
    );

    // Trigger another conflict, then edit from the command bar: also clears pending_conflict.
    rt.update(|s, _| {
        lointain::settings::record_chord(s, "find.open", Chord::parse("cmd+b").unwrap());
    });
    assert!(rt.state.settings.pending_conflict.is_some());
    rt.update(|s, _| {
        lointain::settings::apply_shortcut_from_bar(s, "bar.edit", Some(vec!["cmd+j".into()]), false).unwrap();
    });
    assert!(rt.state.settings.pending_conflict.is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

/// Consecutive shortcut edits in `/nonexistent` (headless test/scene) mode compose cleanly instead
/// of wiping earlier edits.
#[test]
fn nonexistent_mode_consecutive_shortcut_edits_compose() {
    use lointain_core::keys::Chord;

    let mut s = State::demo();
    assert_eq!(s.dir.as_os_str(), "/nonexistent");

    lointain::settings::record_chord(&mut s, "sidebar.toggle", Chord::parse("cmd+b").unwrap());
    assert_eq!(s.keymap().hint("sidebar.toggle"), "⌘B");

    lointain::settings::record_chord(&mut s, "find.open", Chord::parse("cmd+j").unwrap());
    assert_eq!(s.keymap().hint("sidebar.toggle"), "⌘B", "first edit must survive second edit");
    assert_eq!(s.keymap().hint("find.open"), "⌘J");

    lointain::settings::unbind_key(&mut s, "bar.edit");
    assert_eq!(s.keymap().hint("sidebar.toggle"), "⌘B", "first edit must survive unbind");
    assert_eq!(s.keymap().hint("find.open"), "⌘J", "second edit must survive unbind");
    assert_eq!(s.keymap().hint("bar.edit"), "");
}

/// What Chromium keeps opens at its own page, not at the top of Chromium's settings, and the rail
/// holds nothing that looks like a section and leaves Settings.
#[test]
fn passwords_and_permissions_open_at_their_own_page() {
    for (key, url) in [
        ("settings-open-passwords", "chrome://password-manager/passwords"),
        ("settings-open-permissions", "chrome://settings/content"),
        ("settings-open-cookies", "chrome://settings/cookies"),
        ("settings-open-autofill", "chrome://settings/autofill"),
    ] {
        let mut rt = page(Section::Spaces);
        assert!(!draws(&rt, "settings-chrome-privacy"));
        let r = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).expect(key).rect;
        let (x, y) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        rt.pointer_move(x, y);
        rt.frame(1.5);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(2.0);
        let active = rt.state.b.current().active.and_then(|t| rt.state.b.tab(t)).map(|t| t.url.clone());
        assert_eq!(active.as_deref(), Some(url));
    }
}
