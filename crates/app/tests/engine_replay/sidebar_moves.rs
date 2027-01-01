use lointain_engine::tab_page;
use super::*;

// ---- dragging tabs in the sidebar (drag.rs) ------------------------------------------------

/// The today list's tabs in the order the sidebar draws them, top to bottom.
fn drawn_order(rt: &Runtime<State>) -> Vec<u64> {
    let mut rows: Vec<(f32, u64)> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| Some((e.rect[1], e.key.as_deref()?.strip_prefix("tab-")?.parse().ok()?)))
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|r| r.1).collect()
}

/// Dragging the last row onto the top half of the first puts it first. Chromium hears only that
/// the page on screen gets the keys back (the press gave them to the browser window).
#[test]
fn dragging_a_tab_reorders_it() {
    let (mut rt, replay) = app_with(with(started(5, THIRD), &[Command::FocusPage(tab_page(5)), Command::FocusPage(tab_page(5))]), World::default(), three_tabs());
    settle(&mut rt);
    lift(&mut rt, "tab-5");
    let target = at(&rt, "tab-3", 0.5, 0.2);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(5), TabId(3), TabId(4)]);
    assert_eq!(drawn_order(&rt), vec![5, 3, 4]);
    assert_eq!(rt.state.b.current().active, Some(TabId(5)), "a reorder keeps the active tab");
    // And down again, onto the bottom half of the last row.
    lift(&mut rt, "tab-5");
    let target = at(&rt, "tab-4", 0.5, 0.8);
    drop_at(&mut rt, target);
    assert_eq!(drawn_order(&rt), vec![3, 4, 5]);
    played_to_the_end(&replay, "drag-reorder");
}

/// A press that wobbles a few points is a click: it selects the tab and moves nothing.
#[test]
fn a_wobble_is_still_a_click() {
    let steps = with(started(5, THIRD), &[Command::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }, Command::FocusPage(tab_page(3))]);
    let (mut rt, replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    let (x, y) = at(&rt, "tab-3", 0.5, 0.5);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x + 3.0, y + 2.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drag.is_none(), "under 6 points is no drag");
    rt.pointer_up(x + 3.0, y + 2.0);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(4), TabId(5)]);
    played_to_the_end(&replay, "drag-wobble");
}

/// With nothing pinned, a drag shows a place to pin; dropping there pins the tab.
#[test]
fn dragging_into_pins_pins_it() {
    let (mut rt, replay) = app_with(with(started(5, THIRD), &[Command::FocusPage(tab_page(5))]), World::default(), three_tabs());
    settle(&mut rt);
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("pin-zone")), "no pin zone until a drag");
    lift(&mut rt, "tab-4");
    assert!(texts_in(&rt, "pin-zone").is_empty(), "empty pin slot has no visible overlay text");
    assert!(
        rt.elements().iter().any(|e| e.key.as_deref() == Some("pin-zone") && e.label.as_deref() == Some("Drop here to pin")),
        "empty pin slot retains its accessible name"
    );
    let target = at(&rt, "pin-zone", 0.5, 0.5);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b.current().pinned, vec![TabId(4)]);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(5)]);
    assert!(rect_of(&rt, "pin-4")[2] > 0.0, "it shows as a tile");
    played_to_the_end(&replay, "drag-pin");
}

/// A pinned tile dragged onto a row leaves the pins and lands at that row's place.
#[test]
fn dragging_a_pin_out_unpins_it() {
    let pin_first = |s: &mut State| {
        three_tabs()(s);
        s.b.pin(TabId(3)).unwrap();
    };
    let (mut rt, replay) = app_with(with(started(5, THIRD), &[Command::FocusPage(tab_page(5))]), World::default(), pin_first);
    settle(&mut rt);
    lift(&mut rt, "pin-3");
    let target = at(&rt, "tab-5", 0.5, 0.2);
    drop_at(&mut rt, target);
    assert!(rt.state.b.current().pinned.is_empty());
    assert_eq!(drawn_order(&rt), vec![4, 3, 5]);
    played_to_the_end(&replay, "drag-unpin");
}

/// Pinned tiles reorder by their halves: the leading half of a tile drops before it.
#[test]
fn dragging_pins_reorders_them() {
    let pin_two = |s: &mut State| {
        three_tabs()(s);
        s.b.pin(TabId(3)).unwrap();
        s.b.pin(TabId(4)).unwrap();
    };
    let (mut rt, replay) = app_with(with(started(5, THIRD), &[Command::FocusPage(tab_page(5)), Command::FocusPage(tab_page(5))]), World::default(), pin_two);
    settle(&mut rt);
    lift(&mut rt, "pin-4");
    let target = at(&rt, "pin-3", 0.2, 0.5);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b.current().pinned, vec![TabId(4), TabId(3)]);
    // A tab from the list joins the pins between them.
    lift(&mut rt, "tab-5");
    let target = at(&rt, "pin-3", 0.2, 0.5);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b.current().pinned, vec![TabId(4), TabId(5), TabId(3)]);
    played_to_the_end(&replay, "drag-pins");
}

/// The page on screen dropped on Work's dot goes there: this space shows its neighbour (its page
/// is made and takes the keys), the tab is Work's selected one, and you stay where you were. Its
/// page lived in Personal's cookie jar, so it is let go (it opens in Work's when next shown), and
/// the note says so.
#[test]
fn dropping_on_a_space_moves_the_tab() {
    let steps = moved(started(5, THIRD), &[], 5, &[Command::CloseTab(tab_page(5)), Command::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 }, Command::FocusPage(tab_page(4))]);
    let (mut rt, replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    let home = rt.state.b.active_space;
    lift(&mut rt, "tab-5");
    // Over Work's horizontal dot (no expanding chips or visible labels; accessible name says where it goes).
    let (x, y) = at(&rt, "space-2", 0.5, 0.5);
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    settle_held(&mut rt);
    assert!(texts_in(&rt, "space-2").is_empty(), "space dot has no visible label during drag");
    assert!(
        rt.elements().iter().any(|e| e.key.as_deref() == Some("space-2") && e.label.as_deref() == Some("Move to Work")),
        "Work dot retains accessible name Move to Work"
    );
    drop_at(&mut rt, (x, y));
    let work = lointain_core::SpaceId(2);
    assert_eq!(rt.state.b.tab(TabId(5)).unwrap().space, work);
    assert_eq!(rt.state.b.space(work).unwrap().tabs, vec![TabId(5)]);
    assert_eq!(rt.state.b.space(work).unwrap().active, Some(TabId(5)));
    assert_eq!(rt.state.b.active_space, home, "a drop does not switch space");
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    assert_eq!(drawn_order(&rt), vec![3, 4]);
    assert!(texts_in(&rt, "notice").iter().any(|t| t == "Moved to Work \u{b7} reloaded with Work\u{2019}s logins"), "{:?}", texts_in(&rt, "notice"));
    played_to_the_end(&replay, "drag-space");
}

/// A tab dropped on its own space's dot, or on its own place, changes nothing.
#[test]
fn dropping_where_it_was_changes_nothing() {
    let (mut rt, replay) = app_with(started(5, THIRD), World::default(), three_tabs());
    settle(&mut rt);
    let before = rt.state.b.clone();
    lift(&mut rt, "tab-4");
    let target = at(&rt, "space-1", 0.5, 0.5);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b, before);
    lift(&mut rt, "tab-4");
    let target = at(&rt, "tab-4", 0.5, 0.8);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b, before);
    played_to_the_end(&replay, "drag-nowhere");
}

