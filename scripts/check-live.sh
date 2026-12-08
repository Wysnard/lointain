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
#  10. find in page counts matches, steps to the next, reports none, and clears on close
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
runs=0
quit() { runs=$((runs + 1)); cp "$log" "target/check-run-$runs.log" 2>/dev/null; osascript -e 'tell application "Lointain" to quit' >/dev/null 2>&1; sleep 3; pkill -f "Lointain.app/Contents/MacOS/lointain" 2>/dev/null; sleep 1; }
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
if [ -n "$ms" ] && awk "BEGIN{exit !($ms < 100)}"; then ok "key to the bar's first UI turn ${ms} ms (< 100)"; else bad "key to the bar's first UI turn '${ms}' ms"; fi
expect "extension content script ran" 'EXTENSION-MARKER:present'
n=$(grep -c 'active title=' "$log"); last=$(grep 'active title=' "$log" | tail -1)
case "$last" in *'Arc_(web_browser)'*) ok "navigate then back";; *) bad "navigate then back: $last";; esac
quit

echo "run 1e: an extension's popup opens from the bar"
LOINTAIN_EXTENSIONS="$ext" launch 11 "3:keep-bar,5:bar,5.2:type=lointain hello,5.4:dump,5.6:enter,8:title-from=document.body.innerText,9:dump" "$wiki"
expect "the bar offers the extension" 'Command — Open Lointain Hello'
expect "its popup page opens in a tab" 'PAGE:Lointain Hello is running.'
quit

echo "run 1f: a sign-in popup is its own window and can report back to the page"
popjs="(function(){var w=window.open('about:blank','signin','width=480,height=560');if(!w)return 'BLOCKED';w.document.write('<title>Sign in</title><script>setTimeout(function(){opener.document.title=\\\"OPENER-GOT-IT\\\"},1500);setTimeout(function(){window.close()},3500)<\\/script>');w.document.close();return 'opened'})()"
pop64=$(printf '%s' "$popjs" | base64 | tr -d '\n')
LOINTAIN_EXTENSIONS="" LOINTAIN_TEST_POPUPS=1 LOINTAIN_DEBUG=1 launch 13 "1:front,6:title-from=eval(atob('$pop64')),7.5:windows,9:dump,12:windows" "$wiki"
expect "the popup opens as a window of the size asked" " 480x560) parent=None"
expect "the page hears back from its popup" 'active title="OPENER-GOT-IT"'
if grep -q 'tabs=2' "$log"; then bad "the popup became a tab"; else ok "no extra tab for the popup"; fi
# After the last window listing, a closed popup is either gone from the list or not visible.
after=$(awk '/\[poke\] windows/{buf=""} {buf=buf"\n"$0} END{print buf}' "$log" | grep '480x560' | grep 'vis=true')
if [ -z "$after" ]; then ok "the popup closed itself"; else bad "popup still shown: $after"; fi
quit

echo "run 1g: a tab you leave goes to the background, and its prompts wait for it"
b64() { printf '%s' "$1" | base64 | tr -d '\n'; }
start=$(b64 "(function(){window.__t=[];window.__v=[];document.addEventListener('visibilitychange',function(){__v.push(document.visibilityState)});function f(){__t.push(performance.now());if(__t.length>5000)__t.shift();requestAnimationFrame(f)}requestAnimationFrame(f);setTimeout(function(){Notification.requestPermission()},3000);return 'started'})()")
report=$(b64 "(function(){var now=performance.now();var n=__t.filter(function(x){return x>now-5000&&x<now-1000}).length;return 'FRAMES:'+n+' VIS:'+__v.join('/')})()")
rm -rf "$home"
LOINTAIN_EXTENSIONS="" LOINTAIN_DEBUG=1 launch 17 "1:front,6:title-from=eval(atob('$start')),7:bar,7.2:type=en.wikipedia.org/wiki/Horizon,7.4:enter,12:windows,14:next-tab,14.2:title-from=eval(atob('$report')),15.5:dump" "https://www.gnu.org/"
expect "a tab you left draws no frames and says hidden" 'title="PAGE:FRAMES:0 VIS:hidden/visible"'
if grep '^\[win \].*wants to.*vis=true' "$log" | grep -q .; then bad "a hidden tab's prompt showed over another tab"; else ok "a hidden tab's prompt waits for its tab"; fi
quit

echo "run 1h: the lock follows Chromium, the address follows the page, a crash is marked"
rm -rf "$home"
LOINTAIN_EXTENSIONS="" LOINTAIN_DEBUG=1 launch 30 "6:dump,7:go=http://http.badssl.com/,13:dump,14:go=https://expired.badssl.com/,20:dump,21:go=chrome://crash,26:dump" "$wiki"
expect "a valid https page gets the lock" 'secure=Some(true) pending=None failed=false'
expect "an http page takes its address" 'url=http://http.badssl.com/'
expect "a certificate error gets no lock and is marked" 'url=https://expired.badssl.com/'
if grep -A1 'url=https://expired.badssl.com/' "$log" | grep -q 'secure=Some(false)'; then ok "no lock on a certificate error"; else bad "lock state on a certificate error"; fi
expect "a crashed page is marked and said" 'This page stopped working'
quit

