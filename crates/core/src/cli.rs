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
    /// An agent run's token (`--token` or `LOINTAIN_RUN_TOKEN`): the request then reaches only
    /// its run's folder and tabs.
    pub token: Option<RunToken>,
}

/// What a request that waits for a page answers when its time is up.
pub const PAGE_TIMEOUT: &str = "timed out waiting for page response";

/// An agent run's token on the wire and in the CLI. Its `Debug` prints `<token>`, so no `{:?}`
/// of a request or of the parsed arguments can leak it into a log.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RunToken(pub String);

impl std::fmt::Debug for RunToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<token>")
    }
}

impl std::ops::Deref for RunToken {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl From<&str> for RunToken {
    fn from(s: &str) -> Self {
        RunToken(s.to_string())
    }
}

impl From<String> for RunToken {
    fn from(s: String) -> Self {
        RunToken(s)
    }
}

impl GlobalOpts {
    pub fn with_defaults() -> Self {
        Self { json: false, headless: false, session: None, tab: None, timeout_secs: 15.0, token: None }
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
    Folders(FolderCmd),
    Action { id: Option<String>, list: bool },
    /// Dev-only live probe/drive step (`poke.rs`) executed over IPC on the running browser.
    Poke { step: String },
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
    Session(SessionCmd),
    InstallCli { dir: Option<String> },
    // ---- The browser tools for an agent, as an MCP server on stdin and stdout ----
    Mcp { token_file: Option<String> },
    // ---- Internal background daemon for `--session <name>` ----
    HeadlessDaemon { name: String },
}

/// `lointain folders …`: folders, the one way to group tabs, and agent runs inside them. A
/// `folder` is a folder id, or a folder name in the current space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderCmd {
    List { space: Option<String> },
    /// A new folder (Regular unless `kept`); with `agent`, owned by that agent's run, whose token
    /// the answer carries.
    New { name: String, agent: Option<String>, space: Option<String>, kept: bool },
    /// Agent run (needs `--token`): opens `url` in a new tab at the end of the run's folder,
    /// without taking the person's tab.
    Open { url: String },
    /// Agent run (needs `--token`): the run's folder and its tabs.
    Tabs,
    /// Agent run (needs `--token`): the run is over, the folder waits for the person to keep it
    /// or let it go. The token stops working.
    Done,
    /// Agent run (needs `--token`): the run stops early; the folder waits for the person as
    /// after `done`. The token stops working.
    Stop,
    /// Agent run: what the pill says the agent is doing. Empty words take it back.
    Say { words: String },
    /// Agent run: one question on the pill, answered when the person presses a button, or
    /// with an error when the run ends, the wait runs out or Lointain quits.
    Ask {
        question: String,
        /// What the person decides on: when, how much, what cannot be undone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        details: Option<String>,
        yes: Option<String>,
        no: Option<String>,
        wait_secs: u64,
    },
    /// `done` with one sentence that stays on the row until the person answers.
    DoneWith { result: String },
    /// `stop` with one sentence.
    StopWith { result: String },
    /// `done` or `stop` with one sentence and, behind it, the whole answer in several lines
    /// (`lointain mcp`'s `finish`; the CLI has no words for it).
    FinishWith { result: String, answer: String, stopped: bool },
    Keep { folder: String },
    Release { folder: String },
    Close { folder: String },
    /// Lets the folder go, whole, to the shelf (`archive` to an earlier build).
    #[serde(alias = "archive")]
    LetGo { folder: String },
    Duplicate { folder: String },
    Split { folder: String },
    /// `space` (its space's colour), a palette name, or `#hex`.
    Color { folder: String, color: String },
    /// The folders on the shelf, with their ids there.
    #[serde(alias = "archived")]
    Shelf,
    /// Brings a folder back from the shelf (its id from `folders shelf`).
    Restore { archive: u64 },
    /// Deletes a folder from the shelf for good.
    #[serde(alias = "forget")]
    Delete { archive: u64 },
}

/// One folder, as `folders list` and the folder commands answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FolderInfo {
    pub id: u64,
    pub name: String,
    pub space: String,
    /// `kept` or `regular`.
    pub section: String,
    pub tabs: Vec<u64>,
    /// Its own colour (`#hex` or a palette name); none means its space's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not", default)]
    pub done: bool,
    /// The sentence its run handed back with.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub result: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SpaceCmd {
    List,
    Switch(String),
    New(String),
    Delete(String),
    /// Resets a Space's logins and site data: it starts a new, empty cookie jar. Asks for `--yes`.
    SignOut(String),
    /// Lists every Space's cookie jar, and the jars kept on disk that no Space uses (read from
    /// `Profile/jars.json`; no running app needed).
    Jars,
    /// Forgets a kept jar (no Space uses it): its folder goes at the next start. Asks for `--yes`.
    ForgetJar(u64),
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
    Reset { id: Option<String>, replace: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ThemeCmd {
    Show,
    Transparency(String),
    Scheme(String),
    SpaceColor(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExtCmd {
    List,
    Add(String),
    Remove(String),
    Pin(String),
    Unpin(String),
    /// A change or read made by Chromium in the live app (Settings → Extensions' controls).
    /// `ext` is an extension id or its name.
    Live { ext: Option<String>, action: ExtAction },
}

/// What `lointain extensions <cmd>` asks the live app, which asks Chromium (see `ext_manage`):
/// the same controls as Settings → Extensions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExtAction {
    /// Chromium's read of every extension (or one) and of Developer mode.
    Info,
    /// Opens Settings → Extensions (on one extension).
    Settings,
    Enable(bool),
    Access(crate::ext_manage::HostAccess),
    /// Grants a site (as typed: `example.com`).
    Allow(String),
    Revoke(String),
    Private(bool),
    FileAccess(bool),
    Errors(bool),
    ClearErrors,
    Reload,
    Inspect,
    DeveloperMode(bool),
    Update,
    /// Removes it: Chromium asks the person in its own dialog, over Lointain (the CLI asks for
    /// `--yes` first, then waits for their answer).
    Uninstall,
    /// Has Chromium load an unpacked folder now (a full path; Developer mode turns on).
    Load(String),
    /// Chromium's read of every extension's keyboard shortcuts (or one's).
    Shortcuts,
    /// Sets one of its shortcuts (`None` clears it): a command name (`popup` for the
    /// extension's popup) and keys as typed (`cmd+shift+y`).
    Shortcut { command: String, keys: Option<String> },
    /// Makes a shortcut work everywhere on the Mac, or only in Lointain.
    ShortcutScope { command: String, global: bool },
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

impl ScrollDir {
    const ALL: [ScrollDir; 6] = [ScrollDir::Down, ScrollDir::Up, ScrollDir::Top, ScrollDir::Bottom, ScrollDir::Left, ScrollDir::Right];

    /// The word for this direction on the command line, in the wire format and in `scroll_js`.
    pub fn word(&self) -> &'static str {
        match self {
            ScrollDir::Down => "down",
            ScrollDir::Up => "up",
            ScrollDir::Top => "top",
            ScrollDir::Bottom => "bottom",
            ScrollDir::Left => "left",
            ScrollDir::Right => "right",
        }
    }

    /// The direction a command-line word names, if it names one.
    pub fn from_word(word: &str) -> Option<ScrollDir> {
        Self::ALL.into_iter().find(|d| d.word() == word)
    }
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
        "--snap" | "--tree" | "--list-scenes" | "--scene" | "--script" | "--video" | "--check-trace" | "--record-trace" | "--bench" | "--check-ext-api"
    ) {
        return false;
    }
    true
}

/// Whether this is a development build, the only kind with the command line for people.
pub const DEV: bool = cfg!(debug_assertions);

/// What the released app says to a command.
pub const NO_COMMAND_LINE: &str = "Lointain has no command line: open the app instead";

/// Whether a build runs `cmd`. The released app runs only `lointain mcp`, which it starts itself
/// for the agent asked from the bar; the rest is for working on Lointain.
pub fn runs(cmd: &Cmd, dev: bool) -> bool {
    dev || matches!(cmd, Cmd::Mcp { .. })
}

/// Whether a build's socket answers `req`. The released app answers only a run it started, by its
/// token, so no other program drives the browser through it.
pub fn answers(req: &IpcRequest, dev: bool) -> bool {
    dev || matches!(req, IpcRequest::AsAgent { .. })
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
                let name = arg_at(args, i + 1, "--session requires a name")?;
                validate_session_name(&name)?;
                global.session = Some(name);
                global.headless = true;
                i += 2;
            }
            "--tab" => {
                let val = arg_at(args, i + 1, "--tab requires a tab id")?;
                let id: u64 = val.parse().map_err(|_| format!("invalid --tab id: {val}"))?;
                global.tab = Some(id);
                i += 2;
            }
            "--token" => {
                global.token = Some(arg_at(args, i + 1, "--token requires the run token `folders new --agent` printed")?.into());
                i += 2;
            }
            "--timeout" => {
                let val = arg_at(args, i + 1, "--timeout requires seconds")?;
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
            let name = arg_at(tail, 0, "--headless-daemon requires a session name")?;
            validate_session_name(&name)?;
            Cmd::HeadlessDaemon { name }
        }
        "status" => Cmd::Status,
        "open" => parse_open(tail)?,
        "tabs" => parse_tabs(tail)?,
        "focus" => Cmd::Focus { tab: parse_tab_id(&arg_at(tail, 0, "usage: lointain focus <tab-id>")?)? },
        "close" => Cmd::Close { tab: optional_tab_id(tail.first())?.or(global.tab) },
        "spaces" | "space" => Cmd::Spaces(parse_spaces(tail)?),
        "folders" | "folder" => Cmd::Folders(parse_folders(tail)?),
        "action" | "actions" => parse_action(tail)?,
        "poke" => Cmd::Poke { step: arg_at(tail, 0, "usage: lointain poke <step>")? },
        "goto" | "navigate" => Cmd::Goto { url: arg_at(tail, 0, "usage: lointain goto <url>")? },
        "snapshot" | "snap" => parse_snapshot(tail)?,
        "click" => Cmd::Click { target: arg_at(tail, 0, "usage: lointain click <@ref|selector>")? },
        "type" | "fill" => parse_type(tail)?,
        "press" | "key" => Cmd::Press { key: arg_at(tail, 0, "usage: lointain press <key>")? },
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
        "session" | "sessions" => Cmd::Session(parse_session(tail)?),
        "install-cli" => Cmd::InstallCli { dir: tail.first().cloned() },
        "mcp" => parse_mcp(tail)?,
        other => return Err(format!("unknown command '{other}'. Run 'lointain --help' for usage.")),
    };
    if matches!(cmd, Cmd::Mcp { .. }) {
        if global.token.is_some() {
            return Err(MCP_NO_FLAG_TOKEN.into());
        }
        if global.headless || global.session.is_some() {
            return Err("lointain mcp drives the running browser, not --headless or --session".into());
        }
    } else if global.token.is_some() {
        token_use(&global, &cmd)?;
    }
    Ok(ParsedCli { global, cmd })
}

