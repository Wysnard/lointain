#!/usr/bin/env bash
# Runs the real app (bundled, muted, scratch profile) through the main flow and checks each
# step from its log. No screenshots needed, so it works with the display asleep.
#   1. a live page loads in the frame and gets its title
#   2. the command bar opens (key to first frame timed), finds the tab, and keeps a search row
#   3. Enter on a typed domain opens it as a new tab
#   4. navigate, then back
#   5. the test extension's content script runs (marker present) ...
#   6. ... and with no extension the marker is absent (control)
#   7. tabs come back after quit and relaunch
#   8. a broken theme file keeps the last good theme
#   9. the page window lands exactly on the card, with the sidebar shown and collapsed
# Usage: scripts/bundle.sh && scripts/check-live.sh
set -uo pipefail
cd "$(dirname "$0")/.."
home="$PWD/target/check-home"
log=target/live.log
ext="$PWD/defaults/extensions/lointain-hello"
fails=0
ok() { echo "  ok    $1"; }
bad() { echo "  FAIL  $1"; fails=$((fails + 1)); }
expect() { if grep -qF -- "$2" "$log"; then ok "$1"; else bad "$1 (no \"$2\" in log)"; fi; }
quit() { osascript -e 'tell application "Lointain" to quit' >/dev/null 2>&1; sleep 3; pkill -f "Lointain.app/Contents/MacOS/lointain" 2>/dev/null; sleep 1; }
launch() { # seconds poke [url]
  LOINTAIN_HOME="$home" LOINTAIN_POKE="$2" scripts/live.sh "${3:-}" >/dev/null
  sleep "$1"
}

[ -x dist/Lointain.app/Contents/MacOS/lointain ] || { echo "build first: scripts/bundle.sh"; exit 2; }
wiki="https://en.wikipedia.org/wiki/Arc_(web_browser)"

echo "run 1: page, bar, extension"
rm -rf "$home"
LOINTAIN_EXTENSIONS="$ext" launch 16 "4:keep-bar,7:bar,7.3:type=arc,7.6:dump,8:esc,9:probe,10:dump,11:go=https://en.wikipedia.org/wiki/Chromium_(web_browser),14:back,15.5:dump" "$wiki"
expect "page title arrives" 'Tab — Arc (web browser) - Wikipedia'
expect "bar opens" 'bar open=true query="arc"'
expect "search row kept beside a strong match" 'Search — arc'
ms=$(grep -o 'first_frame_ms=Some([0-9.]*' "$log" | head -1 | grep -o '[0-9.]*$')
if [ -n "$ms" ] && awk "BEGIN{exit !($ms < 100)}"; then ok "bar first frame ${ms} ms (< 100)"; else bad "bar first frame '${ms}' ms"; fi
expect "extension content script ran" 'EXTENSION-MARKER:present'
n=$(grep -c 'active title=' "$log"); last=$(grep 'active title=' "$log" | tail -1)
case "$last" in *'Arc_(web_browser)'*) ok "navigate then back";; *) bad "navigate then back: $last";; esac
quit

echo "run 1b: the page window lands exactly on the card, sidebar shown and collapsed"
LOINTAIN_EXTENSIONS="" launch 12 "8:place=253;9;1058;842,9:page-rect,10:place=9;39;1302;812,11:page-rect" "$wiki"
expect "page on the card, sidebar shown" 'page-rect Some([253.0, 9.0, 1058.0, 842.0])'
expect "page on the card, sidebar collapsed" 'page-rect Some([9.0, 39.0, 1302.0, 812.0])'
quit

echo "run 2: control, no extension"
rm -rf "$home"
LOINTAIN_EXTENSIONS="" launch 12 "9:probe,10:dump" "$wiki"
expect "no extension, no marker" 'EXTENSION-MARKER:absent'
if grep -qF 'EXTENSION-MARKER:present' "$log"; then bad "marker present without extension"; fi
quit

echo "run 3: new tab from the bar, then quit"
rm -rf "$home"
launch 10 "5:bar,5.3:type=news.ycombinator.com,5.6:enter,8:dump" "$wiki"
expect "typed domain opens a new tab" 'tabs=2 active='
quit

echo "run 4: relaunch restores the tabs"
launch 10 "8:dump"
expect "both tabs restored" 'tabs=2 active='
expect "restored tab listed" 'Tab — Hacker News'

echo "run 4b: a broken theme keeps the last good one"
sed -i '' 's/^theme = "dusk"/theme = "my-theme"/' "$home/config.toml"; sleep 2
sed -i '' 's/^accent = "#7FD1B9"/accent = "pinkish"/' "$home/themes/my-theme.toml"; sleep 2
last=$(grep 'files reloaded' "$log" | tail -1)
case "$last" in *'"My theme" accent #7FD1B9'*) ok "theme kept after a typo";; *) bad "theme after typo: $last";; esac
quit

echo
if [ "$fails" -eq 0 ]; then echo "all live checks passed"; else echo "$fails live check(s) failed"; exit 1; fi
