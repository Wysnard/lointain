//! `lointain mcp`: the MCP server an agent is given, on stdin and stdout. The protocol and the
//! tools are `lointain_core::mcp`; here are the token, the socket to the running browser and the
//! threads. Tool calls run one at a time, in the order they came, so a `read` sent with a `click`
//! sees the page after it; a question waiting for a person has a thread of its own and holds up
//! nothing.
//!
//! The token comes from `LOINTAIN_RUN_TOKEN` or a private file (`--token-file`), never the
//! command line, and is written nowhere: not to stdout (every answer is scrubbed of it) nor to
//! stderr.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use lointain_core::cli::{IpcRequest, IpcResponse, RunToken};
use lointain_core::mcp::{self, Call, Message, Out, Run};

use crate::ipc;

/// The most tool calls at once.
const MAX_CALLS: usize = 16;
/// How long calls already running are given to finish after stdin closes.
const DRAIN: Duration = Duration::from_secs(5);

/// The run token from `file`, which only its owner may read, else from `from_env`.
pub fn token(file: Option<&str>, from_env: Option<RunToken>) -> Result<RunToken, String> {
    let token = match file {
        Some(path) => {
            let meta = std::fs::metadata(path).map_err(|e| format!("cannot read the token file {path}: {e}"))?;
            if meta.permissions().mode() & 0o077 != 0 {
                return Err(format!("the token file {path} can be read by others: chmod 600 it first"));
            }
            let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read the token file {path}: {e}"))?;
            RunToken::from(text.trim())
        }
        None => from_env.unwrap_or_else(|| RunToken::from("")),
    };
    if token.is_empty() {
        return Err("lointain mcp needs a run token: set LOINTAIN_RUN_TOKEN (from `lointain folders new <name> --agent <who>`) or pass --token-file PATH".into());
    }
    Ok(token)
}

/// The calls running, by request id: each can be cut off by shutting its connection.
type Running = Arc<Mutex<HashMap<String, Option<UnixStream>>>>;

/// The browser over its socket, one connection a request. `running` holds the live connection of
/// this call, so a cancel can cut it (a `folders ask` then ends: the browser sees its caller go).
struct Socket {
    path: PathBuf,
    id: String,
    running: Running,
}

impl mcp::Browser for Socket {
    fn send(&mut self, req: IpcRequest, wait: Duration) -> Result<IpcResponse, String> {
        if !self.path.exists() {
            return Err("Lointain is not running".into());
        }
        let (id, running) = (&self.id, &self.running);
        ipc::send_request_watched(&self.path, &req, wait, |stream| {
            // A cancel that came between two requests of one call must stop the next one too.
            match running.lock().unwrap().get_mut(id) {
                Some(slot) => *slot = stream.try_clone().ok(),
                None => {
                    let _ = stream.shutdown(Shutdown::Both);
                }
            }
        })
        .map_err(|e| {
            if e.contains("timed out") || e.contains("temporarily unavailable") {
                "Lointain did not answer in time".into()
            } else {
                e
            }
        })
    }

    fn sleep(&mut self, time: Duration) {
        std::thread::sleep(time);
    }
}

fn write(out: &Mutex<std::io::Stdout>, line: &serde_json::Value) -> bool {
    let mut out = out.lock().unwrap_or_else(|e| e.into_inner());
    writeln!(out, "{line}").and_then(|()| out.flush()).is_ok()
}

/// Serves until stdin ends. The socket is the live app's, under `LOINTAIN_HOME` as every command.
pub fn serve(dir: &Path, token: RunToken) -> Result<(), String> {
    let socket = ipc::live_socket_path(dir);
    let running: Running = Arc::default();
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let answer = {
        let (running, out, socket, token) = (running.clone(), out.clone(), socket.clone(), token.clone());
        Arc::new(move |key: String, id: serde_json::Value, call: Call| {
            // Cancelled while it waited its turn: not run.
            if !running.lock().unwrap().contains_key(&key) {
                return;
            }
            let mut run = Run { token: token.clone(), browser: Socket { path: socket.clone(), id: key.clone(), running: running.clone() } };
            let result = run.run(call);
            // A cancelled request gets no reply.
            if running.lock().unwrap().remove(&key).is_some() {
                write(&out, &mcp::reply(id, result.result()));
            }
        })
    };
    let (turns, queue) = mpsc::channel::<(String, serde_json::Value, Call)>();
    let mut calls = vec![{
        let answer = answer.clone();
        std::thread::spawn(move || queue.into_iter().for_each(|(key, id, call)| answer(key, id, call)))
    }];
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        match mcp::read_message(&line, env!("CARGO_PKG_VERSION")) {
            Message::None => {}
            Message::Reply(value) => {
                if !write(&out, &value) {
                    break;
                }
            }
            Message::Cancel(id) => {
                if let Some(stream) = running.lock().unwrap().remove(&id.to_string()).flatten() {
                    let _ = stream.shutdown(Shutdown::Both);
                }
            }
            Message::Call { id, call } => {
                calls.retain(|c| !c.is_finished());
                let key = id.to_string();
                if running.lock().unwrap().len() >= MAX_CALLS {
                    write(&out, &mcp::reply(id, Out::Error("too many tools are waiting: wait for one to finish".into()).result()));
                    continue;
                }
                running.lock().unwrap().insert(key.clone(), None);
                if call.waits_for_a_person() {
                    let answer = answer.clone();
                    calls.push(std::thread::spawn(move || answer(key, id, call)));
                } else {
                    let _ = turns.send((key, id, call));
                }
            }
        }
    }
    drop(turns);
    // The client is gone: a question of its own has no one to hear the answer, and the rest get a
    // short while so a script piped in still reads its replies.
    let end = Instant::now() + DRAIN;
    while calls.iter().any(|c| !c.is_finished()) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}
