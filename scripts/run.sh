#!/usr/bin/env bash
# Builds, bundles and opens Lointain. Usage: scripts/run.sh [--release] [-- app args]
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/e2e-guard.sh
# bundle.sh refuses what it does not know, an empty argument included: it gets --release or nothing.
release=""
if [ "${1:-}" = --release ]; then release=--release; shift; fi
if [ "${1:-}" = -- ]; then shift; elif [ $# -gt 0 ]; then echo "usage: scripts/run.sh [--release] [-- app args]" >&2; exit 2; fi
app=$(scripts/bundle.sh ${release:+"$release"} | tail -1)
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
# Pages and extensions probing WebAuthn passkeys hit Chromium's macOS Touch ID check, which logs
# an ERROR every time because CEF expects a `.org.chromium.Chromium.webauthn` keychain-access-group
# entitlement (empty Team ID) that dev/ad-hoc builds cannot carry. Filter just that noise.
exec "$app/Contents/MacOS/lointain" "$@" \
  2> >(trap '' INT; exec grep --line-buffered -v 'FIDO: touch_id_context\.mm:' >&2)
