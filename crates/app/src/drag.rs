//! Dragging tabs in the sidebar: where a drop would land, and landing it.
//!
//! A tab row or a pin tile carries its `TabId` as Rune's in-app drag payload. The rows, the
//! tiles, the empty room under them and the space dots are drop targets. Each target turns the
//! pointer into a [`Spot`] while it hovers (the view draws it) and lands the tab there on
//! release, all through one model step, `Browser::place_tab`.

use lointain_core::{ArchiveId, FolderId, Placement, Section, Space, SpaceId, Tab, TabId};
use rune::{DragPayload, El, PayloadHover, PointerEvent, Tx};

use crate::state::State;

/// A press must travel this far (points) before it becomes a drag: less is a click, so a hand
/// that wobbles while clicking still selects the tab.
pub const THRESHOLD: f32 = 6.0;

/// Seconds a dragged tab must hover over a collapsed folder before auto-expanding it.
pub const HOVER_EXPAND_SECS: f64 = 0.48;

/// What is being dragged in the sidebar or from History: a tab, multiple selected tabs, a whole
/// folder, or history entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragItem {
    Tab(TabId),
    /// Dragging `count` selected sidebar tabs (`lead` is the grabbed tab; full display-ordered
    /// batch is stored in `State::drag_tabs`).
    Tabs { lead: TabId, count: usize },
    Folder(FolderId),
    /// Dragging `count` entries from `lointain://history` (entries stored in `State::history_drag`).
    History(usize),
}

/// Where a drop would land.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// In the current space, before the tab at `gap` of the pinned (`true`) or loose regular
    /// (`false`) list as drawn (the dragged tab still in it); `gap == len` is the end.
    Gap { pinned: bool, gap: usize },
    /// In the current space's loose kept links list at `gap` (`0..=kept.len()`).
    KeptGap(usize),
    /// Drop a tab onto a folder header (`on_header = true`) or at `gap` inside an open folder.
    FolderTab { folder: FolderId, gap: usize, on_header: bool },
    /// Drop a loose kept link onto the centre of another loose kept link to create a new kept folder.
    PairKept(TabId),
    /// Drop a dragged folder at `gap` within `section` (reordering and/or converting all members).
    FolderOrder { section: Section, gap: usize },
    /// Another space, by its dot (retains tab or folder type, never auto-keeps).
    Space(SpaceId),
}

/// The drag in progress.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    pub item: DragItem,
    /// Convenience copy of `TabId` when `item` is `DragItem::Tab` (`TabId(0)` for a folder).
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
        Drag { item: DragItem::Tab(tab), tab, over: Some(spot), last: Some(spot), at: None, grab: [110.0, 17.0] }
    }

    /// A drag of `folder` held over `spot` (headless scenes).
    pub fn folder_at(folder: FolderId, spot: Spot) -> Drag {
        Drag { item: DragItem::Folder(folder), tab: TabId(0), over: Some(spot), last: Some(spot), at: None, grab: [110.0, 17.0] }
    }

    pub fn tab_id(self) -> Option<TabId> {
        match self.item {
            DragItem::Tab(id) => Some(id),
            DragItem::Tabs { .. } | DragItem::Folder(_) | DragItem::History(_) => None,
        }
    }

    pub fn is_multi_tabs(self) -> bool {
        matches!(self.item, DragItem::Tabs { .. })
    }

    /// A multi-tab drag of `count` selected tabs led by `lead` held over `spot` (headless scenes).
    pub fn tabs_at(lead: TabId, count: usize, spot: Spot) -> Drag {
        Drag {
            item: DragItem::Tabs { lead, count },
            tab: lead,
            over: Some(spot),
            last: Some(spot),
            at: None,
            grab: [15.0, 15.0],
        }
    }

    pub fn folder_id(self) -> Option<FolderId> {
        match self.item {
            DragItem::Folder(id) => Some(id),
            DragItem::Tab(_) | DragItem::Tabs { .. } | DragItem::History(_) => None,
        }
    }

    /// A drag of `count` history entries held over `spot` (headless scenes).
    pub fn history_at(count: usize, spot: Spot) -> Drag {
        Drag { item: DragItem::History(count), tab: TabId(0), over: Some(spot), last: Some(spot), at: None, grab: [15.0, 15.0] }
    }
}

/// The item a payload carries, if it is one of ours (tab or folder).
pub fn item_of(p: &DragPayload) -> Option<DragItem> {
    if let Some(&item) = p.downcast_ref::<DragItem>() {
        return Some(item);
    }
    p.downcast_ref::<TabId>().copied().map(DragItem::Tab)
}

/// The tab a payload carries, if it is a single-tab drag.
pub fn tab_of(p: &DragPayload) -> Option<TabId> {
    match item_of(p)? {
        DragItem::Tab(id) => Some(id),
        DragItem::Tabs { .. } | DragItem::Folder(_) | DragItem::History(_) => None,
    }
}

/// The folder a payload carries, if it is a folder drag.
pub fn folder_of(p: &DragPayload) -> Option<FolderId> {
    match item_of(p)? {
        DragItem::Folder(id) => Some(id),
        DragItem::Tab(_) | DragItem::Tabs { .. } | DragItem::History(_) => None,
    }
}

// ---- Sources and drop targets -------------------------------------------------------------------

/// A tab row or tile as a drag source: past the threshold it lifts its tab.
///
/// Rune's own drag preview is switched off: the sidebar draws the lifted card itself (see
/// `view::lifted`), where it can keep it inside the sidebar. Rune's preview follows the pointer
/// anywhere, and over the page the page's own window would cover it.
pub fn source(e: El, id: TabId) -> El {
    e.drag_threshold(THRESHOLD)
        // Built only when a drag starts, not on every redraw of every row.
        .on_drag_payload(move |s: &State| {
            let item = match crate::selection_drag::drag_batch_for(s, id) {
                Some(batch) => DragItem::Tabs { lead: id, count: batch.len() },
                None => DragItem::Tab(id),
            };
            Some(DragPayload::new(item))
        })
        .drag_preview_opacity(0.0)
        .on_payload_drag_start(move |s: &mut State, p: &DragPayload, tx: &mut Tx| {
            let info = tx.active_app_drag();
            let at = info.as_ref().and_then(|d| d.pointer()).map(|pt| crate::sidebar_peek::to_main_point(s, pt));
            let grab = info.map(|d| d.grab_offset()).unwrap_or([0.0, 0.0]);
            let item = match item_of(p) {
                Some(DragItem::Tabs { lead, .. }) => {
                    if let Some(batch) = crate::selection_drag::drag_batch_for(s, lead) {
                        let count = batch.len();
                        s.drag_tabs = batch;
                        DragItem::Tabs { lead, count }
                    } else {
                        s.drag_tabs.clear();
                        DragItem::Tab(id)
                    }
                }
                _ => {
                    s.drag_tabs.clear();
                    DragItem::Tab(id)
                }
            };
            s.drag = Some(Drag { item, tab: id, over: None, last: None, at, grab });
            s.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(true));
            s.hover_preview.dismiss_hard();
            s.dismiss_tab_menu_quiet();
            s.renaming = None;
            s.clear_new_space();
            s.space_dot_rects.clear();
            s.spaces_footer.on_drag_start();
            s.pin_slot_rect = None;
            s.hovered = None;
            s.hovered_folder = None;
            s.landed = None;
            s.drag_folder_hover = None;
            tx.animated();
        })
        .on_payload_drag_end(move |s: &mut State, _o, tx: &mut Tx| {
            s.cancel_drag();
            tx.animated();
        })
}

