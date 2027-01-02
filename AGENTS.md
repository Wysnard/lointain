# Working on Lointain as an agent

Several agents often work on this repo at once, beside a person using the same Mac. The real app takes keyboard focus when it opens, so every launch pulls focus away from the person and from the other agents. **Check UI headlessly. Open the real app only for an end-to-end check that needs it.**

## Rules that live beside the code

Some folders have an `AGENTS.md` of their own. **Read it before changing anything in that folder, or for the task beside it here:** some agents load it by themselves, not all do.

| File | Read it for |
|---|---|
| `crates/ui/AGENTS.md` | a new or changed shared component, and looking at one on its own |
| `crates/docs/AGENTS.md` | a component's docs page, its preview, its behaviour test |
| `crates/core/AGENTS.md` | a setting added, renamed or changed (all three surfaces) |
| `crates/app/AGENTS.md` | a new UI state, a layout or behaviour to prove, performance |
| `crates/engine/AGENTS.md` | any flow that reaches Chromium (also from `crates/app`), traces, a CEF upgrade |
| `design/AGENTS.md` | the board: a step added, renamed or removed in what a person does |
| `docs/agents/reports.md` | crash reports and feedback: reading them, finding the cause, the inbox |
| `scripts/AGENTS.md` | how worktrees, the CEF cache and the target seed are set up and cleaned |

A new rule about one folder goes in that folder's file, with a `CLAUDE.md` beside it that holds only `@AGENTS.md`. A rule stays here when it holds everywhere, or when breaking it would hurt the person using this Mac. Say each rule in one place.

## Fix the structure, not the symptom

1. **Make the smallest change that removes the cause.** First run `git log --grep='^fix' -- <file>`: if the same mechanism was fixed before, test what those fixes assumed, then fix the model. If that outgrows the task, say so before doing it.
2. **Don't hide a state that should be impossible** behind a default or a silent return. Fail in a debug build; in a release, log it and refuse the action.
3. **Make illegal states unrepresentable.** Prefer a data-carrying enum or a table over another boolean or parallel `Option`s, and keep state inside the phase it belongs to so transitions clear it automatically (no co-dependent `Option`/`bool` soup or multi-field reset tuples).
4. **Take `T`, not `Option<T>`, when `None` is a no-op.** Branch at the call site (`if let Some(x) = ...`) instead of passing `Option<T>` just to `let Some(x) = x else { return };`, so leaf functions stay single-purpose and don't force tests to cover a dead `None` path.
5. **Guard preconditions once at the top; `match` enums exhaustively.** Unpack and validate `Option`/boolean preconditions up front with early-return guard clauses (`let Some(x) = ... else { return };`, `if !cond { return; }`) so the body stays flat instead of scattering repeated checks. For multi-variant enums, prefer exhaustive `match` over `if let` or wildcard guards so the compiler catches every call site when a variant is added.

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
- `cargo` workspace: `crates/core` (the model and rules: no drawing, no Chromium) → `crates/ui` (design tokens and shared components) → `crates/engine` (Chromium through CEF, AppKit) → `crates/app` (the Rune UI, `State`, the CLI). `site/` is the website, plain HTML in the theme's colours, no crate; `crates/docs` is the component docs; `crates/trial` is a trial tool in a workspace of its own.
- A new source file gets a clause in the code map: `scripts/code-map-gaps.sh` lists the files it does not name (zero today), and the test `every_source_file_is_named_in_the_code_map` (`crates/app/src/lib.rs`, run by `cargo test`) fails on one.

**Slow commands: run them only when needed**
- Mutation testing (`100x verify mutate`, `seam-sweep`, cargo-mutants and the workspace runner). Use at most **10 mutants total per task** across properties, retries, rounds, helpers and hand-planted defects. Count invalid edits too. Only mutate changed lines and run relevant tests. Choose a focused property and pass `--file <path> --lines <start>-<end> --max <remaining>` for each changed range. For `--edits`, check the targets and list length first. If no focused check fits or the budget runs out, report the gap and stop mutation testing. Only an explicit user request for that scope permits `--all`, a workspace run, a full sweep, a larger edit list or more than 10 mutants. This applies in the background and at task completion too.
- Run long commands with the Bash tool's `run_in_background` and wait with `t3_background_wait`, not `sleep`/`until pgrep` loops.

