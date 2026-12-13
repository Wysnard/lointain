//! Comprehensive headless tests for Site Information & Permissions (Variant 01 — Sidebar):
//! - Separate lock/insecure click target vs. address editing
//! - Real engine-seam command dispatch (`InspectSite`, `SetSitePermission`, `ResetSitePermissions`, `ClearSiteData`)
//! - Real data & no simulated success (loading, unavailable, clear failure vs. confirmed clear)
//! - Security invariants (never grant on insecure HTTP or invalid-cert HTTPS pages)
//! - Stale action prevention on cross-origin navigation, tab/space switches, split focus, private end, and late events
//! - Private Night & profile boundary isolation
//! - Keyboard navigation, Escape layering, and outside-click dismissal
//! - Exact 232pt sidebar geometry on left sidebar, right sidebar, and compact 720×480
//! - Zero idle redraws / commands / host calls while open

use std::cell::RefCell;
use std::rc::Rc;

use lointain::site_info::{PANEL_INSET_X, PANEL_TOP, PANEL_WIDTH, Step as SiteStep};
use lointain::state::{BarMode, State};
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_core::{Browser, Side, TabId};
use lointain_engine::seam::{Replay, Step, World};
use lointain_engine::{Command, Event, PermissionSetting, SitePermission, SitePermissions};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

fn harness(size: (f32, f32), tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(vec![Step::Got(Event::Ready)]);
    replay.borrow_mut().world = World::default();
    let name = std::thread::current().name().unwrap_or("site_info").replace("::", "-");
    let dir = std::env::temp_dir().join(format!("lointain-site-info-{name}"));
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

fn open_web_tab(s: &mut State, url: &str, title: &str, secure: bool) -> TabId {
    let sp = s.b.active_space;
    let id = s.b.new_tab(sp, url).unwrap();
    if let Some(t) = s.b.tab_mut(id) {
        t.title = title.into();
        t.loading = false;
    }
    s.b.select_tab(id).unwrap();
    s.created.insert(id);
    s.secure.insert(id, secure);
    id
}

fn rect_of(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect)
}

fn info_of(rt: &Runtime<State>, key: &str) -> Option<rune::ElementInfo> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn texts_in(rt: &Runtime<State>, key: &str) -> Vec<String> {
    let all = rt.elements();
    let Some(box_el) = all.iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting) else { return vec![] };
    let [x, y, w, h] = box_el.rect;
    let inside = |r: [f32; 4]| r[0] >= x - 0.5 && r[1] >= y - 0.5 && r[0] + r[2] <= x + w + 0.5 && r[1] + r[3] <= y + h + 0.5;
    all.iter().filter(|e| !e.exiting && inside(e.rect)).filter_map(|e| e.text.clone()).collect()
}

fn click_point(rt: &mut Runtime<State>, x: f32, y: f32) {
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

fn click_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("expected element {key:?}"));
    click_point(rt, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
}

fn press_key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

