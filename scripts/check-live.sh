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
#  11. an extension's popup opens over the page, knows its tab, follows the page, closes
#  12. keys.toml rebinds live: a real ⌘S reaches the page once freed, and a typo keeps the last good keys
#  13. a download shows in the sidebar and lands whole, with no Chromium bubble
#  14. the window's place comes back after a relaunch, and onto a screen that exists
# Usage: scripts/bundle.sh && scripts/check-live.sh
set -uo pipefail
cd "$(dirname "$0")/.."
source scripts/e2e-guard.sh
export LOINTAIN_E2E=1  # passed on to scripts/live.sh
home="$PWD/target/check-home"
log=target/live.log
ext="$PWD/defaults/extensions/lointain-hello"
fails=0
ok() { echo "  ok    $1"; }
bad() { echo "  FAIL  $1"; fails=$((fails + 1)); }
expect() { if grep -qF -- "$2" "$log"; then ok "$1"; else bad "$1 (no \"$2\" in log)"; fi; }
runs=0
quit() { runs=$((runs + 1)); cp "$log" "target/check-run-$runs.log" 2>/dev/null; osascript -e 'tell application "Lointain" to quit' >/dev/null 2>&1; sleep 3; pkill -f "Lointain.app/Contents/MacOS/lointain$" 2>/dev/null; sleep 1; }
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

echo "run 1e: an extension's popup opens over the page and knows the page"
rm -rf "$home"
LOINTAIN_EXTENSIONS="$ext" LOINTAIN_DEBUG=1 launch 20 "3:keep-bar,5:bar,5.2:type=lointain hello,5.4:dump,5.6:enter,8:popup-place,8.3:title-from=document.documentElement.dataset.lointainPopupSaw,8.5:dump,9:sidebar,10.5:popup-place,11:popup,11.5:popup-place,12.5:popup,14:click-page,15:popup-place" "https://www.gnu.org/"
expect "the bar offers the extension" 'Command — Open Lointain Hello'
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
expect "clicking the extension again closes it" 'popup-place None'
expect "a click on the page closes it" '[popover] click in window'
n=$(grep -c 'popup-place None' "$log"); if [ "$n" -ge 2 ]; then ok "closed after the click"; else bad "still open after a click on the page"; fi
quit

echo "run 1i: keys.toml rebinds live: a real ⌘S into the page, before and after freeing it, and a typo keeps the last good keys"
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

echo "run 1j: a download shows in the sidebar, lands in the folder, and Chromium's bubble stays shut"
port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
python3 -I "$PWD/scripts/download-server.py" "$port" >/dev/null 2>&1 &
srv=$!; disown $srv
dl="$PWD/target/check-downloads"; rm -rf "$dl"; mkdir -p "$dl"
LOINTAIN_DOWNLOADS="$dl" LOINTAIN_EXTENSIONS="" LOINTAIN_DEBUG=1 launch 12 "4:go=http://127.0.0.1:$port/file.zip,5.5:downloads,10:downloads,10.5:windows=dl" "http://127.0.0.1:$port/"
kill $srv 2>/dev/null
expect "the download starts in the sidebar" 'download "Quarterly report.zip"'
if grep -q 'download "Quarterly report.zip".* Going' "$log"; then ok "progress shows while it runs"; else bad "no running state seen"; fi
expect "it finishes" '6000000/6000000 Done'
if [ "$(stat -f %z "$dl/Quarterly report.zip" 2>/dev/null)" = 6000000 ]; then ok "the file is in the folder, whole"; else bad "file: $(ls -la "$dl")"; fi
if grep '^\[win dl\]' "$log" | grep 'Download' | grep 'vis=true' | grep -qv 'alpha=0.00'; then bad "Chromium's download bubble is showing"; else ok "no Chromium download bubble"; fi
quit

echo "run 1k: the window comes back where it was, and onto a screen that exists"
rm -rf "$home"
LOINTAIN_EXTENSIONS="" launch 8 "3:frame=140;120;1100;720,6:frame"
expect "the place is saved" 'window place saved [140.0, 120.0, 1100.0, 720.0]'
quit
LOINTAIN_EXTENSIONS="" launch 6 "4:frame"
expect "relaunch puts it back" 'window placed [140.0, 120.0, 1100.0, 720.0]'
quit
echo '{"x":-6000,"y":200,"width":1400,"height":900}' > "$home/window.json"
LOINTAIN_EXTENSIONS="" launch 6 "4:frame"
f=$(grep -o 'window placed \[[-0-9.]*, [-0-9.]*, [0-9.]*, [0-9.]*\]' "$log" | head -1)
s=$(grep -o 'screens \[\[[-0-9.]*, [-0-9.]*, [0-9.]*, [0-9.]*\]' "$log" | head -1)
if [ -n "$f" ] && echo "$f $s" | awk -F'[][, ]+' '{ x=$3; y=$4; w=$5; h=$6; sx=$8; sy=$9; sw=$10; sh=$11; exit !(x>=sx && y>=sy && x+w<=sx+sw && y+h<=sy+sh) }'; then ok "a place on a missing display comes back on screen: $f"; else bad "off-screen place: $f within $s"; fi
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
