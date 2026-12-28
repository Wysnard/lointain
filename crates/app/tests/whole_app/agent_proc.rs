//! A task's process as the app starts it, against the stand-ins `tests/fake_claude.py` and
//! `tests/fake_codex.py` (no model), each rule for both: how each ending is told, and that nothing it started is left, whatever ended it.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use lointain::agent_proc::{self, Job, Msg};
use lointain_core::agent_row::Provider;
use lointain_core::agent_setup::Found;
use lointain_core::agent_task::Outcome;

pub(crate) fn fake(agent: Provider) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fake_{}.py", agent.key()))
}

pub(crate) const TOKEN: &str = "5ca1ab1e5ca1ab1e5ca1ab1e5ca1ab1e5ca1ab1e5ca1ab1e5ca1ab1e5ca1ab1e";

fn job(agent: Provider, task: &str, program: PathBuf) -> Job {
    Job { agent, program: Some(program), lointain: PathBuf::from(env!("CARGO_BIN_EXE_lointain")), home: std::env::temp_dir().join("lointain-no-browser-here"), token: TOKEN.into(), task: task.into(), plan: None }
}

pub(crate) struct Ran {
    pub msgs: mpsc::Receiver<Msg>,
    pub handle: agent_proc::Handle,
}

/// A test that failed part way leaves no process behind either.
impl Drop for Ran {
    fn drop(&mut self) {
        self.handle.kill_now();
    }
}

fn start(agent: Provider, task: &str) -> Ran {
    start_at(agent, task, fake(agent))
}

fn start_at(agent: Provider, task: &str, program: PathBuf) -> Ran {
    let (tx, msgs) = mpsc::channel();
    let handle = agent_proc::start(job(agent, task, program), move |m| {
        let _ = tx.send(m);
    });
    Ran { msgs, handle }
}

/// Every message until the processes are gone.
pub(crate) fn rest(ran: &Ran) -> Vec<Msg> {
    let mut out = vec![];
    loop {
        let m = ran.msgs.recv_timeout(Duration::from_secs(60)).expect("the task ends");
        let gone = matches!(m, Msg::Gone { .. });
        out.push(m);
        if gone {
            return out;
        }
    }
}

pub(crate) fn ended(msgs: &[Msg]) -> &Result<String, (Outcome, Option<String>)> {
    let over: Vec<_> = msgs.iter().filter_map(|m| if let Msg::Over(end) = m { Some(end) } else { None }).collect();
    assert_eq!(over.len(), 1, "one ending: {msgs:?}");
    assert_eq!(msgs.last(), Some(&Msg::Gone { alive: vec![] }), "nothing left: {msgs:?}");
    over[0]
}

fn outcome(agent: Provider, task: &str) -> Outcome {
    let ran = start(agent, task);
    let msgs = rest(&ran);
    ended(&msgs).as_ref().expect_err("no answer").0
}

/// A file the stand-in writes the ids of what it starts into.
struct Pids(PathBuf);

impl Pids {
    fn new(agent: Provider, tag: &str) -> Pids {
        let path = std::env::temp_dir().join(format!("lointain-task-pids-{}-{tag}-{}", agent.key(), std::process::id()));
        let _ = std::fs::remove_file(&path);
        Pids(path)
    }

    fn all(&self) -> Vec<i32> {
        std::fs::read_to_string(&self.0).unwrap_or_default().lines().filter_map(|l| l.parse().ok()).collect()
    }

    /// The ones still running.
    fn alive(&self) -> Vec<i32> {
        let out = std::process::Command::new("/bin/ps").args(["-axo", "pid=,stat="]).output().unwrap();
        let running: Vec<i32> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| {
                let mut f = l.split_whitespace();
                let pid = f.next()?.parse().ok()?;
                (!f.next()?.starts_with('Z')).then_some(pid)
            })
            .collect();
        self.all().into_iter().filter(|p| running.contains(p)).collect()
    }

    fn wait_for(&self, n: usize) {
        let until = Instant::now() + Duration::from_secs(20);
        while self.all().len() < n && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(self.all().len(), n, "started");
        // Long enough for the app to have looked at what its task started.
        std::thread::sleep(Duration::from_millis(900));
    }
}

