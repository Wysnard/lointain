//! The card in the page's corner that sends a crash report or feedback to the inbox (`inbox/`), and
//! how a start learns that the last run crashed. What a report may say is `lointain_core::report`'s.
//!
//! - After a crash the next start offers a report in full, beside the page, without taking the keys. It is offered
//!   once: closed, it waits under "Send feedback" until Lointain quits.
//! - "Read it all" shows the text itself, the same string that is sent. Nothing goes before Send.
//! - The wait for macOS's crash file and the sending are off the UI thread; the log is a few bytes, at
//!   most once a word in five seconds. A send that fails says so in the card, which keeps what was
//!   written. Once it goes it can't be called back, so no button says it can.

use crate::look::Text;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lointain_core::TabId;
use lointain_core::report::{self as rules, Crash, CrashFacts, Failure, Failures, Kind, Panic, ProcessKind, Recent, Report, Running, Setup, SignalCrash};
use lointain_engine::{Command, Event};
use lointain_ui::button::{Button, IconButton};
use lointain_ui::card::{self, hairline};
use lointain_ui::field::{Field, TextArea};
use lointain_ui::inputs::Segmented;
use lointain_ui::labels::Message;
use rune::{Cx, El, Family, Icon, Key, KeyEvent, LiveRegion, ScrollSpec, TextEdit, Tx, col, el, icon, row, text};

use crate::icons;
use crate::look::{Edges, Look};
use crate::state::State;

// ---- The last run -------------------------------------------------------------------------------

const RUNNING: &str = "last-run.json";
const PANIC: &str = "last-run.panic";
const SIGNAL: &str = "last-run.signal";
const RECENT: &str = "last-run.log";
/// How long macOS is given to write its crash file after a start. It mostly takes seconds, but a
/// busy Mac took two and a half minutes (2026-12-27).
const CRASH_FILE_WAIT: Duration = Duration::from_secs(600);
/// The same after a panic or fatal signal, which is proof already: give macOS a few seconds to
/// write its `.ips` file, then offer the report promptly so a throttled `ReportCrash` or quick quit
/// never hides the crash.
const PANIC_WAIT: Duration = Duration::from_secs(8);
/// The log's file is written afresh past this size, from the lines still kept.
const LOG_BYTES: u64 = 16 * 1024;

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Shared state between the process-wide panic hook and the UI's `poll()` loop.
struct PanicBridge {
    file: Mutex<Option<PathBuf>>,
    main_panicked: AtomicBool,
    worker_panicked: AtomicBool,
    /// `(main_thread, code_place)` events recorded by the panic hook.
    events: Mutex<Vec<(bool, String)>>,
}

static PANIC_BRIDGE: OnceLock<Arc<PanicBridge>> = OnceLock::new();

fn panic_bridge() -> Arc<PanicBridge> {
    PANIC_BRIDGE
        .get_or_init(|| {
            Arc::new(PanicBridge {
                file: Mutex::new(None),
                main_panicked: AtomicBool::new(false),
                worker_panicked: AtomicBool::new(false),
                events: Mutex::new(Vec::new()),
            })
        })
        .clone()
}

/// Installs the panic hook and async-signal-safe fatal signal handler as early as possible during
/// startup (before `engine::start`), without touching `last-run.json` so a second launch exiting
/// via Chromium's ProcessSingleton never clobbers the running instance's files.
pub fn install_early_hooks(dir: &Path) {
    let bridge = panic_bridge();
    if let Ok(mut f) = bridge.file.lock() {
        *f = Some(dir.join(PANIC));
    }
    install_panic_hook_once();
    install_signal_handlers(&dir.join(SIGNAL));
}

fn install_panic_hook_once() {
    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    let bridge = panic_bridge();
    let before = std::panic::take_hook();
    let main = std::thread::current().id();
    std::panic::set_hook(Box::new(move |info| {
        let is_main = std::thread::current().id() == main;
        let at = info.location().map_or_else(|| "unknown".into(), |l| rules::code_place(l.file(), l.line()));
        if is_main {
            bridge.main_panicked.store(true, Ordering::Relaxed);
            if let Ok(guard) = bridge.file.lock()
                && let Some(file) = guard.as_ref()
                && let Ok(bytes) = serde_json::to_vec(&Panic {
                    pid: std::process::id(),
                    at: at.clone(),
                    when: unix_now(),
                    main_thread: true,
                    version: env!("CARGO_PKG_VERSION").into(),
                })
            {
                let _ = std::fs::write(file, bytes);
            }
        } else {
            bridge.worker_panicked.store(true, Ordering::Relaxed);
        }
        if let Ok(mut q) = bridge.events.lock()
            && q.len() < rules::MAX_FAILURES
        {
            q.push((is_main, at));
        }
        before(info);
    }));
}

// ---- Async-signal-safe fatal signal capture -----------------------------------------------------

#[cfg(unix)]
mod sig {
    use super::*;

    const MAX_PATH: usize = 512;
    static mut SIGNAL_PATH: [u8; MAX_PATH] = [0; MAX_PATH];
    static SIGNAL_PATH_LEN: AtomicUsize = AtomicUsize::new(0);
    static SIGNAL_PID: AtomicU32 = AtomicU32::new(0);

    fn signal_name(sig: libc::c_int) -> Option<&'static [u8]> {
        match sig {
            libc::SIGSEGV => Some(b"SIGSEGV"),
            libc::SIGBUS => Some(b"SIGBUS"),
            libc::SIGABRT => Some(b"SIGABRT"),
            libc::SIGILL => Some(b"SIGILL"),
            libc::SIGFPE => Some(b"SIGFPE"),
            libc::SIGTRAP => Some(b"SIGTRAP"),
            _ => None,
        }
    }

    fn fmt_u64(mut n: u64, buf: &mut [u8; 24]) -> &[u8] {
        let mut i = buf.len();
        if n == 0 {
            i -= 1;
            buf[i] = b'0';
            return &buf[i..];
        }
        while n > 0 && i > 0 {
            i -= 1;
            buf[i] = b'0' + (n % 10) as u8;
            n /= 10;
        }
        &buf[i..]
    }

    /// Async-signal-safe fatal signal handler: writes `<pid> <SIGNAL> <when>\n` to `last-run.signal`
    /// using only POSIX async-signal-safe syscalls, then re-raises the signal with default
    /// disposition (`SA_RESETHAND`) so macOS's `ReportCrash` still writes the `.ips` file.
    extern "C" fn on_fatal_signal(sig: libc::c_int) {
        let path_len = SIGNAL_PATH_LEN.load(Ordering::Acquire);
        let pid = SIGNAL_PID.load(Ordering::Relaxed);
        if path_len > 0
            && pid > 0
            && let Some(name) = signal_name(sig)
        {
            // SAFETY: `SIGNAL_PATH` is written before `SIGNAL_PATH_LEN` is published with Release
            // and is NUL-terminated. Only async-signal-safe syscalls are invoked here.
            unsafe {
                let path_ptr = std::ptr::addr_of!(SIGNAL_PATH) as *const libc::c_char;
                let fd = libc::open(path_ptr, libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC, 0o600 as libc::c_uint);
                if fd >= 0 {
                    let mut out = [0u8; 64];
                    let mut pos = 0usize;
                    let mut push = |slice: &[u8]| {
                        let n = slice.len().min(out.len().saturating_sub(pos));
                        out[pos..pos + n].copy_from_slice(&slice[..n]);
                        pos += n;
                    };
                    let mut num = [0u8; 24];
                    push(fmt_u64(u64::from(pid), &mut num));
                    push(b" ");
                    push(name);
                    push(b" ");
                    let now = libc::time(std::ptr::null_mut());
                    push(fmt_u64(if now > 0 { now as u64 } else { 0 }, &mut num));
                    push(b" ");
                    push(env!("CARGO_PKG_VERSION").as_bytes());
                    push(b"\n");
                    let _ = libc::write(fd, out.as_ptr().cast(), pos);
                    let _ = libc::close(fd);
                }
            }
        }
        // SAFETY: `SA_RESETHAND` restored `SIG_DFL`, so `raise` terminates with the original signal
        // and lets macOS `ReportCrash` write the `.ips` file.
        unsafe {
            libc::raise(sig);
        }
    }

    pub fn install(path: &Path) {
        use std::os::unix::ffi::OsStrExt;
        let bytes = path.as_os_str().as_bytes();
        if bytes.is_empty() || bytes.len() >= MAX_PATH {
            return;
        }
        SIGNAL_PATH_LEN.store(0, Ordering::Release);
        SIGNAL_PID.store(std::process::id(), Ordering::Relaxed);
        // SAFETY: `SIGNAL_PATH_LEN` is 0 while we copy the NUL-terminated path into `SIGNAL_PATH`.
        unsafe {
            let dst = std::ptr::addr_of_mut!(SIGNAL_PATH) as *mut u8;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
            *dst.add(bytes.len()) = 0;
        }
        SIGNAL_PATH_LEN.store(bytes.len(), Ordering::Release);
        let signals = [libc::SIGSEGV, libc::SIGBUS, libc::SIGABRT, libc::SIGILL, libc::SIGFPE, libc::SIGTRAP];
        // SAFETY: `sigaction` with our async-signal-safe `on_fatal_signal`, `SA_RESETHAND`, and
        // `SA_ONSTACK` so stack overflow signals still run on the alternate stack.
        unsafe {
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = on_fatal_signal as *const () as usize;
            sa.sa_flags = libc::SA_RESETHAND | libc::SA_ONSTACK;
            libc::sigemptyset(&mut sa.sa_mask);
            for s in signals {
                libc::sigaction(s, &sa, std::ptr::null_mut());
            }
        }
    }
}

