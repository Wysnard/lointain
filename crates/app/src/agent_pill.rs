//! An agent at work, as one pill over the page's foot: a task from the bar, or a run from outside
//! Lointain (`folders new --agent`). Everything a person says to an agent or reads from it is here;
//! its folder only wears its mark. With several runs in a Space the pill is about the one that
//! needs the person most (`choose_front`), and the others wait behind it.
//!
//! It shows in three places, from one state a Space (`Pills`): a small window over the page that
//! never takes the keys (`overlay_view`), a line at the sidebar's foot or in the top strip once
//! minimized (`line`, `strip`), and, opened by ⌥↵ or a click, a card in the command bar's own
//! window (`BarMode::Agent`), where typing, Escape and focus are the bar's. When it grows and when
//! it hides is `lointain_core::agent_pill`; what its run says is `agent_rows.rs`; starting,
//! adding to and ending a run is `agent_task.rs`.

use std::collections::{BTreeMap, VecDeque};

use lointain_core::agent_pill::{Phase, Pill, Shape};
use lointain_core::agent_row::{ANSWER_GUARD_MS, Verb};
use lointain_core::agent_run::Visit;
use lointain_core::agent_task::Outcome;
use lointain_core::claude_code::NAME;
use lointain_core::keys::AgentKey;
use lointain_core::{Folder, FolderId, SpaceId, TabId, url};
use lointain_engine::seam::Host;
use lointain_ui::bar as ui_bar;
use lointain_ui::button::{Button, IconButton};
use lointain_ui::notice;
use rune::{Cx, El, Key, KeyEvent, ScrollSpec, TextEdit, Transition, Tx, col, el, icon, row, spacer, text, text_input};

use crate::agent_rows::{self, Act, Running};
use crate::agent_task;
use crate::icons;
use crate::look::Look;
use crate::state::{BarMode, State};

/// The corners of the pill and of the window it is in.
pub const RADIUS: f32 = 14.0;
const PILL_H: f32 = 42.0;
/// Between it and a notice over it.
pub const GAP: f32 = 10.0;
/// The head of the card and of the grown pill.
const HEAD_H: f32 = 40.0;
/// The widest the pill, and the grown card, get.
const PILL_W: f32 = 660.0;
const GROWN_W: f32 = 600.0;
const CARD_W: f32 = 640.0;
/// The tabs the card lists, which ⌘1 to ⌘9 go to.
const MAX_ROWS: usize = 9;
const ROW_H: f32 = 38.0;
pub const LINE_H: f32 = 38.0;

/// How the pill grows into the card and back.
const GROW_SPRING: f32 = 0.24;
pub const GROW: rune::Spring = rune::Spring::new(GROW_SPRING, 0.0);
/// How long its window stays as large as what it shrinks from, in seconds: until `GROW` is over.
const GROW_SECS: f64 = 0.30;

impl Growing {
    /// How large the box is at `clock` on its way to `to`, as Rune draws `GROW`.
    fn size(&self, to: [f32; 2], clock: f64) -> [f32; 2] {
        let t = (clock - (self.until - GROW_SECS)).max(0.0) as f32 * std::f32::consts::TAU / GROW_SPRING;
        let left = (1.0 + t) * (-t).exp();
        [0, 1].map(|i| to[i] + (self.start[i] - to[i]) * left)
    }
}

/// What stands for the agent over the page: the pill, the grown pill, or the card with the keys.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Face {
    Over(Shape),
    Card,
}

/// A face whose place another takes, and its own size.
type Before = (FolderId, Face, [f32; 2]);

/// A change of face on its way.
#[derive(Clone, Copy)]
struct Growing {
    was: Before,
    /// The size it set off from: less than `was` has, when that one was still growing.
    start: [f32; 2],
    /// The size it has reached.
    at: [f32; 2],
    until: f64,
}

/// One Space's agent.
struct Kept {
    fid: FolderId,
    /// A run from outside: a new task does not take its place for good.
    outside: bool,
    pill: Pill,
    /// The pages the run used, kept once it is over.
    pages: Vec<Visit>,
    /// Since when its ending has been in front of the person: closed before that, it was not read.
    over_ms: Option<u64>,
    /// The person has had its ending open on the card.
    read: bool,
}

impl Kept {
    fn new(fid: FolderId) -> Self {
        Kept { fid, outside: false, pill: Pill::default(), pages: vec![], over_ms: None, read: false }
    }
}

#[derive(Default)]
pub struct Pills {
    by_space: BTreeMap<SpaceId, Kept>,
    /// The runs from outside that the pill of their Space is not about now.
    behind: Vec<Kept>,
    /// What was being typed on a task's card when it closed: for that task, and for no other.
    drafts: BTreeMap<FolderId, String>,
    /// What waits in each Space for its agent to be free.
    pub next: BTreeMap<SpaceId, VecDeque<String>>,
    pub window: Option<rune::WindowHandle>,
    pub excluded: bool,
    pub attached: bool,
    pub overlay_rect: Option<[f64; 4]>,
    /// The size it was last laid out at.
    measured: Option<[f32; 2]>,
    /// Whose ⌥↵ is, as the engine was last told.
    pub key: AgentKey,
    /// The Space the open card is about, and what it was at when its rows were last chosen from.
    card: Option<(SpaceId, Phase)>,
    /// The question what is on the card's field is typed for.
    answers: Option<u64>,
    /// The question the card was opened on: what is typed there is for it from the first letter.
    opened_on: Option<u64>,
    /// What was last drawn over the page: a change of size is measured again.
    drawn: Option<(FolderId, Shape)>,
    /// The run whose pill has risen over the page: back from its card, it is simply there.
    risen: Option<FolderId>,
    /// The face last laid out, for which task, and its size: the next one grows or shrinks from it.
    face: Option<Before>,
    /// The face it is growing or shrinking from, and until when: its window stays large enough
    /// for both, and what is cut away is still drawn.
    from: Option<Growing>,
}

impl Pills {
    /// Space `space`'s agent is the run over `fid` from now on.
    pub fn begin(&mut self, space: SpaceId, fid: FolderId) {
        self.behind.retain(|k| k.fid != fid);
        if let Some(was) = self.by_space.insert(space, Kept::new(fid)).filter(|k| k.fid != fid && k.outside) {
            // `poll` drops it when there is nothing left to say of it.
            self.behind.push(was);
        }
    }

    /// Makes Space `space`'s pill about `fid`, whose state it keeps.
    fn bring_forward(&mut self, space: SpaceId, fid: FolderId) {
        if self.of(space) == Some(fid) {
            return;
        }
        let kept = match self.behind.iter().position(|k| k.fid == fid) {
            Some(i) => self.behind.remove(i),
            None => Kept::new(fid),
        };
        self.behind.extend(self.by_space.insert(space, kept));
    }

    fn knows(&self, fid: FolderId) -> bool {
        self.kept(fid).is_some()
    }

    fn kept(&self, fid: FolderId) -> Option<&Kept> {
        self.by_space.values().chain(&self.behind).find(|k| k.fid == fid)
    }

    /// The task Space `space`'s pill is about.
    pub fn of(&self, space: SpaceId) -> Option<FolderId> {
        self.by_space.get(&space).map(|k| k.fid)
    }

    fn of_folder(&mut self, fid: FolderId) -> Option<&mut Kept> {
        self.by_space.values_mut().chain(&mut self.behind).find(|k| k.fid == fid)
    }

    /// Keeps the pages a run has used, which its log loses as it ends.
    pub fn learn(&mut self, fid: FolderId, pages: &[Visit]) {
        if let Some(k) = self.of_folder(fid) {
            k.pages = pages.to_vec();
        }
    }
}

// ---- What it is at ------------------------------------------------------------------------------

fn folder(s: &State, fid: FolderId) -> Option<&Folder> {
    s.b.space(s.b.folder_space(fid)?)?.folder(fid)
}

/// What the run over `fid` is at; `None` once there is nothing to show: its folder is gone or the
/// person's own, or the person stopped it.
fn phase(s: &State, fid: FolderId) -> Option<Phase> {
    let f = folder(s, fid)?;
    if f.task.is_none() && f.owner.is_none() {
        return None;
    }
    if f.agent_running() {
        return Some(s.agent_rows.desk.on(fid).map_or(Phase::Works, |q| Phase::Asks(q.id)));
    }
    match agent_rows::unanswered(f) {
        None => Some(Phase::Answered),
        Some(Outcome::Stopped) => None,
        Some(_) => Some(Phase::Failed),
    }
}

/// The run over `f` is one from outside Lointain, which takes no words from the person: its
/// questions have two answers, and nothing is added to it or asked after it.
fn from_outside(f: &Folder) -> bool {
    f.task.is_none()
}

/// Takes in the runs from outside that have begun, and says whether any had.
fn take_in(s: &mut State) -> bool {
    let new: Vec<(SpaceId, FolderId)> = s.b.spaces.iter().filter(|sp| !sp.private).flat_map(|sp| sp.folders.iter().map(move |f| (sp.id, f))).filter(|(_, f)| from_outside(f) && f.agent_running() && !s.pills.knows(f.id)).map(|(sp, f)| (sp, f.id)).collect();
    for &(space, fid) in &new {
        meet(s, space, fid);
    }
    !new.is_empty()
}

/// The pill knows of the run over `fid` from now on, in front where there is none.
fn meet(s: &mut State, space: SpaceId, fid: FolderId) {
    let pages = s.runs.log(fid).map(|l| l.pages.clone()).unwrap_or_default();
    let kept = Kept { pages, outside: true, ..Kept::new(fid) };
    match s.pills.by_space.entry(space) {
        std::collections::btree_map::Entry::Vacant(e) => {
            e.insert(kept);
        }
        _ => s.pills.behind.push(kept),
    }
}

