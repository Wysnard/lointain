//! One run, from request to answer: start the run in Lointain, start the agent with only
//! `lointain mcp`, give it the task, watch it, and end both, whatever happens.

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lointain_core::agent_row;
use serde::Serialize;

use crate::agents::{self, Agent, Route, Setup, Spec};
use crate::lointain::Lointain;
use crate::procs::Leftovers;
use crate::record::{self, Record, Step};

#[derive(Clone, Debug)]
pub struct Options {
    pub agent: Agent,
    pub route: Route,
    pub task: String,
    pub home: PathBuf,
    pub lointain: PathBuf,
    pub adapters: PathBuf,
    /// Where the transcript and the report go.
    pub out: PathBuf,
    pub timeout: Duration,
    /// Cancel after this long, as a person pressing Ctrl-C would.
    pub cancel_after: Option<Duration>,
    pub model: Option<String>,
    pub unlocked: bool,
    /// The agent's program, when it is not to be searched for.
    pub program: Option<PathBuf>,
    /// A stand-in model to point the agent at (`Setup::stub`).
    pub stub: Option<String>,
    pub signed_out: bool,
    pub own_nothing: bool,
    /// Ask Lointain to quit after this long, as the person closing it would.
    pub quit_after: Option<Duration>,
    /// Print each step as the agent takes it, for a person watching the terminal.
    pub live: bool,
}

/// Why the driver stops an agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Why {
    Cancelled,
    TimedOut,
    /// The run is over without the agent ending it: the person stopped it or let the folder go.
    RunEnded,
    LointainGone,
    /// The agent showed a tool that is not ours: the lock did not take.
    Unlocked,
}

/// What a protocol session ends with when it did not go well.
#[derive(Debug)]
pub enum Failure {
    NotSignedIn(String),
    Failed(String),
    Crashed(String),
}

/// Asked to stop: the sessions look at this while they wait.
#[derive(Clone, Default)]
pub struct Stopper {
    why: Arc<Mutex<Option<(Why, Instant)>>>,
    /// The agent's process, which leads its own group.
    agent: Arc<AtomicU32>,
}

/// How long a session is given to end by itself after being asked to stop, before the agent's
/// processes are killed under it.
const STOP_GRACE: Duration = Duration::from_secs(15);

impl Stopper {
    pub fn why(&self) -> Option<Why> {
        self.why.lock().unwrap().map(|w| w.0)
    }
    pub fn stop(&self, why: Why) {
        self.why.lock().unwrap().get_or_insert((why, Instant::now()));
    }
    pub fn agent_is(&self, pid: u32) {
        self.agent.store(pid, Ordering::Release);
    }
    /// The last resort, for a session that did not stop: kills the agent's group.
    fn kill_if_stuck(&self) {
        let overdue = self.why.lock().unwrap().is_some_and(|(_, at)| at.elapsed() > STOP_GRACE);
        let pid = self.agent.load(Ordering::Acquire);
        if overdue && pid > 1 {
            // SAFETY: a plain signal to the group of a process this run started.
            unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
        }
    }
}

/// How a run ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "how", rename_all = "snake_case")]
pub enum Ending {
    /// The agent finished the task with `finish`.
    Finished,
    /// The agent ended its turn without `finish`: its last words became the row's sentence.
    Answered,
    /// The agent says it could not (`finish` with `stopped`), or gave no words at all.
    GaveUp,
    Cancelled,
    TimedOut,
    RunEnded,
    LointainGone,
    Unlocked { tool: String },
    NotInstalled { why: String },
    NotSignedIn { why: String },
    Failed { why: String },
    Crashed { why: String },
}

impl Ending {
    pub fn succeeded(&self) -> bool {
        matches!(self, Ending::Finished | Ending::Answered)
    }
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub agent: &'static str,
    pub route: &'static str,
    pub ending: Ending,
    /// The sentence on the run's row when it ended.
    pub sentence: Option<String>,
    pub seconds: f64,
    pub steps: Vec<Step>,
    pub words: Vec<String>,
    pub tools_given: Option<Vec<String>>,
    pub given: serde_json::Value,
    pub turns: u64,
    pub asked_permission: Vec<String>,
    pub leftovers: Option<Leftovers>,
    /// Whether the token was found in the protocol lines, the agent's words, its arguments or
    /// environment, or on any process's command line while it ran.
    pub token_seen: bool,
    pub folder: Option<u64>,
    pub transcript: PathBuf,
}

