//! CLI command execution: live IPC client, headless Chromium automation (one-shot and persistent
//! `--session` daemon), and app/config management.

use std::collections::HashMap;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde::Deserialize;

use lointain_core::cli::{
    Cmd, ConfigCmd, ExtAction, ExtCmd, FolderCmd, FolderInfo, HELP_OVERVIEW, IpcRequest, IpcResponse, KeysCmd, ParsedCli, SessionCmd,
    SnapshotResult, SpaceCmd, SpaceInfo, StatusInfo, TabInfo, ThemeCmd, decode_base64, format_snapshot_human,
};
use lointain_core::TabId;
use lointain_core::commands::Action;
use lointain_core::config::Config;
use lointain_core::config_edit::{self, TomlValue};
use lointain_core::keys::Keymap;
use lointain_core::page_op::{self, OpEffect, OpEvent, PageOp, PageRequest};
use lointain_core::settings as settings_schema;
use lointain_engine::{Command, Engine, Event};

use crate::{extensions, files, ipc};

// ---- Dispatch & output helpers ------------------------------------------------------------------

/// True when this CLI invocation needs `engine::boot()` in-process (one-shot `--headless` or
/// `--headless-daemon`). Everything else runs in <10ms without loading Chromium.
pub fn needs_chromium(parsed: &ParsedCli) -> bool {
    match &parsed.cmd {
        Cmd::HeadlessDaemon { .. } => true,
        Cmd::Snapshot { url: Some(_), .. }
        | Cmd::Eval { url: Some(_), .. }
        | Cmd::Text { url: Some(_), .. }
        | Cmd::Screenshot { url: Some(_), .. }
        | Cmd::Goto { .. }
            if parsed.global.headless && parsed.global.session.is_none() =>
        {
            true
        }
        _ => false,
    }
}

/// Entry point for CLI commands that do NOT need Chromium in-process.
pub fn run_fast(parsed: ParsedCli) -> i32 {
    let dir = files::config_dir();
    match execute_fast(&dir, &parsed) {
        Ok(code) => code,
        Err(e) => {
            print_error(parsed.global.json, &e);
            1
        }
    }
}

/// Entry point for CLI commands that run hidden Chromium in-process (called after `engine::boot()`).
#[cfg(target_os = "macos")]
pub fn run_with_chromium(parsed: ParsedCli) -> i32 {
    let dir = files::config_dir();
    match &parsed.cmd {
        Cmd::HeadlessDaemon { name } => match run_headless_daemon(&dir, name) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("lointain: headless daemon '{name}': {e}");
                1
            }
        },
        _ => match run_oneshot_headless(&dir, &parsed) {
            Ok(code) => code,
            Err(e) => {
                print_error(parsed.global.json, &e);
                1
            }
        },
    }
}

/// Prints a failed command's message: an `IpcResponse` error line with `--json`, else `error: ...`
/// on stderr.
pub fn print_error(json: bool, msg: &str) {
    if json {
        println!("{}", serde_json::to_string(&IpcResponse::err(msg)).unwrap_or_default());
    } else {
        eprintln!("error: {msg}");
    }
}

fn print_json(val: &impl serde::Serialize) {
    println!("{}", serde_json::to_string_pretty(val).unwrap_or_default());
}

/// Prints `val` as pretty JSON with `--json`, otherwise runs `human` to print the text form.
fn emit(json: bool, val: &impl serde::Serialize, human: impl FnOnce()) {
    if json {
        print_json(val);
    } else {
        human();
    }
}

// ---- Page automation requests -------------------------------------------------------------------

/// `--timeout` in milliseconds, as page requests carry it.
fn timeout_ms(parsed: &ParsedCli) -> u64 {
    (parsed.global.timeout_secs * 1000.0) as u64
}

/// The page a page command loads first (`snapshot <url>`, `eval --url`, `text <url>`,
/// `screenshot <url>`), if it names one.
fn page_url(cmd: &Cmd) -> Option<&String> {
    match cmd {
        Cmd::Snapshot { url, .. } | Cmd::Eval { url, .. } | Cmd::Text { url, .. } | Cmd::Screenshot { url, .. } => url.as_ref(),
        _ => None,
    }
}

/// The request a page command sends to the live app, a `--session` daemon or one-shot hidden
/// Chromium, aimed at `tab`; `None` for a command that is not a page command.
fn page_request(cmd: &Cmd, tab: Option<u64>, timeout_ms: u64) -> Option<IpcRequest> {
    let req = match cmd {
        Cmd::Goto { url } => return Some(IpcRequest::Goto { tab, url: url.clone(), timeout_ms }),
        Cmd::Wait(spec) => return Some(IpcRequest::Wait { tab, spec: spec.clone(), timeout_ms }),
        Cmd::Snapshot { interactive_only, .. } => IpcRequest::Snapshot { tab, interactive_only: *interactive_only },
        Cmd::Click { target } => IpcRequest::Click { tab, target: target.clone() },
        Cmd::Type { target, text, clear, submit } => {
            IpcRequest::Type { tab, target: target.clone(), text: text.clone(), clear: *clear, submit: *submit }
        }
        Cmd::Press { key } => IpcRequest::Press { tab, key: key.clone() },
        Cmd::Scroll { dir, amount, selector } => IpcRequest::Scroll { tab, dir: dir.clone(), amount: *amount, selector: selector.clone() },
        Cmd::Eval { expr, .. } => IpcRequest::Eval { tab, expr: expr.clone() },
        Cmd::Text { selector, .. } => IpcRequest::Text { tab, selector: selector.clone() },
        Cmd::Screenshot { full_page, .. } => IpcRequest::Screenshot { tab, full_page: *full_page },
        _ => return None,
    };
    if timeout_ms != page_op::DEFAULT_CDP_TIMEOUT_MS {
        Some(IpcRequest::WithTimeout { timeout_ms, req: Box::new(req) })
    } else {
        Some(req)
    }
}

/// Prints what a page command answered (`data`), the same way for the live app, a session and
/// one-shot hidden Chromium; a screenshot is written to its file first.
fn print_page_result(cmd: &Cmd, data: serde_json::Value, json: bool) -> Result<(), String> {
    match cmd {
        Cmd::Goto { .. } => emit(json, &data, || {
            if let Ok(t) = TabInfo::deserialize(&data) {
                println!("[{}] {} — {}", t.id, t.title, t.url);
            }
        }),
        Cmd::Snapshot { .. } => emit(json, &data, || {
            if let Ok(snap) = SnapshotResult::deserialize(&data) {
                print!("{}", format_snapshot_human(&snap));
            }
        }),
        Cmd::Click { target } => emit(json, &data, || println!("clicked {target}")),
        Cmd::Type { target, .. } => emit(json, &data, || println!("typed into {target}")),
        Cmd::Press { key } => emit(json, &data, || println!("pressed {key}")),
        Cmd::Scroll { .. } => emit(json, &data, || {
            let y = data.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
            println!("scrolled to y={y:.0}");
        }),
        Cmd::Eval { .. } => {
            let val = data.get("value").cloned().unwrap_or(data);
            emit(json, &val, || {
                if let Some(s) = val.as_str() {
                    println!("{s}");
                } else {
                    println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
                }
            });
        }
        Cmd::Text { .. } => emit(json, &data, || {
            if let Some(t) = data.get("text").and_then(|v| v.as_str()) {
                println!("{t}");
            }
        }),
        Cmd::Screenshot { out, .. } => {
            let b64 = data.get("data_base64").and_then(|v| v.as_str()).ok_or("no screenshot data returned")?;
            let bytes = decode_base64(b64)?;
            let path = write_screenshot(out.as_deref(), &bytes)?;
            emit(json, &serde_json::json!({ "path": path.display().to_string(), "bytes": bytes.len() }), || {
                println!("saved {} ({} bytes)", path.display(), bytes.len());
            });
        }
        Cmd::Wait(_) => emit(json, &data, || println!("ok")),
        _ => {}
    }
    Ok(())
}

/// The data of a successful response, or its error; `no_error` stands in for a failure that
/// carries no message.
fn response_data(resp: IpcResponse, no_error: &str) -> Result<serde_json::Value, String> {
    if resp.ok {
        Ok(resp.data.unwrap_or(serde_json::Value::Null))
    } else {
        Err(resp.error.unwrap_or_else(|| no_error.into()))
    }
}

// ---- Fast commands ------------------------------------------------------------------------------

