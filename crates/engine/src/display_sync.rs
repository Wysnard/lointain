//! Pure display, Space, and fullscreen resync state machine for macOS page windows.
//!
//! Chromium pages live in borderless child `CefNSWindow`s attached to Lointain's main window.
//! When the parent window enters/exits native macOS Full Screen, changes monitors (same or
//! different resolution/DPI), changes active Spaces, or returns from Mission Control occlusion,
//! AppKit and Chromium can leave the child window at stale screen bounds, detached/mis-ordered,
//! or stuck in an occluded compositor state for several seconds.
//!
//! This module holds the pure, platform-independent decision logic that translates AppKit /
//! `NSWorkspace` lifecycle notifications into an immediate [`ResyncPlan`] (with zero idle work
//! and without ever touching hidden tabs).

/// Snapshot of the parent browser window's display and visibility state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParentSnapshot {
    /// macOS display ID (`NSScreenNumber`), or `0` when unavailable.
    pub screen_id: u32,
    /// Parent window frame in top-left screen points, rounded to integer points.
    pub frame: [i32; 4],
    /// Backing scale factor in thousandths (e.g. `2000` for 2x Retina, `1000` for 1x).
    pub scale_milli: u32,
    /// Whether the parent window is in native macOS Full Screen.
    pub full_screen: bool,
    /// Whether the parent window is currently occluded (off-Space or obscured).
    pub occluded: bool,
    /// Whether the parent window is on the currently active macOS Space (`NSWindow.isOnActiveSpace`).
    pub on_active_space: bool,
}

/// AppKit / `NSWorkspace` lifecycle event observed on the parent browser window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayTrigger {
    ScreenChanged,
    BackingPropertiesChanged,
    MovedOrResized,
    WillEnterFullScreen,
    DidEnterFullScreen,
    WillExitFullScreen,
    DidExitFullScreen,
    ActiveSpaceChanged,
    OcclusionChanged,
}

/// When macOS's full-screen strip (the title bar it slides down with the menu bar) is hidden, from
/// the same events. It fails open: whatever is not surely full screen has the strip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StripGate {
    hidden: bool,
}

impl StripGate {
    pub const fn new() -> Self {
        Self { hidden: false }
    }

    /// Whether the strip is to be hidden after `trigger`. Entering waits for macOS to be done, as an
    /// entry that fails says nothing. Leaving gives the strip back at once: its buttons are the
    /// window's own, and AppKit carries them back into it.
    pub fn on_trigger(&mut self, trigger: DisplayTrigger) -> bool {
        match trigger {
            DisplayTrigger::DidEnterFullScreen => self.hidden = true,
            DisplayTrigger::WillEnterFullScreen | DisplayTrigger::WillExitFullScreen | DisplayTrigger::DidExitFullScreen => self.hidden = false,
            _ => {}
        }
        self.hidden
    }
}

/// Concrete resync actions the macOS engine should execute immediately for visible pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResyncPlan {
    /// Recompute screen rects from parent and sync CEF bounds + AppKit frame when drifted.
    pub reposition: bool,
    /// Ensure child-window attachment (`adopt`) and visibility if detached or hidden.
    pub ensure_z_order: bool,
    /// Post synthetic `NSWindowDidChangeScreenNotification` on the page window (only on real
    /// display, backing-scale, or fullscreen transitions, never on everyday app switches).
    pub refresh_screen: bool,
    /// Post synthetic `NSWindowDidChangeOcclusionStateNotification`, mark view hierarchy dirty,
    /// and pump CEF so Chromium repaints on frame one.
    pub refresh_occlusion: bool,
    /// Schedule one bounded post-transition settle pass (coalesced) in case WindowServer
    /// finishes moving child layers a frame after a Space/display/fullscreen transition.
    pub schedule_settle: bool,
    /// Reposition the extension popover if open.
    pub reposition_popover: bool,
    /// Mark floating overlays dirty if a page had to be re-ordered above sibling children.
    pub mark_overlays_dirty: bool,
}

