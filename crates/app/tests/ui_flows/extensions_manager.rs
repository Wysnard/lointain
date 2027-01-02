//! Settings → Extensions as Lointain's only extension manager: every manager address and button
//! lands there, its controls go to Chromium through the hidden manager page (`ext_bridge`) and
//! show Chromium's read, removal asks first, the dock and popups keep working, and site access
//! read from disk stays honest before Chromium answers.

use std::cell::RefCell;
use std::rc::Rc;

use lointain::ext_bridge::Page;
use lointain::ext_manager::{
    ExtensionAccess, HostScope, ManifestAccess, ProfileAccess, SiteAccess, can_manage_site_access, demo_snapshot, inspect_all, is_pinned,
    resolve_site_access, seed_demo_extensions, toggle_pin, toolbar_extensions,
};
use lointain::extensions::{DiskSnapshot, Extension, read_all};
use lointain::settings::Section;
use lointain::state::State;
use lointain::{INITIAL, SCENES, spec};
use lointain_core::config::Config;
use lointain_core::ext_manage::{ExtInfo, ExtOp, MANAGER_URL, Snapshot};
use lointain_core::model::Browser;
use lointain_core::url;
use lointain_engine::seam::{Replay, Step};
use lointain_engine::{Command, Event, PageKey};
use lointain_engine::seam::Host;
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

use crate::common::{assert_inside_x, find_el, maybe_el, rects_overlap, run_scene};

fn click(rt: &mut Runtime<State>, key: &str) {
    let ([x, y, w, h], _) = rt.presented(key).unwrap_or_else(|| panic!("expected element {key:?} to be presented"));
    rt.pointer_down(x + w / 2.0, y + h / 2.0);
    rt.pointer_up(x + w / 2.0, y + h / 2.0);
    rt.frame(1.0);
}

fn texts(rt: &Runtime<State>) -> Vec<String> {
    rt.elements().into_iter().filter(|e| !e.exiting).filter_map(|e| e.text).collect()
}

/// The demo state, with Chromium "running" behind a replay that records what the app sends.
fn live() -> (State, Rc<RefCell<Replay>>) {
    let mut st = State::demo();
    let (engine, replay) = Replay::shared(vec![]);
    st.engine = engine;
    st.engine_live = true;
    seed_demo_extensions(&mut st, Some("https://fieldnotes.co/dolomites"), None);
    (st, replay)
}

fn sent(replay: &RefCell<Replay>) -> Vec<Command> {
    replay.borrow().sent.clone()
}

/// The DevTools calls sent to the manager page: (id, the script).
fn calls(replay: &RefCell<Replay>) -> Vec<(u64, String)> {
    sent(replay)
        .into_iter()
        .filter_map(|c| match c {
            Command::Cdp { id, tab, method, params } if tab == PageKey::Manager && method == "Runtime.evaluate" => {
                let p: serde_json::Value = serde_json::from_str(&params).unwrap();
                assert_eq!(p["userGesture"], true, "every call carries the person's gesture");
                Some((id, p["expression"].as_str().unwrap().to_string()))
            }
            _ => None,
        })
        .collect()
}

/// Chromium answers the call on its way with `snap` (and `error` if it refused the change).
fn answer(rt: &mut Runtime<State>, replay: &RefCell<Replay>, snap: &Snapshot, error: Option<&str>) {
    let (id, _) = calls(replay).pop().expect("a call on its way");
    let mut v = serde_json::to_value(snap).unwrap();
    v["error"] = error.map_or(serde_json::Value::Null, |e| serde_json::Value::String(e.into()));
    // Chromium's names for host access, as the page's script writes them.
    for it in v["items"].as_array_mut().unwrap() {
        if let Some(a) = it["host_access"].as_str().and_then(|a| lointain_core::ext_manage::HostAccess::ALL.into_iter().find(|h| format!("{h:?}") == a)) {
            it["host_access"] = serde_json::Value::String(a.chromium().into());
        }
    }
    let result = serde_json::json!({ "result": { "type": "string", "value": v.to_string() } }).to_string();
    rt.update(move |s, tx| {
        s.on_engine(Event::CdpResult { id, tab: PageKey::Manager, ok: true, result }, tx);
    });
    rt.frame(1.0);
}

fn item<'a>(snap: &'a mut Snapshot, name: &str) -> &'a mut ExtInfo {
    snap.items.iter_mut().find(|i| i.name == name).unwrap()
}

// ---- Every way in leads to Settings → Extensions -----------------------------------------------

#[test]
fn every_manager_address_and_button_opens_settings_extensions_never_chromium() {
    let mut st = State::demo();
    seed_demo_extensions(&mut st, Some("https://fieldnotes.co/dolomites"), None);
    let readwise = st.extensions[1].id.clone();
    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.0);

    let in_settings = |rt: &Runtime<State>, why: &str| {
        let s = &rt.state;
        let active = s.b.current().active.unwrap_or_else(|| panic!("{why}: no active tab"));
        assert!(s.is_settings_tab(active), "{why}: Settings is on screen");
        assert_eq!(s.settings.section, Section::Extensions, "{why}: on Extensions");
        let urls: Vec<&str> = s.b.tabs.values().map(|t| t.url.as_str()).collect();
        assert!(!urls.iter().any(|u| url::is_extensions(u)), "{why}: no tab keeps a manager address: {urls:?}");
        assert!(!s.pages.live_tabs().any(|t| s.b.tab(t).is_some_and(|t| url::is_extensions(&t.url))), "{why}: Chromium loaded no manager page");
    };
    let back_to_a_page = |rt: &mut Runtime<State>| {
        rt.update(|s, _| {
            let page = s.b.current().ordered().find(|&id| !s.is_settings_tab(id)).unwrap();
            s.select(page);
            s.ext_manager.expanded = None;
        });
        rt.frame(1.0);
    };

    for addr in ["chrome://extensions", "chrome://extensions/", "lointain://extensions", "CHROME://EXTENSIONS/shortcuts"] {
        rt.update(move |s, _| {
            s.open_tab(addr);
        });
        rt.frame(1.0);
        in_settings(&rt, addr);
        assert_eq!(rt.state.ext_manager.expanded, None, "{addr} opens the list");
        back_to_a_page(&mut rt);

        // Typed over the page on screen (the bar's Enter on a page) too.
        rt.update(move |s, _| s.navigate_active(addr));
        rt.frame(1.0);
        in_settings(&rt, &format!("{addr} typed over a page"));
        back_to_a_page(&mut rt);
    }

    // Deep links keep the extension: its details open.
    for addr in [format!("chrome://extensions/?id={readwise}"), format!("lointain://extensions?id={readwise}"), format!("lointain://settings/extensions?id={readwise}")] {
        let a = addr.clone();
        rt.update(move |s, _| {
            s.open_tab(&a);
        });
        rt.frame(1.0);
        in_settings(&rt, &addr);
        assert_eq!(rt.state.ext_manager.expanded.as_deref(), Some(readwise.as_str()), "{addr} opens Readwise's details");
        assert!(rt.presented(&format!("settings-ext-details-{readwise}")).is_some(), "{addr}: the details are drawn");
        back_to_a_page(&mut rt);
    }

    // The bar's Manage extensions, the dock's heading, the bar's extension scope row.
    rt.update(|s, tx| s.run(lointain_core::commands::Action::Extensions, tx));
    rt.frame(1.0);
    in_settings(&rt, "Manage extensions");
    back_to_a_page(&mut rt);
    rt.update(|s, _| {
        lointain::extensions::run(s, "ext:lointain://extensions");
    });
    rt.frame(1.0);
    in_settings(&rt, "the bar's extension row for lointain://extensions");
    back_to_a_page(&mut rt);

    // Chromium (an install's bubble) or an extension opening its manager.
    rt.update(|s, tx| {
        s.on_engine(Event::OpenTab { from: lointain_engine::PageKey::Stray, url: format!("chrome://extensions/?id={}", "a".repeat(32)), foreground: true, private: false }, tx);
    });
    rt.frame(1.0);
    in_settings(&rt, "Chromium opening chrome://extensions");
    back_to_a_page(&mut rt);

    // A page sent to chrome://extensions gives way to Settings; its tab goes.
    rt.update(|s, _| {
        s.open_tab("https://store.example/");
    });
    let page = rt.state.b.current().active.unwrap();
    rt.update(|s, tx| {
        s.on_engine(Event::Url(page.into(), "chrome://extensions/".into()), tx);
    });
    rt.frame(1.0);
    in_settings(&rt, "a page that landed on chrome://extensions");
    assert!(rt.state.b.tab(page).is_none(), "the page's tab went");

    // The popup's Site access goes to that extension's details in Settings.
    back_to_a_page(&mut rt);
    let ublock = rt.state.extensions[0].id.clone();
    rt.update(|s, _| s.popover = Some(s.extensions[0].id.clone()));
    rt.frame(1.0);
    click(&mut rt, "ext-popup-access");
    in_settings(&rt, "the popup's Site access");
    assert_eq!(rt.state.ext_manager.expanded.as_deref(), Some(ublock.as_str()));
    assert_eq!(rt.state.popover, None, "the popup closed");
}

