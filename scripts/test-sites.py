#!/usr/bin/env python3
"""The sites the live checks visit, served from this Mac: no check reaches the real ones.

Each page in crates/app/tests/pages/sites is named after its site, and is the answer to every
address there (favicons are 404). Any other site is a 404. Lointain opens them at their real
addresses: LOINTAIN_TEST_SITES (debug builds only, `test_sites_switches` in
crates/engine/src/lib.rs) sends all of its web traffic here.

Started by scripts/test-sites.sh. Prints one line for LOINTAIN_TEST_SITES once it listens,
"HTTPS_PORT,HTTP_PORT,KEY": KEY is the hash of the one key Lointain takes as valid, made for this
run and kept in a folder that is gone before the line is printed. Ends with the script that
started it.
"""
import base64, hashlib, http.server, os, ssl, subprocess, sys, tempfile, threading, time

PAGES = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../crates/app/tests/pages/sites")
SITES = {f[: -len(".html")]: open(os.path.join(PAGES, f), "rb").read() for f in os.listdir(PAGES) if f.endswith(".html")}
UNTRUSTED = "expired.badssl.com"  # its certificate has another key: Chromium refuses it
HTTP_ONLY = "http.badssl.com"  # no https there, so Chromium keeps to http


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    timeout = 30

    def do_GET(self):
        page = SITES.get(self.headers.get("Host", "").split(":")[0])
        found = page is not None and not self.path.startswith("/favicon.ico")
        if "Special:Random" in self.path:
            time.sleep(0.4)  # a page still loading when its tab is closed
        body = page if found else b"not a test site"
        self.send_response(200 if found else 404)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)

    do_HEAD = do_GET

    def log_message(self, *args):
        pass


class Server(http.server.ThreadingHTTPServer):
    tls = None

    def finish_request(self, request, address):
        # The handshake runs on the connection's own thread, so a slow one holds up no other.
        if self.tls:
            request.settimeout(10)
            request = self.tls.wrap_socket(request, server_side=True)
        try:
            super().finish_request(request, address)
        finally:
            if self.tls:
                request.close()

    def handle_error(self, request, address):
        pass  # a page closed while it loads, a refused certificate: what the checks are about


def certificate(folder, name):
    """A new self-signed certificate: its TLS context, and the hash Chromium knows its key by."""
    key, cert = os.path.join(folder, name + ".key"), os.path.join(folder, name + ".crt")
    subprocess.run(["/usr/bin/openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2",
                    "-subj", "/CN=Lointain test sites", "-keyout", key, "-out", cert], check=True, capture_output=True)
    public = subprocess.run(["/usr/bin/openssl", "x509", "-in", cert, "-noout", "-pubkey"], check=True, capture_output=True, text=True).stdout
    der = base64.b64decode("".join(l for l in public.splitlines() if not l.startswith("-")))
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(cert, key)
    return context, base64.b64encode(hashlib.sha256(der).digest()).decode()


def parse_watch_pid_file(argv):
    for i, a in enumerate(argv[1:], 1):
        if a == "--watch-pid-file" and i + 1 < len(argv):
            return argv[i + 1]
    return None


watch_pid_file = parse_watch_pid_file(sys.argv)
parent = os.getppid()
with tempfile.TemporaryDirectory() as folder:
    good, pin = certificate(folder, "good")
    other, _ = certificate(folder, "other")


def by_name(sock, name, context):
    if name == HTTP_ONLY:
        return ssl.ALERT_DESCRIPTION_UNRECOGNIZED_NAME
    if name == UNTRUSTED:
        sock.context = other


good.sni_callback = by_name
secure, plain = Server(("127.0.0.1", 0), Handler), Server(("127.0.0.1", 0), Handler)
secure.tls = good
for server in (secure, plain):
    threading.Thread(target=server.serve_forever, daemon=True).start()
print(f"{secure.server_port},{plain.server_port},{pin}", flush=True)

if watch_pid_file:
    # Stay alive for the lifetime of the session's app PID (written right after start launches it).
    app_pid = None
    deadline = time.monotonic() + 30.0
    while app_pid is None and time.monotonic() < deadline:
        try:
            raw = open(watch_pid_file).read().strip()
            if raw.isdigit():
                app_pid = int(raw)
                break
        except OSError:
            pass
        time.sleep(0.1)
    if app_pid is None:
        sys.exit(0)
    while True:
        try:
            os.kill(app_pid, 0)
        except OSError:
            break
        time.sleep(0.5)
    sys.exit(0)

while os.getppid() == parent:
    time.sleep(1)
sys.exit(0)
