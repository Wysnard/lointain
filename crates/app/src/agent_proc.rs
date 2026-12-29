//! One task's agent, Claude Code or Codex, on a thread of its own: started locked to `lointain mcp`
//! (`lointain_core::claude_code`, `lointain_core::codex`), followed line by line, and ended with
//! everything it started. Nothing here runs on the UI thread but [`find`] (a few looks at the
//! disk), [`Handle::stop`] (a flag) and, at quit, [`Handle::kill_now`].
//!
//! Claude Code starts `lointain mcp` itself. Codex, locked, starts nothing: the `lointain mcp` of
//! its task is started here, and `codex::Session` passes the calls on.
//!
//! The run's token goes into a private file that `lointain mcp` reads, never onto a command line,
//! and nothing the agent prints is written anywhere.

use std::io::{BufRead, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lointain_core::agent_program;
use lointain_core::agent_row::Provider;
use lointain_core::agent_setup::Found;
use lointain_core::agent_task::Outcome;
use lointain_core::claude_code::{self, Event, Stream};
use lointain_core::codex::{self, Do, Session};

use crate::chatgpt;

/// Set in every process of one task, so that one that left its group is still found.
const MARKER: &str = "LOINTAIN_TASK";
/// How long the agent may take to say whether it is signed in.
const STATUS_WAIT: Duration = Duration::from_secs(20);
/// How long Codex may take from its start to being locked: it reads its settings and its account.
const START_WAIT: Duration = Duration::from_secs(60);
/// How long a finished turn's processes are given to end by themselves.
const END_GRACE: Duration = Duration::from_secs(3);
/// Between two looks at what the task has started.
const FAMILY_EVERY: Duration = Duration::from_millis(500);

/// What one task starts with.
pub struct Job {
    pub agent: Provider,
    /// Its program ([`find`]); `None` when it is not on this Mac.
    pub program: Option<PathBuf>,
    /// The `lointain` program that serves the tools.
    pub lointain: PathBuf,
    /// The profile of the browser to drive.
    pub home: PathBuf,
    /// The run's token.
    pub token: String,
    /// The person's words.
    pub task: String,
    /// Codex runs on the ChatGPT account connected in the profile `home`, asked for here.
    pub plan: Option<chatgpt::Server>,
}

/// What the thread tells the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Msg {
    /// It listed its tools: all Lointain's. The task is under way.
    Locked,
    /// The turn is over: the agent's last words, or why there are none.
    Over(Result<String, (Outcome, Option<String>)>),
    /// Every process of the task has ended; the ids of any that would not.
    Gone { alive: Vec<u32> },
}

#[derive(Default)]
struct Shared {
    stop: bool,
    /// The processes started here, each of which leads a group, while the task runs.
    pids: Vec<u32>,
    marker: String,
    dir: Option<PathBuf>,
    /// Every process seen descending from the task's, with when each started (so that a number
    /// used again is never taken for one of them). One that leaves the group is known by this.
    family: Family,
}

type Family = std::collections::BTreeMap<u32, String>;

/// Every live process as (id, parent, group, start); a zombie is not live.
fn table() -> Vec<(u32, u32, u32, String)> {
    let out = Command::new("/bin/ps").args(["-axo", "pid=,ppid=,pgid=,stat=,lstart="]).stdin(Stdio::null()).stderr(Stdio::null()).output();
    let Ok(out) = out else { return vec![] };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let (pid, ppid, pgid) = (f.next()?.parse().ok()?, f.next()?.parse().ok()?, f.next()?.parse().ok()?);
            if f.next()?.starts_with('Z') {
                return None;
            }
            Some((pid, ppid, pgid, f.collect::<Vec<_>>().join(" ")))
        })
        .collect()
}

/// Adds to `family` what descends from `root` now.
fn look(root: u32, family: &mut Family) {
    let table = table();
    loop {
        let before = family.len();
        for (pid, ppid, pgid, started) in &table {
            if *pid == root || *pgid == root || family.contains_key(ppid) {
                family.entry(*pid).or_insert_with(|| started.clone());
            }
        }
        if family.len() == before {
            return;
        }
    }
}

/// The ones of `family` still running.
fn still(family: &Family) -> Vec<u32> {
    if family.is_empty() {
        return vec![];
    }
    table().into_iter().filter(|(pid, _, _, started)| family.get(pid) == Some(started)).map(|(pid, ..)| pid).collect()
}

