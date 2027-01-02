//! What each agent's run says, the `folders ask` commands waiting for a click, and a clock that
//! redraws only when a time on screen reads differently.
//!
//! The words and the question's rules are in `lointain_core::agent_row`; the drawing is in
//! `agent_pill.rs`, and the mark on the run's folder in `view/agent_row.rs`. Everything here is
//! memory only.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
#[cfg(any(test, debug_assertions))]
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use lointain_core::agent_row::{self, AskRefused, Desk, Ending, Provider, Verb};
use lointain_core::agent_task::{Fix, Outcome};
use lointain_core::cli::IpcResponse;
use lointain_core::toast::{Toast, ToastAction, ToastSource};
use lointain_core::{Folder, FolderId, TabId, url};
use rune::Tx;

use crate::state::State;

/// The caller of a `folders ask`: where its answer goes, whether it is still there, and the address
/// of the page the agent was on when it asked (so an approval stays bound to that page even if the
/// agent navigates before the person clicks Yes).
struct Waiting {
    reply: mpsc::Sender<IpcResponse>,
    gone: Arc<AtomicBool>,
    page: Option<String>,
}

#[derive(Default)]
pub struct AgentRows {
    pub desk: Desk,
    /// The callers waiting, by question id.
    waiting: BTreeMap<u64, Waiting>,
    /// The runs whose clock the sidebar has on screen, as its elements report.
    seen: BTreeSet<FolderId>,
    /// Each clock in view as last drawn: the time and the line.
    drawn: BTreeMap<FolderId, (String, String)>,
    /// Zero-allocation fingerprint of each drawn folder's inputs, to skip formatting on unchanged frames.
    drawn_sig: BTreeMap<FolderId, u64>,
    /// The app's clock at the last frame: what the rows are drawn from.
    pub now_ms: u64,
    /// Questions already announced by a notice, or seen on their row.
    told: BTreeSet<u64>,
    /// Questions the person has had on screen. Put out of sight again, one gets its notice.
    sighted: BTreeSet<u64>,
    /// What the person has just answered on a run's row, and when: the row says so for a
    /// moment, so a press is seen to have landed.
    answered: BTreeMap<FolderId, (String, u64)>,
    /// The folder of each open question, to take its notice down when it ends.
    asked_in: BTreeMap<u64, FolderId>,
    /// The runs whose question buttons the sidebar has on screen, as they report.
    buttons: BTreeSet<FolderId>,
    /// The questions drawn with buttons that take a press.
    armed: BTreeSet<FolderId>,
    /// Folders whose question has just left the screen, and since which frame (none until the
    /// next one): a press aimed at an answer may still be on its way.
    vacated: BTreeMap<FolderId, Option<u64>>,
}

/// The app's clock in milliseconds.
pub fn ms(clock: f64) -> u64 {
    (clock * 1000.0).max(0.0) as u64
}

/// How long a run has gone, at `now`.
fn age(now_ms: u64, started_ms: i64) -> u64 {
    (now_ms as i64 - started_ms).max(0) as u64
}

/// How long a row says what was just answered, unless the agent says something first.
const ANSWERED_MS: u64 = 4_000;

// ---- What a row says ----------------------------------------------------------------------------

/// A run still going, as its row draws it.
pub struct Running {
    pub time: String,
    pub line: String,
    /// The line is the agent's words, not Lointain's.
    pub said: bool,
    /// The line says what was just answered: shown whole.
    pub answered: bool,
    pub question: Option<Ask>,
}

pub struct Ask {
    pub id: u64,
    pub line: String,
    pub yes: String,
    pub no: String,
    /// The buttons take a press: the question has been there long enough.
    pub armed: bool,
}

/// What the rows call the agent: never by its name when its mark is drawn.
pub fn name(f: &Folder) -> String {
    f.owner.as_ref().map(|o| agent_row::called(&agent_row::agent_text(&o.agent, lointain_core::model::MAX_AGENT_NAME)).to_string()).unwrap_or_default()
}

/// A tab's host, `""` for a page with none.
fn host(s: &State, id: TabId) -> Option<String> {
    s.b.tab(id).map(|t| url::host(&t.url).unwrap_or_default())
}