/// Why `lointain mcp` refuses `--token`.
pub const MCP_NO_FLAG_TOKEN: &str = "lointain mcp takes the run token from LOINTAIN_RUN_TOKEN or --token-file, never from the command line, where `ps` shows it";

fn parse_mcp(args: &[String]) -> Result<Cmd, String> {
    let mut token_file = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--token-file" => token_file = Some(arg_at(args, i + 1, "--token-file requires a path")?),
            "-h" | "--help" => return Ok(Cmd::Help(Some("mcp".into()))),
            other => return Err(format!("unknown argument for mcp: {other} (usage: lointain mcp [--token-file PATH])")),
        }
        i += 2;
    }
    Ok(Cmd::Mcp { token_file })
}

/// Takes the run token from `LOINTAIN_RUN_TOKEN` (`env`) when `--token` gave none: the preferred
/// way, since the environment, unlike the arguments, is not listed by `ps`. The same rules then
/// apply as to `--token`.
pub fn with_env_token(mut parsed: ParsedCli, env: Option<String>) -> Result<ParsedCli, String> {
    if parsed.global.token.is_none()
        && let Some(t) = env.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
    {
        parsed.global.token = Some(t.into());
        token_use(&parsed.global, &parsed.cmd)?;
    }
    Ok(parsed)
}

/// A command given `--token` runs as an agent run: only the run's own folder steps, and page
/// commands on one of its tabs in the live browser. Anything else is refused here rather than
/// run as the person with the token ignored.
fn token_use(global: &GlobalOpts, cmd: &Cmd) -> Result<(), String> {
    use crate::agent_run::AGENT_REACH;
    let page = matches!(
        cmd,
        Cmd::Goto { .. } | Cmd::Snapshot { .. } | Cmd::Click { .. } | Cmd::Type { .. } | Cmd::Press { .. } | Cmd::Scroll { .. } | Cmd::Eval { .. } | Cmd::Text { .. } | Cmd::Screenshot { .. } | Cmd::Wait(_)
    );
    let own = matches!(cmd, Cmd::Folders(FolderCmd::Open { .. } | FolderCmd::Tabs | FolderCmd::Say { .. } | FolderCmd::Ask { .. } | FolderCmd::Done | FolderCmd::Stop | FolderCmd::DoneWith { .. } | FolderCmd::StopWith { .. } | FolderCmd::FinishWith { .. }));
    // `lointain mcp` uses the token from the environment for every request it sends.
    if matches!(cmd, Cmd::Help(_) | Cmd::Version | Cmd::Mcp { .. }) {
        return Ok(());
    }
    if global.headless || global.session.is_some() {
        return Err("--token is for an agent run in the live browser, not --headless or --session".into());
    }
    if own || (page && (global.tab.is_some() || matches!(cmd, Cmd::Wait(WaitSpec::Ms { .. })))) {
        return Ok(());
    }
    Err(AGENT_REACH.into())
}

pub fn validate_session_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 64 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(format!("invalid session name '{name}': use 1-64 ASCII letters, digits, '-' or '_'"));
    }
    Ok(())
}

/// The argument at `i`, or `missing` as the error (a usage line, or what a flag needs).
fn arg_at(args: &[String], i: usize, missing: &str) -> Result<String, String> {
    args.get(i).cloned().ok_or_else(|| missing.to_string())
}

/// A tab id typed on the command line.
fn parse_tab_id(v: &str) -> Result<u64, String> {
    v.parse().map_err(|_| format!("invalid tab id: {v}"))
}

/// An optional tab id: none when the argument is absent, an error when it is not a number.
fn optional_tab_id(v: Option<&String>) -> Result<Option<u64>, String> {
    v.map(|v| parse_tab_id(v)).transpose()
}

/// True for a positional argument that reads as a page address rather than a selector or a path.
fn looks_like_url(a: &str) -> bool {
    a.contains("://") || a.starts_with("about:") || a.starts_with("file:")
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
                space = Some(arg_at(args, i + 1, "--space requires a name")?);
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
                space = Some(arg_at(args, i + 1, "--space requires a name")?);
                i += 2;
            }
            "--all" | "-a" => {
                all = true;
                i += 1;
            }
            "list" => i += 1,
            "focus" => return Ok(Cmd::Focus { tab: parse_tab_id(&arg_at(args, i + 1, "usage: lointain tabs focus <tab-id>")?)? }),
            "close" => return Ok(Cmd::Close { tab: optional_tab_id(args.get(i + 1))? }),
            a => return Err(format!("unknown argument for tabs: {a}")),
        }
    }
    Ok(Cmd::Tabs { space, all })
}

fn parse_spaces(args: &[String]) -> Result<SpaceCmd, String> {
    match args.first().map(String::as_str) {
        None | Some("list") => Ok(SpaceCmd::List),
        Some("jars") => match args.get(1).map(String::as_str) {
            None | Some("list") => Ok(SpaceCmd::Jars),
            Some("forget") => {
                let jar = arg_at(args, 2, "usage: lointain spaces jars forget <jar> --yes")?;
                let jar: u64 = jar.parse().map_err(|_| format!("'{jar}' is not a jar number (see lointain spaces jars)"))?;
                if !args.iter().any(|a| a == "--yes" || a == "-y") {
                    return Err(format!(
                        "forgetting jar {jar} deletes its cookies, site data, saved passwords and autofill at the next start; no Space uses it now. To confirm, add --yes: lointain spaces jars forget {jar} --yes"
                    ));
                }
                Ok(SpaceCmd::ForgetJar(jar))
            }
            Some(other) => Err(format!("unknown jars subcommand '{other}' (expected list, forget)")),
        },
        Some("switch") | Some("use") => Ok(SpaceCmd::Switch(arg_at(args, 1, "usage: lointain spaces switch <name|id>")?)),
        Some("new") | Some("create") => Ok(SpaceCmd::New(arg_at(args, 1, "usage: lointain spaces new <name>")?)),
        Some("delete") | Some("rm") => {
            let target = arg_at(args, 1, "usage: lointain spaces delete <name|id> --yes")?;
            if !args.iter().any(|a| a == "--yes" || a == "-y") {
                return Err(format!(
                    "deleting {target} closes its tabs and removes its logins, saved passwords, autofill, site permissions and the extensions added in it (the Space on the original profile, the first one, loses its cookies, saved passwords and autofill; its Web Store extensions and their storage stay, with the storage and permissions sites kept there, used by no Space). To confirm, add --yes: lointain spaces delete {target} --yes"
                ));
            }
            Ok(SpaceCmd::Delete(target))
        }
        Some("reset") | Some("sign-out") | Some("logout") => {
            let target = arg_at(args, 1, "usage: lointain spaces reset <name|id> --yes")?;
            if !args.iter().any(|a| a == "--yes" || a == "-y") {
                return Err(format!(
                    "resetting {target} signs it out of every site and removes its saved passwords, autofill, site permissions and the extensions added in it. To confirm, add --yes: lointain spaces reset {target} --yes"
                ));
            }
            Ok(SpaceCmd::SignOut(target))
        }
        Some(other) => Err(format!("unknown spaces subcommand '{other}' (expected list, switch, new, delete, reset, jars)")),
    }
}

// ---- Folders: agent runs and whole-folder commands ---------------------------------------------

const FOLDERS_USAGE: &str = "usage: lointain folders [list [--space NAME]] | new <name> [--agent NAME] [--space NAME] [--kept] | keep|release|close|let-go|duplicate|split <folder> | color <folder> <space|name|#hex> | shelf | restore <shelf-id> | delete <shelf-id> | open <url>|tabs|say <step>|ask <question>|done [sentence]|stop [sentence] --token TOKEN";

const ASK_USAGE: &str = "usage: lointain folders ask <question> [--yes LABEL] [--no LABEL] [--wait SECS] --token <run-token>";

/// The one sentence `done` and `stop` may carry; more words without quotes is a mistake, not a
/// sentence with its end lost.
fn hand_back_words(args: &[String]) -> Result<Option<String>, String> {
    match args {
        [] => Ok(None),
        [one] => Ok(Some(one.clone())),
        _ => Err("hand back with one sentence, in quotes: lointain folders done \"…\" --token <run-token>".into()),
    }
}

fn parse_ask(args: &[String]) -> Result<FolderCmd, String> {
    let (mut question, mut yes, mut no, mut wait_secs) = (None, None, None, crate::agent_row::DEFAULT_WAIT_SECS);
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--yes" => yes = Some(arg_at(args, i + 1, "--yes requires a label")?),
            "--no" => no = Some(arg_at(args, i + 1, "--no requires a label")?),
            "--wait" => {
                let v = arg_at(args, i + 1, "--wait requires seconds")?;
                wait_secs = v.parse().ok().filter(|s| (1..=crate::agent_row::MAX_WAIT_SECS).contains(s)).ok_or_else(|| format!("--wait takes 1 to {} seconds, not {v}", crate::agent_row::MAX_WAIT_SECS))?;
            }
            a if a.starts_with("--") => return Err(format!("unknown flag for folders ask: {a}")),
            a if question.is_none() => {
                question = Some(a.to_string());
                i += 1;
                continue;
            }
            _ => return Err(ASK_USAGE.into()),
        }
        i += 2;
    }
    Ok(FolderCmd::Ask { question: question.ok_or(ASK_USAGE)?, details: None, yes, no, wait_secs })
}

/// A folder's id on the shelf, as `folders shelf` prints it (`12` or `#12`).
fn shelf_id(v: &str) -> Result<u64, String> {
    v.trim_start_matches('#').parse().map_err(|_| format!("invalid shelf id: {v} (see lointain folders shelf)"))
}