fn deliver(rt: &mut Runtime<State>, replay: &Rc<RefCell<Replay>>, event: Event) {
    replay.borrow_mut().deliver(event);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

#[test]
fn lock_click_opens_site_info_separately_from_address_editing() {
    let mut tab_id = TabId(0);
    let (mut rt, replay) = harness((1280.0, 1024.0), |s| {
        tab_id = open_web_tab(s, "https://fieldwork.press/dolomites", "The Dolomites", true);
    });

    // Clicking the middle of the address pill opens the command bar in Edit mode, NOT Site Info.
    let addr = rect_of(&rt, "address").expect("address pill");
    click_point(&mut rt, addr[0] + addr[2] * 0.55, addr[1] + addr[3] * 0.5);
    assert!(rt.state.bar.open && rt.state.bar.mode == BarMode::Edit, "clicking domain opens command bar edit");
    assert!(rt.state.site_info.is_none(), "clicking domain must not open site info");
    press_key(&mut rt, Key::Escape);
    assert!(!rt.state.bar.open);

    // Clicking the lock button opens Site Info and dispatches real InspectSite, NOT the command bar.
    click_key(&mut rt, "site-info-button");
    assert!(!rt.state.bar.open, "clicking lock must not open command bar");
    let info = rt.state.site_info.as_ref().expect("site info opened");
    assert_eq!(info.tab, tab_id);
    assert_eq!(info.origin, "https://fieldwork.press");
    assert!(info.secure);

    let req = info.req;
    assert!(
        replay.borrow().sent.iter().any(|c| matches!(
            c,
            Command::InspectSite { tab, origin, url, req: r }
                if *tab == tab_id.0
                    && origin == "https://fieldwork.press"
                    && url == "https://fieldwork.press/dolomites"
                    && *r == req
        )),
        "opening Site Info must dispatch Command::InspectSite through the engine seam; sent={:?}",
        replay.borrow().sent
    );

    // Before Chromium responds, UI shows Checking… (never fake counts).
    let summary = texts_in(&rt, "site-data-summary");
    assert_eq!(summary, vec!["Checking…"]);
}

#[test]
fn permission_dispatch_reset_and_site_data_clear_flow_through_engine_seam() {
    let mut tab_id = TabId(0);
    let (mut rt, replay) = harness((1280.0, 1024.0), |s| {
        tab_id = open_web_tab(s, "https://fieldwork.press/dolomites", "The Dolomites", true);
    });

    click_key(&mut rt, "site-info-button");
    let req1 = rt.state.site_info.as_ref().unwrap().req;

    // Deliver real Chromium answers for permissions, cookies, and storage bytes.
    let initial = SitePermissions {
        camera: PermissionSetting::Ask,
        microphone: PermissionSetting::Ask,
        location: PermissionSetting::Ask,
        notifications: PermissionSetting::Block,
    };
    deliver(&mut rt, &replay, Event::SitePermissions {
        tab: tab_id.0,
        origin: "https://fieldwork.press".into(),
        req: req1,
        permissions: Some(initial),
        error: None,
    });
    deliver(&mut rt, &replay, Event::SiteCookies {
        tab: tab_id.0,
        origin: "https://fieldwork.press".into(),
        req: req1,
        count: Some(4),
    });
    deliver(&mut rt, &replay, Event::SiteStorage {
        tab: tab_id.0,
        origin: "https://fieldwork.press".into(),
        req: req1,
        bytes: Some(2_516_582),
    });

    assert_eq!(texts_in(&rt, "site-data-summary"), vec!["2.4 MB"]);

    // Open Location selector and choose Allow -> dispatches SetSitePermission.
    click_key(&mut rt, "site-perm-location");
    assert!(rect_of(&rt, "site-perm-menu").is_some(), "inline selector opens");
    click_key(&mut rt, "site-perm-opt-allow");
    let req2 = rt.state.site_info.as_ref().unwrap().req;
    assert_ne!(req2, req1);
    assert!(
        replay.borrow().sent.iter().any(|c| matches!(
            c,
            Command::SetSitePermission { tab, origin, permission: SitePermission::Location, setting: PermissionSetting::Allow, req }
                if *tab == tab_id.0 && origin == "https://fieldwork.press" && *req == req2
        )),
        "choosing Allow must dispatch SetSitePermission"
    );

    // State only reflects Allow once Chromium confirms via Event::SitePermissions.
    let mut updated = initial;
    updated.location = PermissionSetting::Allow;
    deliver(&mut rt, &replay, Event::SitePermissions {
        tab: tab_id.0,
        origin: "https://fieldwork.press".into(),
        req: req2,
        permissions: Some(updated),
        error: None,
    });
    assert_eq!(rt.state.site_info.as_ref().unwrap().permissions, Some(updated));

    // Reset dispatches ResetSitePermissions and restores Ask once confirmed.
    click_key(&mut rt, "site-perm-reset");
    let req3 = rt.state.site_info.as_ref().unwrap().req;
    assert!(
        replay.borrow().sent.iter().any(|c| matches!(
            c,
            Command::ResetSitePermissions { tab, origin, req }
                if *tab == tab_id.0 && origin == "https://fieldwork.press" && *req == req3
        )),
        "clicking Reset must dispatch ResetSitePermissions"
    );
    deliver(&mut rt, &replay, Event::SitePermissions {
        tab: tab_id.0,
        origin: "https://fieldwork.press".into(),
        req: req3,
        permissions: Some(SitePermissions::default()),
        error: None,
    });
    assert!(!info_of(&rt, "site-perm-reset").unwrap().focusable, "Reset disables once all permissions are Ask");

    // Step into Site Data details.
    click_key(&mut rt, "site-data-row");
    assert_eq!(rt.state.site_info.as_ref().unwrap().step, SiteStep::SiteData);
    let detail = texts_in(&rt, "site-data-detail").join(" ");
    assert!(detail.contains("2.4 MB") && detail.contains("4 cookies") && detail.contains("sign you out"), "got: {detail}");

    // Clicking Clear dispatches ClearSiteData and does NOT simulate success before Chromium answers.
    click_key(&mut rt, "site-data-clear");
    let req4 = rt.state.site_info.as_ref().unwrap().req;
    assert!(rt.state.site_info.as_ref().unwrap().clearing, "clearing stays in flight");
    assert!(!rt.state.site_info.as_ref().unwrap().cleared, "must not fake cleared state");
    assert!(
        replay.borrow().sent.iter().any(|c| matches!(
            c,
            Command::ClearSiteData { tab, origin, req, .. }
                if *tab == tab_id.0 && origin == "https://fieldwork.press" && *req == req4
        )),
        "clicking Clear site data must dispatch ClearSiteData"
    );

    // Failed clear reports honest error and stays retryable.
    deliver(&mut rt, &replay, Event::SiteDataCleared {
        tab: tab_id.0,
        origin: "https://fieldwork.press".into(),
        req: req4,
        ok: false,
        cookies_deleted: Some(4),
        storage_cleared: false,
        error: Some("Chromium rejected clearing origin storage".into()),
    });
    assert!(!rt.state.site_info.as_ref().unwrap().cleared);
    assert!(rect_of(&rt, "site-data-error").is_some(), "honest failure alert shown");
    assert!(rect_of(&rt, "site-data-clear").is_some(), "clear button remains available for retry");

    // Retry and confirm success.
    click_key(&mut rt, "site-data-clear");
    let req5 = rt.state.site_info.as_ref().unwrap().req;
    deliver(&mut rt, &replay, Event::SiteDataCleared {
        tab: tab_id.0,
        origin: "https://fieldwork.press".into(),
        req: req5,
        ok: true,
        cookies_deleted: Some(0),
        storage_cleared: true,
        error: None,
    });
    assert!(rt.state.site_info.as_ref().unwrap().cleared);
    assert_eq!(texts_in(&rt, "site-data-detail"), vec!["No site data stored."]);
    assert!(rect_of(&rt, "site-data-clear").is_none(), "clear button hides once confirmed cleared");
}

#[test]
fn insecure_pages_show_warning_and_never_allow_permission_grants() {
    let mut tab_id = TabId(0);
    let (mut rt, replay) = harness((1280.0, 1024.0), |s| {
        tab_id = open_web_tab(s, "http://archive.local/notes", "Archive", false);
    });

    // Both warning icon and "Not secure" label open Site Info.
    click_key(&mut rt, "site-info-not-secure");
    assert!(rt.state.site_info.is_some());
    assert!(!rt.state.site_info.as_ref().unwrap().secure);
    let panel_text = texts_in(&rt, "site-info").join(" ");
    assert!(panel_text.contains("Connection is not secure"), "got: {panel_text}");
    assert!(panel_text.contains("Avoid entering passwords or payment details."), "got: {panel_text}");

    // All 4 permission selectors and Reset are disabled on insecure origins (unfocusable & clicking sends nothing).
    let before_clicks = replay.borrow().sent.len();
    for p in SitePermission::ALL {
        let key = format!("site-perm-{}", p.id());
        let el = info_of(&rt, &key).expect("permission selector");
        assert!(!el.focusable, "{} must be disabled on insecure page", p.id());
        click_key(&mut rt, &key);
        assert!(rect_of(&rt, "site-perm-menu").is_none(), "clicking disabled {} must not open selector", p.id());
    }
    assert!(!info_of(&rt, "site-perm-reset").unwrap().focusable, "Reset must be disabled on insecure page");
    click_key(&mut rt, "site-perm-reset");
    assert_eq!(replay.borrow().sent.len(), before_clicks, "clicking disabled controls sends 0 commands");

    // Defense in depth: even calling set_site_permission(_, Allow) directly refuses to dispatch Allow.
    let before_sent = replay.borrow().sent.len();
    rt.update(|s, tx| s.set_site_permission(SitePermission::Camera, PermissionSetting::Allow, tx));
    rt.frame(1.0 / 60.0);
    assert_eq!(replay.borrow().sent.len(), before_sent, "must never dispatch SetSitePermission(Allow) on insecure page");
    assert!(
        rt.state.site_info.as_ref().unwrap().error.as_deref().is_some_and(|e| e.contains("insecure")),
        "refusal surfaces clear reason"
    );

    // Same guarantee for invalid-cert HTTPS (`secure: false`).
    let _ = tab_id;
    let (mut rt2, replay2) = harness((1280.0, 1024.0), |s| {
        open_web_tab(s, "https://self-signed.example/", "Self Signed", false);
    });
    click_key(&mut rt2, "site-info-button");
    let before2 = replay2.borrow().sent.len();
    rt2.update(|s, tx| s.set_site_permission(SitePermission::Location, PermissionSetting::Allow, tx));
    rt2.frame(1.0 / 60.0);
    assert_eq!(replay2.borrow().sent.len(), before2, "must never grant Allow on invalid-cert HTTPS");
}

#[test]
fn prevents_stale_actions_on_navigation_tab_space_split_and_late_events() {
    let mut tab_a = TabId(0);
    let mut tab_b = TabId(0);
    let (mut rt, replay) = harness((1280.0, 1024.0), |s| {
        tab_a = open_web_tab(s, "https://fieldwork.press/a", "Fieldwork", true);
        tab_b = open_web_tab(s, "https://docs.rs/rune", "Docs.rs", true);
        s.b.select_tab(tab_a).unwrap();
    });

    // 1. Cross-origin navigation closes Site Info immediately.
    click_key(&mut rt, "site-info-button");
    let stale_req = rt.state.site_info.as_ref().unwrap().req;
    assert!(rt.state.site_info.is_some());
    deliver(&mut rt, &replay, Event::Url(tab_a.0, "https://other.example/".into()));
    assert!(rt.state.site_info.is_none(), "cross-origin navigation must close Site Info");

    // 2. Late engine event for old origin/req is ignored with zero effect.
    deliver(&mut rt, &replay, Event::SitePermissions {
        tab: tab_a.0,
        origin: "https://fieldwork.press".into(),
        req: stale_req,
        permissions: Some(SitePermissions { location: PermissionSetting::Allow, ..Default::default() }),
        error: None,
    });
    assert!(rt.state.site_info.is_none());

    // 3. Switching tabs closes Site Info.
    deliver(&mut rt, &replay, Event::Loading { tab: tab_a.0, loading: false, back: false, forward: false, secure: true });
    click_key(&mut rt, "site-info-button");
    assert!(rt.state.site_info.is_some());
    rt.update(|s, _| s.select(tab_b));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.site_info.is_none(), "tab switch must close Site Info");

    // 4. Switching spaces closes Site Info.
    click_key(&mut rt, "site-info-button");
    assert!(rt.state.site_info.is_some());
    let work = rt.state.b.spaces[1].id;
    rt.update(|s, _| s.switch_space(work));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.site_info.is_none(), "space switch must close Site Info");

    // 5. Split pane focus change closes Site Info.
    let personal = rt.state.b.spaces[0].id;
    rt.update(|s, _| {
        s.switch_space(personal);
        s.b.split(tab_a, tab_b, Side::Right).unwrap();
        s.b.select_tab(tab_a).unwrap();
    });
    rt.frame(1.0 / 60.0);
    click_key(&mut rt, "site-info-button");
    assert!(rt.state.site_info.is_some());
    replay.borrow_mut().world.key_page = Some(tab_b.0);
    deliver(&mut rt, &replay, Event::PageFocused(tab_b.0));
    assert!(rt.state.site_info.is_none(), "split pane focus change must close Site Info");
    assert_eq!(rt.state.b.current().active, Some(tab_b));
}