/// Escape while a tab is held puts it down where it was: nothing moves.
#[test]
fn escape_cancels_a_drag() {
    let (mut rt, replay) = app_with(started(5, THIRD), World::default(), three_tabs());
    settle(&mut rt);
    let before = rt.state.b.clone();
    lift(&mut rt, "tab-5");
    let (x, y) = at(&rt, "tab-3", 0.5, 0.2);
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drag.is_some_and(|d| d.over.is_some()), "over a slot");
    settle_held(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "the slot is marked on screen");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(rt.state.drag.is_none(), "Escape ends the drag");
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert_eq!(rt.state.b, before);
    played_to_the_end(&replay, "drag-escape");
}

/// From the bar, "Move tab to Work" does what dropping the tab on Work's dot does.
#[test]
fn moving_a_tab_to_a_space_from_the_bar() {
    let steps = moved(started(5, THIRD), &[Command::ClosePopover, Command::FocusPage(tab_page(5))], 5, &[
        Command::CloseTab(tab_page(5)),
        Command::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 },
        Command::FocusPage(tab_page(4)),
    ]);
    let (mut rt, replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    run_from_bar(&mut rt, "move tab to work");
    let work = lointain_core::SpaceId(2);
    assert_eq!(rt.state.b.space(work).unwrap().tabs, vec![TabId(5)]);
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    played_to_the_end(&replay, "bar-move");
}

/// Every point from the pins down through the list's rows says where a drop lands: no gap
/// between the pins, New tab, the divider and the rows drops nowhere or jumps to the end.
#[test]
fn no_dead_zone_between_the_pins_and_the_rows() {
    let pin_first = |s: &mut State| {
        three_tabs()(s);
        s.b.pin(TabId(3)).unwrap();
    };
    let (mut rt, replay) = app_with(started(5, THIRD), World::default(), pin_first);
    settle(&mut rt);
    lift(&mut rt, "tab-5");
    let top = rect_of(&rt, "pin-3");
    let last = rect_of(&rt, "tab-5");
    // Down the middle, and down the sidebar's left padding (between targets).
    for x in [top[0] + top[2] / 2.0, 4.0] {
        let mut y = top[1] + 2.0;
        let mut seen = vec![];
        while y < last[1] + last[3] - 2.0 {
            rt.pointer_move(x, y);
            rt.frame(1.0 / 60.0);
            let over = rt.state.drag.and_then(|d| d.over);
            assert!(over.is_some(), "a drop at x={x} y={y} would land nowhere");
            seen.push(over.unwrap());
            y += 1.0;
        }
        // Down the rows the slot only ever moves forward: it never falls back to the end and returns.
        let gaps: Vec<usize> = seen.iter().filter_map(|s| match s { lointain::drag::Spot::Gap { pinned: false, gap } => Some(*gap), _ => None }).collect();
        assert!(gaps.windows(2).all(|w| w[0] <= w[1]), "the slot jumps at x={x}: {gaps:?}");
    }
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    played_to_the_end(&replay, "drag-no-dead-zone");
}

/// Only the tab a drop just landed animates in: a space switch forgets it, so the rows the
/// switch brings in do not slide. (Rune's own removal fade of the old space's rows, about a
/// quarter second, predates drag and drop and is not this.) In Work the tab's page is made in
/// Work's own cookie jar.
#[test]
fn switching_space_forgets_the_landed_tab() {
    let steps = moved(started(5, THIRD), &[], 5, &[
        Command::CloseTab(tab_page(5)),
        Command::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 },
        Command::FocusPage(tab_page(4)),
        Command::CreateTab { tab: tab_page(5), url: format!("http://{THIRD}"), jar: 1 },
        Command::FocusPage(tab_page(5)),
    ]);
    let (mut rt, replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    lift(&mut rt, "tab-5");
    let target = at(&rt, "space-2", 0.5, 0.5);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.landed, Some(TabId(5)));
    click_key(&mut rt, "space-2");
    assert_eq!(rt.state.landed, None, "a space switch forgets the landed tab");
    played_to_the_end(&replay, "switch-forgets-landed");
}

/// A pinned tab dropped on another space stays pinned there, at the end of its pins.
#[test]
fn a_pin_moved_to_a_space_stays_pinned() {
    let pin_first = |s: &mut State| {
        three_tabs()(s);
        s.b.pin(TabId(3)).unwrap();
    };
    let (mut rt, replay) = app_with(with(started(5, THIRD), &[Command::FocusPage(tab_page(5))]), World::default(), pin_first);
    settle(&mut rt);
    lift(&mut rt, "pin-3");
    let target = at(&rt, "space-2", 0.5, 0.5);
    drop_at(&mut rt, target);
    let work = rt.state.b.space(lointain_core::SpaceId(2)).unwrap().clone();
    assert_eq!(work.pinned, vec![TabId(3)]);
    assert!(work.tabs.is_empty());
    played_to_the_end(&replay, "drag-pin-to-space");
}

/// Over the New tab row a drop goes to the top of today's tabs (that row's own slot) in a Space that
/// keeps something, and the
/// bar offers moving the tab only to the other spaces.
#[test]
fn new_tab_row_takes_the_top_slot_and_the_bar_skips_this_space() {
    let (mut rt, replay) = app_with(with(started(5, THIRD), &[Command::FocusPage(tab_page(5))]), World::default(), three_tabs());
    settle(&mut rt);
    let titles: Vec<String> = lointain::moves::commands(&rt.state).into_iter().map(|c| c.title).collect();
    assert_eq!(titles, vec!["Move tab to Work".to_string()]);
    let space = rt.state.b.active_space;
    rt.state.b.create_folder(space, "Later", lointain_core::Section::Kept, &[]).unwrap();
    settle(&mut rt);
    lift(&mut rt, "tab-5");
    let (x, y) = at(&rt, "new-tab", 0.5, 0.5);
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drag.and_then(|d| d.over), Some(lointain::drag::Spot::Gap { pinned: false, gap: 0 }));
    // In the gap below the row too, while the one above is the kept section's: each reached straight from the last row,
    // so no slot remembered from the row itself can stand in.
    let below = at(&rt, "tab-4", 0.5, 0.9);
    let half = rect_of(&rt, "new-tab")[3] / 2.0;
    for (dy, spot) in [(-(half + 5.0), lointain::drag::Spot::KeptGap(0)), (half + 5.0, lointain::drag::Spot::Gap { pinned: false, gap: 0 })] {
        rt.pointer_move(below.0, below.1);
        rt.frame(1.0 / 60.0);
        rt.pointer_move(x, y + dy);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.drag.and_then(|d| d.over), Some(spot), "at dy={dy}");
    }
    drop_at(&mut rt, (x, y));
    assert_eq!(rt.state.b.current().tabs, vec![TabId(5), TabId(3), TabId(4)]);
    played_to_the_end(&replay, "drag-new-tab-row");
}

/// Six tabs as tabs 3..=8, the last active, with the first `pins` of them pinned.
fn six_tabs(pins: usize) -> impl FnOnce(&mut State) {
    move |s: &mut State| {
        let space = s.b.active_space;
        for i in 0..6 {
            s.b.new_tab(space, &format!("http://127.0.0.1:47183/p{i}.html")).unwrap();
        }
        for i in 0..pins {
            s.b.pin(TabId(3 + i as u64)).unwrap();
        }
    }
}

