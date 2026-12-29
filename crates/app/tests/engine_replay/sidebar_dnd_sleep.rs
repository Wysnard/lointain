use super::*;

// ---- horizontal sidebar drag-and-drop invariants ----------------------------------------------

fn assert_rect_eq(actual: [f32; 4], expected: [f32; 4], msg: &str) {
    for i in 0..4 {
        assert!(
            (actual[i] - expected[i]).abs() < 0.05,
            "{msg}: rect {actual:?} drifted from resting {expected:?}"
        );
    }
}

/// Horizontal Space dots keep their exact resting positions throughout drag, hover across two
/// adjacent Spaces (Work and Reading), drop, undo, and Escape cancel — with no expanding chips
/// or visible overlay text, target-only halo & enlarged center dot, centered floating favicon
/// above the target without covering it, and generous hit areas.
#[test]
fn horizontal_space_dots_stay_invariant_and_target_adjacent_spaces_with_undo_and_cancel() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    // The drop's move asks the page first; it is not busy.
    let (mut rt, _replay) = app_with(moved(started(5, THIRD), &[], 5, &[]), world, |s| {
        three_tabs()(s);
        s.b.new_space("Reading");
        s.b.switch_space(lointain_core::SpaceId(1)).unwrap();
    });
    settle(&mut rt);

    let id1 = rt.state.b.spaces[0].id;
    let id2 = rt.state.b.spaces[1].id;
    let id3 = rt.state.b.spaces[2].id;
    let k1 = format!("space-{}", id1.0);
    let k2 = format!("space-{}", id2.0);
    let k3 = format!("space-{}", id3.0);
    let dk2 = format!("space-dot-{}", id2.0);
    let dk3 = format!("space-dot-{}", id3.0);

    // Record exact resting horizontal coordinates for all three Spaces.
    let rest1 = rect_of(&rt, &k1);
    let rest2 = rect_of(&rt, &k2);
    let rest3 = rect_of(&rt, &k3);
    assert!((rest1[1] - rest2[1]).abs() < 0.05 && (rest2[1] - rest3[1]).abs() < 0.05, "space dots must align horizontally");
    assert!(rest1[0] < rest2[0] && rest2[0] < rest3[0], "space dots stay in horizontal left-to-right order");
    assert_eq!((rest1[2], rest1[3]), (28.0, 28.0));
    assert_eq!((rest2[2], rest2[3]), (28.0, 28.0));
    assert_eq!((rest3[2], rest3[3]), (28.0, 28.0));

    let check_invariant = |rt: &Runtime<State>, stage: &str| {
        assert_rect_eq(rect_of(rt, &k1), rest1, &format!("{stage}: space-1"));
        assert_rect_eq(rect_of(rt, &k2), rest2, &format!("{stage}: space-2"));
        assert_rect_eq(rect_of(rt, &k3), rest3, &format!("{stage}: space-3"));
        assert!(texts_in(rt, "spaces").is_empty(), "{stage}: no visible labels or chips in spaces bar");
    };

    // 1. Start drag: dots do not move, accessible labels update, floating favicon has no visible text.
    lift(&mut rt, "tab-5");
    settle_held(&mut rt);
    check_invariant(&rt, "drag-start");
    assert!(texts_in(&rt, "lifted").is_empty(), "floating favicon has no visible overlay text");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some(k2.as_str()) && e.label.as_deref() == Some("Move to Work")));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some(k3.as_str()) && e.label.as_deref() == Some("Move to Reading")));

    // 2. Hover Work: only Work is tinted & enlarged, favicon centered cleanly above it.
    let (x2, y2) = (rest2[0] + rest2[2] / 2.0, rest2[1] + rest2[3] / 2.0);
    rt.pointer_move(x2, y2);
    settle_held(&mut rt);
    check_invariant(&rt, "hover-work");
    assert_eq!(rt.state.drag.unwrap().over, Some(lointain::drag::Spot::Space(id2)));
    let fav2 = rect_of(&rt, "lifted");
    assert_eq!((fav2[2], fav2[3]), (lointain::view::LIFTED_SIZE, lointain::view::LIFTED_SIZE));
    let fav2_cx = fav2[0] + fav2[2] / 2.0;
    assert!((fav2_cx - x2).abs() < 1.0, "favicon centered horizontally above Work dot: {fav2:?} vs {rest2:?}");
    assert!(fav2[1] + fav2[3] <= rest2[1] - 4.0, "favicon sits above Work dot without covering it: {fav2:?} vs {rest2:?}");
    let scale2 = rt.presented_pose(&dk2).expect("work center dot").scale();
    let scale3 = rt.presented_pose(&dk3).expect("reading center dot").scale();
    assert!(scale2 > 1.25, "hovered Work center dot must enlarge (scale={scale2})");
    assert!((scale3 - 1.0).abs() < 0.05, "unhovered Reading center dot must stay 1.0 (scale={scale3})");

    // 3. Cross the 4pt gap between Work and Reading (generous hit area) onto Reading.
    let gap_near_reading = (rest3[0] - 1.0, rest3[1] + rest3[3] / 2.0);
    rt.pointer_move(gap_near_reading.0, gap_near_reading.1);
    settle_held(&mut rt);
    assert_eq!(rt.state.drag.unwrap().over, Some(lointain::drag::Spot::Space(id3)), "generous hit area near Reading dot targets Reading");

    let (x3, y3) = (rest3[0] + rest3[2] / 2.0, rest3[1] + rest3[3] / 2.0);
    rt.pointer_move(x3, y3);
    settle_held(&mut rt);
    check_invariant(&rt, "hover-reading");
    assert_eq!(rt.state.drag.unwrap().over, Some(lointain::drag::Spot::Space(id3)));
    let fav3 = rect_of(&rt, "lifted");
    let fav3_cx = fav3[0] + fav3[2] / 2.0;
    assert!((fav3_cx - x3).abs() < 1.0, "favicon centered horizontally above Reading dot: {fav3:?} vs {rest3:?}");
    assert!(fav3[1] + fav3[3] <= rest3[1] - 4.0, "favicon sits above Reading dot without covering it: {fav3:?} vs {rest3:?}");
    assert!(fav3_cx > fav2_cx + 20.0, "favicon moved from Work to Reading");
    let scale2_after = rt.presented_pose(&dk2).expect("work dot").scale();
    let scale3_after = rt.presented_pose(&dk3).expect("reading dot").scale();
    assert!((scale2_after - 1.0).abs() < 0.05, "Work center dot returns to 1.0 (scale={scale2_after})");
    assert!(scale3_after > 1.25, "Reading center dot enlarges (scale={scale3_after})");

    // 4. Drop on Reading -> moves tab, shows Undo toast, dots stay invariant -> click Undo restores tab.
    let before_tabs = rt.state.b.current().tabs.clone();
    drop_at(&mut rt, (x3, y3));
    check_invariant(&rt, "after-drop-reading");
    assert_eq!(rt.state.b.tab(TabId(5)).unwrap().space, id3);
    assert!(texts_in(&rt, "notice").iter().any(|t| t == "Moved to Reading \u{b7} reloaded with Reading\u{2019}s logins"));
    click_label(&mut rt, "Undo the move");
    settle(&mut rt);
    check_invariant(&rt, "after-undo");
    assert_eq!(rt.state.b.current().tabs, before_tabs);
    assert_eq!(rt.state.b.current().active, Some(TabId(5)));

    // 5. Lift again, hover Work, press Escape -> cancels cleanly and dots stay invariant.
    lift(&mut rt, "tab-5");
    rt.pointer_move(x2, y2);
    settle_held(&mut rt);
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    check_invariant(&rt, "after-cancel");
    assert!(rt.state.drag.is_none());
    assert_eq!(rt.state.b.current().tabs, before_tabs);
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("lifted") && !e.exiting));
}

