//! Headless integration and regression tests for native multi-tab sidebar selection.

use lointain::state::State;
use lointain::tab_menu::{Action as MenuAction, MenuTarget, Section as MenuSection, entries};
use lointain::tab_selection::{FolderGuard, selection_folder_section, visible_sidebar_tabs};
use lointain_core::Section;
use rune::{App, Env, Key, KeyEvent, Mods, PhysicalInput, Tx};

fn runtime_with(setup: impl FnOnce(&mut State), size: (f32, f32)) -> rune::Runtime<State> {
    let mut s = State::demo();
    s.bar_inline = true;
    setup(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    rt
}

fn click_key_with_mods(rt: &mut rune::Runtime<State>, key: &str, mods: Mods) {
    let el = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .unwrap_or_else(|| panic!("element {key:?} not found"));
    let cx = el.rect[0] + el.rect[2] * 0.5;
    let cy = el.rect[1] + el.rect[3] * 0.5;
    rt.physical_input(PhysicalInput::Modifiers(mods));
    rt.frame(0.0);
    rt.pointer_move(cx, cy);
    rt.pointer_down(cx, cy);
    rt.pointer_up(cx, cy);
    rt.frame(1.0 / 60.0);
    rt.physical_input(PhysicalInput::Modifiers(Mods::default()));
    rt.frame(0.0);
}

fn right_click_key(rt: &mut rune::Runtime<State>, key: &str) {
    let el = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .unwrap_or_else(|| panic!("element {key:?} not found"));
    let cx = el.rect[0] + el.rect[2] * 0.5;
    let cy = el.rect[1] + el.rect[3] * 0.5;
    rt.pointer_move(cx, cy);
    rt.secondary_down(cx, cy);
    rt.secondary_up(cx, cy);
    rt.frame(1.0 / 60.0);
}

fn send_escape(rt: &mut rune::Runtime<State>) {
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
}

#[test]
fn cmd_click_toggles_without_activating_and_plain_click_clears_and_activates() {
    let mut rt = runtime_with(|_| {}, (1280.0, 900.0));
    let (active_before, tabs) = {
        let sp = rt.state.b.current();
        (sp.active.unwrap(), sp.tabs.clone())
    };
    assert!(tabs.len() >= 3);
    let t0 = tabs[0];
    let t2 = tabs[2];
    assert_ne!(active_before, t0);
    assert_ne!(active_before, t2);

    // ⌘-click toggles t0 and t2 without activating either.
    let cmd = Mods { cmd: true, ..Mods::default() };
    click_key_with_mods(&mut rt, &format!("tab-{}", t0.0), cmd);
    assert_eq!(rt.state.b.current().active, Some(active_before), "active page must stay visible");
    assert_eq!(rt.state.ordered_selected_tabs(), vec![t0]);

    click_key_with_mods(&mut rt, &format!("tab-{}", t2.0), cmd);
    assert_eq!(rt.state.b.current().active, Some(active_before), "active page must stay visible");
    assert_eq!(rt.state.ordered_selected_tabs(), vec![t0, t2]);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("selection-tray") && !e.exiting));

    // ⌘-click t0 again toggles it off.
    click_key_with_mods(&mut rt, &format!("tab-{}", t0.0), cmd);
    assert_eq!(rt.state.ordered_selected_tabs(), vec![t2]);

    // Plain click on t0 activates t0 and clears multi-selection.
    click_key_with_mods(&mut rt, &format!("tab-{}", t0.0), Mods::default());
    assert_eq!(rt.state.b.current().active, Some(t0));
    assert!(rt.state.tab_selection.is_empty());
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("selection-tray") || e.exiting));
}

#[test]
fn shift_click_selects_visible_display_order_range_and_skips_collapsed_folders() {
    let mut rt = runtime_with(
        |s| {
            let sp = s.b.active_space;
            let f_tab = s.b.new_tab(sp, "https://example.com/in-folder").unwrap();
            let fid = s.b.create_folder(sp, "Collapsed", Section::Regular, &[f_tab]).unwrap();
            s.b.set_folder_open(sp, fid, false).unwrap();
        },
        (1280.0, 900.0),
    );
    let visible = visible_sidebar_tabs(rt.state.b.current());
    assert!(visible.len() >= 3);
    let active_before = rt.state.b.current().active;
    let first = visible[0];
    let last = *visible.last().unwrap();

    // Anchor at `first` via ⌘-click, then ⇧-click `last`.
    click_key_with_mods(&mut rt, &format!("tab-{}", first.0), Mods { cmd: true, ..Mods::default() });
    click_key_with_mods(&mut rt, &format!("tab-{}", last.0), Mods { shift: true, ..Mods::default() });

    assert_eq!(rt.state.b.current().active, active_before, "shift-click must not change active page");
    assert_eq!(rt.state.ordered_selected_tabs(), visible);
    // Collapsed folder child must NOT be included.
    let collapsed_child = rt.state.b.current().folders[0].tabs[0];
    assert!(!rt.state.is_tab_selected(collapsed_child));
}

