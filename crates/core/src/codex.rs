//! Codex started directly, as `codex app-server` on stdin and stdout: the command line, settings
//! and environment that lock it, and the whole conversation with it as a machine that is told each
//! line it prints and answers what to do. Pure; the app starts and follows the processes
//! (`app/src/agent_proc.rs`). The lock is the one the trial checked
//! (`docs/reports/agent-trial-2026-12-23.md`).
//!
//! **The lock.** The thread is started with `isolatedDynamicTools`, Codex's own switch for a thread
//! with no built-in tools, no MCP servers and none of the person's instructions. The tools it then
//! has are the ones handed to it here, `lointain mcp`'s, and each call is passed on to a
//! `lointain mcp` the app runs. The switch is experimental, and a Codex that does not know it
//! ignores it: so the task's words leave only once Codex has said that the thread is isolated
//! ([`Session`]), and the first sign of a tool that is not Lointain's ends the task.
//!
//! Lointain never reads a credential of Codex's. Codex finds its own sign-in, and of its account
//! only whether there is one is looked at. A ChatGPT account connected to Lointain itself
//! (`chatgpt.rs`) takes its place: Codex then starts with an empty folder of its own and none of
//! the person's keys ([`plan_args`], [`plan_env`]).

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Value, json};

use crate::agent_program::{self, SYSTEM_PROMPT};
use crate::agent_task::{MAX_DETAIL, Outcome};
use crate::mcp::{PROTOCOL_LATEST, TOOL_NAMES};

/// The program's name in words.
pub const NAME: &str = "Codex";
/// The family of models a task asks for: Codex's everyday ones, lighter on a plan's limits than
/// its largest, as `claude_code::MODEL` is.
pub(crate) const MODEL_FAMILY: &str = "-sol";

// ---- The command line, the settings and the environment -----------------------------------------

/// The arguments of `codex`. No word of the task and no token is in them.
pub fn args() -> Vec<String> {
    ["app-server", "--disable", "plugins", "--disable", "apps"].map(String::from).to_vec()
}

/// The arguments for a connected ChatGPT account, after OpenAI's guide: its public address, and the
/// token read from `token`, a private file the app renews, as Codex asks for it again now and then.
/// The account's own list of models tells Codex how each takes its tools.
pub fn plan_args(token: &Path, api: &str) -> Vec<String> {
    let q = |s: &str| json!(s).to_string();
    let provider = format!(
        "{{name=\"ChatGPT plan\",base_url={},model_catalog_url={},wire_api=\"responses\",requires_openai_auth=false,supports_websockets=false,auth={{command=\"/bin/cat\",args=[{}],timeout_ms=5000,refresh_interval_ms=30000}}}}",
        q(api),
        q(&format!("{api}/models")),
        q(&token.display().to_string()),
    );
    let settings = ["model_provider=\"chatgpt_plan\"".to_string(), format!("model_providers.chatgpt_plan={provider}"), "features.api_key_model_discovery=true".into()];
    args().into_iter().chain(settings.into_iter().flat_map(|s| ["-c".to_string(), s])).collect()
}

/// Codex's features that are a tool or an add-on of its own.
const FEATURES_OFF: &[&str] = &[
    "shell_tool", "view_image", "multi_agent", "goals", "sleep_tool", "image_generation", "apps", "plugins", "tool_suggest", "memories",
    "computer_use", "browser_use", "browser_use_external", "in_app_browser",
];

/// Its way with a network that is gone: it tries again for ever. Off, it gives up in seconds and
/// says so.
const TRIES_FOR_EVER: &str = "unbounded_connection_retries";
/// How many tries in a row that reach no server end the task all the same, for a Codex that goes on
/// trying: with its waits of 5 and 10 seconds, a network gone for a quarter of a minute.
const OFFLINE_TRIES: u32 = 3;

/// The settings of the one thread, over the person's own. The isolation alone leaves nothing of
/// these; they are the second lock, should it ever leave something.
fn config(effort: Option<&str>) -> Value {
    let features: serde_json::Map<String, Value> = FEATURES_OFF.iter().chain([&TRIES_FOR_EVER]).map(|f| ((*f).to_string(), json!(false))).collect();
    let mut config = json!({
        "features": features,
        "web_search": "disabled",
        "project_doc_max_bytes": 0,
        "tools": { "update_plan": { "enabled": false }, "experimental_request_user_input": { "enabled": false } },
        "skills": { "include_instructions": false, "bundled": { "enabled": false } },
        "agents": { "enabled": false },
        // The person's own program that hears of every turn would hear of this one.
        "notify": [],
    });
    if let Some(effort) = effort {
        config["model_reasoning_effort"] = json!(effort);
    }
    config
}

