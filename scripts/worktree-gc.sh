#!/usr/bin/env bash
# Reports, and with --yes deletes, the build output that piles up in this repo's worktrees.
# Everything it deletes is rebuilt by cargo or by the script that made it; it never touches
# source, git state, a branch or a worktree itself (T3 removes worktrees when it archives their
# thread). Only what each line marks "delete" goes, and nothing in a worktree where a process is
# working (an agent's shell, cargo, a running app): lsof sees its working folder there.
#
#   In every worktree (the main checkout too):
#     target/verify-copies       100x verify mutate's per-slot builds (verify/cargo-test.sh)
#     target/compare-base-*      scripts/compare-scenes.sh's base build and checkout
#     target/compare, target/tmp, target/check-home, target/check-downloads   run outputs
#   In a worktree whose branch (or detached HEAD) is in origin/main, merged or squashed:
#     target/                    the whole build folder: nobody builds a merged branch again
#   Beside the worktrees:
#     <name>.removing-*          a removal that was interrupted (git no longer lists it)
#
# Sizes are on paper: APFS clones share blocks, so the disk gets back less than their sum; with
# --yes the free space is printed before and after. Worktrees whose setup never ran (no
# target/debug) and files that are not worktrees are listed, not touched.
# Usage: scripts/worktree-gc.sh [--yes] [WORKTREE...]   (paths: only those worktrees, and what sits beside them)
#
# --settle: T3 runs this in a thread's worktree when the thread settles (project script, run on
# settle). It empties that worktree's build output at once, with no report: the run outputs
# above, and target/debug put back to a fresh clone of the target seed (scripts/target-seed.sh),
# which costs no disk until cargo rewrites it, so a thread that resumes rebuilds only the
# workspace's crates (about 12 s). In the main checkout only the run outputs go. It does nothing
# while a build or a run works there (cargo holds its lock, or a process other than this one,
# an agent's CLI or an idle zsh has its working folder there).
set -uo pipefail
cd "$(git rev-parse --show-toplevel)"

