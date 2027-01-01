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

## 3. Concrete Design Plan for PR D3 — Consolidated Agent Security & Policy Gate

### Canonical Security Gaps Uncovered & Pinned in D1 (`G1`–`G7`)

Every gap below is pinned by an end-to-end characterization test in D1 that fails once D3 fixes it, and referenced by the same ID (`G1`–`G7`) across tests, ledger rows, and this plan. (Note: `ipc.rs`'s `Type { submit: true }` arm omits a direct `tx.wake_after(50ms)` compared to `Click`, but `ipc::poll` calls `tick_ops` on the same `tx` and schedules the 50 ms wake immediately for `Weigh`, so that omission is a harmless inconsistency rather than a security gap.)

| ID | Owner | Scope & Current Behaviour (Pinned in D1) | D3 Fix |
|---|---|---|---|
| **G1** | D3 | **Raw IPC only** (MCP `open` already enforces `web_address` in `crates/core/src/mcp.rs`): `resolve_url` runs before `may_visit` on raw `AsAgent + Goto` and `AsAgent + FolderCmd::Open`, so `javascript:alert(1)` navigates to `https://search.example/?q=...` instead of failing `AGENT_ADDRESSES` (`page_automation::security_authorization_before_execution_and_boundaries`). | Reject raw inputs with a known forbidden/dangerous scheme (e.g. `javascript:`, `data:`, `vbscript:`, `file:`, `chrome:`, `lointain:`, `blob:`, `about:` except `about:blank`) **before** `resolve_url`, then run `resolve_url`, then `agent_run::may_visit`. **Must keep working (pinned alongside G1):** bare hosts (`hotel.example`), host:port (`localhost:3000`, `example.com:8080`), and search operators (`site:example.com halls`). |
| **G2** | D3 | Raw IPC `AsAgent + Eval` logs `Verb::Read` without calling `note_agent_read`, leaving `EgressGuard` untainted (`page_automation::security_agent_press_and_eval_current_gate_boundaries`). | Invoke `note_agent_read` (tainting `EgressGuard` and triggering `HttpOnly` cookie probes) on every agent read op: `Text`, `Snapshot` (tab + snapshot URL), `Screenshot`, AND raw IPC `Eval`. |
| **G3** | D3 | Raw IPC `AsAgent + Press("Enter")` logs `Verb::Type` and bypasses both `weigh_op` and `EgressGuard` (`page_automation::security_agent_press_and_eval_current_gate_boundaries`). | For bar tasks (`is_task`), refuse raw IPC `Press` (matching MCP, which exposes no `press` tool) or route it through both `EgressGuard` and `weigh_op`. |
| **G4** | D3 | **Mid-flight origin drift on `Type`:** (a) after egress approval on `Type { submit: true }`, navigating before `weigh_op`'s harmless CDP answer types into the new origin unprompted (pinned); (b) even with **no** prior egress prompt (initial check passed on origin A), navigating to origin B during `weigh_op` is never rechecked; and (c) `TypeFocus` -> `TypeInsert` runs with no origin check for both `submit: true` and `submit: false` (`page_automation::security_agent_press_and_eval_current_gate_boundaries`). | Carry `expected_origin: Option<String>` across `ActiveOp::Weigh`, `TypeFocus`, and `TypeInsert`, and re-verify `origin_of(&current_url) == expected_origin` in `weighed()` **and** immediately before emitting `Input.insertText`, re-holding (or failing closed) if the origin changed. |
| **G5** | D3 | Caller disconnect during `ActiveOp::Weigh` (both initial weigh AND post-approval payment re-weigh) does NOT cancel because `Weigh` carries `caller` without checking it (`page_automation::security_agent_press_and_eval_current_gate_boundaries`). | Check `caller.load(Ordering::Acquire)` for `ActiveOp::Weigh` in both `tick_ops` and `on_cdp_result` (`weighed`), failing closed with 0 action CDP commands when disconnected. |
| **G6** | D3 | `page_sanitize::neutralize_nonce` uses a single `text.replace(nonce, "")`, so a split/nested nonce (`half1 + nonce + half2`) reassembles `nonce` in the output (`page_sanitize::tests::d3_gaps_split_nonce_and_unlisted_invisible_chars_pinned`). | Loop `replace(nonce, "")` until `!out.contains(nonce)` (fixed point). |
| **G7** | D3 | `page_sanitize::sanitize_text` passes unlisted filler/format/selector code points through, **including** Hangul fillers (`U+3164`, `U+FFA0`), Braille Pattern Blank (`U+2800`), Mongolian free variation selectors (`U+180B..=U+180D`), variation selectors (`U+FE00..=U+FE0F`), and `Cf` format controls (`U+1D173..=U+1D17A`, `U+1BCA0..=U+1BCA3`) (`page_sanitize::tests::d3_gaps_split_nonce_and_unlisted_invisible_chars_pinned`). | **Strip:** `U+3164`, `U+FFA0`, `U+180B..=U+180D`, `U+FE00..=U+FE0E`, `U+1D173..=U+1D17A`, `U+1BCA0..=U+1BCA3`. **Keep (documented intentionally):** `U+FE0F` (emoji presentation selector) and `U+2800` (printable Braille Pattern Blank). |

### Consolidated Policy Pipeline (`crates/core/src/agent_policy.rs`)
1. **Stage 1 — Outer & Inner Authorization**: unify `cli::answers(req, false)` and `ipc::agent_gate` (shape-before-token, folder/space/private boundary, `MAX_RUN_TABS`) before any Chromium command or state mutation.
2. **Stage 2 — Scheme-safe URL Resolution (G1)**: reject dangerous explicit schemes -> `resolve_url` (preserving bare hosts, `host:port`, and `site:...` searches) -> `agent_run::may_visit`.
3. **Stage 3 — Unified Read Tainting (G2)**: single helper invoked on `Text`, `Snapshot`, `Screenshot`, and `Eval`.
4. **Stage 4 — Unified Outbound Action Gate (G3, G4, G5)**: single `start_weigh` / `check_egress` pipeline preserving all existing invariants (`Held` target + URL + amounts equality, risky-to-harmless fail-closed, `HeldEgress` one-shot confirmation, mid-run `Some(true)` cookie probe invalidation, `Asked` drop clearing desk).
5. **Stage 5 — Spotlighting Hardening (G6, G7)**: fixed-point `neutralize_nonce` and explicit invisible/format char ranges.
