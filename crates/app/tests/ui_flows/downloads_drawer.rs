//! Headless integration tests for the in-place Downloads sidebar drawer (`downloads_drawer`)
//! and native local file drag seam (`file_drag`).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use lointain::downloads::{self, Item};
use lointain::file_drag;
use lointain::state::State;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_core::url as core_url;
use lointain_core::{Browser, TabId};
use lointain_engine::seam::{Command, Host, Replay, Step};
use lointain_engine::{Download, DownloadState, Event};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime, Tx};

use crate::common::{all_texts, assert_state_invariants, main_runtime, press, send_key, type_text};

const TAB: u64 = 3;

fn build_app(
    steps: Vec<Step>,
    tweak: impl FnOnce(&mut State),
) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(steps);
    let name = std::thread::current().name().unwrap_or("dl-drawer").replace("::", "-");
    let dir = std::env::temp_dir().join(format!("lointain-dl-drawer-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = State::with(
        dir,
        Config::default(),
        Theme::default_theme(),
        Browser::first_run(&Config::default().spaces),
        vec![],
        Default::default(),
        engine,
    );
    s.set_keymap(Default::default());
    s.bar_inline = true;
    tweak(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    (rt, replay)
}

fn with_open_page(
    extra_sent: &[Command],
    tweak: impl FnOnce(&mut State),
) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let mut steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
    ];
    for c in extra_sent {
        steps.push(Step::Sent(c.clone()));
    }
    build_app(steps, move |s| {
        let sp = s.b.active_space;
        let id = s.b.new_tab(sp, "https://fieldnotes.co/italy-trip").unwrap();
        assert_eq!(id, TabId(TAB));
        s.b.tab_mut(id).unwrap().title = "Dolomites itinerary".into();
        s.b.tab_mut(id).unwrap().loading = false;
        s.created.insert(id);
        s.b.select_tab(id).unwrap();
        tweak(s);
    })
}

fn settle(rt: &mut Runtime<State>) {
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
}

fn element_by_key(rt: &Runtime<State>, key: &str) -> Option<rune::ElementInfo> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn rect_of(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    let e = element_by_key(rt, key).unwrap_or_else(|| panic!("missing element {key:?}"));
    e.rect
}

fn click_key(rt: &mut Runtime<State>, key: &str) {
    let _ = rect_of(rt, key);
    rt.click(key);
    settle(rt);
}

fn texts_in(rt: &Runtime<State>, key: &str) -> Vec<String> {
    let all = rt.elements();
    let Some(root) = all.iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting) else {
        return vec![];
    };
    let [rx, ry, rw, rh] = root.rect;
    all.into_iter()
        .filter(|e| {
            !e.exiting
                && e.rect[0] >= rx - 1.0
                && e.rect[1] >= ry - 1.0
                && e.rect[0] + e.rect[2] <= rx + rw + 1.0
                && e.rect[1] + e.rect[3] <= ry + rh + 1.0
        })
        .filter_map(|e| e.text)
        .collect()
}

fn press_key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    settle(rt);
}

fn make_item(id: u32, name: &str, path: &str, state: DownloadState, started_unix: u64, private: bool) -> Item {
    Item {
        id,
        name: name.into(),
        path: path.into(),
        received: if state == DownloadState::Done { 142_000 } else { 12_000_000 },
        total: if state == DownloadState::Done { 142_000 } else { 26_000_000 },
        speed: if state == DownloadState::Going { 2_400_000 } else { 0 },
        state,
        started: Instant::now(),
        started_unix,
        url: if private { String::new() } else { format!("https://example.com/{name}") },
        private,
    }
}

