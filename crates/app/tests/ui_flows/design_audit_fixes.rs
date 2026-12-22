//! Focused headless regression tests for the Lointain responsive design-audit fixes and follow-ups:
//! 1. Compact & dense sidebar height budgeting (docked & peeking, Spaces footer inset, selection
//!    tray, scrollable upper workspace, non-oscillating monotonic Downloads sizing, 3pt progress
//!    track, `+N` badge, keyboard Tab/Enter/Escape on compact Downloads card, fallback hide).
//! 2. Responsive History header, toolbar, adjacent 410pt breakpoint, combined Filters menu with
//!    count badge & keyboard navigation, Sort/Group anchoring, short stacked panes (228pt tall)
//!    with all menus & 4 dialogs inside both axes, narrow by-website select headings, and frame-0
//!    single-card width propagation.
//! 3. Settings Extensions card header & narrow extension rows adapting cleanly across the exact
//!    450pt inner-width threshold (including 940–1012px with side nav) and frame-0 single-card
//!    width propagation.
//! 4. Consolidated `EXTENSIONS & MODS` section in `bar-settings` with unique occurrence-suffixed
//!    keys & keyboard flow.

use lointain::downloads::{COMPACT_SUMMARY_H, PanelMode, grouped_panel_height, panel_mode};
use lointain::extensions::Extension;
use lointain::history::ToolbarMenu;
use lointain::settings::Section as SettingsSection;
use lointain::state::State;
use lointain::{INITIAL, SCENES, spec};
use lointain_core::commands::Action;
use lointain_core::history::{DateFilter, HistoryGroup, HistorySort};
use lointain_core::scope::{BarScope, CommandScope};
use rune::{App, ElementInfo, Env, Key, KeyEvent, Mods, Runtime};

fn run_scenes(scene_names: &[&str], size: (f32, f32), tweak: impl FnOnce(&mut State)) -> Runtime<State> {
    let mut s = State::demo();
    for scene_name in scene_names {
        let (_, setup) = SCENES
            .iter()
            .find(|(n, _)| *n == *scene_name)
            .unwrap_or_else(|| panic!("unknown scene {scene_name}"));
        setup(&mut s);
    }
    tweak(&mut s);
    INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.set_system_reduced_motion(true);
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    rt
}

fn run_scene(scene_name: &str, size: (f32, f32), tweak: impl FnOnce(&mut State)) -> Runtime<State> {
    run_scenes(&[scene_name], size, tweak)
}

fn maybe_el<'a>(els: &'a [ElementInfo], key: &str) -> Option<&'a ElementInfo> {
    els.iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn find_el<'a>(els: &'a [ElementInfo], key: &str) -> &'a ElementInfo {
    maybe_el(els, key).unwrap_or_else(|| panic!("missing element key '{key}'"))
}

fn heading_rect_of(els: &[ElementInfo]) -> [f32; 4] {
    els.iter()
        .find(|e| e.text.as_deref() == Some("EXTENSIONS") && !e.exiting && e.path.contains("settings-chrome-ext-head"))
        .map(|e| e.rect)
        .expect("EXTENSIONS heading")
}

fn rects_overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    let eps = 0.5;
    a[0] + eps < b[0] + b[2]
        && b[0] + eps < a[0] + a[2]
        && a[1] + eps < b[1] + b[3]
        && b[1] + eps < a[1] + a[3]
}

fn assert_inside_x(label: &str, outer: [f32; 4], inner: [f32; 4]) {
    assert!(
        inner[0] >= outer[0] - 0.5 && inner[0] + inner[2] <= outer[0] + outer[2] + 0.5,
        "{label}: rect {:?} overflows outer horizontal bounds {:?}",
        inner,
        outer
    );
}

fn assert_inside(label: &str, outer: [f32; 4], inner: [f32; 4]) {
    assert_inside_x(label, outer, inner);
    assert!(
        inner[1] >= outer[1] - 0.5 && inner[1] + inner[3] <= outer[1] + outer[3] + 0.5,
        "{label}: rect {:?} overflows outer vertical bounds {:?}",
        inner,
        outer
    );
}

fn click_key(rt: &mut Runtime<State>, key: &str, t: &mut f64) {
    rt.click(key);
    *t += 1.0 / 60.0;
    rt.frame(*t);
    *t += 1.0 / 60.0;
    rt.frame(*t);
}

fn press_key(rt: &mut Runtime<State>, key: Key, t: &mut f64) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    *t += 1.0 / 60.0;
    rt.frame(*t);
    *t += 1.0 / 60.0;
    rt.frame(*t);
}

fn type_text(rt: &mut Runtime<State>, s: &str, t: &mut f64) {
    for ch in s.chars() {
        rt.key(KeyEvent { key: Key::Text(ch.to_string()), mods: Mods::default() });
        *t += 1.0 / 60.0;
        rt.frame(*t);
    }
}

fn add_dense_sidebar_content(s: &mut State, two_ext_rows: bool, two_pin_rows: bool, with_tray: bool, peeking: bool) {
    let sp = s.b.active_space;
    if two_ext_rows {
        for i in 4..12 {
            s.extensions.push(Extension {
                id: format!("{i:0>32}"),
                name: format!("Extension {i}"),
                page: Some("popup.html".into()),
                popup: true,
                icon: None,
            });
        }
    }
    if two_pin_rows {
        for i in 0..5 {
            if let Ok(t) = s.b.new_tab(sp, &format!("https://example.org/p{i}")) {
                let _ = s.b.pin(t);
            }
        }
    }
    if with_tray {
        let tabs: Vec<_> = s.b.current().tabs.iter().take(2).copied().collect();
        s.tab_selection.space = Some(sp);
        s.tab_selection.tabs = tabs.into_iter().collect();
    }
    if peeking {
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        s.peek.show_sticky();
    }
}