#[cfg(any(test, debug_assertions))]
thread_local! {
    static POLL_FORMATS: Cell<u64> = const { Cell::new(0) };
}

/// How many times `poll` formatted a running folder's clock and status line on this thread (for perf_gate).
pub fn poll_formats() -> u64 {
    #[cfg(any(test, debug_assertions))]
    {
        POLL_FORMATS.with(Cell::get)
    }
    #[cfg(not(any(test, debug_assertions)))]
    {
        0
    }
}

#[inline]
fn count_poll_format() {
    #[cfg(any(test, debug_assertions))]
    POLL_FORMATS.with(|c| c.set(c.get() + 1));
}

/// Only the run's own tabs speak for it: `(count, last loading tab, newest tab)`.
fn own_tabs_summary(s: &State, f: &Folder) -> (usize, Option<TabId>, Option<TabId>) {
    let (mut own_len, mut loading_tab, mut newest_tab) = (0usize, None, None);
    for t in s.runs.tabs_of(f.id) {
        if f.tabs.contains(&t) {
            own_len += 1;
            newest_tab = Some(t);
            if s.b.tab(t).is_some_and(|x| x.loading) {
                loading_tab = Some(t);
            }
        }
    }
    (own_len, loading_tab, newest_tab)
}

fn running_line(s: &State, f: &Folder, log: &lointain_core::agent_run::RunLog, agent: &str, now: u64) -> (String, bool, bool) {
    let pressed = s.agent_rows.answered.get(&f.id).filter(|(_, at)| now < at + ANSWERED_MS);
    let (line, said) = match (pressed, &log.said) {
        (Some((label, _)), _) => (format!("Answered: “{label}”"), false),
        (None, Some(words)) => (agent_row::quoted(agent, "", words), true),
        (None, None) => {
            let (own_len, loading_tab, newest_tab) = own_tabs_summary(s, f);
            let loading = loading_tab.and_then(|t| host(s, t));
            let last = log.last.and_then(|(verb, tab, at)| Some((verb, host(s, tab)?, now.saturating_sub(at))));
            let newest = newest_tab.and_then(|t| host(s, t));
            // A task from the bar that has opened nothing yet is not idle: say what it is at.
            match f.task.is_some() && own_len == 0 && loading.is_none() {
                true if !crate::agent_task::started(s, f.id) => ("Starting…".into(), false),
                true => (format!("{agent} is thinking"), false),
                false => (agent_row::observed(agent, loading.as_deref(), last.as_ref().map(|(v, h, a)| (*v, h.as_str(), *a)), own_len, newest.as_deref()), false),
            }
        }
    };
    (line, said, pressed.is_some())
}

/// Fingerprint of everything `running(s, f)` reads. Changes whenever the formatted elapsed time or
/// status line could change (at most once per second at rest).
pub(crate) fn running_fingerprint(s: &State, f: &Folder) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    if !f.agent_running() {
        return None;
    }
    let log = s.runs.log(f.id)?;
    let now = s.agent_rows.now_ms;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (age(now, log.started_ms) / 1000).hash(&mut h);
    f.owner.as_ref().map(|o| o.agent.as_str()).hash(&mut h);
    if let Some(q) = s.agent_rows.desk.on(f.id) {
        1u8.hash(&mut h);
        q.id.hash(&mut h);
        q.text.hash(&mut h);
        q.yes.hash(&mut h);
        q.no.hash(&mut h);
        q.armed(now).hash(&mut h);
    } else {
        0u8.hash(&mut h);
    }
    if let Some((label, _)) = s.agent_rows.answered.get(&f.id).filter(|(_, at)| now < at + ANSWERED_MS) {
        1u8.hash(&mut h);
        label.hash(&mut h);
    } else if let Some(words) = &log.said {
        2u8.hash(&mut h);
        words.hash(&mut h);
    } else {
        3u8.hash(&mut h);
        let (own_len, loading_tab, newest_tab) = own_tabs_summary(s, f);
        own_len.hash(&mut h);
        loading_tab.and_then(|t| s.b.tab(t).map(|x| x.url.as_str())).hash(&mut h);
        newest_tab.and_then(|t| s.b.tab(t).map(|x| x.url.as_str())).hash(&mut h);
        if let Some((verb, tab, at)) = log.last {
            (now.saturating_sub(at) < agent_row::ACTIVITY_MS).hash(&mut h);
            std::mem::discriminant(&verb).hash(&mut h);
            s.b.tab(tab).map(|x| x.url.as_str()).hash(&mut h);
        }
        if f.task.is_some() && own_len == 0 && loading_tab.is_none() {
            crate::agent_task::started(s, f.id).hash(&mut h);
        }
    }
    Some(h.finish())
}

