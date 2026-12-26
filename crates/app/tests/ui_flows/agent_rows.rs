//! An agent's row in the sidebar (`agent_rows.rs`, `view/agent_row.rs`): the step and the clock,
//! a question and its buttons, what a handed-back run found, the keys, and the quiet cue for a
//! question out of sight. The endings through the real CLI are in `whole_app/cli_ipc.rs`; the
//! words and the question's rules in `lointain_core::agent_row`.

use std::sync::mpsc;

use lointain::sidebar_keys::Row;
use lointain::state::State;
use lointain_core::cli::IpcResponse;
use lointain_core::{FolderId, Section};
use rune::{Key, Runtime};

use crate::common::{STANDARD, all_texts, click_point, has_key, info_of, press, rect_of, rects_overlap, redraws, run_scene, texts_in};

fn folder(s: &State) -> FolderId {
    s.b.spaces.iter().flat_map(|sp| &sp.folders).find(|f| f.name == "Hut availability").expect("the agent's folder").id
}

fn frames(rt: &mut Runtime<State>, n: usize, dt: f64) {
    for _ in 0..n {
        rt.frame(dt);
    }
}

/// The running demo with a question waiting, and the waiting command's end of it.
fn asking(tweak: impl FnOnce(&mut State)) -> (Runtime<State>, FolderId, mpsc::Receiver<IpcResponse>) {
    let (reply, rx) = mpsc::channel();
    let rt = run_scene("folders-agent", STANDARD, |s| {
        let fid = folder(s);
        lointain::agent_rows::ask(s, fid, "Fill in the dates?", Some("Allow on this site"), None, 3600, 0.0, reply, Default::default());
        tweak(s);
    });
    let fid = folder(&rt.state);
    (rt, fid, rx)
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("no element {key}"));
    click_point(rt, r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    frames(rt, 3, 1.0 / 60.0);
}

fn answer_of(rx: &mpsc::Receiver<IpcResponse>) -> Option<String> {
    rx.try_recv().ok().map(|r| r.data.and_then(|d| d["answer"].as_str().map(str::to_string)).or(r.error).unwrap_or_default())
}

#[test]
fn a_running_row_says_what_its_tabs_are_doing_until_the_agent_says_its_own() {
    let mut rt = run_scene("folders-agent", STANDARD, |_| {});
    let fid = folder(&rt.state);
    let (say, clock) = (format!("folder-say-{}", fid.0), format!("folder-clock-{}", fid.0));
    assert_eq!(texts_in(&rt, &say), ["Your agent has 3 tabs open"]);
    assert_eq!(texts_in(&rt, &clock), ["2 min"]);
    let mark = info_of(&rt, &format!("folder-agent-{}", fid.0)).unwrap();
    assert_eq!(mark.label.as_deref(), Some("Agent working: claude, 2 min"));

    // Its words are cleaned, capped and quoted as its own.
    rt.update(|s, tx| {
        lointain::agent_rows::say(s, fid, "comparing\nprices \u{202e}");
        tx.animated();
    });
    frames(&mut rt, 70, 1.0 / 60.0);
    assert_eq!(texts_in(&rt, &say), ["Your agent: “comparing prices”"]);
    rt.update(|s, tx| {
        lointain::agent_rows::say(s, fid, "");
        tx.animated();
    });
    frames(&mut rt, 70, 1.0 / 60.0);
    assert_eq!(texts_in(&rt, &say), ["Your agent has 3 tabs open"]);
}

#[test]
fn the_clock_redraws_once_a_second_while_in_view_and_not_at_all_out_of_view() {
    // Its first minute: later it says whole minutes.
    let mut rt = run_scene("folders-agent", STANDARD, |s| {
        let fid = folder(s);
        s.runs.log_mut(fid).unwrap().started_ms = 0;
    });
    frames(&mut rt, 60, 1.0 / 60.0);
    let fid = folder(&rt.state);
    let before = redraws();
    let was = texts_in(&rt, &format!("folder-clock-{}", fid.0));
    frames(&mut rt, 600, 1.0 / 120.0);
    let drawn = redraws() - before;
    assert_ne!(texts_in(&rt, &format!("folder-clock-{}", fid.0)), was, "the clock moves");
    assert!((4..=7).contains(&drawn), "five seconds of a clock asked for {drawn} redraws");

    // The sidebar hidden: nothing with a clock is on screen.
    rt.state.sidebar = false;
    rt.state.sidebar_shown = 0.0;
    frames(&mut rt, 240, 1.0 / 120.0);
    let before = redraws();
    frames(&mut rt, 600, 1.0 / 120.0);
    assert_eq!(redraws() - before, 0, "a hidden clock redrew the window");
}