/// The app's hold on one task.
#[derive(Clone, Default)]
pub struct Handle(Arc<Mutex<Shared>>);

impl Handle {
    fn shared(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Asks the task to end. Its processes are gone soon after; the thread does the work.
    pub fn stop(&self) {
        self.shared().stop = true;
    }

    fn stopped(&self) -> bool {
        self.shared().stop
    }

    /// Ends the task's processes before this returns: Lointain is quitting, and the thread will
    /// not get to it.
    pub fn kill_now(&self) {
        let (pids, marker, dir, mut family) = {
            let mut s = self.shared();
            s.stop = true;
            (s.pids.clone(), s.marker.clone(), s.dir.take(), s.family.clone())
        };
        if !pids.is_empty() {
            pids.iter().for_each(|&pid| look(pid, &mut family));
            pids.iter().for_each(|&pid| signal_group(pid, libc::SIGTERM));
            std::thread::sleep(Duration::from_millis(150));
            pids.iter().for_each(|&pid| signal_group(pid, libc::SIGKILL));
            for stray in still(&family).into_iter().chain(marked(&marker)) {
                signal(stray, libc::SIGKILL);
            }
        }
        if let Some(dir) = dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

fn signal(pid: u32, sig: i32) {
    if pid > 1 {
        // SAFETY: a plain signal to a process this task started or marked.
        #[allow(unsafe_code)]
        unsafe {
            libc::kill(pid as i32, sig)
        };
    }
}

fn signal_group(leader: u32, sig: i32) {
    if leader > 1 {
        // SAFETY: a plain signal to the group of a child this task started.
        #[allow(unsafe_code)]
        unsafe {
            libc::kill(-(leader as i32), sig)
        };
    }
}

/// Whether any process of `leader`'s group is left.
fn group_alive(leader: u32) -> bool {
    // SAFETY: signal 0 only asks.
    #[allow(unsafe_code)]
    unsafe {
        leader > 1 && libc::kill(-(leader as i32), 0) == 0
    }
}

/// The processes whose environment holds this task's marker.
pub fn marked(marker: &str) -> Vec<u32> {
    if marker.is_empty() {
        return vec![];
    }
    let needle = format!("{MARKER}={marker}");
    let out = Command::new("/bin/ps").args(["-axwwE", "-o", "pid=,stat=,command="]).stdin(Stdio::null()).stderr(Stdio::null()).output();
    let Ok(out) = out else { return vec![] };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.contains(&needle))
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let pid = f.next()?.parse().ok()?;
            (!f.next()?.starts_with('Z')).then_some(pid)
        })
        .collect()
}

fn random_name() -> String {
    crate::ipc::run_secret().map_or_else(|| std::process::id().to_string(), |b| b[..8].iter().map(|x| format!("{x:02x}")).collect())
}

/// The start of a run's folder name; the rest is its marker.
const DIR_PREFIX: &str = "lointain-task-";

