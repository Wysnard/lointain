//! Scoped tests for 05 Duplicate tabs: exact already-open URL handling in the command bar.

use crate::common::redraws;

use lointain::bar;
use lointain::state::{BarMode, State};
use lointain_core::commands::{Kind, Target};
use lointain_core::Section;
use rune::{Env, Key, Runtime};

use crate::common::{press, type_text};

fn runtime_with(setup: impl FnOnce(&mut State)) -> Runtime<State> {
    let mut s = State::demo();
    s.bar_inline = true;
    setup(&mut s);
    let mut rt = Runtime::new(s, bar::view, (1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt
}

fn texts(rt: &Runtime<State>) -> Vec<String> {
    rt.elements().into_iter().filter_map(|e| e.text).collect()
}

#[test]
fn exact_already_open_url_in_new_tab_bar_opens_another_copy_first_and_offers_switch_with_space_context() {
    let mut rt = runtime_with(|s| {
        let personal = s.b.active_space;
        let t1 = s.b.new_tab(personal, "https://fieldnotes.co/dolomites").unwrap();
        s.b.tab_mut(t1).unwrap().title = "The Dolomites".into();
        s.b.tab_mut(t1).unwrap().loading = false;
        let _ = s.b.select_tab(t1);

        let work = s.b.spaces.iter().find(|sp| sp.name == "Work").unwrap().id;
        let t2 = s.b.new_tab(work, "https://www.fieldnotes.co/dolomites/").unwrap();
        s.b.tab_mut(t2).unwrap().title = "Dolomites itinerary".into();
        s.b.tab_mut(t2).unwrap().loading = false;
        let _ = s.b.create_folder(work, "Italy trip", Section::Regular, &[t2]);

        let _ = s.b.switch_space(personal);
    });

    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0);
    type_text(&mut rt, "fieldnotes.co/dolomites");

    let items = rt.state.results();
    assert_eq!(items[0].kind, Kind::Open, "row 0 opens another copy: {items:#?}");
    assert_eq!(items[0].title, "fieldnotes.co/dolomites");
    assert_eq!(items[0].subtitle, "Open in a new tab");
    assert_eq!(items[1].kind, Kind::Tab);
    assert_eq!(items[1].title, "The Dolomites");
    assert_eq!(items[1].subtitle, "Personal");
    assert_eq!(items[2].kind, Kind::Tab);
    assert_eq!(items[2].title, "Dolomites itinerary");
    assert_eq!(items[2].subtitle, "Work · Italy trip");

    let elems = rt.elements();
    assert!(elems.iter().any(|e| e.key.as_deref() == Some("section-Already open")), "ALREADY OPEN section renders");
    let visible_texts = texts(&rt);
    assert!(visible_texts.iter().any(|t| t == "ALREADY OPEN"), "heading text: {visible_texts:?}");
    assert!(visible_texts.iter().any(|t| t == "Open new tab"), "row 0 action: {visible_texts:?}");
    assert!(visible_texts.iter().any(|t| t == "Personal"), "Personal space context: {visible_texts:?}");
    assert!(visible_texts.iter().any(|t| t == "Work · Italy trip"), "Work folder context: {visible_texts:?}");
    assert_eq!(visible_texts.iter().filter(|t| *t == "Switch to tab").count(), 2);
    assert!(!crate::common::texts_in(&rt, "bar-foot").iter().any(|t| t == "New tab"));

    // Pressing Enter on row 0 opens a second copy (no forced switch!).
    let tabs_before = rt.state.b.current().tabs.len();
    let orig_active = rt.state.b.current().active.unwrap();
    press(&mut rt, Key::Enter);
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.b.current().tabs.len(), tabs_before + 1, "opened a new copy instead of forcing switch");
    let new_active = rt.state.b.current().active.unwrap();
    assert_ne!(new_active, orig_active);
    assert_eq!(rt.state.b.tab(new_active).unwrap().url, "https://fieldnotes.co/dolomites");

    // Reopen bar, type the same URL, arrow down to the Work copy, press Enter -> switches Space + tab!
    let work_id = rt.state.b.spaces.iter().find(|sp| sp.name == "Work").unwrap().id;
    let total_tabs_before = rt.state.b.tabs.len();
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0);
    type_text(&mut rt, "fieldnotes.co/dolomites");
    let work_idx = rt
        .state
        .results()
        .iter()
        .position(|it| it.title == "Dolomites itinerary")
        .expect("Work copy listed under Already open");
    for _ in 0..work_idx {
        press(&mut rt, Key::Down);
    }
    assert!(texts(&rt).iter().any(|t| t == "Switch to tab"));
    assert!(!crate::common::texts_in(&rt, "bar-foot").iter().any(|t| t == "New tab"));
    press(&mut rt, Key::Enter);
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.b.active_space, work_id, "switched to Work Space");
    assert_eq!(rt.state.b.tabs.len(), total_tabs_before, "switching creates no extra tab");
}

#[test]
fn preserves_configured_web_search_default_and_non_url_queries() {
    let mut rt = runtime_with(|s| {
        let _ = s.set_setting("search.name", lointain_core::config_edit::TomlValue::Str("Kagi".into()));
        let _ = s.set_setting("search.url", lointain_core::config_edit::TomlValue::Str("https://kagi.com/search?q={}".into()));
        let sp = s.b.active_space;
        let t = s.b.new_tab(sp, "https://fieldnotes.co/dolomites").unwrap();
        s.b.tab_mut(t).unwrap().title = "The Dolomites".into();
    });

    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0);
    type_text(&mut rt, "dolomites trail");

    let items = rt.state.results();
    assert_eq!(items[0].kind, Kind::Search);
    assert_eq!(items[0].subtitle, "Search Kagi");
    assert_eq!(items[0].target, Target::Search("https://kagi.com/search?q=dolomites+trail".into()));
    assert!(
        !rt.elements().iter().any(|e| e.key.as_deref() == Some("section-Already open")),
        "plain search never shows Already open section"
    );
}

