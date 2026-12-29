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
        ("Forecast", "Shelved tab · from Personal · just now · weather.example/zurich"),
        ("Recipes", "Shelved folder · from Personal · 1 h ago · 1 kept link"),
        ("Work", "Shelved Space · 2 days ago · 2 tabs · 0 kept links"),
        ("Trains", "Shelved folder · from Personal · 25 days ago · 1 tab"),
    ];
    assert_eq!(rows(&rt), want.map(|(a, b)| (a.to_string(), b.to_string())));
    assert!(texts_in(&rt, "bar-head").iter().any(|t| t == "4 items"), "{:?}", texts_in(&rt, "bar-head"));
}

#[test]
fn found_by_name_by_a_tab_inside_and_by_address() {
    for (q, title, says) in [
        ("recip", "Recipes", "Shelved folder · from"),
        ("risotto", "Recipes", "has “Risotto, step by step”"),
        ("sbb.example", "Trains", "has “Timetable”"),
        ("linear", "Work", "has “Linear"),
        ("zurich", "Forecast", "Shelved tab"),
        ("forecast", "Forecast", "Shelved tab"),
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

// ---- How long things stay -----------------------------------------------------------------------

/// Lets `secs` pass on the app clock, and with it on the calendar.
fn pass(rt: &mut Runtime<State>, secs: u64) {
    rt.update(|s, _| {
        let (now, zone) = s.history_ui.fixed_clock.unwrap();
        s.history_ui.fixed_clock = Some((now + secs, zone));
    });
    rt.frame(secs as f64);
    frames(rt);
}

fn on_the_shelf(rt: &Runtime<State>) -> Vec<String> {
    let b = &rt.state.b;
    b.archived.iter().map(|a| a.name.clone()).chain(b.archived_folders.iter().map(|a| a.folder.name.clone())).collect()
}

/// The shelf of [`shelf`], closed, `keep_days` in force.
fn waiting(keep_days: u32) -> Runtime<State> {
    let mut rt = shelf();
    rt.update(|s, tx| {
        s.close_bar(tx); // sweep: allow, test set-up
        s.toast = Default::default();
        let _ = s.set_setting("shelf.keep_days", lointain_core::config_edit::TomlValue::Int(keep_days));
    });
    // The new value is seen, then has stood long enough.
    pass(&mut rt, 3_601);
    pass(&mut rt, 601);
    rt
}

/// A browser left open deletes what is past its time: the Space, the kept folder and the regular
/// one, the Space with its jar, all without a word; the closed tab stays until quit.
#[test]
fn a_browser_left_open_deletes_what_is_past_its_time_in_silence() {
    let mut rt = waiting(30);
    let jar = rt.state.b.archived[0].jar.0;
    assert_eq!(on_the_shelf(&rt), ["Work", "Trains", "Recipes"]);
    pass(&mut rt, 27 * DAY);
    assert_eq!(on_the_shelf(&rt).len(), 3, "29 days");
    assert!(!rt.state.jar_map.dropped.contains(&jar));
    pass(&mut rt, 3 * DAY);
    assert!(on_the_shelf(&rt).is_empty(), "{:?}", on_the_shelf(&rt));
    assert!(rt.state.jar_map.dropped.contains(&jar), "its logins go through the same door as by hand");
    assert!(rt.state.toast.active().is_none(), "no notice");
    rt.update(|s, tx| s.open_shelf(tx));
    frames(&mut rt);
    assert_eq!(rows(&rt).len(), 1);
}

/// 0 keeps everything, and nothing in the list ever counts down.
#[test]
fn never_is_never_and_no_row_counts_down() {
    let mut rt = waiting(0);
    pass(&mut rt, 900 * DAY);
    assert_eq!(on_the_shelf(&rt).len(), 3);
    let mut rt = waiting(30);
    pass(&mut rt, 27 * DAY);
    rt.update(|s, tx| s.open_shelf(tx));
    frames(&mut rt);
    let all = format!("{:?}", rows(&rt)).to_lowercase();
    for word in ["fade", "left", "expire", "delete", "soon"] {
        assert!(!all.contains(word), "{word}: {all}");
    }
}

/// Typing or stepping to a new number deletes nothing on the way, even when the shelf is looked at
/// meanwhile: a value counts only once it has stood.
#[test]
fn a_number_on_the_way_to_another_deletes_nothing() {
    let mut rt = waiting(30);
    pass(&mut rt, 10 * DAY);
    rt.update(|s, _| { let _ = s.set_setting("shelf.keep_days", lointain_core::config_edit::TomlValue::Int(3)); });
    pass(&mut rt, 3_601);
    assert_eq!(on_the_shelf(&rt).len(), 3, "seen for the first time");
    rt.update(|s, _| { let _ = s.set_setting("shelf.keep_days", lointain_core::config_edit::TomlValue::Int(30)); });
    pass(&mut rt, 601);
    pass(&mut rt, 3_601);
    assert_eq!(on_the_shelf(&rt).len(), 3);
    rt.update(|s, _| { let _ = s.set_setting("shelf.keep_days", lointain_core::config_edit::TomlValue::Int(3)); });
    pass(&mut rt, 3_601);
    pass(&mut rt, 601);
    assert!(on_the_shelf(&rt).is_empty(), "it stood");
}

/// Nothing goes while the shelf is open, its deletion dialog is, or an Undo is on offer; it goes
/// a moment after.
#[test]
fn nothing_goes_from_under_the_eyes_or_an_undo() {
    let mut rt = waiting(30);
    rt.update(|s, tx| s.open_shelf(tx));
    pass(&mut rt, 40 * DAY);
    assert_eq!(on_the_shelf(&rt).len(), 3, "the shelf is open");
    press(&mut rt, Key::Down, false);
    press(&mut rt, Key::Backspace, true);
    assert!(rt.state.confirm.is_some());
    pass(&mut rt, 61);
    assert_eq!(on_the_shelf(&rt).len(), 3, "its dialog is");
    press(&mut rt, Key::Escape, false);
    rt.update(|s, tx| {
        s.close_bar(tx); // sweep: allow, test set-up
        s.confirm = None;
        s.notify_undo("Tab closed"); // sweep: allow, test set-up
        s.history_ui.fixed_clock = s.history_ui.fixed_clock.map(|(t, z)| (t + 61, z));
    });
    assert!(rt.state.toast.offers_undo());
    rt.update(|s, _| { s.toast.set_hovered(true); });
    rt.frame(61.0);
    assert_eq!(on_the_shelf(&rt).len(), 3, "an Undo is on offer");
    rt.update(|s, _| s.toast = Default::default());
    pass(&mut rt, 61);
    assert!(on_the_shelf(&rt).is_empty());
}

/// What an older build archived has no start of its own: it gets one at the first look, saved at
/// once, however long ago it was archived.
#[test]
fn an_older_builds_archives_start_their_time_now() {
    let saved = serde_json::from_str(include_str!("../../../core/tests/fixtures/session-0.2.2.json")).unwrap();
    let b = lointain_core::session::restore(&saved).unwrap();
    let mut s = State::demo();
    s.b = b;
    s.history_ui.fixed_clock = Some((NOW + 400 * DAY, 0));
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1280.0, 1024.0), Env::new(true, 1.0));
    frames(&mut rt);
    assert_eq!(on_the_shelf(&rt).len(), 5);
    let written = serde_json::to_string(&lointain_core::session::save(&rt.state.b)).unwrap();
    assert_eq!(written.matches(&format!("\"since\":{}", NOW + 400 * DAY)).count(), 5, "{written}");
    pass(&mut rt, 29 * DAY);
    assert_eq!(on_the_shelf(&rt).len(), 5);
    pass(&mut rt, DAY + 1);
    assert!(on_the_shelf(&rt).is_empty());
}

