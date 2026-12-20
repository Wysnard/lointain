# Live break hunt — 2026-12-20

The real bundled app (real Chromium, real AppKit windows, real UI state) was driven through 59
hostile sequences in the background (`LOINTAIN_BACKGROUND=1`: it never became the active app).
Most of the input went through a person's paths: shortcuts through the page's key table, the
command bar (⌘T, typed text, Enter), real AppKit mouse clicks into the sidebar and footer, real
keys and clicks into pages, real clicks on Chromium's dialogs, the `lointain` CLI over its socket,
and config files edited while the app ran. Some steps are direct state calls with no person's path
in a background run, and say so: `open=` (a new tab at an address, what ⌘T + Enter does; used by 32
scenarios to set the stage), `go=` (navigate the active tab), `select=`, `space=`, `move=`,
`split-open=`, `accept`/`cancel` (answer Lointain's own confirm) and `stray`.

**Result: 5 bugs fixed (1 crash), 8 open findings, 4 harness limits.** A second-model review
(round 1) found a leak in fix 3 and gaps in the harness; all are fixed below.

Re-run everything: `scripts/bundle.sh && scripts/break-live.sh` (about 7 minutes, no focus taken).
One scenario: `scripts/break-live.sh 34-leave-dialog-control`. Logs, screenshots and verdicts:
`target/break-live/<scenario>/`.

## Fixed tonight (each reproduced live first and proven fixed live)

What guards each fix is said per row: a unit test in `cargo test` (run by the pre-commit hook), or a
live scenario with an asserted verdict (run by hand: nothing runs `break-live.sh` automatically). Every
guard below was seen to fail on the code without its fix.

| # | Severity | What broke | Reproduce | Fix |
|---|---|---|---|---|
| 1 | **Critical (crash)** | Answering **Cancel** ("stay on this page") on Chromium's **"Leave site?"** dialog crashed the whole browser. Any page with unsaved changes (a draft, a form, a doc) shows that dialog when you navigate away or reload. Crash report: `NSInvalidArgumentException: -[LointainApplication cancelTerminate:]: unrecognized selector` — Chromium sends `cancelTerminate:` to `NSApp` on Cancel, and Lointain's `NSApplication` subclass lacked it. | `34-leave-dialog-control` (crashed with SIGTRAP before; now Cancel keeps the page, Leave navigates) | `crates/engine/src/mac/mod.rs`: `LointainApplication` answers `cancelTerminate:` (no-op) and logs any uncaught Objective-C exception's name and reason before AppKit ends the process (there was no word of why before). Guards: unit test `the_app_class_answers_every_selector_chromium_sends_to_nsapp` (fails without the method) and live scenario 34. |
| 2 | High | **⌘W on a page with unsaved changes** removed the tab at once, then Chromium's "Leave site?" came up **for a tab that no longer existed**, floating over the window. Cancel left that page **running invisibly with no tab** (a ghost: its timers and network kept going until quit — measured 13 s of pings after the close), and while it stood, another tab's own "Leave site?" queued behind it. The same dialog came up when such a page **went to sleep** (scenario 48), for a page nobody could see. | `33-orphan-dialog`, `39-ghost-page` (the page pings a server; a ping after the close is a `GHOST`), `48-sleep-leave-site` | `crates/engine/src/handlers.rs`: a JS-dialog handler answers "Leave" at once for a page whose tab Lointain already closed or slept (the person chose to close it); every other dialog keeps Chromium's. Guards: live scenarios 33, 39 and 48 assert it (each FAILs with the handler switched off: no `answered Leave` line, `GHOST` pings, the dialog window on screen). The unit test `only_a_closed_tab_s_leave_site_is_answered_without_asking` only pins which pages qualify; it is new with the fix. |
| 3 | High | **Closing the tab that started a download killed the download**, while the sidebar kept showing it **"Going" forever** (frozen at 2 MB, no file kept). The next download of the same file then took its name. In Chrome a download outlives its tab. | `41-download-tab-closed` (asserts both files land whole) | `crates/engine/src/lib.rs` `close_tab`: a closed tab's page with running downloads stays hidden and muted until they end, then goes. It takes a key of its own (`LINGERING_BASE` range), so its events never reach a row and a tab whose page is remade under the same key (a move to another Space's jar) cannot overwrite it — the reviewer's first round caught that leak: download, move to Work, ⌘W left the first page pinging until quit (`50-rehome-download-close`, FAIL before, ok now). Also checked: private browsing ended mid-download (`45`), the Space's jar deleted mid-download (`46`), quit while a page is kept (`47`; `shutdown` closes those pages too, defensive: quit was clean before). Guards: live scenarios 41 and 50 only. |
| 4 | Medium (tests/agents) | A background live run **took focus from the person** as soon as the command bar opened: Rune's launcher panel takes the keys on show whatever the activation policy. Any agent check opening the bar stole the owner's keyboard. | `00-probe` (`took_focus=true` before) | `crates/app/src/lib.rs`: in a background run the bar's overlay window is never shown (its state still runs, as headless). Guard: every break-live run fails on `took_focus=true`. |
| 5 | Low (parity) | The CLI made Spaces with **any name length** (600 characters accepted); the bar caps names at 40. | `44-cli-long-space-name` | `crates/app/src/ipc.rs` uses the model's `Browser::normalize_space_name`, and the CLI prints the name made and "(trimmed to 40 characters)". Guard: `tests/whole_app/cli_ipc.rs` (fails before). |