#[test]
fn the_manager_page_is_no_tab_and_its_events_change_nothing_on_screen() {
    let (st, _replay) = live();
    let tabs = st.b.tabs.len();
    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.update(|s, tx| {
        for e in [
            Event::Url(PageKey::Manager, MANAGER_URL.into()),
            Event::Title(PageKey::Manager, "Extensions".into()),
            Event::Favicon(PageKey::Manager, "chrome://theme/x".into()),
            Event::PageFocused(PageKey::Manager),
        ] {
            assert!(!s.on_engine(e, tx));
        }
    });
    assert_eq!(rt.state.b.tabs.len(), tabs);
    assert!(rt.state.b.tabs.values().all(|t| !url::is_extensions(&t.url)));
}

// ---- Changes go to Chromium, and the screen shows Chromium's read -------------------------------

#[test]
fn turning_an_extension_off_asks_chromium_and_shows_its_read() {
    let (mut st, replay) = live();
    st.ext_bridge.snapshot = None;
    let ublock = st.extensions[0].id.clone();
    st.open_extensions_settings(None);
    // On screen with Chromium running: the hidden manager page is asked for, nothing shown.
    assert_eq!(st.ext_bridge.page, Page::Loading);
    assert!(sent(&replay).contains(&Command::CreateTab { tab: PageKey::Manager, url: MANAGER_URL.into(), jar: 0 }));
    assert!(!sent(&replay).iter().any(|c| matches!(c, Command::FocusPage(PageKey::Manager))), "the manager page never takes focus");
    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(texts(&rt).iter().any(|t| t.starts_with("Reading your extensions")), "{:?}", texts(&rt));

    // Loaded: the first read goes out.
    rt.update(|s, tx| {
        s.on_engine(Event::Loading { tab: PageKey::Manager, loading: false, back: false, forward: false, secure: false }, tx);
    });
    assert_eq!(rt.state.ext_bridge.page, Page::Ready);
    let (_, js) = calls(&replay).pop().unwrap();
    assert!(js.contains("getExtensionsInfo") && !js.contains("setEnabled"), "a plain read first");
    let mut snap = demo_snapshot(&rt.state, false);
    answer(&mut rt, &replay, &snap, None);
    assert!(rt.presented(&format!("settings-ext-toggle-{ublock}")).is_some(), "the rows are Chromium's now");

    // Turn uBlock off: one call, setEnabled(id, false), and the switch waits for Chromium.
    click(&mut rt, &format!("settings-ext-toggle-{ublock}"));
    let (_, js) = calls(&replay).pop().unwrap();
    assert!(js.contains(&format!("mg.setEnabled(\"{ublock}\", false)")), "{js}");
    let u = ublock.clone();
    let checked = move |rt: &Runtime<State>| rt.state.ext_bridge.snapshot.as_ref().and_then(|x| x.item(&u)).map(|i| i.enabled());
    assert_eq!(checked(&rt), Some(true), "nothing changes until Chromium says so");

    item(&mut snap, "uBlock Origin").state = "DISABLED".into();
    answer(&mut rt, &replay, &snap, None);
    assert_eq!(checked(&rt), Some(false), "Chromium's read: off");
    assert!(texts(&rt).iter().any(|t| t == "Off"));
    assert!(!rt.state.extensions.iter().any(|e| e.id == ublock), "an extension that is off leaves the dock");
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("Turned off uBlock Origin")), "a toast says it");
}

#[test]
fn an_extension_added_from_the_stores_tab_shows_in_settings_open_behind_it() {
    let (mut st, replay) = live();
    st.ext_bridge.page = Page::Ready;
    let settings = st.open_extensions_settings(None).unwrap();
    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let mut snap = demo_snapshot(&rt.state, false);
    answer(&mut rt, &replay, &snap, None);

    // The store's tab comes in front, and the watcher sees the new extension there.
    let id = "p".repeat(32);
    let added = Extension { id: id.clone(), name: "Dark Reader".into(), page: Some("popup.html".into()), popup: true, icon: None };
    rt.update(move |s, _| {
        s.open_tab("https://chromewebstore.google.com/");
        assert!(!s.settings_active());
        let mut extensions = s.extensions.clone();
        extensions.push(added);
        s.extensions_changed_on_disk(Some(DiskSnapshot {
            store: None,
            extensions,
            access: s.ext_manager.access.clone(),
            icons: s.extension_icons.clone(),
            config_ids: Default::default(),
        }));
    });
    assert_eq!(calls(&replay).len(), 2, "Chromium is asked again with Settings behind");
    snap.items.push(ExtInfo { id: id.clone(), name: "Dark Reader".into(), state: "ENABLED".into(), ..Default::default() });
    answer(&mut rt, &replay, &snap, None);

    rt.update(move |s, _| s.select(settings));
    rt.frame(1.0);
    assert!(rt.presented(&format!("settings-ext-toggle-{id}")).is_some(), "the new extension is in the list");
}

