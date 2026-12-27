//! Comprehensive headless tests for the horizontal Spaces footer (`crates/app/src/spaces_footer.rs`):
//! - 4 / 6 / 10 Spaces geometry, unchanged dots when fitting, fixed trailing buttons, compact widths,
//!   and left/right sidebar parity.
//! - Accessible labels and Space name hover tooltips (`El::help`).
//! - Subtle Previous/Next chevrons, boundary disabled states, horizontal/vertical wheel & trackpad
//!   scrolling (with momentum guard), and manual scroll staying put across unrelated UI activity.
//! - Automatic reveal of the active Space on switching, keyboard cycling, creating, closing/removing,
//!   and Private browsing entry/exit.
//! - Drag-over-arrow ~450 ms hold + repeated auto-scroll for Tabs (regular & kept), Folders, and
//!   History rows; stop on leave, boundary, and Escape cancel; accurate post-scroll hit-testing;
//!   never dropping on arrows or hidden dots; privacy isolation; Undo; reduced motion; zero idle redraws.

use lointain::drag::Spot;
use lointain::spaces_footer::{self, DOT_SIZE, DRAG_ARROW_HOLD_SECS, DRAG_ARROW_REPEAT_SECS};
use lointain::state::State;
use lointain_core::commands::Action;
use lointain_core::{Section, SpaceId, TabKind};
use rune::{GesturePhase, Key, KeyEvent, Mods, Runtime, WheelEvent};

use crate::common::{COMPACT, STANDARD, info_of, maybe_el, rect_of, redraws, runtime_for, settled_scene};

const CTRL_CMD: Mods = Mods { cmd: true, alt: false, ctrl: true, shift: false, logo: false };

fn make_spaces_state(count: usize, sidebar_width: f32, side: &str) -> State {
    let mut s = State::demo();
    s.bar_inline = true;
    s.config.sidebar.side = side.into();
    s.theme.layout.sidebar_width = sidebar_width;
    let extra = [
        "Personal",
        "Work",
        "Dolomites",
        "Research",
        "Reading",
        "Studio",
        "Kyoto",
        "Garden",
        "Music",
        "Writing",
    ];
    while s.b.spaces.len() > 1 {
        let id = s.b.spaces.last().unwrap().id;
        let _ = s.b.close_space(id);
    }
    let first = s.b.spaces[0].id;
    let _ = s.b.rename_space(first, extra[0]);
    for name in extra.iter().skip(1).take(count.saturating_sub(1)) {
        let _ = s.b.new_space(name);
    }
    let _ = s.b.switch_space(first);
    spaces_footer::reveal_active(&mut s);
    s
}

fn settle(rt: &mut Runtime<State>) {
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
}

/// Long enough for a swipe to come to rest and its slide to end.
fn settle_long(rt: &mut Runtime<State>) {
    for _ in 0..90 {
        rt.frame(1.0 / 60.0);
    }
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
                && e.rect[0] >= bounds[0] - 0.5
                && e.rect[1] >= bounds[1] - 0.5
                && e.rect[0] + e.rect[2] <= bounds[0] + bounds[2] + 0.5
                && e.rect[1] + e.rect[3] <= bounds[1] + bounds[3] + 0.5
        })
        .filter_map(|e| e.text)
        .collect()
}

/// Drawn, and one of the dots the footer shows once it stands still: the others are there to slide
/// in and out.
fn in_reach(rt: &Runtime<State>, sp: SpaceId) -> bool {
    let b = &rt.state.b;
    let shown = rt.state.spaces_footer.window(b, rt.state.theme.layout.sidebar_width).range();
    b.spaces[shown].iter().any(|s| s.id == sp) && info_of(rt, &format!("space-{}", sp.0)).is_some_and(|e| !e.inert && e.opacity == 1.0)
}

fn visible_space_ids(rt: &Runtime<State>) -> Vec<SpaceId> {
    rt.state
        .b
        .spaces
        .iter()
        .filter(|sp| in_reach(rt, sp.id))
        .map(|sp| sp.id)
        .collect()
}

fn click_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("missing element {key:?}"));
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

fn lift_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("missing drag source {key:?}"));
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 12.0, y + 12.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drag.is_some(), "drag did not start from {key:?}");
}

#[test]
fn header_picker_finds_an_offscreen_space_and_escape_closes_it() {
    let mut rt = runtime_for(make_spaces_state(10, 252.0, "left"), (1280.0, 860.0));
    let target = rt.state.b.spaces[9].id;
    assert!(!visible_space_ids(&rt).contains(&target));
    click_key(&mut rt, "show-all-spaces");
    settle(&mut rt);
    assert!(rt.state.bar.open);
    crate::common::press(&mut rt, Key::Escape);
    settle(&mut rt);
    assert!(!rt.state.bar.open);
    click_key(&mut rt, "show-all-spaces");
    settle(&mut rt);
    crate::common::type_text(&mut rt, "Writing");
    crate::common::press(&mut rt, Key::Enter);
    settle(&mut rt);
    assert_eq!(rt.state.b.active_space, target);
    assert!(visible_space_ids(&rt).contains(&target));
}

#[test]
fn footer_geometry_for_4_6_10_spaces_trailing_buttons_compact_and_right_sidebar() {
    // 1. 4 Spaces on desktop (1280×1024, 252pt sidebar): all 4 fit unchanged, NO chevrons.
    let rt4 = runtime_for(make_spaces_state(4, 252.0, "left"), (1280.0, 1024.0));
    assert_eq!(visible_space_ids(&rt4).len(), 4);
    assert!(rect_of(&rt4, "show-all-spaces").is_none());
    assert!(rect_of(&rt4, "spaces-prev").is_none(), "no prev chevron when 4 spaces fit");
    assert!(rect_of(&rt4, "spaces-next").is_none(), "no next chevron when 4 spaces fit");
    assert!(texts_in(&rt4, "spaces").is_empty(), "footer has no inline text labels");
    let plus4 = rect_of(&rt4, "new-space-button").unwrap();
    let pal4 = rect_of(&rt4, "appearance-button").unwrap();
    let set4 = rect_of(&rt4, "settings-button").unwrap();
    assert!(plus4[0] < pal4[0] && pal4[0] < set4[0], "trailing order: New Space, Palette, Settings");
    assert!(set4[0] + set4[2] <= 242.5, "trailing buttons stay inside 252pt sidebar: {set4:?}");
    for sp in &rt4.state.b.spaces {
        let r = rect_of(&rt4, &format!("space-{}", sp.id.0)).unwrap();
        assert_eq!((r[2], r[3]), (DOT_SIZE, DOT_SIZE), "fixed 28×28 dot");
        assert!(r[0] + r[2] <= plus4[0], "dots never overlap trailing New space button");
    }

    // 2. 6 and 10 Spaces on desktop: 4 visible dots WITH chevrons, trailing buttons stay pinned identically.
    for count in [6usize, 10] {
        let rt = runtime_for(make_spaces_state(count, 252.0, "left"), (1280.0, 1024.0));
        let vis = visible_space_ids(&rt);
        assert_eq!(vis.len(), 4, "{count} spaces must show 4 visible dots on 252pt desktop sidebar");
        let prev = rect_of(&rt, "spaces-prev").expect("prev chevron present");
        let next = rect_of(&rt, "spaces-next").expect("next chevron present");
        assert!(prev[2] >= 24.0 && next[2] >= 24.0);
        let first_dot = rect_of(&rt, &format!("space-{}", vis[0].0)).unwrap();
        let last_dot = rect_of(&rt, &format!("space-{}", vis[3].0)).unwrap();
        let plus = rect_of(&rt, "new-space-button").unwrap();
        let pal = rect_of(&rt, "appearance-button").unwrap();
        let set = rect_of(&rt, "settings-button").unwrap();
        assert!(prev[0] + prev[2] <= first_dot[0] + 0.5);
        assert!(last_dot[0] + last_dot[2] <= next[0] + 0.5);
        assert!(next[0] + next[2] <= plus[0] + 0.5, "next chevron clears New space button");
        assert!((plus[0] - plus4[0]).abs() < 0.5, "New space stays fixed at trailing edge");
        assert!((pal[0] - pal4[0]).abs() < 0.5, "Palette stays fixed at trailing edge");
        assert!((set[0] - set4[0]).abs() < 0.5, "Settings stays fixed at trailing edge");
        for id in &vis {
            let r = rect_of(&rt, &format!("space-{}", id.0)).unwrap();
            assert_eq!((r[2], r[3]), (DOT_SIZE, DOT_SIZE), "dots stay fixed 28×28 in overflow");
        }
        assert!(info_of(&rt, "spaces-prev").unwrap().disabled, "prev disabled at offset 0");
        assert!(info_of(&rt, "spaces-next").unwrap().focusable, "next enabled at offset 0");
    }

    // 3. Compact sidebar widths adapt visible count without shrinking dots or clipping trailing buttons.
    for (sb_w, expected_vis) in [(208.0_f32, 3usize), (180.0, 2), (160.0, 1)] {
        let rt = runtime_for(make_spaces_state(10, sb_w, "left"), (720.0, 480.0));
        let vis = visible_space_ids(&rt);
        assert_eq!(vis.len(), expected_vis, "sidebar {sb_w}pt adapts to {expected_vis} visible dots");
        let next = rect_of(&rt, "spaces-next").unwrap();
        let plus = rect_of(&rt, "new-space-button").unwrap();
        let set = rect_of(&rt, "settings-button").unwrap();
        assert!(next[0] + next[2] <= plus[0] + 0.5, "sidebar {sb_w}pt: next clears trailing buttons");
        assert!(set[0] + set[2] <= sb_w - 9.5, "sidebar {sb_w}pt: trailing stays inside sidebar ({set:?})");
        for id in &vis {
            let r = rect_of(&rt, &format!("space-{}", id.0)).unwrap();
            assert_eq!((r[2], r[3]), (DOT_SIZE, DOT_SIZE));
        }
    }

    // 4. Right-side sidebar layout: all footer elements stay cleanly inside the right sidebar.
    let rt_r = runtime_for(make_spaces_state(10, 252.0, "right"), (1280.0, 1024.0));
    let sb_left = 1280.0 - 252.0;
    let prev_r = rect_of(&rt_r, "spaces-prev").unwrap();
    let set_r = rect_of(&rt_r, "settings-button").unwrap();
    assert!(prev_r[0] >= sb_left + 9.5, "right sidebar prev chevron inside right sidebar: {prev_r:?}");
    assert!(set_r[0] + set_r[2] <= 1280.0 - 9.5, "right sidebar settings inside window: {set_r:?}");
    assert_eq!(visible_space_ids(&rt_r).len(), 4);
}

