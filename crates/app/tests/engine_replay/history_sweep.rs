use super::*;
use lointain::history_sweep::HistorySweeps;
use lointain_core::history::{ClearRange, EPOCH_TIMESTAMP_MIN};
use lointain_core::history_sweep::PAGE_URL;
use lointain_engine::SWEEPER;

// ---- clearing Chromium's own copy of the history (`history_sweep.rs`) ----------------------------

const PAGE: &str = "https://a.example/";

/// The app running, one page in its history, and on disk a jar that was opened (1), one that
/// never was (2) and one let go (3).
fn live(tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (mut rt, replay) = app_with(vec![Step::Got(Event::Ready)], World::default(), |s| {
        for (jar, opened) in [(1, true), (2, false), (3, true)] {
            let dir = s.dir.join(format!("Profile/Jar-{jar}"));
            std::fs::create_dir_all(&dir).unwrap();
            if opened {
                std::fs::write(dir.join("History"), "").unwrap();
            }
        }
        s.jar_map.drop_jar(3);
        lointain_core::session::visit(&mut s.history, PAGE, "A", EPOCH_TIMESTAMP_MIN, 10);
        tweak(s);
    });
    settle(&mut rt);
    (rt, replay)
}

/// What the app asked of the sweeping page: the jar it opened in, the script it ran, its close.
fn asked(replay: &RefCell<Replay>) -> Vec<String> {
    replay
        .borrow()
        .sent
        .iter()
        .filter_map(|c| match c {
            Command::CreateTab { tab: SWEEPER, url, jar } => {
                assert_eq!(url, PAGE_URL);
                Some(format!("open {jar}"))
            }
            Command::Cdp { tab: SWEEPER, params, .. } => Some(params.clone()),
            Command::CloseTab(SWEEPER) => Some("close".into()),
            _ => None,
        })
        .collect()
}

/// Chromium loads the page in the next profile, answers its script with `value`, and closes it.
fn answer(rt: &mut Runtime<State>, replay: &RefCell<Replay>, value: &str) {
    let tell = |rt: &mut Runtime<State>, e: Event| {
        replay.borrow_mut().deliver(e);
        settle(rt);
    };
    tell(rt, Event::Loading { tab: SWEEPER, loading: false, back: false, forward: false, secure: false });
    let id = replay.borrow().sent.iter().rev().find_map(|c| if let Command::Cdp { id, tab: SWEEPER, .. } = c { Some(*id) } else { None }).expect("the script runs once the page loaded");
    tell(rt, Event::CdpResult { id, tab: SWEEPER, ok: true, result: format!(r#"{{"result":{{"value":"{value}"}}}}"#) });
    tell(rt, Event::Closed(SWEEPER));
}

fn let_undo_go(rt: &mut Runtime<State>) {
    for _ in 0..8 {
        rt.frame(1.0);
    }
    assert!(rt.state.visible_toast().is_none(), "Undo's time is up");
}

fn left(rt: &Runtime<State>) -> bool {
    rt.state.dir.join("history-sweep.json").exists()
}

/// Clearing waits for its Undo, then goes through every profile that has a history, one after
/// another, opened this session or not; the note of it on disk goes last.
#[test]
fn a_cleared_history_goes_from_every_profile_once_undo_is_gone() {
    let (mut rt, replay) = live(|_| {});
    rt.update(|s, _| s.clear_history(ClearRange::All, vec![PAGE.into()]));
    settle(&mut rt);
    assert!(asked(&replay).is_empty(), "nothing goes while Undo can bring it back");
    assert!(left(&rt), "but it is written down: a quit now leaves it for the next start");
    let_undo_go(&mut rt);
    assert_eq!(asked(&replay), ["open 1"], "one profile at a time");
    answer(&mut rt, &replay, "swept");
    assert!(left(&rt), "not done yet");
    answer(&mut rt, &replay, "swept");
    let asked = asked(&replay);
    assert_eq!((asked.len(), asked[0].as_str(), asked[2].as_str(), asked[3].as_str(), asked[5].as_str()), (6, "open 1", "close", "open 0", "close"));
    assert!(asked[1].contains("deleteRange") && asked[1] == asked[4], "the same for each: {asked:?}");
    assert!(!left(&rt) && rt.state.history_sweeps.is_empty());
}

#[test]
fn undo_leaves_chromiums_copy_alone() {
    let (mut rt, replay) = live(|_| {});
    rt.update(|s, _| s.remove_history_urls(vec![PAGE.into()]));
    settle(&mut rt);
    click_key(&mut rt, "toast-action");
    let_undo_go(&mut rt);
    assert_eq!(rt.state.history.len(), 1);
    assert!(asked(&replay).is_empty() && !left(&rt));
}

/// Quit with Undo still on offer: the next start does it, and a page a second removal took over
/// from does not wait for the second one's Undo.
#[test]
fn a_quit_leaves_the_rest_to_the_next_start_and_a_newer_removal_ends_the_wait() {
    let (mut rt, replay) = live(|s| {
        std::fs::write(s.dir.join("history-sweep.json"), r#"[{"urls":["https://before-quit.example/"]}]"#).unwrap();
        s.history_sweeps = HistorySweeps::read(&s.dir);
    });
    answer(&mut rt, &replay, "swept");
    answer(&mut rt, &replay, "swept");
    assert!(asked(&replay)[1].contains("https://before-quit.example/") && !left(&rt));

    rt.update(|s, _| {
        lointain_core::session::visit(&mut s.history, "https://b.example/", "B", EPOCH_TIMESTAMP_MIN, 10);
        s.remove_history_urls(vec![PAGE.into()]);
        s.remove_history_urls(vec!["https://b.example/".into()]);
    });
    settle(&mut rt);
    answer(&mut rt, &replay, "swept");
    answer(&mut rt, &replay, "swept");
    let script = asked(&replay)[7].clone();
    assert!(script.contains(PAGE) && !script.contains("b.example"), "only the first is past its Undo: {script}");
    assert!(left(&rt), "the second still waits");
}

/// A profile that cannot be cleared stops neither the others nor a later try, and is said.
#[test]
fn a_profile_that_fails_is_said_and_kept_for_the_next_start() {
    let (mut rt, replay) = live(|_| {});
    rt.update(|s, _| s.remove_history_urls(vec![PAGE.into()]));
    let_undo_go(&mut rt);
    answer(&mut rt, &replay, "");
    answer(&mut rt, &replay, "swept");
    assert_eq!(asked(&replay).iter().filter(|a| a.starts_with("open")).count(), 2, "the other profile is still cleared, and nothing loops");
    assert!(left(&rt), "kept for the next start");
    assert!(rt.state.visible_toast().is_some_and(|t| t.message.contains("could not be deleted")));
}