// ---- ⇧⌘T: the last thing that left --------------------------------------------------------------

/// Personal, Work and Reading with nothing on the shelf, and a folder "Trip" of one tab here.
fn with_a_folder() -> (Runtime<State>, lointain_core::FolderId) {
    let mut s = State::demo();
    let here = s.b.active_space;
    let t = tab(&mut s, here, "https://sbb.example/basel", "Timetable");
    let f = s.b.create_folder(here, "Trip", Section::Regular, &[t]).unwrap();
    let loose = tab(&mut s, here, "https://loose.example/", "Loose");
    s.b.select_tab(loose).unwrap();
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1280.0, 1024.0), Env::new(true, 1.0));
    frames(&mut rt);
    (rt, f)
}

fn run(rt: &mut Runtime<State>, id: &str) {
    let id = id.to_string();
    rt.update(move |s, tx| s.shortcut(&id, tx));
    frames(rt);
}

fn open_and_close(rt: &mut Runtime<State>, url: &str) {
    let here = rt.state.b.active_space;
    let id = tab(&mut rt.state, here, url, url);
    rt.state.close(id);
    frames(rt);
}

fn is_open(rt: &Runtime<State>, url: &str) -> bool {
    rt.state.b.tabs.values().any(|t| t.url == url)
}

fn has_folder(rt: &Runtime<State>, name: &str) -> bool {
    rt.state.b.spaces.iter().any(|s| s.folders.iter().any(|f| f.name == name))
}

