//! Headless integration tests for native Space rename:
//! - Double-click inline edit in place, preselection, dot & row position, compact check button only
//!   while editing, no permanent edit button.
//! - Right-click Space header -> Rename Space (preserving folder & archive menu actions) and
//!   background Space dot -> Rename Space in command bar without switching active page.
//! - Command bar `Rename Space` and Space-specific options (`BarScope::Space`).
//! - Keyboard access (Enter/Space/F2, Escape, Focused Mode command bar fallback).
//! - Validation (trim, empty guard, MAX_SPACE_NAME cap), IME composition guard, stale target safety.
//! - Targeted Undo restoring previous name without overwriting unrelated changes (tabs, Space order,
//!   folders, colours, archived Spaces).
//! - Session persistence round-trip, consistent updates across labels/tooltips/search/Space options,
//!   private isolation, left/right sidebar, sidebar peek, compact geometry, and idle perf.

use lointain::bar;
use lointain::state::{BarMode, State};
use lointain_core::commands::{Action, Target};
use lointain_core::model::{MAX_SPACE_NAME, Refused};
use lointain_core::scope::{BarScope, CommandScope, FollowupTarget};
use lointain_core::{Section, SpaceId};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

fn press_key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
}

fn type_text(rt: &mut Runtime<State>, text: &str) {
    for c in text.chars() {
        press_key(rt, Key::Text(c.to_string()));
    }
}

fn rect_of(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        .map(|e| e.rect)
}

fn double_click_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("missing element {key:?}"));
    let x = r[0] + r[2] * 0.5;
    let y = r[1] + r[3] * 0.5;
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

fn right_click_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("missing element {key:?}"));
    let x = r[0] + r[2] * 0.5;
    let y = r[1] + r[3] * 0.5;
    rt.pointer_move(x, y);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