/// Thin insertion line (2pt) with 6pt leading dot during reorder, subtle dashed pin slots (both
/// empty and populated) with no visible overlay text, and full reorder + pin + unpin + Escape cancel.
#[test]
fn thin_insertion_line_with_leading_dot_and_subtle_dashed_pin_slots() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world, three_tabs());
    settle(&mut rt);

    // 1. Reorder: verify thin 2pt insertion line + 6pt leading dot + 30×30 favicon with no text.
    let r3 = rect_of(&rt, "tab-3");
    lift(&mut rt, "tab-5");
    rt.pointer_move(r3[0] + 80.0, r3[1] + 8.0);
    settle_held(&mut rt);
    let line = rect_of(&rt, "slot-line");
    let dot = rect_of(&rt, "slot-dot");
    let fav = rect_of(&rt, "lifted");
    assert!((line[3] - 2.0).abs() < 0.1, "insertion line must be thin 2pt: {line:?}");
    assert!((dot[2] - 6.0).abs() < 0.1 && (dot[3] - 6.0).abs() < 0.1, "leading dot must be 6×6: {dot:?}");
    assert!((dot[0] - line[0]).abs() < 0.5, "leading dot sits at left edge of insertion line");
    assert!(texts_in(&rt, "slot").is_empty(), "insertion slot has no visible text");
    assert!(texts_in(&rt, "lifted").is_empty(), "floating favicon has no visible text");
    assert_eq!((fav[2], fav[3]), (lointain::view::LIFTED_SIZE, lointain::view::LIFTED_SIZE));
    assert!(fav[0] >= dot[0] + dot[2], "floating favicon clears leading dot");
    drop_at(&mut rt, (r3[0] + 80.0, r3[1] + 8.0));
    assert_eq!(rt.state.b.current().tabs, vec![TabId(5), TabId(3), TabId(4)]);

    // 2. Empty pin slot: no visible text, retains accessible name, dropping pins the tab.
    lift(&mut rt, "tab-4");
    let pz = rect_of(&rt, "pin-zone");
    assert!(texts_in(&rt, "pin-zone").is_empty(), "empty pin slot has no visible text");
    assert!((pz[3] - 42.0).abs() < 0.5, "empty pin slot matches 42pt pin height: {pz:?}");
    let (px, py) = (pz[0] + pz[2] / 2.0, pz[1] + pz[3] / 2.0);
    rt.pointer_move(px, py);
    settle_held(&mut rt);
    let fav_pin = rect_of(&rt, "lifted");
    assert!((fav_pin[0] + fav_pin[2] / 2.0 - px).abs() < 1.5, "floating favicon centers in empty pin slot");
    drop_at(&mut rt, (px, py));
    assert_eq!(rt.state.b.current().pinned, vec![TabId(4)]);

    // 3. Populated pin slot: drag tab-3 into pins -> dashed 42pt slot, drop pins it -> unpin it back.
    lift(&mut rt, "tab-3");
    let p4 = rect_of(&rt, "pin-4");
    rt.pointer_move(p4[0] + p4[2] * 0.2, p4[1] + p4[3] / 2.0);
    settle_held(&mut rt);
    let pslot = rect_of(&rt, "slot");
    assert!((pslot[3] - 42.0).abs() < 0.5, "pin slot height is 42pt");
    assert!(texts_in(&rt, "slot").is_empty(), "pin slot has no visible text");
    drop_at(&mut rt, (p4[0] + p4[2] * 0.2, p4[1] + p4[3] / 2.0));
    assert_eq!(rt.state.b.current().pinned, vec![TabId(3), TabId(4)]);

    // 4. Unpin tab-3 back to today's list.
    let tab5 = rect_of(&rt, "tab-5");
    lift(&mut rt, "pin-3");
    drop_at(&mut rt, (tab5[0] + 60.0, tab5[1] + 6.0));
    assert_eq!(rt.state.b.current().pinned, vec![TabId(4)]);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(5)]);
}