/// Ends what a Lointain that crashed or was killed left running, and removes the run folders it
/// left, token and all. A folder whose Lointain still runs is left alone.
pub fn sweep_leftovers(tmp: &Path) {
    for entry in std::fs::read_dir(tmp).into_iter().flatten().filter_map(Result::ok) {
        let Some(marker) = entry.file_name().to_str().and_then(|n| n.strip_prefix(DIR_PREFIX)).map(str::to_string) else { continue };
        let dir = entry.path();
        let owner = std::fs::read_to_string(dir.join("owner")).ok().and_then(|t| t.trim().parse::<u32>().ok());
        let Some(owner) = owner else { continue };
        // SAFETY: signal 0 only asks.
        #[allow(unsafe_code)]
        let alive = owner == std::process::id() || unsafe { libc::kill(owner as i32, 0) == 0 };
        if alive {
            continue;
        }
        for pid in marked(&marker) {
            signal(pid, libc::SIGKILL);
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A folder only this user can read, gone when dropped.
struct RunDir(PathBuf);

impl RunDir {
    fn new(name: &str) -> std::io::Result<RunDir> {
        let dir = std::env::temp_dir().join(format!("{DIR_PREFIX}{name}"));
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        // The real path: programs disagree about symbolic links.
        let dir = std::fs::canonicalize(&dir)?;
        for sub in ["work", "tmp"] {
            std::fs::create_dir(dir.join(sub))?;
        }
        // Whose run this is, so that a later start can tell an abandoned one.
        std::fs::write(dir.join("owner"), std::process::id().to_string())?;
        Ok(RunDir(dir))
    }

    fn private(&self, name: &str, text: &str) -> std::io::Result<PathBuf> {
        let path = self.0.join(name);
        std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?.write_all(text.as_bytes())?;
        Ok(path)
    }
}

impl Drop for RunDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn runs_as_program(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The program of `agent`: the first in the places it is installed.
pub fn find(agent: Provider) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    find_in(agent, &std::env::var("PATH").unwrap_or_default(), &home)
}

/// The program of `agent` in the search path or `home`: the usual places, then each version of
/// Node, newest first.
pub fn find_in(agent: Provider, path: &str, home: &Path) -> Option<PathBuf> {
    let versioned = agent_program::VERSIONED.iter().flat_map(|(root, bin)| {
        let root = home.join(root);
        let names = std::fs::read_dir(&root).into_iter().flatten().filter_map(|e| e.ok()?.file_name().into_string().ok()).collect();
        agent_program::newest_first(names).into_iter().map(move |v| root.join(v).join(bin).join(agent.key()))
    });
    agent_program::places(agent, path, home).into_iter().chain(versioned).find(|p| runs_as_program(p))
}

/// What of the person's own Claude Code settings signs it in, read from its `settings.json`.
fn carried_settings() -> Option<String> {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".claude")))?;
    let text = std::fs::read_to_string(dir.join("settings.json")).ok()?;
    claude_code::carried_settings(&serde_json::from_str(&text).ok()?).map(|v| v.to_string())
}

/// A command for `program` with only `env`, in `cwd`, leading a process group of its own, with
/// none of this process's open files.
fn command(program: &Path, args: &[String], env: &[(String, String)], cwd: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args).env_clear().envs(env.iter().map(|(k, v)| (k, v))).current_dir(cwd).process_group(0);
    // SAFETY: only async-signal-safe calls between fork and exec.
    #[allow(unsafe_code)]
    unsafe {
        cmd.pre_exec(|| {
            // The browser's files and sockets are not the agent's.
            for fd in 3..libc::getdtablesize().min(8192) {
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            }
            for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGPIPE, libc::SIGCHLD] {
                libc::signal(sig, libc::SIG_DFL);
            }
            Ok(())
        });
    }
    cmd
}

/// Every start goes through here, one at a time: macOS makes a pipe and marks it close-on-exec
/// in two steps, so a child started on another thread in between would inherit it.
fn spawn(mut cmd: Command) -> std::io::Result<Child> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _lock = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    cmd.spawn()
}

