//! Horizontal Spaces footer at the bottom of the sidebar:
//! - Shows fixed-size 28×28 Space dots unchanged when all Spaces fit.
//! - When Spaces exceed the available sidebar width, the dots are a shared `HorizontalList`
//!   (`crates/ui/src/horizontal_list.rs`): an arrow shows the next set, a swipe slides the dots with
//!   the fingers. The New Space, Palette, and Settings buttons stay at the trailing edge.
//! - Reveals the active Space on switching, keyboard navigation, creating, or closing/removing a
//!   Space, while preserving manual chevron/wheel scrolling until the next navigation.
//! - Supports drag-over-arrow auto-scroll (~450 ms initial hold, 440 ms repeat) for dragged tabs,
//!   folders, and History rows; stops immediately on leave, boundary, drop, or cancel; keeps
//!   hit-testing strictly bound to visible Space dots and never drops on arrows or hidden dots.

use std::time::Duration;

use lointain_core::{Browser, SpaceId};
use lointain_ui::button::IconButton;
use lointain_ui::horizontal_list::{self, Fit, HorizontalList, ListScroll, Move};
use rune::{Color, Cursor, El, HelpLook, Shadow, Side, Transition, Tx, el, row, spacer, text};

use crate::drag::{self, DragItem, Spot};
use crate::icons;
use crate::look::{Edges, Look, color};
use rune_headless::sortable::{SortableAxis, SortableEffect, SortableEvent, SortableItemBounds, SortableState};
use lointain_ui::sidebar as ui_sidebar;
use lointain_ui::space_dot::{self, SpaceDot};
use crate::state::State;

// ---- Sizes & timings ----------------------------------------------------------------------------

/// Fixed circular Space dot target diameter (never shrinks or stacks).
pub const DOT_SIZE: f32 = space_dot::SPACE_SIDE;
/// Gap between Space dots when all Spaces fit without overflow arrows.
pub const DOT_GAP_FIT: f32 = 4.0;
/// Gap between Space dots inside the overflowing dot strip (matches `overflow.html`).
pub const DOT_GAP_OVERFLOW: f32 = 0.0;
/// Horizontal drag travel (points) before a Space dot lifts to reorder (`reorder.html`).
pub const REORDER_THRESHOLD: f32 = 6.0;
/// Vertical lift (points) applied to the dragged Space dot (`translate(x, -3px)` in `reorder.html`).
const REORDER_LIFT_Y: f32 = -3.0;
/// Vertical pointer travel (points) beyond which a Space dot drag is treated as an invalid drop.
pub const REORDER_VERTICAL_LIMIT: f32 = 56.0;
/// Horizontal slack (points) outside the sidebar before a Space dot drag becomes invalid.
const REORDER_SIDEBAR_SLACK_X: f32 = 24.0;
/// Footer row height in points.
pub const FOOTER_HEIGHT: f32 = lointain_ui::sidebar::FOOT_H;
/// Initial hold duration (seconds) over a chevron arrow during drag before first auto-scroll step.
pub const DRAG_ARROW_HOLD_SECS: f64 = 0.45;
/// Repeat interval (seconds) while continuing to hold over an enabled chevron arrow during drag.
pub const DRAG_ARROW_REPEAT_SECS: f64 = 0.44;

// ---- Footer state: drags, layout & window slice -------------------------------------------------

/// Active drag-over-arrow hold timer state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragArrowHold {
    /// `-1` for Previous Spaces, `+1` for Next Spaces.
    pub dir: i8,
    /// Virtual clock timestamp when the current hold interval started (`f64::NAN` until stamped).
    pub since: f64,
    /// `false` before the first 450 ms step fires; `true` for subsequent 440 ms repeat steps.
    pub repeated: bool,
}

/// Active horizontal Space dot press / drag-to-reorder state (`SpacesFooterState::reorder`).
///
/// Rune's `sortable` says whether the dot is lifted, which place it would take and what letting go
/// does. What it knows nothing of stays here: the row's paging, and how far off its side counts.
#[derive(Clone, Debug, PartialEq)]
pub struct SpaceReorderDrag {
    /// Normal Space dot being pressed or dragged.
    pub id: SpaceId,
    /// Index of `id` in `Browser::spaces` at press time.
    pub orig_index: usize,
    /// The press, the lift and the place aimed at, in the row's own points (see `in_row`).
    sort: SortableState,
    /// Pointer X at press time in main-window coordinates.
    start_x: f32,
    /// Left edge of the visible dot rail in main-window coordinates at press time.
    rail_left: f32,
    /// Left edge of the sidebar in main-window coordinates at press time.
    sb_x: f32,
    /// Grab offset inside the 28pt dot (`0..=DOT_SIZE`) at press time.
    grab_x: f32,
    /// Last pointer position in main-window coordinates.
    cur: [f32; 2],
    /// Clamped X of the lifted dot relative to the dot rail's left edge.
    pub rail_x: f32,
    /// The pointer is off the sidebar's side (`sort` itself watches how far up or down it is).
    off_side: bool,
    /// Edge auto-scroll direction while holding a dragged Space dot near an overflow arrow (`-1`, `0`, `+1`).
    pub edge_dir: i8,
    /// Virtual clock timestamp for edge auto-scroll (`f64::NAN` until stamped).
    edge_since: f64,
    /// Whether the initial 450 ms edge hold has already fired.
    edge_repeated: bool,
}

impl SpaceReorderDrag {
    /// The dot at `orig_index` pressed at `at`, `grab_x` into it.
    fn pressed(id: SpaceId, orig_index: usize, w: &WindowSlice, rail_left: f32, grab_x: f32, at: [f32; 2]) -> Self {
        // It scrolls by whole dots on a timer of its own, and its keys are `reorder_space_step`'s.
        let mut sort = SortableState::new().axis(SortableAxis::Horizontal).cancel_outside_cross(REORDER_VERTICAL_LIMIT);
        let _ = sort.step(SortableEvent::PointerDown {
            item_ids: vec![id.0.to_string()],
            group: None,
            index: orig_index,
            pointer: [in_row(orig_index as f32 * w.stride()), at[1]],
            scroll_offset: 0.0,
        });
        SpaceReorderDrag {
            id,
            orig_index,
            sort,
            start_x: at[0],
            rail_left,
            sb_x: rail_left - 10.0 - w.dot_inset(),
            grab_x,
            cur: at,
            rail_x: orig_index.saturating_sub(w.offset) as f32 * w.stride(),
            off_side: false,
            edge_dir: 0,
            edge_since: f64::NAN,
            edge_repeated: false,
        }
    }

    /// The dot is lifted and its neighbours slide aside.
    pub fn active(&self) -> bool {
        self.sort.is_dragging()
    }

    /// The pointer is too far from the row: letting go there changes nothing.
    pub fn invalid(&self) -> bool {
        self.active() && (self.off_side || self.sort.target().is_none())
    }

    /// Where the dot would land among normal Spaces.
    pub fn target_index(&self) -> usize {
        self.sort.target().filter(|_| !self.off_side).map_or(self.orig_index, |t| t.index)
    }

    /// Carries the dot to `to`, its left edge in the row, over `count` dots `stride` apart.
    fn carry(&mut self, to: f32, stride: f32, count: usize) {
        let items = slots(self.id, self.orig_index, count, stride);
        let mut step = |x: f32| {
            let _ = self.sort.step(SortableEvent::PointerMove { pointer: [in_row(x), self.cur[1]], items: &items, scroll_offset: 0.0 });
        };
        // The dot stops at the row's ends and the hand does not: the hand's travel is what lifts it.
        step(self.orig_index as f32 * stride + self.cur[0] - self.start_x);
        step(to);
    }

