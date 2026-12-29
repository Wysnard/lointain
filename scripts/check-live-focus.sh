#!/usr/bin/env bash
# The live checks that need the app to be the active app, so they TAKE FOCUS (about 45 s): only
# what real focus and real keys can show. Everything else live runs in the background, with no
# focus taken: scripts/check-live.sh.
#   1. keys.toml rebinds live: a real ⌘S reaches the page once freed, and a typo keeps the last good keys
#   2. the command bar opens fast (key to first UI turn), and holds while the app starts and
#      while a page loads (it closes only when another app takes focus)
#   3. split view: a click in the other page gives it the keys
#   4. swiping between Spaces on the sidebar keeps working while pages take the keys (it moves
#      the cursor over the sidebar once)
#   5. HTML5 video fullscreen + Escape keeps Lointain in macOS Full Screen and preserves all three
#      top-left traffic light buttons (both fullscreen and windowed)
#   6. page-first keys in a page that really has the keyboard: ⌃W in a text field lets go of
#      nothing, on a page that leaves it the folder goes (break-live 57 and 58 have every other case)
#   7. ⌥⌘S pressed in a page that has the keyboard: the sidebar's row gets the letters and the page
#      none, Escape gives the page its keys back, and so does a click in it
#   8. ⌘2 pressed in the open bar runs its second row, not tab 2
#   9. in macOS Full Screen, the pointer at the screen's top edge brings the menu bar and never the
#      strip with macOS's own three buttons, and they are back in the window after it (moves the cursor
#      and leaves it on the window; "seen" is the flag Lointain set, so look at the screen once too)
#  10. the agent's card in its own window: a real press on the pill puts real letters in its field, a
#      real press on the page takes the keys and leaves it open, the hand drags it, and it is there
#      after a restart (moves the cursor)
#  11. a click on a tab gives its page the keys, and the row under the still pointer stays lit (moves
#      the cursor)
#  12. the bar opened and closed again and again ends open, over the page, with the keys
#  13. in macOS Full Screen the bar's window covers the whole browser window
# Needs LOINTAIN_E2E=1 from an agent's shell (see AGENTS.md). Stops a running Lointain first.
# Usage: scripts/bundle.sh && LOINTAIN_E2E=1 scripts/check-live-focus.sh [run ...]   (e.g. 7 8)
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
only=" $* "
want() { [ "$only" = "  " ] || case "$only" in *" $1 "*) ;; *) false;; esac; }
runs=0
quit() { runs=$((runs + 1)); cp "$log" "target/check-focus-run-$runs.log" 2>/dev/null; osascript -e "tell application \"$PWD/dist/Lointain.app\" to quit" >/dev/null 2>&1; sleep 3; pkill -f "^$PWD/dist/Lointain.app/Contents/MacOS/lointain$" 2>/dev/null; sleep 1; }
# Starts the app on a plan and returns once the plan's own clock has passed SECONDS. That clock
# starts with the app's first frame, seconds after the launch on a busy Mac: a sleep counted from
# the launch read the log, and quit the app, before the last steps had run.
launch() { # seconds poke [url]
  local pid
  pid=$(LOINTAIN_HOME="$home" LOINTAIN_POKE="$2,$1:plan-end" scripts/live.sh "${3:-}")
  for _ in $(seq 1 $((($1 + 30) * 5))); do
    grep -qxF '[poke] plan-end' "$log" 2>/dev/null && return
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.2
  done
  [ -n "${ENDS_ITSELF:-}" ] || bad "the plan did not reach its end: the checks below read a log cut short"
}

[ -x dist/Lointain.app/Contents/MacOS/lointain ] || { echo "build first: scripts/bundle.sh"; exit 2; }
source scripts/test-sites.sh  # the sites below are our own pages on this Mac
fs_url="file://$PWD/crates/app/tests/pages/fullscreen.html"
keys_url="file://$PWD/crates/app/tests/pages/keys.html"
wiki="https://en.wikipedia.org/wiki/Arc_(web_browser)"

if want 1; then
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
fi

if want 2; then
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
fi