fn parse_folders(args: &[String]) -> Result<FolderCmd, String> {
    let folder = || arg_at(args, 1, FOLDERS_USAGE);
    match args.first().map(String::as_str) {
        None => Ok(FolderCmd::List { space: None }),
        Some("list") => match args.get(1).map(String::as_str) {
            None => Ok(FolderCmd::List { space: None }),
            Some("--space" | "-s") => Ok(FolderCmd::List { space: Some(arg_at(args, 2, "--space requires a name")?) }),
            Some(other) => Err(format!("unknown argument for folders list: {other}")),
        },
        Some("new" | "create") => {
            let (mut name, mut agent, mut space, mut kept) = (None, None, None, false);
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--agent" | "-a" => {
                        agent = Some(arg_at(args, i + 1, "--agent requires a name")?);
                        i += 2;
                    }
                    "--space" | "-s" => {
                        space = Some(arg_at(args, i + 1, "--space requires a name")?);
                        i += 2;
                    }
                    "--kept" => {
                        kept = true;
                        i += 1;
                    }
                    a if a.starts_with('-') => return Err(format!("unknown flag for folders new: {a}")),
                    a if name.is_none() => {
                        name = Some(a.to_string());
                        i += 1;
                    }
                    _ => return Err(FOLDERS_USAGE.into()),
                }
            }
            let name = name.ok_or(FOLDERS_USAGE)?;
            if kept && agent.is_some() {
                return Err("an agent's folder holds live tabs: leave out --kept".into());
            }
            Ok(FolderCmd::New { name, agent, space, kept })
        }
        Some("open") => Ok(FolderCmd::Open { url: arg_at(args, 1, "usage: lointain folders open <url> --token <run-token>")? }),
        Some("tabs") => Ok(FolderCmd::Tabs),
        Some("say") => match &args[1..] {
            [words] => Ok(FolderCmd::Say { words: words.clone() }),
            _ => Err("usage: lointain folders say \"what you are doing\" --token <run-token>".into()),
        },
        Some("ask") => parse_ask(&args[1..]),
        Some("done" | "hand-back") => Ok(hand_back_words(&args[1..])?.map_or(FolderCmd::Done, |result| FolderCmd::DoneWith { result })),
        Some("stop") => Ok(hand_back_words(&args[1..])?.map_or(FolderCmd::Stop, |result| FolderCmd::StopWith { result })),
        Some("keep") => Ok(FolderCmd::Keep { folder: folder()? }),
        Some("release") => Ok(FolderCmd::Release { folder: folder()? }),
        Some("close") => Ok(FolderCmd::Close { folder: folder()? }),
        // `archive`, `archived` and `forget` are the words of earlier builds.
        Some("let-go" | "letgo" | "archive") => Ok(FolderCmd::LetGo { folder: folder()? }),
        Some("duplicate" | "dup") => Ok(FolderCmd::Duplicate { folder: folder()? }),
        Some("split") => Ok(FolderCmd::Split { folder: folder()? }),
        Some("color" | "colour") => Ok(FolderCmd::Color { folder: folder()?, color: arg_at(args, 2, FOLDERS_USAGE)? }),
        Some("shelf" | "archived") => Ok(FolderCmd::Shelf),
        Some("restore") => Ok(FolderCmd::Restore { archive: shelf_id(&folder()?)? }),
        Some("delete" | "forget") => Ok(FolderCmd::Delete { archive: shelf_id(&folder()?)? }),
        Some(other) => Err(format!(
            "unknown folders subcommand '{other}' (expected list, new, open, tabs, say, ask, done, stop, keep, release, close, let-go, duplicate, split, color, shelf, restore, delete)"
        )),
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
        if let Some(d) = ScrollDir::from_word(&args[i]) {
            dir = d;
            i += 1;
            continue;
        }
        match args[i].as_str() {
            "--selector" | "-s" => {
                selector = Some(arg_at(args, i + 1, "--selector requires a CSS selector")?);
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
                url = Some(arg_at(args, i + 1, "--url requires a URL")?);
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
                selector = Some(arg_at(args, i + 1, "--selector requires a CSS selector")?);
                i += 2;
            }
            "--url" => {
                url = Some(arg_at(args, i + 1, "--url requires a URL")?);
                i += 2;
            }
            a if a.starts_with('-') => return Err(format!("unknown flag for text: {a}")),
            a => {
                if url.is_none() && looks_like_url(a) {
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
                out = Some(arg_at(args, i + 1, "-o requires an output path")?);
                i += 2;
            }
            "--full-page" | "--full" => {
                full_page = true;
                i += 1;
            }
            a if a.starts_with('-') => return Err(format!("unknown flag for screenshot: {a}")),
            a => {
                if url.is_none() && looks_like_url(a) {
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
        "--selector" | "-s" => Ok(WaitSpec::Selector { selector: arg_at(args, 1, "--selector requires a CSS selector")? }),
        "--text" | "-t" => Ok(WaitSpec::Text { text: arg_at(args, 1, "--text requires text")? }),
        "--url" | "-u" => Ok(WaitSpec::Url { contains: arg_at(args, 1, "--url requires a substring")? }),
        "--ms" => {
            let v = arg_at(args, 1, "--ms requires milliseconds")?;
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
        Some("get") => Ok(ConfigCmd::Get(arg_at(args, 1, "usage: lointain config get <key>")?)),
        Some("set") => {
            let usage = "usage: lointain config set <key> <value>";
            Ok(ConfigCmd::Set(arg_at(args, 1, usage)?, arg_at(args, 2, usage)?))
        }
        Some("reset") => Ok(ConfigCmd::Reset(args.get(1).cloned())),
        Some(other) => Err(format!("unknown config subcommand '{other}' (expected path, show, list, get, set, reset)")),
    }
}

fn parse_keys(args: &[String]) -> Result<KeysCmd, String> {
    match args.first().map(String::as_str) {
        None | Some("list") => Ok(KeysCmd::List),
        Some("path") => Ok(KeysCmd::Path),
        Some("get") => Ok(KeysCmd::Get(arg_at(args, 1, "usage: lointain keys get <command>")?)),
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
        Some("unbind") | Some("clear") => Ok(KeysCmd::Unbind(arg_at(args, 1, "usage: lointain keys unbind <command>")?)),
        Some("reset") => {
            let mut replace = false;
            let mut id: Option<String> = None;
            for a in &args[1..] {
                match a.as_str() {
                    "--replace" | "-f" | "--force" => replace = true,
                    s if s.starts_with('-') => return Err(format!("unknown flag for keys reset: {s}")),
                    s => {
                        if id.is_some() {
                            return Err("usage: lointain keys reset [command] [--replace]".into());
                        }
                        id = Some(s.to_string());
                    }
                }
            }
            Ok(KeysCmd::Reset { id, replace })
        }
        Some(other) => Err(format!("unknown keys subcommand '{other}' (expected path, list, get, set, unbind, reset)")),
    }
}

fn parse_theme(args: &[String]) -> Result<ThemeCmd, String> {
    match args.first().map(String::as_str) {
        None | Some("show") => Ok(ThemeCmd::Show),
        Some("transparency") | Some("glass") => Ok(ThemeCmd::Transparency(arg_at(args, 1, "usage: lointain theme transparency <none|low|medium|high>")?)),
        Some("scheme") | Some("pages") => Ok(ThemeCmd::Scheme(arg_at(args, 1, "usage: lointain theme scheme <system|light|dark>")?)),
        Some("space-color") | Some("color") | Some("colour") => Ok(ThemeCmd::SpaceColor(arg_at(
            args,
            1,
            "usage: lointain theme color <grey|blue|pink|green|sand|lilac|stone|#rrggbb|none>",
        )?)),
        Some(other) => Err(format!("unknown theme subcommand '{other}' (expected show, transparency, scheme, color)")),
    }
}

fn parse_extensions(args: &[String]) -> Result<ExtCmd, String> {
    match args.first().map(String::as_str) {
        None | Some("list") => Ok(ExtCmd::List),
        Some("add") => Ok(ExtCmd::Add(arg_at(args, 1, "usage: lointain extensions add <folder>")?)),
        Some("remove") | Some("rm") => Ok(ExtCmd::Remove(arg_at(args, 1, "usage: lointain extensions remove <folder>")?)),
        Some("pin") => Ok(ExtCmd::Pin(arg_at(args, 1, "usage: lointain extensions pin <id>")?)),
        Some("unpin") => Ok(ExtCmd::Unpin(arg_at(args, 1, "usage: lointain extensions unpin <id>")?)),
        Some(sub) => parse_extensions_live(sub, &args[1..]),
    }
}

/// The live subcommands: Settings → Extensions' controls, made by Chromium in the running app.
fn parse_extensions_live(sub: &str, args: &[String]) -> Result<ExtCmd, String> {
    let ext = |usage: &str| arg_at(args, 0, &format!("usage: lointain extensions {usage}"));
    let on_off = |i: usize, usage: &str| -> Result<bool, String> {
        match args.get(i).map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("on" | "true" | "yes" | "1") => Ok(true),
            Some("off" | "false" | "no" | "0") => Ok(false),
            _ => Err(format!("usage: lointain extensions {usage}")),
        }
    };
    let live = |ext: Option<String>, action: ExtAction| Ok(ExtCmd::Live { ext, action });
    match sub {
        "info" | "status" | "show" => live(args.first().cloned(), ExtAction::Info),
        "settings" | "manage" | "open-settings" => live(args.first().cloned(), ExtAction::Settings),
        "enable" | "on" => live(Some(ext("enable <id|name>")?), ExtAction::Enable(true)),
        "disable" | "off" => live(Some(ext("disable <id|name>")?), ExtAction::Enable(false)),
        "access" | "site-access" => {
            let usage = "access <id|name> <on-click|specific|all>";
            let id = ext(usage)?;
            let access = args.get(1).and_then(|a| crate::ext_manage::HostAccess::parse(a)).ok_or_else(|| format!("usage: lointain extensions {usage}"))?;
            live(Some(id), ExtAction::Access(access))
        }
        "allow" | "revoke" => {
            let usage = format!("{sub} <id|name> <site>");
            let id = ext(&usage)?;
            let site = arg_at(args, 1, &format!("usage: lointain extensions {usage}"))?;
            if crate::ext_manage::site_pattern(&site).is_none() {
                return Err(format!("'{site}' is not a web site (try example.com or *.example.com)"));
            }
            live(Some(id), if sub == "allow" { ExtAction::Allow(site) } else { ExtAction::Revoke(site) })
        }
        "private" | "incognito" => live(Some(ext("private <id|name> <on|off>")?), ExtAction::Private(on_off(1, "private <id|name> <on|off>")?)),
        "file-access" | "files" => live(Some(ext("file-access <id|name> <on|off>")?), ExtAction::FileAccess(on_off(1, "file-access <id|name> <on|off>")?)),
        "errors" => live(Some(ext("errors <id|name> <on|off>")?), ExtAction::Errors(on_off(1, "errors <id|name> <on|off>")?)),
        "clear-errors" => live(Some(ext("clear-errors <id|name>")?), ExtAction::ClearErrors),
        "reload" => live(Some(ext("reload <id|name>")?), ExtAction::Reload),
        "inspect" => live(Some(ext("inspect <id|name>")?), ExtAction::Inspect),
        "developer-mode" | "dev-mode" | "devmode" => live(None, ExtAction::DeveloperMode(on_off(0, "developer-mode <on|off>")?)),
        "update" => live(None, ExtAction::Update),
        "load" | "load-unpacked" => live(None, ExtAction::Load(arg_at(args, 0, "usage: lointain extensions load <folder>")?)),
        "shortcuts" | "commands" => live(args.first().cloned(), ExtAction::Shortcuts),
        "shortcut" => {
            let usage = "usage: lointain extensions shortcut <id|name> <command|popup> <keys|none>";
            let id = arg_at(args, 0, usage)?;
            let command = arg_at(args, 1, usage)?;
            let keys = arg_at(args, 2, usage)?;
            let keys = match keys.to_ascii_lowercase().as_str() {
                "none" | "clear" | "-" | "" => None,
                _ => {
                    if crate::ext_manage::parse_keybinding(&keys).is_none() {
                        return Err(format!("'{keys}' is not a shortcut Chromium takes: ⌘ or ⌃ (or ⌥ without them) and one key, like cmd+shift+y"));
                    }
                    Some(keys)
                }
            };
            live(Some(id), ExtAction::Shortcut { command, keys })
        }
        "shortcut-scope" => {
            let usage = "usage: lointain extensions shortcut-scope <id|name> <command|popup> <global|lointain>";
            let id = arg_at(args, 0, usage)?;
            let command = arg_at(args, 1, usage)?;
            let global = match args.get(2).map(|a| a.to_ascii_lowercase()).as_deref() {
                Some("global" | "everywhere" | "mac") => true,
                Some("lointain" | "browser" | "app" | "chrome" | "local") => false,
                _ => return Err(usage.to_string()),
            };
            live(Some(id), ExtAction::ShortcutScope { command, global })
        }
        "uninstall" => {
            let id = ext("uninstall <id|name> --yes")?;
            if !args.iter().any(|a| a == "--yes" || a == "-y") {
                let shown = if id.contains(' ') { format!("\"{id}\"") } else { id.clone() };
                return Err(format!("removing {id} needs your consent: run `lointain extensions uninstall {shown} --yes`"));
            }
            live(Some(id), ExtAction::Uninstall)
        }
        other => Err(format!(
            "unknown extensions subcommand '{other}' (expected list, add, remove, pin, unpin, info, settings, enable, disable, access, allow, revoke, private, file-access, errors, clear-errors, reload, inspect, developer-mode, update, load, shortcuts, shortcut, shortcut-scope, uninstall)"
        )),
    }
}

fn parse_session(args: &[String]) -> Result<SessionCmd, String> {
    match args.first().map(String::as_str) {
        None | Some("list") => Ok(SessionCmd::List),
        Some("stop") | Some("close") => Ok(SessionCmd::Stop(arg_at(args, 1, "usage: lointain session stop <name>")?)),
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
  spaces [cmd]         list | switch <name|id> | new <name> | delete <name|id> --yes | reset <name|id> --yes
  folders [cmd]        Yours, on any folder (as the bar and its menu):
                       list [--space NAME] | new <name> [--space NAME] [--kept]
                       keep | release | close | let-go | duplicate | split <folder>
                       color <folder> <space|name|#hex>   (<folder>: name in this space, or #id)
                       shelf | restore <shelf-id> | delete <shelf-id>   (folders let go of)
                       For an agent run, only its own folder and tabs:
                       new <name> --agent NAME [--space NAME]   prints the run's token
                       open <url> | tabs         with LOINTAIN_RUN_TOKEN=TOKEN (or --token)
                       say <step>                what the person sees you are doing
                       ask <question> [--yes LABEL] [--no LABEL] [--wait SECS]
                                                 waits for a click and prints yes or no; exits 1 if the run
                                                 ends first or --wait runs out (30 min by default, 24 h at
                                                 most). Question 100 characters at most, label 24. The answer
                                                 is to you only: Lointain enforces nothing from it
                       done [sentence] | stop [sentence]   hand back, with what you found
                       page commands (goto, click, ...) with --token TOKEN --tab ID of its tab
  action [id|--list]   Run a built-in command-bar action

FOR YOUR OWN AGENT:
  mcp                  The browser tools of one agent run, as an MCP server on stdin and stdout.
                       The run's token comes from LOINTAIN_RUN_TOKEN or --token-file PATH
                       (a private file), never --token. Tools: open, read, click, type, scroll,
                       screenshot, tabs, say, ask, finish. Start a run first: folders new --agent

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
  theme [cmd]          show | transparency <level> | scheme <mode> | color <name|hex|none>
  extensions [cmd]     list | add <folder> | remove <folder> | pin <id> | unpin <id>
                       Live, through Chromium (same as Settings → Extensions):
                       info [ext] | settings [ext] | enable <ext> | disable <ext>
                       access <ext> <on-click|specific|all> | allow <ext> <site> | revoke <ext> <site>
                       private <ext> <on|off> | file-access <ext> <on|off> | errors <ext> <on|off>
                       clear-errors <ext> | reload <ext> | inspect <ext> | developer-mode <on|off>
                       update | load <folder> | uninstall <ext> --yes (Chromium asks you)
                       shortcuts [ext] | shortcut <ext> <command|popup> <keys|none>
                       shortcut-scope <ext> <command|popup> <global|lointain>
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
    /// Resets a Space's logins and site data (a new, empty cookie jar; other Spaces keep theirs).
    SpaceSignOut { target: String },
    /// Forgets a kept jar (no Space uses it): recorded as let go, its folder goes at the next start.
    JarForget { jar: u64 },
    Action { id: String },
    /// Dev-only live poke step (`crates/app/src/poke.rs`), rejected in release builds and for agent tokens.
    Poke { step: String },
    SpaceColor { color: String },
    Folder { cmd: FolderCmd },
    /// An agent run's request: answered only when `token` is live and `req` stays inside the
    /// run's folder (its own folder steps, page steps on its tabs).
    AsAgent { token: RunToken, req: Box<IpcRequest> },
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
    // Extensions, through Chromium (Settings → Extensions' controls)
    Extension { ext: Option<String>, action: ExtAction },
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

impl IpcRequest {
    /// How long this request may wait for its answer beyond the usual: `folders ask`, and an
    /// agent's press that pays or sends, wait for a person, and ends early when the caller goes away.
    pub fn waits_for_a_person(&self) -> Option<std::time::Duration> {
        match self {
            IpcRequest::AsAgent { req, .. } => req.waits_for_a_person(),
            // Lointain may hold clicks, typing, or cross-origin opens until the person says yes;
            // any other is answered at once.
            IpcRequest::Click { .. }
            | IpcRequest::Type { .. }
            | IpcRequest::Goto { .. }
            | IpcRequest::Folder { cmd: FolderCmd::Open { .. } } => Some(std::time::Duration::from_secs(crate::agent_row::MAX_WAIT_SECS)),
            IpcRequest::Folder { cmd: FolderCmd::Ask { wait_secs, .. } } => Some(std::time::Duration::from_secs((*wait_secs).min(crate::agent_row::MAX_WAIT_SECS))),
            _ => None,
        }
    }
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
    /// What a field takes, where it is not plain text: `email`, `date`, `password`, ...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SnapshotResult {
    pub url: String,
    pub title: String,
    pub nodes: Vec<SnapshotNode>,
    /// Frames on the page, whose insides the snapshot does not reach.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub frames: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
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
        // One node is one line: the role and the address are the page's own words.
        let flat = |s: &str| s.replace(char::is_control, " ");
        let mut line = format!("{indent}{}", flat(&n.role));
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
            line.push_str(&format!(" -> {}", flat(h)));
        }
        if let Some(k) = &n.kind {
            line.push_str(&format!(" ({k})"));
        }
        if n.disabled {
            line.push_str(" (disabled)");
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

/// The most elements a snapshot lists.
pub const SNAPSHOT_CAP: usize = 3000;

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
    if (!style || style.display === 'none' || style.visibility === 'hidden' || style.visibility === 'collapse' || parseFloat(style.opacity) < 0.05 || style.contentVisibility === 'hidden') return false;
    if (style.display === 'contents') return true;
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0 && rect.height <= 0) return false;
    const clipped = style.overflow === 'hidden' || style.overflow === 'clip' || style.overflowX === 'hidden' || style.overflowY === 'hidden' || style.overflowX === 'clip' || style.overflowY === 'clip';
    if (clipped && ((rect.width <= 1 && rect.height <= 1) || rect.width === 0 || rect.height === 0)) return false;
    if (style.clip === 'rect(0px, 0px, 0px, 0px)' || style.clip === 'rect(1px, 1px, 1px, 1px)') return false;
    if (style.clipPath && /^(?:inset\((?:50|100)%|circle\(0(?:px)?\b|polygon\(0(?:px)? 0(?:px)?\))/.test(style.clipPath)) return false;
    const fixed = style.position === 'fixed';
    const docRight = fixed ? rect.right : rect.right + window.scrollX;
    const docBottom = fixed ? rect.bottom : rect.bottom + window.scrollY;
    if (docRight <= -10 || docBottom <= -10) return false;
    if (/^H[1-6]$/.test(el.tagName) && parseFloat(style.fontSize) < 1) return false;
    return true;
  }}

  // A checkbox or radio drawn by its label: the box itself is hidden, the label is not.
  function shownByLabel(el) {{
    return el.tagName === 'INPUT' && (el.type === 'checkbox' || el.type === 'radio') && [...(el.labels || [])].some(isVisible);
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

  function textOf(n) {{
    return n ? (n.innerText || n.textContent || '').replace(/\s+/g, ' ').trim() : '';
  }}

  // A label's words, without those of the fields inside it (a drop-down's options among them).
  function labelText(label) {{
    const copy = label.cloneNode(true);
    copy.querySelectorAll('input,select,textarea,button').forEach((x) => x.remove());
    return (copy.textContent || '').replace(/\s+/g, ' ').trim();
  }}

  // The words beside a radio or checkbox that nothing labels, up to the next field or line.
  function wordsBeside(el, forward) {{
    let out = '';
    for (let n = forward ? el.nextSibling : el.previousSibling; n && out.length < 80; n = forward ? n.nextSibling : n.previousSibling) {{
      if (n.nodeType === 1) {{
        if (n.matches('br,input,select,textarea,label,legend,div,p,ul,table,h1,h2,h3,h4,h5,h6,script,style') || n.querySelector('input,select,textarea')) break;
        if (!n.checkVisibility()) continue;
      }} else if (n.nodeType !== 3) continue;
      out = forward ? out + n.textContent : n.textContent + out;
    }}
    return out.replace(/\s+/g, ' ').trim().slice(0, 80);
  }}

  // The words after a box, only where its row of boxes reads that way: with words in front of the
  // first they name the option before, and then no guess is made. A field with no name is safer
  // than one with another's.
  function textAfter(el) {{
    // (A box directly in a component's shadow root has a parent node and no parent element.)
    const row = [...(el.parentNode?.children || [])].filter((c) => c.matches('input[type=checkbox], input[type=radio]'));
    return row.length && !wordsBeside(row[0], false) && wordsBeside(row[row.length - 1], true) ? wordsBeside(el, true) : '';
  }}

  function nameOf(el) {{
    const aria = el.getAttribute('aria-label');
    if (aria && aria.trim()) return aria.trim().slice(0, 120);
    const by = (el.getAttribute('aria-labelledby') || '').split(/\s+/).filter(Boolean);
    const named = by.map((id) => textOf(el.getRootNode().getElementById?.(id))).join(' ').trim();
    if (named) return named.slice(0, 120);
    const labelled = [...(el.labels || [])].map(labelText).join(' ').trim();
    if (labelled) return labelled.slice(0, 120);
    const ph = el.getAttribute('placeholder');
    const alt = el.getAttribute('alt');
    const title = el.getAttribute('title');
    if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT') {{
      if (['submit', 'button', 'reset'].includes(el.type)) return (el.value || title || el.type).trim().slice(0, 120);
      if (el.type === 'checkbox' || el.type === 'radio') return (title || textAfter(el) || (el.value !== 'on' && el.value) || el.getAttribute('name') || '').trim().slice(0, 120);
      return (ph || title || el.getAttribute('name') || '').trim().slice(0, 120);
    }}
    if (el.tagName === 'IMG') return (alt || title || '').trim().slice(0, 120);
    // A button or link drawn as a picture is named by the picture.
    const txt = textOf(el) || title || el.querySelector('img[alt]')?.getAttribute('alt') || el.querySelector('[aria-label]')?.getAttribute('aria-label') || el.querySelector('svg title')?.textContent || '';
    return txt.trim().slice(0, 120);
  }}

  // What a field takes, where that is not plain text.
  function kindOf(el) {{
    // A password is never read out: only whether there is one.
    if (el.type === 'password') return el.value ? 'password, filled' : 'password, empty';
    if (el.tagName === 'INPUT') return ['text', 'submit', 'button', 'reset', 'checkbox', 'radio'].includes(el.type) ? null : el.type;
    if (el.tagName === 'SELECT') return 'drop-down';
    return null;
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

  let frames = 0;
  function walk(el, depth) {{
    if (!el || el.nodeType !== 1 || nodes.length >= {SNAPSHOT_CAP}) return;
    const tag = el.tagName;
    if (tag === 'SCRIPT' || tag === 'STYLE' || tag === 'NOSCRIPT' || tag === 'TEMPLATE') return;
    if (!isVisible(el) && !shownByLabel(el)) return;
    if (tag === 'IFRAME' || tag === 'FRAME') frames++;
    const role = roleOf(el);
    const inter = isInteractive(el, role);
    const sem = SEMANTIC_TAGS.has(tag) && ['H1','H2','H3','H4','H5','H6','IMG','DIALOG'].includes(tag);
    let nextDepth = depth;
    if (inter || (!interactiveOnly && sem)) {{
      // One element a page built oddly goes without a name; the page is still read.
      let name = '';
      try {{ name = nameOf(el); }} catch (_) {{}}
      if (inter || name) {{
        const refId = inter ? ('e' + (nextId++)) : null;
        if (refId) {{
          refs[refId] = el;
          el.setAttribute('data-lointain-ref', refId);
        }}
        let val = null;
        if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT') {{
          const t = (el.getAttribute('type') || '').toLowerCase();
          val = t === 'checkbox' || t === 'radio' ? String(!!el.checked) : t === 'password' ? null : String(el.value ?? '');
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
          depth,
          kind: kindOf(el),
          disabled: !!el.disabled || el.getAttribute('aria-disabled') === 'true'
        }});
        nextDepth = depth + 1;
      }}
    }}
    // A web component keeps its own parts in an open shadow root.
    for (const child of [...(el.shadowRoot ? el.shadowRoot.children : []), ...el.children]) {{
      walk(child, nextDepth);
    }}
  }}

  if (document.body) walk(document.body, 0);
  window.__lointainRefs = refs;
  return {{ url: location.href, title: document.title || '', nodes, frames }};
}})()"#
    )
}

