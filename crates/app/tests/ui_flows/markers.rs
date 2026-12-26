//! Comprehensive headless integration tests for the approved Markers design:
//! - Stage 1: Space-local pinned tiles, kept links, regular tabs, original URL/title tracking,
//!   Cmd+W / direct minus closing CEF page leaving muted reference, lazy reopen at original URL,
//!   last open tab returning Start screen, lazy session restore.
//! - Stage 2: Minimal Space header (dot + name only, no count or folder button), hover outline
//!   bookmark & persistent filled bookmark, return arrow when navigated away, direct × and −,
//!   collapsible single-level folders with collapsed count, double-click rename without collapsing,
//!   drag reorder / convert / pair-to-folder / 480ms hover-expand / cross-Space moves retaining
//!   type, tab/folder/blank context menus, bulk actions, Remove folder only, and Undo.
//! - Stage 3: Command bar actions (`New regular folder`, `New kept folder` with inline naming,
//!   `Keep link`, `Move to regular tabs`, `Return to original URL`, `Update saved URL`), preserved
//!   shortcuts, and Private Night isolation.

use std::cell::RefCell;
use std::rc::Rc;

use lointain::drag::Spot;
use lointain::state::State;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_core::{Browser, FolderId, Section, SpaceId, TabId, TabKind, session};
use lointain_engine::seam::{Replay, Step, World};
use lointain_engine::{Command, Event};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

use crate::common::{click_point, hold, info_of, rect_of, texts_in};

