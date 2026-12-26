//! Handing a task to the person's own agent from the bar, and the pill it shows as
//! (`agent_task.rs`, `agent_pill.rs`): ⌥↵ and the line that offers it, the pill while it works,
//! out of the way, asking and over, the card with the keys, what is added while it works, and each
//! ending. No process is started here (no `starter`): what its program would say is told to the
//! app (`agent_task::tell`). The process itself: `whole_app/agent_proc.rs`; when the pill grows:
//! `lointain_core::agent_pill`; the presses that wait for a yes: `engine_replay/agent_pages.rs`.

use std::cell::RefCell;
use std::sync::mpsc;

use lointain::agent_pill::{CardRow, card_open, rows};
use lointain::agent_proc::Msg;
use lointain::state::State;
use lointain_core::agent_row::Verb;
use lointain_core::agent_task::Outcome;
use lointain_core::cli::{FolderCmd, IpcRequest, IpcResponse, RunToken};
use lointain_core::{FolderId, Section, TabId};
use rune::{Key, Mods, Runtime};

use crate::common::{STANDARD, click_point, cmd, has_key, press, rect_of, run_scene, send_key, texts_in, type_text};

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

/// ⌥↵ where the person is.
fn option_return(rt: &mut Runtime<State>) {
    send_key(rt, Key::Enter, option());
    frames(rt, 5);
}

/// The folders that have a task, with whether each runs.
fn tasks(s: &State) -> Vec<(FolderId, bool)> {
    s.b.spaces.iter().flat_map(|sp| &sp.folders).filter(|f| f.task.is_some()).map(|f| (f.id, f.agent_running())).collect()
}

/// A task handed over from the bar, a second into it.
fn running() -> (Runtime<State>, FolderId) {
    let mut rt = run_scene("ask-bar", STANDARD, |_| {});
    option_return(&mut rt);
    frames(&mut rt, 95);
    let fid = tasks(&rt.state)[0].0;
    (rt, fid)
}

/// What its program said, and past the wait of the buttons that come up for it.
fn say(rt: &mut Runtime<State>, fid: FolderId, msg: Msg) {
    lointain::agent_task::tell(&mut rt.state, fid, msg);
    frames(rt, 120);
}

fn question(rt: &mut Runtime<State>, fid: FolderId, words: &str) -> mpsc::Receiver<IpcResponse> {
    let (reply, rx) = mpsc::channel();
    let reply = RefCell::new(Some(reply));
    // Five seconds, as an agent may say: a task's question has the person's time, not its own.
    rt.update(|s, tx| lointain::agent_rows::ask(s, fid, words, Some("Yes, book it"), Some("Not now"), 5, tx.clock(), reply.take().unwrap(), Default::default()));
    frames(rt, 3);
    rx
}

fn answer_of(rx: &mpsc::Receiver<IpcResponse>) -> Option<String> {
    rx.try_recv().ok().map(|r| r.data.map(|d| format!("{}: {}", d["answer"].as_str().unwrap_or("?"), d["label"].as_str().unwrap_or("?"))).or(r.error).unwrap_or_default())
}

/// A step the agent takes with its tools.
fn as_agent(rt: &mut Runtime<State>, token: &str, cmd: FolderCmd) -> IpcResponse {
    let out = RefCell::new(None);
    rt.update(|s, tx| *out.borrow_mut() = lointain::ipc::answer_now(s, tx, IpcRequest::AsAgent { token: RunToken::from(token), req: Box::new(IpcRequest::Folder { cmd: cmd.clone() }) }).0);
    frames(rt, 2);
    out.into_inner().expect("answered at once")
}

/// The run's token, drawn again where a test can read it.
fn token(rt: &mut Runtime<State>, fid: FolderId) -> String {
    let t = rt.state.runs.start(fid, &[42; 32]);
    let space = rt.state.b.folder_space(fid).unwrap();
    rt.state.runs.bind_space(fid, space);
    t
}

// ---- Asking -------------------------------------------------------------------------------------

