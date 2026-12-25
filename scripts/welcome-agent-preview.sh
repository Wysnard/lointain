#!/usr/bin/env bash
# The welcome's preview of a task, `crates/app/assets/welcome/Agent.jpg`: the window of the
# `welcome-agent-preview` scene, at the size of the other previews. Run it after the sidebar or
# the agent's pill changes.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build -q -p lointain --features tooling
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
target/debug/lointain --scene welcome-agent-preview --snap "$tmp/window.png" --size 1250x1000 --scale 1.2 --settle >/dev/null
sips -s format jpeg -s formatOptions 90 "$tmp/window.png" --out crates/app/assets/welcome/Agent.jpg >/dev/null
echo "wrote crates/app/assets/welcome/Agent.jpg"
