# Track D — Shared Page Automation Design Plan (PR D2 & PR D3)

This document records the concrete architecture and migration plan for **PR D2** (shared page automation operation state machine) and **PR D3** (consolidated agent authorization, validation, revalidation, egress, and sanitization policy), grounded in the executable characterization suite added in **PR D1** ([`page_automation.rs`](../../crates/app/tests/engine_replay/page_automation.rs), [`page_sanitize.rs`](../../crates/core/src/page_sanitize.rs), [`ipc.rs`](../../crates/app/src/ipc.rs)).

---

## 1. Live vs Headless Drift Disposition (20 Accidental + 6 Intentional)

### Accidental drift to unify in PR D2

| # | Area | Current Live (`ipc.rs`) | Current Headless (`cli.rs` `HeadlessWorld`) | D2 Unification Target |
|---|---|---|---|---|
| 1 | `Click` metadata & coords | Always emits `was`/`marked`; passes raw `meta["x"]`/`y` (`null` if absent) | Omits `was`/`marked`; emits `target_point(&meta)` (`0.0` if absent) | Emit unified `ClickResult` (`clicked`, `x`, `y`, `tag`, `text`, `was`, `marked`, optional `checked`) from shared reducer |
| 2 | `Click` checkbox readback | Runs post-click `state_js` when `ticks == true` (`checked`) | Skips `state_js` (`checked` absent) | Run `state_js` on `ticks == true` in both adapters |
| 3 | `Type` readback & `tag` | Runs `state_js` before Enter (`value` present; missing `tag` -> `""`) | Skips `state_js` (`value` absent; missing `tag` -> `null`) | Run `state_js` before optional Enter and normalize `tag` in both |
| 4 | `Type { submit: true }` failed `insertText` | Fails immediately (`"type failed: ..."`) without pressing Enter | Batches `insertText` + Enter, checks only Enter `keyUp` -> returns `ok: true` | Split `TypeInsert` -> `State` -> `TypeFinish` in shared machine so failed `insertText` always errors without Enter |
| 5 | `Text` fallback error | `"text extraction failed"` | `"selector not found"` | Single shared constant in `lointain_core::cli` (preserve `"text extraction failed"` or explicitly align both) |
| 6 | `Goto` nonexistent explicit `tab: Some(id)` | Errors `"tab {id} not found"` | Silently creates a new tab | Fail closed with `"tab {id} not found"` in both |
| 7 | `Goto` on existing non-active tab | Selects target tab (`s.select(id)`) | Leaves `self.active` unchanged | Select target tab on explicit non-agent `Goto` in both (agent `Goto` keeps out-of-view semantics) |
| 8 | `page_tab` nonexistent explicit `tab: Some(id)` | Errors upfront (`"tab {id} not found"`, 0 CDP) | Sends CDP straight to unknown tab ID | Validate tab existence before emitting any CDP command in both |
| 9 | No-active-tab wording | `"no active tab"` / `"no active tab to close"` | `"no active tab; run \`goto <url>\` first"` / `"no active tab"` | Unify error strings in shared tab-resolution helper |
| 10 | Timeouts & step budgets | `PAGE_TIMEOUT`; 60 s `Goto` cap; shared 15 s for `Click`/`Type`; 10 s `Press`; no `Wait` per-poll sub-timeout | Distinct strings (`"page load timed out"`, `"timed out waiting for condition"`, `"CDP command timed out"`); no 60 s `Goto` cap; fresh 15 s per `wait_cdp`; 3 s `Wait` sub-timeout | Share deadline calculation (`MAX_OP` 60 s cap, shared multi-step budget, unified `PAGE_TIMEOUT` or typed timeout reason) |
| 11 | `Goto` `TabInfo.loading` ordering | `ipc::on_loading` fires before `tab.loading = false` -> replies `loading: true` | `drain()` updates `tab.loading = false` first -> replies `loading: false` | Update tab state before notifying `GotoWait` so both reply `loading: false` |
| 12 | `Close` next active tab | Deterministic neighbour (`Browser::close_tab`) | `HashMap::keys().next()` (non-deterministic across runs for 3+ tabs) | Track deterministic tab order (`Vec<u64>` / `BTreeMap`) in `HeadlessWorld` |
| 13 | `Goto` premature `loading: false` guard | Ignores `loading: false` until Chromium sends `loading: true` (or 150 ms) | `open_or_goto` pre-sets `tab.loading = true` so turn 1 synthetically sets `saw_loading = true` and turn 2 `loading: false` bypasses 300 ms guard | Track `saw_loading` strictly from real `Event::Loading { loading: true }` events, not pre-set local `tab.loading` |
| 14 | `Tabs { space: Some(x) }` | Errors `"space '{x}' not found"` | Ignores `space` and returns `ok: true` | Reject unknown `space` in headless (or accept only `"Headless"`) |
| 15 | `Open { private: true }` & load-timeout swallowing | Opens real private tab synchronously (`private: true`) | Silently returns `private: false` and ignores `wait_load` timeout (`let _ = self.wait_load(...)`) | Fail closed on `Open { private: true }` in headless and propagate `wait_load` errors |
| 16 | `Goto lointain://settings` | Opens native Rune tab with 0 Chromium nav -> `GotoWait` times out after 1 s with `PAGE_TIMEOUT` | Forwards `lointain://settings` to Chromium via `CreateTab`/`Navigate` | Refuse `lointain://` in headless; complete immediately (or return clear native-tab result) live |
| 17 | `Goto` PDF URL | Appends `#navpanes=0` (`url::with_pdf_navpanes_hidden`) | Sends bare PDF URL | Decide one URL preparation helper (`prepare_nav_url`) or keep `#navpanes=0` explicitly live-UI-only |
| 18 | Page commands on `lointain://` tabs | Refuses `"cannot run page automation on native lointain://settings tab"` (0 CDP) | Dispatches CDP straight to Chromium | Share scheme guard refusing `lointain://` before any CDP command |
| 19 | `Event::OpenTab` (`target=_blank` / `window.open`) | Creates new tab in `State::on_engine` | Dropped in `HeadlessWorld::drain` `_ => {}` | Handle `Event::OpenTab` in `HeadlessWorld::drain` (create tab & send `CreateTab`) |
| 20 | `Event::LoadFailed`, `Event::Crashed`, `Event::Closed` (+ `*Detail`) | Clears `loading = false` and records `RecoveryState` | Dropped in `HeadlessWorld::drain` `_ => {}` (tab stays stuck `loading: true`) | Handle `LoadFailed`/`Crashed`/`Closed` in `HeadlessWorld::drain` so `wait_load` fails fast instead of hanging until timeout |

