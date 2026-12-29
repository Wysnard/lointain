#!/usr/bin/env bash
# Checks scripts/session.sh with the real app in the background (no focus, no network, about 20 s):
# two temporary sessions side by side, and a named one that keeps its tabs. Its own scratch
# folders, so it never touches sessions in use.
# Usage: scripts/bundle.sh && scripts/check-session.sh
set -uo pipefail
cd "$(dirname "$0")/.."
[ -x dist/Lointain.app/Contents/MacOS/lointain ] || { echo "build first: scripts/bundle.sh"; exit 2; }
root=$(mktemp -d /tmp/lointain-check-session.XXXXXX); root=$(cd "$root" && pwd -P)
export LOINTAIN_SESSIONS_DIR="$root/named" LOINTAIN_TMP_SESSIONS_DIR="$root/tmp" LOINTAIN_EXTENSIONS=""
S=scripts/session.sh
trap '$S stop --all 2>/dev/null; rm -rf "$root"' EXIT
fail=0
ok() { if eval "$2"; then echo "ok   $1"; else echo "FAIL $1"; fail=1; fi; }
page() { echo "file://$PWD/crates/app/tests/pages/$1.html"; }
has() { $S cli "$1" --json tabs --all 2>/dev/null | grep -q "$2"; }
soon() { for _ in $(seq 1 20); do "$@" && return 0; sleep 0.5; done; return 1; }

a=$($S start); b=$($S start)
ok "two temporary sessions run at once" '[ -n "$a" ] && [ -n "$b" ] && [ "$a" != "$b" ] && [ "$($S list | grep -c running)" = 2 ]'
ok "their folders are private and in the temporary root" '[ "$(stat -f %Lp "$root/tmp/$a")" = 700 ] && [ "$(stat -f %Lp "$root/tmp")" = 700 ]'
$S cli "$a" open "$(page next)" >/dev/null
ok "a tab opened in one is there" 'soon has "$a" next.html'
ok "and not in the other" '! has "$b" next.html'
pid=$(cat "$root/tmp/$a/pid")
$S stop "$a"
ok "stop quits it and deletes a temporary profile" '! kill -0 "$pid" 2>/dev/null && [ ! -e "$root/tmp/$a" ]'
ok "the other one still answers" '$S cli "$b" status >/dev/null'

$S start keep "$(page next)" >/dev/null
ok "a named session opens the page it was given" 'soon has keep next.html'
ok "a second start of it is refused" '! $S start keep 2>/dev/null'
$S stop keep
ok "it took no focus" 'grep -q "background: took_focus=false" "$root/named/keep/app.log"'
ok "a stopped named session keeps its profile" '[ -f "$root/named/keep/home/session.json" ]'
$S start keep >/dev/null
ok "and has its tab again after a restart" 'soon has keep next.html'
echo /another/checkout >"$root/tmp/$b/checkout"
ok "another checkout's session is refused, and --all leaves it" '! $S stop "$b" 2>/dev/null && $S stop --all && kill -0 "$(cat "$root/tmp/$b/pid")"'
pwd -P >"$root/tmp/$b/checkout"
$S rm keep
ok "rm deletes a named one" '[ ! -e "$root/named/keep" ]'
$S stop --all
ok "stop --all leaves nothing" '[ -z "$($S list)" ]'
ok "a name that is a path is refused" '! $S start ../x 2>/dev/null'

# Interactive --test-sites + live poke/inspect + failure signalling (stays alive past start, cleans up on stop).
ts=$($S start --test-sites https://www.gnu.org/)
ts_pid=$(cat "$root/tmp/$ts/test-sites.pid" 2>/dev/null || echo "")
ok "--test-sites starts a watched server" '[ -n "$ts_pid" ] && kill -0 "$ts_pid" 2>/dev/null'
sleep 2
ok "test-sites stays alive after start returns" 'kill -0 "$ts_pid" 2>/dev/null'
ok "live poke wait-loaded and inspect succeed on a served test site" '$S poke "$ts" wait-loaded wait-rect >/dev/null && $S inspect "$ts" >/dev/null'
$S poke "$ts" "open=https://news.ycombinator.com/" "wait-tabs=2" "wait-loaded=news.ycombinator.com" >/dev/null
ok "a second test site opened later loads its real title" '$S poke "$ts" "state?" | grep -qF "title=\"Hacker News\""'
ok "wait-loaded fails on certificate error (expired.badssl.com)" '$S poke "$ts" "open=https://expired.badssl.com/" >/dev/null && ! $S poke "$ts" "wait-loaded@8" 2>/dev/null'
ok "inspect reports FAILED and exits non-zero on certificate error" 'out=$($S inspect "$ts" 2>&1); rc=$?; [ "$rc" -ne 0 ] && printf "%s\n" "$out" | head -3 | grep -q "FAILED:"'
ok "wait-loaded fails on unsafe port (127.0.0.1:1)" '$S poke "$ts" "open=http://127.0.0.1:1/" >/dev/null && ! $S poke "$ts" "wait-loaded@8" 2>/dev/null'
ok "negative wait timeout and bad key are rejected without panicking" '! $S poke "$ts" "wait-popover@-1" 2>/dev/null && ! $S poke "$ts" "key=zzz+q" 2>/dev/null && ! $S poke "$ts" "press-window=€" 2>/dev/null'
$S stop "$ts"
sleep 0.7
ok "test-sites exits after session stop" '! kill -0 "$ts_pid" 2>/dev/null'
exit $fail
