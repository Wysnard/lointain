//! Crash reports and feedback: what one may say, and how it is told that Lointain crashed.
//!
//! **A whitelist, never a filter.** A report is built only from the fields named here. The log of
//! the last minutes takes words of the code (a command's id, or one of [`EVENTS`]), never a string a
//! page sent, and both are checked again when they are read back from disk. So no page address, page
//! title or text typed in a page can be in one, whatever the crash file or the log holds.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::commands::Action;

// ---- The last minutes ---------------------------------------------------------------------------

/// What Chromium's news and internal lifecycle failures are called in the log. A command is called
/// by its id.
pub const EVENTS: [&str; 17] = [
    "started",
    "chromium ready",
    "page loaded",
    "page did not load",
    "page crashed",
    "page closed",
    "page opened a tab",
    "download",
    "link from another app",
    "panic caught",
    "worker panic",
    "helper crashed",
    "startup problem",
    "agent started",
    "agent failed",
    "agent stopped",
    "tab slept",
];

/// How many lines are kept.
pub const RECENT_LINES: usize = 60;
/// What is older than this is not in a report: its heading says minutes.
const LAST_SECS: u64 = 3600;
/// The same word is written once in this many seconds.
const REPEAT_SECS: u64 = 5;

/// The log's own name for `word`, if it has one: the only way in. The commands that open and end
/// private browsing have none.
fn known(word: &str) -> Option<&'static str> {
    let command = || Action::from_id(word).filter(|a| !matches!(a, Action::NewPrivate | Action::EndPrivate)).map(Action::id);
    EVENTS.into_iter().find(|e| *e == word).or_else(command)
}

/// The last things Lointain did, each a time (Unix seconds) and a word of the code.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recent(VecDeque<(u64, &'static str)>);

impl Recent {
    /// Adds `word`, unless it is unknown or was written a moment ago. True when it was added.
    pub fn add(&mut self, at: u64, word: &str) -> bool {
        let Some(word) = known(word) else { return false };
        if self.0.iter().rev().any(|(t, w)| *w == word && at.saturating_sub(*t) < REPEAT_SECS) {
            return false;
        }
        self.0.push_back((at, word));
        while self.0.len() > RECENT_LINES {
            self.0.pop_front();
        }
        true
    }

    /// One line of the file.
    pub fn line(at: u64, word: &str) -> String {
        format!("{at} {word}\n")
    }

    /// The whole file.
    pub fn file(&self) -> String {
        self.0.iter().map(|(t, w)| Self::line(*t, w)).collect()
    }

    /// Reads the file back. A line that is not one of ours is left out.
    pub fn read(file: &str) -> Self {
        let mut out = Recent::default();
        for (at, word) in file.lines().filter_map(|l| l.split_once(' ')) {
            if let (Ok(at), Some(word)) = (at.parse(), known(word)) {
                out.0.push_back((at, word));
            }
        }
        let extra = out.0.len().saturating_sub(RECENT_LINES);
        out.0.drain(..extra);
        out
    }

    /// Each line with how long before `end` it was.
    fn told(&self, end: u64) -> String {
        let line = |(at, w): &(u64, &str)| {
            let ago = end.saturating_sub(*at);
            format!("{:>7}  {w}\n", format!("-{}:{:02}", ago / 60, ago % 60))
        };
        let told: String = self.0.iter().filter(|(at, _)| end.saturating_sub(*at) < LAST_SECS).map(line).collect();
        if told.is_empty() { "nothing noted\n".into() } else { told }
    }
}

// ---- Session failures ---------------------------------------------------------------------------

/// How many runtime failures are kept in one session.
pub const MAX_FAILURES: usize = 16;

/// Whitelisted startup and subsystem failure codes. Never a path, URL, or user string.
pub const SUBSYSTEM_FAILURES: [&str; 6] = [
    "startup.config",
    "startup.session",
    "startup.history",
    "startup.jars",
    "startup.extensions",
    "agent.failed",
];

/// Whitelisted Chromium renderer termination summaries (matching `termination_status_summary`).
pub const PAGE_STATUSES: [&str; 7] = [
    "The page process was terminated.",
    "The page process crashed.",
    "The page ran out of memory.",
    "The page process failed to start.",
    "The page process was terminated due to an integrity failure.",
    "The page process was terminated to reclaim memory.",
    "The page process ended unexpectedly.",
];

/// Returns the static whitelisted subsystem failure code, if known.
pub fn known_subsystem(code: &str) -> Option<&'static str> {
    SUBSYSTEM_FAILURES.into_iter().find(|c| *c == code)
}

/// Returns the static whitelisted renderer termination summary, if known.
pub fn known_page_status(status: &str) -> Option<&'static str> {
    let s = status.trim();
    PAGE_STATUSES.into_iter().find(|k| *k == s)
}

