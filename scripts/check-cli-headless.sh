#!/usr/bin/env bash
# End-to-end headless Chromium test for the `lointain` CLI (takes NO focus).
# Run after `scripts/bundle.sh`.
set -euo pipefail
cd "$(dirname "$0")/.."

BIN="$PWD/dist/Lointain.app/Contents/MacOS/lointain"
if [[ ! -x "$BIN" ]]; then
  echo "missing $BIN — run scripts/bundle.sh first" >&2
  exit 2
fi

HOME_TMP=$(cd "$(mktemp -d)" && pwd -P)
PORT=47189
python3 -m http.server "$PORT" --bind 127.0.0.1 --directory crates/app/tests/pages >/dev/null 2>&1 &
SRV_PID=$!

cleanup() {
  LOINTAIN_HOME="$HOME_TMP" "$BIN" session stop-all >/dev/null 2>&1 || true
  kill "$SRV_PID" >/dev/null 2>&1 || true
  rm -rf "$HOME_TMP"
}
trap cleanup EXIT
sleep 0.3

export LOINTAIN_HOME="$HOME_TMP"
URL="http://127.0.0.1:$PORT/home.html"

echo "==> 1. one-shot --headless text"
TEXT=$("$BIN" --headless text "$URL")
grep -q "An orbit, a second orbit" <<<"$TEXT"
echo "    ok: text extracted"

echo "==> 2. one-shot --headless snapshot --json"
SNAP=$("$BIN" --headless --json snapshot "$URL")
python3 -c '
import json, sys
d = json.loads(sys.argv[1])
assert d["title"] == "Lointain test home", d
links = [n for n in d["nodes"] if n.get("role") == "link"]
assert len(links) == 1 and links[0]["ref"] == "e1" and links[0]["name"] == "Next page", links
' "$SNAP"
echo "    ok: snapshot JSON + @e1 ref verified"

echo "==> 3. one-shot --headless screenshot"
SHOT="$HOME_TMP/shot.png"
"$BIN" --headless screenshot "$URL" -o "$SHOT" >/dev/null
python3 -c '
import sys
b = open(sys.argv[1], "rb").read()
assert b[:8] == b"\x89PNG\r\n\x1a\n" and len(b) > 500, len(b)
' "$SHOT"
echo "    ok: valid PNG screenshot ($(wc -c < "$SHOT" | tr -d ' ') bytes)"

echo "==> 4. persistent --session e2e: goto -> snapshot -> click @e1 -> wait -> eval -> scroll -> stop"
"$BIN" --session e2e goto "$URL" >/dev/null
S_SNAP=$("$BIN" --session e2e snapshot)
grep -q '\[@e1\]' <<<"$S_SNAP"
"$BIN" --session e2e click @e1 >/dev/null
"$BIN" --session e2e wait --url next.html >/dev/null
TITLE=$("$BIN" --session e2e eval "document.title")
[[ -n "$TITLE" ]]
"$BIN" --session e2e scroll down 100 >/dev/null
S_LIST=$("$BIN" --json session list)
grep -q '"e2e"' <<<"$S_LIST"
"$BIN" session stop e2e >/dev/null
echo "    ok: persistent session full interactive loop passed (next title: $TITLE)"

echo "PASS: all headless CLI E2E checks succeeded"