/// The person stops a run from outside: its token reaches nothing from now on. They know that it is
/// over, so nothing says so but a notice; its pages stay in its folder.
pub fn stop_outside(s: &mut State, fid: FolderId) {
    let Some(name) = folder(s, fid).filter(|f| f.agent_running()).map(|f| f.name.clone()) else { return };
    s.end_run(fid);
    if let Some(k) = s.pills.of_folder(fid) {
        k.pill.put_away(Phase::Answered);
    }
    s.notify(format!("Stopped. Its tabs are in “{name}”"));
}

/// A run from outside has ended: its pill says so even when it was too quick to have had one.
pub fn ended(s: &mut State, fid: FolderId) {
    let Some(space) = s.b.folder_space(fid) else { return };
    if folder(s, fid).is_some_and(from_outside) && !s.pills.knows(fid) && s.b.space(space).is_some_and(|sp| !sp.private) {
        meet(s, space, fid);
    }
}

/// How much what a pill says needs the person: an open question, then an ending they have not put
/// away, then anything else in sight.
fn need(s: &State, k: &Kept) -> u8 {
    match phase(s, k.fid).map(|p| (p, k.pill.shape(p))) {
        None | Some((_, Shape::Hidden)) => 0,
        Some((Phase::Asks(_), Shape::Grown)) => 3,
        Some((p, Shape::Grown)) if p.over() => 2,
        Some(_) => 1,
    }
}

/// Puts the run that needs the person most in front in each Space. The one there stays while no
/// other needs them more, and always while its card is open.
fn choose_front(s: &mut State) -> bool {
    if s.pills.behind.is_empty() {
        return false;
    }
    let mut changed = false;
    for space in s.b.spaces.iter().map(|sp| sp.id).collect::<Vec<_>>() {
        if card_open(s) && s.pills.card.is_some_and(|(sp, _)| sp == space) {
            continue;
        }
        let front = s.pills.by_space.get(&space).map_or(0, |k| need(s, k));
        let best = s.pills.behind.iter().filter(|k| s.b.folder_space(k.fid) == Some(space)).map(|k| (need(s, k), k.fid)).fold(None, |best: Option<(u8, FolderId)>, k| if best.is_none_or(|b| k.0 > b.0) { Some(k) } else { best });
        if let Some((_, fid)) = best.filter(|(need, _)| *need > front) {
            s.pills.bring_forward(space, fid);
            changed = true;
        }
    }
    changed
}

/// The agent of the Space on screen, what it is at, and the shape it has.
fn here(s: &State) -> Option<(FolderId, Phase, Shape)> {
    if s.b.in_private() || s.welcome.open {
        return None;
    }
    let k = s.pills.by_space.get(&s.b.active_space)?;
    let phase = phase(s, k.fid)?;
    let shape = k.pill.shape(phase);
    (shape != Shape::Hidden).then_some((k.fid, phase, shape))
}

/// It is on its line in the sidebar.
pub fn minimized(s: &State) -> bool {
    here(s).is_some_and(|(.., shape)| shape == Shape::Line)
}

/// The pill in one line, for the live checks.
pub fn describe(s: &State) -> String {
    match here(s) {
        None => "none".into(),
        Some((fid, phase, shape)) => {
            let asks = s.agent_rows.desk.on(fid).map(|q| q.text.clone()).unwrap_or_default();
            format!("shape={shape:?} phase={phase:?} window={:?} shown={} asks={asks:?}", s.pills.overlay_rect.map(|r| r.map(f64::round)), s.pills.attached)
        }
    }
}

/// The open card is on screen.
pub fn card_open(s: &State) -> bool {
    s.bar.open && s.bar.mode == BarMode::Agent
}

/// What is over the page now, besides the open card, which stands in for it.
fn over_the_page(s: &State) -> Option<(FolderId, Phase, Shape)> {
    here(s).filter(|(.., shape)| shape.over_the_page() && !card_open(s))
}

/// The run's question, on the pill or on the card, can be read now.
pub fn question_in_sight(s: &State, fid: FolderId) -> bool {
    here(s).is_some_and(|(f, phase, shape)| f == fid && matches!(phase, Phase::Asks(_)) && (shape == Shape::Grown || card_open(s)))
}

/// What comes next in `space` waits: for a task that could not run, until the person has seen
/// that, and for an ending they have open, whose card would become another task's in their hands.
pub fn holds_next(s: &State, space: SpaceId) -> bool {
    if card_open(s) && s.pills.card.is_some_and(|(sp, _)| sp == space) {
        return true;
    }
    s.pills.by_space.get(&space).is_some_and(|k| phase(s, k.fid) == Some(Phase::Failed) && k.pill.shape(Phase::Failed) != Shape::Hidden)
}

/// The task of `space`'s pill, when it ended with an answer the person has neither opened nor
/// closed.
pub fn unread(s: &State, space: SpaceId) -> Option<FolderId> {
    let k = s.pills.by_space.get(&space).filter(|k| !k.read)?;
    (phase(s, k.fid) == Some(Phase::Answered) && k.pill.shape(Phase::Answered) != Shape::Hidden).then_some(k.fid)
}

/// The room a notice leaves under it for the pill, or for the card. It is that of the box as it is
/// laid out now, on `GROW` like the box, so the notice rides its upper edge up and down.
pub fn clearance(s: &State) -> f32 {
    let Some((fid, face)) = on_screen(s) else { return 0.0 };
    let tall = match (takes_over(s, fid, face), s.pills.face) {
        (Some(was), _) => start_of(s, was)[1],
        (None, Some((f, is, size))) if (f, is) == (fid, face) => size[1],
        _ => s.pills.measured.map_or(PILL_H, |m| m[1]),
    };
    over(s, tall)
}

/// [`clearance`] at `clock`, for the notice's own window, which has no spring: it is moved on every
/// frame of the box's. Two frames ahead of a box that grows, since it is drawn in another window.
pub fn clearance_at(s: &State, clock: f64) -> f32 {
    let Some((g, (.., to))) = s.pills.from.zip(s.pills.face).filter(|_| on_screen(s).is_some_and(|(fid, face)| takes_over(s, fid, face).is_none())) else {
        return clearance(s);
    };
    let ahead = if to[1] > g.start[1] { 2.0 / 60.0 } else { 0.0 };
    over(s, g.size(to, clock + ahead)[1])
}

/// The box between two faces: something beside it has to follow.
pub fn growing(s: &State) -> bool {
    s.pills.from.is_some()
}

fn on_screen(s: &State) -> Option<(FolderId, Face)> {
    if card_open(s) {
        return here(s).map(|(fid, ..)| (fid, Face::Card));
    }
    over_the_page(s).map(|(fid, _, shape)| (fid, Face::Over(shape)))
}

/// Over a box `tall`. In a window the box fills, a notice is at its top edge rather than behind it.
fn over(s: &State, tall: f32) -> f32 {
    (tall + GAP).min(s.slot.map_or(f32::MAX, |r| r[3] - 2.0 * crate::toast::BOTTOM_INSET - crate::toast::PILL_MIN_H)).max(0.0)
}

// ---- What the person does with it ---------------------------------------------------------------

/// ⌥↵ outside the bar: opens the card, or puts it away.
pub fn toggle(s: &mut State, tx: &mut Tx) {
    if card_open(s) {
        put_away(s, tx);
    } else {
        open(s, tx);
    }
}

pub fn open(s: &mut State, tx: &mut Tx) {
    if here(s).is_none() {
        return;
    }
    if let Some(k) = s.pills.by_space.get_mut(&s.b.active_space) {
        k.pill.expand();
    }
    s.open_bar(BarMode::Agent, tx);
    let draft = s.pills.of(s.b.active_space).and_then(|fid| s.pills.drafts.remove(&fid)).unwrap_or_default();
    s.bar.query = TextEdit::new(&draft);
    s.bar.query.set_selection(draft.len(), draft.len());
    s.bar.last_len = draft.len();
    // Nothing is selected: a Return that was meant for the page answers nothing. Nor does a draft
    // from before: it is still what they were adding.
    s.bar.sel = usize::MAX;
    s.pills.answers = None;
    s.pills.card = here(s).map(|(_, p, _)| (s.b.active_space, p));
    s.pills.opened_on = here(s).and_then(|(_, p, _)| if let Phase::Asks(id) = p { Some(id) } else { None });
}

/// The ending has been in front of the person long enough to be closed on purpose.
fn read(s: &State, space: SpaceId) -> bool {
    let now = s.agent_rows.now_ms;
    s.pills.by_space.get(&space).is_some_and(|k| k.over_ms.is_some_and(|at| now >= at + ANSWER_GUARD_MS))
}

/// The card is closing, or another mode of the bar takes its place: what was typed is kept. An
/// ending goes back to its pill: only [`dismiss`] closes it.
pub fn closing(s: &mut State) {
    // By the Space it was opened in: the person may be in another by now.
    let Some((space, _)) = s.pills.card.take_if(|_| s.bar.open && s.bar.mode == BarMode::Agent) else { return };
    let draft = s.bar.query.text.clone();
    let Some(fid) = s.pills.of(space) else { return };
    if phase(s, fid).is_some_and(Phase::over)
        && read(s, space)
        && let Some(k) = s.pills.of_folder(fid)
    {
        k.read = true;
    }
    if !draft.trim().is_empty() {
        s.pills.drafts.insert(fid, draft);
    }
}

