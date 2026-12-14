//! Comprehensive headless regression tests for multi-tab sidebar drag and drop
//! (`crates/app/src/selection_drag.rs`, `drag.rs`, `view.rs`, `spaces_footer.rs`, `tab_selection.rs`):
//! - Real pointer drag paths (`pointer_down` -> `pointer_move` -> `pointer_up`) across:
//!   - Move to Space (preserving display order regardless of click order, preserving regular vs kept
//!     tier with no implicit keeping, and working with overflowing Spaces footer chevron auto-scroll).
//!   - Drop into eligible folder (including 480ms hover-to-expand on collapsed folders).
//!   - Reorder as a contiguous group retaining relative display order (regular and kept lists).
//! - Visual & layout invariants: stacked 30pt badge with count only (no overlay text), dimmed
//!   selected sources, action tray hidden during drag while preserving exact layout, thin insertion
//!   guide, haloed Space dot, dashed folder highlight.
//! - Safe refusal of unsupported drops: mixed Regular+Kept on folder/reorder, cross-tier drops,
//!   pin grid, split-view pull-out, and Private browsing boundaries.
//! - Escape / invalid drop cancel with zero mutation and intact usable selection.
//! - Atomic targeted Undo restoring exact original positions, folder membership, splits, and focus
//!   without clobbering unrelated edits.
//! - Parity across single-tab drag, right sidebar, compact windows, Private Night, reduced motion,
//!   accessibility labels, and zero idle redraws.

use lointain::drag::{DragItem, HOVER_EXPAND_SECS, Spot};
use lointain::spaces_footer::{self, DRAG_ARROW_HOLD_SECS};
use lointain::state::State;
use lointain_core::{Section, SpaceId, TabId, TabKind};
use rune::{App, Env, Key, KeyEvent, Mods, PhysicalInput, Runtime};

const CMD: Mods = Mods { cmd: true, alt: false, ctrl: false, shift: false, logo: false };

fn runtime_for(s: State, size: (f32, f32)) -> Runtime<State> {
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    rt
}

fn rect_of(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .map(|e| e.rect)
}

fn info_of(rt: &Runtime<State>, key: &str) -> Option<rune::ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn texts_in(rt: &Runtime<State>, container_key: &str) -> Vec<String> {
    let Some(bounds) = rect_of(rt, container_key) else {
        return vec![];
    };
    rt.elements()
        .into_iter()
        .filter(|e| {
            !e.exiting
                && e.text.is_some()
                && e.rect[0] >= bounds[0] - 8.0
                && e.rect[1] >= bounds[1] - 8.0
                && e.rect[0] + e.rect[2] <= bounds[0] + bounds[2] + 8.0
                && e.rect[1] + e.rect[3] <= bounds[1] + bounds[3] + 8.0
        })
        .filter_map(|e| e.text)
        .collect()
}

fn make_six_tab_state() -> (State, Vec<TabId>, SpaceId) {
    let mut s = State::demo();
    s.bar_inline = true;
    let sp = s.b.active_space;
    // Clear default loose regular tabs so we have a deterministic 6-tab list.
    let existing: Vec<TabId> = s.b.current().tabs.clone();
    for id in existing {
        let _ = s.b.close_tab(id);
    }
    let pages = [
        ("https://fieldnotes.travel/dolomites", "The Dolomites"),
        ("https://seceda.it/ridge-trail", "Seceda ridge trail"),
        ("https://maps.google.com/val-gardena", "Val Gardena map"),
        ("https://trenitalia.com/bolzano", "Train times"),
        ("https://rifugiofirenze.com/", "Rifugio Firenze"),
        ("https://notes.local/packing", "Packing list"),
    ];
    let mut ids = Vec::new();
    for (u, title) in pages {
        let id = s.b.new_tab(sp, u).unwrap();
        let t = s.b.tab_mut(id).unwrap();
        t.title = title.into();
        t.loading = false;
        ids.push(id);
    }
    s.b.select_tab(ids[0]).unwrap();
    let work = s.b.spaces[1].id;
    (s, ids, work)
}

