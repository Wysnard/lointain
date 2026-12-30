//! Action-feedback toast state machine.
//!
//! Single-slot pill for completed actions (auto-dismissing) and failed actions (persistent until
//! dismissed). A brief confirmation never wipes out an unread failure: the failure is held and
//! restored when the confirmation expires or is dismissed.

/// Plain confirmation auto-dismiss duration (4 seconds).
pub const PLAIN_MS: u64 = 4_000;
/// Actionable confirmation (e.g., Undo) auto-dismiss duration (7 seconds).
pub const ACTION_MS: u64 = 7_000;

/// Semantic kind of a toast notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    /// A completed user action (e.g. copied URL, moved tab, ended private session).
    Success,
    /// A neutral informational notice (e.g. startup tip, transparency changed).
    Info,
    /// A failed action or problem that stays visible until dismissed.
    Error,
}

/// Origin of a toast so targeted cleanup (e.g. clean config reload, cancelled drag) only clears
/// matching toasts without touching unrelated errors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastSource {
    #[default]
    General,
    /// Config/keys file load or reload error.
    Config,
    /// Download failure/completion for a specific download id.
    Download(u32),
    /// Tab moved to another space (tied to `State::undo`).
    MoveTab,
    /// Tab-specific failure (e.g. crashed page), cleared when that tab reloads or closes.
    Tab(u64),
    /// First-load macOS Keychain hint, cleared as soon as any page finishes loading.
    Keychain,
    /// An agent's question the person cannot see, by its folder: cleared once it is answered,
    /// seen or gone.
    Question(u64),
    /// A task's answer that arrived out of sight, by its folder: cleared once its row is in view,
    /// read, copied or gone.
    Answer(u64),
}

/// Optional single action button rendered inside the toast pill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToastAction {
    /// Undo the last tab move to another space.
    Undo,
    /// Retry a failed download by its download id.
    RetryDownload(u32),
    /// Reveal a completed download in Finder.
    RevealDownload(u32),
    /// Reload a specific crashed tab by its tab key.
    ReloadPage(u64),
    /// Open Lointain's config folder/file to inspect a config/keys error.
    OpenConfig,
    /// Open Settings (General) — e.g. from the 15+ awake-tabs memory hint.
    OpenSettings,
    /// Open `url` as a tab of Space `space` (by id), where the site is signed in (the
    /// cross-Space sign-in hint).
    OpenInSpace { space: u64, url: String },
    /// Go to the question waiting on an agent's folder, with the sidebar's keys on its answers.
    ShowQuestion(u64),
    /// Open the whole answer of the task on an agent's folder.
    ReadAnswer(u64),
    /// Copy the answer of the task on an agent's folder, when the notice already shows it all.
    CopyAnswer(u64),
    /// Make this agent the one every task goes to: it was just given one task.
    AlwaysUse(crate::agent_row::Provider),
}

impl ToastAction {
    /// Short button label inside the pill.
    pub fn label(&self) -> &'static str {
        match self {
            ToastAction::Undo => "Undo",
            ToastAction::RetryDownload(_) => "Retry",
            ToastAction::RevealDownload(_) => "Show in Finder",
            ToastAction::ReloadPage(_) => "Reload",
            ToastAction::OpenConfig => "Open",
            ToastAction::OpenSettings => "Open Settings",
            ToastAction::OpenInSpace { .. } => "Open there",
            ToastAction::ShowQuestion(_) => "Show",
            ToastAction::ReadAnswer(_) => "Read",
            ToastAction::CopyAnswer(_) => "Copy",
            ToastAction::AlwaysUse(_) => "Use it for every task",
        }
    }
}

/// A single toast item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub kind: ToastKind,
    pub message: String,
    pub action: Option<ToastAction>,
    pub source: ToastSource,
    /// True when this toast originated inside a private browsing session (cleared on `end_private`).
    pub private: bool,
    /// Remaining auto-dismiss time in milliseconds. `None` iff persistent (always `None` for
    /// [`ToastKind::Error`]).
    pub remaining_ms: Option<u64>,
    /// True while the pointer is hovering over the pill (pauses auto-dismiss).
    pub hovered: bool,
    /// True while a control inside the pill has keyboard focus (pauses auto-dismiss).
    pub focused: bool,
}

