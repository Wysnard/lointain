//! Multi-tab sidebar drag and drop:
//! - Dragging any selected tab when 2+ sidebar tabs are selected moves the entire selection in
//!   sidebar display order, independent of click order.
//! - Draws a small stacked 30×30pt favicon badge with a compact count pill only (no overlay text),
//!   matching `target/selection-review/drag.html` on Air and Private Night.
//! - Supports moving to another eligible Space (preserving regular vs kept identity, never
//!   auto-keeping, respecting private boundaries and existing footer overflow auto-scroll),
//!   dropping into an eligible same-tier folder (with existing 480ms hover-to-expand), and
//!   reordering as a contiguous group retaining relative display order with a thin insertion guide.
//! - Refuses unsupported drops safely (pinned grid, cross-tier folder/list, mixed-tier reorder,
//!   split drop, private boundary) with zero mutation and intact selection.
//! - Records targeted atomic Undo (`UndoKind::BulkMoveTabs`) restoring original positions, folder
//!   membership, splits, and focus without clobbering unrelated work.

use std::collections::HashSet;

use lointain_core::{FolderId, Placement, Section, Space, SpaceId, Split, TabId};
use rune::{Color, El, Transition, el, row, text};

use crate::drag::{MovedTabOrigin, Spot, Undo, UndoKind};
use crate::look::{Look, color};
use crate::state::State;
use crate::tab_selection::selection_folder_section;

/// Stacked multi-tab lifted badge dimension (matches `view::LIFTED_SIZE` and `drag.html`).
pub const BADGE_SIZE: f32 = 30.0;

/// Returns the slice of tabs belonging to `target` inside `sp`.
pub fn space_list(sp: &Space, target: Placement) -> Option<&[TabId]> {
    match target {
        Placement::Pinned => Some(&sp.pinned),
        Placement::Kept => Some(&sp.kept),
        Placement::Regular => Some(&sp.tabs),
        Placement::Folder(fid) => sp.folder(fid).map(|f| f.tabs.as_slice()),
    }
}

/// Returns the display-ordered multi-tab drag batch when `lead` belongs to an active multi-tab
/// selection of 2+ tabs in the current Space; returns `None` for normal single-tab drag.
pub fn drag_batch_for(s: &State, lead: TabId) -> Option<Vec<TabId>> {
    if !s.is_tab_selected(lead) {
        return None;
    }
    let ordered = s.ordered_selected_tabs();
    if ordered.len() >= 2 && ordered.contains(&lead) {
        Some(ordered)
    } else {
        None
    }
}

/// Returns the single homogeneous section (`Regular` or `Kept`) if every tab in `tabs` belongs to
/// that same tier in `sp`; returns `None` for empty, mixed-tier, or pinned-containing selections.
pub fn homogeneous_section(sp: &Space, tabs: &[TabId]) -> Option<Section> {
    selection_folder_section(sp, tabs).ok()
}

/// Whether `tabs` can be dropped onto `space_id` (another Space on the same side of the private
/// boundary; private tabs never leave Private browsing and normal tabs never enter it).
pub fn can_drop_on_space(s: &State, tabs: &[TabId], space_id: SpaceId) -> bool {
    if tabs.is_empty() {
        return false;
    }
    let Some(dst) = s.b.space(space_id) else {
        return false;
    };
    if dst.private {
        return false;
    }
    let mut from_space: Option<SpaceId> = None;
    for &id in tabs {
        let Some(t) = s.b.tab(id) else {
            return false;
        };
        if s.b.is_private(id) || t.space == space_id {
            return false;
        }
        if let Some(prev) = from_space {
            if prev != t.space {
                return false;
            }
        } else {
            from_space = Some(t.space);
        }
    }
    from_space.is_some()
}

/// Whether `tabs` can be dropped into `folder_id` in the current Space without implicitly
/// converting regular vs kept identity.
pub fn can_drop_on_folder(s: &State, tabs: &[TabId], folder_id: FolderId) -> bool {
    let sp = s.b.current();
    let Some(folder) = sp.folder(folder_id) else {
        return false;
    };
    homogeneous_section(sp, tabs) == Some(folder.section)
}

