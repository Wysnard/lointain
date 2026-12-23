//! Handing a task to the person's own agent from the bar (`agent_task.rs`): ⌥↵ and the line that
//! offers it, the folder while it runs, each ending's words and buttons, the answer in full, and
//! the pages that save nothing. No process is started here (no `starter`): what its program would
//! say is told to the app (`agent_task::tell`). The process itself: `whole_app/agent_proc.rs`;
//! the words: `lointain_core::agent_task`.

use lointain::agent_proc::Msg;
use lointain::agent_rows::Act;
use lointain::state::State;
use lointain_core::agent_task::Outcome;
use lointain_core::{FolderId, Section};
use rune::{Key, Mods, Runtime};

use crate::common::{STANDARD, click_point, has_key, press, rect_of, run_scene, send_key, texts_in};

const TASK: &str = "Find the last Sunday ferry to Morrowmere and tell me when it leaves";

fn frames(rt: &mut Runtime<State>, n: usize) {
    for _ in 0..n {
        rt.frame(1.0 / 60.0);
    }
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("no element {key}"));
    click_point(rt, r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    frames(rt, 3);
}

fn option() -> Mods {
    Mods { alt: true, ..Default::default() }
}

/// The folders that have a task, with whether each runs.
fn tasks(s: &State) -> Vec<(FolderId, bool)> {
    s.b.spaces.iter().flat_map(|sp| &sp.folders).filter(|f| f.task.is_some()).map(|f| (f.id, f.agent_running())).collect()
}

/// A run handed over from the bar with the words of the demo, a second into it.
fn running() -> (Runtime<State>, FolderId) {
    let mut rt = run_scene("ask-bar", STANDARD, |_| {});
    send_key(&mut rt, Key::Enter, option());
    frames(&mut rt, 100);
    let fid = tasks(&rt.state)[0].0;
    (rt, fid)
}

fn say(rt: &mut Runtime<State>, fid: FolderId, msg: Msg) {
    lointain::agent_task::tell(&mut rt.state, fid, msg);
    // Past the wait of the buttons that take the old ones' places.
    frames(rt, 120);
}

#[test]
fn option_return_hands_the_words_over_and_leaves_the_person_where_they_were() {
    let mut rt = run_scene("ask-bar", STANDARD, |_| {});
    let (tab, tabs) = (rt.state.b.current().active, rt.state.b.tabs.len());
    assert!(has_key(&rt, "bar-ask"), "the offer is on screen");
    assert_eq!(texts_in(&rt, "bar-ask"), ["Ask your agent", "runs Claude Code", "⌥↵"]);
    send_key(&mut rt, Key::Enter, option());
    frames(&mut rt, 5);
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.b.current().active, tab, "the tab on screen stays");
    assert_eq!(rt.state.b.tabs.len(), tabs, "nothing opened yet");
    let [(fid, true)] = tasks(&rt.state)[..] else { panic!("{:?}", tasks(&rt.state)) };
    assert_eq!(rt.state.tasks.handed, [(fid, TASK.to_string())]);
    assert_eq!(texts_in(&rt, &format!("folder-say-{}", fid.0)), ["Starting Claude Code…"]);
    assert!(rt.state.runs.owns(fid), "the run has its token");
}

#[test]
fn the_offer_is_clickable_and_plain_return_searches_as_it_did() {
    let mut rt = run_scene("ask-bar", STANDARD, |_| {});
    let tabs = rt.state.b.tabs.len();
    press(&mut rt, Key::Enter);
    frames(&mut rt, 5);
    assert_eq!(rt.state.b.tabs.len(), tabs + 1, "a search, in a new tab");
    assert_eq!(tasks(&rt.state), []);

    let mut rt = run_scene("ask-bar", STANDARD, |_| {});
    click(&mut rt, "bar-ask");
    assert!(!rt.state.bar.open && tasks(&rt.state).len() == 1);
}