/// What of Lointain's own environment reaches Codex: where its folder is, the ways it can be signed
/// in and the way to the network. Everything else is left out.
const INHERITED: &[&str] = &[
    "CODEX_HOME",
    "CODEX_API_KEY",
    "CODEX_ACCESS_TOKEN",
    "OPENAI_API_KEY",
    "OPENAI_BASE_URL",
    "OPENAI_ORGANIZATION",
    "OPENAI_PROJECT",
    "AZURE_OPENAI_API_KEY",
    "AWS_REGION",
    "AWS_DEFAULT_REGION",
    "AWS_PROFILE",
    "AWS_CONFIG_FILE",
    "AWS_SHARED_CREDENTIALS_FILE",
    "AWS_ACCESS_KEY_ID",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
    "AWS_BEARER_TOKEN_BEDROCK",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "CODEX_CA_CERTIFICATE",
    "SSL_CERT_FILE",
];

/// What of [`INHERITED`] is a way to the network, not a way to be signed in.
fn is_network(key: &str) -> bool {
    key.to_ascii_uppercase().ends_with("_PROXY") || matches!(key, "CODEX_CA_CERTIFICATE" | "SSL_CERT_FILE")
}

/// [`env`] for a connected ChatGPT account: `home` is Codex's folder for this one run, and no key
/// or address of the person's own reaches it, so nothing else can pay for the task.
pub fn plan_env(program: &Path, tmp: &Path, home: &Path, var: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let mut env = env(program, tmp, |k| var(k).filter(|_| !INHERITED.contains(&k) || is_network(k)));
    env.push(("CODEX_HOME".into(), home.display().to_string()));
    env
}

/// The whole environment of a task's `codex`. `var` reads Lointain's own; `tmp` is the run's
/// private folder.
pub fn env(program: &Path, tmp: &Path, var: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let mut env = agent_program::base_env(program, tmp, &var);
    for key in INHERITED {
        if let Some(value) = var(key).filter(|v| !v.is_empty()) {
            env.push(((*key).into(), value));
        }
    }
    // Its app-server can also be driven from another device: not this one.
    env.push(("CODEX_INTERNAL_APP_SERVER_REMOTE_CONTROL_DISABLED".into(), "1".into()));
    env
}

// ---- The conversation ---------------------------------------------------------------------------

/// What the app is to do next, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do {
    /// Write this line to Codex.
    TellCodex(String),
    /// Write this line to `lointain mcp`.
    TellTools(String),
    /// Codex said the thread has only what it was handed. The task is under way.
    Locked,
    /// It is not locked, or used something that is not Lointain's (its name): stop it now.
    Unlocked(String),
    /// It did something of a kind Lointain has never heard of (its name): stopped the same way, but
    /// it is Lointain that is behind.
    Unfamiliar(String),
    /// It said whether it is signed in, all a look asks. `None` when it did not say.
    SignedIn(Option<bool>),
    /// The turn is over: the agent's last words, or why it failed.
    Over(Result<String, (Outcome, Option<String>)>),
}

/// What Codex was last asked, or what it does.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    /// Who it is talking to.
    Hello,
    Account,
    /// Its models: skipped for a person's own provider.
    Models,
    /// Codex is ready and `lointain mcp` has not listed its tools yet.
    Tools { model: Option<(String, Option<String>)> },
    /// The thread was asked for. Nothing of the task has left.
    Thread,
    /// The thread is isolated and has the task.
    Working { thread: String },
    Over,
}

/// The ids of what is asked, on either side: calls to the tools count up from [`FIRST_CALL`].
const HELLO: u64 = 1;
const ACCOUNT: u64 = 2;
const MODELS: u64 = 3;
const THREAD: u64 = 4;
const TURN: u64 = 5;
const TOOLS_HELLO: u64 = 1;
const TOOLS_LIST: u64 = 2;
const FIRST_CALL: u64 = 10;

