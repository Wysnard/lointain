//! Track B1 — Interactive surface lifecycle characterization:
//! - Pending vs visible state phases (`nav_history`, `site_info`, `switcher`, `copy_hint`, `zoom_popover`, `peek`)
//! - Complete `crate::on_key` Escape precedence chain (every layer including `agent_pill`, `welcome`,
//!   shortcut recording, `settings`, and `history`)
//! - Nested multi-Escape sub-steps & IME preedit guards
//! - Dismissal vs cancellation cleanup & `pending_move`/`queued_moves`
//! - Focus restoration vs quiet teardown
//! - Navigation / Space switch / Private boundary teardown
//! - Non-modal & supporting surface coexistence

use crate::common::*;
use lointain::nav_history::{self, NavDirection};
use lointain::sidebar_keys;
use lointain::sidebar_peek;
use lointain::state::{BarMode, State};
use lointain::tab_menu::{Section as TabMenuSection, entries as tab_menu_entries};
use lointain_core::Section;
use lointain_engine::seam::{Command, Host, Replay};
use lointain_engine::{Event, PeekSignal, SitePermission};
use rune::{Key, KeyEvent, Mods, Tx};

// ---- Pending vs visible state lifecycle ---------------------------------------------------------

#[test]
fn pending_vs_visible_states_distinguish_armed_loading_and_shown_phases() {
    // 1. `nav_history`: PendingOpen (350ms dwell) -> Open+Loading -> Visible (`Host::NavHistoryOpen`).
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        rt.state.pages.set_nav(tab, lointain::state::Nav { back: true, ..rt.state.pages.nav(tab).unwrap_or_default() });

        rt.update(|s, tx| nav_history::on_arrow_hover(s, NavDirection::Back, true, true, false, tx));
        assert!(rt.state.nav_history.pending_open.is_some());
        assert!(!rt.state.nav_history.is_open() && !rt.state.nav_history.is_visible());
        assert!(!replay.borrow().sent.iter().any(|c| matches!(c, Command::NavHistory { .. })));

        assert!(rt.state.close_nav_history());
        assert!(rt.state.nav_history.pending_open.is_none());

        rt.update(|s, tx| nav_history::on_arrow_hover(s, NavDirection::Back, true, true, false, tx));
        rt.frame(0.40);
        assert!(rt.state.nav_history.is_open() && !rt.state.nav_history.is_visible());
        let req = rt.state.nav_history.open.as_ref().unwrap().req;
        assert!(replay.borrow().sent.iter().any(|c| matches!(c, Command::NavHistory { tab: t, req: r } if *t == tab.0 && *r == req)));
        assert!(!replay.borrow().host.iter().any(|h| matches!(h, Host::NavHistoryOpen(true))));

        assert!(!rt.state.on_nav_history_event(tab.0, req + 99, 1, nav_entries()));
        assert!(!rt.state.nav_history.is_visible());
        assert!(rt.state.on_nav_history_event(tab.0, req, 1, nav_entries()));
        assert!(rt.state.nav_history.is_visible());
        assert!(replay.borrow().host.iter().any(|h| matches!(h, Host::NavHistoryOpen(true))));

        assert!(rt.state.close_nav_history());
        assert_eq!(
            replay.borrow().host.iter().rev().find_map(|h| match h { Host::NavHistoryOpen(v) => Some(*v), _ => None }),
            Some(false)
        );
    }

    // 2. `site_info`: monotonic `site_info_req` + `Command::InspectSite`.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        rt.update(|s, tx| s.toggle_site_info(tx));
        let req1 = rt.state.site_info_req;
        assert!(req1 >= 1 && rt.state.site_info.as_ref().is_some_and(|i| i.req == req1 && i.permissions.is_none()));
        assert!(replay.borrow().sent.iter().any(|c| matches!(c, Command::InspectSite { req, .. } if *req == req1)));
        rt.update(|s, tx| s.toggle_site_info(tx));
        assert!(rt.state.site_info.is_none());
        rt.update(|s, tx| s.toggle_site_info(tx));
        assert!(rt.state.site_info_req > req1);
    }

    // 3. `switcher`: `Armed` (< 140ms) vs `Visible` (>= 140ms), plus `Host::SwitcherActive`.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let original = rt.state.b.current().active.unwrap();
        rt.update(|s, tx| lointain::switcher::step(s, false, tx));
        assert!(rt.state.switcher.is_active() && !rt.state.switcher.is_visible());
        assert!(replay.borrow().host.iter().any(|h| matches!(h, Host::SwitcherActive(true))));
        rt.update(|s, tx| lointain::switcher::commit(s, tx));
        assert!(!rt.state.switcher.is_active() && rt.state.b.current().active != Some(original));
        assert_eq!(
            replay.borrow().host.iter().rev().find_map(|h| match h { Host::SwitcherActive(v) => Some(*v), _ => None }),
            Some(false)
        );
    }

    // 4. `copy_hint`: real hover arming -> Pending (< 650ms, does NOT swallow Escape) vs crossing
    //    the real 650ms delay -> Visible (>= 650ms, consumes Escape and preserves toast below).
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        rt.state.notify_success("Toast below pending hint");
        rt.update(|s, tx| lointain::copy_hint::on_hover(s, true, tx));
        assert!(rt.state.copy_hint.is_pending() && !rt.state.copy_hint.is_visible());
        press(&mut rt, Key::Escape);
        assert!(!rt.state.copy_hint.is_active(), "pending copy_hint cleared on Escape");
        assert!(rt.state.visible_toast().is_none(), "pending copy_hint does NOT swallow Escape");

        // Leave and re-enter hover cleanly, then advance real virtual clock past 650ms DELAY_SECS.
        rt.update(|s, tx| {
            lointain::copy_hint::on_hover(s, false, tx);
            s.notify_success("Toast below visible hint");
            lointain::copy_hint::on_hover(s, true, tx);
        });
        assert!(rt.state.copy_hint.is_pending());
        rt.frame(0.70);
        assert!(rt.state.copy_hint.is_visible(), "crossing real 650ms delay transitions copy_hint to Visible");
        press(&mut rt, Key::Escape);
        assert!(!rt.state.copy_hint.is_active(), "Escape dismisses visible copy_hint");
        assert!(rt.state.visible_toast().is_some(), "visible copy_hint consumes Escape, keeping toast alive");
    }

    // 5. `zoom_popover` 1.5s `auto_dismiss` timer expiry vs `Key::Tab` `keyboard_active` pause.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        rt.update(|s, tx| s.open_zoom_popover(tab, true, tx));
        rt.frame(1.6);
        assert!(rt.state.zoom_popover.is_none(), "auto_dismiss zoom popover closes after 1.5s");

        rt.update(|s, tx| s.open_zoom_popover(tab, true, tx));
        press(&mut rt, Key::Tab);
        assert!(rt.state.zoom_popover.as_ref().is_some_and(|p| p.keyboard_active && p.dismiss_at.is_none()));
        rt.frame(2.0);
        assert!(rt.state.zoom_popover.is_some(), "keyboard_active pauses zoom popover auto_dismiss");
    }

    // 6. `peek`: `PendingReveal` (190ms) -> `Visible` -> `PendingHide` (310ms) -> `Hidden`.
    {
        let mut rt = main_runtime(|s| {
            s.sidebar = false;
            s.sidebar_shown = 0.0;
        }, STANDARD);
        rt.update(|s, tx| {
            sidebar_peek::on_signal(s, PeekSignal::EdgeEnter, tx);
        });
        assert!(rt.state.peek.is_pending_reveal() && !rt.state.peek.is_visible());
        rt.frame(0.25);
        assert!(rt.state.peek.is_visible());
        rt.update(|s, tx| {
            sidebar_peek::on_signal(s, PeekSignal::EdgeLeave, tx);
        });
        assert!(rt.state.peek.is_pending_hide());
        rt.frame(0.40);
        assert!(!rt.state.peek.is_active());
    }
}

// ---- Complete crate::on_key Escape precedence chain ---------------------------------------------

#[test]
fn escape_precedence_chain_unwinds_every_on_key_layer_in_exact_order() {
    // Exercises EVERY Escape layer in `crates/app/src/lib.rs::on_key` from top to bottom:
    //   Part A: `link_preview` > `agent_pill` (gated on `tab_menu.is_none() && page_menu.is_none()`) > `renaming`,
    //           and `tab_menu` / `page_menu` > `agent_pill`.
    //   Part B (numbered 1-24 matching the assertions below):
    //     1. confirm -> 2. switcher -> 3. bar -> 4. link_preview -> 5. tab_menu -> 6. page_menu ->
    //     7. renaming -> 8. creating_space -> 9. folder_editor -> 10a/10b/10c. welcome (passes Esc
    //     through!) -> shortcut recording (`ext_manager.recording_shortcut`, `settings.recording_key`) ->
    //     11. site_info -> 12. zoom_popover -> 13. nav_history -> 14. downloads_drawer ->
    //     15. copy_hint -> 16. hover_preview -> 17. drag (unpauses sidebar_keys) -> 18. sidebar_keys ->
    //     19. tab_selection -> 20. peek -> 21. settings::on_key -> 22. history::on_key ->
    //     23. toast -> 24. private_info_open.
    let esc = |s: &mut State| {
        let mut tx = Tx::default();
        let ev = KeyEvent { key: Key::Escape, mods: Mods::default() };
        assert!(lointain::on_key(s, &ev, &mut tx), "Escape must be consumed");
    };

    // Part A: `agent_pill` sits directly between `link_preview` and `tab_menu` — gated on
    // `tab_menu.is_none() && page_menu.is_none()` (so `tab_menu`/`page_menu` beat `agent_pill`,
    // while `agent_pill` beats `renaming` and everything below it).
    {
        let mut rt = run_scene("agent-pill", STANDARD, |_| {});
        send_key(&mut rt, Key::Enter, Mods { alt: true, ..Mods::default() });
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        assert!(lointain::agent_pill::card_open(&rt.state) && lointain::agent_pill::has_keys(&rt.state));
        let tab = rt.state.b.current().active.unwrap();
        let sp = rt.state.b.active_space;
        // Stack `link_preview` above and `renaming` below; keep menus closed.
        rt.state.link_preview = Some(lointain::link_preview::LinkPreview {
            key: lointain_engine::LINK_PREVIEW_BASE + 90,
            source_tab: Some(tab),
            source_space: sp,
            private: false,
            jar: 0,
            url: "https://example.org/p".into(),
            title: "P".into(),
            loading: false,
            secure: true,
            failed: false,
            demo: None,
        });
        rt.state.renaming = Some((sp, rune::TextEdit::new("Personal")));
        // 1st Esc closes `link_preview` before `agent_pill`.
        esc(&mut rt.state);
        assert!(rt.state.link_preview.is_none() && lointain::agent_pill::card_open(&rt.state));
        // 2nd Esc shrinks `agent_pill` before `renaming`.
        esc(&mut rt.state);
        assert!(!lointain::agent_pill::card_open(&rt.state) && rt.state.renaming.is_some());

        // When `tab_menu` or `page_menu` IS open, the menu beats `agent_pill` because `lib.rs` gates
        // `agent_pill::key_beside` on `s.tab_menu.is_none() && s.page_menu.is_none()`.
        rt.state.renaming = None;
        send_key(&mut rt, Key::Enter, Mods { alt: true, ..Mods::default() });
        rt.frame(1.0 / 60.0);
        assert!(lointain::agent_pill::card_open(&rt.state));
        rt.state.open_tab_menu_at(tab, TabMenuSection::Root, [10.0, 120.0, 200.0, 28.0], format!("tab-{}", tab.0), true);
        esc(&mut rt.state);
        assert!(rt.state.tab_menu.is_none() && lointain::agent_pill::card_open(&rt.state), "tab_menu beats agent_pill");

        rt.state.page_menu = Some(lointain::page_menu::PageMenu {
            ctx: page_menu_at(61, tab.0),
            tab,
            section: lointain::page_menu::Section::Root,
            keys: Default::default(),
            blurred: None,
        });
        esc(&mut rt.state);
        assert!(rt.state.page_menu.is_none() && lointain::agent_pill::card_open(&rt.state), "page_menu beats agent_pill");
    }

    // Part B: Full stack unwind across all remaining layers in `crate::on_key`.
    let (engine, replay) = Replay::shared(vec![]);
    let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
    let active_tab = rt.state.b.current().active.unwrap();
    let other_tab = rt.state.b.current().tabs.iter().copied().find(|&t| t != active_tab).unwrap();
    let active_space = rt.state.b.active_space;
    let preview_key = lointain_engine::LINK_PREVIEW_BASE + 77;

    {
        let mut tx = Tx::default();
        sidebar_keys::toggle(&mut rt.state, &mut tx);
        assert!(rt.state.sidebar_keys.is_on());
    }
    rt.state.confirm = Some(lointain::confirm::SpaceConfirm::Archive { space: active_space, return_focus: None });
    lointain::switcher::show_for_scene(&mut rt.state, 1);
    rt.state.bar.open = true;
    rt.state.bar.mode = BarMode::NewTab;
    rt.state.link_preview = Some(lointain::link_preview::LinkPreview {
        key: preview_key,
        source_tab: Some(active_tab),
        source_space: active_space,
        private: false,
        jar: 0,
        url: "https://example.org/p".into(),
        title: "Preview".into(),
        loading: false,
        secure: true,
        failed: false,
        demo: None,
    });
    rt.state.open_tab_menu_at(active_tab, TabMenuSection::Root, [10.0, 120.0, 200.0, 28.0], format!("tab-{}", active_tab.0), true);
    rt.state.page_menu = Some(lointain::page_menu::PageMenu {
        ctx: page_menu_at(55, active_tab.0),
        tab: active_tab,
        section: lointain::page_menu::Section::Root,
        keys: Default::default(),
        blurred: None,
    });
    rt.state.renaming = Some((active_space, rune::TextEdit::new("Personal")));
    rt.state.creating_space = Some(rune::TextEdit::new("Draft"));
    rt.state.folder_editor = Some(lointain::state::FolderEditor {
        space: active_space,
        folder: None,
        section: Section::Regular,
        initial_tabs: vec![],
        input: rune::TextEdit::new("Docs"),
        error: None,
        holds_keys: true,
    });
    rt.state.welcome.open = true;
    rt.state.settings.recording_key = Some("bar.open".into());
    rt.state.ext_manager.recording_shortcut = Some(("ext-demo".into(), "_execute_action".into()));
    rt.state.site_info = Some(lointain::site_info::SiteInfo {
        tab: active_tab,
        origin: "https://example.com".into(),
        url: "https://example.com".into(),
        host: "example.com".into(),
        private: false,
        secure: true,
        req: 1,
        step: lointain::site_info::Step::Overview,
        open_perm: None,
        options: Default::default(),
        permissions: None,
        cookies: None,
        storage_bytes: None,
        clearing: false,
        cleared: false,
        error: None,
        space: None,
    });
    rt.state.seed_zoom(125, true, true, true);
    rt.state.pages.set_nav(active_tab, lointain::state::Nav { back: true, ..rt.state.pages.nav(active_tab).unwrap_or_default() });
    rt.state.nav_history.open = Some(nav_history::OpenNavMenu {
        tab: active_tab,
        dir: NavDirection::Back,
        req: 1,
        anchor: [162.0, 5.0, 28.0, 28.0],
        strip: false,
        items: vec![nav_history::NavItem {
            entry_id: 1,
            url: "https://prev.example/".into(),
            title: "Prev".into(),
            host: "prev.example".into(),
            monogram: "P".into(),
        }],
        loading: false,
        keys: Default::default(),
        keyboard_driven: false,
        popover_hovered: false,
        arrow_hovered: None,
    });
    rt.state.downloads_drawer.open = true;
    rt.state.copy_hint.show_for_scene(active_tab, rt.state.b.tab(active_tab).unwrap().url.clone());
    rt.state.drag = Some(lointain::drag::Drag {
        item: lointain::drag::DragItem::Tab(active_tab),
        tab: active_tab,
        over: None,
        last: None,
        at: Some([100.0, 250.0]),
        grab: [0.0, 0.0],
    });
    rt.state.tab_selection.tabs.insert(other_tab);
    rt.state.tab_selection.space = Some(active_space);
    rt.state.notify_success("Saved");

    esc(&mut rt.state);
    assert!(rt.state.confirm.is_none() && rt.state.switcher.is_active(), "1: confirm");
    esc(&mut rt.state);
    assert!(!rt.state.switcher.is_active() && rt.state.bar.open, "2: switcher");
    esc(&mut rt.state);
    assert!(!rt.state.bar.open && rt.state.link_preview.is_some(), "3: bar");
    esc(&mut rt.state);
    assert!(rt.state.link_preview.is_none() && rt.state.tab_menu.is_some(), "4: link_preview");
    assert!(replay.borrow().sent.iter().any(|c| matches!(c, Command::CloseTab(k) if *k == preview_key)));
    esc(&mut rt.state);
    assert!(rt.state.tab_menu.is_none() && rt.state.page_menu.is_some(), "5: tab_menu");
    // Re-arm hover_preview (closing tab_menu cleared it via `on_menu_closed`) to prove step 16 ordering.
    rt.state.hover_preview.show_at(lointain::hover_preview::PreviewTarget::Tab(other_tab), other_tab, [10.0, 200.0, 200.0, 32.0]);
    esc(&mut rt.state);
    assert!(rt.state.page_menu.is_none() && rt.state.renaming.is_some(), "6: page_menu");
    assert!(replay.borrow().sent.iter().any(|c| matches!(c, Command::PageMenuCancel { req: 55 })));
    esc(&mut rt.state);
    assert!(rt.state.renaming.is_none() && rt.state.creating_space.is_some(), "7: renaming");
    esc(&mut rt.state);
    assert!(rt.state.creating_space.is_none() && rt.state.folder_editor.is_some(), "8: creating_space");
    esc(&mut rt.state);
    assert!(rt.state.folder_editor.is_none() && rt.state.welcome.open && rt.state.settings.recording_key.is_some(), "9: folder_editor");
    // 10. `welcome::on_key` passes Escape through (does NOT close welcome) -> hits shortcut
    //     recording (`ext_manager.recording_shortcut` first inside `settings::on_key`, then
    //     `settings.recording_key`!).
    esc(&mut rt.state);
    assert!(
        rt.state.welcome.open
            && rt.state.ext_manager.recording_shortcut.is_none()
            && rt.state.settings.recording_key.is_some(),
        "10a: welcome passes Esc through to ext_manager.recording_shortcut first"
    );
    esc(&mut rt.state);
    assert!(
        rt.state.welcome.open && rt.state.settings.recording_key.is_none(),
        "10b: welcome passes Esc through to settings.recording_key next"
    );
    // 10c: Verify `ext_manager.recording_shortcut` alone (with `settings.recording_key == None`
    // and Settings active, as required by `settings::on_key`) still intercepts Escape BEFORE
    // `site_info` and the rest of the stack.
    let saved_url = rt.state.b.tab(active_tab).unwrap().url.clone();
    rt.state.b.tab_mut(active_tab).unwrap().url = "lointain://settings".into();
    assert!(rt.state.settings_active());
    rt.state.ext_manager.recording_shortcut = Some(("ext-demo".into(), "_execute_action".into()));
    esc(&mut rt.state);
    assert!(
        rt.state.ext_manager.recording_shortcut.is_none() && rt.state.site_info.is_some(),
        "10c: ext_manager.recording_shortcut alone on Settings tab beats site_info"
    );
    rt.state.b.tab_mut(active_tab).unwrap().url = saved_url;
    rt.state.welcome.open = false; // clear welcome so `sidebar_keys` is no longer overtaken later
    esc(&mut rt.state);
    assert!(rt.state.site_info.is_none() && rt.state.zoom_popover.is_some(), "11: site_info");
    esc(&mut rt.state);
    assert!(rt.state.zoom_popover.is_none() && rt.state.nav_history.is_open(), "12: zoom_popover");
    esc(&mut rt.state);
    assert!(!rt.state.nav_history.is_open() && rt.state.downloads_drawer.open, "13: nav_history");
    esc(&mut rt.state);
    assert!(!rt.state.downloads_drawer.open && rt.state.copy_hint.is_visible(), "14: downloads_drawer");
    esc(&mut rt.state);
    assert!(!rt.state.copy_hint.is_active() && rt.state.hover_preview.is_visible(), "15: copy_hint");
    esc(&mut rt.state);
    assert!(!rt.state.hover_preview.is_visible() && rt.state.drag.is_some(), "16: hover_preview");
    esc(&mut rt.state);
    assert!(rt.state.drag.is_none() && rt.state.sidebar_keys.is_on(), "17: drag (unpauses sidebar_keys)");
    assert!(sidebar_keys::listening(&rt.state));
    esc(&mut rt.state);
    assert!(!rt.state.sidebar_keys.is_on() && !rt.state.tab_selection.is_empty(), "18: sidebar_keys");
    esc(&mut rt.state);
    assert!(rt.state.tab_selection.is_empty() && rt.state.visible_toast().is_some(), "19: tab_selection");
    rt.state.sidebar = false;
    rt.state.sidebar_shown = 0.0;
    rt.state.peek.show_sticky();
    esc(&mut rt.state);
    assert!(!rt.state.peek.is_visible() && rt.state.visible_toast().is_some(), "20: peek");

    // 21. `settings::on_key` sits between `peek` and `toast` when Settings tab is active.
    rt.state.open_settings();
    rt.state.settings.search = rune::TextEdit::new("zoom");
    esc(&mut rt.state);
    assert!(rt.state.settings.search.text.is_empty() && rt.state.visible_toast().is_some(), "21: settings::on_key beats toast");

    // 22. `history::on_key` sits between `settings::on_key` and `toast` when History tab is active.
    rt.state.open_history();
    rt.state.history_ui.search = rune::TextEdit::new("rust");
    esc(&mut rt.state);
    assert!(rt.state.history_ui.search.text.is_empty() && rt.state.visible_toast().is_some(), "22: history::on_key beats toast");

    // 23. `toast`
    esc(&mut rt.state);
    assert!(rt.state.visible_toast().is_none(), "23: toast");

    // 24. `private_info_open` (empty private start screen, lowest Escape priority)
    rt.state.open_private();
    rt.state.private_info_open = true;
    esc(&mut rt.state);
    assert!(!rt.state.private_info_open, "24: private_info_open");
}

