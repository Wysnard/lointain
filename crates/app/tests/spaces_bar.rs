//! Regression tests for Spaces in the native command bar (`BarScope::Space`):
//! - Default Web Search using REAL configured search engine even for exact Space names.
//! - Suggestion arrival never displaces row 0 (Search) or row 1 (exact matching Space).
//! - ↓ Enter switches to Space; ↓ Tab or clicking `⇥ Options` opens scoped Space pill.
//! - Inside scoped Space pill: switch, keep current page (preserves original tab, no duplicates,
//!   excludes unsupported internal pages), move current regular tab (preserves Regular tier, Undo),
//!   scoped open tabs & kept links selectable and searchable (including closed kept links).
//! - Escape / Backspace / chip click returns to the exact same query AND selection.
//! - Current Space opens useful actions directly on Enter or Tab.
//! - Private isolation, stale target safety, real URL navigation, search scopes, and compact geometry.

use std::time::{Duration, Instant};

use lointain::bar;
use lointain::state::{BarMode, State};
use lointain::suggest::{self, Suggester};
use lointain_core::commands::{Kind, Target};
use lointain_core::scope::{self, BarScope, FollowupTarget};
use lointain_core::{SpaceId, TabId, TabKind};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

fn press(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
}

fn type_text(rt: &mut Runtime<State>, s: &str) {
    for c in s.chars() {
        press(rt, Key::Text(c.to_string()));
    }
}

fn runtime_with(setup: impl FnOnce(&mut State), size: (f32, f32)) -> Runtime<State> {
    let mut s = State::demo();
    s.bar_inline = true;
    setup(&mut s);
    let mut rt = Runtime::new(s, bar::view, size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0);
    rt
}

fn wait_for(timeout: Duration, mut f: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[test]
fn custom_engine_exact_space_defaults_to_web_search_and_survives_suggestions_and_inline_completion() {
    let sug = Suggester::with_fetcher(Duration::from_millis(10), || {}, |_url, q| {
        vec![format!("{q} from home"), format!("{q}out"), format!("{q}day")]
    });
    let mut rt = runtime_with(
        |s| {
            s.config.search.name = "Kagi".into();
            s.config.search.url = "https://kagi.com/search?q={}".into();
            // Seed history that would otherwise trigger inline completion for "work" -> "workday.com".
            for i in 0..8 {
                lointain_core::session::visit(&mut s.history, "https://workday.com/home", "Workday", 50 + i, 1000);
            }
            s.suggester = Some(sug);
        },
        (1280.0, 1024.0),
    );
    let work_id = rt.state.b.spaces[1].id;

    type_text(&mut rt, "Work");
    assert_eq!(rt.state.inline_completion(), None, "exact Space name suppresses history host completion");
    let before = rt.state.results();
    assert_eq!(before[0].kind, Kind::Search);
    assert_eq!(before[0].title, "Work");
    assert_eq!(before[0].subtitle, "Search Kagi");
    assert_eq!(before[0].target, Target::Search("https://kagi.com/search?q=Work".into()));
    assert_eq!(before[1].kind, Kind::Space);
    assert_eq!(before[1].target, Target::Space(work_id));

    // Wait for real search suggestions to arrive while "Work" is typed.
    assert!(
        wait_for(Duration::from_secs(2), || suggest::poll(&mut rt.state)),
        "search suggestions arrived"
    );
    rt.frame(1.0 / 60.0);

    let after = rt.state.results();
    assert_eq!(after[0].target, Target::Search("https://kagi.com/search?q=Work".into()), "row 0 stays real configured engine search");
    assert_eq!(after[1].target, Target::Space(work_id), "row 1 stays exact Space even after suggestions arrive");
    assert_eq!(after[2].kind, Kind::Search);
    assert_eq!(after[2].target, Target::Search("https://kagi.com/search?q=Work+from+home".into()));

    // Pressing Enter at sel=0 runs the REAL configured engine search.
    press(&mut rt, Key::Enter);
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.b.active_tab().unwrap().url, "https://kagi.com/search?q=Work");
    assert_eq!(rt.state.b.current().name, "Personal", "Enter on row 0 searched instead of switching Space");

    // Reopen, type "Work", press Down -> Enter switches to Work even after suggestions arrive.
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0);
    type_text(&mut rt, "Work");
    press(&mut rt, Key::Down);
    assert_eq!(rt.state.bar.sel, 1);
    assert!(
        wait_for(Duration::from_secs(2), || suggest::poll(&mut rt.state)),
        "suggestions arrived while Space row selected"
    );
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.bar.sel, 1, "selection stays on Work Space after suggestions arrive");
    assert_eq!(rt.state.results()[1].target, Target::Space(work_id));
    press(&mut rt, Key::Enter);
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.b.active_space, work_id, "↓ Enter switched to Work");
}