fn harness(steps: Vec<Step>, size: (f32, f32), tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(steps);
    replay.borrow_mut().world = World::default();
    let name = std::thread::current().name().unwrap_or("markers").replace("::", "-");
    let dir = std::env::temp_dir().join(format!("lointain-markers-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = State::with(dir, Config::default(), Theme::default_theme(), Browser::first_run(&Config::default().spaces), vec![], Default::default(), engine);
    s.set_keymap(Default::default());
    s.bar_inline = true;
    tweak(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    (rt, replay)
}

fn open_tab(s: &mut State, sp: SpaceId, url: &str, title: &str) -> TabId {
    let id = s.b.new_tab(sp, url).unwrap();
    if let Some(t) = s.b.tab_mut(id) {
        t.title = title.into();
        t.loading = false;
    }
    s.b.select_tab(id).unwrap();
    s.created.insert(id);
    id
}

#[test]
fn stale_marker_undo_never_discards_a_later_tab() {
    let (mut rt, _) = harness(vec![], (720.0, 480.0), |_| {});
    let s = &mut rt.state;
    let space = s.b.active_space;
    let first = open_tab(s, space, "https://example.org/first", "First");
    s.keep_tab(first);
    assert!(s.can_undo_move());
    let later = open_tab(s, space, "https://example.org/later", "Later");
    assert!(!s.can_undo_move());
    let before = s.b.clone();
    s.undo_move();
    assert_eq!(s.b, before);
    assert!(s.created.contains(&later));
}

fn click_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("expected element {key:?}"));
    click_point(rt, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
}

fn click_label(rt: &mut Runtime<State>, label: &str) {
    let r = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && (e.label.as_deref() == Some(label) || e.text.as_deref() == Some(label)))
        .unwrap_or_else(|| panic!("nothing labelled {label:?} on screen"))
        .rect;
    click_point(rt, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
}

fn cmd_key(rt: &mut Runtime<State>, key: Key) {
    let mut mods = Mods::default();
    mods.cmd = true;
    rt.key(KeyEvent { key, mods });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

fn press_key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

fn type_str(rt: &mut Runtime<State>, s: &str) {
    for c in s.chars() {
        rt.key(KeyEvent { key: Key::Text(c.to_string()), mods: Mods::default() });
        rt.frame(1.0 / 60.0);
    }
    rt.frame(1.0 / 60.0);
}

fn played_to_the_end(replay: &RefCell<Replay>, flow: &str) {
    let r = replay.borrow();
    assert!(r.mismatches.is_empty(), "{flow}: off script: {:#?}\nsent: {:#?}", r.mismatches, r.sent);
    assert!(r.finished(), "{flow}: trace did not finish; next expected: {:?}", r.expected());
}

fn drag_between(rt: &mut Runtime<State>, from_key: &str, to_point: [f32; 2]) {
    let r = rect_of(rt, from_key).unwrap_or_else(|| panic!("missing drag source {from_key}"));
    let sx = r[0] + r[2] * 0.5;
    let sy = r[1] + r[3] * 0.5;
    rt.pointer_move(sx, sy);
    rt.pointer_down(sx, sy);
    rt.frame(1.0 / 60.0);
    // Past drag threshold (6pt)
    rt.pointer_move(sx, sy + 10.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(to_point[0], to_point[1]);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(to_point[0], to_point[1]);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

#[test]
fn stage1_cmd_w_and_minus_release_cef_leave_muted_link_start_screen_and_lazy_reopen() {
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        // 1. Cmd+W on kept tab (TabId 4) closes CEF page, leaving remaining open pinned tab (TabId 3) active.
        Step::Sent(hold(4, 1)),
        // 2. Direct minus on pinned tab (TabId 3) closes last open CEF page -> returns Start screen.
        // Its Undo takes the place of the first one, whose page goes.
        Step::Sent(hold(3, 2)),
        // 3. Clicking muted kept link (TabId 4) lazily creates CEF page at its ORIGINAL URL.
        Step::Sent(Command::CreateTab { tab: 4, url: "https://rifugi.example/lagazuoi".into(), jar: 0 }),
        Step::Sent(Command::FocusPage(4)),
    ];
    let mut pin_id = TabId(0);
    let mut kept_id = TabId(0);
    let (mut rt, replay) = harness(steps, (1280.0, 1024.0), |s| {
        let sp = s.b.active_space;
        pin_id = open_tab(s, sp, "https://meteo.example/alps", "Meteo");
        s.b.pin(pin_id).unwrap();
        kept_id = open_tab(s, sp, "https://rifugi.example/lagazuoi", "Rifugio Lagazuoi");
        s.b.keep_tab(kept_id).unwrap();
        // Navigate kept tab away from its original URL before closing.
        s.b.tab_mut(kept_id).unwrap().url = "https://rifugi.example/lagazuoi/sunset-ridge".into();
        s.b.tab_mut(kept_id).unwrap().title = "Sunset Ridge".into();
        s.b.select_tab(kept_id).unwrap();
    });

    assert_eq!(pin_id, TabId(3));
    assert_eq!(kept_id, TabId(4));
    assert!(rt.state.b.tab(kept_id).unwrap().is_away());

    // Cmd+W on active kept tab closes its running CEF page, leaves muted reference, resets to original.
    cmd_key(&mut rt, Key::Command('w'));
    assert!(!rt.state.b.tab(kept_id).unwrap().open, "kept tab becomes muted/closed");
    assert!(!rt.state.created.contains(&kept_id), "CEF resource released");
    assert_eq!(rt.state.b.tab(kept_id).unwrap().url, "https://rifugi.example/lagazuoi");
    assert_eq!(rt.state.b.current().active, Some(pin_id));

    // Hover pinned tile and click its direct minus button (`pin-close-3`).
    let pr = rect_of(&rt, &format!("pin-{}", pin_id.0)).expect("pin tile visible");
    rt.pointer_move(pr[0] + pr[2] * 0.5, pr[1] + pr[3] * 0.5);
    rt.frame(1.0 / 60.0);
    click_key(&mut rt, &format!("pin-close-{}", pin_id.0));
    assert!(!rt.state.b.tab(pin_id).unwrap().open, "pinned tile becomes muted/closed");
    assert_eq!(rt.state.b.current().active, None, "closing last open tab returns Start screen");
    assert!(rect_of(&rt, &format!("pin-{}", pin_id.0)).is_some(), "muted pin stays in sidebar");
    assert!(rect_of(&rt, &format!("tab-{}", kept_id.0)).is_some(), "muted kept link stays in sidebar");

    // Clicking muted kept row lazily reopens CEF tab at original URL.
    click_key(&mut rt, &format!("tab-{}", kept_id.0));
    assert!(rt.state.b.tab(kept_id).unwrap().open);
    assert_eq!(rt.state.b.current().active, Some(kept_id));
    assert_eq!(rt.state.b.tab(kept_id).unwrap().url, "https://rifugi.example/lagazuoi");

    played_to_the_end(&replay, "stage1_lifecycle");
}

#[test]
fn stage1_restored_closed_links_stay_lazy_until_selected() {
    // Build and round-trip a session with 1 closed pin, 1 closed kept link, and 1 open regular tab.
    let mut b = Browser::first_run(&["Dolomites".into(), "Work".into()]);
    let sp = b.spaces[0].id;
    let p = b.new_tab(sp, "https://meteo.example/alps").unwrap();
    b.pin(p).unwrap();
    b.close_page(p).unwrap();
    let k = b.new_tab(sp, "https://rifugi.example/nuvolau").unwrap();
    b.keep_tab(k).unwrap();
    b.close_page(k).unwrap();
    let reg = b.new_tab(sp, "https://trains.example/bolzano").unwrap();
    b.select_tab(reg).unwrap();
    let saved = session::save(&b);
    let restored = session::restore(&saved).unwrap();

    // Replay ONLY expects the active open regular tab (TabId 5) to be created on Ready — NOT the closed pin or kept link!
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: reg.0, url: "https://trains.example/bolzano".into(), jar: 0 }),
    ];
    let (engine, replay) = Replay::shared(steps);
    let dir = std::env::temp_dir().join("lointain-markers-lazy-restore");
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = State::with(dir, Config::default(), Theme::default_theme(), restored, vec![], Default::default(), engine);
    s.set_keymap(Default::default());
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1280.0, 1024.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);

    assert!(rt.state.created.contains(&reg));
    assert!(!rt.state.created.contains(&p), "closed pin must restore lazily");
    assert!(!rt.state.created.contains(&k), "closed kept link must restore lazily");
    played_to_the_end(&replay, "stage1_lazy_restore");
}