if want 3; then
echo "run 3: split view: a real click in the other page gives it the keys, and a real key goes there"
rm -rf "$home"
LOINTAIN_EXTENSIONS="" launch 12 "1:front,4:split-open=https://www.gnu.org/,8:split?,8.5:click-partner,9.5:split?,10:focus?" "$wiki"
expect "the new page has the keys at first" 'split axis=Row a=3 Some([252.0, 8.0, 524.0, 844.0]) b=4 Some([788.0, 8.0, 524.0, 844.0]) active=Some(4)'
expect "a click on the left page moves the keys there" 'split axis=Row a=3 Some([252.0, 8.0, 524.0, 844.0]) b=4 Some([788.0, 8.0, 524.0, 844.0]) active=Some(3)'
expect "its window is key" 'focus tab=Some(3) page_is_key=true'
quit
fi

if want 4; then
echo "run 4: swiping between Spaces on the sidebar, again and again, without the pointer moving, while the page takes the keys"
rm -rf "$home"
LOINTAIN_EXTENSIONS="" launch 12 "1:front,3:open=about:blank,3.8:point-real,4:point,5:swipe=-9,6.2:space?,6.6:swipe=9,7.8:space?,8.2:swipe=-9,9.4:space?,9.6:swipe=9,10.8:space?"
expect "the page had the keys when the swipe landed on it" 'space Personal dx=0 key_page=true'
if [ "$(grep -c '\[poke\] space Work' "$log")" -eq 2 ] && [ "$(grep -c '\[poke\] space Personal' "$log")" -eq 2 ]; then ok "every swipe switched (Work, Personal, Work, Personal)"
else bad "every swipe switched (got: $(grep '\[poke\] space ' "$log" | awk '{print $3}' | tr '\n' ' '))"; fi
quit
fi

if want 5; then
echo "run 5: HTML5 fullscreen + Escape keeps Lointain in macOS Full Screen and preserves all three traffic lights"
rm -rf "$home"
LOINTAIN_EXTENSIONS="" launch 22 "1:front,3.5:toggle-fs,5.5:fs?,6:click-page,7.5:fs?,8:press=esc,9.5:fs?,10:click-page,11.5:fs?,12:press=esc,13.5:fs?,14:toggle-fs,16:fs?,16.5:click-page,18:fs?,18.5:press=esc,20:fs?" "$fs_url"
if [ "$(grep -c '\[poke\] fs parent_fs=true html_fs=Some(3) ' "$log")" -eq 2 ]; then ok "HTML5 fullscreen entered twice while Lointain stayed in macOS Full Screen"
else bad "HTML5 fullscreen enter in fullscreen parent (got $(grep -c '\[poke\] fs parent_fs=true html_fs=Some(3) ' "$log"))"; fi
if [ "$(grep -c '\[poke\] fs parent_fs=true html_fs=None lights=\[true, true, true\] ' "$log")" -eq 3 ]; then ok "Escape exited only HTML5 fullscreen while Lointain stayed in macOS Full Screen"
else bad "Escape in fullscreen parent"; fi
if [ "$(grep -c '\[poke\] fs parent_fs=false html_fs=Some(3) lights=\[true, true, true\] ' "$log")" -eq 1 ]; then ok "HTML5 fullscreen entered while Lointain was windowed"
else bad "HTML5 fullscreen enter in windowed parent"; fi
if [ "$(grep -c '\[poke\] fs parent_fs=false html_fs=None lights=\[true, true, true\] ' "$log")" -eq 2 ]; then ok "all three traffic light buttons stayed visible after exiting both fullscreens"
else bad "traffic light buttons after fullscreen exit"; fi
quit
fi

if want 6; then
echo "run 6: ⌃W reaches the page first, in a window that is key"
rm -rf "$home"
LOINTAIN_EXTENSIONS="" launch 12 "1:front,3:open=$keys_url?m=input,3.5:folder=Field,5:click-page,5.5:press=ctrl+w,6.2:kept?,6.5:open=$keys_url?m=plain,7:folder=Plain,8.5:click-page,9:hold=ctrl+w,10:focus?,10.2:kept?"
expect "typing in a field, the folder stays" 'folder=Some(("Field", false)) shelf=0'
expect "on a page that leaves the key, one folder goes" 'shelf=1 confirm=false'
quit
fi

