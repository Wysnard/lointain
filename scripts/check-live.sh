#!/usr/bin/env bash
# The live checks that need real Chromium and AppKit but not focus: the whole bundled app runs
# (muted, scratch profile) in the background (LOINTAIN_BACKGROUND=1: no Dock icon, never the
# active app, its windows kept under the desktop picture, on no display to see, and deaf to the
# mouse), driven by LOINTAIN_POKE steps, and each step is checked from its log. Agents may run it. Every run must
# end saying it never became the active app and never showed a window
# (`background: took_focus=false showed_window=false`).
#   1. an extension's content script runs, and its popup opens over the page, knows its tab,
#      follows the page, closes when picked again and on a click in the page
#   2. the page window lands exactly on the card, sidebar shown and collapsed; with no
#      extension, no content script (control)
#   3. a download shows in the sidebar and lands whole, with no Chromium bubble
#   4. a sign-in popup is its own window and can report back to the page
#   5. a tab you leave goes to the background, its prompts wait for it, and a sleep+wake in
#      one step keeps the tab and its new page alive (and a real window.close() still closes it)
#   6. the lock follows Chromium on a certificate error, the address follows the page, a crash is marked
#      and stays marked until another page takes the dead one's place
#   7. tabs and the window's place come back after quit and relaunch; with "Restore previous
#      session" off, only the loose tabs do not
#   8. split view: two pages on their cards, side by side and stacked, restored after a relaunch
#   9. the drag overlay attaches over the page edge and detaches when the drag ends
#  10. a Space's cookie jar keeps a cookie set just before quit, and after a relaunch a page in
#      the original profile made after a jar's page reads only its own cookies, also when the
#      jar was the profile used last
#  11. a config-folder extension's popup over a Work page runs in Work's jar, and the tab it
#      opens lands in Work's jar (then the same over a Personal page)
#  13. history cleared in Lointain leaves Chromium's own files too, in every Space's profile,
#      open or not, also after a quit with Undo still on offer; cookies stay
#  14. a visit is in history.db with its Space's jar after a quit right behind it and after a
#      kill, and the next start has it in the list
#  15. clearing the last hour takes that hour's visits only, from history.db and from Chromium's
#      own files: a page visited two days ago too keeps that visit in both
#  16. visits past [history] keep_days go at the next start: from Chromium's own files too when it
#      is below 90, and a page visited since keeps its newer visit in both
#  17. a task handed to an agent as ⌥↵ does (a stand-in for Claude Code, no model): its pages
#      save nothing by a link, a script, a popup or a new tab, the person's own tab still saves,
#      a left page saves once looked at, and Stop leaves no process
#  18. the same task's pill: over the page without the keys, moved where it is put, opened, and open for a
#      question; the presses that look go through, the ones that book, pay or delete wait for a
#      yes; what is added while it works reaches it
#  19. after a crash the next start offers a report over the page, and what is sent is the crash's own
#      stack and no address; after a force quit and after a quit it offers nothing
#  20. one SIGTERM, SIGINT or SIGHUP ends the whole app, Chromium's processes too, through Lointain's own quit
#  21. what floats over the page (a notice, a tab's preview, a link's address, the Back list, the
#      sidebar's peek, Link Preview) comes up over it, takes the mouse or lets it through, and goes,
#      and with several up they stand in the right order, read from WindowServer
#  22. an extension's popup with no page on screen: over Settings it opens as a popup and is told its
#      tab is a blank one, never a page loaded out of sight; over a Space with no tab, whose
#      profile was not open yet, it runs in that Space's jar
#  23. an extension's popup is shown once, at its own size, never empty while its page loads
# What needs focus (real keys into the page, the bar holding while the app starts) is in
# scripts/check-live-focus.sh. What a replay or a trace already proves is not repeated here
# (crates/app/tests/engine_replay/, scripts/check-traces.sh): pages, titles, navigation, find,
# the bar's rows, themes.
# Each numbered run is independent (its own profile, log and ports), so the runs go side by side,
# LOINTAIN_CHECK_JOBS at a time (default 4, longest first; 1 runs them one after another). Their
# reports print in run order. Launch K of run N logs to target/check-live/run-N-K.log, and every
# FAIL line names its log. A check that was killed is taken over by the next one, which first
# stops the killed check's runs and apps (their pids are in the lock folder and in check-live/apps).
# Usage: scripts/bundle.sh && scripts/check-live.sh [--list | RUN_OR_TAG ...]
#   Examples: scripts/check-live.sh --list
#             scripts/check-live.sh ext split
#             scripts/check-live.sh 2 6 8
set -uo pipefail
cd "$(dirname "$0")/.."
bin=dist/Lointain.app/Contents/MacOS/lointain
out="$PWD/target/check-live"
ext="$PWD/defaults/extensions/lointain-hello"

# Run metadata for --list and tag filtering (number|slug|summary).
RUN_META=(
  "1|ext-popup|extension content script and popup over page"
  "2|page-rect|page window lands on card; no extension control"
  "3|downloads|download in sidebar, no Chromium bubble"
  "4|signin-popup|sign-in popup window reports back to opener"
  "5|background-sleep|background tab throttle, prompts, sleep+wake"
  "6|lock-crash-recovery|HTTPS lock, cert error, crash recovery and reload"
  "7|session-restore|tabs and window frame restore across relaunch"
  "8|split-view|split view side-by-side, stacked, restored"
  "9|drag-overlay|native drag overlay attach and detach"
  "10|space-jars|Space cookie jar isolation across relaunch"
  "11|ext-jars|extension popup and opened tab stay in Space jar"
  "12|space-swipe|sidebar swipe switches Spaces, late momentum swallowed"
  "13|clear-history|clearing history clears Chromium copy in all profiles"
  "14|history-persist|visit survives quit and SIGKILL with Space jar"
  "15|clear-hour|clearing last hour preserves older visits"
  "16|history-expiry|keep_days deletes old visits from DB and Chromium"
  "17|agent-task|agent task downloads blocked, Stop kills tree"
  "18|agent-pill|agent pill placement, confirmations, added words"
  "19|crash-report|crash offered as report on next start, not force quit"
  "20|signals|SIGTERM/SIGINT/SIGHUP quits whole app cleanly"
  "21|overlays|floating overlays over page (deaf vs interactive)"
  "22|ext-no-page|extension popup with no page on screen"
  "23|ext-late-popup|extension popup shown once at final size"
  "24|dark-first-paint|dark-mode slow page resets ground on main-frame firstPaint before load end"
  "25|download-profiles|downloads across Personal, Work, and Private keep distinct IDs with zero private leak"
)

if [ "${1:-}" = "-h" ] || [ "${1:-}" = "--help" ]; then
  awk 'NR>1 && /^#/{sub(/^# ?/,""); print; next} NR>1{exit}' "$0"
  exit 0
fi

if [ "${1:-}" = "--list" ] || [ "${1:-}" = "-l" ]; then
  printf "%-4s %-20s %s\n" "RUN" "TAG" "CHECK"
  for entry in "${RUN_META[@]}"; do
    IFS='|' read -r num slug desc <<<"$entry"
    printf "%-4s %-20s %s\n" "$num" "$slug" "$desc"
  done
  exit 0
fi

# Resolve optional CLI arguments (run numbers or tag segments) into a run list.
cli_only=""
if [ $# -gt 0 ]; then
  matched_nums=()
  for tok in "$@"; do
    found_any=0
    for entry in "${RUN_META[@]}"; do
      IFS='|' read -r num slug _desc <<<"$entry"
      if [ "$tok" = "$num" ] || [ "$slug" = "$tok" ] || [[ "-$slug-" == *"-$tok"* ]]; then
        matched_nums+=("$num")
        found_any=1
      fi
    done
    if [ "$found_any" = 0 ]; then
      echo "check-live.sh: no run matched '$tok' (use --list to see runs)" >&2
      exit 2
    fi
  done
  cli_only=$(printf '%s\n' "${matched_nums[@]}" | awk '!seen[$0]++' | tr '\n' ' ')
fi
[ -x "$bin" ] || { echo "build first: scripts/bundle.sh"; exit 2; }
if [ "${LOINTAIN_ALLOW_STALE_BUNDLE:-0}" != "1" ]; then
  if [ -n "$(find crates -name '*.rs' -not -path '*/tests/*' -newer "$bin" -print -quit)" ]; then
    echo "error: crates/ has changes newer than dist/Lointain.app; run scripts/bundle.sh first (or set LOINTAIN_ALLOW_STALE_BUNDLE=1)" >&2
    exit 2
  fi
  if [ -f dist/build-sha ] && [ "$(cat dist/build-sha 2>/dev/null)" != "$(git rev-parse --short HEAD 2>/dev/null)" ]; then
    echo "error: dist/build-sha ($(cat dist/build-sha 2>/dev/null)) does not match HEAD ($(git rev-parse --short HEAD 2>/dev/null)); run scripts/bundle.sh first (or set LOINTAIN_ALLOW_STALE_BUNDLE=1)" >&2
    exit 2
  fi
fi
if python3 -I scripts/screen-locked.py; then
  echo "not checked: the screen is locked, so pages draw no frames. Unlock and run again." >&2
  exit 2
fi
mkdir -p target
lock=target/check-live.lock
# The lock holds the pid of the check that took it: one whose pid is gone (killed, crashed) is taken over.
if ! mkdir "$lock" 2>/dev/null; then
  [ -f "$lock/pid" ] || sleep 1  # a check that just took it writes its pid next
  if kill -0 "$(cat "$lock/pid" 2>/dev/null)" 2>/dev/null; then
    echo "another check-live is running in this worktree ($lock); wait for it" >&2; exit 2
  fi
  # Its runs and their apps may still be alive: stop them before this check reuses their folders.
  # Only processes that are still this script or the bundled app (a pid may have been reused).
  for p in $(cat "$lock/pids" "$out/apps" 2>/dev/null); do
    case "$(ps -p "$p" -o command= 2>/dev/null)" in
      *check-live.sh*|*Lointain.app/Contents/MacOS/lointain*) pkill -9 -P "$p" 2>/dev/null; kill -9 "$p" 2>/dev/null ;;
    esac
  done
  sleep 1  # let the killed apps' files close before this check clears their folders
  echo "taking over $lock from a check that is no longer running (its runs and apps stopped)" >&2
