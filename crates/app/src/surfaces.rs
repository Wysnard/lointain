//! Single app-level coordinator for opening, replacing, refusing, and quietly dismissing
//! interactive surfaces in `crates/app`.
//!
//! Every surface keeps its own typed state struct on [`State`]; this module owns the interaction
//! rules between them in one readable, Rune-free policy table ([`policy`], [`decide_open`],
//! [`boundary_dismisses`]) and routes preparation ([`State::prepare_open`]) and navigation/session
//! boundary teardown ([`State::dismiss_for_boundary`]) through it while preserving every
//! surface-specific Chromium / Host cleanup hook verbatim.

use rune::Tx;

use crate::state::{BarMode, State};

// ---- Typed surface model & pure policy table ----------------------------------------------------

/// Every interactive surface coordinated by [`State::prepare_open`] and
/// [`State::dismiss_for_boundary`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Surface {
    /// Command bar (`NewTab`, `Edit`, `SplitWith`, `NewSplit`).
    Bar = 0,
    /// Find in page (`BarMode::Find`).
    Find = 1,
    /// Centered modal confirmation (`SpaceConfirm`).
    Confirm = 2,
    /// `Ctrl+Tab` MRU tab switcher (`Armed` or `Visible`).
    Switcher = 3,
    /// Sidebar context menu (tab, folder, space, selection, blank sidebar).
    TabMenu = 4,
    /// Web page right-click context menu.
    PageMenu = 5,
    /// Sidebar-anchored Site Information & Permissions panel.
    SiteInfo = 6,
    /// Sidebar-anchored Page Zoom popover.
    ZoomPopover = 7,
    /// Sidebar-anchored Back/Forward navigation history popover.
    NavHistory = 8,
    /// Page-card floating Link Preview.
    LinkPreview = 9,
    /// Sidebar keyboard navigation mode (`⌥⌘S`).
    SidebarKeys = 10,
    /// Inline sidebar Space rename input.
    Renaming = 11,
    /// Inline sidebar New Space input.
    CreatingSpace = 12,
    /// Inline sidebar Folder create/rename input.
    FolderEditor = 13,
    /// In-place Downloads sidebar drawer (non-modal; coexists with bar/confirm/toast).
    DownloadsDrawer = 14,
}

impl Surface {
    /// All 15 coordinated surfaces in canonical order.
    pub const ALL: [Surface; 15] = [
        Surface::Bar,
        Surface::Find,
        Surface::Confirm,
        Surface::Switcher,
        Surface::TabMenu,
        Surface::PageMenu,
        Surface::SiteInfo,
        Surface::ZoomPopover,
        Surface::NavHistory,
        Surface::LinkPreview,
        Surface::SidebarKeys,
        Surface::Renaming,
        Surface::CreatingSpace,
        Surface::FolderEditor,
        Surface::DownloadsDrawer,
    ];

    /// The 14 primary surfaces covered by the 14x14 surface collision matrix.
    pub const PRIMARY: [Surface; 14] = [
        Surface::Bar,
        Surface::Find,
        Surface::Confirm,
        Surface::Switcher,
        Surface::TabMenu,
        Surface::PageMenu,
        Surface::SiteInfo,
        Surface::ZoomPopover,
        Surface::NavHistory,
        Surface::LinkPreview,
        Surface::SidebarKeys,
        Surface::Renaming,
        Surface::CreatingSpace,
        Surface::FolderEditor,
    ];

    /// Compact bitmask bit for pure policy evaluation.
    pub const fn bit(self) -> u16 {
        1u16 << (self as u8)
    }

    /// Structural category of this surface.
    pub const fn kind(self) -> SurfaceKind {
        match self {
            Surface::Bar
            | Surface::Find
            | Surface::Confirm
            | Surface::Switcher
            | Surface::TabMenu
            | Surface::PageMenu => SurfaceKind::WindowModal,
            Surface::LinkPreview => SurfaceKind::PageModal,
            Surface::SiteInfo | Surface::ZoomPopover | Surface::NavHistory => SurfaceKind::SidebarPopover,
            Surface::Renaming | Surface::CreatingSpace | Surface::FolderEditor => SurfaceKind::InlineEditor,
            Surface::SidebarKeys => SurfaceKind::SidebarMode,
            Surface::DownloadsDrawer => SurfaceKind::SidebarDrawer,
        }
    }