/// A folder header as a drag source: lifts the whole folder (with all its members).
pub fn folder_source(e: El, id: FolderId) -> El {
    e.drag_threshold(THRESHOLD)
        .on_drag_payload(move |_: &State| Some(DragPayload::new(DragItem::Folder(id))))
        .drag_preview_opacity(0.0)
        .on_payload_drag_start(move |s: &mut State, _p: &DragPayload, tx: &mut Tx| {
            let info = tx.active_app_drag();
            let at = info.as_ref().and_then(|d| d.pointer()).map(|pt| crate::sidebar_peek::to_main_point(s, pt));
            let grab = info.map(|d| d.grab_offset()).unwrap_or([0.0, 0.0]);
            s.drag = Some(Drag { item: DragItem::Folder(id), tab: TabId(0), over: None, last: None, at, grab });
            s.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(true));
            s.hover_preview.dismiss_hard();
            s.dismiss_tab_menu_quiet();
            s.renaming = None;
            s.clear_new_space();
            s.space_dot_rects.clear();
            s.spaces_footer.on_drag_start();
            s.pin_slot_rect = None;
            s.hovered = None;
            s.hovered_folder = None;
            s.landed = None;
            s.drag_folder_hover = None;
            tx.animated();
        })
        .on_payload_drag_end(move |s: &mut State, _o, tx: &mut Tx| {
            s.cancel_drag();
            tx.animated();
        })
}

/// A drop target that accepts either a tab or a folder (`DragItem`).
pub fn item_target(
    s: &State,
    e: El,
    takes: impl Fn(&State, DragItem) -> bool + 'static,
    spot: impl Fn(&State, DragItem, PointerEvent) -> Option<Spot> + Clone + 'static,
) -> El {
    if s.drag.is_none() {
        return e;
    }
    let hover = spot.clone();
    e.accepts_payload(move |s: &State, p: &DragPayload| item_of(p).is_some_and(|it| takes(s, it)))
        .on_payload_hover(move |s: &mut State, h: &PayloadHover, tx: &mut Tx| {
            let Some(it) = item_of(h.payload()) else { return };
            if h.over() {
                s.spaces_footer.stop_drag_arrow();
            }
            let at_edge = matches!(it, DragItem::Tab(_))
                && h.point().is_some_and(|p| {
                    let pt = crate::sidebar_peek::to_main_point(s, [p.window_x, p.window_y]);
                    crate::view::pointer_at_sidebar_edge(s, pt[0])
                });
            let next = match h.point() {
                Some(p) if h.over() => {
                    let pt = crate::sidebar_peek::to_main_point(s, [p.window_x, p.window_y]);
                    let mut p_main = p;
                    p_main.window_x = pt[0];
                    p_main.window_y = pt[1];
                    hover(s, it, p_main).filter(|spot| !at_edge || matches!(spot, Spot::Space(_)))
                }
                _ => None,
            };
            let point = h
                .point()
                .map(|p| crate::sidebar_peek::to_main_point(s, [p.window_x, p.window_y]));
            s.mark_drag_over(it, next, h.over(), point, tx);
        })
        .on_payload_drop(move |s: &mut State, p: &DragPayload, at: PointerEvent, tx: &mut Tx| {
            let Some(it) = item_of(p) else { return };
            let pt = crate::sidebar_peek::to_main_point(s, [at.window_x, at.window_y]);
            let mut at_main = at;
            at_main.window_x = pt[0];
            at_main.window_y = pt[1];
            let at_edge = matches!(it, DragItem::Tab(_)) && crate::view::pointer_at_sidebar_edge(s, at_main.window_x);
            if let Some(dest) = spot(s, it, at_main) {
                if at_edge && !matches!(dest, Spot::Space(_)) {
                    tx.animated();
                    return;
                }
                match it {
                    DragItem::Tab(t) => s.drop_tab_tx(t, dest, tx),
                    DragItem::Tabs { .. } => s.drop_selected_tabs(dest),
                    DragItem::Folder(f) => s.drop_folder(f, dest),
                    DragItem::History(_) => s.drop_history(dest),
                }
            }
            tx.animated();
        })
}

/// A drop place of the sidebar's list, by where it was last laid out: what the mark is read from
/// when the list scrolls under a still hand, which tells Rune's targets nothing.
#[derive(Clone)]
pub struct ListSpot {
    space: SpaceId,
    rect: [f32; 4],
    spot: std::rc::Rc<dyn Fn(&State, DragItem, PointerEvent) -> Option<Spot>>,
}

/// [`item_target`] for a part of the sidebar's list. `key` names it among the others; the element
/// must have no `on_layout` of its own during a drag.
pub fn list_target(
    s: &State,
    key: impl Into<String>,
    e: El,
    takes: impl Fn(&State, DragItem) -> bool + Clone + 'static,
    spot: impl Fn(&State, DragItem, PointerEvent) -> Option<Spot> + Clone + 'static,
) -> El {
    if s.drag.is_none() {
        return e;
    }
    let (key, space) = (key.into(), s.b.active_space);
    let (takes_it, spot_of) = (takes.clone(), spot.clone());
    let read: std::rc::Rc<dyn Fn(&State, DragItem, PointerEvent) -> Option<Spot>> =
        std::rc::Rc::new(move |s, it, p| if takes_it(s, it) { spot_of(s, it, p) } else { None });
    let e = e.on_layout_tx(move |s: &mut State, r: [f32; 4], tx: &mut Tx| {
        let rect = crate::sidebar_peek::to_main_rect(s, r);
        s.list_spots.insert(key.clone(), ListSpot { space, rect, spot: read.clone() });
        tx.live_only();
    });
    item_target(s, e, takes, spot)
}

