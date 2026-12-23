# Live break hunt — 2026-12-20

**5 browser bugs fixed (1 crash; finding 6 on 2026-12-23), 1 test-harness bug fixed, 7 open findings, 4 harness limits.**

## Read this first

| # | Severity | Finding | Status |
|---|---|---|---|
| 1 | Critical | Cancel on "Leave site?" ended the whole browser | Fixed; unit test + live scenario |
| 2 | High | A closed tab's "Leave site?" floated over the window; Cancel left a ghost page | Fixed; live scenarios only |
| 3 | High | Closing a tab killed its download, which said "Going" forever | Fixed; live scenarios only |
| 6 | High | ⌘W throws away typed text and pages guarding unsaved work, without asking | Fixed 2026-12-23: the page waits behind Undo |
| 7 | Medium-low | A colour/date picker floats over another Space until the next click | Open |
| 8 | Medium-low | ⌘W with tabs selected closes the unselected active tab | Open: your decision |
| 4, 5 | Low | CLI Space-name cap; background test runs stealing focus | Fixed |
| 9–13 | Low | ⌘, vs ⌘Y, config toast, interrupted and private downloads, `view-source:` | Open (9 and 12 your decision) |

![Chromium's "Leave site?" dialog over a live Lointain window](live-break-hunt-2026-12-20/leave-site-dialog.png)

*Fix 1, as the live run captured it (scenario 34): before the fix, pressing Cancel here ended the whole browser.*

- **The branch** (`test/live-ui-break-hunt`, 18 commits, not pushed) carries all five fixes and the
  harness; it merges as a whole.
- **Its trade-off:** fix 2 answers a closed tab's "Leave site?" with Leave, so ⌘W on such a page is
  now silent — that was finding 6, since fixed: the page waits behind Undo. Before, the dialog came
  too late to save anything either way.
  Pages with unsaved work are no longer slept (fix 2, part 1).
- **Your decisions:** 6 (decided: its page waits behind Undo), 8 (what ⌘W does with a selection), 9 (should ⌘, and ⌘Y toggle), 12 (tell about a private download landing).
- **"Live scenarios only"** means `scripts/break-live.sh` runs by hand; nothing runs it on commit.

## How to run it

The real bundled app (real Chromium, real AppKit windows) ran 61 hostile scenarios in the background
(`LOINTAIN_BACKGROUND=1`: it never became the active app, never took your focus).

Run them all: `scripts/bundle.sh && scripts/break-live.sh` (about 8 minutes).
The last line reads `N ok, K KNOWN, F FAIL`. KNOWN means an open finding below still reproduces.
The exit status is 1 only on a FAIL. Logs and window shots: `target/break-live/<scenario>/`.

## Fixed

### 1. Critical — Cancel on "Leave site?" crashed the whole browser

- **When:** any page with unsaved changes (a draft, a form, a doc) asks "Leave site?" as you navigate
  away or reload. Choosing **Cancel** ended Lointain at once.
- **Cause:** Chromium sends `cancelTerminate:` to `NSApp` on Cancel; `LointainApplication` lacked it.
  The crash report read `-[LointainApplication cancelTerminate:]: unrecognized selector`.
- **Fix:** `crates/engine/src/mac/mod.rs` answers `cancelTerminate:`, and now logs any uncaught
  Objective-C exception's name and reason before AppKit ends the process.
- **Reproduce:** `scripts/break-live.sh 34-leave-dialog-control` → `ok`; its log shows
  `active title="leave? armed"` after Cancel and `title="Lointain test next"` after Leave.
  Before the fix: `CRASH: exit status 133`.
- **Guards:** unit test `the_app_class_answers_every_selector_chromium_sends_to_nsapp` (fails
  without the method), and scenario 34.

### 2. High — a closed or sleeping tab's "Leave site?" floated over the window, and Cancel left a ghost page
- **When:** ⌘W on a page with unsaved changes removed the tab, then Chromium asked "Leave site?" for
  a tab that no longer existed. **Cancel** kept that page running with no tab until quit (its timers
  and network: 13 s of pings measured). Another tab's own dialog queued behind it. A guarded page
  going to sleep showed the same dialog for a page nobody could see.
- **Fix, part 1:** `crates/engine/src/site_cdp.rs`: a page with a `beforeunload` guard that the
  person has used counts as busy (`guarded`), as typed text does. It never goes to sleep, and a Space
  move asks first ("It's asking to keep unsaved changes"). (The third review round caught that the
  first version of this fix let such a page sleep and answered its dialog "Leave".)
- **Fix, part 2:** `crates/engine/src/handlers.rs`: a page whose tab Lointain already closed is
  answered "Leave" at once. Every other dialog stays Chromium's.
- **Reproduce:** `scripts/break-live.sh 33-orphan-dialog 39-ghost-page 48-sleep-leave-site` → all
  `ok`. 33 and 39 log `its "Leave site?" answered Leave`, and 39 has no `GHOST` ping (with the
  handler switched off both FAIL). 48 logs `"value":"guarded"` and the page is never put to sleep.
- **Guards:** those three scenarios (run by hand). The unit tests
  `only_a_closed_tab_s_leave_site_is_answered_without_asking` and `page_busy_reason`'s only pin
  which pages qualify.
- **Side effect:** finding 6, fixed since.

### 3. High — closing the tab that started a download killed the download, which still said "Going"
- **When:** a download, then ⌘W on its tab. It froze at 2 MB, kept no file, and the sidebar showed
  "Going" forever. In Chrome a download outlives its tab.
- **Fix:** `crates/engine/src/lib.rs` `close_tab`: the page stays hidden and muted under a key of its
  own until its downloads end, then goes. The first review round caught a leak here (a tab moved to
  another Space's jar, then closed, left its first page running); its own key fixed it.
- **Reproduce:** `scripts/break-live.sh 41-download-tab-closed 50-rehome-download-close` → `ok`;
  41's log ends with both files `6000000/6000000 Done`; 50 has no `GHOST`.
  Also clean: private browsing ended mid-download (45), the Space deleted mid-download (46), quit
  with a page kept (47).
- **Guards:** scenarios 41 and 50 (run by hand).

### 4. Low — the CLI made Spaces with names of any length
- `lointain spaces new` took 600 characters; the bar caps names at 40.
- **Fix:** `crates/app/src/ipc.rs` uses the model's `Browser::normalize_space_name`; the CLI prints
  `created space <name> (trimmed to 40 characters)`.
- **Reproduce:** `scripts/break-live.sh 44-cli-long-space-name` → its `hook-1.log` shows that line.
- **Guard:** `tests/whole_app/cli_ipc.rs` (fails without the fix).

### 5. Harness bug (agents only, no browser user meets it): background runs stole focus
- Opening the command bar in a `LOINTAIN_BACKGROUND=1` run made Lointain the active app: Rune's
  launcher panel takes the keys whatever the activation policy. Any agent check doing so stole your
  keyboard.
- **Fix:** `crates/app/src/lib.rs`: in a background run the bar's window is never shown (its state
  still runs). Every break-live run fails on `took_focus=true`.

### Checks on the final code
- `cargo test -p lointain-engine`: 76 pass. The pre-commit hook passed on every commit.
- Full run on the final code: `52 ok, 9 KNOWN (open findings still reproduce), 0 FAIL of 61`, exit 0.
  Both planted failures FAIL as they must (`scripts/break-live.sh planted/p1-stray-page planted/p2-crash`).
- `scripts/check-traces.sh` on the final code: every trace passes (gnu.org answered then).
- `scripts/check-live.sh` on the final code: every check passes except those that visit www.gnu.org
  (runs 1, 5 and, in the second try, 8). Their logs show `handshake failed … net_error -101` on
  gnu.org, and curl from this machine got no answer from it in 10 s at the same time. The same 12
  checks all passed earlier tonight after fixes 1 and 2. Run them again when gnu.org answers.

## Open findings (each has a KNOWN scenario except finding 9; it reads KNOWN until fixed)

### 6. High — ⌘W throws away typed text without asking — fixed 2026-12-23
- **It was:** ⌘W closed a page with typed text, or one guarding unsaved changes (`beforeunload`), and
  Undo reopened the address, not the text.
- **Now:** closing is still immediate, with no dialog. A page that holds typed text, a guard on a page
  you used, or a download waits hidden and muted for as long as the toast offers Undo (about 7 s).
  Undo and ⇧⌘T give back that same page, text and all. When the toast goes, or a newer Undo or
  notice takes its place, the page closes. The same for a folder, several selected tabs, a pinned or
  kept tab, and a Space put away; a private Space's pages go the moment it ends.
- **Fix:** `crates/app/src/held.rs`, `Command::HoldTab` (`crates/engine/src/lib.rs` `hold_tab`).
- **Reproduce:** `scripts/break-live.sh 51-close-busy-tab 32-beforeunload-close` → both `ok`: 51 types
  "draft", closes, undoes, types "more" and reads `PAGE:draftmore`, then closes again and sees the
  page go with the toast (`kept=[4]`, then `kept=[]`); 32's page is still armed after ⇧⌘T.
- **Guards:** `tests/engine_replay/held_pages.rs` and the trace `hold.jsonl`, on every commit.
- **Still lost:** the page of a tab in a call (it hangs up at once), text in a frame from another site
  or in a closed shadow root (Lointain's busy question does not see it), and a Space deleted for good.

### 7. Medium-low — a colour or date picker stays on screen in another Space and after its tab closes

![The colour picker open on a Personal page](live-break-hunt-2026-12-20/picker-in-personal.png)
![The same picker still on screen after switching to Work](live-break-hunt-2026-12-20/picker-over-work.png)

*Scenario 38: top, the picker opened by the Personal tab "picker color"; bottom, after ⌥⌘→ the Space is Work (its pink wash, its one tab) and the picker is still there, now over Work's page. Each picture is the browser window's capture with the picker's own window drawn at the position the app logged (its shadow is not captured).*

- It floats over the other Space's page, and after ⌘W remains as a blank white 234×252 box, until
  the next click anywhere in the window.
- **Reproduce:** `scripts/break-live.sh 38-picker-color-space 38-picker-date-space` → `KNOWN`; the
  log shows `extra windows [(…, [388.0, 615.0, 234.0, 252.0])]` after the Space switch and after the
  close. Shot `other-space-win-*.png` is the picker itself (a window of its own).
- **Suggestion:** close Chromium's popup widgets when a tab is hidden or closed.

### 8. Medium-low — ⌘W with tabs selected closes the active tab, which is not selected

![Two tabs selected, Home active](live-break-hunt-2026-12-20/multi-select.png)

*Scenario 11, just before ⌘W: "2 selected" (form, Sign in), Home active and not selected. The log after ⌘W shows the order `[3, 4, 5, 6, 7]` become `[4, 5, 6, 7]`: Home (3) closed, the two selected tabs still there.*

- **Reproduce:** `scripts/break-live.sh 11-multi-select` → `KNOWN … MISSING: order=[3, 4, 7]`.
  Shot `selected-ui.png` shows "2 selected" (form, Sign in) with Home active; after ⌘W the order is
  `[4, 5, 6, 7]`: Home went, the selection stayed.
- **Suggestion:** close the selection (as Arc does), or show what ⌘W will do.

### 9. Low — ⌘, closes an active Settings tab; ⌘Y keeps an active History tab
- `settings/mod.rs:241` toggles; `history/mod.rs:326` does not. Seen in `09-rune-tabs`.
  Not a KNOWN scenario: which behaviour is right is your call.

### 10. Low — the config error toast says only "duplicate key"
- **Reproduce:** `scripts/break-live.sh 52-config-dup-key` → `KNOWN`; the log's toast is
  `("config.toml: duplicate key", Some(OpenConfig))`, with no key or line.
- **Suggestion:** include the TOML span (line, key).

### 11. Low — a download cut off by quitting disappears
- After relaunch the list is empty and no partial file is kept; nothing says it failed.
- **Reproduce:** `scripts/break-live.sh 26-download-interrupt` → `KNOWN … MISSING after relaunch:
  [poke] download "Quarterly report (1).zip"`.

### 12. Low — ending private browsing hides a running private download, whose file still lands
- **Reproduce:** `scripts/break-live.sh 45-download-private-end` → `KNOWN … MISSING: Downloaded
  Quarterly report.zip` (no toast), yet `downloads/Quarterly report.zip` is 6 MB. Maybe intended for
  privacy.

### 13. Low — `view-source:` loses its prefix in the tab's address
- **Reproduce:** `scripts/break-live.sh 08-bar-hostile-input` → `KNOWN`; its log has
  `active title="view-source:…/home.html" url=http://…/home.html`. Whether a restore then loads the
  plain page was not checked.

## What held up
- Tab churn, closing while loading, 30 Space flips in 1.5 s (no stray page), 80 tabs.
- Split view: flips, closing either side, ⌘1–⌘9, moving a side across Spaces, History in a split.
- Private browsing: no private page comes back after it ends.
- The bar: `javascript:` is searched, never run; internal pages, 4000 characters, RTL text.
- A renderer crash in a split and its recovery; `alert`, `confirm`, `prompt`; a popup storm (the
  blocker holds: one popup per click, asserted: 16).
- A kill -9 mid-session: the five tabs, the pinned one and the split came back (asserted: 24).
- Hostile pages: a 12 s hang, a reload every 60 ms, a title storm, a self-closing page.
- Sleeping tabs keep typed text: a page with typed text never sleeps (asserted: 28). Config and keys
  files garbled live: shown as toasts.
- An extension's popup closes with its tab and on a Space switch.
- The CLI under 40 parallel opens and bad ids. An agent's token works in its folder and is refused
  everywhere outside it (asserted: 43).
- The other held-up items were read from their logs once; those scenarios assert only no crash, no
  hang, no focus taken and no broken invariant.

## How it was driven, and its limits
- Input: shortcuts through the page's key table, the bar (⌘T, typed text, Enter), real AppKit
  clicks into the sidebar and footer, real keys and clicks into pages, clicks on Chromium's dialogs,
  the CLI, config files edited live.
- Some steps are direct state calls: `open=` (a tab at an address, what ⌘T + Enter does; used to set
  the stage), `go=`, `select=`, `space=`, `move=`, `split-open=`, `accept`/`cancel`, `stray`, and in
  the bar `type=` (sets its text) and `enter` (chooses the selected row; it works even with the bar
  closed). ⌘T itself is a real shortcut.
- A run FAILs on a panic, a crash, a hang, focus taken, a planned step that never logged (or one
  poke does not know), a broken invariant from
  `check?` (model invariants, two overlays at once, a page on screen that is not the active tab or
  its partner), or an EXPECT/REJECT line.
- Limits: a background run shows no bar window (checked by state); synthetic drags and right-clicks
  never reach Rune; HTML and native fullscreen do not engage behind other windows.
- The crash was reproduced with synthetic clicks on the dialog's button. The same clicks work on
  `confirm()`, and the crash report names the missing selector, so the cause does not depend on them.
