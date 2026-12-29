#!/usr/bin/env bash
# Releases what is on `main` now: shows the next version and its notes, asks, then has GitHub
# (release.yml) bump the version, tag it, build and sign Lointain.app, publish the GitHub Release
# and update the Homebrew Cask. It reads and changes nothing in this checkout.
# After a release whose build failed, it builds that version again instead.
#
# Usage: scripts/release.sh [--yes] [--watch] [--dry-run]
set -euo pipefail
cd "$(dirname "$0")/.."

auto_yes=0
watch_run=0
dry_run=0
for arg in "$@"; do
  case "$arg" in
    -y|--yes) auto_yes=1 ;;
    -w|--watch) watch_run=1 ;;
    -n|--dry-run) dry_run=1 ;;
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

last_run() { # [gh run list flags]: "id status url" of the newest run of release.yml
  gh run list --workflow release.yml --limit 1 --json databaseId,status,url \
    --jq '.[] | "\(.databaseId) \(.status) \(.url)"' "$@"
}
follow() { # id url
  echo "Workflow run: $2"
  echo "If GitHub has no Mac free, the build starts again by itself: three tries in all."
  if [[ "$watch_run" == 1 ]]; then gh run watch "$1" --exit-status --interval 15; fi
}
confirm() {
  if [[ "$dry_run" == 1 ]]; then echo "Dry run: nothing released."; exit 0; fi
  if [[ "$auto_yes" == 1 ]]; then return; fi
  read -r -p "$1 [y/N] " reply
  case "$reply" in
    [yY]|[yY][eE][sS]) ;;
    *) echo "Cancelled."; exit 0 ;;
  esac
}
start() { # gh workflow run flags
  local before id status url
  before=$(last_run --event workflow_dispatch)
  gh workflow run release.yml "$@"
  for _ in {1..30}; do
    sleep 2
    read -r id status url <<< "$(last_run --event workflow_dispatch)"
    if [[ -n "$id" && "$id" != "${before%% *}" ]]; then follow "$id" "$url"; return; fi
  done
  echo "Started, but GitHub does not list the run yet: gh run list --workflow release.yml" >&2
  exit 1
}

read -r id status url <<< "$(last_run)"
if [[ -n "$id" && "$status" != completed ]]; then
  echo "A release run is already going. Run this again when it is done if it was not yours."
  follow "$id" "$url"
  exit
fi

git fetch --quiet --tags origin main
last=$(git show origin/main:.release-please-manifest.json | sed -n 's/.*"\.": "\(.*\)".*/\1/p')
assets=$(gh release view "v$last" --json assets --jq '.assets[].name' 2>/dev/null || true)
if ! grep -qx "Lointain-$last-arm64.zip" <<< "$assets"; then
  echo "v$last was tagged, but its app was never published."
  confirm "Build and publish v$last again?"
  # The workflow of `main`, the code of the tag.
  start --ref main -f "version=$last"
  exit
fi

code=0
next=$(python3 -I scripts/next-release.py --rev origin/main) || code=$?
if [[ "$code" == 3 ]]; then echo "Nothing to release."; exit 0; fi
if [[ "$code" != 0 ]]; then exit "$code"; fi
version=${next%%$'\n'*}
echo "Ready to ship $version (after $last):"
echo ""
echo "${next#*$'\n'}"
echo ""
confirm "Release $version?"
# The version goes along so that GitHub refuses if `main` moved to another one since.
start --ref main -f "cut=$version"
