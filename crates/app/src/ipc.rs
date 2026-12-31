//! Live Unix-socket IPC server and page-automation state machine for the `lointain` CLI.
//!
//! Trust model. The socket is the owner's alone: it sits in a 0700 folder, is itself 0600, and a
//! connection from another user id is closed unanswered (`getpeereid`). Anything that reaches it
//! as the same user is the person and may act on any tab or folder, as the bar can. An agent run
//! is narrower: `folders new --agent` draws it a token (256 bits from the OS), and a request
//! wrapped in `AsAgent` with that token reaches only the run's own folder and the tabs in it
//! (`lointain_core::agent_run`). A wrong, expired or foreign token gets one answer
//! (`agent_run::REFUSED`) that never says whether a folder or tab exists. Tokens live in
//! `State::runs` only: never saved, never logged, and gone when the run is handed back, stopped,
//! taken over by the person, or the browser quits.
//!
//! A run's words and question (`folders say|ask|done|stop`) go through the same gate. `ask` holds
//! its connection until a person answers (`wait_for_a_person`); every other way it ends is in
//! `agent_rows`, and a caller that goes takes its question with it.
//!
//! Idle frames pay only two atomic loads (zero locks, zero syscalls, zero redraws), keeping the
//! perf gate completely untouched.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use lointain_core::cli::{
    CdpKeySpec, FolderCmd, FolderInfo, IpcRequest, IpcResponse, SpaceInfo, StatusInfo, TabInfo, WaitSpec, focus_target_js, parse_key_combo,
    resolve_target_js, scroll_js, snapshot_js, state_js, text_js, wait_condition_js,
};
use lointain_core::agent_row::Verb;
use lointain_core::commands::Action;
use lointain_core::url::{self, Typed};
use lointain_core::{SpaceColor, TabId};
use lointain_engine::Command;
use rune::Tx;

use crate::state::State;

// ---- Socket paths, permissions and the peer's user -------------------------------------------

/// Safe byte ceiling for `sockaddr_un.sun_path` across macOS (104 incl. NUL) and Linux (108).
pub const MAX_UNIX_SOCKET_BYTES: usize = 100;

fn current_uid() -> u32 {
    #[allow(unsafe_code)]
    {
        unsafe extern "C" {
            fn getuid() -> u32;
        }
        unsafe { getuid() }
    }
}

/// The user id on the other end of a Unix-socket connection, from the kernel.
#[cfg(target_os = "macos")]
fn peer_uid(stream: &UnixStream) -> Option<u32> {
    use std::os::fd::AsRawFd;
    #[allow(unsafe_code)]
    {
        unsafe extern "C" {
            fn getpeereid(fd: i32, uid: *mut u32, gid: *mut u32) -> i32;
        }
        let (mut uid, mut gid) = (u32::MAX, u32::MAX);
        let rc = unsafe { getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
        (rc == 0).then_some(uid)
    }
}

/// The same on Linux, where the headless tests run in CI and `getpeereid` does not exist.
#[cfg(target_os = "linux")]
fn peer_uid(stream: &UnixStream) -> Option<u32> {
    use std::os::fd::AsRawFd;
    let mut cred = libc::ucred { pid: 0, uid: u32::MAX, gid: u32::MAX };
    let mut len = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `cred` and `len` live through the call, and `len` is the size of `cred`.
    #[allow(unsafe_code)]
    let rc = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut cred).cast(), &mut len) };
    (rc == 0).then_some(cred.uid)
}

/// 32 bytes from the OS's random source, for an agent run's token.
pub(crate) fn run_secret() -> Option<[u8; 32]> {
    let mut buf = [0u8; 32];
    #[allow(unsafe_code)]
    {
        unsafe extern "C" {
            fn getentropy(buf: *mut u8, len: usize) -> i32;
        }
        let rc = unsafe { getentropy(buf.as_mut_ptr(), buf.len()) };
        (rc == 0).then_some(buf)
    }
}

/// Canonicalizes `path` (or its deepest existing ancestor plus remaining tail components) so
/// app and CLI compute the exact same real directory path before length checks and hashing,
/// across symlinks (e.g. symlinked `LOINTAIN_HOME` or `/var` vs `/private/var`) and before the
/// leaf directory is created.
fn stable_dir_key(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map(|c| c.join(path)).unwrap_or_else(|_| path.to_path_buf())
    };
    let mut cur = abs.as_path();
    let mut tail = Vec::new();
    loop {
        if let Ok(canon) = cur.canonicalize() {
            let mut out = canon;
            for comp in tail.into_iter().rev() {
                out.push(comp);
            }
            return out;
        }
        let Some(name) = cur.file_name() else {
            return abs;
        };
        tail.push(name.to_os_string());
        match cur.parent() {
            Some(p) if !p.as_os_str().is_empty() => cur = p,
            _ => return abs,
        }
    }
}

fn fnv1a_64(seed: u64, parts: &[&[u8]]) -> u64 {
    let mut h = seed;
    for part in parts {
        for &b in *part {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= 0xff;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Returns macOS's OS-managed per-user temp directory (`_CS_DARWIN_USER_TEMP_DIR`, canonicalized)
/// without reading `TMPDIR`, so processes launched with different `TMPDIR` values still compute
/// the exact same deterministic fallback runtime directory.
#[cfg(target_os = "macos")]
fn darwin_user_temp_dir() -> Option<PathBuf> {
    #[allow(unsafe_code)]
    {
        const CS_DARWIN_USER_TEMP_DIR: std::ffi::c_int = 65537;
        unsafe extern "C" {
            fn confstr(name: std::ffi::c_int, buf: *mut std::ffi::c_char, len: usize) -> usize;
        }
        let len = unsafe { confstr(CS_DARWIN_USER_TEMP_DIR, std::ptr::null_mut(), 0) };
        if len <= 1 {
            return None;
        }
        let mut buf = vec![0u8; len];
        let written = unsafe { confstr(CS_DARWIN_USER_TEMP_DIR, buf.as_mut_ptr().cast(), buf.len()) };
        if written == 0 || written > buf.len() {
            return None;
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(written.saturating_sub(1));
        let s = std::ffi::OsStr::from_bytes(&buf[..end]);
        if s.is_empty() {
            return None;
        }
        Some(stable_dir_key(Path::new(s)))
    }
}

fn uid_tmp_runtime_dir() -> PathBuf {
    stable_dir_key(Path::new("/tmp")).join(format!("ltn-{}", current_uid()))
}

fn short_socket_dir(filename_len: usize) -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(base) = darwin_user_temp_dir() {
        let per_user = base.join("ltn");
        if per_user.as_os_str().as_bytes().len() + 1 + filename_len <= MAX_UNIX_SOCKET_BYTES {
            return per_user;
        }
    }
    uid_tmp_runtime_dir()
}

fn is_fallback_runtime_dir(dir: &Path) -> bool {
    if dir == uid_tmp_runtime_dir() {
        return true;
    }
    #[cfg(target_os = "macos")]
    if let Some(base) = darwin_user_temp_dir()
        && dir == base.join("ltn")
    {
        return true;
    }
    false
}

fn fit_socket_path(prefix: char, config_dir: &Path, rel_segments: &[&str], extra: &str) -> PathBuf {
    // Always canonicalize `config_dir` first so symlinked profiles (short or long) agree on both
    // length checks and hashed fallback paths with their real target directory.
    let key = stable_dir_key(config_dir);
    let mut preferred = key.clone();
    for seg in rel_segments {
        preferred.push(seg);
    }
    if preferred.as_os_str().as_bytes().len() <= MAX_UNIX_SOCKET_BYTES {
        return preferred;
    }
    let key_bytes = key.as_os_str().as_bytes();
    let pfx = [prefix as u8];
    let h1 = fnv1a_64(0xcbf2_9ce4_8422_2325, &[&pfx, key_bytes, extra.as_bytes()]);
    let h2 = fnv1a_64(0xaf63_dc4c_8601_ec8c, &[extra.as_bytes(), key_bytes, &pfx]);
    let filename = format!("{prefix}-{h1:016x}{:08x}.sock", (h2 >> 32) as u32);
    short_socket_dir(filename.len()).join(filename)
}

/// Ensures the parent directory for `socket_path` exists, is a real directory (not a symlink),
/// and is owned by the current user, and that `socket_path` itself is not a symlink.
/// Enforces strict `0o700` permissions on fallback runtime directories.
pub fn ensure_socket_parent(socket_path: &Path) -> Result<(), String> {
    if socket_path.as_os_str().as_bytes().len() > MAX_UNIX_SOCKET_BYTES {
        return Err(format!("IPC socket path exceeds {MAX_UNIX_SOCKET_BYTES} bytes: {}", socket_path.display()));
    }
    if let Ok(sock_meta) = std::fs::symlink_metadata(socket_path)
        && sock_meta.file_type().is_symlink()
    {
        return Err(format!("refusing symlink IPC socket path {}", socket_path.display()));
    }
    let Some(parent) = socket_path.parent() else {
        return Ok(());
    };
    let is_fallback = is_fallback_runtime_dir(parent);
    if let Ok(existing) = std::fs::symlink_metadata(parent) {
        if existing.file_type().is_symlink() || !existing.is_dir() {
            return Err(format!("refusing unsafe IPC socket dir {}", parent.display()));
        }
    } else if is_fallback {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)
            .map_err(|e| format!("could not create IPC socket dir {}: {e}", parent.display()))?;
    } else {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("could not create IPC socket dir {}: {e}", parent.display()))?;
    }
    let meta = std::fs::symlink_metadata(parent)
        .map_err(|e| format!("could not stat IPC socket dir {}: {e}", parent.display()))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(format!("refusing unsafe IPC socket dir {}", parent.display()));
    }
    let uid = current_uid();
    if meta.uid() != uid {
        return Err(format!("refusing IPC socket dir {} owned by uid {} (expected {uid})", parent.display(), meta.uid()));
    }
    if is_fallback {
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("could not tighten IPC socket dir {}: {e}", parent.display()))?;
        let checked = std::fs::symlink_metadata(parent)
            .map_err(|e| format!("could not re-stat IPC socket dir {}: {e}", parent.display()))?;
        if checked.file_type().is_symlink() || !checked.is_dir() || checked.uid() != uid || (checked.mode() & 0o077) != 0 {
            return Err(format!("refusing unsafe IPC runtime dir {}", parent.display()));
        }
    }
    Ok(())
}

/// Default live control socket path under `config_dir` (canonicalized first so symlinked profiles
/// resolve cleanly), automatically falling back to a deterministic, `TMPDIR`-independent private
/// per-user runtime path when `config_dir/lointain.sock` exceeds the OS `sun_path` limit.
pub fn live_socket_path(config_dir: &Path) -> PathBuf {
    fit_socket_path('l', config_dir, &["lointain.sock"], "live")
}

/// Persistent headless session socket path (same canonicalization and safe `sun_path` fallback as
/// [`live_socket_path`]).
pub fn session_socket_path(config_dir: &Path, name: &str) -> PathBuf {
    let file = format!("{name}.sock");
    fit_socket_path('s', config_dir, &["sessions", &file], name)
}

/// Persistent headless session Chromium profile directory.
pub fn session_profile_dir(config_dir: &Path, name: &str) -> PathBuf {
    config_dir.join("sessions").join(name).join("Profile")
}

struct PendingReq {
    req: IpcRequest,
    reply: mpsc::Sender<IpcResponse>,
    /// Set when the caller of a request that waits for a person goes away.
    gone: Arc<AtomicBool>,
}

static IPC_PENDING: AtomicBool = AtomicBool::new(false);
thread_local! {
    /// The UI thread's, as the ops are (one per thread, so parallel tests keep their own).
    static HAS_ACTIVE_OPS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
static INBOX: Mutex<VecDeque<PendingReq>> = Mutex::new(VecDeque::new());
static SERVER_SOCKET: Mutex<Option<PathBuf>> = Mutex::new(None);
static NEXT_CDP_ID: AtomicU64 = AtomicU64::new(1);

pub fn next_cdp_id() -> u64 {
    NEXT_CDP_ID.fetch_add(1, Ordering::Relaxed)
}

// ---- The socket server: connections, requests and answers ------------------------------------

/// Starts the background Unix-socket listener for live CLI control (in the released app, for the
/// tools of the agent runs it started and nothing else: `lointain_core::cli::answers`).
pub fn start_server(socket_path: PathBuf, wake: impl Fn() + Send + Sync + 'static) {
    if let Err(e) = ensure_socket_parent(&socket_path) {
        eprintln!("lointain: {e}");
        return;
    }
    // Remove stale socket if nobody is listening.
    if socket_path.exists() {
        if UnixStream::connect(&socket_path).is_ok() {
            // Another Lointain instance already owns this socket.
            return;
        }
        let _ = std::fs::remove_file(&socket_path);
    }
    let listener = match UnixListener::bind(&socket_path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("lointain: could not bind IPC socket {}: {e}", socket_path.display());
            return;
        }
    };
    if !make_private(&socket_path) {
        eprintln!("lointain: IPC socket {} could not be made private (0600); the CLI is off", socket_path.display());
        let _ = std::fs::remove_file(&socket_path);
        return;
    }
    *SERVER_SOCKET.lock().unwrap() = Some(socket_path);

    let wake = Arc::new(wake);
    let _ = std::thread::Builder::new().name("lointain-ipc".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let wake = wake.clone();
            std::thread::spawn(move || handle_connection(stream, move || wake()));
        }
    });
}

/// Makes a just-bound socket the owner's alone (0600) and checks it took: a socket anyone else
/// could open is not served. The live app and the `--session` daemon both use it.
pub fn make_private(socket_path: &Path) -> bool {
    std::fs::set_permissions(socket_path, std::fs::Permissions::from_mode(0o600)).is_ok()
        && std::fs::metadata(socket_path).is_ok_and(|m| m.permissions().mode() & 0o777 == 0o600 && m.uid() == current_uid())
}

