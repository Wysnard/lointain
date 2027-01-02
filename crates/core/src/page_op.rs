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
enum EvalKind {
    /// `{ value }`: what the expression returned.
    Raw,
    /// The snapshot object as the page script built it.
    Snapshot,
    /// `{ text }`, or the script's error.
    Text,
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

/// A `Goto` waiting for its page to load.
#[derive(Debug, Clone)]
struct GotoWait {
    saw_loading: bool,
    /// `loading: false` came inside the grace window with no `loading: true` before it (the tab was
    /// already loading something): the wait ends on the first tick after the window.
    early_done: bool,
    started_ms: u64,
    /// The address this navigation replaces. Until it starts loading, a failure of that address is
    /// late news of the navigation before.
    prev_url: Option<String>,
    target_url: Option<String>,
    /// The failed address and when, while Chromium's `LoadFailedDetail` may still name the error.
    pending_fail: Option<(String, u64)>,
}

impl GotoWait {
    fn is_stale_fail(&self, fail_url: &str) -> bool {
        let is = |u: &Option<String>| u.as_deref().is_some_and(|u| !u.trim().is_empty() && urls_match(u, fail_url));
        !self.saw_loading && !fail_url.trim().is_empty() && is(&self.prev_url) && !is(&self.target_url)
    }
}

/// What the page was asked, and what its answer leads to.
#[derive(Debug, Clone)]
enum Step {
    Eval(EvalKind),
    Screenshot,
    ClickResolve { target: String },
    ClickFinish { target: String, meta: serde_json::Value },
    TypeFocus { target: String, text: String, submit: bool },
    TypeInsert { target: String, submit: bool, tag: String },
    StateReadback { enter: bool, data: serde_json::Value },
    TypeFinish { data: serde_json::Value },
    PressFinish { key: String },
    GotoWait(GotoWait),
    /// Is the loaded page Chromium's own error page (TLS, a blocked port)?
    GotoVerify,
    WaitPoll { spec: WaitSpec, next_check_ms: u64 },
    Timer { ms: u64 },
}

/// A page command in flight, in the live app (`ipc.rs`) or the hidden one (`cli.rs`).
#[derive(Debug, Clone)]
pub struct PageOp {
    /// 0 for a plain timer, which no tab ends.
    tab: u64,
    deadline_ms: u64,
    /// The CDP command whose answer it waits for.
    cdp: Option<u64>,
    step: Step,
}

/// What is still in flight, and what to do now.
type Next = (Option<PageOp>, Vec<OpEffect>);

fn done(resp: IpcResponse) -> Next {
    (None, vec![OpEffect::Complete(resp)])
}

fn fail(msg: impl Into<String>) -> Next {
    done(IpcResponse::err(msg))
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
    pub fn tab(&self) -> u64 {
        self.tab
    }

    pub fn deadline_ms(&self) -> u64 {
        self.deadline_ms
    }

    pub fn is_snapshot(&self) -> bool {
        matches!(self.step, Step::Eval(EvalKind::Snapshot))
    }

    /// Where the agent policy looks again before the answer `cdp_id` leads to a mouse event, text or
    /// Enter. Text Chromium could not put in (`ok` false) ends the command by itself, and no Enter follows.
    pub fn action_guard_stage(&self, cdp_id: u64, ok: bool) -> Option<ActionGuardStage> {
        match self.step {
            _ if self.cdp != Some(cdp_id) => None,
            Step::ClickResolve { .. } => Some(ActionGuardStage::BeforeClickDispatch),
            Step::TypeFocus { .. } => Some(ActionGuardStage::BeforeInsertText),
            Step::TypeInsert { submit: true, .. } if ok => Some(ActionGuardStage::BeforeSubmitEnter),
            Step::StateReadback { enter: true, .. } => Some(ActionGuardStage::BeforeSubmitEnter),
            _ => None,
        }
    }

    /// The address the page gave with the answer that leads to a mouse event, text or Enter (empty:
    /// it gave none). `None` when it was not asked, or when nothing follows its answer.
    pub fn answer_address(&self, ok: bool, raw: &str) -> Option<String> {
        let says = |v: serde_json::Value| v["page"].as_str().unwrap_or_default().to_string();
        match self.step {
            Step::ClickResolve { .. } | Step::TypeFocus { .. } => {
                extract_eval_value(ok, raw).ok().filter(|v| (v["ok"] == true && v["done"] != true) || v["elsewhere"] == true).map(says)
            }
            Step::StateReadback { enter: true, .. } => Some(extract_eval_value(ok, raw).map(says).unwrap_or_default()),
            _ => None,
        }
    }

    #[cfg(test)]
    fn start(tab: u64, req: PageRequest, now_ms: u64, next_id: &mut impl FnMut() -> u64) -> Next {
        Self::start_with_timeout(tab, req, None, None, now_ms, next_id)
    }

    /// Starts `req` on `tab`; nothing stays in flight when it is answered at once (a bad key).
    /// `timeout_override_ms`: the caller's own time for a command that has none of its own. `only_on`: the
    /// only address a click or a typing may act on ([`crate::agent_policy::TypeOriginPin::page`]).
    pub fn start_with_timeout(
        tab: u64,
        req: PageRequest,
        timeout_override_ms: Option<u64>,
        only_on: Option<&str>,
        now_ms: u64,
        next_id: &mut impl FnMut() -> u64,
    ) -> Next {
        let budget = |default_ms: u64| timeout_override_ms.map_or(default_ms, |ms| ms.clamp(WAIT_MIN_TIMEOUT_MS, MAX_OP_MS));
        let cdp_ms = budget(DEFAULT_CDP_TIMEOUT_MS);
        let mut ask = |js: &str| {
            let (id, eff) = eval_cdp(tab, js, next_id);
            (Some(id), vec![eff])
        };
        let ((cdp, mut effects), step, ms) = match req {
            PageRequest::Eval { expr } => (ask(&expr), Step::Eval(EvalKind::Raw), cdp_ms),
            PageRequest::Snapshot { interactive_only } => (ask(&snapshot_js(interactive_only)), Step::Eval(EvalKind::Snapshot), cdp_ms),
            PageRequest::Text { selector } => (ask(&text_js(selector.as_deref())), Step::Eval(EvalKind::Text), cdp_ms),
            PageRequest::Scroll { dir, amount, selector } => (ask(&scroll_js(&dir, amount, selector.as_deref())), Step::Eval(EvalKind::Scroll), cdp_ms),
            PageRequest::Click { target } => (ask(&resolve_target_js(&target, only_on)), Step::ClickResolve { target }, cdp_ms),
            PageRequest::Type { target, text, clear, submit } => {
                (ask(&focus_target_js(&target, clear, only_on)), Step::TypeFocus { target, text, submit }, cdp_ms)
            }
            PageRequest::Screenshot { full_page } => {
                let (id, eff) = screenshot_cdp(tab, full_page, next_id);
                ((Some(id), vec![eff]), Step::Screenshot, cdp_ms)
            }
            PageRequest::Press { key } => {
                let (id, effects) = match parse_key_combo(&key) {
                    Ok(spec) => press_cdp(tab, &spec, next_id),
                    Err(e) => return fail(e),
                };
                ((Some(id), effects), Step::PressFinish { key }, budget(PRESS_TIMEOUT_MS))
            }
            PageRequest::Goto { timeout_ms, prev_url, target_url } => {
                let wait = GotoWait { saw_loading: false, early_done: false, started_ms: now_ms, prev_url, target_url, pending_fail: None };
                ((None, vec![]), Step::GotoWait(wait), timeout_ms.clamp(GOTO_MIN_TIMEOUT_MS, MAX_OP_MS))
            }
            PageRequest::Wait { spec: WaitSpec::Ms { ms: 0 }, .. } => return done(IpcResponse::ok(serde_json::json!({ "waited_ms": 0 }))),
            PageRequest::Wait { spec: WaitSpec::Ms { ms }, .. } => {
                let ms = ms.min(MAX_OP_MS);
                let op = PageOp { tab: 0, deadline_ms: now_ms.saturating_add(ms), cdp: None, step: Step::Timer { ms } };
                return (Some(op), vec![OpEffect::WakeAfterMs(ms.min(POLL_WAKE_MS))]);
            }
            PageRequest::Wait { spec, timeout_ms } => {
                (ask(&wait_condition_js(&spec)), Step::WaitPoll { spec, next_check_ms: now_ms }, timeout_ms.clamp(WAIT_MIN_TIMEOUT_MS, MAX_OP_MS))
            }
        };
        effects.push(OpEffect::WakeAfterMs(POLL_WAKE_MS));
        (Some(PageOp { tab, deadline_ms: now_ms.saturating_add(ms), cdp, step }), effects)
    }

    fn stay(self) -> Next {
        (Some(self), vec![])
    }

    fn verify_goto(self, next_id: &mut impl FnMut() -> u64) -> Next {
        let (id, eff) = eval_cdp(self.tab, GOTO_VERIFY_JS, next_id);
        (Some(PageOp { cdp: Some(id), step: Step::GotoVerify, ..self }), vec![eff, OpEffect::WakeAfterMs(POLL_WAKE_MS)])
    }

    /// Takes one event at `now_ms`; nothing stays in flight once the command is answered.
    pub fn step(mut self, event: OpEvent<'_>, now_ms: u64, next_id: &mut impl FnMut() -> u64) -> Next {
        let ends = |tab: u64| tab != 0 && tab == self.tab;
        match event {
            OpEvent::Crashed { tab } if ends(tab) => fail(TAB_CRASHED),
            OpEvent::Closed { tab } if ends(tab) => fail("tab closed"),
            OpEvent::Slept { tab } if ends(tab) => fail(TAB_SLEPT),
            OpEvent::LoadFailed { tab, url } if tab == self.tab => {
                let Step::GotoWait(g) = &mut self.step else { return self.stay() };
                if g.is_stale_fail(url) {
                    return self.stay();
                }
                g.pending_fail = Some((url.to_string(), now_ms));
                (Some(self), vec![OpEffect::WakeAfterMs(LOAD_FAIL_DETAIL_WAIT_MS)])
            }
            OpEvent::LoadFailedDetail { tab, url, error } if tab == self.tab => {
                let Step::GotoWait(g) = &self.step else { return self.stay() };
                if g.is_stale_fail(url) {
                    return self.stay();
                }
                let fallback = g.pending_fail.as_ref().map_or("", |(u, _)| u);
                fail(format_load_failed([error, url, fallback].into_iter().find(|s| !s.trim().is_empty()).unwrap_or("")))
            }
            OpEvent::Loading { tab, loading } if tab == self.tab => {
                let Step::GotoWait(g) = &mut self.step else { return self.stay() };
                if loading {
                    (g.saw_loading, g.early_done) = (true, false);
                } else if let Some((url, _)) = &g.pending_fail {
                    // What finished loading is Chromium's own error page.
                    return fail(format_load_failed(url));
                } else if g.saw_loading || now_ms.saturating_sub(g.started_ms) > GOTO_GRACE_MS {
                    return self.verify_goto(next_id);
                } else {
                    g.early_done = true;
                }
                self.stay()
            }
            OpEvent::Tick => self.tick(now_ms, next_id),
            OpEvent::CdpResult { id, ok, result } if self.cdp == Some(id) => self.answered(ok, result, now_ms, next_id),
            _ => self.stay(),
        }
    }

    fn tick(mut self, now_ms: u64, next_id: &mut impl FnMut() -> u64) -> Next {
        if let Step::GotoWait(GotoWait { pending_fail: Some((url, at)), .. }) = &self.step {
            let waited = now_ms.saturating_sub(*at);
            if waited >= LOAD_FAIL_DETAIL_WAIT_MS || now_ms >= self.deadline_ms {
                return fail(format_load_failed(url));
            }
            return (Some(self), vec![OpEffect::WakeAfterMs(LOAD_FAIL_DETAIL_WAIT_MS - waited)]);
        }
        if now_ms >= self.deadline_ms {
            return fail(match self.step {
                Step::Timer { ms } => return done(IpcResponse::ok(serde_json::json!({ "waited_ms": ms }))),
                Step::GotoWait(_) => format!("{PAGE_TIMEOUT}: page load timed out"),
                Step::GotoVerify => format!("{PAGE_TIMEOUT}: the page loaded but is not answering (a dialog may be open)"),
                Step::WaitPoll { spec: WaitSpec::Selector { selector }, .. } => format!("{PAGE_TIMEOUT}: no match for selector {selector}"),
                Step::WaitPoll { spec: WaitSpec::Text { text }, .. } => format!("{PAGE_TIMEOUT}: text {text:?} did not appear"),
                Step::WaitPoll { spec: WaitSpec::Url { contains }, .. } => format!("{PAGE_TIMEOUT}: URL did not contain {contains:?}"),
                _ => PAGE_TIMEOUT.to_string(),
            });
        }
        let mut wake = POLL_WAKE_MS;
        match &self.step {
            Step::GotoWait(g) if g.early_done && now_ms.saturating_sub(g.started_ms) > GOTO_GRACE_MS => return self.verify_goto(next_id),
            Step::Timer { .. } => wake = wake.min(self.deadline_ms - now_ms),
            Step::WaitPoll { spec, next_check_ms } if self.cdp.is_none() => {
                if now_ms >= *next_check_ms {
                    let (id, eff) = eval_cdp(self.tab, &wait_condition_js(spec), next_id);
                    self.cdp = Some(id);
                    return (Some(self), vec![eff, OpEffect::WakeAfterMs(POLL_WAKE_MS)]);
                }
                wake = wake.min(next_check_ms - now_ms);
            }
            _ => {}
        }
        (Some(self), vec![OpEffect::WakeAfterMs(wake)])
    }

    /// The page's answer to the command in flight.
    fn answered(self, ok: bool, result: &str, now_ms: u64, next_id: &mut impl FnMut() -> u64) -> Next {
        let PageOp { tab, deadline_ms, step, .. } = self;
        // On to `step`, which waits for the answer to the command sent last.
        let to = |step: Step, (id, effects): (u64, Vec<OpEffect>)| (Some(PageOp { tab, deadline_ms, cdp: Some(id), step }), effects);
        let one = |(id, eff): (u64, OpEffect)| (id, vec![eff]);
        match step {
            Step::Eval(kind) => done(decode_eval_response(ok, result, kind)),
            Step::Screenshot => done(decode_screenshot_response(ok, result)),
            Step::ClickResolve { target } => match resolved_target(ok, result) {
                Ok(meta) => {
                    let (x, y) = target_point(&meta);
                    // `CLICK_JS` may have clicked by itself: then the page is only asked to answer once more.
                    let sent = if meta["done"] == true { one(eval_cdp(tab, "true", next_id)) } else { click_cdp(tab, x, y, next_id) };
                    to(Step::ClickFinish { target, meta }, sent)
                }
                Err(e) => fail(e),
            },
            Step::ClickFinish { target, meta } => {
                let mut data = serde_json::json!({ "clicked": true });
                for key in ["x", "y", "tag", "text", "was", "marked"] {
                    data[key] = meta[key].clone();
                }
                // A box to tick reports whether it is ticked now; anything else is just clicked.
                if ok && meta["ticks"] == true {
                    return to(Step::StateReadback { enter: false, data }, one(eval_cdp(tab, &state_js(&target), next_id)));
                }
                done(finished(ok, result, "click", data))
            }
            Step::TypeFocus { target, text, submit } => match resolved_target(ok, result) {
                Ok(v) => {
                    let tag = v["tag"].as_str().unwrap_or("").to_string();
                    to(Step::TypeInsert { target, submit, tag }, one(insert_text_cdp(tab, &text, next_id)))
                }
                Err(e) => fail(e),
            },
            Step::TypeInsert { target, submit, tag } => {
                let data = serde_json::json!({ "typed": true, "tag": tag });
                if ok {
                    return to(Step::StateReadback { enter: submit, data }, one(eval_cdp(tab, &state_js(&target), next_id)));
                }
                done(finished(ok, result, "type", data))
            }
            Step::StateReadback { enter, mut data } => {
                // A page that cannot be asked (e.g. navigated immediately) leaves the state unsaid.
                if let Ok(state) = resolved_target(ok, result) {
                    let key = if data["clicked"] == true { "checked" } else { "value" };
                    data[key] = state[key].clone();
                }
                if !enter {
                    return done(IpcResponse::ok(data));
                }
                let spec = parse_key_combo("Enter").expect("Enter is a valid key");
                to(Step::TypeFinish { data }, press_cdp(tab, &spec, next_id))
            }
            Step::TypeFinish { data } => done(finished(ok, result, "type", data)),
            Step::PressFinish { key } => done(finished(ok, result, "press", serde_json::json!({ "pressed": key }))),
            Step::GotoVerify if !ok => fail(format_load_failed(result)),
            Step::GotoVerify => match extract_eval_value(ok, result) {
                Ok(v) if v["ok"] == false => fail(format_load_failed(v["error"].as_str().unwrap_or("chrome-error"))),
                _ => (None, vec![OpEffect::CompleteGoto { tab }]),
            },
            Step::WaitPoll { spec, .. } => match (extract_eval_value(ok, result), &spec) {
                (Ok(serde_json::Value::Bool(true)), _) => done(IpcResponse::ok(serde_json::json!({ "matched": true, "spec": spec }))),
                (Err(e), WaitSpec::Selector { selector }) if e.contains("SyntaxError") || e.contains("not a valid selector") => {
                    fail(format!("invalid selector: {selector}"))
                }
                _ => {
                    let step = Step::WaitPoll { spec, next_check_ms: now_ms.saturating_add(WAIT_POLL_INTERVAL_MS) };
                    PageOp { tab, deadline_ms, cdp: None, step }.stay()
                }
            },
            // These two ask the page nothing.
            step @ (Step::GotoWait(_) | Step::Timer { .. }) => PageOp { tab, deadline_ms, cdp: None, step }.stay(),
        }
    }
}

// ---- CDP command builders --------------------------------------------------------------------

fn send(tab: u64, method: &str, params: serde_json::Value, next_id: &mut impl FnMut() -> u64) -> (u64, OpEffect) {
    let id = next_id();
    (id, OpEffect::SendCdp { id, tab, method: method.into(), params: params.to_string() })
}

/// A script for the page, whose value is the answer.
pub fn eval_cdp(tab: u64, expression: &str, next_id: &mut impl FnMut() -> u64) -> (u64, OpEffect) {
    send(tab, "Runtime.evaluate", serde_json::json!({ "expression": expression, "returnByValue": true, "awaitPromise": true }), next_id)
}

/// The three mouse events of a click, and the id of the last.
fn click_cdp(tab: u64, x: f64, y: f64, next_id: &mut impl FnMut() -> u64) -> (u64, Vec<OpEffect>) {
    let mut last = 0;
    let effects = [
        serde_json::json!({ "type": "mouseMoved", "x": x, "y": y }),
        serde_json::json!({ "type": "mousePressed", "x": x, "y": y, "button": "left", "clickCount": 1 }),
        serde_json::json!({ "type": "mouseReleased", "x": x, "y": y, "button": "left", "clickCount": 1 }),
    ]
    .map(|event| {
        let (id, eff) = send(tab, "Input.dispatchMouseEvent", event, next_id);
        last = id;
        eff
    });
    (last, effects.into())
}

fn insert_text_cdp(tab: u64, text: &str, next_id: &mut impl FnMut() -> u64) -> (u64, OpEffect) {
    send(tab, "Input.insertText", serde_json::json!({ "text": text }), next_id)
}

/// A key down and up, and the id of the last.
fn press_cdp(tab: u64, spec: &CdpKeySpec, next_id: &mut impl FnMut() -> u64) -> (u64, Vec<OpEffect>) {
    let up = serde_json::json!({
        "type": "keyUp",
        "modifiers": spec.modifiers,
        "key": spec.key,
        "code": spec.code,
        "windowsVirtualKeyCode": spec.windows_vk,
        "nativeVirtualKeyCode": spec.windows_vk,
    });
    let mut down = up.clone();
    down["type"] = "keyDown".into();
    if let Some(text) = &spec.text {
        (down["text"], down["unmodifiedText"]) = (text.as_str().into(), text.as_str().into());
    }
    let (_, down) = send(tab, "Input.dispatchKeyEvent", down, next_id);
    let (id, up) = send(tab, "Input.dispatchKeyEvent", up, next_id);
    (id, vec![down, up])
}

fn screenshot_cdp(tab: u64, full_page: bool, next_id: &mut impl FnMut() -> u64) -> (u64, OpEffect) {
    send(tab, "Page.captureScreenshot", serde_json::json!({ "format": "png", "captureBeyondViewport": full_page }), next_id)
}

// ---- Response & exception decoders -----------------------------------------------------------

/// Decodes a `Runtime.evaluate` response payload into its JS value or error description.
fn extract_eval_value(ok: bool, raw: &str) -> Result<serde_json::Value, String> {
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
fn target_point(v: &serde_json::Value) -> (f64, f64) {
    (v.get("x").and_then(|n| n.as_f64()).unwrap_or(0.0), v.get("y").and_then(|n| n.as_f64()).unwrap_or(0.0))
}

/// Formats the final response for a click, type, or press (`verb`): `data` when `ok`, else
/// `<verb> failed: <raw>`.
fn finished(ok: bool, raw: &str, verb: &str, data: serde_json::Value) -> IpcResponse {
    if ok { IpcResponse::ok(data) } else { IpcResponse::err(format!("{verb} failed: {raw}")) }
}

/// Turns a `Runtime.evaluate` answer into the [`IpcResponse`] for a page command.
fn decode_eval_response(ok: bool, raw: &str, kind: EvalKind) -> IpcResponse {
    let refused = |v: &serde_json::Value, why: &str| IpcResponse::err(v["error"].as_str().unwrap_or(why));
    match (extract_eval_value(ok, raw), kind) {
        (Err(e), _) => IpcResponse::err(e),
        (Ok(v), EvalKind::Raw) => IpcResponse::ok(serde_json::json!({ "value": v })),
        (Ok(v), EvalKind::Text) if v["ok"] == false => refused(&v, "text extraction failed"),
        (Ok(v), EvalKind::Scroll) if v["ok"] == false => refused(&v, "scroll failed"),
        (Ok(v), EvalKind::Text) => IpcResponse::ok(serde_json::json!({ "text": v["text"].as_str().unwrap_or("") })),
        (Ok(v), EvalKind::Snapshot | EvalKind::Scroll) => IpcResponse::ok(v),
    }
}

/// Decodes a `Page.captureScreenshot` response into `{ data_base64 }` or an error.
fn decode_screenshot_response(ok: bool, raw: &str) -> IpcResponse {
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
        let state = |enter| PageOp { tab: 1, deadline_ms: 1, cdp: Some(1), step: Step::StateReadback { enter, data: serde_json::json!({}) } };
        assert_eq!(state(true).answer_address(true, &gone).as_deref(), Some("https://a.example/"));
        assert_eq!(state(true).answer_address(false, "context destroyed").as_deref(), Some(""));
        assert_eq!(state(false).answer_address(true, &here), None, "no Enter follows");
        let insert = PageOp { tab: 1, deadline_ms: 1, cdp: Some(1), step: Step::TypeInsert { target: "#q".into(), submit: true, tag: String::new() } };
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
        assert_eq!(decode_eval_response(true, &failed, EvalKind::Text).error.as_deref(), Some("text extraction failed"));
        assert_eq!(decode_eval_response(true, &failed, EvalKind::Scroll).error.as_deref(), Some("scroll failed"));
        let text = eval_json(serde_json::json!({ "ok": true, "text": "Hi" }));
        assert_eq!(decode_eval_response(true, &text, EvalKind::Text).data.unwrap(), serde_json::json!({ "text": "Hi" }));
        assert_eq!(decode_eval_response(true, &text, EvalKind::Raw).data.unwrap()["value"]["text"], "Hi");
        assert_eq!(decode_eval_response(true, &text, EvalKind::Snapshot).data.unwrap()["text"], "Hi");
        assert!(urls_match("https://Down.Example:443/path/", "https://down.example/path"));
        assert!(!urls_match("https://a.example/", "https://b.example/"));
    }
}
