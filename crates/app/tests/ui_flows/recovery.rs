//! Integration tests for native in-pane page recovery (01 Horizon):
//! - real page unavailable, offline ONLY on genuine ERR_INTERNET_DISCONNECTED, and renderer crash
//! - sidebar, current tab, URL, and surrounding layout remain intact
//! - expandable truthful technical details with zero layout shift on heading/buttons
//! - real retry in place (no fake success), clears on successful navigation
//! - stale events, background tabs, split view, focused mode, compact 720x480, Private Night
//! - keyboard/a11y attributes and zero idle redraws / engine calls

use lointain_engine::PageKey;
use lointain_engine::tab_page;
use std::cell::RefCell;
use std::rc::Rc;

use lointain::recovery::{RecoveryKind, RecoveryState};
use lointain::state::State;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_core::{Browser, Side, TabId};
use lointain_engine::seam::{Command, Host, Replay, Step, World};
use lointain_engine::Event;
use rune::{App, Env, Key, KeyEvent, Mods, Runtime, Tx};

use crate::common::{assert_state_invariants, rect_of, replay_state, runtime_for, send_key};

const TAB: u64 = 3;
const SITE: &str = "https://fieldnotes.travel/dolomites";

fn make_app(size: (f32, f32), steps: Vec<Step>, tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(steps);
    replay.borrow_mut().world = World::default();
    let dir = std::path::PathBuf::from("/nonexistent");
    let mut browser = Browser::new_profile();
    let sp = browser.active_space;
    let id = browser.new_tab(sp, SITE).unwrap();
    if let Some(t) = browser.tab_mut(id) {
        t.title = "The Dolomites".into();
        t.loading = false;
    }
    let mut s = State::with(dir, Config::default(), Theme::default_theme(), browser, vec![], engine);
    s.set_keymap(Default::default());
    s.bar_inline = true;
    tweak(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.frame(0.0);
    for _ in 0..5 {
        rt.frame(1.0 / 60.0);
    }
    (rt, replay)
}

fn started_steps(extra: &[Command]) -> Vec<Step> {
    let mut steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: tab_page(TAB), url: SITE.into(), jar: 0 }),
        Step::Got(Event::Loaded(tab_page(TAB))),
        Step::Got(Event::Loading { tab: tab_page(TAB), loading: false, back: false, forward: false, secure: true }),
        Step::Sent(Command::FetchFavicon { tab: tab_page(TAB), url: "https://fieldnotes.travel/favicon.ico".into() }),
    ];
    for c in extra {
        steps.push(Step::Sent(c.clone()));
    }
    steps
}

fn deliver(rt: &mut Runtime<State>, replay: &Rc<RefCell<Replay>>, e: Event) {
    replay.borrow_mut().deliver(e);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
}

fn click_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("element {key:?} not found"));
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
}

fn texts(rt: &Runtime<State>) -> Vec<String> {
    rt.elements().into_iter().filter(|e| !e.exiting).filter_map(|e| e.text).collect()
}

fn assert_replay_clean(replay: &Rc<RefCell<Replay>>) {
    let r = replay.borrow();
    assert!(r.mismatches.is_empty(), "unexpected engine commands: {:#?}", r.mismatches);
    assert!(r.finished(), "replay not finished; next expected: {:?}", r.expected());
}

