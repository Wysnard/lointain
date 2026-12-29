//! The card that sends a crash report or feedback (`report.rs`): offered after a crash, read to
//! the last line, sent only on Send, and kept with its words when the sending fails. What a report
//! may say is tested in `crates/core/src/report.rs`, the request itself in `crates/app/src/report.rs`.

use std::sync::Mutex;
use std::time::Duration;

use lointain::state::State;
use lointain_core::commands::Action;
use lointain_core::report::{Kind, Report};
use rune::{Key, Mods, Runtime};

use crate::common::*;

const CRASH: &str = "THE CRASH\nLointain 0.7.0\nlointain + 0x10\n";

/// What was sent, by the first words of its note: the tests run side by side.
static SENT: Mutex<Vec<Report>> = Mutex::new(vec![]);

fn accept(r: &Report) -> Result<(), String> {
    SENT.lock().unwrap_or_else(|e| e.into_inner()).push(r.clone());
    Ok(())
}

fn refuse(_: &Report) -> Result<(), String> {
    Err("Could not send it.".into())
}

fn sent(note: &str) -> Vec<Report> {
    SENT.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|r| r.note == note).cloned().collect()
}

fn app(size: (f32, f32), sender: fn(&Report) -> Result<(), String>) -> Runtime<State> {
    main_runtime(|s| s.reports.sender = sender, size)
}

fn after_crash(sender: fn(&Report) -> Result<(), String>) -> Runtime<State> {
    let mut rt = app(STANDARD, sender);
    rt.update(|s, tx| {
        lointain::report::offer_crash(s, CRASH.into());
        tx.animated();
    });
    frames(&mut rt);
    rt
}

fn frames(rt: &mut Runtime<State>) {
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("no {key}: {:?}", all_texts(rt)));
    click_point(rt, r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    frames(rt);
}

/// Until the sending thread has answered.
fn answered(rt: &mut Runtime<State>) {
    assert!(wait_for(Duration::from_secs(5), || {
        rt.frame(1.0 / 60.0);
        !all_texts(rt).iter().any(|t| t == "Sending\u{2026}")
    }));
    frames(rt);
}

fn says(rt: &Runtime<State>, words: &str) -> bool {
    all_texts(rt).iter().any(|t| t.contains(words))
}

#[test]
fn after_a_crash_a_report_is_offered_read_and_sent() {
    let mut rt = after_crash(accept);
    assert!(says(&rt, "Lointain crashed") && has_key(&rt, "report-note"), "open at once");
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("report-note") && e.focused), "the keys stay where they were");
    click(&mut rt, "report-note");
    type_text(&mut rt, "closed a split");
    click(&mut rt, "report-read");
    let shown = info_of(&rt, "report-text").unwrap().text.unwrap();
    assert_eq!(shown, CRASH.trim_end(), "to the last line");
    assert!(sent("closed a split").is_empty(), "nothing goes before Send");
    click(&mut rt, "report-send");
    answered(&mut rt);
    assert_eq!(sent("closed a split"), [Report { kind: Kind::Crash, note: "closed a split".into(), email: String::new(), text: shown }]);
    assert!(!has_key(&rt, "report-card") && says(&rt, "Sent. Thank you."));
}

#[test]
fn not_now_is_not_never() {
    let mut rt = after_crash(accept);
    click(&mut rt, "report-note");
    type_text(&mut rt, "later then");
    click(&mut rt, "report-cancel");
    assert!(!has_key(&rt, "report-card"));
    rt.update(|s, tx| s.run(Action::Feedback, tx));
    frames(&mut rt);
    type_text(&mut rt, "and an idea");
    click(&mut rt, "report-kind-crash");
    assert!(says(&rt, "Lointain crashed") && says(&rt, "later then"), "the crash is back, with their words");
    click(&mut rt, "report-send");
    answered(&mut rt);
    assert_eq!(sent("later then")[0].text, CRASH.trim_end());
    // The feedback they had begun waits too, and a crash that was sent is not offered again.
    rt.update(|s, tx| s.run(Action::Feedback, tx));
    frames(&mut rt);
    assert!(says(&rt, "and an idea") && !has_key(&rt, "report-kind-crash"));
}

/// With the offer still on screen, the keys reach the crash by way of the command.
#[test]
fn the_command_reaches_a_crash_on_offer() {
    let mut rt = after_crash(accept);
    rt.update(|s, tx| s.run(Action::Feedback, tx));
    frames(&mut rt);
    click(&mut rt, "report-kind-crash");
    assert!(says(&rt, "Lointain crashed") && has_key(&rt, "report-note"));
}