#[test]
fn a_refused_change_shows_chromiums_reason_and_keeps_its_state() {
    let (mut st, replay) = live();
    st.ext_bridge.page = Page::Ready;
    let readwise = st.extensions[1].id.clone();
    st.open_extensions_settings(Some(&readwise));
    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 1400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let snap = demo_snapshot(&rt.state, false);
    answer(&mut rt, &replay, &snap, None);

    click(&mut rt, &format!("settings-ext-access-{readwise}-all"));
    // An answer to an earlier question settles nothing.
    let (id, _) = calls(&replay).pop().unwrap();
    rt.update(move |s, tx| {
        s.on_engine(Event::CdpResult { id: id + 1_000, tab: PageKey::Manager, ok: false, result: "late".into() }, tx);
    });
    assert_eq!(rt.state.ext_bridge.error, None);
    answer(&mut rt, &replay, &snap, Some("Cannot change host permissions: blocked by policy"));
    assert_eq!(rt.state.ext_bridge.error.as_deref(), Some("Cannot change host permissions: blocked by policy"));
    assert!(rt.presented("settings-ext-error").is_some());
    let shown = rt.state.ext_bridge.snapshot.as_ref().and_then(|x| x.item(&readwise)).and_then(|i| i.host_access);
    assert_eq!(shown, Some(lointain_core::ext_manage::HostAccess::OnSpecificSites), "still on specific sites, as Chromium read it");
    assert!(rt.presented(&format!("settings-ext-site-{readwise}-0")).is_some(), "its site list still drawn");
}

#[test]
fn a_manager_page_that_closes_fails_what_waits_and_opens_again_next_time() {
    let (mut st, replay) = live();
    let creates = |r: &RefCell<Replay>| sent(r).iter().filter(|c| matches!(c, Command::CreateTab { tab: PageKey::Manager, .. })).count();
    let ublock = st.extensions[0].id.clone();
    // Two requests: the first opens the page, and both wait on it.
    let (tx, rx) = std::sync::mpsc::channel();
    st.ext_request(ExtOp::Refresh, None);
    st.ext_request(ExtOp::SetEnabled { id: ublock.clone(), on: false }, Some(tx));
    assert_eq!((st.ext_bridge.page, creates(&replay)), (Page::Loading, 1));
    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 800.0), Env::new(true, 1.0));
    rt.update(|s, tx| {
        s.on_engine(Event::Loading { tab: PageKey::Manager, loading: false, back: false, forward: false, secure: true }, tx);
        s.on_engine(Event::Crashed(PageKey::Manager), tx);
    });
    let r = rx.try_recv().expect("the CLI got an answer");
    assert!(!r.ok && r.error.unwrap().contains("stopped"), "the crash fails the change");
    assert_eq!(rt.state.ext_bridge.page, Page::Closed);
    assert!(!rt.state.ext_bridge.waiting(), "nothing is left waiting");
    rt.update(|s, _| s.ext_refresh());
    assert_eq!(creates(&replay), 2, "the next request opens the page again");
    assert_eq!(rt.state.ext_bridge.page, Page::Loading);
}

#[test]
fn site_access_private_browsing_and_developer_mode_are_chromiums_own_calls() {
    let (mut st, replay) = live();
    st.ext_bridge.page = Page::Ready;
    let readwise = st.extensions[1].id.clone();
    st.open_extensions_settings(Some(&readwise));
    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 1600.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let mut snap = demo_snapshot(&rt.state, false);
    answer(&mut rt, &replay, &snap, None);
    let last = |r: &RefCell<Replay>| calls(r).pop().unwrap().1;

    click(&mut rt, &format!("settings-ext-access-{readwise}-on-click"));
    assert!(last(&replay).contains(&format!("updateExtensionConfiguration({{extensionId: \"{readwise}\", hostAccess: \"ON_CLICK\"}})")));
    answer(&mut rt, &replay, &snap, None);

    // Its granted site, switched off: Chromium takes the grant back.
    click(&mut rt, &format!("settings-ext-site-{readwise}-0"));
    assert!(last(&replay).contains(&format!("removeHostPermission(\"{readwise}\", \"https://fieldnotes.co/*\")")), "{}", last(&replay));
    answer(&mut rt, &replay, &snap, None);

    // A typed site, granted.
    rt.update(|s, _| s.ext_manager.site_input = rune::TextEdit::new("https://example.com/path"));
    rt.frame(1.0);
    click(&mut rt, "settings-ext-site-current");
    assert!(last(&replay).contains("addHostPermission"), "the page on screen in one click");
    answer(&mut rt, &replay, &snap, None);
    let presses: Vec<_> = rt.elements().into_iter().filter(|e| e.label.as_deref() == Some("Add")).map(|e| e.rect).collect();
    let [x, y, w, h] = presses[0];
    rt.pointer_down(x + w / 2.0, y + h / 2.0);
    rt.pointer_up(x + w / 2.0, y + h / 2.0);
    rt.frame(1.0);
    assert!(last(&replay).contains(&format!("addHostPermission(\"{readwise}\", \"https://example.com/*\")")), "{}", last(&replay));
    assert_eq!(rt.state.ext_manager.site_input.text, "", "the field empties");
    answer(&mut rt, &replay, &snap, None);

    // A site that is no site never reaches Chromium.
    let n = calls(&replay).len();
    rt.update(|s, _| s.ext_manager.site_input = rune::TextEdit::new("file:///etc/passwd"));
    rt.update(|s, _| lointain::settings::add_typed_site(s, &s.ext_manager.expanded.clone().unwrap()));
    assert_eq!(calls(&replay).len(), n);

    click(&mut rt, &format!("settings-ext-incognito-{readwise}"));
    assert!(last(&replay).contains("incognitoAccess: false"), "Readwise was allowed in private: now not");
    answer(&mut rt, &replay, &snap, None);

    // Developer mode: off, so its tools are hidden; on, Chromium's profile setting.
    assert!(rt.presented("settings-ext-load-unpacked").is_none());
    click(&mut rt, "settings-ext-devmode");
    assert!(last(&replay).contains("updateProfileConfiguration({inDeveloperMode: true})"));
    snap.developer_mode = true;
    answer(&mut rt, &replay, &snap, None);
    assert!(rt.presented("settings-ext-load-unpacked").is_some() && rt.presented("settings-ext-update").is_some());
    assert!(rt.presented(&format!("settings-ext-dev-{readwise}")).is_some(), "the open extension shows its id");
}