/// One non-fatal runtime failure noticed during a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// A panic on the main thread that was caught (Lointain kept running).
    CaughtPanic(String),
    /// A panic on a background/worker thread.
    WorkerPanic(String),
    /// A page renderer process terminated unexpectedly.
    PageCrashed { status: Option<&'static str>, code: Option<i32> },
    /// A Chromium helper process (GPU, Renderer, Plugin, Alerts) crashed.
    HelperCrashed { process: ProcessKind, exception: String, signal: String },
    /// A whitelisted startup or subsystem failure code.
    Subsystem(&'static str),
}

impl Failure {
    fn sanitize(self) -> Option<Self> {
        match self {
            Failure::CaughtPanic(at) => Some(Failure::CaughtPanic(place(&at).unwrap_or("an unknown place").into())),
            Failure::WorkerPanic(at) => Some(Failure::WorkerPanic(place(&at).unwrap_or("an unknown place").into())),
            Failure::PageCrashed { status, code } => Some(Failure::PageCrashed {
                status: status.and_then(known_page_status),
                code,
            }),
            Failure::HelperCrashed { process, exception, signal } => {
                if process == ProcessKind::Browser {
                    return None;
                }
                Some(Failure::HelperCrashed {
                    process,
                    exception: token(&Value::from(exception)),
                    signal: token(&Value::from(signal)),
                })
            }
            Failure::Subsystem(code) => known_subsystem(code).map(Failure::Subsystem),
        }
    }

    fn describe(&self) -> String {
        match self {
            Failure::CaughtPanic(at) => format!("caught panic at {at}"),
            Failure::WorkerPanic(at) => format!("worker panic at {at}"),
            Failure::PageCrashed { status, code } => match (status, code) {
                (Some(s), Some(c)) => format!("page crashed: {s} (code {c})"),
                (Some(s), None) => format!("page crashed: {s}"),
                (None, Some(c)) => format!("page crashed (code {c})"),
                (None, None) => "page crashed".into(),
            },
            Failure::HelperCrashed { process, exception, signal } => {
                let kind = process.label();
                match (exception.is_empty(), signal.is_empty()) {
                    (false, false) => format!("{kind} crashed ({exception} {signal})"),
                    (false, true) => format!("{kind} crashed ({exception})"),
                    (true, false) => format!("{kind} crashed ({signal})"),
                    (true, true) => format!("{kind} crashed"),
                }
            }
            Failure::Subsystem(code) => match *code {
                "startup.config" => "config could not be read".into(),
                "startup.session" => "saved session could not be read".into(),
                "startup.history" => "history could not be opened".into(),
                "startup.jars" => "Space logins could not be matched".into(),
                "startup.extensions" => "an extension could not be loaded".into(),
                "agent.failed" => "agent task failed".into(),
                other => format!("subsystem: {other}"),
            },
        }
    }
}

/// Bounded ring buffer of whitelisted runtime failures in this session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Failures(VecDeque<(u64, Failure)>);

impl Failures {
    /// Records `failure` at `at` (Unix seconds), sanitizing it through the whitelist.
    pub fn add(&mut self, at: u64, failure: Failure) -> bool {
        let Some(failure) = failure.sanitize() else { return false };
        if self.0.iter().rev().any(|(t, f)| *f == failure && at.saturating_sub(*t) < REPEAT_SECS) {
            return false;
        }
        self.0.push_back((at, failure));
        while self.0.len() > MAX_FAILURES {
            self.0.pop_front();
        }
        true
    }

    pub fn has_page_crash(&self) -> bool {
        self.0.iter().any(|(_, f)| matches!(f, Failure::PageCrashed { .. }))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    fn told(&self, end: u64) -> String {
        self.0
            .iter()
            .map(|(at, f)| {
                let ago = end.saturating_sub(*at);
                let stamp = if ago >= 3600 {
                    format!("-{}:{:02}:{:02}", ago / 3600, (ago % 3600) / 60, ago % 60)
                } else {
                    format!("-{}:{:02}", ago / 60, ago % 60)
                };
                format!("{stamp:>7}  {}\n", f.describe())
            })
            .collect()
    }
}

// ---- Did it crash? ------------------------------------------------------------------------------

/// Written when Lointain starts and removed when it quits: found at a start, the last one did not
/// quit. That alone is no crash (a force quit and a power cut leave it too): see [`crashed`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    pub pid: u32,
    /// Unix seconds.
    pub started: u64,
    pub version: String,
}

fn default_main_thread() -> bool {
    true
}

/// A panic as the panic hook wrote it. Never its message, which can hold anything: only where in
/// the code it was, and whether it was on the main thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Panic {
    pub pid: u32,
    pub at: String,
    /// Unix seconds.
    #[serde(default)]
    pub when: u64,
    #[serde(default = "default_main_thread")]
    pub main_thread: bool,
    #[serde(default)]
    pub version: String,
}

/// Fatal signals caught by the async-signal-safe handler.
pub const FATAL_SIGNALS: [&str; 6] = ["SIGSEGV", "SIGBUS", "SIGABRT", "SIGILL", "SIGFPE", "SIGTRAP"];

/// Returns the static whitelisted fatal signal name, if known.
pub fn known_signal(s: &str) -> Option<&'static str> {
    FATAL_SIGNALS.into_iter().find(|k| *k == s)
}

/// Written by the async-signal-safe signal handler before re-raising the default signal, so a crash
/// is still proved even if macOS does not write a `.ips` file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignalCrash {
    pub pid: u32,
    pub signal: String,
    #[serde(default)]
    pub when: u64,
    #[serde(default)]
    pub version: String,
}

impl SignalCrash {
    /// Parses the simple line format written by the signal handler: `<pid> <SIGNAL> <when> [<version>]`.
    pub fn parse_line(s: &str) -> Option<Self> {
        let mut parts = s.split_whitespace();
        let pid: u32 = parts.next()?.parse().ok()?;
        let signal = known_signal(parts.next()?)?.to_string();
        let when: u64 = parts.next().and_then(|w| w.parse().ok()).unwrap_or(0);
        let ver = parts.next().and_then(version).unwrap_or("").to_string();
        Some(SignalCrash { pid, signal, when, version: ver })
    }
}