#[test]
fn option_return_starts_a_task_and_leaves_the_person_on_their_page() {
    let mut rt = run_scene("ask-bar", STANDARD, |_| {});
    let (tab, tabs) = (rt.state.b.current().active, rt.state.b.tabs.len());
    assert_eq!(texts_in(&rt, "bar-ask"), ["Ask your agent", "⌥↵"]);
    option_return(&mut rt);
    assert!(!rt.state.bar.open);
    assert_eq!((rt.state.b.current().active, rt.state.b.tabs.len()), (tab, tabs), "no tab of its own");
    let [(fid, true)] = tasks(&rt.state)[..] else { panic!("{:?}", tasks(&rt.state)) };
    assert_eq!(rt.state.tasks.handed, [(fid, TASK.to_string())]);
    assert_eq!(texts_in(&rt, "agent-line"), ["Starting…"]);
    assert!(rt.state.runs.owns(fid), "the run has its token");
    // One place says how it goes: the folder has its name, its clock and its tabs.
    assert!(has_key(&rt, &format!("folder-{}", fid.0)) && !has_key(&rt, &format!("folder-run-{}", fid.0)));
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
fn asking_again_adds_to_the_task_or_comes_next_and_another_space_has_its_own() {
    let mut rt = run_scene("ask-bar-busy", STANDARD, |_| {});
    let fid = tasks(&rt.state)[0].0;
    assert_eq!(texts_in(&rt, "bar-ask"), ["Add to what it is doing", "Find a hall for 40 people in March", "⌥↵"], "what they would join");
    option_return(&mut rt);
    assert_eq!(tasks(&rt.state), [(fid, true)], "no second run in this Space");
    assert_eq!(rt.state.b.task_mut(fid).unwrap().added, ["only ones with parking"]);

    // ⌥⇧↵: once this one is over, and its answer is still said.
    rt.update(|s, tx| {
        s.open_bar(lointain::state::BarMode::NewTab, tx);
        s.bar.query = rune::TextEdit::new("then the trains");
    });
    frames(&mut rt, 3);
    send_key(&mut rt, Key::Enter, Mods { alt: true, shift: true, ..Default::default() });
    frames(&mut rt, 5);
    assert!(!rt.state.bar.open);
    assert_eq!(tasks(&rt.state), [(fid, true)]);
    say(&mut rt, fid, Msg::Over(Err((Outcome::Offline, None))));
    assert_eq!(tasks(&rt.state), [(fid, false)], "what failed is seen first");
    click(&mut rt, "agent-put-away");
    let [(next, true)] = tasks(&rt.state)[..] else { panic!("{:?}", tasks(&rt.state)) };
    assert_eq!(rt.state.b.task_mut(next).unwrap().words, "then the trains");

    let work = rt.state.b.spaces.iter().find(|s| s.name == "Work").unwrap().id;
    rt.update(|s, tx| {
        s.switch_space(work);
        tx.animated();
    });
    frames(&mut rt, 5);
    assert!(!has_key(&rt, "agent-pill"), "each Space's agent is said in its Space");
    rt.update(|s, tx| assert!(lointain::agent_task::ask(s, "Another", tx.clock()).is_some()));
    frames(&mut rt, 5);
    assert!(has_key(&rt, "agent-pill") && tasks(&rt.state).iter().filter(|t| t.1).count() == 2);
}

#[test]
fn an_answer_makes_way_for_the_next_task_and_is_said_by_a_notice() {
    let (mut rt, fid) = running();
    let space = rt.state.b.active_space;
    rt.state.pills.next.entry(space).or_default().push_back("then the trains".into());
    say(&mut rt, fid, Msg::Over(Ok("The last ferry leaves at 17:45.".into())));
    assert_eq!(tasks(&rt.state).iter().filter(|t| t.1).count(), 1);
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Your agent: “The last ferry leaves at 17:45.”"));
    frames(&mut rt, 1200);
    assert!(rt.state.visible_toast().is_some_and(|t| t.message.contains("17:45")), "it stays until it is read");
    // Stop takes what waits with it, and says so.
    rt.state.pills.next.entry(space).or_default().push_back("and the bus".into());
    let now = rt.state.pills.of(space).unwrap();
    lointain::agent_task::stop(&mut rt.state, now);
    frames(&mut rt, 30);
    assert!(tasks(&rt.state).iter().all(|t| !t.1) && rt.state.pills.next.is_empty());
    assert!(!has_key(&rt, "agent-pill"), "they stopped it: nothing to say");
}

#[test]
fn an_open_card_never_becomes_another_task_s_under_the_hand() {
    let (mut rt, fid) = running();
    let space = rt.state.b.active_space;
    rt.state.pills.next.entry(space).or_default().push_back("then the trains".into());
    option_return(&mut rt);
    type_text(&mut rt, "also check bikes");
    say(&mut rt, fid, Msg::Over(Ok("At 17:45.".into())));
    frames(&mut rt, 120);
    assert_eq!(texts_in(&rt, "agent-answer"), ["At 17:45."]);
    assert_eq!(texts_in(&rt, "agent-next"), ["Next, once you close this: “then the trains”"]);
    assert_eq!(rt.state.bar.query.text, "also check bikes");
    press(&mut rt, Key::Escape);
    frames(&mut rt, 5);
    let next = rt.state.pills.of(space).unwrap();
    assert!(next != fid && tasks(&rt.state).contains(&(next, true)), "closed, what waited starts");
    assert!(rt.state.visible_toast().is_none(), "the answer was read: nothing says it again");
    // The words were for the first task, and are kept for it.
    option_return(&mut rt);
    assert_eq!(rt.state.bar.query.text, "");
    press(&mut rt, Key::Escape);
    say(&mut rt, next, Msg::Over(Ok("At 18:10.".into())));
    rt.update(|s, tx| lointain::agent_task::open_answer(s, fid, tx));
    frames(&mut rt, 5);
    assert_eq!(rt.state.bar.query.text, "also check bikes");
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
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("That is too long for your agent: keep a task under 2000 characters."));
}

// ---- The pill -----------------------------------------------------------------------------------

#[test]
fn minimized_it_leaves_the_page_and_a_question_brings_it_back() {
    let (mut rt, fid) = running();
    assert!(has_key(&rt, "agent-pill") && !has_key(&rt, "agent-minimized"));
    click(&mut rt, "agent-put-away");
    assert!(!has_key(&rt, "agent-pill") && has_key(&rt, "agent-minimized"));
    // Progress is not a reason to come back.
    lointain::agent_rows::say(&mut rt.state, fid, "comparing the times");
    frames(&mut rt, 90);
    assert!(!has_key(&rt, "agent-pill"));
    assert_eq!(texts_in(&rt, "agent-line"), ["“Comparing the times”"]);
    // The top strip says it with the sidebar away.
    rt.state.sidebar = false;
    rt.state.sidebar_shown = 0.0;
    frames(&mut rt, 5);
    assert!(has_key(&rt, "agent-minimized") && !has_key(&rt, "agent-pill"));

    let rx = question(&mut rt, fid, "Book the 17:45?");
    assert_eq!(texts_in(&rt, "agent-question"), ["“Book the 17:45?”"]);
    assert!(!rt.state.bar.open, "it does not take the keys");
    // A press already on its way answers nothing.
    click(&mut rt, "agent-yes");
    assert_eq!(answer_of(&rx), None);
    frames(&mut rt, 100);
    click(&mut rt, "agent-yes");
    assert_eq!(answer_of(&rx).as_deref(), Some("yes: Yes, book it"));
    assert!(has_key(&rt, "agent-minimized") && !has_key(&rt, "agent-pill"), "and out of the way again");
}