fi
echo $$ >"$lock/pid"; : >"$lock/pids"
trap 'rm -rf "$lock"' EXIT

ok() { echo "  ok    $1"; }
bad() {
  echo "  FAIL  $1 (log: ${log#$PWD/})"
  if [ -n "$log" ] && [ -f "$log" ]; then
    local ctx
    ctx=$(grep -E 'panicked at|TIMEOUT' "$log" 2>/dev/null | head -3)
    if [ -n "$ctx" ]; then printf '%s\n' "$ctx" | sed 's/^/          /'; fi
    ctx=$(grep -F '[poke] ' "$log" 2>/dev/null | tail -5)
    if [ -n "$ctx" ]; then printf '%s\n' "$ctx" | sed 's/^/          /'; fi
  fi
  fails=$((fails + 1))
}
expect() { if grep -qF -- "$2" "$log"; then ok "$1"; else bad "$1 (no \"$2\" in log)"; fi; }
# Set by each run (in its own subshell): its profile, its log (a launch's own, kept as
# run-N-K.log when it ends), how many launches it made.
home=""; log=""; id=""; runs=0; fails=0
# launch SECS POKE [URL]: runs the app in the background until the plan quits it at SECS (or earlier
# when the plan uses `then:quit` / `+0.2:quit`). Environment set before the call reaches the app.
launch() {
  local secs=$1 pid rc=0
  LOINTAIN_HOME="$home" LOINTAIN_MUTE=1 LOINTAIN_MOCK_KEYCHAIN=1 LOINTAIN_BACKGROUND=1 \
    LOINTAIN_POKE="$2,$secs:quit" LOINTAIN_OPEN="${3:-}" "$bin" >"$log" 2>&1 &
  pid=$!; echo "$pid" >>"$out/apps"
  for _ in $(seq 1 $(((secs + 20) * 10))); do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
  if kill -0 "$pid" 2>/dev/null; then
    # Where it was stuck, for the report: the main thread's stack.
    sample "$pid" 2 -file "$out/stuck-$id-$((runs + 1)).txt" >/dev/null 2>&1
    kill "$pid" 2>/dev/null; sleep 1; kill -9 "$pid" 2>/dev/null
    wait "$pid" 2>/dev/null || true
    bad "the app did not quit by itself"
  else
    wait "$pid" 2>/dev/null || rc=$?
    if [ "$rc" -ne 0 ]; then
      bad "the app exited with status $rc"
    fi
  fi
  runs=$((runs + 1)); cp "$log" "$out/run-$id-$runs.log" 2>/dev/null; log="$out/run-$id-$runs.log"
  if grep -qF "panicked at" "$log"; then
    bad "panic logged: $(grep -m1 -F 'panicked at' "$log")"
  fi
  if grep -qF 'background: took_focus=false showed_window=false' "$log"; then :
  elif grep -qF 'showed_window=true' "$log"; then bad "a window showed on screen (it must stay under the desktop picture)"
  elif grep -qF 'background: took_focus=true' "$log"; then bad "the app became the active app (it must stay in the background)"
  else bad "the run ended without its background line (crashed or killed?)"; fi
  local poke_err
  poke_err=$(grep -E '^\[poke\] .*(TIMEOUT|FAILED|deadline [0-9.]+s exceeded)|^\[poke\] (unknown (wait|step)|malformed step) ' "$log" | head -1)
  if [ -n "$poke_err" ]; then bad "poke step failed: $poke_err"; fi
}

wiki="https://en.wikipedia.org/wiki/Arc_(web_browser)"

run_1() {
  echo "run 1: an extension's content script, and its popup over the page"
  rm -rf "$home"
  LOINTAIN_EXTENSIONS="$ext" LOINTAIN_DEBUG=1 launch 17 "1:keep-bar,5:popup,8:popup-place,8.3:title-from=document.documentElement.dataset.lointainPopupSaw,8.5:dump,9:sidebar,10.5:popup-place,11:popup,11.5:popup-place,12.5:popup,14:click-page,15:popup-place,15.5:probe,16:dump" "https://www.gnu.org/"
  expect "its popup opens over the page, not as a tab" 'lointain: popup of Lointain Hello over tab'
  expect "the popup asks for its tab and gets the page" 'popover] title SAW:www.gnu.org shim=true'
  expect "the page hears from its popup" 'active title="PAGE:www.gnu.org"'
  if grep -q 'tabs=2' "$log"; then bad "the popup became a tab"; else ok "no extra tab for the popup"; fi
  # Pinned to the page card's top-right corner, 10 pt in, and it follows the page when the sidebar hides.
  place=$(grep -o 'popup-place Some(([0-9]*, \[[0-9.]*, [0-9.]*, [0-9.]*, [0-9.]*\])) page Some(\[[0-9., ]*\])' "$log")
  if printf '%s\n' "$place" | python3 -c '
  import re, sys
  n = 0
  for line in sys.stdin:
      v = [float(x) for x in re.findall(r"-?[0-9]+\.[0-9]+", line)]
      if len(v) == 8:
          px, py, pw, _, x, y, w, _ = v
          n += px + pw == x + w - 10 and py == y + 10
  sys.exit(0 if n >= 2 else 1)'; then ok "the popup sits at the page's top-right corner and follows it"; else bad "popup place: $place"; fi
  expect "picking the extension again closes it" 'popup-place None'
  expect "a click on the page closes it" '[popover] click in window'
  n=$(grep -c 'popup-place None' "$log"); if [ "$n" -ge 2 ]; then ok "closed after the click"; else bad "still open after a click on the page"; fi
  expect "extension content script ran" 'EXTENSION-MARKER:present'
}

run_2() {
  echo "run 2: the page window lands exactly on the card; no extension, no content script"
  rm -rf "$home"
  LOINTAIN_EXTENSIONS="" launch 15 "wait-loaded,wait-rect,then:place=253;9;1058;842,+0.3:page-rect,+0.2:place=9;39;1302;812,+0.3:page-rect,+0.2:probe,+0.5:dump,+0.2:quit" "$wiki"
  expect "page on the card, sidebar shown" 'page-rect Some([253.0, 9.0, 1058.0, 842.0])'
  expect "page on the card, sidebar collapsed" 'page-rect Some([9.0, 39.0, 1302.0, 812.0])'
  expect "no extension, no marker" 'EXTENSION-MARKER:absent'
  if grep -qF 'EXTENSION-MARKER:present' "$log"; then bad "marker present without extension"; fi
}

run_3() {
  echo "run 3: a download shows in the sidebar, lands in the folder, and Chromium's bubble stays shut"
  rm -rf "$home"
  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
  python3 -I "$PWD/scripts/download-server.py" "$port" >/dev/null 2>&1 &
  srv=$!; disown $srv
  dl="$PWD/target/check-downloads"; rm -rf "$dl"; mkdir -p "$dl"
  LOINTAIN_DOWNLOADS="$dl" LOINTAIN_EXTENSIONS="" LOINTAIN_DEBUG=1 launch 18 "wait-loaded,then:go=http://127.0.0.1:$port/file.zip,+0.8:downloads,wait-download-done,then:downloads,+0.2:windows=dl,+0.2:quit" "http://127.0.0.1:$port/"
  kill $srv 2>/dev/null
  expect "the download starts in the sidebar" 'download "Quarterly report.zip"'
  if grep -Eq '^\[download\] start id=[0-9]+ (cef_id=[0-9]+ )?tab=[1-9][0-9]* ' "$log"; then ok "engine tags the download with its live tab"; else bad "missing live tab id on [download] start"; fi
  if grep -q 'download "Quarterly report.zip".* Going' "$log"; then ok "progress shows while it runs"; else bad "no running state seen"; fi
  expect "it finishes" '6000000/6000000 Done'
  if [ "$(stat -f %z "$dl/Quarterly report.zip" 2>/dev/null)" = 6000000 ]; then ok "the file is in the folder, whole"; else bad "file: $(ls -la "$dl")"; fi
  if grep '^\[win dl\]' "$log" | grep 'Download' | grep 'vis=true' | grep -qv 'alpha=0.00'; then bad "Chromium's download bubble is showing"; else ok "no Chromium download bubble"; fi
}

run_4() {
  echo "run 4: a sign-in popup is its own window and can report back to the page"
  rm -rf "$home"
  popjs="(function(){var w=window.open('about:blank','signin','width=480,height=560');if(!w)return 'BLOCKED';w.document.write('<title>Sign in</title><script>setTimeout(function(){opener.document.title=\\\"OPENER-GOT-IT\\\"},1500);setTimeout(function(){window.close()},3500)<\\/script>');w.document.close();return 'opened'})()"
  pop64=$(printf '%s' "$popjs" | base64 | tr -d '\n')
  LOINTAIN_EXTENSIONS="" LOINTAIN_TEST_POPUPS=1 LOINTAIN_DEBUG=1 launch 13 "6:title-from=eval(atob('$pop64')),7.5:windows,9:dump,12:windows" "$wiki"
  expect "the popup opens as a window of the size asked" " 480x560) parent=None"
  expect "the page hears back from its popup" 'active title="OPENER-GOT-IT"'
  if grep -q 'tabs=2' "$log"; then bad "the popup became a tab"; else ok "no extra tab for the popup"; fi
  # After the last window listing, a closed popup is either gone from the list or not visible.
  after=$(awk '/\[poke\] windows/{buf=""} {buf=buf"\n"$0} END{print buf}' "$log" | grep '480x560' | grep 'vis=true')
  if [ -z "$after" ]; then ok "the popup closed itself"; else bad "popup still shown: $after"; fi
}