/// Compact (720×480) left and right sidebars keep Space dots horizontal and invariant, center the
/// floating favicon cleanly above target dots inside window bounds, agree between inline and live
/// overlay positioning, and preserve on-page split drop previews.
#[test]
fn compact_left_and_right_sidebar_drag_and_split_preview_parity() {
    for (label, side) in [("compact-left", "left"), ("compact-right", "right")] {
        let mut s = State::demo();
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str(side.into()));
        s.bar_inline = true;
        lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
        let mut rt = App::new(lointain::spec()).headless_runtime((720.0, 480.0), Env::new(true, 1.0));
        settle(&mut rt);

        let id1 = rt.state.b.spaces[0].id;
        let id2 = rt.state.b.spaces[1].id;
        let id3 = rt.state.b.spaces[2].id;
        let k1 = format!("space-{}", id1.0);
        let k2 = format!("space-{}", id2.0);
        let k3 = format!("space-{}", id3.0);
        let rest1 = rect_of(&rt, &k1);
        let rest2 = rect_of(&rt, &k2);
        let rest3 = rect_of(&rt, &k3);
        assert!((rest1[1] - rest2[1]).abs() < 0.05 && (rest2[1] - rest3[1]).abs() < 0.05, "{label}: dots horizontal");
        if side == "right" {
            assert!(rest1[0] >= 720.0 - 252.0, "{label}: dots sit inside right sidebar");
        } else {
            assert!(rest3[0] + rest3[2] <= 252.0, "{label}: dots sit inside left sidebar");
        }

        let tabs = rt.state.b.current().tabs.clone();
        let tab_key = format!("tab-{}", tabs[0].0);
        lift(&mut rt, &tab_key);
        let (x2, y2) = (rest2[0] + rest2[2] / 2.0, rest2[1] + rest2[3] / 2.0);
        rt.pointer_move(x2, y2);
        settle_held(&mut rt);

        assert_rect_eq(rect_of(&rt, &k1), rest1, &format!("{label} space-1"));
        assert_rect_eq(rect_of(&rt, &k2), rest2, &format!("{label} space-2"));
        assert_rect_eq(rect_of(&rt, &k3), rest3, &format!("{label} space-3"));
        let fav = rect_of(&rt, "lifted");
        assert!(fav[0] >= 0.0 && fav[0] + fav[2] <= 720.0, "{label}: favicon fits 720pt width: {fav:?}");
        assert!(fav[1] >= 0.0 && fav[1] + fav[3] <= rest2[1] - 4.0, "{label}: favicon sits cleanly above Work dot: {fav:?}");
        assert!((fav[0] + fav[2] / 2.0 - x2).abs() < 1.0, "{label}: favicon centered above Work dot");
        // Verify inline and live overlay positioning agree identically.
        let d = rt.state.drag.unwrap();
        assert_eq!(
            rt.presented("lifted").unwrap().0,
            fav,
            "{label}: presented lifted rect matches"
        );
        assert!(
            !rt.state.drag_overlay_shown,
            "{label}: hovering a Space dot inside the sidebar does not trigger page overlay"
        );
        assert_eq!(d.over, Some(lointain::drag::Spot::Space(id2)));

        // Pull onto the page card: approved split drop preview activates and lifted hands off.
        let card = rt.state.slot.unwrap();
        rt.pointer_move(card[0] + card[2] * 0.75, card[1] + card[3] * 0.5);
        for _ in 0..12 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.state.drop_preview.is_some(), "{label}: on-page split preview activates");
        assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("lifted") && !e.exiting), "{label}: lifted hands off to split preview");
        key(&mut rt, Key::Escape, false);
        settle(&mut rt);
        assert_rect_eq(rect_of(&rt, &k2), rest2, &format!("{label} after cancel"));
    }
}

