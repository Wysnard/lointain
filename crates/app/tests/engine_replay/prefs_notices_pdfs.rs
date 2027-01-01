use lointain_engine::tab_page;
use super::*;

/// Settings opens as a real tab (`lointain://settings`) via ⌘,, the sidebar gear button, and the
/// command bar; never creates a Chromium page; closes cleanly with ⌘W or Close without touching
/// other tabs; and hides/restores Chromium pages (including splits).
#[test]
fn settings_opens_hides_and_restores_pages_every_way() {
    use Command as C;
    use lointain_engine::seam::Host;

    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 }),
        Step::Sent(C::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }),
        // 1. ⌘, opens Settings tab -> ClosePopover + FocusUi (no CreateTab!)
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusUi),
        // 2. ⌘W closes Settings tab -> FocusPage(4) (no CloseTab for internal tab!)
        Step::Sent(C::FocusPage(tab_page(4))),
        // 3. Gear button opens Settings tab -> ClosePopover + FocusUi
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusUi),
        // 4. Clicking tab-3 switches to tab-3 (Settings tab stays open in sidebar!) -> FocusPage(3)
        Step::Sent(C::FocusPage(tab_page(3))),
        // 5. Command bar "settings" switches back to existing Settings tab (no duplicate!):
        //    open_bar (ClosePopover), close_bar (FocusPage(3)), select existing Settings tab (FocusUi)
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusPage(tab_page(3))),
        Step::Sent(C::FocusUi),
        // 6. ⌘W closes Settings tab -> FocusPage(4)
        Step::Sent(C::FocusPage(tab_page(4))),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, |s| {
        two_restored(s);
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
    });
    settle(&mut rt);

    // Before Settings opens, both split pages are shown and there are 2 tabs.
    assert_eq!(rt.state.b.current().tabs.len(), 2);
    assert!(matches!(rt.state.shown, Some((Some(TabId(4)), _, Some((TabId(3), _))))));

    // 1. Open Settings tab with ⌘,
    key(&mut rt, Key::Command(','), true);
    settle(&mut rt);
    assert!(rt.state.settings_active());
    assert_eq!(rt.state.b.current().tabs.len(), 3, "Settings is a real tab in the sidebar");
    assert_eq!(rt.state.b.active_tab().unwrap().url, lointain_core::url::SETTINGS_URL);
    assert!(matches!(rt.state.shown, Some((None, _, None))), "Chromium pages hidden while Settings tab is active");
    assert!(matches!(replay.borrow().host.last(), Some(Host::Show(None, _, None))));

    // 2. Close Settings tab with ⌘W -> only Settings tab closes; split web tabs stay intact!
    key(&mut rt, Key::Command('w'), true);
    settle(&mut rt);
    assert!(!rt.state.settings_active());
    assert_eq!(rt.state.b.current().tabs.len(), 2, "⌘W closed Settings tab, leaving both web tabs intact");
    assert!(matches!(rt.state.shown, Some((Some(TabId(4)), _, Some((TabId(3), _))))), "split pages restored");

    // 3. Open Settings tab with sidebar gear button
    rt.click("settings-button");
    settle(&mut rt);
    assert!(rt.state.settings_active());
    assert_eq!(rt.state.b.current().tabs.len(), 3);

    // 4. Clicking tab-3 switches away while keeping Settings tab in the sidebar
    rt.click("tab-3");
    settle(&mut rt);
    assert!(!rt.state.settings_active());
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    assert_eq!(rt.state.b.current().tabs.len(), 3, "Settings tab stays open in sidebar");

    // 5. Command bar "settings" focuses the existing Settings tab without creating a duplicate
    key(&mut rt, Key::Command('t'), true);
    for c in "settings".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(rt.state.settings_active());
    assert_eq!(rt.state.b.current().tabs.len(), 3, "no duplicate Settings tab created");

    // 6. ⌘W closes the Settings tab
    key(&mut rt, Key::Command('w'), true);
    settle(&mut rt);
    assert!(!rt.state.settings_active());
    assert_eq!(rt.state.b.current().tabs.len(), 2);
    played_to_the_end(&replay, "settings-open-close");
}

/// Interactive Settings controls apply immediately to State, engine commands/host calls, and
/// config.toml / keys.toml on disk.
#[test]
fn settings_controls_apply_live_and_persist() {
    use Command as C;
    use lointain_engine::seam::Host;

    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        // ⌘, opens Settings tab
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusUi),
        // Light or dark -> Dark
        Step::Sent(C::SetColorScheme(Some(true))),
    ];
    let (mut rt, replay) = app_with(steps, World::default(), |s| {
        std::fs::create_dir_all(&s.dir).unwrap();
        std::fs::write(s.dir.join("config.toml"), lointain_core::config::DEFAULT_FILE).unwrap();
        std::fs::write(s.dir.join("keys.toml"), lointain_core::keys::DEFAULT_FILE).unwrap();
    });
    settle(&mut rt);

    // Open Settings tab via ⌘,
    key(&mut rt, Key::Command(','), true);
    settle(&mut rt);
    assert!(rt.state.settings_active());

    // It opens on General, the first section; the colour scheme is in Look.
    rt.click("settings-nav-look");
    settle(&mut rt);

    // One press on Dark turns the window (its next frame) and websites (SetColorScheme(Some(true))).
    assert!(!rt.state.theme.dark());
    rt.click("settings-scheme-dark");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.theme.dark());
    settle(&mut rt);
    assert_eq!(rt.state.config().pages.scheme, "dark");

    // Switch to Search -> pick Kagi preset
    rt.click("settings-nav-search");
    settle(&mut rt);
    rt.click("settings-preset-kagi");
    settle(&mut rt);
    assert_eq!(rt.state.config().search.name, "Kagi");
    assert_eq!(rt.state.config().search.url, "https://kagi.com/search?q={}");

    // Switch to Extensions -> change popup placement to Left -> reaches Host::PopoverLeft(true)
    rt.click("settings-nav-extensions");
    settle(&mut rt);
    rt.click("settings-popup-side-left");
    settle(&mut rt);
    assert_eq!(rt.state.config().sidebar.popup, "left");
    assert!(replay.borrow().host.contains(&Host::PopoverLeft(true)));

    // Switch to Shortcuts -> record ⌘B for bar.edit (in the top Tabs & Command bar group), then reset back to ⌘L
    rt.click("settings-nav-shortcuts");
    settle(&mut rt);
    rt.click("settings-key-record-bar.edit");
    settle(&mut rt);
    key(&mut rt, Key::Command('b'), true);
    settle(&mut rt);
    assert_eq!(rt.state.keymap().hint("bar.edit"), "⌘B");
    assert!(replay.borrow().host.iter().any(|h| matches!(h, Host::PageKeys(_))));
    rt.click("settings-key-reset-bar.edit");
    settle(&mut rt);
    assert_eq!(rt.state.keymap().hint("bar.edit"), "⌘L");

    // Verify config.toml on disk still has its comments and the new values.
    let saved = std::fs::read_to_string(rt.state.dir.join("config.toml")).unwrap();
    assert!(saved.starts_with("# Lointain settings."));
    let cfg = lointain_core::config::Config::parse(&saved).unwrap();
    assert_eq!(cfg.pages.scheme, "dark");
    assert_eq!(cfg.search.name, "Kagi");
    assert_eq!(cfg.sidebar.popup, "left");

    played_to_the_end(&replay, "settings-controls");
}

