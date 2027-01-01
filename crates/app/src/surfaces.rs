//! Single app-level coordinator for opening, replacing, refusing, and quietly dismissing
//! interactive surfaces in `crates/app`.
//!
//! Every surface keeps its own typed state struct on [`State`]; this module owns the interaction
//! rules between them in one readable, Rune-free policy table ([`policy`], [`decide_open`],
//! [`boundary_reaction`]) and routes preparation ([`State::prepare_open`]) and navigation/session
//! boundary teardown ([`State::dismiss_for_boundary`]) through it while preserving every
//! surface-specific Chromium / Host cleanup hook verbatim. What a lesser interaction closes
//! ([`Teardown`]) and where the keys go after a close ([`Keys`]) are said here too.

use lointain_core::{FolderId, TabId};
use lointain_engine::Command;
use rune::Tx;

use crate::state::{BarMode, State};

// ---- What closes beside a replacement, and where the keys go --------------------------------------

/// Something the person (or a page) did that closes a few surfaces, moving no keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Teardown {
    /// A tab or folder is picked up in the sidebar.
    Drag,
    /// The peeking sidebar goes away.
    PeekDismiss,
    /// A press on the window's or the peek's background.
    BackgroundPress,
    /// A Space dot is dragged to reorder.
    SpaceReorder,
    /// ⌘ or ⇧ click picks more tabs.
    SelectionClick,
    /// A press in the page gave it the keys.
    PageFocused,
    /// The page under the tab changed by itself or from its history list.
    PagePopovers,
    /// The tab on screen goes somewhere else.
    TabNavigate,
    /// Settings, Welcome or History comes up.
    NativePage,
    /// The docked sidebar is hidden.
    SidebarHide,
}

/// Where the keys go when what had them closes.
pub(crate) enum Keys {
    /// An element of the main window (with a focus ring or not): what closed was in another
    /// window, so `poll` focuses it there.
    Element(String, bool),
    /// This tab's page if it is on screen, else the active tab's, else Lointain's own UI.
    Page(Option<TabId>),
}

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

#[cfg(test)]
impl Boundary {
    const ALL: [Boundary; 4] = [Boundary::TabSwitch, Boundary::SpaceSwitch, Boundary::OpenPrivate, Boundary::EndPrivate];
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
///    `NavHistory` and `ZoomPopover`; inline editors and `LinkPreview` refuse `NavHistory` so
///    hovering Back/Forward while typing or reading a preview never steals focus or closes it.
/// 4. Intentional coexistence: `SidebarKeys` pauses under `{Switcher, TabMenu, PageMenu, SiteInfo,
///    ZoomPopover, NavHistory}`; `LinkPreview` coexists with `ZoomPopover` so `⌘+`/`⌘-`/`⌘0` never
///    destroys an open preview; `DownloadsDrawer` coexists with everything except `SidebarKeys`
///    (and opening `DownloadsDrawer` leaves non-TabMenu modals and `LinkPreview` alone).
/// 5. In-place, undoable inline editors (`Renaming`, `FolderEditor`) commit valid non-empty edits
///    or cancel quietly before opening `next`. `CreatingSpace` cancels quietly (`DismissQuiet`) so
///    clicking another surface never creates a phantom Space or switches away from the current tab.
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

    if matches!(active.kind(), SurfaceKind::InlineEditor) && matches!(next, Surface::NavHistory) {
        return Reaction::Refuse;
    }

    if matches!(active, Surface::LinkPreview) && matches!(next, Surface::NavHistory) {
        return Reaction::Refuse;
    }

    if matches!(active, Surface::SidebarKeys) && next.pauses_sidebar_keys() {
        return Reaction::Coexist;
    }