#[test]
fn a_question_is_answered_by_its_buttons_and_not_by_a_press_that_was_already_coming() {
    let (mut rt, fid, rx) = asking(|_| {});
    let (yes, no) = (format!("folder-yes-{}", fid.0), format!("folder-no-{}", fid.0));
    assert_eq!(texts_in(&rt, &format!("folder-question-{}", fid.0)), ["Your agent asks: “Fill in the dates?”"]);
    assert_eq!(texts_in(&rt, &yes), ["Allow on this site"]);
    assert_eq!(texts_in(&rt, &no), ["No"]);
    assert_eq!(info_of(&rt, &yes).unwrap().label.as_deref(), Some("Answer Your agent asks: “Fill in the dates?”: Allow on this site"));

    assert_eq!(texts_in(&rt, &format!("folder-note-{}", fid.0)), ["Your answer goes to your agent only."]);

    // The buttons have only just appeared under the pointer.
    click(&mut rt, &yes);
    assert_eq!(answer_of(&rx), None, "a press in the first moment is not an answer");
    frames(&mut rt, 100, 1.0 / 60.0);
    click(&mut rt, &yes);
    assert_eq!(answer_of(&rx).as_deref(), Some("yes"));
    assert!(!has_key(&rt, &yes) && !has_key(&rt, &no), "the question left the row");
    // The row says the press landed, for a moment, then goes back to the run.
    let say = format!("folder-say-{}", fid.0);
    assert_eq!(texts_in(&rt, &say), ["Answered: “Allow on this site”"]);
    frames(&mut rt, 300, 1.0 / 60.0);
    assert_eq!(texts_in(&rt, &say), ["Your agent has 3 tabs open"]);
}

#[test]
fn the_sidebar_keys_reach_the_answers() {
    let (mut rt, fid, rx) = asking(|_| {});
    frames(&mut rt, 120, 1.0 / 60.0);
    lointain::sidebar_keys::toggle(&mut rt.state, &mut rune::Tx::default());
    frames(&mut rt, 4, 1.0 / 60.0);
    assert_eq!(rt.state.sidebar_keys.row(), Some(Row::Folder(fid)), "a waiting question comes first, its folder");
    // At the list's foot, it comes into view with both its answers, which then have their moment.
    frames(&mut rt, 120, 1.0 / 60.0);
    press(&mut rt, Key::Down);
    frames(&mut rt, 4, 1.0 / 60.0);
    press(&mut rt, Key::Right);
    frames(&mut rt, 4, 1.0 / 60.0);
    assert_eq!(rt.state.sidebar_keys.row(), Some(Row::Answer(fid, 1, false)));
    // Stacked as they are, up and down step between them too.
    press(&mut rt, Key::Up);
    frames(&mut rt, 4, 1.0 / 60.0);
    assert_eq!(rt.state.sidebar_keys.row(), Some(Row::Answer(fid, 1, true)));
    press(&mut rt, Key::Down);
    frames(&mut rt, 4, 1.0 / 60.0);
    assert_eq!(rt.state.sidebar_keys.row(), Some(Row::Answer(fid, 1, false)));
    // Letters that act on rows do nothing to a question.
    for c in ["k", "l"] {
        press(&mut rt, Key::Text(c.into()));
        frames(&mut rt, 4, 1.0 / 60.0);
    }
    assert_eq!(answer_of(&rx), None);
    assert!(rt.state.b.current().folder(fid).is_some_and(|f| f.agent_running()));
    press(&mut rt, Key::Enter);
    frames(&mut rt, 4, 1.0 / 60.0);
    assert_eq!(answer_of(&rx).as_deref(), Some("no"));
    assert_eq!(rt.state.sidebar_keys.row(), Some(Row::Folder(fid)), "the keys stay on the folder");
}