#[test]
fn tray_clear_never_bulk_closes_and_escape_dismisses_nested_then_selection() {
    let mut rt = runtime_with(|_| {}, (1280.0, 900.0));
    let tabs = rt.state.b.current().tabs.clone();
    let count_before = rt.state.b.tabs.len();

    let cmd = Mods { cmd: true, ..Mods::default() };
    click_key_with_mods(&mut rt, &format!("tab-{}", tabs[0].0), cmd);
    click_key_with_mods(&mut rt, &format!("tab-{}", tabs[1].0), cmd);
    assert_eq!(rt.state.ordered_selected_tabs().len(), 2);

    // Clicking tray's × clears selection and NEVER closes tabs.
    click_key_with_mods(&mut rt, "selection-clear", Mods::default());
    assert!(rt.state.tab_selection.is_empty());
    assert_eq!(rt.state.b.tabs.len(), count_before, "clear selection must never close tabs");

    // Re-select and open Move-to-Space menu from tray.
    click_key_with_mods(&mut rt, &format!("tab-{}", tabs[0].0), cmd);
    click_key_with_mods(&mut rt, &format!("tab-{}", tabs[1].0), cmd);
    click_key_with_mods(&mut rt, "selection-move", Mods::default());
    assert!(rt.state.tab_menu.is_some());

    // 1st Escape dismisses nested menu, keeping selection intact.
    send_escape(&mut rt);
    assert!(rt.state.tab_menu.is_none());
    assert_eq!(rt.state.ordered_selected_tabs().len(), 2);

    // Open inline folder editor from tray.
    click_key_with_mods(&mut rt, "selection-folder", Mods::default());
    assert!(rt.state.folder_editor.is_some());

    // 1st Escape cancels folder editor, keeping selection intact.
    send_escape(&mut rt);
    assert!(rt.state.folder_editor.is_none());
    assert_eq!(rt.state.ordered_selected_tabs().len(), 2);

    // 2nd Escape clears selection.
    send_escape(&mut rt);
    assert!(rt.state.tab_selection.is_empty());
}

#[test]
fn right_click_selected_tab_targets_selection_and_preserves_single_tab_menu_and_direct_close() {
    let mut rt = runtime_with(|_| {}, (1280.0, 900.0));
    let tabs = rt.state.b.current().tabs.clone();
    let cmd = Mods { cmd: true, ..Mods::default() };
    click_key_with_mods(&mut rt, &format!("tab-{}", tabs[0].0), cmd);
    click_key_with_mods(&mut rt, &format!("tab-{}", tabs[1].0), cmd);

    // Right-click a selected tab -> targets whole selection.
    right_click_key(&mut rt, &format!("tab-{}", tabs[0].0));
    assert_eq!(rt.state.tab_menu.as_ref().map(|m| m.target), Some(MenuTarget::Selection));
    let l = lointain::view::look(&rt.state);
    let list = entries(&rt.state, &l, rt.state.tab_menu.as_ref().unwrap());
    let labels: Vec<&str> = list.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(labels, vec!["New folder with selection", "Move to Space", "Close 2 tabs"]);

    // Right-click an UNSELECTED tab -> regular single-tab menu preserved.
    send_escape(&mut rt);
    right_click_key(&mut rt, &format!("tab-{}", tabs[2].0));
    assert_eq!(rt.state.tab_menu.as_ref().map(|m| m.target), Some(MenuTarget::Tab(tabs[2])));
    send_escape(&mut rt);

    // Direct close on a single tab closes ONLY that tab, never the whole selection.
    rt.update(|s, _| s.close(tabs[0]));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.b.tab(tabs[0]).is_none());
    assert!(rt.state.b.tab(tabs[1]).is_some(), "direct close must not bulk close other selected tabs");
    assert_eq!(rt.state.ordered_selected_tabs(), vec![tabs[1]], "closed tab pruned from selection");
}