impl ResyncPlan {
    pub const NONE: Self = Self {
        reposition: false,
        ensure_z_order: false,
        refresh_screen: false,
        refresh_occlusion: false,
        schedule_settle: false,
        reposition_popover: false,
        mark_overlays_dirty: false,
    };

    /// Full display/scale/fullscreen-completion resync: geometry, attachment, screen + occlusion
    /// refresh, and one bounded 50 ms settle pass.
    pub const fn full() -> Self {
        Self {
            reposition: true,
            ensure_z_order: true,
            refresh_screen: true,
            refresh_occlusion: true,
            schedule_settle: true,
            reposition_popover: true,
            mark_overlays_dirty: true,
        }
    }

    /// Same-screen occlusion/Space return: geometry, attachment, and occlusion refresh only
    /// (no synthetic screen-change notification and no 50 ms settle pass on everyday app switches).
    pub const fn occlusion_return() -> Self {
        Self {
            reposition: true,
            ensure_z_order: true,
            refresh_screen: false,
            refresh_occlusion: true,
            schedule_settle: false,
            reposition_popover: true,
            mark_overlays_dirty: true,
        }
    }

    /// Cheap geometry-only sync (no compositor refresh, no settle pass, no z-order churn).
    pub const fn geometry_only() -> Self {
        Self {
            reposition: true,
            ensure_z_order: false,
            refresh_screen: false,
            refresh_occlusion: false,
            schedule_settle: false,
            reposition_popover: true,
            mark_overlays_dirty: false,
        }
    }

    pub const fn needs_refresh(self) -> bool {
        self.refresh_screen || self.refresh_occlusion
    }

    pub const fn is_empty(self) -> bool {
        !(self.reposition
            || self.ensure_z_order
            || self.refresh_screen
            || self.refresh_occlusion
            || self.schedule_settle
            || self.reposition_popover
            || self.mark_overlays_dirty)
    }

    pub fn merge(&mut self, other: Self) {
        self.reposition |= other.reposition;
        self.ensure_z_order |= other.ensure_z_order;
        self.refresh_screen |= other.refresh_screen;
        self.refresh_occlusion |= other.refresh_occlusion;
        self.schedule_settle |= other.schedule_settle;
        self.reposition_popover |= other.reposition_popover;
        self.mark_overlays_dirty |= other.mark_overlays_dirty;
    }
}

/// Returns `true` when an AppKit window's actual top-left frame has drifted from the target
/// screen rect by more than half a point (or contains non-finite values).
pub fn frame_drifted(actual: [f64; 4], want: [f64; 4]) -> bool {
    actual
        .iter()
        .zip(want.iter())
        .any(|(a, b)| !a.is_finite() || !b.is_finite() || (a - b).abs() > 0.5)
}

/// Pure state machine tracking parent display/Space/fullscreen transitions and deciding
/// when visible Chromium page windows must be resynchronized.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DisplaySyncState {
    last_snapshot: Option<ParentSnapshot>,
    space_gen: u64,
    has_shown_page: bool,
    in_fullscreen_transition: bool,
    deferred_screen_refresh: bool,
    pending: ResyncPlan,
}

impl DisplaySyncState {
    pub const fn new() -> Self {
        Self {
            last_snapshot: None,
            space_gen: 0,
            has_shown_page: false,
            in_fullscreen_transition: false,
            deferred_screen_refresh: false,
            pending: ResyncPlan::NONE,
        }
    }

    pub const fn has_shown_page(&self) -> bool {
        self.has_shown_page
    }

    pub const fn space_gen(&self) -> u64 {
        self.space_gen
    }

    pub const fn in_fullscreen_transition(&self) -> bool {
        self.in_fullscreen_transition
    }

    pub const fn last_snapshot(&self) -> Option<ParentSnapshot> {
        self.last_snapshot
    }

    pub const fn pending(&self) -> ResyncPlan {
        self.pending
    }