/// Escape on the card: back to the page from a task that goes on, and done with one that is over,
/// once it could be read.
/// Words still on the field are not thrown away with it: it goes back to its pill.
fn dismiss(s: &mut State, tx: &mut Tx) {
    if s.bar.query.text.trim().is_empty() && here(s).is_some_and(|(_, p, _)| p.over()) {
        put_away_now(s);
    }
    s.close_bar(tx);
}

/// Off the page: into the sidebar while it works or asks, closed once it is over.
pub fn put_away(s: &mut State, tx: &mut Tx) {
    put_away_now(s);
    if card_open(s) {
        s.close_bar(tx);
    }
    tx.animated();
}

/// Shrinks a finished answer back to a one-line pill over the page without closing it.
pub fn collapse(s: &mut State, tx: &mut Tx) {
    if let Some((_, phase, _)) = here(s).filter(|(_, p, _)| *p == Phase::Answered)
        && let Some(k) = s.pills.by_space.get_mut(&s.b.active_space)
    {
        k.pill.collapse(phase);
        if card_open(s) {
            s.close_bar(tx);
        }
        tx.animated();
    }
}

/// Expands a collapsed finished answer pill back out over the page.
pub fn expand(s: &mut State, tx: &mut Tx) {
    if let Some(k) = s.pills.by_space.get_mut(&s.b.active_space) {
        k.pill.expand();
        tx.animated();
    }
}

/// For scenes: a finished answer collapsed back to a pill.
pub(crate) fn scene_collapsed(s: &mut State) {
    if let Some(k) = s.pills.by_space.get_mut(&s.b.active_space) {
        k.pill.collapse(Phase::Answered);
    }
}

/// For scenes: the runs a frame would have taken in.
pub(crate) fn scene_met(s: &mut State) {
    take_in(s);
    choose_front(s);
}

/// For scenes: the card's window is open, as ⌥↵ leaves it.
pub(crate) fn scene_card(s: &mut State) {
    s.pills.card = here(s).map(|(_, p, _)| (s.b.active_space, p));
}

/// For scenes: the answer was read, and closed.
pub(crate) fn scene_closed(s: &mut State) {
    s.agent_rows.now_ms = s.agent_rows.now_ms.max(ANSWER_GUARD_MS);
    if let Some(k) = s.pills.by_space.get_mut(&s.b.active_space) {
        k.over_ms = Some(0);
    }
    put_away_now(s);
}

pub(crate) fn put_away_now(s: &mut State) {
    // An ending that came up under a press meant for something else stays.
    if let Some((_, phase, _)) = here(s).filter(|(_, p, _)| !p.over() || read(s, s.b.active_space))
        && let Some(k) = s.pills.by_space.get_mut(&s.b.active_space)
    {
        k.pill.put_away(phase);
        if phase.over() {
            let fid = k.fid;
            clear_away(s, fid);
        }
    }
}

/// The person is done with the task over `fid`: its folder goes to the shelf, with Undo. The tab
/// they are looking at stays, as one of theirs, and so does a folder they have kept.
fn clear_away(s: &mut State, fid: FolderId) {
    let Some(f) = folder(s, fid).filter(|f| f.owner.is_some()) else { return };
    let sp = s.b.current();
    let on_screen: Vec<TabId> = sp.active.into_iter().flat_map(|a| [Some(a), sp.split_of(a).and_then(|x| x.partner(a))]).flatten().filter(|t| f.tabs.contains(t)).collect();
    let (space, end) = (sp.id, sp.tabs.len());
    for t in on_screen.into_iter().rev() {
        let _ = s.b.place_tab(t, space, false, end);
    }
    s.let_go_folder(fid);
}

/// Goes to the question of the run over `fid`, wherever it is, with the keys on its card.
pub fn show_question(s: &mut State, fid: FolderId, tx: &mut Tx) {
    let Some(space) = s.b.folder_space(fid) else { return };
    if space != s.b.active_space {
        s.switch_space(space);
    }
    s.pills.bring_forward(space, fid);
    open(s, tx);
}

/// Shows the finished task over `fid` on the card, wherever it is. False where its Space's agent
/// is on something else.
pub fn show(s: &mut State, fid: FolderId, tx: &mut Tx) -> bool {
    let Some(space) = s.b.folder_space(fid) else { return false };
    if s.pills.of(space) != Some(fid) {
        if folder(s, fid).is_none_or(|f| f.owner.is_none() || (!from_outside(f) && agent_task::busy_in(s, space).is_some())) {
            return false;
        }
        s.pills.bring_forward(space, fid);
    }
    if space != s.b.active_space {
        s.switch_space(space);
    }
    if phase(s, fid).is_some_and(Phase::over)
        && let Some(k) = s.pills.of_folder(fid)
    {
        k.pill = Pill::default();
        k.over_ms = Some(0);
    }
    open(s, tx);
    card_open(s)
}

/// What a row of the card does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardRow {
    /// The question's first answer, or its second.
    Answer(u64, bool),
    Tab(TabId),
}

/// The card's rows, top to bottom. ⌘1 is the first tab: an answer has no number, so a key pressed
/// to go somewhere never answers a question that has just come up.
pub fn rows(s: &State) -> Vec<CardRow> {
    let Some((fid, phase, _)) = here(s) else { return vec![] };
    let pages: Vec<TabId> = pages(s, fid).iter().map(|v| v.tab).collect();
    match phase {
        Phase::Asks(id) => {
            let last = s.runs.log(fid).and_then(|l| l.last).map(|(_, tab, _)| tab).filter(|t| s.b.tab(*t).is_some());
            [CardRow::Answer(id, true), CardRow::Answer(id, false)].into_iter().chain(last.map(CardRow::Tab)).collect()
        }
        Phase::Works | Phase::Answered => pages.into_iter().map(CardRow::Tab).collect(),
        Phase::Failed => vec![],
    }
}

/// The pages the run used that are still there, the last ones when there are many.
fn pages(s: &State, fid: FolderId) -> Vec<&Visit> {
    let kept = s.pills.kept(fid).map(|k| k.pages.as_slice()).unwrap_or_default();
    let all: Vec<&Visit> = kept.iter().filter(|v| s.b.tab(v.tab).is_some()).collect();
    all[all.len().saturating_sub(MAX_ROWS)..].to_vec()
}

fn run_row(s: &mut State, r: CardRow, tx: &mut Tx) {
    match r {
        CardRow::Answer(id, yes) => {
            let Some((fid, ..)) = here(s) else { return };
            if agent_rows::answer(s, fid, id, yes, tx.clock()) {
                s.close_bar(tx);
            }
        }
        CardRow::Tab(id) => {
            s.close_bar(tx);
            s.select(id);
        }
    }
    tx.animated();
}

/// The number that goes to row `i`.
fn number(list: &[CardRow], i: usize) -> Option<usize> {
    matches!(list[i], CardRow::Tab(_)).then(|| list[..=i].iter().filter(|r| matches!(r, CardRow::Tab(_))).count())
}

/// Settles what the words on the card's field are for, as they are typed. A question's answer is
/// one begun with the question in front of the person: words begun before it came up go on being
/// an addition.
fn typed_for(s: &mut State) {
    let began = s.bar.last_len == 0;
    s.bar.last_len = s.bar.query.text.len();
    let Some((fid, Phase::Asks(id), _)) = here(s) else {
        s.pills.answers = None;
        return;
    };
    let could_read = s.pills.opened_on == Some(id) || s.agent_rows.desk.on(fid).is_some_and(|q| q.armed(s.agent_rows.now_ms));
    if began {
        s.pills.answers = could_read.then_some(id);
    }
}

/// The words typed on the card: they join the task while it works, answer its question when they
/// were typed for it, or ask it something more once it is over.
fn send(s: &mut State, tx: &mut Tx) {
    let words = s.bar.query.text.trim().to_string();
    let Some((fid, phase, _)) = here(s) else { return };
    if words.is_empty() || folder(s, fid).is_none_or(from_outside) {
        return;
    }
    let sent = match phase {
        Phase::Works => agent_task::add(s, fid, &words),
        // Too soon to have read it: the words stay where they are, and Return works in a moment.
        Phase::Asks(id) if s.pills.answers == Some(id) => agent_rows::answer_words(s, fid, id, &words, tx.clock()),
        // Typed before the question came up.
        Phase::Asks(_) => agent_task::add(s, fid, &words) && {
            s.notify("Added. Your agent still waits for your answer");
            true
        },
        Phase::Answered | Phase::Failed => agent_task::follow(s, fid, &words, tx.clock()),
    };
    if sent {
        let stays = phase == Phase::Works || (matches!(phase, Phase::Asks(_)) && here(s).map(|h| h.1) == Some(phase));
        s.bar.query = TextEdit::new("");
        // The keys stay in the field: one more thing to add is typed right after.
        s.bar.query.focused = true;
        s.bar.last_len = 0;
        if !stays {
            s.close_bar(tx);
        }
    }
    tx.animated();
}

fn press(s: &mut State, fid: FolderId, act: Act, tx: &mut Tx) {
    if card_open(s) && act != Act::Copy {
        s.close_bar(tx);
    }
    agent_rows::press(s, fid, act, tx);
}

// ---- The frame loop -----------------------------------------------------------------------------