#[test]
fn downloads_replaces_sidebar_in_place_and_back_or_esc_returns_to_tabs_keeping_page_visible() {
    let (mut rt, replay) = with_open_page(&[], |_| {});
    assert!(!rt.state.downloads_drawer.open);
    assert!(element_by_key(&rt, "tab-list").is_some(), "tabs sidebar visible initially");
    assert!(element_by_key(&rt, "downloads-sidebar").is_none());

    // Open via sidebar Downloads button.
    click_key(&mut rt, "sidebar-downloads");
    assert!(rt.state.downloads_drawer.open);
    assert!(element_by_key(&rt, "downloads-sidebar").is_some(), "Downloads replaces sidebar in place");
    assert!(element_by_key(&rt, "tab-list").is_none(), "tab list is replaced while Downloads is open");
    assert_eq!(rt.state.b.current().active, Some(TabId(TAB)), "active website stays visible");
    assert!(replay.borrow().mismatches.is_empty(), "opening Downloads sends no tab navigation");

    // Back button returns to tabs.
    click_key(&mut rt, "downloads-back");
    assert!(!rt.state.downloads_drawer.open);
    assert!(element_by_key(&rt, "tab-list").is_some());
    assert_eq!(rt.state.b.current().active, Some(TabId(TAB)));

    // Open via Action::Downloads and return via Escape.
    rt.update(|s, tx| s.run(lointain_core::commands::Action::Downloads, tx));
    settle(&mut rt);
    assert!(rt.state.downloads_drawer.open);
    press_key(&mut rt, Key::Escape);
    assert!(!rt.state.downloads_drawer.open, "Escape returns to tabs");
    assert!(element_by_key(&rt, "tab-list").is_some());

    // Open again and return via footer "Tabs" button.
    click_key(&mut rt, "sidebar-downloads");
    assert!(rt.state.downloads_drawer.open);
    click_key(&mut rt, "downloads-tabs-btn");
    assert!(!rt.state.downloads_drawer.open, "Tabs footer button returns to tabs");
    assert!(element_by_key(&rt, "tab-list").is_some());
    assert_eq!(rt.state.b.current().active, Some(TabId(TAB)));
}

