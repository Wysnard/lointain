//! Seam, replay, lifecycle, privacy, and UI interaction tests for Lointain's native Link Preview
//! and standalone lightweight external-URL window.

use lointain_engine::tab_page;
use std::cell::RefCell;
use std::rc::Rc;

use lointain::state::State;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_core::url as core_url;
use lointain_core::{Browser, TabId};
use lointain_engine::seam::{Command, Host, Replay, Step};
use lointain_engine::{Event, PageKey};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime, Tx};

use crate::common::{assert_state_invariants, replay_state, runtime_for};

fn app(steps: Vec<Step>) -> (Runtime<State>, Rc<RefCell<Replay>>) {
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
    let preview_key = PageKey::Preview(0);
    let url = "https://www.valgardena.it/en/seceda";
    let (mut rt, replay) = app(vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: tab_page(3), url: "https://fieldnotes.travel/alps".into(), jar: 0 }),
        Step::Sent(Command::FocusPage(tab_page(3))),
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
        .filter(|h| matches!(h, Host::PinnedTabs(v) if v == &vec![tab.into()]))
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
    deliver(&mut rt, &replay, Event::LinkPreview { from: tab.into(), url: url.into(), private: false });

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
    let k0 = PageKey::Preview(0);
    let k1 = PageKey::Preview(1);
    let k2 = PageKey::Preview(2);
    let url = "https://www.valgardena.it/en/seceda";
    let (mut rt, replay) = app(vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: tab_page(3), url: "https://fieldnotes.travel/alps".into(), jar: 0 }),
        Step::Sent(Command::FocusPage(tab_page(3))),
        // 1) Open + dismiss via Rune Escape
        Step::Sent(Command::CreateTab { tab: k0, url: url.into(), jar: 0 }),
        Step::Sent(Command::FocusPage(k0)),
        Step::Sent(Command::CloseTab(k0)),
        Step::Sent(Command::FocusPage(tab_page(3))),
        // 2) Open + dismiss via CEF LinkPreviewEscape
        Step::Sent(Command::CreateTab { tab: k1, url: url.into(), jar: 0 }),
        Step::Sent(Command::FocusPage(k1)),
        Step::Sent(Command::CloseTab(k1)),
        Step::Sent(Command::FocusPage(tab_page(3))),
        // 3) Open + dismiss via × button click
        Step::Sent(Command::CreateTab { tab: k2, url: url.into(), jar: 0 }),
        Step::Sent(Command::FocusPage(k2)),
        Step::Sent(Command::CloseTab(k2)),
        Step::Sent(Command::FocusPage(tab_page(3))),
    ]);
    settle(&mut rt);

    rt.state.open_tab("https://fieldnotes.travel/alps");
    settle(&mut rt);

    // 1) Open, navigate inside preview, verify host updates live without leaking to history, then Escape.
    deliver(&mut rt, &replay, Event::LinkPreview { from: tab_page(3), url: url.into(), private: false });
    deliver(&mut rt, &replay, Event::Url(k0, "https://docs.dolomites.org/trails".into()));
    deliver(&mut rt, &replay, Event::Title(k0, "Dolomites Trails".into()));
    assert_eq!(rt.state.link_preview.as_ref().unwrap().host_label(), "docs.dolomites.org");
    assert!(rt.state.history.iter().all(|h| !h.url.contains("dolomites.org")), "navigation inside preview stays out of history");

    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    settle(&mut rt);
    assert!(rt.state.link_preview.is_none(), "Escape dismisses Link Preview");

    // 2) Re-open and dismiss via CEF Escape while preview page holds focus.
    deliver(&mut rt, &replay, Event::LinkPreview { from: tab_page(3), url: url.into(), private: false });
    deliver(&mut rt, &replay, Event::LinkPreviewEscape { key: k1 });
    assert!(rt.state.link_preview.is_none(), "CEF LinkPreviewEscape dismisses Link Preview");

    // 3) Re-open and dismiss via × button click in the UI tree.
    deliver(&mut rt, &replay, Event::LinkPreview { from: tab_page(3), url: url.into(), private: false });
    rt.click("link-preview-close");
    settle(&mut rt);
    assert!(rt.state.link_preview.is_none(), "× button dismisses Link Preview");

    assert!(replay.borrow().mismatches.is_empty(), "mismatches: {:?}", replay.borrow().mismatches);
    assert!(replay.borrow().finished(), "all expected commands played");
}