/// Completed and failed action toasts: CopyUrl shows a transient success pill, a failed download
/// shows a persistent error pill with Retry (retrying in the active tab without leaking private
/// URLs), virtual-clock expiry restores a held error, Escape dismisses errors, reload clears only
/// config errors, and the notice is light or dark as the window is.
#[test]
fn toast_completed_failed_and_system_scheme_flows() {
    let dl_url = "https://example.com/report.pdf";
    let more = [
        Command::SetColorScheme(Some(false)),
        Command::SetColorScheme(Some(true)),
        Command::SetColorScheme(None),
        Command::StartDownload { tab: tab_page(TAB), url: dl_url.into() },
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});

    // 1. The notice is as light or dark as the window, on the next frame.
    for (scheme, mac, dark) in [("light", true, false), ("dark", false, true), ("system", false, false), ("system", true, true), ("system", false, false)] {
        let _ = rt.state.set_setting("pages.scheme", lointain_core::config_edit::TomlValue::Str(scheme.into()));
        replay.borrow_mut().world.system_dark = mac;
        rt.frame(1.0 / 60.0);
        assert_eq!(lointain::toast::is_dark(&rt.state), dark, "{scheme}, a dark Mac: {mac}");
    }

    // 2. CopyUrl shows a non-persistent Success toast.
    rt.update(|s, tx| s.run(lointain_core::commands::Action::CopyUrl, tx));
    settle(&mut rt);
    assert_eq!(rt.state.toast.active().map(|t| t.kind), Some(lointain_core::toast::ToastKind::Success));
    assert!(texts_in(&rt, "notice").iter().any(|t| t == "Link copied"));

    // 3. Download failure shows a persistent Error toast with Retry button.
    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 9,
        tab: Some(tab_page(TAB)),
        name: "report.pdf".into(),
        path: "/tmp/report.pdf".into(),
        received: 100,
        total: 1000,
        speed: 0,
        state: lointain_engine::DownloadState::Failed,
        url: dl_url.into(),
        private: false,
    }));
    assert!(rt.state.toast.active().is_some_and(|t| t.is_persistent() && t.message.contains("report.pdf")));
    assert!(texts_in(&rt, "notice").iter().any(|t| t == "Retry"));

    // 4. A transient CopyUrl holds the error and restores it automatically via virtual clock expiry (>4s).
    rt.update(|s, tx| s.run(lointain_core::commands::Action::CopyUrl, tx));
    settle(&mut rt);
    assert_eq!(rt.state.toast.active().map(|t| t.kind), Some(lointain_core::toast::ToastKind::Success));
    assert!(rt.state.toast.held_error().is_some_and(|e| e.message.contains("report.pdf")));
    for _ in 0..50 {
        rt.frame(0.1);
    }
    assert_eq!(rt.state.toast.active().map(|t| t.kind), Some(lointain_core::toast::ToastKind::Error), "held error must return after 4s expiry");
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("report.pdf")));

    // 4b. Persistent error must NOT auto-dismiss even after 10s of virtual clock frames.
    for _ in 0..100 {
        rt.frame(0.1);
    }
    assert_eq!(rt.state.toast.active().map(|t| t.kind), Some(lointain_core::toast::ToastKind::Error), "persistent error must stay after 10s");

    // 5. Clicking Retry sends StartDownload without navigating or replacing the active page, and
    //    shows "Retrying report.pdf…" while keeping the failed download row until succeeded.
    click_label(&mut rt, "Retry download");
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("Retrying report.pdf")));
    assert!(rt.state.toast.held_error().is_none(), "old download error cleared once retry starts");
    assert!(rt.state.downloads.iter().any(|d| d.id == 9), "failed download row stays until retry succeeds");

    // 5b. When a new download of the same URL succeeds (id 10), stale failed card (id 9) and any
    //     old failed error are cleared, and "Downloaded report.pdf" offers Show in Finder.
    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 10,
        tab: Some(tab_page(TAB)),
        name: "report.pdf".into(),
        path: "/tmp/report.pdf".into(),
        received: 100,
        total: 1000,
        speed: 500,
        state: lointain_engine::DownloadState::Going,
        url: dl_url.into(),
        private: false,
    }));
    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 10,
        tab: Some(tab_page(TAB)),
        name: "report.pdf".into(),
        path: "/tmp/report.pdf".into(),
        received: 1000,
        total: 1000,
        speed: 0,
        state: lointain_engine::DownloadState::Done,
        url: dl_url.into(),
        private: false,
    }));
    assert!(rt.state.toast.active().is_some_and(|t| t.message == "Downloaded report.pdf"));
    assert!(texts_in(&rt, "notice").iter().any(|t| t == "Show in Finder"));
    assert!(rt.state.downloads.iter().all(|d| d.id != 9), "stale failed download row removed on redownload success");

    // 6. Command-bar Action::DismissToast and Escape both dismiss active toasts.
    rt.update(|s, _| s.warn("Something went wrong"));
    settle(&mut rt);
    rt.update(|s, tx| s.run(lointain_core::commands::Action::DismissToast, tx));
    settle(&mut rt);
    assert!(rt.state.toast.is_empty(), "Action::DismissToast must dismiss active toast");

    rt.update(|s, _| s.warn("Another error"));
    settle(&mut rt);
    key(&mut rt, Key::Escape, false);
    assert!(rt.state.toast.is_empty(), "Escape must dismiss active toast");

    // 7. Undo button disappears when undo state is cleared.
    rt.update(|s, _| {
        s.undo = None;
        s.notify_undo("Moved to Work");
    });
    settle(&mut rt);
    assert!(!texts_in(&rt, "notice").iter().any(|t| t == "Undo"), "dead Undo button must not render when s.undo is None");

    // 8. Long 30-word keychain warning wraps inside the pill and keeps Dismiss button strictly inside pill bounds.
    rt.update(|s, _| s.warn("No page has loaded yet. macOS may be asking for your password for \"Chromium Safe Storage\", maybe on another display: choose Always Allow. If not, the network may just be slow."));
    settle(&mut rt);
    let pill_el = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("notice")).expect("notice pill");
    let dismiss_el = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("toast-dismiss")).expect("dismiss button");
    assert!(pill_el.rect[2] <= lointain::toast::PILL_MAX_W + 1.0, "long pill width {} must stay <= PILL_MAX_W", pill_el.rect[2]);
    assert!(pill_el.rect[3] > 50.0, "long message must wrap onto multiple lines (got h={})", pill_el.rect[3]);
    assert!(
        dismiss_el.rect[0] + dismiss_el.rect[2] <= pill_el.rect[0] + pill_el.rect[2] + 0.5,
        "dismiss button {:?} must sit strictly inside pill {:?}",
        dismiss_el.rect,
        pill_el.rect
    );

    played_to_the_end(&replay, "toast-flows");
}

