//! CLI command execution: live IPC client, headless Chromium automation (one-shot and persistent
//! `--session` daemon), and app/config management.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use lointain_core::cli::{
    Cmd, ConfigCmd, ExtCmd, HELP_OVERVIEW, IpcRequest, IpcResponse, ModCmd, ParsedCli, SessionCmd, SnapshotResult,
    SpaceCmd, SpaceInfo, StatusInfo, TabInfo, ThemeCmd, WaitSpec, decode_base64, focus_target_js,
    format_snapshot_human, parse_key_combo, resolve_target_js, scroll_js, snapshot_js, text_js, wait_condition_js,
};
use lointain_core::commands::Action;
use lointain_core::config::Config;
use lointain_core::config_edit::{self, TomlValue};
use lointain_engine::{Command, Engine, Event};

use crate::{extensions, files, ipc, mods};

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

fn print_error(json: bool, msg: &str) {
    if json {
        println!("{}", serde_json::to_string(&IpcResponse::err(msg)).unwrap_or_default());
    } else {
        eprintln!("error: {msg}");
    }
}

fn print_json(val: &impl serde::Serialize) {
    println!("{}", serde_json::to_string_pretty(val).unwrap_or_default());
}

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
            if json {
                print_json(&serde_json::json!({ "name": "lointain", "version": v }));
            } else {
                println!("lointain {v}");
            }
            Ok(0)
        }
        Cmd::Status => {
            let sock = target_socket(dir, parsed)?;
            match ipc::send_request(&sock, &IpcRequest::Status, timeout) {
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
                            println!("  active: [{}] {} — {}", t.id, t.title, t.url);
                        }
                    }
                    Ok(0)
                }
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
                    if json {
                        print_json(&info);
                    } else {
                        println!("Lointain is not running (socket: {})", info.socket);
                    }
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
            if json {
                print_json(&data);
            } else if let Ok(t) = serde_json::from_value::<TabInfo>(data) {
                println!("opened [{}] {}", t.id, t.url);
            }
            Ok(0)
        }
        Cmd::Tabs { space, all } => {
            let req = IpcRequest::Tabs { space: space.clone(), all: *all };
            let data = call_target(dir, parsed, &req, timeout)?;
            if json {
                print_json(&data);
            } else if let Ok(tabs) = serde_json::from_value::<Vec<TabInfo>>(data) {
                if tabs.is_empty() {
                    println!("(no tabs)");
                } else {
                    for t in tabs {
                        let mark = if t.active { "*" } else { " " };
                        let pin = if t.pinned { " [pin]" } else { "" };
                        let title = if t.title.is_empty() { "(untitled)" } else { &t.title };
                        println!("{mark} [{}] ({}){pin} {title} — {}", t.id, t.space, t.url);
                    }
                }
            }
            Ok(0)
        }
        Cmd::Focus { tab } => {
            let data = call_target(dir, parsed, &IpcRequest::Focus { tab: *tab }, timeout)?;
            if json {
                print_json(&data);
            } else {
                println!("focused tab {tab}");
            }
            Ok(0)
        }
        Cmd::Close { tab } => {
            let data = call_target(dir, parsed, &IpcRequest::Close { tab: *tab }, timeout)?;
            if json {
                print_json(&data);
            } else if let Some(id) = data.get("closed").and_then(|v| v.as_u64()) {
                println!("closed tab {id}");
            }
            Ok(0)
        }
        Cmd::Spaces(sc) => match sc {
            SpaceCmd::List => {
                let data = call_target(dir, parsed, &IpcRequest::SpacesList, timeout)?;
                if json {
                    print_json(&data);
                } else if let Ok(spaces) = serde_json::from_value::<Vec<SpaceInfo>>(data) {
                    for sp in spaces {
                        let mark = if sp.active { "*" } else { " " };
                        let priv_tag = if sp.private { " [private]" } else { "" };
                        let color = sp.color.as_deref().map(|c| format!(" {c}")).unwrap_or_default();
                        println!("{mark} [{}] {}{priv_tag}{color} ({} tabs, {} pinned)", sp.id, sp.name, sp.tabs, sp.pinned);
                    }
                }
                Ok(0)
            }
            SpaceCmd::Switch(target) => {
                let data = call_target(dir, parsed, &IpcRequest::SpaceSwitch { target: target.clone() }, timeout)?;
                if json {
                    print_json(&data);
                } else {
                    println!("switched to space {}", data.get("name").and_then(|v| v.as_str()).unwrap_or(target));
                }
                Ok(0)
            }
            SpaceCmd::New(name) => {
                let data = call_target(dir, parsed, &IpcRequest::SpaceNew { name: name.clone() }, timeout)?;
                if json {
                    print_json(&data);
                } else {
                    println!("created space {name}");
                }
                Ok(0)
            }
            SpaceCmd::Delete(target) => {
                let data = call_target(dir, parsed, &IpcRequest::SpaceDelete { target: target.clone() }, timeout)?;
                if json {
                    print_json(&data);
                } else {
                    println!("deleted space {target}");
                }
                Ok(0)
            }
        },
        Cmd::Action { id, list } => {
            if *list || id.is_none() {
                let items: Vec<_> = Action::ALL.iter().map(|a| serde_json::json!({ "id": a.id(), "title": a.title() })).collect();
                if json {
                    print_json(&items);
                } else {
                    for a in Action::ALL {
                        println!("{:<20} {}", a.id(), a.title());
                    }
                }
                return Ok(0);
            }
            let id = id.as_ref().unwrap();
            let data = call_target(dir, parsed, &IpcRequest::Action { id: id.clone() }, timeout)?;
            if json {
                print_json(&data);
            } else {
                println!("ran {id}");
            }
            Ok(0)
        }
        // ---- Page automation over socket (live app OR --session daemon) ----
        Cmd::Goto { url } => {
            let req = IpcRequest::Goto { tab: parsed.global.tab, url: url.clone(), timeout_ms: (parsed.global.timeout_secs * 1000.0) as u64 };
            let data = call_target(dir, parsed, &req, timeout + Duration::from_secs(2))?;
            if json {
                print_json(&data);
            } else if let Ok(t) = serde_json::from_value::<TabInfo>(data) {
                println!("[{}] {} — {}", t.id, t.title, t.url);
            }
            Ok(0)
        }
        Cmd::Snapshot { url, interactive_only } => {
            if let Some(u) = url {
                let req = IpcRequest::Goto { tab: parsed.global.tab, url: u.clone(), timeout_ms: (parsed.global.timeout_secs * 1000.0) as u64 };
                call_target(dir, parsed, &req, timeout + Duration::from_secs(2))?;
            }
            let data = call_target(dir, parsed, &IpcRequest::Snapshot { tab: parsed.global.tab, interactive_only: *interactive_only }, timeout)?;
            if json {
                print_json(&data);
            } else if let Ok(snap) = serde_json::from_value::<SnapshotResult>(data) {
                print!("{}", format_snapshot_human(&snap));
            }
            Ok(0)
        }
        Cmd::Click { target } => {
            let data = call_target(dir, parsed, &IpcRequest::Click { tab: parsed.global.tab, target: target.clone() }, timeout)?;
            if json {
                print_json(&data);
            } else {
                println!("clicked {target}");
            }
            Ok(0)
        }
        Cmd::Type { target, text, clear, submit } => {
            let req = IpcRequest::Type { tab: parsed.global.tab, target: target.clone(), text: text.clone(), clear: *clear, submit: *submit };
            let data = call_target(dir, parsed, &req, timeout)?;
            if json {
                print_json(&data);
            } else {
                println!("typed into {target}");
            }
            Ok(0)
        }
        Cmd::Press { key } => {
            let data = call_target(dir, parsed, &IpcRequest::Press { tab: parsed.global.tab, key: key.clone() }, timeout)?;
            if json {
                print_json(&data);
            } else {
                println!("pressed {key}");
            }
            Ok(0)
        }
        Cmd::Scroll { dir: sdir, amount, selector } => {
            let req = IpcRequest::Scroll { tab: parsed.global.tab, dir: sdir.clone(), amount: *amount, selector: selector.clone() };
            let data = call_target(dir, parsed, &req, timeout)?;
            if json {
                print_json(&data);
            } else {
                let y = data.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
                println!("scrolled to y={y:.0}");
            }
            Ok(0)
        }
        Cmd::Eval { url, expr } => {
            if let Some(u) = url {
                let req = IpcRequest::Goto { tab: parsed.global.tab, url: u.clone(), timeout_ms: (parsed.global.timeout_secs * 1000.0) as u64 };
                call_target(dir, parsed, &req, timeout + Duration::from_secs(2))?;
            }
            let data = call_target(dir, parsed, &IpcRequest::Eval { tab: parsed.global.tab, expr: expr.clone() }, timeout)?;
            let val = data.get("value").cloned().unwrap_or(data);
            if json {
                print_json(&val);
            } else if let Some(s) = val.as_str() {
                println!("{s}");
            } else {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            }
            Ok(0)
        }
        Cmd::Text { url, selector } => {
            if let Some(u) = url {
                let req = IpcRequest::Goto { tab: parsed.global.tab, url: u.clone(), timeout_ms: (parsed.global.timeout_secs * 1000.0) as u64 };
                call_target(dir, parsed, &req, timeout + Duration::from_secs(2))?;
            }
            let data = call_target(dir, parsed, &IpcRequest::Text { tab: parsed.global.tab, selector: selector.clone() }, timeout)?;
            if json {
                print_json(&data);
            } else if let Some(t) = data.get("text").and_then(|v| v.as_str()) {
                println!("{t}");
            }
            Ok(0)
        }
        Cmd::Screenshot { url, out, full_page } => {
            if let Some(u) = url {
                let req = IpcRequest::Goto { tab: parsed.global.tab, url: u.clone(), timeout_ms: (parsed.global.timeout_secs * 1000.0) as u64 };
                call_target(dir, parsed, &req, timeout + Duration::from_secs(2))?;
            }
            let data = call_target(dir, parsed, &IpcRequest::Screenshot { tab: parsed.global.tab, full_page: *full_page }, timeout)?;
            let b64 = data.get("data_base64").and_then(|v| v.as_str()).ok_or("no screenshot data returned")?;
            let bytes = decode_base64(b64)?;
            let path = write_screenshot(out.as_deref(), &bytes)?;
            if json {
                print_json(&serde_json::json!({ "path": path.display().to_string(), "bytes": bytes.len() }));
            } else {
                println!("saved {} ({} bytes)", path.display(), bytes.len());
            }
            Ok(0)
        }
        Cmd::Wait(spec) => {
            let req = IpcRequest::Wait { tab: parsed.global.tab, spec: spec.clone(), timeout_ms: (parsed.global.timeout_secs * 1000.0) as u64 };
            let data = call_target(dir, parsed, &req, timeout + Duration::from_secs(2))?;
            if json {
                print_json(&data);
            } else {
                println!("ok");
            }
            Ok(0)
        }
        // ---- App & config management ----
        Cmd::Launch { urls, background, fresh } => run_launch(urls, *background, *fresh, json),
        Cmd::Config(cc) => run_config(dir, cc, json),
        Cmd::Theme(tc) => run_theme(dir, parsed, tc, timeout, json),
        Cmd::Extensions(ec) => run_extensions(dir, ec, json),
        Cmd::Mods(mc) => run_mods(dir, mc, json),
        Cmd::Session(sc) => run_session_cmd(dir, sc, json),
        Cmd::InstallCli { dir: target } => run_install_cli(target.as_deref(), json),
        Cmd::HeadlessDaemon { .. } => Err("headless daemon must run via Chromium entry".into()),
    }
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
    let resp = ipc::send_request(&sock, req, timeout)?;
    if resp.ok {
        Ok(resp.data.unwrap_or(serde_json::Value::Null))
    } else {
        Err(resp.error.unwrap_or_else(|| "unknown error".into()))
    }
}

