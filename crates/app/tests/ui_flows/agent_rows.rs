//! A run from outside Lointain on its pill (`agent_pill.rs`, `agent_rows.rs`): the step and the
//! clock, a question and its answers, what a handed-back run found, the keys, and the quiet cue
//! for a question in another Space. Its folder wears a mark only. The endings through the real CLI are in `whole_app/cli_ipc.rs`; the
//! words and the question's rules in `lointain_core::agent_row`.

use std::sync::mpsc;

use lointain::state::State;
use lointain_core::cli::IpcResponse;
use lointain_core::{FolderId, Section};
use rune::{Key, Runtime};

use crate::common::{STANDARD, all_texts, click_point, has_key, info_of, press, rect_of, redraws, run_scene, texts_in};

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
    let (say, clock) = ("agent-line", format!("folder-clock-{}", fid.0));
    assert_eq!(texts_in(&rt, say), ["Has 3 tabs open"]);
    assert_eq!(texts_in(&rt, &clock), ["2 min"]);
    let mark = info_of(&rt, &format!("folder-agent-{}", fid.0)).unwrap();
    assert_eq!(mark.label.as_deref(), Some("Agent working: claude, 2 min"));

    // Its words are cleaned, capped and quoted as its own.
    rt.update(|s, tx| {
        lointain::agent_rows::say(s, fid, "comparing\nprices \u{202e}");
        tx.animated();
    });
    frames(&mut rt, 70, 1.0 / 60.0);
    assert_eq!(texts_in(&rt, say), ["“Comparing prices”"]);
    rt.update(|s, tx| {
        lointain::agent_rows::say(s, fid, "");
        tx.animated();
    });
    frames(&mut rt, 70, 1.0 / 60.0);
    assert_eq!(texts_in(&rt, say), ["Has 3 tabs open"]);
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

    // In another Space nothing with a clock is on screen.
    let other = rt.state.b.spaces.iter().find(|x| x.id != rt.state.b.active_space && !x.private).unwrap().id;
    rt.update(move |s, _| s.switch_space(other));
    frames(&mut rt, 240, 1.0 / 120.0);
    let before = redraws();
    frames(&mut rt, 600, 1.0 / 120.0);
    assert_eq!(redraws() - before, 0, "a hidden clock redrew the window");
}

#[test]
fn a_question_is_answered_by_its_buttons_and_not_by_a_press_that_was_already_coming() {
    let (mut rt, _, rx) = asking(|_| {});
    assert_eq!(texts_in(&rt, "agent-question"), ["“Fill in the dates?”"]);
    assert_eq!(texts_in(&rt, "agent-yes"), ["Allow on this site"]);
    assert_eq!(texts_in(&rt, "agent-no"), ["No"]);
    assert!(all_texts(&rt).iter().any(|t| t == "Your answer goes to your agent only."));

    // The buttons have only just appeared under the pointer.
    click(&mut rt, "agent-yes");
    assert_eq!(answer_of(&rx), None, "a press in the first moment is not an answer");
    frames(&mut rt, 100, 1.0 / 60.0);
    click(&mut rt, "agent-yes");
    assert_eq!(answer_of(&rx).as_deref(), Some("yes"));
    assert!(!has_key(&rt, "agent-yes") && !has_key(&rt, "agent-no"), "the question left the pill");
    // The pill says the press landed, for a moment, then goes back to the run.
    assert_eq!(texts_in(&rt, "agent-line"), ["Answered: “Allow on this site”"]);
    frames(&mut rt, 300, 1.0 / 60.0);
    assert_eq!(texts_in(&rt, "agent-line"), ["Has 3 tabs open"]);
}

/// Whatever a run does, its folder wears a mark and no more: no words, no button.
#[test]
fn nothing_is_said_or_asked_in_the_folder() {
    for scene in ["folders-agent", "agent-said", "agent-asks", "agent-handed-back", "ask-answered", "ask-failed", "ask-stopped"] {
        let mut rt = run_scene(scene, STANDARD, |s| {
            let sp = s.b.active_space;
            for f in s.b.current().agent_folders().map(|f| f.id).collect::<Vec<_>>() {
                let _ = s.b.set_folder_open(sp, f, true);
            }
        });
        frames(&mut rt, 10, 1.0 / 60.0);
        let f = rt.state.b.current().agent_folders().next().unwrap_or_else(|| panic!("{scene}: an agent's folder"));
        let (fid, tabs) = (f.id, f.tabs.len());
        let block = rect_of(&rt, &format!("folder-block-{}", fid.0)).unwrap();
        // A row each for the name and the tabs; an empty folder has the place to drop one.
        let rows = 36.0 * (1 + tabs) as f32;
        assert!(block[3] <= rows + 0.5, "{scene}: {} pt for {tabs} tabs", block[3]);
    }
}

