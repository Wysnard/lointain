//! Tests for the `lointain` CLI: live IPC handlers against `State` + `Replay`, config/theme/
//! extensions/mods/install-cli subprocesses, and Unix socket IPC round-trips.

use std::path::PathBuf;
use std::process::Command;

use lointain::ipc;
use lointain::state::State;
use lointain_core::Browser;
use lointain_core::cli::{FolderCmd, FolderInfo, IpcRequest, SpaceInfo, StatusInfo, TabInfo};
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_engine::seam::Replay;
use rune::{App, Env, Runtime};

fn make_app() -> Runtime<State> {
    let (engine, _replay) = Replay::shared(vec![]);
    let dir = std::env::temp_dir().join(format!("lointain-cli-ipc-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = State::with(
        dir,
        Config::default(),
        Theme::default_theme(),
        Browser::first_run(&Config::default().spaces),
        vec![],
        Default::default(),
        engine,
    );
    s.set_keymap(Default::default());
    s.bar_inline = true;
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt
}

fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lointain-cli-home-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn lointain_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_lointain"))
}

/// An agent's run through the CLI: a Regular folder of its own, reached only with the run's
/// token; tabs opened into it out of the person's way, handed back, then kept by the person; a
/// second run let go; colour and listing.
#[test]
fn an_agent_run_fills_a_folder_hands_it_back_and_the_person_keeps_or_lets_it_go() {
    let mut rt = make_app();
    let mut tx = rune::Tx::default();
    let mut folder = |rt: &mut Runtime<State>, cmd: FolderCmd| ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Folder { cmd });
    let open = IpcRequest::Open { url: "https://mine.example".into(), space: None, private: false, background: false };
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut rune::Tx::default(), open);
    let mine: TabInfo = serde_json::from_value(resp.data.unwrap()).unwrap();

    let (resp, changed) = folder(&mut rt, FolderCmd::New { name: "Flights".into(), agent: Some("claude".into()), space: None, kept: false });
    assert!(resp.ok && changed, "{resp:?}");
    let data = resp.data.unwrap();
    let token = data["token"].as_str().expect("a run token").to_string();
    assert_eq!(token.len(), 64);
    let f: FolderInfo = serde_json::from_value(data).unwrap();
    assert_eq!((f.section.as_str(), f.agent.as_deref(), f.done), ("regular", Some("claude"), false));

    let mut opened = vec![];
    for url in ["https://air.example/a", "https://air.example/b"] {
        let resp = agent(&mut rt, &token, IpcRequest::Folder { cmd: FolderCmd::Open { url: url.into() } });
        assert!(resp.ok, "{resp:?}");
        opened.push(serde_json::from_value::<TabInfo>(resp.data.unwrap()).unwrap().id);
    }
    assert_eq!(rt.state.b.current().active.map(|t| t.0), Some(mine.id), "the person's tab stays selected");
    let in_folder = &rt.state.b.current().folder(lointain_core::FolderId(f.id)).unwrap().tabs;
    assert_eq!(in_folder.iter().map(|t| t.0).collect::<Vec<_>>(), opened);
    let listed = agent(&mut rt, &token, IpcRequest::Folder { cmd: FolderCmd::Tabs }).data.unwrap();
    assert_eq!(listed["tabs"].as_array().unwrap().len(), 2);

    let resp = agent(&mut rt, &token, IpcRequest::Folder { cmd: FolderCmd::Done });
    let done: FolderInfo = serde_json::from_value(resp.data.unwrap()).unwrap();
    assert!(done.done && done.tabs.len() == 2);

    let (resp, _) = folder(&mut rt, FolderCmd::Color { folder: "Flights".into(), color: "sand".into() });
    assert_eq!(serde_json::from_value::<FolderInfo>(resp.data.unwrap()).unwrap().color.as_deref(), Some("Sand"));
    let (resp, _) = folder(&mut rt, FolderCmd::Color { folder: "Flights".into(), color: "chartreuse-ish".into() });
    assert!(!resp.ok);
    // The colour survives a save; the token never reaches it.
    let saved = serde_json::to_string(&lointain_core::session::save(&rt.state.b)).unwrap();
    let sand = lointain_core::theme::space_palette_index("sand").unwrap();
    assert!(saved.contains(&format!("\"hue\":{sand}")));
    assert!(!saved.contains(&token), "a run token is never saved");

    let (resp, _) = folder(&mut rt, FolderCmd::Keep { folder: "Flights".into() });
    let kept: FolderInfo = serde_json::from_value(resp.data.unwrap()).unwrap();
    assert_eq!((kept.section.as_str(), kept.agent), ("kept", None));

    let (resp, _) = folder(&mut rt, FolderCmd::New { name: "Hotels".into(), agent: Some("codex".into()), space: None, kept: false });
    let h_token = resp.data.unwrap()["token"].as_str().unwrap().to_string();
    let resp = agent(&mut rt, &h_token, IpcRequest::Folder { cmd: FolderCmd::Open { url: "hotel.example".into() } });
    let ht: TabInfo = serde_json::from_value(resp.data.unwrap()).unwrap();
    assert_eq!(ht.url, "https://hotel.example");
    let (resp, _) = folder(&mut rt, FolderCmd::LetGo { folder: "Hotels".into() });
    assert!(resp.ok);
    assert!(rt.state.b.tab(lointain_core::TabId(ht.id)).is_none());
    let resp = agent(&mut rt, &h_token, IpcRequest::Folder { cmd: FolderCmd::Tabs });
    assert_eq!(resp.error.as_deref(), Some(lointain_core::agent_run::REFUSED), "a let-go run's token stops working");

    let (resp, _) = folder(&mut rt, FolderCmd::List { space: None });
    let list: Vec<FolderInfo> = serde_json::from_value(resp.data.unwrap()).unwrap();
    assert_eq!(list.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Flights"]);
    // Review round 1: no-ops refuse, names stay in this space, ids need not be guessed, the
    // folder archive is listed, restored and forgotten.
    let (resp, _) = folder(&mut rt, FolderCmd::Keep { folder: "Flights".into() });
    assert!(!resp.ok, "already kept: {resp:?}");
    let n = rt.state.b.current().folders.len();
    let (resp, _) = folder(&mut rt, FolderCmd::LetGo { folder: "Flights".into() });
    let archived = resp.data.unwrap()["archived"].as_u64().expect("archive id");
    assert_eq!(rt.state.b.current().folders.len(), n - 1);
    let (resp, _) = folder(&mut rt, FolderCmd::Shelf);
    let list = resp.data.unwrap();
    assert_eq!((&list[0]["name"], &list[1]["name"]), (&"Hotels".into(), &"Flights".into()), "a regular folder let go waits there too");
    let (resp, _) = folder(&mut rt, FolderCmd::Restore { archive: archived });
    let back: FolderInfo = serde_json::from_value(resp.data.unwrap()).unwrap();
    assert_eq!((back.name.as_str(), back.tabs.len()), ("Flights", 2));
    let (resp, _) = folder(&mut rt, FolderCmd::LetGo { folder: "Flights".into() });
    let archived = resp.data.unwrap()["archived"].as_u64().unwrap();
    let (resp, _) = folder(&mut rt, FolderCmd::Delete { archive: archived });
    assert!(resp.ok && rt.state.b.archived_folders.iter().map(|a| a.folder.name.as_str()).eq(["Hotels"]));
    let work = rt.state.b.spaces[1].id;
    rt.state.b.create_folder(work, "Elsewhere", lointain_core::Section::Regular, &[]).unwrap();
    let (resp, _) = folder(&mut rt, FolderCmd::Close { folder: "Elsewhere".into() });
    assert!(!resp.ok, "names resolve in the current space only");
    assert!(rt.state.undo.is_none(), "no Undo taken by the agent's steps");
}

/// An agent that repeats its own token in what it says, asks, offers as an answer or hands back
/// with puts it neither on its row nor in the saved session.
#[test]
fn a_run_that_says_its_own_token_does_not_show_or_save_it() {
    let mut rt = make_app();
    let new = IpcRequest::Folder { cmd: FolderCmd::New { name: "Leaky".into(), agent: Some("claude".into()), space: None, kept: false } };
    let data = ipc::handle_sync_request(&mut rt.state, &mut rune::Tx::default(), new).0.data.unwrap();
    let token = data["token"].as_str().unwrap().to_string();
    let fid = lointain_core::FolderId(data["id"].as_u64().unwrap());
    let words = format!("key {token} end");

    let resp = agent(&mut rt, &token, IpcRequest::Folder { cmd: FolderCmd::Say { words: words.clone() } });
    assert_eq!(resp.data.unwrap()["say"], "key … end");
    assert_eq!(rt.state.runs.log(fid).unwrap().said.as_deref(), Some("key … end"));

    let (reply, _answer) = std::sync::mpsc::channel();
    lointain::agent_rows::ask(&mut rt.state, fid, &words, Some(&words), Some(&words), 60, 0.0, reply, Default::default());
    let q = rt.state.agent_rows.desk.on(fid).expect("the question is open");
    assert_eq!([&q.text, &q.yes, &q.no], ["key … end"; 3]);

    let resp = agent(&mut rt, &token, IpcRequest::Folder { cmd: FolderCmd::DoneWith { result: words } });
    assert_eq!(resp.data.unwrap()["result"], "key … end");
    let saved = serde_json::to_string(&lointain_core::session::save(&rt.state.b)).unwrap();
    assert!(saved.contains("key … end") && !saved.contains(&token), "{saved}");
}

