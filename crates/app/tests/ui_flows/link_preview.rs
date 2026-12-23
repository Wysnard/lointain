//! Seam, replay, lifecycle, privacy, and UI interaction tests for Lointain's native Link Preview
//! and standalone lightweight external-URL window.

use std::cell::RefCell;
use std::rc::Rc;

use lointain::state::State;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_core::url as core_url;
use lointain_core::{Browser, TabId};
use lointain_engine::seam::{Command, Host, Replay, Step};
use lointain_engine::{Event, LINK_PREVIEW_BASE};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime, Tx};

use crate::common::{assert_state_invariants, replay_state, runtime_for, send_key};

fn app(steps: Vec<Step>) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(steps);
    let name = std::thread::current().name().unwrap_or("lp").replace("::", "-");
    let dir = std::env::temp_dir().join(format!("lointain-link-preview-{name}"));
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
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    (rt, replay)
}

fn settle(rt: &mut Runtime<State>) {
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
}

fn deliver(rt: &mut Runtime<State>, replay: &Rc<RefCell<Replay>>, ev: Event) {
    replay.borrow_mut().deliver(ev);
    settle(rt);
}

#[test]
fn pinned_tab_syncs_host_and_opens_preview_without_sidebar_or_history_leak() {
    let preview_key = LINK_PREVIEW_BASE;
    let url = "https://www.valgardena.it/en/seceda";
    let (mut rt, replay) = app(vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: 3, url: "https://fieldnotes.travel/alps".into(), jar: 0 }),
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::CreateTab { tab: preview_key, url: url.into(), jar: 0 }),
        Step::Sent(Command::FocusPage(preview_key)),
    ]);
    settle(&mut rt);

    // Open a tab and pin it; verify Host::PinnedTabs is sent once and not repeated on idle frames.
    let sp = rt.state.b.active_space;
    rt.state.open_tab("https://fieldnotes.travel/alps");
    let tab = rt.state.b.current().active.unwrap();
    let _ = rt.state.b.pin(tab);
    settle(&mut rt);

    let pinned_calls_before = replay
        .borrow()
        .host
        .iter()
        .filter(|h| matches!(h, Host::PinnedTabs(v) if v == &vec![tab.0]))
        .count();
    assert_eq!(pinned_calls_before, 1, "Host::PinnedTabs sent once when pin set changes");

    // Idle frames must send zero extra Host::PinnedTabs calls.
    settle(&mut rt);
    let pinned_calls_after = replay
        .borrow()
        .host
        .iter()
        .filter(|h| matches!(h, Host::PinnedTabs(_)))
        .count();
    assert_eq!(pinned_calls_after, 1, "idle frames must not re-send Host::PinnedTabs");

    let tabs_before = rt.state.b.tabs.len();
    let history_before = rt.state.history.len();
    rt.state.dirty = false;

    // Engine reports an outbound link click from the pinned tab -> Link Preview.
    deliver(&mut rt, &replay, Event::LinkPreview { from: tab.0, url: url.into(), private: false });

    assert!(rt.state.link_preview.is_some(), "Link Preview should open");
    assert_eq!(rt.state.link_preview.as_ref().unwrap().host_label(), "valgardena.it");
    assert_eq!(rt.state.link_preview.as_ref().unwrap().source_space, sp);
    assert_eq!(rt.state.b.tabs.len(), tabs_before, "preview must NOT create a sidebar tab");
    assert_eq!(rt.state.history.len(), history_before, "preview must NOT leak into history/recents");
    assert!(!rt.state.dirty, "ephemeral preview must NOT dirty session save");
    assert!(replay.borrow().mismatches.is_empty(), "mismatches: {:?}", replay.borrow().mismatches);
}