pub fn running(s: &State, f: &Folder) -> Option<Running> {
    if !f.agent_running() {
        return None;
    }
    let log = s.runs.log(f.id)?;
    let agent = name(f);
    let now = s.agent_rows.now_ms;
    let (line, said, answered) = running_line(s, f, log, &agent, now);
    let question = s.agent_rows.desk.on(f.id).map(|q| Ask { id: q.id, line: agent_row::quoted(&agent, " asks", &q.text), yes: q.yes.clone(), no: q.no.clone(), armed: q.armed(now) });
    Some(Running { time: agent_row::elapsed(age(now, log.started_ms)), line, said, answered, question })
}

/// Whether the buttons of the run over `fid` take a press at `clock`. They can appear right where a
/// question's answers were, so after one that was on screen they wait as an answer does; with no
/// question before them they are ready at once.
pub fn buttons_ready(s: &State, fid: FolderId, clock: f64) -> bool {
    match s.agent_rows.vacated.get(&fid) {
        None => true,
        Some(since) => since.is_some_and(|at| ms(clock) >= at + agent_row::ANSWER_GUARD_MS),
    }
}

// ---- A task's buttons ----------------------------------------------------------------------------

/// What can be pressed on the pill of a run, or in its folder's menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Stop,
    Read,
    /// The row already shows the whole answer: all that is left to do with it is copy it.
    Copy,
    SignIn,
    Install,
    Again,
    /// See and change what the connected ChatGPT plan lets Lointain use.
    Usage,
    /// Go on with this agent instead, for this task.
    Use(Provider),
}

impl Act {
    /// The end of its element's key.
    pub fn name(self) -> &'static str {
        match self {
            Act::Stop => "stop",
            Act::Read => "read",
            Act::Copy => "copy",
            Act::SignIn => "signin",
            Act::Install => "install",
            Act::Again => "again",
            Act::Usage => "usage",
            Act::Use(_) => "use",
        }
    }

    pub const ALL: [Act; 9] = [Act::Stop, Act::Read, Act::Copy, Act::SignIn, Act::Install, Act::Again, Act::Usage, Act::Use(Provider::Claude), Act::Use(Provider::Codex)];

    pub fn words(self) -> &'static str {
        match self {
            Act::Stop => "Stop",
            Act::Read => "Read answer",
            Act::Copy => "Copy answer",
            Act::SignIn => "Sign in",
            Act::Install => "How to install it",
            Act::Again => "Run again",
            Act::Usage => "Manage usage",
            Act::Use(Provider::Claude) => "Go on with Claude Code",
            Act::Use(Provider::Codex) => "Go on with Codex",
        }
    }
}

/// Why the task on `f` has no answer; `None` when it has one, or `f` has no task. A task that left
/// neither a sentence nor a reason was stopped.
pub fn unanswered(f: &Folder) -> Option<Outcome> {
    let t = f.task.as_deref()?;
    t.outcome.or_else(|| t.sentence.is_none().then_some(Outcome::Stopped))
}

/// What mends a task that could not run, first the one that does.
pub fn fixes(s: &State, f: &Folder) -> Vec<Act> {
    let outcome = unanswered(f);
    let fix = outcome.and_then(Outcome::fix).map(|fix| match fix {
        Fix::SignIn => Act::SignIn,
        Fix::Install => Act::Install,
    });
    // A connected plan has a limit for Lointain alone, which the person can raise there.
    let usage = (outcome == Some(Outcome::PlanLimit) && crate::agent_task::ran(f).is_some_and(|a| crate::chatgpt::pays_for(s, a))).then_some(Act::Usage);
    let other = outcome.filter(|_| s.config().agents.ask).and_then(|o| crate::agent_task::stand_in(s, f, o)).map(Act::Use);
    fix.into_iter().chain(usage).chain(other).chain(s.config().agents.ask.then_some(Act::Again).filter(|_| outcome.is_some())).collect()
}