/// Ends `child` and everything it started: waits `grace` for them to go by themselves, then asks,
/// then kills. Returns the ids of any that would not die.
fn end(child: &mut Child, marker: &str, family: &mut Family, grace: Duration) -> Vec<u32> {
    let leader = child.id();
    // Before anything is signalled: a child's parent is lost the moment the parent ends.
    look(leader, family);
    let wait = |child: &mut Child, time: Duration| {
        let until = Instant::now() + time;
        loop {
            let _ = child.try_wait();
            if !group_alive(leader) {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    if !wait(child, grace) {
        signal_group(leader, libc::SIGTERM);
        if !wait(child, Duration::from_secs(1)) {
            signal_group(leader, libc::SIGKILL);
        }
    }
    let _ = child.wait();
    // Ones that left the group.
    let mut strays = still(family);
    strays.extend(marked(marker));
    for &pid in &strays {
        signal(pid, libc::SIGKILL);
    }
    if strays.is_empty() {
        return vec![];
    }
    std::thread::sleep(Duration::from_millis(100));
    let mut alive = still(family);
    alive.extend(marked(marker));
    alive.sort_unstable();
    alive.dedup();
    alive
}

/// Starts `job` on a thread of its own; `tell` hears what happens, last of all [`Msg::Gone`].
pub fn start(job: Job, tell: impl Fn(Msg) + Send + 'static) -> Handle {
    let handle = Handle::default();
    let ours = handle.clone();
    std::thread::spawn(move || {
        let mut alive = vec![];
        if let Err(why) = run(job, &ours, &tell, &mut alive) {
            tell(Msg::Over(Err(why)));
        }
        let mut s = ours.shared();
        s.pids.clear();
        s.dir = None;
        drop(s);
        tell(Msg::Gone { alive });
    });
    handle
}

fn run(job: Job, handle: &Handle, tell: &impl Fn(Msg), alive: &mut Vec<u32>) -> Result<(), (Outcome, Option<String>)> {
    let failed = |what: &str| (Outcome::Failed, Some(what.to_string()));
    let Some(program) = job.program.clone().filter(|p| runs_as_program(p)) else { return Err((Outcome::NotInstalled, None)) };
    let marker = random_name();
    let dir = RunDir::new(&marker).map_err(|_| failed("Lointain could not make the run’s private folder."))?;
    {
        let mut s = handle.shared();
        if s.stop {
            return Ok(());
        }
        s.marker = marker.clone();
        s.dir = Some(dir.0.clone());
    }
    let unwritten = |_| failed("Lointain could not write the run’s private files.");
    let token = dir.private("run-token", &job.token).map_err(unwritten)?;
    if job.agent == Provider::Codex {
        return run_codex(&job, &program, &token, &dir, &marker, handle, tell, alive);
    }
    let written = || -> std::io::Result<(PathBuf, Option<PathBuf>)> {
        let config = dir.private("mcp.json", &claude_code::mcp_config(&job.lointain, &token, &job.home).to_string())?;
        let settings = carried_settings().map(|s| dir.private("settings.json", &s)).transpose()?;
        Ok((config, settings))
    };
    let (config, settings) = written().map_err(unwritten)?;
    let mut env = claude_code::env(&program, &dir.0.join("tmp"), |k| std::env::var(k).ok());
    env.push((MARKER.into(), marker.clone()));
    let cwd = dir.0.join("work");

    if asked_signed_in(&program, settings.as_deref(), &env, &cwd, &marker, handle, alive)? == Some(false) {
        return Err((Outcome::NotSignedIn, None));
    }

    let mut cmd = command(&program, &claude_code::args(&config, settings.as_deref()), &env, &cwd);
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if handle.stopped() {
        return Ok(());
    }
    let mut child = match start_unless_stopped(handle, cmd)? {
        Ok(child) => child,
        Err(_) => return Err(failed("Your agent could not be started.")),
    };
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let (tx, lines) = mpsc::channel();
    read_lines(stdout, tx, |line| line);
    let err_rx = last_line(stderr);
    let mut stdin = child.stdin.take();
    if let Some(stdin) = stdin.as_mut() {
        let _ = writeln!(stdin, "{}", claude_code::first_message(&job.task)).and_then(|()| stdin.flush());
    }
    let trace = std::env::var_os("LOINTAIN_DEBUG").is_some();
    let mut stream = Stream::default();
    let mut grace = END_GRACE;
    let mut family = Family::new();
    let mut looked = Instant::now() - FAMILY_EVERY;
    loop {
        if looked.elapsed() >= FAMILY_EVERY {
            look(child.id(), &mut family);
            handle.shared().family.clone_from(&family);
            looked = Instant::now();
        }
        if handle.stopped() {
            grace = Duration::ZERO;
            break;
        }
        match lines.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                if trace {
                    trace_line(&line);
                }
                match stream.read(&line) {
                    Event::Nothing => {}
                    Event::Locked => tell(Msg::Locked),
                    Event::Unlocked(tool) => {
                        // Before its next step: no grace.
                        signal_group(child.id(), libc::SIGKILL);
                        eprintln!("lointain: Claude Code had a tool that is not Lointain's ({}): stopped", lointain_core::agent_row::agent_text(&tool, 60));
                        tell(Msg::Over(Err((Outcome::Unlocked, None))));
                        break;
                    }
                    Event::Over(end) => {
                        tell(Msg::Over(end));
                        break;
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                // A process that ended with its pipe held open by something it started.
                if child.try_wait().ok().flatten().is_some() && lines.recv_timeout(Duration::from_millis(500)).is_err() {
                    let last = err_rx.recv_timeout(Duration::from_millis(500)).unwrap_or_default();
                    tell(Msg::Over(Err(claude_code::ended_early(&stream, &last))));
                    break;
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                let last = err_rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
                tell(Msg::Over(Err(claude_code::ended_early(&stream, &last))));
                break;
            }
        }
    }
    // Nothing more to say to it.
    drop(stdin);
    alive.extend(end(&mut child, &marker, &mut family, grace));
    Ok(())
}

/// Sends each line of `out` to `tx` until either ends.
fn read_lines<T: Send + 'static>(out: Option<impl std::io::Read + Send + 'static>, tx: mpsc::Sender<T>, line: impl Fn(String) -> T + Send + 'static) {
    std::thread::spawn(move || {
        for text in out.into_iter().flat_map(|o| std::io::BufReader::new(o).lines().map_while(Result::ok)) {
            if tx.send(line(text)).is_err() {
                break;
            }
        }
    });
}

/// The last line with words that `err` held, once it ends.
fn last_line(err: Option<impl std::io::Read + Send + 'static>) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let lines = err.into_iter().flat_map(|e| std::io::BufReader::new(e).lines().map_while(Result::ok));
        let _ = tx.send(lines.filter(|l| !l.trim().is_empty()).last().unwrap_or_default());
    });
    rx
}

// ---- Codex --------------------------------------------------------------------------------------

/// A process that is spoken to in lines.
struct Talk {
    child: Child,
    stdin: Option<std::process::ChildStdin>,
}

impl Talk {
    /// Starts `cmd`; its lines reach `tx` through `line`. `None` when it could not be started.
    #[allow(clippy::type_complexity)]
    fn start<T: Send + 'static>(handle: &Handle, mut cmd: Command, tx: mpsc::Sender<T>, line: impl Fn(String) -> T + Send + 'static) -> Result<Option<(Talk, mpsc::Receiver<String>)>, (Outcome, Option<String>)> {
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let Ok(mut child) = start_unless_stopped(handle, cmd)? else { return Ok(None) };
        read_lines(child.stdout.take(), tx, line);
        let err = last_line(child.stderr.take());
        let stdin = child.stdin.take();
        Ok(Some((Talk { child, stdin }, err)))
    }

    /// Writes one line. One that has gone is found out by its silence.
    fn say(&mut self, line: &str) {
        if let Some(stdin) = self.stdin.as_mut() {
            let _ = writeln!(stdin, "{line}").and_then(|()| stdin.flush());
        }
    }

    fn ended(&mut self) -> bool {
        self.child.try_wait().ok().flatten().is_some()
    }
}