// ---- Nested Escape sub-steps & IME preedit guards -----------------------------------------------

#[test]
fn escape_nested_substeps_and_ime_preedit_guards() {
    // 1. Command bar nested scope unwind: SearchQuery -> SearchPicker -> unscoped -> closed.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
        assert!(rt.state.enter_bar_scope());
        rt.state.enter_search_query_edit(lointain_core::scope::SearchTarget::Site("Google"));
        press(&mut rt, Key::Escape);
        assert_eq!(rt.state.bar.scope, Some(lointain_core::scope::BarScope::SearchPicker));
        press(&mut rt, Key::Escape);
        assert!(rt.state.bar.scope.is_none() && rt.state.bar.open);
        press(&mut rt, Key::Escape);
        assert!(!rt.state.bar.open);
    }

    // 2. `tab_menu` appearance picker & submenu unwind.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let sp = rt.state.b.active_space;
        rt.state.open_space_menu_at(sp, [10.0, 88.0, 200.0, 28.0], "space-name", true);
        rt.state.appearance.open = true;
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        assert!(!rt.state.appearance.open && rt.state.tab_menu.is_some());
        press(&mut rt, Key::Escape);
        assert!(rt.state.tab_menu.is_none());
    }
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        rt.state.open_tab_menu_at(tab, TabMenuSection::MoveToSpace, [10.0, 120.0, 200.0, 28.0], format!("tab-{}", tab.0), true);
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        assert_eq!(rt.state.tab_menu.as_ref().map(|m| m.section), Some(TabMenuSection::Root));
        press(&mut rt, Key::Escape);
        assert!(rt.state.tab_menu.is_none());
    }

    // 3. `page_menu` Zoom submenu unwinds to Root before sending `PageMenuCancel`.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        rt.update(|s, tx| {
            assert!(s.open_page_menu(page_menu_at(88, tab.0), tx));
            s.run_page_menu_action(lointain::page_menu::Action::OpenZoomSubmenu, tx);
        });
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        assert_eq!(rt.state.page_menu.as_ref().map(|m| &m.section), Some(&lointain::page_menu::Section::Root));
        assert!(!replay.borrow().sent.iter().any(|c| matches!(c, Command::PageMenuCancel { req: 88 })));
        press(&mut rt, Key::Escape);
        assert!(rt.state.page_menu.is_none());
        assert!(replay.borrow().sent.iter().any(|c| matches!(c, Command::PageMenuCancel { req: 88 })));
    }

    // 4. `site_info` `open_perm` & `Step::SiteData` unwinds before closing.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        rt.update(|s, tx| s.toggle_site_info(tx));
        rt.state.site_info.as_mut().unwrap().open_perm = Some(SitePermission::Camera);
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        assert!(rt.state.site_info.as_ref().unwrap().open_perm.is_none() && rt.state.site_info.is_some());
        rt.state.site_info.as_mut().unwrap().step = lointain::site_info::Step::SiteData;
        press(&mut rt, Key::Escape);
        assert_eq!(rt.state.site_info.as_ref().unwrap().step, lointain::site_info::Step::Overview);
        press(&mut rt, Key::Escape);
        assert!(rt.state.site_info.is_none());
    }

    // 5. IME preedit guards: `renaming`, `creating_space`, `bar`, `downloads_drawer`, `agent_pill`,
    //    and `folder_editor` (focused Rune `text_input` Enter/Escape + window-level `crate::on_key`).
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let sp = rt.state.b.active_space;
        rt.update(|s, tx| s.start_space_rename(sp, tx));
        rt.frame(1.0 / 60.0);
        rt.state.renaming.as_mut().unwrap().1.ime(&rune::Ime::Preedit("にほん".into(), None, vec![]));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        assert!(rt.state.renaming.is_some(), "IME preedit protects renaming");
        rt.state.renaming.as_mut().unwrap().1.cancel_composition();
        press(&mut rt, Key::Escape);
        assert!(rt.state.renaming.is_none());
    }
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        rt.update(|s, tx| s.start_new_space(tx));
        rt.frame(1.0 / 60.0);
        rt.state.creating_space.as_mut().unwrap().ime(&rune::Ime::Preedit("しんき".into(), None, vec![]));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        assert!(rt.state.creating_space.is_some(), "IME preedit protects creating_space");
        rt.state.creating_space.as_mut().unwrap().cancel_composition();
        press(&mut rt, Key::Escape);
        assert!(rt.state.creating_space.is_none());
    }
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
        rt.state.bar.query.ime(&rune::Ime::Preedit("かんじ".into(), None, vec![]));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        assert!(rt.state.bar.open, "IME preedit protects bar");
        rt.state.bar.query.cancel_composition();
        press(&mut rt, Key::Escape);
        assert!(!rt.state.bar.open);
    }
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        rt.update(|s, tx| s.open_downloads_drawer(tx));
        rt.frame(1.0 / 60.0);
        rt.click("downloads-search");
        rt.frame(1.0 / 60.0);
        rt.state.downloads_drawer.query.ime(&rune::Ime::Preedit("だうん".into(), None, vec![]));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        assert!(rt.state.downloads_drawer.open, "IME preedit protects downloads_drawer");
        rt.state.downloads_drawer.query.cancel_composition();
        press(&mut rt, Key::Escape);
        assert!(!rt.state.downloads_drawer.open);
    }
    {
        let mut rt = run_scene("agent-pill", STANDARD, |_| {});
        send_key(&mut rt, Key::Enter, Mods { alt: true, ..Mods::default() });
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        rt.ime(rune::Ime::Preedit("しつもん".into(), None, vec![]));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        assert!(lointain::agent_pill::card_open(&rt.state), "IME preedit protects agent_pill");
        rt.ime(rune::Ime::Preedit(String::new(), None, vec![]));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        assert!(!lointain::agent_pill::card_open(&rt.state));
    }
    // Focused field, one fresh editor per key. Rune swallows Return and Escape mid-composition before
    // the field's handler, so this pins the library. The name is valid and unused, so a Return that
    // got through would commit it (an empty name keeps the editor open either way).
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
        rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Composing");
        rt.state.folder_editor.as_mut().unwrap().input.focused = true;
        rt.frame(1.0 / 60.0);
        rt.state.folder_editor.as_mut().unwrap().input.ime(&rune::Ime::Preedit("ふぉるだ".into(), None, vec![]));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Enter);
        assert!(
            rt.state.folder_editor.is_some() && rt.state.b.current().folders.iter().all(|f| f.name != "Composing"),
            "focused Rune text_input Enter during IME preedit must not commit folder_editor"
        );
    }
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
        rt.frame(1.0 / 60.0);
        rt.state.folder_editor.as_mut().unwrap().input.ime(&rune::Ime::Preedit("ふぉるだ".into(), None, vec![]));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        assert!(rt.state.folder_editor.is_some(), "focused Rune text_input protects folder_editor preedit");
        // Window-level `crate::on_key`, where the field no longer has the keys.
        rt.state.folder_editor.as_mut().unwrap().input.ime(&rune::Ime::Preedit("ふぉるだ".into(), None, vec![]));
        let mut tx = Tx::default();
        assert!(
            !lointain::on_key(&mut rt.state, &KeyEvent { key: Key::Escape, mods: Mods::default() }, &mut tx),
            "window-level crate::on_key must return false while folder_editor holds IME preedit"
        );
        assert!(
            rt.state.folder_editor.is_some(),
            "window-level IME preedit guard protects folder_editor from premature Escape dismissal"
        );
        // Must also NOT fall through to lower Escape layers (such as toast) while preedit is active.
        rt.state.notify_success("Below composing folder_editor");
        assert!(
            !lointain::on_key(&mut rt.state, &KeyEvent { key: Key::Escape, mods: Mods::default() }, &mut tx),
            "IME preedit in folder_editor must not fall through to toast"
        );
        assert!(rt.state.folder_editor.is_some() && rt.state.visible_toast().is_some());
        rt.state.folder_editor.as_mut().unwrap().input.cancel_composition();
        assert!(lointain::on_key(&mut rt.state, &KeyEvent { key: Key::Escape, mods: Mods::default() }, &mut tx));
        assert!(rt.state.folder_editor.is_none(), "Escape cancels folder_editor once IME composition ends");
        assert!(rt.state.visible_toast().is_some(), "cancelling folder_editor consumes Escape without touching toast");
    }
}

// ---- Dismissal vs cancellation cleanup & queued_moves -------------------------------------------

#[test]
fn dismissal_vs_cancellation_cleanup_and_queued_moves() {
    // 1. `cancel_confirm` immediately drains `queued_moves`; `dismiss_confirm_quiet` defers to poll.
    {
        let (s, r, _g) = replay_state();
        let mut rt = runtime_for(s, STANDARD);
        let sp2 = rt.state.b.spaces[1].id;
        let sp2_name = rt.state.b.space(sp2).unwrap().name.clone();
        rt.state.open_tab("https://busy.example/");
        let tab_a = rt.state.b.current().active.unwrap();
        rt.state.open_tab("https://queued.example/");
        let tab_b = rt.state.b.current().active.unwrap();
        rt.frame(1.0 / 60.0);

        rt.state.confirm = Some(lointain::confirm::SpaceConfirm::MoveBusy {
            op: lointain::jars::MoveOp::Menu(tab_a, sp2),
            title: "Busy".into(),
            why: "typing".into(),
            dst: sp2_name.clone(),
            others: 0,
        });
        rt.state.queued_moves.push_back(lointain::jars::MoveOp::Menu(tab_b, sp2));

        let mut tx = Tx::default();
        assert!(rt.state.cancel_confirm(&mut tx));
        assert!(rt.state.queued_moves.is_empty(), "cancel_confirm drains queued_moves immediately");
        let req = rt
            .state
            .pending_move
            .as_ref()
            .expect("queued cross-jar tab_b move must arm pending_move")
            .req;
        r.borrow_mut().deliver(Event::Busy { tab: tab_b.0, req, busy: false });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.b.tab(tab_b).unwrap().space, sp2);

        rt.state.confirm = Some(lointain::confirm::SpaceConfirm::MoveBusy {
            op: lointain::jars::MoveOp::Menu(tab_a, sp2),
            title: "Busy".into(),
            why: "typing".into(),
            dst: sp2_name,
            others: 0,
        });
        rt.state.queued_moves.push_back(lointain::jars::MoveOp::Menu(tab_a, sp2));
        let sent_before = r.borrow().sent.len();
        rt.state.dismiss_confirm_quiet();
        assert_eq!(rt.state.queued_moves.len(), 1, "dismiss_confirm_quiet defers drain to poll");
        assert!(!r.borrow().sent[sent_before..].iter().any(|c| matches!(c, Command::FocusPage(_) | Command::FocusUi)));
    }

    // 2. `cancel_confirm` on `DeleteShelved { return_filter: Some(...) }` restores shelf bar + filter.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let sp2 = rt.state.b.spaces[1].id;
        rt.state.archive_space(sp2);
        let item = lointain_core::shelf::ShelfId::Space(rt.state.b.archived[0].id);
        let mut tx = Tx::default();
        assert!(rt.state.open_delete_shelved_popup(item, Some("wor".into()), None, &mut tx));
        assert!(rt.state.cancel_confirm(&mut tx));
        assert!(rt.state.bar.open && rt.state.bar.query.text == "wor");
    }

    // 3. `page_menu`: CEF `Event::PageContextMenuDismiss` clears menu WITHOUT echoing `PageMenuCancel`.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        let mut tx = Tx::default();
        assert!(rt.state.open_page_menu(page_menu_at(91, tab.0), &mut tx));
        assert!(rt.state.on_page_menu_dismissed(91, &mut tx));
        assert!(rt.state.page_menu.is_none());
        assert!(!replay.borrow().sent.iter().any(|c| matches!(c, Command::PageMenuCancel { req: 91 })));
    }

    // 4. `link_preview`: `dismiss_link_preview` focuses source tab, `close_link_preview_quiet` does not.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        let mut tx = Tx::default();

        rt.state.open_link_preview(Some(tab), "https://example.org/a", false, &mut tx);
        let k1 = rt.state.link_preview.as_ref().unwrap().key;
        let sent_before = replay.borrow().sent.len();
        rt.state.close_link_preview_quiet();
        {
            let r = replay.borrow();
            assert!(r.sent[sent_before..].iter().any(|c| matches!(c, Command::CloseTab(k) if *k == k1)));
            assert!(!r.sent[sent_before..].iter().any(|c| matches!(c, Command::FocusPage(_) | Command::FocusUi)));
        }

        rt.state.open_link_preview(Some(tab), "https://example.org/b", false, &mut tx);
        let k2 = rt.state.link_preview.as_ref().unwrap().key;
        let sent_before = replay.borrow().sent.len();
        assert!(rt.state.dismiss_link_preview(&mut tx));
        {
            let r = replay.borrow();
            assert!(r.sent[sent_before..].iter().any(|c| matches!(c, Command::CloseTab(k) if *k == k2)));
            assert!(r.sent[sent_before..].iter().any(|c| matches!(c, Command::FocusPage(t) if *t == tab.0)));
        }
    }

    // 5. `zoom_popover`: `revealed_peek` auto-hides peek on close and syncs `Host::ZoomPopoverOpen`.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| {
            s.engine = engine;
            s.sidebar = false;
            s.sidebar_shown = 0.0;
        }, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        rt.update(|s, tx| s.open_zoom_popover(tab, false, tx));
        assert!(rt.state.zoom_popover.as_ref().unwrap().revealed_peek && rt.state.peek.is_visible());
        assert!(replay.borrow().host.iter().any(|h| matches!(h, Host::ZoomPopoverOpen(true))));
        assert!(rt.state.close_zoom_popover());
        assert!(!rt.state.peek.is_visible());
        assert_eq!(
            replay.borrow().host.iter().rev().find_map(|h| match h { Host::ZoomPopoverOpen(v) => Some(*v), _ => None }),
            Some(false)
        );
    }

    // 6. `bar` mode transitions + `find::poll` clearing highlights on original `find.tab` on tab switch.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        let other = rt.state.b.current().tabs.iter().copied().find(|&t| t != tab).unwrap();
        for next_mode in [BarMode::NewTab, BarMode::Edit, BarMode::SplitWith, BarMode::NewSplit] {
            let mut tx = Tx::default();
            lointain::find::open(&mut rt.state, &mut tx);
            rt.state.bar.query = rune::TextEdit::new("term");
            rt.frame(1.0 / 60.0);
            let before = replay.borrow().sent.len();
            rt.state.open_bar(next_mode, &mut tx);
            assert!(rt.state.bar.open && rt.state.bar.mode == next_mode);
            assert!(replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::StopFinding(t) if *t == tab.0)));
        }
        let mut tx = Tx::default();
        lointain::find::open(&mut rt.state, &mut tx);
        rt.state.bar.query = rune::TextEdit::new("switch-needle");
        rt.frame(1.0 / 60.0);
        let before = replay.borrow().sent.len();
        rt.state.select(other);
        rt.frame(1.0 / 60.0);
        assert!(replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::StopFinding(t) if *t == tab.0)));
    }

    // 7. `pending_move` 2s timeout opens `MoveBusy` ("not answering") and `poll_pending_move`
    //    waits while `site_info` OR `link_preview` is open before draining `queued_moves`.
    {
        let (mut s, _r, _g) = replay_state();
        let sp2 = s.b.spaces[1].id;
        s.open_tab("https://slow.example/");
        let slow_tab = s.b.current().active.unwrap();
        s.open_tab("https://other.example/");
        let other_tab = s.b.current().active.unwrap();
        let mut rt = runtime_for(s, STANDARD);

        rt.state.move_tab_to_space_by_id(slow_tab, sp2);
        assert!(rt.state.pending_move.is_some());
        rt.frame(0.05);
        rt.frame(2.1);
        assert!(rt.state.pending_move.is_none());
        assert!(matches!(&rt.state.confirm, Some(lointain::confirm::SpaceConfirm::MoveBusy { why, .. }) if why == "not answering"));

        // Blocked by `site_info`, then blocked by `link_preview`, then drains once both close.
        rt.state.dismiss_confirm_quiet();
        rt.state.queued_moves.push_back(lointain::jars::MoveOp::Menu(other_tab, sp2));
        rt.update(|s, tx| s.toggle_site_info(tx));
        rt.frame(0.05);
        assert_eq!(rt.state.queued_moves.len(), 1, "poll_pending_move waits while site_info is open");
        rt.update(|s, tx| s.open_link_preview(Some(other_tab), "https://example.org/lp", false, tx));
        assert!(rt.state.site_info.is_none() && rt.state.link_preview.is_some());
        rt.frame(0.05);
        assert_eq!(rt.state.queued_moves.len(), 1, "poll_pending_move waits while link_preview is open");
        rt.state.close_link_preview_quiet();
        rt.frame(0.05);
        assert!(rt.state.queued_moves.is_empty(), "poll_pending_move drains once link_preview closes");
    }
}

