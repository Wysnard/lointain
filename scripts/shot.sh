#!/usr/bin/env bash
# Screenshots Lointain's browser window with its page and overlay child windows to $1.
# Only Lointain's windows are captured, so nothing else on screen leaks into the shot.
set -euo pipefail
cd "$(dirname "$0")/.."
bin=target/winshot
if [ ! -x "$bin" ] || [ scripts/winshot.swift -nt "$bin" ]; then
  swiftc -O -o "$bin" scripts/winshot.swift 2>/dev/null
fi
"$bin" "$1"
