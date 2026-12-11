#!/usr/bin/env bash
# Hidden-Chromium check for PDF browser flows:
#   1. SPA popup: `window.open("about:blank", "_blank")` -> fetch PDF -> `blob:` URL -> `w.location.href`
#      returns a real window handle and `adopt_stray` adopts the `blob:` URL as a Lointain tab.
#   2. Named blank target (`window.open("about:blank", "pay")`, used by form POSTs) is NOT routed to `STRAY`.
#   3. In-page `<a href="/guarded.pdf">` click rewrites to `#navpanes=0` AND preserves the `Referer` header
#      (the server returns 403 Forbidden if `Referer` is missing, so this fails if Referer is dropped).
# Runs Chromium hidden (no window shown, no focus taken).
set -uo pipefail
cd "$(dirname "$0")/.."
bin=dist/Lointain.app/Contents/MacOS/lointain
[ -x "$bin" ] || { echo "build first: scripts/bundle.sh"; exit 2; }

tmp=$(mktemp -d)
log=$(mktemp)
srvlog=$(mktemp)
port=47189
trap 'kill ${server:-} 2>/dev/null || true; rm -rf "$tmp" "$log" "$srvlog"' EXIT

cp crates/app/tests/pages/sample.pdf "$tmp/sample.pdf"
cp crates/app/tests/pages/sample.pdf "$tmp/guarded.pdf"
cat > "$tmp/spa.html" <<'HTML'
<!doctype html>
<html>
<body>
<button id="open" onclick="openPdf()">Open PDF</button>
<button id="named" onclick="openNamed()">Open Named</button>
<a id="inpage" href="/guarded.pdf">In-page guarded PDF link</a>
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

python3 -I - "$port" "$tmp" "$srvlog" <<'PY' &
import sys, os
from http.server import HTTPServer, SimpleHTTPRequestHandler

port, root, log_path = int(sys.argv[1]), sys.argv[2], sys.argv[3]
os.chdir(root)

class Handler(SimpleHTTPRequestHandler):
    def do_GET(self):
        ref = self.headers.get("Referer")
        with open(log_path, "a") as f:
            f.write(f"GET {self.path} referer={ref}\n")
        if self.path.split("?")[0] == "/guarded.pdf" and not ref:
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

# 3. Real user click on <a href="/guarded.pdf"> in a headless session: must arrive with Referer
#    (no 403) AND rewrite to #navpanes=0.
: > "$srvlog"
sess="spa-pdf-$$"
"$bin" --headless --session "$sess" goto "http://127.0.0.1:$port/spa.html" >/dev/null 2>"$log"
"$bin" --headless --session "$sess" click "#inpage" >/dev/null 2>>"$log"
sleep 1.2
href=$("$bin" --headless --session "$sess" eval "location.href" 2>>"$log" || true)
"$bin" --headless --session "$sess" close >/dev/null 2>&1 || true

if ! grep -q "GET /guarded.pdf referer=http://127.0.0.1:$port/spa.html" "$srvlog"; then
  echo "FAIL spa-pdf: in-page click on /guarded.pdf dropped Referer (server log: $(cat "$srvlog"))" >&2
  exit 1
fi
if ! printf '%s\n' "$href" | grep -q "/guarded.pdf#navpanes=0"; then
  echo "FAIL spa-pdf: in-page click on /guarded.pdf did not rewrite to #navpanes=0 (href=$href)" >&2
  exit 1
fi

echo "ok   spa-pdf: blob PDF adopted via STRAY; named target 'pay' untouched ($out2); in-page click kept Referer and rewrote to #navpanes=0"