/// Holds `session` with Codex, and with the `lointain mcp` of `tools` when it is for a task, until
/// it is over, stopped, or Codex goes. `hear` gets what it comes to; both processes have then
/// ended. `limit` is the longest it may take to be locked, or to answer a look.
#[allow(clippy::too_many_arguments)]
fn converse(mut session: Session, codex: Command, tools: Option<Command>, limit: Duration, marker: &str, handle: &Handle, hear: &mut impl FnMut(Do), alive: &mut Vec<u32>) -> Result<(), (Outcome, Option<String>)> {
    enum Said {
        Codex(String),
        Tools(String),
    }
    let failed = |what: &str| (Outcome::Failed, Some(what.to_string()));
    let (tx, lines) = mpsc::channel();
    // The tools first: with none there is nothing to start Codex for.
    let mut tools = match tools {
        Some(cmd) => Some(Talk::start(handle, cmd, tx.clone(), Said::Tools)?.ok_or_else(|| failed("Your agent could not start Lointain’s tools."))?.0),
        None => None,
    };
    // Kept, so that two closed pipes are still waited on, not spun on.
    let started = Talk::start(handle, codex, tx.clone(), Said::Codex);
    let (mut codex, err) = match started {
        Ok(Some(started)) => started,
        other => {
            // Stopped in between, or it would not start: the tools go too.
            if let Some(t) = tools.as_mut() {
                alive.extend(end(&mut t.child, marker, &mut Family::new(), Duration::ZERO));
            }
            return Err(other.err().unwrap_or_else(|| failed("Your agent could not be started.")));
        }
    };
    let trace = std::env::var_os("LOINTAIN_DEBUG").is_some();
    let mut family = Family::new();
    let mut looked = Instant::now() - FAMILY_EVERY;
    let until = Instant::now() + limit;
    let mut locked = false;
    let mut todo = session.begin();
    loop {
        for step in todo.drain(..) {
            match step {
                Do::TellCodex(line) => codex.say(&line),
                Do::TellTools(line) => {
                    if let Some(t) = tools.as_mut() {
                        t.say(&line);
                    }
                }
                Do::Unlocked(_) | Do::Unfamiliar(_) => {
                    // Before its next step: no grace.
                    signal_group(codex.child.id(), libc::SIGKILL);
                    hear(step);
                }
                other => {
                    locked |= other == Do::Locked;
                    hear(other);
                }
            }
        }
        if session.is_over() || handle.stopped() {
            break;
        }
        if looked.elapsed() >= FAMILY_EVERY {
            look(codex.child.id(), &mut family);
            handle.shared().family.clone_from(&family);
            looked = Instant::now();
        }
        if !locked && Instant::now() >= until {
            hear(Do::Over(Err(failed("Your agent did not start in time."))));
            break;
        }
        let gone = |codex: &mut Talk, e| if codex.ended() { lines.recv_timeout(Duration::from_millis(500)) } else { Err(e) };
        match lines.recv_timeout(Duration::from_millis(100)).or_else(|e| gone(&mut codex, e)) {
            Ok(Said::Codex(line)) => {
                if trace {
                    trace_codex(&line);
                }
                todo = session.codex_said(&line);
            }
            Ok(Said::Tools(line)) => todo = session.tools_said(&line),
            // Nothing more to read from either: a process that ended has said all it had to.
            Err(_) => {
                if codex.ended() {
                    let last = err.recv_timeout(Duration::from_millis(500)).unwrap_or_default();
                    hear(Do::Over(Err(session.ended_early(&last))));
                    break;
                }
                if tools.as_mut().is_some_and(Talk::ended) {
                    tools = None;
                    todo = session.tools_ended();
                }
            }
        }
    }
    // Nothing more to say to either. Codex does not leave when its input closes: it is asked to at
    // once. The tools do.
    if let Some(t) = tools.as_mut() {
        t.stdin = None;
    }
    codex.stdin = None;
    alive.extend(end(&mut codex.child, marker, &mut family, Duration::ZERO));
    if let Some(t) = tools.as_mut() {
        alive.extend(end(&mut t.child, marker, &mut Family::new(), if handle.stopped() { Duration::ZERO } else { END_GRACE }));
    }
    Ok(())
}