fn has_space(rt: &Runtime<State>, name: &str) -> bool {
    rt.state.b.spaces.iter().any(|s| s.name == name)
}

const OLD: &str = "https://old.example/";
const NEW: &str = "https://new.example/";

/// ⌃W on a folder, its Undo gone, then ⇧⌘T: the folder, not an older tab. Pressed again it goes
/// further back, through whatever left, in the order it left, all in the same second here.
#[test]
fn the_key_brings_back_the_last_thing_that_left_whatever_it_was() {
    let (mut rt, _) = with_a_folder();
    let work = rt.state.b.spaces[1].id;
    open_and_close(&mut rt, "https://first.example/");
    open_and_close(&mut rt, OLD);
    let in_trip = rt.state.b.current().folders.iter().find(|f| f.name == "Trip").unwrap().tabs[0];
    rt.state.b.select_tab(in_trip).unwrap();
    run(&mut rt, "folder.let_go");
    assert!(!has_folder(&rt, "Trip"));
    rt.update(|s, _| s.toast = Default::default());
    rt.update(move |s, _| s.archive_space(work));
    open_and_close(&mut rt, NEW);

    run(&mut rt, "tab.reopen");
    assert!(is_open(&rt, NEW) && !has_space(&rt, "Work"));
    run(&mut rt, "tab.reopen");
    assert!(has_space(&rt, "Work") && rt.state.b.current().name == "Work" && !has_folder(&rt, "Trip"));
    run(&mut rt, "tab.reopen");
    assert!(has_folder(&rt, "Trip") && !is_open(&rt, OLD));
    assert_eq!(rt.state.b.current().name, "Personal", "shown in its own Space");
    run(&mut rt, "tab.reopen");
    assert!(is_open(&rt, OLD));
    run(&mut rt, "tab.reopen");
    let tabs = rt.state.b.tabs.len();
    run(&mut rt, "tab.reopen");
    assert_eq!(rt.state.b.tabs.len(), tabs, "nothing is left to bring back");
}

/// What Undo or the shelf brought back already is skipped, and what the key brought back leaves
/// no Undo that would bring it twice.
#[test]
fn the_key_passes_over_what_came_back_another_way() {
    for by_undo in [true, false] {
        let (mut rt, f) = with_a_folder();
        open_and_close(&mut rt, OLD);
        rt.state.let_go_folder(f);
        if by_undo {
            rt.state.undo_move();
        } else {
            let id = ShelfId::Folder(rt.state.b.archived_folders[0].id);
            rt.state.restore_from_shelf(id);
        }
        frames(&mut rt);
        assert!(has_folder(&rt, "Trip") && !is_open(&rt, OLD));
        run(&mut rt, "tab.reopen");
        assert!(is_open(&rt, OLD), "by_undo: {by_undo}");
        assert_eq!(rt.state.b.spaces.iter().flat_map(|s| &s.folders).filter(|f| f.name.starts_with("Trip")).count(), 1);
    }
    let (mut rt, f) = with_a_folder();
    rt.state.let_go_folder(f);
    assert!(rt.state.can_undo_move());
    run(&mut rt, "tab.reopen");
    assert!(has_folder(&rt, "Trip") && !rt.state.can_undo_move() && !rt.state.toast.offers_undo());
}

/// A tab closed in a Space let go later waits with it: the key brings the Space, then the tab,
/// back in that Space.
#[test]
fn a_tab_closed_in_a_space_let_go_later_comes_after_it() {
    let (mut rt, _) = with_a_folder();
    let (home, work) = (rt.state.b.active_space, rt.state.b.spaces[1].id);
    rt.update(move |s, _| s.switch_space(work));
    open_and_close(&mut rt, OLD);
    rt.update(move |s, _| {
        s.switch_space(home);
        s.archive_space(work);
    });
    run(&mut rt, "tab.reopen");
    assert!(has_space(&rt, "Work") && !is_open(&rt, OLD));
    run(&mut rt, "tab.reopen");
    assert!(is_open(&rt, OLD) && rt.state.b.current().name == "Work");
}