fn ensure_session_daemon(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let sock = ipc::session_socket_path(dir, name);
    if sock.exists() && UnixStream::connect(&sock).is_ok() {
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
        if sock.exists() && UnixStream::connect(&sock).is_ok() {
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

// ---------------------------------------------------------------------------------------------
// App & config commands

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
    if json {
        print_json(&serde_json::json!({ "launched": true, "pid": child.id(), "background": background, "fresh": fresh }));
    } else {
        println!("launched Lointain (pid {})", child.id());
    }
    Ok(0)
}

fn run_config(dir: &Path, cc: &ConfigCmd, json: bool) -> Result<i32, String> {
    files::ensure_defaults(dir);
    let path = dir.join("config.toml");
    match cc {
        ConfigCmd::Path => {
            if json {
                print_json(&serde_json::json!({ "path": path.display().to_string(), "dir": dir.display().to_string() }));
            } else {
                println!("{}", path.display());
            }
            Ok(0)
        }
        ConfigCmd::Show => {
            let loaded = files::load(dir);
            if !loaded.config_ok {
                return Err(loaded.problems.join("; "));
            }
            if json {
                print_json(&loaded.config);
            } else {
                let raw = std::fs::read_to_string(&path).unwrap_or_default();
                print!("{raw}");
            }
            Ok(0)
        }
        ConfigCmd::Get(key) => {
            let loaded = files::load(dir);
            if !loaded.config_ok {
                return Err(loaded.problems.join("; "));
            }
            let val = get_config_field(&loaded.config, key)?;
            if json {
                print_json(&serde_json::json!({ "key": key, "value": val }));
            } else if let Some(s) = val.as_str() {
                println!("{s}");
            } else {
                println!("{val}");
            }
            Ok(0)
        }
        ConfigCmd::Set(key, value) => {
            let (table, field, tv) = parse_config_assignment(key, value)?;
            let updated = config_edit::save_config_key(&path, table, field, &tv)?;
            if json {
                print_json(&serde_json::json!({ "key": key, "value": value, "config": updated }));
            } else {
                println!("{key} = {value}");
            }
            Ok(0)
        }
    }
}

fn get_config_field(c: &Config, key: &str) -> Result<serde_json::Value, String> {
    let v = serde_json::to_value(c).map_err(|e| e.to_string())?;
    let mut cur = &v;
    for part in key.split('.') {
        cur = cur.get(part).ok_or_else(|| format!("unknown config key '{key}'"))?;
    }
    Ok(cur.clone())
}

fn parse_config_assignment(key: &str, value: &str) -> Result<(Option<&'static str>, &'static str, TomlValue), String> {
    let bool_val = |v: &str| match v.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(TomlValue::Bool(true)),
        "false" | "0" | "no" | "off" => Ok(TomlValue::Bool(false)),
        _ => Err(format!("expected boolean (true/false) for '{key}', got '{v}'")),
    };
    match key {
        "transparency" => Ok((None, "transparency", TomlValue::Str(value.to_string()))),
        "home" => Ok((None, "home", TomlValue::Str(value.to_string()))),
        "restore_session" => Ok((None, "restore_session", bool_val(value)?)),
        "search.name" => Ok((Some("search"), "name", TomlValue::Str(value.to_string()))),
        "search.url" => {
            config_edit::validate_search_url(value).map_err(|e| e.to_string())?;
            Ok((Some("search"), "url", TomlValue::Str(value.to_string())))
        }
        "sidebar.side" => Ok((Some("sidebar"), "side", TomlValue::Str(value.to_string()))),
        "sidebar.visible" => Ok((Some("sidebar"), "visible", bool_val(value)?)),
        "sidebar.extensions" => Ok((Some("sidebar"), "extensions", bool_val(value)?)),
        "sidebar.popup" => Ok((Some("sidebar"), "popup", TomlValue::Str(value.to_string()))),
        "pages.scheme" => Ok((Some("pages"), "scheme", TomlValue::Str(value.to_string()))),
        "private.look" => Ok((Some("private"), "look", TomlValue::Str(value.to_string()))),
        "downloads.folder" => Ok((Some("downloads"), "folder", TomlValue::Str(value.to_string()))),
        "downloads.sidebar" => Ok((Some("downloads"), "sidebar", bool_val(value)?)),
        "downloads.preview_pdfs" => Ok((Some("downloads"), "preview_pdfs", bool_val(value)?)),
        "mods.enabled" => Ok((Some("mods"), "enabled", bool_val(value)?)),
        _ => Err(format!("unsupported config key '{key}'")),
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
                "private_look": loaded.config.private.look,
            });
            if json {
                print_json(&out);
            } else {
                println!("transparency: {}", loaded.config.transparency);
                println!("pages.scheme: {}", loaded.config.pages.scheme);
                println!("private.look: {}", loaded.config.private.look);
            }
            Ok(0)
        }
        ThemeCmd::Transparency(level) => {
            config_edit::save_config_key(&path, None, "transparency", &TomlValue::Str(level.clone()))?;
            if json {
                print_json(&serde_json::json!({ "transparency": level }));
            } else {
                println!("transparency = {level}");
            }
            Ok(0)
        }
        ThemeCmd::Scheme(mode) => {
            let m = mode.to_ascii_lowercase();
            if !matches!(m.as_str(), "light" | "dark" | "system" | "theme") {
                return Err(format!("invalid scheme '{mode}' (expected light, dark, system, or theme)"));
            }
            config_edit::save_config_key(&path, Some("pages"), "scheme", &TomlValue::Str(m.clone()))?;
            if json {
                print_json(&serde_json::json!({ "pages_scheme": m }));
            } else {
                println!("pages.scheme = {m}");
            }
            Ok(0)
        }
        ThemeCmd::SpaceColor(color) => {
            let data = call_target(dir, parsed, &IpcRequest::SpaceColor { color: color.clone() }, timeout)?;
            if json {
                print_json(&data);
            } else {
                println!("space color updated: {}", data.get("color").and_then(|v| v.as_str()).unwrap_or("none"));
            }
            Ok(0)
        }
    }
}

