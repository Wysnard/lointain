//! An agent at work, as one pill over the page: a task from the bar, or a run from outside
//! Lointain (`folders new --agent`). Everything a person says to an agent or reads from it is here;
//! its folder only wears its mark. With several runs in a Space the pill is about the one that
//! needs the person most (`choose_front`), and the others wait behind it.
//!
//! It is one line, or a card with what the agent does, asks or found and a field to type in
//! (`lointain_core::agent_pill` says which), in one window of its own over the page
//! (`overlay_view`). The card stays open while the person browses: the keys come to it when they
//! open it or press its field (`take_keys`), go back to the page at a click there, and neither
//! changes its size. It never takes the keys by itself. It is moved by its line or its head
//! (`moved`), to one place for every Space (`lointain_core::agent_place`). What its run says is
//! `agent_rows.rs`; starting, adding to and ending a run is `agent_task.rs`.

use crate::look::Text;
use std::collections::{BTreeMap, VecDeque};
#[cfg(any(test, debug_assertions))]
use std::cell::Cell;
#[cfg(any(test, debug_assertions))]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(any(test, debug_assertions))]
use std::sync::OnceLock;

#[cfg(any(test, debug_assertions))]
thread_local! {
    static VIEW_BUILDS: Cell<u64> = const { Cell::new(0) };
}
#[cfg(any(test, debug_assertions))]
static MEMO_PLANT_SEQ: AtomicU64 = AtomicU64::new(0);

/// How many times the agent pill's memoized view closures rebuilt on this thread (for `perf_gate`).
pub fn view_builds() -> u64 {
    #[cfg(any(test, debug_assertions))]
    {
        VIEW_BUILDS.with(Cell::get)
    }
    #[cfg(not(any(test, debug_assertions)))]
    {
        0
    }
}

#[inline]
fn count_view_build() {
    #[cfg(any(test, debug_assertions))]
    VIEW_BUILDS.with(|c| c.set(c.get() + 1));
}

/// Mutation check (debug/test only): `LOINTAIN_PERF_GATE_PLANT=pill-memo` busts every agent-pill
/// memo key so `perf_gate` fails when memoization breaks. Compiled out in release builds.
#[inline]
fn memo_plant() -> u64 {
    #[cfg(any(test, debug_assertions))]
    {
        static PLANTED: OnceLock<bool> = OnceLock::new();
        if *PLANTED.get_or_init(|| std::env::var("LOINTAIN_PERF_GATE_PLANT").is_ok_and(|v| v == "pill-memo")) {
            return MEMO_PLANT_SEQ.fetch_add(1, Ordering::Relaxed);
        }
    }
    0
}

use lointain_core::agent_pill::{Phase, Pill, Shape};
use lointain_core::agent_place::{self, Across, Down, Place};
use lointain_core::agent_row::ANSWER_GUARD_MS;
use lointain_core::agent_task::Outcome;
use lointain_core::agent_program::{next_step, what_happened};
use lointain_core::claude_code::NAME;
use lointain_core::keys::AgentKey;
use lointain_core::{Folder, FolderId, SpaceId, TabId, url};
use lointain_engine::seam::Host;
use lointain_ui::agent_pill::{self as ui_pill, AgentCard, AgentPill, CARD_W, HEAD_H, PILL_W};
use lointain_ui::button::{Button, IconButton};
use rune::{Cx, El, Key, KeyEvent, TextEdit, Transition, Tx, col, el, icon, row, text};

use crate::agent_rows::{self, Act, Running};
use crate::agent_task;
use crate::icons;
use crate::look::Look;
use crate::state::State;

pub use lointain_ui::agent_pill::{GROW, RADIUS};

/// What has the keys on the card: its field, or the card itself where there is none.
pub const FIELD: &str = "agent-field";
/// The card, for what looks for the keys in it.
const CARD: &str = "agent-card";
/// How far a press goes before it moves the pill rather than opens it.
const DRAG_FROM: f32 = 4.0;
/// How long after the card took the keys a page that takes them is Chromium's doing, and how
/// recent a press is when it is the person's.
const GRAB_SECS: f64 = 2.0;
const CLICK_SECS: f64 = 0.5;
/// How long after the button is up a press has had its say about who gets the keys.
const PRESS_SECS: f64 = 0.15;
/// How long a box that has just changed its shape under the pointer takes no press: the second
/// press of a double click was meant for what was there before, not for a tab or the cross.
const SETTLE_SECS: f64 = 0.55;
/// How long Stop takes none: a slow double click ends no work.
const STOP_SECS: f64 = ANSWER_GUARD_MS as f64 / 1000.0;
/// Of the page's height, how much what the card says may take: it stays open over it.
const TALLEST: f32 = 0.5;

/// Between it and a notice over it.
pub const GAP: f32 = 10.0;

/// How long its window stays as large as what it shrinks from, in seconds: until `GROW` is over.
const GROW_SECS: f64 = 0.30;

/// How wide the pill of an agent at work is: the first of these its line has room in, and never less
/// than it was. It says something else every few seconds, and each change of size is seen.
const ROOM: [f32; 3] = [332.0, 404.0, PILL_W];

impl Growing {
    /// How large the box is at `clock` on its way to `to`, as Rune draws `GROW`.
    fn size(&self, to: [f32; 2], clock: f64) -> [f32; 2] {
        let t = (clock - (self.until - GROW_SECS)).max(0.0) as f32;
        [0, 1].map(|i| GROW.sample(self.start[i], 0.0, to[i], t).0)
    }
}

/// A shape whose place the other takes, and its own size.
type Before = (FolderId, Shape, [f32; 2]);

/// A change of shape on its way.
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
    /// Since when its ending has been in front of the person: closed before that, it was not read.
    over_ms: Option<u64>,
    /// The person has had its ending in front of them.
    read: bool,
    /// What is being typed on its card.
    typed: TextEdit,
    typed_len: usize,
    /// The row chosen on its card; none is, past the last.
    sel: usize,
    /// The question what is typed is for.
    answers: Option<u64>,
    /// The question the card was opened on: what is typed there is for it from the first letter.
    opened_on: Option<u64>,
    /// What it was at when its rows were last chosen from.
    was: Option<Phase>,
}

impl Kept {
    fn new(fid: FolderId) -> Self {
        Kept { fid, outside: false, pill: Pill::default(), over_ms: None, read: false, typed: TextEdit::new(""), typed_len: 0, sel: usize::MAX, answers: None, opened_on: None, was: None }
    }

    /// `words` on its field, with the caret after them.
    fn write(&mut self, words: &str) {
        let focused = self.typed.focused;
        self.typed = TextEdit::new(words);
        self.typed.set_selection(words.len(), words.len());
        self.typed.focused = focused;
        self.typed_len = words.len();
    }
}

/// The person has the pill in their hand.
#[derive(Clone, Copy)]
struct Held {
    /// Where the pointer took it, and where it was then.
    from: [f32; 2],
    rect: [f32; 4],
    place: Option<Place>,
    /// It has moved: letting go of it presses nothing.
    moved: bool,
    /// The card had the keys, which a press on its head takes from its field.
    keys: bool,
}

#[derive(Default)]
pub struct Pills {
    by_space: BTreeMap<SpaceId, Kept>,
    /// The runs from outside that the pill of their Space is not about now.
    behind: Vec<Kept>,
    /// What was being typed on the card of a task another took the place of: for that task, and for
    /// no other.
    drafts: BTreeMap<FolderId, String>,
    /// What waits in each Space for its agent to be free.
    pub next: BTreeMap<SpaceId, VecDeque<String>>,
    /// The size it was last laid out at.
    pub(crate) measured: Option<[f32; 2]>,
    /// Whose ⌥↵ is, as the engine was last told.
    pub key: AgentKey,
    /// The frame loop's clock when it last ran, and when that was (`now`).
    clock: Option<(f64, std::time::Instant)>,
    /// The card has the keys.
    keys: bool,
    /// The person opened it: its window is given the keys once it is up.
    wants_keys: bool,
    /// When it last had the keys, and when it took them, for a page that Chromium focuses itself.
    had_keys: Option<f64>,
    took_keys: f64,
    /// Its window was told to take the keys, and has not said that it has them.
    asked_keys: bool,
    /// A press on its window gave it the keys, when the button was last seen down: they are the
    /// page's again once the press is over, unless it was one that asks for them.
    borrowed: Option<f64>,
    /// The pointer is over it.
    under: bool,
    /// The words of it that are selected.
    picked: Option<String>,
    /// The app went away with the keys on the card: they are back on it when the app is.
    away: bool,
    /// The shape changes by a key: nothing is under the pointer that a press was meant for.
    by_key: bool,
    /// Until when a press on it does nothing (`SETTLE_SECS`; NaN until the first poll after the bar
    /// went), and since when it has this shape.
    settles: Option<f64>,
    changed: Option<f64>,
    /// Where the person put it. It is at the page's foot until they have.
    pub place: Option<Place>,
    held: Option<Held>,
    /// What an edit goes to when the run it was for is gone.
    nowhere: TextEdit,
    /// What was last drawn over the page: a change of size is measured again.
    drawn: Option<(FolderId, Shape)>,
    /// The run whose pill has risen over the page: back from its card, it is simply there.
    risen: Option<FolderId>,
    /// The shape last laid out, for which task, and its size: the next one grows or shrinks from it.
    face: Option<Before>,
    /// The shape it is growing or shrinking from, and until when: its window stays large enough
    /// for both, and what is cut away is still drawn.
    from: Option<Growing>,
    /// The widest the pill has been for the run at work: it stays as wide until the run is over.
    room: Option<(FolderId, f32)>,
    /// The larger of two sizes of one shape, and until when it is on its way between them: its
    /// window has room for both, as for two shapes (`from`).
    between: Option<([f32; 2], f64)>,
}

impl Pills {
    /// Space `space`'s agent is the run over `fid` from now on. A card that is open on the same task
    /// stays: the person sees the next answer come where they read the last.
    pub fn begin(&mut self, space: SpaceId, fid: FolderId) {
        self.behind.retain(|k| k.fid != fid);
        let mut new = self.fresh(fid);
        if let Some(was) = self.by_space.remove(&space) {
            if was.fid == fid {
                if was.pill.is_open() {
                    new.pill = Pill::opened();
                }
                (new.typed, new.typed_len) = (was.typed, was.typed_len);
            } else {
                if !was.typed.text.trim().is_empty() {
                    self.drafts.insert(was.fid, was.typed.text.clone());
                }
                if was.outside {
                    // `poll` drops it when there is nothing left to say of it.
                    self.behind.push(was);
                }
            }
        }
        self.by_space.insert(space, new);
    }

    fn fresh(&mut self, fid: FolderId) -> Kept {
        let mut k = Kept::new(fid);
        if let Some(words) = self.drafts.remove(&fid) {
            k.write(&words);
        }
        k
    }

