#!/usr/bin/env bash
# Warm a fresh git worktree so its first build is fast.
#
#   1. cef-cache/ -> a symlink to one CEF cache shared by every checkout
#      (~500 MB per CEF version, downloaded once instead of once per worktree).
#   2. target/debug/ -> an APFS copy-on-write clone of the most recently built
#      checkout's, so Rune and the other dependencies are already compiled.
#      The clone takes no extra disk until cargo rewrites files.
#   3. cargo fetch, so git and registry deps are ready offline.
#
# Run from the root of the new worktree. Safe to run again: it skips what is done.
# LOINTAIN_SHARED_CEF overrides where the shared CEF cache lives.
# LOINTAIN_SKIP_TARGET=1 skips the target clone.
set -euo pipefail

root=$(git rev-parse --show-toplevel)
cd "$root"
shared_cef=${LOINTAIN_SHARED_CEF:-$HOME/Library/Caches/lointain/cef-cache}

# Every checkout of this repo except this one, main checkout first.
others=()
while IFS= read -r line; do
  path=${line#worktree }
  [ "$path" != "$root" ] && others+=("$path")
done < <(git worktree list --porcelain | grep '^worktree ')

# 1. Shared CEF cache.
mkdir -p "$shared_cef"
if [ -z "$(ls -A "$shared_cef")" ]; then
  # Seed it from a checkout that already downloaded CEF (clone, no extra disk).
  for o in "${others[@]}"; do
    if [ -d "$o/cef-cache" ] && [ ! -L "$o/cef-cache" ] && [ -n "$(ls -A "$o/cef-cache")" ]; then
      echo "Seeding shared CEF cache from $o/cef-cache"
      cp -cR "$o/cef-cache/." "$shared_cef/"
      break
    fi
  done
fi
if [ ! -e cef-cache ]; then
  ln -s "$shared_cef" cef-cache
  echo "cef-cache -> $shared_cef"
fi

# 2. Clone a warm target/debug from the most recently built checkout.
if [ "${LOINTAIN_SKIP_TARGET:-0}" != 1 ] && [ ! -d target/debug ]; then
  # Prefer a checkout whose cargo is idle: a build in progress creates and
  # deletes files (codegen units, rmeta temps, rlibs being rewritten) while
  # cp walks the tree. Cargo holds .cargo-lock open for the whole build.
  best= best_time=0 busy= busy_time=0
  for o in "${others[@]}"; do
    lock="$o/target/debug/.cargo-lock"
    [ -e "$lock" ] || continue
    t=$(stat -f %m "$lock")
    if lsof -t -- "$lock" >/dev/null 2>&1; then
      if [ "$t" -gt "$busy_time" ]; then busy=$o busy_time=$t; fi
    elif [ "$t" -gt "$best_time" ]; then
      best=$o best_time=$t
    fi
  done
  if [ -z "$best" ] && [ -n "$busy" ]; then
    best=$busy
    echo "Every built checkout is building; cloning $best anyway (cargo rebuilds what is missing)."
  fi
  if [ -n "$best" ]; then
    echo "Cloning target/debug from $best (copy-on-write)"
    mkdir -p target
    err=$(mktemp)
    if ! cp -cR "$best/target/debug" target/debug 2>"$err"; then
      # Files that vanished mid-copy are a build's temporaries or outputs it is
      # rewriting; cargo sees a missing output as stale and rebuilds that unit.
      # Anything else (disk full, permissions) is a real failure.
      if grep -v 'No such file or directory' "$err" >&2; then
        rm -f "$err"
        echo "Cloning target/debug failed; remove target/debug and run again." >&2
        exit 1
      fi
      echo "Skipped $(wc -l <"$err" | tr -d ' ') files that vanished mid-copy (the source was building)."
    fi
    rm -f "$err" target/debug/.cargo-lock
  else
    echo "No built checkout to clone target/debug from; first build will be cold."
  fi
fi

# 3. Fetch dependencies (Rune is a git dependency).
cargo fetch --quiet
echo "Worktree ready."
