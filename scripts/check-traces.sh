#!/usr/bin/env bash
# The Chromium side of the replay tests: plays each recorded trace's commands into real Chromium
# and checks its events still come back as recorded (a Chromium upgrade that changes them fails
# here, while the replay tests in crates/app/tests/engine_replay/ keep passing).
# Chromium runs hidden, in a process that cannot become the active app: no window, no focus
# taken, so agents may run it. The fixed pages in crates/app/tests/pages are served on
# 127.0.0.1:47183 while it runs, and the sites a trace names are our pages too (scripts/test-sites.sh):
# no network.
# Usage: scripts/check-traces.sh [trace.jsonl ...]   (default: every trace in crates/app/tests/traces)
#        scripts/check-traces.sh --record SCRIPT OUT  (lointain --record-trace, with the pages served)
set -uo pipefail
cd "$(dirname "$0")/.."
bin=dist/Lointain.app/Contents/MacOS/lointain
log=target/check-traces.log
port=47183
closed_port=47184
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
mkdir -p target && : > "$log"
if curl -s -o /dev/null "http://127.0.0.1:$port/"; then
  echo "port $port is taken (another check running?); wait for it to finish" >&2
  exit 2
fi
if curl -s -o /dev/null "http://127.0.0.1:$closed_port/"; then
  echo "port $closed_port is unexpectedly listening (needed closed for failed-load.jsonl)" >&2
  exit 2
fi
python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$PWD/crates/app/tests/pages" >>"$log" 2>&1 &
server=$!
trap 'kill $server 2>/dev/null' EXIT
for _ in $(seq 1 50); do curl -s -o /dev/null "http://127.0.0.1:$port/home.html" && break; sleep 0.1; done

# www.gnu.org in open-page.jsonl and open-page-live.jsonl is our page too, over https (the lock).
source scripts/test-sites.sh

# Profiles left by runs that were killed before they could clean up (a clean run removes its own).
for d in "${TMPDIR:-/tmp}"/lointain-check-*; do
  [ -d "$d" ] || continue
  kill -0 "${d##*-}" 2>/dev/null || rm -rf "$d"
done

# Chromium's own warnings, without the noise every run prints.
show_err() { grep -v -e 'ERROR:mojo' -e 'interface_endpoint_client' "$1" | tail -20 | sed 's/^/    /'; }

if [ "${1:-}" = "--record" ]; then
  [ $# -eq 3 ] || { echo "usage: scripts/check-traces.sh --record SCRIPT OUT"; exit 2; }
  err=$(mktemp); out=$(mktemp)
  "$bin" --record-trace "$2" "$3" >"$out" 2>"$err"; code=$?
  cat "$out"; cat "$err" >>"$log"
  # A run killed before it finished exits 0 too: only a "wrote" line and a trace with steps count.
  if [ $code -eq 0 ] && { ! grep -q "^wrote $3:" "$out" || ! grep -q '"sent"' "$3" 2>/dev/null; }; then
    echo "the recording ended without a result (killed or crashed?); nothing kept" >&2
    rm -f "$3"; code=1
  fi
  [ $code -eq 0 ] || show_err "$err"
  rm -f "$err" "$out"
  exit $code
fi

[ $# -gt 0 ] || set -- crates/app/tests/traces/*.jsonl
# The traces are independent (each run makes its own profile, named by its pid), so they play
# side by side, LOINTAIN_CHECK_JOBS at a time (default 6; 1 plays them one after another).
# Results are read and printed in the order given, as before.
started=$(date +%s)
jobs=${LOINTAIN_CHECK_JOBS:-6}
work=$(mktemp -d)
pids=()
trap 'for p in ${pids[@]+"${pids[@]}"}; do pkill -P "$p" 2>/dev/null; done; kill $server 2>/dev/null; wait $server 2>/dev/null; rm -rf "$work"' EXIT
running() { local n=0 p; for p in ${pids[@]+"${pids[@]}"}; do kill -0 "$p" 2>/dev/null && n=$((n + 1)); done; echo $n; }
i=0
for t in "$@"; do
  i=$((i + 1))
  while [ "$(running)" -ge "$jobs" ]; do sleep 0.05; done
  ( "$bin" --check-trace "$t" >"$work/$i.out" 2>"$work/$i.err"; echo $? >"$work/$i.code" ) &
  pids+=($!)
done
wait ${pids[@]+"${pids[@]}"}
changed=0; unread=0; passed=0
i=0
for t in "$@"; do
  i=$((i + 1))
  err="$work/$i.err"; out="$work/$i.out"
  code=$(cat "$work/$i.code" 2>/dev/null || echo 3)
  cat "$out"; cat "$err" >>"$log"
  # A run killed before it checked anything exits 0 with no output: a pass needs its "ok" line.
  if [ $code -eq 0 ] && ! grep -qF "ok   $t:" "$out"; then code=3; fi
  case $code in
    0) passed=$((passed + 1)) ;;
    1) changed=$((changed + 1)) ;;
    3) unread=$((unread + 1)); echo "no result for $t: the check ended without saying ok (killed or crashed?)" ;;
    *) unread=$((unread + 1)); echo "could not check $t (exit $code):"; show_err "$err" ;;
  esac
done
rm -rf "$work"
elapsed=$(( $(date +%s) - started ))
[ $((passed + changed + unread)) -eq $# ] || { echo "only $((passed + changed + unread)) of $# traces gave a result"; unread=$((unread + 1)); }
[ $unread -eq 0 ] || echo "$unread trace(s) could not be checked: read the lines above (a stale bundle, a trace this build cannot read, a run that was killed)"
[ $changed -eq 0 ] || echo "$changed trace(s) no longer match Chromium: the FAIL lines above name the event that did not come (Chromium's log: $log)"
echo "$passed of $# trace(s) matched Chromium (${elapsed}s, $jobs workers)"
[ $changed -eq 0 ] && [ $unread -eq 0 ]