/// Private browsing leaves no private download errors or URLs behind when it ends.
#[test]
fn toast_private_download_error_never_leaks_after_end_private() {
    let secret = "https://secret.example/private-report.pdf";
    let more = [
        Command::FocusUi,
        Command::EndPrivate,
        Command::FocusPage(tab_page(TAB)),
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    assert!(rt.state.b.in_private());

    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 42,
        tab: None,
        name: "private-report.pdf".into(),
        path: "/tmp/private-report.pdf".into(),
        received: 0,
        total: 500,
        speed: 0,
        state: lointain_engine::DownloadState::Failed,
        url: secret.into(),
        private: true,
    }));
    assert!(rt.state.toast.active().is_some_and(|t| t.private && t.message.contains("private-report.pdf")));

    rt.update(|s, _| s.end_private());
    settle(&mut rt);
    assert!(!rt.state.b.in_private());
    assert!(rt.state.toast.held_error().is_none(), "private error must not be held after end_private");
    assert!(rt.state.downloads.iter().all(|d| d.id != 42), "private download must be dropped on end_private");

    // A late Chromium callback must not repopulate a closed private session.
    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 42,
        tab: None,
        name: "private-report.pdf".into(),
        path: "/tmp/private-report.pdf".into(),
        received: 500,
        total: 500,
        speed: 0,
        state: lointain_engine::DownloadState::Done,
        url: String::new(),
        private: true,
    }));
    assert!(rt.state.downloads.iter().all(|d| d.id != 42));
    assert!(rt.state.toast.active_for(true).is_none_or(|t| !t.private));

    // Advance past 4s: "Private browsing ended" expires to empty, never restoring the private error.
    for _ in 0..50 {
        rt.frame(0.1);
    }
    assert!(rt.state.toast.is_empty(), "private error must never reappear: {:?}", rt.state.toast.active());
    played_to_the_end(&replay, "toast-private-no-leak");
}

/// Crash recovery targets the specific crashed tab without a duplicate crash toast: clicking
/// Reload sends Reload(TAB), successful Loaded clears recovery, and closing the tab cleans up.
#[test]
fn toast_crash_reload_and_clear_on_load_or_close() {
    let more = [
        Command::Reload(tab_page(TAB)),
        Command::CloseTab(tab_page(TAB)),
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});

    // 1. Crash shows native in-pane recovery (no duplicate toast); clicking Reload sends Command::Reload(TAB).
    deliver(&mut rt, &replay, Event::Crashed(tab_page(TAB)));
    assert!(rt.state.toast.is_empty(), "native crash recovery must not show a duplicate crash toast");
    assert!(rt.state.is_recovery_tab(TabId(TAB)));
    click_label(&mut rt, "Reload");
    assert!(rt.state.pages.recovery(TabId(TAB)).is_some_and(|r| r.retrying), "retry stays in Loading… until Chromium confirms");

    // 2. A successful load on the crashed tab clears its recovery state automatically.
    deliver(&mut rt, &replay, Event::Loaded(tab_page(TAB)));
    assert!(!rt.state.is_recovery_tab(TabId(TAB)), "successful load must clear crash recovery");
    assert!(!rt.state.is_failed(TabId(TAB)));

    // 3. Closing a crashed tab clears its recovery state cleanly.
    deliver(&mut rt, &replay, Event::Crashed(tab_page(TAB)));
    assert!(rt.state.is_recovery_tab(TabId(TAB)));
    rt.update(|s, _| s.close(lointain_core::TabId(TAB)));
    settle(&mut rt);
    assert!(!rt.state.is_recovery_tab(TabId(TAB)), "closing crashed tab must clear recovery state");
    let notice = rt.state.visible_toast().expect("closing the crashed tab offers Undo");
    assert_eq!(notice.message, "Tab closed");
    assert_eq!(notice.action, Some(lointain_core::toast::ToastAction::Undo));
    played_to_the_end(&replay, "toast-crash-scope");
}

/// Retry from Settings skips the non-CEF Settings tab and dispatches StartDownload on a live
/// Chromium tab; dismissing the failed download card clears its toast so Retry is never dead.
#[test]
fn toast_retry_from_settings_and_after_card_dismiss() {
    let dl_url = "https://example.com/archive.zip";
    let more = [
        Command::ClosePopover,
        Command::FocusUi,
        Command::StartDownload { tab: tab_page(TAB), url: dl_url.into() },
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});

    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 21,
        tab: Some(tab_page(TAB)),
        name: "archive.zip".into(),
        path: "/tmp/archive.zip".into(),
        received: 0,
        total: 1000,
        speed: 0,
        state: lointain_engine::DownloadState::Failed,
        url: dl_url.into(),
        private: false,
    }));
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("archive.zip")));

    // Switch to native Settings tab (no CEF host), then click Retry: must target live TAB (3), not Settings (4).
    rt.update(|s, _| s.open_settings());
    settle(&mut rt);
    assert!(rt.state.settings_active());
    click_label(&mut rt, "Retry download");
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("Retrying archive.zip")));

    // A second failed download dismissed from the sidebar also clears its toast.
    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 22,
        tab: Some(tab_page(TAB)),
        name: "other.zip".into(),
        path: "/tmp/other.zip".into(),
        received: 0,
        total: 500,
        speed: 0,
        state: lointain_engine::DownloadState::Failed,
        url: "https://example.com/other.zip".into(),
        private: false,
    }));
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("other.zip")));
    rt.update(|s, _| lointain::downloads::dismiss(s, 22));
    settle(&mut rt);
    assert!(rt.state.toast.is_empty(), "dismissing failed download card must clear its toast");

    // "Clear finished" in the downloads sidebar also clears failed download toasts.
    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 23,
        tab: Some(tab_page(TAB)),
        name: "clearme.zip".into(),
        path: "/tmp/clearme.zip".into(),
        received: 0,
        total: 500,
        speed: 0,
        state: lointain_engine::DownloadState::Failed,
        url: "https://example.com/clearme.zip".into(),
        private: false,
    }));
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("clearme.zip")));
    click_label(&mut rt, "Clear finished downloads");
    assert!(rt.state.toast.is_empty(), "Clear finished must clear failed download toasts");

    // A stale RetryDownload toast with no backing download row hides its Retry button and dismisses cleanly if invoked.
    rt.update(|s, _| s.warn_action("Download failed — ghost.zip", lointain_core::toast::ToastAction::RetryDownload(999)));
    settle(&mut rt);
    assert!(!texts_in(&rt, "notice").iter().any(|t| t == "Retry"), "dead Retry button must not render when download row is absent");
    rt.update(|s, tx| s.run_toast_action(&lointain_core::toast::ToastAction::RetryDownload(999), tx));
    settle(&mut rt);
    assert!(rt.state.toast.is_empty(), "invoking dead RetryDownload must dismiss the stale toast");

    played_to_the_end(&replay, "toast-retry-honest");
}

