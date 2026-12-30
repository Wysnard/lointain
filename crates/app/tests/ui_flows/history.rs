//! Targeted regression tests for the native History Timeline tab (`lointain://history`).
//! Covers lifecycle, interactions, drag-to-keep, right-click & Shift+F10 context menu,
//! selection/bulk, filters & custom range, clear confirmation, persistence & backcompat,
//! private browsing isolation, and idle 0-redraw performance.

use std::cell::RefCell;
use std::rc::Rc;

use lointain::drag::{Drag, Spot};
use lointain::history::{BUSY_FOLD, HistoryModal, RowContextMenu, seed_busy_scene, seed_demo_scene};
use lointain::history_store::HistoryStore;
use lointain::state::State;
use lointain::{INITIAL, SCENES, spec};
use lointain_core::commands::{Action, HistoryEntry};
use lointain_core::config::Config;
use lointain_core::history::{ClearRange, DateFilter, EPOCH_TIMESTAMP_MIN, HistoryGroup, HistorySort};
use lointain_core::session;
use lointain_core::theme::Theme;
use lointain_core::url;
use lointain_core::{Browser, Section, Side};
use lointain_engine::seam::{Replay, Step};
use lointain_engine::{Command, Event};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime, TextEdit};

use crate::common::{
    COMPACT, STANDARD, all_texts, assert_inside, click_key_at, find_el, maybe_el, press_key_at, rects_overlap, run_scene, settled_scene,
};

// ---- Helpers ------------------------------------------------------------------------------------

