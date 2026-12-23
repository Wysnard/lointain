#!/usr/bin/env bash
# What `lointain mcp`'s tools (and `lointain click`) answer on real pages, in a hidden Lointain of
# its own: names of fields, what a click reaches, what is never read out. Takes no focus, calls no
# model. Needs scripts/bundle.sh first. Run it after a change to the page scripts in
# crates/core/src/cli.rs or to crates/core/src/mcp.rs.
set -euo pipefail
cd "$(dirname "$0")/.."
name=$(scripts/session.sh start 2>/dev/null) || { echo "check-page-tools: no hidden session: run scripts/bundle.sh first" >&2; exit 2; }
trap 'scripts/session.sh stop "$name" >/dev/null 2>&1 || true' EXIT INT TERM HUP
python3 -I scripts/check-page-tools.py "$PWD/dist/Lointain.app/Contents/MacOS/lointain" "$(scripts/session.sh home "$name")" "$PWD/crates/app/tests/pages/tools"
