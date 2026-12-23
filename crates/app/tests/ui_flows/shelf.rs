//! The shelf in the command bar: one list of let-go folders and Spaces and closed tabs, newest
//! first, found by name, tab title and address, restored with Return, deleted after a dialog.

use lointain::confirm::SpaceConfirm;
use lointain::state::State;
use lointain_core::scope::{BarScope, CommandScope, FollowupTarget};
use lointain_core::shelf::ShelfId;
use lointain_core::{Section, SpaceId, TabId};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

use crate::common::texts_in;

const DAY: u64 = 86_400;
const NOW: u64 = 1_797_130_000;

fn frames(rt: &mut Runtime<State>) {
    for _ in 0..3 {
        rt.frame(1.0 / 60.0);
    }
}

fn press(rt: &mut Runtime<State>, key: Key, cmd: bool) {
    rt.key(KeyEvent { key, mods: Mods { cmd, ..Default::default() } });
    frames(rt);
}

fn type_str(rt: &mut Runtime<State>, s: &str) {
    for c in s.chars() {
        press(rt, Key::Text(c.to_string()), false);
    }
}

fn tab(s: &mut State, sp: SpaceId, url: &str, title: &str) -> TabId {
    let id = s.b.new_tab(sp, url).unwrap();
    let t = s.b.tab_mut(id).unwrap();
    (t.title, t.loading) = (title.into(), false);
    id
}

/// Work, let go two days ago; a kept folder let go an hour ago; a regular one 25 days ago; a tab
/// just closed. The shelf open on them.
fn shelf() -> Runtime<State> {
    let mut s = State::demo();
    s.history_ui.fixed_clock = Some((NOW, 0));
    let here = s.b.active_space;
    let work = s.b.spaces[1].id;
    s.b.archive_space(work, NOW - 2 * DAY).unwrap();
    for (name, section, url, title, at) in [
        ("Trains", Section::Regular, "https://sbb.example/basel", "Timetable", NOW - 25 * DAY),
        ("Recipes", Section::Kept, "https://food.example/risotto", "Risotto, step by step", NOW - 3_600),
    ] {
        let t = tab(&mut s, here, url, title);
        let f = s.b.create_folder(here, name, section, &[t]).unwrap();
        s.b.archive_folder(here, f, at).unwrap();
    }
    let t = tab(&mut s, here, "https://weather.example/zurich", "Forecast");
    s.close(t);
    s.bar_inline = true;
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1280.0, 1024.0), Env::new(true, 1.0));
    frames(&mut rt);
    rt.update(|s, tx| s.open_shelf(tx));
    frames(&mut rt);
    rt
}

fn rows(rt: &Runtime<State>) -> Vec<(String, String)> {
    rt.state.scope_items().into_iter().map(|r| (r.title, r.subtitle)).collect()
}

#[test]
fn one_list_newest_first_says_what_where_and_when() {
    let rt = shelf();
    let want = [
        ("Forecast", "Closed tab · from Personal · just now · weather.example/zurich"),
        ("Recipes", "Folder · from Personal · 1 h ago · 1 kept link"),
        ("Work", "Space · 2 days ago · 2 tabs · 0 kept links"),
        ("Trains", "Folder · from Personal · 25 days ago · fades in 5 days · 1 tab"),
    ];
    assert_eq!(rows(&rt), want.map(|(a, b)| (a.to_string(), b.to_string())));
    assert!(texts_in(&rt, "bar-head").iter().any(|t| t == "4 items"), "{:?}", texts_in(&rt, "bar-head"));
}

#[test]
fn found_by_name_by_a_tab_inside_and_by_address() {
    for (q, title, says) in [
        ("recip", "Recipes", "Folder · from"),
        ("risotto", "Recipes", "has “Risotto, step by step”"),
        ("sbb.example", "Trains", "has “Timetable”"),
        ("linear", "Work", "has “Linear"),
        ("zurich", "Forecast", "Closed tab"),
        ("forecast", "Forecast", "Closed tab"),
    ] {
        let mut rt = shelf();
        type_str(&mut rt, q);
        let got = rows(&rt);
        assert_eq!(got.len(), 1, "{q}: {got:?}");
        assert!(got[0].0 == title && got[0].1.contains(says), "{q}: {got:?}");
    }
    let mut rt = shelf();
    type_str(&mut rt, "nothing like it");
    assert!(rows(&rt).is_empty());
    assert!(texts_in(&rt, "bar-list").iter().any(|t| t == "Nothing on the shelf matches"));
}

