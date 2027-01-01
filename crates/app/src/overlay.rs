//! Native overlay window registry, lifecycle state, and placement helpers.
//!
//! Lointain renders floating UI above live Chromium page windows using 11 shared Rune windows
//! ([`Overlay`]): one full-window modal host (`Bar`), three full-window click-through HUDs
//! (`Drag`, `Hover`, `Status`), six positioned floating panels (`Toast`, `Peek`, `Preview`,
//! `NavHistory`, `Agent`, `Report`), and one standalone window (`Quick`).
//!
//! [`OverlayRegistry`] is the single source of truth for every overlay's native window handle,
//! exclusion flag, attachment status, last shown/rect state, exit-fade deadline, idle-reclamation
//! timer, lazy-open latency timer, shared bar visibility state, and dynamic shadow resync queue.
//! Recurring lifecycle transitions (lazy creation, full-window HUD placement, positioned child
//! panel placement with exit-fade keep-alive, and idle reclamation) execute uniformly through
//! [`OverlayPlacer`] so every path can be tested headlessly; startup/attachment effects return from
//! [`OverlayRegistry::attach_windows`] and no-`Tx` quiet panel dismissal uses [`OverlayRegistry::hide_panel`].

use std::time::{Duration, Instant};

// ---- Overlay catalog and classification --------------------------------------------------------

/// Retry interval while waiting for macOS to assign a native window number to a newly opened overlay.
pub const WINDOW_READY_RETRY: Duration = Duration::from_millis(8);
/// Slow fallback retry interval once [`MAX_WINDOW_READY_RETRIES`] fast steps elapse without a window number.
pub const WINDOW_READY_SLOW_RETRY: Duration = Duration::from_millis(250);
/// Number of fast 8 ms retry steps while waiting for macOS to assign a native window number before
/// logging once and stepping down to [`WINDOW_READY_SLOW_RETRY`] (250 ms).
pub const MAX_WINDOW_READY_RETRIES: u8 = 64;
/// Initial wakeup scheduled right after lazily opening a new overlay window.
pub const WINDOW_OPEN_WAKE: Duration = Duration::from_millis(16);

pub const KEY: &str = "command-bar";
pub const DRAG_KEY: &str = "drag-overlay";
pub const HOVER_KEY: &str = "hover-preview";
pub const STATUS_KEY: &str = "link-status";
pub const TOAST_KEY: &str = "toast-overlay";
pub const PEEK_KEY: &str = "sidebar-peek";
pub const PREVIEW_KEY: &str = "link-preview";
pub const QUICK_WINDOW_KEY: &str = "quick-preview";
pub const NAV_HISTORY_KEY: &str = "nav-history";
pub const AGENT_KEY: &str = "agent-pill";
pub const REPORT_KEY: &str = "report-card";

/// One overlay window `main` or `ensure_overlay` makes beside the browser window, all sharing the
/// browser's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Overlay {
    Bar,
    Drag,
    Hover,
    Status,
    Toast,
    Peek,
    Preview,
    Quick,
    NavHistory,
    Agent,
    Report,
}

/// High-level presentation category of an [`Overlay`], distinguishing the shared modal host,
/// click-through full-window HUDs, positioned child panels, and standalone windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayKind {
    /// Shared full-window modal host (`Overlay::Bar`) managed by [`OverlayRegistry::step_bar`].
    SharedBar,
    /// Full-window click-through HUD (`Drag`, `Hover`, `Status`) tracked by `shown` + `attached`.
    FullWindowHud,
    /// Positioned child panel (`Toast`, `Peek`, `Preview`, `NavHistory`, `Agent`, `Report`)
    /// tracked by `rect` + `attached`.
    ChildPanel,
    /// Standalone top-level window (`Quick`), not attached as a child of the browser window.
    Standalone,
}

impl Overlay {
    /// Every overlay window, in the order `main` makes them.
    pub const ALL: [Overlay; 11] = [
        Overlay::Bar,
        Overlay::Drag,
        Overlay::Hover,
        Overlay::Status,
        Overlay::Toast,
        Overlay::Peek,
        Overlay::Preview,
        Overlay::Quick,
        Overlay::NavHistory,
        Overlay::Agent,
        Overlay::Report,
    ];

    /// Dense index into [`OverlayRegistry`]'s slot array (`Overlay::ALL[o.index()] == o`).
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Presentation category of this overlay (shared bar, full-window HUD, child panel, or standalone).
    #[inline]
    pub const fn kind(self) -> OverlayKind {
        match self {
            Overlay::Bar => OverlayKind::SharedBar,
            Overlay::Drag | Overlay::Hover | Overlay::Status => OverlayKind::FullWindowHud,
            Overlay::Toast
            | Overlay::Peek
            | Overlay::Preview
            | Overlay::NavHistory
            | Overlay::Agent
            | Overlay::Report => OverlayKind::ChildPanel,
            Overlay::Quick => OverlayKind::Standalone,
        }
    }

    /// Whether `overlay::place` puts it over the pages, as a child of the browser window. The
    /// external links' window (`Quick`) stands by itself.
    #[inline]
    pub const fn is_child(self) -> bool {
        !matches!(self.kind(), OverlayKind::Standalone)
    }

    /// Whether this overlay is the shared full-window modal host (`Bar`).
    #[inline]
    pub const fn is_bar(self) -> bool {
        matches!(self.kind(), OverlayKind::SharedBar)
    }

    /// Whether this overlay starts sized to the full browser window when lazily created.
    #[inline]
    pub const fn starts_full_window(self) -> bool {
        matches!(self.kind(), OverlayKind::SharedBar | OverlayKind::FullWindowHud)
    }

    /// Stable Rune window key for this overlay.
    pub const fn key(self) -> &'static str {
        match self {
            Overlay::Bar => KEY,
            Overlay::Drag => DRAG_KEY,
            Overlay::Hover => HOVER_KEY,
            Overlay::Status => STATUS_KEY,
            Overlay::Toast => TOAST_KEY,
            Overlay::Peek => PEEK_KEY,
            Overlay::Preview => PREVIEW_KEY,
            Overlay::Quick => QUICK_WINDOW_KEY,
            Overlay::NavHistory => NAV_HISTORY_KEY,
            Overlay::Agent => AGENT_KEY,
            Overlay::Report => REPORT_KEY,
        }
    }
}

// ---- Native handle and headless placement seam -------------------------------------------------

/// Native handle abstraction for [`OverlayRegistry`], defaulting to [`rune::WindowHandle`] in
/// production so creation, placement, visibility, and reclamation transitions can be tested
/// headlessly without AppKit windows.
pub trait OverlayHandle {
    /// Native OS window number once the underlying window exists.
    fn window_number(&self) -> Option<u32>;
    /// Places the overlay window at `rect` (or hides it when `None`), optionally raising it above
    /// sibling page windows. Returns `false` while its native window is still being made.
    fn place(&self, rect: Option<[f64; 4]>, raise: bool) -> bool;
    /// Closes the underlying native window and releases its swapchain.
    fn close(&self);
}

impl OverlayHandle for rune::WindowHandle {
    #[inline]
    fn window_number(&self) -> Option<u32> {
        rune::WindowHandle::window_number(self)
    }

    #[inline]
    fn place(&self, rect: Option<[f64; 4]>, raise: bool) -> bool {
        place(self, rect, raise)
    }

    #[inline]
    fn close(&self) {
        rune::WindowHandle::close(self);
    }
}

/// Headless-testable runtime seam for opening, placing, closing, and scheduling wakes for native
/// overlay windows.
pub trait OverlayPlacer<H: OverlayHandle> {
    /// Whether live native overlay windows may be lazily opened in this session.
    fn can_open(&self) -> bool;
    /// Lazily opens a native window for `o`, returning its handle.
    fn open_window(&mut self, o: Overlay) -> Option<H>;
    /// Places `handle` at `rect` (or hides it when `None`), optionally raising it above sibling pages.
    fn place(&mut self, _o: Overlay, handle: &H, rect: Option<[f64; 4]>, raise: bool) -> bool {
        handle.place(rect, raise)
    }
    /// Closes a reclaimed or replaced window handle.
    fn close(&mut self, _o: Overlay, handle: H) {
        handle.close();
    }
    /// Schedules a relative wakeup (used while a native window materializes or an exit-fade runs).
    fn wake_after(&mut self, delay: Duration);
    /// Schedules an absolute Rune-clock wakeup (used for idle-reclamation deadlines).
    fn wake_at(&mut self, clock: f64);
}

/// Intended presentation for a full-window click-through HUD (`Drag`, `Hover`, `Status`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HudPresentation {
    /// Whether the HUD should be visible over the browser window on this frame.
    pub visible: bool,
    /// Pre-warm (lazily create) the native window even before `visible` becomes true
    /// (for example, `Overlay::Drag` starts opening as soon as a drag begins in the sidebar).
    pub prewarm: bool,
}

impl HudPresentation {
    #[inline]
    pub const fn visible(visible: bool) -> Self {
        Self { visible, prewarm: false }
    }

    #[inline]
    pub const fn with_prewarm(visible: bool, prewarm: bool) -> Self {
        Self { visible, prewarm }
    }
}

/// Outcome of one unified [`OverlayRegistry::step_hud`] transition.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HudStep {
    /// Whether placement ran on this frame (visibility changed or the HUD needed re-raising).
    pub placed_step: bool,
    /// Resulting `shown` state recorded on the HUD's slot.
    pub shown: bool,
    /// Resulting `attached` state recorded on the HUD's slot.
    pub attached: bool,
    /// True when the HUD wants visibility, has a registered handle, and is waiting for its native
    /// `window_number()` to bind (a retry wake has already been scheduled).
    pub waiting_for_window: bool,
}

/// Intended presentation for a positioned child panel (`Toast`, `Peek`, `Preview`, `NavHistory`,
/// `Agent`, `Report`), supplied by each overlay's own local geometry calculation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PanelPresentation {
    /// Desired placement rect `[x, y, w, h]` in browser-window points, or `None` when logically hidden.
    pub rect: Option<[f64; 4]>,
    /// Optional exit-fade keep-alive duration in seconds: when `rect` transitions to `None` while
    /// previously placed, the panel stays mounted at its last rect until `clock >= exit_until` so
    /// its exit animation completes before ordering out (`Toast`, `Peek` without reduced motion).
    pub exit_secs: Option<f64>,
    /// Optional dynamic shadow refresh window in seconds scheduled whenever the panel moves,
    /// re-attaches, or is inside its exit-fade keep-alive (`Toast`, `Peek`, `Agent`).
    pub shadow_secs: Option<f64>,
    /// Optional explicit shadow deadline (Rune clock seconds) independent of rect changes
    /// (e.g. `agent_pill::growing_until` while content animates inside the panel).
    pub shadow_until: Option<f64>,
}

impl PanelPresentation {
    #[inline]
    pub const fn plain(rect: Option<[f64; 4]>) -> Self {
        Self { rect, exit_secs: None, shadow_secs: None, shadow_until: None }
    }
}

/// Outcome of one unified [`OverlayRegistry::step_panel`] transition.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PanelStep {
    /// Whether live placement was invoked (rect changed, needed attach/re-raise, or cancelled a
    /// pending show).
    pub placed_step: bool,
    /// Whether the panel's recorded `rect` changed from its previous value (triggers a redraw for
    /// panels whose layout depends on window origin, such as `Agent` and `Report`).
    pub rect_changed: bool,
    /// Whether this step requested raising the panel above sibling page windows (`need_attach`).
    pub raised: bool,
    /// Whether the panel is now attached above pages (`effective_rect.is_some() && place succeeded`).
    pub attached: bool,
    /// Native OS window number of the panel if currently bound.
    pub window_number: Option<u32>,
    /// True when the panel wants visibility, has a registered handle, and is waiting for its
    /// native `window_number()` to bind (a retry wake has already been scheduled).
    pub waiting_for_window: bool,
}

/// Host-side registration effect emitted once a native overlay window reports its OS window number.
/// Every emitted effect requests `Host::ExcludeFromParent(window_number)`, plus
/// `Host::DressOverlay(window_number)` when `dress_overlay` is true.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttachEffect {
    pub overlay: Overlay,
    pub window_number: u32,
    /// True for non-bar child overlays (`o.is_child() && !o.is_bar()`): send `Host::DressOverlay`.
    pub dress_overlay: bool,
}

fn warn_wrong_kind_once(setter: &'static str, o: Overlay) {
    static WARNED: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
    let bit = 1u16 << o.index();
    if (WARNED.fetch_or(bit, std::sync::atomic::Ordering::Relaxed) & bit) == 0 {
        eprintln!("lointain: ignoring {setter} on wrong overlay kind {o:?}");
    }
}

// ---- Overlay registry and lifecycle transitions ------------------------------------------------

/// Per-overlay native window handle and presentation-tracking state, owned privately by
/// [`OverlayRegistry`] so every transition enforces lifecycle and kind invariants.
#[derive(Debug)]
struct OverlaySlot<H = rune::WindowHandle> {
    /// Live Rune window handle, lazily opened on demand and closed after idle reclamation.
    window: Option<H>,
    /// Single source of truth for whether `Host::ExcludeFromParent` has been sent for `window`
    /// (for all 11 overlays, including `Overlay::Bar`).
    excluded: bool,
    /// Whether the native window is currently attached and ordered above CEF page windows.
    attached: bool,
    /// Whether a full-window click-through HUD (`Drag`, `Hover`, `Status`) is currently shown.
    shown: bool,
    /// Last placed rect `[x, y, w, h]` (browser-window points for child panels; screen points for `Quick`).
    rect: Option<[f64; 4]>,
    /// True while a child panel asked its handle to materialize (`place` returned `false` while
    /// `window_number()` was `None`) so cancelling before the window binds still orders it hidden.
    pending_show: bool,
    /// Number of consecutive `WINDOW_READY_RETRY` wakes issued while `window_number()` is `None`.
    ready_retries: u8,
    /// Rune clock deadline keeping a live child panel mounted while its exit animation runs.
    exit_until: Option<f64>,
    /// Rune clock timestamp when this overlay became hidden (`f64::INFINITY` while active or unallocated).
    idle_since: f64,
    /// Wall-clock start when lazy window creation was requested, cleared once `window_number()` binds.
    open_started: Option<Instant>,
}