/// Sends `req` as an agent run holding `token`, and returns the app's answer.
fn agent(rt: &mut Runtime<State>, token: &str, req: IpcRequest) -> lointain_core::cli::IpcResponse {
    let wrapped = IpcRequest::AsAgent { token: token.into(), req: Box::new(req) };
    ipc::answer_now(&mut rt.state, &mut rune::Tx::default(), wrapped).0.expect("answered at once")
}

/// The run token's reach: a run acts on its own folder and tabs only. A wrong token, another
/// run's folder, the person's folder, a tab outside the folder and a handed-back token all get
/// the same refusal, which never says whether the folder or tab exists.
#[test]
fn an_agent_token_reaches_only_its_own_folder_and_tabs() {
    let mut rt = make_app();
    let mut tx = rune::Tx::default();
    let refused = Some(lointain_core::agent_run::REFUSED);
    let open = IpcRequest::Open { url: "https://mine.example".into(), space: None, private: false, background: false };
    let mine: TabInfo = serde_json::from_value(ipc::handle_sync_request(&mut rt.state, &mut tx, open).0.data.unwrap()).unwrap();
    let mut new_run = |rt: &mut Runtime<State>, name: &str| {
        let cmd = FolderCmd::New { name: name.into(), agent: Some("claude".into()), space: None, kept: false };
        let data = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Folder { cmd }).0.data.unwrap();
        (data["id"].as_u64().unwrap(), data["token"].as_str().unwrap().to_string())
    };
    let (_, a) = new_run(&mut rt, "A");
    let (_, b) = new_run(&mut rt, "B");
    assert_ne!(a, b, "each run draws its own token");
    let ta: TabInfo = serde_json::from_value(agent(&mut rt, &a, IpcRequest::Folder { cmd: FolderCmd::Open { url: "https://a.example".into() } }).data.unwrap()).unwrap();
    let tb: TabInfo = serde_json::from_value(agent(&mut rt, &b, IpcRequest::Folder { cmd: FolderCmd::Open { url: "https://b.example".into() } }).data.unwrap()).unwrap();
    let eval = |tab: u64| IpcRequest::Eval { tab: Some(tab), expr: "document.title".into() };
    // The person drags a tab of theirs into run A's folder: it stays theirs (final review, m2).
    let theirs = IpcRequest::Open { url: "https://theirs.example".into(), space: None, private: false, background: true };
    let dragged: TabInfo = serde_json::from_value(ipc::handle_sync_request(&mut rt.state, &mut tx, theirs).0.data.unwrap()).unwrap();
    let fa = rt.state.b.current().folder_of(lointain_core::TabId(ta.id)).unwrap().id;
    let sp = rt.state.b.active_space;
    rt.state.b.place_tab_at(lointain_core::TabId(dragged.id), sp, lointain_core::Placement::Folder(fa), 1).unwrap();
    assert!(rt.state.b.current().folder(fa).unwrap().tabs.contains(&lointain_core::TabId(dragged.id)));
    assert_eq!(agent(&mut rt, &a, eval(dragged.id)).error.as_deref(), refused, "a tab the person put in the folder");

    // A wrong token, and one that differs by a single character.
    let wrong = "0".repeat(64);
    assert_eq!(agent(&mut rt, &wrong, IpcRequest::Folder { cmd: FolderCmd::Tabs }).error.as_deref(), refused);
    let mut near = a.clone();
    near.replace_range(63.., if a.ends_with('0') { "1" } else { "0" });
    assert_eq!(agent(&mut rt, &near, IpcRequest::Folder { cmd: FolderCmd::Done }).error.as_deref(), refused);
    // Another run's tab, the person's tab, a tab that does not exist: the same answer.
    assert_eq!(agent(&mut rt, &a, eval(tb.id)).error.as_deref(), refused, "another run's tab");
    assert_eq!(agent(&mut rt, &a, eval(mine.id)).error.as_deref(), refused, "the person's tab");
    assert_eq!(agent(&mut rt, &a, eval(9999)).error.as_deref(), refused, "no such tab");
    let goto = IpcRequest::Goto { tab: Some(mine.id), url: "https://x.example".into(), timeout_ms: 1000 };
    assert_eq!(agent(&mut rt, &a, goto).error.as_deref(), refused);
    assert_eq!(rt.state.b.tab(lointain_core::TabId(mine.id)).unwrap().url, "https://mine.example", "the person's page is untouched");
    // Its own tab is reached (the answer waits on Chromium).
    let (answer, _) = ipc::answer_now(&mut rt.state, &mut tx, IpcRequest::AsAgent { token: a.clone().into(), req: Box::new(eval(ta.id)) });
    assert!(answer.as_ref().is_none_or(|r| r.error.as_deref() != refused), "its own tab: {answer:?}");
    // No person's command, no active-tab page command, no nesting, no Lointain page.
    for req in [
        IpcRequest::Folder { cmd: FolderCmd::LetGo { folder: "A".into() } },
        IpcRequest::Folder { cmd: FolderCmd::List { space: None } },
        IpcRequest::Close { tab: Some(tb.id) },
        IpcRequest::Tabs { space: None, all: true },
        IpcRequest::Eval { tab: None, expr: "1".into() },
        IpcRequest::AsAgent { token: b.clone().into(), req: Box::new(IpcRequest::Folder { cmd: FolderCmd::Done }) },
    ] {
        let resp = agent(&mut rt, &a, req.clone());
        assert!(!resp.ok && resp.error.as_deref() != refused, "{req:?} is out of an agent's reach whatever the token: {resp:?}");
    }
    let settings = agent(&mut rt, &a, IpcRequest::Folder { cmd: FolderCmd::Open { url: "lointain://settings".into() } });
    assert!(!settings.ok, "an agent opens web pages only");
    // The person's own steps never take a run's commands, with or without a token.
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Folder { cmd: FolderCmd::Done });
    assert!(!resp.ok && resp.error.unwrap().contains("--token"));
    // A refused agent goto leaves nothing behind: the person's next wait is the person's, and
    // the run ending later does not answer it (fresh review, M2).
    let bad_goto = IpcRequest::Goto { tab: Some(ta.id), url: "lointain://settings".into(), timeout_ms: 1000 };
    assert!(!agent(&mut rt, &a, bad_goto).ok);
    assert!(!ipc::serving_a_run(), "no run's tag outlives its request");
    let person_wait = IpcRequest::Wait { tab: Some(mine.id), spec: lointain_core::cli::WaitSpec::Text { text: "never".into() }, timeout_ms: 30_000 };
    let (persons, _) = ipc::answer_later(&mut rt.state, &mut tx, person_wait);
    // Handed back: the token stops working, for that run only.
    assert!(agent(&mut rt, &a, IpcRequest::Folder { cmd: FolderCmd::Done }).ok);
    ipc::poll(&mut rt.state, &mut tx);
    assert!(persons.try_recv().is_err(), "the person's wait is still theirs, not ended with the agent's run");
    assert_eq!(agent(&mut rt, &a, IpcRequest::Folder { cmd: FolderCmd::Tabs }).error.as_deref(), refused, "a handed-back token");
    assert_eq!(agent(&mut rt, &a, eval(ta.id)).error.as_deref(), refused);
    assert!(agent(&mut rt, &b, IpcRequest::Folder { cmd: FolderCmd::Tabs }).ok, "the other run goes on");
    // A page step still waiting when its run ends is answered with the refusal, not the page.
    let wait = IpcRequest::Wait { tab: Some(tb.id), spec: lointain_core::cli::WaitSpec::Text { text: "x".into() }, timeout_ms: u64::MAX };
    let (pending, _) = ipc::answer_later(&mut rt.state, &mut tx, IpcRequest::AsAgent { token: b.clone().into(), req: Box::new(wait) });
    assert!(pending.try_recv().is_err(), "the wait is in flight");
    assert!(agent(&mut rt, &b, IpcRequest::Folder { cmd: FolderCmd::Stop }).ok);
    ipc::poll(&mut rt.state, &mut tx);
    assert_eq!(pending.try_recv().ok().and_then(|r| r.error).as_deref(), refused, "the run's wait ended with it");
    assert_eq!(agent(&mut rt, &b, IpcRequest::Folder { cmd: FolderCmd::Stop }).error.as_deref(), refused, "a stopped token");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.runs.is_empty());

    // A run started while the person is in private browsing goes to the space they came from,
    // and its token works; naming the private space is refused.
    let mut tx = rune::Tx::default();
    let (private, _) = rt.state.b.open_private("Private");
    assert_eq!(rt.state.b.active_space, private);
    let cmd = FolderCmd::New { name: "P".into(), agent: Some("claude".into()), space: None, kept: false };
    let data = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Folder { cmd }).0.data.unwrap();
    let fid = lointain_core::FolderId(data["id"].as_u64().unwrap());
    assert_ne!(rt.state.b.folder_space(fid), Some(private), "never in the private space");
    let token = data["token"].as_str().unwrap().to_string();
    assert!(agent(&mut rt, &token, IpcRequest::Folder { cmd: FolderCmd::Tabs }).ok, "a live token");
    let private_name = rt.state.b.space(private).unwrap().name.clone();
    // From outside private browsing, folder commands do not reach the private space by name or
    // id (final review, m4).
    let normal = rt.state.b.private_return.unwrap();
    rt.state.switch_space(normal);
    for q in [private_name.clone(), private.0.to_string()] {
        let list = FolderCmd::List { space: Some(q.clone()) };
        let resp = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Folder { cmd: list }).0;
        assert!(!resp.ok && resp.error.as_deref() == Some(&format!("space '{q}' not found")[..]), "{resp:?}");
        let new = FolderCmd::New { name: "Peek".into(), agent: None, space: Some(q.clone()), kept: false };
        assert!(!ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Folder { cmd: new }).0.ok);
    }
    assert!(rt.state.b.space(private).unwrap().folders.is_empty(), "nothing made in the private space");
    let cmd = FolderCmd::New { name: "Q".into(), agent: Some("claude".into()), space: Some(private_name), kept: false };
    assert!(!ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Folder { cmd }).0.ok);
}