    /// Makes Space `space`'s pill about `fid`, whose state it keeps.
    fn bring_forward(&mut self, space: SpaceId, fid: FolderId) {
        if self.of(space) == Some(fid) {
            return;
        }
        let kept = match self.behind.iter().position(|k| k.fid == fid) {
            Some(i) => self.behind.remove(i),
            None => self.fresh(fid),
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
    if s.runs.is_empty() {
        return false;
    }
    let any = s.runs.folders().any(|fid| {
        !s.pills.knows(fid)
            && s.b.folder_space(fid).and_then(|sp| s.b.space(sp)).is_some_and(|sp| !sp.private && sp.folder(fid).is_some_and(|f| from_outside(f) && f.agent_running()))
    });
    if !any {
        return false;
    }
    let mut new: Vec<(usize, usize, SpaceId, FolderId)> = s
        .runs
        .folders()
        .filter(|&fid| !s.pills.knows(fid))
        .filter_map(|fid| {
            let sp = s.b.folder_space(fid)?;
            let si = s.b.spaces.iter().position(|x| x.id == sp)?;
            let space = &s.b.spaces[si];
            if space.private {
                return None;
            }
            let fi = space.folders.iter().position(|f| f.id == fid)?;
            let f = &space.folders[fi];
            (from_outside(f) && f.agent_running()).then_some((si, fi, sp, fid))
        })
        .collect();
    new.sort_unstable_by_key(|&(si, fi, _, _)| (si, fi));
    for &(_, _, space, fid) in &new {
        meet(s, space, fid);
    }
    !new.is_empty()
}

/// The pill knows of the run over `fid` from now on, in front where there is none.
fn meet(s: &mut State, space: SpaceId, fid: FolderId) {
    let kept = Kept { outside: true, ..Kept::new(fid) };
    match s.pills.by_space.entry(space) {
        std::collections::btree_map::Entry::Vacant(e) => {
            e.insert(kept);
        }
        std::collections::btree_map::Entry::Occupied(_) => s.pills.behind.push(kept),
    }
}

/// The person stops a run from outside: its token reaches nothing from now on. They know that it is
/// over, so nothing says so but a notice; its pages stay in its folder.
pub fn stop_outside(s: &mut State, fid: FolderId) {
    let Some(name) = folder(s, fid).filter(|f| f.agent_running()).map(|f| f.name.clone()) else { return };
    s.end_run(fid);
    if let Some(k) = s.pills.of_folder(fid) {
        k.pill.close(Phase::Answered);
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
        Some((Phase::Asks(_), Shape::Card)) => 4,
        Some((p, Shape::Card)) if p.over() => 3,
        // At work on a card the person opened: it is theirs to leave.
        Some((_, Shape::Card)) => 2,
        Some(_) => 1,
    }
}

/// Puts the run that needs the person most in front in each Space. The one there stays while no
/// other needs them more, and always while they type on its card.
fn choose_front(s: &mut State) -> bool {
    if s.pills.behind.is_empty() {
        return false;
    }
    let mut changed = false;
    let keys_active = has_keys(s);
    // Check each behind run directly (typically 1-2) rather than scanning every Space.
    let mut i = 0;
    while i < s.pills.behind.len() {
        let fid = s.pills.behind[i].fid;
        let Some(space) = s.b.folder_space(fid) else {
            i += 1;
            continue;
        };
        if keys_active && s.b.active_space == space {
            i += 1;
            continue;
        }
        let front = s.pills.by_space.get(&space).map_or(0, |k| need(s, k));
        let best = s.pills.behind.iter().filter(|k| s.b.folder_space(k.fid) == Some(space)).map(|k| (need(s, k), k.fid)).fold(None, |best: Option<(u8, FolderId)>, k| if best.is_none_or(|b| k.0 > b.0) { Some(k) } else { best });
        if let Some((_, best_fid)) = best.filter(|(n, _)| *n > front) {
            s.pills.bring_forward(space, best_fid);
            changed = true;
            // `behind` changed; restart scan from 0 (behind is tiny).
            i = 0;
            continue;
        }
        i += 1;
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

/// The pill in one line, for the live checks.
pub fn describe(s: &State) -> String {
    match here(s) {
        None => "none".into(),
        Some((fid, phase, shape)) => {
            let asks = s.agent_rows.desk.on(fid).map(|q| q.text.clone()).unwrap_or_default();
            format!("shape={shape:?} phase={phase:?} window={:?} shown={} deaf={} page={:?} keys={} typed={:?} asks={asks:?}", s.overlays.rect(crate::Overlay::Agent).map(|r| r.map(f64::round)), s.overlays.is_attached(crate::Overlay::Agent), s.overlays.window_number(crate::Overlay::Agent).is_some_and(|n| s.engine.ignores_mouse(n)), page(s).map(f32::round), s.pills.keys, typed(s))
        }
    }
}

/// The card is on screen, with the keys or without.
pub fn card_open(s: &State) -> bool {
    here(s).is_some_and(|(.., shape)| shape == Shape::Card)
}

/// What the person types goes to the card.
pub fn has_keys(s: &State) -> bool {
    s.pills.keys && card_open(s)
}

/// An input method is composing on the card that has the keys.
pub(crate) fn composing(s: &State) -> bool {
    has_keys(s) && !s.bar.open && front(s).is_some_and(|k| k.typed.preedit().is_some())
}

/// What is typed on the card on screen, and the row chosen there.
pub fn typed(s: &State) -> &str {
    front(s).map_or("", |k| &k.typed.text)
}

pub fn chosen(s: &State) -> Option<usize> {
    let n = rows(s).len();
    front(s).map(|k| k.sel).filter(|&i| i < n)
}

fn front(s: &State) -> Option<&Kept> {
    s.pills.by_space.get(&s.b.active_space)
}

fn front_mut(s: &mut State) -> Option<&mut Kept> {
    s.pills.by_space.get_mut(&s.b.active_space)
}

/// The time, on the frame loop's clock. Each window counts from when it opened, and a press or a key
/// on the card is heard in the card's own: what it is compared with is `poll`'s.
pub(crate) fn now(s: &State, tx: &Tx) -> f64 {
    s.pills.clock.filter(|_| !s.bar_inline).map_or_else(|| tx.clock(), |(at, since)| at + since.elapsed().as_secs_f64())
}

/// What the field on screen edits.
fn field_of(s: &mut State) -> &mut TextEdit {
    let space = s.b.active_space;
    match s.pills.by_space.get_mut(&space) {
        Some(k) => &mut k.typed,
        None => &mut s.pills.nowhere,
    }
}

/// The run's question can be read now.
pub fn question_in_sight(s: &State, fid: FolderId) -> bool {
    here(s).is_some_and(|(f, phase, shape)| f == fid && matches!(phase, Phase::Asks(_)) && shape == Shape::Card)
}

/// What comes next in `space` waits: for a task that could not run, until the person has seen
/// that, and for an ending they have open, whose card would become another task's in their hands.
pub fn holds_next(s: &State, space: SpaceId) -> bool {
    s.pills.by_space.get(&space).is_some_and(|k| match phase(s, k.fid) {
        Some(p @ Phase::Answered) => k.pill.is_open() && k.pill.shape(p) == Shape::Card,
        Some(p @ Phase::Failed) => k.pill.shape(p) != Shape::Hidden,
        _ => false,
    })
}

/// The task of `space`'s pill, when it ended with an answer the person has not read.
pub fn unread(s: &State, space: SpaceId) -> Option<FolderId> {
    let k = s.pills.by_space.get(&space).filter(|k| !k.read && !(k.pill.is_open() && read(s, space)))?;
    (phase(s, k.fid) == Some(Phase::Answered) && k.pill.shape(Phase::Answered) != Shape::Hidden).then_some(k.fid)
}

/// How tall the pill is, before it is laid out once.
fn pill_h(s: &State) -> f32 {
    s.theme.tall(ui_pill::MIN_H)
}

/// The room a notice leaves under it for the pill, or for the card: none where the person put it
/// out of a notice's way. It is that of the box as it is laid out now, on `GROW` like the box, so
/// the notice rides its upper edge up and down.
pub fn clearance(s: &State) -> f32 {
    let Some((fid, _, shape)) = here(s) else { return 0.0 };
    let size = match (takes_over(s, fid, shape), s.pills.face) {
        (Some(was), _) => start_of(s, was),
        (None, Some((f, is, size))) if (f, is) == (fid, shape) => size,
        _ => s.pills.measured.unwrap_or([PILL_W, pill_h(s)]),
    };
    over(s, size)
}

/// [`clearance`] at `clock`, for the notice's own window, which has no spring: it is moved on every
/// frame of the box's. Two frames ahead of a box that grows, since it is drawn in another window.
pub fn clearance_at(s: &State, clock: f64) -> f32 {
    let Some((g, (.., to))) = s.pills.from.zip(s.pills.face).filter(|_| here(s).is_some_and(|(fid, _, shape)| takes_over(s, fid, shape).is_none())) else {
        return clearance(s);
    };
    let ahead = if to[1] > g.start[1] { 2.0 / 60.0 } else { 0.0 };
    over(s, g.size(to, clock + ahead))
}

/// Until when the box is between two shapes.
pub(crate) fn growing_until(s: &State) -> Option<f64> {
    s.pills.from.map(|g| g.until).or(s.pills.between.map(|b| b.1))
}

/// The box between two shapes: something beside it has to follow.
pub fn growing(s: &State) -> bool {
    s.pills.from.is_some()
}

/// Over a box of `size`, when that is where a notice goes. In a window the box fills, a notice is
/// at its top edge rather than behind it.
fn over(s: &State, size: [f32; 2]) -> f32 {
    let page = page_area(s, crate::WINDOW);
    let [x, y, w, h] = place(s).rect(size, page);
    let [tw, th] = s.toast_measured_size.unwrap_or([crate::toast::max_pill_width(page[2], crate::toast::cap(s)), crate::toast::PILL_MIN_H]);
    let (middle, foot) = (page[0] + page[2] / 2.0, page[1] + page[3] - crate::toast::BOTTOM_INSET);
    let beside = x > middle + tw / 2.0 + GAP || x + w < middle - tw / 2.0 - GAP;
    if beside || y + h + GAP <= foot - th {
        return 0.0;
    }
    (foot - y + GAP).min(page[3] - 2.0 * crate::toast::BOTTOM_INSET - crate::toast::PILL_MIN_H).max(0.0)
}

// ---- What the person does with it ---------------------------------------------------------------

/// ⌥↵ outside the bar: opens the card with the keys, and goes between the page and a card that is
/// open. Escape on the card makes it small.
pub fn toggle(s: &mut State, tx: &mut Tx) {
    s.pills.by_key = true;
    if has_keys(s) {
        give_back(s, tx);
        tx.animated();
    } else {
        open(s, tx);
    }
}

/// The person opens the card: what they type next goes there.
pub fn open(s: &mut State, tx: &mut Tx) {
    if here(s).is_none() {
        return;
    }
    if s.bar.open {
        s.close_bar(tx);
    }
    wanted_open(s);
    if let Some(k) = front_mut(s) {
        // Nothing is chosen: a Return that was meant for the page answers nothing.
        k.sel = usize::MAX;
    }
    take_keys(s, tx);
    tx.animated();
}

/// A press on the pill's line.
fn pressed(s: &mut State, tx: &mut Tx) {
    if ready(s, tx) {
        open(s, tx);
    }
}

/// Whether a press on it counts yet. One that does not is no reason to stop typing.
fn ready(s: &mut State, tx: &mut Tx) -> bool {
    let ready = s.pills.settles.is_none();
    if !ready {
        type_on(s, tx);
    }
    ready
}

/// The bar or Find has gone from over it: the second press of a double click on theirs is not one on
/// what was under them. A close may have no frame to hand, so the wait is counted from the next
/// poll: a handler that changes the state wakes the main window, which polls every frame. Any
/// Space's card may be the one the close brings up.
pub fn uncovered(s: &mut State) {
    if !s.pills.by_space.is_empty() {
        s.pills.settles = Some(f64::NAN);
    }
}

/// A press beside the field took its caret: it goes back, if it was there as the press began.
fn type_on(s: &mut State, tx: &mut Tx) {
    let had = s.pills.keys || s.pills.wants_keys || s.pills.had_keys.is_some_and(|at| now(s, tx) - at < CLICK_SECS);
    if had && card_open(s) {
        take_keys(s, tx);
    }
}

/// `f`, for a button of the card: once a press on it counts.
fn once_ready(f: impl Fn(&mut State, &mut Tx) + 'static) -> impl Fn(&mut State, &mut Tx) + 'static {
    move |s, tx| {
        if ready(s, tx) {
            f(s, tx);
        }
    }
}

/// The card is the person's: they opened it, or pressed its field.
fn wanted_open(s: &mut State) {
    let Some((_, phase, _)) = here(s) else { return };
    if let Some(k) = front_mut(s) {
        k.pill.open(phase);
        k.opened_on = if let Phase::Asks(id) = phase { Some(id) } else { None };
    }
}

/// Gives the card the keys: at once in the browser's window, and live when its own is up.
fn take_keys(s: &mut State, tx: &mut Tx) {
    crate::sidebar_keys::end(s);
    s.pills.took_keys = now(s, tx);
    s.pills.wants_keys = true;
    if s.bar_inline {
        s.pills.keys = true;
        tx.focus_when_shown(FIELD, false);
    } else if s.pills.borrowed.take().is_some() {
        // The press that asks has given them to the window already: it is not told again.
        (s.pills.keys, s.pills.wants_keys) = (true, false);
        tx.focus_when_shown(FIELD, false);
    }
    if let Some(k) = front_mut(s) {
        k.typed.focused = true;
    }
}

/// Gives the keys back to the page, if the card has them. The card stays as it is.
fn give_back(s: &mut State, tx: &mut Tx) {
    if !s.pills.keys && !s.pills.wants_keys {
        return;
    }
    let mine = s.bar_inline && tx.focus_within(CARD);
    lost_keys(s);
    s.pills.had_keys = None;
    if s.bar.open {
        return;
    }
    if mine {
        tx.blur();
        // Given back on purpose: the pointer resting on it does not hold them.
        s.pills.under = false;
    }
    s.give_keys(crate::surfaces::Keys::Page(None), tx);
}

fn lost_keys(s: &mut State) {
    (s.pills.keys, s.pills.wants_keys, s.pills.borrowed) = (false, false, None);
    for k in s.pills.by_space.values_mut().chain(&mut s.pills.behind) {
        k.typed.focused = false;
    }
}

/// The press that gave its window the keys is over, and did not ask for them: back to the page.
fn settle_borrowed(s: &mut State, clock: f64, tx: &mut Tx) {
    let Some(at) = s.pills.borrowed else { return };
    if s.engine.button_held() {
        s.pills.borrowed = Some(clock);
    } else if clock - at >= PRESS_SECS {
        s.pills.keys = true;
        if s.pills.picked.is_some() && card_open(s) {
            // They selected some of its words: ⌘C is for those.
            s.pills.borrowed = None;
            tx.instant();
            return;
        }
        return give_back(s, tx);
    }
    tx.wake_after_key(crate::wakes::CARD_PRESS, std::time::Duration::from_millis(30));
}

/// With no card to have them, the keys are the page's.
fn settle_keys(s: &mut State, tx: &mut Tx) {
    if !card_open(s) {
        give_back(s, tx);
    }
}

/// Its window has the keys, or has lost them. It keeps them only where the person put them: macOS
/// also gives them to it by itself, when another window goes away, and at any press on it. Such a
/// press is let finish: Rune drops one whose window loses the keys under it.
pub fn on_focus(s: &mut State, focused: bool, tx: &mut Tx) {
    let theirs = std::mem::take(&mut s.pills.asked_keys) | s.pills.wants_keys | (focused && std::mem::take(&mut s.pills.away));
    if focused && theirs && card_open(s) {
        (s.pills.keys, s.pills.wants_keys) = (true, false);
        if let Some(k) = front_mut(s) {
            k.typed.focused = true;
        }
        tx.focus(FIELD, false);
    } else if focused && (s.engine.button_held() || s.engine.pressed_ago().is_some_and(|ago| ago < CLICK_SECS)) {
        s.pills.borrowed = Some(now(s, tx));
        tx.wake_after(std::time::Duration::ZERO);
    } else if focused {
        s.pills.keys = true;
        give_back(s, tx);
    } else {
        if s.pills.keys {
            s.pills.had_keys = Some(now(s, tx));
            s.pills.away = !s.engine.app_active();
        }
        (s.pills.keys, s.pills.borrowed) = (false, None);
        for k in s.pills.by_space.values_mut() {
            k.typed.focused = false;
        }
        tx.blur();
    }
    tx.instant();
}

/// A page has just taken the keys. True when the card gets them back: Chromium focused the page by
/// itself (it was loading, or was just shown) in the middle of what the person was typing.
pub fn page_took_keys(s: &mut State, tx: &mut Tx) -> bool {
    let now = now(s, tx);
    let had = s.pills.keys || s.pills.had_keys.is_some_and(|at| now - at < CLICK_SECS);
    // The press that opened the card, or was on its field, is not one on the page.
    let clicked = s.engine.pressed_ago().is_some_and(|ago| ago < CLICK_SECS && now - ago > s.pills.took_keys);
    let loading = s.b.active_tab().is_some_and(|t| t.loading);
    if !had || clicked || !card_open(s) || !(loading || now - s.pills.took_keys < GRAB_SECS) {
        s.pills.had_keys = None;
        if s.pills.keys {
            if s.bar_inline {
                tx.blur();
            }
            lost_keys(s);
            tx.instant();
        }
        return false;
    }
    let since = s.pills.took_keys;
    take_keys(s, tx);
    // Not a new start: a page that goes on taking them gets them in the end.
    s.pills.took_keys = since;
    tx.wake_after(std::time::Duration::ZERO);
    true
}

/// Its window can be given the keys the person asked for, and has not been.
pub fn asks_for_keys(s: &mut State) -> bool {
    let asks = card_open(s) && std::mem::take(&mut s.pills.wants_keys);
    s.pills.asked_keys |= asks;
    asks
}

/// Something of Lointain's own takes the keys (the bar): they are not a page's to have taken.
pub fn leave_keys(s: &mut State) {
    lost_keys(s);
    s.pills.had_keys = None;
}

/// The ending has been in front of the person long enough to be closed on purpose.
fn read(s: &State, space: SpaceId) -> bool {
    let now = s.agent_rows.now_ms;
    s.pills.by_space.get(&space).is_some_and(|k| k.over_ms.is_some_and(|at| now >= at + ANSWER_GUARD_MS))
}

/// Makes the card one line, and gives the keys back to the page. What was typed stays on its field.
pub fn shrink(s: &mut State, tx: &mut Tx) {
    shrink_now(s);
    settle_keys(s, tx);
    tx.animated();
}

pub(crate) fn shrink_now(s: &mut State) {
    let Some((_, phase, _)) = here(s) else { return };
    let seen = phase.over() && read(s, s.b.active_space);
    if let Some(k) = front_mut(s) {
        k.pill.shrink(phase);
        k.read |= seen;
    }
}

/// Done with an ending: its folder goes with it.
fn close(s: &mut State, tx: &mut Tx) {
    close_now(s);
    settle_keys(s, tx);
    tx.animated();
}

fn close_now(s: &mut State) {
    // An ending that came up under a press meant for something else stays.
    if let Some((fid, phase, _)) = here(s).filter(|(_, p, _)| p.over() && read(s, s.b.active_space))
        && let Some(k) = front_mut(s)
    {
        k.pill.close(phase);
        clear_away(s, fid);
    }
}

/// For scenes: the runs a frame would have taken in.
pub(crate) fn scene_met(s: &mut State) {
    take_in(s);
    choose_front(s);
}

/// For scenes: the card is open with the keys, as ⌥↵ leaves it.
pub(crate) fn scene_card(s: &mut State) {
    wanted_open(s);
    (s.pills.keys, s.pills.wants_keys) = (true, true);
    if let Some(k) = front_mut(s) {
        k.typed.focused = true;
    }
}

/// For scenes: a message waiting to be sent.
pub(crate) fn scene_draft(s: &mut State, words: &str) {
    if let Some(k) = front_mut(s) {
        k.write(words);
        typed_for(s);
    }
}

/// For scenes: row `i` of the card is chosen.
pub(crate) fn scene_chosen(s: &mut State, i: usize) {
    let phase = here(s).map(|h| h.1);
    if let Some(k) = front_mut(s) {
        (k.sel, k.was) = (i, phase);
    }
}

/// For scenes: the answer was read, and closed.
pub(crate) fn scene_closed(s: &mut State) {
    s.agent_rows.now_ms = s.agent_rows.now_ms.max(ANSWER_GUARD_MS);
    if let Some(k) = front_mut(s) {
        k.over_ms = Some(0);
    }
    close_now(s);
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
        k.pill = Pill::opened();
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

/// The card's rows, top to bottom.
pub fn rows(s: &State) -> Vec<CardRow> {
    let Some((fid, phase, _)) = here(s) else { return vec![] };
    match phase {
        Phase::Asks(id) => {
            let last = s.runs.log(fid).and_then(|l| l.last).map(|(_, tab, _)| tab).filter(|t| s.b.tab(*t).is_some());
            [CardRow::Answer(id, true), CardRow::Answer(id, false)].into_iter().chain(last.map(CardRow::Tab)).collect()
        }
        _ => vec![],
    }
}

fn run_row(s: &mut State, r: CardRow, tx: &mut Tx) {
    match r {
        CardRow::Answer(id, yes) => {
            let Some((fid, ..)) = here(s) else { return };
            agent_rows::answer(s, fid, id, yes, now(s, tx));
            settle_keys(s, tx);
        }
        // To look at beside the card, which stays: the keys go with the person.
        CardRow::Tab(id) => {
            s.select(id);
            give_back(s, tx);
        }
    }
    tx.animated();
}

/// Settles what the words on the card's field are for, as they are typed. A question's answer is
/// one begun with the question in front of the person: words begun before it came up go on being
/// an addition.
fn typed_for(s: &mut State) {
    let at = here(s);
    let could_read = |s: &State, fid, id| front(s).is_some_and(|k| k.opened_on == Some(id)) || s.agent_rows.desk.on(fid).is_some_and(|q| q.armed(s.agent_rows.now_ms));
    let id = at.and_then(|(fid, p, _)| if let Phase::Asks(id) = p { Some((id, could_read(s, fid, id))) } else { None });
    let Some(k) = front_mut(s) else { return };
    let began = k.typed_len == 0;
    k.typed_len = k.typed.text.len();
    // What is typed now is the choice.
    k.sel = usize::MAX;
    match id {
        None => k.answers = None,
        Some((id, could_read)) if began => k.answers = could_read.then_some(id),
        Some(_) => {}
    }
}

/// The words typed on the card: they join the task while it works, answer its question when they
/// were typed for it, or ask it something more once it is over.
fn send(s: &mut State, tx: &mut Tx) {
    let words = typed(s).trim().to_string();
    let Some((fid, phase, _)) = here(s) else { return };
    if words.is_empty() || folder(s, fid).is_none_or(from_outside) {
        return;
    }
    let answers = front(s).and_then(|k| k.answers);
    let sent = match phase {
        Phase::Works => agent_task::add(s, fid, &words),
        // Too soon to have read it: the words stay where they are, and Return works in a moment.
        Phase::Asks(id) if answers == Some(id) => agent_rows::answer_words(s, fid, id, &words, now(s, tx)),
        // Typed before the question came up.
        Phase::Asks(_) => agent_task::add(s, fid, &words) && {
            s.notify("Added. Your agent still waits for your answer");
            true
        },
        // The answer to it comes on the card it was asked on.
        Phase::Answered | Phase::Failed => agent_task::follow(s, fid, &words, now(s, tx)) && {
            if let Some(k) = front_mut(s) {
                k.pill = Pill::opened();
            }
            true
        },
    };
    if sent {
        // The keys stay in the field: one more thing to add is typed right after.
        if let Some(k) = front_mut(s) {
            k.write("");
            k.sel = usize::MAX;
            k.answers = None;
        }
        settle_keys(s, tx);
    }
    tx.animated();
}

fn press(s: &mut State, fid: FolderId, act: Act, tx: &mut Tx) {
    agent_rows::press(s, fid, act, tx);
    type_on(s, tx);
    settle_keys(s, tx);
}

// ---- Where it is --------------------------------------------------------------------------------

fn place(s: &State) -> Place {
    s.pills.place.unwrap_or(Place::foot(crate::toast::BOTTOM_INSET))
}

/// The page it is over, in the browser window's points: the one it is placed on live.
fn page(s: &State) -> [f32; 4] {
    if s.bar_inline { page_area(s, crate::WINDOW) } else { crate::card_rect(s, s.slot.unwrap_or([0.0, 0.0, crate::WINDOW.0, crate::WINDOW.1])) }
}

/// The hand on the pill's line, or on the card's head: it goes where the pointer does, and stays
/// where it is let go, over every page of every Space.
fn moved(s: &mut State, d: &mut rune::Drag, tx: &mut Tx) {
    // Live, by the pointer on screen: the window it is in moves under it.
    let at = s.engine.pointer().filter(|_| !s.bar_inline).unwrap_or(d.window_point());
    match d.phase {
        rune::Phase::Down => {
            let on = page(s);
            s.pills.held = s.pills.face.map(|(.., size)| Held { from: at, rect: place(s).rect(size, on), place: s.pills.place, moved: false, keys: has_keys(s) });
            tx.live_only();
        }
        rune::Phase::Move => {
            let Some(held) = s.pills.held else { return };
            let by = [at[0] - held.from[0], at[1] - held.from[1]];
            if !held.moved && by[0].abs().max(by[1].abs()) < DRAG_FROM {
                return tx.live_only();
            }
            let ([x, y, w, h], on) = (held.rect, page(s));
            s.pills.held = Some(Held { moved: true, ..held });
            let to = agent_place::within([x + by[0], y + by[1], w, h], on);
            // The card is made small into its own corner, the one nearest to the page's edges.
            s.pills.place = Some(if card_open(s) { place(s).moved_to(to, on) } else { Place::of(to, on) });
            crate::place_agent(s, tx);
            tx.instant();
        }
        rune::Phase::Up => {
            let Some(held) = s.pills.held.take() else { return };
            if held.keys && card_open(s) {
                take_keys(s, tx);
            }
            if !held.moved {
                return;
            }
            if d.cancelled() {
                s.pills.place = held.place;
                crate::place_agent(s, tx);
            } else if let (Some(place), Some(saver)) = (s.pills.place, &s.saver) {
                saver.save_agent_place(place);
            }
            tx.instant();
        }
    }
}

/// `e` is what it is moved by.
fn handle(e: El) -> El {
    e.on_drag(moved)
}

// ---- The frame loop -----------------------------------------------------------------------------

/// Every frame. With no agent in any Space it does nothing.
pub fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    if !s.bar_inline {
        s.pills.clock = Some((clock, std::time::Instant::now()));
    }
    settle_borrowed(s, clock, tx);
    if s.pills.by_space.is_empty() && s.pills.key == AgentKey::Page && s.runs.is_empty() {
        return false;
    }
    let mut changed = take_in(s);
    let now = s.agent_rows.now_ms.max(agent_rows::ms(clock));
    // A pill never outlives its folder, nor follows it to another Space.
    if s.pills.by_space.iter().any(|(sp, k)| s.b.folder_space(k.fid) != Some(*sp) || phase(s, k.fid).is_none()) {
        let gone: Vec<SpaceId> = s.pills.by_space.iter().filter(|(sp, k)| s.b.folder_space(k.fid) != Some(**sp) || phase(s, k.fid).is_none()).map(|(sp, _)| *sp).collect();
        for sp in gone {
            s.pills.by_space.remove(&sp);
            changed = true;
        }
    }
    let mut i = 0;
    while i < s.pills.behind.len() {
        let keep = {
            let k = &s.pills.behind[i];
            phase(s, k.fid).is_some_and(|p| k.pill.shape(p) != Shape::Hidden)
        };
        if keep {
            i += 1;
        } else {
            s.pills.behind.remove(i);
        }
    }
    changed |= choose_front(s);
    if !s.pills.drafts.is_empty() {
        s.pills.drafts.retain(|fid, _| s.b.folder_space(*fid).is_some());
    }
    if s.bar_inline {
        // In the browser's own window, what has the keys is Rune's to say.
        // A press on one of its buttons is not a wish to type.
        let on = tx.focused() == Some(FIELD) || (s.pills.keys && (tx.focus_within(CARD) || (s.pills.under && tx.focused().is_none())));
        changed |= s.pills.keys != (on || s.pills.wants_keys);
        if s.pills.keys && !on && !s.pills.wants_keys {
            s.pills.had_keys = Some(clock);
        }
        s.pills.keys = on || s.pills.wants_keys;
        if on {
            s.pills.wants_keys = false;
        } else if s.pills.wants_keys {
            tx.focus_when_shown(FIELD, false);
        }
    }
    let mut cur = here(s);
    if !cur.is_some_and(|(.., shape)| shape == Shape::Card) {
        give_back(s, tx);
    }
    // An ending counts as in front of the person from when it is on screen.
    let over = cur.filter(|(_, p, _)| p.over()).map(|_| s.b.active_space);
    for (sp, k) in &mut s.pills.by_space {
        k.over_ms = (over == Some(*sp)).then(|| k.over_ms.unwrap_or(now));
    }
    if over.is_some() {
        s.agent_rows.now_ms = now;
    }
    // What the card's rows are changed under the person's hand: nothing stays chosen.
    let is = cur.map(|h| h.1);
    if let Some(k) = front_mut(s).filter(|k| is.is_some() && k.was != is) {
        if k.was.is_some() {
            (k.answers, k.sel) = (None, usize::MAX);
        }
        k.was = is;
        changed = true;
    }
    if agent_task::start_next(s, clock) {
        changed = true;
        cur = here(s);
    }
    if let Some((g, (.., to))) = s.pills.from.as_mut().zip(s.pills.face) {
        // The next shape starts from there.
        g.at = g.size(to, clock);
    }
    if s.pills.between.is_some_and(|b| clock >= b.1) {
        s.pills.between = None;
        changed = true;
    }
    if s.pills.from.is_some_and(|g| clock >= g.until) {
        s.pills.from = None;
        changed = true;
    }
    // Off the page (closed, or another Space), there is nothing to grow from.
    if s.pills.face.is_some() && cur.is_none() {
        s.pills.face = None;
    }
    let drawn = cur.map(|(f, _, shape)| (f, shape));
    if s.pills.drawn != drawn {
        let was = std::mem::replace(&mut s.pills.drawn, drawn);
        s.pills.measured = None;
        // The same run in its other shape, not by a key: what a press was meant for has moved.
        if !std::mem::take(&mut s.pills.by_key) && was.zip(drawn).is_some_and(|((a, _), (b, _))| a == b) {
            s.pills.settles = Some(clock + SETTLE_SECS);
            s.pills.changed = Some(clock);
        }
        changed = true;
    }
    s.pills.by_key = false;
    if let Some(until) = s.pills.settles {
        let until = if until.is_nan() { clock + SETTLE_SECS } else { until };
        if clock >= until {
            s.pills.settles = None;
            changed = true;
        } else {
            s.pills.settles = Some(until);
            tx.wake_after(std::time::Duration::from_secs_f64(until - clock));
        }
    }
    sync_key(s, cur);
    changed
}

/// Tells the engine whose ⌥↵ is, when that changed.
fn sync_key(s: &mut State, cur: Option<(FolderId, Phase, Shape)>) {
    let key = match cur {
        None => AgentKey::Page,
        Some((_, Phase::Works, _)) => AgentKey::PageFirst,
        // Until it can have been seen, the key is still for the page.
        Some((fid, Phase::Asks(_), Shape::Card)) if s.agent_rows.desk.on(fid).is_none_or(|q| !q.armed(s.agent_rows.now_ms)) => AgentKey::PageFirst,
        Some(_) => AgentKey::Ours,
    };
    if key != s.pills.key {
        s.pills.key = key;
        s.engine.host(Host::PageKeys(s.keymap().page_table_for(key)));
    }
}

/// Where its window goes, in the browser window's own points.
pub fn overlay_rect(s: &State, card: [f32; 4]) -> Option<[f64; 4]> {
    let (fid, _, shape) = here(s)?;
    let at = |size: [f32; 2]| place(s).rect([size[0].min(card[2]), size[1].min(card[3])], card);
    // Until it is laid out once, room enough for it to find its own size.
    let [x, y, w, h] = at(s.pills.measured.unwrap_or([width(s, shape, card[2]), if shape == Shape::Pill { pill_h(s) } else { 220.0 }]));
    // On its way from the other shape, room for both.
    let other = before(s, fid, shape).map(|b| b.2).or(s.pills.between.map(|b| b.0));
    let Some([bx, by, bw, bh]) = other.map(at) else { return Some([x, y, w, h].map(f64::from)) };
    let (left, top) = (x.min(bx), y.min(by));
    Some([left, top, (x + w).max(bx + bw) - left, (y + h).max(by + bh) - top].map(f64::from))
}

fn width(s: &State, shape: Shape, card_w: f32) -> f32 {
    let room = card_w - 2.0 * crate::toast::SIDE_MARGIN;
    match shape {
        // On a small page the card is narrower too: it stays open beside what is read there.
        Shape::Card => (card_w * 0.55).clamp(340.0, s.theme.tall(CARD_W)).min(room).max(260.0),
        _ => room.clamp(200.0, PILL_W),
    }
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
        // What would go is the agent's doing, never the page's words: it is shown as it would be sent.
        (true, sent) if q.sends => {
            let sent = sent.as_ref().map(|d| format!("This would be sent: {d}\n")).unwrap_or_default();
            (q.text.clone(), sent + "It may hold something your agent read on another page. Nothing is sent until you say so.")
        }
        (true, price) => {
            let price = price.as_ref().map(|p| format!("The page says {p}. ")).unwrap_or_default();
            (q.text.clone(), price + &known().unwrap_or_else(|| "Nothing is pressed until you say so.".into()))
        }
        (false, Some(d)) => (format!("“{}”", q.text), format!("“{d}”")),
        (false, None) => (format!("“{}”", q.text), "Your answer goes to your agent only.".into()),
    })
}

// ---- Drawing ------------------------------------------------------------------------------------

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

/// How many other agents are at work in this Space (when the front one works).
fn others_count(s: &State, phase: Phase) -> usize {
    if phase != Phase::Works || s.pills.behind.is_empty() {
        return 0;
    }
    let space = s.b.active_space;
    s.pills.behind.iter().filter(|k| s.b.folder_space(k.fid) == Some(space) && need(s, k) > 0).count()
}

/// How many other agents are at work in this Space, and a press to see the next one. Only while
/// the one shown works: whatever needs the person is in front, and has the others after it.
fn others(l: &Look, n: usize) -> Option<El> {
    (n > 0).then(|| ui_pill::more(l, n, once_ready(next_agent)))
}

/// Shows the next agent at work in this Space, in turn.
fn next_agent(s: &mut State, tx: &mut Tx) {
    let space = s.b.active_space;
    let next = s.pills.behind.iter().find(|k| s.b.folder_space(k.fid) == Some(space) && need(s, k) > 0).map(|k| k.fid);
    if let Some(fid) = next {
        // It is as the last one was, one line or the card, and that one is out of its way.
        let was = s.pills.by_space.get_mut(&space).map(|k| {
            let was = k.pill;
            k.pill.shrink(Phase::Works);
            was
        });
        s.pills.bring_forward(space, fid);
        if let Some((k, was)) = s.pills.by_space.get_mut(&space).zip(was) {
            (k.pill, k.sel) = (was, usize::MAX);
        }
        if s.pills.keys {
            take_keys(s, tx);
        }
        tx.animated();
    }
}

/// What waits for this task to be over, and a cross to drop it.
fn next_line(s: &State, l: &Look, when: &str) -> Option<El> {
    let next = s.pills.next.get(&s.b.active_space).filter(|q| !q.is_empty())?;
    let more = if next.len() > 1 { format!(" and {} more", next.len() - 1) } else { String::new() };
    let line = text(format!("{when}: “{}”{more}", next[0])).key("agent-next").font(l.font(Text::Body, 440.0)).color(ui_pill::colors(l).muted).truncate().min_w(0.0).shrink_by(1.0);
    let drop = IconButton::new(l, &icons::CLOSE, "Do not do this next").small().press(once_ready(|s, tx| {
        let space = s.b.active_space;
        if let Some(q) = s.pills.next.get_mut(&space) {
            q.pop_front();
        }
        tx.animated();
    })).key("agent-next-drop");
    Some(row().w_full().gap(4.0).center_y().child(line).child(drop))
}

fn stop_run(fid: FolderId) -> impl Fn(&mut State, &mut Tx) {
    once_ready(move |s, tx| {
        if s.pills.changed.is_some_and(|at| now(s, tx) - at < STOP_SECS) {
            return type_on(s, tx);
        }
        press(s, fid, Act::Stop, tx)
    })
}

/// Whether `ending(f).1` is true (zero allocation).
fn ending_copyable(f: &Folder) -> bool {
    f.task.is_some() || f.owner.as_ref().is_some_and(|o| o.result.is_some())
}

/// Scrollable body height inside the card, leaving room for head and input.
fn card_room(page_h: f32) -> f32 {
    (page_h * TALLEST).min(page_h - 2.0 * crate::toast::BOTTOM_INSET - 96.0).clamp(90.0, 400.0)
}

/// Everything `head` draws from, hashed directly as its memo key (single source of truth).
#[derive(Hash)]
struct HeadInputs<'a> {
    look: u64,
    control_radius: u32,
    fid: FolderId,
    phase: Phase,
    w_bits: u32,
    agent_name: &'a str,
    asked: &'a str,
    time_secs: Option<u64>,
    outside: bool,
    copyable: bool,
    more_n: usize,
    grabbing: bool,
    plant: u64,
}

impl<'a> HeadInputs<'a> {
    fn of(s: &'a State, l: &Look, f: &'a Folder, phase: Phase, w: f32) -> Self {
        let fid = f.id;
        Self {
            look: l.fingerprint(),
            control_radius: s.theme.radius.control.to_bits(),
            fid,
            phase,
            w_bits: w.to_bits(),
            agent_name: f.owner.as_ref().map_or(NAME, |o| o.agent.as_str()),
            asked: f.task.as_ref().map_or(f.name.as_str(), |t| t.words.as_str()),
            time_secs: f.agent_running().then(|| s.runs.log(fid).map(|log| (s.agent_rows.now_ms as i64 - log.started_ms).max(0) as u64 / 1000)).flatten(),
            outside: from_outside(f),
            copyable: phase == Phase::Answered && ending_copyable(f),
            more_n: others_count(s, phase),
            grabbing: s.pills.held.is_some_and(|h| h.moved),
            plant: memo_plant(),
        }
    }
}

/// The mark, what was asked, and the ways out. The card is moved by it.
fn head(l: &Look, card: AgentCard, inp: &HeadInputs<'_>) -> El {
    rune::memo("agent-head", inp, || {
        count_view_build();
        handle(head_of(l, card, inp))
            .cursor(if inp.grabbing { rune::Cursor::Grabbing } else { rune::Cursor::Grab })
    })
}

fn head_of(l: &Look, card: AgentCard, inp: &HeadInputs<'_>) -> El {
    let fid = inp.fid;
    let time = inp.time_secs.map(|secs| lointain_core::agent_row::elapsed(secs * 1000));
    let button = match inp.phase {
        Phase::Works if inp.outside => Some(card.stop(stop_run(fid))),
        Phase::Answered if inp.copyable => Some(card.copy(once_ready(move |s: &mut State, tx: &mut Tx| press(s, fid, Act::Copy, tx)))),
        _ => None,
    };
    let ends = [ui_pill::shrink(l, once_ready(shrink))].into_iter().chain(inp.phase.over().then(|| ui_pill::close(l, once_ready(close))));
    card.head(el().size(18.0, 18.0).shrink_by(0.0), inp.asked, time.as_deref(), others(l, inp.more_n).into_iter().chain(button).chain(ends))
}

/// The head as it goes up out of the box that closes.
fn head_left(s: &State, l: &Look, f: &Folder, phase: Phase, w: f32) -> El {
    head_of(l, AgentCard::new(l, phase, w), &HeadInputs::of(s, l, f, phase, w))
}

/// The answer: its sentence, then the rest of it.
fn answer(l: &Look, card: AgentCard, f: &Folder, first: First) -> El {
    let sentence = ending(f).0;
    let all = f.task.as_deref().filter(|t| t.has_more()).map(agent_task::answer_text);
    let rest = all.as_deref().map(|all| all.trim_start().strip_prefix(&sentence).map_or(all, str::trim_start));
    card.answer(first.of(l, card.sentence(sentence.clone())), rest)
}

/// Why it has no answer, and what to do about it.
fn failure(s: &State, l: &Look, card: AgentCard, f: &Folder) -> El {
    let fid = f.id;
    let Some((task, outcome)) = f.task.as_deref().zip(agent_rows::unanswered(f)) else { return el() };
    let detail = task.detail.as_deref().filter(|_| matches!(outcome, Outcome::Failed | Outcome::PlanLimit | Outcome::Crashed));
    let buttons = agent_rows::fixes(s, f).into_iter().enumerate().map(|(i, act)| {
        Button::new(l, act.words()).primary_if(i == 0).press(once_ready(move |s: &mut State, tx: &mut Tx| press(s, fid, act, tx))).key(format!("agent-{}", act.name()))
    });
    card.failed(&what_happened(outcome, agent_task::ran(f), s.tasks.here.len() > 1), next_step(outcome, agent_task::ran(f)), detail, buttons)
}

/// The shape `is` is about to take the place of: not laid out yet, it is drawn at that one's size.
fn takes_over(s: &State, fid: FolderId, is: Shape) -> Option<Before> {
    s.pills.face.filter(|(f, was, _)| *f == fid && *was != is)
}

/// The shape `is` grows or shrinks from, until it has.
fn before(s: &State, fid: FolderId, is: Shape) -> Option<Before> {
    takes_over(s, fid, is).or(s.pills.from.map(|g| g.was).filter(|(f, was, _)| *f == fid && *was != is))
}

/// The size to set off from in the place of `was`: the one on screen.
fn start_of(s: &State, was: Before) -> [f32; 2] {
    s.pills.from.map_or(was.2, |g| g.at)
}

/// How much of its way the box still has in front of it when it sets off in the place of `was`:
/// all of it, or less when it turns back before `was` had come to its size.
fn left_of(s: &State, was: Before) -> f32 {
    let Some(g) = s.pills.from.filter(|g| (was.2[1] - g.was.2[1]).abs() > 1.0) else { return 1.0 };
    ((g.at[1] - g.was.2[1]) / (was.2[1] - g.was.2[1])).clamp(0.0, 1.0)
}

/// What a press goes to while the pill closes over the card: the place it will rest, not its line
/// that rides there. Beside that, the page is the page's again.
fn resting(s: &State, fid: FolderId, shape: Shape, reduced_motion: bool) -> Option<El> {
    before(s, fid, shape).filter(|_| shape == Shape::Pill && !reduced_motion)?;
    let [w, h] = s.pills.measured?;
    Some(handle(el().key("agent-rest").size(w, h).cursor(rune::Cursor::Pointer).on_press(pressed)))
}

/// `inside`, in the box that stands for the agent (`shell` gives it its look). A shape that takes
/// the other's place is first drawn at the other's size, then let go to its own: the box grows or
/// shrinks from the edge it is held to. The agent's mark and its line ride the upper edge, and
/// what is under them is uncovered, or cut away.
fn grow(s: &State, l: &Look, inside: El, fid: FolderId, is: Shape, reduced_motion: bool) -> El {
    let was = before(s, fid, is).filter(|_| !reduced_motion);
    let start = takes_over(s, fid, is).filter(|_| !reduced_motion).map(|b| start_of(s, b));
    let inside = el().key(if is == Shape::Card { "agent-face-card" } else { "agent-face-pill" }).shrink_by(0.0).child(inside).on_layout_tx(move |s: &mut State, r: [f32; 4], tx: &mut Tx| {
        let size = [r[2].ceil(), r[3].ceil()];
        if s.pills.face == Some((fid, is, size)) && s.pills.measured.is_some() {
            return tx.live_only();
        }
        if let Some(was) = takes_over(s, fid, is) {
            let start = start_of(s, was);
            s.pills.from = Some(Growing { was, start, at: start, until: now(s, tx) + GROW_SECS });
            tx.wake_after(std::time::Duration::from_secs_f64(GROW_SECS));
        }
        if let Some((.., old)) = s.pills.face.filter(|&(f, was, old)| f == fid && was == is && old != size) {
            let until = now(s, tx) + GROW_SECS;
            let most = s.pills.between.map_or(old, |b| [b.0[0].max(old[0]), b.0[1].max(old[1])]);
            s.pills.between = Some(([most[0].max(size[0]), most[1].max(size[1])], until));
            tx.wake_after(std::time::Duration::from_secs_f64(GROW_SECS));
        }
        s.pills.face = Some((fid, is, size));
        if is == Shape::Pill && phase(s, fid) == Some(Phase::Works) {
            let was = s.pills.room.filter(|r| r.0 == fid).map_or(s.theme.tall(ROOM[0]), |r| r.1);
            let needs = ROOM.map(|w| s.theme.tall(w)).into_iter().find(|w| *w >= size[0]).unwrap_or(PILL_W);
            s.pills.room = Some((fid, was.max(needs)));
        }
        if size[1] >= pill_h(s) {
            s.pills.risen = Some(fid);
            s.pills.measured = Some(size);
        }
        tx.animated();
    });
    // The card and the pill say the same words, a line apart: each comes with its own on the
    // other's, and moves the rest of the way as the box does.
    let down = takes_over(s, fid, is).filter(|_| start.is_some()).map_or(0.0, |was| ui_pill::line_down(l) * left_of(s, was));
    let inside = inside.offset(0.0, if is == Shape::Card { -down } else { down }).offset_motion(GROW);
    let sized = |e: El| match start {
        Some([w, h]) => e.size(w, h),
        None => e,
    };
    let mut held = sized(col()).key("agent-held").items_start().child_exit(Transition::none());
    if let Some((_, _, [w, h])) = was {
        // At rest nothing is cut, and the box is not clipped.
        held = held.clip_rounded(RADIUS);
        if is == Shape::Pill {
            held = held.inert();
            if let Some(rest) = rest_of(s, l, fid, w, start.is_none()) {
                held = held.child(col().key("agent-cut").inert().absolute(0.0, HEAD_H).size(w, h).child(rest));
            }
            if let Some((f, phase)) = folder(s, fid).zip(phase(s, fid)) {
                let up = down - ui_pill::line_down(l);
                held = held.child(col().key("agent-cut-head").inert().absolute(0.0, 0.0).w(w).offset(0.0, up).offset_motion(GROW).child(head_left(s, l, f, phase, w)));
            }
        }
    }
    let ([x, y], size) = if (is == Shape::Card) == start.is_none() { ui_pill::MARK_ON_CARD } else { ui_pill::MARK_ON_PILL };
    let name = folder(s, fid).and_then(|f| f.owner.as_ref()).map_or(NAME, |o| o.agent.as_str());
    let mark = el().key("agent-mark").inert().absolute(x - size / 2.0, y - size / 2.0).size(size, size).child(icons::agent_el(l, name, size));
    let held = held.child(inside).child(mark);
    // In the hand it is where the pointer is, not on its way there.
    let motion = !s.pills.held.is_some_and(|h| h.moved);
    let e = sized(if motion { col().motion(GROW) } else { col() }).child(held);
    let e = ui_pill::shell(l, e).label("Your agent");
    if is == Shape::Card { e.key(CARD).role("dialog") } else { e.key("agent-pill").role("status") }
}

/// The first line under the head of the card.
#[derive(Clone, Copy, PartialEq, Eq)]
enum First {
    Said,
    /// At the size it has on the pill, whose place the card takes.
    Small,
    /// Its place is kept, empty.
    Unsaid,
    /// Its place closes.
    Closing,
}

impl First {
    fn of(self, l: &Look, line: El) -> El {
        match self {
            First::Said => line,
            First::Small => ui_pill::small(l, line),
            First::Unsaid => line.opacity(0.0),
            First::Closing => line.opacity(0.0).h(0.0),
        }
    }
}

/// What the card had under its first line, drawn once more while the pill closes over it.
/// Its first line, which the pill says already, keeps its place on the first frame (`closing` off)
/// and then gives it up as the box shrinks, so what is under it does not jump.
fn rest_of(s: &State, l: &Look, fid: FolderId, w: f32, closing: bool) -> Option<El> {
    let first = if closing { First::Closing } else { First::Unsaid };
    card_rest(s, l, folder(s, fid)?, phase(s, fid)?, w, page(s)[3], first, None)
}

/// The pill rises at the page's foot when its run begins. Back from another Space, or where the
/// person put it, it is there or gone at once.
fn rise(s: &State, by: f32, reduced_motion: bool) -> Transition {
    let risen = here(s).is_some_and(|(fid, ..)| s.pills.risen == Some(fid));
    crate::toast::rise(by, reduced_motion || risen || s.pills.place.is_some())
}

/// Fingerprint of the card's scroll pane (`said` + `rows`), shared by `card_rest`, `grow` and `layer`.
fn card_scroll_hash(s: &State, l: &Look, f: &Folder, phase: Phase, w: f32, room: f32, first: First) -> u64 {
    use std::hash::{Hash, Hasher};
    let (fid, task) = (f.id, f.task.as_deref());
    let mut h = std::collections::hash_map::DefaultHasher::new();
    l.fingerprint().hash(&mut h);
    s.theme.radius.control.to_bits().hash(&mut h);
    fid.hash(&mut h);
    phase.hash(&mut h);
    w.to_bits().hash(&mut h);
    room.to_bits().hash(&mut h);
    (first as u8).hash(&mut h);
    memo_plant().hash(&mut h);
    let next_sig = s.pills.next.get(&s.b.active_space).filter(|q| !q.is_empty()).map(|q| (q[0].as_str(), q.len()));
    match phase {
        Phase::Works => {
            agent_rows::running_fingerprint(s, f).hash(&mut h);
            task.map(|t| t.added.as_slice()).hash(&mut h);
            task.is_some().then(|| agent_task::heard(s, fid)).hash(&mut h);
            next_sig.hash(&mut h);
        }
        Phase::Asks(_) => {
            front(s).map(|k| k.sel).hash(&mut h);
            if let Some(q) = s.agent_rows.desk.on(fid) {
                q.id.hash(&mut h);
                (q.ours, q.sends).hash(&mut h);
                q.text.hash(&mut h);
                q.details.as_deref().hash(&mut h);
                q.yes.hash(&mut h);
                q.no.hash(&mut h);
                q.armed(s.agent_rows.now_ms).hash(&mut h);
            }
            if let Some(log) = s.runs.log(fid) {
                log.said.as_deref().hash(&mut h);
                if let Some((_, tab_id, _)) = log.last {
                    tab_id.hash(&mut h);
                    if let Some(t) = s.b.tab(tab_id) {
                        t.title.hash(&mut h);
                        t.url.hash(&mut h);
                        s.icon(tab_id).map(|px| px.signature()).hash(&mut h);
                    }
                }
            }
        }
        Phase::Answered => {
            if let Some(t) = task {
                1u8.hash(&mut h);
                t.sentence.as_deref().hash(&mut h);
                t.has_more().hash(&mut h);
                if t.has_more() {
                    t.answer.as_deref().hash(&mut h);
                }
            } else {
                0u8.hash(&mut h);
                f.owner.as_ref().and_then(|o| o.result.as_deref()).hash(&mut h);
                f.tabs.len().hash(&mut h);
            }
            next_sig.hash(&mut h);
        }
        Phase::Failed => {
            agent_rows::unanswered(f).map(|v| std::mem::discriminant(&v)).hash(&mut h);
            task.and_then(|t| t.detail.as_deref()).hash(&mut h);
            for act in agent_rows::fixes(s, f) {
                act.name().hash(&mut h);
            }
        }
    }
    h.finish()
}

/// Whether the pill's words and the card's are the same, on one line of either: they change size
/// on the way. Longer ones are cut on the pill, and wrapped on the card.
fn short(s: &State, f: &Folder, phase: Phase) -> bool {
    let words = match phase {
        Phase::Works => agent_rows::running(s, f).map(|r| step(s, f.id, &r)),
        Phase::Answered => Some(ending(f).0),
        _ => None,
    };
    words.is_some_and(|w| (1..=34).contains(&w.chars().count()))
}

/// Builds the one-line pill face.
fn pill_face_el(s: &State, l: &Look, f: &Folder, fid: FolderId, phase: Phase, w: f32, reduced_motion: bool, large: bool) -> Option<El> {
    let run = (phase == Phase::Works).then(|| agent_rows::running(s, f)).flatten();
    let line = match (phase, &run) {
        (Phase::Works, Some(run)) => step(s, fid, run),
        (Phase::Works, None) => return None,
        (Phase::Asks(_), _) => "Needs you".into(),
        _ => Some(ending(f).0).filter(|t| !t.is_empty()).unwrap_or_else(|| f.name.clone()),
    };
    let time = run.as_ref().filter(|_| phase == Phase::Works).map(|r| r.time.as_str());
    let more_n = others_count(s, phase);
    let hint = s.keymap().hint("agent.open");
    let room = if phase == Phase::Works { s.pills.room.filter(|r| r.0 == fid).map_or(s.theme.tall(ROOM[0]), |r| r.1) } else { 0.0 };
    let ends = others(l, more_n).into_iter().chain(phase.over().then(|| ui_pill::close(l, once_ready(close))));
    let m = el().size(17.0, 17.0).shrink_by(0.0).cursor(rune::Cursor::Grab);
    Some(handle(AgentPill::new(l, m, line.as_str()).time(time).keys(&hint).waits(matches!(phase, Phase::Asks(_))).shines(phase == Phase::Works && !reduced_motion).large(large).buttons(ends).width(w).room(room).face()).on_press(pressed))
}

/// Precomputed inner memo inputs passed from `layer` into `floating` so a miss hashes each part once.
struct CardInputs<'a> {
    head: HeadInputs<'a>,
    scroll_hash: u64,
}

/// The pill or the card, over the page.
fn floating(s: &State, l: &Look, on: [f32; 4], inline: bool, reduced_motion: bool, pre: Option<&CardInputs<'_>>) -> Option<El> {
    let (fid, phase, shape) = here(s)?;
    let f = folder(s, fid)?;
    let w = width(s, shape, on[2]);
    // The first frame in the place of the other shape.
    let arrives = !reduced_motion && takes_over(s, fid, shape).is_some_and(|was| left_of(s, was) > 0.5);
    let first = if arrives && short(s, f, phase) { First::Small } else { First::Said };
    let body = if shape == Shape::Pill {
        pill_face_el(s, l, f, fid, phase, w, reduced_motion, first == First::Small)?
    } else {
        match pre {
            Some(CardInputs { head: h_inp, scroll_hash }) => col()
                .w(w)
                .child(head(l, AgentCard::new(l, phase, w), h_inp))
                .child(card_rest(s, l, f, phase, w, on[3], first, Some(*scroll_hash))?),
            None => {
                let h_inp = HeadInputs::of(s, l, f, phase, w);
                col()
                    .w(w)
                    .child(head(l, AgentCard::new(l, phase, w), &h_inp))
                    .child(card_rest(s, l, f, phase, w, on[3], first, None)?)
            }
        }
    };
    let mut p = grow(s, l, body, fid, shape, reduced_motion);
    if inline {
        // The window has the Mac's own shadow.
        p = ui_pill::lifted(l, p, shape == Shape::Card);
    }
    // A press beside its buttons is not the page's, and typing goes on after it.
    let p = p.on_press(type_on).on_hover_change(|s: &mut State, on: bool, tx: &mut Tx| {
        s.pills.under = on;
        tx.live_only();
    });
    let p = p.on_selection_change(|s: &mut State, change: &rune::SelectionChange, tx: &mut Tx| {
        s.pills.picked = change.selection().map(|t| t.text().to_string()).filter(|t| !t.is_empty());
        tx.live_only();
    });
    Some(p.instant_entrances())
}

/// `inside` of `size` where the person put it on the page `on`, in a layer as large as the page
/// whose corner is at `at`. It is held to the edges its place is held to, so it needs no size of
/// its own to be right, and what grows in it grows away from them.
fn laid(s: &State, inside: El, size: [f32; 2], on: [f32; 4], at: [f32; 2]) -> El {
    let to = place(s);
    let [x, y, w, h] = to.rect(size, on);
    let (left, top) = (x - on[0], y - on[1]);
    let (right, bottom) = (on[2] - left - w, on[3] - top - h);
    // The window's corner moves at once, so this does: eased, the box left its place and came back.
    let c = col().absolute(0.0, 0.0).offset(at[0], at[1]).offset_motion(rune::Anim::INSTANT).size(on[2], on[3]).child_exit(Transition::none()).child(inside);
    let c = match to.across {
        Across::Left => c.items_start().pl(left),
        Across::Right => c.items_end().pr(right),
        Across::Middle if left > right => c.items_center().pl(left - right),
        Across::Middle => c.items_center().pr(right - left),
    };
    match to.down {
        Down::Top => c.justify_start().pt(top),
        Down::Bottom => c.justify_end().pb(bottom),
    }
}

/// The box and what catches a press while it closes, on the page `on` whose corner is at `at`.
fn layer(s: &State, l: &Look, on: [f32; 4], at: [f32; 2], inline: bool, up: f32, reduced_motion: bool) -> Option<El> {
    let (fid, phase, shape) = here(s)?;
    // The size it is drawn at: the other shape's as it takes its place, or its own, last laid out.
    let own = s.pills.face.filter(|(f, is, _)| (*f, *is) == (fid, shape)).map(|f| f.2).or(s.pills.measured).unwrap_or([width(s, shape, on[2]), pill_h(s)]);
    let was_transition = before(s, fid, shape).filter(|_| !reduced_motion);
    if was_transition.is_none() {
        let f = folder(s, fid)?;
        let w = width(s, shape, on[2]);
        let motion = !s.pills.held.is_some_and(|h| h.moved);
        let to = place(s);
        let risen = s.pills.risen == Some(fid);
        let layout_ver = (
            (inline, motion, memo_plant()),
            (on.map(f32::to_bits), at.map(f32::to_bits), own.map(f32::to_bits), up.to_bits()),
            (reduced_motion, risen, s.pills.place.is_some()),
            (to.across as u8, to.x.to_bits(), to.down as u8, to.y.to_bits()),
        );
        if shape == Shape::Pill {
            // Pill is one line with a 1s clock; draw directly without memo-store overhead on ticks.
            let p = floating(s, l, on, inline, reduced_motion, None)?;
            return Some(el().key("agent-layer").transition(rise(s, up, reduced_motion)).w_full().h_full().child(laid(s, p, own, on, at).key("agent-laid").transition(Transition::none())));
        }
        let h_inp = HeadInputs::of(s, l, f, phase, w);
        let scroll_h = card_scroll_hash(s, l, f, phase, w, card_room(on[3]), First::Said);
        let outside = from_outside(f);
        let typed_opt = (!outside).then(|| front(s).map(|k| &k.typed)).flatten();
        let pre = CardInputs { head: h_inp, scroll_hash: scroll_h };
        let CardInputs { head: ref h_ref, scroll_hash } = pre;
        return Some(rune::memo("agent-layer", (1u8, h_ref, scroll_hash, outside, s.pills.keys, typed_opt, layout_ver), || {
            match floating(s, l, on, inline, reduced_motion, Some(&pre)) {
                Some(p) => el().transition(rise(s, up, reduced_motion)).w_full().h_full().child(laid(s, p, own, on, at).key("agent-laid").transition(Transition::none())),
                None => el(),
            }
        }));
    }
    let p = floating(s, l, on, inline, reduced_motion, None)?;
    let size = takes_over(s, fid, shape).filter(|_| !reduced_motion).map_or(own, |b| start_of(s, b));
    let all = el().key("agent-layer").transition(rise(s, up, reduced_motion)).w_full().h_full().child(laid(s, p, size, on, at).key("agent-laid").transition(Transition::none()));
    Some(match resting(s, fid, shape, reduced_motion) {
        Some(rest) => all.child(laid(s, rest, own, on, at).key("agent-rest-layer").transition(Transition::none())),
        None => all,
    })
}

/// Its own window, over the page.
pub fn overlay_view(s: &State, cx: &mut Cx<State>) -> El {
    crate::motion::still(cx);
    let reduced_motion = cx.system_reduced_motion();
    cx.reduced_motion(reduced_motion);
    let l = crate::view::look(s);
    cx.focus_ring(2.0, 1.0, l.primary);
    let root = el().w_full().h_full();
    let on = page(s);
    // The page, from the window's own corner: laid out in all of it, not in the window, which
    // follows its size. A longer line must not be cut to fit the last one.
    let Some([x, y, ..]) = s.overlays.rect(crate::Overlay::Agent).or_else(|| overlay_rect(s, on)) else { return root };
    root.children(layer(s, &l, on, [on[0] - x as f32, on[1] - y as f32], false, pill_h(s), reduced_motion))
}

/// The same inside the main window, for headless runs.
pub fn inline_layer(s: &State, cx: &Cx<State>) -> Option<El> {
    let l = crate::view::look(s);
    let on = page_area(s, cx.window_size());
    layer(s, &l, on, [on[0], on[1]], true, pill_h(s) + crate::toast::BOTTOM_INSET + s.theme.layout.gutter, cx.system_reduced_motion())
}

fn page_area(s: &State, (win_w, win_h): (f32, f32)) -> [f32; 4] {
    s.slot.unwrap_or_else(|| crate::initial_card_rect(s, (win_w, win_h)))
}

// ---- The card ---------------------------------------------------------------------------------

/// The card, under its head, over a page `page_h` tall. With its first line not `Said`, it is only to be looked at.
fn card_rest(s: &State, l: &Look, f: &Folder, phase: Phase, w: f32, page_h: f32, first: First, scroll_hash: Option<u64>) -> Option<El> {
    let (task, outside) = (f.task.as_deref(), from_outside(f));
    let (fid, pal) = (f.id, ui_pill::colors(l));
    let live = matches!(first, First::Said | First::Small);
    let card = AgentCard::new(l, phase, w).typing(s.pills.keys).unsaid(!live);

    // What the head and the field leave: more than that scrolls.
    let room = card_room(page_h);
    let scroll_version = scroll_hash.unwrap_or_else(|| card_scroll_hash(s, l, f, phase, w, room, first));
    let scroll = rune::memo("agent-scroll", scroll_version, || {
        count_view_build();
        let said: Vec<El> = match phase {
            Phase::Works => {
                let run = agent_rows::running(s, f);
                let now = run.as_ref().map(|r| first.of(l, card.sentence(step(s, fid, r)).key("agent-now").max_lines(2)));
                let added = task.and_then(|t| card.added(&t.added, agent_task::heard(s, fid)));
                now.into_iter().chain(added).chain(next_line(s, l, "Next")).collect()
            }
            Phase::Asks(_) => asked(s, fid).map(|(question, note)| card.asks(question, note)).into_iter().collect(),
            Phase::Answered => [answer(l, card, f, first)].into_iter().chain(next_line(s, l, "Next, once you close this")).collect(),
            Phase::Failed => vec![failure(s, l, card, f)],
        };
        let list = rows(s);
        let rows = list.iter().enumerate().map(|(i, r)| card_row(s, l, card, fid, &list, i, *r)).collect();
        card.scroll_pane(room, said, rows)
    });

    let blank = TextEdit::new("");
    let typed = front(s).map_or(&blank, |k| &k.typed);
    let say = if outside && live {
        // It takes no words, so there is no field: the card itself has the keys.
        let said = if matches!(phase, Phase::Asks(_)) { "Arrows choose an answer, Return gives it" } else { "Your agent takes no words here" };
        Some(el().key(FIELD).role("group").label(said).absolute(0.0, 0.0).size(1.0, 1.0).focusable(true).on_key(on_key))
    } else if outside {
        None
    } else if !live {
        let placeholder = card.prompt();
        let (words, ink) = if typed.text.is_empty() { (placeholder, pal.muted) } else { (typed.text.as_str(), pal.ink) };
        let field = text(words.to_string()).font(l.font(Text::Body, 450.0)).color(ink).truncate().grow(1.0).min_w(0.0);
        Some(card.say(field, typed, once_ready(|s, tx| {
            type_on(s, tx);
            send(s, tx);
            s.pills.changed = Some(now(s, tx));
        }), stop_run(fid)))
    } else {
        let placeholder = card.prompt();
        let field = card.field(typed, placeholder).key(FIELD).on_edit(field_of).on_input_change(|s: &mut State, tx| {
            typed_for(s);
            tx.instant();
        }).on_input_key(on_key).on_focus_change(field_pressed);
        Some(card.say(field, typed, once_ready(|s, tx| {
            type_on(s, tx);
            send(s, tx);
            // A second click on Send must not stop the work that just received it.
            s.pills.changed = Some(now(s, tx));
        }), stop_run(fid)))
    };
    Some(card.view_with(scroll, say))
}

/// The field has the keys, or has lost them. A press on it is the person's word that the card is
/// theirs, and its window asks for the keys that a panel does not take by itself.
fn field_pressed(s: &mut State, on: bool, tx: &mut Tx) {
    if on && !s.pills.keys {
        wanted_open(s);
        take_keys(s, tx);
        tx.instant();
    }
}

/// What the row is called on screen: an answer by what it says, a tab by its line.
fn row_key(list: &[CardRow], i: usize) -> String {
    match list.get(i) {
        Some(CardRow::Answer(_, true)) => "agent-yes".into(),
        Some(CardRow::Answer(_, false)) => "agent-no".into(),
        _ => format!("agent-row-{i}"),
    }
}

fn card_row(s: &State, l: &Look, card: AgentCard, fid: FolderId, list: &[CardRow], i: usize, r: CardRow) -> El {
    let on = front(s).is_some_and(|k| k.sel == i);
    let line = |title: &str, detail: &str, mark: El| card.choice(title, detail, mark, on).key(row_key(list, i));
    let out = match r {
        CardRow::Answer(id, yes) => {
            let Some(q) = s.agent_rows.desk.on(fid).filter(|q| q.id == id) else { return el() };
            let label = if yes { q.yes.clone() } else { q.no.clone() };
            // Until a press counts, they look it.
            let armed = q.armed(s.agent_rows.now_ms);
            let glyph = if yes { &icons::CHECK } else { &icons::CLOSE };
            let r = line(&label, "", icon(glyph, 14.0).color(l.muted_foreground)).label(label).opacity(if armed { 1.0 } else { 0.45 });
            if yes { r } else {
                // Another question is another pair of answers: it comes into view as new, so its own
                // wait starts.
                let r = el().key(format!("agent-asks-{}-{id}", fid.0)).w_full().child(r.on_press(once_ready(move |s: &mut State, tx: &mut Tx| run_row(s, CardRow::Answer(id, yes), tx))));
                return r.on_visible(move |s: &mut State, on: bool, tx: &mut Tx| {
                    agent_rows::buttons_in_view(s, fid, on);
                    tx.live_only();
                    tx.wake_after(std::time::Duration::ZERO);
                })
            }
        }
        CardRow::Tab(id) => {
            let Some(t) = s.b.tab(id) else { return el() };
            let detail = url::host(&t.url).unwrap_or_default();
            let title = "Look at the page first";
            line(title, &detail, crate::view::favicon(s, l, id, 16.0)).label(format!("{title}, {detail}"))
        }
    };
    out.on_press(once_ready(move |s: &mut State, tx: &mut Tx| run_row(s, r, tx)))
}

/// A key while the card has the keys and nothing on it has the caret, as after a drag over the
/// answer's words: what is typed still goes to its field, and the rest does what it does there.
pub fn key_beside(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.bar.open || !has_keys(s) || tx.focused().is_some() {
        return false;
    }
    if let Key::Text(words) = &ev.key
        && !ev.mods.cmd
        && !ev.mods.ctrl
        && here(s).and_then(|h| folder(s, h.0)).is_some_and(|f| !from_outside(f))
        && let Some(k) = front_mut(s)
    {
        k.typed.insert(words);
        typed_for(s);
        take_keys(s, tx);
        tx.instant();
        return true;
    }
    on_key(s, ev, tx)
}

/// Keys on the card. What it has no use for is the browser's (`crate::on_key`).
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(k) = front(s).filter(|k| k.typed.preedit().is_none()) else { return false };
    let (sel, empty, selected) = (k.sel, k.typed.text.is_empty(), { let (a, b) = k.typed.range(); a != b });
    let Some((fid, phase, _)) = here(s) else { return false };
    let list = rows(s);
    let n = list.len();
    match ev.key {
        Key::Escape => {
            s.pills.by_key = true;
            shrink(s, tx);
        }
        Key::Enter if ev.mods.alt => {
            if !tx.key_repeat() {
                toggle(s, tx);
            }
        }
        // A held Return answers nothing.
        Key::Enter if tx.key_repeat() => {}
        // A row chosen after the words were typed is the choice.
        Key::Enter => match list.get(sel).copied() {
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
            let to = match (ev.key == Key::Down, sel >= n) {
                (true, true) => 0,
                (true, false) => (sel + 1) % n,
                (false, true) => n - 1,
                (false, false) => (sel + n - 1) % n,
            };
            if let Some(k) = front_mut(s) {
                k.sel = to;
            }
            tx.scroll_into_view(row_key(&list, to));
        }
        _ if ev.is_command('.') && !phase.over() => press(s, fid, Act::Stop, tx),
        _ if ev.is_command('c') && !selected && s.pills.picked.is_some() => {
            tx.copy(s.pills.picked.clone().unwrap_or_default());
            s.notify_success("Copied");
        }
        _ if ev.is_command('c') && phase == Phase::Answered && !selected => press(s, fid, Act::Copy, tx),
        _ => return false,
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
        for window in [(120.0, ui_pill::MIN_H), (300.0, ui_pill::MIN_H), (PILL_W, 220.0)] {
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
            s.pills.face = Some((fid, Shape::Card, [640.0, 317.0]));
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
        assert!(tall[0] > 200.0 && tall[29] < ui_pill::MIN_H + 1.0, "it shrinks: {tall:?}");
    }

    /// Live, a press on the pill is one in a window as large as the pill, placed as `place_agent`
    /// has it: it opens the card, and the hand drags it.
    #[test]
    fn in_its_own_window_a_press_opens_it() {
        for place in [None, Some(Place { across: Across::Left, x: 40.0, down: Down::Top, y: 60.0 })] {
            let mut s = State::demo();
            (crate::scenes::SCENES.iter().find(|(n, _)| *n == "agent-pill").unwrap().1)(&mut s);
            s.bar_inline = false;
            s.pills.place = place;
            let at = page(&s);
            s.overlays.seed(crate::Overlay::Agent, overlay_rect(&s, at));
            // Laid out once, for its size.
            let mut rt = rune::Runtime::new(s, overlay_view, (700.0, 480.0), rune::Env::new(true, 1.0));
            rt.frame(0.1);
            rt.frame(0.1);
            let mut s = std::mem::replace(&mut rt.state, State::demo());
            let rect = overlay_rect(&s, at).unwrap();
            s.overlays.seed(crate::Overlay::Agent, Some(rect));
            let mut rt = rune::Runtime::new(s, overlay_view, (rect[2] as f32, rect[3] as f32), rune::Env::new(true, 1.0));
            rt.frame(0.1);
            rt.frame(0.1);
            let r = drawn(&rt);
            assert!(r[0].abs() < 1.0 && r[1].abs() < 1.0, "it fills its window: {r:?}");
            rt.pointer_move(60.0, 16.0);
            rt.pointer_down(60.0, 16.0);
            // The button is down for a few frames, and the app's own frame loop runs in them.
            for _ in 0..4 {
                rt.frame(1.0 / 60.0);
                rt.update(|s, tx| _ = poll(s, tx.clock(), tx));
            }
            rt.pointer_up(60.0, 16.0);
            rt.frame(0.1);
            assert!(card_open(&rt.state) && rt.state.pills.wants_keys, "{place:?}");
        }
    }

    /// Changing `[radius] control` in the theme updates buttons on an open card and on a settled
    /// pill immediately (guards against stale memo keys missing `theme.radius.control`).
    #[test]
    fn theme_control_radius_change_updates_open_card_and_pill() {
        for (scene, button_key) in [("agent-card-answered", "agent-shrink"), ("agent-pill-answered-collapsed", "agent-close")] {
            let mut s = State::demo();
            (crate::scenes::SCENES.iter().find(|(n, _)| *n == scene).unwrap().1)(&mut s);
            s.theme.radius.control = 8.0;
            let mut rt = rune::Runtime::new(s, overlay_view, (700.0, 480.0), rune::Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(1.0 / 60.0);
            let r_before = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(button_key)).expect(button_key).radius;
            rt.update(|s, tx| {
                s.theme.radius.control = 20.0;
                tx.instant();
            });
            rt.frame(1.0 / 60.0);
            let r_after = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(button_key)).expect(button_key).radius;
            assert!(r_after > r_before + 4.0, "{scene}/{button_key}: radius stayed stale ({r_before} -> {r_after})");
        }
    }