/// `value` as a JS string literal (`""` if it cannot be encoded).
fn js_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into())
}

/// Wraps `body` in a JS function that first finds an `@e1` ref or CSS selector and scrolls it
/// into view, returning `{ ok: false, error }` when nothing matches.
fn target_js(target: &str, body: &str) -> String {
    let target_json = js_string(target);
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
{body}
}})()"#
    )
}

/// What a click or a look at `el` is about, for the scripts below.
const BOX_JS: &str = r#"  // Itself, or, for a label and the words in one, the field the label is for. A field, button or
  // link inside a label is its own.
  const near = el.closest('input,select,textarea,option,a,button,label,[role]:not([role=img],[role=presentation],[role=none]),[tabindex]');
  const own = el.isContentEditable || (!!near && near.tagName !== 'LABEL');
  const box = own ? el : el.closest('label')?.control || el;
"#;

/// Resolves an `@e1` ref or CSS selector in JS, scrolls it into view, and returns its viewport center.
pub fn resolve_target_js(target: &str) -> String {
    target_js(target, &[BOX_JS, CLICK_JS].concat())
}

/// What pressing an element would do, before an agent does it ([`crate::agent_risk::Target`]).
/// `submit`: Return in a field, which presses its form's own button.
pub fn weigh_target_js(target: &str, submit: bool) -> String {
    target_js(target, &WEIGH_JS.replace("SUBMIT", if submit { "true" } else { "false" }))
}

