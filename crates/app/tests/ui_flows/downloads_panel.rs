//! The Downloads panel under the sidebar's tabs, and how the sidebar shares its height: the panel
//! shrinks to a compact card and then goes, the list keeps room to scroll, and the Spaces footer and
//! selection tray stay inside the window, docked and peeking.

use crate::common::*;
use lointain::downloads::{COMPACT_SUMMARY_H, PanelMode, grouped_panel_height, panel_mode};
use lointain::extensions::Extension;
use lointain::state::State;
use rune::{ElementInfo, Key, Runtime};

fn add_dense_sidebar_content(s: &mut State, two_ext_rows: bool, two_pin_rows: bool, with_tray: bool) {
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
}

fn peek(s: &mut State) {
    s.sidebar = false;
    s.sidebar_shown = 0.0;
    s.peek.show_sticky();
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
        "settings-button",
    ] {
        let el = find_el(els, key);
        assert!(
            el.rect[1] + el.rect[3] <= sb[1] + sb[3] - pb + 0.5,
            "{label}: {key} rect {:?} clips or loses {pb}pt bottom inset inside {:?}",
            el.rect,
            sb
        );
    }
}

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
            if matches!(scene, "downloads" | "downloads-overflow" | "small-downloads") {
                let track = els
                    .iter()
                    .find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("download-track-")) && !e.exiting)
                    .unwrap_or_else(|| panic!("{scene}: active download scene must render a progress track"));
                assert!(
                    (track.rect[3] - 3.0).abs() <= 0.25,
                    "{scene}: compact card progress track height {} must align with 3pt design guidance",
                    track.rect[3]
                );
            }

            // Clicking the compact downloads summary opens the full Downloads drawer.
            let mut t = 0.1;
            click_key_at(&mut rt, "downloads-panel", &mut t);
            assert!(
                rt.state.downloads_drawer.open,
                "{scene} (tray={with_tray}): clicking compact downloads summary must open full Downloads drawer"
            );
            press_key_at(&mut rt, Key::Escape, &mut t);
            assert!(!rt.state.downloads_drawer.open, "{scene}: Escape closes Downloads drawer");
        }
    }

    // Keyboard flow on compact summary card: Tab reaches downloads-panel, Enter opens drawer, Escape closes it.
    let mut rt = run_scene("downloads-overflow", (720.0, 480.0), |_| {});
    let mut t = 0.1;
    let mut reached = false;
    for _ in 0..60 {
        press_key_at(&mut rt, Key::Tab, &mut t);
        if rt.elements().iter().any(|e| e.key.as_deref() == Some("downloads-panel") && e.focused) {
            reached = true;
            break;
        }
    }
    assert!(reached, "Tab must reach compact downloads-panel");
    press_key_at(&mut rt, Key::Enter, &mut t);
    assert!(rt.state.downloads_drawer.open, "Enter on focused compact card must open Downloads drawer");
    press_key_at(&mut rt, Key::Escape, &mut t);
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
                add_dense_sidebar_content(s, two_ext, two_pin, tray);
                if peeking {
                    peek(s);
                }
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
            click_key_at(&mut rt, "downloads-panel", &mut t);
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
                add_dense_sidebar_content(s, true, true, true);
                if peeking {
                    peek(s);
                }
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
    assert_eq!(grouped_panel_height(0, 3, 1.0), 0.0);
    assert_eq!(panel_mode(480.0, COMPACT_SUMMARY_H - 1.0, 3, 1.0), PanelMode::Hidden);
    assert_eq!(panel_mode(480.0, COMPACT_SUMMARY_H, 3, 1.0), PanelMode::CompactSummary);
    assert_eq!(panel_mode(480.0, 0.0, 3, 1.0), PanelMode::Hidden);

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
