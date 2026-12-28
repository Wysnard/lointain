#!/usr/bin/env bash
# The welcome's previews of a task, `Agent.jpg` and, with Codex's mark, `Agent-codex.jpg` in
# `crates/app/assets/welcome`: the windows of the `welcome-agent-preview` and
# `welcome-agent-preview-codex` scenes, at the size of the other previews. Run it after the sidebar or
# the agent's pill changes.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build -q -p lointain --features tooling
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for one in welcome-agent-preview:Agent welcome-agent-preview-codex:Agent-codex; do
  out=crates/app/assets/welcome/${one#*:}.jpg
  target/debug/lointain --scene "${one%:*}" --snap "$tmp/window.png" --size 1250x1000 --scale 1.2 --settle >/dev/null
  sips -s format jpeg -s formatOptions 90 "$tmp/window.png" --out "$out" >/dev/null
  echo "wrote $out"
done
