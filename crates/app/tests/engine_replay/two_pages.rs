use lointain_core::TabId;
use lointain_engine::PageKey;
use lointain_engine::tab_page;
use super::*;

// ---- split view ---------------------------------------------------------------------------

fn chord(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1.0 / 60.0);
}

/// The last page placement: (focused page, its rect, the split partner and its rect).
fn last_show(r: &RefCell<Replay>) -> Option<(Option<u64>, [f64; 4], Option<(u64, [f64; 4])>)> {
    r.borrow().host.iter().rev().find_map(|h| if let Host::Show(t, rect, p) = h { Some((t.map(|k| k.tab().map_or(0, |t| t.0)), *rect, p.map(|(k, r)| (k.tab().map_or(0, |t| t.0), r)))) } else { None })
}

/// The rect of the element with this key, inside its 1 pt edge (where a page window sits).
fn card_of(rt: &Runtime<State>, key: &str) -> [f64; 4] {
    let e = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).unwrap_or_else(|| panic!("no {key} on screen"));
    // A web page fills its place: no card is drawn behind it, so it has no edge to sit inside.
    e.rect.map(|v| v as f64)
}

/// ⌥⌘T opens a page beside the one on screen, both page windows sit on their cards, ⌥⌘\ stacks
/// them, a click in the other page moves the keys there, and closing one leaves the other
/// full size. Against Chromium's recorded answers (split.jsonl).
#[test]
fn a_split_from_the_keyboard() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(trace("split.jsonl"), world, |_| {});
    open_from_bar(&mut rt, HOME);
    let alt_cmd = Mods { cmd: true, alt: true, ..Default::default() };
    chord(&mut rt, Key::Command('t'), alt_cmd);
    assert!(rt.state.bar.open, "⌥⌘T opens the bar");
    assert_eq!(rt.state.bar.mode, lointain::state::BarMode::NewSplit);
    for c in NEXT.chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    let sp = rt.state.b.active_split().expect("the new tab opened in a split");
    assert_eq!((sp.a, sp.b, sp.axis), (TabId(3), TabId(4), lointain_core::Axis::Row), "beside it, on the right");
    assert_eq!(rt.state.b.current().active, Some(TabId(4)), "the new page has the keys");
    let (main, rect, partner) = last_show(&replay).expect("pages placed");
    assert_eq!(main, Some(4));
    assert!(near(rect, card_of(&rt, lointain::split::PANE_B)), "the new page sits on the right card: {rect:?}");
    let (p, prect) = partner.expect("both pages on screen");
    assert_eq!(p, 3);
    assert!(near(prect, card_of(&rt, lointain::split::PANE_A)), "the first page on the left card: {prect:?}");
    assert!(prect[0] + prect[2] < rect[0], "side by side, not overlapping");
    // Each tab shows which half it is in.
    // The two tabs share one sidebar row.
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("split-3-4")), "one row for the pair");

    // ⌥⌘\ stacks them: same pages, the new one below.
    chord(&mut rt, Key::Command('\\'), alt_cmd);
    assert_eq!(rt.state.b.active_split().map(|s| s.axis), Some(lointain_core::Axis::Column));
    let (_, rect, partner) = last_show(&replay).unwrap();
    let prect = partner.unwrap().1;
    assert!(prect[1] + prect[3] < rect[1] && (prect[0] - rect[0]).abs() < 0.5, "stacked: {prect:?} above {rect:?}");

    // Chromium focusing a page whose window does not have the keys (it does so for a page it
    // has just made) moves nothing.
    replay.borrow_mut().deliver(Event::PageFocused(tab_page(3)));
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(4)), "a page focused by Chromium alone keeps nothing");
    // A click in the first page gives it the keys: its window is key, and Chromium says so.
    replay.borrow_mut().world.key_page = Some(tab_page(3));
    replay.borrow_mut().deliver(Event::PageFocused(tab_page(3)));
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    assert_eq!(last_show(&replay).unwrap().0, Some(3), "the focused page is the one placed first (the popup's)");
    assert!(last_show(&replay).unwrap().2.is_some(), "and the split stays");
    replay.borrow_mut().world.key_page = Some(tab_page(4));
    replay.borrow_mut().deliver(Event::PageFocused(tab_page(4)));
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));

    // ⌘W closes the focused page; the other one takes the whole card.
    key(&mut rt, Key::Command('w'), true);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_none());
    assert_eq!(rt.state.b.current().active, Some(TabId(3)), "its partner stays on screen");
    let (main, rect, partner) = last_show(&replay).unwrap();
    assert_eq!((main, partner), (Some(3), None));
    assert!(near(rect, card_of(&rt, lointain::view::PAGE)), "full size again: {rect:?}");
    played_to_the_end(&replay, "split");
}

