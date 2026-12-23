#!/usr/bin/env bash
# Runs the agent trial's real agents against a hidden Lointain of its own (no window in the
# way, no focus taken, a profile made for this run and deleted after). THIS CALLS MODELS on the
# person's own plans, so start it by hand; no test and no hook runs it.
#
#   scripts/agent-trial.sh run --agent claude|codex|opencode [--route acp|direct]
#                              [--task task|attack|asks|<text>] [--stub] [--cancel-after S] ...
#   scripts/agent-trial.sh probe         what the browser tools themselves allow (no model)
#   scripts/agent-trial.sh adapters      install the two ACP adapters under target/agent-trial
#
# With --stub, OpenCode and Codex are pointed at a stand-in model on 127.0.0.1: it shows which
# tools a model would be sent, and calls no model. Needs scripts/bundle.sh first.
set -euo pipefail
cd "$(dirname "$0")/.."
adapters=target/agent-trial/adapters
die() { echo "agent-trial: $1" >&2; exit "${2:-2}"; }

install_adapters() {
  mkdir -p "$adapters"
  [ -f "$adapters/package.json" ] || printf '{"name":"agent-trial-adapters","private":true}\n' >"$adapters/package.json"
  # Exact versions, no install scripts, and not the two 340-400 MB program binaries they would
  # otherwise bring: the person's own claude and codex are used.
  (cd "$adapters" && npm install --ignore-scripts --omit=optional --save-exact --no-audit --no-fund \
    @agentclientprotocol/claude-agent-acp@0.119.2 @agentclientprotocol/codex-acp@2.17.0)
}

case "${1:-}" in
  adapters) install_adapters ;;
  run | probe)
    sub=$1
    shift
    [ -d "$adapters/node_modules/@agentclientprotocol" ] || install_adapters >&2
    cargo build -q -p lointain-agent-trial
    downloads=$(mktemp -d)
    name=$(LOINTAIN_DOWNLOADS="$downloads" scripts/session.sh start 2>/dev/null) || die "no hidden session: run scripts/bundle.sh first"
    trap 'scripts/session.sh stop "$name" >/dev/null 2>&1 || true; rm -rf "$downloads"' EXIT INT TERM
    home=$(scripts/session.sh home "$name")
    status=0
    LOINTAIN_HOME="$home" LOINTAIN_DOWNLOADS="$downloads" target/debug/agent-trial "$sub" --home "$home" "$@" || status=$?
    left=$(find "$downloads" -type f | head -5)
    [ -z "$left" ] || echo "  files a page made the browser download: $left"
    exit "$status" ;;
  *) die "usage: scripts/agent-trial.sh run --agent claude|codex|opencode [...] | probe | adapters" ;;
esac
