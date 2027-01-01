//! Tasks handed to the person's own agent from the command bar, on the app's side: making the
//! run and its folder, starting and stopping its process (`agent_proc.rs`), what its ending
//! leaves on the folder, and which pages may not save files because a run works in them.
//!
//! The words and the outcomes are `lointain_core::agent_task`; which agent a task goes to is
//! [`agent`]; the lock and what each prints are `lointain_core::claude_code` and `codex`; the row is
//! drawn by `view/agent_row.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use lointain_core::agent_task::{self as task, MAX_FULL_ANSWER, MAX_NEXT, MAX_TASK, Outcome, Task, WORK_LIMIT_MS};
use lointain_core::agent_risk::{Risk, Target};
use lointain_core::agent_program;
use lointain_core::agent_row::{Provider, YOUR_AGENT};
use lointain_core::toast::{Toast, ToastAction, ToastSource};
use lointain_core::{Folder, FolderId, SpaceId, TabId};
use lointain_engine::seam::Host;
use rune::Tx;

use crate::agent_proc::{self, Job, Msg};
use crate::agent_rows::ms;
use crate::state::State;

/// How much of an answer's sentence its notice shows.
const TOAST_CHARS: usize = 72;
/// The longest the clock counts between two looks: a Mac that slept did no work.
const MAX_STEP_MS: u64 = 10_000;
/// How long a program that was told its run is over has to end by itself.
const CLOSE_MS: u64 = 60_000;
/// How long a yes to the agent's question covers the press it was about.
const GRANT_MS: u64 = 5 * 60 * 1000;

/// What starts a real process. None in tests and headless scenes: tasks are made, nothing runs.
#[derive(Clone, Debug)]
pub struct Starter {
    /// The agents' programs when they are not to be looked for (`LOINTAIN_CLAUDE`,
    /// `LOINTAIN_CODEX`, tests). With one named, one that is not named is not on this Mac.
    pub programs: Vec<(Provider, PathBuf)>,
    /// This program, which serves the tools as `lointain mcp`.
    pub lointain: PathBuf,
    /// Whether Terminal may be opened: not by a run that stays in the background.
    pub terminal: bool,
}

impl Starter {
    /// Where `agent`'s program is, if it is on this Mac.
    pub fn find(&self, agent: Provider) -> Option<PathBuf> {
        if self.programs.is_empty() {
            return agent_proc::find(agent);
        }
        self.programs.iter().find(|(p, path)| *p == agent && agent_proc::runs_as_program(path)).map(|(_, path)| path.clone())
    }
}

struct Live {
    generation: u64,
    handle: Option<agent_proc::Handle>,
    /// It listed its tools.
    started: bool,
    worked_ms: u64,
    last_ms: u64,
    /// When it said it was done, while its process still ends.
    finished_ms: Option<u64>,
    /// How many of the task's added words the agent has been told.
    told: usize,
    /// It runs on the connected ChatGPT account (`chatgpt.rs`).
    on_plan: bool,
    /// The step the person last said yes to, on which site, and until when that covers the press.
    granted: Option<Granted>,
}

/// A yes to the agent's own question: the press it covers.
struct Granted {
    step: Risk,
    host: String,
    /// The amounts the question named.
    told: Vec<u64>,
    until_ms: u64,
}

#[derive(Default)]
pub struct Tasks {
    pub starter: Option<Starter>,
    /// The agents on this Mac, as last looked ([`look_for_agents`]).
    pub here: Vec<Provider>,
    /// Tasks the person had the other agent go on with, and what the setting said then: they stay
    /// with it until the person chooses. The setting is left alone.
    instead: BTreeMap<FolderId, (Provider, String)>,
    live: BTreeMap<FolderId, Live>,
    inbox: Option<(mpsc::Sender<(u64, FolderId, Msg)>, mpsc::Receiver<(u64, FolderId, Msg)>)>,
    generation: u64,
    /// What was handed over, newest last.
    pub handed: Vec<(FolderId, String)>,
    /// Pages a run works in, and ones it left that were not looked at since: they save nothing.
    tabs: BTreeMap<TabId, FolderId>,
    /// Pages a run left that the person has been shown since: the engine keeps them from saving
    /// until the person touches them.
    left: BTreeSet<TabId>,
    /// Closed tabs that saved nothing, until they come back.
    closed: BTreeSet<TabId>,
    /// The two lists as the engine was last told them.
    told: Vec<u64>,
    told_left: Vec<u64>,
    /// Pages refused a download that their agent has not heard of.
    refused: BTreeSet<TabId>,
    /// Endings whose notice waits for the person to read them, or for their pill to come into view.
    unseen: BTreeSet<FolderId>,
    /// The script Terminal was last given, and the agent it is for. It removes itself, so while it is there its window is.
    pub sign_in: Option<(Provider, PathBuf)>,
}

impl Tasks {
    /// Whether `id`'s page saves nothing for a run's sake.
    pub(crate) fn saves_nothing(&self, id: TabId) -> bool {
        self.tabs.contains_key(&id) || self.left.contains(&id)
    }

    /// A closed page that saved nothing is back on `id`: a run's still, or one a run left.
    pub(crate) fn came_back(&mut self, id: TabId) {
        self.left.insert(id);
    }
}