/// The card, opened with its key, has the answers under the arrows. Letters mean nothing to a run
/// from outside: there is no field for them.
#[test]
fn the_keys_reach_the_answers_on_the_card() {
    let (mut rt, fid, rx) = asking(|_| {});
    keys_on_answer(&mut rt, false);
    assert_eq!(rt.state.bar.sel, 1);
    for c in ["k", "l"] {
        press(&mut rt, Key::Text(c.into()));
        frames(&mut rt, 4, 1.0 / 60.0);
    }
    assert_eq!((answer_of(&rx), rt.state.bar.query.text.as_str()), (None, ""));
    assert!(rt.state.b.current().folder(fid).is_some_and(|f| f.agent_running()));
    for k in [Key::Down, Key::Down, Key::Enter] {
        press(&mut rt, k);
        frames(&mut rt, 4, 1.0 / 60.0);
    }
    assert_eq!(answer_of(&rx).as_deref(), Some("no"));
    assert!(!rt.state.bar.open, "and the card is done");
}

/// A run handed back says what it found on the pill, whole. Closing it lets the folder go, with
/// Undo; the folder's own menu keeps it, or shows the answer again.
#[test]
fn a_handed_back_run_is_read_and_closed_on_its_pill() {
    let elsewhere = |s: &mut State| {
        let out = s.b.current().tabs[0];
        let _ = s.b.select_tab(out);
    };
    let mut rt = run_scene("agent-handed-back", STANDARD, elsewhere);
    let fid = folder(&rt.state);
    assert_eq!(texts_in(&rt, "agent-answer"), ["2 of 3 huts have beds on 15 July. Averau is full."]);
    assert!(!has_key(&rt, "agent-follow-up"), "a run from outside takes no more words");
    frames(&mut rt, 100, 1.0 / 60.0);
    click(&mut rt, "agent-put-away");
    assert!(rt.state.b.current().folder(fid).is_none() && !has_key(&rt, "agent-pill"));
    click(&mut rt, "toast-action");
    frames(&mut rt, 4, 1.0 / 60.0);
    assert!(rt.state.b.current().folders.iter().any(|f| f.name == "Hut availability"), "Undo brings the folder back");

    let mut rt = run_scene("agent-handed-back", STANDARD, elsewhere);
    rt.update(move |s, _| s.convert_folder(fid, Section::Kept));
    frames(&mut rt, 4, 1.0 / 60.0);
    assert!(!has_key(&rt, "agent-pill"), "kept, it is the person's: nothing is left to say");

    // With no sentence, the pill still says that it is over.
    let mut rt = run_scene("folders-agent", STANDARD, |_| {});
    rt.update(move |s, _| s.end_run(fid));
    frames(&mut rt, 4, 1.0 / 60.0);
    assert_eq!(texts_in(&rt, "agent-answer"), ["It is done, and left 3 tabs"]);
    assert!(!has_key(&rt, "agent-copy"), "nothing of the agent's to copy");
}

/// Two questions in one Space: the second comes up in the place of the first, and its buttons
/// answer it once it has been there a moment.
#[test]
fn a_second_agents_question_is_answered_with_the_mouse_too() {
    let mut second = FolderId(0);
    let (mut rt, first, rx) = asking(|s| second = another_run(s, "Ferries"));
    let (reply, rx2) = mpsc::channel();
    rt.update(move |s, tx| lointain::agent_rows::ask(s, second, "Book it?", None, None, 3600, tx.clock(), reply, Default::default()));
    frames(&mut rt, 120, 1.0 / 60.0);
    assert_eq!(rt.state.pills.of(rt.state.b.active_space), Some(first));
    click(&mut rt, "agent-yes");
    assert_eq!(answer_of(&rx).as_deref(), Some("yes"));
    frames(&mut rt, 4, 1.0 / 60.0);
    assert_eq!(texts_in(&rt, "agent-question"), ["“Book it?”"]);
    click(&mut rt, "agent-yes");
    assert_eq!(answer_of(&rx2), None, "a press meant for the first is not an answer to the second");
    frames(&mut rt, 120, 1.0 / 60.0);
    click(&mut rt, "agent-no");
    assert_eq!(answer_of(&rx2).as_deref(), Some("no"));
}