    /// The agent says something else every few seconds. On screen, the pill was as wide as each line,
    /// and its window took the new width while the pill was still on its way there and cut it.
    #[test]
    fn a_line_that_changes_leaves_the_pill_in_its_place() {
        let mut s = State::demo();
        let fid = agent_task::ask(&mut s, "Find a hall", 0.0).unwrap();
        agent_rows::say(&mut s, fid, "comparing four halls");
        s.bar_inline = false;
        let mut rt = rune::Runtime::new(s, overlay_view, (700.0, 480.0), rune::Env::new(true, 1.0));
        // On the page: where the pill's left edge is, how wide it is, and what its window cuts of it.
        let frames = |rt: &mut rune::Runtime<State>, words: Option<&str>| -> Vec<[f32; 3]> {
            if let Some(words) = words {
                rt.update(|s, tx| {
                    agent_rows::say(s, fid, words);
                    tx.animated();
                });
            }
            (0..40)
                .map(|_| {
                    rt.frame(1.0 / 60.0);
                    // The window as it was when this was drawn in it.
                    let w = rt.state.overlays.rect(crate::Overlay::Agent);
                    rt.update(|s, tx| {
                        let clock = tx.clock();
                        let changed = poll(s, clock, tx);
                        let on = page(s);
                        let want = overlay_rect(s, on);
                        // As `place_agent` and the app's own `poll` do.
                        let was = s.overlays.rect(crate::Overlay::Agent);
                        s.overlays.seed(crate::Overlay::Agent, want);
                        if was != want || changed {
                            tx.animated();
                        } else {
                            tx.live_only();
                        }
                    });
                    let (b, w) = (drawn(rt), w.or(rt.state.overlays.rect(crate::Overlay::Agent)).unwrap().map(|v| v as f32));
                    [w[0] + b[0], b[2], (-b[0]).max(b[0] + b[2] - w[2]).max(0.0)]
                })
                .collect()
        };
        let first = frames(&mut rt, None)[39];
        let longer = frames(&mut rt, Some("comparing the prices of the four halls"));
        let wide = longer[39];
        assert!(wide[1] > first[1] + 40.0, "room for all of it: {first:?} {wide:?}");
        assert!(longer.windows(2).all(|w| (w[1][0] - w[0][0]).abs() < 14.0), "in steps the eye follows: {longer:?}");
        let shorter = frames(&mut rt, Some("reading"));
        assert!(shorter.iter().all(|f| (f[0] - wide[0]).abs() < 0.6 && (f[1] - wide[1]).abs() < 0.6), "a shorter line moves nothing: {wide:?} {shorter:?}");
        for f in longer.iter().chain(&shorter).skip(2) {
            assert!(f[2] < 1.0, "its window cuts {f:?}");
        }
    }

