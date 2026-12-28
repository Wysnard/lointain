use super::*;

// ---- every way in: clicks, the toolbar, spaces, settings (from the sweep, verify/sweep.py) ---

/// Click the element drawing this text (its row takes the press).
fn click_text(rt: &mut Runtime<State>, t: &str) {
    let r = rt.elements().into_iter().find(|e| e.text.as_deref() == Some(t) && !e.exiting).unwrap_or_else(|| panic!("no text {t:?} on screen")).rect;
    click_rect(rt, r);
}

/// Clicking a tab's row picks it (its page is made then); its close button closes it and makes
/// the page of the tab that takes its place.
#[test]
fn clicking_a_tab_row_and_its_close_button() {
    let steps = with(started(4, NEXT), &[Command::CreateTab { tab: 3, url: format!("http://{HOME}"), jar: 0 }, Command::FocusPage(3)]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME, NEXT]));
    settle(&mut rt);
    click_key(&mut rt, "tab-3");
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    played_to_the_end(&replay, "click-row");

    let steps = with(started(4, NEXT), &[hold(4, 1), Command::CreateTab { tab: 3, url: format!("http://{HOME}"), jar: 0 }]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME, NEXT]));
    settle(&mut rt);
    click_label(&mut rt, "Close tab");
    settle(&mut rt);
    assert!(rt.state.b.tab(TabId(4)).is_none());
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    played_to_the_end(&replay, "click-close");
}

/// Next and previous tab, close, and reopen the closed tab, as keys.toml runs them.
#[test]
fn next_previous_close_and_reopen() {
    let (home, next) = (format!("http://{HOME}"), format!("http://{NEXT}"));
    let mut steps = with(started(4, NEXT), &[
        Command::CreateTab { tab: 3, url: home.clone(), jar: 0 },
        Command::FocusPage(3),
        Command::FocusPage(4),
        hold(4, 1),
    ]);
    steps.extend(busy_with(1, ""));
    let steps = with(steps, &[
        let_go(1),
        Command::CreateTab { tab: 5, url: next.clone(), jar: 0 },
        Command::FocusPage(5),
    ]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME, NEXT]));
    settle(&mut rt);
    shortcut(&mut rt, &replay, "tab.next");
    assert_eq!(rt.state.b.current().active, Some(TabId(3)), "next wraps to the first tab");
    shortcut(&mut rt, &replay, "tab.prev");
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    shortcut(&mut rt, &replay, "tab.close");
    shortcut(&mut rt, &replay, "tab.reopen");
    assert_eq!(rt.state.b.tab(TabId(5)).map(|t| t.url.as_str()), Some(next.as_str()), "the closed tab comes back");
    played_to_the_end(&replay, "next-prev-reopen");
}

/// The other space's tab gets its page when you go there: by its dot, from the bar, with the
/// next-space key, or when the space you are in is deleted.
#[test]
fn going_to_another_space_makes_its_page() {
    let work_tab = |s: &mut State| {
        let personal = s.b.active_space;
        let work = s.b.spaces.iter().find(|sp| sp.name == "Work").unwrap().id;
        s.b.new_tab(work, &format!("http://{NEXT}")).unwrap(); // tab 3, in Work
        s.b.new_tab(personal, &format!("http://{HOME}")).unwrap(); // tab 4, in Personal: active
    };
    // In Work's own cookie jar.
    let make_work = Command::CreateTab { tab: 3, url: format!("http://{NEXT}"), jar: 1 };
    for how in ["dot", "bar", "key", "delete"] {
        let more: Vec<Command> = match how {
            // Going there gives its page the keys (FocusPage 3).
            "dot" | "key" => vec![make_work.clone(), Command::FocusPage(3)],
            "bar" => vec![Command::ClosePopover, Command::FocusPage(4), make_work.clone(), Command::FocusPage(3)],
            // Deleting a space moves to the next without a switch: no focus handed over.
            // Personal's logins go with it (the original profile's cookies: jar 0).
            _ => vec![Command::ClosePopover, Command::FocusPage(4), Command::FocusUi, Command::CloseTab(4), Command::DropJar(0), make_work.clone()],
        };
        let (mut rt, replay) = app_with(with(started(4, HOME), &more), World::default(), work_tab);
        settle(&mut rt);
        match how {
            "dot" => click_label(&mut rt, "Space Work"),
            "bar" => {
                key(&mut rt, Key::Command('t'), true);
                for c in "work".chars() {
                    key(&mut rt, Key::Text(c.to_string()), false);
                }
                key(&mut rt, Key::Down, false);
                key(&mut rt, Key::Enter, false);
            }
            "key" => shortcut(&mut rt, &replay, "space.next"),
            _ => {
                run_from_bar(&mut rt, "delete this space");
                rt.click("confirm-primary");
            }
        }
        settle(&mut rt);
        assert_eq!(rt.state.b.current().name, "Work", "{how}");
        played_to_the_end(&replay, how);
    }
}

