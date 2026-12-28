//! The start screen belongs to its Space (`start.rs`): its recent pages are the ones visited there,
//! 1 to 6 open them, and a page that is open already is switched to.

use lointain::history_store::HistoryStore;
use lointain::state::State;
use lointain_core::SpaceId;
use lointain_core::commands::HistoryEntry;
use rune::{Key, Mods, Runtime};

use crate::common::{STANDARD, all_texts, press, run_scene, send_key, texts_in};

fn space(s: &State, name: &str) -> SpaceId {
    s.b.spaces.iter().find(|sp| sp.name == name).unwrap().id
}

/// In Reading, a Space with no tab, after `visits` (Space, address, title), oldest first, over a
/// history imported from another browser.
fn reading(visits: &[(&str, &str, &str)]) -> Runtime<State> {
    run_scene("demo", STANDARD, |s| {
        let imported = HistoryEntry { url: "https://imported.example/".into(), title: "Imported page".into(), visits: 9, last: 1_800_000_000 };
        let mut store = HistoryStore::in_memory(&[imported]);
        for (i, (name, url, title)) in visits.iter().enumerate() {
            store.add_visit(url, title, 1_700_000_000 + i as u64, s.b.space_jar(space(s, name)).unwrap());
        }
        s.use_history(store);
        s.switch_space(space(s, "Reading"));
    })
}

fn says(rt: &Runtime<State>, words: &str) -> bool {
    all_texts(rt).iter().any(|t| t == words)
}

/// A page from Work would open here with Reading's logins.
#[test]
fn only_pages_visited_in_this_space_show() {
    let rt = reading(&[("Reading", "https://essays.example/", "Essays"), ("Work", "https://roadmap.example/", "Roadmap")]);
    assert!(says(&rt, "Essays"));
    assert!(!says(&rt, "Roadmap"), "visited in Work only");
    assert!(!says(&rt, "Imported page"), "visited in no Space");
}

fn active_url(rt: &Runtime<State>) -> Option<String> {
    let s = &rt.state;
    s.b.current().active.and_then(|id| s.b.tab(id)).map(|t| t.url.clone())
}

const TWO: [(&str, &str, &str); 2] = [("Reading", "https://older.example/", "Older"), ("Reading", "https://newer.example/", "Newer")];

/// 1 is the newest. ⌘1 stays the tabs', here a pin's; a digit typed in the bar is the bar's.
#[test]
fn a_digit_opens_the_page_that_wears_it_and_cmd_digits_stay_the_tabs() {
    for (digit, url) in [("1", "https://newer.example/"), ("2", "https://older.example/")] {
        let mut rt = reading(&TWO);
        assert!(texts_in(&rt, &format!("start-recent-{digit}")).iter().any(|t| t == digit), "its number shows");
        press(&mut rt, Key::Text(digit.into()));
        assert_eq!(active_url(&rt).as_deref(), Some(url));
    }

    let mut rt = reading(&TWO);
    press(&mut rt, Key::Text("3".into()));
    send_key(&mut rt, Key::Command('1'), Mods { cmd: true, ..Default::default() });
    assert_eq!(active_url(&rt), None, "no third page, and no first tab");
    rt.update(|s, _| {
        let pin = s.b.new_tab(s.b.active_space, "https://pin.example/").unwrap();
        s.b.pin(pin).unwrap();
        s.close(pin);
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.presented("start-recent-1").is_some(), "a closed pin, and still the start screen");
    send_key(&mut rt, Key::Command('1'), Mods { cmd: true, ..Default::default() });
    assert_eq!(active_url(&rt).as_deref(), Some("https://pin.example/"));

    let mut rt = reading(&TWO);
    rt.click("start-go");
    rt.frame(1.0 / 60.0);
    press(&mut rt, Key::Text("1".into()));
    assert_eq!((rt.state.bar.query.text.as_str(), active_url(&rt)), ("1", None));
}

#[test]
fn tab_reaches_the_bar_and_the_pages_and_return_opens_them() {
    let mut rt = reading(&TWO);
    let mut reached = vec![];
    for _ in 0..40 {
        press(&mut rt, Key::Tab);
        let on = rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key);
        reached.extend(on.filter(|k| k.starts_with("start-") && !reached.contains(k)));
    }
    assert_eq!(reached, ["start-go", "start-recent-1", "start-recent-2"]);
    rt.update(|_, tx| tx.focus("start-recent-2", true));
    rt.frame(1.0 / 60.0);
    press(&mut rt, Key::Enter);
    assert_eq!(active_url(&rt).as_deref(), Some("https://older.example/"));

    let mut rt = reading(&TWO);
    rt.update(|_, tx| tx.focus("start-go", true));
    rt.frame(1.0 / 60.0);
    press(&mut rt, Key::Enter);
    assert!(rt.state.bar.open);
}

/// An agent's page, say, opened behind the start screen. The same page open in Work is no reason to
/// leave this Space.
#[test]
fn a_page_open_in_this_space_is_switched_to() {
    let mut rt = reading(&TWO);
    let tabs = |rt: &Runtime<State>| rt.state.b.current().ordered().count();
    rt.update(|s, _| {
        let here = s.b.active_space;
        let folder = s.b.create_folder(here, "Compare", lointain_core::Section::Regular, &[]).unwrap();
        s.b.new_tab_in_folder(here, folder, "https://newer.example").unwrap();
    });
    rt.frame(1.0 / 60.0);
    assert_eq!((active_url(&rt), tabs(&rt)), (None, 1));
    let note = |n: u8| texts_in(&rt, &format!("start-recent-{n}")).iter().any(|t| t == "Switch to tab");
    assert!(note(1) && !note(2));
    rt.click("start-recent-1");
    rt.frame(1.0 / 60.0);
    assert_eq!((active_url(&rt).as_deref(), tabs(&rt)), (Some("https://newer.example"), 1), "no second copy");

    // The demo's Work has this one open.
    let mut rt = reading(&[("Reading", "https://linear.app/", "Linear")]);
    let here = rt.state.b.active_space;
    press(&mut rt, Key::Text("1".into()));
    assert_eq!((rt.state.b.active_space, tabs(&rt)), (here, 1));
}

/// A Space where nothing was visited shows no row, and a page taken out of history leaves the
/// screen with it.
#[test]
fn nothing_visited_here_shows_nothing_and_a_removed_page_goes() {
    let rt = reading(&[("Work", "https://roadmap.example/", "Roadmap")]);
    assert!(rt.presented("start-go").is_some() && rt.presented("start-recents").is_none());

    let mut rt = reading(&TWO);
    rt.update(|s, _| s.remove_history_urls(vec!["https://newer.example/".into()]));
    rt.frame(1.0 / 60.0);
    assert!(says(&rt, "Older") && !texts_in(&rt, "start-recents").iter().any(|t| t == "Newer"));
}