/// Whether the other end of `stream` runs as this user: another user's connection is closed
/// without an answer.
pub fn same_user(stream: &UnixStream) -> bool {
    peer_uid(stream) == Some(current_uid())
}

/// Removes the live IPC socket on quit.
pub fn stop_server() {
    if let Some(path) = SERVER_SOCKET.lock().unwrap().take() {
        let _ = std::fs::remove_file(path);
    }
}

fn handle_connection(mut stream: UnixStream, wake: impl Fn()) {
    // Same user only; another user's connection is closed without an answer.
    if !same_user(&stream) {
        return;
    }
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let resp = match read_request(&stream) {
        None => return,
        Some(Ok(req)) if !lointain_core::cli::answers(&req, lointain_core::cli::DEV) => IpcResponse::err(lointain_core::cli::NO_COMMAND_LINE),
        Some(Ok(req)) => {
            let (tx, rx) = mpsc::channel();
            let gone = Arc::new(AtomicBool::new(false));
            let person = req.waits_for_a_person();
            INBOX.lock().unwrap().push_back(PendingReq { req, reply: tx, gone: gone.clone() });
            IPC_PENDING.store(true, Ordering::Release);
            wake();
            match person {
                None => rx.recv_timeout(Duration::from_secs(60)).unwrap_or_else(|_| IpcResponse::err("timed out waiting for Lointain")),
                Some(wait) => match wait_for_a_person(&stream, &rx, wait + Duration::from_secs(5)) {
                    Some(resp) => resp,
                    None => {
                        // The caller was interrupted: its question comes off the row.
                        gone.store(true, Ordering::Release);
                        wake();
                        return;
                    }
                },
            }
        }
        Some(Err(resp)) => resp,
    };
    write_response(&mut stream, &resp);
}

/// Waits for an answer that needs a person, watching the connection: `None` when the caller has
/// gone (it closed its end, so a read finds end of file).
fn wait_for_a_person(stream: &UnixStream, rx: &mpsc::Receiver<IpcResponse>, wait: Duration) -> Option<IpcResponse> {
    const LOOK: Duration = Duration::from_millis(200);
    let end = Instant::now() + wait;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(1)));
    loop {
        match rx.recv_timeout(LOOK) {
            Ok(resp) => return Some(resp),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Some(IpcResponse::err("Lointain quit before anyone answered")),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if Instant::now() >= end {
            return Some(IpcResponse::err("nobody answered in time"));
        }
        // A client sends nothing more after its line: end of file, or a broken socket, is gone.
        let mut byte = [0u8; 1];
        match (&*stream).read(&mut byte) {
            Ok(0) => return None,
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {}
            Err(_) => return None,
        }
    }
}

/// Reads one request line from a client, for the live app and the `--session` daemon: `None`
/// when the client sent nothing, the error to answer with when the line cannot be read or parsed.
pub fn read_request(stream: &UnixStream) -> Option<Result<IpcRequest, IpcResponse>> {
    let mut line = String::new();
    match BufReader::new(stream).read_line(&mut line) {
        Ok(0) => None,
        Ok(_) => Some(serde_json::from_str::<IpcRequest>(line.trim()).map_err(|e| IpcResponse::err(format!("invalid request JSON: {e}")))),
        Err(e) => Some(Err(IpcResponse::err(format!("read error: {e}")))),
    }
}

/// Writes `resp` to a client as one JSON line (errors ignored: the client may have gone).
pub fn write_response(stream: &mut UnixStream, resp: &IpcResponse) {
    if let Ok(mut json) = serde_json::to_string(resp) {
        json.push('\n');
        let _ = stream.write_all(json.as_bytes());
        let _ = stream.flush();
    }
}

/// Sends one `IpcRequest` to a running Unix socket and returns the parsed `IpcResponse`.
pub fn send_request(socket_path: &Path, req: &IpcRequest, timeout: Duration) -> Result<IpcResponse, String> {
    send_request_watched(socket_path, req, timeout, |_| {})
}

/// [`send_request`], showing `connected` the connection before the request goes, so the caller
/// can shut it down from another thread.
pub fn send_request_watched(socket_path: &Path, req: &IpcRequest, timeout: Duration, connected: impl FnOnce(&UnixStream)) -> Result<IpcResponse, String> {
    let mut stream = UnixStream::connect(socket_path).map_err(|e| format!("could not connect to {}: {e}", socket_path.display()))?;
    connected(&stream);
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut json = serde_json::to_string(req).map_err(|e| e.to_string())?;
    json.push('\n');
    stream.write_all(json.as_bytes()).map_err(|e| format!("IPC write failed: {e}"))?;
    stream.flush().map_err(|e| format!("IPC flush failed: {e}"))?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).map_err(|e| format!("IPC read failed: {e}"))?;
    if line.is_empty() {
        return Err("Lointain closed the connection without an answer: did it quit?".into());
    }
    serde_json::from_str::<IpcResponse>(line.trim()).map_err(|e| format!("invalid IPC response: {e}"))
}

// ---- In-flight async page operations (CDP / Goto / Wait) -------------------------------------

enum ActiveOp {
    /// Waiting for a single CDP eval result (eval, snapshot, text, scroll).
    CdpEval { cdp_id: u64, kind: EvalKind, read_run: Option<(lointain_core::FolderId, TabId, String)>, deadline: Instant, reply: mpsc::Sender<IpcResponse> },
    /// Waiting for `Page.captureScreenshot`.
    Screenshot { cdp_id: u64, deadline: Instant, reply: mpsc::Sender<IpcResponse> },
    /// Multi-step click: resolve coords via JS, then dispatch mouse events via CDP.
    ClickResolve { cdp_id: u64, tab: u64, target: String, deadline: Instant, reply: mpsc::Sender<IpcResponse> },
    ClickFinish { cdp_id: u64, tab: u64, target: String, meta: serde_json::Value, deadline: Instant, reply: mpsc::Sender<IpcResponse> },
    /// Multi-step type: focus/clear via JS, then `Input.insertText` (and optional Enter).
    TypeFocus { cdp_id: u64, tab: u64, target: String, text: String, submit: bool, deadline: Instant, reply: mpsc::Sender<IpcResponse> },
    /// The text is on its way in; what the field then holds is asked before Enter is pressed.
    TypeInsert { cdp_id: u64, tab: u64, target: String, submit: bool, tag: String, deadline: Instant, reply: mpsc::Sender<IpcResponse> },
    TypeFinish { cdp_id: u64, data: serde_json::Value, deadline: Instant, reply: mpsc::Sender<IpcResponse> },
    /// A click or typing is done: what the element holds now goes into the reply.
    State { cdp_id: u64, tab: u64, enter: bool, data: serde_json::Value, deadline: Instant, reply: mpsc::Sender<IpcResponse> },
    /// Key press finish.
    PressFinish { cdp_id: u64, key: String, deadline: Instant, reply: mpsc::Sender<IpcResponse> },
    /// Waiting for a tab load to finish (`Loading { loading: false }`).
    GotoWait { tab: u64, saw_loading: bool, started: Instant, deadline: Instant, reply: mpsc::Sender<IpcResponse> },
    /// An agent is about to press something: the page is asked what it is.
    /// `yes`: what the person said yes to, when it is asked again before the press they allowed.
    Weigh { cdp_id: u64, fid: lointain_core::FolderId, req: Box<IpcRequest>, yes: Option<Held>, caller: Arc<AtomicBool>, deadline: Instant, reply: mpsc::Sender<IpcResponse> },
    /// The press waits for the person's yes (`agent_rows::hold`). It has no time of its own: the
    /// question has.
    Held { answer: mpsc::Receiver<IpcResponse>, fid: lointain_core::FolderId, what: Held, asked: Asked, req: Box<IpcRequest>, caller: Arc<AtomicBool>, deadline: Instant, reply: mpsc::Sender<IpcResponse> },
    /// A cross-origin outbound data transfer waits for the person's yes (`agent_egress`).
    HeldEgress { answer: mpsc::Receiver<IpcResponse>, fid: lointain_core::FolderId, egress_key: String, expected_origin: Option<String>, asked: Asked, req: Box<IpcRequest>, caller: Arc<AtomicBool>, deadline: Instant, reply: mpsc::Sender<IpcResponse> },
    /// Waiting for a condition (`WaitSpec`).
    WaitPoll { tab: u64, spec: WaitSpec, pending_cdp: Option<u64>, next_check: Instant, deadline: Instant, reply: mpsc::Sender<IpcResponse> },
}

/// The press the person was asked about: a yes is to this button of this page, at the amounts the
/// page showed, and to no other.
#[derive(Clone, PartialEq)]
struct Held {
    target: lointain_core::agent_risk::Target,
    url: String,
}

/// The question a held press waits on. When the press goes (its tab closed, its run or its agent
/// gone) so does the question: nothing would come of a yes.
struct Asked(Arc<AtomicBool>);

impl Drop for Asked {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// How a `Runtime.evaluate` answer becomes a response.
pub enum EvalKind {
    /// `{ value }`: what the expression returned.
    Raw,
    /// The snapshot as the page script built it.
    Snapshot,
    /// `{ text }`, or the script's error; the message is used when the script gives none.
    Text(&'static str),
    /// The scroll position, or the script's error.
    Scroll,
}

impl ActiveOp {
    fn deadline(&self) -> Instant {
        match self {
            ActiveOp::CdpEval { deadline, .. }
            | ActiveOp::Screenshot { deadline, .. }
            | ActiveOp::ClickResolve { deadline, .. }
            | ActiveOp::ClickFinish { deadline, .. }
            | ActiveOp::TypeFocus { deadline, .. }
            | ActiveOp::TypeInsert { deadline, .. }
            | ActiveOp::TypeFinish { deadline, .. }
            | ActiveOp::State { deadline, .. }
            | ActiveOp::PressFinish { deadline, .. }
            | ActiveOp::GotoWait { deadline, .. }
            | ActiveOp::Weigh { deadline, .. }
            | ActiveOp::Held { deadline, .. }
            | ActiveOp::HeldEgress { deadline, .. }
            | ActiveOp::WaitPoll { deadline, .. } => *deadline,
        }
    }

    fn reply_timeout(self) {
        self.reply_err(lointain_core::cli::PAGE_TIMEOUT);
    }

