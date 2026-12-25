//! Agent runs on the sidebar's side: what each run's row says, the `folders ask` commands waiting
//! for a click, and a clock that redraws only when a time on screen reads differently.
//!
//! The words and the question's rules are in `lointain_core::agent_row`; the drawing is in
//! `view/agent_row.rs`. Everything here is memory only.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use lointain_core::agent_row::{self, AskRefused, Desk, Ending, Verb};
use lointain_core::agent_task::{Fix, Outcome};
use lointain_core::cli::IpcResponse;
use lointain_core::toast::{Toast, ToastAction, ToastSource};
use lointain_core::{Folder, FolderId, TabId, url};
use rune::Tx;

use crate::state::State;

/// The caller of a `folders ask`: where its answer goes, and whether it is still there.
struct Waiting {
    reply: mpsc::Sender<IpcResponse>,
    gone: Arc<AtomicBool>,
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

/// The row of a live run over `f`; `None` for a folder with no run going.
pub fn running(s: &State, f: &Folder) -> Option<Running> {
    if !f.agent_running() {
        return None;
    }
    let log = s.runs.log(f.id)?;
    let agent = name(f);
    let now = s.agent_rows.now_ms;
    // Only the run's own tabs speak for it: a tab the person dragged in is theirs.
    let own: Vec<TabId> = s.runs.tabs_of(f.id).filter(|t| f.tabs.contains(t)).collect();
    let pressed = s.agent_rows.answered.get(&f.id).filter(|(_, at)| now < at + ANSWERED_MS);
    let (line, said) = match (pressed, &log.said) {
        (Some((label, _)), _) => (format!("Answered: “{label}”"), false),
        (None, Some(words)) => (agent_row::quoted(&agent, "", words), true),
        (None, None) => {
            let loading = own.iter().rev().find(|&&t| s.b.tab(t).is_some_and(|x| x.loading)).and_then(|&t| host(s, t));
            let last = log.last.and_then(|(verb, tab, at)| Some((verb, host(s, tab)?, now.saturating_sub(at))));
            let newest = own.last().and_then(|&t| host(s, t));
            // A task from the bar that has opened nothing yet is not idle: say what it is at.
            match f.task.is_some() && own.is_empty() && loading.is_none() {
                true if !crate::agent_task::started(s, f.id) => ("Starting…".into(), false),
                true => (format!("{agent} is thinking"), false),
                false => (agent_row::observed(&agent, loading.as_deref(), last.as_ref().map(|(v, h, a)| (*v, h.as_str(), *a)), own.len(), newest.as_deref()), false),
            }
        }
    };
    let question = s.agent_rows.desk.on(f.id).map(|q| Ask { id: q.id, line: agent_row::quoted(&agent, " asks", &q.text), yes: q.yes.clone(), no: q.no.clone(), armed: q.armed(now) });
    Some(Running { time: agent_row::elapsed(age(now, log.started_ms)), line, said, answered: pressed.is_some(), question })
}

/// The line of a handed-back folder, and whether it is the agent's sentence.
pub fn handed_back(f: &Folder) -> Option<(String, bool)> {
    let o = f.owner.as_ref().filter(|o| o.done)?;
    Some(match &o.result {
        Some(words) => (agent_row::quoted(&name(f), "", words), true),
        None => (agent_row::handed_back(&name(f), f.tabs.len()), false),
    })
}

/// Whether Keep and Let go on folder `fid`'s row take a press at `clock`. They can appear right
/// where a question's answers were, so after one that was on screen they wait as an answer does;
/// with no question before them they are ready at once.
pub fn buttons_ready(s: &State, fid: FolderId, clock: f64) -> bool {
    match s.agent_rows.vacated.get(&fid) {
        None => true,
        Some(since) => since.is_some_and(|at| ms(clock) >= at + agent_row::ANSWER_GUARD_MS),
    }
}

/// The same for the row's drawing, on the last frame's clock.
pub fn buttons_look_ready(s: &State, fid: FolderId) -> bool {
    !s.agent_rows.vacated.contains_key(&fid)
}

/// The keys ⌃D and ⌃W to show on folder `fid`'s buttons: only when they would act on it, which
/// is when the tab on screen is in it.
pub fn folder_keys(s: &State, fid: FolderId) -> Option<(String, String)> {
    (s.bar_folder() == Some(fid)).then(|| (s.keymap.hint("folder.keep"), s.keymap.hint("folder.let_go")))
}

// ---- A task's buttons ----------------------------------------------------------------------------

/// What can be pressed on the folder of a task from the bar, besides Keep and Let go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Stop,
    Read,
    /// The row already shows the whole answer: all that is left to do with it is copy it.
    Copy,
    SignIn,
    Install,
    Again,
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
        }
    }

    pub const ALL: [Act; 6] = [Act::Stop, Act::Read, Act::Copy, Act::SignIn, Act::Install, Act::Again];

    pub fn words(self) -> &'static str {
        match self {
            Act::Stop => "Stop",
            Act::Read => "Read answer",
            Act::Copy => "Copy answer",
            Act::SignIn => "Sign in",
            Act::Install => "How to install it",
            Act::Again => "Run again",
        }
    }
}