#[test]
fn space_pill_tab_options_keep_move_undo_closed_kept_search_and_esc_restore() {
    let mut rt = runtime_with(
        |s| {
            let work = s.b.spaces[1].id;
            let _ = s.b.add_kept_link(work, "https://www.figma.com/design/air-components", "Air · Component library", None, None);
            let _ = s.b.add_kept_link(work, "https://developer.apple.com/hig", "Human Interface Guidelines", None, None);
        },
        (1280.0, 1024.0),
    );
    let personal_id = rt.state.b.active_space;
    let work_id = rt.state.b.spaces[1].id;
    let active_tab_id = rt.state.b.current().active.expect("active regular tab in Personal");
    let active_url = rt.state.b.tab(active_tab_id).unwrap().url.clone();
    assert_eq!(rt.state.b.current().tab_kind(active_tab_id), Some(TabKind::Regular));

    // 1. Type "Work", press Down -> Space Work highlighted with ⇥ Options pill.
    type_text(&mut rt, "Work");
    press(&mut rt, Key::Down);
    assert_eq!(rt.state.bar.sel, 1);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("mode-pill")), "Options button visible on Space row");

    // 2. Press Tab -> enters BarScope::Space(work_id).
    press(&mut rt, Key::Tab);
    assert_eq!(rt.state.bar.scope, Some(BarScope::Space(work_id)));
    assert_eq!(rt.state.bar.query.text, "");
    let fups = rt.state.scope_items();
    assert_eq!(fups[0].target, FollowupTarget::Space(work_id));
    assert!(fups.iter().any(|r| r.target == FollowupTarget::KeepCurrentInSpace(work_id)));
    assert!(fups.iter().any(|r| r.target == FollowupTarget::MoveActiveTabToSpace(work_id)));
    assert!(fups.iter().any(|r| r.title == "Linear — My issues"), "open tab listed");
    assert!(
        fups.iter().any(|r| r.title == "Air · Component library" && r.badge == Some("Closed")),
        "closed kept link listed with Closed badge"
    );

    // 3. Escape returns to exact same query ("Work") AND selection (sel == 1, Space Work)!
    press(&mut rt, Key::Escape);
    assert!(rt.state.bar.open);
    assert_eq!(rt.state.bar.scope, None);
    assert_eq!(rt.state.bar.query.text, "Work");
    assert_eq!(rt.state.bar.sel, 1, "Esc restores exact selection on Work");

    // 4. Clicking Options (`mode-pill`) opens scoped Work Space pill, and clicking chip (`scope-chip`) pops back to same query & sel!
    rt.click("mode-pill");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.bar.scope, Some(BarScope::Space(work_id)));
    rt.click("scope-chip");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.bar.scope, None);
    assert_eq!(rt.state.bar.query.text, "Work");
    assert_eq!(rt.state.bar.sel, 1);

    // 5. Keep current page in Work: preserves original tab in Personal, adds resting kept link in Work, no duplicate offered afterwards!
    press(&mut rt, Key::Tab);
    let keep_idx = rt
        .state
        .scope_items()
        .iter()
        .position(|r| r.target == FollowupTarget::KeepCurrentInSpace(work_id))
        .expect("keep row");
    for _ in 0..keep_idx {
        press(&mut rt, Key::Down);
    }
    press(&mut rt, Key::Enter);
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.b.active_space, personal_id, "stay in Personal after keep");
    assert_eq!(rt.state.b.current().active, Some(active_tab_id), "original tab preserved as active in Personal");
    assert_eq!(rt.state.b.current().tab_kind(active_tab_id), Some(TabKind::Regular), "original tab remains regular");
    assert!(rt.state.b.has_kept_url(work_id, &active_url), "page kept in Work");
    assert_eq!(rt.state.toast.active().map(|t| t.message.as_str()), Some("Kept in Work"));

    // Reopen Work scope: Keep action is now suppressed (no duplicate kept)!
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0);
    type_text(&mut rt, "Work");
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Tab);
    assert!(
        rt.state.scope_items().iter().all(|r| r.target != FollowupTarget::KeepCurrentInSpace(work_id)),
        "duplicate Keep link must not be offered when URL is already kept in Work"
    );

    // 6. Move current regular tab to Work: preserves Regular tier, stays in Personal, Undo reverses cleanly!
    let move_idx = rt
        .state
        .scope_items()
        .iter()
        .position(|r| r.target == FollowupTarget::MoveActiveTabToSpace(work_id))
        .expect("move row");
    for _ in 0..move_idx {
        press(&mut rt, Key::Down);
    }
    press(&mut rt, Key::Enter);
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.b.active_space, personal_id, "stay in Personal after move");
    assert_eq!(rt.state.b.tab(active_tab_id).map(|t| t.space), Some(work_id));
    assert_eq!(
        rt.state.b.space(work_id).and_then(|s| s.tab_kind(active_tab_id)),
        Some(TabKind::Regular),
        "moved regular tab preserves Regular tier"
    );
    assert_eq!(rt.state.toast.active().map(|t| t.message.as_str()), Some("Moved to Work"));

    // Undo restores the regular tab back to Personal as active!
    rt.state.undo_move();
    assert_eq!(rt.state.b.tab(active_tab_id).map(|t| t.space), Some(personal_id));
    assert_eq!(rt.state.b.current().active, Some(active_tab_id));
    assert_eq!(rt.state.b.current().tab_kind(active_tab_id), Some(TabKind::Regular));

    // 7. Search inside Work scope for a closed kept link ("component") and reopen it!
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0);
    type_text(&mut rt, "Work");
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Tab);
    type_text(&mut rt, "component");
    let filtered = rt.state.scope_items();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].title, "Air · Component library");
    let closed_id = match filtered[0].target {
        FollowupTarget::SelectTab(id) => id,
        ref other => panic!("expected SelectTab, got {other:?}"),
    };
    assert!(!rt.state.b.tab(closed_id).unwrap().open, "kept link starts closed");
    press(&mut rt, Key::Enter);
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.b.active_space, work_id);
    assert_eq!(rt.state.b.current().active, Some(closed_id));
    assert!(rt.state.b.tab(closed_id).unwrap().open, "selecting closed kept link reopens it");
}

