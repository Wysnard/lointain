//! Pure page automation operation state machine shared by live (`crates/app/src/ipc.rs`) and
//! headless (`crates/app/src/cli.rs` `HeadlessWorld`) adapters.
//!
//! Zero Rune, zero Chromium, zero wall-clock `Instant::now()`: every transition takes an explicit
//! `now_ms: u64` clock and `next_id` generator so every step, timeout, budget, and failure path is
//! deterministically testable in `lointain-core`.

use crate::cli::{
    CdpKeySpec, IpcRequest, IpcResponse, PAGE_TIMEOUT, ScrollDir, WaitSpec, focus_target_js, parse_key_combo, resolve_target_js, scroll_js, snapshot_js, state_js, text_js,
    wait_condition_js,
};

// ---- Constants and operation types -----------------------------------------------------------

/// Maximum lifetime of any page automation operation (60 s, matching the IPC socket timeout).
pub const MAX_OP_MS: u64 = 60_000;

/// Shared deadline budget for CDP operations (`Eval`, `Snapshot`, `Text`, `Scroll`, `Screenshot`,
/// and multi-step `Click` / `Type` across all sub-steps).
pub const DEFAULT_CDP_TIMEOUT_MS: u64 = 15_000;

/// Deadline budget for `Press` (`Input.dispatchKeyEvent`).
pub const PRESS_TIMEOUT_MS: u64 = 10_000;

/// Minimum allowed timeout for `Goto`.
pub const GOTO_MIN_TIMEOUT_MS: u64 = 1_000;

/// Grace window before `GotoWait` accepts a `Loading { loading: false }` without first seeing
/// `Loading { loading: true }` (guards against stale pre-navigation `loading: false` signals).
pub const GOTO_GRACE_MS: u64 = 150;

/// Grace window after `OpEvent::LoadFailed` to wait for Chromium's paired `LoadFailedDetail`
/// (which carries the canonical `ERR_*` symbol) before failing with the fallback URL.
pub const LOAD_FAIL_DETAIL_WAIT_MS: u64 = 50;

/// Minimum allowed timeout for condition `Wait`.
pub const WAIT_MIN_TIMEOUT_MS: u64 = 500;

/// Polling interval between condition `Wait` evaluations.
pub const WAIT_POLL_INTERVAL_MS: u64 = 100;

/// Default timer wakeup cadence while an async page op is in flight.
pub const POLL_WAKE_MS: u64 = 50;

/// Fallback error when `text_js` returns `{ ok: false }` without an explicit message.
pub const TEXT_FALLBACK_ERROR: &str = "text extraction failed";

/// Canonical actionable error when a tab's renderer crashed (in-flight or already crashed).
pub const TAB_CRASHED: &str = "tab crashed: run `goto <url>` to load it again";

/// The page was let go, or opened again in another jar, while a command waited on it.
pub const TAB_SLEPT: &str = "tab went to sleep: try again";

/// A page's script was to act, or looked, at another address than the one it was meant for.
pub const PAGE_ELSEWHERE: &str = "nothing was done: the page is at another address now; read the page again before trying again";

/// Canonical actionable error when a page command is run with no active tab.
pub const NO_ACTIVE_TAB: &str = "no active tab; run `goto <url>` first";

/// Post-load verification script run before `GotoWait` reports success: catches Chromium error
/// interstitials (`chrome-error://chromewebdata/` from TLS/certificate or blocked-port errors
/// where the engine suppresses `LoadFailed`) without modifying `crates/engine`.
pub const GOTO_VERIFY_JS: &str = "(() => { const h = String(location.href || ''); if (!h.startsWith('chrome-error://')) return { ok: true }; const c = (document.querySelector('.error-code') || document.querySelector('#main-message'))?.textContent?.trim() || 'chrome-error'; return { ok: false, error: c }; })()";

/// Guard point in a `Click` or `Type` [`PageOp`] where the live agent policy layer must re-verify
/// origin pinning and caller liveness before emitting action CDP commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionGuardStage {
    /// Immediately after `resolve_target_js` (`ClickResolve`) and before `Input.dispatchMouseEvent`.
    BeforeClickDispatch,
    /// Immediately after `focus_target_js` (`TypeFocus`) and before `Input.insertText`.
    BeforeInsertText,
    /// After `Input.insertText` (`TypeInsert` / `StateReadback`) and before `Enter` (`submit: true`).
    BeforeSubmitEnter,
}

/// How a `Runtime.evaluate` answer becomes an [`IpcResponse`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvalKind {
    /// `{ value }`: what the expression returned.
    Raw,
    /// The snapshot object as the page script built it.
    Snapshot,
    /// `{ text }`, or the script's error; the fallback message is used when the script gives none.
    Text(&'static str),
    /// The scroll position object, or the script's error.
    Scroll,
}

/// Subset of `IpcRequest` handled by the shared multi-step page automation state machine.
#[derive(Debug, Clone, PartialEq)]
pub enum PageRequest {
    Click { target: String },
    Type { target: String, text: String, clear: bool, submit: bool },
    Press { key: String },
    Goto { timeout_ms: u64, prev_url: Option<String>, target_url: Option<String> },
    Wait { spec: WaitSpec, timeout_ms: u64 },
    Eval { expr: String },
    Snapshot { interactive_only: bool },
    Text { selector: Option<String> },
    Scroll { dir: ScrollDir, amount: i32, selector: Option<String> },
    Screenshot { full_page: bool },
}

impl PageRequest {
    /// Extracts `(tab, PageRequest)` when `req` is one of the 9 CDP/wait page automation requests
    /// (`Click`, `Type`, `Press`, `Wait`, `Eval`, `Snapshot`, `Text`, `Scroll`, `Screenshot`).
    /// `Goto` is handled by each adapter first because it resolves URLs and creates/navigates tabs.
    pub fn try_from_ipc(req: IpcRequest) -> Result<(Option<u64>, Self), IpcRequest> {
        match req {
            IpcRequest::Snapshot { tab, interactive_only } => Ok((tab, PageRequest::Snapshot { interactive_only })),
            IpcRequest::Eval { tab, expr } => Ok((tab, PageRequest::Eval { expr })),
            IpcRequest::Text { tab, selector } => Ok((tab, PageRequest::Text { selector })),
            IpcRequest::Scroll { tab, dir, amount, selector } => Ok((tab, PageRequest::Scroll { dir, amount, selector })),
            IpcRequest::Screenshot { tab, full_page } => Ok((tab, PageRequest::Screenshot { full_page })),
            IpcRequest::Click { tab, target } => Ok((tab, PageRequest::Click { target })),
            IpcRequest::Type { tab, target, text, clear, submit } => Ok((tab, PageRequest::Type { target, text, clear, submit })),
            IpcRequest::Press { tab, key } => Ok((tab, PageRequest::Press { key })),
            IpcRequest::Wait { tab, spec, timeout_ms } => Ok((tab, PageRequest::Wait { spec, timeout_ms })),
            other => Err(other),
        }
    }

    /// False only for `WaitSpec::Ms`, which is a pure timer independent of any tab.
    pub fn needs_tab(&self) -> bool {
        !matches!(self, PageRequest::Wait { spec: WaitSpec::Ms { .. }, .. })
    }
}

/// State for an in-flight `Goto` navigation wait inside [`PageOp::GotoWait`].
#[derive(Debug, Clone)]
pub struct GotoWaitState {
    pub tab: u64,
    pub saw_loading: bool,
    /// Set when `Loading { loading: false }` arrives inside the 150 ms grace window without a
    /// preceding `Loading { loading: true }` (e.g. `goto` issued while the tab was already loading
    /// another page). Cleared if `Loading { loading: true }` arrives; otherwise finishes on the
    /// first `Tick` after `GOTO_GRACE_MS` instead of timing out.
    pub early_done: bool,
    pub started_ms: u64,
    pub deadline_ms: u64,
    /// The URL superseded by this navigation (live: `State::pending` if a prior navigation had
    /// not yet committed, else `tab.url`; headless: prior `tab.url`). Checked only while
    /// `!saw_loading` so late failure events from the superseded navigation are ignored.
    pub prev_url: Option<String>,
    pub target_url: Option<String>,
    /// Fallback URL and timestamp recorded on `OpEvent::LoadFailed` while waiting briefly for
    /// Chromium's paired `OpEvent::LoadFailedDetail`.
    pub pending_fail: Option<(String, u64)>,
}

impl GotoWaitState {
    /// True only before this navigation starts loading (`!self.saw_loading`), when `fail_url`
    /// matches `prev_url` and not `target_url` after scheme/host/default-port normalization.
    /// Once `saw_loading` is true, any failure belongs to this navigation (including retries of
    /// a down host or redirects back to `prev_url`).
    fn is_stale_fail(&self, fail_url: &str) -> bool {
        if self.saw_loading || fail_url.trim().is_empty() {
            return false;
        }
        let Some(prev) = self.prev_url.as_deref().filter(|p| !p.trim().is_empty()) else {
            return false;
        };
        let matches_prev = urls_match(prev, fail_url);
        let matches_target = self.target_url.as_deref().is_some_and(|t| urls_match(t, fail_url));
        matches_prev && !matches_target
    }
}

/// Pure in-flight page automation operation (shared by live `ipc.rs` and headless `cli.rs`).
/// Every variant carries `tab: u64` so [`OpEvent::Crashed`] / [`OpEvent::Closed`] fail fast on any
/// in-flight op (except `WaitSpec::Ms`, which uses `tab: 0` because it is a pure timer).
#[derive(Debug, Clone)]
pub enum PageOp {
    Eval { cdp_id: u64, tab: u64, kind: EvalKind, deadline_ms: u64 },
    Screenshot { cdp_id: u64, tab: u64, deadline_ms: u64 },
    ClickResolve { cdp_id: u64, tab: u64, target: String, deadline_ms: u64 },
    ClickFinish { cdp_id: u64, tab: u64, target: String, meta: serde_json::Value, deadline_ms: u64 },
    TypeFocus { cdp_id: u64, tab: u64, target: String, text: String, submit: bool, deadline_ms: u64 },
    TypeInsert { cdp_id: u64, tab: u64, target: String, submit: bool, tag: String, deadline_ms: u64 },
    StateReadback { cdp_id: u64, tab: u64, enter: bool, data: serde_json::Value, deadline_ms: u64 },
    TypeFinish { cdp_id: u64, tab: u64, data: serde_json::Value, deadline_ms: u64 },
    PressFinish { cdp_id: u64, tab: u64, key: String, deadline_ms: u64 },
    GotoWait(GotoWaitState),
    /// Post-load `location.href` verification catching `chrome-error://` pages (TLS / blocked port).
    GotoVerify { cdp_id: u64, tab: u64, deadline_ms: u64 },
    WaitPoll { tab: u64, spec: WaitSpec, pending_cdp: Option<u64>, next_check_ms: u64, deadline_ms: u64 },
}

/// Side effect emitted by [`PageOp::start`] or [`PageOp::step`] for the adapter to execute.
#[derive(Debug, Clone)]
pub enum OpEffect {
    SendCdp { id: u64, tab: u64, method: String, params: String },
    WakeAfterMs(u64),
    Complete(IpcResponse),
    /// Emitted when `GotoWait` finishes loading so the adapter builds `TabInfo` from its tab store.
    CompleteGoto { tab: u64 },
}

