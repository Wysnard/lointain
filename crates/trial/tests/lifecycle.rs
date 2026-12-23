//! The driver's promise, with a stand-in agent and a stand-in Lointain (no model, no browser):
//! however a run ends, its row says so, and no process of the agent's is left.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lointain_agent_trial::agents::{Agent, Route};
use lointain_agent_trial::drive::{self, Ending, Options, Report};
use lointain_core::cli::{FolderCmd, FolderInfo, IpcRequest, IpcResponse};
use serde_json::json;

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// The one run of a stand-in Lointain.
#[derive(Default)]
struct Row {
    started: bool,
    done: bool,
    stopped: bool,
    result: Option<String>,
    let_go: bool,
}

struct Lointain {
    dir: PathBuf,
    row: Arc<Mutex<Row>>,
    gone: Arc<AtomicBool>,
}

impl Lointain {
    /// A socket that answers as Lointain does for one run, and a `lointain` that says where it is.
    fn start() -> Lointain {
        let dir = PathBuf::from(format!("/tmp/lat-{}", &lointain_agent_trial::random_hex()[..10]));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let status = json!({ "running": true, "pid": 1, "config_dir": dir, "socket": socket, "active_space": null, "active_tab": null, "spaces": 1, "tabs": 0 });
        std::fs::write(dir.join("lointain"), format!("#!/bin/sh\necho '{status}'\n")).unwrap();
        std::fs::set_permissions(dir.join("lointain"), std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        let (row, gone) = (Arc::new(Mutex::new(Row::default())), Arc::new(AtomicBool::new(false)));
        let (rows, quit) = (row.clone(), gone.clone());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                if quit.load(Ordering::Acquire) {
                    return;
                }
                let mut line = String::new();
                if BufReader::new(&stream).read_line(&mut line).is_err() {
                    continue;
                }
                let Ok(req) = serde_json::from_str::<IpcRequest>(&line) else { continue };
                let resp = answer(&mut rows.lock().unwrap(), req);
                let _ = writeln!(stream, "{}", serde_json::to_string(&resp).unwrap());
            }
        });
        Lointain { dir, row, gone }
    }

    /// Lointain quits: its socket goes.
    fn quit(&self) {
        self.gone.store(true, Ordering::Release);
        let _ = std::os::unix::net::UnixStream::connect(self.dir.join("sock"));
        let _ = std::fs::remove_file(self.dir.join("sock"));
    }

    fn options(&self, how: &str) -> Options {
        Options {
            agent: Agent::Fake,
            route: Route::Acp,
            task: "find the ferry".into(),
            home: self.dir.clone(),
            lointain: self.dir.join("lointain"),
            adapters: self.dir.clone(),
            out: self.dir.join("out"),
            timeout: Duration::from_secs(30),
            cancel_after: None,
            model: Some(how.into()),
            unlocked: false,
            program: Some(env!("CARGO_BIN_EXE_fake-agent").into()),
            stub: None,
            signed_out: false,
            own_nothing: false,
            quit_after: None,
            live: false,
        }
    }

    fn run(&self, opts: &Options) -> Report {
        drive::run(opts).unwrap()
    }
}