/// `LOINTAIN_RUN_TOKEN`, the preferred way to hand an agent its token: the real binary sends its
/// requests as the run's, and refuses a person's command under it (fresh review, m7).
#[test]
fn the_run_token_comes_from_the_environment_too() {
    let home = temp_home("envtoken");
    let seen = fake_live_app(&home);
    let run = |args: &[&str], token: &str| {
        Command::new(lointain_bin()).env("LOINTAIN_HOME", &home).env("LOINTAIN_RUN_TOKEN", token).args(args).output().expect("run lointain cli")
    };
    let out = run(&["folders", "tabs"], "run-token-7");
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    let sent = seen.lock().unwrap().drain(..).collect::<Vec<_>>();
    assert_eq!(sent, [r#"{"op":"as_agent","token":"run-token-7","req":{"op":"folder","cmd":"tabs"}}"#]);
    let out = run(&["status"], "run-token-7");
    assert_eq!(out.status.code(), Some(2), "a person's command under an agent's token is refused");
    assert!(seen.lock().unwrap().is_empty(), "and nothing is sent");
    let out = run(&["folders", "tabs"], "wrong");
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains(lointain_core::agent_run::REFUSED));
}

/// The socket is the owner's alone: made 0600 and checked, and a connection from this user is
/// recognised as the same user (another user's is closed unanswered).
#[test]
fn the_socket_is_the_owners_alone() {
    use std::os::unix::fs::PermissionsExt;
    let home = temp_home("sockmode");
    let sock = home.join("t.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o777)).unwrap();
    assert!(ipc::make_private(&sock));
    assert_eq!(std::fs::metadata(&sock).unwrap().permissions().mode() & 0o777, 0o600);
    let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
    assert!(ipc::same_user(&a));
    assert!(!ipc::make_private(&home.join("missing.sock")), "a socket that is not there is not served");
}

#[test]
fn live_ipc_handlers_control_tabs_spaces_actions_and_color() {
    let mut rt = make_app();
    let mut tx = rune::Tx::default();

    // Status
    let (resp, changed) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Status);
    assert!(resp.ok && !changed);
    let st: StatusInfo = serde_json::from_value(resp.data.unwrap()).unwrap();
    assert!(st.running);
    assert_eq!(st.active_space.as_deref(), Some("Personal"));
    assert_eq!(st.spaces, 2);

    // Open a tab (bare host resolves to https://)
    let (resp, changed) = ipc::handle_sync_request(
        &mut rt.state,
        &mut tx,
        IpcRequest::Open { url: "example.com".into(), space: None, private: false, background: false },
    );
    assert!(resp.ok && changed);
    let t1: TabInfo = serde_json::from_value(resp.data.unwrap()).unwrap();
    assert_eq!(t1.url, "https://example.com");
    assert!(t1.active);

    // Open a second tab in background
    let (resp, _) = ipc::handle_sync_request(
        &mut rt.state,
        &mut tx,
        IpcRequest::Open { url: "https://rust-lang.org/".into(), space: None, private: false, background: true },
    );
    assert!(resp.ok);
    let t2: TabInfo = serde_json::from_value(resp.data.unwrap()).unwrap();
    assert!(!t2.active, "background open keeps prior tab active");

    // List tabs
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Tabs { space: None, all: false });
    let tabs: Vec<TabInfo> = serde_json::from_value(resp.data.unwrap()).unwrap();
    assert_eq!(tabs.len(), 2);

    // Focus tab 2
    let (resp, changed) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Focus { tab: t2.id });
    assert!(resp.ok && changed);
    assert_eq!(rt.state.b.current().active.map(|id| id.0), Some(t2.id));

    // Create, switch, and delete space
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceNew { name: "Research".into() });
    assert!(resp.ok);
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceSwitch { target: "Research".into() });
    assert!(resp.ok);
    assert_eq!(rt.state.b.current().name, "Research");
    // A name the bar would cap is capped the same way from the CLI (it took 600 characters).
    let long = "Long".repeat(150);
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceNew { name: long.clone() });
    assert!(resp.ok);
    assert_eq!(resp.data.as_ref().and_then(|d| d["trimmed"].as_bool()), Some(true), "the reply says the name was cut");
    let capped: String = long.chars().take(lointain_core::model::MAX_SPACE_NAME).collect();
    assert_eq!(rt.state.b.current().name, capped, "the CLI caps a Space name as the bar does");
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceDelete { target: capped });
    assert!(resp.ok);
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceSwitch { target: "Research".into() });
    assert!(resp.ok);

    // Set and clear space color (hex, none preserving space hue, and named palette swatches including grey/blue)
    let research_hue = rt.state.b.current().hue;
    assert_eq!(research_hue, 2, "Research (3rd space) stays Green");
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceColor { color: "#4488cc".into() });
    assert!(resp.ok);
    assert_eq!(rt.state.b.current().color.as_deref(), Some("#4488cc"));
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceColor { color: "none".into() });
    assert!(resp.ok);
    assert_eq!(rt.state.b.current().color, None);
    assert_eq!(rt.state.b.current().hue, research_hue, "clearing custom color keeps the space's palette hue");
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceColor { color: "grey".into() });
    assert!(resp.ok);
    assert_eq!(rt.state.b.current().hue, lointain_core::theme::DEFAULT_SPACE_HUE);
    assert_eq!(rt.state.b.current().color, None);
    assert_eq!(resp.data.as_ref().and_then(|d| d["palette"].as_str()), Some("Grey"));
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceColor { color: "blue".into() });
    assert!(resp.ok);
    assert_eq!(rt.state.b.current().hue, 0);
    assert_eq!(rt.state.b.current().color, None);
    assert_eq!(resp.data.as_ref().and_then(|d| d["palette"].as_str()), Some("Blue"));
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceColor { color: "gray".into() });
    assert!(resp.ok);
    assert_eq!(rt.state.b.current().hue, lointain_core::theme::DEFAULT_SPACE_HUE);
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceColor { color: "not-a-color".into() });
    assert!(!resp.ok);

    // Sign Research out of every site: it gets a new, empty cookie jar; the others keep theirs.
    let jars = |s: &lointain::state::State| s.b.spaces.iter().map(|sp| (sp.name.clone(), sp.jar)).collect::<Vec<_>>();
    let before_jars = jars(&rt.state);
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceSignOut { target: "Research".into() });
    assert!(resp.ok, "{resp:?}");
    let after_jars = jars(&rt.state);
    for ((name, was), (_, now)) in before_jars.iter().zip(&after_jars) {
        assert_eq!(was != now, name == "Research", "{name}: only the signed-out space changes jar");
    }
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceSignOut { target: "Nowhere".into() });
    assert!(!resp.ok);

    // Delete Research space
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceDelete { target: "Research".into() });
    assert!(resp.ok);

    // List spaces
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpacesList);
    let spaces: Vec<SpaceInfo> = serde_json::from_value(resp.data.unwrap()).unwrap();
    assert_eq!(spaces.len(), 2);

    // Run built-in action
    let before = rt.state.sidebar;
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Action { id: "sidebar.toggle".into() });
    assert!(resp.ok);
    assert_ne!(rt.state.sidebar, before);

    // Unknown action fails cleanly
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Action { id: "no.such.action".into() });
    assert!(!resp.ok);

    // Close tab
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Close { tab: Some(t1.id) });
    assert!(resp.ok);
    assert!(rt.state.b.tab(lointain_core::TabId(t1.id)).is_none());
}