#[test]
fn a_question_put_off_waits_as_long_as_the_person_needs() {
    let (mut rt, fid) = running();
    let rx = question(&mut rt, fid, "Book the 17:45?");
    click(&mut rt, "agent-put-away");
    assert_eq!(texts_in(&rt, "agent-line"), ["Needs you"]);
    for _ in 0..240 {
        rt.frame(60.0);
    }
    assert_eq!(answer_of(&rx), None, "four hours on, neither answered nor given up");
    assert_eq!(tasks(&rt.state), [(fid, true)], "waiting is not working");
    click(&mut rt, "agent-minimized");
    assert!(card_open(&rt.state));
    let [CardRow::Answer(_, true), CardRow::Answer(_, false)] = rows(&rt.state)[..] else { panic!("{:?}", rows(&rt.state)) };
    // Nothing is selected: Return alone answers nothing, however often.
    press(&mut rt, Key::Enter);
    frames(&mut rt, 100);
    press(&mut rt, Key::Enter);
    assert_eq!(answer_of(&rx), None);
    // Nor does a digit: ⌘1 is a tab's.
    send_key(&mut rt, cmd('1').key.clone(), cmd('1').mods);
    frames(&mut rt, 5);
    assert_eq!(answer_of(&rx), None);
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Enter);
    frames(&mut rt, 5);
    assert_eq!(answer_of(&rx).as_deref(), Some("no: Not now"));
    assert!(!rt.state.bar.open);
}

#[test]
fn a_notice_stands_clear_of_the_pill() {
    let rt = run_scene("agent-pill-notice", STANDARD, |_| {});
    let (pill, notice) = (rect_of(&rt, "agent-pill").unwrap(), rect_of(&rt, "notice").unwrap());
    assert!(notice[1] + notice[3] <= pill[1], "{notice:?} over {pill:?}");
}

#[test]
fn the_pill_and_the_card_fit_the_smallest_window_on_either_side() {
    for right in [false, true] {
        for scene in ["agent-pill", "agent-pill-asks", "agent-pill-held", "agent-pill-signed-out", "agent-card", "agent-card-asks", "agent-card-long", "agent-card-answered"] {
            let rt = run_scene(scene, (720.0, 480.0), |s| if right { s.config.sidebar.side = "right".into() });
            let key = if scene.contains("card") { "agent-card" } else { "agent-pill" };
            let (r, page) = (rect_of(&rt, key).unwrap(), rt.state.slot.unwrap());
            assert!(r[0] >= page[0] && r[0] + r[2] <= page[0] + page[2] + 0.5, "{scene} right={right}: {r:?} in {page:?}");
            assert!(r[1] >= 0.0 && r[1] + r[3] <= page[1] + page[3] + 0.5, "{scene} right={right}: {r:?} in {page:?}");
        }
    }
}

#[test]
fn a_card_with_everything_on_it_scrolls_inside_the_smallest_window() {
    let mut rt = run_scene("agent-pill", (720.0, 480.0), |s| {
        let (fid, space) = (s.pills.of(s.b.active_space).unwrap(), s.b.active_space);
        for n in 0..6 {
            let id = s.b.new_tab_in_folder(space, fid, &format!("https://hall{n}.example/")).unwrap();
            lointain::agent_rows::note(s, fid, id, Verb::Read, 0.0);
        }
        let answer = format!("Mill Street Hall is free on Saturday 14 March for £280 with parking, a kitchen and room for fifty people in the main hall. {}", "Another line of it.\n".repeat(40));
        lointain::agent_task::tell(s, fid, Msg::Over(Ok(answer)));
    });
    frames(&mut rt, 120);
    option_return(&mut rt);
    frames(&mut rt, 5);
    assert_eq!(rows(&rt.state).len(), 9, "as many as have a number");
    for key in ["agent-card", "agent-put-away", "bar-input", "agent-copy"] {
        let Some(r) = rect_of(&rt, key) else { assert_eq!(key, "bar-input"); continue };
        assert!(r[1] >= 0.0 && r[1] + r[3] <= 480.0, "{key}: {r:?}");
    }
    // The arrows bring what they choose into view.
    press(&mut rt, Key::Up);
    frames(&mut rt, 30);
    let (last, inside) = (rect_of(&rt, "agent-row-8").unwrap(), rect_of(&rt, "agent-scroll").unwrap());
    assert!(last[1] >= inside[1] - 1.0 && last[1] + last[3] <= inside[1] + inside[3] + 1.0, "{last:?} in {inside:?}");
}

#[test]
fn a_look_at_the_page_stays_in_reach_beside_long_answers() {
    let mut rt = run_scene("agent-pill", (720.0, 480.0), |_| {});
    let fid = tasks(&rt.state)[0].0;
    let (reply, _rx) = mpsc::channel();
    let reply = RefCell::new(Some(reply));
    rt.update(|s, tx| lointain::agent_rows::ask(s, fid, "Book all of it for £900?", Some("Yes, book all rooms now"), Some("No, only the main hall"), 5, tx.clock(), reply.take().unwrap(), Default::default()));
    frames(&mut rt, 5);
    let pill = rect_of(&rt, "agent-pill").unwrap();
    for key in ["agent-yes", "agent-no", "agent-see"] {
        let r = rect_of(&rt, key).unwrap();
        assert!(r[0] >= pill[0] && r[0] + r[2] <= pill[0] + pill[2], "{key}: {r:?} in {pill:?}");
    }
}

// ---- The card -----------------------------------------------------------------------------------

#[test]
fn the_card_opens_with_the_keys_goes_to_a_tab_and_keeps_a_draft() {
    let mut rt = run_scene("agent-pill", STANDARD, |_| {});
    option_return(&mut rt);
    assert!(card_open(&rt.state) && !has_key(&rt, "agent-pill"), "one or the other");
    let list = rows(&rt.state);
    assert_eq!(list.len(), 5, "the person's tab and its own four");
    assert_eq!(texts_in(&rt, "agent-row-0"), ["Team day, plan", "Your tab · “budget is £300”", "⌘1"]);
    type_text(&mut rt, "with a kitch");
    press(&mut rt, Key::Escape);
    frames(&mut rt, 5);
    assert!(!rt.state.bar.open && has_key(&rt, "agent-pill"));
    option_return(&mut rt);
    assert_eq!(rt.state.bar.query.text, "with a kitch");
    // ⌥↵ again puts it out of the way, still kept.
    option_return(&mut rt);
    assert!(!rt.state.bar.open && has_key(&rt, "agent-minimized"));
    option_return(&mut rt);
    let CardRow::Tab(third) = list[2] else { panic!() };
    send_key(&mut rt, cmd('3').key.clone(), cmd('3').mods);
    frames(&mut rt, 5);
    assert_eq!(rt.state.b.current().active, Some(third));
    assert!(!rt.state.bar.open);
}

