//! Horizontal Spaces footer at the bottom of the sidebar:
//! - Shows fixed-size 28×28 Space dots unchanged when all Spaces fit.
//! - When Spaces exceed the available sidebar width, renders a single-row scrollable dot strip
//!   with subtle Previous/Next chevrons, horizontal & vertical wheel/trackpad scrolling,
//!   accessible Space name tooltips, and fixed trailing New Space, Palette, and Settings buttons.
//! - Reveals the active Space on switching, keyboard navigation, creating, or closing/removing a
//!   Space, while preserving manual chevron/wheel scrolling until the next navigation.
//! - Supports drag-over-arrow auto-scroll (~450 ms initial hold, 440 ms repeat) for dragged tabs,
//!   folders, and History rows; stops immediately on leave, boundary, drop, or cancel; keeps
//!   hit-testing strictly bound to visible Space dots and never drops on arrows or hidden dots.

use std::time::Duration;

use lointain_core::{Browser, SpaceId};
use rune::{Color, Cursor, El, GesturePhase, HelpLook, Shadow, Side, Transition, Tx, WheelEvent, el, icon, row, spacer, text};

use crate::drag::{self, DragItem, Spot};
use crate::icons;
use crate::look::{Edges, Look, color};
use crate::state::State;

// ---- Sizes & timings ----------------------------------------------------------------------------

/// Fixed circular Space dot target diameter (never shrinks or stacks).
pub const DOT_SIZE: f32 = 28.0;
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
pub const FOOTER_HEIGHT: f32 = 32.0;
/// Initial hold duration (seconds) over a chevron arrow during drag before first auto-scroll step.
pub const DRAG_ARROW_HOLD_SECS: f64 = 0.45;
/// Repeat interval (seconds) while continuing to hold over an enabled chevron arrow during drag.
pub const DRAG_ARROW_REPEAT_SECS: f64 = 0.44;
/// Accumulated trackpad delta (points) per single Space dot step.
const TRACKPAD_STEP_PTS: f32 = 24.0;
/// Accumulated fine mouse-wheel delta (points) per single Space dot step.
const WHEEL_STEP_PTS: f32 = 12.0;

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
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpaceReorderDrag {
    /// Normal Space dot being pressed or dragged.
    pub id: SpaceId,
    /// Index of `id` in `Browser::spaces` at press time.
    pub orig_index: usize,
    /// Live target index among normal Spaces (`0..normal_count`).
    pub target_index: usize,
    /// Pointer X at press time in main-window coordinates.
    pub start_x: f32,
    /// Pointer Y at press time in main-window coordinates.
    pub start_y: f32,
    /// Left edge of the visible dot rail in main-window coordinates at press time.
    pub rail_left: f32,
    /// Left edge of the sidebar in main-window coordinates at press time.
    pub sb_x: f32,
    /// Grab offset inside the 28pt dot (`0..=DOT_SIZE`) at press time.
    pub grab_x: f32,
    /// Last pointer X in main-window coordinates.
    pub cur_x: f32,
    /// Current horizontal delta (`cur_x - start_x`).
    pub dx: f32,
    /// Current vertical delta (`cur_y - start_y`).
    pub dy: f32,
    /// Clamped X of the lifted dot relative to the dot rail's left edge.
    pub rail_x: f32,
    /// True once `|dx| >= REORDER_THRESHOLD` (6pt) — dot is lifted and neighbors slide aside.
    pub active: bool,
    /// True when pointer moved outside the valid horizontal rail drop band (release cancels cleanly).
    pub invalid: bool,
    /// Edge auto-scroll direction while holding a dragged Space dot near an overflow arrow (`-1`, `0`, `+1`).
    pub edge_dir: i8,
    /// Virtual clock timestamp for edge auto-scroll (`f64::NAN` until stamped).
    pub edge_since: f64,
    /// Whether the initial 450 ms edge hold has already fired.
    pub edge_repeated: bool,
}

