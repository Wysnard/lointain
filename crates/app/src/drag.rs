//! Dragging tabs in the sidebar: where a drop would land, and landing it.
//!
//! A tab row or a pin tile carries its `TabId` as Rune's in-app drag payload. The rows, the
//! tiles, the empty room under them and the space dots are drop targets. Each target turns the
//! pointer into a [`Spot`] while it hovers (the view draws it) and lands the tab there on
//! release, all through one model step, `Browser::place_tab`.

use lointain_core::{SpaceId, TabId};
use rune::{DragPayload, El, PayloadHover, PointerEvent, Tx};

use crate::state::State;

/// A press must travel this far (points) before it becomes a drag: less is a click, so a hand
/// that wobbles while clicking still selects the tab.
pub const THRESHOLD: f32 = 6.0;

/// Where a drop would land.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// In the current space, before the tab at `gap` of the pinned or today list as drawn
    /// (the dragged tab still in it); `gap == len` is the end.
    Gap { pinned: bool, gap: usize },
    /// Another space, by its dot.
    Space(SpaceId),
}

/// The drag in progress.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    pub tab: TabId,
    pub over: Option<Spot>,
    /// The last slot the pointer was over: the sidebar's edges keep it (they lie between
    /// targets, and a drop there lands where the line still shows).
    pub last: Option<Spot>,
    /// Where the pointer last was over the sidebar (window points): the lifted card follows it.
    pub at: Option<[f32; 2]>,
    /// Where in the row or tile the hand took hold, so the card stays under the hand at that
    /// same point.
    pub grab: [f32; 2],
}

impl Drag {
    /// A drag of `tab` held over `spot` (headless scenes).
    pub fn at(tab: TabId, spot: Spot) -> Drag {
        Drag { tab, over: Some(spot), last: Some(spot), at: None, grab: [110.0, 17.0] }
    }
}

/// The tab a payload carries, if it is one of ours.
pub fn tab_of(p: &DragPayload) -> Option<TabId> {
    p.downcast_ref::<TabId>().copied()
}

/// A tab row or tile as a drag source: past the threshold it lifts its tab.
///
/// Rune's own drag preview is switched off: the sidebar draws the lifted card itself (see
/// `view::lifted`), where it can keep it inside the sidebar. Rune's preview follows the pointer
/// anywhere, and over the page the page's own window would cover it.
pub fn source(e: El, id: TabId) -> El {
    e.drag_threshold(THRESHOLD)
        // Built only when a drag starts, not on every redraw of every row.
        .on_drag_payload(move |_: &State| Some(DragPayload::new(id)))
        .drag_preview_opacity(0.0)
        .on_payload_drag_start(move |s: &mut State, _p: &DragPayload, tx: &mut Tx| {
            let info = tx.active_app_drag();
            let at = info.as_ref().and_then(|d| d.pointer());
            let grab = info.map(|d| d.grab_offset()).unwrap_or([0.0, 0.0]);
            s.drag = Some(Drag { tab: id, over: None, last: None, at, grab });
            s.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(true));
            s.undo = None;
            s.toast.clear_source(lointain_core::toast::ToastSource::MoveTab);
            s.chips = false;
            s.hovered = None;
            s.landed = None;
            tx.animated();
        })
        .on_payload_drag_end(move |s: &mut State, _o, tx: &mut Tx| {
            s.cancel_drag();
            tx.animated();
        })
}