    /// True when this surface lives in the full-window overlay (`bar_window`) covering the page,
    /// so late Chromium page events must be refused while it is active.
    pub const fn covers_page(self) -> bool {
        matches!(self.kind(), SurfaceKind::WindowModal)
    }

    /// True when opening this surface intentionally pauses `sidebar_keys` (`paused(s)`) instead of
    /// ending it, so closing it restores focus to the sidebar row.
    pub const fn pauses_sidebar_keys(self) -> bool {
        matches!(
            self,
            Surface::Switcher
                | Surface::TabMenu
                | Surface::PageMenu
                | Surface::SiteInfo
                | Surface::ZoomPopover
                | Surface::NavHistory
        )
    }

    /// True when this surface is anchored inside the sidebar and keeps a peeking sidebar open.
    pub const fn holds_peek_open(self) -> bool {
        matches!(
            self,
            Surface::TabMenu
                | Surface::SiteInfo
                | Surface::ZoomPopover
                | Surface::NavHistory
                | Surface::Renaming
                | Surface::CreatingSpace
                | Surface::FolderEditor
                | Surface::DownloadsDrawer
        )
    }

    /// True when opening this surface hides the peeking sidebar.
    pub const fn hides_peek_on_open(self) -> bool {
        !self.holds_peek_open()
    }

    /// True when opening this surface drops keyboard focus from `agent_pill` without stealing focus
    /// back to the page (`agent_pill::leave_keys`, keeping the card visible).
    pub const fn leaves_agent_pill_keys(self) -> bool {
        matches!(self, Surface::Bar | Surface::Find)
    }

    /// True when opening this surface dismisses `copy_hint` (pending or visible).
    pub const fn clears_copy_hint(self) -> bool {
        matches!(self, Surface::Bar | Surface::Find | Surface::SidebarKeys)
    }

    /// True when opening this surface clears `private_info_open`.
    pub const fn clears_private_info(self) -> bool {
        matches!(
            self,
            Surface::Bar | Surface::Find | Surface::SiteInfo | Surface::ZoomPopover | Surface::NavHistory
        )
    }

    /// True when opening this surface closes any open in-page dropdown (`State::open_menu`).
    pub const fn closes_open_menu(self) -> bool {
        matches!(
            self,
            Surface::Bar
                | Surface::Find
                | Surface::Confirm
                | Surface::Switcher
                | Surface::TabMenu
                | Surface::PageMenu
                | Surface::LinkPreview
        )
    }
}

/// Structural category of a coordinated surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SurfaceKind {
    /// Full-window modal in `bar_window` covering the web page.
    WindowModal,
    /// Page-card modal over `s.slot`.
    PageModal,
    /// Sidebar-anchored popover.
    SidebarPopover,
    /// Inline sidebar text editor.
    InlineEditor,
    /// Sidebar keyboard navigation mode.
    SidebarMode,
    /// Non-modal sidebar drawer.
    SidebarDrawer,
}

/// Distinguishes idle, pending-not-visible, and visible phases of a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SurfacePhase {
    Idle,
    Pending,
    Visible,
}

/// Where a surface-open request originated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OpenOrigin {
    /// Browser-window pointer/keyboard input, window shortcut, or app-initiated flow (including
    /// `MoveBusy` confirm answering our own `Command::AskBusy`).
    WindowUi,
    /// Event delivered from a Chromium web page (`Event::Shortcut`, `Event::LinkPreview`,
    /// `Event::ZoomMenu`, `Event::PageContextMenu`, `Event::SwitcherStep`).
    ChromiumEvent,
}

/// Navigation or session boundary that quietly tears down transient surfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Boundary {
    /// Switching active tab within a Space (`State::select`).
    TabSwitch,
    /// Switching active Space (`State::switch_space`).
    SpaceSwitch,
    /// Entering or toggling Private browsing (`State::open_private`).
    OpenPrivate,
    /// Ending Private browsing (`State::end_private`).
    EndPrivate,
}

/// Policy decision for one currently active surface when `next` is requested from `origin`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reaction {
    /// Keep `active` open and refuse to open `next` (no side effects).
    Refuse,
    /// Dismiss `active` quietly with its exact cleanup hooks and no focus steal.
    DismissQuiet,
    /// Commit a valid non-empty inline edit (or cancel quietly if empty/unchanged/invalid) first.
    CommitOrCancelInline,
    /// Intentional coexistence: leave `active` open.
    Coexist,
}