fn run_extensions(dir: &Path, ec: &ExtCmd, json: bool) -> Result<i32, String> {
    files::ensure_defaults(dir);
    let cfg_path = dir.join("config.toml");
    let loaded = files::load(dir);
    match ec {
        ExtCmd::List => {
            let resolved: Vec<PathBuf> = loaded.config.extensions.iter().map(|p| files::resolve(dir, p)).collect();
            let parsed_exts = extensions::read(&resolved);
            let rows: Vec<_> = loaded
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
            if json {
                print_json(&rows);
            } else if rows.is_empty() {
                println!("(no extensions configured)");
            } else {
                for r in rows {
                    let ok = if r["valid"].as_bool() == Some(true) { "ok" } else { "missing manifest.json" };
                    println!("{}  [{ok}]", r["configured"].as_str().unwrap_or(""));
                }
            }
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
            if json {
                print_json(&serde_json::json!({ "added": folder, "path": abs.display().to_string() }));
            } else {
                println!("added extension {folder} (takes effect on next launch)");
            }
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
            if json {
                print_json(&serde_json::json!({ "removed": folder }));
            } else {
                println!("removed extension {folder} (takes effect on next launch)");
            }
            Ok(0)
        }
    }
}

fn run_mods(dir: &Path, mc: &ModCmd, json: bool) -> Result<i32, String> {
    files::ensure_defaults(dir);
    let mods_dir = dir.join("mods");
    let cfg_path = dir.join("config.toml");
    match mc {
        ModCmd::Path => {
            if json {
                print_json(&serde_json::json!({ "path": mods_dir.display().to_string() }));
            } else {
                println!("{}", mods_dir.display());
            }
            Ok(0)
        }
        ModCmd::List => {
            let loaded_cfg = files::load(dir);
            let loaded_mods = mods::Mods::load(&mods_dir);
            let cmds: Vec<_> = loaded_mods.commands().into_iter().map(|c| serde_json::json!({ "id": c.id, "title": c.title, "keywords": c.keywords })).collect();
            if json {
                print_json(&serde_json::json!({
                    "enabled": loaded_cfg.config.mods.enabled,
                    "dir": mods_dir.display().to_string(),
                    "commands": cmds,
                    "problems": loaded_mods.problems,
                }));
            } else {
                println!("mods enabled: {} ({})", loaded_cfg.config.mods.enabled, mods_dir.display());
                if cmds.is_empty() {
                    println!("(no mod commands)");
                } else {
                    for c in &cmds {
                        println!("  {:<24} {}", c["id"].as_str().unwrap_or(""), c["title"].as_str().unwrap_or(""));
                    }
                }
                for p in &loaded_mods.problems {
                    eprintln!("  warning: {p}");
                }
            }
            Ok(0)
        }
        ModCmd::Enable => {
            config_edit::save_config_key(&cfg_path, Some("mods"), "enabled", &TomlValue::Bool(true))?;
            if json {
                print_json(&serde_json::json!({ "mods_enabled": true }));
            } else {
                println!("mods enabled");
            }
            Ok(0)
        }
        ModCmd::Disable => {
            config_edit::save_config_key(&cfg_path, Some("mods"), "enabled", &TomlValue::Bool(false))?;
            if json {
                print_json(&serde_json::json!({ "mods_enabled": false }));
            } else {
                println!("mods disabled");
            }
            Ok(0)
        }
    }
}