#[test]
fn private_browsing_isolates_site_info_and_closes_on_exit() {
    let mut priv_tab = TabId(0);
    let (mut rt, replay) = harness((1280.0, 1024.0), |s| {
        open_web_tab(s, "https://fieldwork.press/", "Fieldwork", true);
        let (p, _) = s.b.open_private("Private");
        let id = s.b.new_tab(p, "https://www.bankofexample.com/login").unwrap();
        s.b.tab_mut(id).unwrap().title = "Bank of Example".into();
        s.b.tab_mut(id).unwrap().loading = false;
        s.b.select_tab(id).unwrap();
        s.created.insert(id);
        s.secure.insert(id, true);
        priv_tab = id;
    });

    click_key(&mut rt, "site-info-button");
    let info = rt.state.site_info.as_ref().expect("private site info opened");
    assert!(info.private, "site info records private boundary");
    assert_eq!(info.tab, priv_tab);
    assert_eq!(info.origin, "https://www.bankofexample.com");
    let req = info.req;

    // InspectSite is dispatched for the private tab's key (which maps to PRIVATE RequestContext in engine).
    assert!(replay.borrow().sent.iter().any(|c| matches!(
        c,
        Command::InspectSite { tab, origin, req: r, .. }
            if *tab == priv_tab.0 && origin == "https://www.bankofexample.com" && *r == req
    )));

    deliver(&mut rt, &replay, Event::SiteCookies {
        tab: priv_tab.0,
        origin: "https://www.bankofexample.com".into(),
        req,
        count: Some(2),
    });
    deliver(&mut rt, &replay, Event::SiteStorage {
        tab: priv_tab.0,
        origin: "https://www.bankofexample.com".into(),
        req,
        bytes: Some(0),
    });

    click_key(&mut rt, "site-data-row");
    let detail = texts_in(&rt, "site-data-detail").join(" ");
    assert!(detail.contains("in this private session"), "private copy must reflect in-memory isolation; got: {detail}");

    // Ending private browsing closes Site Info immediately and leaves normal space clean.
    rt.update(|s, _| s.end_private());
    rt.frame(1.0 / 60.0);
    assert!(rt.state.site_info.is_none(), "end_private must dismiss Site Info");
    assert!(!rt.state.b.in_private());
}

