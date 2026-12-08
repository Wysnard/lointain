#!/usr/bin/env bash
# Shoots every headless scene into .100x/shots/<label>/ and makes contact-sheet.png.
# Usage: scripts/polish-shots.sh <label>
set -euo pipefail
cd "$(dirname "$0")/.."
out=.100x/shots/$1
rm -rf "$out"; mkdir -p "$out"
scripts/snapshots.sh "$out" >/dev/null
# The live app (real Chromium pages), shot by scripts/shot.sh, goes first on the sheet.
for f in live-page live-bar-query; do [ -f ".100x/shots/$f.png" ] && cp ".100x/shots/$f.png" "$out/0-$f.png"; done
swift scripts/contact.swift "$out/contact-sheet.png" 3 $(ls "$out"/*.png | grep -v contact-sheet)
echo "$out/contact-sheet.png"