#[cfg(unix)]
fn install_signal_handlers(path: &Path) {
    sig::install(path);
}

#[cfg(not(unix))]
fn install_signal_handlers(_path: &Path) {}

/// This run's log, and the last run's crash if it had one.
pub struct LastRun {
    log: Option<Log>,
    crash: Option<Receiver<String>>,
    started: u64,
    bridge: Arc<PanicBridge>,
}

/// The macOS folders where `ReportCrash` and system diagnostics write `.ips` files.
fn diagnostic_folders() -> Vec<PathBuf> {
    let mut folders = Vec::new();
    if let Some(home) = std::env::home_dir() {
        let user = home.join("Library/Logs/DiagnosticReports");
        folders.push(user.join("Retired"));
        folders.insert(0, user);
    }
    folders.push(PathBuf::from("/Library/Logs/DiagnosticReports"));
    folders
}

/// Reads what the last run left, starts this run's own, and looks for proof of a crash on a thread
/// of its own. Call it once Chromium has started, when no other Lointain has this profile.
pub fn start(dir: &Path) -> LastRun {
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok();
    let mut left: Option<Running> = read(RUNNING).and_then(|t| serde_json::from_str(&t).ok());
    let panic: Option<Panic> = read(PANIC).and_then(|t| serde_json::from_str(&t).ok());
    let signal: Option<SignalCrash> = read(SIGNAL).and_then(|t| SignalCrash::parse_line(&t));
    let recent = Recent::read(&read(RECENT).unwrap_or_default());
    let now = unix_now();
    let my_pid = std::process::id();
    // If an early startup panic or fatal signal killed the previous process before `last-run.json`
    // was written, synthesize `Running` from that proof so the crash is still caught.
    if left.is_none() {
        if let Some(p) = panic.as_ref().filter(|p| p.pid != my_pid && p.main_thread) {
            left = Some(Running { pid: p.pid, started: p.when.saturating_sub(60), version: p.version.clone() });
        } else if let Some(s) = signal.as_ref().filter(|s| s.pid != my_pid) {
            left = Some(Running { pid: s.pid, started: s.when.saturating_sub(60), version: s.version.clone() });
        }
    }
    let me = Running { pid: my_pid, started: now, version: env!("CARGO_PKG_VERSION").into() };
    let _ = std::fs::remove_file(dir.join(PANIC));
    let _ = std::fs::remove_file(dir.join(SIGNAL));
    let _ = std::fs::remove_file(dir.join(RECENT));
    let _ = serde_json::to_vec(&me).map(|t| std::fs::write(dir.join(RUNNING), t));
    install_early_hooks(dir);
    let bridge = panic_bridge();
    let crash = left.filter(|_| available()).map(|left| {
        let (tx, rx) = channel();
        let folders = diagnostic_folders();
        std::thread::spawn(move || {
            let has_proof = panic.as_ref().is_some_and(|p| p.pid == left.pid && p.main_thread)
                || signal.as_ref().is_some_and(|s| s.pid == left.pid);
            let patience = if has_proof { PANIC_WAIT } else { CRASH_FILE_WAIT };
            if let Some((crash, end)) = find_crash(&left, panic, signal, &folders, patience) {
                let _ = tx.send(rules::crash_text(&crash, &recent, end, &setup()));
            }
            crate::hover_preview::wake_ui();
        });
        rx
    });
    // With nowhere to send a report, nothing is noted for one.
    LastRun { log: available().then(|| Log::new(dir.join(RECENT))).flatten(), crash, started: now, bridge }
}

/// The crash of the run that left `left`, and when it was: macOS writes its file a moment after, so
/// it is looked for until `patience` is over. A panic or fatal signal is proof enough, but the file
/// says more.
fn find_crash(left: &Running, panic: Option<Panic>, signal: Option<SignalCrash>, folders: &[PathBuf], patience: Duration) -> Option<(Crash, u64)> {
    let exact_time = panic
        .as_ref()
        .filter(|p| p.pid == left.pid && p.when > 0)
        .map(|p| p.when)
        .or_else(|| signal.as_ref().filter(|s| s.pid == left.pid && s.when > 0).map(|s| s.when));
    let began = std::time::Instant::now();
    loop {
        if let Some((facts, at)) = crash_file_in(left, folders) {
            return rules::crashed(left, panic, signal, Some(facts)).map(|c| (c, exact_time.unwrap_or(at)));
        }
        let (waited, left_to_wait) = (began.elapsed(), patience.saturating_sub(began.elapsed()));
        if left_to_wait.is_zero() {
            let at = exact_time.unwrap_or_else(unix_now);
            return rules::crashed(left, panic, signal, None).map(|c| (c, at));
        }
        std::thread::sleep(left_to_wait.min(Duration::from_secs(if waited.as_secs() < 30 { 1 } else { 5 })));
    }
}

/// macOS's crash file for that very process, written since it started, across all diagnostic folders.
fn crash_file_in(left: &Running, folders: &[PathBuf]) -> Option<(CrashFacts, u64)> {
    folders.iter().find_map(|folder| {
        std::fs::read_dir(folder).ok()?.flatten().find_map(|e| {
            let name = e.file_name();
            let name = name.to_str()?;
            if !name.starts_with("lointain-") || !name.ends_with(".ips") {
                return None;
            }
            let meta = e.metadata().ok()?;
            let at = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs();
            if at < left.started || meta.len() > 8 * 1024 * 1024 {
                return None;
            }
            let facts = CrashFacts::read(&std::fs::read_to_string(e.path()).ok()?)?;
            (facts.pid == left.pid).then_some((facts, at))
        })
    })
}