#[test]
fn arrows_wheel_trackpad_tooltips_and_manual_scroll_persistence_vs_reveal() {
    let mut rt = runtime_for(make_spaces_state(10, 252.0, "left"), (1280.0, 1024.0));
    let ids: Vec<SpaceId> = rt.state.b.spaces.iter().map(|s| s.id).collect();
    assert_eq!(visible_space_ids(&rt), &ids[0..4]);

    // 1. Accessible name & tooltip on hover (>= 0.28s) for Space dot.
    let work_key = format!("space-{}", ids[1].0);
    let work_info = info_of(&rt, &work_key).unwrap();
    assert_eq!(work_info.role, "button");
    assert_eq!(work_info.label.as_deref(), Some("Space Work"));
    assert_eq!(work_info.help.as_deref(), Some("Work"));
    let wr = work_info.rect;
    rt.pointer_move(wr[0] + wr[2] * 0.5, wr[1] + wr[3] * 0.5);
    rt.frame(0.0);
    assert!(rt.help_tooltip().is_none(), "tooltip waits for hover delay");
    rt.frame(0.30);
    let (tip_text, tip_rect) = rt.help_tooltip().expect("Space name tooltip shown on hover");
    assert_eq!(tip_text, "Work");
    assert!(tip_rect[1] + tip_rect[3] <= wr[1], "tooltip sits cleanly above Space dot: {tip_rect:?} vs {wr:?}");

    // 2. Chevron clicks advance window cleanly to right boundary, disabling Next at end.
    for first in [4, 6] {
        click_key(&mut rt, "spaces-next");
        assert_eq!(rt.state.spaces_footer.scroll.first, first, "a press shows the next full set");
        assert_eq!(visible_space_ids(&rt), &ids[first..first + 4]);
    }
    assert!(!info_of(&rt, "spaces-prev").unwrap().disabled);
    assert!(info_of(&rt, "spaces-next").unwrap().disabled, "next disabled at right boundary");
    // Clicking disabled next does nothing.
    click_key(&mut rt, "spaces-next");
    assert_eq!(rt.state.spaces_footer.scroll.first, 6);

    // 3. Clicking prev goes back a set.
    click_key(&mut rt, "spaces-prev");
    assert_eq!(rt.state.spaces_footer.scroll.first, 2);
    assert_eq!(visible_space_ids(&rt), &ids[2..6]);
    settle(&mut rt);

    // 4. Horizontal wheel & precise trackpad scroll (and momentum guard) over the dot strip.
    let strip_r = rect_of(&rt, "spaces-strip").unwrap();
    let (sx, sy) = (strip_r[0] + strip_r[2] * 0.5, strip_r[1] + strip_r[3] * 0.5);
    // Negative dx goes on by one, positive back by one.
    rt.wheel_xy(sx, sy, -28.0, 0.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.spaces_footer.scroll.first, 3);
    rt.wheel_xy(sx, sy, 28.0, 0.0);
    settle_long(&mut rt);
    assert_eq!(rt.state.spaces_footer.scroll.first, 2);
    // A swipe moves the dots with the fingers, point for point.
    let watched = format!("space-{}", ids[4].0);
    let x0 = rect_of(&rt, &watched).unwrap()[0];
    let swipe = |rt: &mut Runtime<State>, dx: f32, momentum: bool, phase: GesturePhase| {
        rt.wheel_event(WheelEvent::new(dx, 0.0).at(sx, sy).precise(true).momentum(momentum).phase(phase));
        rt.frame(1.0 / 60.0);
        rect_of(rt, &watched).unwrap()[0]
    };
    let x = swipe(&mut rt, -10.0, false, GesturePhase::Began);
    assert!((x - (x0 - 10.0)).abs() < 0.6, "10 points left with the fingers: {x0} to {x}");
    let x = swipe(&mut rt, -30.0, false, GesturePhase::Moved);
    assert!((x - (x0 - 40.0)).abs() < 0.6, "40 points left with the fingers: {x0} to {x}");
    // It goes on gliding after the fingers lift, and then rests on whole dots.
    swipe(&mut rt, 0.0, false, GesturePhase::Ended);
    let x = swipe(&mut rt, -20.0, true, GesturePhase::Moved);
    assert!((x - (x0 - 60.0)).abs() < 0.6, "the momentum carries it: {x0} to {x}");
    settle_long(&mut rt);
    let x = rect_of(&rt, &watched).unwrap()[0];
    assert!((x - (x0 - 3.0 * DOT_SIZE)).abs() < 0.1, "at rest on whole dots, on and not back: {x0} to {x}");
    assert_eq!(visible_space_ids(&rt), &ids[5..9]);
    for id in &ids {
        let e = info_of(&rt, &format!("space-{}", id.0)).unwrap();
        assert_eq!(e.opacity, if e.inert { 0.0 } else { 1.0 }, "at rest nothing shows of a dot out of view");
    }

    // 5. Manual scroll MUST stay put across unrelated UI activity (selecting tabs, idle frames).
    assert_eq!(rt.state.b.active_space, ids[0], "Space 0 is active while scrolled to offset 5");
    let other_tab = rt.state.b.current().tabs[0];
    rt.update(|s, _| s.select(other_tab));
    settle(&mut rt);
    assert_eq!(rt.state.spaces_footer.scroll.first, 5, "selecting a tab preserves manual footer scroll");
    assert_eq!(visible_space_ids(&rt), &ids[5..9]);

    // 6. Keyboard Space navigation (⌃⌘→) reveals the newly selected Space immediately.
    rt.key(KeyEvent { key: Key::Right, mods: CTRL_CMD });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.active_space, ids[1]);
    assert!(visible_space_ids(&rt).contains(&ids[1]), "keyboard NextSpace reveals newly active Space 1");
    assert_eq!(rt.state.spaces_footer.scroll.first, 1);

    // Keyboard cycling backward wraps to the last Space and reveals it.
    rt.key(KeyEvent { key: Key::Left, mods: CTRL_CMD });
    rt.frame(1.0 / 60.0);
    rt.key(KeyEvent { key: Key::Left, mods: CTRL_CMD });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.active_space, ids[9]);
    assert!(visible_space_ids(&rt).contains(&ids[9]), "wrapping PrevSpace reveals Space 9");

    // 7. Opening a new Space via footer + opens inline naming (no phantom Space) and reveals it on Enter.
    rt.update(|s, _| s.switch_space(ids[0]));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.spaces_footer.scroll.first, 0);
    click_key(&mut rt, "new-space-button");
    assert!(rt.state.creating_space.is_some(), "footer + opens inline Space creation");
    assert_eq!(rt.state.b.spaces.len(), 10, "no phantom Space before Enter");
    for c in "Alpine".chars() {
        rt.key(KeyEvent { key: Key::Text(c.to_string()), mods: Mods::default() });
        rt.frame(1.0 / 60.0);
    }
    rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
    let newest = rt.state.b.active_space;
    assert!(visible_space_ids(&rt).contains(&newest), "committing New space reveals it");
    assert_eq!(rt.state.b.spaces.len(), 11);

    // 8. Deleting Spaces reveals the remaining active Space and removes arrows once <= 4 remain.
    while rt.state.b.spaces.len() > 4 {
        rt.update(|s, tx| s.run(Action::DeleteSpace, tx));
        rt.update(|s, tx| assert!(s.accept_confirm(tx)));
        rt.frame(1.0 / 60.0);
        let cur = rt.state.b.active_space;
        assert!(visible_space_ids(&rt).contains(&cur), "active Space stays revealed after DeleteSpace");
    }
    assert_eq!(rt.state.b.spaces.len(), 4);
    assert!(rect_of(&rt, "spaces-prev").is_none(), "chevrons disappear once back to 4 spaces");
    assert!(rect_of(&rt, "spaces-next").is_none());
}