#[test]
fn nothing_is_offered_or_done_without_words_in_a_scope_in_private_or_switched_off() {
    // (scene, what to type over it, whether plain ⌥↵ keeps the bar open)
    for (scene, why) in [("bar-empty", "no words"), ("bar-scope-search-query", "a follow-up scope"), ("bar-private-search", "private browsing"), ("bar-scope-new-space", "a scope that creates")] {
        let mut rt = run_scene(scene, STANDARD, |_| {});
        let (tabs, spaces) = (rt.state.b.tabs.len(), rt.state.b.spaces.len());
        assert!(!has_key(&rt, "bar-ask"), "{why}");
        send_key(&mut rt, Key::Enter, option());
        frames(&mut rt, 5);
        assert!(rt.state.bar.open, "{why}: ⌥↵ is not ↵");
        assert_eq!((rt.state.b.tabs.len(), rt.state.b.spaces.len()), (tabs, spaces), "{why}");
        assert_eq!(tasks(&rt.state), [], "{why}");
    }
    // ⌘L with the page's own address, which nobody typed.
    let mut rt = run_scene("demo", STANDARD, |_| {});
    rt.update(|s, tx| s.open_bar(lointain::state::BarMode::Edit, tx));
    rt.state.bar_inline = true;
    frames(&mut rt, 3);
    assert!(!has_key(&rt, "bar-ask"));

    // Switched off, the bar is as it was: ⌥↵ is ↵.
    let mut rt = run_scene("ask-bar", STANDARD, |s| s.config.agents.ask = false);
    assert!(!has_key(&rt, "bar-ask"));
    let tabs = rt.state.b.tabs.len();
    send_key(&mut rt, Key::Enter, option());
    frames(&mut rt, 5);
    assert_eq!(rt.state.b.tabs.len(), tabs + 1);
    assert_eq!(tasks(&rt.state), []);
}

#[test]
fn a_fourth_task_is_not_started_and_keeps_its_words_in_the_bar() {
    let mut rt = run_scene("ask-bar", STANDARD, |s| {
        for n in 0..3 {
            lointain::agent_task::ask(s, &format!("task {n}"), 0.0).unwrap();
        }
    });
    send_key(&mut rt, Key::Enter, option());
    frames(&mut rt, 5);
    assert!(rt.state.bar.open);
    assert_eq!(rt.state.bar.query.text, TASK);
    assert_eq!(tasks(&rt.state).len(), 3);
    assert!(rt.state.visible_toast().is_some_and(|t| t.message.contains("already busy")));
}

#[test]
fn stop_ends_the_run_at_once_and_one_press_runs_it_again() {
    let (mut rt, fid) = running();
    click(&mut rt, &format!("folder-act-stop-{}", fid.0));
    assert_eq!(tasks(&rt.state), [(fid, false)]);
    assert!(!rt.state.runs.owns(fid), "its token reaches nothing");
    assert_eq!(texts_in(&rt, &format!("folder-result-{}", fid.0)), ["You stopped this."]);
    // The new buttons stand where Stop was: a second press right away does nothing.
    click(&mut rt, &format!("folder-act-again-{}", fid.0));
    assert_eq!(tasks(&rt.state), [(fid, false)]);
    frames(&mut rt, 120);
    click(&mut rt, &format!("folder-act-again-{}", fid.0));
    assert_eq!(tasks(&rt.state), [(fid, true)]);
    assert_eq!(rt.state.tasks.handed.len(), 2);
    assert_eq!(rt.state.tasks.handed[1], (fid, TASK.to_string()));
    assert!(rt.state.b.task_mut(fid).unwrap().outcome.is_none(), "the old ending is gone");
}

#[test]
fn each_ending_says_what_happened_and_the_one_thing_to_do() {
    for (outcome, fix) in [
        (Outcome::NotInstalled, Some(Act::Install)),
        (Outcome::NotSignedIn, Some(Act::SignIn)),
        (Outcome::PlanLimit, None),
        (Outcome::Offline, None),
        (Outcome::Unlocked, None),
        (Outcome::Crashed, None),
    ] {
        let (mut rt, fid) = running();
        say(&mut rt, fid, Msg::Over(Err((outcome, None))));
        assert_eq!(tasks(&rt.state), [(fid, false)], "{outcome:?}");
        assert!(!rt.state.runs.owns(fid), "{outcome:?}");
        assert_eq!(texts_in(&rt, &format!("folder-result-{}", fid.0)), [outcome.line("Claude Code")], "{outcome:?}");
        // Where the one thing to do is just the button, no line says it again.
        let next: Vec<&str> = (outcome.next() != "Run this again.").then_some(outcome.next()).into_iter().collect();
        assert_eq!(texts_in(&rt, &format!("folder-next-{}", fid.0)), next, "{outcome:?}");
        let folder = rt.state.b.current().folder(fid).unwrap().clone();
        let want: Vec<Act> = fix.into_iter().chain([Act::Again]).collect();
        assert_eq!(lointain::agent_rows::actions(&rt.state, &folder), want, "{outcome:?}");
        assert!(has_key(&rt, &format!("folder-keep-{}", fid.0)) && has_key(&rt, &format!("folder-let-go-{}", fid.0)));
    }
}