#[test]
fn developer_tools_reload_inspect_and_errors_reach_chromium() {
    let (mut st, replay) = live();
    st.ext_bridge.page = Page::Ready;
    st.ext_bridge.snapshot = Some(demo_snapshot(&st, true));
    let unpacked = "kbfnbcaeplbcioakkpcpgfkobkghlhen";
    st.open_extensions_settings(Some(unpacked));
    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 1600.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let snap = demo_snapshot(&rt.state, true);
    answer(&mut rt, &replay, &snap, None);
    let last = |r: &RefCell<Replay>| calls(r).pop().unwrap().1;
    click(&mut rt, &format!("settings-ext-reload-{unpacked}"));
    assert!(last(&replay).contains(&format!("dp.reload(\"{unpacked}\"")));
    answer(&mut rt, &replay, &snap, None);
    click(&mut rt, &format!("settings-ext-clear-errors-{unpacked}"));
    assert!(last(&replay).contains("deleteExtensionErrors"));
    answer(&mut rt, &replay, &snap, None);
    click(&mut rt, &format!("settings-ext-errors-{unpacked}"));
    assert!(last(&replay).contains("errorCollection: false"));
    answer(&mut rt, &replay, &snap, None);
    // A turned-off extension has nothing running to inspect.
    assert!(rt.presented(&format!("settings-ext-inspect-{unpacked}")).is_none());
    // With Developer mode off, Chromium is not even asked.
    let n = calls(&replay).len();
    rt.update(|s, _| {
        s.ext_bridge.snapshot.as_mut().unwrap().developer_mode = false;
        s.ext_request(lointain_core::ext_manage::ExtOp::Reload { id: unpacked.into() }, None);
    });
    assert_eq!(calls(&replay).len(), n);
    assert_eq!(rt.state.ext_bridge.error.as_deref(), Some("Turn on Developer mode first"));
}

// ---- Removing: Chromium asks the person in its own dialog, shown over Lointain -----------------

/// A key at the window, as the app's key handler gets it.
fn press(rt: &mut Runtime<State>, ev: KeyEvent) {
    rt.update(move |s, tx| {
        lointain::on_key(s, &ev, tx);
    });
}

fn hosts(replay: &RefCell<Replay>) -> Vec<Host> {
    replay.borrow().host.clone()
}

#[test]
fn remove_asks_chromium_over_lointain_and_a_no_keeps_it() {
    let (mut st, replay) = live();
    st.ext_bridge.page = Page::Ready;
    let ublock = st.extensions[0].id.clone();
    st.open_extensions_settings(Some(&ublock));
    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 1400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let snap = demo_snapshot(&rt.state, false);
    answer(&mut rt, &replay, &snap, None);

    click(&mut rt, &format!("settings-ext-remove-{ublock}"));
    let (_, js) = calls(&replay).pop().unwrap();
    assert!(js.contains(&format!("mg.uninstall(\"{ublock}\", {{showConfirmDialog: true}})")), "Chromium's own removal, with its dialog: {js}");
    let h = hosts(&replay);
    let consent = h.iter().rposition(|x| matches!(x, Host::ManagerConsent(true))).expect("the manager window hosts Chromium's dialog over Lointain");
    assert!(!h[consent..].iter().any(|x| matches!(x, Host::ManagerConsent(false))), "and stays until the person answers");
    assert!(rt.presented(&format!("settings-ext-remove-asking-{ublock}")).is_some(), "Settings says Chromium is asking");
    assert!(texts(&rt).iter().any(|t| t.contains("Chromium is asking you to confirm removing uBlock Origin")));
    // A second removal while Chromium asks is not stacked.
    let n = calls(&replay).len();
    rt.update(|s, _| {
        let id = s.extensions[1].id.clone();
        assert!(!lointain::ext_manager::remove(s, &id, None));
    });
    assert_eq!(calls(&replay).len(), n);

    // The person says no in Chromium's dialog.
    answer(&mut rt, &replay, &snap, Some(&format!("Extension {ublock} uninstall canceled by user.")));
    assert!(matches!(hosts(&replay).last(), Some(Host::ManagerConsent(false))), "the manager window goes back out of sight");
    assert_eq!(rt.state.ext_manager.removing, None);
    assert_eq!(rt.state.ext_bridge.error, None, "a no is not an error");
    assert!(rt.state.ext_bridge.snapshot.as_ref().unwrap().item(&ublock).is_some(), "kept");
    assert!(rt.presented(&format!("settings-ext-remove-{ublock}")).is_some());

    // And yes: Chromium's read has it gone, and so does Settings.
    click(&mut rt, &format!("settings-ext-remove-{ublock}"));
    let mut gone = demo_snapshot(&rt.state, false);
    gone.items.retain(|i| i.id != ublock);
    answer(&mut rt, &replay, &gone, None);
    assert!(rt.presented(&format!("settings-ext-row-{ublock}")).is_none(), "its row went");
    assert_eq!(rt.state.ext_manager.expanded, None, "and its details");
    assert!(!calls(&replay).iter().any(|(_, js)| js.contains("chromewebstore")), "never Chromium's store page");
    let active = rt.state.b.current().active.unwrap();
    assert!(rt.state.is_settings_tab(active), "Settings stays on screen");
}

#[test]
fn keep_it_closes_chromiums_question_and_a_silent_dialog_times_out() {
    let (mut st, replay) = live();
    st.ext_bridge.page = Page::Ready;
    let ublock = st.extensions[0].id.clone();
    st.ext_bridge.snapshot = Some(demo_snapshot(&st, false));
    st.open_extensions_settings(Some(&ublock));
    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 1400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let snap = demo_snapshot(&rt.state, false);
    answer(&mut rt, &replay, &snap, None);
    click(&mut rt, &format!("settings-ext-remove-{ublock}"));
    click(&mut rt, &format!("settings-ext-remove-keep-{ublock}"));
    assert!(sent(&replay).contains(&Command::CloseTab(PageKey::Manager)), "closing the page closes Chromium's dialog: a no");
    assert_eq!(rt.state.ext_manager.removing, None);
    // The page's close fails the call and puts the window back.
    rt.update(|s, tx| {
        s.on_engine(Event::Closed(PageKey::Manager), tx);
    });
    assert!(matches!(hosts(&replay).last(), Some(Host::ManagerConsent(false))));
    assert_eq!(rt.state.ext_bridge.page, Page::Closed);
}

