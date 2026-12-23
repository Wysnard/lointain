//! Multi-tab sidebar selection:
//! - `⌘`-click (or `Ctrl`-click off macOS) toggles individual sidebar tabs without changing the
//!   active page.
//! - `⇧`-click selects a contiguous range of visible sidebar rows in display order anchored to
//!   the last clicked/selected tab, without changing the active page.
//! - Plain click activates the tab normally and clears multi-selection.
//! - Shows a temporary compact action bar above the fixed horizontal Spaces footer with selection
//!   count, New folder (one-tier guarded, real inline naming), Move to Space, and Clear selection
//!   (`×` never bulk closes).
//! - Bulk actions (New folder, Move to Space, Close N tabs) preserve original ordering, regular/kept
//!   identity, kept-link close invariants, private isolation, and targeted Undo without clobbering
//!   unrelated work.

use std::collections::{BTreeMap, HashSet};

use lointain_core::{Browser, CloseOutcome, Placement, Section, Space, SpaceId, Split, TabId, TabKind};
use rune::{Color, Cursor, El, Mods, Transition, Tx, el, icon, row, spacer, text};

use crate::drag::{ClosedTabRestore, MovedTabOrigin, Undo, UndoKind};
use crate::icons;
use crate::look::{Edges, Look, color, mix_oklab};
use crate::state::State;
use crate::tab_menu::{Section as MenuSection, space_move_targets};

/// Transient sidebar multi-tab selection state (`State::tab_selection`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabSelection {
    /// Selected sidebar tab IDs (always a subset of the active Space's visible sidebar rows).
    pub tabs: HashSet<TabId>,
    /// Anchor tab for `⇧`-click range selection (updated on `⌘`-click and plain click).
    pub anchor: Option<TabId>,
    /// Space this selection belongs to (guards against stale selection across Space switches).
    pub space: Option<SpaceId>,
    /// Laid-out main-window rect `[x, y, w, h]` of the tray's Move-to-Space button.
    pub move_anchor: Option<[f32; 4]>,
}

impl TabSelection {
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn contains(&self, id: TabId) -> bool {
        self.tabs.contains(&id)
    }

    pub fn clear(&mut self) -> bool {
        let had = !self.tabs.is_empty() || self.space.is_some();
        self.tabs.clear();
        self.space = None;
        self.move_anchor = None;
        had
    }

    pub fn reset_all(&mut self) -> bool {
        let had = self.clear() || self.anchor.is_some();
        self.anchor = None;
        had
    }
}

/// Reason a multi-selection cannot create a single-tier folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderGuard {
    Empty,
    MixedTiers,
}

/// Visible sidebar tab rows of `sp` in exact top-to-bottom display order:
/// 1. Loose kept links (`sp.kept`)
/// 2. Tabs inside expanded kept folders (`Section::Kept`)
/// 3. Tabs inside expanded regular folders (`Section::Regular`)
/// 4. Loose regular tabs (`sp.tabs`, with split pairs ordered left-to-right)
///
/// Pinned tiles live in the icon grid above the sidebar rows and are excluded.
pub fn visible_sidebar_tabs(sp: &Space) -> Vec<TabId> {
    let mut out = Vec::with_capacity(sp.kept.len() + sp.tabs.len() + 8);
    out.extend(sp.kept.iter().copied());
    for f in sp.folders_in(Section::Kept) {
        if f.open {
            out.extend(f.tabs.iter().copied());
        }
    }
    for f in sp.folders_in(Section::Regular) {
        if f.open {
            out.extend(f.tabs.iter().copied());
        }
    }
    for &(_, id) in &crate::drag::rendered_tab_rows(sp) {
        match sp.split_of(id) {
            Some(x) => {
                out.push(x.a);
                out.push(x.b);
            }
            None => out.push(id),
        }
    }
    out
}