/// The items of a turn that are words or Lointain's own tools. Any other kind ends the task: one of
/// [`ITS_OWN`] is something Codex does by itself, and one in neither list may be.
const PASSIVE: &[&str] = &["userMessage", "hookPrompt", "agentMessage", "functionCallOutput", "plan", "reasoning", "dynamicToolCall", "contextCompaction"];
const ITS_OWN: &[&str] = &["commandExecution", "fileChange", "mcpToolCall", "collabAgentToolCall", "subAgentActivity", "webSearch", "imageView", "sleep", "imageGeneration", "enteredReviewMode", "exitedReviewMode"];

/// One conversation with Codex, from its first line to its end. It never does anything by itself:
/// each line in gives the lines out. Once it is over it answers nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    stage: Stage,
    /// The task's words; `None` for a look that only asks whether it is signed in.
    task: Option<String>,
    /// The empty folder the thread is in.
    cwd: String,
    version: String,
    /// The tools as Codex takes them, once `lointain mcp` listed them.
    tools: Option<Vec<Value>>,
    /// `lointain mcp` ended: its calls are answered here.
    tools_gone: bool,
    /// Calls passed on to `lointain mcp`, by the id used there, with Codex's own id.
    calls: BTreeMap<u64, Value>,
    next_call: u64,
    words: String,
    trouble: Option<(Outcome, Option<String>)>,
    /// Tries in a row that reached no server.
    offline: u32,
    /// It runs on a connected ChatGPT account's plan, with this model of the account's.
    plan: Option<Option<(String, Option<String>)>>,
}

fn request(id: u64, method: &str, params: &Value) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string()
}

fn detail(text: &str) -> Option<String> {
    Some(crate::agent_row::agent_text(text, MAX_DETAIL)).filter(|d| !d.is_empty())
}

/// Whether the account Codex told of can run a task: one it has, or a provider that needs none.
fn signed_in(answer: &Value) -> Option<bool> {
    match (answer.get("account"), answer["requiresOpenaiAuth"].as_bool()) {
        (Some(Value::Object(_)), _) => Some(true),
        (_, Some(needs)) => Some(!needs),
        _ => None,
    }
}

/// The model a task asks for and how hard it thinks: the first of the everyday family Codex lists
/// (newest first), else its default; each at its own default effort, whatever the person set for
/// their code. `None` when it lists none: Codex then uses what the person set.
fn model(answer: &Value) -> Option<(String, Option<String>)> {
    let listed = || answer["data"].as_array().into_iter().flatten().filter(|m| m["hidden"] != true);
    let named = |m: &Value| m["model"].as_str().map(str::to_string);
    let chosen = listed().find(|m| m["model"].as_str().is_some_and(|n| n.ends_with(MODEL_FAMILY))).or_else(|| listed().find(|m| m["isDefault"] == true))?;
    Some((named(chosen)?, chosen["defaultReasoningEffort"].as_str().map(str::to_string)))
}

/// Why a request or a turn failed, from the kind Codex gives and, where it gives none, its words.
fn why(error: &Value) -> (Outcome, Option<String>) {
    let said = error["message"].as_str().unwrap_or_default();
    let info = &error["codexErrorInfo"];
    // `{"httpConnectionFailed": {"httpStatusCode": 401}}`: a connection that failed, and with what.
    let http = ["httpConnectionFailed", "responseStreamConnectionFailed", "responseStreamDisconnected", "responseTooManyFailedAttempts"].iter().find_map(|kind| info.get(*kind)).map(|v| v["httpStatusCode"].as_u64());
    let low = said.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| low.contains(w));
    let outcome = match (info.as_str(), http) {
        (Some("unauthorized"), _) | (_, Some(Some(401))) => Outcome::NotSignedIn,
        (Some("usageLimitExceeded" | "sessionBudgetExceeded"), _) if says(&["credits", "billing"]) && !says(&["limit"]) => Outcome::NoCredit,
        (Some("usageLimitExceeded" | "sessionBudgetExceeded"), _) => Outcome::PlanLimit,
        (Some("apiKeySpendLimitExceeded" | "projectSpendLimitExceeded" | "organizationSpendLimitExceeded" | "gatewaySpendLimitExceeded"), _) => Outcome::NoCredit,
        _ if says(&["newer version of codex", "upgrade to the latest"]) => Outcome::Outdated,
        _ if says(&["exceeded your current quota", "insufficient_quota"]) => Outcome::NoCredit,
        // Too much at once, for a moment: not the plan's limit, which has a kind of its own.
        (Some("rateLimitExceeded" | "serverOverloaded" | "flexUnavailable"), _) | (_, Some(Some(429 | 503 | 529))) => Outcome::Busy,
        _ if says(&["not logged in", "401 unauthorized", "please log in", "please sign in", "log out and sign in"]) => Outcome::NotSignedIn,
        // It never reached a server.
        (_, Some(None)) => Outcome::Offline,
        _ if says(&["error sending request", "connection refused", "dns error", "network is unreachable"]) => Outcome::Offline,
        _ => Outcome::Failed,
    };
    (outcome, detail(said))
}