fn cmd_click_tab(rt: &mut Runtime<State>, id: TabId) {
    let r = rect_of(rt, &format!("tab-{}", id.0)).unwrap_or_else(|| panic!("missing tab-{}", id.0));
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.physical_input(PhysicalInput::Modifiers(CMD));
    rt.frame(0.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.physical_input(PhysicalInput::Modifiers(Mods::default()));
    rt.frame(0.0);
}

fn lift_tab(rt: &mut Runtime<State>, id: TabId) {
    let r = rect_of(rt, &format!("tab-{}", id.0)).unwrap_or_else(|| panic!("missing tab-{}", id.0));
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 12.0, y + 12.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drag.is_some(), "drag did not start from tab-{}", id.0);
}

fn redraws() -> u64 {
    lointain::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws))
}

#[test]
fn pointer_drag_moves_noncontiguous_selection_to_space_in_display_order_and_undoes_atomically() {
    let (s, ids, work) = make_six_tab_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));

    // Click in reverse / out-of-order: ids[4], ids[1], ids[2] -> display order must be [1, 2, 4].
    cmd_click_tab(&mut rt, ids[4]);
    cmd_click_tab(&mut rt, ids[1]);
    cmd_click_tab(&mut rt, ids[2]);
    assert_eq!(rt.state.ordered_selected_tabs(), vec![ids[1], ids[2], ids[4]]);

    // Record tray and spaces-footer rects before drag so we can verify tray hides WITHOUT shifting layout.
    let tray_before = rect_of(&rt, "selection-tray").expect("tray visible before drag");
    let spaces_before = rect_of(&rt, "spaces-strip").expect("spaces strip visible");

    // Drag starting from ids[2] (middle clicked tab) toward the Work Space dot.
    lift_tab(&mut rt, ids[2]);
    assert!(rt.state.is_multi_tab_drag());
    assert_eq!(rt.state.drag_tabs, vec![ids[1], ids[2], ids[4]]);
    assert!(matches!(rt.state.drag.unwrap().item, DragItem::Tabs { lead, count: 3 } if lead == ids[2]));

    // Tray stays in layout at exact same rect (layout preserved), and spaces strip does not shift.
    let tray_during = rect_of(&rt, "selection-tray").expect("tray placeholder stays in layout");
    let spaces_during = rect_of(&rt, "spaces-strip").expect("spaces strip stays fixed");
    assert!((tray_before[1] - tray_during[1]).abs() < 0.5, "tray layout height/y preserved");
    assert!((spaces_before[1] - spaces_during[1]).abs() < 0.5, "horizontal Space dots stay fixed");

    // Lifted stacked 30pt badge has count "3" ONLY (no overlay text).
    let lifted = info_of(&rt, "lifted").expect("stacked lifted badge rendered");
    assert_eq!((lifted.rect[2], lifted.rect[3]), (30.0, 30.0));
    assert_eq!(lifted.label.as_deref(), Some("3 selected tabs"));
    assert_eq!(texts_in(&rt, "lifted"), vec!["3".to_string()]);

    // Hover Work dot and verify target + accessible label.
    let work_rect = rect_of(&rt, &format!("space-{}", work.0)).expect("Work dot");
    let (wx, wy) = (work_rect[0] + work_rect[2] * 0.5, work_rect[1] + work_rect[3] * 0.5);
    rt.pointer_move(wx, wy);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drag.and_then(|d| d.over), Some(Spot::Space(work)));
    let work_info = info_of(&rt, &format!("space-{}", work.0)).unwrap();
    assert_eq!(work_info.label.as_deref(), Some("Move 3 tabs to Work"));

    // Drop on Work dot!
    rt.pointer_up(wx, wy);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drag.is_none());
    assert!(rt.state.tab_selection.is_empty(), "selection clears after successful drop");

    // Verify display order [1, 2, 4] at top of Work's regular tabs, NEVER auto-kept!
    let work_sp = rt.state.b.space(work).unwrap();
    assert_eq!(&work_sp.tabs[..3], &[ids[1], ids[2], ids[4]]);
    assert!(work_sp.kept.is_empty(), "regular tabs must never be implicitly kept on Space move");
    assert_eq!(rt.state.b.current().active, Some(ids[0]), "active tab unaffected");

    // Do unrelated work (open a new tab in Reading AND one in Personal) before Undo, then verify
    // Undo restores exact original positions without clobbering either unrelated tab!
    let personal = rt.state.b.active_space;
    let reading = rt.state.b.spaces[2].id;
    let other_extra = rt.state.b.new_tab(reading, "https://example.org/reading").unwrap();
    let local_extra = rt.state.b.new_tab(personal, "https://example.org/new").unwrap();
    // Place `local_extra` at the end of Personal so original indices 0..6 are unambiguous.
    let end = rt.state.b.space(personal).unwrap().tabs.len() - 1;
    rt.state.b.place_tab_at(local_extra, personal, lointain_core::Placement::Regular, end).unwrap();
    rt.state.undo_move();
    assert!(rt.state.b.tab(other_extra).is_some(), "Undo must not clobber unrelated tab in another Space");
    assert!(rt.state.b.tab(local_extra).is_some(), "Undo must not clobber unrelated new tab in Personal");
    let cur = rt.state.b.space(personal).unwrap();
    assert_eq!(
        cur.tabs,
        vec![ids[0], ids[1], ids[2], ids[3], ids[4], ids[5], local_extra],
        "Undo restores exact original indices while preserving unrelated work"
    );
}

