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

/// Concrete resync actions the macOS engine should execute immediately for visible pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResyncPlan {
    /// Recompute screen rects from parent and sync both CEF bounds and AppKit frame.
    pub reposition: bool,
    /// Ensure child-window attachment (`adopt`) and ordering directly above `parent`.
    pub ensure_z_order: bool,
    /// Nudge Chromium (`was_hidden(0)`, `notify_screen_info_changed`, `was_resized`,
    /// `invalidate(VIEW)`, and immediate pump) so the page paints on frame one.
    pub nudge_compositor: bool,
    /// Schedule one bounded post-transition settle pass (coalesced) in case WindowServer
    /// finishes moving child layers a frame after the Space/display notification.
    pub schedule_settle: bool,
    /// Reposition the extension popover if open.
    pub reposition_popover: bool,
    /// Mark floating overlays dirty so the app re-syncs their positions on the next frame.
    pub mark_overlays_dirty: bool,
}

impl ResyncPlan {
    pub const NONE: Self = Self {
        reposition: false,
        ensure_z_order: false,
        nudge_compositor: false,
        schedule_settle: false,
        reposition_popover: false,
        mark_overlays_dirty: false,
    };

    pub const fn full() -> Self {
        Self {
            reposition: true,
            ensure_z_order: true,
            nudge_compositor: true,
            schedule_settle: true,
            reposition_popover: true,
            mark_overlays_dirty: true,
        }
    }

    pub const fn geometry_only() -> Self {
        Self {
            reposition: true,
            ensure_z_order: true,
            nudge_compositor: false,
            schedule_settle: false,
            reposition_popover: true,
            mark_overlays_dirty: true,
        }
    }

    pub const fn is_empty(self) -> bool {
        !(self.reposition
            || self.ensure_z_order
            || self.nudge_compositor
            || self.schedule_settle
            || self.reposition_popover
            || self.mark_overlays_dirty)
    }

    pub fn merge(&mut self, other: Self) {
        self.reposition |= other.reposition;
        self.ensure_z_order |= other.ensure_z_order;
        self.nudge_compositor |= other.nudge_compositor;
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

/// Returns `true` when the bounded post-transition settle pass finds that WindowServer/AppKit
/// left a visible page detached, hidden, faded, or off-frame, so Chromium needs one more
/// compositor nudge. Returns `false` when the immediate pass already left the page aligned.
pub fn settle_needs_nudge(
    attached: bool,
    visible: bool,
    alpha: f64,
    actual: Option<[f64; 4]>,
    want: [f64; 4],
) -> bool {
    !attached
        || !visible
        || !alpha.is_finite()
        || alpha < 0.99
        || actual.is_none_or(|a| frame_drifted(a, want))
}

/// Pure state machine tracking parent display/Space/fullscreen transitions and deciding
/// when visible Chromium page windows must be resynchronized.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DisplaySyncState {
    last_snapshot: Option<ParentSnapshot>,
    space_gen: u64,
    has_shown_page: bool,
    in_fullscreen_transition: bool,
    deferred_compositor_nudge: bool,
    pending: ResyncPlan,
}

impl DisplaySyncState {
    pub const fn new() -> Self {
        Self {
            last_snapshot: None,
            space_gen: 0,
            has_shown_page: false,
            in_fullscreen_transition: false,
            deferred_compositor_nudge: false,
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
            self.deferred_compositor_nudge = false;
        }
    }

