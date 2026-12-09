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
- `scripts/install-hooks.sh` turns on, for the worktree it runs in, a pre-commit hook (`scripts/hooks/pre-commit`): a commit that touches `crates/` runs the replay tests and the seam's unit tests, and is refused if one fails. Fix the test rather than skip it (`--no-verify`).

## Flows that involve Chromium: replay a trace

While it runs, the app reaches Chromium only through `lointain_engine::Engine` (`crates/engine/src/seam.rs`). `State.engine` is the real `Cef` live and a `Replay` in tests, so a whole flow (keys, clicks, command bar, poll, sidebar) runs headlessly against Chromium's recorded answers. Only process start and stop (`main.rs`) and the live test hook (`poke.rs`) call the crate directly.

### The seam

- `send(Command)`: everything that changes what a page does (tabs, navigation, find, zoom, focus, stop, print, devtools, popups, downloads). The `sent` lines of a trace; a replay fails on any it did not expect.
- `take_events()`: Chromium's answers, the `got` lines. The lock (`secure`) comes in `Loading`.
- `host(Host)`: the windows and settings around the pages (the page window's place, the bar's overlay, the window's frame, download folder, popup look, page keys). Not in a trace (they depend on the screen and the machine); a replay keeps them in `replay.host`.
- Answers on the spot (`app_active`, `page_is_key`, `window_frame`, `screen_areas`, `ready`): a replay answers from `replay.world`, which a test sets (`World { app_active: false, .. }` plays the person switching apps).

### Add a flow (no focus taken)

1. Write a test in `crates/app/tests/engine_replay.rs`: `app(steps)`, or `app_with(steps, world, tweak)` to set the world or the state (the engine is an argument of `State::with`, so nothing reaches real Chromium first). Drive keys and clicks, then call `played_to_the_end` (no mismatch, all played) and assert what is on screen (`texts_in(rt, key)`) or in `replay.host`.
2. Run it against a placeholder trace (a copy of `open-page.jsonl`) with `LOINTAIN_REPLAY_SCRIPT=$PWD/target/scripts cargo test -p lointain --test engine_replay -- <test>`: what the app sent is written to `target/scripts/<test>.jsonl`, even when the test fails (`-2`, `-3` for a test that builds several apps). Add by hand what a failed assertion cut off (with no answers the app also skips what an answer would trigger, such as `FetchFavicon` after a load).
3. Put a `#` header on it (what the flow is, how it was made), `scripts/bundle.sh`, then `scripts/check-traces.sh --record <script> crates/app/tests/traces/<flow>.jsonl`. It serves the fixed pages and plays the commands into hidden Chromium. After a command that starts a load it waits for the load to end; a load that fails or never ends writes nothing and exits 1 (run it again). A flow that means to fail a load says so: `# expect: a failed load of <url>` keeps that one failure (`failed-load.jsonl`).
4. Run the test again: it fails wherever the app does not really send those commands.

Commands that open a dialog or a window (print, devtools) or need an extension (popups) go at the end of a recorded trace in the test (`then_sent`), not recorded. `replay.deliver(event)` hands the app an event no trace holds: what only the Mac or a person makes happen (a page taking focus, a popup clicked away), and, for now, some of Chromium's own (`OpenTab`, `Closed`, `Crashed`, `Favicon`, `Download`), whose shapes then come from the code, not from Chromium.

### Traces

- JSON lines in `crates/app/tests/traces/`: `{"format":1}`, then `{"sent": Command}` lines (what the app must send next), each followed by the `{"got": Event}` lines Chromium answered. Each header says how the trace was made. A newer format than the build reads is refused (`TRACE_FORMAT` in `seam.rs`); raise it only for a change an older build would misread (a new field with a default, as `secure`, keeps it).
- They assume the live first-run start state: no saved session, default config, `Browser::first_run` (spaces Personal and Work, so the first new tab is id 3). Keys are not in a trace; the test drives them.
- They visit the fixed pages in `crates/app/tests/pages` (served on `127.0.0.1:47183` by `scripts/check-traces.sh`), so they do not drift with a site. Only `open-page.jsonl` and `open-page-live.jsonl` visit a live https page (www.gnu.org), for the lock: those two go red offline or if gnu.org renames its home page. Read a failure before blaming Chromium.
- A trace holds every address visited, every page title, the text typed into find, downloads' local paths (with your home folder's name) and extension ids: check it before committing it.
- Record through the real app only for what hidden Chromium can't show (commands that depend on real focus or a visible window), with the owner's OK (it takes focus for about 15 seconds): `scripts/bundle.sh`, then drive the flow with `LOINTAIN_POKE` steps (`crates/app/src/poke.rs`) ending with `quit`:
  ```sh
  LOINTAIN_E2E=1 LOINTAIN_HOME=$(cd "$(mktemp -d)" && pwd -P) LOINTAIN_EXTENSIONS="" \
    LOINTAIN_TRACE=$PWD/target/trace.jsonl LOINTAIN_POKE="3:bar,3.3:type=www.gnu.org,3.6:enter,11:quit" scripts/live.sh
  ```
  The home must be a real path (`pwd -P`: under `/var`, Chromium falls back to an in-memory cache) and the file must not exist yet. Cut the quit tail (`Closed`, `CloseTab`) unless the test quits too. The live app sets the colour scheme once at start-up before `Ready`, which a test's state does not: its replay test drops that first `sent` line (`open_a_page_against_a_trace_from_the_real_app`).