    fn reply_err(self, msg: &str) {
        match self {
            ActiveOp::CdpEval { reply, .. }
            | ActiveOp::Screenshot { reply, .. }
            | ActiveOp::ClickResolve { reply, .. }
            | ActiveOp::ClickFinish { reply, .. }
            | ActiveOp::TypeFocus { reply, .. }
            | ActiveOp::TypeInsert { reply, .. }
            | ActiveOp::TypeFinish { reply, .. }
            | ActiveOp::State { reply, .. }
            | ActiveOp::PressFinish { reply, .. }
            | ActiveOp::GotoWait { reply, .. }
            | ActiveOp::Weigh { reply, .. }
            | ActiveOp::Held { reply, .. }
            | ActiveOp::HeldEgress { reply, .. }
            | ActiveOp::WaitPoll { reply, .. } => {
                let _ = reply.send(IpcResponse::err(msg));
            }
        }
    }
}

/// The longest a page op may wait: the CLI's connection waits no longer than this.
const MAX_OP: Duration = Duration::from_secs(60);

/// The agent run an op serves: its token and the tab it acts on (none for a plain wait). Memory
/// only, like the token itself.
type RunTag = Option<(String, Option<TabId>)>;

thread_local! {
    static OPS: std::cell::RefCell<Vec<(RunTag, ActiveOp)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The run the request being dispatched serves, so the ops it starts carry it.
    static SERVING: std::cell::RefCell<RunTag> = const { std::cell::RefCell::new(None) };
    /// The caller flag of the request being dispatched, when it came over the socket.
    static CALLER: std::cell::RefCell<Option<Arc<AtomicBool>>> = const { std::cell::RefCell::new(None) };
    /// Pending `HasSessionCookies` probes (`req -> (FolderId, run_token)`) for agent egress tainting.
    static COOKIE_PROBES: std::cell::RefCell<std::collections::HashMap<u64, (lointain_core::FolderId, String)>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

fn next_cookie_probe_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Called from `State::on_engine` when `Event::SessionCookies` answers a probe started on `read`.
pub fn on_session_cookies(s: &mut State, req: u64, origin: &str, has_httponly: Option<bool>) {
    let entry = COOKIE_PROBES.with(|m| m.borrow_mut().remove(&req));
    if let Some((fid, tok)) = entry
        && s.runs.folder(&tok, &s.b) == Some(fid)
        && let Some(guard) = s.runs.egress_mut(fid)
    {
        guard.note_session_cookies(origin, has_httponly);
    }
}

/// Records that the run over `fid` read `tab` at `url`, kicking off an async `HttpOnly` cookie
/// probe when needed.
fn note_agent_read_url(s: &mut State, fid: lointain_core::FolderId, tab: TabId, token: &str, url: &str) {
    let Some(t) = s.b.tab(tab) else { return };
    let jar = s.b.space(t.space).map(|sp| sp.jar.0).unwrap_or(0);
    let pre_existing = !s.runs.is_own_tab(fid, tab);
    let need_probe = s.runs.egress_mut(fid).and_then(|g| g.note_read(url, pre_existing));
    if need_probe.is_some() {
        let req = next_cookie_probe_id();
        COOKIE_PROBES.with(|m| {
            let mut map = m.borrow_mut();
            if map.len() > 64 {
                map.retain(|_, (f, tok)| s.runs.folder(tok, &s.b) == Some(*f));
            }
            map.insert(req, (fid, token.to_string()));
        });
        s.engine.send(Command::HasSessionCookies { tab: tab.0, url: url.to_string(), jar, req });
    }
}

/// Records that the run over `fid` read `tab`, using the tab's currently recorded URL.
fn note_agent_read(s: &mut State, fid: lointain_core::FolderId, tab: TabId, token: &str) {
    let Some(url) = s.b.tab(tab).map(|t| t.url.clone()) else { return };
    note_agent_read_url(s, fid, tab, token, &url);
}

/// The run a request is being dispatched for, set for the length of one scope: dropped on every
/// path out (an early refusal included), so no later op of the person's carries a run's tag or
/// keeps a copy of its token.
struct Serving;

impl Serving {
    fn start(token: String, tab: Option<TabId>) -> Serving {
        SERVING.with(|r| *r.borrow_mut() = Some((token, tab)));
        Serving
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        SERVING.with(|r| *r.borrow_mut() = None);
    }
}

/// Whether an op being started now would be tagged with an agent run (for tests).
pub fn serving_a_run() -> bool {
    SERVING.with(|r| r.borrow().is_some())
}

/// Exact deadlines of currently in-flight `ActiveOp`s (for tests; read-only).
pub fn active_op_deadlines() -> Vec<Instant> {
    OPS.with(|o| o.borrow().iter().map(|(_, op)| op.deadline()).collect())
}

fn push_op(op: ActiveOp) {
    let tag = SERVING.with(|r| r.borrow().clone());
    OPS.with(|o| o.borrow_mut().push((tag, op)));
    HAS_ACTIVE_OPS.set(true);
}

/// Ends every op whose run is over or whose tab left the run's folder: an agent learns nothing
/// more about a page once its token stops reaching it.
fn drop_lapsed_ops(s: &State) {
    OPS.with(|o| {
        let ops = std::mem::take(&mut *o.borrow_mut());
        let mut kept = Vec::with_capacity(ops.len());
        for (tag, op) in ops {
            let live = match &tag {
                None => true,
                Some((token, Some(tab))) => s.runs.reaches_tab(token, *tab, &s.b),
                Some((token, None)) => s.runs.folder(token, &s.b).is_some(),
            };
            if live {
                kept.push((tag, op));
            } else {
                op.reply_err(lointain_core::agent_run::REFUSED);
            }
        }
        *o.borrow_mut() = kept;
    });
    sync_active_flag();
}

fn sync_active_flag() {
    let any = OPS.with(|o| !o.borrow().is_empty());
    HAS_ACTIVE_OPS.set(any);
}

/// Takes every op in flight through `step`, which pushes onto the list the ops still waiting
/// (as they were, or one step on), then puts them back and updates the idle flag.
fn step_ops(mut step: impl FnMut(ActiveOp, &mut Vec<ActiveOp>)) {
    let mut next_ops = Vec::new();
    let ops = OPS.with(|o| std::mem::take(&mut *o.borrow_mut()));
    for (tag, op) in ops {
        let mut stepped = Vec::new();
        step(op, &mut stepped);
        next_ops.extend(stepped.into_iter().map(|o| (tag.clone(), o)));
    }
    OPS.with(|o| o.borrow_mut().extend(next_ops));
    sync_active_flag();
}

/// Called from `poll_inner`. Zero work when idle (2 atomic loads).
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let has_inbox = IPC_PENDING.load(Ordering::Acquire);
    let has_ops = HAS_ACTIVE_OPS.get();
    if !has_inbox && !has_ops {
        return false;
    }
    let mut changed = false;
    if has_inbox {
        let batch: Vec<PendingReq> = {
            let mut q = INBOX.lock().unwrap();
            IPC_PENDING.store(false, Ordering::Release);
            q.drain(..).collect()
        };
        // Runs whose folder went away since (its space deleted or let go, the folder kept, let
        // go or removed) are forgotten when requests come, not every frame: a token is checked
        // against the live folders on every request anyway (`Runs::folder`).
        if !s.runs.is_empty() {
            s.runs.prune(&s.b);
        }
        for item in batch {
            CALLER.with(|c| *c.borrow_mut() = Some(item.gone));
            changed |= dispatch_request(s, tx, item.req, item.reply);
            CALLER.with(|c| *c.borrow_mut() = None);
        }
    }
    if HAS_ACTIVE_OPS.get() {
        tick_ops(s, tx);
    }
    changed
}

/// Called from `State::on_engine` when `Event::CdpResult` arrives.
pub fn on_cdp_result(s: &mut State, id: u64, ok: bool, result: &str) {
    if !HAS_ACTIVE_OPS.get() {
        return;
    }
    drop_lapsed_ops(s);
    step_ops(|op, next_ops| {
        match op {
            ActiveOp::Weigh { cdp_id, fid, req, yes, caller, reply, .. } if cdp_id == id => {
                if let Some(next) = weighed(s, fid, req, resolved_target(ok, result), yes, caller, reply) {
                    next_ops.push(next);
                }
            }
            ActiveOp::CdpEval { cdp_id, kind, read_run, reply, .. } if cdp_id == id => {
                let is_snap = matches!(kind, EvalKind::Snapshot);
                let resp = decode_eval_response(ok, result, kind);
                // Also taint from the snapshot's returned URL in case the tab navigated mid-read.
                if is_snap
                    && resp.ok
                    && let Some((fid, tab, tok)) = read_run
                    && s.runs.folder(&tok, &s.b) == Some(fid)
                    && let Some(snap_url) = resp.data.as_ref().and_then(|d| d["url"].as_str())
                {
                    note_agent_read_url(s, fid, tab, &tok, snap_url);
                }
                let _ = reply.send(resp);
            }
            ActiveOp::Screenshot { cdp_id, reply, .. } if cdp_id == id => {
                let resp = decode_screenshot_response(ok, result);
                let _ = reply.send(resp);
            }
            ActiveOp::ClickResolve { cdp_id, tab, target, deadline, reply } if cdp_id == id => match resolved_target(ok, result) {
                Ok(v) => {
                    let (x, y) = target_point(&v);
                    // Where a mouse would have done more, the script has clicked already.
                    let final_id = match v["done"] == true {
                        true => send_eval_cdp(s.engine.as_mut(), tab, "true"),
                        false => send_click_cdp(s.engine.as_mut(), tab, x, y),
                    };
                    next_ops.push(ActiveOp::ClickFinish { cdp_id: final_id, tab, target, meta: v, deadline, reply });
                }
                Err(e) => {
                    let _ = reply.send(IpcResponse::err(e));
                }
            },
            ActiveOp::ClickFinish { cdp_id, tab, target, meta, deadline, reply } if cdp_id == id => {
                let data = serde_json::json!({
                    "clicked": true,
                    "x": meta.get("x"),
                    "y": meta.get("y"),
                    "tag": meta.get("tag"),
                    "text": meta.get("text"),
                    "was": meta.get("was"),
                    "marked": meta.get("marked"),
                });
                // A box to tick says whether it is ticked now; anything else is just clicked.
                if ok && meta["ticks"] == true {
                    let cid = send_eval_cdp(s.engine.as_mut(), tab, &state_js(&target));
                    next_ops.push(ActiveOp::State { cdp_id: cid, tab, enter: false, data, deadline, reply });
                } else {
                    let _ = reply.send(finished(ok, result, "click", data));
                }
            }
            ActiveOp::TypeFocus { cdp_id, tab, target, text, submit, deadline, reply } if cdp_id == id => match resolved_target(ok, result) {
                Ok(v) => {
                    let tag = v.get("tag").and_then(|t| t.as_str()).unwrap_or("").to_string();
                    let final_id = send_type_cdp(s.engine.as_mut(), tab, &text, false);
                    next_ops.push(ActiveOp::TypeInsert { cdp_id: final_id, tab, target, submit, tag, deadline, reply });
                }
                Err(e) => {
                    let _ = reply.send(IpcResponse::err(e));
                }
            },
            ActiveOp::TypeInsert { cdp_id, tab, target, submit, tag, deadline, reply } if cdp_id == id => {
                let data = serde_json::json!({ "typed": true, "tag": tag });
                if ok {
                    let cid = send_eval_cdp(s.engine.as_mut(), tab, &state_js(&target));
                    next_ops.push(ActiveOp::State { cdp_id: cid, tab, enter: submit, data, deadline, reply });
                } else {
                    let _ = reply.send(finished(ok, result, "type", data));
                }
            }
            ActiveOp::State { cdp_id, tab, enter, mut data, deadline, reply } if cdp_id == id => {
                // A page that cannot be asked (it moved on at once) leaves the state unsaid.
                if let Ok(state) = resolved_target(ok, result) {
                    let key = if data["clicked"] == true { "checked" } else { "value" };
                    data[key] = state[key].clone();
                }
                if enter {
                    let spec = parse_key_combo("Enter").unwrap();
                    let cid = send_press_cdp(s.engine.as_mut(), tab, &spec);
                    next_ops.push(ActiveOp::TypeFinish { cdp_id: cid, data, deadline, reply });
                } else {
                    let _ = reply.send(IpcResponse::ok(data));
                }
            }
            ActiveOp::TypeFinish { cdp_id, data, reply, .. } if cdp_id == id => {
                let _ = reply.send(finished(ok, result, "type", data));
            }
            ActiveOp::PressFinish { cdp_id, key, reply, .. } if cdp_id == id => {
                let _ = reply.send(finished(ok, result, "press", serde_json::json!({ "pressed": key })));
            }
            ActiveOp::WaitPoll { tab, spec, pending_cdp: Some(cid), deadline, reply, .. } if cid == id => {
                if extract_eval_value(ok, result).ok().and_then(|v| v.as_bool()) == Some(true) {
                    let _ = reply.send(IpcResponse::ok(serde_json::json!({ "matched": true, "spec": spec })));
                } else {
                    next_ops.push(ActiveOp::WaitPoll {
                        tab,
                        spec,
                        pending_cdp: None,
                        next_check: Instant::now() + Duration::from_millis(100),
                        deadline,
                        reply,
                    });
                }
            }
            other => next_ops.push(other),
        }
    });
}

/// Called from `State::on_engine` when `Event::Loading` arrives.
pub fn on_loading(s: &State, tab: u64, loading: bool) {
    if !HAS_ACTIVE_OPS.get() {
        return;
    }
    drop_lapsed_ops(s);
    step_ops(|op, next_ops| {
        match op {
            ActiveOp::GotoWait { tab: t, mut saw_loading, started, deadline, reply } if t == tab => {
                if loading {
                    saw_loading = true;
                    next_ops.push(ActiveOp::GotoWait { tab: t, saw_loading, started, deadline, reply });
                } else if saw_loading || started.elapsed() > Duration::from_millis(150) {
                    let info = tab_info(s, TabId(tab));
                    let _ = reply.send(IpcResponse::ok(info));
                } else {
                    next_ops.push(ActiveOp::GotoWait { tab: t, saw_loading, started, deadline, reply });
                }
            }
            other => next_ops.push(other),
        }
    });
}

/// Asks the page what an agent's press would do.
fn weigh_op(s: &mut State, fid: lointain_core::FolderId, req: Box<IpcRequest>, yes: Option<Held>, caller: Arc<AtomicBool>, reply: mpsc::Sender<IpcResponse>) -> ActiveOp {
    let (tab, target, submit) = match &*req {
        IpcRequest::Click { tab: Some(t), target } => (*t, target, false),
        IpcRequest::Type { tab: Some(t), target, .. } => (*t, target, true),
        other => unreachable!("only a click or a typing is weighed: {other:?}"),
    };
    let cdp_id = send_eval_cdp(s.engine.as_mut(), tab, &lointain_core::cli::weigh_target_js(target, submit));
    ActiveOp::Weigh { cdp_id, fid, req, yes, caller, deadline: Instant::now() + Duration::from_secs(15), reply }
}

/// What the page says an agent's press is: made at once when it only looks, held for the person's
/// yes when it pays, sends or deletes. After a yes the page is asked again, and the press is made
/// only if it is still the one they were shown. If the element cannot be found or weighing fails
/// (JS/CDP error or malformed target JSON), fail closed and never execute `press_op`.
fn weighed(s: &mut State, fid: lointain_core::FolderId, req: Box<IpcRequest>, said: Result<serde_json::Value, String>, yes: Option<Held>, caller: Arc<AtomicBool>, reply: mpsc::Sender<IpcResponse>) -> Option<ActiveOp> {
    use lointain_core::agent_risk;
    let target: agent_risk::Target = match said {
        Ok(v) => match agent_risk::parse_target_strict(v) {
            Ok(t) => t,
            Err(e) => {
                let _ = reply.send(IpcResponse::err(format!("not pressed: could not inspect element ({e})")));
                return None;
            }
        },
        Err(e) => {
            let msg = if e.starts_with("element not found") {
                e
            } else {
                format!("not pressed: could not check element safety ({e})")
            };
            let _ = reply.send(IpcResponse::err(msg));
            return None;
        }
    };
    let tab = match &*req {
        IpcRequest::Click { tab, .. } | IpcRequest::Type { tab, .. } => *tab,
        _ => None,
    };
    let url = tab.and_then(|t| s.b.tab(TabId(t))).map(|t| t.url.clone()).unwrap_or_default();
    let host = url::host(&url).unwrap_or_default();
    let what = Held { target, url };
    // Cross-origin link click after reading a sensitive origin: ask first.
    if what.target.link && !what.target.href.is_empty() {
        let action = lointain_core::agent_egress::EgressAction::LinkClick { href: what.target.href.clone() };
        if let Some(egress) = s.runs.egress(fid).and_then(|g| g.check(&action)) {
            return Some(hold_egress_op(s, fid, egress, None, req, caller, reply));
        }
        // Consume any one-shot confirmation that let this exact link click through.
        let key_tail = lointain_core::agent_egress::parse_web_url(&what.target.href).map(|p| p.normalized).unwrap_or_else(|| what.target.href.trim().to_string());
        if let Some(g) = s.runs.egress_mut(fid) {
            g.consume_confirmation(&format!("link|{key_tail}"));
        }
    }
    let Some(risk) = agent_risk::risk(&what.target) else {
        if yes.as_ref().is_some_and(|prev| prev != &what) {
            let _ = reply.send(IpcResponse::err("not pressed: the element changed while waiting for your answer"));
            return None;
        }
        return Some(press_op(s, *req, reply));
    };
    if yes.as_ref() == Some(&what) || (yes.is_none() && crate::agent_task::take_grant(s, fid, risk, &host, &what.target)) {
        return Some(press_op(s, *req, reply));
    }
    let on = if host.is_empty() { "this page".to_string() } else { lointain_core::agent_row::agent_text(&host, 32) };
    let words = lointain_core::agent_row::agent_text(&what.target.words, 40);
    let mut question = match (what.target.message, words.is_empty()) {
        (true, _) => format!("Send this message on {on}?"),
        (_, true) => format!("Send the form on {on}?"),
        (_, false) => format!("Press “{words}” on {on}?"),
    };
    // What they said yes to is not there any more.
    if yes.is_some() {
        question = format!("It changed. {question}");
    }
    let (tell, answer) = mpsc::channel();
    let clock = s.agent_rows.now_ms as f64 / 1000.0;
    let asked = Asked(Arc::default());
    if !crate::agent_rows::hold(s, fid, &question, clock, tell.clone(), asked.0.clone()) {
        let _ = tell.send(IpcResponse::err("a question of yours is still open: wait for its answer first"));
    } else if let (Some(price), Some(id)) = (what.target.price(), s.agent_rows.desk.on(fid).map(|q| q.id)) {
        s.agent_rows.desk.explain(fid, id, &price);
    }
    Some(ActiveOp::Held { answer, fid, what, asked, req, caller, deadline: Instant::now() + Duration::from_secs(lointain_core::agent_row::MAX_WAIT_SECS + 5), reply })
}

/// Holds a cross-origin outbound data transfer for the person's confirmation.
fn hold_egress_op(
    s: &mut State,
    fid: lointain_core::FolderId,
    hold: lointain_core::agent_egress::EgressHold,
    expected_origin: Option<String>,
    req: Box<IpcRequest>,
    caller: Arc<AtomicBool>,
    reply: mpsc::Sender<IpcResponse>,
) -> ActiveOp {
    let (tell, answer) = mpsc::channel();
    let clock = s.agent_rows.now_ms as f64 / 1000.0;
    let asked = Asked(Arc::default());
    let details = (!hold.details.is_empty()).then_some(hold.details.as_str());
    if !crate::agent_rows::hold_with(s, fid, &hold.question, "Yes, send it", "Not now", details, clock, tell.clone(), asked.0.clone()) {
        let _ = tell.send(IpcResponse::err("a question of yours is still open: wait for its answer first"));
    }
    ActiveOp::HeldEgress {
        answer,
        fid,
        egress_key: hold.key,
        expected_origin,
        asked,
        req,
        caller,
        deadline: Instant::now() + Duration::from_secs(lointain_core::agent_row::MAX_WAIT_SECS + 5),
        reply,
    }
}

/// Starts a click or a typing that was looked at first.
fn press_op(s: &mut State, req: IpcRequest, reply: mpsc::Sender<IpcResponse>) -> ActiveOp {
    let deadline = Instant::now() + Duration::from_secs(15);
    match req {
        IpcRequest::Type { tab: Some(tab), target, text, clear, submit } => {
            let cdp_id = send_eval_cdp(s.engine.as_mut(), tab, &focus_target_js(&target, clear));
            ActiveOp::TypeFocus { cdp_id, tab, target, text, submit, deadline, reply }
        }
        IpcRequest::Click { tab: Some(tab), target } => {
            let cdp_id = send_eval_cdp(s.engine.as_mut(), tab, &resolve_target_js(&target));
            ActiveOp::ClickResolve { cdp_id, tab, target, deadline, reply }
        }
        other => unreachable!("only a click or a typing is weighed: {other:?}"),
    }
}

fn tick_ops(s: &mut State, tx: &mut Tx) {
    drop_lapsed_ops(s);
    let now = Instant::now();
    let mut wake_soon = false;
    step_ops(|op, next_ops| {
        if now >= op.deadline() {
            match op {
                ActiveOp::WaitPoll { spec: WaitSpec::Ms { ms }, reply, .. } => {
                    let _ = reply.send(IpcResponse::ok(serde_json::json!({ "waited_ms": ms })));
                }
                other => other.reply_timeout(),
            }
            return;
        }
        match op {
            // The agent stopped waiting: a press now would be one it does not know of.
            ActiveOp::Held { ref caller, .. } | ActiveOp::HeldEgress { ref caller, .. } if caller.load(Ordering::Acquire) => {}
            ActiveOp::HeldEgress { answer, fid, egress_key, expected_origin, asked, req, caller, deadline, reply } => match answer.try_recv() {
                Err(mpsc::TryRecvError::Empty) => next_ops.push(ActiveOp::HeldEgress { answer, fid, egress_key, expected_origin, asked, req, caller, deadline, reply }),
                Ok(r) if r.data.as_ref().is_some_and(|d| d["answer"] == "yes") => {
                    wake_soon = true;
                    // For `Type`, re-check the tab's current origin before typing: if the tab
                    // navigated elsewhere while the question waited, ask again instead of typing
                    // into the new origin (M7).
                    if let IpcRequest::Type { tab: Some(id), ref text, .. } = *req {
                        let current_url = s.b.tab(TabId(id)).map(|t| t.url.clone()).unwrap_or_default();
                        let current_origin = lointain_core::agent_egress::origin_of(&current_url);
                        if expected_origin.is_some() && current_origin != expected_origin {
                            if let Some(mut again) = s.runs.egress(fid).and_then(|g| g.check(&lointain_core::agent_egress::EgressAction::Type { page_url: current_url.clone(), text: text.clone() })) {
                                again.question = lointain_core::agent_row::agent_text(&format!("It moved. {}", again.question), lointain_core::agent_row::MAX_QUESTION);
                                next_ops.push(hold_egress_op(s, fid, again, current_origin, req, caller, reply));
                                return;
                            }
                        }
                    }
                    if let Some(g) = s.runs.egress_mut(fid) {
                        g.confirm(&egress_key);
                    }
                    match *req {
                        IpcRequest::Folder { cmd } => {
                            if let Some(g) = s.runs.egress_mut(fid) {
                                g.consume_confirmation(&egress_key);
                            }
                            let (mut resp, changed) = agent_folder(s, fid, cmd, tx.clock());
                            if changed {
                                s.dirty = true;
                            }
                            if let Some(data) = resp.data.as_mut().filter(|d| d.is_object()) {
                                let added = crate::agent_task::take_added(s, fid);
                                if !added.is_empty() {
                                    data["added"] = serde_json::json!(added);
                                }
                            }
                            let _ = reply.send(resp);
                        }
                        IpcRequest::Goto { tab: Some(id), url, timeout_ms } => {
                            if let Some(g) = s.runs.egress_mut(fid) {
                                g.consume_confirmation(&egress_key);
                            }
                            let resolved = resolve_url(&url, &s.config().search.url);
                            let nav_url = lointain_core::agent_egress::parse_web_url(&resolved).map(|p| p.normalized).unwrap_or(resolved);
                            navigate_out_of_view(s, TabId(id), &nav_url);
                            let now = Instant::now();
                            next_ops.push(ActiveOp::GotoWait {
                                tab: id,
                                saw_loading: false,
                                started: now,
                                deadline: now + Duration::from_millis(timeout_ms.max(1000)).min(MAX_OP),
                                reply,
                            });
                        }
                        req @ IpcRequest::Click { .. } => {
                            // `weigh_op` checks egress once more, so keep confirmation until then.
                            next_ops.push(weigh_op(s, fid, Box::new(req), None, caller, reply));
                        }
                        req @ IpcRequest::Type { submit: true, .. } => {
                            if let Some(g) = s.runs.egress_mut(fid) {
                                g.consume_confirmation(&egress_key);
                            }
                            next_ops.push(weigh_op(s, fid, Box::new(req), None, caller, reply));
                        }
                        req @ IpcRequest::Type { submit: false, .. } => {
                            if let Some(g) = s.runs.egress_mut(fid) {
                                g.consume_confirmation(&egress_key);
                            }
                            next_ops.push(press_op(s, req, reply));
                        }
                        other => {
                            let _ = reply.send(IpcResponse::err(format!("unexpected held egress request: {other:?}")));
                        }
                    }
                }
                Ok(IpcResponse { data: Some(d), .. }) if d["answer"] == "words" => {
                    let _ = reply.send(IpcResponse::err(format!("not sent: the person was asked and answered {:?}. Do what that says", d["label"].as_str().unwrap_or_default())));
                }
                Ok(IpcResponse { error: Some(e), .. }) => {
                    let _ = reply.send(IpcResponse::err(format!("not sent: {e}")));
                }
                _ => {
                    let _ = reply.send(IpcResponse::err("not sent: the person was asked and said no. Do not try it another way: go on without it, or finish and say so"));
                }
            },
            // Nothing to look for between frames: what ends the wait wakes the app.
            ActiveOp::Held { answer, fid, what, asked, req, caller, deadline, reply } => match answer.try_recv() {
                Err(mpsc::TryRecvError::Empty) => next_ops.push(ActiveOp::Held { answer, fid, what, asked, req, caller, deadline, reply }),
                Ok(r) if r.data.as_ref().is_some_and(|d| d["answer"] == "yes") => {
                    wake_soon = true;
                    next_ops.push(weigh_op(s, fid, req, Some(what), caller, reply));
                }
                Ok(IpcResponse { data: Some(d), .. }) if d["answer"] == "words" => {
                    let _ = reply.send(IpcResponse::err(format!("not pressed: the person was asked and answered {:?}. Do what that says", d["label"].as_str().unwrap_or_default())));
                }
                Ok(IpcResponse { error: Some(e), .. }) => {
                    let _ = reply.send(IpcResponse::err(format!("not pressed: {e}")));
                }
                _ => {
                    let _ = reply.send(IpcResponse::err("not pressed: the person was asked and said no. Do not try it another way: go on without it, or finish and say so"));
                }
            },
            ActiveOp::WaitPoll { tab, spec: WaitSpec::Ms { ms }, deadline, reply, .. } => {
                wake_soon = true;
                next_ops.push(ActiveOp::WaitPoll {
                    tab,
                    spec: WaitSpec::Ms { ms },
                    pending_cdp: None,
                    next_check: deadline,
                    deadline,
                    reply,
                });
            }
            ActiveOp::WaitPoll { tab, spec, pending_cdp: None, next_check, deadline, reply } => {
                wake_soon = true;
                if now >= next_check {
                    let expr = wait_condition_js(&spec);
                    let cid = send_eval_cdp(s.engine.as_mut(), tab, &expr);
                    next_ops.push(ActiveOp::WaitPoll { tab, spec, pending_cdp: Some(cid), next_check, deadline, reply });
                } else {
                    next_ops.push(ActiveOp::WaitPoll { tab, spec, pending_cdp: None, next_check, deadline, reply });
                }
            }
            other => {
                wake_soon = true;
                next_ops.push(other);
            }
        }
    });
    if wake_soon {
        tx.wake_after(Duration::from_millis(50));
    }
}

// ---- Request dispatch (shared between live socket & replay unit tests) -----------------------

fn dispatch_request(s: &mut State, tx: &mut Tx, req: IpcRequest, reply: mpsc::Sender<IpcResponse>) -> bool {
    match req {
        // An agent run: only its own folder and the tabs in it.
        IpcRequest::AsAgent { token, req } => {
            let (fid, tab) = match agent_gate(s, &token, &req) {
                Ok(reach) => reach,
                Err(e) => {
                    let _ = reply.send(IpcResponse::err(e));
                    return false;
                }
            };
            // What the run's row says it is doing while it has said nothing itself.
            if let Some(verb) = verb_of(&req)
                && let Some(tab) = tab
            {
                if crate::agent_rows::is_task(s, fid) {
                    crate::agent_task::block(s, tab, fid);
                }
                crate::agent_rows::note(s, fid, tab, verb, tx.clock());
            }
            // Track read origins (and probe HttpOnly session cookies) for the cross-origin data-leak gate.
            if crate::agent_rows::is_task(s, fid)
                && matches!(*req, IpcRequest::Text { .. } | IpcRequest::Snapshot { .. } | IpcRequest::Screenshot { .. })
                && let Some(tab) = tab
            {
                note_agent_read(s, fid, tab, &token.0);
            }
            match *req {
                IpcRequest::Folder { cmd: FolderCmd::Ask { question, details, yes, no, wait_secs } } => {
                    let gone = CALLER.with(|c| c.borrow().clone()).unwrap_or_default();
                    crate::agent_rows::ask(s, fid, &question, yes.as_deref(), no.as_deref(), wait_secs, tx.clock(), reply, gone);
                    if let Some(d) = details {
                        crate::agent_rows::explain(s, fid, &d);
                    }
                    true
                }
                IpcRequest::Folder { cmd: FolderCmd::Open { url } } if crate::agent_rows::is_task(s, fid) => {
                    let resolved = resolve_url(&url, &s.config().search.url);
                    let nav_url = lointain_core::agent_egress::parse_web_url(&resolved).map(|p| p.normalized).unwrap_or(resolved);
                    if lointain_core::agent_run::may_visit(&nav_url)
                        && let Some(egress) = s.runs.egress(fid).and_then(|g| g.check(&lointain_core::agent_egress::EgressAction::Open { url: nav_url.clone() }))
                    {
                        let _serving = Serving::start(token.0, None);
                        let caller = CALLER.with(|c| c.borrow().clone()).unwrap_or_default();
                        let op = hold_egress_op(s, fid, egress, None, Box::new(IpcRequest::Folder { cmd: FolderCmd::Open { url: nav_url } }), caller, reply);
                        push_op(op);
                        return true;
                    }
                    let (mut resp, changed) = agent_folder(s, fid, FolderCmd::Open { url: nav_url }, tx.clock());
                    if let Some(data) = resp.data.as_mut().filter(|d| d.is_object()) {
                        let added = crate::agent_task::take_added(s, fid);
                        if !added.is_empty() {
                            data["added"] = serde_json::json!(added);
                        }
                    }
                    let _ = reply.send(resp);
                    changed
                }
                IpcRequest::Folder { cmd } => {
                    let (mut resp, changed) = agent_folder(s, fid, cmd, tx.clock());
                    // What the person added since goes with whatever it asked.
                    if let Some(data) = resp.data.as_mut().filter(|d| d.is_object()) {
                        let added = crate::agent_task::take_added(s, fid);
                        if !added.is_empty() {
                            data["added"] = serde_json::json!(added);
                        }
                    }
                    let _ = reply.send(resp);
                    changed
                }
                IpcRequest::Goto { tab: Some(id), url, timeout_ms } => {
                    let _serving = Serving::start(token.0, tab);
                    // The agent's page loads where it is: the person keeps their tab.
                    let resolved = resolve_url(&url, &s.config().search.url);
                    let nav_url = lointain_core::agent_egress::parse_web_url(&resolved).map(|p| p.normalized).unwrap_or(resolved);
                    if !lointain_core::agent_run::may_visit(&nav_url) {
                        let _ = reply.send(IpcResponse::err(lointain_core::agent_run::AGENT_ADDRESSES));
                        return false;
                    }
                    if crate::agent_rows::is_task(s, fid)
                        && let Some(egress) = s.runs.egress(fid).and_then(|g| g.check(&lointain_core::agent_egress::EgressAction::Open { url: nav_url.clone() }))
                    {
                        let caller = CALLER.with(|c| c.borrow().clone()).unwrap_or_default();
                        let op = hold_egress_op(s, fid, egress, None, Box::new(IpcRequest::Goto { tab: Some(id), url: nav_url, timeout_ms }), caller, reply);
                        push_op(op);
                        return true;
                    }
                    navigate_out_of_view(s, TabId(id), &nav_url);
                    let now = Instant::now();
                    push_op(ActiveOp::GotoWait {
                        tab: id,
                        saw_loading: false,
                        started: now,
                        deadline: now + Duration::from_millis(timeout_ms.max(1000)).min(MAX_OP),
                        reply,
                    });
                    tx.wake_after(Duration::from_millis(50));
                    true
                }
                // Typing into a field on a different origin after reading a sensitive origin can leak
                // via `oninput` even without `submit`, so check egress before weighing or typing.
                IpcRequest::Type { tab: Some(id), target, text, clear, submit } if crate::agent_rows::is_task(s, fid) => {
                    let _serving = Serving::start(token.0, tab);
                    if target_engine_tab(s, Some(id), &reply).is_none() {
                        return false;
                    }
                    let page_url = s.b.tab(TabId(id)).map(|t| t.url.clone()).unwrap_or_default();
                    let expected_origin = lointain_core::agent_egress::origin_of(&page_url);
                    let req = IpcRequest::Type { tab: Some(id), target, text: text.clone(), clear, submit };
                    if let Some(egress) = s.runs.egress(fid).and_then(|g| g.check(&lointain_core::agent_egress::EgressAction::Type { page_url, text })) {
                        let caller = CALLER.with(|c| c.borrow().clone()).unwrap_or_default();
                        let op = hold_egress_op(s, fid, egress, expected_origin, Box::new(req), caller, reply);
                        push_op(op);
                        return true;
                    }
                    if submit {
                        let caller = CALLER.with(|c| c.borrow().clone()).unwrap_or_default();
                        let op = weigh_op(s, fid, Box::new(req), None, caller, reply);
                        push_op(op);
                        false
                    } else {
                        dispatch_request(s, tx, req, reply)
                    }
                }
                // A press of a task's agent is looked at first.
                page @ IpcRequest::Click { .. } if crate::agent_rows::is_task(s, fid) => {
                    let _serving = Serving::start(token.0, tab);
                    if target_engine_tab(s, tab.map(|t| t.0), &reply).is_none() {
                        return false;
                    }
                    let caller = CALLER.with(|c| c.borrow().clone()).unwrap_or_default();
                    let op = weigh_op(s, fid, Box::new(page), None, caller, reply);
                    push_op(op);
                    tx.wake_after(Duration::from_millis(50));
                    false
                }
                page => {
                    // The ops this starts carry the run, and end with it.
                    let _serving = Serving::start(token.0, tab);
                    dispatch_request(s, tx, page, reply)
                }
            }
        }
        // Extensions: answered when Chromium answers (see `ext_bridge`).
        IpcRequest::Extension { ext, action } => {
            crate::ext_manager::cli_request(s, ext.as_deref(), action, reply);
            true
        }
        // Async page automation ops:
        IpcRequest::Goto { tab, url, timeout_ms } => {
            let resolved = resolve_url(&url, &s.config().search.url);
            let target_tab = match tab {
                Some(id) => {
                    if s.b.tab(TabId(id)).is_none() {
                        let _ = reply.send(IpcResponse::err(format!("tab {id} not found")));
                        return false;
                    }
                    s.select(TabId(id));
                    s.navigate_active(&resolved);
                    id
                }
                None => {
                    s.navigate_active(&resolved);
                    match s.b.current().active {
                        Some(id) => id.0,
                        None => {
                            let _ = reply.send(IpcResponse::err("failed to open tab"));
                            return false;
                        }
                    }
                }
            };
            let now = Instant::now();
            push_op(ActiveOp::GotoWait {
                tab: target_tab,
                saw_loading: false,
                started: now,
                deadline: now + Duration::from_millis(timeout_ms.max(1000)).min(MAX_OP),
                reply,
            });
            tx.wake_after(Duration::from_millis(50));
            true
        }
        IpcRequest::Snapshot { tab, interactive_only } => {
            push_eval(s, tab, &snapshot_js(interactive_only), EvalKind::Snapshot, reply);
            tx.wake_after(Duration::from_millis(50));
            false
        }
        IpcRequest::Eval { tab, expr } => {
            push_eval(s, tab, &expr, EvalKind::Raw, reply);
            tx.wake_after(Duration::from_millis(50));
            false
        }
        IpcRequest::Text { tab, selector } => {
            push_eval(s, tab, &text_js(selector.as_deref()), EvalKind::Text("text extraction failed"), reply);
            tx.wake_after(Duration::from_millis(50));
            false
        }
        IpcRequest::Scroll { tab, dir, amount, selector } => {
            push_eval(s, tab, &scroll_js(&dir, amount, selector.as_deref()), EvalKind::Scroll, reply);
            tx.wake_after(Duration::from_millis(50));
            false
        }
        IpcRequest::Screenshot { tab, full_page } => {
            let Some(tid) = target_engine_tab(s, tab, &reply) else { return false };
            let cid = next_cdp_id();
            let params = serde_json::json!({ "format": "png", "captureBeyondViewport": full_page }).to_string();
            s.engine.send(Command::Cdp { id: cid, tab: tid, method: "Page.captureScreenshot".into(), params });
            push_op(ActiveOp::Screenshot { cdp_id: cid, deadline: Instant::now() + Duration::from_secs(15), reply });
            tx.wake_after(Duration::from_millis(50));
            false
        }
        IpcRequest::Click { tab, target } => {
            let Some(tid) = target_engine_tab(s, tab, &reply) else { return false };
            let cid = send_eval_cdp(s.engine.as_mut(), tid, &resolve_target_js(&target));
            push_op(ActiveOp::ClickResolve { cdp_id: cid, tab: tid, target, deadline: Instant::now() + Duration::from_secs(15), reply });
            tx.wake_after(Duration::from_millis(50));
            false
        }
        IpcRequest::Type { tab, target, text, clear, submit } => {
            let Some(tid) = target_engine_tab(s, tab, &reply) else { return false };
            let cid = send_eval_cdp(s.engine.as_mut(), tid, &focus_target_js(&target, clear));
            push_op(ActiveOp::TypeFocus { cdp_id: cid, tab: tid, target, text, submit, deadline: Instant::now() + Duration::from_secs(15), reply });
            tx.wake_after(Duration::from_millis(50));
            false
        }
        IpcRequest::Press { tab, key } => {
            let Some(tid) = target_engine_tab(s, tab, &reply) else { return false };
            let spec = match parse_key_combo(&key) {
                Ok(k) => k,
                Err(e) => {
                    let _ = reply.send(IpcResponse::err(e));
                    return false;
                }
            };
            let cid = send_press_cdp(s.engine.as_mut(), tid, &spec);
            push_op(ActiveOp::PressFinish { cdp_id: cid, key, deadline: Instant::now() + Duration::from_secs(10), reply });
            tx.wake_after(Duration::from_millis(50));
            false
        }
        IpcRequest::Wait { tab, spec, timeout_ms } => {
            let now = Instant::now();
            if let WaitSpec::Ms { ms } = spec {
                let ms = ms.min(MAX_OP.as_millis() as u64);
                push_op(ActiveOp::WaitPoll {
                    tab: 0,
                    spec: WaitSpec::Ms { ms },
                    pending_cdp: None,
                    next_check: now + Duration::from_millis(ms),
                    deadline: now + Duration::from_millis(ms),
                    reply,
                });
                tx.wake_after(Duration::from_millis(ms.min(50)));
                return false;
            }
            let Some(tid) = target_engine_tab(s, tab, &reply) else { return false };
            push_op(ActiveOp::WaitPoll {
                tab: tid,
                spec,
                pending_cdp: None,
                next_check: now,
                deadline: now + Duration::from_millis(timeout_ms.max(500)).min(MAX_OP),
                reply,
            });
            tx.wake_after(Duration::from_millis(10));
            false
        }
        other => {
            let (resp, changed) = handle_sync_request(s, tx, other);
            let _ = reply.send(resp);
            changed
        }
    }
}

/// Answers `req` as the socket would, for tests: `None` while the answer waits on Chromium.
pub fn answer_now(s: &mut State, tx: &mut Tx, req: IpcRequest) -> (Option<IpcResponse>, bool) {
    let (rx, changed) = answer_later(s, tx, req);
    (rx.try_recv().ok(), changed)
}

/// Dispatches `req` as the socket would, for tests, and returns where its answer will come.
pub fn answer_later(s: &mut State, tx: &mut Tx, req: IpcRequest) -> (mpsc::Receiver<IpcResponse>, bool) {
    CALLER.with(|c| *c.borrow_mut() = None);
    dispatch_for_test(s, tx, req)
}

/// The same for a caller that can go away: `gone` says so, as its closed connection does.
pub fn answer_later_for(s: &mut State, tx: &mut Tx, req: IpcRequest, gone: Arc<AtomicBool>) -> mpsc::Receiver<IpcResponse> {
    CALLER.with(|c| *c.borrow_mut() = Some(gone));
    let (rx, _) = dispatch_for_test(s, tx, req);
    CALLER.with(|c| *c.borrow_mut() = None);
    rx
}

fn dispatch_for_test(s: &mut State, tx: &mut Tx, req: IpcRequest) -> (mpsc::Receiver<IpcResponse>, bool) {
    let (reply, rx) = mpsc::channel();
    let changed = dispatch_request(s, tx, req, reply);
    (rx, changed)
}

/// Evaluates `expr` in the page of `tab` (or the active tab) and answers `reply` when Chromium
/// does, decoded as `kind`; answers at once when the tab cannot run page automation.
fn push_eval(s: &mut State, tab: Option<u64>, expr: &str, kind: EvalKind, reply: mpsc::Sender<IpcResponse>) {
    let Some(tid) = target_engine_tab(s, tab, &reply) else { return };
    let read_run = if matches!(kind, EvalKind::Snapshot) {
        SERVING.with(|r| r.borrow().clone()).and_then(|(tok, t)| {
            let fid = s.runs.folder(&tok, &s.b)?;
            crate::agent_rows::is_task(s, fid).then(|| (fid, t.unwrap_or(TabId(tid)), tok))
        })
    } else {
        None
    };
    let cid = send_eval_cdp(s.engine.as_mut(), tid, expr);
    push_op(ActiveOp::CdpEval { cdp_id: cid, kind, read_run, deadline: Instant::now() + Duration::from_secs(15), reply });
}

/// Handles synchronous live-control IPC requests directly against `State`.
/// Exposed for unit and replay testing.
pub fn handle_sync_request(s: &mut State, tx: &mut Tx, req: IpcRequest) -> (IpcResponse, bool) {
    match req {
        IpcRequest::Status => {
            let cur = s.b.current();
            let active_tab = cur.active.and_then(|id| tab_info(s, id));
            let info = StatusInfo {
                running: true,
                pid: std::process::id(),
                config_dir: s.dir.display().to_string(),
                socket: live_socket_path(&s.dir).display().to_string(),
                active_space: Some(cur.name.clone()),
                active_tab,
                spaces: s.b.spaces.len(),
                tabs: s.b.tabs.len(),
            };
            (IpcResponse::ok(info), false)
        }
        IpcRequest::Open { url, space, private, background } => {
            let resolved = resolve_url(&url, &s.config().search.url);
            let prev_space = s.b.active_space;
            let prev_tab = s.b.current().active;
            if private {
                if !s.b.in_private() {
                    s.open_private();
                }
            } else if let Some(sp_name) = space {
                match find_space(s, &sp_name) {
                    Some(sid) => s.switch_space(sid),
                    None => return (IpcResponse::err(format!("space '{sp_name}' not found")), false),
                }
            }
            let Some(id) = s.open_new_tab(&resolved) else {
                return (IpcResponse::err("failed to open tab"), false);
            };
            if background {
                if s.b.active_space != prev_space {
                    s.switch_space(prev_space);
                } else if let Some(prev) = prev_tab {
                    s.select(prev);
                }
            }
            (IpcResponse::ok(tab_info(s, id)), true)
        }
        IpcRequest::Tabs { space, all } => {
            let mut out = Vec::new();
            let spaces: Vec<_> = if all {
                s.b.spaces.iter().map(|sp| sp.id).collect()
            } else if let Some(ref name) = space {
                match find_space(s, name) {
                    Some(sid) => vec![sid],
                    None => return (IpcResponse::err(format!("space '{name}' not found")), false),
                }
            } else {
                vec![s.b.active_space]
            };
            for sid in spaces {
                if let Some(sp) = s.b.space(sid) {
                    for tid in sp.ordered() {
                        if let Some(info) = tab_info(s, tid) {
                            out.push(info);
                        }
                    }
                }
            }
            (IpcResponse::ok(out), false)
        }
        IpcRequest::Focus { tab } => {
            let id = TabId(tab);
            if s.b.tab(id).is_none() {
                return (IpcResponse::err(format!("tab {tab} not found")), false);
            }
            s.select(id);
            (IpcResponse::ok(tab_info(s, id)), true)
        }
        IpcRequest::Close { tab } => {
            let id = match tab.map(TabId).or(s.b.current().active) {
                Some(id) if s.b.tab(id).is_some() => id,
                Some(id) => return (IpcResponse::err(format!("tab {} not found", id.0)), false),
                None => return (IpcResponse::err("no active tab to close"), false),
            };
            s.close(id);
            (IpcResponse::ok(serde_json::json!({ "closed": id.0 })), true)
        }
        IpcRequest::SpacesList => {
            let list: Vec<SpaceInfo> = s
                .b
                .spaces
                .iter()
                .map(|sp| SpaceInfo {
                    id: sp.id.0,
                    name: sp.name.clone(),
                    active: sp.id == s.b.active_space,
                    private: sp.private,
                    tabs: sp.ordered().count().saturating_sub(sp.pinned.len()),
                    pinned: sp.pinned.len(),
                    color: sp.color.clone(),
                })
                .collect();
            (IpcResponse::ok(list), false)
        }
        IpcRequest::SpaceSwitch { target } => match find_space(s, &target) {
            Some(sid) => {
                s.switch_space(sid);
                (IpcResponse::ok(serde_json::json!({ "space_id": sid.0, "name": s.b.current().name })), true)
            }
            None => (IpcResponse::err(format!("space '{target}' not found")), false),
        },
        IpcRequest::SpaceNew { name } => {
            // The model's rule, as the bar and rename use it: trimmed, never empty, at most
            // MAX_SPACE_NAME characters; the reply says when the name was cut.
            let Ok(clean) = lointain_core::Browser::normalize_space_name(&name) else {
                return (IpcResponse::err("space name cannot be empty"), false);
            };
            let trimmed = clean.chars().count() < name.trim().chars().count();
            let sid = s.b.new_space(&clean);
            s.dirty = true;
            (IpcResponse::ok(serde_json::json!({ "space_id": sid.0, "name": clean, "trimmed": trimmed })), true)
        }
        IpcRequest::JarForget { jar } => {
            if s.forget_jars(&[jar]) == 1 {
                (IpcResponse::ok(serde_json::json!({ "forgot": jar })), true)
            } else {
                (IpcResponse::err(format!("jar {jar} is not kept: a Space uses it, or there is no such jar (see lointain spaces jars)")), false)
            }
        }
        IpcRequest::SpaceSignOut { target } => match find_space(s, &target) {
            Some(sid) if s.clear_space_logins(sid) => (IpcResponse::ok(serde_json::json!({ "signed_out": sid.0 })), true),
            Some(_) => (IpcResponse::err("a private space has no logins of its own to reset: end private browsing instead"), false),
            None => (IpcResponse::err(format!("space '{target}' not found")), false),
        },
        IpcRequest::SpaceDelete { target } => match find_space(s, &target) {
            Some(sid) => {
                if s.b.space(sid).is_some_and(|sp| sp.private) {
                    s.end_private();
                    return (IpcResponse::ok(serde_json::json!({ "deleted": sid.0 })), true);
                }
                let jar = s.b.space(sid).map(|sp| sp.jar);
                match s.b.close_space(sid) {
                    Ok(closed) => {
                        for &t in &closed {
                            s.toast.clear_source(lointain_core::toast::ToastSource::Tab(t.0));
                            if s.created.contains(&t) {
                                s.engine.send(Command::CloseTab(t.0));
                            }
                            s.forget_tab(t, false);
                        }
                        if let Some(jar) = jar {
                            s.let_jar_go(jar);
                        }
                        s.dirty = true;
                        (IpcResponse::ok(serde_json::json!({ "deleted": sid.0, "closed_tabs": closed.len() })), true)
                    }
                    Err(_) => (IpcResponse::err("cannot delete the last remaining space"), false),
                }
            }
            None => (IpcResponse::err(format!("space '{target}' not found")), false),
        },
        IpcRequest::Action { id } => {
            if let Some(a) = Action::from_id(&id) {
                s.run(a, tx);
                (IpcResponse::ok(serde_json::json!({ "action": a.id(), "title": a.title() })), true)
            } else {
                (IpcResponse::err(format!("unknown action '{id}'. Run 'lointain action --list' to see available actions.")), false)
            }
        }
        #[cfg(debug_assertions)]
        IpcRequest::Poke { step } => match crate::poke::run_live(s, &step, tx) {
            Ok((data, changed)) => (IpcResponse::ok(data), changed),
            Err(e) => (IpcResponse::err(e), false),
        },
        #[cfg(not(debug_assertions))]
        IpcRequest::Poke { .. } => (IpcResponse::err("poke is only available in dev builds"), false),
        IpcRequest::SpaceColor { color } => {
            let sid = s.b.active_space;
            let trimmed = color.trim();
            let sc = if trimmed.eq_ignore_ascii_case("none") || trimmed.eq_ignore_ascii_case("clear") {
                SpaceColor::Palette(s.b.current().hue)
            } else if let Some(idx) = lointain_core::theme::space_palette_index(trimmed) {
                SpaceColor::Palette(idx)
            } else {
                SpaceColor::Own(trimmed.to_string())
            };
            match s.b.set_color(sid, sc) {
                Ok(()) => {
                    s.dirty = true;
                    let sp = s.b.current();
                    let palette = sp.color.is_none().then(|| lointain_core::theme::space_name(sp.hue));
                    let hex = sp.color(&s.theme).to_string();
                    (
                        IpcResponse::ok(serde_json::json!({
                            "space": sp.name,
                            "color": sp.color,
                            "palette": palette,
                            "hex": hex,
                        })),
                        true,
                    )
                }
                Err(lointain_core::Refused::PrivateColor) => (IpcResponse::err("private browsing keeps its own colour".to_string()), false),
                Err(_) => (
                    IpcResponse::err(format!(
                        "invalid space color '{color}' (use grey, blue, pink, green, sand, lilac, stone, #rrggbb, or none)"
                    )),
                    false,
                ),
            }
        }
        IpcRequest::Folder {
            cmd: FolderCmd::Open { .. } | FolderCmd::Tabs | FolderCmd::Say { .. } | FolderCmd::Ask { .. } | FolderCmd::Done | FolderCmd::Stop | FolderCmd::DoneWith { .. } | FolderCmd::StopWith { .. } | FolderCmd::FinishWith { .. },
        } => (
            IpcResponse::err("`folders open|tabs|say|ask|done|stop` belong to an agent run: pass the token `folders new --agent` printed, with --token TOKEN"),
            false,
        ),
        IpcRequest::Folder { cmd } => {
            let out = folder_request(s, cmd, crate::agent_rows::ms(tx.clock()));
            s.runs.prune(&s.b);
            crate::agent_rows::settle(s);
            out
        }
        IpcRequest::AsAgent { .. } => (IpcResponse::err(lointain_core::agent_run::REFUSED), false),
        IpcRequest::Shutdown => {
            s.quitting = true;
            tx.quit();
            (IpcResponse::ok(serde_json::json!({ "quitting": true })), true)
        }
        _ => (IpcResponse::err("operation requires an active Chromium engine"), false),
    }
}

// ---- Helpers shared with headless runner -----------------------------------------------------

pub fn resolve_url(raw: &str, search_template: &str) -> String {
    match url::interpret(raw) {
        Some(Typed::Url(u)) => u,
        Some(Typed::Search(q)) => url::search_url(search_template, &q),
        None => raw.to_string(),
    }
}

// ---- Folders: the person's commands and agent runs -------------------------------------------

/// A folder by name in the current space, else by id (`12` or `#12`) in any space. A private
/// folder is reached only from inside private browsing.
fn find_folder(s: &State, query: &str) -> Option<lointain_core::FolderId> {
    let q = query.trim();
    if let Some(f) = s.b.current().folders.iter().find(|f| f.name.eq_ignore_ascii_case(q)) {
        return Some(f.id);
    }
    let fid = lointain_core::FolderId(q.trim_start_matches('#').parse::<u64>().ok()?);
    let sp = s.b.space(s.b.folder_space(fid)?)?;
    (!sp.private || s.b.in_private()).then_some(fid)
}

fn folder_info(s: &State, fid: lointain_core::FolderId) -> Option<FolderInfo> {
    let sp = s.b.space(s.b.folder_space(fid)?)?;
    let f = sp.folder(fid)?;
    Some(FolderInfo {
        id: fid.0,
        name: f.name.clone(),
        space: sp.name.clone(),
        section: if f.section == lointain_core::Section::Kept { "kept" } else { "regular" }.into(),
        tabs: f.tabs.iter().map(|t| t.0).collect(),
        color: f.color.as_ref().map(|c| match c {
            SpaceColor::Own(hex) => hex.clone(),
            SpaceColor::Palette(i) => lointain_core::theme::space_name(*i).to_string(),
        }),
        agent: f.owner.as_ref().map(|o| o.agent.clone()),
        done: f.owner.as_ref().is_some_and(|o| o.done),
        result: f.owner.as_ref().and_then(|o| o.result.clone()),
    })
}

/// `lointain folders …`, the person's commands: make a folder (or start an agent's run), keep it,
/// let it go, or act on it whole. An agent run's own steps are `agent_folder`'s.
fn folder_request(s: &mut State, cmd: FolderCmd, now_ms: u64) -> (IpcResponse, bool) {
    // A command from the terminal is not a gesture in the window: it leaves the window's Undo
    // (what the person last did there) and toasts as they were.
    // Pages it closes with typed text wait for ⇧⌘T or the shelf, as any.
    let (undo, toast, offer) = (s.undo.take(), s.toast.clone(), s.held.offer());
    let out = folder_step(s, cmd, now_ms);
    s.held.seal();
    s.held.set_offer(offer);
    s.undo = undo;
    s.toast = toast;
    out
}

/// The folder an agent's request may act on: the request's shape first (the same answer for any
/// token), then the token, then the tab it names, which must be in the run's folder.
fn agent_gate(s: &State, token: &str, req: &IpcRequest) -> Result<(lointain_core::FolderId, Option<TabId>), &'static str> {
    use lointain_core::agent_run::REFUSED;
    let tab = match req {
        IpcRequest::Folder {
            cmd: FolderCmd::Open { .. } | FolderCmd::Tabs | FolderCmd::Say { .. } | FolderCmd::Ask { .. } | FolderCmd::Done | FolderCmd::Stop | FolderCmd::DoneWith { .. } | FolderCmd::StopWith { .. } | FolderCmd::FinishWith { .. },
        } => None,
        IpcRequest::Wait { spec: WaitSpec::Ms { .. }, .. } => None,
        IpcRequest::Goto { tab: Some(t), .. }
        | IpcRequest::Snapshot { tab: Some(t), .. }
        | IpcRequest::Eval { tab: Some(t), .. }
        | IpcRequest::Text { tab: Some(t), .. }
        | IpcRequest::Scroll { tab: Some(t), .. }
        | IpcRequest::Screenshot { tab: Some(t), .. }
        | IpcRequest::Click { tab: Some(t), .. }
        | IpcRequest::Type { tab: Some(t), .. }
        | IpcRequest::Press { tab: Some(t), .. }
        | IpcRequest::Wait { tab: Some(t), .. } => Some(TabId(*t)),
        _ => return Err(lointain_core::agent_run::AGENT_REACH),
    };
    let fid = s.runs.folder(token, &s.b).ok_or(REFUSED)?;
    match tab {
        Some(t) if !s.runs.reaches_tab(token, t, &s.b) => Err(REFUSED),
        _ => Ok((fid, tab)),
    }
}

/// What a page command does, as the run's row words it.
fn verb_of(req: &IpcRequest) -> Option<Verb> {
    Some(match req {
        IpcRequest::Goto { .. } => Verb::Open,
        IpcRequest::Snapshot { .. } | IpcRequest::Eval { .. } | IpcRequest::Text { .. } | IpcRequest::Screenshot { .. } => Verb::Read,
        IpcRequest::Click { .. } => Verb::Click,
        IpcRequest::Type { .. } | IpcRequest::Press { .. } => Verb::Type,
        IpcRequest::Scroll { .. } => Verb::Scroll,
        IpcRequest::Wait { .. } => Verb::Wait,
        _ => return None,
    })
}

/// Loads `url` in tab `id` without selecting it: an agent's page changes out of the person's way.
fn navigate_out_of_view(s: &mut State, id: TabId, url: &str) {
    let clean = url::strip_pdf_navpanes(url);
    s.leave_failed_load(id);
    s.ensure_engine_tab(id);
    s.engine.send(Command::Navigate { tab: id.0, url: url::with_pdf_navpanes_hidden(&clean) });
    s.pending.insert(id, clean);
    if let Some(t) = s.b.tab_mut(id) {
        t.loading = true;
    }
    s.dirty = true;
}

/// An agent run's own folder steps, on folder `fid` its token reaches (checked by `agent_gate`).
fn agent_folder(s: &mut State, fid: lointain_core::FolderId, cmd: FolderCmd, clock: f64) -> (IpcResponse, bool) {
    let Some(sid) = s.b.folder_space(fid) else { return (IpcResponse::err(lointain_core::agent_run::REFUSED), false) };
    match cmd {
        FolderCmd::Open { url } => {
            if url.trim().is_empty() {
                return (IpcResponse::err("usage: lointain folders open <url> --token TOKEN: the address is empty"), false);
            }
            let resolved = resolve_url(url.trim(), &s.config().search.url);
            if !lointain_core::agent_run::may_visit(&resolved) {
                return (IpcResponse::err(lointain_core::agent_run::AGENT_ADDRESSES), false);
            }
            let held = s.runs.tabs_of(fid).count();
            if held >= lointain_core::agent_run::MAX_RUN_TABS {
                return (IpcResponse::err(format!("a run holds at most {} tabs: hand the folder back first", lointain_core::agent_run::MAX_RUN_TABS)), false);
            }
            match s.b.new_tab_in_folder(sid, fid, &resolved) {
                Ok(id) => {
                    s.runs.opened(fid, id);
                    // Before its page is made: a first load that is a download is refused too.
                    crate::agent_task::block(s, id, fid);
                    crate::agent_rows::note(s, fid, id, Verb::Open, clock);
                    // The page loads out of view: the agent can drive it, the person keeps their tab.
                    s.ensure_engine_tab(id);
                    s.dirty = true;
                    (IpcResponse::ok(tab_info(s, id)), true)
                }
                Err(_) => (IpcResponse::err("cannot open a tab in the run's folder"), false),
            }
        }
        FolderCmd::Tabs => {
            let info = folder_info(s, fid);
            let ids: Vec<_> = s.b.space(sid).into_iter().flat_map(|sp| sp.ordered())
                .filter(|&id| s.runs.accessible(fid, id, &s.b)).collect();
            let tabs: Vec<serde_json::Value> = ids.into_iter()
                .filter_map(|id| {
                    let t = id.0;
                    let mut tab = serde_json::to_value(tab_info(s, TabId(t))?).ok()?;
                    // For bar tasks, strip path/query/fragment from the person's unread tabs in
                    // `tabs` so tokens or sensitive URLs never leak before the tab is read (M4).
                    if crate::agent_rows::is_task(s, fid) && !s.runs.is_own_tab(fid, TabId(t)) {
                        if let Some(raw_url) = tab["url"].as_str()
                            && let Some(origin) = lointain_core::agent_egress::origin_of(raw_url)
                        {
                            let already_read = s.runs.egress(fid).is_some_and(|g| g.read_origins().contains(&origin));
                            if !already_read {
                                tab["url"] = serde_json::Value::String(origin);
                            }
                        }
                    }
                    // Said once, to the run that works there (`lointain mcp` passes it on).
                    if crate::agent_task::take_refused(s, TabId(t)) {
                        tab["download_refused"] = true.into();
                    }
                    Some(tab)
                })
                .collect();
            (IpcResponse::ok(serde_json::json!({ "folder": info, "tabs": tabs })), false)
        }
        FolderCmd::Say { words } => {
            let said = crate::agent_rows::say(s, fid, &words);
            (IpcResponse::ok(serde_json::json!({ "say": said })), true)
        }
        FolderCmd::Done | FolderCmd::Stop | FolderCmd::DoneWith { .. } | FolderCmd::StopWith { .. } | FolderCmd::FinishWith { .. } => {
            // Not over yet: the person added something it has not heard.
            let late = crate::agent_task::take_added(s, fid);
            if !late.is_empty() {
                let mut resp = IpcResponse::err("not finished: the person just added something to the task. Do that, then finish");
                resp.data = Some(serde_json::json!({ "added": late }));
                return (resp, true);
            }
            let stopped = matches!(cmd, FolderCmd::Stop | FolderCmd::StopWith { .. } | FolderCmd::FinishWith { stopped: true, .. });
            let _ = s.b.hand_back_folder(sid, fid);
            if let FolderCmd::DoneWith { result } | FolderCmd::StopWith { result } | FolderCmd::FinishWith { result, .. } = &cmd {
                let _ = s.b.set_folder_result(sid, fid, &s.runs.scrub(result));
            }
            let answer = match &cmd {
                FolderCmd::FinishWith { answer, .. } => Some(answer.as_str()),
                _ => None,
            };
            crate::agent_task::handed_back(s, fid, answer, stopped);
            s.runs.end(fid);
            crate::agent_rows::settle(s);
            s.dirty = true;
            let info = folder_info(s, fid);
            // Its pill says it in this Space; a notice does from another.
            if s.b.current().folder(fid).is_some() || s.b.space(sid).and_then(|sp| sp.folder(fid)).and_then(crate::agent_task::said).is_some() {
                crate::agent_task::announce(s, fid);
            } else if let Some(f) = &info {
                let agent = f.agent.as_deref().map_or("The agent", lointain_core::agent_row::called);
                let verb = if stopped { "stopped" } else { "handed back" };
                s.notify(format!("{agent} {verb} “{}”", f.name));
            }
            (IpcResponse::ok(info), true)
        }
        _ => (IpcResponse::err(lointain_core::agent_run::AGENT_REACH), false),
    }
}

fn folder_step(s: &mut State, cmd: FolderCmd, now_ms: u64) -> (IpcResponse, bool) {
    use lointain_core::Section;
    let changed = |s: &State, fid| match folder_info(s, fid) {
        Some(info) => (IpcResponse::ok(info), true),
        None => (IpcResponse::ok(serde_json::json!({ "folder": fid.0, "removed": true })), true),
    };
    let target = |s: &State, q: &str| find_folder(s, q).ok_or_else(|| format!("folder '{q}' not found"));
    match cmd {
        FolderCmd::List { space } => {
            let spaces: Vec<lointain_core::SpaceId> = match space {
                Some(name) => match find_folder_space(s, &name) {
                    Some(sid) => vec![sid],
                    None => return (IpcResponse::err(format!("space '{name}' not found")), false),
                },
                None => s.b.spaces.iter().filter(|sp| !sp.private || s.b.in_private()).map(|sp| sp.id).collect(),
            };
            let out: Vec<FolderInfo> = spaces
                .iter()
                .filter_map(|&sid| s.b.space(sid))
                .flat_map(|sp| sp.folders.iter().map(|f| f.id))
                .filter_map(|fid| folder_info(s, fid))
                .collect();
            (IpcResponse::ok(out), false)
        }
        FolderCmd::New { name, agent, space, kept } => {
            let named = space.is_some();
            let mut sid = match space {
                Some(q) => match find_folder_space(s, &q) {
                    Some(sid) => sid,
                    None => return (IpcResponse::err(format!("space '{q}' not found")), false),
                },
                None => s.b.active_space,
            };
            // An agent's run never lives in private browsing: started while the person is in it,
            // it goes to the space they came from.
            if agent.is_some() && s.b.space(sid).is_some_and(|x| x.private) {
                if named {
                    return (IpcResponse::err("an agent run cannot start in a private space"), false);
                }
                match s.b.private_return.filter(|r| s.b.space(*r).is_some_and(|x| !x.private)).or_else(|| s.b.spaces.iter().find(|x| !x.private).map(|x| x.id)) {
                    Some(normal) => sid = normal,
                    None => return (IpcResponse::err("an agent run needs a space outside private browsing"), false),
                }
            }
            // An agent run's token comes from the OS's random source, drawn before anything changes.
            let secret = match agent {
                Some(_) => match run_secret() {
                    Some(k) => Some(k),
                    None => return (IpcResponse::err("could not draw a run token from the system"), false),
                },
                None => None,
            };
            let made = match &agent {
                Some(a) => s.b.create_agent_folder(sid, &name, a),
                None => s.b.create_folder(sid, &name, if kept { Section::Kept } else { Section::Regular }, &[]),
            };
            match made {
                Ok(fid) => {
                    s.dirty = true;
                    let Some(secret) = secret else { return changed(s, fid) };
                    let token = s.runs.start(fid, &secret);
                    if let Some(log) = s.runs.log_mut(fid) {
                        log.started_ms = now_ms as i64;
                    }
                    let mut data = serde_json::to_value(folder_info(s, fid)).unwrap_or_default();
                    data["token"] = serde_json::Value::String(token);
                    (IpcResponse::ok(data), true)
                }
                Err(lointain_core::Refused::DuplicateFolderName) => (IpcResponse::err(format!("a folder named '{name}' already exists there")), false),
                Err(lointain_core::Refused::EmptyFolderName) => (IpcResponse::err("a folder needs a name"), false),
                Err(_) => (IpcResponse::err("cannot create a folder there"), false),
            }
        }
        FolderCmd::Color { folder, color } => {
            let fid = match target(s, &folder) {
                Ok(f) => f,
                Err(e) => return (IpcResponse::err(e), false),
            };
            let c = color.trim();
            let sc = if ["space", "none", "clear"].iter().any(|w| c.eq_ignore_ascii_case(w)) {
                None
            } else if let Some(i) = lointain_core::theme::space_palette_index(c) {
                Some(SpaceColor::Palette(i))
            } else {
                Some(SpaceColor::Own(c.to_string()))
            };
            let sid = s.b.folder_space(fid).expect("found");
            if s.b.set_folder_color(sid, fid, sc).is_err() {
                return (IpcResponse::err(format!("invalid folder color '{color}' (use space, grey, blue, pink, green, sand, lilac, stone, or #rrggbb)")), false);
            }
            s.dirty = true;
            changed(s, fid)
        }
        FolderCmd::Shelf => {
            let list: Vec<serde_json::Value> = s
                .b
                .archived_folders
                .iter()
                .map(|a| serde_json::json!({ "archive": a.id.0, "name": a.folder.name, "space": a.space_name, "tabs": a.folder.tabs.len(), "section": if a.folder.section == Section::Kept { "kept" } else { "regular" } }))
                .collect();
            (IpcResponse::ok(list), false)
        }
        FolderCmd::Restore { archive } => {
            let cur = s.b.active_space;
            match s.b.restore_archived_folder(lointain_core::ArchiveId(archive), cur) {
                Ok((_, fid, tabs)) => {
                    s.bring_back_shelved(lointain_core::ArchiveId(archive), &tabs);
                    s.settle_runs();
                    s.dirty = true;
                    changed(s, fid)
                }
                Err(lointain_core::Refused::AcrossPrivate) => (
                    IpcResponse::err(format!(
                        "folder #{archive} on the shelf comes from a space that is gone, and folders never restore into private browsing: leave private browsing first, then restore it"
                    )),
                    false,
                ),
                Err(_) => (IpcResponse::err(format!("no folder #{archive} on the shelf (see lointain folders shelf)")), false),
            }
        }
        FolderCmd::Delete { archive } => {
            let id = lointain_core::ArchiveId(archive);
            match s.b.archived_folders.iter().find(|a| a.id == id).map(|a| a.folder.name.clone()) {
                Some(name) => {
                    s.delete_let_go_folder(id);
                    (IpcResponse::ok(serde_json::json!({ "deleted": archive, "forgot": archive, "name": name })), true)
                }
                None => (IpcResponse::err(format!("no folder #{archive} on the shelf (see lointain folders shelf)")), false),
            }
        }
        cmd => {
            let q = match &cmd {
                FolderCmd::Keep { folder }
                | FolderCmd::Release { folder }
                | FolderCmd::Close { folder }
                | FolderCmd::LetGo { folder }
                | FolderCmd::Duplicate { folder }
                | FolderCmd::Split { folder } => folder.clone(),
                _ => unreachable!("handled above"),
            };
            let fid = match target(s, &q) {
                Ok(f) => f,
                Err(e) => return (IpcResponse::err(e), false),
            };
            let sid = s.b.folder_space(fid).expect("found");
            let f = s.b.space(sid).and_then(|x| x.folder(fid)).expect("found");
            let (kept, has_open) = (f.section == Section::Kept, f.tabs.iter().any(|&t| s.b.tab(t).is_some_and(|x| x.open)));
            // A step that would change nothing says so, rather than answering as if it had.
            let nothing = match &cmd {
                FolderCmd::Keep { .. } if kept => Some(format!("folder '{q}' is already kept")),
                FolderCmd::Release { .. } if !kept => Some(format!("folder '{q}' is not kept")),
                FolderCmd::Close { .. } if !has_open => Some(format!("folder '{q}' has no open tab")),
                FolderCmd::Split { .. } if sid != s.b.active_space => Some(format!("folder '{q}' is in another space: switch to it first")),
                _ => None,
            };
            if let Some(why) = nothing {
                return (IpcResponse::err(why), false);
            }
            match cmd {
                FolderCmd::Keep { .. } => s.convert_folder(fid, Section::Kept),
                FolderCmd::Release { .. } => s.convert_folder(fid, Section::Regular),
                FolderCmd::Close { .. } => s.close_folder_tabs(fid),
                FolderCmd::LetGo { .. } => {
                    let private = s.b.space(sid).is_some_and(|x| x.private);
                    s.let_go_folder(fid);
                    let id = s.b.archived_folders.last().map(|a| a.id.0);
                    if !private {
                        // `archived`: the same id, for scripts written to an earlier build.
                        return (IpcResponse::ok(serde_json::json!({ "folder": fid.0, "shelf": id, "archived": id })), true);
                    }
                }
                FolderCmd::Duplicate { .. } => {
                    let before: Vec<_> = s.b.space(sid).map(|x| x.folders.iter().map(|f| f.id).collect()).unwrap_or_default();
                    s.duplicate_folder(fid);
                    let copy = s.b.space(sid).and_then(|x| x.folders.iter().map(|f| f.id).find(|f| !before.contains(f)));
                    return match copy {
                        Some(c) => changed(s, c),
                        None => (IpcResponse::err("cannot duplicate folder"), false),
                    };
                }
                FolderCmd::Split { .. } => {
                    let open = s.b.space(sid).and_then(|x| x.folder(fid)).map_or(0, |f| f.tabs.iter().filter(|&&t| s.b.tab(t).is_some_and(|x| x.open)).count());
                    if open < 2 {
                        return (IpcResponse::err(format!("folder '{q}' needs two open tabs to split")), false);
                    }
                    s.split_in_folder(fid);
                }
                _ => unreachable!("handled above"),
            }
            changed(s, fid)
        }
    }
}

/// A space for a folder command, as `find_folder` reaches folders: the private space only from
/// inside private browsing, so `folders list|new --space Private` from outside finds nothing.
fn find_folder_space(s: &State, query: &str) -> Option<lointain_core::SpaceId> {
    find_space(s, query).filter(|&sid| s.b.space(sid).is_some_and(|sp| !sp.private) || s.b.in_private())
}

fn find_space(s: &State, query: &str) -> Option<lointain_core::SpaceId> {
    if let Ok(n) = query.parse::<u64>()
        && s.b.spaces.iter().any(|sp| sp.id.0 == n)
    {
        return Some(lointain_core::SpaceId(n));
    }
    s.b.spaces.iter().find(|sp| sp.name.eq_ignore_ascii_case(query)).map(|sp| sp.id)
}

fn tab_info(s: &State, id: TabId) -> Option<TabInfo> {
    let t = s.b.tab(id)?;
    let sp = s.b.space(t.space)?;
    Some(TabInfo {
        id: t.id.0,
        space_id: sp.id.0,
        space: sp.name.clone(),
        title: t.title.clone(),
        url: t.url.clone(),
        active: sp.id == s.b.active_space && sp.active == Some(t.id),
        pinned: sp.pinned.contains(&t.id),
        loading: t.loading,
        private: sp.private,
    })
}

fn target_engine_tab(s: &mut State, tab: Option<u64>, reply: &mpsc::Sender<IpcResponse>) -> Option<u64> {
    let id = match tab.map(TabId).or(s.b.current().active) {
        Some(id) if s.b.tab(id).is_some() => id,
        Some(id) => {
            let _ = reply.send(IpcResponse::err(format!("tab {} not found", id.0)));
            return None;
        }
        None => {
            let _ = reply.send(IpcResponse::err("no active tab"));
            return None;
        }
    };
    let native = [("settings", s.is_settings_tab(id)), ("history", s.is_history_tab(id))];
    if let Some((name, _)) = native.into_iter().find(|&(_, native)| native) {
        let _ = reply.send(IpcResponse::err(format!("cannot run page automation on native lointain://{name} tab")));
        return None;
    }
    s.ensure_engine_tab(id);
    Some(id.0)
}

// ---- CDP commands and decoding page answers --------------------------------------------------

pub fn send_eval_cdp(engine: &mut dyn lointain_engine::Engine, tab: u64, expression: &str) -> u64 {
    let id = next_cdp_id();
    let params = serde_json::json!({
        "expression": expression,
        "returnByValue": true,
        "awaitPromise": true,
    })
    .to_string();
    engine.send(Command::Cdp { id, tab, method: "Runtime.evaluate".into(), params });
    id
}

pub fn send_click_cdp(engine: &mut dyn lointain_engine::Engine, tab: u64, x: f64, y: f64) -> u64 {
    let m1 = next_cdp_id();
    engine.send(Command::Cdp {
        id: m1,
        tab,
        method: "Input.dispatchMouseEvent".into(),
        params: serde_json::json!({ "type": "mouseMoved", "x": x, "y": y }).to_string(),
    });
    let m2 = next_cdp_id();
    engine.send(Command::Cdp {
        id: m2,
        tab,
        method: "Input.dispatchMouseEvent".into(),
        params: serde_json::json!({ "type": "mousePressed", "x": x, "y": y, "button": "left", "clickCount": 1 }).to_string(),
    });
    let m3 = next_cdp_id();
    engine.send(Command::Cdp {
        id: m3,
        tab,
        method: "Input.dispatchMouseEvent".into(),
        params: serde_json::json!({ "type": "mouseReleased", "x": x, "y": y, "button": "left", "clickCount": 1 }).to_string(),
    });
    m3
}

pub fn send_type_cdp(engine: &mut dyn lointain_engine::Engine, tab: u64, text: &str, submit: bool) -> u64 {
    let id = next_cdp_id();
    engine.send(Command::Cdp {
        id,
        tab,
        method: "Input.insertText".into(),
        params: serde_json::json!({ "text": text }).to_string(),
    });
    if submit {
        let enter = parse_key_combo("Enter").unwrap();
        send_press_cdp(engine, tab, &enter)
    } else {
        id
    }
}

pub fn send_press_cdp(engine: &mut dyn lointain_engine::Engine, tab: u64, spec: &CdpKeySpec) -> u64 {
    let down_id = next_cdp_id();
    let mut down = serde_json::json!({
        "type": "keyDown",
        "modifiers": spec.modifiers,
        "key": spec.key,
        "code": spec.code,
        "windowsVirtualKeyCode": spec.windows_vk,
        "nativeVirtualKeyCode": spec.windows_vk,
    });
    if let Some(ref t) = spec.text {
        down["text"] = serde_json::Value::String(t.clone());
        down["unmodifiedText"] = serde_json::Value::String(t.clone());
    }
    engine.send(Command::Cdp { id: down_id, tab, method: "Input.dispatchKeyEvent".into(), params: down.to_string() });

    let up_id = next_cdp_id();
    let up = serde_json::json!({
        "type": "keyUp",
        "modifiers": spec.modifiers,
        "key": spec.key,
        "code": spec.code,
        "windowsVirtualKeyCode": spec.windows_vk,
        "nativeVirtualKeyCode": spec.windows_vk,
    });
    engine.send(Command::Cdp { id: up_id, tab, method: "Input.dispatchKeyEvent".into(), params: up.to_string() });
    up_id
}

pub fn extract_eval_value(ok: bool, raw: &str) -> Result<serde_json::Value, String> {
    if !ok {
        return Err(format!("CDP error: {raw}"));
    }
    let v: serde_json::Value = serde_json::from_str(raw).map_err(|e| format!("invalid CDP JSON: {e}"))?;
    if let Some(exc) = v.get("exceptionDetails") {
        let desc = exc
            .pointer("/exception/description")
            .or_else(|| exc.get("text"))
            .and_then(|s| s.as_str())
            .unwrap_or("JavaScript exception");
        return Err(desc.to_string());
    }
    if let Some(val) = v.pointer("/result/value") {
        return Ok(val.clone());
    }
    if v.pointer("/result/type").and_then(|t| t.as_str()) == Some("undefined") {
        return Ok(serde_json::Value::Null);
    }
    Ok(v.get("result").cloned().unwrap_or(serde_json::Value::Null))
}

/// The element a target script (`resolve_target_js`, `focus_target_js`) found, or why it found none.
pub fn resolved_target(ok: bool, raw: &str) -> Result<serde_json::Value, String> {
    let v = extract_eval_value(ok, raw)?;
    if v.get("ok").and_then(|b| b.as_bool()) == Some(true) {
        Ok(v)
    } else {
        Err(v.get("error").and_then(|e| e.as_str()).unwrap_or("element not found").to_string())
    }
}

/// The viewport point a target script answered (`0, 0` where it gave none).
pub fn target_point(v: &serde_json::Value) -> (f64, f64) {
    (v.get("x").and_then(|n| n.as_f64()).unwrap_or(0.0), v.get("y").and_then(|n| n.as_f64()).unwrap_or(0.0))
}

/// The answer to the last input command of a click, type or press (`verb`): `data` when
/// Chromium took it, else `<verb> failed: <raw>`.
pub fn finished(ok: bool, raw: &str, verb: &str, data: serde_json::Value) -> IpcResponse {
    if ok { IpcResponse::ok(data) } else { IpcResponse::err(format!("{verb} failed: {raw}")) }
}

/// Turns a `Runtime.evaluate` answer into the response for a page command (see [`EvalKind`]).
pub fn decode_eval_response(ok: bool, raw: &str, kind: EvalKind) -> IpcResponse {
    match extract_eval_value(ok, raw) {
        Err(e) => IpcResponse::err(e),
        Ok(val) => match kind {
            EvalKind::Raw => IpcResponse::ok(serde_json::json!({ "value": val })),
            EvalKind::Snapshot => IpcResponse::ok(val),
            EvalKind::Text(no_error) => {
                if val.get("ok").and_then(|b| b.as_bool()) == Some(false) {
                    IpcResponse::err(val.get("error").and_then(|e| e.as_str()).unwrap_or(no_error))
                } else {
                    IpcResponse::ok(serde_json::json!({ "text": val.get("text").and_then(|t| t.as_str()).unwrap_or("") }))
                }
            }
            EvalKind::Scroll => {
                if val.get("ok").and_then(|b| b.as_bool()) == Some(false) {
                    IpcResponse::err(val.get("error").and_then(|e| e.as_str()).unwrap_or("scroll failed"))
                } else {
                    IpcResponse::ok(val)
                }
            }
        },
    }
}

pub fn decode_screenshot_response(ok: bool, raw: &str) -> IpcResponse {
    if !ok {
        return IpcResponse::err(format!("screenshot failed: {raw}"));
    }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
        return IpcResponse::err("invalid screenshot JSON from Chromium");
    };
    let Some(data) = v.get("data").and_then(|d| d.as_str()) else {
        return IpcResponse::err("Chromium returned no screenshot data");
    };
    IpcResponse::ok(serde_json::json!({ "data_base64": data }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval_answer(value: serde_json::Value) -> String {
        serde_json::json!({ "result": { "type": "object", "value": value } }).to_string()
    }

    #[test]
    fn page_answers_decode_the_same_for_the_live_app_and_hidden_chromium() {
        let found = eval_answer(serde_json::json!({ "ok": true, "x": 4.5, "y": 8, "tag": "a" }));
        let v = resolved_target(true, &found).unwrap();
        assert_eq!(target_point(&v), (4.5, 8.0));
        assert_eq!(target_point(&serde_json::json!({})), (0.0, 0.0));
        let missing = eval_answer(serde_json::json!({ "ok": false, "error": "element not found: @e9" }));
        assert_eq!(resolved_target(true, &missing).unwrap_err(), "element not found: @e9");
        assert_eq!(resolved_target(true, &eval_answer(serde_json::json!({}))).unwrap_err(), "element not found");
        assert_eq!(resolved_target(false, "boom").unwrap_err(), "CDP error: boom");

        let done = finished(true, "", "click", serde_json::json!({ "clicked": true }));
        assert!(done.ok && done.data.unwrap()["clicked"] == true);
        assert_eq!(finished(false, "gone", "press", serde_json::Value::Null).error.as_deref(), Some("press failed: gone"));

        // A text script that fails without a message falls back to the caller's own words.
        let failed = eval_answer(serde_json::json!({ "ok": false }));
        assert_eq!(decode_eval_response(true, &failed, EvalKind::Text("selector not found")).error.as_deref(), Some("selector not found"));
        assert_eq!(decode_eval_response(true, &failed, EvalKind::Text("text extraction failed")).error.as_deref(), Some("text extraction failed"));
        assert_eq!(decode_eval_response(true, &failed, EvalKind::Scroll).error.as_deref(), Some("scroll failed"));
        let text = eval_answer(serde_json::json!({ "ok": true, "text": "Hi" }));
        assert_eq!(decode_eval_response(true, &text, EvalKind::Text("x")).data.unwrap(), serde_json::json!({ "text": "Hi" }));
        assert_eq!(decode_eval_response(true, &text, EvalKind::Raw).data.unwrap()["value"]["text"], "Hi");
        assert_eq!(decode_eval_response(true, &text, EvalKind::Snapshot).data.unwrap()["text"], "Hi");
    }

    #[test]
    fn cdp_eval_and_screenshot_decoders_handle_exceptions_undefined_and_bad_payloads() {
        // extract_eval_value: CDP failure, invalid JSON, JS exceptions (description > text > fallback), undefined -> null.
        assert_eq!(extract_eval_value(false, "disconnected").unwrap_err(), "CDP error: disconnected");
        assert!(extract_eval_value(true, "not-json").unwrap_err().starts_with("invalid CDP JSON: "));
        let with_desc = serde_json::json!({
            "exceptionDetails": { "text": "Uncaught", "exception": { "description": "TypeError: nope" } }
        })
        .to_string();
        assert_eq!(extract_eval_value(true, &with_desc).unwrap_err(), "TypeError: nope");
        let with_text = serde_json::json!({ "exceptionDetails": { "text": "SyntaxError" } }).to_string();
        assert_eq!(extract_eval_value(true, &with_text).unwrap_err(), "SyntaxError");
        let bare_exc = serde_json::json!({ "exceptionDetails": {} }).to_string();
        assert_eq!(extract_eval_value(true, &bare_exc).unwrap_err(), "JavaScript exception");
        let undef = serde_json::json!({ "result": { "type": "undefined" } }).to_string();
        assert_eq!(extract_eval_value(true, &undef).unwrap(), serde_json::Value::Null);
        let obj_no_val = serde_json::json!({ "result": { "type": "object", "className": "Window" } }).to_string();
        assert_eq!(extract_eval_value(true, &obj_no_val).unwrap()["className"], "Window");

        // decode_screenshot_response: ok, CDP error, invalid JSON, missing data field.
        let ok_shot = decode_screenshot_response(true, r#"{"data":"iVBORw0KGgo="}"#);
        assert!(ok_shot.ok && ok_shot.data.unwrap()["data_base64"] == "iVBORw0KGgo=");
        assert_eq!(decode_screenshot_response(false, "not attached").error.as_deref(), Some("screenshot failed: not attached"));
        assert_eq!(decode_screenshot_response(true, "{").error.as_deref(), Some("invalid screenshot JSON from Chromium"));
        assert_eq!(decode_screenshot_response(true, "{}").error.as_deref(), Some("Chromium returned no screenshot data"));
    }

    #[test]
    fn a_request_line_round_trips_and_bad_lines_answer_an_error() {
        let (mut client, server) = UnixStream::pair().unwrap();
        client.write_all(b"{\"op\":\"status\"}\n").unwrap();
        assert!(matches!(read_request(&server), Some(Ok(IpcRequest::Status))));
        client.write_all(b"not json\n").unwrap();
        let bad = read_request(&server).unwrap().unwrap_err();
        assert!(bad.error.unwrap().starts_with("invalid request JSON: "));
        drop(client);
        assert!(read_request(&server).is_none(), "a client that sent nothing gets no answer");

        let (mut a, b) = UnixStream::pair().unwrap();
        write_response(&mut a, &IpcResponse::err("nope"));
        let mut line = String::new();
        BufReader::new(&b).read_line(&mut line).unwrap();
        assert_eq!(line, "{\"ok\":false,\"error\":\"nope\"}\n");
    }
}