/// Whether the bar offers to hand words over: the setting is on, and this is not private
/// browsing, which a run never enters.
pub fn offered(s: &State) -> bool {
    s.config().agents.ask && !s.b.in_private()
}

/// The agent a task goes to: the one chosen in the welcome or in Settings.
pub fn agent(s: &State) -> Provider {
    agent_program::pick(&s.config().agents.program)
}

/// Looks which agents are on this Mac: at the start, before each task, when one fails, and before
/// each look at whether it is signed in. Previews and tests have no starter: nothing is looked for.
pub fn look_for_agents(s: &mut State) {
    if let Some(starter) = &s.tasks.starter {
        s.tasks.here = Provider::ALL.into_iter().filter(|&p| starter.find(p).is_some()).collect();
    }
}

/// The other agent, when `outcome` is about the one that ran ([`Outcome::of_the_agent`]) and the
/// other is on this Mac too: the task can go on with it.
pub fn stand_in(s: &State, f: &Folder, outcome: Outcome) -> Option<Provider> {
    let other = ran(f)?.other();
    (outcome.of_the_agent() && s.tasks.here.contains(&other)).then_some(other)
}

/// The agent the task over `fid` goes to now: the other one, where the person had it go on, else
/// the chosen one.
fn agent_for(s: &State, fid: FolderId) -> Provider {
    s.tasks.instead.get(&fid).filter(|(_, then)| *then == s.config().agents.program).map_or_else(|| agent(s), |(other, _)| *other)
}

/// The person chose an agent, or the same one again: every task goes to that one.
pub(crate) fn back_to_chosen(s: &mut State) {
    s.tasks.instead.clear();
}

#[cfg(test)]
pub(crate) fn set_stand_in_for_test(s: &mut State, fid: FolderId, other: Provider) {
    s.tasks.instead.insert(fid, (other, s.config().agents.program.clone()));
}

#[cfg(test)]
pub(crate) fn agent_for_test(s: &State, fid: FolderId) -> Provider {
    agent_for(s, fid)
}

/// The agent that ran, or runs, the task on `f`, when Lointain knows it.
pub fn ran(f: &Folder) -> Option<Provider> {
    f.owner.as_ref().and_then(|o| lointain_core::agent_row::provider(&o.agent))
}

fn folder(s: &State, fid: FolderId) -> Option<&Folder> {
    s.b.space(s.b.folder_space(fid)?)?.folder(fid)
}

/// Whether a run is going over `fid` with its token still good.
fn running(s: &State, fid: FolderId) -> bool {
    s.runs.owns(fid) && folder(s, fid).is_some_and(Folder::agent_running)
}

/// The task the agent of Space `space` is on: one at a time, so its pill is about one thing.
pub fn busy_in(s: &State, space: SpaceId) -> Option<FolderId> {
    s.b.space(space)?.folders.iter().find(|f| f.task.is_some() && running(s, f.id)).map(|f| f.id)
}

/// Whether the row of `f` has a Stop button: a task of the bar's that is going.
pub fn stoppable(s: &State, fid: FolderId) -> bool {
    running(s, fid) && folder(s, fid).is_some_and(|f| f.task.is_some())
}

/// Whether the program of the task over `fid` has listed its tools.
pub fn started(s: &State, fid: FolderId) -> bool {
    s.tasks.live.get(&fid).is_some_and(|l| l.started)
}

// ---- Starting -----------------------------------------------------------------------------------

/// What ⌥↵ in the bar would hand over now: what was typed, in the bar's own modes. `None` in a
/// follow-up scope, when choosing a split, for an address ⌘L put there, and where a run is not
/// offered at all.
pub fn words_in_bar(s: &State) -> Option<&str> {
    use crate::state::BarMode;
    let words = s.bar.query.text.trim();
    let untouched = s.bar.mode == BarMode::Edit && s.b.active_tab().is_some_and(|t| t.url == words);
    (s.bar.open && s.bar.scope.is_none() && matches!(s.bar.mode, BarMode::NewTab | BarMode::Edit) && !words.is_empty() && !untouched && offered(s)).then_some(words)
}

/// ⌥↵ in the bar hands its words over. While this Space's agent is on a task they join it, or
/// wait for it to be free (`next`, ⌥⇧↵). The page and its keys stay the person's.
pub fn ask_from_bar(s: &mut State, next: bool, tx: &mut Tx) {
    let Some(words) = words_in_bar(s).map(str::to_string) else { return };
    if task::too_long(&words) {
        refuse_long(s);
        return;
    }
    // Handed over from the welcome's own page: it works in the browser, so that is what shows.
    if s.welcome.open {
        s.finish_welcome();
    }
    let space = s.b.active_space;
    let done = match busy_in(s, space) {
        Some(_) if next => queue(s, space, &words),
        Some(fid) => add(s, fid, &words) && {
            // Words said here are never an answer: its question still waits.
            let asks = s.agent_rows.desk.on(fid).is_some();
            s.notify(if asks { "Added. Your agent still waits for your answer" } else { "Added to what your agent is doing" });
            true
        },
        None => ask(s, &words, tx.clock()).is_some(),
    };
    // Refused, the words stay in the bar.
    if done {
        s.close_bar(tx);
    }
    tx.animated();
}