/// Every frame. With no agent in any Space it does nothing.
pub fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    if s.pills.by_space.is_empty() && s.pills.key == AgentKey::Page && s.runs.is_empty() {
        return false;
    }
    let mut changed = take_in(s);
    let now = s.agent_rows.now_ms.max(agent_rows::ms(clock));
    // A pill never outlives its folder, nor follows it to another Space.
    let gone: Vec<SpaceId> = s.pills.by_space.iter().filter(|(sp, k)| s.b.folder_space(k.fid) != Some(**sp) || phase(s, k.fid).is_none()).map(|(sp, _)| *sp).collect();
    for sp in gone {
        s.pills.by_space.remove(&sp);
        changed = true;
    }
    let behind = std::mem::take(&mut s.pills.behind);
    s.pills.behind = behind.into_iter().filter(|k| phase(s, k.fid).is_some_and(|p| k.pill.shape(p) != Shape::Hidden)).collect();
    changed |= choose_front(s);
    s.pills.drafts.retain(|fid, _| s.b.folder_space(*fid).is_some());
    if card_open(s) && here(s).is_none() {
        s.close_bar(tx);
        changed = true;
    }
    // An ending counts as in front of the person from when it is on screen.
    let over = here(s).filter(|(_, p, shape)| p.over() && (shape.over_the_page() || card_open(s))).map(|_| s.b.active_space);
    for (sp, k) in &mut s.pills.by_space {
        k.over_ms = (over == Some(*sp)).then(|| k.over_ms.unwrap_or(now));
    }
    if over.is_some() {
        s.agent_rows.now_ms = now;
    }
    // What the card's rows are changed under the person's hand: nothing stays chosen.
    if let Some((space, was)) = s.pills.card
        && let Some(is) = here(s).map(|h| h.1).filter(|is| *is != was)
    {
        s.pills.card = Some((space, is));
        s.pills.answers = None;
        s.bar.sel = usize::MAX;
        changed = true;
    }
    changed |= agent_task::start_next(s, clock);
    if let Some((g, (.., to))) = s.pills.from.as_mut().zip(s.pills.face) {
        // The next face starts from there.
        g.at = g.size(to, clock);
    }
    if s.pills.from.is_some_and(|g| clock >= g.until) {
        s.pills.from = None;
        changed = true;
    }
    // Off the page (in the sidebar, or another Space), there is nothing to grow from.
    if s.pills.face.is_some() && !card_open(s) && over_the_page(s).is_none() {
        s.pills.face = None;
    }
    let drawn = over_the_page(s).map(|(f, _, shape)| (f, shape));
    if s.pills.drawn != drawn {
        s.pills.drawn = drawn;
        s.pills.measured = None;
        changed = true;
    }
    sync_key(s);
    changed
}

/// Tells the engine whose ⌥↵ is, when that changed.
fn sync_key(s: &mut State) {
    let key = match here(s) {
        None => AgentKey::Page,
        Some((_, Phase::Works, _)) => AgentKey::PageFirst,
        // Until it can have been seen, the key is still for the page.
        Some((fid, Phase::Asks(_), Shape::Grown)) if s.agent_rows.desk.on(fid).is_none_or(|q| !q.armed(s.agent_rows.now_ms)) => AgentKey::PageFirst,
        Some(_) => AgentKey::Ours,
    };
    if key != s.pills.key {
        s.pills.key = key;
        s.engine.host(Host::PageKeys(s.keymap.page_table_for(key)));
    }
}

/// Where the pill's window goes, in the browser window's own points.
pub fn overlay_rect(s: &State, card: [f32; 4]) -> Option<[f64; 4]> {
    let (fid, _, shape) = over_the_page(s)?;
    let [x, y, w, h] = card;
    let max = width(shape, w);
    // Until it is laid out once, room enough for it to find its own size.
    let [pw, ph] = s.pills.measured.unwrap_or([max, if shape == Shape::Pill { PILL_H } else { 220.0 }]);
    let (pw, ph) = (pw.min(max), ph.min((h - 24.0).max(PILL_H)));
    // Shrinking, it is still as large as the card it was.
    let [bw, bh] = before(s, fid, Face::Over(shape)).map(|b| b.2).unwrap_or_default();
    let (pw, ph) = (pw.max(bw), ph.max(bh));
    Some([x + (w - pw) / 2.0, y + h - crate::toast::BOTTOM_INSET - ph, pw, ph].map(f64::from))
}

fn width(shape: Shape, card_w: f32) -> f32 {
    let cap = if shape == Shape::Pill { PILL_W } else { GROWN_W };
    (card_w - 2.0 * crate::toast::SIDE_MARGIN).clamp(200.0, cap)
}

// ---- Words --------------------------------------------------------------------------------------

/// What the run is doing, beside its mark: the agent's own words quoted, or Lointain's line
/// without the name the mark stands for.
fn step(s: &State, fid: FolderId, run: &Running) -> String {
    if run.said && let Some(said) = s.runs.log(fid).and_then(|l| l.said.as_ref()) {
        return format!("“{}”", capital(said));
    }
    let line = run.line.strip_prefix("Your agent is ").or_else(|| run.line.strip_prefix("Your agent ")).unwrap_or(&run.line);
    capital(line)
}

/// `words` as a sentence starts.
fn capital(words: &str) -> String {
    let mut c = words.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// What the run did on a page: its words about it, or what it is doing there.
fn did(s: &State, fid: FolderId, v: &Visit, phase: Phase) -> String {
    let now = phase == Phase::Works && s.runs.log(fid).and_then(|l| l.last).is_some_and(|(_, tab, _)| tab == v.tab);
    let what = match &v.said {
        Some(words) => format!("“{words}”"),
        None => match (v.verb, now) {
            (Verb::Open, true) => "Opening it",
            (Verb::Read | Verb::Scroll | Verb::Wait, true) => "Reading it",
            (Verb::Click | Verb::Type, true) => "Using it",
            (Verb::Click | Verb::Type, false) => "Used it",
            _ => "Read it",
        }
        .to_string(),
    };
    let yours = folder(s, fid).is_some_and(|f| !f.tabs.contains(&v.tab));
    if yours { format!("Your tab · {what}") } else { what }
}

/// The question as it is put: the agent's words quoted, Lointain's own plain.
fn asked(s: &State, fid: FolderId) -> Option<(String, String)> {
    let q = s.agent_rows.desk.on(fid)?;
    let known = || {
        let log = s.runs.log(fid)?;
        let page = s.b.tab(log.last?.1)?.label();
        let said = log.said.as_ref().map(|w| format!(" Your agent last said “{w}”.")).unwrap_or_default();
        Some(format!("The page is “{page}”.{said} Nothing is pressed until you say so."))
    };
    Some(match (q.ours, &q.details) {
        (true, price) => {
            let price = price.as_ref().map(|p| format!("The page says {p}. ")).unwrap_or_default();
            (q.text.clone(), price + &known().unwrap_or_else(|| "Nothing is pressed until you say so.".into()))
        }
        (false, Some(d)) => (format!("“{}”", q.text), format!("“{d}”")),
        (false, None) => (format!("“{}”", q.text), "Your answer goes to your agent only.".into()),
    })
}

// ---- Drawing ------------------------------------------------------------------------------------

fn mark(l: &Look, f: &Folder, size: f32) -> El {
    icons::agent_el(l, f.owner.as_ref().map_or(NAME, |o| o.agent.as_str()), size)
}

/// What the run over `f` ended with, in a line, and whether it is the agent's own words.
fn ending(f: &Folder) -> (String, bool) {
    match &f.task {
        Some(t) => (t.sentence.clone().unwrap_or_default(), true),
        None => match f.owner.as_ref().and_then(|o| o.result.clone()) {
            Some(words) => (words, true),
            None => (lointain_core::agent_row::handed_back(f.tabs.len()), false),
        },
    }
}

fn palette(l: &Look) -> notice::Colors {
    notice::colors(l.dark, l.wash, 0.0)
}

fn minimize(l: &Look, over: bool) -> El {
    // Its folder goes with it, and the button says so before it is pressed.
    let (glyph, name) = if over { (&icons::CLOSE, "Close and let its folder go") } else { (&icons::MINUS, "Minimize") };
    IconButton::new(l, glyph, name).press(put_away).key("agent-put-away").help(name)
}

/// How many other agents are at work in this Space, and a press to see the next one. Only while
/// the one shown works: whatever needs the person is in front, and has the others after it.
fn others(s: &State, l: &Look, phase: Phase) -> Option<El> {
    let space = s.b.active_space;
    let n = s.pills.behind.iter().filter(|k| s.b.folder_space(k.fid) == Some(space) && need(s, k) > 0).count();
    (n > 0 && phase == Phase::Works).then(|| Button::new(l, format!("{n} more")).small().quiet().press(next_agent).key("agent-more").help("Show your next agent"))
}

/// Shows the next agent at work in this Space, in turn.
fn next_agent(s: &mut State, tx: &mut Tx) {
    let space = s.b.active_space;
    let next = s.pills.behind.iter().find(|k| s.b.folder_space(k.fid) == Some(space) && need(s, k) > 0).map(|k| k.fid);
    if let Some(fid) = next {
        // It stands where the last one did: on its line, or over the page.
        let was = s.pills.by_space.get(&space).map(|k| k.pill);
        s.pills.bring_forward(space, fid);
        if let Some((k, was)) = s.pills.by_space.get_mut(&space).zip(was) {
            k.pill = was;
        }
        if card_open(s) {
            s.pills.card = here(s).map(|(_, p, _)| (space, p));
            s.bar.sel = usize::MAX;
        }
        tx.animated();
    }
}

fn words(l: &Look, said: impl Into<String>, size: f32, weight: f32) -> El {
    text(said.into()).font(l.font(size, weight).lh((size * 1.42).round())).color(palette(l).ink).wrap().wrap_anywhere().w_full()
}

fn quiet(l: &Look, said: impl Into<String>, size: f32) -> El {
    words(l, said, size, 440.0).color(palette(l).muted)
}

/// What waits for this task to be over, and a cross to drop it.
fn next_line(s: &State, l: &Look, when: &str) -> Option<El> {
    let next = s.pills.next.get(&s.b.active_space).filter(|q| !q.is_empty())?;
    let more = if next.len() > 1 { format!(" and {} more", next.len() - 1) } else { String::new() };
    let line = text(format!("{when}: “{}”{more}", next[0])).key("agent-next").font(l.font(13.0, 440.0)).color(palette(l).muted).truncate().min_w(0.0).shrink_by(1.0);
    let drop = IconButton::new(l, &icons::CLOSE, "Do not do this next").small().press(|s: &mut State, tx: &mut Tx| {
        let space = s.b.active_space;
        if let Some(q) = s.pills.next.get_mut(&space) {
            q.pop_front();
        }
        tx.animated();
    }).key("agent-next-drop");
    Some(row().w_full().gap(4.0).center_y().child(line).child(drop))
}

/// The mark, what was asked, and how to put it away.
fn head(s: &State, l: &Look, fid: FolderId, phase: Phase, time: Option<String>) -> El {
    let Some(f) = folder(s, fid) else { return el() };
    let asked = f.task.as_ref().map_or_else(|| f.name.clone(), |t| t.words.clone());
    let mut r = row().w_full().pl(16.0).pr(10.0).pt(12.0).gap(12.0).center_y().child(mark(l, f, 18.0));
    r = r.child(text(asked).key("agent-asked").font(l.font(13.0, 450.0)).color(palette(l).muted).truncate().grow(1.0).min_w(0.0));
    if let Some(t) = time {
        r = r.child(text(t).font(l.font(12.0, 450.0).features("'tnum' 1")).color(palette(l).muted).shrink_by(0.0));
    }
    if let Some(more) = others(s, l, phase) {
        r = r.child(more);
    }
    if phase == Phase::Answered {
        r = r.child(IconButton::new(l, &icons::MINUS, "Collapse").press(collapse).key("agent-collapse"));
    }
    r.child(minimize(l, phase.over()))
}

/// The two answers and a look at the page the question is about.
fn answers(s: &State, l: &Look, fid: FolderId, max_w: f32) -> El {
    let Some(q) = s.agent_rows.desk.on(fid) else { return el() };
    let (id, armed) = (q.id, q.armed(s.agent_rows.now_ms));
    let one = |label: &str, yes: bool, key: &'static str| {
        // Alike: nothing says which one Lointain would press.
        Button::new(l, label).disabled(!armed).press(move |s: &mut State, tx: &mut Tx| {
            let clock = tx.clock();
            if agent_rows::answer(s, fid, id, yes, clock) {
                tx.animated();
            }
        }).key(key)
    };
    // Side by side they would leave the pill: one under the other.
    let letters = 9.0 * (q.yes.chars().count() + q.no.chars().count()) as f32 + 2.0 * 28.0 + 8.0;
    let long = letters > max_w - 64.0 || !(q.yes.is_ascii() && q.no.is_ascii());
    let both = if long { col().items_start() } else { row().center_y() };
    // Another question is another pair of answers: it comes into view as new, so its own wait starts.
    let mut r = both.key(format!("agent-answers-{}-{id}", fid.0)).w_full().gap(8.0).child(one(&q.yes, true, "agent-yes")).child(one(&q.no, false, "agent-no").on_visible(move |s: &mut State, on: bool, tx: &mut Tx| {
        // The wait before a press counts starts once the answers can be seen.
        agent_rows::buttons_in_view(s, fid, on);
        tx.live_only();
        tx.wake_after(std::time::Duration::ZERO);
    }));
    let Some((_, tab, _)) = s.runs.log(fid).and_then(|l| l.last).filter(|(_, t, _)| s.b.tab(*t).is_some() && s.b.current().active != Some(*t)) else { return r };
    let see = Button::new(l, "See the page").quiet().press(move |s: &mut State, tx: &mut Tx| {
            s.select(tab);
            tx.animated();
        }).key("agent-see");
    // About what the three take side by side: with long answers it has a line of its own.
    let wide = 7.6 * (q.yes.chars().count() + q.no.chars().count() + 12) as f32 + 3.0 * 28.0 + 16.0;
    if long {
        return r.child(see);
    }
    if wide > max_w - 64.0 {
        return col().w_full().gap(6.0).child(r).child(row().child(see));
    }
    r = r.child(see);
    r
}