const WEIGH_JS: &str = r#"  const near = el.closest('button,a,input,summary,label,[role=button],[role=link],[role=menuitem],[onclick]') || el;
  const named = near.tagName === 'LABEL' && near.control ? near.control : near;
  const form = named.form || el.form || named.closest('form');
  const kinds = 'button:not([type]),button[type=submit],input[type=submit],input[type=image]';
  const sends = !!form && named.matches(kinds);
  const button = SUBMIT && form ? form.querySelector(kinds) : SUBMIT ? null : named;
  const says = (n) => {
    if (!n) return '';
    const by = (n.getAttribute('aria-labelledby') || '').split(/\s+/).map((id) => id && document.getElementById(id)?.innerText).filter(Boolean).join(' ');
    const own = ['submit', 'button', 'reset', 'image'].includes(n.type) ? n.value || n.alt : '';
    return (n.getAttribute('aria-label') || by || n.innerText || own || n.title || n.querySelector('img[alt]')?.alt || n.querySelector('svg title')?.textContent || '').trim().replace(/\s+/g, ' ').slice(0, 200);
  };
  const rawHref = named.tagName === 'A' ? (named.href || named.getAttribute('href') || '').trim() : '';
  let resolvedHref = '';
  if (rawHref && /^https?:\/\//i.test(rawHref)) {
    try { resolvedHref = new URL(rawHref, location.href).href; } catch (_) {}
  }
  const card = '[autocomplete^="cc-"],input[name*="cardnumber" i],input[name*="card-number" i],input[name*="card_number" i],input[name*="cvc" i],input[name*="cvv" i]';
  const quest = (n) => !!n && (n.type === 'search' || n.getAttribute('role') === 'searchbox' || !!n.closest('[role=search],search') || /^(q|query|search|s)$/i.test(n.name || ''));
  const text = 'textarea,[contenteditable]:not([contenteditable=false]),[role=textbox]';
  const box = (n) => !!n && (n.matches(text) || n.isContentEditable) && !quest(n);
  const line = (n) => n.tagName === 'INPUT' && ['text', 'email', 'tel', 'url', 'number'].includes(n.type) && !quest(n);
  const holds = (n) => !!(n.value ?? n.innerText ?? '').trim();
  // A button with no words is a chat's paper plane when it is beside a box that is written in.
  const plane = () => {
    if (says(named) || !named.matches('button,[role=button],input[type=submit],input[type=image]')) return false;
    if (sends && [...form.elements].some((n) => box(n) || line(n))) return true;
    for (let n = form || named.parentElement, up = 0; n && n !== document.body && up < 5; n = n.parentElement, up++) {
      if ([...n.querySelectorAll(text)].some((b) => box(b) && holds(b))) return true;
    }
    return false;
  };
  const price = /(?:[£$€¥₹]|CHF|USD|EUR|GBP)\s?\d[\d.,]*|\d[\d.,]*(?:\s\d{3})*\s?(?:[£€¥₹]|CHF|USD|EUR|GBP|kr\b|zł)/g;
  const few = (list) => [...new Set((list || []).map((p) => p.replace(/\s+/g, ' ').replace(/[.,]$/, '')))].slice(0, 6);
  // The amounts in the nearest part of the page that has any, and what the page calls a total.
  let prices = [];
  for (let n = button || el; n && n !== document.body && !prices.length; n = n.parentElement) prices = few(n.innerText?.match(price));
  const due = /(?:total|amount|due|to pay|you pay|montant|à payer|summe|gesamt|betrag|importe|a pagar|totale|da pagare)[^\d£$€¥₹]{0,40}?((?:[£$€¥₹]|CHF|USD|EUR|GBP)\s?\d[\d.,]*|\d[\d.,]*(?:\s\d{3})*\s?(?:[£€¥₹]|CHF|USD|EUR|GBP|kr\b|zł))/gi;
  const totals = few([...(document.body?.innerText || '').matchAll(due)].map((m) => m[1]));
  return {
    ok: true,
    words: says(button),
    prices,
    totals,
    link: !SUBMIT && !!resolvedHref,
    href: !SUBMIT ? resolvedHref : '',
    card: (SUBMIT || sends) && !!form && [...form.querySelectorAll(card)].some((n) => n.type !== 'hidden'),
    // Its own button or field, not one that shares a form with a search.
    search: SUBMIT ? quest(el) : !!named.closest('[role=search],search') || (sends && !!form && [...form.elements].filter((n) => n.matches('input:not([type=hidden]):not([type=submit]):not([type=button]),textarea')).every(quest) && [...form.elements].some(quest)),
    // Whatever button its form has: a script of the page's sends it on Return.
    message: SUBMIT ? box(el) || (!says(button) && !quest(el) && el.tagName === 'INPUT') : plane(),
  };"#;

