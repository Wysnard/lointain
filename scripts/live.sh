#!/usr/bin/env bash
# Launches the bundled app against a scratch config folder, muted, in the background, and
# prints its pid. For checks and screenshots; never touches your real config.
# Usage: scripts/live.sh [url]
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/e2e-guard.sh
home=${LOINTAIN_HOME:-$PWD/target/live-home}
mkdir -p "$home"
# Only this checkout's bundled app (run with no arguments), never an installed /Applications/Lointain.app
# or a hidden `--check-trace`/`--record-trace` run.
bin="$PWD/dist/Lointain.app/Contents/MacOS/lointain"
pkill -f "^$bin$" 2>/dev/null || true
sleep 1
LOINTAIN_HOME="$home" LOINTAIN_MUTE=1 LOINTAIN_MOCK_KEYCHAIN=1 LOINTAIN_DEBUG=${LOINTAIN_DEBUG:-} LOINTAIN_POKE=${LOINTAIN_POKE:-} LOINTAIN_OPEN="${1:-}" nohup "$bin" > target/live.log 2>&1 &
echo $!
