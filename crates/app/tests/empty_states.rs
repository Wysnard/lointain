//! Scoped regression tests for native empty states (study 13):
//! - Empty Spaces naturally reuse the existing Start screen (and Private Night Start in Private).
//! - Expanded empty folders show the subtle "Drag tabs here" hint and accept real pointer drops
//!   (single tab, multi-tab selection, and History entries for Kept folders) with Undo.
//! - Non-matching History search offers "Clear search", preserving true empty vs filtered states
//!   and keeping date-filter "Reset filters" intact.

use lointain::drag::{Drag, Spot};
use lointain::history::seed_demo_scene;
use lointain::state::State;
use lointain_core::Section;
use lointain_core::history::{DateFilter, HistoryGroup, HistorySort};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime, TextEdit};

fn runtime_with(tweak: impl FnOnce(&mut State)) -> Runtime<State> {
    let mut s = State::demo();
    s.bar_inline = true;
    tweak(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime(lointain::WINDOW, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0);
    rt
}

fn settle(rt: &mut Runtime<State>, t: &mut f64) {
    for _ in 0..4 {
        *t += 0.25;
        rt.frame(*t);
    }
}

fn all_texts(rt: &Runtime<State>) -> Vec<String> {
    rt.elements()
        .iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.text.clone())
        .collect()
}

fn click_key(rt: &mut Runtime<State>, key: &str, t: &mut f64) {
    assert!(rt.presented(key).is_some(), "missing element key {key:?}");
    rt.click(key);
    settle(rt, t);
}

fn press_cmd(rt: &mut Runtime<State>, ch: char, t: &mut f64) {
    rt.key(KeyEvent {
        key: Key::Command(ch),
        mods: Mods {
            cmd: true,
            ..Default::default()
        },
    });
    settle(rt, t);
}

#[test]
fn closing_last_tab_and_switching_to_empty_space_reuse_existing_start_screen() {
    let mut rt = runtime_with(|s| {
        // Leave Personal Space with exactly one open regular tab so Cmd+W naturally empties it.
        let sp = s.b.active_space;
        let ids: Vec<_> = s.b.current().tabs.clone();
        for &id in ids.iter().skip(1) {
            let _ = s.b.close_tab(id);
        }
        let pins: Vec<_> = s.b.current().pinned.clone();
        for id in pins {
            let _ = s.b.close_tab(id);
        }
        let kept: Vec<_> = s.b.current().kept.clone();
        for id in kept {
            let _ = s.b.close_tab(id);
        }
        if let Some(&first) = s.b.space(sp).and_then(|space| space.tabs.first()) {
            let _ = s.b.select_tab(first);
        }
    });
    let mut t = 1.0;

    assert!(rt.state.b.current().active.is_some());
    assert!(rt.presented("start-content").is_none());

    // Close the last tab via Cmd+W -> naturally shows existing Air Start screen.
    press_cmd(&mut rt, 'w', &mut t);
    assert_eq!(rt.state.b.current().active, None);
    assert!(rt.presented("start-content").is_some(), "empty Space must reuse existing Start screen");
    assert!(rt.presented("start-go").is_some(), "Start screen Go anywhere control must be present");
    assert!(rt.presented("start-horizon").is_some(), "Air Start screen horizon must be present");

    // Clicking "Go anywhere" on the empty Space Start screen opens the command bar.
    click_key(&mut rt, "start-go", &mut t);
    assert!(rt.state.bar.open, "Start screen Go anywhere must open command bar");
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    settle(&mut rt, &mut t);
    assert!(!rt.state.bar.open);

    // Switching to an already-empty Space also naturally reuses Start.
    let reading = rt.state.b.spaces[2].id;
    rt.update(|s, _| s.switch_space(reading));
    settle(&mut rt, &mut t);
    assert_eq!(rt.state.b.current().active, None);
    assert!(rt.presented("start-content").is_some());
    assert!(all_texts(&rt).iter().any(|x| x == "Reading"));

    // Opening an empty Private Space naturally reuses Private Night Start (no Air horizon).
    rt.update(|s, _| s.open_private());
    settle(&mut rt, &mut t);
    assert!(rt.state.b.in_private());
    assert_eq!(rt.state.b.current().active, None);
    assert!(rt.presented("private-badge").is_some(), "empty Private Space must reuse Private Night Start");
    assert!(rt.presented("start-horizon").is_none(), "Private Night Start must not paint Air horizon");
}

