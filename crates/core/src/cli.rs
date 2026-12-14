//! CLI argument parser, Unix-socket IPC protocol, and CDP page-automation helpers.
//! Pure Rust with no UI or Chromium dependency, so everything here is unit-tested directly.

use serde::{Deserialize, Serialize};

/// Global flags accepted before or after a subcommand.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlobalOpts {
    pub json: bool,
    pub headless: bool,
    pub session: Option<String>,
    pub tab: Option<u64>,
    pub timeout_secs: f64,
}

impl GlobalOpts {
    pub fn with_defaults() -> Self {
        Self { json: false, headless: false, session: None, tab: None, timeout_secs: 15.0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParsedCli {
    pub global: GlobalOpts,
    pub cmd: Cmd,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Help(Option<String>),
    Version,
    // ---- Live browser control ----
    Status,
    Open { url: String, space: Option<String>, private: bool, background: bool },
    Tabs { space: Option<String>, all: bool },
    Focus { tab: u64 },
    Close { tab: Option<u64> },
    Spaces(SpaceCmd),
    Action { id: Option<String>, list: bool },
    // ---- Page automation (live tab or --headless / --session) ----
    Goto { url: String },
    Snapshot { url: Option<String>, interactive_only: bool },
    Click { target: String },
    Type { target: String, text: String, clear: bool, submit: bool },
    Press { key: String },
    Scroll { dir: ScrollDir, amount: i32, selector: Option<String> },
    Eval { url: Option<String>, expr: String },
    Text { url: Option<String>, selector: Option<String> },
    Screenshot { url: Option<String>, out: Option<String>, full_page: bool },
    Wait(WaitSpec),
    // ---- App & config management ----
    Launch { urls: Vec<String>, background: bool, fresh: bool },
    Config(ConfigCmd),
    Keys(KeysCmd),
    Theme(ThemeCmd),
    Extensions(ExtCmd),
    Mods(ModCmd),
    Session(SessionCmd),
    InstallCli { dir: Option<String> },
    // ---- Internal background daemon for `--session <name>` ----
    HeadlessDaemon { name: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum SpaceCmd {
    List,
    Switch(String),
    New(String),
    Delete(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConfigCmd {
    Path,
    Show,
    List,
    Get(String),
    Set(String, String),
    Reset(Option<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum KeysCmd {
    Path,
    List,
    Get(String),
    Set { id: String, chords: Vec<String>, replace: bool },
    Unbind(String),
    Reset(Option<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ThemeCmd {
    Show,
    Transparency(String),
    Scheme(String),
    PrivateLook(String),
    SpaceColor(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExtCmd {
    List,
    Add(String),
    Remove(String),
    Pin(String),
    Unpin(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ModCmd {
    List,
    Path,
    Enable,
    Disable,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SessionCmd {
    List,
    Stop(String),
    StopAll,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScrollDir {
    Down,
    Up,
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum WaitSpec {
    Selector { selector: String },
    Text { text: String },
    Url { contains: String },
    Ms { ms: u64 },
}

/// True when `args` (excluding argv[0]) should be handled by the CLI instead of launching the GUI.
pub fn is_cli_invocation(args: &[String]) -> bool {
    let Some(first) = args.first() else { return false };
    // macOS Launch Services passes `-psn_0_...` when opening from Finder/Dock.
    if first.starts_with("-psn_") {
        return false;
    }
    // Chromium subprocesses pass `--type=...`.
    if args.iter().any(|a| a.starts_with("--type=")) {
        return false;
    }
    // Existing internal flags handled directly by main.rs.
    if matches!(
        first.as_str(),
        "--snap" | "--tree" | "--list-scenes" | "--scene" | "--script" | "--video" | "--check-trace" | "--record-trace" | "--bench"
    ) {
        return false;
    }
    true
}

/// Parses CLI arguments (excluding argv[0]).
pub fn parse_args(args: &[String]) -> Result<ParsedCli, String> {
    let mut global = GlobalOpts::with_defaults();
    let mut rest: Vec<String> = Vec::new();
    let mut i = 0;
    let mut after_double_dash = false;
    while i < args.len() {
        let a = &args[i];
        if after_double_dash {
            rest.push(a.clone());
            i += 1;
            continue;
        }
        if a == "--" {
            after_double_dash = true;
            i += 1;
            continue;
        }
        match a.as_str() {
            "--json" => {
                global.json = true;
                i += 1;
            }
            "--headless" => {
                global.headless = true;
                i += 1;
            }
            "--session" => {
                let Some(name) = args.get(i + 1) else { return Err("--session requires a name".into()) };
                validate_session_name(name)?;
                global.session = Some(name.clone());
                global.headless = true;
                i += 2;
            }
            "--tab" => {
                let Some(val) = args.get(i + 1) else { return Err("--tab requires a tab id".into()) };
                let id: u64 = val.parse().map_err(|_| format!("invalid --tab id: {val}"))?;
                global.tab = Some(id);
                i += 2;
            }
            "--timeout" => {
                let Some(val) = args.get(i + 1) else { return Err("--timeout requires seconds".into()) };
                let secs: f64 = val.parse().map_err(|_| format!("invalid --timeout value: {val}"))?;
                if !secs.is_finite() || secs <= 0.0 {
                    return Err("--timeout must be a positive number".into());
                }
                global.timeout_secs = secs;
                i += 2;
            }
            _ => {
                rest.push(a.clone());
                i += 1;
            }
        }
    }

    let Some(first) = rest.first().map(String::as_str) else {
        return Ok(ParsedCli { global, cmd: Cmd::Help(None) });
    };
    let tail = &rest[1..];

    let cmd = match first {
        "-h" | "--help" | "help" => Cmd::Help(tail.first().cloned()),
        "-V" | "--version" | "version" => Cmd::Version,
        "--headless-daemon" => {
            let Some(name) = tail.first() else { return Err("--headless-daemon requires a session name".into()) };
            validate_session_name(name)?;
            Cmd::HeadlessDaemon { name: name.clone() }
        }
        "status" => Cmd::Status,
        "open" => parse_open(tail)?,
        "tabs" => parse_tabs(tail)?,
        "focus" => {
            let Some(v) = tail.first() else { return Err("usage: lointain focus <tab-id>".into()) };
            let tab: u64 = v.parse().map_err(|_| format!("invalid tab id: {v}"))?;
            Cmd::Focus { tab }
        }
        "close" => {
            let tab = match tail.first() {
                Some(v) => Some(v.parse::<u64>().map_err(|_| format!("invalid tab id: {v}"))?),
                None => global.tab,
            };
            Cmd::Close { tab }
        }
        "spaces" | "space" => Cmd::Spaces(parse_spaces(tail)?),
        "action" | "actions" => parse_action(tail)?,
        "goto" | "navigate" => {
            let Some(url) = tail.first() else { return Err("usage: lointain goto <url>".into()) };
            Cmd::Goto { url: url.clone() }
        }
        "snapshot" | "snap" => parse_snapshot(tail)?,
        "click" => {
            let Some(target) = tail.first() else { return Err("usage: lointain click <@ref|selector>".into()) };
            Cmd::Click { target: target.clone() }
        }
        "type" | "fill" => parse_type(tail)?,
        "press" | "key" => {
            let Some(key) = tail.first() else { return Err("usage: lointain press <key>".into()) };
            Cmd::Press { key: key.clone() }
        }
        "scroll" => parse_scroll(tail)?,
        "eval" | "js" => parse_eval(tail)?,
        "text" => parse_text(tail)?,
        "screenshot" | "shot" => parse_screenshot(tail)?,
        "wait" => Cmd::Wait(parse_wait(tail)?),
        "launch" => parse_launch(tail)?,
        "config" => Cmd::Config(parse_config(tail)?),
        "keys" | "shortcuts" | "keybindings" => Cmd::Keys(parse_keys(tail)?),
        "theme" | "appearance" => Cmd::Theme(parse_theme(tail)?),
        "extensions" | "ext" => Cmd::Extensions(parse_extensions(tail)?),
        "mods" | "mod" => Cmd::Mods(parse_mods(tail)?),
        "session" | "sessions" => Cmd::Session(parse_session(tail)?),
        "install-cli" => Cmd::InstallCli { dir: tail.first().cloned() },
        other => return Err(format!("unknown command '{other}'. Run 'lointain --help' for usage.")),
    };

    Ok(ParsedCli { global, cmd })
}

pub fn validate_session_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 64 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(format!("invalid session name '{name}': use 1-64 ASCII letters, digits, '-' or '_'"));
    }
    Ok(())
}

fn parse_open(args: &[String]) -> Result<Cmd, String> {
    let mut url = None;
    let mut space = None;
    let mut private = false;
    let mut background = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--space" | "-s" => {
                space = Some(args.get(i + 1).ok_or("--space requires a name")?.clone());
                i += 2;
            }
            "--private" | "-p" => {
                private = true;
                i += 1;
            }
            "--background" | "-b" => {
                background = true;
                i += 1;
            }
            a if a.starts_with('-') => return Err(format!("unknown flag for open: {a}")),
            a => {
                if url.is_some() {
                    return Err("usage: lointain open <url> [--space NAME] [--private] [--background]".into());
                }
                url = Some(a.to_string());
                i += 1;
            }
        }
    }
    let Some(url) = url else { return Err("usage: lointain open <url> [--space NAME] [--private] [--background]".into()) };
    Ok(Cmd::Open { url, space, private, background })
}

fn parse_tabs(args: &[String]) -> Result<Cmd, String> {
    let mut space = None;
    let mut all = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--space" | "-s" => {
                space = Some(args.get(i + 1).ok_or("--space requires a name")?.clone());
                i += 2;
            }
            "--all" | "-a" => {
                all = true;
                i += 1;
            }
            "list" => i += 1,
            "focus" => {
                let Some(v) = args.get(i + 1) else { return Err("usage: lointain tabs focus <tab-id>".into()) };
                let tab: u64 = v.parse().map_err(|_| format!("invalid tab id: {v}"))?;
                return Ok(Cmd::Focus { tab });
            }
            "close" => {
                let tab = match args.get(i + 1) {
                    Some(v) => Some(v.parse::<u64>().map_err(|_| format!("invalid tab id: {v}"))?),
                    None => None,
                };
                return Ok(Cmd::Close { tab });
            }
            a => return Err(format!("unknown argument for tabs: {a}")),
        }
    }
    Ok(Cmd::Tabs { space, all })
}

fn parse_spaces(args: &[String]) -> Result<SpaceCmd, String> {
    match args.first().map(String::as_str) {
        None | Some("list") => Ok(SpaceCmd::List),
        Some("switch") | Some("use") => {
            let name = args.get(1).ok_or("usage: lointain spaces switch <name|id>")?;
            Ok(SpaceCmd::Switch(name.clone()))
        }
        Some("new") | Some("create") => {
            let name = args.get(1).ok_or("usage: lointain spaces new <name>")?;
            Ok(SpaceCmd::New(name.clone()))
        }
        Some("delete") | Some("rm") => {
            let name = args.get(1).ok_or("usage: lointain spaces delete <name|id>")?;
            Ok(SpaceCmd::Delete(name.clone()))
        }
        Some(other) => Err(format!("unknown spaces subcommand '{other}' (expected list, switch, new, delete)")),
    }
}

fn parse_action(args: &[String]) -> Result<Cmd, String> {
    if args.is_empty() || args.iter().any(|a| a == "--list" || a == "-l" || a == "list") {
        return Ok(Cmd::Action { id: None, list: true });
    }
    Ok(Cmd::Action { id: Some(args[0].clone()), list: false })
}

fn parse_snapshot(args: &[String]) -> Result<Cmd, String> {
    let mut url = None;
    let mut interactive_only = false;
    for a in args {
        match a.as_str() {
            "-i" | "--interactive" => interactive_only = true,
            s if s.starts_with('-') => return Err(format!("unknown flag for snapshot: {s}")),
            s => {
                if url.is_some() {
                    return Err("usage: lointain snapshot [url] [-i|--interactive]".into());
                }
                url = Some(s.to_string());
            }
        }
    }
    Ok(Cmd::Snapshot { url, interactive_only })
}

fn parse_type(args: &[String]) -> Result<Cmd, String> {
    let mut clear = false;
    let mut submit = false;
    let mut pos = Vec::new();
    for a in args {
        match a.as_str() {
            "--clear" => clear = true,
            "--submit" => submit = true,
            s if s.starts_with('-') => return Err(format!("unknown flag for type: {s}")),
            s => pos.push(s.to_string()),
        }
    }
    if pos.len() < 2 {
        return Err("usage: lointain type <@ref|selector> <text> [--clear] [--submit]".into());
    }
    let target = pos[0].clone();
    let text = pos[1..].join(" ");
    Ok(Cmd::Type { target, text, clear, submit })
}

fn parse_scroll(args: &[String]) -> Result<Cmd, String> {
    let mut dir = ScrollDir::Down;
    let mut amount = 500;
    let mut selector = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "down" => {
                dir = ScrollDir::Down;
                i += 1;
            }
            "up" => {
                dir = ScrollDir::Up;
                i += 1;
            }
            "top" => {
                dir = ScrollDir::Top;
                i += 1;
            }
            "bottom" => {
                dir = ScrollDir::Bottom;
                i += 1;
            }
            "left" => {
                dir = ScrollDir::Left;
                i += 1;
            }
            "right" => {
                dir = ScrollDir::Right;
                i += 1;
            }
            "--selector" | "-s" => {
                selector = Some(args.get(i + 1).ok_or("--selector requires a CSS selector")?.clone());
                i += 2;
            }
            v => {
                if let Ok(n) = v.parse::<i32>() {
                    amount = n.abs();
                    if n < 0 {
                        dir = ScrollDir::Up;
                    }
                    i += 1;
                } else {
                    return Err(format!("unknown scroll argument '{v}' (expected down|up|top|bottom|left|right or pixels)"));
                }
            }
        }
    }
    Ok(Cmd::Scroll { dir, amount, selector })
}

fn parse_eval(args: &[String]) -> Result<Cmd, String> {
    let mut url = None;
    let mut expr = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--url" => {
                url = Some(args.get(i + 1).ok_or("--url requires a URL")?.clone());
                i += 2;
            }
            a => {
                if expr.is_some() {
                    return Err("usage: lointain eval [--url URL] <js-expression>".into());
                }
                expr = Some(a.to_string());
                i += 1;
            }
        }
    }
    let Some(expr) = expr else { return Err("usage: lointain eval [--url URL] <js-expression>".into()) };
    Ok(Cmd::Eval { url, expr })
}

fn parse_text(args: &[String]) -> Result<Cmd, String> {
    let mut url = None;
    let mut selector = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--selector" | "-s" => {
                selector = Some(args.get(i + 1).ok_or("--selector requires a CSS selector")?.clone());
                i += 2;
            }
            "--url" => {
                url = Some(args.get(i + 1).ok_or("--url requires a URL")?.clone());
                i += 2;
            }
            a if a.starts_with('-') => return Err(format!("unknown flag for text: {a}")),
            a => {
                if url.is_none() && (a.contains("://") || a.starts_with("about:") || a.starts_with("file:")) {
                    url = Some(a.to_string());
                } else if selector.is_none() {
                    selector = Some(a.to_string());
                } else {
                    return Err("usage: lointain text [url] [--selector CSS]".into());
                }
                i += 1;
            }
        }
    }
    Ok(Cmd::Text { url, selector })
}

fn parse_screenshot(args: &[String]) -> Result<Cmd, String> {
    let mut url = None;
    let mut out = None;
    let mut full_page = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--out" | "--output" => {
                out = Some(args.get(i + 1).ok_or("-o requires an output path")?.clone());
                i += 2;
            }
            "--full-page" | "--full" => {
                full_page = true;
                i += 1;
            }
            a if a.starts_with('-') => return Err(format!("unknown flag for screenshot: {a}")),
            a => {
                if url.is_none() && (a.contains("://") || a.starts_with("about:") || a.starts_with("file:")) {
                    url = Some(a.to_string());
                } else if out.is_none() {
                    out = Some(a.to_string());
                } else {
                    return Err("usage: lointain screenshot [url] [-o path.png] [--full-page]".into());
                }
                i += 1;
            }
        }
    }
    Ok(Cmd::Screenshot { url, out, full_page })
}