fn replay_state(steps: Vec<Step>, tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(steps);
    let dir = std::path::PathBuf::from("/nonexistent");
    let mut s = State::with(
        dir,
        Config::default(),
        Theme::default_theme(),
        Browser::new_profile(),
        vec![],
        engine,
    );
    s.set_keymap(Default::default());
    s.bar_inline = true;
    tweak(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime(lointain::WINDOW, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0);
    (rt, replay)
}

fn demo_rt(size: (f32, f32), tweak: impl FnOnce(&mut State)) -> Runtime<State> {
    let mut s = State::demo();
    seed_demo_scene(&mut s);
    s.open_history();
    tweak(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime(size, Env::new(true, 1.0));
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

fn click_key(rt: &mut Runtime<State>, key: &str, t: &mut f64) {
    assert!(rt.presented(key).is_some(), "missing element key {key:?}");
    rt.click(key);
    settle(rt, t);
}

fn press_cmd(rt: &mut Runtime<State>, ch: char, shift: bool, t: &mut f64) {
    rt.key(KeyEvent {
        key: Key::Command(ch),
        mods: Mods {
            cmd: true,
            shift,
            ..Default::default()
        },
    });
    settle(rt, t);
}

fn press_key(rt: &mut Runtime<State>, key: Key, mods: Mods, t: &mut f64) {
    rt.key(KeyEvent { key, mods });
    settle(rt, t);
}

/// The element key of the page called `title` in the `nth` group it is in, from the top.
fn nth_row(rt: &Runtime<State>, title: &str, nth: usize) -> String {
    let shown = rt.state.history_ui.listing.shown.as_ref().expect("the list is read");
    let rows = shown.rows.iter().filter(|r| r.title == title);
    let mut keys = rows.map(|r| shown.row_key(r));
    keys.nth(nth).unwrap_or_else(|| panic!("{title:?} is in fewer than {} groups", nth + 1))
}

fn row(rt: &Runtime<State>, title: &str) -> String {
    nth_row(rt, title, 0)
}

/// The list as "group: title, title".
fn listed(rt: &Runtime<State>) -> Vec<String> {
    let shown = rt.state.history_ui.listing.shown.as_ref().expect("the list is read");
    let titles = |start: usize, count: usize| shown.rows[start..start + count].iter().map(|r| r.title.as_str()).collect::<Vec<_>>().join(", ");
    shown.timeline.groups.iter().map(|g| format!("{}: {}", g.label, titles(g.start, g.count))).collect()
}

// ---- Opening, rows, filters & clearing ----------------------------------------------------------

#[test]
fn history_opens_via_shortcut_command_bar_and_url_with_normal_tab_lifecycle() {
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::FocusUi),
    ];
    let (mut rt, replay) = replay_state(steps, |_| {});
    let mut t = 1.0;

    // 1. Open via Cmd+Y shortcut (history.open).
    press_cmd(&mut rt, 'y', false, &mut t);
    assert!(rt.state.history_active(), "Cmd+Y must open lointain://history");
    let hist_id = rt.state.b.current().active.unwrap();
    assert_eq!(rt.state.b.tab(hist_id).unwrap().url, url::HISTORY_URL);
    assert_eq!(rt.state.b.tab(hist_id).unwrap().title, "History");
    assert!(!rt.state.created.contains(&hist_id), "History must never create a CEF tab");
    assert_eq!(rt.state.history.len(), 0, "lointain://history must never record itself in history");

    // 2. Opening again via URL deduplicates in the same Space.
    rt.update(|s, _| s.open_tab("lointain://history"));
    settle(&mut rt, &mut t);
    assert_eq!(rt.state.b.current().active, Some(hist_id), "must reuse existing History tab in space");
    assert_eq!(rt.state.b.current().tabs.len(), 1);

    // 3. Opening via command bar (`History`) focuses the same History tab.
    press_cmd(&mut rt, 't', false, &mut t);
    for ch in "history".chars() {
        press_key(&mut rt, Key::Text(ch.to_string()), Mods::default(), &mut t);
    }
    press_key(&mut rt, Key::Enter, Mods::default(), &mut t);
    assert_eq!(rt.state.b.current().active, Some(hist_id));

    // 4. Close via Cmd+W (no CloseTab sent to CEF), reopen via Shift+Cmd+T.
    press_cmd(&mut rt, 'w', false, &mut t);
    assert!(!rt.state.history_active(), "Cmd+W closes History tab");
    assert_eq!(rt.state.b.current().tabs.len(), 0);
    press_cmd(&mut rt, 't', true, &mut t);
    assert!(rt.state.history_active(), "Shift+Cmd+T reopens History tab");
    let reopened = rt.state.b.current().active.unwrap();
    assert!(!rt.state.created.contains(&reopened), "reopened History must not create a CEF tab");

    // 5. Session save/restore preserves lointain://history cleanly.
    let saved = session::save(&rt.state.b);
    let restored_b = session::restore(&saved).expect("session restores cleanly");
    let restored_active = restored_b.current().active.expect("active tab restored");
    assert!(url::is_history(&restored_b.tab(restored_active).unwrap().url));

    // Verify no CreateTab or CloseTab ever went to Chromium.
    let r = replay.borrow();
    assert!(
        !r.sent.iter().any(|c| matches!(c, Command::CreateTab { .. } | Command::CloseTab(_))),
        "native History tab must never create or close a Chromium tab: {:?}",
        r.sent
    );
}

#[test]
fn clicking_entry_opens_new_regular_tab_no_bookmark_icon_and_retains_filters_and_scroll() {
    let mut rt = demo_rt(lointain::WINDOW, |_| {});
    let mut t = 1.0;

    let hist_id = rt.state.b.current().active.unwrap();
    assert!(rt.state.is_history_tab(hist_id));

    // Verify zero bookmark icons anywhere inside the History tab.
    for el in rt.elements() {
        if let Some(k) = &el.key
            && k.starts_with("history-")
        {
            let lbl = el.label.as_deref().unwrap_or("").to_lowercase();
            assert!(!lbl.contains("bookmark"), "history element {k} must not have bookmark icon: {lbl}");
        }
    }
    assert!(
        !all_texts(&rt).iter().any(|txt| txt.contains("Back to") || txt == "Return"),
        "History must not have a return button"
    );

    // Scroll the full Timeline list down via a real wheel event so Rune's scroll engine moves > 0.
    let (list_rect, _) = rt.presented("history-list").expect("history-list laid out");
    rt.wheel(list_rect[0] + list_rect[2] * 0.5, list_rect[1] + list_rect[3] * 0.5, -240.0);
    settle(&mut rt, &mut t);
    let scrolled_y = rt.state.history_ui.scroll_y.get();
    assert!(scrolled_y > 10.0, "wheel event must scroll the Timeline list (got {scrolled_y})");

    // Apply date + sort + group while keeping list scrollable & retaining search text after click.
    rt.update(|s, _| {
        s.history_ui.date = DateFilter::All;
        s.history_ui.sort = HistorySort::MostVisited;
        s.history_ui.group = HistoryGroup::ByDate;
    });
    settle(&mut rt, &mut t);
    let saved_before_click = rt.state.history_ui.scroll_y.get();
    assert!(saved_before_click > 10.0);

    // Click a visible history row -> opens a NEW regular tab in current Space.
    let before_count = rt.state.b.current().tabs.len();
    let key = row(&rt, "Forestis — Rooms and suites");
    click_key(&mut rt, &key, &mut t);
    let new_tab = rt.state.b.current().active.unwrap();
    assert_ne!(new_tab, hist_id, "click must open a NEW tab, not replace History");
    assert_eq!(rt.state.b.current().tabs.len(), before_count + 1);
    assert_eq!(rt.state.b.tab(new_tab).unwrap().url, "https://forestis.it/forestis-rooms-and-suites");
    assert!(rt.state.b.current().tabs.contains(&new_tab), "opened tab must be a regular tab");
    assert!(rt.state.b.tab(hist_id).is_some(), "History tab stays open in sidebar");

    // Switch back to History -> filters AND scroll offset are preserved and restored!
    rt.update(|s, _| s.select(hist_id));
    assert!(
        rt.state.history_ui.pending_scroll.is_some_and(|y| (y - saved_before_click).abs() < 1.0),
        "switching back queues scroll restore (got {:?}, expected {saved_before_click})",
        rt.state.history_ui.pending_scroll
    );
    settle(&mut rt, &mut t);
    assert_eq!(rt.state.history_ui.pending_scroll, None, "poll consumes scroll restore once");
    assert!(
        (rt.state.history_ui.scroll_y.get() - saved_before_click).abs() < 2.0,
        "Timeline scroll offset restored after switching back (got {}, expected {saved_before_click})",
        rt.state.history_ui.scroll_y.get()
    );
    assert_eq!(rt.state.history_ui.sort, HistorySort::MostVisited);
    assert_eq!(rt.state.history_ui.group, HistoryGroup::ByDate);
}

#[test]
fn drag_history_to_space_dot_kept_section_empty_kept_and_collapsed_kept_folder_with_undo() {
    let mut rt = demo_rt(lointain::WINDOW, |_| {});
    let mut t = 1.0;

    let personal = rt.state.b.spaces[0].id;
    let work = rt.state.b.spaces[1].id;
    let reading = rt.state.b.spaces[2].id;
    let hist_id = rt.state.b.current().active.unwrap();
    let sample_url = "https://fieldwork.press/the-dolomites-fieldwork";
    let sample_title = "The Dolomites — Fieldwork";

    // 1. Drag single entry onto horizontal Space dot (`Work`).
    rt.state.history_drag = vec![(sample_url.into(), sample_title.into())];
    rt.state.drag = Some(Drag::history_at(1, Spot::Space(work)));
    rt.state.drop_history(Spot::Space(work));
    assert_eq!(rt.state.b.active_space, personal, "dropping on another Space dot keeps user on History");
    assert_eq!(rt.state.b.current().active, Some(hist_id));
    assert!(rt.state.b.has_kept_url(work, sample_url), "Work now has resting kept link");
    let kept_in_work = rt.state.b.space(work).unwrap().kept[0];
    assert!(!rt.state.b.tab(kept_in_work).unwrap().open, "kept link from history starts resting/closed");
    assert!(rt.state.visible_toast().unwrap().message.contains("Kept in Work"));

    // Undo reverses the keep cleanly.
    rt.state.undo_move();
    assert!(!rt.state.b.has_kept_url(work, sample_url));

    // 2. Drag batch of 2 selected entries onto current Space's empty Kept section.
    rt.update(|s, _| {
        s.switch_space(reading);
        s.open_history();
        assert!(!s.b.current().has_kept_content());
        s.history_drag = vec![
            (sample_url.into(), sample_title.into()),
            ("https://komoot.com/lago-di-braies-loop".into(), "Lago di Braies loop".into()),
        ];
        s.drag = Some(Drag::history_at(2, Spot::KeptGap(0)));
    });
    settle(&mut rt, &mut t);
    assert!(rt.presented("history-kept-drop").is_some(), "empty Kept section shows dashed drop zone during history drag");
    rt.update(|s, _| s.drop_history(Spot::KeptGap(0)));
    assert_eq!(rt.state.b.current().kept.len(), 2, "both selected entries kept in Reading");
    assert!(rt.state.history_active(), "stay on History after drop");

    // 3. Drag history entry onto a collapsed Kept folder: hovering 480ms auto-expands, drop keeps inside folder.
    let fid = rt.state.b.create_folder(reading, "Alpine", Section::Kept, &[]).unwrap();
    rt.state.b.set_folder_open(reading, fid, false).unwrap();
    let folder_spot = Spot::FolderTab { folder: fid, gap: 0, on_header: true };
    rt.update(|s, _| {
        s.history_drag = vec![("https://sbb.ch/zurich-hb-to-bolzano".into(), "Zürich HB to Bolzano".into())];
        s.drag = Some(Drag::history_at(1, folder_spot));
        s.drag_folder_hover = Some((fid, f64::NAN));
    });
    // Advance virtual clock > 480ms so folder hover auto-expands.
    t += 0.1;
    rt.frame(t);
    t += 0.6;
    rt.frame(t);
    assert!(rt.state.b.current().folder(fid).unwrap().open, "collapsed Kept folder auto-expands on history drag hover");
    rt.state.drop_history(folder_spot);
    let folder = rt.state.b.current().folder(fid).unwrap();
    assert_eq!(folder.tabs.len(), 1);
    let kept_in_folder = rt.state.b.tab(folder.tabs[0]).unwrap();
    assert_eq!(kept_in_folder.url, "https://sbb.ch/zurich-hb-to-bolzano");
    assert!(!kept_in_folder.open);
    rt.state.undo_move();
    assert_eq!(rt.state.b.current().folder(fid).unwrap().tabs.len(), 0);
}

#[test]
fn right_click_context_menu_shift_f10_keep_modal_new_space_and_remove_undo() {
    let mut rt = demo_rt(lointain::WINDOW, |_| {});
    let mut t = 1.0;

    let sample_url = "https://fieldwork.press/the-dolomites-fieldwork";
    let sample_title = "The Dolomites — Fieldwork";

    // Shift+F10 on focused history row opens context menu.
    rt.state.history_ui.focused_row = Some(row(&rt, sample_title));
    press_key(&mut rt, Key::Function(10), Mods { shift: true, ..Default::default() }, &mut t);
    assert_eq!(rt.state.history_ui.context.as_ref().map(|c| c.keys.held()), Some(Some(0)), "Shift+F10 opens row context menu on its first item");
    let ctx_texts = all_texts(&rt);
    assert!(ctx_texts.iter().any(|x| x == "Open page"));
    assert!(ctx_texts.iter().any(|x| x == "Keep in Space…"));
    assert!(ctx_texts.iter().any(|x| x == "Remove from history"));

    // Click "Keep in Space…" -> opens Keep modal.
    click_key(&mut rt, "history-menu-item-1", &mut t);
    assert!(matches!(rt.state.history_ui.modal, Some(HistoryModal::KeepInSpace { .. })));

    // Keep in Personal -> adds kept link, shows toast, and re-opening modal shows "Kept" badge.
    let personal = rt.state.b.spaces[0].id;
    click_key(&mut rt, &format!("history-keep-space-{}", personal.0), &mut t);
    assert!(rt.state.b.has_kept_url(personal, sample_url));
    assert!(rt.state.history_ui.modal.is_none());

    rt.update(|s, _| {
        s.history_ui.modal = Some(HistoryModal::KeepInSpace {
            entries: vec![(sample_url.into(), sample_title.into())],
        });
    });
    settle(&mut rt, &mut t);
    assert!(all_texts(&rt).iter().any(|x| x == "Kept"), "already-kept Space displays Kept badge");

    // Click "+ New Space…" -> enter name -> creates background Space and keeps entry in it without switching away.
    click_key(&mut rt, "history-keep-new-space", &mut t);
    assert!(matches!(rt.state.history_ui.modal, Some(HistoryModal::NewSpace { .. })));
    rt.update(|s, _| {
        if let Some(HistoryModal::NewSpace { name, .. }) = &mut s.history_ui.modal {
            *name = TextEdit::new("Trips");
        }
    });
    settle(&mut rt, &mut t);
    click_key(&mut rt, "history-new-space-submit", &mut t);
    let trips = rt.state.b.spaces.iter().find(|sp| sp.name == "Trips").expect("Trips space created").id;
    assert_eq!(rt.state.b.active_space, personal, "creating Space from History keeps History open");
    assert!(rt.state.b.has_kept_url(trips, sample_url));

    // Context menu -> Remove from history -> Undo restores it.
    let before = rt.state.history.len();
    let first = row(&rt, sample_title);
    rt.update(|s, _| {
        s.history_ui.context = Some(RowContextMenu {
            rows: s.history_ui.batch(&first),
            on: first.clone(),
            other_visits: true,
            pos: [240.0, 180.0],
            row: None,
            keys: Default::default(),
        });
    });
    settle(&mut rt, &mut t);
    click_key(&mut rt, "history-menu-item-2", &mut t);
    assert_eq!(rt.state.history.len(), before - 1);
    assert_eq!(rt.state.check_history(), Vec::<String>::new());
    assert!(!rt.state.history.iter().any(|h| h.url == sample_url));
    rt.state.undo_move();
    assert_eq!(rt.state.history.len(), before);
    assert_eq!(rt.state.check_history(), Vec::<String>::new());
    assert!(rt.state.history.iter().any(|h| h.url == sample_url));
}

#[test]
fn bulk_selection_select_group_select_all_and_bulk_remove_modal() {
    let mut rt = demo_rt(lointain::WINDOW, |_| {});
    let mut t = 1.0;

    // Enter Select mode.
    click_key(&mut rt, "history-select-btn", &mut t);
    assert!(rt.state.history_ui.multi);

    // Select Today's group (7 items in seeded dataset).
    click_key(&mut rt, "history-select-group-day-2026-12-13", &mut t);
    assert_eq!(rt.state.history_ui.selected.len(), 7);

    // Select all -> selects all 18 items; click again -> Deselect all.
    click_key(&mut rt, "history-select-all", &mut t);
    assert_eq!(rt.state.history_ui.selected.len(), 18);
    click_key(&mut rt, "history-select-all", &mut t);
    assert_eq!(rt.state.history_ui.selected.len(), 0);

    // Select two rows and trigger bulk remove confirmation modal.
    for title in ["The Dolomites — Fieldwork", "Zürich HB to Bolzano"] {
        let key = row(&rt, title);
        click_key(&mut rt, &key, &mut t);
    }
    assert_eq!(rt.state.history_ui.selected.len(), 2);
    click_key(&mut rt, "history-bulk-remove", &mut t);
    assert!(matches!(rt.state.history_ui.modal, Some(HistoryModal::ConfirmRemove { .. })));
    assert!(all_texts(&rt).iter().any(|x| x == "Remove 2 pages?"));

    // Confirm removal, then Undo restores both entries.
    click_key(&mut rt, "history-confirm-remove", &mut t);
    assert_eq!(rt.state.history.len(), 16);
    assert_eq!(rt.state.check_history(), Vec::<String>::new());
    assert!(!rt.state.history_ui.multi);
    rt.state.undo_move();
    assert_eq!(rt.state.history.len(), 18);
    assert_eq!(rt.state.check_history(), Vec::<String>::new());
}

#[test]
fn filters_custom_range_sort_group_and_empty_reset() {
    let mut rt = demo_rt(lointain::WINDOW, |_| {});
    let mut t = 1.0;

    // Switch to Custom range via Date menu.
    click_key(&mut rt, "history-date-btn", &mut t);
    click_key(&mut rt, "history-date-btn-Custom range", &mut t);
    assert_eq!(rt.state.history_ui.date, DateFilter::Custom);
    assert!(rt.presented("history-range-bar").is_some());

    // Invalid date shows inline format hint.
    rt.update(|s, _| s.history_ui.from = TextEdit::new("not-a-date"));
    settle(&mut rt, &mut t);
    assert!(all_texts(&rt).iter().any(|x| x == "Use YYYY-MM-DD"));

    // Reversed valid range (`2026-12-13` to `2026-12-12`) auto-normalizes and returns Today + Yesterday (13 rows).
    rt.update(|s, _| {
        s.history_ui.from = TextEdit::new("2026-12-13");
        s.history_ui.to = TextEdit::new("2026-12-12");
    });
    settle(&mut rt, &mut t);
    let rows_shown = rt.elements().iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("history-row-"))).count();
    assert_eq!(rows_shown, 13);

    // Switch to By website.
    click_key(&mut rt, "history-group-btn", &mut t);
    click_key(&mut rt, "history-group-btn-By website", &mut t);
    assert_eq!(rt.state.history_ui.group, HistoryGroup::ByWebsite);

    // Search with no matches shows empty state and Reset filters restores defaults.
    rt.update(|s, _| s.history_ui.search = TextEdit::new("zzzz-no-such-page"));
    settle(&mut rt, &mut t);
    assert!(rt.presented("history-reset-filters").is_some());
    click_key(&mut rt, "history-reset-filters", &mut t);
    assert_eq!(rt.state.history_ui.search.text, "");
    assert_eq!(rt.state.history_ui.date, DateFilter::All);
}