/// Retrying a private download from a Settings tab inside the private space targets the live
/// private tab (never a normal tab), and the default `toast.dismiss` shortcut (`⌃⌘.`) dismisses
/// a persistent error even when a Chromium page holds keyboard focus.
#[test]
fn toast_private_retry_from_settings_and_page_dismiss_chord() {
    let secret = "https://private.example/secret.pdf";
    let more = [
        Command::FocusUi,
        Command::CreatePrivateTab { tab: tab_page(5), url: "https://private.example/".into() },
        Command::FocusPage(tab_page(5)),
        Command::ClosePopover,
        Command::FocusUi,
        Command::StartDownload { tab: tab_page(5), url: secret.into() },
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});

    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    rt.update(|s, _| s.open_tab("https://private.example/"));
    settle(&mut rt);

    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 51,
        tab: None,
        name: "secret.pdf".into(),
        path: "/tmp/secret.pdf".into(),
        received: 0,
        total: 500,
        speed: 0,
        state: lointain_engine::DownloadState::Failed,
        url: secret.into(),
        private: true,
    }));
    assert!(rt.state.toast.active().is_some_and(|t| t.private && t.message.contains("secret.pdf")));

    // Open Settings inside private space, then Retry: must target private tab 5, not normal tab 3.
    rt.update(|s, _| s.open_settings());
    settle(&mut rt);
    assert!(rt.state.settings_active());
    click_label(&mut rt, "Retry download");
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("Retrying secret.pdf")));

    // Page-side shortcut `toast.dismiss` (`⌃⌘.`) dismisses a persistent error even while Chromium has focus.
    rt.update(|s, _| s.warn("config.toml: line 9 syntax error"));
    settle(&mut rt);
    assert!(rt.state.toast.active().is_some_and(|t| t.is_persistent()));
    deliver(&mut rt, &replay, Event::Shortcut("toast.dismiss".into()));
    assert!(rt.state.toast.is_empty(), "page-side toast.dismiss shortcut must dismiss persistent error");

    played_to_the_end(&replay, "toast-private-retry-and-dismiss");
}

/// Private downloads started while viewing a normal space still get tagged private (never outliving
/// `end_private`), private toasts hide while viewing a normal space (no shoulder-surfing or dead
/// Retry), and retrying a normal download while on a live private tab targets the normal tab.
#[test]
fn toast_private_download_isolation_and_active_tab_retry_parity() {
    let secret = "https://private.example/secret.pdf";
    let normal_dl = "https://www.gnu.org/normal.zip";
    let more = [
        Command::FocusUi,
        Command::CreatePrivateTab { tab: tab_page(5), url: "https://private.example/".into() },
        Command::FocusPage(tab_page(5)),
        Command::FocusPage(tab_page(TAB)),
        Command::FocusPage(tab_page(5)),
        Command::CloseTab(tab_page(5)),
        Command::EndPrivate,
        Command::FocusPage(tab_page(TAB)),
        Command::FocusUi,
        Command::EndPrivate,
        Command::FocusPage(tab_page(TAB)),
        Command::FocusUi,
        Command::CreatePrivateTab { tab: tab_page(8), url: "https://private.example/".into() },
        Command::FocusPage(tab_page(8)),
        Command::StartDownload { tab: tab_page(TAB), url: normal_dl.into() },
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});

    // 1. Open private space + private page (tab 5), then switch back to Personal (tab 3).
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    rt.update(|s, _| s.open_tab("https://private.example/"));
    settle(&mut rt);
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    assert!(!rt.state.b.in_private());

    // 2. Private page's download fails while Personal space is on screen (Chromium sets `private: true`):
    //    tagged private, hidden in Personal (both toast and sidebar card), and `⌃⌘.` in Personal must not destroy it.
    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 77,
        tab: None,
        name: "secret.pdf".into(),
        path: "/tmp/secret.pdf".into(),
        received: 0,
        total: 500,
        speed: 0,
        state: lointain_engine::DownloadState::Failed,
        url: secret.into(),
        private: true,
    }));
    assert!(rt.state.downloads.iter().any(|d| d.id == 77 && d.private), "private download must honor Chromium's d.private flag");
    assert!(texts_in(&rt, "notice").is_empty(), "private toast must stay hidden while viewing a normal space");
    assert!(!texts_in(&rt, "downloads").iter().any(|t| t == "secret.pdf"), "private download card must stay hidden in normal sidebar");
    deliver(&mut rt, &replay, Event::Shortcut("toast.dismiss".into()));
    assert!(rt.state.toast.active_for(true).is_some_and(|t| t.message.contains("secret.pdf")), "ctrl+cmd+. in Personal must not dismiss a hidden private toast");

    // Switching back to Private restores the private toast; a normal download (`private: false`) starting
    // while Private is on screen stays normal, is not hidden/replaced by private toasts, and survives `end_private`.
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    assert!(texts_in(&rt, "notice").iter().any(|t| t.contains("secret.pdf")));
    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 88,
        tab: Some(tab_page(TAB)),
        name: "normal.zip".into(),
        path: "/tmp/normal.zip".into(),
        received: 0,
        total: 1000,
        speed: 0,
        state: lointain_engine::DownloadState::Failed,
        url: normal_dl.into(),
        private: false,
    }));
    assert!(rt.state.downloads.iter().any(|d| d.id == 88 && !d.private), "normal download starting while Private is on screen must stay normal");
    rt.update(|s, _| s.end_private());
    settle(&mut rt);
    assert!(rt.state.downloads.iter().all(|d| d.id != 77), "private download must be purged on end_private");
    assert!(rt.state.downloads.iter().any(|d| d.id == 88 && !d.private), "normal download must survive end_private");
    for _ in 0..60 {
        rt.frame(0.1);
    }
    assert!(texts_in(&rt, "notice").iter().any(|t| t.contains("normal.zip")), "normal error must return after Private browsing ended expires");

    // 3. Stepping into an empty Private space and right back out (⇧⌘N, ⇧⌘N) must keep the unread
    //    normal error on screen (never clearing the normal lane).
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    assert!(rt.state.b.in_private());
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    assert!(!rt.state.b.in_private());
    assert!(texts_in(&rt, "notice").iter().any(|t| t.contains("normal.zip")), "empty private round-trip must preserve unread normal error");

    // 4. Switch to a live private tab (tab 8, NOT Settings), and click Retry on the normal error:
    //    the active-tab privacy filter must skip private tab 8 and send StartDownload to normal TAB (3).
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    rt.update(|s, _| s.open_tab("https://private.example/"));
    settle(&mut rt);
    assert!(rt.state.b.in_private() && !rt.state.settings_active());
    click_label(&mut rt, "Retry download");
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("Retrying normal.zip")));

    played_to_the_end(&replay, "toast-private-isolation-and-active-tab-parity");
}

