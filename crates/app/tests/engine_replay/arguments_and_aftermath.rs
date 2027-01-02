use lointain_engine::tab_page;
use super::*;

// ---- The call is made, but in the wrong case or with the wrong argument ---------------------

/// Chromium's `Loaded` clears a tab's "did not load" mark.
#[test]
fn a_page_that_loads_after_failing_is_no_longer_marked() {
    let (mut rt, replay) = after_open_page(&[], |_| {});
    deliver(&mut rt, &replay, Event::LoadFailed(tab_page(TAB), "https://www.gnu.org/".into()));
    assert!(rt.state.is_failed(TabId(TAB)));
    deliver(&mut rt, &replay, Event::Loaded(tab_page(TAB)));
    assert!(!rt.state.is_failed(TabId(TAB)), "Loaded clears the mark");
    played_to_the_end(&replay, "loaded");
}

/// A crash in a tab you are not on marks it and stops its spinner, but says nothing over the
/// page you are on.
#[test]
fn a_crash_in_a_background_tab_is_quiet() {
    let (mut rt, replay) = app_with(started(4, NEXT), World::default(), session(&[HOME, NEXT]));
    settle(&mut rt);
    rt.update(|s, _| {
        s.pages.attach_live(TabId(3), s.b.tab_jar(TabId(3)));
        s.b.tab_mut(TabId(3)).unwrap().loading = true;
    });
    deliver(&mut rt, &replay, Event::Crashed(tab_page(3)));
    assert!(rt.state.is_failed(TabId(3)));
    assert!(!rt.state.b.tab(TabId(3)).unwrap().loading, "its spinner stops");
    assert!(!texts(&rt).iter().any(|t| t.starts_with("This page stopped working")), "no warning over the page in front");
    played_to_the_end(&replay, "bg-crash");
}

/// The sidebar's tab rows are memoized (`view::kept_tab_row`): reused while nothing they draw
/// changed. With strict memo verification on, every reuse is checked against a fresh build and a
/// stale one panics, so each change a row shows (icon, address, loading, title, the bar opening
/// over it) must reach the row's version.
#[test]
fn tab_rows_never_go_stale() {
    rune::memo::set_verify_mode(rune::memo::MemoVerifyMode::STRICT);
    let (mut rt, replay) = after_open_page(&[Command::FetchFavicon { tab: tab_page(TAB), url: "https://www.fsf.org/favicon.ico".into() }, Command::ClosePopover], |_| {});
    deliver(&mut rt, &replay, Event::FaviconRgba(tab_page(TAB), 1, 1, vec![255, 0, 0, 255]));
    deliver(&mut rt, &replay, Event::Url(tab_page(TAB), "https://www.fsf.org/".into()));
    deliver(&mut rt, &replay, Event::Loading { tab: tab_page(TAB), loading: true, back: true, forward: false, secure: false });
    deliver(&mut rt, &replay, Event::Title(tab_page(TAB), "Free Software Foundation".into()));
    deliver(&mut rt, &replay, Event::Loading { tab: tab_page(TAB), loading: false, back: true, forward: false, secure: true });
    assert!(tab_row_texts(&rt, TAB).iter().any(|t| t == "Free Software Foundation"), "the row shows the new title: {:?}", tab_row_texts(&rt, TAB));
    // With no title the row says the address, so an address alone changes it.
    deliver(&mut rt, &replay, Event::Title(tab_page(TAB), String::new()));
    deliver(&mut rt, &replay, Event::Url(tab_page(TAB), "https://static.fsf.org/".into()));
    assert!(tab_row_texts(&rt, TAB).iter().any(|t| t.contains("static.fsf.org")), "{:?}", tab_row_texts(&rt, TAB));
    // Typing in the bar rebuilds the window with the rows reused.
    key(&mut rt, Key::Command('t'), true);
    for c in "fsf".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    played_to_the_end(&replay, "rows-stay-fresh");
    assert!(rt.stale_memo_reuses().is_empty(), "stale rows: {:?}", rt.stale_memo_reuses());
    rune::memo::clear_verify_mode();
}

/// A page that moves to another site drops the last site's icon and fetches the new one.
#[test]
fn a_new_site_gets_its_own_icon() {
    let (mut rt, replay) = after_open_page(&[Command::FetchFavicon { tab: tab_page(TAB), url: "https://www.fsf.org/favicon.ico".into() }], |_| {});
    deliver(&mut rt, &replay, Event::FaviconRgba(tab_page(TAB), 1, 1, vec![255, 0, 0, 255]));
    assert!(rt.state.favicons.contains_key(&TabId(TAB)));
    deliver(&mut rt, &replay, Event::Url(tab_page(TAB), "https://www.fsf.org/".into()));
    assert!(!rt.state.favicons.contains_key(&TabId(TAB)), "the old site's icon is gone");
    deliver(&mut rt, &replay, Event::Loading { tab: tab_page(TAB), loading: false, back: true, forward: false, secure: true });
    played_to_the_end(&replay, "new-site-icon");
}

/// Find's count for another tab is not shown on this one.
#[test]
fn find_ignores_counts_for_another_tab() {
    let (mut rt, replay) = after_open_page(&[Command::ClosePopover, Command::Find { tab: tab_page(TAB), text: "g".into(), forward: true, next: false }], |_| {});
    key(&mut rt, Key::Command('f'), true);
    key(&mut rt, Key::Text("g".into()), false);
    deliver(&mut rt, &replay, Event::Found { tab: tab_page(99), count: 7, active: 1, last: true });
    assert_eq!(rt.state.find.found, None);
    played_to_the_end(&replay, "find-other-tab");
}