#[test]
fn open_in_tab_promotes_live_preview_into_originating_space() {
    let k0 = PageKey::Preview(0);
    let url = "https://www.valgardena.it/en/seceda";
    let moved_url = "https://www.valgardena.it/en/seceda/map";
    let (mut rt, replay) = app(vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: tab_page(3), url: "https://fieldnotes.travel/alps".into(), jar: 0 }),
        Step::Sent(Command::FocusPage(tab_page(3))),
        Step::Sent(Command::CreateTab { tab: k0, url: url.into(), jar: 0 }),
        Step::Sent(Command::FocusPage(k0)),
        Step::Sent(Command::PromoteTab { from: k0, to: tab_page(4) }),
        Step::Sent(Command::FocusPage(tab_page(4))),
    ]);
    settle(&mut rt);

    let source_space = rt.state.b.active_space;
    rt.state.open_tab("https://fieldnotes.travel/alps");
    settle(&mut rt);

    deliver(&mut rt, &replay, Event::LinkPreview { from: tab_page(3), url: url.into(), private: false });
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
    let k0 = PageKey::Preview(0);
    let k1 = PageKey::Preview(1);
    let url = "https://www.valgardena.it/en/seceda";
    let (mut rt, replay) = app(vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreatePrivateTab { tab: tab_page(4), url: "https://fieldnotes.travel/alps".into() }),
        Step::Sent(Command::FocusPage(tab_page(4))),
        // Private preview #1 -> promote into Private space
        Step::Sent(Command::CreatePrivateTab { tab: k0, url: url.into() }),
        Step::Sent(Command::FocusPage(k0)),
        Step::Sent(Command::PromoteTab { from: k0, to: tab_page(5) }),
        Step::Sent(Command::FocusPage(tab_page(5))),
        // Private preview #2 -> end_private closes preview before EndPrivate
        Step::Sent(Command::CreatePrivateTab { tab: k1, url: url.into() }),
        Step::Sent(Command::FocusPage(k1)),
        Step::Sent(Command::CloseTab(k1)),
        Step::Sent(Command::CloseTab(tab_page(4))),
        Step::Sent(Command::CloseTab(tab_page(5))),
        Step::Sent(Command::EndPrivate),
        Step::Sent(Command::FocusUi),
    ]);
    settle(&mut rt);

    let _ = rt.state.b.open_private("Private");
    rt.state.open_tab("https://fieldnotes.travel/alps");
    settle(&mut rt);

    deliver(&mut rt, &replay, Event::LinkPreview { from: tab_page(4), url: url.into(), private: true });
    assert!(rt.state.link_preview.as_ref().unwrap().private);
    assert!(rt.state.history.is_empty());

    rt.click("link-preview-open-in-tab");
    settle(&mut rt);
    assert!(rt.state.b.is_private(TabId(5)), "promoted private preview stays in private space");
    assert!(rt.state.history.is_empty(), "promoted private tab never leaks to history");

    // Second private preview cleaned up when ending private browsing.
    deliver(&mut rt, &replay, Event::LinkPreview { from: tab_page(5), url: url.into(), private: true });
    assert!(rt.state.link_preview.is_some());
    rt.state.end_private();
    settle(&mut rt);

    assert!(rt.state.link_preview.is_none(), "end_private closes private preview");
    assert!(rt.state.promote_link_preview(&mut Tx::default()).is_none(), "nothing left to promote");
    assert!(rt.state.history.is_empty());
    assert!(replay.borrow().mismatches.is_empty(), "mismatches: {:?}", replay.borrow().mismatches);
}