impl<H> Default for OverlaySlot<H> {
    fn default() -> Self {
        Self {
            window: None,
            excluded: false,
            attached: false,
            shown: false,
            rect: None,
            pending_show: false,
            ready_retries: 0,
            exit_until: None,
            idle_since: f64::INFINITY,
            open_started: None,
        }
    }
}

impl<H> OverlaySlot<H> {
    #[inline]
    fn has_window(&self) -> bool {
        self.window.is_some()
    }

    #[inline]
    fn window_number(&self) -> Option<u32>
    where
        H: OverlayHandle,
    {
        self.window.as_ref().and_then(OverlayHandle::window_number)
    }

    fn claim_exclusion(&mut self) -> bool {
        !std::mem::replace(&mut self.excluded, true)
    }

    #[inline]
    fn clear_idle(&mut self) {
        self.idle_since = f64::INFINITY;
    }

    fn step_idle(&mut self, clock: f64, idle_close_secs: f64) -> Result<f64, ()> {
        if !clock.is_finite() || !idle_close_secs.is_finite() || idle_close_secs < 0.0 {
            return Ok(f64::INFINITY);
        }
        if !self.idle_since.is_finite() {
            self.idle_since = clock;
            Ok(clock + idle_close_secs)
        } else if clock >= self.idle_since + idle_close_secs {
            Err(())
        } else {
            Ok(self.idle_since + idle_close_secs)
        }
    }

    fn reclaim(&mut self) -> Option<H> {
        let handle = self.window.take();
        self.excluded = false;
        self.attached = false;
        self.shown = false;
        self.rect = None;
        self.pending_show = false;
        self.ready_retries = 0;
        self.exit_until = None;
        self.idle_since = f64::INFINITY;
        self.open_started = None;
        handle
    }
}

/// Result of advancing idle-reclamation tracking for one overlay slot.
#[derive(Debug, PartialEq)]
pub enum IdleAction<H = rune::WindowHandle> {
    /// Keep the overlay allocated; if `wake_at` is `Some(t)`, schedule a wake at `t`.
    Keep { wake_at: Option<f64> },
    /// Idle timeout elapsed; the slot has been reset and its previous handle should be closed.
    Reclaim(Option<H>),
}

/// Single source of truth for all 11 native overlay windows' handles, exclusion, attachment,
/// placement, idle-reclamation timers, lazy-open latency tracking, shared bar state, and dynamic
/// shadow resync queue.
#[derive(Debug)]
pub struct OverlayRegistry<H = rune::WindowHandle> {
    slots: [OverlaySlot<H>; Overlay::ALL.len()],
    /// Visibility state machine for the shared [`Overlay::Bar`] window (its `excluded` flag lives
    /// exclusively on `slots[Overlay::Bar.index()].excluded`).
    bar: BarOverlayState,
    /// Overlays whose macOS window shadow is refreshed each frame while their content animates,
    /// paired with the Rune clock deadline.
    shadows: Vec<(Overlay, f64)>,
}

impl<H> Default for OverlayRegistry<H> {
    fn default() -> Self {
        Self::new()
    }
}

impl<H> OverlayRegistry<H> {
    pub fn new() -> Self {
        Self {
            slots: std::array::from_fn(|_| OverlaySlot::default()),
            bar: BarOverlayState::default(),
            shadows: Vec::new(),
        }
    }

    #[inline]
    fn slot(&self, o: Overlay) -> &OverlaySlot<H> {
        &self.slots[o.index()]
    }

    #[inline]
    fn slot_mut(&mut self, o: Overlay) -> &mut OverlaySlot<H> {
        &mut self.slots[o.index()]
    }

    #[inline]
    pub fn window(&self, o: Overlay) -> Option<&H> {
        self.slot(o).window.as_ref()
    }

    #[inline]
    pub fn window_number(&self, o: Overlay) -> Option<u32>
    where
        H: OverlayHandle,
    {
        self.slot(o).window_number()
    }

    #[inline]
    pub fn has_window(&self, o: Overlay) -> bool {
        self.slot(o).has_window()
    }

    /// Iterates over every currently allocated `(Overlay, &H)` pair in `Overlay::ALL` order.
    pub fn windows(&self) -> impl Iterator<Item = (Overlay, &H)> {
        Overlay::ALL.into_iter().filter_map(|o| self.window(o).map(|w| (o, w)))
    }

    #[inline]
    pub fn is_attached(&self, o: Overlay) -> bool {
        self.slot(o).attached
    }

    #[inline]
    pub fn is_shown(&self, o: Overlay) -> bool {
        self.slot(o).shown
    }

    #[inline]
    pub fn rect(&self, o: Overlay) -> Option<[f64; 4]> {
        self.slot(o).rect
    }

    #[cfg(test)]
    #[inline]
    pub fn is_exiting(&self, o: Overlay) -> bool {
        self.slot(o).exit_until.is_some()
    }

    #[cfg(test)]
    #[inline]
    pub fn is_pending_show(&self, o: Overlay) -> bool {
        self.slot(o).pending_show
    }

    /// Updates presentation state for a full-window click-through HUD (`Drag`, `Hover`, `Status`).
    /// Enforces `FullWindowHud` kind (asserted in debug builds, logged once and ignored in release)
    /// and `attached => shown`. (`attached` does not require a live handle so headless `State::demo`
    /// tests can exercise `place_page` / `mark_overlays_unattached` without AppKit windows.)
    #[inline]
    pub fn set_hud(&mut self, o: Overlay, shown: bool, attached: bool) {
        debug_assert!(matches!(o.kind(), OverlayKind::FullWindowHud), "set_hud called on non-HUD overlay {o:?}");
        if !matches!(o.kind(), OverlayKind::FullWindowHud) {
            warn_wrong_kind_once("set_hud", o);
            return;
        }
        let slot = self.slot_mut(o);
        slot.shown = shown;
        slot.attached = shown && attached;
    }

    /// Updates placed rect and attachment for a positioned child panel (`Toast`, `Peek`, `Preview`,
    /// `NavHistory`, `Agent`, `Report`). Enforces `ChildPanel` kind (asserted in debug builds,
    /// logged once and ignored in release) and `attached => rect.is_some()`. (`attached` does not
    /// require a live handle so headless `State::demo` tests can verify page-switch unattachment.)
    #[inline]
    pub fn set_panel(&mut self, o: Overlay, rect: Option<[f64; 4]>, attached: bool) {
        debug_assert!(matches!(o.kind(), OverlayKind::ChildPanel), "set_panel called on non-panel overlay {o:?}");
        if !matches!(o.kind(), OverlayKind::ChildPanel) {
            warn_wrong_kind_once("set_panel", o);
            return;
        }
        let slot = self.slot_mut(o);
        slot.rect = rect;
        slot.attached = rect.is_some() && attached;
    }

    /// Marks a positioned child panel unattached while preserving its last placed `rect` (used when
    /// placement is still waiting for the native window or during an exit transition).
    #[inline]
    pub fn set_panel_unattached(&mut self, o: Overlay) {
        debug_assert!(matches!(o.kind(), OverlayKind::ChildPanel), "set_panel_unattached called on non-panel overlay {o:?}");
        if !matches!(o.kind(), OverlayKind::ChildPanel) {
            warn_wrong_kind_once("set_panel_unattached", o);
            return;
        }
        self.slot_mut(o).attached = false;
    }

    /// Sets the placed rect for a positioned child panel or standalone window (`Quick`).
    /// Enforces `ChildPanel | Standalone` kind (asserted in debug builds, logged once and ignored
    /// in release) and clears `attached` when `rect` becomes `None`.
    #[inline]
    pub fn set_rect(&mut self, o: Overlay, rect: Option<[f64; 4]>) {
        debug_assert!(
            matches!(o.kind(), OverlayKind::ChildPanel | OverlayKind::Standalone),
            "set_rect called on non-rect overlay {o:?}"
        );
        if !matches!(o.kind(), OverlayKind::ChildPanel | OverlayKind::Standalone) {
            warn_wrong_kind_once("set_rect", o);
            return;
        }
        let slot = self.slot_mut(o);
        slot.rect = rect;
        if rect.is_none() {
            slot.attached = false;
        }
    }

    /// Takes the placed rect for a positioned child panel or standalone window, clearing `attached`.
    #[inline]
    pub fn take_rect(&mut self, o: Overlay) -> Option<[f64; 4]> {
        debug_assert!(
            matches!(o.kind(), OverlayKind::ChildPanel | OverlayKind::Standalone),
            "take_rect called on non-rect overlay {o:?}"
        );
        if !matches!(o.kind(), OverlayKind::ChildPanel | OverlayKind::Standalone) {
            warn_wrong_kind_once("take_rect", o);
            return None;
        }
        let slot = self.slot_mut(o);
        slot.attached = false;
        slot.rect.take()
    }

    /// Advances the shared [`Overlay::Bar`] visibility state machine using the bar slot's current
    /// handle, native window number, and single `excluded` flag.
    pub fn step_bar(&mut self, want: bool, refocus: bool) -> BarOverlayEffects
    where
        H: OverlayHandle,
    {
        let slot = &mut self.slots[Overlay::Bar.index()];
        let has_window = slot.has_window();
        let number = slot.window_number();
        step_bar_overlay(&mut self.bar, &mut slot.excluded, want, has_window, number, refocus)
    }

    /// True while [`Overlay::Bar`] is up over the pages.
    #[inline]
    pub fn bar_is_up(&self) -> bool {
        self.bar.up
    }

    /// True while [`Overlay::Bar`] is up, but `whole` differs from the rect it was last placed over.
    #[inline]
    pub fn bar_outgrown(&self, whole: [f64; 4]) -> bool {
        self.bar.outgrown(whole)
    }

    /// Records the browser-window rect [`Overlay::Bar`] was just placed over.
    #[inline]
    pub fn set_bar_over(&mut self, whole: [f64; 4]) {
        self.bar.over = Some(whole);
    }

    /// Installs a freshly created or pre-allocated native window handle in `o`'s slot. Resets any
    /// prior presentation state (`excluded`, `attached`, `shown`, `rect`, `idle_since`, pending
    /// shadows, and `bar` state for [`Overlay::Bar`]) and returns any replaced handle so callers
    /// can close it rather than leaking it.
    pub fn register_window(&mut self, o: Overlay, handle: H, open_started: Option<std::time::Instant>) -> Option<H> {
        let prev = self.reclaim(o);
        let slot = self.slot_mut(o);
        slot.window = Some(handle);
        slot.open_started = open_started;
        prev
    }

    /// Takes the pending lazy-open start timestamp for `o` once its native window number binds.
    #[inline]
    pub fn take_open_started(&mut self, o: Overlay) -> Option<std::time::Instant> {
        self.slot_mut(o).open_started.take()
    }

    /// Returns `true` when `Host::ExcludeFromParent` should be sent during `attach_overlay_windows`:
    /// - Never returns `true` when `o` has no registered window handle.
    /// - For [`Overlay::Bar`], only when `taken` (pre-allocated at startup and already numbered),
    ///   recording exclusion in `slot.excluded` so [`step_bar`] does not emit a duplicate exclusion.
    ///   Lazily created bar windows send exclusion via [`step_bar`].
    /// - For every other overlay, on the first frame its current native window reports a number,
    ///   remembered in `slot.excluded`.
    pub fn claim_attach_exclusion(&mut self, o: Overlay, taken: bool) -> bool {
        if !self.has_window(o) {
            return false;
        }
        if o.is_bar() {
            if taken {
                self.slot_mut(Overlay::Bar).excluded = true;
            }
            taken
        } else {
            self.slot_mut(o).claim_exclusion()
        }
    }

    /// Clears `o`'s idle timestamp (called when `o` becomes active or is requested by `ensure_overlay`).
    #[inline]
    pub fn clear_idle(&mut self, o: Overlay) {
        self.slot_mut(o).clear_idle();
    }

    /// Whether `o`'s own presentation state says it is currently shown, placed, or coming up
    /// (independent of its logical feature state).
    pub fn is_overlay_shown_or_placed(&self, o: Overlay) -> bool {
        match o.kind() {
            OverlayKind::SharedBar => self.bar.up || self.bar.coming,
            OverlayKind::FullWindowHud => self.slot(o).shown,
            OverlayKind::ChildPanel => self.slot(o).rect.is_some() || self.slot(o).pending_show,
            OverlayKind::Standalone => self.slot(o).rect.is_some(),
        }
    }

    // ---- Unified HUD, panel, attachment, and idle-reclamation lifecycle ------------------------

    /// Lazily opens overlay `o` through `placer` when live overlay windows are enabled. Clears
    /// idle timing whenever `placer.can_open()` is true so active overlays stay warm.
    pub fn ensure_window(&mut self, o: Overlay, placer: &mut impl OverlayPlacer<H>) -> bool
    where
        H: OverlayHandle,
    {
        if !placer.can_open() {
            return false;
        }
        self.clear_idle(o);
        if self.has_window(o) {
            return true;
        }
        let Some(handle) = placer.open_window(o) else {
            return false;
        };
        let prev = self.register_window(o, handle, Some(Instant::now()));
        debug_assert!(prev.is_none(), "ensure_window replaced a live handle for {o:?}");
        if let Some(prev) = prev {
            placer.close(o, prev);
        }
        placer.wake_after(WINDOW_OPEN_WAKE);
        true
    }