### What each side checks

- **The app side** (`cargo test -p lointain --test engine_replay`, about 0.2 s, and the pre-commit hook): 82 flows. Two sweeps check the tests would notice a break: every action call in `crates/app/src` planted as a no-op (`python3 -I verify/sweep.py`, then `100x verify mutate seam-sweep --edits verify/edits/seam-sweep.json --jobs 4`), and every arm of `State::on_engine` emptied and every plain `if` in the event handling turned round (`python3 -I verify/sweep.py --events`, row `seam-events-sweep`). Sites left out on purpose carry `// sweep: allow, <reason>` (`grep -rn "sweep: allow" crates/app/src`); a new call site joins the sweep by itself. The sweeps plant whole calls, emptied arms and turned conditions only, not every wrong argument.
- **The Chromium side** (`scripts/check-traces.sh` after `scripts/bundle.sh`, about 30 s, needs the network): plays each trace's commands into real Chromium, hidden in a process that cannot become the active app (agents may run it, no `LOINTAIN_E2E`), and checks the recorded events still come back in order. Extra events between them are allowed, except a failed load or a crash, which always fails; focus events are not asked for. A trace passes only on its `ok` line: a run killed before it said so is "no result". Run it after a Chromium (CEF) upgrade or a change in `crates/engine`; when it fails, Chromium changed: record the flow again and see what the replay tests say.
- It checks pages loading, titles and addresses, navigation and back/forward, two tabs, the lock, find's counts and a failed load. A command Chromium answers with no event (zoom, focus, a favicon fetch, stop finding, the colour scheme) is sent but not checked; each `ok` line names them. It does not check focus (it would take focus), extension popups and downloads (an extension's id and a download's path depend on the machine), print and devtools (a dialog or a window), where windows land (no window is shown), or `OpenTab`, `Closed`, `Crashed`, `Favicon`, `Download` (no trace holds them). Those stay in `scripts/check-live.sh`.
- **Limits of a replay.** It answers a command all at once, so a test can't stop between two of Chromium's events: cut the trace where the test should stop (`stop_a_loading_page`). It checks the order of commands, not their timing against events: a hidden recording puts the app's next command after the whole answer, while the app may send it at once (`CreateTab` then `FocusPage`), and the replay accepts both. Only a trace recorded through the real app holds the true interleaving (`open-page-live.jsonl`). `Host` calls are checked only where a test asserts them (`replay.host`).

## Only when needed: end to end against the real app

These need Chromium, CEF windows or real macOS behaviour, so a headless run can't show them: pages loading, extensions and their popups, downloads, keychain, window placement, focus and keys reaching the page.

- `scripts/run.sh`, `scripts/live.sh` and `scripts/check-live.sh` refuse to start from an agent's shell. They stop a running app (the one with no arguments) first, never a hidden `--check-trace` or `--record-trace` run. Set `LOINTAIN_E2E=1` to run them, and only when the change touches one of the areas above.
- Prefer `scripts/check-live.sh` (it checks from the log, with no screenshots) over launching by hand and looking.
- Quit the app as soon as you are done. `scripts/live.sh` kills any running Lointain first, so two agents can't run end to end at the same time: if one is already running, wait for it rather than killing it.
- Never run `scripts/install.sh` unless asked.