fn execute_fast(dir: &Path, parsed: &ParsedCli) -> Result<i32, String> {
    let json = parsed.global.json;
    let timeout = Duration::from_secs_f64(parsed.global.timeout_secs);
    match &parsed.cmd {
        Cmd::Help(_) => {
            print!("{HELP_OVERVIEW}");
            Ok(0)
        }
        Cmd::Version => {
            let v = env!("CARGO_PKG_VERSION");
            emit(json, &serde_json::json!({ "name": "lointain", "version": v }), || println!("lointain {v}"));
            Ok(0)
        }
        Cmd::Status => {
            let sock = target_socket(dir, parsed)?;
            match ipc::send_request_typed(&sock, &IpcRequest::Status, timeout) {
                Ok(resp) if resp.ok => {
                    let data = resp.data.unwrap_or(serde_json::Value::Null);
                    if json {
                        print_json(&data);
                    } else if let Ok(st) = serde_json::from_value::<StatusInfo>(data) {
                        println!("Lointain is running (pid {})", st.pid);
                        println!("  config: {}", st.config_dir);
                        println!("  socket: {}", st.socket);
                        if let Some(sp) = st.active_space {
                            println!("  space:  {sp} ({} spaces, {} tabs)", st.spaces, st.tabs);
                        }
                        if let Some(t) = st.active_tab {
                            let crash = if t.crashed { " [crashed]" } else { "" };
                            println!("  active: [{}]{crash} {} — {}", t.id, t.title, t.url);
                        }
                    }
                    Ok(0)
                }
                Err(ipc::IpcError::Timeout) => Err(ipc::IpcError::Timeout.into_cli_message(session_label(parsed))),
                _ => {
                    let info = StatusInfo {
                        running: false,
                        pid: 0,
                        config_dir: dir.display().to_string(),
                        socket: sock.display().to_string(),
                        active_space: None,
                        active_tab: None,
                        spaces: 0,
                        tabs: 0,
                    };
                    emit(json, &info, || println!("Lointain is not running (socket: {})", info.socket));
                    Ok(1)
                }
            }
        }
        Cmd::Open { url, space, private, background } => {
            let req = IpcRequest::Open {
                url: url.clone(),
                space: space.clone(),
                private: *private,
                background: *background,
            };
            let data = call_target(dir, parsed, &req, timeout)?;
            emit(json, &data, || {
                if let Ok(t) = TabInfo::deserialize(&data) {
                    println!("opened [{}] {}", t.id, t.url);
                }
            });
            Ok(0)
        }
        Cmd::Tabs { space, all } => {
            let req = IpcRequest::Tabs { space: space.clone(), all: *all };
            let data = call_target(dir, parsed, &req, timeout)?;
            emit(json, &data, || {
                if let Ok(tabs) = Vec::<TabInfo>::deserialize(&data) {
                    if tabs.is_empty() {
                        println!("(no tabs)");
                    } else {
                        for t in tabs {
                            let mark = if t.active { "*" } else { " " };
                            let pin = if t.pinned { " [pin]" } else { "" };
                            let crash = if t.crashed { " [crashed]" } else { "" };
                            let title = if t.title.is_empty() { "(untitled)" } else { &t.title };
                            println!("{mark} [{}] ({}){pin}{crash} {title} — {}", t.id, t.space, t.url);
                        }
                    }
                }
            });
            Ok(0)
        }
        Cmd::Focus { tab } => {
            let data = call_target(dir, parsed, &IpcRequest::Focus { tab: *tab }, timeout)?;
            emit(json, &data, || println!("focused tab {tab}"));
            Ok(0)
        }
        Cmd::Close { tab } => {
            let data = call_target(dir, parsed, &IpcRequest::Close { tab: *tab }, timeout)?;
            emit(json, &data, || {
                if let Some(id) = data.get("closed").and_then(|v| v.as_u64()) {
                    println!("closed tab {id}");
                }
            });
            Ok(0)
        }
        Cmd::Spaces(SpaceCmd::Jars) => {
            print_jars(&files::config_dir().join("Profile"), json);
            Ok(0)
        }
        Cmd::Spaces(SpaceCmd::ForgetJar(jar)) => {
            // Through the app when it runs (it keeps jars.json up to date and would write the
            // jar back otherwise), else in jars.json directly.
            // Running means listening: a socket file a crash left behind falls back to jars.json.
            if app_listening(&ipc::live_socket_path(dir)) && parsed.global.session.is_none() && !parsed.global.headless {
                let data = call_target(dir, parsed, &IpcRequest::JarForget { jar: *jar }, timeout)?;
                emit(json, &data, || println!("forgot jar {jar}: its folder is removed at the next start"));
                return Ok(0);
            }
            crate::jars::forget_jar_offline(&files::config_dir().join("Profile"), *jar)?;
            emit(json, &serde_json::json!({ "forgot": jar }), || println!("forgot jar {jar}: its folder is removed at the next start"));
            Ok(0)
        }
        Cmd::Spaces(sc) => {
            let req = match sc {
                SpaceCmd::List => IpcRequest::SpacesList,
                SpaceCmd::Switch(target) => IpcRequest::SpaceSwitch { target: target.clone() },
                SpaceCmd::New(name) => IpcRequest::SpaceNew { name: name.clone() },
                SpaceCmd::Delete(target) => IpcRequest::SpaceDelete { target: target.clone() },
                SpaceCmd::SignOut(target) => IpcRequest::SpaceSignOut { target: target.clone() },
                SpaceCmd::Jars | SpaceCmd::ForgetJar(_) => unreachable!("answered above"),
            };
            let data = call_target(dir, parsed, &req, timeout)?;
            emit(json, &data, || match sc {
                SpaceCmd::List => {
                    if let Ok(spaces) = Vec::<SpaceInfo>::deserialize(&data) {
                        for sp in spaces {
                            let mark = if sp.active { "*" } else { " " };
                            let priv_tag = if sp.private { " [private]" } else { "" };
                            let color = sp.color.as_deref().map(|c| format!(" {c}")).unwrap_or_default();
                            println!("{mark} [{}] {}{priv_tag}{color} ({} tabs, {} pinned)", sp.id, sp.name, sp.tabs, sp.pinned);
                        }
                    }
                }
                SpaceCmd::Switch(target) => {
                    println!("switched to space {}", data.get("name").and_then(|v| v.as_str()).unwrap_or(target));
                }
                SpaceCmd::New(name) => {
                    let made = data.get("name").and_then(|v| v.as_str()).unwrap_or(name);
                    let cut = data.get("trimmed").and_then(|v| v.as_bool()).unwrap_or(false);
                    println!("created space {made}{}", if cut { format!(" (trimmed to {} characters)", lointain_core::model::MAX_SPACE_NAME) } else { String::new() });
                }
                SpaceCmd::Delete(target) => println!("deleted space {target}"),
                SpaceCmd::SignOut(target) => println!("reset space {target}: signed out of every site, its saved passwords, autofill, site permissions and its own extensions removed (other spaces keep theirs)"),
                SpaceCmd::Jars | SpaceCmd::ForgetJar(_) => {}
            });
            Ok(0)
        }
        Cmd::Folders(fc) => {
            let req = IpcRequest::Folder { cmd: fc.clone() };
            // `ask` waits for a person: the answer, or the app's word that none will come.
            let timeout = req.waits_for_a_person().map_or(timeout, |wait| wait + Duration::from_secs(10));
            let data = call_target(dir, parsed, &req, timeout)?;
            let line = |f: &FolderInfo| {
                let agent = match (&f.agent, f.done) {
                    (Some(a), true) => format!(" [{a}, handed back]"),
                    (Some(a), false) => format!(" [{a}]"),
                    _ => String::new(),
                };
                let color = f.color.as_deref().map(|c| format!(" {c}")).unwrap_or_default();
                let n = f.tabs.len();
                format!("[{}] {} · {} · {}{color}{agent} ({n} tab{})", f.id, f.name, f.space, f.section, if n == 1 { "" } else { "s" })
            };
            // Never an answer nobody gave.
            if matches!(fc, FolderCmd::Ask { .. }) && data.get("answer").and_then(|v| v.as_str()).is_none() {
                return Err("Lointain sent no answer".into());
            }
            emit(json, &data, || match fc {
                FolderCmd::List { .. } => {
                    if let Ok(list) = Vec::<FolderInfo>::deserialize(&data) {
                        if list.is_empty() {
                            println!("no folders");
                        }
                        for f in &list {
                            println!("{}", line(f));
                        }
                    }
                }
                FolderCmd::New { agent: Some(_), .. } => {
                    if let Ok(f) = FolderInfo::deserialize(&data) {
                        println!("{}", line(&f));
                    }
                    // The run's token, printed once for the agent that started it: pass it as --token.
                    if let Some(token) = data.get("token").and_then(|v| v.as_str()) {
                        println!("token {token}");
                    }
                }
                FolderCmd::Open { .. } => {
                    if let Ok(t) = TabInfo::deserialize(&data) {
                        println!("opened tab {} in folder: {}", t.id, t.url);
                    }
                }
                FolderCmd::Tabs => {
                    if let Ok(f) = FolderInfo::deserialize(&data["folder"]) {
                        println!("{}", line(&f));
                    }
                    for t in data["tabs"].as_array().cloned().unwrap_or_default() {
                        if let Ok(t) = TabInfo::deserialize(&t) {
                            println!("  [{}] {}  {}", t.id, t.title, t.url);
                        }
                    }
                }
                FolderCmd::Say { .. } => match data.get("say").and_then(|v| v.as_str()) {
                    Some(words) => println!("saying: {words}"),
                    None => println!("saying nothing: the row says what the tabs are doing"),
                },
                // `yes` or `no` alone, for a script to read.
                FolderCmd::Ask { .. } => println!("{}", data["answer"].as_str().unwrap_or_default()),
                FolderCmd::Shelf => {
                    let list = data.as_array().cloned().unwrap_or_default();
                    if list.is_empty() {
                        println!("no folders on the shelf");
                    }
                    for a in list {
                        let n = a["tabs"].as_u64().unwrap_or(0);
                        println!("#{} {} · from {} · {} ({n} tab{})", a["archive"], a["name"].as_str().unwrap_or(""), a["space"].as_str().unwrap_or(""), a["section"].as_str().unwrap_or(""), if n == 1 { "" } else { "s" });
                    }
                }
                FolderCmd::Delete { archive } => println!("deleted folder #{archive} from the shelf"),
                _ => match FolderInfo::deserialize(&data) {
                    Ok(f) => println!("{}", line(&f)),
                    Err(_) => match data.get("archived").and_then(|v| v.as_u64()) {
                        Some(id) => println!("let go: on the shelf as #{id} (lointain folders restore {id} brings it back)"),
                        None => println!("folder closed"),
                    },
                },
            });
            Ok(0)
        }
        Cmd::Action { id, list } => {
            if *list || id.is_none() {
                let items: Vec<_> = Action::ALL.iter().map(|a| serde_json::json!({ "id": a.id(), "title": a.title() })).collect();
                emit(json, &items, || {
                    for a in Action::ALL {
                        println!("{:<20} {}", a.id(), a.title());
                    }
                });
                return Ok(0);
            }
            let id = id.as_ref().unwrap();
            let data = call_target(dir, parsed, &IpcRequest::Action { id: id.clone() }, timeout)?;
            emit(json, &data, || println!("ran {id}"));
            Ok(0)
        }
        Cmd::Poke { step } => {
            if matches!(step.as_str(), "--list" | "-l" | "--help" | "-h" | "list" | "help") {
                print!("{}", crate::poke::step_list_text());
                return Ok(0);
            }
            if step.starts_with("wait-") {
                let head = step.split_once('=').map_or(step.as_str(), |(h, _)| h);
                let max_wait = match head.split_once('@') {
                    Some((_, raw)) => {
                        let secs = raw
                            .parse::<f64>()
                            .ok()
                            .filter(|v| v.is_finite() && *v > 0.0)
                            .and_then(|v| Duration::try_from_secs_f64(v).ok())
                            .ok_or_else(|| format!("invalid wait timeout {raw:?} in {step:?} (must be > 0)"))?;
                        secs
                    }
                    None => timeout,
                };
                let started = Instant::now();
                loop {
                    let data = call_target(dir, parsed, &IpcRequest::Poke { step: step.clone() }, timeout)?;
                    if data.get("status").and_then(|v| v.as_str()) == Some("ready") {
                        let secs = started.elapsed().as_secs_f64();
                        emit(json, &serde_json::json!({ "step": step, "status": "ready", "elapsed_s": secs }), || {
                            println!("{step} ok ({secs:.2}s)");
                        });
                        return Ok(0);
                    }
                    if started.elapsed() >= max_wait {
                        let st = data.get("state").and_then(|v| v.as_str()).unwrap_or("");
                        let hint = step
                            .split_once('=')
                            .and_then(|(h, a)| {
                                let (prefix, raw) = a.rsplit_once('@')?;
                                raw.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0)?;
                                let wname = h.split_once('@').map_or(h, |(n, _)| n);
                                Some(format!("; hint: put @SECS before '=', e.g. {wname}@{raw}={prefix}"))
                            })
                            .unwrap_or_default();
                        return Err(format!("{step} TIMEOUT ({:.1}s; {st}{hint})", started.elapsed().as_secs_f64()));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            let data = call_target(dir, parsed, &IpcRequest::Poke { step: step.clone() }, timeout)?;
            // `check?` defers stray-page checks by 500ms in plan mode; mirror that recheck in live IPC mode.
            if step.trim() == "check?" && data.get("status").and_then(|v| v.as_str()) == Some("pending") {
                std::thread::sleep(Duration::from_millis(500));
                let recheck = call_target(dir, parsed, &IpcRequest::Poke { step: "check?again".into() }, timeout)?;
                emit(json, &recheck, || println!("poked check?again"));
                return Ok(0);
            }
            emit(json, &data, || println!("poked {step}"));
            Ok(0)
        }
        // ---- Page automation over socket (live app OR --session daemon) ----
        cmd @ (Cmd::Goto { .. }
        | Cmd::Snapshot { .. }
        | Cmd::Click { .. }
        | Cmd::Type { .. }
        | Cmd::Press { .. }
        | Cmd::Scroll { .. }
        | Cmd::Eval { .. }
        | Cmd::Text { .. }
        | Cmd::Screenshot { .. }
        | Cmd::Wait(_)) => {
            // Always outwait the server's op budget so callers receive `PAGE_TIMEOUT` instead of a
            // raw client socket timeout.
            if let Some(u) = page_url(cmd) {
                let req = IpcRequest::Goto { tab: parsed.global.tab, url: u.clone(), timeout_ms: timeout_ms(parsed) };
                call_target(dir, parsed, &req, page_socket_wait(&req))?;
            }
            let req = page_request(cmd, parsed.global.tab, timeout_ms(parsed)).expect("a page command");
            let data = call_target(dir, parsed, &req, page_socket_wait(&req))?;
            print_page_result(cmd, data, json)?;
            Ok(0)
        }
        // ---- App & config management ----
        Cmd::Launch { urls, background, fresh } => run_launch(urls, *background, *fresh, json),
        Cmd::Config(cc) => run_config(dir, cc, json),
        Cmd::Keys(kc) => run_keys(dir, kc, json),
        Cmd::Theme(tc) => run_theme(dir, parsed, tc, timeout, json),
        Cmd::Extensions(ExtCmd::Live { ext, action }) => run_extensions_live(dir, parsed, ext.clone(), action.clone(), timeout, json),
        Cmd::Extensions(ec) => run_extensions(dir, ec, json),
        Cmd::Session(sc) => run_session_cmd(dir, sc, json),
        Cmd::InstallCli { dir: target } => run_install_cli(target.as_deref(), json),
        Cmd::Mcp { token_file } => {
            let token = crate::mcp::token(token_file.as_deref(), parsed.global.token.clone())?;
            crate::mcp::serve(dir, token)?;
            Ok(0)
        }
        Cmd::HeadlessDaemon { .. } => Err("headless daemon must run via Chromium entry".into()),
    }
}

// ---- Sockets, session daemons & screenshots -----------------------------------------------------

fn session_label(parsed: &ParsedCli) -> Option<&str> {
    parsed.global.session.as_deref().or_else(|| parsed.global.headless.then_some("default"))
}

fn target_socket(dir: &Path, parsed: &ParsedCli) -> Result<PathBuf, String> {
    if let Some(ref name) = parsed.global.session {
        Ok(ipc::session_socket_path(dir, name))
    } else if parsed.global.headless {
        Ok(ipc::session_socket_path(dir, "default"))
    } else {
        Ok(ipc::live_socket_path(dir))
    }
}

fn call_target(dir: &Path, parsed: &ParsedCli, req: &IpcRequest, timeout: Duration) -> Result<serde_json::Value, String> {
    let sock = if let Some(ref name) = parsed.global.session {
        ensure_session_daemon(dir, name)?
    } else if parsed.global.headless {
        ensure_session_daemon(dir, "default")?
    } else {
        let s = ipc::live_socket_path(dir);
        if !s.exists() {
            return Err("Lointain is not running. Start it with `lointain launch` or pass `--headless` / `--session <name>`.".into());
        }
        s
    };
    // With an agent run's token, the request reaches only that run's folder and its tabs.
    let wrapped;
    let req = match &parsed.global.token {
        Some(token) => {
            wrapped = IpcRequest::AsAgent { token: token.clone(), req: Box::new(req.clone()) };
            &wrapped
        }
        None => req,
    };
    let resp = ipc::send_request_typed(&sock, req, timeout).map_err(|e| e.into_cli_message(session_label(parsed)))?;
    response_data(resp, "unknown error")
}

fn ensure_session_daemon(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let sock = ipc::session_socket_path(dir, name);
    let listening = || sock.exists() && UnixStream::connect(&sock).is_ok();
    if listening() {
        return Ok(sock);
    }
    let _ = std::fs::remove_file(&sock);
    let exe = std::env::current_exe().map_err(|e| format!("could not find lointain executable: {e}"))?;
    std::process::Command::new(&exe)
        .arg("--headless-daemon")
        .arg(name)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("failed to start headless session '{name}': {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if listening() {
            return Ok(sock);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(format!("headless session '{name}' did not start within 15s"))
}

fn write_screenshot(out: Option<&str>, bytes: &[u8]) -> Result<PathBuf, String> {
    let path = match out {
        Some(p) => PathBuf::from(p),
        None => {
            let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            PathBuf::from(format!("lointain-screenshot-{ts}.png"))
        }
    };
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("could not create {}: {e}", parent.display()))?;
    }
    std::fs::write(&path, bytes).map_err(|e| format!("could not write {}: {e}", path.display()))?;
    Ok(path)
}

// ---- App & config commands ----------------------------------------------------------------------

fn run_launch(urls: &[String], background: bool, fresh: bool, json: bool) -> Result<i32, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new(&exe);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if background {
        cmd.env("LOINTAIN_BACKGROUND", "1");
    }
    if fresh {
        cmd.env("LOINTAIN_FRESH", "1");
    }
    if let Some(first) = urls.first() {
        cmd.env("LOINTAIN_OPEN", first);
    }
    let child = cmd.spawn().map_err(|e| format!("failed to launch Lointain: {e}"))?;
    emit(json, &serde_json::json!({ "launched": true, "pid": child.id(), "background": background, "fresh": fresh }), || {
        println!("launched Lointain (pid {})", child.id());
    });
    Ok(0)
}

