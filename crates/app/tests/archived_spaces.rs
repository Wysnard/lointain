//! Comprehensive integration, replay, keyboard, isolation, Undo, and perf tests for Archived Spaces.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use lointain::bar;
use lointain::spaces_footer;
use lointain::state::{BarMode, State};
use lointain::suggest::{self, Suggester};
use lointain_core::commands::{Action, Kind, Target};
use lointain_core::config::Config;
use lointain_core::scope::{self, BarScope, CommandScope, FollowupTarget};
use lointain_core::theme::Theme;
use lointain_core::{Browser, SpaceColor, SpaceId, TabId};
use lointain_engine::seam::{Replay, Step, World};
use lointain_engine::{Command, Event};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

fn press(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
}

fn press_mods(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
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

fn replay_app(steps: Vec<Step>, setup: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(steps);
    replay.borrow_mut().world = World::default();
    let name = std::thread::current().name().unwrap_or("arch").replace("::", "-");
    let dir = std::env::temp_dir().join(format!("lointain-archived-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = State::with(
        dir,
        Config::default(),
        Theme::default_theme(),
        Browser::first_run(&["Personal".into(), "Work".into(), "Dolomites".into()]),
        vec![],
        Default::default(),
        engine,
    );
    s.set_keymap(Default::default());
    s.bar_inline = true;
    setup(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1280.0, 1024.0), Env::new(true, 1.0));
    rt.frame(0.0);
    (rt, replay)
}

#[test]
fn archived_spaces_are_completely_invisible_by_default_even_exact_name_while_history_and_search_stay_intact() {
    let sug = Suggester::with_fetcher(Duration::from_millis(10), || {}, |_url, q| {
        vec![format!("{q} travel guide"), format!("{q} weather")]
    });
    let mut rt = runtime_with(
        |s| {
            s.config.search.name = "Kagi".into();
            s.config.search.url = "https://kagi.com/search?q={}".into();
            s.suggester = Some(sug);
            let kyoto = s.b.new_space("Kyoto");
            let _ = s.b.set_color(kyoto, SpaceColor::Own("#DF9E88".into()));
            let k1 = s.b.new_tab(kyoto, "https://kyoto.example/ryokan").unwrap();
            s.b.tab_mut(k1).unwrap().title = "Kyoto Ryokan".into();
            let _ = s.b.archive_space(kyoto, 1_797_124_000);

            let dolomites = s.b.new_space("Dolomites");
            let _ = s.b.set_color(dolomites, SpaceColor::Own("#B3AA99".into()));
            let t1 = s.b.new_tab(dolomites, "https://fieldwork.press/dolomites").unwrap();
            s.b.tab_mut(t1).unwrap().title = "Unique Dolomites Tab".into();
            let _ = s.b.add_kept_link(dolomites, "https://forestis.it/rooms", "Forestis Kept Retreat", None, None);
            let _ = s.b.archive_space(dolomites, 1_797_125_000);
            // Independent browsing history remains available even after archiving Dolomites.
            lointain_core::session::visit(&mut s.history, "https://fieldwork.press/dolomites", "The Dolomites — Fieldwork", 99, 1000);
            let personal = s.b.spaces[0].id;
            let _ = s.b.switch_space(personal);
        },
        (1280.0, 1024.0),
    );

    // 1. Exact archived Space name "Kyoto" (with no matching history) keeps configured Web Search (Kagi)
    //    on row 0, never shows archived Space/tabs/kept entries, and suggestions stay clean.
    type_text(&mut rt, "Kyoto");
    let kyoto_rows = rt.state.results();
    assert_eq!(kyoto_rows[0].kind, Kind::Search);
    assert_eq!(kyoto_rows[0].title, "Kyoto");
    assert_eq!(kyoto_rows[0].subtitle, "Search Kagi");
    assert_eq!(kyoto_rows[0].target, Target::Search("https://kagi.com/search?q=Kyoto".into()));
    assert!(kyoto_rows.iter().all(|r| r.kind != Kind::Space), "archived Space must not appear: {kyoto_rows:?}");
    assert!(kyoto_rows.iter().all(|r| r.kind != Kind::Tab), "archived tabs must not appear: {kyoto_rows:?}");
    assert!(
        kyoto_rows.iter().all(|r| r.target != Target::Action(Action::ArchivedSpaces)),
        "exact archived Space name must not surface Archived Spaces command"
    );
    assert!(wait_for(Duration::from_secs(2), || suggest::poll(&mut rt.state)));
    rt.frame(1.0 / 60.0);
    let after_sug = rt.state.results();
    assert_eq!(after_sug[0].target, Target::Search("https://kagi.com/search?q=Kyoto".into()));
    assert!(after_sug.iter().all(|r| r.kind != Kind::Space));

    // 2. Exact archived Space name "Dolomites" where an independent History entry exists:
    //    independent History remains available and configured Web Search (Kagi) is present,
    //    while archived Space, tabs, and kept links stay completely invisible!
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0 / 60.0);
    type_text(&mut rt, "Dolomites");
    let rows = rt.state.results();
    assert!(rows.iter().any(|r| r.kind == Kind::Search && r.target == Target::Search("https://kagi.com/search?q=Dolomites".into())));
    assert!(rows.iter().all(|r| r.kind != Kind::Space), "archived Space must not appear in normal search: {rows:?}");
    assert!(rows.iter().all(|r| r.kind != Kind::Tab), "archived tabs/kept links must not appear in normal search: {rows:?}");
    assert!(
        rows.iter().all(|r| r.target != Target::Action(Action::ArchivedSpaces)),
        "exact archived Space name must not surface Archived Spaces command"
    );
    assert!(
        rows.iter().any(|r| r.kind == Kind::History && r.title == "The Dolomites — Fieldwork"),
        "independent history remains available: {rows:?}"
    );

    // 2. Archived kept link / tab titles are completely absent from normal search.
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0 / 60.0);
    type_text(&mut rt, "Forestis Kept Retreat");
    assert!(rt.state.results().iter().all(|r| r.kind != Kind::Tab));
    assert_eq!(rt.state.results()[0].kind, Kind::Search);

    // 3. Sidebar dots, ordinary switcher, Move tab commands, and tab menu move targets exclude archived Spaces.
    let vis = spaces_footer::SpacesFooterState::default().window(&rt.state.b, rt.state.theme.layout.sidebar_width);
    assert!(rt.state.b.spaces[vis.range()].iter().all(|sp| sp.name != "Dolomites"));
    assert!(scope::space_followups(&rt.state.b, "").iter().all(|r| r.title != "Dolomites"));
    assert!(scope::move_tab_followups(&rt.state.b, "").iter().all(|r| r.title != "Dolomites"));
    assert!(lointain::moves::commands(&rt.state).iter().all(|m| !m.title.contains("Dolomites")));
    let personal = rt.state.b.spaces[0].id;
    assert!(
        lointain::tab_menu::space_move_targets(&rt.state, personal)
            .iter()
            .all(|&sid| rt.state.b.space(sid).is_some_and(|sp| sp.name != "Dolomites"))
    );
}

