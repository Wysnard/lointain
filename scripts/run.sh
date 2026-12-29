#!/usr/bin/env bash
# Builds, bundles and opens Lointain. Usage: scripts/run.sh [--release] [-- app args]
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/e2e-guard.sh
app=$(scripts/bundle.sh "${1:-}" | tail -1)
# A stable signature lets the real keychain remember "Always Allow". An ad-hoc one changes every
# rebuild, so the keychain would ask each time and no page loads until it's answered: those
# builds use a fixed key instead (LOINTAIN_MOCK_KEYCHAIN=0 or 1 overrides either way).
# The output is captured first: piped, `grep -q` leaves at its match while codesign still writes,
# codesign fails on the closed pipe, and `pipefail` makes a signed build read as unsigned. The key
# then changes between launches, and Chromium may drop extensions saved under the other one.
signature=$(codesign -dv "$app" 2>&1 || true)
if grep -q '^TeamIdentifier=[A-Z0-9]' <<<"$signature"; then
  export LOINTAIN_MOCK_KEYCHAIN=${LOINTAIN_MOCK_KEYCHAIN:-0}
else
  export LOINTAIN_MOCK_KEYCHAIN=${LOINTAIN_MOCK_KEYCHAIN:-1}
fi
# Default to a separate dev profile so local runs can coexist with /Applications/Lointain.app
# without colliding on Chromium's profile lock or mutating your daily-driver session.
# Set LOINTAIN_HOME explicitly to target another folder.
export LOINTAIN_HOME="${LOINTAIN_HOME:-$HOME/Library/Application Support/Lointain-Dev}"
exec "$app/Contents/MacOS/lointain" "${@:2}"
