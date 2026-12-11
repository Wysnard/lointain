#!/usr/bin/env bash
# Hidden-Chromium check for PDF browser flows:
#   1. SPA popup: `window.open("about:blank", "_blank")` -> fetch PDF -> `blob:` URL -> `w.location.href`
#      returns a real window handle and `adopt_stray` adopts the `blob:` URL as a Lointain tab.
#   2. Named blank target (`window.open("about:blank", "pay")`, used by form POSTs) is NOT routed to `STRAY`.
#   3. Same-origin in-page `<a href="/guarded.pdf">` click rewrites to `#navpanes=0` AND preserves `Referer`
#      (the server returns 403 Forbidden if `Referer` is missing).
#   4. Cross-origin in-page `<a href="http://127.0.0.1:<port2>/xorigin.pdf">` click does NOT crash the
#      renderer (no `INVALID_INITIATOR_ORIGIN` / reason 213) and arrives at server 2 with `Referer`.
# Runs Chromium hidden in an isolated scratch `LOINTAIN_HOME` (no window shown, no focus taken,
# no leftover daemon or session directories).
set -uo pipefail
cd "$(dirname "$0")/.."
bin=dist/Lointain.app/Contents/MacOS/lointain
[ -x "$bin" ] || { echo "build first: scripts/bundle.sh"; exit 2; }

tmp=$(cd "$(mktemp -d /tmp/lpdf.XXXXXX)" && pwd -P)
export LOINTAIN_HOME="$tmp/home"
mkdir -p "$LOINTAIN_HOME"
log="$tmp/run.log"
srv1_log="$tmp/srv1.log"
srv2_log="$tmp/srv2.log"
port1=47189
port2=47190
sess="spa-pdf-$$"

cleanup() {
  "$bin" session stop "$sess" >/dev/null 2>&1 || true
  for _ in $(seq 1 20); do
    pgrep -f "headless-daemon $sess" >/dev/null 2>&1 || break
    sleep 0.1
  done
  pkill -f "headless-daemon $sess" 2>/dev/null || true
  [ -n "${server1:-}" ] && kill "$server1" 2>/dev/null || true
  [ -n "${server2:-}" ] && kill "$server2" 2>/dev/null || true
  rm -rf "$tmp"
}
trap cleanup EXIT

mkdir -p "$tmp/site1" "$tmp/site2"
cp crates/app/tests/pages/sample.pdf "$tmp/site1/sample.pdf"
cp crates/app/tests/pages/sample.pdf "$tmp/site1/guarded.pdf"
cp crates/app/tests/pages/sample.pdf "$tmp/site2/xorigin.pdf"

cat > "$tmp/site1/spa.html" <<HTML
<!doctype html>
<html>
<body>
<button id="open" onclick="openPdf()">Open PDF</button>
<button id="named" onclick="openNamed()">Open Named</button>
<a id="inpage" href="/guarded.pdf">In-page guarded PDF link</a>
<a id="xorigin" href="http://127.0.0.1:${port2}/xorigin.pdf">Cross-origin PDF link</a>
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

cat > "$tmp/serve.py" <<'PY'
import sys, os
from http.server import HTTPServer, SimpleHTTPRequestHandler

port, root, log_path = int(sys.argv[1]), sys.argv[2], sys.argv[3]
os.chdir(root)

class Handler(SimpleHTTPRequestHandler):
    def do_GET(self):
        ref = self.headers.get("Referer")
        with open(log_path, "a") as f:
            f.write(f"GET {self.path} referer={ref}\n")
        if self.path.split("?")[0] in ("/guarded.pdf", "/xorigin.pdf") and not ref:
            self.send_response(403)
            self.send_header("Content-Type", "text/plain")
            self.end_headers()
            self.wfile.write(b"403 missing Referer")
            return
        super().do_GET()
    def log_message(self, fmt, *args):
        pass

HTTPServer(("127.0.0.1", port), Handler).serve_forever()
PY