/// The answer: its sentence, then the rest of it, at most `lines` of it where it cannot scroll.
fn answer(l: &Look, f: &Folder, lines: Option<usize>, first: First) -> El {
    let sentence = ending(f).0;
    let out = col().w_full().gap(6.0).child(first.of(words(l, sentence.clone(), 18.0, 600.0).key("agent-answer").selectable(true).max_lines(4)));
    let Some(task) = f.task.as_deref().filter(|t| t.has_more()) else { return out };
    let all = agent_task::answer_text(task);
    let rest = all.trim_start().strip_prefix(&sentence).map_or(all.as_str(), str::trim_start);
    let rest = rest.lines().map(|line| line.strip_prefix("- ").map_or_else(|| line.to_string(), |item| format!("•  {item}"))).collect::<Vec<_>>().join("\n");
    let rest = words(l, rest, 14.0, 430.0).key("agent-answer-rest").selectable(true);
    out.child(match lines {
        Some(n) => rest.max_lines(n),
        None => rest,
    })
}

fn copy(l: &Look, fid: FolderId, keys: &str) -> El {
    Button::new(l, "Copy").small().quiet().keys(keys).press(move |s: &mut State, tx: &mut Tx| press(s, fid, Act::Copy, tx)).key("agent-copy").into()
}

/// Why it has no answer, and what to do about it.
fn failure(s: &State, l: &Look, f: &Folder) -> El {
    let fid = f.id;
    let Some((task, outcome)) = f.task.as_deref().zip(agent_rows::unanswered(f)) else { return el() };
    let mut out = col().w_full().gap(4.0).child(words(l, outcome.line(), 19.0, 600.0).key("agent-failed")).child(quiet(l, format!("{} Your request is kept.", outcome.next()), 13.5));
    if let Some(d) = task.detail.as_ref().filter(|_| matches!(outcome, Outcome::Failed | Outcome::PlanLimit | Outcome::Crashed)) {
        out = out.child(quiet(l, format!("“{d}”"), 13.0).max_lines(3));
    }
    let mut buttons = row().w_full().pt(8.0).gap(8.0).center_y();
    for (i, act) in agent_rows::fixes(s, f).into_iter().enumerate() {
        buttons = buttons.child(Button::new(l, act.words()).primary_if(i == 0).press(move |s: &mut State, tx: &mut Tx| press(s, fid, act, tx)).key(format!("agent-{}", act.name())));
    }
    out.child(buttons)
}

/// The face `face` is about to take the place of: not laid out yet, it is drawn at that one's size.
fn takes_over(s: &State, fid: FolderId, face: Face) -> Option<Before> {
    s.pills.face.filter(|(f, was, _)| *f == fid && *was != face)
}

/// The face `face` grows or shrinks from, until it has.
fn before(s: &State, fid: FolderId, face: Face) -> Option<Before> {
    takes_over(s, fid, face).or(s.pills.from.map(|g| g.was).filter(|(f, was, _)| *f == fid && *was != face))
}

/// The size to set off from in the place of `was`: the one on screen.
fn start_of(s: &State, was: Before) -> [f32; 2] {
    s.pills.from.map_or(was.2, |g| g.at)
}

/// What a press goes to while the pill closes over the card: the place it will rest, not its line
/// that rides down to it. Beside that, the page is the page's again.
fn resting(s: &State, fid: FolderId, shape: Shape, reduced_motion: bool) -> Option<El> {
    before(s, fid, Face::Over(shape)).filter(|_| shape == Shape::Pill && !reduced_motion)?;
    let [w, h] = s.pills.measured?;
    let over = phase(s, fid)?.over();
    Some(el().key("agent-rest").size(w, h).cursor(rune::Cursor::Pointer).on_press(if over { expand } else { open }))
}

/// `inside`, in the box that stands for the agent (`shell` gives it its look). A face that takes
/// another's place is first drawn at the other's size, then let go to its own: the box grows or
/// shrinks about the middle of its lower edge. The agent's mark and its line ride the upper edge,
/// and what is under them is uncovered, or cut away.
fn grow(s: &State, l: &Look, inside: El, fid: FolderId, face: Face, reduced_motion: bool, shell: impl FnOnce(El) -> El) -> El {
    let was = before(s, fid, face).filter(|_| !reduced_motion);
    let start = takes_over(s, fid, face).filter(|_| !reduced_motion).map(|b| start_of(s, b));
    let inside = el()
        .key(match face {
            Face::Card => "agent-face-card",
            Face::Over(Shape::Pill) => "agent-face-pill",
            Face::Over(_) => "agent-face-grown",
        })
        .shrink_by(0.0)
        .child(inside)
        .on_layout_tx(move |s: &mut State, r: [f32; 4], tx: &mut Tx| {
            let size = [r[2].ceil(), r[3].ceil()];
            if s.pills.face == Some((fid, face, size)) {
                return tx.live_only();
            }
            if let Some(was) = takes_over(s, fid, face) {
                let start = start_of(s, was);
                s.pills.from = Some(Growing { was, start, at: start, until: tx.clock() + GROW_SECS });
                tx.wake_after(std::time::Duration::from_secs_f64(GROW_SECS));
            }
            s.pills.face = Some((fid, face, size));
            if face != Face::Card && size[1] >= PILL_H {
                s.pills.risen = Some(fid);
                s.pills.measured = Some(size);
            }
            tx.animated();
        });
    let sized = |e: El| match start {
        Some([w, h]) => e.size(w, h),
        None => e,
    };
    let mut held = sized(col()).key("agent-held").items_start().child_exit(Transition::none());
    if let Some((_, was, [w, h])) = was {
        // At rest nothing is cut, and the box is not clipped.
        held = held.clip_rounded(RADIUS);
        if face == Face::Over(Shape::Pill) {
            held = held.inert();
        }
        if face == Face::Over(Shape::Pill)
            && let Some(rest) = rest_of(s, l, fid, was, w, start.is_none())
        {
            held = held.child(col().key("agent-cut").inert().absolute(0.0, HEAD_H).size(w, h).child(rest));
        }
    }
    shell(sized(col()).motion(GROW).child(held.child(inside)))
}