/// Clear finished in a normal space removes only visible finished entries and their normal
/// notifications without touching hidden private entries or private notifications; retry and
/// completion clear stale failures strictly within their own private boundary.
#[test]
fn download_clear_finished_and_retry_completion_respect_private_boundary() {
    let shared_url = "https://example.com/shared.pdf";
    let more = [
        Command::FocusUi,
        Command::CreatePrivateTab { tab: tab_page(5), url: "https://private.example/".into() },
        Command::FocusPage(tab_page(5)),
        Command::FocusPage(tab_page(TAB)),
        Command::FocusPage(tab_page(5)),
        Command::StartDownload { tab: tab_page(5), url: shared_url.into() },
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});

    // Open private session with one live private tab (tab 5), then return to Personal (tab 3).
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    rt.update(|s, _| s.open_tab("https://private.example/"));
    settle(&mut rt);
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    assert!(!rt.state.b.in_private());

    let mk = |id, name: &str, state, url: &str, private| lointain_engine::Download {
        id,
        tab: if private { Some(tab_page(5)) } else { Some(tab_page(TAB)) },
        name: name.into(),
        path: format!("/tmp/{name}"),
        received: if state == lointain_engine::DownloadState::Done { 1000 } else { 200 },
        total: 1000,
        speed: 100,
        state,
        url: url.into(),
        private,
    };

    // Normal downloads: one running (10), one failed on shared_url (11).
    deliver(&mut rt, &replay, Event::Download(mk(10, "normal-running.zip", lointain_engine::DownloadState::Going, "https://example.com/run.zip", false)));
    deliver(&mut rt, &replay, Event::Download(mk(11, "normal-failed.pdf", lointain_engine::DownloadState::Failed, shared_url, false)));
    // Hidden private downloads: one running (20), one failed on the SAME shared_url (21), one done (22).
    deliver(&mut rt, &replay, Event::Download(mk(20, "secret-running.zip", lointain_engine::DownloadState::Going, "https://private.example/run.zip", true)));
    deliver(&mut rt, &replay, Event::Download(mk(21, "secret-failed.pdf", lointain_engine::DownloadState::Failed, shared_url, true)));
    deliver(&mut rt, &replay, Event::Download(mk(22, "secret-done.pdf", lointain_engine::DownloadState::Done, "https://private.example/done.pdf", true)));
    // Re-deliver private failure so private lane holds the unread failure for id 21.
    deliver(&mut rt, &replay, Event::Download(mk(23, "secret-failed-2.pdf", lointain_engine::DownloadState::Failed, shared_url, true)));

    // 1. In normal space, Clear finished removes ONLY normal finished/failed (id 11) and its toast.
    //    Running normal (10) AND all hidden private entries (20, 21, 22, 23) + private failure toast stay intact.
    click_label(&mut rt, "Clear finished downloads");
    assert!(rt.state.downloads.iter().all(|d| d.id != 11), "visible normal failed download cleared");
    assert!(rt.state.downloads.iter().any(|d| d.id == 10 && !d.private), "running normal download kept");
    for pid in [20, 21, 22, 23] {
        assert!(rt.state.downloads.iter().any(|d| d.id == pid && d.private), "hidden private download {pid} must not be lost");
    }
    assert!(rt.state.toast.active_for(false).is_none(), "normal failed toast cleared");
    assert!(
        rt.state.toast.active_for(true).is_some_and(|t| t.private && t.message.contains("secret-failed-2.pdf")),
        "hidden private failure toast must survive Clear finished in normal space"
    );

    // 2. Normal completion for shared_url must NOT clear hidden private failures or private failure toasts.
    deliver(&mut rt, &replay, Event::Download(mk(12, "shared.pdf", lointain_engine::DownloadState::Going, shared_url, false)));
    deliver(&mut rt, &replay, Event::Download(mk(12, "shared.pdf", lointain_engine::DownloadState::Done, shared_url, false)));
    assert!(rt.state.downloads.iter().any(|d| d.id == 21 && d.private), "normal completion must not remove private failure 21");
    assert!(rt.state.downloads.iter().any(|d| d.id == 23 && d.private), "normal completion must not remove private failure 23");
    assert!(
        rt.state.toast.active_for(true).is_some_and(|t| t.private && t.message.contains("secret-failed-2.pdf")),
        "normal completion must not clear private failure toast"
    );

    // 3. Switch to Private, click Retry on the private failure, then complete the private redownload:
    //    clears stale private failures (21, 23) without touching normal completed download (12).
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    assert!(texts_in(&rt, "notice").iter().any(|t| t.contains("secret-failed-2.pdf")));
    click_label(&mut rt, "Retry download");
    assert!(rt.state.toast.active_for(true).is_some_and(|t| t.private && t.message.contains("Retrying secret-failed-2.pdf")));
    deliver(&mut rt, &replay, Event::Download(mk(24, "shared.pdf", lointain_engine::DownloadState::Going, shared_url, true)));
    deliver(&mut rt, &replay, Event::Download(mk(24, "shared.pdf", lointain_engine::DownloadState::Done, shared_url, true)));
    assert!(rt.state.downloads.iter().all(|d| d.id != 21 && d.id != 23), "private completion clears stale private failures for same URL");
    assert!(rt.state.downloads.iter().any(|d| d.id == 12 && !d.private), "private completion keeps normal downloads intact");
    assert!(texts_in(&rt, "notice").iter().any(|t| t == "Show in Finder"), "private completion toast offers Show in Finder");

    played_to_the_end(&replay, "download-clear-and-retry-private-boundary");
}

/// Inline PDF preview against Chromium's recorded answers: open sample.pdf from the command bar,
/// verify sidebar title and zero downloads, find text inside the PDF, zoom, and stop finding.
#[test]
fn pdf_previews_in_tab_with_title_find_and_zoom() {
    use lointain::find::Found;
    let (mut rt, replay) = app(trace("pdf-preview.jsonl"));
    open_from_bar(&mut rt, "http://127.0.0.1:47183/sample.pdf");
    assert!(rt.state.downloads.is_empty(), "inline PDF must preview, not download");
    let row = tab_row_texts(&rt, TAB);
    assert!(row.iter().any(|t| t == "sample.pdf"), "sidebar shows PDF filename even with internal title; got {row:?}");

    key(&mut rt, Key::Command('f'), true);
    for c in "ALPHA".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    settle(&mut rt);
    assert_eq!(rt.state.find.found, Some(Found { count: 1, active: 0 }));
    // Intermediate (0, 0, last=false) update from Chromium PDF viewer must not flash "No matches".
    replay.borrow_mut().deliver(lointain_engine::Event::Found { tab: tab_page(TAB), count: 0, active: 0, last: false });
    settle(&mut rt);
    assert_eq!(rt.state.find.found, Some(Found { count: 1, active: 0 }));
    let count = texts_in(&rt, "find-count").concat();
    assert_eq!(count, "1 / 1", "find pill shows PDF match count; got {count:?}");
    let pill = texts_in(&rt, "find");
    assert!(!pill.iter().any(|t| t == "No matches"), "find pill must not flash No matches; got {pill:?}");

    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    shortcut(&mut rt, &replay, "page.zoom_in");
    shortcut(&mut rt, &replay, "page.zoom_reset");
    settle(&mut rt);
    played_to_the_end(&replay, "pdf-preview.jsonl");
}