/// Determines the single folder tier for `ordered`, refusing mixed Regular + Kept selections
/// so multi-selection never implicitly converts or auto-keeps tabs.
pub fn selection_folder_section(sp: &Space, ordered: &[TabId]) -> Result<Section, FolderGuard> {
    if ordered.is_empty() {
        return Err(FolderGuard::Empty);
    }
    let mut section: Option<Section> = None;
    for &id in ordered {
        let tab_sec = match sp.tab_kind(id) {
            Some(TabKind::Regular) => Section::Regular,
            Some(TabKind::Kept) => Section::Kept,
            Some(TabKind::Pinned) | None => return Err(FolderGuard::MixedTiers),
        };
        match section {
            None => section = Some(tab_sec),
            Some(prev) if prev != tab_sec => return Err(FolderGuard::MixedTiers),
            Some(_) => {}
        }
    }
    section.ok_or(FolderGuard::Empty)
}

/// Number of tabs in `ordered` that `close_page` can act on (all regular tabs plus open kept tabs).
pub fn closable_count(b: &Browser, ordered: &[TabId]) -> usize {
    ordered
        .iter()
        .filter(|&&id| {
            let Some(t) = b.tab(id) else { return false };
            let preserved = b.space(t.space).is_some_and(|sp| sp.is_preserved(id));
            !preserved || t.open
        })
        .count()
}

/// Subtle grey selected row fill distinct from the active white tab on Air and lavender active
/// highlight on Private Night.
pub fn selected_row_fill(s: &State, l: &Look) -> Color {
    if s.b.in_private() && l.dark {
        Color::WHITE.alpha(0.095)
    } else if l.dark {
        l.ink.alpha(0.11)
    } else {
        mix_oklab(color("#DEE2E5"), l.frame, 0.22)
    }
}

/// Short 2pt left selection marker colour (`#596570` on Air, muted lavender on Private Night).
pub fn selected_marker_color(s: &State, l: &Look) -> Color {
    if s.b.in_private() {
        crate::private::mark(l).alpha(0.82)
    } else if l.dark {
        l.ink.alpha(0.64)
    } else {
        color("#596570")
    }
}

/// Short 2×16pt rounded left edge marker for selected sidebar tab rows (positioned absolutely so
/// row icons and titles never shift horizontally).
pub fn selected_marker(s: &State, l: &Look, row_h: f32) -> El {
    let h = 16.0_f32.min((row_h - 4.0).max(8.0));
    el().w(2.0)
        .h(h)
        .radius(1.5)
        .fill(selected_marker_color(s, l))
        .absolute(0.0, ((row_h - h) * 0.5).max(0.0))
        .transition(Transition::none())
}

fn tray_button(
    l: &Look,
    key: &'static str,
    width: f32,
    glyph: &'static rune::Icon,
    icon_size: f32,
    label: &'static str,
    tip: &'static str,
    enabled: bool,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let fg = if !enabled {
        l.muted.alpha(0.38)
    } else if l.dark {
        l.ink.alpha(0.86)
    } else {
        crate::view::sidebar_icon(l)
    };
    let mut glyph_el = icon(glyph, icon_size).color(fg);
    if enabled && !l.dark {
        glyph_el = glyph_el.group_color(l.ink);
    }
    let mut btn = row()
        .key(key)
        .size(width, 28.0)
        .center()
        .radius(6.0)
        .role("button")
        .label(label)
        .shrink_by(0.0)
        .help(tip)
        .help_above()
        .child(glyph_el);
    if enabled {
        btn = btn
            .focusable(true)
            .press_on_return()
            .hover_group()
            .hover_fill(if l.dark { l.wash(0.10) } else { crate::view::sidebar_hover(l) })
            .cursor(Cursor::Pointer)
            .on_press(on_press);
    } else {
        btn = btn.disabled(true);
    }
    btn
}