#[test]
fn expanded_empty_folder_shows_drag_tabs_here_and_accepts_pointer_drop_with_undo() {
    let mut fid_out = None;
    let mut drag_tab_out = None;
    let mut rt = runtime_with(|s| {
        let sp = s.b.active_space;
        // Create an expanded empty Kept folder.
        let fid = s.b.create_folder(sp, "Italy trip", Section::Kept, &[]).unwrap();
        fid_out = Some(fid);
        drag_tab_out = s.b.current().tabs.first().copied();
    });
    let fid = fid_out.unwrap();
    let drag_tab = drag_tab_out.unwrap();
    let mut t = 1.0;

    let empty_key = format!("folder-empty-{}", fid.0);
    assert!(rt.presented(&empty_key).is_some(), "expanded empty folder must render empty drop hint");
    let texts = all_texts(&rt);
    assert!(texts.iter().any(|x| x == "Drag tabs here"), "hint must say 'Drag tabs here'");
    assert!(!texts.iter().any(|x| x == "Drop a tab here"), "old 'Drop a tab here' copy must not appear");

    // Collapsing hides the empty hint; expanding reveals it again.
    rt.update(|s, _| s.toggle_folder(fid));
    settle(&mut rt, &mut t);
    assert!(rt.presented(&empty_key).is_none());
    rt.update(|s, _| s.toggle_folder(fid));
    settle(&mut rt, &mut t);
    assert!(rt.presented(&empty_key).is_some());

    // Real pointer drag from the regular tab row directly onto the "Drag tabs here" hint rect.
    let (tab_rect, _) = rt.presented(&format!("tab-{}", drag_tab.0)).expect("tab row laid out");
    let (empty_rect, _) = rt.presented(&empty_key).expect("empty folder hint laid out");
    let sx = tab_rect[0] + tab_rect[2] * 0.5;
    let sy = tab_rect[1] + tab_rect[3] * 0.5;
    let dx = empty_rect[0] + empty_rect[2] * 0.5;
    let dy = empty_rect[1] + empty_rect[3] * 0.5;

    rt.pointer_move(sx, sy);
    rt.pointer_down(sx, sy);
    rt.frame(t + 0.05);
    // Cross drag threshold then move directly over the "Drag tabs here" hint.
    rt.pointer_move(sx, sy - 16.0);
    rt.frame(t + 0.10);
    rt.pointer_move(dx, dy);
    rt.frame(t + 0.15);

    assert_eq!(
        rt.state.drag.and_then(|d| d.over),
        Some(Spot::FolderTab { folder: fid, gap: 0, on_header: false }),
        "hovering over 'Drag tabs here' must target the empty folder body"
    );

    // Release on the hint -> tab lands inside the empty folder!
    rt.pointer_up(dx, dy);
    settle(&mut rt, &mut t);
    let folder = rt.state.b.current().folder(fid).unwrap();
    assert_eq!(folder.tabs, vec![drag_tab], "dropping onto 'Drag tabs here' must move tab into folder");
    assert!(rt.presented(&empty_key).is_none(), "non-empty folder hides 'Drag tabs here'");

    // Undo restores the tab back out and brings the empty folder hint back.
    rt.update(|s, _| s.undo_move());
    settle(&mut rt, &mut t);
    assert!(rt.state.b.current().folder(fid).unwrap().tabs.is_empty());
    assert!(rt.presented(&empty_key).is_some(), "emptying folder again restores 'Drag tabs here'");

    // History drag drop onto an expanded empty Kept folder also lands at gap 0.
    rt.update(|s, _| {
        s.history_drag = vec![("https://fieldnotes.co/dolomites".into(), "The Dolomites".into())];
        s.drag = Some(Drag::history_at(1, Spot::FolderTab { folder: fid, gap: 0, on_header: false }));
        s.drop_history(Spot::FolderTab { folder: fid, gap: 0, on_header: false });
    });
    settle(&mut rt, &mut t);
    assert_eq!(rt.state.b.current().folder(fid).unwrap().tabs.len(), 1);
}

#[test]
fn expanded_empty_regular_folder_accepts_multi_tab_drop_and_refuses_history_drop() {
    let mut reg_fid = None;
    let mut rt = runtime_with(|s| {
        let sp = s.b.active_space;
        let fid = s.b.create_folder(sp, "Research", Section::Regular, &[]).unwrap();
        reg_fid = Some(fid);
    });
    let fid = reg_fid.unwrap();
    let mut t = 1.0;

    let empty_key = format!("folder-empty-{}", fid.0);
    assert!(rt.presented(&empty_key).is_some());
    assert!(all_texts(&rt).iter().any(|x| x == "Drag tabs here"));

    // Multi-tab drop of two regular tabs onto the empty regular folder body works.
    let moving: Vec<_> = rt.state.b.current().tabs.iter().take(2).copied().collect();
    assert_eq!(moving.len(), 2);
    rt.update(|s, _| {
        s.drag_tabs = moving.clone();
        s.drag = Some(Drag::tabs_at(
            moving[0],
            moving.len(),
            Spot::FolderTab { folder: fid, gap: 0, on_header: false },
        ));
        s.drop_selected_tabs(Spot::FolderTab { folder: fid, gap: 0, on_header: false });
    });
    settle(&mut rt, &mut t);
    assert_eq!(rt.state.b.current().folder(fid).unwrap().tabs, moving);

    // Undo empties the folder again.
    rt.update(|s, _| s.undo_move());
    settle(&mut rt, &mut t);
    assert!(rt.state.b.current().folder(fid).unwrap().tabs.is_empty());

    // History drop is refused on a Regular folder (only Kept folders accept history drops).
    rt.update(|s, _| {
        s.history_drag = vec![("https://fieldnotes.co/dolomites".into(), "The Dolomites".into())];
        s.drag = Some(Drag::history_at(1, Spot::FolderTab { folder: fid, gap: 0, on_header: false }));
        s.drop_history(Spot::FolderTab { folder: fid, gap: 0, on_header: false });
    });
    settle(&mut rt, &mut t);
    assert!(rt.state.b.current().folder(fid).unwrap().tabs.is_empty());
}