#[test]
fn a_handed_back_row_keeps_its_two_buttons_and_shows_their_keys_only_when_they_act() {
    let elsewhere = |s: &mut State| {
        let fid = folder(s);
        let out = s.b.current().tabs[0];
        let _ = s.b.select_tab(out);
        assert!(!s.b.current().folder(fid).unwrap().tabs.contains(&out));
    };
    let mut rt = run_scene("agent-handed-back", STANDARD, elsewhere);
    let fid = folder(&rt.state);
    let (keep, let_go) = (format!("folder-keep-{}", fid.0), format!("folder-let-go-{}", fid.0));
    // What it found is said in the bar, never in the folder.
    assert!(!all_texts(&rt).iter().any(|t| t.contains("2 of 3 huts")), "{:?}", all_texts(&rt));
    // The tab on screen is elsewhere: ⌃D and ⌃W would act on another folder.
    assert_eq!((texts_in(&rt, &keep), texts_in(&rt, &let_go)), (vec!["Keep".to_string()], vec!["Let go".to_string()]));
    let inside = rt.state.b.current().folder(fid).unwrap().tabs[0];
    click(&mut rt, &format!("tab-{}", inside.0));
    assert_eq!(texts_in(&rt, &keep), ["Keep", "⌃D"]);
    assert_eq!(texts_in(&rt, &let_go), ["Let go", "⌃W"]);
    assert_eq!(info_of(&rt, &keep).unwrap().label.as_deref(), Some("Keep “Hut availability”"));

    click(&mut rt, &keep);
    assert_eq!(rt.state.b.current().folder(fid).map(|f| f.section), Some(Section::Kept));
    assert!(!has_key(&rt, &keep), "answered: the buttons are gone");

    let mut rt = run_scene("agent-handed-back", STANDARD, elsewhere);
    click(&mut rt, &let_go);
    assert!(rt.state.b.current().folder(fid).is_none());
}

#[test]
fn a_question_out_of_sight_gets_one_quiet_notice_and_a_dot_on_its_space() {
    let (mut rt, _, _rx) = asking(|s| {
        let other = s.b.spaces.iter().find(|x| x.id != s.b.active_space && !x.private).unwrap().id;
        s.switch_space(other);
    });
    frames(&mut rt, 40, 1.0 / 60.0);
    let said = "Your agent has a question in “Hut availability” (Dolomites)";
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some(said));
    let dolomites = rt.state.b.spaces.iter().find(|s| s.name == "Dolomites").unwrap().id;
    assert!(has_key(&rt, &format!("space-asks-{}", dolomites.0)));
    assert_eq!(info_of(&rt, &format!("space-{}", dolomites.0)).unwrap().label.as_deref(), Some("Space Dolomites, an agent has a question"));
    // It stays while the run waits, and its Show goes there, keys on the first answer.
    frames(&mut rt, 600, 1.0 / 30.0);
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some(said));
    click(&mut rt, "toast-action");
    frames(&mut rt, 20, 1.0 / 30.0);
    assert_eq!(rt.state.b.active_space, dolomites);
    assert_eq!(rt.state.sidebar_keys.row(), Some(Row::Folder(folder(&rt.state))));
    assert!(rt.state.visible_toast().is_none());

    // On screen, there is nothing to announce.
    let (mut rt, _, _rx) = asking(|_| {});
    frames(&mut rt, 40, 1.0 / 60.0);
    assert!(rt.state.visible_toast().is_none());
    assert!(!all_texts(&rt).iter().any(|t| t.contains("has a question")));
}

#[test]
fn a_question_put_out_of_sight_after_it_was_seen_gets_its_notice_too() {
    let (mut rt, _, _rx) = asking(|_| {});
    frames(&mut rt, 40, 1.0 / 60.0);
    assert!(rt.state.visible_toast().is_none(), "seen on its row");
    let hide = |rt: &mut Runtime<State>| {
        rt.state.sidebar = false;
        rt.state.sidebar_shown = 0.0;
        frames(rt, 40, 1.0 / 60.0);
    };
    hide(&mut rt);
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Your agent has a question in “Hut availability”"));
    // Put away by the person, it is not said again.
    rt.state.dismiss_toast();
    frames(&mut rt, 120, 1.0 / 60.0);
    assert!(rt.state.visible_toast().is_none());
}

