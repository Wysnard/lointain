# Shared helpers for scenario files (sourced by scripts/break-live.sh before each scenario).
# seq_steps START GAP step... -> "START:step1,START+GAP:step2,..."
seq_steps() { local t=$1 g=$2; shift 2; local out="" s; for s in "$@"; do out="$out${out:+,}$(printf '%.2f' "$t"):$s"; t=$(echo "$t + $g" | bc -l); done; printf '%s' "$out"; }
# rep N STEP -> STEP repeated N times (for seq_steps)
rep() { local i; for ((i = 0; i < $1; i++)); do printf '%s\n' "$2"; done; }
b64() { printf '%s' "$1" | base64 | tr -d '\n'; }
# beacon_server PORT AFTER: a server for break/beacon.html's pings, run as a HOOK. It prints each ping, and "GHOST"
# for one arriving more than AFTER seconds after the hook started (a page that should be gone by then).
beacon_server() { printf '%s' "python3 -I -u -c 'import http.server,time
t0=time.time()
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def do_GET(s):
        late=time.time()-t0>$2
        print(\"%.2f %s%s\" % (time.time()-t0, s.path, \" GHOST\" if late else \"\"), flush=True); s.send_response(204); s.end_headers()
http.server.HTTPServer((\"127.0.0.1\", $1), H).serve_forever()'"; }
free_port() { python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])'; }