/// Print command reaches a PDF tab.
#[test]
fn pdf_tab_receives_print_command() {
    use lointain_engine::Command as C;
    let mut steps = trace("pdf-preview.jsonl");
    steps.push(Step::Sent(C::Print(tab_page(TAB))));
    let (mut rt, replay) = app(steps);
    open_from_bar(&mut rt, "http://127.0.0.1:47183/sample.pdf");
    key(&mut rt, Key::Command('f'), true);
    for c in "ALPHA".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    settle(&mut rt);
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    shortcut(&mut rt, &replay, "page.zoom_in");
    shortcut(&mut rt, &replay, "page.zoom_reset");
    shortcut(&mut rt, &replay, "page.print");
    settle(&mut rt);
    played_to_the_end(&replay, "pdf-preview-print");
}

/// Clicking a finished PDF download card previews it in a new Lointain tab with a clean decoded
/// filename in the sidebar and address pill; when preview_pdfs is false it does not open a tab.
#[test]
fn clicking_finished_pdf_download_previews_in_tab() {
    use lointain_engine::{Command as C, Download, DownloadState, Event as E};
    let steps = vec![
        Step::Got(E::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: tab_page(TAB), url: "file:///tmp/Quarterly%20Report.pdf#navpanes=0".into(), jar: 0 }),
        Step::Got(E::Loading { tab: tab_page(TAB), loading: true, back: false, forward: false, secure: false }),
        Step::Got(E::Url(tab_page(TAB), "file:///tmp/Quarterly%20Report.pdf#navpanes=0".into())),
        Step::Got(E::Loading { tab: tab_page(TAB), loading: false, back: false, forward: false, secure: false }),
        Step::Got(E::Title(tab_page(TAB), "Microsoft Word - Q4_Draft.docx".into())),
        Step::Sent(C::FocusPage(tab_page(TAB))),
        Step::Sent(C::FocusPage(tab_page(TAB))),
    ];
    let (mut rt, replay) = app(steps);
    settle(&mut rt);
    replay.borrow_mut().deliver(E::Download(Download {
        id: 1,
        tab: None,
        name: "Quarterly Report.pdf".into(),
        path: "/tmp/Quarterly Report.pdf".into(),
        received: 4200,
        total: 4200,
        speed: 0,
        state: DownloadState::Done,
        url: "https://example.com/Quarterly%20Report.pdf".into(),
        private: false,
    }));
    settle(&mut rt);
    rt.click("download-1");
    settle(&mut rt);
    let row = tab_row_texts(&rt, TAB);
    assert!(row.iter().any(|t| t == "Quarterly Report.pdf"), "sidebar shows clean decoded PDF filename; got {row:?}");
    let addr = texts_in(&rt, "address");
    assert!(addr.iter().any(|t| t == "Quarterly Report.pdf"), "address pill shows decoded filename; got {addr:?}");
    // Clicking the same finished PDF card again selects the existing tab instead of opening a duplicate.
    let count_after_first = rt.state.b.tabs.len();
    rt.click("download-1");
    settle(&mut rt);
    assert_eq!(rt.state.b.tabs.len(), count_after_first, "second click must reuse existing PDF tab");
    played_to_the_end(&replay, "download-pdf-preview");

    // With preview_pdfs disabled, clicking a PDF download card does NOT open a tab
    // (replay fails on any unexpected CreateTab).
    let (mut rt_off, replay_off) = app_with(
        vec![Step::Got(E::Ready), Step::Sent(C::SetColorScheme(None))],
        World::default(),
        |s| { let _ = s.set_setting("downloads.preview_pdfs", lointain_core::config_edit::TomlValue::Bool(false)); },
    );
    settle(&mut rt_off);
    replay_off.borrow_mut().deliver(E::Download(Download {
        id: 2,
        tab: None,
        name: "Quarterly Report.pdf".into(),
        path: "/nonexistent-lointain-test/Quarterly Report.pdf".into(),
        received: 4200,
        total: 4200,
        speed: 0,
        state: DownloadState::Done,
        url: "https://example.com/Quarterly%20Report.pdf".into(),
        private: false,
    }));
    settle(&mut rt_off);
    let before = rt_off.state.b.tabs.len();
    rt_off.click("download-2");
    settle(&mut rt_off);
    assert_eq!(rt_off.state.b.tabs.len(), before, "disabled preview_pdfs must not open a tab");
    played_to_the_end(&replay_off, "download-pdf-preview-off");
}

/// With preview_pdfs disabled, pressing Enter on a typed local PDF path in the bar does NOT open
/// a Chromium tab (avoids leaving a blank tab behind).
#[test]
fn typing_local_pdf_path_with_preview_off_does_not_open_tab() {
    use lointain_engine::{Command as C, Event as E};
    let steps = vec![
        Step::Got(E::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusUi),
    ];
    let (mut rt, replay) = app_with(steps, World::default(), |s| { let _ = s.set_setting("downloads.preview_pdfs", lointain_core::config_edit::TomlValue::Bool(false)); });
    open_from_bar(&mut rt, "/nonexistent-lointain-test/My Doc.pdf");
    assert!(rt.state.b.tabs.is_empty(), "preview_pdfs=false must not create a tab for local PDFs");
    played_to_the_end(&replay, "local-pdf-path-off");
}

/// Opening a local PDF via macOS OpenUrl (`odoc` / Finder Open With) previews it in a new tab.
#[test]
fn opening_local_pdf_from_another_app_previews_in_tab() {
    use lointain_engine::{Command as C, Event as E};
    let steps = vec![
        Step::Got(E::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: tab_page(TAB), url: "file:///tmp/From%20Finder.pdf#navpanes=0".into(), jar: 0 }),
        Step::Got(E::Url(tab_page(TAB), "file:///tmp/From%20Finder.pdf#navpanes=0".into())),
        Step::Got(E::Loading { tab: tab_page(TAB), loading: false, back: false, forward: false, secure: false }),
        Step::Sent(C::FocusPage(tab_page(TAB))),
        Step::Sent(C::Activate),
    ];
    let (mut rt, replay) = app(steps);
    settle(&mut rt);
    replay.borrow_mut().deliver(E::OpenUrl("file:///tmp/From%20Finder.pdf".into()));
    settle(&mut rt);
    let row = tab_row_texts(&rt, TAB);
    assert!(row.iter().any(|t| t == "From Finder.pdf"), "OpenUrl PDF shows decoded name; got {row:?}");
    played_to_the_end(&replay, "open-url-pdf");
}