/// Temporary compact action bar rendered directly above the fixed horizontal Spaces footer while
/// one or more sidebar tabs are selected.
pub fn tray(s: &State, l: &Look, reduced_motion: bool) -> Option<El> {
    if s.tab_selection.is_empty() {
        return None;
    }
    let ordered = s.ordered_selected_tabs();
    if ordered.is_empty() {
        return None;
    }
    let count = ordered.len();
    let sp = s.b.current();
    let can_folder = selection_folder_section(sp, &ordered).is_ok();
    let can_move = !space_move_targets(s, sp.id).is_empty();
    let compact = s.theme.layout.sidebar_width < 220.0;
    let btn_w = if compact { 26.0 } else { 30.0 };

    let (bg, border, shadow) = if l.dark {
        (
            color("#211E2E").alpha(0.96),
            (1.0, Color::WHITE.alpha(0.14)),
            Some((2.0, 12.0, Color::BLACK.alpha(0.42))),
        )
    } else {
        (
            Color::WHITE.alpha(0.96),
            (1.0, l.ink.alpha(0.08)),
            Some((2.0, 9.0, Color::BLACK.alpha(0.08))),
        )
    };

    let folder_tip = if can_folder {
        "New folder"
    } else {
        "Select only regular tabs or only kept links to create a folder"
    };
    let move_tip = if can_move {
        "Move to Space"
    } else if s.b.in_private() {
        "Private tabs stay in Private browsing"
    } else {
        "No other Space available"
    };

    let folder_btn = tray_button(
        l,
        "selection-folder",
        btn_w,
        &icons::FOLDER_PLUS,
        15.5,
        "New folder",
        folder_tip,
        can_folder,
        |s, tx| s.start_folder_from_selection(tx),
    );
    let move_btn = tray_button(
        l,
        "selection-move",
        btn_w,
        &icons::MOVE_SPACE,
        15.5,
        "Move to Space",
        move_tip,
        can_move,
        |s, tx| s.open_selection_move_menu(tx),
    )
    .on_layout(|s: &mut State, r: [f32; 4]| {
        let rect = crate::sidebar_peek::to_main_rect(s, r);
        if s.tab_selection.move_anchor != Some(rect) {
            s.tab_selection.move_anchor = Some(rect);
        }
    });
    let clear_btn = tray_button(
        l,
        "selection-clear",
        btn_w,
        &icons::CLOSE,
        14.5,
        "Clear selection",
        "Clear selection",
        true,
        move |s, tx| {
            s.clear_tab_selection();
            if reduced_motion {
                tx.instant();
            } else {
                tx.animated();
            }
        },
    );

    let count_text = text(format!("{count} selected"))
        .key("selection-count")
        .font(l.font(12.0, 520.0))
        .color(l.ink)
        .truncate()
        .min_w(0.0);

    let mut bar = row()
        .key("selection-tray")
        .role("toolbar")
        .label(format!("{count} selected"))
        .w_full()
        .h(36.0)
        .pl(if compact { 8.0 } else { 12.0 })
        .pr(if compact { 4.0 } else { 6.0 })
        .gap(1.0)
        .center_y()
        .radius(11.0)
        .fill(bg)
        .edge(border)
        .shade(shadow)
        .shrink_by(0.0)
        .transition(if reduced_motion || s.is_multi_tab_drag() { Transition::none() } else { Transition::opacity() })
        .child(count_text)
        .child(spacer())
        .child(folder_btn)
        .child(move_btn)
        .child(clear_btn);
    if s.is_multi_tab_drag() {
        // Hide the action tray visually while dragging selected tabs without shifting the
        // sidebar tab list or fixed horizontal Spaces footer (`.moving #tray { visibility: hidden }`).
        bar = bar.opacity(0.0).inert();
    }
    Some(bar)
}

impl State {
    pub fn is_tab_selected(&self, id: TabId) -> bool {
        self.tab_selection.space == Some(self.b.active_space) && self.tab_selection.contains(id)
    }

    /// Selected sidebar tabs in current top-to-bottom display order (automatically ignores any
    /// stale or hidden tab IDs).
    pub fn ordered_selected_tabs(&self) -> Vec<TabId> {
        if self.tab_selection.is_empty() || self.tab_selection.space != Some(self.b.active_space) {
            return Vec::new();
        }
        visible_sidebar_tabs(self.b.current())
            .into_iter()
            .filter(|id| self.tab_selection.contains(*id))
            .collect()
    }