    /// Updates whether any Chromium page (normal, split, or HTML5 fullscreen) is currently shown.
    /// When no page is shown, any pending resync work is cleared so hidden tabs are never touched.
    pub fn set_has_shown_page(&mut self, shown: bool) {
        self.has_shown_page = shown;
        if !shown {
            self.pending = ResyncPlan::NONE;
            self.deferred_screen_refresh = false;
        }
    }

    /// Processes a parent-window or Space notification and returns the immediate [`ResyncPlan`]
    /// to execute now (also merged into `pending` until [`take_pending`] is called).
    pub fn on_trigger(&mut self, trigger: DisplayTrigger, snap: ParentSnapshot) -> ResyncPlan {
        let prev = self.last_snapshot;
        let screen_changed = prev.is_some_and(|p| p.screen_id != snap.screen_id);
        let scale_changed = prev.is_some_and(|p| p.scale_milli != snap.scale_milli);
        let frame_changed = prev.is_some_and(|p| p.frame != snap.frame);
        let size_changed = prev.is_some_and(|p| p.frame[2] != snap.frame[2] || p.frame[3] != snap.frame[3]);
        let was_occluded = prev.is_some_and(|p| p.occluded);
        let was_off_space = prev.is_some_and(|p| !p.on_active_space);
        let fullscreen_changed = prev.is_some_and(|p| p.full_screen != snap.full_screen);

        match trigger {
            DisplayTrigger::WillEnterFullScreen | DisplayTrigger::WillExitFullScreen => {
                self.in_fullscreen_transition = true;
            }
            DisplayTrigger::DidEnterFullScreen | DisplayTrigger::DidExitFullScreen => {
                self.in_fullscreen_transition = false;
            }
            DisplayTrigger::ActiveSpaceChanged => {
                self.space_gen = self.space_gen.saturating_add(1);
            }
            _ => {}
        }

        self.last_snapshot = Some(snap);

        if !self.has_shown_page {
            return ResyncPlan::NONE;
        }

        let display_or_scale_changed = matches!(
            trigger,
            DisplayTrigger::ScreenChanged | DisplayTrigger::BackingPropertiesChanged
        ) || screen_changed
            || scale_changed;

        let fullscreen_completed = matches!(
            trigger,
            DisplayTrigger::DidEnterFullScreen | DisplayTrigger::DidExitFullScreen
        );

        let returned_to_view = was_occluded || was_off_space || self.deferred_screen_refresh;

        // While the parent window is occluded or off the active Space (e.g. mid-Mission Control
        // drag to another monitor), snap geometry right away when display/frame changed so the
        // page is already aligned before WindowServer finishes the Space animation, and defer
        // only the Chromium screen/occlusion refresh until the window becomes visible again.
        if snap.occluded || !snap.on_active_space {
            if display_or_scale_changed || fullscreen_completed || fullscreen_changed {
                self.deferred_screen_refresh = true;
            }
            let plan = if display_or_scale_changed || frame_changed {
                ResyncPlan::geometry_only()
            } else {
                ResyncPlan::NONE
            };
            if !plan.is_empty() {
                self.pending.merge(plan);
            }
            return plan;
        }

        // If the window just returned from occlusion or another Space while a fullscreen
        // transition flag was left set (e.g. AppKit failed to enter/exit fullscreen and never
        // posted Did*), clear the stale flag so recovery is never suppressed.
        if returned_to_view && self.in_fullscreen_transition {
            self.in_fullscreen_transition = false;
        }

        // During an in-progress native macOS Full Screen zoom animation (`Will*` .. `Did*`),
        // AppKit fires a burst of Moved/Occlusion/Space/Screen notifications on the same display.
        // Reposition smoothly on resizes without spamming compositor refreshes until
        // `Did*FullScreen` completes (unless the window crossed to another display or scale).
        if self.in_fullscreen_transition && !screen_changed && !scale_changed {
            let plan = if size_changed
                || matches!(
                    trigger,
                    DisplayTrigger::WillEnterFullScreen | DisplayTrigger::WillExitFullScreen
                ) {
                ResyncPlan::geometry_only()
            } else {
                ResyncPlan::NONE
            };
            if !plan.is_empty() {
                self.pending.merge(plan);
            }
            return plan;
        }

        let plan = if display_or_scale_changed
            || fullscreen_completed
            || fullscreen_changed
            || self.deferred_screen_refresh
        {
            self.deferred_screen_refresh = false;
            ResyncPlan::full()
        } else if returned_to_view {
            // Same-screen occlusion/Space return: light occlusion refresh only, no synthetic
            // screen-change notification and no 50 ms settle pass.
            ResyncPlan::occlusion_return()
        } else if matches!(
            trigger,
            DisplayTrigger::WillEnterFullScreen | DisplayTrigger::WillExitFullScreen
        ) {
            ResyncPlan::geometry_only()
        } else if trigger == DisplayTrigger::MovedOrResized && (frame_changed || prev.is_none()) {
            // Cheap frame-drift check on every move/resize (zero pump, zero compositor refresh,
            // zero z-order churn; only touches AppKit if the child window actually drifted).
            ResyncPlan::geometry_only()
        } else {
            ResyncPlan::NONE
        };

        if !plan.is_empty() {
            self.pending.merge(plan);
        }
        plan
    }