if [ "${1:-}" = --settle ]; then
  wt=$(pwd -P)
  seed=$(cd "${LOINTAIN_SEED_DIR:-$HOME/Library/Caches/lointain/target-seed}/current" 2>/dev/null && pwd -P || echo)
  mine=" $$ "; p=$$
  while [ "${p:-1}" -gt 1 ]; do p=$(ps -o ppid= -p "$p" | tr -d ' '); mine="$mine$p "; done
  # Captured first, filtered after: this check's own helpers (lsof, awk, subshells) are gone by
  # the time each process left is asked whether it still runs.
  seen=$(lsof -a -u "$(id -u)" -d cwd -Fpcn 2>/dev/null)
  cands=$(printf '%s\n' "$seen" | awk -v wt="$wt" -v mine="$mine" '
    /^p/ { pid = substr($0, 2) } /^c/ { cmd = substr($0, 2) }
    /^n/ { d = substr($0, 2)
           if ((d == wt || index(d, wt "/") == 1) && index(mine, " " pid " ") == 0 \
               && cmd !~ /^(claude|codex|node|zsh|-zsh|login)$/) print pid, cmd }')
  busy=""
  while read -r pid cmd; do
    [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null && busy="$busy$cmd (pid $pid) "
  done <<<"$cands"
  if [ -z "$busy" ] && [ -e target/debug/.cargo-lock ] && lsof -t -- target/debug/.cargo-lock >/dev/null 2>&1; then
    busy="cargo (holds target/debug/.cargo-lock)"
  fi
  if [ -n "$busy" ]; then
    echo "worktree-gc --settle: working here, left alone: $busy"
    exit 0
  fi
  free() { df -k "$HOME" | awk 'NR==2{print $4}'; }
  before=$(free)
  old=target/.settled-$$
  mkdir -p "$old"
  for p in target/verify-copies target/compare-base-* target/compare target/tmp target/check-home target/check-downloads; do
    [ -e "$p" ] && mv "$p" "$old/"
  done
  main_root=$(git worktree list --porcelain | sed -n '1s/^worktree //p')
  if [ "$wt" != "$(cd "$main_root" && pwd -P)" ] && [ -d target/debug ] && [ -n "$seed" ] && [ -d "$seed/debug" ]; then
    mv target/debug "$old/debug"
    cp -cR "$seed/debug" target/debug && echo "target/debug is the target seed's again ($(cut -c1-10 "$seed/REV"))"
  fi
  rm -rf "$old"
  git worktree prune
  after=$(free); gained=$((after - before)); [ "$gained" -lt 0 ] && gained=0
  echo "worktree-gc --settle: about $((gained / 1048576)) GB back"
  exit 0
fi

yes=0
if [ "${1:-}" = --yes ]; then yes=1; shift; fi
only=()
for a in "$@"; do only+=("$(cd "$a" && pwd -P)") || exit 1; done
picked() { [ "${#only[@]}" = 0 ] && return 0; local o; for o in "${only[@]}"; do [ "$(cd "$1" && pwd -P)" = "$o" ] && return 0; done; return 1; }
git fetch -q origin main 2>/dev/null || echo "(offline: merged state is from the last fetch of origin/main)"

# Working folders of this user's processes, one per line.
cwds=$(lsof -a -u "$(id -u)" -d cwd -Fn 2>/dev/null | sed -n 's/^n//p' | sort -u)
in_use() { printf '%s\n' "$cwds" | awk -v p="$1" '$0 == p || index($0, p "/") == 1 { f = 1 } END { exit !f }'; }

# Is commit $1 in origin/main, as an ancestor or as a squash of everything since its merge base?
in_main() {
  local c=$1 base squash
  git merge-base --is-ancestor "$c" origin/main 2>/dev/null && return 0
  base=$(git merge-base "$c" origin/main 2>/dev/null) || return 1
  [ "$(git rev-parse "$c^{tree}")" = "$(git rev-parse "$base^{tree}")" ] && return 1 # nothing of its own
  squash=$(git commit-tree "$c^{tree}" -p "$base" -m squash) || return 1
  git cherry origin/main "$squash" | grep -q '^-'
}
kb() { du -sk "$@" 2>/dev/null | awk '{s+=$1} END{print s+0}'; }
human() { awk -v k="$1" 'BEGIN{ if (k>=1048576) printf "%.1f GB", k/1048576; else printf "%.0f MB", k/1024 }'; }

total=0
doomed=()
main_root=$(git worktree list --porcelain | sed -n '1s/^worktree //p')
while IFS= read -r wt; do
  [ -d "$wt" ] || continue
  picked "$wt" || continue
  case "$wt" in */target/*) continue ;; esac # a checkout scripts made inside a build folder
  name=${wt##*/}
  branch=$(git -C "$wt" symbolic-ref --short -q HEAD || echo "detached")
  head=$(git -C "$wt" rev-parse HEAD)
  age=$(git -C "$wt" log -1 --format=%cr HEAD)
  dirty=""; [ -n "$(git -C "$wt" status --porcelain --untracked-files=no 2>/dev/null)" ] && dirty=", uncommitted changes"
  merged=0
  if [ "$wt" != "$main_root" ] && in_main "$head"; then merged=1; fi
  state=$([ "$merged" = 1 ] && echo "in main" || echo "not in main")
  echo "== $name  ($branch, $state, last commit $age$dirty)"
  if in_use "$wt"; then
    echo "   in use (a process is working here): skipped"
    continue
  fi
  [ -d "$wt/target/debug" ] || echo "   no target/debug (setup never ran, or nothing built)"
  if [ "$merged" = 1 ] && [ -d "$wt/target" ]; then
    picks=("$wt/target")
  else
    picks=()
    for p in "$wt"/target/verify-copies "$wt"/target/compare-base-* "$wt"/target/compare \
      "$wt"/target/tmp "$wt"/target/check-home "$wt"/target/check-downloads; do
      [ -e "$p" ] && picks+=("$p")
    done
  fi
  for p in ${picks[@]+"${picks[@]}"}; do
    k=$(kb "$p")
    total=$((total + k))
    doomed+=("$p")
    printf '   delete %-40s %s\n' "${p#"$wt"/}" "$(human "$k")"
  done
done < <(git worktree list --porcelain | sed -n 's/^worktree //p')

# Beside T3's worktrees: interrupted removals, and anything that is not a worktree.
all=$(git worktree list --porcelain | sed -n 's/^worktree //p')
scan=$(while IFS= read -r w; do [ -d "$w" ] && picked "$w" && echo "$w"; done <<<"$all")
for parent in $(printf '%s\n' "$scan" | grep -v -e "^$main_root\$" -e '/target/' | xargs -n1 dirname | sort -u); do
  others=()
  for p in "$parent"/*; do
    [ -e "$p" ] || continue
    printf '%s\n' "$all" | grep -qxF "$p" && continue
    case "$p" in
    *.removing-*)
      if in_use "$p"; then echo "== ${p##*/}: an interrupted removal, in use: skipped"; continue; fi
      k=$(kb "$p"); total=$((total + k)); doomed+=("$p")
      printf '== %s: an interrupted removal\n   delete %-40s %s\n' "${p##*/}" "(all of it)" "$(human "$k")" ;;
    *) others+=("${p##*/}") ;;
    esac
  done
  [ "${#others[@]}" = 0 ] || echo "== $parent also holds (not worktrees, left alone): ${others[*]}"
done

echo
if [ "${#doomed[@]}" = 0 ]; then
  echo "Nothing to delete."
  exit 0
fi
echo "${#doomed[@]} folders, $(human "$total") on paper."
if [ "$yes" = 0 ]; then
  echo "Run with --yes to delete them."
  exit 0
fi
free() { df -k "$HOME" | awk 'NR==2{print $4}'; }
before=$(free)
for p in "${doomed[@]}"; do
  in_use "$p" && { echo "now in use, kept: $p"; continue; }
  rm -rf "$p" && echo "deleted $p"
done
git worktree prune # the compare-base-* and other checkouts that lived in a deleted folder
after=$(free)
gained=$((after - before)); [ "$gained" -lt 0 ] && gained=0 # other processes write meanwhile
echo "Free space: $(human "$before") -> $(human "$after") (about $(human "$gained") back)"