if want 7; then
echo "run 7: ⌥⌘S takes the keys from the page to the sidebar and back, and no letter goes astray"
rm -rf "$home"
LOINTAIN_EXTENSIONS="" launch 15 "1:front,3:open=$keys_url?m=plain,4:open=$keys_url?m=input,5.5:click-page,5.8:title-from=again(),6:type-page=ab,7:press=cmd+alt+s,7.6:sidebar-keys?,7.8:press-window=k,8.4:sidebar-keys?,8.6:hold-window=k,9.2:sidebar-keys?,9.4:press-window=esc,9.9:sidebar-keys?,10:press-window=l,10.6:title-from=state(),11:dump,11.2:press=cmd+alt+s,11.8:sidebar-keys?,12:click-page,12.6:sidebar-keys?,12.8:press-window=l,13.4:title-from=state(),13.8:dump"
said() { grep '\[poke\] sidebar-keys row=' "$log" | sed -n "$1p"; }
has() { case "$(said "$2")" in *"$3"*) ok "$1";; *) bad "$1: $(said "$2")";; esac; }
has "the row has the keys, the page does not" 1 'row=Some(Tab(TabId(4))) focused=Some("tab-4") page_is_key=false'
has "K kept the tab" 2 'kept=1'
has "K held down let it go again once" 3 'kept=0'
has "Escape gives the page its keys" 4 'row=None focused=None page_is_key=true'
expect "the page's field has what was typed in it, and the letter after Escape" 'active title="PAGE:input [a press:97 b press:98 l press:108]'
has "⌥⌘S again takes them" 5 'page_is_key=false'
has "a click in the page gives them back" 6 'row=None'
expect "and its letters go to it" 'active title="PAGE:input [a press:97 b press:98 l press:108 l press:108]'
quit
fi

if want 8; then
echo "run 8: a real ⌘2 in the open bar runs its second row, and goes to a tab once the bar is closed"
rm -rf "$home"
LOINTAIN_EXTENSIONS="" launch 14 "1:front,2.5:open=$keys_url?m=plain,3.5:open=$keys_url?m=input,4.5:open=$keys_url?m=textarea,6.5:bar,7.5:press-window=cmd+2,8.5:state?,9:press=cmd+3,10:state?"
# Three tabs, 3 4 5, on the last: the recent rows are 4 then 3, and tab 2 is 4.
actives=$(grep -o 'state space=.* active=Some([0-9]*)' "$log" | grep -o '[0-9]*)$' | tr '\n' ' ')
if [ "$actives" = "3) 5) " ]; then ok "⌘2 ran the second row, not tab 2; ⌘3 then went to tab 3"; else bad "the tabs on screen after ⌘2 and ⌘3: $actives"; fi
quit
fi

if want 9; then
echo "run 9: in macOS Full Screen the top edge brings the menu bar, never macOS's strip with the three buttons"
rm -rf "$home"
edge() { echo "$1:point-at=700;300,$1.1:point-at=700;20,$1.2:point-top=700,$1.3:point-top=702,$1.5:point-top=704,$1.7:point-top=706"; }
ENDS_ITSELF=1 LOINTAIN_EXTENSIONS="" launch 21 "1:front,1.5:fs?,2:toggle-fs,$(edge 4),5.5:fs?,6:strip-back,$(edge 7),8.5:fs?,9:point-at=700;300,9.5:click-ui=69;20,12:fs?,12.3:click-ui=69;20,14.8:fs?,15:click-ui=69;20,17.5:fs?,17.7:click-ui=23;20" "$fs_url"
fs() { grep '\[poke\] fs parent_fs=' "$log" | sed -n "$1p"; }
sees() { case "$(fs "$2")" in *"$3"*) ok "$1";; *) bad "$1: $(fs "$2")";; esac; }
sees "macOS's own buttons are where Lointain draws its own" 1 'strip=(in window [Some([16.0, 13.0, 14.0, 14.0]), Some([39.0, 13.0, 14.0, 14.0]), Some([62.0, 13.0, 14.0, 14.0])])'
sees "the strip comes down with nothing in it" 2 'strip=(down=true seen=false deaf=true'
sees "and is seen once Lointain gives it back, so this check can tell" 3 'strip=(down=true seen=true'
sees "a click on Lointain's green button leaves full screen, and macOS's buttons are back" 4 'parent_fs=false html_fs=None lights=[true, true, true] strip=(in window'
sees "a click on macOS's own green button goes back in, with the strip hidden again" 5 'parent_fs=true html_fs=None lights=[true, true, true] strip=(down=false seen=false deaf=true'
sees "and out again" 6 'parent_fs=false html_fs=None lights=[true, true, true] strip=(in window'
if grep -qxF '[poke] plan-end' "$log"; then bad "a click on macOS's own red button closes the window"; else ok "a click on macOS's own red button closes the window"; fi
quit
fi