fn run_config(dir: &Path, cc: &ConfigCmd, json: bool) -> Result<i32, String> {
    files::ensure_defaults(dir);
    let path = dir.join("config.toml");
    match cc {
        ConfigCmd::Path => {
            emit(json, &serde_json::json!({ "path": path.display().to_string(), "dir": dir.display().to_string() }), || {
                println!("{}", path.display());
            });
            Ok(0)
        }
        ConfigCmd::Show => {
            let loaded = load_valid_config(dir)?;
            if json {
                print_json(&loaded.config);
            } else {
                let raw = std::fs::read_to_string(&path).unwrap_or_default();
                print!("{raw}");
            }
            Ok(0)
        }
        ConfigCmd::List => {
            let loaded = load_valid_config(dir)?;
            let rows = config_rows(&loaded.config);
            if json {
                print_json(&rows);
            } else {
                for r in &rows {
                    let cell = |k: &str| r[k].as_str().unwrap_or_default();
                    println!("{:<24} {:<24} [{}]", cell("key"), cell("display"), cell("type"));
                }
            }
            Ok(0)
        }
        ConfigCmd::Get(key) => {
            let loaded = load_valid_config(dir)?;
            let canon = settings_schema::find(key).map(|s| s.key).unwrap_or(key.as_str());
            let val = get_config_field(&loaded.config, canon)?;
            emit(json, &serde_json::json!({ "key": canon, "value": val }), || {
                if let Some(s) = val.as_str() {
                    println!("{s}");
                } else {
                    println!("{val}");
                }
            });
            Ok(0)
        }
        ConfigCmd::Set(key, value) => {
            let (spec, tv) = settings_schema::parse_assignment(key, value)?;
            if spec.key == "downloads.folder"
                && let TomlValue::Str(ref folder) = tv
                && let Err(why) = files::check_folder(dir, folder)
            {
                return Err(format!("downloads.folder = '{folder}': {why}"));
            }
            let updated = config_edit::save_config_key(&path, spec.table, spec.field, &tv)?;
            let new_val = get_config_field(&updated, spec.key).unwrap_or(serde_json::Value::Null);
            emit(json, &serde_json::json!({ "key": spec.key, "value": new_val, "config": updated }), || {
                println!("{} = {}", spec.key, settings_schema::display_value(&updated, spec));
                if spec.key == "extensions" {
                    println!("(extension changes take effect on next launch)");
                }
            });
            Ok(0)
        }
        ConfigCmd::Reset(opt_key) => {
            if let Some(key) = opt_key {
                let spec = settings_schema::find(key).ok_or_else(|| settings_schema::unknown_key(key))?;
                let dv = settings_schema::default_value(spec);
                let updated = config_edit::save_config_key(&path, spec.table, spec.field, &dv)?;
                let new_val = get_config_field(&updated, spec.key).unwrap_or(serde_json::Value::Null);
                emit(json, &serde_json::json!({ "reset": spec.key, "value": new_val, "config": updated }), || {
                    println!("reset {} = {}", spec.key, settings_schema::display_value(&updated, spec));
                });
            } else {
                let edits = settings_schema::default_reset_edits();
                let updated = config_edit::save_config_keys(&path, &edits)?;
                emit(json, &serde_json::json!({ "reset": "all", "preserved": ["extensions"], "config": updated }), || {
                    println!("reset all settings to defaults (extensions preserved)");
                });
            }
            Ok(0)
        }
    }
}

/// The files read from `dir`, or the problems when config.toml does not parse.
fn load_valid_config(dir: &Path) -> Result<files::Loaded, String> {
    let loaded = files::load(dir);
    if !loaded.config_ok {
        return Err(loaded.problems.join("; "));
    }
    Ok(loaded)
}

/// What `config list` shows: every setting on offer, with its value in `config`.
fn config_rows(config: &Config) -> Vec<serde_json::Value> {
    settings_schema::offered()
        .map(|spec| {
            serde_json::json!({
                "key": spec.key,
                "title": spec.title,
                "section": spec.section.group_label(),
                "type": settings_schema::type_summary(spec.kind),
                "value": get_config_field(config, spec.key).unwrap_or(serde_json::Value::Null),
                "display": settings_schema::display_value(config, spec),
                "description": spec.description,
            })
        })
        .collect()
}

fn get_config_field(c: &Config, key: &str) -> Result<serde_json::Value, String> {
    let v = serde_json::to_value(c).map_err(|e| e.to_string())?;
    let mut cur = &v;
    for part in key.split('.') {
        cur = cur.get(part).ok_or_else(|| settings_schema::unknown_key(key))?;
    }
    Ok(cur.clone())
}

// ---- Keys, themes & extensions ------------------------------------------------------------------

fn load_keymap(dir: &Path, actions: &[&str]) -> Result<Keymap, String> {
    let path = dir.join("keys.toml");
    let src = config_edit::read_existing(&path)?;
    if src.trim().is_empty() {
        return Ok(Keymap::default());
    }
    Keymap::parse(&src, actions)
}

/// The chords bound to `id`, as typed (`cmd+b`).
fn chord_texts(km: &Keymap, id: &str) -> Vec<String> {
    km.chords(id).into_iter().map(|c| c.text()).collect()
}