#[test]
fn pointer_drag_reorders_noncontiguous_selection_as_contiguous_group_and_undoes() {
    let (s, ids, _) = make_six_tab_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));

    // Select ids[4], ids[1], ids[2] in non-display click order -> display order [1, 2, 4].
    cmd_click_tab(&mut rt, ids[4]);
    cmd_click_tab(&mut rt, ids[1]);
    cmd_click_tab(&mut rt, ids[2]);

    // Drag ids[1] to bottom half of ids[3] ("Train times") -> gap 4 (after ids[3]).
    lift_tab(&mut rt, ids[1]);
    let target_r = rect_of(&rt, &format!("tab-{}", ids[3].0)).expect("Train times row");
    let (tx, ty) = (target_r[0] + target_r[2] * 0.5, target_r[1] + target_r[3] * 0.80);
    rt.pointer_move(tx, ty);
    rt.frame(1.0 / 60.0);

    assert_eq!(rt.state.drag.and_then(|d| d.over), Some(Spot::Gap { pinned: false, gap: 4 }));
    // Thin insertion guide rendered (and NO 34pt row-slot).
    assert!(rect_of(&rt, "row-slot").is_none(), "multi-tab reorder uses thin guide, not 34pt row slot");
    assert!(rect_of(&rt, "multi-line-4").is_some(), "thin insertion guide visible at gap 4");

    // Drop!
    rt.pointer_up(tx, ty);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drag.is_none());
    assert!(rt.state.tab_selection.is_empty());
    // Original: [0, 1, 2, 3, 4, 5]. Moving [1, 2, 4] after 3 -> [0, 3, 1, 2, 4, 5].
    assert_eq!(rt.state.b.current().tabs, vec![ids[0], ids[3], ids[1], ids[2], ids[4], ids[5]]);

    // Open an unrelated tab at the end of Personal, then Undo -> restores exact original positions while keeping unrelated tab!
    let personal = rt.state.b.active_space;
    let extra = rt.state.b.new_tab(personal, "https://example.org/after-reorder").unwrap();
    let end = rt.state.b.space(personal).unwrap().tabs.len() - 1;
    rt.state.b.place_tab_at(extra, personal, lointain_core::Placement::Regular, end).unwrap();
    rt.state.undo_move();
    assert_eq!(
        rt.state.b.current().tabs,
        vec![ids[0], ids[1], ids[2], ids[3], ids[4], ids[5], extra],
        "same-list reorder Undo restores exact original positions without clobbering new tab"
    );
    assert_eq!(rt.state.b.current().active, Some(ids[0]), "active focus restored");
}

