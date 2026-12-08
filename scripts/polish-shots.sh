#!/usr/bin/env bash
# Shoots every headless scene into .100x/shots/<label>/ and makes contact-sheet.png.
# Usage: scripts/polish-shots.sh <label>
set -euo pipefail
cd "$(dirname "$0")/.."
out=.100x/shots/$1
rm -rf "$out"; mkdir -p "$out"
scripts/snapshots.sh "$out" >/dev/null
# The real app (real Chromium pages), shot with target/winshot into .100x/shots/pass-2-live, goes first.
for f in .100x/shots/pass-2-live/*.png; do [ -e "$f" ] && cp "$f" "$out/0-live-$(basename "$f")"; done
swift scripts/contact.swift "$out/contact-sheet.png" 3 $(ls "$out"/*.png | grep -v contact-sheet)
echo "$out/contact-sheet.png"