#[test]
fn current_space_actions_and_unsupported_internal_pages_excluded_from_keep() {
    let mut rt = runtime_with(|_| {}, (1280.0, 1024.0));
    let personal_id = rt.state.b.active_space;
    let work_id = rt.state.b.spaces[1].id;

    // 1. Typing current Space name ("Personal"): row 0 = Search, row 1 = Personal ("Show actions").
    type_text(&mut rt, "Personal");
    press(&mut rt, Key::Down);
    assert_eq!(rt.state.results()[1].target, Target::Space(personal_id));
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Show actions")));

    // Pressing Enter on current Space opens its scoped Space pill directly (does not close bar).
    press(&mut rt, Key::Enter);
    assert!(rt.state.bar.open);
    assert_eq!(rt.state.bar.scope, Some(BarScope::Space(personal_id)));
    let items = rt.state.scope_items();
    assert!(items.iter().all(|r| r.target != FollowupTarget::Space(personal_id)), "no redundant Switch to Personal");
    assert!(items.iter().all(|r| r.target != FollowupTarget::MoveActiveTabToSpace(personal_id)), "no redundant Move to Personal");
    assert!(items.iter().any(|r| r.target == FollowupTarget::KeepCurrentInSpace(personal_id)));
    assert!(items.iter().any(|r| r.target == FollowupTarget::Action(lointain_core::commands::Action::Appearance)));
    assert!(items.iter().any(|r| r.target == FollowupTarget::Action(lointain_core::commands::Action::NewKeptFolder)));

    // Esc returns to "Personal" at sel 1.
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.bar.query.text, "Personal");
    assert_eq!(rt.state.bar.sel, 1);

    // 2. When active tab is an internal page (lointain://settings or lointain://history), Keep is excluded!
    for internal in [lointain_core::url::SETTINGS_URL, lointain_core::url::HISTORY_URL, "chrome://extensions", "about:blank"] {
        assert!(!scope::is_keepable_url(internal), "{internal} must not be keepable");
    }
    let settings_tab = rt.state.b.new_tab(personal_id, lointain_core::url::SETTINGS_URL).unwrap();
    rt.state.b.tab_mut(settings_tab).unwrap().title = "Settings".into();
    let _ = rt.state.b.select_tab(settings_tab);

    let work_rows = scope::space_scope_followups(&rt.state.b, work_id, "");
    assert!(
        work_rows.iter().all(|r| r.target != FollowupTarget::KeepCurrentInSpace(work_id)),
        "internal settings page must not offer Keep in Work"
    );
    let kept_before = rt.state.b.space(work_id).unwrap().kept.len();
    rt.state.keep_current_in_space(work_id);
    assert_eq!(rt.state.b.space(work_id).unwrap().kept.len(), kept_before, "direct keep refuses internal page");

    // 3. When active tab is already a Kept/Pinned tab (not Regular), Move regular tab is NOT offered.
    let pinned_id = rt.state.b.current().pinned[0];
    let _ = rt.state.b.select_tab(pinned_id);
    let work_rows_pinned = scope::space_scope_followups(&rt.state.b, work_id, "");
    assert!(
        work_rows_pinned.iter().all(|r| r.target != FollowupTarget::MoveActiveTabToSpace(work_id)),
        "Move this tab only applies to regular tabs"
    );
    assert!(
        work_rows_pinned.iter().any(|r| r.target == FollowupTarget::KeepCurrentInSpace(work_id)),
        "Keep this page still works from a pinned web page into another Space"
    );
}