fn parse_wait(args: &[String]) -> Result<WaitSpec, String> {
    if args.is_empty() {
        return Err("usage: lointain wait <--selector CSS | --text STR | --url SUBSTR | --ms N>".into());
    }
    match args[0].as_str() {
        "--selector" | "-s" => Ok(WaitSpec::Selector { selector: args.get(1).ok_or("--selector requires a CSS selector")?.clone() }),
        "--text" | "-t" => Ok(WaitSpec::Text { text: args.get(1).ok_or("--text requires text")?.clone() }),
        "--url" | "-u" => Ok(WaitSpec::Url { contains: args.get(1).ok_or("--url requires a substring")?.clone() }),
        "--ms" => {
            let v = args.get(1).ok_or("--ms requires milliseconds")?;
            let ms: u64 = v.parse().map_err(|_| format!("invalid --ms value: {v}"))?;
            Ok(WaitSpec::Ms { ms })
        }
        other => {
            if let Ok(ms) = other.parse::<u64>() {
                Ok(WaitSpec::Ms { ms })
            } else {
                Ok(WaitSpec::Selector { selector: other.to_string() })
            }
        }
    }
}

fn parse_launch(args: &[String]) -> Result<Cmd, String> {
    let mut urls = Vec::new();
    let mut background = false;
    let mut fresh = false;
    for a in args {
        match a.as_str() {
            "--background" | "-b" => background = true,
            "--fresh" => fresh = true,
            s if s.starts_with('-') => return Err(format!("unknown flag for launch: {s}")),
            s => urls.push(s.to_string()),
        }
    }
    Ok(Cmd::Launch { urls, background, fresh })
}