// ---- Focus restoration vs quiet teardown (one focused test per surface) -------------------------

fn focused_key(rt: &rune::Runtime<State>) -> Option<String> {
    rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key)
}

fn focus_runtime() -> rune::Runtime<State> {
    main_runtime(|s| {
        let active = s.b.current().active.unwrap();
        if let Some(t) = s.b.tab_mut(active) {
            t.loading = false;
        }
        s.pages.set_secure(active, true);
        s.pages.set_nav(active, lointain::state::Nav { back: true, ..s.pages.nav(active).unwrap_or_default() });
        s.seed_zoom(125, true, true, false);
    }, STANDARD)
}

#[test]
fn focus_restore_field_applied_by_poll() {
    // In production, `bar_window` sets `s.restore_focus` on its own `Tx`; the main window's
    // `poll` (`crates/app/src/lib.rs:653`) is what actually applies `tx.focus(key, ring)`.
    let mut rt = main_runtime(|_| {}, STANDARD);
    rt.update(|_, tx| tx.blur());
    rt.frame(1.0 / 60.0);
    assert!(focused_key(&rt).is_none());

    rt.state.restore_focus = Some(("space-name".into(), true));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.restore_focus.is_none(), "poll consumes restore_focus");
    assert_eq!(focused_key(&rt).as_deref(), Some("space-name"), "poll focuses restore_focus key on main window");
}

#[test]
fn focus_returns_after_escape_confirm() {
    let (engine, replay) = Replay::shared(vec![]);
    let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
    let sp = rt.state.b.active_space;
    let tab = rt.state.b.current().active.unwrap();
    let esc = KeyEvent { key: Key::Escape, mods: Mods::default() };

    // Escape through `bar::on_key` (production confirm window handler) sets `restore_focus`,
    // and the next frame's poll actually focuses `"space-name"`.
    rt.update(|s, tx| {
        tx.blur();
        assert!(s.open_archive_space_popup(sp, Some("space-name".into()), tx));
    });
    rt.frame(1.0 / 60.0);
    rt.update(|s, tx| assert!(lointain::bar::on_key(s, &esc, tx)));
    assert!(rt.state.confirm.is_none());
    assert_eq!(rt.state.restore_focus, Some(("space-name".into(), false)));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.restore_focus.is_none(), "poll consumes restore_focus on the next frame");
    assert_eq!(focused_key(&rt).as_deref(), Some("space-name"), "poll applies restore_focus to space-name");

    // Confirm with `return_focus: None` sends `Command::FocusPage(active_tab)` on Escape.
    let before = replay.borrow().sent.len();
    rt.update(|s, tx| assert!(s.open_archive_space_popup(sp, None, tx)));
    rt.frame(1.0 / 60.0);
    rt.update(|s, tx| assert!(lointain::bar::on_key(s, &esc, tx)));
    assert!(rt.state.confirm.is_none() && rt.state.restore_focus.is_none());
    assert!(replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::FocusPage(t) if *t == tab.0)));
}

#[test]
fn focus_returns_after_escape_tab_menu() {
    let mut rt = main_runtime(|_| {}, STANDARD);
    let tab = rt.state.b.current().active.unwrap();
    let key = format!("tab-{}", tab.0);
    let esc = KeyEvent { key: Key::Escape, mods: Mods::default() };

    // Escape through `bar::on_key` (production tab_menu window handler) sets `restore_focus` with
    // the keyboard ring flag and focuses `key` on the next frame.
    rt.update(|s, tx| {
        tx.blur();
        s.open_tab_menu_at(tab, TabMenuSection::Root, [10.0, 120.0, 200.0, 28.0], key.clone(), true);
    });
    rt.frame(1.0 / 60.0);
    rt.update(|s, tx| assert!(lointain::bar::on_key(s, &esc, tx)));
    assert!(rt.state.tab_menu.is_none());
    assert_eq!(rt.state.restore_focus, Some((key.clone(), true)));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.restore_focus.is_none());
    assert_eq!(focused_key(&rt).as_deref(), Some(key.as_str()), "poll applies tab_menu restore_focus");

    // Pointer-opened tab_menu: Escape via keyboard sets keyboard ring (`true`) on restore;
    // direct pointer `close_tab_menu(_, true)` preserves `false`.
    rt.update(|s, tx| {
        tx.blur();
        s.open_tab_menu_at(tab, TabMenuSection::Root, [10.0, 120.0, 200.0, 28.0], key.clone(), false);
    });
    rt.frame(1.0 / 60.0);
    rt.update(|s, tx| assert!(lointain::bar::on_key(s, &esc, tx)));
    assert_eq!(rt.state.restore_focus, Some((key.clone(), true)));
    rt.frame(1.0 / 60.0);
    assert_eq!(focused_key(&rt).as_deref(), Some(key.as_str()));

    let mut tx = Tx::default();
    rt.state.open_tab_menu_at(tab, TabMenuSection::Root, [10.0, 120.0, 200.0, 28.0], key.clone(), false);
    rt.state.close_tab_menu(&mut tx, true);
    assert_eq!(rt.state.restore_focus, Some((key.clone(), false)));
    rt.state.restore_focus = None;

    // Quiet teardown (`close_tab_menu(_, false)` and `dismiss_tab_menu_quiet`) does NOT restore focus.
    rt.state.open_tab_menu_at(tab, TabMenuSection::Root, [10.0, 120.0, 200.0, 28.0], key.clone(), true);
    rt.state.close_tab_menu(&mut tx, false);
    assert!(rt.state.restore_focus.is_none());

    rt.state.open_tab_menu_at(tab, TabMenuSection::Root, [10.0, 120.0, 200.0, 28.0], key, true);
    rt.state.dismiss_tab_menu_quiet();
    assert!(rt.state.tab_menu.is_none() && rt.state.restore_focus.is_none());
}

#[test]
fn focus_returns_after_escape_link_preview_overlay() {
    // Production `preview_window` uses `lointain::link_preview::on_overlay_key` (`lib.rs:1861`).
    let (engine, replay) = Replay::shared(vec![]);
    let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
    let tab = rt.state.b.current().active.unwrap();
    rt.update(|s, tx| s.open_link_preview(Some(tab), "https://example.org/overlay-esc", false, tx));
    let preview_key = rt.state.link_preview.as_ref().expect("link_preview open").key;
    let before = replay.borrow().sent.len();
    let esc = KeyEvent { key: Key::Escape, mods: Mods::default() };
    rt.update(|s, tx| assert!(lointain::link_preview::on_overlay_key(s, &esc, tx)));
    assert!(rt.state.link_preview.is_none(), "on_overlay_key Escape must close link_preview");
    let r = replay.borrow();
    assert!(
        r.sent[before..].iter().any(|c| matches!(c, Command::CloseTab(k) if *k == preview_key)),
        "on_overlay_key Escape must close ephemeral preview tab"
    );
    assert!(
        r.sent[before..].iter().any(|c| matches!(c, Command::FocusPage(t) if *t == tab.0)),
        "on_overlay_key Escape must return focus to source tab"
    );
}

#[test]
fn inline_rename_half_typed_text_commit_vs_discard() {
    // Verifies B2's consistent inline-editor policy when a person types a valid name ("Zed") and
    // triggers another surface: every surface transition commits valid non-empty edits cleanly
    // (cancelling quietly if empty) before opening the next surface.
    let setup = || {
        let (engine, replay) = Replay::shared(vec![]);
        let mut s = State::demo();
        s.bar_inline = true;
        s.engine = engine;
        let sp = s.b.active_space;
        let fid = s.b.create_folder(sp, "Work", Section::Regular, &[]).unwrap();
        let active = s.b.current().active.unwrap();
        if let Some(t) = s.b.tab_mut(active) {
            t.loading = false;
        }
        s.pages.set_secure(active, true);
        let mut rt = runtime_for(s, STANDARD);
        rt.update(|s, tx| s.start_space_rename(sp, tx));
        rt.frame(1.0 / 60.0);
        if let Some((_, edit)) = &mut rt.state.renaming {
            *edit = rune::TextEdit::new("Zed");
        }
        (rt, replay, sp, active, fid)
    };

    // Clicking `site-info-button` commits "Zed".
    {
        let (mut rt, _replay, sp, _active, _fid) = setup();
        let r = rect_of(&rt, "site-info-button").expect("site-info-button");
        click_point(&mut rt, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        assert!(rt.state.renaming.is_none());
        assert_eq!(rt.state.b.space(sp).unwrap().name, "Zed", "clicking site-info commits half-typed Space name");
    }

    // Clicking `new-space-button` commits "Zed".
    {
        let (mut rt, _replay, sp, _active, _fid) = setup();
        let r = rect_of(&rt, "new-space-button").expect("new-space-button");
        click_point(&mut rt, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        assert!(rt.state.renaming.is_none());
        assert_eq!(rt.state.b.space(sp).unwrap().name, "Zed", "clicking new-space commits half-typed Space name");
    }

    // Right-clicking a tab row commits "Zed" before opening `tab_menu`.
    {
        let (mut rt, _replay, sp, active, _fid) = setup();
        right_click_key(&mut rt, &format!("tab-{}", active.0));
        assert!(rt.state.renaming.is_none() && rt.state.tab_menu.is_some());
        assert_eq!(rt.state.b.space(sp).unwrap().name, "Zed", "right-clicking tab commits half-typed rename");
    }

    // Page `Event::Shortcut("bar.open")` commits "Zed" before opening `bar`.
    {
        let (mut rt, replay, sp, _active, _fid) = setup();
        replay.borrow_mut().deliver(Event::Shortcut("bar.open".into()));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.renaming.is_none() && rt.state.bar.open);
        assert_eq!(rt.state.b.space(sp).unwrap().name, "Zed", "page bar.open shortcut commits half-typed rename");
    }

    // Empty inline rename cancels quietly without changing Space name.
    {
        let (mut rt, replay, sp, _active, _fid) = setup();
        let orig = rt.state.b.space(sp).unwrap().name.clone();
        if let Some((_, edit)) = &mut rt.state.renaming {
            *edit = rune::TextEdit::new("   ");
        }
        replay.borrow_mut().deliver(Event::Shortcut("bar.open".into()));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.renaming.is_none() && rt.state.bar.open);
        assert_eq!(rt.state.b.space(sp).unwrap().name, orig, "empty inline rename cancels quietly");
    }
}

#[test]
fn folder_editor_quiet_commit_duplicate_and_bulk_undo() {
    let setup = || {
        let (engine, replay) = Replay::shared(vec![]);
        let mut s = State::demo();
        s.bar_inline = true;
        s.engine = engine;
        let sp = s.b.active_space;
        let fid = s.b.create_folder(sp, "Work", Section::Regular, &[]).unwrap();
        let active = s.b.current().active.unwrap();
        let rt = runtime_for(s, STANDARD);
        (rt, replay, sp, active, fid)
    };

    // Non-empty folder rename commits before opening bar; empty new-folder cancels quietly.
    {
        let (mut rt, _replay, sp, _active, fid) = setup();
        let mut tx = Tx::default();
        rt.state.start_folder_editor(Some(fid), Section::Regular, vec![], &mut tx);
        rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Projects");
        rt.state.open_bar(BarMode::NewTab, &mut tx);
        assert!(rt.state.folder_editor.is_none() && rt.state.bar.open);
        assert_eq!(rt.state.b.space(sp).unwrap().folder(fid).unwrap().name, "Projects");

        let count_before = rt.state.b.space(sp).unwrap().folders.len();
        rt.state.start_folder_editor(None, Section::Regular, vec![], &mut tx);
        rt.state.open_bar(BarMode::NewTab, &mut tx);
        assert!(rt.state.folder_editor.is_none() && rt.state.bar.open);
        assert_eq!(rt.state.b.space(sp).unwrap().folders.len(), count_before, "empty new-folder editor cancels quietly");
    }

    // Duplicate folder name on same-Space Bar open keeps editor + typed draft + inline error open
    // (never losing the draft or selected tabs); on SpaceSwitch or competing sidebar editor, closes
    // cleanly and posts an accurate rename vs new-folder notice.
    {
        let (mut rt, _replay, sp, _active, fid) = setup();
        let sp2 = rt.state.b.spaces[1].id;
        let fid2 = rt.state.b.create_folder(sp, "Trains", Section::Regular, &[]).unwrap();
        let mut tx = Tx::default();
        let count_before = rt.state.b.space(sp).unwrap().folders.len();

        // Same-Space `open_bar` while renaming "Trains" -> duplicate "Work": editor + draft stay.
        rt.state.start_folder_editor(Some(fid2), Section::Regular, vec![], &mut tx);
        rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Work");
        rt.state.open_bar(BarMode::NewTab, &mut tx);
        assert!(rt.state.bar.open);
        let ed = rt.state.folder_editor.as_ref().expect("duplicate draft stays open behind Bar");
        assert_eq!(ed.input.text, "Work");
        assert!(ed.error.is_some(), "duplicate draft surfaces inline error");
        assert_eq!(rt.state.b.space(sp).unwrap().folders.len(), count_before);
        assert_eq!(rt.state.b.space(sp).unwrap().folder(fid2).unwrap().name, "Trains");
        rt.state.close_bar(&mut tx);

        // Switching Space with duplicate rename closes editor (no cross-Space leak) and notifies
        // "Name not changed — “Work” already exists".
        rt.state.switch_space(sp2);
        assert!(rt.state.folder_editor.is_none());
        let notice = rt.state.visible_toast().expect("duplicate rename on SpaceSwitch must notify");
        assert!(
            notice.message.contains("Name not changed") && notice.message.contains("Work"),
            "got: {}",
            notice.message
        );

        // Competing sidebar editor (new folder duplicate "Work" -> Space rename) closes editor and
        // notifies "Folder not saved — “Work” already exists".
        rt.state.switch_space(sp);
        rt.state.start_folder_editor(None, Section::Regular, vec![], &mut tx);
        rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Work");
        rt.state.start_space_rename(sp, &mut tx);
        assert!(rt.state.folder_editor.is_none() && rt.state.renaming.is_some());
        let notice2 = rt.state.visible_toast().expect("duplicate new folder must notify");
        assert!(
            notice2.message.contains("Folder not saved") && notice2.message.contains("Work"),
            "got: {}",
            notice2.message
        );
        let _ = fid;
    }

    // Quiet folder commit with `initial_tabs` preserves targeted `BulkCreateFolder` Undo.
    {
        let (mut rt, _replay, _sp, active, _fid) = setup();
        let mut tx = Tx::default();
        rt.state.start_folder_editor(None, Section::Regular, vec![active], &mut tx);
        rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Grouped");
        rt.state.open_bar(BarMode::NewTab, &mut tx);
        assert!(rt.state.folder_editor.is_none() && rt.state.bar.open);
        assert!(
            matches!(rt.state.undo.as_ref().map(|u| &u.kind), Some(lointain::drag::UndoKind::BulkCreateFolder { .. })),
            "quiet folder commit with initial_tabs must preserve BulkCreateFolder targeted undo"
        );
    }
}