    /// Adopts any pre-allocated overlay windows, records lazy-open latency once each window binds
    /// its native OS window number, and returns one-time `ExcludeFromParent` / `DressOverlay` host
    /// effects per native window instance (empty `Vec` with zero allocation on steady frames).
    pub fn attach_windows(
        &mut self,
        mut take_preallocated: impl FnMut(Overlay) -> Option<H>,
        mut on_open_latency: impl FnMut(Overlay, Duration),
    ) -> Vec<AttachEffect>
    where
        H: OverlayHandle,
    {
        let mut effects = Vec::new();
        for o in Overlay::ALL {
            let taken = if !self.has_window(o) {
                if let Some(handle) = take_preallocated(o) {
                    let prev = self.register_window(o, handle, None);
                    debug_assert!(prev.is_none(), "attach_windows replaced a live handle for {o:?}");
                    if let Some(prev) = prev {
                        prev.close();
                    }
                    true
                } else {
                    false
                }
            } else {
                false
            };
            let Some(n) = self.window_number(o) else { continue };
            let due = self.claim_attach_exclusion(o, taken);
            if let Some(started) = self.take_open_started(o) {
                on_open_latency(o, started.elapsed());
            }
            if due {
                effects.push(AttachEffect {
                    overlay: o,
                    window_number: n,
                    dress_overlay: o.is_child() && !o.is_bar(),
                });
            }
        }
        effects
    }

    /// Schedules the next retry wake while a newly opened overlay handle still has no OS window
    /// number: fast 8 ms wakes for [`MAX_WINDOW_READY_RETRIES`] steps, then logs once and steps
    /// down to [`WINDOW_READY_SLOW_RETRY`] (250 ms) so late numbers still attach without spinning.
    fn schedule_ready_retry(&mut self, o: Overlay, placer: &mut impl OverlayPlacer<H>)
    where
        H: OverlayHandle,
    {
        let retries = &mut self.slot_mut(o).ready_retries;
        if *retries < MAX_WINDOW_READY_RETRIES {
            *retries += 1;
            placer.wake_after(WINDOW_READY_RETRY);
        } else {
            if *retries == MAX_WINDOW_READY_RETRIES {
                *retries = MAX_WINDOW_READY_RETRIES.saturating_add(1);
                eprintln!(
                    "lointain: overlay {o:?} still waiting for native window number after {MAX_WINDOW_READY_RETRIES} retries; stepping down to {}ms poll",
                    WINDOW_READY_SLOW_RETRY.as_millis()
                );
            }
            placer.wake_after(WINDOW_READY_SLOW_RETRY);
        }
    }

    /// Unified lifecycle step for a full-window click-through HUD (`Drag`, `Hover`, `Status`).
    /// Lazily creates the window when `pres.visible || pres.prewarm`, does zero work on steady
    /// frames, re-raises when unattached, and schedules a retry wake while a live handle waits for
    /// its native `window_number()`.
    pub fn step_hud(
        &mut self,
        o: Overlay,
        pres: HudPresentation,
        whole: impl FnOnce() -> [f64; 4],
        placer: &mut impl OverlayPlacer<H>,
    ) -> HudStep
    where
        H: OverlayHandle,
    {
        debug_assert!(matches!(o.kind(), OverlayKind::FullWindowHud), "step_hud called on non-HUD overlay {o:?}");
        if !matches!(o.kind(), OverlayKind::FullWindowHud) {
            warn_wrong_kind_once("step_hud", o);
            return HudStep::default();
        }
        if pres.visible || pres.prewarm {
            self.ensure_window(o, placer);
        }
        let has_window = self.has_window(o);
        let cur_shown = self.slot(o).shown;
        let cur_attached = self.slot(o).attached;
        if pres.visible == cur_shown && (!pres.visible || cur_attached || !has_window) {
            return HudStep {
                placed_step: false,
                shown: cur_shown,
                attached: cur_attached,
                waiting_for_window: false,
            };
        }
        let placed = if has_window {
            let rect = pres.visible.then(whole);
            self.slot(o).window.as_ref().is_some_and(|w| placer.place(o, w, rect, pres.visible))
        } else {
            false
        };
        let attached = pres.visible && placed;
        self.set_hud(o, pres.visible, attached);
        let waiting_for_window = pres.visible && has_window && !placed && self.window_number(o).is_none();
        if waiting_for_window {
            self.schedule_ready_retry(o, placer);
        } else {
            self.slot_mut(o).ready_retries = 0;
        }
        HudStep { placed_step: true, shown: pres.visible, attached, waiting_for_window }
    }

    /// Unified lifecycle step for a positioned child panel (`Toast`, `Peek`, `Preview`,
    /// `NavHistory`, `Agent`, `Report`). Handles exit-fade keep-alive, lazy window creation,
    /// dynamic shadow scheduling, steady-frame zero-work skipping, deferred `window_number()`
    /// retry waking, and mid-materialization hide cancellation.
    pub fn step_panel(
        &mut self,
        o: Overlay,
        pres: PanelPresentation,
        clock: f64,
        placer: &mut impl OverlayPlacer<H>,
    ) -> PanelStep
    where
        H: OverlayHandle,
    {
        debug_assert!(matches!(o.kind(), OverlayKind::ChildPanel), "step_panel called on non-panel overlay {o:?}");
        if !matches!(o.kind(), OverlayKind::ChildPanel) {
            warn_wrong_kind_once("step_panel", o);
            return PanelStep::default();
        }
        let prev_rect = self.slot(o).rect;
        let want = match pres.rect {
            Some(r) => {
                self.slot_mut(o).exit_until = None;
                Some(r)
            }
            None => {
                let valid_exit = pres
                    .exit_secs
                    .filter(|s| clock.is_finite() && s.is_finite() && *s > 0.0 && (clock + *s).is_finite());
                if let (Some(secs), Some(prev)) = (valid_exit, prev_rect) {
                    let until = *self.slot_mut(o).exit_until.get_or_insert(clock + secs);
                    if clock < until {
                        let rem_ms = ((until - clock) * 1000.0).ceil().clamp(16.0, 60_000.0) as u64;
                        placer.wake_after(Duration::from_millis(rem_ms));
                        Some(prev)
                    } else {
                        self.slot_mut(o).exit_until = None;
                        None
                    }
                } else {
                    self.slot_mut(o).exit_until = None;
                    None
                }
            }
        };
        if want.is_some() {
            self.ensure_window(o, placer);
        }
        let has_window = self.has_window(o);
        let cur_rect = self.slot(o).rect;
        let need_attach = want.is_some() && !self.slot(o).attached;
        let exiting = self.slot(o).exit_until.is_some();
        if has_window {
            let shadow_from_change = pres
                .shadow_secs
                .filter(|s| {
                    clock.is_finite()
                        && s.is_finite()
                        && *s > 0.0
                        && (want != cur_rect || need_attach || exiting)
                })
                .map(|secs| clock + secs);
            let shadow_deadline = match (pres.shadow_until.filter(|t| t.is_finite()), shadow_from_change) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            if let Some(until) = shadow_deadline {
                self.schedule_shadow(o, until);
            }
        }
        let pending_cancel = want.is_none() && self.slot(o).pending_show;
        let headless_noop = !has_window && want.is_some() && !self.slot(o).attached;
        if (want == cur_rect && !need_attach && !pending_cancel) || headless_noop {
            return PanelStep {
                placed_step: false,
                rect_changed: false,
                raised: false,
                attached: self.slot(o).attached,
                window_number: self.window_number(o),
                waiting_for_window: false,
            };
        }
        let placed = self.slot(o).window.as_ref().is_some_and(|w| placer.place(o, w, want, need_attach));
        let attached = want.is_some() && placed;
        if placed || want.is_none() {
            self.set_panel(o, want, attached);
        } else {
            self.set_panel_unattached(o);
        }
        let waiting_for_window = want.is_some() && has_window && !placed && self.window_number(o).is_none();
        self.slot_mut(o).pending_show = waiting_for_window;
        if waiting_for_window {
            self.schedule_ready_retry(o, placer);
        } else {
            self.slot_mut(o).ready_retries = 0;
        }
        PanelStep {
            placed_step: true,
            rect_changed: self.slot(o).rect != prev_rect,
            raised: need_attach,
            attached: self.slot(o).attached,
            window_number: self.window_number(o),
            waiting_for_window,
        }
    }

    /// Immediately hides a positioned child panel without requiring a frame `Tx` (used by quiet
    /// dismissal paths such as `close_link_preview_quiet`). Works even after
    /// [`Self::mark_all_child_unattached`] or while a newly opened window is still materializing.
    pub fn hide_panel(&mut self, o: Overlay) -> bool
    where
        H: OverlayHandle,
    {
        debug_assert!(matches!(o.kind(), OverlayKind::ChildPanel), "hide_panel called on non-panel overlay {o:?}");
        if !matches!(o.kind(), OverlayKind::ChildPanel) {
            warn_wrong_kind_once("hide_panel", o);
            return false;
        }
        self.slot_mut(o).exit_until = None;
        self.slot_mut(o).ready_retries = 0;
        self.shadows.retain(|w| w.0 != o);
        let had_rect = self.take_rect(o).is_some();
        let was_pending = std::mem::replace(&mut self.slot_mut(o).pending_show, false);
        let was_showing = had_rect || was_pending;
        if was_showing
            && let Some(w) = self.slot(o).window.as_ref()
        {
            w.place(None, false);
        }
        was_showing
    }

    /// Evaluates idle reclamation across every overlay in [`Overlay::ALL`], closing handles that
    /// have been hidden for `idle_close_secs` and scheduling the earliest remaining deadline wake.
    pub fn reclaim_idle(
        &mut self,
        is_logically_active: impl Fn(Overlay) -> bool,
        clock: f64,
        idle_close_secs: f64,
        placer: &mut impl OverlayPlacer<H>,
    ) -> usize
    where
        H: OverlayHandle,
    {
        if !placer.can_open() {
            return 0;
        }
        let mut earliest = f64::INFINITY;
        let mut reclaimed = 0usize;
        for o in Overlay::ALL {
            let active = self.is_overlay_shown_or_placed(o) || is_logically_active(o);
            match self.step_idle_reclaim(o, active, clock, idle_close_secs) {
                IdleAction::Keep { wake_at: Some(t) } => earliest = earliest.min(t),
                IdleAction::Keep { wake_at: None } => {}
                IdleAction::Reclaim(handle) => {
                    if let Some(w) = handle {
                        placer.close(o, w);
                        reclaimed += 1;
                    }
                }
            }
        }
        if earliest.is_finite() {
            placer.wake_at(earliest);
        }
        reclaimed
    }

    /// Evaluates idle reclamation for `o` at `clock`. Clears idle timing when `is_active` or when
    /// no window is allocated; otherwise arms or advances the timer and reclaims once
    /// `clock >= idle_since + idle_close_secs`.
    pub fn step_idle_reclaim(&mut self, o: Overlay, is_active: bool, clock: f64, idle_close_secs: f64) -> IdleAction<H> {
        if is_active || !self.has_window(o) {
            self.slot_mut(o).clear_idle();
            return IdleAction::Keep { wake_at: None };
        }
        match self.slot_mut(o).step_idle(clock, idle_close_secs) {
            Ok(deadline) => IdleAction::Keep { wake_at: Some(deadline) },
            Err(()) => IdleAction::Reclaim(self.reclaim(o)),
        }
    }

    /// Resets `o`'s slot (and bar state for `Overlay::Bar`), drops any pending shadow refresh for
    /// `o`, and returns its previous handle to be closed.
    pub fn reclaim(&mut self, o: Overlay) -> Option<H> {
        let handle = self.slot_mut(o).reclaim();
        if o.is_bar() {
            self.bar = BarOverlayState::default();
        }
        self.shadows.retain(|w| w.0 != o);
        handle
    }

    /// Marks a single child overlay unattached so its next placement pass re-raises it above
    /// newly-ordered sibling page or panel windows, while preserving `shown` (for HUDs) and `rect`
    /// (for all six child panels, including `Overlay::Preview`). No-op for [`Overlay::Bar`]
    /// (raised via `bar_on_top`) and standalone [`Overlay::Quick`].
    pub fn mark_child_unattached(&mut self, o: Overlay) {
        match o.kind() {
            OverlayKind::FullWindowHud | OverlayKind::ChildPanel => {
                self.slot_mut(o).attached = false;
            }
            OverlayKind::SharedBar | OverlayKind::Standalone => {}
        }
    }

    /// Marks every floating child overlay unattached so the current frame re-raises them above a
    /// freshly shown or resynced Chromium page window. Leaves [`Overlay::Bar`] and standalone
    /// [`Overlay::Quick`] untouched.
    pub fn mark_all_child_unattached(&mut self) {
        for o in Overlay::ALL {
            self.mark_child_unattached(o);
        }
    }

    /// Records that `o`'s native window shadow should be refreshed each frame until `until`.
    pub fn schedule_shadow(&mut self, o: Overlay, until: f64) {
        if !until.is_finite() {
            return;
        }
        self.shadows.retain(|w| w.0 != o);
        self.shadows.push((o, until));
    }

    /// True while at least one overlay has a pending shadow refresh. O(1) on idle frames.
    #[inline]
    pub fn has_shadows(&self) -> bool {
        !self.shadows.is_empty()
    }

    /// Advances dynamic shadow refreshes. Calls `reshadow` for each tracked overlay, drops entries
    /// whose deadline plus `later` grace has elapsed (`clock >= until + later`), and returns
    /// whether any remain active.
    pub fn step_shadows(&mut self, clock: f64, later: f64, mut reshadow: impl FnMut(Overlay, Option<u32>)) -> bool
    where
        H: OverlayHandle,
    {
        if self.shadows.is_empty() {
            return false;
        }
        let moving = std::mem::take(&mut self.shadows);
        for &(o, _) in &moving {
            let n = self.window_number(o);
            reshadow(o, n);
        }
        self.shadows = moving.into_iter().filter(|w| clock < w.1 + later).collect();
        !self.shadows.is_empty()
    }
}

