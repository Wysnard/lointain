# Track D — Shared Page Automation Design Plan (PR D2 & PR D3)

Single source of truth for **PR D2** (shared page automation operation state machine) and **PR D3** (consolidated agent authorization, validation, revalidation, egress, and sanitization policy), backed by the executable characterization suite in [`crates/app/tests/engine_replay/page_automation.rs`](../../crates/app/tests/engine_replay/page_automation.rs), [`crates/core/src/page_sanitize.rs`](../../crates/core/src/page_sanitize.rs), and [`crates/app/src/ipc.rs`](../../crates/app/src/ipc.rs).

### Quick Run Commands

```sh
# Fast characterization & parity suite (~3 s)
cargo test -p lointain-core --lib page_op::
cargo test -p lointain --features tooling --test engine_replay -- page_automation::
cargo test -p lointain --features tooling --test engine_replay -- page_automation::drift_
cargo test -p lointain-core --lib page_sanitize::

# Full workspace verification (note: `rank_perf_200_tabs_2000_history` in `lointain-core` has a
# 650 us default wall-clock budget and can flake on a busy Mac; set LOINTAIN_PERF_RANK_US=2500 as in scripts/ci-test.sh)
LOINTAIN_PERF_RANK_US=2500 cargo test -p lointain-core
cargo test -p lointain --features tooling --lib
cargo test -p lointain --features tooling --test engine_replay --test ui_flows --test perf_gate
cargo test -p lointain --features tooling --test whole_app -- cli_ipc
cargo check --workspace --tests
```

---

## 1. Live vs Headless Drift Disposition (18 Unified Parity + 2 Fail-Closed Headless Refusals + 6 Other Intentional = 8 Intentional Differences)

### Accidental drift resolved in PR D2