#[test]
fn creating_space_typed_draft_cancels_cleanly_on_replacement() {
    // Typed "Draft" in `creating_space` cancels quietly on every replacement (zero phantom Spaces,
    // no active-space switch, and the requested surface opens cleanly on the original Space/tab).
    let new_space_draft = || {
        let (engine, replay) = Replay::shared(vec![]);
        let mut s = State::demo();
        s.bar_inline = true;
        s.engine = engine;
        let sp = s.b.active_space;
        let _fid = s.b.create_folder(sp, "Work", Section::Regular, &[]).unwrap();
        let active = s.b.current().active.unwrap();
        if let Some(t) = s.b.tab_mut(active) {
            t.loading = false;
        }
        s.pages.set_secure(active, true);
        s.seed_zoom(125, true, true, false);
        let mut rt = runtime_for(s, STANDARD);
        rt.update(|s, tx| s.start_new_space(tx));
        rt.state.creating_space = Some(rune::TextEdit::new("Draft"));
        rt.frame(1.0 / 60.0);
        let spaces_before = rt.state.b.spaces.len();
        (rt, replay, sp, active, spaces_before)
    };

    // 1. Site info opens on the original tab; zero phantom Spaces.
    {
        let (mut rt, _replay, sp, active, spaces_before) = new_space_draft();
        let r = rect_of(&rt, "site-info-button").expect("site-info-button");
        click_point(&mut rt, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        assert!(rt.state.creating_space.is_none() && rt.state.site_info.is_some());
        assert_eq!(rt.state.b.spaces.len(), spaces_before);
        assert_eq!(rt.state.b.active_space, sp);
        assert_eq!(rt.state.b.current().active, Some(active));
    }
    // 2. Right-click tab opens tab_menu on the original tab; zero phantom Spaces.
    {
        let (mut rt, _replay, sp, active, spaces_before) = new_space_draft();
        right_click_key(&mut rt, &format!("tab-{}", active.0));
        assert!(rt.state.creating_space.is_none() && rt.state.tab_menu.is_some());
        assert_eq!(rt.state.b.spaces.len(), spaces_before);
        assert_eq!(rt.state.b.active_space, sp);
    }
    // 3. Page ZoomMenu opens zoom_popover on the original tab; zero phantom Spaces.
    {
        let (mut rt, replay, sp, active, spaces_before) = new_space_draft();
        replay.borrow_mut().deliver(Event::ZoomMenu { tab: active.0 });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.creating_space.is_none() && rt.state.zoom_popover.is_some());
        assert_eq!(rt.state.b.spaces.len(), spaces_before);
        assert_eq!(rt.state.b.active_space, sp);
    }
    // 4. Folder editor carrying a chosen tab saves 1 folder in the original Space; zero phantom Spaces.
    {
        let (mut rt, _replay, sp, active, spaces_before) = new_space_draft();
        let folders_before = rt.state.b.space(sp).unwrap().folders.len();
        let mut tx = Tx::default();
        rt.state.start_folder_editor(None, Section::Regular, vec![active], &mut tx);
        assert!(rt.state.creating_space.is_none() && rt.state.folder_editor.is_some());
        rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Carried");
        assert!(rt.state.commit_folder_editor(&mut tx));
        assert_eq!(rt.state.b.spaces.len(), spaces_before);
        assert_eq!(rt.state.b.active_space, sp);
        assert_eq!(rt.state.b.space(sp).unwrap().folders.len(), folders_before + 1);
    }
    // 5. Command Bar Edit opens with the original tab's URL; zero phantom Spaces.
    {
        let (mut rt, _replay, sp, active, spaces_before) = new_space_draft();
        let expected_url = rt.state.b.tab(active).unwrap().url.clone();
        let mut tx = Tx::default();
        rt.state.open_bar(BarMode::Edit, &mut tx);
        assert!(rt.state.creating_space.is_none() && rt.state.bar.open);
        assert_eq!(rt.state.bar.query.text, expected_url);
        assert_eq!(rt.state.b.spaces.len(), spaces_before);
        assert_eq!(rt.state.b.active_space, sp);
    }
}

#[test]
fn app_quit_and_non_surface_page_shortcuts_work_under_modals_while_surface_opens_refuse() {
    // 1. `Event::Shortcut("app.quit")` (⌘Q and process-end `ask_quit`) MUST succeed under every
    //    page-covering modal: Bar, Find, Confirm, Switcher, TabMenu, PageMenu (6/6).
    for label in ["bar", "find", "confirm", "switcher", "tab_menu", "page_menu"] {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let active = rt.state.b.current().active.unwrap();
        let sp = rt.state.b.active_space;
        let mut tx = Tx::default();
        match label {
            "bar" => rt.state.open_bar(BarMode::NewTab, &mut tx),
            "find" => lointain::find::open(&mut rt.state, &mut tx),
            "confirm" => assert!(rt.state.open_archive_space_popup(sp, None, &mut tx)),
            "switcher" => {
                lointain::switcher::step(&mut rt.state, false, &mut tx);
                rt.frame(0.0);
                rt.frame(0.25);
            }
            "tab_menu" => rt.state.press_space_name("space-name", Some([10.0, 88.0, 200.0, 28.0]), &mut tx),
            "page_menu" => assert!(rt.state.open_page_menu(page_menu_at(88, active.0), &mut tx)),
            _ => unreachable!(),
        }
        assert!(rt.state.has_page_covering_modal(), "{label} should be active before app.quit");
        replay.borrow_mut().deliver(Event::Shortcut("app.quit".into()));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.quitting, "Event::Shortcut(\"app.quit\") must quit while {label} is open");
    }

    // 2. With Find open, non-surface page shortcuts (`tab.next`, `page.reload`, `page.zoom_in`,
    //    `tab.close`) still run, while page-sent surface opens (`bar.edit`, `folder.new_regular`,
    //    `sidebar.focus`, `space.rename`, `space.let_go`) are refused by `prepare_open`.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let first = rt.state.b.current().active.unwrap();
        rt.update(|s, tx| lointain::find::open(s, tx));
        assert!(rt.state.bar.open && rt.state.bar.mode == BarMode::Find);

        // Refused surface-opening page shortcuts leave Find open and open nothing else.
        for cmd in ["bar.edit", "folder.new_regular", "sidebar.focus", "space.rename", "space.let_go"] {
            replay.borrow_mut().deliver(Event::Shortcut(cmd.into()));
            rt.frame(1.0 / 60.0);
            assert!(
                rt.state.bar.open && rt.state.bar.mode == BarMode::Find
                    && rt.state.folder_editor.is_none()
                    && !rt.state.sidebar_keys.is_on()
                    && rt.state.renaming.is_none()
                    && rt.state.confirm.is_none(),
                "late Chromium shortcut {cmd} must be refused while Find is open"
            );
        }

        // Non-surface page commands execute cleanly while Find is open.
        replay.borrow_mut().deliver(Event::Shortcut("page.reload".into()));
        rt.frame(1.0 / 60.0);
        assert!(replay.borrow().sent.iter().any(|c| matches!(c, Command::Reload(t) if *t == first.0)), "page.reload works under Find");

        replay.borrow_mut().deliver(Event::Shortcut("page.zoom_in".into()));
        rt.frame(1.0 / 60.0);
        assert!(replay.borrow().sent.iter().any(|c| matches!(c, Command::Zoom { tab, dir: 1 } if *tab == first.0)), "page.zoom_in steps zoom under Find");
        assert!(rt.state.zoom_popover.is_none(), "zoom_popover stays closed while Find is open");

        replay.borrow_mut().deliver(Event::Shortcut("tab.next".into()));
        rt.frame(1.0 / 60.0);
        assert_ne!(rt.state.b.current().active, Some(first), "tab.next advances tab under Find");

        let tabs_before = rt.state.b.current().ordered().count();
        replay.borrow_mut().deliver(Event::Shortcut("tab.close".into()));
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.b.current().ordered().count(), tabs_before - 1, "tab.close closes tab under Find");
    }
}

#[test]
fn hovering_back_arrow_while_typing_in_inline_editors_keeps_editor_and_full_name() {
    let setup = || {
        let (engine, replay) = Replay::shared(vec![]);
        let mut s = State::demo();
        s.bar_inline = true;
        s.engine = engine;
        let sp = s.b.active_space;
        let active = s.b.current().active.unwrap();
        s.pages.set_nav(active, lointain::state::Nav { back: true, ..s.pages.nav(active).unwrap_or_default() });
        let rt = runtime_for(s, STANDARD);
        (rt, replay, sp, active)
    };

    // 1. New Space: type "Dra", rest pointer on Back >350ms, type "ft", press Enter -> creates "Draft".
    {
        let (mut rt, _replay, _sp, active) = setup();
        let spaces_before = rt.state.b.spaces.len();
        rt.update(|s, tx| s.start_new_space(tx));
        rt.frame(1.0 / 60.0);
        type_text(&mut rt, "Dra");
        let back = rect_of(&rt, "nav-back").expect("nav-back");
        rt.pointer_move(back[0] + back[2] * 0.5, back[1] + back[3] * 0.5);
        rt.frame(1.0 / 60.0);
        rt.frame(0.45);
        assert!(rt.state.creating_space.is_some(), "hovering Back must not close creating_space");
        assert!(!rt.state.nav_history.is_open() && rt.state.nav_history.pending_open.is_none());
        type_text(&mut rt, "ft");
        press(&mut rt, Key::Enter);
        assert!(rt.state.creating_space.is_none());
        assert_eq!(rt.state.b.spaces.len(), spaces_before + 1);
        assert_eq!(rt.state.b.current().name, "Draft");
        assert_ne!(rt.state.b.current().active, Some(active));
    }

    // 2. New Folder: type "Recip", rest pointer on Back >350ms, type "es", press Enter -> saves "Recipes".
    {
        let (mut rt, _replay, sp, _active) = setup();
        rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
        rt.frame(1.0 / 60.0);
        type_text(&mut rt, "Recip");
        let back = rect_of(&rt, "nav-back").expect("nav-back");
        rt.pointer_move(back[0] + back[2] * 0.5, back[1] + back[3] * 0.5);
        rt.frame(1.0 / 60.0);
        rt.frame(0.45);
        assert!(rt.state.folder_editor.is_some(), "hovering Back must not close folder_editor");
        assert!(!rt.state.nav_history.is_open() && rt.state.nav_history.pending_open.is_none());
        type_text(&mut rt, "es");
        press(&mut rt, Key::Enter);
        assert!(rt.state.folder_editor.is_none());
        assert!(rt.state.b.space(sp).unwrap().folders.iter().any(|f| f.name == "Recipes"));
    }

    // 3. Space Rename: type "PersonalX", rest pointer on Back >350ms, type "Y", press Enter -> saves "PersonalXY".
    {
        let (mut rt, _replay, sp, _active) = setup();
        rt.update(|s, tx| s.start_space_rename(sp, tx));
        rt.frame(1.0 / 60.0);
        type_text(&mut rt, "PersonalX");
        let back = rect_of(&rt, "nav-back").expect("nav-back");
        rt.pointer_move(back[0] + back[2] * 0.5, back[1] + back[3] * 0.5);
        rt.frame(1.0 / 60.0);
        rt.frame(0.45);
        assert!(rt.state.renaming.is_some(), "hovering Back must not close renaming");
        assert!(!rt.state.nav_history.is_open() && rt.state.nav_history.pending_open.is_none());
        type_text(&mut rt, "Y");
        press(&mut rt, Key::Enter);
        assert!(rt.state.renaming.is_none());
        assert_eq!(rt.state.b.space(sp).unwrap().name, "PersonalXY");
    }
}

#[test]
fn clicking_tab_commits_typed_folder_and_new_space_shortcut_obeys_space_switch_boundary() {
    // 1. Clicking another tab while typing a folder name commits the folder (never lost silently),
    //    and cancels a typed New Space draft cleanly with zero phantom Spaces.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let sp = rt.state.b.active_space;
        let active = rt.state.b.current().active.unwrap();
        let other = rt.state.b.current().tabs.iter().copied().find(|&t| t != active).unwrap();

        rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
        rt.frame(1.0 / 60.0);
        type_text(&mut rt, "Recip");
        let other_rect = rect_of(&rt, &format!("tab-{}", other.0)).expect("other tab rect");
        click_point(&mut rt, other_rect[0] + other_rect[2] * 0.5, other_rect[1] + other_rect[3] * 0.5);
        assert!(rt.state.folder_editor.is_none());
        assert_eq!(rt.state.b.current().active, Some(other));
        assert!(
            rt.state.b.space(sp).unwrap().folders.iter().any(|f| f.name == "Recip"),
            "clicking another tab must save valid typed folder name"
        );

        let spaces_before = rt.state.b.spaces.len();
        rt.update(|s, tx| s.start_new_space(tx));
        rt.frame(1.0 / 60.0);
        type_text(&mut rt, "Draft");
        let active_rect = rect_of(&rt, &format!("tab-{}", active.0)).expect("active tab rect");
        click_point(&mut rt, active_rect[0] + active_rect[2] * 0.5, active_rect[1] + active_rect[3] * 0.5);
        assert!(rt.state.creating_space.is_none());
        assert_eq!(rt.state.b.spaces.len(), spaces_before, "clicking tab cancels creating_space with zero phantom Spaces");
        assert_eq!(rt.state.b.current().active, Some(active));
    }

    // 2. `⌘N` (`Action::NewSpace`) obeys `Boundary::SpaceSwitch`: closes Confirm, and Find stays as the bar does.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let sp = rt.state.b.active_space;
        let spaces_before = rt.state.b.spaces.len();
        rt.update(|s, tx| {
            assert!(s.open_archive_space_popup(sp, None, tx));
        });
        assert!(rt.state.confirm.is_some());
        rt.update(|s, tx| s.run(lointain_core::commands::Action::NewSpace, tx));
        assert!(rt.state.confirm.is_none(), "NewSpace must dismiss open Confirm via Boundary::SpaceSwitch");
        assert_eq!(rt.state.b.spaces.len(), spaces_before + 1);
        assert_ne!(rt.state.b.active_space, sp);

        // Find stays open, and lets the page it searched go (StopFinding).
        rt.state.switch_space(sp);
        let tab = rt.state.b.current().active.unwrap();
        rt.update(|s, tx| lointain::find::open(s, tx));
        type_text(&mut rt, "abc");
        rt.frame(1.0 / 60.0);
        assert!(rt.state.bar.open && rt.state.bar.mode == BarMode::Find);
        // Straight into a Space with a page: the same words are searched there at once.
        let work = rt.state.b.spaces.iter().find(|s| s.id != sp && s.active.is_some()).map(|s| s.id).unwrap();
        let from = replay.borrow().sent.len();
        rt.state.switch_space(work);
        rt.frame(1.0 / 60.0);
        let there = rt.state.b.current().active.unwrap();
        assert!(rt.state.bar.open && rt.state.bar.mode == BarMode::Find, "Find stays open when the Space changes");
        assert!(
            replay.borrow().sent[from..].iter().any(|c| matches!(c, Command::Find { tab: t, text, .. } if *t == there.0 && text == "abc")),
            "Find must search the page of the Space it is now over"
        );
        rt.state.switch_space(sp);
        rt.frame(1.0 / 60.0);

        rt.update(|s, tx| s.run(lointain_core::commands::Action::NewSpace, tx));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.bar.open && rt.state.bar.mode == BarMode::Find, "Find stays open in the new Space");
        assert_eq!(rt.state.find.tab, None, "with no page there to search");
        assert!(
            replay.borrow().sent.iter().any(|c| matches!(c, Command::StopFinding(t) if *t == tab.0)),
            "the page left behind must not keep its highlights"
        );
    }
}

#[test]
fn focus_returns_after_escape_sidebar_keys() {
    let (engine, replay) = Replay::shared(vec![]);
    let mut rt = main_runtime(|s| {
        s.engine = engine;
        s.sidebar = false;
        s.sidebar_shown = 0.0;
    }, STANDARD);
    let tab = rt.state.b.current().active.unwrap();
    let mut tx = Tx::default();

    sidebar_keys::toggle(&mut rt.state, &mut tx);
    assert!(rt.state.sidebar_keys.is_on() && rt.state.sidebar);
    let before = replay.borrow().sent.len();
    sidebar_keys::leave(&mut rt.state, &mut tx);
    assert!(!rt.state.sidebar_keys.is_on() && !rt.state.sidebar);
    assert!(replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::FocusPage(t) if *t == tab.0)));

    sidebar_keys::toggle(&mut rt.state, &mut tx);
    rt.state.downloads_drawer.open = true;
    let before = replay.borrow().sent.len();
    sidebar_keys::end(&mut rt.state);
    assert!(!rt.state.sidebar_keys.is_on() && rt.state.sidebar);
    assert!(!replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::FocusPage(_))));

    // `Back::Ui("settings-search")` round-trip via real `⌥⌘S` + Escape.
    let mut rt = main_runtime(|_| {}, STANDARD);
    rt.update(|s, tx| {
        s.open_settings();
        tx.instant();
    });
    rt.frame(1.0 / 60.0);
    rt.click("settings-search");
    rt.frame(1.0 / 60.0);
    assert_eq!(focused_key(&rt).as_deref(), Some("settings-search"));
    send_key(&mut rt, Key::Command('s'), Mods { cmd: true, alt: true, ..Mods::default() });
    assert!(rt.state.sidebar_keys.is_on());
    press(&mut rt, Key::Escape);
    assert!(!rt.state.sidebar_keys.is_on());
    assert_eq!(focused_key(&rt).as_deref(), Some("settings-search"));
}

#[test]
fn focus_returns_after_escape_bar() {
    let (engine, replay) = Replay::shared(vec![]);
    let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
    let tab = rt.state.b.current().active.unwrap();
    let mut tx = Tx::default();

    rt.state.open_bar(BarMode::NewTab, &mut tx);
    let before = replay.borrow().sent.len();
    rt.state.close_bar(&mut tx);
    assert!(replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::FocusPage(t) if *t == tab.0)));

    rt.state.open_bar(BarMode::NewTab, &mut tx);
    rt.state.enter_command_scope(lointain_core::scope::CommandScope::Spaces);
    rt.state.bar.from_space_header = true;
    let before = replay.borrow().sent.len();
    press(&mut rt, Key::Escape);
    assert!(!rt.state.bar.open);
    assert!(replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::FocusUi)));
}

#[test]
fn focus_returns_after_escape_agent_pill() {
    let (engine, replay) = Replay::shared(vec![]);
    let mut rt = run_scene("agent-pill", STANDARD, |s| s.engine = engine);
    let active_tab = rt.state.b.current().active.unwrap();
    send_key(&mut rt, Key::Enter, Mods { alt: true, ..Mods::default() });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(lointain::agent_pill::card_open(&rt.state) && lointain::agent_pill::has_keys(&rt.state));

    // Explicit Escape from expanded card runs `give_back` and sends `Command::FocusPage(active_tab)`.
    let before_esc = replay.borrow().sent.len();
    press(&mut rt, Key::Escape);
    assert!(!lointain::agent_pill::card_open(&rt.state) && !lointain::agent_pill::has_keys(&rt.state));
    assert!(
        replay.borrow().sent[before_esc..]
            .iter()
            .any(|c| matches!(c, Command::FocusPage(t) if *t == active_tab.0)),
        "agent_pill::give_back on Escape must return focus to the active web page"
    );

    // Re-open card, then open Command Bar (`leave_keys`): card stays open, keys dropped, NO FocusPage.
    send_key(&mut rt, Key::Enter, Mods { alt: true, ..Mods::default() });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(lointain::agent_pill::card_open(&rt.state) && lointain::agent_pill::has_keys(&rt.state));
    let before_bar = replay.borrow().sent.len();
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.bar.open && !lointain::agent_pill::has_keys(&rt.state) && lointain::agent_pill::card_open(&rt.state));
    assert!(
        !replay.borrow().sent[before_bar..].iter().any(|c| matches!(c, Command::FocusPage(_))),
        "leave_keys on bar open must not steal focus back to the page"
    );
    press(&mut rt, Key::Escape);
    assert!(!rt.state.bar.open);

    // Collapse card to pill, open & close bar to trigger `uncovered`, and verify settle click guard.
    send_key(&mut rt, Key::Enter, Mods { alt: true, ..Mods::default() });
    press(&mut rt, Key::Escape);
    assert!(!lointain::agent_pill::card_open(&rt.state));
    let pill_rect = rect_of(&rt, "agent-pill").expect("agent-pill laid out");
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    press(&mut rt, Key::Escape);
    click_point(&mut rt, pill_rect[0] + pill_rect[2] * 0.5, pill_rect[1] + pill_rect[3] * 0.5);
    assert!(!lointain::agent_pill::card_open(&rt.state), "uncovered settle guard blocks immediate click");
    rt.frame(0.5);
    click_point(&mut rt, pill_rect[0] + pill_rect[2] * 0.5, pill_rect[1] + pill_rect[3] * 0.5);
    assert!(lointain::agent_pill::card_open(&rt.state), "pill click opens card once settled");
}