#[test]
fn preview_updates_host_live_and_dismisses_via_escape_cef_escape_close_and_scrim() {
    let k0 = LINK_PREVIEW_BASE;
    let k1 = LINK_PREVIEW_BASE + 1;
    let k2 = LINK_PREVIEW_BASE + 2;
    let url = "https://www.valgardena.it/en/seceda";
    let (mut rt, replay) = app(vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: 3, url: "https://fieldnotes.travel/alps".into(), jar: 0 }),
        Step::Sent(Command::FocusPage(3)),
        // 1) Open + dismiss via Rune Escape
        Step::Sent(Command::CreateTab { tab: k0, url: url.into(), jar: 0 }),
        Step::Sent(Command::FocusPage(k0)),
        Step::Sent(Command::CloseTab(k0)),
        Step::Sent(Command::FocusPage(3)),
        // 2) Open + dismiss via CEF LinkPreviewEscape
        Step::Sent(Command::CreateTab { tab: k1, url: url.into(), jar: 0 }),
        Step::Sent(Command::FocusPage(k1)),
        Step::Sent(Command::CloseTab(k1)),
        Step::Sent(Command::FocusPage(3)),
        // 3) Open + dismiss via × button click
        Step::Sent(Command::CreateTab { tab: k2, url: url.into(), jar: 0 }),
        Step::Sent(Command::FocusPage(k2)),
        Step::Sent(Command::CloseTab(k2)),
        Step::Sent(Command::FocusPage(3)),
    ]);
    settle(&mut rt);

    rt.state.open_tab("https://fieldnotes.travel/alps");
    settle(&mut rt);

    // 1) Open, navigate inside preview, verify host updates live without leaking to history, then Escape.
    deliver(&mut rt, &replay, Event::LinkPreview { from: 3, url: url.into(), private: false });
    deliver(&mut rt, &replay, Event::Url(k0, "https://docs.dolomites.org/trails".into()));
    deliver(&mut rt, &replay, Event::Title(k0, "Dolomites Trails".into()));
    assert_eq!(rt.state.link_preview.as_ref().unwrap().host_label(), "docs.dolomites.org");
    assert!(rt.state.history.iter().all(|h| !h.url.contains("dolomites.org")), "navigation inside preview stays out of history");

    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    settle(&mut rt);
    assert!(rt.state.link_preview.is_none(), "Escape dismisses Link Preview");

    // 2) Re-open and dismiss via CEF Escape while preview page holds focus.
    deliver(&mut rt, &replay, Event::LinkPreview { from: 3, url: url.into(), private: false });
    deliver(&mut rt, &replay, Event::LinkPreviewEscape { key: k1 });
    assert!(rt.state.link_preview.is_none(), "CEF LinkPreviewEscape dismisses Link Preview");

    // 3) Re-open and dismiss via × button click in the UI tree.
    deliver(&mut rt, &replay, Event::LinkPreview { from: 3, url: url.into(), private: false });
    rt.click("link-preview-close");
    settle(&mut rt);
    assert!(rt.state.link_preview.is_none(), "× button dismisses Link Preview");

    assert!(replay.borrow().mismatches.is_empty(), "mismatches: {:?}", replay.borrow().mismatches);
    assert!(replay.borrow().finished(), "all expected commands played");
}

#[test]
fn open_in_tab_promotes_live_preview_into_originating_space() {
    let k0 = LINK_PREVIEW_BASE;
    let url = "https://www.valgardena.it/en/seceda";
    let moved_url = "https://www.valgardena.it/en/seceda/map";
    let (mut rt, replay) = app(vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: 3, url: "https://fieldnotes.travel/alps".into(), jar: 0 }),
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::CreateTab { tab: k0, url: url.into(), jar: 0 }),
        Step::Sent(Command::FocusPage(k0)),
        Step::Sent(Command::PromoteTab { from: k0, to: 4 }),
        Step::Sent(Command::FocusPage(4)),
    ]);
    settle(&mut rt);

    let source_space = rt.state.b.active_space;
    rt.state.open_tab("https://fieldnotes.travel/alps");
    settle(&mut rt);

    deliver(&mut rt, &replay, Event::LinkPreview { from: 3, url: url.into(), private: false });
    deliver(&mut rt, &replay, Event::Url(k0, moved_url.into()));
    deliver(&mut rt, &replay, Event::Title(k0, "Seceda Map".into()));

    rt.click("link-preview-open-in-tab");
    settle(&mut rt);

    assert!(rt.state.link_preview.is_none(), "preview closes on promotion");
    let promoted = rt.state.b.tab(TabId(4)).expect("promoted tab exists");
    assert_eq!(promoted.space, source_space, "promoted into originating space");
    assert_eq!(promoted.url, moved_url, "retains current preview destination URL");
    assert_eq!(promoted.title, "Seceda Map", "retains current preview title");
    assert_eq!(rt.state.b.current().active, Some(TabId(4)), "promoted tab becomes active");
    assert!(rt.state.history.iter().any(|h| h.url == moved_url), "promoted normal tab enters history");
    assert!(replay.borrow().mismatches.is_empty(), "mismatches: {:?}", replay.borrow().mismatches);
    assert!(replay.borrow().finished());
}