#[test]
fn private_isolation_and_stale_targets_are_enforced() {
    let mut rt = runtime_with(
        |s| {
            let work = s.b.spaces[1].id;
            let _ = s.b.add_kept_link(work, "https://normal.example/secret-work", "Normal Work Kept", None, None);
            let (priv_id, _) = s.b.open_private("Private");
            let pt = s.b.new_tab(priv_id, "https://private.example/secret-doc").unwrap();
            s.b.tab_mut(pt).unwrap().title = "Private Secret Doc".into();
            s.b.tab_mut(pt).unwrap().loading = false;
        },
        (1280.0, 1024.0),
    );
    let work_id = rt.state.b.spaces[1].id;
    let priv_id = rt.state.b.private_space().unwrap();
    let priv_tab = rt.state.b.current().active.unwrap();
    let normal_work_tab = rt.state.b.space(work_id).unwrap().tabs[0];

    // 1. Inside Private browsing: typing "Work" still defaults to Search, shows Work to switch,
    //    NEVER shows ⇥ Options, and Tab refuses to enter normal Space scope.
    type_text(&mut rt, "Work");
    press(&mut rt, Key::Down);
    let rows = rt.state.results();
    assert_eq!(rows[0].kind, Kind::Search);
    assert_eq!(rows[1].target, Target::Space(work_id));
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("mode-pill")), "no Space Options pill in Private");
    press(&mut rt, Key::Tab);
    assert_eq!(rt.state.bar.scope, None, "Tab refuses to open normal Space scope inside Private");

    // 2. Defensive check: even if space_scope_followups is queried from Private, zero normal tabs/kept links
    //    and zero keep/move actions cross the private boundary.
    let priv_view_of_work = scope::space_scope_followups(&rt.state.b, work_id, "");
    assert!(priv_view_of_work.iter().all(|r| r.target != FollowupTarget::KeepCurrentInSpace(work_id)));
    assert!(priv_view_of_work.iter().all(|r| r.target != FollowupTarget::MoveActiveTabToSpace(work_id)));
    assert!(priv_view_of_work.iter().all(|r| !matches!(r.target, FollowupTarget::SelectTab(_))), "no normal tabs leak into Private");

    // Direct calls cannot keep or move a private tab into Work, nor select a normal tab via FollowupTarget.
    let work_kept_before = rt.state.b.space(work_id).unwrap().kept.len();
    let work_tabs_before = rt.state.b.space(work_id).unwrap().tabs.len();
    rt.state.keep_current_in_space(work_id);
    rt.state.move_active_regular_to_space(work_id);
    assert_eq!(rt.state.b.space(work_id).unwrap().kept.len(), work_kept_before);
    assert_eq!(rt.state.b.space(work_id).unwrap().tabs.len(), work_tabs_before);
    assert_eq!(rt.state.b.tab(priv_tab).map(|t| t.space), Some(priv_id));

    // Private Space itself can never be scoped.
    let priv_scope = scope::space_scope_followups(&rt.state.b, priv_id, "");
    assert_eq!(priv_scope.len(), 1);
    assert_eq!(priv_scope[0].target, FollowupTarget::Cancel);

    // 3. Stale target safety: deleted Space and missing Tab render and execute safely with zero panic.
    let stale_space = SpaceId(999_999);
    let stale_tab = TabId(999_999);
    rt.state.bar.scope = Some(BarScope::Space(stale_space));
    rt.frame(1.0 / 60.0);
    let stale_rows = rt.state.scope_items();
    assert_eq!(stale_rows.len(), 1);
    assert_eq!(stale_rows[0].target, FollowupTarget::Cancel);
    rt.state.keep_current_in_space(stale_space);
    rt.state.move_active_regular_to_space(stale_space);
    rt.update(|s, tx| {
        s.choose_followup(
            Some(scope::FollowupItem {
                kind: Kind::Tab,
                title: "Gone".into(),
                subtitle: String::new(),
                action_label: "Open",
                target: FollowupTarget::SelectTab(stale_tab),
                badge: None,
                group: None,
                danger: false,
            }),
            false,
            false,
            tx,
        );
    });
    // Cross-private SelectTab also refused cleanly.
    rt.update(|s, tx| {
        s.choose_followup(
            Some(scope::FollowupItem {
                kind: Kind::Tab,
                title: "Normal".into(),
                subtitle: String::new(),
                action_label: "Open",
                target: FollowupTarget::SelectTab(normal_work_tab),
                badge: None,
                group: None,
                danger: false,
            }),
            false,
            false,
            tx,
        );
    });
    assert_eq!(rt.state.b.active_space, priv_id, "cross-private SelectTab must not switch out of Private");
}

