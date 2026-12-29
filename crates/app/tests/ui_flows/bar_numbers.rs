//! ⌘1 to ⌘9 in the open command bar (`crates/app/src/bar_numbers.rs`): each runs the row that wears
//! it, never one that has just moved, and the keys someone rebound keep what they do.

use crate::common::*;
use lointain::state::{BarMode, State};
use lointain_core::TabId;
use lointain_core::commands::{Action, Target};
use lointain_core::keys::Keymap;
use lointain_core::scope::{BarScope, CommandScope};
use rune::{Key, KeyEvent, Mods, Runtime};

fn bar(query: &str) -> Runtime<State> {
    let mut rt = main_runtime(|_| {}, STANDARD);
    rt.key(cmd('t'));
    rt.frame(1.0 / 60.0);
    type_text(&mut rt, query);
    rt.frame(1.0 / 60.0);
    rt
}

fn digit(rt: &mut Runtime<State>, n: char) {
    rt.key(cmd(n));
    rt.frame(1.0 / 60.0);
}

fn wait(rt: &mut Runtime<State>, secs: f64) {
    for _ in 0..(secs * 60.0) as usize {
        rt.frame(1.0 / 60.0);
    }
}

/// The number a row wears, if it does.
fn worn(rt: &Runtime<State>, row: &str) -> Option<String> {
    texts_in(rt, row).into_iter().find(|t| t.starts_with('⌘') && t.chars().nth(1).is_some_and(|c| c.is_ascii_digit()))
}

fn scoped(scope: CommandScope) -> Runtime<State> {
    let mut rt = main_runtime(|_| {}, STANDARD);
    rt.update(move |s, tx| {
        s.open_bar(BarMode::NewTab, tx);
        s.enter_command_scope(scope);
    });
    wait(&mut rt, 0.1);
    rt
}

fn keys(rt: &mut Runtime<State>, toml: &str) {
    let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();
    let k = Keymap::parse(toml, &actions).unwrap();
    rt.update(move |s, _| s.set_keymap(k));
}

#[test]
fn a_digit_runs_the_row_that_wears_it_and_goes_to_a_tab_with_the_bar_closed() {
    let mut rt = bar("night");
    let rows = rt.state.results();
    let i = rows.iter().position(|r| r.title.starts_with("Night drive")).unwrap();
    assert!(i > 0 && matches!(rows[0].target, Target::Search(_)), "search stays first");
    let n = char::from_digit(i as u32 + 1, 10).unwrap();
    assert_eq!(worn(&rt, &format!("result-{i}")), Some(format!("⌘{n}")));
    assert_eq!(worn(&rt, "result-0"), None, "the selected row says ↵");
    let Target::Tab(night) = rows[i].target else { panic!() };
    digit(&mut rt, n);
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.b.current().active, Some(night));
    // Closed, the same key is the tab's again.
    digit(&mut rt, '3');
    let third = rt.state.numbered_slots()[2];
    assert_eq!(rt.state.b.current().active, Some(third));
    // A digit with no row does nothing, and never goes to a tab behind the bar.
    let mut rt = bar("night");
    let before = rt.state.b.current().active;
    digit(&mut rt, '9');
    rt.update(|s, tx| s.shortcut("tab.1", tx));
    assert!(rt.state.bar.open && rt.state.b.current().active == before);
}