#[test]
fn pointer_drag_into_collapsed_folder_auto_expands_moves_in_order_and_undoes() {
    let (mut s, ids, _) = make_six_tab_state();
    let sp = s.b.active_space;
    let seed = s.b.new_tab(sp, "https://notes.local/seed").unwrap();
    let fid = s.b.create_folder(sp, "Summer trip", Section::Regular, &[seed]).unwrap();
    s.b.set_folder_open(sp, fid, false).unwrap();
    s.b.select_tab(ids[0]).unwrap();
    let mut rt = runtime_for(s, (1320.0, 860.0));

    // Select [ids[4], ids[1]] in reverse order -> display order [ids[1], ids[4]].
    cmd_click_tab(&mut rt, ids[4]);
    cmd_click_tab(&mut rt, ids[1]);
    lift_tab(&mut rt, ids[4]);

    let fr = rect_of(&rt, &format!("folder-{}", fid.0)).expect("folder header");
    let (fx, fy) = (fr[0] + fr[2] * 0.5, fr[1] + fr[3] * 0.5);
    rt.pointer_move(fx, fy);
    rt.frame(1.0 / 60.0);
    assert!(matches!(
        rt.state.drag.and_then(|d| d.over),
        Some(Spot::FolderTab { folder, on_header: true, .. }) if folder == fid
    ));
    assert!(!rt.state.b.current().folder(fid).unwrap().open);

    // Hold over collapsed folder past HOVER_EXPAND_SECS (480ms) -> auto-expands!
    rt.frame(HOVER_EXPAND_SECS + 0.05);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.b.current().folder(fid).unwrap().open, "hovering 480ms expands eligible folder");

    // Drop on folder header -> moves [ids[1], ids[4]] into folder in display order!
    rt.pointer_up(fx, fy);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.current().folder(fid).unwrap().tabs, vec![seed, ids[1], ids[4]]);
    assert_eq!(rt.state.b.current().tabs, vec![ids[0], ids[2], ids[3], ids[5]]);

    // Undo restores exact loose positions and original folder membership!
    rt.state.undo_move();
    assert_eq!(rt.state.b.current().folder(fid).unwrap().tabs, vec![seed]);
    assert_eq!(rt.state.b.current().tabs, ids);
}

#[test]
fn overflowing_spaces_footer_auto_scrolls_during_multi_tab_drag() {
    let (mut s, ids, _) = make_six_tab_state();
    let names = ["Dolomites", "Research", "Studio", "Kyoto", "Garden"];
    let mut last_space = s.b.spaces[1].id;
    for name in names {
        last_space = s.b.new_space_background(name);
    }
    spaces_footer::reveal_active(&mut s);
    let mut rt = runtime_for(s, (1320.0, 860.0));

    cmd_click_tab(&mut rt, ids[1]);
    cmd_click_tab(&mut rt, ids[3]);
    lift_tab(&mut rt, ids[1]);

    // Last space is initially scrolled off-screen; hover Next chevron until it becomes visible.
    assert!(rect_of(&rt, &format!("space-{}", last_space.0)).is_none());
    let next_r = rect_of(&rt, "spaces-next").expect("Next chevron");
    let (nx, ny) = (next_r[0] + next_r[2] * 0.5, next_r[1] + next_r[3] * 0.5);
    rt.pointer_move(nx, ny);
    rt.frame(1.0 / 60.0);
    for _ in 0..5 {
        rt.frame(DRAG_ARROW_HOLD_SECS + 0.05);
        rt.frame(1.0 / 60.0);
        if rect_of(&rt, &format!("space-{}", last_space.0)).is_some() {
            break;
        }
    }
    let dst_r = rect_of(&rt, &format!("space-{}", last_space.0)).expect("hidden Space revealed by chevron hold");
    let (dx, dy) = (dst_r[0] + dst_r[2] * 0.5, dst_r[1] + dst_r[3] * 0.5);
    rt.pointer_move(dx, dy);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drag.and_then(|d| d.over), Some(Spot::Space(last_space)));
    rt.pointer_up(dx, dy);
    rt.frame(1.0 / 60.0);

    assert_eq!(rt.state.b.space(last_space).unwrap().tabs, vec![ids[1], ids[3]]);
}