/// Why the task on `f` has no answer; `None` when it has one, or `f` has no task. A task that left
/// neither a sentence nor a reason was stopped.
pub fn unanswered(f: &Folder) -> Option<Outcome> {
    let t = f.task.as_deref()?;
    t.outcome.or_else(|| t.sentence.is_none().then_some(Outcome::Stopped))
}

/// Whether `f` says under its name how its run is going. A task from the bar is said by its pill
/// while it runs; once over, its folder says it while open.
pub fn told_under(f: &Folder) -> bool {
    f.task.is_none() || (!f.agent_running() && f.open)
}

/// What mends a task that could not run, first the one that does.
pub fn fixes(s: &State, f: &Folder) -> Vec<Act> {
    let outcome = unanswered(f);
    let fix = outcome.and_then(Outcome::fix).map(|fix| match fix {
        Fix::SignIn => Act::SignIn,
        Fix::Install => Act::Install,
    });
    fix.into_iter().chain(s.config.agents.ask.then_some(Act::Again).filter(|_| outcome.is_some())).collect()
}

/// The buttons `f` shows now, top to bottom.
pub fn actions(s: &State, f: &Folder) -> Vec<Act> {
    if !told_under(f) {
        return vec![];
    }
    let Some(t) = f.task.as_deref() else { return vec![] };
    let read = t.sentence.as_ref().map(|_| if t.has_more() { Act::Read } else { Act::Copy });
    match &f.owner {
        Some(_) => fixes(s, f).into_iter().chain(read).collect(),
        // Kept: the answer stays to read while the folder is open.
        None => read.into_iter().collect(),
    }
}