/// The newest macOS `.ips` file for a Lointain CEF helper process of `parent_pid`, written between
/// `since` and `until`.
fn find_helper_crash(folders: &[PathBuf], since: u64, until: Option<u64>, parent_pid: u32, only: Option<ProcessKind>) -> Option<(CrashFacts, u64)> {
    let mut best: Option<(CrashFacts, u64)> = None;
    for folder in folders {
        let Ok(entries) = std::fs::read_dir(folder) else { continue };
        for e in entries.flatten() {
            let name = e.file_name();
            let Some(name) = name.to_str() else { continue };
            let helper_name = (name.starts_with("lointain Helper") || name.starts_with("lointain_helper-")) && name.ends_with(".ips");
            if !helper_name {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            let Ok(at) = meta.modified().and_then(|m| m.duration_since(UNIX_EPOCH).map_err(std::io::Error::other)) else { continue };
            let at = at.as_secs();
            if at < since || until.is_some_and(|u| at > u) || meta.len() > 8 * 1024 * 1024 {
                continue;
            }
            if best.as_ref().is_some_and(|(_, prev)| at <= *prev) {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(e.path()) else { continue };
            let Some(facts) = CrashFacts::read_helper(&raw) else { continue };
            if facts.parent_pid != Some(parent_pid) {
                continue;
            }
            if only.is_some_and(|k| facts.process != k) {
                continue;
            }
            best = Some((facts, at));
        }
    }
    best
}

/// What Lointain did lately, on disk as it goes: a crash leaves no time to write it.
struct Log {
    path: PathBuf,
    file: std::fs::File,
    bytes: u64,
    recent: Recent,
}

impl Log {
    fn new(path: PathBuf) -> Option<Self> {
        let file = std::fs::File::create(&path).ok()?;
        let mut log = Log { path, file, bytes: 0, recent: Recent::default() };
        log.add("started");
        Some(log)
    }

    fn add(&mut self, word: &str) {
        let at = unix_now();
        if !self.recent.add(at, word) {
            return;
        }
        let mut out = Recent::line(at, word);
        if self.bytes > LOG_BYTES
            && let Ok(file) = std::fs::File::create(&self.path)
        {
            (self.file, self.bytes, out) = (file, 0, self.recent.file());
        }
        if self.file.write_all(out.as_bytes()).is_ok() {
            self.bytes += out.len() as u64;
        }
    }
}

/// What `e` is called in the log. Never what it holds.
pub fn word(e: &Event) -> Option<&'static str> {
    Some(match e {
        Event::Ready => "chromium ready",
        Event::Loaded(_) => "page loaded",
        Event::LoadFailed(..) => "page did not load",
        Event::Crashed(_) => "page crashed",
        Event::Closed(_) => "page closed",
        Event::OpenTab { .. } => "page opened a tab",
        Event::Download(_) => "download",
        Event::OpenUrl(_) => "link from another app",
        _ => return None,
    })
}

/// This Mac, as a report says it.
fn setup() -> Setup {
    let demo = std::env::args().any(|a| a == "--scene");
    let sys = |name: &std::ffi::CStr, shown: &str| if demo { shown.into() } else { sysctl(name).unwrap_or_else(|| "unknown".into()) };
    Setup { version: env!("CARGO_PKG_VERSION").into(), macos: sys(c"kern.osproductversion", "26.1"), mac: sys(c"hw.model", "Mac15,10") }
}

#[cfg(target_os = "macos")]
fn sysctl(name: &std::ffi::CStr) -> Option<String> {
    let mut buf = [0u8; 64];
    let mut len = buf.len();
    // SAFETY: `name` is a C string, and `buf` has room for the `len` bytes the call may write.
    let r = unsafe { libc::sysctlbyname(name.as_ptr(), buf.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0) };
    (r == 0).then(|| String::from_utf8_lossy(&buf[..len.min(buf.len())]).trim_end_matches('\0').to_string())
}

#[cfg(not(target_os = "macos"))]
fn sysctl(_: &std::ffi::CStr) -> Option<String> {
    None
}

// ---- Sending ------------------------------------------------------------------------------------

/// Where reports go: the address in `defaults/reports-url`, once there is an inbox. A dev build has
/// none but the one `LOINTAIN_REPORTS_URL` names, so no test ever writes in the real one.
fn inbox() -> Option<String> {
    if cfg!(debug_assertions) {
        return std::env::var("LOINTAIN_REPORTS_URL").ok().filter(|u| !u.is_empty());
    }
    let url = include_str!("../../../defaults/reports-url").trim();
    (!url.is_empty()).then(|| url.into())
}

/// Whether there is anywhere to send a report. Without, no part of Lointain offers it. A headless
/// run has the look of one that has.
pub fn available() -> bool {
    inbox().is_some() || cfg!(debug_assertions) && !crate::HAS_OVERLAY_WINDOWS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Sends `r` and waits for the inbox's answer.
fn send(url: &str, r: &Report) -> Result<(), String> {
    let agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).max_redirects(0).build().new_agent();
    match agent.post(url).header("Content-Type", "application/json").send(serde_json::to_string(r).unwrap_or_default()) {
        Ok(resp) if resp.status().is_success() => Ok(()),
        Err(ureq::Error::StatusCode(429)) => Err("The inbox takes no more reports for now. Try again later, or tomorrow.".into()),
        Err(ureq::Error::StatusCode(_)) | Ok(_) => Err("The report was not accepted. Your words are still here.".into()),
        Err(_) => Err("Could not send it. Check your connection and try again.".into()),
    }
}

/// How a report is sent: over the network, or by what a test puts here.
type Sender = fn(&Report) -> Result<(), String>;

fn over_the_network(r: &Report) -> Result<(), String> {
    inbox().map_or_else(|| Err("This build has no inbox to send to.".into()), |url| send(&url, r))
}

// ---- The card's state ---------------------------------------------------------------------------

/// One report, from the offer to its end.
pub struct Card {
    pub kind: Kind,
    /// The whole text is shown.
    pub reading: bool,
    pub note: TextEdit,
    pub email: TextEdit,
    /// What goes with their words. Made once: what is read is what is sent.
    text: String,
    /// Snapshot of the `Kind::Bug` diagnostic text so toggling Bug <-> Idea keeps "what is shown
    /// is what is sent" truthful.
    bug_text: Option<String>,
    has_failures: bool,
    has_stack: bool,
    /// For `Kind::Page` without a helper stack yet: `(status, code, error, crashed_at)` so clicking
    /// "Read it all" can pick up a renderer `.ips` file if macOS finished writing it meanwhile.
    page_retry: Option<(Option<String>, Option<i32>, Option<String>, Option<u64>)>,
    setup: String,
    sending: bool,
    pub problem: Option<String>,
    /// What the problem is with: a field, or the sending.
    pub fault: Fault,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Fault {
    #[default]
    Sending,
    Note,
    Email,
}

impl Card {
    pub fn new(kind: Kind, text: String) -> Self {
        let trimmed = text.trim_end().to_string();
        let has_failures = trimmed.contains("RECENT FAILURES\n");
        let has_stack = trimmed.contains(" + 0x") || trimmed.contains("panic at ");
        let bug_text = (kind == Kind::Bug).then(|| trimmed.clone());
        Card {
            kind,
            reading: false,
            note: TextEdit::new(""),
            email: TextEdit::new(""),
            text: trimmed,
            bug_text,
            has_failures,
            has_stack,
            page_retry: None,
            setup: setup().line(),
            sending: false,
            problem: None,
            fault: Fault::Sending,
        }
    }

    /// Switches between `Kind::Bug` and `Kind::Idea`, updating `text` so "Read it all" always
    /// matches what will be sent.
    fn set_feedback_kind(&mut self, kind: Kind) {
        if self.kind == kind || !kind.feedback() {
            return;
        }
        self.kind = kind;
        self.text = match kind {
            Kind::Idea => self.setup.clone(),
            Kind::Bug => self.bug_text.clone().unwrap_or_else(|| self.setup.clone()),
            _ => return,
        };
    }

    /// Made up, for the scenes.
    pub(crate) fn demo_feedback() -> Self {
        let recent = Recent::read("5 page loaded\n26 space.next\n79 download\n");
        Self::new(Kind::Bug, rules::bug_text(&recent, &Failures::default(), 100, &setup()))
    }

    pub(crate) fn demo_feedback_private() -> Self {
        Self::new(Kind::Bug, rules::bug_text(&Recent::default(), &Failures::default(), 100, &setup()))
    }

    pub(crate) fn demo_feedback_failures() -> Self {
        let recent = Recent::read("5 started\n26 worker panic\n79 helper crashed\n");
        let mut failures = Failures::default();
        failures.add(5, Failure::Subsystem("startup.session"));
        failures.add(26, Failure::WorkerPanic("app/src/files.rs:84".into()));
        failures.add(79, Failure::HelperCrashed { process: ProcessKind::HelperGpu, exception: "EXC_BAD_ACCESS".into(), signal: "SIGSEGV".into() });
        Self::new(Kind::Bug, rules::bug_text(&recent, &failures, 100, &setup()))
    }

    pub(crate) fn demo_signal_crash() -> Self {
        let recent = Recent::read("5 page loaded\n26 space.next\n99 split.end\n");
        let crash = Crash { version: env!("CARGO_PKG_VERSION").into(), panic: None, signal: Some("SIGSEGV".into()), facts: None };
        Self::new(Kind::Crash, rules::crash_text(&crash, &recent, 100, &setup()))
    }

    pub(crate) fn demo_page_helper() -> Self {
        let helper = CrashFacts {
            pid: 88,
            parent_pid: Some(1),
            process: ProcessKind::HelperRenderer,
            bug_type: "309".into(),
            exception: "EXC_BAD_ACCESS".into(),
            subtype: "KERN_INVALID_ADDRESS".into(),
            signal: "SIGSEGV".into(),
            termination_namespace: "SIGNAL".into(),
            termination_code: "0xb".into(),
            build: "65ea738a-81f5-3266-b185-dce44bf92ead".into(),
            main_thread: true,
            frames: vec!["lointain Helper (Renderer) + 0x12040".into(), "Chromium Embedded Framework + 0x9ab10".into()],
        };
        Self::new(
            Kind::Page,
            rules::page_text(
                Some("The page process crashed."),
                Some(11),
                None,
                Some(&helper),
                &Recent::read("5 page loaded\n26 space.next\n100 page crashed\n"),
                100,
                &setup(),
            ),
        )
    }

    pub(crate) fn demo_crash() -> Self {
        let frames = ["lointain + 0x4a1f20", "lointain + 0x49e0b8", "AppKit + 0x1c4d8  -[NSWindow close]", "lointain + 0x11c4d4"].map(String::from).to_vec();
        let facts = CrashFacts {
            pid: 1,
            parent_pid: Some(1),
            process: ProcessKind::Browser,
            bug_type: "309".into(),
            exception: "EXC_BAD_ACCESS".into(),
            subtype: "KERN_INVALID_ADDRESS".into(),
            signal: "SIGSEGV".into(),
            termination_namespace: "SIGNAL".into(),
            termination_code: "0xb".into(),
            build: "65ea738a-81f5-3266-b185-dce44bf92ead".into(),
            main_thread: true,
            frames,
        };
        let recent = Recent::read("5 page loaded\n26 space.next\n79 download\n99 split.end\n100 page closed\n");
        let crash = Crash { version: env!("CARGO_PKG_VERSION").into(), panic: None, signal: None, facts: Some(facts) };
        Self::new(Kind::Crash, rules::crash_text(&crash, &recent, 100, &setup()))
    }

    pub(crate) fn demo_page() -> Self {
        Self::new(
            Kind::Page,
            rules::page_text(
                Some("The page process crashed."),
                Some(11),
                None,
                None,
                &Recent::read("5 page loaded\n26 space.next\n100 page crashed\n"),
                100,
                &setup(),
            ),
        )
    }

    /// As long as one can be.
    pub(crate) fn demo_long() -> Self {
        let mut c = Self::demo_crash();
        c.text = c.text.lines().flat_map(|l| std::iter::repeat_n(l, if l.contains(" + ") { 12 } else if l.starts_with("  -") { 12 } else { 1 })).collect::<Vec<_>>().join("\n");
        c
    }

    pub fn report(&self) -> Report {
        Report { kind: self.kind, note: self.note.text.trim().into(), email: self.email.text.chars().filter(|c| rules::seen(*c)).collect::<String>().trim().into(), text: self.text.clone() }
    }

    fn written(&self) -> bool {
        !self.note.text.trim().is_empty() || !self.email.text.trim().is_empty()
    }
}

pub struct Reports {
    pub card: Option<Card>,
    /// A crash to offer once the card on screen is done.
    next: Option<Card>,
    /// Closed, not sent: the last crash, and feedback with words on it. Kept until Lointain quits,
    /// for "Send feedback" to bring back.
    crash_aside: Option<Card>,
    words_aside: Option<Card>,
    /// The same for a page that stopped working, for "Send a report" on its tab.
    page_aside: Option<Card>,
    log: Option<Log>,
    /// Whitelisted runtime failures observed in this session.
    failures: Failures,
    /// Earliest Unix second from which helper `.ips` files may be read.
    helper_since: u64,
    /// True once private browsing has been used in this run: disables scanning `DiagnosticReports`
    /// for helper `.ips` files so a late-written crash file from a private tab can never leak.
    had_private: bool,
    crash: Option<Receiver<String>>,
    answer: Option<Receiver<Result<(), String>>>,
    /// Shared bridge with the process-wide panic hook.
    bridge: Arc<PanicBridge>,
    pub sender: Sender,
    pub window: Option<rune::WindowHandle>,
    pub excluded: bool,
    pub attached: bool,
    pub overlay_rect: Option<[f64; 4]>,
    measured: Option<f32>,
    /// How tall the kind and the two fields are, as last laid out.
    fields: Option<f32>,
    /// How tall the collapsed "What will be sent" rows are, so "Read it all" never jumps.
    summary_h: Option<f32>,
    /// Its window has the keys; it is to be given them; when it took them.
    keys: bool,
    wants_keys: bool,
    /// The app went away with the keys on the card.
    away: bool,
    took_keys: Option<std::time::Instant>,
    nowhere: TextEdit,
}

impl Default for Reports {
    fn default() -> Self {
        Reports {
            card: None,
            next: None,
            crash_aside: None,
            words_aside: None,
            page_aside: None,
            log: None,
            failures: Failures::default(),
            helper_since: unix_now(),
            had_private: false,
            crash: None,
            answer: None,
            bridge: panic_bridge(),
            sender: over_the_network,
            window: None,
            excluded: false,
            attached: false,
            overlay_rect: None,
            measured: None,
            fields: None,
            summary_h: None,
            keys: false,
            wants_keys: false,
            away: false,
            took_keys: None,
            nowhere: TextEdit::new(""),
        }
    }
}

impl Reports {
    pub fn begin(&mut self, last: LastRun) {
        (self.log, self.crash, self.helper_since, self.bridge) = (last.log, last.crash, last.started, last.bridge);
    }

    /// Writes `word` in the log. Nothing is written while there is `private` browsing, on screen or
    /// not: what a page out of view did would tell of it.
    pub fn note(&mut self, private: bool, word: &str) {
        if private {
            self.had_private = true;
            return;
        }
        if let Some(log) = &mut self.log {
            log.add(word);
        }
    }

    /// Records a whitelisted non-fatal failure for this session. Silent during private browsing.
    pub fn record_failure(&mut self, private: bool, failure: Failure) {
        if private {
            self.had_private = true;
            return;
        }
        self.failures.add(unix_now(), failure);
    }

    /// Records a whitelisted startup or subsystem failure code (e.g. `"startup.session"`).
    pub fn record_subsystem_failure(&mut self, private: bool, code: &'static str) {
        if private {
            self.had_private = true;
            return;
        }
        let now = unix_now();
        if self.failures.add(now, Failure::Subsystem(code)) {
            let event = if code.starts_with("startup.") { "startup problem" } else { "agent failed" };
            self.note(false, event);
        }
    }

    /// Lointain quits: there is no crash to speak of at the next start.
    pub fn quit(&mut self, dir: &Path) {
        self.log = None;
        for f in [RUNNING, PANIC, SIGNAL, RECENT] {
            let _ = std::fs::remove_file(dir.join(f));
        }
    }

    /// The scene of a crash put aside, and feedback begun.
    pub(crate) fn put_aside_demo(&mut self) {
        self.crash_aside = self.card.replace(Card::demo_feedback());
    }

    fn recent(&self) -> Recent {
        self.log.as_ref().map(|l| l.recent.clone()).unwrap_or_default()
    }

    /// Offers `card`, or keeps a crash until the one on screen is done.
    fn show(&mut self, card: Card) {
        match &self.card {
            // Someone is writing: theirs stays.
            Some(on) if on.written() || on.sending => {
                if card.kind == Kind::Crash {
                    self.next = Some(card);
                }
            }
            // The offer waits where one that was closed does: feedback can be about it.
            Some(on) if on.kind == Kind::Crash => self.crash_aside = self.card.replace(card),
            _ => self.card = Some(card),
        }
        self.measured = None;
        self.summary_h = None;
    }
}

/// The last run crashed: offers to report it.
pub fn offer_crash(s: &mut State, text: String) {
    eprintln!("lointain: the last run crashed; a report is offered");
    s.reports.show(Card::new(Kind::Crash, text));
}

/// "Send feedback", from the bar, Settings or a key.
pub fn open_feedback(s: &mut State, tx: &mut Tx) {
    if !available() {
        s.notify("This build of Lointain cannot send feedback.");
        return;
    }
    // Check for any recent helper crash in this session (only when the user opens feedback, never
    // while idle) so GPU/Plugin/Renderer helper crashes appear in "Something is broken" reports.
    let private = s.b.private_space().is_some();
    if private {
        s.reports.had_private = true;
    } else if !s.reports.had_private && !s.bar_inline {
        let folders = diagnostic_folders();
        if let Some((h, at)) = find_helper_crash(&folders, s.reports.helper_since, None, std::process::id(), None)
            && !(h.process == ProcessKind::HelperRenderer && s.reports.failures.has_page_crash())
            && s.reports.failures.add(at, Failure::HelperCrashed { process: h.process, exception: h.exception, signal: h.signal })
        {
            s.reports.note(false, "helper crashed");
        }
    }
    // A card with words on it stays: closing it is the person's to do.
    if !s.reports.card.as_ref().is_some_and(|c| c.kind.feedback() || c.written() || c.sending) {
        let text = rules::bug_text(&s.reports.recent(), &s.reports.failures, unix_now(), &setup());
        let mut card = Card::new(Kind::Bug, text);
        if let Some(aside) = s.reports.words_aside.take() {
            (card.note, card.email) = (aside.note, aside.email);
            if aside.kind == Kind::Idea {
                card.set_feedback_kind(Kind::Idea);
            }
        }
        s.reports.show(card);
    }
    take_keys(s, tx);
    tx.animated();
}

/// "Send a report", on the page of a tab that stopped working.
pub fn open_page(s: &mut State, id: TabId, tx: &mut Tx) {
    let Some(rec) = s.pages.recovery(id) else { return };
    let private = s.b.private_space().is_some();
    let helper = if private {
        s.reports.had_private = true;
        None
    } else if !s.reports.had_private && !s.bar_inline {
        let folders = diagnostic_folders();
        let since = rec.crashed_at.map_or(s.reports.helper_since, |t| t.saturating_sub(5).max(s.reports.helper_since));
        let until = rec.crashed_at.map(|t| t + 120);
        find_helper_crash(&folders, since, until, std::process::id(), Some(ProcessKind::HelperRenderer)).map(|(f, _)| f)
    } else {
        None
    };
    let text = rules::page_text(
        rec.termination_status.as_deref(),
        rec.code,
        rec.error_name.as_deref(),
        helper.as_ref(),
        &s.reports.recent(),
        unix_now(),
        &setup(),
    );
    let mut card = Card::new(Kind::Page, text);
    if helper.is_none() && !private && !s.reports.had_private {
        card.page_retry = Some((rec.termination_status.clone(), rec.code, rec.error_name.clone(), rec.crashed_at));
    }
    if let Some(c) = s.reports.page_aside.take() {
        (card.note, card.email) = (c.note, c.email);
    }
    s.reports.show(card);
    take_keys(s, tx);
    tx.animated();
}

/// In one line, for the live checks.
pub(crate) fn describe(s: &State) -> String {
    let r = &s.reports;
    let card = r.card.as_ref().map(|c| format!("{:?} reading={} sending={} problem={:?}", c.kind, c.reading, c.sending, c.problem));
    format!("card={card:?} window={:?} shown={} measured={:?}", r.overlay_rect, r.attached, r.measured)
}

/// Closed, not sent. A crash can still be reported until Lointain quits, and a notice says so.
fn close(s: &mut State, tx: &mut Tx) {
    if let Some(c) = s.reports.card.take() {
        if c.kind == Kind::Crash {
            s.notify("You can still report the crash from Send feedback.");
            s.reports.crash_aside = Some(c);
        } else if c.kind.feedback() && c.written() {
            s.reports.words_aside = Some(c);
        } else if c.written() {
            s.reports.page_aside = Some(c);
        }
    }
    end(s, tx);
}

/// From the feedback card to the crash that was put aside. What was written stays for later.
fn back_to_crash(s: &mut State, tx: &mut Tx) {
    if let Some(crash) = s.reports.crash_aside.take() {
        s.reports.words_aside = s.reports.card.replace(crash).filter(Card::written);
        s.reports.measured = None;
        s.reports.summary_h = None;
        take_keys(s, tx);
        tx.animated();
    }
}

fn end(s: &mut State, tx: &mut Tx) {
    s.reports.card = s.reports.next.take();
    (s.reports.measured, s.reports.summary_h, s.reports.answer) = (None, None, None);
    give_back(s, tx);
    tx.animated();
}

pub(crate) fn submit(s: &mut State, tx: &mut Tx) {
    let sender = s.reports.sender;
    let Some(c) = s.reports.card.as_mut().filter(|c| !c.sending) else { return };
    let report = c.report();
    let problem = report.problem();
    c.problem = problem.map(|(why, _)| why.into());
    c.fault = problem.map_or(Fault::Sending, |(_, email)| if email { Fault::Email } else { Fault::Note });
    match c.fault {
        Fault::Email => tx.focus_when_shown(EMAIL, false),
        Fault::Note => tx.focus_when_shown(NOTE, false),
        Fault::Sending => {}
    }
    // The field that is wrong may be folded away behind the text.
    c.reading &= c.fault == Fault::Sending;
    if c.problem.is_none() {
        c.sending = true;
        let (done, answer) = channel();
        s.reports.answer = Some(answer);
        std::thread::spawn(move || {
            let _ = done.send(sender(&report));
            crate::hover_preview::wake_ui();
        });
    }
    tx.animated();
}

/// Takes what the threads found: a crash of the last run, caught/worker panics, the inbox's answer.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = false;
    let main_panicked = s.reports.bridge.main_panicked.load(Ordering::Relaxed)
        && s.reports.bridge.main_panicked.swap(false, Ordering::Relaxed);
    let worker_panicked = s.reports.bridge.worker_panicked.load(Ordering::Relaxed)
        && s.reports.bridge.worker_panicked.swap(false, Ordering::Relaxed);
    if main_panicked {
        // Lointain lived through a caught main-thread panic: take the crash-proof note back so the
        // next start does not falsely claim it crashed.
        let _ = std::fs::remove_file(s.dir.join(PANIC));
    }
    if main_panicked || worker_panicked {
        let drained: Vec<(bool, String)> = s.reports.bridge.events.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
        let private = s.b.private_space().is_some();
        for (is_main, at) in drained {
            if is_main {
                s.reports.record_failure(private, Failure::CaughtPanic(at));
                s.reports.note(private, "panic caught");
            } else {
                s.reports.record_failure(private, Failure::WorkerPanic(at));
                s.reports.note(private, "worker panic");
            }
        }
    }
    if let Some(rx) = &s.reports.crash {
        match rx.try_recv() {
            Ok(text) => {
                s.reports.crash = None;
                offer_crash(s, text);
                changed = true;
            }
            Err(TryRecvError::Disconnected) => s.reports.crash = None,
            Err(TryRecvError::Empty) => {}
        }
    }
    if let Some(rx) = &s.reports.answer {
        let answer = match rx.try_recv() {
            Err(TryRecvError::Empty) => return changed,
            Ok(a) => a,
            Err(TryRecvError::Disconnected) => Err("Could not send it. Try again.".into()),
        };
        s.reports.answer = None;
        changed = true;
        match answer {
            Ok(()) => {
                end(s, tx);
                s.notify_success("Sent. Thank you.");
            }
            Err(why) => {
                if let Some(c) = &mut s.reports.card {
                    (c.sending, c.problem) = (false, Some(why));
                }
            }
        }
    }
    changed
}

// ---- Keys ---------------------------------------------------------------------------------------

const NOTE: &str = "report-note";
const EMAIL: &str = "report-email";
/// A page that Chromium focuses by itself this soon after the card took the keys gives them back.
const GRAB: Duration = Duration::from_secs(3);

fn take_keys(s: &mut State, tx: &mut Tx) {
    s.reports.took_keys = Some(std::time::Instant::now());
    s.reports.wants_keys = !s.bar_inline;
    tx.focus_when_shown(NOTE, false);
}

/// Its window can be given the keys the person asked for, and has not been.
pub fn asks_for_keys(s: &mut State) -> bool {
    // The bar closes first: it is what the person asked from.
    s.reports.card.is_some() && !crate::want_bar_overlay(s) && std::mem::take(&mut s.reports.wants_keys)
}

/// Gives the keys back to the page, if the card has them.
fn give_back(s: &mut State, tx: &mut Tx) {
    let had = std::mem::take(&mut s.reports.keys) | std::mem::take(&mut s.reports.wants_keys);
    if s.bar_inline {
        tx.blur();
    }
    if !had || s.bar.open {
        return;
    }
    match s.b.current().active {
        Some(t) if !s.is_native_tab(t) => s.engine.send(Command::FocusPage(t.0)), // sweep: allow, needs the report's overlay window, which a headless run has none of
        _ => s.engine.send(Command::FocusUi), // sweep: allow, needs the report's overlay window, which a headless run has none of
    }
}

/// Its window has the keys, or has lost them. It keeps them only when the person asked, pressed it,
/// or comes back to the app they left while on it: macOS also gives them to a window by itself, as
/// when another goes away, and a crash report comes while they are typing in a page.
pub fn on_focus(s: &mut State, focused: bool, tx: &mut Tx) {
    s.reports.keys = focused;
    if focused {
        let back = std::mem::take(&mut s.reports.away);
        let asked = s.reports.took_keys.is_some_and(|at| at.elapsed() < GRAB);
        if s.engine.button_held() || s.engine.pressed_ago().is_some_and(|ago| ago < 0.5) {
            s.reports.took_keys = Some(std::time::Instant::now());
        } else if !asked && !back {
            give_back(s, tx);
        }
    } else {
        s.reports.away = !s.engine.app_active();
        tx.blur();
    }
    tx.instant();
}

/// A page has just taken the keys. True when the card gets them back: Chromium focused the page by
/// itself while it was loading, in the middle of what the person was typing.
pub fn page_took_keys(s: &mut State, tx: &mut Tx) -> bool {
    let recent = s.reports.took_keys.is_some_and(|at| at.elapsed() < GRAB);
    let clicked = s.engine.pressed_ago().zip(s.reports.took_keys).is_some_and(|(ago, at)| ago < at.elapsed().as_secs_f64());
    if s.reports.card.is_none() || !recent || clicked {
        return false;
    }
    let since = s.reports.took_keys;
    take_keys(s, tx);
    // Not a new start: a page that goes on taking them gets them in the end.
    s.reports.took_keys = since;
    tx.wake_after(Duration::ZERO);
    true
}

/// ⌘↩ sends. Escape closes a card with nothing written on it, and leaves one with words on it alone.
fn on_card_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(c) = &s.reports.card else { return false };
    match ev.key {
        Key::Escape if c.written() || c.sending => give_back(s, tx),
        Key::Escape => close(s, tx),
        Key::Enter if ev.mods.cmd => submit(s, tx),
        _ => return false,
    }
    true
}