fn run_session_cmd(dir: &Path, sc: &SessionCmd, json: bool) -> Result<i32, String> {
    let sessions_dir = dir.join("sessions");
    match sc {
        SessionCmd::List => {
            let mut active = Vec::new();
            if let Ok(rd) = std::fs::read_dir(&sessions_dir) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("sock")
                        && let Some(name) = p.file_stem().and_then(|s| s.to_str())
                    {
                        if UnixStream::connect(&p).is_ok() {
                            active.push(serde_json::json!({ "name": name, "socket": p.display().to_string() }));
                        } else {
                            let _ = std::fs::remove_file(&p);
                        }
                    }
                }
            }
            if json {
                print_json(&active);
            } else if active.is_empty() {
                println!("(no active headless sessions)");
            } else {
                for s in active {
                    println!("{}  ({})", s["name"].as_str().unwrap_or(""), s["socket"].as_str().unwrap_or(""));
                }
            }
            Ok(0)
        }
        SessionCmd::Stop(name) => {
            let sock = ipc::session_socket_path(dir, name);
            if !sock.exists() {
                return Err(format!("session '{name}' is not running"));
            }
            let _ = ipc::send_request(&sock, &IpcRequest::Shutdown, Duration::from_secs(5));
            let _ = std::fs::remove_file(&sock);
            if json {
                print_json(&serde_json::json!({ "stopped": name }));
            } else {
                println!("stopped session {name}");
            }
            Ok(0)
        }
        SessionCmd::StopAll => {
            let mut stopped = Vec::new();
            if let Ok(rd) = std::fs::read_dir(&sessions_dir) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("sock")
                        && let Some(name) = p.file_stem().and_then(|s| s.to_str())
                    {
                        let _ = ipc::send_request(&p, &IpcRequest::Shutdown, Duration::from_secs(3));
                        let _ = std::fs::remove_file(&p);
                        stopped.push(name.to_string());
                    }
                }
            }
            if json {
                print_json(&serde_json::json!({ "stopped": stopped }));
            } else if stopped.is_empty() {
                println!("no active sessions");
            } else {
                println!("stopped: {}", stopped.join(", "));
            }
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
    if json {
        print_json(&serde_json::json!({
            "link": link.display().to_string(),
            "target": exe.display().to_string(),
            "on_path": on_path,
        }));
    } else {
        println!("installed {} -> {}", link.display(), exe.display());
        if !on_path {
            println!("note: {} is not on your PATH; add `export PATH=\"{}:$PATH\"` to your shell profile.", dir.display(), dir.display());
        }
    }
    Ok(0)
}