/// With two at work, the pill says there is another and a press shows it, on the page or on its
/// line; Stop on the card ends the one shown, and leaves its pages.
#[test]
fn every_agent_at_work_can_be_followed_and_stopped() {
    let mut second = FolderId(0);
    let mut rt = run_scene("folders-agent", STANDARD, |s| second = another_run(s, "Ferries"));
    let first = folder(&rt.state);
    rt.update(move |s, tx| {
        lointain::agent_rows::say(s, second, "booking the ferry");
        tx.animated();
    });
    frames(&mut rt, 30, 1.0 / 60.0);
    assert_eq!((texts_in(&rt, "agent-line"), texts_in(&rt, "agent-more")), (vec!["Has 3 tabs open".to_string()], vec!["1 more".to_string()]));
    click(&mut rt, "agent-more");
    frames(&mut rt, 60, 1.0 / 60.0);
    assert_eq!(texts_in(&rt, "agent-line"), ["“Booking the ferry”"], "and it stays");
    click(&mut rt, "agent-put-away");
    frames(&mut rt, 10, 1.0 / 60.0);
    assert!(has_key(&rt, "agent-minimized"));
    click(&mut rt, "agent-more");
    frames(&mut rt, 10, 1.0 / 60.0);
    assert!(has_key(&rt, "agent-minimized") && texts_in(&rt, "agent-line") == ["Has 3 tabs open"], "in its place, not over the page");

    rt.update(|s, tx| lointain::agent_pill::open(s, tx));
    frames(&mut rt, 10, 1.0 / 60.0);
    click(&mut rt, "agent-stop");
    frames(&mut rt, 10, 1.0 / 60.0);
    assert!(!rt.state.runs.owns(first) && rt.state.b.current().folder(first).is_some_and(|f| f.tabs.len() == 3));
    assert_eq!(rt.state.pills.of(rt.state.b.active_space), Some(second));
    assert!(!has_key(&rt, "agent-more"), "one is left");
}

/// Another run from outside in the Space on screen.
fn another_run(s: &mut State, name: &str) -> FolderId {
    let fid = s.b.create_agent_folder(s.b.active_space, name, "codex").unwrap();
    s.runs.start(fid, &[9; 32]);
    fid
}

/// Two runs in one Space share its pill: a question comes to the front, then what is over, and
/// the other is still there once that one is dealt with.
#[test]
fn the_pill_is_about_the_run_that_needs_the_person() {
    let mut second = FolderId(0);
    let mut rt = run_scene("folders-agent", STANDARD, |s| {
        second = another_run(s, "Ferries");
    });
    let first = folder(&rt.state);
    frames(&mut rt, 4, 1.0 / 60.0);
    let front = |rt: &Runtime<State>| rt.state.pills.of(rt.state.b.active_space);
    assert_eq!(front(&rt), Some(first), "the first to work");
    let (reply, rx) = mpsc::channel();
    rt.update(move |s, tx| lointain::agent_rows::ask(s, second, "Book it?", None, None, 3600, tx.clock(), reply, Default::default()));
    frames(&mut rt, 120, 1.0 / 60.0);
    assert_eq!((front(&rt), texts_in(&rt, "agent-question")), (Some(second), vec!["“Book it?”".to_string()]));
    // The other ending does not take the place of a question, and has its turn after it.
    rt.update(move |s, _| s.end_run(first));
    frames(&mut rt, 10, 1.0 / 60.0);
    assert_eq!(front(&rt), Some(second));
    click(&mut rt, "agent-yes");
    assert_eq!(answer_of(&rx).as_deref(), Some("yes"));
    frames(&mut rt, 100, 1.0 / 60.0);
    assert_eq!(front(&rt), Some(first));
    click(&mut rt, "agent-put-away");
    frames(&mut rt, 10, 1.0 / 60.0);
    assert_eq!(front(&rt), Some(second), "and the run still going is there again");
    assert!(has_key(&rt, "agent-line"));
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
    assert!(lointain::agent_pill::card_open(&rt.state) && has_key(&rt, "agent-question"), "with the keys on its card");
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
    assert!(rt.state.visible_toast().is_none(), "seen on its pill");
    let other = rt.state.b.spaces.iter().find(|x| x.id != rt.state.b.active_space && !x.private).unwrap().id;
    rt.update(move |s, _| s.switch_space(other));
    frames(&mut rt, 40, 1.0 / 60.0);
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Your agent has a question in “Hut availability” (Dolomites)"));
    // Put away by the person, it is not said again.
    rt.state.dismiss_toast();
    frames(&mut rt, 120, 1.0 / 60.0);
    assert!(rt.state.visible_toast().is_none());
}

/// However long its words, everything a question has stays inside the pill.
#[test]
fn the_longest_answers_stay_inside_the_pill_one_under_the_other() {
    let rt = run_scene("agent-asks-long", STANDARD, |_| {});
    let pill = rect_of(&rt, "agent-pill").unwrap();
    let [yes, no] = ["agent-yes", "agent-no"].map(|k| rect_of(&rt, k).unwrap());
    for button in [yes, no] {
        assert!(button[0] >= pill[0] && button[0] + button[2] <= pill[0] + pill[2], "{button:?} leaves {pill:?}");
    }
    assert!(no[1] >= yes[1] + yes[3], "stacked");
}