/// Under reduced motion, hovering a target Space dot snaps its center dot scale immediately on
/// the first frame while keeping Space dot coordinates invariant.
#[test]
fn reduced_motion_snaps_space_dot_scale_immediately() {
    let mut s = State::demo();
    s.bar_inline = true;
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.set_system_reduced_motion(true);
    settle(&mut rt);

    let id2 = rt.state.b.spaces[1].id;
    let k2 = format!("space-{}", id2.0);
    let dk2 = format!("space-dot-{}", id2.0);
    let rest2 = rect_of(&rt, &k2);
    let tabs = rt.state.b.current().tabs.clone();
    lift(&mut rt, &format!("tab-{}", tabs[0].0));
    rt.pointer_move(rest2[0] + rest2[2] / 2.0, rest2[1] + rest2[3] / 2.0);
    // Single frame: under reduced motion the scale lands immediately at 1.32 without tweening.
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert_rect_eq(rect_of(&rt, &k2), rest2, "reduced motion dot stays stationary");
    let scale = rt.presented_pose(&dk2).expect("work center dot").scale();
    assert!((scale - 1.32).abs() < 0.02, "reduced motion snaps scale to 1.32 immediately (got {scale})");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
}

/// Private boundaries during horizontal-dot drag:
/// - In Private Night, normal Space dots stay horizontal and stationary, never highlight, and
///   reject drops of private tabs; reordering within Private still works with no overlay text.
/// - In a normal Space while Private is open, dragging a normal tab over the Private mask dot
///   never highlights or drops into Private.
#[test]
fn private_boundary_blocks_cross_space_drag_both_ways_while_keeping_dots_invariant() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world, three_tabs());
    settle(&mut rt);

    // Open a private session with two private tabs.
    private_key(&mut rt);
    open_from_bar(&mut rt, HOME);
    open_from_bar(&mut rt, NEXT);
    settle(&mut rt);
    let priv_space = rt.state.b.active_space;
    let priv_tabs = rt.state.b.current().tabs.clone();
    let rest1 = rect_of(&rt, "space-1");
    let rest2 = rect_of(&rt, "space-2");
    let rest_priv = rect_of(&rt, &format!("space-{}", priv_space.0));

    // 1. Inside Private Night: dragging a private tab over normal Space dots does nothing.
    lift(&mut rt, &format!("tab-{}", priv_tabs[1].0));
    rt.pointer_move(rest2[0] + rest2[2] / 2.0, rest2[1] + rest2[3] / 2.0);
    settle_held(&mut rt);
    assert_rect_eq(rect_of(&rt, "space-1"), rest1, "private drag space-1");
    assert_rect_eq(rect_of(&rt, "space-2"), rest2, "private drag space-2");
    assert_rect_eq(rect_of(&rt, &format!("space-{}", priv_space.0)), rest_priv, "private drag private dot");
    assert_eq!(rt.state.drag.unwrap().over, None, "normal space dot never becomes a drop target in Private");
    assert!((rt.presented_pose("space-dot-2").unwrap().scale() - 1.0).abs() < 0.02, "normal space dot does not enlarge in Private");
    drop_at(&mut rt, (rest2[0] + rest2[2] / 2.0, rest2[1] + rest2[3] / 2.0));
    assert_eq!(rt.state.b.tab(priv_tabs[1]).unwrap().space, priv_space, "private tab never leaves Private");

    // 2. Reordering inside Private Night still works with thin insertion line and no overlay text.
    let p0 = rect_of(&rt, &format!("tab-{}", priv_tabs[0].0));
    lift(&mut rt, &format!("tab-{}", priv_tabs[1].0));
    rt.pointer_move(p0[0] + 60.0, p0[1] + 6.0);
    settle_held(&mut rt);
    assert!(rt.presented("slot-line").is_some() && rt.presented("slot-dot").is_some());
    assert!(texts_in(&rt, "lifted").is_empty());
    drop_at(&mut rt, (p0[0] + 60.0, p0[1] + 6.0));
    assert_eq!(rt.state.b.current().tabs, vec![priv_tabs[1], priv_tabs[0]]);

    // 3. Switch back to normal space Personal: dragging a normal tab over the Private mask dot does nothing.
    click_key(&mut rt, "space-1");
    settle(&mut rt);
    let normal_tab = rt.state.b.current().tabs[0];
    lift(&mut rt, &format!("tab-{}", normal_tab.0));
    rt.pointer_move(rest_priv[0] + rest_priv[2] / 2.0, rest_priv[1] + rest_priv[3] / 2.0);
    settle_held(&mut rt);
    assert_eq!(rt.state.drag.unwrap().over, None, "Private mask dot never accepts a normal tab");
    drop_at(&mut rt, (rest_priv[0] + rest_priv[2] / 2.0, rest_priv[1] + rest_priv[3] / 2.0));
    assert_eq!(rt.state.b.tab(normal_tab).unwrap().space, lointain_core::SpaceId(1), "normal tab never enters Private");
}