run_5() {
  echo "run 5: a tab you leave goes to the background, its prompts wait for it, and sleep+wake keeps the tab"
  b64() { printf '%s' "$1" | base64 | tr -d '\n'; }
  start=$(b64 "(function(){window.__t=[];window.__v=[];document.addEventListener('visibilitychange',function(){__v.push(document.visibilityState)});function f(){__t.push(performance.now());if(__t.length>5000)__t.shift();requestAnimationFrame(f)}requestAnimationFrame(f);setTimeout(function(){Notification.requestPermission()},3000);return 'started'})()")
  report=$(b64 "(function(){var now=performance.now();var n=__t.filter(function(x){return x>now-5000&&x<now-1000}).length;return 'FRAMES:'+n+' VIS:'+__v.join('/')})()")
  rm -rf "$home"
  LOINTAIN_EXTENSIONS="" LOINTAIN_DEBUG=1 launch 22 "6:title-from=eval(atob('$start')),7:open=https://en.wikipedia.org/wiki/Horizon,12:windows,14:next-tab,14.2:title-from=eval(atob('$report')),15.5:dump,16:sleep-wake,18.5:title-from='ALIVE',19:dump,19.1:page-rect,19.5:title-from=window.close(),21.5:dump" "https://www.gnu.org/"
  expect "a tab you left draws no frames and says hidden" 'title="PAGE:FRAMES:0 VIS:hidden/visible"'
  if grep '^\[win \].*wants to.*vis=true' "$log" | grep -q .; then bad "a hidden tab's prompt showed over another tab"; else ok "a hidden tab's prompt waits for its tab"; fi
  expect "sleep-wake ran on the active tab" '[poke] sleep-wake tab=3 slept=true created=true'
  after_wake=$(awk '/\[poke\] sleep-wake/{p=1; next} /\[poke\] title-from=window\.close/{exit} p' "$log")
  if printf '%s\n' "$after_wake" | grep -qF 'tabs=2 active=Some(TabId(3))' \
    && printf '%s\n' "$after_wake" | grep -qF 'active title="PAGE:ALIVE"' \
    && printf '%s\n' "$after_wake" | grep -qF 'page-rect Some(['; then
    ok "a tab slept and woken in one step stays open with its new page"
  else
    bad "sleep+wake lost the tab or its page"
  fi
  after_close=$(awk '/\[poke\] title-from=window\.close/{p=1; next} p' "$log")
  if printf '%s\n' "$after_close" | grep -qF 'tabs=1 active=Some(TabId(4))'; then
    ok "window.close() after sleep+wake still closes the tab"
  else
    bad "window.close() after sleep+wake did not close the tab"
  fi
}

run_6() {
  echo "run 6: the lock follows Chromium, the address follows the page, a crash shows recovery and recovers on reload"
  rm -rf "$home"
  # The page that crashes is a local one, settled: a badssl page that failed at first is retried by
  # Chromium, and the page its retry brings rightly takes the crash screen's place.
  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
  python3 -I "$PWD/scripts/download-server.py" "$port" >/dev/null 2>&1 &
  srv=$!; disown $srv
  dl="$PWD/target/check-crash-downloads"; rm -rf "$dl"; mkdir -p "$dl"
  local page="http://127.0.0.1:$port/"
  LOINTAIN_DOWNLOADS="$dl" LOINTAIN_EXTENSIONS="" LOINTAIN_DEBUG=1 launch 35 "wait-loaded,then:dump,then:go=https://expired.badssl.com/,wait-url=expired.badssl.com,+0.8:dump,then:go=http://http.badssl.com/,wait-loaded=http.badssl.com,+0.3:dump,then:go=$page,wait-loaded=127.0.0.1,then:go=chrome://crash,wait-recovery,+0.3:dump,then:go=${page}file.zip,+1.2:dump,then:retry-recovery,wait-loaded=127.0.0.1,+0.4:dump,+0.2:quit" "$wiki"
  kill $srv 2>/dev/null
  expect "a valid https page gets the lock" 'secure=Some(true) pending=None failed=false'
  expect "a certificate error gets no lock and is marked" 'url=https://expired.badssl.com/'
  if grep -A2 'url=https://expired.badssl.com/' "$log" | grep -q 'secure=Some(false)'; then ok "no lock on a certificate error"; else bad "lock state on a certificate error"; fi
  if grep -A2 'url=https://expired.badssl.com/' "$log" | grep -q 'recovery none'; then ok "certificate interstitial is not replaced by recovery"; else bad "certificate error triggered recovery"; fi
  expect "an http page takes its address" 'url=http://http.badssl.com/'
  expect "a crashed page shows native recovery" 'recovery kind=Crashed heading="This tab stopped working" retrying=false'
  after_download=$(awk '/\[poke\] go=.*file.zip/{p=1} /\[poke\] retry-recovery/{exit} p' "$log")
  if printf '%s\n' "$after_download" | grep -qF 'recovery kind=Crashed'; then ok "a download asked from a crashed tab leaves its recovery"; else bad "the crash screen went, with no page in its place"; fi
  after_retry=$(awk '/\[poke\] retry-recovery/{p=1; next} p' "$log")
  if printf '%s\n' "$after_retry" | grep -qF "url=$page" \
    && printf '%s\n' "$after_retry" | grep -qF 'failed=false' \
    && printf '%s\n' "$after_retry" | grep -qF 'recovery none'; then
    ok "crashed page recovers to live page on reload"
  else
    bad "crashed page did not recover after retry-recovery"
  fi
}

run_7() {
  echo "run 7: tabs and the window's place come back after quit and relaunch"
  rm -rf "$home"
  LOINTAIN_EXTENSIONS="" launch 10 "3:frame=140;120;1100;720,5:open=https://news.ycombinator.com/,8:dump,9:frame" "$wiki"
  expect "a second tab opens" 'tabs=2 active='
  expect "the place is saved" 'window place saved [140.0, 120.0, 1100.0, 720.0]'
  LOINTAIN_EXTENSIONS="" launch 8 "6:dump,7:frame"
  expect "both tabs restored" 'tabs=2 active='
  expect "the active tab comes back" 'active title="Hacker News"'
  expect "the window goes back where it was" 'window placed [140.0, 120.0, 1100.0, 720.0]'
  # "Restore previous session" off, in a file that still has the old `spaces` line.
  printf 'spaces = ["Personal", "Work"]\nrestore_session = false\n' >"$home/config.toml"
  echo '{"spaces":[{"name":"Home","hue":0,"jar":0,"tabs":[{"url":"https://loose.example/","title":"Loose"}]},{"name":"Travel","hue":1,"jar":1,"kept":[{"url":"https://kept.example/","title":"Kept"}],"folders":[{"name":"Today","regular":true,"tabs":[{"url":"https://map.example/","title":"Map"}]}],"tabs":[{"url":"https://other.example/","title":"Other"}],"active":2}],"active_space":1,"next_jar":2}' >"$home/session.json"
  LOINTAIN_EXTENSIONS="" launch 6 "4:state?"
  expect "with restore off, it opens on the Space left last, no tab selected" 'state space="Travel" active=None'
  expect "a kept tab stays, in its Space and its logins" 'space="Travel" jar=Some(1) page_jar=None title="Kept"'
  expect "a folder keeps its tabs" 'space="Travel" jar=Some(1) page_jar=None title="Map"'
  if grep -qE 'loose\.example|other\.example' "$log"; then bad "a loose tab came back"; else ok "the loose tabs are gone"; fi
}

run_8() {
  echo "run 8: split view: two pages on their cards (12 pt apart, split::gap), stacked, restored after relaunch (a click between them needs focus: check-live-focus.sh)"
  rm -rf "$home"
  LOINTAIN_EXTENSIONS="" launch 18 "wait-loaded,wait-rect,then:split-open=https://www.gnu.org/,wait-tabs=2,wait-loaded=gnu.org,+0.6:split?,+0.2:split-flip,+0.5:split?,+0.2:dump,+0.2:quit" "$wiki"
  expect "side by side, each on its half of the card" 'split axis=Row a=3 Some([252.0, 8.0, 524.0, 844.0]) b=4 Some([788.0, 8.0, 524.0, 844.0]) active=Some(4)'
  expect "stacked after ⌥⌘\\" 'split axis=Column a=3 Some([252.0, 8.0, 1060.0, 416.0]) b=4 Some([252.0, 436.0, 1060.0, 416.0])'
  LOINTAIN_EXTENSIONS="" launch 15 "wait-loaded,wait-rect,+0.8:split?,+0.2:quit"
  expect "the split comes back after a relaunch, both pages made and placed, the keys where they were" 'split axis=Column a=3 Some([252.0, 8.0, 1060.0, 416.0]) b=4 Some([252.0, 436.0, 1060.0, 416.0]) active=Some(4)'
}

run_10() {
  echo "run 10: each Space's cookies come back after quit and relaunch, and stay in their own jar"
  rm -rf "$home"
  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
  python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$PWD/crates/app/tests/pages" >/dev/null 2>&1 &
  srv=$!; disown $srv
  local page="http://127.0.0.1:$port/cookie.html"
  # Both cookies are set seconds before quit, before Chromium would write them by itself.
  LOINTAIN_EXTENSIONS="" LOINTAIN_DEBUG=1 launch 11 "3:open=$page?set=personal,4.5:space=Work,5:open=$page?set=work,9:state?"
  expect "Work's page opens in Work's jar" "jar=Space(1) url=$page?set=work"
  # Chromium notes the profile whose window was in use last, and starts in it. A background run's
  # windows are never in use, so note Work's here, as a quit from Work does for a person.
  python3 -I - "$home/Profile/Local State" <<'PY' || bad "Work could not be noted as the profile used last"
import json, sys
state = json.load(open(sys.argv[1]))
state["profile"].update(last_used="Jar-1", last_active_profiles=["Jar-1"])
json.dump(state, open(sys.argv[1], "w"))
PY
  # Work comes back first: its page is the first made after launch, Personal's comes second.
  LOINTAIN_EXTENSIONS="" LOINTAIN_DEBUG=1 launch 11 "6:state?,6.5:space=Personal,9.5:state?"
  kill $srv 2>/dev/null
  expect "Work's cookie came back with Work" "title=\"cookie: lointain=work\" url=$page?set=work"
  expect "Personal's page, made after Work's, reads Personal's cookie only" "title=\"cookie: lointain=personal\" url=$page?set=personal"
  if grep -qF "title=\"cookie: lointain=work\" url=$page?set=personal" "$log"; then bad "Personal's page read Work's cookie"; else ok "no Work cookie in Personal"; fi
}