/// The agent that ran the task on `fid`.
fn agent_of(s: &State, fid: FolderId) -> Provider {
    s.b.folder_space(fid).and_then(|sp| s.b.space(sp)?.folder(fid)).and_then(crate::agent_task::ran).unwrap_or_else(|| crate::agent_task::agent(s))
}

/// The person pressed `act` on folder `fid`.
pub fn press(s: &mut State, fid: FolderId, act: Act, tx: &mut Tx) {
    if !buttons_ready(s, fid, crate::agent_pill::now(s, tx)) {
        return;
    }
    match act {
        Act::Stop if is_task(s, fid) => crate::agent_task::stop(s, fid),
        Act::Stop => crate::agent_pill::stop_outside(s, fid),
        Act::Read => return crate::agent_task::open_answer(s, fid, tx),
        Act::Copy => {
            crate::agent_task::seen(s, fid);
            s.copy_answer(fid, tx);
        }
        Act::SignIn => crate::agent_task::sign_in(s, agent_of(s, fid)),
        Act::Usage => crate::chatgpt::open_usage(s),
        Act::Install => crate::agent_task::read_how(s, agent_of(s, fid)),
        Act::Again | Act::Use(_) => {
            let now = crate::agent_pill::now(s, tx);
            let runs = if let Act::Use(other) = act { crate::agent_task::run_instead(s, fid, other, now) } else { crate::agent_task::run_again(s, fid, now) };
            if runs {
                vacate(s, fid);
            }
        }
    }
    tx.animated();
}

/// Buttons on `fid` are about to be replaced by others: the new ones take no press for a moment,
/// so one meant for the old ones does nothing.
pub fn vacate(s: &mut State, fid: FolderId) {
    s.agent_rows.vacated.insert(fid, None);
}

/// For scenes: as if the wait of buttons that have just changed were over.
pub(crate) fn settle_buttons(s: &mut State) {
    s.agent_rows.vacated.clear();
}

// ---- The run's steps ----------------------------------------------------------------------------

/// A run's page command on `tab`: what its row says it is doing while it has said nothing.
pub fn note(s: &mut State, fid: FolderId, tab: TabId, verb: Verb, clock: f64) {
    if let Some(log) = s.runs.log_mut(fid) {
        log.did(verb, tab, ms(clock));
    }
}

/// `folders say`: the agent's own words for its row, or none to take them back.
pub fn say(s: &mut State, fid: FolderId, words: &str) -> Option<String> {
    let words = agent_row::agent_text(&s.runs.scrub(words), agent_row::MAX_STEP);
    let said = (!words.is_empty()).then_some(words);
    s.agent_rows.answered.remove(&fid);
    if let Some(log) = s.runs.log_mut(fid) {
        log.say(said.clone());
    }
    said
}

/// `folders ask`: puts the question on the run's row and keeps `reply` until it ends.
#[allow(clippy::too_many_arguments)]
pub fn ask(s: &mut State, fid: FolderId, question: &str, yes: Option<&str>, no: Option<&str>, wait_secs: u64, clock: f64, reply: mpsc::Sender<IpcResponse>, gone: Arc<AtomicBool>) {
    // A caller that just went must not stand in the way of the next one.
    settle(s);
    // A task from the bar waits for as long as the person needs: they may be away.
    let wait_secs = if is_task(s, fid) { agent_row::MAX_WAIT_SECS } else { wait_secs };
    let question = s.runs.scrub(question);
    let (yes, no) = (yes.map(|w| s.runs.scrub(w)), no.map(|w| s.runs.scrub(w)));
    let page = s
        .runs
        .log(fid)
        .and_then(|l| l.last)
        .and_then(|(_, tab, _)| s.b.tab(tab))
        .filter(|t| url::host(&t.url).is_some())
        .map(|t| t.url.clone());
    match s.agent_rows.desk.ask(fid, &question, yes.as_deref(), no.as_deref(), ms(clock), wait_secs.saturating_mul(1000)) {
        Ok(id) => {
            s.agent_rows.now_ms = s.agent_rows.now_ms.max(ms(clock));
            s.agent_rows.waiting.insert(id, Waiting { reply, gone, page });
            s.agent_rows.asked_in.insert(id, fid);
        }
        Err(AskRefused::AlreadyOpen) => {
            let _ = reply.send(IpcResponse::err("this run already has a question open: wait for its answer"));
        }
        Err(AskRefused::TooLong) => {
            let _ = reply.send(IpcResponse::err(format!(
                "say it shorter: a question is at most {} characters and a button's label {}",
                agent_row::MAX_QUESTION,
                agent_row::MAX_ANSWER
            )));
        }
        Err(AskRefused::Empty) => {
            let _ = reply.send(IpcResponse::err("a question needs words"));
        }
    }
}

