# A tab with unsaved work closed with ⌘W, its "Leave site?" answered Cancel: does its page keep running with no tab (a ghost)?
# The page pings a logging server every 500 ms; the hook counts pings in the 6 s after the close.
NAME=39-ghost-page; SECS=20; URL="$PAGES/home.html"
GPORT=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
HOOK="python3 -I -u -c 'import http.server,sys,time
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def do_GET(s):
        print(\"%.2f %s\" % (time.time(), s.path), flush=True); s.send_response(204); s.end_headers()
http.server.HTTPServer((\"127.0.0.1\", $GPORT), H).serve_forever()'"
POKE="3:open=$PAGES/break/beacon.html?to=http://127.0.0.1:$GPORT,5:click-page,6:key=cmd+w,6.2:title-from=Date.now(),7:click-dialog=cancel,7.5:dump,8:state?,8.5:windows=after,14:dump,14.5:check?,15:key=cmd+shift+t,17:dump"