#[test]
fn external_macos_http_url_opens_lightweight_window_isolated_from_private_and_promotes() {
    let k0 = PageKey::Preview(0);
    let url = "https://www.valgardena.it/en/seceda";
    let (mut rt, replay) = app(vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreatePrivateTab { tab: tab_page(4), url: "https://private.example/secret".into() }),
        Step::Sent(Command::FocusPage(tab_page(4))),
        // External macOS HTTP(S) OpenUrl -> normal lightweight window (NEVER private!)
        Step::Sent(Command::CreateTab { tab: k0, url: url.into(), jar: 0 }),
        Step::Sent(Command::FocusPage(k0)),
        Step::Sent(Command::Activate),
        // Promote -> moves into normal space, keeps private session intact
        Step::Sent(Command::PromoteTab { from: k0, to: tab_page(5) }),
        Step::Sent(Command::FocusPage(tab_page(5))),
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
    assert_eq!(rt.state.b.tab(TabId(5)).unwrap().space, normal_space);
    assert!(!rt.state.b.is_private(TabId(5)));
    assert!(rt.state.b.private_space().is_some(), "private session stays open");
    assert!(rt.state.history.iter().any(|h| h.url == url));
    assert!(replay.borrow().mismatches.is_empty(), "mismatches: {:?}", replay.borrow().mismatches);
    assert!(replay.borrow().finished());
}

#[test]
fn split_view_restores_source_pane_focus_and_space_switch_cleans_up_preview() {
    let k0 = PageKey::Preview(0);
    let k1 = PageKey::Preview(1);
    let url = "https://www.valgardena.it/en/seceda";
    let (mut rt, replay) = app(vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: tab_page(3), url: "https://fieldnotes.travel/a".into(), jar: 0 }),
        Step::Sent(Command::FocusPage(tab_page(3))),
        Step::Sent(Command::CreateTab { tab: tab_page(4), url: "https://fieldnotes.travel/b".into(), jar: 0 }),
        Step::Sent(Command::FocusPage(tab_page(4))),
        // Preview from left split pane (tab 3) -> dismiss restores focus to tab 3
        Step::Sent(Command::CreateTab { tab: k0, url: url.into(), jar: 0 }),
        Step::Sent(Command::FocusPage(k0)),
        Step::Sent(Command::CloseTab(k0)),
        Step::Sent(Command::FocusPage(tab_page(3))),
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

    deliver(&mut rt, &replay, Event::LinkPreview { from: tab_page(3), url: url.into(), private: false });
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    settle(&mut rt);
    assert!(rt.state.link_preview.is_none());

    deliver(&mut rt, &replay, Event::LinkPreview { from: tab_page(4), url: url.into(), private: false });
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
        Step::Sent(Command::CreateTab { tab: tab_page(3), url: format!("{file_url}#navpanes=0"), jar: 0 }),
        Step::Sent(Command::FocusPage(tab_page(3))),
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
    let k0 = PageKey::Preview(0);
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
            from: tab.into(),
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

/// Promoting a Link Preview or Quick Preview on a site-muted host must apply the mute command
/// and wake sleep tracking just like any newly created page.
#[test]
fn promoting_a_preview_on_a_muted_site_mutes_the_new_tab() {
    let (mut s, replay, _guard) = replay_state();
    s.audio.seed_site_muted("muted.example", false);
    let mut rt = runtime_for(s, (1320.0, 860.0));
    let mut tx = Tx::default();
    rt.state.open_tab("https://other.example/");
    let src = rt.state.b.current().active.unwrap();

    // 1. In-app Link Preview promoted on muted host.
    rt.state.open_link_preview(Some(src), "https://muted.example/video", false, &mut tx);
    let lp_tab = rt.state.promote_link_preview(&mut tx).expect("link preview promotes");
    assert!(rt.state.audio.effective_muted(&rt.state, lp_tab));
    assert!(
        replay.borrow().sent.contains(&Command::SetAudioMuted { tab: lp_tab.into(), muted: true }),
        "promoted Link Preview on muted site must send SetAudioMuted(true): {:?}",
        replay.borrow().sent
    );

    // 2. Standalone Quick Preview promoted on muted host.
    rt.state.open_quick_preview("https://muted.example/clip", &mut tx);
    let qp_tab = rt.state.promote_quick_preview(&mut tx).expect("quick preview promotes");
    assert!(rt.state.audio.effective_muted(&rt.state, qp_tab));
    assert!(
        replay.borrow().sent.contains(&Command::SetAudioMuted { tab: qp_tab.into(), muted: true }),
        "promoted Quick Preview on muted site must send SetAudioMuted(true): {:?}",
        replay.borrow().sent
    );
}