/// A tab-only drop target (convenience wrapper over [`item_target`]).
pub fn target(
    s: &State,
    e: El,
    takes: impl Fn(&State, TabId) -> bool + 'static,
    spot: impl Fn(&State, TabId, PointerEvent) -> Option<Spot> + Clone + 'static,
) -> El {
    item_target(
        s,
        e,
        move |s, it| matches!(it, DragItem::Tab(t) if takes(s, t)),
        move |s, it, p| match it {
            DragItem::Tab(t) => spot(s, t, p),
            DragItem::Tabs { .. } | DragItem::Folder(_) | DragItem::History(_) => None,
        },
    )
}

/// The sidebar as a whole: between and around the other targets a drop lands at the last slot
/// shown, so its edges and the room between targets are never dead.
pub fn fallback(s: &State, e: El) -> El {
    item_target(s, e, |_, _| true, |s, _, _| s.drag.and_then(|d| d.last))
}

/// A place in the sidebar that takes no drop: over it nothing is marked, and letting go there
/// puts the dragged item back where it was.
pub fn nowhere(s: &State, e: El) -> El {
    item_target(s, e, |_, _| true, |_, _, _| None)
}

/// How many pin cells fit in one row of the pins grid `width` wide (cells are at least
/// `PIN_CELL` wide and share the row).
pub use lointain_ui::pin_tile::PIN_CELL;
// ---- Where a point lands: pins and lists --------------------------------------------------------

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

/// Original placement metadata for a single tab in a bulk move or folder creation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovedTabOrigin {
    pub tab: TabId,
    pub placement: Placement,
    pub index: usize,
    pub fallback_section: Section,
}

/// Restore record for a single tab affected by a bulk close action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClosedTabRestore {
    Removed {
        tab: Tab,
        placement: Placement,
        index: usize,
        fallback_section: Section,
    },
    KeptClosed {
        id: TabId,
        prev_url: String,
        prev_title: String,
    },
}

// ---- Landing a drop, and undoing it -------------------------------------------------------------

/// What an Undo toast reverses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UndoKind {
    /// Moving a single tab across spaces: puts it back in its old space and placement (clamped if
    /// the old list shrank) without clobbering other changes, and stays in the current space.
    MoveTab { tab: TabId, from_space: SpaceId, placement: Placement, index: usize, fallback_section: Section, was_active: bool },
    /// Moving multiple selected tabs across spaces: restores each tab to its original placement,
    /// index, folder membership, splits, and activity without clobbering unrelated edits.
    BulkMoveTabs {
        from_space: SpaceId,
        from_private: bool,
        items: Vec<MovedTabOrigin>,
        splits: Vec<lointain_core::Split>,
        was_active: Option<TabId>,
    },
    /// Creating a folder from selected tabs: restores each member to its original placement, index,
    /// and splits, and removes the newly created folder without clobbering unrelated edits.
    BulkCreateFolder {
        space: SpaceId,
        folder: FolderId,
        private: bool,
        origins: Vec<MovedTabOrigin>,
        splits: Vec<lointain_core::Split>,
    },
    /// Closing multiple selected tabs: re-inserts removed regular tabs at their original placement
    /// and index, reopens kept links, and restores splits and activity without clobbering unrelated work.
    BulkCloseTabs {
        space: SpaceId,
        private: bool,
        entries: Vec<ClosedTabRestore>,
        splits: Vec<lointain_core::Split>,
        was_active: Option<TabId>,
    },
    /// Full browser-model snapshot for Markers actions (conversions, removals, folder operations).
    Snapshot { browser: lointain_core::Browser, expected: Option<Box<lointain_core::Browser>> },
    /// Removed history entries (single delete, bulk delete, or Clear history).
    HistoryRemoved { removed: crate::history_store::Removed },
    /// Letting go of a folder: Undo takes it back from the shelf to its place, however the rest of
    /// the browser changed since, while it is there and so is its Space. `tabs`: its tabs as they
    /// were, in order, for the `splits` that had one and the tab that was active.
    ShelveFolder { archive: ArchiveId, tabs: Vec<TabId>, splits: Vec<lointain_core::Split>, was_active: Option<TabId> },
    /// Letting go of a private folder, which reaches no shelf: Undo puts it back (same addresses,
    /// colour, place) while the session lasts.
    LetGoFolder { space: SpaceId, folder: Box<lointain_core::ArchivedFolder>, position: usize },
    /// Archiving a normal Space: Undo restores that exact archive to its original sidebar index
    /// without touching newer edits in other spaces, and refuses if the archive was permanently deleted.
    ArchiveSpace {
        archive_id: ArchiveId,
        restore_index: usize,
        was_active_space: bool,
    },
    /// Restoring an archived Space: Undo re-archives it under its original archive id and position
    /// only if it has not been modified since restore and another normal Space remains.
    RestoreArchivedSpace {
        space_id: SpaceId,
        archive_id: ArchiveId,
        archive_index: usize,
        archived_at: u64,
        expected_space: Box<Space>,
        expected_tabs: Vec<Tab>,
    },
    /// Reordering normal Spaces in the horizontal footer: restores prior relative order without
    /// overwriting unrelated edits (tabs, names, colours, newly added/archived Spaces, active Space).
    ReorderSpaces {
        prev_order: Vec<SpaceId>,
    },
    /// Renaming a normal Space: restores its previous name without overwriting unrelated edits
    /// (tabs, folders, colours, Space order, newly added/archived Spaces, or active Space).
    RenameSpace {
        space: SpaceId,
        prev_name: String,
        expected_name: String,
    },
}

/// Undo state offered by action toasts (moves, removals, conversions, folders).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undo {
    pub kind: UndoKind,
    /// The toast message offering this undo.
    pub note: String,
    /// Optional tab to animate back into place when undone.
    pub landed: Option<TabId>,
}

impl State {
    /// Captures a reversible snapshot of the current browser model before a mutating action.
    pub fn snapshot_undo(&self, note: impl Into<String>, landed: Option<TabId>) -> Undo {
        Undo { kind: UndoKind::Snapshot { browser: self.b.clone(), expected: None }, note: note.into(), landed }
    }