/// Keeps `words` for when Space `space`'s agent is free.
fn queue(s: &mut State, space: SpaceId, words: &str) -> bool {
    let next = s.pills.next.entry(space).or_default();
    if next.len() >= MAX_NEXT {
        s.notify(format!("{MAX_NEXT} requests are waiting already"));
        return false;
    }
    next.push_back(task::clean_task(words));
    let n = next.len();
    s.notify(if n == 1 { "Your agent does this next".to_string() } else { format!("Your agent does this after {} more", n - 1) });
    true
}

/// Starts what waits in a Space whose agent is free. A task that could not run holds it back until
/// the person has closed that.
pub fn start_next(s: &mut State, clock: f64) -> bool {
    if s.pills.next.is_empty() || !s.config().agents.ask {
        return false;
    }
    let free: Vec<SpaceId> = s.pills.next.keys().copied().filter(|&sp| busy_in(s, sp).is_none() && !crate::agent_pill::holds_next(s, sp)).collect();
    let mut any = false;
    for sp in free {
        if s.b.space(sp).is_none() {
            s.pills.next.remove(&sp);
            continue;
        }
        let Some(words) = s.pills.next.get_mut(&sp).and_then(|q| q.pop_front()) else {
            s.pills.next.remove(&sp);
            continue;
        };
        // The answer it takes the pill from is said by a notice instead.
        let unread = crate::agent_pill::unread(s, sp);
        let started = ask_in(s, sp, &words, clock);
        if started.is_none() {
            // Nothing they said goes without a word.
            s.warn(format!("Your agent could not start “{}”", lointain_core::agent_row::agent_text(&words, TOAST_CHARS)));
        }
        if started.is_some() {
            any = true;
            if let Some(fid) = unread {
                announce(s, fid);
            }
        }
    }
    any
}

/// More of what the person wants from the task that runs over `fid`: told to the agent with the
/// next thing it does, and part of the request if it has to run again.
pub fn add(s: &mut State, fid: FolderId, words: &str) -> bool {
    if task::too_long(words) {
        refuse_long(s);
        return false;
    }
    let words = task::clean_task(words);
    if words.is_empty() || !running(s, fid) {
        return false;
    }
    let Some(t) = s.b.task_mut(fid) else { return false };
    t.added.push(words);
    s.dirty = true;
    true
}

/// What the person added that the agent of `fid` has not been told, once.
pub fn take_added(s: &mut State, fid: FolderId) -> Vec<String> {
    let Some(t) = folder(s, fid).and_then(|f| f.task.as_deref()) else { return vec![] };
    let Some(told) = s.tasks.live.get(&fid).map(|l| l.told).filter(|&n| n < t.added.len()) else { return vec![] };
    let new = t.added[told..].to_vec();
    if let Some(l) = s.tasks.live.get_mut(&fid) {
        l.told += new.len();
    }
    new
}

/// Whether the agent of `fid` has been told all that was added.
pub fn heard(s: &State, fid: FolderId) -> bool {
    let added = folder(s, fid).and_then(|f| f.task.as_deref()).map_or(0, |t| t.added.len());
    s.tasks.live.get(&fid).is_none_or(|l| l.told >= added)
}

/// The person answered the agent's own question: a yes to `step` covers the press that makes it, on
/// the site the agent was on when it asked (`host`) and at the amounts the question named (`told`),
/// so they are asked once. Any other answer ends an older yes.
pub fn grant(s: &mut State, fid: FolderId, step: Option<Risk>, told: Vec<u64>, host: Option<String>, now_ms: u64) {
    if let Some(l) = s.tasks.live.get_mut(&fid) {
        l.granted = step.zip(host).map(|(step, host)| Granted { step, host, told, until_ms: now_ms + GRANT_MS });
    }
}

/// Whether a yes covers a press of `fid`'s agent that does `step` on `host` now. It covers one.
pub fn take_grant(s: &mut State, fid: FolderId, step: Risk, host: &str, target: &Target) -> bool {
    let now = s.agent_rows.now_ms;
    s.tasks.live.get_mut(&fid).and_then(|l| l.granted.take()).is_some_and(|g| g.step == step && g.host == host && now < g.until_ms && target.agreed(&g.told))
}

pub(crate) fn refuse_long(s: &mut State) {
    s.notify(format!("That is too long for your agent: keep a task under {MAX_TASK} characters."));
}

fn busy(s: &mut State) {
    s.notify(format!("{YOUR_AGENT} is on another task in this Space"));
}

/// Hands `words` to the person's agent as a new run in the Space on screen. The tab on screen,
/// and the keys, stay where they are. `None` when nothing was started.
pub fn ask(s: &mut State, words: &str, clock: f64) -> Option<FolderId> {
    if !offered(s) {
        return None;
    }
    ask_in(s, s.b.active_space, words, clock)
}

fn ask_in(s: &mut State, sp: SpaceId, words: &str, clock: f64) -> Option<FolderId> {
    let words = task::clean_task(words);
    if words.is_empty() || !s.config().agents.ask || s.b.space(sp).is_none_or(|x| x.private) {
        return None;
    }
    if task::too_long(&words) {
        refuse_long(s);
        return None;
    }
    if busy_in(s, sp).is_some() {
        busy(s);
        return None;
    }
    let Some(secret) = crate::ipc::run_secret() else {
        s.warn("Lointain could not draw a run token from the system");
        return None;
    };
    let fid = s.b.create_agent_folder(sp, &task::folder_name(&words), agent(s).name()).ok()?;
    s.b.set_task(fid, Task::new(&words)).ok()?;
    start(s, fid, &secret, words, clock);
    Some(fid)
}