run_11() {
  echo "run 11: an extension's popup and the tab it opens stay in the Space of the page under it"
  rm -rf "$home"
  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
  python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$PWD/crates/app/tests/pages" >/dev/null 2>&1 &
  srv=$!; disown $srv
  local page="http://127.0.0.1:$port/cookie.html"
  LOINTAIN_EXTENSIONS="$PWD/crates/app/tests/pages/ext-jar-popup" LOINTAIN_DEBUG=1 launch 20 "1:keep-bar,3:open=$page?set=personal,4.5:space=Work,5:open=$page?set=work,8:popup,12:state?,13:space=Personal,15:popup,18.5:state?"
  kill $srv 2>/dev/null
  expect "the popup over Work's page sees Work's cookie" '[popover] title JAR:work'
  expect "the tab it opens is made in Work's jar" "jar=Space(1) url=$page?from=ext"
  expect "the popup over Personal's page sees Personal's cookie" '[popover] title JAR:personal'
  expect "the tab it opens there is made in Personal's" "jar=Space(0) url=$page?from=ext"
  if python3 -I - "$log" <<'PY'
import re, sys
pairs = re.findall(r"bound Lointain tab (\d+) <-> shadow browser id=(\d+)", open(sys.argv[1], errors="replace").read())
by_shadow = {}
for tab, sid in pairs:
    if sid in by_shadow and by_shadow[sid] != tab:
        sys.exit(f"shadow browser id={sid} reused by tabs {by_shadow[sid]} and {tab}")
    by_shadow[sid] = tab
if len(set(t for t, _ in pairs)) < 2:
    sys.exit(f"expected at least 2 distinct tab<->shadow bindings, saw {pairs}")
PY
  then ok "each new tab keeps its own extension tab"
  else bad "shadow tab binding collision or missing bindings"; fi
}

run_12() {
  echo "run 12: one swipe on the sidebar switches one Space, even when its coasting reaches it late, and quick swipes chain"
  rm -rf "$home"; mkdir -p "$home"
  # Three Spaces: a new profile has two.
  echo '{"spaces":[{"name":"Personal","hue":0,"jar":0},{"name":"Work","hue":1,"jar":1},{"name":"Reading","hue":2,"jar":2}],"next_jar":3}' >"$home/session.json"
  LOINTAIN_EXTENSIONS="" LOINTAIN_SWIPE_TRACE=1 LOINTAIN_DEBUG=1 launch 21 "3:open=about:blank,4:point,5:swipe-late=-9,8:space?,8.5:swipe=9,10.5:space?,11:swipe=-9,11.25:swipe=-9,14:space?,14.5:open=about:blank,15.5:space=Personal,16:stray=Reading,16.5:swipe=-9,18.5:space?,19:pages?"
  if [ "$(grep '\[poke\] space ' "$log" | awk '{print $3}' | tr '\n' ' ')" = "Work Personal Reading Work " ]; then ok "each swipe moved one Space, two of them chained (Work, Personal, then Work and Reading, then Work)"
  else bad "each swipe moved one Space (got: $(grep '\[poke\] space ' "$log" | awk '{print $3}' | tr '\n' ' '))"; fi
  expect "the late coasting was swallowed, not taken for a swipe" 'momentum=true gesture=Coasting'
  expect "a page left on screen behind the engine's back is put away when a swipe lands" 'was on screen though hidden: hidden again'
  last_space=$(grep '\[poke\] space ' "$log" | tail -1)
  if printf '%s\n' "$last_space" | grep -qE '^\[poke\] space Work .*active=None on_screen=\[\]$'; then ok "only the active Space's page is on screen after it (none for empty Work)"
  else bad "only the active Space's page is on screen after it (got: $last_space)"; fi
}

run_13() {
  echo "run 13: clearing history clears Chromium's own copy, in every profile, and no cookies"
  rm -rf "$home"
  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
  python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$PWD/crates/app/tests/pages" >/dev/null 2>&1 &
  srv=$!; disown $srv
  local site="http://127.0.0.1:$port" P="$home/Profile" started
  in_history() {
    local hist
    if ! hist=$(python3 -I scripts/chromium-history.py "$P/$1" ${3:-}); then
      return 2
    fi
    printf '%s\n' "$hist" | grep -qF "$2"
  }
  has() {
    local rc=0
    in_history "$2" "$3" || rc=$?
    if [ "$rc" -eq 0 ]; then ok "$1"; else bad "$1 (rc=$rc)"; fi
  }
  gone() {
    local rc=0
    in_history "$2" "$3" "${4:-}" || rc=$?
    if [ "$rc" -eq 1 ]; then ok "$1"; else bad "$1 (rc=$rc)"; fi
  }
  # Chromium writes visits to disk about 10 s after they are made.
  LOINTAIN_EXTENSIONS="" launch 17 "2:open=$site/cookie.html?set=personal,3:open=$site/home.html,4:space=Work,4.5:open=$site/cookie.html?set=work"
  has "Chromium keeps its own copy of a visit (the original profile)" Default "$site/home.html"
  has "and in a Space's own profile" Jar-1 "$site/cookie.html?set=work"
  # The clear ends the removal's wait for its Undo; the quit comes while the clear still waits.
  LOINTAIN_EXTENSIONS="" launch 8 "3:remove-page=$site/home.html,4:clear-history=all,7:space=Personal"
  gone "a page removed is gone from Chromium's copy" Default "$site/home.html"
  has "and only that page" Default "$site/cookie.html?set=personal"
  if cat "$home"/history.db* | grep -aqF "$site"; then bad "nothing cleared is left in Lointain's own history"; else ok "nothing cleared is left in Lointain's own history, nor in its log"; fi
  has "a clear whose Undo is still on offer has not touched it" Jar-1 "$site/cookie.html?set=work"
  if [ -s "$home/history-sweep.json" ]; then ok "it is written down for the next start"; else bad "it is written down for the next start"; fi
  started=$(date +%s)
  LOINTAIN_EXTENSIONS="" LOINTAIN_DEBUG=1 launch 11 "5:open=$site/cookie.html,7:space=Work,9.5:state?"
  gone "the next start clears the original profile" Default "$site" "$started"
  gone "and the profile of a Space nobody opened" Jar-1 "$site" "$started"
  if [ -e "$home/history-sweep.json" ]; then bad "nothing is left to clear"; else ok "nothing is left to clear"; fi
  if awk '/copy of the cleared history is gone/ { done = 1 } /\[poke\] space=Work/ { exit !done } END { exit !done }' "$log"; then ok "it was done before Work was opened"; else bad "it was done before Work was opened"; fi
  expect "Personal's cookie is still there" "title=\"cookie: lointain=personal\""
  expect "Work's cookie is still there" "title=\"cookie: lointain=work\""
  if LOINTAIN_HOME="$home" "$bin" extensions list | grep -q "Lointain History"; then bad "Lointain's own extension is in no list"; else ok "Lointain's own extension is in no list"; fi
  kill $srv 2>/dev/null
}

run_9() {
  echo "run 9: drag overlay attaches over the page edge and detaches cleanly on drag end"
  rm -rf "$home"
  LOINTAIN_EXTENSIONS="" launch 12 "wait-loaded,wait-rect,then:drag-at=126;260,+0.3:drag-status,+0.2:drag-at=246;260,+0.3:drag-status,+0.2:drag-end,+0.3:drag-status,+0.2:quit" "$wiki"
  expect "overlay stays detached during a vertical sidebar drag" 'drag-overlay shown=false attached=false win=Some('
  expect "overlay attaches when the lifted card crosses the sidebar edge" 'drag-overlay shown=true attached=true win=Some('
  expect "overlay detaches cleanly when the drag ends" 'at=None'
}

run_14() {
  echo "run 14: a visit survives a quit right behind it and a kill, with its Space's jar"
  rm -rf "$home"
  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
  python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$PWD/crates/app/tests/pages" >/dev/null 2>&1 &
  srv=$!; disown $srv
  local site="http://127.0.0.1:$port" pid
  # The visits on disk, "jar address title", read from a copy as a killed app leaves it.
  visits() {
    rm -rf "$out/copy-14"; mkdir -p "$out/copy-14"; cp "$home"/history.db* "$out/copy-14/"
    python3 -I -c 'import sqlite3, sys
for r in sqlite3.connect(sys.argv[1]).execute("SELECT v.jar, p.url, p.title FROM visit v JOIN page p ON p.id = v.page ORDER BY v.id"): print(*r)' "$out/copy-14/history.db"
  }
  LOINTAIN_EXTENSIONS="" launch 6 "2:open=$site/home.html,4:space=Work,5.9:open=$site/cookie.html?quit"
  if visits | grep -qF "0 $site/home.html Lointain test home"; then ok "a visit is written with its title"; else bad "a visit is written with its title: $(visits)"; fi
  if visits | grep -qF "1 $site/cookie.html?quit"; then ok "one made as the app quits too, with Work's jar"; else bad "one made as the app quits too: $(visits)"; fi
  if [ -e "$home/history.db-wal" ]; then bad "the quit closed the file"; else ok "the quit closed the file"; fi
  if [ "$(stat -f %Lp "$home/history.db")" = 600 ]; then ok "only its owner can read it"; else bad "permissions $(stat -f %Lp "$home/history.db")"; fi
  LOINTAIN_HOME="$home" LOINTAIN_MUTE=1 LOINTAIN_MOCK_KEYCHAIN=1 LOINTAIN_BACKGROUND=1 LOINTAIN_EXTENSIONS="" \
    LOINTAIN_POKE="3:open=$site/next.html,30:quit" "$bin" >"$log" 2>&1 &
  pid=$!; echo "$pid" >>"$out/apps"
  for _ in $(seq 1 100); do grep -qF '[poke] open=' "$log" && break; sleep 0.2; done
  sleep 0.5; kill -9 "$pid"; wait "$pid" 2>/dev/null
  if visits | grep -qF "1 $site/next.html"; then ok "a visit half a second before a kill is on disk"; else bad "a visit half a second before a kill is on disk: $(visits)"; fi
  LOINTAIN_EXTENSIONS="" launch 5 "3:history?"
  kill $srv 2>/dev/null
  expect "the next start has all three" "[poke] history 3: $site/home.html $site/cookie.html?quit $site/next.html"
  if grep -q 'browsing history' "$log"; then bad "the file opened without a problem"; else ok "the file opened without a problem"; fi
}