/// Suggestions land after the words are typed and push rows down: a press just after runs
/// nothing, one the person had time to aim runs what it says.
#[test]
fn a_row_that_just_moved_is_never_run() {
    let mut rt = bar("rust");
    wait(&mut rt, 1.0);
    let before = rt.state.results();
    rt.update(|s, tx| {
        s.bar.suggestions = vec!["rust lang".into(), "rust belt".into()];
        tx.instant();
    });
    rt.frame(1.0 / 60.0);
    let after = rt.state.results();
    let i = (1..after.len().min(9)).find(|&i| before.get(i).map(|r| &r.target) != Some(&after[i].target)).unwrap();
    let n = char::from_digit(i as u32 + 1, 10).unwrap();
    digit(&mut rt, n);
    assert!(rt.state.bar.open, "it had just moved");
    // The rows that stayed put still run at once: see `suggest.rs` for what Return does.
    wait(&mut rt, 0.7);
    assert!(rt.state.bar.open);
    assert_eq!(rt.state.results()[i].target, after[i].target);
    digit(&mut rt, n);
    assert!(!rt.state.bar.open, "settled, it runs");

    // What the person typed is their own doing: no wait.
    let mut rt = bar("ru");
    digit(&mut rt, '1');
    assert!(!rt.state.bar.open);
    // Swapped between the frame that drew it and the press: nothing runs.
    let mut rt = bar("rust");
    wait(&mut rt, 1.0);
    rt.state.bar.suggestions = vec!["rust lang".into()];
    let i = (1..9).find(|&i| rt.state.results().get(i).map(|r| &r.target) != before.get(i).map(|r| &r.target)).unwrap();
    digit(&mut rt, char::from_digit(i as u32 + 1, 10).unwrap());
    assert!(rt.state.bar.open);
}

/// Freeing or moving the tab keys takes nothing from the bar, and a digit given to something the
/// open bar answers itself stays with it: that row wears no number.
#[test]
fn rebound_tab_keys_keep_what_they_do() {
    let mut rt = bar("");
    keys(&mut rt, "\"tab.2\" = \"\"\n\"tab.3\" = \"ctrl+3\"\n\"page.reload\" = \"cmd+4\"\n\"bar.edit\" = \"cmd+1\"\n");
    type_text(&mut rt, "e");
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Down);
    assert!(rt.state.results().len() >= 4);
    assert_eq!((worn(&rt, "result-0"), worn(&rt, "result-1"), worn(&rt, "result-2"), worn(&rt, "result-3")), (None, Some("⌘2".into()), Some("⌘3".into()), Some("⌘4".into())));
    digit(&mut rt, '1');
    assert!(rt.state.bar.open && rt.state.bar.mode == BarMode::Edit, "⌘1 is the address here");
    press(&mut rt, Key::Escape);
    let before = rt.state.b.current().active;
    digit(&mut rt, '2');
    assert_eq!(rt.state.b.current().active, before, "freed, it is the page's with the bar closed");
}

/// A row that asks still asks, one that destroys wears no number, and a held key is one press.
#[test]
fn rows_that_ask_still_ask_and_a_held_digit_runs_once() {
    let mut rt = bar("let go");
    let i = rt.state.results().iter().position(|r| r.target == Target::Action(Action::ArchiveSpace)).unwrap();
    let spaces = rt.state.b.spaces.len();
    digit(&mut rt, char::from_digit(i as u32 + 1, 10).unwrap());
    assert!(rt.state.confirm.is_some() && rt.state.b.spaces.len() == spaces);

    let mut rt = bar("delete");
    let i = rt.state.results().iter().position(|r| r.target == Target::Action(Action::DeleteSpace)).unwrap();
    press(&mut rt, Key::Down);
    assert_eq!(worn(&rt, &format!("result-{i}")), None);
    digit(&mut rt, char::from_digit(i as u32 + 1, 10).unwrap());
    assert!(rt.state.confirm.is_none() && rt.state.bar.open);

    // ⌘1 held on a row that opens another list never runs that list's first row.
    let mut rt = scoped(CommandScope::Settings);
    digit(&mut rt, '1');
    let inside = rt.state.bar.scope.clone();
    assert!(matches!(inside, Some(BarScope::Command(CommandScope::SettingEdit(_)))), "{inside:?}");
    let config = rt.state.config().clone();
    for _ in 0..5 {
        rt.repeat_key(KeyEvent { key: Key::Command('1'), mods: Mods { cmd: true, ..Mods::default() } });
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.bar.scope == inside && rt.state.config() == &config);
}