fn parse_config(args: &[String]) -> Result<ConfigCmd, String> {
    match args.first().map(String::as_str) {
        None | Some("show") => Ok(ConfigCmd::Show),
        Some("path") => Ok(ConfigCmd::Path),
        Some("list") | Some("keys") => Ok(ConfigCmd::List),
        Some("get") => Ok(ConfigCmd::Get(args.get(1).ok_or("usage: lointain config get <key>")?.clone())),
        Some("set") => {
            let k = args.get(1).ok_or("usage: lointain config set <key> <value>")?;
            let v = args.get(2).ok_or("usage: lointain config set <key> <value>")?;
            Ok(ConfigCmd::Set(k.clone(), v.clone()))
        }
        Some("reset") => Ok(ConfigCmd::Reset(args.get(1).cloned())),
        Some(other) => Err(format!("unknown config subcommand '{other}' (expected path, show, list, get, set, reset)")),
    }
}

fn parse_keys(args: &[String]) -> Result<KeysCmd, String> {
    match args.first().map(String::as_str) {
        None | Some("list") => Ok(KeysCmd::List),
        Some("path") => Ok(KeysCmd::Path),
        Some("get") => Ok(KeysCmd::Get(args.get(1).ok_or("usage: lointain keys get <command>")?.clone())),
        Some("set") => {
            let mut replace = false;
            let mut pos = Vec::new();
            for a in &args[1..] {
                match a.as_str() {
                    "--replace" | "-f" | "--force" => replace = true,
                    s if s.starts_with('-') => return Err(format!("unknown flag for keys set: {s}")),
                    s => pos.push(s.to_string()),
                }
            }
            if pos.len() < 2 {
                return Err("usage: lointain keys set <command> <chord...> [--replace]".into());
            }
            let id = pos.remove(0);
            Ok(KeysCmd::Set { id, chords: pos, replace })
        }
        Some("unbind") | Some("clear") => Ok(KeysCmd::Unbind(args.get(1).ok_or("usage: lointain keys unbind <command>")?.clone())),
        Some("reset") => Ok(KeysCmd::Reset(args.get(1).cloned())),
        Some(other) => Err(format!("unknown keys subcommand '{other}' (expected path, list, get, set, unbind, reset)")),
    }
}

