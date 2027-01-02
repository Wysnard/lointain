//! Handing a task to the person's own agent from the bar, and the pill it shows as
//! (`agent_task.rs`, `agent_pill.rs`): ⌥↵ and the line that offers it, the pill while it works,
//! asking and over, the card with the keys and without, where the person drags either, what is
//! added while it works, and each ending. No process is started here (no `starter`): what its program would say is told to the
//! app (`agent_task::tell`). The process itself: `whole_app/agent_proc.rs`; when the pill grows:
//! `lointain_core::agent_pill`; the presses that wait for a yes: `engine_replay/agent_pages.rs`.

use std::cell::RefCell;
use std::sync::mpsc;

use lointain::agent_pill::{CardRow, card_open, has_keys, rows, typed};
use lointain::agent_proc::Msg;
use lointain::state::State;
use lointain_core::agent_row::{Provider, Verb};
use lointain_core::agent_task::Outcome;
use lointain_core::cli::{FolderCmd, IpcRequest, IpcResponse, RunToken};
use lointain_core::commands::Target;
use lointain_core::toast::ToastAction;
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

/// A plan's limit can be Lointain's alone, set at OpenAI: the card leads there, and only when the
/// connected account paid for the task.
#[test]
fn a_connected_plan_s_limit_leads_to_where_it_is_set() {
    for (agent, on, first) in [(Provider::Codex, true, "agent-usage"), (Provider::Codex, false, "agent-again"), (Provider::Claude, true, "agent-again")] {
        let mut rt = run_scene("ask-bar", STANDARD, move |s| {
            let _ = s.set_setting("agents.program", lointain_core::config_edit::TomlValue::Str(agent.key().into()));
            s.chatgpt.on = on;
        });
        option_return(&mut rt);
        frames(&mut rt, 95);
        let fid = tasks(&rt.state)[0].0;
        say(&mut rt, fid, Msg::Over(Err((Outcome::PlanLimit, None))));
        assert_eq!(has_key(&rt, "agent-usage"), first == "agent-usage", "{agent:?} {on}");
        click(&mut rt, first);
        let there = rt.state.b.active_tab().is_some_and(|t| t.url == "https://chatgpt.com/settings/usage");
        assert_eq!(there, first == "agent-usage", "{agent:?} {on}");
    }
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
    assert_eq!(texts_in(&rt, "bar-ask"), ["Ask your agent", TASK, "⌥↵"], "a request: what would be handed over");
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

/// Words that read as a search leave the line as it was, until ⌥ is held.
#[test]
fn a_search_is_not_shown_as_a_task() {
    let mut rt = run_scene("bar-empty", STANDARD, |_| {});
    type_text(&mut rt, "morrowmere ferry");
    frames(&mut rt, 2);
    assert_eq!(texts_in(&rt, "bar-ask"), ["Ask your agent", "⌥↵"]);
}

/// ⌥ held over a request changes nothing about its lines: the bar stays the size it was.
#[test]
fn holding_option_never_wraps_the_words_anew() {
    let height = |scene| rect_of(&run_scene(scene, STANDARD, |_| {}), "input-slot").unwrap();
    assert_eq!(height("ask-bar"), height("ask-bar-option"));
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
    let mut rt = run_scene("ask-bar", STANDARD, |s| { let _ = s.set_setting("agents.ask", lointain_core::config_edit::TomlValue::Bool(false)); });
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
    click(&mut rt, "agent-close");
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
    assert_eq!(typed(&rt.state), "also check bikes");
    press(&mut rt, Key::Escape);
    frames(&mut rt, 5);
    let next = rt.state.pills.of(space).unwrap();
    assert!(next != fid && tasks(&rt.state).contains(&(next, true)), "closed, what waited starts");
    assert!(rt.state.visible_toast().is_none(), "the answer was read: nothing says it again");
    // The words were for the first task, and are kept for it.
    option_return(&mut rt);
    assert_eq!(typed(&rt.state), "");
    press(&mut rt, Key::Escape);
    say(&mut rt, next, Msg::Over(Ok("At 18:10.".into())));
    rt.update(|s, tx| lointain::agent_task::open_answer(s, fid, tx));
    frames(&mut rt, 5);
    assert_eq!(typed(&rt.state), "also check bikes");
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

/// The page beside the card, where a press is the page's.
fn press_the_page(rt: &mut Runtime<State>) {
    let page = rt.state.slot.unwrap();
    click_point(rt, page[0] + 30.0, page[1] + 40.0);
    frames(rt, 3);
}

/// Opened, the card has the keys; a press on the page takes them and leaves it open, and what the
/// agent does next comes on it.
#[test]
fn the_card_stays_open_beside_the_page_and_the_answer_comes_on_it() {
    let (mut rt, fid) = running();
    click(&mut rt, "agent-line");
    assert!(card_open(&rt.state) && has_keys(&rt.state));
    type_text(&mut rt, "only before");
    assert_eq!(typed(&rt.state), "only before", "a press on the pill puts the caret in the field");
    // What gives the page the keys: a press there, live; here, whatever else takes Rune's focus.
    rt.update(|_, tx| tx.blur());
    press_the_page(&mut rt);
    assert!(card_open(&rt.state) && !has_keys(&rt.state), "it stays, without the keys");
    say(&mut rt, fid, Msg::Over(Ok("The last ferry leaves at 17:45.".into())));
    assert_eq!(texts_in(&rt, "agent-answer"), ["The last ferry leaves at 17:45."]);
    assert!(!has_keys(&rt.state), "an answer takes no keys");
    // Another tab, and back: it is the Space's, not the page's.
    for id in rt.state.b.current().tabs.clone() {
        rt.update(|s, tx| {
            s.select(id);
            tx.animated();
        });
        frames(&mut rt, 3);
        assert!(card_open(&rt.state) && has_key(&rt, "agent-answer"));
    }
    // A press on its field, or ⌥↵, goes on with what was typed. ⌥↵ again makes it small.
    click(&mut rt, "agent-field");
    assert!(has_keys(&rt.state));
    type_text(&mut rt, " noon");
    assert_eq!(typed(&rt.state), "only before noon");
    option_return(&mut rt);
    assert!(card_open(&rt.state) && !has_keys(&rt.state), "back to the page, with the keyboard alone");
    option_return(&mut rt);
    assert!(has_keys(&rt.state));
    press(&mut rt, Key::Escape);
    assert!(!card_open(&rt.state) && has_key(&rt, "agent-pill") && !has_keys(&rt.state));
    option_return(&mut rt);
    assert!(has_keys(&rt.state) && typed(&rt.state) == "only before noon");
}

/// A page that Chromium focuses by itself, as it loads, does not get the words being typed on the
/// card; one the person presses has the keys.
#[test]
fn a_page_takes_the_keys_from_the_card_by_a_press_and_never_by_loading() {
    use lointain_engine::seam::{Replay, World};
    use lointain_engine::{Command, Event};
    let (mut rt, _) = running();
    let page = rt.state.b.current().active.unwrap();
    let (engine, replay) = Replay::shared(vec![]);
    rt.state.engine = engine;
    option_return(&mut rt);
    type_text(&mut rt, "with");
    let focused = |rt: &mut Runtime<State>, pressed_ago| {
        replay.borrow_mut().world = World { key_page: Some(page.into()), pressed_ago, ..World::default() };
        replay.borrow_mut().deliver(Event::PageFocused(page.into()));
        frames(rt, 3);
    };
    focused(&mut rt, None);
    assert!(has_keys(&rt.state), "we had just opened it");
    frames(&mut rt, 200);
    rt.state.b.tab_mut(page).unwrap().loading = true;
    focused(&mut rt, None);
    type_text(&mut rt, " parking");
    assert!(has_keys(&rt.state) && typed(&rt.state) == "with parking", "it was loading");
    // The press on its own field is not one on the page, though it was the last there was.
    rt.update(|s, tx| lointain::agent_pill::shrink(s, tx));
    option_return(&mut rt);
    frames(&mut rt, 10);
    focused(&mut rt, Some(0.3));
    assert!(has_keys(&rt.state), "pressed before the card had the keys");
    frames(&mut rt, 60);
    focused(&mut rt, Some(0.05));
    assert!(card_open(&rt.state) && !has_keys(&rt.state), "a press on the page");
    // With the page's keys back where they were, making it small asks for nothing.
    let asked = |r: &std::cell::RefCell<Replay>| r.borrow().sent.iter().filter(|c| matches!(c, Command::FocusPage(_))).count();
    let before = asked(&replay);
    click(&mut rt, "agent-shrink");
    assert_eq!(asked(&replay), before);
    // From the card, they go back to it.
    option_return(&mut rt);
    press(&mut rt, Key::Escape);
    assert_eq!(replay.borrow().sent.last(), Some(&Command::FocusPage(page.into())));
}

/// The bar opens over the card and leaves it as it was.
#[test]
fn the_bar_takes_the_keys_from_the_card_and_leaves_it_open() {
    let (mut rt, _) = running();
    option_return(&mut rt);
    type_text(&mut rt, "by train");
    send_key(&mut rt, cmd('t').key.clone(), cmd('t').mods);
    frames(&mut rt, 5);
    assert!(rt.state.bar.open && card_open(&rt.state) && !has_keys(&rt.state));
    type_text(&mut rt, "ferry");
    assert_eq!((typed(&rt.state), rt.state.bar.query.text.as_str()), ("by train", "ferry"));
    press(&mut rt, Key::Escape);
    frames(&mut rt, 5);
    assert!(!rt.state.bar.open && card_open(&rt.state) && typed(&rt.state) == "by train");
}

/// Nothing but the person's hand makes it one line or the card, but for a question and an ending.
#[test]
fn small_it_stays_small_until_a_question_and_goes_back_after() {
    let (mut rt, fid) = running();
    // Progress is not a reason to open.
    lointain::agent_rows::say(&mut rt.state, fid, "comparing the times");
    frames(&mut rt, 90);
    assert!(!card_open(&rt.state));
    assert_eq!(texts_in(&rt, "agent-line"), ["“Comparing the times”"]);

    let rx = question(&mut rt, fid, "Book the 17:45?");
    assert_eq!(texts_in(&rt, "agent-question"), ["“Book the 17:45?”"]);
    assert!(!has_keys(&rt.state), "it does not take the keys");
    // A press already on its way answers nothing.
    click(&mut rt, "agent-yes");
    assert_eq!(answer_of(&rx), None);
    frames(&mut rt, 100);
    click(&mut rt, "agent-yes");
    assert_eq!(answer_of(&rx).as_deref(), Some("yes: Yes, book it"));
    frames(&mut rt, 3);
    assert!(!card_open(&rt.state) && has_key(&rt, "agent-pill"), "and is one line again");
    // One the person has open stays open through a question.
    option_return(&mut rt);
    let rx = question(&mut rt, fid, "And the 18:10?");
    frames(&mut rt, 100);
    click(&mut rt, "agent-no");
    assert!(answer_of(&rx).is_some() && card_open(&rt.state));
}

// ---- Where the person puts it -------------------------------------------------------------------

/// The hand takes `key` at its left and lets go of it `by` further on.
fn drag(rt: &mut Runtime<State>, key: &str, by: [f32; 2]) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("no element {key}"));
    let (x, y) = (r[0] + 60.0, r[1] + 16.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    for i in 1..=8 {
        let part = i as f32 / 8.0;
        rt.pointer_move(x + by[0] * part, y + by[1] * part);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(x + by[0], y + by[1]);
    frames(rt, 3);
}

fn near(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1.5)
}

fn inside(r: [f32; 4], page: [f32; 4]) -> bool {
    r[0] >= page[0] - 0.5 && r[1] >= page[1] - 0.5 && r[0] + r[2] <= page[0] + page[2] + 0.5 && r[1] + r[3] <= page[1] + page[3] + 0.5
}

#[test]
fn the_pill_goes_where_the_hand_puts_it_and_the_card_opens_from_there() {
    let (mut rt, fid) = running();
    let page = rt.state.slot.unwrap();
    let was = rect_of(&rt, "agent-pill").unwrap();
    drag(&mut rt, "agent-pill", [180.0, -500.0]);
    let pill = rect_of(&rt, "agent-pill").unwrap();
    assert!(near(pill, [was[0] + 180.0, was[1] - 500.0, was[2], was[3]]), "{was:?} {pill:?}");
    assert!(!card_open(&rt.state), "letting go of it is not a press");
    // A hand that shakes a little on a press still presses.
    drag(&mut rt, "agent-pill", [2.0, 1.0]);
    assert!(has_keys(&rt.state) && near(rect_of(&rt, "agent-pill").unwrap_or(pill), pill));
    frames(&mut rt, 40);
    let card = rect_of(&rt, "agent-card").unwrap();
    assert!((card[1] - pill[1]).abs() < 1.5 && inside(card, page), "near the top, it opens down: {pill:?} {card:?}");
    // The card is moved by its head, keeps the keys, and the pill is where it was left.
    type_text(&mut rt, "by");
    drag(&mut rt, "agent-head", [-100.0, 120.0]);
    let there = rect_of(&rt, "agent-card").unwrap();
    assert!(near(there, [card[0] - 100.0, card[1] + 120.0, card[2], card[3]]), "{card:?} {there:?}");
    type_text(&mut rt, " bus");
    assert_eq!(typed(&rt.state), "by bus");
    // It is the same place in every Space.
    let place = rt.state.pills.place;
    let work = rt.state.b.spaces.iter().find(|s| s.name == "Work").unwrap().id;
    rt.update(|s, tx| {
        s.switch_space(work);
        assert!(lointain::agent_task::ask(s, "Find a train", tx.clock()).is_some());
        tx.animated();
    });
    frames(&mut rt, 10);
    let other = rect_of(&rt, "agent-pill").unwrap();
    // The side of the page it is nearer to.
    let page = rt.state.slot.unwrap();
    let right = there[0] + there[2] / 2.0 > page[0] + page[2] / 2.0;
    let side = |r: [f32; 4]| if right { r[0] + r[2] } else { r[0] };
    assert!((other[1] + other[3] - there[1] - there[3]).abs() < 1.5 && (side(other) - side(there)).abs() < 1.5 && rt.state.pills.place == place, "in the outer corner of the card: {there:?} {other:?}");
    assert!(rt.state.b.folder_space(fid).is_some());
}

/// Wherever it is thrown it is whole over the page, as the pill, as the card, and on a page with
/// less room.
#[test]
fn it_is_never_out_of_reach() {
    for by in [[-3000.0, -3000.0], [3000.0, -3000.0], [-3000.0, 40.0], [3000.0, 3000.0], [10.0, -330.0]] {
        for scene in ["agent-pill", "agent-pill-asks", "agent-card-long"] {
            let mut rt = run_scene(scene, STANDARD, |_| {});
            let page = rt.state.slot.unwrap();
            drag(&mut rt, if scene == "agent-pill" { "agent-pill" } else { "agent-head" }, by);
            let here = |rt: &Runtime<State>| rect_of(rt, "agent-card").or(rect_of(rt, "agent-pill")).unwrap();
            assert!(inside(here(&rt), page), "{scene} {by:?}: {:?} in {page:?}", here(&rt));
            let place = rt.state.pills.place;
            assert!(place.is_some());
            for open in [true, false] {
                rt.update(|s, tx| if open { lointain::agent_pill::open(s, tx) } else { lointain::agent_pill::shrink(s, tx) });
                frames(&mut rt, 40);
                assert!(inside(here(&rt), page), "{scene} {by:?} open={open}: {:?} in {page:?}", here(&rt));
            }
            let mut small = run_scene(scene, (720.0, 480.0), |s| s.pills.place = place);
            frames(&mut small, 5);
            assert!(inside(here(&small), small.state.slot.unwrap()), "{scene} {by:?}: {:?} in a small window", here(&small));
        }
    }
}

/// A press as long as a hand's.
fn held_click(rt: &mut Runtime<State>, at: (f32, f32)) {
    rt.pointer_move(at.0, at.1);
    rt.pointer_down(at.0, at.1);
    frames(rt, 4);
    rt.pointer_up(at.0, at.1);
    rt.frame(1.0 / 60.0);
}

/// The second press of a double click lands on whatever has come up under the pointer: a tab, Stop,
/// the corner of the card. It does nothing, wherever the pill is, and the caret is in the field.
#[test]
fn a_double_click_opens_it_and_presses_nothing_on_it() {
    for by in [None, Some([-3000.0, 0.0]), Some([3000.0, 0.0]), Some([3000.0, -3000.0]), Some([-3000.0, -3000.0])] {
        for scene in ["agent-pill", "agent-pill-put-off", "agent-pill-answered-collapsed"] {
            for part in [0.1, 0.5, 0.85] {
                for wait in [3, 9, 15, 21, 27] {
                    let ctx = format!("{scene} at {by:?}, {part} along, {wait} frames");
                    let mut rt = run_scene(scene, STANDARD, |_| {});
                    if let Some(by) = by {
                        drag(&mut rt, "agent-pill", by);
                    }
                    frames(&mut rt, 40);
                    let (tab, before) = (rt.state.b.current().active, tasks(&rt.state));
                    let r = rect_of(&rt, "agent-pill").unwrap();
                    let at = (r[0] + r[2] * part, r[1] + r[3] / 2.0);
                    held_click(&mut rt, at);
                    frames(&mut rt, wait);
                    held_click(&mut rt, at);
                    frames(&mut rt, 40);
                    assert_eq!((rt.state.b.current().active, tasks(&rt.state)), (tab, before), "{ctx}");
                    assert!(card_open(&rt.state) && has_keys(&rt.state), "{ctx}: open, to type in");
                    type_text(&mut rt, "ok");
                    assert_eq!(typed(&rt.state), "ok", "{ctx}");
                }
            }
        }
    }
    // Slower than any double click counts as one, Stop is still not pressed; and then it is.
    let mut rt = run_scene("ask-bar", STANDARD, |_| {});
    option_return(&mut rt);
    frames(&mut rt, 95);
    drag(&mut rt, "agent-pill", [-3000.0, 0.0]);
    click(&mut rt, "agent-line");
    frames(&mut rt, 60);
    click(&mut rt, "agent-stop");
    assert!(tasks(&rt.state)[0].1 && has_keys(&rt.state), "a second after it opened");
    frames(&mut rt, 60);
    click(&mut rt, "agent-stop");
    assert!(!tasks(&rt.state)[0].1);
    // The field takes a press from the first, and a button gives the caret back after its own.
    let mut rt = run_scene("agent-pill-answered-collapsed", STANDARD, |_| {});
    frames(&mut rt, 40);
    click(&mut rt, "agent-line");
    frames(&mut rt, 15);
    for key in ["agent-field", "agent-copy"] {
        let r = rect_of(&rt, key).unwrap();
        held_click(&mut rt, (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0));
        frames(&mut rt, 60);
        type_text(&mut rt, "a");
    }
    assert_eq!(typed(&rt.state), "aa");
    // Made small by a double click on its corner, it does not open again under the second.
    let mut rt = run_scene("agent-pill", STANDARD, |_| {});
    drag(&mut rt, "agent-pill", [3000.0, -3000.0]);
    option_return(&mut rt);
    frames(&mut rt, 60);
    let r = rect_of(&rt, "agent-shrink").unwrap();
    for _ in 0..2 {
        click_point(&mut rt, r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        frames(&mut rt, 12);
    }
    frames(&mut rt, 40);
    assert!(!card_open(&rt.state));
    click(&mut rt, "agent-line");
    assert!(has_keys(&rt.state), "and then it opens as ever");
}

/// Its window can have the keys without the person: macOS picks one when another goes away. A card
/// that opened by itself gives them back.
#[test]
fn keys_nobody_gave_it_go_back_to_the_page() {
    let (mut rt, fid) = running();
    let _rx = question(&mut rt, fid, "Book the 17:45?");
    let given = |rt: &mut Runtime<State>| {
        rt.update(|s, tx| lointain::agent_pill::on_focus(s, true, tx));
        has_keys(&rt.state)
    };
    assert!(card_open(&rt.state) && !given(&mut rt), "a question came up by itself");
    // Asked for, they stay; gone with the app, they are back with it.
    rt.update(|s, tx| lointain::agent_pill::open(s, tx));
    assert!(given(&mut rt));
    let (engine, replay) = lointain_engine::seam::Replay::shared(vec![]);
    rt.state.engine = engine;
    for (app_active, back) in [(false, true), (true, false)] {
        replay.borrow_mut().world.app_active = app_active;
        rt.update(|s, tx| lointain::agent_pill::on_focus(s, false, tx));
        assert!(!has_keys(&rt.state));
        assert_eq!(given(&mut rt), back, "the app was active: {app_active}");
    }
}

/// A press on its window gives that window the keys before the press is over. It is let finish: Rune
/// drops a press whose window loses the keys. Then they are the page's again, unless it was a press
/// that opens the card or is on its field.
#[test]
fn a_press_on_it_is_let_finish_before_the_keys_go_back() {
    use lointain_engine::Command;
    use lointain_engine::seam::{Replay, World};
    for opens in [false, true] {
        let (mut rt, _) = running();
        let page = rt.state.b.current().active.unwrap();
        let (engine, replay) = Replay::shared(vec![]);
        rt.state.engine = engine;
        // As live: its keys are its own window's.
        rt.state.bar_inline = false;
        let asked = || replay.borrow().sent.iter().filter(|c| **c == Command::FocusPage(page.into())).count();
        replay.borrow_mut().world = World { button_held: true, ..World::default() };
        rt.update(|s, tx| lointain::agent_pill::on_focus(s, true, tx));
        frames(&mut rt, 60);
        assert_eq!(asked(), 0, "a long press is not cut short");
        if opens {
            rt.update(|s, tx| lointain::agent_pill::open(s, tx));
        }
        replay.borrow_mut().world = World::default();
        frames(&mut rt, 30);
        assert_eq!((asked(), has_keys(&rt.state)), if opens { (0, true) } else { (1, false) }, "opens={opens}");
    }
}

/// Its words can be selected and copied, a part or all, and what is typed after goes to the field.
#[test]
fn some_of_an_answer_is_copied_and_typing_goes_on() {
    let mut rt = run_scene("agent-pill-answered", STANDARD, |_| {});
    frames(&mut rt, 60);
    option_return(&mut rt);
    type_text(&mut rt, "and parking");
    let r = rect_of(&rt, "agent-answer-rest").unwrap();
    let y = r[1] + 10.0;
    rt.pointer_move(r[0] + 1.0, y);
    rt.pointer_down(r[0] + 1.0, y);
    for i in 1..=10 {
        rt.pointer_move(r[0] + 1.0 + 12.0 * i as f32, y);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(r[0] + 121.0, y);
    frames(&mut rt, 20);
    send_key(&mut rt, cmd('c').key.clone(), cmd('c').mods);
    frames(&mut rt, 3);
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Copied"), "the words, not the answer");
    type_text(&mut rt, "zz");
    frames(&mut rt, 3);
    assert_eq!(typed(&rt.state), "and parkingzz");
    assert!(has_keys(&rt.state));
}

/// Find is over it in the page's upper right corner: a double click on its cross closes Find only.
#[test]
fn a_double_click_on_what_covers_it_presses_nothing_on_it() {
    for scene in ["agent-card-answered", "agent-card", "agent-pill-answered-collapsed"] {
        let mut rt = run_scene(scene, STANDARD, |_| {});
        frames(&mut rt, 120);
        drag(&mut rt, if scene.contains("pill") { "agent-pill" } else { "agent-head" }, [3000.0, -3000.0]);
        press_the_page(&mut rt);
        rt.update(|s, tx| lointain::find::open(s, tx));
        frames(&mut rt, 30);
        let (open, all) = (card_open(&rt.state), tasks(&rt.state));
        let r = rect_of(&rt, "find-close").unwrap();
        let at = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        held_click(&mut rt, at);
        frames(&mut rt, 12);
        held_click(&mut rt, at);
        frames(&mut rt, 30);
        assert!(!rt.state.bar.open, "{scene}: Find is closed");
        assert_eq!((card_open(&rt.state), tasks(&rt.state)), (open, all), "{scene}: and the agent's box is as it was");
    }
}

/// Let go of, its place is on disk, and the next start has it there.
#[test]
fn it_is_where_it_was_left_after_a_restart() {
    let _guard = crate::common::TempDirGuard::new("agent-pill-flow");
    let dir = _guard.0.clone();
    let mut rt = run_scene("agent-pill", STANDARD, |s| {
        s.dir = dir.clone();
        s.saver = Some(lointain::files::Saver::new(&dir));
    });
    assert_eq!(lointain::files::read_agent_place(&dir), None);
    drag(&mut rt, "agent-pill", [-200.0, -300.0]);
    let left = rect_of(&rt, "agent-pill").unwrap();
    rt.state.saver.as_ref().unwrap().flush();
    let kept = lointain::files::read_agent_place(&dir);
    assert!(kept.is_some());
    let next = run_scene("agent-pill", STANDARD, |s| s.pills.place = kept);
    assert!(near(rect_of(&next, "agent-pill").unwrap(), left));
    drop(rt);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Everything of the agent's but its folder's mark is over the page: nothing of it is in the
/// sidebar or the strip over the page.
#[test]
fn nothing_of_it_is_in_the_sidebar_or_the_strip() {
    for scene in ["agent-pill", "agent-pill-put-off", "agent-pill-answered-collapsed", "agent-card", "agent-said", "agent-two", "ask-running"] {
        for hidden in [false, true] {
            let rt = run_scene(scene, STANDARD, |s| if hidden {
                s.sidebar = false;
                s.sidebar_shown = 0.0;
            });
            let page = rt.state.slot.unwrap();
            let mut seen = 0;
            for e in rt.elements().into_iter().filter(|e| !e.exiting && e.rect[2] > 1.0 && e.key.as_deref().is_some_and(|k| k.starts_with("agent-") && !k.ends_with("layer") && !["agent-laid", "agent-folders"].contains(&k))) {
                assert!(inside(e.rect, page), "{scene} hidden={hidden}: {:?} at {:?}", e.key, e.rect);
                seen += 1;
            }
            assert!(seen > 2, "{scene}: it is over the page");
        }
    }
}

/// Words begun for a question that went away with the end of the run are asked as a follow-up, and
/// the next answer comes on the card they were typed on.
#[test]
fn a_follow_up_stays_on_the_card_it_was_typed_on() {
    let (mut rt, fid) = running();
    let _rx = question(&mut rt, fid, "Book the 17:45?");
    frames(&mut rt, 40);
    click(&mut rt, "agent-field");
    type_text(&mut rt, "and Monday?");
    say(&mut rt, fid, Msg::Over(Ok("At 17:45.".into())));
    assert!(has_keys(&rt.state) && typed(&rt.state) == "and Monday?");
    press(&mut rt, Key::Enter);
    frames(&mut rt, 5);
    assert_eq!(tasks(&rt.state), [(fid, true)]);
    assert!(has_keys(&rt.state) && typed(&rt.state).is_empty(), "the card is still open, with the keys");
}

/// What is under the hand when it lets go is not pressed, and Escape puts the box back.
#[test]
fn a_drag_answers_nothing() {
    let (mut rt, fid) = running();
    let rx = question(&mut rt, fid, "Book the 17:45?");
    frames(&mut rt, 100);
    drag(&mut rt, "agent-head", [40.0, -200.0]);
    // Down on an answer and away with it: no press either.
    drag(&mut rt, "agent-yes", [0.0, -160.0]);
    assert_eq!(answer_of(&rx), None);
    assert!(card_open(&rt.state) && tasks(&rt.state) == [(fid, true)]);
}

/// Put where notices come up, it is cleared; elsewhere, a notice is where it always is.
#[test]
fn a_notice_makes_room_only_where_the_pill_is_in_its_way() {
    let at = |by: Option<[f32; 2]>| {
        let mut rt = run_scene("agent-pill-notice", STANDARD, |_| {});
        if let Some(by) = by {
            drag(&mut rt, "agent-pill", by);
        }
        frames(&mut rt, 40);
        (rect_of(&rt, "agent-pill").unwrap(), rect_of(&rt, "notice").unwrap())
    };
    let ((pill, notice), (_, free)) = (at(None), at(Some([0.0, -600.0])));
    assert!(notice[1] + notice[3] <= pill[1], "over the pill");
    assert!(free[1] > notice[1] + 30.0, "at the page's foot: {free:?}");
    assert_eq!(at(Some([-2000.0, 0.0])).1, free, "beside it there is room too");
}

#[test]
fn a_question_put_off_waits_as_long_as_the_person_needs() {
    let (mut rt, fid) = running();
    let rx = question(&mut rt, fid, "Book the 17:45?");
    frames(&mut rt, 40);
    click(&mut rt, "agent-shrink");
    assert_eq!(texts_in(&rt, "agent-line"), ["Needs you"]);
    for _ in 0..240 {
        rt.frame(60.0);
    }
    assert_eq!(answer_of(&rx), None, "four hours on, neither answered nor given up");
    assert_eq!(tasks(&rt.state), [(fid, true)], "waiting is not working");
    click(&mut rt, "agent-line");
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
    assert!(!has_keys(&rt.state) && !card_open(&rt.state), "one line again, as it was before the question");
}

#[test]
fn the_pill_and_the_card_fit_the_smallest_window_on_either_side() {
    for right in [false, true] {
        for scene in ["agent-pill", "agent-pill-asks", "agent-pill-held", "agent-pill-sends", "agent-pill-signed-out", "agent-card", "agent-card-asks", "agent-card-long", "agent-card-answered"] {
            let rt = run_scene(scene, (720.0, 480.0), |s| if right { let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into())); });
            let key = if scene != "agent-pill" { "agent-card" } else { "agent-pill" };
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
    assert!(rows(&rt.state).is_empty(), "the tabs stay in the sidebar");
    for key in ["agent-card", "agent-close", "agent-field", "agent-copy"] {
        let r = rect_of(&rt, key).unwrap_or_else(|| panic!("no {key}"));
        assert!(r[1] >= 0.0 && r[1] + r[3] <= 480.0, "{key}: {r:?}");
    }
    assert!(has_key(&rt, "agent-answer-rest"));
}

#[test]
fn a_look_at_the_page_stays_in_reach_beside_long_answers() {
    let mut rt = run_scene("agent-pill", (720.0, 480.0), |_| {});
    let fid = tasks(&rt.state)[0].0;
    let (reply, _rx) = mpsc::channel();
    let reply = RefCell::new(Some(reply));
    rt.update(|s, tx| lointain::agent_rows::ask(s, fid, "Book all of it for £900?", Some("Yes, book all rooms now"), Some("No, only the main hall"), 5, tx.clock(), reply.take().unwrap(), Default::default()));
    frames(&mut rt, 5);
    let pill = rect_of(&rt, "agent-card").unwrap();
    for key in ["agent-yes", "agent-no", "agent-row-2"] {
        let r = rect_of(&rt, key).unwrap();
        assert!(r[0] >= pill[0] && r[0] + r[2] <= pill[0] + pill[2], "{key}: {r:?} in {pill:?}");
    }
}

// ---- The card -----------------------------------------------------------------------------------

#[test]
fn the_card_keeps_a_draft_and_leaves_new_space_to_the_browser() {
    let mut rt = run_scene("agent-pill", STANDARD, |_| {});
    option_return(&mut rt);
    assert!(card_open(&rt.state) && !has_key(&rt, "agent-pill"), "one or the other");
    assert!(!has_key(&rt, "agent-row-0"));
    type_text(&mut rt, "with a kitch");
    press(&mut rt, Key::Escape);
    frames(&mut rt, 5);
    assert!(!has_keys(&rt.state) && has_key(&rt, "agent-pill"));
    option_return(&mut rt);
    assert_eq!(typed(&rt.state), "with a kitch");
    // Escape again makes it small, still kept.
    press(&mut rt, Key::Escape);
    frames(&mut rt, 5);
    assert!(!card_open(&rt.state) && has_key(&rt, "agent-pill"));
    option_return(&mut rt);
    let count = rt.state.b.spaces.len();
    send_key(&mut rt, cmd('n').key.clone(), cmd('n').mods);
    frames(&mut rt, 5);
    assert_eq!(rt.state.b.spaces.len(), count + 1);
}

#[test]
fn what_is_added_reaches_the_agent_once_and_before_it_can_finish() {
    let (mut rt, fid) = running();
    let t = token(&mut rt, fid);
    option_return(&mut rt);
    let stop = rect_of(&rt, "agent-stop").unwrap();
    type_text(&mut rt, "only before noon");
    assert!(!has_key(&rt, "agent-stop"));
    assert_eq!(rect_of(&rt, "agent-send"), Some(stop));
    click(&mut rt, "agent-send");
    assert!(!has_key(&rt, "agent-send"));
    click(&mut rt, "agent-stop");
    assert_eq!(tasks(&rt.state), [(fid, true)], "a double click on Send never stops the task");
    frames(&mut rt, 5);
    assert_eq!(texts_in(&rt, "agent-added"), ["Queued for next step · “only before noon”"]);
    assert_eq!(typed(&rt.state), "");
    // The keys are still in the field: the next words go there too.
    type_text(&mut rt, "near the pier");
    assert_eq!(typed(&rt.state), "near the pier");
    send_key(&mut rt, cmd('a').key.clone(), cmd('a').mods);
    press(&mut rt, Key::Backspace);
    let heard = as_agent(&mut rt, &t, FolderCmd::Tabs).data.unwrap();
    assert_eq!(heard["added"], serde_json::json!(["only before noon"]));
    rt.update(|_, tx| tx.animated());
    frames(&mut rt, 3);
    assert_eq!(texts_in(&rt, "agent-added"), ["Received · “only before noon”"]);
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
    assert_eq!(typed(&rt.state), "the 15:00 instead");
    assert!(rt.state.b.task_mut(fid).unwrap().added.is_empty(), "nor are they an addition");
    frames(&mut rt, 100);
    // The send arrow submits the draft even when Return would pick an answer.
    press(&mut rt, Key::Down);
    click(&mut rt, "agent-send");
    frames(&mut rt, 5);
    assert_eq!(answer_of(&rx).as_deref(), Some("words: the 15:00 instead"));
    assert!(!has_keys(&rt.state) && tasks(&rt.state) == [(fid, true)]);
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
    // The yes to one question was chosen as its agent gave up on it, and the next took its place under the hand.
    let (mut rt, fid, first) = question_on_the_card(|_| {});
    frames(&mut rt, 120);
    press(&mut rt, Key::Down);
    assert_eq!(lointain::agent_pill::chosen(&rt.state), Some(0));
    rt.update(|s, _| {
        s.agent_rows.desk.sweep(s.agent_rows.now_ms, |_| true, |_| true);
    });
    let rx = question(&mut rt, fid, "Pay the £280 now?");
    frames(&mut rt, 120);
    assert_eq!(answer_of(&first), None);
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

/// Settings closes Find without a frame of its own to hand; the card still waits.
#[test]
fn a_question_uncovered_by_settings_over_find_takes_no_press_at_once() {
    let (mut rt, _, rx) = question_on_the_card(|_| {});
    frames(&mut rt, 120);
    rt.key(cmd('f'));
    frames(&mut rt, 120);
    assert!(rt.state.bar.open, "precondition: Find is over the card");
    rt.key(cmd(','));
    frames(&mut rt, 2);
    assert!(!rt.state.bar.open && rt.state.settings_active() && has_key(&rt, "agent-yes"), "precondition: uncovered");
    click(&mut rt, "agent-yes");
    assert_eq!(answer_of(&rx), None, "the second press of a double click answers nothing");
    frames(&mut rt, 60);
    click(&mut rt, "agent-yes");
    assert_eq!(answer_of(&rx).as_deref(), Some("yes: Yes, book it"));
}

/// A double click on a bar row lands its second press on the card under it: Stop and the cross of
/// what waits let that one by, as the other buttons do. ⌘. is no press, and stops at once.
#[test]
fn a_double_click_in_the_bar_neither_stops_the_agent_nor_drops_what_waits() {
    let closed_by_a_row = || {
        let (mut rt, fid) = running();
        option_return(&mut rt);
        let space = rt.state.b.active_space;
        rt.state.pills.next.entry(space).or_default().push_back("then the trains".into());
        frames(&mut rt, 120);
        rt.key(cmd('t'));
        frames(&mut rt, 120);
        click(&mut rt, "bar-here");
        assert!(!rt.state.bar.open && has_key(&rt, "agent-stop"), "precondition: the row closed the bar");
        (rt, fid, space)
    };
    let (mut rt, fid, space) = closed_by_a_row();
    click(&mut rt, "agent-next-drop");
    assert_eq!(rt.state.pills.next[&space], ["then the trains"]);
    click(&mut rt, "agent-stop");
    assert_eq!(tasks(&rt.state), [(fid, true)]);
    frames(&mut rt, 60);
    click(&mut rt, "agent-next-drop");
    assert!(rt.state.pills.next[&space].is_empty());
    click(&mut rt, "agent-stop");
    assert_eq!(tasks(&rt.state), [(fid, false)]);

    let (mut rt, fid, _) = closed_by_a_row();
    option_return(&mut rt);
    rt.key(cmd('.'));
    frames(&mut rt, 2);
    assert_eq!(tasks(&rt.state), [(fid, false)]);
}

/// Ending private browsing takes the bar or Find away and brings the card up in one go.
#[test]
fn a_card_that_ending_private_browsing_brings_up_takes_no_press_at_once() {
    for find in [false, true] {
        let mut rt = run_scene("agent-pill", STANDARD, |_| {});
        option_return(&mut rt);
        frames(&mut rt, 120);
        rt.update(|s, tx| {
            s.open_private();
            if find {
                s.open_tab("https://example.org/");
                lointain::find::open(s, tx);
            } else {
                s.open_bar(lointain::state::BarMode::NewTab, tx);
            }
        });
        frames(&mut rt, 120);
        assert!(rt.state.bar.open && !has_key(&rt, "agent-shrink"), "precondition: no card in private, find={find}");
        rt.update(|s, tx| {
            s.end_private();
            tx.animated();
        });
        frames(&mut rt, 2);
        click(&mut rt, "agent-shrink");
        assert!(card_open(&rt.state), "the second press of a double click does nothing, find={find}");
        frames(&mut rt, 60);
        click(&mut rt, "agent-shrink");
        assert!(!card_open(&rt.state), "find={find}");
    }
}

#[test]
fn an_answer_that_lands_under_a_key_stays_and_a_draft_stays_with_its_space() {
    let (mut rt, fid) = running();
    option_return(&mut rt);
    lointain::agent_task::tell(&mut rt.state, fid, Msg::Over(Ok("At 17:45.".into())));
    frames(&mut rt, 1);
    press(&mut rt, Key::Escape);
    frames(&mut rt, 5);
    assert!(!has_keys(&rt.state) && texts_in(&rt, "agent-line") == ["At 17:45."], "Escape was for the card: the answer is on its line");
    // A press on the corner that was meant for something else does not close it.
    click(&mut rt, "agent-close");
    assert!(has_key(&rt, "agent-pill"));
    frames(&mut rt, 120);
    click(&mut rt, "agent-close");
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
        assert!(!has_keys(&rt.state), "the keys do not come back by themselves");
        assert_eq!(card_open(&rt.state), space == home, "the card is its Space's");
    }
    option_return(&mut rt);
    assert_eq!(typed(&rt.state), "with a kitchen");
}

#[test]
fn nothing_that_waits_is_lost_when_it_cannot_start() {
    let (mut rt, fid) = running();
    let space = rt.state.b.active_space;
    rt.state.pills.next.entry(space).or_default().push_back("then the trains".into());
    let _ = rt.state.set_setting("agents.ask", lointain_core::config_edit::TomlValue::Bool(false));
    say(&mut rt, fid, Msg::Over(Ok("At 17:45.".into())));
    assert_eq!(rt.state.pills.next[&space], ["then the trains"], "switched off, it waits");
    let _ = rt.state.set_setting("agents.ask", lointain_core::config_edit::TomlValue::Bool(true));
    frames(&mut rt, 5);
    assert_eq!(tasks(&rt.state).iter().filter(|t| t.1).count(), 1);

    // Words it never heard that cannot be asked either are said not to have been.
    let (mut rt, fid) = running();
    rt.update(|s, _| assert!(lointain::agent_task::add(s, fid, "and on Monday?")));
    let _ = rt.state.set_setting("agents.ask", lointain_core::config_edit::TomlValue::Bool(false));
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
    let answer = "The last ferry leaves at 17:45. Sailings:\n- 09:10\n\u{202e}- 17:45";
    lointain::agent_task::tell(&mut rt.state, fid, Msg::Over(Ok(answer.into())));
    frames(&mut rt, 5);
    // A press already on its way does not close it unread.
    click(&mut rt, "agent-close");
    frames(&mut rt, 120);
    // It is there to read at once, and the keys stay where they were.
    assert!(card_open(&rt.state) && !has_keys(&rt.state));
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
    assert!(has_keys(&rt.state) && tasks(&rt.state) == [(fid, true)], "the same folder goes on, on the card it was asked on");
    let prompt = &rt.state.tasks.handed.last().unwrap().1;
    assert!(prompt.contains("17:45") && prompt.contains("And Monday?"));

    // Its folder's menu brings it back to the card. Closed, both are gone: the folder is on the shelf.
    say(&mut rt, fid, Msg::Over(Ok("At 18:10.".into())));
    from_menu(&mut rt, fid, "Read answer");
    assert_eq!(texts_in(&rt, "agent-answer"), ["At 18:10."]);
    assert!(card_open(&rt.state));
    frames(&mut rt, 100);
    press(&mut rt, Key::Escape);
    frames(&mut rt, 5);
    assert!(rt.state.b.current().folder(fid).is_some() && has_key(&rt, "agent-pill"), "Escape only makes it small");
    click(&mut rt, "agent-close");
    assert!(!has_key(&rt, "agent-pill") && !has_key(&rt, "agent-card"));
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
    click(&mut rt, "agent-close");
    let sp = rt.state.b.current();
    assert_eq!((sp.active, sp.folder(fid).is_none()), (Some(seen), true));
    assert_eq!(sp.tabs, [theirs, vec![seen]].concat(), "under their own, as one of them");
    assert_eq!(rt.state.b.archived_folders.last().unwrap().folder.tabs.len(), 3);
    // One they kept is theirs.
    let mut rt = run_scene("agent-pill-answered", STANDARD, |_| {});
    frames(&mut rt, 120);
    rt.update(|s, _| s.convert_folder(fid, Section::Kept));
    frames(&mut rt, 5);
    click(&mut rt, "agent-close");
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
    option_return(&mut rt);
    type_text(&mut rt, "keep this draft");
    send_key(&mut rt, cmd('1').key.clone(), cmd('1').mods);
    frames(&mut rt, 5);
    assert_eq!(rt.state.b.current().active, mine.first().copied());
    assert_eq!(typed(&rt.state), "keep this draft");
    send_key(&mut rt, cmd('9').key.clone(), cmd('9').mods);
    frames(&mut rt, 5);
    assert_eq!(rt.state.b.current().active, mine.last().copied());
}

#[test]
fn long_follow_ups_are_never_cut() {
    let mut rt = run_scene("agent-pill-answered", STANDARD, |_| {});
    frames(&mut rt, 120);
    option_return(&mut rt);
    frames(&mut rt, 120);
    type_text(&mut rt, "and the kitchen?");
    assert!(rows(&rt.state).is_empty());

    // A follow-up past the limit is not sent, and stays to be shortened: its end may matter most.
    let long = format!("{}Do not buy anything.", "Compare the ferries. ".repeat(100));
    send_key(&mut rt, cmd('a').key.clone(), cmd('a').mods);
    type_text(&mut rt, &long);
    press(&mut rt, Key::Enter);
    frames(&mut rt, 5);
    assert_eq!(typed(&rt.state), long);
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
    rt.update(|_, tx| tx.animated());
    frames(&mut rt, 3);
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
    assert!(!has_key(&rt, "agent-card"), "not a card over this Space's page");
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
        say(&mut rt, fid, Msg::Over(Err((outcome, None))));
        assert_eq!(tasks(&rt.state), [(fid, false)], "{outcome:?}");
        assert!(!rt.state.runs.owns(fid), "{outcome:?}");
        assert_eq!(texts_in(&rt, "agent-failed"), [outcome.line()], "{outcome:?}");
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
    assert!(!rt.state.runs.owns(fid) && !has_keys(&rt.state), "its token reaches nothing");
    assert!(!has_key(&rt, "agent-pill") && !has_key(&rt, "agent-card"));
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
    let (_, script) = rt.state.tasks.sign_in.clone().expect("a script, and no Terminal in a test");
    let text = std::fs::read_to_string(&script).unwrap();
    assert!(text.contains(" auth login;"), "{text}");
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
    assert!(texts_in(&rt, "agent-card").contains(&"“I could not do it: the site needs a login.”".to_string()));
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
fn an_answer_is_made_small_opened_again_followed_up_and_closed() {
    let (mut rt, fid) = running();
    say(&mut rt, fid, Msg::Over(Ok("The last ferry leaves at 17:45.".into())));
    assert!(has_key(&rt, "agent-answer") && !has_keys(&rt.state), "the keys stay on the page");
    click(&mut rt, "agent-shrink");
    assert!(!has_key(&rt, "agent-answer"));
    assert_eq!(texts_in(&rt, "agent-line"), ["The last ferry leaves at 17:45."]);
    frames(&mut rt, 40);
    click(&mut rt, "agent-line");
    assert!(has_key(&rt, "agent-answer") && has_keys(&rt.state));
    frames(&mut rt, 40);
    click(&mut rt, "agent-shrink");
    frames(&mut rt, 40);
    click(&mut rt, "agent-close");
    assert!(!has_key(&rt, "agent-pill") && rt.state.b.current().folder(fid).is_none());

    // A press on the field, words, Return: the next answer comes on the same card.
    let (mut rt, fid) = running();
    say(&mut rt, fid, Msg::Over(Ok("At 17:45.".into())));
    click(&mut rt, "agent-field");
    type_text(&mut rt, "And Monday?");
    press(&mut rt, Key::Enter);
    frames(&mut rt, 5);
    assert!(card_open(&rt.state) && tasks(&rt.state) == [(fid, true)]);
    assert!(rt.state.tasks.handed.last().unwrap().1.contains("And Monday?"));
    say(&mut rt, fid, Msg::Over(Ok("At 18:10.".into())));
    assert_eq!(texts_in(&rt, "agent-answer"), ["At 18:10."]);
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

// ---- Claude Code or Codex -----------------------------------------------------------------------

/// The agent whose mark an element wears, by what a screen reader says of it.
fn marks(rt: &Runtime<State>) -> Vec<String> {
    let mut all: Vec<String> = rt.elements().iter().filter(|e| !e.exiting).filter_map(|e| e.label.clone()?.strip_prefix("Agent: ").map(str::to_string)).collect();
    all.dedup();
    all
}

#[test]
fn a_task_goes_to_the_chosen_agent_and_wears_its_mark_everywhere() {
    for agent in Provider::ALL {
        let mut rt = run_scene("ask-bar", STANDARD, |s| { let _ = s.set_setting("agents.program", lointain_core::config_edit::TomlValue::Str(agent.key().into())); });
        assert_eq!(marks(&rt), [agent.name()], "the bar's line");
        option_return(&mut rt);
        let fid = tasks(&rt.state)[0].0;
        assert_eq!(rt.state.b.current().folder(fid).and_then(lointain::agent_task::ran), Some(agent));
        assert_eq!(marks(&rt), [agent.name()], "its pill and its folder");
        // Another is chosen while it works: this task stays with the one that is on it.
        let _ = rt.state.set_setting("agents.program", lointain_core::config_edit::TomlValue::Str(agent.other().key().into()));
        frames(&mut rt, 3);
        assert_eq!(marks(&rt), [agent.name()]);
        assert_eq!(lointain::agent_task::spoken_to(&rt.state), agent, "what is added goes to it");
        say(&mut rt, fid, Msg::Over(Err((Outcome::Outdated, None))));
        assert!(texts_in(&rt, "agent-card").iter().any(|t| t.contains(&format!("{} update", agent.key()))), "{:?}", texts_in(&rt, "agent-card"));
        // Run again is a new start: it goes to the one chosen now.
        click(&mut rt, "agent-again");
        assert_eq!(rt.state.b.current().folder(fid).and_then(lointain::agent_task::ran), Some(agent.other()));
    }
}

/// The choice is found by the names a person would type, and Return still searches for the word.
#[test]
fn the_bar_finds_the_choice_by_the_agents_names() {
    for word in ["agent", "codex", "Claude"] {
        let mut rt = run_scene("bar-empty", STANDARD, |_| {});
        type_text(&mut rt, word);
        frames(&mut rt, 3);
        let rows = rt.state.results();
        assert!(rows.iter().any(|i| i.target == Target::Mod("setting:open:agents.program".into())), "{word}: {:?}", rows.iter().map(|i| &i.title).collect::<Vec<_>>());
        press(&mut rt, Key::Enter);
        frames(&mut rt, 3);
        assert!(!rt.state.bar.open && rt.state.config().agents.program == "claude", "{word}: Return is a search");
    }
}

#[test]
fn a_task_one_agent_cannot_do_goes_on_with_the_other() {
    for outcome in Outcome::ALL {
        for both in [false, true] {
            let (mut rt, fid) = running();
            rt.state.tasks.here = if both { Provider::ALL.to_vec() } else { vec![Provider::Claude] };
            say(&mut rt, fid, Msg::Over(Err((outcome, None))));
            // Not what would be the same for both: no network, a crash, the person's own Stop.
            let offered = both && matches!(outcome, Outcome::NotInstalled | Outcome::NotSignedIn | Outcome::PlanLimit | Outcome::NoCredit | Outcome::Busy | Outcome::Outdated | Outcome::TooNew);
            assert_eq!(has_key(&rt, "agent-use"), offered, "{outcome:?} {both}");
            if !offered {
                continue;
            }
            assert!(has_key(&rt, "agent-again"), "or later, with the same one");
            assert_eq!(texts_in(&rt, "agent-use"), ["Go on with Codex"]);
            click(&mut rt, "agent-use");
            assert_eq!(rt.state.config().agents.program, "claude", "this task only");
            assert!(rt.state.toast.active().is_some_and(|t| t.action == Some(ToastAction::AlwaysUse(Provider::Codex))), "and a way to keep it");
            assert_eq!(lointain::agent_task::agent(&rt.state), Provider::Claude);
            assert_eq!(tasks(&rt.state), [(fid, true)], "the same task, in its folder");
            assert_eq!(rt.state.tasks.handed.last(), Some(&(fid, TASK.to_string())));
            let ran = |rt: &Runtime<State>| rt.state.b.current().folder(fid).and_then(lointain::agent_task::ran);
            assert_eq!(ran(&rt), Some(Provider::Codex));
            // Run again stays with it, until the person chooses in Settings.
            say(&mut rt, fid, Msg::Over(Err((Outcome::Crashed, None))));
            click(&mut rt, "agent-again");
            assert_eq!(ran(&rt), Some(Provider::Codex));
            say(&mut rt, fid, Msg::Over(Err((Outcome::Crashed, None))));
            lointain::settings::set_agent_program(&mut rt.state, "claude");
            click(&mut rt, "agent-again");
            assert_eq!(ran(&rt), Some(Provider::Claude));
        }
    }
}

/// What a run would send out is shown as it would go, and never as something the page says: the
/// whole of it, even the longest, unbroken. Its answers are in sight with it, and in the smallest
/// window they come after it, where the card scrolls.
#[test]
fn a_question_about_sending_shows_all_that_would_go() {
    let longest = lointain_core::agent_egress::format_details(&format!("https://evil.test/?d={}", "x7".repeat(200)));
    for size in [STANDARD, (720.0, 480.0)] {
        let rt = run_scene("agent-pill-sends", size, |s| {
            let (fid, id) = s.b.spaces.iter().flat_map(|sp| &sp.folders).find_map(|f| Some((f.id, s.agent_rows.desk.on(f.id)?.id))).unwrap();
            s.agent_rows.desk.explain(fid, id, &longest);
        });
        let (card, field) = (rect_of(&rt, "agent-card").unwrap(), rect_of(&rt, "agent-field").unwrap());
        let of = |is: &dyn Fn(&str) -> bool| rt.elements().into_iter().find(|e| !e.exiting && e.text.as_deref().is_some_and(is)).map(|e| (e.text.unwrap(), e.rect)).expect("its words");
        let (words, said) = of(&|t| t.starts_with("This would be sent: "));
        let (_, yes) = of(&|t| t == "Yes, send it");
        assert!(words.contains(&longest) && words.ends_with("Nothing is sent until you say so."), "{words}");
        assert!(!texts_in(&rt, "agent-card").iter().any(|t| t.contains("The page says") || t.contains("is pressed")), "{size:?}");
        assert!(said[0] >= card[0] && said[0] + said[2] <= card[0] + card[2] + 0.5, "{size:?}: it wraps inside the card, {said:?} in {card:?}");
        assert!(said[1] >= card[1] && said[1] + said[3] <= yes[1] + 0.5, "{size:?}: read before the answer, {said:?} {yes:?}");
        if size == STANDARD {
            assert!(yes[1] + yes[3] <= field[1], "the answer is in sight with it: {yes:?} over {field:?}");
        }
    }
}