#[test]
fn stage2_space_header_is_minimal_and_markers_row_controls_work() {
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        // Clicking return-to-original arrow sends Navigate to saved_url.
        Step::Sent(Command::Navigate { tab: 3, url: "https://rifugi.example/lagazuoi".into() }),
        // Direct × on regular tab removes it completely.
        Step::Sent(hold(4, 1)),
    ];
    let mut reg_a = TabId(0);
    let mut reg_b = TabId(0);
    let (mut rt, replay) = harness(steps, (1280.0, 1024.0), |s| {
        let sp = s.b.active_space;
        s.b.rename_space(sp, "Dolomites").unwrap();
        reg_a = open_tab(s, sp, "https://rifugi.example/lagazuoi", "Rifugio Lagazuoi");
        reg_b = open_tab(s, sp, "https://trains.example/bolzano", "Bolzano Trains");
        s.b.select_tab(reg_a).unwrap();
    });

    // Space header MUST contain ONLY the space name (and dot) — NO tab count, NO folder creation button!
    let header_texts = texts_in(&rt, "space-title");
    assert_eq!(header_texts, vec!["DOLOMITES".to_string()], "space header must have name only (no tab count)");
    assert!(
        !rt.elements().iter().any(|e| !e.exiting && e.label.as_deref().is_some_and(|l| l.contains("New folder"))),
        "space header must not contain a folder creation button"
    );

    // Hover regular row `reg_a`: outline bookmark button appears; clicking it keeps the URL.
    let ra = rect_of(&rt, &format!("tab-{}", reg_a.0)).unwrap();
    rt.pointer_move(ra[0] + ra[2] * 0.5, ra[1] + ra[3] * 0.5);
    rt.frame(1.0 / 60.0);
    let mark_info = info_of(&rt, &format!("tab-mark-{}", reg_a.0)).expect("hover outline bookmark shown");
    assert_eq!(mark_info.label.as_deref(), Some("Keep"));
    click_key(&mut rt, &format!("tab-mark-{}", reg_a.0));
    assert_eq!(rt.state.b.current().tab_kind(reg_a), Some(TabKind::Kept));

    // Move pointer away: kept row STILL shows its persistent filled bookmark mark!
    rt.pointer_move(600.0, 500.0);
    rt.frame(1.0 / 60.0);
    let kept_mark = info_of(&rt, &format!("tab-mark-{}", reg_a.0)).expect("persistent filled bookmark on kept row");
    assert_eq!(kept_mark.label.as_deref(), Some("Stop keeping"));

    // Navigate kept tab away via real engine event: mark becomes return arrow, clicking it navigates back to original URL.
    replay.borrow_mut().deliver(Event::Url(reg_a.0, "https://rifugi.example/lagazuoi/ridge".into()));
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    let ret_mark = info_of(&rt, &format!("tab-mark-{}", reg_a.0)).expect("return arrow on navigated-away kept row");
    assert_eq!(ret_mark.label.as_deref(), Some("Return to original URL"));
    click_key(&mut rt, &format!("tab-mark-{}", reg_a.0));
    assert!(!rt.state.b.tab(reg_a).unwrap().is_away());

    // Hover regular tab `reg_b` and click direct × (`tab-close-4`) -> removes regular tab completely.
    let rb = rect_of(&rt, &format!("tab-{}", reg_b.0)).unwrap();
    rt.pointer_move(rb[0] + rb[2] * 0.5, rb[1] + rb[3] * 0.5);
    rt.frame(1.0 / 60.0);
    let close_info = info_of(&rt, &format!("tab-close-{}", reg_b.0)).expect("direct × on regular row");
    assert_eq!(close_info.label.as_deref(), Some("Close tab"));
    click_key(&mut rt, &format!("tab-close-{}", reg_b.0));
    assert!(rt.state.b.tab(reg_b).is_none());

    played_to_the_end(&replay, "stage2_row_controls");
}