impl Toast {
    /// A completed-action toast that auto-dismisses after [`PLAIN_MS`] (or [`ACTION_MS`] with an
    /// action).
    pub fn success(message: impl Into<String>) -> Toast {
        Toast {
            kind: ToastKind::Success,
            message: message.into(),
            action: None,
            source: ToastSource::General,
            private: false,
            remaining_ms: Some(PLAIN_MS),
            hovered: false,
            focused: false,
        }
    }

    /// A neutral informational toast that auto-dismisses after [`PLAIN_MS`].
    pub fn info(message: impl Into<String>) -> Toast {
        Toast {
            kind: ToastKind::Info,
            message: message.into(),
            action: None,
            source: ToastSource::General,
            private: false,
            remaining_ms: Some(PLAIN_MS),
            hovered: false,
            focused: false,
        }
    }

    /// A neutral informational toast that stays visible until its source clears or it is dismissed
    /// (e.g., waiting on macOS Keychain before the first page loads).
    pub fn persistent_info(message: impl Into<String>) -> Toast {
        Toast {
            kind: ToastKind::Info,
            message: message.into(),
            action: None,
            source: ToastSource::General,
            private: false,
            remaining_ms: None,
            hovered: false,
            focused: false,
        }
    }

    /// A persistent failure toast that never auto-dismisses.
    pub fn error(message: impl Into<String>) -> Toast {
        Toast {
            kind: ToastKind::Error,
            message: message.into(),
            action: None,
            source: ToastSource::General,
            private: false,
            remaining_ms: None,
            hovered: false,
            focused: false,
        }
    }

    /// Attaches an action button, extending transient toasts to [`ACTION_MS`] while preserving
    /// persistent (`remaining_ms: None`) info and error toasts.
    pub fn with_action(mut self, action: ToastAction) -> Toast {
        self.action = Some(action);
        if self.kind != ToastKind::Error && self.remaining_ms.is_some() {
            self.remaining_ms = Some(ACTION_MS);
        }
        self
    }

    /// Tags this toast with its semantic origin.
    pub fn with_source(mut self, source: ToastSource) -> Toast {
        self.source = source;
        self
    }

    /// Marks whether this toast originated inside a private browsing session.
    pub fn with_private(mut self, private: bool) -> Toast {
        self.private = private;
        self
    }

    /// Whether this toast stays on screen until explicitly dismissed.
    pub fn is_persistent(&self) -> bool {
        self.kind == ToastKind::Error || self.remaining_ms.is_none()
    }