#[test]
fn return_restores_each_kind() {
    let mut rt = shelf();
    press(&mut rt, Key::Enter, false);
    let active = |rt: &Runtime<State>| rt.state.b.active_tab().map(|t| t.url.clone()).unwrap_or_default();
    assert_eq!(active(&rt), "https://weather.example/zurich");
    assert!(rt.state.closed.is_empty());
    for (q, check) in [
        ("recipes", (|s| s.b.current().folders.iter().any(|f| f.name == "Recipes" && f.section == Section::Kept)) as fn(&State) -> bool),
        ("trains", |s| s.b.current().folders.iter().any(|f| f.name == "Trains" && f.section == Section::Regular)),
        ("work", |s| s.b.current().name == "Work" && s.b.current().tabs.len() == 2),
    ] {
        rt.update(|s, tx| s.open_shelf(tx));
        frames(&mut rt);
        type_str(&mut rt, q);
        press(&mut rt, Key::Enter, false);
        assert!(!rt.state.bar.open && check(&rt.state), "{q}");
    }
    rt.update(|s, tx| s.open_shelf(tx));
    frames(&mut rt);
    assert_eq!(rows(&rt)[0].0, "The shelf is empty");
    press(&mut rt, Key::Backspace, true);
    assert!(rt.state.confirm.is_none(), "nothing to delete");
}

/// Delete is the second action on every row, by ⌘⌫ or the row's button. It asks first, Cancel has
/// the focus, and saying no returns to what was typed.
#[test]
fn delete_asks_first_whatever_it_is() {
    let mut rt = shelf();
    for (q, words) in [("forecast", "This leaves the shelf for good"), ("recipes", "The folder and 1 kept link will be deleted"), ("work", "2 tabs will be deleted, with this Space’s logins")] {
        rt.update(|s, tx| s.open_shelf(tx));
        frames(&mut rt);
        type_str(&mut rt, q);
        let Some(FollowupTarget::Restore(id)) = rt.state.scope_items().first().map(|r| r.target.clone()) else { panic!("{q}") };
        press(&mut rt, Key::Backspace, true);
        assert!(matches!(rt.state.confirm, Some(SpaceConfirm::DeleteShelved { item, .. }) if item == id), "{q}");
        let body = texts_in(&rt, "confirm-dialog").join(" ");
        assert!(body.contains(words) && body.contains("can’t be undone"), "{q}: {body}");
        press(&mut rt, Key::Enter, false);
        assert_eq!((rt.state.bar.scope.clone(), rt.state.bar.query.text.as_str()), (Some(BarScope::Command(CommandScope::Shelf)), q), "Return cancels");
        let which = match id {
            ShelfId::Space(a) => format!("space-{}", a.0),
            ShelfId::Folder(a) => format!("folder-{}", a.0),
            ShelfId::Tab(n) => format!("tab-{n}"),
        };
        rt.click(&format!("shelf-delete-{which}"));
        frames(&mut rt);
        rt.click("confirm-primary");
        frames(&mut rt);
        assert!(rt.state.shelf_rows("").iter().all(|r| r.target != FollowupTarget::Restore(id)), "{q}: gone");
    }
    assert_eq!(rt.state.shelf_rows("").len(), 1, "the rest stays");
}

/// Closed tabs are memory only: a saved session holds let-go folders and Spaces, and none of them.
#[test]
fn closed_tabs_stay_out_of_the_saved_session() {
    let rt = shelf();
    let saved = serde_json::to_string(&lointain_core::session::save(&rt.state.b)).unwrap();
    assert!(saved.contains("food.example") && !saved.contains("weather.example"));
}

/// The commands old habits type lead here: "archive" offers the shelf, and → or Return opens it.
#[test]
fn typing_archive_leads_to_the_shelf() {
    let mut rt = shelf();
    press(&mut rt, Key::Escape, false);
    for q in ["archive", "archived folders", "shelf"] {
        rt.update(|s, tx| s.open_bar(lointain::state::BarMode::NewTab, tx));
        frames(&mut rt);
        type_str(&mut rt, q);
        let at = rt.state.results().iter().position(|r| r.title == "Shelf").unwrap_or_else(|| panic!("{q}"));
        for _ in 0..at {
            press(&mut rt, Key::Down, false);
        }
        press(&mut rt, Key::Enter, false);
        assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::Shelf)), "{q}");
        press(&mut rt, Key::Escape, false);
        press(&mut rt, Key::Escape, false);
    }
}
