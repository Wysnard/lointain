#!/usr/bin/env bash
# Releases Lointain by merging the open release-please PR on GitHub.
# Merging that PR bumps Cargo.toml + CHANGELOG.md, tags vX.Y.Z, builds Lointain.app
# on GitHub Actions, signs Sparkle's appcast.xml, publishes the GitHub Release,
# and updates Casks/lointain.rb.
#
# Usage: scripts/release.sh [--yes] [--watch]
set -euo pipefail
cd "$(dirname "$0")/.."

auto_yes=0
watch_run=0
for arg in "$@"; do
  case "$arg" in
    -y|--yes) auto_yes=1 ;;
    -w|--watch) watch_run=1 ;;
    -h|--help)
      sed -n '2,7p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 2
      ;;
  esac
done

command -v gh >/dev/null 2>&1 || { echo "error: GitHub CLI (gh) is required." >&2; exit 1; }
gh auth status >/dev/null 2>&1 || { echo "error: gh is not authenticated (run 'gh auth login')." >&2; exit 1; }

pr_json=$(gh pr list \
  --state open \
  --label "autorelease:pending" \
  --limit 1 \
  --json number,title,url,body)

pr_count=$(python3 -c 'import json,sys; print(len(json.loads(sys.stdin.read())))' <<< "$pr_json")
if [[ "$pr_count" == "0" ]]; then
  echo "No open release-please PR found."
  echo "Merge at least one conventional commit (e.g. 'feat: ...' or 'fix: ...') to main first,"
  echo "or trigger a manual build with: gh workflow run release.yml"
  exit 0
fi

pr_number=$(python3 -c 'import json,sys; print(json.loads(sys.stdin.read())[0]["number"])' <<< "$pr_json")
pr_title=$(python3 -c 'import json,sys; print(json.loads(sys.stdin.read())[0]["title"])' <<< "$pr_json")
pr_url=$(python3 -c 'import json,sys; print(json.loads(sys.stdin.read())[0]["url"])' <<< "$pr_json")
pr_body=$(python3 -c 'import json,sys; print(json.loads(sys.stdin.read())[0]["body"])' <<< "$pr_json")

echo "Ready to ship:"
echo "  PR #${pr_number}: ${pr_title}"
echo "  ${pr_url}"
echo ""
echo "$pr_body"
echo ""

if [[ "$auto_yes" != "1" ]]; then
  read -r -p "Merge this Release PR and publish? [y/N] " reply
  case "$reply" in
    [yY]|[yY][eE][sS]) ;;
    *) echo "Cancelled."; exit 0 ;;
  esac
fi

gh pr merge "$pr_number" --squash --delete-branch
echo ""
echo "Merged PR #${pr_number}. GitHub Actions is now building and publishing the release."

# Give GitHub a moment to queue the workflow run, then print (or watch) it.
sleep 3
run_id=$(gh run list --workflow release.yml --branch main --limit 1 --json databaseId --jq '.[0].databaseId' 2>/dev/null || true)
run_url=$(gh run list --workflow release.yml --branch main --limit 1 --json url --jq '.[0].url' 2>/dev/null || true)
if [[ -n "$run_url" ]]; then
  echo "Workflow run: ${run_url}"
fi
if [[ "$watch_run" == "1" && -n "$run_id" ]]; then
  gh run watch "$run_id"
fi