/// `codex app-server` for one task or one look, on its own sign-in or on `plan`'s token.
fn codex_command(program: &Path, dir: &RunDir, marker: &str, plan: Option<&Plan>) -> Command {
    let (var, tmp) = (|k: &str| std::env::var(k).ok(), dir.0.join("tmp"));
    let (args, mut env) = match plan {
        Some(plan) => (codex::plan_args(&plan.file, &plan.server.api), codex::plan_env(program, &tmp, &plan.home, var)),
        None => (codex::args(), codex::env(program, &tmp, var)),
    };
    env.push((MARKER.into(), marker.into()));
    command(program, &args, &env, &dir.0.join("work"))
}

/// Between two looks whether a running task's token has to be renewed.
const RENEW_EVERY: Duration = Duration::from_secs(30);

/// A connected ChatGPT account, for one task: its token in a private file that is kept good while
/// the task runs, and an empty folder for Codex.
struct Plan {
    server: chatgpt::Server,
    file: PathBuf,
    home: PathBuf,
    model: Option<(String, Option<String>)>,
    /// Dropped with the task: the renewing ends.
    _runs: mpsc::Sender<()>,
}

impl Plan {
    /// It waits for OpenAI's answers.
    fn new(server: &chatgpt::Server, profile: &Path, dir: &RunDir) -> Result<Plan, (Outcome, Option<String>)> {
        let mut token = chatgpt::access(profile, server).map_err(|why| why.outcome())?;
        let model = chatgpt::model(server, &token).map_err(|why| {
            if why == chatgpt::Trouble::Ended {
                chatgpt::turned_away(profile, &token);
            }
            why.outcome()
        })?;
        let (file, home) = (dir.0.join("plan-token"), dir.0.join("codex"));
        chatgpt::write_private(&file, &token).and_then(|()| std::fs::create_dir(&home)).map_err(|_| (Outcome::Failed, Some("Lointain could not write the run’s private files.".into())))?;
        let (runs, ended) = mpsc::channel::<()>();
        let (server, profile, renewed) = (server.clone(), profile.to_path_buf(), file.clone());
        let plan = Plan { server: server.clone(), file, home, model, _runs: runs };
        std::thread::spawn(move || {
            while ended.recv_timeout(RENEW_EVERY) == Err(RecvTimeoutError::Timeout) {
                match chatgpt::access(&profile, &server) {
                    Ok(new) if new != token && chatgpt::write_private(&renewed, &new).is_ok() => token = new,
                    _ => {}
                }
            }
        });
        Ok(plan)
    }
}

