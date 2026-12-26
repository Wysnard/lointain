# The browser UI (`crates/app`)

The rules for the whole repo are in the root `AGENTS.md`. These are the ones for this folder. A changed setting: `crates/core/AGENTS.md`. A flow that reaches Chromium: `crates/engine/AGENTS.md`.

## Headless checks

- **A new UI state to look at:** add a scene to `SCENES` in `crates/app/src/scenes.rs` and snapshot it. Then place it on the board (`design/journeys.toml`, rules in `design/AGENTS.md`): as a step, or under the step it is another look of. Don't launch the app to get there.
- **Layout or behaviour to prove:** read `--tree` JSON, or write a test with `App::headless_runtime` that drives clicks, keys and text input in `cargo test` (see the `Agent tooling` section of Rune's `crates/rune/README.md`: `opensrc path anomalyco/rune`).

## Performance: a headless gate on every commit, a live audit before merging

**Read `docs/agents/performance.md` before changing `poll`, `on_engine`, Chromium's pump, the pointer code in `mac/mod.rs` or a memoized row, and when a gate or audit fails.** The rules most tasks need:

- The browser UI and Chromium's browser-side work share the main thread, so work in one can cost the other a frame.
- Keep work out of `poll` and `on_engine` unless something on screen changed, and return `false` from `on_engine` when nothing did.
- The pre-commit hook runs the headless gate (`crates/app/tests/perf_gate.rs`). It counts redraws, commands and window calls. Don't add a time limit to it: those failed whenever the Mac was busy.
- After changing what a memoized row draws, or its key: `RUNE_VERIFY_MEMO=strict cargo test -p lointain`.
- `scripts/perf-live.sh` takes focus and needs `LOINTAIN_E2E=1`.