/// Private browsing and the rest never reach each other's: there the key brings back only what
/// closed there, and outside it nothing private.
#[test]
fn the_key_keeps_private_browsing_apart() {
    let (mut rt, f) = with_a_folder();
    open_and_close(&mut rt, OLD);
    rt.state.let_go_folder(f);
    let home = rt.state.b.active_space;
    rt.update(|s, _| s.open_private());
    let private = rt.state.b.active_space;
    tab(&mut rt.state, private, "https://stays.example/", "Stays");
    run(&mut rt, "tab.reopen");
    assert!(rt.state.b.in_private() && !has_folder(&rt, "Trip") && !is_open(&rt, OLD), "nothing from outside");
    open_and_close(&mut rt, "https://secret.example/");
    rt.update(move |s, _| s.switch_space(home));
    run(&mut rt, "tab.reopen");
    assert!(has_folder(&rt, "Trip") && !is_open(&rt, "https://secret.example/"), "nothing private");
    rt.update(move |s, _| s.switch_space(private));
    run(&mut rt, "tab.reopen");
    assert!(is_open(&rt, "https://secret.example/") && rt.state.b.in_private());
}

/// After a restart the closed tabs are gone, and the folders and Spaces let go come back, the last
/// one first; what is let go since comes before them.
#[test]
fn the_key_reaches_back_past_a_restart() {
    let (mut rt, f) = with_a_folder();
    let work = rt.state.b.spaces[1].id;
    rt.state.archive_space(work);
    rt.state.let_go_folder(f);
    open_and_close(&mut rt, OLD);
    let saved = lointain_core::session::save(&rt.state.b);
    let mut s = State::demo();
    s.b = lointain_core::session::restore(&saved).unwrap();
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1280.0, 1024.0), Env::new(true, 1.0));
    frames(&mut rt);
    open_and_close(&mut rt, NEW);
    run(&mut rt, "tab.reopen");
    assert!(is_open(&rt, NEW) && !has_folder(&rt, "Trip"));
    run(&mut rt, "tab.reopen");
    assert!(has_folder(&rt, "Trip") && !has_space(&rt, "Work"));
    run(&mut rt, "tab.reopen");
    assert!(has_space(&rt, "Work") && !is_open(&rt, OLD));
}

// ---- The Shelf view of the History tab ----------------------------------------------------------

/// The shelf of [`shelf`], seen from History through its switch.
fn in_history() -> Runtime<State> {
    let mut rt = shelf();
    press(&mut rt, Key::Escape, false);
    press(&mut rt, Key::Escape, false);
    run(&mut rt, "history.open");
    rt.click("history-view-shelf");
    frames(&mut rt);
    assert!(rt.state.history_ui.on_shelf && !rt.state.bar.open);
    rt
}

fn listed(rt: &Runtime<State>) -> Vec<String> {
    rt.state.history_shelf().into_iter().map(|it| it.name).collect()
}

fn row_of(rt: &Runtime<State>, name: &str) -> String {
    lointain::history::shelf::row_key(rt.state.history_shelf().iter().find(|it| it.name == name).unwrap().id)
}

/// Folders and Spaces by the day they left; no closed tab, and no button that says Restore.
#[test]
fn the_history_page_lists_folders_and_spaces_only() {
    let mut rt = in_history();
    assert_eq!(listed(&rt), ["Recipes", "Work", "Trains"]);
    let texts = texts_in(&rt, "history-root");
    for word in ["Recipes", "1 kept link", "Work", "2 tabs · 0 kept links", "Trains"] {
        assert!(texts.iter().any(|t| t == word), "{word}: {texts:?}");
    }
    assert!(!texts.iter().any(|t| t == "Forecast" || t.contains("Restore") || t == "Clear history"), "{texts:?}");
    rt.click("history-view-pages");
    frames(&mut rt);
    assert!(texts_in(&rt, "history-root").iter().any(|t| t == "Clear history"));
    // The way it was left is the way it opens again.
    rt.click("history-view-shelf");
    let other = rt.state.b.current().tabs[0];
    rt.update(move |s, _| s.select(other));
    run(&mut rt, "history.open");
    assert!(rt.state.history_ui.on_shelf);
}