After the fixes: `cargo test -p lointain-engine` (76 pass), and the pre-commit hook (replay tests, UI
flows, perf gate) passed on every commit. `scripts/check-traces.sh` and `scripts/check-live.sh` all
passed after fixes 1–2 (12 of 12 live checks, no focus taken). On the final code (b321fa3) every trace
and live check passed except the three that start on www.gnu.org (`open-page.jsonl`,
`open-page-live.jsonl`, live run 5): gnu.org did not answer from this machine at the time (curl timed
out after 10 s while Wikipedia answered), as both scripts noted. Run them again when it answers.

## Open findings (not fixed: each needs your call or more time)

| # | Severity | Finding | Evidence | Suggestion |
|---|---|---|---|---|
| 6 | Medium | **⌘W discards a page's unsaved work without asking.** Since fix 2 this is explicit; before it, the late dialog asked but either answer lost the page anyway. Lointain already knows when a page is busy (`busy=typing`: sleep and Space moves refuse or ask), but closing ignores it. Undo reopens the address, not the typed text. | `32-beforeunload-close`, `28-busy-sleep` (`[busy] … "typing"`) | Ask before closing a busy tab (the `MoveBusy` confirm pattern), or keep the page alive behind the Undo toast for its few seconds. |
| 7 | Medium-low | A page's **colour or date picker stays on screen after you switch Space** (it floats over the other Space's page) **and after its tab closes** (a blank white 234×252 box), until the next click anywhere in the window. | `38-picker-color-space` shots `other-space-win-*.png`, `closed-win-*.png` | Close Chromium's popup widgets when a tab is hidden or closed (as `ClosePopover` does for extension popups). |
| 8 | Medium-low | **⌘W with several tabs selected closes the active tab, which is not in the selection**, and leaves the selection. | `11-multi-select` shot `selected-ui.png` ("2 selected", Home active), then order `[3,4,5,6,7]` → `[4,5,6,7]` | Close the selection (as Arc does), or say in the action bar what ⌘W will do. |
| 9 | Low | **⌘, closes the Settings tab when it is already active**; ⌘Y on an active History tab keeps it. The two shortcuts behave differently. | `09-rune-tabs`; `settings/mod.rs:241` vs `history/mod.rs:326` | Pick one behaviour for both. |
| 10 | Low | A config error toast says only **"config.toml: duplicate key"** — not which key or line. | `21-sleep-churn` (first run), toast text in the log | Include the TOML span (line and key) in the toast. |
| 11 | Low | A **download interrupted by quitting** disappears: after relaunch the list is empty and no partial file is kept, so the person is not told it failed. | `26-download-interrupt` run 2 | Keep interrupted downloads in the list as "Interrupted" with Retry. |
| 12 | Low | **Ending private browsing while a private download runs** removes it from the Downloads list, yet the file still lands later with no notice. | `45-download-private-end` | Possibly intended for privacy; if so, a one-line toast when the file lands would help. |
| 13 | Low (unverified) | Typing `view-source:<url>` in the bar shows the source, but the tab's address is recorded without `view-source:`, so a restore would bring back the plain page. | `08-bar-hostile-input` (`active title="view-source:…" url=http://…`) | Not checked further. |