### Intentional environment differences to preserve

1. `Shutdown` payload (`{ quitting: true }` live vs `{ stopped: true }` headless).
2. `Status` active Space (`"Personal"`, etc. live vs synthetic `"Headless"` Space).
3. Single-space / no-background-UI model in headless vs multi-Space + `background: true` live.
4. Headless `wait_load` 120 ms post-load settle loop for hidden Chromium DOM/title updates.
5. Live-only commands (`AsAgent`, `Folder`, `Spaces*`, `Action`, `Extension`, `Poke`) refused in headless with `"command is only supported on the live Lointain app"`.
6. UI/live-only `Event` variants intentionally ignored by `HeadlessWorld::drain` (`Ready` via `engine.ready()`, `Favicon*`, `Shortcut`, `Found`, `PageFocused`, `Loaded`, `OpenUrl`, `PopoverClosed`, `Download*`, `Site*`, `Peek`, `Busy*`, `CookiesElsewhere`, `SessionCookies`, `Audio`, `Zoom*`, `LinkPreview*`, `LinkStatus*`, `NavHistory*`, `Switcher*`, `CommandHeld`, `PageContextMenu*`).

---

## 2. Concrete Design Plan for PR D2 — Pure Operation State Machine

### Module placement
Create a pure module `crates/core/src/page_op.rs` (zero Rune, zero Chromium, zero wall-clock `Instant::now()` calls — receives explicit `now_ms: u64` timestamps and a deterministic `CdpIdGen` or caller-provided IDs).