#[test]
fn keyboard_escape_layering_and_outside_click_dismiss() {
    let mut tab_id = TabId(0);
    let (mut rt, replay) = harness((1280.0, 1024.0), |s| {
        tab_id = open_web_tab(s, "https://fieldwork.press/dolomites", "The Dolomites", true);
    });

    click_key(&mut rt, "site-info-button");
    let req = rt.state.site_info.as_ref().unwrap().req;
    deliver(&mut rt, &replay, Event::SitePermissions {
        tab: tab_id.0,
        origin: "https://fieldwork.press".into(),
        req,
        permissions: Some(SitePermissions::default()),
        error: None,
    });

    // Open Camera selector, step Down -> Allow, press Escape closes dropdown only (keeps panel open).
    click_key(&mut rt, "site-perm-camera");
    assert_eq!(rt.state.site_info.as_ref().unwrap().open_perm, Some(SitePermission::Camera));
    press_key(&mut rt, Key::Down);
    assert_eq!(rt.state.site_info.as_ref().unwrap().opt_sel, 1);
    press_key(&mut rt, Key::Escape);
    assert!(rt.state.site_info.is_some(), "first Escape closes selector only");
    assert_eq!(rt.state.site_info.as_ref().unwrap().open_perm, None);

    // Keyboard Down + Enter inside open selector dispatches SetSitePermission(Block).
    click_key(&mut rt, "site-perm-camera");
    press_key(&mut rt, Key::Down);
    press_key(&mut rt, Key::Down);
    press_key(&mut rt, Key::Enter);
    assert!(replay.borrow().sent.iter().any(|c| matches!(
        c,
        Command::SetSitePermission { permission: SitePermission::Camera, setting: PermissionSetting::Block, .. }
    )));

    // Step into Site Data -> Escape returns to Overview -> Escape closes panel.
    click_key(&mut rt, "site-data-row");
    assert_eq!(rt.state.site_info.as_ref().unwrap().step, SiteStep::SiteData);
    press_key(&mut rt, Key::Escape);
    assert_eq!(rt.state.site_info.as_ref().unwrap().step, SiteStep::Overview);
    press_key(&mut rt, Key::Escape);
    assert!(rt.state.site_info.is_none(), "Escape on Overview closes panel");

    // Reopen and click outside (on the page card) -> dismisses panel.
    click_key(&mut rt, "site-info-button");
    assert!(rt.state.site_info.is_some());
    click_point(&mut rt, 700.0, 400.0);
    assert!(rt.state.site_info.is_none(), "outside click must close Site Info");
}