/// The first line under the head of the card or the grown pill.
#[derive(Clone, Copy, PartialEq, Eq)]
enum First {
    Said,
    /// Its place is kept, empty.
    Unsaid,
    /// Its place closes.
    Closing,
}

impl First {
    fn of(self, line: El) -> El {
        match self {
            First::Said => line,
            First::Unsaid => line.opacity(0.0),
            First::Closing => line.opacity(0.0).h(0.0),
        }
    }
}

/// What `was` had under its first line, drawn once more while the pill closes over it.
/// Its first line, which the pill says already, keeps its place on the first frame (`closing` off)
/// and then gives it up as the box shrinks, so what is under it does not jump.
fn rest_of(s: &State, l: &Look, fid: FolderId, was: Face, w: f32, closing: bool) -> Option<El> {
    let first = if closing { First::Closing } else { First::Unsaid };
    let (f, phase) = (folder(s, fid)?, phase(s, fid)?);
    match was {
        Face::Card => card_rest(s, l, f, phase, w, s.slot.map_or(crate::WINDOW.1, |r| r[3]), first),
        Face::Over(Shape::Grown) => Some(grown_rest(s, l, f, phase, w, first)),
        Face::Over(_) => None,
    }
}

/// The pill rises when its run begins; back from its card, or put away, it is there or gone at once.
fn rise(s: &State, by: f32, reduced_motion: bool) -> Transition {
    let risen = over_the_page(s).is_some_and(|(fid, ..)| s.pills.risen == Some(fid));
    crate::toast::rise(by, reduced_motion || risen)
}

/// The grown pill, under its head.
fn grown_rest(s: &State, l: &Look, f: &Folder, phase: Phase, max_w: f32, first: First) -> El {
    let (fid, pal, keys) = (f.id, palette(l), s.keymap.hint("agent.open"));
    let inner = match asked(s, fid) {
        Some((question, note)) => col().w_full().gap(4.0).child(words(l, question, 19.0, 600.0).key("agent-question")).child(quiet(l, note, 13.0)).child(answers(s, l, fid, max_w).pt(8.0)),
        None if phase == Phase::Answered => answer(l, f, Some(if s.slot.is_some_and(|r| r[3] < 560.0) { 6 } else { 12 }), first),
        None => failure(s, l, f),
    };
    let mut c = col().w(max_w).child(col().w_full().pl(46.0).pr(18.0).pt(3.0).pb(16.0).child(inner));
    if matches!(phase, Phase::Asks(_)) && !keys.is_empty() {
        c = c.child(foot(l).child(ui_bar::hint(l, &keys, "Answer with the keyboard")));
    }
    if phase == Phase::Answered && !from_outside(f) {
        let draft = s.pills.drafts.get(&fid).map(String::as_str).unwrap_or("");
        let prompt = if draft.is_empty() { "Ask a follow-up" } else { draft };
        let mut input = row().key("agent-follow-up").role("button").label("Ask a follow-up")
            .w_full().h(46.0).pl(17.0).pr(14.0).gap(12.0).center_y()
            .border_sides([1.0, 0.0, 0.0, 0.0], ui_bar::line(l))
            .cursor(rune::Cursor::Pointer).hover_fill(l.ink.alpha(0.04))
            .on_press(open)
            .child(icon(&icons::RETURN, 14.0).color(pal.muted).shrink_by(0.0))
            .child(text(prompt).font(l.font(14.0, 450.0)).color(if draft.is_empty() { pal.muted } else { pal.ink }).truncate().grow(1.0).min_w(0.0));
        if !keys.is_empty() {
            input = input.child(text(keys).font(l.font(11.5, 500.0)).color(pal.muted).shrink_by(0.0));
        }
        c = c.child(input).child(foot(l).child(copy(l, fid, "")));
    } else if phase == Phase::Answered && ending(f).1 {
        c = c.child(foot(l).child(copy(l, fid, "")));
    }
    c
}

/// The pill or the grown card, over the page.
fn floating(s: &State, l: &Look, max_w: f32, inline: bool, reduced_motion: bool) -> Option<El> {
    let (fid, phase, shape) = over_the_page(s)?;
    let f = folder(s, fid)?;
    let pal = palette(l);
    let keys = s.keymap.hint("agent.open");
    let body = if shape == Shape::Pill {
        let mut r = row().min_h(PILL_H).py(5.0).max_w(max_w).pl(15.0).pr(8.0).gap(11.0).center_y().cursor(rune::Cursor::Pointer).child(mark(l, f, 17.0));
        if phase == Phase::Works {
            let run = agent_rows::running(s, f)?;
            r = r
                .on_press(open)
                .child(text(step(s, fid, &run)).key("agent-line").font(l.font(13.5, 560.0)).color(pal.ink).min_w(0.0).shrink_by(1.0).truncate())
                .child(text(run.time).key("agent-time").font(l.font(12.0, 450.0).features("'tnum' 1")).color(pal.muted).shrink_by(0.0));
        } else {
            let line = Some(ending(f).0).filter(|t| !t.is_empty()).unwrap_or_else(|| f.name.clone());
            r = r
                .on_press(expand)
                .child(text(line).key("agent-line").font(l.font(13.5, 560.0)).color(pal.ink).min_w(0.0).shrink_by(1.0).truncate());
        }
        if !keys.is_empty() {
            r = r.child(text(keys).font(l.font(11.5, 500.0)).color(pal.muted).shrink_by(0.0));
        }
        if let Some(more) = others(s, l, phase) {
            r = r.child(more);
        }
        r.child(minimize(l, phase.over()))
    } else {
        col().w(max_w).child(head(s, l, fid, phase, None)).child(grown_rest(s, l, f, phase, max_w, First::Said))
    };
    let mut p = grow(s, l, body, fid, Face::Over(shape), reduced_motion, |e| {
        e.key("agent-pill").role("status").label("Your agent").radius(RADIUS).fill(pal.fill).border(1.0, pal.edge)
    });
    if inline {
        // The window has the Mac's own shadow.
        let (y, blur, c) = pal.shadow;
        p = p.shadow(y * 4.0, blur * 3.5, c.alpha((c.a * 2.0).min(0.3)));
    }
    Some(p.instant_entrances())
}

fn foot(l: &Look) -> El {
    row().w_full().h(36.0).px(16.0).gap(16.0).center_y().border_sides([1.0, 0.0, 0.0, 0.0], ui_bar::line(l))
}

/// The pill's own window, over the page.
pub fn overlay_view(s: &State, cx: &mut Cx<State>) -> El {
    let reduced_motion = cx.system_reduced_motion();
    cx.reduced_motion(reduced_motion);
    let l = crate::view::look(s);
    cx.focus_ring(2.0, 1.0, l.accent);
    let root = el().w_full().h_full();
    let card_w = s.slot.map_or(crate::WINDOW.0, |r| r[2]);
    let Some((fid, _, shape)) = over_the_page(s) else { return root };
    let Some(p) = floating(s, &l, width(shape, card_w), false, reduced_motion) else { return root };
    // Laid out in all the room it may have, not in the window's: the window follows its size, so
    // a longer line must not be cut to fit the last one.
    // Shrinking, that is as much as what it shrinks from.
    let [bw, bh] = before(s, fid, Face::Over(shape)).map(|b| b.2).unwrap_or_default();
    let ((win_w, win_h), room, tall) = (cx.window_size(), width(shape, card_w).max(bw), 480.0f32.max(bh));
    let place = || col().absolute((win_w - room) / 2.0, win_h - tall).size(room, tall).justify_end().items_center();
    let root = root.child(place().key("agent-layer").transition(rise(s, PILL_H, reduced_motion)).child(p));
    match resting(s, fid, shape, reduced_motion) {
        Some(rest) => root.child(place().key("agent-rest-layer").transition(Transition::none()).child(rest)),
        None => root,
    }
}

/// The same inside the main window, for headless runs.
pub fn inline_layer(s: &State, cx: &Cx<State>) -> Option<El> {
    let l = crate::view::look(s);
    let [x, y, w, h] = page_area(s, cx.window_size());
    let (fid, _, shape) = over_the_page(s)?;
    let p = floating(s, &l, width(shape, w), true, cx.system_reduced_motion())?;
    let up = rise(s, PILL_H + crate::toast::BOTTOM_INSET + s.theme.layout.gutter, cx.system_reduced_motion());
    let place = || col().absolute(x, y).size(w, h).pb(crate::toast::BOTTOM_INSET).justify_end().items_center();
    let layer = el().key("agent-layer").transition(up).w_full().h_full().child(place().transition(Transition::none()).child(p));
    Some(match resting(s, fid, shape, cx.system_reduced_motion()) {
        Some(rest) => layer.child(place().key("agent-rest-layer").transition(Transition::none()).child(rest)),
        None => layer,
    })
}