    /// Clears the active multi-tab selection (keeping `anchor` for subsequent `⇧`-click from the
    /// active/last clicked tab).
    pub fn clear_tab_selection(&mut self) -> bool {
        self.tab_selection.clear()
    }

    /// Drops any selected tab IDs that are no longer visible in the active Space (e.g. after a
    /// Space switch, tab close, move, folder collapse, or Undo).
    pub fn prune_tab_selection(&mut self) {
        if self.tab_selection.space != Some(self.b.active_space) {
            self.tab_selection.reset_all();
            return;
        }
        let visible: HashSet<TabId> = visible_sidebar_tabs(self.b.current()).into_iter().collect();
        self.tab_selection.tabs.retain(|id| visible.contains(id));
        if self.tab_selection.tabs.is_empty() {
            self.tab_selection.space = None;
            self.tab_selection.move_anchor = None;
        }
        if self.tab_selection.anchor.is_some_and(|a| !visible.contains(&a)) {
            self.tab_selection.anchor = None;
        }
    }

    /// Handles a primary click on sidebar tab row `id`:
    /// - `⇧`-click: selects a contiguous range of visible sidebar rows from `anchor` to `id`
    ///   without activating `id`.
    /// - `⌘`-click (primary shortcut modifier): toggles `id` in the selection without activating it.
    /// - Plain click: clears multi-selection, sets `anchor = id`, and activates `id` normally.
    pub fn click_sidebar_tab(&mut self, id: TabId, mods: Mods, tx: &mut Tx) {
        if self.tab_selection.space.is_some() && self.tab_selection.space != Some(self.b.active_space) {
            self.tab_selection.reset_all();
        }
        let order = visible_sidebar_tabs(self.b.current());
        if !order.contains(&id) {
            self.tab_selection.reset_all();
            self.select(id);
            return;
        }

        if mods.shift {
            self.dismiss_tab_menu_quiet();
            self.hover_preview.dismiss_hard();
            let anchor = self
                .tab_selection
                .anchor
                .filter(|a| order.contains(a))
                .or_else(|| self.b.current().active.filter(|a| order.contains(a)));
            let target_idx = order.iter().position(|&t| t == id).expect("checked");
            self.tab_selection.tabs.clear();
            match anchor.and_then(|a| order.iter().position(|&t| t == a)) {
                Some(anchor_idx) => {
                    let lo = anchor_idx.min(target_idx);
                    let hi = anchor_idx.max(target_idx);
                    for &t in &order[lo..=hi] {
                        self.tab_selection.tabs.insert(t);
                    }
                    if self.tab_selection.anchor.is_none() {
                        self.tab_selection.anchor = Some(order[anchor_idx]);
                    }
                }
                None => {
                    self.tab_selection.tabs.insert(id);
                    self.tab_selection.anchor = Some(id);
                }
            }
            self.tab_selection.space = Some(self.b.active_space);
            tx.instant();
        } else if mods.cmd {
            self.dismiss_tab_menu_quiet();
            self.hover_preview.dismiss_hard();
            if !self.tab_selection.tabs.remove(&id) {
                self.tab_selection.tabs.insert(id);
            }
            self.tab_selection.anchor = Some(id);
            if self.tab_selection.tabs.is_empty() {
                self.tab_selection.space = None;
                self.tab_selection.move_anchor = None;
            } else {
                self.tab_selection.space = Some(self.b.active_space);
            }
            tx.instant();
        } else {
            self.tab_selection.clear();
            self.tab_selection.anchor = Some(id);
            self.select(id);
        }
    }

    /// Starts real inline folder naming for the current single-tier selection. Refuses mixed
    /// Regular + Kept selections without implicit conversion or auto-keeping.
    pub fn start_folder_from_selection(&mut self, tx: &mut Tx) {
        let ordered = self.ordered_selected_tabs();
        let Ok(section) = selection_folder_section(self.b.current(), &ordered) else {
            return;
        };
        self.start_folder_editor(None, section, ordered, tx);
    }