/// Find: ⇧Enter goes to the previous match, No matches says so, ⌘F closes find, and reopening
/// find with the same words searches again.
#[test]
fn find_previous_no_matches_close_and_reopen() {
    use lointain::find::Found;
    let f = |text: &str, forward: bool, next: bool| Command::Find { tab: tab_page(TAB), text: text.into(), forward, next };
    let more = [Command::ClosePopover, f("g", true, false), f("g", false, true), Command::StopFinding(tab_page(TAB)), Command::FocusPage(tab_page(TAB)), Command::ClosePopover, f("g", true, false)];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    key(&mut rt, Key::Command('f'), true);
    key(&mut rt, Key::Text("g".into()), false);
    deliver(&mut rt, &replay, Event::Found { tab: tab_page(TAB), count: 0, active: 0, last: true });
    assert!(texts_in(&rt, "find").iter().any(|t| t == "No matches"), "{:?}", texts_in(&rt, "find"));
    deliver(&mut rt, &replay, Event::Found { tab: tab_page(TAB), count: 4, active: 2, last: true });
    rt.key(KeyEvent { key: Key::Enter, mods: Mods { shift: true, ..Default::default() } });
    settle(&mut rt);
    key(&mut rt, Key::Command('f'), true);
    assert!(!rt.state.bar.open, "⌘F closes find");
    key(&mut rt, Key::Command('f'), true);
    settle(&mut rt);
    assert_eq!(rt.state.bar.query.text, "g", "find reopens with the last words");
    assert_eq!(rt.state.find.found, None::<Found>);
    played_to_the_end(&replay, "find-prev");
}

/// Dismissing a finished download only removes its card: nothing to cancel.
#[test]
fn dismissing_a_finished_download_cancels_nothing() {
    use lointain_engine::{Download, DownloadState};
    let (mut rt, replay) = after_open_page(&[], |_| {});
    let d = |state| Download { id: 9, tab: None, name: "done.zip".into(), path: "/tmp/done.zip".into(), received: 5, total: 10, speed: 1, state, url: "https://www.gnu.org/done.zip".into(), private: false };
    deliver(&mut rt, &replay, Event::Download(d(DownloadState::Going)));
    deliver(&mut rt, &replay, Event::Download(d(DownloadState::Done)));
    assert_eq!(rt.state.downloads[0].state, DownloadState::Done, "the card follows Chromium's state");
    click_label(&mut rt, "Dismiss");
    assert!(rt.state.downloads.is_empty());
    played_to_the_end(&replay, "dismiss-done");
}

/// With a tab open, an address from ⌘T opens a second tab; from ⌘L it replaces the page, and
/// ⌘Enter from ⌘L opens it in a new tab.
#[test]
fn new_tab_edit_and_cmd_enter() {
    // Addresses no open tab shows, so the bar's first result is to open them, not to switch.
    let (next, home, other) = (format!("http://{NEXT}"), format!("http://{HOME}"), "http://127.0.0.1:47183/other.html".to_string());
    let more = [
        Command::ClosePopover, Command::FocusPage(tab_page(TAB)), Command::CreateTab { tab: tab_page(4), url: next.clone(), jar: 0 }, Command::FocusPage(tab_page(4)),
        Command::ClosePopover, Command::FocusPage(tab_page(4)), Command::Navigate { tab: tab_page(4), url: home.clone() }, Command::FocusPage(tab_page(4)),
        Command::ClosePopover, Command::FocusPage(tab_page(4)), Command::CreateTab { tab: tab_page(5), url: other.clone(), jar: 0 }, Command::FocusPage(tab_page(5)),
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    run_from_bar(&mut rt, NEXT);
    assert_eq!(rt.state.b.current().active, Some(TabId(4)), "⌘T opens a second tab");
    let type_in = |rt: &mut Runtime<State>, t: &str| {
        for c in t.chars() {
            key(rt, Key::Text(c.to_string()), false);
        }
    };
    key(&mut rt, Key::Command('l'), true);
    type_in(&mut rt, HOME);
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert_eq!(rt.state.b.tabs.len(), 2, "⌘L replaces the page, no new tab");
    key(&mut rt, Key::Command('l'), true);
    type_in(&mut rt, "127.0.0.1:47183/other.html");
    key(&mut rt, Key::Enter, true);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(5)), "⌘Enter opens a new tab");
    played_to_the_end(&replay, "new-edit-cmdenter");
}

/// Next and previous tab with three tabs go the right way; ⌘9 goes to the last tab.
#[test]
fn three_tabs_next_previous_and_last() {
    let u = |p: &str| format!("http://127.0.0.1:47183/{p}.html");
    let steps = with(started(5, "127.0.0.1:47183/c.html"), &[
        Command::CreateTab { tab: tab_page(3), url: u("a"), jar: 0 }, Command::FocusPage(tab_page(3)),
        Command::CreateTab { tab: tab_page(4), url: u("b"), jar: 0 }, Command::FocusPage(tab_page(4)),
        Command::FocusPage(tab_page(3)),
        Command::FocusPage(tab_page(5)),
    ]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&["127.0.0.1:47183/a.html", "127.0.0.1:47183/b.html", "127.0.0.1:47183/c.html"]));
    settle(&mut rt);
    shortcut(&mut rt, &replay, "tab.next");
    assert_eq!(rt.state.b.current().active, Some(TabId(3)), "next from the last wraps to the first");
    shortcut(&mut rt, &replay, "tab.next");
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    shortcut(&mut rt, &replay, "tab.prev");
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    key(&mut rt, Key::Command('9'), true);
    assert_eq!(rt.state.b.current().active, Some(TabId(5)), "⌘9 is the last tab");
    played_to_the_end(&replay, "three-tabs");
}