fn parse_theme(args: &[String]) -> Result<ThemeCmd, String> {
    match args.first().map(String::as_str) {
        None | Some("show") => Ok(ThemeCmd::Show),
        Some("transparency") | Some("glass") => Ok(ThemeCmd::Transparency(args.get(1).ok_or("usage: lointain theme transparency <none|low|medium|high>")?.clone())),
        Some("scheme") | Some("pages") => Ok(ThemeCmd::Scheme(args.get(1).ok_or("usage: lointain theme scheme <light|dark|system|theme>")?.clone())),
        Some("private-look") | Some("private") => Ok(ThemeCmd::PrivateLook(args.get(1).ok_or("usage: lointain theme private-look <night|theme>")?.clone())),
        Some("space-color") | Some("color") | Some("colour") => Ok(ThemeCmd::SpaceColor(
            args.get(1)
                .ok_or("usage: lointain theme color <grey|blue|pink|green|sand|lilac|stone|#rrggbb|none>")?
                .clone(),
        )),
        Some(other) => Err(format!("unknown theme subcommand '{other}' (expected show, transparency, scheme, private-look, color)")),
    }
}

fn parse_extensions(args: &[String]) -> Result<ExtCmd, String> {
    match args.first().map(String::as_str) {
        None | Some("list") => Ok(ExtCmd::List),
        Some("add") => Ok(ExtCmd::Add(args.get(1).ok_or("usage: lointain extensions add <folder>")?.clone())),
        Some("remove") | Some("rm") => Ok(ExtCmd::Remove(args.get(1).ok_or("usage: lointain extensions remove <folder>")?.clone())),
        Some("pin") => Ok(ExtCmd::Pin(args.get(1).ok_or("usage: lointain extensions pin <id>")?.clone())),
        Some("unpin") => Ok(ExtCmd::Unpin(args.get(1).ok_or("usage: lointain extensions unpin <id>")?.clone())),
        Some(other) => Err(format!("unknown extensions subcommand '{other}' (expected list, add, remove, pin, unpin)")),
    }
}

fn parse_mods(args: &[String]) -> Result<ModCmd, String> {
    match args.first().map(String::as_str) {
        None | Some("list") => Ok(ModCmd::List),
        Some("path") => Ok(ModCmd::Path),
        Some("enable") => Ok(ModCmd::Enable),
        Some("disable") => Ok(ModCmd::Disable),
        Some(other) => Err(format!("unknown mods subcommand '{other}' (expected list, path, enable, disable)")),
    }
}

fn parse_session(args: &[String]) -> Result<SessionCmd, String> {
    match args.first().map(String::as_str) {
        None | Some("list") => Ok(SessionCmd::List),
        Some("stop") | Some("close") => Ok(SessionCmd::Stop(args.get(1).ok_or("usage: lointain session stop <name>")?.clone())),
        Some("stop-all") | Some("clear") => Ok(SessionCmd::StopAll),
        Some(other) => Err(format!("unknown session subcommand '{other}' (expected list, stop, stop-all)")),
    }
}

pub const HELP_OVERVIEW: &str = "\
lointain — control Lointain, automate pages headlessly, and manage config.

USAGE:
  lointain [GLOBAL FLAGS] <COMMAND> [ARGS]

GLOBAL FLAGS:
  --json               Output machine-readable JSON
  --headless           Run page commands in hidden Chromium (no focus stolen)
  --session <NAME>     Use a persistent headless Chromium session
  --tab <ID>           Target a specific tab id
  --timeout <SECS>     Timeout in seconds (default: 15)

LIVE BROWSER CONTROL:
  status               Show running status, active space, and active tab
  open <url>           Open a URL in a new tab [--space NAME] [--private] [--background]
  tabs                 List open tabs [--space NAME] [--all]
  focus <tab-id>       Switch to a tab
  close [tab-id]       Close a tab (default: active tab)
  spaces [cmd]         list | switch <name|id> | new <name> | delete <name|id>
  action [id|--list]   Run a built-in command-bar action or mod command

PAGE AUTOMATION (live tab by default, or --headless / --session <name>):
  goto <url>           Navigate and wait for load
  snapshot [url]       Accessibility/interactive tree with @e1 refs [-i]
  click <@ref|css>     Click an element by @ref or CSS selector
  type <target> <text> Focus and type into an element [--clear] [--submit]
  press <key>          Send a key press (Enter, Tab, Escape, cmd+a, ...)
  scroll <dir|px>      Scroll down|up|top|bottom|left|right [--selector CSS]
  eval [--url U] <js>  Evaluate JavaScript and print the result
  text [url]           Extract page text [--selector CSS]
  screenshot [url]     Capture PNG screenshot [-o path.png] [--full-page]
  wait <cond>          Wait for --selector CSS | --text STR | --url SUBSTR | --ms N

APP & CONFIG:
  launch [url...]      Launch Lointain.app [--background] [--fresh]
  config [cmd]         path | show | list | get <key> | set <key> <value> | reset [key]
  keys [cmd]           path | list | get <id> | set <id> <chord...> [--replace] | unbind <id> | reset [id]
  theme [cmd]          show | transparency <level> | scheme <mode> | private-look <night|theme> | color <name|hex|none>
  extensions [cmd]     list | add <folder> | remove <folder>
  mods [cmd]           list | path | enable | disable
  session [cmd]        list | stop <name> | stop-all
  install-cli [dir]    Symlink `lointain` onto $PATH (default: ~/.local/bin)