/// Persistent UI state for the horizontal Spaces footer (`State::spaces_footer`).
#[derive(Clone, Debug, Default)]
pub struct SpacesFooterState {
    /// Index in `Browser::spaces` of the first visible Space dot.
    pub offset: usize,
    /// Last active Space observed, used to auto-reveal when the active Space changes.
    pub last_active: Option<SpaceId>,
    /// Last total Space count observed, used to clamp/reveal when Spaces are opened or closed.
    pub last_count: Option<usize>,
    /// Last visible slot count observed, used to re-reveal if sidebar width changes.
    pub last_visible: Option<usize>,
    /// Last sidebar width bits seen by `sync`, avoiding float math on idle frames.
    last_width: u32,
    /// Sub-step wheel/trackpad delta accumulator.
    pub wheel_accum: f32,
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
        let arrow_w = 24.0;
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

    /// Horizontal center-to-center pitch between adjacent Space dots.
    pub fn stride(&self) -> f32 {
        if self.overflowing {
            self.layout.dot_size + self.layout.dot_gap_overflow
        } else {
            self.layout.dot_size + self.layout.dot_gap_fit
        }
    }
}

/// Pure reveal calculation: minimally adjusts `offset` so `target_idx` is inside `offset..offset + visible`.
pub fn reveal_offset(offset: usize, target_idx: usize, visible: usize, total: usize) -> usize {
    if total == 0 || visible == 0 || total <= visible {
        return 0;
    }
    let max_off = total - visible;
    let mut off = offset.min(max_off);
    if target_idx < off {
        off = target_idx;
    } else if target_idx >= off + visible {
        off = target_idx + 1 - visible;
    }
    off.min(max_off)
}

impl SpacesFooterState {
    /// Computes the effective visible window without mutating `self`, so frame-0 headless renders
    /// and scenes always reflect the active Space even before `poll` runs.
    pub fn window(&self, b: &Browser, sidebar_width: f32) -> WindowSlice {
        let layout = FooterLayout::for_sidebar(sidebar_width);
        let total = b.spaces.len();
        let overflowing = total > layout.fit_no_arrows;
        let visible_count = if overflowing { layout.fit_with_arrows.min(total) } else { total };
        let max_off = total.saturating_sub(visible_count);

        let needs_reveal = self.last_active != Some(b.active_space)
            || self.last_count != Some(total)
            || self.last_visible != Some(visible_count);

        let offset = if !overflowing {
            0
        } else if needs_reveal {
            let active_idx = b.spaces.iter().position(|sp| sp.id == b.active_space).unwrap_or(0);
            reveal_offset(self.offset, active_idx, visible_count, total)
        } else {
            self.offset.min(max_off)
        };

        WindowSlice {
            total,
            overflowing,
            offset,
            visible_count,
            can_prev: overflowing && offset > 0,
            can_next: overflowing && offset + visible_count < total,
            layout,
        }
    }

    /// Commits cached tracking fields after an active-Space/count/width change.
    /// Zero work and zero redraws when unchanged.
    pub fn sync(&mut self, b: &Browser, sidebar_width: f32) -> bool {
        let w_bits = sidebar_width.to_bits();
        if self.last_active == Some(b.active_space) && self.last_count == Some(b.spaces.len()) && self.last_width == w_bits {
            return false;
        }
        let w = self.window(b, sidebar_width);
        let changed = self.offset != w.offset
            || self.last_active != Some(b.active_space)
            || self.last_count != Some(w.total)
            || self.last_visible != Some(w.visible_count);
        self.last_width = w_bits;
        if changed {
            let moved = self.offset != w.offset;
            self.offset = w.offset;
            self.last_active = Some(b.active_space);
            self.last_count = Some(w.total);
            self.last_visible = Some(w.visible_count);
            if !w.overflowing {
                self.drag_arrow = None;
                self.wheel_accum = 0.0;
            }
            return moved;
        }
        false
    }

    /// Explicitly reveals `b.active_space` (called on Space switch, create, delete, private toggle,
    /// keyboard navigation, or drag cancel after arrow auto-scroll).
    pub fn reveal_active(&mut self, b: &Browser, sidebar_width: f32) -> bool {
        let layout = FooterLayout::for_sidebar(sidebar_width);
        let total = b.spaces.len();
        let overflowing = total > layout.fit_no_arrows;
        let visible_count = if overflowing { layout.fit_with_arrows.min(total) } else { total };
        let active_idx = b.spaces.iter().position(|sp| sp.id == b.active_space).unwrap_or(0);
        let next = if overflowing {
            reveal_offset(self.offset, active_idx, visible_count, total)
        } else {
            0
        };
        let moved = self.offset != next;
        self.offset = next;
        self.last_active = Some(b.active_space);
        self.last_count = Some(total);
        self.last_visible = Some(visible_count);
        self.wheel_accum = 0.0;
        moved
    }