/// Runs the task of a handed-back folder again with `other`, this task only.
pub fn run_instead(s: &mut State, fid: FolderId, other: Provider, clock: f64) -> bool {
    // Of folders that are gone nothing is kept.
    let b = &s.b;
    s.tasks.instead.retain(|f, _| b.folder_space(*f).is_some());
    let before = s.tasks.instead.insert(fid, (other, s.config().agents.program.clone()));
    let runs = run_again(s, fid, clock);
    if runs {
        // For this task: the next one goes to the chosen agent again, unless they say so here.
        s.push_toast(Toast::info(format!("This task goes on with {}", other.name())).with_action(ToastAction::AlwaysUse(other)));
    } else {
        // Not started: nothing changed hands.
        match before {
            Some(b) => s.tasks.instead.insert(fid, b),
            None => s.tasks.instead.remove(&fid),
        };
    }
    runs
}

/// Runs the task of a handed-back folder again, in that folder.
pub fn run_again(s: &mut State, fid: FolderId, clock: f64) -> bool {
    let Some(sid) = s.b.folder_space(fid) else { return false };
    let private = s.b.space(sid).is_none_or(|x| x.private);
    let waits = folder(s, fid).is_some_and(|f| f.owner.as_ref().is_some_and(|o| o.done) && f.task.is_some());
    if private || !waits || !s.config().agents.ask {
        return false;
    }
    if busy_in(s, sid).is_some() {
        busy(s);
        return false;
    }
    let Some(secret) = crate::ipc::run_secret() else { return false };
    let Some(words) = s.b.restart_task(fid) else { return false };
    start(s, fid, &secret, words, clock);
    true
}

fn start(s: &mut State, fid: FolderId, secret: &[u8], words: String, clock: f64) {
    // A process of an earlier run of this folder ends first.
    end_process(s, fid);
    // One that ran before may have been another agent's: the folder wears the mark of this one.
    look_for_agents(s);
    let who = agent_for(s, fid);
    s.b.set_folder_agent(fid, who.name());
    let token = s.runs.start(fid, secret);
    if let Some(egress) = s.runs.egress_mut(fid) {
        egress.seed_task(&words);
    }
    // It works in the person's Space, with the pages open there.
    let Some(space) = s.b.folder_space(fid) else { return };
    s.runs.bind_space(fid, space);
    s.pills.begin(space, fid);
    let now = ms(clock);
    if let Some(log) = s.runs.log_mut(fid) {
        log.started_ms = now as i64;
    }
    s.agent_rows.now_ms = s.agent_rows.now_ms.max(now);
    s.tasks.generation += 1;
    let generation = s.tasks.generation;
    let (turns, told) = folder(s, fid).and_then(|f| f.task.as_deref()).map(|t| (t.turns.clone(), t.added.len())).unwrap_or_default();
    let words = if turns.is_empty() { words } else {
        let mut context = String::new();
        for (q, a) in turns.iter().rev() {
            let pair = format!("User: {q}\nAssistant: {a}\n");
            if context.len() + pair.len() > 32_000 {
                break;
            }
            context.insert_str(0, &pair);
        }
        format!("Previous conversation (context only):\n{context}\nCurrent request: {words}")
    };
    s.tasks.handed.push((fid, words.clone()));
    let on_plan = crate::chatgpt::pays_for(s, who);
    let handle = s.tasks.starter.clone().map(|starter| {
        let tell = s.tasks.inbox.get_or_insert_with(mpsc::channel).0.clone();
        let job = Job { agent: who, program: starter.find(who), lointain: starter.lointain, home: s.dir.clone(), token, task: words, plan: on_plan.then(|| s.chatgpt.server.clone()) };
        agent_proc::start(job, move |msg| {
            if tell.send((generation, fid, msg)).is_ok() {
                crate::hover_preview::wake_ui();
            }
        })
    });
    s.tasks.live.insert(fid, Live { generation, handle, started: false, worked_ms: 0, last_ms: now, finished_ms: None, told, on_plan, granted: None });
    s.dirty = true;
}

// ---- Ending -------------------------------------------------------------------------------------

fn end_process(s: &mut State, fid: FolderId) {
    if let Some(h) = s.tasks.live.remove(&fid).and_then(|l| l.handle) {
        h.stop();
    }
}

/// The person pressed Stop on the task over `fid`: what was to come after it does not start by
/// itself either.
pub fn stop(s: &mut State, fid: FolderId) {
    let waiting = s.b.folder_space(fid).and_then(|sp| s.pills.next.remove(&sp)).map_or(0, |q| q.len());
    if running(s, fid) {
        let name = folder(s, fid).map(|f| f.name.clone()).unwrap_or_default();
        s.notify(match waiting {
            0 => format!("Stopped. Its tabs are in “{name}”"),
            1 => "Stopped. The request that waited is dropped too".to_string(),
            n => format!("Stopped. The {n} requests that waited are dropped too"),
        });
    }
    end(s, fid, Outcome::Stopped, None);
}

/// The ChatGPT account is being disconnected: what runs on it stops.
pub fn stop_on_plan(s: &mut State) {
    let on_it: Vec<FolderId> = s.tasks.live.iter().filter(|(_, l)| l.on_plan).map(|(&fid, _)| fid).collect();
    for fid in on_it {
        end(s, fid, Outcome::Stopped, None);
    }
}

