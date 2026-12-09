#!/bin/sh
# `cargo test "$@"` for a verify row, fast inside a `100x verify mutate` copy.
#
# A mutate copy is a temp folder holding only the files git tracks: no target/ and no cef-cache/.
# Plain `cargo test` there builds all ~580 crates and CEF from scratch, once per copy, and the
# copies after the first do it inside their first planted defect, which then "dies" by timeout.
# Here a copy builds into its own folder under the project's target/ (seeded once as an APFS
# clone of target/debug, so it starts warm) with the project's CEF, so only the lointain crates
# rebuild. Outside a copy this is plain `cargo test`.
set -eu

case "$PWD" in
*/verify-mutate-*/copy-*) ;;
*) exec cargo test "$@" ;;
esac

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
  exec cargo test "$@"
fi

# One build folder per copy slot (copy-0, copy-1, ...), kept between runs.
target="$root/target/verify-copies/$(basename "$PWD")"
if [ ! -d "$target/debug" ]; then
  mkdir -p "$target"
  cp -c -R "$root/target/debug" "$target/debug.tmp" 2>/dev/null || cp -R "$root/target/debug" "$target/debug.tmp"
  mv "$target/debug.tmp" "$target/debug"
fi
export CARGO_TARGET_DIR="$target"
# The same absolute value the project resolves `cef-cache` to, so CEF's build script does not rerun.
export CEF_PATH="${CEF_PATH:-$root/cef-cache}"
exec cargo test "$@"