#[test]
fn what_is_added_reaches_the_agent_once_and_before_it_can_finish() {
    let (mut rt, fid) = running();
    let t = token(&mut rt, fid);
    option_return(&mut rt);
    type_text(&mut rt, "only before noon");
    press(&mut rt, Key::Enter);
    frames(&mut rt, 5);
    assert_eq!(texts_in(&rt, "agent-added"), ["You added: “only before noon”. It hears this at its next step"]);
    assert_eq!(rt.state.bar.query.text, "");
    // The keys are still in the field: the next words go there too.
    type_text(&mut rt, "near the pier");
    assert_eq!(rt.state.bar.query.text, "near the pier");
    rt.state.bar.query = rune::TextEdit::new("");
    let heard = as_agent(&mut rt, &t, FolderCmd::Tabs).data.unwrap();
    assert_eq!(heard["added"], serde_json::json!(["only before noon"]));
    rt.update(|_, tx| tx.animated());
    frames(&mut rt, 3);
    assert_eq!(texts_in(&rt, "agent-added"), ["You added: “only before noon”. It has this"]);
    assert!(as_agent(&mut rt, &t, FolderCmd::Tabs).data.unwrap()["added"].is_null(), "once");

    // Said while it was finishing: it hears that first, and the run goes on.
    rt.update(|s, _| assert!(lointain::agent_task::add(s, fid, "and cheap")));
    let done = || FolderCmd::DoneWith { result: "17:45.".into() };
    let refused = as_agent(&mut rt, &t, done());
    assert!(!refused.ok && refused.data.unwrap()["added"] == serde_json::json!(["and cheap"]));
    assert_eq!(tasks(&rt.state), [(fid, true)]);
    assert!(as_agent(&mut rt, &t, done()).ok);
    assert_eq!(tasks(&rt.state), [(fid, false)]);
}

#[test]
fn words_an_agent_never_heard_are_asked_as_the_next_turn() {
    let (mut rt, fid) = running();
    rt.update(|s, _| assert!(lointain::agent_task::add(s, fid, "and on Monday?")));
    // Its turn ended by itself, with no tool that could have told it.
    say(&mut rt, fid, Msg::Over(Ok("The last ferry leaves at 17:45.".into())));
    assert_eq!(tasks(&rt.state), [(fid, true)], "it goes on in the same folder");
    let prompt = &rt.state.tasks.handed.last().unwrap().1;
    assert!(prompt.contains("17:45") && prompt.ends_with("Current request: and on Monday?"), "{prompt}");
    // One that failed is run again with all that was asked.
    say(&mut rt, fid, Msg::Over(Err((Outcome::Crashed, None))));
    rt.update(|s, tx| assert!(lointain::agent_task::run_again(s, fid, tx.clock())));
    assert!(rt.state.tasks.handed.last().unwrap().1.contains("17:45"), "with what was said before");
}

#[test]
fn a_question_takes_an_answer_in_words() {
    let (mut rt, fid) = running();
    let rx = question(&mut rt, fid, "Book the 17:45?");
    // Opened on the question and typed at once: Return waits for its moment, the words stay.
    option_return(&mut rt);
    type_text(&mut rt, "the 15:00 instead");
    press(&mut rt, Key::Enter);
    frames(&mut rt, 5);
    assert_eq!(answer_of(&rx), None);
    assert_eq!(rt.state.bar.query.text, "the 15:00 instead");
    assert!(rt.state.b.task_mut(fid).unwrap().added.is_empty(), "nor are they an addition");
    frames(&mut rt, 100);
    press(&mut rt, Key::Enter);
    frames(&mut rt, 5);
    assert_eq!(answer_of(&rx).as_deref(), Some("words: the 15:00 instead"));
    assert!(!rt.state.bar.open && tasks(&rt.state) == [(fid, true)]);
}

/// The card open on a working task, then a question.
fn question_on_the_card(before: impl FnOnce(&mut Runtime<State>)) -> (Runtime<State>, FolderId, mpsc::Receiver<IpcResponse>) {
    let mut rt = run_scene("agent-pill", STANDARD, |_| {});
    let fid = tasks(&rt.state)[0].0;
    option_return(&mut rt);
    before(&mut rt);
    let rx = question(&mut rt, fid, "Book the hall for £280?");
    (rt, fid, rx)
}

#[test]
fn what_was_meant_for_something_else_never_answers_a_question() {
    // A tab was chosen, and the question took its place under the hand.
    let (mut rt, _, rx) = question_on_the_card(|rt| press(rt, Key::Down));
    frames(&mut rt, 120);
    press(&mut rt, Key::Enter);
    frames(&mut rt, 5);
    assert_eq!(answer_of(&rx), None, "nothing stays chosen");
    // An addition being typed as it came up stays an addition, however late it is sent.
    let (mut rt, fid, rx) = question_on_the_card(|rt| type_text(rt, "only with a kitchen"));
    frames(&mut rt, 120);
    press(&mut rt, Key::Enter);
    frames(&mut rt, 5);
    assert_eq!(answer_of(&rx), None);
    assert_eq!(rt.state.b.task_mut(fid).unwrap().added, ["only with a kitchen"]);
    assert!(card_open(&rt.state) && rt.state.visible_toast().is_some_and(|t| t.message.contains("still waits")));
    // So do words from the bar.
    press(&mut rt, Key::Escape);
    rt.update(|s, tx| {
        s.open_bar(lointain::state::BarMode::NewTab, tx);
        s.bar.query = rune::TextEdit::new("also check parking");
    });
    frames(&mut rt, 3);
    option_return(&mut rt);
    assert_eq!(answer_of(&rx), None);
    assert_eq!(rt.state.b.task_mut(fid).unwrap().added, ["only with a kitchen", "also check parking"]);
    // A row chosen after words were typed is the choice.
    option_return(&mut rt);
    frames(&mut rt, 120);
    type_text(&mut rt, "hm");
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Enter);
    frames(&mut rt, 5);
    assert_eq!(answer_of(&rx).as_deref(), Some("yes: Yes, book it"));
}