// ---- Shared command bar state machine and native window helpers --------------------------------

/// What the shared command-bar window (`Overlay::Bar`) was last told.
/// Exclusion lives on `OverlaySlot::excluded` so there is only one exclusion flag per overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct BarOverlayState {
    /// It is up over the pages, with the keys.
    up: bool,
    /// It was asked to show before it had a native window to place.
    coming: bool,
    /// Where it was last put, in the browser window.
    over: Option<[f64; 4]>,
}

impl BarOverlayState {
    /// It is up, but no longer over the `whole` browser window, which changed size since.
    fn outgrown(&self, whole: [f64; 4]) -> bool {
        self.up && self.over != Some(whole)
    }
}

/// What one step of [`OverlayRegistry::step_bar`] asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BarOverlayEffects {
    /// Make the window (`ensure_overlay`).
    pub ensure_window: bool,
    /// Send `Host::ExcludeFromParent(n)`.
    pub exclude_from_parent: Option<u32>,
    /// Put it over the pages (`true`) or take it away (`false`), with [`place`].
    pub place: Option<bool>,
    /// Come back after this long: its native window is still being made.
    pub wake_after: Option<std::time::Duration>,
}

/// Brings the bar's window to `want`. `window_number` is none until its native window is made, and
/// `refocus` gives it the keys again though it is up.
fn step_bar_overlay(
    st: &mut BarOverlayState,
    excluded: &mut bool,
    want: bool,
    has_window: bool,
    window_number: Option<u32>,
    refocus: bool,
) -> BarOverlayEffects {
    let mut fx = BarOverlayEffects::default();
    if !want {
        fx.place = (st.up || st.coming).then_some(false);
        (st.up, st.coming) = (false, false);
        return fx;
    }
    if window_number.is_none() {
        fx.ensure_window = !has_window;
        // Asked once: it is shown to be made, and placed when it is.
        fx.place = (has_window && !st.coming).then_some(true);
        st.coming |= has_window;
        fx.wake_after = Some(WINDOW_READY_RETRY);
        return fx;
    }
    if !std::mem::replace(excluded, true) {
        fx.exclude_from_parent = window_number;
    }
    st.coming = false;
    if !st.up || refocus {
        fx.place = Some(true);
        st.up = true;
    }
    fx
}

/// Places an overlay window at `rect` (points from the browser window's top left) over every page,
/// or takes it away. It never takes the keys. One that is up only moves, unless `raise` puts it back
/// over a page that was just shown. False while its native window is still being made: ask again.
pub fn place(w: &rune::WindowHandle, rect: Option<[f64; 4]>, raise: bool) -> bool {
    if w.window_number().is_none() {
        // Made hidden, it gets its native window the first time it is shown, wherever macOS puts it:
        // nothing of it is seen until it has been put in its own place (the first ⌘T jumped there).
        if rect.is_some() {
            w.set_opacity(0.0, None);
        }
        w.set_visible(rect.is_some());
        return false;
    }
    let placed = w.place_in_parent(rect.map(|r| r.map(|v| v as f32)));
    if placed && raise && rect.is_some() {
        w.raise();
    }
    if placed && rect.is_some() && w.opacity() < 1.0 {
        w.set_opacity(1.0, None);
    }
    placed
}

/// Shows (or hides) the standalone lightweight browser window for external macOS HTTP(S) URLs.
pub fn show_quick_window(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, rect: Option<[f64; 4]>) -> Option<u32> {
    if rect.is_some() {
        w.show();
    }
    let win_num = w.window_number();
    if let Some(n) = win_num {
        engine.host(lointain_engine::seam::Host::QuickWindow(n, rect));
    }
    if rect.is_none() {
        w.hide();
    }
    win_num
}