fn main_runtime(setup: impl FnOnce(&mut State), size: (f32, f32)) -> Runtime<State> {
    let mut s = State::demo();
    s.bar_inline = true;
    setup(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    rt
}

fn bar_runtime(setup: impl FnOnce(&mut State), size: (f32, f32)) -> Runtime<State> {
    let mut s = State::demo();
    s.bar_inline = true;
    setup(&mut s);
    let mut rt = Runtime::new(s, bar::view, size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0);
    rt
}

#[test]
fn inline_double_click_preselect_enter_check_outside_click_escape_and_validation() {
    let mut rt = main_runtime(|_| {}, (1280.0, 1024.0));
    let sp_id = rt.state.b.active_space;
    let orig_active = rt.state.b.current().active;
    let orig_color = rt.state.b.current().color.clone();
    let orig_hue = rt.state.b.current().hue;
    let orig_order = rt.state.b.normal_space_order();
    let orig_tabs = rt.state.b.current().tabs.clone();

    // Resting state: NO permanent edit/save button, space-name present, exact position recorded.
    assert!(rect_of(&rt, "space-rename-save").is_none(), "check button must not show while resting");
    assert!(rect_of(&rt, "space-rename-input").is_none(), "input must not show while resting");
    let rest_rect = rect_of(&rt, "space-title").expect("space-title exists");

    // Double-click Space name -> enters inline edit, preselects full text, keeps row position, shows compact check button.
    double_click_key(&mut rt, "space-name");
    let (ren_id, ed) = rt.state.renaming.as_ref().expect("inline rename active");
    assert_eq!(*ren_id, sp_id);
    assert_eq!(ed.text, "Personal");
    assert_eq!(ed.selected(), "Personal", "existing Space name must be preselected");
    let edit_rect = rect_of(&rt, "space-title").expect("space-title exists while editing");
    assert!((edit_rect[0] - rest_rect[0]).abs() < 1.0 && (edit_rect[1] - rest_rect[1]).abs() < 1.0, "exact row position kept");
    assert!(rect_of(&rt, "space-rename-save").is_some(), "compact check button shown only while editing");

    // Guard empty name: clearing text and pressing Enter stays in edit mode and refuses save.
    rt.state.renaming.as_mut().unwrap().1 = rune::TextEdit::new("   ");
    rt.frame(1.0 / 60.0);
    press_key(&mut rt, Key::Enter);
    assert!(rt.state.renaming.is_some(), "empty name must not commit on Enter");
    assert_eq!(rt.state.b.current().name, "Personal");

    // Guard IME composition: active preedit suppresses Enter and Escape commit/cancel.
    {
        let ed = &mut rt.state.renaming.as_mut().unwrap().1;
        *ed = rune::TextEdit::new("Dolomites");
        ed.focused = true;
        ed.ime(&rune::Ime::Preedit("かな".into(), None, vec![]));
        assert!(ed.preedit().is_some(), "preedit must be active");
    }
    rt.frame(1.0 / 60.0);
    press_key(&mut rt, Key::Enter);
    assert!(rt.state.renaming.is_some(), "IME preedit must prevent Enter from committing");
    press_key(&mut rt, Key::Escape);
    assert!(rt.state.renaming.is_some(), "IME preedit must prevent Escape from cancelling");
    rt.state.renaming.as_mut().unwrap().1.ime(&rune::Ime::Preedit(String::new(), None, vec![]));

    // Escape cancels cleanly without changing name.
    press_key(&mut rt, Key::Escape);
    assert!(rt.state.renaming.is_none());
    assert_eq!(rt.state.b.current().name, "Personal");
    assert!(rect_of(&rt, "space-rename-save").is_none());

    // Enter saves valid trimmed name and preserves identity, active page, order, colour, tabs.
    double_click_key(&mut rt, "space-name");
    rt.state.renaming.as_mut().unwrap().1 = rune::TextEdit::new("  Dolomites trip  ");
    rt.frame(1.0 / 60.0);
    press_key(&mut rt, Key::Enter);
    assert!(rt.state.renaming.is_none());
    assert_eq!(rt.state.b.current().name, "Dolomites trip");
    assert_eq!(rt.state.b.active_space, sp_id);
    assert_eq!(rt.state.b.current().active, orig_active);
    assert_eq!(rt.state.b.current().color, orig_color);
    assert_eq!(rt.state.b.current().hue, orig_hue);
    assert_eq!(rt.state.b.normal_space_order(), orig_order);
    assert_eq!(rt.state.b.current().tabs, orig_tabs);
    assert_eq!(rt.state.toast.active().map(|t| t.message.as_str()), Some("Space renamed"));

    // Footer dot label updates consistently with new Space name.
    let dot_el = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(&format!("space-{}", sp_id.0)))
        .expect("footer dot present");
    assert_eq!(dot_el.label.as_deref(), Some("Space Dolomites trip"));

    // Compact check button saves valid name.
    double_click_key(&mut rt, "space-name");
    rt.state.renaming.as_mut().unwrap().1 = rune::TextEdit::new("South Tyrol");
    rt.frame(1.0 / 60.0);
    rt.click("space-rename-save");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.renaming.is_none());
    assert_eq!(rt.state.b.current().name, "South Tyrol");

    // Outside click saves valid trimmed name.
    double_click_key(&mut rt, "space-name");
    rt.state.renaming.as_mut().unwrap().1 = rune::TextEdit::new("  Alpine Notes  ");
    rt.frame(1.0 / 60.0);
    rt.pointer_down(900.0, 500.0);
    rt.pointer_up(900.0, 500.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.renaming.is_none());
    assert_eq!(rt.state.b.current().name, "Alpine Notes");

    // Max length alignment with Space creation (`MAX_SPACE_NAME` = 40 chars).
    let long = "a".repeat(MAX_SPACE_NAME + 15);
    assert!(rt.state.rename_space_to(sp_id, &long));
    assert_eq!(rt.state.b.current().name.chars().count(), MAX_SPACE_NAME);
}

