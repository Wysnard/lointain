#!/usr/bin/env bash
# Turns on the repo's git hooks (scripts/hooks) for THIS worktree only: the pre-commit runs the
# replay tests and UI flows when a commit touches crates/. Other worktrees and the main checkout are not
# touched (run this there too if you want it). Undo: `git config --worktree --unset core.hooksPath`.
set -euo pipefail
cd "$(dirname "$0")/.."
git config extensions.worktreeConfig true   # lets a worktree have settings of its own
git config --worktree core.hooksPath scripts/hooks
echo "hooks on for $(pwd): scripts/hooks (pre-commit: replay tests, UI flows and the headless perf gate; pre-push: the live perf audit, when crates/ changed; post-commit and post-merge on main: mirror the component design system into Stitch, scripts/design-sync.sh; post-merge on main: refresh the target seed when dependencies changed, scripts/target-seed.sh)"