/// A drop target. `takes` says whether it can take this tab at all (a space's own dot cannot,
/// so the drag passes through it); `spot` turns the pointer (local to the target) into where
/// the tab lands.
///
/// Nothing is attached while no tab is held: the targets matter only during a drag, and a redraw
/// of a long sidebar then costs what it did before drag and drop. (A drag's first move rebuilds
/// the view with them in place.)
pub fn target(
    s: &State,
    e: El,
    takes: impl Fn(&State, TabId) -> bool + 'static,
    spot: impl Fn(&State, TabId, PointerEvent) -> Option<Spot> + Clone + 'static,
) -> El {
    if s.drag.is_none() {
        return e;
    }
    let hover = spot.clone();
    e.accepts_payload(move |s: &State, p: &DragPayload| tab_of(p).is_some_and(|t| takes(s, t)))
    .on_payload_hover(move |s: &mut State, h: &PayloadHover, tx: &mut Tx| {
        let Some(t) = tab_of(h.payload()) else { return };
        let at_edge = h.point().is_some_and(|p| p.window_x >= crate::view::sidebar_edge(s) - crate::view::PULL_OUT_MARGIN);
        let next = match h.point() {
            Some(p) if h.over() => hover(s, t, p).filter(|spot| !at_edge || matches!(spot, Spot::Space(_))),
            _ => None,
        };
        if let Some(d) = &mut s.drag {
            // Only a slot in a list is kept: leaving a space's dot must not drop it there. A
            // place that takes no drop (the toolbar, the address, the dots' row, or the sidebar's
            // pull-out boundary) forgets it, so letting go there is "never mind".
            let last = match next {
                Some(n @ Spot::Gap { .. }) => Some(n),
                Some(Spot::Space(_)) => d.last,
                None if h.over() => None,
                None => d.last,
            };
            let at = h.point().map(|p| [p.window_x, p.window_y]).or(d.at);
            if d.over != next || d.last != last || d.at != at {
                d.over = next;
                d.last = last;
                d.at = at;
                tx.animated();
            }
        }
    })
    .on_payload_drop(move |s: &mut State, p: &DragPayload, at: PointerEvent, tx: &mut Tx| {
        let at_edge = at.window_x >= crate::view::sidebar_edge(s) - crate::view::PULL_OUT_MARGIN;
        if let Some(t) = tab_of(p)
            && let Some(dest) = spot(s, t, at)
        {
            // When the pointer is in the pull-out boundary (no reorder line shown), releasing here
            // never silently reorders the list; space chips at the bottom still accept drops.
            if at_edge && matches!(dest, Spot::Gap { .. }) {
                tx.animated();
                return;
            }
            s.drop_tab(t, dest);
        }
        tx.animated();
    })
}

/// The sidebar as a whole: between and around the other targets a drop lands at the last slot
/// shown, so its edges and the room between targets are never dead.
pub fn fallback(s: &State, e: El) -> El {
    target(s, e, |_, _| true, |s, _, _| s.drag.and_then(|d| d.last))
}

/// A place in the sidebar that takes no drop: over it nothing is marked, and letting go there
/// puts the tab back where it was.
pub fn nowhere(s: &State, e: El) -> El {
    target(s, e, |_, _| true, |_, _, _| None)
}

/// How many pin cells fit in one row of the pins grid `width` wide (cells are at least
/// `PIN_CELL` wide and share the row).
pub const PIN_CELL: f32 = 54.0;
pub fn pins_per_row(width: f32) -> usize {
    ((width / PIN_CELL).floor() as usize).max(1)
}

/// Which cell (`0..n`) of the pins grid at rest contains `(x, y)`, or `None` when empty or out
/// of the grid's vertical bounds.
pub fn pin_cell_at(n: usize, per: usize, width: f32, row_h: f32, x: f32, y: f32) -> Option<usize> {
    if n == 0 || y < 0.0 {
        return None;
    }
    let rows = n.div_ceil(per);
    let row = (y / row_h).floor() as usize;
    if row >= rows {
        return None;
    }
    let k = (n - row * per).min(per);
    let w = width / k as f32;
    let col = ((x / w).floor().max(0.0) as usize).min(k - 1);
    Some(row * per + col)
}