#[test]
fn geometry_fits_strictly_inside_left_right_and_compact_sidebars() {
    for (label, size, side, open_perm) in [
        ("air-desktop-left", (1280.0, 1024.0), "left", None),
        ("air-desktop-right", (1280.0, 1024.0), "right", None),
        ("air-compact-720x480", (720.0, 480.0), "left", None),
        ("air-compact-select-720x480", (720.0, 480.0), "left", Some(SitePermission::Location)),
        ("air-compact-right", (720.0, 480.0), "right", None),
    ] {
        let (mut rt, _) = harness(size, |s| {
            s.config.sidebar.side = side.into();
            open_web_tab(s, "https://fieldwork.press/dolomites", "The Dolomites", true);
            s.seed_site_info(
                SiteStep::Overview,
                true,
                Some(SitePermissions {
                    camera: PermissionSetting::Ask,
                    microphone: PermissionSetting::Ask,
                    location: PermissionSetting::Allow,
                    notifications: PermissionSetting::Block,
                }),
                Some(Some(4)),
                Some(Some(2_516_582)),
                false,
                open_perm,
            );
        });
        rt.frame(1.0);

        let sb = rect_of(&rt, "sidebar").unwrap_or_else(|| panic!("{label}: missing sidebar"));
        let addr = rect_of(&rt, "address").unwrap_or_else(|| panic!("{label}: missing address"));
        let panel = rect_of(&rt, "site-info").unwrap_or_else(|| panic!("{label}: missing site-info"));
        let card = rect_of(&rt, lointain::view::PAGE).unwrap_or_else(|| panic!("{label}: missing page card"));

        assert!((panel[2] - PANEL_WIDTH).abs() < 0.5, "{label}: width {} != {PANEL_WIDTH}", panel[2]);
        assert!((panel[0] - (sb[0] + PANEL_INSET_X)).abs() < 0.5, "{label}: left inset panel={panel:?} sb={sb:?}");
        assert!(
            ((panel[0] + panel[2]) - (sb[0] + sb[2] - PANEL_INSET_X)).abs() < 0.5,
            "{label}: right inset panel={panel:?} sb={sb:?}"
        );
        assert!((panel[1] - PANEL_TOP).abs() < 0.5, "{label}: top {} != {PANEL_TOP}", panel[1]);
        assert!(panel[1] >= addr[1] + addr[3] + 5.0, "{label}: panel must sit below address pill");
        assert!(
            panel[1] + panel[3] <= size.1 - 54.0,
            "{label}: panel bottom {} overlaps sidebar footer (window height {})",
            panel[1] + panel[3],
            size.1
        );

        // Must never overlap the page card horizontally.
        if side == "left" {
            assert!(panel[0] + panel[2] <= card[0] + 0.5, "{label}: panel {panel:?} overlaps page card {card:?}");
        } else {
            assert!(panel[0] >= card[0] + card[2] - 0.5, "{label}: panel {panel:?} overlaps page card {card:?}");
        }
    }
}