## Worktrees

T3 runs `scripts/worktree-setup.sh` in each new worktree (safe to run again, and in the main checkout): the shared CEF cache, a `target/debug` with the dependencies already compiled, `cargo fetch` and the git hooks. `scripts/worktree-gc.sh` reports the build output that piles up in worktrees, and deletes it with `--yes`. How both work: `scripts/AGENTS.md`.

## Commit messages and pull request titles

Both are conventional commits: `type(scope): description`, the scope optional, `!` before the colon for a breaking change (it makes the next version 1.0.0: only when the owner asks). Types: `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`, `ci`, `chore`, `style`, `revert`. The title of a pull request matters most: squashed, it is the commit on `main`, from which the next release takes its version (breaking: major, `feat`: minor, anything else: patch) and its changelog (`feat`, `fix`, `perf`, `revert`). So use those four only for what a person using Lointain would notice, and write the description for them. The rule is `scripts/check-commit-message.sh`, run by the `commit-msg` hook and by the `pr-title` check on GitHub. Merging releases nothing: `scripts/release.sh` (T3's "Release Lointain" button, the owner's to press) releases what is on `main`. `--dry-run` shows the version and notes (`scripts/next-release.py`) and releases nothing.

## Design source of truth: the code, its docs and the board

- **Components: `crates/ui`, documented in `crates/docs`** (https://lointain-components.pages.dev, published from `main`; `scripts/docs.sh --web` builds it here with no focus taken). Before building any UI, look for the component there and use it. A view never draws its own button, field, menu, popover, dialog, notice, card, setting row, empty state or badge; when a component lacks something, add an option to it.
- **Colour, type, shape and icons** are the docs' Foundations pages, worked out by `derive` (`crates/core/src/derive.rs`) from a few inputs in `defaults/themes/air.toml` and the one colour a person picks for a Space: every colour, edge and shadow of the browser, the website and the docs, in the light, in the dark and in private browsing. No finished colour is written down, so there is no light and dark pair to keep in step. `theme.css` is written from the same for the web pages. How to change or add one: `crates/ui/AGENTS.md`. The docs show the light look and Private Night. The same look in the dark (`Look::deep`) is seen in the scenes: `LOINTAIN_SCENE_DARK=1`. Take a colour, a shadow or a font from `Look` by its role, never as a hex value or a number of points (six sizes of text, which follow Settings → Look → Text size: `crates/ui/AGENTS.md`): `views_name_no_colour_of_their_own` fails on one, and `pages_of_the_web_name_no_colour_of_their_own` in the HTML and CSS.
- **What says "this is Lointain" is the horizon** (`crates/ui/src/horizon.rs`, the docs' Horizon page): the ring, the serif titles, the far landscape. `PLACES` says how much of it each place may show. A new place is added there first.
- **A change to what a person does needs a scene, and its step on the board**, in the same change: `design/AGENTS.md`.
- Stitch is retired: its project is an old archive, not to be read or updated.

## The CLI and settings

- **The CLI is for dev builds only.** The released app refuses every command but `lointain mcp`, which it starts itself, and its socket answers only that agent's run (`runs` and `answers` in `crates/core/src/cli.rs`). So nothing written for people (the README, the guide, the site, a message in the app) names a command or says how to connect an agent. The check scripts that use the CLI need a debug bundle (`scripts/bundle.sh`, no `--release`).
- **Every setting must be changeable from the Settings screen, the command bar and the CLI,** wired in the same task: `crates/core/AGENTS.md`.

## Default: headless Rune

Rune draws the whole browser UI (sidebar, spaces, command bar, find, downloads) from `State`. A debug build runs it headlessly, with demo data, the real renderer and layout, and a virtual clock. It opens no window and loads no Chromium, so it never takes focus.

```sh
cargo build -p lointain --features tooling
L=target/debug/lointain
$L --list-scenes                                    # named starting states (SCENES in crates/app/src/scenes.rs)
$L --scene bar --snap out.png --at 1.0 --scale 2    # one PNG
LOINTAIN_SCENE_DARK=1 LOINTAIN_SCENE_COLOUR=#1BA39C $L --scene bar --snap out.png   # any scene on a dark Mac, in another colour
LOINTAIN_SCENE_TEXT=largest $L --scene bar --snap out.png   # any scene at another Text size (default, large, largest)
$L --scene bar --tree tree.json --settle            # elements, rects, styles, a11y tree as JSON
$L --scene bar --script steps.json --frames 24 --every 3 --strip strip.png   # scripted taps and keys
$L --scene settings --script crates/app/tests/steps/settings-swatch.json --frames 24 --every 3 --strip strip.png   # an example script
scripts/snapshots.sh [dir] [--filter GLOB,...]      # scenes in parallel as PNGs (default target/snapshots)
scripts/compare-scenes.sh <rev> [WxH] [--filter G]  # parallel PNG byte compare + pixel/diff PNG + --tree element diff
scripts/check-changed.sh [--fast|--scenes|--live]   # suggest or run tests, scenes, traces & live runs for changed files (falls back broad)
scripts/check-lints.sh                              # the Clippy lints a pull request must pass (which and why: Cargo.toml)
scripts/code-size.sh [rev]                          # lines, comments, assertions, files over 1,500 lines in crates/
```

- **A change meant to draw nothing new** (a refactor, a move, a perf change): `scripts/compare-scenes.sh $(git merge-base origin/main HEAD)` must print "N of N identical". It builds `<rev>` in a temporary worktree with its own target dir (`target/compare-base-target`), so it takes a few minutes the first time. The scenes draw the same on every checkout (the demo extension has a fixed fake id and folder).
- **Default edit loop:** run `scripts/check-changed.sh --fast` (builds selected targets once with `--features tooling` so dev snapshots and tests share artifacts, then runs only affected suites in parallel). When running `lointain` tests by hand, pass `--features tooling` (`cargo test -p lointain --features tooling --test ui_flows`) to reuse the same build; `scripts/ci-test.sh` and `scripts/bundle.sh` still cover the non-`tooling` build that ships. Avoid `cargo test --workspace` on this Mac while iterating.
- **On a pull request, GitHub runs no tests: it compiles the code and runs the Clippy lints** (`.github/workflows/check.yml`, the required check named `test`) **on Linux**, because GitHub's Macs are often all taken. **Testing is yours, before you open it:** run `scripts/check-changed.sh --fast`, which covers suites the pre-commit hook leaves out (`lointain --lib`, `whole_app`, `crates/core`). No need for `cargo test --workspace`. The whole suite (`scripts/ci-test.sh`) runs on a Mac after each merge that touches the code (`test-mac.yml`, which blocks nothing), and `gh workflow run test-mac.yml --ref <branch>` runs it on a branch. `crates/engine` and `crates/app` must keep compiling on Linux: what needs AppKit or a Mac-only system call goes behind `#[cfg(target_os = "macos")]`, with a do-nothing side where the code around it needs one. Mac-only code is not compiled by that check, so check a change to it here with `cargo check --workspace --tests`. `release.yml` records that check itself on the two commits it makes (the version bump, the Homebrew Cask).
- **Logic:** `cargo test` (`crates/core` holds the model, ranking, themes and keys; the claims in `verify/ledger.tsv` name their tests).
- **One claim, one home.** Test a behaviour at the lowest layer that can show it break: `crates/core` for rules, `ui_flows` for what is drawn and clicked, `engine_replay` for what is sent to Chromium, live checks only for what needs real Chromium or macOS. A higher layer tests that the pieces are connected (usually one case), not the rule's edge cases again. Before adding a test, search that feature's module and extend the test that is there. Name modules after the feature, not the audit that found the bug. Overlap across layers is fine when the tests can fail for different reasons, and so is a regression test that pins a specific past bug; the waste is the same claim proven twice at the same layer.
- Write output under `target/` or your scratch dir, never the repo root.
- `scripts/install-hooks.sh` turns on, for the worktree it runs in, a pre-commit hook (`scripts/hooks/pre-commit`): a commit that touches `crates/` runs the headless checks (the replay tests, the UI flows (`ui_flows`) and the seam's unit tests among them), and is refused if one fails. The hook builds once and runs the suites side by side, the seam's tests only when `crates/engine`, `crates/core` or a Cargo file is staged; it prints its time (8-10 s after an edit to `crates/app/src` on a busy Mac, about what it was before: most of it is compiling the app crate and its test crates, plus about 1 s of macOS checking each freshly built test binary on its first run; about 1.6 s with nothing to build). `cargo test --workspace` takes 15-19 s after such an edit and 6-7 s with nothing to build. Fix the test rather than skip it (`--no-verify`).

## Chromium and performance

- A flow that reaches Chromium runs headlessly against Chromium's recorded answers: `crates/engine/AGENTS.md`.
- The browser UI does no work while nothing changes: `crates/app/AGENTS.md`.

## Only when needed: end to end against the real app

These need Chromium, CEF windows or real macOS behaviour, so a headless run can't show them: extensions and their popups, downloads, sign-in popups, background tabs, the lock on a certificate error, crashes, window placement, restoring tabs, focus and keys reaching the page. Pages, titles, navigation, find and the bar are already proven by the replay tests and `scripts/check-traces.sh`: don't add a live run for them.

**Read `docs/agents/live-checks.md` before running or changing one of these.** All four run after `scripts/bundle.sh`, take no focus, and agents may run them:

- `scripts/check-live.sh`: the whole app in the background, checked from its log. A new live check that needs no focus goes here.
- `scripts/check-page-tools.sh`: after a change to the page scripts in `crates/core/src/cli.rs` or to `crates/core/src/mcp.rs`.
- `scripts/session.sh start|poke|inspect|shot|cli|stop`: your own background Lointain to drive and inspect interactively without restarting Chromium or taking focus. Never drive the dev or the installed profile for that, and always stop what you started.
- `scripts/break-live.sh [scenario]`: the live break hunt.

These rules always hold:

- **`scripts/check-live-focus.sh` takes focus (about 25 s): only real keys into the page (`press=`) and the bar holding while the app starts.** It, `scripts/run.sh` and `scripts/live.sh` refuse to start from an agent's shell. They stop only this checkout's running `dist/Lointain.app` (never `/Applications/Lointain.app` and never a hidden `--check-trace` or `--record-trace` run). Set `LOINTAIN_E2E=1` to run them, and only when the change touches keys or focus.
- Prefer the check scripts (they check from the log, with no screenshots) over launching by hand and looking.
- Quit the app as soon as you are done. `scripts/live.sh` kills this checkout's running `dist/Lointain.app` first, so two agents can't run end to end in the same checkout at the same time: if one is already running, wait for it rather than killing it.
- **Installed release vs. dev checkout:** The owner may have the released `/Applications/Lointain.app` (`app.lointain.browser`, `~/Library/Application Support/Lointain`) installed and open as their daily browser. A `lointain` on `PATH` is a link to it, left by an older version.
  - Debug builds (`scripts/bundle.sh`) automatically use `app.lointain.browser.dev` (`Lointain Dev`, Sparkle off), and `scripts/run.sh` / Finder launches of `dist/Lointain.app` default `LOINTAIN_HOME` to `~/Library/Application Support/Lointain-Dev` (`scripts/live.sh` and check scripts use scratch homes under `target/`).
  - The two profiles differ on purpose. `scripts/copy-profile.sh installed-to-dev|dev-to-installed` replaces one with a copy of the other (plan only without `--yes`, refuses while either is in use, keeps a backup). It writes the owner's real profiles: **run it with `--yes` only when the owner asks for that copy.** After changing it, run `scripts/check-copy-profile.sh` (throwaway profiles, about 2 s).
  - **Never mix them up:** never kill or `osascript`-quit `"Lointain"` by name (always target `$PWD/dist/Lointain.app` or a PID), never touch `~/Library/Application Support/Lointain`, never run `scripts/install.sh` unless asked, and when testing CLI changes always run `./target/debug/lointain` or `./dist/Lointain.app/Contents/MacOS/lointain` (with `LOINTAIN_HOME`) instead of bare `lointain` on `PATH`.