// ---- sleeping tabs (the flows in full: tests/ui_flows/sleeping_tabs.rs) ----------------------------------

/// A tab out of view for two hours (`[tabs] sleep_after`, on Rune's clock) is asked whether it
/// is busy; on "not busy" its page is closed and its row stays, saying it is asleep. Chromium's
/// `Closed` for that page does not close the tab, and ⇧⌘T has nothing to reopen. Selecting it
/// makes the page again. Chromium is scripted here (the question and its answer are trace
/// steps); no trace was recorded for it yet.
#[test]
fn a_tab_out_of_view_for_two_hours_sleeps_and_keeps_its_row() {
    let (home, next) = (format!("http://{HOME}"), format!("http://{NEXT}"));
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: 4, url: next.clone(), jar: 0 }),
        // ⌘1 shows tab 3 (its page is made); it loads; ⌘2 goes back to tab 4.
        Step::Sent(Command::CreateTab { tab: 3, url: home.clone(), jar: 0 }),
        Step::Sent(Command::FocusPage(3)),
        Step::Got(Event::Title(3, "Home".into())),
        Step::Got(Event::Loading { tab: 3, loading: false, back: false, forward: false, secure: false }),
        Step::Sent(Command::FetchFavicon { tab: 3, url: "http://127.0.0.1:47183/favicon.ico".into() }),
        Step::Sent(Command::FocusPage(4)),
        // Two hours out of view: asked, not busy, closed.
        Step::Sent(Command::AskBusy { tab: 3, req: 1 }),
        Step::Got(Event::Busy { tab: 3, req: 1, busy: false }),
        Step::Sent(Command::CloseTab(3)),
        Step::Got(Event::Closed(3)),
        // ⌘1 again: awake.
        Step::Sent(Command::CreateTab { tab: 3, url: home.clone(), jar: 0 }),
        Step::Sent(Command::FocusPage(3)),
    ];
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME, NEXT]));
    settle(&mut rt);
    key(&mut rt, Key::Command('1'), true);
    settle(&mut rt);
    key(&mut rt, Key::Command('2'), true);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    assert!(!rt.state.is_asleep(TabId(3)));
    // Its page has a fresh Snapshot already (as after a hover), so it sleeps with no capture
    // (the last Snapshot before sleep is in tests/ui_flows/sleeping_tabs.rs).
    rt.update(|s, _| s.hover_preview.seed_thumbnail(TabId(3), home.clone(), rune::Pixels::from_rgba(1, 1, vec![0; 4]), 4));

    // Just short of two hours: still awake, nothing asked.
    rt.frame(119.0 * 60.0);
    settle(&mut rt);
    assert_eq!(replay.borrow().expected(), Some(&Command::AskBusy { tab: 3, req: 1 }), "not asked before two hours");

    rt.frame(2.0 * 60.0);
    settle(&mut rt);
    assert!(rt.state.is_asleep(TabId(3)), "asked, not busy: asleep");
    assert!(!rt.state.created.contains(&TabId(3)));
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(4)], "the row stays after Chromium's Closed");
    assert!(rt.state.closed.is_empty(), "⇧⌘T has nothing to reopen");
    assert_eq!(texts_in(&rt, "tab-3"), vec!["Home"], "its title stays");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("tab-3") && e.label.as_deref() == Some("Home, asleep")), "the row says it is asleep");

    key(&mut rt, Key::Command('1'), true);
    settle(&mut rt);
    assert!(!rt.state.is_asleep(TabId(3)));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("tab-3") && e.label.as_deref() == Some("Home")));
    played_to_the_end(&replay, "sleep after two hours, wake on select");
}