/// The wait counts from when the person can see the buttons, not from when the agent asked: a
/// question that waited in another Space is not answered by the presses that bring it up.
#[test]
fn a_question_that_waited_out_of_sight_is_not_answered_by_the_keys_that_bring_it_up() {
    let mut home = None;
    let (mut rt, _, rx) = asking(|s| {
        home = Some(s.b.active_space);
        let other = s.b.spaces.iter().find(|x| x.id != s.b.active_space && !x.private).unwrap().id;
        s.switch_space(other);
    });
    frames(&mut rt, 600, 1.0 / 30.0);
    rt.update(move |s, tx| {
        s.switch_space(home.unwrap());
        lointain::agent_pill::open(s, tx);
    });
    frames(&mut rt, 6, 1.0 / 60.0);
    for k in [Key::Down, Key::Enter] {
        press(&mut rt, k);
        frames(&mut rt, 4, 1.0 / 60.0);
    }
    assert_eq!(answer_of(&rx), None, "the answers have just appeared");
    frames(&mut rt, 120, 1.0 / 60.0);
    press(&mut rt, Key::Enter);
    frames(&mut rt, 4, 1.0 / 60.0);
    assert_eq!(answer_of(&rx).as_deref(), Some("yes"));
}

// ---- A press meant for an answer never closes what comes after it -------------------------------

/// The card's selection on the first or second answer of the question.
fn keys_on_answer(rt: &mut Runtime<State>, first: bool) {
    frames(rt, 120, 1.0 / 60.0);
    rt.update(|s, tx| lointain::agent_pill::open(s, tx));
    frames(rt, 10, 1.0 / 60.0);
    for _ in 0..if first { 1 } else { 2 } {
        press(rt, Key::Down);
        frames(rt, 4, 1.0 / 60.0);
    }
    frames(rt, 60, 1.0 / 60.0);
}

/// What a press could have done to the folder: gone or kept.
fn left_alone(rt: &Runtime<State>, fid: FolderId, ctx: &str) {
    let f = rt.state.b.current().folder(fid).unwrap_or_else(|| panic!("{ctx}: the folder was let go"));
    assert_eq!(f.section, Section::Regular, "{ctx}");
}

/// The run ends with the keys on an answer: the key already on its way does nothing to its
/// folder, whether it comes before the next frame or just after it.
#[test]
fn a_key_meant_for_an_answer_never_acts_on_the_folder_its_run_handed_back() {
    for first in [true, false] {
        for key in [Key::Enter, Key::Text(" ".into()), Key::Text("k".into()), Key::Text("l".into()), Key::Escape] {
            for wait in [0, 1, 4] {
                let ctx = format!("first={first} {key:?} after {wait} frames");
                let (mut rt, fid, rx) = asking(|_| {});
                keys_on_answer(&mut rt, first);
                rt.state.end_run(fid);
                frames(&mut rt, wait, 1.0 / 60.0);
                press(&mut rt, key.clone());
                frames(&mut rt, 4, 1.0 / 60.0);
                left_alone(&rt, fid, &ctx);
                assert_eq!(answer_of(&rx).as_deref(), Some("the run ended before anyone answered"), "{ctx}");
            }
        }
    }
    // Once it has been there a moment, Escape closes the ending as it does any other.
    let (mut rt, fid, _rx) = asking(|_| {});
    keys_on_answer(&mut rt, false);
    rt.state.end_run(fid);
    frames(&mut rt, 100, 1.0 / 60.0);
    press(&mut rt, Key::Escape);
    frames(&mut rt, 4, 1.0 / 60.0);
    assert!(rt.state.b.current().folder(fid).is_none(), "Escape on a read ending lets its folder go");
}

/// A question withdrawn and another asked in its place: no press meant for the one answers the
/// other.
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
    }
}

/// A click aimed at an answer can land where the ending's cross has just appeared: it closes only
/// what has stood there as long as an answer must.
#[test]
fn a_click_meant_for_an_answer_never_closes_the_ending() {
    let (mut rt, fid, _rx) = asking(|_| {});
    frames(&mut rt, 120, 1.0 / 60.0);
    rt.update(move |s, _| s.end_run(fid));
    frames(&mut rt, 4, 1.0 / 60.0);
    click(&mut rt, "agent-put-away");
    left_alone(&rt, fid, "too soon");
    assert!(has_key(&rt, "agent-answer"));
    frames(&mut rt, 100, 1.0 / 60.0);
    click(&mut rt, "agent-put-away");
    assert!(rt.state.b.current().folder(fid).is_none(), "and then it works");
}