### Core types
```rust
/// Pure in-flight page automation operation (shared by live `ipc.rs` and headless `cli.rs`).
pub enum PageOp {
    Eval { cdp_id: u64, kind: EvalKind, deadline_ms: u64 },
    Screenshot { cdp_id: u64, deadline_ms: u64 },
    ClickResolve { cdp_id: u64, tab: u64, target: String, deadline_ms: u64 },
    ClickFinish { cdp_id: u64, tab: u64, target: String, meta: serde_json::Value, deadline_ms: u64 },
    TypeFocus { cdp_id: u64, tab: u64, target: String, text: String, submit: bool, deadline_ms: u64 },
    TypeInsert { cdp_id: u64, tab: u64, target: String, submit: bool, tag: String, deadline_ms: u64 },
    StateReadback { cdp_id: u64, tab: u64, enter: bool, data: serde_json::Value, deadline_ms: u64 },
    TypeFinish { cdp_id: u64, data: serde_json::Value, deadline_ms: u64 },
    PressFinish { cdp_id: u64, key: String, deadline_ms: u64 },
    GotoWait { tab: u64, saw_loading: bool, started_ms: u64, deadline_ms: u64 },
    WaitPoll { tab: u64, spec: WaitSpec, pending_cdp: Option<u64>, next_check_ms: u64, deadline_ms: u64 },
}

/// Pure effects emitted by transitions; adapters translate to `Command::Cdp` / `Command::Navigate` / reply.
pub enum OpEffect {
    SendCdp { id: u64, tab: u64, method: String, params: String },
    WakeAfterMs(u64),
    Complete(IpcResponse),
    /// Emitted when Goto finishes so adapter builds `TabInfo` from its tab store.
    CompleteGoto { tab: u64 },
}

pub enum OpEvent<'a> {
    CdpResult { id: u64, ok: bool, result: &'a str },
    Loading { tab: u64, loading: bool },
    LoadFailed { tab: u64, error: &'a str },
    Crashed { tab: u64 },
    Tick { now_ms: u64 },
}
```

### Key functions
- `PageOp::start(req: PageRequest, tab: u64, now_ms: u64, next_id: &mut impl FnMut() -> u64) -> Result<(PageOp, Vec<OpEffect>), String>`
- `PageOp::step(self, ev: OpEvent<'_>, now_ms: u64, next_id: &mut impl FnMut() -> u64) -> (Option<PageOp>, Vec<OpEffect>)`
- Shared CDP builders and decoders moved from `crates/app/src/ipc.rs` into `crates/core/src/page_op.rs` (`extract_eval_value`, `decode_eval_response`, `decode_screenshot_response`, `resolved_target`, `target_point`, `finished`, plus pure `cdp_eval_params`, `cdp_click_commands`, `cdp_type_commands`, `cdp_press_commands`).

### Adapter thinning
- **Live (`crates/app/src/ipc.rs`)**: `ActiveOp` shrinks to `{ Page(PageOp), Weigh(...), Held(...), HeldEgress(...) }`. `ipc.rs` retains only `State` tab/space lookup, `RunTag` cancellation, and agent policy gates (untouched until D3). Also fix `Type { submit: true }` missing `tx.wake_after(50ms)` at `ipc.rs:1291`.
- **Headless (`crates/app/src/cli.rs`)**: `HeadlessWorld` drives `PageOp::start` + `PageOp::step` inside a single generic `run_page_op(&mut self, engine, turn, op)` pump loop, replacing duplicated `Click`/`Type`/`Press`/`Wait`/`Screenshot`/`Eval`/`Goto` logic and eliminating Drifts 1–20 cleanly.
- **Verification**: Update Section C drift tests one by one into parity assertions (each unified drift becomes `assert_eq!(live, headless)`), keeping `page-automation-live-headless` at 100% mutation kill rate.

---

## 3. Concrete Design Plan for PR D3 — Consolidated Agent Security & Policy Gate

### Goals (zero weakening of any existing check)
Centralize all agent authorization, URL validation, risk weighing/revalidation, cross-origin egress gating, and content sanitization into an explicit, auditable pipeline while closing every security gap uncovered and pinned by PR D1.