fn run_keys(dir: &Path, kc: &KeysCmd, json: bool) -> Result<i32, String> {
    files::ensure_defaults(dir);
    let path = dir.join("keys.toml");
    let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();
    match kc {
        KeysCmd::Path => {
            emit(json, &serde_json::json!({ "path": path.display().to_string() }), || println!("{}", path.display()));
            Ok(0)
        }
        KeysCmd::List => {
            let km = load_keymap(dir, &actions)?;
            let rows: Vec<_> = settings_schema::all_shortcut_commands()
                .into_iter()
                .map(|(id, title)| {
                    let chords = chord_texts(&km, id);
                    let glyphs = km.hint(id);
                    serde_json::json!({ "id": id, "title": title, "chords": chords, "glyphs": glyphs })
                })
                .collect();
            emit(json, &rows, || {
                for r in &rows {
                    let id = r["id"].as_str().unwrap_or("");
                    let title = r["title"].as_str().unwrap_or("");
                    let glyphs = r["glyphs"].as_str().unwrap_or("");
                    let shown = if glyphs.is_empty() { "(unbound)" } else { glyphs };
                    println!("{:<22} {:<14} {title}", id, shown);
                }
            });
            Ok(0)
        }
        KeysCmd::Get(id) => {
            let id = config_edit::canonical_shortcut_id(id)
                .ok_or_else(|| config_edit::KeyChangeError::UnknownCommand(id.clone()).to_cli_message())?;
            let km = load_keymap(dir, &actions)?;
            let chords = chord_texts(&km, id);
            let glyphs = km.hint(id);
            let title = settings_schema::shortcut_title(id);
            emit(json, &serde_json::json!({ "id": id, "title": title, "chords": chords, "glyphs": glyphs }), || {
                if chords.is_empty() {
                    println!("(unbound)");
                } else {
                    println!("{}  ({})", chords.join(", "), glyphs);
                }
            });
            Ok(0)
        }
        KeysCmd::Set { id, chords, replace } => {
            let res = config_edit::save_keys_change(
                &path,
                config_edit::KeyChange::Bind { id: id.clone(), chords: chords.clone(), replace: *replace },
            )
            .map_err(|e| e.to_cli_message())?;
            let (canonical_id, replaced) = match res.outcome {
                config_edit::KeyOutcome::Bound { id, replaced, .. } => (id, replaced),
                config_edit::KeyOutcome::Unbound { id } => (id, vec![]),
                _ => unreachable!(),
            };
            let chord_texts = chord_texts(&res.keymap, canonical_id);
            let glyphs = res.keymap.hint(canonical_id);
            emit(
                json,
                &serde_json::json!({ "id": canonical_id, "chords": chord_texts, "glyphs": glyphs, "replaced": replaced }),
                || {
                    println!("{canonical_id} = {} ({glyphs})", chord_texts.join(", "));
                },
            );
            Ok(0)
        }
        KeysCmd::Unbind(id) => {
            let res = config_edit::save_keys_change(&path, config_edit::KeyChange::Unbind { id: id.clone() })
                .map_err(|e| e.to_cli_message())?;
            let canonical_id = match res.outcome {
                config_edit::KeyOutcome::Unbound { id } => id,
                _ => unreachable!(),
            };
            emit(
                json,
                &serde_json::json!({ "id": canonical_id, "chords": Vec::<String>::new(), "unbound": true }),
                || println!("unbound {canonical_id}"),
            );
            Ok(0)
        }
        KeysCmd::Reset { id: opt_id, replace } => {
            if let Some(id) = opt_id {
                let res = config_edit::save_keys_change(
                    &path,
                    config_edit::KeyChange::Reset { id: id.clone(), replace: *replace },
                )
                .map_err(|e| e.to_cli_message())?;
                let (canonical_id, replaced) = match res.outcome {
                    config_edit::KeyOutcome::Reset { id, replaced, .. } => (id, replaced),
                    _ => unreachable!(),
                };
                let chords = chord_texts(&res.keymap, canonical_id);
                let glyphs = res.keymap.hint(canonical_id);
                let payload = if replaced.is_empty() {
                    serde_json::json!({ "reset": canonical_id, "chords": chords, "glyphs": glyphs })
                } else {
                    serde_json::json!({ "reset": canonical_id, "chords": chords, "glyphs": glyphs, "replaced": replaced })
                };
                emit(json, &payload, || {
                    if glyphs.is_empty() {
                        println!("reset {canonical_id} (unbound by default)");
                    } else {
                        println!("reset {canonical_id} = {glyphs}");
                    }
                });
            } else {
                let _ = config_edit::save_keys_change(&path, config_edit::KeyChange::ResetAll)
                    .map_err(|e| e.to_cli_message())?;
                emit(json, &serde_json::json!({ "reset": "all" }), || println!("reset all shortcuts to defaults"));
            }
            Ok(0)
        }
    }
}

fn run_theme(dir: &Path, parsed: &ParsedCli, tc: &ThemeCmd, timeout: Duration, json: bool) -> Result<i32, String> {
    files::ensure_defaults(dir);
    let path = dir.join("config.toml");
    match tc {
        ThemeCmd::Show => {
            let loaded = files::load(dir);
            let out = serde_json::json!({
                "transparency": loaded.config.transparency,
                "pages_scheme": loaded.config.pages.scheme,
                "text_size": loaded.config.text_size,
            });
            emit(json, &out, || {
                println!("transparency: {}", loaded.config.transparency);
                println!("pages.scheme: {}", loaded.config.pages.scheme);
                println!("text_size: {}", loaded.config.text_size);
            });
            Ok(0)
        }
        ThemeCmd::Transparency(level) => save_theme_setting(&path, "transparency", "transparency", level, |c| &c.transparency, json),
        ThemeCmd::Scheme(mode) => save_theme_setting(&path, "pages.scheme", "pages_scheme", mode, |c| &c.pages.scheme, json),
        ThemeCmd::TextSize(size) => save_theme_setting(&path, "text_size", "text_size", size, |c| &c.text_size, json),
        ThemeCmd::SpaceColor(color) => {
            let data = call_target(dir, parsed, &IpcRequest::SpaceColor { color: color.clone() }, timeout)?;
            emit(json, &data, || {
                let shown = data
                    .get("color")
                    .and_then(|v| v.as_str())
                    .or_else(|| data.get("palette").and_then(|v| v.as_str()))
                    .unwrap_or("none");
                println!("space color updated: {shown}");
            });
            Ok(0)
        }
    }
}

/// Saves one appearance setting for `theme transparency|scheme|text-size`: `key` is its
/// config key, `json_key` its name in the `--json` answer, `read` where it sits in `Config`.
fn save_theme_setting(path: &Path, key: &str, json_key: &str, value: &str, read: fn(&Config) -> &String, json: bool) -> Result<i32, String> {
    let (spec, tv) = settings_schema::parse_assignment(key, value)?;
    let updated = config_edit::save_config_key(path, spec.table, spec.field, &tv)?;
    emit(json, &serde_json::json!({ json_key: read(&updated) }), || println!("{key} = {}", read(&updated)));
    Ok(0)
}

// An empty config list means the dock follows every installed extension with a page.
// Resolve that default only for pin edits, and leave it implicit for an idempotent pin.
fn dock_pins(dir: &Path, config: &Config) -> Vec<String> {
    if !config.sidebar.pinned_extensions.is_empty() {
        return config.sidebar.pinned_extensions.clone();
    }
    let mut paths: Vec<_> = config.extensions.iter().map(|p| files::resolve(dir, p)).collect();
    if let Some(extra) = std::env::var_os("LOINTAIN_EXTENSIONS") {
        paths.extend(std::env::split_paths(&extra).filter(|p| !p.as_os_str().is_empty()));
    }
    extensions::read_all(&paths, &dir.join("Profile"))
        .into_iter()
        .filter(|e| e.page.is_some())
        .map(|e| e.id)
        .collect()
}

fn run_extensions(dir: &Path, ec: &ExtCmd, json: bool) -> Result<i32, String> {
    files::ensure_defaults(dir);
    let cfg_path = dir.join("config.toml");
    let loaded = files::load(dir);
    match ec {
        ExtCmd::List => {
            let resolved: Vec<PathBuf> = loaded.config.extensions.iter().map(|p| files::resolve(dir, p)).collect();
            let parsed_exts = extensions::read(&resolved);
            let profile_exts = extensions::read_profile(&dir.join("Profile"));
            let mut rows: Vec<_> = loaded
                .config
                .extensions
                .iter()
                .zip(resolved.iter())
                .map(|(raw, abs)| {
                    let valid = abs.join("manifest.json").is_file();
                    let name = parsed_exts.iter().find(|e| abs.to_string_lossy().contains(&e.name)).map(|e| e.name.clone());
                    serde_json::json!({ "configured": raw, "path": abs.display().to_string(), "valid": valid, "name": name })
                })
                .collect();
            let configured_ids: std::collections::HashSet<&str> = parsed_exts.iter().map(|e| e.id.as_str()).collect();
            for e in &profile_exts {
                if !configured_ids.contains(e.id.as_str()) {
                    rows.push(serde_json::json!({ "source": "profile", "id": e.id, "name": e.name, "popup": e.popup, "valid": true }));
                }
            }
            emit(json, &rows, || {
                if rows.is_empty() {
                    println!("(no extensions configured)");
                }
                for r in &rows {
                    if r.get("source").and_then(|v| v.as_str()) == Some("profile") {
                        println!("{}  [profile: {}]", r["name"].as_str().unwrap_or(""), r["id"].as_str().unwrap_or(""));
                    } else {
                        let ok = if r["valid"].as_bool() == Some(true) { "ok" } else { "missing manifest.json" };
                        println!("{}  [{ok}]", r["configured"].as_str().unwrap_or(""));
                    }
                }
            });
            Ok(0)
        }
        ExtCmd::Add(folder) => {
            let abs = files::resolve(dir, folder);
            let manifest = std::fs::read_to_string(abs.join("manifest.json"))
                .map_err(|_| format!("no manifest.json found in {}", abs.display()))?;
            serde_json::from_str::<serde_json::Value>(&manifest)
                .map_err(|e| format!("invalid manifest.json in {}: {e}", abs.display()))?;
            let mut list = loaded.config.extensions.clone();
            if !list.iter().any(|x| x == folder) {
                list.push(folder.clone());
                config_edit::save_config_key(&cfg_path, None, "extensions", &TomlValue::StrArray(list))?;
            }
            emit(json, &serde_json::json!({ "added": folder, "path": abs.display().to_string() }), || {
                println!("added extension {folder} (takes effect on next launch)");
            });
            Ok(0)
        }
        ExtCmd::Remove(folder) => {
            let mut list = loaded.config.extensions.clone();
            let before = list.len();
            list.retain(|x| x != folder);
            if list.len() == before {
                return Err(format!("extension '{folder}' is not in config.toml"));
            }
            config_edit::save_config_key(&cfg_path, None, "extensions", &TomlValue::StrArray(list))?;
            emit(json, &serde_json::json!({ "removed": folder }), || println!("removed extension {folder} (takes effect on next launch)"));
            Ok(0)
        }
        ExtCmd::Pin(id) => {
            let mut list = dock_pins(dir, &loaded.config);
            if !list.iter().any(|x| x == id) {
                list.push(id.clone());
                config_edit::save_config_key(&cfg_path, Some("sidebar"), "pinned_extensions", &TomlValue::StrArray(list.clone()))?;
            }
            emit(json, &serde_json::json!({ "pinned": id, "pinned_extensions": list }), || println!("pinned extension {id} to the dock"));
            Ok(0)
        }
        ExtCmd::Unpin(id) => {
            let mut list = dock_pins(dir, &loaded.config);
            let before = list.len();
            list.retain(|x| x != id);
            if list.len() == before {
                return Err(format!("extension '{id}' is not pinned to the dock"));
            }
            if list.is_empty() {
                return Err("An empty pin list shows all extensions. Hide the dock with `lointain config set sidebar.extensions false` instead.".into());
            }
            config_edit::save_config_key(&cfg_path, Some("sidebar"), "pinned_extensions", &TomlValue::StrArray(list.clone()))?;
            emit(json, &serde_json::json!({ "unpinned": id, "pinned_extensions": list }), || println!("unpinned extension {id} from the dock"));
            Ok(0)
        }
        ExtCmd::Live { .. } => Err("this command needs the running app".into()),
    }
}