#[test]
fn clear_history_counts_across_all_websites_ignores_filters_and_keeps_space_links() {
    let mut rt = demo_rt(lointain::WINDOW, |_| {});
    let mut t = 1.0;

    // Keep one page in Personal Space first.
    let personal = rt.state.b.spaces[0].id;
    rt.state.b.add_kept_link(personal, "https://fieldwork.press/the-dolomites-fieldwork", "The Dolomites — Fieldwork", None, None).unwrap();

    // Narrow visible view with a search filter that matches only 1 item.
    rt.update(|s, _| s.history_ui.search = TextEdit::new("figma"));
    settle(&mut rt, &mut t);

    // Open Clear history modal and switch range to Today -> MUST count all 7 Today items across all websites!
    click_key(&mut rt, "history-clear-btn", &mut t);
    click_key(&mut rt, "history-clear-range-btn", &mut t);
    click_key(&mut rt, "history-clear-range-btn-Today", &mut t);
    assert!(
        all_texts(&rt).iter().any(|x| x.contains("Remove 7 pages from today, across all websites")),
        "Clear history count must ignore active search filter"
    );

    // Confirm clearing Today -> removes 7 entries, kept link in Personal Space stays intact, Undo restores them!
    click_key(&mut rt, "history-clear-confirm", &mut t);
    assert_eq!(rt.state.history.len(), 11);
    assert_eq!(rt.state.check_history(), Vec::<String>::new());
    assert!(rt.state.b.has_kept_url(personal, "https://fieldwork.press/the-dolomites-fieldwork"));
    rt.update(|s, _| s.undo_move());
    assert_eq!(rt.state.history.len(), 18);
    assert_eq!(rt.state.check_history(), Vec::<String>::new());

    // When history is empty, Clear history confirm button is disabled.
    rt.update(|s, _| {
        s.use_history(HistoryStore::in_memory(&[]));
        s.history_ui.modal = Some(HistoryModal::ClearHistory {
            range: ClearRange::LastHour,
        });
    });
    settle(&mut rt, &mut t);
    let els = rt.elements();
    let confirm = els.iter().find(|e| e.key.as_deref() == Some("history-clear-confirm")).unwrap();
    assert!(!confirm.focusable, "confirm button must be disabled when count == 0");
}

