#!/usr/bin/env bash
# Launches the bundled app against a scratch config folder, muted, in the foreground, and
# prints its pid. For checks and screenshots; never touches your real config.
# Usage: scripts/live.sh [url]
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/e2e-guard.sh
home=${LOINTAIN_HOME:-$PWD/target/live-home}
mkdir -p "$home"
# Only this checkout's bundled app (run with no arguments), never an installed /Applications/Lointain.app
# or a hidden `--check-trace`/`--record-trace` run. Only wait if a prior copy was actually running.
bin="$PWD/dist/Lointain.app/Contents/MacOS/lointain"
old_pids=$(pgrep -f "^$bin$" 2>/dev/null || true)
if [ -n "$old_pids" ]; then
  kill $old_pids 2>/dev/null || true
  for _ in $(seq 1 20); do
    pgrep -f "^$bin$" >/dev/null 2>&1 || break
    sleep 0.1
  done
  pkill -9 -f "^$bin$" 2>/dev/null || true
fi
LOINTAIN_HOME="$home" LOINTAIN_MUTE=1 LOINTAIN_MOCK_KEYCHAIN=1 LOINTAIN_DEBUG=${LOINTAIN_DEBUG:-} LOINTAIN_POKE=${LOINTAIN_POKE:-} LOINTAIN_OPEN="${1:-}" nohup "$bin" > target/live.log 2>&1 &
echo $!