#[test]
fn the_offer_closed_says_where_the_crash_went() {
    let mut rt = after_crash(accept);
    click(&mut rt, "report-cancel");
    assert!(!has_key(&rt, "report-card") && says(&rt, "from Send feedback"));
}

#[test]
fn a_failed_send_keeps_the_words_and_can_be_tried_again() {
    let mut rt = after_crash(refuse);
    click(&mut rt, "report-note");
    type_text(&mut rt, "try twice");
    send_key(&mut rt, Key::Enter, Mods { cmd: true, ..Mods::default() });
    answered(&mut rt);
    assert!(says(&rt, "Could not send it.") && says(&rt, "try twice") && says(&rt, "Try again"));
    // Escape does not throw words away.
    press(&mut rt, Key::Escape);
    frames(&mut rt);
    assert!(says(&rt, "try twice"));
    rt.update(|s, _| s.reports.sender = accept);
    click(&mut rt, "report-send");
    answered(&mut rt);
    assert_eq!(sent("try twice").len(), 1);
}

#[test]
fn feedback_comes_from_the_command_and_from_settings() {
    let mut rt = app(STANDARD, accept);
    rt.update(|s, tx| s.run(Action::Feedback, tx));
    frames(&mut rt);
    click(&mut rt, "report-send");
    assert!(says(&rt, "Write a few words first."), "nothing to send yet");
    click(&mut rt, "report-kind-idea");
    click(&mut rt, "report-note");
    type_text(&mut rt, "tabs in rows");
    click(&mut rt, "report-send");
    answered(&mut rt);
    let r = &sent("tabs in rows")[0];
    assert_eq!(r.kind, Kind::Idea);
    assert!(r.text.starts_with("Lointain ") && !r.text.contains("THE LAST MINUTES"), "{}", r.text);

    rt.update(|s, tx| {
        s.open_settings();
        s.settings.search = rune::TextEdit::new("feedback");
        tx.instant();
    });
    frames(&mut rt);
    click(&mut rt, "settings-feedback");
    assert!(has_key(&rt, "report-note"));
    press(&mut rt, Key::Escape);
    frames(&mut rt);
    assert!(!has_key(&rt, "report-card"), "with nothing written, Escape closes it");
}

/// Longer than the field, their words stay in it.
#[test]
fn a_long_note_stays_clear_of_the_address() {
    let mut rt = after_crash(accept);
    click(&mut rt, "report-note");
    let field = |rt: &Runtime<State>| rt.elements().into_iter().filter(|e| e.key.as_deref() == Some("scroll")).map(|e| e.rect).next_back().unwrap();
    let three = field(&rt)[3];
    type_text(&mut rt, &"it closed by itself ".repeat(30));
    frames(&mut rt);
    let (email, field) = (rect_of(&rt, "report-email").unwrap(), field(&rt));
    assert!((field[3] - 2.0 * three).abs() < 1.0, "six lines are in sight, not three: {field:?}");
    assert!(field[1] + field[3] < email[1], "{field:?} {email:?}");
}

/// A press on the box's empty lines, under the hint, is one on the field.
#[test]
fn a_press_anywhere_in_the_box_starts_typing() {
    let mut rt = after_crash(accept);
    let (note, email) = (rect_of(&rt, "report-note").unwrap(), rect_of(&rt, "report-email").unwrap());
    click_point(&mut rt, note[0] + note[2] - 4.0, email[1] - 24.0);
    frames(&mut rt);
    type_text(&mut rt, "from below");
    assert!(says(&rt, "from below"));
}

/// Once it goes it can't be called back: until it has an answer nothing says "Don't send".
#[test]
fn a_report_on_its_way_cannot_be_called_back() {
    fn slow(r: &Report) -> Result<(), String> {
        std::thread::sleep(Duration::from_millis(400));
        accept(r)
    }
    let mut rt = after_crash(slow);
    click(&mut rt, "report-note");
    type_text(&mut rt, "on its way");
    click(&mut rt, "report-send");
    assert!(says(&rt, "Sending\u{2026}"));
    for key in ["report-cancel", "report-close", "report-send"] {
        click(&mut rt, key);
    }
    press(&mut rt, Key::Escape);
    assert!(has_key(&rt, "report-card"));
    answered(&mut rt);
    assert!(sent("on its way").len() == 1 && says(&rt, "Sent. Thank you."));
}