/// A page visited on two days is on both; clearing one leaves the other, says so first, and Undo
/// brings it back beside what was visited meanwhile. A row is the page on that day only: ticking it,
/// its × and Undo leave the other day alone, until the menu is asked for every visit.
#[test]
fn a_page_is_on_each_day_and_clearing_one_day_leaves_the_others() {
    let day = 86_400;
    let now = 1_797_177_600; // 2026-12-13 16:00 UTC, the demo's clock
    let at = |url: &str, last| HistoryEntry { url: format!("https://{url}.example/"), title: url.into(), visits: 1, last };
    let mut rt = demo_rt(lointain::WINDOW, |s| {
        // An import adds the visit it brings to a page already there.
        let mut store = HistoryStore::in_memory(&[at("both", now - 2 * day), at("bookmark", 1)]);
        store.add(vec![at("both", now - 600), at("today", now - 300), at("today", now - 200)]);
        s.use_history(store);
    });
    let mut t = 1.0;
    let everything = ["Today: today, both", "Friday, 11 December: both", "Earlier: bookmark"];
    assert_eq!(listed(&rt), everything);

    // Picked on one day, it is picked on that day only.
    click_key(&mut rt, "history-select-btn", &mut t);
    let older = nth_row(&rt, "both", 1);
    click_key(&mut rt, &older, &mut t);
    let ticks = rt.elements().iter().filter(|e| e.path.contains("history-check-") && !e.key.as_deref().is_some_and(|k| k.starts_with("history-check-"))).count();
    assert_eq!((rt.state.history_ui.selected.len(), ticks), (1, 1));
    assert!(rt.state.history_ui.selected.contains_key(&older));
    click_key(&mut rt, "history-select-btn", &mut t);

    click_key(&mut rt, "history-clear-btn", &mut t);
    click_key(&mut rt, "history-clear-range-btn", &mut t);
    click_key(&mut rt, "history-clear-range-btn-Today", &mut t);
    let summary = |rt: &Runtime<State>| maybe_el(&rt.elements(), "history-clear-summary").and_then(|e| e.text.clone()).unwrap_or_default();
    assert!(summary(&rt).starts_with("Remove 2 pages from today, across all websites, regardless of filters? Older visits to 1 of them stay."), "{}", summary(&rt));
    click_key(&mut rt, "history-clear-confirm", &mut t);
    assert_eq!(listed(&rt), everything[1..]);
    assert_eq!(rt.state.history.iter().map(|h| (h.title.as_str(), h.last)).collect::<Vec<_>>(), [("bookmark", 1), ("both", now - 2 * day)], "the bar's list too");
    rt.update(|s, _| {
        s.history_store.add(vec![at("since", now - 100)]);
        s.undo_move();
    });
    settle(&mut rt, &mut t);
    assert_eq!(listed(&rt)[0], "Today: since, today, both");
    assert_eq!(rt.state.check_history(), Vec::<String>::new());

    // Its × shows while the pointer is on the row.
    let older = nth_row(&rt, "both", 1);
    rt.update(|s, _| s.history_ui.hovered_row = Some(older.clone()));
    settle(&mut rt, &mut t);
    click_key(&mut rt, &format!("history-remove-{older}"), &mut t);
    let one_day = ["Today: since, today, both", "Earlier: bookmark"];
    assert_eq!(listed(&rt), one_day, "removed from that day only");
    assert_eq!(rt.state.check_history(), Vec::<String>::new());
    rt.update(|s, _| s.undo_move());
    settle(&mut rt, &mut t);
    let all = ["Today: since, today, both", "Friday, 11 December: both", "Earlier: bookmark"];
    assert_eq!(listed(&rt), all);

    // Ticked and removed with another: again its other day stays.
    click_key(&mut rt, "history-select-btn", &mut t);
    for key in [nth_row(&rt, "both", 0), row(&rt, "bookmark")] {
        click_key(&mut rt, &key, &mut t);
    }
    click_key(&mut rt, "history-bulk-remove", &mut t);
    click_key(&mut rt, "history-confirm-remove", &mut t);
    assert_eq!(listed(&rt), ["Today: since, today", "Friday, 11 December: both"]);
    assert_eq!(rt.state.check_history(), Vec::<String>::new());
    rt.update(|s, _| s.undo_move());
    settle(&mut rt, &mut t);
    assert_eq!(listed(&rt), all);

    // The menu's last line is for every day of it.
    rt.state.history_ui.focused_row = Some(nth_row(&rt, "both", 1));
    press_key(&mut rt, Key::Function(10), Mods { shift: true, ..Default::default() }, &mut t);
    assert!(all_texts(&rt).iter().any(|x| x == "Remove all visits to this page"));
    click_key(&mut rt, "history-menu-item-3", &mut t);
    assert_eq!(listed(&rt), ["Today: since, today", "Earlier: bookmark"]);
    rt.update(|s, _| s.undo_move());
    settle(&mut rt, &mut t);
    assert_eq!(listed(&rt), all);

    // Seen on one day only, it has one line to remove it by.
    rt.state.history_ui.focused_row = Some(row(&rt, "today"));
    press_key(&mut rt, Key::Function(10), Mods { shift: true, ..Default::default() }, &mut t);
    assert!(rt.presented("history-menu-item-2").is_some() && rt.presented("history-menu-item-3").is_none());
    press_key(&mut rt, Key::Escape, Mods::default(), &mut t);

    // By website a row is the page: removing it takes every day, and its line says so.
    rt.update(|s, _| s.history_ui.group = HistoryGroup::ByWebsite);
    settle(&mut rt, &mut t);
    rt.state.history_ui.focused_row = Some(row(&rt, "both"));
    press_key(&mut rt, Key::Function(10), Mods { shift: true, ..Default::default() }, &mut t);
    assert!(rt.presented("history-menu-item-2").is_some() && rt.presented("history-menu-item-3").is_none());
    assert!(all_texts(&rt).iter().any(|x| x == "Remove all visits to this page"));
    click_key(&mut rt, "history-menu-item-2", &mut t);
    assert!(!listed(&rt).join(" ").contains("both"));
}

/// By website under a date filter, a row stands for the visits the filter lets through.
#[test]
fn removing_a_row_of_a_filtered_list_leaves_the_visits_it_does_not_show() {
    let now = 1_797_177_600;
    let mut rt = demo_rt(lointain::WINDOW, |s| {
        let visit = |last| HistoryEntry { url: "https://both.example/".into(), title: "both".into(), visits: 1, last };
        let mut store = HistoryStore::in_memory(&[visit(now - 2 * 86_400)]);
        store.add(vec![visit(now - 600)]);
        s.use_history(store);
        s.history_ui.date = DateFilter::Today;
        s.history_ui.group = HistoryGroup::ByWebsite;
    });
    let mut t = 1.0;
    let key = row(&rt, "both");
    rt.update(|s, _| s.history_ui.hovered_row = Some(key.clone()));
    settle(&mut rt, &mut t);
    click_key(&mut rt, &format!("history-remove-{key}"), &mut t);
    assert_eq!(listed(&rt), Vec::<String>::new());
    rt.update(|s, _| s.history_ui.reset_filters());
    settle(&mut rt, &mut t);
    assert_eq!(listed(&rt), ["Friday, 11 December: both"]);
}

// ---- Folds, columns & scrolling -----------------------------------------------------------------

fn busy_rt(size: (f32, f32)) -> Runtime<State> {
    demo_rt(size, seed_busy_scene)
}

/// The keys of the rows and folds on screen, from the top.
fn lines(rt: &Runtime<State>) -> Vec<String> {
    let is_line = |k: &String| k.starts_with("history-row-") || k.starts_with("fold-");
    let mut all: Vec<_> = rt.elements().iter().filter(|e| e.focusable).filter_map(|e| Some((e.rect[1], e.key.clone().filter(is_line)?))).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.into_iter().map(|(_, k)| k).collect()
}

/// Visits to one site one after the other are one line, which opens in place and closes. Search
/// and Select show every row, and what is done to the line is done to all of it.
#[test]
fn a_fold_opens_closes_and_acts_on_all_of_its_rows() {
    let mut rt = busy_rt(lointain::WINDOW);
    let mut t = 1.0;
    let closed = lines(&rt);
    let seceda = row(&rt, "Seceda ridgeline");
    let at = closed.iter().position(|k| k == BUSY_FOLD).expect("the fold is on screen");
    assert!(!closed.contains(&seceda));
    assert!(all_texts(&rt).iter().any(|x| x == "4 pages") && all_texts(&rt).iter().any(|x| x.starts_with("Lago di Braies loop, Tre Cime di Lavaredo")), "it says how many and names them");

    let place = find_el(&rt.elements(), BUSY_FOLD).rect[1];
    click_key(&mut rt, BUSY_FOLD, &mut t);
    let open = lines(&rt);
    assert_eq!(open[at + 4], seceda, "its four rows follow it");
    assert_eq!(find_el(&rt.elements(), BUSY_FOLD).rect[1], place, "it stays where it was");
    click_key(&mut rt, BUSY_FOLD, &mut t);
    assert_eq!(lines(&rt), closed);

    click_key(&mut rt, "history-select-btn", &mut t);
    assert!(lines(&rt).contains(&seceda) && !lines(&rt).iter().any(|k| k.starts_with("fold-")), "every row can be ticked");
    click_key(&mut rt, "history-select-btn", &mut t);
    assert_eq!(lines(&rt), closed);
    rt.update(|s, _| s.history_ui.search = TextEdit::new("seceda"));
    settle(&mut rt, &mut t);
    assert_eq!(lines(&rt), [seceda.clone()]);
    rt.update(|s, _| s.history_ui.search = TextEdit::new(""));
    settle(&mut rt, &mut t);

    // Open, it stays open and in place when any of its rows goes, the oldest too: what is under the
    // pointer is not another page's ×.
    click_key(&mut rt, BUSY_FOLD, &mut t);
    let (order, line) = (lines(&rt), find_el(&rt.elements(), BUSY_FOLD).rect);
    for gone in [seceda.clone(), row(&rt, "Lago di Braies loop")] {
        rt.update(|s, _| s.history_ui.hovered_row = Some(gone.clone()));
        settle(&mut rt, &mut t);
        click_key(&mut rt, &format!("history-remove-{gone}"), &mut t);
        assert_eq!(lines(&rt).iter().take(order.len() - 1).collect::<Vec<_>>(), order.iter().filter(|k| **k != gone).collect::<Vec<_>>());
        assert_eq!(find_el(&rt.elements(), BUSY_FOLD).rect, line);
        rt.update(|s, _| s.undo_move());
        settle(&mut rt, &mut t);
        assert_eq!(lines(&rt), order);
    }
    click_key(&mut rt, BUSY_FOLD, &mut t);
    assert_eq!(lines(&rt), closed);

    // The menu of the line: all four, asked first, and Undo brings them back.
    let before = listed(&rt);
    rt.state.history_ui.focused_row = Some(BUSY_FOLD.into());
    press_key(&mut rt, Key::Function(10), Mods { shift: true, ..Default::default() }, &mut t);
    assert!(all_texts(&rt).iter().any(|x| x == "Remove 4 pages from history"));
    click_key(&mut rt, "history-menu-item-1", &mut t);
    assert!(all_texts(&rt).iter().any(|x| x == "Remove 4 pages?"));
    click_key(&mut rt, "history-confirm-remove", &mut t);
    assert!(!listed(&rt)[0].contains("Seceda") && listed(&rt).join(" ").contains("Alta Via 1"), "Thursday's visits to the same pages stay");
    rt.update(|s, _| s.undo_move());
    settle(&mut rt, &mut t);
    assert_eq!(listed(&rt), before);
}

