#!/usr/bin/env bash
# Extensions in space cookie jars, the Chromium side: loads the content-script extension in
# crates/app/tests/pages/ext-jar-mark as the live app loads config.toml's extensions, opens
# cookie.html in jar 0 (the original profile) and in jar 1 (a space's own profile), and checks
# both pages carry the extension's mark ("ext cookie: none"). Hidden Chromium in a process that
# cannot become the active app: agents may run it (no focus, about 10 s, no network).
# What it does not show: extension storage, settings and Web Store installs are per profile
# (see jars.rs in docs/agents/code-map.md).
# Usage: scripts/bundle.sh && scripts/check-jar-extensions.sh
set -uo pipefail
cd "$(dirname "$0")/.."
[ -x dist/Lointain.app/Contents/MacOS/lointain ] || { echo "build first: scripts/bundle.sh"; exit 2; }
mkdir -p target
script=target/check-jar-extensions.script
out=target/check-jar-extensions.jsonl
page=http://127.0.0.1:47183/cookie.html
cat >"$script" <<JSON
{"format":1}
{"got":"Ready"}
{"sent":{"CreateTab":{"tab":3,"url":"$page"}}}
{"sent":{"CreateTab":{"tab":4,"url":"$page","jar":1}}}
JSON
rm -f "$out"
LOINTAIN_HIDDEN_EXTENSIONS="$PWD/crates/app/tests/pages/ext-jar-mark" scripts/check-traces.sh --record "$script" "$out" >target/check-jar-extensions.log 2>&1
fail=0
for tab in 3 4; do
  if grep -q "\"Title\":\[$tab,\"ext cookie: none\"\]" "$out" 2>/dev/null; then
    echo "ok   jar $((tab - 3)): the extension's content script ran (tab $tab)"
  else
    echo "FAIL jar $((tab - 3)): no extension mark on tab $tab (log: target/check-jar-extensions.log)"
    fail=1
  fi
done
exit $fail