/// Typing a local PDF path (with spaces) in the command bar opens it as a percent-encoded file:// tab.
#[test]
fn typing_local_pdf_path_in_bar_opens_file_url_tab() {
    use lointain_engine::{Command as C, Event as E};
    let steps = vec![
        Step::Got(E::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusUi),
        Step::Sent(C::CreateTab { tab: tab_page(TAB), url: "file:///tmp/My%20Doc.pdf#navpanes=0".into(), jar: 0 }),
        Step::Got(E::Url(tab_page(TAB), "file:///tmp/My%20Doc.pdf#navpanes=0".into())),
        Step::Got(E::Loading { tab: tab_page(TAB), loading: false, back: false, forward: false, secure: false }),
        Step::Sent(C::FocusPage(tab_page(TAB))),
    ];
    let (mut rt, replay) = app(steps);
    open_from_bar(&mut rt, "/tmp/My Doc.pdf");
    let row = tab_row_texts(&rt, TAB);
    assert!(row.iter().any(|t| t == "My Doc.pdf"), "local file PDF tab shows decoded filename; got {row:?}");
    assert_eq!(rt.state.b.tab(TabId(TAB)).unwrap().url, "file:///tmp/My%20Doc.pdf", "Tab.url stays clean without #navpanes=0");
    assert!(rt.state.history.iter().all(|h| !h.url.contains("#navpanes=0")), "history never stores #navpanes=0");
    played_to_the_end(&replay, "local-pdf-path");
}

/// Private PDF preview renders inside the private space, keeps the URL out of history, and cleans up on EndPrivate.
#[test]
fn pdf_private_preview_stays_out_of_history() {
    let (mut rt, replay) = app(trace("pdf-private.jsonl"));
    settle(&mut rt);
    private_key(&mut rt);
    assert!(rt.state.b.in_private());
    open_from_bar(&mut rt, "http://127.0.0.1:47183/sample.pdf");
    assert!(rt.state.downloads.is_empty(), "private inline PDF must preview, not download");
    assert!(!rt.state.history.iter().any(|h| h.url.contains("sample.pdf")), "private PDF must not enter history");
    let row = tab_row_texts(&rt, 4);
    assert!(row.iter().any(|t| t == "sample.pdf"), "private sidebar shows PDF filename; got {row:?}");
    shortcut(&mut rt, &replay, "tab.close");
    settle(&mut rt);
    assert!(!rt.state.b.in_private());
    played_to_the_end(&replay, "pdf-private.jsonl");
}

/// An SPA that calls `window.open("about:blank", "_blank")` and then navigates the window to a
/// `blob:` PDF URL is adopted via `PageKey::Stray` into a real Lointain tab.
#[test]
fn stray_popup_navigating_to_blob_pdf_opens_in_tab() {
    use lointain_engine::{Command as C, Event as E, PageKey};
    let blob = "blob:https://shop.sbb.ch/1bc82cbd-f0eb-4156-8732-342e91e3d738";
    let steps = vec![
        Step::Got(E::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: tab_page(TAB), url: blob.into(), jar: 0 }),
        Step::Got(E::Loading { tab: tab_page(TAB), loading: true, back: false, forward: false, secure: true }),
        Step::Got(E::Url(tab_page(TAB), blob.into())),
        Step::Got(E::Loading { tab: tab_page(TAB), loading: false, back: false, forward: false, secure: true }),
        Step::Got(E::Title(tab_page(TAB), "Billet CFF.pdf".into())),
    ];
    let (mut rt, replay) = app(steps);
    settle(&mut rt);
    replay.borrow_mut().deliver(E::OpenTab { from: PageKey::Stray, url: blob.into(), foreground: true, private: false });
    settle(&mut rt);
    let row = tab_row_texts(&rt, TAB);
    assert!(row.iter().any(|t| t == "Billet CFF.pdf"), "adopted blob PDF tab shows title; got {row:?}");
    let addr = texts_in(&rt, "address");
    assert!(addr.iter().any(|t| t == "shop.sbb.ch"), "address pill shows origin host; got {addr:?}");
    played_to_the_end(&replay, "stray-blob-pdf");
}

/// Focused mode (collapsed sidebar): top-right Find trigger opens Find in page, compact Previous /
/// Next / Close buttons drive Chromium's Find engine (staying disabled when empty or at 0 matches),
/// ⌘G / ⇧⌘G step matches, and closing clears highlights and restores focus to the page.
#[test]
fn collapsed_strip_find_trigger_and_compact_prev_next_close_buttons() {
    let f = |text: &str, forward: bool, next: bool| Command::Find { tab: tab_page(TAB), text: text.into(), forward, next };
    let more = [
        Command::ClosePopover,
        f("g", true, false),
        f("g", true, true),
        f("g", false, true),
        f("g", true, true),
        f("g", false, true),
        f("", true, false),
        Command::StopFinding(tab_page(TAB)),
        Command::FocusPage(tab_page(TAB)),
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    // Collapse the sidebar into Focused Mode.
    rt.update(|s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx));
    for _ in 0..40 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.presented("collapsed-strip").is_some(), "collapsed strip is visible");
    assert!(rt.presented("strip-find").is_some(), "top-right Find trigger is visible");

    // Click top-right Find trigger to open Find in page (empty state).
    click_label(&mut rt, "Find in page");
    assert!(rt.state.bar.open && rt.state.bar.mode == lointain::state::BarMode::Find);
    assert!(rt.presented("find-count").is_none(), "empty query shows no counter");
    // Disabled Previous / Next buttons must not send Find commands while empty.
    click_label(&mut rt, "Previous match");
    click_label(&mut rt, "Next match");

    // Type a query -> Chromium searches; deliver 0 matches -> disabled prev/next stay silent.
    key(&mut rt, Key::Text("g".into()), false);
    deliver(&mut rt, &replay, Event::Found { tab: tab_page(TAB), count: 0, active: 0, last: true });
    assert!(texts_in(&rt, "find").iter().any(|t| t == "No matches"));
    click_label(&mut rt, "Previous match");
    click_label(&mut rt, "Next match");

    // Deliver 3 matches -> counter reads "1 / 3" (accessible "1 of 3"); Next and Previous buttons step and preserve input focus.
    deliver(&mut rt, &replay, Event::Found { tab: tab_page(TAB), count: 3, active: 1, last: true });
    assert_eq!(texts_in(&rt, "find-count").concat(), "1 / 3", "{:?}", texts_in(&rt, "find"));
    click_label(&mut rt, "Next match");
    assert!(rt.elements().iter().any(|e| e.focused && e.path.contains(lointain::bar::INPUT)), "Next keeps input focus");
    click_label(&mut rt, "Previous match");
    assert!(rt.elements().iter().any(|e| e.focused && e.path.contains(lointain::bar::INPUT)), "Previous keeps input focus");

    // Keyboard equivalents: ⌘G (next) and ⇧⌘G (previous).
    rt.key(KeyEvent { key: Key::Command('g'), mods: Mods { cmd: true, ..Default::default() } });
    settle(&mut rt);
    rt.key(KeyEvent { key: Key::Command('g'), mods: Mods { cmd: true, shift: true, ..Default::default() } });
    settle(&mut rt);

    // Clearing the query clears highlights and returns to empty state.
    key(&mut rt, Key::Backspace, false);
    assert!(rt.state.find.searched.is_empty());
    assert!(rt.presented("find-count").is_none(), "cleared query hides counter");

    // Click Close Find button -> stops finding and closes overlay.
    click_label(&mut rt, "Close Find");
    assert!(!rt.state.bar.open, "Close Find button closed Find");
    played_to_the_end(&replay, "collapsed-find-controls");
}