/// A key in the card's own window. What it has no use for is the browser's.
pub fn on_window_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    on_card_key(s, ev, tx) || crate::on_key(s, ev, tx)
}

// ---- Where it stands ----------------------------------------------------------------------------

pub const WIDTH: f32 = 360.0;
pub const RADIUS: f32 = 15.0;
/// From the page's edges, as a notice is.
const EDGE: f32 = crate::toast::BOTTOM_INSET;

fn shown(s: &State) -> Option<&Card> {
    s.reports.card.as_ref().filter(|_| !s.welcome.open)
}

fn width(s: &State, page_w: f32) -> f32 {
    s.theme.tall(WIDTH).min(page_w - 2.0 * EDGE).max(200.0)
}

/// How far up from the page's foot it stands: over the agent's pill when that is in its way and
/// there is room for both.
fn lift(s: &State, page: [f32; 4], h: f32) -> f32 {
    let Some([x, y, w, _]) = crate::agent_pill::overlay_rect(s, page).map(|r| r.map(|v| v as f32)) else { return EDGE };
    let left = page[0] + page[2] - EDGE - width(s, page[2]);
    let up = page[1] + page[3] - y + 8.0;
    if x < left + width(s, page[2]) && x + w > left && up + h + EDGE <= page[3] { up.max(EDGE) } else { EDGE }
}