/// No section of the sidebar's list has a scroll or a height of its own: each is as tall as its
/// rows, and only the list's one viewport cuts them.
fn assert_sections_whole(label: &str, rt: &Runtime<State>) {
    let els = rt.elements();
    for key in ["kept-zone", "regular-folders", "tab-list"] {
        let Some(zone) = maybe_el(&els, key) else { continue };
        // A section's nearest viewport is the list's, not one of its own.
        assert_eq!(rt.scroll_max_f64(key), rt.scroll_max_f64("sidebar-scroll"), "{label}: {key} scrolls on its own");
        for e in els.iter().filter(|e| !e.exiting && e.path.starts_with(&format!("{}/", zone.path))) {
            assert!(
                e.rect[1] >= zone.rect[1] - 0.5 && e.rect[1] + e.rect[3] <= zone.rect[1] + zone.rect[3] + 0.5,
                "{label}: {key} {:?} cuts {:?} {:?} off",
                zone.rect,
                e.key,
                e.rect
            );
        }
    }
}

fn assert_footer_inset(label: &str, els: &[ElementInfo], peeking: bool) {
    let sb = find_el(els, "sidebar").rect;
    let pb = if peeking { 6.0 } else { 10.0 };
    for key in [
        "spaces",
        "spaces-strip",
        "spaces-trailing",
        "new-space-button",
        "appearance-button",
        "settings-button",
    ] {
        if let Some(el) = maybe_el(els, key) {
            assert!(
                el.rect[1] + el.rect[3] <= sb[1] + sb[3] - pb + 0.5,
                "{label}: {key} rect {:?} clips or loses {pb}pt bottom inset inside {:?}",
                el.rect,
                sb
            );
        } else if key == "spaces" {
            panic!("{label}: missing spaces footer");
        }
    }
}

// ---- Finding 1 & Follow-ups (F3, F4, F6, P1): Sidebar budgeting, dense overflow & downloads ----

#[test]
fn sidebar_footer_and_downloads_stay_inside_window_at_720x480_with_and_without_tray() {
    for scene in [
        "downloads",
        "downloads-air-fail",
        "downloads-air-done",
        "downloads-overflow",
        "small-downloads",
    ] {
        for with_tray in [false, true] {
            let mut rt = run_scene(scene, (720.0, 480.0), |s| {
                if with_tray {
                    let sp = s.b.active_space;
                    let tabs: Vec<_> = s.b.current().tabs.iter().take(2).copied().collect();
                    s.tab_selection.space = Some(sp);
                    s.tab_selection.tabs = tabs.into_iter().collect();
                }
            });
            let els = rt.elements();
            let spaces = find_el(&els, "spaces").rect;
            let tab_list = find_el(&els, "sidebar-scroll").rect;
            let dl_panel = find_el(&els, "downloads-panel");

            assert_footer_inset(&format!("{scene} tray={with_tray}"), &els, false);
            assert!(
                tab_list[3] >= 37.5,
                "{scene} (tray={with_tray}): the sidebar's list height {} too small to use",
                tab_list[3]
            );
            assert!(
                !rects_overlap(tab_list, dl_panel.rect),
                "{scene} (tray={with_tray}): the sidebar's list {:?} overlaps downloads {:?}",
                tab_list,
                dl_panel.rect
            );
            if with_tray {
                let tray = find_el(&els, "selection-tray").rect;
                assert!(dl_panel.rect[1] + dl_panel.rect[3] <= tray[1] + 0.5);
                assert!(tray[1] + tray[3] <= spaces[1] + 0.5);
            } else {
                assert!(dl_panel.rect[1] + dl_panel.rect[3] <= spaces[1] + 0.5);
            }

            // Compact summary card checks: role, focusable, +N count badge when >1, 3pt progress track.
            assert_eq!(dl_panel.role, "button", "{scene}: compact downloads summary must be a button");
            assert!(dl_panel.focusable, "{scene}: compact downloads summary must be focusable");
            let visible_count = rt.state.downloads.len();
            if visible_count > 1 {
                let badge = find_el(&els, "downloads-summary-count");
                assert_eq!(
                    badge.text.as_deref(),
                    Some(format!("+{}", visible_count - 1).as_str()),
                    "{scene}: expected +N badge on compact card"
                );
            }
            if let Some(track) = els
                .iter()
                .find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("download-track-")) && !e.exiting)
            {
                assert!(
                    (track.rect[3] - 3.0).abs() <= 0.25,
                    "{scene}: compact card progress track height {} must align with 3pt design guidance",
                    track.rect[3]
                );
            }

            // Clicking the compact downloads summary opens the full Downloads drawer.
            let mut t = 0.1;
            click_key(&mut rt, "downloads-panel", &mut t);
            assert!(
                rt.state.downloads_drawer.open,
                "{scene} (tray={with_tray}): clicking compact downloads summary must open full Downloads drawer"
            );
            press_key(&mut rt, Key::Escape, &mut t);
            assert!(!rt.state.downloads_drawer.open, "{scene}: Escape closes Downloads drawer");
        }
    }

    // Keyboard flow on compact summary card: Tab reaches downloads-panel, Enter opens drawer, Escape closes it.
    let mut rt = run_scene("downloads-overflow", (720.0, 480.0), |_| {});
    let mut t = 0.1;
    let mut reached = false;
    for _ in 0..60 {
        press_key(&mut rt, Key::Tab, &mut t);
        if rt.elements().iter().any(|e| e.key.as_deref() == Some("downloads-panel") && e.focused) {
            reached = true;
            break;
        }
    }
    assert!(reached, "Tab must reach compact downloads-panel");
    press_key(&mut rt, Key::Enter, &mut t);
    assert!(rt.state.downloads_drawer.open, "Enter on focused compact card must open Downloads drawer");
    press_key(&mut rt, Key::Escape, &mut t);
    assert!(!rt.state.downloads_drawer.open, "Escape must close Downloads drawer");

    // Single download on compact card omits +N badge.
    let rt = run_scene("downloads-overflow", (720.0, 480.0), |s| {
        s.downloads.truncate(1);
    });
    assert!(maybe_el(&rt.elements(), "downloads-summary-count").is_none());

    // Private Night at 720×480 with pins, downloads, and selection tray keeps footer inside window too.
    let rt = run_scene("downloads-private-fail", (720.0, 480.0), |s| {
        let sp = s.b.active_space;
        let t1 = s.b.new_tab(sp, "https://example.org/p1").unwrap();
        let t2 = s.b.new_tab(sp, "https://example.org/p2").unwrap();
        let _ = s.b.pin(t1);
        let _ = s.b.pin(t2);
        let regular: Vec<_> = s.b.current().tabs.iter().take(2).copied().collect();
        s.tab_selection.space = Some(sp);
        s.tab_selection.tabs = regular.into_iter().collect();
    });
    let els = rt.elements();
    assert_footer_inset("private-night 720x480", &els, false);
    let spaces = find_el(&els, "spaces").rect;
    let tray = find_el(&els, "selection-tray").rect;
    assert!(tray[1] + tray[3] <= spaces[1] + 0.5);

    // Desktop 1320×860 preserves the full 3-row grouped panel + Show all downloads footer.
    let rt = run_scene("downloads-overflow", (1320.0, 860.0), |_| {});
    let els = rt.elements();
    assert!(maybe_el(&els, "downloads-head").is_some());
    assert!(maybe_el(&els, "download-sep-1").is_some());
    assert!(maybe_el(&els, "download-sep-2").is_some());
    assert!(maybe_el(&els, "downloads-more").is_some());
    assert!(rt.scroll_max_f64("sidebar-scroll").map_or(0.0, |m| m.1) < 0.5, "at desktop height the sidebar's list fits");
    assert_footer_inset("desktop 1320x860", &els, false);
}