#[test]
fn an_answer_that_lands_under_a_key_stays_and_a_draft_stays_with_its_space() {
    let (mut rt, fid) = running();
    option_return(&mut rt);
    lointain::agent_task::tell(&mut rt.state, fid, Msg::Over(Ok("At 17:45.".into())));
    frames(&mut rt, 1);
    press(&mut rt, Key::Escape);
    frames(&mut rt, 5);
    assert!(!rt.state.bar.open && has_key(&rt, "agent-pill"), "Escape was for the card, not for an answer nobody has read");
    // The same for a press on the pill's corner.
    click(&mut rt, "agent-put-away");
    assert!(has_key(&rt, "agent-pill"));
    frames(&mut rt, 120);
    click(&mut rt, "agent-put-away");
    assert!(!has_key(&rt, "agent-pill"));

    let mut rt = run_scene("agent-pill", STANDARD, |_| {});
    let home = rt.state.b.active_space;
    let work = rt.state.b.spaces.iter().find(|s| s.name == "Work").unwrap().id;
    option_return(&mut rt);
    type_text(&mut rt, "with a kitchen");
    for space in [work, home] {
        rt.update(|s, tx| {
            s.switch_space(space);
            tx.animated();
        });
        frames(&mut rt, 5);
        assert!(!card_open(&rt.state));
    }
    option_return(&mut rt);
    assert_eq!(rt.state.bar.query.text, "with a kitchen");
}

#[test]
fn nothing_that_waits_is_lost_when_it_cannot_start() {
    let (mut rt, fid) = running();
    let space = rt.state.b.active_space;
    rt.state.pills.next.entry(space).or_default().push_back("then the trains".into());
    rt.state.config.agents.ask = false;
    say(&mut rt, fid, Msg::Over(Ok("At 17:45.".into())));
    assert_eq!(rt.state.pills.next[&space], ["then the trains"], "switched off, it waits");
    rt.state.config.agents.ask = true;
    frames(&mut rt, 5);
    assert_eq!(tasks(&rt.state).iter().filter(|t| t.1).count(), 1);

    // Words it never heard that cannot be asked either are said not to have been.
    let (mut rt, fid) = running();
    rt.update(|s, _| assert!(lointain::agent_task::add(s, fid, "and on Monday?")));
    rt.state.config.agents.ask = false;
    say(&mut rt, fid, Msg::Over(Ok("At 17:45.".into())));
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Your agent was done before it heard “and on Monday?”"));

    // Long additions the agent never heard are the next turn whole, not cut to one request's length.
    let (mut rt, fid) = running();
    let (one, two) = ("a".repeat(1_500), "b".repeat(1_500));
    rt.update(|s, _| assert!(lointain::agent_task::add(s, fid, &one) && lointain::agent_task::add(s, fid, &two)));
    say(&mut rt, fid, Msg::Over(Ok("At 17:45.".into())));
    let prompt = &rt.state.tasks.handed.last().unwrap().1;
    // (What was said before is in it too, above the request.)
    let request = prompt.rsplit("Current request: ").next().unwrap();
    assert!(request.contains(&one) && request.contains(&two));
}

// ---- Tabs ---------------------------------------------------------------------------------------

#[test]
fn its_tabs_are_in_its_folder_and_the_person_s_own_wear_its_mark_while_it_uses_them() {
    let (mut rt, fid) = running();
    let mine = rt.state.b.current().active.unwrap();
    let t = token(&mut rt, fid);
    let list = as_agent(&mut rt, &t, FolderCmd::Tabs).data.unwrap();
    assert!(list["tabs"].as_array().unwrap().iter().any(|x| x["id"] == mine.0), "it may use the pages open here");
    let id = TabId(as_agent(&mut rt, &t, FolderCmd::Open { url: "https://ferry.example/".into() }).data.unwrap()["id"].as_u64().unwrap());
    assert_eq!(rt.state.b.current().folder(fid).unwrap().tabs, [id]);
    assert_eq!(rt.state.b.current().active, Some(mine), "the person keeps their tab");

    let mark = |rt: &Runtime<State>, id: TabId| has_key(rt, &format!("tab-agent-{}", id.0));
    let other = rt.state.b.current().tabs.iter().copied().find(|t| *t != mine).unwrap();
    rt.update(|s, tx| {
        lointain::agent_rows::note(s, fid, other, Verb::Read, tx.clock());
        tx.animated();
    });
    frames(&mut rt, 5);
    assert!(mark(&rt, other) && !mark(&rt, id), "where it is now");
    assert!(rt.state.b.current().tabs.contains(&other), "and it stays where it was");
    say(&mut rt, fid, Msg::Over(Ok("At 17:45.".into())));
    assert!(!mark(&rt, other));
    assert!(!rt.state.b.current().folder(fid).unwrap().open, "over, its folder closes");
}

// ---- Endings ------------------------------------------------------------------------------------