/// What the agent says there is to decide on, under the question it has just asked.
pub fn explain(s: &mut State, fid: FolderId, details: &str) {
    let details = s.runs.scrub(details);
    if let Some(id) = s.agent_rows.desk.on(fid).filter(|q| !q.ours && q.details.is_none()).map(|q| q.id) {
        s.agent_rows.desk.explain(fid, id, &details);
    }
}

/// Whether the run over `fid` is a task from the bar, which its pill speaks for.
pub fn is_task(s: &State, fid: FolderId) -> bool {
    s.b.folder_space(fid).and_then(|sp| s.b.space(sp)).and_then(|sp| sp.folder(fid)).is_some_and(|f| f.task.is_some())
}

/// Lointain's own question on the run over `fid`, about a press it holds; its answer goes to
/// `reply`. False while the agent has a question of its own open.
pub fn hold(s: &mut State, fid: FolderId, question: &str, clock: f64, reply: mpsc::Sender<IpcResponse>, gone: Arc<AtomicBool>) -> bool {
    hold_ours(s, fid, question, None, clock, reply, gone)
}

/// The same about data a run would send to another site: `sent` is exactly what would go.
pub fn hold_send(s: &mut State, fid: FolderId, question: &str, sent: &str, clock: f64, reply: mpsc::Sender<IpcResponse>, gone: Arc<AtomicBool>) -> bool {
    hold_ours(s, fid, question, Some(sent), clock, reply, gone)
}

fn hold_ours(s: &mut State, fid: FolderId, question: &str, sent: Option<&str>, clock: f64, reply: mpsc::Sender<IpcResponse>, gone: Arc<AtomicBool>) -> bool {
    settle(s);
    let yes = if sent.is_some() { "Yes, send it" } else { "Yes, press it" };
    let Some(id) = s.agent_rows.desk.hold(fid, question, yes, "Not now", sent.is_some(), ms(clock)) else { return false };
    if let Some(d) = sent {
        s.agent_rows.desk.explain(fid, id, d);
    }
    s.agent_rows.now_ms = s.agent_rows.now_ms.max(ms(clock));
    s.agent_rows.waiting.insert(id, Waiting { reply, gone, page: None });
    s.agent_rows.asked_in.insert(id, fid);
    true
}

// ---- Endings ------------------------------------------------------------------------------------

/// The person pressed an answer of question `id` on folder `fid`.
pub fn answer(s: &mut State, fid: FolderId, id: u64, yes: bool, clock: f64) -> bool {
    settle(s);
    let label = s.agent_rows.desk.on(fid).map(|q| if yes { q.yes.clone() } else { q.no.clone() });
    // A yes to a question that asks to pay, send or delete covers the press it is about.
    let covers = s.agent_rows.desk.on(fid).filter(|q| yes && !q.ours).and_then(|q| lointain_core::agent_risk::asked_for(&q.text, &q.yes));
    let told = s.agent_rows.desk.on(fid).map(|q| lointain_core::agent_risk::amounts(&format!("{} {}", q.text, q.details.as_deref().unwrap_or_default()))).unwrap_or_default();
    let asked_on = s.agent_rows.waiting.get(&id).and_then(|w| w.page.clone());
    let Some(ending) = s.agent_rows.desk.answer(fid, id, yes, ms(clock)) else { return false };
    s.agent_rows.now_ms = ms(clock);
    crate::agent_task::grant(s, fid, covers, told, asked_on, ms(clock));
    if let Some(label) = &label {
        s.agent_rows.answered.insert(fid, (label.clone(), ms(clock)));
    }
    tell(s, id, ending, label);
    true
}