# For the runs about old and new visits (15, 16), which set $P (Chromium's profile), $old and $until:
# "older" and "newer" visits to an address, in Lointain's database and in Chromium's. The last
# start's own ($until and later: restored tabs load again) are neither.
ours() {
  python3 -I -c 'import sqlite3, sys
for r in sqlite3.connect(sys.argv[1]).execute("SELECT v.at, p.url FROM visit v JOIN page p ON p.id = v.page ORDER BY v.at"): print(*r)' "$home/history.db"
}
chromiums() { python3 -I scripts/chromium-history.py "$P" visits; }
count() { "$1" | awk -v u="$2" -v old="$old" -v until="$until" '$2 == u && $1 < until { if ($1 < old) o++; else n++ } END { print o + 0 " older, " n + 0 " newer" }'; }
is() { local got; got=$(count "$2" "$3"); if [ "$got" = "$4" ]; then ok "$1"; else bad "$1: $got, not $4"; fi; }
# older WHAT URL N: Chromium's copy has N older visits to it.
older() { local got; got=$(count chromiums "$2"); if [ "${got%% older*}" = "$3" ]; then ok "$1"; else bad "$1: $got, not $3 older"; fi; }
# age DAYS: with the app closed, every visit becomes that much older in both.
age() {
  python3 -I - "$home/history.db" "$P/History" "$1" <<'PY'
import sqlite3, sys
ours, chromium = map(sqlite3.connect, sys.argv[1:3])
age = int(sys.argv[3]) * 86400
ours.executescript(f"UPDATE visit SET at = at - {age}; UPDATE page SET last = last - {age};")
chromium.executescript(f"UPDATE visits SET visit_time = visit_time - {age * 1000000}; UPDATE urls SET last_visit_time = last_visit_time - {age * 1000000};")
PY
}

run_15() {
  echo "run 15: clearing the last hour leaves older visits, here and in Chromium's own copy"
  rm -rf "$home"
  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
  python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$PWD/crates/app/tests/pages" >/dev/null 2>&1 &
  srv=$!; disown $srv
  local site="http://127.0.0.1:$port" P="$home/Profile/Default" old until=9999999999
  # Chromium writes visits to disk about 10 s after they are made.
  LOINTAIN_EXTENSIONS="" launch 14 "2:open=$site/home.html,2.5:open=$site/cookie.html"
  age 2
  old=$(($(date +%s) - 86400))
  LOINTAIN_EXTENSIONS="" launch 15 "2:open=$site/home.html,2.5:open=$site/next.html"
  is "a page visited again has both visits" ours "$site/home.html" "1 older, 1 newer"
  older "in Chromium's copy too" "$site/home.html" 1
  # The quit comes while Undo is on offer: the next start clears Chromium's copy.
  LOINTAIN_EXTENSIONS="" launch 5 "3:clear-history=hour,3.5:history?"
  expect "the bar's list has the pages of two days ago" "[poke] history 2: $site/home.html $site/cookie.html"
  is "the last hour's visit is gone from the page, the older one is not" ours "$site/home.html" "1 older, 0 newer"
  is "a page visited only then is gone" ours "$site/next.html" "0 older, 0 newer"
  until=$(date +%s)
  LOINTAIN_EXTENSIONS="" launch 8 "6:state?"
  kill $srv 2>/dev/null
  expect "Chromium's copy was cleared" "copy of the cleared history is gone"
  is "a page not visited then is as it was" chromiums "$site/cookie.html" "1 older, 0 newer"
  is "Chromium forgot the last hour's visit and keeps the older one" chromiums "$site/home.html" "1 older, 0 newer"
  is "a page visited only then is gone there too" chromiums "$site/next.html" "0 older, 0 newer"
}

run_16() {
  echo "run 16: visits past [history] keep_days go at start, from Chromium's own copy too below 90 days"
  rm -rf "$home"; mkdir -p "$home"
  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
  python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$PWD/crates/app/tests/pages" >/dev/null 2>&1 &
  srv=$!; disown $srv
  local site="http://127.0.0.1:$port" P="$home/Profile/Default" old until=9999999999
  LOINTAIN_EXTENSIONS="" launch 14 "2:open=$site/home.html,2.5:open=$site/cookie.html"
  age 40
  old=$(($(date +%s) - 86400))
  sed 's/^keep_days = 365/keep_days = 90/' defaults/config.toml >"$home/config.toml"
  LOINTAIN_EXTENSIONS="" launch 15 "2:open=$site/home.html,2.5:open=$site/next.html"
  is "a limit of 90 days leaves visits of 40 days ago" ours "$site/home.html" "1 older, 1 newer"
  # The tab restored on it loads it again: a newer visit of its own in Chromium's copy.
  older "in Chromium's copy too" "$site/cookie.html" 1
  if [ -e "$home/history-sweep.last" ] || grep -qF "copy of the cleared history" "$log"; then bad "Chromium was asked for nothing"; else ok "Chromium was asked for nothing"; fi
  sed 's/^keep_days = 365/keep_days = 30/' defaults/config.toml >"$home/config.toml"
  until=$(date +%s)
  LOINTAIN_EXTENSIONS="" launch 8 "6:history?"
  kill $srv 2>/dev/null
  expect "a limit of 30 days takes them at the next start" "2 visits older than 30 days deleted from the history"
  is "a page visited since keeps that visit only" ours "$site/home.html" "0 older, 1 newer"
  is "a page visited only then is gone" ours "$site/cookie.html" "0 older, 0 newer"
  expect "Chromium's copy was cleared" "copy of the cleared history is gone"
  older "it lost the old visit to a page visited since" "$site/home.html" 0
  older "and to a page visited only then" "$site/cookie.html" 0
  if chromiums | awk -v old="$old" -v until="$until" -v u="$site/home.html" '$2 == u && $1 >= old && $1 < until { n++ } END { exit !n }'; then ok "and keeps the newer one"; else bad "and keeps the newer one: $(count chromiums "$site/home.html")"; fi
  is "a page visited since is as it was" ours "$site/next.html" "0 older, 1 newer"
}

run_17() {
  echo "run 17: a task from the bar (a stand-in agent): no downloads from its pages, nothing left running"
  rm -rf "$home"; mkdir -p "$home"
  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
  python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$PWD/crates/app/tests/pages" >/dev/null 2>&1 &
  srv=$!; disown $srv
  local site="http://127.0.0.1:$port/task" dl="$PWD/target/check-task-downloads" said="$home/agent.log" pids="$home/agent.pids"
  local person="title-from=document.getElementById('dl').click()"
  rm -rf "$dl"; mkdir -p "$dl"
  # Its tabs: 4 the page it opens, 5 the popup's, 6 the new tab's. The person looks at 4 only
  # after the run is over. A download there before the person has clicked in the page (one the
  # run started, still on its way) is refused; after a real click it saves.
  LOINTAIN_CLAUDE="$PWD/crates/app/tests/fake_claude.py" LOINTAIN_DOWNLOADS="$dl" LOINTAIN_EXTENSIONS="" LOINTAIN_DEBUG=1 \
    launch 22 "2:ask=log $said; open $site/index.html; click #dl; click #script; click #popup; click #tab; sleep 3; read; finish Done; answer Two boats.,11:tasks?,12:state?,13:select=4,14:$person,14.6:state?,15:click-page,15.8:$person,17:ask=pids $pids; child; grandchild; hang,19.5:task=stop,20.5:tasks?"
  kill $srv 2>/dev/null
  if grep -F '[claude] init tools=[' "$log" | grep -v 'tools=\[\("mcp__lointain__[a-z]*",\?\)*\] ' >/dev/null || ! grep -qF '[claude] init tools=[' "$log"; then bad "the run has Lointain's tools only"; else ok "the run has Lointain's tools only"; fi
  expect "it ran to its answer" 'sentence=Some("Done") answer=Some("Two boats.")'
  if grep -qF 'download Done' <<<"$(sed -n '1,/\[poke\] tasks?/p' "$log")"; then bad "a run's page saved a file"; else ok "nothing was saved while it ran"; fi
  if grep -qF 'Downloads are blocked in your tabs' "$said" 2>/dev/null; then ok "the agent is told why"; else bad "the agent was not told"; fi
  if grep -qF 'download Done' <<<"$(sed -n '1,/\[poke\] click-page/p' "$log")"; then bad "a left page saved before the person touched it"; else ok "a left page saves nothing until the person touches it"; fi
  expect "a left page saves once the person clicks in it" 'download Done'
  if [ "$(ls "$dl" | wc -l | tr -d ' ')" = 1 ]; then ok "one file, the person's"; else bad "files: $(ls "$dl")"; fi
  expect "Stop ends the second run" 'outcome=Some(Stopped)'
  local left=0 p
  for p in $(cat "$pids" 2>/dev/null); do kill -0 "$p" 2>/dev/null && left=1; done
  if [ "$(wc -l <"$pids" 2>/dev/null | tr -d ' ')" = 2 ] && [ $left = 0 ]; then ok "nothing it started is left"; else bad "processes left or never started: $(cat "$pids" 2>/dev/null)"; fi
}