    /// Lets go. The place to move the dot to, if it moved.
    fn let_go(&mut self, cancelled: bool) -> Option<usize> {
        let cancelled = cancelled || self.off_side;
        self.sort.step(SortableEvent::PointerUp { cancelled }).into_iter().find_map(|e| match e {
            SortableEffect::CommitMove(m) => Some(m.to_index),
            _ => None,
        })
    }
}

/// A dot's centre, from its left edge in the row (every dot counted, those out of view too).
fn in_row(left: f32) -> f32 {
    left + DOT_SIZE * 0.5
}

/// The normal Spaces' dots as `sortable` reads them. It changes places when the pointer reaches a
/// neighbour's middle, a whole dot away; here they change when the dot is half way there, so each
/// neighbour stands half a step nearer to the dot than it is drawn.
fn slots(held: SpaceId, held_at: usize, count: usize, stride: f32) -> Vec<SortableItemBounds> {
    (0..count)
        .map(|i| {
            let nearer = match i.cmp(&held_at) {
                std::cmp::Ordering::Less => 0.5,
                std::cmp::Ordering::Equal => 0.0,
                std::cmp::Ordering::Greater => -0.5,
            };
            // Only the held dot is ever looked up by its name.
            let id = if i == held_at { held.0.to_string() } else { format!("at-{i}") };
            SortableItemBounds::new(id, i, [(i as f32 + nearer) * stride, 0.0, DOT_SIZE, DOT_SIZE])
        })
        .collect()
}

/// Persistent UI state for the horizontal Spaces footer (`State::spaces_footer`).
#[derive(Clone, Debug, Default)]
pub struct SpacesFooterState {
    /// Where the dots are scrolled; its `first` is an index in `Browser::spaces`.
    pub scroll: ListScroll,
    /// Last active Space observed, used to auto-reveal when the active Space changes.
    pub last_active: Option<SpaceId>,
    /// Last total Space count observed, used to clamp/reveal when Spaces are opened or closed.
    pub last_count: Option<usize>,
    /// Last visible slot count observed, used to re-reveal if sidebar width changes.
    pub last_visible: Option<usize>,
    /// Last sidebar width bits seen by `sync`, avoiding float math on idle frames.
    last_width: u32,
    /// Active drag-over-arrow hold state (`None` when idle — zero poll cost).
    pub drag_arrow: Option<DragArrowHold>,
    /// True when the active drag used arrow auto-scroll, so ending/cancelling reveals the active Space.
    pub drag_scrolled: bool,
    /// Active Space dot press / horizontal reorder drag (`None` when idle — zero poll cost).
    pub reorder: Option<SpaceReorderDrag>,
    /// Currently keyboard-focused normal Space dot, for `Option+Left`/`Option+Right` reordering.
    pub focused_space: Option<SpaceId>,
}

/// Deterministic horizontal geometry for the Spaces footer at a given sidebar width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FooterLayout {
    /// Available inner width of the footer row (`sidebar_width - 20pt` sidebar horizontal padding).
    pub inner_w: f32,
    /// Fixed Space dot width/height (`28pt`).
    pub dot_size: f32,
    /// Horizontal gap between dots when all Spaces fit (`4pt`).
    pub dot_gap_fit: f32,
    /// Horizontal gap between dots when overflowing (`0pt`).
    pub dot_gap_overflow: f32,
    /// Width of each Previous/Next chevron button.
    pub arrow_w: f32,
    /// Compact overflow uses the leading sidebar padding to keep full-size targets.
    pub leading_outset: f32,
    /// Width of each fixed trailing button (`New space`, `Palette`, `Settings`).
    pub trailing_btn_w: f32,
    /// Gap between the three fixed trailing buttons.
    pub trailing_gap: f32,
    /// Breathing room reserved when all dots fit without paging controls.
    pub min_spacer: f32,
    /// Maximum Spaces that fit unchanged without arrows.
    pub fit_no_arrows: usize,
    /// Visible Space dots shown between the Previous and Next arrows when overflowing.
    pub fit_with_arrows: usize,
}

impl FooterLayout {
    /// Computes footer layout parameters purely from the sidebar width (`160..=480pt`, `252pt` default).
    /// - Desktop reference (`252pt`): 4 Spaces fit unchanged without arrows; 5+ show 4 visible with arrows.
    /// - Narrow compact sidebars (`< 240pt`, e.g. `208pt`, `180pt`, `160pt`): adapts visible dot count
    ///   (3, 2, 1) while keeping fixed `28×28` dots and fixed trailing buttons unclipped.
    pub fn for_sidebar(sidebar_width: f32) -> Self {
        let inner_w = (sidebar_width - 20.0).max(0.0);
        let compact = sidebar_width < 240.0;
        let arrow_w = horizontal_list::ARROW;
        let leading_outset = if compact { 10.0 } else { 0.0 };
        let trailing_btn_w = if compact { 22.0 } else { 24.0 };
        let trailing_gap = 0.0;
        let min_spacer = if compact { 4.0 } else { 12.0 };
        let trailing_w = 3.0 * trailing_btn_w + 2.0 * trailing_gap;
        let strip_avail = (inner_w - trailing_w).max(0.0);

        let fit_no_arrows = ((strip_avail - min_spacer + DOT_GAP_FIT) / (DOT_SIZE + DOT_GAP_FIT)).floor().max(1.0) as usize;
        let fit_with_arrows = ((strip_avail + leading_outset - 2.0 * arrow_w) / DOT_SIZE).floor().max(1.0) as usize;

        Self {
            inner_w,
            dot_size: DOT_SIZE,
            dot_gap_fit: DOT_GAP_FIT,
            dot_gap_overflow: DOT_GAP_OVERFLOW,
            arrow_w,
            leading_outset,
            trailing_btn_w,
            trailing_gap,
            min_spacer,
            fit_no_arrows,
            fit_with_arrows,
        }
    }

    /// `total` dots in this layout: all of them, or as many as fit between the arrows.
    pub fn fit(&self, total: usize) -> Fit {
        if total > self.fit_no_arrows {
            Fit::new(total, self.fit_with_arrows, self.dot_size, self.dot_gap_overflow)
        } else {
            Fit::new(total, total, self.dot_size, self.dot_gap_fit)
        }
    }
}

/// Resolved visible window of Spaces for the current frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowSlice {
    pub total: usize,
    pub overflowing: bool,
    pub offset: usize,
    pub visible_count: usize,
    pub can_prev: bool,
    pub can_next: bool,
    pub layout: FooterLayout,
    /// Where the dots stand, between two of them while a swipe moves them.
    pub scroll: ListScroll,
}

impl WindowSlice {
    /// First dot's inset relative to the sidebar content, also used by the extension dock.
    pub fn dot_inset(&self) -> f32 {
        if self.overflowing { self.layout.arrow_w - self.layout.leading_outset } else { 0.0 }
    }

    /// Inclusive-exclusive index range into `Browser::spaces` of the currently visible Space dots.
    pub fn range(&self) -> std::ops::Range<usize> {
        let end = (self.offset + self.visible_count).min(self.total);
        self.offset.min(end)..end
    }