    /// Whether auto-dismiss is currently paused by pointer hover or keyboard focus.
    pub fn is_paused(&self) -> bool {
        self.hovered || self.focused
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Lane {
    active: Option<Toast>,
    held: Option<Toast>,
    focus_mask: u8,
}

impl Lane {
    fn push(&mut self, mut toast: Toast) {
        toast.hovered = false;
        toast.focused = false;
        self.focus_mask = 0;
        if toast.kind == ToastKind::Error {
            toast.remaining_ms = None;
            self.held = None;
            self.active = Some(toast);
        } else if toast.kind == ToastKind::Info && toast.remaining_ms.is_none() {
            if let Some(prev) = self.active.take_if(|t| t.is_persistent())
                && self.held.as_ref().is_none_or(|h| h.kind != ToastKind::Error)
            {
                self.held = Some(prev);
            }
            self.active = Some(toast);
        } else {
            let default_ms = if toast.action.is_some() { ACTION_MS } else { PLAIN_MS };
            let ms = toast.remaining_ms.filter(|&ms| ms > 0).unwrap_or(default_ms);
            toast.remaining_ms = Some(ms);
            if let Some(prev) = self.active.take_if(|t| t.is_persistent())
                && self.held.as_ref().is_none_or(|h| h.kind != ToastKind::Error)
            {
                self.held = Some(prev);
            }
            self.active = Some(toast);
        }
    }

    fn tick(&mut self, dt_ms: u64) -> bool {
        let Some(t) = self.active.as_mut() else { return false };
        if t.is_paused() {
            return false;
        }
        let Some(rem) = t.remaining_ms.as_mut() else { return false };
        *rem = rem.saturating_sub(dt_ms);
        if *rem == 0 {
            self.focus_mask = 0;
            self.active = self.held.take();
            true
        } else {
            false
        }
    }

    fn set_hovered(&mut self, hovered: bool) -> bool {
        let Some(t) = self.active.as_mut() else { return false };
        if t.hovered == hovered {
            return false;
        }
        t.hovered = hovered;
        true
    }

    fn set_control_focused(&mut self, control: u8, focused: bool) -> bool {
        let Some(t) = self.active.as_mut() else {
            self.focus_mask = 0;
            return false;
        };
        let bit = 1u8.checked_shl(control as u32).unwrap_or(0);
        if focused {
            self.focus_mask |= bit;
        } else {
            self.focus_mask &= !bit;
        }
        let now_focused = self.focus_mask != 0;
        if t.focused == now_focused {
            return false;
        }
        t.focused = now_focused;
        true
    }

    fn clear_focus(&mut self) -> bool {
        self.focus_mask = 0;
        let Some(t) = self.active.as_mut() else { return false };
        if !t.focused {
            return false;
        }
        t.focused = false;
        true
    }

    fn dismiss(&mut self) -> bool {
        let Some(_prev) = self.active.take() else { return false };
        self.focus_mask = 0;
        self.active = self.held.take();
        true
    }

    fn clear_source(&mut self, source: ToastSource) -> bool {
        let mut changed = false;
        if self.held.as_ref().is_some_and(|t| t.source == source) {
            self.held = None;
            changed = true;
        }
        if self.active.as_ref().is_some_and(|t| t.source == source) {
            self.focus_mask = 0;
            self.active = self.held.take();
            changed = true;
        }
        changed
    }

    fn clear_all(&mut self) -> bool {
        let had = self.active.is_some() || self.held.is_some();
        self.focus_mask = 0;
        self.active = None;
        self.held = None;
        had
    }

    fn next_wake_ms(&self) -> Option<u64> {
        let t = self.active.as_ref()?;
        if t.is_paused() {
            return None;
        }
        t.remaining_ms
    }
}

/// Single-slot toast queue with separate normal and private lanes, each carrying a held persistent
/// slot so transient confirmations never erase unread failures or persistent hints, and private
/// toasts never hide or overwrite normal errors.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToastQueue {
    normal: Lane,
    private: Lane,
}

impl ToastQueue {
    pub fn new() -> ToastQueue {
        ToastQueue::default()
    }

    /// The toast visible for the given space (`in_private`): in Private Night, shows the private
    /// lane first and falls back to normal; in normal spaces, shows only the normal lane.
    pub fn active_for(&self, in_private: bool) -> Option<&Toast> {
        if in_private {
            self.private.active.as_ref().or(self.normal.active.as_ref())
        } else {
            self.normal.active.as_ref()
        }
    }

    /// The active toast across either lane (private preferred when present).
    pub fn active(&self) -> Option<&Toast> {
        self.private.active.as_ref().or(self.normal.active.as_ref())
    }

    /// An unread persistent toast temporarily tucked behind a transient confirmation, if any.
    pub fn held_error(&self) -> Option<&Toast> {
        self.private.held.as_ref().or(self.normal.held.as_ref())
    }

    /// An Undo button can still be pressed: its toast is up in either lane.
    pub fn offers_undo(&self) -> bool {
        [&self.normal, &self.private].iter().any(|l| l.active.as_ref().is_some_and(|t| t.action == Some(ToastAction::Undo)))
    }

    /// True when no toast is shown in either lane.
    pub fn is_empty(&self) -> bool {
        self.normal.active.is_none() && self.private.active.is_none()
    }