#[test]
fn dense_cramped_docked_and_peeking_sidebars_keep_footer_scroll_and_downloads_discoverable() {
    // 1. Dense states WITH downloads (docked & peeking, Air & Private Night) at 720×480:
    //    extension tiles (1-2 rows), multiple pin rows, kept tabs, folders, selection tray.
    for peeking in [false, true] {
        for (label, scenes, two_ext, two_pin, tray) in [
            ("markers+dl", &["markers-air", "downloads-overflow"][..], false, false, false),
            ("markers+dl+tray", &["markers-air", "downloads-overflow"][..], false, false, true),
            ("markers+dl+ext12+pins5+tray", &["markers-air", "downloads-overflow"][..], true, true, true),
            ("dl+ext12+pins5+tray", &["downloads-overflow"][..], true, true, true),
            ("private+dl+pins5+tray", &["downloads-private-fail"][..], false, true, true),
        ] {
            let mut rt = run_scenes(scenes, (720.0, 480.0), |s| {
                add_dense_sidebar_content(s, two_ext, two_pin, tray, peeking);
            });
            let els = rt.elements();
            let tag = format!("{label} peek={peeking}");
            assert_footer_inset(&tag, &els, peeking);
            let tl = find_el(&els, "sidebar-scroll").rect;
            assert!(tl[3] >= 37.5, "{tag}: the sidebar's list height {} too short", tl[3]);
            // Active downloads MUST remain discoverable with a focusable button & progress track even in peek mode without a toolbar!
            let dl = find_el(&els, "downloads-panel");
            assert_eq!(dl.role, "button", "{tag}: compact Downloads card must be a button");
            assert!(dl.focusable, "{tag}: compact Downloads card must be focusable");
            assert!(!rects_overlap(tl, dl.rect), "{tag}: the sidebar's list overlaps downloads");
            assert!(tl[3] >= 80.0, "{tag}: the sidebar's list {tl:?} too short to scroll");
            let scroll_max = rt.scroll_max_f64("sidebar-scroll").map(|m| m.1).unwrap_or(0.0);
            assert!(scroll_max > 0.5, "{tag}: a dense sidebar must scroll");
            assert_sections_whole(&tag, &rt);
            // Clicking the compact card in BOTH docked and peeking mode opens the Downloads drawer.
            let mut t = 0.1;
            click_key(&mut rt, "downloads-panel", &mut t);
            assert!(rt.state.downloads_drawer.open, "{tag}: clicking compact card must open Downloads drawer");
        }
    }

    // 2. Dense states WITHOUT downloads (P1): footer with full bottom inset stays inside window!
    for peeking in [false, true] {
        for (label, scenes) in [
            ("nodl+ext12+pins5+tray", &[][..]),
            ("nodl+markers+ext12+pins5+tray", &["markers-air"][..]),
        ] {
            let rt = run_scenes(scenes, (720.0, 480.0), |s| {
                add_dense_sidebar_content(s, true, true, true, peeking);
            });
            let els = rt.elements();
            let tag = format!("{label} peek={peeking}");
            assert_footer_inset(&tag, &els, peeking);
            let tl = find_el(&els, "sidebar-scroll").rect;
            let tray = find_el(&els, "selection-tray").rect;
            let spaces = find_el(&els, "spaces").rect;
            assert!(tl[3] >= 37.5, "{tag}: the sidebar's list height {} too short", tl[3]);
            assert!(tl[1] + tl[3] <= tray[1] + 0.5);
            assert!(tray[1] + tray[3] <= spaces[1] + 0.5);
            let scroll_max = rt.scroll_max_f64("sidebar-scroll").map(|m| m.1).unwrap_or(0.0);
            assert!(scroll_max > 0.5, "{tag}: a dense sidebar without downloads must scroll");
        }
    }
}