#[test]
fn idle_frames_with_site_info_open_do_zero_work() {
    let mut tab_id = TabId(0);
    let (mut rt, replay) = harness((1280.0, 1024.0), |s| {
        tab_id = open_web_tab(s, "https://fieldwork.press/dolomites", "The Dolomites", true);
    });

    click_key(&mut rt, "site-info-button");
    let req = rt.state.site_info.as_ref().unwrap().req;
    deliver(&mut rt, &replay, Event::SitePermissions {
        tab: tab_id.0,
        origin: "https://fieldwork.press".into(),
        req,
        permissions: Some(SitePermissions::default()),
        error: None,
    });
    deliver(&mut rt, &replay, Event::SiteCookies {
        tab: tab_id.0,
        origin: "https://fieldwork.press".into(),
        req,
        count: Some(2),
    });
    deliver(&mut rt, &replay, Event::SiteStorage {
        tab: tab_id.0,
        origin: "https://fieldwork.press".into(),
        req,
        bytes: Some(1024),
    });
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }

    let (sent0, host0) = {
        let r = replay.borrow();
        (r.sent.len(), r.host.len())
    };
    let redraws0 = lointain::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws));

    for _ in 0..240 {
        rt.frame(1.0 / 120.0);
    }

    let redraws1 = lointain::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws));
    let r = replay.borrow();
    assert_eq!(redraws1 - redraws0, 0, "240 idle frames with Site Info open must do 0 redraws");
    assert_eq!(r.sent.len(), sent0, "240 idle frames with Site Info open must send 0 commands");
    assert_eq!(r.host.len(), host0, "240 idle frames with Site Info open must make 0 host calls");
}