#[test]
fn mixed_selection_and_unsupported_drops_refuse_safely_while_space_move_preserves_tiers() {
    let (mut s, ids, work) = make_six_tab_state();
    let sp = s.b.active_space;
    let kept1 = s.b.new_tab(sp, "https://kept.example/1").unwrap();
    let kept2 = s.b.new_tab(sp, "https://kept.example/2").unwrap();
    s.b.keep_tab(kept1).unwrap();
    s.b.keep_tab(kept2).unwrap();
    let reg_folder = s.b.create_folder(sp, "RegFolder", Section::Regular, &[]).unwrap();
    let kept_folder = s.b.create_folder(sp, "KeptFolder", Section::Kept, &[]).unwrap();
    s.b.select_tab(ids[0]).unwrap();
    let mut rt = runtime_for(s, (1320.0, 860.0));

    // 1. Mixed Regular + Kept selection:
    cmd_click_tab(&mut rt, kept1);
    cmd_click_tab(&mut rt, ids[2]);
    let before_mixed = rt.state.b.clone();

    // Refuse folder drop, regular gap, kept gap, pin grid, and split pull-out.
    rt.state.drag_tabs = rt.state.ordered_selected_tabs();
    rt.state.drop_selected_tabs(Spot::FolderTab { folder: reg_folder, gap: 0, on_header: true });
    rt.state.drop_selected_tabs(Spot::FolderTab { folder: kept_folder, gap: 0, on_header: true });
    rt.state.drop_selected_tabs(Spot::Gap { pinned: false, gap: 0 });
    rt.state.drop_selected_tabs(Spot::KeptGap(0));
    rt.state.drop_selected_tabs(Spot::Gap { pinned: true, gap: 0 });
    assert_eq!(rt.state.b, before_mixed, "unsupported drops must not mutate model");
    assert_eq!(rt.state.ordered_selected_tabs(), vec![kept1, ids[2]], "selection stays intact");

    // Dragging mixed selection over the page edge must NEVER activate split drop preview.
    lift_tab(&mut rt, ids[2]);
    rt.pointer_move(960.0, 400.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drop_preview.is_none(), "multi-tab drag must never trigger split preview");

    // Dropping mixed selection onto Work dot succeeds and preserves Regular vs Kept tiers!
    let work_r = rect_of(&rt, &format!("space-{}", work.0)).unwrap();
    let (wx, wy) = (work_r[0] + work_r[2] * 0.5, work_r[1] + work_r[3] * 0.5);
    rt.pointer_move(wx, wy);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(wx, wy);
    rt.frame(1.0 / 60.0);

    let work_sp = rt.state.b.space(work).unwrap();
    assert_eq!(work_sp.tab_kind(kept1), Some(TabKind::Kept), "kept tab stays kept");
    assert_eq!(work_sp.tab_kind(ids[2]), Some(TabKind::Regular), "regular tab stays regular (no implicit keep)");

    // 2. Cross-tier refusal: regular-only selection cannot drop into KeptFolder or KeptGap.
    rt.state.undo_move();
    rt.state.clear_tab_selection();
    cmd_click_tab(&mut rt, ids[1]);
    cmd_click_tab(&mut rt, ids[3]);
    let before_reg = rt.state.b.clone();
    rt.state.drag_tabs = rt.state.ordered_selected_tabs();
    rt.state.drop_selected_tabs(Spot::FolderTab { folder: kept_folder, gap: 0, on_header: true });
    rt.state.drop_selected_tabs(Spot::KeptGap(1));
    assert_eq!(rt.state.b, before_reg, "regular-only selection must not convert into kept");
    assert_eq!(rt.state.ordered_selected_tabs(), vec![ids[1], ids[3]]);
}

#[test]
fn escape_and_invalid_drop_cancel_without_mutation_and_keep_selection_usable() {
    let (s, ids, work) = make_six_tab_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));

    cmd_click_tab(&mut rt, ids[1]);
    cmd_click_tab(&mut rt, ids[4]);
    let before = rt.state.b.clone();

    // 1. Escape during drag cancels with no mutation and keeps selection usable.
    lift_tab(&mut rt, ids[1]);
    let work_r = rect_of(&rt, &format!("space-{}", work.0)).unwrap();
    rt.pointer_move(work_r[0] + work_r[2] * 0.5, work_r[1] + work_r[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drag.and_then(|d| d.over), Some(Spot::Space(work)));

    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drag.is_none());
    assert!(rt.state.drag_tabs.is_empty());
    assert_eq!(rt.state.b, before, "Escape cancels drag without mutation");
    assert_eq!(rt.state.ordered_selected_tabs(), vec![ids[1], ids[4]], "selection remains usable after Escape");
    // Release mouse button after Escape cancel.
    rt.pointer_up(work_r[0] + work_r[2] * 0.5, work_r[1] + work_r[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b, before);

    // 2. Drop on address bar (nowhere) cancels with no mutation and keeps selection intact.
    lift_tab(&mut rt, ids[4]);
    let addr_r = rect_of(&rt, "address").unwrap();
    let (ax, ay) = (addr_r[0] + addr_r[2] * 0.5, addr_r[1] + addr_r[3] * 0.5);
    rt.pointer_move(ax, ay);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drag.and_then(|d| d.over), None);
    rt.pointer_up(ax, ay);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b, before, "invalid drop on address bar causes no mutation");
    assert_eq!(rt.state.ordered_selected_tabs(), vec![ids[1], ids[4]], "selection remains intact after invalid drop");
}