#[test]
fn drag_over_arrow_autoscrolls_for_tab_kept_folder_and_history_with_undo_escape_and_hit_accuracy() {
    // 1. Regular tab drag: 450 ms initial hold, 440 ms repeat, stop on boundary, never drop on arrow
    //    or hidden dot, move onto newly revealed dot, drop preserves Regular tier, Undo restores!
    let mut s = make_spaces_state(10, 252.0, "left");
    let sp0 = s.b.spaces[0].id;
    let reg_tab = s.b.current().tabs[0];
    let kept_tab = s.b.current().tabs[1];
    s.b.keep_tab(kept_tab).unwrap();
    let f_tab = s.b.new_tab(sp0, "https://example.org/huts").unwrap();
    s.b.tab_mut(f_tab).unwrap().title = "Alpine Huts".into();
    s.b.tab_mut(f_tab).unwrap().loading = false;
    let kept_folder = s.b.create_folder(sp0, "Trips", Section::Kept, &[f_tab]).unwrap();
    let ids: Vec<SpaceId> = s.b.spaces.iter().map(|sp| sp.id).collect();
    let mut rt = runtime_for(s, (1280.0, 1024.0));

    lift_key(&mut rt, &format!("tab-{}", reg_tab.0));
    let next_r = rect_of(&rt, "spaces-next").unwrap();
    let (nx, ny) = (next_r[0] + next_r[2] * 0.5, next_r[1] + next_r[3] * 0.5);
    rt.pointer_move(nx, ny);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.spaces_footer.drag_arrow.is_some(), "holding over Next arrow arms auto-scroll");
    assert_eq!(rt.state.drag.unwrap().over, None, "arrow never sets a Space drop target");

    // Before 450 ms: must NOT scroll yet.
    rt.frame(0.30);
    assert_eq!(rt.state.spaces_footer.scroll.first, 0, "does not scroll before 450ms");

    // Past 450 ms: scrolls once to offset 1!
    rt.frame(0.20);
    assert_eq!(rt.state.spaces_footer.scroll.first, 1, "scrolls once after ~450ms");
    assert!(!visible_space_ids(&rt).contains(&ids[0]), "Space 0 is now hidden");
    assert!(visible_space_ids(&rt).contains(&ids[4]), "Space 4 is now visible");
    assert!(
        spaces_footer::visible_space_dot_rect(&rt.state, ids[0], 1280.0, 1024.0).is_none(),
        "hidden Space 0 has no drop rect"
    );

    // Repeat interval (~440 ms): scrolls repeatedly until hitting the right boundary (offset 6).
    for expected in 2..=6 {
        rt.frame(DRAG_ARROW_REPEAT_SECS + 0.02);
        assert_eq!(rt.state.spaces_footer.scroll.first, expected, "repeated auto-scroll step {expected}");
    }
    assert_eq!(rt.state.spaces_footer.drag_arrow, None, "auto-scroll stops automatically at boundary");
    rt.frame(1.0);
    assert_eq!(rt.state.spaces_footer.scroll.first, 6, "stays clamped at boundary");

    // Dropping directly on the Next arrow MUST NEVER move the tab!
    rt.pointer_up(nx, ny);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.tab(reg_tab).unwrap().space, sp0, "dropping on arrow never drops tab");
    assert_eq!(rt.state.spaces_footer.scroll.first, 0, "ending drag after drag-scroll reveals active Space");

    // Lift regular tab again, scroll to offset 2, move pointer onto newly visible Space 5, drop & Undo!
    lift_key(&mut rt, &format!("tab-{}", reg_tab.0));
    rt.pointer_move(nx, ny);
    rt.frame(1.0 / 60.0);
    rt.frame(DRAG_ARROW_HOLD_SECS + 0.02);
    rt.frame(DRAG_ARROW_REPEAT_SECS + 0.02);
    assert_eq!(rt.state.spaces_footer.scroll.first, 2);
    let sp5 = ids[5];
    let sp5_r = rect_of(&rt, &format!("space-{}", sp5.0)).expect("Space 5 visible after auto-scroll");
    let (x5, y5) = (sp5_r[0] + sp5_r[2] * 0.5, sp5_r[1] + sp5_r[3] * 0.5);
    rt.pointer_move(x5, y5);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.spaces_footer.drag_arrow, None, "leaving arrow stops auto-scroll immediately");
    assert_eq!(rt.state.drag.unwrap().over, Some(Spot::Space(sp5)), "post-scroll hit-test targets Space 5");
    rt.pointer_up(x5, y5);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.tab(reg_tab).unwrap().space, sp5, "regular tab moved to Space 5");
    assert_eq!(rt.state.b.space(sp5).unwrap().tab_kind(reg_tab), Some(TabKind::Regular), "Regular identity preserved");
    rt.update(|s, _| s.undo_move());
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.tab(reg_tab).unwrap().space, sp0, "Undo restored regular tab");
    assert_eq!(rt.state.b.space(sp0).unwrap().tab_kind(reg_tab), Some(TabKind::Regular));

    // 2. Kept tab drag: auto-scrolls, drops on Space 4, preserves Kept identity, Undo restores!
    lift_key(&mut rt, &format!("tab-{}", kept_tab.0));
    rt.pointer_move(nx, ny);
    rt.frame(1.0 / 60.0);
    rt.frame(DRAG_ARROW_HOLD_SECS + 0.02);
    let sp4 = ids[4];
    let sp4_r = rect_of(&rt, &format!("space-{}", sp4.0)).expect("Space 4 visible");
    let (x4, y4) = (sp4_r[0] + sp4_r[2] * 0.5, sp4_r[1] + sp4_r[3] * 0.5);
    rt.pointer_move(x4, y4);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x4, y4);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.tab(kept_tab).unwrap().space, sp4);
    assert_eq!(rt.state.b.space(sp4).unwrap().tab_kind(kept_tab), Some(TabKind::Kept), "Kept identity preserved");
    rt.update(|s, _| s.undo_move());
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.tab(kept_tab).unwrap().space, sp0);
    assert_eq!(rt.state.b.space(sp0).unwrap().tab_kind(kept_tab), Some(TabKind::Kept));

    // 3. Kept folder drag: auto-scrolls, drops on Space 4, preserves Kept folder + member, Undo restores!
    lift_key(&mut rt, &format!("folder-{}", kept_folder.0));
    rt.pointer_move(nx, ny);
    rt.frame(1.0 / 60.0);
    rt.frame(DRAG_ARROW_HOLD_SECS + 0.02);
    let sp4_r = rect_of(&rt, &format!("space-{}", sp4.0)).unwrap();
    let (x4, y4) = (sp4_r[0] + sp4_r[2] * 0.5, sp4_r[1] + sp4_r[3] * 0.5);
    rt.pointer_move(x4, y4);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x4, y4);
    rt.frame(1.0 / 60.0);
    let moved_f = rt.state.b.space(sp4).unwrap().folder(kept_folder).expect("folder moved to Space 4");
    assert_eq!(moved_f.section, Section::Kept, "folder Kept section preserved");
    assert_eq!(moved_f.tabs, vec![f_tab]);
    rt.update(|s, _| s.undo_move());
    rt.frame(1.0 / 60.0);
    assert!(rt.state.b.space(sp0).unwrap().folder(kept_folder).is_some(), "Undo restored folder");

    // 4. Stop on leave + Escape cancel:
    lift_key(&mut rt, &format!("tab-{}", reg_tab.0));
    rt.pointer_move(nx, ny);
    rt.frame(1.0 / 60.0);
    rt.frame(0.20);
    assert!(rt.state.spaces_footer.drag_arrow.is_some());
    // Leave arrow onto a tab row: stops timer immediately, waiting 1s does not scroll.
    let tab_r = rect_of(&rt, &format!("tab-{}", reg_tab.0)).unwrap();
    rt.pointer_move(tab_r[0] + 50.0, tab_r[1] + 15.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.spaces_footer.drag_arrow, None, "leaving arrow clears hold timer");
    rt.frame(1.0);
    assert_eq!(rt.state.spaces_footer.scroll.first, 0, "no scroll after leaving arrow");
    // Re-enter arrow, auto-scroll once, then press Escape -> cancels drag, stops timer, reveals Space 0.
    rt.pointer_move(nx, ny);
    rt.frame(1.0 / 60.0);
    rt.frame(DRAG_ARROW_HOLD_SECS + 0.02);
    assert_eq!(rt.state.spaces_footer.scroll.first, 1);
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drag.is_none());
    assert_eq!(rt.state.spaces_footer.drag_arrow, None);
    assert_eq!(rt.state.spaces_footer.scroll.first, 0, "Escape cancel reveals active Space");
    assert_eq!(rt.state.b.tab(reg_tab).unwrap().space, sp0);
}