/// Where a panic was, with no folder of the Mac that built it.
pub fn code_place(file: &str, line: u32) -> String {
    let parts: Vec<&str> = file.split(['/', '\\']).collect();
    let from = parts.iter().rposition(|p| *p == "src").map_or(parts.len() - 1, |i| i.saturating_sub(1));
    // Not a folder that is someone's name: `/Users/them/src/x.rs`.
    let from = if parts[from].is_empty() || from > 0 && matches!(parts[from - 1], "Users" | "home") { from + 1 } else { from };
    let joined = parts[from..].join("/");
    format!("{joined}:{line}")
}

/// Which Lointain process a macOS `.ips` crash file came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProcessKind {
    #[default]
    Browser,
    HelperGpu,
    HelperRenderer,
    HelperPlugin,
    HelperAlerts,
    Helper,
}

impl ProcessKind {
    pub fn from_proc_name(name: &str) -> Option<Self> {
        match name {
            "lointain" => Some(Self::Browser),
            "lointain Helper (GPU)" => Some(Self::HelperGpu),
            "lointain Helper (Renderer)" => Some(Self::HelperRenderer),
            "lointain Helper (Plugin)" => Some(Self::HelperPlugin),
            "lointain Helper (Alerts)" => Some(Self::HelperAlerts),
            "lointain Helper" | "lointain_helper" => Some(Self::Helper),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Browser => "lointain",
            Self::HelperGpu => "GPU helper",
            Self::HelperRenderer => "Renderer helper",
            Self::HelperPlugin => "Plugin helper",
            Self::HelperAlerts => "Alerts helper",
            Self::Helper => "Helper process",
        }
    }
}

/// What is taken from a macOS crash file (`.ips`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrashFacts {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub process: ProcessKind,
    /// `.ips` header `bug_type` (1-4 digits, e.g. `"309"` for crash).
    pub bug_type: String,
    pub exception: String,
    /// Leading whitelisted token of `exception.subtype`, e.g. `KERN_INVALID_ADDRESS`.
    pub subtype: String,
    pub signal: String,
    /// `termination.namespace`, e.g. `SIGNAL`, `JETSAM`, `GUARD`, `CODESIGNING`, `DYLD`.
    pub termination_namespace: String,
    /// `termination.code` formatted as hex or digits only, never `termination.indicator`.
    pub termination_code: String,
    /// Which build it was, to find its symbols.
    pub build: String,
    pub main_thread: bool,
    pub frames: Vec<String>,
}

const MAX_FRAMES: usize = 48;

/// `v` as a name of capitals, digits and underscores (`EXC_BAD_ACCESS`), or nothing.
fn token(v: &Value) -> String {
    let s = v.as_str().unwrap_or("");
    if !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') {
        s.into()
    } else {
        String::new()
    }
}

/// Leading safe token of `exception.subtype` (e.g. `KERN_INVALID_ADDRESS` from
/// `KERN_INVALID_ADDRESS at 0x0`), discarding anything after whitespace or comma.
fn subtype_token(v: &Value) -> String {
    let s = v.as_str().unwrap_or("");
    let first = s.split(|c: char| c.is_whitespace() || c == ',').next().unwrap_or("");
    if first.len() >= 3 && first.contains('_') {
        token(&Value::from(first))
    } else {
        String::new()
    }
}

/// Numeric or hex termination code (`0x8badf00d` or `9`), never freeform text.
fn termination_code(v: &Value) -> String {
    if let Some(n) = v.as_u64() {
        return format!("0x{n:x}");
    }
    let s = v.as_str().unwrap_or("");
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"))
        && !hex.is_empty()
        && hex.len() <= 16
        && hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return format!("0x{}", hex.to_ascii_lowercase());
    }
    if !s.is_empty() && s.len() <= 16 && s.bytes().all(|b| b.is_ascii_digit()) {
        return s.into();
    }
    String::new()
}

/// Short numeric `bug_type` (1 to 4 ASCII digits) from the `.ips` header JSON line.
fn bug_type_token(header: &str) -> String {
    let Ok(h) = serde_json::from_str::<Value>(header) else { return String::new() };
    let s = h["bug_type"].as_str().unwrap_or("");
    if (1..=4).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()) {
        s.into()
    } else {
        String::new()
    }
}

/// A build's id: hexadecimal and dashes, or nothing.
fn uuid(v: &Value) -> String {
    let s = v.as_str().unwrap_or("");
    if s.len() == 36 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') { s.to_ascii_lowercase() } else { String::new() }
}

/// The name of a piece of code a frame is in: Lointain's own and macOS's by name. Anything else (a
/// tool someone installed) is only "other": its file name can say whose Mac it is.
fn image(v: &Value) -> Option<String> {
    let name = v["name"].as_str()?;
    let path = v["path"].as_str().unwrap_or("");
    let ours = [
        "lointain",
        "lointain Helper",
        "lointain Helper (GPU)",
        "lointain Helper (Renderer)",
        "lointain Helper (Plugin)",
        "lointain Helper (Alerts)",
        "lointain_helper",
        "Chromium Embedded Framework",
        "Sparkle",
    ];
    let macos = (path.starts_with("/System/") || path.starts_with("/usr/lib/")) && !path.contains("/Users/");
    (ours.contains(&name) || macos).then(|| name.chars().take(60).collect())
}