impl Drop for Pids {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn a_task_that_answers_gives_its_words_and_leaves_nothing() {
    for agent in Provider::ALL {
        let ran = start(agent, "answer The ferry leaves at 17:45.");
        let msgs = rest(&ran);
        assert_eq!(msgs.first(), Some(&Msg::Locked), "{agent:?}");
        assert_eq!(ended(&msgs), &Ok("The ferry leaves at 17:45.".to_string()));
    }
}

#[test]
fn each_way_an_agent_fails_is_told_apart() {
    let both = [
        ("signedout", Outcome::NotSignedIn),
        ("limit", Outcome::PlanLimit),
        ("offline", Outcome::Offline),
        ("outdated", Outcome::Outdated),
        ("crash", Outcome::Crashed),
        ("tool Bash", Outcome::Unlocked),
    ];
    let own = [(Provider::Claude, "list Bash"), (Provider::Claude, "list mcp__gmail__send"), (Provider::Codex, "run")].map(|(agent, task)| (agent, task, Outcome::Unlocked));
    for (agent, task, want) in Provider::ALL.into_iter().flat_map(|agent| both.map(|(task, want)| (agent, task, want))).chain(own) {
        assert_eq!(outcome(agent, task), want, "{agent:?} {task}");
    }
    for agent in Provider::ALL {
        let ran = start_at(agent, "x", PathBuf::from("/nonexistent/agent"));
        assert_eq!(ended(&rest(&ran)), &Err((Outcome::NotInstalled, None)));
    }
}

/// A Codex in a folder of its own, where files next to it change how it starts.
pub(crate) struct Own(pub PathBuf);

impl Own {
    pub(crate) fn new(tag: &str) -> Own {
        let dir = std::env::temp_dir().join(format!("lointain-own-codex-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(fake(Provider::Codex), dir.join("codex")).unwrap();
        Own(dir)
    }

    pub(crate) fn with(tag: &str, file: &str) -> Own {
        let own = Own::new(tag);
        std::fs::write(own.0.join(file), "").unwrap();
        own
    }

    pub(crate) fn codex(&self) -> PathBuf {
        self.0.join("codex")
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_codex_that_does_not_confirm_the_lock_is_never_given_the_task() {
    let told = std::env::temp_dir().join(format!("lointain-codex-told-{}", std::process::id()));
    let _ = std::fs::remove_file(&told);
    for (file, want) in [("FAKE_UNLOCKED", Outcome::Outdated), ("FAKE_OLD", Outcome::Outdated), ("FAKE_SIGNED_OUT", Outcome::NotSignedIn)] {
        let own = Own::with(file, file);
        let ran = start_at(Provider::Codex, &format!("log {}; say it got the task; answer x", told.display()), own.codex());
        let msgs = rest(&ran);
        assert_eq!(ended(&msgs).as_ref().map_err(|e| e.0), Err(want), "{file}: {msgs:?}");
        assert!(!msgs.contains(&Msg::Locked), "{file}");
        assert!(!told.exists(), "{file}: it did what the task said");
    }
}

#[test]
fn codex_has_lointain_s_ten_tools_and_no_approval() {
    let ran = start(Provider::Codex, "tools");
    assert_eq!(ended(&rest(&ran)), &Ok("ask click finish open read say screenshot scroll tabs type".to_string()));
    let ran = start(Provider::Codex, "approve");
    assert_eq!(ended(&rest(&ran)), &Ok("refused".to_string()));
}

#[test]
fn whether_codex_is_signed_in_is_what_it_says_itself() {
    let look = |own: &Own| agent_proc::check(Provider::Codex, Some(own.codex()), None);
    let own = Own::with("look", "FAKE_SIGNED_OUT");
    assert_eq!(look(&own), Found::SignedOut);
    std::fs::remove_file(own.0.join("FAKE_SIGNED_OUT")).unwrap();
    assert_eq!(look(&own), Found::Ready);
    std::fs::write(own.0.join("FAKE_OLD"), "").unwrap();
    assert_eq!(look(&own), Found::Unsure);
    std::fs::remove_file(own.codex()).unwrap();
    assert_eq!(look(&own), Found::NotInstalled);
}

#[test]
fn a_claude_that_says_it_is_signed_out_is_not_given_the_task() {
    let dir = std::env::temp_dir().join(format!("lointain-signed-out-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(fake(Provider::Claude), dir.join("claude")).unwrap();
    std::fs::write(dir.join("FAKE_SIGNED_OUT"), "").unwrap();
    let (tx, msgs) = mpsc::channel();
    let handle = agent_proc::start(job(Provider::Claude, "answer it got the task", dir.join("claude")), move |m| {
        let _ = tx.send(m);
    });
    let msgs = rest(&Ran { msgs, handle });
    assert_eq!(ended(&msgs), &Err((Outcome::NotSignedIn, None)), "{msgs:?}");

    // The welcome's look finds what a task would.
    assert_eq!(agent_proc::check(Provider::Claude, Some(dir.join("claude")), None), Found::SignedOut);
    std::fs::remove_file(dir.join("FAKE_SIGNED_OUT")).unwrap();
    assert_eq!(agent_proc::check(Provider::Claude, Some(dir.join("claude")), None), Found::Ready);
    std::fs::write(dir.join("claude"), "#!/bin/sh\necho 'unknown command auth' >&2\nexit 1\n").unwrap();
    assert_eq!(agent_proc::check(Provider::Claude, Some(dir.join("claude")), None), Found::Unsure);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(agent_proc::check(Provider::Claude, Some(dir.join("claude")), None), Found::NotInstalled);
}

#[test]
fn stopping_ends_a_hung_task_and_everything_it_started() {
    for agent in Provider::ALL {
        let pids = Pids::new(agent, "stop");
        let ran = start(agent, &format!("pids {}; child; grandchild; hang", pids.0.display()));
        assert_eq!(ran.msgs.recv_timeout(Duration::from_secs(30)), Ok(Msg::Locked));
        pids.wait_for(2);
        let stopped = Instant::now();
        ran.handle.stop();
        let msgs = rest(&ran);
        assert!(stopped.elapsed() < Duration::from_secs(8), "{:?}", stopped.elapsed());
        assert_eq!(msgs, [Msg::Gone { alive: vec![] }]);
        assert_eq!(pids.alive(), Vec::<i32>::new());
    }
}

#[test]
fn a_task_that_ends_by_itself_takes_what_it_left_with_it() {
    for agent in Provider::ALL {
        let pids = Pids::new(agent, "end");
        let ran = start(agent, &format!("pids {}; child; grandchild; sleep 1; answer done", pids.0.display()));
        let msgs = rest(&ran);
        assert_eq!(ended(&msgs), &Ok("done".to_string()));
        assert_eq!(pids.all().len(), 2);
        assert_eq!(pids.alive(), Vec::<i32>::new());
    }
}

#[test]
fn quitting_has_ended_the_processes_by_the_time_it_returns_and_the_token_is_nowhere_to_be_read() {
    for agent in Provider::ALL {
        let pids = Pids::new(agent, "quit");
        let ran = start(agent, &format!("pids {}; child; grandchild; hang", pids.0.display()));
        assert_eq!(ran.msgs.recv_timeout(Duration::from_secs(30)), Ok(Msg::Locked));
        pids.wait_for(2);
        // Only macOS's `ps` lists environments (`-E`).
        #[cfg(target_os = "macos")]
        {
            let out = std::process::Command::new("/bin/ps").args(["-axwwE", "-o", "command="]).output().unwrap();
            assert!(!String::from_utf8_lossy(&out.stdout).contains(TOKEN), "on a command line or in an environment");
        }
        ran.handle.kill_now();
        assert_eq!(pids.alive(), Vec::<i32>::new());
    }
}

#[test]
fn an_agent_installed_by_a_node_version_manager_is_found_newest_first() {
    use std::os::unix::fs::PermissionsExt;
    let home = std::env::temp_dir().join(format!("lointain-nvm-{}", std::process::id()));
    for agent in Provider::ALL {
    for v in ["v9.0.0", "v22.11.0"] {
        let bin = home.join(".nvm/versions/node").join(v).join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join(agent.key()), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(bin.join(agent.key()), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let found = agent_proc::find_in(agent, "/nowhere", &home);
    // A real install elsewhere on this Mac comes before a version manager's.
    let newest = home.join(".nvm/versions/node/v22.11.0/bin").join(agent.key());
    assert!(found.as_ref().is_some_and(|f| *f == newest || !f.starts_with(&home)), "{found:?}");
    }
    let _ = std::fs::remove_dir_all(&home);
}

// Leftovers are found by the mark in their environment, which only macOS's `ps` lists (`-E`).
#[cfg(target_os = "macos")]
#[test]
fn what_a_dead_lointain_left_running_is_ended_at_the_next_start() {
    let tmp = std::env::temp_dir().join(format!("lointain-sweep-{}", std::process::id()));
    let marker = format!("sweeptest{}", std::process::id());
    let dead = std::process::Command::new("/usr/bin/true").spawn().and_then(|mut c| c.wait().map(|_| c.id())).unwrap();
    let dirs = [(format!("lointain-task-{marker}"), dead), ("lointain-task-alive".to_string(), std::process::id())];
    for (name, owner) in &dirs {
        std::fs::create_dir_all(tmp.join(name)).unwrap();
        std::fs::write(tmp.join(name).join("owner"), owner.to_string()).unwrap();
        std::fs::write(tmp.join(name).join("run-token"), TOKEN).unwrap();
    }
    // Not an Apple binary: macOS hides those processes' environment from `ps`.
    let mut left = std::process::Command::new(fake(Provider::Claude)).env("LOINTAIN_TASK", &marker).args(["--mcp-config", "/dev/null"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while agent_proc::marked(&marker).is_empty() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!agent_proc::marked(&marker).is_empty(), "it runs");
    agent_proc::sweep_leftovers(&tmp);
    let gone = left.wait().unwrap();
    assert!(!gone.success(), "killed");
    assert!(!tmp.join(&dirs[0].0).exists(), "its token is gone");
    assert!(tmp.join(&dirs[1].0).exists(), "a live Lointain's run is left alone");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The tools' names as the model's API lists them, those of a group with the group's before them.
pub(crate) fn tool_names(tool: &serde_json::Value) -> Vec<String> {
    let name = tool["name"].as_str().or(tool["type"].as_str()).unwrap_or("?");
    match tool["tools"].as_array() {
        Some(inner) => inner.iter().flat_map(tool_names).map(|n| format!("{name}.{n}")).collect(),
        None => vec![name.to_string()],
    }
}

/// What the person's own Codex sends a model when a task starts, with their own settings, and no
/// model called: what is not Lointain's in it, and what of Lointain's is missing. Run after an update of Codex:
/// `cargo test -p lointain --test whole_app -- --ignored the_real_codex --nocapture`.
fn what_leaks(own: &Own) -> Vec<String> {
    let ran = start_at(Provider::Codex, "say ok", own.codex());
    let msgs = rest(&ran);
    assert_eq!(ended(&msgs), &Ok("ok".to_string()), "{msgs:?}");
    let sent: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(own.0.join("sent.json")).unwrap()).unwrap();
    let mut leaks = vec![];
    for body in &sent {
        let items = body["input"].as_array().unwrap();
        let extra = items.iter().filter(|i| i["type"] == "additional_tools").flat_map(|i| i["tools"].as_array().into_iter().flatten());
        let tools: Vec<String> = body["tools"].as_array().into_iter().flatten().chain(extra).flat_map(tool_names).collect();
        println!("sent: {} tools ({}), {} items", tools.len(), tools.join(", "), items.len());
        let ours = lointain_core::mcp::TOOL_NAMES;
        leaks.extend(tools.iter().filter(|t| !ours.contains(&t.strip_prefix("functions.").unwrap_or(t))).map(|t| format!("tool {t}")));
        leaks.extend(ours.iter().filter(|t| !tools.iter().any(|n| n.strip_prefix("functions.").unwrap_or(n) == **t)).map(|t| format!("no {t}")));
        // As for a person signed in with ChatGPT: the everyday model, at its own effort.
        if tools.len() == ours.len() {
            println!("model: {} {}", body["model"], body["reasoning"]);
            assert!(body["model"].as_str().is_some_and(|m| m.ends_with("-sol")), "{}", body["model"]);
        }
        let whole = body.to_string();
        let home = std::env::var("HOME").unwrap();
        for (what, mark) in [("the home folder", home.as_str()), ("AGENTS.md", "AGENTS.md"), ("a skill list", "# Using skills"), ("a command list", "Approved command prefixes")] {
            if whole.contains(mark) {
                leaks.push(what.into());
            }
        }
    }
    if own.0.join("notified").exists() {
        leaks.push("a turn told to the person's notify program".into());
    }
    leaks
}

/// The real Codex in `own`, before the stand-in model.
fn before_a_model(tag: &str, file: &str) -> Own {
    let own = Own::with(tag, file);
    std::fs::copy(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/codex_before_a_model.py"), own.codex()).unwrap();
    std::fs::write(own.0.join("real"), agent_proc::find(Provider::Codex).expect("Codex on this Mac").display().to_string()).unwrap();
    own
}

#[test]
#[ignore = "needs Codex on this Mac; calls no model"]
fn the_real_codex_says_soon_that_it_reaches_no_server() {
    let own = before_a_model("real-offline", "offline");
    let from = Instant::now();
    let ran = start_at(Provider::Codex, "say ok", own.codex());
    let msgs = rest(&ran);
    println!("offline after {:?}: {msgs:?}", from.elapsed());
    assert_eq!(ended(&msgs).as_ref().map_err(|e| e.0), Err(Outcome::Offline));
    assert!(from.elapsed() < Duration::from_secs(40), "{:?}", from.elapsed());
}

#[test]
#[ignore = "needs Codex on this Mac; calls no model"]
fn the_real_codex_is_locked() {
    let own = before_a_model("real", "x");
    assert_eq!(what_leaks(&own), Vec::<String>::new());
    let calls = std::fs::read_to_string(own.0.join("sent.json")).unwrap();
    assert!(calls.contains("function_call_output"), "a tool was called and its answer came back: {calls}");
    // The same without the lock is seen: this check can fail.
    std::fs::write(own.0.join("unlocked"), "").unwrap();
    let leaks = what_leaks(&own);
    println!("without the lock: {leaks:?}");
    assert!(leaks.iter().any(|l| l.starts_with("tool ")), "{leaks:?}");
}
