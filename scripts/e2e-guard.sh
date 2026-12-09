#!/usr/bin/env bash
# Sourced by the scripts that open the real app. The real app takes focus, so agents working in
# parallel (and the person at the keyboard) fight over it. Agents check UI headlessly instead
# (see AGENTS.md) and open the real app only for an end-to-end check, with LOINTAIN_E2E=1.
# A person in a terminal is let through; anything without one (an agent's shell) is refused.
if [ "${LOINTAIN_E2E:-}" != 1 ] && { [ ! -t 1 ] || [ -n "${CLAUDECODE:-}${CODEX_SANDBOX:-}${AI_AGENT:-}" ]; }; then
  echo "refused: $(basename "$0") opens the real app, which takes focus from you and other agents." >&2
  echo "Check UI headlessly instead (AGENTS.md): scripts/snapshots.sh, or target/debug/lointain --scene NAME --snap out.png" >&2
  echo "For an end-to-end check you really need, rerun with LOINTAIN_E2E=1." >&2
  exit 3
fi