";

// ---------------------------------------------------------------------------------------------
// IPC Wire Protocol (newline-delimited JSON over Unix domain socket)

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum IpcRequest {
    Status,
    Open { url: String, space: Option<String>, private: bool, background: bool },
    Tabs { space: Option<String>, all: bool },
    Focus { tab: u64 },
    Close { tab: Option<u64> },
    SpacesList,
    SpaceSwitch { target: String },
    SpaceNew { name: String },
    SpaceDelete { target: String },
    Action { id: String },
    SpaceColor { color: String },
    // Page automation
    Goto { tab: Option<u64>, url: String, timeout_ms: u64 },
    Snapshot { tab: Option<u64>, interactive_only: bool },
    Click { tab: Option<u64>, target: String },
    Type { tab: Option<u64>, target: String, text: String, clear: bool, submit: bool },
    Press { tab: Option<u64>, key: String },
    Scroll { tab: Option<u64>, dir: ScrollDir, amount: i32, selector: Option<String> },
    Eval { tab: Option<u64>, expr: String },
    Text { tab: Option<u64>, selector: Option<String> },
    Screenshot { tab: Option<u64>, full_page: bool },
    Wait { tab: Option<u64>, spec: WaitSpec, timeout_ms: u64 },
    // Headless daemon lifecycle
    Shutdown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IpcResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl IpcResponse {
    pub fn ok(data: impl Serialize) -> Self {
        Self { ok: true, data: serde_json::to_value(data).ok(), error: None }
    }
    pub fn err(msg: impl Into<String>) -> Self {
        Self { ok: false, data: None, error: Some(msg.into()) }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabInfo {
    pub id: u64,
    pub space_id: u64,
    pub space: String,
    pub title: String,
    pub url: String,
    pub active: bool,
    pub pinned: bool,
    pub loading: bool,
    pub private: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpaceInfo {
    pub id: u64,
    pub name: String,
    pub active: bool,
    pub private: bool,
    pub tabs: usize,
    pub pinned: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StatusInfo {
    pub running: bool,
    pub pid: u32,
    pub config_dir: String,
    pub socket: String,
    pub active_space: Option<String>,
    pub active_tab: Option<TabInfo>,
    pub spaces: usize,
    pub tabs: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SnapshotNode {
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub ref_id: Option<String>,
    pub role: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    pub tag: String,
    pub interactive: bool,
    pub depth: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SnapshotResult {
    pub url: String,
    pub title: String,
    pub nodes: Vec<SnapshotNode>,
}

pub fn format_snapshot_human(snap: &SnapshotResult) -> String {
    let mut out = String::new();
    if !snap.title.is_empty() || !snap.url.is_empty() {
        out.push_str(&format!("{} ({})\n", if snap.title.is_empty() { "(untitled)" } else { &snap.title }, snap.url));
    }
    if snap.nodes.is_empty() {
        out.push_str("(no visible semantic or interactive elements)\n");
        return out;
    }
    for n in &snap.nodes {
        let indent = "  ".repeat(n.depth.min(6));
        let mut line = format!("{indent}{}", n.role);
        if !n.name.is_empty() {
            line.push_str(&format!(" {:?}", n.name));
        }
        if let Some(v) = &n.value
            && !v.is_empty()
        {
            line.push_str(&format!(" value={v:?}"));
        }
        if let Some(h) = &n.href
            && !h.is_empty()
        {
            line.push_str(&format!(" -> {h}"));
        }
        if let Some(r) = &n.ref_id {
            line.push_str(&format!(" [@{r}]"));
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Page automation JavaScript & CDP builders

/// Builds the JS expression that captures an accessibility/interactive tree and stores `@e1`..`@eN`
/// element references on `window.__lointainRefs`.
pub fn snapshot_js(interactive_only: bool) -> String {
    format!(
        r#"(() => {{
  const interactiveOnly = {interactive_only};
  const refs = {{}};
  let nextId = 1;
  const nodes = [];
  const INTERACTIVE_TAGS = new Set(['A','BUTTON','INPUT','TEXTAREA','SELECT','SUMMARY','OPTION']);
  const INTERACTIVE_ROLES = new Set(['button','link','textbox','searchbox','checkbox','radio','switch','tab','menuitem','combobox','listbox','slider','spinbutton']);
  const SEMANTIC_TAGS = new Set(['H1','H2','H3','H4','H5','H6','NAV','MAIN','HEADER','FOOTER','ASIDE','SECTION','ARTICLE','FORM','DIALOG','IMG','LABEL']);

  function isVisible(el) {{
    if (!el || el.nodeType !== 1) return false;
    const style = window.getComputedStyle(el);
    if (!style || style.display === 'none' || style.visibility === 'hidden' || parseFloat(style.opacity) === 0) return false;
    const rect = el.getBoundingClientRect();
    return rect.width > 0 || rect.height > 0;
  }}

  function roleOf(el) {{
    const explicit = el.getAttribute('role');
    if (explicit) return explicit.toLowerCase();
    const tag = el.tagName;
    if (tag === 'A' && el.hasAttribute('href')) return 'link';
    if (tag === 'BUTTON') return 'button';
    if (tag === 'TEXTAREA') return 'textbox';
    if (tag === 'SELECT') return 'combobox';
    if (tag === 'INPUT') {{
      const t = (el.getAttribute('type') || 'text').toLowerCase();
      if (t === 'checkbox') return 'checkbox';
      if (t === 'radio') return 'radio';
      if (t === 'submit' || t === 'button' || t === 'reset') return 'button';
      if (t === 'search') return 'searchbox';
      return 'textbox';
    }}
    if (/^H[1-6]$/.test(tag)) return 'heading';
    if (tag === 'IMG') return 'img';
    if (tag === 'NAV') return 'navigation';
    if (tag === 'MAIN') return 'main';
    if (tag === 'FORM') return 'form';
    if (tag === 'DIALOG') return 'dialog';
    return tag.toLowerCase();
  }}

  function nameOf(el) {{
    const aria = el.getAttribute('aria-label');
    if (aria && aria.trim()) return aria.trim();
    if (el.id) {{
      const lbl = document.querySelector('label[for="' + CSS.escape(el.id) + '"]');
      if (lbl && lbl.innerText.trim()) return lbl.innerText.trim();
    }}
    const ph = el.getAttribute('placeholder');
    const alt = el.getAttribute('alt');
    const title = el.getAttribute('title');
    if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT') {{
      return (ph || title || el.getAttribute('name') || '').trim();
    }}
    if (el.tagName === 'IMG') return (alt || title || '').trim();
    const txt = (el.innerText || el.textContent || '').replace(/\s+/g, ' ').trim();
    return (txt || title || '').slice(0, 120);
  }}

  function isInteractive(el, role) {{
    if (INTERACTIVE_TAGS.has(el.tagName)) {{
      if (el.tagName === 'A' && !el.hasAttribute('href') && !el.onclick) return false;
      if (el.tagName === 'INPUT' && (el.getAttribute('type') || '').toLowerCase() === 'hidden') return false;
      return true;
    }}
    if (INTERACTIVE_ROLES.has(role)) return true;
    if (el.hasAttribute('contenteditable') && el.getAttribute('contenteditable') !== 'false') return true;
    const ti = el.getAttribute('tabindex');
    if (ti !== null && parseInt(ti, 10) >= 0) return true;
    return false;
  }}

  function walk(el, depth) {{
    if (!el || el.nodeType !== 1 || nodes.length >= 400) return;
    const tag = el.tagName;
    if (tag === 'SCRIPT' || tag === 'STYLE' || tag === 'NOSCRIPT' || tag === 'TEMPLATE') return;
    if (!isVisible(el)) return;
    const role = roleOf(el);
    const inter = isInteractive(el, role);
    const sem = SEMANTIC_TAGS.has(tag) && ['H1','H2','H3','H4','H5','H6','IMG','DIALOG'].includes(tag);
    let nextDepth = depth;
    if (inter || (!interactiveOnly && sem)) {{
      const name = nameOf(el);
      if (inter || name) {{
        const refId = inter ? ('e' + (nextId++)) : null;
        if (refId) {{
          refs[refId] = el;
          el.setAttribute('data-lointain-ref', refId);
        }}
        let val = null;
        if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT') {{
          const t = (el.getAttribute('type') || '').toLowerCase();
          val = t === 'checkbox' || t === 'radio' ? String(!!el.checked) : String(el.value ?? '');
        }}
        const href = el.tagName === 'A' ? (el.getAttribute('href') || null) : null;
        nodes.push({{
          ref: refId,
          role,
          name,
          value: val,
          href,
          tag: tag.toLowerCase(),
          interactive: inter,
          depth
        }});
        nextDepth = depth + 1;
      }}
    }}
    for (const child of el.children) {{
      walk(child, nextDepth);
    }}
  }}

  if (document.body) walk(document.body, 0);
  window.__lointainRefs = refs;
  return {{ url: location.href, title: document.title || '', nodes }};
}})()"#
    )
}

/// Resolves an `@e1` ref or CSS selector in JS, scrolls it into view, and returns its viewport center.
pub fn resolve_target_js(target: &str) -> String {
    let target_json = serde_json::to_string(target).unwrap_or_else(|_| "\"\"".into());
    format!(
        r#"(() => {{
  const raw = {target_json};
  let el = null;
  const refName = raw.startsWith('@') ? raw.slice(1) : (/^e\d+$/.test(raw) ? raw : null);
  if (refName) {{
    el = (window.__lointainRefs && window.__lointainRefs[refName]) || document.querySelector('[data-lointain-ref="' + refName + '"]');
  }}
  if (!el) {{
    try {{ el = document.querySelector(raw); }} catch (_) {{}}
  }}
  if (!el) return {{ ok: false, error: 'element not found: ' + raw }};
  el.scrollIntoView({{ block: 'center', inline: 'center', behavior: 'instant' }});
  const r = el.getBoundingClientRect();
  return {{
    ok: true,
    x: r.left + r.width / 2,
    y: r.top + r.height / 2,
    tag: el.tagName.toLowerCase(),
    text: (el.innerText || el.value || '').trim().slice(0, 80)
  }};
}})()"#
    )
}

