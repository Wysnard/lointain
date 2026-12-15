#!/usr/bin/env bash
# Renders every headless scene on this checkout and on REV, compares the PNGs byte for byte,
# lists the scenes that differ and prints "N of M identical". REV is built in a temporary
# worktree with its own target dir (target/compare-base-target, kept between runs so the next
# build is warm); the worktree is removed at the end. Opens no window and loads no Chromium.
# Usage: scripts/compare-scenes.sh REV [WIDTHxHEIGHT]   (default size: each scene's own)
# Renders land in target/compare/now and target/compare/base.
set -euo pipefail
cd "$(dirname "$0")/.."
rev=${1:?usage: scripts/compare-scenes.sh REV [WxH]}
size=${2:-}
root=$PWD
sha=$(git rev-parse --verify "$rev^{commit}")
wt=$root/target/compare-base-${sha:0:10}
base_target=$root/target/compare-base-target
cleanup() { git worktree remove --force "$wt" >/dev/null 2>&1 || true; }
trap cleanup EXIT
cleanup
git worktree add --detach "$wt" "$sha" >/dev/null
# A first build of the base starts from a clone of this checkout's build (APFS: no copy).
if [ ! -d "$base_target/debug" ] && [ -d target/debug ]; then
  mkdir -p "$base_target" && cp -c -R target/debug "$base_target/debug" 2>/dev/null || true
fi
cargo build -q -p lointain --features tooling
(cd "$wt" && CARGO_TARGET_DIR="$base_target" cargo build -q -p lointain --features tooling)

render() { # checkout binary out
  local dir=$1 bin=$2 out=$3
  mkdir -p "$out"
  for scene in $("$bin" --list-scenes | tr ' ' '\n' | grep -v '^default$'); do
    (cd "$dir" && "$bin" --scene "$scene" --snap "$out/$scene.png" --at 1.0 --scale 1 \
      ${size:+--size "$size"} >/dev/null 2>&1) || echo "render failed: $scene" >&2
  done
}
now=$root/target/compare/now base=$root/target/compare/base
rm -rf "$root/target/compare"
render "$root" "$root/target/debug/lointain" "$now"
render "$wt" "$base_target/debug/lointain" "$base"

total=0 same=0
for f in "$now"/*.png; do
  n=$(basename "$f")
  total=$((total + 1))
  if [ -f "$base/$n" ] && cmp -s "$f" "$base/$n"; then
    same=$((same + 1))
  else
    echo "differs: ${n%.png}"
  fi
done
for f in "$base"/*.png; do
  [ -f "$now/$(basename "$f")" ] || echo "only on $rev: $(basename "$f" .png)"
done
echo "$same of $total identical to $rev (${sha:0:10})${size:+ at $size}"
