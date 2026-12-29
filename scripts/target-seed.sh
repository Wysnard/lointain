#!/usr/bin/env bash
# Builds the warm target/debug that new worktrees start from (scripts/worktree-setup.sh clones it).
#
# Why a seed: cloning another worktree's target/debug carried every build it ever made. Rustc's
# object files (*.rcgu.o, kept beside each test binary for its debug info) pile up with each
# rebuild and were cloned on from worktree to worktree: 295,000 files, 105 s to clone and 64 s
# to delete. The seed is built from scratch, from the tracked files of one commit (no other
# worktree's state, never a build in progress), with what agents and the hooks build.
#
# It only needs rebuilding when the dependencies' builds change (Cargo.lock, a Cargo.toml,
# rust-toolchain.toml, .cargo/config.toml): a new worktree rebuilds the workspace's own crates
# anyway (its files are newer than any seed). So the post-merge hook on main runs this after
# every pull, and it returns at once when none of those changed since the seed's commit.
#
# Usage: scripts/target-seed.sh [--force] [REV]   (default origin/main; --force rebuilds anyway)
# Layout: $LOINTAIN_SEED_DIR (default ~/Library/Caches/lointain/target-seed)/
#   gen-<sha>/debug, current -> gen-<sha> (swapped in one step), seed.log.
#   The previous generation is kept (a setup may still be cloning it); older ones are deleted.
# Off with LOINTAIN_TARGET_SEED=0. Builds at low priority (nice), one at a time.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
[ "${LOINTAIN_TARGET_SEED:-1}" = 0 ] && exit 0

force=0
if [ "${1:-}" = --force ]; then force=1; shift; fi
rev=${1:-origin/main}
sha=$(git rev-parse --verify "$rev^{commit}")
seeds=${LOINTAIN_SEED_DIR:-$HOME/Library/Caches/lointain/target-seed}
mkdir -p "$seeds"
log=$seeds/seed.log
say() { echo "$(date '+%F %T') $*" | tee -a "$log"; }

deps_changed() { # between the seed's commit and $sha
  local have
  have=$(cat "$seeds/current/REV" 2>/dev/null) || return 0
  git cat-file -e "$have^{commit}" 2>/dev/null || return 0
  ! git diff --quiet "$have" "$sha" -- Cargo.lock ':(glob)**/Cargo.toml' rust-toolchain.toml .cargo/config.toml
}
if [ "$force" = 0 ] && [ -d "$seeds/current/debug" ] && ! deps_changed; then
  echo "target seed is warm for ${sha:0:10} (built at $(cat "$seeds/current/REV" | cut -c1-10)); nothing to do"
  exit 0
fi

# One build at a time across every checkout; a lock whose process is gone is taken over.
lock=$seeds/.lock
if ! mkdir "$lock" 2>/dev/null; then
  pid=$(cat "$lock/pid" 2>/dev/null || echo)
  if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
    say "a seed build is already running (pid $pid); skipped ${sha:0:10}"
    exit 0
  fi
  rm -rf "$lock" && mkdir "$lock"
fi
echo $$ >"$lock/pid"
work=$seeds/build-${sha:0:12}
trap 'rm -rf "$lock" "$work"' EXIT

say "building the target seed at ${sha:0:10} ($(git log -1 --format=%s "$sha"))"
started=$(date +%s)
rm -rf "$work"
mkdir -p "$work/src"
git archive "$sha" | tar -x -C "$work/src"
build() { (cd "$work/src" && CARGO_TARGET_DIR="$work/target" nice -n 10 cargo "$@" >>"$log" 2>&1); }
# What agents and the hooks build: the headless app (snapshots, scenes), the bundle's binaries
# (scripts/bundle.sh), the shared `--features tooling` app test suites (pre-commit, check-changed),
# every plain workspace test binary (cargo test --workspace), and standalone `lointain-ui` tests
# (whose reduced `rune` feature set otherwise cold-compiles `rune-runtime` at opt-level 2).
if ! build build -q -p lointain --features tooling \
  || ! build test -q -p lointain --features tooling --test engine_replay --test ui_flows --test perf_gate --no-run \
  || ! build build -q -p lointain -p lointain-engine --bins \
  || ! build test -q --workspace --no-run \
  || ! build test -q -p lointain-ui --no-run; then
  say "FAILED: the seed did not build at ${sha:0:10} (see above); the old seed stays"
  exit 1
fi
# Incremental state is per checkout path and only for the workspace's own crates, which every
# worktree rebuilds anyway; it would only add files to clone.
rm -rf "$work/target/debug/incremental" "$work/target/debug/.cargo-lock"
echo "$sha" >"$work/target/REV"

gen=$seeds/gen-${sha:0:12}
rm -rf "$gen"
mv "$work/target" "$gen"
previous=$(readlink "$seeds/current" 2>/dev/null || echo)
ln -sfhn "gen-${sha:0:12}" "$seeds/current"
for old in "$seeds"/gen-*; do
  name=$(basename "$old")
  [ "$name" = "gen-${sha:0:12}" ] || [ "$name" = "$previous" ] || rm -rf "$old"
done
files=$(find "$gen/debug" -type f | wc -l | tr -d ' ')
say "seed ready: gen-${sha:0:12}, $files files, $(( $(date +%s) - started )) s"