/// The person typed an answer to question `id` of their own. A press Lointain holds is not made:
/// only its yes makes it, and what they typed is told to the agent.
pub fn answer_words(s: &mut State, fid: FolderId, id: u64, words: &str, clock: f64) -> bool {
    settle(s);
    if lointain_core::agent_task::too_long(words) {
        crate::agent_task::refuse_long(s);
        return false;
    }
    let words = lointain_core::agent_task::clean_task(words);
    if words.is_empty() {
        return false;
    }
    let Some(ending) = s.agent_rows.desk.say(fid, id, ms(clock)) else { return false };
    s.agent_rows.now_ms = ms(clock);
    s.agent_rows.answered.insert(fid, (agent_row::agent_text(&words, agent_row::MAX_STEP), ms(clock)));
    // Words are no yes, and end an older one, as the No button does.
    crate::agent_task::grant(s, fid, None, vec![], None, ms(clock));
    tell(s, id, ending, Some(words));
    true
}

/// Sends the one reply question `id`'s caller gets.
fn tell(s: &mut State, id: u64, ending: Ending, label: Option<String>) {
    s.agent_rows.told.remove(&id);
    s.agent_rows.sighted.remove(&id);
    if let Some(fid) = s.agent_rows.asked_in.remove(&id) {
        s.toast.clear_source(ToastSource::Question(fid.0));
        if can_answer_see(s, fid) {
            s.agent_rows.vacated.insert(fid, None);
        }
    }
    let Some(w) = s.agent_rows.waiting.remove(&id) else { return };
    let resp = match ending {
        Ending::Answered(yes) => IpcResponse::ok(serde_json::json!({ "answer": if yes { "yes" } else { "no" }, "label": label })),
        Ending::Said => IpcResponse::ok(serde_json::json!({ "answer": "words", "label": label })),
        Ending::RunOver => IpcResponse::err("the run ended before anyone answered"),
        Ending::TimedOut => IpcResponse::err("nobody answered in time"),
        Ending::Quit => IpcResponse::err("Lointain quit before anyone answered"),
        Ending::CallerGone => return,
    };
    let _ = w.reply.send(resp);
}

/// Ends every question that can no longer be answered. Called after anything that can end a run,
/// and every frame.
pub fn settle(s: &mut State) -> bool {
    if s.agent_rows.desk.is_empty() {
        return false;
    }
    let dead: BTreeSet<FolderId> = s
        .agent_rows
        .desk
        .folders()
        .filter(|&fid| {
            let live = s.b.folder_space(fid).and_then(|sp| s.b.space(sp)).is_some_and(|sp| !sp.private && sp.folder(fid).is_some_and(|f| f.agent_running()));
            !(live && s.runs.owns(fid))
        })
        .collect();
    let (waiting, now) = (&s.agent_rows.waiting, s.agent_rows.now_ms);
    let ended = s.agent_rows.desk.sweep(now, |f| !dead.contains(&f), |id| waiting.get(&id).is_none_or(|w| w.gone.load(Ordering::Acquire)));
    let any = !ended.is_empty();
    for (id, why) in ended {
        tell(s, id, why, None);
    }
    any
}

/// Lointain is quitting: every waiting command hears so (and reads end of file if it does not).
pub fn quit(s: &mut State) {
    for (id, why) in s.agent_rows.desk.quit() {
        tell(s, id, why, None);
    }
}

// ---- The clock ----------------------------------------------------------------------------------

/// A run's clock came on screen or left it.
pub fn clock_in_view(s: &mut State, fid: FolderId, on: bool) {
    if on {
        s.agent_rows.seen.insert(fid);
    } else {
        s.agent_rows.seen.remove(&fid);
    }
}

/// A question's buttons came on screen or left it.
pub fn buttons_in_view(s: &mut State, fid: FolderId, on: bool) {
    if on {
        s.agent_rows.buttons.insert(fid);
    } else {
        s.agent_rows.buttons.remove(&fid);
    }
}