# It reads what the app says of itself. Its pictures (`shots`) show little: a covered window is not
# redrawn, so how the pill looks and grows is seen only in the real app. A press on it
# is in scripts/check-live-focus.sh, run 10: one posted to it here would bring the app forward.
run_18() {
  echo "run 18: the agent's pill, the presses that wait for a yes, and what is added (a stand-in agent)"
  rm -rf "$home"; mkdir -p "$home"
  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
  python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$PWD/crates/app/tests/pages" >/dev/null 2>&1 &
  srv=$!; disown $srv
  local site="http://127.0.0.1:$port/task" said="$home/agent.log"
  LOINTAIN_CLAUDE="$PWD/crates/app/tests/fake_claude.py" LOINTAIN_EXTENSIONS="" LOINTAIN_DEBUG=1 LOINTAIN_SHOTS="$out/shots" \
    launch 42 "1.5:open=$site/index.html,3:ask=log $said; open $site/book.html?dearer; click #basket; click #search; click #read-more; read; sleep 3; click #inner; click #monthly; click #next; click #trash; click #hash; click #plane; enter #chat hi; read; finish Booked.,5.5:pill?,5.6:shot=pill,5.7:pill-put=40:60,6.1:pill?,6.15:pill-open,6.6:pill?,6.7:pill-small,6.8:add=only with parking,10.5:pill?,10.6:shot=asks,10.7:answers-seen,12.5:reply=yes,13.9:pill?,14.1:answers-seen,15.9:reply=yes,17.3:pill?,17.5:answers-seen,19.3:reply=no,20.7:pill?,20.9:answers-seen,22.7:reply=no,24.1:pill?,24.3:answers-seen,26.1:reply=no,27.5:pill?,27.7:answers-seen,29.5:reply=no,30.9:pill?,31.1:answers-seen,32.9:reply=no,34.3:pill?,34.5:answers-seen,36.3:reply=no,38.7:pill?,38.9:shot=done" "$site/index.html"
  kill $srv 2>/dev/null
  local pills; pills=$(grep -F '[poke] pill ' "$log")
  nth() { sed -n "$1p" <<<"$pills"; }
  if nth 1 | grep -q 'shape=Pill .*window=Some.* shown=true deaf=false'; then ok "it is over the page while it works, and takes the mouse"; else bad "no pill: $(nth 1)"; fi
  local placed; placed=$(nth 2 | sed -E 's/.*window=Some\(\[([0-9.]+), ([0-9.]+), ([0-9.]+), ([0-9.]+)\]\).*/\1 \2 \3 \4/')
  local page; page=$(nth 2 | sed -E 's/.*page=\[([0-9.]+), ([0-9.]+), ([0-9.]+), ([0-9.]+)\].*/\1 \2 \3 \4/')
  if nth 2 | grep -q 'shape=Pill .*shown=true' && python3 -I -c 'import sys; w, p = ([float(x) for x in s.split()] for s in sys.argv[1:]); sys.exit(not (w[0] - p[0] == 40 and w[1] - p[1] == 60))' "$placed" "$page" 2>/dev/null; then ok "moved, its window is 40 and 60 points from the page's corner"; else bad "moved: $(nth 2)"; fi
  local opened; opened=$(nth 3 | sed -E 's/.*window=Some\(\[([0-9.]+), ([0-9.]+), ([0-9.]+), ([0-9.]+)\]\).*/\1 \2 \3 \4/')
  if python3 -I -c 'import sys; a, b = ([float(x) for x in s.split()] for s in sys.argv[1:]); sys.exit(not (abs(a[0]-b[0]) < 2 and abs(a[1]-b[1]) < 2 and b[3] > a[3] + 60))' "$placed" "$opened" 2>/dev/null; then ok "opened, the card grows from the corner it was put at"; else bad "opened: $(nth 3)"; fi
  if nth 4 | grep -q 'shape=Card .*window=Some.*Press “Confirm booking” on 127.0.0.1?'; then ok "it grows back for a press that books"; else bad "not held: $(nth 4)"; fi
  if nth 5 | grep -q 'It changed. Press “Confirm booking”'; then ok "a yes is not to a price that changed since"; else bad "pressed at another price: $(nth 5)"; fi
  if nth 6 | grep -q 'Press “Pay £9.99 monthly”'; then ok "a payment by the month is held"; else bad "not held: $(nth 6)"; fi
  if nth 7 | grep -q 'Press “Continue”'; then ok "a form that takes a card is held whatever its button says"; else bad "not held: $(nth 7)"; fi
  if nth 8 | grep -q 'Press “Delete my account”'; then ok "a button that is only an icon is held by its name"; else bad "not held: $(nth 8)"; fi
  if nth 9 | grep -q 'Press “Pay now”'; then ok "a form that goes nowhere is no search"; else bad "not held: $(nth 9)"; fi
  if nth 10 | grep -q 'Send this message'; then ok "a send button with no name is held"; else bad "not held: $(nth 10)"; fi
  if nth 11 | grep -q 'Send this message'; then ok "Return in a message box is held, whatever button is beside it"; else bad "not held: $(nth 11)"; fi
  if nth 12 | grep -q 'shape=Card phase=Answered'; then ok "the answer brings it back"; else bad "no answer: $(nth 12)"; fi
  if grep -qF 'pressed: basket search read-more confirm' "$said" && ! grep -qE 'pressed:[a-z -]*(next|trash|hash|sent|plane|monthly)' "$said"; then ok "what looks was pressed, a yes was, a no was not"; else bad "pressed: $(grep -o 'pressed:[a-z -]*' "$said" | tail -1)"; fi
  if [ "$(grep -c 'just added to your task: .*only with parking' "$said")" = 1 ]; then ok "what was added reached the agent, once"; else bad "added words: $(grep -c 'only with parking' "$said")"; fi
}

run_19() {
  echo "run 19: a crash is offered as a report at the next start, a force quit is not"
  rm -rf "$home"; mkdir -p "$home"
  local port srv took="$out/report-took" pid
  : >"$took"
  python3 -I -c '
import http.server, sys
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self): self.send_response(200); self.send_header("Content-Type", "text/html"); self.end_headers(); self.wfile.write(b"<title>My diary</title>secret page")
    def do_POST(self): open(sys.argv[1], "ab").write(self.rfile.read(int(self.headers["Content-Length"]))); self.send_response(201); self.end_headers()
    def log_message(self, *a): pass
s = http.server.HTTPServer(("127.0.0.1", 0), H); print(s.server_port, flush=True); s.serve_forever()' "$took" >"$out/report-port" 2>/dev/null &
  srv=$!; disown $srv
  for _ in $(seq 40); do [ -s "$out/report-port" ] && break; sleep 0.1; done
  port=$(cat "$out/report-port")
  # Not `launch`: these two end by a crash and by a force quit, with no last line.
  end_badly() { # POKE [SECS before kill -9]
    LOINTAIN_HOME="$home" LOINTAIN_MUTE=1 LOINTAIN_MOCK_KEYCHAIN=1 LOINTAIN_BACKGROUND=1 LOINTAIN_POKE="$1" LOINTAIN_OPEN="http://127.0.0.1:$port/diary" "$bin" >"$out/run-19-ended.log" 2>&1 &
    pid=$!; disown $pid; echo "$pid" >>"$out/apps"
    if [ -n "${2:-}" ]; then sleep "$2"; kill -9 "$pid" 2>/dev/null; fi
    for _ in $(seq 40); do kill -0 "$pid" 2>/dev/null || break; sleep 0.25; done
  }
  export LOINTAIN_REPORTS_URL="http://127.0.0.1:$port/reports"
  local reports="$HOME/Library/Logs/DiagnosticReports" waited=0
  touch "$out/run-19-before"
  end_badly "4:crash-plant"
  # macOS writes its file in seconds, or minutes when the Mac is busy: the app waits, a check can't.
  local crash_file="" crashed=$pid
  until crash_file=$(find "$reports" -name 'lointain-*.ips' -newer "$out/run-19-before" -exec grep -l "\"pid\" : $crashed," {} + 2>/dev/null | head -1); [ -n "$crash_file" ] || [ $((waited += 1)) -gt 180 ]; do sleep 1; done
  LOINTAIN_SHOTS="$out/shots" launch 24 "12:report?,12.2:report-read,13:report?,13.1:shot=report,13.3:report-write=it went,13.5:report-send,16:report?"
  local said; said=$(grep -F '[poke] report ' "$log")
  if sed -n 1p <<<"$said" | grep -q 'Crash reading=false.*window=Some.*shown=true'; then ok "after a crash, a report is offered over the page"; else bad "not offered: $(sed -n 1p <<<"$said")"; fi
  if sed -n 2p <<<"$said" | grep -q 'reading=true.*shown=true'; then ok "the whole text can be read in it"; else bad "not opened: $(sed -n 2p <<<"$said")"; fi
  if sed -n 3p <<<"$said" | grep -q 'card=None'; then ok "sent, it goes away"; else bad "still there: $(sed -n 3p <<<"$said")"; fi
  if [ -z "$crash_file" ]; then
    # It stops at 25 files of one program's name, so then no crash of Lointain's has a stack.
    bad "macOS wrote no crash file in 3 minutes, so the report has no stack: it keeps 25 a name, and $(find "$reports" -maxdepth 1 -name 'lointain-20*.ips' | wc -l | tr -d ' ') named lointain are in $reports (move old ones out)"
  elif python3 -I -c '
import json, sys
r = json.load(open(sys.argv[1])); t = r["text"]
assert set(r) == {"kind", "note", "email", "text"} and r["kind"] == "crash" and r["note"] == "it went", r
assert "EXC_CRASH SIGABRT" in t and "lointain + 0x" in t and "page loaded" in t, t
assert not any(w in t for w in ("127.0.0.1", "diary", "/Users/", "secret", sys.argv[2])), t' "$took" "$(id -un)"; then ok "it holds the crash, its stack and the last minutes, and no address, title, folder or name"; else bad "what was sent: $(head -c 600 "$took")"; fi
  launch 12 "11:report?"
  if grep -qF 'card=None' "$log"; then ok "after a quit, nothing is offered"; else bad "offered after a quit: $(grep -F '[poke] report' "$log")"; fi
  end_badly "60:quit" 5
  launch 12 "11:report?"
  if grep -qF 'card=None' "$log"; then ok "after a force quit, nothing is offered"; else bad "offered after a force quit: $(grep -F '[poke] report' "$log")"; fi
  # Only the file of the crash made here: left behind, they add up to the 25 macOS stops at.
  if [ -n "$crash_file" ]; then rm -f -- "$crash_file"; fi
  unset LOINTAIN_REPORTS_URL
  kill $srv 2>/dev/null
}

