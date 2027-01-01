# Live checks against the real app

When to run one, and the rules on focus and on the installed app, are in `AGENTS.md` ("Only when needed"): read those first.

## Pick the right script

| I want to… | Run this (after `scripts/bundle.sh`) | Focus? |
|---|---|---|
| Drive and inspect one live app without restarting Chromium | `scripts/session.sh start --test-sites …` | No (background) |
| Run automated end-to-end Chromium/AppKit regression checks | `scripts/check-live.sh [RUN_OR_TAG ...]` (`--list` for tags) | No (background) |
| Verify `lointain mcp` page scripts (`crates/core/src/cli.rs`, `mcp.rs`) | `scripts/check-page-tools.sh` | No (background) |
| Verify headless CLI (`--headless` & `--session`) against real hidden Chromium | `scripts/check-cli-headless.sh` | No (background) |
| Run hostile user-shaped break-hunt scenarios | `scripts/break-live.sh [scenario ...]` | No (background) |
| Test real keyboard focus into pages or foreground bar visuals | `LOINTAIN_E2E=1 scripts/check-live-focus.sh` (ask owner first) | **Yes** |

## Interactive investigation: `scripts/session.sh`

Each session is the whole app in the background, muted, with its own profile and control socket, so several agents can run one at once without touching each other's, the dev profile, or the installed app. Prefer this over `live.sh` / focus-taking runs for live investigation. Quote `?` steps in zsh so the shell does not try to glob them.

```sh
s=$(scripts/session.sh start --test-sites https://www.gnu.org/)     # temporary background session (--rebuild to bundle first; --foreground with LOINTAIN_E2E=1 restores focus on stop)
scripts/session.sh poke --list                                      # print every supported poke step and wait-* gate
scripts/session.sh poke "$s" wait-loaded wait-rect 'state?' windows # run poke/wait steps live over IPC without restarting Chromium
scripts/session.sh inspect "$s"                                     # starts with a 1-line active-tab OK/FAILED status, then state?/focus?/split?/overlays?/windows/check? (exits non-zero on failed load or check BAD)
scripts/session.sh shot "$s" before                                 # window-server PNG capture into session's shots/ dir (deduplicated)
scripts/session.sh cli "$s" open http://127.0.0.1:8000/             # any `lointain` CLI command (status, snapshot, click, screenshot, ...)
scripts/session.sh log "$s" 40                                      # tail of app.log
scripts/session.sh stop "$s"                                        # always stop what you started (`stop --all`: this checkout's)
scripts/session.sh start login-test [URL]                           # named: kept in target/sessions between starts; `rm login-test` deletes it
LOINTAIN_HOME=$(scripts/session.sh home) ...                        # only the folder, for a script of your own
```

- **Default to a temporary session.** Name one only when tabs or logins must survive a restart.
- **Truthful gates:** `wait-loaded` and `inspect` fail immediately (non-zero, with reason) on recovery/load-failed pages as well as Chromium certificate and security/policy errors (e.g. `https://expired.badssl.com/`, `http://127.0.0.1:1/`), and `inspect` checks both the active tab and its active split partner. HTTP 404/500 responses count as loaded because the server answered with a page.
- **Background screenshot caveat:** in a background session macOS skips redrawing occluded Rune UI windows, so the command bar (`overlays?` reports `Bar none`), sidebar, address bar, and native recovery screens ("This page didn't load") can be stale or blank in `shot` PNGs. Use `session.sh inspect` for live UI/recovery state, `lointain --scene <name> --snap` for Rune UI pixels (including recovery screens), or `LOINTAIN_E2E=1 session.sh start --foreground` for live UI captures.
- **Isolation & cleanup:** only touches this checkout's sessions (`LOINTAIN_SESSIONS_DIR` defaults to `target/sessions`; temp sessions live in `LOINTAIN_TMP_SESSIONS_DIR`). Stop sessions before `scripts/bundle.sh`. Not the CLI's own `--session NAME` (which is Chromium alone, with no browser UI). After changing `session.sh` or `test-sites.py`, run `scripts/check-session.sh`.

## Automated suites (no focus)