python3 -I "$tmp/serve.py" "$port1" "$tmp/site1" "$srv1_log" >/dev/null 2>&1 &
server1=$!; disown "$server1" 2>/dev/null || true
python3 -I "$tmp/serve.py" "$port2" "$tmp/site2" "$srv2_log" >/dev/null 2>&1 &
server2=$!; disown "$server2" 2>/dev/null || true
for _ in $(seq 1 50); do
  curl -s -o /dev/null "http://127.0.0.1:$port1/spa.html" && curl -s -o /dev/null "http://127.0.0.1:$port2/" && break
  sleep 0.1
done

# 1. Unnamed blank popup -> blob: PDF must succeed and be adopted by adopt_stray.
out=$(LOINTAIN_DEBUG=1 LOINTAIN_TEST_POPUPS=1 "$bin" --headless eval \
  --url "http://127.0.0.1:$port1/spa.html" \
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
  --url "http://127.0.0.1:$port1/spa.html" \
  "document.getElementById('named').click(); new Promise(r => setTimeout(() => r(document.getElementById('status').textContent), 800))" \
  2>"$log")

if grep -q '\[stray\] adopt' "$log"; then
  echo "FAIL spa-pdf: named blank target 'pay' was unexpectedly adopted via STRAY" >&2
  grep '\[stray\]' "$log" >&2
  exit 1
fi

# 3. Same-origin user click on <a href="/guarded.pdf"> in a headless session:
#    must arrive with Referer (no 403) AND rewrite to #navpanes=0.
: > "$srv1_log"
"$bin" --headless --session "$sess" goto "http://127.0.0.1:$port1/spa.html" >/dev/null 2>"$log"
"$bin" --headless --session "$sess" click "#inpage" >/dev/null 2>>"$log"
sleep 1.2
href=$("$bin" --headless --session "$sess" eval "location.href" 2>>"$log" || true)

if ! grep -q "GET /guarded.pdf referer=http://127.0.0.1:$port1/spa.html" "$srv1_log"; then
  echo "FAIL spa-pdf: same-origin click on /guarded.pdf dropped Referer (server log: $(cat "$srv1_log"))" >&2
  tail -20 "$log" >&2
  exit 1
fi
if ! printf '%s\n' "$href" | grep -q "/guarded.pdf#navpanes=0"; then
  echo "FAIL spa-pdf: same-origin click on /guarded.pdf did not rewrite to #navpanes=0 (href=$href)" >&2
  exit 1
fi

# 4. Cross-origin user click on <a href="http://127.0.0.1:$port2/xorigin.pdf">:
#    must NOT crash renderer (no reason 213) and must reach server 2 with Referer.
: > "$srv2_log"
"$bin" --headless --session "$sess" goto "http://127.0.0.1:$port1/spa.html" >/dev/null 2>>"$log"
"$bin" --headless --session "$sess" click "#xorigin" >/dev/null 2>>"$log"
sleep 1.2
href2=$("$bin" --headless --session "$sess" eval "location.href" 2>>"$log" || true)
"$bin" session stop "$sess" >/dev/null 2>&1 || true

if ! grep -q "GET /xorigin.pdf referer=http://127.0.0.1:$port1/" "$srv2_log"; then
  echo "FAIL spa-pdf: cross-origin click on /xorigin.pdf did not reach server 2 with Referer (server2 log: $(cat "$srv2_log"))" >&2
  exit 1
fi
if ! printf '%s\n' "$href2" | grep -q "http://127.0.0.1:$port2/xorigin.pdf"; then
  echo "FAIL spa-pdf: cross-origin click on /xorigin.pdf did not navigate cleanly (href2=$href2)" >&2
  exit 1
fi

echo "ok   spa-pdf: blob PDF adopted; named target untouched ($out2); same-origin click kept Referer + #navpanes=0; cross-origin click kept Referer with no crash"