run_20() {
  echo "run 20: one signal ends the whole app through its own quit"
  local sig pid kids left p
  for sig in TERM INT HUP; do
    rm -rf "$home"; mkdir -p "$home"; log="$out/run-20-$sig.log"
    # Through Python: a background job of a script starts with SIGINT ignored.
    LOINTAIN_HOME="$home" LOINTAIN_MUTE=1 LOINTAIN_MOCK_KEYCHAIN=1 LOINTAIN_BACKGROUND=1 LOINTAIN_EXTENSIONS="" \
      LOINTAIN_POKE="3:dump,40:quit" LOINTAIN_OPEN="file://$PWD/crates/app/tests/pages/home.html" \
      python3 -I -c 'import os, signal, sys; signal.signal(signal.SIGINT, signal.SIG_DFL); os.execv(sys.argv[1], sys.argv[1:])' "$bin" >"$log" 2>&1 &
    pid=$!; disown $pid; echo "$pid" >>"$out/apps"; runs=$((runs + 1))
    for _ in $(seq 100); do grep -qF '[poke] bar open=' "$log" && break; sleep 0.2; done
    kids=$(pgrep -P "$pid")
    kill -"$sig" "$pid"
    for _ in $(seq 50); do kill -0 "$pid" 2>/dev/null || break; sleep 0.2; done
    if kill -0 "$pid" 2>/dev/null; then bad "SIG$sig: still running 10 s later"; kill -9 "$pid"; else ok "SIG$sig ends the app"; fi
    left=""; for p in $kids; do kill -0 "$p" 2>/dev/null && left="$left $p"; done
    if [ -n "$kids" ] && [ -z "$left" ]; then ok "SIG$sig: Chromium's processes are gone too"; else bad "SIG$sig: Chromium's processes: had [$kids], left [$left]"; fi
    expect "SIG$sig: Lointain's own quit ran" 'lointain: window place saved at quit'
    expect "SIG$sig: no focus taken" 'background: took_focus=false showed_window=false'
  done
}

run_21() {
  echo "run 21: what floats over the page comes up over it, takes the mouse or not, stacks in order, and goes"
  rm -rf "$home"
  local page="file://$PWD/crates/app/tests/pages/home.html" name what
  LOINTAIN_EXTENSIONS="" launch 22 "3:open=$page,4:go=$page?two,5:overlay=status,5.8:overlay=status,6.5:overlays?=a,7:overlay=gone,8:overlay=hover,8.8:overlay=hover,9.5:overlays?=b,10:overlay=gone,10.5:overlay=nav,11.5:overlays?=c,12:overlay=gone,12.5:overlay=preview,14:overlays?=d,14.5:overlay=gone,15.5:overlay=peek,16.4:overlay=peek,17.2:overlays?=e,17.5:overlay=gone,18:key=cmd+w,19:overlays?=f"
  up() { # STEP NAME DEAF WHAT
    if grep -qE "\[poke\] overlay $1 $2 shown=true child=true over=true deaf=$3 " "$log"; then ok "$4"; else bad "$4: $(grep -F "[poke] overlay $1 $2 " "$log")"; fi
  }
  up a Status true "a link's address is over the page and lets the mouse through"
  up b Hover true "a tab's preview too"
  up c NavHistory false "the Back list is over the page and takes the mouse"
  up d Preview false "Link Preview too"
  up e Peek false "the sidebar's peek too"
  up f Toast false "a notice too"
  if grep -E '\[poke\] overlay f ' "$log" | grep -v ' Toast ' | grep -q 'shown=true'; then bad "one stayed: $(grep -E '\[poke\] overlay f .*shown=true' "$log")"; else ok "each is gone once closed"; fi

  # Multi-overlay z-order proof: read real WindowServer front-to-back order with several overlays up.
  # The window shown last is in front; the toast goes back over the sidebar's peek when that rises.
  local sdir="$out/sessions-21" sname="stack21" spid reader="$out/window-order-21"
  rm -rf "$sdir"
  # Built once, before anything that a clock takes away is on screen: it prints every window of one
  # process, front first, in one reading.
  if ! printf '%s\n' \
    'import CoreGraphics' \
    'let pid = Int32(CommandLine.arguments[1])!' \
    'for w in CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? [] {' \
    '  if (w[kCGWindowOwnerPID as String] as? Int32) == pid, let n = w[kCGWindowNumber as String] as? Int { print(n) }' \
    '}' | swiftc -o "$reader" - 2>/dev/null; then
    bad "could not build the window order reader"
    return
  fi
  # A config file that does not parse raises a notice that stays until it is clicked, so no check
  # races the four seconds an ordinary one lasts.
  local shome
  shome=$(LOINTAIN_SESSIONS_DIR="$sdir" scripts/session.sh home "$sname" 2>/dev/null) || true
  [ -n "$shome" ] && echo 'not a config file [' >"$shome/config.toml"
  if LOINTAIN_SESSIONS_DIR="$sdir" LOINTAIN_CLAUDE="$PWD/crates/app/tests/fake_claude.py" LOINTAIN_EXTENSIONS="" scripts/session.sh start "$sname" "$page" >/dev/null 2>&1; then
    runs=$((runs + 1))
    spid=$(cat "$sdir/$sname/pid" 2>/dev/null || true)
    [ -n "$spid" ] && echo "$spid" >>"$out/apps"
    check_stack() { # TAG "FRONT|BACK|WHAT"...   titles without "Lointain ", all read at once
      local tag=$1 dump order pair front back what f b
      shift
      dump=$(LOINTAIN_SESSIONS_DIR="$sdir" scripts/session.sh poke "$sname" "windows=$tag" 2>&1 || true)
      order=$("$reader" "$spid" 2>/dev/null || true)
      place_of() { # TITLE: its place from the front, 1 first, or nothing
        local id
        id=$(printf '%s\n' "$dump" | grep -F "[win $tag] " | grep -F "title=\"Lointain $1\"" | grep -F "vis=true" | sed -n 's/.*#\([0-9][0-9]*\) .*/\1/p' | head -n 1)
        [ -n "$id" ] && printf '%s\n' "$order" | grep -n -x "$id" | cut -d: -f1
      }
      for pair in "$@"; do
        IFS='|' read -r front back what <<<"$pair"
        f=$(place_of "$front" || true)
        b=$(place_of "$back" || true)
        if [ -n "$f" ] && [ -n "$b" ] && [ "$f" -lt "$b" ]; then
          ok "$what (WindowServer $f < $b)"
        else
          bad "$what ($front=${f:-not on screen} $back=${b:-not on screen}): $(printf '%s\n' "$dump" | grep -F "[win $tag] " | grep -F 'title="Lointain ')"
        fi
      done
    }
    poke() { LOINTAIN_SESSIONS_DIR="$sdir" scripts/session.sh poke "$sname" "$@" >/dev/null 2>&1 || true; }
    # A stand-in agent task, so its card stays open under what is opened over it.
    poke "wait-loaded" "go=$page?two" "wait-loaded" "ask=sleep 60; finish Done."
    sleep 1.2
    poke "pill-open"
    sleep 0.4
    poke "overlay=preview"
    sleep 0.6
    check_stack g "link preview|toast|Link Preview opened after a notice is in front of it" \
      "link preview|agent|and in front of the agent's card"
    # The Back list, then the peek under it.
    poke "overlay=gone" "overlay=nav"
    sleep 0.6
    check_stack h "navigation history|toast|the Back list opened after a notice is in front of it" \
      "navigation history|agent|and in front of the agent's card"
    poke "overlay=peek"
    sleep 0.4
    poke "overlay=peek"
    sleep 0.4
    check_stack i "toast|sidebar peek|a notice goes back over the sidebar's peek when that rises" \
      "sidebar peek|navigation history|the peek, shown after the Back list, is in front of it" \
      "sidebar peek|agent|and in front of the agent's card"
    LOINTAIN_SESSIONS_DIR="$sdir" scripts/session.sh stop "$sname" >/dev/null 2>&1 || true
    if grep -qF 'background: took_focus=false showed_window=false' "$sdir/$sname/app.log" 2>/dev/null; then
      ok "multi-overlay probe took no focus"
    else
      bad "multi-overlay probe focus check: $(tail -n 5 "$sdir/$sname/app.log" 2>/dev/null)"
    fi
    rm -rf "$sdir"
  else
    bad "multi-overlay session failed to start"
  fi
}

run_22() {
  echo "run 22: an extension's popup opens with no page on screen"
  rm -rf "$home"
  LOINTAIN_EXTENSIONS="$ext" LOINTAIN_DEBUG=1 launch 17 "1:keep-bar,5:key=cmd+comma,6:popup,8.5:popup-place,9:popup,10:popup-place,10.5:space=Work,11.5:popup,14.5:popup-place,15:space=Personal,16:popup-place" "https://www.gnu.org/"
  expect "over Settings it opens as a popup" 'lointain: popup of Lointain Hello over no page, jar 0'
  expect "its tab is a blank one, not the page behind Settings" '[popover] title SAW:this page shim=true'
  if grep -qF 'SAW:www.gnu.org' "$log"; then bad "it was given a page that is not on screen"; else ok "no page out of sight is given to it"; fi
  expect "over a Space with no tab too, in its jar" 'lointain: popup of Lointain Hello over no page, jar 1'
  n=$(grep -cF 'popup-place Some((0, ' "$log"); if [ "$n" -eq 2 ]; then ok "it is on screen both times"; else bad "on screen $n times of 2"; fi
  n=$(grep -cF 'popup-place None' "$log"); if [ "$n" -eq 2 ]; then ok "picking it again closes it, and so does another Space"; else bad "closed $n times of 2"; fi
  if grep -qF 'url=chrome-extension://' <(grep -F '[create_tab]' "$log"); then bad "it opened as a tab"; else ok "never as a tab"; fi
  # Prove a popup waiting for a fresh Space's jar uses that Space's profile, clicking any toggle
  # button twice (sidebar dock, collapsed top strip, Settings → Extensions → Open) toggles it
  # closed, and private browsing refuses extension popups with a notice and no cookie leak.
  rm -rf "$home"
  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
  python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$PWD/crates/app/tests/pages" >/dev/null 2>&1 &
  srv=$!; disown $srv
  local page="http://127.0.0.1:$port/cookie.html"
  LOINTAIN_EXTENSIONS="$PWD/crates/app/tests/pages/ext-jar-popup" LOINTAIN_DEBUG=1 launch 36 \
    "1:keep-bar,2:click-ext-btn,4:popup-place,4.5:click-ext-btn,6:popup-place,6.5:sidebar,7.3:click-ui=50;50,7.7:click-ext-btn=strip,9.5:popup-place,10:click-ext-btn=strip,11.5:popup-place,12:sidebar,12.5:open=chrome://extensions/,13.3:click-ui=500;60,13.7:click-ext-btn=settings,15.5:popup-place,16:click-ext-btn=settings,17.5:popup-place,18:open=$page?set=personal,20.5:space=Work,21.5:popup,24.5:popup-place,25:popup,25.5:key=cmd+shift+n,26.5:open=$page?set=private,28.5:popup,30:popup-place,30.2:state?,31:quit"
  kill "$srv" 2>/dev/null
  expect "empty Work Space popup runs in Work's own jar (no Personal cookie)" '[popover] title JAR:none'
  if grep -qF '[popover] title JAR:personal' "$log"; then bad "popup leaked Personal cookie"; else ok "no Personal cookie seen in Work or Private"; fi
  n=$(grep -cF 'popup-place Some((0, ' "$log"); if [ "$n" -eq 4 ]; then ok "opened over empty Work Space and via dock, top strip, and Settings Open"; else bad "expected 4 open popup-place lines, got $n"; fi
  n=$(grep -cF 'popup-place None' "$log"); if [ "$n" -eq 4 ]; then ok "second click closed dock, strip, and Settings Open, and private browsing refused it"; else bad "expected 4 closed popup-place lines, got $n"; fi
  expect "private browsing refusal shows notice pill" "Extension popups don’t open in private browsing"
  if grep -qF 'url=chrome-extension://' <(grep -F '[create_tab]' "$log"); then bad "second click or private refusal opened a tab"; else ok "never fell back to a tab"; fi
}