/// A busy page is not put to sleep, and a `Closed` for a page the app did not close for sleep
/// still closes its tab. "Sleep other tabs" (the command, here by its id as a key would send
/// it) closes every page of the space that is out of view, with no question, and says how many.
#[test]
fn a_busy_page_stays_awake_and_sleep_other_tabs_says_how_many() {
    const FIND: &str = "127.0.0.1:47183/find.html";
    let (home, next, find) = (format!("http://{HOME}"), format!("http://{NEXT}"), format!("http://{FIND}"));
    let loaded = |tab| Step::Got(Event::Loading { tab, loading: false, back: false, forward: false, secure: false });
    let icon = |tab| Step::Sent(Command::FetchFavicon { tab, url: "http://127.0.0.1:47183/favicon.ico".into() });
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: 5, url: find.clone(), jar: 0 }),
        Step::Sent(Command::CreateTab { tab: 3, url: home.clone(), jar: 0 }),
        Step::Sent(Command::FocusPage(3)),
        loaded(3),
        icon(3),
        Step::Sent(Command::CreateTab { tab: 4, url: next.clone(), jar: 0 }),
        Step::Sent(Command::FocusPage(4)),
        loaded(4),
        icon(4),
        Step::Sent(Command::FocusPage(5)),
        // Two hours: both asked, in tab order. Tab 3 is busy (it plays), tab 4 does not answer.
        Step::Sent(Command::AskBusy { tab: 3, req: 1 }),
        Step::Got(Event::Busy { tab: 3, req: 1, busy: true }),
        Step::Sent(Command::AskBusy { tab: 4, req: 2 }),
        // Sleep other tabs: both closed, explicitly.
        Step::Sent(Command::CloseTab(3)),
        Step::Sent(Command::CloseTab(4)),
    ];
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME, NEXT, FIND]));
    settle(&mut rt);
    for n in ['1', '2', '3'] {
        key(&mut rt, Key::Command(n), true);
        settle(&mut rt);
    }
    rt.frame(121.0 * 60.0);
    settle(&mut rt);
    assert!(!rt.state.is_asleep(TabId(3)), "a busy page stays awake");
    assert!(!rt.state.is_asleep(TabId(4)), "a page that did not answer stays awake");
    assert!(rt.state.created.contains(&TabId(3)) && rt.state.created.contains(&TabId(4)));

    // Both pages have a fresh Snapshot already, so they sleep with no capture.
    rt.update(|s, _| {
        for (id, url) in [(3, home.clone()), (4, next.clone())] {
            s.hover_preview.seed_thumbnail(TabId(id), url, rune::Pixels::from_rgba(1, 1, vec![0; 4]), 4);
        }
    });
    shortcut(&mut rt, &replay, "tabs.sleep_others");
    assert!(rt.state.is_asleep(TabId(3)) && rt.state.is_asleep(TabId(4)));
    assert!(!rt.state.is_asleep(TabId(5)), "the tab in view stays awake");
    assert_eq!(rt.state.visible_toast().map(|t| t.message.clone()), Some("2 tabs asleep".into()));
    // Chromium's news of the two closed pages: the rows stay.
    deliver(&mut rt, &replay, Event::Closed(3));
    deliver(&mut rt, &replay, Event::Closed(4));
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(4), TabId(5)]);
    assert!(rt.state.closed.is_empty());
    played_to_the_end(&replay, "busy stays awake, sleep other tabs");

    // One awake tab out of view: the note counts one. None: it says so, and closes nothing.
    let sent = replay.borrow().sent.len();
    rt.update(|s, _| s.select(TabId(3)));
    settle(&mut rt);
    shortcut(&mut rt, &replay, "tabs.sleep_others");
    assert_eq!(rt.state.visible_toast().map(|t| t.message.clone()), Some("1 tab asleep".into()));
    assert!(rt.state.is_asleep(TabId(5)));
    shortcut(&mut rt, &replay, "tabs.sleep_others");
    assert_eq!(rt.state.visible_toast().map(|t| t.message.clone()), Some("No other tab is awake here".into()));
    assert_eq!(replay.borrow().sent[sent..].iter().filter(|c| matches!(c, Command::CloseTab(_))).count(), 1);

    // A page that closes itself still closes its tab (it was not closed for sleep).
    deliver(&mut rt, &replay, Event::Closed(5));
    deliver(&mut rt, &replay, Event::Closed(3));
    assert!(rt.state.b.tab(TabId(3)).is_none(), "a page that closed itself closes its tab");
    assert!(rt.state.b.tab(TabId(5)).is_some(), "the slept tab's row stays");
}