echo "run 1b: the page window lands exactly on the card, sidebar shown and collapsed"
LOINTAIN_EXTENSIONS="" launch 12 "8:place=253;9;1058;842,9:page-rect,10:place=9;39;1302;812,11:page-rect" "$wiki"
expect "page on the card, sidebar shown" 'page-rect Some([253.0, 9.0, 1058.0, 842.0])'
expect "page on the card, sidebar collapsed" 'page-rect Some([9.0, 39.0, 1302.0, 812.0])'
quit

echo "run 1c: find in page"
LOINTAIN_EXTENSIONS="" launch 14 "4:keep-bar,7:find,7.3:type=browser,8.5:dump,9:find-next,9.8:dump,10:type=zqxjv,11:dump,11.5:esc,12.5:dump" "$wiki"
if grep -q 'searched="browser" found=Some(Found { count: [1-9]' "$log"; then ok "finds matches on the page"; else bad "no matches for 'browser'"; fi
expect "next match" 'count: '"$(grep -o 'searched="browser" found=Some(Found { count: [0-9]*' "$log" | head -1 | grep -o '[0-9]*$')"', active: 1'
expect "no matches reported" 'searched="zqxjv" found=Some(Found { count: 0'
last=$(grep 'find mode=' "$log" | tail -1)
case "$last" in *'searched="zqxjv" found=None'*) ok "closing clears the highlights";; *) bad "after close: $last";; esac
quit

echo "run 1d: ⌘T holds while the app starts and while a page loads"
LOINTAIN_EXTENSIONS="" launch 13 "1:front,2:bar,2.3:type=exa,4.5:dump,5:esc,7:front,7.2:go=https://en.wikipedia.org/wiki/Chromium_(web_browser),7.35:bar,7.6:type=chr,10.5:dump,11:esc" "$wiki"
if grep -qF 'bar open=true query="exa"' "$log"; then ok "bar stays open during launch"
elif grep -qF 'settle app_active=false -> close' "$log"; then echo "  skip  bar stays open during launch (another app took focus, so closing was right; rerun with the machine idle)"
else bad "bar stays open during launch"; fi
if grep -qF 'bar open=true query="chr"' "$log"; then ok "bar stays open during a page load"
elif [ "$(grep -c 'settle app_active=false -> close' "$log")" -ge 2 ]; then echo "  skip  bar stays open during a page load (another app took focus, so closing was right; rerun with the machine idle)"
else bad "bar stays open during a page load"; fi
quit

echo "run 2: control, no extension"
rm -rf "$home"
LOINTAIN_EXTENSIONS="" launch 12 "9:probe,10:dump" "$wiki"
expect "no extension, no marker" 'EXTENSION-MARKER:absent'
if grep -qF 'EXTENSION-MARKER:present' "$log"; then bad "marker present without extension"; fi
quit

echo "run 3: new tab from the bar, then quit"
rm -rf "$home"
launch 12 "5:bar,5.3:type=news.ycombinator.com,5.6:enter,8:dump,8.5:bar,8.8:type=theme moss,9.2:dump,9.5:enter,10.5:dump" "$wiki"
expect "typed domain opens a new tab" 'tabs=2 active='
expect "themes are listed by name" 'Command — Theme: Moss'
expect "picking a theme applies it" 'theme="Moss" config.theme="moss"'
if grep -q '^theme = "moss"' "$home/config.toml"; then ok "the choice is saved in config.toml"; else bad "config.toml theme line: $(grep '^theme' "$home/config.toml")"; fi
quit

echo "run 4: relaunch restores the tabs"
launch 10 "8:dump"
expect "both tabs restored" 'tabs=2 active='
expect "the active tab comes back" 'active title="Hacker News"'
expect "the other restored tab is in the bar" 'Tab — Arc (web browser) - Wikipedia'
expect "the theme is still Moss after a restart" 'theme="Moss" config.theme="moss"'

echo "run 4b: a broken theme keeps the last good one"
sed -i '' 's/^theme = "[a-z-]*"/theme = "my-theme"/' "$home/config.toml"; sleep 2
sed -i '' 's/^accent = "#7FD1B9"/accent = "pinkish"/' "$home/themes/my-theme.toml"; sleep 2
last=$(grep 'files reloaded' "$log" | tail -1)
case "$last" in *'"My theme" accent #7FD1B9'*) ok "theme kept after a typo";; *) bad "theme after typo: $last";; esac
sed -i '' 's/^accent = "pinkish"/accent = "#7FD1B9"/' "$home/themes/my-theme.toml"; sleep 2
sed -i '' 's/^theme = "my-theme"/theme = [/' "$home/config.toml"; sleep 2
last=$(grep 'files reloaded' "$log" | tail -1)
case "$last" in *'"My theme"'*) ok "theme kept after a config.toml typo";; *) bad "theme after config typo: $last";; esac
quit

echo
if [ "$fails" -eq 0 ]; then echo "all live checks passed"; else echo "$fails live check(s) failed"; exit 1; fi