/// The gap in the pinned list a point picks, from the grid as it is at rest (`n` tiles, `per`
/// to a row, rows `row_h` tall, `width` wide), not from the tiles as they slide to make room:
/// a hand that holds still keeps its slot. The near half of a tile drops before it.
pub fn pin_gap(n: usize, per: usize, width: f32, row_h: f32, x: f32, y: f32) -> usize {
    if n == 0 {
        return 0;
    }
    let rows = n.div_ceil(per);
    let row = ((y / row_h).floor().max(0.0) as usize).min(rows - 1);
    let k = (n - row * per).min(per);
    let w = width / k as f32;
    let col = ((x / w).floor().max(0.0) as usize).min(k - 1);
    row * per + gap_at(col, x - col as f32 * w, w)
}

/// The gap a pointer picks over item `i` of a list laid out along one axis: the near half of
/// the item drops before it, the far half after it.
pub fn gap_at(i: usize, along: f32, size: f32) -> usize {
    if along < size / 2.0 { i } else { i + 1 }
}

/// The index `Browser::place_tab` wants for a gap drawn with the dragged tab still in the list.
/// `None` when the drop would leave the tab where it is.
pub fn index_for(list: &[TabId], tab: TabId, gap: usize) -> Option<usize> {
    place_index(list, tab, gap, false)
}

/// Like [`index_for`], but when `in_split` is true a drop onto a sidebar gap always lands
/// (unsplitting the tab) even if its array index in `list` does not change.
pub fn place_index(list: &[TabId], tab: TabId, gap: usize, in_split: bool) -> Option<usize> {
    match list.iter().position(|t| *t == tab) {
        Some(j) if !in_split && (gap == j || gap == j + 1) => None,
        Some(j) if j < gap => Some(gap - 1),
        _ => Some(gap),
    }
}

/// A move to another space that its note can undo: where the tab was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undo {
    pub tab: TabId,
    pub space: SpaceId,
    pub pinned: bool,
    pub index: usize,
    /// It was the page on screen.
    pub active: bool,
    /// The note that offers it: the offer goes when the note does.
    pub note: String,
}

impl State {
    /// Lands a dragged tab. A drop on the space's own place is nothing; one on another space
    /// keeps the tab's pin, going to the end of the pins or the top of today's tabs there.
    pub fn drop_tab(&mut self, tab: TabId, at: Spot) {
        let Some(from) = self.b.tab(tab).map(|t| t.space) else { return };
        let was_pinned = self.b.space(from).is_some_and(|s| s.pinned.contains(&tab));
        let back = self.b.space(from).and_then(|s| {
            let list = if was_pinned { &s.pinned } else { &s.tabs };
            list.iter().position(|t| *t == tab).map(|i| (from, was_pinned, i, s.active == Some(tab)))
        });
        let in_split = self.b.space(from).is_some_and(|s| s.split_of(tab).is_some());
        let (space, pinned, index) = match at {
            Spot::Gap { pinned, gap } => {
                let cur = self.b.current();
                let list = if pinned { &cur.pinned } else { &cur.tabs };
                let Some(mut i) = place_index(list, tab, gap, in_split) else { return };
                // When dragging the pinned half of a mixed pin pair into today's list, its
                // unpinned partner is hidden in `cur.tabs` until `unsplit` runs below. If that
                // hidden partner sits immediately before `gap`, inserting at `gap` would let the
                // unhidden partner appear ahead of `tab` (pushing `tab` one row below the slot).
                if !pinned
                    && was_pinned
                    && let Some(partner) = cur.split_of(tab).and_then(|x| x.partner(tab))
                    && let Some(pi) = cur.tabs.iter().position(|t| *t == partner)
                    && pi + 1 == i
                {
                    i = pi;
                }
                (cur.id, pinned, i)
            }
            Spot::Space(id) => {
                let Some(sp) = self.b.space(id).filter(|_| id != from) else { return };
                (id, was_pinned, if was_pinned { sp.pinned.len() } else { 0 })
            }
        };
        let was_active = self.b.current().active;
        if self.b.place_tab(tab, space, pinned, index).is_err() {
            return;
        }
        // Dragging one tab of a split out to a sidebar slot unsplits it.
        if in_split && space == from {
            let _ = self.b.unsplit(tab);
        }
        self.dirty = true;
        self.landed = Some(tab);
        if let Spot::Space(id) = at {
            let name = self.b.space(id).map(|s| s.name.clone()).unwrap_or_default();
            let note = format!("Moved to {name}");
            self.notify_undo(note.clone());
            // The note offers the way back while it shows (a slip of one dot is easy).
            self.undo = back.map(|(space, pinned, index, active)| Undo { tab, space, pinned, index, active, note });
        }
        // The press that began the drag gave the keys to the browser window: a drop hands them
        // back to the page on screen, as a click on a row does. When that page left (moved to
        // another space) the one taking its place gets made first; with no page left, the
        // browser keeps the keys.
        self.keys_to_page(was_active.is_some());
        if let Spot::Space(_) = at {
            // The chips stay a moment: the dots would put another space under the pointer.
            self.chips = true;
        }
    }