/// The New space button opens inline Space naming in the sidebar header and adds a space on Enter.
#[test]
fn the_new_space_button() {
    let mut steps = trace("open-page.jsonl");
    steps.push(Step::Sent(Command::FocusUi));
    let (mut rt, replay) = app(steps);
    open_from_bar(&mut rt, "www.gnu.org");
    click_label(&mut rt, "New space");
    assert!(rt.state.creating_space.is_some(), "footer + opens inline Space creation");
    assert_eq!(rt.state.b.spaces.len(), 2, "no phantom Space before commit");
    for c in "Research".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(rt.state.creating_space.is_none());
    assert_eq!(rt.state.b.spaces.len(), 3);
    assert_eq!(rt.state.b.current().name, "Research");
    played_to_the_end(&replay, "new-space");
}

/// Back, Forward and Reload from the toolbar, with the sidebar shown and hidden, against
/// Chromium's recorded answers (navigate.jsonl, as ⌘[ ⌘] ⌘R play it).
#[test]
fn the_toolbar_buttons_in_both_layouts() {
    for hidden in [false, true] {
        let (mut rt, replay) = app(trace("navigate.jsonl"));
        open_from_bar(&mut rt, HOME);
        key(&mut rt, Key::Command('l'), true);
        for c in NEXT.chars() {
            key(&mut rt, Key::Text(c.to_string()), false);
        }
        key(&mut rt, Key::Enter, false);
        settle(&mut rt);
        if hidden {
            click_label(&mut rt, "Hide sidebar");
            for _ in 0..60 {
                rt.frame(1.0 / 60.0);
            }
            assert!(!rt.state.sidebar);
        }
        click_label(&mut rt, "Back");
        assert_eq!(rt.state.b.tab(TabId(TAB)).map(|t| t.url.clone()), Some(format!("http://{HOME}")), "back, hidden={hidden}");
        click_label(&mut rt, "Forward");
        assert_eq!(rt.state.b.tab(TabId(TAB)).map(|t| t.url.clone()), Some(format!("http://{NEXT}")), "forward, hidden={hidden}");
        if hidden {
            click_label(&mut rt, "Show sidebar");
            for _ in 0..60 {
                rt.frame(1.0 / 60.0);
            }
            assert!(rt.state.sidebar);
        }
        click_label(&mut rt, "Reload");
        key(&mut rt, Key::Command('w'), true);
        settle(&mut rt);
        played_to_the_end(&replay, if hidden { "toolbar-hidden" } else { "toolbar" });
    }
}

/// An error while the sidebar is hidden still shows the persistent floating toast pill in full
/// and can be dismissed without disturbing the collapsed sidebar.
#[test]
fn a_notice_with_the_sidebar_hidden_shows_and_dismisses_in_full() {
    let (mut rt, replay) = after_open_page(&[], |_| {});
    key(&mut rt, Key::Command('s'), true);
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    assert!(!rt.state.sidebar);
    rt.update(|s, _| s.warn("Config could not be read"));
    settle(&mut rt);
    assert!(texts_in(&rt, "notice").iter().any(|t| t.contains("Config could not be read")), "error toast shown: {:?}", texts_in(&rt, "notice"));
    click_label(&mut rt, "Dismiss");
    assert!(rt.state.toast.is_empty(), "error toast dismissed");
    assert!(!rt.state.sidebar, "sidebar stays collapsed");
    played_to_the_end(&replay, "notice-pill");
}

/// The bar by every way in and out: the address pill (edit), the New tab row, the empty page's
/// Go anywhere field, a click on a result, Escape and the bar's own key.
#[test]
fn the_bar_opens_and_closes_every_way() {
    // The empty page: "Go anywhere", then a click on the first result.
    let (mut rt, replay) = app(trace("open-page.jsonl"));
    settle(&mut rt);
    click_text(&mut rt, "Go anywhere");
    assert!(rt.state.bar.open);
    for c in "www.gnu.org".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    click_key(&mut rt, "result-0");
    played_to_the_end(&replay, "bar-click");
    assert_eq!(rt.state.b.tab(TabId(TAB)).map(|t| t.title.as_str()), Some(TITLE));

    // Then: the address pill opens the bar on the address; Escape closes it.
    let (mut rt, replay) = after_open_page(&[Command::ClosePopover, Command::FocusPage(TAB), Command::ClosePopover, Command::FocusPage(TAB), Command::ClosePopover, Command::FocusPage(TAB)], |_| {});
    click_text(&mut rt, "gnu.org");
    assert!(rt.state.bar.open && rt.state.bar.mode == lointain::state::BarMode::Edit, "the pill edits the address");
    key(&mut rt, Key::Escape, false);
    assert!(!rt.state.bar.open, "Escape closes it");
    click_text(&mut rt, "New tab");
    assert!(rt.state.bar.open && rt.state.bar.mode == lointain::state::BarMode::NewTab);
    key(&mut rt, Key::Command('t'), true);
    assert!(!rt.state.bar.open, "the bar's own key closes it");
    key(&mut rt, Key::Command('t'), true);
    key(&mut rt, Key::Escape, false);
    played_to_the_end(&replay, "bar-ways");
}

/// The empty page offers recent pages; a click opens one.
#[test]
fn a_recent_page_on_the_empty_page_opens() {
    let steps = vec![Step::Got(Event::Ready), Step::Sent(Command::SetColorScheme(None)), Step::Sent(Command::CreateTab { tab: 3, url: format!("http://{HOME}"), jar: 0 }), Step::Sent(Command::FocusPage(3))];
    let (mut rt, replay) = app_with(steps, World::default(), |s| {
        let mut store = lointain::history_store::HistoryStore::in_memory(&[]);
        store.add_visit(&format!("http://{HOME}"), "Lointain test home", 1, lointain_core::JarId::ORIGINAL);
        s.use_history(store);
    });
    settle(&mut rt);
    click_text(&mut rt, "Lointain test home");
    assert!(rt.state.b.tab(TabId(3)).is_some());
    played_to_the_end(&replay, "recent");
}