#[test]
fn explicit_archived_spaces_picker_filters_restores_and_confirms_permanent_delete_safely() {
    let mut rt = runtime_with(
        |s| {
            let studio = s.b.new_space("Studio move");
            let _ = s.b.set_color(studio, SpaceColor::Own("#89BBA7".into()));
            let st1 = s.b.new_tab(studio, "https://studio.example/plan").unwrap();
            s.b.tab_mut(st1).unwrap().title = "Floorplan".into();
            let _ = s.b.add_kept_link(studio, "https://studio.example/budget", "Budget", None, None);
            let _ = s.b.archive_space(studio, 100);

            let kyoto = s.b.new_space("Kyoto");
            let _ = s.b.set_color(kyoto, SpaceColor::Own("#DF9E88".into()));
            let k1 = s.b.new_tab(kyoto, "https://kyoto.example/ryokan").unwrap();
            s.b.tab_mut(k1).unwrap().title = "Ryokan".into();
            let _ = s.b.add_kept_link(kyoto, "https://kyoto.example/trains", "JR Pass", None, None);
            let _ = s.b.add_kept_link(kyoto, "https://kyoto.example/map", "Kyoto Map", None, None);
            let _ = s.b.archive_space(kyoto, 200);

            lointain_core::session::visit(&mut s.history, "https://kyoto.example/ryokan", "Ryokan", 50, 1000);
            let personal = s.b.spaces[0].id;
            let _ = s.b.switch_space(personal);
        },
        (1280.0, 1024.0),
    );
    let kyoto_arch_id = rt.state.b.archived.iter().find(|a| a.name == "Kyoto").unwrap().id;

    // 1. Explicit "Archived Spaces" command opens searchable scoped pill (most recently archived first).
    type_text(&mut rt, "Archived Spaces");
    assert_eq!(rt.state.results()[0].target, Target::Action(Action::ArchivedSpaces));
    press(&mut rt, Key::Enter);
    assert!(rt.state.bar.open);
    assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::ArchivedSpaces)));
    let items = rt.state.scope_items();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].title, "Kyoto");
    assert_eq!(items[0].subtitle, "1 tab · 2 kept links");
    assert_eq!(items[1].title, "Studio move");
    assert_eq!(items[1].subtitle, "1 tab · 1 kept link");

    // 2. Filter by Space name works; non-match shows "No matching Spaces".
    type_text(&mut rt, "Kyo");
    assert_eq!(rt.state.scope_items().len(), 1);
    assert_eq!(rt.state.scope_items()[0].title, "Kyoto");
    type_text(&mut rt, "zzz");
    assert!(rt.state.scope_items().is_empty());
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("No matching Spaces")));
    for _ in 0..3 {
        press(&mut rt, Key::Backspace);
    }
    assert_eq!(rt.state.bar.query.text, "Kyo");

    // 3. Clicking the inline Trash button opens separate permanent delete confirmation with safe Cancel on row 0!
    rt.click(&format!("archive-erase-{}", kyoto_arch_id.0));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::DeleteArchivedSpace(kyoto_arch_id))));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("archive-review-card")));
    let del_rows = rt.state.scope_items();
    assert_eq!(del_rows[0].target, FollowupTarget::Cancel, "Cancel is row 0 by default so accidental Enter is safe");
    assert_eq!(del_rows[1].target, FollowupTarget::ConfirmDeleteArchivedSpace(kyoto_arch_id));

    // Pressing Enter immediately safely cancels and returns to Archived Spaces with "Kyo" filter preserved!
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::ArchivedSpaces)));
    assert_eq!(rt.state.bar.query.text, "Kyo");
    assert!(rt.state.b.archived_space(kyoto_arch_id).is_some(), "Cancel kept Kyoto archived");

    // Keyboard permanent delete trigger (Cmd+Backspace) -> typing "no" + Enter safely cancels; Escape also cancels!
    press_mods(&mut rt, Key::Backspace, Mods { cmd: true, ..Default::default() });
    assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::DeleteArchivedSpace(kyoto_arch_id))));
    type_text(&mut rt, "no");
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::ArchivedSpaces)));
    assert!(rt.state.b.archived_space(kyoto_arch_id).is_some());

    // Confirming permanent delete (Down -> Enter) removes Kyoto permanently, leaves history intact,
    // and returns to Archived Spaces with filter cleared.
    press(&mut rt, Key::Delete);
    assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::DeleteArchivedSpace(kyoto_arch_id))));
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::ArchivedSpaces)));
    assert_eq!(rt.state.bar.query.text, "");
    assert!(rt.state.b.archived_space(kyoto_arch_id).is_none(), "Kyoto permanently deleted");
    assert!(rt.state.history.iter().any(|h| h.url == "https://kyoto.example/ryokan"), "browsing history unchanged");
    assert_eq!(rt.state.scope_items().len(), 1);
    assert_eq!(rt.state.scope_items()[0].title, "Studio move");

    // 4. Restore "Studio move" via click on row 0 closes bar, switches to Studio move, restores colour & tabs, offers Undo.
    rt.click("followup-0");
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.b.current().name, "Studio move");
    assert_eq!(rt.state.b.current().color.as_deref(), Some("#89BBA7"));
    assert_eq!(rt.state.b.current().tabs.len(), 1);
    assert_eq!(rt.state.b.current().kept.len(), 1);
    assert!(rt.state.b.archived.is_empty());
    assert_eq!(rt.state.toast.active().map(|t| t.message.as_str()), Some("Studio move restored"));

    // Undo re-archives Studio move; then Restore via Enter works identically.
    rt.state.undo_move();
    assert_eq!(rt.state.b.archived.len(), 1);
    rt.update(|s, tx| s.open_archived_spaces_picker(tx));
    rt.frame(1.0 / 60.0);
    press(&mut rt, Key::Enter);
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.b.current().name, "Studio move");
    assert!(rt.state.b.archived.is_empty());

    // 5. Reopening Archived Spaces when empty shows "No archived Spaces".
    rt.update(|s, tx| s.open_archived_spaces_picker(tx));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.scope_items().is_empty());
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("No archived Spaces")));
}