#[test]
fn toggle_button_closes_cleanly_and_back_forward_crash_open_tab_dismiss_stale_panel() {
    use lointain_core::commands::Action;

    let mut tab_id = TabId(0);
    let (mut rt, replay) = harness((1280.0, 1024.0), |s| {
        tab_id = open_web_tab(s, "https://fieldwork.press/dolomites", "The Dolomites", true);
    });

    // Clicking the lock button toggles Site Info open, and clicking it again closes it cleanly.
    click_key(&mut rt, "site-info-button");
    assert!(rt.state.site_info.is_some());
    click_key(&mut rt, "site-info-button");
    assert!(rt.state.site_info.is_none(), "second click on lock button must close Site Info without reopening");
    assert!(!rt.state.bar.open, "closing via lock button must not open command bar");

    // Back and Forward close Site Info immediately before Chromium reports the next URL.
    for action in [Action::Back, Action::Forward] {
        click_key(&mut rt, "site-info-button");
        assert!(rt.state.site_info.is_some());
        rt.update(|s, tx| s.run(action, tx));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.site_info.is_none(), "{action:?} must dismiss Site Info");
    }

    // Foreground OpenTab in the active space dismisses Site Info; background OpenTab leaves it open.
    click_key(&mut rt, "site-info-button");
    assert!(rt.state.site_info.is_some());
    deliver(&mut rt, &replay, Event::OpenTab {
        from: tab_id.0,
        url: "https://example.org/bg".into(),
        foreground: false,
        private: false,
    });
    assert!(rt.state.site_info.is_some(), "background tab must not dismiss active tab's Site Info");
    deliver(&mut rt, &replay, Event::OpenTab {
        from: tab_id.0,
        url: "https://example.org/fg".into(),
        foreground: true,
        private: false,
    });
    assert!(rt.state.site_info.is_none(), "foreground OpenTab must dismiss Site Info");

    // Crashed and LoadFailed on the inspected tab dismiss Site Info.
    rt.update(|s, _| s.select(tab_id));
    rt.frame(1.0 / 60.0);
    click_key(&mut rt, "site-info-button");
    deliver(&mut rt, &replay, Event::Crashed(tab_id.0));
    assert!(rt.state.site_info.is_none(), "tab crash must dismiss Site Info");

    click_key(&mut rt, "site-info-button");
    deliver(&mut rt, &replay, Event::LoadFailed(tab_id.0, "https://fieldwork.press/dolomites".into()));
    assert!(rt.state.site_info.is_none(), "tab load failure must dismiss Site Info");
}