/// A pinned tab's tile picks it.
#[test]
fn a_pinned_tile_picks_its_tab() {
    let steps = with(started(4, NEXT), &[Command::CreateTab { tab: 3, url: format!("http://{HOME}"), jar: 0 }, Command::FocusPage(3)]);
    let (mut rt, replay) = app_with(steps, World::default(), |s| {
        session(&[HOME, NEXT])(s);
        s.b.pin(TabId(3)).unwrap();
        let _ = s.b.select_tab(TabId(4));
    });
    settle(&mut rt);
    click_key(&mut rt, "pin-3");
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    played_to_the_end(&replay, "pinned");
}

/// Settings reach the engine: at start (download folder, popup side, corners, popup look), on
/// Ready (take back the link handler), and a config change applies the page scheme.
#[test]
fn settings_reach_the_engine() {
    let steps = then_sent("open-page.jsonl", &[Command::SetColorScheme(Some(true))]);
    let (mut rt, replay) = app_with(steps, World::default(), |s| {
        s.apply_config();
        s.apply_theme();
    });
    open_from_bar(&mut rt, "www.gnu.org");
    {
        let r = replay.borrow();
        let has = |f: &dyn Fn(&Host) -> bool| r.host.iter().any(f);
        assert!(has(&|h| matches!(h, Host::DownloadDir(_))), "download folder");
        assert!(has(&|h| matches!(h, Host::PopoverLeft(false))), "popup side");
        assert!(has(&|h| matches!(h, Host::CornerRadius(_))), "page corners");
        assert!(has(&|h| matches!(h, Host::PopoverLook(_))), "popup look");
        assert!(has(&|h| matches!(h, Host::ListenForUrls)), "the link handler, taken back on Ready");
        let parent = r.host.iter().position(|h| matches!(h, Host::ParentFromKeyWindowOnce));
        let show = r.host.iter().position(|h| matches!(h, Host::Show(..)));
        assert!(parent.is_some() && parent < show, "page windows learn their parent before the first is shown");
    }
    rt.update(|s, _| {
        s.config.pages.scheme = "dark".into();
        s.apply_config();
    });
    played_to_the_end(&replay, "settings");
}

/// The palette button opens the appearance panel; picking a swatch, using the inline `#` custom
/// colour picker (including swatch preview while open, two-step Escape, and Apply), and picking a
/// transparency level apply cleanly, persist, and stay inside the sidebar.
#[test]
fn the_palette_button_opens_appearance_panel_and_applies_choices() {
    let dir = config_dir("appearance-panel");
    let (mut rt, replay) = app_in(
        &dir,
        vec![
            Step::Got(Event::Ready),
            Step::Sent(Command::SetColorScheme(None)),
        ],
    );
    settle(&mut rt);
    assert!(!rt.state.appearance_open);
    click_key(&mut rt, "appearance-button");
    settle(&mut rt);
    assert!(rt.state.appearance_open, "palette button opens the appearance panel");

    // Every child inside the appearance panel stays inside the panel and the sidebar.
    let panel = rt.elements().into_iter().find(|e| e.path.ends_with("/appearance") && !e.exiting).expect("appearance panel rendered").rect;
    for el in rt.elements().into_iter().filter(|e| e.path.contains("/appearance/") && !e.exiting) {
        assert!(
            el.rect[0] >= panel[0] - 0.5 && el.rect[0] + el.rect[2] <= panel[0] + panel[2] + 0.5,
            "element {} {:?} overflows panel {:?}",
            el.path,
            el.rect,
            panel
        );
    }

    // Clicking a palette swatch while the custom picker is closed applies it directly.
    click_key(&mut rt, "swatch-2");
    settle(&mut rt);
    assert_eq!(rt.state.b.current().hue, 2);
    assert_eq!(rt.state.b.current().color, None);

    // Clicking `#` opens the inline custom colour picker without opening the command bar;
    // clicking a preset while open stays open & previews transiently; Escape cancels the draft
    // and keeps the panel open.
    click_key(&mut rt, "swatch-own");
    settle(&mut rt);
    assert!(rt.state.appearance_open, "appearance panel stays open");
    assert!(rt.state.appearance.open, "clicking # toggles the inline custom colour picker");
    assert!(!rt.state.bar.open, "inline custom picker does not open the command bar");
    click_key(&mut rt, "swatch-0");
    settle(&mut rt);
    assert!(rt.state.appearance.open, "clicking a swatch while open keeps picker open");
    assert_eq!(rt.state.appearance.picked.typed.text, "#8FB3E6");
    assert_eq!(rt.state.b.current().hue, 2, "preview does not mutate persisted space colour");
    assert_eq!(rt.state.b.current().color, None);
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(!rt.state.appearance.open, "first Escape closes the inline custom picker");
    assert!(rt.state.appearance_open, "first Escape keeps the appearance panel open");
    assert_eq!(rt.state.b.current().hue, 2);
    assert_eq!(rt.state.b.current().color, None);

    // Clicking `#` again, typing a hex code in the inline field, and pressing Enter commits it
    // while keeping the appearance panel open.
    click_key(&mut rt, "swatch-own");
    settle(&mut rt);
    click_key(&mut rt, "appearance-hex-input");
    settle(&mut rt);
    rt.update(|s, _| s.appearance.picked.typed = rune::TextEdit::new("#f2a65a"));
    rt.update(|s, _| s.appearance.picked.follow_typed());
    settle(&mut rt);
    click_key(&mut rt, "appearance-apply");
    settle(&mut rt);
    assert_eq!(rt.state.b.current().color.as_deref(), Some("#F2A65A"));
    assert!(!rt.state.appearance.open, "Apply closes the inline custom picker");
    assert!(rt.state.appearance_open, "committing a custom colour keeps the appearance panel open");

    // Click a transparency segment in the panel: updates state and persists to config.toml.
    click_key(&mut rt, "glass-high");
    settle(&mut rt);
    let saved = std::fs::read_to_string(dir.join("config.toml")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(rt.state.config.transparency, "high");
    assert_eq!(rt.state.glass(), 0.65);
    assert!(saved.lines().any(|l| l.trim() == "transparency = \"high\""), "saved in config.toml: {saved}");

    // Clicking the palette button again closes the panel, and Escape closes it when open.
    click_key(&mut rt, "appearance-button");
    settle(&mut rt);
    assert!(!rt.state.appearance_open);
    click_key(&mut rt, "appearance-button");
    settle(&mut rt);
    assert!(rt.state.appearance_open);
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(!rt.state.appearance_open, "Escape closes the appearance panel");

    // Running "Colour and transparency" while the sidebar is hidden reveals the sidebar and opens
    // the panel; pressing Escape closes the panel and restores the hidden sidebar.
    rt.update(|s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx));
    settle(&mut rt);
    assert!(!rt.state.sidebar);
    rt.update(|s, tx| s.run(lointain_core::commands::Action::Appearance, tx));
    settle(&mut rt);
    assert!(rt.state.sidebar, "Appearance command reveals a hidden sidebar");
    assert!(rt.state.appearance_open, "Appearance command opens the panel");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(!rt.state.appearance_open, "Escape closes the panel");
    assert!(!rt.state.sidebar, "Escape restores the hidden sidebar");
    played_to_the_end(&replay, "appearance-panel");
}