#[test]
fn the_follow_up_lists_wear_numbers_where_a_number_says_enough() {
    let none = |rt: &Runtime<State>| (0..12).all(|i| worn(rt, &format!("followup-{i}")).is_none());
    // Moving: Spaces to pick from.
    let mut rt = scoped(CommandScope::Spaces);
    let to = rt.state.scope_items().iter().position(|i| matches!(i.target, lointain_core::scope::FollowupTarget::Space(id) if id != rt.state.b.active_space)).unwrap();
    let from = rt.state.b.active_space;
    digit(&mut rt, char::from_digit(to as u32 + 1, 10).unwrap());
    assert_ne!(rt.state.b.active_space, from);
    // The shelf: a closed tab comes back.
    let mut rt = main_runtime(|_| {}, STANDARD);
    let t = rt.state.b.current().tabs[2];
    let (title, url) = rt.state.b.tab(t).map(|t| (t.title.clone(), t.url.clone())).unwrap();
    rt.update(move |s, tx| {
        s.close(t);
        s.close(s.b.current().tabs[0]);
        s.open_shelf(tx);
    });
    wait(&mut rt, 0.1);
    assert_eq!(rt.state.scope_items()[1].title, title);
    assert_eq!(worn(&rt, "followup-1").as_deref(), Some("⌘2"));
    digit(&mut rt, '2');
    assert!(rt.state.b.tabs.values().any(|t| t.url == url));
    // A name or a shortcut being typed, and the answer to a question: none.
    for sc in [CommandScope::NewSpace, CommandScope::RenameSpace { space: None, from_space_scope: false }, CommandScope::NewKeptFolder, CommandScope::ShortcutEdit("tab.pin"), CommandScope::ResetSettings] {
        let mut rt = scoped(sc);
        assert!(none(&rt), "{sc:?}");
        let (scope, n) = (rt.state.bar.scope.clone(), rt.state.b.spaces.len());
        digit(&mut rt, '1');
        assert!(rt.state.bar.open && rt.state.bar.scope == scope && rt.state.b.spaces.len() == n, "{sc:?}");
    }
}

/// A long list scrolls: the numbers count the rows in view, and a press runs one of those.
#[test]
fn the_numbers_follow_the_rows_in_view() {
    let mut rt = scoped(CommandScope::Settings);
    let count = rt.state.scope_items().len();
    assert!(count > 15);
    let numbered = |rt: &Runtime<State>| -> Vec<(usize, String)> { (0..count).filter_map(|i| Some((i, worn(rt, &format!("followup-{i}"))?))).collect() };
    let check = |rt: &Runtime<State>| {
        let list = rect_of(rt, "bar-list").unwrap();
        let rows = numbered(rt);
        assert!(rows.len() >= 5, "{rows:?}");
        for (i, n) in &rows {
            let r = rect_of(rt, &format!("followup-{i}")).unwrap();
            assert!(r[1] >= list[1] - 1.5 && r[1] + r[3] <= list[1] + list[3] + 1.5, "row {i} wears {n} out of view: {r:?} in {list:?}");
        }
        rows
    };
    let first = check(&rt);
    assert_eq!(first[0], (1, "⌘2".into()));
    for _ in 0..14 {
        press(&mut rt, Key::Down);
    }
    wait(&mut rt, 1.0);
    let rows = check(&rt);
    assert!(rows[0].0 > 1, "scrolled: {rows:?}");
    let (i, n) = rows[1].clone();
    let want = rt.state.scope_items()[i].target.clone();
    digit(&mut rt, n.chars().nth(1).unwrap());
    let lointain_core::scope::FollowupTarget::EnterScope(sc) = want else { panic!("{want:?}") };
    assert_eq!(rt.state.bar.scope, Some(BarScope::Command(sc)));
}

/// AZERTY types ⌘& where US types ⌘1: the key counts, not what it types.
#[test]
fn a_layout_whose_digits_need_shift_has_the_numbers_too() {
    let mut rt = bar("night");
    let i = rt.state.results().iter().position(|r| matches!(r.target, Target::Tab(_))).unwrap();
    let Target::Tab(TabId(id)) = rt.state.results()[i].target else { panic!() };
    let ch = ['&', 'é', '"'][i];
    let code = [rune::PhysicalKeyCode::Digit1, rune::PhysicalKeyCode::Digit2, rune::PhysicalKeyCode::Digit3][i];
    let mods = Mods { cmd: true, ..Mods::default() };
    let press = rune::PhysicalInput::Key { key: code, mods, pressed: true, repeat: false, text: None, consumed_mods: Mods::default() };
    rt.physical_key_input(press, KeyEvent { key: Key::Command(ch), mods }, Some(ch));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.current().active, Some(TabId(id)));
}