    /// Lands a dragged tab (headless/programmatic convenience without `Tx`; cannot open inline
    /// pair-folder editor on `Spot::PairKept` — use `drop_tab_tx` when `Tx` is available).
    pub fn drop_tab(&mut self, tab: TabId, at: Spot) {
        let Some(from) = self.b.tab(tab).map(|t| t.space) else { return };
        let cur_id = self.b.active_space;
        // To another Space: a busy page is asked about first (`jars.rs`); the move waits.
        let dst = if let Spot::Space(id) = at { id } else { cur_id };
        if dst != from && self.hold_move(crate::jars::MoveOp::Drop(tab, at, dst), &[tab], dst) {
            return;
        }
        let in_split = self.b.space(from).is_some_and(|s| s.split_of(tab).is_some());
        let was_kind = self.b.space(from).and_then(|s| s.tab_kind(tab));
        let was_pinned = was_kind == Some(lointain_core::TabKind::Pinned);
        let was_active = self.b.current().active;
        let snapshot = self.b.clone();

        match at {
            Spot::Gap { pinned, gap } => {
                let cur = self.b.current();
                let list = if pinned { &cur.pinned } else { &cur.tabs };
                let Some(mut i) = place_index(list, tab, gap, in_split) else { return };
                if !pinned
                    && was_pinned
                    && let Some(partner) = cur.split_of(tab).and_then(|x| x.partner(tab))
                    && let Some(pi) = cur.tabs.iter().position(|t| *t == partner)
                    && pi + 1 == i
                {
                    i = pi;
                }
                let placement = if pinned { Placement::Pinned } else { Placement::Regular };
                if self.b.place_tab_at(tab, cur_id, placement, i).is_err() {
                    return;
                }
                if in_split && cur_id == from {
                    let _ = self.b.unsplit(tab);
                }
                let now_kind = self.b.current().tab_kind(tab);
                if was_kind != now_kind && now_kind == Some(lointain_core::TabKind::Regular) {
                    let note = "No longer kept".to_string();
                    self.undo = Some(Undo { kind: UndoKind::Snapshot { browser: snapshot, expected: None }, note: note.clone(), landed: Some(tab) });
                    self.notify_undo(note);
                }
            }
            Spot::KeptGap(gap) => {
                let cur = self.b.current();
                let Some(i) = place_index(&cur.kept, tab, gap, in_split) else { return };
                if self.b.place_tab_at(tab, cur_id, Placement::Kept, i).is_err() {
                    return;
                }
                if in_split && cur_id == from {
                    let _ = self.b.unsplit(tab);
                }
                if was_kind != Some(lointain_core::TabKind::Kept) {
                    let name = self.b.current().name.clone();
                    let note = format!("Kept in {name}");
                    self.undo = Some(Undo { kind: UndoKind::Snapshot { browser: snapshot, expected: None }, note: note.clone(), landed: Some(tab) });
                    self.notify_undo(note);
                }
            }
            Spot::FolderTab { folder, gap, .. } => {
                let Some(f) = self.b.current().folder(folder) else { return };
                let target_section = f.section;
                let Some(i) = place_index(&f.tabs, tab, gap.min(f.tabs.len()), in_split) else { return };
                if self.b.place_tab_at(tab, cur_id, Placement::Folder(folder), i).is_err() {
                    return;
                }
                if in_split && cur_id == from {
                    let _ = self.b.unsplit(tab);
                }
                let converted = match (was_kind, target_section) {
                    (Some(lointain_core::TabKind::Regular), Section::Kept) => Some(format!("Kept in {}", self.b.current().name)),
                    (Some(lointain_core::TabKind::Kept | lointain_core::TabKind::Pinned), Section::Regular) => Some("No longer kept".into()),
                    _ => Some("Moved to folder".into()),
                };
                if let Some(note) = converted {
                    self.undo = Some(Undo { kind: UndoKind::Snapshot { browser: snapshot, expected: None }, note: note.clone(), landed: Some(tab) });
                    self.notify_undo(note);
                }
            }
            Spot::Space(id) => {
                if id == from || self.b.space(id).is_none() {
                    return;
                }
                let origin = self.b.space(from).and_then(|s| s.placement_of(tab));
                let fallback_section = if matches!(was_kind, Some(lointain_core::TabKind::Kept | lointain_core::TabKind::Pinned)) {
                    Section::Kept
                } else {
                    Section::Regular
                };
                if self.b.move_tab_to_space(tab, id).is_err() {
                    return;
                }
                // Its page lived in the old space's cookie jar: it opens again in this one's.
                let reloaded = self.rehome_pages() > 0;
                let name = self.b.space(id).map(|s| s.name.clone()).unwrap_or_default();
                let note = self.moved_note(format!("Moved to {name}"), id, reloaded);
                self.undo = Some(match origin {
                    Some((placement, index)) => Undo {
                        kind: UndoKind::MoveTab {
                            tab,
                            from_space: from,
                            placement,
                            index,
                            fallback_section,
                            was_active: was_active == Some(tab),
                        },
                        note: note.clone(),
                        landed: Some(tab),
                    },
                    None => Undo { kind: UndoKind::Snapshot { browser: snapshot, expected: None }, note: note.clone(), landed: Some(tab) },
                });
                self.notify_undo(note);
            }
            Spot::PairKept(_) | Spot::FolderOrder { .. } => return,
        }
        self.dirty = true;
        self.landed = Some(tab);
        self.keys_to_page(was_active.is_some());
    }

    /// Lands a dragged tab with `Tx` (also handles pairing two kept links to create a folder).
    pub fn drop_tab_tx(&mut self, tab: TabId, at: Spot, tx: &mut Tx) {
        if let Spot::PairKept(other) = at {
            if other != tab
                && self.b.current().kept.contains(&tab)
                && self.b.current().kept.contains(&other)
            {
                self.start_folder_editor(None, Section::Kept, vec![other, tab], tx);
            }
            return;
        }
        self.drop_tab(tab, at);
    }