/// The person pressed `act` on folder `fid`.
pub fn press(s: &mut State, fid: FolderId, act: Act, tx: &mut Tx) {
    if !buttons_ready(s, fid, tx.clock()) {
        return;
    }
    match act {
        Act::Stop => crate::agent_task::stop(s, fid),
        Act::Read => return crate::agent_task::open_answer(s, fid, tx),
        Act::Copy => {
            crate::agent_task::seen(s, fid);
            s.copy_answer(fid, tx);
        }
        Act::SignIn => crate::agent_task::sign_in(s),
        Act::Install => crate::agent_task::get_claude(s),
        Act::Again => {
            if crate::agent_task::run_again(s, fid, tx.clock()) {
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
        s.pills.learn(fid, &log.pages);
    }
}

/// `folders say`: the agent's own words for its row, or none to take them back.
pub fn say(s: &mut State, fid: FolderId, words: &str) -> Option<String> {
    let words = agent_row::agent_text(&s.runs.scrub(words), agent_row::MAX_STEP);
    let said = (!words.is_empty()).then_some(words);
    s.agent_rows.answered.remove(&fid);
    if let Some(log) = s.runs.log_mut(fid) {
        log.say(said.clone());
        s.pills.learn(fid, &log.pages);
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
    match s.agent_rows.desk.ask(fid, &question, yes.as_deref(), no.as_deref(), ms(clock), wait_secs.saturating_mul(1000)) {
        Ok(id) => {
            s.agent_rows.now_ms = s.agent_rows.now_ms.max(ms(clock));
            s.agent_rows.waiting.insert(id, Waiting { reply, gone });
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
    settle(s);
    let Some(id) = s.agent_rows.desk.hold(fid, question, "Yes, press it", "Not now", ms(clock)) else { return false };
    s.agent_rows.now_ms = s.agent_rows.now_ms.max(ms(clock));
    s.agent_rows.waiting.insert(id, Waiting { reply, gone });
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
    let Some(ending) = s.agent_rows.desk.answer(fid, id, yes, ms(clock)) else { return false };
    s.agent_rows.now_ms = ms(clock);
    crate::agent_task::grant(s, fid, covers, told, ms(clock));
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
    let shown = if is_task(s, fid) { crate::agent_pill::question_in_sight(s, fid) } else { row_reachable(s, fid) };
    shown && s.agent_rows.buttons.contains(&fid)
}

/// Starts each question's wait when its buttons are on screen, and says whether any came to life.
fn watch_buttons(s: &mut State, now: u64, wake: &mut Option<u64>) -> bool {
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

/// The sidebar is drawn somewhere: in the window, or slid in over the page.
fn sidebar_showing(s: &State) -> bool {
    (s.sidebar && !s.downloads_drawer.open) || s.peek.is_visible()
}

/// The person is where folder `fid`'s run is said: the sidebar shows its Space, so its row is at
/// most a scroll away, or, for a task from the bar, they are in its Space.
pub fn row_reachable(s: &State, fid: FolderId) -> bool {
    if is_task(s, fid) {
        // Its pill is there, whether the sidebar is or not.
        return s.b.current().folder(fid).is_some();
    }
    sidebar_showing(s) && s.b.current().folder(fid).is_some()
}

/// The person can see folder `fid`'s row now.
fn in_view(s: &State, fid: FolderId) -> bool {
    if is_task(s, fid) { return row_reachable(s, fid); }
    sidebar_showing(s) && s.b.current().folder(fid).is_some() && s.agent_rows.seen.contains(&fid)
}

/// Every frame. With no run live it does nothing. It asks for a redraw only when a line or a
/// time in view reads differently, and for a wake only when one will.
pub fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    if s.runs.is_empty() && s.agent_rows.desk.is_empty() && s.agent_rows.vacated.is_empty() {
        s.agent_rows.drawn.clear();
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

    let mut drawn = BTreeMap::new();
    let in_sight: Vec<FolderId> = s.b.current().folders.iter().map(|f| f.id).filter(|&f| in_view(s, f)).collect();
    for fid in in_sight {
        let Some(f) = s.b.current().folder(fid) else { continue };
        let Some(row) = running(s, f) else { continue };
        let Some(log) = s.runs.log(fid) else { continue };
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
        let shown = (row.time, row.question.map_or(row.line, |q| q.line));
        // A clock newly in view was drawn with what it says now.
        changed |= s.agent_rows.drawn.get(&fid).is_some_and(|was| *was != shown);
        drawn.insert(fid, shown);
    }
    s.agent_rows.drawn = drawn;
    changed |= watch_buttons(s, now, &mut wake);
    changed |= watch_vacated(s, now, &mut wake);
    changed |= announce(s, now, &mut wake);
    if let Some(ms) = wake {
        tx.wake_after(Duration::from_millis(ms.max(16)));
    }
    changed
}

/// A question the person cannot see (the sidebar hidden, the row scrolled away, another Space)
/// gets one quiet notice. Its first moment is left for the row to report itself on screen.
fn announce(s: &mut State, now: u64, wake: &mut Option<u64>) -> bool {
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
        // Seen, and then the sidebar went away or the person left the Space: the run still waits.
        if !row_reachable(s, fid) && s.agent_rows.sighted.remove(&id) {
            s.agent_rows.told.remove(&id);
        }
        if s.agent_rows.told.contains(&id) {
            continue;
        }
        // A task's question is its pill's in its Space.
        if is_task(s, fid) && row_reachable(s, fid) {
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

/// The notice's "Show": the question's row, wherever it is, with the sidebar's keys on it.
pub fn show(s: &mut State, fid: FolderId, tx: &mut Tx) {
    let Some(space) = s.b.folder_space(fid) else { return };
    if s.agent_rows.desk.on(fid).is_none() {
        return;
    }
    if space != s.b.active_space {
        s.switch_space(space);
    }
    if is_task(s, fid) {
        crate::agent_pill::open(s, tx);
        return;
    }
    if s.sidebar_keys.is_on() {
        crate::sidebar_keys::leave(s, tx);
    }
    crate::sidebar_keys::toggle(s, tx);
}

/// Whether a run in space `sp` waits on a question: its dot says so, quietly.
pub fn space_asks(s: &State, sp: lointain_core::SpaceId) -> bool {
    !s.agent_rows.desk.is_empty() && s.agent_rows.desk.folders().any(|f| s.b.folder_space(f) == Some(sp))
}