/// A Link Preview or Quick Preview crash is recorded in the session's failure report, even
/// though preview keys are never live in `State.pages`.
#[test]
fn preview_crash_detail_is_recorded_in_session_reports() {
    use crate::common::info_of;
    let (mut rt, _replay) = app(vec![]);
    rt.update(|s, tx| {
        s.open_tab("https://other.example/");
        let src = s.b.current().active.unwrap();
        // 1. Link Preview crash.
        s.open_link_preview(Some(src), "https://preview.example/a", false, tx);
        let lp_key = s.link_preview.as_ref().unwrap().key;
        s.on_engine(Event::Crashed(lp_key), tx);
        s.on_engine(
            Event::CrashedDetail {
                tab: lp_key,
                status: "The page process crashed.".into(),
                code: 11,
                error: String::new(),
            },
            tx,
        );
        assert!(s.link_preview.as_ref().unwrap().failed);
        s.run(lointain_core::commands::Action::Feedback, tx);
        s.reports.card.as_mut().expect("feedback card opens").reading = true;
    });
    settle(&mut rt);
    let text = info_of(&rt, "report-text").expect("report text renders").text.unwrap();
    assert!(
        text.contains("RECENT FAILURES") && text.contains("The page process crashed."),
        "Link Preview crash must be recorded in session reports:\n{text}"
    );

    // 2. Quick Preview crash.
    rt.update(|s, tx| {
        s.reports.card = None;
        s.open_quick_preview("https://preview.example/b", tx);
        let qp_key = s.quick_preview.as_ref().unwrap().key;
        s.on_engine(Event::Crashed(qp_key), tx);
        s.on_engine(
            Event::CrashedDetail {
                tab: qp_key,
                status: "The page ran out of memory.".into(),
                code: 0,
                error: String::new(),
            },
            tx,
        );
        assert!(s.quick_preview.as_ref().unwrap().failed);
        s.run(lointain_core::commands::Action::Feedback, tx);
        s.reports.card.as_mut().expect("feedback card opens").reading = true;
    });
    settle(&mut rt);
    let text = info_of(&rt, "report-text").expect("report text renders").text.unwrap();
    assert!(
        text.contains("The page ran out of memory."),
        "Quick Preview crash must be recorded in session reports:\n{text}"
    );
}