    /// Manually steps the visible window by `delta` (`-1` or `+1`), pinning the new offset so it
    /// stays put across unrelated UI activity until Space navigation occurs.
    pub fn step(&mut self, b: &Browser, sidebar_width: f32, delta: isize) -> bool {
        let w = self.window(b, sidebar_width);
        if !w.overflowing {
            self.offset = 0;
            self.last_active = Some(b.active_space);
            self.last_count = Some(w.total);
            self.last_visible = Some(w.visible_count);
            return false;
        }
        let max_off = w.total.saturating_sub(w.visible_count);
        let next = (w.offset as isize + delta).clamp(0, max_off as isize) as usize;
        self.last_active = Some(b.active_space);
        self.last_count = Some(w.total);
        self.last_visible = Some(w.visible_count);
        if next == self.offset && w.offset == next {
            return false;
        }
        self.offset = next;
        true
    }

    /// Resets transient drag-scroll state when a new drag begins.
    pub fn on_drag_start(&mut self) {
        self.drag_arrow = None;
        self.drag_scrolled = false;
    }

    /// Stops any pending drag-over-arrow auto-scroll timer immediately.
    pub fn stop_drag_arrow(&mut self) -> bool {
        self.drag_arrow.take().is_some()
    }

    /// True while a Space dot has crossed the 6pt threshold and is actively lifted for reorder.
    pub fn is_reordering(&self) -> bool {
        self.reorder.is_some_and(|r| r.active)
    }

    /// Clears any pending or active Space dot reorder drag. Returns `true` iff it was lifted/active.
    pub fn cancel_reorder(&mut self) -> bool {
        self.reorder.take().is_some_and(|r| r.active)
    }

    /// Minimally adjusts `offset` so the Space at `target_idx` is visible in the footer window.
    pub fn reveal_index(&mut self, b: &Browser, sidebar_width: f32, target_idx: usize) -> bool {
        let w = self.window(b, sidebar_width);
        let next = if w.overflowing {
            reveal_offset(w.offset, target_idx, w.visible_count, w.total)
        } else {
            0
        };
        let moved = self.offset != next;
        self.offset = next;
        self.last_active = Some(b.active_space);
        self.last_count = Some(w.total);
        self.last_visible = Some(w.visible_count);
        moved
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
        s.space_dot_rects.clear();
        if let Some(d) = &mut s.drag
            && matches!(d.over, Some(Spot::Space(_)))
        {
            d.over = None;
        }
    }
    moved
}

