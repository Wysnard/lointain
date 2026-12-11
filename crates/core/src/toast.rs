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
    /// Config/keys/mods file load or reload error.
    Config,
    /// Download failure/completion for a specific download id.
    Download(u32),
    /// Tab moved to another space (tied to `State::undo`).
    MoveTab,
    /// Tab-specific failure (e.g. crashed page), cleared when that tab reloads or closes.
    Tab(u64),
    /// First-load macOS Keychain hint, cleared as soon as any page finishes loading.
    Keychain,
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
}

impl ToastAction {
    /// Short button label inside the pill.
    pub fn label(&self) -> &'static str {
        match self {
            ToastAction::Undo => "Undo",
            ToastAction::RetryDownload(_) => "Retry",
            ToastAction::RevealDownload(_) => "Show",
            ToastAction::ReloadPage(_) => "Reload",
            ToastAction::OpenConfig => "Open",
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
        }
    }

    /// Attaches an action button, extending transient toasts to [`ACTION_MS`].
    pub fn with_action(mut self, action: ToastAction) -> Toast {
        self.action = Some(action);
        if self.kind != ToastKind::Error {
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
}

/// Single-slot toast queue with a held-error slot so transient confirmations never erase unread
/// failures.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToastQueue {
    active: Option<Toast>,
    held_error: Option<Toast>,
}

impl ToastQueue {
    pub fn new() -> ToastQueue {
        ToastQueue::default()
    }

    /// The toast currently visible, if any.
    pub fn active(&self) -> Option<&Toast> {
        self.active.as_ref()
    }

    /// An unread failure temporarily tucked behind a transient confirmation, if any.
    pub fn held_error(&self) -> Option<&Toast> {
        self.held_error.as_ref()
    }

    /// True when no toast is shown.
    pub fn is_empty(&self) -> bool {
        self.active.is_none()
    }

    /// Shows `toast`, enforcing invariants:
    /// - `Error` toasts are always persistent (`remaining_ms = None`) and clear `held_error`.
    /// - Non-error toasts always have `remaining_ms = Some(d)` (`d > 0`) and save any currently
    ///   active `Error` into `held_error` so it returns when the transient toast ends.
    pub fn push(&mut self, mut toast: Toast) {
        toast.hovered = false;
        if toast.kind == ToastKind::Error {
            toast.remaining_ms = None;
            self.held_error = None;
            self.active = Some(toast);
        } else {
            if !(toast.kind == ToastKind::Info && toast.remaining_ms.is_none()) {
                let default_ms = if toast.action.is_some() { ACTION_MS } else { PLAIN_MS };
                let ms = toast.remaining_ms.filter(|&ms| ms > 0).unwrap_or(default_ms);
                toast.remaining_ms = Some(ms);
            }
            if let Some(prev) = self.active.take_if(|t| t.kind == ToastKind::Error) {
                self.held_error = Some(prev);
            }
            self.active = Some(toast);
        }
    }

    /// Advances the auto-dismiss timer by `dt_ms`. Returns `true` iff the visible toast changed
    /// (expired, possibly restoring a held error). Never decrements while hovered or on persistent
    /// toasts.
    pub fn tick(&mut self, dt_ms: u64) -> bool {
        let Some(t) = self.active.as_mut() else { return false };
        if t.hovered {
            return false;
        }
        let Some(rem) = t.remaining_ms.as_mut() else { return false };
        *rem = rem.saturating_sub(dt_ms);
        if *rem == 0 {
            self.active = self.held_error.take();
            true
        } else {
            false
        }
    }

    /// Sets whether the pointer is currently hovering over the active toast.
    pub fn set_hovered(&mut self, hovered: bool) -> bool {
        let Some(t) = self.active.as_mut() else { return false };
        if t.hovered == hovered {
            return false;
        }
        t.hovered = hovered;
        true
    }

    /// Explicitly dismisses the active toast. Dismissing a transient toast restores any held error;
    /// dismissing an error clears it completely. Returns `true` iff something was dismissed.
    pub fn dismiss(&mut self) -> bool {
        let Some(prev) = self.active.take() else { return false };
        if prev.kind != ToastKind::Error {
            self.active = self.held_error.take();
        }
        true
    }

    /// Clears any active or held toast that originated inside a private browsing session.
    /// If the active private toast was cleared and a non-private held error remains, promotes it.
    pub fn clear_private(&mut self) -> bool {
        let mut changed = false;
        if self.held_error.as_ref().is_some_and(|t| t.private) {
            self.held_error = None;
            changed = true;
        }
        if self.active.as_ref().is_some_and(|t| t.private) {
            self.active = self.held_error.take();
            changed = true;
        }
        changed
    }

    /// Clears any active or held toast with the given [`ToastSource`], without touching toasts
    /// from other sources (e.g. a clean config reload clears config errors but keeps download
    /// errors).
    pub fn clear_source(&mut self, source: ToastSource) -> bool {
        let mut changed = false;
        if self.held_error.as_ref().is_some_and(|t| t.source == source) {
            self.held_error = None;
            changed = true;
        }
        if self.active.as_ref().is_some_and(|t| t.source == source) {
            self.active = self.held_error.take();
            changed = true;
        }
        changed
    }

    /// Clears both the active toast and any held error.
    pub fn clear_all(&mut self) -> bool {
        let had = self.active.is_some() || self.held_error.is_some();
        self.active = None;
        self.held_error = None;
        had
    }

    /// Milliseconds until the active toast expires, or `None` when idle, hovered, or persistent.
    pub fn next_wake_ms(&self) -> Option<u64> {
        let t = self.active.as_ref()?;
        if t.hovered {
            return None;
        }
        t.remaining_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_invariants(q: &ToastQueue) {
        if let Some(h) = q.held_error() {
            assert_eq!(h.kind, ToastKind::Error, "held_error must always be Error");
            assert!(h.remaining_ms.is_none(), "held_error must be persistent");
        }
        if let Some(a) = q.active() {
            if a.kind == ToastKind::Error {
                assert!(a.remaining_ms.is_none(), "active Error must be persistent");
            } else {
                assert!(a.remaining_ms.is_some_and(|ms| ms > 0), "active non-error must have positive remaining_ms");
            }
        }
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
    fn idle_tick_is_a_noop() {
        let mut q = ToastQueue::new();
        assert!(!q.tick(10_000));
        assert_eq!(q.next_wake_ms(), None);
        assert!(!q.set_hovered(true));
        assert!(!q.clear_all());
    }
}
