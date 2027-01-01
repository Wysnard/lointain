//! Single app-level coordinator for opening, replacing, refusing, escaping, focusing, and quietly
//! dismissing interactive surfaces in `crates/app`.
//!
//! Every surface keeps its own typed state struct on [`State`]; this module owns the interaction
//! rules between them in pure, Rune-free policy tables:
//! - Open collision & boundary rules ([`policy`], [`decide_open`], [`boundary_reaction`])
//! - Escape precedence & IME preedit protection ([`EscapeLayer::ORDER`], [`decide_escape`])
//! - Explicit-close focus restoration vs quiet teardown ([`decide_focus_restore`])
//! - Window blur & interaction teardown rules ([`teardown_mask`])
//!
//! App-level execution routes preparation ([`State::prepare_open`]), Escape/key dispatch
//! ([`State::handle_escape`], [`State::handle_surface_key`]), window focus blur
//! ([`State::on_main_window_focus`]), explicit-close focus restoration
//! ([`State::restore_focus_after_close`]), and boundary/teardown dismissal
//! ([`State::dismiss_for_boundary`], [`State::dismiss_for_teardown`],
//! [`State::dismiss_surfaces_for_tab`], [`State::dismiss_surfaces_for_folder`]) through these
//! tables while preserving every surface-specific Chromium / Host cleanup hook verbatim.

use lointain_core::{FolderId, TabId};
use lointain_engine::Command;
use rune::{KeyEvent, Tx};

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

// ---- Escape precedence, focus restoration & teardown tables -------------------------------------

/// Every ordered Escape-handling layer in Lointain's main/peek window key dispatch, from highest
/// priority (topmost modal) to lowest priority (private start info card).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum EscapeLayer {
    Confirm = 0,
    Switcher = 1,
    Bar = 2,
    LinkPreview = 3,
    TabMenu = 4,
    PageMenu = 5,
    AgentPill = 6,
    Renaming = 7,
    CreatingSpace = 8,
    FolderEditor = 9,
    ShortcutRecording = 10,
    SidebarKeys = 11,
    SiteInfo = 12,
    ZoomPopover = 13,
    NavHistory = 14,
    DownloadsDrawer = 15,
    CopyHint = 16,
    HoverPreview = 17,
    Drag = 18,
    TabSelection = 19,
    Peek = 20,
    Settings = 21,
    History = 22,
    Toast = 23,
    PrivateInfo = 24,
}

impl EscapeLayer {
    /// Complete Escape & surface key-routing precedence order from highest priority (`Confirm`)
    /// to lowest (`PrivateInfo`).
    ///
    /// Note:
    /// - `welcome::on_key` sits between `FolderEditor` and `ShortcutRecording` for non-Escape keys
    ///   and intentionally passes Escape through.
    /// - `SidebarKeys` sits immediately after `ShortcutRecording` (before `SiteInfo`, `CopyHint`,
    ///   and `HoverPreview`) matching `crates/app/src/lib.rs`'s original order; while paused under
    ///   `SiteInfo`/`ZoomPopover`/`NavHistory`/`Drag` or overtaken by `DownloadsDrawer`,
    ///   `sidebar_keys::listening` is false so those layers unwind first.
    pub const ORDER: [EscapeLayer; 25] = [
        EscapeLayer::Confirm,
        EscapeLayer::Switcher,
        EscapeLayer::Bar,
        EscapeLayer::LinkPreview,
        EscapeLayer::TabMenu,
        EscapeLayer::PageMenu,
        EscapeLayer::AgentPill,
        EscapeLayer::Renaming,
        EscapeLayer::CreatingSpace,
        EscapeLayer::FolderEditor,
        EscapeLayer::ShortcutRecording,
        EscapeLayer::SidebarKeys,
        EscapeLayer::SiteInfo,
        EscapeLayer::ZoomPopover,
        EscapeLayer::NavHistory,
        EscapeLayer::DownloadsDrawer,
        EscapeLayer::CopyHint,
        EscapeLayer::HoverPreview,
        EscapeLayer::Drag,
        EscapeLayer::TabSelection,
        EscapeLayer::Peek,
        EscapeLayer::Settings,
        EscapeLayer::History,
        EscapeLayer::Toast,
        EscapeLayer::PrivateInfo,
    ];

    /// Compact bitmask bit for pure Escape precedence evaluation.
    pub const fn bit(self) -> u32 {
        1u32 << (self as u8)
    }

    /// True when this Escape layer can hold an active IME composition preedit that must block
    /// Escape (returning `false` without dismissing the layer or falling through below it).
    pub const fn supports_ime_preedit(self) -> bool {
        matches!(
            self,
            EscapeLayer::Bar
                | EscapeLayer::AgentPill
                | EscapeLayer::Renaming
                | EscapeLayer::CreatingSpace
                | EscapeLayer::FolderEditor
                | EscapeLayer::DownloadsDrawer
        )
    }
}

/// Pure decision produced by [`decide_escape`] for a snapshot of active Escape layers and active
/// IME composition preedits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscapeDecision {
    /// No active layer handles Escape.
    None,
    /// The highest-priority active layer is composing IME preedit; Escape must return `false`
    /// without dismissing this layer or falling through to lower layers.
    BlockedByIme(EscapeLayer),
    /// Dispatch Escape to this highest-priority active layer.
    Handle(EscapeLayer),
}

/// Outcome of running [`State::handle_escape`] across [`EscapeLayer::ORDER`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscapeResult {
    /// A layer consumed Escape.
    Consumed,
    /// An active IME-composing editor intercepted Escape; caller must return `false` without
    /// falling through to global shortcuts.
    BlockedByIme,
    /// No layer consumed Escape; caller may check modified keybindings (`chord_of`).
    Unhandled,
}