#[test]
fn history_row_drag_autoscrolls_keeps_in_far_space_and_respects_privacy_and_undo() {
    let mut s = make_spaces_state(10, 252.0, "left");
    lointain::history::seed_demo_scene(&mut s);
    s.open_history();
    let ids: Vec<SpaceId> = s.b.spaces.iter().map(|sp| sp.id).collect();
    let mut rt = runtime_for(s, (1280.0, 1024.0));

    // Find a draggable History row in the timeline.
    let row_key = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("history-row-")) && !e.exiting)
        .and_then(|e| e.key)
        .expect("history row present");

    lift_key(&mut rt, &row_key);
    let next_r = rect_of(&rt, "spaces-next").unwrap();
    let (nx, ny) = (next_r[0] + next_r[2] * 0.5, next_r[1] + next_r[3] * 0.5);
    rt.pointer_move(nx, ny);
    rt.frame(1.0 / 60.0);
    rt.frame(DRAG_ARROW_HOLD_SECS + 0.02);
    assert_eq!(rt.state.spaces_footer.scroll.first, 1, "History drag auto-scrolls Space footer");

    let sp4 = ids[4];
    let kept_before = rt.state.b.space(sp4).unwrap().kept.len();
    let sp4_r = rect_of(&rt, &format!("space-{}", sp4.0)).expect("Space 4 revealed");
    let (x4, y4) = (sp4_r[0] + sp4_r[2] * 0.5, sp4_r[1] + sp4_r[3] * 0.5);
    rt.pointer_move(x4, y4);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drag.unwrap().over, Some(Spot::Space(sp4)));
    rt.pointer_up(x4, y4);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.space(sp4).unwrap().kept.len(), kept_before + 1, "History row kept in scrolled-to Space");

    // Undo removes the kept link cleanly.
    rt.update(|s, _| s.undo_move());
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.space(sp4).unwrap().kept.len(), kept_before, "Undo removes kept History link");
}

#[test]
fn private_isolation_reduced_motion_and_zero_idle_redraws() {
    let mut s = make_spaces_state(8, 252.0, "left");
    let normal_sp0 = s.b.spaces[0].id;
    let normal_tab = s.b.current().tabs[0];
    let (priv_sp, _) = s.b.open_private("Private");
    let priv_tab = s.b.new_tab(priv_sp, "https://private.example/doc").unwrap();
    s.b.tab_mut(priv_tab).unwrap().title = "Private Doc".into();
    s.b.tab_mut(priv_tab).unwrap().loading = false;
    let _ = s.b.select_tab(priv_tab);
    spaces_footer::reveal_active(&mut s);

    let mut rt = runtime_for(s, (1280.0, 1024.0));
    rt.set_system_reduced_motion(true);
    settle(&mut rt);

    // 1. Private dot is revealed at the end of the overflowing strip.
    assert!(visible_space_ids(&rt).contains(&priv_sp), "Private dot revealed on entry");

    // 2. Dragging a private tab over a normal Space dot in the overflowing strip NEVER targets or drops.
    let vis_normal = visible_space_ids(&rt).into_iter().find(|&id| id != priv_sp).unwrap();
    lift_key(&mut rt, &format!("tab-{}", priv_tab.0));
    let nr = rect_of(&rt, &format!("space-{}", vis_normal.0)).unwrap();
    rt.pointer_move(nr[0] + nr[2] * 0.5, nr[1] + nr[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drag.unwrap().over, None, "private tab cannot target normal Space dot");
    rt.pointer_up(nr[0] + nr[2] * 0.5, nr[1] + nr[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.tab(priv_tab).unwrap().space, priv_sp);

    // 3. Switch back to normal Space 0, scroll so Private dot is visible, verify normal tab cannot drop on Private.
    rt.update(|s, _| s.switch_space(normal_sp0));
    rt.frame(1.0 / 60.0);
    assert!(visible_space_ids(&rt).contains(&normal_sp0));
    // Scroll to end where Private mask dot sits.
    for _ in 0..8 {
        click_key(&mut rt, "spaces-next");
    }
    assert!(visible_space_ids(&rt).contains(&priv_sp));
    lift_key(&mut rt, &format!("tab-{}", normal_tab.0));
    let pr = rect_of(&rt, &format!("space-{}", priv_sp.0)).unwrap();
    rt.pointer_move(pr[0] + pr[2] * 0.5, pr[1] + pr[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drag.unwrap().over, None, "normal tab cannot target Private mask dot");
    rt.pointer_up(pr[0] + pr[2] * 0.5, pr[1] + pr[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.tab(normal_tab).unwrap().space, normal_sp0);

    // 4. End Private: removes Private dot and reveals active normal Space.
    rt.update(|s, _| s.end_private());
    rt.frame(1.0 / 60.0);
    assert!(rt.state.b.private_space().is_none());
    assert!(visible_space_ids(&rt).contains(&rt.state.b.active_space));

    // 5. Move pointer away from help elements and verify 120 idle frames ask for ZERO redraws!
    rt.pointer_move(600.0, 500.0);
    for _ in 0..30 {
        rt.frame(0.5);
    }
    let before = redraws();
    for _ in 0..120 {
        rt.frame(1.0 / 120.0);
    }
    assert_eq!(redraws() - before, 0, "120 idle frames with overflowing Spaces footer must produce 0 redraws");
}

const ALT_ONLY: Mods = Mods { cmd: false, alt: true, ctrl: false, shift: false, logo: false };

#[test]
fn space_dot_click_vs_horizontal_drag_reorder_tooltip_fixed_trailing_and_keyboard_cycling() {
    let mut s = make_spaces_state(4, 252.0, "left");
    let ids = s.b.normal_space_order();
    let [p, w, r, t] = [ids[0], ids[1], ids[2], ids[3]];
    s.b.set_color(w, lointain_core::SpaceColor::Own("#E7A3B1".into())).unwrap();
    let active_tab_before = s.b.current().active;
    let mut rt = runtime_for(s, (1280.0, 860.0));

    let plus_before = rect_of(&rt, "new-space-button").unwrap();
    let pal_before = rect_of(&rt, "appearance-button").unwrap();
    let set_before = rect_of(&rt, "settings-button").unwrap();

    // 1. Ordinary click (and small < 6pt wobble) switches active Space without reordering.
    let w_rect = rect_of(&rt, &format!("space-{}", w.0)).unwrap();
    let (wx, wy) = (w_rect[0] + w_rect[2] * 0.5, w_rect[1] + w_rect[3] * 0.5);
    rt.pointer_move(wx, wy);
    rt.pointer_down(wx, wy);
    rt.pointer_move(wx + 4.5, wy); // below 6pt threshold
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.spaces_footer.is_reordering(), "4.5pt move must not lift dot");
    rt.pointer_up(wx + 4.5, wy);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.active_space, w, "small wobble click switches Space");
    assert_eq!(rt.state.b.normal_space_order(), vec![p, w, r, t], "order unchanged on click");
    assert!(rt.state.visible_toast().is_none(), "no Undo toast on click");

    // Switch back to Personal before dragging Work.
    click_key(&mut rt, &format!("space-{}", p.0));
    assert_eq!(rt.state.b.active_space, p);
    assert_eq!(rt.state.b.current().active, active_tab_before);

    // 2. Horizontal drag past 6pt lifts dot, shows compact Space name tooltip, slides neighbors,
    //    keeps trailing buttons fixed, and commits order on release without changing active Space.
    let w_rect = rect_of(&rt, &format!("space-{}", w.0)).unwrap();
    let t_rect = rect_of(&rt, &format!("space-{}", t.0)).unwrap();
    let (wx, wy) = (w_rect[0] + w_rect[2] * 0.5, w_rect[1] + w_rect[3] * 0.5);
    let tx = t_rect[0] + t_rect[2] * 0.5;
    rt.pointer_move(wx, wy);
    rt.pointer_down(wx, wy);
    rt.pointer_move(wx + 8.0, wy); // past 6pt threshold
    rt.frame(1.0 / 60.0);
    assert!(rt.state.spaces_footer.is_reordering(), "horizontal drag >= 6pt lifts dot");

    // Drag across to slot 3 (Travel's resting X).
    rt.pointer_move(tx, wy);
    rt.frame(1.0 / 60.0);
    let drag_state = rt.state.spaces_footer.reorder.expect("active reorder drag");
    assert_eq!(drag_state.target_index, 3);
    assert!(!drag_state.invalid);

    // Compact Space name tooltip is visible directly above the lifted dot.
    let tip = info_of(&rt, "space-reorder-tooltip").expect("compact Space name tooltip visible while lifted");
    assert_eq!(tip.role, "tooltip");
    assert_eq!(tip.label.as_deref(), Some("Work"));
    assert!(tip.rect[1] + tip.rect[3] <= w_rect[1], "tooltip sits above dot rail");

    // Trailing New/Palette/Settings buttons remain completely fixed during drag.
    assert!((rect_of(&rt, "new-space-button").unwrap()[0] - plus_before[0]).abs() < 0.5);
    assert!((rect_of(&rt, "appearance-button").unwrap()[0] - pal_before[0]).abs() < 0.5);
    assert!((rect_of(&rt, "settings-button").unwrap()[0] - set_before[0]).abs() < 0.5);

    // Release to commit!
    rt.pointer_up(tx, wy);
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.spaces_footer.is_reordering());
    assert!(rect_of(&rt, "space-reorder-tooltip").is_none(), "tooltip clears on drop");
    assert_eq!(rt.state.b.normal_space_order(), vec![p, r, t, w], "Work committed to slot 3");
    assert_eq!(rt.state.b.active_space, p, "active Space unchanged on reorder");
    assert_eq!(rt.state.b.current().active, active_tab_before, "active page/tab unchanged");
    assert_eq!(rt.state.b.space(w).unwrap().color.as_deref(), Some("#E7A3B1"), "colour preserved");
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Spaces reordered"));

    // Keyboard cycling (⌃⌘→) follows the new visual order: Personal -> Dolomites -> Research -> Work.
    rt.key(KeyEvent { key: Key::Right, mods: CTRL_CMD });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.active_space, r);
    rt.key(KeyEvent { key: Key::Right, mods: CTRL_CMD });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.active_space, t);
    rt.key(KeyEvent { key: Key::Right, mods: CTRL_CMD });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.active_space, w);
}