#[test]
fn focus_returns_after_escape_site_info() {
    let mut rt = focus_runtime();
    rt.update(|s, tx| s.toggle_site_info(tx));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.site_info.is_some());
    press(&mut rt, Key::Escape);
    assert!(rt.state.site_info.is_none());
    assert_eq!(focused_key(&rt).as_deref(), Some("site-info-button"), "site_info Escape restores site-info-button");

    rt.update(|_, tx| tx.blur());
    rt.frame(1.0 / 60.0);
    rt.update(|s, tx| s.toggle_site_info(tx));
    rt.frame(1.0 / 60.0);
    rt.state.close_site_info();
    rt.frame(1.0 / 60.0);
    assert_ne!(focused_key(&rt).as_deref(), Some("site-info-button"), "quiet close_site_info must not steal focus");
}

#[test]
fn focus_returns_after_escape_zoom_popover() {
    let mut rt = focus_runtime();
    let active = rt.state.b.current().active.unwrap();
    rt.update(|s, tx| {
        tx.focus("nav-back", true);
        s.open_zoom_popover(active, false, tx);
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.zoom_popover.is_some());
    press(&mut rt, Key::Escape);
    assert!(rt.state.zoom_popover.is_none());
    assert_eq!(focused_key(&rt).as_deref(), Some("zoom-badge"), "zoom_popover Escape restores zoom-badge");

    rt.update(|_, tx| tx.blur());
    rt.frame(1.0 / 60.0);
    rt.update(|s, tx| s.open_zoom_popover(active, false, tx));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.close_zoom_popover());
    rt.frame(1.0 / 60.0);
    assert_ne!(focused_key(&rt).as_deref(), Some("zoom-badge"), "quiet close_zoom_popover must not steal focus");
}

#[test]
fn focus_returns_after_escape_nav_history() {
    let mut rt = focus_runtime();
    let active = rt.state.b.current().active.unwrap();
    rt.update(|s, tx| {
        tx.blur();
        nav_history::open(s, NavDirection::Back, [162.0, 5.0, 28.0, 28.0], false, true, tx);
    });
    let req_kb = rt.state.nav_history.open.as_ref().expect("nav_history open").req;
    rt.state.on_nav_history_event(active.0, req_kb, 1, nav_entries());
    rt.frame(1.0 / 60.0);
    press(&mut rt, Key::Escape);
    assert!(!rt.state.nav_history.is_open());
    assert_eq!(focused_key(&rt).as_deref(), Some("nav-back"), "keyboard nav_history Escape restores nav-back");

    rt.update(|s, tx| {
        tx.blur();
        nav_history::open(s, NavDirection::Back, [162.0, 5.0, 28.0, 28.0], false, false, tx);
    });
    let req_ptr = rt.state.nav_history.open.as_ref().expect("nav_history open").req;
    rt.state.on_nav_history_event(active.0, req_ptr, 1, nav_entries());
    rt.frame(1.0 / 60.0);
    press(&mut rt, Key::Escape);
    assert!(!rt.state.nav_history.is_open());
    assert_ne!(focused_key(&rt).as_deref(), Some("nav-back"), "pointer nav_history Escape must not focus nav-back");
}

#[test]
fn focus_returns_after_escape_renaming() {
    let mut rt = focus_runtime();
    let active_space = rt.state.b.active_space;
    rt.update(|s, tx| {
        tx.blur();
        s.start_space_rename(active_space, tx);
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.renaming.is_some());
    press(&mut rt, Key::Escape);
    assert!(rt.state.renaming.is_none());
    assert_eq!(focused_key(&rt).as_deref(), Some("space-name"), "renaming Escape restores space-name");
}

#[test]
fn focus_returns_after_escape_creating_space() {
    let mut rt = focus_runtime();
    rt.update(|s, tx| {
        tx.blur();
        s.start_new_space(tx);
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.creating_space.is_some());
    press(&mut rt, Key::Escape);
    assert!(rt.state.creating_space.is_none());
    assert_eq!(focused_key(&rt).as_deref(), Some("new-space-button"), "creating_space Escape restores new-space-button");
}

// ---- Navigation, Space switch & Private boundary teardown ---------------------------------------

#[test]
fn space_tab_switch_and_private_boundary_teardown() {
    // 1. `select(other_tab)`
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let active = rt.state.b.current().active.unwrap();
        let other = rt.state.b.current().tabs.iter().copied().find(|&t| t != active).unwrap();
        let sp = rt.state.b.active_space;
        let mut tx = Tx::default();

        rt.state.open_link_preview(Some(active), "https://example.org/lp", false, &mut tx);
        let lp_key = rt.state.link_preview.as_ref().unwrap().key;
        rt.state.page_menu = Some(lointain::page_menu::PageMenu {
            ctx: page_menu_at(41, active.0),
            tab: active,
            section: lointain::page_menu::Section::Root,
            keys: Default::default(),
            blurred: None,
        });
        rt.state.seed_zoom(125, true, true, true);
        rt.state.renaming = Some((sp, rune::TextEdit::new("Personal")));
        rt.state.folder_editor = Some(lointain::state::FolderEditor {
            space: sp,
            folder: None,
            section: Section::Regular,
            initial_tabs: vec![],
            input: rune::TextEdit::new("Draft"),
            error: None,
            holds_keys: true,
        });

        rt.state.select(other);
        assert!(rt.state.link_preview.is_none() && rt.state.page_menu.is_none() && rt.state.zoom_popover.is_none() && rt.state.renaming.is_none());
        assert!(rt.state.folder_editor.is_none(), "Boundary::TabSwitch cleanly closes folder_editor");
        assert!(
            rt.state.b.space(sp).unwrap().folders.iter().any(|f| f.name == "Draft"),
            "Boundary::TabSwitch commits valid non-empty folder name instead of silently discarding it"
        );
        let r = replay.borrow();
        assert!(r.sent.iter().any(|c| matches!(c, Command::CloseTab(k) if *k == lp_key)));
        assert!(r.sent.iter().any(|c| matches!(c, Command::PageMenuCancel { req: 41 })));
    }

    // 2. `switch_space(other_space)`
    {
        let mut rt = main_runtime(|s| {
            s.sidebar = false;
            s.sidebar_shown = 0.0;
        }, STANDARD);
        let sp1 = rt.state.b.spaces[0].id;
        let sp2 = rt.state.b.spaces[1].id;
        rt.state.peek.show_sticky();
        rt.state.folder_editor = Some(lointain::state::FolderEditor {
            space: sp1,
            folder: None,
            section: Section::Regular,
            initial_tabs: vec![],
            input: rune::TextEdit::new("Folder"),
            error: None,
            holds_keys: true,
        });
        rt.state.confirm = Some(lointain::confirm::SpaceConfirm::Archive { space: sp1, return_focus: None });

        rt.state.switch_space(sp2);
        assert!(rt.state.folder_editor.is_none());
        assert!(
            rt.state.b.space(sp1).unwrap().folders.iter().any(|f| f.name == "Folder"),
            "Boundary::SpaceSwitch commits valid typed folder name into the prior Space before switching"
        );
        assert!(rt.state.peek.is_visible(), "switch_space preserves peek by design");
        assert!(rt.state.confirm.is_none(), "Boundary::SpaceSwitch quietly dismisses confirm");
    }

    // 3. `open_private()` vs `end_private()` (synchronous boundary teardown via `surfaces.rs`).
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let active = rt.state.b.current().active.unwrap();
        let mut tx = Tx::default();
        rt.state.open_link_preview(Some(active), "https://normal.example/doc", false, &mut tx);
        let normal_lp_key = rt.state.link_preview.as_ref().unwrap().key;
        rt.state.open_private();
        assert!(rt.state.b.in_private());
        assert!(rt.state.link_preview.is_none(), "Boundary::OpenPrivate quietly closes link_preview");
        assert!(replay.borrow().sent.iter().any(|c| matches!(c, Command::CloseTab(k) if *k == normal_lp_key)));

        // Private Find + private LinkPreview wiped cleanly by `end_private()`.
        rt.state.open_tab("https://secret.example/");
        let priv_tab = rt.state.b.current().active.unwrap();
        rt.state.open_link_preview(Some(priv_tab), "https://secret.example/preview", true, &mut tx);
        let priv_lp_key = rt.state.link_preview.as_ref().unwrap().key;
        rt.state.end_private();
        assert!(!rt.state.b.in_private() && rt.state.link_preview.is_none());
        assert!(replay.borrow().sent.iter().any(|c| matches!(c, Command::CloseTab(k) if *k == priv_lp_key)));

        // Clean separate `page_menu` + `end_private()` check:
        // Synchronously tears down `page_menu` and emits `PageMenuCancel { req: 99 }` immediately
        // without waiting for next-frame `page_menu::settle_focus`.
        rt.state.open_private();
        rt.state.open_tab("https://secret2.example/");
        let priv_tab2 = rt.state.b.current().active.unwrap();
        assert!(rt.state.open_page_menu(page_menu_at(99, priv_tab2.0), &mut tx));
        rt.state.end_private();
        assert!(
            rt.state.page_menu.is_none(),
            "Boundary::EndPrivate synchronously dismisses page_menu"
        );
        assert!(
            replay.borrow().sent.iter().any(|c| matches!(c, Command::PageMenuCancel { req: 99 })),
            "Boundary::EndPrivate synchronously emits PageMenuCancel"
        );
    }
}

// ---- Non-modal & supporting surfaces coexistence and teardown -----------------------------------

#[test]
fn supporting_surfaces_coexistence_and_teardown() {
    // 1. `peek`: `is_held_open` + cascading `sidebar_peek::dismiss`.
    {
        let mut rt = main_runtime(|s| {
            s.sidebar = false;
            s.sidebar_shown = 0.0;
        }, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        let sp = rt.state.b.active_space;
        rt.state.peek.show_sticky();
        rt.state.peek.sticky = false;
        rt.state.open_tab_menu_at(tab, TabMenuSection::Root, [10.0, 120.0, 200.0, 28.0], format!("tab-{}", tab.0), false);
        assert!(sidebar_peek::is_held_open(&rt.state));

        rt.state.tab_selection.tabs.insert(tab);
        rt.state.tab_selection.space = Some(sp);
        rt.state.folder_editor = Some(lointain::state::FolderEditor {
            space: sp,
            folder: None,
            section: Section::Regular,
            initial_tabs: vec![],
            input: rune::TextEdit::new("X"),
            error: None,
            holds_keys: true,
        });
        rt.state.renaming = Some((sp, rune::TextEdit::new("Y")));
        rt.state.creating_space = Some(rune::TextEdit::new("Z"));
        rt.state.seed_zoom(125, true, true, true);
        rt.state.hover_preview.show_at(lointain::hover_preview::PreviewTarget::Tab(tab), tab, [10.0, 120.0, 200.0, 28.0]);

        let mut tx = Tx::default();
        assert!(sidebar_peek::dismiss(&mut rt.state, &mut tx));
        assert!(!rt.state.peek.is_visible() && rt.state.tab_menu.is_none() && rt.state.tab_selection.is_empty());
        assert!(rt.state.folder_editor.is_none() && rt.state.renaming.is_none() && rt.state.creating_space.is_none());
        assert!(rt.state.zoom_popover.is_none() && !rt.state.hover_preview.is_visible());
    }

    // 2. `welcome`: closes `peek`, `appearance`, `open_menu`; blocks `sidebar_keys` and `peek`; Escape passes through.
    {
        let mut rt = main_runtime(|s| {
            s.sidebar = false;
            s.sidebar_shown = 0.0;
        }, STANDARD);
        rt.state.peek.show_sticky();
        rt.state.appearance.open = true;
        rt.state.open_menu.open("settings-dropdown");
        rt.state.open_welcome();
        assert!(rt.state.welcome.open && !rt.state.peek.is_visible() && !rt.state.appearance.open);
        assert!(!rt.state.open_menu.is("settings-dropdown") && !sidebar_peek::can_reveal(&rt.state));
        let mut tx = Tx::default();
        sidebar_keys::toggle(&mut rt.state, &mut tx);
        assert!(!rt.state.sidebar_keys.is_on());
        press(&mut rt, Key::Escape);
        assert!(rt.state.welcome.open);
    }

    // 3. `downloads_drawer`: closes sidebar popovers, coexists with `bar`/`toast`, closed by `sidebar_keys::toggle`.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        rt.state.appearance.open = true;
        rt.state.seed_zoom(110, true, true, true);
        rt.update(|s, tx| {
            s.toggle_site_info(tx);
            s.open_downloads_drawer(tx);
        });
        assert!(rt.state.downloads_drawer.open && !rt.state.appearance.open && rt.state.site_info.is_none() && rt.state.zoom_popover.is_none());
        rt.state.notify_success("Download ready");
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
        assert!(rt.state.bar.open && rt.state.downloads_drawer.open && rt.state.visible_toast().is_some());
        press(&mut rt, Key::Escape);
        assert!(!rt.state.bar.open && rt.state.downloads_drawer.open);
        let mut tx = Tx::default();
        sidebar_keys::toggle(&mut rt.state, &mut tx);
        assert!(rt.state.sidebar_keys.is_on() && !rt.state.downloads_drawer.open);
    }

    // 4. `drag` & `spaces_footer.reorder`: suppress `nav_history::open` / `peek::can_reveal`; cancel on Esc & blur.
    {
        let mut rt = main_runtime(|s| {
            s.sidebar = false;
            s.sidebar_shown = 0.0;
        }, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        rt.state.pages.set_nav(tab, lointain::state::Nav { back: true, ..rt.state.pages.nav(tab).unwrap_or_default() });
        rt.state.drag = Some(lointain::drag::Drag {
            item: lointain::drag::DragItem::Tab(tab),
            tab,
            over: None,
            last: None,
            at: Some([80.0, 200.0]),
            grab: [0.0, 0.0],
        });
        assert!(!sidebar_peek::can_reveal(&rt.state));
        let mut tx = Tx::default();
        nav_history::open(&mut rt.state, NavDirection::Back, [162.0, 5.0, 28.0, 28.0], false, false, &mut tx);
        assert!(!rt.state.nav_history.is_open());
        lointain::on_focus(&mut rt.state, false, &mut tx);
        assert!(rt.state.drag.is_none());

        let sp = rt.state.b.spaces[0].id;
        let mk_reorder = || lointain::spaces_footer::SpaceReorderDrag {
            id: sp,
            orig_index: 0,
            target_index: 1,
            start_x: 20.0,
            start_y: 820.0,
            rail_left: 10.0,
            sb_x: 0.0,
            grab_x: 10.0,
            cur_x: 52.0,
            dx: 32.0,
            dy: 0.0,
            rail_x: 42.0,
            active: true,
            invalid: false,
            edge_dir: 0,
            edge_since: f64::NAN,
            edge_repeated: false,
        };
        rt.state.spaces_footer.reorder = Some(mk_reorder());
        assert!(!sidebar_peek::can_reveal(&rt.state));
        press(&mut rt, Key::Escape);
        assert!(rt.state.spaces_footer.reorder.is_none());
        rt.state.spaces_footer.reorder = Some(mk_reorder());
        lointain::on_focus(&mut rt.state, false, &mut tx);
        assert!(rt.state.spaces_footer.reorder.is_none());
    }

    // 5. `tab_selection` coexists with `tab_menu` (MenuTarget::Selection).
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let tabs: Vec<_> = rt.state.b.current().tabs.iter().copied().take(2).collect();
        let sp = rt.state.b.active_space;
        for &t in &tabs {
            rt.state.tab_selection.tabs.insert(t);
        }
        rt.state.tab_selection.space = Some(sp);
        let mut tx = Tx::default();
        rt.state.open_selection_menu_at(TabMenuSection::Root, [10.0, 300.0, 120.0, 28.0], "selection-move", true, &mut tx);
        assert!(rt.state.tab_menu.is_some() && rt.state.tab_selection.len() == 2);
        let l = lointain::view::look(&rt.state);
        assert!(!tab_menu_entries(&rt.state, &l, rt.state.tab_menu.as_ref().unwrap()).is_empty());
    }

    // 6. `reports` card (always opened via `offer_crash` — never skips silently):
    //    coexists with `bar`; Escape keeps written card open and closes unwritten card.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let mut tx = Tx::default();
        lointain::report::offer_crash(&mut rt.state, "Synthetic crash report".into());
        assert!(rt.state.reports.card.is_some(), "offer_crash must open report card");
        rt.state.open_bar(BarMode::NewTab, &mut tx);
        assert!(rt.state.reports.card.is_some(), "report card survives opening Command Bar");
        rt.state.close_bar(&mut tx);

        rt.state.reports.card.as_mut().unwrap().note = rune::TextEdit::new("Draft bug report");
        let ev = KeyEvent { key: Key::Escape, mods: Mods::default() };
        assert!(lointain::report::on_window_key(&mut rt.state, &ev, &mut tx));
        assert!(rt.state.reports.card.is_some(), "written report card stays open on Escape");

        rt.state.reports.card.as_mut().unwrap().note = rune::TextEdit::new("");
        assert!(lointain::report::on_window_key(&mut rt.state, &ev, &mut tx));
        assert!(rt.state.reports.card.is_none(), "unwritten report card closes on Escape");
    }
}

// ---- Round 1 judge regressions: selection + folder commit, re-open, drawer, late Space keys -----