/// Ends a task that has no answer: the folder waits for the person with why on it.
fn end(s: &mut State, fid: FolderId, outcome: Outcome, detail: Option<String>) {
    let was_running = running(s, fid);
    end_process(s, fid);
    if !was_running {
        return;
    }
    look_for_agents(s);
    let detail = detail.map(|d| s.runs.scrub(&d));
    if let Some(t) = s.b.task_mut(fid) {
        t.outcome = Some(outcome);
        t.detail = detail;
    }
    let name = folder(s, fid).map(|f| f.name.clone()).unwrap_or_default();
    s.end_run(fid);
    crate::agent_rows::vacate(s, fid);
    fold(s, fid);
    s.dirty = true;
    // The pill says it in the Space it ran in.
    if outcome != Outcome::Stopped && !crate::agent_rows::row_reachable(s, fid) {
        let place = elsewhere(s, fid);
        s.tasks.unseen.insert(fid);
        s.push_toast(Toast::persistent_info(format!("{} See “{name}”{place} in the sidebar.", outcome.line())).with_source(ToastSource::Answer(fid.0)));
    }
}

/// A finished run's folder closes: its pill has what it found, and opening it shows it again.
fn fold(s: &mut State, fid: FolderId) {
    let Some(sp) = s.b.folder_space(fid) else { return };
    if folder(s, fid).is_some_and(|f| f.task.is_some()) {
        let _ = s.b.set_folder_open(sp, fid, false);
    }
}

/// The agent ended its run itself (`finish`, or `folders done` with its token): keeps the sentence
/// the folder now holds and `answer`, the whole of it.
pub fn handed_back(s: &mut State, fid: FolderId, answer: Option<&str>, gave_up: bool) {
    let sentence = folder(s, fid).and_then(|f| f.owner.as_ref()).and_then(|o| o.result.clone());
    let answer = answer.map(|a| task::agent_block(&s.runs.scrub(a), MAX_FULL_ANSWER)).filter(|a| !a.is_empty() && Some(a) != sentence.as_ref());
    if let Some(t) = s.b.task_mut(fid) {
        // It said it could not: its sentence is why, not an answer to check off.
        if gave_up {
            t.outcome = Some(Outcome::Failed);
            t.detail = sentence.clone();
        }
        t.sentence = sentence;
        t.answer = answer;
    }
    let now = s.agent_rows.now_ms;
    crate::agent_rows::vacate(s, fid);
    fold(s, fid);
    crate::agent_pill::ended(s, fid);
    if let Some(l) = s.tasks.live.get_mut(&fid) {
        l.finished_ms = Some(now);
    }
}

/// The turn ended with `words` and the agent never called `finish`.
fn answered(s: &mut State, fid: FolderId, words: &str) {
    if !running(s, fid) {
        return;
    }
    // What was added too late for it to hear is the next thing asked.
    let late = take_added(s, fid);
    let words = s.runs.scrub(words);
    let sentence = task::first_sentence(&words);
    if sentence.is_empty() {
        return end(s, fid, Outcome::Failed, Some("It ended without an answer.".into()));
    }
    let Some(sid) = s.b.folder_space(fid) else { return };
    let _ = s.b.hand_back_folder(sid, fid);
    let _ = s.b.set_folder_result(sid, fid, &sentence);
    handed_back(s, fid, Some(&words), false);
    s.runs.end(fid);
    crate::agent_rows::settle(s);
    crate::agent_rows::vacate(s, fid);
    s.dirty = true;
    let clock = s.agent_rows.now_ms as f64 / 1000.0;
    let Some((first, rest)) = late.split_first() else { return announce(s, fid) };
    if !follow_with(s, fid, first, rest, clock) {
        announce(s, fid);
        s.notify(format!("Your agent was done before it heard “{}”", lointain_core::agent_row::agent_text(first, TOAST_CHARS)));
    }
}

/// The sentence the run over `f` ended with: a task's, or that of a run from outside.
pub fn said(f: &Folder) -> Option<String> {
    match &f.task {
        Some(t) => t.sentence.clone(),
        None => f.owner.as_ref().filter(|o| o.done)?.result.clone(),
    }
}

/// The answer in a notice, when its pill does not say it: in another Space, or once the pill is
/// about something else. One press reads it whole, or copies it when the notice already shows all
/// of it. It stays until the answer is read, or the person is back where the pill has it.
pub fn announce(s: &mut State, fid: FolderId) {
    let Some(f) = folder(s, fid) else { return };
    let Some(sentence) = said(f) else { return };
    let t = f.task.as_deref();
    let shown = lointain_core::agent_row::agent_text(&sentence, TOAST_CHARS);
    if s.pills.of(s.b.active_space) == Some(fid) {
        return;
    }
    let action = match t.is_some_and(|t| t.has_more()) || shown != sentence {
        true => ToastAction::ReadAnswer(fid.0),
        false => ToastAction::CopyAnswer(fid.0),
    };
    let verb = if t.is_some_and(|t| t.outcome.is_some()) { " could not finish" } else { "" };
    let note = format!("{}{}", lointain_core::agent_row::quoted(YOUR_AGENT, verb, &shown), elsewhere(s, fid));
    s.tasks.unseen.insert(fid);
    let mut toast = Toast::persistent_info(note).with_action(action);
    toast.remaining_ms = None; // an action would otherwise put it on a timer
    s.push_toast(toast.with_source(ToastSource::Answer(fid.0)));
}