fn page_area(s: &State, (win_w, win_h): (f32, f32)) -> [f32; 4] {
    s.slot.unwrap_or_else(|| crate::initial_card_rect(s, (win_w, win_h)))
}

/// Where a minimized agent is: at the sidebar's foot.
pub fn line(s: &State, l: &Look) -> Option<El> {
    let (fid, phase, _) = here(s).filter(|(.., shape)| *shape == Shape::Line)?;
    let f = folder(s, fid)?;
    let mut r = row().key("agent-minimized").transition(Transition::none()).instant_entrances().role("button").focusable(true).press_on_return().w_full().h(LINE_H).shrink_by(0.0).px(10.0).gap(9.0).center_y().radius(9.0)
        .cursor(rune::Cursor::Pointer).on_press(open).child(mark(l, f, 16.0));
    let key = s.keymap.hint("agent.open");
    r = if phase == Phase::Works {
        let run = agent_rows::running(s, f)?;
        let said = step(s, fid, &run);
        r.label(format!("Your agent: {said}")).fill(l.ink.alpha(if l.dark { 0.08 } else { 0.05 })).hover_fill(l.ink.alpha(if l.dark { 0.14 } else { 0.09 }))
            .child(text(said).key("agent-line").font(l.font(13.0, 500.0)).color(l.ink).truncate().grow(1.0).min_w(0.0))
            .child(text(run.time).font(l.font(11.0, 450.0).features("'tnum' 1")).color(l.muted).shrink_by(0.0))
    } else {
        lointain_ui::sidebar::tab_row_fill(r.label("Your agent needs you"), l, lointain_ui::sidebar::RowFill::Active)
            .child(text("Needs you").key("agent-line").font(l.font(13.0, 620.0)).color(l.command_tone().ink).grow(1.0))
            .child(text(key).font(l.font(11.0, 500.0)).color(l.muted).shrink_by(0.0))
    };
    Some(match others(s, l, phase) {
        Some(more) => r.child(more),
        None => r,
    })
}

/// The same in the top strip, while the sidebar is hidden.
pub fn strip(s: &State, l: &Look, wide: bool) -> Option<El> {
    let (fid, phase, _) = here(s).filter(|(.., shape)| *shape == Shape::Line)?;
    let waits = phase != Phase::Works;
    let f = folder(s, fid)?;
    let run = agent_rows::running(s, f);
    let said = if waits { "Needs you".to_string() } else { step(s, fid, run.as_ref()?) };
    let mut r = row().key("agent-minimized").transition(Transition::none()).instant_entrances().role("button").focusable(false).label(format!("Your agent: {said}")).h(26.0).px(8.0).gap(7.0).center_y().radius(7.0).shrink_by(0.0)
        .fill(l.ink.alpha(if l.dark { 0.09 } else { 0.055 })).hover_fill(l.ink.alpha(if l.dark { 0.15 } else { 0.10 })).cursor(rune::Cursor::Pointer).on_press(open).child(mark(l, f, 14.0));
    if wide || waits {
        r = r.child(text(said).key("agent-line").font(l.font(12.0, if waits { 620.0 } else { 500.0 })).color(if waits { l.command_tone().ink } else { l.ink }).truncate().max_w(220.0));
    }
    if let Some(run) = run.filter(|_| !waits) {
        r = r.child(text(run.time).font(l.font(11.0, 450.0).features("'tnum' 1")).color(l.muted).shrink_by(0.0));
    }
    Some(r)
}

// ---- The card, with the keys --------------------------------------------------------------------

/// The card, under its head, over a page `page_h` tall. With its first line not `Said`, it is only to be looked at.
fn card_rest(s: &State, l: &Look, f: &Folder, phase: Phase, w: f32, page_h: f32, first: First) -> Option<El> {
    let (task, outside) = (f.task.as_deref(), from_outside(f));
    let (fid, pal) = (f.id, palette(l));
    let live = first == First::Said;
    let run = agent_rows::running(s, f);
    let list = rows(s);

    let mut body = col().w_full().pl(46.0).pr(18.0).pt(3.0).pb(8.0).gap(4.0);
    // What the head, the field and the foot leave: more than that scrolls.
    let room = (page_h - 2.0 * crate::toast::BOTTOM_INSET - 132.0).clamp(90.0, 460.0);
    body = match phase {
        Phase::Works => {
            let mut b = body;
            if let Some(r) = &run {
                b = b.child(first.of(words(l, step(s, fid, r), 18.0, 600.0).key("agent-now").max_lines(2)));
            }
            if let Some((task, w)) = task.and_then(|t| Some((t, t.added.last()?))) {
                let more = if task.added.len() > 1 { format!(" and {} more", task.added.len() - 1) } else { String::new() };
                b = b.child(quiet(l, format!("You added: “{w}”{more}. {}", if agent_task::heard(s, fid) { "It has this" } else { "It hears this at its next step" }), 13.0).key("agent-added").max_lines(2));
            }
            if let Some(line) = next_line(s, l, "Next") {
                b = b.child(line);
            }
            b
        }
        Phase::Asks(_) => match asked(s, fid) {
            Some((question, note)) => body.child(words(l, question, 19.0, 600.0).key("agent-question")).child(quiet(l, note, 13.0)),
            None => body,
        },
        Phase::Answered => {
            let mut b = body.child(answer(l, f, None, first));
            if let Some(line) = next_line(s, l, "Next, once you close this") {
                b = b.child(line);
            }
            b
        }
        Phase::Failed => body.child(failure(s, l, f)),
    };

    let mut c = col().w(w);
    let mut inside = col().key("agent-scroll").w_full().max_h(room).scroll(ScrollSpec::default()).child(body);
    if !list.is_empty() {
        let mut out = col().w_full().px(8.0).pb(6.0);
        for (i, r) in list.iter().enumerate() {
            out = out.child(card_row(s, l, fid, phase, i, *r));
        }
        inside = inside.child(out);
    }
    c = c.child(inside);
    let placeholder = match phase {
        Phase::Works => "Add or change something: it keeps working",
        Phase::Asks(_) => "Or answer in your own words",
        Phase::Answered => "Ask a follow-up",
        Phase::Failed => "Or ask something else",
    };
    let field = if live {
        text_input(&s.bar.query, l.font(14.0, 450.0)).key(crate::bar::INPUT).label(placeholder).placeholder(placeholder, pal.muted).color(pal.ink).caret(l.accent, l.accent.alpha(0.3))
            .single_line().grow(1.0).min_w(0.0).h(30.0).align_y(rune::Align::Center).autofocus().on_edit(|s: &mut State| &mut s.bar.query).on_input_change(|s: &mut State, tx| {
                // What is typed now is the choice.
                s.bar.sel = usize::MAX;
                typed_for(s);
                tx.instant();
            }).on_input_key(on_key)
    } else {
        text(placeholder).font(l.font(14.0, 450.0)).color(pal.muted).truncate().grow(1.0).min_w(0.0)
    };
    c = if outside && live {
        // It takes no words, so there is no field: the card itself has the keys.
        let said = if matches!(phase, Phase::Asks(_)) { "Arrows choose an answer, Return gives it" } else { "Your agent takes no words here" };
        c.child(el().key(crate::bar::INPUT).role("group").label(said).absolute(0.0, 0.0).size(1.0, 1.0).focusable(true).autofocus().on_key(on_key))
    } else if outside {
        c
    } else {
        c.child(row().w_full().h(46.0).pl(17.0).pr(14.0).gap(12.0).center_y().border_sides([1.0, 0.0, 0.0, 0.0], ui_bar::line(l)).child(icon(&icons::RETURN, 14.0).color(pal.muted).shrink_by(0.0)).child(field))
    };

    let (narrow, task_folder) = (w < 520.0, f);
    let act = |keys: &str, what: &'static str| ui_bar::hint(l, keys, what);
    let mut f = foot(l);
    match phase {
        Phase::Works => {
            if !list.is_empty() && !narrow {
                f = f.child(act(&if list.len() == 1 { "⌘1".to_string() } else { format!("⌘1–{}", list.len()) }, "Go to a tab"));
            }
            f = f.child(Button::new(l, "Stop").small().quiet().keys("⌘.").press(move |s: &mut State, tx: &mut Tx| press(s, fid, Act::Stop, tx)).key("agent-stop"));
        }
        Phase::Asks(_) => {
            f = f.child(act("↑↓", "Choose"));
            let typed = !s.bar.query.text.trim().is_empty();
            if s.bar.sel < list.len() || typed {
                let what = match list.get(s.bar.sel) {
                    Some(CardRow::Tab(_)) => "Go there",
                    None if s.pills.answers.is_none() => "Add",
                    _ => "Answer",
                };
                f = f.child(act("↵", what));
            }
        }
        Phase::Answered => {
            if ending(task_folder).1 {
                f = f.child(copy(l, fid, "⌘C"));
            }
        }
        Phase::Failed => {
            if let Some(first) = agent_rows::fixes(s, task_folder).first() {
                f = f.child(act("↵", first.words()));
            }
        }
    }
    f = f.child(spacer());
    if !phase.over() {
        f = f.child(act(&s.keymap.hint("agent.open"), if phase == Phase::Works { "Minimize" } else { "Later" }));
    }
    Some(c.child(f.child(act("esc", if phase.over() { "Let go" } else if narrow { "Back" } else { "Back to your page" }))))
}