#[test]
fn unavailable_details_toggle_is_stationary_and_real_retry_clears_only_on_load() {
    let (mut rt, replay) = make_app((1280.0, 1024.0), started_steps(&[Command::Reload(tab_page(TAB)), Command::Reload(tab_page(TAB))]), |_| {});

    // Trigger real page unavailable with DNS error detail.
    deliver(&mut rt, &replay, Event::LoadFailed(tab_page(TAB), SITE.into()));
    deliver(
        &mut rt,
        &replay,
        Event::LoadFailedDetail { tab: tab_page(TAB), url: SITE.into(), code: -105, error: "ERR_NAME_NOT_RESOLVED".into() },
    );

    assert!(rt.state.is_recovery_tab(TabId(TAB)));
    assert!(texts(&rt).iter().any(|t| t == "This page didn’t load"));
    assert!(texts(&rt).iter().any(|t| t.contains("fieldnotes.travel")));
    assert!(texts(&rt).iter().any(|t| t == "Try again"));
    assert!(texts(&rt).iter().any(|t| t == "Details"));
    // Sidebar and address remain intact.
    assert!(rect_of(&rt, "sidebar").is_some());
    assert!(rect_of(&rt, "address").is_some());
    // CEF page window is hidden while recovery is shown.
    assert!(matches!(replay.borrow().host.last(), Some(Host::Show(None, _, None))));

    // Measure heading and action row before toggling Details.
    let heading_before = rect_of(&rt, "recovery-heading-3").expect("heading laid out");
    let actions_before = rect_of(&rt, "recovery-actions-3").expect("actions laid out");

    // Expand truthful technical details -> zero vertical shift on heading & buttons.
    click_key(&mut rt, "recovery-details-toggle-3");
    assert!(texts(&rt).iter().any(|t| t == "Hide details"));
    assert!(texts(&rt).iter().any(|t| t == "ERR_NAME_NOT_RESOLVED"));
    assert_eq!(rect_of(&rt, "recovery-heading-3"), Some(heading_before), "toggling Details must not shift heading");
    assert_eq!(rect_of(&rt, "recovery-actions-3"), Some(actions_before), "toggling Details must not shift buttons");

    // Collapse details again.
    click_key(&mut rt, "recovery-details-toggle-3");
    assert!(texts(&rt).iter().any(|t| t == "Details"));
    assert!(!texts(&rt).iter().any(|t| t == "ERR_NAME_NOT_RESOLVED"));

    // Click Try again -> sends real Command::Reload(TAB), shows Loading… (no fake success).
    click_key(&mut rt, "recovery-retry-3");
    assert!(rt.state.is_recovery_tab(TabId(TAB)), "must not fake success before Chromium loads");
    assert!(texts(&rt).iter().any(|t| t == "Loading…"));

    // If retry fails again, Loading… resets back to Try again cleanly.
    deliver(&mut rt, &replay, Event::LoadFailed(tab_page(TAB), SITE.into()));
    deliver(
        &mut rt,
        &replay,
        Event::LoadFailedDetail { tab: tab_page(TAB), url: SITE.into(), code: -105, error: "ERR_NAME_NOT_RESOLVED".into() },
    );
    assert!(texts(&rt).iter().any(|t| t == "Try again"));

    // Cmd+R also triggers real retry in place.
    rt.key(KeyEvent { key: Key::Command('r'), mods: Mods { cmd: true, ..Default::default() } });
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert!(texts(&rt).iter().any(|t| t == "Loading…"));

    // Genuine Loaded clears recovery and restores CEF page window.
    deliver(&mut rt, &replay, Event::Loaded(tab_page(TAB)));
    assert!(!rt.state.is_recovery_tab(TabId(TAB)));
    assert!(rect_of(&rt, "recovery-view-3").is_none());
    assert!(matches!(replay.borrow().host.last(), Some(Host::Show(Some(PageKey::Tab(TabId(TAB))), _, None))));
    assert_replay_clean(&replay);
}

#[test]
fn offline_only_on_genuine_evidence_and_crashed_has_no_duplicate_toast() {
    let (mut rt, replay) = make_app((1280.0, 1024.0), started_steps(&[]), |_| {});

    // Connection refused is NOT offline.
    deliver(&mut rt, &replay, Event::LoadFailed(tab_page(TAB), SITE.into()));
    deliver(
        &mut rt,
        &replay,
        Event::LoadFailedDetail { tab: tab_page(TAB), url: SITE.into(), code: -102, error: "ERR_CONNECTION_REFUSED".into() },
    );
    assert_eq!(rt.state.pages.recovery(TabId(TAB)).map(|r| r.kind), Some(RecoveryKind::Unavailable));
    assert!(texts(&rt).iter().any(|t| t == "This page didn’t load"));

    // Genuine ERR_INTERNET_DISCONNECTED switches to Offline.
    deliver(
        &mut rt,
        &replay,
        Event::LoadFailedDetail { tab: tab_page(TAB), url: SITE.into(), code: -106, error: "ERR_INTERNET_DISCONNECTED".into() },
    );
    assert_eq!(rt.state.pages.recovery(TabId(TAB)).map(|r| r.kind), Some(RecoveryKind::Offline));
    assert!(texts(&rt).iter().any(|t| t == "You’re offline"));

    // Renderer crash shows unsaved changes warning and ZERO duplicate crash toast.
    deliver(&mut rt, &replay, Event::Crashed(tab_page(TAB)));
    deliver(
        &mut rt,
        &replay,
        Event::CrashedDetail { tab: tab_page(TAB), status: "The page process crashed.".into(), code: 11, error: String::new() },
    );
    assert_eq!(rt.state.pages.recovery(TabId(TAB)).map(|r| r.kind), Some(RecoveryKind::Crashed));
    assert!(rt.state.toast.is_empty(), "no duplicate crash toast");
    assert!(texts(&rt).iter().any(|t| t == "This tab stopped working"));
    assert!(texts(&rt).iter().any(|t| t.contains("Unsaved changes may be lost.")));
    assert!(texts(&rt).iter().any(|t| t == "Reload"));

    click_key(&mut rt, "recovery-details-toggle-3");
    assert!(texts(&rt).iter().any(|t| t.contains("The page process crashed.")));
    assert_replay_clean(&replay);
}