// The column only: the test runtime measures no real glyphs, so that a label wraps is seen in the
// `agent-asks-long` scene's picture.
#[test]
fn the_longest_answers_stay_whole_inside_the_sidebar_one_under_the_other() {
    let rt = run_scene("agent-asks-long", STANDARD, |_| {});
    let fid = folder(&rt.state);
    let row = rect_of(&rt, &format!("folder-run-{}", fid.0)).unwrap();
    let [yes, no] = ["yes", "no"].map(|w| rect_of(&rt, &format!("folder-{w}-{}", fid.0)).unwrap());
    for button in [yes, no] {
        assert!(button[0] >= row[0] && button[0] + button[2] <= row[0] + row[2], "{button:?} leaves {row:?}");
    }
    assert!(no[1] >= yes[1] + yes[3], "stacked");
    assert_eq!(yes[2], no[2], "and alike");
}

/// The wait counts from when the person can see the buttons, not from when the agent asked: a
/// question that waited out of sight is not answered by the presses that bring it up.
#[test]
fn a_question_that_waited_out_of_sight_is_not_answered_by_the_keys_that_bring_it_up() {
    let (mut rt, fid, rx) = asking(|s| {
        s.sidebar = false;
        s.sidebar_shown = 0.0;
    });
    frames(&mut rt, 600, 1.0 / 30.0);
    lointain::sidebar_keys::toggle(&mut rt.state, &mut rune::Tx::default());
    frames(&mut rt, 6, 1.0 / 60.0);
    for k in [Key::Down, Key::Enter] {
        press(&mut rt, k);
        frames(&mut rt, 4, 1.0 / 60.0);
    }
    assert_eq!(rt.state.sidebar_keys.row(), Some(Row::Answer(fid, 1, true)));
    assert_eq!(answer_of(&rx), None, "the buttons have just appeared");
    frames(&mut rt, 120, 1.0 / 60.0);
    press(&mut rt, Key::Enter);
    frames(&mut rt, 4, 1.0 / 60.0);
    assert_eq!(answer_of(&rx).as_deref(), Some("yes"));
}

// ---- A press meant for an answer never acts on the folder ---------------------------------------

/// The sidebar's keys on the first or second answer of the question on `fid`.
fn keys_on_answer(rt: &mut Runtime<State>, first: bool) {
    frames(rt, 120, 1.0 / 60.0);
    lointain::sidebar_keys::toggle(&mut rt.state, &mut rune::Tx::default());
    frames(rt, 4, 1.0 / 60.0);
    for _ in 0..if first { 1 } else { 2 } {
        press(rt, Key::Down);
        frames(rt, 4, 1.0 / 60.0);
    }
}

/// What a press could have done to the folder: gone, kept, collapsed.
fn left_alone(rt: &Runtime<State>, fid: FolderId, ctx: &str) {
    let f = rt.state.b.current().folder(fid).unwrap_or_else(|| panic!("{ctx}: the folder was let go"));
    assert_eq!((f.section, f.open), (Section::Regular, true), "{ctx}");
}

/// The run ends with the keys on an answer: they land on the folder's row, never on the Keep or
/// Let go that took the answer's place, and the key already on its way does nothing, whether it
/// comes before the next frame, just after it, or with the keys walked on to a button at once.
#[test]
fn a_key_meant_for_an_answer_never_acts_on_the_folder_its_run_handed_back() {
    for first in [true, false] {
        for key in [Key::Enter, Key::Text(" ".into()), Key::Text("k".into()), Key::Text("l".into())] {
            for wait in [0, 1, 4, 60] {
                let ctx = format!("first={first} {key:?} after {wait} frames");
                let (mut rt, fid, rx) = asking(|_| {});
                keys_on_answer(&mut rt, first);
                rt.state.end_run(fid);
                frames(&mut rt, wait, 1.0 / 60.0);
                press(&mut rt, key.clone());
                frames(&mut rt, 4, 1.0 / 60.0);
                left_alone(&rt, fid, &ctx);
                assert_eq!(rt.state.sidebar_keys.row(), Some(Row::Folder(fid)), "{ctx}");
                assert_eq!(answer_of(&rx).as_deref(), Some("the run ended before anyone answered"), "{ctx}");
            }
        }
    }
    // Once the folder has been under the keys a moment, its letters are its own again.
    let (mut rt, fid, _rx) = asking(|_| {});
    keys_on_answer(&mut rt, false);
    rt.state.end_run(fid);
    frames(&mut rt, 100, 1.0 / 60.0);
    press(&mut rt, Key::Text("l".into()));
    assert!(rt.state.b.current().folder(fid).is_none(), "L lets the handed-back folder go");
    // Walked on to Let go at once, Return still waits for the buttons; then all of it works.
    let (mut rt, fid, _rx) = asking(|_| {});
    keys_on_answer(&mut rt, false);
    rt.state.end_run(fid);
    frames(&mut rt, 4, 1.0 / 60.0);
    for k in [Key::Down, Key::Down, Key::Enter] {
        press(&mut rt, k);
    }
    left_alone(&rt, fid, "Return on Let go as it appears");
    frames(&mut rt, 100, 1.0 / 60.0);
    press(&mut rt, Key::Enter);
    assert!(rt.state.b.current().folder(fid).is_none(), "Let go works once it has been there a moment");
}