// ---------------------------------------------------------------------------------------------
// Hidden Chromium automation (one-shot `--headless` and persistent `--headless-daemon`)

#[cfg(target_os = "macos")]
struct HeadlessTab {
    url: String,
    title: String,
    loading: bool,
}

#[cfg(target_os = "macos")]
struct HeadlessWorld {
    tabs: HashMap<u64, HeadlessTab>,
    active: Option<u64>,
    next_tab: u64,
    search_url: String,
    cdp_results: HashMap<u64, (bool, String)>,
}

#[cfg(target_os = "macos")]
impl HeadlessWorld {
    fn new(search_url: String) -> Self {
        Self { tabs: HashMap::new(), active: None, next_tab: 1, search_url, cdp_results: HashMap::new() }
    }

    fn drain(&mut self, engine: &mut dyn Engine) {
        for e in engine.take_events() {
            match e {
                Event::Url(t, u) => {
                    if let Some(tab) = self.tabs.get_mut(&t) {
                        tab.url = u;
                    }
                }
                Event::Title(t, title) => {
                    if let Some(tab) = self.tabs.get_mut(&t) {
                        tab.title = title;
                    }
                }
                Event::Loading { tab, loading, .. } => {
                    if let Some(t) = self.tabs.get_mut(&tab) {
                        t.loading = loading;
                    }
                }
                Event::CdpResult { id, ok, result, .. } => {
                    self.cdp_results.insert(id, (ok, result));
                }
                _ => {}
            }
        }
    }