if want 10; then
echo "run 10: the agent's card takes real letters, stays open beside the page, goes with the hand and is there after a restart"
rm -rf "$home"
pill() { grep -F '[poke] pill ' "$log" | sed -n "$1p"; }
part() { pill "$1" | sed -E "s/.*$2=(Some\\()?\\[([0-9.]+), ([0-9.]+), ([0-9.]+), ([0-9.]+)\\].*/\\2 \\3 \\4 \\5/"; }
is() { case "$(pill "$2")" in *"$3"*"$4"*) ok "$1";; *) bad "$1: $(pill "$2")";; esac; }
moved() { python3 -I -c 'import sys; a, b = ([float(x) for x in s.split()] for s in sys.argv[1:3]); dx, dy = map(float, sys.argv[3:]); sys.exit(not (abs(b[0]-a[0]-dx) < 3 and abs(b[1]-a[1]-dy) < 3))' "$@" 2>/dev/null; }
mkdir -p target && swiftc -O scripts/real-hand.swift -o target/real-hand || exit 2
# The real pointer on the window as the Nth `pill?` line has it: at X Y in it, and DX DY further.
hand() { # N X Y [DX DY]
  local n=$1; shift
  for _ in $(seq 1 300); do [ -n "$(pill "$n")" ] && break; sleep 0.1; done
  local w; w=$(part "$n" window)
  echo "        hand $n: $(target/real-hand "$(pgrep -f "^$PWD/dist/Lointain.app/Contents/MacOS/lointain$" | head -1)" $(echo "$w" | cut -d' ' -f3-4) "$@")"
}
: > "$log"
(sleep 2; hand 1 60 16; hand 4 60 16 -150 -260; hand 6 60 16 -60 -90) & hands=$!
LOINTAIN_CLAUDE="$PWD/crates/app/tests/fake_claude.py" LOINTAIN_EXTENSIONS="" launch 18 "1:front,3:open=$keys_url?m=input,5:click-page,5.5:ask=log $home/agent.log; sleep 60,7:pill?,8.5:press-window=h,8.7:press-window=i,9.2:pill?,9.5:click-page,10.2:pill?,10.4:focus?,10.6:type-page=ab,11:pill?,13:pill?,13.2:pill-open,13.9:press-window=esc,14.8:pill?,16.5:pill?" "$keys_url?m=plain"
wait $hands
is "it works, without the keys" 1 'shape=Pill' 'keys=false'
is "and takes the mouse" 1 'shape=Pill' 'deaf=false'
is "a press on it opens the card, and what is typed is in its field" 2 'shape=Card' 'keys=true typed="hi"'
is "a press on the page leaves it open" 3 'shape=Card' 'keys=false typed="hi"'
expect "and gives the page the keys" 'page_is_key=true'
is "what is typed then is the page's" 4 'shape=Card' 'typed="hi"'
if moved "$(part 4 window)" "$(part 5 window)" -150 -260; then ok "dragged by its head it goes as far as the hand"; else bad "dragged: $(part 4 window) then $(part 5 window)"; fi
last="$(part 7 window)"
if moved "$(part 6 window)" "$last" -60 -90; then ok "so does the line"; else bad "the line dragged: $(part 6 window) then $last"; fi
quit
LOINTAIN_CLAUDE="$PWD/crates/app/tests/fake_claude.py" LOINTAIN_EXTENSIONS="" launch 8 "1:front,4:ask=log $home/agent.log; sleep 60,7:pill?" ""
if moved "$last" "$(part 1 window)" 0 0; then ok "after a restart it is where it was left"; else bad "after a restart: $last then $(part 1 window)"; fi
quit
fi