#[test]
fn removing_a_startup_folder_asks_chromium_then_leaves_config() {
    let _guard = crate::common::TempDirGuard::new("ext-remove");
    let dir = _guard.0.clone();
    let folder = dir.join("my-ext");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("manifest.json"), r#"{"manifest_version":3,"name":"Mine","version":"1"}"#).unwrap();
    std::fs::write(dir.join("config.toml"), format!("extensions = [\"{}\"]\n", folder.display())).unwrap();
    let id = lointain::extensions::unpacked_id(&folder);

    let (engine, replay) = Replay::shared(vec![]);
    let config = Config::parse(&std::fs::read_to_string(dir.join("config.toml")).unwrap()).unwrap();
    let st = State::with(dir.clone(), config, lointain_core::theme::Theme::default_theme(), Browser::first_run(&["Personal".into()]), vec![], engine);
    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 900.0), Env::new(true, 1.0));
    rt.update(|s, _| {
        s.engine_live = true;
        s.ext_bridge.page = Page::Ready;
    });
    let mine = Snapshot {
        items: vec![ExtInfo { id: id.clone(), name: "Mine".into(), state: "ENABLED".into(), location: "UNPACKED".into(), may_modify: true, ..Default::default() }],
        ..Default::default()
    };
    rt.update(|s, _| s.ext_bridge.snapshot = Some(mine.clone()));
    let i = id.clone();
    rt.update(move |s, _| assert!(lointain::ext_manager::remove(s, &i, None)));
    assert!(calls(&replay).pop().unwrap().1.contains("mg.uninstall"), "Chromium asks, as for any extension");
    let kept = Config::parse(&std::fs::read_to_string(dir.join("config.toml")).unwrap()).unwrap();
    assert_eq!(kept.extensions.len(), 1, "nothing leaves config.toml before the person says yes");
    answer(&mut rt, &replay, &Snapshot::default(), None);
    let saved = Config::parse(&std::fs::read_to_string(dir.join("config.toml")).unwrap()).unwrap();
    assert!(saved.extensions.is_empty(), "removed: the folder left config.toml: {:?}", saved.extensions);
    assert!(folder.join("manifest.json").exists(), "its files stay on disk");

    // A policy-held extension stays, and says why; Chromium is not asked.
    let n = calls(&replay).len();
    let mut held = mine.clone();
    held.items[0].may_modify = false;
    rt.update(move |s, _| s.ext_bridge.snapshot = Some(held.clone()));
    let i = id.clone();
    rt.update(move |s, _| assert!(!lointain::ext_manager::remove(s, &i, None)));
    assert_eq!(calls(&replay).len(), n);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- Load unpacked: Chromium loads the folder now ------------------------------------------------

#[test]
fn load_unpacked_hands_chromium_the_folder_and_shows_it_at_once() {
    let _guard = crate::common::TempDirGuard::new("ext-load");
    let dir = _guard.0.clone();
    let folder = dir.join("fresh-ext");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("manifest.json"), r#"{"manifest_version":3,"name":"Fresh","version":"2","action":{"default_popup":"p.html"}}"#).unwrap();
    let folder = std::fs::canonicalize(&folder).unwrap();
    let (engine, replay) = Replay::shared(vec![]);
    let st = State::with(dir.clone(), Config::default(), lointain_core::theme::Theme::default_theme(), Browser::first_run(&["Personal".into()]), vec![], engine);
    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 900.0), Env::new(true, 1.0));
    rt.update(|s, _| {
        s.engine_live = true;
        s.ext_bridge.page = Page::Ready;
        s.ext_bridge.snapshot = Some(Snapshot::default());
    });
    let f = folder.to_string_lossy().into_owned();
    rt.update(move |s, _| lointain::ext_manager::load_folder(s, &f, None).unwrap());
    // Developer mode first (Chromium loads unpacked folders only then).
    assert!(calls(&replay).pop().unwrap().1.contains("inDeveloperMode: true"));
    answer(&mut rt, &replay, &Snapshot { developer_mode: true, ..Default::default() }, None);
    let (_, js) = calls(&replay).pop().unwrap();
    assert!(js.contains("dp.loadUnpacked("), "Chromium's own Load unpacked: {js}");
    let h = hosts(&replay);
    assert!(h.iter().any(|x| matches!(x, Host::ManagerFolder(Some(p)) if *p == folder)), "the folder for Chromium's file dialog: {h:?}");
    let fresh = ExtInfo {
        id: "abcdefghijklmnopabcdefghijklmnop".into(),
        name: "Fresh".into(),
        state: "ENABLED".into(),
        location: "UNPACKED".into(),
        may_modify: true,
        path: Some(folder.to_string_lossy().into_owned()),
        ..Default::default()
    };
    answer(&mut rt, &replay, &Snapshot { developer_mode: true, items: vec![fresh], ..Default::default() }, None);
    assert!(matches!(hosts(&replay).last(), Some(Host::ManagerFolder(None))), "the folder is not kept for another dialog");
    assert!(rt.state.extensions.iter().any(|e| e.name == "Fresh" && e.popup), "in the dock now, no restart: {:?}", rt.state.extensions);
    assert!(rt.state.config().extensions.is_empty(), "Chromium keeps it in its profile, not config.toml");
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("Loaded Fresh")), "{:?}", rt.state.toast.active().map(|t| t.message.clone()));

    // A folder with no manifest is refused before Chromium sees it.
    let n = calls(&replay).len();
    let d = dir.to_string_lossy().into_owned();
    rt.update(move |s, _| assert!(lointain::ext_manager::load_folder(s, &d, None).unwrap_err().contains("No manifest.json")));
    assert_eq!(calls(&replay).len(), n);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- Keyboard shortcuts --------------------------------------------------------------------------

