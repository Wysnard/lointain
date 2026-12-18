#!/usr/bin/env bash
# Downloads and caches the pinned Sparkle 2 release (Sparkle.framework + signing CLI tools)
# into sparkle-cache/. Safe to call repeatedly; verifies SHA-256 on download.
# Usage: scripts/fetch-sparkle.sh
set -euo pipefail
cd "$(dirname "$0")/.."

SPARKLE_VERSION="2.11.0"
SPARKLE_SHA256="34940e60a4f8a0b1c3bcbb8a6ecc15a0708b55d0b667e9a3bfc732df354bb89e"
SPARKLE_URL="https://github.com/sparkle-project/Sparkle/releases/download/${SPARKLE_VERSION}/Sparkle-${SPARKLE_VERSION}.tar.xz"

cache_dir="${LOINTAIN_SPARKLE_CACHE:-$PWD/sparkle-cache}"
stamp="$cache_dir/.version"

if [[ -d "$cache_dir/Sparkle.framework" && -f "$stamp" && "$(cat "$stamp")" == "$SPARKLE_VERSION" ]]; then
  echo "$cache_dir"
  exit 0
fi

tmp_dir=$(mktemp -d)
trap 'rm -rf "$tmp_dir"' EXIT

archive="$tmp_dir/Sparkle-${SPARKLE_VERSION}.tar.xz"
echo "Downloading Sparkle ${SPARKLE_VERSION}..." >&2
curl -fsSL --retry 3 -o "$archive" "$SPARKLE_URL"

actual_sha=$(shasum -a 256 "$archive" | awk '{print $1}')
if [[ "$actual_sha" != "$SPARKLE_SHA256" ]]; then
  echo "error: Sparkle ${SPARKLE_VERSION} SHA-256 mismatch (got $actual_sha, expected $SPARKLE_SHA256)" >&2
  exit 1
fi

rm -rf "$cache_dir"
mkdir -p "$cache_dir"
tar -xJf "$archive" -C "$cache_dir"
echo "$SPARKLE_VERSION" > "$stamp"
echo "$cache_dir"
