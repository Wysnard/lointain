# Wrap up — Agent Pill Performance (`100x/wrapup-20261227`)

## Works
- **One path:** Run Lointain's agent pill polling, card view memos, strict memo verification, and interleaved release benchmark from a clean checkout.
- **Run command:** `cargo test -p lointain --test perf_gate && RUNE_VERIFY_MEMO=strict cargo test -p lointain --lib agent_pill::tests && scripts/bench-agent-pill.sh 87782d64 5`
- **Evidence (verified from clean detached worktree `../wrapup-check` at `1c77f991`):**
  - `perf_gate`: 13/13 pass (`an_idle_settled_agent_pill_does_no_work`, `agent_pill_memo_and_poll_skip_unchanged_work`); both planted regressions (`LOINTAIN_PERF_GATE_PLANT=redraw`, `LOINTAIN_PERF_GATE_PLANT=pill-memo`) fail with exit 101.
  - `RUNE_VERIFY_MEMO=strict`: 5/5 `agent_pill::tests` (including `theme_control_radius_change_updates_open_card_and_pill`), 13/13 `perf_gate`, full package 1,028/1,028 pass.
  - Visual parity: `scripts/compare-scenes.sh` reports 405 of 405 scenes byte-identical to base (`87782d64`), and 2,113 scripted frames match byte-for-byte.
  - Interleaved release benchmark (`scripts/bench-agent-pill.sh 87782d64 5`): `empty_frame` 8.489 vs 8.480 us (1.00x); `poll_active_running_2` 0.770 -> 0.186 us (**4.14x**); `overlay_view_card_asks` 55.55 -> 31.73 us (**1.75x** / 2.02x above empty); `overlay_view_card_answered` 47.84 -> 31.24 us (**1.53x** / 1.73x above empty); `pill_clock_tick_frame` 20.66 -> 21.08 us (0.98x, overlapping spread); `drag_move_frame` 28.60 -> 28.51 us (1.00x); `transition_grow_shrink_frame` 25.59 -> 26.02 us (0.98x); `card_typing_frame` 110.16 -> 106.29 us (1.04x).
  - Release `scripts/perf-audit.sh --runs 3` (at `7dc302cc`): within budget (0% janky, 9.4 ms p99, Chromium work late p99 4059 us, 3.77% uneven scroll frames, 0 main-thread late frames, 0% video dropped).

## Cut
- `live_drag_needs_no_redraw` and `place_agent` translation-skip (`8eb6636c`): removed because live `NSWindow` dragging and `place_toast` interaction were untested headless; restore from `a3e1ca38` if measured live.
- `agent-pill-face` / `PillInputs` / `pill_content_sig` memo (`1c77f991`): removed because it added ~5% memo-store overhead on once-a-second clock ticks; restore from `7dc302cc` if needed.
- `agent-cut` and `agent-say-cut` transition memos and `on_key` early return (`7dc302cc`): removed because grow/shrink and typing showed no measurable gain; restore from `8eb6636c` if needed.

## Known problems
- **2x target met on 1 of 9 paths:** only `poll_active_running_2` reached >=2x (4.14x). Interactive paths (grow/shrink 26 us, drag 28.5 us, typing 106 us) already took 0.1–0.7% of a 16.67 ms frame on `87782d64` and are bounded by Rune's layout/paint and CoreText shaping outside Lointain.
- **No live AppKit agent-window measurement:** `scripts/perf-audit.sh` runs without an agent on screen; measuring real `NSWindow` `setFrame_display` cost during drag/grow requires a live signed-in agent session.
- **Branch base:** branched from `87782d64`; `origin/main` (`e04fbcbe`) has a newer Rune (`84c442d`) and a `verify/perf-ledger.tsv` conflict to resolve on rebase/squash at PR merge with a `refactor(agent)` title.

## Left to do
1. Decide whether to merge as `refactor(agent)` (keeping the 4.14x polling win, 1.53–1.75x unchanged card memos, `perf_gate` guards, and `scripts/bench-agent-pill.sh`) or measure a live signed-in agent session in macOS Instruments to see if AppKit `NSWindow` frames are the real bottleneck.
2. If merging, squash-merge with a `refactor(agent):` PR title (not `perf:`) and optionally move `bench_agent_pill` out of `crates/app/src/agent_pill.rs`.

## Time
- Finished at: 17:33 CET (58 minutes spare of 60-minute wrap-up deadline).