/// Whether `tabs` can be reordered into the current Space's loose regular tab list (`sp.tabs`).
pub fn can_drop_on_regular_gap(s: &State, tabs: &[TabId]) -> bool {
    homogeneous_section(s.b.current(), tabs) == Some(Section::Regular)
}

/// Whether `tabs` can be reordered into the current Space's loose kept links list (`sp.kept`).
pub fn can_drop_on_kept_gap(s: &State, tabs: &[TabId]) -> bool {
    homogeneous_section(s.b.current(), tabs) == Some(Section::Kept)
}

/// Computes the insertion index in `list` (after removing all elements of `moving` present in
/// `list`) for a drop at `gap` (`0..=list.len()`).
///
/// Returns `None` when the drop would be a no-op (every tab in `moving` is already in `list`,
/// none are in a split, and splicing `moving` at that gap leaves `list` unchanged).
pub fn multi_place_index(list: &[TabId], moving: &[TabId], gap: usize, any_in_split: bool) -> Option<usize> {
    if moving.is_empty() {
        return None;
    }
    let moving_set: HashSet<TabId> = moving.iter().copied().collect();
    let clamped = gap.min(list.len());
    let before = list[..clamped].iter().filter(|id| moving_set.contains(id)).count();
    let insert_idx = clamped - before;

    let all_in_list = moving.iter().all(|id| list.contains(id));
    if all_in_list && !any_in_split {
        let mut after: Vec<TabId> = list.iter().copied().filter(|id| !moving_set.contains(id)).collect();
        let at = insert_idx.min(after.len());
        after.splice(at..at, moving.iter().copied());
        if after == list {
            return None;
        }
    }
    Some(insert_idx)
}

/// Computes the drop gap in `sp.tabs` during a multi-tab drag where selected rows stay dimmed in
/// place (no blank row slot opens; a thin insertion line marks the target gap).
///
/// Returns `None` if `moving` is not an eligible regular-only selection or if dropping at the
/// hovered position would be a no-op.
pub fn multi_list_gap_at(
    sp: &Space,
    rendered_rows: &[(usize, TabId)],
    moving: &[TabId],
    row_h: f32,
    y_in_list: f32,
) -> Option<usize> {
    if homogeneous_section(sp, moving) != Some(Section::Regular) {
        return None;
    }
    let n = sp.tabs.len();
    let gap = if rendered_rows.is_empty() {
        n
    } else {
        let first_h = crate::drag::row_cell_h(row_h, true);
        let step_h = crate::drag::row_cell_h(row_h, false);
        if y_in_list < first_h {
            let top_gap = 0;
            let bottom_gap = rendered_rows.get(1).map(|&(next_raw, _)| next_raw).unwrap_or(n);
            if y_in_list.max(0.0) < first_h * 0.5 { top_gap } else { bottom_gap }
        } else {
            let rest = y_in_list - first_h;
            let idx = 1 + (rest / step_h).floor() as usize;
            if idx >= rendered_rows.len() {
                n
            } else {
                let y_in_row = rest - (idx - 1) as f32 * step_h;
                let top_gap = rendered_rows[idx].0;
                let bottom_gap = rendered_rows.get(idx + 1).map(|&(next_raw, _)| next_raw).unwrap_or(n);
                if y_in_row < step_h * 0.5 { top_gap } else { bottom_gap }
            }
        }
    };
    let any_in_split = moving.iter().any(|&id| sp.split_of(id).is_some());
    multi_place_index(&sp.tabs, moving, gap, any_in_split).map(|_| gap)
}

/// Visual insertion indicator (`before` / `after` in `drag.html`): a thin 2pt horizontal bar with a
/// 6pt circular leading dot on the left, rendered with zero layout shift when pinned inside a row
/// wrapper or as a slim indicator.
pub fn reorder_insert_guide(line_c: Color, key: impl Into<String>, indent: f32, at_bottom: bool) -> El {
    let dot = el()
        .key("insert-dot")
        .size(6.0, 6.0)
        .radius(3.0)
        .fill(line_c)
        .absolute(indent + 2.0, 0.0)
        .transition(Transition::none());
    let line = el()
        .key("insert-line")
        .h(2.0)
        .radius(1.0)
        .fill(line_c)
        .pin(Some(indent + 4.0), Some(2.0), Some(3.0), None)
        .transition(Transition::none());
    let guide = el()
        .key(key.into())
        .w_full()
        .h(6.0)
        .inert()
        .transition(Transition::none())
        .child(line)
        .child(dot);
    if at_bottom {
        guide.pin(Some(0.0), None, Some(0.0), Some(-3.0))
    } else {
        guide.pin(Some(0.0), Some(-3.0), Some(0.0), None)
    }
}

