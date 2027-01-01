//! Focused headless & replay tests for native Lointain Air / Private Night web page and link
//! context menus (`07` in `target/air-twelve/review.html` `start(7)`).

use lointain_engine::tab_page;
use std::cell::RefCell;
use std::rc::Rc;

use lointain::state::{BarMode, Nav, State};
use lointain_core::Browser;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_engine::seam::{Replay, Step, World};
use lointain_engine::{Command, ContextMenuItem, Event, PageContextMenu};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

use crate::common::rect_of;

fn app_with(size: (f32, f32), tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let steps = vec![Step::Got(Event::Ready)];
    let (engine, replay) = Replay::shared(steps);
    replay.borrow_mut().world = World::default();
    let dir = std::path::PathBuf::from("/nonexistent");
    let mut b = Browser::new("Personal");
    let s = b.active_space;
    let t1 = b.new_tab(s, "https://fieldnotes.co/dolomites").unwrap();
    b.tab_mut(t1).unwrap().title = "The Dolomites".into();
    b.tab_mut(t1).unwrap().loading = false;
    let t2 = b.new_tab(s, "https://www.trenitalia.com/bolzano").unwrap();
    b.tab_mut(t2).unwrap().title = "Train to Bolzano".into();
    b.tab_mut(t2).unwrap().loading = false;
    b.select_tab(t1).unwrap();

    let mut st = State::with(dir, Config::default(), Theme::default_theme(), b, vec![], engine);
    st.set_keymap(Default::default());
    st.bar_inline = true;
    st.pages.set_secure(t1, true);
    st.pages.set_secure(t2, true);
    tweak(&mut st);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(st));
    let mut rt = App::new(lointain::spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    (rt, replay)
}

fn plain_ctx(req: u64, tab: u64) -> PageContextMenu {
    PageContextMenu {
        req,
        tab: tab_page(tab),
        pos: [520.0, 220.0],
        page_x: 245,
        page_y: 188,
        private: false,
        can_back: true,
        can_forward: false,
        is_loading: false,
        zoom_percent: 100,
        zoom_can_in: true,
        zoom_can_out: true,
        page_url: "https://fieldnotes.co/dolomites".into(),
        link_url: String::new(),
        source_url: String::new(),
        selection_text: String::new(),
        is_editable: false,
        has_image: false,
        media_type: 0,
        native_items: vec![],
    }
}

fn menu_labels(rt: &Runtime<State>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("page-menu-item-")))
        .filter_map(|e| e.label)
        .collect()
}

fn click_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("expected element {key:?} in tree"));
    let x = r[0] + r[2] * 0.5;
    let y = r[1] + r[3] * 0.5;
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

#[test]
fn page_shortcuts_follow_custom_and_unbound_keys() {
    let (mut rt, replay) = app_with((1280.0, 800.0), |s| {
        let ids = lointain_core::commands::Action::ALL.iter().map(|a| a.id()).collect::<Vec<_>>();
        s.set_keymap(lointain_core::keys::Keymap::parse(
            "\"page.copy_url\" = \"\"\n\"page.reload\" = \"cmd+shift+r\"\n", &ids,
        ).unwrap());
    });
    let tab = rt.state.b.current().active.unwrap();
    replay.borrow_mut().deliver(Event::PageContextMenu(plain_ctx(1, tab.0)));
    rt.frame(1.0 / 60.0);
    let rows = lointain::page_menu::entries(&rt.state, rt.state.page_menu.as_ref().unwrap());
    assert!(rows.iter().find(|r| r.label == "Copy link").unwrap().shortcut.is_empty());
    assert_eq!(rows.iter().find(|r| r.label == "Reload").unwrap().shortcut, rt.state.keymap().hint("page.reload"));
}