/// Collapsed strip Back and Forward buttons remain wired to Chromium navigation, and toggling Find
/// while open closes it cleanly.
#[test]
fn collapsed_strip_nav_controls_and_find_toggle() {
    let more = [
        Command::Back(tab_page(TAB)),
        Command::Forward(tab_page(TAB)),
        Command::ClosePopover,
        Command::StopFinding(tab_page(TAB)),
        Command::FocusPage(tab_page(TAB)),
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    deliver(&mut rt, &replay, Event::Loading { tab: tab_page(TAB), loading: false, back: true, forward: true, secure: true });
    rt.update(|s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx));
    for _ in 0..40 {
        rt.frame(1.0 / 60.0);
    }
    click_label(&mut rt, "Back");
    click_label(&mut rt, "Forward");
    // Open then toggle closed via find::toggle (covers both open and close branches).
    rt.update(|s, tx| lointain::find::toggle(s, tx));
    settle(&mut rt);
    assert!(rt.state.bar.open && rt.state.bar.mode == lointain::state::BarMode::Find);
    rt.update(|s, tx| lointain::find::toggle(s, tx));
    settle(&mut rt);
    assert!(!rt.state.bar.open);
    played_to_the_end(&replay, "collapsed-strip-nav-and-toggle");
}

/// The Mac turns dark while Lointain runs, and back: with System the very next frame is drawn dark,
/// the windows' own look is asked for in that frame (`State::scheme`; there are no overlay windows
/// here to hear it), nothing is sent to Chromium, which follows the
/// Mac by itself, and the frames after it do nothing. With Light or Dark picked, nothing changes.
#[test]
fn the_window_turns_with_the_mac() {
    let (mut rt, replay) = after_open_page(&[], |_| {});
    played_to_the_end(&replay, "window-turns-with-mac-open");
    let frame = |rt: &Runtime<State>| lointain::view::look(&rt.state).sidebar.to_oklab()[0];
    let light = frame(&rt);
    // What is on screen, not what was asked for: the colour the words are drawn in right now.
    let words = |rt: &Runtime<State>| {
        let all = rt.elements();
        all.iter().find(|e| e.text.as_deref() == Some("New tab")).and_then(|e| e.text_color).unwrap().to_oklab()[0]
    };
    let redraws = || lointain::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws));
    for dark in [true, false, true] {
        replay.borrow_mut().world.system_dark = dark;
        let before = redraws();
        rt.frame(1.0 / 60.0);
        assert_eq!((rt.state.theme.dark(), rt.state.scheme), (dark, Some((dark, dark))));
        assert_eq!(redraws(), before + 1);
        assert!(if dark { frame(&rt) < 0.35 } else { frame(&rt) == light });
        assert!(if dark { words(&rt) > 0.7 } else { words(&rt) < 0.6 }, "it cuts, with no fade through grey: {}", words(&rt));
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(redraws(), before + 1, "one change, one redraw");
    }
    for (scheme, dark) in [("light", false), ("dark", true)] {
        let _ = rt.state.set_setting("pages.scheme", lointain_core::config_edit::TomlValue::Str(scheme.into()));
        for mac in [false, true] {
            replay.borrow_mut().world.system_dark = mac;
            rt.frame(1.0 / 60.0);
            assert_eq!(rt.state.theme.dark(), dark, "{scheme} on a dark Mac: {mac}");
        }
    }
    // A saved config.toml changes it in the middle of a frame: the glass is told in that same one.
    let _ = std::fs::create_dir_all(&rt.state.dir);
    std::fs::write(rt.state.dir.join("config.toml"), "[pages]\nscheme = \"light\"\n").unwrap();
    rt.state.reload_files = true;
    rt.frame(1.0 / 60.0);
    assert_eq!((rt.state.theme.dark(), rt.state.scheme), (false, Some((false, false))), "the words and the glass turn together");
}

/// A `target="_blank"` tab opened by a page closes itself once a download arrives if it never
/// received a real title or loaded a page (even if Chromium emitted an empty title first),
/// while a tab that showed a real titled page stays open when a download starts from it.
#[test]
fn transient_download_tab_closes_only_if_no_page_titled_or_loaded() {
    use lointain_engine::{Command as C, Download, DownloadState, Event as E};
    let dl_tab = TAB + 1;
    let real_tab = TAB + 2;
    let (mut rt, replay) = after_open_page(
        &[
            C::CreateTab { tab: tab_page(dl_tab), url: "https://example.com/archive.zip".into(), jar: 0 },
            C::CloseTab(tab_page(dl_tab)),
            C::CreateTab { tab: tab_page(real_tab), url: "https://example.com/docs".into(), jar: 0 },
        ],
        |_| {},
    );
    // 1. OpenTab + empty Title + Download: tab never had a real title, so it auto-closes.
    deliver(&mut rt, &replay, E::OpenTab { from: tab_page(TAB), url: "https://example.com/archive.zip".into(), foreground: true, private: false });
    assert_eq!(rt.state.b.active_tab().map(|t| t.id), Some(lointain_core::TabId(dl_tab)));
    deliver(&mut rt, &replay, E::Title(tab_page(dl_tab), String::new()));
    deliver(
        &mut rt,
        &replay,
        E::Download(Download {
            id: 501,
            tab: Some(tab_page(dl_tab)),
            name: "archive.zip".into(),
            path: "/tmp/archive.zip".into(),
            received: 100,
            total: 1000,
            speed: 50,
            state: DownloadState::Going,
            url: "https://example.com/archive.zip".into(),
            private: false,
        }),
    );
    assert!(rt.state.b.tab(lointain_core::TabId(dl_tab)).is_none(), "empty-titled transient download tab must close");
    assert_eq!(rt.state.b.active_tab().map(|t| t.id), Some(lointain_core::TabId(TAB)), "focus returns to the opener tab");
    assert_eq!(rt.state.download_jars.get(&501).copied(), Some(lointain_core::JarId(0)), "jar recorded before closing transient tab");

    // 2. OpenTab + non-empty Title + Download: tab showed a real page, so it must stay open.
    deliver(&mut rt, &replay, E::OpenTab { from: tab_page(TAB), url: "https://example.com/docs".into(), foreground: true, private: false });
    assert_eq!(rt.state.b.active_tab().map(|t| t.id), Some(lointain_core::TabId(real_tab)));
    deliver(&mut rt, &replay, E::Title(tab_page(real_tab), "Docs".into()));
    deliver(
        &mut rt,
        &replay,
        E::Download(Download {
            id: 502,
            tab: Some(tab_page(real_tab)),
            name: "manual.pdf".into(),
            path: "/tmp/manual.pdf".into(),
            received: 100,
            total: 1000,
            speed: 50,
            state: DownloadState::Going,
            url: "https://example.com/manual.pdf".into(),
            private: false,
        }),
    );
    assert!(rt.state.b.tab(lointain_core::TabId(real_tab)).is_some(), "titled tab must stay open when a download starts from it");
    assert_eq!(rt.state.b.active_tab().map(|t| t.id), Some(lointain_core::TabId(real_tab)));
    played_to_the_end(&replay, "transient-download-tab-title-guard");
}