    fn wait_ready(&mut self, engine: &mut dyn Engine, turn: &mut dyn FnMut(), timeout: Duration) -> Result<(), String> {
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

    fn wait_load(&mut self, engine: &mut dyn Engine, turn: &mut dyn FnMut(), tab: u64, timeout: Duration) -> Result<(), String> {
        let start = Instant::now();
        let deadline = start + timeout;
        let mut saw_loading = false;
        while Instant::now() < deadline {
            turn();
            self.drain(engine);
            if let Some(t) = self.tabs.get(&tab) {
                if t.loading {
                    saw_loading = true;
                } else if saw_loading || start.elapsed() > Duration::from_millis(300) {
                    // Brief settle so DOM & title finish updating.
                    let settle = Instant::now() + Duration::from_millis(120);
                    while Instant::now() < settle {
                        turn();
                        self.drain(engine);
                    }
                    return Ok(());
                }
            }
        }
        Err("page load timed out".into())
    }

    fn wait_cdp(&mut self, engine: &mut dyn Engine, turn: &mut dyn FnMut(), id: u64, timeout: Duration) -> Result<(bool, String), String> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if let Some(res) = self.cdp_results.remove(&id) {
                return Ok(res);
            }
            turn();
            self.drain(engine);
        }
        Err("CDP command timed out".into())
    }

    fn tab_info(&self, id: u64) -> Option<TabInfo> {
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
        })
    }

    fn open_or_goto(&mut self, engine: &mut dyn Engine, turn: &mut dyn FnMut(), tab: Option<u64>, raw_url: &str, timeout: Duration) -> Result<u64, String> {
        let url = ipc::resolve_url(raw_url, &self.search_url);
        let id = match tab.or(self.active) {
            Some(id) if self.tabs.contains_key(&id) => {
                if let Some(t) = self.tabs.get_mut(&id) {
                    t.url = url.clone();
                    t.loading = true;
                }
                engine.send(Command::Navigate { tab: id, url });
                id
            }
            _ => {
                let id = self.next_tab;
                self.next_tab += 1;
                self.tabs.insert(id, HeadlessTab { url: url.clone(), title: String::new(), loading: true });
                self.active = Some(id);
                engine.send(Command::CreateTab { tab: id, url });
                id
            }
        };
        self.wait_load(engine, turn, id, timeout)?;
        Ok(id)
    }

    fn handle_ipc(&mut self, engine: &mut dyn Engine, turn: &mut dyn FnMut(), req: IpcRequest) -> (IpcResponse, bool) {
        let default_to = Duration::from_secs(15);
        match req {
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
                (IpcResponse::ok(info), false)
            }
            IpcRequest::Open { url, .. } => {
                let resolved = ipc::resolve_url(&url, &self.search_url);
                let id = self.next_tab;
                self.next_tab += 1;
                self.tabs.insert(id, HeadlessTab { url: resolved.clone(), title: String::new(), loading: true });
                self.active = Some(id);
                engine.send(Command::CreateTab { tab: id, url: resolved });
                let _ = self.wait_load(engine, turn, id, default_to);
                (IpcResponse::ok(self.tab_info(id)), false)
            }
            IpcRequest::Tabs { .. } => {
                let mut ids: Vec<u64> = self.tabs.keys().copied().collect();
                ids.sort();
                let list: Vec<TabInfo> = ids.into_iter().filter_map(|id| self.tab_info(id)).collect();
                (IpcResponse::ok(list), false)
            }
            IpcRequest::Focus { tab } => {
                if !self.tabs.contains_key(&tab) {
                    return (IpcResponse::err(format!("tab {tab} not found")), false);
                }
                self.active = Some(tab);
                (IpcResponse::ok(self.tab_info(tab)), false)
            }
            IpcRequest::Close { tab } => {
                let Some(id) = tab.or(self.active) else {
                    return (IpcResponse::err("no active tab"), false);
                };
                if self.tabs.remove(&id).is_none() {
                    return (IpcResponse::err(format!("tab {id} not found")), false);
                }
                engine.send(Command::CloseTab(id));
                if self.active == Some(id) {
                    self.active = self.tabs.keys().copied().next();
                }
                (IpcResponse::ok(serde_json::json!({ "closed": id })), false)
            }
            IpcRequest::Goto { tab, url, timeout_ms } => match self.open_or_goto(engine, turn, tab, &url, Duration::from_millis(timeout_ms.max(1000))) {
                Ok(id) => (IpcResponse::ok(self.tab_info(id)), false),
                Err(e) => (IpcResponse::err(e), false),
            },
            IpcRequest::Snapshot { tab, interactive_only } => {
                let Some(id) = tab.or(self.active) else { return (IpcResponse::err("no active tab; run `goto <url>` first"), false) };
                let cid = ipc::send_eval_cdp(engine, id, &snapshot_js(interactive_only));
                match self.wait_cdp(engine, turn, cid, default_to).and_then(|(ok, r)| ipc::extract_eval_value(ok, &r)) {
                    Ok(v) => (IpcResponse::ok(v), false),
                    Err(e) => (IpcResponse::err(e), false),
                }
            }
            IpcRequest::Eval { tab, expr } => {
                let Some(id) = tab.or(self.active) else { return (IpcResponse::err("no active tab; run `goto <url>` first"), false) };
                let cid = ipc::send_eval_cdp(engine, id, &expr);
                match self.wait_cdp(engine, turn, cid, default_to).and_then(|(ok, r)| ipc::extract_eval_value(ok, &r)) {
                    Ok(v) => (IpcResponse::ok(serde_json::json!({ "value": v })), false),
                    Err(e) => (IpcResponse::err(e), false),
                }
            }
            IpcRequest::Text { tab, selector } => {
                let Some(id) = tab.or(self.active) else { return (IpcResponse::err("no active tab; run `goto <url>` first"), false) };
                let cid = ipc::send_eval_cdp(engine, id, &text_js(selector.as_deref()));
                match self.wait_cdp(engine, turn, cid, default_to).and_then(|(ok, r)| ipc::extract_eval_value(ok, &r)) {
                    Ok(v) if v.get("ok").and_then(|b| b.as_bool()) == Some(false) => {
                        (IpcResponse::err(v.get("error").and_then(|e| e.as_str()).unwrap_or("selector not found")), false)
                    }
                    Ok(v) => (IpcResponse::ok(serde_json::json!({ "text": v.get("text").and_then(|t| t.as_str()).unwrap_or("") })), false),
                    Err(e) => (IpcResponse::err(e), false),
                }
            }
            IpcRequest::Scroll { tab, dir, amount, selector } => {
                let Some(id) = tab.or(self.active) else { return (IpcResponse::err("no active tab; run `goto <url>` first"), false) };
                let cid = ipc::send_eval_cdp(engine, id, &scroll_js(&dir, amount, selector.as_deref()));
                match self.wait_cdp(engine, turn, cid, default_to).and_then(|(ok, r)| ipc::extract_eval_value(ok, &r)) {
                    Ok(v) if v.get("ok").and_then(|b| b.as_bool()) == Some(false) => {
                        (IpcResponse::err(v.get("error").and_then(|e| e.as_str()).unwrap_or("scroll failed")), false)
                    }
                    Ok(v) => (IpcResponse::ok(v), false),
                    Err(e) => (IpcResponse::err(e), false),
                }
            }
            IpcRequest::Screenshot { tab, full_page } => {
                let Some(id) = tab.or(self.active) else { return (IpcResponse::err("no active tab; run `goto <url>` first"), false) };
                let cid = ipc::next_cdp_id();
                let params = serde_json::json!({ "format": "png", "captureBeyondViewport": full_page }).to_string();
                engine.send(Command::Cdp { id: cid, tab: id, method: "Page.captureScreenshot".into(), params });
                match self.wait_cdp(engine, turn, cid, default_to) {
                    Ok((ok, r)) => (ipc::decode_screenshot_response(ok, &r), false),
                    Err(e) => (IpcResponse::err(e), false),
                }
            }
            IpcRequest::Click { tab, target } => {
                let Some(id) = tab.or(self.active) else { return (IpcResponse::err("no active tab; run `goto <url>` first"), false) };
                let cid = ipc::send_eval_cdp(engine, id, &resolve_target_js(&target));
                let meta = match self.wait_cdp(engine, turn, cid, default_to).and_then(|(ok, r)| ipc::extract_eval_value(ok, &r)) {
                    Ok(v) if v.get("ok").and_then(|b| b.as_bool()) == Some(true) => v,
                    Ok(v) => return (IpcResponse::err(v.get("error").and_then(|e| e.as_str()).unwrap_or("element not found")), false),
                    Err(e) => return (IpcResponse::err(e), false),
                };
                let x = meta.get("x").and_then(|n| n.as_f64()).unwrap_or(0.0);
                let y = meta.get("y").and_then(|n| n.as_f64()).unwrap_or(0.0);
                let fin = ipc::send_click_cdp(engine, id, x, y);
                match self.wait_cdp(engine, turn, fin, default_to) {
                    Ok((true, _)) => (
                        IpcResponse::ok(serde_json::json!({ "clicked": true, "x": x, "y": y, "tag": meta.get("tag"), "text": meta.get("text") })),
                        false,
                    ),
                    Ok((false, r)) => (IpcResponse::err(format!("click failed: {r}")), false),
                    Err(e) => (IpcResponse::err(e), false),
                }
            }
            IpcRequest::Type { tab, target, text, clear, submit } => {
                let Some(id) = tab.or(self.active) else { return (IpcResponse::err("no active tab; run `goto <url>` first"), false) };
                let cid = ipc::send_eval_cdp(engine, id, &focus_target_js(&target, clear));
                let meta = match self.wait_cdp(engine, turn, cid, default_to).and_then(|(ok, r)| ipc::extract_eval_value(ok, &r)) {
                    Ok(v) if v.get("ok").and_then(|b| b.as_bool()) == Some(true) => v,
                    Ok(v) => return (IpcResponse::err(v.get("error").and_then(|e| e.as_str()).unwrap_or("element not found")), false),
                    Err(e) => return (IpcResponse::err(e), false),
                };
                let fin = ipc::send_type_cdp(engine, id, &text, submit);
                match self.wait_cdp(engine, turn, fin, default_to) {
                    Ok((true, _)) => (IpcResponse::ok(serde_json::json!({ "typed": true, "tag": meta.get("tag") })), false),
                    Ok((false, r)) => (IpcResponse::err(format!("type failed: {r}")), false),
                    Err(e) => (IpcResponse::err(e), false),
                }
            }
            IpcRequest::Press { tab, key } => {
                let Some(id) = tab.or(self.active) else { return (IpcResponse::err("no active tab; run `goto <url>` first"), false) };
                let spec = match parse_key_combo(&key) {
                    Ok(s) => s,
                    Err(e) => return (IpcResponse::err(e), false),
                };
                let fin = ipc::send_press_cdp(engine, id, &spec);
                match self.wait_cdp(engine, turn, fin, default_to) {
                    Ok((true, _)) => (IpcResponse::ok(serde_json::json!({ "pressed": key })), false),
                    Ok((false, r)) => (IpcResponse::err(format!("press failed: {r}")), false),
                    Err(e) => (IpcResponse::err(e), false),
                }
            }
            IpcRequest::Wait { tab, spec, timeout_ms } => {
                if let WaitSpec::Ms { ms } = spec {
                    let until = Instant::now() + Duration::from_millis(ms);
                    while Instant::now() < until {
                        turn();
                        self.drain(engine);
                    }
                    return (IpcResponse::ok(serde_json::json!({ "waited_ms": ms })), false);
                }
                let Some(id) = tab.or(self.active) else { return (IpcResponse::err("no active tab; run `goto <url>` first"), false) };
                let expr = wait_condition_js(&spec);
                let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(500));
                while Instant::now() < deadline {
                    let cid = ipc::send_eval_cdp(engine, id, &expr);
                    if let Ok((ok, r)) = self.wait_cdp(engine, turn, cid, Duration::from_secs(3))
                        && ipc::extract_eval_value(ok, &r).ok().and_then(|v| v.as_bool()) == Some(true)
                    {
                        return (IpcResponse::ok(serde_json::json!({ "matched": true, "spec": spec })), false);
                    }
                    let pause = Instant::now() + Duration::from_millis(100);
                    while Instant::now() < pause && Instant::now() < deadline {
                        turn();
                        self.drain(engine);
                    }
                }
                (IpcResponse::err("timed out waiting for condition"), false)
            }
            IpcRequest::Shutdown => (IpcResponse::ok(serde_json::json!({ "stopped": true })), true),
            _ => (IpcResponse::err("command is only supported on the live Lointain app"), false),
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
            Cmd::Snapshot { url: Some(u), interactive_only } => {
                let id = world.open_or_goto(engine, turn, None, u, timeout)?;
                let (resp, _) = world.handle_ipc(engine, turn, IpcRequest::Snapshot { tab: Some(id), interactive_only: *interactive_only });
                if resp.ok { Ok(resp.data.unwrap_or_default()) } else { Err(resp.error.unwrap_or_default()) }
            }
            Cmd::Eval { url: Some(u), expr } => {
                let id = world.open_or_goto(engine, turn, None, u, timeout)?;
                let (resp, _) = world.handle_ipc(engine, turn, IpcRequest::Eval { tab: Some(id), expr: expr.clone() });
                if resp.ok { Ok(resp.data.unwrap_or_default()) } else { Err(resp.error.unwrap_or_default()) }
            }
            Cmd::Text { url: Some(u), selector } => {
                let id = world.open_or_goto(engine, turn, None, u, timeout)?;
                let (resp, _) = world.handle_ipc(engine, turn, IpcRequest::Text { tab: Some(id), selector: selector.clone() });
                if resp.ok { Ok(resp.data.unwrap_or_default()) } else { Err(resp.error.unwrap_or_default()) }
            }
            Cmd::Screenshot { url: Some(u), full_page, .. } => {
                let id = world.open_or_goto(engine, turn, None, u, timeout)?;
                let (resp, _) = world.handle_ipc(engine, turn, IpcRequest::Screenshot { tab: Some(id), full_page: *full_page });
                if resp.ok { Ok(resp.data.unwrap_or_default()) } else { Err(resp.error.unwrap_or_default()) }
            }
            _ => Err("unsupported one-shot headless command".into()),
        }
    });
    let _ = std::fs::remove_dir_all(&scratch);
    let (data, _intruded) = res?;
    let data = data?;

    match &parsed.cmd {
        Cmd::Goto { .. } => {
            if json {
                print_json(&data);
            } else if let Ok(t) = serde_json::from_value::<TabInfo>(data) {
                println!("[{}] {} — {}", t.id, t.title, t.url);
            }
        }
        Cmd::Snapshot { .. } => {
            if json {
                print_json(&data);
            } else if let Ok(snap) = serde_json::from_value::<SnapshotResult>(data) {
                print!("{}", format_snapshot_human(&snap));
            }
        }
        Cmd::Eval { .. } => {
            let val = data.get("value").cloned().unwrap_or(data);
            if json {
                print_json(&val);
            } else if let Some(s) = val.as_str() {
                println!("{s}");
            } else {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            }
        }
        Cmd::Text { .. } => {
            if json {
                print_json(&data);
            } else if let Some(t) = data.get("text").and_then(|v| v.as_str()) {
                println!("{t}");
            }
        }
        Cmd::Screenshot { out, .. } => {
            let b64 = data.get("data_base64").and_then(|v| v.as_str()).ok_or("no screenshot data returned")?;
            let bytes = decode_base64(b64)?;
            let path = write_screenshot(out.as_deref(), &bytes)?;
            if json {
                print_json(&serde_json::json!({ "path": path.display().to_string(), "bytes": bytes.len() }));
            } else {
                println!("saved {} ({} bytes)", path.display(), bytes.len());
            }
        }
        _ => {}
    }
    Ok(0)
}