#[test]
fn plain_page_menu_matches_start7_and_executes_real_actions() {
    let (mut rt, replay) = app_with((1280.0, 800.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();
    rt.state.pages.set_nav(tab, Nav { back: true, forward: false });

    replay.borrow_mut().deliver(Event::PageContextMenu(plain_ctx(1, tab.0)));
    rt.frame(1.0 / 60.0);

    assert!(rect_of(&rt, "page-menu").is_some(), "page-menu card should be visible");
    assert_eq!(
        menu_labels(&rt),
        vec!["Back", "Forward", "Reload", "Copy link", "Find in page", "Zoom", "Inspect"]
    );

    // Click Reload (index 2) -> cancels CEF menu callback and sends Command::Reload(tab).
    click_key(&mut rt, "page-menu-item-2");
    assert!(rt.state.page_menu.is_none());
    let sent = replay.borrow().sent.clone();
    assert!(sent.contains(&Command::PageMenuCancel { req: 1 }));
    assert!(sent.contains(&Command::Reload(tab.into())));

    // Reopen and click Inspect (index 6) -> sends Command::InspectElement at exact click coords.
    replay.borrow_mut().deliver(Event::PageContextMenu(plain_ctx(2, tab.0)));
    rt.frame(1.0 / 60.0);
    click_key(&mut rt, "page-menu-item-6");
    let sent = replay.borrow().sent.clone();
    assert!(sent.contains(&Command::PageMenuCancel { req: 2 }));
    assert!(sent.contains(&Command::InspectElement { tab: tab.into(), x: 245, y: 188 }));
}

#[test]
fn link_menu_actions_open_preview_copy_and_download() {
    let (mut rt, replay) = app_with((1280.0, 800.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();
    let link = "https://fieldnotes.co/seceda-ridge";

    let mut ctx = plain_ctx(10, tab.0);
    ctx.link_url = link.into();
    replay.borrow_mut().deliver(Event::PageContextMenu(ctx.clone()));
    rt.frame(1.0 / 60.0);

    assert_eq!(
        menu_labels(&rt),
        vec!["Open link in new tab", "Preview link", "Copy link", "Download linked file", "Inspect"]
    );

    // 1. Download linked file (index 3)
    click_key(&mut rt, "page-menu-item-3");
    assert!(replay.borrow().sent.contains(&Command::StartDownload { tab: tab.into(), url: link.into() }));

    // 2. Preview link (index 1)
    ctx.req = 11;
    replay.borrow_mut().deliver(Event::PageContextMenu(ctx.clone()));
    rt.frame(1.0 / 60.0);
    click_key(&mut rt, "page-menu-item-1");
    assert!(rt.state.link_preview.is_some(), "Preview link should open in-app Link Preview");

    // 3. Open link in new tab (index 0)
    ctx.req = 12;
    replay.borrow_mut().deliver(Event::PageContextMenu(ctx));
    rt.frame(1.0 / 60.0);
    click_key(&mut rt, "page-menu-item-0");
    assert!(
        replay.borrow().sent.iter().any(|c| matches!(c, Command::CreateTab { url, .. } if url == link)),
        "Open link in new tab should create a normal tab for the link"
    );
}

#[test]
fn zoom_submenu_keyboard_and_actions_target_pane() {
    let (mut rt, replay) = app_with((1280.0, 800.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();

    let mut ctx = plain_ctx(20, tab.0);
    ctx.zoom_percent = 125;
    replay.borrow_mut().deliver(Event::PageContextMenu(ctx));
    rt.frame(1.0 / 60.0);

    // Click Zoom row (index 5) -> enters Zoom submenu in place without dismissing menu.
    click_key(&mut rt, "page-menu-item-5");
    assert!(rt.state.page_menu.is_some());
    assert_eq!(
        menu_labels(&rt),
        vec!["Zoom (125%)", "Zoom In", "Zoom Out", "Actual Size", "Zoom Controls…"]
    );

    // Click Zoom In (index 1) -> sends Command::Zoom { tab, dir: 1 }.
    click_key(&mut rt, "page-menu-item-1");
    assert!(rt.state.page_menu.is_none());
    assert!(replay.borrow().sent.contains(&Command::Zoom { tab: tab.into(), dir: 1 }));

    // Reopen, open Zoom submenu, click Zoom Controls… (index 4) -> opens sidebar zoom popover.
    let mut ctx2 = plain_ctx(21, tab.0);
    ctx2.zoom_percent = 125;
    replay.borrow_mut().deliver(Event::PageContextMenu(ctx2));
    rt.frame(1.0 / 60.0);
    click_key(&mut rt, "page-menu-item-5");
    click_key(&mut rt, "page-menu-item-4");
    assert!(rt.state.zoom_popover.as_ref().is_some_and(|p| p.tab == tab));

    // ⌃Tab is the tab switcher's, which closes the menu, and no step in it. Right is the menu's,
    // also on a row that leads nowhere: ⌃⌘→ does not change the Space under it.
    replay.borrow_mut().deliver(Event::PageContextMenu(plain_ctx(22, tab.0)));
    rt.frame(1.0 / 60.0);
    rt.key(rune::KeyEvent { key: rune::Key::Right, mods: rune::Mods { cmd: true, ctrl: true, ..Default::default() } });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.current().active, Some(tab));
    assert!(rt.state.page_menu.is_some());
    rt.key(rune::KeyEvent { key: rune::Key::Tab, mods: rune::Mods { ctrl: true, ..Default::default() } });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.page_menu.is_none());
}

#[test]
fn split_view_exact_pane_targeting_for_non_active_pane() {
    let (mut rt, replay) = app_with((1280.0, 800.0), |st| {
        let tabs: Vec<_> = st.b.current().ordered().collect();
        let (left, right) = (tabs[0], tabs[1]);
        st.b.split(left, right, lointain_core::Side::Right).unwrap();
        st.b.select_tab(left).unwrap();
        st.pages.set_nav(right, Nav { back: true, forward: true });
    });
    let tabs: Vec<_> = rt.state.b.current().ordered().collect();
    let (left, right) = (tabs[0], tabs[1]);
    assert_eq!(rt.state.b.current().active, Some(left), "left pane is active");

    // Right-click the NON-ACTIVE right pane!
    let mut ctx = plain_ctx(30, right.0);
    ctx.pos = [900.0, 220.0];
    ctx.page_x = 120;
    ctx.page_y = 140;
    ctx.can_back = true;
    ctx.can_forward = true;
    ctx.page_url = "https://www.trenitalia.com/bolzano".into();
    replay.borrow_mut().deliver(Event::PageContextMenu(ctx.clone()));
    rt.frame(1.0 / 60.0);

    // Click Back (index 0) -> must target `right.0`, NOT active `left.0`!
    click_key(&mut rt, "page-menu-item-0");
    assert!(replay.borrow().sent.contains(&Command::Back(right.into())));
    assert!(!replay.borrow().sent.contains(&Command::Back(left.into())));

    // Right-click right pane again and click Inspect (index 6) -> must inspect `right.0`!
    ctx.req = 31;
    replay.borrow_mut().deliver(Event::PageContextMenu(ctx.clone()));
    rt.frame(1.0 / 60.0);
    click_key(&mut rt, "page-menu-item-6");
    assert!(replay.borrow().sent.contains(&Command::InspectElement { tab: right.into(), x: 120, y: 140 }));

    // Right-click right pane again and click Find in page (index 4) -> selects right pane & opens Find!
    ctx.req = 32;
    replay.borrow_mut().deliver(Event::PageContextMenu(ctx));
    rt.frame(1.0 / 60.0);
    click_key(&mut rt, "page-menu-item-4");
    assert_eq!(rt.state.b.current().active, Some(right), "Find targets right-clicked split pane");
    assert!(rt.state.bar.open && rt.state.bar.mode == BarMode::Find);
}

#[test]
fn edit_selection_and_media_preserve_native_chromium_commands() {
    let (mut rt, replay) = app_with((1280.0, 800.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();

    // 1. Editable field with spellcheck + edit commands -> forwards native command_id via PageMenuCommand.
    let mut edit_ctx = plain_ctx(40, tab.0);
    edit_ctx.is_editable = true;
    edit_ctx.selection_text = "Dolomites".into();
    edit_ctx.native_items = vec![
        ContextMenuItem { command_id: 200, label: "Dolomites".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 110, label: "Undo".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 112, label: "Cut".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 113, label: "Copy".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 114, label: "Paste".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 117, label: "Select All".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
    ];
    replay.borrow_mut().deliver(Event::PageContextMenu(edit_ctx));
    rt.frame(1.0 / 60.0);

    let labels = menu_labels(&rt);
    assert!(labels.contains(&"Undo".to_string()));
    assert!(labels.contains(&"Cut".to_string()));
    assert!(labels.contains(&"Paste".to_string()));
    assert!(labels.contains(&"Inspect".to_string()));

    let cut_idx = labels.iter().position(|l| l == "Cut").unwrap();
    click_key(&mut rt, &format!("page-menu-item-{cut_idx}"));
    assert!(replay.borrow().sent.contains(&Command::PageMenuCommand { req: 40, command_id: 112 }));
    assert!(
        !replay.borrow().sent.contains(&Command::PageMenuCancel { req: 40 }),
        "Native Chromium command must invoke PageMenuCommand (cont), never PageMenuCancel"
    );

    // 2. Media (video) with native Loop / Mute / Save video commands -> preserved and forwarded.
    let mut media_ctx = plain_ctx(41, tab.0);
    media_ctx.media_type = 2; // video
    media_ctx.source_url = "https://fieldnotes.co/clip.mp4".into();
    media_ctx.native_items = vec![
        ContextMenuItem { command_id: 50100, label: "Loop".into(), enabled: true, checked: true, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 50101, label: "Show controls".into(), enabled: true, checked: true, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 50102, label: "Save video as…".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
    ];
    replay.borrow_mut().deliver(Event::PageContextMenu(media_ctx));
    rt.frame(1.0 / 60.0);

    let labels = menu_labels(&rt);
    assert!(labels.contains(&"Loop".to_string()));
    assert!(labels.contains(&"Show controls".to_string()));
    assert!(labels.contains(&"Save video as…".to_string()));
    let loop_idx = labels.iter().position(|l| l == "Loop").unwrap();
    click_key(&mut rt, &format!("page-menu-item-{loop_idx}"));
    assert!(replay.borrow().sent.contains(&Command::PageMenuCommand { req: 41, command_id: 50100 }));
}

#[test]
fn private_night_link_actions_preserve_privacy_isolation() {
    let (mut rt, replay) = app_with((1280.0, 800.0), |st| {
        let (p, _) = st.b.open_private("Private");
        let t = st.b.new_tab(p, "https://fieldnotes.co/dolomites").unwrap();
        st.b.tab_mut(t).unwrap().title = "The Dolomites".into();
        st.b.tab_mut(t).unwrap().loading = false;
    });
    let tab = rt.state.b.current().active.unwrap();
    assert!(rt.state.b.is_private(tab));

    let link = "https://fieldnotes.co/private-trail";
    let mut ctx = plain_ctx(50, tab.0);
    ctx.private = true;
    ctx.link_url = link.into();
    replay.borrow_mut().deliver(Event::PageContextMenu(ctx));
    rt.frame(1.0 / 60.0);

    // Click "Open link in new tab" (index 0) -> must create a PRIVATE tab!
    click_key(&mut rt, "page-menu-item-0");
    assert!(
        replay.borrow().sent.iter().any(|c| matches!(c, Command::CreatePrivateTab { url, .. } if url == link)),
        "Private link context menu must open link in a private tab"
    );
    assert!(
        !replay.borrow().sent.iter().any(|c| matches!(c, Command::CreateTab { url, .. } if url == link)),
        "Private link context menu must never leak into a normal tab"
    );
}

#[test]
fn escape_outside_click_and_cef_dismiss_cleanly_cancel_callback() {
    let (mut rt, replay) = app_with((1280.0, 800.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();

    // 1. Escape closes and cancels.
    replay.borrow_mut().deliver(Event::PageContextMenu(plain_ctx(60, tab.0)));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.page_menu.is_some());
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.page_menu.is_none());
    assert!(replay.borrow().sent.contains(&Command::PageMenuCancel { req: 60 }));

    // 2. Outside click closes and cancels.
    replay.borrow_mut().deliver(Event::PageContextMenu(plain_ctx(61, tab.0)));
    rt.frame(1.0 / 60.0);
    rt.pointer_down(120.0, 120.0);
    rt.pointer_up(120.0, 120.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.page_menu.is_none());
    assert!(replay.borrow().sent.contains(&Command::PageMenuCancel { req: 61 }));

    // 3. CEF self-dismissal closes without double-cancelling.
    replay.borrow_mut().deliver(Event::PageContextMenu(plain_ctx(62, tab.0)));
    rt.frame(1.0 / 60.0);
    replay.borrow_mut().deliver(Event::PageContextMenuDismiss { req: 62 });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.page_menu.is_none());
    assert!(!replay.borrow().sent.contains(&Command::PageMenuCancel { req: 62 }));
}

#[test]
fn chrome_runtime_editable_menu_never_fabricates_or_duplicates_edit_actions() {
    let (mut rt, replay) = app_with((1280.0, 800.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();

    // Realistic Chromium 158 RuntimeStyle::CHROME IDC command IDs (NOT Alloy 110..=117).
    let mut edit_ctx = plain_ctx(70, tab.0);
    edit_ctx.is_editable = true;
    edit_ctx.selection_text = "editable text A".into();
    edit_ctx.native_items = vec![
        ContextMenuItem { command_id: 50154, label: "Undo".into(), enabled: false, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 50155, label: "Redo".into(), enabled: false, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 50151, label: "Cut".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 50150, label: "Copy".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 50152, label: "Paste".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 50156, label: "Select All".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 50191, label: "Search Google for “editable text A”".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem {
            command_id: 103,
            label: "Writing Direction".into(),
            enabled: true,
            checked: false,
            separator: false,
            submenu: vec![
                ContextMenuItem { command_id: 104, label: "Default".into(), enabled: true, checked: true, separator: false, submenu: vec![] },
                ContextMenuItem { command_id: 105, label: "Left to Right".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
                ContextMenuItem { command_id: 106, label: "Right to Left".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
            ],
        },
        ContextMenuItem {
            command_id: 100,
            label: "Speech".into(),
            enabled: true,
            checked: false,
            separator: false,
            submenu: vec![
                ContextMenuItem { command_id: 101, label: "Start Speaking".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
                ContextMenuItem { command_id: 102, label: "Stop Speaking".into(), enabled: false, checked: false, separator: false, submenu: vec![] },
            ],
        },
        ContextMenuItem { command_id: 50162, label: "Inspect".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
    ];
    replay.borrow_mut().deliver(Event::PageContextMenu(edit_ctx));
    rt.frame(1.0 / 60.0);

    let rows = lointain::page_menu::entries(&rt.state, rt.state.page_menu.as_ref().unwrap());
    assert_eq!(rows.iter().find(|r| r.label == "Undo").unwrap().shortcut, "⌘Z");
    assert_eq!(rows.iter().find(|r| r.label == "Redo").unwrap().shortcut, "⇧⌘Z");
    assert_eq!(rows.iter().find(|r| r.label == "Cut").unwrap().shortcut, "⌘X");
    assert_eq!(rows.iter().find(|r| r.label == "Copy").unwrap().shortcut, "⌘C");
    assert_eq!(rows.iter().find(|r| r.label == "Paste").unwrap().shortcut, "⌘V");
    assert_eq!(rows.iter().find(|r| r.label == "Select All").unwrap().shortcut, "⌘A");

    let labels = menu_labels(&rt);
    assert_eq!(
        labels.iter().filter(|l| l.as_str() == "Select All").count(),
        1,
        "Select All must appear exactly once, never duplicated with a fabricated Alloy row: {labels:?}"
    );
    assert_eq!(labels.iter().filter(|l| l.as_str() == "Cut").count(), 1);
    assert_eq!(labels.iter().filter(|l| l.as_str() == "Copy").count(), 1);
    assert_eq!(labels.iter().filter(|l| l.as_str() == "Paste").count(), 1);
    assert_eq!(labels.iter().filter(|l| l.as_str() == "Inspect").count(), 1);
    assert!(labels.contains(&"Zoom".to_string()), "built-in Zoom submenu must remain available");
    assert!(!labels.contains(&"Writing Direction".to_string()), "unsupported macOS submenu Writing Direction must be omitted at UI: {labels:?}");
    assert!(!labels.contains(&"Speech".to_string()), "unsupported macOS submenu Speech must be omitted at UI: {labels:?}");

    let select_all_idx = labels.iter().position(|l| l == "Select All").unwrap();
    click_key(&mut rt, &format!("page-menu-item-{select_all_idx}"));
    let sent = replay.borrow().sent.clone();
    assert!(
        sent.contains(&Command::PageMenuCommand { req: 70, command_id: 50156 }),
        "Select All must forward Chromium's actual IDC command_id (50156), got {sent:?}"
    );
    assert!(
        !sent.contains(&Command::PageMenuCommand { req: 70, command_id: 117 }),
        "Must never forward fabricated Alloy MENU_ID_SELECT_ALL (117)"
    );

    // Editable field with empty native_items must never fabricate fake NativeCommand rows.
    let mut empty_edit = plain_ctx(71, tab.0);
    empty_edit.is_editable = true;
    empty_edit.native_items = vec![];
    replay.borrow_mut().deliver(Event::PageContextMenu(empty_edit));
    rt.frame(1.0 / 60.0);
    let empty_labels = menu_labels(&rt);
    assert_eq!(empty_labels, vec!["Zoom", "Inspect"], "no fabricated edit commands when Chromium offers none");
}

#[test]
fn localized_chromium_menu_preserves_labels_and_deduplicates_by_command_id() {
    let (mut rt, replay) = app_with((1280.0, 800.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();

    // French-localized Chromium editable menu with selection + spellcheck.
    let mut fr_edit = plain_ctx(80, tab.0);
    fr_edit.is_editable = true;
    fr_edit.selection_text = "Dolomites".into();
    fr_edit.native_items = vec![
        ContextMenuItem { command_id: 50200, label: "Dolomites".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 50151, label: "Couper".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 50150, label: "Copier".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 50152, label: "Coller".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 50156, label: "Tout sélectionner".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 50191, label: "Rechercher « Dolomites » sur Google".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 50162, label: "Inspecter".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
    ];
    replay.borrow_mut().deliver(Event::PageContextMenu(fr_edit));
    rt.frame(1.0 / 60.0);

    let labels = menu_labels(&rt);
    assert_eq!(labels.iter().filter(|l| l.as_str() == "Tout sélectionner").count(), 1);
    assert!(!labels.iter().any(|l| l.contains("Rechercher «")), "localized Chrome search item deduplicated by IDC: {labels:?}");
    assert!(!labels.iter().any(|l| l == "Inspecter"), "localized Chrome inspect item deduplicated by IDC: {labels:?}");

    let sel_idx = labels.iter().position(|l| l == "Tout sélectionner").unwrap();
    click_key(&mut rt, &format!("page-menu-item-{sel_idx}"));
    assert!(replay.borrow().sent.contains(&Command::PageMenuCommand { req: 80, command_id: 50156 }));

    // Non-editable localized text selection uses Chromium's actual IDC_CONTENT_CONTEXT_COPY (50150) without duplicating.
    let mut fr_sel = plain_ctx(81, tab.0);
    fr_sel.selection_text = "Dolomites".into();
    fr_sel.native_items = vec![
        ContextMenuItem { command_id: 50150, label: "Copier".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 50191, label: "Rechercher « Dolomites » sur Google".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
    ];
    replay.borrow_mut().deliver(Event::PageContextMenu(fr_sel));
    rt.frame(1.0 / 60.0);
    let sel_labels = menu_labels(&rt);
    assert_eq!(sel_labels.iter().filter(|l| l.as_str() == "Copier").count(), 1, "localized Copy must not duplicate: {sel_labels:?}");
    let copy_idx = sel_labels.iter().position(|l| l == "Copier").unwrap();
    click_key(&mut rt, &format!("page-menu-item-{copy_idx}"));
    assert!(replay.borrow().sent.contains(&Command::PageMenuCommand { req: 81, command_id: 50150 }));
    // Localized plain-page Chrome items (including QR code id 51034) deduplicate by command ID.
    let mut fr_plain = plain_ctx(82, tab.0);
    fr_plain.native_items = vec![
        ContextMenuItem { command_id: 33000, label: "Précédent".into(), enabled: false, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 33002, label: "Actualiser".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 51034, label: "Créer un code QR pour cette page".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 50162, label: "Inspecter".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
    ];
    replay.borrow_mut().deliver(Event::PageContextMenu(fr_plain));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        menu_labels(&rt),
        vec!["Back", "Forward", "Reload", "Copy link", "Find in page", "Zoom", "Inspect"],
        "localized plain-page Chromium items (including QR 51034) must be superseded by IDC"
    );
}

#[test]
fn unsupported_native_submenus_are_omitted_and_submenu_or_invalid_commands_cancel_safely() {
    let (mut rt, replay) = app_with((1280.0, 800.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();

    // Real Chromium 158 macOS editable menu IDs: root Undo(50154, disabled), Select All(50156),
    // Writing Direction(103 -> 104/105/106), Speech(100 -> 101/102).
    let mut ctx = plain_ctx(90, tab.0);
    ctx.is_editable = true;
    ctx.native_items = vec![
        ContextMenuItem { command_id: 50154, label: "Undo".into(), enabled: false, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem { command_id: 50156, label: "Select All".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
        ContextMenuItem {
            command_id: 103,
            label: "Writing Direction".into(),
            enabled: true,
            checked: false,
            separator: false,
            submenu: vec![
                ContextMenuItem { command_id: 104, label: "Default".into(), enabled: true, checked: true, separator: false, submenu: vec![] },
                ContextMenuItem { command_id: 105, label: "Left to Right".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
                ContextMenuItem { command_id: 106, label: "Right to Left".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
            ],
        },
        ContextMenuItem {
            command_id: 100,
            label: "Speech".into(),
            enabled: true,
            checked: false,
            separator: false,
            submenu: vec![
                ContextMenuItem { command_id: 101, label: "Start Speaking".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
                ContextMenuItem { command_id: 102, label: "Stop Speaking".into(), enabled: false, checked: false, separator: false, submenu: vec![] },
            ],
        },
    ];
    replay.borrow_mut().deliver(Event::PageContextMenu(ctx.clone()));
    rt.frame(1.0 / 60.0);

    // Unsupported native submenus are omitted from the UI while root editing + built-in Zoom stay.
    let labels = menu_labels(&rt);
    assert!(labels.contains(&"Undo".to_string()));
    assert!(labels.contains(&"Select All".to_string()));
    assert!(labels.contains(&"Zoom".to_string()));
    assert!(!labels.contains(&"Writing Direction".to_string()), "Writing Direction must be omitted: {labels:?}");
    assert!(!labels.contains(&"Speech".to_string()), "Speech must be omitted: {labels:?}");

    // Clicking built-in Zoom still opens Lointain's Zoom submenu cleanly.
    let zoom_idx = labels.iter().position(|l| l == "Zoom").unwrap();
    click_key(&mut rt, &format!("page-menu-item-{zoom_idx}"));
    assert_eq!(menu_labels(&rt)[0], "Zoom (100%)");
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
    // Still open at root after Esc from Zoom; click Select All -> forwards real 50156.
    let root_labels = menu_labels(&rt);
    let sel_idx = root_labels.iter().position(|l| l == "Select All").unwrap();
    click_key(&mut rt, &format!("page-menu-item-{sel_idx}"));
    assert!(replay.borrow().sent.contains(&Command::PageMenuCommand { req: 90, command_id: 50156 }));

    // Programmatically attempting unoffered (117), disabled root (50154), submenu containers
    // (103, 100), or submenu delegate leaves (104, 105, 106, 101, 102) must cancel safely.
    for (req, bad_id) in [
        (91, 117),
        (92, 50154),
        (93, 103),
        (94, 106),
        (95, 100),
        (96, 101),
        (97, 102),
    ] {
        let mut c = ctx.clone();
        c.req = req;
        replay.borrow_mut().deliver(Event::PageContextMenu(c));
        rt.frame(1.0 / 60.0);
        rt.update(|s, tx| s.run_page_menu_action(lointain::page_menu::Action::NativeCommand(bad_id), tx));
        rt.frame(1.0 / 60.0);
        let sent = replay.borrow().sent.clone();
        assert!(sent.contains(&Command::PageMenuCancel { req }), "invalid/submenu command {bad_id} must cancel req {req}");
        assert!(
            !sent.contains(&Command::PageMenuCommand { req, command_id: bad_id }),
            "invalid/submenu command {bad_id} must never send PageMenuCommand"
        );
    }
}

#[test]
fn extension_submenus_work_recursively_while_disabled_ancestors_and_native_submenus_stay_blocked() {
    let (mut rt, replay) = app_with((1280.0, 800.0), |_| {});
    let tab = rt.state.b.current().active.unwrap();

    let mut ctx = plain_ctx(100, tab.0);
    ctx.native_items = vec![
        ContextMenuItem {
            command_id: 49000,
            label: "FR2 single row".into(),
            enabled: true,
            checked: false,
            separator: false,
            submenu: vec![],
        },
        ContextMenuItem {
            command_id: 49001,
            label: "FR2 Two Items".into(),
            enabled: true,
            checked: false,
            separator: false,
            submenu: vec![
                ContextMenuItem {
                    command_id: 49002,
                    label: "FR2 nested one".into(),
                    enabled: true,
                    checked: false,
                    separator: false,
                    submenu: vec![],
                },
                ContextMenuItem {
                    command_id: 49003,
                    label: "FR2 nested two".into(),
                    enabled: false,
                    checked: false,
                    separator: false,
                    submenu: vec![],
                },
                ContextMenuItem {
                    command_id: 49004,
                    label: "FR2 Deeper Group".into(),
                    enabled: true,
                    checked: false,
                    separator: false,
                    submenu: vec![ContextMenuItem {
                        command_id: 49005,
                        label: "FR2 deep leaf".into(),
                        enabled: true,
                        checked: true,
                        separator: false,
                        submenu: vec![],
                    }],
                },
            ],
        },
        ContextMenuItem {
            command_id: 49010,
            label: "Disabled Ext Group".into(),
            enabled: false,
            checked: false,
            separator: false,
            submenu: vec![ContextMenuItem {
                command_id: 49011,
                label: "Should Stay Blocked".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![],
            }],
        },
        ContextMenuItem {
            command_id: 103,
            label: "Writing Direction".into(),
            enabled: true,
            checked: false,
            separator: false,
            submenu: vec![ContextMenuItem {
                command_id: 106,
                label: "Right to Left".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![],
            }],
        },
        ContextMenuItem {
            command_id: 100,
            label: "Speech".into(),
            enabled: true,
            checked: false,
            separator: false,
            submenu: vec![ContextMenuItem {
                command_id: 101,
                label: "Start Speaking".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![],
            }],
        },
    ];

    replay.borrow_mut().deliver(Event::PageContextMenu(ctx.clone()));
    rt.frame(1.0 / 60.0);

    let root_labels = menu_labels(&rt);
    assert!(root_labels.contains(&"FR2 single row".to_string()));
    assert!(root_labels.contains(&"FR2 Two Items".to_string()));
    assert!(!root_labels.contains(&"Writing Direction".to_string()));
    assert!(!root_labels.contains(&"Speech".to_string()));

    // Clicking disabled extension submenu does NOT open it.
    let dis_idx = root_labels.iter().position(|l| l == "Disabled Ext Group").unwrap();
    click_key(&mut rt, &format!("page-menu-item-{dis_idx}"));
    assert_eq!(menu_labels(&rt), root_labels, "disabled extension submenu must not open");

    // Open enabled multi-item extension submenu -> navigate to 2nd level -> pop back with Escape -> click leaf 49002.
    let sub_idx = root_labels.iter().position(|l| l == "FR2 Two Items").unwrap();
    click_key(&mut rt, &format!("page-menu-item-{sub_idx}"));
    assert_eq!(menu_labels(&rt), vec!["FR2 Two Items", "FR2 nested one", "FR2 nested two", "FR2 Deeper Group"]);

    // Enter 2nd-level nested extension submenu.
    click_key(&mut rt, "page-menu-item-3");
    assert_eq!(menu_labels(&rt), vec!["FR2 Deeper Group", "FR2 deep leaf"]);

    // Escape pops one level back to FR2 Two Items (not closing the whole menu).
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
    assert_eq!(menu_labels(&rt), vec!["FR2 Two Items", "FR2 nested one", "FR2 nested two", "FR2 Deeper Group"]);

    // Click enabled nested leaf 49002 -> forwards PageMenuCommand { req: 100, command_id: 49002 }.
    click_key(&mut rt, "page-menu-item-1");
    assert!(replay.borrow().sent.contains(&Command::PageMenuCommand { req: 100, command_id: 49002 }));

    // Reopen and execute deeply nested leaf 49005.
    let mut ctx2 = ctx.clone();
    ctx2.req = 101;
    replay.borrow_mut().deliver(Event::PageContextMenu(ctx2));
    rt.frame(1.0 / 60.0);
    let sub_idx = menu_labels(&rt).iter().position(|l| l == "FR2 Two Items").unwrap();
    click_key(&mut rt, &format!("page-menu-item-{sub_idx}"));
    click_key(&mut rt, "page-menu-item-3");
    click_key(&mut rt, "page-menu-item-1");
    assert!(replay.borrow().sent.contains(&Command::PageMenuCommand { req: 101, command_id: 49005 }));

    // Programmatically attempting disabled nested leaf (49003), child of disabled ancestor (49011),
    // extension submenu container (49001), or non-extension submenu leaves (101, 106) must cancel safely.
    for (req, bad_id) in [(102, 49003), (103, 49011), (104, 49001), (105, 101), (106, 106)] {
        let mut c = ctx.clone();
        c.req = req;
        replay.borrow_mut().deliver(Event::PageContextMenu(c));
        rt.frame(1.0 / 60.0);
        rt.update(|s, tx| s.run_page_menu_action(lointain::page_menu::Action::NativeCommand(bad_id), tx));
        rt.frame(1.0 / 60.0);
        let sent = replay.borrow().sent.clone();
        assert!(sent.contains(&Command::PageMenuCancel { req }), "blocked command {bad_id} must cancel req {req}");
        assert!(!sent.contains(&Command::PageMenuCommand { req, command_id: bad_id }));
    }
}

#[test]
fn tab_switch_and_tab_close_cancel_open_page_menu() {
    let (mut rt, replay) = app_with((1280.0, 800.0), |s| {
        let sp = s.b.active_space;
        let t2 = s.b.new_tab(sp, "https://two.example/").unwrap();
        s.pages.attach_live(t2, s.b.tab_jar(t2));
    });
    let tabs = rt.state.b.current().tabs.clone();
    let (t1, t2) = (tabs[0], tabs[1]);
    rt.state.select(t1);
    rt.frame(1.0 / 60.0);

    // 1. Switching tabs while page menu is open dismisses it and sends PageMenuCancel.
    replay.borrow_mut().deliver(Event::PageContextMenu(plain_ctx(120, t1.0)));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.page_menu.is_some());
    rt.state.select(t2);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.page_menu.is_none());
    assert!(replay.borrow().sent.contains(&Command::PageMenuCancel { req: 120 }));

    // 2. Closing the active tab while page menu is open dismisses it and sends PageMenuCancel.
    replay.borrow_mut().deliver(Event::PageContextMenu(plain_ctx(121, t2.0)));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.page_menu.is_some());
    rt.state.close(t2);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.page_menu.is_none());
    assert!(replay.borrow().sent.contains(&Command::PageMenuCancel { req: 121 }));
}
