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

/// Side effect emitted by [`PageOp::start_with_timeout`] or [`PageOp::step`] for the adapter to execute.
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
    use serde_json::{Value, json};

    fn eval_json(v: Value) -> String {
        json!({ "result": { "type": "object", "value": v } }).to_string()
    }

    /// A command on tab 1, and what its last step asked for.
    struct Run {
        op: Option<PageOp>,
        effects: Vec<OpEffect>,
        next: u64,
    }

    impl Run {
        fn new(req: PageRequest) -> Self {
            Self::within(req, None)
        }

        fn within(req: PageRequest, timeout_ms: Option<u64>) -> Self {
            let mut next = 0;
            let (op, effects) = PageOp::start_with_timeout(1, req, timeout_ms, None, 0, &mut || {
                next += 1;
                next
            });
            Self { op, effects, next }
        }

        fn hears(&mut self, event: OpEvent<'_>, now_ms: u64) -> &mut Self {
            let op = self.op.take().expect("still in flight");
            (self.op, self.effects) = op.step(event, now_ms, &mut || {
                self.next += 1;
                self.next
            });
            self
        }

        fn ticks(&mut self, now_ms: u64) -> &mut Self {
            self.hears(OpEvent::Tick, now_ms)
        }

        fn loading(&mut self, loading: bool, now_ms: u64) -> &mut Self {
            self.hears(OpEvent::Loading { tab: 1, loading }, now_ms)
        }

        /// Chromium's answer to the last command, by its id.
        fn answers(&mut self, ok: bool, result: &str, now_ms: u64) -> &mut Self {
            self.hears(OpEvent::CdpResult { id: self.next, ok, result }, now_ms)
        }

        fn says(&mut self, v: Value, now_ms: u64) -> &mut Self {
            self.answers(true, &eval_json(v), now_ms)
        }

        fn sent(&self) -> Vec<(&str, Value)> {
            let sent = |e| match e {
                &OpEffect::SendCdp { ref method, ref params, .. } => Some((method.as_str(), serde_json::from_str(params).unwrap())),
                _ => None,
            };
            self.effects.iter().filter_map(sent).collect()
        }

        fn methods(&self) -> Vec<&str> {
            self.sent().into_iter().map(|(method, _)| method).collect()
        }

        fn deadline(&self) -> u64 {
            self.op.as_ref().unwrap().deadline_ms()
        }

        /// Nothing is sent and nothing answered.
        fn waits(&self) -> bool {
            self.op.is_some() && self.effects.iter().all(|e| matches!(e, OpEffect::WakeAfterMs(_)))
        }

        fn arrived(&self) -> bool {
            self.op.is_none() && matches!(self.effects[..], [OpEffect::CompleteGoto { tab: 1 }])
        }

        fn answer(&self) -> Result<Value, &str> {
            assert!(self.op.is_none());
            let [OpEffect::Complete(r)] = &self.effects[..] else { panic!("{:?}", self.effects) };
            r.error.as_deref().map_or_else(|| Ok(r.data.clone().unwrap()), Err)
        }
    }

    fn click() -> PageRequest {
        PageRequest::Click { target: "#b".into() }
    }

    fn typing() -> PageRequest {
        PageRequest::Type { target: "#b".into(), text: "abc".into(), clear: true, submit: true }
    }

    fn goto(prev: Option<&str>, target: Option<&str>) -> PageRequest {
        PageRequest::Goto { timeout_ms: 2000, prev_url: prev.map(Into::into), target_url: target.map(Into::into) }
    }

    fn wait(spec: WaitSpec) -> PageRequest {
        PageRequest::Wait { spec, timeout_ms: 2000 }
    }

    #[test]
    fn check_automatable_tab_rejects_all_native_and_internal_urls() {
        for url in ["https://example.com", "http://127.0.0.1:8080/page", "about:blank"] {
            assert!(check_automatable_tab(url).is_ok(), "{url}");
        }
        for (url, page) in [
            ("lointain://settings", "settings"),
            ("lointain://settings/extensions?id=abc", "settings"),
            ("lointain://history", "history"),
            ("lointain://custom/sub", "custom"),
        ] {
            assert_eq!(check_automatable_tab(url).unwrap_err(), format!("cannot run page automation on native lointain://{page} tab"));
        }
    }

    #[test]
    fn a_click_presses_where_the_element_is_and_says_whether_a_box_is_ticked() {
        let mut run = Run::new(click());
        assert_eq!((run.methods(), run.deadline()), (vec!["Runtime.evaluate"], 15_000));
        run.says(json!({ "ok": true, "x": 12.5, "y": 34.0, "tag": "input", "text": "Agree", "ticks": true, "was": false, "marked": true }), 100);
        let button = |kind: &str| json!({ "type": kind, "x": 12.5, "y": 34.0, "button": "left", "clickCount": 1 });
        let mouse = [json!({ "type": "mouseMoved", "x": 12.5, "y": 34.0 }), button("mousePressed"), button("mouseReleased")];
        assert_eq!(run.sent(), mouse.map(|params| ("Input.dispatchMouseEvent", params)));
        // The answers to the first two are not the one it waits for.
        let last = run.next;
        for id in [last - 2, last - 1] {
            assert!(run.hears(OpEvent::CdpResult { id, ok: true, result: "{}" }, 120).waits());
        }
        assert_eq!(run.answers(true, "{}", 150).methods(), ["Runtime.evaluate"]);
        assert_eq!(run.deadline(), 15_000, "one time for all its steps");
        let data = json!({ "clicked": true, "x": 12.5, "y": 34.0, "tag": "input", "text": "Agree", "was": false, "marked": true, "checked": true });
        assert_eq!(run.says(json!({ "ok": true, "checked": true }), 200).answer(), Ok(data));

        // The script may have clicked by itself: no mouse, and a place only if it gave one.
        let mut run = Run::new(click());
        assert_eq!(run.says(json!({ "ok": true, "done": true }), 50).sent()[0].1["expression"], "true");
        let none = json!({ "clicked": true, "x": null, "y": null, "tag": null, "text": null, "was": null, "marked": null });
        assert_eq!(run.says(json!(true), 100).answer(), Ok(none));
    }

    #[test]
    fn a_typing_puts_the_text_in_reads_the_field_and_only_then_presses_enter() {
        let mut run = Run::new(typing());
        assert_eq!((run.methods(), run.deadline()), (vec!["Runtime.evaluate"], 15_000));
        assert_eq!(run.says(json!({ "ok": true }), 50).sent(), [("Input.insertText", json!({ "text": "abc" }))]);
        assert_eq!(run.answers(true, "{}", 100).methods(), ["Runtime.evaluate"]);
        run.says(json!({ "ok": true, "value": "abc" }), 150);
        let keys = run.sent();
        assert_eq!(keys.iter().map(|k| (k.1["type"].as_str().unwrap(), k.1["key"].as_str().unwrap())).collect::<Vec<_>>(), [("keyDown", "Enter"), ("keyUp", "Enter")]);
        assert_eq!(run.deadline(), 15_000, "one time for all its steps");
        assert_eq!(run.answers(true, "{}", 200).answer(), Ok(json!({ "typed": true, "tag": "", "value": "abc" })));
    }

    /// A page that cannot be asked what came of it (it went elsewhere at once) leaves that unsaid, and Enter
    /// is pressed all the same.
    #[test]
    fn a_page_gone_before_it_is_read_again_leaves_the_state_unsaid() {
        let mut run = Run::new(click());
        run.says(json!({ "ok": true, "x": 1, "y": 2, "ticks": true }), 10).answers(true, "{}", 20);
        assert!(run.answers(false, "context destroyed", 30).answer().unwrap().get("checked").is_none());
        let mut run = Run::new(typing());
        run.says(json!({ "ok": true, "tag": "input" }), 10).answers(true, "{}", 20);
        assert_eq!(run.answers(false, "gone", 30).methods().len(), 2);
        assert_eq!(run.answers(true, "{}", 40).answer(), Ok(json!({ "typed": true, "tag": "input" })));
    }

    /// An answer that is a refusal ends the command there: nothing more is sent to the page.
    #[test]
    fn a_refused_step_ends_the_command_and_sends_nothing_more() {
        let found = || (true, eval_json(json!({ "ok": true, "x": 1, "y": 2, "ticks": true, "tag": "input" })));
        let gone = || (true, eval_json(json!({ "ok": false, "error": "element not found: #b" })));
        let lost = || (false, "lost".to_string());
        for (req, answers, why) in [
            (click(), vec![gone()], "element not found: #b"),
            (click(), vec![found(), lost()], "click failed: lost"),
            (typing(), vec![gone()], "element not found: #b"),
            (typing(), vec![found(), lost()], "type failed: lost"),
            (typing(), vec![found(), found(), found(), lost()], "type failed: lost"),
            (PageRequest::Press { key: "Enter".into() }, vec![lost()], "press failed: lost"),
        ] {
            let mut run = Run::new(req);
            assert!(matches!(run.effects.last(), Some(OpEffect::WakeAfterMs(_))), "a command in flight asks for a wake");
            for (ok, result) in &answers {
                run.answers(*ok, result, 1);
            }
            assert_eq!(run.answer(), Err(why));
        }
    }

    /// `loading: false` may be late news of what the tab was doing before: it counts after the page was seen
    /// to load, or once the grace is over.
    #[test]
    fn a_goto_arrives_when_its_own_page_has_loaded() {
        let here = || json!({ "ok": true });
        let mut run = Run::new(goto(None, None));
        assert!(run.loading(false, GOTO_GRACE_MS).waits());
        assert!(run.loading(true, 160).waits());
        assert_eq!(run.loading(false, 170).sent()[0].1["expression"], GOTO_VERIFY_JS);
        assert!(run.says(here(), 175).arrived());

        // The tab was already loading, and nothing more is said of it.
        let mut run = Run::new(goto(None, None));
        assert!(run.loading(false, 80).waits() && run.ticks(GOTO_GRACE_MS).waits());
        assert_eq!(run.ticks(GOTO_GRACE_MS + 1).methods(), ["Runtime.evaluate"]);
        assert!(run.says(here(), 155).arrived());

        let mut run = Run::new(goto(None, None));
        assert!(run.loading(false, GOTO_GRACE_MS + 1).says(here(), 155).arrived());
    }

    #[test]
    fn a_goto_that_does_not_arrive_says_why() {
        const DOWN: &str = "https://down.example/";
        let failed = |tab| OpEvent::LoadFailed { tab, url: DOWN };
        let named = |error| OpEvent::LoadFailedDetail { tab: 1, url: DOWN, error };
        let ends = |events: &[(OpEvent<'_>, u64)], why: &str| {
            let mut run = Run::new(goto(None, None));
            let (last, before) = events.split_last().unwrap();
            for &(event, now) in before {
                assert!(run.hears(event, now).waits(), "{event:?}");
            }
            assert_eq!(run.hears(last.0, last.1).answer(), Err(why));
        };
        let [loaded, loads] = [false, true].map(|loading| OpEvent::Loading { tab: 1, loading });
        // Chromium names the error right after it says that the load failed.
        ends(&[(failed(9), 10), (failed(1), 20), (named("ERR_NAME_NOT_RESOLVED"), 21)], "page load failed: ERR_NAME_NOT_RESOLVED");
        // With no name, what then finishes loading is its error page.
        ends(&[(failed(1), 20), (loaded, 25)], "page load failed: https://down.example/");
        ends(&[(failed(1), 20), (OpEvent::Tick, 50), (OpEvent::Tick, 70)], "page load failed: https://down.example/");
        ends(&[(OpEvent::LoadFailedDetail { tab: 1, url: "  ", error: "  " }, 5)], "page load failed");
        ends(&[(loads, 5), (OpEvent::Tick, 2000)], "timed out waiting for page response: page load timed out");

        // Loaded, but Chromium's own error page (a certificate), or one that does not answer.
        let mut run = Run::new(goto(None, None));
        run.loading(false, 151);
        assert_eq!(run.says(json!({ "ok": false, "error": "ERR_SSL_PROTOCOL_ERROR" }), 155).answer(), Err("page load failed: ERR_SSL_PROTOCOL_ERROR"));
        let mut run = Run::new(goto(None, None));
        let hint = "timed out waiting for page response: the page loaded but is not answering (a dialog may be open)";
        assert_eq!(run.loading(false, 151).ticks(2000).answer(), Err(hint));
    }

    /// The failure of the page being left is not this navigation's, until it starts loading.
    #[test]
    fn a_goto_ignores_late_news_of_the_page_it_replaces() {
        const OLD: &str = "https://old.example/";
        let refused = OpEvent::LoadFailedDetail { tab: 1, url: OLD, error: "ERR_CONNECTION_REFUSED" };
        let mut run = Run::new(goto(Some(OLD), Some("https://new.example/")));
        assert!(run.hears(OpEvent::LoadFailed { tab: 1, url: "https://old.example" }, 10).effects.is_empty());
        assert!(run.hears(refused, 11).effects.is_empty());
        assert!(run.loading(true, 15).hears(OpEvent::LoadFailed { tab: 1, url: OLD }, 16).waits());
        assert_eq!(run.hears(refused, 17).answer(), Err("page load failed: ERR_CONNECTION_REFUSED"), "sent back to it, and it is down");

        // The same address asked for again, however it is written.
        let mut run = Run::new(goto(Some(OLD), Some("https://Old.example:443/")));
        assert_eq!(run.hears(refused, 11).answer(), Err("page load failed: ERR_CONNECTION_REFUSED"));
        assert!(urls_match("https://Down.Example:443/path/", "https://down.example/path") && !urls_match(OLD, "https://new.example/"));
    }

    #[test]
    fn a_command_ends_with_its_tab_and_not_with_another() {
        let read = [
            PageRequest::Eval { expr: "1".into() },
            PageRequest::Snapshot { interactive_only: false },
            PageRequest::Text { selector: None },
            PageRequest::Scroll { dir: ScrollDir::Down, amount: 100, selector: None },
            PageRequest::Screenshot { full_page: false },
            PageRequest::Press { key: "Enter".into() },
            wait(WaitSpec::Selector { selector: "#x".into() }),
            click(),
            typing(),
            goto(None, None),
        ];
        let ends: [(fn(u64) -> OpEvent<'static>, &str); 3] = [
            (|tab| OpEvent::Crashed { tab }, TAB_CRASHED),
            (|tab| OpEvent::Closed { tab }, "tab closed"),
            (|tab| OpEvent::Slept { tab }, TAB_SLEPT),
        ];
        for (end, why) in ends {
            for req in &read {
                let mut run = Run::new(req.clone());
                // A load that fails is only a `goto`'s business.
                if !matches!(req, PageRequest::Goto { .. }) {
                    assert!(run.hears(OpEvent::LoadFailed { tab: 1, url: "https://x.example/" }, 5).effects.is_empty());
                    assert!(run.hears(OpEvent::LoadFailedDetail { tab: 1, url: "https://x.example/", error: "ERR_FAILED" }, 6).effects.is_empty());
                }
                assert!(run.hears(end(9), 10).effects.is_empty(), "{req:?}");
                assert_eq!(run.hears(end(1), 20).answer(), Err(why), "{req:?}");
            }
            let mut loaded = Run::new(goto(None, None));
            assert_eq!(loaded.loading(false, 151).hears(end(1), 152).answer(), Err(why), "asked where it is");
            // A timer is no tab's.
            let mut timer = Run::new(wait(WaitSpec::Ms { ms: 200 }));
            assert!(timer.hears(end(1), 10).waits() && timer.hears(end(0), 20).waits());
            assert_eq!(timer.ticks(200).answer(), Ok(json!({ "waited_ms": 200 })));
        }
    }

    #[test]
    fn a_wait_asks_again_until_it_holds() {
        let mut run = Run::new(wait(WaitSpec::Text { text: "hi".into() }));
        assert!(run.says(json!(false), 10).effects.is_empty());
        assert!(run.ticks(50).waits());
        assert_eq!(run.ticks(10 + WAIT_POLL_INTERVAL_MS).methods(), ["Runtime.evaluate"]);
        assert_eq!(run.says(json!(true), 120).answer().unwrap()["matched"], true);

        for (spec, why) in [
            (WaitSpec::Selector { selector: "#never".into() }, "no match for selector #never"),
            (WaitSpec::Text { text: "hi".into() }, "text \"hi\" did not appear"),
            (WaitSpec::Url { contains: "/done".into() }, "URL did not contain \"/done\""),
        ] {
            assert_eq!(Run::new(wait(spec)).ticks(2000).answer(), Err(format!("{PAGE_TIMEOUT}: {why}").as_str()));
        }
        // A "no" each time does not give it more time.
        let mut run = Run::new(wait(WaitSpec::Text { text: "hi".into() }));
        assert_eq!(run.says(json!(false), 1990).ticks(2000).answer(), Err(format!("{PAGE_TIMEOUT}: text \"hi\" did not appear").as_str()));
        // No selector at all: it would never hold.
        let syntax = json!({ "exceptionDetails": { "exception": { "description": "SyntaxError: '###' is not a valid selector." } } }).to_string();
        let mut run = Run::new(wait(WaitSpec::Selector { selector: "###".into() }));
        assert_eq!(run.answers(true, &syntax, 10).answer(), Err("invalid selector: ###"));
        assert_eq!(Run::new(wait(WaitSpec::Ms { ms: 0 })).answer(), Ok(json!({ "waited_ms": 0 })));
    }

    #[test]
    fn a_press_sends_the_key_down_and_up_with_its_modifiers() {
        let mut run = Run::new(PageRequest::Press { key: "ctrl+shift+k".into() });
        let keys = run.sent();
        for (key, kind) in keys.iter().zip(["keyDown", "keyUp"]) {
            assert_eq!((key.0, &key.1["type"], &key.1["modifiers"], &key.1["code"]), ("Input.dispatchKeyEvent", &json!(kind), &json!(10), &json!("KeyK")));
        }
        assert_eq!(keys.len(), 2);
        assert_eq!(run.answers(true, "{}", 10).answer(), Ok(json!({ "pressed": "ctrl+shift+k" })));
        assert!(Run::new(PageRequest::Press { key: "badmod+x".into() }).answer().unwrap_err().contains("unknown key modifier"));
        assert_eq!(Run::new(PageRequest::Press { key: "Enter".into() }).ticks(PRESS_TIMEOUT_MS).answer(), Err(PAGE_TIMEOUT));
    }

    #[test]
    fn every_command_has_its_time_within_bounds() {
        let eval = || PageRequest::Eval { expr: "1".into() };
        let press = || PageRequest::Press { key: "Enter".into() };
        let timed = |timeout_ms| [PageRequest::Goto { timeout_ms, prev_url: None, target_url: None }, PageRequest::Wait { spec: WaitSpec::Text { text: "a".into() }, timeout_ms }];
        let [short_goto, short_wait] = timed(50);
        let [long_goto, long_wait] = timed(999_999);
        for (req, own, deadline) in [
            (eval(), None, 15_000),
            (eval(), Some(4_000), 4_000),
            (eval(), Some(40_000), 40_000),
            (PageRequest::Snapshot { interactive_only: true }, None, 15_000),
            (PageRequest::Text { selector: None }, None, 15_000),
            (PageRequest::Scroll { dir: ScrollDir::Down, amount: 1, selector: None }, None, 15_000),
            (PageRequest::Screenshot { full_page: false }, None, 15_000),
            (press(), None, 10_000),
            (press(), Some(99_000), MAX_OP_MS),
            (short_goto, None, 1_000),
            (long_goto, None, MAX_OP_MS),
            (short_wait, None, 500),
            (long_wait, None, MAX_OP_MS),
            (wait(WaitSpec::Ms { ms: 999_999 }), None, MAX_OP_MS),
        ] {
            assert_eq!(Run::within(req.clone(), own).deadline(), deadline, "{req:?}");
        }
    }

    #[test]
    fn the_script_sent_is_about_what_was_asked() {
        let (dir, selector) = (ScrollDir::Down, Some("#s"));
        for (req, script) in [
            (PageRequest::Snapshot { interactive_only: true }, snapshot_js(true)),
            (PageRequest::Text { selector: selector.map(Into::into) }, text_js(selector)),
            (PageRequest::Scroll { dir: dir.clone(), amount: 7, selector: selector.map(Into::into) }, scroll_js(&dir, 7, selector)),
            (click(), resolve_target_js("#b", None)),
            (typing(), focus_target_js("#b", true, None)),
            (PageRequest::Type { target: "#b".into(), text: "a".into(), clear: false, submit: false }, focus_target_js("#b", false, None)),
        ] {
            assert_eq!(Run::new(req.clone()).sent()[0].1["expression"], script, "{req:?}");
        }
    }

    #[test]
    fn which_requests_are_page_commands() {
        let wait = IpcRequest::Wait { tab: Some(3), spec: WaitSpec::Ms { ms: 5 }, timeout_ms: 500 };
        let (tab, timer) = PageRequest::try_from_ipc(wait).unwrap();
        assert!(tab == Some(3) && !timer.needs_tab());
        let (tab, click) = PageRequest::try_from_ipc(IpcRequest::Click { tab: Some(3), target: "@e1".into() }).unwrap();
        assert!(tab == Some(3) && click.needs_tab());
        assert!(PageRequest::try_from_ipc(IpcRequest::Status).is_err());
        assert!(PageRequest::try_from_ipc(IpcRequest::Goto { tab: None, url: "https://a.example/".into(), timeout_ms: 1000 }).is_err());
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
        let said = eval_json;
        let here = said(serde_json::json!({ "ok": true, "page": "https://a.example/" }));
        let gone = said(serde_json::json!({ "ok": false, "error": "element not found: #q", "page": "https://a.example/" }));
        let start = |req| Run::new(req).op.unwrap();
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

        // A script's own refusal, its words or ours; what it says otherwise.
        let failed = eval_json(json!({ "ok": false }));
        for (kind, why) in [(EvalKind::Text, "text extraction failed"), (EvalKind::Scroll, "scroll failed")] {
            assert_eq!(decode_eval_response(true, &failed, kind).error.as_deref(), Some(why));
            assert_eq!(decode_eval_response(true, &eval_json(json!({ "ok": false, "error": "no" })), kind).error.as_deref(), Some("no"));
        }
        let text = json!({ "ok": true, "text": "Hi" });
        for (kind, data) in [(EvalKind::Text, json!({ "text": "Hi" })), (EvalKind::Raw, json!({ "value": text })), (EvalKind::Snapshot, text.clone()), (EvalKind::Scroll, text.clone())] {
            assert_eq!(decode_eval_response(true, &eval_json(text.clone()), kind), IpcResponse::ok(data));
        }
        assert_eq!(resolved_target(true, &eval_json(json!({}))).unwrap_err(), "element not found");
        assert_eq!(resolved_target(false, "boom").unwrap_err(), "CDP error: boom");
        assert!(Run::new(PageRequest::Snapshot { interactive_only: true }).op.unwrap().is_snapshot());
        assert_eq!(Run::new(PageRequest::Screenshot { full_page: true }).sent()[0].1["captureBeyondViewport"], true);
    }
}