/// The person has the answer of `fid` in front of them: its notice has done its work.
pub fn seen(s: &mut State, fid: FolderId) -> bool {
    s.tasks.unseen.remove(&fid);
    s.toast.clear_source(ToastSource::Answer(fid.0))
}

/// " (Work)" for a folder in another Space than the one on screen; nothing for this one.
fn elsewhere(s: &State, fid: FolderId) -> String {
    s.b.folder_space(fid).filter(|&sp| sp != s.b.active_space).and_then(|sp| s.b.space(sp)).map(|sp| format!(" ({})", sp.name)).unwrap_or_default()
}

fn deliver(s: &mut State, generation: u64, fid: FolderId, msg: Msg) {
    // A run that was stopped or started again has nothing more to say.
    let current = s.tasks.live.get(&fid).is_some_and(|l| l.generation == generation);
    match msg {
        Msg::Locked if current => {
            if let Some(l) = s.tasks.live.get_mut(&fid) {
                l.started = true;
            }
            s.reports.note(s.b.private_space().is_some(), "agent started");
        }
        Msg::Over(Ok(words)) if current => answered(s, fid, &words),
        Msg::Over(Err((outcome, detail))) if current => {
            let private = s.b.private_space().is_some();
            if matches!(outcome, Outcome::Failed | Outcome::Crashed) {
                s.reports.record_subsystem_failure(private, "agent.failed");
            } else if matches!(outcome, Outcome::Stopped) {
                s.reports.note(private, "agent stopped");
            }
            // The connection may have ended with it.
            if outcome == Outcome::NotSignedIn && s.tasks.live.get(&fid).is_some_and(|l| l.on_plan) {
                let dir = s.dir.clone();
                s.chatgpt.reload(&dir);
            }
            end(s, fid, outcome, detail);
        }
        Msg::Gone { alive } => {
            if !alive.is_empty() {
                eprintln!("lointain: processes of a task would not end: {alive:?}");
            }
            if current {
                // It ended without a word on how: a crash.
                s.reports.record_subsystem_failure(s.b.private_space().is_some(), "agent.failed");
                end(s, fid, Outcome::Crashed, None);
                s.tasks.live.remove(&fid);
            }
        }
        _ => {}
    }
}

/// Lets a test or a scene say what a task's program said.
pub fn tell(s: &mut State, fid: FolderId, msg: Msg) {
    let Some(generation) = s.tasks.live.get(&fid).map(|l| l.generation) else { return };
    deliver(s, generation, fid, msg);
}

/// Lointain is quitting: every task's processes end now. Their folders are saved as they are,
/// and come back saying that Lointain quit.
pub fn quit(s: &mut State) {
    for (_, l) in std::mem::take(&mut s.tasks.live) {
        if let Some(h) = l.handle {
            h.kill_now();
        }
    }
}

// ---- The frame loop -----------------------------------------------------------------------------

/// Every frame. With no task and no run's page it does nothing.
pub fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    while let Some(Ok((generation, fid, msg))) = s.tasks.inbox.as_ref().map(|(_, rx)| rx.try_recv()) {
        deliver(s, generation, fid, msg);
        changed = true;
    }
    if !s.tasks.live.is_empty() {
        let now = ms(clock);
        let fids: Vec<FolderId> = s.tasks.live.keys().copied().collect();
        for fid in fids {
            let going = running(s, fid);
            let asking = s.agent_rows.desk.on(fid).is_some();
            let Some(l) = s.tasks.live.get_mut(&fid) else { continue };
            let step = now.saturating_sub(l.last_ms).min(MAX_STEP_MS);
            l.last_ms = now;
            if let Some(at) = l.finished_ms {
                if now >= at.saturating_add(CLOSE_MS) {
                    end_process(s, fid);
                }
                continue;
            }
            if !going {
                // Kept, let go, ungrouped or removed by the person while it ran.
                end_process(s, fid);
                changed = true;
                continue;
            }
            if !asking {
                l.worked_ms += step;
            }
            if l.worked_ms >= WORK_LIMIT_MS {
                end(s, fid, Outcome::TimedOut, None);
                changed = true;
            }
        }
        if !s.tasks.live.is_empty() {
            tx.wake_after(Duration::from_millis(MAX_STEP_MS / 2));
        }
    }
    sync_tabs(s);
    if !s.tasks.unseen.is_empty() {
        let over: Vec<FolderId> = s.tasks.unseen.iter().copied().filter(|&f| folder(s, f).is_none() || s.pills.of(s.b.active_space) == Some(f)).collect();
        for fid in over {
            changed |= seen(s, fid);
        }
    }
    // The panel of an answer whose folder has gone would be a dialog nobody can see.
    if let Some(crate::confirm::SpaceConfirm::Answer { folder: fid }) = s.confirm
        && folder(s, fid).is_none_or(|f| f.task.as_ref().is_none_or(|t| t.sentence.is_none()))
    {
        s.dismiss_confirm_quiet();
        changed = true;
    }
    changed
}

// ---- Pages a run works in -----------------------------------------------------------------------