#[test]
fn folder_editor_with_tab_selection_preserves_selection_for_tab_menu_and_move_button() {
    // 1. 3 selected tabs + New folder + typed "Trip" + right-click one selected tab:
    //    folder "Trip" saves with all 3 tabs AND the "3 selected tabs" context menu opens.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let sp = rt.state.b.active_space;
        let tabs: Vec<_> = rt.state.b.current().tabs.iter().copied().take(3).collect();
        assert!(tabs.len() >= 2, "demo space needs >= 2 regular tabs");
        for &t in &tabs {
            rt.state.tab_selection.tabs.insert(t);
        }
        rt.state.tab_selection.space = Some(sp);
        rt.update(|s, tx| s.start_folder_from_selection(tx));
        rt.state.folder_editor.as_mut().expect("folder_editor open").input = rune::TextEdit::new("Trip");
        rt.frame(1.0 / 60.0);

        let key = format!("tab-{}", tabs[0].0);
        let r = rect_of(&rt, &key).expect("selected tab rect");
        let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        rt.pointer_move(x, y);
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);

        assert!(rt.state.folder_editor.is_none(), "folder editor committed on right-click");
        assert!(
            rt.state.b.space(sp).unwrap().folders.iter().any(|f| f.name == "Trip"),
            "folder 'Trip' must be saved"
        );
        let menu = rt.state.tab_menu.as_ref().expect("selection tab_menu must open after right-click");
        assert_eq!(menu.target, lointain::tab_menu::MenuTarget::Selection);
        assert_eq!(rt.state.ordered_selected_tabs().len(), tabs.len(), "selection stays intact for the menu");
    }

    // 2. 3 selected tabs + New folder + typed "Trip" + tray Move button:
    //    folder "Trip" saves AND the MoveToSpace menu opens with target Spaces.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let sp = rt.state.b.active_space;
        let tabs: Vec<_> = rt.state.b.current().tabs.iter().copied().take(3).collect();
        for &t in &tabs {
            rt.state.tab_selection.tabs.insert(t);
        }
        rt.state.tab_selection.space = Some(sp);
        rt.update(|s, tx| s.start_folder_from_selection(tx));
        rt.state.folder_editor.as_mut().expect("folder_editor open").input = rune::TextEdit::new("Trip");
        rt.frame(1.0 / 60.0);

        rt.update(|s, tx| s.open_selection_move_menu(tx));
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);

        assert!(rt.state.folder_editor.is_none(), "folder editor committed on Move button");
        assert!(
            rt.state.b.space(sp).unwrap().folders.iter().any(|f| f.name == "Trip"),
            "folder 'Trip' must be saved"
        );
        let menu = rt.state.tab_menu.as_ref().expect("MoveToSpace menu must open");
        assert_eq!(menu.target, lointain::tab_menu::MenuTarget::Selection);
        assert_eq!(menu.section, lointain::tab_menu::Section::MoveToSpace);
    }

    // 3. Re-triggering the same New folder action preserves the typed name; starting a different
    //    folder editor commits the open draft first instead of discarding it.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let sp = rt.state.b.active_space;
        let tabs: Vec<_> = rt.state.b.current().tabs.iter().copied().take(2).collect();
        for &t in &tabs {
            rt.state.tab_selection.tabs.insert(t);
        }
        rt.state.tab_selection.space = Some(sp);
        rt.update(|s, tx| s.start_folder_from_selection(tx));
        rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Trip");

        // Pressing New folder again with the same selection keeps "Trip" intact.
        rt.update(|s, tx| s.start_folder_from_selection(tx));
        assert_eq!(rt.state.folder_editor.as_ref().unwrap().input.text, "Trip");

        // Opening a different folder editor (Kept section, empty initial_tabs) commits "Trip" first.
        rt.update(|s, tx| s.start_folder_editor(None, Section::Kept, vec![], tx));
        assert!(
            rt.state.b.space(sp).unwrap().folders.iter().any(|f| f.name == "Trip"),
            "prior typed folder 'Trip' must be committed before opening a different folder editor"
        );
        assert_eq!(rt.state.folder_editor.as_ref().unwrap().section, Section::Kept);
        assert_eq!(rt.state.folder_editor.as_ref().unwrap().input.text, "");
    }
}

#[test]
fn downloads_drawer_coexistence_and_late_space_shortcuts_under_confirm() {
    // 1. DownloadsDrawer coexists with Bar, Confirm, and LinkPreview; replaces sidebar popovers
    //    and TabMenu; and is dismissed when SidebarKeys opens.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        let sp = rt.state.b.active_space;

        // Opening DownloadsDrawer while Bar / Confirm / LinkPreview are active leaves them open.
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.update(|s, tx| s.open_downloads_drawer(tx));
        assert!(rt.state.bar.open && rt.state.downloads_drawer.open);
        rt.update(|s, tx| s.close_bar(tx));

        // Opening DownloadsDrawer dismisses TabMenu and SiteInfo.
        rt.state.downloads_drawer.open = false;
        rt.update(|s, tx| s.toggle_site_info(tx));
        assert!(rt.state.site_info.is_some());
        rt.update(|s, tx| s.open_downloads_drawer(tx));
        assert!(rt.state.downloads_drawer.open && rt.state.site_info.is_none());

        // Opening Bar, Confirm, LinkPreview while DownloadsDrawer is open keeps DownloadsDrawer open.
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        assert!(rt.state.downloads_drawer.open && rt.state.bar.open);
        rt.update(|s, tx| {
            assert!(s.open_archive_space_popup(sp, None, tx));
        });
        assert!(rt.state.downloads_drawer.open && rt.state.confirm.is_some());
        rt.update(|s, tx| {
            let _ = s.cancel_confirm(tx);
        });
        rt.update(|s, tx| s.open_link_preview(Some(tab), "https://example.org/dl", false, tx));
        assert!(rt.state.downloads_drawer.open && rt.state.link_preview.is_some());

        // Opening SidebarKeys dismisses DownloadsDrawer.
        rt.update(|s, tx| sidebar_keys::toggle(s, tx));
        assert!(rt.state.sidebar_keys.is_on() && !rt.state.downloads_drawer.open);
    }

    // 2. Late Chromium Space/session shortcuts while Confirm is open must NOT dismiss Confirm or
    //    switch Space/Private, while `app.quit` still quits immediately.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let sp0 = rt.state.b.active_space;
        let spaces_before = rt.state.b.spaces.len();
        rt.update(|s, tx| {
            assert!(s.open_archive_space_popup(sp0, None, tx));
        });
        assert!(rt.state.confirm.is_some());

        for cmd in ["space.next", "space.prev", "space.new", "space.1", "space.2", "private.open", "space.delete"] {
            rt.update(|s, tx| {
                let _ = s.on_engine(Event::Shortcut(cmd.into()), tx);
            });
            assert!(rt.state.confirm.is_some(), "late page {cmd} must not close Confirm");
            assert_eq!(rt.state.b.active_space, sp0, "late page {cmd} must not switch Space");
            assert_eq!(rt.state.b.spaces.len(), spaces_before, "late page {cmd} must not create a Space");
            assert!(!rt.state.b.in_private(), "late page {cmd} must not enter Private");
        }

        // `app.quit` STILL works immediately under Confirm.
        rt.update(|s, tx| {
            let _ = s.on_engine(Event::Shortcut("app.quit".into()), tx);
        });
        assert!(rt.state.quitting, "app.quit must still work under Confirm");
    }
}

#[test]
fn link_preview_survives_zoom_and_back_hover_and_space_switch_commits_folder_draft() {
    // 1. Pressing ⌘= (page.zoom_in) while LinkPreview is open keeps LinkPreview open (no CloseTab)
    //    and shows ZoomPopover beside it.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let active = rt.state.b.current().active.unwrap();
        rt.state.pages.set_nav(active, lointain::state::Nav { back: true, ..rt.state.pages.nav(active).unwrap_or_default() });
        rt.state.seed_zoom(100, true, true, false);
        rt.update(|s, tx| s.open_link_preview(Some(active), "https://example.org/article", false, tx));
        let lp_key = rt.state.link_preview.as_ref().expect("link_preview open").key;
        replay.borrow_mut().sent.clear();

        rt.update(|s, tx| s.shortcut("page.zoom_in", tx));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.link_preview.is_some(), "⌘= must keep LinkPreview open");
        assert!(rt.state.zoom_popover.is_some(), "⌘= reveals ZoomPopover beside LinkPreview");
        assert!(
            !replay.borrow().sent.iter().any(|c| matches!(c, Command::CloseTab(k) if *k == lp_key)),
            "⌘= must NOT send CloseTab for LinkPreview"
        );
    }

    // 2. Resting the pointer on Back for >350ms while LinkPreview is open refuses NavHistory and
    //    keeps LinkPreview open (no CloseTab).
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let active = rt.state.b.current().active.unwrap();
        rt.state.pages.set_nav(active, lointain::state::Nav { back: true, ..rt.state.pages.nav(active).unwrap_or_default() });
        rt.update(|s, tx| s.open_link_preview(Some(active), "https://example.org/read", false, tx));
        let lp_key = rt.state.link_preview.as_ref().expect("link_preview open").key;
        replay.borrow_mut().sent.clear();

        let back = rect_of(&rt, "nav-back").expect("nav-back");
        rt.pointer_move(back[0] + back[2] * 0.5, back[1] + back[3] * 0.5);
        rt.frame(1.0 / 60.0);
        rt.frame(0.45);
        assert!(rt.state.link_preview.is_some(), "hovering Back must keep LinkPreview open");
        assert!(!rt.state.nav_history.is_open() && rt.state.nav_history.pending_open.is_none());
        assert!(
            !replay.borrow().sent.iter().any(|c| matches!(c, Command::CloseTab(k) if *k == lp_key)),
            "hovering Back must NOT send CloseTab for LinkPreview"
        );
    }

    // 3. Typing a folder name with selected tabs (or renaming an existing folder) and clicking
    //    another Space saves the folder in the original Space before switching; OpenPrivate still
    //    cancels quietly without leaking into Private.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let sp1 = rt.state.b.spaces[0].id;
        let sp2 = rt.state.b.spaces[1].id;
        let tabs: Vec<_> = rt.state.b.current().tabs.iter().copied().take(2).collect();
        for &t in &tabs {
            rt.state.tab_selection.tabs.insert(t);
        }
        rt.state.tab_selection.space = Some(sp1);
        rt.update(|s, tx| s.start_folder_from_selection(tx));
        rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Trip");

        rt.state.switch_space(sp2);
        assert_eq!(rt.state.b.active_space, sp2);
        assert!(rt.state.folder_editor.is_none());
        assert!(
            rt.state.b.space(sp1).unwrap().folders.iter().any(|f| f.name == "Trip"),
            "switching Space must commit valid typed folder into original Space"
        );
        let note = rt.state.toast.active().map(|t| t.message.as_str()).unwrap_or("");
        assert!(
            note.contains("Folder saved in"),
            "SpaceSwitch folder commit toast must name which Space received the folder, got: {note:?}"
        );

        // Entering Private with a typed folder cancels quietly (never creates folder across private boundary).
        rt.state.switch_space(sp1);
        rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
        rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("PrivateCancel");
        rt.state.open_private();
        assert!(rt.state.b.in_private() && rt.state.folder_editor.is_none());
        assert!(
            !rt.state.b.space(sp1).unwrap().folders.iter().any(|f| f.name == "PrivateCancel"),
            "OpenPrivate must cancel folder editor quietly"
        );
    }
}

#[test]
fn archive_and_restore_space_commit_folder_in_original_space_and_keep_undo() {
    // 1. Bringing an archived Space back from the shelf while typing a folder name (both plain
    //    and with selected tabs) saves the folder into the ORIGINAL Space (never the restored
    //    Space) and leaves the restored Space's Undo intact and working.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let sp_personal = rt.state.b.spaces[0].id;
        let sp_kyoto = rt.state.b.new_space("Kyoto");
        rt.state.switch_space(sp_personal);
        rt.state.archive_space(sp_kyoto);
        let archive_id = rt.state.b.archived.iter().find(|a| a.name == "Kyoto").expect("Kyoto archived").id;

        // 1a. Plain typed folder name in Personal, then restore Kyoto.
        rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
        rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Trip");
        rt.state.restore_archived_space(archive_id);

        let restored_id = rt.state.b.active_space;
        assert_eq!(rt.state.b.space(restored_id).unwrap().name, "Kyoto");
        assert!(rt.state.folder_editor.is_none());
        assert!(
            rt.state.b.space(sp_personal).unwrap().folders.iter().any(|f| f.name == "Trip"),
            "typed folder must be saved in Personal, not Kyoto"
        );
        assert!(
            !rt.state.b.space(restored_id).unwrap().folders.iter().any(|f| f.name == "Trip"),
            "restored Space Kyoto must NOT receive Personal's typed folder"
        );
        assert!(
            rt.state.toast.active().is_some_and(|t| t.message == "Kyoto restored"),
            "Kyoto restored notice must show"
        );
        assert!(rt.state.can_undo_move(), "Kyoto restored notice must keep its Undo button");
        rt.state.undo_move();
        assert!(rt.state.b.archived.iter().any(|a| a.name == "Kyoto"), "Undo on Kyoto restored must re-archive Kyoto cleanly");

        // 1b. Selected tabs + typed folder in Personal, then restore Kyoto.
        let archive_id2 = rt.state.b.archived.iter().find(|a| a.name == "Kyoto").expect("Kyoto re-archived").id;
        rt.state.switch_space(sp_personal);
        let sel_tabs: Vec<_> = rt.state.b.current().tabs.iter().copied().take(2).collect();
        assert_eq!(sel_tabs.len(), 2);
        for &t in &sel_tabs {
            rt.state.tab_selection.tabs.insert(t);
        }
        rt.state.tab_selection.space = Some(sp_personal);
        rt.update(|s, tx| s.start_folder_from_selection(tx));
        rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("SelectedTrip");
        rt.state.restore_archived_space(archive_id2);

        let restored_id2 = rt.state.b.active_space;
        let saved = rt.state.b.space(sp_personal).unwrap().folders.iter().find(|f| f.name == "SelectedTrip").expect("SelectedTrip saved in Personal");
        assert_eq!(saved.tabs.len(), 2, "selected tabs must move into Personal's saved folder");
        assert!(!rt.state.b.space(restored_id2).unwrap().folders.iter().any(|f| f.name == "SelectedTrip"));
        assert!(rt.state.can_undo_move(), "Undo on second Kyoto restore must also be available");
        rt.state.undo_move();
        assert!(rt.state.b.archived.iter().any(|a| a.name == "Kyoto"));
    }

    // 2. Letting go of Personal while a duplicate folder draft ("Trip") is still open behind the
    //    Confirm dialog must NEVER create "Trip" in the next Space (Work), and Archive Undo works.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let sp_personal = rt.state.b.spaces[0].id;
        let sp_work = rt.state.b.spaces[1].id;
        rt.state.b.create_folder(sp_personal, "Trip", Section::Regular, &[]).expect("create Trip");

        rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
        rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Trip");
        // Opening the Archive Space confirm keeps the duplicate draft open (same-Space WindowModal).
        rt.update(|s, tx| {
            assert!(s.open_archive_space_popup(sp_personal, None, tx));
        });
        assert!(rt.state.confirm.is_some());
        assert!(rt.state.folder_editor.is_some(), "duplicate draft stayed open behind Confirm");

        // Confirming "Let go" archives Personal and switches to Work.
        rt.state.archive_space(sp_personal);
        assert_eq!(rt.state.b.active_space, sp_work);
        assert!(rt.state.folder_editor.is_none());
        assert!(
            !rt.state.b.space(sp_work).unwrap().folders.iter().any(|f| f.name == "Trip"),
            "Work must NEVER receive Personal's duplicate folder draft on archive_space"
        );
        assert!(
            rt.state.toast.active().is_some_and(|t| t.message.starts_with("Let go of")),
            "Let go notice must show"
        );
        assert!(rt.state.can_undo_move(), "Let go notice must keep its Undo button");
        rt.state.undo_move();
        assert!(rt.state.b.spaces.iter().any(|s| s.name == "Personal"), "Undo on Let go of Personal must restore Personal cleanly");
    }

    // 3. Defense-in-depth: FolderEditor stores its owning Space (`ed.space`), so even if active_space
    //    already changed before commit, `apply_folder_editor` still writes to `ed.space`, never active_space.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let sp1 = rt.state.b.spaces[0].id;
        let sp2 = rt.state.b.spaces[1].id;
        rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
        rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("PinnedToOwner");
        assert_eq!(rt.state.folder_editor.as_ref().unwrap().space, sp1);
        // Simulate raw model active_space change without boundary call, then trigger commit via Bar open.
        rt.state.b.active_space = sp2;
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        assert!(rt.state.b.space(sp1).unwrap().folders.iter().any(|f| f.name == "PinnedToOwner"));
        assert!(!rt.state.b.space(sp2).unwrap().folders.iter().any(|f| f.name == "PinnedToOwner"));
    }
}

// ---- Track B3: kept duplicate FolderEditor focus restore & TabMenu anchor sync ------------------

