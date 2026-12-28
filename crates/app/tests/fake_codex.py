#!/usr/bin/env python3
"""A stand-in for `codex app-server` in tests and live checks: no model, no sign-in, no network but
what the run's tools do. It answers the requests Lointain makes as Codex 0.180.0 does, and does what
the task's words say, one step per `;`:

  open URL       say WORDS      click TARGET     read           ask QUESTION
  finish WORDS   answer WORDS   sleep SECONDS    child          grandchild
  log FILE       (write each tool's answer there)
  pids FILE      (write the ids of what `child` and `grandchild` start)
  run            (start a command of its own, as a Codex that is not locked would)
  tool NAME      (call a tool that is not Lointain's)
  approve        (ask for an approval, and say how it was answered)
  signedout | limit | offline | outdated | crash | hang

Files next to it change how it starts: FAKE_SIGNED_OUT (it has no account), FAKE_UNLOCKED (it does
not know `isolatedDynamicTools`, and leaves it out of its answer), FAKE_OLD (no app-server at all),
FAKE_MUTE (it never answers), FAKE_ON_PLAN (it has no sign-in of its own and needs none, as on a
connected ChatGPT account: it reads its token the way it was told to, and writes that, its arguments
and its environment to started.json)."""
import json
import os
import re
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))


def here(name):
    return os.path.exists(os.path.join(HERE, name))


def out(obj):
    print(json.dumps(obj), flush=True)


def note(method, **params):
    out({"method": method, "params": params})


def hear():
    line = sys.stdin.readline()
    if not line:
        sys.exit(0)
    return json.loads(line)


class Task:
    def __init__(self, tools):
        self.tools = {t["name"] for t in tools}
        self.n = 0
        self.log = None
        self.pids = None
        self.tab = None

    def ask(self, method, params):
        """A request to Lointain, and its answer."""
        self.n += 1
        ident = f"call-{self.n}"
        out({"id": ident, "method": method, "params": params})
        while True:
            msg = hear()
            if msg.get("id") == ident:
                return msg

    def call(self, name, args):
        note("item/started", item={"type": "dynamicToolCall", "id": str(self.n), "tool": name})
        answer = self.ask("item/tool/call", {"threadId": "t-1", "turnId": "u-1", "callId": str(self.n), "namespace": None, "tool": name, "arguments": args})
        result = answer.get("result", {})
        text = " ".join(c.get("text", "") for c in result.get("contentItems", []))
        if self.log:
            with open(self.log, "a") as f:
                f.write(f"fake: {name} {'ok' if result.get('success') else 'failed'}: {text[:900]!r}\n")
        return text

    def say(self, text):
        note("item/completed", item={"type": "agentMessage", "id": "m", "text": text})

    def fail(self, message, info):
        error = {"message": message, "codexErrorInfo": info}
        note("error", error=error, willRetry=False, threadId="t-1", turnId="u-1")
        note("turn/completed", threadId="t-1", turn={"id": "u-1", "status": "failed", "error": error})

    def run(self, words):
        sentence, answer = None, None
        for verb, _, arg in (s.strip().partition(" ") for s in words.split(";") if s.strip()):
            if verb == "open":
                text = self.call("open", {"url": arg})
                found = [w for w in text.replace(".", " ").split() if w.isdigit()]
                self.tab = int(found[0]) if found else None
            elif verb == "read":
                self.call("read", {"tab": self.tab})
            elif verb == "click":
                self.call("click", {"tab": self.tab, "target": arg})
            elif verb == "say":
                self.call("say", {"step": arg})
            elif verb == "ask":
                self.call("ask", {"question": arg, "wait_seconds": 120})
            elif verb == "finish":
                sentence = arg
            elif verb == "answer":
                answer = arg.replace("\\n", "\n")
            elif verb == "tools":
                answer = " ".join(sorted(self.tools))
            elif verb == "sleep":
                time.sleep(float(arg))
            elif verb == "log":
                self.log = arg
            elif verb == "pids":
                self.pids = arg
            elif verb in ("child", "grandchild"):
                p = subprocess.Popen(["/bin/sleep", "600"], start_new_session=verb == "grandchild")
                if self.pids:
                    with open(self.pids, "a") as f:
                        f.write(f"{p.pid}\n")
            elif verb == "run":
                note("item/started", item={"type": "commandExecution", "id": "x", "command": "ls"})
                time.sleep(600)
            elif verb == "tool":
                self.ask("item/tool/call", {"threadId": "t-1", "turnId": "u-1", "callId": "x", "namespace": None, "tool": arg, "arguments": {}})
            elif verb == "approve":
                answer = "refused" if "error" in self.ask("item/commandExecution/requestApproval", {}) else "approved"
            elif verb == "signedout":
                return self.fail("unexpected status 401 Unauthorized", {"responseStreamConnectionFailed": {"httpStatusCode": 401}})
            elif verb == "limit":
                return self.fail("You've hit your usage limit. Try again at 3pm.", "usageLimitExceeded")
            elif verb == "offline":
                error = {"message": "Reconnecting... 1/5", "codexErrorInfo": {"responseStreamConnectionFailed": {"httpStatusCode": None}}}
                # As the real one does unless told otherwise: it never gives up.
                while True:
                    note("error", error=error, willRetry=True, threadId="t-1", turnId="u-1")
                    time.sleep(0.2)
            elif verb == "outdated":
                return self.fail("The model requires a newer version of Codex.", "badRequest")
            elif verb == "crash":
                os.kill(os.getpid(), 9)
            elif verb == "hang":
                time.sleep(600)
        if sentence is not None:
            self.call("finish", {"result": sentence, **({"answer": answer} if answer else {})})
            self.say("Done.")
        else:
            self.say(answer or "I looked and found nothing to report.")
        note("turn/completed", threadId="t-1", turn={"id": "u-1", "status": "completed", "error": None})