#[test]
fn the_pill_grows_with_the_answer_and_opens_for_a_follow_up() {
    let (mut rt, fid) = running();
    click(&mut rt, "agent-put-away");
    let answer = "The last ferry leaves at 17:45. Sailings:\n- 09:10\n\u{202e}- 17:45";
    lointain::agent_task::tell(&mut rt.state, fid, Msg::Over(Ok(answer.into())));
    frames(&mut rt, 5);
    // A press already on its way does not close it unread.
    click(&mut rt, "agent-put-away");
    frames(&mut rt, 120);
    // Minimized or not, it is there to read at once, and the keys stay where they were.
    assert!(has_key(&rt, "agent-pill") && !rt.state.bar.open);
    assert_eq!(texts_in(&rt, "agent-answer"), ["The last ferry leaves at 17:45."]);
    assert_eq!(texts_in(&rt, "agent-answer-rest"), ["Sailings:\n•  09:10\n•  17:45"]);
    assert!(rt.state.visible_toast().is_none(), "said once");
    // Its folder does not say it again.
    let space = rt.state.b.active_space;
    rt.update(|s, tx| {
        s.b.set_folder_open(space, fid, true).unwrap();
        tx.animated();
    });
    frames(&mut rt, 30);
    assert!(!in_folder(&rt, fid).iter().any(|t| t.contains("17:45")));
    option_return(&mut rt);
    assert_eq!(texts_in(&rt, "agent-answer"), ["The last ferry leaves at 17:45."]);
    assert_eq!(texts_in(&rt, "agent-answer-rest"), ["Sailings:\n•  09:10\n•  17:45"], "a list's dashes read as points");
    send_key(&mut rt, cmd('c').key.clone(), cmd('c').mods);
    frames(&mut rt, 3);
    assert!(rt.state.visible_toast().is_some_and(|t| t.message == "Answer copied") && card_open(&rt.state));
    assert_eq!(lointain::agent_task::answer_text(rt.state.b.task_mut(fid).unwrap()), "The last ferry leaves at 17:45. Sailings:\n- 09:10\n- 17:45", "what Copy takes");
    type_text(&mut rt, "And Monday?");
    press(&mut rt, Key::Enter);
    frames(&mut rt, 5);
    assert!(!rt.state.bar.open && tasks(&rt.state) == [(fid, true)], "the same folder goes on");
    let prompt = &rt.state.tasks.handed.last().unwrap().1;
    assert!(prompt.contains("17:45") && prompt.contains("And Monday?"));

    // Its folder's menu brings it back to the card. Closed, both are gone: the folder is on the shelf.
    say(&mut rt, fid, Msg::Over(Ok("At 18:10.".into())));
    from_menu(&mut rt, fid, "Read answer");
    assert_eq!(texts_in(&rt, "agent-answer"), ["At 18:10."]);
    assert!(card_open(&rt.state));
    press(&mut rt, Key::Escape);
    frames(&mut rt, 5);
    assert!(!has_key(&rt, "agent-pill") && !has_key(&rt, "agent-minimized"));
    assert!(rt.state.b.current().folder(fid).is_none() && rt.state.b.archived_folders.last().is_some_and(|a| a.folder.task.is_some()));
    assert!(rt.state.visible_toast().is_some_and(|t| t.message.starts_with("Let go of")), "with an Undo");
}

#[test]
fn closing_an_answer_takes_its_folder_and_leaves_what_the_person_is_looking_at() {
    let mut rt = run_scene("agent-pill-answered", STANDARD, |_| {});
    frames(&mut rt, 120);
    let fid = tasks(&rt.state)[0].0;
    let theirs = rt.state.b.current().tabs.clone();
    let seen = rt.state.b.current().folder(fid).unwrap().tabs[1];
    rt.update(|s, tx| {
        s.select(seen);
        tx.animated();
    });
    frames(&mut rt, 5);
    click(&mut rt, "agent-put-away");
    let sp = rt.state.b.current();
    assert_eq!((sp.active, sp.folder(fid).is_none()), (Some(seen), true));
    assert_eq!(sp.tabs, [theirs, vec![seen]].concat(), "under their own, as one of them");
    assert_eq!(rt.state.b.archived_folders.last().unwrap().folder.tabs.len(), 3);
    // One they kept is theirs.
    let mut rt = run_scene("agent-pill-answered", STANDARD, |_| {});
    frames(&mut rt, 120);
    rt.update(|s, _| s.convert_folder(fid, Section::Kept));
    frames(&mut rt, 5);
    click(&mut rt, "agent-put-away");
    assert!(rt.state.b.current().folder(fid).is_some());
}

#[test]
fn an_agent_s_tabs_never_take_the_person_s_numbers() {
    let mut rt = run_scene("agent-pill", STANDARD, |_| {});
    let sp = rt.state.b.current();
    let f = sp.agent_folders().next().unwrap();
    assert!(f.open && f.tabs.len() == 4);
    let mine: Vec<TabId> = sp.pinned.iter().chain(&sp.tabs).copied().collect();
    assert_eq!(rt.state.numbered_slots(), mine);
    // Under their tabs, and still a stop for next and previous tab.
    assert_eq!(rt.state.visible_ordered(), [mine.clone(), f.tabs.clone()].concat());
    let (last, folder) = (rect_of(&rt, &format!("tab-{}", mine.last().unwrap().0)).unwrap(), rect_of(&rt, &format!("folder-{}", f.id.0)).unwrap());
    assert!(folder[1] >= last[1] + last[3]);
    send_key(&mut rt, cmd('9').key.clone(), cmd('9').mods);
    frames(&mut rt, 5);
    assert_eq!(rt.state.b.current().active, mine.last().copied());
}

#[test]
fn looking_at_a_source_keeps_the_answer_and_long_words_are_never_cut() {
    let mut rt = run_scene("agent-pill-answered", STANDARD, |_| {});
    frames(&mut rt, 120);
    option_return(&mut rt);
    frames(&mut rt, 120);
    type_text(&mut rt, "and the kitchen?");
    let CardRow::Tab(third) = rows(&rt.state)[2] else { panic!() };
    send_key(&mut rt, cmd('3').key.clone(), cmd('3').mods);
    frames(&mut rt, 5);
    assert_eq!(rt.state.b.current().active, Some(third));
    assert!(has_key(&rt, "agent-pill"), "the answer is still there");
    option_return(&mut rt);
    assert_eq!(rt.state.bar.query.text, "and the kitchen?");

    // A follow-up past the limit is not sent, and stays to be shortened: its end may matter most.
    let long = format!("{}Do not buy anything.", "Compare the ferries. ".repeat(100));
    rt.state.bar.query = rune::TextEdit::new(&long);
    rt.state.bar.query.focused = true;
    press(&mut rt, Key::Enter);
    frames(&mut rt, 5);
    assert_eq!(rt.state.bar.query.text, long);
    assert!(tasks(&rt.state).iter().all(|t| !t.1) && rt.state.visible_toast().is_some_and(|t| t.message.starts_with("That is too long")));
    // The notice is over the card, not behind it.
    let (card, notice) = (rect_of(&rt, "agent-card").unwrap(), rect_of(&rt, "notice").unwrap());
    assert!(notice[1] + notice[3] <= card[1], "{notice:?} {card:?}");
}