/// Pure, Rune-free surface interaction policy table.
///
/// Maps every `(active, next, origin)` triple to its exact [`Reaction`]:
/// 1. Any late [`OpenOrigin::ChromiumEvent`] while a page-covering [`SurfaceKind::WindowModal`] is
///    active is refused (`Reaction::Refuse`).
/// 2. Same-surface requests (`active == next`) are left to the surface's own toggle/refresh entry.
/// 3. `Confirm` refuses non-modal surfaces even from `WindowUi`; `Bar` and `Find` refuse
///    `NavHistory` and `ZoomPopover`.
/// 4. Intentional coexistence: `SidebarKeys` pauses under `{Switcher, TabMenu, PageMenu, SiteInfo,
///    ZoomPopover, NavHistory}`; `DownloadsDrawer` coexists with everything except `SidebarKeys`
///    (and opening `DownloadsDrawer` leaves non-TabMenu modals and `LinkPreview` alone).
/// 5. Inline editors (`Renaming`, `CreatingSpace`, `FolderEditor`) commit valid non-empty edits or
///    cancel quietly before opening `next`.
/// 6. Every other pair is mutually exclusive (`Reaction::DismissQuiet`).
pub const fn policy(active: Surface, next: Surface, origin: OpenOrigin) -> Reaction {
    if matches!(origin, OpenOrigin::ChromiumEvent) && active.covers_page() {
        return Reaction::Refuse;
    }

    if active as u8 == next as u8 {
        return Reaction::Coexist;
    }

    if matches!(active, Surface::Confirm) && !matches!(next.kind(), SurfaceKind::WindowModal) {
        return Reaction::Refuse;
    }

    if matches!(active, Surface::Bar | Surface::Find)
        && matches!(next, Surface::NavHistory | Surface::ZoomPopover)
    {
        return Reaction::Refuse;
    }

    if matches!(active, Surface::SidebarKeys) && next.pauses_sidebar_keys() {
        return Reaction::Coexist;
    }

    if matches!(active, Surface::DownloadsDrawer) && !matches!(next, Surface::SidebarKeys) {
        return Reaction::Coexist;
    }

    if matches!(next, Surface::DownloadsDrawer)
        && matches!(active.kind(), SurfaceKind::WindowModal | SurfaceKind::PageModal)
        && !matches!(active, Surface::TabMenu)
    {
        return Reaction::Coexist;
    }

    if matches!(active.kind(), SurfaceKind::InlineEditor) {
        return Reaction::CommitOrCancelInline;
    }

    Reaction::DismissQuiet
}

/// Pure result of evaluating [`policy`] across an entire active-surface bitmask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenPlan {
    /// At least one active surface refused `next`; perform zero mutations.
    Refused(Surface),
    /// Proceed: commit/cancel `commit_inline` bits, dismiss `dismiss_quiet` bits.
    Proceed {
        commit_inline: u16,
        dismiss_quiet: u16,
    },
}

/// Evaluates [`policy`] atomically across every active surface in `active_mask`.
/// If ANY active surface returns [`Reaction::Refuse`], returns [`OpenPlan::Refused`] so partial
/// dismissals can never happen before a refusal.
pub const fn decide_open(active_mask: u16, next: Surface, origin: OpenOrigin) -> OpenPlan {
    let mut commit_inline = 0u16;
    let mut dismiss_quiet = 0u16;
    let mut i = 0;
    while i < Surface::ALL.len() {
        let active = Surface::ALL[i];
        if (active_mask & active.bit()) != 0 {
            match policy(active, next, origin) {
                Reaction::Refuse => return OpenPlan::Refused(active),
                Reaction::CommitOrCancelInline => commit_inline |= active.bit(),
                Reaction::DismissQuiet => dismiss_quiet |= active.bit(),
                Reaction::Coexist => {}
            }
        }
        i += 1;
    }
    OpenPlan::Proceed { commit_inline, dismiss_quiet }
}

/// Whether `boundary` quietly dismisses `surface`.
pub const fn boundary_dismisses(boundary: Boundary, surface: Surface) -> bool {
    match surface {
        Surface::Bar | Surface::Find | Surface::DownloadsDrawer => false,
        Surface::Confirm => !matches!(boundary, Boundary::TabSwitch),
        Surface::Switcher
        | Surface::TabMenu
        | Surface::PageMenu
        | Surface::SiteInfo
        | Surface::ZoomPopover
        | Surface::NavHistory
        | Surface::LinkPreview
        | Surface::SidebarKeys
        | Surface::Renaming
        | Surface::CreatingSpace
        | Surface::FolderEditor => true,
    }
}