    /// Opens the Move-to-Space picker anchored to the selection tray's Move button.
    pub fn open_selection_move_menu(&mut self, tx: &mut Tx) {
        let ordered = self.ordered_selected_tabs();
        if ordered.is_empty() || space_move_targets(self, self.b.active_space).is_empty() {
            return;
        }
        let anchor = self
            .tab_selection
            .move_anchor
            .unwrap_or_else(|| crate::sidebar_peek::to_main_rect(self, [10.0, 420.0, 232.0, 36.0]));
        self.open_selection_menu_at(MenuSection::MoveToSpace, anchor, "selection-move", false, tx);
    }

    /// Moves all currently selected tabs to `dst` in their original display order, preserving each
    /// tab's regular/kept tier without auto-keeping, keeping the active page intact if not moved,
    /// and recording a targeted Undo entry that never clobbers unrelated edits.
    pub fn move_selected_tabs_to_space(&mut self, dst: SpaceId) {
        let ordered = self.ordered_selected_tabs();
        self.move_tabs_from_space(self.b.active_space, ordered, dst);
    }

    /// [`State::move_selected_tabs_to_space`] for the tabs `ordered` of Space `from`: what a move
    /// held for its busy question replays, exactly the tabs that were selected when it was made
    /// (those still in `from`).
    pub(crate) fn move_tabs_from_space(&mut self, from: SpaceId, ordered: Vec<TabId>, dst: SpaceId) {
        if dst == from {
            return;
        }
        let Some(src_priv) = self.b.space(from).map(|s| s.private) else { return };
        let Some(dst_info) = self.b.space(dst).map(|s| (s.private, s.name.clone())) else { return };
        if src_priv != dst_info.0 {
            return;
        }
        let ordered: Vec<TabId> = ordered.into_iter().filter(|t| self.b.tab(*t).is_some_and(|t| t.space == from)).collect();
        if ordered.is_empty() {
            return;
        }
        if self.hold_move(crate::jars::MoveOp::Selected(ordered.clone(), from, dst), &ordered, dst) {
            return;
        }
        let selected_set: HashSet<TabId> = ordered.iter().copied().collect();
        let src = self.b.space(from).expect("checked");
        let was_active = src.active.filter(|a| selected_set.contains(a));
        let had_page = src.active.is_some();
        let mut items: Vec<MovedTabOrigin> = Vec::with_capacity(ordered.len());
        for &id in &ordered {
            if let Some((placement, index)) = src.placement_of(id) {
                let fallback_section = if src.is_preserved(id) { Section::Kept } else { Section::Regular };
                items.push(MovedTabOrigin { tab: id, placement, index, fallback_section });
            }
        }
        let splits: Vec<Split> = src
            .splits
            .iter()
            .copied()
            .filter(|sp| selected_set.contains(&sp.a) || selected_set.contains(&sp.b))
            .collect();

        if self.b.move_tabs_to_space(&ordered, dst).is_err() {
            return;
        }
        // Their pages lived in the old space's cookie jar: they open again in this one's.
        let reloaded = self.rehome_pages() > 0;
        let n = ordered.len();
        self.clear_tab_selection();
        let note = self.moved_note(
            if n == 1 { format!("Moved to {}", dst_info.1) } else { format!("Moved {n} tabs to {}", dst_info.1) },
            dst,
            reloaded,
        );
        self.undo = Some(Undo {
            kind: UndoKind::BulkMoveTabs {
                from_space: from,
                from_private: src_priv,
                items,
                splits,
                was_active,
            },
            note: note.clone(),
            landed: None,
        });
        self.notify_undo(note);
        self.dirty = true;
        if was_active.is_some() {
            self.keys_to_page(had_page);
        }
    }