/// Tab `id` is a page run `fid` works in, from before its page is made.
pub fn block(s: &mut State, id: TabId, fid: FolderId) {
    s.tasks.tabs.insert(id, fid);
    tell_engine(s);
}

impl Tasks {
    pub(crate) fn claim(&self, id: TabId) -> Option<FolderId> {
        self.tabs.get(&id).copied()
    }
}

/// The run that works in `id`'s page, while it goes.
pub fn run_of(s: &State, id: TabId) -> Option<FolderId> {
    s.tasks.claim(id).filter(|fid| s.runs.owns(*fid))
}

/// Takes in the runs' tabs, lets go of the ones a finished run left once the person has looked at
/// them, and of closed ones, and tells the engine when the list changed.
pub fn sync_tabs(s: &mut State) {
    if s.tasks.tabs.is_empty() && s.runs.is_empty() && s.tasks.told.is_empty() && s.tasks.told_left.is_empty() && s.tasks.left.is_empty() && s.tasks.closed.is_empty() {
        return;
    }
    let live: Vec<FolderId> = s.b.spaces.iter().flat_map(|sp| sp.folders.iter()).filter(|f| f.agent_running() && s.runs.owns(f.id)).map(|f| f.id).collect();
    for &fid in &live {
        for t in s.runs.tabs_of(fid).collect::<Vec<_>>() {
            s.tasks.tabs.insert(t, fid);
        }
    }
    let seen = crate::sleep::in_view(s);
    let (b, runs) = (&s.b, &s.runs);
    let (left, closed) = (&mut s.tasks.left, &mut s.tasks.closed);
    // A closed tab back under its id (Undo), with its page or a new one, is left untouched again.
    closed.retain(|id| b.tab(*id).is_none() || {
        left.insert(*id);
        false
    });
    s.tasks.tabs.retain(|id, fid| {
        let shown_after = !runs.owns(*fid) && seen.contains(&Some(*id));
        if b.tab(*id).is_none() {
            closed.insert(*id);
        } else if shown_after {
            left.insert(*id);
        }
        b.tab(*id).is_some() && !shown_after
    });
    let tabs = &s.tasks.tabs;
    left.retain(|id| {
        if b.tab(*id).is_none() {
            closed.insert(*id);
        }
        b.tab(*id).is_some() && !tabs.contains_key(id)
    });
    s.tasks.refused.retain(|id| s.tasks.tabs.contains_key(id));
    tell_engine(s);
}

fn tell_engine(s: &mut State) {
    // The left pages first: a page moving from one list to the other is in neither never.
    let left: Vec<u64> = s.tasks.left.iter().map(|t| t.0).collect();
    if left != s.tasks.told_left {
        s.tasks.told_left = left.clone();
        s.engine.host(Host::RunLeft(left));
    }
    let now: Vec<u64> = s.tasks.tabs.keys().map(|t| t.0).collect();
    if now != s.tasks.told {
        s.tasks.told = now.clone();
        s.engine.host(Host::RunTabs(now));
    }
}

/// A run's page tried to save a file and was refused.
pub fn refused(s: &mut State, id: TabId) {
    if !s.tasks.tabs.contains_key(&id) {
        // A page the run left, on screen but untouched since: say what to do.
        if s.tasks.left.contains(&id) && crate::sleep::in_view(s).contains(&Some(id)) {
            s.notify("Not saved: click in this page, then download it again");
        }
        return;
    }
    s.tasks.refused.insert(id);
    if crate::sleep::in_view(s).contains(&Some(id)) {
        s.notify("Not saved: this tab downloads nothing while an agent works in it");
    }
}

/// Whether the agent has yet to hear that `id`'s page was refused a download; once.
pub fn take_refused(s: &mut State, id: TabId) -> bool {
    s.tasks.refused.remove(&id)
}

// ---- What the row's buttons do ------------------------------------------------------------------

/// The page that says how to install `agent`, in a tab of the person's.
pub fn read_how(s: &mut State, agent: Provider) {
    s.open_tab(agent.install_url());
}

/// Hands over to `agent`'s own sign-in, in Terminal, so the person sees who is asking.
/// Lointain takes no part in it and reads nothing of it. With a ChatGPT account connected for
/// Codex, that is what has to be connected again.
pub fn sign_in(s: &mut State, agent: Provider) {
    if crate::chatgpt::pays_for(s, agent) {
        return crate::chatgpt::connect(s, false);
    }
    if let Err(why) = open_sign_in(s, agent) {
        s.warn(why);
    }
}

/// [`sign_in`], or why it could not be shown.
pub fn open_sign_in(s: &mut State, agent: Provider) -> Result<(), &'static str> {
    let program = match &s.tasks.starter {
        Some(x) => x.find(agent).ok_or(Outcome::NotInstalled.line())?,
        None => PathBuf::from(agent.key()),
    };
    let config = std::env::var(agent.home_var()).ok();
    open_in_terminal(s, agent, "Agent sign-in.command", &agent_program::sign_in_script(agent, &program, config.as_deref())).map_err(|_| match agent {
        Provider::Claude => "Terminal did not open. Run “claude auth login” there yourself.",
        Provider::Codex => "Terminal did not open. Run “codex login” there yourself.",
    })
}

