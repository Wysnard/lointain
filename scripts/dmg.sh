#!/usr/bin/env bash
# Packs an app into a disk image: open it, drag Lointain onto Applications.
# Usage: scripts/dmg.sh <app> <out.dmg>
set -euo pipefail
[[ $# == 2 && -d "$1" ]] || { sed -n '2,3p' "$0" | sed 's/^# //' >&2; exit 2; }
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
ditto "$1" "$stage/$(basename "$1")"
ln -s /Applications "$stage/Applications"
# hdiutil now and then fails with "Resource busy" on GitHub's Macs, and works when asked again.
for try in 1 2 3; do
  if hdiutil create -quiet -ov -volname "$(basename "$1" .app)" -srcfolder "$stage" -fs HFS+ -format ULFO "$2"; then
    exit 0
  fi
  echo "dmg.sh: hdiutil failed (try $try of 3)" >&2
  sleep 5
done
exit 1