/// With a full row of pins, holding a tab over them marks the slot without starting a new row:
/// nothing below the pins moves under the pointer.
#[test]
fn a_full_row_of_pins_does_not_push_the_list_down() {
    let (mut rt, replay) = app_with(started(8, "127.0.0.1:47183/p5.html"), World::default(), six_tabs(4));
    settle(&mut rt);
    let before = rect_of(&rt, "new-tab");
    lift(&mut rt, "tab-8");
    let (x, y) = at(&rt, "pin-3", 0.2, 0.5);
    rt.pointer_move(x, y);
    settle_held(&mut rt);
    assert_eq!(rt.state.drag.and_then(|d| d.over), Some(lointain::drag::Spot::Gap { pinned: true, gap: 0 }));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "the place is marked");
    assert_eq!(rect_of(&rt, "new-tab"), before, "the list stays where it was");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    played_to_the_end(&replay, "drag-full-pins");
}

/// A hand held still over the pins keeps its slot while the tiles slide apart to make room.
#[test]
fn a_still_hand_keeps_its_pin_slot() {
    let (mut rt, replay) = app_with(started(8, "127.0.0.1:47183/p5.html"), World::default(), six_tabs(3));
    settle(&mut rt);
    lift(&mut rt, "tab-8");
    let below = at(&rt, "new-tab", 0.5, 0.5);
    rt.pointer_move(below.0, below.1);
    rt.frame(1.0 / 60.0);
    let (x, y) = at(&rt, "pin-4", 0.4, 0.5);
    let mut seen = vec![];
    for i in 0..30 {
        rt.pointer_move(x + 0.25 * i as f32, y);
        rt.frame(1.0 / 60.0);
        seen.push(rt.state.drag.and_then(|d| d.over));
    }
    assert!(seen.windows(2).all(|w| w[0] == w[1]), "the slot moved under a still hand: {seen:?}");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    played_to_the_end(&replay, "drag-still-hand");
}

/// Letting go over the toolbar or the address is "never mind", even after passing over a slot.
#[test]
fn letting_go_on_the_toolbar_changes_nothing() {
    let (mut rt, replay) = app_with(started(5, THIRD), World::default(), three_tabs());
    settle(&mut rt);
    let before = rt.state.b.clone();
    lift(&mut rt, "tab-5");
    let over_top = at(&rt, "tab-3", 0.5, 0.2);
    rt.pointer_move(over_top.0, over_top.1);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drag.is_some_and(|d| d.over.is_some()));
    let address = at(&rt, "address", 0.5, 0.5);
    drop_at(&mut rt, address);
    assert_eq!(rt.state.b, before);
    // Over the address, then on into the sidebar's padding beside it: the slot passed earlier is
    // forgotten, so that is "never mind" too.
    lift(&mut rt, "tab-5");
    rt.pointer_move(over_top.0, over_top.1);
    rt.frame(1.0 / 60.0);
    let address = at(&rt, "address", 0.5, 0.5);
    rt.pointer_move(address.0, address.1);
    rt.frame(1.0 / 60.0);
    let padding = (4.0, rect_of(&rt, "address")[1] + rect_of(&rt, "address")[3] + 4.0);
    drop_at(&mut rt, padding);
    assert_eq!(rt.state.b, before);
    played_to_the_end(&replay, "drag-onto-toolbar");
}

/// A space switched by key while a tab is held, then a drop in that space's list: the tab lands
/// there and its page gets the keys. The page was in Personal's cookie jar, so it opens again in
/// Work's before it is shown.
#[test]
fn a_drop_after_switching_space_by_key_gives_the_page_the_keys() {
    let steps = moved(started(5, THIRD), &[Command::FocusUi], 5, &[
        Command::CloseTab(tab_page(5)),
        Command::CreateTab { tab: tab_page(5), url: format!("http://{THIRD}"), jar: 1 },
        Command::FocusPage(tab_page(5)),
    ]);
    let (mut rt, replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    lift(&mut rt, "tab-5");
    shortcut(&mut rt, &replay, "space.next");
    assert_eq!(rt.state.b.current().name, "Work");
    let target = at(&rt, "tab-list", 0.5, 0.3);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(5)]);
    assert_eq!(rt.state.b.current().active, Some(TabId(5)));
    played_to_the_end(&replay, "drag-switch-by-key");
}

/// The note after a move to another space undoes it: the tab goes back to its place and is the
/// page on screen again.
#[test]
fn a_move_to_a_space_can_be_undone_from_its_note() {
    // Back in Personal, its page is made again in Personal's jar.
    let steps = moved(started(5, THIRD), &[], 5, &[
        Command::CloseTab(tab_page(5)),
        Command::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 },
        Command::FocusPage(tab_page(4)),
        Command::CreateTab { tab: tab_page(5), url: format!("http://{THIRD}"), jar: 0 },
        Command::FocusPage(tab_page(5)),
    ]);
    let (mut rt, replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    let before = rt.state.b.current().tabs.clone();
    lift(&mut rt, "tab-5");
    let target = at(&rt, "space-2", 0.5, 0.5);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b.tab(TabId(5)).unwrap().space, lointain_core::SpaceId(2));
    click_label(&mut rt, "Undo the move");
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs, before);
    assert_eq!(rt.state.b.current().active, Some(TabId(5)));
    assert!(rt.state.undo.is_none());
    played_to_the_end(&replay, "drag-undo");
}

/// Unpinning into an empty list marks the slot with a line, though there is no row to draw it on.
#[test]
fn an_empty_list_still_shows_where_a_tab_lands() {
    let all_pinned = |s: &mut State| {
        three_tabs()(s);
        for t in [3, 4, 5] {
            s.b.pin(TabId(t)).unwrap();
        }
    };
    let (mut rt, replay) = app_with(with(started(5, THIRD), &[Command::FocusPage(tab_page(5))]), World::default(), all_pinned);
    settle(&mut rt);
    lift(&mut rt, "pin-4");
    let (x, y) = at(&rt, "tab-list", 0.5, 0.1);
    rt.pointer_move(x, y);
    settle_held(&mut rt);
    assert_eq!(rt.state.drag.and_then(|d| d.over), Some(lointain::drag::Spot::Gap { pinned: false, gap: 0 }));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "the slot is marked");
    drop_at(&mut rt, (x, y));
    assert_eq!(rt.state.b.current().tabs, vec![TabId(4)]);
    played_to_the_end(&replay, "drag-empty-list");
}