#[test]
fn new_folder_from_selection_real_inline_naming_and_mixed_tier_guard() {
    let mut rt = runtime_with(
        |s| {
            let sp = s.b.active_space;
            let k = s.b.new_tab(sp, "https://example.com/kept").unwrap();
            s.b.keep_tab(k).unwrap();
        },
        (1280.0, 900.0),
    );
    let kept_id = rt.state.b.current().kept[0];
    let reg_tabs = rt.state.b.current().tabs.clone();
    let cmd = Mods { cmd: true, ..Mods::default() };

    // Mixed selection (kept + regular) must guard folder creation without implicit conversion.
    click_key_with_mods(&mut rt, &format!("tab-{}", kept_id.0), cmd);
    click_key_with_mods(&mut rt, &format!("tab-{}", reg_tabs[0].0), cmd);
    assert_eq!(
        selection_folder_section(rt.state.b.current(), &rt.state.ordered_selected_tabs()),
        Err(FolderGuard::MixedTiers)
    );
    let folder_btn = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("selection-folder") && !e.exiting)
        .expect("folder button");
    assert!(!folder_btn.focusable, "New folder must be disabled on mixed Kept+Regular selection");
    rt.update(|s, tx| s.start_folder_from_selection(tx));
    assert!(rt.state.folder_editor.is_none(), "mixed selection must refuse folder creation");

    // Clear and select only 2 regular tabs -> real inline folder editor creates Regular folder.
    click_key_with_mods(&mut rt, "selection-clear", Mods::default());
    click_key_with_mods(&mut rt, &format!("tab-{}", reg_tabs[0].0), cmd);
    click_key_with_mods(&mut rt, &format!("tab-{}", reg_tabs[2].0), cmd);
    click_key_with_mods(&mut rt, "selection-folder", Mods::default());
    assert!(rt.state.folder_editor.is_some());
    rt.update(|s, tx| {
        s.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Trip planning");
        assert!(s.commit_folder_editor(tx));
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.tab_selection.is_empty());
    assert!(rt.state.b.check().is_empty());
    let f = rt.state.b.current().folders.iter().find(|f| f.name == "Trip planning").expect("folder created");
    assert_eq!(f.section, Section::Regular);
    assert_eq!(f.tabs, vec![reg_tabs[0], reg_tabs[2]], "folder members keep display order");

    // Unrelated edit after folder creation must survive Undo!
    let unrelated = rt.state.b.new_tab(rt.state.b.active_space, "https://unrelated.example/").unwrap();
    rt.update(|s, _| s.undo_move());
    assert!(rt.state.b.check().is_empty());
    assert!(rt.state.b.current().folders.is_empty(), "Undo removed newly created folder");
    assert_eq!(rt.state.b.current().tabs[0], reg_tabs[0]);
    assert_eq!(rt.state.b.current().tabs[2], reg_tabs[2]);
    assert!(rt.state.b.tab(unrelated).is_some(), "Undo must not lose unrelated work");
}

#[test]
fn bulk_move_to_space_preserves_order_and_tier_and_targeted_undo_preserves_unrelated_work() {
    let mut s = State::demo();
    let personal = s.b.active_space;
    let work = s.b.spaces.iter().find(|sp| sp.name == "Work").unwrap().id;
    let k1 = s.b.new_tab(personal, "https://kept.example/1").unwrap();
    s.b.keep_tab(k1).unwrap();
    let reg = s.b.current().tabs.clone();
    s.b.select_tab(reg[1]).unwrap();
    let active_before = s.b.current().active;
    assert_eq!(active_before, Some(reg[1]));

    // Select [k1, reg[0], reg[2]] — mixed Kept + Regular move preserves each tab's tier and order!
    s.tab_selection.tabs.extend([k1, reg[0], reg[2]]);
    s.tab_selection.space = Some(personal);
    s.move_selected_tabs_to_space(work);

    assert!(s.b.check().is_empty());
    assert!(s.tab_selection.is_empty());
    assert_eq!(s.b.current().active, active_before, "active page stays visible");
    let work_sp = s.b.space(work).unwrap();
    assert_eq!(&work_sp.tabs[..2], &[reg[0], reg[2]], "regular tabs moved in original order, never auto-kept");
    assert!(work_sp.kept.contains(&k1), "kept tab preserved kept identity");

    // Unrelated edits in both spaces must survive Undo!
    let u_personal = s.b.new_tab(personal, "https://unrelated-p.example/").unwrap();
    let u_work = s.b.new_tab(work, "https://unrelated-w.example/").unwrap();

    assert!(s.can_undo_move());
    s.undo_move();
    assert!(s.b.check().is_empty());
    let p_sp = s.b.space(personal).unwrap();
    assert!(p_sp.kept.contains(&k1));
    assert_eq!(p_sp.tabs[0], reg[0]);
    assert_eq!(p_sp.tabs[2], reg[2]);
    assert!(s.b.tab(u_personal).is_some());
    assert!(s.b.tab(u_work).is_some());
}