#[test]
fn a_wrong_address_is_named_before_anything_is_sent() {
    let mut rt = after_crash(accept);
    click(&mut rt, "report-note");
    type_text(&mut rt, "wrong address");
    click(&mut rt, "report-email");
    type_text(&mut rt, "me@");
    click(&mut rt, "report-send");
    assert!(says(&rt, "That email address does not look right.") && !says(&rt, "Try again"));
    assert!(sent("wrong address").is_empty());
    // The keys are on the address, and it is no longer called wrong once it is being put right.
    type_text(&mut rt, "here.fr");
    assert!(says(&rt, "me@here.fr") && !says(&rt, "does not look right"));
}

#[test]
fn a_crash_waits_for_feedback_being_written() {
    let mut rt = app(STANDARD, accept);
    rt.update(|s, tx| s.run(Action::Feedback, tx));
    frames(&mut rt);
    click(&mut rt, "report-note");
    type_text(&mut rt, "half a thought");
    rt.update(|s, tx| {
        lointain::report::offer_crash(s, CRASH.into());
        tx.animated();
    });
    frames(&mut rt);
    assert!(says(&rt, "half a thought"));
    click(&mut rt, "report-cancel");
    assert!(says(&rt, "Lointain crashed"));
}

#[test]
fn a_crashed_tab_offers_a_report_that_names_no_page() {
    let mut rt = main_runtime(
        |s| {
            s.reports.sender = accept;
            scene_state(s, "recovery-crashed");
        },
        STANDARD,
    );
    let key = rt.elements().iter().find_map(|e| e.key.clone().filter(|k| k.starts_with("recovery-report-"))).expect("the button");
    click(&mut rt, &key);
    type_text(&mut rt, "the page went");
    click(&mut rt, "report-cancel");
    click(&mut rt, &key);
    assert!(says(&rt, "the page went"), "closed with words on it, they wait on its tab");
    click(&mut rt, "report-send");
    answered(&mut rt);
    let r = &sent("the page went")[0];
    assert_eq!(r.kind, Kind::Page);
    assert!(!r.text.contains("fieldnotes") && !r.text.contains("Dolomites"), "{}", r.text);
}

#[test]
fn on_the_smallest_window_the_buttons_are_in_reach() {
    let mut rt = app(COMPACT, refuse);
    rt.update(|s, tx| {
        lointain::report::offer_crash(s, CRASH.repeat(20));
        tx.animated();
    });
    frames(&mut rt);
    click(&mut rt, "report-note");
    click(&mut rt, "report-send");
    answered(&mut rt);
    let (card, send) = (rect_of(&rt, "report-card").unwrap(), rect_of(&rt, "report-send").unwrap());
    assert!(card[1] >= 0.0 && card[1] + card[3] <= COMPACT.1 && send[1] + send[3] <= card[1] + card[3], "{card:?} {send:?}");
    // Read to its end: the text scrolls in its own block, and the card stays in the window.
    click(&mut rt, "report-read");
    let block = rect_of(&rt, "report-scroll").unwrap();
    assert!(block[3] >= 100.0, "room for more than a line or two: {block:?}");
    for _ in 0..40 {
        rt.wheel_xy(block[0] + block[2] / 2.0, block[1] + block[3] / 2.0, 0.0, -120.0);
        frames(&mut rt);
    }
    let (card, text) = (rect_of(&rt, "report-card").unwrap(), rect_of(&rt, "report-text").unwrap());
    assert!(text[1] + text[3] <= block[1] + block[3] + 1.0, "the end of {text:?} is in {block:?}");
    assert!(card[1] >= 0.0 && card[1] + card[3] <= COMPACT.1, "{card:?}");
    // What was wrong with a field brings the fields back.
    assert!(!has_key(&rt, "report-email"));
    rt.update(|s, _| s.reports.card.as_mut().unwrap().email = rune::TextEdit::new("me@"));
    click(&mut rt, "report-send");
    assert!(has_key(&rt, "report-email"));
}

/// The card keeps its place and size as the whole text is shown: nothing in it jumps.
#[test]
fn read_it_all_moves_nothing() {
    let mut rt = app(STANDARD, accept);
    rt.update(|s, tx| {
        lointain::report::offer_crash(s, CRASH.repeat(30));
        tx.animated();
    });
    frames(&mut rt);
    let at = |rt: &Runtime<State>| ["report-card", "report-note", "report-send"].map(|k| rect_of(rt, k).unwrap());
    // The crash, then feedback.
    for _ in 0..2 {
        let before = at(&rt);
        click(&mut rt, "report-read");
        for (a, b) in before.into_iter().zip(at(&rt)) {
            assert!((0..4).all(|i| (a[i] - b[i]).abs() < 1.5), "{a:?} became {b:?}");
        }
        rt.update(|s, tx| s.run(Action::Feedback, tx));
        frames(&mut rt);
    }
}