#[test]
fn stage2_folders_collapsed_count_double_click_rename_menus_and_undo() {
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        // Close all keeping links in kept folder closes both open tabs (3, 4) -> active becomes regular tab 5.
        Step::Sent(hold(3, 1)),
        Step::Sent(hold(4, 2)),
        // Open all tabs in kept folder opens both 3 and 4, focusing 3; Undo refocuses 3.
        Step::Sent(Command::CreateTab { tab: 3, url: "https://huts.example/lagazuoi".into(), jar: 0 }),
        Step::Sent(Command::CreateTab { tab: 4, url: "https://huts.example/nuvolau".into(), jar: 0 }),
        // Its Undo takes the place of the close's, whose pages go.
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::FocusPage(3)),
    ];
    let mut kf = FolderId(0);
    let mut t1 = TabId(0);
    let mut t2 = TabId(0);
    let mut reg = TabId(0);
    let (mut rt, replay) = harness(steps, (1280.0, 1024.0), |s| {
        let sp = s.b.active_space;
        t1 = open_tab(s, sp, "https://huts.example/lagazuoi", "Lagazuoi");
        t2 = open_tab(s, sp, "https://huts.example/nuvolau", "Nuvolau");
        reg = open_tab(s, sp, "https://trains.example/bolzano", "Bolzano");
        kf = s.b.create_folder(sp, "Huts", Section::Kept, &[t1, t2]).unwrap();
        s.b.select_tab(t1).unwrap();
    });

    // Open folder has no peek; click collapses it and shows the icons of its 2 tabs.
    assert!(rect_of(&rt, &format!("folder-peek-{}", kf.0)).is_none());
    click_key(&mut rt, &format!("folder-{}", kf.0));
    assert!(!rt.state.b.current().folder(kf).unwrap().open);
    // Move pointer off folder so hover `…` hides and the collapsed peek displays.
    rt.pointer_move(700.0, 500.0);
    rt.frame(1.0 / 60.0);
    let cnt = info_of(&rt, &format!("folder-peek-{}", kf.0)).expect("collapsed peek visible");
    assert_eq!(cnt.label.as_deref(), Some("2 tabs"));

    // Advance past double-click window, click to expand, then double-click to rename inline WITHOUT collapsing it!
    rt.frame(0.6);
    click_key(&mut rt, &format!("folder-{}", kf.0));
    assert!(rt.state.b.current().folder(kf).unwrap().open);
    rt.frame(0.6);
    let fr = rect_of(&rt, &format!("folder-{}", kf.0)).unwrap();
    let fx = fr[0] + fr[2] * 0.4;
    let fy = fr[1] + fr[3] * 0.5;
    click_point(&mut rt, fx, fy);
    click_point(&mut rt, fx, fy);
    assert!(rt.state.folder_editor.is_some(), "double-click opens inline folder editor");
    assert!(rt.state.b.current().folder(kf).unwrap().open, "double-click rename preserves expanded state");
    // Replace name via inline editor and commit with Enter.
    rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Mountain Huts");
    rt.frame(1.0 / 60.0);
    press_key(&mut rt, Key::Enter);
    assert!(rt.state.folder_editor.is_none());
    assert_eq!(rt.state.b.current().folder(kf).unwrap().name, "Mountain Huts");

    // Hover folder and click its `…` overflow button to open the kept folder menu,
    // then run "Close tabs", "Open all tabs", and "Ungroup" + Undo.
    let open_menu = |rt: &mut Runtime<State>| {
        let r = rect_of(rt, &format!("folder-{}", kf.0)).unwrap();
        rt.pointer_move(r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        rt.frame(1.0 / 60.0);
        click_key(rt, &format!("folder-more-{}", kf.0));
    };

    open_menu(&mut rt);
    click_label(&mut rt, "Close tabs");
    assert!(!rt.state.b.tab(t1).unwrap().open && !rt.state.b.tab(t2).unwrap().open);
    assert_eq!(rt.state.b.current().active, Some(reg));

    open_menu(&mut rt);
    click_label(&mut rt, "Open all tabs");
    assert!(rt.state.b.tab(t1).unwrap().open && rt.state.b.tab(t2).unwrap().open);
    assert_eq!(rt.state.b.current().active, Some(t1));

    // Remove folder only retains its kept members; Undo brings the folder back!
    open_menu(&mut rt);
    click_label(&mut rt, "Ungroup");
    assert!(rt.state.b.current().folder(kf).is_none());
    assert_eq!(rt.state.b.current().kept, vec![t1, t2]);
    assert!(rt.state.undo.is_some());
    rt.state.undo_move();
    assert!(rt.state.b.current().folder(kf).is_some(), "Undo restores dissolved folder");
    assert_eq!(rt.state.b.current().folder(kf).unwrap().tabs, vec![t1, t2]);

    played_to_the_end(&replay, "stage2_folders_menus_undo");
}

