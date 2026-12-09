#!/usr/bin/env bash
# Turns on the repo's git hooks (scripts/hooks): the pre-commit runs the replay tests when a
# commit touches crates/. Undo with `git config --unset core.hooksPath`.
set -euo pipefail
cd "$(dirname "$0")/.."
git config core.hooksPath scripts/hooks
echo "hooks on: scripts/hooks (pre-commit runs the replay tests on commits that touch crates/)"