#[test]
fn history_no_match_offers_clear_search_and_preserves_true_empty_vs_filtered() {
    let mut rt = runtime_with(|s| {
        seed_demo_scene(s);
        s.open_history();
    });
    let mut t = 1.0;

    // 1. Non-matching search only (default DateFilter::All): shows "No pages found" + "Clear search"
    //    and does NOT show "Reset filters". Preserves sort/group when cleared.
    rt.update(|s, _| {
        s.history_ui.sort = HistorySort::MostVisited;
        s.history_ui.group = HistoryGroup::ByWebsite;
        s.history_ui.search = TextEdit::new("Venice");
    });
    settle(&mut rt, &mut t);
    let texts = all_texts(&rt);
    assert!(texts.iter().any(|x| x == "No pages found"), "no-match search must say 'No pages found'");
    assert!(texts.iter().any(|x| x == "Clear search"), "no-match search must offer 'Clear search'");
    assert!(rt.presented("history-clear-search").is_some());
    assert!(rt.presented("history-reset-filters").is_none(), "search-only miss must not show Reset filters");

    click_key(&mut rt, "history-clear-search", &mut t);
    assert_eq!(rt.state.history_ui.search.text, "");
    assert_eq!(rt.state.history_ui.sort, HistorySort::MostVisited, "Clear search must preserve sort");
    assert_eq!(rt.state.history_ui.group, HistoryGroup::ByWebsite, "Clear search must preserve group");
    assert!(rt.presented("history-empty").is_none(), "clearing search restores matching history rows");

    // 2. Date filter + non-matching search: offers both "Clear search" (clears only search, keeping
    //    date filter) and "Reset filters" (resets everything).
    rt.update(|s, _| {
        s.history_ui.date = DateFilter::Today;
        s.history_ui.search = TextEdit::new("Venice");
    });
    settle(&mut rt, &mut t);
    assert!(rt.presented("history-clear-search").is_some());
    assert!(rt.presented("history-reset-filters").is_some());

    click_key(&mut rt, "history-clear-search", &mut t);
    assert_eq!(rt.state.history_ui.search.text, "");
    assert_eq!(rt.state.history_ui.date, DateFilter::Today, "Clear search keeps active date filter");
    assert!(rt.presented("history-empty").is_none());

    // 3. Date filter only (empty search) with no matches: offers "Reset filters" only.
    rt.update(|s, _| {
        s.history_ui.date = DateFilter::Custom;
        s.history_ui.from = TextEdit::new("2020-01-01");
        s.history_ui.to = TextEdit::new("2020-01-02");
        s.history_ui.search = TextEdit::new("");
    });
    settle(&mut rt, &mut t);
    assert!(rt.presented("history-clear-search").is_none());
    assert!(rt.presented("history-reset-filters").is_some());
    click_key(&mut rt, "history-reset-filters", &mut t);
    assert_eq!(rt.state.history_ui.date, DateFilter::All);
    assert!(rt.presented("history-empty").is_none());

    // 4. True empty history: shows "No browsing history yet." and NEVER shows Clear search or
    //    Reset filters, even if search text or a date filter is present.
    rt.update(|s, _| {
        s.history.clear();
        s.history_ui.search = TextEdit::new("Venice");
        s.history_ui.date = DateFilter::Today;
    });
    settle(&mut rt, &mut t);
    let empty_texts = all_texts(&rt);
    assert!(
        empty_texts.iter().any(|x| x == "No browsing history yet."),
        "true empty history must preserve 'No browsing history yet.'"
    );
    assert!(
        empty_texts.iter().any(|x| x == "Pages you visit outside private browsing appear here."),
        "true empty history must keep explanatory subtitle"
    );
    assert!(rt.presented("history-clear-search").is_none(), "true empty must not show Clear search");
    assert!(rt.presented("history-reset-filters").is_none(), "true empty must not show Reset filters");
}

#[test]
fn idle_frames_on_empty_folder_and_history_no_match_ask_for_zero_redraws() {
    let mut rt = runtime_with(|s| {
        seed_demo_scene(s);
        let sp = s.b.active_space;
        let _ = s.b.create_folder(sp, "Italy trip", Section::Kept, &[]);
        s.open_history();
        s.history_ui.search = TextEdit::new("Venice");
    });
    let mut t = 1.0;
    settle(&mut rt, &mut t);

    lointain::UI_PERF.with(|g| *g.borrow_mut() = None);
    for _ in 0..120 {
        t += 1.0 / 60.0;
        rt.frame(t);
    }
    let (polls, redraws) = lointain::UI_PERF.with(|g| {
        let g = g.borrow();
        let p = g.as_ref().expect("poll ran");
        (p.polls, p.redraws)
    });
    assert!(polls >= 120);
    assert_eq!(redraws, 0, "idle frames on empty folder + History no-match must ask for 0 redraws");
}
