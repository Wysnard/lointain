//! `lointain mcp`: the MCP server an agent is given, on stdin and stdout. The protocol and the
//! tools are `lointain_core::mcp`; here are the token, the socket to the running browser and the
//! threads. Tool calls run one at a time, in the order they came, so a `read` sent with a `click`
//! sees the page after it; a question waiting for a person has a thread of its own and holds up
//! nothing.
//!
//! The token comes from `LOINTAIN_RUN_TOKEN` or a private file (`--token-file`), never the
//! command line, and is written nowhere: not to stdout (every answer is scrubbed of it) nor to
//! stderr.

use std::collections::{HashMap, HashSet};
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
/// How long calls already queued are given to finish after stdin closes. Each has its own limit
/// inside this one.
const DRAIN: Duration = Duration::from_secs(90);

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
        return Err("lointain mcp needs a run token: Lointain starts it for the agent you ask from the bar".into());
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
    /// Pages waited for in vain, for the life of the server.
    stuck: Arc<Mutex<HashSet<String>>>,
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

    fn stuck(&mut self, page: &str) -> bool {
        self.stuck.lock().unwrap().contains(page)
    }

    fn now_stuck(&mut self, page: &str) {
        self.stuck.lock().unwrap().insert(page.to_string());
    }

    fn boundary_nonce(&mut self) -> String {
        if let Some(secret) = ipc::run_secret() {
            let mut bytes = [0u8; 8];
            bytes.copy_from_slice(&secret[..8]);
            lointain_core::page_sanitize::format_nonce(bytes)
        } else {
            lointain_core::page_sanitize::fallback_nonce()
        }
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
        let stuck: Arc<Mutex<HashSet<String>>> = Arc::default();
        Arc::new(move |key: String, id: serde_json::Value, call: Call| {
            // Cancelled while it waited its turn: not run.
            if !running.lock().unwrap().contains_key(&key) {
                return;
            }
            let mut run = Run { token: token.clone(), browser: Socket { path: socket.clone(), id: key.clone(), running: running.clone(), stuck: stuck.clone() }, refused_download: false, added: vec![] };
            let result = run.run(call);
            // A cancelled request gets no reply. With nobody reading, what is still queued is
            // not run: it would act on pages with no one to hear of it.
            let wanted = running.lock().unwrap().remove(&key).is_some();
            if wanted && !write(&out, &mcp::reply(id, result.result())) {
                running.lock().unwrap().clear();
            }
        })
    };
    let (turns, queue) = mpsc::channel::<(String, serde_json::Value, Call)>();
    let queued = {
        let answer = answer.clone();
        std::thread::spawn(move || queue.into_iter().for_each(|(key, id, call)| answer(key, id, call)))
    };
    let mut asks: Vec<serde_json::Value> = Vec::new();
    // Read as bytes: a line that is not UTF-8 gets "not JSON", not the end of the server.
    let mut input = std::io::stdin().lock();
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        if input.read_until(b'\n', &mut bytes).unwrap_or(0) == 0 {
            break;
        }
        match mcp::read_message(&String::from_utf8_lossy(&bytes), env!("CARGO_PKG_VERSION")) {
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
                let key = id.to_string();
                let mut map = running.lock().unwrap();
                if let Err(msg) = reserve_call(&mut map, &key) {
                    drop(map);
                    write(&out, &mcp::reply(id, Out::Error(msg.into()).result()));
                    continue;
                }
                asks.retain(|a| map.contains_key(&a.to_string()));
                drop(map);
                if call.waits_for_a_person() {
                    let answer = answer.clone();
                    asks.push(id.clone());
                    std::thread::spawn(move || answer(key, id, call));
                } else {
                    let _ = turns.send((key, id, call));
                }
            }
        }
    }
    drop(turns);
    // The input is closed. A question has nobody left to hear its answer, so its connection is
    // cut (the browser sees its caller go and takes the question back). What was queued is
    // finished, as a script piped in expects. What could not be finished is said, not dropped.
    let closed = |id: serde_json::Value| write(&out, &mcp::reply(id, Out::Error("lointain mcp's input closed before this finished".into()).result()));
    let mut unfinished = 0;
    for id in asks {
        if let Some(stream) = running.lock().unwrap().remove(&id.to_string()) {
            if let Some(stream) = stream {
                let _ = stream.shutdown(Shutdown::Both);
            }
            closed(id);
            unfinished += 1;
        }
    }
    let end = Instant::now() + DRAIN;
    while !queued.is_finished() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    let left: Vec<(String, Option<UnixStream>)> = running.lock().unwrap().drain().collect();
    for (key, stream) in left {
        if let Some(stream) = stream {
            let _ = stream.shutdown(Shutdown::Both);
        }
        if let Ok(id) = serde_json::from_str(&key) {
            closed(id);
            unfinished += 1;
        }
    }
    if unfinished > 0 {
        return Err(format!("{unfinished} call(s) were not finished before the input closed"));
    }
    Ok(())
}

fn reserve_call(running: &mut HashMap<String, Option<UnixStream>>, key: &str) -> Result<(), &'static str> {
    if running.contains_key(key) {
        return Err("a call with this request id is already in flight");
    }
    if running.len() >= MAX_CALLS {
        return Err("too many tools are waiting: wait for one to finish");
    }
    running.insert(key.to_string(), None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserve_call_rejects_duplicate_in_flight_ids_and_enforces_cap() {
        let mut map: HashMap<String, Option<UnixStream>> = HashMap::new();
        assert_eq!(reserve_call(&mut map, "1"), Ok(()));
        assert_eq!(
            reserve_call(&mut map, "1"),
            Err("a call with this request id is already in flight"),
            "duplicate in-flight request id must be rejected"
        );
        for i in 2..=MAX_CALLS {
            assert_eq!(reserve_call(&mut map, &i.to_string()), Ok(()));
        }
        assert_eq!(
            reserve_call(&mut map, "overflow"),
            Err("too many tools are waiting: wait for one to finish"),
            "in-flight cap must be enforced"
        );
        map.remove("1");
        assert_eq!(reserve_call(&mut map, "1"), Ok(()), "completed id can be reused");
    }
}
