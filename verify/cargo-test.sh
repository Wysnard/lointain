#!/bin/sh
# `cargo test "$@"` for a verify row, fast inside a `100x verify mutate` copy.
#
# A mutate copy is a temp folder holding only the files git tracks: no target/ and no cef-cache/.
# Plain `cargo test` there builds all ~580 crates and CEF from scratch, once per copy, and the
# copies after the first do it inside their first planted defect, which then "dies" by timeout.
# Here a copy builds into its own folder under the project's target/ (seeded once as an APFS
# clone of target/debug, so it starts warm; -p keeps the folders' times, which build scripts watch)
# with the project's CEF, so only the lointain crates rebuild. Outside a copy this is plain `cargo test`.
set -eu

# The workspace sweep has one fixed selection. Outside a copy, run it with
# ordinary Cargo so the same command can also check an unmodified checkout.
workspace=0
if [ "$#" -eq 1 ] && [ "$1" = "--mutation-workspace" ]; then
  workspace=1
  set -- -q --workspace --locked --features lointain/tooling --lib --tests -- --skip rank_perf
fi

case "$PWD" in
*/verify-mutate-*/copy-*) ;;
*) exec cargo test "$@" ;;
esac

# A planted defect in lointain-core recompiles it, and at the opt-level 2 of Cargo.toml that takes
# most of the run. Here, in a copy, it compiles at 0 (never 1: see Cargo.toml). Put in front of the
# arguments once, so that every `cargo test "$@"` below builds the same way. A test with a time
# budget (rank_perf) does not belong in a row that runs here.
set -- --config profile.dev.package.lointain-core.opt-level=0 \
  --config profile.test.package.lointain-core.opt-level=0 "$@"

# A build that fails and a test that fails both exit 101, and `100x verify mutate` counts any
# failure as caught. A planted defect that does not compile proves nothing, so it is built first and
# left uncaught: it shows among the survivors.
run() {
  if [ "$workspace" = 1 ]; then
    exec python3 -I verify/workspace-tests.py "$@"
  fi
  if ! cargo test --no-run "$@"; then
    echo "verify/cargo-test.sh: the planted defect does not compile, so nothing caught it" >&2
    exit 0
  fi
  exec cargo test "$@"
}

# The project: LOINTAIN_ROOT, else the working folder of the `100x` process that made the copy.
root="${LOINTAIN_ROOT:-}"
if [ -z "$root" ]; then
  pid=$PPID
  for _ in 1 2 3 4 5 6; do
    dir=$(lsof -a -p "$pid" -d cwd -Fn 2>/dev/null | sed -n 's/^n//p')
    case "$dir" in
    */verify-mutate-*) ;;
    *) if [ -f "$dir/Cargo.toml" ] && [ -d "$dir/target/debug" ]; then root=$dir; break; fi ;;
    esac
    pid=$(ps -o ppid= -p "$pid" | tr -d ' ')
    [ "${pid:-1}" -gt 1 ] || break
  done
fi
if [ -z "$root" ]; then
  echo "verify/cargo-test.sh: project not found (set LOINTAIN_ROOT); building this copy from scratch" >&2
  run "$@"
fi

# One build folder per copy slot (copy-0, copy-1, ...), kept between runs.
target="$root/target/verify-copies/$(basename "$PWD")"
if [ ! -d "$target/debug" ]; then
  mkdir -p "$target"
  cp -c -Rp "$root/target/debug" "$target/debug.tmp" 2>/dev/null || cp -Rp "$root/target/debug" "$target/debug.tmp"
  mv "$target/debug.tmp" "$target/debug"
fi
export CARGO_TARGET_DIR="$target"
# Tests make folders with fixed names in the temp folder. Copies run side by side, and a test whose
# folder another copy just emptied would fail and count as a caught defect: each has its own.
TMPDIR="/tmp/lointain-verify-$(id -u)-$(printf %s "$target" | cksum | cut -d' ' -f1)"
export TMPDIR
mkdir -p "$TMPDIR"
# CEF_PATH comes from the copy's .cargo/config.toml: one absolute path, the same as the project's,
# so CEF's build script does not rerun.
run "$@"