/// Engine or timer event fed into [`PageOp::step`].
#[derive(Debug, Clone, Copy)]
pub enum OpEvent<'a> {
    CdpResult { id: u64, ok: bool, result: &'a str },
    Loading { tab: u64, loading: bool },
    /// Chromium's `Event::LoadFailed(tab, url)`, emitted immediately before `LoadFailedDetail`.
    LoadFailed { tab: u64, url: &'a str },
    /// Chromium's `Event::LoadFailedDetail` carrying the canonical `ERR_*` symbol (e.g. `ERR_CONNECTION_REFUSED`).
    LoadFailedDetail { tab: u64, url: &'a str, error: &'a str },
    Crashed { tab: u64 },
    Closed { tab: u64 },
    /// Tab's Chromium page was put to sleep or rehomed while the tab itself remains open.
    Slept { tab: u64 },
    /// Monotonic clock tick using the `now_ms` argument passed to [`PageOp::step`].
    Tick,
}

fn canonical_url(raw: &str) -> String {
    if let Some(p) = crate::agent_egress::parse_web_url(raw) {
        return p.normalized.trim_end_matches('/').to_string();
    }
    raw.trim().trim_end_matches('/').to_string()
}

/// Compares two URLs after scheme/host/default-port normalization and trailing-slash trimming.
pub fn urls_match(a: &str, b: &str) -> bool {
    canonical_url(a) == canonical_url(b)
}

/// Formats a load-failure detail into the canonical `"page load failed: ..."` message.
pub fn format_load_failed(detail: &str) -> String {
    let trimmed = detail.trim();
    if trimmed.is_empty() { "page load failed".to_string() } else { format!("page load failed: {trimmed}") }
}

/// Rejects native `lointain://` tabs before any CDP command is emitted.
pub fn check_automatable_tab(url: &str) -> Result<(), String> {
    if crate::url::is_settings(url) {
        return Err("cannot run page automation on native lointain://settings tab".into());
    }
    if crate::url::is_history(url) {
        return Err("cannot run page automation on native lointain://history tab".into());
    }
    if crate::url::is_internal(url) {
        let kind = url
            .trim()
            .get("lointain://".len()..)
            .unwrap_or("")
            .split(['/', '?', '#'])
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("internal");
        return Err(format!("cannot run page automation on native lointain://{kind} tab"));
    }
    Ok(())
}

impl PageOp {
    /// Tab ID targeted by this operation (`0` for pure `WaitSpec::Ms` timers).
    pub fn tab(&self) -> u64 {
        match self {
            PageOp::Eval { tab, .. }
            | PageOp::Screenshot { tab, .. }
            | PageOp::ClickResolve { tab, .. }
            | PageOp::ClickFinish { tab, .. }
            | PageOp::TypeFocus { tab, .. }
            | PageOp::TypeInsert { tab, .. }
            | PageOp::StateReadback { tab, .. }
            | PageOp::TypeFinish { tab, .. }
            | PageOp::PressFinish { tab, .. }
            | PageOp::GotoWait(GotoWaitState { tab, .. })
            | PageOp::GotoVerify { tab, .. }
            | PageOp::WaitPoll { tab, .. } => *tab,
        }
    }

    /// Monotonic deadline timestamp in milliseconds.
    pub fn deadline_ms(&self) -> u64 {
        match self {
            PageOp::Eval { deadline_ms, .. }
            | PageOp::Screenshot { deadline_ms, .. }
            | PageOp::ClickResolve { deadline_ms, .. }
            | PageOp::ClickFinish { deadline_ms, .. }
            | PageOp::TypeFocus { deadline_ms, .. }
            | PageOp::TypeInsert { deadline_ms, .. }
            | PageOp::StateReadback { deadline_ms, .. }
            | PageOp::TypeFinish { deadline_ms, .. }
            | PageOp::PressFinish { deadline_ms, .. }
            | PageOp::GotoWait(GotoWaitState { deadline_ms, .. })
            | PageOp::GotoVerify { deadline_ms, .. }
            | PageOp::WaitPoll { deadline_ms, .. } => *deadline_ms,
        }
    }

    /// True when this operation is an in-flight `Snapshot` evaluation.
    pub fn is_snapshot(&self) -> bool {
        matches!(self, PageOp::Eval { kind: EvalKind::Snapshot, .. })
    }

    /// Classifies an incoming `CdpResult` on a `Click` or `Type` state machine step so the live
    /// agent policy layer can enforce origin/URL pinning and caller liveness immediately before
    /// `Input.dispatchMouseEvent` (`ClickResolve`), `Input.insertText` (`TypeFocus`), and `Enter`
    /// (`TypeInsert { submit: true }` / `StateReadback { enter: true }`). Text Chromium could not put in
    /// (`ok` false) ends the command by itself, and no Enter follows.
    pub fn action_guard_stage(&self, cdp_id: u64, ok: bool) -> Option<ActionGuardStage> {
        match self {
            PageOp::ClickResolve { cdp_id: id, .. } if *id == cdp_id => Some(ActionGuardStage::BeforeClickDispatch),
            PageOp::TypeFocus { cdp_id: id, .. } if *id == cdp_id => Some(ActionGuardStage::BeforeInsertText),
            PageOp::TypeInsert { cdp_id: id, submit: true, .. } if *id == cdp_id && ok => Some(ActionGuardStage::BeforeSubmitEnter),
            PageOp::StateReadback { cdp_id: id, enter: true, .. } if *id == cdp_id => Some(ActionGuardStage::BeforeSubmitEnter),
            _ => None,
        }
    }

    /// The address the page gave with the answer that leads to a mouse event, text or Enter (empty:
    /// it gave none). `None` when it was not asked, or when nothing follows its answer.
    pub fn answer_address(&self, ok: bool, raw: &str) -> Option<String> {
        let says = |v: serde_json::Value| v["page"].as_str().unwrap_or_default().to_string();
        match self {
            PageOp::ClickResolve { .. } | PageOp::TypeFocus { .. } => {
                extract_eval_value(ok, raw).ok().filter(|v| (v["ok"] == true && v["done"] != true) || v["elsewhere"] == true).map(says)
            }
            PageOp::StateReadback { enter: true, .. } => Some(extract_eval_value(ok, raw).map(says).unwrap_or_default()),
            _ => None,
        }
    }

    /// Starts a [`PageOp`] for `req` on `tab` at monotonic timestamp `now_ms` using default budgets.
    /// Returns `(None, effects)` when the request completes or fails synchronously (e.g. invalid key).
    pub fn start(tab: u64, req: PageRequest, now_ms: u64, next_id: &mut impl FnMut() -> u64) -> (Option<Self>, Vec<OpEffect>) {
        Self::start_with_timeout(tab, req, None, None, now_ms, next_id)
    }

    /// Starts a [`PageOp`] for `req` on `tab` with an optional caller-specified timeout override
    /// (`timeout_override_ms`, clamped to `[WAIT_MIN_TIMEOUT_MS, MAX_OP_MS]`) for the 8 CDP ops. `only_on`: the only address a
    /// click or a typing may act on ([`crate::agent_policy::TypeOriginPin::only_on`]).
    pub fn start_with_timeout(
        tab: u64,
        req: PageRequest,
        timeout_override_ms: Option<u64>,
        only_on: Option<&str>,
        now_ms: u64,
        next_id: &mut impl FnMut() -> u64,
    ) -> (Option<Self>, Vec<OpEffect>) {
        let cdp_budget = |default_ms: u64| {
            timeout_override_ms
                .map(|ms| ms.clamp(WAIT_MIN_TIMEOUT_MS, MAX_OP_MS))
                .unwrap_or(default_ms)
        };
        match req {
            PageRequest::Eval { expr } => {
                let (cdp_id, eff) = eval_cdp(tab, &expr, next_id);
                let deadline_ms = now_ms.saturating_add(cdp_budget(DEFAULT_CDP_TIMEOUT_MS));
                (Some(PageOp::Eval { cdp_id, tab, kind: EvalKind::Raw, deadline_ms }), vec![eff, OpEffect::WakeAfterMs(POLL_WAKE_MS)])
            }
            PageRequest::Snapshot { interactive_only } => {
                let (cdp_id, eff) = eval_cdp(tab, &snapshot_js(interactive_only), next_id);
                let deadline_ms = now_ms.saturating_add(cdp_budget(DEFAULT_CDP_TIMEOUT_MS));
                (
                    Some(PageOp::Eval { cdp_id, tab, kind: EvalKind::Snapshot, deadline_ms }),
                    vec![eff, OpEffect::WakeAfterMs(POLL_WAKE_MS)],
                )
            }
            PageRequest::Text { selector } => {
                let (cdp_id, eff) = eval_cdp(tab, &text_js(selector.as_deref()), next_id);
                let deadline_ms = now_ms.saturating_add(cdp_budget(DEFAULT_CDP_TIMEOUT_MS));
                (
                    Some(PageOp::Eval { cdp_id, tab, kind: EvalKind::Text(TEXT_FALLBACK_ERROR), deadline_ms }),
                    vec![eff, OpEffect::WakeAfterMs(POLL_WAKE_MS)],
                )
            }
            PageRequest::Scroll { dir, amount, selector } => {
                let (cdp_id, eff) = eval_cdp(tab, &scroll_js(&dir, amount, selector.as_deref()), next_id);
                let deadline_ms = now_ms.saturating_add(cdp_budget(DEFAULT_CDP_TIMEOUT_MS));
                (
                    Some(PageOp::Eval { cdp_id, tab, kind: EvalKind::Scroll, deadline_ms }),
                    vec![eff, OpEffect::WakeAfterMs(POLL_WAKE_MS)],
                )
            }
            PageRequest::Screenshot { full_page } => {
                let (cdp_id, eff) = screenshot_cdp(tab, full_page, next_id);
                let deadline_ms = now_ms.saturating_add(cdp_budget(DEFAULT_CDP_TIMEOUT_MS));
                (Some(PageOp::Screenshot { cdp_id, tab, deadline_ms }), vec![eff, OpEffect::WakeAfterMs(POLL_WAKE_MS)])
            }
            PageRequest::Click { target } => {
                let (cdp_id, eff) = eval_cdp(tab, &resolve_target_js(&target, only_on), next_id);
                let deadline_ms = now_ms.saturating_add(cdp_budget(DEFAULT_CDP_TIMEOUT_MS));
                (
                    Some(PageOp::ClickResolve { cdp_id, tab, target, deadline_ms }),
                    vec![eff, OpEffect::WakeAfterMs(POLL_WAKE_MS)],
                )
            }
            PageRequest::Type { target, text, clear, submit } => {
                let (cdp_id, eff) = eval_cdp(tab, &focus_target_js(&target, clear, only_on), next_id);
                let deadline_ms = now_ms.saturating_add(cdp_budget(DEFAULT_CDP_TIMEOUT_MS));
                (
                    Some(PageOp::TypeFocus { cdp_id, tab, target, text, submit, deadline_ms }),
                    vec![eff, OpEffect::WakeAfterMs(POLL_WAKE_MS)],
                )
            }
            PageRequest::Press { key } => {
                let spec = match parse_key_combo(&key) {
                    Ok(s) => s,
                    Err(e) => return (None, vec![OpEffect::Complete(IpcResponse::err(e))]),
                };
                let (cdp_id, mut effects) = press_cdp(tab, &spec, next_id);
                effects.push(OpEffect::WakeAfterMs(POLL_WAKE_MS));
                let deadline_ms = now_ms.saturating_add(cdp_budget(PRESS_TIMEOUT_MS));
                (Some(PageOp::PressFinish { cdp_id, tab, key, deadline_ms }), effects)
            }
            PageRequest::Goto { timeout_ms, prev_url, target_url } => {
                let clamped = timeout_ms.clamp(GOTO_MIN_TIMEOUT_MS, MAX_OP_MS);
                let deadline_ms = now_ms.saturating_add(clamped);
                (
                    Some(PageOp::GotoWait(GotoWaitState {
                        tab,
                        saw_loading: false,
                        early_done: false,
                        started_ms: now_ms,
                        deadline_ms,
                        prev_url,
                        target_url,
                        pending_fail: None,
                    })),
                    vec![OpEffect::WakeAfterMs(POLL_WAKE_MS)],
                )
            }
            PageRequest::Wait { spec: WaitSpec::Ms { ms }, .. } => {
                let ms = ms.min(MAX_OP_MS);
                if ms == 0 {
                    return (None, vec![OpEffect::Complete(IpcResponse::ok(serde_json::json!({ "waited_ms": 0 })))]);
                }
                let deadline_ms = now_ms.saturating_add(ms);
                (
                    Some(PageOp::WaitPoll {
                        tab: 0,
                        spec: WaitSpec::Ms { ms },
                        pending_cdp: None,
                        next_check_ms: deadline_ms,
                        deadline_ms,
                    }),
                    vec![OpEffect::WakeAfterMs(ms.min(POLL_WAKE_MS))],
                )
            }
            PageRequest::Wait { spec, timeout_ms } => {
                let clamped = timeout_ms.clamp(WAIT_MIN_TIMEOUT_MS, MAX_OP_MS);
                let deadline_ms = now_ms.saturating_add(clamped);
                let (cid, eff) = eval_cdp(tab, &wait_condition_js(&spec), next_id);
                (
                    Some(PageOp::WaitPoll {
                        tab,
                        spec,
                        pending_cdp: Some(cid),
                        next_check_ms: now_ms,
                        deadline_ms,
                    }),
                    vec![eff, OpEffect::WakeAfterMs(POLL_WAKE_MS)],
                )
            }
        }
    }

    /// Advances this operation by one [`OpEvent`] at monotonic timestamp `now_ms`.
    /// Returns `(None, effects)` when the operation reaches a terminal state (`Complete` or `CompleteGoto`).
    pub fn step(self, event: OpEvent<'_>, now_ms: u64, next_id: &mut impl FnMut() -> u64) -> (Option<Self>, Vec<OpEffect>) {
        match event {
            OpEvent::Crashed { tab } => {
                if tab != 0 && self.tab() == tab {
                    return (None, vec![OpEffect::Complete(IpcResponse::err(TAB_CRASHED))]);
                }
                (Some(self), Vec::new())
            }
            OpEvent::Closed { tab } => {
                if tab != 0 && self.tab() == tab {
                    return (None, vec![OpEffect::Complete(IpcResponse::err("tab closed"))]);
                }
                (Some(self), Vec::new())
            }
            OpEvent::Slept { tab } => {
                if tab != 0 && self.tab() == tab {
                    return (None, vec![OpEffect::Complete(IpcResponse::err(TAB_SLEPT))]);
                }
                (Some(self), Vec::new())
            }
            OpEvent::LoadFailed { tab, url } => match self {
                PageOp::GotoWait(mut g) if g.tab == tab => {
                    if g.is_stale_fail(url) {
                        return (Some(PageOp::GotoWait(g)), Vec::new());
                    }
                    // Hold briefly for Chromium's paired `LoadFailedDetail` (which arrives right
                    // after `LoadFailed` with the canonical `ERR_*` symbol).
                    g.pending_fail = Some((url.to_string(), now_ms));
                    (Some(PageOp::GotoWait(g)), vec![OpEffect::WakeAfterMs(LOAD_FAIL_DETAIL_WAIT_MS)])
                }
                other => (Some(other), Vec::new()),
            },
            OpEvent::LoadFailedDetail { tab, url, error } => match self {
                PageOp::GotoWait(g) if g.tab == tab => {
                    if g.is_stale_fail(url) {
                        return (Some(PageOp::GotoWait(g)), Vec::new());
                    }
                    let fallback = g.pending_fail.as_ref().map(|(u, _)| u.as_str()).unwrap_or("");
                    let detail = if !error.trim().is_empty() {
                        error
                    } else if !url.trim().is_empty() {
                        url
                    } else {
                        fallback
                    };
                    (None, vec![OpEffect::Complete(IpcResponse::err(format_load_failed(detail)))])
                }
                other => (Some(other), Vec::new()),
            },
            OpEvent::Loading { tab, loading } => match self {
                PageOp::GotoWait(mut g) if g.tab == tab => {
                    if loading {
                        g.saw_loading = true;
                        g.early_done = false;
                        (Some(PageOp::GotoWait(g)), Vec::new())
                    } else if let Some((fallback, _)) = g.pending_fail {
                        // A `LoadFailed` already arrived for this navigation without a detail event;
                        // never report `CompleteGoto` when Chromium finishes loading its error page.
                        (None, vec![OpEffect::Complete(IpcResponse::err(format_load_failed(&fallback)))])
                    } else if g.saw_loading || now_ms.saturating_sub(g.started_ms) > GOTO_GRACE_MS {
                        let (cid, eff) = eval_cdp(g.tab, GOTO_VERIFY_JS, next_id);
                        (Some(PageOp::GotoVerify { cdp_id: cid, tab: g.tab, deadline_ms: g.deadline_ms }), vec![eff, OpEffect::WakeAfterMs(POLL_WAKE_MS)])
                    } else {
                        // Remember early `loading: false` inside the 150 ms grace window so a
                        // `goto` started while the tab was already loading finishes right after the
                        // grace window if no new `loading: true` follows.
                        g.early_done = true;
                        (Some(PageOp::GotoWait(g)), Vec::new())
                    }
                }
                other => (Some(other), Vec::new()),
            },
            OpEvent::Tick => {
                if let PageOp::GotoWait(ref g) = self
                    && let Some((ref fallback, failed_at)) = g.pending_fail
                {
                    let waited = now_ms.saturating_sub(failed_at);
                    if waited >= LOAD_FAIL_DETAIL_WAIT_MS || now_ms >= g.deadline_ms {
                        return (None, vec![OpEffect::Complete(IpcResponse::err(format_load_failed(fallback)))]);
                    }
                    let rem = LOAD_FAIL_DETAIL_WAIT_MS.saturating_sub(waited).max(1);
                    return (Some(self), vec![OpEffect::WakeAfterMs(rem)]);
                }
                if now_ms >= self.deadline_ms() {
                    return match self {
                        PageOp::WaitPoll { spec: WaitSpec::Ms { ms }, .. } => {
                            (None, vec![OpEffect::Complete(IpcResponse::ok(serde_json::json!({ "waited_ms": ms })))])
                        }
                        PageOp::GotoWait(_) => {
                            (None, vec![OpEffect::Complete(IpcResponse::err(format!("{PAGE_TIMEOUT}: page load timed out")))])
                        }
                        PageOp::GotoVerify { .. } => (
                            None,
                            vec![OpEffect::Complete(IpcResponse::err(format!(
                                "{PAGE_TIMEOUT}: the page loaded but is not answering (a dialog may be open)"
                            )))],
                        ),
                        PageOp::WaitPoll { spec: WaitSpec::Selector { selector }, .. } => (
                            None,
                            vec![OpEffect::Complete(IpcResponse::err(format!("{PAGE_TIMEOUT}: no match for selector {selector}")))],
                        ),
                        PageOp::WaitPoll { spec: WaitSpec::Text { text }, .. } => (
                            None,
                            vec![OpEffect::Complete(IpcResponse::err(format!("{PAGE_TIMEOUT}: text {text:?} did not appear")))],
                        ),
                        PageOp::WaitPoll { spec: WaitSpec::Url { contains }, .. } => (
                            None,
                            vec![OpEffect::Complete(IpcResponse::err(format!("{PAGE_TIMEOUT}: URL did not contain {contains:?}")))],
                        ),
                        _ => (None, vec![OpEffect::Complete(IpcResponse::err(PAGE_TIMEOUT))]),
                    };
                }
                match self {
                    PageOp::GotoWait(g) if g.early_done && now_ms.saturating_sub(g.started_ms) > GOTO_GRACE_MS => {
                        let (cid, eff) = eval_cdp(g.tab, GOTO_VERIFY_JS, next_id);
                        (Some(PageOp::GotoVerify { cdp_id: cid, tab: g.tab, deadline_ms: g.deadline_ms }), vec![eff, OpEffect::WakeAfterMs(POLL_WAKE_MS)])
                    }
                    PageOp::WaitPoll { tab, spec: WaitSpec::Ms { ms }, deadline_ms, .. } => {
                        let wake = deadline_ms.saturating_sub(now_ms).min(POLL_WAKE_MS);
                        (
                            Some(PageOp::WaitPoll {
                                tab,
                                spec: WaitSpec::Ms { ms },
                                pending_cdp: None,
                                next_check_ms: deadline_ms,
                                deadline_ms,
                            }),
                            vec![OpEffect::WakeAfterMs(wake)],
                        )
                    }
                    PageOp::WaitPoll { tab, spec, pending_cdp: None, next_check_ms, deadline_ms } => {
                        if now_ms >= next_check_ms {
                            let expr = wait_condition_js(&spec);
                            let (cid, eff) = eval_cdp(tab, &expr, next_id);
                            (
                                Some(PageOp::WaitPoll {
                                    tab,
                                    spec,
                                    pending_cdp: Some(cid),
                                    next_check_ms,
                                    deadline_ms,
                                }),
                                vec![eff, OpEffect::WakeAfterMs(POLL_WAKE_MS)],
                            )
                        } else {
                            let wake = next_check_ms.saturating_sub(now_ms).min(POLL_WAKE_MS);
                            (
                                Some(PageOp::WaitPoll {
                                    tab,
                                    spec,
                                    pending_cdp: None,
                                    next_check_ms,
                                    deadline_ms,
                                }),
                                vec![OpEffect::WakeAfterMs(wake)],
                            )
                        }
                    }
                    other => (Some(other), vec![OpEffect::WakeAfterMs(POLL_WAKE_MS)]),
                }
            }
            OpEvent::CdpResult { id, ok, result } => match self {
                PageOp::Eval { cdp_id, kind, .. } if cdp_id == id => {
                    (None, vec![OpEffect::Complete(decode_eval_response(ok, result, kind))])
                }
                PageOp::Screenshot { cdp_id, .. } if cdp_id == id => {
                    (None, vec![OpEffect::Complete(decode_screenshot_response(ok, result))])
                }
                PageOp::ClickResolve { cdp_id, tab, target, deadline_ms } if cdp_id == id => match resolved_target(ok, result) {
                    Ok(v) => {
                        let (final_id, effects) = if v["done"] == true {
                            let (cid, eff) = eval_cdp(tab, "true", next_id);
                            (cid, vec![eff])
                        } else {
                            let (x, y) = target_point(&v);
                            click_cdp(tab, x, y, next_id)
                        };
                        (Some(PageOp::ClickFinish { cdp_id: final_id, tab, target, meta: v, deadline_ms }), effects)
                    }
                    Err(e) => (None, vec![OpEffect::Complete(IpcResponse::err(e))]),
                },
                PageOp::ClickFinish { cdp_id, tab, target, meta, deadline_ms } if cdp_id == id => {
                    let data = serde_json::json!({
                        "clicked": true,
                        "x": meta.get("x"),
                        "y": meta.get("y"),
                        "tag": meta.get("tag"),
                        "text": meta.get("text"),
                        "was": meta.get("was"),
                        "marked": meta.get("marked"),
                    });
                    // A box to tick reports whether it is ticked now; anything else is just clicked.
                    if ok && meta["ticks"] == true {
                        let (cid, eff) = eval_cdp(tab, &state_js(&target), next_id);
                        (Some(PageOp::StateReadback { cdp_id: cid, tab, enter: false, data, deadline_ms }), vec![eff])
                    } else {
                        (None, vec![OpEffect::Complete(finished(ok, result, "click", data))])
                    }
                }
                PageOp::TypeFocus { cdp_id, tab, target, text, submit, deadline_ms } if cdp_id == id => match resolved_target(ok, result) {
                    Ok(v) => {
                        let tag = v.get("tag").and_then(|t| t.as_str()).unwrap_or("").to_string();
                        let (final_id, eff) = insert_text_cdp(tab, &text, next_id);
                        (Some(PageOp::TypeInsert { cdp_id: final_id, tab, target, submit, tag, deadline_ms }), vec![eff])
                    }
                    Err(e) => (None, vec![OpEffect::Complete(IpcResponse::err(e))]),
                },
                PageOp::TypeInsert { cdp_id, tab, target, submit, tag, deadline_ms } if cdp_id == id => {
                    let data = serde_json::json!({ "typed": true, "tag": tag });
                    if ok {
                        let (cid, eff) = eval_cdp(tab, &state_js(&target), next_id);
                        (Some(PageOp::StateReadback { cdp_id: cid, tab, enter: submit, data, deadline_ms }), vec![eff])
                    } else {
                        (None, vec![OpEffect::Complete(finished(ok, result, "type", data))])
                    }
                }
                PageOp::StateReadback { cdp_id, tab, enter, mut data, deadline_ms } if cdp_id == id => {
                    // A page that cannot be asked (e.g. navigated immediately) leaves the state unsaid.
                    if let Ok(state) = resolved_target(ok, result) {
                        let key = if data["clicked"] == true { "checked" } else { "value" };
                        data[key] = state[key].clone();
                    }
                    if enter {
                        let spec = parse_key_combo("Enter").expect("Enter is a valid key");
                        let (cid, effects) = press_cdp(tab, &spec, next_id);
                        (Some(PageOp::TypeFinish { cdp_id: cid, tab, data, deadline_ms }), effects)
                    } else {
                        (None, vec![OpEffect::Complete(IpcResponse::ok(data))])
                    }
                }
                PageOp::TypeFinish { cdp_id, data, .. } if cdp_id == id => {
                    (None, vec![OpEffect::Complete(finished(ok, result, "type", data))])
                }
                PageOp::PressFinish { cdp_id, key, .. } if cdp_id == id => {
                    (None, vec![OpEffect::Complete(finished(ok, result, "press", serde_json::json!({ "pressed": key })))])
                }
                PageOp::GotoVerify { cdp_id, tab, .. } if cdp_id == id => {
                    if !ok {
                        return (None, vec![OpEffect::Complete(IpcResponse::err(format_load_failed(result)))]);
                    }
                    if let Ok(v) = extract_eval_value(ok, result)
                        && v["ok"] == false
                    {
                        let detail = v.get("error").and_then(|e| e.as_str()).unwrap_or("chrome-error");
                        return (None, vec![OpEffect::Complete(IpcResponse::err(format_load_failed(detail)))]);
                    }
                    (None, vec![OpEffect::CompleteGoto { tab }])
                }
                PageOp::WaitPoll { tab, spec, pending_cdp: Some(cid), deadline_ms, .. } if cid == id => {
                    match extract_eval_value(ok, result) {
                        Ok(v) if v.as_bool() == Some(true) => (
                            None,
                            vec![OpEffect::Complete(IpcResponse::ok(serde_json::json!({ "matched": true, "spec": spec })))],
                        ),
                        Err(err)
                            if matches!(&spec, WaitSpec::Selector { .. })
                                && (err.contains("SyntaxError") || err.contains("not a valid selector")) =>
                        {
                            let sel = match spec {
                                WaitSpec::Selector { selector } => selector,
                                _ => String::new(),
                            };
                            (None, vec![OpEffect::Complete(IpcResponse::err(format!("invalid selector: {sel}")))])
                        }
                        _ => (
                            Some(PageOp::WaitPoll {
                                tab,
                                spec,
                                pending_cdp: None,
                                next_check_ms: now_ms.saturating_add(WAIT_POLL_INTERVAL_MS),
                                deadline_ms,
                            }),
                            Vec::new(),
                        ),
                    }
                }
                other => (Some(other), Vec::new()),
            },
        }
    }
}

// ---- CDP command builders --------------------------------------------------------------------

/// Builds a `Runtime.evaluate` CDP effect (`returnByValue: true`, `awaitPromise: true`).
pub fn eval_cdp(tab: u64, expression: &str, next_id: &mut impl FnMut() -> u64) -> (u64, OpEffect) {
    let id = next_id();
    let params = serde_json::json!({
        "expression": expression,
        "returnByValue": true,
        "awaitPromise": true,
    })
    .to_string();
    (id, OpEffect::SendCdp { id, tab, method: "Runtime.evaluate".into(), params })
}

/// Builds the three mouse events (`mouseMoved`, `mousePressed`, `mouseReleased`) for a click,
/// returning the final `mouseReleased` CDP id and all three effects in order.
pub fn click_cdp(tab: u64, x: f64, y: f64, next_id: &mut impl FnMut() -> u64) -> (u64, Vec<OpEffect>) {
    let m1 = next_id();
    let m2 = next_id();
    let m3 = next_id();
    let effects = vec![
        OpEffect::SendCdp {
            id: m1,
            tab,
            method: "Input.dispatchMouseEvent".into(),
            params: serde_json::json!({ "type": "mouseMoved", "x": x, "y": y }).to_string(),
        },
        OpEffect::SendCdp {
            id: m2,
            tab,
            method: "Input.dispatchMouseEvent".into(),
            params: serde_json::json!({ "type": "mousePressed", "x": x, "y": y, "button": "left", "clickCount": 1 }).to_string(),
        },
        OpEffect::SendCdp {
            id: m3,
            tab,
            method: "Input.dispatchMouseEvent".into(),
            params: serde_json::json!({ "type": "mouseReleased", "x": x, "y": y, "button": "left", "clickCount": 1 }).to_string(),
        },
    ];
    (m3, effects)
}

/// Builds an `Input.insertText` CDP effect.
pub fn insert_text_cdp(tab: u64, text: &str, next_id: &mut impl FnMut() -> u64) -> (u64, OpEffect) {
    let id = next_id();
    let params = serde_json::json!({ "text": text }).to_string();
    (id, OpEffect::SendCdp { id, tab, method: "Input.insertText".into(), params })
}

/// Builds the `keyDown` and `keyUp` `Input.dispatchKeyEvent` effects for `spec`, returning the
/// `keyUp` CDP id and both effects in order.
pub fn press_cdp(tab: u64, spec: &CdpKeySpec, next_id: &mut impl FnMut() -> u64) -> (u64, Vec<OpEffect>) {
    let down_id = next_id();
    let mut down = serde_json::json!({
        "type": "keyDown",
        "modifiers": spec.modifiers,
        "key": spec.key,
        "code": spec.code,
        "windowsVirtualKeyCode": spec.windows_vk,
        "nativeVirtualKeyCode": spec.windows_vk,
    });
    if let Some(ref t) = spec.text {
        down["text"] = serde_json::Value::String(t.clone());
        down["unmodifiedText"] = serde_json::Value::String(t.clone());
    }
    let up_id = next_id();
    let up = serde_json::json!({
        "type": "keyUp",
        "modifiers": spec.modifiers,
        "key": spec.key,
        "code": spec.code,
        "windowsVirtualKeyCode": spec.windows_vk,
        "nativeVirtualKeyCode": spec.windows_vk,
    });
    (
        up_id,
        vec![
            OpEffect::SendCdp { id: down_id, tab, method: "Input.dispatchKeyEvent".into(), params: down.to_string() },
            OpEffect::SendCdp { id: up_id, tab, method: "Input.dispatchKeyEvent".into(), params: up.to_string() },
        ],
    )
}

/// Builds a `Page.captureScreenshot` CDP effect.
pub fn screenshot_cdp(tab: u64, full_page: bool, next_id: &mut impl FnMut() -> u64) -> (u64, OpEffect) {
    let id = next_id();
    let params = serde_json::json!({ "format": "png", "captureBeyondViewport": full_page }).to_string();
    (id, OpEffect::SendCdp { id, tab, method: "Page.captureScreenshot".into(), params })
}

// ---- Response & exception decoders -----------------------------------------------------------

/// Decodes a `Runtime.evaluate` response payload into its JS value or error description.
pub fn extract_eval_value(ok: bool, raw: &str) -> Result<serde_json::Value, String> {
    if !ok {
        return Err(format!("CDP error: {raw}"));
    }
    let v: serde_json::Value = serde_json::from_str(raw).map_err(|e| format!("invalid CDP JSON: {e}"))?;
    if let Some(exc) = v.get("exceptionDetails") {
        let desc = exc
            .pointer("/exception/description")
            .or_else(|| exc.get("text"))
            .and_then(|s| s.as_str())
            .unwrap_or("JavaScript exception");
        return Err(desc.to_string());
    }
    if let Some(val) = v.pointer("/result/value") {
        return Ok(val.clone());
    }
    if v.pointer("/result/type").and_then(|t| t.as_str()) == Some("undefined") {
        return Ok(serde_json::Value::Null);
    }
    Ok(v.get("result").cloned().unwrap_or(serde_json::Value::Null))
}

/// Extracts the element payload returned by `resolve_target_js` / `focus_target_js` / `state_js` /
/// `weigh_target_js`, or its error message.
pub fn resolved_target(ok: bool, raw: &str) -> Result<serde_json::Value, String> {
    let v = extract_eval_value(ok, raw)?;
    if v.get("ok").and_then(|b| b.as_bool()) == Some(true) {
        Ok(v)
    } else {
        Err(v.get("error").and_then(|e| e.as_str()).unwrap_or("element not found").to_string())
    }
}

/// True when a `ClickResolve` CDP result indicates `CLICK_JS` already performed the click
/// synchronously inside Chromium (`done: true`) and will not emit `Input.dispatchMouseEvent`.
pub fn click_resolve_already_done(ok: bool, raw: &str) -> bool {
    resolved_target(ok, raw).is_ok_and(|v| v["done"] == true)
}

/// Viewport coordinates from a resolved target payload (`(0.0, 0.0)` when absent).
pub fn target_point(v: &serde_json::Value) -> (f64, f64) {
    (v.get("x").and_then(|n| n.as_f64()).unwrap_or(0.0), v.get("y").and_then(|n| n.as_f64()).unwrap_or(0.0))
}

/// Formats the final response for a click, type, or press (`verb`): `data` when `ok`, else
/// `<verb> failed: <raw>`.
pub fn finished(ok: bool, raw: &str, verb: &str, data: serde_json::Value) -> IpcResponse {
    if ok { IpcResponse::ok(data) } else { IpcResponse::err(format!("{verb} failed: {raw}")) }
}

/// Turns a `Runtime.evaluate` answer into the [`IpcResponse`] for a page command.
pub fn decode_eval_response(ok: bool, raw: &str, kind: EvalKind) -> IpcResponse {
    match extract_eval_value(ok, raw) {
        Err(e) => IpcResponse::err(e),
        Ok(val) => match kind {
            EvalKind::Raw => IpcResponse::ok(serde_json::json!({ "value": val })),
            EvalKind::Snapshot => IpcResponse::ok(val),
            EvalKind::Text(no_error) => {
                if val.get("ok").and_then(|b| b.as_bool()) == Some(false) {
                    IpcResponse::err(val.get("error").and_then(|e| e.as_str()).unwrap_or(no_error))
                } else {
                    IpcResponse::ok(serde_json::json!({ "text": val.get("text").and_then(|t| t.as_str()).unwrap_or("") }))
                }
            }
            EvalKind::Scroll => {
                if val.get("ok").and_then(|b| b.as_bool()) == Some(false) {
                    IpcResponse::err(val.get("error").and_then(|e| e.as_str()).unwrap_or("scroll failed"))
                } else {
                    IpcResponse::ok(val)
                }
            }
        },
    }
}

/// Decodes a `Page.captureScreenshot` response into `{ data_base64 }` or an error.
pub fn decode_screenshot_response(ok: bool, raw: &str) -> IpcResponse {
    if !ok {
        return IpcResponse::err(format!("screenshot failed: {raw}"));
    }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
        return IpcResponse::err("invalid screenshot JSON from Chromium");
    };
    let Some(data) = v.get("data").and_then(|d| d.as_str()) else {
        return IpcResponse::err("Chromium returned no screenshot data");
    };
    IpcResponse::ok(serde_json::json!({ "data_base64": data }))
}