/// A dot changes places with its neighbour half way there, both ways, when the row fits and when it
/// overflows.
#[test]
fn a_dot_in_hand_takes_the_place_it_is_nearest_to() {
    for total in 2..=10_usize {
        let mut s = make_spaces_state(total, 252.0, "left");
        let ids = s.b.normal_space_order();
        assert_eq!(ids.len(), total);
        let w = s.spaces_footer.window(&s.b, 252.0);
        assert_eq!(w.offset, 0);
        let (shown, stride) = (w.visible_count, w.stride());
        for (from, &id) in ids.iter().enumerate().take(shown) {
            for left in (0..=((shown - 1) as f32 * stride) as usize).map(|x| x as f32) {
                spaces_footer::pose_reorder(&mut s, id, 10.0, [10.0 + DOT_SIZE * 0.5 + left, 834.0]);
                let nearest = (left / stride).round() as usize;
                assert_eq!(s.spaces_footer.reorder.unwrap().target_index, nearest, "{total} dots, dot {from} at {left}");
            }
        }
    }
}

#[test]
fn space_dot_reorder_cancellation_escape_invalid_drop_and_blur() {
    let mut rt = runtime_for(make_spaces_state(4, 252.0, "left"), (1280.0, 860.0));
    let orig = rt.state.b.normal_space_order();
    let w = orig[1];
    let t = orig[3];

    // 1. Escape cancels cleanly.
    let w_rect = rect_of(&rt, &format!("space-{}", w.0)).unwrap();
    let t_rect = rect_of(&rt, &format!("space-{}", t.0)).unwrap();
    let (wx, wy) = (w_rect[0] + w_rect[2] * 0.5, w_rect[1] + w_rect[3] * 0.5);
    let tx = t_rect[0] + t_rect[2] * 0.5;
    rt.pointer_move(wx, wy);
    rt.pointer_down(wx, wy);
    rt.pointer_move(tx, wy);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.spaces_footer.is_reordering());
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.spaces_footer.is_reordering(), "Escape clears active reorder");
    assert_eq!(rt.state.b.normal_space_order(), orig, "Escape preserves original order");
    assert!(rt.state.visible_toast().is_none(), "Escape shows no Undo toast");
    rt.pointer_up(tx, wy);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.normal_space_order(), orig);

    // 2. Invalid drop (dragging vertically far off the footer rail) cancels cleanly on release.
    rt.pointer_move(wx, wy);
    rt.pointer_down(wx, wy);
    rt.pointer_move(tx, wy);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.spaces_footer.reorder.unwrap().target_index, 3);
    rt.pointer_move(tx, wy - 120.0); // > REORDER_VERTICAL_LIMIT
    rt.frame(1.0 / 60.0);
    assert!(rt.state.spaces_footer.reorder.unwrap().invalid, "far vertical drag marks invalid");
    assert!(rect_of(&rt, "space-reorder-tooltip").is_none(), "tooltip hides when drop invalid");
    rt.pointer_up(tx, wy - 120.0);
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.spaces_footer.is_reordering());
    assert_eq!(rt.state.b.normal_space_order(), orig, "invalid drop never commits");
    assert!(rt.state.visible_toast().is_none());

    // So does letting go off the sidebar's side, level with the row.
    rt.pointer_move(wx, wy);
    rt.pointer_down(wx, wy);
    rt.pointer_move(tx, wy);
    rt.pointer_move(wx + 400.0, wy);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.spaces_footer.reorder.unwrap().invalid, "off the sidebar's side marks invalid");
    rt.pointer_up(wx + 400.0, wy);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.normal_space_order(), orig, "a drop off the side never commits");

    // 3. Window blur cancels cleanly without committing.
    rt.pointer_move(wx, wy);
    rt.pointer_down(wx, wy);
    rt.pointer_move(tx, wy);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.spaces_footer.is_reordering());
    rt.window_focus(false);
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.spaces_footer.is_reordering(), "blur cancels active reorder");
    assert_eq!(rt.state.b.normal_space_order(), orig, "blur preserves original order");
    assert!(rt.state.visible_toast().is_none());
}

