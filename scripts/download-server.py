# A tiny local server for check-live.sh run 1j: /file.zip sends 6 MB slowly as an attachment.
import http.server, sys, time
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        if self.path.startswith('/file'):
            n = 6_000_000
            self.send_response(200)
            self.send_header('Content-Type', 'application/zip')
            self.send_header('Content-Disposition', 'attachment; filename="Quarterly report.zip"')
            self.send_header('Content-Length', str(n))
            self.end_headers()
            chunk = b'\0' * 200_000
            for _ in range(n // len(chunk)):
                self.wfile.write(chunk); self.wfile.flush(); time.sleep(0.1)
        else:
            body = b'<!doctype html><title>Downloads test</title><a id=a href="/file.zip">Get the report</a>'
            self.send_response(200); self.send_header('Content-Type','text/html'); self.send_header('Content-Length',str(len(body))); self.end_headers(); self.wfile.write(body)
http.server.ThreadingHTTPServer(('127.0.0.1', int(sys.argv[1])), H).serve_forever()
