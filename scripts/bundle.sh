#!/usr/bin/env bash
# Builds Lointain.app into dist/: the main binary, Chromium (CEF) and its helper apps.
# Usage: scripts/bundle.sh [--release]
set -euo pipefail
cd "$(dirname "$0")/.."
profile=debug
flag=""
if [[ "${1:-}" == "--release" ]]; then profile=release; flag="--release"; fi
cargo build $flag -p lointain -p lointain-engine --bins
export CEF_PATH="$PWD/cef-cache"
rm -rf dist/.stage dist/Lointain.app
app=$(./target/$profile/lointain-bundle "target/$profile" dist/.stage | tail -1)
# A friendlier bundle name than the binary's (the filesystem ignores case, so stage it first).
mv "$app" dist/Lointain.app
rm -rf dist/.stage
# CEF needs an ad-hoc signature on Apple Silicon for its helpers to launch.
codesign --force --deep --sign - dist/Lointain.app >/dev/null 2>&1 || true
echo "$PWD/dist/Lointain.app"