- **Keys into a page** (`press=`, `hold=`, `type-page=`) are posted once the page takes them: on screen, Chromium's view of it first responder, and in the key window except in a background run. `[poke] keys:` says a page did not as typing began, why, and, when the app's last focus request was for that page, how long before: long before, outside a background run or with hosted pages, that may be a bug a person meets, unless the bar, a menu, the agent's or the report's card, an extension's popup or a click has taken the keys since: those are not counted as focus requests. `keys late` is a key that then waited; `keys lost`, one given up or still waiting at a `quit` step (not at `plan-end`), fails `break-live.sh` and `check-live-focus.sh`. A key posted into a page still loading says so: its document may not take it.
- **`scripts/check-live.sh`:** 23 independent runs, 4 at a time (`LOINTAIN_CHECK_JOBS` to change, `--list` to see tags, pass numbers or tags like `scripts/check-live.sh ext split` or `LOINTAIN_CHECK_ONLY="17 18"`). Needs an unlocked screen and no network. Debug bundles (`scripts/bundle.sh`) are incremental unless `--full` is passed.
  - Each run logs to `target/check-live/run-N-K.log` (hangs sample into `stuck-N-K.txt`), quits itself, and must log `background: took_focus=false showed_window=false`. A stale `target/check-live.lock` from a killed run is taken over automatically.
  - Prefer event-driven `wait-*` gates (`wait-loaded`, `wait-url=`, `wait-title=`, `wait-rect`, `wait-popover`, `wait-no-popover`, `wait-download-done`, `wait-recovery`, `wait-tabs=N`, `wait-space=NAME`) and relative `then:` / `+0.3:` steps over fixed timestamps. Run `scripts/session.sh poke --list` for all step names.
  - Crash recovery (run 6) runs on a settled local page: the crash screen clears only when another page arrives (`Event::Loaded`, or `Event::Url` with another address), never because one was asked for (`State::leave_failed_load`). Runs 10–11 test Space cookie jars.
  - **Crash report cap:** macOS keeps 25 `lointain-*.ips` files in `~/Library/Logs/DiagnosticReports` then stops writing new ones. Run 19 deletes only its own planted crash file; if it warns macOS wrote no file, move old files out (don't delete blindly).
- **No check visits a real site.** Any script sourcing `scripts/test-sites.sh` (`check-traces.sh`, `check-live.sh`, `check-live-focus.sh`, `break-live.sh`, and `session.sh --test-sites`) routes all HTTP/HTTPS requests to `scripts/test-sites.py`, which serves `crates/app/tests/pages/sites/<site>.html` (and 404 for unknown hosts). `expired.badssl.com` serves an untrusted cert so Chromium refuses it. Only debug builds honor `LOINTAIN_TEST_SITES`. Do not point checks at live third-party sites.
- **`scripts/check-page-tools.sh`:** verifies `lointain mcp` tool responses on `crates/app/tests/pages/tools` (~40 s, no network, no model) via `scripts/check-page-tools.py`. Run after changing page scripts in `crates/core/src/cli.rs` or `crates/core/src/mcp.rs`.
- **`scripts/check-cli-headless.sh`:** verifies one-shot `--headless` and persistent `--session` CLI page automation against real hidden Chromium on a local fixture server (~15 s, no focus, no network). Run after changing `crates/core/src/page_op.rs` or `HeadlessWorld` in `crates/app/src/cli.rs`.
- **`scripts/break-live.sh`:** live break hunt (~7 min for all scenarios, or name specific ones: `scripts/break-live.sh 34-leave-dialog-control`). Each `scripts/break-live/*.sh` runs hostile user-shaped steps (`click-ui`, `click-dialog`, `HOOK`, `KILL_AT`, `RELAUNCH`) against `crates/app/tests/pages/break/`. Fails on panic, crash, hang, focus taken, cut-short plan, step failure, or `check BAD`. Scenarios with `KNOWN="#N"` report `KNOWN` while the bug still reproduces. `scripts/break-live.sh planted/p1-stray-page planted/p2-crash` must both FAIL. Logs and shots go to `target/break-live/<name>/`.

## How background mode works

`LOINTAIN_BACKGROUND=1` (`engine::Options::background`) starts Lointain as a process that cannot become the active app, keeps its windows under the desktop picture (`mac::keep_windows_under_desktop`), ignores mouse events, makes `activate` a no-op, holds off App Nap, and wakes the UI from Chromium's heartbeat (because an occluded macOS window receives no display-link frame callbacks).

## After a Codex release, and before one of ours

Lointain gives Codex a task only while Codex confirms its lock, and stops at anything it does not know. These three run the Codex on this Mac against a stand-in model (no model called, no focus taken, ~20 s):

```sh
cargo test -p lointain --test whole_app -- --ignored the_real_codex --nocapture
```

`the_real_codex_is_locked` prints the tools a model would be sent (Lointain's ten, and none of Codex's own) and shows that the same check fails without the lock. `the_real_codex_runs_on_a_connected_plan` does the first on a connected ChatGPT account, with a stand-in OpenAI. `the_real_codex_says_soon_that_it_reaches_no_server` has nobody at the model's address.