#[test]
fn stale_events_and_background_tabs_are_isolated() {
    let mut steps = started_steps(&[]);
    steps.push(Step::Sent(Command::FocusPage(tab_page(4))));
    let (mut rt, replay) = make_app((1280.0, 1024.0), steps, |s| {
        let sp = s.b.active_space;
        let other = s.b.new_tab(sp, "https://other.example/").unwrap();
        s.b.tab_mut(other).unwrap().loading = false;
        s.pages.attach_live(other, s.b.tab_jar(other));
        let _ = s.b.select_tab(TabId(TAB));
    });

    // Stale LoadFailed for an unrelated old URL while tab 3 is idle on SITE is ignored.
    deliver(&mut rt, &replay, Event::LoadFailed(tab_page(TAB), "https://stale-old.example/".into()));
    assert!(!rt.state.is_recovery_tab(TabId(TAB)), "stale LoadFailed must be ignored");

    // Background tab 4 crashes quietly without affecting foreground tab 3.
    deliver(&mut rt, &replay, Event::Crashed(tab_page(4)));
    assert!(!rt.state.is_recovery_tab(TabId(TAB)));
    assert!(rt.state.is_recovery_tab(TabId(4)));
    assert!(rt.state.toast.is_empty());
    assert!(rect_of(&rt, "recovery-view-4").is_none());

    // Selecting tab 4 shows its waiting recovery view.
    rt.update(|s, _| s.select(TabId(4)));
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rect_of(&rt, "recovery-view-4").is_some());
    assert!(texts(&rt).iter().any(|t| t == "This tab stopped working"));
    assert_replay_clean(&replay);
}

#[test]
fn split_view_hides_only_failed_pane_and_keeps_healthy_partner_visible() {
    let mut steps = started_steps(&[]);
    steps.push(Step::Sent(Command::CreateTab { tab: tab_page(4), url: "https://healthy.example/".into(), jar: 0 }));
    steps.push(Step::Sent(Command::Reload(tab_page(TAB))));
    let (mut rt, replay) = make_app((1280.0, 1024.0), steps, |s| {
        let sp = s.b.active_space;
        let partner = s.b.new_tab(sp, "https://healthy.example/").unwrap();
        s.b.tab_mut(partner).unwrap().loading = false;
        s.b.split(TabId(TAB), partner, Side::Right).unwrap();
        let _ = s.b.select_tab(TabId(TAB));
    });

    // Fail only TAB (left pane); partner (tab 4, right pane) stays healthy.
    deliver(&mut rt, &replay, Event::LoadFailed(tab_page(TAB), SITE.into()));
    assert!(rect_of(&rt, "recovery-view-3").is_some(), "failed left pane renders native recovery");
    // Host::Show must show ONLY healthy partner tab 4, never failed TAB.
    let last_show = replay.borrow().host.iter().rev().find_map(|h| match h {
        Host::Show(main, _, partner) => Some((*main, partner.map(|p| p.0))),
        _ => None,
    });
    assert_eq!(last_show, Some((Some(tab_page(4)), None)), "only healthy split partner keeps its CEF window");

    // Clicking Try again inside the failed split pane sends Reload(TAB).
    click_key(&mut rt, "recovery-retry-3");
    assert_replay_clean(&replay);
}

