#!/usr/bin/env bash
# The upgrade to space cookie jars, the Chromium side: does a space that an upgraded session
# starts as a copy of the original profile really stay signed in? Run 1 signs in to the fixed
# pages in the original profile (a cookie and a localStorage value, jar 0) and quits. Run 2 starts
# on the same profile folder with jar 1 seeded from it (engine/src/jars.rs `tidy`, as main.rs does
# for an old session) and must read both back in jar 1, while a never-seeded jar 2 reads none.
# Run 3 starts as after a reset of the first Space (`wipe_original`): its saved passwords and
# autofill go, but the sites' own storage, which extensions share, and the cookie store (the reset
# emptied it at once; sign-ins made since stay) are still there, as the reset dialog says.
# Hidden Chromium in a process that cannot become the active app: agents may run it (no focus,
# about 20 s, no network).
# Usage: scripts/bundle.sh && scripts/check-jar-upgrade.sh
set -uo pipefail
cd "$(dirname "$0")/.."
[ -x dist/Lointain.app/Contents/MacOS/lointain ] || { echo "build first: scripts/bundle.sh"; exit 2; }
mkdir -p target
profile=$(mktemp -d "${TMPDIR:-/tmp}/lointain-jar-upgrade.XXXXXX")
profile=$(cd "$profile" && pwd -P)
trap 'rm -rf "$profile"' EXIT
base=http://127.0.0.1:47183
run() { # name, seed, then the sent lines
  local name=$1 seed=$2; shift 2
  local script=target/check-jar-upgrade-$name.script out=target/check-jar-upgrade-$name.jsonl
  { echo '{"format":1}'; echo '{"got":"Ready"}'; printf '%s\n' "$@"; } >"$script"
  rm -f "$out"
  LOINTAIN_RECORD_PROFILE="$profile" LOINTAIN_HIDDEN_SEED="$seed" LOINTAIN_HIDDEN_WIPE="${WIPE:-}" scripts/check-traces.sh --record "$script" "$out" >"target/check-jar-upgrade-$name.log" 2>&1
}
run before "" \
  "{\"sent\":{\"CreateTab\":{\"tab\":3,\"url\":\"$base/cookie.html?set=personal\"}}}" \
  "{\"sent\":{\"CreateTab\":{\"tab\":4,\"url\":\"$base/storage.html?set=personal\"}}}"
run after "1" \
  "{\"sent\":{\"CreateTab\":{\"tab\":5,\"url\":\"$base/cookie.html\",\"jar\":1}}}" \
  "{\"sent\":{\"CreateTab\":{\"tab\":6,\"url\":\"$base/storage.html\",\"jar\":1}}}" \
  "{\"sent\":{\"CreateTab\":{\"tab\":7,\"url\":\"$base/cookie.html\",\"jar\":2}}}"
WIPE=1 run wiped "" \
  "{\"sent\":{\"CreateTab\":{\"tab\":8,\"url\":\"$base/storage.html\"}}}" \
  "{\"sent\":{\"CreateTab\":{\"tab\":9,\"url\":\"$base/cookie.html\"}}}"
fail=0
want() { # file, tab, title, what
  if grep -q "\"Title\":\[$2,\"$3\"\]" "target/check-jar-upgrade-$1.jsonl" 2>/dev/null; then echo "ok   $4"; else echo "FAIL $4 (wanted \"$3\"; log: target/check-jar-upgrade-$1.log)"; fail=1; fi
}
want after 5 "cookie: lointain=personal" "the upgraded space keeps the cookie"
want after 6 "storage: personal" "the upgraded space keeps localStorage"
want after 7 "cookie: none" "a space that was not upgraded starts empty"
want wiped 8 "storage: personal" "a reset of the first Space keeps the sites' storage (extensions keep theirs there)"
want wiped 9 "cookie: lointain=personal" "and leaves its cookie store to the reset itself"
exit $fail