#[test]
fn space_dot_reorder_targeted_undo_preserves_unrelated_edits_and_persists_across_restart() {
    let mut rt = runtime_for(make_spaces_state(4, 252.0, "left"), (1280.0, 860.0));
    let orig = rt.state.b.normal_space_order();
    let [p, w, r, t] = [orig[0], orig[1], orig[2], orig[3]];

    // Drag Work to slot 3.
    let w_rect = rect_of(&rt, &format!("space-{}", w.0)).unwrap();
    let t_rect = rect_of(&rt, &format!("space-{}", t.0)).unwrap();
    let (wx, wy) = (w_rect[0] + w_rect[2] * 0.5, w_rect[1] + w_rect[3] * 0.5);
    let tx = t_rect[0] + t_rect[2] * 0.5;
    rt.pointer_move(wx, wy);
    rt.pointer_down(wx, wy);
    rt.pointer_move(tx, wy);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(tx, wy);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.normal_space_order(), vec![p, r, t, w]);
    assert!(rect_of(&rt, "toast-action").is_some(), "Undo button rendered in toast");

    // Make unrelated edits: rename Work, open a new tab in Personal, create a new Space in background.
    rt.update(|s, _| {
        s.b.rename_space(w, "Studio").unwrap();
        s.b.new_tab(p, "https://example.org/new-note").unwrap();
        let _ = s.b.new_space_background("Archive-Proof");
    });
    let added_space = *rt.state.b.normal_space_order().last().unwrap();
    rt.frame(1.0 / 60.0);

    // Click the Undo button in the toast!
    click_key(&mut rt, "toast-action");
    assert_eq!(rt.state.b.normal_space_order(), vec![p, w, r, t, added_space], "Undo restores order without dropping new Space");
    assert_eq!(rt.state.b.space(w).unwrap().name, "Studio", "unrelated rename preserved");
    assert_eq!(rt.state.b.active_space, p, "active Space preserved");
    assert!(
        rt.state.b.space(p).unwrap().tabs.iter().any(|id| rt.state.b.tab(*id).unwrap().url == "https://example.org/new-note"),
        "unrelated new tab preserved"
    );

    // Reorder again and verify persistence across restart via session::save / session::restore.
    rt.update(|s, _| {
        assert!(s.commit_space_reorder(t, 0));
    });
    let saved = lointain_core::session::save(&rt.state.b);
    let restored = lointain_core::session::restore(&saved).unwrap();
    let names: Vec<&str> = restored.spaces.iter().map(|sp| sp.name.as_str()).collect();
    assert_eq!(names, vec!["Research", "Personal", "Studio", "Dolomites", "Archive-Proof"]);
    assert_eq!(restored.current().name, "Personal", "active Space preserved across restart");
}

#[test]
fn space_dot_keyboard_option_arrows_overflow_edge_scroll_right_compact_peek_and_privacy() {
    // 1. Option+Left / Option+Right on a focused Space dot with reduced motion + accessible labels.
    let mut rt = runtime_for(make_spaces_state(4, 252.0, "left"), (1280.0, 860.0));
    rt.set_system_reduced_motion(true);
    let orig = rt.state.b.normal_space_order();
    let [p, w, r, t] = [orig[0], orig[1], orig[2], orig[3]];
    let key_w = format!("space-{}", w.0);
    rt.update(move |_, tx| tx.focus(key_w.clone(), true));
    rt.frame(1.0 / 60.0);

    rt.key(KeyEvent { key: Key::Right, mods: ALT_ONLY });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.normal_space_order(), vec![p, r, w, t], "Option+Right moves focused dot right");
    assert_eq!(rt.state.b.active_space, p, "Option+Right does not change active Space");
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Spaces reordered"));

    rt.key(KeyEvent { key: Key::Left, mods: ALT_ONLY });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.normal_space_order(), vec![p, w, r, t], "Option+Left moves focused dot left");
    assert_eq!(rt.state.b.active_space, p);

    // 2. Overflowing strip (10 Spaces): dragging a Space dot to the right edge auto-scrolls and commits far.
    let mut rt_ov = runtime_for(make_spaces_state(10, 252.0, "left"), (1280.0, 860.0));
    let ids10 = rt_ov.state.b.normal_space_order();
    let w_rect = rect_of(&rt_ov, &format!("space-{}", ids10[1].0)).unwrap();
    let next_r = rect_of(&rt_ov, "spaces-next").unwrap();
    let (wx, wy) = (w_rect[0] + w_rect[2] * 0.5, w_rect[1] + w_rect[3] * 0.5);
    let right_edge_x = next_r[0] - 2.0;
    rt_ov.pointer_move(wx, wy);
    rt_ov.pointer_down(wx, wy);
    rt_ov.pointer_move(right_edge_x, wy);
    rt_ov.frame(1.0 / 60.0);
    assert!(rt_ov.state.spaces_footer.is_reordering());
    assert_eq!(rt_ov.state.spaces_footer.reorder.unwrap().edge_dir, 1, "edge auto-scroll armed right");
    rt_ov.frame(DRAG_ARROW_HOLD_SECS + 0.02);
    assert_eq!(rt_ov.state.spaces_footer.scroll.first, 1, "overflow Space reorder auto-scrolled right");
    // What is left of a swipe, or a wheel turned with the dot in hand, does not carry the row off.
    rt_ov.wheel_event(WheelEvent::new(-90.0, 0.0).at(right_edge_x, wy).precise(true).momentum(true));
    rt_ov.wheel_event(WheelEvent::new(0.0, -20.0).at(right_edge_x, wy).notch(true));
    rt_ov.frame(1.0 / 60.0);
    assert_eq!((rt_ov.state.spaces_footer.scroll.first, rt_ov.state.spaces_footer.scroll.pull()), (1, 0.0));
    rt_ov.pointer_up(right_edge_x, wy);
    rt_ov.frame(1.0 / 60.0);
    let new_pos = rt_ov.state.b.normal_space_order().iter().position(|&id| id == ids10[1]).unwrap();
    assert!(new_pos >= 4, "dragged Space landed past the initial 4 visible slots (pos={new_pos})");

    // 3. Right-side sidebar, compact 208pt sidebar, and hidden-sidebar peek all reorder cleanly.
    for (label, side, width, peek) in [
        ("right", "right", 252.0, false),
        ("compact", "left", 208.0, false),
        ("peek", "left", 252.0, true),
    ] {
        let mut s = make_spaces_state(4, width, side);
        if peek {
            s.sidebar = false;
            s.sidebar_shown = 0.0;
            s.peek.show_sticky();
        }
        let ids = s.b.normal_space_order();
        let mut rt_m = runtime_for(s, (960.0, 640.0));
        let d0 = rect_of(&rt_m, &format!("space-{}", ids[0].0)).unwrap_or_else(|| panic!("{label}: missing dot 0"));
        let d2 = rect_of(&rt_m, &format!("space-{}", ids[2].0)).unwrap_or_else(|| panic!("{label}: missing dot 2"));
        let (x0, y0) = (d0[0] + d0[2] * 0.5, d0[1] + d0[3] * 0.5);
        let x2 = d2[0] + d2[2] * 0.5;
        rt_m.pointer_move(x0, y0);
        rt_m.pointer_down(x0, y0);
        rt_m.pointer_move(x2, y0);
        rt_m.frame(1.0 / 60.0);
        assert!(rt_m.state.spaces_footer.is_reordering(), "{label}: lifted");
        rt_m.pointer_up(x2, y0);
        rt_m.frame(1.0 / 60.0);
        assert_eq!(rt_m.state.b.normal_space_order()[2], ids[0], "{label}: committed to slot 2");
        assert_eq!(rt_m.state.b.active_space, ids[0], "{label}: active Space preserved");
    }

    // 4. Privacy isolation + archived Spaces untouched + zero idle redraws.
    let mut sp = make_spaces_state(4, 252.0, "left");
    let extra = sp.b.new_space_background("ArchivedOne");
    let (arch_id, _, _) = sp.b.archive_space(extra, lointain_core::session::unix_now_secs()).unwrap();
    let (priv_id, _) = sp.b.open_private("Private");
    spaces_footer::reveal_active(&mut sp);
    let mut rt_p = runtime_for(sp, (1280.0, 860.0));
    let before_all: Vec<SpaceId> = rt_p.state.b.spaces.iter().map(|s| s.id).collect();
    // Attempting to drag or Option+Left the Private mask dot does nothing.
    let pr = rect_of(&rt_p, &format!("space-{}", priv_id.0)).unwrap();
    let (px, py) = (pr[0] + pr[2] * 0.5, pr[1] + pr[3] * 0.5);
    rt_p.pointer_move(px, py);
    rt_p.pointer_down(px, py);
    rt_p.pointer_move(px - 64.0, py);
    rt_p.frame(1.0 / 60.0);
    assert!(!rt_p.state.spaces_footer.is_reordering(), "Private dot cannot be dragged");
    rt_p.pointer_up(px - 64.0, py);
    rt_p.frame(1.0 / 60.0);
    let key_priv = format!("space-{}", priv_id.0);
    rt_p.update(move |_, tx| tx.focus(key_priv.clone(), true));
    rt_p.frame(1.0 / 60.0);
    rt_p.key(KeyEvent { key: Key::Left, mods: ALT_ONLY });
    rt_p.frame(1.0 / 60.0);
    assert_eq!(rt_p.state.b.spaces.iter().map(|s| s.id).collect::<Vec<_>>(), before_all);
    assert_eq!(rt_p.state.b.archived.len(), 1);
    assert_eq!(rt_p.state.b.archived[0].id, arch_id);

    // 120 idle frames after reordering & settling produce 0 redraws.
    rt.pointer_move(600.0, 400.0);
    for _ in 0..30 {
        rt.frame(0.5);
    }
    let before_idle = redraws();
    for _ in 0..120 {
        rt.frame(1.0 / 120.0);
    }
    assert_eq!(redraws() - before_idle, 0, "120 idle frames after Space reorder must produce 0 redraws");
}