/// A closed tab comes back in its own space, even from another; a deleted space's pages go on
/// the reopen list; previous space goes back.
#[test]
fn reopen_goes_to_the_tabs_space_and_deleted_spaces_reopen() {
    let next = format!("http://{NEXT}");
    // In Work: open a tab and close it; back in Personal, reopen it.
    // A space switch hands the keys over too: to the browser for an empty space (FocusUi), to
    // its page otherwise (FocusPage 3 back in Personal).
    let more = [
        Command::FocusUi,
        Command::CreateTab { tab: tab_page(4), url: next.clone(), jar: 1 },
        Command::FocusPage(tab_page(4)),
        hold(4, 1),
        Command::FocusPage(tab_page(3)),
        // Reopening moves to the tab's space itself (Work, with its own jar) and gives the tab its
        // page back: it still waited behind Undo. Then the tab takes the keys.
        Command::PromoteTab { from: lointain_engine::PageKey::Held(HeldPage(1)), to: tab_page(5) },
        Command::SetAudioMuted { tab: tab_page(5), muted: false },
        Command::FocusPage(tab_page(5)),
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    let work = rt.state.b.spaces.iter().find(|s| s.name == "Work").unwrap().id;
    rt.update(move |s, _| {
        s.switch_space(work);
        s.open_tab(&next);
        let id = s.b.current().active.unwrap();
        s.close(id);
    });
    shortcut(&mut rt, &replay, "space.prev");
    assert_eq!(rt.state.b.current().name, "Personal", "previous space");
    shortcut(&mut rt, &replay, "tab.reopen");
    assert_eq!(rt.state.b.current().name, "Work", "reopened in its own space");
    played_to_the_end(&replay, "reopen-space");
}

/// A deleted space's pages can be reopened one by one.
#[test]
fn a_deleted_spaces_pages_can_be_reopened() {
    // Personal's logins go with it (jar 0); the page reopens in Work, in Work's jar.
    let more = [
        Command::ClosePopover,
        Command::FocusPage(tab_page(TAB)),
        Command::FocusUi,
        Command::CloseTab(tab_page(TAB)),
        Command::DropJar(0),
        Command::CreateTab { tab: tab_page(4), url: "https://www.gnu.org/".into(), jar: 1 },
        Command::FocusPage(tab_page(4)),
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    run_from_bar(&mut rt, "delete this space");
    assert!(rt.state.b.tab(TabId(TAB)).is_some());
    rt.click("confirm-primary");
    settle(&mut rt);
    shortcut(&mut rt, &replay, "tab.reopen");
    assert_eq!(rt.state.b.tab(TabId(4)).map(|t| t.url.as_str()), Some("https://www.gnu.org/"));
    played_to_the_end(&replay, "reopen-deleted");
}

/// A link from a tab in another space opens in that tab's space.
#[test]
fn a_link_opens_in_its_tabs_space() {
    let url = format!("http://{NEXT}");
    let (mut rt, replay) = after_open_page(&[Command::CreateTab { tab: tab_page(4), url: url.clone(), jar: 0 }], |_| {});
    let work = rt.state.b.spaces.iter().find(|s| s.name == "Work").unwrap().id;
    rt.update(move |s, _| {
        let _ = s.b.switch_space(work);
    });
    deliver(&mut rt, &replay, Event::OpenTab { from: tab_page(TAB), url, foreground: false, private: false });
    assert_eq!(rt.state.b.tab(TabId(4)).map(|t| t.space), rt.state.b.tab(TabId(TAB)).map(|t| t.space), "in the linking tab's space");
    played_to_the_end(&replay, "link-space");
}

/// A page taking focus that is not the page window with the keys leaves the bar alone.
#[test]
fn a_focus_event_from_a_page_without_the_keys_leaves_the_bar() {
    let world = World { app_active: false, key_page: None, ..World::default() };
    let (mut rt, replay) = app_with(then_sent("open-page.jsonl", &[Command::ClosePopover]), world, |_| {});
    open_from_bar(&mut rt, "www.gnu.org");
    key(&mut rt, Key::Command('t'), true);
    deliver(&mut rt, &replay, Event::PageFocused(tab_page(TAB)));
    assert!(rt.state.bar.open && rt.state.bar.blurred.is_none(), "not the key page: not a focus grab");
    played_to_the_end(&replay, "focus-not-key");
}

/// The address pill shows a typed address until Chromium says where the page went, and drops it
/// when a load ends without going there (a download).
#[test]
fn the_typed_address_waits_for_chromium() {
    let next = format!("http://{NEXT}");
    let (mut rt, replay) = after_open_page(&[Command::ClosePopover, Command::FocusPage(tab_page(TAB)), Command::Navigate { tab: tab_page(TAB), url: next.clone() }, Command::FocusPage(tab_page(TAB))], |_| {});
    key(&mut rt, Key::Command('l'), true);
    for c in NEXT.chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    assert_eq!(rt.state.pages.pending(TabId(TAB)), Some(next.as_str()), "the typed address shows while it loads");
    deliver(&mut rt, &replay, Event::Loading { tab: tab_page(TAB), loading: false, back: false, forward: false, secure: true });
    assert_eq!(rt.state.pages.pending(TabId(TAB)), None, "a load that ended elsewhere drops it");
    rt.update(|s, _| {
        s.pages.set_pending(TabId(TAB), "x".into());
    });
    deliver(&mut rt, &replay, Event::Url(tab_page(TAB), next.clone()));
    assert_eq!(rt.state.pages.pending(TabId(TAB)), None, "Chromium's address replaces it");
    played_to_the_end(&replay, "pending");
}

/// Typed before Chromium is ready: the tab waits, and its page is made when Ready comes.
#[test]
fn a_tab_opened_before_chromium_is_ready_waits() {
    let steps = vec![
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::FocusPage(tab_page(3))),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: tab_page(3), url: "https://www.gnu.org".into(), jar: 0 }),
    ];
    let (mut rt, replay) = app(steps);
    key(&mut rt, Key::Command('t'), true);
    for c in "www.gnu.org".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(!rt.state.pages.has_live(), "no page before Ready");
    deliver(&mut rt, &replay, Event::Ready);
    assert!(rt.state.pages.is_live(TabId(3)));
    played_to_the_end(&replay, "before-ready");
}

/// keys.toml's bar.open, pressed while the bar is open, closes it.
#[test]
fn the_bar_key_from_the_page_closes_the_bar() {
    let (mut rt, replay) = after_open_page(&[Command::ClosePopover, Command::FocusPage(tab_page(TAB))], |_| {});
    key(&mut rt, Key::Command('t'), true);
    shortcut(&mut rt, &replay, "bar.open");
    assert!(!rt.state.bar.open);
    played_to_the_end(&replay, "bar-key-page");
}