#[allow(clippy::too_many_arguments)]
fn run_codex(job: &Job, program: &Path, token: &Path, dir: &RunDir, marker: &str, handle: &Handle, tell: &impl Fn(Msg), alive: &mut Vec<u32>) -> Result<(), (Outcome, Option<String>)> {
    let cwd = dir.0.join("work");
    let env = vec![("HOME", std::env::var("HOME").unwrap_or_default()), ("TMPDIR", dir.0.join("tmp").display().to_string()), ("LOINTAIN_HOME", job.home.display().to_string()), (MARKER, marker.to_string())];
    // Where this process found Chromium's library, which `lointain` cannot start without on Linux.
    #[cfg(target_os = "linux")]
    let env: Vec<_> = env.into_iter().chain(std::env::var("LD_LIBRARY_PATH").ok().map(|dirs| ("LD_LIBRARY_PATH", dirs))).collect();
    let tools = command(&job.lointain, &["mcp".into(), "--token-file".into(), token.display().to_string()], &env.into_iter().map(|(k, v)| (k.to_string(), v)).collect::<Vec<_>>(), &cwd);
    let plan = job.plan.as_ref().map(|server| Plan::new(server, &job.home, dir)).transpose()?;
    let session = Session::task(&job.task, &cwd, env!("CARGO_PKG_VERSION"));
    let session = match &plan {
        Some(plan) => session.on_plan(plan.model.clone()),
        None => session,
    };
    let mut hear = |said: Do| match said {
        Do::Locked => tell(Msg::Locked),
        Do::Unlocked(what) => {
            eprintln!("lointain: Codex had a tool that is not Lointain's ({}): stopped", lointain_core::agent_row::agent_text(&what, 60));
            tell(Msg::Over(Err((Outcome::Unlocked, None))));
        }
        Do::Unfamiliar(what) => {
            eprintln!("lointain: Codex did something this Lointain does not know ({}): stopped", lointain_core::agent_row::agent_text(&what, 60));
            tell(Msg::Over(Err((Outcome::TooNew, None))));
        }
        Do::Over(end) => tell(Msg::Over(end)),
        Do::SignedIn(_) | Do::TellCodex(_) | Do::TellTools(_) => {}
    };
    converse(session, codex_command(program, dir, marker, plan.as_ref()), Some(tools), START_WAIT, marker, handle, &mut hear, alive)
}

/// With `LOINTAIN_DEBUG`: what kind of line it was and which tool or item it named, never its words.
fn trace_codex(line: &str) {
    let Ok(m) = serde_json::from_str::<serde_json::Value>(line) else { return };
    let named = m["params"]["tool"].as_str().or_else(|| m["params"]["item"]["type"].as_str()).unwrap_or("");
    if m["result"].get("isolatedDynamicTools").is_some() {
        eprintln!("[codex] thread isolated={} model={} instructionSources={}", m["result"]["isolatedDynamicTools"], m["result"]["model"], m["result"]["instructionSources"].as_array().map_or(0, Vec::len));
    } else if let Some(method) = m["method"].as_str().filter(|n| !n.ends_with("/delta") && !n.ends_with("Delta")) {
        eprintln!("[codex] {method} {named}");
    }
}

// ---- Whether it is signed in --------------------------------------------------------------------