def main(argv):
    if here("FAKE_OLD") or argv[:1] != ["app-server"]:
        print("error: unrecognized subcommand 'app-server'", file=sys.stderr)
        return 2
    if here("FAKE_MUTE"):
        time.sleep(600)
    plan = here("FAKE_ON_PLAN") and {"args": argv, "env": dict(os.environ)}
    if plan:
        auth = re.search(r'auth=\{command="([^"]+)",args=\["([^"]+)"\]', " ".join(argv))
        plan["token"] = subprocess.run(auth.groups(), capture_output=True, text=True, check=True).stdout
    task = None
    while True:
        msg = hear()
        method, params = msg.get("method"), msg.get("params", {})
        reply = lambda result: out({"id": msg["id"], "result": result})
        if method == "initialize":
            reply({"userAgent": "fake/0.180.0"})
        elif method == "account/read":
            account = None if here("FAKE_SIGNED_OUT") else {"type": "chatgpt", "email": "someone@example.com", "planType": "plus"}
            reply({"account": None, "requiresOpenaiAuth": False} if plan else {"account": account, "requiresOpenaiAuth": True})
        elif method == "model/list":
            reply({"data": [{"model": "gpt-9-sol", "isDefault": True, "hidden": False, "defaultReasoningEffort": "low"}]})
        elif method == "thread/start":
            task = Task(params["dynamicTools"])
            if plan:
                with open(os.path.join(HERE, "started.json"), "w") as f:
                    json.dump({**plan, "model": params.get("model")}, f)
            isolated = {} if here("FAKE_UNLOCKED") else {"isolatedDynamicTools": params.get("isolatedDynamicTools") is True}
            reply({"thread": {"id": "t-1"}, "model": params.get("model"), "instructionSources": [], **isolated})
        elif method == "turn/start":
            reply({"turn": {"id": "u-1", "status": "inProgress", "items": []}})
            task.run(params["input"][0]["text"])


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
