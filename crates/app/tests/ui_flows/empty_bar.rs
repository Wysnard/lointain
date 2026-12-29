//! The empty command bar: what it offers to do to the tab on screen, then the tabs you were just on.
//! Which actions fit which tab is `commands::here_actions`' (tests in `core/src/commands/tests.rs`).

use crate::common::*;
use lointain::state::{BarMode, State};
use lointain_core::TabKind;
use lointain_core::commands::{Action, Kind, Target};
use rune::{Key, Runtime};

fn open(setup: impl FnOnce(&mut State)) -> Runtime<State> {
    let mut rt = main_runtime(setup, STANDARD);
    rt.key(cmd('t'));
    rt.frame(1.0 / 60.0);
    rt
}

fn titles(rt: &Runtime<State>, kind: Kind) -> Vec<String> {
    rt.state.results().into_iter().filter(|r| r.kind == kind).map(|r| r.title).collect()
}

/// This tab first, then recent tabs; Return and ⌘1 still go to the tab you were last on.
#[test]
fn return_on_an_empty_bar_still_goes_to_the_last_tab() {
    let mut rt = open(|_| {});
    assert_eq!(titles(&rt, Kind::Here), ["Keep", "Pin", "Split", "Copy link"]);
    assert!(titles(&rt, Kind::Command).is_empty(), "no fixed commands");
    let all = all_texts(&rt);
    assert!(all.contains(&"THIS TAB".into()) && all.contains(&"RECENT".into()), "{all:?}");
    let first = rt.state.results()[rt.state.bar.sel].clone();
    let Target::Tab(last) = first.target else { panic!("{first:?}") };
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.b.current().active, Some(last));
    // ⌘1 is the same row, not the first button.
    rt.key(cmd('t'));
    rt.frame(1.0 / 60.0);
    let Target::Tab(last) = rt.state.results()[rt.state.bar.sel].target else { panic!() };
    rt.key(cmd('1'));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.current().active, Some(last));
}

/// The buttons are one line: ↑ and ↓ step on and off it, ← and → walk along it, Return runs one.
#[test]
fn the_keys_reach_every_button() {
    let mut rt = open(|_| {});
    let first = rt.state.bar.sel;
    let on = rt.state.b.current().active.unwrap();
    press(&mut rt, Key::Up);
    assert_eq!(rt.state.bar.sel, 0);
    press(&mut rt, Key::Left);
    assert_eq!(rt.state.bar.sel, 0, "the end holds");
    press(&mut rt, Key::Right);
    assert_eq!(rt.state.bar.sel, 1);
    assert!(rt.state.bar.scope.is_none());
    press(&mut rt, Key::Down);
    assert_eq!(rt.state.bar.sel, first);
    press(&mut rt, Key::Up);
    press(&mut rt, Key::Enter);
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.b.current().tab_kind(on), Some(TabKind::Kept));
    // Open again, it offers the way back, and a click runs a button too.
    rt.key(cmd('t'));
    rt.frame(1.0 / 60.0);
    assert_eq!(titles(&rt, Kind::Here)[0], "Stop keeping");
    let r = rect_of(&rt, "result-0").unwrap();
    click_point(&mut rt, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    assert_eq!(rt.state.b.current().tab_kind(on), Some(TabKind::Regular));
}

/// Typing brings back the ranking as it was, with search first; clearing it, the empty bar.
#[test]
fn typing_hides_this_tab_and_the_old_rows_are_a_word_away() {
    let mut rt = open(|_| {});
    let first = rt.state.bar.sel;
    type_text(&mut rt, "wiki");
    assert_eq!((rt.state.bar.sel, titles(&rt, Kind::Here).len()), (0, 0));
    assert_eq!(rt.state.results()[0].kind, Kind::Search);
    (0..4).for_each(|_| press(&mut rt, Key::Backspace));
    assert_eq!((rt.state.bar.sel, titles(&rt, Kind::Here).len()), (first, 4));
    for (words, a) in [("colour and", Action::Appearance), ("new space", Action::NewSpace), ("config folder", Action::OpenConfig)] {
        let mut rt = open(|_| {});
        type_text(&mut rt, words);
        assert!(rt.state.results().iter().any(|r| r.target == Target::Action(a)), "{words}");
    }
}

/// One tab and nothing recent: nothing is selected, so Return does nothing to the tab and → still
/// opens the search engines.
#[test]
fn with_nothing_recent_no_button_is_picked_for_you() {
    let alone = |s: &mut State| {
        let keep = s.b.current().active.unwrap();
        for t in s.b.current().ordered().filter(|t| *t != keep).collect::<Vec<_>>() {
            s.b.close_tab(t).unwrap();
        }
    };
    let mut rt = open(alone);
    let before = rt.state.b.clone();
    assert_eq!(titles(&rt, Kind::Here).len(), 4);
    assert!(rt.elements().iter().all(|e| !e.key.as_deref().is_some_and(|k| k.starts_with("row-marker"))));
    press(&mut rt, Key::Enter);
    assert!(rt.state.bar.open && rt.state.b == before);
    press(&mut rt, Key::Right);
    assert!(rt.state.bar.scope.is_some());
    press(&mut rt, Key::Escape);
    press(&mut rt, Key::Enter);
    assert!(rt.state.bar.open && rt.state.b == before, "back from there, still nothing");
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Enter);
    assert!(!rt.state.bar.open && rt.state.b != before, "picked, it runs");
}

/// A first run, or a new tab's start screen: no tab to act on, and a line that says what to do.
#[test]
fn with_no_tab_the_bar_says_what_it_can_do() {
    let mut rt = open(|s| s.b = lointain_core::Browser::first_run(&s.config().spaces));
    assert!(rt.state.results().is_empty());
    assert!(all_texts(&rt).contains(&"Type to search the web, your tabs and commands".into()));
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Up);
    type_text(&mut rt, "rust");
    assert!(!rt.state.results().is_empty());
}

/// Where a pick opens beside the tab on screen, or there is no address to copy.
#[test]
fn settings_history_and_a_new_split() {
    for a in [Action::Settings, Action::History] {
        let mut rt = main_runtime(|_| {}, STANDARD);
        rt.update(move |s, tx| s.run(a, tx));
        rt.frame(1.0 / 60.0);
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.frame(1.0 / 60.0);
        assert_eq!(titles(&rt, Kind::Here), ["Keep", "Pin", "Split"], "{a:?}");
    }
    let mut rt = main_runtime(|_| {}, STANDARD);
    rt.update(|s, tx| s.open_bar(BarMode::NewSplit, tx));
    rt.frame(1.0 / 60.0);
    assert!(titles(&rt, Kind::Here).is_empty());
}