#[test]
fn unsupported_and_refused_states_disable_honestly_and_ignore_stale_data_events() {
    let mut tab_id = TabId(0);
    let (mut rt, replay) = harness((1280.0, 1024.0), |s| {
        tab_id = open_web_tab(s, "https://fieldwork.press/dolomites", "The Dolomites", true);
    });

    click_key(&mut rt, "site-info-button");
    let req = rt.state.site_info.as_ref().unwrap().req;

    // Stale events with mismatched req, tab, or origin are completely ignored.
    deliver(&mut rt, &replay, Event::SiteCookies {
        tab: tab_id.0,
        origin: "https://fieldwork.press".into(),
        req: req + 99,
        count: Some(42),
    });
    deliver(&mut rt, &replay, Event::SiteStorage {
        tab: tab_id.0 + 99,
        origin: "https://fieldwork.press".into(),
        req,
        bytes: Some(9_999_999),
    });
    deliver(&mut rt, &replay, Event::SiteDataCleared {
        tab: tab_id.0,
        origin: "https://other.example".into(),
        req,
        ok: true,
        cookies_deleted: Some(5),
        storage_cleared: true,
        error: None,
    });
    let st = rt.state.site_info.as_ref().unwrap();
    assert_eq!(st.cookies, None, "wrong-req SiteCookies must be ignored");
    assert_eq!(st.storage_bytes, None, "wrong-tab SiteStorage must be ignored");
    assert!(!st.cleared, "wrong-origin SiteDataCleared must be ignored");

    // When CEF reports permissions & data unavailable, UI disables controls honestly.
    deliver(&mut rt, &replay, Event::SitePermissions {
        tab: tab_id.0,
        origin: "https://fieldwork.press".into(),
        req,
        permissions: None,
        error: Some("Browser profile context unavailable".into()),
    });
    deliver(&mut rt, &replay, Event::SiteCookies {
        tab: tab_id.0,
        origin: "https://fieldwork.press".into(),
        req,
        count: None,
    });
    deliver(&mut rt, &replay, Event::SiteStorage {
        tab: tab_id.0,
        origin: "https://fieldwork.press".into(),
        req,
        bytes: None,
    });
    for p in SitePermission::ALL {
        let el = info_of(&rt, &format!("site-perm-{}", p.id())).expect("selector");
        assert!(!el.focusable, "unavailable {} selector must be disabled", p.id());
    }
    assert_eq!(texts_in(&rt, "site-data-summary"), vec!["Unavailable"]);
    assert!(rect_of(&rt, "site-info-error").is_some());

    // Entering Site Data with unavailable data keeps Clear disabled and sends nothing.
    click_key(&mut rt, "site-data-row");
    let clear_el = info_of(&rt, "site-data-clear").expect("clear button");
    assert!(!clear_el.focusable, "Clear site data must be disabled when storage & cookies are unavailable");
    let sent_before = replay.borrow().sent.len();
    click_key(&mut rt, "site-data-clear");
    assert_eq!(replay.borrow().sent.len(), sent_before, "disabled Clear button must dispatch nothing");

    // Refused permission update (e.g. Notifications staying Blocked in private mode) surfaces real error.
    click_key(&mut rt, "site-data-back");
    let req2 = rt.state.site_info.as_ref().unwrap().req;
    deliver(&mut rt, &replay, Event::SitePermissions {
        tab: tab_id.0,
        origin: "https://fieldwork.press".into(),
        req: req2,
        permissions: Some(SitePermissions {
            notifications: PermissionSetting::Block,
            ..Default::default()
        }),
        error: Some("Notifications remained Block for this site".into()),
    });
    let err_txt = texts_in(&rt, "site-info-error").join(" ");
    assert!(err_txt.contains("Notifications remained Block"), "got: {err_txt}");
}
