# Working on Lointain as an agent

Several agents often work on this repo at once, beside a person using the same Mac. The real app takes keyboard focus when it opens, so every launch pulls focus away from the person and from the other agents. **Check UI headlessly. Open the real app only for an end-to-end check that needs it.**

## Finding your way

Sessions here lose the most time to exploration: many small `sed -n` slices of the same few files and long `grep` chains through Rune's source. Start from the code map (`docs/agents/code-map.md`), then read with intent.

**How to read**
- **Navigate with the `LSP` tool (rust-analyzer), not `grep`:** `goToDefinition`, `findReferences`, `incomingCalls`, `workspaceSymbol`, `hover` for a type. It reaches into Rune and CEF's bindings too. Set up in `rust-analyzer.toml` (its own `target/rust-analyzer`, so it never locks your build) and `.claude/settings.json`. The first query after a session starts waits for indexing.
- **Read a file whole, once,** when it is under ~1,500 lines (check with `wc -l`). One full read costs less than ten slices. For longer files (`scenes.rs`, `settings/view.rs`, `engine/src/lib.rs`, `bar.rs`, `tab_menu.rs`, `core/src/scope.rs`, `history/view.rs`, `extensions.rs`, `page_menu.rs`, `appearance.rs`, `settings/mod.rs`, `view/sidebar.rs`, `drag.rs`, `app/src/cli.rs`, `core/src/model/mod.rs`, `spaces_footer.rs`), grep `// ----` banners to jump straight to the section you need: every file over 1,500 lines carries a named banner per 400 lines or so (`long_files_have_named_section_banners` in `crates/app/src/lib.rs` checks it).
- **Batch independent lookups in one message** (several reads, searches or LSP calls in parallel), not one per turn.
- **Edit with the Edit tool,** not `python3` heredocs or `sed -i`. Mixing the two made `Write` refuse stale files.
- Use `grep`/`rg` for text (strings, log lines, comments, `sweep: allow` marks), not for finding Rust symbols.
- **Blame past the big moves:** `git blame -C -C --ignore-revs-file .git-blame-ignore-revs <file>` (the file lists commits that moved code, such as #55; `-C -C` follows lines into the files they moved to). #55 also rewrote code in the dedupes of #52 to #54: for `core/src/scope.rs`, `app/src/cli.rs`, `app/src/ipc.rs`, `core/src/cli.rs` and the overlay window table in `app/src/lib.rs`, blame without the ignore file.

**Code map: `docs/agents/code-map.md`.** It says what every source file does, which tests cover it and which rules it holds. Search it for a file or feature before exploring the code (`rg -n "tab_menu" docs/agents/code-map.md`), and read your crate's part before a change that crosses files. It also says where the usual lookups live in Rune's source.
- `cargo` workspace: `crates/core` (the model and rules: no drawing, no Chromium) → `crates/ui` (design tokens and shared components) → `crates/engine` (Chromium through CEF, AppKit) → `crates/app` (the Rune UI, `State`, the CLI). `site/` uses `core` and `ui`; `crates/docs` is the component docs; `crates/trial` is a trial tool in a workspace of its own.
- A new source file gets a clause in the code map: `scripts/code-map-gaps.sh` lists the files it does not name (zero today), and the test `every_source_file_is_named_in_the_code_map` (`crates/app/src/lib.rs`, run by `cargo test`) fails on one.

**Slow commands: run them only when needed**
- Mutation sweeps (`100x verify mutate`, minutes each; the full `seam-sweep` runs hundreds of edits). While iterating, run a sample (`--max 20`) or only what you touched (`--file`, `--lines`). Run the full sweep once, at the end, in the background.
- Run long commands with the Bash tool's `run_in_background` and wait with `t3_background_wait`, not `sleep`/`until pgrep` loops.

## Worktrees

T3 runs `scripts/worktree-setup.sh` in each new worktree (safe to run again, and in the main checkout). It prints each step's time:
- **CEF:** one cache for every checkout at `/Users/Shared/lointain/cef-cache` (`CEF_PATH` in `.cargo/config.toml`, an absolute path on purpose: CEF's build script reruns, and CMake rebuilds its wrapper and everything above it, whenever that value changes). The setup makes its folder owner-only and fills it from an older cache instead of downloading.
- **target/debug:** an APFS clone of the **target seed** (`~/Library/Caches/lointain/target-seed/current`), built from scratch from one commit of `main` by `scripts/target-seed.sh`, so the dependencies are compiled and only the workspace's crates build. The post-merge hook on `main` rebuilds the seed in the background when `Cargo.lock`, a `Cargo.toml`, `rust-toolchain.toml` or `.cargo/config.toml` changed, and so does the setup of each new worktree, because a pull made with hooks off (as T3 runs git) skips that hook (log `seed.log` beside it; off with `LOINTAIN_TARGET_SEED=0`); `scripts/target-seed.sh --force` rebuilds it by hand. With no seed yet, the setup clones the most recently built checkout's `target/debug` instead (slow: it carries every build that checkout made).
- **`cargo fetch`**, alongside the clone, and **the git hooks** (`scripts/install-hooks.sh`).

`scripts/worktree-gc.sh` reports the build output that piles up in worktrees (`verify-copies`, `compare-base-*`, run outputs, and the whole `target/` of a worktree whose branch is in `main`, merged or squashed), and deletes it with `--yes`. It never touches source, git state or a worktree itself, and skips any worktree where a process is working. Give worktree paths to limit it to those. When a thread settles, T3 runs `scripts/worktree-gc.sh --settle` in its worktree (a project script, run on settle): the run outputs go and `target/debug` goes back to a fresh clone of the seed, so a resumed thread rebuilds only the workspace's crates; nothing happens while cargo or another process works there, and the main checkout keeps its `target/debug`.

## Commit messages and pull request titles

Both are conventional commits: `type(scope): description`, the scope optional, `!` before the colon for a breaking change (it makes the next version 1.0.0: only when the owner asks). Types: `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`, `ci`, `chore`, `style`, `revert`. The title of a pull request matters most: squashed, it is the commit on `main`, from which release-please picks the version and writes the changelog, and a merged `feat`, `fix`, `perf` or `revert` (or any breaking change) ships a release by itself. So use those only for what a person using Lointain would notice, and write the description for them. The rule is `scripts/check-commit-message.sh`, run by the `commit-msg` hook and by the `pr-title` check on GitHub. `scripts/release.sh` (T3's "Release Lointain" button, the owner's to press) releases `main` on demand, whatever the types: `--dry-run` shows the version and notes (`scripts/next-release.py`) and releases nothing.

## Design source of truth: the code, its docs and the board

- **Components: `crates/ui`, documented in `crates/docs`** (https://lointain-components.pages.dev, published from `main`; `scripts/docs.sh --web` builds it here with no focus taken). Before building any UI, look for the component there and use it. A view never draws its own button, field, menu, popover, dialog, notice, card, setting row, empty state or badge; when a component lacks something, add an option to it.
- **A component is a UI piece reused across the project.** Some are made from several smaller ones, with states and keys of their own, such as the command bar and the sidebar: the docs group them under "Put together". A piece used in one place only is not a component: it stays in its view and needs no docs page.
- **A new shared component** needs a page in `crates/docs/src/pages.rs` with its examples, in the same change; a new public function that draws a piece of one goes in a page's `pieces` or in an example. `every_component_in_the_code_has_its_docs` (`crates/docs/src/lib.rs`, in the `test` check a pull request needs) reads `crates/ui` and fails on one without: `cargo test -p lointain-docs`. A changed option needs nothing: its page reads the code. Components are named for what they are, never for where they show.
- **Every component page has a preview to try** (`Page::play`: the component with a few switches, or `Page::live`), all but the Foundations pages. A page of "Put together" needs a `Page::live`, the component really working with its states and keys over made-up content, on the rules of `crates/core` rather than a copy of them. `every_page_has_its_scene_options_and_examples` (`crates/docs/src/lib.rs`) fails on a page without.
- **Every component has its own behaviour test,** in `crates/docs/src/behaviour.rs`, named for its page (`text-field` is `text_field`) and in the same change as the component: it uses the page's preview and checks what a click, the keys and typing do, and that nothing happens when it is disabled. A new option that changes what a press or a key does extends that test. `every_component_has_its_behaviour_test` (same file) fails on a page without one; a component that is only drawn goes in its `STILL` list instead. One alone: `cargo test -p lointain-docs behaviour::dropdown`. What a component does in the browser stays in `ui_flows`. A story needs no test of its own: `every_variant_of_every_story_draws_its_component` (`crates/app/src/stories.rs`) opens each story and variant by itself.
- **Colour, type, shape and icons** are the docs' Foundations pages, read from `defaults/themes/air.toml` and `crates/ui/src/look.rs`. Take a colour or a font from `Look` by its role, never as a hex value.
- **The paths a person takes: the board** (`design/journeys.toml`, https://lointain-board.pages.dev, published from `main`). A new, renamed or removed step in a path is an edit there, in the same change. `ui_flows`' `board` module (`crates/app/tests/ui_flows/board.rs`, in the pre-commit hook and the `test` check a pull request needs) fails on a scene that is neither a step nor listed in `[scenes_without_a_step]` as another look of one, and on a step whose scene, ring or `from` is gone: `cargo test -p lointain --test ui_flows -- board::`. So a change to what a person does needs a scene. A step whose name or note no longer tells the truth is not caught: when you change a flow, read its steps there.
- Stitch is retired: its project is an old archive, not to be read or updated.

## Settings parity: Native Settings, Command Bar, and CLI

- **The CLI is for dev builds only.** The released app refuses every command but `lointain mcp`, which it starts itself, and its socket answers only that agent's run (`runs` and `answers` in `crates/core/src/cli.rs`). So nothing written for people (the README, the guide, the site, a message in the app) names a command or says how to connect an agent. The check scripts that use the CLI need a debug bundle (`scripts/bundle.sh`, no `--release`).
- **Every settings parameter must be changeable from all three surfaces:** the native Settings screen (`lointain://settings`, `crates/app/src/settings/mod.rs` + `view.rs`), the command bar (`crates/app/src/state/bar.rs` / `crates/core/src/commands.rs` / `crates/core/src/scope.rs`), and the CLI (`crates/core/src/cli.rs` / `crates/app/src/cli.rs`).
- A list of settings on any surface goes through `settings::offered()`, never `SETTINGS`, so a hidden section stays hidden; its keys still load, keep their values through edits and resets, and answer `lointain config get|set` by exact name.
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

- **One component on its own** (`crates/app/src/stories.rs`): `scripts/components.sh --snap [DIR]` draws every story and variant as a PNG, no focus (`target/debug/lointain --playground "Actions/Button" --variant Primary --snap out.png --crop component` for one); without `--snap` it opens a window with live controls, for a person. Components only, never a whole screen, and a story calls the function the browser draws with, never a copy of it. Its tests need `cargo test -p lointain --features tooling --lib stories`.
- **The components' docs** (`crates/docs`): a Rune page whose previews are the components, live. `cargo build -p lointain-docs`, then `target/debug/lointain-docs --scene button|switch|night|code --snap out.png --size 1280x4000` draws it with no focus; `scripts/docs.sh --web` builds the web pages (minutes), which `.github/workflows/deploy-docs.yml` publishes from `main` to https://lointain-components.pages.dev, `scripts/docs.sh` alone opens it as a Mac window, for a person.
- **The board: the paths a person takes, as a page to share** (`python3 -I scripts/board.py`, about 15 s, no focus; output `target/board/site/index.html`, `--open` shows it): the steps in `design/journeys.toml`, each a picture of its scene, on a canvas to pan and zoom (`design/board.html`). `.github/workflows/deploy-board.yml` publishes it from `main`. A changed view needs nothing; a new, renamed or removed step in a path needs an edit there, and a test holds you to it (see "Design source of truth").
- **A new UI state to look at:** add a scene to `SCENES` in `crates/app/src/scenes.rs` and snapshot it. Then place it on the board (`design/journeys.toml`): as a step, or under the step it is another look of. Don't launch the app to get there.
- **Layout or behaviour to prove:** read `--tree` JSON, or write a test with `App::headless_runtime` that drives clicks, keys and text input in `cargo test` (see the `Agent tooling` section of Rune's `crates/rune/README.md`: `opensrc path anomalyco/rune`).
- **On a pull request, GitHub runs the whole suite** (`.github/workflows/test.yml`, `scripts/ci-test.sh`, everything but `perf_gate`) **on Linux**, because GitHub's Macs are often all taken, and `main` requires its `test` check. So `crates/engine` and `crates/app` must keep compiling on Linux: what needs AppKit or a Mac-only system call goes behind `#[cfg(target_os = "macos")]`, with a do-nothing side where the code around it needs one. Mac-only code is not compiled by that check: the same suite runs on a Mac after each merge that touches the code (`test-mac.yml`, which blocks nothing), and `gh workflow run test-mac.yml --ref <branch>` runs it on a branch, so check a change to Mac-only code here with `cargo check --workspace --tests` before opening the pull request. So there is no need to run `cargo test --workspace` on this Mac before opening one: run the tests of what you touched. `release.yml` records that check itself on the two commits it makes (the version bump, the Homebrew Cask).
- **Logic:** `cargo test` (`crates/core` holds the model, ranking, themes and keys; the claims in `verify/ledger.tsv` name their tests).
- **One claim, one home.** Test a behaviour at the lowest layer that can show it break: `crates/core` for rules, `ui_flows` for what is drawn and clicked, `engine_replay` for what is sent to Chromium, live checks only for what needs real Chromium or macOS. A higher layer tests that the pieces are connected (usually one case), not the rule's edge cases again. Before adding a test, search that feature's module and extend the test that is there. Name modules after the feature, not the audit that found the bug. Overlap across layers is fine when the tests can fail for different reasons, and so is a regression test that pins a specific past bug; the waste is the same claim proven twice at the same layer.
- Write output under `target/` or your scratch dir, never the repo root.
- `scripts/install-hooks.sh` turns on, for the worktree it runs in, a pre-commit hook (`scripts/hooks/pre-commit`): a commit that touches `crates/` runs the replay tests, the UI flows (`ui_flows`), the perf gate and the seam's unit tests, and is refused if one fails. It builds once, runs the replay tests and the UI flows side by side, the seam's tests only when `crates/engine`, `crates/core` or a Cargo file is staged, and the perf gate last and alone; it prints its time (8-10 s after an edit to `crates/app/src` on a busy Mac, about what it was before: most of it is compiling the app crate and its test crates, plus about 1 s of macOS checking each freshly built test binary on its first run; about 1.6 s with nothing to build). `cargo test --workspace` takes 15-19 s after such an edit and 6-7 s with nothing to build. Fix the test rather than skip it (`--no-verify`).

## Flows that involve Chromium: replay a trace

**Read `docs/agents/chromium-traces.md` before adding or changing a flow that reaches Chromium, a trace, or `crates/engine`.** The rules most tasks need:

- While it runs, the app reaches Chromium only through `lointain_engine::Engine` (`crates/engine/src/seam.rs`), so a whole flow runs headlessly against Chromium's recorded answers: `cargo test -p lointain --test engine_replay --test ui_flows`.
- After a Chromium (CEF) upgrade or a change in `crates/engine`: `scripts/bundle.sh`, then `scripts/check-traces.sh` (hidden, agents may run it).
- After a CEF upgrade or a change to `crates/core/src/ext_manage.rs`: `scripts/check-ext-api.sh`, the same way.
- A trace holds addresses, page titles, typed text and local paths: check it before committing it.
- Recording through the real app takes focus: only with the owner's OK.

## Performance: a headless gate on every commit, a live audit before merging

**Read `docs/agents/performance.md` before changing `poll`, `on_engine`, Chromium's pump, the pointer code in `mac/mod.rs` or a memoized row, and when a gate or audit fails.** The rules most tasks need:

- The browser UI and Chromium's browser-side work share the main thread. A change that makes pages less smooth is refused, the same way a broken flow is.
- Keep work out of `poll` and `on_engine` unless something on screen changed, and return `false` from `on_engine` when nothing did.
- The pre-commit hook runs the headless gate (`crates/app/tests/perf_gate.rs`).
- Before merging a change to `crates/`, by hand: `scripts/bundle.sh --release && scripts/perf-audit.sh --runs 3` (about a minute, takes no focus). Keep `verify/perf-ledger.tsv` in git.
- After changing what a memoized row draws, or its key: `RUNE_VERIFY_MEMO=strict cargo test -p lointain`.
- `scripts/perf-live.sh` takes focus and needs `LOINTAIN_E2E=1`.

## Only when needed: end to end against the real app

These need Chromium, CEF windows or real macOS behaviour, so a headless run can't show them: extensions and their popups, downloads, sign-in popups, background tabs, the lock on a certificate error, crashes, window placement, restoring tabs, focus and keys reaching the page. Pages, titles, navigation, find and the bar are already proven by the replay tests and `scripts/check-traces.sh`: don't add a live run for them.

**Read `docs/agents/live-checks.md` before running or changing one of these.** All four run after `scripts/bundle.sh`, take no focus, and agents may run them:

- `scripts/check-live.sh`: the whole app in the background, checked from its log. A new live check that needs no focus goes here.
- `scripts/check-page-tools.sh`: after a change to the page scripts in `crates/core/src/cli.rs` or to `crates/core/src/mcp.rs`.
- `scripts/session.sh start|cli|stop`: your own Lointain to drive, for a live look no check covers. Never drive the dev or the installed profile for that, and always stop what you started.
- `scripts/break-live.sh [scenario]`: the live break hunt.

These rules always hold:

- **`scripts/check-live-focus.sh` takes focus (about 25 s): only real keys into the page (`press=`) and the bar holding while the app starts.** It, `scripts/run.sh` and `scripts/live.sh` refuse to start from an agent's shell. They stop only this checkout's running `dist/Lointain.app` (never `/Applications/Lointain.app` and never a hidden `--check-trace` or `--record-trace` run). Set `LOINTAIN_E2E=1` to run them, and only when the change touches keys or focus.
- Prefer the check scripts (they check from the log, with no screenshots) over launching by hand and looking.
- Quit the app as soon as you are done. `scripts/live.sh` kills this checkout's running `dist/Lointain.app` first, so two agents can't run end to end in the same checkout at the same time: if one is already running, wait for it rather than killing it.
- **Installed release vs. dev checkout:** The owner may have the released `/Applications/Lointain.app` (`app.lointain.browser`, `~/Library/Application Support/Lointain`) installed and open as their daily browser. A `lointain` on `PATH` is a link to it, left by an older version.
  - Debug builds (`scripts/bundle.sh`) automatically use `app.lointain.browser.dev` (`Lointain Dev`, Sparkle off), and `scripts/run.sh` / Finder launches of `dist/Lointain.app` default `LOINTAIN_HOME` to `~/Library/Application Support/Lointain-Dev` (`scripts/live.sh` and check scripts use scratch homes under `target/`).
  - The two profiles differ on purpose. `scripts/copy-profile.sh installed-to-dev|dev-to-installed` replaces one with a copy of the other (plan only without `--yes`, refuses while either is in use, keeps a backup). It writes the owner's real profiles: **run it with `--yes` only when the owner asks for that copy.** After changing it, run `scripts/check-copy-profile.sh` (throwaway profiles, about 2 s).
  - **Never mix them up:** never kill or `osascript`-quit `"Lointain"` by name (always target `$PWD/dist/Lointain.app` or a PID), never touch `~/Library/Application Support/Lointain`, never run `scripts/install.sh` unless asked, and when testing CLI changes always run `./target/debug/lointain` or `./dist/Lointain.app/Contents/MacOS/lointain` (with `LOINTAIN_HOME`) instead of bare `lointain` on `PATH`.