Every row below has been resolved in PR D2 (`crates/core/src/page_op.rs`, `crates/app/src/ipc.rs`, `crates/app/src/state/events.rs`, `crates/app/src/sleep.rs`, and `crates/app/src/cli.rs` `HeadlessWorld`). Section C of `page_automation.rs` (`drift_01_*` .. `drift_20_*`) enforces live-vs-headless parity on the **18 unified behaviors** (`drift_01`–`drift_14`, `drift_17`–`drift_20`) and fail-closed headless refusal on the **2 environment-boundary rows** (`drift_15` private browsing, `drift_16` native `lointain://` navigation — also listed as Intentional #7 and #8 below).

| # / Area | Unified D2 Behavior (Implemented) | Where | Proof | Pre-D2 Live (`ipc.rs`) | Pre-D2 Headless (`cli.rs`) |
|---|---|---|---|---|---|
| 1. `Click` metadata & coords | Unified `ClickResult` (`was`, `marked`, `x`/`y` as `Option<f64>`) | Shared `PageOp` | Tested | Emits `was`/`marked`; `null` if `x`/`y` absent | Omits `was`/`marked`; `0.0` via `target_point` |
| 2. `Click` checkbox readback | Run `state_js` when `ticks == true` (`checked`) | Shared `PageOp` | Tested | Runs `state_js` -> `checked` | Skips `state_js` (`checked` absent) |
| 3. `Type` readback & `tag` | Run `state_js` before Enter; normalize missing `tag` to `""` | Shared `PageOp` | Tested | Runs `state_js` (`value`); missing `tag` -> `""` | Skips `state_js`; missing `tag` -> `null` |
| 4. `Type+submit` failed `insertText` | Fail closed `"type failed: ..."` with 0 Enter keys | Shared `PageOp` | Tested | Checks `TypeInsert`, errors without Enter | Batches `insertText`+Enter; checks only Enter `keyUp` -> `ok: true` |
| 5. `Text` fallback error | Standardize on `"text extraction failed"` | Shared `PageOp` | Tested | `"text extraction failed"` | `"selector not found"` |
| 6. `Goto` unknown `tab: Some(id)` | Fail closed `"tab {id} not found"` | `HeadlessWorld` | Tested | Errors `"tab {id} not found"` | Silently creates new tab |
| 7. `Goto` non-active existing tab | Select target tab on non-agent `Goto` (agent `Goto` stays out-of-view) | `HeadlessWorld` | Tested | Selects target tab (`s.select(id)`) | Leaves `self.active` unchanged |
| 8. `page_tab` unknown `tab: Some(id)` | Reject `"tab {id} not found"` before emitting CDP | `HeadlessWorld` | Tested | Errors upfront (0 CDP) | Sends CDP to unknown tab ID |
| 9. No-active-tab wording | Standardize on actionable ``"no active tab; run `goto <url>` first"`` / `"no active tab to close"` | Shared `page_op::NO_ACTIVE_TAB` + `HeadlessWorld` + `Live ipc.rs` | Tested | `"no active tab"` / `"no active tab to close"` | `"no active tab; run \`goto <url>\` first"` / `"no active tab"` |
| 10. Timeouts & step budgets | Unify on `PAGE_TIMEOUT` prefix with contextual detail (`: page load timed out`, `: the page loaded but is not answering (a dialog may be open)` for `GotoVerify`, `: no match for selector ...`, `: text ... did not appear`, `: URL did not contain ...`), CLI parse-time 60 s cap on `--timeout` & `wait --ms` (exit 2), `IpcRequest::WithTimeout` honoring `--timeout` for all 10 page commands, shared 15 s Click/Type default, 10 s Press default, immediate `"invalid selector: ..."` on invalid CSS in `wait --selector`, CLI `page_socket_wait` +2 s margin, and plain busy-session timeout messages (`IpcError::Timeout`) | Shared `PageOp` + `Live ipc.rs` + `HeadlessWorld` + CLI client | Tested (`page_op::` + `cli::tests::*` + `page_automation::`) | `PAGE_TIMEOUT`; 60 s cap; shared 15 s; 10 s Press | 3 distinct timeout strings; no 60 s cap; fresh 15 s/step; 3 s Wait poll |
| 11. `Goto` `TabInfo.loading` | Update `tab.loading = false` before replying -> `loading: false`, and keep `HeadlessTab.pending_url` separate so timed-out `goto` leaves `tabs` on the committed URL | `Live ipc.rs` + `HeadlessWorld` | Tested | Fires `ipc::on_loading` before `tab.loading = false` -> `true` | `drain()` updates `tab.loading = false` first -> `false`; overwrote `tab.url` before commit |
| 12. `Close` next active tab | Track deterministic tab order (`Vec<u64>`) in `HeadlessWorld` | `HeadlessWorld` | Tested | Deterministic neighbour (`Browser::close_tab`) | Non-deterministic `HashMap::keys().next()` |
| 13. Premature `loading: false` | Set `saw_loading` only from real `Event::Loading { loading: true }`; if `loading: false` arrives inside the 150 ms grace window on an already-loading tab (`early_done`), finish on the first `Tick` after grace unless `loading: true` follows | Shared `PageOp` + `HeadlessWorld` | Tested | Ignores `loading: false` until `loading: true` or 150 ms | Pre-sets `tab.loading = true`, so turn-2 `loading: false` bypasses 300 ms guard |
| 14. Unknown `space` on `Tabs` & `Open` | Reject any `space` other than `None` / `Some("Headless")` with `"space '{x}' not found"` | `HeadlessWorld` | Tested | Errors `"space '{x}' not found"` | Silently ignores `space` and returns `ok: true` |
| 15. `Open { private: true }` & timeout swallow | Fail closed `"private browsing is not supported in headless mode"` (timeout swallow removed by Drift 20) | `HeadlessWorld` | Tested + Source (`HeadlessWorld::respond`) | Opens real private tab (`private: true`) | Silently returns `private: false`; swallows `wait_load` errors |
| 16. `Goto lointain://settings` | Headless refuses `"cannot open native lointain:// tab in headless mode"`; live completes immediately with `TabInfo` (no `GotoWait`) | `HeadlessWorld` + `Live ipc.rs` | Tested | Opens native Rune tab, then `GotoWait` times out after 1 s (`PAGE_TIMEOUT`) | Forwards `lointain://settings` to Chromium |
| 17. Page ops on `lointain://` tab | Refuse `"cannot run page automation on native lointain://... tab"` before CDP | Shared guard (`HeadlessWorld` + `Live ipc.rs`) | Tested | Refuses with 0 CDP | Sends CDP to Chromium |
| 18. `Event::OpenTab` (`target=_blank`) | Handle `Event::OpenTab` in `HeadlessWorld::drain` (allocate tab + `Command::CreateTab`) | `HeadlessWorld` | Tested | Creates tab in `State::on_engine` | Dropped in `drain` `_ => {}` |
| 19. `LoadFailed*`, `Crashed*`, `Closed`, `Slept`, & error interstitials (idle + in-flight) | Forward to `PageOp::step`: `LoadFailed` holds briefly for Chromium's paired `LoadFailedDetail` so callers get `"page load failed: {error}"` (falling back to URL after 50 ms or on `loading: false`, while `State::is_stale_load_failure` + `GotoWaitState::is_stale_fail` filter stale failures for superseded URLs using shared normalized `page_op::urls_match`); before completing `Goto`, `PageOp::GotoVerify` evaluates `location.href` via `GOTO_VERIFY_JS` so TLS/certificate and blocked-port `chrome-error://` interstitials (where the engine suppresses `LoadFailed`) fail with `"page load failed: ERR_*"` without touching `crates/engine`, and `chrome://crash` fails with `TAB_CRASHED`; `Crashed` fails any op on `tab` with ``"tab crashed: run `goto <url>` to load it again"``, already-crashed tabs refuse subsequent CDP ops immediately (`HeadlessTab.crashed` / `State::recovery`), and `TabInfo.crashed` marks crashed tabs in `tabs`/`status`; closing a tab (`State::forget_tab`, `Event::Closed`) fails person ops with `"tab closed"` while sleeping/rehoming (`State::sleep_live_page`) fails with `"tab went to sleep: try again"` and revoked agent ops fail fast with `agent_run::REFUSED` via `drop_lapsed_ops`. **Known pre-existing limits:** (a) calling `text`/`snapshot` directly on a tab already sitting on Chromium's `chrome-error://` page (e.g., after a failed `goto` or broken link click) reads Chromium's error page content (`snapshot` exposes `chrome-error://chromewebdata/`); (b) `goto` to a download attachment or HTTP 204 (no new document committed) still exits 0 on `loading: false` as before D2. | Shared `PageOp` + `HeadlessWorld` + `Live ipc.rs` + `events.rs` + `folders.rs` + `sleep.rs` | Tested | Updates `recovery` / removes tab, but in-flight `Goto` still replies `ok: true` on `LoadFailed` + `loading: false` and times out on `Closed` | Drops all 5 in `drain` `_ => {}` (stays `loading: true`; in-flight `Goto` replies `ok: true` on `LoadFailed` + `loading: false`) |
| 20. `Open` sync vs `wait_load` | Return synchronously after `Command::CreateTab` in both adapters. **Cost:** scripts calling `lointain --session x open <url>` followed immediately by `text`/`snapshot` may read an unfinished page unless they use `goto` or `wait <cond>` (as documented in `HELP_OVERVIEW`). | `HeadlessWorld` | Tested | Synchronous (`Open` replies immediately without waiting for load) | Blocks up to 15 s in `wait_load` |

### Intentional environment differences to preserve

1. `Shutdown` payload: `{ quitting: true }` live vs `{ stopped: true }` headless.
2. `Status` active Space: real Space name (`"Personal"`, etc.) live vs synthetic `"Headless"` Space headless.
3. No background-tab UI in headless: `Open { background: true }` activates the new tab in headless (no visible window); live keeps the current tab active.
4. Live-only commands (`AsAgent`, `Folder`, `Spaces*`, `Action`, `Extension`, `Poke`) refused in headless with `"command is only supported on the live Lointain app"`.
5. PDF `#navpanes=0` fragment: live appends `#navpanes=0` (`url::with_pdf_navpanes_hidden`) so the desktop PDF viewer hides its side pane; headless sends the bare PDF URL since hidden Chromium has no viewer nav pane.
6. UI/live-only `Event` variants intentionally ignored by `HeadlessWorld::drain` `_ => {}`: `Ready` (polled via `engine.ready()`), `Favicon`, `FaviconRgba`, `Shortcut`, `Found`, `PageFocused`, `OpenUrl`, `PopoverClosed`, `Download`, `DownloadRefused`, `SitePermissions`, `SiteCookies`, `SiteStorage`, `SiteDataCleared`, `Peek`, `Busy`, `BusyReason`, `CookiesElsewhere`, `SessionCookies`, `Audio`, `Zoom`, `ZoomMenu`, `ZoomDismiss`, `LinkPreview`, `LinkPreviewEscape`, `LinkStatus`, `LinkStatusDodge`, `NavHistory`, `NavHistoryDismiss`, `SwitcherStep`, `SwitcherCommit`, `SwitcherCancel`, `CommandHeld`, `PageContextMenu`, `PageContextMenuDismiss`. (Headless `CompleteGoto` also keeps its 120 ms post-load settle loop while honouring `Closed`/`Crashed`/`LoadFailed*` events that arrive during settle.)
7. Private browsing (`Open { private: true }`, Drift 15): live opens a real Private Space tab (`private: true`); headless has no Private Space UI and fails closed with `"private browsing is not supported in headless mode"` (0 commands sent).
8. Native Rune tabs (`Goto lointain://settings|history`, Drift 16): live opens and returns the native Rune tab synchronously (0 Chromium navigations); headless has no Rune UI and fails closed with `"cannot open native lointain:// tab in headless mode"` (0 commands sent).

---

## 2. Concrete Design Plan for PR D2 — Pure Operation State Machine

### Module placement
Create `crates/core/src/page_op.rs` (pure state machine: zero Rune, zero Chromium, zero wall-clock `Instant::now()` — accepts explicit `now_ms: u64` and `next_id: &mut impl FnMut() -> u64`).

### Core types (implemented in `crates/core/src/page_op.rs`)
```rust
/// Subset of `IpcRequest` handled by the shared multi-step page automation state machine.
/// `PageRequest::try_from_ipc` maps the 9 CDP/wait IPC variants in one place for both adapters.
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

/// Pure in-flight page automation operation (shared by live `ipc.rs` and headless `cli.rs`).
/// Every variant carries `tab: u64` so `OpEvent::Crashed` / `OpEvent::Closed` fail fast on any op
/// (`tab == 0` for pure `WaitSpec::Ms` timers).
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
    GotoVerify { cdp_id: u64, tab: u64, deadline_ms: u64 },
    WaitPoll { tab: u64, spec: WaitSpec, pending_cdp: Option<u64>, next_check_ms: u64, deadline_ms: u64 },
}

pub enum OpEffect {
    SendCdp { id: u64, tab: u64, method: String, params: String },
    WakeAfterMs(u64),
    Complete(IpcResponse),
    /// Emitted when Goto finishes so the adapter builds `TabInfo` from its tab store.
    CompleteGoto { tab: u64 },
}

pub enum OpEvent<'a> {
    CdpResult { id: u64, ok: bool, result: &'a str },
    Loading { tab: u64, loading: bool },
    LoadFailed { tab: u64, url: &'a str },
    LoadFailedDetail { tab: u64, url: &'a str, error: &'a str },
    Crashed { tab: u64 },
    Closed { tab: u64 },
    Slept { tab: u64 },
    Tick,
}
```

### Shared helpers & adapter responsibilities
- **Shared (`crates/core/src/page_op.rs`)**: `PageRequest::try_from_ipc`, `PageRequest::needs_tab`, `PageOp::start`, `PageOp::step`, `urls_match`, `format_load_failed`, CDP command builders, and response decoders (`extract_eval_value`, `decode_eval_response`, `decode_screenshot_response`, `resolved_target`, `target_point`, `finished`), plus shared `check_automatable_tab(url: &str) -> Result<(), String>` (Drift 17). On `OpEvent::LoadFailed` -> `OpEvent::LoadFailedDetail`, `GotoWait` filters stale failures for `prev_url`, waits briefly (`LOAD_FAIL_DETAIL_WAIT_MS = 50 ms`) for Chromium's paired `ERR_*` detail, and fails with `"page load failed: {error}"` (falling back to URL on `loading: false` or 50 ms tick); on `OpEvent::Crashed` / `OpEvent::Closed` / `OpEvent::Slept`, **any** in-flight person `PageOp` targeting that `tab` fails fast with `"tab crashed"` / `"tab closed"` / `"tab went to sleep: try again"` while revoked agent ops fail fast with `agent_run::REFUSED` via `drop_lapsed_ops`. Fixes Drifts 1–5, 10, 13 (wait side), 17, and 19.
- **Headless adapter (`crates/app/src/cli.rs` `HeadlessWorld` & client)**: drives `PageOp` through a single `run_page_op` pump without peeking into `PageOp` variants; `page_socket_wait` outwaits every `PageOp` budget by 2 s so CLI users see `PAGE_TIMEOUT` instead of raw socket timeouts; maintains ordered `tab_order: Vec<u64>` (Drift 12) and `HeadlessTab.crashed` (refusing page ops on already-crashed tabs with 0 CDP); validates `tab: Some(id)` before nav/CDP (Drifts 6, 8); selects target tab on `Goto` (Drift 7); unifies no-active-tab errors (Drift 9); rejects unknown `space` on `Tabs`/`Open` (Drift 14); refuses `Open { private: true }` (Drift 15) and `lointain://` (Drifts 16, 17); handles `OpenTab`, `LoadFailed*`, `Crashed*`, `Closed` in `drain_into` and during the 120 ms post-load settle window (Drifts 18–19); makes `Open` synchronous (Drift 20).
- **Live adapter (`crates/app/src/ipc.rs`, `crates/app/src/state/events.rs`, `crates/app/src/state/folders.rs`, `crates/app/src/sleep.rs`, `crates/app/src/recovery.rs`)**: `ActiveOp` shrinks to `{ Page { .. }, Weigh { .. }, Held { .. }, HeldEgress { .. } }`; updates `tab.loading = false` before notifying `GotoWait` (Drift 11); completes `Goto lointain://settings|history` synchronously (Drift 16); refuses page ops on already-crashed tabs (`RecoveryKind::Crashed`) before sending CDP; filters stale `LoadFailed`/`LoadFailedDetail` pairs once via `State::is_stale_load_failure` using shared `page_op::urls_match`; forwards `LoadFailed*`/`Crashed` from `events.rs`, `Closed` from `State::forget_tab`, and `Slept` from `State::sleep_live_page` into `PageOp::step` (Drift 19); keeps PDF `#navpanes=0` in live navigation (Intentional #5). Agent policy gates stay untouched until PR D3.

---

## 3. Consolidated Agent Security & Policy Gate (Implemented in PR D3)

### Canonical Security Gaps Closed in PR D3 (`G1`–`G7`)

Every gap uncovered and pinned in D1 has been closed in PR D3 (`crates/core/src/agent_policy.rs`, `crates/core/src/page_sanitize.rs`, `crates/core/src/page_op.rs`, `crates/core/src/cli.rs`, and `crates/app/src/ipc.rs`) and flipped into a permanent positive security assertion in `page_automation.rs` and `page_sanitize.rs`.

| ID | Status | Closed Behavior (Implemented in D3) | Where | Proof |
|---|---|---|---|---|
| **G1** | **Closed** | `agent_policy::has_forbidden_agent_scheme` + `resolve_agent_url` reject dangerous/non-web explicit schemes (`javascript:`, `data:`, `vbscript:`, `file:`, `chrome:`, `chrome-extension:`, `chrome-untrusted:`, `devtools:`, `lointain:`, `blob:`, `view-source:`, non-blank `about:`, arbitrary non-`http(s)` `scheme://`, including case/whitespace/WHATWG control obfuscation) **before** `url::interpret`, then enforce `agent_run::may_visit` on raw `AsAgent + Goto` and `AsAgent + FolderCmd::Open`. Preserves `hotel.example`, `localhost:3000`, `example.com:8080`, `[::1]:8080`, `site:example.com halls`, and `about:blank`. | `agent_policy.rs` + `ipc.rs` | Tested (`agent_policy::` + `page_automation::`) |
| **G2** | **Closed** | A bar task's raw IPC `Eval` is refused (`AGENT_EVAL_REFUSED`), which goes further than tainting it: one script can read a page and send it in the same call. Every read (`is_agent_read`: `Text`, `Snapshot`, `Screenshot`) taints `EgressGuard` and probes `HttpOnly` cookies at dispatch, `should_retaint_on_read_complete` re-taints on completion when the tab went to another origin (failed reads too), and a finished `Snapshot` probes again even on the same origin. A `Click`, `Type`, `Wait` or `Scroll` with a selector answers with something of the page, so it counts as a read once answered (`answer_carries_page_words`), and so does a click or typing the weighing answers without carrying it out. | `agent_policy.rs` + `ipc.rs` | Tested |
| **G3** | **Closed** | `agent_policy::check_task_allowed` refuses raw IPC `Press` (`AGENT_PRESS_REFUSED`) and `Eval` (`AGENT_EVAL_REFUSED`) on bar tasks before logging (`RunLog`) or sending any CDP command (MCP has neither tool). Non-task CLI runs keep both. | `agent_policy.rs` + `ipc.rs` | Tested |
| **G4** | **Closed** | `agent_policy::TypeOriginPin` + `check_type_origin_drift` + `check_action_guard` + `PageOp::action_guard_stage` carry expected origin/URL through `HeldEgress`, `Weigh`, `Held`, `ClickResolve`, `TypeFocus`, `TypeInsert`, and `StateReadback` for both prompted and unprompted bar-task `Type` (`submit: true` and `false`) and post-weigh `Click`, re-holding (`"It moved."`) on tainted pre-`insertText` cross-origin drift or failing closed (`CLICK_ORIGIN_MOVED`, `CLICK_URL_MOVED`, `TYPE_ORIGIN_MOVED`, `TYPE_SUBMIT_ORIGIN_MOVED`) with 0 mouse / `Input.insertText` / `Enter` sent to the new page. A navigation already asked for to another origin counts too (`is_leaving` on the tab's pending address), at dispatch, at the weigh and at each of these checkpoints. | `agent_policy.rs` + `page_op.rs` + `ipc.rs` | Tested |
| **G5** | **Closed** | `ActiveOp::Weigh` checks `caller.load(Ordering::Acquire)` in both `tick_ops` and `on_cdp_result` -> `weighed()` (`decide_weigh` -> `WeighDecision::Cancelled`), cancelling initial weigh and post-approval payment re-weigh with 0 action CDP, dropping any link approval with the op, and keeping desk state clean. | `agent_policy.rs` + `ipc.rs` | Tested |
| **G6** | **Closed** | `page_sanitize::neutralize_nonce` loops `replace(nonce, "")` to a fixed point (`!out.contains(nonce)`), preventing arbitrarily nested/split nonces from reassembling. | `page_sanitize.rs` | Tested (unit + `proptest!`) |
| **G7** | **Closed** | `page_sanitize::sanitize_text` strips `U+3164`, `U+FFA0`, `U+180B..=U+180D`, `U+FE00..=U+FE0E`, `U+1D173..=U+1D17A`, and `U+1BCA0..=U+1BCA3` (counted in `SanitizeStats.invisible`), while intentionally retaining and documenting `U+FE0F` (emoji presentation selector) and `U+2800` (printable Braille Pattern Blank). | `page_sanitize.rs` | Tested (unit + `proptest!`) |

### Consolidated Policy Pipeline (`crates/core/src/agent_policy.rs`)
1. **Stage 1 — Outer & Inner Authorization**: `allows_envelope` (wired from `cli::answers`), `unwrap_agent_request`, `request_shape_tab` + `authorize` (shape-before-token, folder/space/private boundary), `check_tab_limit` (`MAX_RUN_TABS`), and `check_task_allowed` (G3) before any Chromium command or state mutation.
2. **Stage 2 — Scheme-safe URL Resolution (G1)**: `has_forbidden_agent_scheme` + `resolve_agent_url` / `resolve_agent_url_normalized` (reject dangerous explicit schemes -> `url::interpret` -> WHATWG normalization -> `agent_run::may_visit`).
3. **Stage 3 — Unified Read Tainting & Tab Redaction (G2)**: `is_agent_read` / `is_page_request_read` (covers `Text`, `Snapshot`, `Screenshot`), `answer_carries_page_words` (`Click`, `Type`, `Wait`, `Scroll` with a selector), `should_retaint_on_read_complete` (re-taint only on origin change, including thrown exceptions), and `redact_unread_tab_url` (M4).
4. **Stage 4 — Unified Outbound Action Gate (G3, G4, G5)**: `TypeOriginPin`, `check_open_egress`, `check_type_egress`, `check_type_origin_drift`, `check_action_guard`, `is_leaving`, `LinkApproval`, and `decide_weigh` preserving every existing invariant (`HeldPress` target + URL + amounts equality, risky-to-harmless fail-closed, `Type { submit: true }` double gate, a `HeldEgress` yes covering one transfer (a link's is held by the click that asked, so it ends with that click, with no loop on a risky link), mid-run `Some(true)` cookie probe invalidation, `Asked` drop clearing desk).
5. **Stage 5 — Spotlighting Hardening (G6, G7)**: fixed-point `neutralize_nonce` and explicit invisible/format char ranges in `crates/core/src/page_sanitize.rs`.