#[test]
fn bulk_close_preserves_kept_invariant_and_targeted_undo_restores_folder_order_and_activity() {
    let mut s = State::demo();
    let sp = s.b.active_space;
    let k1 = s.b.new_tab(sp, "https://kept.example/doc").unwrap();
    s.b.keep_tab(k1).unwrap();
    let f_tab = s.b.new_tab(sp, "https://folder.example/item").unwrap();
    let fid = s.b.create_folder(sp, "Docs", Section::Regular, &[f_tab]).unwrap();
    let loose = s.b.current().tabs[0];
    s.b.select_tab(loose).unwrap();

    s.tab_selection.tabs.extend([k1, f_tab, loose]);
    s.tab_selection.space = Some(sp);
    s.close_selected_tabs();

    assert!(s.b.check().is_empty());
    assert!(s.tab_selection.is_empty());
    // Kept tab stays in sidebar as muted link (`open = false`), never deleted!
    assert!(s.b.current().kept.contains(&k1));
    assert!(!s.b.tab(k1).unwrap().open);
    // Regular tabs were removed.
    assert!(s.b.tab(f_tab).is_none());
    assert!(s.b.tab(loose).is_none());

    // Add unrelated tab before Undo.
    let unrelated = s.b.new_tab(sp, "https://stay.example/").unwrap();

    assert!(s.can_undo_move());
    s.undo_move();
    assert!(s.b.check().is_empty());
    assert!(s.b.tab(k1).unwrap().open, "kept tab reopened on Undo");
    assert_eq!(s.b.current().folder(fid).unwrap().tabs, vec![f_tab], "folder membership restored");
    assert_eq!(s.b.current().tabs[0], loose, "loose regular tab restored to original index");
    assert_eq!(s.b.current().active, Some(loose), "previous active tab restored");
    assert!(s.b.tab(unrelated).is_some(), "unrelated work preserved");
}

#[test]
fn private_isolation_and_no_private_leak_after_end_private() {
    let mut s = State::demo();
    let normal_space = s.b.active_space;
    let (priv_id, _) = s.b.open_private("Private");
    let p1 = s.b.new_tab(priv_id, "https://secret.example/1").unwrap();
    let p2 = s.b.new_tab(priv_id, "https://secret.example/2").unwrap();
    let p3 = s.b.new_tab(priv_id, "https://secret.example/3").unwrap();
    s.b.select_tab(p1).unwrap();

    s.tab_selection.tabs.extend([p2, p3]);
    s.tab_selection.space = Some(priv_id);

    // Attempting to move private tabs into a normal space is refused.
    s.move_selected_tabs_to_space(normal_space);
    assert_eq!(s.b.tab(p2).unwrap().space, priv_id);
    assert_eq!(s.b.tab(p3).unwrap().space, priv_id);

    // Bulk close inside private creates a private-scoped Undo.
    s.close_selected_tabs();
    assert!(s.b.tab(p2).is_none());
    assert!(s.can_undo_move());

    // Ending private browsing clears undo, selection, and private toasts — zero leak!
    s.end_private();
    assert!(!s.b.in_private());
    assert!(s.tab_selection.is_empty());
    assert!(!s.can_undo_move(), "private bulk undo must never survive end_private");
    assert!(s.b.tab(p2).is_none());
}