/// Renders the stacked 30×30pt favicon drag badge with a compact numeric count pill only (no
/// overlay text), matching `target/selection-review/drag.html` (`#lift`) on Air and Private Night.
pub fn stacked_lifted_badge(
    s: &State,
    l: &Look,
    lead_glyph: El,
    count: usize,
    left: f32,
    top: f32,
) -> El {
    let sz = BADGE_SIZE;
    let radius = s.theme.radius.control;
    let border = if s.b.in_private() {
        crate::private::mark(l).alpha(if l.dark { 0.36 } else { 0.38 })
    } else if l.dark {
        Color::WHITE.alpha(0.16)
    } else {
        Color::BLACK.alpha(0.08)
    };
    let (sh1, sh2, back_sh) = if l.dark {
        (
            (2.0, 6.0, Color::BLACK.alpha(0.36)),
            (6.0, 14.0, Color::BLACK.alpha(0.26)),
            (2.0, 8.0, Color::BLACK.alpha(0.28)),
        )
    } else {
        let ink = color("#161820");
        (
            (2.0, 5.0, ink.alpha(0.10)),
            (5.0, 14.0, ink.alpha(0.09)),
            (2.0, 8.0, ink.alpha(0.08)),
        )
    };

    let (pill_bg, pill_fg) = if s.b.in_private() {
        (crate::private::mark(l), color("#141319"))
    } else if l.dark {
        (l.ink, l.surface)
    } else {
        (color("#242424"), Color::WHITE)
    };

    // Tilted back card (`transform: rotate(-11deg) translate(-4px, -2px)` in `drag.html`).
    let back_card = el()
        .key("lifted-stack-back")
        .size(sz, sz)
        .radius(radius)
        .fill(l.surface)
        .border(1.0, border)
        .shadow(back_sh.0, back_sh.1, back_sh.2)
        .offset(-4.0, -2.0)
        .rotate(-11.0_f32.to_radians())
        .absolute(0.0, 0.0)
        .instant_changes()
        .transition(Transition::none());

    // Front 30×30 favicon card.
    let front_card = row()
        .key("lifted-stack-front")
        .size(sz, sz)
        .center()
        .radius(radius)
        .fill(l.surface)
        .border(1.0, border)
        .shadow(sh1.0, sh1.1, sh1.2)
        .shadow(sh2.0, sh2.1, sh2.2)
        .absolute(0.0, 0.0)
        .instant_changes()
        .transition(Transition::none())
        .child(lead_glyph);

    // Compact numeric count badge at top-right (`right: -6px; top: -6px` in `drag.html`).
    let count_pill = row()
        .key("lifted-count")
        .min_w(16.0)
        .h(16.0)
        .px(3.5)
        .center()
        .radius(8.0)
        .fill(pill_bg)
        .border(1.5, l.surface)
        .pin(None, Some(-6.0), Some(-6.0), None)
        .instant_changes()
        .transition(Transition::none())
        .child(
            text(count.to_string())
                .font(l.font(10.0, 680.0))
                .color(pill_fg),
        );

    el().key("lifted")
        .label(format!("{count} selected tabs"))
        .inert()
        .instant_changes()
        .transition(Transition::none())
        .size(sz, sz)
        .child(back_card)
        .child(front_card)
        .child(count_pill)
        .pin(Some(left), Some(top), None, None)
}

impl State {
    /// True when the active drag is moving a multi-tab selection (`>= 2` tabs).
    pub fn is_multi_tab_drag(&self) -> bool {
        self.drag.is_some_and(|d| d.is_multi_tabs())
    }

