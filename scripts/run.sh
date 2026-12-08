#!/usr/bin/env bash
# Builds, bundles and opens Lointain. Usage: scripts/run.sh [--release] [-- app args]
set -euo pipefail
cd "$(dirname "$0")/.."
app=$(scripts/bundle.sh "${1:-}" | tail -1)
exec "$app/Contents/MacOS/lointain" "${@:2}"