/// The lines have the keys: Up and Down past the headings, Right and Left for a fold, Delete for a
/// row. A line is one Tab stop.
#[test]
fn the_lines_are_walked_opened_and_removed_with_the_keys() {
    let mut rt = busy_rt(lointain::WINDOW);
    let mut t = 1.0;
    let on = |rt: &Runtime<State>| rt.state.history_ui.focused_row.clone().unwrap_or_default();
    let mut press = |rt: &mut Runtime<State>, key: Key| press_key(rt, key, Mods::default(), &mut t);
    let closed = lines(&rt);
    let first = closed[0].clone();
    rt.update(move |_, tx| tx.focus(first.clone(), true));
    rt.frame(1.1);
    for want in &closed[1..9] {
        press(&mut rt, Key::Down);
        assert_eq!(on(&rt), *want, "over the next day's heading too");
    }
    for _ in 0..6 {
        press(&mut rt, Key::Up);
    }
    assert_eq!(on(&rt), BUSY_FOLD);
    press(&mut rt, Key::Left);
    assert_eq!(lines(&rt), closed, "it is closed already");
    press(&mut rt, Key::Right);
    assert_eq!(lines(&rt)[3], row(&rt, "Lago di Braies loop"));
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Delete);
    assert_eq!(on(&rt), row(&rt, "Tre Cime di Lavaredo"));
    assert!(!listed(&rt)[0].contains("Lago di Braies"));
    assert!(!rt.elements().iter().any(|e| e.focusable && e.key.as_deref().is_some_and(|k| k.starts_with("history-remove-"))));
}

/// A dialog that closes can leave the focus on a row nobody chose, with no ring: Backspace and
/// Delete take nothing then.
#[test]
fn a_key_after_a_dialog_removes_no_row() {
    let mut rt = busy_rt(lointain::WINDOW);
    let mut t = 1.0;
    let before = listed(&rt);
    click_key(&mut rt, "history-clear-btn", &mut t);
    click_key(&mut rt, "history-modal-cancel", &mut t);
    for key in [Key::Backspace, Key::Delete] {
        press_key(&mut rt, key, Mods::default(), &mut t);
        assert_eq!(listed(&rt), before);
    }
    click_key(&mut rt, "history-select-btn", &mut t);
    let first = row(&rt, "Zürich HB to Bolzano");
    click_key(&mut rt, &first, &mut t);
    click_key(&mut rt, "history-bulk-remove", &mut t);
    click_key(&mut rt, "history-confirm-remove", &mut t);
    let after = listed(&rt);
    press_key(&mut rt, Key::Backspace, Mods::default(), &mut t);
    assert_eq!(listed(&rt), after);
    rt.update(|s, _| s.undo_move());
    settle(&mut rt, &mut t);
    assert_eq!(listed(&rt), before, "Undo is still for the removal that was asked for");
}

/// The site and the Space stand in line on every row, folds and their open rows too; a narrower
/// pane drops the Space first, then the site. The Space is the one the visit was made in.
#[test]
fn the_columns_line_up_and_give_way_in_a_narrow_pane() {
    for (width, columns) in [(1320.0, vec!["site", "space"]), (960.0, vec!["site", "space"]), (760.0, vec!["site", "space"]), (680.0, vec![])] {
        let mut rt = busy_rt((width, 860.0));
        let mut t = 1.0;
        click_key(&mut rt, BUSY_FOLD, &mut t);
        for name in ["site", "space"] {
            let at: Vec<_> = rt.elements().iter().filter(|e| e.key.as_deref() == Some(name)).map(|e| (e.rect[0], e.rect[2])).collect();
            assert_eq!(!at.is_empty(), columns.contains(&name), "{name} at {width}");
            assert!(at.windows(2).all(|w| w[0] == w[1]), "{name} at {width}: {at:?}");
        }
        // However long the titles after it are, how many there are is never cut.
        let counts: Vec<_> = rt.elements().iter().filter(|e| e.text.as_deref().is_some_and(|x| x.ends_with(" pages"))).filter(|e| e.path.contains("fold-")).map(|e| e.rect[2].round()).collect();
        assert!(counts.iter().all(|w| *w >= 40.0), "{counts:?} at {width}");
        let root = find_el(&rt.elements(), "history-root").rect;
        for e in rt.elements().iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("history-row-"))) {
            assert!(e.rect[0] >= root[0] && e.rect[0] + e.rect[2] <= root[0] + root[2], "{:?} at {width}", e.key);
        }
    }
    // Imported visits were made in no Space: no empty column for them.
    let rt = demo_rt(lointain::WINDOW, |s| s.use_history(HistoryStore::in_memory(&[HistoryEntry { url: "https://a.example/".into(), title: "A".into(), visits: 1, last: 1_797_177_000 }])));
    assert!(maybe_el(&rt.elements(), "site").is_some() && maybe_el(&rt.elements(), "space").is_none());
    // Where it has no column, a fold's line names the site.
    assert!(all_texts(&busy_rt((680.0, 860.0))).iter().any(|x| x == "komoot.com"));
    let rt = busy_rt(lointain::WINDOW);
    let (row, name) = (row(&rt, "Air · Component library"), rt.state.b.spaces[1].name.clone());
    assert!(rt.elements().iter().any(|e| e.path.contains(&row) && e.text.as_deref() == Some(name.as_str())));
}

/// The list fills its pane, however wide the window is or becomes: Pages and the Shelf.
#[test]
fn the_list_fills_the_pane_as_the_window_grows() {
    for (scene, prefix) in [("history", "history-row-"), ("history-shelf", "history-shelf-folder-")] {
        let mut rt = run_scene(scene, (1000.0, 860.0), |_| {});
        let mut t = 10.0;
        let mut spaces = vec![];
        for width in [1000.0, 1400.0, 2560.0, 1000.0] {
            rt.set_viewport((width, 860.0), 1.0);
            settle(&mut rt, &mut t);
            let els = rt.elements();
            let root = find_el(&els, "history-root").rect;
            let rows: Vec<_> = els.iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with(prefix))).collect();
            assert!(!rows.is_empty(), "{scene} at {width}");
            for e in rows {
                let (left, right) = (e.rect[0] - root[0], root[0] + root[2] - e.rect[0] - e.rect[2]);
                assert!((left - right).abs() < 1.0 && right <= 20.5, "{scene} at {width}: {left} before the row, {right} after");
            }
            spaces.push(find_el(&els, "space").rect[2]);
        }
        assert!(spaces[2] > spaces[0] && (spaces[3] - spaces[0]).abs() < 1.0, "{scene}: the columns follow the pane: {spaces:?}");
    }
}

/// Select, and a fold, move the lines under them in one glide: none jumps to its place or past it,
/// going or coming back, and the pieces of a row keep to themselves while a tick box comes in.
#[test]
fn select_and_folds_glide_the_lines_to_their_place() {
    let mut s = State::demo();
    seed_demo_scene(&mut s);
    s.open_history();
    seed_busy_scene(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime(lointain::WINDOW, Env::new(true, 1.0));
    rt.set_system_reduced_motion(false);
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let under = row(&rt, "Trip notes · December");
    let y = |rt: &Runtime<State>| rt.presented(&under).unwrap().0[1];
    for press in ["history-select-btn", "history-select-btn", BUSY_FOLD, BUSY_FOLD] {
        let from = y(&rt);
        rt.click(press);
        let mut at = vec![from];
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
            at.push(y(&rt));
        }
        let to = at[60];
        assert!((to - from).abs() > 100.0, "{press} moved it from {from} to {to}");
        let way = (to - from).signum();
        for w in at.windows(2) {
            let step = (w[1] - w[0]) * way;
            assert!((-8.0..0.3 * (to - from).abs()).contains(&step), "{press}: a step of {step} on the way from {from} to {to}: {at:?}");
        }
        let twenty = at[20];
        assert!((twenty - to).abs() < 6.0, "{press}: there in a third of a second, not {twenty} of {to}");
    }
}

/// The heading of the day on screen stays at the top while its rows pass under it, and the next
/// day's takes its place.
#[test]
fn the_day_stays_at_the_top_while_its_rows_pass() {
    let mut rt = busy_rt((1320.0, 420.0));
    let mut t = 1.0;
    let (list, _) = rt.presented("history-list").unwrap();
    let top = |rt: &Runtime<State>, day: &str| rt.presented(&format!("history-group-day-2026-12-{day}")).map(|p| p.0[1] - list[1]);
    assert_eq!(top(&rt, "13"), Some(0.0));
    rt.wheel(list[0] + 200.0, list[1] + 100.0, -120.0);
    settle(&mut rt, &mut t);
    assert_eq!(top(&rt, "13"), Some(0.0), "today's rows passed, its heading did not");
    rt.wheel(list[0] + 200.0, list[1] + 100.0, -300.0);
    settle(&mut rt, &mut t);
    assert_eq!(top(&rt, "12"), Some(0.0), "yesterday took its place");

    // Select shows the rows of the folds above: what was on screen stays there.
    let first = row(&rt, "Hotel Schgaguler");
    let at = |rt: &Runtime<State>| find_el(&rt.elements(), &first).rect[1];
    let before = at(&rt);
    click_key(&mut rt, "history-select-btn", &mut t);
    assert_eq!(at(&rt), before);
}