#[test]
fn shortcuts_open_from_chromes_address_and_are_set_by_pressing_them() {
    let (mut st, replay) = live();
    st.ext_bridge.page = Page::Ready;
    st.ext_bridge.snapshot = Some(demo_snapshot(&st, false));
    let readwise = st.extensions[1].id.clone();
    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 1400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for addr in ["chrome://extensions/shortcuts", "lointain://extensions/shortcuts"] {
        rt.update(move |s, _| {
            s.ext_manager.shortcuts = false;
            s.open_tab(addr);
        });
        rt.frame(1.0);
        let active = rt.state.b.current().active.unwrap();
        assert!(rt.state.is_settings_tab(active), "{addr}");
        assert!(rt.presented("settings-card-ext-shortcuts").is_some(), "{addr} shows the shortcuts");
        assert!(rt.state.b.tabs.values().all(|t| !url::is_extensions(&t.url)));
    }
    let snap = demo_snapshot(&rt.state, false);
    // Each opening asked Chromium for a fresh read.
    answer(&mut rt, &replay, &snap, None);
    answer(&mut rt, &replay, &snap, None);
    assert!(texts(&rt).iter().any(|t| t == "⇧⌘U"), "uBlock's popup shortcut as Chromium reads it");

    let key = format!("{readwise}-save-page");
    click(&mut rt, &format!("settings-ext-key-edit-{key}"));
    assert!(texts(&rt).iter().any(|t| t == "Press shortcut…"));
    let cmd_shift = Mods { cmd: true, shift: true, ..Default::default() };
    press(&mut rt, KeyEvent { key: Key::Command('k'), mods: cmd_shift });
    rt.frame(1.0);
    let (_, js) = calls(&replay).pop().unwrap();
    assert!(js.contains(&format!("updateExtensionCommand({{extensionId: \"{readwise}\", commandName: \"save-page\", keybinding: \"Command+Shift+K\"}})")), "{js}");
    assert_eq!(rt.state.ext_manager.recording_shortcut, None);
    answer(&mut rt, &replay, &snap, None);

    // ⌥ with ⌘ is one Chromium drops: refused here, nothing sent.
    click(&mut rt, &format!("settings-ext-key-edit-{key}"));
    let n = calls(&replay).len();
    press(&mut rt, KeyEvent { key: Key::Command('k'), mods: Mods { cmd: true, alt: true, ..Default::default() } });
    rt.frame(1.0);
    assert_eq!(calls(&replay).len(), n);
    assert!(rt.state.ext_manager.recording_shortcut.is_some(), "still recording");
    // Delete clears it.
    press(&mut rt, KeyEvent { key: Key::Backspace, mods: Mods::default() });
    rt.frame(1.0);
    assert!(calls(&replay).pop().unwrap().1.contains("keybinding: \"\""));
    answer(&mut rt, &replay, &snap, None);

    // Where it works: everywhere on the Mac.
    click(&mut rt, &format!("settings-ext-scope-{key}-global"));
    assert!(calls(&replay).pop().unwrap().1.contains("scope: \"GLOBAL\""));
    answer(&mut rt, &replay, &snap, None);
    // Escape stops recording without a change.
    click(&mut rt, &format!("settings-ext-key-edit-{key}"));
    let n = calls(&replay).len();
    press(&mut rt, KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(1.0);
    assert_eq!(calls(&replay).len(), n);
    assert_eq!(rt.state.ext_manager.recording_shortcut, None);

    // Back to the list, and the bar's action opens the shortcuts again.
    click(&mut rt, "settings-ext-shortcuts-back");
    assert!(rt.presented("settings-card-chrome-extensions").is_some());
    rt.update(|s, tx| s.run(lointain_core::commands::Action::ExtensionShortcuts, tx));
    rt.frame(1.0);
    assert!(rt.presented("settings-card-ext-shortcuts").is_some());
}

// ---- The CLI drives the same controls -----------------------------------------------------------

#[test]
fn the_cli_reaches_the_same_chromium_calls_by_name() {
    use lointain_core::cli::ExtAction;
    let (mut st, replay) = live();
    st.ext_bridge.page = Page::Ready;
    let readwise = st.extensions[1].id.clone();
    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 800.0), Env::new(true, 1.0));
    let (tx, rx) = std::sync::mpsc::channel();
    let t = tx.clone();
    rt.update(move |s, _| lointain::ext_manager::cli_request(s, Some("readwise"), ExtAction::Enable(false), t));
    assert!(calls(&replay).pop().unwrap().1.contains(&format!("mg.setEnabled(\"{readwise}\", false)")), "found by its name, any case");
    let snap = demo_snapshot(&rt.state, false);
    answer(&mut rt, &replay, &snap, None);
    let r = rx.try_recv().unwrap();
    assert!(r.ok, "{r:?}");
    assert_eq!(r.data.as_ref().unwrap()["done"], "Turned off Readwise");
    assert!(r.data.unwrap()["snapshot"]["items"].as_array().unwrap().len() >= 3, "with Chromium's read");

    let t = tx.clone();
    rt.update(move |s, _| lointain::ext_manager::cli_request(s, Some("Nope"), ExtAction::Reload, t));
    assert!(rx.try_recv().unwrap().error.unwrap().contains("no extension 'Nope'"));

    // Removal: Chromium asks the person; the CLI waits for the answer.
    let t = tx.clone();
    rt.update(move |s, _| lointain::ext_manager::cli_request(s, Some("Readwise"), ExtAction::Uninstall, t));
    assert!(calls(&replay).pop().unwrap().1.contains(&format!("mg.uninstall(\"{readwise}\", {{showConfirmDialog: true}})")));
    assert!(rx.try_recv().is_err(), "no answer until the person's");
    answer(&mut rt, &replay, &snap, Some("Extension uninstall canceled by user."));
    let r = rx.try_recv().unwrap();
    assert!(!r.ok && r.error.unwrap().contains("Kept Readwise"));

    // Shortcuts by the popup's alias and keys as typed.
    let t = tx.clone();
    rt.update(move |s, _| {
        lointain::ext_manager::cli_request(s, Some("uBlock Origin"), ExtAction::Shortcut { command: "popup".into(), keys: Some("cmd+shift+o".into()) }, t)
    });
    assert!(calls(&replay).pop().unwrap().1.contains("commandName: \"_execute_action\", keybinding: \"Command+Shift+O\""));
    answer(&mut rt, &replay, &snap, None);
    assert!(rx.try_recv().unwrap().ok);
    let t = tx.clone();
    rt.update(move |s, _| lointain::ext_manager::cli_request(s, Some("Readwise"), ExtAction::Shortcut { command: "nope".into(), keys: None }, t));
    assert!(rx.try_recv().unwrap().error.unwrap().contains("has no shortcut 'nope'"));
}

// ---- The dock, popups and site access read from disk --------------------------------------------

#[test]
fn pins_from_settings_update_the_dock_and_config() {
    let _guard = crate::common::TempDirGuard::new("ext-mgr-pin");
    let dir = _guard.0.clone();
    std::fs::write(dir.join("config.toml"), lointain_core::config::DEFAULT_FILE).unwrap();

    let replay = Replay::new(vec![Step::Sent(Command::ClosePopover), Step::Sent(Command::FocusUi)]);
    let mut st = State::with(
        dir.clone(),
        Config::default(),
        lointain_core::theme::Theme::default_theme(),
        Browser::first_run(&["Personal".into(), "Work".into()]),
        Default::default(),
        Box::new(replay),
    );
    seed_demo_extensions(&mut st, Some("https://fieldnotes.co/dolomites"), None);
    let ublock_id = st.extensions[0].id.clone();
    let readwise_id = st.extensions[1].id.clone();

    st.open_extensions_page();
    let active = st.b.current().active.expect("settings tab active");
    assert!(st.is_settings_tab(active) && st.is_native_tab(active));
    assert!(!st.pages.is_live(active), "native tab never creates a Chromium tab");

    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.state.config().sidebar.pinned_extensions == vec![ublock_id.clone()]);

    click(&mut rt, &format!("settings-ext-pin-{readwise_id}"));
    assert!(is_pinned(&rt.state, &readwise_id));
    let saved = Config::parse(&std::fs::read_to_string(dir.join("config.toml")).unwrap()).unwrap();
    assert_eq!(saved.sidebar.pinned_extensions, vec![ublock_id.clone(), readwise_id.clone()]);

    click(&mut rt, &format!("settings-ext-pin-{ublock_id}"));
    click(&mut rt, &format!("settings-ext-pin-{readwise_id}"));
    assert!(rt.state.config().sidebar.pinned_extensions.is_empty());
    assert!(rt.state.ext_manager.pins_cleared);
    assert!(toolbar_extensions(&rt.state).0.is_empty());

    // The two cards stay: dock and popups, installed.
    assert!(rt.presented("settings-card-dock-and-popups").is_some());
    assert!(rt.presented("settings-card-chrome-extensions").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn opening_a_popup_from_settings_honours_the_corner() {
    let mut st = State::demo();
    seed_demo_extensions(&mut st, Some("https://fieldnotes.co/dolomites"), None);
    let ublock_id = st.extensions[0].id.clone();
    st.open_extensions_page();
    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.0);

    click(&mut rt, &format!("settings-ext-{ublock_id}"));
    let ([rx, _, rw, _], _) = rt.presented("ext-popup-panel").expect("popup panel presented");
    assert!(rx + rw > 1200.0, "top right by default: x={rx}, w={rw}");
    rt.update(|s, tx| {
        let _ = s.set_setting("sidebar.popup", lointain_core::config_edit::TomlValue::Str("left".into()));
        tx.instant();
    });
    rt.frame(1.0);
    let ([lx, _, _, _], _) = rt.presented("ext-popup-panel").expect("popup panel on the left");
    assert!(lx < rx - 300.0, "left corner: lx={lx}, rx={rx}");
    click(&mut rt, "ext-popup-done");
    assert_eq!(rt.state.popover, None);
}