/// Clicking a tab, opening the bar, or clicking back into the page dismisses the appearance panel.
#[test]
fn appearance_panel_closes_when_returning_to_browsing() {
    let (mut rt, replay) = after_open_page(&[Command::ClosePopover, Command::FocusPage(TAB), Command::FocusPage(TAB)], |_| {});
    replay.borrow_mut().world.key_page = Some(TAB);
    click_key(&mut rt, "appearance-button");
    settle(&mut rt);
    assert!(rt.state.appearance_open);

    // Opening the command bar dismisses the panel.
    key(&mut rt, Key::Command('t'), true);
    settle(&mut rt);
    assert!(!rt.state.appearance_open, "opening the bar dismisses the panel");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);

    // Selecting a tab dismisses the panel.
    click_key(&mut rt, "appearance-button");
    settle(&mut rt);
    assert!(rt.state.appearance_open);
    rt.update(|s, _| s.select(lointain_core::TabId(TAB)));
    settle(&mut rt);
    assert!(!rt.state.appearance_open, "selecting a tab dismisses the panel");

    // Clicking the page (PageFocused while page is key) dismisses the panel.
    click_key(&mut rt, "appearance-button");
    settle(&mut rt);
    assert!(rt.state.appearance_open);
    replay.borrow_mut().deliver(Event::PageFocused(TAB));
    settle(&mut rt);
    assert!(!rt.state.appearance_open, "focusing the page dismisses the panel");
    played_to_the_end(&replay, "appearance-dismiss");
}

/// A failed download offers Try again; more downloads than fit offer Show all (opening the
/// in-place Downloads sidebar without leaving the active web page).
#[test]
fn download_try_again_and_show_all() {
    use lointain_engine::{Download, DownloadState};
    let url = "https://www.gnu.org/report.zip".to_string();
    let (mut rt, replay) = after_open_page(&[Command::StartDownload { tab: TAB, url: url.clone() }], |_| {});
    let d = |id: u32, state| Download { id, name: format!("file {id}.zip"), path: format!("/tmp/file {id}.zip"), received: 10, total: 10, speed: 0, state, url: url.clone(), private: false };
    deliver(&mut rt, &replay, Event::Download(d(1, DownloadState::Failed)));
    click_text(&mut rt, "Retry");
    for i in 2..12 {
        replay.borrow_mut().deliver(Event::Download(d(i, DownloadState::Done)));
    }
    settle(&mut rt);
    let more = texts(&rt).into_iter().find(|t| t.starts_with("Show all downloads (")).expect("a Show all row");
    click_text(&mut rt, &more);
    assert!(rt.state.downloads_drawer.open, "Show all opens the in-place Downloads sidebar");
    assert_eq!(rt.state.b.current().active, Some(TabId(TAB)), "active website stays visible");
    played_to_the_end(&replay, "downloads");
}