/// The lifted card stays inside the window on the left, crosses the sidebar's right edge when
/// pulled toward the page, and hands off to the page's drop preview once over the page.
#[test]
fn the_lifted_card_leaves_the_sidebar_and_hands_off_to_drop_preview() {
    let pin_middle = |s: &mut State| {
        three_tabs()(s);
        s.b.pin(TabId(4)).unwrap();
    };
    let (mut rt, replay) = app_with(started(5, THIRD), World::default(), pin_middle);
    settle(&mut rt);
    lift(&mut rt, "tab-3");
    let side = rect_of(&rt, "sidebar");
    // Left edge of the window: card never goes off-screen left.
    rt.pointer_move(4.0, 300.0);
    settle_held(&mut rt);
    let card = rect_of(&rt, "lifted");
    assert!(card[0] >= 0.0, "the card stays inside the window on the left: {card:?}");
    // Pulled toward the right edge of the sidebar: the card crosses out of the sidebar.
    rt.pointer_move(240.0, 300.0);
    settle_held(&mut rt);
    let card = rect_of(&rt, "lifted");
    assert!(card[0] + card[2] > side[0] + side[2], "the card crosses out of the sidebar {side:?}: {card:?}");
    // Over the page: lifted hands off to the directional drop preview.
    rt.pointer_move(600.0, 400.0);
    settle_held(&mut rt);
    assert!(rt.state.drop_preview.is_some());
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("lifted") && !e.exiting));
    // Back over a space chip: lifted returns inside the sidebar.
    rt.pointer_move(59.0, 834.0);
    settle_held(&mut rt);
    let card = rect_of(&rt, "lifted");
    assert!(card[0] >= side[0] && card[0] + card[2] <= side[0] + side[2], "over space chip stays in sidebar: {card:?}");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(rt.state.drop_preview.is_none());
    // A pinned tile also crosses out of the sidebar and hands off to the drop preview.
    lift(&mut rt, "pin-4");
    rt.pointer_move(250.0, 400.0);
    settle_held(&mut rt);
    let card = rect_of(&rt, "lifted");
    assert!(card[0] + card[2] > side[0] + side[2], "the pin's card crosses out of the sidebar: {card:?}");
    rt.pointer_move(700.0, 300.0);
    settle_held(&mut rt);
    assert!(rt.state.drop_preview.is_some());
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(rt.state.drop_preview.is_none());
    played_to_the_end(&replay, "drag-card-in-sidebar");
}

/// The only tab of a space moved to another: no page is left here, so the browser takes the keys.
#[test]
fn moving_the_last_tab_away_gives_the_browser_the_keys() {
    let steps = moved(started(3, HOME), &[], 3, &[Command::CloseTab(tab_page(3)), Command::FocusUi]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME]));
    settle(&mut rt);
    lift(&mut rt, "tab-3");
    let target = at(&rt, "space-2", 0.5, 0.5);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b.current().active, None);
    assert_eq!(rt.state.b.space(lointain_core::SpaceId(2)).unwrap().tabs, vec![TabId(3)]);
    played_to_the_end(&replay, "drag-last-tab-away");
}

/// The lifted card is under the hand, held where the hand took it (the row's middle, as `lift`
/// presses there), one frame after each move: no offset, no lag.
#[test]
fn the_lifted_card_keeps_up_with_the_hand() {
    let (mut rt, replay) = app_with(started(5, THIRD), World::default(), three_tabs());
    settle(&mut rt);
    lift(&mut rt, "tab-3");
    for y in [600.0, 300.0, 700.0] {
        rt.pointer_move(120.0, y);
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        let card = rect_of(&rt, "lifted");
        let middle = card[1] + card[3] / 2.0;
        assert!((middle - y).abs() < 1.0, "the card's middle is at {middle}, the hand at {y}");
        assert!(card[0] <= 120.0 && 120.0 <= card[0] + card[2], "the hand at x=120 is off the card {card:?}");
    }
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    played_to_the_end(&replay, "drag-card-keeps-up");
}

/// Space dots keep their exact normal resting positions after a drop on a space (no chips), so
/// pressing the dot immediately follows the tab there. Undo from there puts it back, and the space
/// it leaves, now empty, gives the browser the keys.
#[test]
fn follow_the_tab_then_undo_from_its_new_space() {
    // Its page opens in Work's jar there, and is let go again when the undo takes it home.
    let steps = moved(started(5, THIRD), &[], 5, &[
        Command::CloseTab(tab_page(5)),
        Command::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 },
        Command::FocusPage(tab_page(4)),
        Command::CreateTab { tab: tab_page(5), url: format!("http://{THIRD}"), jar: 1 },
        Command::FocusPage(tab_page(5)),
        Command::FocusUi,
        Command::CloseTab(tab_page(5)),
    ]);
    let (mut rt, replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    let work_rest = rect_of(&rt, "space-2");
    lift(&mut rt, "tab-5");
    let target = at(&rt, "space-2", 0.5, 0.5);
    drop_at(&mut rt, target);
    assert!(texts_in(&rt, "space-2").is_empty(), "space dots stay icon-only after drop");
    assert_eq!(rect_of(&rt, "space-2"), work_rest, "Work dot stays at its exact resting position");
    click_key(&mut rt, "space-2");
    assert_eq!(rt.state.b.current().name, "Work");
    assert_eq!(rt.state.b.current().active, Some(TabId(5)));
    click_label(&mut rt, "Undo the move");
    settle(&mut rt);
    assert_eq!(rt.state.b.space(lointain_core::SpaceId(1)).unwrap().tabs, vec![TabId(3), TabId(4), TabId(5)]);
    assert_eq!(rt.state.b.current().active, None);
    played_to_the_end(&replay, "drag-follow-undo");
}

/// Undo after the tab's old list got shorter puts it at the end there, and the note goes.
#[test]
fn undo_after_the_old_list_shrank_puts_it_at_the_end() {
    let (mut rt, _replay) = app_with(started(5, THIRD), World::default(), three_tabs());
    settle(&mut rt);
    let home = rt.state.b.active_space;
    rt.state.drop_tab(TabId(5), lointain::drag::Spot::Space(lointain_core::SpaceId(2)));
    rt.state.b.close_tab(TabId(4)).unwrap();
    rt.state.undo_move();
    assert_eq!(rt.state.b.space(home).unwrap().tabs, vec![TabId(3), TabId(5)]);
    assert!(rt.state.toast.is_empty());
    assert!(rt.state.undo.is_none());
}

/// In a long list scrolled down, a drop lands where its line shows.
#[test]
fn a_drop_in_a_scrolled_list_lands_where_shown() {
    let urls: Vec<String> = (0..40).map(|i| format!("127.0.0.1:47183/t{i}.html")).collect();
    let refs: Vec<&str> = urls.iter().map(|s| s.as_str()).collect();
    let (mut rt, replay) = app_with(with(started(42, &urls[39]), &[Command::FocusPage(tab_page(42))]), World::default(), session(&refs));
    settle(&mut rt);
    let list = rect_of(&rt, "sidebar-scroll");
    for _ in 0..10 {
        rt.pointer_move(list[0] + 50.0, list[1] + 100.0);
        rt.wheel(list[0] + 50.0, list[1] + 100.0, -120.0);
        rt.frame(1.0 / 60.0);
    }
    settle(&mut rt);
    let visible = |rt: &Runtime<State>, id: u64| {
        let r = rect_of(rt, &format!("tab-{id}"));
        r[1] > list[1] + 20.0 && r[1] + r[3] < list[1] + list[3] - 20.0
    };
    let (from, onto) = ((3..=42).rev().find(|&i| visible(&rt, i)).unwrap(), (3..=42).find(|&i| visible(&rt, i)).unwrap() + 2);
    assert!(from > 20, "the list scrolled (lowest visible tab {from})");
    lift(&mut rt, &format!("tab-{from}"));
    let target = at(&rt, &format!("tab-{onto}"), 0.5, 0.2);
    drop_at(&mut rt, target);
    let tabs = &rt.state.b.current().tabs;
    let i = tabs.iter().position(|t| *t == TabId(from)).unwrap();
    assert_eq!(tabs[i + 1], TabId(onto), "dropped above tab {onto}: {tabs:?}");
    played_to_the_end(&replay, "drag-scrolled");
}

