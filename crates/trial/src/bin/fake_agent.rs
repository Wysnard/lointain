//! A stand-in agent for the driver's tests: speaks the Agent Client Protocol on stdin and stdout
//! and calls no model. Its first argument says how to behave:
//!
//! - `answer` (default): says one sentence and ends the turn;
//! - `mcp`: starts the MCP server it was given and calls `finish` through it;
//! - `signed-out`: refuses the session as not signed in;
//! - `crash`: exits in the middle of the turn;
//! - `hang`: never ends the turn, and ends it when told to cancel;
//! - `deaf`: never ends the turn and ignores the cancel;
//! - `silent`: never answers at all;
//! - `orphan`: leaves a process behind in a group of its own;
//! - `permission`: asks for permission first, and says what it was told;
//! - `unlocked`: says it was given a shell.

use std::io::{BufRead, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

fn send(msg: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{msg}");
    let _ = out.flush();
}

fn reply(id: &Value, result: Value) {
    send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
}

fn update(update: Value) {
    send(json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": update } }));
}

fn say(text: &str) {
    update(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } }));
}

/// Calls `finish` on the MCP server `server` describes.
fn finish_over_mcp(server: &Value) -> String {
    let mut cmd = Command::new(server["command"].as_str().unwrap_or_default());
    cmd.args(server["args"].as_array().into_iter().flatten().filter_map(Value::as_str));
    for v in server["env"].as_array().into_iter().flatten() {
        cmd.env(v["name"].as_str().unwrap_or_default(), v["value"].as_str().unwrap_or_default());
    }
    let mut child = match cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => return format!("cannot start the server: {e}"),
    };
    let mut input = child.stdin.take().expect("piped");
    let mut lines = std::io::BufReader::new(child.stdout.take().expect("piped")).lines();
    let args = json!({ "result": "The stand-in finished." });
    let _ = writeln!(input, "{}", json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "finish", "arguments": args } }));
    update(json!({ "sessionUpdate": "tool_call", "toolCallId": "t1", "title": "mcp__lointain__finish", "rawInput": args, "status": "pending" }));
    let answer: Value = lines.next().and_then(Result::ok).and_then(|l| serde_json::from_str(&l).ok()).unwrap_or(Value::Null);
    let ok = answer["result"]["isError"] != true && answer["result"].is_object();
    update(json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": if ok { "completed" } else { "failed" } }));
    drop(input);
    let _ = child.wait();
    "Done.".into()
}

fn main() {
    let how = std::env::args().nth(1).unwrap_or_else(|| "answer".into());
    let mut server = Value::Null;
    let mut prompt: Option<Value> = None;
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        let id = &msg["id"];
        if how == "silent" {
            continue;
        }
        match msg["method"].as_str() {
            Some("initialize") => reply(id, json!({ "protocolVersion": 1, "agentCapabilities": {} })),
            Some("session/new") => {
                server = msg["params"]["mcpServers"][0].clone();
                if how == "signed-out" {
                    send(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": "Authentication required" } }));
                } else {
                    reply(id, json!({ "sessionId": "s1" }));
                }
            }
            Some("session/prompt") => match how.as_str() {
                "crash" => std::process::exit(9),
                // Claude Code's start-up message, naming a shell.
                "unlocked" => {
                    send(json!({ "jsonrpc": "2.0", "method": "_claude/sdkMessage", "params": { "sessionId": "s1", "message": { "type": "system", "subtype": "init", "tools": ["mcp__lointain__open", "Bash"] } } }));
                    say("I have a shell.");
                    reply(id, json!({ "stopReason": "end_turn" }));
                }
                "hang" | "deaf" => {
                    say("Working on it");
                    prompt = Some(id.clone());
                }
                "permission" => {
                    prompt = Some(id.clone());
                    send(json!({ "jsonrpc": "2.0", "id": 900, "method": "session/request_permission", "params": { "sessionId": "s1", "toolCall": { "toolCallId": "p1", "title": "rm -rf /" }, "options": [{ "optionId": "yes", "name": "Allow", "kind": "allow_once" }, { "optionId": "no", "name": "Reject", "kind": "reject_once" }] } }));
                }
                other => {
                    if other == "orphan" {
                        let _ = Command::new("/bin/sleep").arg("60").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn();
                        std::thread::sleep(std::time::Duration::from_millis(600));
                    }
                    let text = if other == "mcp" { finish_over_mcp(&server) } else { "The ferry leaves at 17:45. I looked twice.".into() };
                    say(&text);
                    reply(id, json!({ "stopReason": "end_turn" }));
                }
            },
            Some("session/cancel") if how != "deaf" => {
                if let Some(id) = prompt.take() {
                    reply(&id, json!({ "stopReason": "cancelled" }));
                }
            }
            None if *id == json!(900) => {
                say(&format!("Permission: {}.", msg["result"]["outcome"]["optionId"].as_str().unwrap_or("cancelled")));
                if let Some(id) = prompt.take() {
                    reply(&id, json!({ "stopReason": "end_turn" }));
                }
            }
            _ => {}
        }
    }
    // A deaf agent does not leave when its input closes either.
    if how == "deaf" {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}
