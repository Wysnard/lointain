#!/usr/bin/env bash
# Renders the browser UI headless (demo data, no Chromium): every scene as a PNG.
# Usage: scripts/snapshots.sh [OUT_DIR]   (default: target/snapshots)
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:-target/snapshots}
mkdir -p "$out"
cargo build -q -p lointain --features tooling
bin=target/debug/lointain
for scene in $("$bin" --list-scenes | tr ' ' '\n' | grep -v '^default$'); do
  size=(); case $scene in *-short) size=(--size 1000x640) ;; esac
  "$bin" --scene "$scene" --snap "$out/$scene.png" --at 1.0 --scale 2 ${size[@]+"${size[@]}"}
done
echo "$out"