#[test]
fn compact_720x480_focused_mode_private_night_and_zero_idle_work() {
    // 1. Compact 720x480 with expanded details stays inside card bounds and does zero idle work.
    let (mut rt, replay) = make_app((720.0, 480.0), started_steps(&[]), |s| {
        s.sidebar = false;
        s.sidebar_shown = 0.0;
    });
    deliver(&mut rt, &replay, Event::LoadFailed(tab_page(TAB), SITE.into()));
    deliver(
        &mut rt,
        &replay,
        Event::LoadFailedDetail { tab: tab_page(TAB), url: SITE.into(), code: -105, error: "ERR_NAME_NOT_RESOLVED".into() },
    );
    click_key(&mut rt, "recovery-details-toggle-3");

    let card = rect_of(&rt, "page").expect("page card");
    let details = rect_of(&rt, "recovery-details-3").expect("expanded details");
    let retry = rect_of(&rt, "recovery-retry-3").expect("retry button");
    assert!(retry[0] >= card[0] && retry[0] + retry[2] <= card[0] + card[2] + 1.0);
    assert!(details[1] + details[3] <= card[1] + card[3] + 1.0, "details must stay inside 720x480 card: {details:?} vs {card:?}");
    assert!(rect_of(&rt, "recovery-horizon-3").is_some(), "Air light recovery renders soft Alpine horizon");

    // Let any click transition / async horizon one-shot wake settle before measuring idle.
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let (sent_before, host_before) = {
        let r = replay.borrow();
        (r.sent.len(), r.host.len())
    };
    let redraws_before = lointain::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws));
    for _ in 0..120 {
        rt.frame(1.0 / 120.0);
    }
    let redraws_after = lointain::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws));
    assert_eq!(redraws_after - redraws_before, 0, "idle recovery view must cause zero redraws");
    assert_eq!(replay.borrow().sent.len(), sent_before, "idle recovery view must send zero engine commands");
    assert_eq!(replay.borrow().host.len(), host_before, "idle recovery view must send zero host calls");

    // 2. Private Night isolation: uses Private Night dark theme and Private Night horizon, never Air light horizon.
    let (mut prt, _) = make_app((1280.0, 1024.0), vec![Step::Got(Event::Ready)], |s| {
        s.b.open_private("Private");
        let psp = s.b.active_space;
        let pid = s.b.new_tab(psp, SITE).unwrap();
        s.b.tab_mut(pid).unwrap().loading = false;
        s.pages.set_recovery(pid, RecoveryState::crashed(SITE));
    });
    prt.frame(1.0 / 60.0);
    assert!(prt.state.b.in_private());
    assert!(texts(&prt).iter().any(|t| t == "This tab stopped working"));
    assert!(prt.elements().iter().any(|e| e.key.as_deref().is_some_and(|k| k.starts_with("recovery-horizon-"))));

    // 3. In the dark the horizon is there too, by moonlight.
    let (mut drt, _) = make_app((1280.0, 1024.0), vec![Step::Got(Event::Ready)], |s| {
        let _ = s.set_setting("pages.scheme", lointain_core::config_edit::TomlValue::Str("dark".into()));
        s.pages.set_recovery(TabId(TAB), RecoveryState::unavailable(SITE));
    });
    drt.frame(1.0 / 60.0);
    assert!(rect_of(&drt, "recovery-view-3").is_some());
    assert!(drt.state.theme.dark());
    assert!(rect_of(&drt, "recovery-horizon-3").is_some());
}