    /// Closes all currently selected tabs using Lointain's close semantics:
    /// - Regular tabs are removed and remembered (`State::closed`).
    /// - Open kept tabs close their running page and remain as muted links.
    /// - Already-closed resting kept links stay intact.
    /// Records a targeted Undo entry that restores exact ordering, folder membership, splits, and
    /// activity without losing unrelated work or leaking private data.
    pub fn close_selected_tabs(&mut self) {
        let ordered = self.ordered_selected_tabs();
        if ordered.is_empty() {
            return;
        }
        let space = self.b.active_space;
        let is_private = self.b.current().private;
        let selected_set: HashSet<TabId> = ordered.iter().copied().collect();
        let was_active = self.b.current().active.filter(|a| selected_set.contains(a));
        let was_active_native = was_active.is_some_and(|a| self.is_native_tab(a));
        let splits: Vec<Split> = self
            .b
            .current()
            .splits
            .iter()
            .copied()
            .filter(|sp| selected_set.contains(&sp.a) || selected_set.contains(&sp.b))
            .collect();

        // Capture each tab's original placement/index BEFORE mutating so indices are exact.
        let origins: BTreeMap<TabId, (Placement, usize, Section)> = ordered
            .iter()
            .filter_map(|&id| {
                let sp = self.b.current();
                let (placement, index) = sp.placement_of(id)?;
                let sec = if sp.is_preserved(id) { Section::Kept } else { Section::Regular };
                Some((id, (placement, index, sec)))
            })
            .collect();

        let mut entries: Vec<ClosedTabRestore> = Vec::new();
        let mut kept_closed_any = false;
        for &id in &ordered {
            let Some(tab_before) = self.b.tab(id).cloned() else { continue };
            let was_native = self.is_native_tab(id);
            let was_settings = self.is_settings_tab(id);
            let Some(kind) = self.kind_of(id) else { continue };
            let Some(&(placement, index, fallback_section)) = origins.get(&id) else { continue };
            if self.link_preview.as_ref().is_some_and(|p| p.source_tab == Some(id)) {
                self.close_link_preview_quiet();
            }
            match self.b.close_page(id) {
                Ok(CloseOutcome::Removed) => {
                    self.toast.clear_source(lointain_core::toast::ToastSource::Tab(id.0));
                    self.interrupt_drag(crate::drag::DragInterrupt::TabClosed(id));
                    let page = if was_native { None } else { self.hold_or_close(&tab_before, entries.len()) };
                    self.note_closed(&tab_before, kind, false, page);
                    if was_settings {
                        self.settings.recording_key = None;
                        self.settings.reset_armed = false;
                        self.settings.feedback = None;
                    }
                    self.created.remove(&id);
                    self.favicons.remove(&id);
                    self.favicon_origin.remove(&id);
                    self.nav.remove(&id);
                    self.forget_tab(id);
                    entries.push(ClosedTabRestore::Removed {
                        tab: tab_before,
                        placement,
                        index,
                        fallback_section,
                    });
                }
                Ok(CloseOutcome::KeptClosed) => {
                    kept_closed_any = true;
                    self.toast.clear_source(lointain_core::toast::ToastSource::Tab(id.0));
                    self.interrupt_drag(crate::drag::DragInterrupt::TabClosed(id));
                    if !was_native && (self.created.contains(&id) || !self.engine_live) {
                        let page = self.hold_or_close(&tab_before, entries.len());
                        self.note_closed(&tab_before, kind, true, page);
                    }
                    self.nav.remove(&id);
                    self.forget_tab(id);
                    entries.push(ClosedTabRestore::KeptClosed {
                        id,
                        prev_url: tab_before.url,
                        prev_title: tab_before.title,
                    });
                }
                Err(_) => {}
            }
        }

        self.clear_tab_selection();
        if entries.is_empty() {
            return;
        }
        // If closing removed the last private tab and no kept/pinned links remain, end private.
        if is_private && self.b.private_space().and_then(|p| self.b.space(p)).is_some_and(|p| p.is_empty()) {
            self.end_private();
            return;
        }
        let count = entries.len();
        let note = crate::confirm::bulk_close_undo_note(count, kept_closed_any);
        self.undo = Some(Undo {
            kind: UndoKind::BulkCloseTabs {
                space,
                private: is_private,
                entries,
                splits,
                was_active,
            },
            note: note.clone(),
            landed: None,
        });
        self.notify_undo(note);
        if was_active.is_some() {
            self.sync_focus_after_close(was_active_native);
        }
        self.dirty = true;
    }
}
