#!/usr/bin/env bash
# Builds, bundles and opens Lointain. Usage: scripts/run.sh [--release] [-- app args]
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/e2e-guard.sh
app=$(scripts/bundle.sh "${1:-}" | tail -1)
# A stable signature lets the real keychain remember "Always Allow". An ad-hoc one changes every
# rebuild, so the keychain would ask each time and no page loads until it's answered: those
# builds use a fixed key instead (LOINTAIN_MOCK_KEYCHAIN=0 or 1 overrides either way).
if codesign -dv "$app" 2>&1 | grep -q '^TeamIdentifier=[A-Z0-9]'; then
  export LOINTAIN_MOCK_KEYCHAIN=${LOINTAIN_MOCK_KEYCHAIN:-0}
else
  export LOINTAIN_MOCK_KEYCHAIN=${LOINTAIN_MOCK_KEYCHAIN:-1}
fi
exec "$app/Contents/MacOS/lointain" "${@:2}"