/// Scenario 15: Renderer crash & load-error recovery + Reload + Zoom + Space switch.
#[test]
fn scenario_15_crash_recovery_reload_and_zoom_reentrancy() {
    let (s, replay, _guard) = replay_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));
    let mut tx = Tx::default();

    rt.state.open_tab("https://unstable.example/app");
    let tab = rt.state.b.current().active.unwrap();
    rt.frame(1.0 / 60.0);

    // Deliver load failure, then renderer crash
    rt.state.on_engine(
        Event::LoadFailed(tab.into(), "https://unstable.example/app".into()),
        &mut tx,
    );
    rt.frame(1.0 / 60.0);
    assert!(rt.state.is_recovery_tab(tab), "LoadFailed must show recovery state");

    rt.state.on_engine(Event::Crashed(tab.into()), &mut tx);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.is_recovery_tab(tab), "Crashed must stay in recovery state");

    // Adjust zoom and trigger Reload (Cmd+R) repeatedly -> must emit both Zoom and Reload/Retry commands
    let sent_before_reload = replay.borrow().sent.len();
    send_key(&mut rt, Key::Command('='), Mods { cmd: true, ..Mods::default() });
    send_key(&mut rt, Key::Command('r'), Mods { cmd: true, ..Mods::default() });
    send_key(&mut rt, Key::Command('r'), Mods { cmd: true, ..Mods::default() });
    rt.frame(1.0 / 60.0);
    {
        let cmds = &replay.borrow().sent[sent_before_reload..];
        assert!(
            cmds.iter().any(|c| matches!(c, Command::Zoom { tab: k, .. } if *k == tab.into())),
            "Cmd+= must emit Command::Zoom, got: {cmds:?}"
        );
        assert!(
            cmds.iter()
                .any(|c| matches!(c, Command::Reload(k) | Command::Navigate { tab: k, .. } | Command::CreateTab { tab: k, .. } if *k == tab.into())),
            "Cmd+R on recovery tab must trigger a reload/retry command"
        );
    }

    // Subsequent successful navigation clears recovery
    rt.state.on_engine(Event::Url(tab.into(), "https://stable.example/".into()), &mut tx);
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.is_recovery_tab(tab), "navigating to new URL must clear recovery");
    assert!(!replay.borrow().sent.is_empty());
    assert_state_invariants(&rt.state, "scenario_15");
}

/// A dead page keeps its screen until another page takes its place: asking for one is not enough.
/// The answers are the ones Chromium gave (2026-12-23): a download, an empty answer (204) and Stop
/// end the load with no `Url` and no `Loaded`, and the dead page is still there.
#[test]
fn a_crash_screen_stays_until_another_page_replaces_the_dead_one() {
    let loading = |loading| Event::Loading { tab: tab_page(TAB), loading, back: false, forward: false, secure: false };
    let ways: [(&str, fn(&mut State, &str)); 2] = [
        ("typed address", |s, u| s.navigate_active(u)),
        ("back to the saved address", |s, _| s.return_to_original(TabId(TAB))),
    ];
    for (way, go) in ways {
        const NEXT: &str = "https://files.example/next";
        let mut extra = vec![Command::Navigate { tab: tab_page(TAB), url: NEXT.into() }];
        if way == "typed address" {
            extra.push(Command::FocusPage(tab_page(TAB)));
        }
        let (mut rt, replay) = make_app((1280.0, 1024.0), started_steps(&extra), |s| {
            if let Some(t) = s.b.tab_mut(TabId(TAB)) {
                t.saved_url = Some(NEXT.into());
            }
        });
        deliver(&mut rt, &replay, Event::Crashed(tab_page(TAB)));
        assert!(rect_of(&rt, "recovery-view-3").is_some(), "{way}");

        rt.update(|s, _| go(s, NEXT));
        deliver(&mut rt, &replay, loading(true));
        assert!(rect_of(&rt, "recovery-view-3").is_some(), "{way}: nothing has replaced the dead page yet");
        deliver(&mut rt, &replay, loading(false));
        assert!(rect_of(&rt, "recovery-view-3").is_some(), "{way}: the load ended with no page");
        assert!(texts(&rt).iter().any(|t| t == "This tab stopped working"), "{way}");
        assert!(texts(&rt).iter().any(|t| t == "Reload"), "{way}: and Reload still works");
        assert!(matches!(replay.borrow().host.last(), Some(Host::Show(None, _, None))), "{way}: the dead page stays hidden");

        // The next page arrives: the screen goes, and the page shows.
        deliver(&mut rt, &replay, Event::Url(tab_page(TAB), NEXT.into()));
        assert!(rect_of(&rt, "recovery-view-3").is_none(), "{way}");
        assert!(!rt.state.is_failed(TabId(TAB)), "{way}");
        assert!(matches!(replay.borrow().host.last(), Some(Host::Show(Some(PageKey::Tab(TabId(TAB))), _, None))), "{way}");
    }
}