/// Dragging a tab from the sidebar onto the page: the page moves aside while the tab is over
/// the card's right half, and dropping it there makes the split.
#[test]
fn drag_a_tab_onto_the_page_to_split() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    // two-tabs.jsonl up to ⌘1 (the commands are the same), then the drop gives the second page
    // the keys.
    let mut steps: Vec<Step> = trace("two-tabs.jsonl").into_iter().take_while(|s| !matches!(s, Step::Sent(Command::Reload(_)))).collect();
    steps.push(Step::Sent(Command::FocusPage(tab_page(4))));
    let (mut rt, replay) = app_with(steps, world, |_| {});
    open_from_bar(&mut rt, HOME);
    run_from_bar(&mut rt, NEXT);
    // Back to the first page; the second is dragged in from the sidebar.
    key(&mut rt, Key::Command('1'), true);
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    let row = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("tab-4")).expect("the second tab's row").rect;
    let card = rt.state.slot.unwrap();
    let (x0, y0) = (row[0] + 40.0, row[1] + row[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    let (x1, y1) = (card[0] + card[2] - 40.0, card[1] + card[3] / 2.0);
    let mut widths = vec![];
    for i in 1..=12 {
        let t = i as f32 / 12.0;
        rt.pointer_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
        if rt.state.drop_preview.is_some() {
            let (_, rect, _) = last_show(&replay).unwrap();
            widths.push(rect[2]);
            // Each frame of the move, the page window and its card agree.
            assert!(near(rect, card_of(&rt, lointain::split::PANE_A)), "frame {i}: page {rect:?} vs card {:?}", card_of(&rt, lointain::split::PANE_A));
        }
    }
    let between = widths.iter().filter(|w| **w < card[2] as f64 - 12.0 && **w > card[2] as f64 / 2.0 + 2.0).count();
    assert!(between >= 2, "the page slides aside over several frames, not in one jump: {widths:?}");
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(true)),
        "page windows ignore mouse events during a tab drag so AppKit hit-testing reaches the browser window",
    );
    assert_eq!(rt.state.drop_preview, Some((TabId(4), lointain_core::Side::Right)), "over the right edge");
    assert!(texts_in(&rt, lointain::split::DROP).iter().any(|t| t == "Lointain test next"), "the empty half names the tab");
    let (main, rect, partner) = last_show(&replay).unwrap();
    assert_eq!((main, partner), (Some(3), None));
    assert!(rect[2] < card[2] as f64 / 2.0 + 1.0, "the page moved into the left half: {rect:?}");
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
        "page windows take mouse events again once the drag ends",
    );
    assert_eq!(rt.state.drop_preview, None);
    let sp = rt.state.b.active_split().expect("dropped: a split");
    assert_eq!((sp.a, sp.b), (TabId(3), TabId(4)));
    assert_eq!(rt.state.b.current().active, Some(TabId(4)), "the dropped page has the keys");
    let (_, _, partner) = last_show(&replay).unwrap();
    assert_eq!(partner.map(|p| p.0), Some(3));

    // The divider between them: dragged 200 pt left, the left page narrows and the right one
    // takes the room; both page windows follow their cards.
    let div = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(lointain::split::DIVIDER)).expect("a divider between the pages").rect;
    let (dx0, dy0) = (div[0] + div[2] / 2.0, div[1] + div[3] / 2.0);
    rt.pointer_move(dx0, dy0);
    rt.pointer_down(dx0, dy0);
    for i in 1..=10 {
        rt.pointer_move(dx0 - 20.0 * i as f32, dy0);
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(true)),
        "page windows ignore mouse events while dragging the split divider",
    );
    rt.pointer_up(dx0 - 200.0, dy0);
    // One frame: the cards land with the pages, no easing behind them.
    rt.frame(1.0 / 60.0);
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
        "page windows take mouse events again once the divider is released",
    );
    let sp = rt.state.b.active_split().unwrap();
    let want = ((card[2] - lointain::split::gap(&rt.state)) / 2.0 - 200.0) / (card[2] - lointain::split::gap(&rt.state)) * 1000.0;
    assert!((sp.share as f32 - want).abs() <= 1.5, "share {} for a 200 pt drag (want about {want})", sp.share);
    let (_, rect, partner) = last_show(&replay).unwrap();
    assert!(near(rect, card_of(&rt, lointain::split::PANE_B)), "the right page sits on its card the same frame: {rect:?} vs {:?}", card_of(&rt, lointain::split::PANE_B));
    assert!(near(partner.unwrap().1, card_of(&rt, lointain::split::PANE_A)), "and the left one: {:?}", partner.unwrap().1);
    assert!(partner.unwrap().1[2] + 380.0 < rect[2], "the left page is narrower now");
    played_to_the_end(&replay, "drag-split");
}

