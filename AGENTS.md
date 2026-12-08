# Working on Lointain as an agent

Several agents often work on this repo at once, beside a person using the same Mac. The real app takes keyboard focus when it opens, so every launch pulls focus away from the person and from the other agents. **Check UI headlessly. Open the real app only for an end-to-end check that needs it.**

## Default: headless Rune

Rune draws the whole browser UI (sidebar, spaces, command bar, find, downloads) from `State`. A debug build runs it headlessly, with demo data, the real renderer and layout, and a virtual clock. It opens no window and loads no Chromium, so it never takes focus.

```sh
cargo build -p lointain --features tooling
L=target/debug/lointain
$L --list-scenes                                    # named starting states (SCENES in crates/app/src/lib.rs)
$L --scene bar --snap out.png --at 1.0 --scale 2    # one PNG
$L --scene bar --tree tree.json --settle            # elements, rects, styles, a11y tree as JSON
$L --scene bar --script steps.json --frames 24 --every 3 --strip strip.png   # scripted taps and keys
scripts/snapshots.sh [dir]                          # every scene as a PNG (default target/snapshots)
```

- **A new UI state to look at:** add a scene to `SCENES` in `crates/app/src/lib.rs` and snapshot it. Don't launch the app to get there.
- **Layout or behaviour to prove:** read `--tree` JSON, or write a test with `App::headless_runtime` that drives clicks, keys and text input in `cargo test` (see the `Agent tooling` section of Rune's `crates/rune/README.md`: `opensrc path anomalyco/rune`).
- **Logic:** `cargo test` (`crates/core` holds the model, ranking, themes and keys; the claims in `verify/ledger.tsv` name their tests).
- Write output under `target/` or your scratch dir, never the repo root.

## Flows that involve Chromium: replay a trace

The app talks to Chromium through `lointain_engine::Engine` (`crates/engine/src/seam.rs`): `Command`s out, `Event`s in. `State.engine` is the real `Cef` live and a `Replay` in tests, so a whole flow (keys, command bar, poll, sidebar) runs headlessly against Chromium's recorded answers.

- A trace is JSON lines in `crates/app/tests/traces/`: `{"sent": Command}` is what the app must send next, and the `{"got": Event}` lines after it are Chromium's answer. `open-page.jsonl` is the example.
- Add a flow: write or record a trace, then a test in `crates/app/tests/engine_replay.rs` that drives keys and asserts `replay.mismatches` is empty, `replay.finished()`, and what is on screen (`rt.elements()`).
- Record a real one: `LOINTAIN_E2E=1 LOINTAIN_TRACE=target/trace.jsonl scripts/live.sh <url>` (an end-to-end run, so only when needed), then trim it to the flow.
- Only tab, navigation, favicon and color-scheme calls go through the seam so far. Focus, popups, find and window placement still call Chromium directly, so flows that need them stay end to end for now.
- An engine call outside the seam crashes a test (Chromium isn't loaded): route it through `Command` instead of guarding it.

## Only when needed: end to end against the real app

These need Chromium, CEF windows or real macOS behaviour, so a headless run can't show them: pages loading, extensions and their popups, downloads, keychain, window placement, focus and keys reaching the page.

- `scripts/run.sh`, `scripts/live.sh` and `scripts/check-live.sh` refuse to start from an agent's shell. Set `LOINTAIN_E2E=1` to run them, and only when the change touches one of the areas above.
- Prefer `scripts/check-live.sh` (it checks from the log, with no screenshots) over launching by hand and looking.
- Quit the app as soon as you are done. `scripts/live.sh` kills any running Lointain first, so two agents can't run end to end at the same time: if one is already running, wait for it rather than killing it.
- Never run `scripts/install.sh` unless asked.
