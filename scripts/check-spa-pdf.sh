#!/usr/bin/env bash
# Hidden-Chromium check for SPA PDF previews: a page calls `window.open("about:blank", "_blank")`,
# fetches a PDF, creates a `blob:` URL, and navigates the new window to that `blob:` URL (as SBB
# and other ticket/invoice portals do). Verifies that `window.open` returns a real handle (not null)
# and `adopt_stray` hands the `blob:` URL to Lointain as a tab, while a named blank target
# (`window.open("about:blank", "pay")`, used by form POSTs) is NOT routed to `STRAY`.
# Runs Chromium hidden (no window shown, no focus taken).
set -uo pipefail
cd "$(dirname "$0")/.."
bin=dist/Lointain.app/Contents/MacOS/lointain
[ -x "$bin" ] || { echo "build first: scripts/bundle.sh"; exit 2; }

tmp=$(mktemp -d)
log=$(mktemp)
port=47189
trap 'kill ${server:-} 2>/dev/null || true; rm -rf "$tmp" "$log"' EXIT

cp crates/app/tests/pages/sample.pdf "$tmp/sample.pdf"
cat > "$tmp/spa.html" <<'HTML'
<!doctype html>
<html>
<body>
<button id="open" onclick="openPdf()">Open PDF</button>
<button id="named" onclick="openNamed()">Open Named</button>
<a id="inpage" href="/sample.pdf">In-page PDF link</a>
<div id="status">idle</div>
<script>
function openPdf() {
  const w = window.open('about:blank', '_blank');
  if (!w) {
    document.getElementById('status').textContent = 'SPA:NULL';
    return;
  }
  document.getElementById('status').textContent = 'SPA:OPENED';
  fetch('/sample.pdf').then(r => r.blob()).then(b => {
    const u = URL.createObjectURL(b);
    w.location.href = u;
  });
}
function openNamed() {
  const w = window.open('about:blank', 'pay');
  document.getElementById('status').textContent = w ? 'NAMED:OPENED' : 'NAMED:CANCELLED';
}
</script>
</body>
</html>
HTML

python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$tmp" >/dev/null 2>&1 &
server=$!
for _ in $(seq 1 50); do curl -s -o /dev/null "http://127.0.0.1:$port/spa.html" && break; sleep 0.1; done

# 1. Unnamed blank popup -> blob: PDF must succeed and be adopted by adopt_stray.
out=$(LOINTAIN_DEBUG=1 LOINTAIN_TEST_POPUPS=1 "$bin" --headless eval \
  --url "http://127.0.0.1:$port/spa.html" \
  "document.getElementById('open').click(); new Promise(r => setTimeout(() => r(document.getElementById('status').textContent), 2500))" \
  2>"$log")

if ! printf '%s\n' "$out" | grep -q 'SPA:OPENED'; then
  echo "FAIL spa-pdf: window.open('about:blank', '_blank') did not return a window (got: $out)" >&2
  tail -20 "$log" >&2
  exit 1
fi
if ! grep -q '\[stray\] adopt .*url=blob:http://127.0.0.1:' "$log"; then
  echo "FAIL spa-pdf: adopt_stray did not adopt the blob: PDF URL" >&2
  grep -E '\[stray\]|\[popup\]|blob:' "$log" | tail -20 >&2
  exit 1
fi

# 2. Named blank target ("pay") must NOT enter STRAY (preserves form POST target behavior).
: > "$log"
out2=$(LOINTAIN_DEBUG=1 LOINTAIN_TEST_POPUPS=1 "$bin" --headless eval \
  --url "http://127.0.0.1:$port/spa.html" \
  "document.getElementById('named').click(); new Promise(r => setTimeout(() => r(document.getElementById('status').textContent), 800))" \
  2>"$log")

if grep -q '\[stray\] adopt' "$log"; then
  echo "FAIL spa-pdf: named blank target 'pay' was unexpectedly adopted via STRAY" >&2
  grep '\[stray\]' "$log" >&2
  exit 1
fi

# 3. Same-tab in-page <a href="/sample.pdf"> click must be rewritten to #navpanes=0 by on_before_browse.
: > "$log"
out3=$(LOINTAIN_DEBUG=1 "$bin" --headless eval \
  --url "http://127.0.0.1:$port/spa.html" \
  "document.getElementById('inpage').click(); new Promise(r => setTimeout(() => r('clicked'), 1500))" \
  2>"$log")

if ! grep -q "sample.pdf#navpanes=0" "$log" && ! LOINTAIN_DEBUG=1 "$bin" --headless eval --url "http://127.0.0.1:$port/sample.pdf" "location.hash" 2>/dev/null | grep -q "#navpanes=0"; then
  echo "FAIL spa-pdf: in-page PDF navigation did not receive #navpanes=0 (out3=$out3)" >&2
  tail -20 "$log" >&2
  exit 1
fi

echo "ok   spa-pdf: window.open('about:blank', '_blank') -> blob: PDF adopted via STRAY; named target 'pay' untouched ($out2); in-page PDF navigation rewrites to #navpanes=0"