### Consolidated Policy Pipeline (`crates/core/src/agent_policy.rs` + thin `ipc.rs` orchestrator)

1. **Stage 1 — Outer & Inner Request Authorization (`authorize_agent_request`)**
   - Unify `cli::answers(req, false)` (release-mode outer gate) and `ipc::agent_gate` (shape -> token -> folder -> tab reach -> private boundary) into one pure policy function so release-mode and dev-mode share the exact allowlist.
   - Ensure shape checks ALWAYS execute before token lookup (zero token oracle).
   - Ensure `!sp.private` and Space-binding (`runs.folder`) execute before any Chromium command or state mutation.

2. **Stage 2 — URL Validation BEFORE Search Resolution (fixes D1 finding)**
   - Validate raw user/agent URL scheme via `agent_run::may_visit` (or `agent_egress::parse_web_url`) **before** calling `resolve_url` on `FolderCmd::Open` and agent `IpcRequest::Goto`, so `javascript:alert(1)`, `data:...`, `file://`, `chrome://`, and `lointain://` are ALWAYS rejected with `AGENT_ADDRESSES` instead of silently becoming `https://search.example/?q=javascript:...`.

3. **Stage 3 — Unified Read Tainting (closes D1 `Eval` gap)**
   - Every agent read operation — `Text`, `Snapshot` (both tab URL and returned snapshot URL), `Screenshot`, AND raw-IPC `Eval` — must invoke `note_agent_read` (tainting `EgressGuard` and triggering `HttpOnly` cookie probes).

4. **Stage 4 — Unified Outbound Action Gate: Egress + Risk Weighing + Revalidation (closes D1 `Press`, `Type+submit` mid-weigh, and `Weigh` disconnect gaps)**
   - **Raw IPC `Press`**: for bar tasks (`is_task`), either refuse raw `Press` (matching MCP, which exposes no `press` tool) or route Enter/submit keys through both `EgressGuard` and `weigh_op`.
   - **Post-approval `Type { submit: true }` origin recheck (F5 gap)**: carry `expected_origin: Option<String>` into `ActiveOp::Weigh` (or re-verify `origin_of(&current_url) == expected_origin` inside `weighed()` before calling `press_op`), so a tab navigating between `"Yes, send it"` and `weigh_op`'s CDP answer NEVER types into the new origin unprompted!
   - **Caller disconnect during `Weigh` (F4 gap)**: check `caller.load(Ordering::Acquire)` inside `tick_ops` AND `on_cdp_result` for `ActiveOp::Weigh` (both initial weigh AND post-approval re-weigh!), failing closed and emitting zero `press_op` CDP commands if the agent disconnected.
   - Preserve all existing revalidation invariants: `Held` equality on `(Target, url)`, price/amount equality, risky-to-harmless mutation failing closed, `HeldEgress` one-shot key consumption, mid-run `Some(true)` cookie probe invalidating prior confirmations, and `Asked` drop clearing the desk question.

5. **Stage 5 — Spotlighting & Content Sanitization Hardening (closes D1 F6 & F7 gaps)**
   - **`neutralize_nonce` (F6 gap)**: loop `replace(nonce, "")` until `!out.contains(nonce)` (fixed point) so a split/nested nonce (`half1 + nonce + half2`) can NEVER reassemble the boundary nonce.
   - **`sanitize_text` (F7 gap)**: add Hangul fillers (`U+3164`, `U+FFA0`) and invisible `Cf` format controls (`U+1D173..=U+1D17A`, `U+1BCA0..=U+1BCA3`) to `is_invisible`, and document explicitly why emoji variation selector `U+FE0F` (if kept) is intentionally exempted.

### Verification strategy for D3
- Every D3 gap pinned in D1 (`security_agent_press_and_eval_current_gate_boundaries`, `d3_gaps_split_nonce_and_unlisted_invisible_chars_pinned`) flips from asserting the old gap to asserting fail-closed enforcement.
- Add planted-defect mutations for every newly closed gap in `verify/edits/agent-security-gates.json` and `verify/edits/page-sanitize-spotlighting.json` and require 100% kill rate before merging D3.
