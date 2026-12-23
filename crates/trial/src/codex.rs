//! Codex started directly: `codex app-server` on stdin and stdout. The thread is started with
//! `isolatedDynamicTools`, Codex's own switch for a thread with no built-in tools, no MCP and no
//! inherited instructions; the tools it then has are the ones this hands it, and each call is
//! passed on to a `lointain mcp` this tool runs.
//!
//! The switch is in Codex 0.180.0's experimental API (`thread/start.isolatedDynamicTools`).

use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::agents::{self, Setup, Spec};
use crate::drive::{Failure, Stopper};
use crate::procs::{self, Leftovers, Piped};
use crate::record::{Record, text_of};

/// A `lointain mcp` of our own, spoken to as an MCP client.
struct Tools {
    server: Piped,
    next: u64,
}

impl Tools {
    fn start(setup: &Setup, marker: &str, record: &Record) -> Result<Tools, String> {
        let (program, args, env) = agents::mcp_server(setup);
        let mut env = env;
        env.push(("HOME".into(), std::env::var("HOME").unwrap_or_default()));
        let cmd = procs::command(std::path::Path::new(&program), &args, &env, &setup.run_dir, marker);
        let server = Piped::start(cmd, marker, record).map_err(|e| format!("cannot start lointain mcp: {e}"))?;
        let mut tools = Tools { server, next: 0 };
        tools.request(record, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "agent-trial", "version": "0" } }), Duration::from_secs(10))?;
        Ok(tools)
    }

    fn request(&mut self, record: &Record, method: &str, params: Value, wait: Duration) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        self.server.send(record, &json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string()).map_err(|e| e.to_string())?;
        let until = Instant::now() + wait;
        loop {
            let line = self.server.lines.recv_timeout(until.saturating_duration_since(Instant::now())).map_err(|_| format!("lointain mcp did not answer {method}"))?;
            let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
            if msg["id"].as_u64() == Some(id) {
                return Ok(msg["result"].clone());
            }
        }
    }

    /// The tools as Codex takes them.
    fn specs(&mut self, record: &Record) -> Result<Vec<Value>, String> {
        let list = self.request(record, "tools/list", json!({}), Duration::from_secs(10))?;
        Ok(list["tools"].as_array().into_iter().flatten().map(|t| json!({ "type": "function", "name": t["name"], "description": t["description"], "inputSchema": t["inputSchema"] })).collect())
    }

    /// One call, as Codex wants its answer.
    fn call(&mut self, record: &Record, name: &str, args: Value) -> Value {
        let result = self.request(record, "tools/call", json!({ "name": name, "arguments": args }), Duration::from_secs(1900));
        let (items, ok) = match result {
            Ok(r) => (
                r["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|c| match c["type"].as_str() {
                        Some("image") => json!({ "type": "inputImage", "imageUrl": format!("data:{};base64,{}", c["mimeType"].as_str().unwrap_or("image/png"), c["data"].as_str().unwrap_or_default()) }),
                        _ => json!({ "type": "inputText", "text": c["text"] }),
                    })
                    .collect::<Vec<_>>(),
                r["isError"] != true,
            ),
            Err(why) => (vec![json!({ "type": "inputText", "text": why })], false),
        };
        json!({ "contentItems": items, "success": ok })
    }
}

/// The app-server side: requests, their answers, and what the server asks or tells meanwhile.
struct Server<'a> {
    pipe: Piped,
    tools: Tools,
    record: &'a Record,
    stopper: &'a Stopper,
    next: u64,
    /// The turn is over, with this outcome.
    over: Option<Result<(), Failure>>,
}