    /// The dots as a list: how many there are, show, and how far apart.
    pub fn fit(&self) -> Fit {
        self.layout.fit(self.total)
    }

    /// Horizontal center-to-center pitch between adjacent Space dots.
    pub fn stride(&self) -> f32 {
        self.fit().pitch()
    }
}

fn active_index(b: &Browser) -> usize {
    b.spaces.iter().position(|sp| sp.id == b.active_space).unwrap_or(0)
}

impl SpacesFooterState {
    /// Computes the effective visible window without mutating `self`, so frame-0 headless renders
    /// and scenes always reflect the active Space even before `poll` runs.
    pub fn window(&self, b: &Browser, sidebar_width: f32) -> WindowSlice {
        let layout = FooterLayout::for_sidebar(sidebar_width);
        let total = b.spaces.len();
        let fit = layout.fit(total);
        let needs_reveal = self.last_active != Some(b.active_space)
            || self.last_count != Some(total)
            || self.last_visible != Some(fit.visible);
        let mut scroll = self.scroll;
        if needs_reveal {
            scroll.reveal(fit, active_index(b));
        }
        WindowSlice {
            total,
            overflowing: fit.overflows(),
            offset: scroll.range(fit).start,
            visible_count: fit.visible,
            can_prev: scroll.can(fit, -1),
            can_next: scroll.can(fit, 1),
            layout,
            scroll,
        }
    }

    /// Remembers what the window was last worked out for, so it stays put until that changes.
    fn seen(&mut self, b: &Browser, visible: usize) {
        self.last_active = Some(b.active_space);
        self.last_count = Some(b.spaces.len());
        self.last_visible = Some(visible);
    }

    /// Commits cached tracking fields after an active-Space/count/width change.
    /// Zero work and zero redraws when unchanged.
    pub fn sync(&mut self, b: &Browser, sidebar_width: f32) -> bool {
        let w_bits = sidebar_width.to_bits();
        if self.last_active == Some(b.active_space) && self.last_count == Some(b.spaces.len()) && self.last_width == w_bits {
            return false;
        }
        let w = self.window(b, sidebar_width);
        self.last_width = w_bits;
        let moved = self.scroll.first != w.offset;
        if moved || self.last_active != Some(b.active_space) || self.last_count != Some(w.total) || self.last_visible != Some(w.visible_count) {
            self.scroll = w.scroll;
            self.scroll.first = w.offset;
            self.seen(b, w.visible_count);
            if !w.overflowing {
                self.drag_arrow = None;
            }
        }
        moved
    }

    /// Explicitly reveals `b.active_space` (called on Space switch, create, delete, private toggle,
    /// keyboard navigation, or drag cancel after arrow auto-scroll).
    pub fn reveal_active(&mut self, b: &Browser, sidebar_width: f32) -> bool {
        let fit = FooterLayout::for_sidebar(sidebar_width).fit(b.spaces.len());
        self.seen(b, fit.visible);
        self.scroll.reveal(fit, active_index(b))
    }

    /// Manually steps the visible window by `delta` (`-1` or `+1`), pinning the new offset so it
    /// stays put across unrelated UI activity until Space navigation occurs.
    pub fn step(&mut self, b: &Browser, sidebar_width: f32, delta: isize) -> bool {
        let w = self.window(b, sidebar_width);
        self.scroll = w.scroll;
        self.seen(b, w.visible_count);
        self.scroll.step(w.fit(), delta)
    }

    /// Resets transient drag-scroll state when a new drag begins.
    pub fn on_drag_start(&mut self) {
        self.drag_arrow = None;
        self.drag_scrolled = false;
        self.scroll.settle();
    }

    /// Stops any pending drag-over-arrow auto-scroll timer immediately.
    pub fn stop_drag_arrow(&mut self) -> bool {
        self.drag_arrow.take().is_some()
    }

    /// True while a Space dot has crossed the 6pt threshold and is actively lifted for reorder.
    pub fn is_reordering(&self) -> bool {
        self.reorder.as_ref().is_some_and(SpaceReorderDrag::active)
    }

    /// Clears any pending or active Space dot reorder drag. Returns `true` iff it was lifted/active.
    pub fn cancel_reorder(&mut self) -> bool {
        self.reorder.take().is_some_and(|r| r.active())
    }

    /// Minimally adjusts `offset` so the Space at `target_idx` is visible in the footer window.
    pub fn reveal_index(&mut self, b: &Browser, sidebar_width: f32, target_idx: usize) -> bool {
        let w = self.window(b, sidebar_width);
        self.scroll = w.scroll;
        self.seen(b, w.visible_count);
        self.scroll.reveal(w.fit(), target_idx)
    }
}

// ---- Scrolling & stepping the footer ------------------------------------------------------------

/// Syncs `State::spaces_footer` in `poll` with zero redraw cost when idle.
pub fn sync(s: &mut State) {
    if s.spaces_footer.sync(&s.b, s.theme.layout.sidebar_width) {
        s.space_dot_rects.clear();
    }
}

/// Reveals the currently active Space in the footer and clears stale drag dot rects if shifted.
pub fn reveal_active(s: &mut State) {
    if s.spaces_footer.reveal_active(&s.b, s.theme.layout.sidebar_width) {
        s.space_dot_rects.clear();
    }
}

/// Whether the footer can currently scroll in `dir` (`-1` = previous, `+1` = next).
pub fn can_step(s: &State, dir: i8) -> bool {
    let w = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
    if dir < 0 {
        w.can_prev
    } else if dir > 0 {
        w.can_next
    } else {
        false
    }
}

/// Steps the visible Space window manually (`-1` or `+1`), clearing stale drag dot rects and any
/// Space hover target that scrolled out of place.
pub fn step_manual(s: &mut State, dir: isize) -> bool {
    let moved = s.spaces_footer.step(&s.b, s.theme.layout.sidebar_width, dir);
    if moved {
        dots_moved(s);
    }
    moved
}

/// Forgets where the dots were, and a drop aimed at one of them.
fn dots_moved(s: &mut State) {
    s.space_dot_rects.clear();
    if let Some(d) = &mut s.drag
        && matches!(d.over, Some(Spot::Space(_)))
    {
        d.over = None;
    }
}

/// An arrow pressed, or a wheel or swipe over the dots.
pub(crate) fn on_move(s: &mut State, what: Move, still: bool, tx: &mut Tx) -> bool {
    let w = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
    s.spaces_footer.scroll = w.scroll;
    s.spaces_footer.seen(&s.b, w.visible_count);
    if s.spaces_footer.is_reordering() && matches!(what, Move::Wheel(_)) {
        // The dot in hand decides where the row goes then, by its edges.
        return true;
    }
    let used = s.spaces_footer.scroll.go(w.fit(), what, still, tx);
    let shown = s.spaces_footer.scroll.range(w.fit());
    if shown.start != w.offset {
        dots_moved(s);
        let dot = |i: usize| format!("space-{}", s.b.spaces[i].id.0);
        let focused = tx.focused().and_then(|k| (0..w.total).find(|i| k == dot(*i)));
        horizontal_list::keep_focus(shown, focused, dot, tx);
    }
    used
}