#[test]
fn grouped_searchable_downloads_and_pause_resume_retry_cancel_clear() {
    let now = downloads::now_unix();
    let yesterday = now.saturating_sub(86_400);
    let expected = [
        Command::PauseDownload(10),
        Command::ResumeDownload(10),
        Command::StartDownload { tab: TAB, url: "https://example.com/Alta Via.gpx".into() },
        Command::CancelDownload(10),
    ];
    let (mut rt, replay) = with_open_page(&expected, |s| {
        s.downloads = vec![
            make_item(1, "Alta Via.gpx", "/tmp/Alta Via.gpx", DownloadState::Failed, yesterday, false),
            make_item(2, "Hotel booking.pdf", "/tmp/Hotel booking.pdf", DownloadState::Done, now, false),
            make_item(10, "Trail maps.zip", "/tmp/Trail maps.zip", DownloadState::Going, now, false),
        ];
        s.downloads_drawer.open = true;
    });

    let shown = texts_in(&rt, "downloads-sidebar");
    assert!(shown.iter().any(|t| t == "IN PROGRESS"), "missing IN PROGRESS: {shown:?}");
    assert!(shown.iter().any(|t| t == "TODAY"), "missing TODAY: {shown:?}");
    assert!(shown.iter().any(|t| t == "YESTERDAY"), "missing YESTERDAY: {shown:?}");
    assert!(shown.iter().any(|t| t == "3 files"), "missing count: {shown:?}");

    // Pause -> pending until CEF confirms Paused -> Resume -> pending until CEF confirms Going.
    click_key(&mut rt, "dl-pause-10");
    assert_eq!(rt.state.downloads.iter().find(|i| i.id == 10).unwrap().state, DownloadState::Going);
    assert!(texts_in(&rt, "downloads-sidebar").iter().any(|t| t == "Pausing…"));
    assert!(element_by_key(&rt, "dl-pause-10").is_some(), "pause control stays until CEF confirms Paused");
    assert!(element_by_key(&rt, "dl-resume-10").is_none(), "resume control must not appear before CEF confirms Paused");
    // Extra click while pending must not send a duplicate PauseDownload.
    click_key(&mut rt, "dl-pause-10");

    // CEF confirms Paused -> row and controls reflect Paused.
    replay.borrow_mut().deliver(Event::Download(Download {
        id: 10,
        name: "Trail maps.zip".into(),
        path: "/tmp/Trail maps.zip".into(),
        received: 12_000_000,
        total: 26_000_000,
        speed: 0,
        state: DownloadState::Paused,
        url: "https://example.com/Trail maps.zip".into(),
        private: false,
    }));
    settle(&mut rt);
    assert_eq!(rt.state.downloads.iter().find(|i| i.id == 10).unwrap().state, DownloadState::Paused);
    assert!(texts_in(&rt, "downloads-sidebar").iter().any(|t| t == "Paused"));
    assert!(element_by_key(&rt, "dl-resume-10").is_some());

    // Click Resume -> pending until CEF confirms Going.
    click_key(&mut rt, "dl-resume-10");
    assert_eq!(rt.state.downloads.iter().find(|i| i.id == 10).unwrap().state, DownloadState::Paused);
    assert!(texts_in(&rt, "downloads-sidebar").iter().any(|t| t == "Resuming…"));
    assert!(element_by_key(&rt, "dl-resume-10").is_some(), "resume control stays until CEF confirms Going");
    assert!(element_by_key(&rt, "dl-pause-10").is_none(), "pause control must not appear before CEF confirms Going");
    // Extra click while pending must not send a duplicate ResumeDownload.
    click_key(&mut rt, "dl-resume-10");

    // CEF confirms Going -> row and controls reflect Going.
    replay.borrow_mut().deliver(Event::Download(Download {
        id: 10,
        name: "Trail maps.zip".into(),
        path: "/tmp/Trail maps.zip".into(),
        received: 13_000_000,
        total: 26_000_000,
        speed: 2_400_000,
        state: DownloadState::Going,
        url: "https://example.com/Trail maps.zip".into(),
        private: false,
    }));
    settle(&mut rt);
    assert_eq!(rt.state.downloads.iter().find(|i| i.id == 10).unwrap().state, DownloadState::Going);
    assert!(element_by_key(&rt, "dl-pause-10").is_some());

    // Retry failed download.
    click_key(&mut rt, "dl-retry-1");

    // Live search filters rows.
    rt.update(|s, tx| {
        s.downloads_drawer.query = rune::TextEdit::new("hotel");
        tx.instant();
    });
    settle(&mut rt);
    let filtered = texts_in(&rt, "downloads-files");
    assert!(filtered.iter().any(|t| t.contains("Hotel booking")), "filtered: {filtered:?}");
    assert!(!filtered.iter().any(|t| t.contains("Trail maps")), "non-match hidden: {filtered:?}");

    // No match state.
    rt.update(|s, tx| {
        s.downloads_drawer.query = rune::TextEdit::new("zzzz-no-match");
        tx.instant();
    });
    settle(&mut rt);
    assert!(texts_in(&rt, "downloads-files").iter().any(|t| t == "No downloads found"));

    // Clear search button restores all items.
    click_key(&mut rt, "downloads-search-clear");
    assert!(rt.state.downloads_drawer.query.text.is_empty());

    // Clear finished removes Done + Failed while keeping Going (#10).
    click_key(&mut rt, "downloads-drawer-clear");
    assert_eq!(rt.state.downloads.iter().map(|i| i.id).collect::<Vec<_>>(), vec![10]);

    // Cancel running download sends CancelDownload and removes it.
    click_key(&mut rt, "dl-dismiss-10");
    assert!(rt.state.downloads.is_empty());
    assert!(replay.borrow().mismatches.is_empty(), "mismatches: {:?}", replay.borrow().mismatches);
    assert!(replay.borrow().finished(), "all expected commands played");
}