#[test]
fn archive_via_current_background_and_sidebar_space_actions_with_confirmation_and_undo_safety() {
    let mut rt = runtime_with(|_| {}, (1280.0, 1024.0));
    let personal_id = rt.state.b.spaces[0].id;
    let work_id = rt.state.b.spaces[1].id;
    assert_eq!(rt.state.b.active_space, personal_id);

    // 1. Archive background Space ("Work") via Space scoped pill (BarScope::Space(work_id)):
    type_text(&mut rt, "Work");
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Tab);
    assert_eq!(rt.state.bar.scope, Some(BarScope::Space(work_id)));
    let arch_idx = rt
        .state
        .scope_items()
        .iter()
        .position(|r| matches!(r.target, FollowupTarget::EnterScope(CommandScope::ArchiveSpace { space: Some(id), .. }) if id == work_id))
        .expect("Archive Space… action inside background Space scope");
    for _ in 0..arch_idx {
        press(&mut rt, Key::Down);
    }
    press(&mut rt, Key::Enter);
    assert_eq!(
        rt.state.bar.scope,
        Some(BarScope::Command(CommandScope::ArchiveSpace { space: Some(work_id), from_space_scope: true }))
    );
    assert!(rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains("unsaved edits"))));

    // Escape returns cleanly to BarScope::Space(work_id); second Escape returns to "Work" sel=1!
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.bar.scope, Some(BarScope::Space(work_id)));
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.bar.scope, None);
    assert_eq!(rt.state.bar.query.text, "Work");
    assert_eq!(rt.state.bar.sel, 1);

    // Confirm archiving background Space "Work": stays in Personal, archives Work, shows Undo toast.
    press(&mut rt, Key::Tab);
    for _ in 0..arch_idx {
        press(&mut rt, Key::Down);
    }
    press(&mut rt, Key::Enter);
    press(&mut rt, Key::Enter);
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.b.active_space, personal_id, "archiving background Space stays in Personal");
    assert!(rt.state.b.space(work_id).is_none());
    assert_eq!(rt.state.b.archived.len(), 1);
    assert_eq!(rt.state.b.archived[0].name, "Work");
    assert_eq!(rt.state.toast.active().map(|t| t.message.as_str()), Some("Work archived"));

    // 2. Make a newer edit in Personal (open a new tab), then click Undo on "Work archived":
    //    Work returns to index 1 WITHOUT losing Personal's newer tab!
    let newer_tab = rt.state.b.new_tab(personal_id, "https://newer.example/edit").unwrap();
    rt.state.undo_move();
    assert_eq!(rt.state.b.spaces[1].name, "Work", "Undo restores Work to its original index");
    assert_eq!(rt.state.b.active_space, personal_id, "Undo of background archive stays in Personal");
    assert!(rt.state.b.tab(newer_tab).is_some(), "Undo of archive NEVER loses newer edits in other Spaces");

    // 3. Stale Undo after permanent delete NEVER resurrects the deleted archive!
    let work_id2 = rt.state.b.spaces[1].id;
    // Also close a regular tab in Work first so it enters self.closed, then archive Work -> ⇧⌘T must NOT resurrect it!
    let work_tab = rt.state.b.space(work_id2).unwrap().tabs[0];
    rt.state.close(work_tab);
    assert!(!rt.state.closed.is_empty());
    rt.state.archive_space(work_id2);
    assert!(rt.state.closed.iter().all(|(sp, _)| *sp != work_id2), "archiving purges stale reopen queue for that Space");
    let work_arch_id = rt.state.b.archived[0].id;
    assert!(rt.state.can_undo_move());
    assert!(rt.state.delete_archived_space(work_arch_id));
    assert!(!rt.state.can_undo_move(), "permanent delete invalidates Undo");
    rt.state.undo_move();
    assert!(rt.state.b.archived.is_empty() && rt.state.b.spaces.iter().all(|s| s.name != "Work"), "stale Undo must never resurrect deleted archive");

    // 4. Stale Undo of Restore after newer edits inside restored Space NEVER loses those edits!
    let reading_id = rt.state.b.spaces.iter().find(|s| s.name == "Reading").unwrap().id;
    rt.state.archive_space(reading_id);
    let reading_arch = rt.state.b.archived[0].id;
    rt.state.restore_archived_space(reading_arch);
    let restored_reading = rt.state.b.active_space;
    assert_eq!(rt.state.b.current().name, "Reading");
    assert!(rt.state.can_undo_move());
    // Edit restored Reading Space by opening a tab: Undo must refuse to discard this newer edit!
    let edit_tab = rt.state.b.new_tab(restored_reading, "https://fresh.example/work").unwrap();
    assert!(!rt.state.can_undo_move(), "newer edit inside restored Space invalidates Undo of Restore");
    rt.state.undo_move();
    assert!(rt.state.b.space(restored_reading).is_some() && rt.state.b.tab(edit_tab).is_some(), "newer edit preserved");

    // 5. Archiving via sidebar Space dot right-click (`tab_menu::MenuTarget::Space`) opens confirmation,
    //    and final normal Space can never be archived!
    let reading_now = rt.state.b.spaces.iter().find(|s| s.name == "Reading").unwrap().id;
    rt.state.open_space_menu_at(reading_now, [60.0, 834.0, 28.0, 28.0], format!("space-{}", reading_now.0), false);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.tab_menu.is_some());
    rt.update(|s, tx| s.run_tab_menu_action(lointain::tab_menu::Action::ArchiveSpace(reading_now), tx));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.bar.scope,
        Some(BarScope::Command(CommandScope::ArchiveSpace { space: Some(reading_now), from_space_scope: false }))
    );
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.b.normal_space_count(), 1, "only Personal remains");

    // Final normal Space ("Personal") is protected everywhere!
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0 / 60.0);
    type_text(&mut rt, "archive");
    assert!(
        rt.state.results().iter().all(|r| r.target != Target::Action(Action::ArchiveSpace)),
        "Archive command hidden when only 1 normal Space remains"
    );
    let last_rows = scope::archive_space_followups(&rt.state.b, Some(personal_id), "");
    assert!(last_rows.iter().all(|r| !matches!(r.target, FollowupTarget::ConfirmArchiveSpace(_))));
    assert_eq!(last_rows[0].badge, Some("Protected"));
}