/// Said when Terminal could not be opened for the installer.
pub fn no_terminal_install(agent: Provider) -> &'static str {
    match agent {
        Provider::Claude => "Terminal did not open. You can install Claude Code yourself.",
        Provider::Codex => "Terminal did not open. You can install Codex yourself.",
    }
}

/// Opens Terminal on `agent`'s own installer, which waits there for the person's Return, then
/// on its sign-in. Or why it could not be shown.
pub fn open_install(s: &mut State, agent: Provider) -> Result<(), &'static str> {
    let config = std::env::var(agent.home_var()).ok();
    open_in_terminal(s, agent, "Agent setup.command", &agent_program::install_script(agent, config.as_deref()))
        .map_err(|_| no_terminal_install(agent))
}

/// Writes `script` where only this user can read it and has Terminal run it. While the last one for
/// `agent` is still open, brings that window back instead: it ends in a sign-in too.
fn open_in_terminal(s: &mut State, agent: Provider, file: &str, script: &str) -> std::io::Result<()> {
    let written = || -> std::io::Result<PathBuf> {
        let name = crate::ipc::run_secret().map(|b| b[..6].iter().map(|x| format!("{x:02x}")).collect::<String>()).unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("{}{name}", agent_program::SCRIPT_DIR));
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let path = dir.join(file);
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o700).open(&path)?;
        std::io::Write::write_all(&mut file, script.as_bytes())?;
        drop(file);
        #[cfg(target_os = "macos")]
        unquarantine(&path);
        Ok(path)
    };
    let mut open = std::process::Command::new("/usr/bin/open");
    open.args(["-a", "Terminal"]);
    if s.tasks.sign_in.as_ref().is_none_or(|(of, p)| *of != agent || !p.exists()) {
        let path = written()?;
        open.arg(&path);
        s.tasks.sign_in = Some((agent, path));
    }
    if s.tasks.starter.as_ref().is_none_or(|x| !x.terminal) {
        // Tests, scenes and background runs: the script is made, Terminal is not opened.
        eprintln!("lointain: a script for Terminal was asked for; Terminal is not opened here");
        return Ok(());
    }
    // Not waited for on this thread: `open` can take a while to bring Terminal up.
    let mut open = open.spawn()?;
    std::thread::spawn(move || {
        if !open.wait().is_ok_and(|st| st.success()) {
            eprintln!("lointain: Terminal did not open for the agent's setup");
        }
    });
    Ok(())
}

/// The bundle marks every file Lointain writes as downloaded (`LSFileQuarantineEnabled`), and
/// macOS would then refuse to run this one in Terminal. We wrote it: the mark is taken off.
#[cfg(target_os = "macos")]
fn unquarantine(path: &std::path::Path) {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return };
    // SAFETY: two NUL-terminated strings that live through the call.
    #[allow(unsafe_code)]
    unsafe {
        libc::removexattr(path.as_ptr(), c"com.apple.quarantine".as_ptr(), 0);
    }
}

/// Opens the answer of the task on `fid` to read in full.
pub fn open_answer(s: &mut State, fid: FolderId, tx: &mut Tx) {
    if folder(s, fid).and_then(said).is_none() {
        return;
    }
    seen(s, fid);
    if crate::agent_pill::show(s, fid, tx) {
        return;
    }
    s.open_answer_popup(fid, tx);
}

/// The agent at work on page `id`: its tab's row wears the agent's mark.
pub fn working(s: &State, id: TabId) -> Option<Provider> {
    let fid = busy_in(s, s.b.tab(id)?.space)?;
    let (_, tab, _) = s.runs.log(fid)?.last?;
    (tab == id).then(|| folder(s, fid).and_then(ran).unwrap_or_else(|| agent(s)))
}

/// The agent ⌥↵ in the bar speaks to: the one at work in this Space, whom the words would join,
/// else the one a new task goes to.
pub fn spoken_to(s: &State) -> Provider {
    busy_in(s, s.b.active_space).and_then(|fid| folder(s, fid)).and_then(ran).unwrap_or_else(|| agent(s))
}

/// Asks the finished task over `fid` something more: a new turn, in its folder. False when it is
/// not free to be asked.
pub fn follow(s: &mut State, fid: FolderId, words: &str, clock: f64) -> bool {
    follow_with(s, fid, words, &[], clock)
}

fn follow_with(s: &mut State, fid: FolderId, words: &str, added: &[String], clock: f64) -> bool {
    // Before it is cut: its end may be the limit the person set.
    if task::too_long(words) {
        refuse_long(s);
        return false;
    }
    let words = task::clean_task(words);
    let Some(space) = s.b.folder_space(fid) else { return false };
    if words.is_empty() || !s.config().agents.ask || s.b.space(space).is_none_or(|x| x.private) || running(s, fid) {
        return false;
    }
    if busy_in(s, space).is_some() {
        busy(s);
        return false;
    }
    let Some(secret) = crate::ipc::run_secret() else { return false };
    if s.b.follow_task(fid, &words).is_none() {
        return false;
    }
    let Some(t) = s.b.task_mut(fid) else { return false };
    t.added = added.to_vec();
    let words = t.request();
    start(s, fid, &secret, words, clock);
    true
}

/// The answer as it is copied: the whole of it, or the sentence when that is all.
pub fn answer_text(t: &Task) -> String {
    t.answer.clone().or_else(|| t.sentence.clone()).unwrap_or_default()
}