/// Whether `boundary` hides the peeking sidebar (`SpaceSwitch` and `OpenPrivate` preserve peek).
pub const fn boundary_hides_peek(boundary: Boundary) -> bool {
    matches!(boundary, Boundary::TabSwitch | Boundary::EndPrivate)
}

// ---- App-level execution on State ---------------------------------------------------------------

impl State {
    /// Distinguishes `Idle`, `Pending` (armed/loading/request-in-flight), and `Visible` phases for
    /// `surface`, including `pending_move` (Confirm::Pending), `nav_history.pending_open` / loading,
    /// `switcher` Armed, and `site_info` awaiting permissions.
    pub fn surface_phase(&self, surface: Surface) -> SurfacePhase {
        match surface {
            Surface::Bar => {
                if self.bar.open && self.bar.mode != BarMode::Find { SurfacePhase::Visible } else { SurfacePhase::Idle }
            }
            Surface::Find => {
                if self.bar.open && self.bar.mode == BarMode::Find { SurfacePhase::Visible } else { SurfacePhase::Idle }
            }
            Surface::Confirm => {
                if self.confirm.is_some() {
                    SurfacePhase::Visible
                } else if self.pending_move.is_some() {
                    SurfacePhase::Pending
                } else {
                    SurfacePhase::Idle
                }
            }
            Surface::Switcher => {
                if self.switcher.is_visible() {
                    SurfacePhase::Visible
                } else if self.switcher.is_active() {
                    SurfacePhase::Pending
                } else {
                    SurfacePhase::Idle
                }
            }
            Surface::TabMenu => if self.tab_menu.is_some() { SurfacePhase::Visible } else { SurfacePhase::Idle },
            Surface::PageMenu => if self.page_menu.is_some() { SurfacePhase::Visible } else { SurfacePhase::Idle },
            Surface::SiteInfo => match &self.site_info {
                Some(info) if info.permissions.is_some() => SurfacePhase::Visible,
                Some(_) => SurfacePhase::Pending,
                None => SurfacePhase::Idle,
            },
            Surface::ZoomPopover => if self.zoom_popover.is_some() { SurfacePhase::Visible } else { SurfacePhase::Idle },
            Surface::NavHistory => {
                if self.nav_history.is_visible() {
                    SurfacePhase::Visible
                } else if self.nav_history.is_open() || self.nav_history.pending_open.is_some() {
                    SurfacePhase::Pending
                } else {
                    SurfacePhase::Idle
                }
            }
            Surface::LinkPreview => if self.link_preview.is_some() { SurfacePhase::Visible } else { SurfacePhase::Idle },
            Surface::SidebarKeys => if self.sidebar_keys.is_on() { SurfacePhase::Visible } else { SurfacePhase::Idle },
            Surface::Renaming => if self.renaming.is_some() { SurfacePhase::Visible } else { SurfacePhase::Idle },
            Surface::CreatingSpace => if self.creating_space.is_some() { SurfacePhase::Visible } else { SurfacePhase::Idle },
            Surface::FolderEditor => if self.folder_editor.is_some() { SurfacePhase::Visible } else { SurfacePhase::Idle },
            Surface::DownloadsDrawer => if self.downloads_drawer.open { SurfacePhase::Visible } else { SurfacePhase::Idle },
        }
    }

    /// True when `surface` participates in coordination checks.
    ///
    /// Crucially, `Confirm::Pending` (`pending_move` waiting on `AskBusy`) is NOT active so it
    /// never triggers `Confirm` modal refusal or gets dropped when another surface opens.
    /// Conversely, `Switcher::Pending` (`Armed`, 0-140ms) and `NavHistory::Pending` (`pending_open`
    /// or `loading`) ARE active so `Armed` switcher is protected from late races and pending
    /// `nav_history` hover timers are cancelled cleanly when a modal/popover opens.
    pub fn is_surface_active(&self, surface: Surface) -> bool {
        match surface {
            Surface::Confirm => self.confirm.is_some(),
            _ => !matches!(self.surface_phase(surface), SurfacePhase::Idle),
        }
    }