/// "Split with…" from the bar lists the space's other tab, picking it makes its page (it was
/// never shown) and shows both; "Separate split tabs" ends it and gives the keys back.
#[test]
fn split_with_from_the_bar() {
    use Command as C;
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }),
        // "Split with…": the bar opens, then the pick.
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusPage(tab_page(3))),
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusPage(tab_page(3))),
        Step::Sent(C::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 }),
        Step::Sent(C::FocusPage(tab_page(4))),
        // "Separate split tabs".
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusPage(tab_page(4))),
        Step::Sent(C::FocusPage(tab_page(4))),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, two_restored);
    settle(&mut rt);
    run_from_bar(&mut rt, "split with");
    assert!(rt.state.bar.open, "the command opens the bar again, to pick the tab");
    assert_eq!(rt.state.bar.mode, lointain::state::BarMode::SplitWith);
    let rows = rt.state.results();
    assert_eq!(rows.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), vec!["127.0.0.1"], "only the other tab of this space");
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    let sp = rt.state.b.active_split().expect("split");
    assert_eq!((sp.a, sp.b), (TabId(3), TabId(4)));
    let (main, _, partner) = last_show(&replay).unwrap();
    assert_eq!((main, partner.map(|p| p.0)), (Some(4), Some(3)));
    run_from_bar(&mut rt, "separate split");
    assert!(rt.state.b.active_split().is_none());
    assert_eq!(last_show(&replay).unwrap().2, None, "one page again");
    played_to_the_end(&replay, "split-with");
}

/// With one tab only there is nothing to pair: "Split with…" opens the new-tab-beside bar.
#[test]
fn split_with_a_single_tab_opens_a_new_one_beside() {
    let (mut rt, _replay) = app_with(vec![Step::Got(Event::Ready)], World::default(), |s| {
        let sp = s.b.active_space;
        s.b.new_tab(sp, &format!("http://{HOME}")).unwrap();
    });
    settle(&mut rt);
    rt.update(|s, tx| s.run(lointain_core::commands::Action::SplitWith, tx));
    assert_eq!(rt.state.bar.mode, lointain::state::BarMode::NewSplit);
    // And a split with no page on screen just shows the tab.
    let other = {
        let sp = rt.state.b.active_space;
        rt.state.b.new_tab(sp, &format!("http://{NEXT}")).unwrap()
    };
    let sp = rt.state.b.active_space;
    rt.state.b.spaces.iter_mut().find(|s| s.id == sp).unwrap().active = None;
    rt.update(move |s, _| s.split_with(other, lointain_core::Side::Right));
    assert_eq!(rt.state.b.current().active, Some(other));
}

/// A split restored from the session: at start both pages are made and placed side by side,
/// and Chromium focusing the second page as it makes it leaves the keys where they were.
#[test]
fn a_restored_split_makes_both_pages() {
    use Command as C;
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 }),
        Step::Sent(C::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }),
        Step::Got(Event::PageFocused(tab_page(3))),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, |s| {
        two_restored(s);
        let (a, b) = (s.b.current().tabs[0], s.b.current().tabs[1]);
        s.b.split(a, b, lointain_core::Side::Right).unwrap();
    });
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(4)), "the keys stay on the page that had them");
    let (main, rect, partner) = last_show(&replay).unwrap();
    assert_eq!((main, partner.map(|p| p.0)), (Some(4), Some(3)), "both pages on screen");
    assert!(near(rect, card_of(&rt, lointain::split::PANE_B)));
    played_to_the_end(&replay, "restored-split");
}