/// Asks Claude Code itself whether it is signed in: nothing else of its answer is read. `None` when
/// it did not say. The processes that would not end are added to `alive`.
fn asked_signed_in(program: &Path, settings: Option<&Path>, env: &[(String, String)], cwd: &Path, marker: &str, handle: &Handle, alive: &mut Vec<u32>) -> Result<Option<bool>, (Outcome, Option<String>)> {
    let mut status_args: Vec<String> = settings.iter().flat_map(|s| ["--settings".to_string(), s.display().to_string()]).collect();
    status_args.extend(["auth", "status", "--json"].map(String::from));
    let mut status = command(program, &status_args, env, cwd);
    status.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    if let Ok(mut child) = start_unless_stopped(handle, status)? {
        let out = child.stdout.take();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut out) = out {
                let _ = std::io::Read::read_to_string(&mut out, &mut text);
            }
            let _ = tx.send(text);
        });
        let until = Instant::now() + STATUS_WAIT;
        let text = loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(text) => break text,
                Err(RecvTimeoutError::Timeout) if Instant::now() < until && !handle.stopped() => {}
                Err(_) => break String::new(),
            }
        };
        alive.extend(end(&mut child, marker, &mut Family::new(), Duration::from_millis(500)));
        return Ok(claude_code::signed_in(&text));
    }
    Ok(None)
}

/// Whether the person's agent is on this Mac and signed in, as a task would find it. It waits for
/// the agent's answer, so never on the UI thread. `program` is what [`find`] found; `plan`, the
/// profile and the server of a connected ChatGPT account, which then answers in Codex's place.
pub fn check(agent: Provider, program: Option<PathBuf>, plan: Option<(PathBuf, chatgpt::Server)>) -> Found {
    let Some(program) = program.filter(|p| runs_as_program(p)) else { return Found::NotInstalled };
    if let Some((profile, server)) = plan {
        return Found::of(true, match chatgpt::access(&profile, &server) {
            Ok(_) => Some(true),
            Err(chatgpt::Trouble::Ended | chatgpt::Trouble::NoPlan) => Some(false),
            Err(_) => None,
        });
    }
    let ask = || -> Option<bool> {
        let marker = random_name();
        let dir = RunDir::new(&marker).ok()?;
        let left = |alive: Vec<u32>| if !alive.is_empty() {
            eprintln!("lointain: processes of a look at the agent would not end: {alive:?}");
        };
        if agent == Provider::Codex {
            let (mut said, mut alive) = (None, vec![]);
            let mut hear = |d: Do| if let Do::SignedIn(is) = d { said = is };
            let _ = converse(Session::look(env!("CARGO_PKG_VERSION")), codex_command(&program, &dir, &marker, None), None, STATUS_WAIT, &marker, &Handle::default(), &mut hear, &mut alive);
            left(alive);
            return said;
        }
        let settings = carried_settings().and_then(|s| dir.private("settings.json", &s).ok());
        let mut env = claude_code::env(&program, &dir.0.join("tmp"), |k| std::env::var(k).ok());
        env.push((MARKER.into(), marker.clone()));
        let mut alive = vec![];
        let said = asked_signed_in(&program, settings.as_deref(), &env, &dir.0.join("work"), &marker, &Handle::default(), &mut alive);
        left(alive);
        said.ok()?
    };
    Found::of(true, ask())
}

/// Starts `cmd` unless the task was stopped, noting its process before anyone can ask to stop it.
fn start_unless_stopped(handle: &Handle, cmd: Command) -> Result<std::io::Result<Child>, (Outcome, Option<String>)> {
    let mut s = handle.shared();
    if s.stop {
        return Err((Outcome::Stopped, None));
    }
    let child = spawn(cmd);
    if let Ok(c) = &child {
        s.pids.push(c.id());
    }
    Ok(child)
}

/// With `LOINTAIN_DEBUG`: what kind of line it was and which tools it named, never its words.
fn trace_line(line: &str) {
    let Ok(m) = serde_json::from_str::<serde_json::Value>(line) else { return };
    let kind = m["type"].as_str().unwrap_or("?");
    let sub = m["subtype"].as_str().unwrap_or("");
    if sub == "init" {
        eprintln!("[claude] init tools={} permissionMode={} apiKeySource={}", m["tools"], m["permissionMode"], m["apiKeySource"]);
        return;
    }
    let tools: Vec<&str> = m["message"]["content"].as_array().into_iter().flatten().filter_map(|b| b["name"].as_str()).collect();
    eprintln!("[claude] {kind} {sub} {tools:?}");
}