    /// Bitmask of all currently active coordinated surfaces.
    pub fn active_surfaces_mask(&self) -> u16 {
        let mut mask = 0u16;
        for s in Surface::ALL {
            if self.is_surface_active(s) {
                mask |= s.bit();
            }
        }
        mask
    }

    /// True when any page-covering modal (`Bar`, `Find`, `Confirm`, `Switcher`, `TabMenu`,
    /// `PageMenu`) is currently active.
    pub fn has_page_covering_modal(&self) -> bool {
        let mask = self.active_surfaces_mask();
        const MODAL_MASK: u16 = Surface::Bar.bit()
            | Surface::Find.bit()
            | Surface::Confirm.bit()
            | Surface::Switcher.bit()
            | Surface::TabMenu.bit()
            | Surface::PageMenu.bit();
        (mask & MODAL_MASK) != 0
    }

    /// True when any active surface should pause draining `queued_moves` in `poll_pending_move`.
    pub fn blocks_queued_moves(&self) -> bool {
        let mask = self.active_surfaces_mask();
        const BLOCK_MASK: u16 = Surface::Bar.bit()
            | Surface::Find.bit()
            | Surface::Confirm.bit()
            | Surface::Switcher.bit()
            | Surface::TabMenu.bit()
            | Surface::PageMenu.bit()
            | Surface::LinkPreview.bit()
            | Surface::SiteInfo.bit();
        (mask & BLOCK_MASK) != 0
    }

    /// Prepares `State` to open `next` from `origin` according to [`policy`].
    ///
    /// Returns `false` (with zero mutations) if any currently active surface refuses `next`.
    /// Otherwise atomically commits/cancels active inline editors, quietly dismisses competing
    /// surfaces (preserving every cleanup hook), and updates supporting surfaces (`peek`,
    /// `hover_preview`, `appearance`, `agent_pill`, `copy_hint`, `open_menu`, `private_info_open`).
    pub fn prepare_open(&mut self, next: Surface, origin: OpenOrigin, tx: &mut Tx) -> bool {
        let mask = self.active_surfaces_mask();
        let OpenPlan::Proceed { commit_inline, dismiss_quiet } = decide_open(mask, next, origin) else {
            return false;
        };

        // 1. Commit valid non-empty inline edits (or cancel quietly if empty) before replacing.
        for s in Surface::ALL {
            if (commit_inline & s.bit()) != 0 {
                self.commit_or_cancel_inline_quiet(s);
            }
        }

        // 2. Quietly dismiss every competing surface with its exact cleanup hook.
        let keep_bar_window_covered = matches!(next, Surface::Bar | Surface::Find);
        for s in Surface::ALL {
            if (dismiss_quiet & s.bit()) != 0 {
                self.dismiss_surface_quiet(s, (!keep_bar_window_covered).then_some(&mut *tx));
            }
        }

        // 3. Supporting surfaces whose lifecycle depends on `next`.
        if next.leaves_agent_pill_keys() {
            crate::agent_pill::leave_keys(self);
        }
        if next.hides_peek_on_open() {
            self.peek.hide_now();
        }
        if next == Surface::TabMenu {
            self.hover_preview.cancel_for_menu();
            self.cancel_drag();
        } else {
            self.hover_preview.dismiss_hard();
        }
        self.close_appearance_picker();
        if next.closes_open_menu() {
            self.open_menu.close();
        }
        if next.clears_copy_hint() {
            self.copy_hint.dismiss();
        }
        if next.clears_private_info() {
            self.private_info_open = false;
        }
        if matches!(next, Surface::Bar | Surface::Find) {
            self.focused_tab = None;
        }

        true
    }

    /// Quietly tears down transient surfaces when crossing a navigation or session [`Boundary`].
    ///
    /// Inline editors cancel quietly without hijacking the navigation, `queued_moves` is never
    /// drained here, `EndPrivate` preserves non-private `link_preview` while synchronously sending
    /// `PageMenuCancel` for any open `page_menu`, and `SpaceSwitch`/`OpenPrivate` preserve `peek`.
    pub fn dismiss_for_boundary(&mut self, boundary: Boundary) {
        self.link_status.clear();
        if boundary_hides_peek(boundary) {
            self.peek.hide_now();
        }
        if boundary != Boundary::EndPrivate {
            self.hover_preview.dismiss_hard();
        }
        for s in Surface::ALL {
            if !boundary_dismisses(boundary, s) || !self.is_surface_active(s) {
                continue;
            }
            if boundary == Boundary::EndPrivate && s == Surface::LinkPreview {
                if self.link_preview.as_ref().is_some_and(|p| p.private) {
                    self.close_link_preview_quiet();
                }
                continue;
            }
            self.dismiss_surface_quiet(s, None);
        }
        self.close_appearance_picker();
        self.copy_hint.on_private_ended();
        self.private_info_open = false;
    }