    /// True when `id` is one of the source tabs currently being moved in a multi-tab drag.
    pub fn is_in_drag_selection(&self, id: TabId) -> bool {
        self.is_multi_tab_drag() && self.drag_tabs.contains(&id)
    }

    /// Captures per-tab original placement, index, and splits in `from_space` before a bulk drag
    /// drop, so targeted Undo can restore exact positions without clobbering unrelated edits.
    fn capture_bulk_origins(&self, from_space: SpaceId, ordered: &[TabId]) -> (Vec<MovedTabOrigin>, Vec<Split>, Option<TabId>) {
        let Some(src) = self.b.space(from_space) else {
            return (Vec::new(), Vec::new(), None);
        };
        let selected_set: HashSet<TabId> = ordered.iter().copied().collect();
        let was_active = src.active;
        let mut items = Vec::with_capacity(ordered.len());
        for &id in ordered {
            if let Some((placement, index)) = src.placement_of(id) {
                let fallback_section = if src.is_preserved(id) { Section::Kept } else { Section::Regular };
                items.push(MovedTabOrigin { tab: id, placement, index, fallback_section });
            }
        }
        let splits = src
            .splits
            .iter()
            .copied()
            .filter(|sp| selected_set.contains(&sp.a) || selected_set.contains(&sp.b))
            .collect();
        (items, splits, was_active)
    }

    /// Moves `moving` as a contiguous group into `placement` of `cur_id` starting at `insert_idx`
    /// (indexed in the target list with all members of `moving` removed), preserving relative order.
    fn place_group_at(&mut self, cur_id: SpaceId, moving: &[TabId], placement: Placement, insert_idx: usize) -> usize {
        // Step 1: Move any members already in the target list to its end so non-moving items sit
        // contiguously at `0..rest.len()` before placing each member at `insert_idx + offset`.
        for &id in moving {
            if self.b.current().split_of(id).is_some() {
                let _ = self.b.unsplit(id);
            }
            let already_in = space_list(self.b.current(), placement).is_some_and(|l| l.contains(&id));
            if already_in {
                let end = space_list(self.b.current(), placement).map(|l| l.len().saturating_sub(1)).unwrap_or(0);
                let _ = self.b.place_tab_at(id, cur_id, placement, end);
            }
        }
        // Step 2: Insert each member in display order at `insert_idx + offset`.
        let mut moved = 0usize;
        for &id in moving {
            let room = space_list(self.b.current(), placement)
                .map(|l| l.len() - usize::from(l.contains(&id)))
                .unwrap_or(0);
            let idx = (insert_idx + moved).min(room);
            if self.b.place_tab_at(id, cur_id, placement, idx).is_ok() {
                moved += 1;
            }
        }
        moved
    }

