//! Tasks handed to the person's own agent from the command bar, on the app's side: making the
//! run and its folder, starting and stopping its process (`agent_proc.rs`), what its ending
//! leaves on the folder, and which pages may not save files because a run works in them.
//!
//! The words and the outcomes are `lointain_core::agent_task`; the lock and what Claude Code
//! prints are `lointain_core::claude_code`; the row is drawn by `view/agent_row.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use lointain_core::agent_task::{self as task, MAX_FULL_ANSWER, MAX_RUNNING, MAX_TASK, Outcome, Task, WORK_LIMIT_MS};
use lointain_core::claude_code::{self, NAME};
use lointain_core::toast::{Toast, ToastAction, ToastSource};
use lointain_core::{Folder, FolderId, TabId};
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

/// What starts a real process. None in tests and headless scenes: tasks are made, nothing runs.
#[derive(Clone, Debug)]
pub struct Starter {
    /// `claude`, when it is not to be looked for.
    pub program: Option<PathBuf>,
    /// This program, which serves the tools as `lointain mcp`.
    pub lointain: PathBuf,
    /// Whether Terminal may be opened: not by a run that stays in the background.
    pub terminal: bool,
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
}

pub struct Conversation {
    pub tab: TabId,
    pub previous: Option<TabId>,
    pub space: lointain_core::SpaceId,
    pub draft: rune::TextEdit,
    pub turns: Vec<(String, String)>,
    pub steps: Vec<String>,
}

#[derive(Default)]
pub struct Tasks {
    pub chats: BTreeMap<FolderId, Conversation>,
    pub starter: Option<Starter>,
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
    /// The two lists as the engine was last told them.
    told: Vec<u64>,
    told_left: Vec<u64>,
    /// Pages refused a download that their agent has not heard of.
    refused: BTreeSet<TabId>,
    /// Answers whose notice waits for its row to come into view.
    unseen: BTreeSet<FolderId>,
    /// Answers whose notice is on a timer: it stays instead if the row goes out of sight first.
    fresh: BTreeSet<FolderId>,
    /// The sign-in script made last, when Terminal was not to be opened.
    pub sign_in: Option<PathBuf>,
}

pub fn restored(b: &lointain_core::Browser) -> Tasks {
    let mut tasks = Tasks::default();
    for sp in b.spaces.iter().filter(|sp| !sp.private) {
        for f in &sp.folders {
            if let Some(task) = f.task.as_ref() && let Some(tab) = task.conversation {
                tasks.chats.insert(f.id, Conversation { tab, previous: None, space: sp.id, draft: Default::default(), turns: task.turns.clone(), steps: vec![] });
            }
        }
    }
    tasks
}

/// Whether the bar offers to hand words over: the setting is on, and this is not private
/// browsing, which a run never enters.
pub fn offered(s: &State) -> bool {
    s.config.agents.ask && !s.b.in_private()
}

fn folder(s: &State, fid: FolderId) -> Option<&Folder> {
    s.b.space(s.b.folder_space(fid)?)?.folder(fid)
}

/// Whether a run is going over `fid` with its token still good.
fn running(s: &State, fid: FolderId) -> bool {
    s.runs.owns(fid) && folder(s, fid).is_some_and(Folder::agent_running)
}