#[test]
fn site_access_reads_real_manifest_and_chromium_profile_and_syncs_on_reload() {
    let _guard = crate::common::TempDirGuard::new("ext-site-access");
    let root = _guard.0.clone();
    let default_dir = root.join("Profile/Default");
    let broad_id = "cjpalhdlnbpafiamejdnhcphjbkeiagm";
    let activetab_id = "aapbdbdomjkkjkaonfhkkikfgjllcleb";
    let broad_dir = default_dir.join(format!("Extensions/{broad_id}/1.0_0"));
    let activetab_dir = default_dir.join(format!("Extensions/{activetab_id}/1.0_0"));
    std::fs::create_dir_all(&broad_dir).unwrap();
    std::fs::create_dir_all(&activetab_dir).unwrap();
    std::fs::write(
        broad_dir.join("manifest.json"),
        r#"{"manifest_version":3,"name":"uBlock Origin","host_permissions":["<all_urls>"],"action":{"default_popup":"popup.html"}}"#,
    )
    .unwrap();
    std::fs::write(
        activetab_dir.join("manifest.json"),
        r#"{"manifest_version":3,"name":"Translate","permissions":["activeTab"],"action":{"default_popup":"popup.html"}}"#,
    )
    .unwrap();
    let prefs = |grants: serde_json::Value| {
        serde_json::json!({ "extensions": { "settings": {
            broad_id: { "location": 1, "path": format!("{broad_id}/1.0_0"), "disable_reasons": [], "first_install_time": "100",
                "withholding_permissions": true, "runtime_granted_permissions": grants },
            activetab_id: { "location": 1, "path": format!("{activetab_id}/1.0_0"), "disable_reasons": [], "first_install_time": "200" }
        } } })
        .to_string()
    };
    std::fs::write(default_dir.join("Secure Preferences"), prefs(serde_json::json!({ "explicit_hosts": [], "scriptable_hosts": [] }))).unwrap();

    let exts = read_all(&[], &root.join("Profile"));
    assert_eq!(exts.len(), 2);
    let access = inspect_all(&exts, &[], &root.join("Profile"));
    assert_eq!(resolve_site_access(&access[broad_id], Some("https://fieldnotes.co/dolomites")), SiteAccess::OnClick);
    assert!(can_manage_site_access(&access[broad_id]));
    assert_eq!(resolve_site_access(&access[activetab_id], Some("https://fieldnotes.co/dolomites")), SiteAccess::OnClick);
    assert!(!can_manage_site_access(&access[activetab_id]));

    let mut st = State::demo();
    st.dir = root.clone();
    assert!(st.reload_extensions());
    std::fs::write(default_dir.join("Secure Preferences"), prefs(serde_json::json!({ "explicit_hosts": ["https://fieldnotes.co/*"] }))).unwrap();
    assert!(st.reload_extensions(), "reload detects Chromium's site-access change");
    assert_eq!(
        resolve_site_access(&st.ext_manager.access[broad_id], Some("https://fieldnotes.co/dolomites")),
        SiteAccess::ThisSite { host: "fieldnotes.co".into() }
    );
    assert!(!st.reload_extensions(), "second reload is a no-op");

    // Chromium's read keeps an extension that is off out of the dock, even read from disk.
    st.ext_bridge.snapshot = Some(Snapshot {
        items: vec![ExtInfo { id: broad_id.into(), name: "uBlock Origin".into(), state: "DISABLED".into(), ..Default::default() }],
        ..Default::default()
    });
    st.reload_extensions();
    assert!(!st.extensions.iter().any(|e| e.id == broad_id));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn toggle_pin_from_auto_mode_materializes_and_clears_cleanly() {
    let mut st = State::demo();
    st.extensions = vec![
        Extension { id: "a".repeat(32), name: "Alpha".into(), page: Some("p.html".into()), popup: true, icon: None },
        Extension { id: "b".repeat(32), name: "Beta".into(), page: Some("p.html".into()), popup: true, icon: None },
    ];
    st.ext_manager.access.insert(
        "a".repeat(32),
        ExtensionAccess {
            manifest: ManifestAccess { active_tab: true, declared_hosts: vec![], scope: HostScope::None, version: None },
            profile: Some(ProfileAccess::default()),
        },
    );
    assert!(is_pinned(&st, &"a".repeat(32)));
    assert!(is_pinned(&st, &"b".repeat(32)));
    assert!(!toggle_pin(&mut st, &"a".repeat(32)));
    assert!(!is_pinned(&st, &"a".repeat(32)));
    assert!(is_pinned(&st, &"b".repeat(32)));
    assert!(!toggle_pin(&mut st, &"b".repeat(32)));
    assert!(st.ext_manager.pins_cleared);
    assert!(toolbar_extensions(&st).0.is_empty());
}

/// With no pins set, Settings agrees with the dock: every extension with a page reads as pinned,
/// a page-less one does not, and the first unpin of twelve leaves eleven.
#[test]
fn settings_matches_the_dock_and_one_unpin_removes_one() {
    let mut st = State::demo();
    let ids: Vec<String> = (0..12).map(|i| format!("{:0>32}", i)).collect();
    st.extensions = ids
        .iter()
        .enumerate()
        .map(|(i, id)| Extension { id: id.clone(), name: format!("Extension {i}"), page: Some("p.html".into()), popup: true, icon: None })
        .collect();
    let pageless = "z".repeat(32);
    st.extensions.push(Extension { id: pageless.clone(), name: "Background only".into(), page: None, popup: false, icon: None });
    for id in &ids {
        assert!(is_pinned(&st, id), "{id} sits in the dock, so it reads as pinned");
    }
    assert!(!is_pinned(&st, &pageless));
    assert_eq!(toolbar_extensions(&st).0.len(), 2, "the collapsed strip keeps its compact default");

    st.open_extensions_page();
    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 2400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let label = |rt: &Runtime<State>, id: &str| {
        rt.elements().into_iter().find(|e| e.key.as_deref() == Some(&format!("settings-ext-pin-{id}"))).and_then(|e| e.label).unwrap_or_default()
    };
    assert_eq!(label(&rt, &ids[3]), "Unpin Extension 3 from dock");
    click(&mut rt, &format!("settings-ext-pin-{}", ids[3]));
    let list = rt.state.config().sidebar.pinned_extensions.clone();
    assert_eq!(list, ids.iter().filter(|id| *id != &ids[3]).cloned().collect::<Vec<_>>(), "one unpin removes one, order kept");
    assert_eq!(label(&rt, &ids[3]), "Pin Extension 3 to dock");
}

/// An extension loaded by hand says where it runs, on itself; one from the Web Store does not.
#[test]
fn an_unpacked_extension_says_it_runs_in_one_space() {
    let only = |scene: &str| texts(&run_scene(scene, (1320.0, 1400.0), |_| {})).iter().filter(|t| t.ends_with("runs in Personal only.")).count();
    assert_eq!(only("settings-extensions-developer"), 1);
    assert_eq!(only("settings-extensions-details"), 0);
}

/// The bar says what the dock shows: all of them until one is chosen, none after the last unpin.
#[test]
fn the_bar_says_what_the_dock_shows() {
    let value = |rt: &mut Runtime<State>| {
        rt.state.bar.scope = Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::Settings));
        rt.state.scope_items().into_iter().find(|r| r.title == "Pinned dock extensions").and_then(|r| r.value)
    };
    let mut rt = run_scene("settings-extensions", (1320.0, 860.0), |s| s.ext_manager.pins_cleared = false);
    assert_eq!(value(&mut rt).as_deref(), Some("All"));
    rt.state.ext_manager.pins_cleared = true;
    assert_eq!(value(&mut rt).as_deref(), Some("None"));
}

