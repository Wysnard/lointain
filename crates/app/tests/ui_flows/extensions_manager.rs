//! Focused headless tests for native 09 Extension Management (`lointain://extensions`),
//! dock pinning, popup presentation, real Chromium site-access inspection, and Settings parity.

use lointain::ext_manager::{
    ExtensionAccess, HostScope, ManifestAccess, ProfileAccess, SiteAccess, can_manage_site_access,
    chromium_details_url, inspect_all, is_pinned, resolve_site_access, seed_demo_extensions,
    toggle_pin, toolbar_extensions,
};
use lointain::extensions::{Extension, read_all};
use lointain::state::State;
use lointain_core::config::Config;
use lointain_core::model::Browser;
use lointain_core::url;
use lointain_engine::Command;
use lointain_engine::seam::{Replay, Step};
use rune::{Env, Runtime};

fn click(rt: &mut Runtime<State>, key: &str) {
    let ([x, y, w, h], _) = rt
        .presented(key)
        .unwrap_or_else(|| panic!("expected element {key:?} to be presented"));
    rt.pointer_down(x + w / 2.0, y + h / 2.0);
    rt.pointer_up(x + w / 2.0, y + h / 2.0);
    rt.frame(1.0);
}

#[test]
fn native_extensions_tab_opens_without_chromium_and_pins_update_toolbar_and_config() {
    let dir = std::env::temp_dir().join(format!("lointain-ext-mgr-pin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.toml"), lointain_core::config::DEFAULT_FILE).unwrap();

    let replay = Replay::new(vec![Step::Sent(Command::ClosePopover), Step::Sent(Command::FocusUi)]);
    let mut st = State::with(
        dir.clone(),
        Config::default(),
        lointain_core::theme::Theme::default_theme(),
        Browser::first_run(&["Personal".into(), "Work".into()]),
        Default::default(),
        Default::default(),
        Box::new(replay),
    );
    seed_demo_extensions(&mut st, Some("https://fieldnotes.co/dolomites"), None);
    let ublock_id = st.extensions[0].id.clone();
    let readwise_id = st.extensions[1].id.clone();

    st.open_extensions_page();
    let active = st.b.current().active.expect("extensions tab active");
    assert!(st.is_extensions_tab(active));
    assert!(st.is_native_tab(active));
    assert_eq!(st.b.tab(active).unwrap().url, url::EXTENSIONS_URL);
    assert_eq!(st.b.tab(active).unwrap().title, "Extensions");
    assert!(!st.created.contains(&active), "native tab never creates a Chromium tab");

    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.0);

    // Initially only uBlock Origin is pinned beside the address.
    assert!(rt.presented(&format!("ext-{ublock_id}")).is_some(), "uBlock pinned in address pill");
    assert!(rt.presented(&format!("ext-{readwise_id}")).is_none(), "Readwise unpinned");

    // Pin Readwise from `lointain://extensions`.
    click(&mut rt, &format!("ext-mgr-pin-{readwise_id}"));
    assert!(is_pinned(&rt.state, &readwise_id));
    assert!(rt.presented(&format!("ext-{readwise_id}")).is_some(), "Readwise now pinned in address pill");

    // Persisted to config.toml under `[sidebar] pinned_extensions`.
    let saved = Config::parse(&std::fs::read_to_string(dir.join("config.toml")).unwrap()).unwrap();
    assert_eq!(saved.sidebar.pinned_extensions, vec![ublock_id.clone(), readwise_id.clone()]);

    // Unpin both -> 0 icons in toolbar (never auto-falls back to re-showing unpinned icons).
    click(&mut rt, &format!("ext-mgr-pin-{ublock_id}"));
    click(&mut rt, &format!("ext-mgr-pin-{readwise_id}"));
    assert!(rt.state.config.sidebar.pinned_extensions.is_empty());
    assert!(rt.state.ext_manager.pins_cleared);
    assert!(toolbar_extensions(&rt.state).0.is_empty());
    assert!(rt.presented(&format!("ext-{ublock_id}")).is_none());
    assert!(rt.presented(&format!("ext-{readwise_id}")).is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn site_access_reads_real_manifest_and_chromium_profile_and_syncs_on_reload() {
    let root = std::env::temp_dir().join(format!("lointain-ext-site-access-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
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

    // 1. Chromium withholds broad host permissions with no runtime grants -> On click.
    let prefs_withheld = serde_json::json!({
        "extensions": {
            "settings": {
                broad_id: {
                    "location": 1,
                    "path": format!("{broad_id}/1.0_0"),
                    "disable_reasons": [],
                    "first_install_time": "100",
                    "withholding_permissions": true,
                    "runtime_granted_permissions": { "explicit_hosts": [], "scriptable_hosts": [] }
                },
                activetab_id: {
                    "location": 1,
                    "path": format!("{activetab_id}/1.0_0"),
                    "disable_reasons": [],
                    "first_install_time": "200"
                }
            }
        }
    });
    std::fs::write(default_dir.join("Secure Preferences"), prefs_withheld.to_string()).unwrap();

    let exts = read_all(&[], &root.join("Profile"));
    assert_eq!(exts.len(), 2);
    let access = inspect_all(&exts, &[], &root.join("Profile"));
    assert_eq!(
        resolve_site_access(&access[broad_id], Some("https://fieldnotes.co/dolomites")),
        SiteAccess::OnClick
    );
    assert!(can_manage_site_access(&access[broad_id]));

    // activeTab-only extension cannot be broadened to specific sites or all sites.
    assert_eq!(
        resolve_site_access(&access[activetab_id], Some("https://fieldnotes.co/dolomites")),
        SiteAccess::OnClick
    );
    assert!(!can_manage_site_access(&access[activetab_id]));

    // 2. Simulate user granting fieldnotes.co in Chromium (`chrome://extensions/?id=...`).
    let mut st = State::demo();
    st.dir = root.clone();
    assert!(st.reload_extensions());
    assert_eq!(
        resolve_site_access(&st.ext_manager.access[broad_id], Some("https://fieldnotes.co/dolomites")),
        SiteAccess::OnClick
    );

    let prefs_this_site = serde_json::json!({
        "extensions": {
            "settings": {
                broad_id: {
                    "location": 1,
                    "path": format!("{broad_id}/1.0_0"),
                    "disable_reasons": [],
                    "first_install_time": "100",
                    "withholding_permissions": true,
                    "runtime_granted_permissions": { "explicit_hosts": ["https://fieldnotes.co/*"] }
                },
                activetab_id: {
                    "location": 1,
                    "path": format!("{activetab_id}/1.0_0"),
                    "disable_reasons": [],
                    "first_install_time": "200"
                }
            }
        }
    });
    std::fs::write(default_dir.join("Secure Preferences"), prefs_this_site.to_string()).unwrap();

    // `reload_extensions()` detects the real Chromium site-access change even when extension list is unchanged.
    assert!(st.reload_extensions(), "reload detects Chromium site-access change");
    assert_eq!(
        resolve_site_access(&st.ext_manager.access[broad_id], Some("https://fieldnotes.co/dolomites")),
        SiteAccess::ThisSite { host: "fieldnotes.co".into() }
    );
    assert!(!st.reload_extensions(), "second reload is a no-op");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn site_access_button_opens_chromium_details_and_popup_presentation_honours_corner() {
    let mut st = State::demo();
    seed_demo_extensions(&mut st, Some("https://fieldnotes.co/dolomites"), None);
    let ublock_id = st.extensions[0].id.clone();
    let translate_id = st.extensions[2].id.clone();
    st.open_extensions_page();

    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.0);

    // Open popup from `lointain://extensions` -> appears at top-right by default (`sidebar.popup = "right"`).
    click(&mut rt, &format!("ext-mgr-open-{ublock_id}"));
    let ([rx, _, rw, _], _) = rt.presented("ext-popup-panel").expect("popup panel presented");
    assert!(rx + rw > 1200.0, "default top-right corner places popup near right edge: x={rx}, w={rw}");

    // Switch popup corner to left -> popup moves to top-left of the page card.
    rt.update(|s, tx| {
        s.config.sidebar.popup = "left".into();
        tx.instant();
    });
    rt.frame(1.0);
    let ([lx, _, _, _], _) = rt.presented("ext-popup-panel").expect("popup panel presented on left");
    assert!(lx < rx - 300.0, "left corner places popup near left edge of page card: lx={lx}, rx={rx}");

    // Clicking Done closes the popup.
    click(&mut rt, "ext-popup-done");
    assert!(rt.presented("ext-popup-panel").is_none());
    assert_eq!(rt.state.popover, None);

    // Clicking Site Access on activeTab-only Translate does NOT open any fake editor or Chromium tab.
    let tabs_before = rt.state.b.tabs.len();
    click(&mut rt, &format!("ext-mgr-access-{translate_id}"));
    assert_eq!(rt.state.b.tabs.len(), tabs_before, "read-only activeTab pill does not fake controls");

    // Clicking Site Access on uBlock Origin opens Chromium's real `chrome://extensions/?id=<id>`.
    click(&mut rt, &format!("ext-mgr-access-{ublock_id}"));
    let active = rt.state.b.current().active.unwrap();
    assert_eq!(rt.state.b.tab(active).unwrap().url, chromium_details_url(&ublock_id));
}

#[test]
fn settings_extensions_preserves_cards_and_wires_pin_and_manager_link() {
    let mut st = State::demo();
    seed_demo_extensions(&mut st, Some("https://fieldnotes.co/dolomites"), None);
    let readwise_id = st.extensions[1].id.clone();
    st.open_settings_section(lointain::settings::Section::Extensions);

    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.0);

    // All three existing Settings Extensions cards are preserved.
    assert!(rt.presented("settings-card-toolbar-&-popups").is_some());
    assert!(rt.presented("settings-card-chrome-extensions").is_some());
    assert!(rt.presented("settings-card-luau-mods").is_some());

    // Pinning from Settings updates `sidebar.pinned_extensions` immediately.
    assert!(!is_pinned(&rt.state, &readwise_id));
    click(&mut rt, &format!("settings-ext-pin-{readwise_id}"));
    assert!(is_pinned(&rt.state, &readwise_id));

    // Clicking "Dock & access" in Settings opens `lointain://extensions`.
    click(&mut rt, "settings-open-ext-manager");
    let active = rt.state.b.current().active.unwrap();
    assert!(rt.state.is_extensions_tab(active));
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

/// Round 3 F1, F3: with no pins set, the Extensions page agrees with the dock. Every extension
/// with a page reads as pinned ("Unpin … from dock"), a page-less one does not, and the first
/// unpin of twelve leaves eleven (not the old first-two default). The collapsed strip's compact
/// default (two and `+N`) is unchanged until a pin is set. Each monogram on the page has the
/// dock's colour for that extension.
#[test]
fn the_extensions_page_matches_the_dock_and_one_unpin_removes_one() {
    let mut st = State::demo();
    let ids: Vec<String> = (0..12).map(|i| format!("{:0>32}", i)).collect();
    st.extensions = ids
        .iter()
        .enumerate()
        .map(|(i, id)| Extension { id: id.clone(), name: format!("Extension {i}"), page: Some("p.html".into()), popup: true, icon: None })
        .collect();
    let pageless = "z".repeat(32);
    st.extensions.push(Extension { id: pageless.clone(), name: "Background only".into(), page: None, popup: false, icon: None });
    assert!(st.config.sidebar.pinned_extensions.is_empty() && !st.ext_manager.pins_cleared);
    for id in &ids {
        assert!(is_pinned(&st, id), "{id} sits in the dock, so it reads as pinned");
    }
    assert!(!is_pinned(&st, &pageless), "a page-less extension is never in the dock");
    let (strip, more) = toolbar_extensions(&st);
    assert_eq!((strip.len(), more), (2, 10), "the collapsed strip keeps its compact default");

    st.open_extensions_page();
    let mut rt = Runtime::new(st, lointain::view::view, (1280.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let els = rt.elements();
    let texts: Vec<String> = els.iter().filter_map(|e| e.text.clone()).collect();
    assert!(texts.iter().any(|t| t == "Pin an extension to keep it in the dock."), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Dock & access"));
    assert!(!texts.iter().any(|t| t.contains("toolbar") || t.contains("beside the address")), "{texts:?}");
    let label = |rt: &Runtime<State>, id: &str| {
        rt.elements().into_iter().find(|e| e.key.as_deref() == Some(&format!("ext-mgr-pin-{id}"))).and_then(|e| e.label).unwrap_or_default()
    };
    assert_eq!(label(&rt, &ids[3]), "Unpin Extension 3 from dock");
    let l = lointain::view::look(&rt.state);
    for id in &ids {
        let fill = lointain::extensions::monogram_fill(&l, id);
        assert!(els.iter().any(|e| e.fill == fill), "{id}: no monogram in the dock's colour {}", fill.hex());
    }

    click(&mut rt, &format!("ext-mgr-pin-{}", ids[3]));
    let list = rt.state.config.sidebar.pinned_extensions.clone();
    assert_eq!(list.len(), 11, "one unpin removes one: {list:?}");
    assert!(!list.contains(&ids[3]) && !list.contains(&pageless));
    assert_eq!(list, ids.iter().filter(|id| *id != &ids[3]).cloned().collect::<Vec<_>>(), "the order holds");
    assert!(!is_pinned(&rt.state, &ids[3]) && is_pinned(&rt.state, &ids[4]));
    assert_eq!(label(&rt, &ids[3]), "Pin Extension 3 to dock");
}