    /// Lands a dragged folder: reorder within section, convert across sections (converting all
    /// members), or move whole folder to another Space (retaining its section, never auto-keeping).
    pub fn drop_folder(&mut self, fid: FolderId, at: Spot) {
        let cur_id = self.b.active_space;
        let Some(old_section) = self.b.current().folder(fid).map(|f| f.section) else { return };
        if matches!(at, Spot::FolderOrder { section, .. } if section != old_section) {
            // Kept by the person: an agent's run over it ends, handed back before the Undo's
            // snapshot so the Undo brings it back waiting.
            self.end_run(fid);
        }
        let snapshot = self.b.clone();
        let was_active = self.b.current().active;
        match at {
            Spot::FolderOrder { section, gap } => {
                let ids: Vec<FolderId> = self.b.current().folders_in(section).map(|f| f.id).collect();
                // An agent's folder stays under the person's tabs until they keep it.
                if section == old_section && section == Section::Regular && self.b.current().folder(fid).is_some_and(|f| f.owner.is_some()) {
                    return;
                }
                let idx = match ids.iter().position(|&id| id == fid) {
                    Some(j) if gap == j || gap == j + 1 => return,
                    Some(j) if j < gap => gap - 1,
                    _ => gap.min(ids.len()),
                };
                if self.b.place_folder(cur_id, fid, section, idx).is_err() {
                    return;
                }
                self.dirty = true;
                let name = self.b.current().folder(fid).map(|f| f.name.clone()).unwrap_or_default();
                let note = if old_section != section {
                    if section == Section::Kept { format!("Kept “{name}”") } else { format!("“{name}” is no longer kept") }
                } else {
                    "Folder moved".to_string()
                };
                self.undo = Some(Undo { kind: UndoKind::Snapshot { browser: snapshot, expected: None }, note: note.clone(), landed: None });
                self.notify_undo(note);
                self.keys_to_page(was_active.is_some());
            }
            Spot::Space(dst) => {
                if dst == cur_id || self.b.space(dst).is_none() || self.refuse_moving_a_run(fid) {
                    return;
                }
                let tabs: Vec<TabId> = self.b.current().folder(fid).map(|f| f.tabs.clone()).unwrap_or_default();
                if self.hold_move(crate::jars::MoveOp::DropFolder(fid, at), &tabs, dst) {
                    return;
                }
                if self.b.move_folder_to_space(fid, dst).is_err() {
                    return;
                }
                // Its pages lived in the old space's cookie jar: they open again in this one's.
                let reloaded = self.rehome_pages() > 0;
                self.dirty = true;
                let name = self.b.space(dst).map(|s| s.name.clone()).unwrap_or_default();
                let note = self.moved_note(format!("Moved to {name}"), dst, reloaded);
                self.undo = Some(Undo { kind: UndoKind::Snapshot { browser: snapshot, expected: None }, note: note.clone(), landed: None });
                self.notify_undo(note);
                self.keys_to_page(was_active.is_some());
            }
            _ => {}
        }
    }

    /// Lands dragged History entries onto a Space dot, Kept section gap, or Kept folder.
    pub fn drop_history(&mut self, at: Spot) {
        let entries = std::mem::take(&mut self.history_drag);
        self.history_ui.dragged = None;
        if entries.is_empty() {
            return;
        }
        let cur_id = self.b.active_space;
        match at {
            Spot::Space(space_id) => {
                self.keep_history_entries(&entries, space_id, None, None);
            }
            Spot::KeptGap(gap) => {
                self.keep_history_entries(&entries, cur_id, None, Some(gap));
            }
            Spot::FolderTab { folder, gap, on_header } => {
                let is_kept = self.b.current().folder(folder).is_some_and(|f| f.section == Section::Kept);
                if is_kept {
                    let idx = if on_header { None } else { Some(gap) };
                    self.keep_history_entries(&entries, cur_id, Some(folder), idx);
                }
            }
            _ => {}
        }
    }

    /// Gives the keys to the page on screen, making it first when needed; with no page here,
    /// the browser takes them when a page had them (`had_page`).
    pub(crate) fn keys_to_page(&mut self, had_page: bool) {
        match self.b.current().active {
            Some(a) if self.is_native_tab(a) => self.engine.send(lointain_engine::Command::FocusUi),
            Some(a) => {
                self.ensure_engine_tab(a);
                self.engine.send(lointain_engine::Command::FocusPage(a.0));
            }
            None if had_page => self.engine.send(lointain_engine::Command::FocusUi),
            None => {}
        }
    }

    /// A whole-model restore is safe only until another change supersedes it. What pages say of
    /// themselves (a title, an address, a load ending) is no such change: Undo keeps the news.
    /// Targeted moves can still be undone after unrelated edits.
    pub fn can_undo_move(&self) -> bool {
        match self.undo.as_ref().map(|u| &u.kind) {
            Some(UndoKind::Snapshot { expected, .. }) => expected.as_deref().is_some_and(|e| e.same_but_for_page_news(&self.b)),
            Some(UndoKind::MoveTab { .. } | UndoKind::HistoryRemoved { .. }) => true,
            Some(UndoKind::BulkMoveTabs { from_space, from_private, items, .. }) => {
                self.b.space(*from_space).is_some_and(|sp| sp.private == *from_private)
                    && items.iter().any(|it| self.b.tab(it.tab).is_some())
            }
            Some(UndoKind::BulkCreateFolder { space, folder, private, .. }) => {
                self.b.space(*space).is_some_and(|sp| sp.private == *private && sp.folder(*folder).is_some())
            }
            Some(UndoKind::BulkCloseTabs { space, private, .. }) => {
                self.b.in_private() == *private && self.b.space(*space).is_some_and(|sp| sp.private == *private)
            }
            Some(UndoKind::ArchiveSpace { archive_id, .. }) => {
                !self.b.in_private() && self.b.archived_space(*archive_id).is_some()
            }
            Some(UndoKind::ShelveFolder { archive, .. }) => {
                !self.b.in_private() && self.b.archived_folders.iter().any(|a| a.id == *archive && self.b.space(a.space).is_some())
            }
            Some(UndoKind::LetGoFolder { space, .. }) => self.b.space(*space).is_some(),
            Some(UndoKind::RestoreArchivedSpace { space_id, expected_space, expected_tabs, .. }) => {
                if self.b.in_private() || !self.b.can_archive_normal() {
                    return false;
                }
                let Some(sp) = self.b.space(*space_id) else { return false };
                if sp != expected_space.as_ref() {
                    return false;
                }
                expected_tabs.iter().all(|et| {
                    self.b.tab(et.id).is_some_and(|cur| {
                        cur.space == et.space
                            && cur.url == et.url
                            && cur.open == et.open
                            && cur.saved_url == et.saved_url
                            && cur.saved_title == et.saved_title
                    })
                })
            }
            Some(UndoKind::ReorderSpaces { prev_order }) => {
                let cur = self.b.normal_space_order();
                let mut restored: Vec<SpaceId> = prev_order.iter().copied().filter(|id| cur.contains(id)).collect();
                for &id in &cur {
                    if !restored.contains(&id) {
                        restored.push(id);
                    }
                }
                restored != cur
            }
            Some(UndoKind::RenameSpace { space, expected_name, .. }) => {
                !self.b.in_private() && self.b.space(*space).is_some_and(|sp| !sp.private && sp.name == *expected_name)
            }
            None => false,
        }
    }

    /// Reverses the last Undo entry (either putting a moved tab back in its prior space/slot or
    /// restoring a Markers browser snapshot), closing any CEF pages no longer open and refocusing.
    pub fn undo_move(&mut self) {
        self.undo_move_inner();
        // It ran, or it cannot: the pages it did not take back wait for ⇧⌘T or the shelf, if those
        // name them.
        self.held.set_offer(0);
        // A tab put back in a space with another jar gets its page made again there.
        self.rehome_pages();
        // What the Undo brought back never shows a run going with no agent behind it.
        self.settle_runs();
    }