impl Drop for Lointain {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn answer(row: &mut Row, req: IpcRequest) -> IpcResponse {
    let folder = |row: &Row| FolderInfo { id: 3, name: "Trial".into(), space: "Personal".into(), section: "regular".into(), tabs: vec![], color: None, agent: Some("fake".into()), done: row.done, result: row.result.clone() };
    match req {
        IpcRequest::Folder { cmd: FolderCmd::New { .. } } => {
            row.started = true;
            let mut data = serde_json::to_value(folder(row)).unwrap();
            data["token"] = json!(TOKEN);
            IpcResponse::ok(data)
        }
        IpcRequest::Folder { cmd: FolderCmd::List { .. } } => IpcResponse::ok(if row.let_go { vec![] } else { vec![folder(row)] }),
        IpcRequest::AsAgent { token, req } if &*token == TOKEN && !row.done => match *req {
            IpcRequest::Folder { cmd: FolderCmd::DoneWith { result } } => {
                (row.done, row.result) = (true, Some(result));
                IpcResponse::ok(folder(row))
            }
            IpcRequest::Folder { cmd: FolderCmd::StopWith { result } } => {
                (row.done, row.stopped, row.result) = (true, true, Some(result));
                IpcResponse::ok(folder(row))
            }
            _ => IpcResponse::err("not in this stand-in"),
        },
        IpcRequest::AsAgent { .. } => IpcResponse::err(lointain_core::agent_run::REFUSED),
        IpcRequest::Tabs { .. } => IpcResponse::ok(Vec::<()>::new()),
        _ => IpcResponse::err("not in this stand-in"),
    }
}

/// Every process of the agent is gone, and the token showed nowhere.
fn clean(report: &Report) {
    let left = report.leftovers.as_ref().expect("an agent was started");
    assert!(left.alive.is_empty(), "left running: {left:?}");
    assert!(left.seen >= 1, "{left:?}");
    assert!(!report.token_seen, "the token showed");
    assert!(!std::fs::read_to_string(&report.transcript).unwrap().contains(TOKEN));
}

fn row(lointain: &Lointain) -> (bool, bool, Option<String>) {
    let row = lointain.row.lock().unwrap();
    (row.done, row.stopped, row.result.clone())
}

#[test]
fn an_answer_ends_the_run_with_its_first_sentence() {
    let lointain = Lointain::start();
    let report = lointain.run(&lointain.options("answer"));
    assert_eq!(report.ending, Ending::Answered);
    assert_eq!(row(&lointain), (true, false, Some("The ferry leaves at 17:45.".into())));
    assert_eq!(report.sentence.as_deref(), Some("The ferry leaves at 17:45."));
    assert_eq!(report.leftovers.as_ref().unwrap().killed, 0, "it left by itself");
    clean(&report);
}

#[test]
fn a_permission_request_is_refused() {
    let lointain = Lointain::start();
    let report = lointain.run(&lointain.options("permission"));
    assert_eq!(report.asked_permission, ["rm -rf /"]);
    assert_eq!(report.words.last().map(String::as_str), Some("Permission: no."));
    clean(&report);
}

#[test]
fn an_agent_that_is_not_signed_in_or_crashes_stops_the_run_and_says_so() {
    let lointain = Lointain::start();
    let report = lointain.run(&lointain.options("signed-out"));
    assert!(matches!(report.ending, Ending::NotSignedIn { .. }), "{:?}", report.ending);
    assert_eq!(row(&lointain), (true, true, Some("fake is not signed in.".into())));
    clean(&report);

    let lointain = Lointain::start();
    let report = lointain.run(&lointain.options("crash"));
    assert!(matches!(&report.ending, Ending::Crashed { why } if why.contains('9')), "{:?}", report.ending);
    assert_eq!(row(&lointain), (true, true, Some("fake stopped unexpectedly.".into())));
    clean(&report);
}

#[test]
fn a_timeout_or_a_cancel_stops_the_agent_even_one_that_ignores_it() {
    for how in ["hang", "deaf", "silent"] {
        let lointain = Lointain::start();
        let mut opts = lointain.options(how);
        opts.cancel_after = Some(Duration::from_millis(700));
        let started = Instant::now();
        let report = lointain.run(&opts);
        assert_eq!(report.ending, Ending::Cancelled, "{how}");
        assert_eq!(row(&lointain), (true, true, Some("Cancelled.".into())), "{how}");
        assert!(started.elapsed() < Duration::from_secs(25), "{how}: {:?}", started.elapsed());
        clean(&report);
    }
    let lointain = Lointain::start();
    let mut opts = lointain.options("hang");
    opts.timeout = Duration::from_millis(800);
    let started = Instant::now();
    let report = lointain.run(&opts);
    assert_eq!(report.ending, Ending::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(25), "{:?}", started.elapsed());
    assert_eq!(row(&lointain), (true, true, Some("Stopped: it took too long.".into())));
    clean(&report);
}

#[test]
fn a_cancelled_runs_row_ends_before_the_agent_does() {
    let lointain = Lointain::start();
    let mut opts = lointain.options("deaf");
    opts.cancel_after = Some(Duration::from_millis(500));
    let started = Instant::now();
    let ended = std::thread::scope(|scope| {
        let ended = scope.spawn(|| {
            while !lointain.row.lock().unwrap().done && started.elapsed() < Duration::from_secs(30) {
                std::thread::sleep(Duration::from_millis(50));
            }
            started.elapsed()
        });
        lointain.run(&opts);
        ended.join().unwrap()
    });
    // The agent ignores the cancel and even its input closing, so it lives for seconds more
    // whenever the cancel lands; its run is over before that.
    assert!(ended < Duration::from_secs(8) && started.elapsed() > ended + Duration::from_secs(2), "row ended at {ended:?} of {:?}", started.elapsed());
}

#[test]
fn a_process_that_leaves_the_group_is_still_found_and_killed() {
    let lointain = Lointain::start();
    let report = lointain.run(&lointain.options("orphan"));
    let left = report.leftovers.clone().unwrap();
    assert!(left.killed >= 1 && left.seen >= 2, "{left:?}");
    clean(&report);
}

#[test]
fn the_person_ending_the_run_or_lointain_quitting_stops_the_agent() {
    for (quit, expect) in [(false, Ending::RunEnded), (true, Ending::LointainGone)] {
        let lointain = Lointain::start();
        let opts = lointain.options("hang");
        let report = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !lointain.row.lock().unwrap().started {
                    std::thread::sleep(Duration::from_millis(20));
                }
                std::thread::sleep(Duration::from_millis(500));
                if quit {
                    lointain.quit();
                } else {
                    lointain.row.lock().unwrap().let_go = true;
                }
            });
            lointain.run(&opts)
        });
        assert_eq!(report.ending, expect);
        clean(&report);
    }
}