/// `lointain extensions info|enable|disable|access|…`: Settings → Extensions' controls, sent to
/// the running app, which asks Chromium and answers with Chromium's read.
fn run_extensions_live(dir: &Path, parsed: &ParsedCli, ext: Option<String>, action: ExtAction, timeout: Duration, json: bool) -> Result<i32, String> {
    let info = action == ExtAction::Info;
    let shortcuts = action == ExtAction::Shortcuts;
    let wanted = ext.clone();
    // The folder is the caller's: a relative one means from where they typed it.
    let action = match action {
        ExtAction::Load(folder) if !Path::new(&folder).is_absolute() => {
            let cwd = std::env::current_dir().map_err(|e| format!("no current folder: {e}"))?;
            ExtAction::Load(cwd.join(folder).to_string_lossy().into_owned())
        }
        other => other,
    };
    // Removing waits for the person's answer in Chromium's dialog.
    let wait = if action == ExtAction::Uninstall {
        if !json {
            eprintln!("Chromium asks you to confirm in Lointain's window…");
        }
        Duration::from_secs(lointain_core::ext_manage::PERSON_TIMEOUT_SECS + 10)
    } else {
        Duration::from_secs(25)
    };
    let data = call_target(dir, parsed, &IpcRequest::Extension { ext, action }, timeout.max(wait))?;
    emit(json, &data, || {
        if let Some(done) = data.get("done").and_then(|d| d.as_str())
            && !info
        {
            println!("{done}");
        }
        let Some(snap) = data.get("snapshot") else { return };
        if shortcuts {
            for it in snap.get("items").and_then(|v| v.as_array()).into_iter().flatten() {
                let id = it.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let name = it.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let cmds = it.get("commands").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                if cmds.is_empty() || wanted.as_deref().is_some_and(|w| w != id && !w.eq_ignore_ascii_case(name)) {
                    continue;
                }
                println!("{name} ({id})");
                for c in cmds {
                    let c: lointain_core::ext_manage::ExtCommand = serde_json::from_value(c).unwrap_or_default();
                    let keys = if c.keybinding.is_empty() {
                        "not set".to_string()
                    } else {
                        let typed = lointain_core::ext_manage::parse_keybinding(&c.keybinding).unwrap_or_default();
                        format!("{} ({typed})", lointain_core::ext_manage::keybinding_glyphs(&c.keybinding))
                    };
                    let scope = if c.global { "  everywhere" } else { "" };
                    println!("  {:<22} {}  {}{}", c.name, c.title(), keys, scope);
                }
            }
        }
        if info {
            let dev = snap.get("developer_mode").and_then(|v| v.as_bool()).unwrap_or(false);
            println!("developer mode: {}", if dev { "on" } else { "off" });
            for it in snap.get("items").and_then(|v| v.as_array()).into_iter().flatten() {
                let id = it.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let name = it.get("name").and_then(|v| v.as_str()).unwrap_or("");
                if wanted.as_deref().is_some_and(|w| w != id && !w.eq_ignore_ascii_case(name)) {
                    continue;
                }
                let state = it.get("state").and_then(|v| v.as_str()).unwrap_or("");
                let access = it.get("host_access").and_then(|v| v.as_str()).unwrap_or("none");
                println!("{id}  {name}  {state}  site access: {access}");
            }
        }
    });
    Ok(0)
}

// ---- Sessions & installing the CLI --------------------------------------------------------------