#[test]
fn signing_in_hands_over_to_claude_code_s_own_login_and_keeps_the_task() {
    let (mut rt, fid) = running();
    say(&mut rt, fid, Msg::Over(Err((Outcome::NotSignedIn, None))));
    click(&mut rt, &format!("folder-act-signin-{}", fid.0));
    let script = rt.state.tasks.sign_in.clone().expect("a script, and no Terminal in a test");
    let text = std::fs::read_to_string(&script).unwrap();
    assert!(text.contains(" auth login\n"), "{text}");
    let _ = std::fs::remove_dir_all(script.parent().unwrap());
    assert_eq!(rt.state.b.task_mut(fid).unwrap().words, TASK, "the task is kept");
    assert!(has_key(&rt, &format!("folder-act-again-{}", fid.0)));
}

#[test]
fn an_answer_is_short_on_the_row_and_whole_in_one_press_and_copies() {
    let (mut rt, fid) = running();
    let answer = "The last ferry leaves at 17:45. Sailings:\n- 09:10\n\u{202e}- 17:45";
    say(&mut rt, fid, Msg::Over(Ok(answer.into())));
    // The notice says the answer and reads it whole from anywhere.
    let toast = rt.state.visible_toast().cloned().unwrap();
    assert_eq!(toast.message, "Claude Code: “The last ferry leaves at 17:45.”");
    rt.update(|s, tx| s.run_toast_action(&toast.action.unwrap(), tx));
    frames(&mut rt, 5);
    assert!(rt.state.confirm.is_some(), "Read opens it");
    press(&mut rt, Key::Escape);
    frames(&mut rt, 5);
    assert_eq!(texts_in(&rt, &format!("folder-result-{}", fid.0)), ["Claude Code: “The last ferry leaves at 17:45.”"]);
    click(&mut rt, &format!("folder-act-read-{}", fid.0));
    assert_eq!(texts_in(&rt, "answer-task"), [TASK]);
    assert_eq!(texts_in(&rt, "answer-text"), ["The last ferry leaves at 17:45. Sailings:\n•  09:10\n•  17:45"], "a list's dashes read as points");
    click(&mut rt, "answer-copy");
    assert!(rt.state.visible_toast().is_some_and(|t| t.message == "Answer copied"));
    let copied = lointain::agent_task::answer_text(rt.state.b.task_mut(fid).unwrap());
    assert_eq!(copied, "The last ferry leaves at 17:45. Sailings:\n- 09:10\n- 17:45", "what Copy takes");
    assert!(rt.state.confirm.is_some(), "still open to read");
    press(&mut rt, Key::Escape);
    frames(&mut rt, 5);
    assert!(rt.state.confirm.is_none());

    // Kept, the folder is the person's and the answer stays with it.
    rt.state.convert_folder(fid, Section::Kept);
    frames(&mut rt, 120);
    let f = rt.state.b.current().folder(fid).unwrap().clone();
    assert!(f.owner.is_none());
    assert_eq!(lointain::agent_rows::actions(&rt.state, &f), [Act::Read]);
    click(&mut rt, &format!("folder-act-read-{}", fid.0));
    assert!(rt.state.confirm.is_some());
}

#[test]
fn a_notice_whose_row_goes_out_of_sight_stays_until_the_row_is_back() {
    let (mut rt, fid) = running();
    say(&mut rt, fid, Msg::Over(Ok("It leaves at 17:45.".into())));
    let said = "Claude Code: “It leaves at 17:45.”";
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some(said));
    // The sidebar goes away while the notice is up: ten seconds on it is still there.
    rt.state.sidebar = false;
    rt.state.sidebar_shown = 0.0;
    frames(&mut rt, 600);
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some(said));
    rt.state.sidebar = true;
    rt.state.sidebar_shown = 1.0;
    frames(&mut rt, 10);
    assert!(rt.state.visible_toast().is_none(), "the row says it now");
}