/// Hovering the bottom half of a split row draws the insert line between the split row and the
/// Dragging a tab past a split row opens a slot cleanly after BOTH split tabs (never between
/// them), and dragging onto the split row itself opens the slot before both split tabs.
#[test]
fn dragging_past_a_split_row_shows_insert_line_and_lands_after_both_tabs() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(6, THIRD), world, |s| {
        session(&[HOME, NEXT, THIRD, HOME])(s);
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
        s.b.select_tab(TabId(6)).unwrap();
    });
    settle(&mut rt);
    // Dragging tab-6 onto tab-5 (the row right after split-3-4) lands after both split tabs.
    lift(&mut rt, "tab-6");
    let target = at(&rt, "tab-5", 0.5, 0.5);
    rt.pointer_move(target.0, target.1);
    settle_held(&mut rt);
    assert!(
        rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting),
        "dragging onto the row after a split must draw an open slot"
    );
    rt.pointer_up(target.0, target.1);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(4), TabId(6), TabId(5)], "landed cleanly after both split tabs");

    // Dragging tab-6 onto split-3-4 itself opens the slot at index 0 and lands before both tabs.
    lift(&mut rt, "tab-6");
    let target = at(&rt, "split-3-4", 0.5, 0.5);
    rt.pointer_move(target.0, target.1);
    settle_held(&mut rt);
    assert!(
        rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting),
        "dragging onto a split row must open the slot before it"
    );
    rt.pointer_up(target.0, target.1);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(6), TabId(3), TabId(4), TabId(5)], "landed cleanly before both split tabs");
}

/// When a non-adjacent split hides the last entry of `sp.tabs`, hovering the bottom half of the
/// last visible row still draws the bottom insert line and drops at the end of the list.
#[test]
fn dragging_to_bottom_of_list_with_non_adjacent_split_shows_insert_line() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(6, THIRD), world, |s| {
        session(&[HOME, NEXT, THIRD, HOME])(s);
        s.b.pin(TabId(6)).unwrap();
        // Split tabs 3 and 5 (indices 0 and 2), so tab 4 (index 1) is the last visible row.
        s.b.split(TabId(3), TabId(5), lointain_core::Side::Right).unwrap();
        s.b.select_tab(TabId(6)).unwrap();
    });
    settle(&mut rt);
    lift(&mut rt, "pin-6");
    let target = at(&rt, "tab-4", 0.5, 0.85);
    rt.pointer_move(target.0, target.1);
    settle_held(&mut rt);
    assert!(
        rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting),
        "bottom half of last visible row must draw bottom insert line even when raw last tab is hidden in a split"
    );
    rt.pointer_up(target.0, target.1);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs.last(), Some(&TabId(6)));
}

/// With a split pair among the pins, releasing one of the pair's tabs back onto its own `pin_pair`
/// cell keeps the split intact, and dragging another pin onto the pair's left half reorders it to 0.
#[test]
fn pinned_split_pair_maps_pin_slots_and_refuses_self_drop() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world, |s| {
        session(&[HOME, NEXT, THIRD, HOME])(s);
        s.b.pin(TabId(3)).unwrap();
        s.b.pin(TabId(4)).unwrap();
        s.b.pin(TabId(5)).unwrap();
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
    });
    settle(&mut rt);
    // 1. Wobbling/dragging pin-3 inside its own pin_pair cell and releasing must keep the split.
    let pair_rect = rect_of(&rt, "split-3-4");
    let (x0, y0) = (pair_rect[0] + 14.0, pair_rect[1] + pair_rect[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    rt.pointer_move(x0 + 10.0, y0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drag.is_some());
    rt.pointer_up(x0 + 10.0, y0);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_some(), "self-drop on pin_pair keeps the split");

    // 2. Dragging pin-5 (2nd visual cell, raw index 2) onto the left half of split-3-4 moves it to 0.
    lift(&mut rt, "pin-5");
    let target = (pair_rect[0] + 10.0, pair_rect[1] + pair_rect[3] / 2.0);
    rt.pointer_move(target.0, target.1);
    settle_held(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "pin slot shown");
    rt.pointer_up(target.0, target.1);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().pinned, vec![TabId(5), TabId(3), TabId(4)]);
}

/// The right edge of a tab row (x=240, inside the 10..242 row) and the rightmost edge of a space
/// chip both accept drops with no dead zone.
#[test]
fn right_edge_of_tab_row_and_space_chip_accepts_drops_with_no_dead_zone() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world.clone(), three_tabs());
    settle(&mut rt);
    let first = rect_of(&rt, "tab-3");
    lift(&mut rt, "tab-5");
    rt.pointer_move(240.0, first[1] + 6.0);
    settle_held(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "right edge of tab row still shows reorder slot");
    rt.pointer_up(240.0, first[1] + 6.0);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs[0], TabId(5));

    // Drop on the far right of the Work space chip.
    lift(&mut rt, "tab-4");
    let chip = rect_of(&rt, "space-2");
    let (cx, cy) = (chip[0] + chip[2] - 2.0, chip[1] + chip[3] / 2.0);
    drop_at(&mut rt, (cx, cy));
    assert_eq!(rt.state.b.tab(TabId(4)).unwrap().space, lointain_core::SpaceId(2), "space chip right edge accepts drop");
}

/// Dragging the active tab (which shows the 256pt "Already on screen" pill) to the far right or
/// bottom of the window keeps the lifted card wholly inside the window bounds.
#[test]
fn lifted_card_stays_inside_window_bounds_at_right_and_bottom_edges() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world.clone(), three_tabs());
    settle(&mut rt);
    lift(&mut rt, "tab-5");
    rt.pointer_move(1310.0, 850.0);
    settle_held(&mut rt);
    let lifted = rect_of(&rt, "lifted");
    assert!(lifted[0] + lifted[2] <= 1320.0, "lifted card right edge {} must fit inside 1320pt window", lifted[0] + lifted[2]);
    assert!(lifted[1] + lifted[3] <= 860.0, "lifted card bottom edge {} must fit inside 860pt window", lifted[1] + lifted[3]);
    rt.pointer_up(1310.0, 850.0);
    settle(&mut rt);
}

/// Mid-drag interruptions (closing the dragged tab, opening the bar, hiding the sidebar) clear
/// drag state and restore `PagesIgnoreMouse(false)`; switching to Private while holding a normal
/// tab previews and drops nothing there.
#[test]
fn mid_drag_interruptions_clean_up_drag_and_mouse_ignore() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(started(5, THIRD), world, three_tabs());
    settle(&mut rt);

    // 1. Opening the command bar mid-drag cancels the drag and restores mouse events.
    lift(&mut rt, "tab-4");
    assert!(rt.state.drag.is_some());
    key(&mut rt, Key::Command('t'), true);
    settle(&mut rt);
    assert!(rt.state.drag.is_none(), "opening bar cancels drag");
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
        "opening bar restores page mouse events"
    );
    rt.pointer_up(100.0, 100.0);
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);

    // 2. Hiding the sidebar mid-drag cancels the drag and restores mouse events.
    lift(&mut rt, "tab-4");
    key(&mut rt, Key::Command('s'), true);
    settle(&mut rt);
    assert!(rt.state.drag.is_none(), "hiding sidebar cancels drag");
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
    );
    rt.pointer_up(100.0, 100.0);
    key(&mut rt, Key::Command('s'), true);
    settle(&mut rt);

    // 3. Closing the dragged tab from Chromium mid-drag cancels the drag cleanly.
    rt.update(|s, _| {
        s.pages.attach_live(TabId(4), s.b.tab_jar(TabId(4)));
    });
    lift(&mut rt, "tab-4");
    replay.borrow_mut().deliver(Event::Closed(tab_page(4)));
    settle(&mut rt);
    assert!(rt.state.drag.is_none(), "closing dragged tab cancels drag");
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
    );
    rt.pointer_up(100.0, 100.0);
    settle(&mut rt);

    // 4. Switching to Private while holding a normal tab draws no insert line and drops nothing.
    lift(&mut rt, "tab-3");
    private_key(&mut rt);
    assert!(rt.state.b.in_private());
    let target = at(&rt, "tab-list", 0.5, 0.3);
    rt.pointer_move(target.0, target.1);
    settle_held(&mut rt);
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "normal tab shows no drop slot in private space");
    rt.pointer_up(target.0, target.1);
    settle(&mut rt);
    assert!(rt.state.b.current().tabs.is_empty(), "normal tab never drops into private space");
}