#[test]
fn cli_binary_config_theme_extensions_mods_and_install() {
    let home = temp_home("manage");
    let run = |args: &[&str]| {
        Command::new(lointain_bin())
            .env("LOINTAIN_HOME", &home)
            .args(args)
            .output()
            .expect("run lointain cli")
    };

    // --version --json
    let out = run(&["--json", "version"]);
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["name"], "lointain");

    // status when not running -> exit 1 + running: false
    let out = run(&["--json", "status"]);
    assert_eq!(out.status.code(), Some(1));
    let st: StatusInfo = serde_json::from_slice(&out.stdout).unwrap();
    assert!(!st.running);

    // bad command -> exit 2
    let out = run(&["not-a-command"]);
    assert_eq!(out.status.code(), Some(2));

    // action --list --json
    let out = run(&["--json", "action", "--list"]);
    assert!(out.status.success());
    let actions: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).unwrap();
    assert!(actions.iter().any(|a| a["id"] == "sidebar.toggle"));

    // config set + get
    let out = run(&["config", "set", "transparency", "high"]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let out = run(&["--json", "config", "get", "transparency"]);
    assert!(out.status.success());
    let gv: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(gv["value"], "high");

    // theme scheme + show
    let out = run(&["theme", "scheme", "dark"]);
    assert!(out.status.success());
    let out = run(&["--json", "theme", "show"]);
    let tv: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(tv["transparency"], "high");
    assert_eq!(tv["pages_scheme"], "dark");

    // extensions add/list/remove
    let ext_dir = home.join("my-ext");
    std::fs::create_dir_all(&ext_dir).unwrap();
    std::fs::write(ext_dir.join("manifest.json"), r#"{"manifest_version":3,"name":"TestExt","version":"1.0"}"#).unwrap();
    let out = run(&["extensions", "add", ext_dir.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let out = run(&["--json", "extensions", "list"]);
    let el: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(el.len(), 1);
    assert_eq!(el[0]["valid"], true);
    let out = run(&["extensions", "remove", ext_dir.to_str().unwrap()]);
    assert!(out.status.success());

    // mods disable/enable/list
    let out = run(&["mods", "disable"]);
    assert!(out.status.success());
    let out = run(&["--json", "mods", "list"]);
    let ml: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(ml["enabled"], false);
    assert!(run(&["mods", "enable"]).status.success());

    // install-cli into temp dir
    let bin_dir = home.join("bin");
    let out = run(&["--json", "install-cli", bin_dir.to_str().unwrap()]);
    assert!(out.status.success());
    assert!(bin_dir.join("lointain").exists());

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn long_unix_socket_path_falls_back_consistently_and_round_trips() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixListener;
    use std::time::Duration;

    // Short config dir stays in-place under its canonical directory (matching `/tmp` and `/private/tmp`).
    let short_base = PathBuf::from("/tmp");
    let canon_tmp = short_base.canonicalize().unwrap_or(short_base.clone());
    let short = short_base.join("ltn-short");
    assert_eq!(ipc::live_socket_path(&short), canon_tmp.join("ltn-short/lointain.sock"));
    assert_eq!(ipc::live_socket_path(&short), ipc::live_socket_path(&canon_tmp.join("ltn-short")));
    assert_eq!(ipc::session_socket_path(&short, "dev"), canon_tmp.join("ltn-short/sessions/dev.sock"));

    // Deep config dir whose preferred socket path exceeds macOS 104-byte SUN_LEN.
    let base = temp_home("long-sock");
    let deep = base
        .join("very-long-worktree-directory-segment-one")
        .join("very-long-worktree-directory-segment-two")
        .join("home-profile");
    assert!(
        deep.join("lointain.sock").as_os_str().as_bytes().len() > 104,
        "test fixture must exceed macOS sun_path limit"
    );

    // Deterministic before and after directory creation.
    let sock_before = ipc::live_socket_path(&deep);
    std::fs::create_dir_all(&deep).unwrap();
    let sock_after = ipc::live_socket_path(&deep);
    assert_eq!(sock_before, sock_after, "fallback socket path must be identical before and after dir creation");
    assert!(
        sock_after.as_os_str().as_bytes().len() <= ipc::MAX_UNIX_SOCKET_BYTES,
        "fallback live socket must fit SUN_LEN: {}",
        sock_after.display()
    );

    let other_deep = base
        .join("very-long-worktree-directory-segment-one")
        .join("very-long-worktree-directory-segment-two")
        .join("other-profile");
    assert_ne!(sock_after, ipc::live_socket_path(&other_deep), "distinct config dirs must get distinct sockets");

    let sess_sock = ipc::session_socket_path(&deep, "very-long-session-identifier-name");
    assert!(
        sess_sock.as_os_str().as_bytes().len() <= ipc::MAX_UNIX_SOCKET_BYTES,
        "fallback session socket must fit SUN_LEN: {}",
        sess_sock.display()
    );
    assert_ne!(sess_sock, sock_after);

    // Bind a real Unix socket at the fallback path and round-trip an IPC request + verify CLI sees the exact same path
    // EVEN when launched with a completely different TMPDIR!
    ipc::ensure_socket_parent(&sock_after).expect("safe socket parent");
    let _ = std::fs::remove_file(&sock_after);
    let listener = UnixListener::bind(&sock_after).expect("bind fallback Unix socket");
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).expect("read");
        let req: IpcRequest = serde_json::from_str(line.trim()).expect("parse req");
        assert!(matches!(req, IpcRequest::Status));
        let resp = lointain_core::cli::IpcResponse::ok(serde_json::json!({ "ok_from_fallback": true }));
        let mut out = serde_json::to_string(&resp).unwrap();
        out.push('\n');
        stream.write_all(out.as_bytes()).unwrap();
    });

    let resp = ipc::send_request(&sock_after, &IpcRequest::Status, Duration::from_secs(3))
        .expect("IPC round-trip over fallback socket");
    assert!(resp.ok);
    assert_eq!(resp.data.unwrap()["ok_from_fallback"], true);
    server.join().unwrap();
    let _ = std::fs::remove_file(&sock_after);

    // CLI subprocesses with DIFFERENT TMPDIR values must compute the exact same fallback socket.
    let alt_tmp_a = temp_home("alt-tmp-a");
    let alt_tmp_b = temp_home("alt-tmp-b");
    for tmp in [&alt_tmp_a, &alt_tmp_b] {
        let out = Command::new(lointain_bin())
            .env("LOINTAIN_HOME", &deep)
            .env("TMPDIR", tmp)
            .args(["--json", "status"])
            .output()
            .expect("run lointain status");
        assert_eq!(out.status.code(), Some(1));
        let st: StatusInfo = serde_json::from_slice(&out.stdout).expect("parse status json");
        assert_eq!(
            PathBuf::from(&st.socket),
            sock_after,
            "fallback socket must be deterministic across different TMPDIR ({})",
            tmp.display()
        );
    }

    // Normal symlinked LOINTAIN_HOME: canonicalizes to real target, passes ensure_socket_parent,
    // and matches real target's socket path.
    let short_real = PathBuf::from(format!("/tmp/ltn-sym-real-{}", std::process::id()));
    let short_link = PathBuf::from(format!("/tmp/ltn-sym-link-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&short_real);
    let _ = std::fs::remove_file(&short_link);
    std::fs::create_dir_all(&short_real).unwrap();
    symlink(&short_real, &short_link).unwrap();

    let sock_from_real = ipc::live_socket_path(&short_real);
    let sock_from_link = ipc::live_socket_path(&short_link);
    assert_eq!(sock_from_link, sock_from_real, "symlinked profile must resolve to same socket as real dir");
    ipc::ensure_socket_parent(&sock_from_link).expect("canonicalized symlink profile must pass ensure_socket_parent");

    // Short symlink pointing to a LONG real profile must ALSO fall back identically to the long real profile.
    let short_link_to_long = PathBuf::from(format!("/tmp/ltn-sym-long-{}", std::process::id()));
    let _ = std::fs::remove_file(&short_link_to_long);
    symlink(&deep, &short_link_to_long).unwrap();
    assert_eq!(
        ipc::live_socket_path(&short_link_to_long),
        sock_after,
        "short symlink -> long profile must use the same fallback socket as the long target"
    );

    // LONG symlink pointing to a short real profile must resolve to the short real target.
    let long_link_to_short = base
        .join("very-long-worktree-directory-segment-one")
        .join("very-long-worktree-directory-segment-two")
        .join("symlink-to-short-profile");
    let _ = std::fs::remove_file(&long_link_to_short);
    symlink(&short_real, &long_link_to_short).unwrap();
    assert_eq!(
        ipc::live_socket_path(&long_link_to_short),
        sock_from_real,
        "long symlink -> short profile must resolve to the short real target"
    );

    // Direct symlink parent passed to ensure_socket_parent (e.g. attacker-planted symlinked dir)
    // MUST still be refused!
    let unsafe_dir_sock = short_link.join("lointain.sock");
    assert!(
        ipc::ensure_socket_parent(&unsafe_dir_sock).is_err(),
        "ensure_socket_parent must still refuse a raw symlink parent directory"
    );
    // Symlink at the socket path itself must also be refused.
    let raw_sym_sock = short_real.join("evil.sock");
    let _ = std::fs::remove_file(&raw_sym_sock);
    symlink("/tmp/nonexistent-target", &raw_sym_sock).unwrap();
    assert!(
        ipc::ensure_socket_parent(&raw_sym_sock).is_err(),
        "ensure_socket_parent must refuse a symlink at socket_path"
    );

    let _ = std::fs::remove_file(&raw_sym_sock);
    let _ = std::fs::remove_file(&short_link);
    let _ = std::fs::remove_file(&short_link_to_long);
    let _ = std::fs::remove_file(&long_link_to_short);
    let _ = std::fs::remove_dir_all(&short_real);
    let _ = std::fs::remove_dir_all(&alt_tmp_a);
    let _ = std::fs::remove_dir_all(&alt_tmp_b);
    let _ = std::fs::remove_dir_all(&base);
}

/// A stand-in for the live app on its control socket: answers each request with a canned
/// response and records the request line, so the CLI's requests and its output can be checked.
fn fake_live_app(home: &std::path::Path) -> std::sync::Arc<std::sync::Mutex<Vec<String>>> {
    use lointain_core::cli::{IpcResponse, SnapshotNode, SnapshotResult, WaitSpec};
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;

    let sock = ipc::live_socket_path(home);
    ipc::ensure_socket_parent(&sock).unwrap();
    let _ = std::fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    let tab = |id: u64, title: &str, active: bool, pinned: bool| TabInfo {
        id,
        space_id: 1,
        space: "Personal".into(),
        title: title.into(),
        url: format!("https://example.com/{id}"),
        active,
        pinned,
        loading: false,
        private: false,
    };
    std::thread::spawn(move || {
        // The fake run's token stops working once it is handed back, as the app's does.
        let mut handed_back = false;
        for mut stream in listener.incoming().flatten() {
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            log.lock().unwrap().push(line.trim().to_string());
            let req: IpcRequest = serde_json::from_str(line.trim()).unwrap();
            let resp = match req {
                IpcRequest::Extension { ext: Some(e), .. } if e == "nope" => IpcResponse::err("no extension 'nope' (`lointain extensions info` lists them)"),
                IpcRequest::Extension { ext, action } => IpcResponse::ok(serde_json::json!({
                    "done": format!("{action:?} {}", ext.unwrap_or_default()),
                    "snapshot": { "developer_mode": false, "items": [
                        { "id": "cjpalhdlnbpafiamejdnhcphjbkeiagm", "name": "uBlock Origin", "state": "ENABLED", "host_access": "ON_CLICK",
                          "commands": [{ "name": "_execute_action", "description": "Activate the extension", "keybinding": "⇧⌘U", "action": true },
                                       { "name": "launch-element-picker", "description": "Block an element", "keybinding": "" }] },
                        { "id": "jjhefcfhmnkfeepcpnilbbkaadhngkbi", "name": "Readwise", "state": "DISABLED", "host_access": null }
                    ] }
                })),
                IpcRequest::Status => IpcResponse::ok(StatusInfo {
                    running: true,
                    pid: 42,
                    config_dir: "/cfg".into(),
                    socket: "/cfg/lointain.sock".into(),
                    active_space: Some("Personal".into()),
                    active_tab: Some(tab(3, "Home", true, false)),
                    spaces: 2,
                    tabs: 4,
                }),
                IpcRequest::Open { .. } | IpcRequest::Focus { .. } | IpcRequest::Goto { .. } => {
                    IpcResponse::ok(tab(5, "Opened", true, false))
                }
                IpcRequest::Tabs { all: true, .. } => IpcResponse::ok(Vec::<TabInfo>::new()),
                IpcRequest::Tabs { .. } => IpcResponse::ok(vec![tab(3, "Home", true, true), tab(4, "", false, false)]),
                IpcRequest::Close { tab: Some(99) } => IpcResponse::ok(serde_json::json!({})),
                IpcRequest::Close { tab } => IpcResponse::ok(serde_json::json!({ "closed": tab.unwrap_or(3) })),
                IpcRequest::SpacesList => IpcResponse::ok(vec![
                    SpaceInfo { id: 1, name: "Personal".into(), active: true, private: false, tabs: 2, pinned: 1, color: None },
                    SpaceInfo { id: 9, name: "Private".into(), active: false, private: true, tabs: 0, pinned: 0, color: Some("#112233".into()) },
                ]),
                IpcRequest::SpaceSwitch { target } if target == "nameless" => IpcResponse::ok(serde_json::json!({})),
                IpcRequest::SpaceSwitch { .. } => IpcResponse::ok(serde_json::json!({ "space_id": 2, "name": "Work" })),
                IpcRequest::SpaceNew { name } => IpcResponse::ok(serde_json::json!({ "space_id": 3, "name": name })),
                IpcRequest::SpaceDelete { .. } => IpcResponse::ok(serde_json::json!({ "deleted": 2, "closed_tabs": 1 })),
                IpcRequest::Folder { cmd: FolderCmd::List { .. } } => IpcResponse::ok(vec![
                    FolderInfo { id: 7, name: "Flights".into(), space: "Personal".into(), section: "regular".into(), tabs: vec![8, 9], color: None, agent: Some("claude".into()), done: false, result: None },
                    FolderInfo { id: 10, name: "Refs".into(), space: "Personal".into(), section: "kept".into(), tabs: vec![11], color: Some("Sand".into()), agent: None, done: false, result: None },
                ]),
                IpcRequest::AsAgent { token, .. } if token.0 != "run-token-7" || handed_back => IpcResponse::err(lointain_core::agent_run::REFUSED),
                IpcRequest::AsAgent { req, .. } => match *req {
                    IpcRequest::Folder { cmd: FolderCmd::Open { .. } } => IpcResponse::ok(tab(8, "Opened", false, false)),
                    IpcRequest::Folder { cmd: FolderCmd::Tabs } => IpcResponse::ok(serde_json::json!({
                        "folder": FolderInfo { id: 7, name: "Flights".into(), space: "Personal".into(), section: "regular".into(), tabs: vec![8], color: None, agent: Some("claude".into()), done: false, result: None },
                        "tabs": [tab(8, "Opened", false, false)],
                    })),
                    IpcRequest::Folder { cmd: FolderCmd::Done | FolderCmd::Stop } => {
                        handed_back = true;
                        IpcResponse::ok(FolderInfo { id: 7, name: "Flights".into(), space: "Personal".into(), section: "regular".into(), tabs: vec![8], color: None, agent: Some("claude".into()), done: true, result: None })
                    }
                    IpcRequest::Eval { tab: Some(8), .. } => IpcResponse::ok(serde_json::json!({ "value": "Opened" })),
                    IpcRequest::Eval { tab: Some(_), .. } => IpcResponse::err(lointain_core::agent_run::REFUSED),
                    _ => IpcResponse::err(lointain_core::agent_run::AGENT_REACH),
                },
                IpcRequest::Folder { cmd: FolderCmd::Open { .. } | FolderCmd::Tabs | FolderCmd::Done | FolderCmd::Stop } => {
                    IpcResponse::err("`folders open|tabs|done|stop` belong to an agent run: pass the token `folders new --agent` printed, with --token TOKEN")
                }
                IpcRequest::Folder { cmd: FolderCmd::New { agent: Some(_), .. } } => {
                    let mut v = serde_json::to_value(FolderInfo { id: 7, name: "Flights".into(), space: "Personal".into(), section: "regular".into(), tabs: vec![], color: None, agent: Some("claude".into()), done: false, result: None }).unwrap();
                    v["token"] = "run-token-7".into();
                    IpcResponse::ok(v)
                }
                IpcRequest::Folder { cmd: FolderCmd::LetGo { .. } } => IpcResponse::ok(serde_json::json!({ "folder": 7, "removed": true })),
                IpcRequest::Folder { cmd: FolderCmd::Keep { folder } } if folder == "nope" => IpcResponse::err("folder 'nope' not found"),
                IpcRequest::Folder { .. } => {
                    IpcResponse::ok(FolderInfo { id: 7, name: "Flights".into(), space: "Personal".into(), section: "regular".into(), tabs: vec![8], color: None, agent: Some("claude".into()), done: false, result: None })
                }
                IpcRequest::SpaceSignOut { .. } => IpcResponse::ok(serde_json::json!({ "signed_out": 2 })),
                IpcRequest::JarForget { jar } => IpcResponse::ok(serde_json::json!({ "forgot": jar })),
                IpcRequest::Action { id } if id == "bad" => IpcResponse::err("unknown action 'bad'"),
                IpcRequest::Action { id } => IpcResponse::ok(serde_json::json!({ "action": id, "title": "Toggle" })),
                IpcRequest::SpaceColor { color } if color == "none" => {
                    IpcResponse::ok(serde_json::json!({ "space": "Personal", "color": null, "palette": "blue", "hex": "#a0b0c0" }))
                }
                IpcRequest::SpaceColor { color } if color == "plain" => IpcResponse::ok(serde_json::json!({})),
                IpcRequest::SpaceColor { color } => {
                    IpcResponse::ok(serde_json::json!({ "space": "Personal", "color": color, "palette": null, "hex": color }))
                }
                IpcRequest::Snapshot { .. } => IpcResponse::ok(SnapshotResult {
                    url: "https://example.com/".into(),
                    title: "Example".into(),
                    nodes: vec![SnapshotNode {
                        ref_id: Some("e1".into()),
                        role: "link".into(),
                        name: "More".into(),
                        value: None,
                        href: Some("/more".into()),
                        tag: "a".into(),
                        interactive: true,
                        depth: 0,
                        kind: None,
                        disabled: false,
                    }],
                    frames: 0,
                }),
                IpcRequest::Click { target, .. } if target == "@missing" => IpcResponse::err("element not found: @missing"),
                IpcRequest::Click { .. } => IpcResponse::ok(serde_json::json!({ "clicked": true, "x": 10, "y": 20, "tag": "a", "text": "More" })),
                IpcRequest::Type { .. } => IpcResponse::ok(serde_json::json!({ "typed": true, "tag": "input" })),
                IpcRequest::Press { key, .. } => IpcResponse::ok(serde_json::json!({ "pressed": key })),
                IpcRequest::Scroll { amount: 1, .. } => IpcResponse::ok(serde_json::json!({ "ok": true })),
                IpcRequest::Scroll { .. } => IpcResponse::ok(serde_json::json!({ "ok": true, "x": 0, "y": 350.6, "maxY": 1000 })),
                IpcRequest::Eval { expr, .. } if expr == "fail" => IpcResponse::err("ReferenceError: fail is not defined"),
                IpcRequest::Eval { expr, .. } if expr == "obj" => IpcResponse::ok(serde_json::json!({ "value": { "a": [1, 2] } })),
                IpcRequest::Eval { expr, .. } if expr == "bare" => IpcResponse::ok(serde_json::json!(7)),
                IpcRequest::Eval { .. } => IpcResponse::ok(serde_json::json!({ "value": "Example" })),
                IpcRequest::Text { selector: Some(s), .. } if s == "none" => IpcResponse::ok(serde_json::json!({})),
                IpcRequest::Text { .. } => IpcResponse::ok(serde_json::json!({ "text": "Hello\nworld" })),
                IpcRequest::Screenshot { full_page: true, .. } => IpcResponse::ok(serde_json::json!({})),
                IpcRequest::Screenshot { .. } => IpcResponse::ok(serde_json::json!({ "data_base64": "iVBORw0KGgo=" })),
                IpcRequest::Wait { spec: WaitSpec::Ms { ms }, .. } => IpcResponse::ok(serde_json::json!({ "waited_ms": ms })),
                IpcRequest::Wait { .. } => IpcResponse { ok: false, data: None, error: None },
                IpcRequest::Shutdown => IpcResponse::ok(serde_json::json!({ "quitting": true })),
            };
            let mut out = serde_json::to_string(&resp).unwrap();
            out.push('\n');
            let _ = stream.write_all(out.as_bytes());
        }
    });
    seen
}

/// Every CLI command the binary can run without Chromium, as a golden transcript: exit code,
/// requests sent to the app, stdout and stderr, with machine paths replaced by placeholders.
/// Bless an intended change with `LOINTAIN_BLESS=1 cargo test -p lointain --test whole_app -- cli_ipc::`.
#[test]
fn cli_binary_transcript_matches_golden() {
    let home = PathBuf::from(format!("/tmp/ltn-golden-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let canon = home.canonicalize().unwrap();
    let exe = lointain_bin().canonicalize().unwrap();
    let ext = home.join("my-ext");
    std::fs::create_dir_all(&ext).unwrap();
    std::fs::write(ext.join("manifest.json"), r#"{"manifest_version":3,"name":"TestExt","version":"1.0"}"#).unwrap();
    std::fs::create_dir_all(home.join("bad-ext")).unwrap();
    std::fs::write(home.join("bad-ext/manifest.json"), "{nope").unwrap();
    let mut transcript = String::new();
    let mut seen: Option<std::sync::Arc<std::sync::Mutex<Vec<String>>>> = None;
    let run = |args: &[&str], transcript: &mut String, seen: &Option<std::sync::Arc<std::sync::Mutex<Vec<String>>>>| {
        let out = Command::new(lointain_bin())
            .env("LOINTAIN_HOME", &home)
            .env_remove("LOINTAIN_EXTENSIONS")
            .env("PATH", "/usr/bin:/bin")
            .current_dir(&home)
            .args(args)
            .output()
            .expect("run lointain cli");
        let norm = |b: &[u8]| {
            String::from_utf8_lossy(b)
                .replace(exe.to_str().unwrap(), "<EXE>")
                .replace(canon.to_str().unwrap(), "<HOME>")
                .replace(home.to_str().unwrap(), "<HOME>")
                // Each release changes it, and a release runs no test before it is made.
                .replace(env!("CARGO_PKG_VERSION"), "<VERSION>")
        };
        transcript.push_str(&format!("$ lointain {}\nexit: {:?}\n", norm(args.join(" ").as_bytes()), out.status.code()));
        if let Some(seen) = seen {
            for r in seen.lock().unwrap().drain(..) {
                transcript.push_str(&format!("sent: {r}\n"));
            }
        }
        transcript.push_str(&format!("stdout:\n{}stderr:\n{}\n", norm(&out.stdout), norm(&out.stderr)));
    };
    let ext_s = ext.to_str().unwrap().to_string();
    let bad_s = home.join("bad-ext").to_str().unwrap().to_string();
    let missing_s = home.join("nothing").to_str().unwrap().to_string();
    let bin_s = home.join("bin").to_str().unwrap().to_string();
    // No arguments at all starts the browser itself, so it is not in the list.
    let offline: Vec<Vec<&str>> = vec![
        vec!["--help"],
        vec!["help", "keys"],
        vec!["--json", "--help"],
        vec!["version"],
        vec!["--json", "version"],
        vec!["not-a-command"],
        vec!["--json", "not-a-command"],
        vec!["--json", "open"],
        vec!["status"],
        vec!["--json", "status"],
        vec!["tabs"],
        vec!["--json", "tabs"],
        vec!["click", "@e1"],
        vec!["action", "--list"],
        vec!["--json", "action"],
        vec!["config", "path"],
        vec!["--json", "config", "path"],
        vec!["config", "show"],
        vec!["--json", "config", "show"],
        vec!["config", "list"],
        vec!["--json", "config", "list"],
        vec!["config", "get", "transparency"],
        vec!["--json", "config", "get", "spaces"],
        vec!["config", "get", "nope.key"],
        vec!["--json", "config", "get", "nope.key"],
        vec!["config", "set", "transparency", "high"],
        vec!["--json", "config", "set", "pages.scheme", "dark"],
        vec!["config", "set", "extensions", &ext_s],
        vec!["config", "set", "downloads.folder", "/nonexistent/lointain"],
        vec!["config", "set", "pages.scheme", "bogus"],
        vec!["config", "reset", "pages.scheme"],
        vec!["--json", "config", "reset", "transparency"],
        vec!["config", "reset", "nope.key"],
        vec!["--json", "config", "reset"],
        vec!["config", "reset"],
        vec!["config", "set", "extensions", ""],
        vec!["keys", "path"],
        vec!["--json", "keys", "path"],
        vec!["keys", "list"],
        vec!["--json", "keys", "list"],
        vec!["keys", "get", "sidebar.toggle"],
        vec!["--json", "keys", "get", "sidebar.toggle"],
        vec!["keys", "get", "nope.cmd"],
        vec!["keys", "set", "sidebar.toggle", "cmd+q"],
        vec!["keys", "set", "sidebar.toggle", "cmd+nope"],
        vec!["keys", "set", "sidebar.toggle", "cmd+b"],
        vec!["keys", "get", "sidebar.toggle"],
        vec!["keys", "set", "page.dev_tools", "cmd+b"],
        vec!["--json", "keys", "set", "page.dev_tools", "cmd+b", "--replace"],
        vec!["keys", "get", "sidebar.toggle"],
        vec!["keys", "unbind", "page.dev_tools"],
        vec!["--json", "keys", "unbind", "page.dev_tools"],
        vec!["keys", "reset", "sidebar.toggle"],
        vec!["--json", "keys", "reset", "page.dev_tools"],
        vec!["keys", "reset"],
        vec!["--json", "keys", "reset"],
        vec!["theme"],
        vec!["--json", "theme", "show"],
        vec!["theme", "transparency", "low"],
        vec!["--json", "theme", "transparency", "medium"],
        vec!["theme", "transparency", "bogus"],
        vec!["theme", "scheme", "light"],
        vec!["--json", "theme", "scheme", "system"],
        vec!["theme", "private-look", "theme"],
        vec!["--json", "theme", "private-look", "night"],
        vec!["theme", "private-look", "bogus"],
        vec!["theme", "color", "blue"],
        vec!["extensions"],
        vec!["extensions", "add", &ext_s],
        vec!["--json", "extensions", "add", &ext_s],
        vec!["extensions", "add", &missing_s],
        vec!["extensions", "add", &bad_s],
        vec!["extensions", "list"],
        vec!["--json", "extensions", "list"],
        vec!["extensions", "pin", "abcdefghijklmnopabcdefghijklmnop"],
        vec!["--json", "extensions", "pin", "abcdefghijklmnopabcdefghijklmnop"],
        vec!["extensions", "unpin", "zzz"],
        vec!["extensions", "unpin", "abcdefghijklmnopabcdefghijklmnop"],
        vec!["extensions", "pin", "ponmlkjihgfedcbaponmlkjihgfedcba"],
        vec!["--json", "extensions", "unpin", "abcdefghijklmnopabcdefghijklmnop"],
        vec!["extensions", "remove", &ext_s],
        vec!["--json", "extensions", "remove", &ext_s],
        vec!["extensions", "remove", &ext_s],
        vec!["mods", "path"],
        vec!["--json", "mods", "path"],
        vec!["mods", "list"],
        vec!["--json", "mods", "list"],
        vec!["mods", "disable"],
        vec!["--json", "mods", "disable"],
        vec!["mods", "enable"],
        vec!["--json", "mods", "enable"],
        vec!["session", "list"],
        vec!["--json", "session", "list"],
        vec!["session", "stop", "dev"],
        vec!["--json", "session", "stop", "dev"],
        vec!["session", "stop-all"],
        vec!["--json", "session", "stop-all"],
        vec!["install-cli", &bin_s],
        vec!["--json", "install-cli", &bin_s],
    ];
    for args in &offline {
        run(args, &mut transcript, &seen);
    }
    transcript.push_str("==== live app\n");
    seen = Some(fake_live_app(&home));
    let live: Vec<Vec<&str>> = vec![
        vec!["status"],
        vec!["--json", "status"],
        vec!["folders"],
        vec!["--json", "folders", "list"],
        vec!["folders", "new", "Flights", "--agent", "claude"],
        vec!["folders", "open", "https://air.example/a", "--token", "run-token-7"],
        vec!["folders", "tabs", "--token", "run-token-7"],
        vec!["eval", "document.title", "--tab", "8", "--token", "run-token-7"],
        // Refused: a person's command under a token, no token, a wrong token, a tab outside the
        // run's folder, and (after `done`) a handed-back token.
        vec!["folders", "let-go", "Refs", "--token", "run-token-7"],
        vec!["status", "--token", "run-token-7"],
        vec!["eval", "document.title", "--token", "run-token-7"],
        vec!["folders", "done"],
        vec!["folders", "tabs", "--token", "wrong"],
        vec!["eval", "document.title", "--tab", "3", "--token", "run-token-7"],
        vec!["folders", "done", "--token", "run-token-7"],
        vec!["folders", "stop", "--token", "run-token-7"],
        vec!["folders", "keep", "nope"],
        vec!["folders", "let-go", "7"],
        vec!["folders", "fly"],
        vec!["open", "example.com", "--space", "Work", "--private", "--background"],
        vec!["--json", "open", "example.com"],
        vec!["tabs"],
        vec!["tabs", "--all"],
        vec!["--json", "tabs", "--space", "Work"],
        vec!["focus", "4"],
        vec!["--json", "focus", "4"],
        vec!["close"],
        vec!["close", "99"],
        vec!["--tab", "7", "--json", "close"],
        vec!["spaces"],
        vec!["--json", "spaces"],
        vec!["spaces", "switch", "Work"],
        vec!["spaces", "switch", "nameless"],
        vec!["--json", "spaces", "switch", "Work"],
        vec!["spaces", "new", "Research"],
        vec!["--json", "spaces", "new", "Research"],
        vec!["spaces", "delete", "Work"],
        vec!["spaces", "delete", "Work", "--yes"],
        vec!["--json", "spaces", "delete", "Work", "--yes"],
        vec!["spaces", "reset", "Work"],
        vec!["spaces", "reset", "Work", "--yes"],
        vec!["action", "sidebar.toggle"],
        vec!["--json", "action", "sidebar.toggle"],
        vec!["action", "bad"],
        vec!["--json", "action", "bad"],
        vec!["theme", "color", "none"],
        vec!["theme", "color", "plain"],
        vec!["theme", "color", "#112233"],
        vec!["--json", "theme", "color", "#112233"],
        vec!["--timeout", "3", "goto", "example.com"],
        vec!["--tab", "4", "--json", "goto", "example.com"],
        vec!["snapshot"],
        vec!["--json", "snapshot", "-i"],
        vec!["--tab", "4", "snapshot", "https://example.com"],
        vec!["click", "@e1"],
        vec!["--json", "click", "@e1"],
        vec!["click", "@missing"],
        vec!["--json", "click", "@missing"],
        vec!["type", "@e2", "hello", "world", "--clear", "--submit"],
        vec!["--json", "type", "@e2", "x"],
        vec!["press", "Enter"],
        vec!["--json", "--tab", "2", "press", "cmd+a"],
        vec!["scroll"],
        vec!["scroll", "1"],
        vec!["--json", "scroll", "up", "50", "--selector", "#list"],
        vec!["eval", "document.title"],
        vec!["eval", "obj"],
        vec!["eval", "bare"],
        vec!["--json", "eval", "obj"],
        vec!["eval", "fail"],
        vec!["--json", "eval", "fail"],
        vec!["eval", "--url", "https://example.com", "document.title"],
        vec!["text"],
        vec!["text", "-s", "none"],
        vec!["--json", "text", "https://example.com", "main"],
        vec!["screenshot", "-o", "shots/a.png"],
        vec!["--json", "screenshot", "https://example.com", "-o", "b.png"],
        vec!["screenshot", "--full-page", "-o", "c.png"],
        vec!["wait", "--ms", "5"],
        vec!["--json", "wait", "--ms", "5"],
        vec!["--timeout", "1", "wait", "--text", "Loaded"],
        vec!["--json", "wait", "#ready"],
        vec!["extensions", "info"],
        vec!["extensions", "info", "Readwise"],
        vec!["extensions", "disable", "uBlock Origin"],
        vec!["--json", "extensions", "access", "uBlock Origin", "specific"],
        vec!["extensions", "allow", "uBlock Origin", "example.com"],
        vec!["extensions", "developer-mode", "on"],
        vec!["extensions", "uninstall", "uBlock Origin"],
        vec!["extensions", "uninstall", "uBlock Origin", "--yes"],
        vec!["extensions", "reload", "nope"],
        vec!["extensions", "load", "/tmp/my-ext"],
        vec!["extensions", "shortcuts"],
        vec!["--json", "extensions", "shortcuts", "uBlock Origin"],
        vec!["extensions", "shortcut", "uBlock Origin", "popup", "cmd+shift+o"],
        vec!["extensions", "shortcut", "uBlock Origin", "popup", "ctrl+alt+o"],
        vec!["extensions", "shortcut", "uBlock Origin", "launch-element-picker", "none"],
        vec!["extensions", "shortcut-scope", "uBlock Origin", "launch-element-picker", "global"],
    ];
    for args in &live {
        run(args, &mut transcript, &seen);
    }
    for f in ["shots/a.png", "b.png", "c.png"] {
        transcript.push_str(&format!("file {f}: {:?}\n", std::fs::read(home.join(f)).ok().map(|b| b.len())));
    }
    let _ = std::fs::remove_dir_all(&home);

    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/cli_transcript.golden");
    if std::env::var_os("LOINTAIN_BLESS").is_some() {
        std::fs::write(&path, &transcript).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).expect("golden file (bless with `LOINTAIN_BLESS=1 cargo test -p lointain --test whole_app -- cli_ipc::`)");
    if transcript != want {
        let first = transcript.lines().zip(want.lines()).position(|(a, b)| a != b);
        let got_line = transcript.lines().nth(first.unwrap_or(0)).unwrap_or("");
        panic!("CLI transcript changed at line {first:?}: {got_line:?}; bless with `LOINTAIN_BLESS=1 cargo test -p lointain --test whole_app -- cli_ipc::` if intended");
    }
}

// ---- `folders ask` over the real socket ---------------------------------------------------------

/// The app, its real socket and the real CLI as separate processes: every way a waiting
/// `folders ask` ends, and none hangs. It runs in a process of its own, because the socket's
/// inbox is one per process and this binary's other apps would take its requests.
#[test]
fn every_way_a_waiting_ask_ends_reaches_its_command() {
    const CHILD: &str = "LOINTAIN_ASK_SOCKET_CHILD";
    if std::env::var_os(CHILD).is_some() {
        return ask_endings();
    }
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["cli_ipc::every_way_a_waiting_ask_ends_reaches_its_command", "--exact", "--nocapture"])
        .env(CHILD, "1")
        .output()
        .expect("run the test in its own process");
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && said.contains("1 passed"), "{said}");
}

struct Live {
    rt: Runtime<State>,
    home: PathBuf,
}

impl Live {
    /// A new run: its folder and its token.
    fn run(&mut self, name: &str) -> (lointain_core::FolderId, String) {
        let cmd = FolderCmd::New { name: name.into(), agent: Some("claude".into()), space: None, kept: false };
        let data = self.person(cmd).data.unwrap();
        (lointain_core::FolderId(data["id"].as_u64().unwrap()), data["token"].as_str().unwrap().to_string())
    }

    fn person(&mut self, cmd: FolderCmd) -> lointain_core::cli::IpcResponse {
        ipc::handle_sync_request(&mut self.rt.state, &mut rune::Tx::default(), IpcRequest::Folder { cmd }).0
    }

    fn cli(&self, token: &str, args: &[&str]) -> std::process::Child {
        use std::process::Stdio;
        Command::new(lointain_bin())
            .env("LOINTAIN_HOME", &self.home)
            .env("LOINTAIN_RUN_TOKEN", token)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run lointain cli")
    }

    /// Runs frames, as the app does, until `done`.
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut State) -> bool) {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !done(&mut self.rt.state) {
            assert!(std::time::Instant::now() < end, "still waiting for {what}");
            self.rt.frame(0.05);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// The command's end: its exit code and what it printed.
    fn end_of(&mut self, mut child: std::process::Child) -> (Option<i32>, String) {
        self.until("a command to end", |_| child.try_wait().unwrap().is_some());
        let out = child.wait_with_output().unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        (out.status.code(), said.trim().to_string())
    }

    /// `folders ask`, once its question is on the row.
    fn ask(&mut self, fid: lointain_core::FolderId, token: &str) -> std::process::Child {
        let child = self.cli(token, &["folders", "ask", "Fill in the dates?"]);
        self.until("the question", |s| s.agent_rows.desk.on(fid).is_some());
        child
    }
}

fn ask_endings() {
    let home = temp_home("ask");
    let rt = make_app();
    ipc::start_server(ipc::live_socket_path(&home), || {});
    let mut live = Live { rt, home };

    // Answered: the word, and only the word, on stdout.
    for (yes, word) in [(true, "yes"), (false, "no")] {
        let (fid, token) = live.run(&format!("answer {word}"));
        let ask = live.ask(fid, &token);
        let id = live.rt.state.agent_rows.desk.on(fid).unwrap().id;
        // A second question while one is open is refused at once.
        let second = live.cli(&token, &["folders", "ask", "And another?"]);
        let (code, said) = live.end_of(second);
        assert_eq!(code, Some(1), "{said}");
        assert!(said.contains("already has a question open"), "{said}");
        // The app's own rule, not a time from here: the buttons may come into view after this.
        live.until("the buttons to answer", |s| s.agent_rows.desk.on(fid).is_some_and(|q| q.armed(s.agent_rows.now_ms)));
        // Half a millisecond more, so that going to seconds and back never loses one.
        let clock = (live.rt.state.agent_rows.now_ms as f64 + 0.5) / 1000.0;
        assert!(lointain::agent_rows::answer(&mut live.rt.state, fid, id, yes, clock));
        assert_eq!(live.end_of(ask), (Some(0), word.to_string()));
    }

    // The run ends while the question waits: by the agent, or by the person.
    let by_agent: [&[&str]; 3] = [&["folders", "done"], &["folders", "stop"], &["folders", "done", "Two huts have beds."]];
    for (n, args) in by_agent.into_iter().enumerate() {
        let (fid, token) = live.run(&format!("agent ends {n}"));
        let ask = live.ask(fid, &token);
        let end = live.cli(&token, args);
        assert_eq!(live.end_of(end).0, Some(0));
        let (code, said) = live.end_of(ask);
        assert_eq!(code, Some(1), "{args:?}: {said}");
        assert!(said.contains("the run ended"), "{args:?}: {said}");
    }
    for n in 0..2 {
        let name = format!("person ends {n}");
        let (fid, token) = live.run(&name);
        let ask = live.ask(fid, &token);
        let cmd = match n {
            0 => FolderCmd::Keep { folder: name },
            _ => FolderCmd::LetGo { folder: name },
        };
        let resp = live.person(cmd);
        assert!(resp.ok, "ending {n}: {resp:?}");
        let (code, said) = live.end_of(ask);
        assert_eq!(code, Some(1), "ending {n}: {said}");
        assert!(said.contains("the run ended"), "ending {n}: {said}");
    }

    // Closing the folder's tabs is not ending the run: the question stays for the person.
    let (fid, token) = live.run("closed tabs");
    let open = live.cli(&token, &["folders", "open", "https://a.example"]);
    assert_eq!(live.end_of(open).0, Some(0));
    let mut ask = live.ask(fid, &token);
    assert!(live.person(FolderCmd::Close { folder: "closed tabs".into() }).ok);
    for _ in 0..10 {
        live.rt.frame(0.05);
    }
    assert!(ask.try_wait().unwrap().is_none(), "still waiting");
    let row = live.rt.state.b.current().folder(fid).expect("the folder stays, empty");
    assert!(row.tabs.is_empty() && row.agent_running());
    assert!(live.person(FolderCmd::LetGo { folder: "closed tabs".into() }).ok);
    assert_eq!(live.end_of(ask).0, Some(1));

    // Nobody answers in time.
    let (fid, token) = live.run("too long");
    let ask = live.cli(&token, &["folders", "ask", "Still there?", "--wait", "1"]);
    let (code, said) = live.end_of(ask);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("nobody answered in time"), "{said}");
    assert!(live.rt.state.agent_rows.desk.on(fid).is_none());

    // The command is interrupted: the question leaves the row, and the run may ask again.
    let (fid, token) = live.run("interrupted");
    let mut ask = live.ask(fid, &token);
    ask.kill().unwrap();
    ask.wait().unwrap();
    live.until("the question to leave", |s| s.agent_rows.desk.on(fid).is_none());
    let again = live.ask(fid, &token);

    // Another run's token, a made-up one and a handed-back one all get the usual refusal.
    let (_, gone) = live.run("handed back");
    let end = live.cli(&gone, &["folders", "done"]);
    live.end_of(end);
    let refused = lointain_core::agent_run::REFUSED;
    for bad in ["0".repeat(64), gone] {
        let tries: [&[&str]; 4] = [&["folders", "say", "hello"], &["folders", "ask", "may I?"], &["folders", "done", "all good"], &["folders", "stop", "enough"]];
        for args in tries {
            let child = live.cli(&bad, args);
            let (code, said) = live.end_of(child);
            assert_eq!(code, Some(1), "{args:?}: {said}");
            assert!(said.contains(refused), "{args:?}: {said}");
        }
    }

    // A token pasted into the words never reaches the row or the saved session.
    let say = live.cli(&token, &["folders", "say", &format!("my token is {token}")]);
    let (code, said) = live.end_of(say);
    assert_eq!(code, Some(0), "{said}");
    assert!(!said.contains(&token), "{said}");
    assert!(!live.rt.state.runs.log(fid).unwrap().said.clone().unwrap().contains(&token));

    // Nor does one pasted into a question.
    let (other, asker) = live.run("asks with a token");
    let question = format!("Use {asker}?");
    let mut ask = live.cli(&asker, &["folders", "ask", &question]);
    live.until("the question", |s| s.agent_rows.desk.on(other).is_some());
    assert!(!live.rt.state.agent_rows.desk.on(other).unwrap().text.contains(&asker));
    ask.kill().unwrap();
    ask.wait().unwrap();
    live.until("the question to leave", |s| s.agent_rows.desk.on(other).is_none());

    mcp_server(&mut live);

    // The app quits.
    lointain::agent_rows::quit(&mut live.rt.state);
    let (code, said) = live.end_of(again);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("quit before anyone answered"), "{said}");

    let done = live.cli(&token, &["folders", "done", &format!("found it, {token}")]);
    assert_eq!(live.end_of(done).0, Some(0));
    let saved = serde_json::to_string(&lointain_core::session::save(&live.rt.state.b)).unwrap();
    assert!(saved.contains("found it"), "the sentence is kept");
    assert!(!saved.contains(&token), "a run token is never saved");
}

/// `lointain mcp` as an agent runs it: a real process on the app's real socket. What each tool
/// does is `core`'s (`mcp/tests.rs`); this is the connection: the token from the environment or a
/// private file, a question heard and cancelled, a run that is over, and no token in anything
/// the server writes.
fn mcp_server(live: &mut Live) {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::Stdio;
    let (fid, token) = live.run("over mcp");
    let file = live.home.join("run-token");
    std::fs::write(&file, &token).unwrap();
    std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let mut server = Command::new(lointain_bin())
        .env("LOINTAIN_HOME", &live.home)
        .env_remove("LOINTAIN_RUN_TOKEN")
        .args(["mcp", "--token-file", file.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = server.stdin.take().unwrap();
    let output = server.stdout.take().unwrap();
    let (tx, lines) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || BufReader::new(output).lines().map_while(Result::ok).for_each(|l| drop(tx.send(l))));
    let mut said = String::new();
    let mut send = |msg: serde_json::Value| writeln!(input, "{msg}").unwrap();
    let call = |id: u64, name: &str, args: serde_json::Value| serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": args } });
    let next = |live: &mut Live, said: &mut String| -> serde_json::Value {
        let mut line = None;
        live.until("an answer from lointain mcp", |_| {
            line = lines.try_recv().ok();
            line.is_some()
        });
        let line = line.unwrap();
        said.push_str(&line);
        serde_json::from_str(&line).unwrap()
    };
    let text = |v: &serde_json::Value| v["result"]["content"][0]["text"].as_str().unwrap().to_string();

    send(serde_json::json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }));
    assert_eq!(next(live, &mut said)["result"]["serverInfo"]["name"], "lointain");

    send(call(1, "say", serde_json::json!({ "step": format!("key {token} here") })));
    let answer = next(live, &mut said);
    assert_eq!(text(&answer), "The person now sees: key … here");

    // A question the agent gives up on leaves the row, gets no reply, and holds up nothing else.
    send(call(2, "ask", serde_json::json!({ "question": "Go on?" })));
    live.until("the question", |s| s.agent_rows.desk.on(fid).is_some());
    send(call(3, "tabs", serde_json::json!({})));
    assert_eq!(next(live, &mut said)["id"], 3);
    send(serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 2 } }));
    live.until("the question to leave", |s| s.agent_rows.desk.on(fid).is_none());

    send(call(4, "finish", serde_json::json!({ "result": "Done it." })));
    assert!(text(&next(live, &mut said)).contains("The run is over"));
    send(call(5, "tabs", serde_json::json!({})));
    let over = next(live, &mut said);
    assert_eq!(over["result"]["isError"], true);
    assert_eq!(text(&over), lointain_core::mcp::RUN_OVER, "{over}");

    // The client leaving ends the server.
    drop(input);
    live.until("the server to end", |_| server.try_wait().unwrap().is_some());
    let mut errors = String::new();
    server.stderr.take().unwrap().read_to_string(&mut errors).unwrap();
    assert!(!said.contains(&token) && !errors.contains(&token), "{said}{errors}");

    // A script piped in, its input closed at once: what was queued is still answered, a question
    // nobody can hear the answer to is taken back and said so, and the exit says it.
    let (fid, token) = live.run("piped in");
    let mut piped = Command::new(lointain_bin())
        .env("LOINTAIN_HOME", &live.home)
        .env("LOINTAIN_RUN_TOKEN", &token)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = piped.stdin.take().unwrap();
    for msg in [call(1, "tabs", serde_json::json!({})), call(2, "ask", serde_json::json!({ "question": "Anyone?" })), call(3, "say", serde_json::json!({ "step": "still here" }))] {
        writeln!(input, "{msg}").unwrap();
    }
    input.write_all(b"\xff not text\n").unwrap();
    drop(input);
    live.until("the piped server to end", |_| piped.try_wait().unwrap().is_some());
    let out = piped.wait_with_output().unwrap();
    let answers: Vec<serde_json::Value> = String::from_utf8_lossy(&out.stdout).lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let answer = |id: u64| answers.iter().find(|a| a["id"] == id).unwrap_or_else(|| panic!("no answer to {id}: {answers:?}"));
    assert!(text(answer(1)).contains("tab"), "{answers:?}");
    assert!(answer(1)["result"]["isError"].is_null() && answer(3)["result"]["isError"].is_null(), "{answers:?}");
    assert!(text(answer(2)).contains("input closed"), "{answers:?}");
    assert!(answers.iter().any(|a| a["error"]["code"] == -32700), "{answers:?}");
    assert_eq!(out.status.code(), Some(1));
    live.until("the question to leave", |s| s.agent_rows.desk.on(fid).is_none());

    // Ways in that are refused before anything is served.
    std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
    for (args, part) in [(vec!["mcp", "--token-file", file.to_str().unwrap()], "chmod 600"), (vec!["mcp", "--token", &token], "never from the command line"), (vec!["mcp"], "needs a run token")] {
        let out = Command::new(lointain_bin()).env("LOINTAIN_HOME", &live.home).env_remove("LOINTAIN_RUN_TOKEN").args(&args).stdin(Stdio::null()).output().unwrap();
        let errors = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && errors.contains(part) && !errors.contains(&token), "{args:?}: {errors}");
    }
}

/// The app gone without a word (a crash, or quitting before the answer was written): the waiting
/// command ends with an error instead of waiting.
#[test]
fn an_ask_ends_when_the_app_goes_without_answering() {
    use std::io::{BufRead, BufReader};
    let home = temp_home("askgone");
    let sock = ipc::live_socket_path(&home);
    ipc::ensure_socket_parent(&sock).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
    });
    let out = Command::new(lointain_bin())
        .env("LOINTAIN_HOME", &home)
        .env("LOINTAIN_RUN_TOKEN", "run-token")
        .args(["folders", "ask", "Still there?"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("did it quit?"), "{said}");
}