    fn dismiss_bar_quiet(&mut self, tx: Option<&mut Tx>) {
        self.bar.open = false;
        if let Some(tx) = tx {
            crate::agent_pill::uncovered(self, tx);
        }
        self.bar.card_rect = None;
        crate::bar::sync_card_rect(self);
        self.bar.scope = None;
        self.colour_folder = None;
        self.bar.saved_query.clear();
        self.bar.saved_sel = 0;
        self.bar.pop_swallow_repeat = false;
        crate::suggest::clear(self);
        crate::sync_bar_overlay_no_tx(self);
    }

    fn dismiss_surface_quiet(&mut self, surface: Surface, tx: Option<&mut Tx>) {
        match surface {
            Surface::Bar => {
                if self.bar.open && self.bar.mode != BarMode::Find {
                    self.dismiss_bar_quiet(tx);
                }
            }
            Surface::Find => {
                if self.bar.open && self.bar.mode == BarMode::Find {
                    crate::find::stop_active(self);
                    self.dismiss_bar_quiet(tx);
                }
            }
            Surface::Confirm => self.dismiss_confirm_quiet(),
            Surface::Switcher => crate::switcher::dismiss_quiet(self),
            Surface::TabMenu => self.dismiss_tab_menu_quiet(),
            Surface::PageMenu => self.dismiss_page_menu_quiet(),
            Surface::SiteInfo => {
                self.close_site_info();
            }
            Surface::ZoomPopover => {
                self.close_zoom_popover();
            }
            Surface::NavHistory => {
                self.close_nav_history();
            }
            Surface::LinkPreview => self.close_link_preview_quiet(),
            Surface::SidebarKeys => crate::sidebar_keys::end(self),
            Surface::Renaming => {
                self.renaming = None;
                self.renaming_focused = false;
            }
            Surface::CreatingSpace => {
                self.clear_new_space();
            }
            Surface::FolderEditor => {
                self.folder_editor = None;
            }
            Surface::DownloadsDrawer => {
                self.downloads_drawer.open = false;
                self.downloads_drawer.reset_transient();
            }
        }
    }