#[test]
fn kept_duplicate_folder_editor_regains_focus_when_overlying_modal_closes() {
    let (engine, replay) = Replay::shared(vec![]);
    let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
    let sp = rt.state.b.active_space;
    let active = rt.state.b.current().active.unwrap();
    rt.state.b.create_folder(sp, "Work", Section::Regular, &[]).expect("seed Work folder");

    // 1. Opening Bar over a duplicate FolderEditor keeps the draft + error; pressing Escape on Bar
    //    returns keyboard focus straight back to `"folder-editor-input"` instead of `FocusPage`.
    rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
    rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Work");
    rt.frame(1.0 / 60.0);

    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    assert!(rt.state.bar.open && rt.state.folder_editor.as_ref().is_some_and(|e| e.error.is_some()));
    rt.frame(1.0 / 60.0);

    let sent_before = replay.borrow().sent.len();
    let esc = KeyEvent { key: Key::Escape, mods: Mods::default() };
    rt.update(|s, tx| assert!(lointain::bar::on_key(s, &esc, tx)));
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.restore_focus, Some(("folder-editor-input".into(), false)));
    assert!(
        !replay.borrow().sent[sent_before..].iter().any(|c| matches!(c, Command::FocusPage(_))),
        "closing Bar over a kept duplicate FolderEditor must not steal keys back to the web page"
    );
    rt.frame(1.0 / 60.0);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some("folder-editor-input"),
        "poll restores keyboard focus to kept duplicate folder-editor-input"
    );

    // 2. Opening Confirm (without explicit return_focus) over the kept duplicate FolderEditor and
    //    cancelling it also restores `"folder-editor-input"`.
    rt.update(|s, tx| {
        tx.blur();
        assert!(s.open_archive_space_popup(sp, None, tx));
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.confirm.is_some() && rt.state.folder_editor.is_some());
    rt.update(|s, tx| assert!(lointain::bar::on_key(s, &esc, tx)));
    assert!(rt.state.confirm.is_none());
    assert_eq!(rt.state.restore_focus, Some(("folder-editor-input".into(), false)));
    rt.frame(1.0 / 60.0);
    assert_eq!(focused_key(&rt).as_deref(), Some("folder-editor-input"));

    // 3. Opening LinkPreview over the kept duplicate FolderEditor and dismissing it also restores
    //    `"folder-editor-input"` instead of sending FocusPage.
    rt.update(|s, tx| {
        tx.blur();
        s.open_link_preview(Some(active), "https://example.org/kept-editor", false, tx);
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.link_preview.is_some() && rt.state.folder_editor.is_some());
    let sent_before_lp = replay.borrow().sent.len();
    rt.update(|s, tx| assert!(lointain::link_preview::on_overlay_key(s, &esc, tx)));
    assert!(rt.state.link_preview.is_none());
    assert_eq!(rt.state.restore_focus, Some(("folder-editor-input".into(), false)));
    assert!(!replay.borrow().sent[sent_before_lp..].iter().any(|c| matches!(c, Command::FocusPage(_))));
    rt.frame(1.0 / 60.0);
    assert_eq!(focused_key(&rt).as_deref(), Some("folder-editor-input"));

    // 4. Opening Find, Switcher, and PageMenu over the kept duplicate FolderEditor and closing via
    //    Escape also restore `"folder-editor-input"` (and Find still sends StopFinding).
    {
        rt.update(|s, tx| {
            tx.blur();
            lointain::find::open(s, tx);
        });
        rt.state.bar.query = rune::TextEdit::new("needle");
        rt.frame(1.0 / 60.0);
        let before = replay.borrow().sent.len();
        rt.update(|s, tx| assert!(lointain::bar::on_key(s, &esc, tx)));
        assert!(!rt.state.bar.open);
        assert_eq!(rt.state.restore_focus, Some(("folder-editor-input".into(), false)));
        assert!(replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::StopFinding(t) if *t == active.0)));
        rt.frame(1.0 / 60.0);
        assert_eq!(focused_key(&rt).as_deref(), Some("folder-editor-input"));
    }
    {
        rt.update(|s, tx| {
            tx.blur();
            lointain::switcher::step(s, false, tx);
        });
        rt.frame(0.0);
        rt.frame(0.25);
        assert!(rt.state.switcher.is_visible() && rt.state.folder_editor.is_some());
        rt.update(|s, tx| assert!(lointain::bar::on_key(s, &esc, tx)));
        assert!(!rt.state.switcher.is_active());
        assert_eq!(rt.state.restore_focus, Some(("folder-editor-input".into(), false)));
        rt.frame(1.0 / 60.0);
        assert_eq!(focused_key(&rt).as_deref(), Some("folder-editor-input"));
    }
    {
        rt.update(|s, tx| {
            tx.blur();
            assert!(s.open_page_menu(page_menu_at(77, active.0), tx));
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.page_menu.is_some() && rt.state.folder_editor.is_some());
        rt.update(|s, tx| assert!(lointain::bar::on_key(s, &esc, tx)));
        assert!(rt.state.page_menu.is_none());
        assert_eq!(rt.state.restore_focus, Some(("folder-editor-input".into(), false)));
        rt.frame(1.0 / 60.0);
        assert_eq!(focused_key(&rt).as_deref(), Some("folder-editor-input"));
    }

    // 5. Quiet teardown (`dismiss_confirm_quiet` and `close_tab_menu(_, false)`) NEVER sets `restore_focus`.
    rt.update(|s, tx| {
        tx.blur();
        assert!(s.open_archive_space_popup(sp, None, tx));
    });
    rt.state.restore_focus = None;
    rt.state.dismiss_confirm_quiet();
    assert!(rt.state.restore_focus.is_none(), "quiet confirm teardown never steals or sets restore_focus");

    rt.state.open_tab_menu_at(active, TabMenuSection::Root, [10.0, 120.0, 200.0, 28.0], format!("tab-{}", active.0), false);
    rt.state.restore_focus = None;
    let mut tx = Tx::default();
    rt.state.close_tab_menu(&mut tx, false);
    assert!(rt.state.restore_focus.is_none(), "close_tab_menu(_, false) never sets restore_focus");

    // 6. Pass 1 F1 regression: when the sidebar is hidden (and not peeking) while a duplicate
    //    FolderEditor draft stays in state, closing Bar via Escape MUST send FocusPage to the
    //    active tab and NEVER queue `restore_focus` for an off-screen `folder-editor-input`.
    {
        rt.update(|s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx));
        assert!(!rt.state.sidebar && !rt.state.peek.is_visible() && rt.state.folder_editor.is_some());
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.state.restore_focus = None;
        let before = replay.borrow().sent.len();
        rt.update(|s, tx| assert!(lointain::bar::on_key(s, &esc, tx)));
        assert!(!rt.state.bar.open);
        assert!(rt.state.restore_focus.is_none(), "hidden sidebar must not aim restore_focus at off-screen folder-editor-input");
        assert!(
            replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::FocusPage(t) if *t == active.0)),
            "closing Bar with hidden sidebar must restore focus to the active web page"
        );
        // Restore sidebar for next sub-case.
        rt.update(|s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx));
        assert!(rt.state.sidebar);
    }

    // 7. Pass 1 F6 + Pass 2 F3 regression: ALL 8 `close_bar_for_action` call sites (commit,
    //    followup, private, blur settle, sidebar.focus, find.open on Settings, agent_pill::open,
    //    agent_task::ask_from_bar) must close the bar over a kept duplicate FolderEditor WITHOUT
    //    queuing `restore_focus` for `"folder-editor-input"` or emitting `Command::FocusUi` before
    //    `FocusPage` (checked in live multi-window mode `bar_inline = false` too).
    {
        let ensure_kept_duplicate = |rt: &mut rune::Runtime<State>| {
            if !rt.state.has_kept_folder_editor_in_active_space() {
                rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
                rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Work");
                rt.update(|s, tx| {
                    s.commit_folder_editor(tx);
                });
            }
            assert!(
                rt.state.has_kept_folder_editor_in_active_space()
                    && rt.state.folder_editor.as_ref().is_some_and(|ed| ed.error.is_some()),
                "precondition: kept duplicate folder editor must stay active and visible before sub-case"
            );
        };

        // 7a. `state/bar.rs::choose` (inline & live).
        for inline in [true, false] {
            ensure_kept_duplicate(&mut rt);
            rt.state.bar_inline = inline;
            rt.update(|s, tx| s.open_bar(BarMode::Edit, tx));
            rt.state.bar.query = rune::TextEdit::new("https://example.org/navigated");
            rt.state.restore_focus = None;
            let before = replay.borrow().sent.len();
            rt.update(|s, tx| {
                let items = s.results();
                let pick = s.picked(&items).map(|i| items[i].clone());
                s.choose(pick, false, tx);
            });
            assert!(!rt.state.bar.open);
            assert!(rt.state.restore_focus.is_none(), "choose(inline={inline}) must not restore folder draft");
            let r = replay.borrow();
            let sent = &r.sent[before..];
            assert!(!sent.iter().any(|c| matches!(c, Command::FocusUi)), "choose(inline={inline}) unexpected FocusUi: {sent:?}");
            assert!(sent.iter().any(|c| matches!(c, Command::FocusPage(t) if *t == active.0)));
        }
        rt.state.bar_inline = false;

        // 7b. `state/bar.rs::choose_followup`.
        ensure_kept_duplicate(&mut rt);
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.state.enter_search_query_edit(lointain_core::scope::SearchTarget::Site("DuckDuckGo"));
        rt.state.bar.query = rune::TextEdit::new("lointain");
        rt.state.restore_focus = None;
        let before = replay.borrow().sent.len();
        rt.update(|s, tx| {
            let items = s.scope_items();
            let pick = items.first().cloned();
            s.choose_followup(pick, false, false, tx);
        });
        assert!(!rt.state.bar.open && rt.state.restore_focus.is_none(), "choose_followup must not restore folder draft");
        assert!(!replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::FocusUi)));
        // Switch back to original active tab so later sub-cases check `active`.
        rt.state.select(active);

        // 7c. `state/tabs.rs::choose_private`.
        ensure_kept_duplicate(&mut rt);
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.state.bar.query = rune::TextEdit::new("https://example.org/private-check");
        rt.state.restore_focus = None;
        let before = replay.borrow().sent.len();
        rt.update(|s, tx| {
            let items = s.results();
            let pick = s.picked(&items).map(|i| items[i].clone());
            s.choose_private(pick, tx);
        });
        assert!(!rt.state.bar.open && rt.state.restore_focus.is_none(), "choose_private must not restore folder draft");
        assert!(!replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::FocusUi)));
        rt.state.end_private();

        // 7d. `bar.rs::settle_focus` on app blur (`app_active == false`).
        ensure_kept_duplicate(&mut rt);
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.state.restore_focus = None;
        replay.borrow_mut().world.app_active = false;
        let before = replay.borrow().sent.len();
        rt.update(|s, tx| {
            lointain::bar::on_focus(s, false, tx);
            lointain::bar::settle_focus(s, 0.0, tx);
            assert!(lointain::bar::settle_focus(s, 1.0, tx));
        });
        replay.borrow_mut().world.app_active = true;
        assert!(!rt.state.bar.open && rt.state.restore_focus.is_none(), "bar::settle_focus blur must not restore folder draft");
        {
            let r = replay.borrow();
            let sent = &r.sent[before..];
            assert!(!sent.iter().any(|c| matches!(c, Command::FocusUi)), "bar::settle_focus blur unexpected FocusUi: {sent:?}");
            assert!(sent.iter().any(|c| matches!(c, Command::FocusPage(t) if *t == active.0)));
        }

        // 7e. `bar.rs::field_key` `"sidebar.focus"` (`⌥⌘S` while bar is open).
        ensure_kept_duplicate(&mut rt);
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.state.restore_focus = None;
        let sidebar_chord = KeyEvent { key: Key::Command('s'), mods: Mods { cmd: true, alt: true, ..Mods::default() } };
        rt.update(|s, tx| assert!(lointain::bar::on_key(s, &sidebar_chord, tx)));
        assert!(!rt.state.bar.open && rt.state.sidebar_keys.is_on(), "sidebar.focus must close bar and enter sidebar_keys");
        assert!(rt.state.restore_focus.is_none(), "sidebar.focus must not queue folder-editor-input");
        rt.update(|s, tx| lointain::sidebar_keys::leave(s, tx));

        // 7f. `bar.rs::field_key` `"find.open"` (`⌘F` while Settings is active).
        // Note: `sidebar_keys::toggle` above intentionally closed the duplicate folder draft, so
        // `ensure_kept_duplicate` re-establishes it before every remaining sub-case.
        rt.update(|s, tx| s.run(lointain_core::commands::Action::Settings, tx));
        assert!(rt.state.settings_active());
        ensure_kept_duplicate(&mut rt);
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.state.restore_focus = None;
        let find_chord = KeyEvent { key: Key::Command('f'), mods: Mods { cmd: true, ..Mods::default() } };
        rt.update(|s, tx| assert!(lointain::bar::on_key(s, &find_chord, tx)));
        assert!(!rt.state.bar.open && rt.state.restore_focus.is_none(), "find.open on Settings must not queue folder-editor-input");
        rt.state.select(active);

        // 7g. `agent_task.rs::ask_from_bar` and 7h. `agent_pill.rs::open`.
        ensure_kept_duplicate(&mut rt);
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.state.bar.query = rune::TextEdit::new("Check the timetable");
        rt.state.restore_focus = None;
        let before = replay.borrow().sent.len();
        rt.update(|s, tx| lointain::agent_task::ask_from_bar(s, false, tx));
        assert!(!rt.state.bar.open && rt.state.restore_focus.is_none(), "ask_from_bar must not restore folder draft");
        assert!(!replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::FocusUi)));

        ensure_kept_duplicate(&mut rt);
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.state.restore_focus = None;
        rt.update(|s, tx| lointain::agent_pill::open(s, tx));
        assert!(!rt.state.bar.open && lointain::agent_pill::card_open(&rt.state));
        assert!(rt.state.restore_focus.is_none(), "agent_pill::open must not restore folder draft");

        // 8. Pass 2 F2 + Switcher blur regression: switching apps while PageMenu or Switcher is
        //    open over a kept duplicate FolderEditor must send `FocusPage(active)` and NEVER
        //    `FocusUi` or `restore_focus`.
        ensure_kept_duplicate(&mut rt);
        rt.update(|s, tx| assert!(s.open_page_menu(page_menu_at(88, active.0), tx)));
        rt.state.restore_focus = None;
        replay.borrow_mut().world.app_active = false;
        let before = replay.borrow().sent.len();
        rt.update(|s, tx| {
            lointain::page_menu::on_focus(s, false, tx);
            lointain::page_menu::settle_focus(s, 0.0, tx);
            assert!(lointain::page_menu::settle_focus(s, 1.0, tx));
        });
        replay.borrow_mut().world.app_active = true;
        assert!(rt.state.page_menu.is_none() && rt.state.restore_focus.is_none(), "page_menu blur settle must not restore folder draft");
        {
            let r = replay.borrow();
            let sent = &r.sent[before..];
            assert!(!sent.iter().any(|c| matches!(c, Command::FocusUi)), "page_menu blur settle unexpected FocusUi: {sent:?}");
            assert!(sent.iter().any(|c| matches!(c, Command::FocusPage(t) if *t == active.0)));
        }

        ensure_kept_duplicate(&mut rt);
        rt.update(|s, tx| lointain::switcher::step(s, false, tx));
        rt.frame(0.0);
        rt.frame(0.25);
        assert!(rt.state.switcher.is_visible());
        rt.state.restore_focus = None;
        replay.borrow_mut().world.app_active = false;
        let before = replay.borrow().sent.len();
        rt.update(|s, tx| {
            lointain::switcher::on_focus(s, false, tx);
            lointain::switcher::poll(s, 0.0, tx);
            assert!(lointain::switcher::poll(s, 1.0, tx));
        });
        replay.borrow_mut().world.app_active = true;
        assert!(!rt.state.switcher.is_active() && rt.state.restore_focus.is_none(), "switcher blur settle must not restore folder draft");
        {
            let r = replay.borrow();
            let sent = &r.sent[before..];
            assert!(!sent.iter().any(|c| matches!(c, Command::FocusUi)), "switcher blur settle unexpected FocusUi: {sent:?}");
            assert!(sent.iter().any(|c| matches!(c, Command::FocusPage(t) if *t == active.0)));
        }

        // 9. Pass 2 F1 regression: running `Action::Shortcuts` or `Action::ImportBookmarks` while
        //    Find is open over a kept duplicate FolderEditor must use quiet `Teardown::OpenNativePage`
        //    (focusing `settings-search` / `settings-import-source`, NEVER `folder-editor-input`).
        for (action, expected_key) in [
            (lointain_core::commands::Action::Shortcuts, "settings-search"),
            (lointain_core::commands::Action::ImportBookmarks, "settings-import-source"),
        ] {
            rt.state.select(active);
            rt.state.bar_inline = true;
            ensure_kept_duplicate(&mut rt);
            rt.update(|s, tx| lointain::find::open(s, tx));
            rt.state.bar.query = rune::TextEdit::new("needle");
            rt.frame(1.0 / 60.0);
            rt.state.restore_focus = None;
            let before = replay.borrow().sent.len();
            rt.update(|s, tx| s.run(action, tx));
            assert!(!rt.state.bar.open && rt.state.settings_active());
            assert!(rt.state.restore_focus.is_none(), "{action:?} must not queue folder-editor-input");
            assert!(
                replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::StopFinding(t) if *t == active.0)),
                "{action:?} must still emit StopFinding when closing Find"
            );
            rt.frame(1.0 / 60.0);
            rt.frame(1.0 / 60.0);
            assert_eq!(focused_key(&rt).as_deref(), Some(expected_key), "{action:?} must focus {expected_key}, not folder-editor-input");
        }
    }
}

#[test]
fn sidebar_keys_beats_copy_hint_and_hover_preview_and_agent_pill_ime_blocks_toast_escape() {
    let esc = KeyEvent { key: Key::Escape, mods: Mods::default() };

    // 1. Pass 1 F2 regression: with `sidebar_keys` actively listening (no welcome/drag/popover
    //    pausing it) and a visible `copy_hint` + `hover_preview`, a SINGLE window-level Escape
    //    leaves `sidebar_keys` first (verbatim B2 order: `SidebarKeys` before `SiteInfo`/`CopyHint`/`HoverPreview`).
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let active = rt.state.b.current().active.unwrap();
        let other = rt.state.b.current().tabs.iter().copied().find(|&t| t != active).unwrap();
        rt.update(|s, tx| sidebar_keys::toggle(s, tx));
        assert!(sidebar_keys::listening(&rt.state));
        rt.state.copy_hint.show_for_scene(active, rt.state.b.tab(active).unwrap().url.clone());
        rt.state.hover_preview.show_at(
            lointain::hover_preview::PreviewTarget::Tab(other),
            other,
            [10.0, 200.0, 200.0, 32.0],
        );

        let mut tx = Tx::default();
        assert!(lointain::on_key(&mut rt.state, &esc, &mut tx));
        assert!(
            !rt.state.sidebar_keys.is_on() && rt.state.copy_hint.is_visible() && rt.state.hover_preview.is_visible(),
            "first Escape must leave listening sidebar_keys before copy_hint/hover_preview"
        );
        assert!(lointain::on_key(&mut rt.state, &esc, &mut tx));
        assert!(!rt.state.copy_hint.is_active() && rt.state.hover_preview.is_visible(), "second Escape clears copy_hint");
        assert!(lointain::on_key(&mut rt.state, &esc, &mut tx));
        assert!(!rt.state.hover_preview.is_visible(), "third Escape clears hover_preview");
    }

    // 2. Pass 1 F5 regression: window-level `crate::on_key(Escape)` while `agent_pill` holds active
    //    IME composition preedit must return `false` without collapsing the card or dismissing a toast below.
    {
        let mut rt = run_scene("agent-pill", STANDARD, |_| {});
        send_key(&mut rt, Key::Enter, Mods { alt: true, ..Mods::default() });
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        assert!(lointain::agent_pill::card_open(&rt.state) && lointain::agent_pill::has_keys(&rt.state));
        rt.ime(rune::Ime::Preedit("しつもん".into(), None, vec![]));
        rt.frame(1.0 / 60.0);
        assert!(lointain::agent_pill::has_preedit(&rt.state));
        rt.state.notify_success("Toast below composing agent card");

        let mut tx = Tx::default();
        assert!(
            !lointain::on_key(&mut rt.state, &esc, &mut tx),
            "window-level Escape must return false while agent_pill holds IME preedit"
        );
        assert!(
            lointain::agent_pill::card_open(&rt.state) && rt.state.visible_toast().is_some(),
            "agent_pill IME preedit must protect both the card and any lower toast"
        );
    }
}