#[test]
fn real_completed_local_file_is_draggable_without_blocking_page_input_and_incomplete_is_not() {
    let dir = std::env::temp_dir().join(format!("lointain-dl-drag-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let real_file = dir.join("Hotel booking.pdf");
    std::fs::write(&real_file, b"%PDF-1.4\nhello\n").expect("write real local file");
    let real_path = real_file.to_string_lossy().to_string();
    let now = downloads::now_unix();

    let (mut rt, replay) = with_open_page(&[], |s| {
        s.downloads = vec![
            make_item(20, "Hotel booking.pdf", &real_path, DownloadState::Done, now, false),
            make_item(21, "Trail maps.zip", &real_path, DownloadState::Going, now, false),
            make_item(22, "Missing.pdf", "/tmp/lointain-does-not-exist-999999.pdf", DownloadState::Done, now, false),
        ];
        s.downloads_drawer.open = true;
    });

    // Verify file drag seam directly on all three items.
    let done_item = rt.state.downloads.iter().find(|i| i.id == 20).unwrap();
    let drag_item = file_drag::drag_item(done_item, false, rune::Color::WHITE).expect("completed real file is draggable");
    assert_eq!(drag_item.paths(), &[real_file.clone()]);
    assert!(drag_item.offers(rune::DragOperation::Copy));
    assert!(!drag_item.allows_move());
    assert!(drag_item.drops_within_app(), "must allow drop into same-process CEF page");

    let going_item = rt.state.downloads.iter().find(|i| i.id == 21).unwrap();
    assert!(file_drag::drag_item(going_item, false, rune::Color::WHITE).is_none(), "in-progress file not draggable");
    let missing_item = rt.state.downloads.iter().find(|i| i.id == 22).unwrap();
    assert!(file_drag::drag_item(missing_item, false, rune::Color::WHITE).is_none(), "missing file not draggable");

    // Verify Rune element tree marks ONLY the real completed file row as `drag_out`!
    let e_done = element_by_key(&rt, "dl-row-20").expect("completed row");
    let e_going = element_by_key(&rt, "dl-row-21").expect("going row");
    let e_missing = element_by_key(&rt, "dl-row-22").expect("missing row");
    assert!(e_done.drag_out, "completed existing local file row must mount Rune native drag_out");
    assert!(!e_going.drag_out, "in-progress row must NOT mount drag_out");
    assert!(!e_missing.drag_out, "missing local file row must NOT mount drag_out");

    // Dragging the completed row must NEVER set `Host::PagesIgnoreMouse(true)` (preserves CEF drop target & website input).
    let [x, y, w, h] = e_done.rect;
    rt.pointer_down(x + w * 0.5, y + h * 0.5);
    for i in 1..=6 {
        rt.pointer_move(x + w * 0.5 + i as f32 * 30.0, y + h * 0.5);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(x + w * 0.5 + 180.0, y + h * 0.5);
    settle(&mut rt);
    assert!(
        !replay.borrow().host.iter().any(|h| matches!(h, Host::PagesIgnoreMouse(true))),
        "file drag must never make CEF pages ignore mouse events"
    );

    let _ = std::fs::remove_file(&real_file);
    let _ = std::fs::remove_dir(&dir);
}

#[test]
fn private_downloads_are_strictly_isolated_from_normal_drawer_and_purged_on_end_private() {
    let dir = std::env::temp_dir().join(format!("lointain-dl-priv-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let secret_file = dir.join("secret-dossier.pdf");
    std::fs::write(&secret_file, b"%PDF-1.4\nsecret\n").expect("write secret temp file");
    let secret_path = secret_file.to_string_lossy().to_string();
    let now = downloads::now_unix();

    let (mut rt, replay) = with_open_page(&[Command::FocusUi, Command::FocusPage(TAB), Command::EndPrivate], |s| {
        s.downloads = vec![
            make_item(30, "public-guide.pdf", "/tmp/public-guide.pdf", DownloadState::Done, now, false),
            make_item(31, "secret-dossier.pdf", &secret_path, DownloadState::Done, now, true),
        ];
        s.downloads_drawer.open = true;
    });

    // Normal space: private download is completely invisible and undraggable.
    let normal_texts = texts_in(&rt, "downloads-sidebar");
    assert!(normal_texts.iter().any(|t| t == "public-guide.pdf"));
    assert!(!normal_texts.iter().any(|t| t.contains("secret-dossier")), "private download leaked in normal space: {normal_texts:?}");
    assert!(normal_texts.iter().any(|t| t == "1 file"), "count must exclude private downloads: {normal_texts:?}");
    assert!(element_by_key(&rt, "dl-row-31").is_none());
    let priv_item = rt.state.downloads.iter().find(|i| i.id == 31).unwrap();
    assert!(file_drag::drag_item(priv_item, false, rune::Color::WHITE).is_none());

    // Enter Private browsing: private download becomes visible & draggable.
    rt.update(|s, tx| {
        s.open_private();
        tx.instant();
    });
    settle(&mut rt);
    let priv_texts = texts_in(&rt, "downloads-sidebar");
    assert!(priv_texts.iter().any(|t| t == "secret-dossier.pdf"), "private download visible in private mode: {priv_texts:?}");
    assert!(element_by_key(&rt, "dl-row-31").is_some_and(|e| e.drag_out));

    // End Private browsing: private download is purged; normal download survives.
    rt.update(|s, tx| {
        s.end_private();
        tx.instant();
    });
    settle(&mut rt);
    assert!(rt.state.downloads.iter().all(|i| i.id != 31), "private download purged on end_private");
    assert!(rt.state.downloads.iter().any(|i| i.id == 30), "normal download survives end_private");
    let _ = replay;

    let _ = std::fs::remove_file(&secret_file);
    let _ = std::fs::remove_dir(&dir);
}

#[test]
fn download_events_with_paused_state_round_trip() {
    let (mut rt, replay) = with_open_page(&[], |s| {
        s.downloads_drawer.open = true;
    });
    replay.borrow_mut().deliver(Event::Download(Download {
        id: 50,
        name: "dataset.tar.gz".into(),
        path: "/tmp/dataset.tar.gz".into(),
        received: 5_000_000,
        total: 20_000_000,
        speed: 0,
        state: DownloadState::Paused,
        url: "https://example.com/dataset.tar.gz".into(),
        private: false,
    }));
    settle(&mut rt);
    assert_eq!(rt.state.downloads.len(), 1);
    assert_eq!(rt.state.downloads[0].state, DownloadState::Paused);
    assert!(element_by_key(&rt, "dl-resume-50").is_some(), "Paused item shows Resume button");
    assert_eq!(
        rt.state.toast.active_for(false).map(|t| t.message.as_str()),
        Some("Paused dataset.tar.gz"),
        "paused download event must show paused toast"
    );
}

#[test]
fn pause_and_resume_update_download_toast_only_on_cef_confirmation_in_matching_lane() {
    let expected = [Command::PauseDownload(60), Command::ResumeDownload(60), Command::PauseDownload(62)];
    let (mut rt, replay) = with_open_page(&expected, |s| {
        s.downloads_drawer.open = true;
    });
    let mk = |id: u32, name: &str, state: DownloadState, private: bool| Download {
        id,
        name: name.into(),
        path: format!("/tmp/{name}"),
        received: 1_000_000,
        total: 5_000_000,
        speed: if state == DownloadState::Going { 500_000 } else { 0 },
        state,
        url: format!("https://example.com/{name}"),
        private,
    };

    // Start a running download -> toast says "Downloading ...".
    replay.borrow_mut().deliver(Event::Download(mk(60, "archive.bin", DownloadState::Going, false)));
    settle(&mut rt);
    assert_eq!(rt.state.toast.active_for(false).map(|t| t.message.as_str()), Some("Downloading archive.bin"));

    // Click Pause -> sends PauseDownload, keeps CEF-confirmed Going state and shows "Pausing…"
    // consistently with toast still reading "Downloading ...".
    click_key(&mut rt, "dl-pause-60");
    assert_eq!(rt.state.downloads.iter().find(|i| i.id == 60).unwrap().state, DownloadState::Going);
    assert_eq!(downloads::pending_op(&rt.state, 60), Some(downloads::PendingOp::Pausing));
    assert!(texts_in(&rt, "downloads-files").iter().any(|t| t == "Pausing…"));
    assert!(element_by_key(&rt, "dl-pause-60").is_some());
    assert!(element_by_key(&rt, "dl-resume-60").is_none());
    assert_eq!(
        rt.state.toast.active_for(false).map(|t| t.message.as_str()),
        Some("Downloading archive.bin"),
        "pause must wait for CEF confirmation before changing toast"
    );

    // An in-flight Going progress tick before CEF processes pause must NOT clear Pausing…,
    // must NOT flip controls, and must NOT push a bogus "Resumed" toast.
    replay.borrow_mut().deliver(Event::Download(mk(60, "archive.bin", DownloadState::Going, false)));
    settle(&mut rt);
    assert_eq!(rt.state.downloads.iter().find(|i| i.id == 60).unwrap().state, DownloadState::Going);
    assert_eq!(downloads::pending_op(&rt.state, 60), Some(downloads::PendingOp::Pausing));
    assert!(texts_in(&rt, "downloads-files").iter().any(|t| t == "Pausing…"));
    assert_eq!(rt.state.toast.active_for(false).map(|t| t.message.as_str()), Some("Downloading archive.bin"));

    // CEF confirms Paused -> row, controls, and toast update together to Paused.
    replay.borrow_mut().deliver(Event::Download(mk(60, "archive.bin", DownloadState::Paused, false)));
    settle(&mut rt);
    assert_eq!(rt.state.downloads.iter().find(|i| i.id == 60).unwrap().state, DownloadState::Paused);
    assert_eq!(downloads::pending_op(&rt.state, 60), None);
    assert!(texts_in(&rt, "downloads-files").iter().any(|t| t == "Paused"));
    assert!(element_by_key(&rt, "dl-resume-60").is_some());
    assert!(element_by_key(&rt, "dl-pause-60").is_none());
    assert_eq!(rt.state.toast.active_for(false).map(|t| t.message.as_str()), Some("Paused archive.bin"));

    // Click Resume -> sends ResumeDownload, keeps CEF-confirmed Paused state and shows "Resuming…"
    // consistently with toast still reading "Paused ...".
    click_key(&mut rt, "dl-resume-60");
    assert_eq!(rt.state.downloads.iter().find(|i| i.id == 60).unwrap().state, DownloadState::Paused);
    assert_eq!(downloads::pending_op(&rt.state, 60), Some(downloads::PendingOp::Resuming));
    assert!(texts_in(&rt, "downloads-files").iter().any(|t| t == "Resuming…"));
    assert!(element_by_key(&rt, "dl-resume-60").is_some());
    assert!(element_by_key(&rt, "dl-pause-60").is_none());
    assert_eq!(
        rt.state.toast.active_for(false).map(|t| t.message.as_str()),
        Some("Paused archive.bin"),
        "resume must wait for CEF confirmation before changing toast"
    );

    // A stale in-flight Paused tick while resuming must keep "Resuming…" and not re-emit "Paused".
    replay.borrow_mut().deliver(Event::Download(mk(60, "archive.bin", DownloadState::Paused, false)));
    settle(&mut rt);
    assert_eq!(downloads::pending_op(&rt.state, 60), Some(downloads::PendingOp::Resuming));
    assert!(texts_in(&rt, "downloads-files").iter().any(|t| t == "Resuming…"));
    assert_eq!(rt.state.toast.active_for(false).map(|t| t.message.as_str()), Some("Paused archive.bin"));

    // CEF confirms Going -> row, controls, and toast update together to Resumed/Going.
    replay.borrow_mut().deliver(Event::Download(mk(60, "archive.bin", DownloadState::Going, false)));
    settle(&mut rt);
    assert_eq!(rt.state.downloads.iter().find(|i| i.id == 60).unwrap().state, DownloadState::Going);
    assert_eq!(downloads::pending_op(&rt.state, 60), None);
    assert!(element_by_key(&rt, "dl-pause-60").is_some());
    assert!(element_by_key(&rt, "dl-resume-60").is_none());
    assert_eq!(rt.state.toast.active_for(false).map(|t| t.message.as_str()), Some("Resumed archive.bin"));

    // If a download finishes in CEF right as Pause is clicked (never confirmed Paused), it clears
    // pending and shows "Downloaded ..." instead of a false "Paused ...".
    replay.borrow_mut().deliver(Event::Download(mk(62, "fast.bin", DownloadState::Going, false)));
    settle(&mut rt);
    click_key(&mut rt, "dl-pause-62");
    assert_eq!(downloads::pending_op(&rt.state, 62), Some(downloads::PendingOp::Pausing));
    assert_eq!(rt.state.toast.active_for(false).map(|t| t.message.as_str()), Some("Downloading fast.bin"));
    replay.borrow_mut().deliver(Event::Download(mk(62, "fast.bin", DownloadState::Done, false)));
    settle(&mut rt);
    assert_eq!(rt.state.downloads.iter().find(|i| i.id == 62).unwrap().state, DownloadState::Done);
    assert_eq!(downloads::pending_op(&rt.state, 62), None);
    assert_eq!(rt.state.toast.active_for(false).map(|t| t.message.as_str()), Some("Downloaded fast.bin"));

    // A stale non-terminal event arriving AFTER a terminal state (Done) must be ignored completely.
    replay.borrow_mut().deliver(Event::Download(mk(62, "fast.bin", DownloadState::Paused, false)));
    replay.borrow_mut().deliver(Event::Download(mk(62, "fast.bin", DownloadState::Going, false)));
    settle(&mut rt);
    assert_eq!(rt.state.downloads.iter().find(|i| i.id == 62).unwrap().state, DownloadState::Done);
    assert_eq!(rt.state.toast.active_for(false).map(|t| t.message.as_str()), Some("Downloaded fast.bin"));

    // Private paused download stays strictly in the private toast lane (requires an active private space).
    let normal_space = rt.state.b.active_space;
    rt.update(|s, _| {
        let _ = s.b.open_private("Private");
        let _ = s.b.switch_space(normal_space);
    });
    replay.borrow_mut().deliver(Event::Download(mk(61, "private-doc.pdf", DownloadState::Paused, true)));
    settle(&mut rt);
    assert_eq!(rt.state.toast.active_for(false).map(|t| t.message.as_str()), Some("Downloaded fast.bin"));
    assert_eq!(rt.state.toast.active_for(true).map(|t| t.message.as_str()), Some("Paused private-doc.pdf"));
    assert!(replay.borrow().finished());
}

#[test]
fn refined_row_alignment_stable_pause_resume_and_separated_footer() {
    let now = downloads::now_unix();
    let yesterday = now.saturating_sub(86_400);
    let expected = [Command::PauseDownload(10), Command::ResumeDownload(10)];
    let (mut rt, replay) = with_open_page(&expected, |s| {
        s.downloads = vec![
            make_item(1, "Route notes.txt", "/tmp/Route notes.txt", DownloadState::Done, yesterday, false),
            make_item(2, "Hotel booking.pdf", "/tmp/Hotel booking.pdf", DownloadState::Done, now, false),
            make_item(10, "Trail maps.zip", "/tmp/Trail maps.zip", DownloadState::Going, now, false),
        ];
        s.downloads_drawer.open = true;
    });
    settle(&mut rt);

    // 1. Tighter row heights: completed rows ~42pt, active row ~48pt.
    let r_done = rect_of(&rt, "dl-row-2");
    let r_going = rect_of(&rt, "dl-row-10");
    assert!(r_done[3] <= 44.5, "completed row height should be compact ~42pt, got {}", r_done[3]);
    assert!(r_going[3] >= 46.0 && r_going[3] <= 54.0, "active row height should be ~48pt, got {}", r_going[3]);

    // 2. Footer separates file count in the middle between Tabs (left) and Clear (right).
    let tabs_r = rect_of(&rt, "downloads-tabs-btn");
    let count_r = rect_of(&rt, "downloads-count");
    let clear_r = rect_of(&rt, "downloads-drawer-clear");
    assert!(
        tabs_r[0] + tabs_r[2] + 8.0 < count_r[0],
        "count {count_r:?} must be separated from Tabs {tabs_r:?}"
    );
    assert!(
        count_r[0] + count_r[2] + 8.0 < clear_r[0],
        "count {count_r:?} must be separated from Clear {clear_r:?}"
    );

    // 3. Pause / Pausing / Resume / Resuming control stays in the exact same rect.
    let pause_going = rect_of(&rt, "dl-pause-10");
    click_key(&mut rt, "dl-pause-10");
    let pause_pending = rect_of(&rt, "dl-pause-10");
    replay.borrow_mut().deliver(Event::Download(Download {
        id: 10,
        name: "Trail maps.zip".into(),
        path: "/tmp/Trail maps.zip".into(),
        received: 12_000_000,
        total: 26_000_000,
        speed: 0,
        state: DownloadState::Paused,
        url: "https://example.com/Trail maps.zip".into(),
        private: false,
    }));
    settle(&mut rt);
    let resume_paused = rect_of(&rt, "dl-resume-10");
    click_key(&mut rt, "dl-resume-10");
    let resume_pending = rect_of(&rt, "dl-resume-10");
    for (tag, other) in [
        ("pausing", pause_pending),
        ("paused", resume_paused),
        ("resuming", resume_pending),
    ] {
        for i in 0..4 {
            assert!(
                (pause_going[i] - other[i]).abs() <= 0.5,
                "pause/resume button shifted on {tag}: before={pause_going:?} after={other:?}"
            );
        }
    }
    assert!(replay.borrow().finished());
}

/// Scenario 5: Downloads drawer edge cases — NFD Unicode / `#` / `?` filenames, missing file on
/// disk, and file URL round-trip safety (no NUL or newline injection).
#[test]
fn scenario_05_downloads_drawer_and_file_url_safety() {
    // Path with NFD Unicode, spaces, `#`, `?` must round-trip cleanly without raw unescaped `#`/`?`
    let weird_path = "/tmp/cafe\u{0301} #1?v=2.pdf";
    let encoded = core_url::file_url_from_path(weird_path).expect("valid POSIX path");
    assert!(encoded.starts_with("file:///tmp/"));
    assert!(!encoded.contains('#'), "raw `#` must be percent-encoded in file:// URL: {encoded}");
    assert!(!encoded.contains('?'), "raw `?` must be percent-encoded in file:// URL: {encoded}");
    assert_eq!(core_url::file_path_from_url(&encoded).as_deref(), Some(weird_path));

    // Reject control/NUL/newline paths
    assert!(core_url::file_url_from_path("/tmp/bad\0name.txt").is_none());
    assert!(core_url::file_url_from_path("/tmp/bad\nname.txt").is_none());
    assert!(core_url::file_path_from_url("file:///tmp/bad%00name.txt").is_none());

    // Simulate a finished download whose file does not exist on disk in the UI
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    let mut tx = Tx::default();
    rt.state.on_engine(
        Event::Download(Download {
            id: 77,
            name: "cafe\u{0301} #1.pdf".into(),
            url: "https://example.com/cafe%CC%81%20%231.pdf".into(),
            path: "/tmp/lointain-nonexistent-file-for-break-test.pdf".into(),
            received: 1024,
            total: 1024,
            speed: 0,
            state: DownloadState::Done,
            private: false,
        }),
        &mut tx,
    );
    // Open Downloads drawer via real Command Bar (Cmd+T -> "Downloads" -> Enter)
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    type_text(&mut rt, "Downloads");
    press(&mut rt, Key::Enter);
    for _ in 0..20 {
        rt.frame(1.0 / 30.0);
    }
    assert!(rt.state.downloads_drawer.open, "Downloads drawer must be open");
    assert!(rt.state.downloads.iter().any(|d| d.id == 77 && d.state == DownloadState::Done));
    let drawer_texts = all_texts(&rt);
    assert!(
        drawer_texts.iter().any(|t| t.contains("cafe\u{0301} #1.pdf")),
        "Downloads drawer must render the filename, got: {drawer_texts:?}"
    );
    assert!(
        !drawer_texts.iter().any(|t| t.contains("/tmp/lointain-nonexistent")),
        "Downloads drawer must not leak raw local filesystem paths into UI text"
    );
    assert_state_invariants(&rt.state, "scenario_05");
}