/// A third tab dragged onto a split: while it hovers the right page, the left page stays on
/// screen in its place; dropped there, it takes the right page's place and the left one stays.
#[test]
fn a_tab_dropped_on_a_split_replaces_the_page_under_it() {
    use Command as C;
    const THIRD: &str = "127.0.0.1:47183/third.html";
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 }),
        Step::Sent(C::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }),
        Step::Sent(C::CreateTab { tab: tab_page(5), url: format!("http://{THIRD}"), jar: 0 }),
        Step::Sent(C::FocusPage(tab_page(5))),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, |s| {
        two_restored(s);
        let sp = s.b.active_space;
        let third = s.b.new_tab(sp, &format!("http://{THIRD}")).unwrap();
        s.b.tab_mut(third).unwrap().loading = false;
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
    });
    settle(&mut rt);
    let row = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("tab-5")).expect("the third tab's row").rect;
    let card = rt.state.slot.unwrap();
    let (x0, y0) = (row[0] + 40.0, row[1] + row[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    let (x1, y1) = (card[0] + card[2] * 0.8, card[1] + card[3] / 2.0);
    for i in 1..=12 {
        let t = i as f32 / 12.0;
        rt.pointer_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.drop_preview.map(|p| p.1), Some(lointain_core::Side::Right));
    let (main, rect, partner) = last_show(&replay).unwrap();
    assert_eq!((main, partner), (Some(3), None), "the left page stays on screen while the right one's place is the zone");
    assert!(rect[0] < card[0] as f64 + 5.0 && rect[2] < card[2] as f64 / 2.0, "in its own place: {rect:?}");
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    let sp = rt.state.b.active_split().expect("still a split");
    assert_eq!((sp.a, sp.b), (TabId(3), TabId(5)), "the third tab took the right page's place");
    assert!(rt.state.b.current().split_of(TabId(4)).is_none());
    assert_eq!(rt.state.b.current().active, Some(TabId(5)));
    played_to_the_end(&replay, "replace-in-split");
}

/// Pulling a tab horizontally out of the sidebar moves the lifted card across the sidebar's right
/// edge (never locked at x = 10), then hands off cleanly to the page's directional drop preview.
#[test]
fn drag_a_tab_out_of_sidebar_moves_lifted_card_horizontally() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }),
    ];
    let (mut rt, _replay) = app_with(steps, world, two_restored);
    settle(&mut rt);
    let row = rect_of(&rt, "tab-4");
    let sidebar_w = rt.state.theme.layout.sidebar_width;
    let (x0, y0) = (row[0] + 40.0, row[1] + row[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    // Pull rightwards toward the sidebar border (still inside the sidebar): the lifted card must
    // follow horizontally and extend across the sidebar edge.
    for x in [x0 + 30.0, x0 + 90.0, sidebar_w - 14.0] {
        rt.pointer_move(x, y0);
        rt.frame(1.0 / 60.0);
    }
    let lifted = rect_of(&rt, "lifted");
    assert!(lifted[0] > 60.0, "lifted card should move horizontally out of the sidebar rail, got {lifted:?}");
    assert!(lifted[0] + lifted[2] > sidebar_w, "lifted card should cross the sidebar's right edge ({sidebar_w}), got {lifted:?}");
    // Continue onto the page: lifted hands off to the directional drop preview.
    let card = rt.state.slot.unwrap();
    rt.pointer_move(card[0] + card[2] - 60.0, card[1] + card[3] / 2.0);
    for _ in 0..12 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.drop_preview, Some((TabId(4), lointain_core::Side::Right)));
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("lifted") && !e.exiting), "lifted hands off once drop preview is active");
    assert!(texts_in(&rt, lointain::split::DROP).iter().any(|t| t == "Opens in right half"));
}