    if matches!(active, Surface::LinkPreview) && matches!(next, Surface::ZoomPopover) {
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

    if matches!(active, Surface::Renaming | Surface::FolderEditor) {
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

/// True when opening `next` from `origin` would be refused given `active_mask`, with zero side effects.
pub const fn would_refuse(active_mask: u16, next: Surface, origin: OpenOrigin) -> bool {
    matches!(decide_open(active_mask, next, origin), OpenPlan::Refused(_))
}

/// Exact coordinator [`Reaction`] for `surface` when crossing `boundary`:
/// - `Bar` and `DownloadsDrawer` survive every boundary (`Coexist`).
/// - `Find` survives `TabSwitch` and `SpaceSwitch`, as the bar does, and searches the tab then on
///   screen. It closes on `OpenPrivate` and `EndPrivate`: its words never cross into a private page.
/// - `Confirm` stays put on `TabSwitch` and dismisses quietly on the other three.
/// - In-place inline editors (`Renaming`, `FolderEditor`) commit valid non-empty edits on
///   `TabSwitch` and `SpaceSwitch` (before the Space changes — never silently losing a typed
///   folder or Space name) and cancel quietly on `OpenPrivate` / `EndPrivate`.
/// - `CreatingSpace` and all other transient surfaces dismiss quietly on every boundary.
pub const fn boundary_reaction(boundary: Boundary, surface: Surface) -> Reaction {
    match surface {
        Surface::Bar | Surface::DownloadsDrawer => Reaction::Coexist,
        Surface::Find => {
            if matches!(boundary, Boundary::TabSwitch | Boundary::SpaceSwitch) {
                Reaction::Coexist
            } else {
                Reaction::DismissQuiet
            }
        }
        Surface::Confirm => {
            if matches!(boundary, Boundary::TabSwitch) {
                Reaction::Coexist
            } else {
                Reaction::DismissQuiet
            }
        }
        Surface::Renaming | Surface::FolderEditor => {
            if matches!(boundary, Boundary::TabSwitch | Boundary::SpaceSwitch) {
                Reaction::CommitOrCancelInline
            } else {
                Reaction::DismissQuiet
            }
        }
        Surface::Switcher
        | Surface::TabMenu
        | Surface::PageMenu
        | Surface::SiteInfo
        | Surface::ZoomPopover
        | Surface::NavHistory
        | Surface::LinkPreview
        | Surface::SidebarKeys
        | Surface::CreatingSpace => Reaction::DismissQuiet,
    }
}

/// Whether `boundary` tears down (dismisses or commits) `surface`.
pub const fn boundary_dismisses(boundary: Boundary, surface: Surface) -> bool {
    !matches!(boundary_reaction(boundary, surface), Reaction::Coexist)
}

/// Bitmask of all page-covering [`SurfaceKind::WindowModal`] surfaces, derived from [`Surface::covers_page`].
pub const fn modal_mask() -> u16 {
    let mut mask = 0u16;
    let mut i = 0;
    while i < Surface::ALL.len() {
        let s = Surface::ALL[i];
        if s.covers_page() {
            mask |= s.bit();
        }
        i += 1;
    }
    mask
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
        (self.active_surfaces_mask() & modal_mask()) != 0
    }

    /// True when opening `next` from the current `surface_origin` would be refused by an active
    /// surface, without mutating state.
    pub fn would_refuse_open(&self, next: Surface) -> bool {
        self.would_refuse_open_with_origin(next, self.surface_origin)
    }

    /// True when opening `next` from an explicit `origin` would be refused by an active surface,
    /// without mutating state.
    pub fn would_refuse_open_with_origin(&self, next: Surface, origin: OpenOrigin) -> bool {
        would_refuse(self.active_surfaces_mask(), next, origin)
    }

    /// True when any sidebar-anchored transient surface is currently open and must keep the
    /// peeking sidebar open (`sidebar_peek::is_held_open`).
    ///
    /// Checks `nav_history.is_open()` rather than `pending_open` so hovering a Back/Forward arrow
    /// before the menu opens does not pin peek open.
    pub fn has_peek_holding_surface(&self) -> bool {
        Surface::ALL.into_iter().any(|s| {
            s.holds_peek_open()
                && s != Surface::DownloadsDrawer
                && match s {
                    Surface::NavHistory => self.nav_history.is_open(),
                    _ => self.is_surface_active(s),
                }
        })
    }

    /// True when any surface that intentionally pauses `sidebar_keys` (`Switcher`, `TabMenu`,
    /// `PageMenu`, `SiteInfo`, `ZoomPopover`, `NavHistory`) is currently open (`sidebar_keys::paused`).
    ///
    /// Checks `nav_history.is_open()` rather than `pending_open` so hovering a Back/Forward arrow
    /// before the menu opens does not pause sidebar keyboard navigation.
    pub fn has_sidebar_keys_pausing_surface(&self) -> bool {
        Surface::ALL.into_iter().any(|s| {
            s.pauses_sidebar_keys()
                && match s {
                    Surface::NavHistory => self.nav_history.is_open(),
                    _ => self.is_surface_active(s),
                }
        })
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

    /// Prepares `State` to open `next` using the current `self.surface_origin` (`ChromiumEvent`
    /// inside `State::on_engine`, `WindowUi` everywhere else) according to [`policy`].
    pub fn prepare_open(&mut self, next: Surface, tx: &mut Tx) -> bool {
        self.prepare_open_with_origin(next, self.surface_origin, tx)
    }

    /// Prepares `State` to open `next` from an explicit `origin` according to [`policy`].
    ///
    /// Returns `false` (with zero mutations) if any currently active surface refuses `next`.
    /// Otherwise atomically commits/cancels active inline editors (preserving `tab_selection` when
    /// `next == Surface::TabMenu` so right-clicking selected tabs or clicking Move still opens the
    /// selection menu), quietly dismisses competing surfaces (preserving every cleanup hook), and
    /// updates supporting surfaces (`peek`, `hover_preview`, `appearance`, `agent_pill`,
    /// `copy_hint`, `open_menu`, `private_info_open`).
    pub fn prepare_open_with_origin(&mut self, next: Surface, origin: OpenOrigin, tx: &mut Tx) -> bool {
        let mask = self.active_surfaces_mask();
        let OpenPlan::Proceed { commit_inline, dismiss_quiet } = decide_open(mask, next, origin) else {
            return false;
        };

        // 1. Commit valid non-empty inline edits (or cancel quietly if empty) before replacing.
        let keep_selection = next == Surface::TabMenu;
        let keep_on_duplicate = matches!(
            next.kind(),
            SurfaceKind::WindowModal | SurfaceKind::PageModal | SurfaceKind::SidebarDrawer
        );
        for s in Surface::ALL {
            if (commit_inline & s.bit()) != 0 {
                self.commit_or_cancel_inline_quiet(s, keep_selection, keep_on_duplicate, false);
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
    /// `TabSwitch` and `SpaceSwitch` commit valid in-place inline edits (`Renaming`, `FolderEditor`)
    /// before switching (and `TabSwitch` preserves a duplicate folder draft with its error);
    /// `CreatingSpace` cancels quietly on every boundary; `OpenPrivate` and `EndPrivate` cancel all
    /// inline editors; `SpaceSwitch`, `OpenPrivate`, and `EndPrivate` dismiss `Find`/`Confirm`
    /// quietly; `queued_moves` is never drained here; `EndPrivate` preserves non-private
    /// `link_preview` while synchronously sending `PageMenuCancel` for any open `page_menu`;
    /// `SpaceSwitch`/`OpenPrivate` preserve `peek`.
    pub fn dismiss_for_boundary(&mut self, boundary: Boundary) {
        self.link_status.clear();
        if boundary_hides_peek(boundary) {
            self.peek.hide_now();
        }
        if boundary != Boundary::EndPrivate {
            self.hover_preview.dismiss_hard();
        }
        for s in Surface::ALL {
            let reaction = boundary_reaction(boundary, s);
            if matches!(reaction, Reaction::Coexist) || !self.is_surface_active(s) {
                continue;
            }
            if boundary == Boundary::EndPrivate && s == Surface::LinkPreview {
                if self.link_preview.as_ref().is_some_and(|p| p.private) {
                    self.close_link_preview_quiet();
                }
                continue;
            }
            match reaction {
                Reaction::CommitOrCancelInline => {
                    self.commit_or_cancel_inline_quiet(
                        s,
                        false,
                        boundary == Boundary::TabSwitch,
                        boundary == Boundary::SpaceSwitch,
                    );
                }
                Reaction::DismissQuiet => self.dismiss_surface_quiet(s, None),
                Reaction::Refuse | Reaction::Coexist => {}
            }
        }
        self.close_appearance_picker();
        self.copy_hint.on_private_ended();
        self.private_info_open = false;
    }

    /// Quietly closes what `why` closes. True when something went.
    pub fn dismiss_for_teardown(&mut self, why: Teardown) -> bool {
        use Surface::{CreatingSpace, Find, FolderEditor, NavHistory, Renaming, SiteInfo, TabMenu, ZoomPopover};
        use Teardown as T;
        let surfaces: &[Surface] = match why {
            T::Drag => &[TabMenu, Renaming, CreatingSpace],
            T::PeekDismiss => &[TabMenu, SiteInfo, ZoomPopover, NavHistory, Renaming, CreatingSpace, FolderEditor],
            T::BackgroundPress => &[SiteInfo, ZoomPopover, NavHistory],
            T::SpaceReorder => &[TabMenu, SiteInfo, ZoomPopover, NavHistory],
            T::SelectionClick => &[TabMenu],
            T::PageFocused | T::PagePopovers => &[SiteInfo, ZoomPopover],
            T::TabNavigate => &[SiteInfo, NavHistory],
            T::NativePage => &[SiteInfo, TabMenu, Find],
            T::SidebarHide => &[SiteInfo, Renaming, CreatingSpace],
        };
        let mut closed = false;
        for &s in surfaces {
            if self.is_surface_active(s) {
                self.dismiss_surface_quiet(s, None);
                closed = true;
            }
        }
        if !matches!(why, T::BackgroundPress | T::PagePopovers | T::TabNavigate | T::NativePage) {
            closed |= self.hover_preview.dismiss_hard();
        }
        if !matches!(why, T::Drag | T::SelectionClick | T::PagePopovers | T::TabNavigate) {
            self.close_appearance_picker();
        }
        if matches!(why, T::SpaceReorder | T::PageFocused) {
            closed |= self.copy_hint.dismiss_clear_interaction();
        }
        if why == T::PeekDismiss {
            closed |= self.clear_tab_selection();
            closed |= self.cancel_space_reorder();
        }
        closed
    }

    /// Quietly closes the menu of folder `fid`, which is going.
    pub(crate) fn dismiss_surfaces_for_folder(&mut self, fid: FolderId) {
        if self.tab_menu.as_ref().is_some_and(|m| m.targets_folder(fid)) {
            self.dismiss_tab_menu_quiet();
        }
    }

    /// Gives the keys back after a close.
    pub(crate) fn give_keys(&mut self, to: Keys, tx: &mut Tx) {
        match to {
            Keys::Element(key, ring) => {
                self.restore_focus = Some((key.clone(), ring));
                if self.bar_inline {
                    tx.focus(key, ring);
                }
            }
            Keys::Page(tab) => {
                let on_screen = tab.filter(|&t| self.b.current().contains(t) && self.b.tab(t).is_some_and(|x| x.open));
                match on_screen.or(self.b.current().active).filter(|&t| !self.is_native_tab(t)) {
                    Some(t) => self.engine.send(Command::FocusPage(t.0)),
                    None => self.engine.send(Command::FocusUi),
                }
            }
        }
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

    fn commit_or_cancel_inline_quiet(
        &mut self,
        surface: Surface,
        keep_selection: bool,
        keep_on_duplicate: bool,
        space_changed_note: bool,
    ) {
        match surface {
            Surface::Renaming => self.commit_space_rename_quiet(),
            Surface::FolderEditor => self.commit_folder_editor_quiet(keep_selection, keep_on_duplicate, space_changed_note),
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
                    // 4. Bar/Find refuse NavHistory and ZoomPopover; inline editors refuse NavHistory.
                    if matches!(active, Surface::Bar | Surface::Find)
                        && matches!(next, Surface::NavHistory | Surface::ZoomPopover)
                    {
                        assert_eq!(r, Reaction::Refuse, "{active:?} must refuse {next:?}");
                        continue;
                    }
                    if (active.kind() == SurfaceKind::InlineEditor || active == Surface::LinkPreview)
                        && next == Surface::NavHistory
                    {
                        assert_eq!(r, Reaction::Refuse, "{active:?} must refuse NavHistory");
                        continue;
                    }
                    // 5. Intentional coexistence is strictly limited to sidebar_keys pause,
                    //    LinkPreview + ZoomPopover, and downloads_drawer.
                    if r == Reaction::Coexist {
                        let allowed = (active == Surface::SidebarKeys && next.pauses_sidebar_keys())
                            || (active == Surface::LinkPreview && next == Surface::ZoomPopover)
                            || (active == Surface::DownloadsDrawer && next != Surface::SidebarKeys)
                            || (next == Surface::DownloadsDrawer
                                && matches!(active.kind(), SurfaceKind::WindowModal | SurfaceKind::PageModal)
                                && active != Surface::TabMenu);
                        assert!(allowed, "unexpected Coexist for {active:?} -> {next:?} ({origin:?})");
                    }
                    // 6. In-place inline editors (`Renaming`, `FolderEditor`) commit-or-cancel before
                    //    opening another surface; `CreatingSpace` cancels quietly (`DismissQuiet`).
                    if matches!(active, Surface::Renaming | Surface::FolderEditor) {
                        assert_eq!(r, Reaction::CommitOrCancelInline, "inline {active:?} -> {next:?}");
                    } else if active == Surface::CreatingSpace {
                        assert_eq!(r, Reaction::DismissQuiet, "creating_space {active:?} -> {next:?}");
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
        // All 4 boundaries dismiss/commit inline editors, popovers, context menus, switcher, sidebar_keys, link_preview.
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
                assert!(boundary_dismisses(b, s), "{b:?} must dismiss/commit {s:?}");
            }
            assert!(!boundary_dismisses(b, Surface::Bar));
            assert!(!boundary_dismisses(b, Surface::DownloadsDrawer));
        }
        // TabSwitch and SpaceSwitch commit in-place inline editors (`Renaming`, `FolderEditor`)
        // and cancel `CreatingSpace`; private boundaries cancel all inline editors quietly.
        for b in [Boundary::TabSwitch, Boundary::SpaceSwitch] {
            assert_eq!(boundary_reaction(b, Surface::Renaming), Reaction::CommitOrCancelInline);
            assert_eq!(boundary_reaction(b, Surface::FolderEditor), Reaction::CommitOrCancelInline);
            assert_eq!(boundary_reaction(b, Surface::CreatingSpace), Reaction::DismissQuiet);
        }
        for b in [Boundary::OpenPrivate, Boundary::EndPrivate] {
            assert_eq!(boundary_reaction(b, Surface::Renaming), Reaction::DismissQuiet);
            assert_eq!(boundary_reaction(b, Surface::FolderEditor), Reaction::DismissQuiet);
            assert_eq!(boundary_reaction(b, Surface::CreatingSpace), Reaction::DismissQuiet);
        }
        // Confirm survives TabSwitch only. Find survives SpaceSwitch too, and never a private edge.
        assert!(!boundary_dismisses(Boundary::TabSwitch, Surface::Confirm));
        for b in [Boundary::SpaceSwitch, Boundary::OpenPrivate, Boundary::EndPrivate] {
            assert!(boundary_dismisses(b, Surface::Confirm));
        }
        for b in Boundary::ALL {
            let private = matches!(b, Boundary::OpenPrivate | Boundary::EndPrivate);
            assert_eq!(boundary_dismisses(b, Surface::Find), private, "{b:?}");
        }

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

    #[test]
    fn would_refuse_matches_decide_open_across_all_450_triples() {
        for &active in &Surface::ALL {
            for &next in &Surface::ALL {
                for origin in [OpenOrigin::WindowUi, OpenOrigin::ChromiumEvent] {
                    let plan = decide_open(active.bit(), next, origin);
                    assert_eq!(
                        would_refuse(active.bit(), next, origin),
                        matches!(plan, OpenPlan::Refused(_)),
                        "would_refuse mismatch for {active:?} -> {next:?} ({origin:?})"
                    );
                }
            }
        }
    }

    #[test]
    fn surface_phase_and_blocks_queued_moves_match_pending_and_visible_semantics() {
        let mut s = State::demo();
        assert_eq!(s.active_surfaces_mask(), 0);
        assert!(!s.has_page_covering_modal());
        assert!(!s.blocks_queued_moves());
        assert!(!s.has_peek_holding_surface());

        // Pending move is Confirm::Pending, NOT active (never triggers Confirm modal refusal).
        s.pending_move = Some(crate::jars::PendingMove {
            op: crate::jars::MoveOp::Menu(lointain_core::TabId(1), s.b.active_space),
            req: 99,
            dst: s.b.active_space,
            waiting: vec![],
            busy: vec![],
            since: Some(0.0),
        });
        assert_eq!(s.surface_phase(Surface::Confirm), SurfacePhase::Pending);
        assert!(!s.is_surface_active(Surface::Confirm));
        assert!(!s.has_page_covering_modal());
        assert!(!s.blocks_queued_moves());
        s.pending_move = None;

        // Visible confirm is active, covers page, and blocks queued moves.
        let sp = s.b.active_space;
        s.confirm = Some(crate::confirm::SpaceConfirm::Archive { space: sp, return_focus: None });
        assert_eq!(s.surface_phase(Surface::Confirm), SurfacePhase::Visible);
        assert!(s.is_surface_active(Surface::Confirm));
        assert!(s.has_page_covering_modal());
        assert!(s.blocks_queued_moves());
        assert!(s.would_refuse_open_with_origin(Surface::NavHistory, OpenOrigin::WindowUi));
        assert!(s.would_refuse_open_with_origin(Surface::ZoomPopover, OpenOrigin::WindowUi));
        assert!(s.would_refuse_open_with_origin(Surface::Bar, OpenOrigin::ChromiumEvent));
        assert!(!s.would_refuse_open_with_origin(Surface::Bar, OpenOrigin::WindowUi));
        s.confirm = None;

        // NavHistory pending_open is Pending and active (so prepare_open cancels it), but does not
        // hold peek open or block queued moves.
        let tab = s.b.current().active.expect("demo active tab");
        s.nav_history.pending_open = Some(crate::nav_history::PendingOpen {
            tab,
            dir: crate::nav_history::NavDirection::Back,
            anchor: [0.0; 4],
            strip: false,
            due_at: 1.0,
        });
        assert_eq!(s.surface_phase(Surface::NavHistory), SurfacePhase::Pending);
        assert!(s.is_surface_active(Surface::NavHistory));
        assert!(!s.has_peek_holding_surface());
        assert!(!s.blocks_queued_moves());
        s.nav_history.pending_open = None;

        // SiteInfo pending (awaiting permissions) is Pending, active, holds peek open, and blocks queued moves.
        s.site_info = Some(crate::site_info::SiteInfo {
            tab,
            origin: "https://example.com".into(),
            url: "https://example.com/".into(),
            host: "example.com".into(),
            private: false,
            secure: true,
            req: 1,
            step: crate::site_info::Step::Overview,
            open_perm: None,
            options: Default::default(),
            permissions: None,
            cookies: None,
            storage_bytes: None,
            clearing: false,
            cleared: false,
            error: None,
            space: Some("Personal".into()),
        });
        assert_eq!(s.surface_phase(Surface::SiteInfo), SurfacePhase::Pending);
        assert!(s.is_surface_active(Surface::SiteInfo));
        assert!(s.has_peek_holding_surface());
        assert!(s.blocks_queued_moves());
        assert!(!s.has_page_covering_modal());
        s.site_info = None;

        // ZoomPopover, SidebarKeys, Renaming, CreatingSpace, FolderEditor, DownloadsDrawer do NOT block queued moves.
        s.downloads_drawer.open = true;
        assert!(!s.blocks_queued_moves());
        assert!(!s.has_peek_holding_surface());
        s.downloads_drawer.open = false;

        s.creating_space = Some(rune::TextEdit::new("Draft"));
        assert!(!s.blocks_queued_moves());
        assert!(s.has_peek_holding_surface());
        s.creating_space = None;
    }

    #[test]
    fn move_busy_confirm_replaces_bar_while_late_chromium_events_are_refused() {
        let mut s = State::demo();
        let tab = s.b.current().active.expect("demo active tab");
        let dst = s.b.spaces[1].id;
        let mut tx = rune::Tx::default();

        // Open Bar, then trigger MoveBusy confirm (app-initiated WindowUi): Bar is quietly
        // dismissed and Confirm opens cleanly without dropping the cross-jar move.
        s.open_bar(BarMode::NewTab, &mut tx);
        assert!(s.is_surface_active(Surface::Bar));
        s.open_move_busy_popup(
            crate::jars::MoveOp::Menu(tab, dst),
            "Inbox".into(),
            "in a call".into(),
            "Work".into(),
            0,
            &mut tx,
        );
        assert!(!s.is_surface_active(Surface::Bar));
        assert!(s.is_surface_active(Surface::Confirm));

        // While Confirm is active, late Chromium events (PageContextMenu, LinkPreview, ZoomMenu,
        // Shortcut) MUST be refused cleanly without closing Confirm.
        let ctx = lointain_engine::PageContextMenu {
            req: 77,
            tab: tab.0,
            pos: [200.0, 200.0],
            page_x: 200,
            page_y: 200,
            private: false,
            page_url: "https://example.com".into(),
            link_url: "https://example.com/a".into(),
            selection_text: String::new(),
            media_type: 0,
            source_url: String::new(),
            is_editable: false,
            has_image: false,
            can_back: false,
            can_forward: false,
            is_loading: false,
            zoom_percent: 100,
            zoom_can_in: true,
            zoom_can_out: true,
            native_items: vec![],
        };
        assert!(!s.on_engine(lointain_engine::Event::PageContextMenu(ctx), &mut tx));
        assert!(s.page_menu.is_none());
        assert!(s.is_surface_active(Surface::Confirm));

        s.on_engine(
            lointain_engine::Event::LinkPreview { from: tab.0, url: "https://example.com/p".into(), private: false },
            &mut tx,
        );
        assert!(s.link_preview.is_none());
        assert!(s.is_surface_active(Surface::Confirm));

        assert!(!s.on_zoom_menu(tab.0, &mut tx));
        assert!(s.zoom_popover.is_none());
        assert!(s.is_surface_active(Surface::Confirm));

        s.on_engine(lointain_engine::Event::Shortcut("page.find".into()), &mut tx);
        assert!(!s.bar.open);
        assert!(s.is_surface_active(Surface::Confirm));
        assert_eq!(s.surface_origin, OpenOrigin::WindowUi);
    }

    #[test]
    fn creating_space_cancels_quietly_while_renaming_and_folder_editor_commit_in_place() {
        let mut s = State::demo();
        let mut tx = rune::Tx::default();
        let sp = s.b.active_space;
        let spaces_before = s.b.spaces.len();

        // Non-empty CreatingSpace draft cancels quietly with zero phantom Spaces.
        s.start_new_space(&mut tx);
        s.creating_space = Some(rune::TextEdit::new("Draft"));
        assert!(s.prepare_open(Surface::SiteInfo, &mut tx));
        assert!(s.creating_space.is_none());
        assert_eq!(s.b.spaces.len(), spaces_before);
        assert_eq!(s.b.active_space, sp);

        // Non-empty Renaming commits in place without switching Space.
        s.start_space_rename(sp, &mut tx);
        s.renaming.as_mut().unwrap().1 = rune::TextEdit::new("Renamed");
        assert!(s.prepare_open(Surface::SiteInfo, &mut tx));
        assert!(s.renaming.is_none());
        assert_eq!(s.b.space(sp).unwrap().name, "Renamed");
        assert_eq!(s.b.active_space, sp);

        // Non-empty FolderEditor commits in place without switching Space.
        s.start_folder_editor(None, lointain_core::Section::Regular, vec![], &mut tx);
        s.folder_editor.as_mut().unwrap().input = rune::TextEdit::new("Reading");
        assert!(s.prepare_open(Surface::SiteInfo, &mut tx));
        assert!(s.folder_editor.is_none());
        assert!(s.b.space(sp).unwrap().folders.iter().any(|f| f.name == "Reading"));
        assert_eq!(s.b.active_space, sp);
    }
}
