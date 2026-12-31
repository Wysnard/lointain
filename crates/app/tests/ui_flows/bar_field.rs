//! The command bar's field with long text: it wraps and grows to four lines, then scrolls, and
//! its keys are the bar's as ever.

use lointain::bar_modifiers::Held;
use lointain::state::State;
use rune::{Key, Runtime};

use crate::common::{STANDARD, click_point, cmd, has_key, press, rect_of, run_scene, texts_in, type_text};

const ONE_LINE: f32 = 58.0;

fn head(rt: &Runtime<State>) -> f32 {
    rect_of(rt, "input-slot").expect("the field")[3]
}

fn frames(rt: &mut Runtime<State>) {
    for _ in 0..3 {
        rt.frame(1.0 / 60.0);
    }
}

fn hold_option(rt: &mut Runtime<State>, held: bool) {
    rt.update(move |s, tx| {
        s.bar.held = if held { Held::Option } else { Held::Nothing };
        tx.instant();
    });
    frames(rt);
}

fn typed(words: &str) -> Runtime<State> {
    let mut rt = run_scene("bar-empty", STANDARD, |_| {});
    type_text(&mut rt, words);
    frames(&mut rt);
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
    let under = slot[1] + slot[3] - field[1] - field[3];
    assert!(field[3] > slot[3] && (15.0..20.0).contains(&under), "with room under it: {slot:?} {field:?}");
}

#[test]
fn an_address_stays_on_one_line() {
    assert_eq!(head(&typed(&format!("https://ferries.example/{}", "sunday/".repeat(40)))), ONE_LINE);
}

/// A link with words after it is a request: it wraps and the agent's line shows it. Return opens
/// the link as ever.
#[test]
fn a_link_with_words_after_it_is_a_request() {
    let link = "https://ferries.example/sunday/timetable";
    let task = format!("{link} compare the crossings on this page and tell me which one arrives before dinner");
    let mut rt = typed(&task);
    assert!(head(&rt) > ONE_LINE);
    let shown = |rt: &Runtime<State>| texts_in(rt, "bar-ask").iter().any(|t| t.contains("compare the crossings"));
    assert!(shown(&rt), "{:?}", texts_in(&rt, "bar-ask"));
    assert!(!shown(&typed(link)));
    press(&mut rt, Key::Enter);
    frames(&mut rt);
    let url = rt.state.b.active_tab().map(|t| t.url.clone()).unwrap_or_default();
    assert!(url.starts_with(link), "{url}");
}

#[test]
fn the_arrows_move_through_the_results_whatever_line_the_caret_is_on() {
    let mut rt = run_scene("bar-search", STANDARD, |_| {});
    let n = rt.state.results().len();
    assert!(n > 1);
    press(&mut rt, Key::Down);
    assert_eq!(rt.state.bar.sel, 1);
    // The same with the words on three lines.
    let mut rt = run_scene("bar-search", STANDARD, |_| {});
    let words = "ferry ".repeat(30);
    rt.update(move |s, tx| {
        s.bar.query = rune::TextEdit::new(&words);
        s.bar.suggestions = vec!["ferry times".into(), "ferry tickets".into()];
        tx.instant();
    });
    frames(&mut rt);
    let (caret, last) = (rt.state.bar.query.focus, rt.state.results().len() - 1);
    assert!(last > 1 && head(&rt) > ONE_LINE);
    for (key, sel) in [(Key::Down, 1), (Key::Up, 0), (Key::Up, last)] {
        press(&mut rt, key);
        assert_eq!((rt.state.bar.sel, rt.state.bar.query.focus), (sel, caret));
    }
}

/// Pasted lines become one, and undoing goes back to what was there before the paste.
#[test]
fn pasted_lines_are_one_and_undo_takes_them_back() {
    for lines in ["find a ferry\nand a hotel", "find a ferry\r\nand a hotel\r\n", "find a ferry\u{2028}and a hotel"] {
        let mut rt = typed("old words");
        rt.key(cmd('a'));
        rt.paste(lines);
        frames(&mut rt);
        assert_eq!(rt.state.bar.query.text, "find a ferry and a hotel");
        assert_eq!(rt.state.bar.query.focus, rt.state.bar.query.text.len());
        rt.key(cmd('z'));
        frames(&mut rt);
        assert_eq!(rt.state.bar.query.text, "old words");
    }
}

/// A word longer than the line, such as a link in a task, breaks where the line ends.
#[test]
fn a_long_link_in_a_task_stays_in_the_field() {
    let rt = typed(&format!("Summarize https://ferries.example/{}", "sunday-".repeat(20)));
    let (slot, caret) = (rect_of(&rt, "input-slot").unwrap(), rt.ime_area().expect("the caret"));
    assert!(head(&rt) > ONE_LINE && caret[0] <= slot[0] + slot[2], "{slot:?} {caret:?}");
}

/// The room above and below the words is the field's: a click there puts the caret, below the last
/// line at the end, as in any text of several lines.
#[test]
fn a_click_anywhere_in_the_field_puts_the_caret() {
    for (y, at) in [(4.0, 0), (29.0, 0), (54.0, 5)] {
        let mut rt = typed("ferry");
        rt.key(cmd('a'));
        let slot = rect_of(&rt, "input-slot").unwrap();
        click_point(&mut rt, slot[0] + 1.0, slot[1] + y);
        assert_eq!((rt.state.bar.query.anchor, rt.state.bar.query.focus), (at, at), "{y}");
    }
}