impl Session {
    /// Hands `task` over, from the empty folder `cwd`.
    pub fn task(task: &str, cwd: &Path, version: &str) -> Session {
        Session { task: Some(task.into()), cwd: cwd.display().to_string(), ..Session::look(version) }
    }

    /// Asks only whether it is signed in.
    pub fn look(version: &str) -> Session {
        Session { stage: Stage::Hello, task: None, cwd: String::new(), version: version.into(), tools: None, tools_gone: false, calls: BTreeMap::new(), next_call: FIRST_CALL, words: String::new(), trouble: None, offline: 0, plan: None }
    }

    /// On a connected ChatGPT account's plan, with `model` of the account's list.
    pub fn on_plan(self, model: Option<(String, Option<String>)>) -> Session {
        Session { plan: Some(model), ..self }
    }

    /// [`why`], where the plan's own limit has no kind in Codex: it comes as too many requests, or
    /// only in OpenAI's words.
    fn why(&self, error: &Value) -> (Outcome, Option<String>) {
        let (outcome, said) = why(error);
        let many = error["codexErrorInfo"]["responseTooManyFailedAttempts"]["httpStatusCode"] == 429;
        let limit = said.as_deref().is_some_and(|s| s.to_lowercase().contains("usage limit"));
        (if self.plan.is_some() && (many || limit) { Outcome::PlanLimit } else { outcome }, said)
    }

    /// The first lines, once both processes run.
    pub fn begin(&self) -> Vec<Do> {
        let hello = json!({ "clientInfo": { "name": "lointain", "title": "Lointain", "version": self.version }, "capabilities": { "experimentalApi": true } });
        let mut out = vec![Do::TellCodex(request(HELLO, "initialize", &hello))];
        if self.task.is_some() {
            out.push(Do::TellTools(request(TOOLS_HELLO, "initialize", &json!({ "protocolVersion": PROTOCOL_LATEST, "capabilities": {}, "clientInfo": { "name": "lointain", "version": self.version } }))));
            out.push(Do::TellTools(request(TOOLS_LIST, "tools/list", &json!({}))));
        }
        out
    }

    pub fn is_over(&self) -> bool {
        self.stage == Stage::Over
    }

    fn over(&mut self, end: Do) -> Vec<Do> {
        self.stage = Stage::Over;
        self.calls.clear();
        vec![end]
    }

    fn fail(&mut self, why: (Outcome, Option<String>)) -> Vec<Do> {
        // A look learns nothing from a failure but that it does not know.
        let end = if self.task.is_none() { Do::SignedIn(None) } else { Do::Over(Err(why)) };
        self.over(end)
    }

    /// A line Codex printed.
    pub fn codex_said(&mut self, line: &str) -> Vec<Do> {
        let Ok(msg) = serde_json::from_str::<Value>(line) else { return vec![] };
        if self.is_over() {
            return vec![];
        }
        match (msg["method"].as_str(), msg.get("id")) {
            (Some(method), Some(id)) => self.asked(method, id.clone(), &msg["params"]),
            (Some(method), None) => self.told(method, &msg["params"]),
            (None, Some(id)) => self.answered(id.as_u64().unwrap_or(0), &msg),
            (None, None) => vec![],
        }
    }