    /// Gives the keys to the page on screen, making it first when needed; with no page here,
    /// the browser takes them when a page had them (`had_page`).
    fn keys_to_page(&mut self, had_page: bool) {
        match self.b.current().active {
            Some(a) => {
                self.ensure_engine_tab(a);
                self.engine.send(lointain_engine::Command::FocusPage(a.0));
            }
            None if had_page => self.engine.send(lointain_engine::Command::FocusUi),
            None => {}
        }
    }

    /// Puts back the tab the last drop moved to another space, where it was, and selects it
    /// again when it was the page on screen.
    pub fn undo_move(&mut self) {
        let Some(u) = self.undo.take() else { return };
        self.dismiss_toast();
        let had_page = self.b.current().active.is_some();
        // Its old list may have changed since (a tab closed there): the end is as near as it gets.
        let room = self.b.space(u.space).map(|s| if u.pinned { s.pinned.len() } else { s.tabs.len() }).unwrap_or(0);
        if self.b.place_tab(u.tab, u.space, u.pinned, u.index.min(room)).is_err() {
            return;
        }
        self.dirty = true;
        self.landed = Some(u.tab);
        if u.active && u.space == self.b.active_space {
            self.select(u.tab);
        } else {
            // Undone from the space it had gone to: the page that takes its place there gets
            // made and the keys, as after a drop.
            self.keys_to_page(had_page);
        }
    }
}

/// Why an active tab drag or divider drag was interrupted from outside the gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragInterrupt {
    /// Cancel any active tab or divider drag (e.g. hiding sidebar, deleting space, ending private).
    Cancel,
    /// A tab closed: cancel if it was the dragged tab or if a held divider's split ended.
    TabClosed(TabId),
    /// Space switched by key: cancel a held divider, keep a tab drag alive with hover cleared.
    SwitchSpace,
    /// Active split ended: cancel a held divider.
    SplitEnded,
}

/// Vertical padding of sidebar today-list cells, shared between `view.rs` and `drag.rs` so
/// hit-testing and slot hysteresis never drift from layout.
pub const ROW_TOP_FIRST: f32 = 6.0;
pub const ROW_PAD_Y: f32 = 1.0;

/// Total height of a sidebar today-list cell (`first` has extra top padding for the first row).
pub fn row_cell_h(row_h: f32, first: bool) -> f32 {
    (if first { ROW_TOP_FIRST } else { ROW_PAD_Y }) + row_h + ROW_PAD_Y
}

/// Content-space vertical range `(top, bottom)` of the open slot drawn at visual row index
/// `vis_slot` inside `tab-list`.
pub fn row_slot_y_range(vis_slot: usize, row_h: f32) -> (f32, f32) {
    let first_h = row_cell_h(row_h, true);
    let step_h = row_cell_h(row_h, false);
    if vis_slot == 0 {
        (0.0, first_h)
    } else {
        let top = first_h + (vis_slot - 1) as f32 * step_h;
        (top, top + step_h)
    }
}