/// The person can see the answers to the question on `fid`.
fn can_answer_see(s: &State, fid: FolderId) -> bool {
    crate::agent_pill::question_in_sight(s, fid) && s.agent_rows.buttons.contains(&fid)
}

/// Starts each question's wait when its buttons are on screen, and says whether any came to life.
fn watch_buttons(s: &mut State, now: u64, wake: &mut Option<u64>) -> bool {
    if s.agent_rows.desk.is_empty() && s.agent_rows.armed.is_empty() {
        return false;
    }
    let open: Vec<FolderId> = s.agent_rows.desk.folders().collect();
    let mut armed = BTreeSet::new();
    for fid in open {
        let on_screen = can_answer_see(s, fid);
        s.agent_rows.desk.see(fid, on_screen, now);
        let Some(q) = s.agent_rows.desk.on(fid) else { continue };
        if q.armed(now) {
            armed.insert(fid);
        } else if let Some(at) = q.seen_ms {
            let ms = at + agent_row::ANSWER_GUARD_MS - now;
            *wake = Some(wake.map_or(ms, |w| w.min(ms)));
        }
    }
    let changed = armed != s.agent_rows.armed;
    s.agent_rows.armed = armed;
    changed
}

/// Counts the wait of the buttons that took a question's place, and says whether any is over.
fn watch_vacated(s: &mut State, now: u64, wake: &mut Option<u64>) -> bool {
    if s.agent_rows.vacated.is_empty() {
        return false;
    }
    let before = s.agent_rows.vacated.len();
    s.agent_rows.vacated.retain(|_, since| {
        let over = *since.get_or_insert(now) + agent_row::ANSWER_GUARD_MS;
        if now < over {
            *wake = Some(wake.map_or(over - now, |w| w.min(over - now)));
        }
        now < over
    });
    s.agent_rows.vacated.len() != before
}

/// The person is where the run over `fid` is said: in its Space, whose pill has it.
pub fn row_reachable(s: &State, fid: FolderId) -> bool {
    s.b.current().folder(fid).is_some()
}

/// Every frame. With no run live it does nothing. It asks for a redraw only when a line or a
/// time in view reads differently, and for a wake only when one will.
pub fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    if s.runs.is_empty() && s.agent_rows.desk.is_empty() && s.agent_rows.vacated.is_empty() {
        s.agent_rows.drawn.clear();
        s.agent_rows.drawn_sig.clear();
        s.agent_rows.seen.clear();
        s.agent_rows.buttons.clear();
        s.agent_rows.armed.clear();
        s.agent_rows.answered.clear();
        return false;
    }
    s.agent_rows.now_ms = ms(clock);
    let now = s.agent_rows.now_ms;
    let mut changed = settle(s);
    let mut wake: Option<u64> = s.agent_rows.desk.next_deadline_ms().map(|d| d.saturating_sub(now));
    let soonest = |wake: &mut Option<u64>, ms: u64| *wake = Some(wake.map_or(ms, |w| w.min(ms)));

    let mut active_count = 0usize;
    let mut updates: Vec<(FolderId, u64, (String, String))> = Vec::new();
    for f in &s.b.current().folders {
        if !f.agent_running() {
            continue;
        }
        let fid = f.id;
        let Some(log) = s.runs.log(fid) else { continue };
        active_count += 1;
        soonest(&mut wake, agent_row::elapsed_changes_in(age(now, log.started_ms)));
        if let Some((_, _, at)) = log.last
            && log.said.is_none()
            && now < at + agent_row::ACTIVITY_MS
        {
            soonest(&mut wake, at + agent_row::ACTIVITY_MS - now);
        }
        if let Some((_, at)) = s.agent_rows.answered.get(&fid)
            && now < at + ANSWERED_MS
        {
            soonest(&mut wake, at + ANSWERED_MS - now);
        }
        let sig = running_fingerprint(s, f).unwrap_or(0);
        if s.agent_rows.drawn_sig.get(&fid) == Some(&sig) {
            continue;
        }
        count_poll_format();
        let time = agent_row::elapsed(age(now, log.started_ms));
        let agent = name(f);
        let line = match s.agent_rows.desk.on(fid) {
            Some(q) => agent_row::quoted(&agent, " asks", &q.text),
            None => running_line(s, f, log, &agent, now).0,
        };
        match s.agent_rows.drawn.get(&fid) {
            Some(was) if was.0 == time && was.1 == line => {
                updates.push((fid, sig, (time, line)));
            }
            Some(_) => {
                changed = true;
                updates.push((fid, sig, (time, line)));
            }
            None => {
                // A clock newly in view was drawn with what it says now.
                updates.push((fid, sig, (time, line)));
            }
        }
    }
    for (fid, sig, shown) in updates {
        s.agent_rows.drawn_sig.insert(fid, sig);
        s.agent_rows.drawn.insert(fid, shown);
    }
    if s.agent_rows.drawn.len() != active_count {
        s.agent_rows.drawn.retain(|fid, _| s.b.current().folder(*fid).is_some_and(|f| f.agent_running() && s.runs.log(*fid).is_some()));
        s.agent_rows.drawn_sig.retain(|fid, _| s.agent_rows.drawn.contains_key(fid));
    }
    changed |= watch_buttons(s, now, &mut wake);
    changed |= watch_vacated(s, now, &mut wake);
    changed |= announce(s, now, &mut wake);
    if let Some(ms) = wake {
        tx.wake_after(Duration::from_millis(ms.max(16)));
    }
    changed
}