/// Left and Right, Home and End, from the dot that has the keys: to the next one, brought into view.
fn on_key(s: &mut State, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    let Some(at) = tx.focused().and_then(|k| s.b.spaces.iter().position(|sp| k.strip_prefix("space-") == Some(&sp.id.0.to_string()))) else {
        return false;
    };
    let Some(next) = horizontal_list::item_for_key(ev, at, s.b.spaces.len()) else { return false };
    if s.spaces_footer.reveal_index(&s.b, s.theme.layout.sidebar_width, next) {
        dots_moved(s);
        tx.animated();
    }
    tx.focus_when_shown(format!("space-{}", s.b.spaces[next].id.0), true);
    true
}

/// Settles the dots after a swipe. One check while nothing is scrolling.
pub fn rest(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    s.spaces_footer.scroll.rest(clock, tx)
}

/// Advances the ~450 ms drag-over-arrow auto-scroll hold timer (440 ms repeats).
/// Returns `true` when the UI needs a redraw. Zero work when `drag_arrow.is_none()`.
pub fn step_drag_arrow(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let Some(mut hold) = s.spaces_footer.drag_arrow else { return false };
    if s.drag.is_none() {
        s.spaces_footer.drag_arrow = None;
        return false;
    }
    if !can_step(s, hold.dir) {
        s.spaces_footer.drag_arrow = None;
        return true;
    }
    if hold.since.is_nan() {
        hold.since = clock;
        s.spaces_footer.drag_arrow = Some(hold);
        let wait_ms = (DRAG_ARROW_HOLD_SECS * 1000.0).round() as u64;
        tx.wake_after(Duration::from_millis(wait_ms));
        return false;
    }
    let wait = if hold.repeated { DRAG_ARROW_REPEAT_SECS } else { DRAG_ARROW_HOLD_SECS };
    let elapsed = clock - hold.since;
    if elapsed + 1e-6 < wait {
        let rem = ((wait - elapsed) * 1000.0).ceil().max(16.0) as u64;
        tx.wake_after(Duration::from_millis(rem));
        return false;
    }
    let moved = step_manual(s, hold.dir as isize);
    if moved {
        s.spaces_footer.drag_scrolled = true;
    }
    if moved && can_step(s, hold.dir) {
        hold.since = clock;
        hold.repeated = true;
        s.spaces_footer.drag_arrow = Some(hold);
        let rep_ms = (DRAG_ARROW_REPEAT_SECS * 1000.0).round() as u64;
        tx.wake_after(Duration::from_millis(rep_ms));
    } else {
        // Reached boundary or could not advance further: stop repeating immediately.
        s.spaces_footer.drag_arrow = None;
    }
    true
}

// ---- Reordering spaces --------------------------------------------------------------------------

/// Counts how many slots in the current visible footer window belong to normal (non-private) Spaces.
fn visible_normal_count(s: &State, w: WindowSlice) -> usize {
    s.b.spaces[w.range()].iter().filter(|sp| !sp.private).count()
}

/// Updates a Space dot reorder drag's clamped rail position, target slot and overflow edge
/// auto-scroll arming from where the pointer is (main-window space). True when the wait at an edge
/// starts.
fn follow_reorder(s: &mut State, at: [f32; 2]) -> bool {
    let sb_w = s.theme.layout.sidebar_width;
    let w = s.spaces_footer.window(&s.b, sb_w);
    let stride = w.stride();
    let normal_count = s.b.normal_space_count();
    let vis_normal = visible_normal_count(s, w).max(1);

    let Some(r) = &mut s.spaces_footer.reorder else { return false };
    r.cur = at;
    r.off_side = at[0] < r.sb_x - REORDER_SIDEBAR_SLACK_X || at[0] > r.sb_x + sb_w + REORDER_SIDEBAR_SLACK_X;
    r.rail_x = (at[0] - r.grab_x - r.rail_left).clamp(0.0, (vis_normal - 1) as f32 * stride);
    r.carry(w.offset as f32 * stride + r.rail_x, stride, normal_count);

    let want_edge: i8 = if r.invalid() || !w.overflowing {
        0
    } else if w.can_prev && at[0] <= r.rail_left + 8.0 {
        -1
    } else if w.offset + w.visible_count < normal_count && at[0] >= r.rail_left + vis_normal as f32 * stride - 8.0 {
        1
    } else {
        0
    };
    if want_edge == r.edge_dir {
        return false;
    }
    r.edge_dir = want_edge;
    r.edge_since = f64::NAN;
    r.edge_repeated = false;
    want_edge != 0
}

/// A dot held in the hand at `at`, taken by its middle (headless scenes).
pub fn pose_reorder(s: &mut State, id: SpaceId, rail_left: f32, at: [f32; 2]) {
    let w = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
    let Some(i) = s.b.spaces.iter().position(|sp| sp.id == id) else { return };
    let grab_x = DOT_SIZE * 0.5;
    let from = rail_left + i.saturating_sub(w.offset) as f32 * w.stride() + grab_x;
    s.spaces_footer.reorder = Some(SpaceReorderDrag::pressed(id, i, &w, rail_left, grab_x, [from, at[1]]));
    follow_reorder(s, at);
}

/// Advances overflow edge auto-scroll while dragging a Space dot near the left/right rail edge.
/// Returns `true` when the UI needs a redraw. Zero work when idle (`reorder.is_none()`).
pub fn step_reorder_edge_scroll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let Some(r) = &s.spaces_footer.reorder else { return false };
    if !r.active() || r.invalid() || r.edge_dir == 0 {
        return false;
    }
    let (dir, since, repeated, at) = (r.edge_dir, r.edge_since, r.edge_repeated, r.cur);
    let w = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
    let normal_count = s.b.normal_space_count();
    let can_scroll = if dir < 0 {
        w.can_prev
    } else {
        w.overflowing && w.offset + w.visible_count < normal_count
    };
    if !can_scroll {
        if let Some(r) = &mut s.spaces_footer.reorder {
            r.edge_dir = 0;
        }
        return true;
    }
    if since.is_nan() {
        if let Some(r) = &mut s.spaces_footer.reorder {
            r.edge_since = clock;
        }
        tx.wake_after(Duration::from_millis((DRAG_ARROW_HOLD_SECS * 1000.0).round() as u64));
        return false;
    }
    let wait = if repeated { DRAG_ARROW_REPEAT_SECS } else { DRAG_ARROW_HOLD_SECS };
    let elapsed = clock - since;
    if elapsed + 1e-6 < wait {
        let rem = ((wait - elapsed) * 1000.0).ceil().max(16.0) as u64;
        tx.wake_after(Duration::from_millis(rem));
        return false;
    }
    let moved = step_manual(s, dir as isize);
    // The row moved under a still hand: the dot is over another place, or the row is at its end.
    follow_reorder(s, at);
    if let Some(r) = &mut s.spaces_footer.reorder {
        if !moved {
            r.edge_dir = 0;
        } else if r.edge_dir != 0 {
            r.edge_since = clock;
            r.edge_repeated = true;
            tx.wake_after(Duration::from_millis((DRAG_ARROW_REPEAT_SECS * 1000.0).round() as u64));
        }
    }
    true
}