#[test]
fn private_preview_uses_private_context_isolates_history_and_cleans_up_on_end_private() {
    let k0 = LINK_PREVIEW_BASE;
    let k1 = LINK_PREVIEW_BASE + 1;
    let url = "https://www.valgardena.it/en/seceda";
    let (mut rt, replay) = app(vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreatePrivateTab { tab: 4, url: "https://fieldnotes.travel/alps".into() }),
        Step::Sent(Command::FocusPage(4)),
        // Private preview #1 -> promote into Private space
        Step::Sent(Command::CreatePrivateTab { tab: k0, url: url.into() }),
        Step::Sent(Command::FocusPage(k0)),
        Step::Sent(Command::PromoteTab { from: k0, to: 5 }),
        Step::Sent(Command::FocusPage(5)),
        // Private preview #2 -> end_private closes preview before EndPrivate
        Step::Sent(Command::CreatePrivateTab { tab: k1, url: url.into() }),
        Step::Sent(Command::FocusPage(k1)),
        Step::Sent(Command::CloseTab(k1)),
        Step::Sent(Command::CloseTab(4)),
        Step::Sent(Command::CloseTab(5)),
        Step::Sent(Command::EndPrivate),
        Step::Sent(Command::FocusUi),
    ]);
    settle(&mut rt);

    let _ = rt.state.b.open_private("Private");
    rt.state.open_tab("https://fieldnotes.travel/alps");
    settle(&mut rt);

    deliver(&mut rt, &replay, Event::LinkPreview { from: 4, url: url.into(), private: true });
    assert!(rt.state.link_preview.as_ref().unwrap().private);
    assert!(rt.state.history.is_empty());

    rt.click("link-preview-open-in-tab");
    settle(&mut rt);
    assert!(rt.state.b.is_private(TabId(5)), "promoted private preview stays in private space");
    assert!(rt.state.history.is_empty(), "promoted private tab never leaks to history");

    // Second private preview cleaned up when ending private browsing.
    deliver(&mut rt, &replay, Event::LinkPreview { from: 5, url: url.into(), private: true });
    assert!(rt.state.link_preview.is_some());
    rt.state.end_private();
    settle(&mut rt);

    assert!(rt.state.link_preview.is_none(), "end_private closes private preview");
    assert!(rt.state.history.is_empty());
    assert!(replay.borrow().mismatches.is_empty(), "mismatches: {:?}", replay.borrow().mismatches);
}

