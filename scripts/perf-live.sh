#!/usr/bin/env bash
# The perf check against the real app: the same trackpad-like scroll as scripts/perf-audit.sh,
# but with the whole browser UI (Rune) running on the main thread beside Chromium, as a person
# sees it. TAKES FOCUS for about 15 seconds: needs LOINTAIN_E2E=1 (see AGENTS.md), muted.
# Prints the page's report (frame gaps, uneven scroll frames) and the main thread's stalls.
# Usage: LOINTAIN_E2E=1 scripts/perf-live.sh [secs] [query]
#   query: added to the page's address, e.g. "?yt=aqz-KE-bpKQ" plays that YouTube video (muted)
#   above the grid (needs the network).
set -uo pipefail
cd "$(dirname "$0")/.."
secs=${1:-6}
query=${2:-}
port=47184
[ -x dist/Lointain.app/Contents/MacOS/lointain ] || { echo "build first: scripts/bundle.sh" >&2; exit 2; }
if pgrep -f "Lointain.app/Contents/MacOS/lointain$" >/dev/null; then
  echo "not measured: a Lointain is running (maybe yours); quit it first, this check would close it" >&2; exit 2
fi
if python3 -I scripts/screen-locked.py; then
  echo "not measured: the screen is locked; unlock it and run again" >&2; exit 2
fi
if curl -s -o /dev/null "http://127.0.0.1:$port/"; then
  echo "port $port is taken (an audit running?); wait for it to finish" >&2; exit 2
fi
mkdir -p target
python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$PWD/crates/app/tests/pages" >/dev/null 2>&1 &
server=$!
trap 'kill $server 2>/dev/null' EXIT
for _ in $(seq 1 50); do curl -s -o /dev/null "http://127.0.0.1:$port/bench.html" && break; sleep 0.1; done
home=$(cd "$(mktemp -d)" && pwd -P)
wait=${LOINTAIN_PERF_WAIT:-5}
end=$(python3 -c "print(int($wait + $secs + 3))")
LOINTAIN_PERF=1 LOINTAIN_FRESH=1 LOINTAIN_HOME="$home" LOINTAIN_EXTENSIONS="" \
  LOINTAIN_POKE="$wait:scroll=$secs,$end:quit" scripts/live.sh "http://127.0.0.1:$port/bench.html$query" >/dev/null || exit 2
for _ in $(seq 1 $((end + 15))); do pgrep -f "Lointain.app/Contents/MacOS/lointain$" >/dev/null || break; sleep 1; done
pkill -f "Lointain.app/Contents/MacOS/lointain$" 2>/dev/null
case "$home" in /*/*) rm -rf -- "$home" ;; esac
grep '^perf:' target/live.log