#[test]
fn downloads_panel_sizing_is_monotonic_non_greedy_and_handles_impossible_budget_fallback() {
    // Pure unit checks for fallback & zero-row semantics (catches M08 and dead-branch bugs).
    assert_eq!(grouped_panel_height(0, 3), 0.0);
    assert_eq!(panel_mode(480.0, COMPACT_SUMMARY_H - 1.0, 3), PanelMode::Hidden);
    assert_eq!(panel_mode(480.0, COMPACT_SUMMARY_H, 3), PanelMode::CompactSummary);
    assert_eq!(panel_mode(480.0, 0.0, 3), PanelMode::Hidden);

    // Impossible viewport height for downloads (280pt tall with tray): compact card cleanly hides rather than pushing footer off-screen.
    let rt = run_scene("downloads-overflow", (720.0, 280.0), |s| {
        let sp = s.b.active_space;
        let tabs: Vec<_> = s.b.current().tabs.iter().take(2).copied().collect();
        s.tab_selection.space = Some(sp);
        s.tab_selection.tabs = tabs.into_iter().collect();
    });
    let els = rt.elements();
    assert!(maybe_el(&els, "downloads").is_none(), "impossible height must fall back to Hidden");
    assert_footer_inset("impossible-height 720x280", &els, false);

    // Monotonicity sweep across 480..1000 including 559/560/561 (F4: zero oscillation, non-greedy).
    let heights = [480.0, 500.0, 520.0, 540.0, 559.0, 560.0, 561.0, 580.0, 599.0, 600.0, 620.0, 640.0, 680.0, 720.0, 759.0, 760.0, 860.0];
    for (label, scenes, with_tray) in [
        ("dl6/plain", &["downloads-overflow"][..], false),
        ("dl6/tray", &["downloads-overflow"][..], true),
        ("markers+dl6/plain", &["markers-air", "downloads-overflow"][..], false),
        ("markers+dl6/tray", &["markers-air", "downloads-overflow"][..], true),
    ] {
        let mut prev_rank = 0usize;
        for &h in &heights {
            let rt = run_scenes(scenes, (900.0, h), |s| {
                if with_tray {
                    let sp = s.b.active_space;
                    let tabs: Vec<_> = s.b.current().tabs.iter().take(2).copied().collect();
                    s.tab_selection.space = Some(sp);
                    s.tab_selection.tabs = tabs.into_iter().collect();
                }
            });
            let els = rt.elements();
            assert_footer_inset(&format!("{label} h={h}"), &els, false);
            let rank = if maybe_el(&els, "downloads").is_none() {
                0
            } else if maybe_el(&els, "downloads-head").is_none() {
                1
            } else {
                2 + els
                    .iter()
                    .filter(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("download-sep-")))
                    .count()
            };
            assert!(
                rank >= prev_rank,
                "{label}: downloads mode regressed at h={h} (rank {rank} < prev {prev_rank})"
            );
            assert!(rank >= 1, "{label} at h={h}: downloads disappeared");
            if rank >= 2 {
                // The room the panel leaves the list (its viewport keeps to whole rows of it).
                let tl = find_el(&els, "sidebar-scroll").rect;
                let min_tl = if maybe_el(&els, "kept-zone").is_none() && maybe_el(&els, "regular-folders").is_none() {
                    48.0
                } else {
                    37.5
                };
                assert!(
                    tl[3] >= min_tl,
                    "{label} at h={h}: grouped panel greedily crushed tab-list to {}pt (min {min_tl}pt)",
                    tl[3]
                );
            }
            assert_sections_whole(&format!("{label} at h={h}"), &rt);
            prev_rank = rank;
        }
    }

    // M06 regression: kept tabs + folders MUST count against the grouped budget at 600pt tall
    // (where without kept+folders downloads would expand to Grouped(1), with kept+folders it stays CompactSummary).
    let rt_plain = run_scene("downloads-overflow", (900.0, 560.0), |_| {});
    let rt_markers = run_scenes(&["markers-air", "downloads-overflow"], (900.0, 560.0), |_| {});
    assert!(
        maybe_el(&rt_plain.elements(), "downloads-head").is_some(),
        "plain 560pt sidebar should fit Grouped(1)"
    );
    assert!(
        maybe_el(&rt_markers.elements(), "downloads-head").is_none(),
        "kept tabs + folders at 560pt must reserve height so downloads stays CompactSummary"
    );
}

// ---- Finding 2 & Follow-ups (F5, F6, P2, P3): Responsive History -------------------------------