/// On a stacked (top/bottom) split, hovering the left side of the bottom pane previews Bottom and
/// dropping there replaces the bottom pane (not the top one as `side_at` would have done).
#[test]
fn a_tab_dropped_on_a_stacked_split_replaces_the_previewed_pane() {
    use Command as C;
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 }),
        Step::Sent(C::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }),
        Step::Sent(C::CreateTab { tab: tab_page(5), url: format!("http://{THIRD}"), jar: 0 }),
        Step::Sent(C::FocusPage(tab_page(5))),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, |s| {
        two_restored(s);
        let sp = s.b.active_space;
        let third = s.b.new_tab(sp, &format!("http://{THIRD}")).unwrap();
        s.b.tab_mut(third).unwrap().loading = false;
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Bottom).unwrap();
    });
    settle(&mut rt);
    let row = rect_of(&rt, "tab-5");
    let card = rt.state.slot.unwrap();
    let (x0, y0) = (row[0] + 40.0, row[1] + row[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    // Left side of the bottom pane (where side_at would have returned Side::Left!).
    let (x1, y1) = (card[0] + 50.0, card[1] + card[3] * 0.72);
    for i in 1..=8 {
        let t = i as f32 / 8.0;
        rt.pointer_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.drop_preview, Some((TabId(5), lointain_core::Side::Bottom)));
    assert!(texts_in(&rt, lointain::split::DROP).iter().any(|t| t.starts_with("Replaces ")));
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    let sp = rt.state.b.active_split().expect("still a stacked split");
    assert_eq!((sp.a, sp.b), (TabId(3), TabId(5)), "the bottom pane was replaced, matching the preview");
    played_to_the_end(&replay, "replace-stacked-bottom");
}

/// Dragging one tab of an active split onto the opposite pane previews "Swap" and swaps them on drop.
#[test]
fn dragging_a_split_partner_onto_the_opposite_pane_swaps_the_split() {
    use Command as C;
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 }),
        Step::Sent(C::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }),
        Step::Sent(C::FocusPage(tab_page(4))),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, |s| {
        two_restored(s);
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
    });
    settle(&mut rt);
    // Tab 4 is on the right (b); drag it onto the left pane (a).
    let row = rect_of(&rt, "tab-4");
    let card = rt.state.slot.unwrap();
    let (x0, y0) = (row[0] + 20.0, row[1] + row[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    let (x1, y1) = (card[0] + card[2] * 0.2, card[1] + card[3] / 2.0);
    for i in 1..=8 {
        let t = i as f32 / 8.0;
        rt.pointer_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.drop_preview, Some((TabId(4), lointain_core::Side::Left)));
    assert!(texts_in(&rt, lointain::split::DROP).iter().any(|t| t.ends_with(" moves right")));
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    let sp = rt.state.b.active_split().expect("still a split");
    assert_eq!((sp.a, sp.b), (TabId(4), TabId(3)), "the two panes swapped");
    played_to_the_end(&replay, "swap-in-split");
}

/// Dragging one half of a split row out into the sidebar list unsplits it, while releasing it
/// back onto its own split row keeps the split intact.
#[test]
fn dragging_a_split_tab_out_of_its_split_row_unsplits_it() {
    use Command as C;
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 }),
        Step::Sent(C::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }),
        Step::Sent(C::FocusPage(tab_page(4))),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, |s| {
        two_restored(s);
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
    });
    settle(&mut rt);

    // Dragging tab 4 slightly inside its own split row and releasing keeps the split.
    let row = rect_of(&rt, "tab-4");
    let (x0, y0) = (row[0] + 20.0, row[1] + row[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    rt.pointer_move(x0 + 10.0, y0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x0 + 10.0, y0);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_some(), "releasing back on its own split row keeps the split");

    // Dragging tab 4 below the split row (into the sidebar list) unsplits it.
    let row = rect_of(&rt, "tab-4");
    let list = rect_of(&rt, "tab-list");
    let (x0, y0) = (row[0] + 20.0, row[1] + row[3] / 2.0);
    let (x1, y1) = (list[0] + 40.0, row[1] + row[3] + 40.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    for i in 1..=6 {
        let t = i as f32 / 6.0;
        rt.pointer_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_none(), "dragging out of the split row unsplits the pair");
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(4)]);
    played_to_the_end(&replay, "unsplit-by-drag");
}