/// Pure, Rune-free Escape precedence evaluator.
///
/// Walks [`EscapeLayer::ORDER`] from highest priority to lowest:
/// - `AgentPill` is gated off while `TabMenu` or `PageMenu` is active (those layers also sit above
///   `AgentPill`, and the explicit gate guarantees the invariant even under custom masks).
/// - The first active layer whose bit is set in `ime_mask` returns [`EscapeDecision::BlockedByIme`]
///   so IME composition can never be dismissed prematurely and never leaks Escape to lower layers.
/// - Otherwise returns [`EscapeDecision::Handle`] for the first active layer.
pub const fn decide_escape(active_mask: u32, ime_mask: u32) -> EscapeDecision {
    let mut i = 0;
    while i < EscapeLayer::ORDER.len() {
        let layer = EscapeLayer::ORDER[i];
        let bit = layer.bit();
        let active = (active_mask & bit) != 0;
        if matches!(layer, EscapeLayer::AgentPill)
            && ((active_mask & (EscapeLayer::TabMenu.bit() | EscapeLayer::PageMenu.bit())) != 0)
        {
            i += 1;
            continue;
        }
        if active {
            if (ime_mask & bit) != 0 {
                return EscapeDecision::BlockedByIme(layer);
            }
            return EscapeDecision::Handle(layer);
        }
        i += 1;
    }
    EscapeDecision::None
}

// ---- Focus restoration policy -------------------------------------------------------------------

/// Where keyboard focus should go when a surface closes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FocusTarget {
    /// Quiet teardown or replacement: leave keyboard focus untouched.
    None,
    /// Restore focus to a specific Rune UI element (`key`, `ring`).
    /// When `cross_window` is true (e.g. closing a `bar_window` modal back to the main window),
    /// records `State::restore_focus` for the main window's `poll` and emits `Command::FocusUi`
    /// in live multi-window runs.
    UiElement {
        key: String,
        ring: bool,
        cross_window: bool,
    },
    /// Focus a UI element via `tx.focus_when_shown` and send `Command::FocusUi`.
    UiWhenShown {
        key: String,
        ring: bool,
    },
    /// Restore focus to `preferred_tab` (if still open & non-native in the active Space), else
    /// the active web tab's page, else `Command::FocusUi` when `focus_ui_if_empty` (or native tab).
    PageOrUi {
        preferred_tab: Option<TabId>,
        focus_ui_if_empty: bool,
    },
}

/// Pure inputs to [`decide_focus_restore`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusRestoreRequest {
    pub surface: Surface,
    pub quiet: bool,
    pub explicit_ui: Option<(String, bool)>,
    pub when_shown_ui: Option<(String, bool)>,
    pub preferred_tab: Option<TabId>,
    pub kept_folder_editor: bool,
    pub only_live_page_focus: bool,
    pub focus_ui_if_empty: bool,
    pub bar_inline: bool,
}

/// Fluent builder for [`State::restore_focus_on_close`], replacing multi-boolean call sites with
/// self-documenting focus-restoration rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusClose {
    surface: Surface,
    quiet: bool,
    explicit_ui: Option<(String, bool)>,
    when_shown_ui: Option<(String, bool)>,
    preferred_tab: Option<TabId>,
    only_live_page_focus: bool,
    focus_ui_if_empty: bool,
    allow_kept_folder_restore: bool,
}

impl FocusClose {
    /// Starts an explicit close focus-restoration request for `surface`.
    /// Defaults: `quiet = false`, `only_live_page_focus = false`, `focus_ui_if_empty = true`,
    /// `allow_kept_folder_restore = true`.
    pub fn new(surface: Surface) -> Self {
        Self {
            surface,
            quiet: false,
            explicit_ui: None,
            when_shown_ui: None,
            preferred_tab: None,
            only_live_page_focus: false,
            focus_ui_if_empty: true,
            allow_kept_folder_restore: true,
        }
    }

    pub fn quiet(mut self, quiet: bool) -> Self {
        self.quiet = quiet;
        self
    }

    pub fn explicit_ui(mut self, key: impl Into<String>, ring: bool) -> Self {
        self.explicit_ui = Some((key.into(), ring));
        self
    }

    pub fn explicit_ui_opt(mut self, target: Option<(String, bool)>) -> Self {
        self.explicit_ui = target;
        self
    }

    pub fn when_shown_if(mut self, cond: bool, key: impl Into<String>, ring: bool) -> Self {
        if cond {
            self.when_shown_ui = Some((key.into(), ring));
        }
        self
    }

    pub fn preferred_tab(mut self, tab: TabId) -> Self {
        self.preferred_tab = Some(tab);
        self
    }

    pub fn preferred_tab_opt(mut self, tab: Option<TabId>) -> Self {
        self.preferred_tab = tab;
        self
    }

    /// Only emits `Command::FocusPage`/`Command::FocusUi` in live multi-window runs (`!bar_inline`).
    pub fn only_live_page_focus(mut self) -> Self {
        self.only_live_page_focus = true;
        self
    }

    /// Focuses as `keys_to_page` does: makes the active tab's page if it has none, and leaves
    /// engine focus untouched when the Space has no active tab.
    pub fn keep_empty_focus(mut self) -> Self {
        self.focus_ui_if_empty = false;
        self
    }

    /// Controls whether a kept duplicate `FolderEditor` in the active Space should regain focus.
    pub fn allow_kept_folder(mut self, allow: bool) -> Self {
        self.allow_kept_folder_restore = allow;
        self
    }
}