fn collect_session_names(sessions_dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    if let Ok(rd) = std::fs::read_dir(sessions_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            let candidate = if p.extension().and_then(|e| e.to_str()) == Some("sock") {
                p.file_stem().and_then(|s| s.to_str()).map(str::to_string)
            } else if p.is_dir() {
                p.file_name().and_then(|s| s.to_str()).map(str::to_string)
            } else {
                None
            };
            if let Some(name) = candidate && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names.sort();
    names
}

/// Asks the session daemon on `sock` to quit, waiting up to `timeout`, and removes its socket.
fn stop_session(sock: &Path, timeout: Duration) {
    let _ = ipc::send_request(sock, &IpcRequest::Shutdown, timeout);
    let _ = std::fs::remove_file(sock);
}

fn run_session_cmd(dir: &Path, sc: &SessionCmd, json: bool) -> Result<i32, String> {
    let sessions_dir = dir.join("sessions");
    match sc {
        SessionCmd::List => {
            let mut active = Vec::new();
            for name in collect_session_names(&sessions_dir) {
                let p = ipc::session_socket_path(dir, &name);
                if p.exists() {
                    if UnixStream::connect(&p).is_ok() {
                        active.push(serde_json::json!({ "name": name, "socket": p.display().to_string() }));
                    } else {
                        let _ = std::fs::remove_file(&p);
                    }
                }
            }
            emit(json, &active, || {
                if active.is_empty() {
                    println!("(no active headless sessions)");
                }
                for s in &active {
                    println!("{}  ({})", s["name"].as_str().unwrap_or(""), s["socket"].as_str().unwrap_or(""));
                }
            });
            Ok(0)
        }
        SessionCmd::Stop(name) => {
            lointain_core::cli::validate_session_name(name)?;
            let sock = ipc::session_socket_path(dir, name);
            if !sock.exists() {
                return Err(format!("session '{name}' is not running"));
            }
            stop_session(&sock, Duration::from_secs(5));
            emit(json, &serde_json::json!({ "stopped": name }), || println!("stopped session {name}"));
            Ok(0)
        }
        SessionCmd::StopAll => {
            let mut stopped = Vec::new();
            for name in collect_session_names(&sessions_dir) {
                let p = ipc::session_socket_path(dir, &name);
                if p.exists() {
                    stop_session(&p, Duration::from_secs(3));
                    stopped.push(name);
                }
            }
            emit(json, &serde_json::json!({ "stopped": stopped }), || {
                if stopped.is_empty() {
                    println!("no active sessions");
                } else {
                    println!("stopped: {}", stopped.join(", "));
                }
            });
            Ok(0)
        }
    }
}

fn run_install_cli(target_dir: Option<&str>, json: bool) -> Result<i32, String> {
    let dir = match target_dir {
        Some(d) => PathBuf::from(d),
        None => {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
            PathBuf::from(home).join(".local/bin")
        }
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let exe = std::env::current_exe().and_then(|p| p.canonicalize()).map_err(|e| e.to_string())?;
    let link = dir.join("lointain");
    if link.exists() || std::fs::symlink_metadata(&link).is_ok() {
        std::fs::remove_file(&link).map_err(|e| format!("could not replace {}: {e}", link.display()))?;
    }
    std::os::unix::fs::symlink(&exe, &link).map_err(|e| format!("could not symlink {}: {e}", link.display()))?;
    let on_path = std::env::var("PATH").unwrap_or_default().split(':').any(|p| Path::new(p) == dir);
    let out = serde_json::json!({
        "link": link.display().to_string(),
        "target": exe.display().to_string(),
        "on_path": on_path,
    });
    emit(json, &out, || {
        println!("installed {} -> {}", link.display(), exe.display());
        if !on_path {
            println!("note: {} is not on your PATH; add `export PATH=\"{}:$PATH\"` to your shell profile.", dir.display(), dir.display());
        }
    });
    Ok(0)
}

// ---- Hidden Chromium automation: one-shot `--headless` & `--headless-daemon` --------------------

/// Socket read timeout for a page command: always outwaits the server's [`PageOp`] budget by 2 s
/// so callers receive the shared `PAGE_TIMEOUT` message rather than a client socket timeout,
/// while still honoring explicit `--timeout` values sent via [`IpcRequest::WithTimeout`].
fn page_socket_wait(req: &IpcRequest) -> Duration {
    let op_ms = match req {
        IpcRequest::WithTimeout { timeout_ms, .. } => (*timeout_ms).clamp(page_op::WAIT_MIN_TIMEOUT_MS, page_op::MAX_OP_MS),
        IpcRequest::Goto { timeout_ms, .. } => (*timeout_ms).clamp(page_op::GOTO_MIN_TIMEOUT_MS, page_op::MAX_OP_MS),
        IpcRequest::Wait { spec: lointain_core::cli::WaitSpec::Ms { ms }, .. } => (*ms).min(page_op::MAX_OP_MS),
        IpcRequest::Wait { timeout_ms, .. } => (*timeout_ms).clamp(page_op::WAIT_MIN_TIMEOUT_MS, page_op::MAX_OP_MS),
        IpcRequest::Press { .. } => page_op::PRESS_TIMEOUT_MS,
        _ => page_op::DEFAULT_CDP_TIMEOUT_MS,
    };
    Duration::from_millis(op_ms) + Duration::from_secs(2)
}

struct HeadlessTab {
    url: String,
    /// Uncommitted target URL while a navigation is in flight; promoted only on `Event::Url` or
    /// successful `CompleteGoto` so a timed-out `goto` leaves `tabs` on the committed URL.
    pending_url: Option<String>,
    title: String,
    loading: bool,
    crashed: bool,
}

/// Owned engine event captured during `HeadlessWorld::drain_into` for the active [`PageOp`] pump.
enum HeadlessOpEvent {
    CdpResult { id: u64, ok: bool, result: String },
    Loading { tab: u64, loading: bool },
    LoadFailed { tab: u64, url: String },
    LoadFailedDetail { tab: u64, url: String, error: String },
    Crashed { tab: u64 },
    Closed { tab: u64 },
}

/// Headless Chromium automation state machine used by one-shot `--headless` and `--session`
/// daemons. Exposed for deterministic replay characterization tests across macOS and Linux.
pub struct HeadlessWorld {
    tabs: HashMap<u64, HeadlessTab>,
    tab_order: Vec<u64>,
    active: Option<u64>,
    next_tab: u64,
    search_url: String,
}

impl HeadlessWorld {
    pub fn new(search_url: String) -> Self {
        Self { tabs: HashMap::new(), tab_order: Vec::new(), active: None, next_tab: 1, search_url }
    }

    fn alloc_tab(&mut self, url: String, activate: bool) -> u64 {
        let id = self.next_tab;
        self.next_tab += 1;
        self.tabs.insert(id, HeadlessTab { url, pending_url: None, title: String::new(), loading: true, crashed: false });
        self.tab_order.push(id);
        if activate || self.active.is_none() {
            self.active = Some(id);
        }
        id
    }

    /// Removes `id` and selects its deterministic neighbour (next tab, else previous, else none).
    fn remove_tab(&mut self, id: u64) -> bool {
        if self.tabs.remove(&id).is_none() {
            return false;
        }
        let idx = self.tab_order.iter().position(|&t| t == id);
        if let Some(i) = idx {
            self.tab_order.remove(i);
            if self.active == Some(id) {
                self.active = self.tab_order.get(i).copied().or_else(|| i.checked_sub(1).and_then(|p| self.tab_order.get(p).copied()));
            }
        } else if self.active == Some(id) {
            self.active = self.tab_order.first().copied();
        }
        true
    }

    fn drain_into(&mut self, engine: &mut dyn Engine, mut out: Option<&mut Vec<HeadlessOpEvent>>) {
        for e in engine.take_events() {
            match e {
                Event::Url(t, u) => {
                    let Some(TabId(t)) = t.tab() else { continue };
                    if let Some(tab) = self.tabs.get_mut(&t) {
                        tab.url = u;
                        tab.pending_url = None;
                    }
                }
                Event::Title(t, title) => {
                    let Some(TabId(t)) = t.tab() else { continue };
                    if let Some(tab) = self.tabs.get_mut(&t) {
                        tab.title = title;
                    }
                }
                Event::Loading { tab, loading, .. } => {
                    let Some(TabId(tab)) = tab.tab() else { continue };
                    if let Some(t) = self.tabs.get_mut(&tab) {
                        t.loading = loading;
                        if loading {
                            t.crashed = false;
                        }
                    }
                    if let Some(q) = out.as_deref_mut() {
                        q.push(HeadlessOpEvent::Loading { tab, loading });
                    }
                }
                Event::Loaded(tab) => {
                    let Some(TabId(tab)) = tab.tab() else { continue };
                    if let Some(t) = self.tabs.get_mut(&tab) {
                        t.crashed = false;
                    }
                }
                Event::CdpResult { id, ok, result, .. } => {
                    if let Some(q) = out.as_deref_mut() {
                        q.push(HeadlessOpEvent::CdpResult { id, ok, result });
                    }
                }
                Event::OpenTab { url, foreground, private, .. } => {
                    if private || lointain_core::url::is_internal(&url) {
                        continue;
                    }
                    let id = self.alloc_tab(url.clone(), foreground);
                    engine.send(Command::CreateTab { tab: TabId(id).into(), url, jar: 0 });
                }
                Event::LoadFailed(tab, url) => {
                    let Some(TabId(tab)) = tab.tab() else { continue };
                    if let Some(t) = self.tabs.get_mut(&tab) {
                        t.loading = false;
                    }
                    if let Some(q) = out.as_deref_mut() {
                        q.push(HeadlessOpEvent::LoadFailed { tab, url });
                    }
                }
                Event::LoadFailedDetail { tab, url, code, error } => {
                    let Some(TabId(tab)) = tab.tab() else { continue };
                    if code != 0 && lointain_engine::is_ignored_load_error(code, &error) {
                        continue;
                    }
                    if let Some(t) = self.tabs.get_mut(&tab) {
                        t.loading = false;
                    }
                    if let Some(q) = out.as_deref_mut() {
                        q.push(HeadlessOpEvent::LoadFailedDetail { tab, url, error });
                    }
                }
                Event::Crashed(tab) => {
                    let Some(TabId(tab)) = tab.tab() else { continue };
                    if let Some(t) = self.tabs.get_mut(&tab) {
                        t.loading = false;
                        t.crashed = true;
                    }
                    if let Some(q) = out.as_deref_mut() {
                        q.push(HeadlessOpEvent::Crashed { tab });
                    }
                }
                Event::CrashedDetail { tab, .. } => {
                    let Some(TabId(tab)) = tab.tab() else { continue };
                    if let Some(t) = self.tabs.get_mut(&tab) {
                        t.loading = false;
                        t.crashed = true;
                    }
                }
                Event::Closed(tab) => {
                    let Some(TabId(tab)) = tab.tab() else { continue };
                    self.remove_tab(tab);
                    if let Some(q) = out.as_deref_mut() {
                        q.push(HeadlessOpEvent::Closed { tab });
                    }
                }
                _ => {}
            }
        }
    }

    pub fn drain(&mut self, engine: &mut dyn Engine) {
        self.drain_into(engine, None);
    }

    pub fn wait_ready(&mut self, engine: &mut dyn Engine, turn: &mut dyn FnMut(), timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        while !engine.ready() {
            if Instant::now() > deadline {
                return Err("Chromium did not become ready in time".into());
            }
            turn();
            self.drain(engine);
        }
        Ok(())
    }

    /// Drives a shared [`PageOp`] to completion over hidden Chromium.
    fn run_page_op(
        &mut self,
        engine: &mut dyn Engine,
        turn: &mut dyn FnMut(),
        tab: u64,
        req: PageRequest,
        timeout_override_ms: Option<u64>,
    ) -> IpcResponse {
        let origin = Instant::now();
        let (mut op_opt, effects) = PageOp::start_with_timeout(tab, req, timeout_override_ms, None, 0, &mut ipc::next_cdp_id);
        if let Some(resp) = self.apply_effects(engine, turn, effects) {
            return resp;
        }
        let mut batch = Vec::new();
        while let Some(op) = op_opt.take() {
            turn();
            batch.clear();
            self.drain_into(engine, Some(&mut batch));
            let now_ms = origin.elapsed().as_millis().min(u64::MAX as u128) as u64;
            let mut still = Some(op);
            for ev in batch.drain(..) {
                let Some(cur) = still.take() else { break };
                let op_ev = match &ev {
                    HeadlessOpEvent::CdpResult { id, ok, result } => OpEvent::CdpResult { id: *id, ok: *ok, result },
                    HeadlessOpEvent::Loading { tab, loading } => OpEvent::Loading { tab: *tab, loading: *loading },
                    HeadlessOpEvent::LoadFailed { tab, url } => OpEvent::LoadFailed { tab: *tab, url },
                    HeadlessOpEvent::LoadFailedDetail { tab, url, error } => OpEvent::LoadFailedDetail { tab: *tab, url, error },
                    HeadlessOpEvent::Crashed { tab } => OpEvent::Crashed { tab: *tab },
                    HeadlessOpEvent::Closed { tab } => OpEvent::Closed { tab: *tab },
                };
                let (next, effects) = cur.step(op_ev, now_ms, &mut ipc::next_cdp_id);
                if let Some(resp) = self.apply_effects(engine, turn, effects) {
                    return resp;
                }
                still = next;
            }
            if let Some(cur) = still {
                let now_ms = origin.elapsed().as_millis().min(u64::MAX as u128) as u64;
                let (next, effects) = cur.step(OpEvent::Tick, now_ms, &mut ipc::next_cdp_id);
                if let Some(resp) = self.apply_effects(engine, turn, effects) {
                    return resp;
                }
                op_opt = next;
            }
        }
        IpcResponse::err(lointain_core::cli::PAGE_TIMEOUT)
    }

    fn apply_effects(&mut self, engine: &mut dyn Engine, turn: &mut dyn FnMut(), effects: Vec<OpEffect>) -> Option<IpcResponse> {
        for eff in effects {
            match eff {
                OpEffect::SendCdp { id, tab, method, params } => {
                    engine.send(Command::Cdp { id, tab: TabId(tab).into(), method, params });
                }
                OpEffect::WakeAfterMs(_) => {}
                OpEffect::Complete(resp) => return Some(resp),
                OpEffect::CompleteGoto { tab } => {
                    // Brief post-load settle so DOM & title finish updating (Intentional #6).
                    // Capture tab-loss events during settle so a closed/crashed/failed tab never
                    // answers `ok: true` with `data: null`.
                    let settle = Instant::now() + Duration::from_millis(120);
                    let mut settled = Vec::new();
                    let mut load_fail: Option<String> = None;
                    while Instant::now() < settle {
                        turn();
                        settled.clear();
                        self.drain_into(engine, Some(&mut settled));
                        for ev in &settled {
                            match ev {
                                HeadlessOpEvent::Closed { tab: t } if *t == tab => {
                                    return Some(IpcResponse::err("tab closed"));
                                }
                                HeadlessOpEvent::Crashed { tab: t } if *t == tab => {
                                    return Some(IpcResponse::err(page_op::TAB_CRASHED));
                                }
                                HeadlessOpEvent::LoadFailedDetail { tab: t, url, error } if *t == tab => {
                                    let detail = if !error.trim().is_empty() { error.as_str() } else { url.as_str() };
                                    return Some(IpcResponse::err(page_op::format_load_failed(detail)));
                                }
                                HeadlessOpEvent::LoadFailed { tab: t, url } if *t == tab => {
                                    load_fail = Some(url.clone());
                                }
                                _ => {}
                            }
                        }
                    }
                    if let Some(fallback) = load_fail {
                        return Some(IpcResponse::err(page_op::format_load_failed(&fallback)));
                    }
                    if self.tabs.get(&tab).is_some_and(|t| t.crashed) {
                        return Some(IpcResponse::err(page_op::TAB_CRASHED));
                    }
                    if let Some(t) = self.tabs.get_mut(&tab)
                        && let Some(pending) = t.pending_url.take()
                    {
                        t.url = pending;
                    }
                    let Some(info) = self.tab_info(tab) else {
                        return Some(IpcResponse::err("tab closed"));
                    };
                    return Some(IpcResponse::ok(info));
                }
            }
        }
        None
    }

    fn wait_load_for(
        &mut self,
        engine: &mut dyn Engine,
        turn: &mut dyn FnMut(),
        tab: u64,
        timeout: Duration,
        prev_url: Option<String>,
        target_url: Option<String>,
    ) -> Result<(), String> {
        let timeout_ms = timeout.as_millis().min(u64::MAX as u128) as u64;
        let resp = self.run_page_op(engine, turn, tab, PageRequest::Goto { timeout_ms, prev_url, target_url }, None);
        if resp.ok { Ok(()) } else { Err(resp.error.unwrap_or_else(|| lointain_core::cli::PAGE_TIMEOUT.into())) }
    }

    pub fn tab_info(&self, id: u64) -> Option<TabInfo> {
        let t = self.tabs.get(&id)?;
        Some(TabInfo {
            id,
            space_id: 1,
            space: "Headless".into(),
            title: t.title.clone(),
            url: t.url.clone(),
            active: self.active == Some(id),
            pinned: false,
            loading: t.loading,
            private: false,
            crashed: t.crashed,
        })
    }

    fn validate_space(space: Option<&str>) -> Result<(), String> {
        match space {
            None => Ok(()),
            Some(name) if name.eq_ignore_ascii_case("Headless") => Ok(()),
            Some(name) => Err(format!("space '{name}' not found")),
        }
    }

    fn navigate_existing(&mut self, engine: &mut dyn Engine, id: u64, url: String) {
        self.active = Some(id);
        if let Some(t) = self.tabs.get_mut(&id) {
            t.pending_url = Some(url.clone());
            t.loading = true;
            t.crashed = false;
        }
        engine.send(Command::Navigate { tab: TabId(id).into(), url });
    }

    pub fn open_or_goto(&mut self, engine: &mut dyn Engine, turn: &mut dyn FnMut(), tab: Option<u64>, raw_url: &str, timeout: Duration) -> Result<u64, String> {
        let url = ipc::resolve_url(raw_url, &self.search_url);
        if lointain_core::url::is_internal(&url) {
            return Err("cannot open native lointain:// tab in headless mode".into());
        }
        let (id, prev_url, existing) = match tab {
            Some(id) => {
                let Some(prev) = self.tabs.get(&id).map(|t| t.pending_url.clone().unwrap_or_else(|| t.url.clone())) else {
                    return Err(format!("tab {id} not found"));
                };
                self.navigate_existing(engine, id, url.clone());
                (id, Some(prev), true)
            }
            None => match self.active.filter(|id| self.tabs.contains_key(id)) {
                Some(id) => {
                    let prev = self.tabs.get(&id).map(|t| t.pending_url.clone().unwrap_or_else(|| t.url.clone()));
                    self.navigate_existing(engine, id, url.clone());
                    (id, prev, true)
                }
                None => {
                    let id = self.alloc_tab(url.clone(), true);
                    engine.send(Command::CreateTab { tab: TabId(id).into(), url: url.clone(), jar: 0 });
                    (id, None, false)
                }
            },
        };
        if let Err(e) = self.wait_load_for(engine, turn, id, timeout, prev_url, Some(url)) {
            if existing
                && let Some(t) = self.tabs.get_mut(&id)
            {
                t.pending_url = None;
                t.loading = false;
            }
            return Err(e);
        }
        Ok(id)
    }

    pub fn handle_ipc(&mut self, engine: &mut dyn Engine, turn: &mut dyn FnMut(), req: IpcRequest) -> (IpcResponse, bool) {
        if let IpcRequest::Shutdown = req {
            return (IpcResponse::ok(serde_json::json!({ "stopped": true })), true);
        }
        (self.respond(engine, turn, req, None).unwrap_or_else(IpcResponse::err), false)
    }

    /// The tab a page command runs in: `tab`, or the active one (rejecting missing or native tabs).
    fn page_tab(&self, tab: Option<u64>) -> Result<u64, String> {
        let id = match tab {
            Some(id) if self.tabs.contains_key(&id) => id,
            Some(id) => return Err(format!("tab {id} not found")),
            None => self.active.ok_or_else(|| page_op::NO_ACTIVE_TAB.to_string())?,
        };
        if let Some(t) = self.tabs.get(&id) {
            page_op::check_automatable_tab(&t.url)?;
            if t.crashed {
                return Err(page_op::TAB_CRASHED.into());
            }
        }
        Ok(id)
    }

    /// Answers one request; an `Err` is sent back as an error response.
    fn respond(
        &mut self,
        engine: &mut dyn Engine,
        turn: &mut dyn FnMut(),
        req: IpcRequest,
        timeout_override_ms: Option<u64>,
    ) -> Result<IpcResponse, String> {
        match req {
            IpcRequest::WithTimeout { timeout_ms, req } => self.respond(engine, turn, *req, Some(timeout_ms)),
            IpcRequest::Status => {
                let active_tab = self.active.and_then(|id| self.tab_info(id));
                let info = StatusInfo {
                    running: true,
                    pid: std::process::id(),
                    config_dir: files::config_dir().display().to_string(),
                    socket: String::new(),
                    active_space: Some("Headless".into()),
                    active_tab,
                    spaces: 1,
                    tabs: self.tabs.len(),
                };
                Ok(IpcResponse::ok(info))
            }
            IpcRequest::Open { url, space, private, .. } => {
                if private {
                    return Err("private browsing is not supported in headless mode".into());
                }
                Self::validate_space(space.as_deref())?;
                let resolved = ipc::resolve_url(&url, &self.search_url);
                if lointain_core::url::is_internal(&resolved) {
                    return Err("cannot open native lointain:// tab in headless mode".into());
                }
                // Headless has no background-tab window UI (Intentional #3) and returns synchronously (Drift 20).
                let id = self.alloc_tab(resolved.clone(), true);
                engine.send(Command::CreateTab { tab: TabId(id).into(), url: resolved, jar: 0 });
                Ok(IpcResponse::ok(self.tab_info(id)))
            }
            IpcRequest::Tabs { space, all } => {
                if !all {
                    Self::validate_space(space.as_deref())?;
                }
                let list: Vec<TabInfo> = self.tab_order.iter().filter_map(|&id| self.tab_info(id)).collect();
                Ok(IpcResponse::ok(list))
            }
            IpcRequest::Focus { tab } => {
                if !self.tabs.contains_key(&tab) {
                    return Err(format!("tab {tab} not found"));
                }
                self.active = Some(tab);
                Ok(IpcResponse::ok(self.tab_info(tab)))
            }
            IpcRequest::Close { tab } => {
                let id = match tab {
                    Some(id) if self.tabs.contains_key(&id) => id,
                    Some(id) => return Err(format!("tab {id} not found")),
                    None => self.active.ok_or_else(|| "no active tab to close".to_string())?,
                };
                self.remove_tab(id);
                engine.send(Command::CloseTab(TabId(id).into()));
                Ok(IpcResponse::ok(serde_json::json!({ "closed": id })))
            }
            IpcRequest::Goto { tab, url, timeout_ms } => {
                let id = self.open_or_goto(engine, turn, tab, &url, Duration::from_millis(timeout_ms))?;
                Ok(IpcResponse::ok(self.tab_info(id)))
            }
            other => match PageRequest::try_from_ipc(other) {
                Ok((tab, page_req)) => {
                    let id = if page_req.needs_tab() { self.page_tab(tab)? } else { 0 };
                    Ok(self.run_page_op(engine, turn, id, page_req, timeout_override_ms))
                }
                Err(_) => Err("command is only supported on the live Lointain app".into()),
            },
        }
    }
}

#[cfg(target_os = "macos")]
fn run_oneshot_headless(dir: &Path, parsed: &ParsedCli) -> Result<i32, String> {
    let loaded = files::load(dir);
    let scratch = std::env::temp_dir().join(format!("lointain-cli-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&scratch);
    let profile = scratch.canonicalize().unwrap_or(scratch.clone());
    let timeout = Duration::from_secs_f64(parsed.global.timeout_secs);
    let json = parsed.global.json;

    let res = lointain_engine::run_hidden(profile, |engine, turn| -> Result<serde_json::Value, String> {
        let mut world = HeadlessWorld::new(loaded.config.search.url.clone());
        world.wait_ready(engine, turn, Duration::from_secs(20))?;
        match &parsed.cmd {
            Cmd::Goto { url } => {
                let id = world.open_or_goto(engine, turn, None, url, timeout)?;
                Ok(serde_json::to_value(world.tab_info(id)).unwrap_or_default())
            }
            cmd => {
                let Some(u) = page_url(cmd) else { return Err("unsupported one-shot headless command".into()) };
                let id = world.open_or_goto(engine, turn, None, u, timeout)?;
                let req = page_request(cmd, Some(id), timeout_ms(parsed)).expect("a page command");
                let (resp, _) = world.handle_ipc(engine, turn, req);
                response_data(resp, "")
            }
        }
    });
    let _ = std::fs::remove_dir_all(&scratch);
    let (data, _intruded) = res?;
    print_page_result(&parsed.cmd, data?, json)?;
    Ok(0)
}

#[cfg(target_os = "macos")]
fn run_headless_daemon(dir: &Path, name: &str) -> Result<(), String> {
    let loaded = files::load(dir);
    let sock = ipc::session_socket_path(dir, name);
    let profile = ipc::session_profile_dir(dir, name);
    ipc::ensure_socket_parent(&sock)?;
    let _ = std::fs::create_dir_all(&profile);
    let profile = profile.canonicalize().unwrap_or(profile);
    let _ = std::fs::remove_file(&sock);

    let listener = UnixListener::bind(&sock).map_err(|e| format!("bind {}: {e}", sock.display()))?;
    if !ipc::make_private(&sock) {
        let _ = std::fs::remove_file(&sock);
        return Err(format!("could not make the session socket {} private (0600)", sock.display()));
    }
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;

    let result = lointain_engine::run_hidden(profile, |engine, turn| -> Result<(), String> {
        let mut world = HeadlessWorld::new(loaded.config.search.url.clone());
        world.wait_ready(engine, turn, Duration::from_secs(20))?;
        let mut last_activity = Instant::now();
        let idle_limit = Duration::from_secs(30 * 60);
        loop {
            turn();
            world.drain(engine);
            match listener.accept() {
                Ok((mut stream, _)) => {
                    if !ipc::same_user(&stream) {
                        continue; // another user's connection: closed unanswered
                    }
                    last_activity = Instant::now();
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
                    let (resp, quit) = match ipc::read_request(&stream) {
                        None => continue,
                        Some(Ok(req)) => world.handle_ipc(engine, turn, req),
                        Some(Err(resp)) => (resp, false),
                    };
                    ipc::write_response(&mut stream, &resp);
                    if quit {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if last_activity.elapsed() > idle_limit {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        Ok(())
    });
    let _ = std::fs::remove_file(&sock);
    result.and_then(|(inner, _)| inner)
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use lointain_core::cli::{ConfigCmd, KeysCmd, ThemeCmd};
    use lointain_core::config::Config;
    use lointain_core::settings::SETTINGS;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lointain-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn cli_unpins_one_default_extension_without_losing_the_others() {
        let dir = temp_dir("dock-pins");
        let mut ids = Vec::new();
        for name in ["first", "second", "third", "background"] {
            let path = dir.join(name);
            std::fs::create_dir_all(&path).unwrap();
            let manifest = if name == "background" { "{}" } else { r#"{"options_page":"options.html"}"# };
            std::fs::write(path.join("manifest.json"), manifest).unwrap();
            ids.push(extensions::unpacked_id(&path));
        }
        std::fs::write(dir.join("config.toml"), r#"extensions = ["first", "second", "third", "background"]"#).unwrap();
        run_extensions(&dir, &ExtCmd::Pin(ids[1].clone()), false).unwrap();
        assert!(files::load(&dir).config.sidebar.pinned_extensions.is_empty());
        run_extensions(&dir, &ExtCmd::Unpin(ids[1].clone()), false).unwrap();
        let pins = files::load(&dir).config.sidebar.pinned_extensions;
        assert_eq!(&pins[..2], &[ids[0].clone(), ids[2].clone()]);
        assert!(!pins.contains(&ids[1]) && !pins.contains(&ids[3]));
        run_extensions(&dir, &ExtCmd::Pin(ids[1].clone()), false).unwrap();
        let mut expected = pins;
        expected.push(ids[1].clone());
        assert_eq!(files::load(&dir).config.sidebar.pinned_extensions, expected);
        config_edit::save_config_key(&dir.join("config.toml"), Some("sidebar"), "pinned_extensions",
            &TomlValue::StrArray(vec![ids[0].clone()])).unwrap();
        assert!(run_extensions(&dir, &ExtCmd::Unpin(ids[0].clone()), false).unwrap_err().contains("sidebar.extensions"));
        assert_eq!(files::load(&dir).config.sidebar.pinned_extensions, vec![ids[0].clone()]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cli_config_modifies_and_resets_every_setting_parameter() {
        let dir = temp_dir("all-settings");
        let updates: &[(&str, &str)] = &[
            ("transparency", "high"),
            ("extensions", "/tmp/ext-a, /tmp/ext-b"),
            ("restore_session", "false"),
            ("icon_labels", "true"),
            ("text_size", "large"),
            ("search.name", "Kagi"),
            ("search.url", "https://kagi.com/search?q={}"),
            ("search.suggest", "off"),
            ("sidebar.side", "right"),
            ("sidebar.visible", "false"),
            ("sidebar.extensions", "false"),
            ("sidebar.swipe_spaces", "false"),
            ("sidebar.extension_open", "tab"),
            ("sidebar.popup", "left"),
            ("sidebar.pinned_extensions", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
            ("pages.scheme", "dark"),
            ("downloads.folder", "~/."), // a folder every machine has
            ("downloads.sidebar", "false"),
            ("downloads.preview_pdfs", "false"),
            ("ai.provider", "ollama"),
            ("ai.model", "llama3.2"),
            ("ai.endpoint", "http://127.0.0.1:11434"),
            ("tabs.sleep_after", "45"),
            ("tabs.max_awake", "8"),
            ("shelf.keep_days", "2 weeks"),
            ("history.keep_days", "forever"),
            ("privacy.save_passwords", "on"),
            ("agents.ask", "false"),
            ("agents.program", "codex"),
        ];
        assert_eq!(updates.len(), SETTINGS.len(), "test must exercise every Config parameter");

        // List works on default config.
        assert_eq!(run_config(&dir, &ConfigCmd::List, true).unwrap(), 0);
        let listed: Vec<String> = config_rows(&Config::default()).iter().map(|r| r["key"].as_str().unwrap().into()).collect();
        for spec in SETTINGS {
            assert_eq!(listed.iter().any(|k| k == spec.key), spec.section.offered(), "{} in `config list`", spec.key);
        }

        for (k, v) in updates {
            assert_eq!(
                run_config(&dir, &ConfigCmd::Set((*k).into(), (*v).into()), true).unwrap(),
                0,
                "failed setting {k}={v}"
            );
            assert_eq!(run_config(&dir, &ConfigCmd::Get((*k).into()), true).unwrap(), 0);
        }

        let loaded = files::load(&dir);
        assert!(loaded.config_ok, "problems: {:?}", loaded.problems);
        assert_eq!(loaded.config.transparency, "high");
        assert_eq!(loaded.config.extensions, vec!["/tmp/ext-a", "/tmp/ext-b"]);
        assert!(!loaded.config.restore_session);
        assert!(loaded.config.icon_labels);
        assert_eq!(loaded.config.search.name, "Kagi");
        assert_eq!(loaded.config.search.url, "https://kagi.com/search?q={}");
        assert_eq!(loaded.config.search.suggest, lointain_core::config::Suggest::Off);
        assert_eq!(loaded.config.sidebar.side, "right");
        assert!(!loaded.config.sidebar.visible);
        assert!(!loaded.config.sidebar.extensions);
        assert!(!loaded.config.sidebar.swipe_spaces);
        assert_eq!(loaded.config.sidebar.extension_open, "tab");
        assert_eq!(loaded.config.sidebar.popup, "left");
        assert_eq!(loaded.config.sidebar.pinned_extensions, vec!["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"]);
        assert_eq!(loaded.config.pages.scheme, "dark");
        assert_eq!(loaded.config.downloads.folder, "~/.");
        assert!(!loaded.config.downloads.sidebar);
        assert!(!loaded.config.downloads.preview_pdfs);
        assert_eq!(loaded.config.ai.provider, "ollama");
        assert_eq!(loaded.config.ai.model, "llama3.2");
        assert_eq!(loaded.config.ai.endpoint, "http://127.0.0.1:11434");
        assert_eq!(loaded.config.tabs.sleep_after, 45);
        assert_eq!(loaded.config.tabs.max_awake, 8);
        assert_eq!(loaded.config.shelf.keep_days, 14);
        assert_eq!(loaded.config.history.keep_days, 0);
        assert!(loaded.config.privacy.save_passwords);

        // Sleeping tabs from the CLI: any whole number of minutes, `never`, or a number with a unit.
        for (raw, minutes) in [("0", 0), ("never", 0), ("7", 7), ("2h", 120), ("720", 720)] {
            assert_eq!(run_config(&dir, &ConfigCmd::Set("tabs.sleep_after".into(), raw.into()), false).unwrap(), 0, "{raw}");
            assert_eq!(files::load(&dir).config.tabs.sleep_after, minutes, "{raw}");
        }
        assert!(run_config(&dir, &ConfigCmd::Set("tabs.sleep_after".into(), "-1".into()), false).is_err());
        assert!(run_config(&dir, &ConfigCmd::Set("tabs.sleep_after".into(), "soon".into()), false).is_err());
        assert_eq!(files::load(&dir).config.tabs.sleep_after, 720, "a refused value changes nothing");

        // Invalid values are refused without corrupting config.toml.
        assert!(run_config(&dir, &ConfigCmd::Set("pages.scheme".into(), "bogus".into()), false).is_err());
        assert!(run_config(&dir, &ConfigCmd::Set("spaces".into(), "Home".into()), false).is_err());
        assert!(run_config(&dir, &ConfigCmd::Set("ai.provider".into(), "unknown".into()), false).is_err());
        assert!(run_config(&dir, &ConfigCmd::Set("downloads.folder".into(), "/nonexistent/lointain/dl".into()), false).is_err());
        assert!(run_config(&dir, &ConfigCmd::Set("downloads.folder".into(), "/etc/hosts".into()), false).unwrap_err().contains("a file, not a folder"));
        assert!(run_config(&dir, &ConfigCmd::Set("does.not.exist".into(), "1".into()), false).is_err());

        // Reset one key restores only that key.
        assert_eq!(run_config(&dir, &ConfigCmd::Reset(Some("pages.scheme".into())), false).unwrap(), 0);
        let after_one = files::load(&dir).config;
        assert_eq!(after_one.pages.scheme, Config::default().pages.scheme);
        assert_eq!(after_one.transparency, "high");

        // Reset all restores everything except extensions and what no surface offers.
        assert_eq!(run_config(&dir, &ConfigCmd::Reset(None), false).unwrap(), 0);
        let after_all = files::load(&dir).config;
        assert_eq!(after_all.extensions, vec!["/tmp/ext-a", "/tmp/ext-b"]);
        assert_eq!(after_all.ai, loaded.config.ai, "a hidden setting is not wiped unseen");
        assert_eq!(Config { extensions: vec![], ai: Default::default(), ..after_all }, Config::default());

        // The theme scheme shortcut works and validates.
        let parsed = lointain_core::cli::parse_args(&["theme".into(), "scheme".into(), "light".into()]).unwrap();
        assert_eq!(run_theme(&dir, &parsed, &ThemeCmd::Scheme("light".into()), Duration::from_secs(1), true).unwrap(), 0);
        assert_eq!(files::load(&dir).config.pages.scheme, "light");
        assert!(run_theme(&dir, &parsed, &ThemeCmd::Scheme("invalid".into()), Duration::from_secs(1), true).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cli_keys_lists_sets_replaces_unbinds_and_resets_shortcuts() {
        let dir = temp_dir("keys");
        let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();
        assert_eq!(run_keys(&dir, &KeysCmd::List, true).unwrap(), 0);
        assert_eq!(run_keys(&dir, &KeysCmd::Get("sidebar.toggle".into()), true).unwrap(), 0);

        // macOS-reserved chord is refused.
        assert!(run_keys(
            &dir,
            &KeysCmd::Set { id: "sidebar.toggle".into(), chords: vec!["cmd+q".into()], replace: false },
            false
        ).is_err());

        // Unknown command is refused.
        assert!(run_keys(
            &dir,
            &KeysCmd::Set { id: "nope.cmd".into(), chords: vec!["cmd+b".into()], replace: false },
            false
        ).is_err());

        // Rebind to a free chord succeeds.
        assert_eq!(
            run_keys(
                &dir,
                &KeysCmd::Set { id: "sidebar.toggle".into(), chords: vec!["cmd+b".into()], replace: false },
                true
            )
            .unwrap(),
            0
        );
        assert_eq!(load_keymap(&dir, &actions).unwrap().hint("sidebar.toggle"), "⌘B");

        // Conflict without --replace is refused; with --replace it reassigns cleanly.
        assert!(run_keys(
            &dir,
            &KeysCmd::Set { id: "page.dev_tools".into(), chords: vec!["cmd+b".into()], replace: false },
            false
        ).is_err());
        assert_eq!(
            run_keys(
                &dir,
                &KeysCmd::Set { id: "page.dev_tools".into(), chords: vec!["cmd+b".into()], replace: true },
                true
            )
            .unwrap(),
            0
        );
        let km = load_keymap(&dir, &actions).unwrap();
        assert_eq!(km.hint("page.dev_tools"), "⌘B");
        assert_eq!(km.hint("sidebar.toggle"), "");

        // Unbind and reset.
        assert_eq!(run_keys(&dir, &KeysCmd::Unbind("page.dev_tools".into()), true).unwrap(), 0);
        assert_eq!(load_keymap(&dir, &actions).unwrap().hint("page.dev_tools"), "");
        assert_eq!(run_keys(&dir, &KeysCmd::Reset { id: Some("sidebar.toggle".into()), replace: false }, true).unwrap(), 0);
        assert_eq!(load_keymap(&dir, &actions).unwrap().hint("sidebar.toggle"), "⌘S");

        // Stealing sidebar.toggle's default (cmd+s) makes `keys reset sidebar.toggle` refuse unless `--replace`.
        assert_eq!(
            run_keys(&dir, &KeysCmd::Set { id: "page.dev_tools".into(), chords: vec!["cmd+s".into()], replace: true }, true).unwrap(),
            0
        );
        let reset_err = run_keys(&dir, &KeysCmd::Reset { id: Some("sidebar.toggle".into()), replace: false }, true).unwrap_err();
        assert!(reset_err.contains("page.dev_tools") && reset_err.contains("--replace"), "unexpected reset conflict error: {reset_err}");
        assert_eq!(run_keys(&dir, &KeysCmd::Reset { id: Some("sidebar.toggle".into()), replace: true }, true).unwrap(), 0);
        let km = load_keymap(&dir, &actions).unwrap();
        assert_eq!(km.hint("sidebar.toggle"), "⌘S");
        assert_eq!(km.hint("page.dev_tools"), "");

        // Reset all restores full default keymap.
        assert_eq!(run_keys(&dir, &KeysCmd::Reset { id: None, replace: false }, true).unwrap(), 0);
        assert_eq!(load_keymap(&dir, &actions).unwrap().hint("sidebar.toggle"), "⌘S");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_stop_rejects_path_traversal_names() {
        let dir = temp_dir("session-stop");
        for bad in ["../escape", "a/b", "", ".", "..", "/tmp/evil"] {
            let err = run_session_cmd(&dir, &SessionCmd::Stop(bad.into()), false).unwrap_err();
            assert!(!err.contains("is not running"), "bad session name {bad:?} must fail validation before probing disk: {err}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn page_socket_wait_outwaits_every_page_op_budget() {
        let eval = IpcRequest::Eval { tab: None, expr: "1+1".into() };
        assert_eq!(page_socket_wait(&eval), Duration::from_secs(17));
        let eval_short = IpcRequest::WithTimeout { timeout_ms: 4_000, req: Box::new(eval.clone()) };
        assert_eq!(page_socket_wait(&eval_short), Duration::from_secs(6));
        let eval_long = IpcRequest::WithTimeout { timeout_ms: 40_000, req: Box::new(eval) };
        assert_eq!(page_socket_wait(&eval_long), Duration::from_secs(42));
        let press = IpcRequest::Press { tab: None, key: "Enter".into() };
        assert_eq!(page_socket_wait(&press), Duration::from_secs(12));
        let wait_short = IpcRequest::Wait { tab: None, spec: lointain_core::cli::WaitSpec::Selector { selector: "#x".into() }, timeout_ms: 1000 };
        assert_eq!(page_socket_wait(&wait_short), Duration::from_secs(3));
        let goto_long = IpcRequest::Goto { tab: None, url: "https://a.example/".into(), timeout_ms: 120_000 };
        assert_eq!(page_socket_wait(&goto_long), Duration::from_secs(62));
    }

    #[test]
    fn busy_session_socket_timeout_maps_to_plain_message() {
        let dir = temp_dir("busy-sock");
        let sock = dir.join("busy.sock");
        let listener = UnixListener::bind(&sock).unwrap();
        let hold = std::thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            std::thread::sleep(Duration::from_millis(250));
        });
        let err = ipc::send_request_typed(&sock, &IpcRequest::Status, Duration::from_millis(40)).unwrap_err();
        assert_eq!(err, ipc::IpcError::Timeout);
        assert_eq!(err.clone().into_cli_message(Some("c")), "session 'c' is busy with another command");
        assert_eq!(err.into_cli_message(None), "Lointain is busy with another command");
        hold.join().unwrap();
        let missing = ipc::send_request_typed(&dir.join("missing.sock"), &IpcRequest::Status, Duration::from_millis(40)).unwrap_err();
        assert!(matches!(missing, ipc::IpcError::Connect(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// `lointain spaces jars`: each Space's cookie jar as the last start wrote it (`jars.json`), the
/// jars kept on disk that no Space uses (a renamed Space, a start that did not restore the whole
/// session: a Space of that name takes its jar back), and the ones let go, removed at the next
/// start. Read from disk: no running app needed.
fn print_jars(profile: &std::path::Path, json: bool) {
    let map = crate::jars::read_jar_map(profile);
    let on_disk = lointain_engine::jars_on_disk(profile);
    if json {
        println!("{}", serde_json::json!({ "spaces": map.spaces, "archived": map.archived, "kept": map.kept, "dropped": map.dropped, "on_disk": on_disk }));
        return;
    }
    let folder = |j: u64| if j == 0 { "Default (the original profile)".to_string() } else { format!("Jar-{j}") };
    for (name, j) in &map.spaces {
        println!("{name}: jar {j}, {}", folder(*j));
    }
    for (id, j) in &map.archived {
        println!("space on the shelf #{id}: jar {j}, {}", folder(*j));
    }
    for (name, j) in &map.kept {
        let last = if name.is_empty() { String::new() } else { format!(", last used by {name} (a Space named {name} takes it back)") };
        println!("kept: jar {j}, {}{last}: no Space uses it now", folder(*j));
    }
    for j in &map.dropped {
        println!("dropped: jar {j}, {}: removed at the next start", folder(*j));
    }
    if map.spaces.is_empty() && on_disk.is_empty() {
        println!("no cookie jars yet: they are listed after Lointain has started once");
    }
}

/// Whether a Lointain is listening on `sock` (a connection is accepted), not merely whether the
/// file is there: a crash leaves the socket file behind.
pub fn app_listening(sock: &std::path::Path) -> bool {
    UnixStream::connect(sock).is_ok()
}