/// The list is read a part at a time as it is scrolled, all of it can be selected at once, and it
/// reaches past what the browser keeps in memory.
#[test]
fn a_long_history_is_read_as_it_is_scrolled() {
    let now = 1_797_177_600;
    let count = session::HISTORY_CAP + 300;
    let pages: Vec<_> = (0..count as u64).map(|i| HistoryEntry { url: format!("https://site{}.example/{i}", i % 7), title: format!("Page {i}"), visits: 1, last: now - i * 60 }).collect();
    let mut rt = demo_rt(lointain::WINDOW, |s| s.use_history(HistoryStore::in_memory(&pages)));
    let mut t = 1.0;
    let read = |rt: &Runtime<State>| rt.state.history_ui.listing.shown.as_ref().unwrap().rows.len();
    assert_eq!(read(&rt), lointain::history::PART);
    let (list, _) = rt.presented("history-list").unwrap();
    for _ in 0..4 {
        rt.wheel(list[0] + 200.0, list[1] + 200.0, -6000.0);
        settle(&mut rt, &mut t);
    }
    assert!(read(&rt) >= 3 * lointain::history::PART && read(&rt) < 2000, "{} rows read", read(&rt));
    // A page visited meanwhile is on top, and the rows on screen stay where they are.
    let on_screen = |rt: &Runtime<State>| rt.elements().iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("history-row-")) && e.rect[1] > list[1] && e.rect[1] < list[1] + 300.0).map(|e| (e.key.clone(), e.rect[1].round())).collect::<Vec<_>>();
    let before = on_screen(&rt);
    assert!(before.len() > 3);
    rt.update(|s, _| s.history_store.add(vec![HistoryEntry { url: "https://new.example/".into(), title: "New".into(), visits: 1, last: now }]));
    settle(&mut rt, &mut t);
    assert_eq!(listed_first(&rt), "New");
    assert_eq!(on_screen(&rt), before);

    // The oldest is beyond the list in memory; the database finds it.
    let oldest = format!("page {}", count - 1);
    assert!(!rt.state.history.iter().any(|h| h.title.eq_ignore_ascii_case(&oldest)));
    rt.update(|s, _| s.history_ui.search = TextEdit::new(&oldest));
    settle(&mut rt, &mut t);
    assert_eq!(read(&rt), 1);
    rt.update(|s, _| s.history_ui.search = TextEdit::new("site3.example"));
    settle(&mut rt, &mut t);
    click_key(&mut rt, "history-select-btn", &mut t);
    click_key(&mut rt, "history-select-all", &mut t);
    let of_site = (0..count).filter(|i| i % 7 == 3).count();
    assert_eq!(rt.state.history_ui.selected.len(), of_site, "all that match, read or not");
    assert!(all_texts(&rt).iter().any(|x| x == "Deselect all"));
    click_key(&mut rt, "history-bulk-remove", &mut t);
    click_key(&mut rt, "history-confirm-remove", &mut t);
    assert!(rt.presented("history-empty").is_some());
    rt.update(|s, _| s.undo_move());
    settle(&mut rt, &mut t);
    assert_eq!(rt.state.history_ui.listing.shown.as_ref().unwrap().timeline.rows.len(), of_site);
}

/// Settings → General → "Keep history for": a click applies the choice and saves it, and nothing
/// goes; a value from the file that is none of the choices is shown as it is.
#[test]
fn keep_history_for_is_chosen_in_settings_and_deletes_nothing_then() {
    let mut t = 1.0;
    let _keep_guard = crate::common::TempDirGuard::new("keep-history");
    let keep_dir = _keep_guard.0.clone();
    let mut rt = demo_rt((1320.0, 860.0), |s| {
        s.dir = keep_dir;
        s.history_expiry = lointain::history_expiry::HistoryExpiry::start(Some(s.config().history.keep_days));
        s.open_settings();
        s.settings.search = TextEdit::new("keep history");
    });
    let pages = rt.state.history.len();
    let labels: Vec<_> = ["30", "90", "180", "365", "0"].iter().map(|c| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(&format!("settings-keep-history-{c}"))).unwrap().label.unwrap()).collect();
    assert_eq!(labels, ["30 days", "90 days", "6 months", "1 year", "Forever"]);
    click_key(&mut rt, "settings-keep-history-30", &mut t);
    let saved = std::fs::read_to_string(rt.state.dir.join("config.toml")).unwrap();
    assert_eq!(Config::parse(&saved).unwrap().history.keep_days, 30);
    assert_eq!(rt.state.history.len(), pages);
    rt.update(|s, _| { let _ = s.set_setting("history.keep_days", lointain_core::config_edit::TomlValue::Int(45)); });
    settle(&mut rt, &mut t);
    let note = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("settings-keep-history-custom")).and_then(|e| e.text);
    assert_eq!(note.as_deref(), Some("Now 45 days, set in config.toml."));
    std::fs::remove_dir_all(&rt.state.dir).unwrap();
}

fn listed_first(rt: &Runtime<State>) -> String {
    rt.state.history_ui.listing.shown.as_ref().unwrap().rows[0].title.clone()
}

#[test]
fn a_visit_has_a_timestamp() {
    let mut s = State::demo();
    s.use_history(HistoryStore::in_memory(&[]));
    s.open_tab("https://example.org/guide");
    assert!(s.history[0].last >= EPOCH_TIMESTAMP_MIN, "live visits store Unix epoch seconds");
}

// ---- Private browsing, idle & pane widths -------------------------------------------------------

#[test]
fn private_browsing_isolation_for_visits_clicks_keep_modal_and_drag() {
    let mut rt = demo_rt(lointain::WINDOW, |_| {});
    let mut t = 1.0;

    let normal_space = rt.state.b.spaces[0].id;
    let initial_history_len = rt.state.history.len();

    // Enter Private Space, open a private web page -> NEVER recorded in history.
    rt.update(|s, _| {
        s.open_private();
        s.open_tab("https://secret.example/private-doc");
    });
    let private_space = rt.state.b.active_space;
    assert!(rt.state.b.in_private());
    assert_eq!(rt.state.history.len(), initial_history_len, "private visits must never enter history");

    // Open lointain://history inside Private Space.
    rt.update(|s, _| {
        s.open_history();
    });
    settle(&mut rt, &mut t);
    assert!(rt.presented("history-private-note").is_some(), "private notice shown inside Private Space");

    // Clicking a history row in Private Space opens a private tab and still never adds to history.
    let key = row(&rt, "The Dolomites — Fieldwork");
    click_key(&mut rt, &key, &mut t);
    let opened = rt.state.b.current().active.unwrap();
    assert!(rt.state.b.is_private(opened));
    assert_eq!(rt.state.history.len(), initial_history_len);

    // Keep in Space inside Private Space ONLY offers Private Space (no normal spaces, no New Space).
    assert_eq!(rt.state.history_keep_spaces(), vec![private_space]);
    rt.update(|s, _| {
        s.open_history();
        s.history_ui.modal = Some(HistoryModal::KeepInSpace {
            entries: vec![("https://sbb.ch/zurich-hb-to-bolzano".into(), "Zürich HB to Bolzano".into())],
        });
    });
    settle(&mut rt, &mut t);
    assert!(rt.presented("history-keep-new-space").is_none(), "no New Space button inside Private Space");
    assert!(rt.presented(&format!("history-keep-space-{}", normal_space.0)).is_none(), "normal Space hidden in Private Keep modal");
    assert!(rt.presented(&format!("history-keep-space-{}", private_space.0)).is_some());

    // Dragging from History in Private Space cannot drop on a normal Space dot.
    rt.update(|s, _| {
        s.history_ui.modal = None;
        s.history_drag = vec![("https://sbb.ch/zurich-hb-to-bolzano".into(), "Zürich HB to Bolzano".into())];
        s.drag = Some(Drag::history_at(1, Spot::Space(normal_space)));
        s.drop_history(Spot::Space(normal_space));
    });
    assert!(!rt.state.b.has_kept_url(normal_space, "https://sbb.ch/zurich-hb-to-bolzano"), "private drag never crosses to normal Space");

    // Outside Private Space, Private Space is never an eligible Keep target.
    rt.update(|s, _| s.switch_space(normal_space));
    assert!(!rt.state.history_keep_spaces().contains(&private_space));
}