/// Dropping a dragged tab over the address strip is a safe no-op (never falls through to
/// `drag::fallback` and silently reorders), and dragging inside Private browsing never shows
/// normal spaces as drop chips.
#[test]
fn non_drop_strips_are_nowhere_and_private_hides_normal_space_chips() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world, |s| {
        session(&[HOME, NEXT, THIRD, HOME])(s);
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
    });
    settle(&mut rt);
    let before = rt.state.b.current().tabs.clone();
    lift(&mut rt, "tab-6");
    // Hover over a real slot first so `d.last` is populated, then move onto the address and drop.
    let real = at(&rt, "tab-5", 0.5, 0.2);
    rt.pointer_move(real.0, real.1);
    settle_held(&mut rt);
    assert!(rt.state.drag.unwrap().last.is_some());
    let ctrl = at(&rt, "address", 0.5, 0.5);
    drop_at(&mut rt, ctrl);
    assert_eq!(rt.state.b.current().tabs, before, "dropping on the address never silently reorders");

    // In Private browsing, dragging a private tab must not show normal spaces (Personal, Work) as drop chips.
    private_key(&mut rt);
    open_from_bar(&mut rt, HOME);
    open_from_bar(&mut rt, NEXT);
    let priv_tab = rt.state.b.current().tabs[0];
    lift(&mut rt, &format!("tab-{}", priv_tab.0));
    settle_held(&mut rt);
    let space_texts = texts_in(&rt, "spaces");
    assert!(!space_texts.iter().any(|t| t == "Personal" || t == "Work"), "private drag hides normal space chips: {space_texts:?}");
    rt.pointer_up(100.0, 100.0);
    settle(&mut rt);
}

/// Cancelling a drag by hiding the sidebar (`⌘S`) prevents the page card from previewing or
/// creating a split when the pointer later moves over the page and releases.
#[test]
fn cancelling_drag_with_sidebar_hide_never_splits_page_on_release() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world.clone(), three_tabs());
    settle(&mut rt);
    let card = rt.state.slot.unwrap();
    lift(&mut rt, "tab-4");
    key(&mut rt, Key::Command('s'), true);
    settle(&mut rt);
    assert!(rt.state.drag.is_none());
    let (px, py) = (card[0] + card[2] * 0.8, card[1] + card[3] / 2.0);
    rt.pointer_move(px, py);
    settle_held(&mut rt);
    assert!(rt.state.drop_preview.is_none(), "cancelled drag must not preview a split on the page card");
    rt.pointer_up(px, py);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_none(), "cancelled drag must not split the page on release");
}

/// Scrolling a long tab list with the wheel while holding a tab updates `drag.over` (and the
/// insert line) in lockstep with the scrolled rows so preview always matches drop.
#[test]
fn scrolling_list_while_holding_a_tab_updates_preview_to_match_drop() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(42, HOME), world, |s| {
        let urls: Vec<&str> = (0..40).map(|_| HOME).collect();
        session(&urls)(s);
    });
    settle(&mut rt);
    // Scroll down to the bottom of the 40-tab list and lift the last tab.
    let list_mid = at(&rt, "sidebar-scroll", 0.5, 0.5);
    for _ in 0..10 {
        rt.pointer_move(list_mid.0, list_mid.1);
        rt.wheel(list_mid.0, list_mid.1, -120.0);
        rt.frame(1.0 / 60.0);
    }
    settle(&mut rt);
    let last = *rt.state.b.current().tabs.last().unwrap();
    lift(&mut rt, &format!("tab-{}", last.0));
    let hold_at = at(&rt, "sidebar-scroll", 0.5, 0.45);
    rt.pointer_move(hold_at.0, hold_at.1);
    settle_held(&mut rt);
    let before_spot = rt.state.drag.unwrap().over;
    // Wheel-scroll upward by 60pt without moving the pointer.
    rt.wheel(hold_at.0, hold_at.1, 60.0);
    settle_held(&mut rt);
    let after_spot = rt.state.drag.unwrap().over;
    assert_ne!(after_spot, before_spot, "scrolling while holding a tab must update the previewed gap");
    let expected_gap = match after_spot {
        Some(lointain::drag::Spot::Gap { pinned: false, gap }) => gap,
        other => panic!("expected a list gap after scroll, got {other:?}"),
    };
    let expected_idx = lointain::drag::place_index(&rt.state.b.current().tabs, last, expected_gap, false).unwrap();
    rt.pointer_up(hold_at.0, hold_at.1);
    settle(&mut rt);
    let actual_idx = rt.state.b.current().tabs.iter().position(|t| *t == last).unwrap();
    assert_eq!(actual_idx, expected_idx, "dropped tab must land at the exact gap shown after scrolling");
}

/// Pressing Escape while dragging the split divider restores the original split share and
/// re-enables page mouse events.
#[test]
fn escape_while_dragging_divider_restores_original_share() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(
        vec![
            Step::Got(Event::Ready),
            Step::Sent(Command::SetColorScheme(None)),
            Step::Sent(Command::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 }),
            Step::Sent(Command::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }),
        ],
        world,
        |s| {
            two_restored(s);
            s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
        },
    );
    settle(&mut rt);
    let orig = rt.state.b.active_split().unwrap().share;
    let div = at(&rt, lointain::split::DIVIDER, 0.5, 0.5);
    rt.pointer_move(div.0, div.1);
    rt.pointer_down(div.0, div.1);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(div.0 - 180.0, div.1);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.divider_held);
    assert_ne!(rt.state.b.active_split().unwrap().share, orig, "divider moved the split");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(!rt.state.divider_held, "Escape ends divider drag");
    assert_eq!(rt.state.b.active_split().unwrap().share, orig, "Escape restores original share");
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
    );
}