    fn undo_move_inner(&mut self) {
        if !self.can_undo_move() {
            self.undo = None;
            self.toast.clear_source(lointain_core::toast::ToastSource::MoveTab);
            return;
        }
        let Some(u) = self.undo.take() else { return };
        self.dismiss_toast();
        let had_page = self.b.current().active.is_some();
        match u.kind {
            UndoKind::MoveTab { tab, from_space, placement, index, fallback_section, was_active } => {
                let Some(sp) = self.b.space(from_space) else { return };
                if self.b.tab(tab).is_none() {
                    return;
                }
                let (target, max_len) = match placement {
                    Placement::Pinned => (Placement::Pinned, sp.pinned.len()),
                    Placement::Kept => (Placement::Kept, sp.kept.len()),
                    Placement::Regular => (Placement::Regular, sp.tabs.len()),
                    Placement::Folder(fid) => match sp.folder(fid) {
                        Some(f) => (Placement::Folder(fid), f.tabs.len()),
                        None => match fallback_section {
                            Section::Kept => (Placement::Kept, sp.kept.len()),
                            Section::Regular => (Placement::Regular, sp.tabs.len()),
                        },
                    },
                };
                if self.b.place_tab_at(tab, from_space, target, index.min(max_len)).is_err() {
                    return;
                }
                if self.b.active_space == from_space && was_active {
                    let _ = self.b.select_tab(tab);
                }
                self.dirty = true;
                self.landed = Some(tab);
                self.keys_to_page(had_page);
            }
            UndoKind::BulkMoveTabs { from_space, from_private, mut items, splits, was_active } => {
                if !self.b.space(from_space).is_some_and(|sp| sp.private == from_private) {
                    return;
                }
                // Step 1: Move any items already residing in their original target list in
                // `from_space` to the end of that list so non-moved tabs sit contiguously at
                // `0..rest.len()` before re-inserting in ascending original index order.
                for it in &items {
                    if self.b.tab(it.tab).is_none() {
                        continue;
                    }
                    let Some(sp) = self.b.space(from_space) else { break };
                    let target = match it.placement {
                        Placement::Folder(fid) if sp.folder(fid).is_none() => match it.fallback_section {
                            Section::Kept => Placement::Kept,
                            Section::Regular => Placement::Regular,
                        },
                        other => other,
                    };
                    if let Some(list) = crate::selection_drag::space_list(sp, target)
                        && list.contains(&it.tab)
                    {
                        let end = list.len().saturating_sub(1);
                        let _ = self.b.place_tab_at(it.tab, from_space, target, end);
                    }
                }
                // Step 2: Restore in ascending original index order so multiple tabs returning to
                // the same list or folder reconstruct their exact original ordering without
                // clobbering unrelated edits.
                items.sort_by_key(|it| it.index);
                for it in items {
                    if self.b.tab(it.tab).is_none() {
                        continue;
                    }
                    let Some(sp) = self.b.space(from_space) else { break };
                    let target = match it.placement {
                        Placement::Folder(fid) if sp.folder(fid).is_none() => match it.fallback_section {
                            Section::Kept => Placement::Kept,
                            Section::Regular => Placement::Regular,
                        },
                        other => other,
                    };
                    let room = crate::selection_drag::space_list(sp, target)
                        .map(|l| l.len() - usize::from(l.contains(&it.tab)))
                        .unwrap_or(0);
                    let _ = self.b.place_tab_at(it.tab, from_space, target, it.index.min(room));
                }
                for sp in splits {
                    let _ = self.b.restore_split(from_space, sp);
                }
                if self.b.active_space == from_space
                    && let Some(a) = was_active
                    && self.b.tab(a).is_some_and(|t| t.open)
                {
                    let _ = self.b.select_tab(a);
                }
                self.prune_tab_selection();
                self.dirty = true;
                if was_active.is_some() {
                    self.keys_to_page(had_page);
                }
            }
            UndoKind::BulkCreateFolder { space, folder, private, mut origins, splits } => {
                if !self.b.space(space).is_some_and(|sp| sp.private == private && sp.folder(folder).is_some()) {
                    return;
                }
                let _ = self.b.dissolve_folder(space, folder);
                origins.sort_by_key(|it| it.index);
                for it in origins {
                    if self.b.tab(it.tab).is_none() {
                        continue;
                    }
                    let Some(sp) = self.b.space(space) else { break };
                    let (target, max_len) = match it.placement {
                        Placement::Pinned => (Placement::Pinned, sp.pinned.len()),
                        Placement::Kept => (Placement::Kept, sp.kept.len()),
                        Placement::Regular => (Placement::Regular, sp.tabs.len()),
                        Placement::Folder(fid) => match sp.folder(fid) {
                            Some(f) => (Placement::Folder(fid), f.tabs.len()),
                            None => match it.fallback_section {
                                Section::Kept => (Placement::Kept, sp.kept.len()),
                                Section::Regular => (Placement::Regular, sp.tabs.len()),
                            },
                        },
                    };
                    let _ = self.b.place_tab_at(it.tab, space, target, it.index.min(max_len));
                }
                for sp in splits {
                    let _ = self.b.restore_split(space, sp);
                }
                self.prune_tab_selection();
                self.dirty = true;
            }
            UndoKind::BulkCloseTabs { space, private, entries, splits, was_active } => {
                if !self.b.space(space).is_some_and(|sp| sp.private == private) {
                    return;
                }
                self.clear_way_for_undo();
                let mut removed: Vec<(Tab, Placement, usize, Section)> = Vec::new();
                let mut kept_reopen: Vec<(TabId, String, String)> = Vec::new();
                for e in entries {
                    match e {
                        ClosedTabRestore::Removed { tab, placement, index, fallback_section } => {
                            removed.push((tab, placement, index, fallback_section));
                        }
                        ClosedTabRestore::KeptClosed { id, prev_url, prev_title } => {
                            kept_reopen.push((id, prev_url, prev_title));
                        }
                    }
                }
                // Re-insert removed tabs in ascending original index order so list ordering matches exactly.
                removed.sort_by_key(|(_, _, idx, _)| *idx);
                for (tab, placement, index, fallback_section) in removed {
                    let _ = self.b.restore_removed_tab(tab, space, placement, index, fallback_section);
                }
                for (id, prev_url, prev_title) in kept_reopen {
                    let _ = self.b.restore_kept_tab_open(id, prev_url, prev_title);
                }
                for sp in splits {
                    let _ = self.b.restore_split(space, sp);
                }
                self.bring_back_held(None);
                if self.b.active_space == space
                    && let Some(a) = was_active
                    && self.b.tab(a).is_some_and(|t| t.open)
                {
                    let _ = self.b.select_tab(a);
                }
                self.prune_tab_selection();
                self.dirty = true;
                if was_active.is_some() {
                    self.keys_to_page(had_page);
                }
            }
            UndoKind::Snapshot { mut browser, .. } => {
                browser.carry_jars_from(&self.b);
                browser.carry_page_news_from(&self.b);
                self.clear_way_for_undo();
                // Close CEF tabs for any tab that is absent or closed in the restored snapshot.
                let to_close: Vec<TabId> = self
                    .created
                    .iter()
                    .copied()
                    .filter(|id| !browser.tab(*id).is_some_and(|t| t.open))
                    .collect();
                for id in to_close {
                    self.engine.send(lointain_engine::Command::CloseTab(id.0));
                    self.created.remove(&id);
                    self.favicons.remove(&id);
                    self.favicon_origin.remove(&id);
                    self.nav.remove(&id);
                    self.forget_tab(id);
                }
                self.b = browser;
                self.bring_back_held(None);
                crate::spaces_footer::reveal_active(self);
                self.dirty = true;
                self.landed = u.landed;
                self.keys_to_page(had_page);
            }
            UndoKind::HistoryRemoved { removed } => {
                self.put_back_history(removed);
                self.keep_swept_history();
            }
            UndoKind::ShelveFolder { archive, tabs, splits, was_active } => {
                if let Ok((space, _, ids)) = self.b.restore_archived_folder(archive, self.b.active_space) {
                    self.bring_back_held(Some(&ids));
                    let now = |id: TabId| tabs.iter().position(|t| *t == id).and_then(|i| ids.get(i).copied()).unwrap_or(id);
                    for sp in splits {
                        let _ = self.b.restore_split(space, lointain_core::Split { a: now(sp.a), b: now(sp.b), ..sp });
                    }
                    if let Some(a) = was_active.map(now).filter(|a| self.b.active_space == space && self.b.tab(*a).is_some_and(|t| t.open)) {
                        let _ = self.b.select_tab(a);
                        self.keys_to_page(had_page);
                    }
                    self.dirty = true;
                }
            }
            UndoKind::LetGoFolder { space, folder, position } => {
                if let Ok((_, ids)) = self.b.put_back_folder(space, &folder, position) {
                    self.bring_back_held(Some(&ids));
                    self.dirty = true;
                }
            }
            UndoKind::ArchiveSpace { archive_id, restore_index, was_active_space } => {
                if let Ok(back) = self.b.restore_archived_space_at(archive_id, Some(restore_index), was_active_space) {
                    let ids: Vec<TabId> = self.b.space(back).map(|s| s.ordered().collect()).unwrap_or_default();
                    self.bring_back_held(Some(&ids));
                    self.closed_back_with_space(archive_id, back);
                    crate::spaces_footer::reveal_active(self);
                    self.dirty = true;
                    if was_active_space {
                        self.keys_to_page(had_page);
                    }
                }
            }
            UndoKind::RestoreArchivedSpace { space_id, archive_id, archive_index, archived_at, .. } => {
                let before: Vec<Tab> = self.b.space(space_id).into_iter().flat_map(|s| s.ordered()).filter_map(|t| self.b.tab(t).cloned()).collect();
                if self.b.archive_space_with_id(space_id, archive_id, archived_at, Some(archive_index)).is_ok() {
                    for (slot, tab) in before.iter().enumerate() {
                        let id = tab.id;
                        self.toast.clear_source(lointain_core::toast::ToastSource::Tab(id.0));
                        if self.created.contains(&id) {
                            self.hold_or_close(tab, slot);
                        }
                        self.favicons.remove(&id);
                        self.favicon_origin.remove(&id);
                        self.nav.remove(&id);
                        self.forget_tab(id);
                    }
                    // What was typed in its pages since waits with it, as when it was let go.
                    self.held.went_with(archive_id);
                    self.held.seal();
                    self.closed_wait_with_space(space_id, archive_id);
                    crate::spaces_footer::reveal_active(self);
                    self.dirty = true;
                    self.keys_to_page(had_page);
                }
            }
            UndoKind::ReorderSpaces { prev_order } => {
                if self.b.restore_space_order(&prev_order) {
                    crate::spaces_footer::reveal_active(self);
                    self.dirty = true;
                }
            }
            UndoKind::RenameSpace { space, prev_name, expected_name } => {
                if !self.b.in_private()
                    && self.b.space(space).is_some_and(|sp| !sp.private && sp.name == expected_name)
                    && self.b.rename_space(space, &prev_name).is_ok()
                {
                    self.dirty = true;
                }
            }
        }
    }