    /// Shows `toast` in its lane (private when `toast.private`, normal otherwise), enforcing:
    /// - `Error` toasts are always persistent (`remaining_ms = None`) and clear `held` in their lane.
    /// - `Toast::persistent_info` stays persistent (`remaining_ms = None`).
    /// - Transient toasts have `remaining_ms = Some(d)` (`d > 0`) and tuck any active persistent
    ///   toast into `held` so it returns when the confirmation ends.
    pub fn push(&mut self, toast: Toast) {
        if toast.private {
            self.private.push(toast);
        } else {
            self.normal.push(toast);
        }
    }

    /// Advances the auto-dismiss timers by `dt_ms`. Returns `true` iff any lane's visible toast
    /// changed. Never decrements while hovered or on persistent toasts.
    pub fn tick(&mut self, dt_ms: u64) -> bool {
        let a = self.normal.tick(dt_ms);
        let b = self.private.tick(dt_ms);
        a || b
    }

    /// Sets whether the pointer is currently hovering over the active toast for the given space.
    /// Leaving hover always clears both lanes so a lane switch under the cursor never freezes a timer.
    pub fn set_hovered_for(&mut self, in_private: bool, hovered: bool) -> bool {
        if !hovered {
            let a = self.normal.set_hovered(false);
            let b = self.private.set_hovered(false);
            return a || b;
        }
        if in_private && self.private.active.is_some() {
            let cleared = self.normal.set_hovered(false);
            self.private.set_hovered(true) || cleared
        } else {
            let cleared = self.private.set_hovered(false);
            self.normal.set_hovered(true) || cleared
        }
    }

    /// Sets whether the pointer is hovering over the active toast (private lane if present, else normal).
    pub fn set_hovered(&mut self, hovered: bool) -> bool {
        self.set_hovered_for(self.private.active.is_some(), hovered)
    }

    /// Sets whether a focusable control (`control` bit `0..8`) inside the active toast for the
    /// given space currently has keyboard focus. Leaving focus clears that control across both
    /// lanes so a space switch under focus never freezes a timer.
    pub fn set_control_focused_for(&mut self, in_private: bool, control: u8, focused: bool) -> bool {
        if !focused {
            let a = self.normal.set_control_focused(control, false);
            let b = self.private.set_control_focused(control, false);
            return a || b;
        }
        if in_private && self.private.active.is_some() {
            let cleared = self.normal.clear_focus();
            self.private.set_control_focused(control, true) || cleared
        } else {
            let cleared = self.private.clear_focus();
            self.normal.set_control_focused(control, true) || cleared
        }
    }

    /// Sets whether the active toast for the given space has keyboard focus (control bit 0).
    pub fn set_focused_for(&mut self, in_private: bool, focused: bool) -> bool {
        self.set_control_focused_for(in_private, 0, focused)
    }

    /// Sets whether the active toast has keyboard focus (private lane if present, else normal).
    pub fn set_focused(&mut self, focused: bool) -> bool {
        self.set_focused_for(self.private.active.is_some(), focused)
    }

    /// Dismisses the toast visible for the given space (`in_private`). In normal spaces, never
    /// touches the private lane.
    pub fn dismiss_for(&mut self, in_private: bool) -> bool {
        if in_private && self.private.active.is_some() {
            self.private.dismiss()
        } else {
            self.normal.dismiss()
        }
    }

    /// Explicitly dismisses the active toast (private lane if present, else normal).
    pub fn dismiss(&mut self) -> bool {
        self.dismiss_for(self.private.active.is_some())
    }

    /// Clears every toast in the private lane without touching the normal lane.
    pub fn clear_private(&mut self) -> bool {
        self.private.clear_all()
    }

    /// Clears any active or held toast with the given [`ToastSource`] across both lanes.
    pub fn clear_source(&mut self, source: ToastSource) -> bool {
        let a = self.normal.clear_source(source);
        let b = self.private.clear_source(source);
        a || b
    }

    /// Clears any active or held toast with the given [`ToastSource`] in only the specified lane
    /// (`private == true` touches only the private lane; `false` touches only the normal lane).
    pub fn clear_source_for(&mut self, private: bool, source: ToastSource) -> bool {
        if private {
            self.private.clear_source(source)
        } else {
            self.normal.clear_source(source)
        }
    }