#[test]
fn idle_frames_on_history_tab_trigger_zero_redraws_and_zero_engine_traffic() {
    let steps = vec![
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
    ];
    let (mut rt, replay) = replay_state(steps, |s| {
        seed_demo_scene(s);
        s.open_history();
    });
    let mut t = 1.0;
    settle(&mut rt, &mut t);

    let host_before = replay.borrow().host.len();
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
    assert_eq!(redraws, 0, "idle frames on History tab must trigger 0 redraws");
    assert_eq!(replay.borrow().host.len(), host_before, "idle frames on History tab must emit 0 host calls");
    assert!(replay.borrow().mismatches.is_empty());

    // Verify Split view with History renders cleanly without creating a CEF tab for History.
    let hist = rt.state.b.current().active.unwrap();
    let web = rt.state.b.new_tab(rt.state.b.active_space, "https://example.org").unwrap();
    rt.state.b.split(web, hist, Side::Right).unwrap();
    rt.frame(t + 0.1);
    assert!(!rt.state.created.contains(&hist));
}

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
            press_key_at(&mut rt, Key::Tab, &mut t);
            if rt.elements().iter().any(|e| e.key.as_deref() == Some("history-filters-btn") && e.focused) {
                reached = true;
                break;
            }
        }
        assert!(reached, "{size:?}: Tab must reach history-filters-btn");
        press_key_at(&mut rt, Key::Enter, &mut t);
        assert!(rt.state.history_ui.filters.is_some());
        // Opening via keyboard focuses the first menu option immediately; Down moves to "Today".
        assert_eq!(
            rt.elements().iter().find(|e| e.focused).and_then(|e| e.key.as_deref()),
            Some("history-date-opt-All dates")
        );
        press_key_at(&mut rt, Key::Down, &mut t);
        assert_eq!(
            rt.elements().iter().find(|e| e.focused).and_then(|e| e.key.as_deref()),
            Some("history-date-opt-Today")
        );
        press_key_at(&mut rt, Key::Enter, &mut t);
        assert_eq!(rt.state.history_ui.date, DateFilter::Today);
        assert!(rt.state.history_ui.filters.is_none());
        // Count badge now shows "1".
        let badge_txt = rt
            .elements()
            .iter()
            .find(|e| e.path.contains("history-filters-count") && e.text.is_some())
            .and_then(|e| e.text.clone());
        assert_eq!(badge_txt.as_deref(), Some("1"));
        // Reopen with Enter, navigate with Tab, then Escape closes it cleanly.
        press_key_at(&mut rt, Key::Enter, &mut t);
        assert!(rt.state.history_ui.filters.is_some());
        press_key_at(&mut rt, Key::Tab, &mut t);
        assert!(
            rt.elements()
                .iter()
                .find(|e| e.focused)
                .and_then(|e| e.key.as_deref())
                .is_some_and(|k| k.contains("-opt-")),
            "{size:?}: Tab inside open Filters menu must step across menu options"
        );
        press_key_at(&mut rt, Key::Escape, &mut t);
        assert!(rt.state.history_ui.filters.is_none());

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
        click_key_at(&mut rt, "history-filters-btn", &mut t);
        let els = rt.elements();
        let menu = find_el(&els, "history-filters-btn-menu").rect;
        assert_inside(&format!("{size:?} filters-menu"), root, menu);
        assert!(maybe_el(&els, "history-date-opt-Last 7 days").is_some());
        assert!(maybe_el(&els, "history-sort-opt-A–Z").is_some());
        assert!(maybe_el(&els, "history-group-opt-By date").is_some());
        click_key_at(&mut rt, "history-sort-opt-A–Z", &mut t);
        assert_eq!(rt.state.history_ui.sort, HistorySort::AZ);
        assert!(rt.state.history_ui.filters.is_none());

        // Select mode with ByWebsite: narrow by-site headings must stay legible (>= 90pt wide) beside page count, not truncated to "github.c…".
        click_key_at(&mut rt, "history-select-btn", &mut t);
        click_key_at(&mut rt, "history-select-all", &mut t);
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
        let group_headings: Vec<_> = els
            .iter()
            .filter(|e| {
                !e.exiting
                    && e.path.contains("history-group-")
                    && e.text.as_deref().is_some_and(|t| t.contains('.'))
            })
            .collect();
        assert!(!group_headings.is_empty(), "{size:?}: expected at least one rendered by-website group heading");
        for gh in group_headings {
            let label = gh.text.as_deref().unwrap_or("");
            let ts = gh.text_size.unwrap_or_else(|| panic!("{size:?}: missing text_size for '{label}'"));
            assert!(
                gh.rect[2] + 1.0 >= ts[0],
                "{size:?}: by-website heading '{label}' truncated to {}pt (needs {}pt)",
                gh.rect[2],
                ts[0]
            );
        }

        // Test ALL 4 dialogs inside the narrow pane on BOTH X and Y axes.
        // Dialog 1: ConfirmRemove
        click_key_at(&mut rt, "history-bulk-remove", &mut t);
        let els = rt.elements();
        assert_inside(&format!("{size:?} confirm-remove"), root, find_el(&els, "history-dialog").rect);
        assert_inside(&format!("{size:?} confirm-remove cancel"), root, find_el(&els, "history-modal-cancel").rect);
        assert_inside(&format!("{size:?} confirm-remove ok"), root, find_el(&els, "history-confirm-remove").rect);
        click_key_at(&mut rt, "history-modal-cancel", &mut t);

        // Dialog 2: KeepInSpace -> Dialog 3: NewSpace
        click_key_at(&mut rt, "history-bulk-keep", &mut t);
        let els = rt.elements();
        assert_inside(&format!("{size:?} keep-in-space"), root, find_el(&els, "history-dialog").rect);
        assert_inside(&format!("{size:?} keep cancel"), root, find_el(&els, "history-modal-cancel").rect);
        click_key_at(&mut rt, "history-keep-new-space", &mut t);
        let els = rt.elements();
        assert_inside(&format!("{size:?} new-space"), root, find_el(&els, "history-dialog").rect);
        assert_inside(&format!("{size:?} new-space input"), root, find_el(&els, "history-new-space-input").rect);
        assert_inside(&format!("{size:?} new-space submit"), root, find_el(&els, "history-new-space-submit").rect);
        click_key_at(&mut rt, "history-modal-cancel", &mut t);

        // Dialog 4: ClearHistory + range list open
        click_key_at(&mut rt, "history-clear-btn", &mut t);
        click_key_at(&mut rt, "history-clear-range-btn", &mut t);
        let els = rt.elements();
        assert_inside(&format!("{size:?} clear-modal"), root, find_el(&els, "history-dialog").rect);
        assert_inside(&format!("{size:?} clear-range-list"), root, find_el(&els, "history-clear-range-btn-menu").rect);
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
        ("history-date-btn", "history-date-btn-Custom range"),
        ("history-sort-btn", "history-sort-btn-A–Z"),
        ("history-group-btn", "history-group-btn-By website"),
    ] {
        click_key_at(&mut rt, btn, &mut t);
        let els = rt.elements();
        let b = find_el(&els, btn).rect;
        let menu = find_el(&els, &format!("{btn}-menu")).rect;
        // A menu longer than the room there is scrolls: the picked one is in view.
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
        press_key_at(&mut rt, Key::Escape, &mut t);
        assert!(!rt.state.open_menu.is(btn));
    }
    // Check bulk select + list height >= 80pt + KeepInSpace & ClearHistory+range dialogs inside 228pt pane.
    click_key_at(&mut rt, "history-select-btn", &mut t);
    click_key_at(&mut rt, "history-select-all", &mut t);
    let els = rt.elements();
    let list = find_el(&els, "history-list").rect;
    assert!(list[3] >= 80.0, "stacked-480 history-list height {}pt crushed below 80pt", list[3]);

    click_key_at(&mut rt, "history-bulk-keep", &mut t);
    let els = rt.elements();
    assert_inside("stacked-480 keep modal", root, find_el(&els, "history-dialog").rect);
    assert_inside("stacked-480 keep cancel", root, find_el(&els, "history-modal-cancel").rect);
    assert_inside("stacked-480 keep new-space", root, find_el(&els, "history-keep-new-space").rect);
    press_key_at(&mut rt, Key::Escape, &mut t);

    click_key_at(&mut rt, "history-clear-btn", &mut t);
    click_key_at(&mut rt, "history-clear-range-btn", &mut t);
    let els = rt.elements();
    assert_inside("stacked-480 clear modal", root, find_el(&els, "history-dialog").rect);
    assert_inside("stacked-480 clear range list", root, find_el(&els, "history-clear-range-btn-menu").rect);
    assert_inside("stacked-480 clear cancel", root, find_el(&els, "history-modal-cancel").rect);
    assert_inside("stacked-480 clear confirm", root, find_el(&els, "history-clear-confirm").rect);
    // The menu scrolls there: the last range is a key away.
    press_key_at(&mut rt, Key::End, &mut t);
    assert_inside("stacked-480 last range", root, find_el(&rt.elements(), "history-clear-range-btn-All history").rect);

    // The dialog's longest words (older visits stay, the ranges open) fit that pane too.
    let mut rt = run_scene("history-split", (720.0, 480.0), |s| {
        s.run(Action::FlipSplit, &mut rune::Tx::default());
        let now = s.history_ui.fixed_clock.unwrap().0;
        let again = s.history.iter().filter(|h| h.last < now - 86_400).take(2).cloned().map(|h| HistoryEntry { last: now - 60, ..h }).collect();
        s.history_store.add(again);
        s.history_ui.modal = Some(HistoryModal::ClearHistory { range: ClearRange::Today });
    });
    settle(&mut rt, &mut 0.1);
    let els = rt.elements();
    assert!(els.iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains("Older visits to 5 of them stay."))));
    let root = find_el(&els, "history-root").rect;
    for key in ["history-dialog", "history-clear-summary", "history-modal-cancel", "history-clear-confirm"] {
        assert_inside(&format!("older visits, {key}"), root, find_el(&els, key).rect);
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
            click_key_at(&mut rt, btn, &mut t);
            let els = rt.elements();
            let b = find_el(&els, btn).rect;
            let menu = find_el(&els, &format!("{btn}-menu")).rect;
            assert!(
                (menu[0] - b[0]).abs() <= 4.0,
                "{scene} {size:?} {btn}: menu x={} off from button x={}",
                menu[0],
                b[0]
            );
            press_key_at(&mut rt, Key::Escape, &mut t);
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

// ---- Dialogs, menus & keys ----------------------------------------------------------------------

#[test]
fn private_history_names_its_scope_and_the_dialog_does_too() {
    for size in [COMPACT, STANDARD] {
        let mut rt = settled_scene("history-private", size);
        let all = all_texts(&rt);
        assert!(all.iter().any(|t| t == "History from regular browsing"), "{size:?}: heading");
        assert!(all.iter().any(|t| t == "Private visits aren’t saved."), "{size:?}: subline");
        assert!(!all.iter().any(|t| t.contains("Private tabs stay out of your history")), "{size:?}: old copy gone");

        rt.update(|s, _| {
            s.history_ui.modal = Some(lointain::history::HistoryModal::ClearHistory {
                range: lointain_core::history::ClearRange::ALL[0],
            });
        });
        rt.frame(2.0);
        rt.frame(2.5);
        let summary = maybe_el(&rt.elements(), "history-clear-summary").and_then(|e| e.text.clone()).expect("summary");
        assert!(summary.contains("of regular browsing history"), "{size:?}: {summary}");
        assert!(summary.contains("Private visits aren’t saved."), "{size:?}: {summary}");
    }
}

/// The right-click menu of a row has the keys: arrows, letters, Return and Escape.
#[test]
fn the_context_menu_is_used_with_the_keys() {
    let mut rt = run_scene("history-context", (1320.0, 860.0), |_| {});
    let mut t = 0.1;
    let held = |rt: &Runtime<State>| rt.state.history_ui.context.as_ref().and_then(|c| c.keys.held());
    settle(&mut rt, &mut t);
    press_key_at(&mut rt, Key::Down, &mut t);
    assert_eq!(held(&rt), Some(0));
    press_key_at(&mut rt, Key::Up, &mut t);
    assert_eq!(held(&rt), Some(3), "it goes round");
    press_key_at(&mut rt, Key::Text("k".into()), &mut t);
    assert_eq!(held(&rt), Some(1), "Keep in Space…");
    press_key_at(&mut rt, Key::Enter, &mut t);
    assert!(rt.state.history_ui.context.is_none() && matches!(rt.state.history_ui.modal, Some(HistoryModal::KeepInSpace { .. })));

    let mut rt = run_scene("history-context", (1320.0, 860.0), |_| {});
    settle(&mut rt, &mut t);
    press_key_at(&mut rt, Key::Escape, &mut t);
    assert!(rt.state.history_ui.context.is_none() && rt.state.history_active());
}

/// A page removed with the keys leaves them on the row that takes its place.
#[test]
fn a_page_removed_with_the_keys_leaves_the_focus_on_the_next_row() {
    let mut rt = demo_rt((1320.0, 860.0), |_| {});
    let mut t = 1.0;
    for _ in 0..2 {
        let rows: Vec<String> = rt.elements().iter().filter_map(|e| e.key.clone().filter(|k| k.starts_with("history-row-") && e.focusable)).collect();
        rt.state.history_ui.focused_row = Some(rows[1].clone());
        press_key(&mut rt, Key::Function(10), Mods { shift: true, ..Mods::default() }, &mut t);
        press_key(&mut rt, Key::Text("r".into()), Mods::default(), &mut t);
        press_key(&mut rt, Key::Enter, Mods::default(), &mut t);
        assert!(rt.presented(&rows[1]).is_none(), "it is gone");
        assert!(find_el(&rt.elements(), &rows[2]).focused);
    }
    // The only one left of a search leaves them in the search.
    let left = rt.state.history_ui.listing.shown.as_ref().unwrap().rows[0].title.clone();
    rt.update(move |s, _| s.history_ui.search = TextEdit::new(&left));
    settle(&mut rt, &mut t);
    let rows: Vec<String> = rt.elements().iter().filter_map(|e| e.key.clone().filter(|k| k.starts_with("history-row-") && e.focusable)).collect();
    assert_eq!(rows.len(), 1, "{rows:?}");
    rt.state.history_ui.focused_row = Some(rows[0].clone());
    press_key(&mut rt, Key::Function(10), Mods { shift: true, ..Mods::default() }, &mut t);
    press_key(&mut rt, Key::Text("r".into()), Mods::default(), &mut t);
    press_key(&mut rt, Key::Enter, Mods::default(), &mut t);
    assert!(rt.presented(&rows[0]).is_none() && find_el(&rt.elements(), "history-search").focused);
}

/// Near an edge it stays whole inside the page, by its real size.
#[test]
fn the_context_menu_stays_inside_the_page() {
    for size in [(1320.0, 860.0), (720.0, 480.0)] {
        for one in [true, false] {
            // The corner of the page, which is where a right click can be at most.
            let page = find_el(&run_scene("history-context", size, |_| {}).elements(), "history-root").rect;
            let mut rt = run_scene("history-context", size, |s| {
                let ctx = s.history_ui.context.as_mut().unwrap();
                ctx.pos = [page[2] - 2.0, page[3] - 2.0];
                if !one {
                    ctx.rows.push(ctx.rows[0].clone());
                }
            });
            let mut t = 0.1;
            settle(&mut rt, &mut t);
            let els = rt.elements();
            assert_inside(&format!("{size:?} one: {one}"), find_el(&els, "history-root").rect, find_el(&els, "history-menu").rect);
        }
    }
}

/// A shortcut of the browser goes past the context menu, and Escape closes it with anything held.
#[test]
fn the_context_menu_leaves_the_shortcuts_alone() {
    let held = |rt: &Runtime<State>| rt.state.history_ui.context.as_ref().map(|c| c.keys.held());
    let cmd = Mods { cmd: true, ..Mods::default() };
    let mut t = 0.1;
    let mut rt = run_scene("history-context", (1320.0, 860.0), |_| {});
    settle(&mut rt, &mut t);
    press_key(&mut rt, Key::Down, cmd, &mut t);
    assert_eq!(held(&rt), Some(None), "nothing is lit");
    // So does a key with nothing held that it has no use for.
    rt.state.history_ui.focused_row = Some(row(&rt, "The Dolomites — Fieldwork"));
    press_key(&mut rt, Key::Function(10), Mods { shift: true, ..Mods::default() }, &mut t);
    assert_eq!(held(&rt), Some(Some(0)), "Shift F10 opens the menu of the row with the focus");
    let (menu, on) = (rt.presented("history-menu").unwrap().0, rt.presented(rt.state.history_ui.focused_row.as_deref().unwrap()).unwrap().0);
    assert!(menu[1] >= on[1] + on[3] && menu[1] < on[1] + on[3] + 12.0, "under that row: {menu:?}, {on:?}");
    // ⌘F goes to the search, and ⌘W to the tab.
    press_cmd(&mut rt, 'f', false, &mut t);
    assert!(held(&rt).is_none() && find_el(&rt.elements(), "history-search").focused);
    press_cmd(&mut rt, 'w', false, &mut t);
    assert!(!rt.state.history_active(), "the tab closes");

    let mut rt = run_scene("history-context", (1320.0, 860.0), |_| {});
    settle(&mut rt, &mut t);
    press_key(&mut rt, Key::Escape, cmd, &mut t);
    assert_eq!(held(&rt), None);
}

/// The Filters menu, where the keys go round, Tab too, from the button and from its rows.
#[test]
fn the_filters_menu_goes_round_with_the_arrows_and_tab() {
    let mut rt = run_scene("history-split", (720.0, 480.0), |_| {});
    let mut t = 0.1;
    let held = |rt: &Runtime<State>| rt.state.history_ui.filters.as_ref().and_then(|k| k.held());
    let (none, shift) = (Mods::default(), Mods { shift: true, ..Mods::default() });
    click_key(&mut rt, "history-filters-btn", &mut t);
    press_key(&mut rt, Key::Tab, none, &mut t);
    press_key(&mut rt, Key::Tab, none, &mut t);
    assert_eq!(held(&rt), Some(1), "Tab, from the button and from a row");
    press_key(&mut rt, Key::Up, none, &mut t);
    press_key(&mut rt, Key::Tab, shift, &mut t);
    let last = held(&rt).expect("it goes round and not out of the menu");
    press_key(&mut rt, Key::Down, none, &mut t);
    assert_eq!((held(&rt), last > 5), (Some(0), true));
    press_key(&mut rt, Key::Enter, none, &mut t);
    assert!(rt.state.history_ui.filters.is_none());
    assert!(find_el(&rt.elements(), "history-filters-btn").focused, "the focus is back on the button");
}