#[test]
fn external_macos_http_url_opens_lightweight_window_isolated_from_private_and_promotes() {
    let k0 = LINK_PREVIEW_BASE;
    let url = "https://www.valgardena.it/en/seceda";
    let (mut rt, replay) = app(vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreatePrivateTab { tab: 4, url: "https://private.example/secret".into() }),
        Step::Sent(Command::FocusPage(4)),
        // External macOS HTTP(S) OpenUrl -> normal lightweight window (NEVER private!)
        Step::Sent(Command::CreateTab { tab: k0, url: url.into(), jar: 0 }),
        Step::Sent(Command::FocusPage(k0)),
        Step::Sent(Command::Activate),
        // Promote -> moves into normal space, keeps private session intact
        Step::Sent(Command::PromoteTab { from: k0, to: 5 }),
        Step::Sent(Command::FocusPage(5)),
        Step::Sent(Command::Activate),
    ]);
    settle(&mut rt);

    let normal_space = rt.state.b.active_space;
    let _ = rt.state.b.open_private("Private");
    rt.state.open_tab("https://private.example/secret");
    settle(&mut rt);
    assert!(rt.state.b.in_private());

    deliver(&mut rt, &replay, Event::OpenUrl(url.into()));
    assert!(rt.state.quick_preview.is_some(), "HTTP(S) OpenUrl opens lightweight window");
    assert!(rt.state.b.in_private(), "main window stays in Private browsing, isolated from external URL");
    assert!(rt.state.history.is_empty(), "lightweight window does not pollute history before promotion");

    // Promote from lightweight window -> normal space, private session stays alive.
    let promoted = rt.state.promote_quick_preview(&mut rune::Tx::default());
    settle(&mut rt);
    assert_eq!(promoted, Some(TabId(5)));
    assert!(rt.state.quick_preview.is_none());
    assert_eq!(rt.state.b.active_space, normal_space, "promoted into normal space");
    assert!(!rt.state.b.is_private(TabId(5)));
    assert!(rt.state.b.private_space().is_some(), "private session stays open");
    assert!(rt.state.history.iter().any(|h| h.url == url));
    assert!(replay.borrow().mismatches.is_empty(), "mismatches: {:?}", replay.borrow().mismatches);
    assert!(replay.borrow().finished());
}

#[test]
fn split_view_restores_source_pane_focus_and_space_switch_cleans_up_preview() {
    let k0 = LINK_PREVIEW_BASE;
    let k1 = LINK_PREVIEW_BASE + 1;
    let url = "https://www.valgardena.it/en/seceda";
    let (mut rt, replay) = app(vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: 3, url: "https://fieldnotes.travel/a".into(), jar: 0 }),
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::CreateTab { tab: 4, url: "https://fieldnotes.travel/b".into(), jar: 0 }),
        Step::Sent(Command::FocusPage(4)),
        // Preview from left split pane (tab 3) -> dismiss restores focus to tab 3
        Step::Sent(Command::CreateTab { tab: k0, url: url.into(), jar: 0 }),
        Step::Sent(Command::FocusPage(k0)),
        Step::Sent(Command::CloseTab(k0)),
        Step::Sent(Command::FocusPage(3)),
        // Preview #2 -> switching spaces cleanly closes preview
        Step::Sent(Command::CreateTab { tab: k1, url: url.into(), jar: 0 }),
        Step::Sent(Command::FocusPage(k1)),
        Step::Sent(Command::CloseTab(k1)),
        Step::Sent(Command::FocusUi),
    ]);
    settle(&mut rt);

    rt.state.open_tab("https://fieldnotes.travel/a");
    rt.state.open_tab("https://fieldnotes.travel/b");
    let _ = rt.state.b.split(TabId(3), TabId(4), lointain_core::Side::Right);
    settle(&mut rt);

    deliver(&mut rt, &replay, Event::LinkPreview { from: 3, url: url.into(), private: false });
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    settle(&mut rt);
    assert!(rt.state.link_preview.is_none());

    deliver(&mut rt, &replay, Event::LinkPreview { from: 4, url: url.into(), private: false });
    let work_space = rt.state.b.spaces[1].id;
    rt.state.switch_space(work_space);
    settle(&mut rt);
    assert!(rt.state.link_preview.is_none(), "switching spaces closes active Link Preview");
    assert!(replay.borrow().mismatches.is_empty(), "mismatches: {:?}", replay.borrow().mismatches);
    assert!(replay.borrow().finished());
}