#[test]
fn edit_mode_preserves_in_tab_navigation_without_forced_switches() {
    let mut rt = runtime_with(|s| {
        let personal = s.b.active_space;
        let t1 = s.b.new_tab(personal, "https://fieldnotes.co/dolomites").unwrap();
        s.b.tab_mut(t1).unwrap().title = "The Dolomites".into();
        let t2 = s.b.new_tab(personal, "https://alpenverein.it/trails").unwrap();
        s.b.tab_mut(t2).unwrap().title = "Trail conditions".into();
        let _ = s.b.select_tab(t2);
    });

    let active_before = rt.state.b.current().active.unwrap();
    let count_before = rt.state.b.tabs.len();

    // 1. Opening ⌘L on the current tab omits self from Already open and labels row 0 "Open".
    rt.update(|s, tx| s.open_bar(BarMode::Edit, tx));
    rt.frame(1.0);
    let initial = rt.state.results();
    assert_eq!(initial[0].kind, Kind::Open);
    assert_eq!(initial[0].subtitle, "Open");
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("section-Already open")));

    // 2. Typing another tab's exact URL in ⌘L still navigates THIS tab on Enter (no forced switch!),
    //    while offering the other copy below under Already open.
    type_text(&mut rt, "fieldnotes.co/dolomites");
    let edited = rt.state.results();
    assert_eq!(edited[0].kind, Kind::Open);
    assert_eq!(edited[0].subtitle, "Open");
    assert!(texts(&rt).iter().any(|t| t == "Open here"));
    assert!(crate::common::texts_in(&rt, "bar-foot").iter().any(|t| t == "New tab"));
    assert_eq!(edited[1].kind, Kind::Tab);
    assert_eq!(edited[1].title, "The Dolomites");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("section-Already open")));

    press(&mut rt, Key::Enter);
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.b.current().active, Some(active_before), "navigated current tab instead of switching");
    assert_eq!(rt.state.b.tabs.len(), count_before, "no new tab created in Edit mode");
    assert_eq!(
        rt.state.pending.get(&active_before).map(String::as_str),
        Some("https://fieldnotes.co/dolomites"),
        "pending in-tab navigation set to the typed URL"
    );
}

#[test]
fn private_isolation_keeps_already_open_strictly_within_privacy_boundary() {
    let mut rt = runtime_with(|s| {
        let personal = s.b.active_space;
        let n = s.b.new_tab(personal, "https://fieldnotes.co/dolomites").unwrap();
        s.b.tab_mut(n).unwrap().title = "Normal Dolomites".into();
        let (priv_sp, _) = s.b.open_private("Private");
        let p = s.b.new_tab(priv_sp, "https://secret.example/notes").unwrap();
        s.b.tab_mut(p).unwrap().title = "Secret Notes".into();
    });

    // Inside Private: normal tab is never exposed under Already open.
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0);
    type_text(&mut rt, "fieldnotes.co/dolomites");
    let items_priv = rt.state.results();
    assert_eq!(items_priv[0].kind, Kind::Open);
    assert_eq!(items_priv[0].subtitle, "Open");
    assert!(items_priv.iter().all(|it| it.title != "Normal Dolomites"));
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("section-Already open")));

    // Inside Private: private tab IS offered under Already open with "Private" context.
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0);
    type_text(&mut rt, "secret.example/notes");
    let items_priv_dup = rt.state.results();
    assert_eq!(items_priv_dup[0].kind, Kind::Open);
    assert_eq!(items_priv_dup[0].subtitle, "Open in a new tab");
    assert_eq!(items_priv_dup[1].title, "Secret Notes");
    assert_eq!(items_priv_dup[1].subtitle, "Private");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("section-Already open")));

    // Back in normal Personal space: private tab never leaks.
    let personal_id = rt.state.b.spaces.iter().find(|sp| !sp.private).unwrap().id;
    rt.update(|s, tx| {
        s.close_bar(tx);
        s.switch_space(personal_id);
        s.open_bar(BarMode::NewTab, tx);
    });
    rt.frame(1.0);
    type_text(&mut rt, "secret.example/notes");
    let items_norm = rt.state.results();
    assert_eq!(items_norm[0].kind, Kind::Open);
    assert_eq!(items_norm[0].subtitle, "Open");
    assert!(items_norm.iter().all(|it| it.title != "Secret Notes"));
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("section-Already open")));
}

#[test]
fn duplicate_bar_redraw_stays_within_budget() {
    let mut rt = runtime_with(|s| {
        let sp = s.b.active_space;
        for i in 0..80 {
            let t = s.b.new_tab(sp, &format!("https://example.org/page-{i}")).unwrap();
            s.b.tab_mut(t).unwrap().title = format!("Page {i}");
        }
        let target = s.b.new_tab(sp, "https://fieldnotes.co/dolomites").unwrap();
        s.b.tab_mut(target).unwrap().title = "The Dolomites".into();
        s.bar.open = true;
        s.bar.query = rune::TextEdit::new("fieldnotes.co/dolomites");
        s.bar.last_len = s.bar.query.text.len();
    });
    rt.frame(1.0);

    // Selection stepping across 80 tabs must produce valid results and idle with 0 redraws once settled.
    let items = rt.state.results();
    assert!(items.iter().any(|it| it.title == "The Dolomites"));
    for i in 0..20 {
        rt.state.bar.sel = i % items.len().max(1);
        rt.frame(1.0 / 60.0);
    }
    let before = redraws();
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(redraws() - before, 0, "settled duplicate bar must not burn idle redraws");
}
