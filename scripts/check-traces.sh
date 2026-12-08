#!/usr/bin/env bash
# The Chromium side of the replay tests: plays each recorded trace's commands into real Chromium
# and checks its events still come back as recorded (a Chromium upgrade that changes them fails
# here, while the replay tests in crates/app/tests/engine_replay.rs keep passing).
# Chromium runs hidden, in a process that cannot become the active app: no window, no focus
# taken, so agents may run it. It needs the network (the traces visit live pages).
# Usage: scripts/check-traces.sh [trace.jsonl ...]   (default: every trace in crates/app/tests/traces)
set -uo pipefail
cd "$(dirname "$0")/.."
bin=dist/Lointain.app/Contents/MacOS/lointain
[ -x "$bin" ] || { echo "build first: scripts/bundle.sh"; exit 2; }
[ $# -gt 0 ] || set -- crates/app/tests/traces/*.jsonl
fails=0
for t in "$@"; do
  "$bin" --check-trace "$t" 2>>target/check-traces.log || fails=$((fails + 1))
done
[ "$fails" -eq 0 ] || { echo "$fails trace(s) no longer match Chromium (Chromium's log: target/check-traces.log)"; exit 1; }