#[test]
fn stage2_drag_convert_pair_kept_hover_expand_and_cross_space() {
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::FocusPage(3)),
    ];
    let mut t1 = TabId(0);
    let mut t2 = TabId(0);
    let mut reg = TabId(0);
    let mut kf = FolderId(0);
    let mut work = SpaceId(0);
    let (mut rt, _replay) = harness(steps, (1280.0, 1024.0), |s| {
        let sp = s.b.active_space;
        work = s.b.spaces[1].id;
        t1 = open_tab(s, sp, "https://a.example", "Alpha");
        t2 = open_tab(s, sp, "https://b.example", "Beta");
        reg = open_tab(s, sp, "https://c.example", "Gamma");
        s.b.keep_tab(t1).unwrap();
        s.b.keep_tab(t2).unwrap();
        kf = s.b.create_folder(sp, "Routes", Section::Kept, &[]).unwrap();
        s.b.set_folder_open(sp, kf, false).unwrap();
        s.b.select_tab(t1).unwrap();
    });

    // 1. Hover-expand: holding a dragged tab over collapsed folder for >= 0.48s auto-expands it.
    let fr = rect_of(&rt, &format!("folder-{}", kf.0)).unwrap();
    let r_reg = rect_of(&rt, &format!("tab-{}", reg.0)).unwrap();
    rt.pointer_move(r_reg[0] + r_reg[2] * 0.5, r_reg[1] + r_reg[3] * 0.5);
    rt.pointer_down(r_reg[0] + r_reg[2] * 0.5, r_reg[1] + r_reg[3] * 0.5);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(r_reg[0] + r_reg[2] * 0.5, r_reg[1] + r_reg[3] * 0.5 - 10.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(fr[0] + fr[2] * 0.5, fr[1] + fr[3] * 0.5);
    rt.frame(0.1);
    assert!(!rt.state.b.current().folder(kf).unwrap().open, "does not expand before 480ms");
    rt.frame(0.5);
    assert!(rt.state.b.current().folder(kf).unwrap().open, "auto-expands after 480ms hover");
    // Drop regular tab onto kept folder -> inherits Kept type!
    rt.pointer_up(fr[0] + fr[2] * 0.5, fr[1] + fr[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.current().tab_kind(reg), Some(TabKind::Kept));
    assert_eq!(rt.state.b.current().folder(kf).unwrap().tabs, vec![reg]);

    // 2. Drag whole kept folder to Regular section -> converts folder AND member to Regular.
    rt.state.drop_folder(kf, Spot::FolderOrder { section: Section::Regular, gap: 0 });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.current().folder(kf).unwrap().section, Section::Regular);
    assert_eq!(rt.state.b.current().tab_kind(reg), Some(TabKind::Regular));
    assert!(rt.state.b.tab(reg).unwrap().saved_url.is_none());

    // 3. Drag whole folder onto Work Space dot -> moves folder retaining Regular type (never auto-keeps!).
    let work_r = rect_of(&rt, &format!("space-{}", work.0)).unwrap();
    drag_between(&mut rt, &format!("folder-{}", kf.0), [work_r[0] + work_r[2] * 0.5, work_r[1] + work_r[3] * 0.5]);
    assert!(rt.state.b.space(work).unwrap().folder(kf).is_some());
    assert_eq!(rt.state.b.space(work).unwrap().folder(kf).unwrap().section, Section::Regular);
    assert_eq!(rt.state.b.space(work).unwrap().tab_kind(reg), Some(TabKind::Regular));

    // 4. Drag two loose kept links together (`t2` onto center of `t1`) -> opens inline folder editor & creates kept folder!
    let t1_r = rect_of(&rt, &format!("tab-{}", t1.0)).unwrap();
    drag_between(&mut rt, &format!("tab-{}", t2.0), [t1_r[0] + t1_r[2] * 0.5, t1_r[1] + t1_r[3] * 0.5]);
    assert!(rt.state.folder_editor.is_some(), "pairing two kept links opens inline folder editor");
    rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Paired");
    rt.frame(1.0 / 60.0);
    press_key(&mut rt, Key::Enter);
    let paired = rt.state.b.current().folders.iter().find(|f| f.name == "Paired").expect("paired kept folder created");
    assert_eq!(paired.section, Section::Kept);
    assert_eq!(paired.tabs, vec![t1, t2]);
}

#[test]
fn stage3_command_bar_folder_creation_markers_actions_and_private_isolation() {
    let steps = vec![Step::Got(Event::Ready)];
    let mut active = TabId(0);
    let (mut rt, _replay) = harness(steps, (1280.0, 1024.0), |s| {
        let sp = s.b.active_space;
        active = open_tab(s, sp, "https://docs.example/start", "Start");
    });

    // 1. Open command bar (`Cmd+L`), choose "New kept folder", enter inline naming scope, type name, Enter.
    cmd_key(&mut rt, Key::Command('l'));
    assert!(rt.state.bar.open);
    type_str(&mut rt, "New kept folder");
    press_key(&mut rt, Key::Enter);
    assert_eq!(rt.state.bar.scope, Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::NewKeptFolder)));
    type_str(&mut rt, "Guides");
    press_key(&mut rt, Key::Enter);
    assert!(!rt.state.bar.open);
    let guides = rt.state.b.current().folders.iter().find(|f| f.name == "Guides").expect("New kept folder created");
    assert_eq!(guides.section, Section::Kept);

    // 2. Command bar "New regular folder" with inline naming.
    cmd_key(&mut rt, Key::Command('l'));
    type_str(&mut rt, "New regular folder");
    press_key(&mut rt, Key::Enter);
    assert_eq!(rt.state.bar.scope, Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::NewRegularFolder)));
    type_str(&mut rt, "Scratch");
    press_key(&mut rt, Key::Enter);
    let scratch = rt.state.b.current().folders.iter().find(|f| f.name == "Scratch").expect("New regular folder created");
    assert_eq!(scratch.section, Section::Regular);

    // 3. Command bar "Keep link" -> keeps active tab; then navigate away -> "Update saved URL" updates it; then "Move to regular tabs" releases it.
    cmd_key(&mut rt, Key::Command('l'));
    type_str(&mut rt, "Keep link");
    press_key(&mut rt, Key::Enter);
    assert_eq!(rt.state.b.current().tab_kind(active), Some(TabKind::Kept));

    rt.state.b.tab_mut(active).unwrap().url = "https://docs.example/chapter-2".into();
    assert!(rt.state.b.tab(active).unwrap().is_away());
    cmd_key(&mut rt, Key::Command('l'));
    type_str(&mut rt, "Update saved URL");
    press_key(&mut rt, Key::Enter);
    assert!(!rt.state.b.tab(active).unwrap().is_away());
    assert_eq!(rt.state.b.tab(active).unwrap().original_url(), "https://docs.example/chapter-2");

    cmd_key(&mut rt, Key::Command('l'));
    type_str(&mut rt, "Move to regular tabs");
    press_key(&mut rt, Key::Enter);
    assert_eq!(rt.state.b.current().tab_kind(active), Some(TabKind::Regular));

    // 4. Private Night isolation: kept links & folders inside Private never cross boundary or survive EndPrivate.
    rt.state.open_private();
    let p_space = rt.state.b.active_space;
    let pt = open_tab(&mut rt.state, p_space, "https://private.example/notes", "Secret Notes");
    rt.state.keep_tab(pt);
    let pf = rt.state.b.create_folder(p_space, "PrivateVault", Section::Kept, &[pt]).unwrap();
    let saved = session::save(&rt.state.b);
    let json = serde_json::to_string(&saved).unwrap();
    assert!(!json.contains("private.example"));
    assert!(!json.contains("PrivateVault"));
    assert!(rt.state.b.move_folder_to_space(pf, SpaceId(1)).is_err());
    rt.state.end_private();
    assert!(rt.state.b.private_space().is_none());
    assert!(rt.state.undo.is_none());
}