/// Pure, Rune-free focus restoration rule for every closing surface:
/// 1. Quiet teardown (`quiet == true`) ALWAYS returns [`FocusTarget::None`].
/// 2. An explicit UI return key (e.g. `Confirm::return_focus`, `TabMenu::return_key`,
///    `"site-info-button"`, `"zoom-badge"`, `"nav-back"`, `"space-name"`, `"new-space-button"`,
///    `SidebarKeys` `Back::Ui`) returns [`FocusTarget::UiElement`].
/// 3. A deferred UI target (`when_shown_ui`, e.g. `"show-all-spaces"`) returns
///    [`FocusTarget::UiWhenShown`].
/// 4. If a kept duplicate `FolderEditor` is still open in the active Space beneath a closing
///    modal (`WindowModal` or `PageModal`), focus returns to `"folder-editor-input"` instead of
///    abandoning the duplicate draft behind the web page.
/// 5. Surfaces that only push `Command::FocusPage` in live multi-window runs (`only_live_page_focus`
///    such as `Switcher`, `TabMenu` without restore, `PageMenu`) return [`FocusTarget::None`] when
///    `bar_inline` is true.
/// 6. Otherwise modals and `SidebarKeys` return [`FocusTarget::PageOrUi`]; sidebar popovers,
///    inline editors, and drawers with no explicit UI key return [`FocusTarget::None`].
pub fn decide_focus_restore(req: FocusRestoreRequest) -> FocusTarget {
    if req.quiet {
        return FocusTarget::None;
    }
    let cross_window = matches!(req.surface.kind(), SurfaceKind::WindowModal | SurfaceKind::PageModal);
    if let Some((key, ring)) = req.explicit_ui {
        return FocusTarget::UiElement { key, ring, cross_window };
    }
    if let Some((key, ring)) = req.when_shown_ui {
        return FocusTarget::UiWhenShown { key, ring };
    }
    if req.kept_folder_editor && cross_window {
        return FocusTarget::UiElement {
            key: "folder-editor-input".into(),
            ring: false,
            cross_window: true,
        };
    }
    if req.only_live_page_focus && req.bar_inline {
        return FocusTarget::None;
    }
    match req.surface.kind() {
        SurfaceKind::WindowModal | SurfaceKind::PageModal | SurfaceKind::SidebarMode => FocusTarget::PageOrUi {
            preferred_tab: req.preferred_tab,
            focus_ui_if_empty: req.focus_ui_if_empty,
        },
        SurfaceKind::SidebarPopover | SurfaceKind::InlineEditor | SurfaceKind::SidebarDrawer => FocusTarget::None,
    }
}

// ---- Quiet teardown policy ----------------------------------------------------------------------

/// Non-boundary interaction triggers that quietly tear down specific sets of transient surfaces
/// without stealing keyboard focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Teardown {
    /// Main browser window lost focus (`crate::on_focus(false)`).
    WindowBlur,
    /// Peeking floating sidebar dismissed (`sidebar_peek::dismiss`).
    PeekDismiss,
    /// Footer Space-dot drag reorder crossed its drag threshold (`spaces_footer`).
    SpaceReorderStart,
    /// Sidebar tab or folder drag started (`drag::source`, `drag::folder_source`).
    DragStart,
    /// Docked sidebar toggled hidden (`Action::ToggleSidebar`).
    SidebarHide,
    /// Background click on main chrome or peeking sidebar card (`view/mod.rs`, `sidebar_peek::card_view`).
    SidebarBackgroundClick,
    /// Active tab navigated, reloaded, opened, split, or focused in split (`tabs.rs`, `actions.rs`, `folders.rs`, `split.rs`).
    TabNavigate,
    /// Jumping to an entry in the Back/Forward history popover (`nav_history::select_entry`).
    NavHistoryJump,
    /// Opening a native Lointain page (`Settings`, `Welcome`, `History`).
    OpenNativePage,
    /// `⌘`-click or `⇧`-click multi-tab selection in the sidebar (`tab_selection.rs`).
    SelectionClick,
    /// Chromium page took key focus via click (`Event::PageFocused` in `state/events.rs`).
    PageFocused,
    /// Chromium opened a new foreground tab in the active Space (`Event::OpenTab` in `state/events.rs`).
    ForegroundTabOpened,
}