/// Its window over `page`, the page's place in the browser's window.
pub fn overlay_rect(s: &State, page: [f32; 4]) -> Option<[f64; 4]> {
    shown(s)?;
    // Until it is laid out once, about its size.
    let h = s.reports.measured.unwrap_or(440.0).min(page[3] - 2.0 * EDGE);
    let w = width(s, page[2]);
    Some([page[0] + page[2] - EDGE - w, page[1] + page[3] - lift(s, page, h) - h, w, h].map(|v| f64::from(v.round())))
}

/// How much of the page's width a notice leaves to it. None on a page too narrow for both.
pub fn beside(s: &State, page_w: f32) -> f32 {
    let w = width(s, page_w) + EDGE;
    if shown(s).is_some() && page_w - w >= 320.0 { w } else { 0.0 }
}

/// In its own window, which is as large as it is.
pub fn overlay_view(s: &State, cx: &mut Cx<State>) -> El {
    crate::motion::still(cx);
    let reduced = cx.system_reduced_motion();
    cx.reduced_motion(reduced);
    let l = crate::view::look(s);
    cx.focus_ring(2.0, 1.0, l.primary);
    let page = s.slot.unwrap_or_else(|| crate::initial_card_rect(s, crate::WINDOW));
    // From the lower corner: while its window grows to its size, the buttons stay in place.
    let Some(c) = shown(s) else { return el().w_full().h_full() };
    el().w_full().h_full().child(face(c, &l, width(s, page[2]), page[3] - 2.0 * EDGE, around(s, false)).pin(None, None, Some(0.0), Some(0.0)))
}