if want 11; then
echo "run 11: the row under a still pointer stays lit when its page takes the keys"
rm -rf "$home"
LOINTAIN_EXTENSIONS="" launch 10 "1:front,3:open=$keys_url?m=input,4:open=$keys_url?m=plain,5:point-at=126;260,5.3:point-at=127;261,6:hover?,6.3:click-ui=127;261,7.5:hover?,8.5:hover?" "$keys_url?m=textarea"
row() { grep -F '[poke] hover row=' "$log" | sed -n "$1p"; }
lit=$(row 1 | grep -o 'Some([^ ]*'); second=$(row 2); third=$(row 3)
if [ -n "$lit" ]; then ok "the pointer lights a row ($lit"; else bad "no row under the pointer: $(row 1)"; fi
case "$second" in *"row=$lit page_is_key=true"*) ok "its page has the keys and it is still lit";; *) bad "after the click: $second";; esac
case "$third" in *"row=$lit page_is_key=true"*) ok "and a second later";; *) bad "a second later: $third";; esac
quit
fi

if want 12; then
echo "run 12: the bar opened and closed again and again ends open, over the page, with the keys"
rm -rf "$home"
again=""; for i in 0 1 2 3 4 5; do again="$again,4.${i}0:toggle-bar,4.${i}4:toggle-bar"; done
LOINTAIN_EXTENSIONS="" LOINTAIN_SHOTS="$PWD/target/check-focus-shots" launch 9 "1:front$again,4.65:toggle-bar,5.2:press-window=h,5.4:press-window=i,5.8:overlays?=open,5.9:shot=bar,6:dump,6.5:esc,7:overlays?=shut,7.2:focus?" "$keys_url?m=plain"
expect "it is up, over the page, and takes the mouse" 'overlay open Bar shown=true child=true over=true deaf=false'
expect "what is typed is in it" 'bar open=true query="hi"'
expect "closed, it is gone" 'overlay shut Bar shown=false'
expect "and the page has the keys back" 'page_is_key=true'
quit
fi

if want 13; then
echo "run 13: in macOS Full Screen the bar's window covers the whole browser window"
rm -rf "$home"
LOINTAIN_EXTENSIONS="" launch 14 "1:front,3:toggle-fs,6:fs?,6.5:toggle-bar,7.5:overlays?=full,8:esc,9:toggle-fs,12:toggle-bar,13:overlays?=back" "$keys_url?m=plain"
expect "it is in full screen" 'fs parent_fs=true'
bar() { grep -F "[poke] overlay $1 Bar" "$log" | grep -o 'at=([^)]*)'; }
# A window made at its first size, or pushed under the menu bar, is not at 0,0 or not this wide.
screen=$(swift -e 'import AppKit; for s in NSScreen.screens { print("\(Int(s.frame.width))") }' 2>/dev/null | tr '\n' ' ')
at=$(bar full); wide=$(echo "$at" | sed -E 's/.* ([0-9]+)x.*/\1/')
case "$at" in "at=(0,0 "*) case " $screen" in *" $wide "*) ok "from corner to corner: $at";; *) bad "not as wide as a screen ($screen): $at";; esac;; *) bad "not at the window's corner: $at";; esac
case "$(bar back)" in "at=(0,0 "*) ok "and back in the window: $(bar back)";; *) bad "back in the window: $(bar back)";; esac
quit
fi

echo
if [ "$fails" -eq 0 ]; then echo "all focus checks passed"; else echo "$fails focus check(s) failed"; exit 1; fi