const CLICK_JS: &str = r#"  if (el.disabled || box.disabled) return { ok: false, error: 'that element is disabled: a click does nothing' };
  // The nearest `selector` at or above `n`, out through slots and components' shadow roots.
  const up = (n, selector) => {
    for (; n; n = n.assignedSlot || n.parentNode || n.host) if (n.nodeType === 1 && n.matches(selector)) return n;
    return null;
  };
  // What a click at a point reaches, inside components too.
  const deep = (x, y) => {
    let n = document.elementFromPoint(x, y);
    for (let inner; (inner = n?.shadowRoot?.elementFromPoint(x, y)) && inner !== n; ) n = inner;
    return n;
  };
  // A mouse click on a drop-down, or on what opens a file or colour panel, opens a menu or a
  // dialog of the Mac's own: nothing here can use it, and a tab on screen answers nothing until it
  // is closed. So such a click is never sent.
  const opens = (f) => {
    if (f?.tagName === 'SELECT' && !f.multiple && f.size <= 1 && f.checkVisibility() && f.getBoundingClientRect().width > 1) return 'that is a drop-down: nothing here can choose from it';
    if (f?.tagName === 'INPUT' && (f.type === 'file' || f.type === 'color')) return 'that opens a dialog of the Mac, which nothing here can use';
    return null;
  };
  // What would open from a click on `n`: it is, or is in, such a field, or the words of a label for
  // one. A button, link or widget of the page's own inside a label is only itself.
  const part = 'input,select,textarea,option,a[href],button,label,[role],[tabindex]';
  const refused = (n) => {
    const near = n && up(n, part);
    // Only a button, link or field stops a label's click: a role or tabindex does not.
    const holder = n && up(n, 'input,select,textarea,a[href],button,label');
    if (holder?.tagName === 'LABEL' && holder.control?.tagName === 'INPUT' && opens(holder.control)) return opens(holder.control);
    return near ? opens(near.tagName === 'LABEL' ? near.control : up(near, 'input,select')) : null;
  };
  if (refused(el)) return { ok: false, error: refused(el) };
  const ticks = box.type === 'checkbox' || box.type === 'radio' || ['checkbox', 'radio', 'switch'].includes(box.getAttribute('role'));
  const was = ticks ? box.checked ?? box.getAttribute('aria-checked') === 'true' : null;
  // A checkbox or radio drawn by its label is not there to click: its label is looked at.
  const shown = (n) => n.checkVisibility({ checkVisibilityCSS: true, checkOpacity: true }) && n.getBoundingClientRect().width > 0;
  let aim = el;
  if ((el.type === 'checkbox' || el.type === 'radio') && !shown(el)) {
    aim = [...(el.labels || [])].find(shown) || el;
    aim.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
  }
  // A click lands on whatever is on top at that point, which may be something else. An element
  // can have several boxes (a link over two lines, one broken before its words), and the middle
  // of the whole may be on none of them: the first box where the click would reach it is used.
  const boxes = [...aim.getClientRects()].filter((b) => b.width > 0 && b.height > 0);
  const whole = aim.getBoundingClientRect();
  // (What a closed section holds has boxes, and is still not there to click.)
  if (!aim.checkVisibility({ checkVisibilityCSS: true }) || (!boxes.length && !(whole.width > 0 && whole.height > 0))) return { ok: false, error: 'that element is hidden: it takes no room on the page (open the menu or section it is in)' };
  // A click on anything of the same button or link does what a click on this would.
  const acts = (n) => n.closest('a[href],button,label,summary,[role=button],[role=link],[role=checkbox],[role=radio],[role=switch],[role=tab],[role=menuitem]');
  let x, y, hit = null, over = null;
  for (const b of boxes.length ? boxes : [whole]) {
    x = b.left + b.width / 2, y = b.top + b.height / 2;
    hit = aim.getRootNode().elementFromPoint(x, y);
    const label = hit && hit.closest('label');
    over = hit && (hit === aim || aim.contains(hit) || (!!label && (label.control === aim || label.contains(aim))) || (!!acts(aim) && acts(aim) === acts(hit))) ? null : hit || aim;
    if (!over) break;
  }
  if (over) return { ok: false, error: 'something else is on top of that element (a ' + over.tagName.toLowerCase() + '): close it or click it first' };
  const reached = deep(x, y);
  if (refused(reached)) return { ok: false, error: refused(reached) };
  // The page's own `click()` does just what an element is for: no link in the middle of its words,
  // no field beside them, no menu. It is used where a mouse would not do only that.
  const inside = hit && hit.closest('a,button,input,select,textarea,[role=button],[role=link],[role=combobox]');
  const elsewhere = !!inside && inside !== box && inside !== aim && aim.contains(inside) && !['checkbox', 'radio'].includes(inside.type);
  const label = up(el, 'label');
  const inMenuLabel = !!label && !!opens(label.control) && up(el, part) !== label;
  const target = ticks ? box : el;
  const done = ((ticks && elsewhere) || inMenuLabel) && typeof target.click === 'function';
  if (done) target.click();
  return {
    ok: true,
    x,
    y,
    done,
    ticks,
    was,
    // A page's own mark, which it may or may not mean: the click is sent, and this is said.
    marked: el.getAttribute('aria-disabled') === 'true',
    tag: el.tagName.toLowerCase(),
    // Never a field's value: it may be a password. Only a button's, which is its words.
    text: (el.innerText || (['submit', 'button', 'reset'].includes(el.type) ? el.value : '') || '').trim().slice(0, 80)
  };"#;

/// Focuses an `@e1` ref or CSS selector, optionally clearing its value.
pub fn focus_target_js(target: &str, clear: bool) -> String {
    target_js(
        target,
        &format!(
            r#"  if (el.disabled || el.readOnly) return {{ ok: false, error: 'that field is read-only or disabled' }};
  el.focus();
  // Text goes to whatever field has the focus: if that is not this element or one inside it,
  // the words would land somewhere else.
  let focused = document.activeElement;
  while (focused && focused.shadowRoot && focused.shadowRoot.activeElement) focused = focused.shadowRoot.activeElement;
  let at = focused;
  while (at && at !== el) at = at.parentNode || at.host;
  const takesText = focused && (focused.isContentEditable || focused.tagName === 'TEXTAREA' || (focused.tagName === 'INPUT' && !['checkbox', 'radio', 'button', 'submit', 'reset', 'file', 'range', 'color', 'image', 'hidden'].includes(focused.type)));
  if (!at || !takesText) return {{ ok: false, error: el.tagName === 'SELECT' ? 'that is a drop-down: nothing here can choose from it' : 'that is not a field: it cannot be typed in' }};
  if ({clear} && 'value' in el) {{
    el.value = '';
    el.dispatchEvent(new Event('input', {{ bubbles: true }}));
  }}
  // An editable box has no value to empty: its words are selected, and the typing replaces them.
  if ({clear} && !('value' in el) && focused.isContentEditable) document.getSelection().selectAllChildren(focused);
  const r = el.getBoundingClientRect();
  return {{ ok: true, x: r.left + r.width / 2, y: r.top + r.height / 2, tag: el.tagName.toLowerCase() }};"#
        ),
    )
}

/// What the field or box at `target` holds now, asked after a click or typing: an input's value
/// (not a password's), an editable box's words, whether a checkbox or radio is ticked.
pub fn state_js(target: &str) -> String {
    let body = r#"  return {
    ok: true,
    value: box.isContentEditable ? box.innerText.trim() : box.type === 'password' ? null : 'value' in box ? String(box.value) : null,
    checked: box.type === 'checkbox' || box.type === 'radio' ? box.checked : box.getAttribute('aria-checked') === 'true'
  };"#;
    target_js(target, &[BOX_JS, body].concat())
}