    /// Clears both lanes completely.
    pub fn clear_all(&mut self) -> bool {
        let a = self.normal.clear_all();
        let b = self.private.clear_all();
        a || b
    }

    /// Milliseconds until the next active toast expires, or `None` when idle, hovered, or persistent.
    pub fn next_wake_ms(&self) -> Option<u64> {
        match (self.normal.next_wake_ms(), self.private.next_wake_ms()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_invariants(q: &ToastQueue) {
        if let Some(h) = q.held_error() {
            assert!(h.is_persistent(), "held toast must always be persistent");
            assert!(h.remaining_ms.is_none(), "held toast must have remaining_ms = None");
        }
        if let Some(a) = q.active() {
            if a.is_persistent() {
                assert!(a.remaining_ms.is_none(), "persistent toast must have remaining_ms = None");
            } else {
                assert!(a.remaining_ms.is_some_and(|ms| ms > 0), "transient toast must have positive remaining_ms");
            }
        }
    }

    #[test]
    fn persistent_info_survives_transient_confirmation_and_private_lane_never_hides_normal_error() {
        let mut q = ToastQueue::new();
        q.push(Toast::persistent_info("Waiting on macOS Keychain").with_source(ToastSource::Keychain));
        q.push(Toast::success("Copied page address"));
        assert_invariants(&q);
        assert!(q.tick(PLAIN_MS));
        assert_eq!(q.active().map(|t| t.message.as_str()), Some("Waiting on macOS Keychain"));

        // Separate private lane never hides or overwrites a normal error.
        let mut q = ToastQueue::new();
        q.push(Toast::error("Download failed — normal.zip"));
        q.push(Toast::success("Copied private link").with_private(true));
        assert_eq!(q.active_for(false).map(|t| t.message.as_str()), Some("Download failed — normal.zip"));
        assert_eq!(q.active_for(true).map(|t| t.message.as_str()), Some("Copied private link"));
        q.push(Toast::error("Download failed — secret.pdf").with_private(true));
        assert_eq!(q.active_for(false).map(|t| t.message.as_str()), Some("Download failed — normal.zip"));
        assert_eq!(q.active_for(true).map(|t| t.message.as_str()), Some("Download failed — secret.pdf"));
        // Dismissing in normal space never touches the private lane.
        assert!(q.dismiss_for(false));
        assert!(q.active_for(false).is_none());
        assert_eq!(q.active_for(true).map(|t| t.message.as_str()), Some("Download failed — secret.pdf"));
        // Dismissing again in normal space when empty is a no-op and keeps the private error intact.
        assert!(!q.dismiss_for(false));
        assert_eq!(q.active_for(true).map(|t| t.message.as_str()), Some("Download failed — secret.pdf"));

        // A persistent Info over a held Error must never displace the Error under a later confirmation,
        // and dismissing the persistent Info immediately restores the Error underneath.
        let mut q = ToastQueue::new();
        q.push(Toast::error("config.toml: line 3"));
        q.push(Toast::persistent_info("Waiting on macOS Keychain").with_source(ToastSource::Keychain));
        q.push(Toast::success("Copied the page address"));
        assert!(q.tick(PLAIN_MS));
        assert_eq!(q.active().map(|t| t.message.as_str()), Some("config.toml: line 3"));

        let mut q = ToastQueue::new();
        q.push(Toast::error("config.toml: line 3"));
        q.push(Toast::persistent_info("Waiting on macOS Keychain").with_source(ToastSource::Keychain));
        assert!(q.dismiss());
        assert_eq!(q.active().map(|t| t.message.as_str()), Some("config.toml: line 3"));

        // Leaving hover clears both lanes so switching spaces under the cursor never freezes a timer.
        let mut q = ToastQueue::new();
        q.push(Toast::success("Downloaded normal.zip"));
        assert!(q.set_hovered_for(false, true));
        q.push(Toast::success("Copied private link").with_private(true));
        assert!(q.set_hovered_for(true, false));
        assert!(q.tick(PLAIN_MS));
        assert!(q.is_empty());
    }

    #[test]
    fn plain_success_expires_after_4s_and_action_after_7s() {
        let mut q = ToastQueue::new();
        q.push(Toast::success("Copied page address"));
        assert_invariants(&q);
        assert_eq!(q.next_wake_ms(), Some(PLAIN_MS));
        assert!(!q.tick(PLAIN_MS - 1));
        assert!(q.active().is_some());
        assert!(q.tick(1));
        assert!(q.is_empty());
        assert_invariants(&q);

        q.push(Toast::success("Moved to Work").with_action(ToastAction::Undo));
        assert_invariants(&q);
        assert_eq!(q.next_wake_ms(), Some(ACTION_MS));
        assert!(!q.tick(PLAIN_MS));
        assert!(q.active().is_some());
        assert!(q.tick(ACTION_MS - PLAIN_MS));
        assert!(q.is_empty());
        assert_invariants(&q);
    }

    #[test]
    fn error_never_auto_dismisses_and_clears_only_on_dismiss() {
        let mut q = ToastQueue::new();
        q.push(Toast::error("Download failed").with_action(ToastAction::RetryDownload(7)));
        assert_invariants(&q);
        assert_eq!(q.next_wake_ms(), None);
        assert!(!q.tick(60_000));
        assert_eq!(q.active().unwrap().message, "Download failed");
        assert!(q.dismiss());
        assert!(q.is_empty());
        assert!(!q.dismiss());
        assert_invariants(&q);
    }

    #[test]
    fn transient_toast_holds_and_restores_unread_error_on_expire_or_dismiss() {
        let mut q = ToastQueue::new();
        q.push(Toast::error("config.toml: line 14"));
        q.push(Toast::success("Copied page address"));
        assert_invariants(&q);
        assert_eq!(q.active().unwrap().message, "Copied page address");
        assert_eq!(q.held_error().unwrap().message, "config.toml: line 14");

        // Dismissing the transient toast also restores the held error.
        assert!(q.dismiss());
        assert_invariants(&q);
        assert_eq!(q.active().unwrap().kind, ToastKind::Error);
        assert_eq!(q.active().unwrap().message, "config.toml: line 14");
        assert!(q.held_error().is_none());

        // A second transient toast replaces the first without losing the held error, and expiring restores it.
        q.push(Toast::success("Copied again"));
        q.push(Toast::info("Transparency: Medium"));
        assert_invariants(&q);
        assert!(q.tick(PLAIN_MS));
        assert_invariants(&q);
        assert_eq!(q.active().unwrap().kind, ToastKind::Error);
        assert_eq!(q.active().unwrap().message, "config.toml: line 14");
    }

    #[test]
    fn hover_pauses_auto_dismiss_and_leave_resumes() {
        let mut q = ToastQueue::new();
        q.push(Toast::success("Copied page address"));
        assert!(!q.tick(2_000));
        assert!(q.set_hovered(true));
        assert_eq!(q.next_wake_ms(), None);
        assert!(!q.tick(10_000), "must not expire while hovered");
        assert!(q.active().is_some());
        assert!(q.set_hovered(false));
        assert_eq!(q.next_wake_ms(), Some(2_000));
        assert!(q.tick(2_000));
        assert!(q.is_empty());
        assert_invariants(&q);
    }

    #[test]
    fn clear_private_drops_private_active_and_held_errors_without_touching_normal() {
        let mut q = ToastQueue::new();
        q.push(Toast::error("Download failed — secret.pdf").with_private(true));
        q.push(Toast::success("Copied").with_private(true));
        assert!(q.clear_private());
        assert!(q.is_empty());
        assert!(q.held_error().is_none());

        // A normal error held under a private confirmation is preserved when private ends.
        q.push(Toast::error("config.toml: bad line").with_source(ToastSource::Config));
        q.push(Toast::info("Private browsing").with_private(true));
        assert!(q.clear_private());
        assert_eq!(q.active().unwrap().message, "config.toml: bad line");
        assert_invariants(&q);
    }

    #[test]
    fn clear_source_removes_only_matching_active_and_held_toasts() {
        let mut q = ToastQueue::new();
        q.push(Toast::error("config.toml: bad line").with_source(ToastSource::Config));
        q.push(Toast::success("Copied"));
        assert!(q.clear_source(ToastSource::Config));
        assert!(q.held_error().is_none(), "held config error cleared");
        assert_eq!(q.active().unwrap().message, "Copied");

        q.push(Toast::error("Download failed").with_source(ToastSource::Download(1)));
        assert!(!q.clear_source(ToastSource::Config), "clean config reload must not clear download error");
        assert_eq!(q.active().unwrap().message, "Download failed");
        assert_invariants(&q);
    }

    #[test]
    fn clear_source_for_respects_private_lane_boundary() {
        let mut q = ToastQueue::new();
        q.push(Toast::error("Download failed · normal.zip").with_source(ToastSource::Download(7)).with_private(false));
        q.push(Toast::error("Download failed · secret.pdf").with_source(ToastSource::Download(7)).with_private(true));
        // Clearing normal lane must leave the private lane intact even with the same download id.
        assert!(q.clear_source_for(false, ToastSource::Download(7)));
        assert!(q.active_for(false).is_none());
        assert_eq!(q.active_for(true).map(|t| t.message.as_str()), Some("Download failed · secret.pdf"));

        // Clearing private lane leaves a normal toast untouched.
        q.push(Toast::error("Download failed · normal.zip").with_source(ToastSource::Download(8)).with_private(false));
        assert!(q.clear_source_for(true, ToastSource::Download(7)));
        assert_eq!(q.active_for(false).map(|t| t.message.as_str()), Some("Download failed · normal.zip"));
        assert_eq!(q.active_for(true).map(|t| t.message.as_str()), Some("Download failed · normal.zip"));
        assert_eq!(ToastAction::RevealDownload(1).label(), "Show in Finder");
        assert_invariants(&q);
    }

    #[test]
    fn new_error_supersedes_active_and_held_errors() {
        let mut q = ToastQueue::new();
        q.push(Toast::error("First error"));
        q.push(Toast::success("Copied"));
        q.push(Toast::error("Second error"));
        assert_invariants(&q);
        assert_eq!(q.active().unwrap().message, "Second error");
        assert!(q.held_error().is_none());
    }

    #[test]
    fn focus_pauses_auto_dismiss_and_combines_with_hover_and_control_handoff() {
        let mut q = ToastQueue::new();
        q.push(Toast::success("3 tabs closed").with_action(ToastAction::Undo));
        assert!(!q.tick(2_000));
        // Focusing action button (control 0) pauses auto-dismiss.
        assert!(q.set_control_focused_for(false, 0, true));
        assert_eq!(q.next_wake_ms(), None);
        assert!(!q.tick(20_000), "must not expire while action button has keyboard focus");
        assert!(q.active().is_some());
        // Handing focus from action (0) to dismiss (1) in either callback order keeps pause intact.
        assert!(!q.set_control_focused_for(false, 1, true));
        assert!(!q.set_control_focused_for(false, 0, false));
        assert_eq!(q.next_wake_ms(), None);
        assert!(!q.tick(10_000), "must stay paused while dismiss button has keyboard focus");
        // Hovering and then blurring still stays paused until hover also leaves.
        assert!(q.set_hovered_for(false, true));
        assert!(q.set_control_focused_for(false, 1, false));
        assert_eq!(q.next_wake_ms(), None);
        assert!(!q.tick(10_000), "must stay paused while hovered after blur");
        assert!(q.set_hovered_for(false, false));
        assert_eq!(q.next_wake_ms(), Some(ACTION_MS - 2_000));
        assert!(q.tick(ACTION_MS - 2_000));
        assert!(q.is_empty());
        assert_invariants(&q);
    }

    #[test]
    fn idle_tick_is_a_noop() {
        let mut q = ToastQueue::new();
        assert!(!q.tick(10_000));
        assert_eq!(q.next_wake_ms(), None);
        assert!(!q.set_hovered(true));
        assert!(!q.clear_all());
    }
}