#[test]
fn private_browsing_strictly_isolates_archived_spaces() {
    let mut rt = runtime_with(
        |s| {
            let work = s.b.spaces[1].id;
            let _ = s.b.archive_space(work, 100);
            let (priv_id, _) = s.b.open_private("Private");
            let _ = s.b.new_tab(priv_id, "https://private.example/secret");
        },
        (1280.0, 1024.0),
    );
    let arch_id = rt.state.b.archived[0].id;
    let priv_id = rt.state.b.private_space().unwrap();

    // Command bar in Private hides both ArchivedSpaces and ArchiveSpace.
    type_text(&mut rt, "Archived Spaces");
    assert!(rt.state.results().iter().all(|r| r.target != Target::Action(Action::ArchivedSpaces)));
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0 / 60.0);
    type_text(&mut rt, "archive");
    assert!(rt.state.results().iter().all(|r| r.target != Target::Action(Action::ArchiveSpace)));

    // Direct calls from Private refuse cleanly without touching normal archives or Private space.
    rt.update(|s, tx| s.open_archived_spaces_picker(tx));
    assert_ne!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::ArchivedSpaces)));
    rt.state.archive_space(priv_id);
    rt.state.restore_archived_space(arch_id);
    assert!(!rt.state.delete_archived_space(arch_id));
    assert_eq!(rt.state.b.archived.len(), 1);
    assert_eq!(rt.state.b.active_space, priv_id);
    assert!(scope::archived_spaces_followups(&rt.state.b, "").is_empty());
}