#[test]
fn return_on_a_failure_mends_it_and_what_waits_can_be_taken_back() {
    let (mut rt, fid) = running();
    say(&mut rt, fid, Msg::Over(Err((Outcome::Offline, None))));
    option_return(&mut rt);
    press(&mut rt, Key::Enter);
    frames(&mut rt, 5);
    assert_eq!(tasks(&rt.state), [(fid, true)], "Run again");

    let space = rt.state.b.active_space;
    rt.state.pills.next.entry(space).or_default().extend(["the trains".to_string(), "the bus".to_string()]);
    option_return(&mut rt);
    assert_eq!(texts_in(&rt, "agent-next"), ["Next: “the trains” and 1 more"]);
    click(&mut rt, "agent-next-drop");
    assert_eq!(rt.state.pills.next[&space], ["the bus"]);
    assert_eq!(tasks(&rt.state), [(fid, true)], "the work goes on");
}

#[test]
fn a_question_or_a_failure_in_another_space_is_said_until_it_is_seen() {
    let (mut rt, fid) = running();
    let home = rt.state.b.active_space;
    let go = |rt: &mut Runtime<State>, space| {
        rt.update(|s, tx| {
            s.switch_space(space);
            tx.animated();
        });
        frames(rt, 5);
    };
    let work = rt.state.b.spaces.iter().find(|s| s.name == "Work").unwrap().id;
    go(&mut rt, work);
    let rx = question(&mut rt, fid, "Book the 17:45?");
    frames(&mut rt, 1200);
    assert!(rt.state.visible_toast().is_some_and(|t| t.message.contains("has a question")), "it blocks the agent: it does not go by itself");
    assert!(!has_key(&rt, "agent-pill"), "not a card over this Space's page");
    assert!(lointain::agent_rows::space_asks(&rt.state, home));
    go(&mut rt, home);
    frames(&mut rt, 120);
    assert!(rt.state.visible_toast().is_none(), "seen, its pill says it");
    click(&mut rt, "agent-yes");
    assert!(answer_of(&rx).is_some());

    go(&mut rt, work);
    say(&mut rt, fid, Msg::Over(Err((Outcome::Offline, None))));
    frames(&mut rt, 1200);
    assert!(rt.state.visible_toast().is_some_and(|t| t.message.contains("(Personal)")));
    go(&mut rt, home);
    assert!(rt.state.visible_toast().is_none() && has_key(&rt, "agent-failed"));
}

#[test]
fn an_answer_from_another_space_is_a_notice_that_goes_there() {
    let (mut rt, fid) = running();
    let home = rt.state.b.active_space;
    let work = rt.state.b.spaces.iter().find(|s| s.name == "Work").unwrap().id;
    rt.update(|s, tx| {
        s.switch_space(work);
        tx.animated();
    });
    say(&mut rt, fid, Msg::Over(Ok("At 17:45.".into())));
    let toast = rt.state.visible_toast().cloned().unwrap();
    assert_eq!(toast.message, "Your agent: “At 17:45.” (Personal)");
    frames(&mut rt, 900);
    assert!(rt.state.visible_toast().is_some(), "it stays until it is seen");
    rt.update(|s, tx| lointain::agent_task::open_answer(s, fid, tx));
    frames(&mut rt, 5);
    assert_eq!(rt.state.b.active_space, home);
    assert!(card_open(&rt.state) && rt.state.visible_toast().is_none());
}

#[test]
fn each_ending_says_what_happened_and_the_one_thing_to_do() {
    for (outcome, fix) in [
        (Outcome::NotInstalled, Some("agent-install")),
        (Outcome::NotSignedIn, Some("agent-signin")),
        (Outcome::PlanLimit, None),
        (Outcome::Offline, None),
        (Outcome::Unlocked, None),
        (Outcome::Crashed, None),
    ] {
        let (mut rt, fid) = running();
        click(&mut rt, "agent-put-away");
        say(&mut rt, fid, Msg::Over(Err((outcome, None))));
        assert_eq!(tasks(&rt.state), [(fid, false)], "{outcome:?}");
        assert!(!rt.state.runs.owns(fid), "{outcome:?}");
        assert_eq!(texts_in(&rt, "agent-failed"), [outcome.line()], "{outcome:?}: minimized or not");
        assert!(["agent-install", "agent-signin"].into_iter().all(|k| has_key(&rt, k) == (Some(k) == fix)), "{outcome:?}");
        click(&mut rt, "agent-again");
        assert_eq!(tasks(&rt.state), [(fid, true)], "{outcome:?}");
        assert_eq!(rt.state.tasks.handed.last().unwrap(), &(fid, TASK.to_string()), "{outcome:?}");
    }
}

/// Picks `row` in the menu of folder `fid`.
fn from_menu(rt: &mut Runtime<State>, fid: FolderId, row: &str) {
    rt.update(|s, _| s.open_folder_menu_at(fid, lointain::tab_menu::Section::Root, [10.0, 330.0, 232.0, 34.0], format!("folder-{}", fid.0), false));
    frames(rt, 30);
    let r = rt.elements().into_iter().find(|e| !e.exiting && e.text.as_deref() == Some(row)).unwrap_or_else(|| panic!("no {row} in the menu")).rect;
    click_point(rt, r[0] + 4.0, r[1] + r[3] / 2.0);
    frames(rt, 5);
}

