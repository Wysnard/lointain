//! The pages an agent's run works in, as the engine is told (`Host::RunTabs`): they save nothing
//! while the run goes, nor after it until the person has looked at them, the tabs they open
//! count too, and the agent hears of a refused download once. What Chromium then does with the
//! list is live (`scripts/check-live.sh`, run 17); the person's own answers are in
//! `ui_flows/ask_agent.rs`.

use std::cell::RefCell;

use lointain::ipc;
use lointain::state::State;
use lointain_core::TabId;
use lointain_core::cli::{FolderCmd, IpcRequest, IpcResponse, RunToken};
use lointain_engine::Event;
use lointain_engine::seam::{Host, Replay};
use rune::Runtime;

use crate::{app, settle};

fn ask(rt: &mut Runtime<State>, req: IpcRequest) -> IpcResponse {
    let out = RefCell::new(None);
    rt.update(|s, tx| *out.borrow_mut() = ipc::answer_now(s, tx, req).0);
    out.into_inner().expect("answered at once")
}

fn as_run(rt: &mut Runtime<State>, token: &RunToken, cmd: FolderCmd) -> serde_json::Value {
    let resp = ask(rt, IpcRequest::AsAgent { token: token.clone(), req: Box::new(IpcRequest::Folder { cmd }) });
    assert!(resp.ok, "{:?}", resp.error);
    resp.data.unwrap_or_default()
}

/// The pages the engine was last told a run left for the person to take over.
fn left(replay: &RefCell<Replay>) -> Vec<u64> {
    let r = replay.borrow();
    r.host.iter().rev().find_map(|h| if let Host::RunLeft(t) = h { Some(t.clone()) } else { None }).unwrap_or_default()
}

/// The list the engine was last given.
fn told(replay: &RefCell<Replay>) -> Vec<u64> {
    let r = replay.borrow();
    r.host.iter().rev().find_map(|h| if let Host::RunTabs(t) = h { Some(t.clone()) } else { None }).unwrap_or_default()
}

#[test]
fn a_run_s_pages_and_the_ones_they_open_save_nothing_until_the_person_looks_after_it() {
    let (mut rt, replay) = app(vec![]);
    rt.update(|s, tx| {
        let sp = s.b.active_space;
        let id = s.b.new_tab(sp, "https://mine.example/").unwrap();
        s.run(lointain_core::commands::Action::ZoomReset, tx);
        let _ = s.b.select_tab(id);
    });
    settle(&mut rt);
    let mine = rt.state.b.current().active.unwrap();
    assert_eq!(told(&replay), Vec::<u64>::new(), "with no run there is nothing to tell");

    let made = ask(&mut rt, IpcRequest::Folder { cmd: FolderCmd::New { name: "Times".into(), agent: Some("claude".into()), space: None, kept: false } });
    let token = RunToken::from(made.data.unwrap()["token"].as_str().unwrap());
    let opened = as_run(&mut rt, &token, FolderCmd::Open { url: "https://ferries.example/".into() })["id"].as_u64().unwrap();
    assert_eq!(told(&replay), [opened], "before its page loads");

    // Its page opens a tab: the run's too.
    replay.borrow_mut().deliver(Event::OpenTab { from: opened, url: "https://ferries.example/sunday".into(), foreground: true, private: false });
    settle(&mut rt);
    let listed = told(&replay);
    assert_eq!(listed.len(), 2, "{listed:?}");
    let second = *listed.iter().find(|&&t| t != opened).unwrap();
    assert_eq!(rt.state.b.current().active, Some(mine), "the person keeps their tab");

    // A refused download is the run's to hear of, once; one of the person's tabs is not.
    replay.borrow_mut().deliver(Event::DownloadRefused { tab: opened });
    replay.borrow_mut().deliver(Event::DownloadRefused { tab: mine.0 });
    settle(&mut rt);
    let refused = |v: &serde_json::Value| v["tabs"].as_array().unwrap().iter().filter(|t| t["download_refused"] == true).map(|t| t["id"].as_u64().unwrap()).collect::<Vec<_>>();
    assert_eq!(refused(&as_run(&mut rt, &token, FolderCmd::Tabs)), [opened]);
    assert_eq!(refused(&as_run(&mut rt, &token, FolderCmd::Tabs)), Vec::<u64>::new(), "once");

    // The person looks at one while the run goes: still the run's.
    rt.update(|s, _| s.select(TabId(opened)));
    settle(&mut rt);
    assert_eq!(told(&replay).len(), 2);
    rt.update(|s, _| s.select(mine));
    settle(&mut rt);

    // Over: what nobody has looked at since still saves nothing (a page can ask later).
    as_run(&mut rt, &token, FolderCmd::DoneWith { result: "17:45".into() });
    settle(&mut rt);
    assert_eq!(told(&replay).len(), 2);
    // Looked at, it is the person's.
    rt.update(|s, _| s.select(TabId(second)));
    settle(&mut rt);
    assert_eq!(told(&replay), [opened]);
    assert_eq!(left(&replay), [second], "saves nothing until the person touches it");
    rt.update(|s, _| s.select(TabId(opened)));
    settle(&mut rt);
    assert_eq!(told(&replay), Vec::<u64>::new());
    let mut both = [opened, second];
    both.sort_unstable();
    assert_eq!(left(&replay), both);
    rt.update(|s, _| s.close(TabId(second)));
    settle(&mut rt);
    assert_eq!(left(&replay), [opened]);
}

#[test]
fn a_closed_run_page_leaves_the_list() {
    let (mut rt, replay) = app(vec![]);
    let made = ask(&mut rt, IpcRequest::Folder { cmd: FolderCmd::New { name: "Times".into(), agent: Some("claude".into()), space: None, kept: false } });
    let token = RunToken::from(made.data.unwrap()["token"].as_str().unwrap());
    let opened = as_run(&mut rt, &token, FolderCmd::Open { url: "https://ferries.example/".into() })["id"].as_u64().unwrap();
    rt.update(|s, _| s.close(TabId(opened)));
    settle(&mut rt);
    assert_eq!(told(&replay), Vec::<u64>::new());
}