    /// Processes a parent-window or Space notification and returns the immediate [`ResyncPlan`]
    /// to execute now (also merged into `pending` until [`take_pending`] is called).
    pub fn on_trigger(&mut self, trigger: DisplayTrigger, snap: ParentSnapshot) -> ResyncPlan {
        let prev = self.last_snapshot;
        let screen_changed = prev.is_some_and(|p| p.screen_id != snap.screen_id);
        let scale_changed = prev.is_some_and(|p| p.scale_milli != snap.scale_milli);
        let frame_changed = prev.is_some_and(|p| p.frame != snap.frame);
        let was_occluded = prev.is_some_and(|p| p.occluded);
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

        let major_display_event = matches!(
            trigger,
            DisplayTrigger::ScreenChanged
                | DisplayTrigger::BackingPropertiesChanged
                | DisplayTrigger::ActiveSpaceChanged
                | DisplayTrigger::DidEnterFullScreen
                | DisplayTrigger::DidExitFullScreen
        ) || screen_changed
            || scale_changed
            || fullscreen_changed;

        // While the parent window is occluded (e.g. mid-Mission Control or on an inactive Space),
        // defer the compositor nudge until the window becomes visible again.
        if snap.occluded {
            if major_display_event || frame_changed {
                self.deferred_compositor_nudge = true;
            }
            return ResyncPlan::NONE;
        }

        let plan = if major_display_event || was_occluded || self.deferred_compositor_nudge {
            self.deferred_compositor_nudge = false;
            ResyncPlan::full()
        } else {
            match trigger {
                DisplayTrigger::WillEnterFullScreen | DisplayTrigger::WillExitFullScreen => {
                    ResyncPlan::geometry_only()
                }
                DisplayTrigger::MovedOrResized => {
                    if frame_changed || prev.is_none() {
                        ResyncPlan::geometry_only()
                    } else {
                        ResyncPlan::NONE
                    }
                }
                DisplayTrigger::OcclusionChanged => ResyncPlan::NONE,
                DisplayTrigger::ScreenChanged
                | DisplayTrigger::BackingPropertiesChanged
                | DisplayTrigger::ActiveSpaceChanged
                | DisplayTrigger::DidEnterFullScreen
                | DisplayTrigger::DidExitFullScreen => ResyncPlan::full(),
            }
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
    };

    /// Same logical size as Monitor A, different screen_id and origin.
    const MONITOR_B_SAME_SIZE: ParentSnapshot = ParentSnapshot {
        screen_id: 2,
        frame: [1728, 0, 1728, 1117],
        scale_milli: 2000,
        full_screen: true,
        occluded: false,
    };

    /// Different resolution and 1x scale factor.
    const MONITOR_C_1X: ParentSnapshot = ParentSnapshot {
        screen_id: 3,
        frame: [1728, -323, 2560, 1440],
        scale_milli: 1000,
        full_screen: true,
        occluded: false,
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
        assert!(plan.nudge_compositor);
        assert!(plan.ensure_z_order);
        assert!(plan.schedule_settle);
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

        let occluded_b = ParentSnapshot { occluded: true, ..MONITOR_B_SAME_SIZE };
        assert!(s.on_trigger(DisplayTrigger::ScreenChanged, occluded_b).is_empty());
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
    fn same_screen_move_repositions_without_compositor_nudge() {
        let mut s = DisplaySyncState::new();
        s.set_has_shown_page(true);
        let windowed = ParentSnapshot { full_screen: false, ..MONITOR_A };
        let _ = s.on_trigger(DisplayTrigger::MovedOrResized, windowed);
        let _ = s.take_pending();

        let moved = ParentSnapshot { frame: [120, 80, 1280, 800], ..windowed };
        let plan = s.on_trigger(DisplayTrigger::MovedOrResized, moved);
        assert_eq!(plan, ResyncPlan::geometry_only());
        assert!(!plan.nudge_compositor);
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
        };
        let _ = s.on_trigger(DisplayTrigger::MovedOrResized, windowed);
        let _ = s.take_pending();

        let will = s.on_trigger(DisplayTrigger::WillEnterFullScreen, windowed);
        assert!(s.in_fullscreen_transition());
        assert_eq!(will, ResyncPlan::geometry_only());

        // Mid-animation resize frames on the same display reposition without compositor spam.
        let mid = ParentSnapshot { frame: [40, 40, 1500, 960], ..windowed };
        let mid_plan = s.on_trigger(DisplayTrigger::MovedOrResized, mid);
        assert_eq!(mid_plan, ResyncPlan::geometry_only());
        assert!(!mid_plan.nudge_compositor);

        // Fullscreen completes -> full resync + settle.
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
    fn settle_needs_nudge_only_when_window_drifted_or_detached() {
        let want = [1728.0, 0.0, 1728.0, 1117.0];
        assert!(!settle_needs_nudge(true, true, 1.0, Some(want), want));
        assert!(settle_needs_nudge(false, true, 1.0, Some(want), want));
        assert!(settle_needs_nudge(true, false, 1.0, Some(want), want));
        assert!(settle_needs_nudge(true, true, 0.0, Some(want), want));
        assert!(settle_needs_nudge(true, true, 1.0, Some([0.0, 0.0, 1728.0, 1117.0]), want));
        assert!(settle_needs_nudge(true, true, 1.0, None, want));
    }
}