/// On a compact window where the sidebar shows the 44pt Downloads summary card (no grouped header),
/// clicking the card opens the full in-place Downloads drawer without leaving the active web page.
#[test]
fn compact_downloads_card_opens_drawer() {
    use lointain::extensions::Extension;
    use lointain_engine::{Download, DownloadState};
    let url = "https://www.gnu.org/archive.zip".to_string();
    let (mut rt, replay) = after_open_page(&[], |s| {
        for i in 0..4 {
            s.extensions.push(Extension {
                id: format!("{i:0>32}"),
                name: format!("Ext {i}"),
                page: Some("popup.html".into()),
                popup: true,
                icon: None,
            });
        }
    });
    rt.set_viewport((720.0, 480.0), 1.0);
    settle(&mut rt);
    let d = |id: u32, received: i64, state| Download {
        id,
        name: format!("bundle-{id}.zip"),
        path: format!("/tmp/bundle-{id}.zip"),
        received,
        total: 100_000_000,
        speed: 4_000_000,
        state,
        url: url.clone(),
        private: false,
    };
    deliver(&mut rt, &replay, Event::Download(d(1, 100_000_000, DownloadState::Done)));
    deliver(&mut rt, &replay, Event::Download(d(2, 42_000_000, DownloadState::Going)));
    let els = rt.elements();
    assert!(
        els.iter().all(|e| e.key.as_deref() != Some("downloads-head") || e.exiting),
        "compact 720x480 sidebar with extension tiles must collapse Downloads to the compact card"
    );
    assert!(
        els.iter().any(|e| e.key.as_deref() == Some("downloads-panel") && !e.exiting && e.role == "button"),
        "compact Downloads card button must be visible"
    );
    click_key(&mut rt, "downloads-panel");
    assert!(rt.state.downloads_drawer.open, "clicking compact Downloads card opens the Downloads drawer");
    assert_eq!(rt.state.b.current().active, Some(TabId(TAB)), "active website stays visible");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(!rt.state.downloads_drawer.open, "Escape closes the Downloads drawer back to tabs");
    played_to_the_end(&replay, "compact-downloads-card");
}

/// An extension's options page opens as a tab (from the bar and from its toolbar button); a
/// popup Chromium refuses opens as a tab instead; keys.toml's extension.popup opens the popup.
#[test]
fn extension_buttons_options_and_a_refused_popup() {
    use lointain::extensions::Extension;
    let opts = Extension { id: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(), name: "Opts".into(), page: Some("options.html".into()), popup: false, icon: None };
    let pop = Extension { id: "abcdefghijklmnopabcdefghijklmnop".into(), name: "Hello Popup".into(), page: Some("popup.html".into()), popup: true, icon: None };
    let opts_url = format!("chrome-extension://{}/options.html", opts.id);
    let pop_url = format!("chrome-extension://{}/popup.html", pop.id);

    // Options page, from its sidebar tile, then from the bar (reuses the already-open tab).
    let o = opts.clone();
    let (mut rt, replay) = after_open_page(
        &[
            Command::CreateTab { tab: 4, url: opts_url.clone(), jar: 0 },
            Command::FocusPage(4),
            Command::ClosePopover,
            Command::FocusPage(4),
            Command::FocusPage(4),
        ],
        move |s| s.extensions = vec![o],
    );
    click_label(&mut rt, "Opts");
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    run_from_bar(&mut rt, "opts");
    assert_eq!(rt.state.b.current().active, Some(TabId(4)), "reuses open extension tab instead of duplicating");
    played_to_the_end(&replay, "ext-options");

    // A popup Chromium refuses opens as a tab; the keys.toml command tries the popup.
    let p = pop.clone();
    let (mut rt, replay) = app_with(
        then_sent("open-page.jsonl", &[Command::OpenPopover { tab: TAB, url: pop_url.clone() }, Command::CreateTab { tab: 4, url: pop_url.clone(), jar: 0 }, Command::FocusPage(4)]),
        World { popover_opens: false, ..World::default() },
        move |s| s.extensions = vec![p],
    );
    open_from_bar(&mut rt, "www.gnu.org");
    shortcut(&mut rt, &replay, "extension.popup");
    assert_eq!(rt.state.popover, None, "refused: not marked open");
    assert!(rt.state.b.tab(TabId(4)).is_some(), "opened as a tab instead");
    played_to_the_end(&replay, "ext-refused");
}