#[test]
fn active_space_dot_wears_a_separated_selection_ring() {
    for scene in ["spaces-overflow-10", "spaces-overflow-private"] {
        for size in [COMPACT, STANDARD] {
            let rt = settled_scene(scene, size);
            let els = rt.elements();
            let active = rt.state.b.active_space;
            let ring = maybe_el(&els, &format!("space-ring-{}", active.0)).unwrap_or_else(|| panic!("{scene} {size:?}: ring"));
            let button = maybe_el(&els, &format!("space-{}", active.0)).expect("dot button");
            assert!((button.rect[2] - 28.0).abs() < 0.5 && (button.rect[3] - 28.0).abs() < 0.5, "button keeps its 28pt size");
            // Inside the button (the focus ring goes around the button), with room to spare.
            assert!(ring.rect[0] >= button.rect[0] + 1.0 && ring.rect[0] + ring.rect[2] <= button.rect[0] + button.rect[2] - 1.0);
            if !rt.state.b.in_private() {
                let dot = maybe_el(&els, &format!("space-dot-{}", active.0)).expect("dot");
                assert!(dot.path.starts_with(&ring.path), "the dot sits in its ring");
                assert!(ring.rect[2] - dot.rect[2] >= 6.0, "a visible gap between ring and dot");
            }
            // Only the active Space wears one.
            let rings = els.iter().filter(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("space-ring-"))).count();
            assert_eq!(rings, 1, "{scene} {size:?}");
        }
    }
}

/// Wherever a swipe has the row, between two dots too, and while it slides after an arrow: a click, a
/// drop and a reorder act on the dot under the pointer.
#[test]
fn a_press_or_a_drop_lands_on_the_dot_under_the_pointer_mid_swipe() {
    let centre = |rt: &Runtime<State>, id: SpaceId| {
        let r = rect_of(rt, &format!("space-{}", id.0)).unwrap();
        (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5)
    };
    // A swipe of so many points, or (above 0) so many frames into an arrow's slide.
    for dx in [-6.0_f32, -13.0, -15.0, -28.0, -47.0, -97.0, -160.0, -400.0, 1.0, 3.0, 5.0, 7.0, 10.0, 14.0] {
        let swiped = || {
            let mut rt = runtime_for(make_spaces_state(10, 252.0, "left"), (1280.0, 1024.0));
            let ids: Vec<SpaceId> = rt.state.b.spaces.iter().map(|s| s.id).collect();
            if dx > 0.0 {
                click_key(&mut rt, "spaces-next");
                for _ in 0..dx as usize {
                    rt.frame(1.0 / 60.0);
                }
                return (rt, ids);
            }
            let (x, y) = centre(&rt, ids[1]);
            rt.wheel_event(WheelEvent::new(dx, 0.0).at(x, y).precise(true).phase(GesturePhase::Began));
            rt.frame(1.0 / 60.0);
            (rt, ids)
        };
        for slot in 0..4 {
            let ctx = format!("swiped {dx}, dot {slot}");
            // Early in a slide the last dots are still on their way in.
            let (rt, _) = swiped();
            let strip = rect_of(&rt, "spaces-window").unwrap();
            let shown = |rt: &Runtime<State>, id| centre(rt, id).0 < strip[0] + strip[2] - 8.0;
            if !shown(&rt, visible_space_ids(&rt)[slot]) {
                continue;
            }
            // A click, as long as a hand takes over it.
            let (mut rt, _) = swiped();
            let id = visible_space_ids(&rt)[slot];
            let (x, y) = centre(&rt, id);
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            for _ in 0..6 {
                rt.frame(1.0 / 60.0);
            }
            rt.pointer_up(x, y);
            rt.frame(1.0 / 60.0);
            assert_eq!(rt.state.b.active_space, id, "{ctx}: a click");
            // A tab lifted right after the swipe, and dropped on a dot.
            let (mut rt, ids) = swiped();
            let tab = rt.state.b.current().tabs[0];
            lift_key(&mut rt, &format!("tab-{}", tab.0));
            let id = visible_space_ids(&rt)[slot];
            if id != ids[0] {
                let (x, y) = centre(&rt, id);
                rt.pointer_move(x, y);
                rt.frame(1.0 / 60.0);
                assert_eq!(rt.state.drag.unwrap().over, Some(Spot::Space(id)), "{ctx}: a drop's target");
                // Past the longest wait of a swipe whose end was never reported.
                for _ in 0..5 {
                    rt.frame(1.0);
                }
                assert_eq!(centre(&rt, id), (x, y), "{ctx}: the row stands still while a dot is aimed at");
                rt.pointer_up(x, y);
                rt.frame(1.0 / 60.0);
                assert_eq!(rt.state.b.tab(tab).unwrap().space, id, "{ctx}: a drop");
            }
            // A dot moved one place to the left.
            let (mut rt, ids) = swiped();
            let id = visible_space_ids(&rt)[slot];
            let at = ids.iter().position(|i| *i == id).unwrap();
            if slot > 0 {
                let (x, y) = centre(&rt, id);
                rt.pointer_move(x, y);
                rt.pointer_down(x, y);
                rt.frame(1.0 / 60.0);
                rt.pointer_move(x - DOT_SIZE, y);
                rt.frame(1.0 / 60.0);
                let r = rt.state.spaces_footer.reorder.expect("lifted");
                assert_eq!((r.id, r.target_index), (id, at - 1), "{ctx}: a dot dragged by one place");
                let lifted = centre(&rt, id).0;
                // The first place is as far left as a dot goes.
                if slot > 1 {
                    assert!((lifted - (x - DOT_SIZE)).abs() < 0.6, "{ctx}: the dot stays under the pointer: {lifted}, not {}", x - DOT_SIZE);
                }
                rt.pointer_up(x - DOT_SIZE, y);
                rt.frame(1.0 / 60.0);
                assert_eq!(rt.state.b.normal_space_order()[at - 1], id, "{ctx}: a reorder");
            }
        }
    }
}

/// Fingers landing on the row while it slides, after an arrow or as a swipe settles, catch it where it
/// is drawn.
#[test]
fn a_swipe_catches_a_sliding_row_where_it_is() {
    for settling in [false, true] {
        for frames in 0..16 {
            let mut rt = runtime_for(make_spaces_state(10, 252.0, "left"), (1280.0, 1024.0));
            let watched = format!("space-{}", rt.state.b.spaces[4].id.0);
            let strip = rect_of(&rt, "spaces-strip").unwrap();
            let (x, y) = (strip[0] + strip[2] * 0.5, strip[1] + strip[3] * 0.5);
            let swipe = |rt: &mut Runtime<State>, dx: f32, phase| {
                rt.wheel_event(WheelEvent::new(dx, 0.0).at(x, y).precise(true).phase(phase));
                rt.frame(1.0 / 60.0);
            };
            if settling {
                swipe(&mut rt, -42.0, GesturePhase::Began);
                swipe(&mut rt, 0.0, GesturePhase::Ended);
            } else {
                click_key(&mut rt, "spaces-next");
            }
            for _ in 0..frames {
                rt.frame(1.0 / 60.0);
            }
            let before = rect_of(&rt, &watched).unwrap()[0];
            swipe(&mut rt, 6.0, GesturePhase::Began);
            let after = rect_of(&rt, &watched).unwrap()[0];
            assert!((after - before - 6.0).abs() < 0.6, "settling {settling}, {frames} frames on, 6 points of finger: {before} to {after}");
        }
    }
}