/// Focuses an `@e1` ref or CSS selector, optionally clearing its value.
pub fn focus_target_js(target: &str, clear: bool) -> String {
    let target_json = serde_json::to_string(target).unwrap_or_else(|_| "\"\"".into());
    format!(
        r#"(() => {{
  const raw = {target_json};
  let el = null;
  const refName = raw.startsWith('@') ? raw.slice(1) : (/^e\d+$/.test(raw) ? raw : null);
  if (refName) {{
    el = (window.__lointainRefs && window.__lointainRefs[refName]) || document.querySelector('[data-lointain-ref="' + refName + '"]');
  }}
  if (!el) {{
    try {{ el = document.querySelector(raw); }} catch (_) {{}}
  }}
  if (!el) return {{ ok: false, error: 'element not found: ' + raw }};
  el.scrollIntoView({{ block: 'center', inline: 'center', behavior: 'instant' }});
  el.focus();
  if ({clear} && 'value' in el) {{
    el.value = '';
    el.dispatchEvent(new Event('input', {{ bubbles: true }}));
  }}
  const r = el.getBoundingClientRect();
  return {{ ok: true, x: r.left + r.width / 2, y: r.top + r.height / 2, tag: el.tagName.toLowerCase() }};
}})()"#
    )
}

/// Extracts `innerText` from the document body or a CSS selector.
pub fn text_js(selector: Option<&str>) -> String {
    match selector {
        Some(sel) => {
            let sel_json = serde_json::to_string(sel).unwrap_or_else(|_| "\"\"".into());
            format!(
                r#"(() => {{
  const el = document.querySelector({sel_json});
  if (!el) return {{ ok: false, error: 'selector not found: ' + {sel_json} }};
  return {{ ok: true, text: (el.innerText || el.textContent || '').trim() }};
}})()"#
            )
        }
        None => r#"(() => ({ ok: true, text: (document.body ? document.body.innerText : '').trim() }))()"#.into(),
    }
}