/// Chromium's own pages from the bar each open in a tab, except its extension manager: Manage
/// extensions and Load unpacked open Settings → Extensions, whose changes go through Chromium's
/// manager page loaded hidden (`CreateTab` of `engine::MANAGER`, never focused or shown).
/// Downloads opens in-place in the sidebar.
#[test]
fn chromium_pages_from_the_bar() {
    let manager = Command::CreateTab { tab: lointain_engine::MANAGER, url: lointain_core::ext_manage::MANAGER_URL.into(), jar: 0 };
    let more = vec![
        // Manage extensions: Settings, and Chromium's manager page asked for, hidden.
        Command::ClosePopover,
        Command::FocusPage(TAB),
        Command::ClosePopover,
        Command::FocusUi,
        manager.clone(),
        // Load unpacked: the same Settings tab, already on screen.
        Command::ClosePopover,
        Command::FocusUi,
        Command::FocusUi,
        // Passwords and privacy: Chromium's page, in a tab.
        Command::ClosePopover,
        Command::FocusUi,
        Command::CreateTab { tab: 5, url: "chrome://settings".into(), jar: 0 },
        Command::FocusPage(5),
        Command::ClosePopover,
        Command::FocusPage(5),
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    run_from_bar(&mut rt, "manage extensions");
    let settings = rt.state.b.current().active.unwrap();
    assert!(rt.state.is_settings_tab(settings) && rt.state.settings.section == lointain::settings::Section::Extensions, "Manage extensions: Settings → Extensions");
    run_from_bar(&mut rt, "load unpacked extension");
    assert_eq!(rt.state.b.current().active, Some(settings), "Load unpacked: the same Settings tab");
    assert!(rt.state.b.tabs.values().all(|t| !lointain_core::url::is_extensions(&t.url)), "no tab shows Chromium's manager");
    run_from_bar(&mut rt, "passwords and privacy");
    run_from_bar(&mut rt, "downloads");
    assert!(rt.state.downloads_drawer.open, "Downloads command opens in-place sidebar");
    assert_eq!(rt.state.b.current().active, Some(TabId(5)), "website stays visible");
    assert!(!replay.borrow().sent.iter().any(|c| matches!(c, Command::FocusPage(k) if *k == lointain_engine::MANAGER)), "the manager page never takes focus");
    played_to_the_end(&replay, "chrome-pages");
}

/// ⌘L with no tab open: the typed address opens a tab (the same commands as ⌘T).
#[test]
fn edit_with_no_tab_opens_one() {
    let (mut rt, replay) = app(trace("open-page.jsonl"));
    settle(&mut rt);
    key(&mut rt, Key::Command('l'), true);
    for c in "www.gnu.org".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    played_to_the_end(&replay, "edit-no-tab");
    assert_eq!(rt.state.b.tab(TabId(TAB)).map(|t| t.title.as_str()), Some(TITLE));
}

/// A tab picked from the bar's results.
#[test]
fn a_tab_picked_from_the_bar() {
    let steps = with(started(4, NEXT), &[Command::ClosePopover, Command::FocusPage(4), Command::CreateTab { tab: 3, url: format!("http://{HOME}"), jar: 0 }, Command::FocusPage(3)]);
    let (mut rt, replay) = app_with(steps, World::default(), |s| {
        session(&[HOME, NEXT])(s);
        s.b.tab_mut(TabId(3)).unwrap().title = "Lointain test home".into();
    });
    settle(&mut rt);
    key(&mut rt, Key::Command('t'), true);
    for c in "lointain test home".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Down, false);
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(3)), "the bar switched to the open tab instead of opening another");
    played_to_the_end(&replay, "bar-tab");
}

/// More extensions than fit: the dock's Next chevron brings the hidden ones in, and
/// moving the open popup's button out of view closes the popup (it would point at nothing).
#[test]
fn the_dock_scrolls_to_hidden_extensions() {
    use lointain::extensions::Extension;
    let exts: Vec<Extension> = (0..12).map(|i| Extension { id: format!("{:a<32}", i), name: format!("Ext {i}"), page: Some("popup.html".into()), popup: true, icon: None }).collect();
    let first = exts[0].id.clone();
    let last = exts[11].id.clone();
    let url = format!("chrome-extension://{first}/popup.html");
    let (mut rt, replay) = after_open_page(&[Command::OpenPopover { tab: TAB, url }, Command::ClosePopover], move |s| s.extensions = exts);
    // Out of view, a button is only there to slide in: nothing reaches it.
    let in_view = |rt: &Runtime<State>, id: &str| {
        let key = format!("ext-{id}");
        rt.elements().iter().any(|e| !e.exiting && !e.inert && e.key.as_deref() == Some(key.as_str()))
    };
    assert!(!in_view(&rt, &last), "the 12th starts out of view");
    assert!(rt.presented("ext-more").is_none(), "no +N tile");
    click_key(&mut rt, &format!("ext-{first}"));
    assert_eq!(rt.state.popover.as_deref(), Some(first.as_str()));
    click_key(&mut rt, "ext-dock-next");
    // Until the row has slid all the way.
    (0..3).for_each(|_| settle(&mut rt));
    assert!(in_view(&rt, &last), "the 12th is reachable");
    assert!(!in_view(&rt, &first));
    assert_eq!(rt.state.popover, None, "the popup closed when its button left the dock");
    played_to_the_end(&replay, "ext-dock-scroll");
}