fn running_tasks(s: &State) -> usize {
    s.tasks.live.iter().filter(|(fid, l)| l.finished_ms.is_none() && running(s, **fid)).count()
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

/// Start a native conversation. At the run limit, keep the request in the bar.
pub fn ask_from_bar(s: &mut State, tx: &mut Tx) {
    let Some(words) = words_in_bar(s).map(str::to_string) else { return };
    if task::too_long(&words) {
        refuse_long(s);
        return;
    }
    if running_tasks(s) >= MAX_RUNNING {
        busy(s);
        return;
    }
    s.close_bar(tx);
    if let Some(fid) = ask(s, &words, tx.clock()) {
        if let Some(tab) = attach(s, fid, &words) {
            tx.scroll_into_view(format!("tab-{}", tab.0));
        }
    }
    tx.animated();
}

pub(crate) fn attach(s: &mut State, fid: FolderId, words: &str) -> Option<TabId> {
    let space = s.b.active_space;
    let previous = s.b.current().active;
    let tab = s.b.new_tab(space, "lointain://agent").ok()?;
    let t = s.b.tab_mut(tab)?;
    t.title = format!("Agent · {}", task::folder_name(words));
    t.loading = false;
    s.tasks.chats.insert(fid, Conversation { tab, previous, space, draft: Default::default(), turns: vec![], steps: vec![] });
    s.b.task_mut(fid)?.conversation = Some(tab);
    s.runs.bind_conversation(fid, space, tab);
    s.engine.send(lointain_engine::seam::Command::FocusUi);
    Some(tab)
}

fn refuse_long(s: &mut State) {
    s.notify(format!("That is too long for {NAME}: keep a task under {MAX_TASK} characters."));
}

fn busy(s: &mut State) {
    s.notify(format!("{NAME} is already busy with {MAX_RUNNING} tasks. Stop one, or wait for one to finish."));
}

/// Hands `words` to the person's agent as a new run in the Space on screen. The tab on screen,
/// and the keys, stay where they are. `None` when nothing was started.
pub fn ask(s: &mut State, words: &str, clock: f64) -> Option<FolderId> {
    let words = task::clean_task(words);
    if words.is_empty() || !offered(s) {
        return None;
    }
    if task::too_long(&words) {
        refuse_long(s);
        return None;
    }
    if running_tasks(s) >= MAX_RUNNING {
        busy(s);
        return None;
    }
    let Some(secret) = crate::ipc::run_secret() else {
        s.warn("Lointain could not draw a run token from the system");
        return None;
    };
    let sp = s.b.active_space;
    let fid = s.b.create_agent_folder(sp, &task::folder_name(&words), NAME).ok()?;
    s.b.set_task(fid, Task::new(&words)).ok()?;
    start(s, fid, &secret, words, clock);
    Some(fid)
}

/// Runs the task of a handed-back folder again, in that folder.
pub fn run_again(s: &mut State, fid: FolderId, clock: f64) -> bool {
    let Some(sid) = s.b.folder_space(fid) else { return false };
    let private = s.b.space(sid).is_none_or(|x| x.private);
    let waits = folder(s, fid).is_some_and(|f| f.owner.as_ref().is_some_and(|o| o.done) && f.task.is_some());
    if private || !waits || !s.config.agents.ask {
        return false;
    }
    if running_tasks(s) >= MAX_RUNNING {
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
    let token = s.runs.start(fid, secret);
    if let Some(c) = s.tasks.chats.get_mut(&fid) {
        if let Some(t) = s.b.task_mut(fid) {
            t.conversation = Some(c.tab);
            t.turns.clone_from(&c.turns);
        }
        s.runs.bind_conversation(fid, c.space, c.tab);
        c.steps.clear();
    }
    let now = ms(clock);
    if let Some(log) = s.runs.log_mut(fid) {
        log.started_ms = now as i64;
    }
    s.agent_rows.now_ms = s.agent_rows.now_ms.max(now);
    s.tasks.generation += 1;
    let generation = s.tasks.generation;
    let words = if let Some(c) = s.tasks.chats.get(&fid).filter(|c| !c.turns.is_empty()) {
        let mut context = String::new();
        for (q,a) in c.turns.iter().rev() {
            let pair = format!("User: {q}\nAssistant: {a}\n");
            if context.len() + pair.len() > 32000 { break; }
            context.insert_str(0, &pair);
        }
        format!("Previous conversation (context only):\n{context}\nCurrent request: {words}")
    } else { words };
    s.tasks.handed.push((fid, words.clone()));
    let handle = s.tasks.starter.clone().map(|starter| {
        let tell = s.tasks.inbox.get_or_insert_with(mpsc::channel).0.clone();
        let job = Job { program: starter.program, lointain: starter.lointain, home: s.dir.clone(), token, task: words };
        agent_proc::start(job, move |msg| {
            if tell.send((generation, fid, msg)).is_ok() {
                crate::hover_preview::wake_ui();
            }
        })
    });
    s.tasks.live.insert(fid, Live { generation, handle, started: false, worked_ms: 0, last_ms: now, finished_ms: None });
    s.dirty = true;
}

// ---- Ending -------------------------------------------------------------------------------------

fn end_process(s: &mut State, fid: FolderId) {
    if let Some(h) = s.tasks.live.remove(&fid).and_then(|l| l.handle) {
        h.stop();
    }
}

/// The person pressed Stop on the task over `fid`.
pub fn stop(s: &mut State, fid: FolderId) {
    end(s, fid, Outcome::Stopped, None);
}

/// Ends a task that has no answer: the folder waits for the person with why on it.
fn end(s: &mut State, fid: FolderId, outcome: Outcome, detail: Option<String>) {
    let was_running = running(s, fid);
    end_process(s, fid);
    if !was_running {
        return;
    }
    let detail = detail.map(|d| s.runs.scrub(&d));
    if let Some(t) = s.b.task_mut(fid) {
        t.outcome = Some(outcome);
        t.detail = detail;
    }
    let name = folder(s, fid).map(|f| f.name.clone()).unwrap_or_default();
    s.end_run(fid);
    crate::agent_rows::vacate(s, fid);
    s.dirty = true;
    if outcome != Outcome::Stopped {
        let place = elsewhere(s, fid);
        s.notify(format!("{} See “{name}”{place} in the sidebar.", outcome.line(NAME)));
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
    if folder(s, fid).is_some_and(|f| f.task.is_some()) {
        crate::agent_rows::vacate(s, fid);
    }
    if let Some(l) = s.tasks.live.get_mut(&fid) {
        l.finished_ms = Some(now);
    }
}

/// The turn ended with `words` and the agent never called `finish`.
fn answered(s: &mut State, fid: FolderId, words: &str) {
    if !running(s, fid) {
        return;
    }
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
    announce(s, fid);
}

/// The answer itself, wherever the person is: one press reads it whole, or copies it when the
/// notice already shows all of it. With the row out of sight the notice stays until it is seen.
pub fn announce(s: &mut State, fid: FolderId) {
    let Some(t) = folder(s, fid).and_then(|f| f.task.as_deref()) else { return };
    let Some(sentence) = t.sentence.clone() else { return };
    let shown = lointain_core::agent_row::agent_text(&sentence, TOAST_CHARS);
    if s.tasks.chats.get(&fid).is_some_and(|c| crate::sleep::in_view(s).contains(&Some(c.tab))) {
        return;
    }
    let action = match s.tasks.chats.contains_key(&fid) || t.has_more() || shown != sentence {
        true => ToastAction::ReadAnswer(fid.0),
        false => ToastAction::CopyAnswer(fid.0),
    };
    let verb = if t.outcome.is_some() { " could not finish" } else { "" };
    let note = format!("{}{}", lointain_core::agent_row::quoted(NAME, verb, &shown), elsewhere(s, fid));
    let toast = match crate::agent_rows::row_reachable(s, fid) {
        true => {
            s.tasks.fresh.insert(fid);
            Toast::success(note).with_action(action)
        }
        false => {
            s.tasks.unseen.insert(fid);
            let mut toast = Toast::persistent_info(note).with_action(action);
            toast.remaining_ms = None; // an action would otherwise put it on a timer
            toast
        }
    };
    s.push_toast(toast.with_source(ToastSource::Answer(fid.0)));
}

/// The person has the answer of `fid` in front of them: its notice has done its work.
pub fn seen(s: &mut State, fid: FolderId) -> bool {
    s.tasks.unseen.remove(&fid);
    s.tasks.fresh.remove(&fid);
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
        }
        Msg::Over(Ok(words)) if current => answered(s, fid, &words),
        Msg::Over(Err((outcome, detail))) if current => end(s, fid, outcome, detail),
        Msg::Gone { alive } => {
            if !alive.is_empty() {
                eprintln!("lointain: processes of a task would not end: {alive:?}");
            }
            if current {
                // It ended without a word on how: a crash.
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
    let gone: Vec<_> = s.tasks.chats.iter().filter(|(_, c)| !s.b.tab(c.tab).is_some_and(|t| t.open && t.space == c.space && t.url == "lointain://agent")).map(|(&fid, c)| (fid, c.space, c.tab)).collect();
    for (fid, space, tab) in gone {
        if running(s, fid) {
            stop(s, fid);
            changed = true;
        }
        // Undo restores the original id. Reopen from the shelf remaps it in reopen_closed.
        if let Some(t) = s.b.tab(tab).filter(|t| t.url == "lointain://agent") {
            let dst = t.space;
            if dst != space && s.b.move_folder_to_space(fid, dst).is_ok() {
                let c = s.tasks.chats.get_mut(&fid).unwrap();
                c.space = dst;
                c.previous = None;
                changed = true;
            }
            continue;
        }
        if s.closed.iter().any(|entry| entry.tab.id == tab) { continue; }
        s.tasks.chats.remove(&fid);
        let _ = s.b.dissolve_folder(space, fid);
        changed = true;
    }
    sync_tabs(s);
    if !s.tasks.fresh.is_empty() {
        let up = match s.visible_toast().map(|t| t.source) {
            Some(ToastSource::Answer(fid)) => Some(FolderId(fid)),
            _ => None,
        };
        // A notice that has gone by itself was in front of the person long enough.
        s.tasks.fresh.retain(|&f| up == Some(f));
        if let Some(fid) = up.filter(|f| s.tasks.fresh.contains(f) && !crate::agent_rows::row_reachable(s, *f)) {
            s.tasks.fresh.remove(&fid);
            announce(s, fid);
            changed = true;
        }
    }
    if !s.tasks.unseen.is_empty() {
        let over: Vec<FolderId> = s.tasks.unseen.iter().copied().filter(|&f| crate::agent_rows::row_reachable(s, f) || folder(s, f).is_none()).collect();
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
    if s.tasks.tabs.is_empty() && s.runs.is_empty() && s.tasks.told.is_empty() && s.tasks.told_left.is_empty() && s.tasks.left.is_empty() {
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
    let left = &mut s.tasks.left;
    s.tasks.tabs.retain(|id, fid| {
        let shown_after = !runs.owns(*fid) && seen.contains(&Some(*id));
        if shown_after {
            left.insert(*id);
        }
        b.tab(*id).is_some() && !shown_after
    });
    let tabs = &s.tasks.tabs;
    s.tasks.left.retain(|id| b.tab(*id).is_some() && !tabs.contains_key(id));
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

/// The page that says how to install Claude Code, in a tab of the person's.
pub fn get_claude(s: &mut State) {
    s.open_tab(claude_code::INSTALL_URL);
}

/// Hands over to Claude Code's own sign-in, in Terminal, so the person sees who is asking.
/// Lointain takes no part in it and reads nothing of it.
pub fn sign_in(s: &mut State) {
    let program = agent_proc::find(s.tasks.starter.as_ref().and_then(|x| x.program.as_deref()));
    let Some(program) = program.filter(|_| s.tasks.starter.is_some()).or_else(|| s.tasks.starter.is_none().then(|| PathBuf::from("claude"))) else {
        s.notify(Outcome::NotInstalled.line(NAME));
        return;
    };
    let config = std::env::var("CLAUDE_CONFIG_DIR").ok();
    let script = claude_code::sign_in_script(&program, config.as_deref());
    let written = || -> std::io::Result<PathBuf> {
        let name = crate::ipc::run_secret().map(|b| b[..6].iter().map(|x| format!("{x:02x}")).collect::<String>()).unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("lointain-sign-in-{name}"));
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let path = dir.join("Claude Code sign-in.command");
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o700).open(&path)?;
        std::io::Write::write_all(&mut file, script.as_bytes())?;
        drop(file);
        unquarantine(&path);
        Ok(path)
    };
    if s.tasks.starter.as_ref().is_none_or(|x| !x.terminal) {
        // Tests, scenes and background runs: the script is made, Terminal is not opened.
        s.tasks.sign_in = written().ok();
        eprintln!("lointain: sign-in asked for; Terminal is not opened here");
        return;
    }
    // Not waited for on this thread: `open` can take a while to bring Terminal up.
    let opened = written().and_then(|path| std::process::Command::new("/usr/bin/open").args(["-a", "Terminal"]).arg(path).spawn()).map(|mut open| {
        std::thread::spawn(move || {
            if !open.wait().is_ok_and(|st| st.success()) {
                eprintln!("lointain: Terminal did not open for the sign-in");
            }
        })
    });
    if opened.is_err() {
        s.warn("Terminal did not open. Run “claude auth login” there yourself.");
    }
}

/// The bundle marks every file Lointain writes as downloaded (`LSFileQuarantineEnabled`), and
/// macOS would then refuse to run this one in Terminal. We wrote it: the mark is taken off.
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
    if folder(s, fid).and_then(|f| f.task.as_ref()).is_none_or(|t| t.sentence.is_none()) {
        return;
    }
    seen(s, fid);
    if let Some(c) = s.tasks.chats.get(&fid) {
        let (space, tab) = (c.space, c.tab);
        if s.b.active_space != space { s.switch_space(space); }
        s.select(tab);
        return;
    }
    s.open_answer_popup(fid, tx);
}

pub fn working(s: &State, id: TabId) -> bool {
    s.tasks.chats.iter().any(|(&fid, c)| s.b.tab(id).is_some_and(|t| t.space == c.space)
        && s.runs.log(fid).and_then(|l| l.last).is_some_and(|(_, tab, _)| tab == id))
}

pub fn follow(s: &mut State, fid: FolderId, tx: &mut Tx) {
    let Some(c) = s.tasks.chats.get(&fid) else { return };
    let words = c.draft.text.trim().to_owned();
    if words.is_empty() || !offered(s) || running(s, fid) || s.b.active_space != c.space { return; }
    if task::too_long(&words) { return refuse_long(s); }
    if running_tasks(s) >= MAX_RUNNING { return busy(s); }
    let Some(secret) = crate::ipc::run_secret() else { return };
    let Some(t) = folder(s, fid).and_then(|f| f.task.as_deref()) else { return };
    let turn = (t.words.clone(), answer_text(t));
    if s.b.restart_task(fid).is_none() { return; }
    s.b.task_mut(fid).unwrap().words = words.clone();
    let c = s.tasks.chats.get_mut(&fid).unwrap();
    c.turns.push(turn);
    c.draft = Default::default();
    start(s, fid, &secret, words, tx.clock());
    tx.animated();
}

/// The answer as it is copied: the whole of it, or the sentence when that is all.
pub fn answer_text(t: &Task) -> String {
    t.answer.clone().or_else(|| t.sentence.clone()).unwrap_or_default()
}
