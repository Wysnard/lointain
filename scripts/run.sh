#!/usr/bin/env bash
# Builds, bundles and opens Lointain. Usage: scripts/run.sh [--release] [-- app args]
set -euo pipefail
cd "$(dirname "$0")/.."
# Ad-hoc builds change signature on every rebuild, so macOS's keychain would ask again each time,
# and until someone answers, Chromium's cookie store waits and no page loads. A fixed key avoids
# that; set LOINTAIN_MOCK_KEYCHAIN=0 to keep cookies under your login keychain instead.
export LOINTAIN_MOCK_KEYCHAIN=${LOINTAIN_MOCK_KEYCHAIN:-1}
app=$(scripts/bundle.sh "${1:-}" | tail -1)
exec "$app/Contents/MacOS/lointain" "${@:2}"