    #[test]
    fn under_reduce_motion_the_pills_own_window_shows_it_in_place() {
        let mut rt = own_window(true, |_| ());
        rt.frame(1.0 / 60.0);
        let first = drawn(&rt);
        rt.frame(0.5);
        assert_eq!(first, drawn(&rt));
    }

    /// Release benchmark harness for the agent pill hot paths. Run with:
    /// `cargo test --release -p lointain --lib agent_pill::tests::bench_agent_pill -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_agent_pill() {
        use std::time::Instant;

        fn scene_state(name: &str) -> State {
            let mut s = State::demo();
            let (_, setup) = crate::scenes::SCENES.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("missing scene {name}"));
            setup(&mut s);
            s.bar_inline = false;
            s
        }

        fn overlay_rt(name: &str) -> rune::Runtime<State> {
            let mut s = scene_state(name);
            s.slot = Some([240.0, 8.0, 1072.0, 844.0]);
            let mut rt = rune::Runtime::new(s, overlay_view, (700.0, 480.0), rune::Env::new(true, 1.0));
            rt.set_paint_keep_copies(true);
            rt.frame(0.0);
            rt.frame(1.0 / 60.0);
            rt
        }

        fn report(name: &str, iters: u64, elapsed: std::time::Duration) {
            let ns_per = elapsed.as_nanos() as f64 / iters as f64;
            println!("BENCH {name:<32} iters={iters:<7} total_ms={:>8.2}  us/iter={:>8.3}", elapsed.as_secs_f64() * 1000.0, ns_per / 1000.0);
        }

        // 0. empty_frame (Rune baseline with a single static element)
        {
            let mut rt = rune::Runtime::new(0u64, |_, _| el().size(400.0, 42.0), (700.0, 480.0), rune::Env::new(true, 1.0));
            rt.set_paint_keep_copies(true);
            rt.frame(0.0);
            let iters = 2_000u64;
            let t0 = Instant::now();
            for _ in 0..iters {
                rt.update(|_, tx| tx.instant());
                rt.frame(1.0 / 60.0);
            }
            report("empty_frame", iters, t0.elapsed());
        }

        // 1. poll_idle_no_agent
        {
            let mut rt = rune::Runtime::new(State::demo(), overlay_view, (700.0, 480.0), rune::Env::new(true, 1.0));
            rt.frame(0.0);
            let iters = 100_000u64;
            let t0 = Instant::now();
            rt.update(|s, tx| {
                let mut clock = 1.0;
                for _ in 0..iters {
                    clock += 1.0 / 120.0;
                    std::hint::black_box(poll(s, clock, tx));
                }
                tx.live_only();
            });
            report("poll_idle_no_agent", iters, t0.elapsed());
        }

        // 2. poll_active_running (2 agents in same space, one in `behind`)
        {
            let mut rt = overlay_rt("agent-two");
            let iters = 50_000u64;
            let t0 = Instant::now();
            rt.update(|s, tx| {
                let mut clock = 1.0;
                for _ in 0..iters {
                    clock += 1.0 / 120.0;
                    std::hint::black_box(crate::agent_rows::poll(s, clock, tx));
                    std::hint::black_box(poll(s, clock, tx));
                }
                tx.live_only();
            });
            report("poll_active_running_2", iters, t0.elapsed());
        }

        // 3. overlay_view_pill_frame (working pill redraw)
        {
            let mut rt = overlay_rt("agent-pill");
            let iters = 2_000u64;
            let t0 = Instant::now();
            for _ in 0..iters {
                rt.update(|_, tx| tx.instant());
                rt.frame(1.0 / 60.0);
            }
            report("overlay_view_pill_frame", iters, t0.elapsed());
            
        }

        // 3b. pill_clock_tick_frame (working pill when elapsed clock ticks every frame)
        {
            let mut rt = overlay_rt("agent-pill");
            let iters = 1_000u64;
            let t0 = Instant::now();
            for _ in 0..iters {
                rt.update(|s, tx| {
                    s.agent_rows.now_ms += 1_000;
                    tx.instant();
                });
                rt.frame(1.0 / 60.0);
            }
            report("pill_clock_tick_frame", iters, t0.elapsed());
        }

        // 4. overlay_view_card_answered (rich card redraw)
        {
            let mut rt = overlay_rt("agent-card-answered");
            let iters = 2_000u64;
            let t0 = Instant::now();
            for _ in 0..iters {
                rt.update(|_, tx| tx.instant());
                rt.frame(1.0 / 60.0);
            }
            report("overlay_view_card_answered", iters, t0.elapsed());
            
        }

        // 5. overlay_view_card_asks (question + rows + input)
        {
            let mut rt = overlay_rt("agent-card-asks");
            let iters = 2_000u64;
            let t0 = Instant::now();
            for _ in 0..iters {
                rt.update(|_, tx| tx.instant());
                rt.frame(1.0 / 60.0);
            }
            report("overlay_view_card_asks", iters, t0.elapsed());
        }

        // 6. transition_grow_shrink (open -> 18 frames -> shrink -> 18 frames)
        {
            let mut rt = overlay_rt("agent-pill");
            let cycles = 80u64;
            let frames_per_cycle = 36u64;
            let t0 = Instant::now();
            for _ in 0..cycles {
                rt.update(|s, tx| open(s, tx));
                for _ in 0..18 {
                    rt.update(|s, tx| {
                        let clock = tx.clock();
                        poll(s, clock, tx);
                        std::hint::black_box(overlay_rect(s, [240.0, 8.0, 1072.0, 844.0]));
                        std::hint::black_box(clearance_at(s, clock));
                        tx.live_only();
                    });
                    rt.frame(1.0 / 60.0);
                }
                rt.update(|s, tx| shrink(s, tx));
                for _ in 0..18 {
                    rt.update(|s, tx| {
                        let clock = tx.clock();
                        poll(s, clock, tx);
                        std::hint::black_box(overlay_rect(s, [240.0, 8.0, 1072.0, 844.0]));
                        std::hint::black_box(clearance_at(s, clock));
                        tx.live_only();
                    });
                    rt.frame(1.0 / 60.0);
                }
            }
            report("transition_grow_shrink_frame", cycles * frames_per_cycle, t0.elapsed());
        }

        // 7. drag_move_frame (dragging pill across the page)
        {
            let mut s = scene_state("agent-pill");
            s.bar_inline = true;
            s.slot = Some([240.0, 8.0, 1072.0, 844.0]);
            let mut rt = rune::Runtime::new(s, overlay_view, (1320.0, 860.0), rune::Env::new(true, 1.0));
            rt.set_paint_keep_copies(true);
            rt.frame(0.0);
            rt.frame(1.0 / 60.0);
            let pill_rect = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("agent-pill")).expect("agent-pill").rect;
            let (sx, sy) = (pill_rect[0] + 40.0, pill_rect[1] + 20.0);
            rt.pointer_move(sx, sy);
            rt.pointer_down(sx, sy);
            rt.frame(1.0 / 60.0);
            let iters = 1_500u64;
            let t0 = Instant::now();
            for i in 0..iters {
                let dx = ((i % 200) as f32) - 100.0;
                let dy = -(((i % 120) as f32) + 10.0);
                rt.pointer_move(sx + dx, sy + dy);
                rt.frame(1.0 / 60.0);
            }
            report("drag_move_frame", iters, t0.elapsed());
            rt.pointer_up(sx, sy);
        }

        // 8. card_typing_frame (typing characters into the open card's TextEdit)
        {
            let mut rt = overlay_rt("agent-card");
            rt.update(|s, tx| open(s, tx));
            rt.frame(1.0 / 60.0);
            let iters = 1_000u64;
            let t0 = Instant::now();
            for i in 0..iters {
                let k = if i % 40 == 39 {
                    Key::Backspace
                } else {
                    Key::Text(((b'a' + (i % 26) as u8) as char).to_string())
                };
                rt.key(KeyEvent { key: k, mods: rune::Mods::default() });
                rt.frame(1.0 / 60.0);
            }
            report("card_typing_frame", iters, t0.elapsed());
        }
    }

}