/// A saved config file reaches Chromium: reloading it applies the page scheme, the keys and the
/// theme again.
#[test]
fn a_saved_config_file_reaches_chromium() {
    let dir = std::env::temp_dir().join(format!("lointain-replay-config-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    lointain::files::ensure_defaults(&dir);
    let cfg = dir.join("config.toml");
    std::fs::write(&cfg, std::fs::read_to_string(&cfg).unwrap().replace("scheme = \"system\"", "scheme = \"dark\"")).unwrap();
    std::fs::write(dir.join("keys.toml"), "\"sidebar.toggle\" = \"cmd+b\"\n").unwrap();
    let steps = then_sent("open-page.jsonl", &[Command::SetColorScheme(Some(true))]);
    let (engine, replay) = Replay::shared(steps);
    let mut s = State::with(dir.clone(), Config::default(), Theme::default_theme(), Browser::new_profile(), vec![], engine);
    s.set_keymap(Default::default());
    s.bar_inline = true;
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    open_from_bar(&mut rt, "www.gnu.org");
    let keys_before = replay.borrow().host.iter().filter(|h| matches!(h, Host::PageKeys(_))).count();
    rt.update(|s, _| s.reload_files = true);
    settle(&mut rt);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(rt.state.config().pages.scheme, "dark");
    assert!(replay.borrow().host.iter().filter(|h| matches!(h, Host::PageKeys(_))).count() > keys_before, "the keys were handed over again");
    played_to_the_end(&replay, "config-reload");
}

/// A click outside find's pill closes find and clears the highlights.
#[test]
fn a_click_outside_closes_find() {
    let more = [Command::ClosePopover, Command::Find { tab: tab_page(TAB), text: "g".into(), forward: true, next: false }, Command::StopFinding(tab_page(TAB)), Command::FocusPage(tab_page(TAB))];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    key(&mut rt, Key::Command('f'), true);
    key(&mut rt, Key::Text("g".into()), false);
    settle(&mut rt);
    click_rect(&mut rt, [700.0, 600.0, 10.0, 10.0]);
    assert!(!rt.state.bar.open, "find closed");
    played_to_the_end(&replay, "find-outside-click");
}

/// Picking a space colour (swatch or custom `#hex`) and a transparency level from the bar
/// applies them at once and saves transparency to config.toml without losing other lines.
#[test]
fn picking_colour_and_transparency_from_the_bar_applies_and_saves() {
    let dir = config_dir("appearance-bar");
    let (mut rt, replay) = app_in(
        &dir,
        then_sent(
            "open-page.jsonl",
            &[
                Command::ClosePopover,
                Command::FocusPage(tab_page(TAB)),
                Command::ClosePopover,
                Command::FocusPage(tab_page(TAB)),
                Command::ClosePopover,
                Command::FocusPage(tab_page(TAB)),
            ],
        ),
    );
    open_from_bar(&mut rt, "www.gnu.org");
    rt.state.saver = Some(lointain::files::Saver::new(&dir));
    run_from_bar(&mut rt, "colour green");
    assert_eq!(rt.state.b.current().hue, 2);
    assert_eq!(rt.state.b.current().color, None);

    run_from_bar(&mut rt, "colour #a1b2c3");
    settle(&mut rt);
    assert_eq!(rt.state.b.current().color.as_deref(), Some("#A1B2C3"));

    // The picked colour is saved with the session file (not kept in memory only).
    let session_file = dir.join("session.json");
    let mut session_json = String::new();
    for _ in 0..100 {
        session_json = std::fs::read_to_string(&session_file).unwrap_or_default();
        if session_json.contains("#A1B2C3") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(session_json.contains("#A1B2C3"), "picked colour saved to session.json: {session_json}");

    run_from_bar(&mut rt, "transparency low");
    let saved = std::fs::read_to_string(dir.join("config.toml")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(rt.state.config().transparency, "low");
    assert_eq!(rt.state.glass(), 0.25);
    assert!(saved.lines().any(|l| l.trim() == "transparency = \"low\""), "saved in config.toml");
    assert!(saved.contains("[search]"), "other sections of config.toml stay intact");
    played_to_the_end(&replay, "appearance-bar");
}

/// Transparency changed in config.toml while the app runs is applied when the file is reloaded,
/// and an invalid transparency value keeps the last good setting and warns.
#[test]
fn transparency_changed_on_disk_is_applied() {
    let dir = config_dir("transparency-disk");
    let (mut rt, replay) = app_in(&dir, trace("open-page.jsonl"));
    open_from_bar(&mut rt, "www.gnu.org");
    let cfg = dir.join("config.toml");
    let text = std::fs::read_to_string(&cfg).unwrap();
    let line = text.lines().find(|l| l.starts_with("transparency = ")).unwrap().to_string();
    std::fs::write(&cfg, text.replace(&line, "transparency = \"high\"")).unwrap();
    rt.update(|s, _| s.reload_files = true);
    settle(&mut rt);
    assert_eq!(rt.state.config().transparency, "high");
    assert_eq!(rt.state.glass(), 0.65);

    // A bad transparency keeps the last good value and shows a sticky notice.
    std::fs::write(&cfg, text.replace(&line, "transparency = \"lots\"")).unwrap();
    rt.update(|s, _| s.reload_files = true);
    settle(&mut rt);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(rt.state.config().transparency, "high", "invalid config keeps previous transparency");
    assert!(rt.state.toast.active().is_some_and(|t| t.is_persistent() && t.message.contains("transparency")), "sticky warning shown");
    played_to_the_end(&replay, "transparency-disk");
}

/// What you open is saved for the next launch: the session file names the page.
#[test]
fn an_opened_page_is_saved_for_next_time() {
    let dir = config_dir("session");
    let (engine, replay) = Replay::shared(trace("open-page.jsonl"));
    let mut st = State::with(dir.clone(), Config::default(), Theme::default_theme(), Browser::new_profile(), vec![], engine);
    st.set_keymap(Default::default());
    st.bar_inline = true;
    st.saver = Some(lointain::files::Saver::new(&dir));
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(st));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    open_from_bar(&mut rt, "www.gnu.org");
    played_to_the_end(&replay, "session");
    // The saver writes on its own thread: give it a moment.
    let file = dir.join("session.json");
    let mut saved = String::new();
    for _ in 0..100 {
        saved = std::fs::read_to_string(&file).unwrap_or_default();
        if saved.contains("www.gnu.org") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(saved.contains("https://www.gnu.org"), "session.json names the open page: {saved}");
}

// ---- What the app does after an event, when no command follows -----------------------------

/// A download's life as Chromium reports it: a nameless first event is ignored; a card follows
/// progress and the total; a failed update with no name keeps the card's name; newest first;
/// Clear finished keeps the running one; Try again only on a failed one.
#[test]
fn a_download_from_start_to_finish() {
    use lointain_engine::{Download, DownloadState as D};
    let (mut rt, replay) = after_open_page(&[], |_| {});
    let ev = |id: u32, name: &str, received: i64, total: i64, state| Event::Download(Download { id, tab: Some(tab_page(TAB)), name: name.into(), path: if name.is_empty() { String::new() } else { format!("/tmp/{name}") }, received, total, speed: 100, state, url: format!("https://www.gnu.org/{id}"), private: false });
    deliver(&mut rt, &replay, ev(1, "", 0, 0, D::Going));
    assert!(rt.state.downloads.is_empty(), "a nameless first event makes no card");
    deliver(&mut rt, &replay, ev(1, "a.zip", 100, 1000, D::Going));
    let first = lointain::downloads::status(&rt.state.downloads[0]);
    // Chromium picks the final path once the name is settled: the card takes it.
    replay.borrow_mut().deliver(Event::Download(Download { id: 1, tab: None, name: "a.zip".into(), path: "/tmp/a (1).zip".into(), received: 300, total: 1000, speed: 100, state: D::Going, url: String::new(), private: false }));
    settle(&mut rt);
    assert_eq!(rt.state.downloads[0].path, "/tmp/a (1).zip", "a new path replaces the old");
    deliver(&mut rt, &replay, ev(1, "a.zip", 600, 2000, D::Going));
    let item = &rt.state.downloads[0];
    assert_eq!((item.received, item.total), (600, 2000), "progress and the total follow Chromium");
    let now = lointain::downloads::status(item);
    assert_ne!(first, now);
    assert!(texts_in(&rt, "downloads").contains(&now), "the card shows {now:?}");
    deliver(&mut rt, &replay, ev(2, "b.zip", 10, 10, D::Done));
    let names: Vec<String> = texts_in(&rt, "downloads").into_iter().filter(|t| t.ends_with(".zip")).collect();
    assert_eq!(names.first().map(String::as_str), Some("b.zip"), "newest first: {names:?}");
    assert!(!texts_in(&rt, "downloads").iter().any(|t| t == "Retry"), "no Retry on running or finished ones");
    deliver(&mut rt, &replay, ev(1, "", 600, 2000, D::Failed));
    assert_eq!(rt.state.downloads.iter().find(|i| i.id == 1).map(|i| i.name.as_str()), Some("a.zip"), "a failed update with no name keeps the name");
    assert_eq!(rt.state.downloads.iter().find(|i| i.id == 1).map(|i| i.path.as_str()), Some("/tmp/a.zip"), "and keeps the last path");
    assert!(texts_in(&rt, "downloads").iter().any(|t| t == "Retry"));
    deliver(&mut rt, &replay, ev(3, "c.zip", 1, 10, D::Going));
    click_label(&mut rt, "Clear finished downloads");
    let left: Vec<u32> = rt.state.downloads.iter().map(|i| i.id).collect();
    assert_eq!(left, vec![3], "Clear finished keeps the running one");
    played_to_the_end(&replay, "download-life");
}

/// `[downloads] sidebar = false`: no cards.
#[test]
fn downloads_can_stay_out_of_the_sidebar() {
    use lointain_engine::{Download, DownloadState};
    let (mut rt, replay) = after_open_page(&[], |s| { let _ = s.set_setting("downloads.sidebar", lointain_core::config_edit::TomlValue::Bool(false)); });
    deliver(&mut rt, &replay, Event::Download(Download { id: 1, tab: None, name: "a.zip".into(), path: "/tmp/a.zip".into(), received: 1, total: 2, speed: 1, state: DownloadState::Going, url: String::new(), private: false }));
    assert!(texts_in(&rt, "downloads").is_empty() && !texts(&rt).iter().any(|t| t == "a.zip"));
    played_to_the_end(&replay, "downloads-off");
}

fn not_secure(rt: &Runtime<State>) -> bool {
    texts(rt).iter().any(|t| t == "Not secure")
}

/// The address pill through a load: nothing said before Chromium speaks or while it loads; the
/// lock only for the page's own address once Chromium calls it secure; Not secure only for a
/// finished http(s) page Chromium did not call secure; never for chrome:// pages.
#[test]
fn the_address_pill_through_a_load() {
    let (mut rt, replay) = app(then_sent("open-page.jsonl", &[Command::ClosePopover, Command::FocusPage(tab_page(TAB)), Command::Navigate { tab: tab_page(TAB), url: format!("http://{NEXT}") }, Command::FocusPage(tab_page(TAB)), Command::FetchFavicon { tab: tab_page(TAB), url: "http://127.0.0.1:47183/favicon.ico".into() }, Command::ClosePopover, Command::FocusPage(tab_page(TAB)), Command::CreateTab { tab: tab_page(4), url: "chrome://settings".into(), jar: 0 }, Command::FocusPage(tab_page(4))]));
    open_from_bar(&mut rt, "www.gnu.org");
    assert!(locked(&rt) && !not_secure(&rt), "a secure page: the lock");
    // A typed address the page has not taken yet: no lock, nothing said, while it loads.
    key(&mut rt, Key::Command('l'), true);
    for c in NEXT.chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    assert!(!locked(&rt), "no lock for an address the page has not taken");
    assert!(!not_secure(&rt), "nothing said while it loads");
    // Chromium answers: an http page, finished, not secure.
    deliver(&mut rt, &replay, Event::Url(tab_page(TAB), format!("http://{NEXT}")));
    deliver(&mut rt, &replay, Event::Loading { tab: tab_page(TAB), loading: false, back: true, forward: false, secure: false });
    assert!(!locked(&rt) && not_secure(&rt), "a finished http page: Not secure");
    // Chromium's own pages are never called not secure.
    run_from_bar(&mut rt, "chromium settings");
    deliver(&mut rt, &replay, Event::Loading { tab: tab_page(4), loading: false, back: false, forward: false, secure: false });
    assert!(!not_secure(&rt), "chrome:// is not a web page");
    played_to_the_end(&replay, "pill");
}

/// Nothing is said about a page before Chromium reports on it.
#[test]
fn nothing_is_said_before_chromium_reports() {
    let steps = vec![Step::Got(Event::Ready), Step::Sent(Command::SetColorScheme(None)), Step::Sent(Command::ClosePopover), Step::Sent(Command::FocusUi), Step::Sent(Command::CreateTab { tab: tab_page(3), url: "http://example.com".into(), jar: 0 }), Step::Sent(Command::FocusPage(tab_page(3)))];
    let (mut rt, replay) = app(steps);
    open_from_bar(&mut rt, "http://example.com");
    assert!(!not_secure(&rt) && !locked(&rt), "no event yet: neither lock nor warning");
    played_to_the_end(&replay, "before-report");
}

/// With the sidebar hidden, the title bar shows the lock only for a secure page.
#[test]
fn the_hidden_sidebar_title_shows_the_lock_only_when_secure() {
    for secure in [true, false] {
        let mut steps = trace("open-page.jsonl");
        for s in &mut steps {
            if let Step::Got(Event::Loading { secure: x, .. }) = s {
                *x = secure;
            }
        }
        let (mut rt, replay) = app(steps);
        open_from_bar(&mut rt, "www.gnu.org");
        key(&mut rt, Key::Command('s'), true);
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(locked(&rt), secure, "secure={secure}");
        played_to_the_end(&replay, "hidden-title");
    }
}

/// The bar's list: Down and Up move one row, typing starts again at the top, and Enter opens
/// the row picked (its address is what Chromium is asked for).
#[test]
fn arrow_keys_in_the_bar_pick_the_row() {
    let history = |s: &mut State| {
        s.history = (1..=4).map(|i| lointain_core::commands::HistoryEntry { url: format!("http://127.0.0.1:47183/zz{i}.html"), title: format!("Zebra page {i}"), visits: 10 - i, last: i as u64 }).collect();
    };
    // Which address is the third row: the same flow, run once to read it.
    let third = {
        let (mut rt, _) = after_open_page(&[], history);
        key(&mut rt, Key::Command('t'), true);
        for c in "zebra".chars() {
            key(&mut rt, Key::Text(c.to_string()), false);
        }
        match &rt.state.results()[2].target {
            lointain_core::commands::Target::Open(u) => u.clone(),
            other => panic!("row 3 is {other:?}"),
        }
    };
    let more = [Command::ClosePopover, Command::FocusPage(tab_page(TAB)), Command::CreateTab { tab: tab_page(4), url: third.clone(), jar: 0 }, Command::FocusPage(tab_page(4))];
    let (mut rt, replay) = after_open_page(&more, history);
    key(&mut rt, Key::Command('t'), true);
    for c in "zebra".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Down, false);
    assert_eq!(rt.state.bar.sel, 1, "Down moves one row");
    key(&mut rt, Key::Down, false);
    key(&mut rt, Key::Up, false);
    assert_eq!(rt.state.bar.sel, 1, "Up moves back one");
    key(&mut rt, Key::Text(" ".into()), false);
    assert_eq!(rt.state.bar.sel, 0, "typing starts again at the top");
    key(&mut rt, Key::Backspace, false);
    key(&mut rt, Key::Down, false);
    key(&mut rt, Key::Down, false);
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert_eq!(rt.state.b.tab(TabId(4)).map(|t| t.url.clone()), Some(third), "Enter opened the third row");
    played_to_the_end(&replay, "bar-arrows");
}

/// Chromium closing a page in a background tab closes that tab, not the one in front.
#[test]
fn a_background_page_closing_itself_closes_its_own_tab() {
    let (mut rt, replay) = app_with(with(started(4, NEXT), &[Command::CloseTab(tab_page(3))]), World::default(), session(&[HOME, NEXT]));
    settle(&mut rt);
    rt.update(|s, _| {
        s.pages.attach_live(TabId(3), s.b.tab_jar(TabId(3)));
    });
    deliver(&mut rt, &replay, Event::Closed(tab_page(3)));
    assert!(rt.state.b.tab(TabId(3)).is_none() && rt.state.b.tab(TabId(4)).is_some(), "the background tab closed, the front one stayed");
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    played_to_the_end(&replay, "bg-closed");
}

/// ⇧⌘T brings back the last closed tab first, then the one before.
#[test]
fn reopen_brings_back_the_last_closed_first() {
    let (a, b) = (format!("http://{HOME}"), format!("http://{NEXT}"));
    // Neither page holds anything: each goes as soon as it says so.
    let mut steps = with(started(4, NEXT), &[hold(4, 1)]);
    steps.extend(busy_with(1, ""));
    steps = with(steps, &[Command::CreateTab { tab: tab_page(3), url: a.clone(), jar: 0 }, let_go(1), hold(3, 2)]);
    steps.extend(busy_with(2, ""));
    let steps = with(steps, &[
        let_go(2),
        Command::CreateTab { tab: tab_page(5), url: a.clone(), jar: 0 }, Command::FocusPage(tab_page(5)),
        Command::CreateTab { tab: tab_page(6), url: b.clone(), jar: 0 }, Command::FocusPage(tab_page(6)),
    ]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME, NEXT]));
    settle(&mut rt);
    shortcut(&mut rt, &replay, "tab.close"); // NEXT
    shortcut(&mut rt, &replay, "tab.close"); // HOME
    shortcut(&mut rt, &replay, "tab.reopen");
    assert_eq!(rt.state.b.tab(TabId(5)).map(|t| t.url.clone()), Some(a), "the last closed comes back first");
    shortcut(&mut rt, &replay, "tab.reopen");
    assert_eq!(rt.state.b.tab(TabId(6)).map(|t| t.url.clone()), Some(b));
    played_to_the_end(&replay, "reopen-order");
}

/// A page reached by a link goes into history with its title, and the empty page offers it.
#[test]
fn a_page_reached_by_a_link_goes_into_history() {
    let (mut rt, replay) = after_open_page(&[], |_| {});
    deliver(&mut rt, &replay, Event::Url(tab_page(TAB), "https://www.gnu.org/philosophy/".into()));
    deliver(&mut rt, &replay, Event::Title(tab_page(TAB), "Philosophy".into()));
    let h = rt.state.history.iter().find(|h| h.url == "https://www.gnu.org/philosophy/").cloned();
    assert_eq!(h.map(|h| h.title), Some("Philosophy".to_string()), "history has the page and its title");
    assert_eq!(rt.state.check_history(), Vec::<String>::new(), "and so has its database");
    played_to_the_end(&replay, "history");
}

/// A failed load takes its own visit out of history and nothing else: a page loaded again while
/// offline keeps its past, and one that never loaded leaves no trace, whatever Chromium says of
/// its error page. Once it does load, it was visited.
#[test]
fn a_failed_load_takes_only_its_own_visit() {
    let (asked, sent_on) = ("https://asked.invalid/", "https://sent-on.invalid/");
    let more = [
        Command::FetchFavicon { tab: tab_page(TAB), url: "https://nowhere.invalid/favicon.ico".into() },
        Command::ClosePopover,
        Command::FocusPage(tab_page(TAB)),
        Command::CreateTab { tab: tab_page(4), url: asked.into(), jar: 0 },
        Command::FocusPage(tab_page(4)),
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    let page = "https://www.gnu.org/";
    let past = |rt: &Runtime<State>, url: &str| rt.state.history.iter().find(|h| lointain_core::session::page_key(&h.url) == lointain_core::session::page_key(url)).map(|h| (h.visits, h.title.clone()));
    let loading = |loading| Event::Loading { tab: tab_page(TAB), loading, back: false, forward: false, secure: true };
    let before = past(&rt, page).expect("the page that is open");
    deliver(&mut rt, &replay, loading(true));
    deliver(&mut rt, &replay, Event::LoadFailed(tab_page(TAB), page.into()));
    deliver(&mut rt, &replay, Event::Title(tab_page(TAB), "www.gnu.org".into()));
    assert_eq!(past(&rt, page), Some(before.clone()), "reloaded offline: no visit was made, none goes, and its name stays");

    // A new address that fails, as Chromium tells it (failed-load.jsonl): the error page's address comes after.
    let dead = "https://nowhere.invalid/";
    deliver(&mut rt, &replay, loading(true));
    deliver(&mut rt, &replay, Event::Url(tab_page(TAB), dead.into()));
    assert_eq!(past(&rt, dead).map(|p| p.0), Some(1));
    // Chromium may say "loading" again meanwhile: the load has not ended, so its visit can still go.
    deliver(&mut rt, &replay, loading(true));
    for e in [Event::LoadFailed(tab_page(TAB), dead.into()), Event::Title(tab_page(TAB), "nowhere.invalid".into()), Event::Url(tab_page(TAB), dead.into()), loading(false)] {
        deliver(&mut rt, &replay, e);
    }
    assert_eq!(past(&rt, dead), None, "its only visit failed: no trace");
    for e in [loading(true), Event::Url(tab_page(TAB), dead.into()), Event::Title(tab_page(TAB), "Somewhere".into()), Event::Loaded(tab_page(TAB)), loading(false)] {
        deliver(&mut rt, &replay, e);
    }
    assert_eq!(past(&rt, dead), Some((1, "Somewhere".into())), "tried again, and there");

    // Back to a page visited before, which fails now: that visit goes, the earlier ones stay.
    deliver(&mut rt, &replay, loading(true));
    deliver(&mut rt, &replay, Event::Url(tab_page(TAB), page.into()));
    assert_eq!(past(&rt, page).map(|p| p.0), Some(before.0 + 1));
    deliver(&mut rt, &replay, Event::LoadFailed(tab_page(TAB), page.into()));
    assert_eq!(past(&rt, page), Some(before));

    // A new tab's page is there at the address asked for, then sends the tab on while it still loads.
    open_from_bar(&mut rt, asked);
    deliver(&mut rt, &replay, Event::Loading { tab: tab_page(4), loading: true, back: false, forward: false, secure: true });
    deliver(&mut rt, &replay, Event::Url(tab_page(4), asked.into()));
    deliver(&mut rt, &replay, Event::Url(tab_page(4), sent_on.into()));
    assert_eq!((past(&rt, asked).map(|p| p.0), past(&rt, sent_on).map(|p| p.0)), (Some(1), Some(1)), "both were visited");
    assert_eq!(rt.state.check_history(), Vec::<String>::new(), "and the database says the same");
    played_to_the_end(&replay, "failed-history");
}

/// A config file with a typo keeps the last good settings and says what is wrong.
#[test]
fn a_broken_config_file_keeps_the_last_good_one() {
    let dir = config_dir("broken");
    let (mut rt, replay) = app_in(&dir, then_sent("open-page.jsonl", &[Command::SetColorScheme(Some(false))]));
    open_from_bar(&mut rt, "www.gnu.org");
    rt.update(|s, _| { let _ = s.set_setting("pages.scheme", lointain_core::config_edit::TomlValue::Str("light".into())); });
    std::fs::write(dir.join("config.toml"), "[pages\nscheme = \"dark\"\n").unwrap();
    rt.update(|s, _| s.reload_files = true);
    settle(&mut rt);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(rt.state.config().pages.scheme, "light", "the last good settings stay");
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("config.toml")), "the problem is said: {:?}", rt.state.toast.active());
    played_to_the_end(&replay, "broken-config");
}

