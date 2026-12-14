#!/usr/bin/env bash
# Mirrors the component design system into Stitch when the commits in RANGE touched what it is
# made from (the UI code, the theme, the catalog, the generator). Run by the post-commit and
# post-merge hooks on main, detached, so a commit never waits on it; it logs to
# target/design-sync.log. Pushes only when the generated output changed since the last push
# (scripts/design-system.py sync). Off for a run with LOINTAIN_DESIGN_SYNC=0.
# Usage: scripts/design-sync.sh [RANGE]   (default HEAD~1..HEAD; "all" skips the path check)
set -uo pipefail
cd "$(git rev-parse --show-toplevel)"
[ "${LOINTAIN_DESIGN_SYNC:-1}" = 0 ] && exit 0
[ "$(git symbolic-ref --short -q HEAD)" = main ] || exit 0
range=${1:-HEAD~1..HEAD}
if [ "$range" != all ] && ! git diff --name-only "$range" 2>/dev/null \
    | grep -qE '^(crates/(app|core)/src/|defaults/themes/|design/components\.toml$|scripts/design-system\.py$|Cargo\.lock$)'; then
  exit 0
fi
mkdir -p target
# One sync at a time across every worktree of this clone.
lock="$(git rev-parse --git-common-dir)/lointain-design-sync.lock"
if ! mkdir "$lock" 2>/dev/null; then
  echo "$(date '+%F %T') another design sync is running; skipped" >>target/design-sync.log
  exit 0
fi
trap 'rmdir "$lock"' EXIT
{
  echo "$(date '+%F %T') design sync for $range ($(git rev-parse --short HEAD))"
  python3 -I scripts/design-system.py sync && echo "$(date '+%F %T') done" \
    || echo "$(date '+%F %T') FAILED (exit $?): run python3 -I scripts/design-system.py push"
} >>target/design-sync.log 2>&1