/// Scrolls the page or a specific container and returns the resulting scroll position.
pub fn scroll_js(dir: &ScrollDir, amount: i32, selector: Option<&str>) -> String {
    let sel_json = match selector {
        Some(s) => serde_json::to_string(s).unwrap_or_else(|_| "null".into()),
        None => "null".into(),
    };
    let dir_str = match dir {
        ScrollDir::Down => "down",
        ScrollDir::Up => "up",
        ScrollDir::Top => "top",
        ScrollDir::Bottom => "bottom",
        ScrollDir::Left => "left",
        ScrollDir::Right => "right",
    };
    format!(
        r#"(() => {{
  const sel = {sel_json};
  const el = sel ? document.querySelector(sel) : null;
  if (sel && !el) return {{ ok: false, error: 'selector not found: ' + sel }};
  const target = el || window;
  const maxY = el ? el.scrollHeight : document.documentElement.scrollHeight;
  const dir = "{dir_str}";
  const amt = {amount};
  if (dir === "down") target.scrollBy(0, amt);
  else if (dir === "up") target.scrollBy(0, -amt);
  else if (dir === "left") target.scrollBy(-amt, 0);
  else if (dir === "right") target.scrollBy(amt, 0);
  else if (dir === "top") target.scrollTo(0, 0);
  else if (dir === "bottom") target.scrollTo(0, maxY);
  const x = el ? el.scrollLeft : window.scrollX;
  const y = el ? el.scrollTop : window.scrollY;
  return {{ ok: true, x, y, maxY }};
}})()"#
    )
}

/// Evaluates whether a `WaitSpec` condition is currently satisfied.
pub fn wait_condition_js(spec: &WaitSpec) -> String {
    match spec {
        WaitSpec::Selector { selector } => {
            let s = serde_json::to_string(selector).unwrap_or_else(|_| "\"\"".into());
            format!("Boolean(document.querySelector({s}))")
        }
        WaitSpec::Text { text } => {
            let t = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
            format!("Boolean(document.body && document.body.innerText && document.body.innerText.includes({t}))")
        }
        WaitSpec::Url { contains } => {
            let u = serde_json::to_string(contains).unwrap_or_else(|_| "\"\"".into());
            format!("location.href.includes({u})")
        }
        WaitSpec::Ms { .. } => "true".into(),
    }
}

/// Parsed key specification for CDP `Input.dispatchKeyEvent`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CdpKeySpec {
    /// CDP modifier bits: 1=Alt, 2=Ctrl, 4=Meta/Cmd, 8=Shift.
    pub modifiers: u32,
    pub key: String,
    pub code: String,
    pub windows_vk: i32,
    pub text: Option<String>,
}

/// Parses key names and combos like `"Enter"`, `"Escape"`, `"Tab"`, `"ArrowDown"`, `"cmd+a"`, `"ctrl+shift+k"`.
pub fn parse_key_combo(spec: &str) -> Result<CdpKeySpec, String> {
    let parts: Vec<&str> = spec.split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Err("empty key specification".into());
    }
    let mut modifiers = 0u32;
    for &m in &parts[..parts.len() - 1] {
        match m.to_ascii_lowercase().as_str() {
            "alt" | "opt" | "option" => modifiers |= 1,
            "ctrl" | "control" => modifiers |= 2,
            "cmd" | "meta" | "super" | "command" => modifiers |= 4,
            "shift" => modifiers |= 8,
            other => return Err(format!("unknown key modifier '{other}' in '{spec}'")),
        }
    }
    let main = parts[parts.len() - 1];
    let (key, code, vk, text) = match main.to_ascii_lowercase().as_str() {
        "enter" | "return" => ("Enter".into(), "Enter".into(), 13, Some("\r".into())),
        "tab" => ("Tab".into(), "Tab".into(), 9, None),
        "escape" | "esc" => ("Escape".into(), "Escape".into(), 27, None),
        "backspace" => ("Backspace".into(), "Backspace".into(), 8, None),
        "delete" | "del" => ("Delete".into(), "Delete".into(), 46, None),
        "space" => (" ".into(), "Space".into(), 32, Some(" ".into())),
        "arrowup" | "up" => ("ArrowUp".into(), "ArrowUp".into(), 38, None),
        "arrowdown" | "down" => ("ArrowDown".into(), "ArrowDown".into(), 40, None),
        "arrowleft" | "left" => ("ArrowLeft".into(), "ArrowLeft".into(), 37, None),
        "arrowright" | "right" => ("ArrowRight".into(), "ArrowRight".into(), 39, None),
        "home" => ("Home".into(), "Home".into(), 36, None),
        "end" => ("End".into(), "End".into(), 35, None),
        "pageup" => ("PageUp".into(), "PageUp".into(), 33, None),
        "pagedown" => ("PageDown".into(), "PageDown".into(), 34, None),
        _ if main.chars().count() == 1 => {
            let ch = main.chars().next().unwrap();
            let upper = ch.to_ascii_uppercase();
            let code = if ch.is_ascii_alphabetic() {
                format!("Key{upper}")
            } else if ch.is_ascii_digit() {
                format!("Digit{ch}")
            } else {
                String::new()
            };
            let vk = upper as i32;
            let text = if modifiers & (1 | 2 | 4) == 0 { Some(ch.to_string()) } else { None };
            (ch.to_string(), code, vk, text)
        }
        _ => return Err(format!("unsupported key '{main}' in '{spec}'")),
    };
    Ok(CdpKeySpec { modifiers, key, code, windows_vk: vk, text })
}