#[test]
fn external_non_http_url_opens_normal_tab_not_lightweight_window() {
    let file_url = "file:///tmp/Report.pdf";
    let (mut rt, replay) = app(vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: 3, url: format!("{file_url}#navpanes=0"), jar: 0 }),
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::Activate),
    ]);
    settle(&mut rt);

    deliver(&mut rt, &replay, Event::OpenUrl(file_url.into()));
    assert!(rt.state.quick_preview.is_none(), "file:// URL must not open lightweight HTTP(S) window");
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    assert!(replay.borrow().mismatches.is_empty(), "mismatches: {:?}", replay.borrow().mismatches);
    assert!(
        replay.borrow().sent.contains(&Command::Activate),
        "a file opened from another app brings the window forward"
    );
}

#[test]
fn quick_window_follows_its_page_and_closes_on_the_pages_escape() {
    let k0 = LINK_PREVIEW_BASE;
    let url = "https://www.valgardena.it/en/seceda";
    let (mut rt, replay) = app(vec![Step::Got(Event::Ready), Step::Sent(Command::SetColorScheme(None))]);
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::OpenUrl(url.into()));
    assert_eq!(rt.state.quick_preview.as_ref().map(|q| q.key), Some(k0));

    // The page navigates inside the window: its address and title follow.
    deliver(&mut rt, &replay, Event::Url(k0, "https://www.valgardena.it/en/seceda/trail".into()));
    deliver(&mut rt, &replay, Event::Title(k0, "Seceda trail".into()));
    let q = rt.state.quick_preview.as_ref().unwrap();
    assert_eq!(q.url, "https://www.valgardena.it/en/seceda/trail");
    assert_eq!(q.title, "Seceda trail");

    // Escape pressed in the window's page closes it.
    deliver(&mut rt, &replay, Event::LinkPreviewEscape { key: k0 });
    assert!(rt.state.quick_preview.is_none(), "the page's Escape closes the quick window");
    assert!(replay.borrow().sent.contains(&Command::CloseTab(k0)));
}

/// Scenario 1: Private Night -> Normal Space promotion via Link Preview must never leak private
/// URLs into history, recents, or a normal Space's RequestContext.
#[test]
fn scenario_01_private_night_link_preview_isolation() {
    let (s, replay, _guard) = replay_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));

    // Open Private Night via Shift+Cmd+N
    send_key(&mut rt, Key::Command('n'), Mods { cmd: true, shift: true, ..Mods::default() });
    assert!(rt.state.b.in_private(), "Shift+Cmd+N must enter Private Night");

    let mut tx = Tx::default();
    rt.state.open_tab("https://secret-bank.example/dashboard");
    let priv_tab = rt.state.b.current().active.expect("private tab created");
    rt.state.open_link_preview(Some(priv_tab), "https://secret-partner.example/oauth", true, &mut tx);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.link_preview.as_ref().is_some_and(|p| p.private));

    // End Private Night while Link Preview is still open
    rt.state.end_private();
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.b.in_private(), "Private Night ended");
    assert!(rt.state.link_preview.is_none(), "ending Private Night must dismiss private Link Preview");

    // Promote should now be a no-op; history must contain neither private URL
    assert!(rt.state.promote_link_preview(&mut tx).is_none());
    for h in &rt.state.history {
        assert!(!h.url.contains("secret-bank.example"), "private tab leaked into history");
        assert!(!h.url.contains("secret-partner.example"), "private preview leaked into history");
    }
    let sent = &replay.borrow().sent;
    assert!(sent.iter().any(|c| matches!(c, Command::CreatePrivateTab { .. })));
    assert!(sent.iter().any(|c| matches!(c, Command::EndPrivate)));
    assert_state_invariants(&rt.state, "scenario_01");
}

