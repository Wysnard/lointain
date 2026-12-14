# Working on Lointain as an agent

Several agents often work on this repo at once, beside a person using the same Mac. The real app takes keyboard focus when it opens, so every launch pulls focus away from the person and from the other agents. **Check UI headlessly. Open the real app only for an end-to-end check that needs it.**

## Finding your way

Sessions here lose the most time to exploration: many small `sed -n` slices of the same few files and long `grep` chains through Rune's source. Start from this map, then read with intent.

**How to read**
- **Navigate with the `LSP` tool (rust-analyzer), not `grep`:** `goToDefinition`, `findReferences`, `incomingCalls`, `workspaceSymbol`, `hover` for a type. It reaches into Rune and CEF's bindings too. Set up in `rust-analyzer.toml` (its own `target/rust-analyzer`, so it never locks your build) and `.claude/settings.json`. The first query after a session starts waits for indexing.
- **Read a file whole, once,** when it is under ~1,500 lines (check with `wc -l`). One full read costs less than ten slices. For longer files (`scenes.rs`, `settings/view.rs`, `engine/src/lib.rs`, `bar.rs`, `tab_menu.rs`, `core/src/scope.rs`, `history/view.rs`, `extensions.rs`, `page_menu.rs`, `appearance.rs`, `settings/mod.rs`, `view/sidebar.rs`, `app/src/cli.rs`, `core/src/model/mod.rs`, `spaces_footer.rs`), grep `// ----` banners to jump straight to the section you need: every file over 1,500 lines carries a named banner per 400 lines or so (`long_files_have_named_section_banners` in `crates/app/src/lib.rs` checks it).
- **Batch independent lookups in one message** (several reads, searches or LSP calls in parallel), not one per turn.
- **Edit with the Edit tool,** not `python3` heredocs or `sed -i`. Mixing the two made `Write` refuse stale files.
- Use `grep`/`rg` for text (strings, log lines, comments, `sweep: allow` marks), not for finding Rust symbols.
- **Blame past the big moves:** `git blame -C -C --ignore-revs-file .git-blame-ignore-revs <file>` (the file lists commits that only moved code, such as #55; `-C -C` follows lines into the files they moved to).

**Code map** (`cargo` workspace: `crates/core` → `crates/engine` → `crates/app`)
- `crates/core`: the model, no drawing, no Chromium, all unit-tested.
  - `model/`: `mod.rs` (`Browser`, `Space`, `Tab`, ids, tab/space steps, splits, private; `Err(Refused)` leaves the state alone), `folders.rs` (kept/regular folders), `archive.rs` (archiving/restoring Spaces), `tests.rs`. `session.rs`: history and the saved session. `url.rs`: what the user typed (`interpret`).
  - `commands.rs`: `Action` (every bar command, `Action::ALL`), `Item`, `Sources`, `rank`/`score`, `inline_completion`, `insert_suggestions`. `scope.rs`: pure `BarScope` state machine and Tab follow-up builders. `suggest.rs`: known suggest endpoints, gating, and OpenSearch JSON parser. `keys.rs`: `keys.toml`, `Key`, `Chord`, `Keymap` (Rune keys and Windows virtual key codes). `theme.rs`: design tokens (`Theme`, bundled themes, `extends`). `config.rs`: `config.toml`. `window.rs`: `fit` a saved frame to the screens.
- `crates/engine`: Chromium (CEF). `pump.rs`: when Chromium's browser-thread work runs (pure, tested).
  - `seam.rs`: the seam as data. `Command`, `Host`, the `Engine` trait, `Cef` (live), `Replay`/`World` (tests), the trace format.
  - `lib.rs` (sectioned by `// ----` banners): Process start (`boot`, `start`, `pump`), Tabs (`create_tab`, `show`, `close_tab`), the extension popup panel (`open_popover`). `Event` and `Download` are defined at the top. `handlers.rs`: CEF handlers (`wrap_client!` and friends: load, display, focus, find, download, keyboard, DevTools observer). `page_menu.rs`: the page's right-click menu. `site_cdp.rs`: site permissions and data, busy pages, `send_cdp`. `audio.rs`: tab mute and audio signals. `recovery.rs`: load-error and crash classification, nav history parsing. `switcher.rs`: `Ctrl+Tab` switcher keys and the modifier ledger. `bench.rs`: hidden trace check/record, the perf bench, test input drivers.
  - `mac/`: AppKit. `mod.rs` (`NSApplication` subclass, pointer routing over the page, focus, `app_active`), `windows.rs` (child, page and overlay windows), `file_drag_guard.rs`. `bin/bundle.rs`, `bin/helper.rs`: the .app and Chromium's helper processes.
- `crates/app`: the Rune UI.
  - `state/`: `State` and every method that changes it. `mod.rs` (`State`, constructors, toasts, `step_sidebar`), `bar.rs` (command bar: `open_bar`, `close_bar`, `choose`, scopes), `tabs.rs` (archived spaces, `open_tab`, `navigate_active`, `select`, `close`, private browsing), `folders.rs` (kept links, folders, space rename), `actions.rs` (`run(Action)`, the dispatch for every command, `reload`, link preview, `shortcut`, `save_session`), `events.rs` (`on_engine`, Chromium's answers).
  - `lib.rs`: `poll` (the frame loop: engine events, files, saving), `on_key`/`chord_of` (the keymap). `scenes.rs`: `SCENES` (headless starting states). `main.rs`: process start (order matters).
  - Views: `view/` (`mod.rs` window, page card, favicons; `sidebar.rs` sidebar layout, space title, kept and regular sections, folders; `rows.rs` memoized tab rows and split rows; `pins.rs` pin grid and lifted drag card), `bar.rs` (command bar), `find.rs`, `downloads.rs`, `extensions.rs`, `look.rs` (theme tokens as Rune `Color`/`TextStyle`: start here for any colour or font), `icons.rs`, `overlay.rs` (the bar's window), `welcome/` (`mod.rs` onboarding state, steps, keys; `view.rs` onboarding UI).
  - `split.rs`: split view (two pages at once): the card layout, drop zones for a dragged tab, where both page windows go (`place`). The pair is `Space::splits` in `model/mod.rs`; the pointer goes to the page under it (`pointer::pick`, `mac::page_at`).
  - `sleep.rs`: sleeping tabs (a tab out of view for `[tabs] sleep_after` minutes lets its page go and keeps its row): what "asleep" and "in view" are, the deadline rules (`poll`, one comparison a frame), the busy question (`Command::AskBusy` / `Event::Busy`), `put_to_sleep`. Its flows: `tests/sleeping_tabs.rs`.
  - `files.rs`: the config folder, live reload, saving off the UI thread. `suggest.rs`: off-thread debounced search suggestion fetcher. `appearance.rs`: each space's colour and the window's transparency (the palette panel and the bar's Colour/Transparency commands). `mods.rs`: Luau mods. `poke.rs`: the `LOINTAIN_POKE` live test hook.
  - `tests/engine_replay.rs`: the headless flows' harness (`app`, `app_with`, `played_to_the_end`, `texts_in`); the flows themselves are in `tests/engine_replay/*.rs`, one module per area. `tests/traces/*.jsonl`, `tests/pages/`.
  - `tests/ui_flows.rs`: one test binary for the headless UI flows, one module per file in `tests/ui_flows/*.rs` (run one with `cargo test -p lointain --test ui_flows -- <module>::`); their shared helpers are in `tests/common/mod.rs`. `perf_gate`, `private_props`, `sleeping_tabs` and `cli_ipc` stay binaries of their own.
- `verify/`: the property ledger (`ledger.tsv`), mutation edit lists (`edits/`), `sweep.py`. `scripts/`: see the sections below (`perf-audit.sh`, `perf-live.sh`: Performance).

**Rune** (pinned rev in `Cargo.toml`; source at `opensrc path anomalyco/rune`, or `~/.cargo/git/checkouts/rune-*/<first 7 of the rev>`). Prefer `goToDefinition` from a use site. Where the usual lookups live:
- `TextStyle`, `Family`: `crates/rune-core/src/tok.rs`. `Color`: `crates/rune-core/src/color.rs`.
- `El` and builders: `crates/rune/src/el.rs`, `crates/rune/src/el/` (`Tx`: `el/tx.rs`, `ScrollSpec`: `el/scroll.rs`).
- `TextEdit`, `Key`, `KeyEvent`: `crates/rune-edit/src/`. `Transition`: `crates/rune-motion/src/transition.rs`.
- Windows: `crates/rune/src/window/spec/` (`WindowOptions::launcher_panel`, `SharedWindowSpec`). `SystemMaterial`: `crates/rune/src/system_material/`.
- Headless tooling: `crates/rune/src/tooling/` (`headless_run`), and the `Agent tooling` section of `crates/rune/README.md`.

**Slow commands: run them only when needed**
- Mutation sweeps (`100x verify mutate`, minutes each; the full `seam-sweep` runs hundreds of edits). While iterating, run a sample (`--max 20`) or only what you touched (`--file`, `--lines`). Run the full sweep once, at the end, in the background.
- Run long commands with the Bash tool's `run_in_background` and wait with `t3_background_wait`, not `sleep`/`until pgrep` loops.

## Design source of truth: Stitch

Lointain's design systems and reference screens live in Stitch project **`Lointain`** (`projects/17396770438875356456`):
- **Lointain — Air** (`assets/4279366770207130151`) — light mode, pastel Space washes, Liquid Glass translucency, OKLab semantic bar tones, Settings & core chrome.
- **Lointain — Private Night** (`assets/15401783372810614723`) — dark mode, solid `#0B0A10` frame, `#B8A6FF` lavender mark & exact inline incognito SVG (`icons::MASK`).

- **Lointain — Components** (`assets/2136081967462893896`) and its sheet screen `00.3 Components — generated from code`, left of Air on the canvas (x < 0, the only column no swimlane reaches; keep them there): every component as the code draws it. **Generated, never edit it in Stitch.** `scripts/design-system.py` renders each component in `design/components.toml` headlessly and reads its size, radius, fill, border, shadows and text styles from the render tree (`--tree`); the ids live in `design/stitch.toml`. The post-commit and post-merge hooks on `main` resync it in the background when the UI changes (`scripts/design-sync.sh`, log `target/design-sync.log`; off with `LOINTAIN_DESIGN_SYNC=0`). A new, renamed or removed component needs a `design/components.toml` entry (scene + element key; a key the app no longer draws fails the build); a changed one needs nothing. By hand: `python3 -I scripts/design-system.py build` (output in `target/design/`), `push`, or `sync` (push only if changed).

- **Base UI work on Stitch:** before implementing or modifying UI, check the design system (`list_design_systems`) and matching screen (`get_project` / `get_screen`) in Stitch. Follow each design system's `designMd` spec (exact hexes, radii, spacing, typography, real copy, and inline SVGs) alongside `defaults/themes/air.toml`, `crates/app/src/look.rs`, and `crates/app/src/private.rs`. Where Stitch's auto-generated Material palette differs from `designMd`, `designMd` and the Rust tokens win.
- **Mirror every visual change back into Stitch:** whenever you change colours, tokens, typography, spacing, icons, copy, or add/change a UI view in code, update Stitch in the same task:
  - Token, copy, or component-spec changes → call `update_design_system` on Air and/or Private Night.
  - Screen changes → update the affected screen (`edit_screens`), or regenerate it with `generate_screen_from_text` and place it in its workflow swimlane via `update_project` (`updateMask: ["screen_instances"]`).
- **Canvas rules when calling `update_project` (`screen_instances`):**
  - **Never set `groupId` / `groupName` or `type: "SCREEN_INSTANCE"` on regular screens.** Leave `type` omitted on normal screens (only use `type: "DESIGN_SYSTEM_INSTANCE"` for design systems and `type: "TEXT_INSTANCE"` for row headers). Setting `groupId` without a matching `GROUP_INSTANCE` causes Stitch to hide those screens on the canvas.
  - **Retire superseded screens with `"hidden": true`, never by omitting them.** Omitting an existing screen from `screenInstances` causes Stitch to auto-re-link it visibly at the bottom of the canvas.
  - **Keep the journeys and their branches intact.** Row `00` holds the design systems. Below it, each numbered row is one journey's main path, left → right in user order: `01` First run, `02` Browse a page, `03` Work with tabs, `04` Split view, `05` Spaces, `06` Keep and find again, `07` Private browsing, `08` Settings. A side path is a **branch row** under its journey (`↳ 2A`, `2B`, …), starting at the x of the screen it branches from, its header naming that screen (`↳ 2B · LINKS — from 2.3 Page open: …`). Screen labels carry the step (`2.3`, `2B.4`). A new screen goes at the end of its path; a new side path becomes a branch row, not a longer main row (a main row of more than ~6 steps means a branch is missing). Rows step 1560 px (header to header), journeys get 440 px more; columns step 1440 px. When a row is added, move every row below it down rather than overlapping. Keep each `TEXT_INSTANCE` header **220 px above** its row's screens (`header_y = screen_y - 220`) so it doesn't overlap Stitch's built-in screen labels.

## Settings parity: Native Settings, Command Bar, and CLI

- **Every settings parameter must be changeable from all three surfaces:** the native Settings screen (`lointain://settings`, `crates/app/src/settings/mod.rs` + `view.rs`), the command bar (`crates/app/src/state/bar.rs` / `crates/core/src/commands.rs` / `crates/core/src/scope.rs`), and the CLI (`crates/core/src/cli.rs` / `crates/app/src/cli.rs`).
- Whenever you add, rename, or change a settings parameter, wire it through all three surfaces (and persist it to `config.toml` / `keys.toml` consistently) in the same task.

## Default: headless Rune

Rune draws the whole browser UI (sidebar, spaces, command bar, find, downloads) from `State`. A debug build runs it headlessly, with demo data, the real renderer and layout, and a virtual clock. It opens no window and loads no Chromium, so it never takes focus.

```sh
cargo build -p lointain --features tooling
L=target/debug/lointain
$L --list-scenes                                    # named starting states (SCENES in crates/app/src/scenes.rs)
$L --scene bar --snap out.png --at 1.0 --scale 2    # one PNG
$L --scene bar --tree tree.json --settle            # elements, rects, styles, a11y tree as JSON
$L --scene bar --script steps.json --frames 24 --every 3 --strip strip.png   # scripted taps and keys
$L --scene settings --script crates/app/tests/steps/settings-swatch.json --frames 24 --every 3 --strip strip.png   # an example script
scripts/snapshots.sh [dir]                          # every scene as a PNG (default target/snapshots)
scripts/compare-scenes.sh <rev> [WxH]               # every scene here and at <rev>, PNGs compared byte for byte
scripts/code-size.sh [rev]                          # lines, comments, assertions, files over 1,500 lines in crates/
```

- **A change meant to draw nothing new** (a refactor, a move, a perf change): `scripts/compare-scenes.sh origin/main` must print "N of N identical". It builds `<rev>` in a temporary worktree with its own target dir (`target/compare-base-target`), so it takes a few minutes the first time. The scenes draw the same on every checkout (the demo extension has a fixed fake id and folder).

- **A new UI state to look at:** add a scene to `SCENES` in `crates/app/src/scenes.rs` and snapshot it. Don't launch the app to get there.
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

1. Write a test in `crates/app/tests/engine_replay/` (the module for its area; `engine_replay.rs` holds the shared helpers): `app(steps)`, or `app_with(steps, world, tweak)` to set the world or the state (the engine is an argument of `State::with`, so nothing reaches real Chromium first). Drive keys and clicks, then call `played_to_the_end` (no mismatch, all played) and assert what is on screen (`texts_in(rt, key)`) or in `replay.host`.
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

- **The app side** (`cargo test -p lointain --test engine_replay`, about 0.2 s, and the pre-commit hook). Two sweeps check the tests would notice a break: every action call in `crates/app/src` planted as a no-op (`python3 -I verify/sweep.py`, then `100x verify mutate seam-sweep --edits verify/edits/seam-sweep.json --jobs 4`), and every arm of `State::on_engine` emptied and every plain `if` in the event handling turned round (`python3 -I verify/sweep.py --events`, row `seam-events-sweep`). Sites left out on purpose carry `// sweep: allow, <reason>` (`grep -rn "sweep: allow" crates/app/src`); a new call site joins the sweep by itself. The sweeps plant whole calls, emptied arms and turned conditions only, not every wrong argument.
- **The Chromium side** (`scripts/check-traces.sh` after `scripts/bundle.sh`, about 30 s, needs the network): plays each trace's commands into real Chromium, hidden in a process that cannot become the active app (agents may run it, no `LOINTAIN_E2E`), and checks the recorded events still come back in order. Extra events between them are allowed, except a failed load or a crash, which always fails; focus events are not asked for. A trace passes only on its `ok` line: a run killed before it said so is "no result". Run it after a Chromium (CEF) upgrade or a change in `crates/engine`; when it fails, Chromium changed: record the flow again and see what the replay tests say.
- It checks pages loading, titles and addresses, navigation and back/forward, two tabs, the lock, find's counts and a failed load. A command Chromium answers with no event (zoom, focus, a favicon fetch, stop finding, the colour scheme) is sent but not checked; each `ok` line names them. It does not check focus (it would take focus), extension popups and downloads (an extension's id and a download's path depend on the machine), print and devtools (a dialog or a window), where windows land (no window is shown), or `OpenTab`, `Closed`, `Crashed`, `Favicon`, `Download` (no trace holds them). Those stay in `scripts/check-live.sh` (focus and real keys: `scripts/check-live-focus.sh`).
- **Limits of a replay.** It answers a command all at once, so a test can't stop between two of Chromium's events: cut the trace where the test should stop (`stop_a_loading_page`). It checks the order of commands, not their timing against events: a hidden recording puts the app's next command after the whole answer, while the app may send it at once (`CreateTab` then `FocusPage`), and the replay accepts both. Only a trace recorded through the real app holds the true interleaving (`open-page-live.jsonl`). `Host` calls are checked only where a test asserts them (`replay.host`).

## Performance: a headless gate on every commit, a live audit before merging

The browser UI (Rune), Chromium's browser-side work and every trackpad event on its way to the page share the main thread. Anything the UI does while a person scrolls or watches a video can cost the page a frame. A change that makes pages less smooth is refused, the same way a broken flow is.

- **On every commit (pre-commit, headless, about 1 s):** `crates/app/tests/perf_gate.rs`. Idle frames send nothing to Chromium or AppKit and ask for no redraw. A page repeating the same title or loading state costs no redraw (Chromium repeats titles: see `navigate.jsonl`). A frame of `poll` stays under 0.5 ms on average, and a full redraw of the UI with 200 tabs (view and layout, headless) under 1.3 ms (about 0.65 ms today, 2.0 ms before the memoized sidebar rows of #42, 0.1 ms with one tab: the cost grows with the sidebar). Switching tabs or spaces sends exactly the page's focus and shows its window (2 window calls, about 0.2 ms); a new tab from the bar costs about 0.5 ms a frame. GPU paint is in no gate. Also `crates/engine/src/pump.rs`: Chromium's work is scheduled no later than it asked. A sooner ask replaces a pending later timer, and "now" asks coalesce. Plant a redraw with `LOINTAIN_PERF_GATE_PLANT=redraw` to watch the gate fail.
- **Before merging a change to `crates/` (by hand, about a minute; the owner does not want git to start a browser by itself):** `scripts/bundle.sh --release && scripts/perf-audit.sh --runs 3`. The pre-push hook only reminds you; `LOINTAIN_PUSH_AUDIT=1` makes it run the audit and block. Real Chromium loads `crates/app/tests/pages/bench.html`, a YouTube-shaped page: a real 60 fps video (`bench.webm`, made with ffmpeg's test pattern) pinned like a mini-player, a canvas animation, and 400 thumbnails. Its window sits behind every other window and the process never activates, so agents may run it. The audit scrolls the page for 6 s with precise, phased wheel events at 120 Hz, as a trackpad does, through AppKit's event path, with 4 ms of stand-in UI work per frame. It reports the page's frame gaps, the share of uneven scroll frames, the video's dropped and late frames, how late the main thread ran, and how late Chromium's work ran. It refuses to measure a locked screen or a stale build (exit 2). It fails when a median goes over `verify/perf-budget.tsv`, or when uneven scroll frames rise more than 4 points over the last audit of the same build, and appends a row to `verify/perf-ledger.tsv` (keep the ledger in git: it is the trend). `--legacy` measures the old pump scheduling, for a before/after. `--load MS` changes the stand-in UI work.
- **Against the real app (takes focus about 15 s, needs `LOINTAIN_E2E=1`):** `scripts/perf-live.sh [secs] ["?yt=VIDEO_ID"]`. The same scroll runs through the live app (the `scroll=SECS` poke step), with the whole UI running. Pass a YouTube id to play a real video (muted) above the grid. `LOINTAIN_PERF=1` on any run prints `perf:` lines at quit: Chromium's pump (lateness, long work), main-thread stalls, and the UI's polls, redraws and events by kind.
- **What moves the numbers:** main-thread time. Video frames do not depend on it (0 dropped even with 14 ms of UI work a frame); scrolling does. In the audit, 14 ms of UI work per frame takes uneven scroll frames from about 3-5% to 35-99% (it varies from run to run at that load). Keep work out of `poll` and `on_engine` unless something on screen changed, and return `false` from `on_engine` when nothing did. What remains is Chromium's: CEF's external pump (`libcef/browser/browser_message_loop.cc`, `MessagePumpExternal::Run`) keeps the main thread for up to 10 ms while its next delayed task is due within that slice, which shows as `work_long8` and matches the main thread's 8 ms+ stalls.
- **The pointer over the page (checked by the owner with a real trackpad, 2026-12-09):** the page is a child window over the browser window, and AppKit treats the browser window as if the page were not there. `mac/mod.rs` handles it in four places:
  - `pointer_moved`: while the pointer is over the page, the browser window's cursor rects are off and Rune is told the pointer left. Moves aimed at the browser window are dropped, or rebuilt for the page when its window is not key.
  - `crossing_over_page`: the browser window's enter, exit and cursor-update events over the page are dropped. AppKit answered each exit with the arrow, so the hand over a link flickered.
  - `page_follows_main`: `CefNSWindow` reports itself main while its parent is, and a child window never becomes main. Chromium ignores moves in a window that is neither key nor main, so after a click in the sidebar the page showed no hover. The browser window's close, minimise and zoom buttons also stay coloured while the page has the keys. Key is left alone, because Chromium takes ⌘ shortcuts only in the key window.
  - `page_cursor`: from CEF's `on_cursor_change`, the app sets the page's cursor while the browser UI is key. Chromium sets it only in the key window.

  `moves_dropped` in the perf line counts the dropped moves and crossings. `LOINTAIN_POINTER=legacy` turns all of this off for a comparison. `LOINTAIN_CURSOR_TRACE=1` logs every `[NSCursor set]` with its event and callers. It is slow (call stacks), so its perf numbers don't count.

## Only when needed: end to end against the real app

These need Chromium, CEF windows or real macOS behaviour, so a headless run can't show them: extensions and their popups, downloads, sign-in popups, background tabs, the lock on a certificate error, crashes, window placement, restoring tabs, focus and keys reaching the page. Pages, titles, navigation, find and the bar are already proven by the replay tests and `scripts/check-traces.sh`: don't add a live run for them.

- **`scripts/check-live.sh` takes no focus: agents may run it** (no `LOINTAIN_E2E`, about 2 minutes, after `scripts/bundle.sh`, needs the network and an unlocked screen). The whole app runs with `LOINTAIN_BACKGROUND=1` (`engine::Options::background`): a process that cannot become the active app (as the trace check), its window kept behind every other window and deaf to the mouse, `activate` a no-op, App Nap held off, and the UI woken from Chromium's heartbeat (a covered window gets no frame callbacks). Each run quits itself and must log `background: took_focus=false`; a run that hangs is sampled into `target/check-stuck-N.txt`. It never stops another Lointain. A new live check goes here when it does not need focus: drive it with `LOINTAIN_POKE` steps that need no bar (`open=URL` opens a tab).
- **`scripts/check-live-focus.sh` takes focus (about 25 s): only real keys into the page (`press=`) and the bar holding while the app starts.** It, `scripts/run.sh` and `scripts/live.sh` refuse to start from an agent's shell. They stop a running app (the one with no arguments) first, never a hidden `--check-trace` or `--record-trace` run. Set `LOINTAIN_E2E=1` to run them, and only when the change touches keys or focus.
- Prefer the check scripts (they check from the log, with no screenshots) over launching by hand and looking.
- Quit the app as soon as you are done. `scripts/live.sh` kills any running Lointain first, so two agents can't run end to end at the same time: if one is already running, wait for it rather than killing it.
- Never run `scripts/install.sh` unless asked.