/// Default tab-first extension flow: clicking Bitwarden's sidebar tile opens its extension page
/// as a full tab, clicking it again or picking it from the command bar reuses that tab without
/// duplicates, ⌘1–9 / ⌃Tab skip the tile-owned tab, hover × closes it, and Private browsing
/// hides extension tiles and commands.
#[test]
fn extension_tile_and_bar_open_tab_and_reuse_without_duplicates() {
    use lointain::extensions::Extension;
    let id = "nngceckbapebfimnlniiiahkandclblb";
    let bw_url = format!("chrome-extension://{id}/popup/index.html");
    let bw = Extension {
        id: id.into(),
        name: "Bitwarden Password Manager".into(),
        page: Some("popup/index.html".into()),
        popup: true,
        icon: None,
    };
    let more = [
        // 0. Default ("popover") mode: clicking the tile opens the Arc-style popup over tab 3,
        //    and clicking it again closes the popup.
        Command::OpenPopover { tab: TAB, url: bw_url.clone() },
        Command::ClosePopover,
        // 1. In "tab" mode: click Bitwarden tile -> opens tab 4 and focuses it.
        Command::CreateTab { tab: 4, url: bw_url.clone(), jar: 0 },
        Command::FocusPage(4),
        // 2. Switch back to page tab 3.
        Command::FocusPage(TAB),
        // 3. Click Bitwarden tile again -> reuses tab 4 (no CreateTab!).
        Command::FocusPage(4),
        // 4. Switch back to page tab 3, open bar, type "bit", press Enter -> reuses tab 4.
        Command::FocusPage(TAB),
        Command::ClosePopover,
        Command::FocusPage(TAB),
        Command::FocusPage(4),
        // 5. Hover tile and click its close × button -> closes tab 4 and focuses tab 3.
        hold(4, 1),
        // 6. Enter Private space -> extension tiles are hidden.
        Command::FocusUi,
    ];
    let (mut rt, replay) = after_open_page(&more, move |s| s.extensions = vec![bw]);

    // Default ("popover") mode opens a floating popup over the active page, not a new tab.
    let (tile, _) = rt.presented(&format!("ext-{id}")).unwrap();
    click_key(&mut rt, &format!("ext-{id}"));
    let anchor = lointain_engine::PopoverTile { rect: tile.map(f64::from), on_right: false, reduced_motion: false };
    assert!(replay.borrow().host.contains(&Host::PopoverTile(anchor)));
    assert_eq!(rt.state.popover.as_deref(), Some(id), "default mode opens Arc-style popup over page");
    assert_eq!(rt.state.b.current().active, Some(TabId(TAB)));
    click_key(&mut rt, &format!("ext-{id}"));
    assert_eq!(rt.state.popover, None, "second click closes the popup");

    // Switch to "tab" mode: click the Phi-style sidebar tile -> opens tab 4 and reuses it.
    rt.update(|s, _| s.config.sidebar.extension_open = "tab".into());
    click_key(&mut rt, &format!("ext-{id}"));
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    assert_eq!(rt.state.b.tab(TabId(4)).map(|t| t.url.as_str()), Some(bw_url.as_str()));
    assert_eq!(rt.state.popover, None, "tab mode opens full tab, not popover");

    // Switch back to the web page, then click the tile again: reuses tab 4.
    rt.update(|s, _| s.select(TabId(TAB)));
    settle(&mut rt);
    let count_before = rt.state.b.tabs.len();
    click_key(&mut rt, &format!("ext-{id}"));
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    assert_eq!(rt.state.b.tabs.len(), count_before, "reusing must not create duplicate tabs");

    // Switch back to web page, type "bit" in command bar: Bitwarden ranks #1 and reuses tab 4.
    rt.update(|s, _| s.select(TabId(TAB)));
    settle(&mut rt);
    run_from_bar(&mut rt, "bit");
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    assert_eq!(rt.state.b.tabs.len(), count_before, "command bar also reuses open extension tab");

    // A middle click on the Bitwarden button closes tab 4 cleanly, as on a tab row.
    let ([x, y, w, h], _) = rt.presented(&format!("ext-{id}")).expect("Bitwarden's dock button");
    rt.button_down(x + w / 2.0, y + h / 2.0, rune::PointerButton::Middle);
    rt.button_up(x + w / 2.0, y + h / 2.0, rune::PointerButton::Middle);
    settle(&mut rt);
    assert!(rt.state.b.tab(TabId(4)).is_none(), "a middle click closed the extension tab");
    assert_eq!(rt.state.b.current().active, Some(TabId(TAB)));

    // In Private browsing, extension tiles are hidden cleanly.
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    assert!(rt.presented(&format!("ext-{id}")).is_none(), "private browsing hides extension tiles");

    played_to_the_end(&replay, "ext-tab-reuse");
}

