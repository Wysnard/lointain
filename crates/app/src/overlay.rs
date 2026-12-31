//! Native overlay window registry, lifecycle state, and placement helpers.
//!
//! Lointain renders floating UI above live Chromium page windows using 11 shared Rune windows
//! ([`Overlay`]): one full-window modal host (`Bar`), three full-window click-through HUDs
//! (`Drag`, `Hover`, `Status`), six positioned floating panels (`Toast`, `Peek`, `Preview`,
//! `NavHistory`, `Agent`, `Report`), and one standalone window (`Quick`).
//!
//! [`OverlayRegistry`] is the single source of truth for every overlay's native window handle,
//! exclusion flag, attachment status, last shown/rect state, idle-reclamation timer, lazy-open
//! latency timer, shared bar visibility state, and dynamic shadow resync queue.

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

/// Native handle abstraction for [`OverlayRegistry`], defaulting to [`rune::WindowHandle`] in
/// production so handle lifecycle transitions can be tested headlessly.
pub trait OverlayHandle {
    /// Native OS window number once the underlying window exists.
    fn window_number(&self) -> Option<u32>;
}

impl OverlayHandle for rune::WindowHandle {
    #[inline]
    fn window_number(&self) -> Option<u32> {
        rune::WindowHandle::window_number(self)
    }
}

fn warn_wrong_kind_once(setter: &'static str, o: Overlay) {
    static WARNED: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
    let bit = 1u16 << o.index();
    if (WARNED.fetch_or(bit, std::sync::atomic::Ordering::Relaxed) & bit) == 0 {
        eprintln!("lointain: ignoring {setter} on wrong overlay kind {o:?}");
    }
}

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
    /// Rune clock timestamp when this overlay became hidden (`f64::INFINITY` while active or unallocated).
    idle_since: f64,
    /// Wall-clock start when lazy window creation was requested, cleared once `window_number()` binds.
    open_started: Option<std::time::Instant>,
}

impl<H> Default for OverlaySlot<H> {
    fn default() -> Self {
        Self {
            window: None,
            excluded: false,
            attached: false,
            shown: false,
            rect: None,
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
            OverlayKind::ChildPanel | OverlayKind::Standalone => self.slot(o).rect.is_some(),
        }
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

    /// Marks a single child overlay unattached when it is currently shown or placed, so its next
    /// placement pass re-raises it above newly-ordered sibling page or panel windows.
    /// No-op for [`Overlay::Bar`] (raised via `bar_on_top`) and standalone [`Overlay::Quick`].
    pub fn mark_child_unattached(&mut self, o: Overlay) {
        let slot = self.slot_mut(o);
        match o {
            Overlay::Preview => {
                if slot.rect.is_some() {
                    slot.rect = None;
                }
                slot.attached = false;
            }
            Overlay::Agent | Overlay::Report => {
                slot.attached = false;
            }
            Overlay::Drag | Overlay::Hover | Overlay::Status => {
                if slot.shown {
                    slot.attached = false;
                }
            }
            Overlay::Toast | Overlay::Peek | Overlay::NavHistory => {
                if slot.rect.is_some() {
                    slot.attached = false;
                }
            }
            Overlay::Bar | Overlay::Quick => {}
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
        fx.wake_after = Some(std::time::Duration::from_millis(8));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct FakeHandle(Option<u32>);

    impl OverlayHandle for FakeHandle {
        fn window_number(&self) -> Option<u32> {
            self.0
        }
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
        // Positioned panels (Toast, Peek, NavHistory, Agent, Report): keep `rect`, clear `attached = false`.
        for o in [Overlay::Toast, Overlay::Peek, Overlay::NavHistory, Overlay::Agent, Overlay::Report] {
            assert_eq!(reg.rect(o), Some(r), "{o:?}: rect must stay intact");
            assert!(!reg.is_attached(o), "{o:?}: attached must clear");
        }
        // Preview: clears `rect = None` (and `attached = false`) so place_link_preview re-raises.
        assert_eq!(reg.rect(Overlay::Preview), None, "Preview rect clears on unattach");
        assert!(!reg.is_attached(Overlay::Preview));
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
}