// ---- Tests -------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct FakeHandle(Option<u32>);

    impl OverlayHandle for FakeHandle {
        fn window_number(&self) -> Option<u32> {
            self.0
        }

        fn place(&self, _rect: Option<[f64; 4]>, _raise: bool) -> bool {
            self.0.is_some()
        }

        fn close(&self) {}
    }

    /// ⌘T pressed again and again: each press puts the window up or takes it away at once, and
    /// nothing is left to happen later.
    #[test]
    fn the_bar_follows_every_press_at_once() {
        let mut st = BarOverlayState::default();
        let mut excluded = false;
        let first = step_bar_overlay(&mut st, &mut excluded, true, true, Some(42), false);
        assert_eq!((first.exclude_from_parent, first.place), (Some(42), Some(true)));
        for _ in 0..50 {
            assert_eq!(step_bar_overlay(&mut st, &mut excluded, false, true, Some(42), false), BarOverlayEffects { place: Some(false), ..Default::default() });
            assert_eq!(step_bar_overlay(&mut st, &mut excluded, false, true, Some(42), false), BarOverlayEffects::default(), "taken away once");
            assert_eq!(step_bar_overlay(&mut st, &mut excluded, true, true, Some(42), false), BarOverlayEffects { place: Some(true), ..Default::default() });
            assert_eq!(step_bar_overlay(&mut st, &mut excluded, true, true, Some(42), false), BarOverlayEffects::default(), "put up once");
        }
        assert_eq!(step_bar_overlay(&mut st, &mut excluded, true, true, Some(42), true).place, Some(true), "the keys again");
    }

    #[test]
    fn an_open_bar_follows_the_window_into_full_screen() {
        let (small, full) = ([0.0, 0.0, 1320.0, 860.0], [0.0, 0.0, 2560.0, 1080.0]);
        let mut st = BarOverlayState { up: true, over: Some(small), ..Default::default() };
        assert!(!st.outgrown(small), "nothing to do while the window stays as it is");
        assert!(st.outgrown(full));
        st.up = false;
        assert!(!st.outgrown(full), "closed, it is placed when it next opens");
    }

    #[test]
    fn a_bar_closed_and_opened_while_its_window_is_made_still_comes_up() {
        let mut st = BarOverlayState::default();
        let mut excluded = false;
        assert!(step_bar_overlay(&mut st, &mut excluded, true, false, None, false).ensure_window);
        let asked = step_bar_overlay(&mut st, &mut excluded, true, true, None, false);
        assert!(asked.place == Some(true) && asked.wake_after.is_some());
        let waits = step_bar_overlay(&mut st, &mut excluded, true, true, None, false);
        assert!(waits.place.is_none() && waits.wake_after.is_some(), "asked once");
        assert_eq!(step_bar_overlay(&mut st, &mut excluded, false, true, None, false).place, Some(false), "closed, it must not come up later");
        assert_eq!(step_bar_overlay(&mut st, &mut excluded, true, true, None, false).place, Some(true));
        let made = step_bar_overlay(&mut st, &mut excluded, true, true, Some(99), false);
        assert_eq!((made.exclude_from_parent, made.place), (Some(99), Some(true)));
        assert!(st.up && !st.coming);
    }

    #[test]
    fn registry_overlay_classifications_and_indices_are_consistent() {
        assert_eq!(Overlay::ALL.len(), 11);
        let mut keys = std::collections::HashSet::new();
        for (i, o) in Overlay::ALL.iter().copied().enumerate() {
            assert_eq!(o.index(), i, "{o:?} index must equal its position in ALL");
            assert!(keys.insert(o.key()), "{o:?} key must be unique");
            assert_eq!(o.is_child(), o != Overlay::Quick, "{o:?} child classification");
            assert_eq!(o.is_bar(), o == Overlay::Bar, "{o:?} bar classification");
            assert_eq!(
                o.kind(),
                match o {
                    Overlay::Bar => OverlayKind::SharedBar,
                    Overlay::Drag | Overlay::Hover | Overlay::Status => OverlayKind::FullWindowHud,
                    Overlay::Quick => OverlayKind::Standalone,
                    _ => OverlayKind::ChildPanel,
                },
                "{o:?} kind classification"
            );
            assert_eq!(
                o.starts_full_window(),
                matches!(o, Overlay::Bar | Overlay::Drag | Overlay::Hover | Overlay::Status),
                "{o:?} full-window initial sizing"
            );
        }
    }

    #[test]
    fn registry_window_registration_exclusion_and_reclaim_reset_all_state() {
        let mut reg = OverlayRegistry::<FakeHandle>::new();
        let now = std::time::Instant::now();

        // Exclusion cannot be claimed when no window is registered.
        assert!(!reg.claim_attach_exclusion(Overlay::Toast, false));
        assert!(!reg.claim_attach_exclusion(Overlay::Bar, true));
        assert!(!reg.slot(Overlay::Toast).excluded && !reg.slot(Overlay::Bar).excluded);

        // Non-bar overlay: register -> claim exclusion once -> mark placed/attached -> replace -> reclaim.
        assert!(!reg.has_window(Overlay::Toast));
        assert_eq!(reg.window_number(Overlay::Toast), None);
        assert_eq!(reg.register_window(Overlay::Toast, FakeHandle(Some(101)), Some(now)), None);
        assert!(reg.has_window(Overlay::Toast));
        assert_eq!(reg.window_number(Overlay::Toast), Some(101));
        assert!(reg.claim_attach_exclusion(Overlay::Toast, false), "first attach claims exclusion");
        assert!(!reg.claim_attach_exclusion(Overlay::Toast, false), "subsequent attach does not re-exclude");
        assert!(reg.take_open_started(Overlay::Toast).is_some());
        assert!(reg.take_open_started(Overlay::Toast).is_none());

        reg.set_panel(Overlay::Toast, Some([10.0, 20.0, 300.0, 40.0]), true);
        reg.schedule_shadow(Overlay::Toast, 5.0);
        assert!(reg.is_overlay_shown_or_placed(Overlay::Toast));
        assert!(reg.has_shadows());

        // Direct re-registration over a live window returns the old handle AND clears exclusion,
        // attachment, rect, idle_since, and pending shadows.
        let replaced = reg.register_window(Overlay::Toast, FakeHandle(Some(150)), None);
        assert_eq!(replaced, Some(FakeHandle(Some(101))), "old handle is returned so caller can close it");
        assert!(!reg.slot(Overlay::Toast).excluded, "re-register clears excluded even without reclaim");
        assert!(!reg.is_attached(Overlay::Toast), "re-register clears stale attached");
        assert_eq!(reg.rect(Overlay::Toast), None, "re-register clears stale rect");
        assert!(!reg.has_shadows(), "re-register clears stale shadows");
        assert!(reg.claim_attach_exclusion(Overlay::Toast, false), "new window claims exclusion again");

        let closed = reg.reclaim(Overlay::Toast);
        assert_eq!(closed, Some(FakeHandle(Some(150))));
        assert!(!reg.has_window(Overlay::Toast));
        assert!(!reg.slot(Overlay::Toast).excluded, "exclusion flag must reset on reclaim");
        assert!(!reg.is_attached(Overlay::Toast));
        assert_eq!(reg.rect(Overlay::Toast), None);
        assert!(!reg.slot(Overlay::Toast).idle_since.is_finite());

        // Bar overlay lifecycle through OverlayRegistry::step_bar:
        // 1. No window yet -> requests ensure_window, does not place.
        let no_win = reg.step_bar(true, false);
        assert!(no_win.ensure_window && no_win.place.is_none() && no_win.wake_after.is_some());
        assert!(!reg.is_overlay_shown_or_placed(Overlay::Bar));

        // 2. Registered but unnumbered -> enters `coming`, counts as active for idle reclaim.
        assert_eq!(reg.register_window(Overlay::Bar, FakeHandle(None), Some(now)), None);
        let coming = reg.step_bar(true, false);
        assert!(!coming.ensure_window && coming.place == Some(true) && coming.wake_after.is_some());
        assert!(!reg.bar_is_up(), "not up while unnumbered");
        assert!(reg.is_overlay_shown_or_placed(Overlay::Bar), "bar.coming counts as active/placed for idle reclaim");

        // 3. Pre-allocated numbered bar takes exclusion once on attach; subsequent step_bar never re-emits it.
        let old_bar = reg.register_window(Overlay::Bar, FakeHandle(Some(303)), Some(now));
        assert_eq!(old_bar, Some(FakeHandle(None)));
        assert!(!reg.slot(Overlay::Bar).excluded);
        assert!(!reg.claim_attach_exclusion(Overlay::Bar, false), "lazy bar waits for step_bar");
        assert!(!reg.slot(Overlay::Bar).excluded);
        assert!(reg.claim_attach_exclusion(Overlay::Bar, true), "pre-allocated bar excludes on take");
        assert!(reg.slot(Overlay::Bar).excluded);
        let after_take = reg.step_bar(true, false);
        assert_eq!(after_take.exclude_from_parent, None, "step_bar does not re-emit ExcludeFromParent after attach");
        assert_eq!(after_take.place, Some(true));
        assert!(reg.bar_is_up());
        assert_eq!(reg.step_bar(true, false).place, None, "steady open bar does not re-place");
        assert_eq!(reg.step_bar(true, true).place, Some(true), "refocus re-places an already-up bar");
        reg.set_bar_over([0.0, 0.0, 1320.0, 860.0]);
        assert!(!reg.bar_outgrown([0.0, 0.0, 1320.0, 860.0]));
        assert!(reg.bar_outgrown([0.0, 0.0, 2560.0, 1080.0]));
        assert!(reg.is_overlay_shown_or_placed(Overlay::Bar));

        // 4. Closing bar hides it and marks it inactive.
        assert_eq!(reg.step_bar(false, false).place, Some(false));
        assert!(!reg.bar_is_up() && !reg.is_overlay_shown_or_placed(Overlay::Bar));

        // 5. Reclaim resets bar state and slot exclusion together.
        let bar_closed = reg.reclaim(Overlay::Bar);
        assert_eq!(bar_closed, Some(FakeHandle(Some(303))));
        assert_eq!(reg.bar, BarOverlayState::default(), "reclaiming Bar resets BarOverlayState");
        assert!(!reg.slot(Overlay::Bar).excluded);

        // 6. Fresh lazy bar sends ExcludeFromParent once through step_bar on the single slot.excluded flag.
        reg.register_window(Overlay::Bar, FakeHandle(Some(404)), None);
        let lazy_open = reg.step_bar(true, false);
        assert_eq!(lazy_open.exclude_from_parent, Some(404));
        assert!(reg.slot(Overlay::Bar).excluded);
        assert_eq!(reg.step_bar(true, true).exclude_from_parent, None, "single exclusion per bar window");
    }

    #[test]
    fn registry_setters_enforce_attachment_and_rect_invariants() {
        let mut reg = OverlayRegistry::<FakeHandle>::new();
        let r = [10.0, 20.0, 200.0, 100.0];

        // HUD: attached requires shown, and is_overlay_shown_or_placed follows shown.
        for o in [Overlay::Drag, Overlay::Hover, Overlay::Status] {
            assert!(!reg.is_overlay_shown_or_placed(o));
            reg.set_hud(o, false, true);
            assert!(!reg.is_shown(o) && !reg.is_attached(o), "{o:?}: unshown HUD cannot be attached");
            reg.set_hud(o, true, true);
            assert!(reg.is_shown(o) && reg.is_attached(o) && reg.is_overlay_shown_or_placed(o));
            reg.set_hud(o, false, false);
            assert!(!reg.is_shown(o) && !reg.is_attached(o) && !reg.is_overlay_shown_or_placed(o));
        }

        // ChildPanel: attached requires rect.is_some(); set_panel_unattached clears attached while preserving rect.
        reg.set_panel(Overlay::Toast, None, true);
        assert!(!reg.is_attached(Overlay::Toast), "unplaced panel cannot be attached");
        reg.set_panel(Overlay::Toast, Some(r), true);
        assert!(reg.is_attached(Overlay::Toast) && reg.rect(Overlay::Toast) == Some(r));
        reg.set_panel_unattached(Overlay::Toast);
        assert!(!reg.is_attached(Overlay::Toast), "set_panel_unattached clears attached");
        assert_eq!(reg.rect(Overlay::Toast), Some(r), "set_panel_unattached preserves rect for exit/retry");

        // Clearing rect via set_rect(None) or take_rect() also clears attached.
        reg.set_panel(Overlay::Toast, Some(r), true);
        reg.set_rect(Overlay::Toast, None);
        assert!(!reg.is_attached(Overlay::Toast), "set_rect(None) clears attached");

        reg.set_panel(Overlay::Preview, Some(r), true);
        assert!(reg.is_attached(Overlay::Preview));
        assert_eq!(reg.take_rect(Overlay::Preview), Some(r));
        assert_eq!(reg.rect(Overlay::Preview), None);
        assert!(!reg.is_attached(Overlay::Preview), "take_rect clears attached");

        // Standalone Quick accepts set_rect/take_rect and counts in is_overlay_shown_or_placed.
        assert!(!reg.is_overlay_shown_or_placed(Overlay::Quick));
        reg.set_rect(Overlay::Quick, Some(r));
        assert!(reg.is_overlay_shown_or_placed(Overlay::Quick));
        assert_eq!(reg.take_rect(Overlay::Quick), Some(r));
        assert!(!reg.is_overlay_shown_or_placed(Overlay::Quick));
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "set_hud called on non-HUD overlay")]
    fn set_hud_panics_on_wrong_overlay_kind_in_debug() {
        let mut reg = OverlayRegistry::<FakeHandle>::new();
        reg.set_hud(Overlay::Quick, true, true);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "set_panel called on non-panel overlay")]
    fn set_panel_panics_on_wrong_overlay_kind_in_debug() {
        let mut reg = OverlayRegistry::<FakeHandle>::new();
        reg.set_panel(Overlay::Drag, Some([0.0; 4]), true);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "set_panel_unattached called on non-panel overlay")]
    fn set_panel_unattached_panics_on_wrong_overlay_kind_in_debug() {
        let mut reg = OverlayRegistry::<FakeHandle>::new();
        reg.set_panel_unattached(Overlay::Quick);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "set_rect called on non-rect overlay")]
    fn set_rect_panics_on_wrong_overlay_kind_in_debug() {
        let mut reg = OverlayRegistry::<FakeHandle>::new();
        reg.set_rect(Overlay::Bar, Some([0.0; 4]));
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "take_rect called on non-rect overlay")]
    fn take_rect_panics_on_wrong_overlay_kind_in_debug() {
        let mut reg = OverlayRegistry::<FakeHandle>::new();
        let _ = reg.take_rect(Overlay::Hover);
    }

    #[test]
    fn registry_mark_all_child_unattached_preserves_overlay_distinctions() {
        let mut reg = OverlayRegistry::<FakeHandle>::new();
        let r = [10.0, 20.0, 200.0, 100.0];

        // Configure every overlay as shown/placed and attached.
        reg.register_window(Overlay::Bar, FakeHandle(Some(1)), None);
        reg.step_bar(true, false);
        reg.set_bar_over(r);
        for o in [Overlay::Drag, Overlay::Hover, Overlay::Status] {
            reg.set_hud(o, true, true);
        }
        for o in [Overlay::Toast, Overlay::Peek, Overlay::NavHistory, Overlay::Agent, Overlay::Report, Overlay::Preview] {
            reg.set_panel(o, Some(r), true);
        }
        reg.set_rect(Overlay::Quick, Some(r));

        reg.mark_all_child_unattached();

        // Full-window HUDs: keep `shown = true`, clear `attached = false`.
        for o in [Overlay::Drag, Overlay::Hover, Overlay::Status] {
            assert!(reg.is_shown(o), "{o:?}: shown must stay true");
            assert!(!reg.is_attached(o), "{o:?}: attached must clear");
        }
        // Positioned panels (all six, including Preview): keep `rect`, clear `attached = false`.
        for o in [Overlay::Toast, Overlay::Peek, Overlay::Preview, Overlay::NavHistory, Overlay::Agent, Overlay::Report] {
            assert_eq!(reg.rect(o), Some(r), "{o:?}: rect must stay intact");
            assert!(!reg.is_attached(o), "{o:?}: attached must clear");
        }
        // Standalone Quick and shared Bar are untouched by child unattachment.
        assert_eq!(reg.rect(Overlay::Quick), Some(r), "Quick standalone rect stays intact");
        assert!(reg.bar_is_up() && !reg.bar_outgrown(r), "Bar is managed separately via bar_on_top");

        // Single-overlay mark_child_unattached touches only the named overlay.
        reg.set_panel(Overlay::Toast, Some(r), true);
        reg.set_panel(Overlay::Peek, Some(r), true);
        reg.mark_child_unattached(Overlay::Bar);
        reg.mark_child_unattached(Overlay::Quick);
        reg.mark_child_unattached(Overlay::Toast);
        assert!(!reg.is_attached(Overlay::Toast));
        assert!(reg.is_attached(Overlay::Peek), "other child overlays stay attached");
    }

    #[test]
    fn registry_idle_reclaim_tracks_deadlines_and_resets_on_activity() {
        let mut reg = OverlayRegistry::<FakeHandle>::new();
        // Unallocated slot: never schedules wake or reclaims.
        assert_eq!(reg.step_idle_reclaim(Overlay::Peek, false, 10.0, 60.0), IdleAction::Keep { wake_at: None });

        // Register window and keep it active: clears idle_since and schedules no wake.
        reg.register_window(Overlay::Peek, FakeHandle(Some(77)), None);
        assert_eq!(reg.step_idle_reclaim(Overlay::Peek, true, 10.0, 60.0), IdleAction::Keep { wake_at: None });
        assert!(!reg.slot(Overlay::Peek).idle_since.is_finite());

        // Becomes inactive at t=10.0 -> arms idle_since=10.0, wake_at=70.0.
        assert_eq!(reg.step_idle_reclaim(Overlay::Peek, false, 10.0, 60.0), IdleAction::Keep { wake_at: Some(70.0) });
        assert_eq!(reg.slot(Overlay::Peek).idle_since, 10.0);

        // Explicit clear_idle cancels the armed deadline so a later inactive check re-arms from the new clock.
        reg.clear_idle(Overlay::Peek);
        assert!(!reg.slot(Overlay::Peek).idle_since.is_finite());
        assert_eq!(reg.step_idle_reclaim(Overlay::Peek, false, 20.0, 60.0), IdleAction::Keep { wake_at: Some(80.0) });

        // Still inactive at t=79.5 -> keeps same deadline 80.0.
        assert_eq!(reg.step_idle_reclaim(Overlay::Peek, false, 79.5, 60.0), IdleAction::Keep { wake_at: Some(80.0) });

        // Becomes active again at t=79.5 -> resets idle_since.
        assert_eq!(reg.step_idle_reclaim(Overlay::Peek, true, 79.5, 60.0), IdleAction::Keep { wake_at: None });
        assert!(!reg.slot(Overlay::Peek).idle_since.is_finite());

        // Inactive at t=100.0 -> deadline 160.0; at t=160.0 -> reclaimed with handle returned!
        assert_eq!(reg.step_idle_reclaim(Overlay::Peek, false, 100.0, 60.0), IdleAction::Keep { wake_at: Some(160.0) });
        assert_eq!(reg.step_idle_reclaim(Overlay::Peek, false, 160.0, 60.0), IdleAction::Reclaim(Some(FakeHandle(Some(77)))));
        assert!(!reg.has_window(Overlay::Peek));
        assert!(!reg.slot(Overlay::Peek).idle_since.is_finite());
    }

    #[test]
    fn registry_shadow_tracking_deduplicates_reshadows_and_expires_after_grace() {
        let mut reg = OverlayRegistry::<FakeHandle>::new();
        reg.register_window(Overlay::Toast, FakeHandle(Some(501)), None);
        reg.register_window(Overlay::Agent, FakeHandle(Some(502)), None);

        // Idle frame: zero callbacks, returns false.
        let mut seen = Vec::new();
        assert!(!reg.step_shadows(0.0, 0.1, |o, n| seen.push((o, n))));
        assert!(seen.is_empty());

        // Scheduling the same overlay twice updates its deadline without duplicating entries.
        reg.schedule_shadow(Overlay::Toast, 1.0);
        reg.schedule_shadow(Overlay::Toast, 1.2);
        reg.schedule_shadow(Overlay::Agent, 1.5);

        // At t=1.25: Toast (1.2 + 0.1 = 1.3) and Agent (1.5 + 0.1 = 1.6) both stay active.
        assert!(reg.step_shadows(1.25, 0.1, |o, n| seen.push((o, n))));
        assert_eq!(seen, vec![(Overlay::Toast, Some(501)), (Overlay::Agent, Some(502))]);

        // At exact boundary t=1.3 (= 1.2 + 0.1): Toast is reshadowed once more then expires (`<` not `<=`),
        // while Agent remains active.
        seen.clear();
        assert!(reg.step_shadows(1.3, 0.1, |o, n| seen.push((o, n))));
        assert_eq!(seen, vec![(Overlay::Toast, Some(501)), (Overlay::Agent, Some(502))]);

        // At exact boundary t=1.6 (= 1.5 + 0.1): only Agent gets reshadowed, then expires -> empty.
        seen.clear();
        assert!(!reg.step_shadows(1.6, 0.1, |o, n| seen.push((o, n))));
        assert_eq!(seen, vec![(Overlay::Agent, Some(502))]);
        assert!(!reg.has_shadows());
    }

    #[test]
    fn registry_handles_unnumbered_windows_hud_reclaim_and_multi_idle() {
        let mut reg = OverlayRegistry::<FakeHandle>::new();
        assert_eq!(reg.reclaim(Overlay::Drag), None, "reclaiming an empty slot is a no-op");

        // Handle registered before OS assigns window number: has_window is true, window_number is None.
        reg.register_window(Overlay::Drag, FakeHandle(None), Some(std::time::Instant::now()));
        assert!(reg.has_window(Overlay::Drag));
        assert_eq!(reg.window_number(Overlay::Drag), None);

        // Shadow step with an unnumbered window passes None cleanly.
        reg.schedule_shadow(Overlay::Drag, 1.0);
        let mut seen = Vec::new();
        assert!(reg.step_shadows(0.5, 0.1, |o, n| seen.push((o, n))));
        assert_eq!(seen, vec![(Overlay::Drag, None)]);

        // Reclaiming a full-window HUD clears shown, attached, excluded, window, open_started, shadows.
        reg.set_hud(Overlay::Drag, true, true);
        assert!(reg.claim_attach_exclusion(Overlay::Drag, false));
        assert_eq!(reg.reclaim(Overlay::Drag), Some(FakeHandle(None)));
        assert!(!reg.has_window(Overlay::Drag));
        assert!(!reg.is_shown(Overlay::Drag));
        assert!(!reg.is_attached(Overlay::Drag));
        assert!(!reg.slot(Overlay::Drag).excluded);
        assert!(reg.take_open_started(Overlay::Drag).is_none());
        assert!(!reg.has_shadows());

        // Independent idle deadlines across multiple overlays + windows() iteration order.
        reg.register_window(Overlay::Bar, FakeHandle(Some(88)), None);
        reg.register_window(Overlay::Hover, FakeHandle(Some(11)), None);
        reg.register_window(Overlay::Toast, FakeHandle(Some(22)), None);
        let listed: Vec<_> = reg.windows().map(|(o, h)| (o, h.0)).collect();
        assert_eq!(listed, vec![(Overlay::Bar, Some(88)), (Overlay::Hover, Some(11)), (Overlay::Toast, Some(22))]);

        assert_eq!(reg.step_idle_reclaim(Overlay::Hover, false, 10.0, 60.0), IdleAction::Keep { wake_at: Some(70.0) });
        assert_eq!(reg.step_idle_reclaim(Overlay::Toast, false, 25.0, 60.0), IdleAction::Keep { wake_at: Some(85.0) });
        // At t=70.0 Hover reclaims while Toast still waits until 85.0.
        assert_eq!(reg.step_idle_reclaim(Overlay::Hover, false, 70.0, 60.0), IdleAction::Reclaim(Some(FakeHandle(Some(11)))));
        assert_eq!(reg.step_idle_reclaim(Overlay::Toast, false, 70.0, 60.0), IdleAction::Keep { wake_at: Some(85.0) });
    }

    // ---- Headless OverlayPlacer lifecycle tests ------------------------------------------------

    #[derive(Clone, Debug, PartialEq)]
    struct MockHandle {
        number: std::rc::Rc<std::cell::Cell<Option<u32>>>,
        force_place_fail: std::rc::Rc<std::cell::Cell<bool>>,
        places: std::rc::Rc<std::cell::RefCell<Vec<(Option<[f64; 4]>, bool)>>>,
        closes: std::rc::Rc<std::cell::Cell<usize>>,
    }

    impl MockHandle {
        fn new(number: Option<u32>) -> Self {
            Self {
                number: std::rc::Rc::new(std::cell::Cell::new(number)),
                force_place_fail: std::rc::Rc::new(std::cell::Cell::new(false)),
                places: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
                closes: std::rc::Rc::new(std::cell::Cell::new(0)),
            }
        }

        fn set_force_place_fail(&self, fail: bool) {
            self.force_place_fail.set(fail);
        }

        fn set_number(&self, number: Option<u32>) {
            self.number.set(number);
        }

        fn places(&self) -> Vec<(Option<[f64; 4]>, bool)> {
            self.places.borrow().clone()
        }

        fn close_count(&self) -> usize {
            self.closes.get()
        }
    }

    impl OverlayHandle for MockHandle {
        fn window_number(&self) -> Option<u32> {
            self.number.get()
        }

        fn place(&self, rect: Option<[f64; 4]>, raise: bool) -> bool {
            self.places.borrow_mut().push((rect, raise));
            !self.force_place_fail.get() && self.number.get().is_some()
        }

        fn close(&self) {
            self.closes.set(self.closes.get() + 1);
        }
    }

    struct MockPlacer {
        can_open: bool,
        initial_number: Option<u32>,
        next_number: u32,
        opens: Vec<Overlay>,
        places: Vec<(Overlay, Option<[f64; 4]>, bool)>,
        closes: Vec<(Overlay, Option<u32>)>,
        wakes_after: Vec<Duration>,
        wakes_at: Vec<f64>,
        handles: std::collections::HashMap<Overlay, MockHandle>,
    }

    impl MockPlacer {
        fn new(can_open: bool, initial_number: Option<u32>) -> Self {
            Self {
                can_open,
                initial_number,
                next_number: 500,
                opens: Vec::new(),
                places: Vec::new(),
                closes: Vec::new(),
                wakes_after: Vec::new(),
                wakes_at: Vec::new(),
                handles: std::collections::HashMap::new(),
            }
        }

        fn bind_window_number(&mut self, o: Overlay) -> u32 {
            let n = self.next_number;
            self.next_number += 1;
            self.handles.get(&o).expect("opened handle").set_number(Some(n));
            n
        }

        fn handle(&self, o: Overlay) -> &MockHandle {
            self.handles.get(&o).expect("opened handle")
        }

        fn clear_log(&mut self) {
            self.opens.clear();
            self.places.clear();
            self.closes.clear();
            self.wakes_after.clear();
            self.wakes_at.clear();
        }
    }

    impl OverlayPlacer<MockHandle> for MockPlacer {
        fn can_open(&self) -> bool {
            self.can_open
        }

        fn open_window(&mut self, o: Overlay) -> Option<MockHandle> {
            self.opens.push(o);
            let num = self.initial_number.map(|_| {
                let n = self.next_number;
                self.next_number += 1;
                n
            });
            let handle = MockHandle::new(num);
            self.handles.insert(o, handle.clone());
            Some(handle)
        }

        fn place(&mut self, o: Overlay, handle: &MockHandle, rect: Option<[f64; 4]>, raise: bool) -> bool {
            self.places.push((o, rect, raise));
            handle.place(rect, raise)
        }

        fn close(&mut self, o: Overlay, handle: MockHandle) {
            self.closes.push((o, handle.window_number()));
            handle.close();
        }

        fn wake_after(&mut self, delay: Duration) {
            self.wakes_after.push(delay);
        }

        fn wake_at(&mut self, clock: f64) {
            self.wakes_at.push(clock);
        }
    }

    #[test]
    fn placer_ensure_window_respects_can_open_clears_idle_and_opens_once() {
        let mut reg = OverlayRegistry::<MockHandle>::new();
        let mut disabled = MockPlacer::new(false, Some(1));
        assert!(!reg.ensure_window(Overlay::Toast, &mut disabled));
        assert!(!reg.has_window(Overlay::Toast));
        assert!(disabled.opens.is_empty() && disabled.wakes_after.is_empty());

        let mut live = MockPlacer::new(true, None);
        assert!(reg.ensure_window(Overlay::Toast, &mut live));
        assert!(reg.has_window(Overlay::Toast));
        assert_eq!(live.opens, vec![Overlay::Toast]);
        assert_eq!(live.wakes_after, vec![WINDOW_OPEN_WAKE]);

        // Arm idle timer, then call ensure_window again: clears idle and does not reopen or wake.
        live.clear_log();
        assert_eq!(reg.step_idle_reclaim(Overlay::Toast, false, 10.0, 60.0), IdleAction::Keep { wake_at: Some(70.0) });
        assert!(reg.ensure_window(Overlay::Toast, &mut live));
        assert!(!reg.slot(Overlay::Toast).idle_since.is_finite(), "ensure_window clears idle_since");
        assert!(live.opens.is_empty() && live.wakes_after.is_empty());
    }

    #[test]
    fn placer_attach_windows_adopts_preallocated_tracks_latency_and_emits_exclude_and_dress_once() {
        let mut reg = OverlayRegistry::<MockHandle>::new();
        let mut placer = MockPlacer::new(true, None);
        // Lazy overlays: Bar (unnumbered), Hover (unnumbered), Toast (unnumbered), Quick (unnumbered).
        for o in [Overlay::Bar, Overlay::Hover, Overlay::Toast, Overlay::Quick] {
            assert!(reg.ensure_window(o, &mut placer));
        }
        // Pre-allocated numbered Drag window waiting to be adopted.
        let mut preallocated = [const { None }; Overlay::ALL.len()];
        preallocated[Overlay::Drag.index()] = Some(MockHandle::new(Some(900)));

        let mut latencies = Vec::new();
        let effects = reg.attach_windows(
            |o| preallocated[o.index()].take(),
            |o, d| latencies.push((o, d)),
        );
        // Only pre-allocated numbered Drag emitted ExcludeFromParent + DressOverlay; unnumbered lazy windows wait.
        assert_eq!(
            effects,
            vec![AttachEffect {
                overlay: Overlay::Drag,
                window_number: 900,
                dress_overlay: true,
            }]
        );
        assert!(latencies.is_empty());

        // Bind OS window numbers on the 4 lazy windows.
        let n_bar = placer.bind_window_number(Overlay::Bar);
        let n_hover = placer.bind_window_number(Overlay::Hover);
        let n_toast = placer.bind_window_number(Overlay::Toast);
        let n_quick = placer.bind_window_number(Overlay::Quick);
        let effects = reg.attach_windows(
            |o| preallocated[o.index()].take(),
            |o, d| latencies.push((o, d)),
        );
        // All 4 lazy windows record open latency once; lazy Bar waits for step_bar for exclusion;
        // Hover/Toast get ExcludeFromParent + DressOverlay; standalone Quick gets ExcludeFromParent only.
        let latency_overlays: Vec<Overlay> = latencies.iter().map(|(o, _)| *o).collect();
        assert_eq!(latency_overlays, vec![Overlay::Bar, Overlay::Hover, Overlay::Toast, Overlay::Quick]);
        assert_eq!(
            effects,
            vec![
                AttachEffect { overlay: Overlay::Hover, window_number: n_hover, dress_overlay: true },
                AttachEffect { overlay: Overlay::Toast, window_number: n_toast, dress_overlay: true },
                AttachEffect { overlay: Overlay::Quick, window_number: n_quick, dress_overlay: false },
            ]
        );
        assert_eq!(reg.step_bar(true, false).exclude_from_parent, Some(n_bar));

        // Second attach pass is a complete no-op: no duplicate exclusions, no duplicate latencies.
        latencies.clear();
        let effects = reg.attach_windows(
            |o| preallocated[o.index()].take(),
            |o, d| latencies.push((o, d)),
        );
        assert!(latencies.is_empty() && effects.is_empty());

        // Pre-allocated numbered Bar claims exclusion on take with dress_overlay == false.
        let _ = reg.reclaim(Overlay::Bar);
        preallocated[Overlay::Bar.index()] = Some(MockHandle::new(Some(901)));
        let effects = reg.attach_windows(
            |o| preallocated[o.index()].take(),
            |o, d| latencies.push((o, d)),
        );
        assert_eq!(
            effects,
            vec![AttachEffect {
                overlay: Overlay::Bar,
                window_number: 901,
                dress_overlay: false,
            }]
        );
        assert_eq!(reg.step_bar(true, false).exclude_from_parent, None);
    }

    #[test]
    fn placer_step_hud_lifecycle_prewarm_deferred_number_reraise_hide_and_zero_idle_work() {
        let mut reg = OverlayRegistry::<MockHandle>::new();
        let mut placer = MockPlacer::new(true, None);
        let whole = [0.0, 0.0, 1320.0, 860.0];
        let mut whole_calls = 0usize;

        // 1. Steady hidden idle frame: zero opens, zero places, zero whole() probes, zero wakes.
        let s0 = reg.step_hud(Overlay::Drag, HudPresentation::visible(false), || { whole_calls += 1; whole }, &mut placer);
        assert_eq!(s0, HudStep { placed_step: false, shown: false, attached: false, waiting_for_window: false });
        assert_eq!(whole_calls, 0);
        assert!(placer.opens.is_empty() && placer.places.is_empty() && placer.wakes_after.is_empty());

        // 2. Drag prewarm opens the window without placing or showing it yet.
        let s1 = reg.step_hud(Overlay::Drag, HudPresentation::with_prewarm(false, true), || { whole_calls += 1; whole }, &mut placer);
        assert!(!s1.placed_step && !s1.shown && !s1.attached);
        assert_eq!(placer.opens, vec![Overlay::Drag]);
        assert!(placer.places.is_empty());
        assert_eq!(whole_calls, 0);

        // 3. Drag becomes visible while window_number is still None -> calls place, sets waiting_for_window, schedules 8ms retry.
        placer.clear_log();
        let s2 = reg.step_hud(Overlay::Drag, HudPresentation::with_prewarm(true, true), || { whole_calls += 1; whole }, &mut placer);
        assert_eq!(s2, HudStep { placed_step: true, shown: true, attached: false, waiting_for_window: true });
        assert_eq!(placer.places, vec![(Overlay::Drag, Some(whole), true)]);
        assert_eq!(placer.wakes_after, vec![WINDOW_READY_RETRY]);
        assert_eq!(whole_calls, 1);

        // 4. Native window_number binds -> retry attaches cleanly with no further retry wake.
        placer.bind_window_number(Overlay::Drag);
        placer.clear_log();
        let s3 = reg.step_hud(Overlay::Drag, HudPresentation::with_prewarm(true, true), || { whole_calls += 1; whole }, &mut placer);
        assert_eq!(s3, HudStep { placed_step: true, shown: true, attached: true, waiting_for_window: false });
        assert_eq!(placer.places, vec![(Overlay::Drag, Some(whole), true)]);
        assert!(placer.wakes_after.is_empty());

        // 5. Steady visible+attached frame -> zero place calls, zero whole() probes, zero wakes.
        placer.clear_log();
        let before_whole = whole_calls;
        let s4 = reg.step_hud(Overlay::Drag, HudPresentation::with_prewarm(true, true), || { whole_calls += 1; whole }, &mut placer);
        assert_eq!(s4, HudStep { placed_step: false, shown: true, attached: true, waiting_for_window: false });
        assert!(placer.places.is_empty() && placer.wakes_after.is_empty());
        assert_eq!(whole_calls, before_whole);

        // 6. Page switch marks child HUD unattached -> next step_hud re-raises over the new page.
        reg.mark_all_child_unattached();
        assert!(reg.is_shown(Overlay::Drag) && !reg.is_attached(Overlay::Drag));
        let s5 = reg.step_hud(Overlay::Drag, HudPresentation::visible(true), || { whole_calls += 1; whole }, &mut placer);
        assert_eq!(s5, HudStep { placed_step: true, shown: true, attached: true, waiting_for_window: false });
        assert_eq!(placer.places, vec![(Overlay::Drag, Some(whole), true)]);

        // 7. Hide -> calls place(None, false), then subsequent hidden frame does zero work.
        placer.clear_log();
        let s6 = reg.step_hud(Overlay::Drag, HudPresentation::visible(false), || { whole_calls += 1; whole }, &mut placer);
        assert_eq!(s6, HudStep { placed_step: true, shown: false, attached: false, waiting_for_window: false });
        assert_eq!(placer.places, vec![(Overlay::Drag, None, false)]);
        placer.clear_log();
        let s7 = reg.step_hud(Overlay::Drag, HudPresentation::visible(false), || { whole_calls += 1; whole }, &mut placer);
        assert!(!s7.placed_step && placer.places.is_empty());

        // 8. Headless (can_open == false, no handle) never schedules retry wakes or calls whole(),
        //    and steady visible headless frames do zero work (`placed_step == false`).
        let mut headless = MockPlacer::new(false, None);
        let mut headless_whole = 0usize;
        let sh = reg.step_hud(Overlay::Hover, HudPresentation::visible(true), || { headless_whole += 1; whole }, &mut headless);
        assert_eq!(sh, HudStep { placed_step: true, shown: true, attached: false, waiting_for_window: false });
        assert_eq!(headless_whole, 0);
        assert!(headless.wakes_after.is_empty() && headless.places.is_empty());
        let sh_steady = reg.step_hud(Overlay::Hover, HudPresentation::visible(true), || { headless_whole += 1; whole }, &mut headless);
        assert_eq!(sh_steady, HudStep { placed_step: false, shown: true, attached: false, waiting_for_window: false });
        assert_eq!(headless_whole, 0);
        // Once a native handle arrives later (e.g., pre-allocated window adopted), step_hud attaches it.
        reg.register_window(Overlay::Hover, MockHandle::new(Some(777)), None);
        reg.set_hud(Overlay::Hover, true, false);
        let sh_adopt = reg.step_hud(Overlay::Hover, HudPresentation::visible(true), || { headless_whole += 1; whole }, &mut headless);
        assert_eq!(sh_adopt, HudStep { placed_step: true, shown: true, attached: true, waiting_for_window: false });
        assert_eq!(headless_whole, 1);

        // 9. Cancelling a HUD while still waiting for window_number orders it hidden with raise=false.
        let mut unnum = MockPlacer::new(true, None);
        let mut reg_unnum = OverlayRegistry::<MockHandle>::new();
        let u1 = reg_unnum.step_hud(Overlay::Status, HudPresentation::visible(true), || whole, &mut unnum);
        assert!(u1.waiting_for_window && u1.shown && !u1.attached);
        unnum.clear_log();
        let u2 = reg_unnum.step_hud(Overlay::Status, HudPresentation::visible(false), || whole, &mut unnum);
        assert_eq!(u2, HudStep { placed_step: true, shown: false, attached: false, waiting_for_window: false });
        assert_eq!(unnum.places, vec![(Overlay::Status, None, false)]);
    }

    #[test]
    fn placer_step_panel_lifecycle_deferred_number_move_reraise_mid_open_cancel_and_zero_idle_work() {
        let mut reg = OverlayRegistry::<MockHandle>::new();
        let mut placer = MockPlacer::new(true, None);
        let r1 = [100.0, 200.0, 320.0, 140.0];
        let r2 = [140.0, 220.0, 320.0, 140.0];

        // 1. Steady hidden idle frame -> zero opens, zero places, zero wakes.
        let s0 = reg.step_panel(Overlay::NavHistory, PanelPresentation::plain(None), 1.0, &mut placer);
        assert_eq!(s0, PanelStep::default());
        assert!(placer.opens.is_empty() && placer.places.is_empty() && placer.wakes_after.is_empty());

        // 2. Show while window_number is None -> opens window, attempts place, marks pending_show, schedules 8ms retry.
        let s1 = reg.step_panel(Overlay::NavHistory, PanelPresentation::plain(Some(r1)), 1.0, &mut placer);
        assert_eq!(
            s1,
            PanelStep {
                placed_step: true,
                rect_changed: false,
                raised: true,
                attached: false,
                window_number: None,
                waiting_for_window: true,
            }
        );
        assert_eq!(placer.opens, vec![Overlay::NavHistory]);
        assert_eq!(placer.places, vec![(Overlay::NavHistory, Some(r1), true)]);
        assert_eq!(placer.wakes_after, vec![WINDOW_OPEN_WAKE, WINDOW_READY_RETRY]);
        assert!(reg.is_overlay_shown_or_placed(Overlay::NavHistory), "pending_show counts as active for idle reclaim");
        assert!(reg.is_pending_show(Overlay::NavHistory));

        // 3. Cancel before window_number binds -> must still issue place(None, false) so the materializing window hides!
        placer.clear_log();
        let s_cancel = reg.step_panel(Overlay::NavHistory, PanelPresentation::plain(None), 1.01, &mut placer);
        assert!(s_cancel.placed_step && !s_cancel.attached && !s_cancel.waiting_for_window);
        assert_eq!(placer.places, vec![(Overlay::NavHistory, None, false)]);
        assert!(!reg.is_overlay_shown_or_placed(Overlay::NavHistory));

        // Subsequent idle frame after cancel -> zero work.
        placer.clear_log();
        let s_idle = reg.step_panel(Overlay::NavHistory, PanelPresentation::plain(None), 1.02, &mut placer);
        assert!(!s_idle.placed_step && placer.places.is_empty() && placer.wakes_after.is_empty());

        // 4. Show again, bind OS window number -> attaches with raised=true, rect_changed=true.
        let n = placer.bind_window_number(Overlay::NavHistory);
        let s2 = reg.step_panel(Overlay::NavHistory, PanelPresentation::plain(Some(r1)), 2.0, &mut placer);
        assert_eq!(
            s2,
            PanelStep {
                placed_step: true,
                rect_changed: true,
                raised: true,
                attached: true,
                window_number: Some(n),
                waiting_for_window: false,
            }
        );
        assert_eq!(placer.places, vec![(Overlay::NavHistory, Some(r1), true)]);

        // 5. Steady frame at r1 -> zero place calls, zero wakes, rect_changed=false.
        placer.clear_log();
        let s3 = reg.step_panel(Overlay::NavHistory, PanelPresentation::plain(Some(r1)), 2.1, &mut placer);
        assert_eq!(
            s3,
            PanelStep {
                placed_step: false,
                rect_changed: false,
                raised: false,
                attached: true,
                window_number: Some(n),
                waiting_for_window: false,
            }
        );
        assert!(placer.places.is_empty() && placer.wakes_after.is_empty());

        // 6. Move to r2 while attached -> places without re-raising (raise=false), rect_changed=true.
        let s4 = reg.step_panel(Overlay::NavHistory, PanelPresentation::plain(Some(r2)), 2.2, &mut placer);
        assert!(s4.placed_step && s4.rect_changed && !s4.raised && s4.attached);
        assert_eq!(placer.places, vec![(Overlay::NavHistory, Some(r2), false)]);

        // 7. Page switch unattaches panel while keeping r2 -> next step_panel re-raises (raise=true, rect_changed=false).
        reg.mark_all_child_unattached();
        assert_eq!(reg.rect(Overlay::NavHistory), Some(r2));
        assert!(!reg.is_attached(Overlay::NavHistory));
        placer.clear_log();
        let s5 = reg.step_panel(Overlay::NavHistory, PanelPresentation::plain(Some(r2)), 2.3, &mut placer);
        assert!(s5.placed_step && !s5.rect_changed && s5.raised && s5.attached);
        assert_eq!(placer.places, vec![(Overlay::NavHistory, Some(r2), true)]);

        // 8. Hide -> places None with raise=false, rect_changed=true.
        placer.clear_log();
        let s6 = reg.step_panel(Overlay::NavHistory, PanelPresentation::plain(None), 2.4, &mut placer);
        assert!(s6.placed_step && s6.rect_changed && !s6.attached);
        assert_eq!(placer.places, vec![(Overlay::NavHistory, None, false)]);
        assert_eq!(reg.rect(Overlay::NavHistory), None);
    }

    #[test]
    fn placer_preview_hide_panel_after_mark_unattached_still_hides_window() {
        let mut reg = OverlayRegistry::<MockHandle>::new();
        let mut placer = MockPlacer::new(true, Some(1));
        let area = [252.0, 10.0, 1058.0, 840.0];

        // Open and attach Overlay::Preview via unified step_panel.
        let step = reg.step_panel(Overlay::Preview, PanelPresentation::plain(Some(area)), 1.0, &mut placer);
        assert!(step.placed_step && step.attached && step.raised);
        assert_eq!(reg.rect(Overlay::Preview), Some(area));

        // Simulate page switch / display resync calling mark_all_child_unattached().
        reg.mark_all_child_unattached();
        assert_eq!(reg.rect(Overlay::Preview), Some(area), "Preview must keep its rect on unattach");
        assert!(!reg.is_attached(Overlay::Preview));

        // Quiet dismissal (close_link_preview_quiet -> hide_panel) MUST still order out the native window!
        let places_before = placer.handle(Overlay::Preview).places().len();
        assert!(reg.hide_panel(Overlay::Preview), "hide_panel must detect visible unattached Preview");
        let after = placer.handle(Overlay::Preview).places();
        assert_eq!(after.len(), places_before + 1);
        assert_eq!(after.last(), Some(&(None, false)), "hide_panel must call place(None, false)");
        assert_eq!(reg.rect(Overlay::Preview), None);
        assert!(!reg.is_attached(Overlay::Preview));

        // Second hide_panel is a no-op (zero extra place calls).
        assert!(!reg.hide_panel(Overlay::Preview));
        assert_eq!(placer.handle(Overlay::Preview).places().len(), places_before + 1);

        // Also test hide_panel while Preview is still waiting for window_number (pending_show == true).
        let mut unnumbered = MockPlacer::new(true, None);
        let mut reg2 = OverlayRegistry::<MockHandle>::new();
        let pending = reg2.step_panel(Overlay::Preview, PanelPresentation::plain(Some(area)), 1.0, &mut unnumbered);
        assert!(pending.waiting_for_window && reg2.rect(Overlay::Preview).is_none());
        assert!(reg2.hide_panel(Overlay::Preview), "hide_panel must cancel pending_show window");
        assert_eq!(unnumbered.handle(Overlay::Preview).places().last(), Some(&(None, false)));
        assert!(!reg2.is_overlay_shown_or_placed(Overlay::Preview));
    }

    #[test]
    fn placer_panel_exit_fade_reduced_motion_and_shadow_scheduling() {
        let mut reg = OverlayRegistry::<MockHandle>::new();
        let mut placer = MockPlacer::new(true, Some(1));
        let r = [500.0, 790.0, 260.0, 40.0];

        // 1. Show Toast with 220ms exit-fade and 220ms shadow window.
        let s1 = reg.step_panel(
            Overlay::Toast,
            PanelPresentation { rect: Some(r), exit_secs: Some(0.22), shadow_secs: Some(0.22), shadow_until: None },
            10.0,
            &mut placer,
        );
        assert!(s1.attached && s1.rect_changed);
        assert!(reg.has_shadows());

        // 2. Toast clears at t=10.0: stays mounted at r until 10.22, schedules wake (220ms) and shadow.
        placer.clear_log();
        let s2 = reg.step_panel(
            Overlay::Toast,
            PanelPresentation { rect: None, exit_secs: Some(0.22), shadow_secs: Some(0.22), shadow_until: None },
            10.0,
            &mut placer,
        );
        assert!(!s2.placed_step && s2.attached, "panel stays mounted during exit-fade keep-alive");
        assert_eq!(reg.rect(Overlay::Toast), Some(r));
        assert!(placer.places.is_empty());
        assert_eq!(placer.wakes_after.len(), 1);
        assert!(
            (Duration::from_millis(220)..=Duration::from_millis(221)).contains(&placer.wakes_after[0]),
            "exit wake should cover 220ms: {:?}",
            placer.wakes_after[0]
        );

        // 3. Mid-exit at t=10.10: still mounted, wakes in 120ms.
        placer.clear_log();
        let s3 = reg.step_panel(
            Overlay::Toast,
            PanelPresentation { rect: None, exit_secs: Some(0.22), shadow_secs: Some(0.22), shadow_until: None },
            10.10,
            &mut placer,
        );
        assert!(!s3.placed_step && reg.rect(Overlay::Toast) == Some(r));
        assert_eq!(placer.wakes_after.len(), 1);
        assert!(
            (Duration::from_millis(120)..=Duration::from_millis(121)).contains(&placer.wakes_after[0]),
            "mid-exit wake should cover remaining 120ms: {:?}",
            placer.wakes_after[0]
        );

        // 4. Re-appearing at t=10.15 cancels exit_until cleanly without hiding.
        placer.clear_log();
        let s4 = reg.step_panel(
            Overlay::Toast,
            PanelPresentation { rect: Some(r), exit_secs: Some(0.22), shadow_secs: Some(0.22), shadow_until: None },
            10.15,
            &mut placer,
        );
        assert!(!s4.placed_step && placer.wakes_after.is_empty() && reg.slot(Overlay::Toast).exit_until.is_none());

        // 5. Clear at t=20.0, then reach deadline t=20.22 -> hides panel cleanly!
        let _ = reg.step_panel(
            Overlay::Toast,
            PanelPresentation { rect: None, exit_secs: Some(0.22), shadow_secs: Some(0.22), shadow_until: None },
            20.0,
            &mut placer,
        );
        placer.clear_log();
        let s5 = reg.step_panel(
            Overlay::Toast,
            PanelPresentation { rect: None, exit_secs: Some(0.22), shadow_secs: Some(0.22), shadow_until: None },
            20.22,
            &mut placer,
        );
        assert!(s5.placed_step && s5.rect_changed && !s5.attached);
        assert_eq!(placer.places, vec![(Overlay::Toast, None, false)]);
        assert_eq!(reg.rect(Overlay::Toast), None);
        assert!(reg.slot(Overlay::Toast).exit_until.is_none());

        // 6. Reduced motion turning on mid-exit (exit_secs: None) hides Peek immediately with zero exit wake.
        let pr = [6.0, 38.0, 252.0, 815.0];
        let _ = reg.step_panel(
            Overlay::Peek,
            PanelPresentation { rect: Some(pr), exit_secs: Some(0.26), shadow_secs: Some(0.26), shadow_until: None },
            30.0,
            &mut placer,
        );
        let _ = reg.step_panel(
            Overlay::Peek,
            PanelPresentation { rect: None, exit_secs: Some(0.26), shadow_secs: Some(0.26), shadow_until: None },
            30.0,
            &mut placer,
        );
        assert!(reg.is_exiting(Overlay::Peek));
        placer.clear_log();
        let s_rm = reg.step_panel(
            Overlay::Peek,
            PanelPresentation { rect: None, exit_secs: None, shadow_secs: Some(0.26), shadow_until: None },
            30.05,
            &mut placer,
        );
        assert!(s_rm.placed_step && !s_rm.attached && reg.rect(Overlay::Peek).is_none() && !reg.is_exiting(Overlay::Peek));
        assert_eq!(placer.places, vec![(Overlay::Peek, None, false)]);
        assert!(placer.wakes_after.is_empty());

        // 6b. Degenerate exit_secs (0.0, negative, NaN) never arm exit_until or hang open.
        for bad_secs in [0.0, -0.5, f64::NAN] {
            let _ = reg.step_panel(Overlay::Toast, PanelPresentation::plain(Some(r)), 35.0, &mut placer);
            placer.clear_log();
            let step = reg.step_panel(
                Overlay::Toast,
                PanelPresentation { rect: None, exit_secs: Some(bad_secs), shadow_secs: None, shadow_until: None },
                35.0,
                &mut placer,
            );
            assert!(step.placed_step && !step.attached && reg.rect(Overlay::Toast).is_none() && !reg.is_exiting(Overlay::Toast));
            assert!(placer.wakes_after.is_empty());
        }

        // 7. Explicit shadow_until (Agent growing_until) preserves the longer deadline when combined with shadow_secs.
        let ar = [600.0, 760.0, 420.0, 42.0];
        let _ = reg.step_panel(
            Overlay::Agent,
            PanelPresentation { rect: Some(ar), exit_secs: None, shadow_secs: Some(0.22), shadow_until: Some(41.0) },
            40.0,
            &mut placer,
        );
        let mut reshadowed = Vec::new();
        assert!(reg.step_shadows(40.95, 0.1, |o, _| reshadowed.push(o)), "longer shadow_until (41.0) must stay active past 40.22");
        assert!(reshadowed.contains(&Overlay::Agent));

        // 8. Non-finite shadow deadlines are ignored rather than wedging step_shadows open forever.
        let mut reg_s = OverlayRegistry::<MockHandle>::new();
        reg_s.schedule_shadow(Overlay::Toast, f64::INFINITY);
        reg_s.schedule_shadow(Overlay::Toast, f64::NAN);
        assert!(!reg_s.has_shadows(), "non-finite shadow deadlines must be ignored");

        // 9. Headless (can_open == false, no handle) step_panel does zero work and schedules no shadows.
        let mut headless = MockPlacer::new(false, None);
        let sh = reg_s.step_panel(
            Overlay::Peek,
            PanelPresentation { rect: Some(pr), exit_secs: Some(0.26), shadow_secs: Some(0.26), shadow_until: Some(50.0) },
            45.0,
            &mut headless,
        );
        assert_eq!(sh, PanelStep::default());
        assert!(!reg_s.has_shadows() && headless.places.is_empty() && headless.wakes_after.is_empty());

        // 10. Cancelling a pending_show panel with exit_secs skips exit-fade and hides immediately.
        let mut unnum = MockPlacer::new(true, None);
        let mut reg_u = OverlayRegistry::<MockHandle>::new();
        let p_wait = reg_u.step_panel(
            Overlay::Toast,
            PanelPresentation { rect: Some(r), exit_secs: Some(0.22), shadow_secs: Some(0.22), shadow_until: None },
            1.0,
            &mut unnum,
        );
        assert!(p_wait.waiting_for_window && reg_u.is_pending_show(Overlay::Toast));
        unnum.clear_log();
        let p_cancel = reg_u.step_panel(
            Overlay::Toast,
            PanelPresentation { rect: None, exit_secs: Some(0.22), shadow_secs: Some(0.22), shadow_until: None },
            1.01,
            &mut unnum,
        );
        assert!(p_cancel.placed_step && !p_cancel.attached && !reg_u.is_exiting(Overlay::Toast));
        assert_eq!(unnum.places, vec![(Overlay::Toast, None, false)]);
        assert!(unnum.wakes_after.is_empty(), "never-shown panel must not arm an exit-fade timer");

        // 11. Page switch during exit-fade re-raises the exiting panel, and hide_panel clears pending shadows.
        let mut reg_e = OverlayRegistry::<MockHandle>::new();
        let mut live_e = MockPlacer::new(true, Some(1));
        let _ = reg_e.step_panel(
            Overlay::Toast,
            PanelPresentation { rect: Some(r), exit_secs: Some(0.22), shadow_secs: Some(0.22), shadow_until: None },
            10.0,
            &mut live_e,
        );
        let _ = reg_e.step_panel(
            Overlay::Toast,
            PanelPresentation { rect: None, exit_secs: Some(0.22), shadow_secs: Some(0.22), shadow_until: None },
            10.05,
            &mut live_e,
        );
        assert!(reg_e.is_exiting(Overlay::Toast) && reg_e.has_shadows());
        reg_e.mark_all_child_unattached();
        live_e.clear_log();
        let e_reraise = reg_e.step_panel(
            Overlay::Toast,
            PanelPresentation { rect: None, exit_secs: Some(0.22), shadow_secs: Some(0.22), shadow_until: None },
            10.10,
            &mut live_e,
        );
        assert!(e_reraise.placed_step && e_reraise.raised && e_reraise.attached);
        assert_eq!(live_e.places, vec![(Overlay::Toast, Some(r), true)]);
        assert!(reg_e.hide_panel(Overlay::Toast));
        assert!(!reg_e.has_shadows(), "hide_panel must clear stale pending shadows");
        assert!(!reg_e.is_exiting(Overlay::Toast));
    }

    #[test]
    fn placer_reclaim_idle_closes_handles_schedules_earliest_wake_and_skips_when_disabled() {
        let mut reg = OverlayRegistry::<MockHandle>::new();
        let mut placer = MockPlacer::new(true, Some(1));
        for o in [Overlay::Hover, Overlay::Toast, Overlay::Peek, Overlay::NavHistory] {
            assert!(reg.ensure_window(o, &mut placer));
        }
        // Keep Peek placed on screen.
        let _ = reg.step_panel(Overlay::Peek, PanelPresentation::plain(Some([6.0, 38.0, 252.0, 800.0])), 10.0, &mut placer);

        // At t=10.0: Toast is logically active, Peek is placed, Hover & NavHistory are idle -> both arm 70.0.
        placer.clear_log();
        let r0 = reg.reclaim_idle(|o| o == Overlay::Toast || o == Overlay::NavHistory, 10.0, 60.0, &mut placer);
        assert_eq!(r0, 0);
        assert_eq!(placer.wakes_at, vec![70.0]);
        assert!(placer.closes.is_empty());

        // At t=25.0: NavHistory becomes logically inactive -> arms 85.0, earliest wake remains 70.0.
        placer.clear_log();
        let r1 = reg.reclaim_idle(|o| o == Overlay::Toast, 25.0, 60.0, &mut placer);
        assert_eq!(r1, 0);
        assert_eq!(placer.wakes_at, vec![70.0]);

        // At t=70.0: Hover is reclaimed and closed via placer.close, earliest remaining wake is 85.0 (NavHistory).
        let hover_handle = placer.handle(Overlay::Hover).clone();
        placer.clear_log();
        let r2 = reg.reclaim_idle(|o| o == Overlay::Toast, 70.0, 60.0, &mut placer);
        assert_eq!(r2, 1);
        assert!(!reg.has_window(Overlay::Hover));
        assert_eq!(hover_handle.close_count(), 1);
        assert_eq!(placer.closes.len(), 1);
        assert_eq!(placer.closes[0].0, Overlay::Hover);
        assert_eq!(placer.wakes_at, vec![85.0]);
        assert!(reg.has_window(Overlay::Toast) && reg.has_window(Overlay::Peek) && reg.has_window(Overlay::NavHistory));

        // When can_open is false (headless / inline), reclaim_idle does nothing.
        let mut disabled = MockPlacer::new(false, Some(1));
        assert_eq!(reg.reclaim_idle(|_| false, 1000.0, 60.0, &mut disabled), 0);
        assert!(disabled.wakes_at.is_empty() && disabled.closes.is_empty());
        assert!(reg.has_window(Overlay::NavHistory));
    }

    #[test]
    fn placer_retry_wakes_require_missing_window_number_and_stop_at_cap() {
        let whole = [0.0, 0.0, 1320.0, 860.0];
        let rect = [100.0, 120.0, 300.0, 160.0];

        // 1. A numbered handle whose `place()` fails (e.g., closed/missing parent) MUST NOT spin 8 ms retry wakes.
        let mut reg = OverlayRegistry::<MockHandle>::new();
        let mut placer = MockPlacer::new(true, Some(1));
        assert!(reg.ensure_window(Overlay::Hover, &mut placer));
        assert!(reg.ensure_window(Overlay::Toast, &mut placer));
        placer.handle(Overlay::Hover).set_force_place_fail(true);
        placer.handle(Overlay::Toast).set_force_place_fail(true);
        placer.clear_log();

        let hud = reg.step_hud(Overlay::Hover, HudPresentation::visible(true), || whole, &mut placer);
        assert!(hud.placed_step && !hud.attached && !hud.waiting_for_window);
        let panel = reg.step_panel(Overlay::Toast, PanelPresentation::plain(Some(rect)), 1.0, &mut placer);
        assert!(panel.placed_step && !panel.attached && !panel.waiting_for_window && !reg.is_pending_show(Overlay::Toast));
        assert!(placer.wakes_after.is_empty(), "numbered place failure must not schedule 8ms retry wakes");

        // 2. An unnumbered handle steps down from fast 8 ms wakes to 250 ms slow fallback after
        //    MAX_WINDOW_READY_RETRIES, still attaches if a late window number arrives, and resets
        //    its fast budget after hiding or attaching.
        let mut reg2 = OverlayRegistry::<MockHandle>::new();
        let mut unnum = MockPlacer::new(true, None);
        assert!(reg2.ensure_window(Overlay::Status, &mut unnum));
        assert!(reg2.ensure_window(Overlay::Peek, &mut unnum));
        unnum.clear_log();

        let extra = 5usize;
        for _ in 0..(MAX_WINDOW_READY_RETRIES as usize + extra) {
            let s = reg2.step_hud(Overlay::Status, HudPresentation::visible(true), || whole, &mut unnum);
            assert!(s.waiting_for_window);
        }
        let fast_hud = unnum.wakes_after.iter().filter(|d| **d == WINDOW_READY_RETRY).count();
        let slow_hud = unnum.wakes_after.iter().filter(|d| **d == WINDOW_READY_SLOW_RETRY).count();
        assert_eq!(fast_hud, MAX_WINDOW_READY_RETRIES as usize, "HUD fast wakes must stop at cap");
        assert_eq!(slow_hud, extra, "HUD must step down to slow 250ms fallback after cap");

        // Late window number arriving after the cap still attaches and resets retry count.
        unnum.bind_window_number(Overlay::Status);
        unnum.clear_log();
        let late_hud = reg2.step_hud(Overlay::Status, HudPresentation::visible(true), || whole, &mut unnum);
        assert!(late_hud.attached && !late_hud.waiting_for_window && unnum.wakes_after.is_empty());

        unnum.clear_log();
        for _ in 0..(MAX_WINDOW_READY_RETRIES as usize + extra) {
            let s = reg2.step_panel(Overlay::Peek, PanelPresentation::plain(Some(rect)), 2.0, &mut unnum);
            assert!(s.waiting_for_window);
        }
        let fast_panel = unnum.wakes_after.iter().filter(|d| **d == WINDOW_READY_RETRY).count();
        let slow_panel = unnum.wakes_after.iter().filter(|d| **d == WINDOW_READY_SLOW_RETRY).count();
        assert_eq!(fast_panel, MAX_WINDOW_READY_RETRIES as usize, "panel fast wakes must stop at cap");
        assert_eq!(slow_panel, extra, "panel must step down to slow 250ms fallback after cap");

        // Hiding resets panel retry budget back to fast 8 ms wakes.
        unnum.clear_log();
        let _ = reg2.step_panel(Overlay::Peek, PanelPresentation::plain(None), 2.1, &mut unnum);
        let _ = reg2.step_panel(Overlay::Peek, PanelPresentation::plain(Some(rect)), 2.2, &mut unnum);
        assert_eq!(unnum.wakes_after, vec![WINDOW_READY_RETRY], "hiding resets panel retry budget");

        // Late window number arriving after cap attaches panel cleanly.
        unnum.bind_window_number(Overlay::Peek);
        unnum.clear_log();
        let late_panel = reg2.step_panel(Overlay::Peek, PanelPresentation::plain(Some(rect)), 2.5, &mut unnum);
        assert!(late_panel.attached && !late_panel.waiting_for_window && unnum.wakes_after.is_empty());
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "step_hud called on non-HUD overlay")]
    fn step_hud_panics_on_wrong_overlay_kind_in_debug() {
        let mut reg = OverlayRegistry::<MockHandle>::new();
        let mut placer = MockPlacer::new(true, Some(1));
        let _ = reg.step_hud(Overlay::Toast, HudPresentation::visible(true), || [0.0; 4], &mut placer);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "step_panel called on non-panel overlay")]
    fn step_panel_panics_on_wrong_overlay_kind_in_debug() {
        let mut reg = OverlayRegistry::<MockHandle>::new();
        let mut placer = MockPlacer::new(true, Some(1));
        let _ = reg.step_panel(Overlay::Drag, PanelPresentation::plain(Some([0.0; 4])), 0.0, &mut placer);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "hide_panel called on non-panel overlay")]
    fn hide_panel_panics_on_wrong_overlay_kind_in_debug() {
        let mut reg = OverlayRegistry::<MockHandle>::new();
        let _ = reg.hide_panel(Overlay::Hover);
    }
}
