use super::*;
use lointain::extensions::{DiskSnapshot, Extension, runs_here};
use lointain_core::ext_mirror::Mirrored;
use lointain_engine::PageKey;

// ---- the first Space's Web Store extensions in the other Spaces (`ext_mirror.rs`) ----------------

const BITWARDEN: &str = "nngceckbapebfimnlniiiahkandclblb";

/// The first Space's extensions read from disk: Bitwarden, kept to one site, on or off.
fn on_disk(on: bool) -> DiskSnapshot {
    let e = Extension { id: BITWARDEN.into(), name: "Bitwarden".into(), page: Some("popup.html".into()), popup: true, icon: None };
    DiskSnapshot {
        extensions: vec![e],
        access: Default::default(),
        icons: Default::default(),
        config_ids: Default::default(),
        store: Some(vec![Mirrored::new(BITWARDEN.into(), on, true, vec!["https://bank.example/*".into()])]),
    }
}

/// The app running, on Work's page (its jar is 1).
fn in_work() -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (mut rt, replay) = app_with(vec![Step::Got(Event::Ready)], World::default(), |s| {
        let work = s.b.spaces[1].id;
        s.b.new_tab(work, &format!("http://{HOME}")).unwrap();
        s.b.switch_space(work).unwrap();
        s.everywhere_extensions = Some(Default::default());
    });
    settle(&mut rt);
    asked(&replay);
    (rt, replay)
}

/// What the app asked of the hidden page, since last asked.
fn asked(replay: &RefCell<Replay>) -> Vec<String> {
    let mut r = replay.borrow_mut();
    std::mem::take(&mut r.sent)
        .into_iter()
        .filter_map(|c| match c {
            Command::CreateTab { tab: PageKey::Mirror, url, jar } => Some(format!("open {url} in {jar}")),
            Command::Cdp { id, tab: PageKey::Mirror, params, .. } => Some(format!("{id} {params}")),
            Command::CloseTab(PageKey::Mirror) => Some("close".into()),
            Command::HoldJar(j) => Some(format!("hold {j}")),
            Command::ReleaseJar(j) => Some(format!("release {j}")),
            Command::CreateTab { url, jar: 1, .. } => Some(format!("page {url}")),
            _ => None,
        })
        .collect()
}

fn tell(rt: &mut Runtime<State>, replay: &RefCell<Replay>, e: Event) {
    replay.borrow_mut().deliver(e);
    settle(rt);
}

/// The page loads, runs its script, which Chromium answers with `value`, and closes. The script.
fn answered(rt: &mut Runtime<State>, replay: &RefCell<Replay>, value: serde_json::Value) -> String {
    tell(rt, replay, Event::Loading { tab: PageKey::Mirror, loading: false, back: false, forward: false, secure: false });
    let script = asked(replay).pop().expect("the script runs once the page loaded");
    let id = script.split(' ').next().unwrap().parse().unwrap();
    let result = serde_json::json!({ "result": { "value": value.to_string() } }).to_string();
    tell(rt, replay, Event::CdpResult { id, tab: PageKey::Mirror, ok: true, result });
    assert_eq!(asked(replay), ["close"]);
    tell(rt, replay, Event::Closed(PageKey::Mirror));
    script
}

fn here(rt: &Runtime<State>) -> bool {
    rt.state.extensions.iter().any(|e| runs_here(&rt.state, e))
}

/// An open Space is made to match once, by a page nobody sees, with the sites the person allowed;
/// its button shows only when Chromium says it is on there. A change in the first Space follows.
#[test]
fn a_space_gets_the_first_spaces_extensions_and_their_changes() {
    let (mut rt, replay) = in_work();
    assert_eq!(asked(&replay), [""; 0], "no extension: no page is opened");
    let tabs = rt.state.b.tabs.len();
    rt.update(|s, _| {
        s.extensions_changed_on_disk(Some(on_disk(true)));
    });
    settle(&mut rt);
    assert_eq!(asked(&replay), ["open chrome://extensions/ in 1"]);
    assert!(!here(&rt), "not offered before it is there");
    let script = answered(&mut rt, &replay, serde_json::json!({ "running": [BITWARDEN], "missing": [], "errors": [] }));
    assert!(script.contains("https://bank.example/*") && script.contains("ON_SPECIFIC_SITES"), "{script}");
    assert!(here(&rt));
    assert_eq!(asked(&replay), [""; 0], "once is enough");
    assert_eq!(rt.state.b.tabs.len(), tabs, "the page is no tab");

    rt.update(|s, _| {
        s.extensions_changed_on_disk(Some(on_disk(false)));
    });
    settle(&mut rt);
    assert_eq!(asked(&replay), ["open chrome://extensions/ in 1"]);
    answered(&mut rt, &replay, serde_json::json!({ "running": [], "missing": [], "errors": [] }));
    assert!(!here(&rt), "switched off in the first Space, off here");
}

