#!/usr/bin/env bash
# Warm a fresh git worktree so its first build is fast. T3 runs it when it makes a worktree.
#
#   1. The shared CEF cache (/Users/Shared/lointain/cef-cache, .cargo/config.toml's CEF_PATH):
#      made owner-only, and filled from an older cache on this Mac instead of downloading
#      ~300 MB. One path for every checkout, so CEF's build script never reruns.
#   2. target/debug: an APFS copy-on-write clone of the target seed (scripts/target-seed.sh),
#      so the dependencies are already compiled and only the workspace's crates build. The
#      clone takes no extra disk until cargo rewrites files. With no seed yet, it clones the
#      most recently built checkout instead, as before.
#   3. cargo fetch (git and registry deps ready offline), alongside step 2.
#   4. The repo's git hooks for this worktree (scripts/install-hooks.sh).
#   5. When the seed's dependencies are not origin/main's any more, its rebuild, in the background
#      at low priority, for the next worktree. The post-merge hook on main does the same, but a
#      pull made with hooks off (as T3 runs git) never runs it.
#
# Run from the root of the new worktree. Safe to run again: it skips what is done.
# Prints how long each step took. LOINTAIN_SKIP_TARGET=1 skips the target clone.
# LOINTAIN_SEED_DIR: where the seed lives (as in scripts/target-seed.sh).
set -euo pipefail

root=$(git rev-parse --show-toplevel)
cd "$root"
seeds=${LOINTAIN_SEED_DIR:-$HOME/Library/Caches/lointain/target-seed}
t0=$(date +%s)
step() { echo "[$(( $(date +%s) - t0 ))s] $*"; }

# Every checkout of this repo except this one, main checkout first.
others=()
while IFS= read -r line; do
  path=${line#worktree }
  [ "$path" != "$root" ] && others+=("$path")
done < <(git worktree list --porcelain | grep '^worktree ')

# 3 (started first, runs during the clone). Rune is a git dependency.
fetch_log=$(mktemp)
cargo fetch --quiet >"$fetch_log" 2>&1 &
fetch_pid=$!

# 1. Shared CEF cache.
shared_cef=$(sed -n 's/^CEF_PATH = "\(.*\)"$/\1/p' .cargo/config.toml)
if [ -n "$shared_cef" ]; then
  # /Users/Shared is writable by every user of the Mac: keep the binaries this repo runs ours alone.
  parent=$(dirname "$shared_cef")
  mkdir -p "$parent"
  chmod 700 "$parent"
  mkdir -p "$shared_cef"
  if [ -z "$(ls -A "$shared_cef")" ]; then
    # Older layouts: the cache the setup used to share, then each checkout's own cef-cache.
    for old in "$HOME/Library/Caches/lointain/cef-cache" "${others[@]/%//cef-cache}"; do
      if [ -d "$old" ] && [ -n "$(ls -A "$old" 2>/dev/null)" ]; then
        step "Filling the shared CEF cache from $old (clone, no extra disk)"
        cp -cR "$old/." "$shared_cef/"
        break
      fi
    done
  fi
  step "CEF cache: $shared_cef"
fi

# 2. Warm target/debug.
clone_debug() { # $1: the target/debug to clone
  local err; err=$(mktemp)
  mkdir -p target
  if ! cp -cR "$1" target/debug 2>"$err"; then
    # Files that vanished mid-copy are a build's temporaries or outputs it is rewriting; cargo
    # sees a missing output as stale and rebuilds that unit. Anything else is a real failure.
    if grep -v 'No such file or directory' "$err" >&2; then
      rm -f "$err"
      echo "Cloning target/debug failed; remove target/debug and run again." >&2
      exit 1
    fi
    echo "Skipped $(wc -l <"$err" | tr -d ' ') files that vanished mid-copy (the source was building)."
  fi
  rm -f "$err" target/debug/.cargo-lock
}
if [ "${LOINTAIN_SKIP_TARGET:-0}" != 1 ] && [ ! -d target/debug ]; then
  seed=$(cd "$seeds/current" 2>/dev/null && pwd -P || echo)
  if [ -n "$seed" ] && [ -d "$seed/debug" ]; then
    seed_rev=$(cat "$seed/REV")
    step "Cloning target/debug from the target seed (${seed_rev:0:10}, copy-on-write)"
    clone_debug "$seed/debug"
    if git cat-file -e "$seed_rev^{commit}" 2>/dev/null \
      && ! git diff --quiet "$seed_rev" HEAD -- Cargo.lock ':(glob)**/Cargo.toml' rust-toolchain.toml .cargo/config.toml; then
      echo "  This branch's dependencies differ from the seed's: cargo rebuilds what changed."
    fi
  else
    echo "No target seed yet (it is built below, in the background, for the next worktree)."
    # Fall back: the most recently built checkout, preferring one whose cargo is idle (a build
    # in progress creates and deletes files while cp walks the tree; cargo holds .cargo-lock).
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
      step "Cloning target/debug from $best (copy-on-write)"
      clone_debug "$best/target/debug"
    else
      echo "No built checkout to clone target/debug from; first build will be cold."
    fi
  fi
  step "target/debug ready"
fi

if ! wait "$fetch_pid"; then
  cat "$fetch_log" >&2
  rm -f "$fetch_log"
  echo "cargo fetch failed (offline?); the first build fetches instead." >&2
else
  rm -f "$fetch_log"
  step "Dependencies fetched"
fi

# 4. Git hooks (pre-commit: replay tests, UI flows, perf gate).
scripts/install-hooks.sh >/dev/null
step "Hooks on (scripts/hooks)"

# 5. The seed for the next worktree. The script returns at once when the seed is warm, when another
# build of it is running, or with LOINTAIN_TARGET_SEED=0; what it does is in the seed's seed.log.
if [ "${LOINTAIN_SKIP_TARGET:-0}" != 1 ]; then
  nohup scripts/target-seed.sh origin/main </dev/null >/dev/null 2>&1 &
  step "Target seed: rebuilding in the background if origin/main's dependencies changed ($seeds/seed.log)"
fi
step "Worktree ready."