run_23() {
  echo "run 23: an extension's popup is seen only at its own size"
  rm -rf "$home"
  # Its page is empty until its script draws it, as a password manager's is.
  LOINTAIN_EXTENSIONS="$PWD/crates/app/tests/pages/ext-late-popup" LOINTAIN_DEBUG=1 launch 15 "0:keep-bar,wait-loaded,wait-rect,then:popup,wait-popover,+0.5:popup,wait-no-popover,+0.2:quit" "https://www.gnu.org/"
  expect "it is shown once its page is drawn" '[popover] show 480x600 after'
  n=$(grep -cF '[popover] show ' "$log"); if [ "$n" -eq 1 ]; then ok "never while it is empty"; else bad "shown $n times, not once"; fi
}

run_24() {
  echo "run 24: in dark mode, a plain page with a slow image resets its ground on firstPaint before load end"
  rm -rf "$home"
  mkdir -p "$home"
  printf '[pages]\nscheme = "dark"\n' > "$home/config.toml"
  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
  python3 -IB -c '
import http.server, socketserver, sys, time
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/slow":
            time.sleep(15)
            try:
                self.send_response(200); self.send_header("Content-Type", "image/gif"); self.end_headers()
                self.wfile.write(b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;")
            except OSError:
                pass
            return
        body = b"<!doctype html><title>Slow Dark Page</title><h1>Plain black text</h1><img src=\"/slow\">"
        self.send_response(200); self.send_header("Content-Type", "text/html"); self.send_header("Content-Length", str(len(body))); self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a): pass
class S(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True
    allow_reuse_address = True
S(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
' "$port" >/dev/null 2>&1 &
  srv=$!; disown $srv
  for _ in $(seq 1 30); do curl -s -o /dev/null "http://127.0.0.1:$port/" && break; sleep 0.1; done
  LOINTAIN_EXTENSIONS="" LOINTAIN_DEBUG=1 launch 8 "5:dump,5.5:quit" "http://127.0.0.1:$port/"
  kill $srv 2>/dev/null || true
  expect "firstPaint resets the dark loading ground before load completes" 'reason=first-paint'
  if grep -qF 'reason=load-end' "$log"; then bad "waited for load-end instead of first-paint"; else ok "did not wait for load-end"; fi
}

run_25() {
  echo "run 25: downloads across Personal, Work, and Private (including in-flight when Private ends) keep distinct IDs and never leak"
  rm -rf "$home"
  dl="$PWD/target/check-downloads-25"; rm -rf "$dl"; mkdir -p "$dl"
  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
  python3 -IB -c '
import http.server, socketserver, sys, time
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.endswith(".zip"):
            name = self.path.lstrip("/")
            body = b"PK\x05\x06" + b"\x00" * 18
            if name.startswith("slow-"):
                chunk = b"0" * 1024
                self.send_response(200)
                self.send_header("Content-Type", "application/zip")
                self.send_header("Content-Disposition", f"attachment; filename=\"{name}\"")
                self.send_header("Content-Length", str(len(chunk) * 6))
                self.end_headers()
                for _ in range(6):
                    try:
                        self.wfile.write(chunk); self.wfile.flush()
                    except OSError:
                        return
                    time.sleep(0.35)
                return
            self.send_response(200)
            self.send_header("Content-Type", "application/zip")
            self.send_header("Content-Disposition", f"attachment; filename=\"{name}\"")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        body = b"<!doctype html><title>DL</title>ok"
        self.send_response(200); self.send_header("Content-Type", "text/html"); self.send_header("Content-Length", str(len(body))); self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a): pass
class S(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True
    allow_reuse_address = True
S(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
' "$port" >/dev/null 2>&1 &
  srv=$!; disown $srv
  for _ in $(seq 1 30); do curl -s -o /dev/null "http://127.0.0.1:$port/" && break; sleep 0.1; done
  LOINTAIN_DOWNLOADS="$dl" LOINTAIN_EXTENSIONS="" LOINTAIN_DEBUG=1 launch 26 \
    "wait-loaded,then:go=http://127.0.0.1:$port/personal.zip,wait-download-done,+0.2:space=Work,+0.3:open=http://127.0.0.1:$port/,wait-loaded,then:go=http://127.0.0.1:$port/work.zip,wait-download-done,+0.2:key=cmd+shift+n,+0.3:open=http://127.0.0.1:$port/,wait-loaded,then:go=http://127.0.0.1:$port/slow-secret.zip,+0.5:key=cmd+w,+2.5:downloads,+0.2:quit" \
    "http://127.0.0.1:$port/"
  kill $srv 2>/dev/null || true
  rm -rf "$dl"
  expect "Personal download stays in normal Downloads list" 'download "personal.zip"'
  expect "Work download stays in normal Downloads list (not overwritten)" 'download "work.zip"'
  expect "slow private download ran in private scope" 'private=true'
  if grep -qF '[poke] download "slow-secret.zip"' "$log"; then bad "in-flight private download leaked into normal Downloads list after end_private"; else ok "in-flight private download never appears in normal Downloads list"; fi
  if grep -qF 'lointain: download started: slow-secret.zip' "$log"; then bad "in-flight private download logged as normal download"; else ok "in-flight private download never logged as normal"; fi
  n_ids=$(grep -E '^\[download\] start id=[0-9]+ ' "$log" | sed -E 's/^\[download\] start id=([0-9]+) .*/\1/' | sort -u | wc -l | tr -d ' ')
  if [ "$n_ids" -ge 3 ]; then ok "all three profiles got distinct engine download IDs ($n_ids)"; else bad "expected 3 distinct download IDs across Personal, Work, and Private, got $n_ids"; fi
}

# Longest first, so the slow runs do not start last.
order="18 19 20 21 22 17 16 15 13 14 6 8 11 7 12 10 1 5 2 4 3 9 23 24 25"
jobs=${LOINTAIN_CHECK_JOBS:-4}
# CLI args or LOINTAIN_CHECK_ONLY="17 18": those runs alone, while working on what they check.
if [ -n "$cli_only" ]; then
  order="$cli_only"
elif [ -n "${LOINTAIN_CHECK_ONLY:-}" ]; then
  order="$LOINTAIN_CHECK_ONLY"
fi
n_checks=$(wc -w <<<"$order" | tr -d ' ')
started=$(date +%s)
rm -rf "$out"; mkdir -p "$out"
pids=()
# On exit (a kill, a timeout): stop each run first, so it cannot make its next launch, then its
# app, then wait for both before letting go of the lock.
stop_runs() {
  local p
  for p in ${pids[@]+"${pids[@]}"}; do kill "$p" 2>/dev/null; done
  for p in ${pids[@]+"${pids[@]}"}; do pkill -P "$p" 2>/dev/null; done
  for p in $(cat "$out/apps" 2>/dev/null); do
    case "$(ps -p "$p" -o command= 2>/dev/null)" in *Lointain.app/Contents/MacOS/lointain*) kill "$p" 2>/dev/null ;; esac
  done
  for p in ${pids[@]+"${pids[@]}"} $(cat "$out/apps" 2>/dev/null); do
    for _ in 1 2 3 4 5 6 7 8 9 10; do kill -0 "$p" 2>/dev/null || break; sleep 0.3; done
  done
}
trap 'stop_runs; rm -rf "$lock"' EXIT
trap 'exit 143' TERM INT
running() { local n=0 p; for p in ${pids[@]+"${pids[@]}"}; do kill -0 "$p" 2>/dev/null && n=$((n + 1)); done; echo $n; }
# The sites the runs visit are our own pages on this Mac.
source scripts/test-sites.sh
echo "$n_checks check(s), $jobs at a time; each prints its report when all are done"
exec 3>&2
for n in $order; do
  while [ "$(running)" -ge "$jobs" ]; do sleep 0.1; done
  # $id, not $n, names the run inside: a run's own checks may use n.
  ( t0=$(date +%s); id=$n; home="$out/home-$n"; log="$out/live-$n.log"; runs=0; fails=0; "run_$id"; echo "$runs" >"$out/$id.done"; echo "  run $id done ($(( $(date +%s) - t0 ))s)" >&3 ) >"$out/$n.out" 2>&1 &
  pids+=($!); echo $! >>"$lock/pids"
done
wait ${pids[@]+"${pids[@]}"}
runs=0
for n in $(tr " " "\n" <<<"$order" | sort -n); do
  cat "$out/$n.out"
  if [ -f "$out/$n.done" ]; then runs=$((runs + $(cat "$out/$n.done")))
  else echo "  FAIL  run $n ended before its last check"; fi
done
fails=$(cat "$out"/[0-9]*.out | grep -c '^  FAIL')
for n in $(tr " " "\n" <<<"$order" | sort -n); do [ -f "$out/$n.done" ] || fails=$((fails + 1)); done

elapsed=$(( $(date +%s) - started ))
echo
if [ "$fails" -eq 0 ]; then echo "all live checks passed ($n_checks checks, $runs launches, ${elapsed}s, no focus taken, no window shown)"; else echo "$fails live check(s) failed (${elapsed}s)"; exit 1; fi