/// Shared JS visibility-aware text walker for `text_js`. Strips visually hidden DOM text
/// (`opacity: 0`, `font-size: 0`, tiny clipped `.sr-only` boxes, off-screen elements,
/// `text-indent: -9999px`, transparent or same-color-as-background text) while preserving open
/// shadow roots, `display: contents`, and block newlines.
const VISIBLE_TEXT_WALK_JS: &str = r#"  const SKIP_TAGS = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'HEAD']);
  const BLOCK_DISPLAY = new Set(['block', 'flex', 'grid', 'table', 'table-row', 'table-caption', 'list-item', 'flow-root']);
  const parseRgba = (s) => {
    const m = s && s.match(/rgba?\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)(?:[,/\s]+([\d.]+))?\s*\)/);
    return m ? [+m[1], +m[2], +m[3], m[4] === undefined ? 1 : +m[4]] : null;
  };
  const bgOf = (el) => {
    const layers = [];
    for (let n = el; n; n = n.parentElement || n.getRootNode().host) {
      const st = getComputedStyle(n);
      if (st.backgroundImage && st.backgroundImage !== 'none') return null;
      const c = parseRgba(st.backgroundColor);
      if (c && c[3] > 0) {
        layers.push(c);
        if (c[3] >= 0.99) break;
      }
    }
    let r = 255, g = 255, b = 255;
    for (let i = layers.length - 1; i >= 0; i--) {
      const [lr, lg, lb, la] = layers[i];
      r = lr * la + r * (1 - la);
      g = lg * la + g * (1 - la);
      b = lb * la + b * (1 - la);
    }
    return [r, g, b];
  };
  const subtreeHidden = (el, st) => {
    if (st.display === 'none' || parseFloat(st.opacity) < 0.05 || st.contentVisibility === 'hidden') return true;
    if (st.display === 'contents') return false;
    if (el.checkVisibility && !el.checkVisibility({ checkVisibilityCSS: false, checkOpacity: true })) return true;
    const r = el.getBoundingClientRect();
    const clipped = st.overflow === 'hidden' || st.overflow === 'clip' || st.overflowX === 'hidden' || st.overflowY === 'hidden' || st.overflowX === 'clip' || st.overflowY === 'clip';
    if (clipped && ((r.width <= 1 && r.height <= 1) || r.width === 0 || r.height === 0)) return true;
    if (st.clip === 'rect(0px, 0px, 0px, 0px)' || st.clip === 'rect(1px, 1px, 1px, 1px)') return true;
    if (st.clipPath && /^(?:inset\((?:50|100)%|circle\(0(?:px)?\b|polygon\(0(?:px)? 0(?:px)?\))/.test(st.clipPath)) return true;
    const fixed = st.position === 'fixed';
    const docRight = fixed ? r.right : r.right + window.scrollX;
    const docBottom = fixed ? r.bottom : r.bottom + window.scrollY;
    if ((r.width > 0 || r.height > 0) && (docRight <= -10 || docBottom <= -10)) return true;
    return false;
  };
  const textHidden = (el, st) => {
    if (st.visibility === 'hidden' || st.visibility === 'collapse') return true;
    if (parseFloat(st.fontSize) < 1) return true;
    if (parseFloat(st.textIndent) < -500) return true;
    const clipText = st.backgroundClip === 'text' || st.webkitBackgroundClip === 'text';
    if (!clipText) {
      const fg = parseRgba(st.webkitTextFillColor || st.color) || parseRgba(st.color);
      if (fg) {
        if (fg[3] < 0.05) return true;
        if (st.textShadow === 'none') {
          const bg = bgOf(el);
          if (bg) {
            const a = fg[3];
            const er = fg[0] * a + bg[0] * (1 - a);
            const eg = fg[1] * a + bg[1] * (1 - a);
            const eb = fg[2] * a + bg[2] * (1 - a);
            if (Math.max(Math.abs(er - bg[0]), Math.abs(eg - bg[1]), Math.abs(eb - bg[2])) < 12) return true;
          }
        }
      }
    }
    return false;
  };
  const chunks = [];
  const walk = (node, hostEl, hostSt) => {
    if (!node) return;
    if (node.nodeType === 3) {
      const s = node.nodeValue;
      if (!s || !s.trim()) {
        if (s && s.length && chunks.length && !chunks[chunks.length - 1].endsWith('\n') && !chunks[chunks.length - 1].endsWith(' ')) chunks.push(' ');
        return;
      }
      if (hostEl && hostSt && textHidden(hostEl, hostSt)) return;
      chunks.push(s.replace(/\s+/g, ' '));
      return;
    }
    if (node.nodeType !== 1) return;
    const tag = node.tagName;
    if (SKIP_TAGS.has(tag)) return;
    if (tag === 'BR') { chunks.push('\n'); return; }
    const st = getComputedStyle(node);
    if (subtreeHidden(node, st)) return;
    const block = BLOCK_DISPLAY.has(st.display);
    if (block && chunks.length && !chunks[chunks.length - 1].endsWith('\n')) chunks.push('\n');
    const kids = tag === 'SLOT' ? node.assignedNodes({ flatten: true }) : (node.shadowRoot ? node.shadowRoot.childNodes : node.childNodes);
    for (const child of kids) walk(child, node, st);
    if (block && chunks.length && !chunks[chunks.length - 1].endsWith('\n')) chunks.push('\n');
    else if (tag === 'TD' || tag === 'TH') chunks.push(' ');
  };
  const extract = (root) => {
    if (!root) return '';
    walk(root, root, getComputedStyle(root));
    return chunks.join('').replace(/[ \t]+\n/g, '\n').replace(/\n[ \t]+/g, '\n').replace(/\n{3,}/g, '\n\n').trim();
  };"#;

/// Extracts visually rendered text from the document body or a CSS selector, filtering out
/// CSS-hidden text (opacity 0, font-size 0, clipped, off-screen, same-color-as-background).
pub fn text_js(selector: Option<&str>) -> String {
    match selector {
        Some(sel) => {
            let sel_json = js_string(sel);
            format!(
                "(() => {{\n  const el = document.querySelector({sel_json});\n  if (!el) return {{ ok: false, error: 'selector not found: ' + {sel_json} }};\n{VISIBLE_TEXT_WALK_JS}\n  return {{ ok: true, text: extract(el) }};\n}})()"
            )
        }
        None => format!(
            "(() => {{\n{VISIBLE_TEXT_WALK_JS}\n  return {{ ok: true, text: extract(document.body) }};\n}})()"
        ),
    }
}

/// Scrolls the page or a specific container and returns the resulting scroll position.
pub fn scroll_js(dir: &ScrollDir, amount: i32, selector: Option<&str>) -> String {
    let sel_json = match selector {
        Some(s) => serde_json::to_string(s).unwrap_or_else(|_| "null".into()),
        None => "null".into(),
    };
    let dir_str = dir.word();
    format!(
        r#"(() => {{
  const sel = {sel_json};
  const el = sel ? document.querySelector(sel) : null;
  if (sel && !el) return {{ ok: false, error: 'selector not found: ' + sel }};
  const dir = "{dir_str}";
  // A window with next to nothing to scroll (mail, chat, documents), or at its end: the largest
  // part of the page that does, instead.
  const doc = document.documentElement;
  const range = doc.scrollHeight - window.innerHeight;
  let part = el;
  if (!part && dir !== "left" && dir !== "right" && (range <= 64 || (dir === "down" && window.scrollY >= range - 1))) {{
    let largest = 0;
    const seen = (e) => e.checkVisibility({{ checkVisibilityCSS: true, checkOpacity: true }});
    // A popup that is open comes before the page behind it.
    const popups = [...document.querySelectorAll('dialog[open],[role=dialog],[role=alertdialog],[aria-modal=true]')].filter(seen);
    for (const e of [...popups.flatMap((p) => [p, ...p.querySelectorAll('*')]), null, ...document.querySelectorAll('*')]) {{
      // (`null` ends the popups: one of theirs, if any, is the one.)
      if (!e) {{ if (part) break; continue; }}
      if (e.scrollHeight <= e.clientHeight + 1 || !['auto', 'scroll'].includes(getComputedStyle(e).overflowY)) continue;
      const r = e.getBoundingClientRect();
      const left = Math.max(r.left, 0), right = Math.min(r.right, innerWidth), top = Math.max(r.top, 0), bottom = Math.min(r.bottom, innerHeight);
      const area = Math.max(0, right - left) * Math.max(0, bottom - top);
      if (area <= largest || !e.checkVisibility({{ checkVisibilityCSS: true, checkOpacity: true }})) continue;
      // Only one a person could scroll: shown, and reached at some point of it, whatever lies
      // over its middle (a banner, a floating button).
      const reached = [[0.5, 0.5], [0.1, 0.1], [0.9, 0.1], [0.1, 0.9], [0.9, 0.9], [0.5, 0.1], [0.5, 0.9]].some(([fx, fy]) => {{
        const hit = document.elementFromPoint(left + (right - left) * fx, top + (bottom - top) * fy);
        return !!hit && e.contains(hit);
      }});
      if (reached) {{ largest = area; part = e; }}
    }}
  }}
  const target = part || window;
  const maxY = part ? part.scrollHeight : doc.scrollHeight;
  const viewH = part ? part.clientHeight : window.innerHeight;
  // A list built from the bottom up (a chat) counts its scroll from the end, downwards from 0.
  const reverse = !!part && getComputedStyle(part).flexDirection === 'column-reverse';
  const end = maxY - viewH;
  const amt = {amount};
  // At once, whatever the page asks: a smooth scroll has not moved yet when it is read back.
  // The window moves with a panel, so what little it has to give is not out of reach.
  const also = part && !el ? [window] : [];
  const by = (left, top) => [...also, target].forEach((t) => t.scrollBy({{ left, top, behavior: "instant" }}));
  if (dir === "down") by(0, amt);
  else if (dir === "up") by(0, -amt);
  else if (dir === "left") by(-amt, 0);
  else if (dir === "right") by(amt, 0);
  else if (dir === "top") {{
    also.forEach((t) => t.scrollTo({{ left: 0, top: 0, behavior: "instant" }}));
    target.scrollTo({{ left: 0, top: reverse ? -end : 0, behavior: "instant" }});
  }} else if (dir === "bottom") {{
    also.forEach((t) => t.scrollTo({{ left: 0, top: doc.scrollHeight, behavior: "instant" }}));
    target.scrollTo({{ left: 0, top: reverse ? 0 : maxY, behavior: "instant" }});
  }}
  const x = part ? part.scrollLeft : window.scrollX;
  const y = part ? part.scrollTop + (reverse ? end : 0) : window.scrollY;
  return {{ ok: true, x, y, maxY, viewH, panel: !!part && !el }};
}})()"#
    )
}