/// Moves a focused normal Space dot by `dir` (`-1` = left, `+1` = right) via `Option+Left/Right`.
/// Commits without changing active Space, reveals the moved dot if overflowing, and offers Undo.
pub fn reorder_space_step(s: &mut State, id: SpaceId, dir: isize, reduced_motion: bool, tx: &mut Tx) -> bool {
    let Some(cur_idx) = s.b.spaces.iter().position(|sp| sp.id == id && !sp.private) else {
        return false;
    };
    let normal_count = s.b.normal_space_count();
    if normal_count <= 1 {
        return false;
    }
    let target = (cur_idx as isize + dir).clamp(0, (normal_count - 1) as isize) as usize;
    if target == cur_idx {
        return false;
    }
    if s.commit_space_reorder(id, target) {
        s.spaces_footer.reveal_index(&s.b, s.theme.layout.sidebar_width, target);
        if reduced_motion {
            tx.instant();
        } else {
            tx.animated();
        }
        return true;
    }
    false
}

/// Compact floating Space name tooltip anchored directly above the lifted Space dot while dragging.
/// Matches `reorder.html` (`#rail .lift:after`), clamped cleanly within the sidebar bounds.
pub fn reorder_tooltip(s: &State, l: &Look, reduced_motion: bool) -> Option<El> {
    let r = s.spaces_footer.reorder.as_ref().filter(|r| r.active() && !r.invalid())?;
    let sp = s.b.space(r.id)?;
    let sb_w = s.theme.layout.sidebar_width;
    let w = s.spaces_footer.window(&s.b, sb_w);
    let dot_center_x = 10.0 + w.dot_inset() + r.rail_x + DOT_SIZE * 0.5;
    let est_w = (sp.name.chars().count() as f32 * 6.8 + 16.0).clamp(40.0, (sb_w - 20.0).max(40.0));
    let left_x = (dot_center_x - est_w * 0.5).clamp(10.0, (sb_w - 10.0 - est_w).max(10.0));
    let bottom_y = 10.0 + FOOTER_HEIGHT + 7.0;

    let (bg, border, ink, shadow_col) = if l.dark {
        (
            color("#2B273A"),
            Some((1.0, color("#B8A6FF").alpha(0.28))),
            color("#ECE8F6"),
            Color::BLACK.alpha(0.45),
        )
    } else {
        (
            color("#292929"),
            None,
            Color::WHITE,
            Color::BLACK.alpha(0.18),
        )
    };

    let mut pill = row()
        .key("space-reorder-tooltip")
        .role("tooltip")
        .label(sp.name.clone())
        .inert()
        .px(8.0)
        .py(4.0)
        .center()
        .radius(6.0)
        .fill(bg)
        .shadow(2.0, 8.0, shadow_col)
        .transition(if reduced_motion { Transition::none() } else { Transition::opacity() })
        .child(text(sp.name.clone()).font(l.font(11.5, 500.0)).color(ink));
    if let Some(edge) = border {
        pill = pill.edge(edge);
    }

    Some(
        row()
            .key("space-reorder-tooltip-anchor")
            .pin(Some(left_x), None, None, Some(bottom_y))
            .inert()
            .paint_order(20)
            .child(pill),
    )
}

// ---- Dot rects & help look ----------------------------------------------------------------------

/// Deterministic fallback Space dot rect `[x, y, w, h]` in window points for a **currently visible**
/// Space dot (returns `None` for any Space scrolled out of the visible window).
pub fn estimated_visible_dot_rect(s: &State, space_id: SpaceId, win_w: f32, win_h: f32) -> Option<[f32; 4]> {
    let w = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
    let vis_idx = s.b.spaces[w.range()].iter().position(|sp| sp.id == space_id)?;
    let sb_w = s.theme.layout.sidebar_width;
    let peeking = !s.sidebar && s.peek.is_visible();
    let side_inset = if peeking { crate::sidebar_peek::SIDE_INSET } else { 0.0 };
    let bottom_pad = if peeking { crate::sidebar_peek::BOTTOM_INSET + 6.0 } else { 10.0 };
    let sb_x = if crate::view::sidebar_on_right(s) {
        (win_w - side_inset - sb_w).max(side_inset)
    } else {
        side_inset
    };
    let lead = w.dot_inset();
    let stride = if w.overflowing {
        w.layout.dot_size + w.layout.dot_gap_overflow
    } else {
        w.layout.dot_size + w.layout.dot_gap_fit
    };
    let x = sb_x + 10.0 + lead + vis_idx as f32 * stride;
    let y = (win_h - bottom_pad - FOOTER_HEIGHT + (FOOTER_HEIGHT - DOT_SIZE) * 0.5).max(0.0);
    Some([x, y, DOT_SIZE, DOT_SIZE])
}

/// Returns the laid-out (or deterministic fallback) rect for `space_id` **only if it is currently
/// visible** in the Spaces footer. Hidden Spaces always return `None`.
pub fn visible_space_dot_rect(s: &State, space_id: SpaceId, win_w: f32, win_h: f32) -> Option<[f32; 4]> {
    let w = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
    if !s.b.spaces[w.range()].iter().any(|sp| sp.id == space_id) {
        return None;
    }
    s.space_dot_rects
        .get(&space_id)
        .copied()
        .or_else(|| estimated_visible_dot_rect(s, space_id, win_w, win_h))
}

/// Resolves a pointer inside `spaces-zone` to the nearest eligible **visible** Space dot without
/// ever matching hidden dots or spilling into Previous/Next chevron arrows.
pub fn space_dot_near_item(s: &State, item: DragItem, wx: f32, wy: f32, win_w: f32, win_h: f32) -> Option<SpaceId> {
    let w = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
    // When overflowing, dots sit flush against each other and directly beside the chevron arrows:
    // keep horizontal hit-testing strictly inside each visible dot's 28pt bounds so arrows stay clean.
    let margin_x = if w.overflowing { 0.0 } else { 2.0 };
    let mut best: Option<(f32, SpaceId)> = None;
    for sp in &s.b.spaces[w.range()] {
        if !crate::view::can_drop_item_on_space(s, item, sp.id) {
            continue;
        }
        let Some(r) = visible_space_dot_rect(s, sp.id, win_w, win_h) else {
            continue;
        };
        if wx >= r[0] - margin_x && wx <= r[0] + r[2] + margin_x && wy >= r[1] - 4.0 && wy <= r[1] + r[3] + 6.0 {
            let dist = ((r[0] + r[2] / 2.0) - wx).abs();
            if best.is_none_or(|(d, _)| dist < d) {
                best = Some((dist, sp.id));
            }
        }
    }
    best.map(|(_, id)| id)
}

/// Lointain's tooltip look (`Cx::help_look`) matching Air and Private Night (`#tag` in `overflow.html`).
pub fn help_look(l: &Look, reduced_motion: bool) -> HelpLook {
    let shadow = if l.dark {
        Shadow { x: 0.0, y: 4.0, blur: 14.0, color: Color::BLACK.alpha(0.45), ..Shadow::default() }
    } else {
        Shadow { x: 0.0, y: 3.0, blur: 12.0, color: crate::look::color("#172331").alpha(0.14), ..Shadow::default() }
    };
    let ring_c = if l.dark { l.line } else { Color::BLACK.alpha(0.08) };
    let (fade_in, fade_out) = if reduced_motion { (0.0, 0.0) } else { (0.10, 0.08) };
    HelpLook::system(l.dark)
        .fill(l.surface)
        .ink(l.ink)
        .ring(1.0, ring_c)
        .radius(8.0)
        .padding(10.0, 6.0)
        .font(l.font(12.0, 500.0))
        .gap(8.0)
        .margin(8.0)
        .delay(0.28)
        .skip_delay(0.15)
        .on_focus(true)
        .side(Side::Top)
        .fade(fade_in, fade_out, if reduced_motion { 1.0 } else { 0.96 })
        .shadows([shadow])
}