    /// Codex answered request `id`. Only the answer to what was last asked counts.
    fn answered(&mut self, id: u64, msg: &Value) -> Vec<Do> {
        let expected = match self.stage {
            Stage::Hello => HELLO,
            Stage::Account => ACCOUNT,
            Stage::Models => MODELS,
            Stage::Thread => THREAD,
            Stage::Working { .. } => TURN,
            Stage::Tools { .. } | Stage::Over => return vec![],
        };
        if id != expected {
            return vec![];
        }
        if let Some(error) = msg.get("error") {
            // One that lists no models still runs the person's own.
            if self.stage == Stage::Models {
                return self.ready(None);
            }
            let why = self.why(error);
            return self.fail(why);
        }
        let answer = &msg["result"];
        match self.stage {
            Stage::Hello => {
                self.stage = Stage::Account;
                vec![Do::TellCodex(json!({ "jsonrpc": "2.0", "method": "initialized" }).to_string()), Do::TellCodex(request(ACCOUNT, "account/read", &json!({ "refreshToken": false })))]
            }
            // Asked before anything else: a signed-out Codex would try for many seconds before it
            // says so. Nothing else of the account is looked at.
            Stage::Account => {
                let said = signed_in(answer);
                if self.task.is_none() {
                    return self.over(Do::SignedIn(said));
                }
                if said == Some(false) {
                    return self.fail((Outcome::NotSignedIn, None));
                }
                // The person's own provider has its own models.
                if answer["requiresOpenaiAuth"] == false {
                    return self.ready(None);
                }
                self.stage = Stage::Models;
                vec![Do::TellCodex(request(MODELS, "model/list", &json!({})))]
            }
            Stage::Models => self.ready(model(answer)),
            Stage::Thread => self.isolated(answer),
            Stage::Working { .. } | Stage::Tools { .. } | Stage::Over => vec![],
        }
    }

    /// Codex is ready for a thread that uses `model`: it is asked for once the tools are known.
    fn ready(&mut self, model: Option<(String, Option<String>)>) -> Vec<Do> {
        if self.tools_gone {
            return self.fail((Outcome::Failed, Some("Your agent could not start Lointain’s tools.".into())));
        }
        let Some(tools) = &self.tools else {
            self.stage = Stage::Tools { model };
            return vec![];
        };
        let (model, effort) = model.or_else(|| self.plan.clone().flatten()).map_or((None, None), |(m, e)| (Some(m), e));
        let start = json!({
            "cwd": self.cwd,
            "model": model,
            "ephemeral": true,
            "environments": [],
            "approvalPolicy": "never",
            "sandbox": "read-only",
            "config": config(effort.as_deref()),
            "dynamicTools": tools,
            "isolatedDynamicTools": true,
            "baseInstructions": SYSTEM_PROMPT,
            "developerInstructions": "",
        });
        self.stage = Stage::Thread;
        vec![Do::TellCodex(request(THREAD, "thread/start", &start))]
    }

    /// The thread was made. The task goes to it only if Codex says it is isolated.
    fn isolated(&mut self, answer: &Value) -> Vec<Do> {
        if answer["isolatedDynamicTools"] != true {
            return self.fail((Outcome::Outdated, Some("Codex did not confirm that it has Lointain’s tools only.".into())));
        }
        let (Some(thread), Some(task)) = (answer["thread"]["id"].as_str().map(str::to_string), self.task.clone()) else {
            return self.fail((Outcome::Failed, None));
        };
        let turn = json!({ "threadId": thread, "input": [{ "type": "text", "text": task }] });
        self.stage = Stage::Working { thread };
        vec![Do::Locked, Do::TellCodex(request(TURN, "turn/start", &turn))]
    }