/// The same inside the main window, for headless runs.
pub fn inline_layer(s: &State, cx: &Cx<State>) -> Option<El> {
    let c = shown(s)?;
    let l = crate::view::look(s);
    let (win_w, win_h) = cx.window_size();
    let page = s.slot.unwrap_or_else(|| crate::initial_card_rect(s, (win_w, win_h)));
    let lift = lift(s, page, s.reports.measured.unwrap_or(0.0));
    let c = face(c, &l, width(s, page[2]), page[3] - 2.0 * EDGE, around(s, true));
    Some(el().key("report-layer").w_full().h_full().child(c.pin(None, None, Some(win_w - page[0] - page[2] + EDGE), Some(win_h - page[1] - page[3] + lift))))
}

// ---- Its look -----------------------------------------------------------------------------------

fn part(l: &Look, glyph: &'static Icon, title: &str, about: String) -> El {
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(text(title.to_string()).font(l.font(Text::Detail, 550.0)).color(l.foreground))
        .child(text(about).font(l.font(Text::Note, 440.0)).color(l.muted_foreground).wrap());
    row().w_full().gap(10.0).child(icon(glyph, 15.0).color(l.muted_foreground).mt(1.0).shrink_by(0.0)).child(words)
}

/// What goes with the person's words: named, or whole.
fn sent(c: &Card, l: &Look, text_h: f32, hold_h: Option<f32>, private: bool) -> El {
    let button = Button::new(l, if c.reading { "Show less" } else { "Read it all" }).small().press(|s: &mut State, tx: &mut Tx| {
        let recent = s.reports.recent();
        let helper_since = s.reports.helper_since;
        let can_scan = !s.reports.had_private && s.b.private_space().is_none() && !s.bar_inline;
        if let Some(c) = &mut s.reports.card {
            c.reading = !c.reading;
            // If macOS finished writing the renderer `.ips` after the card opened, refresh before
            // showing "Read it all" so what is shown is still what is sent.
            if c.reading
                && can_scan
                && let Some((ref status, code, ref err, crashed_at)) = c.page_retry
            {
                let folders = diagnostic_folders();
                let since = crashed_at.map_or(helper_since, |t| t.saturating_sub(5).max(helper_since));
                let until = crashed_at.map(|t| t + 120);
                if let Some((helper, _)) = find_helper_crash(&folders, since, until, std::process::id(), Some(ProcessKind::HelperRenderer)) {
                    c.text = rules::page_text(status.as_deref(), code, err.as_deref(), Some(&helper), &recent, unix_now(), &setup()).trim_end().into();
                    c.has_stack = true;
                    c.page_retry = None;
                }
            }
        }
        tx.animated();
    });
    let head = row()
        .w_full()
        .center_y()
        .child(text("What will be sent").font(l.font(Text::Detail, 600.0)).color(l.foreground).grow(1.0))
        .child(button.key("report-read").expanded(c.reading).controls("report-text"));
    let mut b = card::Card::new(l).inset(true).padding(12.0).gap(10.0).child(head);
    if c.reading {
        let mono = l.font(Text::Note, 450.0).family(Family::SystemMono).lh(l.tall(16.0));
        let whole = text(c.text.clone()).key("report-text").font(mono).color(l.foreground).wrap_anywhere().selectable(true);
        let mut block = col()
            .key("report-scroll")
            .w_full()
            .max_h(text_h)
            .px(10.0)
            .radius(l.t.radius.control)
            .fill(l.muted)
            .scroll(ScrollSpec::default())
            .scroll_edge_fade(14.0)
            .child(whole.py(8.0));
        if let Some(h) = hold_h {
            block = block.min_h(h);
        }
        b = b.child(block);
    } else {
        let mut rows = col().w_full().gap(10.0);
        if c.kind != Kind::Idea {
            rows = rows.on_layout(|s: &mut State, r: [f32; 4]| s.reports.summary_h = Some(r[3].ceil()));
        } else if let Some(h) = hold_h {
            rows = rows.min_h(h);
        }
        if c.kind == Kind::Crash {
            let about = if c.has_stack { "Where in Lointain it stopped" } else { "That Lointain stopped, and the signal" };
            rows = rows.child(part(l, &icons::RECOVERY_CRASHED, "The crash", about.into()));
        } else if c.kind == Kind::Page {
            rows = rows.child(part(l, &icons::RECOVERY_CRASHED, "The crash", "How the page stopped, not which page".into()));
        } else if c.kind == Kind::Bug && c.has_failures {
            rows = rows.child(part(l, &icons::RECOVERY_CRASHED, "Recent failures", "What went wrong in Lointain, not which pages".into()));
        }
        if c.kind != Kind::Idea {
            let about = if private { "Nothing is noted in private browsing" } else { "What Lointain was doing, not which pages" };
            rows = rows.child(part(l, &icons::HISTORY, "The last minutes", about.into()));
        }
        rows = rows.child(part(l, &icons::SETTINGS, "Your setup", c.setup.clone()));
        b = b.child(rows);
    }
    let promise = "No page addresses, titles or text typed in pages.";
    b.child(hairline(l)).child(text(promise).font(l.font(Text::Note, 500.0)).color(l.muted_foreground).wrap()).view()
}