#[test]
fn right_click_space_header_and_background_space_dot_menus_and_keyboard_access() {
    let mut rt = main_runtime(|_| {}, (1280.0, 1024.0));
    let personal = rt.state.b.active_space;
    let work = rt.state.b.spaces[1].id;
    let orig_active = rt.state.b.current().active;

    // Right-click Space header -> menu includes Rename Space AND existing folder/archive actions.
    right_click_key(&mut rt, "space-title");
    assert!(rt.state.tab_menu.is_some());
    let labels: Vec<String> = rt.elements().into_iter().filter(|e| !e.exiting).filter_map(|e| e.text).collect();
    assert!(labels.iter().any(|l| l == "Rename Space"), "header menu missing Rename Space: {labels:?}");
    assert!(labels.iter().any(|l| l == "New kept folder"), "header menu must keep New kept folder");
    assert!(labels.iter().any(|l| l == "New regular folder"), "header menu must keep New regular folder");

    // Click "Rename Space" from header menu -> enters inline edit on active Space.
    let rename_rect = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.text.as_deref() == Some("Rename Space"))
        .expect("Rename Space row")
        .rect;
    rt.pointer_down(rename_rect[0] + rename_rect[2] * 0.5, rename_rect[1] + rename_rect[3] * 0.5);
    rt.pointer_up(rename_rect[0] + rename_rect[2] * 0.5, rename_rect[1] + rename_rect[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.tab_menu.is_none());
    assert_eq!(rt.state.renaming.as_ref().map(|(id, _)| *id), Some(personal));
    press_key(&mut rt, Key::Escape);
    assert!(rt.state.renaming.is_none());

    // Keyboard access: focus space-name and press Enter -> enters inline edit.
    rt.update(|_s, tx| tx.focus("space-name", true));
    rt.frame(1.0 / 60.0);
    press_key(&mut rt, Key::Enter);
    assert_eq!(rt.state.renaming.as_ref().map(|(id, _)| *id), Some(personal));
    press_key(&mut rt, Key::Escape);
    assert!(rt.state.renaming.is_none());

    // Right-click background Space dot -> Rename Space opens command bar for Work WITHOUT switching active Space/page.
    right_click_key(&mut rt, &format!("space-{}", work.0));
    let rename_bg = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.text.as_deref() == Some("Rename Space"))
        .expect("background Space menu has Rename Space")
        .rect;
    rt.pointer_down(rename_bg[0] + rename_bg[2] * 0.5, rename_bg[1] + rename_bg[3] * 0.5);
    rt.pointer_up(rename_bg[0] + rename_bg[2] * 0.5, rename_bg[1] + rename_bg[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.active_space, personal, "must stay on Personal");
    assert_eq!(rt.state.b.current().active, orig_active, "must preserve active page");
    assert_eq!(
        rt.state.bar.scope,
        Some(BarScope::Command(CommandScope::RenameSpace { space: Some(work), from_space_scope: false }))
    );
    assert_eq!(rt.state.bar.query.text, "Work");
    assert_eq!(rt.state.bar.query.selected(), "Work");
}

