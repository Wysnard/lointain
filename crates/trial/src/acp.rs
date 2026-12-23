//! One task over the Agent Client Protocol (the official `agent-client-protocol` crate), with
//! every line in and out kept. Permission requests are refused: what an agent may do is fixed
//! before it starts.

use std::time::{Duration, Instant};

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    CancelNotification, ContentBlock, EnvVariable, InitializeRequest, McpServer, McpServerStdio, NewSessionRequest, PermissionOptionKind, PromptRequest, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome, SessionNotification, SetSessionModeRequest, TextContent,
};
use agent_client_protocol::{Agent, Lines};
use futures::future::{self, Either};
use futures::{AsyncBufReadExt, AsyncWriteExt, StreamExt};
use serde_json::Value;

use crate::agents::{self, Setup, Spec};
use crate::drive::{Failure, Stopper};
use crate::procs::{self, Leftovers, Watch};
use crate::record::{Record, text_of};

/// The longest the handshake may take.
const START: Duration = Duration::from_secs(60);
/// How long an agent is given to end its turn after being told to cancel.
const CANCEL: Duration = Duration::from_secs(8);

/// Reads one line from the agent into the record.
fn note(record: &Record, line: &str) {
    record.line('<', line);
    let Ok(msg) = serde_json::from_str::<Value>(line) else { return };
    let params = &msg["params"];
    match msg["method"].as_str() {
        Some("session/update") => {
            let update = &params["update"];
            match update["sessionUpdate"].as_str() {
                Some("agent_message_chunk") => record.words(&text_of(&update["content"])),
                Some("tool_call" | "tool_call_update") => {
                    let id = update["toolCallId"].as_str().unwrap_or_default();
                    // Each agent names the tool somewhere else.
                    let tool = update["_meta"]["claudeCode"]["toolName"].as_str().or_else(|| update["title"].as_str()).unwrap_or_default();
                    record.call(id, tool, update["rawInput"].clone());
                    match update["status"].as_str() {
                        Some(status @ ("completed" | "failed")) => {
                            let said = text_of(&update["content"]);
                            let said = if said.is_empty() { text_of(&update["rawOutput"]) } else { said };
                            record.result(id, status == "completed", &said);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        // Claude Code's own start-up message: the tools and the rest it was given.
        Some("_claude/sdkMessage") => {
            let init = if params["message"].is_object() { &params["message"] } else { params };
            if init["subtype"] == "init" {
                let mut seen = record.seen.lock().unwrap();
                seen.tools_given = init["tools"].as_array().map(|t| t.iter().filter_map(|v| v.as_str().map(str::to_string)).collect());
                seen.given = serde_json::json!({ "mcp_servers": init["mcp_servers"], "skills": init["skills"], "plugins": init["plugins"], "agents": init["agents"], "slash_commands": init["slash_commands"], "permissionMode": init["permissionMode"], "apiKeySource": init["apiKeySource"], "model": init["model"] });
            }
        }
        _ => {}
    }
}

fn failure(error: &agent_client_protocol::Error) -> Failure {
    let code = serde_json::to_value(error.code).ok().and_then(|v| v.as_i64());
    let text = format!("{} {}", error.message, error.data.as_ref().map(Value::to_string).unwrap_or_default()).trim().to_string();
    let low = text.to_lowercase();
    // ACP's own code for it, or how the agents that do not use it say it.
    if code == Some(-32000) || ["authentication required", "not logged in", "please run /login", "not authenticated", "401 unauthorized"].iter().any(|w| low.contains(w)) {
        return Failure::NotSignedIn(text);
    }
    Failure::Failed(text)
}

pub fn run(spec: &Spec, setup: &Setup, marker: &str, task: &str, stopper: &Stopper, record: &Record) -> (Result<(), Failure>, Option<Leftovers>) {
    let mut cmd = async_process::Command::from(procs::command(&spec.program, &spec.args, &spec.env, &spec.cwd, marker));
    cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => return (Err(Failure::Crashed(format!("cannot start {}: {e}", spec.program.display()))), None),
    };
    let watch = Watch::start(child.id(), marker);
    let (stdin, stdout, stderr) = (child.stdin.take().expect("piped"), child.stdout.take().expect("piped"), child.stderr.take().expect("piped"));

    // The agent's own log, kept beside the protocol lines.
    let errors = {
        let record = record.clone();
        std::thread::spawn(move || {
            let mut tail = String::new();
            futures::executor::block_on(async {
                let mut lines = futures::io::BufReader::new(stderr).lines();
                while let Some(Ok(line)) = lines.next().await {
                    record.line('!', &line);
                    tail = line;
                }
            });
            tail
        })
    };
    let outgoing = {
        let record = record.clone();
        futures::sink::unfold(stdin, move |mut stdin, line: String| {
            let record = record.clone();
            async move {
                record.line('>', &line);
                stdin.write_all(format!("{line}\n").as_bytes()).await?;
                stdin.flush().await?;
                Ok::<_, std::io::Error>(stdin)
            }
        })
    };
    let incoming = {
        let record = record.clone();
        futures::io::BufReader::new(stdout).lines().inspect(move |line| {
            if let Ok(line) = line {
                note(&record, line);
            }
        })
    };

    let client = session(spec, setup, task, stopper, record);
    let connection = agent_client_protocol::Client
        .v1()
        .on_receive_notification(async move |_: SessionNotification, _cx| Ok(()), agent_client_protocol::on_receive_notification!())
        .on_receive_request(
            {
                let record = record.clone();
                async move |request: RequestPermissionRequest, responder, _cx| {
                    let what = serde_json::to_value(&request.tool_call).map(|v| v["title"].as_str().unwrap_or_default().to_string()).unwrap_or_default();
                    record.seen.lock().unwrap().asked_permission.push(what);
                    let no = request.options.iter().find(|o| o.kind == PermissionOptionKind::RejectOnce).map(|o| o.option_id.clone());
                    responder.respond(RequestPermissionResponse::new(match no {
                        Some(id) => RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(id)),
                        None => RequestPermissionOutcome::Cancelled,
                    }))
                }
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(Lines::new(Box::pin(outgoing), Box::pin(incoming)), client);

    // The protocol, or the process ending under it, or a handshake that never comes.
    let outcome = futures::executor::block_on(async {
        let ended = |status: std::io::Result<std::process::ExitStatus>| Failure::Crashed(format!("the agent ended: {}", status.map_or_else(|e| e.to_string(), |s| s.to_string())));
        match future::select(Box::pin(connection), Box::pin(child.status())).await {
            Either::Left((Ok(()), _)) => Ok(()),
            // The connection broke under a request: the process going is the news. Any other
            // error is the agent's own answer.
            Either::Left((Err(e), status)) if agent_client_protocol::is_incoming_transport_closed(&e) => {
                match future::select(status, async_io::Timer::after(Duration::from_secs(2))).await {
                    Either::Left((status, _)) => Err(ended(status)),
                    Either::Right(_) => Err(failure(&e)),
                }
            }
            Either::Left((Err(e), _)) => Err(failure(&e)),
            Either::Right((status, connection)) => {
                // What it wrote before it ended is still read.
                match future::select(connection, async_io::Timer::after(Duration::from_secs(2))).await {
                    Either::Left((Ok(()), _)) => Ok(()),
                    Either::Left((Err(e), _)) => match failure(&e) {
                        Failure::NotSignedIn(why) => Err(Failure::NotSignedIn(why)),
                        _ => Err(ended(status)),
                    },
                    Either::Right(_) => Err(ended(status)),
                }
            }
        }
    });
    // The connection is dropped, so the agent's input is closed: what it does not end itself is killed.
    let leftovers = watch.finish(Duration::from_secs(3));
    let _ = futures::executor::block_on(child.status());
    let tail = errors.join().unwrap_or_default();
    let outcome = outcome.map_err(|f| match f {
        Failure::Crashed(why) if !tail.is_empty() => Failure::Crashed(format!("{why}; it last said: {tail}")),
        other => other,
    });
    (outcome, Some(leftovers))
}

/// The requests of one task.
fn session<'a>(spec: &'a Spec, setup: &'a Setup, task: &'a str, stopper: &'a Stopper, record: &'a Record) -> impl AsyncFnOnce(ConnectionTo<Agent>) -> Result<(), agent_client_protocol::Error> + 'a {
    async move |connection: ConnectionTo<Agent>| {
        let late = || agent_client_protocol::Error::internal_error().data("the agent did not answer the start of the session in time");
        let start = Instant::now();
        // Every wait ends on the answer, the clock, or a request to stop.
        macro_rules! wait {
            ($request:expr) => {{
                let mut answer = Box::pin(connection.send_request($request).block_task());
                loop {
                    match future::select(answer, async_io::Timer::after(Duration::from_millis(100))).await {
                        Either::Left((result, _)) => break result?,
                        Either::Right((_, pending)) => {
                            answer = pending;
                            if stopper.why().is_some() {
                                return Ok(());
                            }
                            if start.elapsed() > START {
                                return Err(late());
                            }
                        }
                    }
                }
            }};
        }
        wait!(InitializeRequest::new(ProtocolVersion::V1));
        let (command, args, env) = agents::mcp_server(setup);
        let server = McpServerStdio::new("lointain", command).args(args).env(env.into_iter().map(|(k, v)| EnvVariable::new(k, v)).collect::<Vec<_>>());
        let mut request = NewSessionRequest::new(spec.cwd.clone()).mcp_servers(vec![McpServer::Stdio(server)]);
        if let Some(Value::Object(meta)) = spec.meta.clone() {
            request = request.meta(meta);
        }
        let made = wait!(request);
        // An agent that cannot use the model asked for may pick another and say nothing.
        if let Some(want) = &spec.must_use {
            let options = serde_json::to_value(&made.config_options).unwrap_or_default();
            let using = options.as_array().into_iter().flatten().find(|o| o["category"] == "model").and_then(|o| o["currentValue"].as_str()).map(str::to_string);
            if let Some(using) = using
                && using != *want
            {
                return Err(agent_client_protocol::Error::auth_required().data(format!("it has no sign-in for the model {want}, and would have used {using}")));
            }
        }
        let session = made.session_id;
        if let Some(mode) = spec.mode {
            wait!(SetSessionModeRequest::new(session.clone(), mode));
        }
        record.new_message();
        let mut answer = Box::pin(connection.send_request(PromptRequest::new(session.clone(), vec![ContentBlock::Text(TextContent::new(task))])).block_task());
        let mut cancelled: Option<Instant> = None;
        loop {
            match future::select(answer, async_io::Timer::after(Duration::from_millis(100))).await {
                Either::Left((result, _)) => {
                    let response = result?;
                    record.seen.lock().unwrap().turns += 1;
                    let reason = serde_json::to_value(response.stop_reason).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
                    if reason != "end_turn" && stopper.why().is_none() {
                        return Err(agent_client_protocol::Error::internal_error().data(format!("the agent stopped: {reason}")));
                    }
                    return Ok(());
                }
                Either::Right((_, pending)) => {
                    answer = pending;
                    match cancelled {
                        None if stopper.why().is_some() => {
                            connection.send_notification(CancelNotification::new(session.clone()))?;
                            cancelled = Some(Instant::now());
                        }
                        Some(at) if at.elapsed() > CANCEL => return Ok(()),
                        _ => {}
                    }
                }
            }
        }
    }
}