#[test]
fn an_agent_that_gave_up_is_not_checked_off_and_can_run_again() {
    let (mut rt, fid) = running();
    rt.update(|s, _| {
        let sid = s.b.folder_space(fid).unwrap();
        let _ = s.b.hand_back_folder(sid, fid);
        let _ = s.b.set_folder_result(sid, fid, "I could not do it: the site needs a login.");
        lointain::agent_task::handed_back(s, fid, None, true);
        s.runs.end(fid);
        lointain::agent_task::announce(s, fid);
    });
    frames(&mut rt, 120);
    assert_eq!(texts_in(&rt, &format!("folder-result-{}", fid.0)), [Outcome::Failed.line("Claude Code")]);
    assert_eq!(texts_in(&rt, &format!("folder-detail-{}", fid.0)), ["Claude Code: “I could not do it: the site needs a login.”"]);
    let f = rt.state.b.current().folder(fid).unwrap().clone();
    assert_eq!(lointain::agent_rows::actions(&rt.state, &f), [Act::Again, Act::Copy]);
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Claude Code could not finish: “I could not do it: the site needs a login.”"));
}

#[test]
fn a_task_too_long_is_not_sent_cut_and_the_bar_keeps_it() {
    let mut rt = run_scene("ask-bar", STANDARD, |_| {});
    let long = format!("{}Do not buy anything.", "Compare the ferries. ".repeat(100));
    rt.state.bar.query = rune::TextEdit::new(&long);
    frames(&mut rt, 3);
    send_key(&mut rt, Key::Enter, option());
    frames(&mut rt, 20);
    assert!(tasks(&rt.state).is_empty());
    assert!(rt.state.bar.open, "the words are still there to shorten");
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("That is too long for Claude Code: keep a task under 2000 characters."));
}

#[test]
fn the_keys_reach_stop_and_read_the_answer() {
    let mut rt = run_scene("ask-keys", STANDARD, |_| {});
    frames(&mut rt, 120);
    let fid = tasks(&rt.state)[0].0;
    press(&mut rt, Key::Enter);
    frames(&mut rt, 120);
    assert_eq!(tasks(&rt.state), [(fid, false)], "Return on Stop stops");
}

#[test]
fn letting_the_folder_go_while_it_runs_ends_it_as_stopped() {
    let (mut rt, fid) = running();
    rt.state.let_go_folder(fid);
    frames(&mut rt, 5);
    assert!(!rt.state.runs.owns(fid));
    let shelved = &rt.state.b.archived_folders.last().unwrap().folder;
    assert_eq!(shelved.task.as_ref().unwrap().outcome, Some(Outcome::Stopped));
}

#[test]
fn a_task_works_for_at_most_its_limit_not_counting_a_question() {
    let (mut rt, fid) = running();
    let (reply, _rx) = std::sync::mpsc::channel();
    let at = rt.state.agent_rows.now_ms as f64 / 1000.0;
    lointain::agent_rows::ask(&mut rt.state, fid, "Send it?", None, None, 24 * 3600, at, reply, Default::default());
    // Twenty minutes pass with the question waiting.
    for _ in 0..240 {
        rt.frame(5.0);
    }
    assert_eq!(tasks(&rt.state), [(fid, true)]);
    let at = rt.state.agent_rows.now_ms as f64 / 1000.0;
    let id = rt.state.agent_rows.desk.on(fid).unwrap().id;
    rt.state.agent_rows.desk.see(fid, true, 0);
    assert!(lointain::agent_rows::answer(&mut rt.state, fid, id, true, at));
    for _ in 0..200 {
        rt.frame(5.0);
    }
    assert_eq!(tasks(&rt.state), [(fid, false)]);
    assert_eq!(rt.state.b.task_mut(fid).unwrap().outcome, Some(Outcome::TimedOut));
}

#[test]
fn an_answer_panel_goes_with_its_folder() {
    let mut rt = run_scene("ask-answer", STANDARD, |_| {});
    frames(&mut rt, 5);
    let fid = tasks(&rt.state)[0].0;
    assert!(rt.state.confirm.is_some());
    // Let go from elsewhere (the CLI) while it is up.
    rt.state.let_go_folder(fid);
    frames(&mut rt, 5);
    assert!(rt.state.confirm.is_none(), "no dialog is left over nothing");
}