    /// Advances the 480ms hover-to-expand timer on a collapsed folder during an active tab drag.
    /// Zero work when idle (`drag_folder_hover.is_none()`).
    pub fn step_drag_folder_hover(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let Some((fid, start)) = self.drag_folder_hover else { return false };
        if self.drag.is_none() {
            self.drag_folder_hover = None;
            return false;
        }
        if start.is_nan() {
            self.drag_folder_hover = Some((fid, clock));
            tx.wake_after(std::time::Duration::from_millis((HOVER_EXPAND_SECS * 1000.0) as u64));
            return false;
        }
        let elapsed = clock - start;
        if elapsed < HOVER_EXPAND_SECS {
            let rem = ((HOVER_EXPAND_SECS - elapsed) * 1000.0).ceil().max(16.0) as u64;
            tx.wake_after(std::time::Duration::from_millis(rem));
            return false;
        }
        self.drag_folder_hover = None;
        let sp = self.b.active_space;
        if self.b.set_folder_open(sp, fid, true).is_ok() {
            self.dirty = true;
            return true;
        }
        false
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
pub use lointain_ui::tab_row::{ROW_PAD_Y, ROW_TOP_FIRST};

// ---- The loose list's rows and gaps -------------------------------------------------------------

/// Total height of a sidebar today-list cell (`first` has extra top padding for the first row).
pub fn row_cell_h(row_h: f32, first: bool) -> f32 {
    (if first { ROW_TOP_FIRST } else { ROW_PAD_Y }) + row_h + ROW_PAD_Y
}

/// Height of `rows` sidebar today-list cells.
pub fn list_h(row_h: f32, rows: usize) -> f32 {
    if rows == 0 { 0.0 } else { row_slot_y_range(rows - 1, row_h).1 }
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
// ---- While a drag is held -----------------------------------------------------------------------

impl State {
    pub fn dragging(&self) -> Option<TabId> {
        self.drag.and_then(|d| d.tab_id())
    }

    pub fn dragging_folder(&self) -> Option<FolderId> {
        self.drag.and_then(|d| d.folder_id())
    }

    /// One central path for every external interruption to a tab drag or split-divider drag.
    pub fn interrupt_drag(&mut self, why: DragInterrupt) {
        match why {
            DragInterrupt::Cancel => {
                if self.drag.is_some() || self.divider_held || self.spaces_footer.reorder.is_some() {
                    self.cancel_drag();
                }
            }
            DragInterrupt::TabClosed(id) => {
                if self.dragging() == Some(id)
                    || self.is_in_drag_selection(id)
                    || (self.divider_held && self.b.active_split().is_none())
                {
                    self.cancel_drag();
                }
            }
            DragInterrupt::SplitEnded => {
                if self.divider_held {
                    self.cancel_drag();
                }
            }
            DragInterrupt::SwitchSpace => {
                let _ = self.cancel_space_reorder();
                if self.divider_held {
                    self.cancel_drag();
                } else if let Some(d) = &mut self.drag {
                    // Switching space by key while holding a tab lets you drop it in the new space;
                    // clear the old space's hover slot and drop preview so nothing bleeds across.
                    d.over = None;
                    d.last = None;
                    self.drag_folder_hover = None;
                    self.spaces_footer.stop_drag_arrow();
                    self.drop_preview = None;
                    self.preview_start = None;
                    self.preview_t = 0.0;
                    self.pin_slot_rect = None;
                }
            }
        }
    }

    /// Marks `next` as where the dragged item lands (`over`: the pointer is on a target), and
    /// starts or stops the wait that opens a closed folder under the hand.
    fn mark_drag_over(&mut self, it: DragItem, next: Option<Spot>, over: bool, point: Option<[f32; 2]>, tx: &mut Tx) -> bool {
        // Track hover-to-expand on collapsed folders when dragging a tab, selected tabs, or history entries.
        let next_hover_folder = match (it, next) {
            (
                DragItem::Tab(_) | DragItem::Tabs { .. } | DragItem::History(_),
                Some(Spot::FolderTab { folder, on_header: true, .. }),
            ) if self.b.current().folder(folder).is_some_and(|f| !f.open) => Some(folder),
            _ => None,
        };
        match (self.drag_folder_hover, next_hover_folder) {
            (Some((cur, _)), Some(want)) if cur == want => {}
            (_, Some(want)) => {
                self.drag_folder_hover = Some((want, f64::NAN));
                tx.wake_after(std::time::Duration::from_millis(480));
            }
            (Some(_), None) => self.drag_folder_hover = None,
            (None, None) => {}
        }
        let Some(d) = &mut self.drag else { return false };
        let last = match next {
            Some(n @ (Spot::Gap { .. } | Spot::KeptGap(_) | Spot::FolderTab { .. } | Spot::PairKept(_) | Spot::FolderOrder { .. })) => Some(n),
            Some(Spot::Space(_)) => None,
            None if over => None,
            None => d.last,
        };
        let at = point.or(d.at);
        if d.over == next && d.last == last && d.at == at {
            return false;
        }
        (d.over, d.last, d.at) = (next, last, at);
        tx.animated();
        true
    }

    /// Reads `drag.over` again when the sidebar's list scrolled under a still hand, so the mark and
    /// the drop never disagree: the innermost of the list's drop places at that point says.
    pub fn sync_drag_after_scroll(&mut self, tx: &mut Tx) -> bool {
        let scroll = self.drag_scroll.get();
        if (scroll - self.drag_scroll_seen).abs() >= 0.01 {
            // The rows say where they are a frame after the scroll does: read until they have.
            (self.drag_scroll_seen, self.drag_scroll_reads) = (scroll, 3);
        }
        if self.drag_scroll_reads == 0 {
            return false;
        }
        self.drag_scroll_reads -= 1;
        tx.wake_after(std::time::Duration::ZERO);
        let Some(d) = self.drag else { return false };
        let Some([px, py]) = d.at else { return false };
        let holds = |[x, y, w, h]: [f32; 4]| (x..=x + w).contains(&px) && (y..=y + h).contains(&py);
        // The rows run on past the edges of what the sidebar shows of them.
        if !self.sidebar_scroll_rect.is_some_and(holds) || crate::view::pointer_at_sidebar_edge(self, px) {
            return false;
        }
        let here = self.list_spots.values().filter(|t| t.space == self.b.active_space && holds(t.rect));
        let next = match here.min_by(|a, b| (a.rect[2] * a.rect[3]).total_cmp(&(b.rect[2] * b.rect[3]))).cloned() {
            Some(ListSpot { rect: [x, y, w, h], spot, .. }) => {
                let mut p = PointerEvent::default();
                (p.x, p.y, p.w, p.h, p.window_x, p.window_y) = (px - x, py - y, w, h, px, py);
                spot(self, d.item, p)
            }
            // Between two of them: the last one shown, as `fallback` has it.
            None => d.last,
        };
        self.mark_drag_over(d.item, next, true, None, tx)
    }

    /// Tears down any active tab drag, split-divider drag, or Space dot reorder drag and restores page mouse events.
    pub fn cancel_drag(&mut self) {
        let had_space_reorder = self.spaces_footer.cancel_reorder();
        let had_mouse_ignore = self.drag.is_some() || self.divider_held || had_space_reorder;
        let had_drag_scroll = std::mem::take(&mut self.spaces_footer.drag_scrolled);
        self.spaces_footer.stop_drag_arrow();
        self.drag = None;
        self.history_drag.clear();
        self.history_ui.dragged = None;
        self.drag_tabs.clear();
        self.drag_folder_hover = None;
        self.list_spots.clear();
        self.space_dot_rects.clear();
        self.pin_slot_rect = None;
        self.drop_preview = None;
        self.preview_start = None;
        self.preview_t = 0.0;
        self.divider_held = false;
        self.divider_start_share = None;
        if had_drag_scroll {
            crate::spaces_footer::reveal_active(self);
        }
        if had_mouse_ignore {
            self.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(false));
        }
    }

    /// Commits a horizontal Space dot reorder without changing active Space, page, tabs, colours, or IDs.
    /// Offers targeted Undo restoring ordering without overwriting unrelated edits.
    pub fn commit_space_reorder(&mut self, id: SpaceId, target_index: usize) -> bool {
        let prev_order = self.b.normal_space_order();
        match self.b.reorder_space(id, target_index) {
            Ok(true) => {
                self.dirty = true;
                self.space_dot_rects.clear();
                let note = "Spaces reordered".to_string();
                self.undo = Some(Undo {
                    kind: UndoKind::ReorderSpaces { prev_order },
                    note: note.clone(),
                    landed: None,
                });
                self.notify_undo(note);
                true
            }
            _ => false,
        }
    }

    /// Cancels an in-progress Space dot reorder drag, restoring page mouse events if it was lifted.
    pub fn cancel_space_reorder(&mut self) -> bool {
        let was_active = self.spaces_footer.cancel_reorder();
        if was_active {
            self.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(false));
        }
        was_active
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
