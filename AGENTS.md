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

The app talks to Chromium through `lointain_engine::Engine` (`crates/engine/src/seam.rs`): `Command`s out, `Event`s in. `State.engine` is the real `Cef` live and a `Replay` in tests, so a whole flow (keys, command bar, poll, sidebar) runs headlessly against a history of Chromium's answers.

- A trace is JSON lines in `crates/app/tests/traces/`: `{"sent": Command}` is what the app must send next, and the `{"got": Event}` lines after it are Chromium's answer. `open-page.jsonl` is the example, **recorded** from the real app (its header says how).
- Add a flow: a test in `crates/app/tests/engine_replay.rs` that takes `Replay::shared(steps)`, drives keys, and asserts `replay.mismatches` is empty, `replay.finished()`, and what is on screen (`rt.elements()`, scoped to the element that should show it).
- A trace assumes the live first-run start state: no saved session, default config, `Browser::first_run` (spaces Personal and Work, so the first new tab is id 3), and the app's first command after `Ready` is `{"sent":{"SetColorScheme":false}}`. Keys are not in the trace; the test drives them.
- **Record a new flow without taking focus:** write the commands the app sends as a script (`sent` lines; `#` header lines are kept), then `scripts/bundle.sh` and `dist/Lointain.app/Contents/MacOS/lointain --record-trace script.jsonl crates/app/tests/traces/<flow>.jsonl`. It plays them into hidden Chromium (no window, cannot become the active app) and writes each answer after its command. The replay test then proves the app really sends those commands, and fails where it does not. `find.jsonl` was made this way.
- Record through the real app only for what hidden Chromium can't show (a flow whose commands depend on window or focus), with the owner's OK (it takes focus for about 15 seconds): `scripts/bundle.sh`, then drive the flow with `LOINTAIN_POKE` steps (see `crates/app/src/poke.rs`) and end with `quit`:
  ```sh
  LOINTAIN_E2E=1 LOINTAIN_HOME=$(cd "$(mktemp -d)" && pwd -P) LOINTAIN_EXTENSIONS="" \
    LOINTAIN_TRACE=$PWD/target/trace.jsonl LOINTAIN_POKE="3:bar,3.3:type=www.gnu.org,3.6:enter,11:quit" scripts/live.sh
  ```
  The home must be a real path (`pwd -P`: under `/var`, Chromium falls back to an in-memory cache). The file must not exist yet (no overwrite). Cut the quit tail (`Closed`, `CloseTab`) unless the test quits too.
- A trace holds every address visited: check it for private ones before committing it. Traces of live sites also hold their content (a title, a match count), so a site that changes its page fails the Chromium-side check too: read the failure before blaming Chromium.
- **The Chromium side:** `scripts/check-traces.sh` (after `scripts/bundle.sh`) plays each trace's commands into real Chromium and checks that the recorded events still come back, in order (extra events between them are allowed; focus events are not asked for). Chromium runs hidden, in a process that cannot become the active app, so it takes no focus: agents may run it, with no `LOINTAIN_E2E`. It needs the network. Run it after a Chromium (CEF) upgrade or a change in `crates/engine`; when it fails, Chromium changed, so record the flow again and see what the replay tests say.
- Only tab, navigation, favicon, color-scheme and find calls go through the seam so far. Focus, popups and window placement still call Chromium directly. In a replay test those calls are silent no-ops (no window, no tab), so they are **not checked**: flows that need them stay end to end for now. A direct call that would really reach Chromium (one that crashes the test) belongs in `Command`.
- A replay answers a command all at once, so a test can't stop between two of Chromium's events (say, mid-load) yet.

## Only when needed: end to end against the real app

These need Chromium, CEF windows or real macOS behaviour, so a headless run can't show them: pages loading, extensions and their popups, downloads, keychain, window placement, focus and keys reaching the page.

- `scripts/run.sh`, `scripts/live.sh` and `scripts/check-live.sh` refuse to start from an agent's shell. Set `LOINTAIN_E2E=1` to run them, and only when the change touches one of the areas above.
- Prefer `scripts/check-live.sh` (it checks from the log, with no screenshots) over launching by hand and looking.
- Quit the app as soon as you are done. `scripts/live.sh` kills any running Lointain first, so two agents can't run end to end at the same time: if one is already running, wait for it rather than killing it.
- Never run `scripts/install.sh` unless asked.