/// Preview isolation, replacement, self-close, and late-event rejection:
/// - Events for an active LinkPreview or QuickPreview never mutate any regular tab or history;
/// - Opening a second LinkPreview or QuickPreview closes the first cleanly and allocates a fresh
///   monotonic key;
/// - `Event::Closed` on an active preview (page calls `window.close()`) closes only the preview
///   and leaves regular tabs intact;
/// - Late events for dismissed or promoted preview keys send zero commands, record zero failure
///   reports, and corrupt neither regular tabs nor a newer active preview.
#[test]
fn preview_events_replacement_self_close_and_late_events_stay_isolated_from_regular_tabs() {
    let k0 = PageKey::Preview(0);
    let k1 = PageKey::Preview(1);
    let k2 = PageKey::Preview(2);
    let k3 = PageKey::Preview(3);
    let (mut rt, replay) = app(vec![Step::Got(Event::Ready)]);
    settle(&mut rt);

    rt.state.open_tab("https://origin.example/home");
    settle(&mut rt);
    let regular = rt.state.b.current().active.unwrap();
    deliver(&mut rt, &replay, Event::Title(regular.into(), "Origin Home".into()));
    deliver(&mut rt, &replay, Event::Loading { tab: regular.into(), loading: false, back: true, forward: false, secure: true });
    let regular_snapshot = rt.state.b.tab(regular).cloned().unwrap();
    let history_before = rt.state.history.clone();

    // 1. Open LinkPreview k0 and deliver rich preview events: regular tab & history stay untouched.
    deliver(&mut rt, &replay, Event::LinkPreview { from: regular.into(), url: "https://preview-a.example/".into(), private: false });
    assert_eq!(rt.state.link_preview.as_ref().map(|p| p.key), Some(k0));
    for ev in [
        Event::Loading { tab: k0, loading: false, back: true, forward: true, secure: false },
        Event::Url(k0, "https://preview-a.example/next".into()),
        Event::Title(k0, "Preview A".into()),
        Event::Loaded(k0),
        Event::PageFocused(k0),
        Event::Audio { tab: k0, playing: true },
        Event::Zoom { tab: k0, percent: 175, can_in: true, can_out: true },
        Event::Found { tab: k0, count: 3, active: 1, last: true },
    ] {
        deliver(&mut rt, &replay, ev);
    }
    assert_eq!(rt.state.b.tab(regular).unwrap().url, regular_snapshot.url);
    assert_eq!(rt.state.b.tab(regular).unwrap().title, regular_snapshot.title);
    assert_eq!(rt.state.pages.secure(regular), Some(true));
    assert!(rt.state.pages.zoom(regular).is_none() && !rt.state.audio.is_playing(regular));
    assert_eq!(rt.state.history, history_before, "preview navigation never enters history");

    // 2. Replacing LinkPreview k0 with k1 closes k0 and uses fresh key k1.
    let sent_before = replay.borrow().sent.len();
    deliver(&mut rt, &replay, Event::LinkPreview { from: regular.into(), url: "https://preview-b.example/".into(), private: false });
    assert_eq!(rt.state.link_preview.as_ref().map(|p| p.key), Some(k1));
    assert!(replay.borrow().sent[sent_before..].contains(&Command::CloseTab(k0)));
    assert!(replay.borrow().sent[sent_before..].contains(&Command::CreateTab { tab: k1, url: "https://preview-b.example/".into(), jar: 0 }));

    // 3. Preview self-closing via `Event::Closed(k1)` clears only the preview and keeps regular tab.
    let sent_before = replay.borrow().sent.len();
    deliver(&mut rt, &replay, Event::Closed(k1));
    assert!(rt.state.link_preview.is_none());
    assert!(rt.state.b.tab(regular).is_some(), "preview self-close must never close regular tab");
    assert!(replay.borrow().sent[sent_before..].contains(&Command::FocusPage(regular.into())));

    // 4. QuickPreview replacement (k2 -> k3) and self-close (`Event::Closed(k3)`).
    deliver(&mut rt, &replay, Event::OpenUrl("https://quick-a.example/".into()));
    assert_eq!(rt.state.quick_preview.as_ref().map(|q| q.key), Some(k2));
    let sent_before = replay.borrow().sent.len();
    deliver(&mut rt, &replay, Event::OpenUrl("https://quick-b.example/".into()));
    assert_eq!(rt.state.quick_preview.as_ref().map(|q| q.key), Some(k3));
    assert!(replay.borrow().sent[sent_before..].contains(&Command::CloseTab(k2)));
    deliver(&mut rt, &replay, Event::Closed(k3));
    assert!(rt.state.quick_preview.is_none());
    assert!(rt.state.b.tab(regular).is_some());

    // 5. Late events for dismissed preview keys k0..=k3 send zero commands and corrupt nothing.
    let sent_before = replay.borrow().sent.len();
    for key in [k0, k1, k2, k3] {
        for ev in [
            Event::Url(key, "https://stale-preview.example/".into()),
            Event::Title(key, "Stale Preview".into()),
            Event::Loading { tab: key, loading: true, back: false, forward: false, secure: false },
            Event::Loaded(key),
            Event::LoadFailed(key, "https://stale-preview.example/".into()),
            Event::Crashed(key),
            Event::CrashedDetail { tab: key, status: "crashed".into(), code: 11, error: String::new() },
            Event::Closed(key),
            Event::PageFocused(key),
            Event::LinkPreviewEscape { key },
            Event::Audio { tab: key, playing: true },
            Event::Zoom { tab: key, percent: 200, can_in: true, can_out: true },
            Event::Found { tab: key, count: 5, active: 1, last: true },
        ] {
            deliver(&mut rt, &replay, ev);
        }
    }
    assert!(replay.borrow().sent[sent_before..].is_empty(), "late preview events must send no commands: {:?}", &replay.borrow().sent[sent_before..]);
    assert!(rt.state.link_preview.is_none() && rt.state.quick_preview.is_none());
    assert_eq!(rt.state.b.tab(regular).unwrap().url, regular_snapshot.url);
    assert_eq!(rt.state.history, history_before);
    assert_state_invariants(&rt.state, "preview-isolation");
}