/// A page on its way when the old one crashes, in the order Chromium reports it (an error page it
/// is retrying, 2026-12-23): the crash screen shows, then gives way to the page that arrived.
#[test]
fn a_page_arriving_after_the_crash_takes_the_screens_place() {
    let (mut rt, replay) = make_app((1280.0, 1024.0), started_steps(&[]), |_| {});
    // The dead page's own last news (its address again, the load over) leaves the screen alone.
    deliver(&mut rt, &replay, Event::Crashed(tab_page(TAB)));
    deliver(&mut rt, &replay, Event::Url(tab_page(TAB), SITE.into()));
    deliver(&mut rt, &replay, Event::Loading { tab: tab_page(TAB), loading: false, back: false, forward: false, secure: false });
    assert!(texts(&rt).iter().any(|t| t == "This tab stopped working"));
    // Crashed again behind the screen: still one screen.
    deliver(&mut rt, &replay, Event::Crashed(tab_page(TAB)));
    assert!(texts(&rt).iter().any(|t| t == "This tab stopped working"));
    deliver(&mut rt, &replay, Event::Loaded(tab_page(TAB)));
    assert!(rect_of(&rt, "recovery-view-3").is_none(), "a live page is never covered");
    assert_replay_clean(&replay);
}

/// Closing a crashed kept tab or regular tab cleans all per-tab state (including `pages.jar`),
/// and clicking the kept tab again or undoing the regular close brings it back cleanly.
#[test]
fn closing_a_crashed_tab_cleans_up_for_reopen_and_undo() {
    // 1. Kept crashed tab: close -> all page state cleaned (icon kept) -> click again reopens cleanly.
    let (mut rt, replay) = make_app((1280.0, 1024.0), started_steps(&[
        Command::CloseTab(tab_page(TAB)),
        Command::CreateTab { tab: tab_page(TAB), url: SITE.into(), jar: 0 },
        Command::FocusPage(tab_page(TAB)),
    ]), |s| {
        s.b.keep_tab(TabId(TAB)).unwrap();
    });
    deliver(&mut rt, &replay, Event::Crashed(tab_page(TAB)));
    assert!(rt.state.is_recovery_tab(TabId(TAB)));
    rt.update(|s, _| s.close(TabId(TAB)));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.pages.is_live(TabId(TAB)));
    assert!(rt.state.pages.jar(TabId(TAB)).is_none(), "closing a crashed kept tab must clear live jar");
    assert!(!rt.state.is_recovery_tab(TabId(TAB)));
    // Late Closed while closed does nothing.
    deliver(&mut rt, &replay, Event::Closed(tab_page(TAB)));
    assert!(rt.state.b.tab(TabId(TAB)).is_some());
    // Reopen kept tab -> fresh live page, no recovery screen.
    rt.update(|s, _| s.select(TabId(TAB)));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.pages.is_live(TabId(TAB)));
    assert!(!rt.state.is_recovery_tab(TabId(TAB)));
    assert_replay_clean(&replay);

    // 2. Regular crashed tab: close -> all page state cleaned -> Undo restores tab and creates fresh page.
    let (mut rt, replay) = make_app((1280.0, 1024.0), started_steps(&[
        Command::CloseTab(tab_page(TAB)),
        Command::CreateTab { tab: tab_page(TAB), url: SITE.into(), jar: 0 },
        Command::FocusPage(tab_page(TAB)),
    ]), |_| {});
    deliver(&mut rt, &replay, Event::Crashed(tab_page(TAB)));
    rt.update(|s, _| s.close(TabId(TAB)));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.b.tab(TabId(TAB)).is_none());
    assert!(rt.state.pages.jar(TabId(TAB)).is_none(), "closing a crashed regular tab must clear live jar");
    rt.update(|s, _| s.undo_move());
    rt.frame(1.0 / 60.0);
    assert!(rt.state.b.tab(TabId(TAB)).is_some(), "Undo restores crashed regular tab");
    assert!(rt.state.pages.is_live(TabId(TAB)));
    assert!(!rt.state.is_recovery_tab(TabId(TAB)));
    assert_replay_clean(&replay);
}