/// While the dots don't all fit, a swipe anywhere on the foot of the sidebar slides them, and changes
/// no Space. Above the foot, and with every dot in view, it goes to the next Space as before.
#[test]
fn a_swipe_anywhere_on_the_foot_slides_the_dots() {
    let swipe = |spaces: usize, side: &str, at: &dyn Fn(&Runtime<State>) -> (f32, f32)| {
        let mut rt = runtime_for(make_spaces_state(spaces, 252.0, side), (1280.0, 1024.0));
        let (x, y) = at(&rt);
        for (dx, phase) in [(-60.0, GesturePhase::Began), (-120.0, GesturePhase::Moved), (0.0, GesturePhase::Ended)] {
            rt.wheel_event(WheelEvent::new(dx, 0.0).at(x, y).precise(true).phase(phase));
            rt.frame(1.0 / 60.0);
        }
        settle_long(&mut rt);
        let changed = rt.state.b.active_space != rt.state.b.spaces[0].id;
        (rt.state.spaces_footer.scroll.first, changed)
    };
    let middle = |rt: &Runtime<State>, key: &str| {
        let r = rect_of(rt, key).unwrap();
        (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5)
    };
    for side in ["left", "right"] {
        assert_eq!(swipe(10, side, &|rt| middle(rt, "spaces-strip")), (6, false), "{side}: on the dots");
        assert_eq!(swipe(10, side, &|rt| middle(rt, "settings-button")), (6, false), "{side}: on the buttons beside them");
        assert_eq!(swipe(10, side, &|rt| (middle(rt, "spaces-strip").0, 1022.0)), (6, false), "{side}: at the window's edge");
        assert_eq!(swipe(10, side, &|rt| (middle(rt, "spaces-strip").0, rect_of(rt, "spaces").unwrap()[1] - 3.0)), (6, false), "{side}: just above");
        assert_eq!(swipe(10, side, &|rt| (middle(rt, "spaces-strip").0, 700.0)), (0, true), "{side}: over the tabs");
        assert_eq!(swipe(4, side, &|rt| middle(rt, "spaces-strip")), (0, true), "{side}: with every dot in view");
    }
}

/// The keys walk every dot, those out of view too, and a mark on an arrow says which way the
/// current Space is.
#[test]
fn arrow_keys_walk_the_dots_and_an_arrow_points_to_the_current_space() {
    let mut rt = runtime_for(make_spaces_state(10, 252.0, "left"), (1280.0, 1024.0));
    let ids: Vec<SpaceId> = rt.state.b.spaces.iter().map(|s| s.id).collect();
    let dot = |i: usize| format!("space-{}", ids[i].0);
    let marked = |rt: &Runtime<State>| -> Vec<&str> {
        let els = rt.elements();
        ["spaces-prev", "spaces-next"].into_iter().filter(|b| els.iter().any(|e| !e.exiting && e.path.ends_with(&format!("{b}/here")))).collect()
    };
    assert!(marked(&rt).is_empty(), "in view, its ring says it");
    assert_eq!(info_of(&rt, "spaces-strip").unwrap().label.as_deref(), Some("Spaces, 4 of 10 shown"));
    let first = dot(0);
    rt.update(move |_, tx| tx.focus(first.clone(), true));
    rt.frame(1.0 / 60.0);
    for i in 1..10 {
        rt.key(KeyEvent { key: Key::Right, mods: Mods::default() });
        settle(&mut rt);
        assert_eq!(rt.presented_focus_key(), Some(dot(i).as_str()));
        assert!(visible_space_ids(&rt).contains(&ids[i]));
    }
    assert_eq!(rt.state.b.active_space, ids[0], "the keys only look around");
    assert_eq!(marked(&rt), ["spaces-prev"]);
    assert_eq!(info_of(&rt, "spaces-prev").unwrap().label.as_deref(), Some("Previous Spaces, the current one among them"));
    rt.key(KeyEvent { key: Key::Home, mods: Mods::default() });
    settle(&mut rt);
    assert_eq!((rt.presented_focus_key(), rt.state.spaces_footer.scroll.first), (Some(dot(0).as_str()), 0));
    rt.key(KeyEvent { key: Key::End, mods: Mods::default() });
    settle(&mut rt);
    rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    settle(&mut rt);
    assert_eq!(rt.state.b.active_space, ids[9], "Return goes there");
    // Swiped away, the dot with the keys hands them to the nearest one shown.
    let strip = rect_of(&rt, "spaces-strip").unwrap();
    let ev = WheelEvent::new(2.0 * DOT_SIZE, 0.0).at(strip[0] + 60.0, strip[1] + 14.0).precise(true).phase(GesturePhase::Began);
    rt.wheel_event(ev);
    settle(&mut rt);
    assert_eq!((rt.state.spaces_footer.scroll.first, rt.presented_focus_key()), (4, Some(dot(7).as_str())));
    rt.update(|s, _| assert!(spaces_footer::step_manual(s, 2)));
    settle(&mut rt);
    rt.update(|s, _| assert!(spaces_footer::step_manual(s, -6)));
    settle(&mut rt);
    assert_eq!(marked(&rt), ["spaces-next"]);
}

/// A dot sliding out of view is pressed like any other while it shows, and brought back.
#[test]
fn a_dot_on_its_way_out_can_still_be_pressed() {
    let mut rt = runtime_for(make_spaces_state(10, 252.0, "left"), (1280.0, 1024.0));
    let ids: Vec<SpaceId> = rt.state.b.spaces.iter().map(|s| s.id).collect();
    click_key(&mut rt, "spaces-next");
    for _ in 0..3 {
        rt.frame(1.0 / 60.0);
    }
    let (r, window) = (rect_of(&rt, &format!("space-{}", ids[3].0)).unwrap(), rect_of(&rt, "spaces-window").unwrap());
    assert!(r[0] > window[0] && !visible_space_ids(&rt).contains(&ids[3]), "leaving, and still whole in view");
    let (x, y) = (r[0] + 14.0, r[1] + 14.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    for _ in 0..6 {
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(x, y);
    settle_long(&mut rt);
    assert_eq!(rt.state.b.active_space, ids[3]);
    assert!(visible_space_ids(&rt).contains(&ids[3]));
}

/// A narrower sidebar holds fewer dots: the Space on screen is still one of them.
#[test]
fn the_active_dot_stays_in_view_when_the_sidebar_narrows() {
    let mut s = make_spaces_state(10, 252.0, "left");
    let last_in_view = s.b.spaces[3].id;
    s.b.switch_space(last_in_view).unwrap();
    spaces_footer::reveal_active(&mut s);
    let mut rt = runtime_for(s, (1280.0, 1024.0));
    assert_eq!(rt.state.spaces_footer.scroll.first, 0);
    for width in [208.0, 160.0, 252.0] {
        rt.update(|s, _| s.theme.layout.sidebar_width = width);
        settle(&mut rt);
        assert!(visible_space_ids(&rt).contains(&last_in_view), "sidebar {width}");
    }
}

/// ⌃⌘1 to ⌃⌘9 go to the Space at that place among the dots, also on a layout whose digits need
/// shift (AZERTY types & where US types 1). A number past the last dot does nothing.
#[test]
fn control_command_and_a_number_goes_to_that_space() {
    let mut rt = runtime_for(make_spaces_state(4, 252.0, "left"), (1280.0, 860.0));
    let order: Vec<SpaceId> = rt.state.b.spaces.iter().map(|s| s.id).collect();
    for (digit, want) in [('3', order[2]), ('4', order[3]), ('1', order[0]), ('1', order[0]), ('9', order[0])] {
        rt.key(KeyEvent { key: Key::Command(digit), mods: CTRL_CMD });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.b.active_space, want, "⌃⌘{digit}");
    }

    let press = |rt: &mut Runtime<State>, code, typed, mods| {
        let input = rune::PhysicalInput::Key { key: code, mods, pressed: true, repeat: false, text: None, consumed_mods: Mods::default() };
        rt.physical_key_input(input, KeyEvent { key: Key::Command(typed), mods }, Some(typed));
        rt.frame(1.0 / 60.0);
    };
    press(&mut rt, rune::PhysicalKeyCode::Digit2, 'é', CTRL_CMD);
    assert_eq!(rt.state.b.active_space, order[1], "AZERTY's 2 key");
    press(&mut rt, rune::PhysicalKeyCode::Digit4, '\'', CTRL_CMD);
    assert_eq!(rt.state.b.active_space, order[3], "AZERTY's 4 key types a character keys.toml can name");
    // What the key types has a command of its own: that one runs, not the digit's.
    let keys = "\"sidebar.toggle\" = \"ctrl+cmd+'\"\n";
    rt.update(|s, _| s.set_keymap(lointain_core::keys::Keymap::parse(keys, &[]).unwrap()));
    rt.update(|s, _| s.switch_space(order[0]));
    press(&mut rt, rune::PhysicalKeyCode::Digit4, '\'', CTRL_CMD);
    assert_eq!((rt.state.b.active_space, rt.state.sidebar), (order[0], false));
}
