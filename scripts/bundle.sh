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
# Sign with a stable identity when there is one (LOINTAIN_SIGN, else the first Apple Development
# certificate in the keychain): macOS then sees the same app after every rebuild, so the keychain
# remembers "Always Allow". Without one, an ad-hoc signature (CEF's helpers need at least that
# on Apple Silicon), which changes each build. LOINTAIN_SIGN=- forces ad-hoc.
id=${LOINTAIN_SIGN:-$(security find-identity -v -p codesigning 2>/dev/null | awk '/Apple Development/ {print $2; exit}')}
if [[ -n "$id" && "$id" != "-" ]] && codesign --force --deep --sign "$id" dist/Lointain.app >/dev/null 2>&1; then
  echo "signed with a stable identity" >&2
else
  codesign --force --deep --sign - dist/Lointain.app >/dev/null 2>&1 || true
fi
echo "$PWD/dist/Lointain.app"