#[test]
fn stage2_regular_folder_close_all_blank_menu_and_tab_menu_actions() {
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        // Close all tabs in regular folder removes tabs 4 and 5 completely.
        Step::Sent(hold(4, 1)),
        Step::Sent(hold(5, 2)),
        // Right-click menus dismiss any open extension popover cleanly. A change made from one
        // ends the close's Undo, so its pages go.
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::ClosePopover),
        // Explicit "Remove from Space" on kept tab 3 removes it completely.
        Step::Sent(hold(3, 3)),
    ];
    let mut kept = TabId(0);
    let mut r1 = TabId(0);
    let mut r2 = TabId(0);
    let mut rf = FolderId(0);
    let (mut rt, replay) = harness(steps, (1280.0, 1024.0), |s| {
        let sp = s.b.active_space;
        kept = open_tab(s, sp, "https://rifugi.example/lagazuoi", "Lagazuoi");
        s.b.keep_tab(kept).unwrap();
        r1 = open_tab(s, sp, "https://trains.example/a", "Train A");
        r2 = open_tab(s, sp, "https://trains.example/b", "Train B");
        rf = s.b.create_folder(sp, "Transit", Section::Regular, &[r1, r2]).unwrap();
        s.b.select_tab(kept).unwrap();
    });

    // Right-click / overflow on regular folder -> "Close tabs" removes both regular tabs.
    let fr = rect_of(&rt, &format!("folder-{}", rf.0)).unwrap();
    rt.pointer_move(fr[0] + fr[2] * 0.5, fr[1] + fr[3] * 0.5);
    rt.frame(1.0 / 60.0);
    click_key(&mut rt, &format!("folder-more-{}", rf.0));
    click_label(&mut rt, "Close tabs");
    assert!(rt.state.b.tab(r1).is_none() && rt.state.b.tab(r2).is_none(), "Close all regular removes tabs");

    // Right-click blank Space header opens sidebar menu with New kept folder & New regular folder.
    let sr = rect_of(&rt, "space-title").unwrap();
    rt.pointer_move(sr[0] + sr[2] * 0.5, sr[1] + sr[3] * 0.5);
    rt.secondary_down(sr[0] + sr[2] * 0.5, sr[1] + sr[3] * 0.5);
    rt.secondary_up(sr[0] + sr[2] * 0.5, sr[1] + sr[3] * 0.5);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    click_label(&mut rt, "New kept folder");
    assert!(rt.state.folder_editor.is_some());
    rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Maps");
    rt.frame(1.0 / 60.0);
    press_key(&mut rt, Key::Enter);
    assert!(rt.state.b.current().folders.iter().any(|f| f.name == "Maps" && f.section == Section::Kept));

    // Right-click kept tab -> verify preserved existing actions + explicit "Remove from Space".
    let kr = rect_of(&rt, &format!("tab-{}", kept.0)).unwrap();
    rt.pointer_move(kr[0] + kr[2] * 0.5, kr[1] + kr[3] * 0.5);
    rt.secondary_down(kr[0] + kr[2] * 0.5, kr[1] + kr[3] * 0.5);
    rt.secondary_up(kr[0] + kr[2] * 0.5, kr[1] + kr[3] * 0.5);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    let menu_labels: Vec<String> = rt.elements().into_iter().filter(|e| !e.exiting).filter_map(|e| e.text).collect();
    for expected in ["Reload", "Copy link", "Pin tab", "Move to Space", "Move to folder", "Close tab", "Remove from Space"] {
        assert!(menu_labels.iter().any(|t| t == expected), "tab menu missing {expected:?}; got {menu_labels:?}");
    }
    click_label(&mut rt, "Remove from Space");
    assert!(rt.state.b.tab(kept).is_none(), "Remove from Space deletes kept tab completely");
    assert!(rt.state.undo.is_some(), "Remove from Space offers Undo");

    played_to_the_end(&replay, "stage2_regular_folder_blank_and_tab_menu");
}