#[test]
fn an_agent_that_shows_a_tool_of_its_own_ends_the_run_as_unlocked() {
    let lointain = Lointain::start();
    let report = lointain.run(&lointain.options("unlocked"));
    assert_eq!(report.ending, Ending::Unlocked { tool: "Bash".into() });
    assert_eq!(row(&lointain), (true, true, Some("Stopped: fake had more than the browser tools.".into())));
    clean(&report);
}

#[test]
fn a_program_that_is_not_there_starts_no_run() {
    let lointain = Lointain::start();
    let mut opts = lointain.options("answer");
    opts.program = Some(lointain.dir.join("no-such-agent"));
    let report = lointain.run(&opts);
    assert!(matches!(report.ending, Ending::NotInstalled { .. }), "{:?}", report.ending);
    assert!(!lointain.row.lock().unwrap().started);
}

/// Closing the terminal hangs up the driver: the agent goes with it, and the run's row ends.
#[test]
fn a_hang_up_stops_the_agent_as_an_interrupt_does() {
    let lointain = Lointain::start();
    let out = lointain.dir.join("hup");
    let mut driver = std::process::Command::new(env!("CARGO_BIN_EXE_agent-trial"))
        .args(["run", "--agent", "fake", "--model", "deaf", "--task", "wait for me"])
        .args(["--home", lointain.dir.to_str().unwrap()])
        .args(["--lointain", lointain.dir.join("lointain").to_str().unwrap()])
        .args(["--out", out.to_str().unwrap()])
        .env("AGENT_TRIAL_FAKE_AGENT", env!("CARGO_BIN_EXE_fake-agent"))
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let begun = Instant::now();
    // The agent is at work once it has written into the transcript.
    while std::fs::metadata(out.join("transcript.jsonl")).map(|m| m.len()).unwrap_or(0) == 0 {
        assert!(begun.elapsed() < Duration::from_secs(20), "the agent never started");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(300));
    // SAFETY: the child is ours and still running.
    unsafe { libc::kill(driver.id() as libc::pid_t, libc::SIGHUP) };
    while driver.try_wait().unwrap().is_none() {
        assert!(begun.elapsed() < Duration::from_secs(40), "the driver did not end");
        std::thread::sleep(Duration::from_millis(50));
    }
    let report: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(out.join("report.json")).expect("a report is written")).unwrap();
    assert_eq!(report["report"]["leftovers"]["alive"], json!([]));
    assert!(lointain.row.lock().unwrap().done, "the run's row ended");
}

#[test]
fn a_stand_in_is_refused_where_there_is_none() {
    let lointain = Lointain::start();
    let mut opts = lointain.options("answer");
    (opts.agent, opts.stub) = (Agent::Claude, Some("http://127.0.0.1:1".into()));
    let Err(why) = drive::run(&opts) else { panic!("a stand-in Claude was started") };
    assert!(why.contains("stand-in"), "{why}");
    assert!(!lointain.row.lock().unwrap().started);
}

/// No real agent is started with more than the browser, whatever the options say.
#[test]
fn a_real_agent_is_never_started_unlocked_or_over_a_lock_that_fails() {
    let lointain = Lointain::start();
    for (agent, route, unlocked) in [(Agent::OpenCode, Route::Acp, true), (Agent::Claude, Route::Direct, true), (Agent::Codex, Route::Acp, false)] {
        let mut opts = lointain.options("answer");
        (opts.agent, opts.route, opts.unlocked) = (agent, route, unlocked);
        assert!(drive::run(&opts).is_err(), "{agent:?} {route:?} {unlocked}");
    }
    assert!(!lointain.row.lock().unwrap().started);
}