    /// Codex asks for something, and waits. One of Lointain's tools is passed on; everything else,
    /// an approval or a question of its own, is refused.
    fn asked(&mut self, method: &str, id: Value, params: &Value) -> Vec<Do> {
        if method != "item/tool/call" {
            return vec![Do::TellCodex(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "refused" } }).to_string())];
        }
        let name = params["tool"].as_str().unwrap_or("?");
        let ours = matches!(&self.stage, Stage::Working { thread } if params["threadId"] == thread.as_str()) && params["namespace"].is_null() && TOOL_NAMES.contains(&name);
        if !ours {
            return self.over(Do::Unlocked(name.to_string()));
        }
        if self.tools_gone {
            return vec![Do::TellCodex(no_tools(&id))];
        }
        let call = self.next_call;
        self.next_call += 1;
        self.calls.insert(call, id);
        vec![Do::TellTools(request(call, "tools/call", &json!({ "name": name, "arguments": params["arguments"] })))]
    }

    /// Codex says what happens.
    fn told(&mut self, method: &str, params: &Value) -> Vec<Do> {
        match method {
            "item/started" | "item/completed" => {
                let item = &params["item"];
                let kind = item["type"].as_str().unwrap_or("?");
                if !PASSIVE.contains(&kind) {
                    let kind = kind.to_string();
                    return self.over(if ITS_OWN.contains(&kind.as_str()) { Do::Unlocked(kind) } else { Do::Unfamiliar(kind) });
                }
                self.offline = 0;
                if kind == "agentMessage" && method == "item/completed" {
                    // It answered: whatever was in the way before is past.
                    self.trouble = None;
                    if let Some(words) = item["text"].as_str().filter(|w| !w.trim().is_empty()) {
                        self.words = words.to_string();
                    }
                }
                vec![]
            }
            // It tries again by itself; kept for a process that ends before it says more.
            "error" if params["willRetry"] == true => {
                let why = self.why(&params["error"]);
                self.offline = if why.0 == Outcome::Offline { self.offline + 1 } else { 0 };
                if self.offline >= OFFLINE_TRIES {
                    return self.fail(why);
                }
                self.trouble = Some(why);
                vec![]
            }
            "error" => {
                let why = self.why(&params["error"]);
                self.fail(why)
            }
            "turn/completed" if matches!(self.stage, Stage::Working { .. }) => match params["turn"]["status"].as_str() {
                Some("completed") => {
                    let words = std::mem::take(&mut self.words);
                    self.over(Do::Over(Ok(words)))
                }
                _ => {
                    let why = self.why(&params["turn"]["error"]);
                    self.fail(why)
                }
            },
            _ => vec![],
        }
    }

    /// A line `lointain mcp` printed.
    pub fn tools_said(&mut self, line: &str) -> Vec<Do> {
        let Ok(msg) = serde_json::from_str::<Value>(line) else { return vec![] };
        if self.is_over() {
            return vec![];
        }
        let id = msg["id"].as_u64().unwrap_or(0);
        if id == TOOLS_LIST && self.tools.is_none() {
            let tools: Vec<Value> = msg["result"]["tools"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|t| json!({ "type": "function", "name": t["name"], "description": t["description"], "inputSchema": t["inputSchema"] }))
                .collect();
            if tools.is_empty() {
                return self.tools_ended();
            }
            self.tools = Some(tools);
            return match &self.stage {
                Stage::Tools { model } => {
                    let model = model.clone();
                    self.ready(model)
                }
                _ => vec![],
            };
        }
        let Some(asked) = self.calls.remove(&id) else { return vec![] };
        vec![Do::TellCodex(tool_answer(&asked, &msg))]
    }

    /// `lointain mcp` ended: what waits for it is answered, and nothing more is passed on.
    pub fn tools_ended(&mut self) -> Vec<Do> {
        if self.is_over() || self.task.is_none() {
            return vec![];
        }
        self.tools_gone = true;
        if matches!(self.stage, Stage::Tools { .. }) {
            return self.ready(None);
        }
        std::mem::take(&mut self.calls).values().map(|id| Do::TellCodex(no_tools(id))).collect()
    }

    /// How a Codex that ended before the turn did ended, from what it last wrote on its error
    /// output.
    pub fn ended_early(&self, last_error_line: &str) -> (Outcome, Option<String>) {
        let low = last_error_line.to_lowercase();
        if ["unrecognized subcommand", "unexpected argument", "unknown feature"].iter().any(|w| low.contains(w)) {
            return (Outcome::Outdated, detail(last_error_line));
        }
        self.trouble.clone().unwrap_or_else(|| (Outcome::Crashed, detail(last_error_line)))
    }
}

fn no_tools(id: &Value) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "result": { "contentItems": [{ "type": "inputText", "text": "Lointain’s tools have ended: stop." }], "success": false } }).to_string()
}

/// `lointain mcp`'s answer to a call, as the answer to Codex's request `id`.
fn tool_answer(id: &Value, msg: &Value) -> String {
    let result = &msg["result"];
    let mut items: Vec<Value> = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| match c["type"].as_str() {
            Some("image") => json!({ "type": "inputImage", "imageUrl": format!("data:{};base64,{}", c["mimeType"].as_str().unwrap_or("image/png"), c["data"].as_str().unwrap_or_default()) }),
            _ => json!({ "type": "inputText", "text": c["text"].as_str().unwrap_or_default() }),
        })
        .collect();
    let error = msg.get("error");
    if let Some(e) = error {
        items.push(json!({ "type": "inputText", "text": e["message"].as_str().unwrap_or("the tool failed") }));
    }
    json!({ "jsonrpc": "2.0", "id": id, "result": { "contentItems": items, "success": error.is_none() && result["isError"] != true } }).to_string()
}

#[cfg(test)]
mod tests;