/// Switching spaces or ending a split while the split divider is held clears `divider_held` and
/// restores `PagesIgnoreMouse(false)`.
#[test]
fn divider_held_during_space_switch_or_end_split_restores_mouse_ignore() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(
        vec![
            Step::Got(Event::Ready),
            Step::Sent(Command::SetColorScheme(None)),
            Step::Sent(Command::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 }),
            Step::Sent(Command::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }),
        ],
        world,
        |s| {
            two_restored(s);
            s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
        },
    );
    settle(&mut rt);

    // 1. Switch space while holding divider.
    let div = at(&rt, lointain::split::DIVIDER, 0.5, 0.5);
    rt.pointer_move(div.0, div.1);
    rt.pointer_down(div.0, div.1);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.divider_held);
    shortcut(&mut rt, &replay, "space.next");
    assert!(!rt.state.divider_held, "space switch clears divider_held");
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
    );
    rt.pointer_up(div.0, div.1);
    shortcut(&mut rt, &replay, "space.prev");
    settle(&mut rt);

    // 2. End split while holding divider.
    let div = at(&rt, lointain::split::DIVIDER, 0.5, 0.5);
    rt.pointer_move(div.0, div.1);
    rt.pointer_down(div.0, div.1);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.divider_held);
    shortcut(&mut rt, &replay, "split.end");
    assert!(!rt.state.divider_held, "end_split clears divider_held");
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
    );
    rt.pointer_up(div.0, div.1);
    settle(&mut rt);
}

/// Nudging a tab up one row to open a slot and then moving slightly back down while still inside
/// the open slot's drawn rect keeps the slot open (no premature snap-back hiding the neighbour).
#[test]
fn nudging_tab_up_one_row_and_back_keeps_open_slot() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world.clone(), three_tabs());
    settle(&mut rt);
    // Lift the last tab (tab-5) and drag up into tab-4's top half to open slot at index 1.
    let row4 = rect_of(&rt, "tab-4");
    lift(&mut rt, "tab-5");
    let up_y = row4[1] + 6.0;
    rt.pointer_move(120.0, up_y);
    settle_held(&mut rt);
    let slot = rect_of(&rt, "slot");
    assert_eq!(rt.state.drag.unwrap().over, Some(lointain::drag::Spot::Gap { pinned: false, gap: 1 }));
    // Now nudge back down 10pt — still inside the open slot's drawn rect: slot MUST stay open.
    let back_y = (up_y + 10.0).min(slot[1] + slot[3] - 4.0);
    rt.pointer_move(120.0, back_y);
    settle_held(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "slot must stay open while pointer is inside its drawn rect");
    assert_eq!(rt.state.drag.unwrap().over, Some(lointain::drag::Spot::Gap { pinned: false, gap: 1 }));
    let moved_row4 = rect_of(&rt, "tab-4");
    assert!(moved_row4[1] >= slot[1] + slot[3] - 1.0, "neighbour row stays cleanly below the open slot");
    rt.pointer_up(120.0, back_y);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(5), TabId(4)]);
}