/// Decodes standard Base64 (ignoring ASCII whitespace) for CDP `Page.captureScreenshot`.
pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(format!("invalid base64 byte: 0x{b:02x}")),
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(args: &[&str]) -> Vec<String> {
        args.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn cli_invocation_filters_gui_and_internal_flags() {
        assert!(!is_cli_invocation(&[]));
        assert!(!is_cli_invocation(&s(&["-psn_0_12345"])));
        assert!(!is_cli_invocation(&s(&["--snap", "out.png"])));
        assert!(!is_cli_invocation(&s(&["--check-trace", "a.jsonl"])));
        assert!(!is_cli_invocation(&s(&["--type=renderer"])));
        assert!(is_cli_invocation(&s(&["tabs"])));
        assert!(is_cli_invocation(&s(&["--json", "status"])));
        assert!(is_cli_invocation(&s(&["--headless", "snapshot", "https://example.com"])));
    }

    #[test]
    fn parses_global_flags_and_commands() {
        let p = parse_args(&s(&["--json", "--session", "work", "--timeout", "30", "goto", "example.com"])).unwrap();
        assert!(p.global.json);
        assert!(p.global.headless);
        assert_eq!(p.global.session.as_deref(), Some("work"));
        assert_eq!(p.global.timeout_secs, 30.0);
        assert_eq!(p.cmd, Cmd::Goto { url: "example.com".into() });

        let p2 = parse_args(&s(&["open", "https://rust-lang.org", "--space", "Work", "--private", "--json"])).unwrap();
        assert!(p2.global.json);
        assert_eq!(p2.cmd, Cmd::Open { url: "https://rust-lang.org".into(), space: Some("Work".into()), private: true, background: false });

        let p3 = parse_args(&s(&["type", "@e2", "hello", "world", "--clear", "--submit"])).unwrap();
        assert_eq!(p3.cmd, Cmd::Type { target: "@e2".into(), text: "hello world".into(), clear: true, submit: true });

        let p4 = parse_args(&s(&["screenshot", "https://example.com", "-o", "shot.png", "--full-page"])).unwrap();
        assert_eq!(p4.cmd, Cmd::Screenshot { url: Some("https://example.com".into()), out: Some("shot.png".into()), full_page: true });

        let p5 = parse_args(&s(&["wait", "--text", "Loaded"])).unwrap();
        assert_eq!(p5.cmd, Cmd::Wait(WaitSpec::Text { text: "Loaded".into() }));
    }

    #[test]
    fn rejects_invalid_args_and_session_names() {
        assert!(parse_args(&s(&["--session", "../evil", "tabs"])).is_err());
        assert!(parse_args(&s(&["--timeout", "-1", "status"])).is_err());
        assert!(parse_args(&s(&["open"])).is_err());
        assert!(parse_args(&s(&["unknown-cmd"])).is_err());
    }

    #[test]
    fn ipc_request_and_response_round_trip() {
        let req = IpcRequest::Click { tab: Some(3), target: "@e1".into() };
        let json = serde_json::to_string(&req).unwrap();
        let back: IpcRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(back, req);

        let resp = IpcResponse::ok(serde_json::json!({ "clicked": true }));
        let rjson = serde_json::to_string(&resp).unwrap();
        let rback: IpcResponse = serde_json::from_str(&rjson).unwrap();
        assert!(rback.ok);
        assert_eq!(rback.data.unwrap()["clicked"], true);
    }

    #[test]
    fn parses_key_combos() {
        let enter = parse_key_combo("Enter").unwrap();
        assert_eq!(enter.windows_vk, 13);
        assert_eq!(enter.modifiers, 0);
        assert_eq!(enter.text.as_deref(), Some("\r"));

        let cmd_a = parse_key_combo("cmd+a").unwrap();
        assert_eq!(cmd_a.modifiers, 4);
        assert_eq!(cmd_a.code, "KeyA");
        assert_eq!(cmd_a.windows_vk, 'A' as i32);
        assert_eq!(cmd_a.text, None);

        assert!(parse_key_combo("bogus+a").is_err());
    }

    #[test]
    fn decodes_base64_cleanly() {
        assert_eq!(decode_base64("SGVsbG8sIFdvcmxkIQ==").unwrap(), b"Hello, World!");
        assert_eq!(decode_base64("YWJj\n").unwrap(), b"abc");
        assert!(decode_base64("!!!").is_err());
    }

    #[test]
    fn formats_snapshot_for_humans() {
        let snap = SnapshotResult {
            url: "https://example.com/".into(),
            title: "Example Domain".into(),
            nodes: vec![
                SnapshotNode { ref_id: None, role: "heading".into(), name: "Example Domain".into(), value: None, href: None, tag: "h1".into(), interactive: false, depth: 0 },
                SnapshotNode { ref_id: Some("e1".into()), role: "link".into(), name: "More info".into(), value: None, href: Some("https://iana.org".into()), tag: "a".into(), interactive: true, depth: 1 },
            ],
        };
        let text = format_snapshot_human(&snap);
        assert!(text.contains("Example Domain (https://example.com/)"));
        assert!(text.contains("heading \"Example Domain\""));
        assert!(text.contains("  link \"More info\" -> https://iana.org [@e1]"));
    }

    #[test]
    fn parses_config_and_keys_commands() {
        assert_eq!(parse_args(&s(&["config", "list"])).unwrap().cmd, Cmd::Config(ConfigCmd::List));
        assert_eq!(parse_args(&s(&["config", "keys"])).unwrap().cmd, Cmd::Config(ConfigCmd::List));
        assert_eq!(parse_args(&s(&["config", "reset"])).unwrap().cmd, Cmd::Config(ConfigCmd::Reset(None)));
        assert_eq!(
            parse_args(&s(&["config", "reset", "pages.scheme"])).unwrap().cmd,
            Cmd::Config(ConfigCmd::Reset(Some("pages.scheme".into())))
        );
        assert_eq!(
            parse_args(&s(&["theme", "private-look", "theme"])).unwrap().cmd,
            Cmd::Theme(ThemeCmd::PrivateLook("theme".into()))
        );
        assert_eq!(parse_args(&s(&["keys"])).unwrap().cmd, Cmd::Keys(KeysCmd::List));
        assert_eq!(parse_args(&s(&["shortcuts", "path"])).unwrap().cmd, Cmd::Keys(KeysCmd::Path));
        assert_eq!(
            parse_args(&s(&["keys", "get", "sidebar.toggle"])).unwrap().cmd,
            Cmd::Keys(KeysCmd::Get("sidebar.toggle".into()))
        );
        assert_eq!(
            parse_args(&s(&["keys", "set", "sidebar.toggle", "cmd+b", "cmd+shift+b", "--replace"])).unwrap().cmd,
            Cmd::Keys(KeysCmd::Set {
                id: "sidebar.toggle".into(),
                chords: vec!["cmd+b".into(), "cmd+shift+b".into()],
                replace: true,
            })
        );
        assert_eq!(
            parse_args(&s(&["keys", "unbind", "sidebar.toggle"])).unwrap().cmd,
            Cmd::Keys(KeysCmd::Unbind("sidebar.toggle".into()))
        );
        assert_eq!(
            parse_args(&s(&["keys", "reset", "sidebar.toggle"])).unwrap().cmd,
            Cmd::Keys(KeysCmd::Reset(Some("sidebar.toggle".into())))
        );
        assert_eq!(parse_args(&s(&["keys", "reset"])).unwrap().cmd, Cmd::Keys(KeysCmd::Reset(None)));
        assert!(parse_args(&s(&["keys", "set", "sidebar.toggle"])).is_err());
    }
}
