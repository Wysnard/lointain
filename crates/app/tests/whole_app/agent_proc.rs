//! A task's process as the app starts it, against the stand-in `tests/fake_claude.py` (no model):
//! how each ending is told, and that nothing it started is left, whatever ended it.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use lointain::agent_proc::{self, Job, Msg};
use lointain_core::agent_setup::Found;
use lointain_core::agent_task::Outcome;

fn fake() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fake_claude.py")
}

const TOKEN: &str = "5ca1ab1e5ca1ab1e5ca1ab1e5ca1ab1e5ca1ab1e5ca1ab1e5ca1ab1e5ca1ab1e";

fn job(task: &str, program: PathBuf) -> Job {
    Job { program: Some(program), lointain: PathBuf::from(env!("CARGO_BIN_EXE_lointain")), home: std::env::temp_dir().join("lointain-no-browser-here"), token: TOKEN.into(), task: task.into() }
}

struct Ran {
    msgs: mpsc::Receiver<Msg>,
    handle: agent_proc::Handle,
}

/// A test that failed part way leaves no process behind either.
impl Drop for Ran {
    fn drop(&mut self) {
        self.handle.kill_now();
    }
}

fn start(task: &str) -> Ran {
    let (tx, msgs) = mpsc::channel();
    let handle = agent_proc::start(job(task, fake()), move |m| {
        let _ = tx.send(m);
    });
    Ran { msgs, handle }
}

/// Every message until the processes are gone.
fn rest(ran: &Ran) -> Vec<Msg> {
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

fn ended(msgs: &[Msg]) -> &Result<String, (Outcome, Option<String>)> {
    let over: Vec<_> = msgs.iter().filter_map(|m| if let Msg::Over(end) = m { Some(end) } else { None }).collect();
    assert_eq!(over.len(), 1, "one ending: {msgs:?}");
    assert_eq!(msgs.last(), Some(&Msg::Gone { alive: vec![] }), "nothing left: {msgs:?}");
    over[0]
}

fn outcome(task: &str) -> Outcome {
    let ran = start(task);
    let msgs = rest(&ran);
    ended(&msgs).as_ref().expect_err("no answer").0
}

/// A file the stand-in writes the ids of what it starts into.
struct Pids(PathBuf);

impl Pids {
    fn new(tag: &str) -> Pids {
        let path = std::env::temp_dir().join(format!("lointain-task-pids-{tag}-{}", std::process::id()));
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
    let ran = start("answer The ferry leaves at 17:45.");
    let msgs = rest(&ran);
    assert_eq!(msgs.first(), Some(&Msg::Locked));
    assert_eq!(ended(&msgs), &Ok("The ferry leaves at 17:45.".to_string()));
}

#[test]
fn each_way_claude_code_fails_is_told_apart() {
    for (task, want) in [
        ("signedout", Outcome::NotSignedIn),
        ("limit", Outcome::PlanLimit),
        ("offline", Outcome::Offline),
        ("outdated", Outcome::Outdated),
        ("crash", Outcome::Crashed),
        ("list Bash", Outcome::Unlocked),
        ("list mcp__gmail__send", Outcome::Unlocked),
        ("tool Bash", Outcome::Unlocked),
    ] {
        assert_eq!(outcome(task), want, "{task}");
    }
    let gone = agent_proc::start(job("x", PathBuf::from("/nonexistent/claude")), {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || assert_eq!(rx.recv(), Ok(Msg::Over(Err((Outcome::NotInstalled, None))))));
        move |m| {
            let _ = tx.send(m);
        }
    });
    drop(gone);
}

#[test]
fn a_claude_that_says_it_is_signed_out_is_not_given_the_task() {
    let dir = std::env::temp_dir().join(format!("lointain-signed-out-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(fake(), dir.join("claude")).unwrap();
    std::fs::write(dir.join("FAKE_SIGNED_OUT"), "").unwrap();
    let (tx, msgs) = mpsc::channel();
    let handle = agent_proc::start(job("answer it got the task", dir.join("claude")), move |m| {
        let _ = tx.send(m);
    });
    let msgs = rest(&Ran { msgs, handle });
    assert_eq!(ended(&msgs), &Err((Outcome::NotSignedIn, None)), "{msgs:?}");

    // The welcome's look finds what a task would.
    assert_eq!(agent_proc::check(Some(&dir.join("claude"))), Found::SignedOut);
    std::fs::remove_file(dir.join("FAKE_SIGNED_OUT")).unwrap();
    assert_eq!(agent_proc::check(Some(&dir.join("claude"))), Found::Ready);
    std::fs::write(dir.join("claude"), "#!/bin/sh\necho 'unknown command auth' >&2\nexit 1\n").unwrap();
    assert_eq!(agent_proc::check(Some(&dir.join("claude"))), Found::Unsure);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(agent_proc::check(Some(&dir.join("claude"))), Found::NotInstalled);
}

#[test]
fn stopping_ends_a_hung_task_and_everything_it_started() {
    let pids = Pids::new("stop");
    let ran = start(&format!("pids {}; child; grandchild; hang", pids.0.display()));
    assert_eq!(ran.msgs.recv_timeout(Duration::from_secs(30)), Ok(Msg::Locked));
    pids.wait_for(2);
    let stopped = Instant::now();
    ran.handle.stop();
    let msgs = rest(&ran);
    assert!(stopped.elapsed() < Duration::from_secs(8), "{:?}", stopped.elapsed());
    assert_eq!(msgs, [Msg::Gone { alive: vec![] }]);
    assert_eq!(pids.alive(), Vec::<i32>::new());
}

#[test]
fn a_task_that_ends_by_itself_takes_what_it_left_with_it() {
    let pids = Pids::new("end");
    let ran = start(&format!("pids {}; child; grandchild; sleep 1; answer done", pids.0.display()));
    let msgs = rest(&ran);
    assert_eq!(ended(&msgs), &Ok("done".to_string()));
    assert_eq!(pids.all().len(), 2);
    assert_eq!(pids.alive(), Vec::<i32>::new());
}

#[test]
fn quitting_has_ended_the_processes_by_the_time_it_returns_and_the_token_is_nowhere_to_be_read() {
    let pids = Pids::new("quit");
    let ran = start(&format!("pids {}; child; grandchild; hang", pids.0.display()));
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

#[test]
fn claude_installed_by_a_node_version_manager_is_found_newest_first() {
    use std::os::unix::fs::PermissionsExt;
    let home = std::env::temp_dir().join(format!("lointain-nvm-{}", std::process::id()));
    for v in ["v9.0.0", "v22.11.0"] {
        let bin = home.join(".nvm/versions/node").join(v).join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("claude"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(bin.join("claude"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let found = agent_proc::find_in("/nowhere", &home);
    // A real install elsewhere on this Mac comes before a version manager's.
    let newest = home.join(".nvm/versions/node/v22.11.0/bin/claude");
    assert!(found.as_ref().is_some_and(|f| *f == newest || !f.starts_with(&home)), "{found:?}");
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
    let mut left = std::process::Command::new(fake()).env("LOINTAIN_TASK", &marker).args(["--mcp-config", "/dev/null"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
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
