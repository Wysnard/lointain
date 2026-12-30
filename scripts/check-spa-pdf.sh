#!/usr/bin/env bash
# Hidden-Chromium check for PDF browser flows:
#   1. SPA popup: `window.open("about:blank", "_blank")` -> fetch PDF -> `blob:` URL -> `w.location.href`
#      returns a real window handle and `adopt_stray` adopts the `blob:` URL as a Lointain tab.
#   2. Named blank target (`window.open("about:blank", "pay")`, used by form POSTs) is NOT routed to `STRAY`.
#   3. Same-origin in-page `<a href="/guarded.pdf">` click preserves `Referer` (no 403) and loads cleanly.
#   4. Cross-origin in-page `<a href="http://127.0.0.1:<port2>/xorigin.pdf">` click preserves `Referer`
#      and loads cleanly with zero renderer crash.
#   5. Sandboxed page (`Content-Security-Policy: sandbox allow-scripts allow-top-navigation`) clicking
#      a same-origin `<a href="/sample.pdf">` loads cleanly with zero renderer crash (no reason 213).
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
port1=$(python3 -I -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
port2=$(python3 -I -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
sess="spa-pdf-$$"

cleanup() {
  for s in "$sess" "${sess2:-}"; do
    [ -n "$s" ] || continue
    "$bin" session stop "$s" >/dev/null 2>&1 || true
    for _ in $(seq 1 20); do
      pgrep -f "headless-daemon $s" >/dev/null 2>&1 || break
      sleep 0.1
    done
    pkill -f "headless-daemon $s" 2>/dev/null || true
  done
  [ -n "${server1:-}" ] && kill "$server1" 2>/dev/null || true
  [ -n "${server2:-}" ] && kill "$server2" 2>/dev/null || true
  rm -rf "$tmp"
}
trap cleanup EXIT

mkdir -p "$tmp/site1" "$tmp/site2"
cp crates/app/tests/pages/sample.pdf "$tmp/site1/sample.pdf"
cp crates/app/tests/pages/sample.pdf "$tmp/site1/guarded.pdf"
cp crates/app/tests/pages/sample.pdf "$tmp/site1/sb.pdf"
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

cat > "$tmp/site1/loading.html" <<'HTML'
<!doctype html><html><body>Loading PDF…</body></html>
HTML

cat > "$tmp/site1/sbb-flow.html" <<'HTML'
<!doctype html>
<html><body>
<button id="btn">Billets en PDF</button>
<script>
document.getElementById('btn').onclick = () => {
  const w = window.open('loading.html');
  if (!w) return;
  fetch('/sample.pdf').then(r => r.blob()).then(b => {
    const u = URL.createObjectURL(b);
    w.location.href = u;
  });
};
setTimeout(() => document.getElementById('btn').click(), 1200);
</script>
</body></html>
HTML

cat > "$tmp/site1/sandbox.html" <<'HTML'
<!doctype html>
<html>
<body>
<a id="sbpdf" href="/sb.pdf">Sandboxed PDF link</a>
</body>
</html>
HTML

cat > "$tmp/serve.py" <<'PY'
import sys, os
from http.server import ThreadingHTTPServer, SimpleHTTPRequestHandler

port, root, log_path = int(sys.argv[1]), sys.argv[2], sys.argv[3]
os.chdir(root)

class Handler(SimpleHTTPRequestHandler):
    def end_headers(self):
        if self.path.split("?")[0] == "/sandbox.html":
            self.send_header("Content-Security-Policy", "sandbox allow-scripts allow-top-navigation")
        super().end_headers()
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

ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
PY

python3 -I "$tmp/serve.py" "$port1" "$tmp/site1" "$srv1_log" >/dev/null 2>&1 &
server1=$!; disown "$server1" 2>/dev/null || true
python3 -I "$tmp/serve.py" "$port2" "$tmp/site2" "$srv2_log" >/dev/null 2>&1 &
server2=$!; disown "$server2" 2>/dev/null || true
ready=0
for _ in $(seq 1 50); do
  if curl -sf -o /dev/null "http://127.0.0.1:$port1/spa.html" && curl -sf -o /dev/null "http://127.0.0.1:$port2/"; then
    ready=1
    break
  fi
  sleep 0.1
done
if [ "$ready" -ne 1 ]; then
  echo "FAIL spa-pdf: local HTTP servers failed to bind on ports $port1 / $port2" >&2
  exit 1
fi

# 1. Unnamed blank popup -> blob: PDF must succeed and be adopted by adopt_stray.
if ! out=$(LOINTAIN_DEBUG=1 LOINTAIN_TEST_POPUPS=1 "$bin" --headless eval \
  --url "http://127.0.0.1:$port1/spa.html" \
  "document.getElementById('open').click(); new Promise(r => setTimeout(() => r(document.getElementById('status').textContent), 2500))" \
  2>"$log"); then
  echo "FAIL spa-pdf: headless eval for unnamed popup exited non-zero (got: $out)" >&2
  tail -20 "$log" >&2
  exit 1
fi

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
if ! out2=$(LOINTAIN_DEBUG=1 LOINTAIN_TEST_POPUPS=1 "$bin" --headless eval \
  --url "http://127.0.0.1:$port1/spa.html" \
  "document.getElementById('named').click(); new Promise(r => setTimeout(() => r(document.getElementById('status').textContent), 800))" \
  2>"$log"); then
  echo "FAIL spa-pdf: headless eval for named target exited non-zero (got: $out2)" >&2
  tail -20 "$log" >&2
  exit 1
fi

if ! printf '%s\n' "$out2" | grep -q 'NAMED:CANCELLED'; then
  echo "FAIL spa-pdf: named blank target 'pay' was expected to be cancelled (not adopted via STRAY), got: $out2" >&2
  tail -20 "$log" >&2
  exit 1
fi
if grep -q '\[stray\] adopt' "$log"; then
  echo "FAIL spa-pdf: named blank target 'pay' was unexpectedly adopted via STRAY" >&2
  grep '\[stray\]' "$log" >&2
  exit 1
fi

# 3. Same-origin user click on <a href="/guarded.pdf"> in a headless session:
#    must arrive with Referer (no 403) and navigate cleanly.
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
if ! printf '%s\n' "$href" | grep -q "/guarded.pdf"; then
  echo "FAIL spa-pdf: same-origin click on /guarded.pdf did not navigate cleanly (href=$href)" >&2
  exit 1
fi

# 4. Cross-origin user click on <a href="http://127.0.0.1:$port2/xorigin.pdf">:
#    must arrive at server 2 with Referer and navigate cleanly with no crash.
: > "$srv2_log"
"$bin" --headless --session "$sess" goto "http://127.0.0.1:$port1/spa.html" >/dev/null 2>>"$log"
"$bin" --headless --session "$sess" click "#xorigin" >/dev/null 2>>"$log"
sleep 1.2
href2=$("$bin" --headless --session "$sess" eval "location.href" 2>>"$log" || true)

if ! grep -q "GET /xorigin.pdf referer=http://127.0.0.1:$port1/" "$srv2_log"; then
  echo "FAIL spa-pdf: cross-origin click on /xorigin.pdf did not reach server 2 with Referer (server2 log: $(cat "$srv2_log"))" >&2
  exit 1
fi
if ! printf '%s\n' "$href2" | grep -q "http://127.0.0.1:$port2/xorigin.pdf"; then
  echo "FAIL spa-pdf: cross-origin click on /xorigin.pdf did not navigate cleanly (href2=$href2)" >&2
  exit 1
fi

# 5. Sandboxed page clicking a same-origin PDF link: must load cleanly with no reason 213 crash.
: > "$srv1_log"
sess2="spa-pdf-sb-$$"
"$bin" --headless --session "$sess2" goto "http://127.0.0.1:$port1/sandbox.html" >/dev/null 2>>"$log"
"$bin" --headless --session "$sess2" click "#sbpdf" >/dev/null 2>>"$log"
sleep 1.2
href3=$("$bin" --headless --session "$sess2" eval "location.href" 2>>"$log" || true)
"$bin" session stop "$sess2" >/dev/null 2>&1 || true

if ! grep -q "GET /sb.pdf " "$srv1_log"; then
  echo "FAIL spa-pdf: sandboxed click on /sb.pdf did not reach server (href3=$href3, server log: $(cat "$srv1_log"))" >&2
  tail -20 "$log" >&2
  exit 1
fi
if ! printf '%s\n' "$href3" | grep -q "http://127.0.0.1:$port1/sb.pdf"; then
  echo "FAIL spa-pdf: sandboxed click on /sb.pdf did not navigate cleanly (href3=$href3)" >&2
  exit 1
fi

# 6. Cold-start Finder "Open With" (`open -n -g -W -a dist/Lointain.app <pdf>` in background mode):
#    must open the PDF in a tab without taking focus.
cp crates/app/tests/pages/sample.pdf "$tmp/Cold Start Report.pdf"
cold_err="$tmp/cold.err"
LOINTAIN_BACKGROUND=1 LOINTAIN_MOCK_KEYCHAIN=1 LOINTAIN_MUTE=1 LOINTAIN_FRESH=1 \
  LOINTAIN_HOME="$tmp/cold-home" LOINTAIN_EXTENSIONS="" \
  LOINTAIN_POKE="6:dump,7:quit" \
  open -n -g -W -a "$PWD/dist/Lointain.app" "$tmp/Cold Start Report.pdf" \
  --stderr "$cold_err" --stdout /dev/null

if ! grep -q 'tabs=1 ' "$cold_err" || ! grep -q 'Lointain Sample Document' "$cold_err"; then
  echo "FAIL spa-pdf: cold-start Finder Open With did not open PDF tab" >&2
  grep -E 'poke|link from another app|background' "$cold_err" >&2
  exit 1
fi
if ! grep -q 'background: took_focus=false' "$cold_err"; then
  echo "FAIL spa-pdf: cold-start background check unexpectedly took focus" >&2
  exit 1
fi

# 7. Full background-app SBB flow (`window.open('loading.html')` -> fetch PDF -> `w.location.href = blobUrl`):
#    must adopt into a real Lointain tab (`tabs=2`) and render the PDF (`Lointain Sample Document`)
#    without taking focus.
sbb_err="$tmp/sbb.err"
LOINTAIN_DEBUG=1 LOINTAIN_BACKGROUND=1 LOINTAIN_MOCK_KEYCHAIN=1 LOINTAIN_MUTE=1 LOINTAIN_FRESH=1 \
  LOINTAIN_TEST_POPUPS=1 LOINTAIN_HOME="$tmp/sbb-home" LOINTAIN_EXTENSIONS="" \
  LOINTAIN_POKE="1:open=http://127.0.0.1:$port1/sbb-flow.html,7:dump,8:quit" \
  "$bin" 2>"$sbb_err"

if ! grep -q 'tabs=2 ' "$sbb_err" || ! grep -q 'Lointain Sample Document' "$sbb_err"; then
  echo "FAIL spa-pdf: loading.html -> blob PDF did not render in a Lointain tab" >&2
  grep -E '\[stray\]|\[poke\]|background:' "$sbb_err" >&2
  exit 1
fi
if ! grep -q 'background: took_focus=false' "$sbb_err"; then
  echo "FAIL spa-pdf: sbb-flow background check unexpectedly took focus" >&2
  exit 1
fi

echo "ok   spa-pdf: blob PDF adopted; named target untouched ($out2); same-origin, cross-origin, sandboxed, cold-start Finder, and SBB loading.html -> blob PDF tab opens all succeeded with zero crashes"