#[test]
fn a_press_in_history_brings_a_folder_or_a_space_back_whole() {
    let mut rt = in_history();
    let key = row_of(&rt, "Recipes");
    rt.click(&key);
    frames(&mut rt);
    assert!(has_folder(&rt, "Recipes") && rt.state.history_active(), "the page stays, for the next one");
    assert_eq!(listed(&rt), ["Work", "Trains"]);
    let key = row_of(&rt, "Work");
    rt.click(&key);
    frames(&mut rt);
    assert!(rt.state.b.current().name == "Work" && rt.state.b.current().tabs.len() == 2);
}

/// The search field looks through the shelf, inside folders too, and keeps the order of days.
#[test]
fn the_search_in_history_finds_a_folder_by_a_tab_inside() {
    let mut rt = in_history();
    run(&mut rt, "find.open");
    type_str(&mut rt, "risotto");
    assert_eq!(listed(&rt), ["Recipes"]);
    assert!(texts_in(&rt, "history-root").iter().any(|t| t.contains("has “Risotto, step by step”")));
    type_str(&mut rt, " nothing like it");
    assert!(texts_in(&rt, "history-shelf-empty").iter().any(|t| t == "Nothing on the shelf matches"));
    rt.click("history-clear-search");
    frames(&mut rt);
    assert_eq!(listed(&rt).len(), 3);
}

/// The bin asks first and Cancel changes nothing; neither leads to the command bar's shelf.
#[test]
fn deleting_in_history_asks_first() {
    let mut rt = in_history();
    // The bin shows while the pointer is on the row.
    let row = row_of(&rt, "Work");
    let bin = format!("history-shelf-delete-{row}");
    let point = |rt: &mut Runtime<State>| {
        let row = row.clone();
        rt.update(move |s, _| s.history_ui.hovered_row = Some(row));
        frames(rt);
    };
    point(&mut rt);
    rt.click(&bin);
    frames(&mut rt);
    assert!(texts_in(&rt, "confirm-dialog").join(" ").contains("can’t be undone"));
    press(&mut rt, Key::Enter, false);
    assert!(rt.state.confirm.is_none() && !rt.state.bar.open);
    assert_eq!(listed(&rt).len(), 3, "Return cancels");
    point(&mut rt);
    rt.click(&bin);
    frames(&mut rt);
    rt.click("confirm-primary");
    frames(&mut rt);
    assert_eq!(listed(&rt), ["Recipes", "Trains"]);
    assert!(!rt.state.bar.open && rt.state.history_active());
}

/// Tab reaches a row, Down the next, Delete asks about it and Return brings it back, the focus
/// going to the row beside.
#[test]
fn the_keys_work_the_shelf_in_history() {
    let mut rt = in_history();
    let (first, second, third) = (row_of(&rt, "Recipes"), row_of(&rt, "Work"), row_of(&rt, "Trains"));
    let on = |rt: &Runtime<State>| rt.state.history_ui.focused_row.clone().unwrap_or_default();
    for _ in 0..80 {
        if on(&rt) == first {
            break;
        }
        press(&mut rt, Key::Tab, false);
    }
    assert_eq!(on(&rt), first);
    press(&mut rt, Key::Down, false);
    assert_eq!(on(&rt), second);
    press(&mut rt, Key::Delete, false);
    assert!(matches!(rt.state.confirm, Some(SpaceConfirm::DeleteShelved { item: ShelfId::Space(_), .. })));
    press(&mut rt, Key::Escape, false);
    assert_eq!(on(&rt), second, "back on the row it was asked about");
    press(&mut rt, Key::Up, false);
    press(&mut rt, Key::Enter, false);
    assert!(has_folder(&rt, "Recipes"));
    assert_eq!(on(&rt), second);
    press(&mut rt, Key::Down, false);
    assert_eq!(on(&rt), third);
}

/// Private browsing sees none of it, and nothing goes from under the eyes while the view is open.
#[test]
fn the_view_in_history_follows_the_shelfs_rules() {
    let mut rt = in_history();
    pass(&mut rt, 40 * DAY);
    pass(&mut rt, 3_601);
    assert_eq!(on_the_shelf(&rt).len(), 3, "the view is open");
    rt.update(|s, _| s.open_private());
    rt.update(|s, _| {
        s.open_history();
    });
    frames(&mut rt);
    assert!(listed(&rt).is_empty());
    let texts = texts_in(&rt, "history-root");
    assert!(texts.iter().any(|t| t == "The shelf is outside private browsing") && !texts.iter().any(|t| t == "Work"), "{texts:?}");
}