fn frames(list: &Value, images: &Value) -> Vec<String> {
    let of = |f: &Value| {
        let img = f["imageIndex"].as_u64().and_then(|i| images.get(i as usize)).and_then(image);
        let Some(img) = img else { return "other".to_string() };
        let at = format!("{img} + 0x{:x}", f["imageOffset"].as_u64().unwrap_or(0));
        match f["symbol"].as_str() {
            Some(s) => format!("{at}  {}", s.chars().filter(|c| !c.is_control()).take(100).collect::<String>()),
            None => at,
        }
    };
    list.as_array().map(|l| l.iter().take(MAX_FRAMES).map(of).collect()).unwrap_or_default()
}

/// POSIX signal number for known fatal signals, to avoid printing a redundant `termination SIGNAL`
/// line when it repeats `exception.signal`.
fn signal_number(sig: &str) -> Option<u64> {
    match sig {
        "SIGILL" => Some(4),
        "SIGTRAP" => Some(5),
        "SIGABRT" => Some(6),
        "SIGFPE" => Some(8),
        "SIGKILL" => Some(9),
        "SIGBUS" => Some(10),
        "SIGSEGV" => Some(11),
        "SIGTERM" => Some(15),
        _ => None,
    }
}

fn parse_code_u64(code: &str) -> Option<u64> {
    if let Some(hex) = code.strip_prefix("0x").or_else(|| code.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        code.parse().ok()
    }
}

impl CrashFacts {
    /// Reads a macOS `.ips` file for Lointain or any of its CEF helper processes.
    pub fn read_any(file: &str) -> Option<Self> {
        let (header, body) = file.split_once('\n')?;
        let v: Value = serde_json::from_str(body).ok()?;
        let proc_name = v["procName"].as_str()?;
        let process = ProcessKind::from_proc_name(proc_name)?;
        let images = &v["usedImages"];
        let faulting = v["faultingThread"].as_u64();
        let mut all = frames(&v["lastExceptionBacktrace"], images);
        if all.is_empty() {
            all = faulting.map(|i| frames(&v["threads"][i as usize]["frames"], images)).unwrap_or_default();
        }
        let build = images
            .as_array()
            .and_then(|l| l.iter().find(|i| i["name"].as_str() == Some(proc_name)).or_else(|| l.iter().find(|i| i["name"] == "lointain")))
            .map(|i| uuid(&i["uuid"]))
            .unwrap_or_default();
        Some(CrashFacts {
            pid: u32::try_from(v["pid"].as_u64()?).ok()?,
            parent_pid: v["parentPid"].as_u64().and_then(|p| u32::try_from(p).ok()),
            process,
            bug_type: bug_type_token(header),
            exception: token(&v["exception"]["type"]),
            subtype: subtype_token(&v["exception"]["subtype"]),
            signal: token(&v["exception"]["signal"]),
            termination_namespace: token(&v["termination"]["namespace"]),
            termination_code: termination_code(&v["termination"]["code"]),
            build,
            main_thread: faulting == Some(0),
            frames: all,
        })
    }

    /// Reads a crash file for the main browser process (`lointain`). Nothing for a file that is
    /// not one, or is a helper process.
    pub fn read(file: &str) -> Option<Self> {
        Self::read_any(file).filter(|f| f.process == ProcessKind::Browser)
    }

    /// Reads a crash file for a Lointain helper process (GPU, Renderer, Plugin, Alerts).
    pub fn read_helper(file: &str) -> Option<Self> {
        Self::read_any(file).filter(|f| f.process != ProcessKind::Browser)
    }

    fn format_details(&self) -> String {
        let mut t = String::new();
        let mut head = Vec::new();
        if !self.exception.is_empty() {
            head.push(self.exception.as_str());
        }
        if !self.signal.is_empty() {
            head.push(self.signal.as_str());
        }
        let thread = if self.main_thread { "main thread" } else { "another thread" };
        if !head.is_empty() {
            t += &format!("{}, {thread}\n", head.join(" "));
        } else {
            t += &format!("{thread}\n");
        }
        if !self.subtype.is_empty() {
            t += &format!("subtype {}\n", self.subtype);
        }
        let redundant_signal = self.termination_namespace == "SIGNAL"
            && signal_number(&self.signal).is_some_and(|n| parse_code_u64(&self.termination_code) == Some(n));
        if !redundant_signal && (!self.termination_namespace.is_empty() || !self.termination_code.is_empty()) {
            match (self.termination_namespace.is_empty(), self.termination_code.is_empty()) {
                (false, false) => t += &format!("termination {} {}\n", self.termination_namespace, self.termination_code),
                (false, true) => t += &format!("termination {}\n", self.termination_namespace),
                (true, false) => t += &format!("termination {}\n", self.termination_code),
                (true, true) => {}
            }
        }
        if !self.bug_type.is_empty() && self.bug_type != "309" {
            t += &format!("report type {}\n", self.bug_type);
        }
        if !self.build.is_empty() {
            t += &format!("build {}\n", self.build);
        }
        for (i, frame) in self.frames.iter().enumerate() {
            t += &format!("{i:<2} {frame}\n");
        }
        t
    }
}

/// A crash there is proof of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crash {
    pub version: String,
    pub panic: Option<String>,
    pub signal: Option<String>,
    pub facts: Option<CrashFacts>,
}