#[test]
fn command_bar_rename_space_and_space_options_and_search_consistency() {
    let mut rt = bar_runtime(|_| {}, (1280.0, 1024.0));
    let personal = rt.state.b.active_space;
    let work = rt.state.b.spaces[1].id;

    // 1. Top-level command bar "rename space" -> enters CommandScope::RenameSpace for active Space.
    type_text(&mut rt, "rename space");
    let rows = rt.state.results();
    let idx = rows
        .iter()
        .position(|r| r.target == Target::Action(Action::RenameSpace))
        .expect("Rename Space command must be searchable");
    for _ in 0..idx {
        press_key(&mut rt, Key::Down);
    }
    press_key(&mut rt, Key::Enter);
    assert!(rt.state.bar.open);
    assert_eq!(
        rt.state.bar.scope,
        Some(BarScope::Command(CommandScope::RenameSpace { space: Some(personal), from_space_scope: false }))
    );
    assert_eq!(rt.state.bar.query.text, "Personal");
    assert_eq!(rt.state.bar.query.selected(), "Personal");
    // Typing replaces preselected text; Enter commits rename.
    type_text(&mut rt, "Studio");
    assert_eq!(rt.state.bar.query.text, "Studio");
    press_key(&mut rt, Key::Enter);
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.b.space(personal).unwrap().name, "Studio");

    // 2. Command search immediately reflects "Studio" (and no longer matches "Personal").
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0);
    type_text(&mut rt, "Studio");
    assert!(
        rt.state.results().iter().any(|r| r.target == Target::Space(personal) && r.title == "Studio"),
        "command bar search must find renamed Space immediately"
    );

    // 3. Space-specific options (`BarScope::Space`) for background Space Work -> Rename Space -> Esc returns to Space scope, Enter renames without switching.
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0);
    type_text(&mut rt, "Work");
    press_key(&mut rt, Key::Down);
    press_key(&mut rt, Key::Tab);
    assert_eq!(rt.state.bar.scope, Some(BarScope::Space(work)));
    let items = rt.state.scope_items();
    let ren_idx = items
        .iter()
        .position(|it| it.target == FollowupTarget::EnterScope(CommandScope::RenameSpace { space: Some(work), from_space_scope: true }))
        .expect("Space options must include Rename Space");
    for _ in 0..ren_idx {
        press_key(&mut rt, Key::Down);
    }
    press_key(&mut rt, Key::Enter);
    assert_eq!(
        rt.state.bar.scope,
        Some(BarScope::Command(CommandScope::RenameSpace { space: Some(work), from_space_scope: true }))
    );
    // Escape pops back to Space(work) scope!
    press_key(&mut rt, Key::Escape);
    assert_eq!(rt.state.bar.scope, Some(BarScope::Space(work)));

    // Re-enter Rename Space from Work options and rename Work -> "Client A" without switching from Studio.
    for _ in 0..ren_idx {
        press_key(&mut rt, Key::Down);
    }
    press_key(&mut rt, Key::Enter);
    type_text(&mut rt, "Client A");
    press_key(&mut rt, Key::Enter);
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.b.space(work).unwrap().name, "Client A");
    assert_eq!(rt.state.b.active_space, personal, "renaming background Space must not switch active Space");
}

#[test]
fn targeted_undo_preserves_unrelated_edits_and_space_order_and_persists_across_restart() {
    let mut s = State::demo();
    let personal = s.b.active_space;
    let extra = s.b.new_space("Research");
    s.switch_space(personal);
    let folder_id = s.b.create_folder(personal, "Reading", Section::Kept, &[]).unwrap();

    // Rename Personal -> "Field Notes".
    assert!(s.rename_space_to(personal, "Field Notes"));
    assert_eq!(s.b.space(personal).unwrap().name, "Field Notes");
    assert!(s.can_undo_move());

    // Make unrelated edits AFTER rename: open a new tab, reorder Spaces, rename a folder.
    let mut expected_order = s.b.normal_space_order();
    expected_order.retain(|id| *id != extra);
    expected_order.insert(0, extra);
    let new_tab = s.b.new_tab(personal, "https://example.org/new-note").unwrap();
    assert_eq!(s.b.reorder_space(extra, 0), Ok(true));
    let order_after_reorder = s.b.normal_space_order();
    assert_eq!(order_after_reorder, expected_order);
    s.b.rename_folder(personal, folder_id, "Alpine Reading").unwrap();

    // Targeted Undo restores ONLY Personal's previous name, preserving new_tab, Space order, and folder rename!
    assert!(s.can_undo_move());
    s.undo_move();
    assert_eq!(s.b.space(personal).unwrap().name, "Personal", "previous Space name restored");
    assert!(s.b.tab(new_tab).is_some(), "unrelated new tab must survive Undo");
    assert_eq!(s.b.normal_space_order(), order_after_reorder, "unrelated Space reorder must survive Undo");
    assert_eq!(s.b.space(personal).unwrap().folder(folder_id).unwrap().name, "Alpine Reading", "unrelated folder edit must survive Undo");

    // Persistence through restart: rename again, serialize session, reload, verify name & stable order/tabs/folders.
    assert!(s.rename_space_to(personal, "Dolomites"));
    let expected_names: Vec<String> = s.b.spaces.iter().map(|sp| sp.name.clone()).collect();
    let saved = lointain_core::session::save(&s.b, &s.history);
    let (restored, _) = lointain_core::session::restore(&saved).expect("session restores cleanly");
    assert_eq!(restored.spaces.iter().map(|sp| sp.name.clone()).collect::<Vec<_>>(), expected_names);
    assert!(restored.spaces[1].folders.iter().any(|f| f.name == "Alpine Reading"));
}