#[cfg(target_os = "macos")]
fn run_headless_daemon(dir: &Path, name: &str) -> Result<(), String> {
    let loaded = files::load(dir);
    let sock = ipc::session_socket_path(dir, name);
    let profile = ipc::session_profile_dir(dir, name);
    if let Some(parent) = sock.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::create_dir_all(&profile);
    let profile = profile.canonicalize().unwrap_or(profile);
    let _ = std::fs::remove_file(&sock);

    let listener = UnixListener::bind(&sock).map_err(|e| format!("bind {}: {e}", sock.display()))?;
    let _ = std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o600));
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
                    last_activity = Instant::now();
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
                    let mut line = String::new();
                    let read_res = BufReader::new(&stream).read_line(&mut line);
                    let (resp, quit) = match read_res {
                        Ok(0) => continue,
                        Ok(_) => match serde_json::from_str::<IpcRequest>(line.trim()) {
                            Ok(req) => world.handle_ipc(engine, turn, req),
                            Err(e) => (IpcResponse::err(format!("invalid request JSON: {e}")), false),
                        },
                        Err(e) => (IpcResponse::err(format!("read error: {e}")), false),
                    };
                    if let Ok(mut out) = serde_json::to_string(&resp) {
                        out.push('\n');
                        let _ = stream.write_all(out.as_bytes());
                        let _ = stream.flush();
                    }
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