/// Find: Enter with nothing typed asks Chromium for nothing; a new search shows the waiting
/// dots, not the last count.
#[test]
fn find_enter_on_nothing_and_a_new_search_waits() {
    let more = [Command::ClosePopover, Command::Find { tab: tab_page(TAB), text: "g".into(), forward: true, next: false }, Command::Find { tab: tab_page(TAB), text: "gn".into(), forward: true, next: false }];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    key(&mut rt, Key::Command('f'), true);
    key(&mut rt, Key::Enter, false);
    key(&mut rt, Key::Text("g".into()), false);
    deliver(&mut rt, &replay, Event::Found { tab: tab_page(TAB), count: 9, active: 1, last: true });
    key(&mut rt, Key::Text("n".into()), false);
    assert_eq!(rt.state.find.found, None, "a new search forgets the last count");
    assert!(texts_in(&rt, "find").iter().any(|t| t == "…"), "waiting dots: {:?}", texts_in(&rt, "find"));
    played_to_the_end(&replay, "find-enter-empty");
}

/// The page window is not placed before Chromium is ready.
#[test]
fn no_page_window_is_placed_before_ready() {
    let (mut rt, replay) = app(vec![Step::Sent(Command::ClosePopover), Step::Sent(Command::FocusUi), Step::Sent(Command::FocusPage(tab_page(3)))]);
    key(&mut rt, Key::Command('t'), true);
    for c in "www.gnu.org".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(!replay.borrow().host.iter().any(|h| matches!(h, Host::Show(..))), "no Show before Ready");
    played_to_the_end(&replay, "no-show-before-ready");
}

