//! The command bar's field with long text: it wraps and grows to four lines, then scrolls, and
//! its keys are the bar's as ever.

use lointain::state::State;
use rune::{Key, Runtime};

use crate::common::{STANDARD, press, rect_of, run_scene, send_key, type_text};

const ONE_LINE: f32 = 58.0;

fn head(rt: &Runtime<State>) -> f32 {
    rect_of(rt, "input-slot").expect("the field")[3]
}

fn typed(words: &str) -> Runtime<State> {
    let mut rt = run_scene("bar-empty", STANDARD, |_| {});
    type_text(&mut rt, words);
    for _ in 0..3 {
        rt.frame(1.0 / 60.0);
    }
    rt
}

#[test]
fn it_grows_with_the_words_to_four_lines_then_scrolls() {
    assert_eq!(head(&typed("morrowmere ferry")), ONE_LINE);
    let two = head(&typed(&"ferry ".repeat(16)));
    let most = head(&typed(&"ferry ".repeat(60)));
    assert!(two > ONE_LINE && two < most, "{two} {most}");
    assert_eq!(head(&typed(&"ferry ".repeat(150))), most);
    // The caret is at the end: the last line is the one in view.
    let rt = typed(&"ferry ".repeat(150));
    let (slot, field) = (rect_of(&rt, "input-slot").unwrap(), rect_of(&rt, "bar-input").unwrap());
    assert!(field[3] > slot[3] && (field[1] + field[3]) < slot[1] + slot[3], "{slot:?} {field:?}");
}

#[test]
fn an_address_stays_on_one_line() {
    assert_eq!(head(&typed(&format!("https://ferries.example/{}", "sunday/".repeat(40)))), ONE_LINE);
}

#[test]
fn the_arrows_move_through_the_results_whatever_line_the_caret_is_on() {
    let mut rt = run_scene("bar-search", STANDARD, |_| {});
    let n = rt.state.results().len();
    assert!(n > 1);
    press(&mut rt, Key::Down);
    assert_eq!(rt.state.bar.sel, 1);
    let mut rt = typed(&"ferry ".repeat(40));
    let caret = rt.state.bar.query.focus;
    press(&mut rt, Key::Up);
    press(&mut rt, Key::Down);
    assert_eq!(rt.state.bar.query.focus, caret);
}

#[test]
fn pasted_lines_are_one() {
    let mut rt = run_scene("bar-empty", STANDARD, |_| {});
    send_key(&mut rt, Key::Text("find a ferry\nand a hotel".into()), Default::default());
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.bar.query.text, "find a ferry and a hotel");
}