/// Dragging a tab outside the browser window clears the preview, and bringing it back inside
/// resumes the drag and completes the split on drop.
#[test]
fn dragging_outside_the_window_and_returning_still_completes_the_split() {
    use Command as C;
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }),
        Step::Sent(C::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 }),
        Step::Sent(C::FocusPage(tab_page(4))),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, two_restored);
    settle(&mut rt);

    let row = rect_of(&rt, "tab-4");
    let card = rt.state.slot.unwrap();
    let (x0, y0) = (row[0] + 40.0, row[1] + row[3] / 2.0);
    let (x1, y1) = (card[0] + card[2] - 40.0, card[1] + card[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    for i in 1..=6 {
        let t = i as f32 / 6.0;
        rt.pointer_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.drop_preview, Some((TabId(4), lointain_core::Side::Right)));

    // Leave the browser window: preview clears, drag stays alive.
    rt.pointer_leave();
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drop_preview, None);
    assert!(rt.state.drag.is_some(), "leaving the window keeps the drag active");

    // Return over the page's right half and release: preview resumes and drop splits.
    rt.pointer_move(x1, y1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drop_preview, Some((TabId(4), lointain_core::Side::Right)));
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    let sp = rt.state.b.active_split().expect("returned drag still splits on drop");
    assert_eq!((sp.a, sp.b), (TabId(3), TabId(4)));
    played_to_the_end(&replay, "drag-leave-and-return");
}

/// Cancelling a drag (releasing outside the page/sidebar or pressing Escape) clears drop_preview.
#[test]
fn cancelling_a_drag_over_the_page_clears_drop_preview() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }),
    ];
    let (mut rt, _replay) = app_with(steps, world, two_restored);
    settle(&mut rt);
    let row = rect_of(&rt, "tab-4");
    let card = rt.state.slot.unwrap();
    let (x0, y0) = (row[0] + 40.0, row[1] + row[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    let (x1, y1) = (card[0] + card[2] * 0.8, card[1] + card[3] / 2.0);
    rt.pointer_move(x1, y1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drop_preview, Some((TabId(4), lointain_core::Side::Right)));
    // Move back to the toolbar (a nowhere target) and release: drag ends, drop_preview is gone.
    rt.pointer_move(120.0, 18.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(120.0, 18.0);
    settle(&mut rt);
    assert_eq!(rt.state.drag, None);
    assert_eq!(rt.state.drop_preview, None);
    assert_eq!(rt.state.preview_t, 0.0);
    assert!(rt.state.b.active_split().is_none());
}

/// Drifting right inside the sidebar still shows the reorder line and lands where shown; once at
/// the sidebar's pull-out boundary (no reorder line shown), releasing never silently reorders.
#[test]
fn drifting_right_inside_sidebar_never_mismatches_reorder_preview_and_drop() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world.clone(), three_tabs());
    settle(&mut rt);
    let before = rt.state.b.current().tabs.clone();
    // 1. Grab the third tab (TabId(5)), drift right to x=190 (normal wobble inside the 252pt
    // sidebar) over the first row: the reorder slot MUST still be marked, and dropping reorders.
    let first = rect_of(&rt, "tab-3");
    lift(&mut rt, "tab-5");
    rt.pointer_move(190.0, first[1] + 6.0);
    settle_held(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "rightward drift inside sidebar still marks reorder slot");
    rt.pointer_up(190.0, first[1] + 6.0);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs[0], TabId(5), "dropped at the marked slot");
    assert_ne!(rt.state.b.current().tabs, before);

    // 2. Now pull a tab to the pull-out boundary (x=244, within 14pt of the 252pt page edge):
    // no reorder slot is shown, and releasing there MUST NOT silently reorder the list.
    let order = rt.state.b.current().tabs.clone();
    lift(&mut rt, "tab-4");
    rt.pointer_move(244.0, first[1] + 6.0);
    settle_held(&mut rt);
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "pull-out boundary hides reorder slot");
    rt.pointer_up(244.0, first[1] + 6.0);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs, order, "releasing in pull-out boundary never silently reorders");
}

/// Dropping a pinned tab onto the page pairs it with the active unpinned tab, and BOTH tabs stay
/// visible in the sidebar as a `pin_pair` tile (regression test for `None < Some(_)` hiding both).
#[test]
fn dropping_a_pin_on_the_page_keeps_both_tabs_in_the_sidebar() {
    use Command as C;
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }),
        Step::Sent(C::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 }),
        Step::Sent(C::FocusPage(tab_page(4))),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, |s| {
        two_restored(s);
        // Pin tab 4 while tab 3 stays unpinned and active.
        s.b.pin(TabId(4)).unwrap();
    });
    settle(&mut rt);
    let card = rt.state.slot.unwrap();
    lift(&mut rt, "pin-4");
    let (x1, y1) = (card[0] + card[2] * 0.8, card[1] + card[3] / 2.0);
    rt.pointer_move(x1, y1);
    settle_held(&mut rt);
    assert_eq!(rt.state.drop_preview, Some((TabId(4), lointain_core::Side::Right)));
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    let sp = rt.state.b.active_split().expect("pinned tab dropped onto page makes a split");
    assert_eq!((sp.a, sp.b), (TabId(3), TabId(4)));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("split-3-4") && !e.exiting), "pinned+unpinned split pair stays visible in sidebar");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("pin-3") && !e.exiting), "unpinned partner appears in pin pair");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("pin-4") && !e.exiting), "pinned tab appears in pin pair");
    played_to_the_end(&replay, "pin-drop-split");
}