    fn commit_or_cancel_inline_quiet(&mut self, surface: Surface) {
        match surface {
            Surface::Renaming => {
                self.renaming_focused = false;
                if let Some((sid, edit)) = self.renaming.take()
                    && !self.b.in_private()
                    && self.b.active_space == sid
                    && self.b.space(sid).is_some_and(|s| !s.private)
                    && !edit.text.trim().is_empty()
                {
                    self.rename_space_to(sid, &edit.text);
                }
            }
            Surface::CreatingSpace => {
                self.creating_space_empty_tried = false;
                if let Some(edit) = self.creating_space.take()
                    && let Ok(clean) = lointain_core::Browser::normalize_space_name(&edit.text)
                {
                    self.b.new_space(&clean);
                    crate::spaces_footer::reveal_active(self);
                    self.dirty = true;
                }
            }
            Surface::FolderEditor => {
                let Some(ed) = self.folder_editor.take() else { return };
                let name = ed.input.text.trim();
                if name.is_empty() {
                    return;
                }
                let sp = self.b.active_space;
                match ed.folder {
                    Some(fid) => {
                        let unchanged = self.b.space(sp).and_then(|s| s.folder(fid)).is_some_and(|f| f.name == name);
                        if !unchanged {
                            let snap = self.snapshot_undo("Folder saved", None);
                            if self.b.rename_folder(sp, fid, name).is_ok() {
                                self.undo = Some(snap);
                                self.notify_undo("Folder saved");
                                self.dirty = true;
                            }
                        }
                    }
                    None => {
                        let snap = self.snapshot_undo("Folder saved", None);
                        if self.b.create_folder(sp, name, ed.section, &ed.initial_tabs).is_ok() {
                            for &tid in &ed.initial_tabs {
                                let _ = self.b.unsplit(tid);
                            }
                            self.clear_tab_selection();
                            self.undo = Some(snap);
                            self.notify_undo("Folder saved");
                            self.dirty = true;
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_table_covers_all_450_ordered_triples_with_zero_unintended_coexistence() {
        let mut count = 0usize;
        for &active in &Surface::ALL {
            for &next in &Surface::ALL {
                for origin in [OpenOrigin::WindowUi, OpenOrigin::ChromiumEvent] {
                    count += 1;
                    let r = policy(active, next, origin);
                    // 1. Late Chromium events while any page-covering modal is active MUST refuse.
                    if origin == OpenOrigin::ChromiumEvent && active.covers_page() {
                        assert_eq!(r, Reaction::Refuse, "{active:?} -> {next:?} ({origin:?}) must refuse");
                        continue;
                    }
                    // 2. Same-surface WindowUi (or non-page-covering ChromiumEvent) coexists for in-place handling.
                    if active == next {
                        assert_eq!(r, Reaction::Coexist, "same surface {active:?} ({origin:?})");
                        continue;
                    }
                    // 3. Confirm refuses all non-modal surfaces even on WindowUi.
                    if active == Surface::Confirm && next.kind() != SurfaceKind::WindowModal {
                        assert_eq!(r, Reaction::Refuse, "Confirm must refuse non-modal {next:?}");
                        continue;
                    }
                    // 4. Bar/Find refuse NavHistory and ZoomPopover even on WindowUi.
                    if matches!(active, Surface::Bar | Surface::Find)
                        && matches!(next, Surface::NavHistory | Surface::ZoomPopover)
                    {
                        assert_eq!(r, Reaction::Refuse, "{active:?} must refuse {next:?}");
                        continue;
                    }
                    // 5. Intentional coexistence is strictly limited to sidebar_keys pause and downloads_drawer.
                    if r == Reaction::Coexist {
                        let allowed = (active == Surface::SidebarKeys && next.pauses_sidebar_keys())
                            || (active == Surface::DownloadsDrawer && next != Surface::SidebarKeys)
                            || (next == Surface::DownloadsDrawer
                                && matches!(active.kind(), SurfaceKind::WindowModal | SurfaceKind::PageModal)
                                && active != Surface::TabMenu);
                        assert!(allowed, "unexpected Coexist for {active:?} -> {next:?} ({origin:?})");
                    }
                    // 6. Inline editors always commit-or-cancel before opening another surface.
                    if active.kind() == SurfaceKind::InlineEditor && next != Surface::DownloadsDrawer {
                        assert_eq!(r, Reaction::CommitOrCancelInline, "inline {active:?} -> {next:?}");
                    }
                }
            }
        }
        assert_eq!(count, 15 * 15 * 2);
    }

    #[test]
    fn decide_open_is_atomic_on_refusal_even_with_multiple_active_surfaces() {
        // When both a dismissible surface (`SiteInfo`) and a refusing modal (`Confirm`) are active,
        // `decide_open` MUST refuse atomically rather than partially dismissing `SiteInfo`.
        let mask = Surface::SiteInfo.bit() | Surface::Confirm.bit();
        assert_eq!(
            decide_open(mask, Surface::ZoomPopover, OpenOrigin::WindowUi),
            OpenPlan::Refused(Surface::Confirm)
        );
        assert_eq!(
            decide_open(mask, Surface::LinkPreview, OpenOrigin::ChromiumEvent),
            OpenPlan::Refused(Surface::Confirm)
        );

        // When `SidebarKeys` + `SiteInfo` are active and `TabMenu` opens: `SiteInfo` is dismissed
        // quietly while `SidebarKeys` coexists (paused).
        let paused_mask = Surface::SidebarKeys.bit() | Surface::SiteInfo.bit();
        assert_eq!(
            decide_open(paused_mask, Surface::TabMenu, OpenOrigin::WindowUi),
            OpenPlan::Proceed {
                commit_inline: 0,
                dismiss_quiet: Surface::SiteInfo.bit(),
            }
        );

        // When `Renaming` + `SidebarKeys` are active and `SiteInfo` opens: `Renaming` commits/cancels
        // while `SidebarKeys` stays paused.
        let edit_mask = Surface::Renaming.bit() | Surface::SidebarKeys.bit();
        assert_eq!(
            decide_open(edit_mask, Surface::SiteInfo, OpenOrigin::WindowUi),
            OpenPlan::Proceed {
                commit_inline: Surface::Renaming.bit(),
                dismiss_quiet: 0,
            }
        );
    }

    #[test]
    fn boundary_rules_match_session_and_peek_invariants() {
        // All 4 boundaries dismiss inline editors, popovers, context menus, switcher, sidebar_keys, link_preview.
        for b in [Boundary::TabSwitch, Boundary::SpaceSwitch, Boundary::OpenPrivate, Boundary::EndPrivate] {
            for s in [
                Surface::Switcher,
                Surface::TabMenu,
                Surface::PageMenu,
                Surface::SiteInfo,
                Surface::ZoomPopover,
                Surface::NavHistory,
                Surface::LinkPreview,
                Surface::SidebarKeys,
                Surface::Renaming,
                Surface::CreatingSpace,
                Surface::FolderEditor,
            ] {
                assert!(boundary_dismisses(b, s), "{b:?} must dismiss {s:?}");
            }
            assert!(!boundary_dismisses(b, Surface::Bar));
            assert!(!boundary_dismisses(b, Surface::Find));
            assert!(!boundary_dismisses(b, Surface::DownloadsDrawer));
        }
        // Confirm survives TabSwitch, dismissed on SpaceSwitch/OpenPrivate/EndPrivate.
        assert!(!boundary_dismisses(Boundary::TabSwitch, Surface::Confirm));
        assert!(boundary_dismisses(Boundary::SpaceSwitch, Surface::Confirm));
        assert!(boundary_dismisses(Boundary::OpenPrivate, Surface::Confirm));
        assert!(boundary_dismisses(Boundary::EndPrivate, Surface::Confirm));

        // Peek preserved on SpaceSwitch & OpenPrivate, hidden on TabSwitch & EndPrivate.
        assert!(boundary_hides_peek(Boundary::TabSwitch));
        assert!(!boundary_hides_peek(Boundary::SpaceSwitch));
        assert!(!boundary_hides_peek(Boundary::OpenPrivate));
        assert!(boundary_hides_peek(Boundary::EndPrivate));
    }

    #[test]
    fn surface_metadata_helpers_match_taxonomy() {
        // Exactly 6 surfaces cover the page (WindowModal).
        let modals: Vec<Surface> = Surface::ALL.into_iter().filter(|s| s.covers_page()).collect();
        assert_eq!(
            modals,
            vec![
                Surface::Bar,
                Surface::Find,
                Surface::Confirm,
                Surface::Switcher,
                Surface::TabMenu,
                Surface::PageMenu,
            ]
        );
        // Exactly 6 surfaces pause sidebar_keys.
        let pausers: Vec<Surface> = Surface::ALL.into_iter().filter(|s| s.pauses_sidebar_keys()).collect();
        assert_eq!(
            pausers,
            vec![
                Surface::Switcher,
                Surface::TabMenu,
                Surface::PageMenu,
                Surface::SiteInfo,
                Surface::ZoomPopover,
                Surface::NavHistory,
            ]
        );
        // Sidebar-anchored surfaces hold peek open; full-window modals, link_preview, sidebar_keys hide it.
        assert!(Surface::TabMenu.holds_peek_open());
        assert!(Surface::SiteInfo.holds_peek_open());
        assert!(Surface::ZoomPopover.holds_peek_open());
        assert!(Surface::NavHistory.holds_peek_open());
        assert!(Surface::Renaming.holds_peek_open());
        assert!(Surface::CreatingSpace.holds_peek_open());
        assert!(Surface::FolderEditor.holds_peek_open());
        assert!(Surface::DownloadsDrawer.holds_peek_open());
        assert!(Surface::Bar.hides_peek_on_open());
        assert!(Surface::Find.hides_peek_on_open());
        assert!(Surface::Confirm.hides_peek_on_open());
        assert!(Surface::Switcher.hides_peek_on_open());
        assert!(Surface::PageMenu.hides_peek_on_open());
        assert!(Surface::LinkPreview.hides_peek_on_open());
        assert!(Surface::SidebarKeys.hides_peek_on_open());
        // Agent pill drops keys only on Bar/Find.
        assert!(Surface::Bar.leaves_agent_pill_keys());
        assert!(Surface::Find.leaves_agent_pill_keys());
        assert!(!Surface::Confirm.leaves_agent_pill_keys());
    }
}