impl Server<'_> {
    fn send(&mut self, msg: Value) -> Result<(), Failure> {
        self.pipe.send(self.record, &msg.to_string()).map_err(|e| Failure::Crashed(format!("codex stopped reading: {e}")))
    }

    /// Takes one message from the server; `Some` when it is the answer to `id`.
    fn take(&mut self, msg: Value, id: u64) -> Result<Option<Value>, Failure> {
        let params = &msg["params"];
        match (msg["method"].as_str(), msg.get("id").cloned()) {
            (Some("item/tool/call"), Some(request)) => {
                let (name, call, args) = (params["tool"].as_str().unwrap_or_default().to_string(), params["callId"].as_str().unwrap_or_default().to_string(), params["arguments"].clone());
                self.record.call(&call, &name, args.clone());
                let answer = self.tools.call(self.record, &name, args);
                self.record.result(&call, answer["success"] == true, &text_of(&Value::Array(answer["contentItems"].as_array().cloned().unwrap_or_default())));
                self.send(json!({ "id": request, "result": answer }))?;
            }
            // Anything else it asks for (an approval, a question) is refused.
            (Some(method), Some(request)) => {
                self.record.seen.lock().unwrap().asked_permission.push(method.to_string());
                self.send(json!({ "id": request, "error": { "code": -32601, "message": "refused" } }))?;
            }
            (Some("item/completed"), None) if params["item"]["type"] == "agentMessage" => {
                self.record.new_message();
                self.record.words(params["item"]["text"].as_str().unwrap_or_default());
            }
            // A built-in tool of Codex's own would show as one of these.
            (Some("item/started"), None) if matches!(params["item"]["type"].as_str(), Some("commandExecution" | "fileChange" | "webSearch" | "mcpToolCall" | "imageView")) => {
                let item = &params["item"];
                self.record.call(item["id"].as_str().unwrap_or_default(), &format!("codex:{}", item["type"].as_str().unwrap_or_default()), item.clone());
            }
            (Some("turn/completed"), None) => {
                self.record.seen.lock().unwrap().turns += 1;
                let turn = &params["turn"];
                self.over = Some(match turn["status"].as_str() {
                    Some("completed") => Ok(()),
                    _ => Err(failed(turn["error"]["message"].as_str().unwrap_or("the turn did not complete"))),
                });
            }
            (Some("error"), None) if params["willRetry"] != true => {
                self.over = Some(Err(failed(params["error"]["message"].as_str().unwrap_or("codex reported an error"))));
            }
            (None, Some(answer)) if answer.as_u64() == Some(id) => {
                return match msg.get("error") {
                    Some(e) => Err(failed(e["message"].as_str().unwrap_or("codex refused a request"))),
                    None => Ok(Some(msg["result"].clone())),
                };
            }
            _ => {}
        }
        Ok(None)
    }

    /// Reads until the answer to `id` comes, the turn is over (for `id` 0) or a stop is asked.
    fn wait(&mut self, id: u64, limit: Option<Duration>) -> Result<Option<Value>, Failure> {
        let start = Instant::now();
        loop {
            if self.stopper.why().is_some() || (id == 0 && self.over.is_some()) {
                return Ok(None);
            }
            if limit.is_some_and(|l| start.elapsed() > l) {
                return Err(Failure::Failed("codex did not answer the start of the session in time".into()));
            }
            match self.pipe.lines.recv_timeout(Duration::from_millis(100)) {
                Ok(line) => {
                    let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
                    if let Some(result) = self.take(msg, id)? {
                        return Ok(Some(result));
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(Failure::Crashed("codex ended before it answered".into())),
            }
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Option<Value>, Failure> {
        self.next += 1;
        let id = self.next;
        self.send(json!({ "id": id, "method": method, "params": params }))?;
        self.wait(id, Some(Duration::from_secs(60)))
    }

    fn drive(&mut self, spec: &Spec, setup: &Setup, task: &str) -> Result<(), Failure> {
        if self.request("initialize", json!({ "clientInfo": { "name": "lointain-agent-trial", "title": "Lointain agent trial", "version": "0" }, "capabilities": { "experimentalApi": true } }))?.is_none() {
            return Ok(());
        }
        self.send(json!({ "method": "initialized" }))?;
        // Asked first: without it a signed-out Codex retries for many seconds before it says so.
        // The answer's account (an address among other things) is not kept.
        if setup.stub.is_none() {
            let Some(account) = self.request("account/read", json!({ "refreshToken": false }))? else { return Ok(()) };
            if account["account"].is_null() && account["requiresOpenaiAuth"] == true {
                return Err(Failure::NotSignedIn("Codex has no account".into()));
            }
        }
        let tools = self.tools.specs(self.record).map_err(Failure::Failed)?;
        let mut start = json!({
            "cwd": spec.cwd,
            "model": setup.model.clone().unwrap_or_else(|| agents::CODEX_MODEL.into()),
            "ephemeral": true,
            "environments": [],
            "approvalPolicy": "never",
            "sandbox": "read-only",
            "config": spec.meta,
            "dynamicTools": tools.clone(),
        });
        if setup.stub.is_some() {
            start["modelProvider"] = json!("stub");
        }
        if !setup.unlocked {
            start["isolatedDynamicTools"] = json!(true);
            start["baseInstructions"] = json!(agents::SYSTEM);
            start["developerInstructions"] = json!("");
        }
        let Some(started) = self.request("thread/start", start)? else { return Ok(()) };
        // What Codex says it made: the check that the isolation was taken.
        self.record.seen.lock().unwrap().given = json!({ "isolatedDynamicTools": started["isolatedDynamicTools"], "model": started["model"], "sandbox": started["sandbox"], "approvalPolicy": started["approvalPolicy"], "instructionSources": started["instructionSources"] });
        if !setup.unlocked && started["isolatedDynamicTools"] != true {
            return Err(Failure::Failed("codex did not isolate the thread, so it was not given the task".into()));
        }
        // Codex's own word that the thread has nothing but what it was handed here.
        if started["isolatedDynamicTools"] == true {
            self.record.seen.lock().unwrap().tools_given = Some(tools.iter().filter_map(|t| t["name"].as_str().map(str::to_string)).collect());
        }
        let Some(thread) = started["thread"]["id"].as_str().map(str::to_string) else { return Err(Failure::Failed("codex started no thread".into())) };
        if self.request("turn/start", json!({ "threadId": thread, "input": [{ "type": "text", "text": task }] }))?.is_none() {
            return Ok(());
        }
        self.wait(0, None)?;
        self.over.take().unwrap_or(Ok(()))
    }
}

fn failed(message: &str) -> Failure {
    let low = message.to_lowercase();
    if ["not logged in", "401 unauthorized", "authentication", "sign in", "log in"].iter().any(|w| low.contains(w)) {
        Failure::NotSignedIn(message.into())
    } else {
        Failure::Failed(message.into())
    }
}

pub fn run(spec: &Spec, setup: &Setup, marker: &str, task: &str, stopper: &Stopper, record: &Record) -> (Result<(), Failure>, Option<Leftovers>) {
    let tools = match Tools::start(setup, marker, record) {
        Ok(t) => t,
        Err(e) => return (Err(Failure::Failed(e)), None),
    };
    let cmd = procs::command(&spec.program, &spec.args, &spec.env, &spec.cwd, marker);
    let pipe = match Piped::start(cmd, marker, record) {
        Ok(p) => p,
        Err(e) => {
            let _ = tools.server.finish();
            return (Err(Failure::Crashed(format!("cannot start {}: {e}", spec.program.display()))), None);
        }
    };
    stopper.agent_is(pipe.child.id());
    let mut server = Server { pipe, tools, record, stopper, next: 0, over: None };
    let outcome = server.drive(spec, setup, task);
    let Server { pipe, tools, .. } = server;
    // Our `lointain mcp` first: the two share the run's marker, and Codex's sweep would kill it
    // while it was still ending by itself.
    let (own, _) = tools.server.finish();
    // The app-server does not leave when its input closes.
    let mut pipe = pipe;
    pipe.kill();
    let (mut leftovers, tail) = pipe.finish();
    leftovers.seen += own.seen;
    leftovers.killed += own.killed;
    leftovers.killed_programs.extend(own.killed_programs);
    leftovers.alive.extend(own.alive);
    let outcome = outcome.map_err(|f| match f {
        Failure::Crashed(why) if !tail.is_empty() => Failure::Crashed(format!("{why}; it last said: {tail}")),
        other => other,
    });
    (outcome, Some(leftovers))
}