    /// Lands a multi-tab drag (`self.drag_tabs`, already in sidebar display order) at `at`.
    /// Unsupported or no-op drops return safely without mutating state or clearing selection.
    pub fn drop_selected_tabs(&mut self, at: Spot) {
        let moving = self.drag_tabs.clone();
        if moving.len() < 2 {
            return;
        }
        let cur_id = self.b.active_space;
        let from_private = self.b.current().private;
        // Verify all dragged tabs still live in the current Space.
        if !moving.iter().all(|&id| self.b.tab(id).is_some_and(|t| t.space == cur_id)) {
            return;
        }
        let had_page = self.b.current().active.is_some();

        match at {
            Spot::Space(dst) => {
                if !can_drop_on_space(self, &moving, dst) {
                    return;
                }
                // Ensure `tab_selection` matches the dragged batch so `move_selected_tabs_to_space`
                // uses the exact display-ordered batch and shared targeted Undo path.
                self.move_selected_tabs_to_space(dst);
            }
            Spot::FolderTab { folder, gap, on_header } => {
                if !can_drop_on_folder(self, &moving, folder) {
                    return;
                }
                let Some(f) = self.b.current().folder(folder) else { return };
                let folder_name = f.name.clone();
                let raw_gap = if on_header { f.tabs.len() } else { gap.min(f.tabs.len()) };
                let any_in_split = moving.iter().any(|&id| self.b.current().split_of(id).is_some());
                let Some(insert_idx) = multi_place_index(&f.tabs, &moving, raw_gap, any_in_split) else {
                    return;
                };
                let (items, splits, was_active) = self.capture_bulk_origins(cur_id, &moving);
                if self.place_group_at(cur_id, &moving, Placement::Folder(folder), insert_idx) == 0 {
                    return;
                }
                self.clear_tab_selection();
                let note = format!("Moved to {folder_name}");
                self.undo = Some(Undo {
                    kind: UndoKind::BulkMoveTabs {
                        from_space: cur_id,
                        from_private,
                        items,
                        splits,
                        was_active,
                    },
                    note: note.clone(),
                    landed: None,
                });
                self.notify_undo(note);
                self.dirty = true;
                self.keys_to_page(had_page);
            }
            Spot::Gap { pinned: false, gap } => {
                if !can_drop_on_regular_gap(self, &moving) {
                    return;
                }
                let sp = self.b.current();
                let any_in_split = moving.iter().any(|&id| sp.split_of(id).is_some());
                let Some(insert_idx) = multi_place_index(&sp.tabs, &moving, gap, any_in_split) else {
                    return;
                };
                let (items, splits, was_active) = self.capture_bulk_origins(cur_id, &moving);
                if self.place_group_at(cur_id, &moving, Placement::Regular, insert_idx) == 0 {
                    return;
                }
                self.clear_tab_selection();
                let note = "Tabs reordered".to_string();
                self.undo = Some(Undo {
                    kind: UndoKind::BulkMoveTabs {
                        from_space: cur_id,
                        from_private,
                        items,
                        splits,
                        was_active,
                    },
                    note: note.clone(),
                    landed: None,
                });
                self.notify_undo(note);
                self.dirty = true;
                self.keys_to_page(had_page);
            }
            Spot::KeptGap(gap) => {
                if !can_drop_on_kept_gap(self, &moving) {
                    return;
                }
                let sp = self.b.current();
                let any_in_split = moving.iter().any(|&id| sp.split_of(id).is_some());
                let Some(insert_idx) = multi_place_index(&sp.kept, &moving, gap, any_in_split) else {
                    return;
                };
                let (items, splits, was_active) = self.capture_bulk_origins(cur_id, &moving);
                if self.place_group_at(cur_id, &moving, Placement::Kept, insert_idx) == 0 {
                    return;
                }
                self.clear_tab_selection();
                let note = "Tabs reordered".to_string();
                self.undo = Some(Undo {
                    kind: UndoKind::BulkMoveTabs {
                        from_space: cur_id,
                        from_private,
                        items,
                        splits,
                        was_active,
                    },
                    note: note.clone(),
                    landed: None,
                });
                self.notify_undo(note);
                self.dirty = true;
                self.keys_to_page(had_page);
            }
            Spot::Gap { pinned: true, .. } | Spot::PairKept(_) | Spot::FolderOrder { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_place_index_handles_contiguous_and_noncontiguous_reorders() {
        let a = TabId(1);
        let b = TabId(2);
        let c = TabId(3);
        let d = TabId(4);
        let e = TabId(5);
        let list = [a, b, c, d, e];

        // Contiguous [b, c]: dropping at gaps 1, 2, 3 is a no-op.
        assert_eq!(multi_place_index(&list, &[b, c], 1, false), None);
        assert_eq!(multi_place_index(&list, &[b, c], 2, false), None);
        assert_eq!(multi_place_index(&list, &[b, c], 3, false), None);
        // Moving [b, c] to top (gap 0) or end (gap 5) lands at 0 or 3.
        assert_eq!(multi_place_index(&list, &[b, c], 0, false), Some(0));
        assert_eq!(multi_place_index(&list, &[b, c], 5, false), Some(3));

        // Non-contiguous [b, d]: dropping at gap 1 gathers [b, d] right after a (index 1).
        assert_eq!(multi_place_index(&list, &[b, d], 1, false), Some(1));
        // Dropping at gap 4 (after d) gathers [b, d] after c (index 2).
        assert_eq!(multi_place_index(&list, &[b, d], 4, false), Some(2));
        // Dropping at gap 5 (after e) moves [b, d] to end (index 3).
        assert_eq!(multi_place_index(&list, &[b, d], 5, false), Some(3));
    }
}