/// Computes the drop gap in a scrolled sidebar today-list from `y_in_list` (content-space y =
/// `pointer_y - list_top + scroll_y`), matching `tab_row` / `split_row` geometry exactly.
/// Returns `None` when the dragged tab is hovering its own `split_row`.
pub fn list_gap_at(
    sp: &lointain_core::Space,
    rendered_rows: &[(usize, TabId)],
    dragged: TabId,
    row_h: f32,
    y_in_list: f32,
) -> Option<usize> {
    let n = sp.tabs.len();
    if rendered_rows.is_empty() {
        return Some(n);
    }
    let first_h = row_cell_h(row_h, true);
    let step_h = row_cell_h(row_h, false);
    let (vis, y_in_row, cell_h) = if y_in_list < first_h {
        (0, y_in_list.max(0.0), first_h)
    } else {
        let rest = y_in_list - first_h;
        let idx = 1 + (rest / step_h).floor() as usize;
        if idx >= rendered_rows.len() {
            return Some(n);
        }
        (idx, rest - (idx - 1) as f32 * step_h, step_h)
    };
    let (raw, id) = rendered_rows[vis];
    if sp.split_of(id).is_some_and(|x| x.has(dragged)) {
        return None;
    }
    let top_gap = if vis == 0 { 0 } else { raw };
    let bottom_gap = rendered_rows.get(vis + 1).map(|&(next_raw, _)| next_raw).unwrap_or(n);
    Some(if y_in_row < cell_h / 2.0 { top_gap } else { bottom_gap })
}

/// Like [`list_gap_at`], but keeps `current_gap` stable while `y_in_list` stays inside the open
/// slot's drawn rect (hysteresis), so nudging a tab up one row and slightly back down never makes
/// the slot jump away from under the hand.
pub fn list_gap_with_hysteresis(
    sp: &lointain_core::Space,
    rendered_rows: &[(usize, TabId)],
    dragged: TabId,
    row_h: f32,
    y_in_list: f32,
    current_gap: Option<usize>,
) -> Option<usize> {
    if let Some(g) = current_gap {
        let vg = rendered_rows.iter().position(|&(raw, _)| raw >= g).unwrap_or(rendered_rows.len());
        let own_row = (sp.split_of(dragged).is_none()).then(|| rendered_rows.iter().position(|&(_, id)| id == dragged)).flatten();
        let vis_slot = match own_row {
            Some(j) if j < vg => vg.saturating_sub(1),
            _ => vg,
        };
        let (top, bot) = row_slot_y_range(vis_slot, row_h);
        if y_in_list >= top && y_in_list <= bot {
            return Some(g);
        }
    }
    list_gap_at(sp, rendered_rows, dragged, row_h, y_in_list)
}

/// Computes the drop gap in today's list during an active drag.
///
/// - When reordering an unsplit tab already in today's list (`own_row = Some(j)`), there are `M`
///   fixed visual cells (`0..M`) whether the slot is open or at the tab's own ghost. Mapping the
///   pointer's visual cell `vis` directly to the slot at `vis` opens the slot the instant the hand
///   crosses into a neighbour (going up, going down, or nudging back), with zero oscillation and
///   so the lifted card never hides a neighbouring row's title.
/// - When dragging a tab from outside today's list (a pin or a split partner), uses
///   [`list_gap_with_hysteresis`] so the inserted slot stays open while the hand is inside it.
pub fn list_gap_for_drag(
    sp: &lointain_core::Space,
    rendered_rows: &[(usize, TabId)],
    dragged: TabId,
    row_h: f32,
    y_in_list: f32,
    current_gap: Option<usize>,
) -> Option<usize> {
    let own_row = sp
        .split_of(dragged)
        .is_none()
        .then(|| rendered_rows.iter().position(|&(_, id)| id == dragged))
        .flatten();
    if let Some(j) = own_row {
        let n = sp.tabs.len();
        let m = rendered_rows.len();
        let first_h = row_cell_h(row_h, true);
        let step_h = row_cell_h(row_h, false);
        let vis = if y_in_list < first_h {
            0
        } else {
            (1 + ((y_in_list - first_h) / step_h).floor() as usize).min(m - 1)
        };
        let gap = if vis < j {
            if vis == 0 { 0 } else { rendered_rows[vis].0 }
        } else if vis == j {
            rendered_rows[j].0
        } else {
            rendered_rows.get(vis + 1).map(|&(next_raw, _)| next_raw).unwrap_or(n)
        };
        return Some(gap);
    }
    list_gap_with_hysteresis(sp, rendered_rows, dragged, row_h, y_in_list, current_gap)
}