// ---- Unit tests ------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn id_gen() -> impl FnMut() -> u64 {
        let mut n = 0u64;
        move || {
            n += 1;
            n
        }
    }

    fn eval_json(v: serde_json::Value) -> String {
        serde_json::json!({ "result": { "type": "object", "value": v } }).to_string()
    }

    fn cdp_effects(effs: &[OpEffect]) -> Vec<(u64, u64, &str, serde_json::Value)> {
        effs.iter()
            .filter_map(|e| match e {
                OpEffect::SendCdp { id, tab, method, params } => {
                    Some((*id, *tab, method.as_str(), serde_json::from_str(params).unwrap_or(serde_json::Value::Null)))
                }
                _ => None,
            })
            .collect()
    }

    fn completed(effs: &[OpEffect]) -> Option<&IpcResponse> {
        effs.iter().find_map(|e| match e {
            OpEffect::Complete(r) => Some(r),
            _ => None,
        })
    }

    #[test]
    fn check_automatable_tab_rejects_all_native_and_internal_urls() {
        assert!(check_automatable_tab("https://example.com").is_ok());
        assert!(check_automatable_tab("http://127.0.0.1:8080/page").is_ok());
        assert!(check_automatable_tab("about:blank").is_ok());
        assert_eq!(
            check_automatable_tab("lointain://settings").unwrap_err(),
            "cannot run page automation on native lointain://settings tab"
        );
        assert_eq!(
            check_automatable_tab("lointain://settings/extensions?id=abc").unwrap_err(),
            "cannot run page automation on native lointain://settings tab"
        );
        assert_eq!(
            check_automatable_tab("lointain://history").unwrap_err(),
            "cannot run page automation on native lointain://history tab"
        );
        assert_eq!(
            check_automatable_tab("lointain://custom/sub").unwrap_err(),
            "cannot run page automation on native lointain://custom tab"
        );
    }

    #[test]
    fn click_full_flow_metadata_coords_done_and_checkbox_readback() {
        let mut next_id = id_gen();
        let (op, effs) = PageOp::start(7, PageRequest::Click { target: "#cb".into() }, 1000, &mut next_id);
        let op = op.unwrap();
        assert_eq!(op.tab(), 7);
        assert_eq!(op.deadline_ms(), 16_000);
        let cdp = cdp_effects(&effs);
        assert_eq!(cdp.len(), 1);
        assert_eq!(cdp[0].2, "Runtime.evaluate");

        // Resolve returns checkbox with ticks=true, was=false, marked=true.
        let meta = serde_json::json!({
            "ok": true, "x": 12.5, "y": 34.0, "tag": "input", "text": "Agree",
            "done": false, "ticks": true, "was": false, "marked": true
        });
        let (op, effs) = op.step(OpEvent::CdpResult { id: cdp[0].0, ok: true, result: &eval_json(meta) }, 1100, &mut next_id);
        let op = op.unwrap();
        assert_eq!(op.deadline_ms(), 16_000, "shared 15s budget never resets");
        let mouse = cdp_effects(&effs);
        assert_eq!(mouse.len(), 3);
        assert_eq!(mouse[0].3["type"], "mouseMoved");
        assert_eq!(mouse[1].3["type"], "mousePressed");
        assert_eq!(mouse[2].3["type"], "mouseReleased");

        // Intermediate mouseMoved/mousePressed CDP results are ignored.
        let (op, effs) = op.step(OpEvent::CdpResult { id: mouse[0].0, ok: true, result: "{}" }, 1120, &mut next_id);
        assert!(op.is_some() && effs.is_empty());
        let op = op.unwrap();

        // Final mouseReleased triggers state_js because ticks == true.
        let (op, effs) = op.step(OpEvent::CdpResult { id: mouse[2].0, ok: true, result: "{}" }, 1150, &mut next_id);
        let op = op.unwrap();
        assert_eq!(op.deadline_ms(), 16_000);
        let state_cdp = cdp_effects(&effs);
        assert_eq!(state_cdp.len(), 1);
        assert_eq!(state_cdp[0].2, "Runtime.evaluate");

        let (op, effs) = op.step(
            OpEvent::CdpResult { id: state_cdp[0].0, ok: true, result: &eval_json(serde_json::json!({ "ok": true, "checked": true })) },
            1200,
            &mut next_id,
        );
        assert!(op.is_none());
        let resp = completed(&effs).unwrap();
        assert!(resp.ok);
        let d = resp.data.as_ref().unwrap();
        assert_eq!(d["clicked"], true);
        assert_eq!(d["x"], 12.5);
        assert_eq!(d["y"], 34.0);
        assert_eq!(d["was"], false);
        assert_eq!(d["marked"], true);
        assert_eq!(d["checked"], true);

        // Missing x/y with done: true preserves null x/y and runs Runtime.evaluate("true").
        let (op, effs) = PageOp::start(7, PageRequest::Click { target: "@e1".into() }, 2000, &mut next_id);
        let cid = cdp_effects(&effs)[0].0;
        let (op, effs) = op.unwrap().step(OpEvent::CdpResult { id: cid, ok: true, result: &eval_json(serde_json::json!({ "ok": true, "done": true })) }, 2050, &mut next_id);
        let done_cdp = cdp_effects(&effs);
        assert_eq!(done_cdp.len(), 1);
        assert_eq!(done_cdp[0].2, "Runtime.evaluate");
        assert_eq!(done_cdp[0].3["expression"], "true");
        let (op, effs) = op.unwrap().step(OpEvent::CdpResult { id: done_cdp[0].0, ok: true, result: &eval_json(serde_json::json!(true)) }, 2100, &mut next_id);
        assert!(op.is_none());
        let d = completed(&effs).unwrap().data.as_ref().unwrap();
        assert!(d["x"].is_null() && d["y"].is_null());
        assert!(d["was"].is_null() && d["marked"].is_null());
    }

    #[test]
    fn type_readback_tag_normalization_and_submit_fail_closed_on_insert_error() {
        let mut next_id = id_gen();
        // 1. Type with missing tag and submit: true runs focus -> insertText -> state_js -> Enter.
        let (op, effs) = PageOp::start(
            3,
            PageRequest::Type { target: "#q".into(), text: "abc".into(), clear: true, submit: true },
            500,
            &mut next_id,
        );
        let op = op.unwrap();
        assert_eq!(op.deadline_ms(), 15_500);
        let cid = cdp_effects(&effs)[0].0;

        let (op, effs) = op.step(OpEvent::CdpResult { id: cid, ok: true, result: &eval_json(serde_json::json!({ "ok": true })) }, 550, &mut next_id);
        let op = op.unwrap();
        assert_eq!(op.deadline_ms(), 15_500);
        let ins = cdp_effects(&effs);
        assert_eq!(ins.len(), 1);
        assert_eq!(ins[0].2, "Input.insertText");

        let (op, effs) = op.step(OpEvent::CdpResult { id: ins[0].0, ok: true, result: "{}" }, 600, &mut next_id);
        let op = op.unwrap();
        let st = cdp_effects(&effs);
        assert_eq!(st.len(), 1);
        assert_eq!(st[0].2, "Runtime.evaluate");

        let (op, effs) = op.step(
            OpEvent::CdpResult { id: st[0].0, ok: true, result: &eval_json(serde_json::json!({ "ok": true, "value": "abc" })) },
            650,
            &mut next_id,
        );
        let op = op.unwrap();
        let enter = cdp_effects(&effs);
        assert_eq!(enter.len(), 2);
        assert_eq!(enter[0].2, "Input.dispatchKeyEvent");
        assert_eq!(enter[1].2, "Input.dispatchKeyEvent");

        let (op, effs) = op.step(OpEvent::CdpResult { id: enter[1].0, ok: true, result: "{}" }, 700, &mut next_id);
        assert!(op.is_none());
        let d = completed(&effs).unwrap().data.as_ref().unwrap();
        assert_eq!(d["typed"], true);
        assert_eq!(d["tag"], "");
        assert_eq!(d["value"], "abc");

        // 2. Drift 4: failed Input.insertText with submit: true fails closed with 0 Enter keys!
        let (op, effs) = PageOp::start(
            3,
            PageRequest::Type { target: "#q".into(), text: "abc".into(), clear: false, submit: true },
            1000,
            &mut next_id,
        );
        let cid = cdp_effects(&effs)[0].0;
        let (op, effs) = op.unwrap().step(OpEvent::CdpResult { id: cid, ok: true, result: &eval_json(serde_json::json!({ "ok": true, "tag": "input" })) }, 1010, &mut next_id);
        let ins_id = cdp_effects(&effs)[0].0;
        let (op, effs) = op.unwrap().step(OpEvent::CdpResult { id: ins_id, ok: false, result: "insert rejected" }, 1020, &mut next_id);
        assert!(op.is_none());
        assert!(cdp_effects(&effs).is_empty(), "must emit zero Enter keys after insertText failure");
        assert_eq!(completed(&effs).unwrap().error.as_deref(), Some("type failed: insert rejected"));
    }

    #[test]
    fn goto_wait_grace_window_load_failed_and_timeout_clamping() {
        let mut next_id = id_gen();
        let goto = |timeout_ms| PageRequest::Goto { timeout_ms, prev_url: None, target_url: None };
        // Clamping: below 1000 -> 1000; above 60000 -> 60000.
        let (op_min, _) = PageOp::start(4, goto(50), 100, &mut next_id);
        assert_eq!(op_min.unwrap().deadline_ms(), 1_100);
        let (op_max, _) = PageOp::start(4, goto(999_999), 100, &mut next_id);
        assert_eq!(op_max.unwrap().deadline_ms(), 60_100);

        // Drift 13: premature loading=false at <= 150ms without prior loading=true is ignored.
        let (op, _) = PageOp::start(4, goto(2000), 1000, &mut next_id);
        let (op, effs) = op.unwrap().step(OpEvent::Loading { tab: 4, loading: false }, 1100, &mut next_id);
        assert!(op.is_some() && effs.is_empty());
        // Still ignored at exact boundary 150ms (`>` 150ms required).
        let (op, effs) = op.unwrap().step(OpEvent::Loading { tab: 4, loading: false }, 1150, &mut next_id);
        assert!(op.is_some() && effs.is_empty());
        // Real loading=true arms saw_loading (clearing early_done), then loading=false enters GotoVerify.
        let (op, effs) = op.unwrap().step(OpEvent::Loading { tab: 4, loading: true }, 1160, &mut next_id);
        assert!(op.is_some() && effs.is_empty());
        let (op, effs) = op.unwrap().step(OpEvent::Loading { tab: 4, loading: false }, 1170, &mut next_id);
        let verify_id = cdp_effects(&effs)[0].0;
        let (op, effs) = op.unwrap().step(
            OpEvent::CdpResult { id: verify_id, ok: true, result: &eval_json(serde_json::json!({ "ok": true })) },
            1175,
            &mut next_id,
        );
        assert!(op.is_none());
        assert!(matches!(effs.as_slice(), [OpEffect::CompleteGoto { tab: 4 }]));

        // Early loading=false inside 150ms grace with NO following loading=true
        // (e.g. goto issued while tab was already loading) finishes on Tick after 150ms grace.
        let (op, _) = PageOp::start(4, goto(2000), 1000, &mut next_id);
        let (op, effs) = op.unwrap().step(OpEvent::Loading { tab: 4, loading: false }, 1080, &mut next_id);
        assert!(op.is_some() && effs.is_empty(), "still waiting inside 150ms grace");
        let (op, effs) = op.unwrap().step(OpEvent::Tick, 1150, &mut next_id);
        assert!(op.is_some() && cdp_effects(&effs).is_empty(), "boundary 150ms still waits");
        let (op, effs) = op.unwrap().step(OpEvent::Tick, 1151, &mut next_id);
        let verify_id = cdp_effects(&effs)[0].0;
        let (op, effs) = op.unwrap().step(
            OpEvent::CdpResult { id: verify_id, ok: true, result: &eval_json(serde_json::json!({ "ok": true })) },
            1155,
            &mut next_id,
        );
        assert!(op.is_none() && matches!(effs.as_slice(), [OpEffect::CompleteGoto { tab: 4 }]));

        // GotoVerify fails on chrome-error:// interstitials (TLS/blocked port) and distinguishes
        // post-load dialog hangs from page-load timeouts.
        let (op, _) = PageOp::start(4, goto(2000), 1000, &mut next_id);
        let (op, effs) = op.unwrap().step(OpEvent::Loading { tab: 4, loading: false }, 1151, &mut next_id);
        let verify_id = cdp_effects(&effs)[0].0;
        let (op, effs) = op.unwrap().step(
            OpEvent::CdpResult { id: verify_id, ok: true, result: &eval_json(serde_json::json!({ "ok": false, "error": "ERR_SSL_PROTOCOL_ERROR" })) },
            1155,
            &mut next_id,
        );
        assert!(op.is_none());
        assert_eq!(completed(&effs).unwrap().error.as_deref(), Some("page load failed: ERR_SSL_PROTOCOL_ERROR"));

        // Post-load GotoVerify timeout (e.g. page opened alert() on load) reports dialog hint with PAGE_TIMEOUT prefix.
        let (op, _) = PageOp::start(4, goto(1000), 0, &mut next_id);
        let (op, _) = op.unwrap().step(OpEvent::Loading { tab: 4, loading: true }, 10, &mut next_id);
        let (op, _) = op.unwrap().step(OpEvent::Loading { tab: 4, loading: false }, 20, &mut next_id);
        let (op, effs) = op.unwrap().step(OpEvent::Tick, 1000, &mut next_id);
        assert!(op.is_none());
        assert_eq!(
            completed(&effs).unwrap().error.as_deref(),
            Some("timed out waiting for page response: the page loaded but is not answering (a dialog may be open)")
        );

        // After 150ms grace, loading=false -> GotoVerify -> ok completes even without prior loading=true.
        let (op, _) = PageOp::start(4, goto(2000), 1000, &mut next_id);
        let (op, effs) = op.unwrap().step(OpEvent::Loading { tab: 4, loading: false }, 1151, &mut next_id);
        let verify_id = cdp_effects(&effs)[0].0;
        let (op, effs) = op.unwrap().step(
            OpEvent::CdpResult { id: verify_id, ok: true, result: &eval_json(serde_json::json!({ "ok": true })) },
            1155,
            &mut next_id,
        );
        assert!(op.is_none());
        assert!(matches!(effs.as_slice(), [OpEffect::CompleteGoto { tab: 4 }]));

        // GotoWait timeout includes contextual detail with PAGE_TIMEOUT prefix.
        let (op, _) = PageOp::start(4, goto(1000), 0, &mut next_id);
        let (op, effs) = op.unwrap().step(OpEvent::Tick, 1000, &mut next_id);
        assert!(op.is_none());
        assert_eq!(completed(&effs).unwrap().error.as_deref(), Some("timed out waiting for page response: page load timed out"));

        // Drift 19 (real Chromium order): LoadFailed(url) holds briefly, then LoadFailedDetail returns ERR_*!
        let (op, _) = PageOp::start(4, goto(2000), 1000, &mut next_id);
        let (op, effs) = op.unwrap().step(OpEvent::LoadFailed { tab: 99, url: "https://other.example/" }, 1010, &mut next_id);
        assert!(op.is_some() && effs.is_empty());
        let (op, effs) = op.unwrap().step(OpEvent::LoadFailed { tab: 4, url: "https://down.example/" }, 1020, &mut next_id);
        assert!(op.is_some(), "LoadFailed holds briefly for paired LoadFailedDetail");
        assert!(completed(&effs).is_none());
        let (op, effs) = op.unwrap().step(
            OpEvent::LoadFailedDetail { tab: 4, url: "https://down.example/", error: "ERR_NAME_NOT_RESOLVED" },
            1021,
            &mut next_id,
        );
        assert!(op.is_none());
        assert_eq!(completed(&effs).unwrap().error.as_deref(), Some("page load failed: ERR_NAME_NOT_RESOLVED"));

        // LoadFailed without LoadFailedDetail fails on Loading(false) (never succeeds!) or after 50ms Tick.
        let (op, _) = PageOp::start(4, goto(2000), 1000, &mut next_id);
        let (op, _) = op.unwrap().step(OpEvent::LoadFailed { tab: 4, url: "https://nodetail.example/" }, 1020, &mut next_id);
        let (op, effs) = op.unwrap().step(OpEvent::Loading { tab: 4, loading: false }, 1025, &mut next_id);
        assert!(op.is_none());
        assert_eq!(completed(&effs).unwrap().error.as_deref(), Some("page load failed: https://nodetail.example/"));

        let (op, _) = PageOp::start(4, goto(2000), 1000, &mut next_id);
        let (op, _) = op.unwrap().step(OpEvent::LoadFailed { tab: 4, url: "https://tickfail.example/" }, 1020, &mut next_id);
        let (op, effs) = op.unwrap().step(OpEvent::Tick, 1050, &mut next_id);
        assert!(op.is_some() && completed(&effs).is_none(), "still waiting inside 50ms detail window");
        let (op, effs) = op.unwrap().step(OpEvent::Tick, 1070, &mut next_id);
        assert!(op.is_none());
        assert_eq!(completed(&effs).unwrap().error.as_deref(), Some("page load failed: https://tickfail.example/"));

        // Stale LoadFailed / LoadFailedDetail matching prev_url BEFORE Loading(true) is ignored!
        let (op, _) = PageOp::start(
            4,
            PageRequest::Goto {
                timeout_ms: 2000,
                prev_url: Some("https://old.example/".into()),
                target_url: Some("https://new.example/".into()),
            },
            1000,
            &mut next_id,
        );
        let (op, effs) = op.unwrap().step(OpEvent::LoadFailed { tab: 4, url: "https://old.example" }, 1010, &mut next_id);
        assert!(op.is_some() && effs.is_empty());
        let (op, effs) = op.unwrap().step(
            OpEvent::LoadFailedDetail { tab: 4, url: "https://old.example/", error: "ERR_CONNECTION_REFUSED" },
            1011,
            &mut next_id,
        );
        assert!(op.is_some() && effs.is_empty());
        // Once Loading(true) arrives (new navigation started), even a failure whose URL equals
        // prev_url (e.g. redirect back to a now-down current page) MUST fail fast, never succeed!
        let (op, _) = op.unwrap().step(OpEvent::Loading { tab: 4, loading: true }, 1015, &mut next_id);
        let (op, _) = op.unwrap().step(OpEvent::LoadFailed { tab: 4, url: "https://old.example/" }, 1016, &mut next_id);
        let (op, effs) = op.unwrap().step(
            OpEvent::LoadFailedDetail { tab: 4, url: "https://old.example/", error: "ERR_CONNECTION_REFUSED" },
            1017,
            &mut next_id,
        );
        assert!(op.is_none());
        assert_eq!(completed(&effs).unwrap().error.as_deref(), Some("page load failed: ERR_CONNECTION_REFUSED"));

        // Case/default-port retry (`https://Down.example:443/` when prev_url is `https://down.example/`)
        // matches target_url after normalization and NEVER gets dropped as stale!
        let (op, _) = PageOp::start(
            4,
            PageRequest::Goto {
                timeout_ms: 2000,
                prev_url: Some("https://down.example/".into()),
                target_url: Some("https://Down.example:443/".into()),
            },
            1000,
            &mut next_id,
        );
        let (op, _) = op.unwrap().step(OpEvent::LoadFailed { tab: 4, url: "https://down.example/" }, 1010, &mut next_id);
        let (op, effs) = op.unwrap().step(
            OpEvent::LoadFailedDetail { tab: 4, url: "https://down.example/", error: "ERR_NAME_NOT_RESOLVED" },
            1011,
            &mut next_id,
        );
        assert!(op.is_none());
        assert_eq!(completed(&effs).unwrap().error.as_deref(), Some("page load failed: ERR_NAME_NOT_RESOLVED"));
    }

    #[test]
    fn crashed_and_closed_fail_any_tab_op_fast_but_ignore_wait_ms_and_other_tabs() {
        let mut next_id = id_gen();
        let reqs: Vec<PageRequest> = vec![
            PageRequest::Eval { expr: "1".into() },
            PageRequest::Snapshot { interactive_only: false },
            PageRequest::Text { selector: None },
            PageRequest::Scroll { dir: ScrollDir::Down, amount: 100, selector: None },
            PageRequest::Screenshot { full_page: false },
            PageRequest::Click { target: "@e1".into() },
            PageRequest::Type { target: "#q".into(), text: "a".into(), clear: false, submit: false },
            PageRequest::Press { key: "Enter".into() },
            PageRequest::Goto { timeout_ms: 1000, prev_url: None, target_url: None },
            PageRequest::Wait { spec: WaitSpec::Selector { selector: "#x".into() }, timeout_ms: 1000 },
        ];
        for req in reqs {
            // Crashed on target tab -> "tab crashed"; other tab ignored.
            let (op, _) = PageOp::start(5, req.clone(), 0, &mut next_id);
            let (op, effs) = op.unwrap().step(OpEvent::Crashed { tab: 9 }, 10, &mut next_id);
            assert!(op.is_some() && effs.is_empty());
            let (op, effs) = op.unwrap().step(OpEvent::Crashed { tab: 5 }, 20, &mut next_id);
            assert!(op.is_none());
            assert_eq!(completed(&effs).unwrap().error.as_deref(), Some(TAB_CRASHED));

            // Closed on target tab -> "tab closed"; other tab ignored.
            let (op, _) = PageOp::start(5, req, 0, &mut next_id);
            let (op, effs) = op.unwrap().step(OpEvent::Closed { tab: 9 }, 10, &mut next_id);
            assert!(op.is_some() && effs.is_empty());
            let (op, effs) = op.unwrap().step(OpEvent::Closed { tab: 5 }, 20, &mut next_id);
            assert!(op.is_none());
            assert_eq!(completed(&effs).unwrap().error.as_deref(), Some("tab closed"));
        }

        // WaitSpec::Ms uses tab=0 so Crashed/Closed on tab 5 (or even 0) never kills it.
        let (op, _) = PageOp::start(5, PageRequest::Wait { spec: WaitSpec::Ms { ms: 200 }, timeout_ms: 500 }, 100, &mut next_id);
        let op = op.unwrap();
        assert_eq!(op.tab(), 0);
        assert_eq!(op.deadline_ms(), 300);
        let (op, effs) = op.step(OpEvent::Closed { tab: 5 }, 150, &mut next_id);
        assert!(op.is_some() && effs.is_empty());
        let (op, effs) = op.unwrap().step(OpEvent::Crashed { tab: 0 }, 160, &mut next_id);
        assert!(op.is_some() && effs.is_empty());
        let (op, effs) = op.unwrap().step(OpEvent::Tick, 300, &mut next_id);
        assert!(op.is_none());
        assert_eq!(completed(&effs).unwrap().data.as_ref().unwrap()["waited_ms"], 200);
    }

    #[test]
    fn wait_poll_press_text_fallback_and_tick_timeout_liveness() {
        let mut next_id = id_gen();

        // Drift 5: Text fallback error is always "text extraction failed".
        let (op, effs) = PageOp::start(2, PageRequest::Text { selector: None }, 0, &mut next_id);
        let cid = cdp_effects(&effs)[0].0;
        let (op, effs) = op.unwrap().step(OpEvent::CdpResult { id: cid, ok: true, result: &eval_json(serde_json::json!({ "ok": false })) }, 10, &mut next_id);
        assert!(op.is_none());
        assert_eq!(completed(&effs).unwrap().error.as_deref(), Some("text extraction failed"));

        // Press: 10s budget, invalid key fails synchronously with 0 CDP.
        let (op, effs) = PageOp::start(2, PageRequest::Press { key: "badmod+x".into() }, 0, &mut next_id);
        assert!(op.is_none() && cdp_effects(&effs).is_empty());
        assert!(completed(&effs).unwrap().error.as_deref().unwrap().contains("unknown key modifier"));
        let (op, effs) = PageOp::start(2, PageRequest::Press { key: "Enter".into() }, 100, &mut next_id);
        let op = op.unwrap();
        assert_eq!(op.deadline_ms(), 10_100);
        assert_eq!(cdp_effects(&effs).len(), 2);
        let (op, effs) = op.step(OpEvent::Tick, 10_100, &mut next_id);
        assert!(op.is_none());
        assert_eq!(completed(&effs).unwrap().error.as_deref(), Some(PAGE_TIMEOUT));

        // WaitPoll: clamps to [500, 60_000], emits initial CDP immediately in start(), polls every 100ms.
        let (op, effs) = PageOp::start(2, PageRequest::Wait { spec: WaitSpec::Text { text: "hi".into() }, timeout_ms: 100 }, 1000, &mut next_id);
        let op = op.unwrap();
        assert_eq!(op.deadline_ms(), 1500);
        let cid1 = cdp_effects(&effs)[0].0;
        // Returns false -> next check at 1010 + 100 = 1110.
        let (op, effs) = op.step(OpEvent::CdpResult { id: cid1, ok: true, result: &eval_json(serde_json::json!(false)) }, 1010, &mut next_id);
        assert!(effs.is_empty());
        // Tick at 1050 does not fire CDP yet.
        let (op, effs) = op.unwrap().step(OpEvent::Tick, 1050, &mut next_id);
        assert!(cdp_effects(&effs).is_empty());
        // Tick at 1110 fires second CDP eval.
        let (op, effs) = op.unwrap().step(OpEvent::Tick, 1110, &mut next_id);
        let cid2 = cdp_effects(&effs)[0].0;
        // Returns true -> completes!
        let (op, effs) = op.unwrap().step(OpEvent::CdpResult { id: cid2, ok: true, result: &eval_json(serde_json::json!(true)) }, 1120, &mut next_id);
        assert!(op.is_none());
        assert_eq!(completed(&effs).unwrap().data.as_ref().unwrap()["matched"], true);

        // WaitPoll timeout produces contextual PAGE_TIMEOUT at deadline_ms.
        let (op, _) = PageOp::start(2, PageRequest::Wait { spec: WaitSpec::Selector { selector: "#never".into() }, timeout_ms: 500 }, 0, &mut next_id);
        let (op, effs) = op.unwrap().step(OpEvent::Tick, 500, &mut next_id);
        assert!(op.is_none());
        assert_eq!(
            completed(&effs).unwrap().error.as_deref(),
            Some("timed out waiting for page response: no match for selector #never")
        );

        // Invalid CSS selector in WaitPoll fails immediately instead of looping to timeout.
        let (op, effs) = PageOp::start(2, PageRequest::Wait { spec: WaitSpec::Selector { selector: "###".into() }, timeout_ms: 5000 }, 0, &mut next_id);
        let cid = cdp_effects(&effs)[0].0;
        let bad_sel = serde_json::json!({
            "exceptionDetails": { "text": "Uncaught", "exception": { "description": "SyntaxError: Failed to execute 'querySelector' on 'Document': '###' is not a valid selector." } }
        })
        .to_string();
        let (op, effs) = op.unwrap().step(OpEvent::CdpResult { id: cid, ok: true, result: &bad_sel }, 10, &mut next_id);
        assert!(op.is_none());
        assert_eq!(completed(&effs).unwrap().error.as_deref(), Some("invalid selector: ###"));

        // start_with_timeout overrides CDP op deadline (clamped to [500, 60_000]).
        let (op_short, _) = PageOp::start_with_timeout(2, PageRequest::Eval { expr: "1".into() }, Some(4_000), None, 100, &mut next_id);
        assert_eq!(op_short.unwrap().deadline_ms(), 4_100);
        let (op_long, _) = PageOp::start_with_timeout(2, PageRequest::Eval { expr: "1".into() }, Some(40_000), None, 100, &mut next_id);
        assert_eq!(op_long.unwrap().deadline_ms(), 40_100);
        let (op_cap, _) = PageOp::start_with_timeout(2, PageRequest::Press { key: "Enter".into() }, Some(99_000), None, 100, &mut next_id);
        assert_eq!(op_cap.unwrap().deadline_ms(), 60_100);
    }

    /// Only an answer that leads to a press has to say where it is from; an unreadable page says "".
    #[test]
    fn the_page_says_its_address_before_each_press() {
        for script in [resolve_target_js("#q", None), focus_target_js("#q", true, None), state_js("#q"), crate::cli::weigh_target_js("#q", true)] {
            assert_eq!(script.matches("page: location.href").count(), 2, "found or not, the script says where it ran");
        }
        // Where a script may act is looked at before it finds, scrolls, clicks or empties anything.
        for script in [resolve_target_js("#q", Some("https://a.example/\"")), focus_target_js("#q", true, Some("https://a.example/\""))] {
            let first = script.lines().nth(1).unwrap();
            assert!(first.starts_with(r#"  if (location.href !== "https://a.example/\"") return { ok: false, elsewhere: true"#), "{first}");
        }
        let mut next_id = id_gen();
        let said = |v: serde_json::Value| eval_json(v);
        let here = said(serde_json::json!({ "ok": true, "page": "https://a.example/" }));
        let gone = said(serde_json::json!({ "ok": false, "error": "element not found: #q", "page": "https://a.example/" }));
        let mut start = |req| PageOp::start(1, req, 0, &mut next_id).0.unwrap();
        let typing = start(PageRequest::Type { target: "#q".into(), text: "a".into(), clear: true, submit: true });
        let click = start(PageRequest::Click { target: "#q".into() });
        for op in [&typing, &click] {
            assert_eq!(op.answer_address(true, &here).as_deref(), Some("https://a.example/"));
            assert_eq!(op.answer_address(true, &said(serde_json::json!({ "ok": true }))).as_deref(), Some(""));
            assert_eq!(op.answer_address(true, &gone), None, "the command ends here");
            let elsewhere = said(serde_json::json!({ "ok": false, "elsewhere": true, "page": "https://a.example/b" }));
            assert_eq!(op.answer_address(true, &elsewhere).as_deref(), Some("https://a.example/b"), "it did nothing, and says where it is");
        }
        assert_eq!(click.answer_address(true, &said(serde_json::json!({ "ok": true, "done": true }))), None, "already pressed");
        let state = |enter| PageOp::StateReadback { cdp_id: 1, tab: 1, enter, data: serde_json::json!({}), deadline_ms: 1 };
        assert_eq!(state(true).answer_address(true, &gone).as_deref(), Some("https://a.example/"));
        assert_eq!(state(true).answer_address(false, "context destroyed").as_deref(), Some(""));
        assert_eq!(state(false).answer_address(true, &here), None, "no Enter follows");
        let insert = PageOp::TypeInsert { cdp_id: 1, tab: 1, target: "#q".into(), submit: true, tag: String::new(), deadline_ms: 1 };
        assert_eq!(insert.action_guard_stage(1, true), Some(ActionGuardStage::BeforeSubmitEnter));
        assert_eq!(insert.action_guard_stage(1, false), None, "text that did not go in ends the command by itself");
    }

    #[test]
    fn decoders_handle_exceptions_undefined_and_bad_screenshot_payloads() {
        assert_eq!(extract_eval_value(false, "disconnected").unwrap_err(), "CDP error: disconnected");
        assert!(extract_eval_value(true, "not-json").unwrap_err().starts_with("invalid CDP JSON: "));
        let with_desc = serde_json::json!({
            "exceptionDetails": { "text": "Uncaught", "exception": { "description": "TypeError: nope" } }
        })
        .to_string();
        assert_eq!(extract_eval_value(true, &with_desc).unwrap_err(), "TypeError: nope");
        let with_text = serde_json::json!({ "exceptionDetails": { "text": "SyntaxError" } }).to_string();
        assert_eq!(extract_eval_value(true, &with_text).unwrap_err(), "SyntaxError");
        let bare_exc = serde_json::json!({ "exceptionDetails": {} }).to_string();
        assert_eq!(extract_eval_value(true, &bare_exc).unwrap_err(), "JavaScript exception");
        let undef = serde_json::json!({ "result": { "type": "undefined" } }).to_string();
        assert_eq!(extract_eval_value(true, &undef).unwrap(), serde_json::Value::Null);

        let ok_shot = decode_screenshot_response(true, r#"{"data":"iVBORw0KGgo="}"#);
        assert!(ok_shot.ok && ok_shot.data.unwrap()["data_base64"] == "iVBORw0KGgo=");
        assert_eq!(decode_screenshot_response(false, "not attached").error.as_deref(), Some("screenshot failed: not attached"));
        assert_eq!(decode_screenshot_response(true, "{").error.as_deref(), Some("invalid screenshot JSON from Chromium"));
        assert_eq!(decode_screenshot_response(true, "{}").error.as_deref(), Some("Chromium returned no screenshot data"));
    }

    #[test]
    fn depth_edge_cases_empty_load_failed_state_readback_fallback_and_ms_bounds() {
        let mut next_id = id_gen();

        // Empty / whitespace LoadFailedDetail produces clean "page load failed" without trailing colon.
        let (op, _) = PageOp::start(4, PageRequest::Goto { timeout_ms: 1000, prev_url: None, target_url: None }, 0, &mut next_id);
        let (op, effs) = op.unwrap().step(OpEvent::LoadFailedDetail { tab: 4, url: "   ", error: "   " }, 5, &mut next_id);
        assert!(op.is_none());
        assert_eq!(completed(&effs).unwrap().error.as_deref(), Some("page load failed"));

        // Non-GotoWait ops ignore LoadFailed and LoadFailedDetail completely.
        let (op, _) = PageOp::start(4, PageRequest::Eval { expr: "1".into() }, 0, &mut next_id);
        let (op, effs) = op.unwrap().step(OpEvent::LoadFailed { tab: 4, url: "https://x.example/" }, 5, &mut next_id);
        assert!(op.is_some() && effs.is_empty());
        let (op, effs) = op.unwrap().step(OpEvent::LoadFailedDetail { tab: 4, url: "https://x.example/", error: "ERR_ABORTED" }, 6, &mut next_id);
        assert!(op.is_some() && effs.is_empty());

        // Click checkbox StateReadback failure still completes ok without `checked`.
        let (op, effs) = PageOp::start(4, PageRequest::Click { target: "#cb".into() }, 0, &mut next_id);
        let cid = cdp_effects(&effs)[0].0;
        let (op, effs) = op.unwrap().step(
            OpEvent::CdpResult { id: cid, ok: true, result: &eval_json(serde_json::json!({ "ok": true, "x": 1, "y": 2, "ticks": true })) },
            10,
            &mut next_id,
        );
        let fin_id = cdp_effects(&effs).last().unwrap().0;
        let (op, effs) = op.unwrap().step(OpEvent::CdpResult { id: fin_id, ok: true, result: "{}" }, 20, &mut next_id);
        let st_id = cdp_effects(&effs)[0].0;
        let (op, effs) = op.unwrap().step(OpEvent::CdpResult { id: st_id, ok: false, result: "context destroyed" }, 30, &mut next_id);
        assert!(op.is_none());
        let resp = completed(&effs).unwrap();
        assert!(resp.ok && resp.data.as_ref().unwrap().get("checked").is_none());

        // Type+submit StateReadback failure still dispatches Enter and preserves shared 15s deadline.
        let (op, effs) = PageOp::start(4, PageRequest::Type { target: "#q".into(), text: "x".into(), clear: false, submit: true }, 100, &mut next_id);
        let cid = cdp_effects(&effs)[0].0;
        let (op, effs) = op.unwrap().step(OpEvent::CdpResult { id: cid, ok: true, result: &eval_json(serde_json::json!({ "ok": true, "tag": "input" })) }, 110, &mut next_id);
        let ins_id = cdp_effects(&effs)[0].0;
        let (op, effs) = op.unwrap().step(OpEvent::CdpResult { id: ins_id, ok: true, result: "{}" }, 120, &mut next_id);
        let st_id = cdp_effects(&effs)[0].0;
        let (op, effs) = op.unwrap().step(OpEvent::CdpResult { id: st_id, ok: false, result: "gone" }, 130, &mut next_id);
        let op = op.unwrap();
        assert_eq!(op.deadline_ms(), 15_100);
        let enter_up = cdp_effects(&effs).last().unwrap().0;
        let (op, effs) = op.step(OpEvent::CdpResult { id: enter_up, ok: true, result: "{}" }, 140, &mut next_id);
        assert!(op.is_none());
        let resp = completed(&effs).unwrap();
        assert!(resp.ok && resp.data.as_ref().unwrap().get("value").is_none());

        // WaitSpec::Ms clamps above MAX_OP_MS (60_000) and completes synchronously for ms=0.
        let (op_cap, _) = PageOp::start(4, PageRequest::Wait { spec: WaitSpec::Ms { ms: 999_999 }, timeout_ms: 500 }, 50, &mut next_id);
        assert_eq!(op_cap.unwrap().deadline_ms(), 60_050);
        let (op_zero, effs) = PageOp::start(4, PageRequest::Wait { spec: WaitSpec::Ms { ms: 0 }, timeout_ms: 500 }, 50, &mut next_id);
        assert!(op_zero.is_none());
        assert_eq!(completed(&effs).unwrap().data.as_ref().unwrap()["waited_ms"], 0);

        // Snapshot, Scroll, and Screenshot start/complete cleanly with 15s deadline.
        let (op_snap, effs) = PageOp::start(4, PageRequest::Snapshot { interactive_only: true }, 0, &mut next_id);
        let op_snap = op_snap.unwrap();
        assert!(op_snap.is_snapshot() && op_snap.deadline_ms() == DEFAULT_CDP_TIMEOUT_MS);
        let cid = cdp_effects(&effs)[0].0;
        let (op_snap, effs) = op_snap.step(OpEvent::CdpResult { id: cid, ok: true, result: &eval_json(serde_json::json!({ "url": "https://a.example/", "nodes": [] })) }, 10, &mut next_id);
        assert!(op_snap.is_none() && completed(&effs).unwrap().ok);

        let (op_scr, effs) = PageOp::start(4, PageRequest::Scroll { dir: ScrollDir::Down, amount: 200, selector: None }, 0, &mut next_id);
        let cid = cdp_effects(&effs)[0].0;
        let (op_scr, effs) = op_scr.unwrap().step(OpEvent::CdpResult { id: cid, ok: true, result: &eval_json(serde_json::json!({ "ok": false })) }, 10, &mut next_id);
        assert!(op_scr.is_none() && completed(&effs).unwrap().error.as_deref() == Some("scroll failed"));

        let (op_shot, effs) = PageOp::start(4, PageRequest::Screenshot { full_page: true }, 0, &mut next_id);
        let cdp = cdp_effects(&effs);
        assert_eq!((cdp[0].2, cdp[0].3["captureBeyondViewport"].as_bool()), ("Page.captureScreenshot", Some(true)));
        let (op_shot, effs) = op_shot.unwrap().step(OpEvent::CdpResult { id: cdp[0].0, ok: true, result: r#"{"data":"UE5H"}"# }, 10, &mut next_id);
        assert!(op_shot.is_none() && completed(&effs).unwrap().data.as_ref().unwrap()["data_base64"] == "UE5H");

        // PageRequest::try_from_ipc converts all 9 CDP/wait ops and returns non-page/Goto ops untouched.
        let (tab, pr) = PageRequest::try_from_ipc(IpcRequest::Wait { tab: Some(3), spec: WaitSpec::Ms { ms: 5 }, timeout_ms: 500 }).unwrap();
        assert_eq!(tab, Some(3));
        assert!(!pr.needs_tab());
        let (tab, pr) = PageRequest::try_from_ipc(IpcRequest::Click { tab: Some(3), target: "@e1".into() }).unwrap();
        assert_eq!(tab, Some(3));
        assert!(pr.needs_tab());
        assert!(PageRequest::try_from_ipc(IpcRequest::Status).is_err());
        assert!(PageRequest::try_from_ipc(IpcRequest::Goto { tab: None, url: "https://a.example/".into(), timeout_ms: 1000 }).is_err());

        // OpEvent::Slept fails in-flight tab ops with retry hint while ignoring other tabs and WaitSpec::Ms (tab 0).
        let (op_eval, _) = PageOp::start(4, PageRequest::Eval { expr: "1".into() }, 0, &mut next_id);
        let (op_eval, effs) = op_eval.unwrap().step(OpEvent::Slept { tab: 99 }, 5, &mut next_id);
        assert!(op_eval.is_some() && effs.is_empty());
        let (op_eval, effs) = op_eval.unwrap().step(OpEvent::Slept { tab: 4 }, 10, &mut next_id);
        assert!(op_eval.is_none());
        assert_eq!(completed(&effs).unwrap().error.as_deref(), Some("tab went to sleep: try again"));
        let (op_ms, _) = PageOp::start(4, PageRequest::Wait { spec: WaitSpec::Ms { ms: 200 }, timeout_ms: 500 }, 0, &mut next_id);
        let (op_ms, effs) = op_ms.unwrap().step(OpEvent::Slept { tab: 4 }, 10, &mut next_id);
        assert!(op_ms.is_some() && effs.is_empty());

        // Decoder helpers: target_point, resolved_target, finished, and decode_eval_response variants.
        let found = eval_json(serde_json::json!({ "ok": true, "x": 4.5, "y": 8, "tag": "a" }));
        let v = resolved_target(true, &found).unwrap();
        assert_eq!(target_point(&v), (4.5, 8.0));
        assert_eq!(target_point(&serde_json::json!({})), (0.0, 0.0));
        assert_eq!(resolved_target(true, &eval_json(serde_json::json!({ "ok": false, "error": "element not found: @e9" }))).unwrap_err(), "element not found: @e9");
        assert_eq!(resolved_target(true, &eval_json(serde_json::json!({}))).unwrap_err(), "element not found");
        assert_eq!(resolved_target(false, "boom").unwrap_err(), "CDP error: boom");
        let done = finished(true, "", "click", serde_json::json!({ "clicked": true }));
        assert!(done.ok && done.data.unwrap()["clicked"] == true);
        assert_eq!(finished(false, "gone", "press", serde_json::Value::Null).error.as_deref(), Some("press failed: gone"));
        let failed = eval_json(serde_json::json!({ "ok": false }));
        assert_eq!(decode_eval_response(true, &failed, EvalKind::Text("selector not found")).error.as_deref(), Some("selector not found"));
        assert_eq!(decode_eval_response(true, &failed, EvalKind::Text(TEXT_FALLBACK_ERROR)).error.as_deref(), Some("text extraction failed"));
        assert_eq!(decode_eval_response(true, &failed, EvalKind::Scroll).error.as_deref(), Some("scroll failed"));
        let text = eval_json(serde_json::json!({ "ok": true, "text": "Hi" }));
        assert_eq!(decode_eval_response(true, &text, EvalKind::Text("x")).data.unwrap(), serde_json::json!({ "text": "Hi" }));
        assert_eq!(decode_eval_response(true, &text, EvalKind::Raw).data.unwrap()["value"]["text"], "Hi");
        assert_eq!(decode_eval_response(true, &text, EvalKind::Snapshot).data.unwrap()["text"], "Hi");
        assert!(urls_match("https://Down.Example:443/path/", "https://down.example/path"));
        assert!(!urls_match("https://a.example/", "https://b.example/"));
    }
}