/// Dragging a tab down, up, or up over a split row in 3pt steps always opens the slot the instant
/// the hand enters a neighbour: the lifted card never hides a neighbouring row's title, the card
/// matches the slot's width, and opening a slot at row 0 leaves no extra top-padding gap.
#[test]
fn dragging_in_small_steps_never_hides_a_neighbour_row() {
    let check_step = |rt: &Runtime<State>, y: f32, dragged_key: &str, neighbour_keys: &[&str], label: &str| -> bool {
        let card = rect_of(rt, "lifted");
        let card_top = card[1];
        let card_bot = card[1] + card[3];
        assert_eq!(card[2], lointain::view::LIFTED_SIZE, "{label} y={y}: floating favicon width must be 30pt");
        assert_eq!(card[3], lointain::view::LIFTED_SIZE, "{label} y={y}: floating favicon height must be 30pt");
        assert!(texts_in(rt, "lifted").is_empty(), "{label} y={y}: floating favicon must have no visible overlay text");
        let mut saw_slot = false;
        if let Some(slot_el) = rt.elements().iter().find(|e| e.key.as_deref() == Some("slot") && !e.exiting) {
            saw_slot = true;
            let slot = slot_el.rect;
            assert!(
                card[0] >= slot[0] + 6.5,
                "{label} y={y}: floating favicon left {} must clear the 6pt leading dot at {}",
                card[0],
                slot[0]
            );
            let row_slot = rect_of(rt, "row-slot");
            assert!(
                y >= row_slot[1] - 1.0 && y <= row_slot[1] + row_slot[3] + 1.0,
                "{label} y={y}: pointer must stay inside open row-slot {row_slot:?}"
            );
        }
        for &nk in neighbour_keys {
            assert_ne!(nk, dragged_key);
            let r = rect_of(rt, nk);
            let mid = r[1] + r[3] / 2.0;
            assert!(
                mid < card_top || mid > card_bot,
                "{label} y={y}: lifted card [{card_top:.1}..{card_bot:.1}] covers {nk}'s midpoint {mid:.1} (rect {r:?})"
            );
        }
        saw_slot
    };

    // 1. Drag DOWN in 3pt steps across 3 tabs.
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world.clone(), three_tabs());
    settle(&mut rt);
    let r3 = rect_of(&rt, "tab-3");
    let r5 = rect_of(&rt, "tab-5");
    lift(&mut rt, "tab-3");
    let mut y = r3[1] + r3[3] / 2.0;
    let end_y = r5[1] + r5[3] / 2.0;
    let mut down_slots = 0usize;
    while y <= end_y {
        rt.pointer_move(120.0, y);
        settle_held(&mut rt);
        if check_step(&rt, y, "tab-3", &["tab-4", "tab-5"], "drag-down") {
            down_slots += 1;
        }
        y += 3.0;
    }
    assert!(down_slots > 0, "drag-down must have opened and checked slot placement");
    rt.pointer_up(120.0, end_y);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(4), TabId(5), TabId(3)]);

    // 2. Drag UP in 3pt steps across 3 tabs (including top slot padding check).
    let r4 = rect_of(&rt, "tab-4");
    let r3_now = rect_of(&rt, "tab-3");
    lift(&mut rt, "tab-3");
    let mut y = r3_now[1] + r3_now[3] / 2.0;
    let top_y = r4[1] + r4[3] / 2.0;
    let mut up_slots = 0usize;
    while y >= top_y {
        rt.pointer_move(120.0, y);
        settle_held(&mut rt);
        if check_step(&rt, y, "tab-3", &["tab-4", "tab-5"], "drag-up") {
            up_slots += 1;
        }
        y -= 3.0;
    }
    assert!(up_slots > 0, "drag-up must have opened and checked slot placement");
    // At visual index 0, the gap between `slot` bottom and `tab-4` top is normal 2pt (not 7pt).
    let slot_top = rect_of(&rt, "slot");
    let moved_r4 = rect_of(&rt, "tab-4");
    let gap = moved_r4[1] - (slot_top[1] + slot_top[3]);
    assert!(gap <= 3.0, "slot at index 0 must not leave an extra 5pt gap before row 1 (got {gap:.1})");
    rt.pointer_up(120.0, top_y);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(4), TabId(5)]);

    // 3. Drag UP over a split row in 3pt steps.
    let (mut rt, _replay) = app_with(started(6, THIRD), world.clone(), |s| {
        session(&[HOME, NEXT, THIRD, HOME])(s);
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
        s.b.select_tab(TabId(6)).unwrap();
    });
    settle(&mut rt);
    let r_split = rect_of(&rt, "split-3-4");
    let r6 = rect_of(&rt, "tab-6");
    lift(&mut rt, "tab-6");
    let mut y = r6[1] + r6[3] / 2.0;
    let top_y = r_split[1] + r_split[3] / 2.0;
    while y >= top_y {
        rt.pointer_move(120.0, y);
        settle_held(&mut rt);
        check_step(&rt, y, "tab-6", &["split-3-4", "tab-5"], "drag-up-split");
        y -= 3.0;
    }
    rt.pointer_up(120.0, top_y);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(6), TabId(3), TabId(4), TabId(5)]);

    // 4. Dragging the right-hand tab of a split row down into today's list keeps the lifted card
    // aligned with the sidebar slot (never jumping sideways over the page).
    let (mut rt, _replay) = app_with(started(6, THIRD), world.clone(), |s| {
        session(&[HOME, NEXT, THIRD, HOME])(s);
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
        s.b.select_tab(TabId(4)).unwrap();
    });
    settle(&mut rt);
    let sidebar_w = rt.state.theme.layout.sidebar_width;
    let right_half = rect_of(&rt, "tab-4");
    let target_row = rect_of(&rt, "tab-6");
    let (x0, y0) = (right_half[0] + right_half[2] / 2.0, right_half[1] + right_half[3] / 2.0);
    let y1 = target_row[1] + target_row[3] + 10.0;
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    for i in 1..=6 {
        let t = i as f32 / 6.0;
        rt.pointer_move(x0, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
    }
    settle_held(&mut rt);
    let card = rect_of(&rt, "lifted");
    let slot = rect_of(&rt, "slot");
    assert_eq!((card[2], card[3]), (lointain::view::LIFTED_SIZE, lointain::view::LIFTED_SIZE));
    assert!(
        card[0] + card[2] <= sidebar_w,
        "dragging right split half into today's list must not overhang page (card={card:?}, sidebar_w={sidebar_w})"
    );
    assert!(
        card[0] >= slot[0] + 6.5,
        "floating favicon from right split half must clear the 6pt leading dot (card={card:?}, slot={slot:?})"
    );
    rt.pointer_up(x0, y1);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_none(), "dropping right split half in today's list unsplits it");

    // 5. Mixed pin pair (pinned tab split with an unpinned today-list tab):
    //    (a) Pulling the pinned half into today's list between two visible rows lands it at the
    //        exact slot shown (ahead of its newly unhidden partner).
    //    (b) Pulling the unpinned half out of the mixed pin pair aligns the lifted card flush with
    //        `row_slot` at x=10 with zero overhang over the page.
    let (mut rt, _replay) = app_with(started(6, THIRD), world.clone(), |s| {
        session(&[HOME, NEXT, THIRD, HOME])(s);
        // tabs = [3, 4, 5, 6]; pin 6 and split (4, 6) so 4 is hidden from today's list (visible: 3, 5).
        s.b.pin(TabId(6)).unwrap();
        s.b.split(TabId(4), TabId(6), lointain_core::Side::Right).unwrap();
        s.b.select_tab(TabId(4)).unwrap();
    });
    settle(&mut rt);
    let pin6 = rect_of(&rt, "pin-6");
    let row5 = rect_of(&rt, "tab-5");
    let (x0, y0) = (pin6[0] + pin6[2] / 2.0, pin6[1] + pin6[3] / 2.0);
    let (x1, y1) = (row5[0] + 60.0, row5[1] + 6.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    for i in 1..=6 {
        let t = i as f32 / 6.0;
        rt.pointer_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
    }
    settle_held(&mut rt);
    let card = rect_of(&rt, "lifted");
    let slot = rect_of(&rt, "slot");
    assert_eq!((card[2], card[3]), (lointain::view::LIFTED_SIZE, lointain::view::LIFTED_SIZE));
    assert!(card[0] >= slot[0] + 6.5 && card[0] + card[2] <= rt.state.theme.layout.sidebar_width, "pinned half favicon sits inside slot clearing leading dot (card={card:?}, slot={slot:?})");
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_none(), "dragging pinned half into today's list unsplits");
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(6), TabId(4), TabId(5)], "pinned half lands at the exact slot shown (index 1, right after tab-3)");

    // (b) Now test pulling the unpinned half (tab-4) out of the mixed pin pair.
    let (mut rt, _replay) = app_with(started(6, THIRD), world, |s| {
        session(&[HOME, NEXT, THIRD, HOME])(s);
        s.b.pin(TabId(6)).unwrap();
        s.b.split(TabId(4), TabId(6), lointain_core::Side::Right).unwrap();
        s.b.select_tab(TabId(4)).unwrap();
    });
    settle(&mut rt);
    let sidebar_w = rt.state.theme.layout.sidebar_width;
    let pin4 = rect_of(&rt, "pin-4");
    let row5 = rect_of(&rt, "tab-5");
    let (x0, y0) = (pin4[0] + pin4[2] / 2.0, pin4[1] + pin4[3] / 2.0);
    let (x1, y1) = (row5[0] + 60.0, row5[1] + 6.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    for i in 1..=6 {
        let t = i as f32 / 6.0;
        rt.pointer_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
    }
    settle_held(&mut rt);
    let card = rect_of(&rt, "lifted");
    let slot = rect_of(&rt, "slot");
    assert_eq!((card[2], card[3]), (lointain::view::LIFTED_SIZE, lointain::view::LIFTED_SIZE));
    assert!(
        card[0] + card[2] <= sidebar_w,
        "dragging unpinned half of mixed pin pair must not overhang page (card={card:?}, sidebar_w={sidebar_w})"
    );
    assert!(
        card[0] >= slot[0] + 6.5,
        "floating favicon from unpinned half of mixed pin pair must clear leading dot (card={card:?}, slot={slot:?})"
    );
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_none(), "dragging unpinned half into today's list unsplits");
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(4), TabId(5)], "unpinned half lands cleanly between tab-3 and tab-5");
}

/// Losing window focus mid-drag (tab drag, folder drag, or split-divider drag) tears down drag
/// state cleanly and restores `Host::PagesIgnoreMouse(false)` so Chromium pages never stay deaf.
#[test]
fn window_focus_loss_mid_drag_cleans_up_tab_folder_and_split_divider() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(
        vec![
            Step::Got(Event::Ready),
            Step::Sent(Command::SetColorScheme(None)),
            Step::Sent(Command::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 }),
            Step::Sent(Command::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }),
        ],
        world,
        |s| {
            two_restored(s);
            let sp = s.b.active_space;
            let t5 = s.b.new_tab(sp, &format!("http://{THIRD}")).unwrap();
            s.b.tab_mut(t5).unwrap().loading = false;
            let _ = s.b.create_folder(sp, "Folder", lointain_core::Section::Regular, &[t5]).unwrap();
            s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
        },
    );
    settle(&mut rt);

    // 1. Tab drag + window_focus(false)
    lift(&mut rt, "tab-3");
    assert!(rt.state.drag.is_some());
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(true)),
    );
    rt.window_focus(false);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drag.is_none(), "window blur must cancel tab drag");
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
    );
    rt.window_focus(true);
    rt.frame(1.0 / 60.0);

    // 2. Folder drag + window_focus(false)
    let fid = rt.state.b.current().folders[0].id;
    lift(&mut rt, &format!("folder-{}", fid.0));
    assert!(rt.state.drag.is_some());
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(true)),
    );
    rt.window_focus(false);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drag.is_none(), "window blur must cancel folder drag");
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
    );
    rt.window_focus(true);
    rt.frame(1.0 / 60.0);

    // 3. Split divider drag + window_focus(false)
    let div = at(&rt, lointain::split::DIVIDER, 0.5, 0.5);
    rt.pointer_move(div.0, div.1);
    rt.pointer_down(div.0, div.1);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.divider_held);
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(true)),
    );
    rt.window_focus(false);
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.divider_held, "window blur must cancel split divider drag");
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
    );
    rt.pointer_up(div.0, div.1);
}