#[test]
fn history_split_and_single_pane_keep_all_controls_unclipped_across_widths() {
    // 1. Adjacent 410pt breakpoint checks (catches M12, M13, M14).
    let rt_below = run_scene("history-split", (1084.0, 480.0), |_| {}); // pane_w = 408 < 410
    let els_below = rt_below.elements();
    let root_below = find_el(&els_below, "history-root").rect;
    assert!(root_below[2] < 410.0 && root_below[2] >= 400.0, "expected pane ~408pt, got {}", root_below[2]);
    assert!(maybe_el(&els_below, "history-filters-btn").is_some(), "408pt pane must stack toolbar");

    let rt_above = run_scene("history-split", (1092.0, 480.0), |_| {}); // pane_w = 412 >= 410
    let els_above = rt_above.elements();
    let root_above = find_el(&els_above, "history-root").rect;
    assert!(root_above[2] >= 410.0 && root_above[2] <= 420.0, "expected pane ~412pt, got {}", root_above[2]);
    assert!(maybe_el(&els_above, "history-filters-btn").is_none(), "412pt pane must keep inline dropdowns");
    assert!(maybe_el(&els_above, "history-date-btn").is_some());
    assert!(maybe_el(&els_above, "history-sort-btn").is_some());
    assert!(maybe_el(&els_above, "history-group-btn").is_some());

    // 2. Narrow side-by-side splits (720×480 = 226pt pane, 800×520 = 266pt pane):
    //    both axes (X & Y), Filters count badge (0, 1, 2, 3 -> catches M19), keyboard nav in
    //    Filters (Down/Up/Tab/Enter/Escape), narrow by-website select headings, and ALL 4 dialogs.
    for size in [(720.0, 480.0), (800.0, 520.0)] {
        // Default filters -> no count badge.
        let mut rt = run_scene("history-split", size, |_| {});
        let mut t = 0.1;
        assert!(maybe_el(&rt.elements(), "history-filters-count").is_none());

        // Keyboard flow in Filters menu: open with Enter on filters button, navigate options with Down/Tab, pick with Enter, and Escape closes.
        let mut reached = false;
        for _ in 0..80 {
            press_key(&mut rt, Key::Tab, &mut t);
            if rt.elements().iter().any(|e| e.key.as_deref() == Some("history-filters-btn") && e.focused) {
                reached = true;
                break;
            }
        }
        assert!(reached, "{size:?}: Tab must reach history-filters-btn");
        press_key(&mut rt, Key::Enter, &mut t);
        assert_eq!(rt.state.history_ui.open_menu, Some(ToolbarMenu::Filters));
        // Opening via keyboard focuses the first menu option immediately; Down moves to "Today".
        assert_eq!(
            rt.elements().iter().find(|e| e.focused).and_then(|e| e.key.as_deref()),
            Some("history-date-opt-All dates")
        );
        press_key(&mut rt, Key::Down, &mut t);
        assert_eq!(
            rt.elements().iter().find(|e| e.focused).and_then(|e| e.key.as_deref()),
            Some("history-date-opt-Today")
        );
        press_key(&mut rt, Key::Enter, &mut t);
        assert_eq!(rt.state.history_ui.date, DateFilter::Today);
        assert_eq!(rt.state.history_ui.open_menu, None);
        // Count badge now shows "1".
        let badge_txt = rt
            .elements()
            .iter()
            .find(|e| e.path.contains("history-filters-count") && e.text.is_some())
            .and_then(|e| e.text.clone());
        assert_eq!(badge_txt.as_deref(), Some("1"));
        // Reopen with Enter, navigate with Tab, then Escape closes it cleanly.
        press_key(&mut rt, Key::Enter, &mut t);
        assert_eq!(rt.state.history_ui.open_menu, Some(ToolbarMenu::Filters));
        press_key(&mut rt, Key::Tab, &mut t);
        assert!(
            rt.elements()
                .iter()
                .find(|e| e.focused)
                .and_then(|e| e.key.as_deref())
                .is_some_and(|k| k.contains("-opt-")),
            "{size:?}: Tab inside open Filters menu must step across menu options"
        );
        press_key(&mut rt, Key::Escape, &mut t);
        assert_eq!(rt.state.history_ui.open_menu, None);

        // Now test with all 3 longest filter values active (badge = "3").
        let mut rt = run_scene("history-split", size, |s| {
            s.history_ui.date = DateFilter::Custom;
            s.history_ui.sort = HistorySort::MostVisited;
            s.history_ui.group = HistoryGroup::ByWebsite;
        });
        let mut t = 0.1;
        let els = rt.elements();
        let root = find_el(&els, "history-root").rect;
        let badge = find_el(&els, "history-header-badge").rect;
        let search = find_el(&els, "history-search-box").rect;
        let clear = find_el(&els, "history-clear-btn").rect;
        let filters = find_el(&els, "history-filters-btn").rect;
        let select = find_el(&els, "history-select-btn").rect;
        let from_in = find_el(&els, "history-from-input").rect;
        let to_in = find_el(&els, "history-to-input").rect;
        let count_txt = els
            .iter()
            .find(|e| e.path.contains("history-filters-count") && e.text.is_some())
            .and_then(|e| e.text.clone());
        assert_eq!(count_txt.as_deref(), Some("3"));

        assert!(search[1] >= badge[1] + badge[3] - 0.5);
        for (name, r) in [
            ("badge", badge),
            ("search", search),
            ("clear", clear),
            ("filters", filters),
            ("select", select),
            ("from", from_in),
            ("to", to_in),
        ] {
            assert_inside(&format!("{size:?} {name}"), root, r);
        }
        assert!(!rects_overlap(filters, select));
        assert!(!rects_overlap(badge, clear));

        // Open Filters menu and verify Date, Sort, Group options & BOTH X/Y bounds.
        click_key(&mut rt, "history-filters-btn", &mut t);
        let els = rt.elements();
        let menu = find_el(&els, "history-toolbar-menu").rect;
        assert_inside(&format!("{size:?} filters-menu"), root, menu);
        assert!(maybe_el(&els, "history-date-opt-Last 7 days").is_some());
        assert!(maybe_el(&els, "history-sort-opt-A–Z").is_some());
        assert!(maybe_el(&els, "history-group-opt-By date").is_some());
        click_key(&mut rt, "history-sort-opt-A–Z", &mut t);
        assert_eq!(rt.state.history_ui.sort, HistorySort::AZ);
        assert_eq!(rt.state.history_ui.open_menu, None);

        // Select mode with ByWebsite: narrow by-site headings must stay legible (>= 90pt wide) beside page count, not truncated to "github.c…".
        click_key(&mut rt, "history-select-btn", &mut t);
        click_key(&mut rt, "history-select-all", &mut t);
        let els = rt.elements();
        let done_btn = find_el(&els, "history-select-btn");
        assert_eq!(done_btn.label.as_deref(), Some("Done"));
        assert_inside(&format!("{size:?} done"), root, done_btn.rect);
        for key in ["history-select-all", "history-bulk-remove", "history-bulk-keep"] {
            assert_inside(&format!("{size:?} {key}"), root, find_el(&els, key).rect);
        }
        assert!(!rects_overlap(
            find_el(&els, "history-bulk-remove").rect,
            find_el(&els, "history-bulk-keep").rect
        ));
        if let Some(gh) = els.iter().find(|e| {
            !e.exiting && e.path.contains("history-group-") && e.text.as_deref() == Some("github.com")
        }) {
            if let Some(ts) = gh.text_size {
                assert!(
                    gh.rect[2] + 1.0 >= ts[0],
                    "{size:?}: by-website heading 'github.com' truncated to {}pt (needs {}pt)",
                    gh.rect[2],
                    ts[0]
                );
            }
        }

        // Test ALL 4 dialogs inside the narrow pane on BOTH X and Y axes.
        // Dialog 1: ConfirmRemove
        click_key(&mut rt, "history-bulk-remove", &mut t);
        let els = rt.elements();
        assert_inside(&format!("{size:?} confirm-remove"), root, find_el(&els, "history-modal").rect);
        assert_inside(&format!("{size:?} confirm-remove cancel"), root, find_el(&els, "history-modal-cancel").rect);
        assert_inside(&format!("{size:?} confirm-remove ok"), root, find_el(&els, "history-confirm-remove").rect);
        click_key(&mut rt, "history-modal-cancel", &mut t);

        // Dialog 2: KeepInSpace -> Dialog 3: NewSpace
        click_key(&mut rt, "history-bulk-keep", &mut t);
        let els = rt.elements();
        assert_inside(&format!("{size:?} keep-in-space"), root, find_el(&els, "history-modal").rect);
        assert_inside(&format!("{size:?} keep cancel"), root, find_el(&els, "history-modal-cancel").rect);
        click_key(&mut rt, "history-keep-new-space", &mut t);
        let els = rt.elements();
        assert_inside(&format!("{size:?} new-space"), root, find_el(&els, "history-modal").rect);
        assert_inside(&format!("{size:?} new-space input"), root, find_el(&els, "history-new-space-input").rect);
        assert_inside(&format!("{size:?} new-space submit"), root, find_el(&els, "history-new-space-submit").rect);
        click_key(&mut rt, "history-modal-cancel", &mut t);

        // Dialog 4: ClearHistory + range list open
        click_key(&mut rt, "history-clear-btn", &mut t);
        click_key(&mut rt, "history-clear-range-btn", &mut t);
        let els = rt.elements();
        assert_inside(&format!("{size:?} clear-modal"), root, find_el(&els, "history-modal").rect);
        assert_inside(&format!("{size:?} clear-range-list"), root, find_el(&els, "history-clear-range-list").rect);
        assert_inside(&format!("{size:?} clear cancel"), root, find_el(&els, "history-modal-cancel").rect);
        assert_inside(&format!("{size:?} clear confirm"), root, find_el(&els, "history-clear-confirm").rect);
    }

    // 3. Short stacked (top/bottom) split at 720×480 (~228pt tall History pane, P2 & P3):
    //    all menus + all options + all 4 dialogs + buttons stay inside the 228pt pane,
    //    Sort & Group anchor directly under their buttons, and history-list stays >= 80pt tall.
    let mut rt = run_scene("history-split", (720.0, 480.0), |s| {
        s.run(Action::FlipSplit, &mut rune::Tx::default());
        s.history_ui.date = DateFilter::Custom;
        s.history_ui.sort = HistorySort::MostVisited;
        s.history_ui.group = HistoryGroup::ByWebsite;
    });
    let mut t = 0.1;
    let els = rt.elements();
    let root = find_el(&els, "history-root").rect;
    assert!(root[3] <= 240.0, "expected short stacked pane ~228pt, got {}", root[3]);
    // Check Date, Sort, Group menu anchoring & complete visibility of all options inside 228pt pane.
    for (btn, expect_opt) in [
        ("history-date-btn", "history-date-opt-Custom range"),
        ("history-sort-btn", "history-sort-opt-A–Z"),
        ("history-group-btn", "history-group-opt-By website"),
    ] {
        click_key(&mut rt, btn, &mut t);
        let els = rt.elements();
        let b = find_el(&els, btn).rect;
        let menu = find_el(&els, "history-toolbar-menu").rect;
        let opt = find_el(&els, expect_opt).rect;
        assert_inside(&format!("stacked-480 {btn} menu"), root, menu);
        assert_inside(&format!("stacked-480 {btn} opt"), menu, opt);
        assert_inside(&format!("stacked-480 {btn} opt in root"), root, opt);
        assert!(
            (menu[0] - b[0]).abs() <= 4.0,
            "stacked-480 {btn}: menu x={} must anchor directly under button x={}",
            menu[0],
            b[0]
        );
        press_key(&mut rt, Key::Escape, &mut t);
        assert_eq!(rt.state.history_ui.open_menu, None);
    }
    // Check bulk select + list height >= 80pt + KeepInSpace & ClearHistory+range dialogs inside 228pt pane.
    click_key(&mut rt, "history-select-btn", &mut t);
    click_key(&mut rt, "history-select-all", &mut t);
    let els = rt.elements();
    let list = find_el(&els, "history-list").rect;
    assert!(list[3] >= 80.0, "stacked-480 history-list height {}pt crushed below 80pt", list[3]);

    click_key(&mut rt, "history-bulk-keep", &mut t);
    let els = rt.elements();
    assert_inside("stacked-480 keep modal", root, find_el(&els, "history-modal").rect);
    assert_inside("stacked-480 keep cancel", root, find_el(&els, "history-modal-cancel").rect);
    assert_inside("stacked-480 keep new-space", root, find_el(&els, "history-keep-new-space").rect);
    press_key(&mut rt, Key::Escape, &mut t);

    click_key(&mut rt, "history-clear-btn", &mut t);
    click_key(&mut rt, "history-clear-range-btn", &mut t);
    let els = rt.elements();
    assert_inside("stacked-480 clear modal", root, find_el(&els, "history-modal").rect);
    assert_inside("stacked-480 clear range list", root, find_el(&els, "history-clear-range-list").rect);
    assert_inside("stacked-480 clear cancel", root, find_el(&els, "history-modal-cancel").rect);
    assert_inside("stacked-480 clear confirm", root, find_el(&els, "history-clear-confirm").rect);
    for opt_lbl in ["Last hour", "Today", "Last 7 days", "All history"] {
        assert_inside(
            &format!("stacked-480 clear opt {opt_lbl}"),
            root,
            find_el(&els, &format!("history-clear-opt-{opt_lbl}")).rect,
        );
    }

    // 4. Desktop & wide inline panes keep separate Date/Sort/Group anchored under their buttons.
    for (scene, size) in [
        ("history", (1320.0, 860.0)),
        ("history-split", (1320.0, 860.0)),
        ("history", (720.0, 480.0)),
    ] {
        let mut rt = run_scene(scene, size, |s| {
            s.history_ui.date = DateFilter::Custom;
            s.history_ui.sort = HistorySort::MostVisited;
            s.history_ui.group = HistoryGroup::ByWebsite;
        });
        let mut t = 0.1;
        let els = rt.elements();
        let root = find_el(&els, "history-root").rect;
        let date = find_el(&els, "history-date-btn").rect;
        let sort = find_el(&els, "history-sort-btn").rect;
        let group = find_el(&els, "history-group-btn").rect;
        let select = find_el(&els, "history-select-btn").rect;
        let clear = find_el(&els, "history-clear-btn").rect;
        for (name, r) in [
            ("date", date),
            ("sort", sort),
            ("group", group),
            ("select", select),
            ("clear", clear),
        ] {
            assert_inside(&format!("{scene} {size:?} {name}"), root, r);
        }
        assert!(!rects_overlap(date, sort));
        assert!(!rects_overlap(sort, group));
        assert!(!rects_overlap(group, select));
        for btn in ["history-sort-btn", "history-group-btn"] {
            click_key(&mut rt, btn, &mut t);
            let els = rt.elements();
            let b = find_el(&els, btn).rect;
            let menu = find_el(&els, "history-toolbar-menu").rect;
            assert!(
                (menu[0] - b[0]).abs() <= 4.0,
                "{scene} {size:?} {btn}: menu x={} off from button x={}",
                menu[0],
                b[0]
            );
            press_key(&mut rt, Key::Escape, &mut t);
        }
    }

    // 5. Frame-0 single-card width propagation (catches M27 when s.slot is None on the first frame).
    let mut s = State::demo();
    let (_, setup) = SCENES.iter().find(|(n, _)| *n == "history").unwrap();
    setup(&mut s);
    s.slot = None;
    s.history_ui.card_size.set([1040.0, 840.0]);
    INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(spec()).headless_runtime((640.0, 480.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(
        maybe_el(&rt.elements(), "history-filters-btn").is_some(),
        "frame 0 single-card History at 640x480 (380pt card) must receive card_w from single_card"
    );
}

// ---- Finding 3 & Follow-ups (F5 M22, F6, P4): Settings Extensions heading & narrow rows --------

#[test]
fn settings_extensions_heading_never_overlaps_buttons_across_breakpoint() {
    for (scene, is_private) in [("settings-extensions", false), ("settings-private", true)] {
        for (size, expect_stacked) in [
            ((720.0, 480.0), true),   // compact nav, inner ~408pt < 600
            ((930.0, 640.0), false),  // just below 680pt nav breakpoint, inner ~618pt >= 600
            ((940.0, 640.0), true),   // just above 680pt nav breakpoint, side nav shrinks inner to ~379pt < 600
            ((960.0, 640.0), true),   // side nav inner ~399pt < 600
            ((1014.0, 640.0), true),  // inner ~453pt: three chips no longer fit beside the heading
            ((1156.0, 640.0), true),  // adjacent below the 600pt inner threshold (inner ~595pt)
            ((1166.0, 640.0), false), // adjacent above it (inner ~605pt)
            ((1320.0, 860.0), false), // desktop full card (inner 648pt)
        ] {
            let rt = run_scene(scene, size, |s| {
                if is_private {
                    s.settings.section = SettingsSection::Extensions;
                }
            });
            let els = rt.elements();
            let card = find_el(&els, "settings-card-chrome-extensions").rect;
            let toolbar_btn = find_el(&els, "settings-ext-devmode").rect;
            let manage_btn = find_el(&els, "settings-ext-store").rect;
            let keys_btn = find_el(&els, "settings-ext-shortcuts").rect;
            assert_inside_x(&format!("{scene} {size:?} keys_btn"), card, keys_btn);
            assert!(!rects_overlap(heading_rect_of(&els), keys_btn) && !rects_overlap(keys_btn, manage_btn) && !rects_overlap(keys_btn, toolbar_btn));
            let heading = els
                .iter()
                .find(|e| e.text.as_deref() == Some("EXTENSIONS") && !e.exiting && e.path.contains("settings-chrome-ext-head"))
                .unwrap_or_else(|| panic!("{scene} {size:?}: missing EXTENSIONS heading"));

            if let Some(ts) = heading.text_size {
                assert!(
                    heading.rect[2] + 1.0 >= ts[0],
                    "{scene} {size:?}: EXTENSIONS squeezed to {}pt (needs {}pt)",
                    heading.rect[2],
                    ts[0]
                );
            }
            assert_inside_x(&format!("{scene} {size:?} heading"), card, heading.rect);
            assert_inside_x(&format!("{scene} {size:?} toolbar_btn"), card, toolbar_btn);
            assert_inside_x(&format!("{scene} {size:?} manage_btn"), card, manage_btn);
            assert!(!rects_overlap(heading.rect, toolbar_btn));
            assert!(!rects_overlap(heading.rect, manage_btn));
            assert!(!rects_overlap(toolbar_btn, manage_btn));
            if expect_stacked {
                assert!(
                    heading.rect[1] + heading.rect[3] <= toolbar_btn[1] + 0.5,
                    "{scene} {size:?}: expected stacked heading {:?} above {:?}",
                    heading.rect,
                    toolbar_btn
                );
            } else {
                assert!(
                    (heading.rect[1] - toolbar_btn[1]).abs() < 20.0,
                    "{scene} {size:?}: expected inline heading {:?} beside {:?}",
                    heading.rect,
                    toolbar_btn
                );
            }

            // P4 check: extension names must NOT truncate to ~5 letters between 940 and 1012px wide.
            if !is_private {
                for ext_name in ["Bitwarden", "uBlock Origin", "Reader"] {
                    if let Some(name_el) = els.iter().find(|e| {
                        !e.exiting
                            && e.path.contains("settings-card-chrome-extensions")
                            && e.text.as_deref() == Some(ext_name)
                    }) {
                        if let Some(ts) = name_el.text_size {
                            assert!(
                                name_el.rect[2] + 1.0 >= ts[0],
                                "{scene} {size:?}: extension name '{ext_name}' truncated to {}pt (needs {}pt)",
                                name_el.rect[2],
                                ts[0]
                            );
                        }
                    }
                }
            }
        }
    }

    // Frame-0 single-card Settings width propagation (catches M27 for Settings).
    let mut s = State::demo();
    let (_, setup) = SCENES.iter().find(|(n, _)| *n == "settings-extensions").unwrap();
    setup(&mut s);
    s.slot = None;
    INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(spec()).headless_runtime((720.0, 480.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let els = rt.elements();
    assert!(
        maybe_el(&els, "settings-nav-compact").is_some(),
        "frame 0 single-card Settings at 720x480 must use compact nav via width_override"
    );
}

// ---- Finding 4 & Follow-ups (F5 M26): Consolidated EXTENSIONS & MODS in bar-settings -----------

#[test]
fn bar_settings_has_single_extensions_and_mods_section_unique_keys_and_working_keyboard_filter() {
    // M26 regression: repeated group heading keys receive unique occurrence suffixes.
    let (d0, h0) = lointain::bar::group_heading_keys("EXTENSIONS & MODS", 0);
    let (d1, h1) = lointain::bar::group_heading_keys("EXTENSIONS & MODS", 1);
    assert_eq!(d0, "group-div-EXTENSIONS & MODS");
    assert_eq!(h0, "group-EXTENSIONS & MODS");
    assert_ne!(d0, d1, "repeated group divider key must carry occurrence suffix");
    assert_ne!(h0, h1, "repeated group heading key must carry occurrence suffix");

    for size in [(1320.0, 860.0), (720.0, 480.0)] {
        let rt = run_scene("bar-settings", size, |_| {});
        let els = rt.elements();

        let ext_heads: Vec<_> = els
            .iter()
            .filter(|e| e.text.as_deref() == Some("EXTENSIONS & MODS") && !e.exiting)
            .collect();
        assert_eq!(ext_heads.len(), 1);

        let dups: Vec<_> = els
            .iter()
            .filter_map(|e| e.key.as_deref())
            .filter(|k| k.contains("#dup"))
            .collect();
        assert!(dups.is_empty(), "{size:?}: duplicate sibling keys found: {:?}", dups);
    }

    let mut rt = run_scene("bar-settings", (1320.0, 860.0), |_| {});
    let mut t = 0.1;

    // 1. Filter for "pinned" -> Enter enters SettingEdit("sidebar.pinned_extensions").
    type_text(&mut rt, "pinned", &mut t);
    press_key(&mut rt, Key::Enter, &mut t);
    assert_eq!(
        rt.state.bar.scope,
        Some(BarScope::Command(CommandScope::SettingEdit("sidebar.pinned_extensions")))
    );

    // Esc pops back to Settings scope.
    press_key(&mut rt, Key::Escape, &mut t);
    assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::Settings)));

    // 2. Filter for "luau" -> Enter toggles `mods.enabled`.
    let before_mods = rt.state.config.mods.enabled;
    type_text(&mut rt, "luau", &mut t);
    press_key(&mut rt, Key::Enter, &mut t);
    assert_eq!(rt.state.config.mods.enabled, !before_mods);

    // 3. Reopen bar-settings and filter for "unpacked" -> Enter opens SettingEdit("extensions").
    let mut rt = run_scene("bar-settings", (1320.0, 860.0), |_| {});
    let mut t = 0.1;
    type_text(&mut rt, "unpacked", &mut t);
    press_key(&mut rt, Key::Enter, &mut t);
    assert_eq!(
        rt.state.bar.scope,
        Some(BarScope::Command(CommandScope::SettingEdit("extensions")))
    );
}