/// One added while this Space is open comes at the next start: said once. A page that crashes is
/// let go, and nothing is opened over and over.
#[test]
fn a_new_one_says_when_it_comes_and_a_crash_is_let_go() {
    let (mut rt, replay) = in_work();
    rt.update(|s, _| {
        s.extensions_changed_on_disk(Some(on_disk(true)));
    });
    settle(&mut rt);
    asked(&replay);
    let late = serde_json::json!({ "running": [], "missing": [BITWARDEN], "errors": [] });
    answered(&mut rt, &replay, late);
    let said = "Bitwarden will be in your other Spaces the next time Lointain starts";
    assert!(texts_in(&rt, "notice").iter().any(|t| t == said), "{:?}", texts_in(&rt, "notice"));

    rt.update(|s, _| {
        s.extensions_changed_on_disk(Some(on_disk(false)));
    });
    settle(&mut rt);
    asked(&replay);
    tell(&mut rt, &replay, Event::Crashed(PageKey::Mirror));
    assert_eq!(asked(&replay), ["close"]);
    tell(&mut rt, &replay, Event::Closed(PageKey::Mirror));
    assert_eq!(asked(&replay), [""; 0]);
}

/// Bitwarden was on every site in Work when Lointain last ran, and is now kept to one: Work's page
/// waits for that. It does not wait for ever: a page that fails lets it go, and says so.
#[test]
fn no_page_opens_in_a_space_whose_extensions_are_wider_than_they_should_be() {
    let last = |access: &str| serde_json::json!({ "jars": { "1": { "own": [], "matched": [{ "id": BITWARDEN, "on": true, "access": access, "sites": [] }] } } }).to_string();
    let start = |access: &'static str| {
        let (mut rt, replay) = app_with(vec![Step::Got(Event::Ready)], World::default(), move |s| {
            let work = s.b.spaces[1].id;
            s.b.new_tab(work, &format!("http://{HOME}")).unwrap();
            s.b.switch_space(work).unwrap();
            let profile = s.dir.join("Profile");
            std::fs::create_dir_all(&profile).unwrap();
            std::fs::write(profile.join("ext-mirror.json"), last(access)).unwrap();
            s.ext_mirror = lointain::ext_mirror::ExtMirror::at_start(&profile, on_disk(true).store, &[1]);
        });
        settle(&mut rt);
        (rt, replay)
    };
    let (page, open) = (format!("page http://{HOME}"), "open chrome://extensions/ in 1".to_string());

    let (_, replay) = start("ON_CLICK");
    assert_eq!(asked(&replay), [page.clone(), open.clone()], "it had less: nothing to wait for");

    let (mut rt, replay) = start("ON_ALL_SITES");
    assert_eq!(asked(&replay), ["hold 1".to_string(), page.clone(), open.clone()]);
    tell(&mut rt, &replay, Event::Loading { tab: PageKey::Mirror, loading: false, back: false, forward: false, secure: false });
    let script = asked(&replay).pop().unwrap();
    assert!(script.contains("n < 0"), "a page that waits does not wait for a download: {script}");
    let id = script.split(' ').next().unwrap().parse().unwrap();
    let value = serde_json::json!({ "running": [BITWARDEN], "missing": [], "errors": [] }).to_string();
    tell(&mut rt, &replay, Event::CdpResult { id, tab: PageKey::Mirror, ok: true, result: serde_json::json!({ "result": { "value": value } }).to_string() });
    assert_eq!(asked(&replay), ["release 1", "close"]);
    let kept = std::fs::read_to_string(rt.state.dir.join("Profile/ext-mirror.json")).unwrap();
    assert!(kept.contains("https://bank.example/*"), "the next start has nothing to wait for: {kept}");

    let (mut rt, replay) = start("ON_ALL_SITES");
    asked(&replay);
    tell(&mut rt, &replay, Event::Crashed(PageKey::Mirror));
    assert_eq!(asked(&replay), ["release 1", "close"]);
    assert!(texts_in(&rt, "notice").iter().any(|t| t.contains("could not update the extensions")), "{:?}", texts_in(&rt, "notice"));
}