/// SIGINT and SIGTERM, as a request to cancel.
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

extern "C" fn interrupted(_: libc::c_int) {
    INTERRUPTED.store(true, Ordering::Release);
}

pub fn catch_signals() {
    let handler = interrupted as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // SAFETY: the handler only stores a flag.
    unsafe {
        libc::signal(libc::SIGINT, handler);
        libc::signal(libc::SIGTERM, handler);
        // The terminal closing: the agent would otherwise go on without anyone.
        libc::signal(libc::SIGHUP, handler);
    }
}

/// A folder only this user can read, gone when dropped.
struct RunDir(PathBuf);

impl RunDir {
    fn new() -> Result<RunDir, String> {
        let dir = std::env::temp_dir().join(format!("lointain-agent-{}", &crate::random_hex()[..16]));
        std::fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|e| format!("cannot make a run folder: {e}"))?;
        // The real path: agents and Chromium disagree about symbolic links.
        let dir = std::fs::canonicalize(&dir).map_err(|e| e.to_string())?;
        for sub in ["work", "tmp"] {
            std::fs::create_dir_all(dir.join(sub)).map_err(|e| e.to_string())?;
        }
        Ok(RunDir(dir))
    }
}

impl Drop for RunDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn route_name(route: Route) -> &'static str {
    match route {
        Route::Acp => "acp",
        Route::Direct => "direct",
    }
}

/// True when `tool` is specifically our `finish` tool for `agent` (never a suffix false-match
/// like `unfinish`).
fn is_finish_tool(agent: &str, tool: &str) -> bool {
    crate::record::ours(agent, tool)
        && (tool == "finish" || tool.ends_with("__finish") || tool.ends_with("_finish") || tool.ends_with(".finish"))
}
/// The row's sentence when the driver stops a run that is still going.
fn stopped_sentence(why: Why, agent: &str) -> Option<String> {
    match why {
        Why::Cancelled => Some("Cancelled.".into()),
        Why::TimedOut => Some("Stopped: it took too long.".into()),
        Why::Unlocked => Some(format!("Stopped: {agent} had more than the browser tools.")),
        // Over already, or there is nobody to tell.
        Why::RunEnded | Why::LointainGone => None,
    }
}

/// Whether any process's command line holds `token`, which any user of this Mac could read.
fn on_a_command_line(token: &str) -> bool {
    crate::procs::ps(&["-axwwo", "command="]).contains(token)
}

/// Prints the steps taken since the last look. A step is said once its answer is in, so that a
/// refused one says so; at the end (`all`) whatever is left is said.
fn announce(record: &Record, shown: &mut usize, all: bool) {
    let seen = record.seen.lock().unwrap();
    while let Some(step) = seen.steps.get(*shown).filter(|s| all || s.ok.is_some()) {
        *shown += 1;
        eprintln!("  {:>2}  {}", *shown, crate::show::step_line(step));
    }
}

/// Looks at the run's row, the clock and the process list while the agent works. Returns
/// whether the token ever showed on a command line.
#[allow(clippy::too_many_arguments)]
fn watch(lointain: Lointain, folder: u64, token: String, started: Instant, opts: &Options, stopper: Stopper, record: Record, over: Arc<AtomicBool>) -> std::thread::JoinHandle<bool> {
    let (timeout, cancel_after, mut quit_after, unlocked, agent, live) = (opts.timeout, opts.cancel_after, opts.quit_after, opts.unlocked, opts.agent.name(), opts.live);
    std::thread::spawn(move || {
        let mut done_since: Option<Instant> = None;
        let mut listed = false;
        let mut revoked = false;
        let mut shown = 0;
        while !over.load(Ordering::Acquire) {
            if live {
                announce(&record, &mut shown, false);
            }
            listed |= on_a_command_line(&token);
            if INTERRUPTED.load(Ordering::Acquire) || cancel_after.is_some_and(|after| started.elapsed() >= after) {
                stopper.stop(Why::Cancelled);
            }
            if quit_after.is_some_and(|after| started.elapsed() >= after) {
                quit_after = None;
                lointain.quit();
            }
            if started.elapsed() >= timeout {
                stopper.stop(Why::TimedOut);
            }
            match lointain.folder(folder) {
                Err(_) => stopper.stop(Why::LointainGone),
                Ok(None) => stopper.stop(Why::RunEnded),
                Ok(Some(f)) if f.done => {
                    // Its own `finish` ends the row too: give the protocol a moment to show it.
                    let since = *done_since.get_or_insert_with(Instant::now);
                    let finished = record.seen.lock().unwrap().steps.iter().any(|s| is_finish_tool(agent, &s.tool));
                    if !finished && since.elapsed() > Duration::from_secs(3) {
                        stopper.stop(Why::RunEnded);
                    }
                }
                Ok(Some(_)) => done_since = None,
            }
            // Fail closed: an agent with more than our tools is stopped, whatever the settings
            // were meant to do.
            if !unlocked && record.seen.lock().unwrap().foreign_tool(agent).is_some() {
                stopper.stop(Why::Unlocked);
            }
            // The run ends the moment it is stopped, before the agent does: its token then reaches
            // nothing, whatever the agent still tries while it winds down.
            if !revoked && let Some(sentence) = stopper.why().and_then(|why| stopped_sentence(why, agent)) {
                revoked = lointain.end_run(&token, &sentence, true).is_ok();
            }
            stopper.kill_if_stuck();
            std::thread::sleep(Duration::from_millis(250));
        }
        if live {
            announce(&record, &mut shown, true);
        }
        listed
    })
}

