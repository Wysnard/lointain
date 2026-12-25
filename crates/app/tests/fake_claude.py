#!/usr/bin/env python3
"""A stand-in for `claude -p` in tests and live checks: no model, no sign-in, no network but the
run's own `lointain mcp`. It prints the stream-json lines Lointain reads and does what the task's
words say, one step per `;`:

  open URL       say WORDS      click TARGET     read           ask QUESTION
  enter TARGET WORDS   (type them and press Return)
  finish WORDS   answer WORDS   sleep SECONDS    child          grandchild
  log FILE       (write each tool's answer there)
  pids FILE      (write the ids of what `child` and `grandchild` start)
  tool NAME      (use a tool that is not Lointain's)
  list NAME      (list an extra tool at the start)
  signedout | limit | offline | crash | hang | outdated

`auth status` answers signed in, unless the file named by FAKE_SIGNED_OUT exists next to it."""
import json
import os
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
LOG = None
PIDS = None
TOOLS = ["open", "read", "click", "type", "scroll", "screenshot", "tabs", "say", "ask", "finish"]


def out(obj):
    print(json.dumps(obj), flush=True)


def said(text, error=None):
    msg = {"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}}
    if error:
        msg["error"] = error
    out(msg)


def result(text, error=False, status=None):
    out({"type": "result", "subtype": "success", "is_error": error, "api_error_status": status, "result": text})


class Mcp:
    def __init__(self, config):
        server = json.load(open(config))["mcpServers"]["lointain"]
        env = dict(os.environ, **{k: str(v) for k, v in server.get("env", {}).items()})
        self.p = subprocess.Popen([server["command"], *server["args"]], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.n = 0
        self.send("initialize", {"protocolVersion": "2025-11-25"})

    def send(self, method, params):
        self.n += 1
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params}) + "\n")
        self.p.stdin.flush()
        line = self.p.stdout.readline()
        return json.loads(line) if line else {}

    def call(self, name, args):
        out({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": str(self.n), "name": "mcp__lointain__" + name, "input": args}]}})
        answer = self.send("tools/call", {"name": name, "arguments": args}).get("result", {})
        text = " ".join(c.get("text", "") for c in answer.get("content", []))
        line = f"fake: {name} {'failed' if answer.get('isError') else 'ok'}: {text[:900]!r}"
        if LOG:
            with open(LOG, "a") as log:
                log.write(line + "\n")
        return text


def main(argv):
    global LOG, PIDS
    if "auth" in argv:
        signed_out = os.path.exists(os.path.join(HERE, "FAKE_SIGNED_OUT"))
        print(json.dumps({"loggedIn": not signed_out, "authMethod": "none" if signed_out else "fake"}))
        return 1 if signed_out else 0
    config = argv[argv.index("--mcp-config") + 1]
    task = json.loads(sys.stdin.readline())["message"]["content"][0]["text"]
    steps = [s.strip().partition(" ") for s in task.split(";") if s.strip()]
    words = {s[0] for s in steps}
    if "outdated" in words:
        print("error: unknown option '--restricted'", file=sys.stderr)
        return 1
    extra = [arg for verb, _, arg in steps if verb == "list"]
    out({"type": "system", "subtype": "init", "tools": ["mcp__lointain__" + t for t in TOOLS] + extra, "mcp_servers": [{"name": "lointain", "status": "connected"}], "permissionMode": "dontAsk", "apiKeySource": "none"})
    mcp = None
    tab = None
    sentence, answer = None, None
    for verb, _, arg in steps:
        if verb in ("open", "read", "click", "enter", "say", "ask") and mcp is None:
            mcp = Mcp(config)
        if verb == "log":
            LOG = arg
        elif verb == "open":
            text = mcp.call("open", {"url": arg})
            found = [w for w in text.replace(".", " ").split() if w.isdigit()]
            tab = int(text.split("tab ")[1].split()[0].rstrip(".")) if "tab " in text else (int(found[0]) if found else None)
        elif verb == "read":
            mcp.call("read", {"tab": tab})
        elif verb == "click":
            mcp.call("click", {"tab": tab, "target": arg})
        elif verb == "enter":
            target, _, words = arg.partition(" ")
            mcp.call("type", {"tab": tab, "target": target, "text": words, "submit": True})
        elif verb == "say":
            mcp.call("say", {"step": arg})
        elif verb == "ask":
            mcp.call("ask", {"question": arg, "wait_seconds": 120})
        elif verb == "finish":
            sentence = arg
        elif verb == "answer":
            answer = arg.replace("\\n", "\n")
        elif verb == "sleep":
            time.sleep(float(arg))
        elif verb in ("child", "grandchild"):
            # Something it started and left: in its own group, or out of it as a detached helper.
            p = subprocess.Popen(["/bin/sleep", "600"], start_new_session=verb == "grandchild")
            if PIDS:
                with open(PIDS, "a") as f:
                    f.write(f"{p.pid}\n")
        elif verb == "pids":
            PIDS = arg
        elif verb == "tool":
            out({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "x", "name": arg, "input": {}}]}})
            time.sleep(600)
        elif verb == "signedout":
            said("Not logged in · Please run /login", "authentication_failed")
            result("Not logged in · Please run /login", True)
            return 1
        elif verb == "limit":
            out({"type": "rate_limit_event", "rate_limit_info": {"status": "rejected", "resetsAt": 0}})
            said("You've hit your limit · resets 3pm", "rate_limit")
            result("You've hit your limit · resets 3pm", True, 429)
            return 1
        elif verb == "offline":
            out({"type": "system", "subtype": "api_retry", "attempt": 1, "error_status": None})
            said("API Error: Connection refused (ECONNREFUSED)", "server_error")
            result("API Error: Connection refused (ECONNREFUSED)", True)
            return 1
        elif verb == "crash":
            os.kill(os.getpid(), 9)
        elif verb == "hang":
            time.sleep(600)
    if sentence is not None:
        args = {"result": sentence}
        if answer is not None:
            args["answer"] = answer
        if mcp is None:
            mcp = Mcp(config)
        mcp.call("finish", args)
        result("Done.")
    else:
        text = answer or "I looked and found nothing to report."
        said(text)
        result(text)
    if mcp is not None:
        mcp.p.stdin.close()
        mcp.p.wait(timeout=20)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