/// Scenario 2: External App URL handoff (`QuickPreview`) while Private Night is active must stay
/// in a normal Space's cookie jar and never promote into Private Night.
#[test]
fn scenario_02_external_url_handoff_while_private_active() {
    let (s, replay, _guard) = replay_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));
    let normal_sp = rt.state.b.active_space;
    let normal_jar = rt.state.b.space_jar(normal_sp).unwrap();

    // Enter Private Night
    send_key(&mut rt, Key::Command('n'), Mods { cmd: true, shift: true, ..Mods::default() });
    assert!(rt.state.b.in_private());

    // Deliver external macOS Open URL event
    let mut tx = Tx::default();
    rt.state.open_quick_preview("https://external-docs.example/guide", &mut tx);
    rt.frame(1.0 / 60.0);
    let q = rt.state.quick_preview.as_ref().expect("QuickPreview opened");
    assert_eq!(q.jar, normal_jar.0, "QuickPreview must use normal Space's jar, never private");

    // Promote QuickPreview -> must land in normal Space, not Private Space
    let promoted = rt.state.promote_quick_preview(&mut tx).expect("QuickPreview promoted");
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.b.is_private(promoted), "promoted external link must not be private");
    assert_eq!(rt.state.b.tab(promoted).unwrap().space, normal_sp);
    assert!(
        !replay.borrow().sent.iter().any(|c| matches!(c, Command::CreatePrivateTab { url, .. } if url.contains("external-docs.example"))),
        "external URL must never open in Private RequestContext"
    );
    assert_state_invariants(&rt.state, "scenario_02");
}

/// Scenario 7: Untrusted web page navigation to internal `lointain://` or `chrome://extensions`
/// must be blocked or safely redirected without exposing raw Chromium extension internals.
#[test]
fn scenario_07_internal_scheme_boundary() {
    let (s, _replay, _guard) = replay_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));
    let mut tx = Tx::default();
    rt.state.open_tab("https://untrusted.example/");
    let tab = rt.state.b.current().active.expect("tab created");
    let count_before = rt.state.b.tabs.len();

    // Untrusted page tries window.open("lointain://settings") -> must be ignored
    rt.state.on_engine(
        Event::OpenTab {
            from: tab.0,
            url: "lointain://settings".into(),
            foreground: true,
            private: false,
        },
        &mut tx,
    );
    assert_eq!(rt.state.b.tabs.len(), count_before, "web page must not open lointain://settings");

    // Untrusted page tries to open Link Preview to lointain://settings or file:///etc/passwd
    rt.state.open_link_preview(Some(tab), "lointain://settings", false, &mut tx);
    assert!(rt.state.link_preview.is_none(), "Link Preview must reject lointain://");
    rt.state.open_link_preview(Some(tab), "file:///etc/passwd", false, &mut tx);
    assert!(rt.state.link_preview.is_none(), "Link Preview must reject file://");

    // Even if a live Link Preview tries to redirect to lointain://settings, E::Url must not adopt it
    // and promoting it must stay on the original web URL.
    rt.state.open_link_preview(Some(tab), "https://untrusted.example/start", false, &mut tx);
    let lp_key = rt.state.link_preview.as_ref().unwrap().key;
    rt.state.on_engine(Event::Url(lp_key, "lointain://settings".into()), &mut tx);
    assert!(
        !core_url::is_internal(&rt.state.link_preview.as_ref().unwrap().url),
        "Link Preview must not adopt internal lointain:// URL on navigation"
    );
    let promoted_lp = rt.state.promote_link_preview(&mut tx).expect("web preview promotes");
    assert_eq!(rt.state.b.tab(promoted_lp).unwrap().url, "https://untrusted.example/start");

    // Same for QuickPreview
    rt.state.open_quick_preview("https://untrusted.example/start", &mut tx);
    let qp_key = rt.state.quick_preview.as_ref().unwrap().key;
    rt.state.on_engine(Event::Url(qp_key, "lointain://settings".into()), &mut tx);
    assert!(
        !core_url::is_internal(&rt.state.quick_preview.as_ref().unwrap().url),
        "QuickPreview must not adopt internal lointain:// URL on navigation"
    );
    let promoted_qp = rt.state.promote_quick_preview(&mut tx).expect("web quick preview promotes");
    assert_eq!(rt.state.b.tab(promoted_qp).unwrap().url, "https://untrusted.example/start");
    assert_state_invariants(&rt.state, "scenario_07");
}
