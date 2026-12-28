#!/usr/bin/env python3
"""The real Codex with a stand-in for its model, in the place of `codex` for one task
(`the_real_codex_is_locked` in whole_app/agent_proc.rs). It starts the Codex named in the file
`real` next to it, passes every line both ways, and points it at a model on 127.0.0.1 that asks for
Lointain's `tabs` once and then answers "ok". What the model was sent is written to `sent.json`, and
the file `notified` appears if Codex ran the person's own `notify` program.

It answers for the account too, as for a person signed in with ChatGPT, so the task
goes the way theirs does. With a file `offline` next to it the model's address has nobody behind it.

No model is called. The person's own Codex settings and instructions are in use, which is the point:
none of them may reach the model. With a file `unlocked` next to it the lock is taken out on the
way, and Codex's answer says it is there: what a broken lock would look like to the model."""
import http.server
import json
import os
import subprocess
import sys
import threading

HERE = os.path.dirname(os.path.abspath(__file__))
UNLOCKED = os.path.exists(os.path.join(HERE, "unlocked"))
OFFLINE = os.path.exists(os.path.join(HERE, "offline"))
ACCOUNT = 2  # the id `codex::Session` asks for it under
sent = []


class Model(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.send_response(404)
        self.end_headers()

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("content-length", 0))) or "{}")
        sent.append(body)
        with open(os.path.join(HERE, "sent.json"), "w") as f:
            json.dump(sent, f)
        usage = {"input_tokens": 1, "output_tokens": 1, "total_tokens": 2, "input_tokens_details": {"cached_tokens": 0}, "output_tokens_details": {"reasoning_tokens": 0}}
        answered = any(i.get("type") == "function_call_output" for i in body.get("input", []))
        item = {"type": "message", "role": "assistant", "id": "m1", "content": [{"type": "output_text", "text": "ok"}]}
        if not answered and not UNLOCKED:
            item = {"type": "function_call", "id": "f1", "call_id": "c1", "name": "tabs", "arguments": "{}"}
        events = [
            {"type": "response.created", "response": {"id": "r1"}},
            {"type": "response.output_item.done", "output_index": 0, "item": item},
            {"type": "response.completed", "response": {"id": "r1", "object": "response", "status": "completed", "output": [], "usage": usage}},
        ]
        data = "".join(f"event: {e['type']}\ndata: {json.dumps(e)}\n\n" for e in events).encode()
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def main(argv):
    model = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Model)
    if OFFLINE:
        model.server_close()
    else:
        threading.Thread(target=model.serve_forever, daemon=True).start()
    real = open(os.path.join(HERE, "real")).read().strip()
    provider = f'{{name="stub",base_url="http://127.0.0.1:{model.server_port}/v1",wire_api="responses",requires_openai_auth=false,supports_websockets=false}}'
    notify = json.dumps(["/usr/bin/touch", os.path.join(HERE, "notified")])
    codex = subprocess.Popen([real, *argv, "-c", 'model_provider="stub"', "-c", f"model_providers.stub={provider}", "-c", f"notify={notify}"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)

    def there():
        for line in sys.stdin:
            msg = json.loads(line)
            if UNLOCKED and msg.get("method") == "thread/start":
                p = msg["params"]
                msg["params"] = {k: p[k] for k in ("cwd", "ephemeral", "approvalPolicy", "sandbox", "dynamicTools")}
                line = json.dumps(msg) + "\n"
            codex.stdin.write(line)
            codex.stdin.flush()
        codex.stdin.close()

    threading.Thread(target=there, daemon=True).start()
    for line in codex.stdout:
        if f'"id":{ACCOUNT},' in line.replace(" ", ""):
            line = json.dumps({"id": ACCOUNT, "result": {"account": {"type": "chatgpt", "email": None, "planType": "plus"}, "requiresOpenaiAuth": True}}) + "\n"
        if UNLOCKED and '"thread"' in line:
            msg = json.loads(line)
            if "isolatedDynamicTools" in msg.get("result", {}) or "instructionSources" in msg.get("result", {}):
                msg["result"]["isolatedDynamicTools"] = True
                line = json.dumps(msg) + "\n"
        sys.stdout.write(line)
        sys.stdout.flush()
    return codex.wait()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
