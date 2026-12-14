//! Targeted regression tests for the native History Timeline tab (`lointain://history`).
//! Covers lifecycle, interactions, drag-to-keep, right-click & Shift+F10 context menu,
//! selection/bulk, filters & custom range, clear confirmation, persistence & backcompat,
//! private browsing isolation, and idle 0-redraw performance.

use std::cell::RefCell;
use std::rc::Rc;

use lointain::drag::{Drag, Spot};
use lointain::history::{HistoryModal, RowContextMenu, seed_demo_scene};
use lointain::state::State;
use lointain_core::commands::HistoryEntry;
use lointain_core::config::Config;
use lointain_core::history::{
    ClearRange, DateFilter, EPOCH_TIMESTAMP_MIN, HistoryGroup, HistoryQuery, HistorySort,
    LocalDate, LocalStamp, build_timeline, clear_urls,
};
use lointain_core::session;
use lointain_core::theme::Theme;
use lointain_core::url;
use lointain_core::{Browser, Section, Side};
use lointain_engine::seam::{Replay, Step};
use lointain_engine::{Command, Event};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime, TextEdit};

fn replay_state(steps: Vec<Step>, tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(steps);
    let dir = std::path::PathBuf::from("/nonexistent");
    let config = Config::default();
    let mut s = State::with(
        dir,
        config.clone(),
        Theme::default_theme(),
        Browser::first_run(&config.spaces),
        vec![],
        Default::default(),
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

fn all_texts(rt: &Runtime<State>) -> Vec<String> {
    rt.elements()
        .iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.text.clone())
        .collect()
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

fn utc_stamp(ts: u64) -> Option<LocalStamp> {
    if ts < EPOCH_TIMESTAMP_MIN {
        return None;
    }
    let days = (ts / 86_400) as i64;
    let rem = ts % 86_400;
    Some(LocalStamp {
        date: LocalDate::from_days_since_epoch(days),
        hour: (rem / 3600) as u8,
        minute: ((rem % 3600) / 60) as u8,
    })
}

#[test]
fn history_opens_via_shortcut_command_bar_and_url_with_normal_tab_lifecycle() {
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(Some(false))),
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
    let saved = session::save(&rt.state.b, &rt.state.history);
    let (restored_b, _) = session::restore(&saved).expect("session restores cleanly");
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
    click_key(&mut rt, "history-row-7", &mut t);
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
    rt.state.history_ui.focused_url = Some(sample_url.into());
    press_key(&mut rt, Key::Function(10), Mods { shift: true, ..Default::default() }, &mut t);
    assert!(rt.state.history_ui.context.is_some(), "Shift+F10 opens row context menu");
    let ctx_texts = all_texts(&rt);
    assert!(ctx_texts.iter().any(|x| x == "Open page"));
    assert!(ctx_texts.iter().any(|x| x == "Keep in Space…"));
    assert!(ctx_texts.iter().any(|x| x == "Remove from history"));

    // Click "Keep in Space…" -> opens Keep modal.
    click_key(&mut rt, "history-ctx-keep", &mut t);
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
    rt.update(|s, _| {
        s.history_ui.context = Some(RowContextMenu {
            entries: vec![(sample_url.into(), sample_title.into())],
            primary_url: sample_url.into(),
            pos: [240.0, 180.0],
        });
    });
    settle(&mut rt, &mut t);
    click_key(&mut rt, "history-ctx-remove", &mut t);
    assert_eq!(rt.state.history.len(), before - 1);
    assert!(!rt.state.history.iter().any(|h| h.url == sample_url));
    rt.state.undo_move();
    assert_eq!(rt.state.history.len(), before);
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
    click_key(&mut rt, "history-row-0", &mut t);
    click_key(&mut rt, "history-row-1", &mut t);
    assert_eq!(rt.state.history_ui.selected.len(), 2);
    click_key(&mut rt, "history-bulk-remove", &mut t);
    assert!(matches!(rt.state.history_ui.modal, Some(HistoryModal::ConfirmRemove { .. })));
    assert!(all_texts(&rt).iter().any(|x| x == "Remove 2 pages?"));

    // Confirm removal, then Undo restores both entries.
    click_key(&mut rt, "history-confirm-remove", &mut t);
    assert_eq!(rt.state.history.len(), 16);
    assert!(!rt.state.history_ui.multi);
    rt.state.undo_move();
    assert_eq!(rt.state.history.len(), 18);
}

#[test]
fn filters_custom_range_sort_group_and_empty_reset() {
    let mut rt = demo_rt(lointain::WINDOW, |_| {});
    let mut t = 1.0;

    // Default By date renders timeline rail for multi-row day groups.
    assert!(rt.presented("history-rail-day-2026-12-13").is_some(), "ByDate shows timeline rail");

    // Switch to Custom range via Date menu.
    click_key(&mut rt, "history-date-btn", &mut t);
    click_key(&mut rt, "history-date-opt-Custom range", &mut t);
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

    // Switch to By website -> rail disappears.
    click_key(&mut rt, "history-group-btn", &mut t);
    click_key(&mut rt, "history-group-opt-By website", &mut t);
    assert_eq!(rt.state.history_ui.group, HistoryGroup::ByWebsite);
    assert!(rt.presented("history-rail-day-2026-12-13").is_none());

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
    click_key(&mut rt, "history-clear-opt-Today", &mut t);
    assert!(
        all_texts(&rt).iter().any(|x| x.contains("Remove 7 pages across all websites")),
        "Clear history count must ignore active search filter"
    );

    // Confirm clearing Today -> removes 7 entries, kept link in Personal Space stays intact, Undo restores them!
    click_key(&mut rt, "history-clear-confirm", &mut t);
    assert_eq!(rt.state.history.len(), 11);
    assert!(rt.state.b.has_kept_url(personal, "https://fieldwork.press/the-dolomites-fieldwork"));
    rt.update(|s, _| s.undo_move());
    assert_eq!(rt.state.history.len(), 18);

    // When history is empty, Clear history confirm button is disabled.
    rt.update(|s, _| {
        s.history.clear();
        s.history_ui.modal = Some(HistoryModal::ClearHistory {
            range: ClearRange::LastHour,
            range_open: false,
        });
    });
    settle(&mut rt, &mut t);
    let els = rt.elements();
    let confirm = els.iter().find(|e| e.key.as_deref() == Some("history-clear-confirm")).unwrap();
    assert!(!confirm.focusable, "confirm button must be disabled when count == 0");
}

#[test]
fn real_persistence_timestamps_and_legacy_small_counter_backcompat() {
    let mut s = State::demo();
    s.history.clear();
    // Real visit records Unix epoch seconds >= EPOCH_TIMESTAMP_MIN.
    s.open_tab("https://example.org/guide");
    assert_eq!(s.history.len(), 1);
    assert!(s.history[0].last >= EPOCH_TIMESTAMP_MIN, "live visits store Unix epoch seconds");

    // Add a legacy small monotonic counter entry (from pre-timestamp session.json).
    s.history.push(HistoryEntry {
        url: "https://legacy.example/archive".into(),
        title: "Legacy Archive".into(),
        visits: 2,
        last: 42,
    });

    // Save & reload round-trip preserves both entries verbatim.
    let saved = session::save(&s.b, &s.history);
    let (_, loaded_history) = session::restore(&saved).expect("loads cleanly");
    assert_eq!(loaded_history.len(), 2);
    assert_eq!(loaded_history[1].last, 42);

    // Timeline places legacy entry in "Earlier" under All dates, excludes it from Today/Last7Days,
    // and includes it in ClearRange::All.
    let now = s.history[0].last + 120;
    let today = LocalDate::from_days_since_epoch((now / 86_400) as i64);
    let q_all = HistoryQuery {
        search: "",
        date: DateFilter::All,
        from: None,
        to: None,
        sort: HistorySort::MostRecent,
        group: HistoryGroup::ByDate,
    };
    let all = build_timeline(&loaded_history, &q_all, today, utc_stamp);
    assert!(all.iter().any(|sec| sec.key == "day-earlier" && sec.label == "Earlier" && sec.rows.len() == 1 && sec.rows[0].stamp.is_none()));

    let q_today = HistoryQuery {
        date: DateFilter::Today,
        ..q_all
    };
    let only_today = build_timeline(&loaded_history, &q_today, today, utc_stamp);
    assert_eq!(only_today.iter().map(|sec| sec.rows.len()).sum::<usize>(), 1);

    assert_eq!(clear_urls(&loaded_history, ClearRange::All, now, today, utc_stamp).len(), 2);
    assert_eq!(clear_urls(&loaded_history, ClearRange::Today, now, today, utc_stamp).len(), 1);
}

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
    click_key(&mut rt, "history-row-0", &mut t);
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
        Step::Sent(Command::SetColorScheme(Some(false))),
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
