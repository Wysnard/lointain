#!/usr/bin/env bash
# Screenshots Lointain's browser window with its page and overlay child windows to $1.
# Only Lointain's windows are captured, so nothing else on screen leaks into the shot.
set -euo pipefail
cd "$(dirname "$0")/.."
swift scripts/winshot.swift "$1"