/// `[sidebar] extensions = false` hides the extension buttons.
#[test]
fn extension_buttons_can_be_turned_off() {
    // `[sidebar] extensions = false`: no extension buttons by the address.
    let ext = lointain::extensions::Extension { id: "c".repeat(32), name: "Opts".into(), page: Some("o.html".into()), popup: false, icon: None };
    let (rt, replay) = after_open_page(&[], move |s| {
        s.extensions = vec![ext];
        let _ = s.set_setting("sidebar.extensions", lointain_core::config_edit::TomlValue::Bool(false));
    });
    assert!(!rt.elements().iter().any(|e| e.label.as_deref() == Some("Opts options")), "buttons hidden");
    played_to_the_end(&replay, "extension-buttons-off");
}

/// The keychain hint: a first load that starts is timed, any finished load ends the wait, and a
/// first load still running after 8 s says why the page may be blank.
#[test]
fn the_keychain_hint_waits_for_the_first_load() {
    let (mut rt, replay) = app_with(vec![Step::Got(Event::Ready)], World::default(), |s| {
        s.real_keychain = true;
        let sp = s.b.active_space;
        let id = s.b.new_tab(sp, "https://www.gnu.org/").unwrap();
        s.pages.attach_live(id, s.b.tab_jar(id));
    });
    settle(&mut rt);
    replay.borrow_mut().deliver(Event::Loading { tab: tab_page(3), loading: true, back: false, forward: false, secure: false });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.first_load.is_some(), "the first load is timed");
    replay.borrow_mut().deliver(Event::Loading { tab: tab_page(3), loading: false, back: false, forward: false, secure: false });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.first_load.is_none() && !rt.state.nothing_loaded, "a finished load ends the wait");

    let (mut rt, replay2) = app_with(vec![Step::Got(Event::Ready)], World::default(), |s| {
        s.real_keychain = true;
        let sp = s.b.active_space;
        let id = s.b.new_tab(sp, "https://www.gnu.org/").unwrap();
        s.pages.attach_live(id, s.b.tab_jar(id));
    });
    settle(&mut rt);
    rt.update(|s, _| s.first_load = Some(std::time::Instant::now() - std::time::Duration::from_secs(9)));
    settle(&mut rt);
    assert!(
        rt.state.toast.active().is_some_and(|t| {
            t.kind == lointain_core::toast::ToastKind::Info
                && t.is_persistent()
                && t.message.starts_with("Waiting on macOS Keychain")
                && t.message.contains("another display")
        }),
        "the hint: {:?}",
        rt.state.toast.active()
    );
    // Stays on screen while nothing has loaded yet (must not vanish after 4 s).
    for _ in 0..50 {
        rt.frame(0.1);
    }
    assert!(texts_in(&rt, "notice").iter().any(|t| t.contains("Keychain")), "keychain hint must stay while page is still blank");
    // Once a page finishes loading, the keychain hint clears and redraws on the very next frame.
    replay2.borrow_mut().deliver(Event::Loading { tab: tab_page(3), loading: false, back: false, forward: false, secure: false });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.toast.is_empty(), "keychain hint must clear after first page finishes loading");
    assert!(texts_in(&rt, "notice").is_empty(), "keychain hint text must disappear from UI immediately on load");
}

/// Two tabs against Chromium's recorded answers (two-tabs.jsonl): open a page, open a second
/// from ⌘T, go back to the first with ⌘1, reload it, close it; the second stays.
#[test]
fn two_tabs_against_chromium() {
    let (mut rt, replay) = app(trace("two-tabs.jsonl"));
    open_from_bar(&mut rt, HOME);
    run_from_bar(&mut rt, NEXT);
    assert_eq!(rt.state.b.tab(TabId(4)).map(|t| t.title.as_str()), Some("Lointain test next"), "the second tab's title from Chromium");
    key(&mut rt, Key::Command('1'), true);
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    key(&mut rt, Key::Command('r'), true);
    settle(&mut rt);
    key(&mut rt, Key::Command('w'), true);
    settle(&mut rt);
    assert!(rt.state.b.tab(TabId(3)).is_none());
    assert_eq!(rt.state.b.current().active, Some(TabId(4)), "the second tab is in front");
    assert_eq!(rt.state.b.tab(TabId(4)).map(|t| t.title.as_str()), Some("Lointain test next"));
    played_to_the_end(&replay, "two-tabs");
}