/// Evaluates whether a `WaitSpec` condition is currently satisfied.
pub fn wait_condition_js(spec: &WaitSpec) -> String {
    match spec {
        WaitSpec::Selector { selector } => {
            let s = js_string(selector);
            format!("Boolean(document.querySelector({s}))")
        }
        WaitSpec::Text { text } => {
            let t = js_string(text);
            format!("Boolean(document.body && document.body.innerText && document.body.innerText.includes({t}))")
        }
        WaitSpec::Url { contains } => {
            let u = js_string(contains);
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

    /// The CLI reaches every control of Settings → Extensions (settings parity), and removing
    /// asks for consent there as Settings does.
    #[test]
    fn extension_subcommands_reach_every_settings_control() {
        use crate::ext_manage::HostAccess;
        let live = |args: &[&str]| match parse_args(&s(args)).map(|p| p.cmd) {
            Ok(Cmd::Extensions(ExtCmd::Live { ext, action })) => Ok((ext, action)),
            Ok(other) => Err(format!("{other:?}")),
            Err(e) => Err(e),
        };
        let ub = Some("uBlock Origin".to_string());
        assert_eq!(live(&["extensions", "info"]), Ok((None, ExtAction::Info)));
        assert_eq!(live(&["ext", "settings", "uBlock Origin"]), Ok((ub.clone(), ExtAction::Settings)));
        assert_eq!(live(&["ext", "disable", "uBlock Origin"]), Ok((ub.clone(), ExtAction::Enable(false))));
        assert_eq!(live(&["ext", "enable", "uBlock Origin"]), Ok((ub.clone(), ExtAction::Enable(true))));
        assert_eq!(live(&["ext", "access", "uBlock Origin", "on-click"]), Ok((ub.clone(), ExtAction::Access(HostAccess::OnClick))));
        assert_eq!(live(&["ext", "access", "uBlock Origin", "all"]), Ok((ub.clone(), ExtAction::Access(HostAccess::OnAllSites))));
        assert_eq!(live(&["ext", "allow", "uBlock Origin", "example.com"]), Ok((ub.clone(), ExtAction::Allow("example.com".into()))));
        assert_eq!(live(&["ext", "revoke", "uBlock Origin", "example.com"]), Ok((ub.clone(), ExtAction::Revoke("example.com".into()))));
        assert_eq!(live(&["ext", "private", "uBlock Origin", "on"]), Ok((ub.clone(), ExtAction::Private(true))));
        assert_eq!(live(&["ext", "file-access", "uBlock Origin", "off"]), Ok((ub.clone(), ExtAction::FileAccess(false))));
        assert_eq!(live(&["ext", "errors", "uBlock Origin", "on"]), Ok((ub.clone(), ExtAction::Errors(true))));
        assert_eq!(live(&["ext", "clear-errors", "uBlock Origin"]), Ok((ub.clone(), ExtAction::ClearErrors)));
        assert_eq!(live(&["ext", "reload", "uBlock Origin"]), Ok((ub.clone(), ExtAction::Reload)));
        assert_eq!(live(&["ext", "inspect", "uBlock Origin"]), Ok((ub.clone(), ExtAction::Inspect)));
        assert_eq!(live(&["ext", "developer-mode", "on"]), Ok((None, ExtAction::DeveloperMode(true))));
        assert_eq!(live(&["ext", "update"]), Ok((None, ExtAction::Update)));
        assert_eq!(live(&["ext", "load", "/tmp/my-ext"]), Ok((None, ExtAction::Load("/tmp/my-ext".into()))));
        assert_eq!(live(&["ext", "shortcuts"]), Ok((None, ExtAction::Shortcuts)));
        assert_eq!(
            live(&["ext", "shortcut", "uBlock Origin", "popup", "cmd+shift+u"]),
            Ok((ub.clone(), ExtAction::Shortcut { command: "popup".into(), keys: Some("cmd+shift+u".into()) }))
        );
        assert_eq!(live(&["ext", "shortcut", "uBlock Origin", "popup", "none"]), Ok((ub.clone(), ExtAction::Shortcut { command: "popup".into(), keys: None })));
        assert!(live(&["ext", "shortcut", "uBlock Origin", "popup", "shift+u"]).unwrap_err().contains("not a shortcut"));
        assert_eq!(
            live(&["ext", "shortcut-scope", "uBlock Origin", "popup", "global"]),
            Ok((ub.clone(), ExtAction::ShortcutScope { command: "popup".into(), global: true }))
        );
        assert_eq!(live(&["ext", "uninstall", "uBlock Origin", "--yes"]), Ok((ub.clone(), ExtAction::Uninstall)));
        // Consent, and the checks Settings makes before Chromium sees anything.
        assert!(live(&["ext", "uninstall", "uBlock Origin"]).unwrap_err().contains("--yes"));
        assert!(live(&["ext", "access", "uBlock Origin", "sometimes"]).is_err());
        assert!(live(&["ext", "allow", "uBlock Origin", "file:///etc"]).is_err());
        assert!(live(&["ext", "private", "uBlock Origin"]).is_err());
        assert!(live(&["ext", "frobnicate"]).is_err());
        // The config-only commands stay as they were.
        assert_eq!(parse_args(&s(&["ext", "add", "/tmp/x"])).unwrap().cmd, Cmd::Extensions(ExtCmd::Add("/tmp/x".into())));
    }

    #[test]
    fn cli_invocation_filters_gui_and_internal_flags() {
        assert!(!is_cli_invocation(&[]));
        assert!(!is_cli_invocation(&s(&["-psn_0_12345"])));
        assert!(!is_cli_invocation(&s(&["--snap", "out.png"])));
        assert!(!is_cli_invocation(&s(&["--check-trace", "a.jsonl"])));
        assert!(!is_cli_invocation(&s(&["--check-ext-api"])));
        assert!(!is_cli_invocation(&s(&["--type=renderer"])));
        assert!(is_cli_invocation(&s(&["tabs"])));
        assert!(is_cli_invocation(&s(&["--json", "status"])));
        assert!(is_cli_invocation(&s(&["--headless", "snapshot", "https://example.com"])));
    }

    #[test]
    fn the_released_app_runs_only_its_own_agents_tools() {
        let mcp = parse_args(&s(&["mcp", "--token-file", "/tmp/t"])).unwrap().cmd;
        assert!(runs(&mcp, false) && runs(&mcp, true));
        for args in [&["status"][..], &["--help"], &["mcp", "--help"], &["folders", "new", "x", "--agent", "claude"], &["install-cli"], &["--headless", "text", "https://example.com"]] {
            let cmd = parse_args(&s(args)).unwrap().cmd;
            assert!(!runs(&cmd, false), "{args:?}");
            assert!(runs(&cmd, true), "{args:?}");
        }
        let tabs = || IpcRequest::Folder { cmd: FolderCmd::Tabs };
        let agents = IpcRequest::AsAgent { token: "t".into(), req: Box::new(tabs()) };
        assert!(answers(&agents, false) && answers(&agents, true));
        for req in [IpcRequest::Status, IpcRequest::Shutdown, tabs()] {
            assert!(!answers(&req, false), "{req:?}");
            assert!(answers(&req, true), "{req:?}");
        }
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
            frames: 0,
            nodes: vec![
                SnapshotNode { ref_id: None, role: "heading".into(), name: "Example Domain".into(), value: None, href: None, tag: "h1".into(), interactive: false, depth: 0, kind: None, disabled: false },
                SnapshotNode { ref_id: Some("e1".into()), role: "link".into(), name: "More info".into(), value: None, href: Some("https://iana.org".into()), tag: "a".into(), interactive: true, depth: 1, kind: None, disabled: false },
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
            Cmd::Keys(KeysCmd::Reset { id: Some("sidebar.toggle".into()), replace: false })
        );
        assert_eq!(
            parse_args(&s(&["keys", "reset", "sidebar.toggle", "--replace"])).unwrap().cmd,
            Cmd::Keys(KeysCmd::Reset { id: Some("sidebar.toggle".into()), replace: true })
        );
        assert_eq!(
            parse_args(&s(&["keys", "reset"])).unwrap().cmd,
            Cmd::Keys(KeysCmd::Reset { id: None, replace: false })
        );
        assert!(parse_args(&s(&["keys", "set", "sidebar.toggle"])).is_err());
    }

    #[test]
    fn folders_parse_for_agents_and_people() {
        let p = |a: &[&str]| parse_args(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>()).map(|p| p.cmd);
        assert_eq!(p(&["folders"]), Ok(Cmd::Folders(FolderCmd::List { space: None })));
        assert_eq!(p(&["folders", "list", "--space", "Work"]), Ok(Cmd::Folders(FolderCmd::List { space: Some("Work".into()) })));
        assert_eq!(
            p(&["folders", "new", "Flights", "--agent", "claude", "--space", "Work"]),
            Ok(Cmd::Folders(FolderCmd::New { name: "Flights".into(), agent: Some("claude".into()), space: Some("Work".into()), kept: false }))
        );
        assert_eq!(p(&["folder", "new", "Refs", "--kept"]), Ok(Cmd::Folders(FolderCmd::New { name: "Refs".into(), agent: None, space: None, kept: true })));
        assert!(p(&["folders", "new", "X", "--agent", "a", "--kept"]).is_err(), "an agent's folder is never kept from the start");
        assert_eq!(p(&["folders", "open", "https://a.example", "--token", "t"]), Ok(Cmd::Folders(FolderCmd::Open { url: "https://a.example".into() })));
        assert_eq!(p(&["folders", "done"]), Ok(Cmd::Folders(FolderCmd::Done)));
        assert_eq!(p(&["folders", "stop"]), Ok(Cmd::Folders(FolderCmd::Stop)));
        assert_eq!(p(&["folders", "tabs"]), Ok(Cmd::Folders(FolderCmd::Tabs)));
        let with = parse_args(&["folders", "done", "--token", "abc"].iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
        assert_eq!(with.global.token.as_deref(), Some("abc"));
        assert_eq!(format!("{:?}", with.global), format!("{:?}", GlobalOpts { token: Some("x".into()), ..GlobalOpts::with_defaults() }), "Debug never shows a token");
        assert!(!format!("{with:?}").contains("abc"));
        // LOINTAIN_RUN_TOKEN, the preferred way: the same rules as --token.
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let env = |a: &[&str], t: &str| with_env_token(parse_args(&args(a)).unwrap(), Some(t.into()));
        assert_eq!(env(&["folders", "tabs"], "envtok").unwrap().global.token.as_deref(), Some("envtok"));
        assert!(env(&["status"], "envtok").is_err(), "a person's command under an agent's token");
        assert!(env(&["--help"], "envtok").is_ok());
        assert_eq!(env(&["folders", "tabs", "--token", "flag"], "envtok").unwrap().global.token.as_deref(), Some("flag"), "--token wins");
        assert_eq!(with_env_token(parse_args(&args(&["status"])).unwrap(), Some("  ".into())).unwrap().global.token, None);
        assert_eq!(p(&["folders", "let-go", "Flights"]), Ok(Cmd::Folders(FolderCmd::LetGo { folder: "Flights".into() })));
        assert_eq!(p(&["folders", "colour", "Flights", "#abc"]), Ok(Cmd::Folders(FolderCmd::Color { folder: "Flights".into(), color: "#abc".into() })));
        assert!(p(&["folders", "open"]).is_err());
        assert!(p(&["folders", "fly"]).is_err());
        // The wire form an older or newer peer reads.
        let wire = serde_json::to_string(&IpcRequest::AsAgent { token: "t".into(), req: Box::new(IpcRequest::Folder { cmd: FolderCmd::Done }) }).unwrap();
        assert_eq!(wire, r#"{"op":"as_agent","token":"t","req":{"op":"folder","cmd":"done"}}"#);
    }
}