#[test]
fn folder_lines_collapsed_peeks_and_reduced_motion() {
    for (label, private, reduced_motion) in [
        ("air-normal", false, false),
        ("air-reduced", false, true),
        ("private-reduced", true, true),
    ] {
        let mut kf = FolderId(0);
        let mut rf = FolderId(0);
        let mut kt = TabId(0);
        let mut rt_tab = TabId(0);
        let (mut rt, _) = harness(vec![], (1280.0, 860.0), |s| {
            if private {
                s.b.open_private("Private");
            }
            let sp = s.b.active_space;
            kt = open_tab(s, sp, "https://huts.example/lagazuoi", "Rifugio Lagazuoi");
            let kt2 = open_tab(s, sp, "https://huts.example/nuvolau", "Rifugio Nuvolau");
            rt_tab = open_tab(s, sp, "https://trains.example/bolzano", "Bolzano Trains");
            kf = s.b.create_folder(sp, "Huts", Section::Kept, &[kt, kt2]).unwrap();
            rf = s.b.create_folder(sp, "Transit", Section::Regular, &[rt_tab]).unwrap();
            s.b.select_tab(kt).unwrap();
        });
        rt.set_system_reduced_motion(reduced_motion);
        rt.frame(1.0 / 60.0);

        // Both kept and regular folders expanded: a line hangs from each icon beside the tabs, peeks hidden.
        for (fid, child_id) in [(kf, kt), (rf, rt_tab)] {
            assert!(
                info_of(&rt, &format!("folder-peek-{}", fid.0)).is_none(),
                "{label}: open folder {} must hide its peek",
                fid.0
            );
            let block = rect_of(&rt, &format!("folder-block-{}", fid.0)).expect("open folder");
            let child = rect_of(&rt, &format!("tab-{}", child_id.0))
                .unwrap_or_else(|| panic!("{label}: missing nested child {}", child_id.0));
            let within = |r: &[f32; 4]| r[1] >= block[1] && r[1] + r[3] <= block[1] + block[3] + 0.5;
            let line: Vec<[f32; 4]> = rt.elements().into_iter().filter(|e| !e.exiting && e.key.as_deref() == Some("folder-line")).map(|e| e.rect).filter(within).collect();
            assert_eq!(line.len(), 1, "{label}: one line for open folder {}", fid.0);
            assert!(line[0][3] >= 20.0, "{label}: the line runs along the tabs: {line:?}");
            assert!(line[0][0] + line[0][2] + 3.0 <= child[0], "{label}: line {line:?} must stand clear of the tab {child:?}");
        }

        // Collapse both kept and regular folders: right-aligned peeks appear.
        for (fid, expected_count) in [(kf, "2 tabs"), (rf, "1 tab")] {
            click_key(&mut rt, &format!("folder-{}", fid.0));
            rt.pointer_move(700.0, 500.0);
            rt.frame(0.5);
            assert!(
                !rt.state.b.current().folder(fid).unwrap().open,
                "{label}: folder {} should be collapsed",
                fid.0
            );
            let row_r = rect_of(&rt, &format!("folder-{}", fid.0)).expect("folder row");
            let cnt = info_of(&rt, &format!("folder-peek-{}", fid.0))
                .unwrap_or_else(|| panic!("{label}: collapsed folder {} must show its peek", fid.0));
            assert_eq!(cnt.label.as_deref(), Some(expected_count));
            // Right-aligned near the trailing edge of the folder row.
            assert!(
                cnt.rect[0] > row_r[0] + row_r[2] * 0.7,
                "{label}: peek {:?} should be right-aligned in row {:?}",
                cnt.rect,
                row_r
            );
        }
    }
}

/// A closed folder draws the icon of each tab it shows and says how many more there are, and has no
/// line. They stay as they were while the row is pointed at, and a press on them folds it too.
#[test]
fn a_closed_folder_shows_its_first_pages_and_folds_from_anywhere() {
    let build = |tabs: usize, agent: bool| {
        let mut fid = FolderId(0);
        let (mut rt, _) = harness(vec![], (1280.0, 860.0), |s| {
            let sp = s.b.active_space;
            open_tab(s, sp, "https://out.example/", "Outside");
            if agent {
                fid = s.b.create_agent_folder(sp, "Huts", "claude").unwrap();
                for n in 0..tabs {
                    s.b.new_tab_in_folder(sp, fid, &format!("https://huts.example/{n}")).unwrap();
                }
                s.b.hand_back_folder(sp, fid).unwrap();
            } else {
                let ids: Vec<TabId> = (0..tabs).map(|n| open_tab(s, sp, &format!("https://huts.example/{n}"), "Hut")).collect();
                fid = s.b.create_folder(sp, "Huts", Section::Regular, &ids).unwrap();
            }
            s.b.set_folder_open(sp, fid, false).unwrap();
        });
        rt.pointer_move(700.0, 500.0);
        rt.frame(0.5);
        (rt, fid)
    };
    for (tabs, agent, icons, more) in [(1, false, 1, None), (3, false, 3, None), (4, false, 4, None), (5, false, 3, Some("+2")), (3, true, 3, None), (5, true, 3, Some("+2")), (0, false, 0, None)] {
        let ctx = format!("{tabs} tabs, agent {agent}");
        let (mut rt, fid) = build(tabs, agent);
        let peek = format!("folder-peek-{}", fid.0);
        assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("folder-line")), "{ctx}: no line");
        if rect_of(&rt, &peek).is_none() {
            assert_eq!(tabs, 0, "{ctx}: no icons");
            continue;
        }
        // Each icon stands on a chip 20 pt square.
        let chips = |rt: &rune::Runtime<lointain::state::State>| -> Vec<[f32; 4]> {
            let direct = |path: &str| path.split_once(&format!("{peek}/")).is_some_and(|(_, rest)| !rest.contains('/'));
            rt.elements().into_iter().filter(|e| !e.exiting && direct(&e.path) && (e.rect[2] - 20.0).abs() < 0.1).map(|e| e.rect).collect()
        };
        let at_rest = chips(&rt);
        assert_eq!(at_rest.len(), icons, "{ctx}: icons {at_rest:?}");
        let words = texts_in(&rt, &peek);
        // A page with no icon of its own has its site's letter.
        assert_eq!(words.iter().filter(|w| *w == "H").count(), icons, "{ctx}: {words:?}");
        assert_eq!(words.iter().find(|w| w.starts_with('+')).map(String::as_str), more, "{ctx}");

        // Pointed at, the menu's button comes and no icon moves; a press on the last one unfolds.
        let last = at_rest.iter().copied().reduce(|a, b| if b[0] > a[0] { b } else { a }).unwrap();
        let (x, y) = (last[0] + 10.0, last[1] + 10.0);
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
        rt.frame(0.5);
        assert!(rect_of(&rt, &format!("folder-more-{}", fid.0)).is_some(), "{ctx}: the menu's button");
        assert_eq!(chips(&rt), at_rest, "{ctx}: the icons stay");
        click_point(&mut rt, x, y);
        assert!(rt.state.b.current().folder(fid).unwrap().open && rt.state.tab_menu.is_none(), "{ctx}: it unfolds");
    }
}