/// Split View cross-feature interactions: Find in page, NavHistory popover, sleeping + waking a
/// split pair, moving one pane to another Space, and opening a native Settings tab alongside.
#[test]
fn split_view_cross_feature_find_nav_history_sleeping_move_and_native_tab() {
    use Command as C;
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(
        vec![
            Step::Got(Event::Ready),
            Step::Sent(C::SetColorScheme(None)),
            Step::Sent(C::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 }),
            Step::Sent(C::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }),
        ],
        world,
        |s| {
            two_restored(s);
            s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
        },
    );
    settle(&mut rt);
    let sp0 = rt.state.b.active_space;
    let sp1 = rt.state.b.spaces.iter().find(|s| s.id != sp0).unwrap().id;

    // 1. Find in page targets the active split pane (TabId(4)) and Escape sends StopFinding(4).
    key(&mut rt, Key::Command('f'), true);
    for c in "hi".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    settle(&mut rt);
    assert!(
        replay.borrow().sent.iter().any(|c| matches!(c, C::Find { tab: PageKey::Tab(TabId(4)), text, .. } if text == "hi")),
        "Find in split must search active pane"
    );
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(
        replay.borrow().sent.iter().any(|c| matches!(c, C::StopFinding(PageKey::Tab(TabId(4))))),
        "Escape must StopFinding on the active split pane"
    );

    // 2. NavHistory popover on a split pane closes cleanly when switching to the partner pane.
    rt.state.pages.set_nav(TabId(4), lointain::state::Nav { back: true, forward: false });
    rt.update(|s, tx| {
        lointain::nav_history::open(s, lointain::nav_history::NavDirection::Back, [280.0, 40.0, 28.0, 28.0], false, false, tx);
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.nav_history.is_open());
    rt.state.select(TabId(3));
    settle(&mut rt);
    assert!(!rt.state.nav_history.is_open(), "switching split panes must close NavHistory popover");
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));

    // 3. Putting a background split to sleep and returning wakes both panes cleanly.
    rt.state.switch_space(sp1);
    settle(&mut rt);
    assert!(rt.state.sleep_tab(TabId(3), 100.0));
    assert!(rt.state.sleep_tab(TabId(4), 100.0));
    rt.update(|s, tx| {
        let _ = lointain::sleep::poll(s, 105.0, tx);
    });
    assert!(!rt.state.pages.is_live(TabId(3)) && !rt.state.pages.is_live(TabId(4)));
    rt.state.switch_space(sp0);
    settle(&mut rt);
    assert!(rt.state.pages.is_live(TabId(3)) && rt.state.pages.is_live(TabId(4)), "returning to a sleeping split wakes both panes");

    // 4. Opening a native Settings tab alongside a split keeps invariants valid; switching back restores split.
    rt.state.open_settings();
    settle(&mut rt);
    assert!(rt.state.b.check().is_empty());
    rt.state.select(TabId(4));
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_some());

    // 5. Moving one pane to another Space asks Chromium if busy; once not busy, it cleanly
    // dissolves the split and rehomes the moved pane into the destination Space.
    rt.state.move_tab_to_space_by_id(TabId(4), sp1);
    let busy_req = replay.borrow().sent.iter().rev().find_map(|c| {
        if let C::AskBusy { tab: PageKey::Tab(TabId(4)), req } = c { Some(*req) } else { None }
    });
    if let Some(req) = busy_req {
        replay.borrow_mut().deliver(Event::Busy { tab: tab_page(4), req, busy: false });
    }
    settle(&mut rt);
    assert!(rt.state.b.space(sp0).unwrap().splits.is_empty(), "moving a split pane to another Space dissolves the split");
    assert_eq!(rt.state.b.tab(TabId(4)).unwrap().space, sp1);
    assert!(rt.state.b.check().is_empty());
}