/// What was wrong with a field is no longer said once it is being put right.
fn edited(field: Fault) -> impl Fn(&mut State, &mut Tx) {
    move |s, tx| {
        if let Some(c) = s.reports.card.as_mut().filter(|c| c.fault == field && c.problem.is_some()) {
            (c.problem, c.fault) = (None, Fault::Sending);
            tx.animated();
        }
    }
}

/// Fallback height of the block that the report's own text scrolls in, when the collapsed summary
/// has not yet been measured.
const TEXT_H: f32 = 113.0;
/// What is around that text in its box: the heading, the promise and the gaps.
const TEXT_AROUND: f32 = 122.0;

/// `crash`: one was put aside, and can be reported in place of this. `fields`: how tall the fields
/// are. `summary_h`: how tall the collapsed summary was, so expanding "Read it all" keeps the card
/// the exact same size. `room`: what there is for all of it.
fn form(c: &Card, l: &Look, crash: bool, fields: f32, summary_h: f32, room: f32, private: bool) -> El {
    // The text is the one thing that scrolls. Where a low window has no room for a few lines of it
    // beside the fields, they fold away while it is read.
    let room = room - l.tall(TEXT_AROUND);
    let some = (c.text.lines().count() as f32 * l.tall(16.0) + 16.0).min(summary_h);
    let fold = c.reading && room - fields - 10.0 < some;
    let text_h = if fold { room.max(48.0) } else { summary_h };
    let hold_h = (!fold && c.kind == Kind::Idea).then_some(summary_h);
    if fold {
        return sent(c, l, text_h, None, private);
    }
    let mut f = col().key("report-fields").w_full().gap(10.0).on_layout(|s: &mut State, r: [f32; 4]| s.reports.fields = Some(r[3].ceil()));
    if c.kind.feedback() {
        let pick = |s: &mut State, v: &'static str, tx: &mut Tx| {
            if v == "crash" {
                return back_to_crash(s, tx);
            }
            if let Some(c) = &mut s.reports.card {
                c.set_feedback_kind(if v == "idea" { Kind::Idea } else { Kind::Bug });
            }
            tx.animated();
        };
        f = f.child(Segmented::new(l, "report-kind").options([("bug", if crash { "A problem" } else { "Something is broken" }), ("idea", "An idea")].into_iter().chain(crash.then_some(("crash", "The last crash")))).current(if c.kind == Kind::Idea { "idea" } else { "bug" }).stretch(true).disabled(c.sending).pick(pick));
    }
    let hint = match c.kind {
        Kind::Idea => "What would you like?",
        Kind::Bug => "What happened?",
        _ => "What were you doing? (optional)",
    };
    let f = f.child(TextArea::new(l, NOTE, "Your words", &c.note).placeholder(hint).lines(3).error(c.problem.is_some() && c.fault == Fault::Note).disabled(c.sending).on_key(on_card_key).on_change(edited(Fault::Note)).edit(|s: &mut State| note_of(s)).w_full())
        .child(Field::new(l, EMAIL, "Your email", &c.email).placeholder("Email, if you want an answer (optional)").error(c.problem.is_some() && c.fault == Fault::Email).disabled(c.sending).on_key(on_card_key).on_change(edited(Fault::Email)).edit(|s: &mut State| email_of(s)).w_full());
    col().w_full().gap(10.0).child(f).child(sent(c, l, text_h, hold_h, private))
}

/// The card's own text, or nowhere: an edit can arrive as the card closes.
fn note_of(s: &mut State) -> &mut TextEdit {
    let Reports { card, nowhere, .. } = &mut s.reports;
    card.as_mut().map_or(nowhere, |c| &mut c.note)
}

fn email_of(s: &mut State) -> &mut TextEdit {
    let Reports { card, nowhere, .. } = &mut s.reports;
    card.as_mut().map_or(nowhere, |c| &mut c.email)
}

/// What the card says of the rest of Lointain.
struct Around {
    /// The last session was restored.
    back: bool,
    /// A crash was put aside.
    crash: bool,
    /// `Reports::fields`.
    fields: f32,
    /// `Reports::summary_h`.
    summary_h: f32,
    private: bool,
    inline: bool,
}

fn around(s: &State, inline: bool) -> Around {
    Around {
        back: s.config().restore_session,
        crash: s.reports.crash_aside.is_some(),
        fields: s.reports.fields.unwrap_or(s.theme.tall(112.0)),
        summary_h: s.reports.summary_h.unwrap_or(s.theme.tall(TEXT_H)),
        private: s.b.private_space().is_some(),
        inline,
    }
}