    /// Consumes and returns the accumulated pending resync plan.
    pub fn take_pending(&mut self) -> ResyncPlan {
        let out = self.pending;
        self.pending = ResyncPlan::NONE;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR_A: ParentSnapshot = ParentSnapshot {
        screen_id: 1,
        frame: [0, 0, 1728, 1117],
        scale_milli: 2000,
        full_screen: true,
        occluded: false,
        on_active_space: true,
    };

    /// Same logical size as Monitor A, different screen_id and origin.
    const MONITOR_B_SAME_SIZE: ParentSnapshot = ParentSnapshot {
        screen_id: 2,
        frame: [1728, 0, 1728, 1117],
        scale_milli: 2000,
        full_screen: true,
        occluded: false,
        on_active_space: true,
    };

    /// Different resolution and 1x scale factor.
    const MONITOR_C_1X: ParentSnapshot = ParentSnapshot {
        screen_id: 3,
        frame: [1728, -323, 2560, 1440],
        scale_milli: 1000,
        full_screen: true,
        occluded: false,
        on_active_space: true,
    };

    #[test]
    fn hidden_page_never_produces_resync_work() {
        let mut s = DisplaySyncState::new();
        assert!(!s.has_shown_page());
        for trigger in [
            DisplayTrigger::ScreenChanged,
            DisplayTrigger::BackingPropertiesChanged,
            DisplayTrigger::MovedOrResized,
            DisplayTrigger::WillEnterFullScreen,
            DisplayTrigger::DidEnterFullScreen,
            DisplayTrigger::WillExitFullScreen,
            DisplayTrigger::DidExitFullScreen,
            DisplayTrigger::ActiveSpaceChanged,
            DisplayTrigger::OcclusionChanged,
        ] {
            let plan = s.on_trigger(trigger, MONITOR_B_SAME_SIZE);
            assert!(plan.is_empty(), "trigger {trigger:?} must be no-op with no shown page");
            assert!(s.pending().is_empty());
        }
    }

    #[test]
    fn same_size_monitor_switch_forces_full_resync() {
        let mut s = DisplaySyncState::new();
        s.set_has_shown_page(true);
        let _ = s.on_trigger(DisplayTrigger::DidEnterFullScreen, MONITOR_A);
        let _ = s.take_pending();

        // Even if only MovedOrResized arrives when crossing to Monitor B (same logical size),
        // screen_id changed -> full resync including compositor nudge.
        let plan = s.on_trigger(DisplayTrigger::MovedOrResized, MONITOR_B_SAME_SIZE);
        assert_eq!(plan, ResyncPlan::full());
        assert_eq!(s.take_pending(), ResyncPlan::full());
        assert!(s.pending().is_empty());
    }

    #[test]
    fn backing_scale_and_screen_change_force_full_resync() {
        let mut s = DisplaySyncState::new();
        s.set_has_shown_page(true);
        let _ = s.on_trigger(DisplayTrigger::DidEnterFullScreen, MONITOR_A);
        let _ = s.take_pending();

        let plan = s.on_trigger(DisplayTrigger::BackingPropertiesChanged, MONITOR_C_1X);
        assert_eq!(plan, ResyncPlan::full());
        assert!(plan.refresh_screen);
        assert!(plan.refresh_occlusion);
        assert!(plan.ensure_z_order);
        assert!(plan.schedule_settle);
    }

    #[test]
    fn same_screen_scale_change_on_move_forces_full_resync() {
        let mut s = DisplaySyncState::new();
        s.set_has_shown_page(true);
        let _ = s.on_trigger(DisplayTrigger::DidEnterFullScreen, MONITOR_A);
        let _ = s.take_pending();

        let scaled_same_screen = ParentSnapshot { scale_milli: 1000, ..MONITOR_A };
        let plan = s.on_trigger(DisplayTrigger::MovedOrResized, scaled_same_screen);
        assert_eq!(plan, ResyncPlan::full());
    }

    #[test]
    fn mission_control_occluded_switch_fires_full_resync_on_return() {
        let mut s = DisplaySyncState::new();
        s.set_has_shown_page(true);
        let _ = s.on_trigger(DisplayTrigger::DidEnterFullScreen, MONITOR_A);
        let _ = s.take_pending();

        // Window becomes occluded while Mission Control moves it to Monitor B.
        let occluded_a = ParentSnapshot { occluded: true, ..MONITOR_A };
        assert!(s.on_trigger(DisplayTrigger::OcclusionChanged, occluded_a).is_empty());

        // ScreenChanged while occluded repositions immediately (geometry_only) and defers the
        // screen + occlusion refresh until Monitor B becomes visible.
        let occluded_b = ParentSnapshot { occluded: true, ..MONITOR_B_SAME_SIZE };
        assert_eq!(s.on_trigger(DisplayTrigger::ScreenChanged, occluded_b), ResyncPlan::geometry_only());
        assert!(s.on_trigger(DisplayTrigger::ActiveSpaceChanged, occluded_b).is_empty());

        // The instant Monitor B shows the Space, occlusion clears -> full resync!
        let plan = s.on_trigger(DisplayTrigger::OcclusionChanged, MONITOR_B_SAME_SIZE);
        assert_eq!(plan, ResyncPlan::full());
        assert_eq!(s.space_gen(), 1);
    }

    #[test]
    fn duplicate_idle_notifications_produce_zero_work() {
        let mut s = DisplaySyncState::new();
        s.set_has_shown_page(true);
        let _ = s.on_trigger(DisplayTrigger::DidEnterFullScreen, MONITOR_A);
        let _ = s.take_pending();

        assert!(s.on_trigger(DisplayTrigger::MovedOrResized, MONITOR_A).is_empty());
        assert!(s.on_trigger(DisplayTrigger::OcclusionChanged, MONITOR_A).is_empty());
        assert!(s.pending().is_empty());
    }

    #[test]
    fn same_screen_move_and_resize_sync_geometry_without_compositor_refresh() {
        let mut s = DisplaySyncState::new();
        s.set_has_shown_page(true);
        let windowed = ParentSnapshot {
            frame: [100, 80, 1280, 800],
            full_screen: false,
            ..MONITOR_A
        };
        let _ = s.on_trigger(DisplayTrigger::MovedOrResized, windowed);
        let _ = s.take_pending();

        // Same-screen, same-size move: checks/fixes frame drift cheaply without refresh or pump.
        let dragged = ParentSnapshot { frame: [220, 140, 1280, 800], ..windowed };
        let drag_plan = s.on_trigger(DisplayTrigger::MovedOrResized, dragged);
        assert_eq!(drag_plan, ResyncPlan::geometry_only());
        assert!(!drag_plan.needs_refresh());

        // Same-screen resize: repositions without compositor refresh.
        let resized = ParentSnapshot { frame: [220, 140, 1400, 900], ..windowed };
        let plan = s.on_trigger(DisplayTrigger::MovedOrResized, resized);
        assert_eq!(plan, ResyncPlan::geometry_only());
        assert!(!plan.needs_refresh());
    }

    #[test]
    fn failed_fullscreen_transition_never_blocks_space_recovery() {
        let mut s = DisplaySyncState::new();
        s.set_has_shown_page(true);
        let _ = s.on_trigger(DisplayTrigger::DidEnterFullScreen, MONITOR_A);
        let _ = s.take_pending();

        // Simulate WillExitFullScreen with no matching DidExitFullScreen (e.g. failed transition).
        let _ = s.on_trigger(DisplayTrigger::WillExitFullScreen, MONITOR_A);
        assert!(s.in_fullscreen_transition());

        // User switches away to another Space and returns -> must still trigger occlusion recovery.
        let off_space = ParentSnapshot { on_active_space: false, ..MONITOR_A };
        assert!(s.on_trigger(DisplayTrigger::ActiveSpaceChanged, off_space).is_empty());
        let back = s.on_trigger(DisplayTrigger::ActiveSpaceChanged, MONITOR_A);
        assert_eq!(back, ResyncPlan::occlusion_return());
        assert!(!s.in_fullscreen_transition());
    }

    #[test]
    fn hiding_pages_clears_pending_resync() {
        let mut s = DisplaySyncState::new();
        s.set_has_shown_page(true);
        let _ = s.on_trigger(DisplayTrigger::ScreenChanged, MONITOR_B_SAME_SIZE);
        assert!(!s.pending().is_empty());

        s.set_has_shown_page(false);
        assert!(s.pending().is_empty());
    }

    #[test]
    fn frame_drifted_detects_subpixel_and_monitor_offset() {
        assert!(!frame_drifted([100.0, 200.0, 800.0, 600.0], [100.4, 199.6, 800.0, 600.0]));
        assert!(frame_drifted([0.0, 0.0, 1728.0, 1117.0], [1728.0, 0.0, 1728.0, 1117.0]));
        assert!(frame_drifted([f64::NAN, 0.0, 100.0, 100.0], [0.0, 0.0, 100.0, 100.0]));
    }

    #[test]
    fn fullscreen_enter_exit_animation_avoids_mid_animation_compositor_spam() {
        let mut s = DisplaySyncState::new();
        s.set_has_shown_page(true);
        let windowed = ParentSnapshot {
            screen_id: 1,
            frame: [100, 100, 1280, 800],
            scale_milli: 2000,
            full_screen: false,
            occluded: false,
            on_active_space: true,
        };
        let _ = s.on_trigger(DisplayTrigger::MovedOrResized, windowed);
        let _ = s.take_pending();

        let will = s.on_trigger(DisplayTrigger::WillEnterFullScreen, windowed);
        assert!(s.in_fullscreen_transition());
        assert_eq!(will, ResyncPlan::geometry_only());

        // Mid-animation burst on the same display does not spam compositor refreshes.
        let mid = ParentSnapshot { frame: [40, 40, 1500, 960], full_screen: true, ..windowed };
        let mid_plan = s.on_trigger(DisplayTrigger::MovedOrResized, mid);
        assert_eq!(mid_plan, ResyncPlan::geometry_only());
        assert!(!mid_plan.needs_refresh());
        assert!(s.on_trigger(DisplayTrigger::OcclusionChanged, mid).is_empty());
        assert!(s.on_trigger(DisplayTrigger::ActiveSpaceChanged, mid).is_empty());
        assert!(s.on_trigger(DisplayTrigger::ScreenChanged, mid).is_empty());

        // Fullscreen completes -> single full resync + settle.
        let did = s.on_trigger(DisplayTrigger::DidEnterFullScreen, MONITOR_A);
        assert!(!s.in_fullscreen_transition());
        assert_eq!(did, ResyncPlan::full());

        // Exit fullscreen -> tracks transition and full resync on DidExitFullScreen.
        let _ = s.take_pending();
        let _ = s.on_trigger(DisplayTrigger::WillExitFullScreen, MONITOR_A);
        assert!(s.in_fullscreen_transition());
        let exit_plan = s.on_trigger(DisplayTrigger::DidExitFullScreen, windowed);
        assert!(!s.in_fullscreen_transition());
        assert_eq!(exit_plan, ResyncPlan::full());
    }

    #[test]
    fn unrelated_monitor_space_switch_is_noop_while_return_from_other_space_resyncs() {
        let mut s = DisplaySyncState::new();
        s.set_has_shown_page(true);
        let _ = s.on_trigger(DisplayTrigger::DidEnterFullScreen, MONITOR_A);
        let _ = s.take_pending();

        // Space switched on another monitor: parent stays on active Space and unchanged -> no-op.
        assert!(s.on_trigger(DisplayTrigger::ActiveSpaceChanged, MONITOR_A).is_empty());

        // Parent leaves active Space, then returns on the same screen -> light occlusion return
        // (no synthetic screen-change notification or 50 ms settle pass).
        let off_space = ParentSnapshot { on_active_space: false, ..MONITOR_A };
        assert!(s.on_trigger(DisplayTrigger::ActiveSpaceChanged, off_space).is_empty());
        let back = s.on_trigger(DisplayTrigger::ActiveSpaceChanged, MONITOR_A);
        assert_eq!(back, ResyncPlan::occlusion_return());
        assert!(!back.refresh_screen);
        assert!(back.refresh_occlusion);
        assert!(!back.schedule_settle);
    }

    #[test]
    fn mid_animation_monitor_switch_forces_immediate_full_resync() {
        let mut s = DisplaySyncState::new();
        s.set_has_shown_page(true);
        let windowed_a = ParentSnapshot {
            screen_id: 1,
            frame: [100, 100, 1280, 800],
            scale_milli: 2000,
            full_screen: false,
            occluded: false,
            on_active_space: true,
        };
        let _ = s.on_trigger(DisplayTrigger::MovedOrResized, windowed_a);
        let _ = s.take_pending();

        let _ = s.on_trigger(DisplayTrigger::WillEnterFullScreen, windowed_a);
        assert!(s.in_fullscreen_transition());

        // Mid-animation display + backing-scale change (Retina laptop -> 1x/4K external).
        let mid_c = ParentSnapshot { full_screen: false, ..MONITOR_C_1X };
        let plan = s.on_trigger(DisplayTrigger::MovedOrResized, mid_c);
        assert_eq!(plan, ResyncPlan::full());

        let did = s.on_trigger(DisplayTrigger::DidEnterFullScreen, MONITOR_C_1X);
        assert!(!s.in_fullscreen_transition());
        assert_eq!(did, ResyncPlan::full());
    }

    /// Every order of six events AppKit could send: the strip is hidden only from "entered" until
    /// the next word of entering or leaving, so it is always back once full screen ends.
    #[test]
    fn the_strip_is_hidden_only_while_surely_in_full_screen() {
        use DisplayTrigger::*;
        const ALL: [DisplayTrigger; 6] = [WillEnterFullScreen, DidEnterFullScreen, WillExitFullScreen, DidExitFullScreen, MovedOrResized, ActiveSpaceChanged];
        for n in 0..ALL.len().pow(6) {
            let events: Vec<_> = (0..6).map(|i| ALL[n / ALL.len().pow(i) % ALL.len()]).collect();
            let mut gate = StripGate::new();
            for (i, e) in events.iter().enumerate() {
                let hidden = gate.on_trigger(*e);
                let last = events[..=i].iter().rev().find(|e| !matches!(e, MovedOrResized | ActiveSpaceChanged));
                assert_eq!(hidden, last == Some(&DidEnterFullScreen), "{:?}", &events[..=i]);
            }
        }
    }
}