/// In the smallest window the way back from the shortcuts is over the list, on screen; and with
/// nothing installed the card says so first.
#[test]
fn a_small_pane_keeps_the_way_back_and_an_empty_list_says_so() {
    let rt = run_scene("settings-extensions-shortcuts", (640.0, 480.0), |_| {});
    let [_, y, _, h] = find_el(&rt.elements(), "settings-ext-shortcuts-back").rect;
    assert!(y + h < 480.0, "the way back is at {y}");
    let rt = run_scene("settings-extensions", (1320.0, 860.0), |s| s.extensions.clear());
    let says = texts(&rt);
    assert!(says.iter().any(|t| t.starts_with("No extensions yet.")) && !says.iter().any(|t| t.contains("run in every Space")), "{says:?}");
}

/// A search for Developer mode shows its switch without scrolling, whichever view was left open.
#[test]
fn a_search_finds_developer_mode_at_once() {
    for scene in ["settings-extensions", "settings-extensions-shortcuts"] {
        for words in ["developer mode", "load unpacked"] {
            let rt = run_scene(scene, (1320.0, 860.0), |s| s.settings.search = rune::TextEdit::new(words));
            let [_, y, _, h] = find_el(&rt.elements(), "settings-ext-devmode").rect;
            assert!(y + h < 860.0, "{scene}, {words:?}: the switch is at {y}");
        }
    }
}

#[test]
fn settings_extensions_heading_never_overlaps_buttons_across_breakpoint() {
    for (scene, is_private) in [("settings-extensions", false), ("settings-private", true)] {
        for (size, expect_stacked) in [
            ((640.0, 480.0), true),   // a narrow pane: the buttons go under the title
            ((720.0, 480.0), false),  // compact nav
            ((930.0, 640.0), false),  // just below 680pt nav breakpoint
            ((940.0, 640.0), false),  // just above it: the side nav leaves the card its least room
            ((1156.0, 640.0), false), // a row's own controls under its name
            ((1176.0, 640.0), false), // and beside it
            ((1320.0, 860.0), false), // desktop full card
        ] {
            let rt = run_scene(scene, size, |s| {
                if is_private {
                    s.settings.section = Section::Extensions;
                }
            });
            let els = rt.elements();
            let card = find_el(&els, "settings-card-chrome-extensions").rect;
            let manage_btn = find_el(&els, "settings-ext-store").rect;
            let keys_btn = find_el(&els, "settings-ext-shortcuts").rect;
            let heading = els
                .iter()
                .find(|e| e.text.as_deref() == Some("Installed") && !e.exiting && e.path.contains("settings-card-chrome-extensions"))
                .unwrap_or_else(|| panic!("{scene} {size:?}: missing the Installed heading"));

            if let Some(ts) = heading.text_size {
                assert!(
                    heading.rect[2] + 1.0 >= ts[0],
                    "{scene} {size:?}: Installed squeezed to {}pt (needs {}pt)",
                    heading.rect[2],
                    ts[0]
                );
            }
            assert_inside_x(&format!("{scene} {size:?} heading"), card, heading.rect);
            assert_inside_x(&format!("{scene} {size:?} keys_btn"), card, keys_btn);
            assert_inside_x(&format!("{scene} {size:?} manage_btn"), card, manage_btn);
            assert!(!rects_overlap(heading.rect, keys_btn));
            assert!(!rects_overlap(heading.rect, manage_btn));
            assert!(!rects_overlap(keys_btn, manage_btn));
            // Developer mode is a card of its own, and its switch keeps in it.
            assert_inside_x(&format!("{scene} {size:?} developer mode"), find_el(&els, "settings-card-ext-developer").rect, find_el(&els, "settings-ext-devmode").rect);
            if expect_stacked {
                assert!(
                    heading.rect[1] + heading.rect[3] <= keys_btn[1] + 0.5,
                    "{scene} {size:?}: expected stacked heading {:?} above {:?}",
                    heading.rect,
                    keys_btn
                );
            } else {
                assert!(
                    (heading.rect[1] - keys_btn[1]).abs() < 20.0,
                    "{scene} {size:?}: expected inline heading {:?} beside {:?}",
                    heading.rect,
                    keys_btn
                );
            }

            // P4 check: extension names must NOT truncate to ~5 letters across breakpoints.
            if !is_private {
                for ext_name in ["Bitwarden Password Manager", "Lointain Hello"] {
                    let name_el = els
                        .iter()
                        .find(|e| {
                            !e.exiting
                                && e.path.contains("settings-card-chrome-extensions")
                                && e.text.as_deref() == Some(ext_name)
                        })
                        .unwrap_or_else(|| panic!("{scene} {size:?}: missing expected extension name '{ext_name}'"));
                    let ts = name_el
                        .text_size
                        .unwrap_or_else(|| panic!("{scene} {size:?}: missing text_size for '{ext_name}'"));
                    assert!(
                        name_el.rect[2] + 1.0 >= ts[0],
                        "{scene} {size:?}: extension name '{ext_name}' truncated to {}pt (needs {}pt)",
                        name_el.rect[2],
                        ts[0]
                    );
                }
            }
        }
    }

    // Frame-0 single-card Settings width propagation (catches M27 for Settings).
    let mut s = State::demo();
    let (_, setup) = SCENES.iter().find(|(n, _)| *n == "settings-extensions").unwrap();
    setup(&mut s);
    s.slot = None;
    INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(spec()).headless_runtime((720.0, 480.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let els = rt.elements();
    assert!(
        maybe_el(&els, "settings-nav-compact").is_some(),
        "frame 0 single-card Settings at 720x480 must use compact nav via width_override"
    );
}
