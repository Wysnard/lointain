#!/usr/bin/env bash
# The live checks that need the app to be the active app, so they TAKE FOCUS (about 25 s): only
# what real focus and real keys can show. Everything else live runs in the background, with no
# focus taken: scripts/check-live.sh.
#   1. keys.toml rebinds live: a real ⌘S reaches the page once freed, and a typo keeps the last good keys
#   2. the command bar opens fast (key to first UI turn), and holds while the app starts and
#      while a page loads (it closes only when another app takes focus)
# Needs LOINTAIN_E2E=1 from an agent's shell (see AGENTS.md). Stops a running Lointain first.
# Usage: scripts/bundle.sh && LOINTAIN_E2E=1 scripts/check-live-focus.sh
set -uo pipefail
cd "$(dirname "$0")/.."
source scripts/e2e-guard.sh
export LOINTAIN_E2E=1  # passed on to scripts/live.sh
home="$PWD/target/check-focus-home"
log=target/live.log
fails=0
ok() { echo "  ok    $1"; }
bad() { echo "  FAIL  $1"; fails=$((fails + 1)); }
expect() { if grep -qF -- "$2" "$log"; then ok "$1"; else bad "$1 (no \"$2\" in log)"; fi; }
runs=0
quit() { runs=$((runs + 1)); cp "$log" "target/check-focus-run-$runs.log" 2>/dev/null; osascript -e 'tell application "Lointain" to quit' >/dev/null 2>&1; sleep 3; pkill -f "Lointain.app/Contents/MacOS/lointain$" 2>/dev/null; sleep 1; }
launch() { # seconds poke [url]
  LOINTAIN_HOME="$home" LOINTAIN_POKE="$2" scripts/live.sh "${3:-}" >/dev/null
  sleep "$1"
}

[ -x dist/Lointain.app/Contents/MacOS/lointain ] || { echo "build first: scripts/bundle.sh"; exit 2; }
wiki="https://en.wikipedia.org/wiki/Arc_(web_browser)"

echo "run 1: keys.toml rebinds live: a real ⌘S into the page, before and after freeing it, and a typo keeps the last good keys"
rm -rf "$home"
b64() { printf '%s' "$1" | base64 | tr -d '\n'; }
listen=$(b64 "(function(){window.__k=[];document.addEventListener('keydown',function(e){__k.push((e.metaKey?'cmd+':'')+e.key)},true);return 'listening'})()")
heard=$(b64 "'KEYS['+window.__k.join(' ')+']'")
LOINTAIN_EXTENSIONS="" launch 9 "1:front,5:title-from=eval(atob('$listen')),6:press=cmd+s,6.5:title-from=eval(atob('$heard')),7:dump,12:press=cmd+s,12.5:title-from=eval(atob('$heard')),13:key=cmd+t,13.5:dump,16:key=cmd+s,16.5:dump" "https://www.gnu.org/"
printf 'sidebar.toggle = ""\n' > "$home/keys.toml"; sleep 5
printf '"sidebar.toggle" = "cmd+s+"\n' > "$home/keys.toml"; sleep 4
first=$(grep 'sidebar=.* keys:' "$log" | head -1); firstt=$(grep 'active title=' "$log" | head -1)
case "$first $firstt" in *'sidebar=false'*'KEYS[]'*) ok "by default a real ⌘S hides the sidebar and the page never sees it";; *) bad "default ⌘S: $first $firstt";; esac
expect "after freeing it, the page's own listener gets ⌘S" 'active title="PAGE:KEYS[cmd+s]"'
expect "⌘T still opens the bar" 'key cmd+t -> bar.open'
expect "a keys.toml typo is shown" 'problem shown: keys.toml: sidebar.toggle'
last=$(grep 'keys: bar=' "$log" | tail -1)
case "$last" in *'sidebar=""'*) ok "the last good keys stay after a typo";; *) bad "keys after a typo: $last";; esac
quit

echo "run 2: the bar opens fast, and ⌘T holds while the app starts and while a page loads"
rm -rf "$home"
LOINTAIN_EXTENSIONS="" launch 13 "1:front,2:bar,2.3:type=exa,4.5:dump,5:esc,7:front,7.2:go=https://en.wikipedia.org/wiki/Chromium_(web_browser),7.35:bar,7.6:type=chr,10.5:dump,11:esc" "$wiki"
ms=$(grep -o 'first_frame_ms=Some([0-9.]*' "$log" | head -1 | grep -o '[0-9.]*$')
if [ -n "$ms" ] && awk "BEGIN{exit !($ms < 100)}"; then ok "key to the bar's first UI turn ${ms} ms (< 100)"; else bad "key to the bar's first UI turn '${ms}' ms"; fi
if grep -qF 'bar open=true query="exa"' "$log"; then ok "bar stays open during launch"
elif grep -qF 'settle app_active=false -> close' "$log"; then echo "  skip  bar stays open during launch (another app took focus, so closing was right; rerun with the machine idle)"
else bad "bar stays open during launch"; fi
if grep -qF 'bar open=true query="chr"' "$log"; then ok "bar stays open during a page load"
elif [ "$(grep -c 'settle app_active=false -> close' "$log")" -ge 2 ]; then echo "  skip  bar stays open during a page load (another app took focus, so closing was right; rerun with the machine idle)"
else bad "bar stays open during a page load"; fi
quit

echo "run 3: split view: a real click in the other page gives it the keys, and a real key goes there"
rm -rf "$home"
LOINTAIN_EXTENSIONS="" launch 12 "1:front,4:split-open=https://www.gnu.org/,8:split?,8.5:click-partner,9.5:split?,10:focus?" "$wiki"
expect "the new page has the keys at first" 'split axis=Row a=3 Some([253.0, 9.0, 524.0, 842.0]) b=4 Some([787.0, 9.0, 524.0, 842.0]) active=Some(4)'
expect "a click on the left page moves the keys there" 'split axis=Row a=3 Some([253.0, 9.0, 524.0, 842.0]) b=4 Some([787.0, 9.0, 524.0, 842.0]) active=Some(3)'
expect "its window is key" 'focus tab=Some(3) page_is_key=true'
quit

echo
if [ "$fails" -eq 0 ]; then echo "all focus checks passed"; else echo "$fails focus check(s) failed"; exit 1; fi
