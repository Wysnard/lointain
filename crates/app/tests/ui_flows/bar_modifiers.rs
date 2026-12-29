//! The bar's hints while ⌘, ⇧⌘ or ⌥ is held (`bar_modifiers.rs`): they say what Return does with
//! those keys, and it then does it. What each key does without them: `ask_agent.rs`,
//! `bar_numbers.rs`, `engine_replay/incognito.rs`.

use lointain::bar_modifiers::Held;
use lointain::state::{BarMode, State};
use lointain_core::commands::{Kind, Target};
use rune::{Key, Mods, PhysicalInput, Runtime};

use crate::common::{STANDARD, has_key, rect_of, run_scene, send_key, texts_in, type_text};

const OPTION: Mods = Mods { alt: true, cmd: false, ctrl: false, shift: false, logo: false };
const COMMAND: Mods = Mods { alt: false, cmd: true, ctrl: false, shift: false, logo: false };
const SHIFT_COMMAND: Mods = Mods { alt: false, cmd: true, ctrl: false, shift: true, logo: false };

fn hold(rt: &mut Runtime<State>, mods: Mods) {
    rt.physical_input(PhysicalInput::Modifiers(mods));
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

fn foot(rt: &Runtime<State>) -> Vec<String> {
    texts_in(rt, "bar-foot")
}

fn says(rt: &Runtime<State>, key: &str, words: &str) -> bool {
    texts_in(rt, key).iter().any(|t| t == words)
}

/// A scene's bar, typed into.
fn typed(mode: BarMode, words: &str) -> Runtime<State> {
    let mut rt = run_scene("demo", STANDARD, |s| s.bar_inline = true);
    rt.update(|s, tx| s.open_bar(mode, tx));
    rt.frame(1.0);
    type_text(&mut rt, words);
    rt.frame(1.0);
    rt
}

/// Whether the selection's marker is on this row.
fn marked(rt: &Runtime<State>, key: &str) -> bool {
    let (Some(r), Some(m)) = (rect_of(rt, key), rect_of(rt, "row-marker")) else { return false };
    m[1] >= r[1] && m[1] + m[3] <= r[1] + r[3]
}

#[test]
fn option_moves_the_selection_to_the_agent_and_back() {
    let mut rt = run_scene("ask-bar", STANDARD, |_| {});
    let words = rt.state.bar.query.text.clone();
    let (rest, row, ask) = (foot(&rt), rect_of(&rt, "result-0"), rect_of(&rt, "bar-ask"));
    assert!(marked(&rt, "result-0") && !marked(&rt, "bar-ask"));

    hold(&mut rt, OPTION);
    assert_eq!(foot(&rt), ["⌥↵", "Ask your agent", "esc", "Close"]);
    assert_eq!(texts_in(&rt, "bar-ask"), ["Ask your agent", &words, "⌥↵"], "the line says what it sends");
    assert!(marked(&rt, "bar-ask") && !marked(&rt, "result-0"), "no row answers Return");
    assert_eq!((rect_of(&rt, "result-0"), rect_of(&rt, "bar-ask")), (row, ask), "nothing moves");

    hold(&mut rt, Mods::default());
    assert_eq!(foot(&rt), rest);
    assert!(marked(&rt, "result-0"));

    // The selection is where it was, and what the hint said is what Return does.
    hold(&mut rt, OPTION);
    send_key(&mut rt, Key::Enter, OPTION);
    assert!(!rt.state.bar.open && rt.state.tasks.handed.len() == 1);
}

#[test]
fn option_promises_the_agent_only_where_return_reaches_it() {
    // An empty bar says what is missing.
    let mut rt = run_scene("bar-empty", STANDARD, |_| {});
    hold(&mut rt, OPTION);
    assert_eq!(foot(&rt), ["⌥↵", "Ask your agent", "esc", "Close"]);
    assert!(!has_key(&rt, "row-marker"), "Return runs no row");
    // Anywhere else that hands nothing over, holding it changes nothing.
    let off = |s: &mut State| { let _ = s.set_setting("agents.ask", lointain_core::config_edit::TomlValue::Bool(false)); };
    let same = |_: &mut State| {};
    for (scene, tweak) in [("bar-scope-search-query", same as fn(&mut State)), ("bar-private-search", same), ("ask-bar", off), ("bar-empty", off)] {
        let mut rt = run_scene(scene, STANDARD, tweak);
        let rest = (foot(&rt), texts_in(&rt, "bar"));
        hold(&mut rt, OPTION);
        assert_eq!(rt.state.bar.held, Held::Option, "{scene}");
        assert_eq!((foot(&rt), texts_in(&rt, "bar")), rest, "{scene}");
    }
}

#[test]
fn command_says_what_it_does_to_the_selected_row() {
    // ⌘L: ↵ goes there in this tab, ⌘↵ in a new one, ⇧⌘↵ privately.
    let mut rt = typed(BarMode::Edit, "example.org");
    assert_eq!(rt.state.results()[0].kind, Kind::Open);
    hold(&mut rt, COMMAND);
    assert!(says(&rt, "result-0", "New tab") && says(&rt, "result-0", "⌘↵"), "{:?}", texts_in(&rt, "result-0"));
    assert_eq!(foot(&rt)[..2], ["⌘↵", "New tab"]);
    hold(&mut rt, SHIFT_COMMAND);
    assert!(says(&rt, "result-0", "Private") && says(&rt, "result-0", "⇧⌘↵"));
    assert_eq!(foot(&rt), ["⇧⌘↵", "Private", "esc", "Close"]);
    hold(&mut rt, COMMAND);
    let tabs = rt.state.b.tabs.len();
    send_key(&mut rt, Key::Enter, COMMAND);
    assert_eq!(rt.state.b.tabs.len(), tabs + 1);
}

#[test]
fn an_open_tab_is_switched_to_with_command_too_and_never_said_to_be_a_new_tab() {
    let mut rt = typed(BarMode::NewTab, "rune");
    let i = rt.state.results().iter().position(|it| matches!(it.target, Target::Tab(_))).unwrap();
    rt.update(|s, tx| {
        s.bar.sel = i;
        tx.instant();
    });
    rt.frame(1.0 / 60.0);
    assert!(!says(&rt, "bar-foot", "New tab"), "{:?}", foot(&rt));
    hold(&mut rt, COMMAND);
    assert!(!says(&rt, "bar-foot", "New tab") && says(&rt, &format!("result-{i}"), "⌘↵"));
    let tabs = rt.state.b.tabs.len();
    send_key(&mut rt, Key::Enter, COMMAND);
    assert_eq!(rt.state.b.tabs.len(), tabs, "switched");
}

#[test]
fn what_was_held_is_forgotten_with_the_keys_and_with_the_bar() {
    let mut rt = run_scene("ask-bar", STANDARD, |_| {});
    let rest = foot(&rt);
    hold(&mut rt, OPTION);
    rt.physical_input(PhysicalInput::FocusLost);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert_eq!((rt.state.bar.held, foot(&rt)), (Held::Nothing, rest), "another app took the keys");

    rt.physical_input(PhysicalInput::Modifiers(COMMAND));
    rt.frame(1.0 / 60.0);
    rt.update(|s, tx| {
        s.close_bar(tx);
        s.open_bar(BarMode::NewTab, tx);
    });
    assert_eq!(rt.state.bar.held, Held::Nothing);
}

#[test]
fn other_mixes_of_keys_have_no_hints() {
    let m = |cmd, alt, shift, ctrl| Held::of(Mods { cmd, alt, shift, ctrl, logo: false });
    assert_eq!(m(true, false, false, false), Held::Command);
    assert_eq!(m(true, false, true, false), Held::ShiftCommand);
    assert_eq!(m(false, true, false, false), Held::Option);
    for other in [m(true, true, false, false), m(false, true, true, false), m(false, false, true, false), m(true, false, false, true), m(false, false, false, true)] {
        assert_eq!(other, Held::Nothing);
    }
}