fn face(c: &Card, l: &Look, w: f32, max_h: f32, Around { back, crash, fields, summary_h, private, inline }: Around) -> El {
    let title = if c.kind.feedback() { "Send feedback" } else if c.kind == Kind::Page { "Send a report" } else { "Lointain crashed" };
    let head = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .shrink_by(0.0)
        .child(text(title).key("report-title").role("heading").font(l.font(Text::Title, 620.0)).color(l.foreground).grow(1.0))
        .child(IconButton::new(l, &icons::CLOSE, "Close").small().disabled(c.sending).press(close).key("report-close"));
    let mut b = col()
        .key("report-card")
        .role("dialog")
        .label(title)
        .live_region(LiveRegion::Polite)
        .w(w)
        .max_h(max_h)
        .padding(14.0)
        .gap(12.0)
        .radius(RADIUS)
        .fill(l.card)
        .border(1.0, l.border)
        .on_key(on_card_key)
        .on_layout_tx(|s: &mut State, r: [f32; 4], tx: &mut Tx| {
            let h = Some(r[3].ceil());
            if s.reports.measured != h {
                s.reports.measured = h;
                // Its window has to follow at once: only the frame loop moves it, and nothing else
                // wakes that after a press in here. Until then the card's top is cut off.
                tx.wake_after(Duration::ZERO);
                crate::hover_preview::wake_ui();
            }
        });
    if inline {
        b = b.shade(l.shadow_float);
    }
    b = b.child(head);
    if c.kind == Kind::Crash {
        b = b.child(text(if back { "Your tabs are back. A report helps us fix it." } else { "A report helps us fix it." }).font(l.font(Text::Body, 440.0).lh(l.tall(19.0))).color(l.muted_foreground).wrap().w_full().shrink_by(0.0));
    }
    // On a low window the middle scrolls: the buttons are always in reach.
    // What the title, the line under it, a problem and the buttons take is left out of its height.
    let rest = l.tall(118.0 + if c.kind == Kind::Crash { 32.0 } else { 0.0 } + c.problem.as_ref().map_or(0.0, |why| if why.len() < 48 { 47.0 } else { 68.0 }));
    b = b.child(col().key("report-form").w_full().max_h((max_h - rest).max(80.0)).scroll(ScrollSpec::default()).scroll_edge_fade(18.0).child(form(c, l, crash, fields, summary_h, max_h - rest, private)));
    if let Some(why) = &c.problem {
        b = b.child(Message::new(l, why.clone()).error(true).view().key("report-problem").shrink_by(0.0));
    }
    let label = if c.sending { "Sending\u{2026}" } else if c.problem.is_some() && c.fault == Fault::Sending { "Try again" } else if c.kind.feedback() { "Send" } else { "Send report" };
    let bar = row()
        .w_full()
        .gap(8.0)
        .shrink_by(0.0)
        .child(el().grow(1.0))
        .child(Button::new(l, if c.kind == Kind::Crash { "Don\u{2019}t send" } else { "Cancel" }).disabled(c.sending).press(close).key("report-cancel"))
        .child(Button::new(l, label).primary().disabled(c.sending).press(submit).key("report-send"));
    b.child(bar)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lointain-report-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn ips(pid: u32, process: &str) -> String {
        format!("{{}}\n{{\"pid\":{pid},\"parentPid\":1,\"procName\":\"{process}\",\"exception\":{{\"type\":\"EXC_CRASH\",\"signal\":\"SIGABRT\"}},\"faultingThread\":0}}")
    }

    /// A panic Lointain lived through is no crash: the frame loop that goes on takes the note back
    /// and records the caught panic as a session failure instead.
    #[test]
    fn a_panic_it_lived_through_leaves_no_note_and_records_failure() {
        let mut s = State::demo();
        s.dir = folder("lived");
        s.reports.bridge = Arc::new(PanicBridge {
            file: Mutex::new(None),
            main_panicked: AtomicBool::new(true),
            worker_panicked: AtomicBool::new(true),
            events: Mutex::new(vec![(true, "app/src/lib.rs:10".into()), (false, "app/src/files.rs:20".into())]),
        });
        std::fs::write(s.dir.join(PANIC), "{}").unwrap();
        let mut rt = rune::Runtime::new(s, |_: &State, _: &mut Cx<State>| el(), (100.0, 100.0), rune::Env::new(true, 1.0));
        rt.update(|s, tx| {
            poll(s, tx);
        });
        assert!(!rt.state.dir.join(PANIC).exists());
        let text = rules::bug_text(&rt.state.reports.recent(), &rt.state.reports.failures, unix_now(), &setup());
        assert!(text.contains("caught panic at app/src/lib.rs:10"), "{text}");
        assert!(text.contains("worker panic at app/src/files.rs:20"), "{text}");
    }

    /// Only a crash file of that very process, written since it started, is proof. A force quit
    /// leaves none, and neither does another process that crashed meanwhile. Retired folders are
    /// searched too.
    #[test]
    fn a_crash_is_found_by_its_own_file_only() {
        let d = folder("find");
        let retired = d.join("Retired");
        std::fs::create_dir_all(&retired).unwrap();
        let folders = vec![d.clone(), retired.clone()];
        let left = Running { pid: 41, started: unix_now() - 60, version: "0.7.0".into() };
        let find = |left: &Running| find_crash(left, None, None, &folders, Duration::ZERO);
        std::fs::write(d.join("lointain-1.ips"), ips(40, "lointain")).unwrap();
        std::fs::write(d.join("lointain Helper-2.ips"), ips(41, "lointain")).unwrap();
        std::fs::write(d.join("lointain-3.ips"), ips(41, "lointain Helper")).unwrap();
        std::fs::write(d.join("lointain-4.ips"), "cut short").unwrap();
        assert!(find(&left).is_none());
        std::fs::write(retired.join("lointain-5.ips"), ips(41, "lointain")).unwrap();
        assert_eq!(find(&left).unwrap().0.facts.unwrap().signal, "SIGABRT");
        assert!(find(&Running { started: unix_now() + 60, ..left }).is_none(), "older than the run");
    }

    /// A fatal signal note proves a crash even when macOS wrote no `.ips` file.
    #[test]
    fn a_fatal_signal_note_proves_a_crash_without_ips() {
        let d = folder("signal");
        let left = Running { pid: 41, started: unix_now() - 60, version: "0.7.0".into() };
        let sig = SignalCrash::parse_line(&format!("41 SIGSEGV {}", unix_now() - 5)).unwrap();
        let (crash, _) = find_crash(&left, None, Some(sig), &[d], Duration::ZERO).expect("signal proof");
        assert_eq!(crash.signal.as_deref(), Some("SIGSEGV"));
        let text = rules::crash_text(&crash, &Recent::default(), unix_now(), &setup());
        assert!(text.contains("signal SIGSEGV"), "{text}");
    }

    /// Helper `.ips` crashes (Renderer and GPU) are discovered only for this process's `parentPid`
    /// and within the time window, never from another build or before private browsing ended.
    #[test]
    fn helper_crashes_are_found_by_kind() {
        let d = folder("helper");
        let since = unix_now() - 60;
        std::fs::write(d.join("lointain Helper (GPU)-1.ips"), ips(90, "lointain Helper (GPU)")).unwrap();
        std::fs::write(d.join("lointain Helper (Renderer)-2.ips"), ips(91, "lointain Helper (Renderer)")).unwrap();
        assert!(find_helper_crash(&[d.clone()], since, None, 999, None).is_none(), "other parentPid ignored");
        let (ren, _) = find_helper_crash(&[d.clone()], since, Some(unix_now() + 60), 1, Some(ProcessKind::HelperRenderer)).expect("renderer");
        assert_eq!(ren.process, ProcessKind::HelperRenderer);
        let (gpu, _) = find_helper_crash(&[d.clone()], since, None, 1, Some(ProcessKind::HelperGpu)).expect("gpu");
        assert_eq!(gpu.process, ProcessKind::HelperGpu);
        assert!(find_helper_crash(&[d], unix_now() + 2, None, 1, None).is_none(), "before private_ended_at ignored");
    }

    /// macOS writes the file a moment after the crash: a quick relaunch still finds it.
    #[test]
    fn a_crash_file_that_comes_late_is_waited_for() {
        let d = folder("late");
        let left = Running { pid: 41, started: unix_now() - 60, version: "0.7.0".into() };
        let at = d.join("lointain-1.ips");
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            std::fs::write(at, ips(41, "lointain")).unwrap();
        });
        assert!(find_crash(&left, None, None, &[d], Duration::from_secs(5)).is_some());
    }

    #[test]
    fn a_quit_leaves_nothing_and_private_browsing_is_not_written() {
        let d = folder("quit");
        let mut r = Reports { log: Log::new(d.join(RECENT)), ..Default::default() };
        std::fs::write(d.join(RUNNING), "{}").unwrap();
        std::fs::write(d.join(SIGNAL), "1 SIGSEGV 10").unwrap();
        r.note(true, "tab.close");
        r.note(false, "tab.pin");
        r.record_subsystem_failure(true, "startup.session");
        r.record_subsystem_failure(false, "startup.config");
        let log = std::fs::read_to_string(d.join(RECENT)).unwrap();
        assert!(log.contains("started") && log.contains("tab.pin") && log.contains("startup problem") && !log.contains("tab.close"), "{log}");
        assert_eq!(r.failures.len(), 1);
        assert!(r.had_private, "private browsing permanently disables helper .ips scanning for this run");
        r.quit(&d);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
    }

    #[test]
    fn the_log_stays_small() {
        let d = folder("small");
        let mut log = Log::new(d.join(RECENT)).unwrap();
        for i in 0..3000u64 {
            let word = lointain_core::commands::Action::ALL[i as usize % 60].id();
            log.recent = Recent::default();
            log.add(word);
        }
        assert!(std::fs::metadata(d.join(RECENT)).unwrap().len() < LOG_BYTES + 200);
    }

    /// The request holds the kind, their words and the very text the card shows, and nothing else;
    /// what the inbox answers comes back as words for the person.
    #[test]
    fn what_is_sent_is_what_was_shown() {
        use std::io::Read;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/reports", server.local_addr().unwrap());
        let got = std::thread::spawn(move || {
            let mut bodies = vec![];
            for status in ["201 Created", "429 Too Many Requests", "400 Bad Request"] {
                let (mut c, _) = server.accept().unwrap();
                let mut all = vec![];
                let mut buf = [0; 4096];
                let body = loop {
                    let n = c.read(&mut buf).unwrap();
                    all.extend_from_slice(&buf[..n]);
                    let t = String::from_utf8_lossy(&all).to_string();
                    let Some((head, body)) = t.split_once("\r\n\r\n") else { continue };
                    let len: usize = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length: ").map(str::to_string)).unwrap().parse().unwrap();
                    if body.len() >= len {
                        break body.to_string();
                    }
                };
                bodies.push(body);
                c.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
            }
            bodies
        });
        let mut card = Card::demo_crash();
        card.note = TextEdit::new("  it closed ");
        let r = card.report();
        assert_eq!(send(&url, &r), Ok(()));
        assert!(send(&url, &r).unwrap_err().contains("no more reports"));
        assert!(send(&url, &r).unwrap_err().contains("still here"));
        assert!(send("http://127.0.0.1:1/reports", &r).unwrap_err().contains("connection"));
        let body: serde_json::Value = serde_json::from_str(&got.join().unwrap()[0]).unwrap();
        assert_eq!(body, serde_json::json!({"kind": "crash", "note": "it closed", "email": "", "text": card.text}));
    }
}