/// The words drawn in folder `fid`.
fn in_folder(rt: &Runtime<State>, fid: FolderId) -> Vec<String> {
    texts_in(rt, &format!("folder-block-{}", fid.0))
}

#[test]
fn stop_ends_the_run_at_once_and_its_folders_menu_runs_it_again() {
    let (mut rt, fid) = running();
    option_return(&mut rt);
    click(&mut rt, "agent-stop");
    assert_eq!(tasks(&rt.state), [(fid, false)]);
    assert!(!rt.state.runs.owns(fid) && !rt.state.bar.open, "its token reaches nothing");
    assert!(!has_key(&rt, "agent-pill"));
    assert!(rt.state.visible_toast().is_some_and(|t| t.message.starts_with("Stopped. Its tabs are in “Find the last")));
    let space = rt.state.b.active_space;
    rt.state.b.set_folder_open(space, fid, true).unwrap();
    frames(&mut rt, 120);
    from_menu(&mut rt, fid, "Run again");
    assert_eq!(tasks(&rt.state), [(fid, true)]);
    assert!(has_key(&rt, "agent-pill"));
}

#[test]
fn signing_in_hands_over_to_claude_code_s_own_login_and_keeps_the_task() {
    let (mut rt, fid) = running();
    say(&mut rt, fid, Msg::Over(Err((Outcome::NotSignedIn, None))));
    click(&mut rt, "agent-signin");
    let script = rt.state.tasks.sign_in.clone().expect("a script, and no Terminal in a test");
    let text = std::fs::read_to_string(&script).unwrap();
    assert!(text.contains(" auth login\n"), "{text}");
    let _ = std::fs::remove_dir_all(script.parent().unwrap());
    assert_eq!(rt.state.b.task_mut(fid).unwrap().words, TASK, "the task is kept");
    assert!(has_key(&rt, "agent-again"), "for once they are signed in");
}

#[test]
fn an_agent_that_gave_up_is_not_checked_off_and_can_run_again() {
    let (mut rt, fid) = running();
    let t = token(&mut rt, fid);
    assert!(as_agent(&mut rt, &t, FolderCmd::StopWith { result: "I could not do it: the site needs a login.".into() }).ok);
    frames(&mut rt, 120);
    assert_eq!(texts_in(&rt, "agent-failed"), [Outcome::Failed.line()]);
    assert!(texts_in(&rt, "agent-pill").contains(&"“I could not do it: the site needs a login.”".to_string()));
    assert!(has_key(&rt, "agent-again"));
}

#[test]
fn return_on_the_card_runs_a_failed_task_again() {
    let mut rt = run_scene("agent-card-failed", STANDARD, |_| {});
    frames(&mut rt, 120);
    let fid = tasks(&rt.state)[0].0;
    press(&mut rt, Key::Enter);
    frames(&mut rt, 5);
    assert_eq!(tasks(&rt.state), [(fid, true)], "Return does what its one button does");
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
fn a_task_works_for_at_most_its_limit() {
    let (mut rt, fid) = running();
    for _ in 0..200 {
        rt.frame(5.0);
    }
    assert_eq!(tasks(&rt.state), [(fid, false)]);
    assert_eq!(rt.state.b.task_mut(fid).unwrap().outcome, Some(Outcome::TimedOut));
}

#[test]
fn clicking_the_pill_or_follow_up_field_opens_it_and_answers_can_collapse_to_a_pill() {
    // Working pill has no Open button; clicking the pill itself opens the card.
    let (mut rt, fid) = running();
    assert!(!has_key(&rt, "agent-open") && has_key(&rt, "agent-pill"));
    click(&mut rt, "agent-line");
    assert!(card_open(&rt.state) && !has_key(&rt, "agent-pill"));
    press(&mut rt, Key::Escape);
    frames(&mut rt, 5);
    assert!(!card_open(&rt.state) && has_key(&rt, "agent-pill"));

    // Finished answer has a follow-up field instead of Open, and can collapse to a pill and expand.
    say(&mut rt, fid, Msg::Over(Ok("The last ferry leaves at 17:45.".into())));
    assert!(has_key(&rt, "agent-answer") && has_key(&rt, "agent-follow-up") && !has_key(&rt, "agent-open"));
    assert!(!rt.state.bar.open, "the keys stay on the page until clicked");

    // Collapse to a one-line pill, expand back, then open by clicking the follow-up box.
    click(&mut rt, "agent-collapse");
    assert!(has_key(&rt, "agent-pill") && !has_key(&rt, "agent-answer") && !has_key(&rt, "agent-follow-up"));
    assert_eq!(texts_in(&rt, "agent-line"), ["The last ferry leaves at 17:45."]);
    click(&mut rt, "agent-line");
    assert!(has_key(&rt, "agent-answer") && has_key(&rt, "agent-follow-up") && !card_open(&rt.state));

    // Clicking the follow-up field focuses the interactive card and lets the person type right away.
    click(&mut rt, "agent-follow-up");
    assert!(card_open(&rt.state));
    // Collapse also works from the interactive card.
    click(&mut rt, "agent-collapse");
    assert!(!card_open(&rt.state) && has_key(&rt, "agent-pill") && !has_key(&rt, "agent-answer"));
    // Closing the collapsed pill ends the run.
    click(&mut rt, "agent-put-away");
    assert!(!has_key(&rt, "agent-pill") && !has_key(&rt, "agent-minimized"));
    assert!(rt.state.b.current().folder(fid).is_none());

    // Direct follow-up flow: click follow-up box, type, Return.
    let (mut rt, fid) = running();
    say(&mut rt, fid, Msg::Over(Ok("At 17:45.".into())));
    click(&mut rt, "agent-follow-up");
    type_text(&mut rt, "And Monday?");
    press(&mut rt, Key::Enter);
    frames(&mut rt, 5);
    assert!(!rt.state.bar.open && tasks(&rt.state) == [(fid, true)]);
    assert!(rt.state.tasks.handed.last().unwrap().1.contains("And Monday?"));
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