/// Handles wheel/trackpad scrolling over the Spaces dot strip.
pub fn on_wheel(s: &mut State, ev: WheelEvent, reduced_motion: bool, tx: &mut Tx) -> bool {
    let w = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
    if !w.overflowing {
        s.spaces_footer.wheel_accum = 0.0;
        return false;
    }
    match ev.phase {
        GesturePhase::Began => {
            s.spaces_footer.wheel_accum = 0.0;
        }
        GesturePhase::Ended => {
            s.spaces_footer.wheel_accum = 0.0;
            return true;
        }
        GesturePhase::Moved => {}
    }
    if ev.precise && ev.momentum {
        // Consume post-lift trackpad inertia so it never leaks to parent scrollviews or overshoots.
        return true;
    }
    // Rune wheel convention: positive dx/dy moves content right/down; negative reveals later items.
    let raw = if ev.dx.abs() >= ev.dy.abs() { ev.dx } else { ev.dy };
    if raw == 0.0 {
        return true;
    }
    let mut moved = false;
    if ev.precise {
        s.spaces_footer.wheel_accum += -raw;
        while s.spaces_footer.wheel_accum >= TRACKPAD_STEP_PTS {
            s.spaces_footer.wheel_accum -= TRACKPAD_STEP_PTS;
            if step_manual(s, 1) {
                moved = true;
            } else {
                s.spaces_footer.wheel_accum = 0.0;
                break;
            }
        }
        while s.spaces_footer.wheel_accum <= -TRACKPAD_STEP_PTS {
            s.spaces_footer.wheel_accum += TRACKPAD_STEP_PTS;
            if step_manual(s, -1) {
                moved = true;
            } else {
                s.spaces_footer.wheel_accum = 0.0;
                break;
            }
        }
    } else if ev.notch || raw.abs() >= WHEEL_STEP_PTS {
        s.spaces_footer.wheel_accum = 0.0;
        let dir = if raw < 0.0 { 1 } else { -1 };
        moved = step_manual(s, dir);
    } else {
        s.spaces_footer.wheel_accum += -raw;
        if s.spaces_footer.wheel_accum >= WHEEL_STEP_PTS {
            s.spaces_footer.wheel_accum = 0.0;
            moved = step_manual(s, 1);
        } else if s.spaces_footer.wheel_accum <= -WHEEL_STEP_PTS {
            s.spaces_footer.wheel_accum = 0.0;
            moved = step_manual(s, -1);
        }
    }
    if moved {
        if reduced_motion {
            tx.instant();
        } else {
            tx.animated();
        }
    }
    true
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

/// Updates a Space dot reorder drag's clamped rail position, live target slot, invalid-drop flag,
/// and overflow edge auto-scroll arming from the current pointer coordinates (main-window space).
fn update_reorder_from_point(s: &mut State, cur_x: f32, cur_y: f32, tx: &mut Tx) {
    let w = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
    let stride = w.stride();
    let normal_count = s.b.normal_space_count();
    if normal_count <= 1 {
        return;
    }
    let vis_normal = visible_normal_count(s, w).max(1);
    let max_rel_x = (vis_normal.saturating_sub(1)) as f32 * stride;
    let sb_w = s.theme.layout.sidebar_width;

    let Some(r) = &mut s.spaces_footer.reorder else { return };
    r.cur_x = cur_x;
    r.dx = cur_x - r.start_x;
    r.dy = cur_y - r.start_y;

    let outside_y = r.dy.abs() > REORDER_VERTICAL_LIMIT;
    let outside_x = cur_x < r.sb_x - REORDER_SIDEBAR_SLACK_X || cur_x > r.sb_x + sb_w + REORDER_SIDEBAR_SLACK_X;
    r.invalid = outside_y || outside_x;

    let rel_x = (cur_x - r.grab_x) - r.rail_left;
    r.rail_x = rel_x.clamp(0.0, max_rel_x);

    if r.invalid {
        r.target_index = r.orig_index.min(normal_count - 1);
        r.edge_dir = 0;
        return;
    }

    let vis_slot = if stride > 0.0 {
        (r.rail_x / stride).round() as usize
    } else {
        0
    };
    r.target_index = (w.offset + vis_slot).min(normal_count - 1);

    let want_edge: i8 = if w.overflowing {
        let can_left = w.can_prev;
        let can_right = w.offset + w.visible_count < normal_count;
        if can_left && cur_x <= r.rail_left + 8.0 {
            -1
        } else if can_right && cur_x >= r.rail_left + vis_normal as f32 * stride - 8.0 {
            1
        } else {
            0
        }
    } else {
        0
    };
    if want_edge != r.edge_dir {
        r.edge_dir = want_edge;
        r.edge_since = f64::NAN;
        r.edge_repeated = false;
        if want_edge != 0 {
            tx.wake_after(Duration::from_millis((DRAG_ARROW_HOLD_SECS * 1000.0) as u64));
        }
    }
}

/// Advances overflow edge auto-scroll while dragging a Space dot near the left/right rail edge.
/// Returns `true` when the UI needs a redraw. Zero work when idle (`reorder.is_none()`).
pub fn step_reorder_edge_scroll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let Some(r) = s.spaces_footer.reorder else { return false };
    if !r.active || r.invalid || r.edge_dir == 0 {
        return false;
    }
    let dir = r.edge_dir;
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
    if r.edge_since.is_nan() {
        if let Some(r) = &mut s.spaces_footer.reorder {
            r.edge_since = clock;
        }
        tx.wake_after(Duration::from_millis((DRAG_ARROW_HOLD_SECS * 1000.0).round() as u64));
        return false;
    }
    let wait = if r.edge_repeated { DRAG_ARROW_REPEAT_SECS } else { DRAG_ARROW_HOLD_SECS };
    let elapsed = clock - r.edge_since;
    if elapsed + 1e-6 < wait {
        let rem = ((wait - elapsed) * 1000.0).ceil().max(16.0) as u64;
        tx.wake_after(Duration::from_millis(rem));
        return false;
    }
    let moved = step_manual(s, dir as isize);
    let cur_x = s.spaces_footer.reorder.map(|r| r.cur_x).unwrap_or(0.0);
    let cur_y = s.spaces_footer.reorder.map(|r| r.start_y + r.dy).unwrap_or(0.0);
    if moved {
        let w2 = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
        let stride = w2.stride();
        let vis_normal = visible_normal_count(s, w2).max(1);
        let max_rel_x = (vis_normal.saturating_sub(1)) as f32 * stride;
        let still_can = if dir < 0 {
            w2.can_prev
        } else {
            w2.overflowing && w2.offset + w2.visible_count < normal_count
        };
        if let Some(r) = &mut s.spaces_footer.reorder {
            r.rail_x = ((cur_x - r.grab_x) - r.rail_left).clamp(0.0, max_rel_x);
            let vis_slot = if stride > 0.0 {
                (r.rail_x / stride).round() as usize
            } else {
                0
            };
            r.target_index = (w2.offset + vis_slot).min(normal_count.saturating_sub(1));
            if still_can {
                r.edge_since = clock;
                r.edge_repeated = true;
                tx.wake_after(Duration::from_millis((DRAG_ARROW_REPEAT_SECS * 1000.0).round() as u64));
            } else {
                r.edge_dir = 0;
            }
        }
        let _ = cur_y;
    } else if let Some(r) = &mut s.spaces_footer.reorder {
        r.edge_dir = 0;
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
    let r = s.spaces_footer.reorder.filter(|r| r.active && !r.invalid)?;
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

/// The active Space's selection ring, like the colour picker's swatch ring: 1.5pt, with a clear
/// gap between it and the dot it holds. `size` is the ring's outer diameter.
fn selection_ring(id: SpaceId, ring: Color, size: f32) -> El {
    row()
        .key(format!("space-ring-{}", id.0))
        .size(size, size)
        .radius(size * 0.5)
        .center()
        .shrink_by(0.0)
        .edge((1.5, ring))
}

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
    let rest = if l.dark { l.ink.alpha(0.82) } else { crate::view::sidebar_icon(l) };
    let mut glyph_el = icon(glyph, 16.0).color(rest);
    if !l.dark {
        glyph_el = glyph_el.group_color(l.ink);
    }
    let mut b = row()
        .key(key)
        .size(width, 28.0)
        .center()
        .radius(7.0)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .shrink_by(0.0)
        .hover_group()
        .hover_fill(if l.dark { l.wash(0.08) } else { crate::view::sidebar_hover(l) })
        .cursor(if dragging { Cursor::Grabbing } else { Cursor::Pointer })
        .on_press(f)
        .child(glyph_el);
    if !dragging {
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

fn chevron_button(
    s: &State,
    l: &Look,
    key: &'static str,
    label: &'static str,
    glyph: &'static rune::Icon,
    dir: i8,
    enabled: bool,
    width: f32,
    reduced_motion: bool,
    dock_above: bool,
) -> El {
    let dragging = s.drag.is_some();
    let reordering = s.spaces_footer.is_reordering();
    let any_drag = dragging || reordering;
    let armed = (dragging && enabled && s.spaces_footer.drag_arrow.is_some_and(|h| h.dir == dir))
        || (reordering && enabled && s.spaces_footer.reorder.is_some_and(|r| !r.invalid && r.edge_dir == dir));
    let icon_color = if !enabled {
        l.muted.alpha(if l.dark { 0.28 } else { 0.26 })
    } else if armed {
        l.ink
    } else if l.dark {
        l.ink.alpha(0.76)
    } else {
        crate::view::sidebar_icon(l)
    };
    let mut glyph_el = icon(glyph, 13.5).color(icon_color);
    if enabled && !l.dark {
        glyph_el = glyph_el.group_color(l.ink);
    }
    let mut btn = row()
        .key(key)
        .transition(Transition::none())
        .instant_changes()
        .size(width, 28.0)
        .center()
        .radius(6.0)
        .role("button")
        .label(label)
        .shrink_by(0.0)
        .child(glyph_el);

    if armed {
        btn = btn.fill(if l.dark { l.wash(0.12) } else { l.ink.alpha(0.08) });
    }
    if enabled {
        btn = btn
            .focusable(true)
            .press_on_return()
            .hover_group()
            .cursor(if any_drag { Cursor::Grabbing } else { Cursor::Pointer })
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                if step_manual(s, dir as isize) {
                    if reduced_motion {
                        tx.instant();
                    } else {
                        tx.animated();
                    }
                }
            });
        if !any_drag {
            btn = hint(
                btn.hover_fill(if l.dark { l.wash(0.08) } else { crate::view::sidebar_hover(l) }),
                label,
                None,
                dock_above,
            );
        }
    } else {
        btn = btn.disabled(true);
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
    if s.drag.is_some() || s.spaces_footer.reorder.is_some_and(|r| r.active) {
        return view_inner(s, l, reduced_motion, dock_above);
    }
    use std::hash::{Hash, Hasher};
    let night = s.b.in_private() && crate::private::is_night(s);
    let theirs_key = if night { Look::new(&s.theme, s.theme.space_color(0)).fingerprint() } else { l.fingerprint() };
    let w = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for sp in &s.b.spaces {
        // The colour as drawn, so a palette change in the theme counts too.
        (sp.id.0, &sp.name, sp.private, sp.color(&s.theme), sp.color(&l.t)).hash(&mut h);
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
    let version = (l.fingerprint(), theirs_key, s.b.active_space.0, s.theme.layout.sidebar_width.to_bits(), w.offset, flags, h.finish());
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
    let active_reorder = s.spaces_footer.reorder.filter(|r| r.active);
    let any_drag = dragging || active_reorder.is_some();
    let w = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
    let range = w.range();
    let stride = w.stride();
    let total_spaces = s.b.spaces.len();
    let normal_count = s.b.normal_space_count();

    let mut strip = row()
        .key("spaces-strip")
        .ml(if w.overflowing { -w.layout.leading_outset } else { 0.0 })
        .gap(if w.overflowing { w.layout.dot_gap_overflow } else { w.layout.dot_gap_fit })
        .center_y()
        .shrink_by(0.0)
        .on_wheel(move |s: &mut State, ev: WheelEvent, tx: &mut Tx| on_wheel(s, ev, reduced_motion, tx));

    if w.overflowing {
        strip = strip.child(chevron_button(
            s,
            l,
            "spaces-prev",
            "Previous spaces",
            &icons::CHEVRON_LEFT,
            -1,
            w.can_prev,
            w.layout.arrow_w,
            reduced_motion,
            dock_above,
        ));
    }

    // Build visible preview order and stable layout order when actively reordering a Space dot.
    // Keeping the dragged dot mounted in its original relative slot lets Rune's `El::offset` slide
    // neighboring dots smoothly aside and keeps pointer capture alive across overflow auto-scroll.
    let (visible_layout, visible_preview): (Vec<usize>, Vec<usize>) = if let Some(r) = active_reorder {
        let mut preview_all: Vec<usize> = (0..total_spaces).collect();
        if !r.invalid
            && r.orig_index < total_spaces
            && s.b.spaces[r.orig_index].id == r.id
            && !s.b.spaces[r.orig_index].private
        {
            let target = r.target_index.min(normal_count.saturating_sub(1));
            let moved = preview_all.remove(r.orig_index);
            preview_all.insert(target, moved);
        }
        let mut vis_prev: Vec<usize> = preview_all[range.clone()].to_vec();
        if let Some(orig) = s.b.spaces.iter().position(|sp| sp.id == r.id)
            && !vis_prev.contains(&orig)
            && !vis_prev.is_empty()
        {
            if orig < range.start {
                vis_prev[0] = orig;
            } else {
                let last = vis_prev.len() - 1;
                vis_prev[last] = orig;
            }
        }
        let mut vis_layout = vis_prev.clone();
        vis_layout.sort_unstable();
        (vis_layout, vis_prev)
    } else {
        let idxs: Vec<usize> = range.clone().collect();
        (idxs.clone(), idxs)
    };

    for (layout_slot, &sp_idx) in visible_layout.iter().enumerate() {
        let sp = &s.b.spaces[sp_idx];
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
        let inner = if sp.private {
            let d = crate::private::dot(l, current);
            if current {
                selection_ring(id, crate::private::mark(l), 25.0).child(d)
            } else {
                d
            }
        } else if is_lifted {
            let ring = if l.dark { c.alpha(0.0) } else { crate::look::mix_oklab(c, l.ink, 0.34) };
            el().key(format!("space-dot-{}", id.0))
                .size(13.0, 13.0)
                .radius(6.5)
                .fill(c)
                .border(1.0, ring)
                .scale_motion(motion)
        } else if current {
            // The colour picker's selection: a ring a shade deeper than the colour, held off the
            // dot by a gap. Keyboard focus draws its accent ring outside the 28pt button, so the
            // two never merge.
            let edge = if l.dark { c.alpha(0.0) } else { crate::look::mix_oklab(c, l.ink, 0.34) };
            selection_ring(id, crate::look::mix_oklab(c, l.ink, 0.48), 20.0)
                .scale(if over { 1.22 } else { 1.0 })
                .scale_motion(motion)
                .child(el().key(format!("space-dot-{}", id.0)).size(12.0, 12.0).radius(6.0).fill(c).border(1.0, edge))
        } else {
            let ring = if l.dark { c.alpha(0.8) } else { crate::look::mix_oklab(c, l.ink, 0.34) };
            let dot_fill = if over { c } else { c.alpha(if l.dark { 0.0 } else { 0.45 }) };
            let dot_border = if over { (1.0, ring) } else { (1.5, ring) };
            el().key(format!("space-dot-{}", id.0))
                .size(10.0, 10.0)
                .radius(5.0)
                .fill(dot_fill)
                .edge(dot_border)
                .scale(if over { 1.32 } else { 1.0 })
                .scale_motion(motion)
        };
        let inner = if asks {
            el()
                .key(format!("space-asks-{}", id.0))
                .size(16.0, 16.0)
                .child(row().size(16.0, 16.0).center().child(inner).absolute(0.0, 0.0))
                .child(el().size(7.0, 7.0).radius(3.5).fill(l.command_tone().ink).border(1.5, l.page).absolute(10.0, 0.0))
        } else {
            inner
        };
        let mut dot = row()
            .key(format!("space-{}", id.0))
            .transition(Transition::none())
            .instant_changes()
            .role("button")
            .label(label)
            .checked(current)
            .position_in_set(sp_idx + 1, total_spaces)
            .focusable(true)
            .press_on_return()
            .size(DOT_SIZE, DOT_SIZE)
            .center()
            .radius(DOT_SIZE * 0.5)
            .shrink_by(0.0)
            .cursor(if any_drag { Cursor::Grabbing } else { Cursor::Pointer })
            .on_press(move |s: &mut State| s.switch_space(id))
            .child(inner);

        if let Some(r) = active_reorder {
            if is_lifted {
                let offset_x = r.rail_x - layout_slot as f32 * stride;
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
                if r.invalid {
                    dot = dot.opacity(0.62);
                }
            } else {
                let preview_slot = visible_preview.iter().position(|&idx| idx == sp_idx).unwrap_or(layout_slot);
                let shift_x = (preview_slot as f32 - layout_slot as f32) * stride;
                dot = dot.offset(shift_x, 0.0).offset_motion(slide_motion);
            }
        }

        if !sp.private && !dragging {
            if !any_drag {
                dot = dot.on_secondary_press_local(move |s: &mut State, p, tx| {
                    s.open_space_menu(id, p, format!("space-{}", id.0), tx);
                });
            }
            if normal_count > 1 {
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
                                let w = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
                                let vis_idx = orig_index.saturating_sub(w.offset);
                                let stride = w.stride();
                                let grab_x = d.start_x.clamp(0.0, DOT_SIZE);
                                let rail_left = (main_pt[0] - grab_x) - vis_idx as f32 * stride;
                                let sb_x = rail_left - 10.0 - w.dot_inset();
                                s.spaces_footer.reorder = Some(SpaceReorderDrag {
                                    id,
                                    orig_index,
                                    target_index: orig_index,
                                    start_x: main_pt[0],
                                    start_y: main_pt[1],
                                    rail_left,
                                    sb_x,
                                    grab_x,
                                    cur_x: main_pt[0],
                                    dx: 0.0,
                                    dy: 0.0,
                                    rail_x: vis_idx as f32 * stride,
                                    active: false,
                                    invalid: false,
                                    edge_dir: 0,
                                    edge_since: f64::NAN,
                                    edge_repeated: false,
                                });
                            }
                            rune::Phase::Move => {
                                let Some(cur) = s.spaces_footer.reorder else { return };
                                if cur.id != id {
                                    return;
                                }
                                let dx = main_pt[0] - cur.start_x;
                                let dy = main_pt[1] - cur.start_y;
                                if !cur.active {
                                    if dx.abs() < REORDER_THRESHOLD {
                                        if let Some(r) = &mut s.spaces_footer.reorder {
                                            r.cur_x = main_pt[0];
                                            r.dx = dx;
                                            r.dy = dy;
                                        }
                                        return;
                                    }
                                    if let Some(r) = &mut s.spaces_footer.reorder {
                                        r.active = true;
                                    }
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
                                update_reorder_from_point(s, main_pt[0], main_pt[1], tx);
                                if reduced_motion {
                                    tx.instant();
                                } else {
                                    tx.animated();
                                }
                            }
                            rune::Phase::Up => {
                                let Some(r) = s.spaces_footer.reorder.take() else { return };
                                if r.id != id {
                                    return;
                                }
                                if r.active {
                                    s.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(false));
                                    if !d.cancelled() && !r.invalid && r.target_index != r.orig_index {
                                        s.commit_space_reorder(id, r.target_index);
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
        if over {
            let halo_ring = if l.dark { c.alpha(0.78) } else { crate::look::mix_oklab(c, l.ink, 0.20).alpha(0.74) };
            dot = dot.fill(c.alpha(if l.dark { 0.26 } else { 0.25 })).border(1.0, halo_ring);
        } else if !any_drag {
            dot = hint(
                dot.hover_fill(if l.dark { l.wash(0.08) } else { crate::view::sidebar_hover(l) }),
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
        strip = strip.child(dot);
    }

    if w.overflowing {
        strip = strip.child(chevron_button(
            s,
            l,
            "spaces-next",
            "Next spaces",
            &icons::CHEVRON_RIGHT,
            1,
            w.can_next,
            w.layout.arrow_w,
            reduced_motion,
            dock_above,
        ));
    }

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
        plus = plus
            .fill(if l.dark { l.ink.alpha(0.14) } else { crate::view::sidebar_active_fill() })
            .shade(l.shadow_tab);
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
        palette = palette
            .fill(if l.dark { l.ink.alpha(0.14) } else { crate::view::sidebar_active_fill() })
            .shade(l.shadow_tab);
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
        gear = gear
            .fill(if l.dark { l.ink.alpha(0.14) } else { crate::view::sidebar_active_fill() })
            .shade(l.shadow_tab);
    }

    let trailing = row()
        .key("spaces-trailing")
        .gap(w.layout.trailing_gap)
        .center_y()
        .shrink_by(0.0)
        .child(if dragging { drag::nowhere(s, plus) } else { plus })
        .child(if dragging { drag::nowhere(s, palette) } else { palette })
        .child(if dragging { drag::nowhere(s, gear) } else { gear });

    row()
        .key("spaces")
        .w_full()
        .h(FOOTER_HEIGHT)
        .center_y()
        .transition(Transition::none())
        .child(strip)
        .child(spacer())
        .child(trailing)
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn reveal_offset_is_minimal_and_clamped() {
        assert_eq!(reveal_offset(0, 0, 4, 10), 0);
        assert_eq!(reveal_offset(0, 3, 4, 10), 0);
        assert_eq!(reveal_offset(0, 4, 4, 10), 1);
        assert_eq!(reveal_offset(0, 9, 4, 10), 6);
        assert_eq!(reveal_offset(6, 5, 4, 10), 5);
        assert_eq!(reveal_offset(6, 0, 4, 10), 0);
        assert_eq!(reveal_offset(9, 2, 4, 4), 0);
    }
}