#[test]
fn window_blur_and_native_page_and_sidebar_hide_teardowns_route_through_surfaces() {
    // 1. `crate::on_focus(false)` runs `Teardown::WindowBlur`: clears nav_history, link_status,
    //    copy_hint, drag, and spaces_footer.reorder without dismissing unrelated modals.
    {
        let mut rt = focus_runtime();
        let active = rt.state.b.current().active.unwrap();
        rt.update(|s, tx| {
            nav_history::open(s, NavDirection::Back, [162.0, 5.0, 28.0, 28.0], false, false, tx);
            lointain::copy_hint::on_hover(s, true, tx);
        });
        rt.state.link_status.set_demo(active, "https://example.org/link", false);
        rt.state.drag = Some(lointain::drag::Drag {
            item: lointain::drag::DragItem::Tab(active),
            tab: active,
            over: None,
            last: None,
            at: Some([40.0, 180.0]),
            grab: [0.0, 0.0],
        });
        let mut tx = Tx::default();
        lointain::on_focus(&mut rt.state, false, &mut tx);
        assert!(!rt.state.nav_history.is_open() && rt.state.nav_history.pending_open.is_none());
        assert!(!rt.state.link_status.is_visible());
        assert!(!rt.state.copy_hint.is_active());
        assert!(rt.state.drag.is_none());
    }

    // 2. `Action::Settings` / `Action::History` run `Teardown::OpenNativePage`: quietly close
    //    Find (emitting `Command::StopFinding`), SiteInfo, and appearance picker.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let active = rt.state.b.current().active.unwrap();
        rt.update(|s, tx| lointain::find::open(s, tx));
        rt.state.bar.query = rune::TextEdit::new("find-me");
        rt.frame(1.0 / 60.0);
        rt.state.appearance.open = true;
        let before = replay.borrow().sent.len();
        rt.update(|s, tx| s.run(lointain_core::commands::Action::Settings, tx));
        assert!(rt.state.settings_active());
        assert!(!rt.state.bar.open && !rt.state.appearance.open && rt.state.site_info.is_none());
        assert!(
            replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::StopFinding(t) if *t == active.0)),
            "OpenNativePage must emit StopFinding when closing Find"
        );
    }

    // 3. `Action::ToggleSidebar` hiding sidebar runs `Teardown::SidebarHide`: clears SiteInfo,
    //    NavHistory, Renaming, CreatingSpace, appearance, and hover_preview.
    {
        let mut rt = focus_runtime();
        let sp = rt.state.b.active_space;
        let active = rt.state.b.current().active.unwrap();
        rt.state.renaming = Some((sp, rune::TextEdit::new("Personal")));
        rt.state.creating_space = Some(rune::TextEdit::new("Draft"));
        rt.state.appearance.open = true;
        rt.state.hover_preview.show_at(
            lointain::hover_preview::PreviewTarget::Tab(active),
            active,
            [10.0, 200.0, 200.0, 32.0],
        );
        rt.update(|s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx));
        assert!(!rt.state.sidebar);
        assert!(rt.state.renaming.is_none() && rt.state.creating_space.is_none());
        assert!(!rt.state.appearance.open && !rt.state.hover_preview.is_visible());
    }
}

#[test]
fn tab_menu_reanchors_beside_shifted_selection_row_after_inline_folder_commit() {
    let mut rt = main_runtime(|_| {}, STANDARD);
    let sp = rt.state.b.active_space;
    let tabs: Vec<_> = rt.state.b.current().tabs.iter().copied().take(3).collect();
    assert!(tabs.len() >= 2, "demo space needs >= 2 regular tabs");
    for &t in &tabs {
        rt.state.tab_selection.tabs.insert(t);
    }
    rt.state.tab_selection.space = Some(sp);

    rt.update(|s, tx| s.start_folder_from_selection(tx));
    rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Shifted");
    rt.frame(1.0 / 60.0);

    let key = format!("tab-{}", tabs[0].0);
    let before_rect = rect_of(&rt, &key).expect("selected tab rect before folder commit");
    let (x, y) = (before_rect[0] + before_rect[2] * 0.5, before_rect[1] + before_rect[3] * 0.5);
    rt.pointer_move(x, y);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(0.5);

    assert!(rt.state.folder_editor.is_none(), "folder editor committed on right-click");
    let after_rect = rect_of(&rt, &key).expect("selected tab rect after folder commit");
    assert!(
        (after_rect[0] - before_rect[0]).abs() > 1.0 || (after_rect[1] - before_rect[1]).abs() > 1.0,
        "folder commit must shift the tab row rect: before={:?} after={:?}",
        before_rect,
        after_rect,
    );
    let menu = rt.state.tab_menu.as_ref().expect("selection tab_menu open");
    assert_eq!(menu.target, lointain::tab_menu::MenuTarget::Selection);
    assert!(
        menu.anchor.iter().zip(after_rect).all(|(a, b)| (a - b).abs() <= 0.5),
        "TabMenu must re-anchor beside shifted row: menu.anchor={:?} after_rect={:?} (before={:?})",
        menu.anchor,
        after_rect,
        before_rect,
    );
}

// ---- Track B3: hooks beside the teardown table ---------------------------------------------------

/// `teardown_mask` covers the surfaces; these are the supporting pieces each trigger closes or
/// leaves by hand.
#[test]
fn teardown_triggers_close_the_appearance_picker_only_where_declared() {
    use lointain::surfaces::Teardown;
    for (trigger, closes) in [
        (Teardown::PeekDismiss, true),
        (Teardown::SpaceReorderStart, true),
        (Teardown::PageFocused, true),
        (Teardown::SidebarHide, true),
        (Teardown::SidebarBackgroundClick, true),
        (Teardown::OpenNativePage, true),
        (Teardown::WindowBlur, false),
        (Teardown::DragStart, false),
        (Teardown::SelectionClick, false),
        (Teardown::TabNavigate, false),
        (Teardown::NavHistoryJump, false),
        (Teardown::ForegroundTabOpened, false),
    ] {
        let mut rt = main_runtime(|_| {}, STANDARD);
        rt.state.appearance.open = true;
        rt.state.dismiss_for_teardown(trigger);
        assert_eq!(!rt.state.appearance.open, closes, "{trigger:?} and the appearance picker");
    }
}

#[test]
fn closing_a_tab_closes_the_link_preview_opened_from_it() {
    let (engine, replay) = Replay::shared(vec![]);
    let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
    let tab = rt.state.b.current().active.unwrap();
    rt.update(|s, tx| s.open_link_preview(Some(tab), "https://example.org/source", false, tx));
    let preview = rt.state.link_preview.as_ref().expect("preview open").key;
    let before = replay.borrow().sent.len();
    rt.update(|s, _| s.close(tab));
    assert!(rt.state.link_preview.is_none(), "the preview must not outlive its source tab");
    assert!(replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::CloseTab(k) if *k == preview)));
}

#[test]
fn switcher_cancels_when_its_space_is_no_longer_active_while_armed_or_visible() {
    for visible in [false, true] {
        let mut rt = main_runtime(|_| {}, STANDARD);
        rt.update(|s, tx| lointain::switcher::step(s, false, tx));
        if visible {
            rt.frame(0.0);
            rt.frame(0.25);
        }
        assert!(rt.state.switcher.is_active() && rt.state.switcher.is_visible() == visible);
        // Moved behind the switcher's back: the boundary teardown did not run.
        rt.state.b.new_space("Elsewhere");
        rt.update(|s, tx| {
            lointain::switcher::poll(s, 0.3, tx);
        });
        assert!(!rt.state.switcher.is_active(), "switcher (visible: {visible}) must not survive a Space change");
    }
}

#[test]
fn escape_on_the_bar_in_its_own_window_brings_the_main_window_back_to_the_kept_folder_field() {
    let (engine, replay) = Replay::shared(vec![]);
    let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
    let sp = rt.state.b.active_space;
    rt.state.b.create_folder(sp, "Work", Section::Regular, &[]).expect("seed Work folder");
    rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
    rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Work");
    rt.frame(1.0 / 60.0);
    rt.state.bar_inline = false;
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    assert!(rt.state.bar.open && rt.state.has_kept_folder_editor_in_active_space());
    let before = replay.borrow().sent.len();
    let esc = KeyEvent { key: Key::Escape, mods: Mods::default() };
    rt.update(|s, tx| assert!(lointain::bar::on_key(s, &esc, tx)));
    assert_eq!(rt.state.restore_focus, Some(("folder-editor-input".into(), false)));
    assert!(
        replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::FocusUi)),
        "the main window has to take the keys back from the bar's own window"
    );
}

#[test]
fn cancelling_a_confirmation_makes_the_active_page_before_giving_it_the_keys() {
    let (engine, replay) = Replay::shared(vec![]);
    let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
    rt.state.engine_live = true;
    let sp = rt.state.b.active_space;
    let active = rt.state.b.current().active.unwrap();
    rt.update(|s, tx| assert!(s.open_archive_space_popup(sp, None, tx)));
    let before = replay.borrow().sent.len();
    let esc = KeyEvent { key: Key::Escape, mods: Mods::default() };
    rt.update(|s, tx| assert!(lointain::bar::on_key(s, &esc, tx)));
    let r = replay.borrow();
    let sent = &r.sent[before..];
    let made = sent.iter().position(|c| matches!(c, Command::CreateTab { tab, .. } if *tab == active.0));
    let focused = sent.iter().position(|c| matches!(c, Command::FocusPage(t) if *t == active.0));
    assert!(made.is_some() && made < focused, "no page to focus until it is made: {sent:?}");
}

/// The kept draft takes the keys back only where its field is drawn and this window can focus it.
#[test]
fn closing_the_bar_gives_the_page_the_keys_when_the_kept_folder_field_is_not_drawn() {
    for (case, set) in [
        ("Downloads view over the tab list", (|s: &mut State, tx: &mut Tx| s.open_downloads_drawer(tx)) as fn(&mut State, &mut Tx)),
        ("peek in its own window", |s, _| {
            s.sidebar = false;
            s.peek.show_sticky();
            s.bar_inline = false;
        }),
    ] {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let sp = rt.state.b.active_space;
        let active = rt.state.b.current().active.unwrap();
        rt.state.b.create_folder(sp, "Work", Section::Regular, &[]).expect("seed Work folder");
        rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
        rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Work");
        rt.update(|s, tx| {
            s.commit_folder_editor(tx);
        });
        rt.update(set);
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        // Opening the bar may hide a peek; put the state under test back before closing it.
        rt.update(set);
        assert!(rt.state.bar.open && rt.state.folder_editor.is_some(), "{case}: precondition");
        rt.state.restore_focus = None;
        let before = replay.borrow().sent.len();
        let esc = KeyEvent { key: Key::Escape, mods: Mods::default() };
        rt.update(|s, tx| assert!(lointain::bar::on_key(s, &esc, tx)));
        assert_eq!(rt.state.restore_focus, None, "{case}: no focus queued for a field that cannot take it");
        assert!(
            replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::FocusPage(t) if *t == active.0)),
            "{case}: the page gets the keys back, as it does without a draft"
        );
    }
}

/// A draft left behind does not take the keys from a page that has had them since.
#[test]
fn a_kept_folder_draft_asks_for_the_keys_back_only_while_its_field_had_them_last() {
    let draft = |rt: &mut rune::Runtime<State>| {
        let sp = rt.state.b.active_space;
        rt.state.b.create_folder(sp, "Work", Section::Regular, &[]).expect("seed Work folder");
        rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
        rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Work");
        rt.update(|s, tx| {
            s.commit_folder_editor(tx);
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.has_kept_folder_editor_in_active_space(), "a fresh draft has the keys");
    };
    type Left = fn(&mut rune::Runtime<State>);
    let ways: [(&str, Left); 4] = [
        ("a press in the page", |rt| {
            rt.update(|s, _| {
                s.dismiss_for_teardown(lointain::surfaces::Teardown::PageFocused);
            });
        }),
        ("a new foreground tab from the page", |rt| {
            rt.update(|s, _| {
                s.dismiss_for_teardown(lointain::surfaces::Teardown::ForegroundTabOpened);
            });
        }),
        ("a tab switch", |rt| {
            let active = rt.state.b.current().active;
            let other = rt.state.b.current().ordered().find(|&t| Some(t) != active).expect("a second tab");
            rt.update(|s, _| s.select(other));
        }),
        ("an address run from the bar", |rt| {
            rt.update(|s, tx| s.open_bar(BarMode::Edit, tx));
            rt.state.bar.query = rune::TextEdit::new("https://example.org/next");
            let enter = KeyEvent { key: Key::Enter, mods: Mods::default() };
            rt.update(|s, tx| assert!(lointain::bar::on_key(s, &enter, tx)));
            assert!(!rt.state.bar.open);
        }),
    ];
    for (case, leave) in ways {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        draft(&mut rt);
        leave(&mut rt);
        assert!(rt.state.folder_editor.is_some(), "{case}: the draft stays");
        // The field is drawn again (and focuses itself) while the page still has the keys.
        for _ in 0..2 {
            rt.update(|s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx));
            rt.frame(1.0 / 60.0);
            rt.frame(1.0 / 60.0);
        }
        rt.update(|s, tx| s.open_downloads_drawer(tx));
        rt.frame(1.0 / 60.0);
        rt.update(|s, tx| s.close_downloads_drawer(tx));
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        let active = rt.state.b.current().active.unwrap();
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.state.restore_focus = None;
        let before = replay.borrow().sent.len();
        let esc = KeyEvent { key: Key::Escape, mods: Mods::default() };
        rt.update(|s, tx| assert!(lointain::bar::on_key(s, &esc, tx)));
        assert_eq!(rt.state.restore_focus, None, "{case}: the draft must not take the keys");
        assert!(
            replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::FocusPage(t) if *t == active.0)),
            "{case}: the page gets them back"
        );

        // Typing in the field gives it the claim again.
        rt.update(|_, tx| tx.focus("folder-editor-input", false));
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Text("s".into()));
        assert!(rt.state.has_kept_folder_editor_in_active_space(), "{case}: typed in, so it has the keys");
        // Asking for the same editor again also gives it the claim, without a focus change.
        rt.update(|s, _| {
            s.dismiss_for_teardown(lointain::surfaces::Teardown::PageFocused);
        });
        rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
        assert!(rt.state.has_kept_folder_editor_in_active_space(), "{case}: asked for again");
    }
}

#[test]
fn giving_the_keys_back_to_a_kept_folder_draft_scrolls_its_field_into_view() {
    let size = (1000.0, 560.0);
    let mut rt = main_runtime(
        |s| {
            for i in 0..40 {
                s.open_tab(&format!("https://example.org/{i}"));
            }
        },
        size,
    );
    let sp = rt.state.b.active_space;
    rt.state.b.create_folder(sp, "Work", Section::Regular, &[]).expect("seed Work folder");
    rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
    rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Work");
    rt.update(|s, tx| {
        s.commit_folder_editor(tx);
    });
    for _ in 0..30 {
        rt.frame(1.0 / 30.0);
    }
    let field_y = |rt: &rune::Runtime<State>| rect_of(rt, "folder-editor-input").map(|r| r[1]);
    rt.update(|_, tx| tx.scroll_into_view(format!("tab-{}", 1)));
    let tail = rt.state.b.current().active.unwrap();
    rt.update(|_, tx| tx.scroll_into_view(format!("tab-{}", tail.0)));
    for _ in 0..60 {
        rt.frame(1.0 / 30.0);
    }
    assert!(field_y(&rt).is_none_or(|y| y < 0.0 || y > size.1), "precondition: field scrolled away, at {:?}", field_y(&rt));
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    let esc = KeyEvent { key: Key::Escape, mods: Mods::default() };
    rt.update(|s, tx| assert!(lointain::bar::on_key(s, &esc, tx)));
    for _ in 0..60 {
        rt.frame(1.0 / 30.0);
    }
    assert!(field_y(&rt).is_some_and(|y| y >= 0.0 && y < size.1), "field has the keys on screen, at {:?}", field_y(&rt));
}

/// The agent's and the feedback cards are other places the keys go: once one has had them, the
/// draft stops asking.
#[test]
fn a_kept_folder_draft_gives_up_its_claim_when_the_agent_card_takes_the_keys() {
    let mut rt = run_scene("agent-pill", STANDARD, |_| {});
    let sp = rt.state.b.active_space;
    rt.state.b.create_folder(sp, "Work", Section::Regular, &[]).expect("seed Work folder");
    // Each way the card comes to have the keys: asked for, and its own window gaining focus.
    for (case, take) in [
        ("opened", (|s: &mut State, tx: &mut Tx| lointain::agent_pill::open(s, tx)) as fn(&mut State, &mut Tx)),
        ("its window focused", |s, tx| {
            lointain::agent_pill::on_focus(s, false, tx);
            lointain::agent_pill::open(s, tx);
            // The folder field is asked for again before the card's window is said to have the keys.
            s.start_folder_editor(None, Section::Regular, vec![], tx);
            assert!(s.has_kept_folder_editor_in_active_space(), "precondition: the draft holds the claim");
            lointain::agent_pill::on_focus(s, true, tx);
        }),
        ("the feedback card", |s, tx| s.run(lointain_core::commands::Action::Feedback, tx)),
    ] {
        rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
        rt.state.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Work");
        rt.update(|s, tx| {
            s.commit_folder_editor(tx);
        });
        assert!(rt.state.has_kept_folder_editor_in_active_space(), "{case}: a fresh draft has the keys");
        rt.update(take);
        assert!(rt.state.folder_editor.is_some(), "{case}: the draft stays");
        assert!(!rt.state.has_kept_folder_editor_in_active_space(), "{case}: the card has the keys now");
    }
}