#[test]
fn real_urls_search_scopes_and_compact_space_pill_layout_stay_intact() {
    // 1. Real URL navigation still leads even if a space exists.
    let mut rt = runtime_with(|_| {}, (720.0, 480.0));
    rt.state.slot = Some([252.0, 12.0, 456.0, 456.0]);
    rt.frame(1.0 / 60.0);

    type_text(&mut rt, "example.com");
    assert_eq!(rt.state.results()[0].kind, Kind::Open);
    assert_eq!(rt.state.results()[0].target, Target::Open("https://example.com".into()));

    // 2. Empty bar + Tab still enters SearchPicker.
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0);
    press(&mut rt, Key::Tab);
    assert_eq!(rt.state.bar.scope, Some(BarScope::SearchPicker));
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.bar.scope, None);

    // 3. Compact 720x480 geometry for scoped Work Space pill: chip, input, Back button, list all fit inside window.
    type_text(&mut rt, "Work");
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Tab);
    let elems = rt.elements();
    let bar_r = elems.iter().find(|e| e.key.as_deref() == Some("bar")).unwrap().rect;
    let chip_r = elems.iter().find(|e| e.key.as_deref() == Some("scope-chip")).unwrap().rect;
    let back_r = elems.iter().find(|e| e.key.as_deref() == Some("scope-back")).unwrap().rect;
    assert!(bar_r[0] >= 0.0 && bar_r[0] + bar_r[2] <= 720.0, "compact bar fits inside 720px: {bar_r:?}");
    assert!(bar_r[1] + bar_r[3] <= 480.0, "compact bar fits inside 480px height: {bar_r:?}");
    assert!(chip_r[0] >= bar_r[0] && chip_r[0] + chip_r[2] <= back_r[0], "Space chip sits cleanly before Back button");
    assert!(back_r[0] + back_r[2] <= bar_r[0] + bar_r[2] - 12.0, "Back button stays inside compact bar");
}