/// Regression (PR A3): unified preview event routing (`on_preview_event` + `dismiss_preview_by_key`)
/// preserves `LinkPreviewEscape` focus restoration vs standalone `QuickPreview` close, lets
/// `Event::OpenTab { from: preview_key, .. }` open real tabs normally, and records crash reports
/// only for live previews (never stale preview keys).
#[test]
fn unified_preview_events_preserve_escape_open_tab_and_crash_report_boundaries() {
    let (mut rt, replay) = app(vec![Step::Got(Event::Ready)]);
    settle(&mut rt);

    rt.state.open_tab("https://origin.example/home");
    settle(&mut rt);
    let regular = rt.state.b.current().active.unwrap();

    // 1. Open both LinkPreview and QuickPreview simultaneously and confirm `OpenTab` from a preview
    //    key passes through to regular tab creation rather than being swallowed.
    deliver(&mut rt, &replay, Event::LinkPreview { from: regular.into(), url: "https://lp.example/a".into(), private: false });
    deliver(&mut rt, &replay, Event::OpenUrl("https://qp.example/a".into()));
    let lp_key = rt.state.link_preview.as_ref().expect("link preview open").key;
    let qp_key = rt.state.quick_preview.as_ref().expect("quick preview open").key;

    deliver(&mut rt, &replay, Event::OpenTab { from: lp_key, url: "https://spawned-from-preview.example/".into(), foreground: false, private: false });
    assert!(
        rt.state.b.tabs.values().any(|t| t.url == "https://spawned-from-preview.example/"),
        "OpenTab originating from a preview page must still create a real tab"
    );

    // 2. LinkPreviewEscape closes QuickPreview standalone (no FocusPage to main window), and closes
    //    LinkPreview while restoring focus to `regular`.
    let before_qp = replay.borrow().sent.len();
    deliver(&mut rt, &replay, Event::LinkPreviewEscape { key: qp_key });
    assert!(rt.state.quick_preview.is_none());
    assert_eq!(replay.borrow().sent[before_qp..], vec![Command::CloseTab(qp_key)]);

    let before_lp = replay.borrow().sent.len();
    deliver(&mut rt, &replay, Event::LinkPreviewEscape { key: lp_key });
    assert!(rt.state.link_preview.is_none());
    assert_eq!(replay.borrow().sent[before_lp..], vec![Command::CloseTab(lp_key), Command::FocusPage(regular.into())]);

    // 3. Stale CrashedDetail for dismissed preview records zero failure reports; live preview
    //    CrashedDetail records a PageCrashed failure.
    deliver(&mut rt, &replay, Event::CrashedDetail { tab: lp_key, status: "crashed".into(), code: 11, error: String::new() });
    rt.update(|s, tx| lointain::report::open_feedback(s, tx));
    assert!(
        !rt.state.reports.card.as_ref().unwrap().report().text.contains("RECENT FAILURES"),
        "stale preview CrashedDetail must record no crash report"
    );
    rt.state.reports.card = None;

    deliver(&mut rt, &replay, Event::OpenUrl("https://qp-crash.example/".into()));
    let qp2 = rt.state.quick_preview.as_ref().expect("second quick preview").key;
    deliver(&mut rt, &replay, Event::CrashedDetail { tab: qp2, status: "crashed".into(), code: 11, error: String::new() });
    rt.update(|s, tx| lointain::report::open_feedback(s, tx));
    assert!(
        rt.state.reports.card.as_ref().unwrap().report().text.contains("RECENT FAILURES"),
        "live QuickPreview CrashedDetail must record a crash report"
    );
    assert_state_invariants(&rt.state, "unified-preview-boundaries");
}