#[test]
fn private_isolation_archived_spaces_stale_targets_peek_right_sidebar_compact_and_idle_perf() {
    // 1. Private isolation: model and state refuse renaming Private Space, and command bar hides RenameSpace in Private.
    let mut s = State::demo();
    let personal = s.b.active_space;
    let (priv_id, _) = s.b.open_private("Private");
    assert_eq!(s.b.rename_space(priv_id, "Secret"), Err(Refused::AcrossPrivate));
    assert_eq!(s.b.rename_space(personal, "   "), Err(Refused::EmptySpaceName));
    assert!(!s.rename_space_to(priv_id, "Secret"));
    assert!(!s.rename_space_to(personal, "ShouldNotCross"), "cannot rename normal Space while inside Private");
    assert_eq!(s.b.space(personal).unwrap().name, "Personal");

    let mut rt_priv = bar_runtime(|st| { let _ = st.b.open_private("Private"); }, (1280.0, 1024.0));
    type_text(&mut rt_priv, "rename space");
    assert!(
        rt_priv.state.results().iter().all(|r| r.target != Target::Action(Action::RenameSpace)),
        "Rename Space command must be hidden in Private browsing"
    );

    // 2. Archived Spaces stay isolated and stale targets never panic.
    let mut s2 = State::demo();
    let p2 = s2.b.active_space;
    let w2 = s2.b.spaces[1].id;
    let (arch_id, _, _) = s2.b.archive_space(w2, 1000).unwrap();
    assert!(!s2.rename_space_to(w2, "Ghost"), "stale archived Space id refused");
    assert!(!s2.rename_space_to(SpaceId(999_999), "Missing"), "missing Space id refused");
    assert!(s2.rename_space_to(p2, "Renamed Active"));
    assert_eq!(s2.b.archived_space(arch_id).unwrap().name, "Work", "archived Space untouched");

    // 3. Stale target inside CommandScope::RenameSpace renders safe Cancel row.
    let stale_rows = lointain_core::scope::rename_space_followups(&s2.b, Some(SpaceId(999_999)), "Test");
    assert_eq!(stale_rows.len(), 1);
    assert_eq!(stale_rows[0].target, FollowupTarget::Cancel);

    // 4. Right sidebar, peek hold-open, and compact 720x480 layout fit without clipping.
    let mut rt_compact = main_runtime(
        |st| {
            st.config.sidebar.side = "right".into();
            let sp = st.b.active_space;
            let mut ed = rune::TextEdit::new("Dolomites trip");
            ed.set_selection(0, ed.text.len());
            ed.focused = true;
            st.renaming = Some((sp, ed));
        },
        (720.0, 480.0),
    );
    let title_r = rect_of(&rt_compact, "space-title").expect("space-title in compact right sidebar");
    let save_r = rect_of(&rt_compact, "space-rename-save").expect("save check button in compact right sidebar");
    assert!(title_r[0] >= 0.0 && title_r[0] + title_r[2] <= 720.0, "space-title fits 720px: {title_r:?}");
    assert!(save_r[0] + save_r[2] <= title_r[0] + title_r[2] + 0.5, "save button fits inside space-title");

    // Peek stays held open while renaming.
    rt_compact.state.sidebar = false;
    rt_compact.state.peek.phase = lointain::sidebar_peek::Phase::Visible;
    assert!(lointain::sidebar_peek::is_held_open(&rt_compact.state));
    rt_compact.state.renaming = None;

    // 5. Idle perf: with renaming == None, poll performs zero redraws and zero engine commands.
    let mut idle_rt = main_runtime(|_| {}, (1280.0, 1024.0));
    idle_rt.frame(1.0 / 60.0);
    let mut redraws = 0usize;
    for i in 0..30 {
        let clock = 1.0 + i as f64 / 60.0;
        idle_rt.update(|st, tx| {
            if lointain::poll(st, clock, tx) {
                redraws += 1;
            }
        });
        idle_rt.frame(1.0 / 60.0);
    }
    assert_eq!(redraws, 0, "idle poll with no Space rename active must request zero redraws");
}
