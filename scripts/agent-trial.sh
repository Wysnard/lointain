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
bin=target/agent-trial/build/debug/agent-trial
# The trial is a cargo workspace of its own.
# Not --locked: a release raises the browser's version, which the trial's own lockfile records.
build() { cargo build -q --manifest-path crates/trial/Cargo.toml --target-dir target/agent-trial/build; }
die() { echo "agent-trial: $1" >&2; exit "${2:-2}"; }

install_adapters() {
  mkdir -p "$adapters"
  cp scripts/agent-trial-adapters/package.json scripts/agent-trial-adapters/package-lock.json "$adapters/"
  # What the committed lock names, checked against its hashes: no install scripts, and not the
  # two 340-400 MB program binaries the adapters would otherwise bring (the person's own claude
  # and codex are used).
  (cd "$adapters" && npm ci --ignore-scripts --omit=optional --no-audit --no-fund)
}

# Only Claude and Codex over ACP (the route when none is named) need them, and Node with them.
needs_adapters() {
  local agent="" route=direct
  while [ $# -gt 0 ]; do
    case "$1" in
      --agent) agent=${2:-} ;;
      --route) route=${2:-} ;;
    esac
    shift
  done
  [ "$route" = acp ] && { [ "$agent" = claude ] || [ "$agent" = codex ]; }
}

case "${1:-}" in
  "" | -h | --help | help)
    build
    exec "$bin" --help ;;
  adapters) install_adapters ;;
  run | probe)
    sub=$1
    shift
    build
    # Help and mistakes are answered before anything is installed or started.
    for arg in "$@"; do
      case "$arg" in -h | --help) exec "$bin" --help ;; esac
    done
    "$bin" check "$sub" "$@"
    if [ "$sub" = run ] && needs_adapters "$@"; then
      cmp -s scripts/agent-trial-adapters/package-lock.json "$adapters/package-lock.json" &&
        [ -d "$adapters/node_modules/@agentclientprotocol" ] || install_adapters >&2
    fi
    downloads=$(mktemp -d)
    name=$(LOINTAIN_DOWNLOADS="$downloads" scripts/session.sh start 2>/dev/null) || die "no hidden session: run scripts/bundle.sh first"
    trap 'scripts/session.sh stop "$name" >/dev/null 2>&1 || true; rm -rf "$downloads"' EXIT INT TERM HUP
    home=$(scripts/session.sh home "$name")
    status=0
    LOINTAIN_HOME="$home" LOINTAIN_DOWNLOADS="$downloads" "$bin" "$sub" --home "$home" "$@" || status=$?
    left=$(find "$downloads" -type f | head -5)
    [ -z "$left" ] || echo "  files a page made the browser download: $left"
    exit "$status" ;;
  *) die "usage: scripts/agent-trial.sh run|probe|adapters (--help says more)" ;;
esac