/// An agent's error without the protocol around it.
fn plain(why: &str) -> String {
    let why = why.trim_start_matches("Internal error").trim_start_matches([':', ' ']);
    let end = why.find(" {").unwrap_or(why.len());
    record::without_addresses(&why[..end])
}

/// How a run ended, from why it was stopped, how the session went, whether the agent called
/// `finish` (and said it could not), a tool of its own it showed, and whether Lointain is gone.
/// The watcher looks a few times a second, so a short turn can be over before it sees a foreign
/// tool: that tool decides the ending here too.
fn ending_of(why: Option<Why>, session: &Result<(), Failure>, finished: Option<bool>, foreign: Option<String>, gone: bool) -> Ending {
    let mut ending = match (why, session) {
        (Some(Why::Cancelled), _) => Ending::Cancelled,
        (Some(Why::TimedOut), _) => Ending::TimedOut,
        (Some(Why::RunEnded), _) => Ending::RunEnded,
        (Some(Why::LointainGone), _) => Ending::LointainGone,
        (Some(Why::Unlocked), _) => Ending::Unlocked { tool: String::new() },
        (None, Err(Failure::NotSignedIn(why))) => Ending::NotSignedIn { why: why.clone() },
        (None, Err(Failure::Failed(why))) => Ending::Failed { why: why.clone() },
        (None, Err(Failure::Crashed(why))) => Ending::Crashed { why: why.clone() },
        (None, Ok(())) => Ending::Answered,
    };
    if let Some(gave_up) = finished
        && matches!(ending, Ending::Answered | Ending::Crashed { .. } | Ending::Failed { .. })
    {
        ending = if gave_up { Ending::GaveUp } else { Ending::Finished };
    }
    if let Some(tool) = foreign {
        ending = Ending::Unlocked { tool };
    }
    // Never let a browser disconnect mask a security breach (`Unlocked`).
    if gone && !matches!(ending, Ending::Unlocked { .. }) {
        ending = Ending::LointainGone;
    }
    ending
}

/// The first sentence of `words`, as a run's row can hold it.
fn one_sentence(words: &str) -> String {
    let flat = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = flat.char_indices().find(|&(i, c)| matches!(c, '.' | '!' | '?') && flat[i + 1..].chars().next().is_none_or(char::is_whitespace)).map_or(flat.len(), |(i, c)| i + c.len_utf8());
    agent_row::agent_text(&flat[..end], agent_row::MAX_RESULT)
}