/// The open card, in the bar's window.
pub fn card(s: &State, l: &Look, win: (f32, f32), reduced_motion: bool) -> El {
    let root = el().w_full().h_full();
    let Some((fid, phase, _)) = here(s) else { return root };
    let Some(f) = folder(s, fid) else { return root };
    let pal = palette(l);
    let area = page_area(s, win);
    let w = (area[2] - 2.0 * crate::toast::SIDE_MARGIN).clamp(260.0, CARD_W);
    let Some(rest) = card_rest(s, l, f, phase, w, area[3], First::Said) else { return root };
    let time = agent_rows::running(s, f).map(|r| r.time);
    let c = col().w(w).child(head(s, l, fid, phase, time)).child(rest);

    let (y, blur, shade) = pal.shadow;
    let c = grow(s, l, c, fid, Face::Card, reduced_motion, |e| {
        e.key("agent-card").role("dialog").label("Your agent").radius(RADIUS).fill(pal.fill).border(1.0, pal.edge)
    })
        .shadow(y * 5.0, blur * 4.5, shade.alpha((shade.a * 2.4).min(0.34)))
        .on_press(|_: &mut State| {})
        .on_layout(|s: &mut State, r: [f32; 4]| s.bar.card_rect = Some(r))
        // A modal, so its field takes the keys as it opens.
        .modal_tx(true, |s: &mut State, tx| s.close_bar(tx)); // sweep: allow, one of a pair with the backdrop's close below, both on a click outside
    root.on_press(|s: &mut State, tx: &mut Tx| s.close_bar(tx)) // sweep: allow, one of a pair with the modal's close above
        .child(col().absolute(area[0], area[1]).size(area[2], area[3]).pb(crate::toast::BOTTOM_INSET).justify_end().items_center().child(c))
}

fn card_row(s: &State, l: &Look, fid: FolderId, phase: Phase, i: usize, r: CardRow) -> El {
    let on = s.bar.sel == i;
    let ink = palette(l).ink;
    // A row of the bar's list, as a button: smaller, and in the card's own ink.
    let line = |title: &str, detail: &str, mark: El| {
        let row = ui_bar::ResultRow::new(l, title).detail(detail).lead(mark).selected(on).ink(ink).height(ROW_H).face();
        row.radius(ui_bar::row_radius(RADIUS)).key(format!("agent-row-{i}")).role("button").hover_fill(l.ink.alpha(0.05))
    };
    let mut out = match r {
        CardRow::Answer(id, yes) => {
            let Some(q) = s.agent_rows.desk.on(fid).filter(|q| q.id == id) else { return el() };
            let label = if yes { q.yes.clone() } else { q.no.clone() };
            // Until a press counts, they look it.
            let armed = q.armed(s.agent_rows.now_ms);
            let glyph = if yes { &icons::CHECK } else { &icons::CLOSE };
            let r = line(&label, "", icon(glyph, 14.0).color(ui_bar::icon_ink(l))).label(label).opacity(if armed { 1.0 } else { 0.45 });
            if yes { r } else {
                r.on_visible(move |s: &mut State, on: bool, tx: &mut Tx| {
                    agent_rows::buttons_in_view(s, fid, on);
                    tx.live_only();
                    tx.wake_after(std::time::Duration::ZERO);
                })
            }
        }
        CardRow::Tab(id) => {
            let Some(t) = s.b.tab(id) else { return el() };
            let detail = match (phase, pages(s, fid).into_iter().find(|v| v.tab == id)) {
                (Phase::Asks(_), _) | (_, None) => url::host(&t.url).unwrap_or_default(),
                (_, Some(v)) => did(s, fid, v, phase),
            };
            let title = if matches!(phase, Phase::Asks(_)) { "Look at the page first".to_string() } else { t.label() };
            line(&title, &detail, crate::view::favicon(s, l, id, 16.0)).label(format!("{title}, {detail}"))
        }
    };
    if let Some(n) = number(&rows(s), i) {
        out = out.child(ui_bar::row_number(l, n, false));
    }
    out.on_press(move |s: &mut State, tx: &mut Tx| run_row(s, r, tx))
}

/// Keys in the card's field, and in its window outside the field.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.bar.query.preedit().is_some() {
        return false;
    }
    let Some((fid, phase, _)) = here(s) else { return false };
    let (list, empty) = (rows(s), s.bar.query.text.is_empty());
    let n = list.len();
    match ev.key {
        Key::Escape => dismiss(s, tx),
        Key::Enter if ev.mods.alt => {
            if !tx.key_repeat() {
                put_away(s, tx);
            }
        }
        // A held Return answers nothing.
        Key::Enter if tx.key_repeat() => {}
        // A row chosen after the words were typed is the choice.
        Key::Enter => match list.get(s.bar.sel).copied() {
            Some(r) => run_row(s, r, tx),
            None if !empty => send(s, tx),
            None => {
                if phase == Phase::Failed
                    && read(s, s.b.active_space)
                    && let Some(act) = folder(s, fid).and_then(|f| agent_rows::fixes(s, f).first().copied())
                {
                    press(s, fid, act, tx);
                }
            }
        },
        Key::Down | Key::Up if n > 0 => {
            let (down, sel) = (ev.key == Key::Down, s.bar.sel);
            s.bar.sel = match (down, sel >= n) {
                (true, true) => 0,
                (true, false) => (sel + 1) % n,
                (false, true) => n - 1,
                (false, false) => (sel + n - 1) % n,
            };
            tx.scroll_into_view(format!("agent-row-{}", s.bar.sel));
        }
        _ if ev.is_command('.') && !phase.over() => press(s, fid, Act::Stop, tx),
        _ if ev.is_command('c') && phase == Phase::Answered && { let (a, b) = s.bar.query.range(); a == b } => press(s, fid, Act::Copy, tx),
        _ => {
            if let Some(i) = (0..n).find(|i| number(&list, *i).and_then(|n| char::from_digit(n as u32, 10)).is_some_and(|d| ev.is_command(d))) {
                if !tx.key_repeat() {
                    run_row(s, list[i], tx);
                }
                return true;
            }
            let id = crate::chord_of(ev).and_then(|c| s.keymap.lookup(&c).map(str::to_string));
            match id.as_deref() {
                // ⌃D and ⌃W are the field's own while there is something in it.
                Some("bar.open") if !tx.key_repeat() => s.open_bar(BarMode::NewTab, tx),
                Some("bar.edit") if !tx.key_repeat() => s.open_bar(BarMode::Edit, tx),
                Some("sidebar.focus") if !tx.key_repeat() => {
                    s.close_bar(tx);
                    crate::sidebar_keys::toggle(s, tx);
                }
                _ => return false,
            }
        }
    }
    tx.instant();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pill's window follows the pill: whatever size the window has, the pill is laid out at
    /// its own, so a longer line is not cut to fit the last one, and the size settles at once.
    #[test]
    fn the_pill_finds_its_own_size_in_any_window() {
        use rune::{Env, Runtime};
        let mut sizes = vec![];
        for window in [(120.0, PILL_H), (300.0, PILL_H), (PILL_W, 220.0)] {
            let mut s = State::demo();
            let fid = agent_task::ask(&mut s, "Find a hall", 0.0).unwrap();
            agent_rows::say(&mut s, fid, "comparing the prices of four halls for 40 people in March");
            s.bar_inline = false;
            let mut rt = Runtime::new(s, overlay_view, window, Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(0.1);
            let line = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("agent-line")).unwrap();
            assert!(line.rect[2] > 300.0, "{window:?}: the line is whole, {:?}", line.rect);
            sizes.push(rt.state.pills.measured.unwrap());
        }
        assert!(sizes.windows(2).all(|w| w[0] == w[1]), "{sizes:?}");
    }

    /// The pill's own window, with a run at work in it.
    fn own_window(reduced_motion: bool, before: impl FnOnce(&mut State)) -> rune::Runtime<State> {
        let mut s = State::demo();
        (crate::scenes::SCENES.iter().find(|(n, _)| *n == "agent-pill").unwrap().1)(&mut s);
        before(&mut s);
        let mut rt = rune::Runtime::new(s, overlay_view, (700.0, 480.0), rune::Env::new(true, 1.0));
        rt.set_system_reduced_motion(reduced_motion);
        rt.frame(0.0);
        rt
    }

    fn drawn(rt: &rune::Runtime<State>) -> [f32; 4] {
        let e = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("agent-pill")).expect("the pill");
        assert!(e.opacity > 0.99, "it fades: {}", e.opacity);
        e.rect
    }

    /// Live, the notice's window is moved by `clearance_at` while the box shrinks in the pill's:
    /// it is never over the box, nor far from it.
    #[test]
    fn the_notices_window_rides_on_the_box_that_shrinks_in_the_pills() {
        let mut rt = own_window(false, |s| {
            let fid = s.pills.of(s.b.active_space).unwrap();
            s.pills.face = Some((fid, Face::Card, [640.0, 317.0]));
        });
        let mut tall = vec![];
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
            let clock = std::cell::Cell::new(0.0);
            rt.update(|s, tx| {
                clock.set(tx.clock());
                poll(s, tx.clock(), tx);
                tx.live_only();
            });
            let (box_h, room) = (drawn(&rt)[3], clearance_at(&rt.state, clock.get()));
            assert!(room >= box_h && room < box_h + 60.0, "the notice is {room} up, the box {box_h} tall: {tall:?}");
            tall.push(box_h);
        }
        assert!(tall[0] > 200.0 && tall[29] < PILL_H + 1.0, "it shrinks: {tall:?}");
    }

    #[test]
    fn under_reduce_motion_the_pills_own_window_shows_it_in_place() {
        let mut rt = own_window(true, |_| ());
        rt.frame(1.0 / 60.0);
        let first = drawn(&rt);
        rt.frame(0.5);
        assert_eq!(first, drawn(&rt));
    }
}