#[test]
fn stale_selections_clear_on_space_switch_and_folder_collapse() {
    let mut s = State::demo();
    let sp = s.b.active_space;
    let work = s.b.spaces.iter().find(|x| x.name == "Work").unwrap().id;
    let f_tab = s.b.new_tab(sp, "https://folder.example/a").unwrap();
    let fid = s.b.create_folder(sp, "Group", Section::Regular, &[f_tab]).unwrap();
    let loose = s.b.current().tabs[0];

    s.tab_selection.tabs.extend([f_tab, loose]);
    s.tab_selection.space = Some(sp);

    // Collapsing folder prunes its hidden child from selection.
    s.toggle_folder(fid);
    assert_eq!(s.ordered_selected_tabs(), vec![loose]);

    // Switching space clears selection completely.
    s.switch_space(work);
    assert!(s.tab_selection.is_empty());
    assert!(s.ordered_selected_tabs().is_empty());
}

#[test]
fn layout_invariants_desktop_compact_right_sidebar_and_peek() {
    for (name, size) in [
        ("selection-air", (1280.0, 1024.0)),
        ("selection-air", (720.0, 480.0)),
        ("selection-night", (1280.0, 1024.0)),
        ("selection-right", (1280.0, 1024.0)),
        ("selection-peek", (1280.0, 1024.0)),
    ] {
        let setup = lointain::SCENES
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("scene {name} missing"))
            .1;
        let rt = runtime_with(setup, size);
        let els = rt.elements();
        let tray = els
            .iter()
            .find(|e| e.key.as_deref() == Some("selection-tray") && !e.exiting)
            .unwrap_or_else(|| panic!("{name} @ {size:?}: missing selection-tray"));
        let spaces = els
            .iter()
            .find(|e| e.key.as_deref() == Some("spaces-strip") && !e.exiting)
            .unwrap_or_else(|| panic!("{name} @ {size:?}: missing spaces-strip"));
        let sidebar = els
            .iter()
            .find(|e| e.key.as_deref() == Some("sidebar") && !e.exiting)
            .unwrap_or_else(|| panic!("{name} @ {size:?}: missing sidebar"));

        // Tray sits strictly above the fixed horizontal Spaces footer with no overlap.
        assert!(
            tray.rect[1] + tray.rect[3] <= spaces.rect[1] + 0.5,
            "{name} @ {size:?}: tray bottom {} overlaps spaces top {}",
            tray.rect[1] + tray.rect[3],
            spaces.rect[1]
        );
        // Tray stays horizontally inside the sidebar without clipping.
        assert!(
            tray.rect[0] >= sidebar.rect[0] - 0.5
                && tray.rect[0] + tray.rect[2] <= sidebar.rect[0] + sidebar.rect[2] + 0.5,
            "{name} @ {size:?}: tray {:?} overflows sidebar {:?}",
            tray.rect,
            sidebar.rect
        );
    }

    // Escape in peek mode dismisses selection first, then peek on second Escape.
    let peek_setup = lointain::SCENES.iter().find(|(n, _)| *n == "selection-peek").unwrap().1;
    let mut rt = runtime_with(peek_setup, (1280.0, 1024.0));
    assert!(rt.state.peek.is_visible());
    assert!(!rt.state.tab_selection.is_empty());
    send_escape(&mut rt);
    assert!(rt.state.tab_selection.is_empty(), "1st Escape clears selection");
    assert!(rt.state.peek.is_visible(), "peek remains open after clearing selection");
    send_escape(&mut rt);
    assert!(!rt.state.peek.is_visible(), "2nd Escape dismisses peek");

    // Verify open_selection_menu_at works via MenuAction::MoveSelectionToSpace too.
    let mut tx = Tx::default();
    let air_setup = lointain::SCENES.iter().find(|(n, _)| *n == "selection-air").unwrap().1;
    let mut rt = runtime_with(air_setup, (1280.0, 1024.0));
    let work = rt.state.b.spaces.iter().find(|sp| sp.name == "Work").unwrap().id;
    let selected_ids = rt.state.ordered_selected_tabs();
    rt.update(|s, _| s.open_selection_menu_at(MenuSection::Root, [10.0, 290.0, 232.0, 34.0], "tab-4", false, &mut tx));
    rt.update(|s, tx| s.run_tab_menu_action(MenuAction::MoveSelectionToSpace(work), tx));
    assert!(rt.state.tab_selection.is_empty());
    for id in selected_ids {
        assert_eq!(rt.state.b.tab(id).unwrap().space, work);
    }
}