/// A question withdrawn and another asked in its place: the keys were on an answer to the first,
/// so they leave the buttons, and no press meant for the one answers the other.
#[test]
fn the_keys_on_one_question_do_not_answer_the_next() {
    for wait in [0, 1, 200] {
        let gone = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let theirs = gone.clone();
        let (reply, _first) = mpsc::channel();
        let mut rt = run_scene("folders-agent", STANDARD, move |s| {
            let fid = folder(s);
            lointain::agent_rows::ask(s, fid, "Fill in the dates?", None, None, 3600, 0.0, reply, theirs);
        });
        let fid = folder(&rt.state);
        keys_on_answer(&mut rt, true);
        gone.store(true, std::sync::atomic::Ordering::Release);
        let (reply, rx) = mpsc::channel();
        rt.update(move |s, tx| lointain::agent_rows::ask(s, fid, "Send the form?", None, None, 3600, tx.clock(), reply, Default::default()));
        frames(&mut rt, wait, 1.0 / 60.0);
        press(&mut rt, Key::Enter);
        frames(&mut rt, 4, 1.0 / 60.0);
        assert_eq!(answer_of(&rx), None, "after {wait} frames");
        assert_eq!(rt.state.sidebar_keys.row(), Some(Row::Folder(fid)), "after {wait} frames");
    }
}

/// A click aimed at an answer can land where Keep or Let go has just appeared. The two take a
/// press only once they have stood there as long as an answer must, and only after a question:
/// a run that hands back with none open has them ready at once.
#[test]
fn a_click_meant_for_an_answer_never_lands_on_keep_or_let_go() {
    let (mut rt, fid, _rx) = asking(|_| {});
    // At the end of a list that scrolls: what is above the end comes down when the question goes.
    rt.set_viewport((STANDARD.0, 560.0), 1.0);
    frames(&mut rt, 4, 1.0 / 60.0);
    let last = rt.state.b.current().folder(fid).unwrap().tabs.last().unwrap().0;
    rt.update(move |_, tx| tx.scroll_into_view(format!("tab-{last}")));
    frames(&mut rt, 120, 1.0 / 60.0);
    let answers = ["yes", "no"].map(|w| rect_of(&rt, &format!("folder-{w}-{}", fid.0)).unwrap());
    rt.update(|s, _| s.end_run(fid));
    frames(&mut rt, 4, 1.0 / 60.0);
    let buttons = ["keep", "let-go"].map(|w| rect_of(&rt, &format!("folder-{w}-{}", fid.0)).unwrap());
    for b in buttons {
        assert!(answers.iter().any(|a| rects_overlap(*a, b)), "a real overlap: {answers:?} and {b:?}");
    }
    for w in ["keep", "let-go"] {
        click(&mut rt, &format!("folder-{w}-{}", fid.0));
        left_alone(&rt, fid, w);
    }
    frames(&mut rt, 100, 1.0 / 60.0);
    click(&mut rt, &format!("folder-let-go-{}", fid.0));
    assert!(rt.state.b.current().folder(fid).is_none(), "and then it works");

    let mut rt = run_scene("folders-agent", STANDARD, |_| {});
    rt.update(|s, _| s.end_run(fid));
    frames(&mut rt, 2, 1.0 / 60.0);
    click(&mut rt, &format!("folder-let-go-{}", fid.0));
    assert!(rt.state.b.current().folder(fid).is_none(), "no question, no wait");
}