/// A notice stands beside the card, not under it.
#[test]
fn a_notice_stays_clear_of_the_card() {
    let mut rt = after_crash(accept);
    rt.update(|s, tx| {
        s.warn("Something went wrong with a rather long explanation of what it was that did not work at all");
        tx.animated();
    });
    frames(&mut rt);
    let (card, notice) = (rect_of(&rt, "report-card").unwrap(), rect_of(&rt, "notice").unwrap());
    assert!(notice[0] + notice[2] <= card[0], "{notice:?} {card:?}");
}

/// Up and waiting, the card costs nothing.
#[test]
fn a_card_at_rest_asks_for_no_redraw() {
    let mut rt = after_crash(accept);
    frames(&mut rt);
    let before = redraws();
    frames(&mut rt);
    assert_eq!(redraws(), before);
}

/// "Something is broken" includes recent failures and the last minutes; toggling to "An idea"
/// switches to setup only, and toggling back restores them so what is shown is always what is sent.
#[test]
fn bug_feedback_carries_failures_and_toggling_idea_updates_text() {
    let mut rt = app(STANDARD, accept);
    rt.update(|s, tx| {
        s.reports.record_subsystem_failure(false, "startup.session");
        s.run(Action::Feedback, tx);
    });
    frames(&mut rt);
    assert!(says(&rt, "Recent failures") && says(&rt, "The last minutes"));
    click(&mut rt, "report-read");
    let bug_shown = info_of(&rt, "report-text").unwrap().text.unwrap();
    assert!(bug_shown.contains("RECENT FAILURES") && bug_shown.contains("saved session could not be read") && bug_shown.contains("THE LAST MINUTES"), "{bug_shown}");
    click(&mut rt, "report-kind-idea");
    let idea_shown = info_of(&rt, "report-text").unwrap().text.unwrap();
    assert!(!idea_shown.contains("THE LAST MINUTES") && !idea_shown.contains("RECENT FAILURES"), "{idea_shown}");
    click(&mut rt, "report-kind-bug");
    let bug_again = info_of(&rt, "report-text").unwrap().text.unwrap();
    assert_eq!(bug_again, bug_shown);
    click(&mut rt, "report-note");
    type_text(&mut rt, "session was missing");
    click(&mut rt, "report-send");
    answered(&mut rt);
    let r = &sent("session was missing")[0];
    assert_eq!(r.kind, Kind::Bug);
    assert_eq!(r.text, bug_shown);
}

/// Switching between "Something is broken" and "An idea" keeps the card and segmented control in
/// place so the button stays under the pointer.
#[test]
fn toggling_bug_and_idea_moves_nothing() {
    let mut rt = app(STANDARD, accept);
    rt.update(|s, tx| s.run(Action::Feedback, tx));
    frames(&mut rt);
    let at = |rt: &Runtime<State>| ["report-card", "report-kind-idea", "report-send"].map(|k| rect_of(rt, k).unwrap());
    let before = at(&rt);
    click(&mut rt, "report-kind-idea");
    for (a, b) in before.into_iter().zip(at(&rt)) {
        assert!((0..4).all(|i| (a[i] - b[i]).abs() < 1.5), "bug -> idea jumped: {a:?} became {b:?}");
    }
    click(&mut rt, "report-kind-bug");
    for (a, b) in before.into_iter().zip(at(&rt)) {
        assert!((0..4).all(|i| (a[i] - b[i]).abs() < 1.5), "idea -> bug jumped: {a:?} became {b:?}");
    }
}

/// Reopening a feedback card that was put aside rebuilds its diagnostics so new failures appear
/// while the user's written words are preserved.
#[test]
fn reopened_feedback_refreshes_diagnostics_and_keeps_words() {
    let mut rt = app(STANDARD, accept);
    rt.update(|s, tx| s.run(Action::Feedback, tx));
    frames(&mut rt);
    click(&mut rt, "report-note");
    type_text(&mut rt, "started before failure");
    click(&mut rt, "report-cancel");
    rt.update(|s, tx| {
        s.reports.record_subsystem_failure(false, "agent.failed");
        s.run(Action::Feedback, tx);
    });
    frames(&mut rt);
    assert!(says(&rt, "started before failure") && says(&rt, "Recent failures"));
    click(&mut rt, "report-read");
    let shown = info_of(&rt, "report-text").unwrap().text.unwrap();
    assert!(shown.contains("agent task failed"), "{shown}");
}

fn scene_state(s: &mut State, name: &str) {
    lointain::SCENES.iter().find(|(n, _)| *n == name).unwrap().1(s);
}