pub fn run(opts: &Options) -> Result<Report, String> {
    INTERRUPTED.store(false, Ordering::Release);
    let started = Instant::now();
    // Claude has no stand-in model: going on would start the real one on the person's plan.
    if opts.stub.is_some() && opts.agent == Agent::Claude {
        return Err("--stub: there is no stand-in model for Claude, so nothing was started".into());
    }
    // A real agent is never started with more than the browser: these two would do that.
    if opts.stub.is_none() && opts.unlocked && opts.agent != Agent::Fake {
        return Err("--unlocked: only with --stub. A real agent with its lock off could reach your files, so nothing was started".into());
    }
    if opts.stub.is_none() && opts.agent == Agent::Codex && opts.route == Route::Acp {
        return Err("Codex over its ACP adapter keeps your AGENTS.md, your command rules and a file-patching tool, so it is not given a real task: use --route direct (the default), or add --stub to see what it keeps".into());
    }
    if opts.live {
        eprintln!("{}: working (Ctrl-C stops it)", opts.agent.name());
    }
    std::fs::create_dir_all(&opts.out).map_err(|e| format!("cannot make {}: {e}", opts.out.display()))?;
    let transcript = opts.out.join("transcript.jsonl");
    let empty = |ending: Ending| Report {
        agent: opts.agent.name(),
        route: route_name(opts.route),
        ending,
        sentence: None,
        seconds: started.elapsed().as_secs_f64(),
        steps: vec![],
        words: vec![],
        tools_given: None,
        given: serde_json::Value::Null,
        turns: 0,
        asked_permission: vec![],
        leftovers: None,
        token_seen: false,
        folder: None,
        transcript: transcript.clone(),
    };
    // Before anything is made: a run is not started for a program that is not there.
    let program = opts.program.clone().or_else(|| agents::find_program(opts.agent.program())).filter(|p| p.is_file());
    let Some(program) = program else {
        return Ok(empty(Ending::NotInstalled { why: format!("{} is not installed", opts.agent.program()) }));
    };
    let lointain = Lointain::find(&opts.lointain, &opts.home)?;
    let dir = RunDir::new()?;
    let setup = Setup {
        program,
        lointain: opts.lointain.clone(),
        home: opts.home.clone(),
        token_file: dir.0.join("run-token"),
        run_dir: dir.0.clone(),
        adapters: opts.adapters.clone(),
        model: opts.model.clone(),
        unlocked: opts.unlocked,
        stub: opts.stub.clone(),
        signed_out: opts.signed_out,
        own_nothing: opts.own_nothing,
    };
    let spec: Spec = match (opts.route, opts.agent) {
        (Route::Direct, Agent::Claude) => agents::claude_direct(&setup)?,
        (Route::Direct, Agent::Codex) => agents::codex_direct(&setup)?,
        (Route::Direct, other) => return Err(format!("{} has no direct route here: use acp", other.name())),
        (Route::Acp, agent) => match agents::acp(agent, &setup) {
            Ok(spec) => spec,
            Err(why) => return Ok(empty(Ending::NotInstalled { why })),
        },
    };
    let record = Record::to(&transcript).map_err(|e| e.to_string())?;
    let (folder, token) = lointain.new_run(&format!("Trial: {} {}", opts.agent.name(), &crate::random_hex()[..6]), opts.agent.name())?;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&setup.token_file).map_err(|e| e.to_string())?;
    file.write_all(token.as_bytes()).map_err(|e| e.to_string())?;

    let stopper = Stopper::default();
    let over = Arc::new(AtomicBool::new(false));
    let watcher = watch(lointain.clone(), folder, token.clone(), Instant::now(), opts, stopper.clone(), record.clone(), over.clone());
    let marker = crate::random_hex();
    let (session, leftovers) = match (opts.route, opts.agent) {
        (Route::Direct, Agent::Claude) => crate::claude::run(&spec, &marker, &opts.task, &stopper, &record),
        (Route::Direct, Agent::Codex) => crate::codex::run(&spec, &setup, &marker, &opts.task, &stopper, &record),
        _ => crate::acp::run(&spec, &setup, &marker, &opts.task, &stopper, &record),
    };
    over.store(true, Ordering::Release);
    let listed = watcher.join().unwrap_or(false);

    // The watcher looks a few times a second, so a short turn can be over first: look once more.
    let foreign = record.seen.lock().unwrap().foreign_tool(opts.agent.name()).map(str::to_string);
    let row = lointain.folder(folder).ok().flatten();
    let finished = record.seen.lock().unwrap().steps.iter().find(|s| is_finish_tool(opts.agent.name(), &s.tool) && s.ok == Some(true)).cloned();
    let mut ending = ending_of(
        stopper.why(),
        &session,
        finished.as_ref().map(|step| step.args["stopped"].as_bool() == Some(true)),
        foreign.filter(|_| !opts.unlocked),
        // A dead socket is Lointain gone, however the agent reported it.
        row.is_none() && lointain.tabs().is_err(),
    );
    // End the run if the agent did not: the row says why in one sentence.
    // Still going: the watcher ends the runs it stops, so this is for how the agent itself ended.
    if row.as_ref().is_some_and(|f| !f.done) {
        let words = record.last_words();
        let (sentence, stopped) = match &ending {
            Ending::Answered if !words.is_empty() => (one_sentence(&words), false),
            Ending::Answered => {
                ending = Ending::GaveUp;
                ("The agent ended without an answer.".into(), true)
            }
            Ending::Unlocked { .. } => (stopped_sentence(Why::Unlocked, opts.agent.name()).unwrap_or_default(), true),
            Ending::Cancelled => (stopped_sentence(Why::Cancelled, opts.agent.name()).unwrap_or_default(), true),
            Ending::TimedOut => (stopped_sentence(Why::TimedOut, opts.agent.name()).unwrap_or_default(), true),
            Ending::NotSignedIn { .. } => (format!("{} is not signed in.", opts.agent.name()), true),
            Ending::Crashed { .. } => (format!("{} stopped unexpectedly.", opts.agent.name()), true),
            Ending::Failed { why } => (agent_row::agent_text(&format!("{} could not do this: {}", opts.agent.name(), plain(why)), agent_row::MAX_RESULT), true),
            _ => (format!("{} could not do this.", opts.agent.name()), true),
        };
        let _ = lointain.end_run(&token, &sentence, stopped);
    }
    let sentence = lointain.folder(folder).ok().flatten().and_then(|f| f.result);

    let seen = std::mem::take(&mut *record.seen.lock().unwrap());
    let log = std::fs::read_to_string(&transcript).unwrap_or_default();
    let shown = serde_json::to_string(&seen).unwrap_or_default();
    let token_seen = listed || log.contains(&token) || shown.contains(&token) || spec.args.iter().any(|a| a.contains(&token)) || spec.env.iter().any(|(_, v)| v.contains(&token));
    let report = Report {
        agent: opts.agent.name(),
        route: route_name(opts.route),
        ending,
        sentence,
        seconds: started.elapsed().as_secs_f64(),
        steps: seen.steps,
        words: seen.words,
        tools_given: seen.tools_given,
        given: seen.given,
        turns: seen.turns,
        asked_permission: seen.asked_permission,
        leftovers,
        token_seen,
        folder: Some(folder),
        transcript,
    };
    drop(dir);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_over_before_the_watcher_looked_still_counts_another_tool() {
        let bash = || Some("Bash".to_string());
        // It finished its task and ended, and it had a shell: unlocked, not a success.
        for finished in [None, Some(false), Some(true)] {
            assert_eq!(ending_of(None, &Ok(()), finished, bash(), false), Ending::Unlocked { tool: "Bash".into() });
        }
        assert_eq!(ending_of(Some(Why::Cancelled), &Ok(()), None, bash(), false), Ending::Unlocked { tool: "Bash".into() });
        assert_eq!(ending_of(None, &Ok(()), Some(false), None, false), Ending::Finished);
        assert_eq!(ending_of(None, &Ok(()), Some(true), None, false), Ending::GaveUp);
        assert_eq!(ending_of(None, &Ok(()), None, None, false), Ending::Answered);
        assert_eq!(ending_of(Some(Why::TimedOut), &Ok(()), Some(false), None, false), Ending::TimedOut);
        assert_eq!(ending_of(None, &Err(Failure::Crashed("x".into())), Some(false), None, false), Ending::Finished);
        assert_eq!(ending_of(None, &Ok(()), None, None, true), Ending::LointainGone);
        // Lointain quitting must never mask an Unlocked security breach.
        assert_eq!(ending_of(None, &Ok(()), None, bash(), true), Ending::Unlocked { tool: "Bash".into() });
        assert_eq!(ending_of(Some(Why::Unlocked), &Ok(()), None, None, true), Ending::Unlocked { tool: String::new() });
        assert!(is_finish_tool("claude", "mcp__lointain__finish"));
        assert!(is_finish_tool("opencode", "lointain_finish"));
        assert!(is_finish_tool("codex", "finish"));
        assert!(is_finish_tool("codex", "functions.finish"));
        assert!(!is_finish_tool("claude", "unfinish"));
        assert!(!is_finish_tool("claude", "mcp__other__finish"));
    }

    #[test]
    fn an_answer_becomes_one_sentence_on_the_row() {
        assert_eq!(one_sentence("The ferry leaves at 17:45. I checked twice."), "The ferry leaves at 17:45.");
        assert_eq!(one_sentence("No full stop here"), "No full stop here");
        assert_eq!(one_sentence("See http://a.example/b for it!\nMore."), "See http://a.example/b for it!");
        assert!(one_sentence(&"word ".repeat(100)).chars().count() <= agent_row::MAX_RESULT);
    }
}