/// Which tabs in `sp.tabs` render their own sidebar row (the first tab of a non-pinned split, plus
/// every unsplit tab), paired with their raw index in `sp.tabs`.
pub fn rendered_tab_rows(sp: &lointain_core::Space) -> Vec<(usize, TabId)> {
    sp.tabs
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, id)| match sp.split_of(id) {
            Some(x) if sp.pinned.contains(&x.a) || sp.pinned.contains(&x.b) => false,
            Some(x) => {
                let place = |t: TabId| sp.tabs.iter().position(|p| *p == t);
                id == if place(x.a) < place(x.b) { x.a } else { x.b }
            }
            None => true,
        })
        .collect()
}

/// The tab being dragged, if any.
impl State {
    pub fn dragging(&self) -> Option<TabId> {
        self.drag.map(|d| d.tab)
    }

    /// One central path for every external interruption to a tab drag or split-divider drag.
    pub fn interrupt_drag(&mut self, why: DragInterrupt) {
        match why {
            DragInterrupt::Cancel => {
                if self.drag.is_some() || self.divider_held {
                    self.cancel_drag();
                }
            }
            DragInterrupt::TabClosed(id) => {
                if self.drag.is_some_and(|d| d.tab == id) || (self.divider_held && self.b.active_split().is_none()) {
                    self.cancel_drag();
                }
            }
            DragInterrupt::SplitEnded => {
                if self.divider_held {
                    self.cancel_drag();
                }
            }
            DragInterrupt::SwitchSpace => {
                if self.divider_held {
                    self.cancel_drag();
                } else if let Some(d) = &mut self.drag {
                    // Switching space by key while holding a tab lets you drop it in the new space;
                    // clear the old space's hover slot and drop preview so nothing bleeds across.
                    d.over = None;
                    d.last = None;
                    self.drop_preview = None;
                    self.preview_start = None;
                    self.preview_t = 0.0;
                }
            }
        }
    }

    /// Recomputes `drag.over` when the sidebar tab list scrolls under a stationary pointer during
    /// a drag so the insert line and the drop position never disagree.
    pub fn sync_drag_after_scroll(&mut self) -> bool {
        let scroll = self.tab_list_scroll.get();
        if (scroll - self.tab_list_scroll_seen).abs() < 0.01 {
            return false;
        }
        self.tab_list_scroll_seen = scroll;
        let Some(d) = self.drag else { return false };
        let Some([px, py]) = d.at else { return false };
        let Some([lx, ly, lw, lh]) = self.tab_list_rect else { return false };
        if px < lx || px > lx + lw || py < ly || py > ly + lh {
            return false;
        }
        let at_edge = px >= crate::view::sidebar_edge(self) - crate::view::PULL_OUT_MARGIN;
        let sp = self.b.current();
        let rows = rendered_tab_rows(sp);
        let current_gap = match d.over {
            Some(Spot::Gap { pinned: false, gap }) => Some(gap),
            _ => None,
        };
        let next = if at_edge {
            None
        } else {
            list_gap_for_drag(sp, &rows, d.tab, self.theme.layout.row_height, (py - ly) + scroll, current_gap)
                .map(|gap| Spot::Gap { pinned: false, gap })
        };
        if let Some(d) = &mut self.drag
            && d.over != next
        {
            d.over = next;
            d.last = next;
            return true;
        }
        false
    }