## What held up (no fault found)

Tab churn (8 opens, 12 closes, 14 reopens, 20 Ctrl-Tabs), closing tabs while their loads start,
30 Space flips in 1.5 s with pages loading in both (no page of the other Space left on screen),
split view (flip ×8, close either side, ⌘1–⌘9 past the end, a split side moved to another Space and
back, a split holding a History tab), private browsing (no private page comes back after it ends),
find while the page navigates and on Rune tabs, hostile bar input (`javascript:` is searched, never
run; `file://`, `chrome://`, `lointain://`, 4000 characters, RTL and emoji, an invalid port),
Settings/History tabs split, moved, closed and reopened, a renderer crash in a split and its
recovery, ⌘S ×15 and zoom ×60, back/forward past both ends and over 400 pushed entries, 10 new
Spaces, a **kill -9 mid-session** (all tabs, their order, the active tab and the split came back),
a popup storm (Chromium's blocker holds: one popup per click), `alert`/`confirm`/`prompt`
(OK and Cancel both work), hostile pages (12 s renderer hang, reload every 60 ms, title and icon
rewritten every 2 ms, a 4000-character RTL title, a self-closing page), the Ctrl-Tab switcher,
sleeping tabs (typed text is kept: a busy page never sleeps), config and keys files garbled, deleted
and rewritten live (errors shown as toasts, valid key changes apply at once), 80 tabs, the CLI under
40 parallel opens and bad ids, an extension's popup when its tab closes or the Space changes (it closes), and an **agent run's token** (refused everywhere outside its folder:
eval, goto, screenshot, close, focus, forged token, after `done`, with exit codes 1/2).

## How it was driven, and its limits

- `scripts/break-live.sh` runs each `scripts/break-live/*.sh` scenario (3 at a time) and fails a
  run on a panic, a crash (exit status), a hang (sampled), focus taken, a plan cut short (its
  `quit` never logged, or fewer step lines than planned steps), an EXPECT/REJECT line, or a
  `check?` that finds a broken invariant: `Browser::check()`, two overlay modals at once, or a page
  window on screen that is not the active tab or its split partner (re-checked 0.5 s later, so a
  frame mid-switch is not a fault). Planted failures prove it calls both:
  `scripts/break-live.sh planted/p1-stray-page planted/p2-crash` (both FAIL, as they must).
- New `LOINTAIN_POKE` steps (`crates/app/src/poke.rs`): `click-ui`, `rclick-ui`, `cmd-click-ui`,
  `shift-click-ui`, `dclick-ui`, `drag-ui` (AppKit mouse events into the browser window, one per
  frame), `click-dialog` (a button of Chromium's dialog), `check?`, `shot` (window-server captures of
  the browser window, each page and every other visible window, no focus), `crash-plant`. Also:
  `type-page` now types every letter (it kept only the last), scenarios get `CONFIG`, `HOOK`
  (shell beside the app), `KILL_AT` and `RELAUNCH`, and a scratch download folder.
- Limits: in a background run the bar and its menus have no window (checked by state, not by
  shots); synthetic drags never start Rune's drag and synthetic right-clicks never reach its
  secondary-press handler (drag and context menus stay covered by the headless UI flows); HTML and
  native fullscreen do not engage behind other windows. Everything else above ran for real.
- The crash was reproduced with synthetic AppKit clicks on the dialog's button; the same clicks on
  `confirm()`'s Cancel and OK behave correctly, and the crash report names the missing selector, so
  the cause does not depend on how the click was made.