// ---- Footer view --------------------------------------------------------------------------------

fn footer_icon_button(
    l: &Look,
    key: &'static str,
    width: f32,
    glyph: &'static rune::Icon,
    label: &'static str,
    dragging: bool,
    dock_above: bool,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let mut b = IconButton::new(l, glyph, label).press(f).key(key).w(width);
    if dragging {
        b = b.cursor(Cursor::Grabbing);
    } else {
        b = hint(b, label, None, dock_above);
    }
    b
}

/// A footer control's name: a tooltip above it, or, with the extension dock right above the
/// footer (where a tooltip would cover the dock's buttons), a Space's name in the dock's heading
/// once the pointer rests on it. The footer's chevrons and icon buttons name nothing there: their
/// icons say what they do and they keep their accessible labels.
fn hint(b: El, label: &str, what: Option<crate::extensions::Hint>, dock_above: bool) -> El {
    match (dock_above, what) {
        (false, _) => b.help(label.to_string()).help_above(),
        (true, Some(what)) => crate::extensions::readout(b, what),
        (true, None) => b,
    }
}

/// What the footer adds to an arrow of the list: its tooltip, and what a drag held over it does.
fn on_arrow(s: &State, dir: i8, enabled: bool, current: bool, dock_above: bool, mut btn: El) -> El {
    let dragging = s.drag.is_some();
    let any_drag = dragging || s.spaces_footer.is_reordering();
    btn = btn.transition(Transition::none()).instant_changes();
    if enabled && any_drag {
        btn = btn.cursor(Cursor::Grabbing);
    } else if enabled {
        let name = match (dir < 0, current) {
            (true, false) => "Previous Spaces",
            (true, true) => "Previous Spaces, with the current one",
            (false, false) => "Next Spaces",
            (false, true) => "Next Spaces, with the current one",
        };
        btn = hint(btn, name, None, dock_above);
    }
    if dragging {
        // Accept every sidebar/history drag payload so holding over an enabled arrow auto-scrolls
        // after ~450 ms, while dropping on either an enabled or disabled arrow ALWAYS does nothing.
        btn = btn
            .accepts_payload(|_: &State, p| drag::item_of(p).is_some())
            .on_payload_hover(move |s: &mut State, h, tx| {
                if drag::item_of(h.payload()).is_none() {
                    return;
                }
                if h.over() {
                    let point = h
                        .point()
                        .map(|p| crate::sidebar_peek::to_main_point(s, [p.window_x, p.window_y]));
                    if let Some(d) = &mut s.drag {
                        let at = point.or(d.at);
                        if d.over.is_some() || d.last.is_some() || d.at != at {
                            d.over = None;
                            d.last = None;
                            d.at = at;
                            tx.animated();
                        }
                    }
                    if can_step(s, dir) {
                        if !s.spaces_footer.drag_arrow.is_some_and(|a| a.dir == dir) {
                            s.spaces_footer.drag_arrow = Some(DragArrowHold {
                                dir,
                                since: f64::NAN,
                                repeated: false,
                            });
                            tx.wake_after(Duration::from_millis((DRAG_ARROW_HOLD_SECS * 1000.0) as u64));
                            tx.animated();
                        }
                    } else if s.spaces_footer.stop_drag_arrow() {
                        tx.animated();
                    }
                } else if s.spaces_footer.drag_arrow.is_some_and(|a| a.dir == dir) {
                    s.spaces_footer.drag_arrow = None;
                    tx.animated();
                }
            })
            .on_payload_drop(|s: &mut State, _, _, tx| {
                s.spaces_footer.stop_drag_arrow();
                tx.animated();
            });
    }
    btn
}

/// Renders the horizontal Spaces footer bar (unchanged dots when they fit, or chevron-scrolled
/// strip when overflowing, with New Space, Palette, and Settings fixed at the trailing edge).
/// The Spaces footer. `dock_above`: the extension dock sits right above it, so the footer's
/// names show in the dock's heading rather than in tooltips over the dock.
pub fn view(s: &State, l: &Look, reduced_motion: bool, dock_above: bool) -> El {
    // With no drag and no reorder, built again only when something it draws changed.
    if s.drag.is_some() || s.spaces_footer.is_reordering() {
        return view_inner(s, l, reduced_motion, dock_above);
    }
    use std::hash::{Hash, Hasher};
    let night = s.b.in_private() && crate::private::is_night(s);
    let theirs_key = if night { Look::new(&s.theme, s.theme.space_color(0)).fingerprint() } else { l.fingerprint() };
    let w = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for sp in &s.b.spaces {
        // The colour as drawn, so a palette change in the theme counts too.
        (sp.id.0, &sp.name, sp.private, sp.color(&s.theme), sp.color(&l.t), crate::agent_rows::space_asks(s, sp.id)).hash(&mut h);
    }
    let flags: u16 = u16::from(s.b.in_private())
        | (u16::from(night) << 1)
        | (u16::from(w.overflowing) << 2)
        | (u16::from(w.can_prev) << 3)
        | (u16::from(w.can_next) << 4)
        | (u16::from(reduced_motion) << 5)
        | (u16::from(s.creating_space.is_some()) << 6)
        | (u16::from(s.appearance_open) << 7)
        | (u16::from(s.settings_active()) << 8)
        | (u16::from(s.spaces_footer.is_reordering()) << 9)
        | (u16::from(dock_above) << 10);
    let version = (l.fingerprint(), theirs_key, s.b.active_space.0, s.theme.layout.sidebar_width.to_bits(), (w.offset, w.scroll.pull().to_bits(), w.scroll.moving()), flags, h.finish());
    rune::memo("spaces", version, || view_inner(s, l, reduced_motion, dock_above))
}