/// `s` if it is what this code writes there: read back from disk, it could be anything.
fn version(s: &str) -> Option<&str> {
    let part = |p: &str| (1..=4).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
    (s.split('.').count() == 3 && s.split('.').all(part)).then_some(s)
}

/// The same for the place of a panic: `ui/src/field.rs:12` or `main.rs:12`, as [`code_place`] writes it.
fn place(s: &str) -> Option<&str> {
    let (file, line) = s.rsplit_once(':')?;
    let name = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    let parts: Vec<&str> = file.strip_suffix(".rs")?.split('/').collect();
    if s.len() > 120 || line.parse::<u32>().is_err() {
        return None;
    }
    if let Some(at) = parts.iter().position(|p| *p == "src") {
        // A crate's folder can hold its version (`serde-1.0.2`), before `src`.
        let folder = at == 0 || at == 1 && parts[0].split('.').all(name);
        (folder && parts[at..].iter().all(|p| name(p))).then_some(s)
    } else {
        // Single filename fallback when `code_place` receives a path without a `src/` segment.
        (parts.len() == 1 && name(parts[0])).then_some(s)
    }
}

/// Whether the run that left `running` crashed: macOS wrote a crash file for it, it panicked on
/// its main thread, or it caught a fatal signal. Without proof it was force quit or the Mac
/// stopped: nothing is said.
pub fn crashed(running: &Running, panic: Option<Panic>, signal: Option<SignalCrash>, facts: Option<CrashFacts>) -> Option<Crash> {
    let panic = panic.filter(|p| p.pid == running.pid && p.main_thread).map(|p| place(&p.at).unwrap_or("an unknown place").to_string());
    let signal = signal.filter(|s| s.pid == running.pid).and_then(|s| known_signal(&s.signal).map(str::to_string));
    let facts = facts.filter(|f| f.pid == running.pid && f.process == ProcessKind::Browser);
    (panic.is_some() || signal.is_some() || facts.is_some()).then(|| Crash {
        version: version(&running.version).unwrap_or("of an unknown version").into(),
        panic,
        signal,
        facts,
    })
}

// ---- The text that is sent ----------------------------------------------------------------------

/// The most text a report may carry, in bytes (matching `inbox/`'s 16,000-char cap).
pub const MAX_TEXT: usize = 16_000;

/// Truncates `s` to at most `MAX_TEXT` bytes on a UTF-8 char boundary.
fn cap_text(mut s: String) -> String {
    if s.len() <= MAX_TEXT {
        return s;
    }
    let mut end = MAX_TEXT;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s.truncate(end);
    s
}

/// The Mac a report is from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    pub version: String,
    pub macos: String,
    /// Apple's name for the model, such as `Mac15,10`.
    pub mac: String,
}

impl Setup {
    /// In one line, as the card says it.
    pub fn line(&self) -> String {
        format!("Lointain {}, macOS {}, {}", self.version, self.macos, self.mac)
    }
    fn told(&self) -> String {
        format!("YOUR SETUP\nLointain {}\nmacOS {}\n{}\n", self.version, self.macos, self.mac)
    }
}

/// The text of a report on a crash of the browser, which ended at `end`.
pub fn crash_text(crash: &Crash, recent: &Recent, end: u64, setup: &Setup) -> String {
    let mut t = format!("THE CRASH\nLointain {}\n", crash.version);
    if let Some(at) = &crash.panic {
        t += &format!("panic at {at}\n");
    }
    if let Some(sig) = &crash.signal
        && crash.facts.as_ref().is_none_or(|f| f.signal != *sig)
    {
        t += &format!("signal {sig}\n");
    }
    if let Some(f) = &crash.facts {
        t += &f.format_details();
    }
    cap_text(t + &format!("\nTHE LAST MINUTES\n{}\n{}", recent.told(end), setup.told()))
}

/// The text of a report on a page that stopped working. `status` is Chromium's whitelisted
/// termination summary, `error` is Chromium's error symbol, and `helper` is a matching renderer
/// `.ips` crash file if macOS wrote one.
pub fn page_text(
    status: Option<&str>,
    code: Option<i32>,
    error: Option<&str>,
    helper: Option<&CrashFacts>,
    recent: &Recent,
    now: u64,
    setup: &Setup,
) -> String {
    let status = status.and_then(known_page_status);
    let error = error
        .map(|e| token(&Value::from(e)))
        .filter(|e| !e.is_empty() && !e.bytes().all(|b| b.is_ascii_digit()));
    let mut t = String::from("THE CRASH\nA page stopped working\n");
    if let Some(s) = status {
        t += &format!("{s}\n");
    }
    if let Some(e) = error {
        t += &format!("{e}\n");
    }
    if let Some(c) = code {
        t += &format!("exit code {c}\n");
    }
    if let Some(h) = helper.filter(|h| h.process != ProcessKind::Browser) {
        t += &format!("process {}\n", h.process.label());
        t += &h.format_details();
    }
    cap_text(t + &format!("\nTHE LAST MINUTES\n{}\n{}", recent.told(now), setup.told()))
}

/// The text that goes with "Something is broken" (`Kind::Bug`): recent failures (when any), the
/// last minutes of whitelisted activity, and setup.
pub fn bug_text(recent: &Recent, failures: &Failures, now: u64, setup: &Setup) -> String {
    let mut t = String::new();
    let failed = failures.told(now);
    if !failed.is_empty() {
        t += &format!("RECENT FAILURES\n{failed}\n");
    }
    t += &format!("THE LAST MINUTES\n{}\n{}", recent.told(now), setup.told());
    cap_text(t)
}