/// An address copied with its line's end is still an address when more is typed after it: it opens,
/// and never goes to the search engine.
#[test]
fn an_address_pasted_with_its_line_s_end_still_opens() {
    for end in ["\n", "\r\n", "\u{2029}"] {
        let mut rt = typed("");
        rt.paste(format!("intranet.example{end}"));
        type_text(&mut rt, "/meeting");
        press(&mut rt, Key::Enter);
        assert_eq!(rt.state.b.active_tab().map(|t| t.url.as_str()), Some("https://intranet.example/meeting"), "{end:?}");
        // Dictated or from an input method, before what is there.
        let mut rt = typed("/meeting");
        rt.key(rune::KeyEvent { key: Key::Left, mods: rune::Mods { cmd: true, ..Default::default() } });
        rt.ime(rune::Ime::Commit(format!("intranet.example{end}")));
        press(&mut rt, Key::Enter);
        assert_eq!(rt.state.b.active_tab().map(|t| t.url.as_str()), Some("https://intranet.example/meeting"), "{end:?}");
    }
}

/// Text dropped on the field is one line too, and undoing takes the drop back.
#[test]
fn dropped_lines_are_one() {
    for (dropped, whole) in [("intranet.example\n", "intranet.example/meeting"), ("a ferry\r\nand a hotel", "a ferry and a hotel/meeting")] {
        let mut rt = typed("/meeting");
        let slot = rect_of(&rt, "input-slot").unwrap();
        rt.drop_text(dropped, Some((slot[0] + 1.0, slot[1] + 29.0)));
        frames(&mut rt);
        assert_eq!(rt.state.bar.query.text, whole);
        rt.key(cmd('z'));
        frames(&mut rt);
        assert_eq!(rt.state.bar.query.text, "/meeting");
    }
}

/// The caret stays in the field wherever a line ends, a space typed there too.
#[test]
fn the_caret_stays_in_the_field_as_a_line_fills() {
    let mut rt = typed("");
    for c in "look up the wednesday ferry from marseille to corsica on thursday ".repeat(3).chars() {
        rt.key(rune::KeyEvent { key: Key::Text(c.to_string()), mods: Default::default() });
        rt.frame(1.0 / 60.0);
        let (slot, caret) = (rect_of(&rt, "input-slot").unwrap(), rt.ime_area().unwrap());
        assert!(caret[0] <= slot[0] + slot[2] + 0.5, "{:?}: {caret:?} in {slot:?}", rt.state.bar.query.text);
    }
}

/// The faint rest of a long address stays on the line of what is typed, cut where the field ends.
#[test]
fn a_long_completion_stays_on_its_line() {
    let host = "preview.documentation.development.platform.engineering.internal.example.com";
    let mut rt = run_scene("bar-empty", STANDARD, |s| {
        for i in 0..8 {
            lointain_core::session::visit(&mut s.history, &format!("https://{host}/"), "Preview", 20 + i, 1000);
        }
    });
    type_text(&mut rt, "pre");
    frames(&mut rt);
    let rest = rect_of(&rt, "bar-completion").expect("a completion");
    assert!(head(&rt) == ONE_LINE && rest[3] < 30.0, "{rest:?}");
    press(&mut rt, Key::Right);
    assert_eq!(rt.state.bar.query.text, host);
}

/// With all but the end of such an address typed, neither ⌥ nor another row changes the height.
#[test]
fn a_hidden_completion_keeps_the_height() {
    let label = "production-environment-documentation-management-dashboard-main";
    let mut rt = run_scene("bar-empty", crate::common::COMPACT, |s| {
        for i in 0..8 {
            lointain_core::session::visit(&mut s.history, &format!("https://{label}.example.com/"), "Dashboard", 20 + i, 1000);
        }
    });
    type_text(&mut rt, label);
    frames(&mut rt);
    assert!(has_key(&rt, "bar-completion") && head(&rt) == ONE_LINE);
    hold_option(&mut rt, true);
    assert!(!has_key(&rt, "bar-completion") && head(&rt) == ONE_LINE);
    hold_option(&mut rt, false);
    press(&mut rt, Key::Down);
    frames(&mut rt);
    assert!(!has_key(&rt, "bar-completion") && head(&rt) == ONE_LINE);
}

/// A picture on the clipboard is nothing to paste here: what was selected stays.
#[test]
fn pasting_a_picture_leaves_the_words() {
    let mut rt = typed("do not erase");
    rt.key(cmd('a'));
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    let picture = rune::ClipboardImage::from_rgba(1, 1, &[1, 2, 3, 255]).unwrap();
    board.set_content(rune::ClipboardContent::new("").with_image(picture));
    rt.key(cmd('v'));
    frames(&mut rt);
    assert_eq!(rt.state.bar.query.text, "do not erase");
}

/// Holding ⌥ hides the count and leaves its room: wide words never wrap anew.
#[test]
fn holding_option_keeps_the_height() {
    let mut rt = typed(&"W".repeat(30));
    let before = head(&rt);
    hold_option(&mut rt, true);
    assert!(before > ONE_LINE && head(&rt) == before);
}