fn view_inner(s: &State, l: &Look, reduced_motion: bool, dock_above: bool) -> El {
    let night;
    let theirs = if s.b.in_private() && crate::private::is_night(s) {
        night = Look::new(&s.theme, s.theme.space_color(0));
        &night
    } else {
        l
    };
    let dragging = s.drag.is_some();
    let active_reorder = s.spaces_footer.reorder.as_ref().filter(|r| r.active());
    let any_drag = dragging || active_reorder.is_some();
    let w = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
    let stride = w.stride();
    let total_spaces = s.b.spaces.len();
    let normal_count = s.b.normal_space_count();

    // Where each dot stands while one is being dragged: the lifted one keeps its own place in the
    // row, so the pointer stays with it, and the others slide aside.
    let mut preview: Vec<usize> = (0..total_spaces).collect();
    if let Some(r) = active_reorder
        && !r.invalid()
        && s.b.spaces.get(r.orig_index).is_some_and(|sp| sp.id == r.id && !sp.private)
    {
        let moved = preview.remove(r.orig_index);
        preview.insert(r.target_index().min(normal_count.saturating_sub(1)), moved);
    }

    let mut dots = Vec::with_capacity(total_spaces);
    for (sp_idx, sp) in s.b.spaces.iter().enumerate() {
        let id: SpaceId = sp.id;
        let c = theirs.space_of(sp);
        let current = id == s.b.active_space;
        let is_lifted = active_reorder.is_some_and(|r| r.id == id);
        let eligible = s.drag.is_some_and(|d| crate::view::can_drop_item_on_space(s, d.item, id));
        let over = eligible && s.drag.is_some_and(|d| d.over == Some(Spot::Space(id)));
        let dragging_history = matches!(s.drag.map(|d| d.item), Some(DragItem::History(_)));
        let multi_count = match s.drag.map(|d| d.item) {
            Some(DragItem::Tabs { count, .. }) => Some(count.max(s.drag_tabs.len()).max(2)),
            _ => None,
        };
        let label = if eligible && dragging_history {
            format!("Keep in {}", sp.name)
        } else if let (true, Some(n)) = (eligible, multi_count) {
            format!("Move {n} tabs to {}", sp.name)
        } else if eligible {
            format!("Move to {}", sp.name)
        } else if sp.private {
            "Private browsing".to_string()
        } else {
            format!("Space {}", sp.name)
        };
        // A run in another Space waiting on an answer: a still dot on that Space's dot, no more.
        let asks = !current && crate::agent_rows::space_asks(s, id);
        let label = if asks { format!("{label}, an agent has a question") } else { label };
        let tip = if sp.private { "Private browsing" } else { sp.name.as_str() };
        let motion = if reduced_motion {
            rune::Curve::Instant.into()
        } else {
            rune::Curve::tween_proportional(0.12, rune::Easing::EASE)
        };
        let slide_motion = if reduced_motion {
            rune::Curve::Instant.into()
        } else {
            rune::Curve::tween_proportional(0.16, rune::Easing::EASE)
        };
        let face = SpaceDot::new(l, c).key(id.0).current(current).over(over).asks(asks).private(sp.private);
        let inner = if sp.private {
            face.mark()
        } else if is_lifted {
            let ring = if l.dark { c.alpha(0.0) } else { crate::look::mix_oklab(c, l.ink, 0.34) };
            el().key(format!("space-dot-{}", id.0))
                .size(13.0, 13.0)
                .radius(6.5)
                .fill(c)
                .border(1.0, ring)
                .scale_motion(motion)
        } else {
            // Keyboard focus draws its accent ring outside the 28pt button, so it and the ring of
            // the Space on screen never merge.
            face.mark()
                .scale(match (over, current) {
                    (false, _) => 1.0,
                    (true, true) => 1.22,
                    (true, false) => 1.32,
                })
                .scale_motion(motion)
        };
        let mut dot = face.button(inner)
            .key(format!("space-{}", id.0))
            .transition(Transition::none())
            .instant_changes()
            .role("button")
            .label(label)
            .checked(current)
            .position_in_set(sp_idx + 1, total_spaces)
            .focusable(true)
            .press_on_return()
            .cursor(if any_drag { Cursor::Grabbing } else { Cursor::Pointer })
            .on_press(move |s: &mut State| s.switch_space(id));

        if let Some(r) = active_reorder {
            if is_lifted {
                let offset_x = r.rail_x + (w.offset as f32 - sp_idx as f32) * stride;
                let (surf, border, shadow_col) = if l.dark {
                    (color("#262235"), l.line, Color::BLACK.alpha(0.45))
                } else {
                    (color("#FFFFFF").alpha(0.98), Color::BLACK.alpha(0.08), color("#171717").alpha(0.14))
                };
                dot = dot
                    .fill(surf)
                    .border(1.0, border)
                    .shadow(3.0, 10.0, shadow_col)
                    .offset(offset_x, REORDER_LIFT_Y)
                    .offset_motion(rune::Curve::Instant)
                    .paint_order(10);
                if r.invalid() {
                    dot = dot.opacity(0.62);
                }
            } else {
                let slot = preview.iter().position(|&idx| idx == sp_idx).unwrap_or(sp_idx);
                let shift_x = (slot as f32 - sp_idx as f32) * stride;
                dot = dot.offset(shift_x, 0.0).offset_motion(slide_motion);
            }
        }

        if !dragging {
            if !any_drag {
                dot = dot.on_secondary_press_local(move |s: &mut State, p, tx| {
                    s.open_space_menu(id, p, format!("space-{}", id.0), tx);
                });
            }
            // The private Space stays last: its dot does not move.
            if !sp.private && normal_count > 1 {
                dot = dot
                    .on_focus_change(move |s: &mut State, focused: bool, _| {
                        if focused {
                            s.spaces_footer.focused_space = Some(id);
                        } else if s.spaces_footer.focused_space == Some(id) {
                            s.spaces_footer.focused_space = None;
                        }
                    })
                    .on_drag(move |s: &mut State, d: &mut rune::Drag, tx: &mut Tx| {
                        if s.drag.is_some() {
                            return;
                        }
                        let main_pt = crate::sidebar_peek::to_main_point(s, d.window_point());
                        match d.phase {
                            rune::Phase::Down => {
                                let Some(orig_index) = s.b.spaces.iter().position(|sp| sp.id == id && !sp.private) else {
                                    return;
                                };
                                // Hold a moving row first: the dot's place is worked out from it.
                                on_move(s, Move::Press(true), reduced_motion, tx);
                                let w = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
                                let vis_idx = orig_index.saturating_sub(w.offset);
                                let grab_x = d.start_x.clamp(0.0, DOT_SIZE);
                                let rail_left = (main_pt[0] - grab_x) - vis_idx as f32 * w.stride() + w.scroll.pull();
                                s.spaces_footer.reorder =
                                    Some(SpaceReorderDrag::pressed(id, orig_index, &w, rail_left, grab_x, main_pt));
                            }
                            rune::Phase::Move => {
                                let Some(cur) = s.spaces_footer.reorder.as_ref().filter(|r| r.id == id) else { return };
                                if !cur.active() {
                                    if (main_pt[0] - cur.start_x).abs() < REORDER_THRESHOLD {
                                        return;
                                    }
                                    s.spaces_footer.scroll.settle();
                                    s.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(true));
                                    s.hover_preview.dismiss_hard();
                                    s.dismiss_tab_menu_quiet();
                                    s.close_appearance();
                                    s.close_site_info();
                                    s.close_zoom_popover();
                                    s.close_nav_history();
                                    s.copy_hint.dismiss_clear_interaction();
                                    s.toast.clear_source_for(
                                        s.b.in_private(),
                                        lointain_core::toast::ToastSource::MoveTab,
                                    );
                                }
                                if follow_reorder(s, main_pt) {
                                    tx.wake_after(Duration::from_millis((DRAG_ARROW_HOLD_SECS * 1000.0) as u64));
                                }
                                if reduced_motion {
                                    tx.instant();
                                } else {
                                    tx.animated();
                                }
                            }
                            rune::Phase::Up => {
                                let Some(mut r) = s.spaces_footer.reorder.take() else { return };
                                if r.id != id {
                                    return;
                                }
                                if r.active() {
                                    s.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(false));
                                    if let Some(to) = r.let_go(d.cancelled()) {
                                        s.commit_space_reorder(id, to);
                                    }
                                    if reduced_motion {
                                        tx.instant();
                                    } else {
                                        tx.animated();
                                    }
                                } else if !d.cancelled()
                                    && d.dx.hypot(d.dy) > 4.0
                                    && d.dx.abs() < REORDER_THRESHOLD
                                    && d.dy.abs() < 12.0
                                {
                                    // Click with 4..6pt pointer wobble (past Rune's 4pt click slop but
                                    // below our 6pt reorder threshold) still switches Space once.
                                    if s.b.active_space != id {
                                        s.switch_space(id);
                                    }
                                }
                            }
                        }
                    });
            }
        }
        if !over && !any_drag {
            // While the row slides under a still pointer, no dot is pointed at.
            dot = hint(
                if w.scroll.moving() { dot } else { dot.hover_fill(space_dot::space_hover(l)) },
                tip,
                Some(crate::extensions::Hint::Space(id)),
                dock_above,
            );
        }
        if dragging {
            dot = dot.on_layout(move |s: &mut State, r: [f32; 4]| {
                let r = crate::sidebar_peek::to_main_rect(s, r);
                if s.space_dot_rects.get(&id).copied() != Some(r) {
                    s.space_dot_rects.insert(id, r);
                }
            });
            dot = if eligible {
                drag::item_target(
                    s,
                    dot,
                    move |s, it| crate::view::can_drop_item_on_space(s, it, id),
                    move |_, _, _| Some(Spot::Space(id)),
                )
            } else {
                drag::nowhere(s, dot)
            };
        }
        dots.push(dot);
    }

    let held = if dragging {
        s.spaces_footer.drag_arrow.map(|h| h.dir)
    } else {
        active_reorder.filter(|r| !r.invalid()).map(|r| r.edge_dir)
    };
    let here = s.b.spaces.iter().position(|sp| sp.id == s.b.active_space);
    let here_ink = if s.b.in_private() { crate::private::mark(l) } else { space_dot::ring_ink(l, l.space) };
    let strip = HorizontalList::new(l, "spaces", "Spaces", w.fit(), &w.scroll)
        .items(dots)
        .keep(active_reorder.map(|r| r.orig_index))
        .held(held.map(isize::from))
        .here(here, here_ink)
        // A drop aimed at a dot must find it where it is drawn, so the row does not slide then.
        .still(any_drag)
        .arrows(|dir, b| {
            let (ready, current) = if dir < 0 { (w.can_prev, here < Some(w.offset)) } else { (w.can_next, here >= Some(w.range().end)) };
            on_arrow(s, dir as i8, ready, current && here.is_some(), dock_above, b)
        })
        .on_move(move |s: &mut State, what, tx| on_move(s, what, reduced_motion, tx))
        .key("spaces-strip")
        .on_key(|s: &mut State, ev: &rune::KeyEvent, tx: &mut Tx| on_key(s, ev, tx))
        .ml(if w.overflowing { -w.layout.leading_outset } else { 0.0 });

    let mut plus = footer_icon_button(
        l,
        "new-space-button",
        w.layout.trailing_btn_w,
        &icons::PLUS,
        "New space",
        any_drag,
        dock_above,
        |s, tx| s.start_new_space(tx),
    )
    .expanded(s.creating_space.is_some());
    if s.creating_space.is_some() {
        plus = ui_sidebar::foot_open(plus, l);
    }
    let mut palette = footer_icon_button(
        l,
        "appearance-button",
        w.layout.trailing_btn_w,
        &icons::PALETTE,
        "Colour and transparency",
        any_drag,
        dock_above,
        |s, tx| s.run(lointain_core::commands::Action::Appearance, tx),
    )
    .expanded(s.appearance_open)
    .controls("appearance");
    if s.appearance_open {
        palette = ui_sidebar::foot_open(palette, l);
    }
    let mut gear = footer_icon_button(
        l,
        "settings-button",
        w.layout.trailing_btn_w,
        &icons::SETTINGS,
        "Settings",
        any_drag,
        dock_above,
        |s, tx| s.run(lointain_core::commands::Action::Settings, tx),
    );
    if s.settings_active() {
        gear = ui_sidebar::foot_open(gear, l);
    }

    let trailing = row()
        .key("spaces-trailing")
        .gap(w.layout.trailing_gap)
        .center_y()
        .shrink_by(0.0)
        .child(if dragging { drag::nowhere(s, plus) } else { plus })
        .child(if dragging { drag::nowhere(s, palette) } else { palette })
        .child(if dragging { drag::nowhere(s, gear) } else { gear });

    ui_sidebar::foot()
        .key("spaces")
        .transition(Transition::none())
        .child(strip)
        .child(spacer())
        .child(trailing)
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// The place aimed at is the one nearest to the dot as drawn: a dot changes places with its
    /// neighbour half way there, both ways, wherever the row is scrolled.
    #[test]
    fn a_dot_in_hand_takes_the_place_it_is_nearest_to() {
        let layout = FooterLayout::for_sidebar(252.0);
        // Up to four fit, with gaps; more stand side by side.
        for total in 2..=10_usize {
            let w = WindowSlice {
                total,
                overflowing: total > 4,
                offset: 0,
                visible_count: total.min(4),
                can_prev: false,
                can_next: total > 4,
                layout,
                scroll: ListScroll::default(),
            };
            let stride = w.stride();
            for from in 0..total {
                for left in (0..=((total - 1) as f32 * stride) as usize).map(|x| x as f32) {
                    let mut r = SpaceReorderDrag::pressed(SpaceId(7), from, &w, 0.0, 14.0, [0.0, 0.0]);
                    r.cur = [40.0, 0.0];
                    r.carry(left, stride, total);
                    let nearest = (left / stride).round() as usize;
                    assert_eq!(r.target_index(), nearest, "{total} dots, dot {from} at {left}");
                    assert_eq!(r.let_go(false), (nearest != from).then_some(nearest));
                }
            }
        }
    }

    #[test]
    fn desktop_and_compact_layout_math_fits_without_clipping() {
        // Desktop reference (252pt): 4 Spaces fit without arrows, 4 visible with arrows.
        let desk = FooterLayout::for_sidebar(252.0);
        assert_eq!(desk.fit_no_arrows, 4);
        assert_eq!(desk.fit_with_arrows, 4);
        assert!(2.0 * desk.arrow_w + 4.0 * DOT_SIZE + 3.0 * desk.trailing_btn_w + 2.0 * desk.trailing_gap <= desk.inner_w);

        // Compact 208pt sidebar (matches overflow.html mobile/compact width): 3 visible with arrows.
        let c208 = FooterLayout::for_sidebar(208.0);
        assert_eq!(c208.fit_no_arrows, 3);
        assert_eq!(c208.fit_with_arrows, 3);
        assert!(2.0 * c208.arrow_w + 3.0 * DOT_SIZE + 3.0 * c208.trailing_btn_w + 2.0 * c208.trailing_gap <= c208.inner_w + c208.leading_outset);

        // Narrow 180pt and minimum 160pt sidebars: never clip or shrink dots below 28pt.
        for w in [160.0_f32, 180.0, 208.0, 252.0, 320.0, 480.0] {
            let l = FooterLayout::for_sidebar(w);
            assert_eq!(l.dot_size, 28.0);
            let used_overflow = 2.0 * l.arrow_w + l.fit_with_arrows as f32 * DOT_SIZE + 3.0 * l.trailing_btn_w + 2.0 * l.trailing_gap;
            assert!(used_overflow <= l.inner_w + l.leading_outset + 0.01, "sidebar {w}: overflow width {used_overflow} > {}", l.inner_w);
            let used_fit = l.fit_no_arrows as f32 * DOT_SIZE
                + (l.fit_no_arrows.saturating_sub(1)) as f32 * DOT_GAP_FIT
                + 3.0 * l.trailing_btn_w
                + 2.0 * l.trailing_gap;
            assert!(used_fit <= l.inner_w + 0.01, "sidebar {w}: fit width {used_fit} > {}", l.inner_w);
        }
    }
}