#[test]
fn replay_closes_running_pages_on_archive_and_restores_lazily_without_eager_loads() {
    let (mut rt, replay) = replay_app(vec![Step::Got(Event::Ready)], |_| {});
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    let work_id: SpaceId = rt.state.b.spaces[1].id;
    let dolomites_id: SpaceId = rt.state.b.spaces[2].id;
    rt.state.switch_space(work_id);

    // Create 2 running web tabs, 1 closed kept link (never created), and 1 native History tab (never created).
    let tab_a: TabId = rt.state.open_new_tab("https://a.example/one").unwrap();
    let tab_b: TabId = rt.state.open_new_tab("https://b.example/two").unwrap();
    let closed_kept = rt.state.b.add_kept_link(work_id, "https://kept.example/doc", "Kept Doc", None, None).unwrap();
    let hist_tab = rt.state.open_new_tab(lointain_core::url::HISTORY_URL).unwrap();
    rt.state.select(tab_b);
    assert!(rt.state.created.contains(&tab_a));
    assert!(rt.state.created.contains(&tab_b));
    assert!(!rt.state.created.contains(&closed_kept));
    assert!(!rt.state.created.contains(&hist_tab));

    // Archive Work -> must send CloseTab for tab_a and tab_b ONLY (never closed_kept or hist_tab).
    let sent_before_archive = replay.borrow().sent.len();
    rt.state.archive_space(work_id);
    let archive_cmds: Vec<Command> = replay.borrow().sent[sent_before_archive..].to_vec();
    assert!(archive_cmds.contains(&Command::CloseTab(tab_a.0)), "running tab_a closed: {archive_cmds:?}");
    assert!(archive_cmds.contains(&Command::CloseTab(tab_b.0)), "running tab_b closed: {archive_cmds:?}");
    assert!(!archive_cmds.contains(&Command::CloseTab(closed_kept.0)), "closed kept link had no CEF page");
    assert!(!archive_cmds.contains(&Command::CloseTab(hist_tab.0)), "native tab had no CEF page");
    assert!(!rt.state.created.contains(&tab_a) && !rt.state.created.contains(&tab_b));

    // Restore Work -> safe lazy loading: ONLY the active web tab (`b.example/two`) gets CreateTab!
    let work_arch = rt.state.b.archived[0].id;
    let sent_before_restore = replay.borrow().sent.len();
    rt.state.restore_archived_space(work_arch);
    let restore_cmds: Vec<Command> = replay.borrow().sent[sent_before_restore..].to_vec();
    let created_urls: Vec<String> = restore_cmds
        .iter()
        .filter_map(|c| match c {
            Command::CreateTab { url, .. } => Some(url.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(created_urls, vec!["https://b.example/two".to_string()], "only active tab loads lazily: {restore_cmds:?}");

    // Undo of Restore closes the newly created active tab and re-archives cleanly!
    let active_after_restore = rt.state.b.current().active.unwrap();
    let sent_before_undo = replay.borrow().sent.len();
    rt.state.undo_move();
    let undo_cmds: Vec<Command> = replay.borrow().sent[sent_before_undo..].to_vec();
    assert!(undo_cmds.contains(&Command::CloseTab(active_after_restore.0)), "Undo of Restore closes created page");
    assert_eq!(rt.state.b.archived.len(), 1);
    assert_eq!(rt.state.b.archived[0].id, work_arch, "Undo of Restore preserves original ArchiveId");
    let _ = dolomites_id;
}

#[test]
fn archived_scopes_idle_with_zero_redraws_and_fit_compact_720x480_viewport() {
    // 1. Perf gate: idle frames with ArchivedSpaces picker open ask for 0 redraws and 0 host/engine calls.
    let (mut rt, replay) = replay_app(vec![Step::Got(Event::Ready)], |s| {
        let dolomites = s.b.spaces[2].id;
        let _ = s.b.new_tab(dolomites, "https://fieldwork.press/dolomites");
        let _ = s.b.archive_space(dolomites, 100);
    });
    for _ in 0..5 {
        rt.frame(1.0 / 60.0);
    }
    rt.update(|s, tx| s.open_archived_spaces_picker(tx));
    for _ in 0..20 {
        rt.frame(1.0 / 60.0);
    }
    let (sent0, host0) = {
        let r = replay.borrow();
        (r.sent.len(), r.host.len())
    };
    let redraws_before = lointain::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws));
    for _ in 0..120 {
        rt.frame(1.0 / 120.0);
    }
    let redraws_after = lointain::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws));
    let r = replay.borrow();
    assert_eq!(redraws_after - redraws_before, 0, "120 idle frames in ArchivedSpaces redrew");
    assert_eq!(r.sent.len(), sent0);
    assert_eq!(r.host.len(), host0);

    // 2. Compact 720x480 geometry: picker, archive confirm, and delete confirm all stay inside viewport.
    let mut rt_c = runtime_with(
        |s| {
            s.slot = Some([252.0, 12.0, 456.0, 456.0]);
            let kyoto = s.b.new_space("Kyoto");
            let _ = s.b.new_tab(kyoto, "https://kyoto.example");
            let _ = s.b.archive_space(kyoto, 100);
            let personal = s.b.spaces[0].id;
            let _ = s.b.switch_space(personal);
        },
        (720.0, 480.0),
    );
    let kyoto_arch = rt_c.state.b.archived[0].id;
    let work_id = rt_c.state.b.spaces[1].id;
    for scope in [
        BarScope::Command(CommandScope::ArchivedSpaces),
        BarScope::Command(CommandScope::ArchiveSpace { space: Some(work_id), from_space_scope: true }),
        BarScope::Command(CommandScope::DeleteArchivedSpace(kyoto_arch)),
    ] {
        let sc = scope.clone();
        rt_c.update(move |s, tx| {
            s.bar.scope = Some(sc);
            s.bar.query = rune::TextEdit::new("");
            s.bar.sel = 0;
            tx.instant();
        });
        rt_c.frame(1.0 / 60.0);
        let elems = rt_c.elements();
        let bar_r = elems.iter().find(|e| e.key.as_deref() == Some("bar")).unwrap().rect;
        let back_r = elems.iter().find(|e| e.key.as_deref() == Some("scope-back")).unwrap().rect;
        let foot_r = elems.iter().find(|e| e.key.as_deref() == Some("bar-foot")).unwrap().rect;
        assert!(bar_r[0] >= 0.0 && bar_r[0] + bar_r[2] <= 720.0, "{scope:?}: fits width {bar_r:?}");
        assert!(bar_r[1] + bar_r[3] <= 480.0, "{scope:?}: fits height {bar_r:?}");
        assert!(back_r[0] + back_r[2] <= bar_r[0] + bar_r[2] - 12.0, "{scope:?}: Back inside bar");
        assert!(foot_r[1] + foot_r[3] <= bar_r[1] + bar_r[3] + 1.0, "{scope:?}: footer inside bar");
    }
}