    /// Tears down any active tab drag or split-divider drag and restores page mouse events.
    pub fn cancel_drag(&mut self) {
        let had_mouse_ignore = self.drag.is_some() || self.divider_held;
        self.drag = None;
        self.tab_list_rect = None;
        self.drop_preview = None;
        self.preview_start = None;
        self.preview_t = 0.0;
        self.divider_held = false;
        self.divider_start_share = None;
        if had_mouse_ignore {
            self.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(false));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drop on the tab's own space (by its dot) changes nothing and costs no save.
    #[test]
    fn dropping_on_its_own_space_is_nothing() {
        let mut s = State::demo();
        let t = s.b.current().tabs[0];
        let before = s.b.clone();
        s.dirty = false;
        s.drop_tab(t, Spot::Space(s.b.active_space));
        assert_eq!(s.b, before);
        assert!(!s.dirty);
        assert!(s.toast.is_empty());
    }

    /// The pins grid at rest: 3 to a row, rows 48 tall, 240 wide.
    #[test]
    fn pin_gaps_come_from_the_grid_at_rest() {
        assert_eq!(pins_per_row(238.0), 4);
        // One row of 3: thirds of 80, halves pick the side.
        assert_eq!(pin_gap(3, 3, 240.0, 48.0, 10.0, 10.0), 0);
        assert_eq!(pin_gap(3, 3, 240.0, 48.0, 50.0, 10.0), 1);
        assert_eq!(pin_gap(3, 3, 240.0, 48.0, 239.0, 10.0), 3);
        // Two rows (4 tiles, 3 to a row): the second row holds one tile, full width.
        assert_eq!(pin_gap(4, 3, 240.0, 48.0, 10.0, 60.0), 3);
        assert_eq!(pin_gap(4, 3, 240.0, 48.0, 200.0, 60.0), 4);
        // Below the last row and left of the first tile clamp to the grid.
        assert_eq!(pin_gap(4, 3, 240.0, 48.0, -5.0, 200.0), 3);
        assert_eq!(pin_gap(0, 3, 240.0, 48.0, 100.0, 10.0), 0);
        // Right of the last tile clamps to the end of the list, never past it.
        assert_eq!(pin_gap(3, 3, 240.0, 48.0, 300.0, 10.0), 3);
    }

    #[test]
    fn pin_cell_at_identifies_each_cell_in_grid() {
        assert_eq!(pin_cell_at(0, 4, 240.0, 48.0, 10.0, 10.0), None);
        assert_eq!(pin_cell_at(2, 4, 240.0, 48.0, 10.0, -1.0), None);
        assert_eq!(pin_cell_at(2, 4, 240.0, 48.0, 60.0, 20.0), Some(0));
        assert_eq!(pin_cell_at(2, 4, 240.0, 48.0, 180.0, 20.0), Some(1));
        assert_eq!(pin_cell_at(2, 4, 240.0, 48.0, 60.0, 50.0), None);
        // Two rows (5 cells, 4 per row): row 1 has 1 full-width cell (index 4).
        assert_eq!(pin_cell_at(5, 4, 240.0, 48.0, 200.0, 60.0), Some(4));
    }

    #[test]
    fn gaps_and_indexes() {
        assert_eq!(gap_at(2, 3.0, 34.0), 2);
        assert_eq!(gap_at(2, 20.0, 34.0), 3);
        let l = [TabId(1), TabId(2), TabId(3)];
        // Its own place, either side: nothing to do.
        assert_eq!(index_for(&l, TabId(2), 1), None);
        assert_eq!(index_for(&l, TabId(2), 2), None);
        // Up: the index is the gap. Down: one less, as the tab leaves from above.
        assert_eq!(index_for(&l, TabId(3), 0), Some(0));
        assert_eq!(index_for(&l, TabId(1), 3), Some(2));
        // From another list, the gap as it is.
        assert_eq!(index_for(&l, TabId(9), 3), Some(3));
    }
}