/// Pure, Rune-free table mapping each [`Teardown`] trigger to the exact bitmask of coordinated
/// [`Surface`]s it quietly dismisses.
pub const fn teardown_mask(trigger: Teardown) -> u16 {
    match trigger {
        Teardown::WindowBlur => Surface::NavHistory.bit(),
        Teardown::PeekDismiss => {
            Surface::TabMenu.bit()
                | Surface::SiteInfo.bit()
                | Surface::ZoomPopover.bit()
                | Surface::NavHistory.bit()
                | Surface::Renaming.bit()
                | Surface::CreatingSpace.bit()
                | Surface::FolderEditor.bit()
        }
        Teardown::SpaceReorderStart => {
            Surface::TabMenu.bit()
                | Surface::SiteInfo.bit()
                | Surface::ZoomPopover.bit()
                | Surface::NavHistory.bit()
        }
        Teardown::DragStart => {
            Surface::TabMenu.bit() | Surface::Renaming.bit() | Surface::CreatingSpace.bit()
        }
        Teardown::SidebarHide => {
            Surface::SiteInfo.bit()
                | Surface::NavHistory.bit()
                | Surface::Renaming.bit()
                | Surface::CreatingSpace.bit()
        }
        Teardown::SidebarBackgroundClick => {
            Surface::SiteInfo.bit() | Surface::ZoomPopover.bit() | Surface::NavHistory.bit()
        }
        Teardown::TabNavigate => Surface::SiteInfo.bit() | Surface::NavHistory.bit(),
        Teardown::NavHistoryJump => {
            Surface::NavHistory.bit() | Surface::SiteInfo.bit() | Surface::ZoomPopover.bit()
        }
        Teardown::OpenNativePage => {
            Surface::SiteInfo.bit() | Surface::TabMenu.bit() | Surface::Find.bit()
        }
        Teardown::SelectionClick => Surface::TabMenu.bit(),
        Teardown::PageFocused | Teardown::ForegroundTabOpened => {
            Surface::SiteInfo.bit() | Surface::ZoomPopover.bit()
        }
    }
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

    // ---- Escape, key routing, focus restoration & teardown execution ----------------------------

    /// Bitmask of currently active Escape layers corresponding to [`EscapeLayer::ORDER`].
    pub fn escape_layers_mask(&self) -> u32 {
        let mut mask = 0u32;
        if self.confirm.is_some() {
            mask |= EscapeLayer::Confirm.bit();
        }
        if self.switcher.is_active() {
            mask |= EscapeLayer::Switcher.bit();
        }
        if self.bar.open {
            mask |= EscapeLayer::Bar.bit();
        }
        if self.link_preview.is_some() {
            mask |= EscapeLayer::LinkPreview.bit();
        }
        if self.tab_menu.is_some() {
            mask |= EscapeLayer::TabMenu.bit();
        }
        if self.page_menu.is_some() {
            mask |= EscapeLayer::PageMenu.bit();
        }
        if self.tab_menu.is_none() && self.page_menu.is_none() && crate::agent_pill::has_keys(self) && !self.bar.open {
            mask |= EscapeLayer::AgentPill.bit();
        }
        if self.renaming.is_some() {
            mask |= EscapeLayer::Renaming.bit();
        }
        if self.creating_space.is_some() {
            mask |= EscapeLayer::CreatingSpace.bit();
        }
        if self.folder_editor.is_some() {
            mask |= EscapeLayer::FolderEditor.bit();
        }
        if self.settings.recording_key.is_some() || self.ext_manager.recording_shortcut.is_some() {
            mask |= EscapeLayer::ShortcutRecording.bit();
        }
        if self.site_info.is_some() {
            mask |= EscapeLayer::SiteInfo.bit();
        }
        if self.zoom_popover.is_some() {
            mask |= EscapeLayer::ZoomPopover.bit();
        }
        if self.nav_history.is_open() {
            mask |= EscapeLayer::NavHistory.bit();
        }
        if self.downloads_drawer.open {
            mask |= EscapeLayer::DownloadsDrawer.bit();
        }
        if self.copy_hint.is_visible() {
            mask |= EscapeLayer::CopyHint.bit();
        }
        if self.hover_preview.is_visible() {
            mask |= EscapeLayer::HoverPreview.bit();
        }
        if self.drag.is_some() || self.spaces_footer.reorder.is_some() {
            mask |= EscapeLayer::Drag.bit();
        }
        if crate::sidebar_keys::listening(self) {
            mask |= EscapeLayer::SidebarKeys.bit();
        }
        if !self.tab_selection.is_empty() {
            mask |= EscapeLayer::TabSelection.bit();
        }
        if self.peek.is_visible() {
            mask |= EscapeLayer::Peek.bit();
        }
        if self.settings_active() {
            mask |= EscapeLayer::Settings.bit();
        }
        if self.history_active() {
            mask |= EscapeLayer::History.bit();
        }
        if self.visible_toast().is_some() {
            mask |= EscapeLayer::Toast.bit();
        }
        if self.private_info_open && self.b.in_private() && self.b.current().active.is_none() {
            mask |= EscapeLayer::PrivateInfo.bit();
        }
        mask
    }

    /// Bitmask of Escape layers currently holding an active IME composition preedit.
    /// Covers every layer for which [`EscapeLayer::supports_ime_preedit`] is true.
    pub fn escape_ime_mask(&self) -> u32 {
        let mut mask = 0u32;
        if self.bar.open && self.bar.query.preedit().is_some() {
            mask |= EscapeLayer::Bar.bit();
        }
        if self.tab_menu.is_none()
            && self.page_menu.is_none()
            && !self.bar.open
            && crate::agent_pill::has_keys(self)
            && crate::agent_pill::has_preedit(self)
        {
            mask |= EscapeLayer::AgentPill.bit();
        }
        if self.renaming.as_ref().is_some_and(|(_, ed)| ed.preedit().is_some()) {
            mask |= EscapeLayer::Renaming.bit();
        }
        if self.creating_space.as_ref().is_some_and(|ed| ed.preedit().is_some()) {
            mask |= EscapeLayer::CreatingSpace.bit();
        }
        if self.folder_editor.as_ref().is_some_and(|ed| ed.input.preedit().is_some()) {
            mask |= EscapeLayer::FolderEditor.bit();
        }
        if self.downloads_drawer.open && self.downloads_drawer.query.preedit().is_some() {
            mask |= EscapeLayer::DownloadsDrawer.bit();
        }
        mask
    }

    /// Shared Escape handler for the Command Bar and Find pill (used by both `bar::field_key` /
    /// `find::field_key` and window-level [`State::handle_escape`]).
    ///
    /// Returns `false` when active IME composition preedit is present so Escape cancels preedit
    /// instead of closing the bar.
    pub fn escape_bar(&mut self, tx: &mut Tx) -> bool {
        if !self.bar.open || self.bar.query.preedit().is_some() {
            return false;
        }
        if self.bar.mode == BarMode::Find {
            crate::find::close(self, tx);
            return true;
        }
        if self.bar.from_space_header
            && matches!(
                self.bar.scope,
                Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::Spaces))
            )
        {
            self.close_space_picker(tx);
            return true;
        }
        if self.bar.scope.is_some() && self.pop_bar_scope() {
            let prefix = if self.bar.scope.is_some() { "followup" } else { "result" };
            tx.scroll_into_view(format!("{prefix}-{}", self.bar.sel));
            tx.instant();
            return true;
        }
        self.close_bar(tx);
        true
    }

    /// Dispatches `Key::Escape` through [`EscapeLayer::ORDER`] and [`decide_escape`], preserving
    /// every nested sub-step, `agent_pill` gating, pending `copy_hint` fall-through, IME preedit
    /// protection (including `folder_editor`), and cancellation vs quiet teardown semantics.
    pub fn handle_escape(&mut self, ev: &KeyEvent, tx: &mut Tx) -> EscapeResult {
        let mut remaining = self.escape_layers_mask();
        let ime = self.escape_ime_mask();
        // Pending `copy_hint` clears quietly on Escape without consuming the key; only a visible
        // `copy_hint` (which appears in `remaining`) consumes Escape.
        let mut cleared_pending_copy_hint = false;

        loop {
            match decide_escape(remaining, ime) {
                EscapeDecision::BlockedByIme(_) => return EscapeResult::BlockedByIme,
                EscapeDecision::None => {
                    if !cleared_pending_copy_hint && self.copy_hint.is_active() {
                        let _ = self.copy_hint.dismiss_escape();
                    }
                    return EscapeResult::Unhandled;
                }
                EscapeDecision::Handle(layer) => {
                    remaining &= !layer.bit();
                    // Before falling below `CopyHint`, clear any pending-not-visible `copy_hint`
                    // just as the linear chain did, without consuming Escape.
                    if (layer as u8) > (EscapeLayer::CopyHint as u8) && !cleared_pending_copy_hint {
                        cleared_pending_copy_hint = true;
                        if self.copy_hint.is_active() && !self.copy_hint.is_visible() {
                            let _ = self.copy_hint.dismiss_escape();
                        }
                    }
                    if self.dispatch_escape_layer(layer, ev, tx) {
                        return EscapeResult::Consumed;
                    }
                }
            }
        }
    }

    fn dispatch_escape_layer(&mut self, layer: EscapeLayer, ev: &KeyEvent, tx: &mut Tx) -> bool {
        match layer {
            EscapeLayer::Confirm => crate::confirm::on_key(self, ev, tx),
            EscapeLayer::Switcher => crate::switcher::on_key(self, ev, tx),
            EscapeLayer::Bar => self.escape_bar(tx),
            EscapeLayer::LinkPreview => self.dismiss_link_preview(tx),
            EscapeLayer::TabMenu => crate::tab_menu::on_key(self, ev, tx),
            EscapeLayer::PageMenu => crate::page_menu::on_key(self, ev, tx),
            EscapeLayer::AgentPill => crate::agent_pill::key_beside(self, ev, tx),
            EscapeLayer::Renaming => {
                self.cancel_space_rename(tx);
                true
            }
            EscapeLayer::CreatingSpace => {
                self.cancel_new_space(tx);
                true
            }
            EscapeLayer::FolderEditor => {
                self.cancel_folder_editor();
                tx.animated();
                true
            }
            EscapeLayer::ShortcutRecording => crate::settings::on_key(self, ev, tx),
            EscapeLayer::SiteInfo => crate::site_info::on_key(self, ev, tx),
            EscapeLayer::ZoomPopover => crate::zoom::on_key(self, ev, tx),
            EscapeLayer::NavHistory => crate::nav_history::on_key(self, ev, tx),
            EscapeLayer::DownloadsDrawer => {
                self.close_downloads_drawer(tx);
                true
            }
            EscapeLayer::CopyHint => {
                if self.copy_hint.dismiss_escape() {
                    tx.animated();
                    true
                } else {
                    false
                }
            }
            EscapeLayer::HoverPreview => {
                self.hover_preview.dismiss_escape(self.hovered);
                tx.animated();
                true
            }
            EscapeLayer::Drag => {
                self.cancel_drag();
                tx.animated();
                true
            }
            EscapeLayer::SidebarKeys => crate::sidebar_keys::on_key(self, ev, tx),
            EscapeLayer::TabSelection => {
                self.clear_tab_selection();
                tx.animated();
                true
            }
            EscapeLayer::Peek => crate::sidebar_peek::dismiss(self, tx),
            EscapeLayer::Settings => crate::settings::on_key(self, ev, tx),
            EscapeLayer::History => crate::history::on_key(self, ev, tx),
            EscapeLayer::Toast => {
                self.dismiss_toast();
                tx.animated();
                true
            }
            EscapeLayer::PrivateInfo => {
                self.private_info_open = false;
                tx.animated();
                true
            }
        }
    }

    /// Routes non-Escape keys by walking the exact same single [`EscapeLayer::ORDER`] table as
    /// [`State::handle_escape`] (with `welcome::on_key` checked between `FolderEditor` and
    /// `ShortcutRecording`, since Welcome intentionally passes Escape through).
    ///
    /// Returns `Some(true)` if consumed, `Some(false)` if an active inline editor owns non-Escape
    /// typing and must block global shortcuts, or `None` to continue to window/keymap shortcuts.
    pub fn handle_surface_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> Option<bool> {
        for layer in EscapeLayer::ORDER {
            match layer {
                EscapeLayer::Confirm => {
                    if self.confirm.is_some() && crate::confirm::on_key(self, ev, tx) {
                        return Some(true);
                    }
                }
                EscapeLayer::Switcher => {
                    if self.switcher.is_active() && crate::switcher::on_key(self, ev, tx) {
                        return Some(true);
                    }
                }
                EscapeLayer::TabMenu => {
                    if self.tab_menu.is_some() && crate::tab_menu::on_key(self, ev, tx) {
                        return Some(true);
                    }
                }
                EscapeLayer::PageMenu => {
                    if self.page_menu.is_some() && crate::page_menu::on_key(self, ev, tx) {
                        return Some(true);
                    }
                }
                EscapeLayer::AgentPill => {
                    if self.tab_menu.is_none()
                        && self.page_menu.is_none()
                        && crate::agent_pill::key_beside(self, ev, tx)
                    {
                        return Some(true);
                    }
                }
                EscapeLayer::Renaming => {
                    if self.renaming.is_some() {
                        return Some(false);
                    }
                }
                EscapeLayer::CreatingSpace => {
                    if self.creating_space.is_some() {
                        return Some(false);
                    }
                }
                EscapeLayer::FolderEditor => {
                    if self.folder_editor.is_some() {
                        return Some(false);
                    }
                    // Welcome sits right after inline editors for non-Escape keys and passes
                    // Escape through (so it is not an `EscapeLayer`).
                    if crate::welcome::on_key(self, ev, tx) {
                        return Some(true);
                    }
                }
                EscapeLayer::ShortcutRecording => {
                    if (self.settings.recording_key.is_some() || self.ext_manager.recording_shortcut.is_some())
                        && crate::settings::on_key(self, ev, tx)
                    {
                        return Some(true);
                    }
                }
                EscapeLayer::SidebarKeys => {
                    if crate::sidebar_keys::on_key(self, ev, tx) {
                        return Some(true);
                    }
                }
                EscapeLayer::SiteInfo => {
                    if crate::site_info::on_key(self, ev, tx) {
                        return Some(true);
                    }
                }
                EscapeLayer::ZoomPopover => {
                    if crate::zoom::on_key(self, ev, tx) {
                        return Some(true);
                    }
                }
                EscapeLayer::NavHistory => {
                    if crate::nav_history::on_key(self, ev, tx) {
                        return Some(true);
                    }
                }
                EscapeLayer::Settings => {
                    if crate::settings::on_key(self, ev, tx) {
                        return Some(true);
                    }
                }
                EscapeLayer::History => {
                    if crate::history::on_key(self, ev, tx) {
                        return Some(true);
                    }
                }
                EscapeLayer::Bar
                | EscapeLayer::LinkPreview
                | EscapeLayer::DownloadsDrawer
                | EscapeLayer::CopyHint
                | EscapeLayer::HoverPreview
                | EscapeLayer::Drag
                | EscapeLayer::TabSelection
                | EscapeLayer::Peek
                | EscapeLayer::Toast
                | EscapeLayer::PrivateInfo => {}
            }
        }
        None
    }

    // ---- Focus restoration & teardown execution -------------------------------------------------

    /// True when a kept duplicate `FolderEditor` belongs to the active Space AND its sidebar field
    /// is actually on screen (sidebar docked or peeking, not covered by Welcome), so closing an
    /// overlying modal can safely restore focus to `"folder-editor-input"` instead of dead focus.
    pub fn has_kept_folder_editor_in_active_space(&self) -> bool {
        !self.welcome.open
            && (self.sidebar || self.peek.is_visible())
            && self
                .folder_editor
                .as_ref()
                .is_some_and(|ed| ed.space == self.b.active_space)
    }

    /// Evaluates [`decide_focus_restore`] from a [`FocusClose`] builder and executes the resulting
    /// [`FocusTarget`] through [`State::restore_focus_after_close`].
    pub fn restore_focus_on_close(&mut self, close: FocusClose, tx: &mut Tx) {
        let target = decide_focus_restore(FocusRestoreRequest {
            surface: close.surface,
            quiet: close.quiet,
            explicit_ui: close.explicit_ui,
            when_shown_ui: close.when_shown_ui,
            preferred_tab: close.preferred_tab,
            kept_folder_editor: close.allow_kept_folder_restore && self.has_kept_folder_editor_in_active_space(),
            only_live_page_focus: close.only_live_page_focus,
            focus_ui_if_empty: close.focus_ui_if_empty,
            bar_inline: self.bar_inline,
        });
        self.restore_focus_after_close(target, tx);
    }

    /// Executes a [`FocusTarget`] decided by [`decide_focus_restore`].
    pub fn restore_focus_after_close(&mut self, target: FocusTarget, tx: &mut Tx) {
        match target {
            FocusTarget::None => {}
            FocusTarget::UiElement { key, ring, cross_window } => {
                if key == "folder-editor-input"
                    && let Some(ed) = &mut self.folder_editor
                {
                    ed.input.focused = true;
                }
                if cross_window {
                    self.restore_focus = Some((key.clone(), ring));
                    if self.bar_inline {
                        tx.focus(key, ring);
                    } else {
                        self.engine.send(Command::FocusUi);
                    }
                } else {
                    tx.focus(key, ring);
                }
            }
            FocusTarget::UiWhenShown { key, ring } => {
                self.engine.send(Command::FocusUi);
                tx.focus_when_shown(key, ring);
            }
            // Keeping an empty Space's focus is the old `keys_to_page`, which also makes the page.
            FocusTarget::PageOrUi { preferred_tab: None, focus_ui_if_empty: false } => {
                self.keys_to_page(self.b.current().active.is_some());
            }
            FocusTarget::PageOrUi { preferred_tab, focus_ui_if_empty } => {
                self.focus_active_page_or_ui(preferred_tab, focus_ui_if_empty);
            }
        }
    }

    /// Focuses `preferred_tab` (when still open & in the active Space), else the active web tab's
    /// page, else `Command::FocusUi` (when the active tab is native or `focus_ui_if_empty` is set).
    pub(crate) fn focus_active_page_or_ui(&mut self, preferred_tab: Option<TabId>, focus_ui_if_empty: bool) {
        let target = preferred_tab
            .filter(|id| {
                self.b.tab(*id).is_some_and(|t| t.open && t.space == self.b.active_space)
                    && self.b.current().contains(*id)
            })
            .or(self.b.current().active);
        match target {
            Some(id) if self.is_native_tab(id) => self.engine.send(Command::FocusUi),
            Some(id) => self.engine.send(Command::FocusPage(id.0)),
            None if focus_ui_if_empty => self.engine.send(Command::FocusUi),
            None => {}
        }
    }

    /// Quietly tears down the transient surfaces declared for `trigger` in [`teardown_mask`],
    /// without stealing keyboard focus. Returns `true` if any surface or supporting overlay closed.
    pub fn dismiss_for_teardown(&mut self, trigger: Teardown) -> bool {
        self.dismiss_for_teardown_inner(trigger, None)
    }

    /// Same as [`State::dismiss_for_teardown`], forwarding `tx` for hooks that animate or notify
    /// `agent_pill::uncovered` / `close_zoom_popover_with_tx` when `tx` is available.
    pub fn dismiss_for_teardown_tx(&mut self, trigger: Teardown, tx: &mut Tx) -> bool {
        self.dismiss_for_teardown_inner(trigger, Some(tx))
    }

    fn dismiss_for_teardown_inner(&mut self, trigger: Teardown, mut tx: Option<&mut Tx>) -> bool {
        let mask = teardown_mask(trigger);
        let mut closed = false;
        for s in Surface::ALL {
            if (mask & s.bit()) == 0 {
                continue;
            }
            if !self.is_surface_active(s) {
                continue;
            }
            closed = true;
            if trigger == Teardown::SidebarBackgroundClick
                && s == Surface::ZoomPopover
                && let Some(tx) = tx.as_deref_mut()
            {
                self.close_zoom_popover_with_tx(tx);
            } else {
                self.dismiss_surface_quiet(s, tx.as_deref_mut());
            }
        }

        match trigger {
            Teardown::WindowBlur => {
                closed |= self.link_status.clear();
                closed |= self.copy_hint.dismiss_clear_interaction();
                if self.drag.is_some() || self.divider_held || self.spaces_footer.reorder.is_some() {
                    self.cancel_drag();
                    closed = true;
                }
            }
            Teardown::PeekDismiss => {
                closed |= self.hover_preview.dismiss_hard();
                self.close_appearance_picker();
                closed |= self.clear_tab_selection();
                closed |= self.cancel_space_reorder();
            }
            Teardown::SpaceReorderStart | Teardown::PageFocused => {
                closed |= self.hover_preview.dismiss_hard();
                self.close_appearance_picker();
                closed |= self.copy_hint.dismiss_clear_interaction();
            }
            Teardown::DragStart | Teardown::SelectionClick => {
                closed |= self.hover_preview.dismiss_hard();
            }
            Teardown::SidebarHide => {
                closed |= self.hover_preview.dismiss_hard();
                self.close_appearance_picker();
            }
            Teardown::SidebarBackgroundClick | Teardown::OpenNativePage => {
                self.close_appearance_picker();
            }
            Teardown::TabNavigate | Teardown::NavHistoryJump | Teardown::ForegroundTabOpened => {}
        }

        closed
    }

    /// Main browser window focus-change coordinator (`crate::on_focus`): wakes welcome on regain,
    /// runs [`Teardown::WindowBlur`] + `sidebar_keys::on_window_blur` on blur, and updates peek.
    pub fn on_main_window_focus(&mut self, focused: bool, tx: &mut Tx) {
        if focused {
            crate::welcome::came_back(self);
        } else {
            crate::sidebar_keys::on_window_blur(self, tx);
            if self.dismiss_for_teardown(Teardown::WindowBlur) {
                tx.instant();
            }
        }
        crate::sidebar_peek::on_main_focus(self, focused, tx);
    }

    /// Quietly dismisses sidebar popovers (`site_info`, `zoom_popover`) bound to tab `id`
    /// (used when a tab crashes or fails to load).
    pub fn dismiss_tab_popovers(&mut self, id: TabId) {
        if self.site_info.as_ref().is_some_and(|i| i.tab == id) {
            self.close_site_info();
        }
        if self.zoom_popover.as_ref().is_some_and(|p| p.tab == id) {
            self.close_zoom_popover();
        }
    }

    /// Quietly dismisses every surface targeting tab `id` (used when closing or forgetting a tab).
    pub fn dismiss_surfaces_for_tab(&mut self, id: TabId) {
        if self.link_preview.as_ref().is_some_and(|p| p.source_tab == Some(id)) {
            self.close_link_preview_quiet();
        }
        if self.tab_menu.as_ref().is_some_and(|m| m.targets_tab(id)) {
            self.dismiss_tab_menu_quiet();
        }
        self.dismiss_tab_popovers(id);
        self.nav_history.forget_tab(id);
        self.sync_nav_history_host();
        self.hover_preview.on_tab_closed(id);
    }

    /// Quietly dismisses every surface targeting folder `fid` (used when removing/shelving a folder).
    pub fn dismiss_surfaces_for_folder(&mut self, fid: FolderId) {
        if self.tab_menu.as_ref().is_some_and(|m| m.targets_folder(fid)) {
            self.dismiss_tab_menu_quiet();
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

// ---- Tests --------------------------------------------------------------------------------------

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

    #[test]
    fn escape_order_is_complete_unique_and_decide_escape_enforces_precedence_and_ime_guards() {
        let mut seen = 0u32;
        for (idx, &layer) in EscapeLayer::ORDER.iter().enumerate() {
            assert_eq!(layer as usize, idx, "{layer:?} discriminant must match ESCAPE_ORDER index");
            assert_eq!(seen & layer.bit(), 0, "duplicate EscapeLayer {layer:?}");
            seen |= layer.bit();
        }
        assert_eq!(EscapeLayer::ORDER.len(), 25);
        assert_eq!(seen, (1u32 << 25) - 1);

        // Empty mask -> None.
        assert_eq!(decide_escape(0, 0), EscapeDecision::None);

        // Unwinding every layer in exact order from full stack.
        let mut mask = seen;
        for &expected in &EscapeLayer::ORDER {
            assert_eq!(decide_escape(mask, 0), EscapeDecision::Handle(expected));
            mask &= !expected.bit();
        }
        assert_eq!(decide_escape(mask, 0), EscapeDecision::None);

        // AgentPill is gated off whenever TabMenu or PageMenu is active.
        assert_eq!(
            decide_escape(EscapeLayer::AgentPill.bit() | EscapeLayer::TabMenu.bit(), 0),
            EscapeDecision::Handle(EscapeLayer::TabMenu)
        );
        assert_eq!(
            decide_escape(EscapeLayer::AgentPill.bit() | EscapeLayer::PageMenu.bit(), 0),
            EscapeDecision::Handle(EscapeLayer::PageMenu)
        );
        assert_eq!(
            decide_escape(EscapeLayer::AgentPill.bit() | EscapeLayer::Renaming.bit(), 0),
            EscapeDecision::Handle(EscapeLayer::AgentPill)
        );

        // IME preedit on every composing layer (including AgentPill and FolderEditor) blocks
        // Escape without falling through to lower layers like Toast.
        for layer in [
            EscapeLayer::Bar,
            EscapeLayer::AgentPill,
            EscapeLayer::Renaming,
            EscapeLayer::CreatingSpace,
            EscapeLayer::FolderEditor,
            EscapeLayer::DownloadsDrawer,
        ] {
            assert!(layer.supports_ime_preedit());
            let active = layer.bit() | EscapeLayer::Toast.bit();
            assert_eq!(
                decide_escape(active, layer.bit()),
                EscapeDecision::BlockedByIme(layer),
                "IME preedit on {layer:?} must block Escape without falling through to Toast"
            );
            // Higher-priority non-IME layer above still handles Escape first.
            let with_higher = EscapeLayer::Confirm.bit() | active;
            assert_eq!(
                decide_escape(with_higher, layer.bit()),
                EscapeDecision::Handle(EscapeLayer::Confirm)
            );
        }
    }

    #[test]
    fn decide_focus_restore_unifies_quiet_explicit_kept_folder_and_page_rules() {
        let base = |surface: Surface| FocusRestoreRequest {
            surface,
            quiet: false,
            explicit_ui: None,
            when_shown_ui: None,
            preferred_tab: None,
            kept_folder_editor: false,
            only_live_page_focus: false,
            focus_ui_if_empty: true,
            bar_inline: true,
        };

        // 1. Quiet teardown ALWAYS returns FocusTarget::None for every surface, even with explicit
        //    UI keys or a kept duplicate FolderEditor.
        for s in Surface::ALL {
            let mut req = base(s);
            req.quiet = true;
            req.explicit_ui = Some(("space-name".into(), true));
            req.kept_folder_editor = true;
            assert_eq!(decide_focus_restore(req), FocusTarget::None, "quiet {s:?} must never steal focus");
        }

        // 2. Explicit UI key beats kept duplicate FolderEditor; cross_window follows modal kind.
        let mut confirm_req = base(Surface::Confirm);
        confirm_req.explicit_ui = Some(("space-name".into(), false));
        confirm_req.kept_folder_editor = true;
        assert_eq!(
            decide_focus_restore(confirm_req),
            FocusTarget::UiElement { key: "space-name".into(), ring: false, cross_window: true }
        );

        let mut site_req = base(Surface::SiteInfo);
        site_req.explicit_ui = Some(("site-info-button".into(), true));
        assert_eq!(
            decide_focus_restore(site_req),
            FocusTarget::UiElement { key: "site-info-button".into(), ring: true, cross_window: false }
        );

        // 3. Kept duplicate FolderEditor regains focus when any WindowModal or PageModal closes
        //    without an explicit UI override, even when `only_live_page_focus && bar_inline`.
        for s in [
            Surface::Bar,
            Surface::Find,
            Surface::Confirm,
            Surface::Switcher,
            Surface::TabMenu,
            Surface::PageMenu,
            Surface::LinkPreview,
        ] {
            let mut req = base(s);
            req.kept_folder_editor = true;
            req.only_live_page_focus = true;
            assert_eq!(
                decide_focus_restore(req),
                FocusTarget::UiElement {
                    key: "folder-editor-input".into(),
                    ring: false,
                    cross_window: true,
                },
                "closing {s:?} over a kept duplicate FolderEditor must restore folder-editor-input"
            );
        }

        // 4. `when_shown_ui` (space picker header) beats kept duplicate FolderEditor.
        let mut bar_hdr = base(Surface::Bar);
        bar_hdr.when_shown_ui = Some(("show-all-spaces".into(), false));
        bar_hdr.kept_folder_editor = true;
        assert_eq!(
            decide_focus_restore(bar_hdr),
            FocusTarget::UiWhenShown { key: "show-all-spaces".into(), ring: false }
        );

        // 5. `only_live_page_focus` skips FocusPage when `bar_inline` is true, and restores PageOrUi live.
        let mut pm_inline = base(Surface::PageMenu);
        pm_inline.only_live_page_focus = true;
        pm_inline.preferred_tab = Some(TabId(7));
        assert_eq!(decide_focus_restore(pm_inline.clone()), FocusTarget::None);
        pm_inline.bar_inline = false;
        assert_eq!(
            decide_focus_restore(pm_inline),
            FocusTarget::PageOrUi { preferred_tab: Some(TabId(7)), focus_ui_if_empty: true }
        );

        // 6. Popovers / inline editors / drawer with no explicit UI key leave focus untouched.
        for s in [
            Surface::SiteInfo,
            Surface::ZoomPopover,
            Surface::NavHistory,
            Surface::Renaming,
            Surface::CreatingSpace,
            Surface::FolderEditor,
            Surface::DownloadsDrawer,
        ] {
            assert_eq!(decide_focus_restore(base(s)), FocusTarget::None);
        }
    }

    #[test]
    fn teardown_masks_match_every_caller_contract() {
        assert_eq!(teardown_mask(Teardown::WindowBlur), Surface::NavHistory.bit());
        assert_eq!(
            teardown_mask(Teardown::PeekDismiss),
            Surface::TabMenu.bit()
                | Surface::SiteInfo.bit()
                | Surface::ZoomPopover.bit()
                | Surface::NavHistory.bit()
                | Surface::Renaming.bit()
                | Surface::CreatingSpace.bit()
                | Surface::FolderEditor.bit()
        );
        assert_eq!(
            teardown_mask(Teardown::SpaceReorderStart),
            Surface::TabMenu.bit()
                | Surface::SiteInfo.bit()
                | Surface::ZoomPopover.bit()
                | Surface::NavHistory.bit()
        );
        assert_eq!(
            teardown_mask(Teardown::DragStart),
            Surface::TabMenu.bit() | Surface::Renaming.bit() | Surface::CreatingSpace.bit()
        );
        assert_eq!(
            teardown_mask(Teardown::SidebarHide),
            Surface::SiteInfo.bit()
                | Surface::NavHistory.bit()
                | Surface::Renaming.bit()
                | Surface::CreatingSpace.bit()
        );
        assert_eq!(
            teardown_mask(Teardown::SidebarBackgroundClick),
            Surface::SiteInfo.bit() | Surface::ZoomPopover.bit() | Surface::NavHistory.bit()
        );
        assert_eq!(
            teardown_mask(Teardown::TabNavigate),
            Surface::SiteInfo.bit() | Surface::NavHistory.bit()
        );
        assert_eq!(
            teardown_mask(Teardown::NavHistoryJump),
            Surface::NavHistory.bit() | Surface::SiteInfo.bit() | Surface::ZoomPopover.bit()
        );
        assert_eq!(
            teardown_mask(Teardown::OpenNativePage),
            Surface::SiteInfo.bit() | Surface::TabMenu.bit() | Surface::Find.bit()
        );
        assert_eq!(teardown_mask(Teardown::SelectionClick), Surface::TabMenu.bit());
        assert_eq!(
            teardown_mask(Teardown::PageFocused),
            Surface::SiteInfo.bit() | Surface::ZoomPopover.bit()
        );
        assert_eq!(
            teardown_mask(Teardown::ForegroundTabOpened),
            Surface::SiteInfo.bit() | Surface::ZoomPopover.bit()
        );
    }
}