/// The text that goes with an idea (`Kind::Idea`): one line, as tall in the card as what it says before.
pub fn feedback_text(setup: &Setup) -> String {
    setup.line()
}

/// What a report is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The browser crashed.
    Crash,
    /// A page's process did.
    Page,
    Bug,
    Idea,
}

impl Kind {
    pub fn feedback(self) -> bool {
        matches!(self, Kind::Bug | Kind::Idea)
    }
}

/// The most a person can write, in bytes. The inbox (`inbox/`) refuses more.
pub const MAX_NOTE: usize = 8_000;
const MAX_EMAIL: usize = 200;

/// Whether `c` can be seen, or is a space. An address copied from a page can hold others, such as a
/// zero-width space, which the inbox refuses.
pub fn seen(c: char) -> bool {
    c.is_alphanumeric() || c.is_ascii_graphic() || c == ' '
}

/// All that is sent: the kind, what the person wrote, and the text the card showed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub kind: Kind,
    pub note: String,
    pub email: String,
    pub text: String,
}

impl Report {
    /// Why it can't be sent as it is, in words for the person, and whether that is their address.
    pub fn problem(&self) -> Option<(&'static str, bool)> {
        let email = &self.email;
        if self.kind.feedback() && self.note.is_empty() {
            Some(("Write a few words first.", false))
        } else if self.note.len() > MAX_NOTE {
            Some(("That is too long to send. Please shorten it.", false))
        } else if !email.is_empty() && (email.len() > MAX_EMAIL || !email.chars().all(seen) || email.contains(char::is_whitespace) || !email.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.'))) {
            Some(("That email address does not look right.", true))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const SECRETS: [&str; 6] = ["margaux", "/Users/", "bank.example", "My diary", "hunter2", "Library/"];

    /// A crash file in the shape macOS writes, with something private in every place that has room.
    fn planted_for(pid: u32, proc_name: &str) -> String {
        let body = serde_json::json!({
            "pid": pid, "parentPid": 1, "procName": proc_name, "procPath": "/Users/margaux/Applications/Lointain.app/Contents/MacOS/lointain",
            "userID": 501, "crashReporterKey": "hunter2", "responsibleProc": "My diary",
            "exception": {"type": "EXC_BAD_ACCESS", "signal": "SIGSEGV", "subtype": "KERN_INVALID_ADDRESS bank.example"},
            "termination": {"namespace": "SIGNAL", "code": 11, "indicator": "hunter2", "byProc": "margaux", "reasons": ["https://bank.example/My diary"]},
            "asi": {"libsystem_c.dylib": ["abort: https://bank.example/hunter2"]},
            "vmRegionInfo": "0x10 is in /Users/margaux/Library/secret",
            "faultingThread": 0,
            "threads": [{"name": "My diary", "queue": "bank.example", "frames": [
                {"imageOffset": 4857632, "imageIndex": 0},
                {"imageOffset": 16, "imageIndex": 1, "symbol": "objc_msgSend"},
                {"imageOffset": 32, "imageIndex": 2, "symbol": "margaux_hook"},
                {"imageOffset": 48, "imageIndex": 99}
            ]}],
            "usedImages": [
                {"name": proc_name, "uuid": "65EA738A-81F5-3266-B185-DCE44BF92EAD", "path": "/Users/margaux/Lointain.app/lointain"},
                {"name": "libobjc.A.dylib", "path": "/usr/lib/libobjc.A.dylib"},
                {"name": "margaux-tool.dylib", "path": "/Users/margaux/Library/margaux-tool.dylib"}
            ]
        });
        format!("{{\"app_name\":\"{proc_name}\",\"bug_type\":\"bank.example\"}}\n{body}")
    }

    fn planted(pid: u32) -> String {
        planted_for(pid, "lointain")
    }

    fn running() -> Running {
        Running { pid: 7, started: 1000, version: "0.7.0".into() }
    }

    fn setup() -> Setup {
        Setup { version: "0.7.1".into(), macos: "26.6".into(), mac: "Mac15,10".into() }
    }

    #[test]
    fn a_report_holds_nothing_private_a_crash_file_or_the_log_was_given() {
        let recent = Recent::read("990 started\n995 https://bank.example/hunter2\n996 My diary\n997 tab.close\nmargaux\n");
        let crash = crashed(&running(), None, None, CrashFacts::read(&planted(7))).expect("proof");
        let text = crash_text(&crash, &recent, 1000, &setup());
        for s in SECRETS {
            assert!(!text.contains(s), "{s:?} in {text}");
        }
        for s in [
            "EXC_BAD_ACCESS SIGSEGV, main thread",
            "subtype KERN_INVALID_ADDRESS",
            "lointain + 0x4a1f20",
            "objc_msgSend",
            "2  other",
            "3  other",
            "65ea738a-",
            "-0:10  started",
            "-0:03  tab.close",
            "macOS 26.6",
            "Lointain 0.7.0",
            "Lointain 0.7.1",
        ] {
            assert!(text.contains(s), "{s:?} not in {text}");
        }
        assert!(!text.contains("termination SIGNAL 0xb"), "redundant signal termination should be suppressed: {text}");
        // When termination SIGNAL code differs from exception.signal, keep it.
        let mut mismatched = CrashFacts::read(&planted(7)).unwrap();
        mismatched.termination_code = "0x9".into();
        let mismatch_text = crash_text(&crashed(&running(), None, None, Some(mismatched)).unwrap(), &recent, 1000, &setup());
        assert!(mismatch_text.contains("termination SIGNAL 0x9"), "mismatched signal termination must be kept: {mismatch_text}");
        // What the last run left on disk is checked too.
        let told = |at: &str, version: &str| {
            crash_text(
                &crashed(
                    &Running { version: version.into(), ..running() },
                    Some(Panic { pid: 7, at: at.into(), when: 0, main_thread: true, version: String::new() }),
                    None,
                    None,
                )
                .unwrap(),
                &recent,
                1000,
                &setup(),
            )
        };
        assert!(told("app/src/lib.rs:1", "0.7.0").contains("panic at app/src/lib.rs:1"));
        assert!(told("serde-1.0.2/src/de/mod.rs:7", "0.7.0").contains("serde-1.0.2/src/de/mod.rs:7"));
        for (at, version) in [
            ("https://bank.example/hunter2", "My diary"),
            ("margaux/Library/Mail/plan.rs:3", "bank.example"),
            ("margaux/src/My diary.rs:3", "0.7.0.margaux"),
        ] {
            let odd = told(at, version);
            assert!(SECRETS.iter().all(|s| !odd.contains(s)), "{odd}");
        }
        // Page crash with planted renderer helper crash and private strings in status/error.
        let renderer = CrashFacts::read_helper(&planted_for(88, "lointain Helper (Renderer)")).expect("renderer");
        let page = page_text(
            Some("https://bank.example/My diary"),
            Some(11),
            Some("11"),
            Some(&renderer),
            &recent,
            1000,
            &setup(),
        );
        assert!(SECRETS.iter().all(|s| !page.contains(s)), "{page}");
        assert!(!page.contains("\n11\n"), "bare numeric error should not repeat exit code: {page}");
        assert!(page.contains("process Renderer helper") && page.contains("lointain Helper (Renderer) + 0x4a1f20"), "{page}");
        let page_secret_err = page_text(None, Some(11), Some("https://bank.example/hunter2"), None, &recent, 1000, &setup());
        assert!(SECRETS.iter().all(|s| !page_secret_err.contains(s)), "{page_secret_err}");

        // Bug report with planted failures.
        let mut failures = Failures::default();
        failures.add(995, Failure::WorkerPanic("https://bank.example/hunter2".into()));
        failures.add(996, Failure::CaughtPanic("app/src/state/mod.rs:42".into()));
        failures.add(997, Failure::HelperCrashed { process: ProcessKind::HelperGpu, exception: "https://bank.example".into(), signal: "SIGABRT".into() });
        failures.add(998, Failure::PageCrashed { status: Some("The page ran out of memory."), code: Some(9) });
        failures.add(999, Failure::Subsystem("startup.session"));
        let bug = bug_text(&recent, &failures, 1000, &setup());
        assert!(SECRETS.iter().all(|s| !bug.contains(s)), "{bug}");
        for s in ["RECENT FAILURES", "worker panic at an unknown place", "caught panic at app/src/state/mod.rs:42", "GPU helper crashed (SIGABRT)", "The page ran out of memory.", "saved session could not be read", "THE LAST MINUTES", "YOUR SETUP"] {
            assert!(bug.contains(s), "{s:?} not in {bug}");
        }
        // Failures older than an hour (e.g. startup problems) stay visible for the whole session.
        let later_bug = bug_text(&recent, &failures, 10_000, &setup());
        assert!(later_bug.contains("saved session could not be read") && later_bug.contains("-2:30:01"), "{later_bug}");
        // bug_type and termination.code reject non-numeric secrets.
        for bad in ["margaux", "hunter2", "bank.example", "309a", "12345"] {
            let f = planted(7).replace("bank.example", bad);
            assert!(CrashFacts::read(&f).unwrap().bug_type.is_empty(), "{bad}");
        }
        for bad in ["margaux", "hunter2", "bank.example", "309a"] {
            let f2 = planted(7).replace("\"code\":11", &format!("\"code\":\"{bad}\""));
            assert!(CrashFacts::read(&f2).unwrap().termination_code.is_empty(), "{bad}");
        }
    }

    #[test]
    fn only_a_crash_there_is_proof_of_is_one() {
        let r = running();
        let panic = |pid, main_thread| Some(Panic { pid, at: "app/src/lib.rs:1".into(), when: 0, main_thread, version: String::new() });
        let sig = |pid, signal: &str| Some(SignalCrash { pid, signal: signal.into(), when: 1005, version: String::new() });
        assert_eq!(crashed(&r, None, None, None), None, "a force quit or a power cut");
        assert_eq!(crashed(&r, panic(8, true), sig(8, "SIGSEGV"), CrashFacts::read(&planted(9))), None, "another process");
        assert_eq!(crashed(&r, panic(7, false), None, None), None, "worker panic alone does not prove main crash");
        assert_eq!(crashed(&r, None, sig(7, "https://bank.example"), None), None, "unknown signal is ignored");
        assert!(crashed(&r, panic(7, true), None, None).is_some());
        assert!(crashed(&r, None, sig(7, "SIGSEGV"), None).is_some());
        assert!(crashed(&r, None, None, CrashFacts::read(&planted(7))).is_some());
        assert_eq!(CrashFacts::read(&planted_for(7, "lointain Helper (Renderer)")), None);
        assert!(CrashFacts::read_helper(&planted_for(7, "lointain Helper (Renderer)")).is_some());
        assert!(CrashFacts::read_helper(&planted_for(7, "lointain Helper (GPU)")).is_some());
        assert_eq!(CrashFacts::read_any(&planted_for(7, "Safari")), None);
        assert_eq!(CrashFacts::read("not a crash file"), None);
    }

    #[test]
    fn signal_crash_line_parses_strictly() {
        assert_eq!(SignalCrash::parse_line("42 SIGSEGV 1700000000 0.7.0"), Some(SignalCrash { pid: 42, signal: "SIGSEGV".into(), when: 1700000000, version: "0.7.0".into() }));
        assert_eq!(SignalCrash::parse_line("42 SIGSEGV 1700000000 margaux"), Some(SignalCrash { pid: 42, signal: "SIGSEGV".into(), when: 1700000000, version: String::new() }));
        assert_eq!(SignalCrash::parse_line("42 SIGKILL 1700000000"), None);
        assert_eq!(SignalCrash::parse_line("42 margaux 1700000000"), None);
        assert_eq!(SignalCrash::parse_line("not-a-pid SIGABRT"), None);
    }

    #[test]
    fn guard_and_non_signal_termination_metadata_is_captured_safely() {
        let body = serde_json::json!({
            "pid": 7, "parentPid": 1, "procName": "lointain",
            "termination": {"namespace": "GUARD", "code": "0x2", "indicator": "/Users/margaux/secret"},
            "faultingThread": 0,
            "threads": [{"frames": []}],
            "usedImages": []
        });
        let raw = format!("{{\"app_name\":\"lointain\",\"bug_type\":\"309\"}}\n{body}");
        let facts = CrashFacts::read(&raw).expect("guard ips");
        assert_eq!(facts.bug_type, "309");
        assert_eq!(facts.parent_pid, Some(1));
        assert_eq!(facts.termination_namespace, "GUARD");
        assert_eq!(facts.termination_code, "0x2");
        let text = crash_text(&crashed(&running(), None, None, Some(facts)).unwrap(), &Recent::default(), 1000, &setup());
        assert!(text.contains("termination GUARD 0x2") && !text.contains("margaux"), "{text}");
    }

    #[test]
    fn a_panic_says_where_and_not_on_whose_mac() {
        assert_eq!(code_place("crates/app/src/state/mod.rs", 12), "app/src/state/mod.rs:12");
        assert_eq!(code_place("/Users/margaux/.cargo/git/checkouts/rune-1/2/crates/rune/src/el.rs", 3), "rune/src/el.rs:3");
        assert_eq!(code_place("/Users/margaux/x.rs", 3), "x.rs:3");
        assert_eq!(code_place("/src/x.rs", 3), "src/x.rs:3");
        assert_eq!(code_place("/Users/margaux/src/x.rs", 3), "src/x.rs:3");
    }

    #[test]
    fn the_same_word_is_written_once_in_a_while() {
        let mut r = Recent::default();
        assert!(r.add(10, "download"));
        assert!(!r.add(12, "download"));
        assert!(r.add(12, "tab.close"));
        assert!(r.add(15, "download"));
        assert!(r.add(16, "worker panic"));
        assert!(!r.add(99, "https://bank.example") && !r.add(99, "private.open") && !r.add(99, "private.end"));
        assert_eq!(Recent::read(&r.file()), r);
        assert_eq!(r.told(20), "  -0:10  download\n  -0:08  tab.close\n  -0:05  download\n  -0:04  worker panic\n");
        assert_eq!(r.told(9000), "nothing noted\n", "hours ago is not the last minutes");
    }

    #[test]
    fn a_report_says_why_it_cannot_go() {
        let r = |kind, note: &str, email: &str| Report { kind, note: note.into(), email: email.into(), text: String::new() }.problem().is_some();
        assert!(!r(Kind::Crash, "", ""));
        assert!(r(Kind::Bug, "", "") && !r(Kind::Idea, "x", ""));
        assert!(r(Kind::Crash, "", "me") && r(Kind::Crash, "", "me@x") && r(Kind::Crash, "", "a b@x.fr") && !r(Kind::Crash, "", "me@x.fr"));
        assert!(!r(Kind::Bug, &"x".repeat(MAX_NOTE), "") && r(Kind::Bug, &"x".repeat(MAX_NOTE + 1), ""));
    }

    proptest! {
        /// Whatever is in the log's file, only words of the code come out, and never too many.
        #[test]
        fn the_log_only_ever_says_words_of_the_code(lines in proptest::collection::vec("([0-9]{1,4} )?(started|tab\\.close|worker panic|[a-z./:]{0,12})", 0..200)) {
            let r = Recent::read(&lines.join("\n"));
            prop_assert!(r.0.len() <= RECENT_LINES);
            prop_assert!(r.0.iter().all(|(_, w)| known(w) == Some(*w)));
        }

        /// A crash file cut short or altered anywhere is read or refused, never a panic.
        #[test]
        fn a_broken_crash_file_does_no_harm(cut in 0usize..1600, junk in "[\\[\\]{}\",:a-z0-9]{0,6}") {
            let f = planted(7);
            let cut = cut.min(f.len());
            let _ = CrashFacts::read(&format!("{}{junk}{}", &f[..cut], &f[cut..]));
            let _ = CrashFacts::read(&f[..cut]);
            let _ = CrashFacts::read_helper(&f[..cut]);
        }
    }
}