/// A question in another Space gets one quiet notice. In this one, its pill has it.
fn announce(s: &mut State, now: u64, wake: &mut Option<u64>) -> bool {
    if s.agent_rows.desk.is_empty() {
        return false;
    }
    const SETTLE_MS: u64 = 300;
    let mut said = false;
    let open: Vec<FolderId> = s.agent_rows.desk.folders().collect();
    for fid in open {
        let Some((id, asked)) = s.agent_rows.desk.on(fid).map(|q| (q.id, q.asked_ms)) else { continue };
        if can_answer_see(s, fid) {
            // Seen: its notice has done its work.
            said |= s.toast.clear_source(ToastSource::Question(fid.0));
            s.agent_rows.told.insert(id);
            s.agent_rows.sighted.insert(id);
            continue;
        }
        // Seen, and then the person left the Space: the run still waits.
        if !row_reachable(s, fid) && s.agent_rows.sighted.remove(&id) {
            s.agent_rows.told.remove(&id);
        }
        if s.agent_rows.told.contains(&id) {
            continue;
        }
        if row_reachable(s, fid) {
            continue;
        }
        // One notice at a time: the next question has its turn when this one's is gone.
        if s.visible_toast().is_some_and(|t| matches!(t.source, ToastSource::Question(_))) {
            continue;
        }
        if now < asked + SETTLE_MS {
            *wake = Some(wake.map_or(asked + SETTLE_MS - now, |w| w.min(asked + SETTLE_MS - now)));
            continue;
        }
        let Some(sp) = s.b.folder_space(fid).and_then(|sp| s.b.space(sp)) else { continue };
        let Some(f) = sp.folder(fid) else { continue };
        let mut note = format!("{} has a question in “{}”", name(f), f.name);
        if sp.id != s.b.active_space {
            note.push_str(&format!(" ({})", sp.name));
        }
        s.agent_rows.told.insert(id);
        // It stays until the question is seen, answered or gone: the run is waiting.
        let mut toast = Toast::persistent_info(note).with_action(ToastAction::ShowQuestion(fid.0)).with_source(ToastSource::Question(fid.0)).with_private(s.b.in_private());
        toast.remaining_ms = None; // an action would otherwise put it on a timer
        s.push_toast(toast);
        said = true;
    }
    said
}

/// The notice's "Show": the question, wherever it is, with the keys on its card.
pub fn show(s: &mut State, fid: FolderId, tx: &mut Tx) {
    if s.agent_rows.desk.on(fid).is_some() {
        crate::agent_pill::show_question(s, fid, tx);
    }
}

/// Whether a run in space `sp` waits on a question: its dot says so, quietly.
pub fn space_asks(s: &State, sp: lointain_core::SpaceId) -> bool {
    !s.agent_rows.desk.is_empty() && s.agent_rows.desk.folders().any(|f| s.b.folder_space(f) == Some(sp))
}