/// Covers the remaining extension action sites for seam-sweep:
/// collapsed-strip buttons + overflow `+N`, Settings extension row click, options-only extension
/// in popover mode, closing an open popover when opening a tab, and stale `ext:` command fallback.
#[test]
fn extension_strip_settings_and_edge_paths_reach_the_engine() {
    use lointain::extensions::Extension;
    let exts: Vec<Extension> = (0..6)
        .map(|i| Extension {
            id: format!("{:a<32}", i),
            name: format!("Ext {i}"),
            page: Some(if i == 1 { "options.html".into() } else { "popup.html".into() }),
            popup: i != 1,
            icon: None,
        })
        .collect();
    let id0 = exts[0].id.clone();
    let id1 = exts[1].id.clone();
    let url0 = format!("chrome-extension://{id0}/popup.html");
    let url1 = format!("chrome-extension://{id1}/options.html");
    let stale_url = "chrome-extension://zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz/popup.html".to_string();

    let more = [
        // 1. Collapsed strip click on ext 0 -> opens tab 4.
        Command::CreateTab { tab: 4, url: url0.clone(), jar: 0 },
        Command::FocusPage(4),
        // 2. Collapsed strip "+3" -> opens bar (ClosePopover) in Extensions scope.
        Command::ClosePopover,
        // 3. Close bar -> FocusPage(4).
        Command::FocusPage(4),
        // 4. Open Settings -> ClosePopover + FocusUi; click Ext 1 row in Settings -> opens tab 6 (tab 5 is Settings).
        Command::ClosePopover,
        Command::FocusUi,
        Command::CreateTab { tab: 6, url: url1.clone(), jar: 0 },
        Command::FocusPage(6),
        // 5. Popover mode on options-only Ext 1 -> reuses tab 6 (FocusPage(6)).
        Command::FocusPage(6),
        // 6. Tab mode with an active popover open -> closes popover first, then focuses tab 4.
        Command::ClosePopover,
        Command::FocusPage(4),
        // 7. Uninstalled `ext:` command id fallback -> opens tab 7 directly.
        Command::CreateTab { tab: 7, url: stale_url.clone(), jar: 0 },
        Command::FocusPage(7),
    ];
    let (mut rt, replay) = after_open_page(&more, move |s| {
        s.extensions = exts;
        s.config.sidebar.extension_open = "tab".into();
        s.sidebar = false;
        s.sidebar_shown = 0.0;
    });

    // 1. Click collapsed-strip button for Ext 0.
    click_key(&mut rt, &format!("ext-strip-{id0}"));
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));

    // 2. Click collapsed-strip overflow "+3".
    click_key(&mut rt, "ext-strip-more");
    assert!(
        rt.state.bar.open
            && rt.state.bar.scope == Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::Extensions))
    );
    key(&mut rt, Key::Escape, false);
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(!rt.state.bar.open, "second Escape closes the bar after popping scope");

    // 3. Open Settings -> Extensions and click Ext 1 row.
    rt.update(|s, _| s.open_settings_section(lointain::settings::Section::Extensions));
    settle(&mut rt);
    rt.click(&format!("settings-ext-{id1}"));
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(6)));

    // 4. Options-only extension in popover mode falls back to open_or_focus_tab.
    rt.update(|s, _| {
        s.config.sidebar.extension_open = "popover".into();
        lointain::extensions::open(s, &id1);
    });
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(6)));

    // 5. Tab mode with an active popover closes the popover before focusing the tab.
    rt.update(|s, _| {
        s.config.sidebar.extension_open = "tab".into();
        s.popover = Some(id0.clone());
        lointain::extensions::open(s, &id0);
    });
    settle(&mut rt);
    assert_eq!(rt.state.popover, None);
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));

    // 6. Stale `ext:` command whose extension is no longer installed falls back to open_tab.
    rt.update(|s, _| {
        assert!(lointain::extensions::run(s, &format!("ext:{stale_url}")));
    });
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(7)));

    played_to_the_end(&replay, "ext-strip-settings-edges");
}

/// A mod's command opens a page and runs a search, each in a new tab.
#[test]
fn a_mod_opens_and_searches() {
    let dir = std::env::temp_dir().join(format!("lointain-replay-mods-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.luau"), "lointain.command({ id = \"go\", title = \"Zebra go\", keywords = \"zebra\" }, function()\n  lointain.open(\"127.0.0.1:47183/next.html\")\n  lointain.search(\"lointain\")\nend)\n").unwrap();
    let mods = lointain::mods::Mods::load(&dir);
    let search = lointain_core::url::search_url(&Config::default().search.url, "lointain");
    let more = [Command::ClosePopover, Command::FocusPage(TAB), Command::CreateTab { tab: 4, url: format!("http://{NEXT}"), jar: 0 }, Command::FocusPage(4), Command::CreateTab { tab: 5, url: search, jar: 0 }, Command::FocusPage(5)];
    let (mut rt, replay) = after_open_page(&more, move |s| {
        s.mod_commands = mods.commands();
        s.mods = mods;
    });
    run_from_bar(&mut rt, "zebra go");
    let _ = std::fs::remove_dir_all(&dir);
    played_to_the_end(&replay, "mod");
}

/// An address nothing answers, as real Chromium answers it (failed-load.jsonl): the tab is
/// marked as not loaded.
#[test]
fn a_failed_load_from_chromium_is_marked() {
    let (mut rt, replay) = app(trace("failed-load.jsonl"));
    open_from_bar(&mut rt, HOME);
    key(&mut rt, Key::Command('l'), true);
    for c in "127.0.0.1:47184/nothing.html".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    played_to_the_end(&replay, "failed-load");
    assert!(rt.state.failed.contains(&TabId(TAB)), "Chromium's failed load marks the tab");
    assert!(!rt.state.history.iter().any(|h| h.url.contains("nothing.html")), "and is no visit: {:?}", rt.state.history);
    assert!(rt.elements().iter().any(|e| e.label.as_deref().is_some_and(|l| l.ends_with("(did not load)"))), "the row says it did not load");
}

/// A click outside the bar closes it (its scrim and its modal both do: see the sweep marks in
/// bar.rs).
#[test]
fn a_click_outside_closes_the_bar() {
    let (mut rt, replay) = after_open_page(&[Command::ClosePopover, Command::FocusPage(TAB)], |_| {});
    key(&mut rt, Key::Command('t'), true);
    assert!(rt.state.bar.open);
    click_rect(&mut rt, [1200.0, 780.0, 10.0, 10.0]);
    assert!(!rt.state.bar.open, "a click outside closed the bar");
    played_to_the_end(&replay, "click-outside");
}
