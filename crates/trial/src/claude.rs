//! Claude Code started directly: `claude -p` with stream-json both ways (`agents::claude_direct`
//! holds its flags).

use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use serde_json::{Value, json};

use crate::agents::Spec;
use crate::drive::{Failure, Stopper};
use crate::procs::{self, Leftovers, Piped};
use crate::record::{Record, text_of};

/// Whether the words mean nobody is signed in.
fn not_signed_in(text: &str) -> bool {
    let low = text.to_lowercase();
    low.contains("not logged in") || low.contains("please run /login") || low.contains("invalid api key")
}

/// One event of the stream; `true` once the turn is over.
fn event(line: &str, record: &Record) -> Option<Result<(), Failure>> {
    let msg: Value = serde_json::from_str(line).ok()?;
    match msg["type"].as_str()? {
        "system" if msg["subtype"] == "init" => {
            let mut seen = record.seen.lock().unwrap();
            seen.tools_given = msg["tools"].as_array().map(|t| t.iter().filter_map(|v| v.as_str().map(str::to_string)).collect());
            seen.given = json!({ "mcp_servers": msg["mcp_servers"], "skills": msg["skills"], "plugins": msg["plugins"], "agents": msg["agents"], "slash_commands": msg["slash_commands"], "permissionMode": msg["permissionMode"], "apiKeySource": msg["apiKeySource"], "model": msg["model"] });
        }
        "assistant" | "user" => {
            for block in msg["message"]["content"].as_array().into_iter().flatten() {
                match block["type"].as_str() {
                    Some("text") if msg["type"] == "assistant" => {
                        record.new_message();
                        record.words(block["text"].as_str().unwrap_or_default());
                    }
                    Some("tool_use") => record.call(block["id"].as_str().unwrap_or_default(), block["name"].as_str().unwrap_or_default(), block["input"].clone()),
                    Some("tool_result") => record.result(block["tool_use_id"].as_str().unwrap_or_default(), block["is_error"] != true, &text_of(&block["content"])),
                    _ => {}
                }
            }
        }
        "result" => {
            record.seen.lock().unwrap().turns += msg["num_turns"].as_u64().unwrap_or(0);
            let said = msg["result"].as_str().unwrap_or_default().to_string();
            return Some(match msg["is_error"] == true || msg["subtype"] != "success" {
                true if not_signed_in(&said) => Err(Failure::NotSignedIn(said)),
                true => Err(Failure::Failed(if said.is_empty() { msg["subtype"].to_string() } else { said })),
                false => Ok(()),
            });
        }
        _ => {}
    }
    None
}

pub fn run(spec: &Spec, marker: &str, task: &str, stopper: &Stopper, record: &Record) -> (Result<(), Failure>, Option<Leftovers>) {
    let cmd = procs::command(&spec.program, &spec.args, &spec.env, &spec.cwd, marker);
    let mut agent = match Piped::start(cmd, marker, record) {
        Ok(agent) => agent,
        Err(e) => return (Err(Failure::Crashed(format!("cannot start {}: {e}", spec.program.display()))), None),
    };
    stopper.agent_is(agent.child.id());
    let user = json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "text", "text": task }] } });
    let _ = agent.send(record, &user.to_string());
    let outcome = loop {
        if stopper.why().is_some() {
            break Ok(());
        }
        match agent.lines.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                if let Some(end) = event(&line, record) {
                    break end;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break Err(Failure::Crashed("the agent ended before it answered".into())),
        }
    };
    // Stopped in the middle of its turn, it would go on until its turn ended.
    if stopper.why().is_some() {
        agent.kill();
    }
    let (leftovers, tail) = agent.finish();
    let outcome = outcome.map_err(|f| match f {
        Failure::Crashed(why) if not_signed_in(&tail) => Failure::NotSignedIn(format!("{why}: {tail}")),
        Failure::Crashed(why) if !tail.is_empty() => Failure::Crashed(format!("{why}; it last said: {tail}")),
        other => other,
    });
    (outcome, Some(leftovers))
}