/// While its name is typed, a folder's icon keeps its place and its colour.
#[test]
fn renaming_keeps_the_folders_icon_in_place() {
    let mut fid = FolderId(0);
    let (mut rt, _) = harness(vec![], (1280.0, 860.0), |s| {
        let sp = s.b.active_space;
        let t = open_tab(s, sp, "https://huts.example/", "Hut");
        fid = s.b.create_folder(sp, "Huts", Section::Regular, &[t]).unwrap();
        s.b.set_folder_color(sp, fid, Some(lointain_core::SpaceColor::Palette(2))).unwrap();
    });
    rt.frame(0.5);
    let icon = |rt: &rune::Runtime<lointain::state::State>, key: &str| {
        let r = rect_of(rt, key).unwrap();
        let e = rt.elements().into_iter().find(|e| !e.exiting && (e.rect[2] - 18.0).abs() < 0.1 && (e.rect[3] - 18.0).abs() < 0.1 && e.rect[1] >= r[1] && e.rect[1] + e.rect[3] <= r[1] + r[3]).expect("the folder's icon");
        (e.rect, e.text_color)
    };
    let before = icon(&rt, &format!("folder-{}", fid.0));
    rt.update(move |s, tx| s.double_click_rename_folder(fid, tx));
    rt.frame(0.5);
    assert_eq!(icon(&rt, "folder-editor"), before);
}

/// A folder's name comes before the icons of its pages: in a narrow sidebar, or beside an agent's
/// mark, they give way, to the bare count at last, and the name can be read even while the menu's
/// button is beside it.
#[test]
fn the_icons_of_a_closed_folder_give_way_to_its_name() {
    const NAME: &str = "Invoices and receipts";
    let mut icons_at = vec![];
    for width in [160.0, 200.0, 252.0, 320.0] {
        let mut fid = FolderId(0);
        let (mut rt, _) = harness(vec![], (1280.0, 860.0), |s| {
            s.theme.layout.sidebar_width = width;
            let sp = s.b.active_space;
            let ids: Vec<TabId> = (0..5).map(|n| open_tab(s, sp, &format!("https://huts.example/{n}"), "Hut")).collect();
            open_tab(s, sp, "https://out.example/", "Outside");
            fid = s.b.create_folder(sp, NAME, Section::Regular, &ids).unwrap();
            s.b.set_folder_open(sp, fid, false).unwrap();
        });
        rt.pointer_move(700.0, 500.0);
        rt.frame(0.5);
        let name = |rt: &rune::Runtime<State>| rt.elements().into_iter().find(|e| !e.exiting && e.text.as_deref() == Some(NAME)).unwrap().rect[2];
        let words = texts_in(&rt, &format!("folder-peek-{}", fid.0));
        icons_at.push(words.iter().filter(|w| *w == "H").count());
        assert!(name(&rt) >= 76.0, "{width}: the name has {} pt", name(&rt));
        assert_eq!(words.iter().any(|w| w == "5"), icons_at.last() == Some(&0), "{width}: with no icon, the count: {words:?}");
        let r = rect_of(&rt, &format!("folder-{}", fid.0)).unwrap();
        rt.pointer_move(r[0] + 30.0, r[1] + r[3] * 0.5);
        rt.frame(1.0 / 60.0);
        rt.frame(0.5);
        assert!(rect_of(&rt, &format!("folder-more-{}", fid.0)).is_some() && name(&rt) >= 50.0, "{width}: pointed at, the name has {} pt", name(&rt));
    }
    assert!(icons_at.windows(2).all(|w| w[0] <= w[1]) && icons_at[0] == 0 && icons_at[3] == 3, "{icons_at:?}");
}