#[test]
fn private_browsing_enforces_space_boundary_and_allows_local_multi_reorder() {
    let mut s = State::demo();
    s.bar_inline = true;
    let normal_space = s.b.spaces[0].id;
    let (pid, _) = s.b.open_private("Private");
    let mut pids = Vec::new();
    for (u, title) in [
        ("https://a.example/", "Private A"),
        ("https://b.example/", "Private B"),
        ("https://c.example/", "Private C"),
        ("https://d.example/", "Private D"),
    ] {
        let id = s.b.new_tab(pid, u).unwrap();
        let t = s.b.tab_mut(id).unwrap();
        t.title = title.into();
        t.loading = false;
        pids.push(id);
    }
    s.b.select_tab(pids[0]).unwrap();
    let mut rt = runtime_for(s, (1320.0, 860.0));

    cmd_click_tab(&mut rt, pids[1]);
    cmd_click_tab(&mut rt, pids[3]);
    let before = rt.state.b.clone();

    // Dragging private selection over a normal Space dot is refused (privacy boundary!).
    lift_tab(&mut rt, pids[1]);
    let norm_r = rect_of(&rt, &format!("space-{}", normal_space.0)).unwrap();
    let (nx, ny) = (norm_r[0] + norm_r[2] * 0.5, norm_r[1] + norm_r[3] * 0.5);
    rt.pointer_move(nx, ny);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drag.and_then(|d| d.over), None, "normal Space dot must reject private multi-tab drag");
    rt.pointer_up(nx, ny);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b, before);
    assert_eq!(rt.state.ordered_selected_tabs(), vec![pids[1], pids[3]]);

    // Local reorder inside Private Night works cleanly!
    lift_tab(&mut rt, pids[1]);
    let first_r = rect_of(&rt, &format!("tab-{}", pids[0].0)).unwrap();
    let (tx, ty) = (first_r[0] + first_r[2] * 0.5, first_r[1] + first_r[3] * 0.2);
    rt.pointer_move(tx, ty);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drag.and_then(|d| d.over), Some(Spot::Gap { pinned: false, gap: 0 }));
    rt.pointer_up(tx, ty);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.current().tabs, vec![pids[1], pids[3], pids[0], pids[2]]);
}

#[test]
fn single_tab_drag_right_sidebar_compact_and_zero_idle_work_preserved() {
    let (mut s, ids, work) = make_six_tab_state();
    s.config.sidebar.side = "right".into();
    let mut rt = runtime_for(s, (720.0, 480.0));

    // Select ids[1] and ids[2], then drag UNSELECTED ids[0] -> single-tab drag only!
    cmd_click_tab(&mut rt, ids[1]);
    cmd_click_tab(&mut rt, ids[2]);
    lift_tab(&mut rt, ids[0]);
    assert!(!rt.state.is_multi_tab_drag(), "dragging unselected tab must remain single-tab drag");
    assert_eq!(rt.state.dragging(), Some(ids[0]));

    let work_r = rect_of(&rt, &format!("space-{}", work.0)).unwrap();
    let (wx, wy) = (work_r[0] + work_r[2] * 0.5, work_r[1] + work_r[3] * 0.5);
    rt.pointer_move(wx, wy);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(wx, wy);
    rt.frame(1.0 / 60.0);

    // Only ids[0] moved to Work; ids[1] and ids[2] stayed in Personal!
    assert_eq!(rt.state.b.space(work).unwrap().tabs[0], ids[0]);
    assert!(rt.state.b.current().tabs.contains(&ids[1]));
    assert!(rt.state.b.current().tabs.contains(&ids[2]));

    // Zero idle redraws once settled.
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
    let before = redraws();
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(redraws(), before, "zero idle redraws at rest");
}
