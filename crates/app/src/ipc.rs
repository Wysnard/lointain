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

use lointain_core::agent_policy::{self, ActionGuardDecision, HeldPress, LinkApproval, OriginDrift, TypeOriginPin, WeighDecision};
use lointain_core::cli::{FolderCmd, FolderInfo, IpcRequest, IpcResponse, SpaceInfo, StatusInfo, TabInfo};
use lointain_core::commands::Action;
use lointain_core::page_op::{self, OpEffect, OpEvent, PageOp, PageRequest, resolved_target};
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
                None => rx.recv_timeout(Duration::from_secs(65)).unwrap_or_else(|_| IpcResponse::err("timed out waiting for Lointain")),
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

/// Structured transport error from [`send_request_typed`], separating connection failures
/// ("not running") from socket read timeouts ("busy with another command") so callers never print
/// raw OS socket errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpcError {
    Connect(String),
    Timeout,
    Other(String),
}

impl IpcError {
    /// Formats this transport error for CLI output, naming `session` when talking to a named
    /// `--session` daemon.
    pub fn into_cli_message(self, session: Option<&str>) -> String {
        match self {
            IpcError::Timeout => match session {
                Some(name) => format!("session '{name}' is busy with another command"),
                None => "Lointain is busy with another command".into(),
            },
            IpcError::Connect(m) | IpcError::Other(m) => m,
        }
    }
}

/// Sends one `IpcRequest` to a running Unix socket and returns the parsed `IpcResponse`.
pub fn send_request(socket_path: &Path, req: &IpcRequest, timeout: Duration) -> Result<IpcResponse, String> {
    send_request_watched(socket_path, req, timeout, |_| {})
}

/// Like [`send_request`], preserving structured connect vs read-timeout errors for CLI UX.
pub fn send_request_typed(socket_path: &Path, req: &IpcRequest, timeout: Duration) -> Result<IpcResponse, IpcError> {
    send_request_watched_typed(socket_path, req, timeout, |_| {})
}

/// [`send_request`], showing `connected` the connection before the request goes, so the caller
/// can shut it down from another thread.
pub fn send_request_watched(socket_path: &Path, req: &IpcRequest, timeout: Duration, connected: impl FnOnce(&UnixStream)) -> Result<IpcResponse, String> {
    send_request_watched_typed(socket_path, req, timeout, connected).map_err(|e| e.into_cli_message(None))
}

/// [`send_request_watched`] returning structured [`IpcError`].
pub fn send_request_watched_typed(
    socket_path: &Path,
    req: &IpcRequest,
    timeout: Duration,
    connected: impl FnOnce(&UnixStream),
) -> Result<IpcResponse, IpcError> {
    let mut stream = UnixStream::connect(socket_path)
        .map_err(|e| IpcError::Connect(format!("could not connect to {}: {e}", socket_path.display())))?;
    connected(&stream);
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut json = serde_json::to_string(req).map_err(|e| IpcError::Other(e.to_string()))?;
    json.push('\n');
    stream.write_all(json.as_bytes()).map_err(|e| IpcError::Other(format!("IPC write failed: {e}")))?;
    stream.flush().map_err(|e| IpcError::Other(format!("IPC flush failed: {e}")))?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).map_err(|e| {
        if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) {
            IpcError::Timeout
        } else {
            IpcError::Other(format!("IPC read failed: {e}"))
        }
    })?;
    if line.is_empty() {
        return Err(IpcError::Other("Lointain closed the connection without an answer: did it quit?".into()));
    }
    serde_json::from_str::<IpcResponse>(line.trim()).map_err(|e| IpcError::Other(format!("invalid IPC response: {e}")))
}

// ---- In-flight async page operations (CDP / Goto / Wait) -------------------------------------

/// Origin/URL pin and caller state carried by an active bar-task `Click` or `Type` page operation
/// so `ClickResolve` (before `Input.dispatchMouseEvent`), `TypeFocus` (before `Input.insertText`),
/// and `TypeInsert`/`StateReadback` (before `Enter`) re-verify pinning (closing G4 + post-weigh
/// Click drift) and caller liveness.
struct ActionGuard {
    fid: lointain_core::FolderId,
    pin: TypeOriginPin,
    req: Box<IpcRequest>,
    caller: Arc<AtomicBool>,
    /// The person said yes somewhere on the way here: to the press, or to where its words or link go.
    agreed: bool,
    /// They typed something after that ([`person_spoke`]).
    spoken: bool,
}

/// A bar task's operation whose answer holds something of the page. A read was noted at dispatch and
/// is noted again on completion only if the tab went to another origin meanwhile (no second cookie
/// probe otherwise). A click, a typing or a wait (`when_answered`) is a read once it is answered.
struct ReadRun {
    fid: lointain_core::FolderId,
    tab: TabId,
    tok: String,
    /// The tab's address at dispatch.
    url: String,
    when_answered: bool,
}

enum ActiveOp {
    /// Shared pure page automation operation (`Click`, `Type`, `Press`, `Goto`, `Wait`, `Eval`,
    /// `Snapshot`, `Text`, `Scroll`, `Screenshot`).
    Page {
        op: PageOp,
        origin: Instant,
        read_run: Option<ReadRun>,
        action_guard: Option<ActionGuard>,
        /// Whoever asked, where the socket watches for them going.
        caller: Option<Arc<AtomicBool>>,
        reply: mpsc::Sender<IpcResponse>,
    },
    /// An agent is about to press something: the page is asked what it is.
    /// `yes`: what the person said yes to, when it is asked again before the press they allowed.
    /// `approval`: their yes to where the link leads. The op owns it, so it ends with the op.
    Weigh {
        cdp_id: u64,
        fid: lointain_core::FolderId,
        req: Box<IpcRequest>,
        origin_pin: Option<TypeOriginPin>,
        approval: Option<LinkApproval>,
        yes: Option<HeldPress>,
        /// As in [`ActionGuard`].
        agreed: bool,
        caller: Arc<AtomicBool>,
        deadline: Instant,
        reply: mpsc::Sender<IpcResponse>,
    },
    /// The press waits for the person's yes (`agent_rows::hold`). It has no time of its own: the
    /// question has.
    Held {
        answer: mpsc::Receiver<IpcResponse>,
        fid: lointain_core::FolderId,
        what: HeldPress,
        origin_pin: Option<TypeOriginPin>,
        approval: Option<LinkApproval>,
        asked: Asked,
        req: Box<IpcRequest>,
        caller: Arc<AtomicBool>,
        deadline: Instant,
        reply: mpsc::Sender<IpcResponse>,
    },
    /// A cross-origin outbound data transfer waits for the person's yes (`agent_egress`).
    HeldEgress {
        answer: mpsc::Receiver<IpcResponse>,
        fid: lointain_core::FolderId,
        egress_key: String,
        origin_pin: Option<TypeOriginPin>,
        asked: Asked,
        req: Box<IpcRequest>,
        caller: Arc<AtomicBool>,
        deadline: Instant,
        reply: mpsc::Sender<IpcResponse>,
    },
}

/// The question a held press waits on. When the press goes (its tab closed, its run or its agent
/// gone) so does the question: nothing would come of a yes.
struct Asked(Arc<AtomicBool>);

impl Drop for Asked {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

impl ActiveOp {
    fn deadline(&self) -> Instant {
        match self {
            ActiveOp::Page { op, origin, .. } => *origin + Duration::from_millis(op.deadline_ms()),
            ActiveOp::Weigh { deadline, .. }
            | ActiveOp::Held { deadline, .. }
            | ActiveOp::HeldEgress { deadline, .. } => *deadline,
        }
    }

    /// Whoever asked stopped waiting: nothing is done behind their back.
    fn caller_gone(&self) -> bool {
        match self {
            ActiveOp::Page { caller, .. } => caller.as_ref(),
            ActiveOp::Weigh { caller, .. } | ActiveOp::Held { caller, .. } | ActiveOp::HeldEgress { caller, .. } => Some(caller),
        }
        .is_some_and(|gone| gone.load(Ordering::Acquire))
    }

    fn reply_timeout(self) {
        self.reply_err(lointain_core::cli::PAGE_TIMEOUT);
    }

    fn reply_err(self, msg: &str) {
        match self {
            ActiveOp::Page { reply, .. }
            | ActiveOp::Weigh { reply, .. }
            | ActiveOp::Held { reply, .. }
            | ActiveOp::HeldEgress { reply, .. } => {
                let _ = reply.send(IpcResponse::err(msg));
            }
        }
    }
}

/// The agent run an op serves: its token and the tab it is for (none for a plain wait). Memory only,
/// like the token itself.
#[derive(Clone)]
struct Tag {
    token: String,
    tab: Option<TabId>,
    /// Its command acts on the page, so the tab is its own until the op is over ([`tab_is_busy`]).
    acts: bool,
}

type RunTag = Option<Tag>;

thread_local! {
    static OPS: std::cell::RefCell<Vec<(RunTag, ActiveOp)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The run the request being dispatched serves, so the ops it starts carry it.
    static SERVING: std::cell::RefCell<RunTag> = const { std::cell::RefCell::new(None) };
    /// The caller flag of the request being dispatched, when it came over the socket.
    static CALLER: std::cell::RefCell<Option<Arc<AtomicBool>>> = const { std::cell::RefCell::new(None) };
    /// Caller-specified timeout override (ms) for the request currently being dispatched.
    static OP_TIMEOUT: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    /// Pending `HasSessionCookies` probes (`req -> (FolderId, run_token)`) for agent egress tainting.
    static COOKIE_PROBES: std::cell::RefCell<std::collections::HashMap<u64, (lointain_core::FolderId, String)>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Scoped timeout override set while dispatching `IpcRequest::WithTimeout`.
struct OpTimeout(Option<u64>);

impl OpTimeout {
    fn start(timeout_ms: u64) -> Self {
        OpTimeout(OP_TIMEOUT.replace(Some(timeout_ms)))
    }
}

impl Drop for OpTimeout {
    fn drop(&mut self) {
        OP_TIMEOUT.set(self.0);
    }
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
        s.engine.send(Command::HasSessionCookies { tab: tab.into(), url: url.to_string(), jar, req });
    }
}

/// Records that the run over `fid` read `tab`, using the tab's currently recorded URL.
fn note_agent_read(s: &mut State, fid: lointain_core::FolderId, tab: TabId, token: &str) {
    let Some(url) = s.b.tab(tab).map(|t| t.url.clone()) else { return };
    note_agent_read_url(s, fid, tab, token, &url);
}

/// A weighed click or typing answered without being carried out still says something of the page (no
/// such element, a button that would pay), so the run has read it.
fn note_refused_press(s: &mut State, fid: lointain_core::FolderId, req: &IpcRequest) {
    let (IpcRequest::Click { tab: Some(tab), .. } | IpcRequest::Type { tab: Some(tab), .. }) = req else { return };
    if let Some(Tag { token, .. }) = SERVING.with(|r| r.borrow().clone()) {
        note_agent_read(s, fid, TabId(*tab), &token);
    }
}

/// The run a request is being dispatched for, set for the length of one scope: dropped on every
/// path out (an early refusal included), so no later op of the person's carries a run's tag or
/// keeps a copy of its token.
struct Serving(RunTag);

impl Serving {
    fn start(tag: Tag) -> Serving {
        Serving(SERVING.with(|r| r.borrow_mut().replace(tag)))
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        let before = self.0.take();
        SERVING.with(|r| *r.borrow_mut() = before);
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

/// Whether a command that acts on the page of `tab` is under way. There is no lock to forget: the ops
/// in flight say so themselves, and one that ends, however it does, leaves the list. Those that are
/// over and not yet swept (out of time, their caller gone) are swept first.
fn tab_is_busy(s: &mut State, tx: &mut Tx, tab: TabId) -> bool {
    let busy = || OPS.with(|o| o.borrow().iter().any(|(tag, _)| tag.as_ref().is_some_and(|t| t.acts && t.tab == Some(tab))));
    busy() && {
        // What goes on here is another command's, with a time of its own.
        let _theirs = OpTimeout(OP_TIMEOUT.replace(None));
        tick_ops(s, tx);
        busy()
    }
}

/// The person typed something to the agent of `fid` while it works: it may be "stop". What they said
/// yes to, of any kind, and is not made yet is not made; the agent is told, with their words.
pub fn person_spoke(s: &mut State, fid: lointain_core::FolderId) {
    if !HAS_ACTIVE_OPS.get() {
        return;
    }
    let not_done = agent_policy::spoken_since(page_op::ActionGuardStage::BeforeClickDispatch);
    step_ops(|op, next_ops| match op {
        // Words sent there would reach nobody, and be lost.
        gone if gone.caller_gone() => {}
        ActiveOp::Weigh { fid: on, agreed: true, req, reply, .. } if on == fid => {
            note_refused_press(s, fid, &req);
            reply_spoken(s, fid, not_done, &reply);
        }
        ActiveOp::Held { answer, fid: on, what, origin_pin, asked, req, caller, deadline, reply, .. } if on == fid => match unless_yes(answer) {
            // An earlier yes, to where the words go: it was asked before the press was.
            Some(_) if let IpcRequest::Type { tab: Some(id), text, .. } = &*req
                && let Some(url) = s.b.tab(TabId(*id)).map(|t| t.url.clone())
                && agent_policy::check_type_egress(s.runs.egress(fid), &url, text).is_some() =>
            {
                note_refused_press(s, fid, &req);
                reply_spoken(s, fid, not_done, &reply);
            }
            // One to where the link leads is asked for again.
            Some(answer) => next_ops.push(ActiveOp::Held { answer, fid, what, origin_pin, approval: None, asked, req, caller, deadline, reply }),
            None => {
                note_refused_press(s, fid, &req);
                reply_spoken(s, fid, not_done, &reply);
            }
        },
        ActiveOp::HeldEgress { answer, fid: on, egress_key, origin_pin, asked, req, caller, deadline, reply } if on == fid => match unless_yes(answer) {
            Some(answer) => next_ops.push(ActiveOp::HeldEgress { answer, fid, egress_key, origin_pin, asked, req, caller, deadline, reply }),
            None => {
                if matches!(*req, IpcRequest::Click { .. }) {
                    note_refused_press(s, fid, &req);
                }
                reply_spoken(s, fid, not_done, &reply);
            }
        },
        // Under way in the page: looked at where the next step would act.
        ActiveOp::Page { op, origin, read_run, action_guard: Some(mut g), caller, reply } if g.fid == fid => {
            g.spoken |= g.agreed;
            next_ops.push(ActiveOp::Page { op, origin, read_run, action_guard: Some(g), caller, reply });
        }
        other => next_ops.push(other),
    });
}

/// `answer`, unless a yes waits in it that no frame has acted on yet.
fn unless_yes(answer: mpsc::Receiver<IpcResponse>) -> Option<mpsc::Receiver<IpcResponse>> {
    match answer.try_recv() {
        Ok(resp) if is_yes(&resp) => None,
        Ok(resp) => {
            let (tell, again) = mpsc::channel();
            let _ = tell.send(resp);
            Some(again)
        }
        Err(_) => Some(answer),
    }
}

fn is_yes(resp: &IpcResponse) -> bool {
    resp.data.as_ref().is_some_and(|d| d["answer"] == "yes")
}

/// Refuses with `why`, and gives the agent the words it is told to follow.
fn reply_spoken(s: &mut State, fid: lointain_core::FolderId, why: &str, reply: &mpsc::Sender<IpcResponse>) {
    let mut resp = IpcResponse::err(why);
    let added = crate::agent_task::take_added(s, fid);
    if !added.is_empty() {
        resp.data = Some(serde_json::json!({ "added": added }));
    }
    let _ = reply.send(resp);
}

/// Ends every op whose run is over or whose tab left the run's folder: an agent learns nothing
/// more about a page once its token stops reaching it.
fn drop_lapsed_ops(s: &mut State) {
    OPS.with(|o| {
        let ops = std::mem::take(&mut *o.borrow_mut());
        let mut kept = Vec::with_capacity(ops.len());
        for (tag, op) in ops {
            let live = match &tag {
                None => true,
                Some(Tag { token, tab: Some(tab), .. }) => s.runs.reaches_tab(token, *tab, &s.b),
                Some(Tag { token, tab: None, .. }) => s.runs.folder(token, &s.b).is_some(),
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
        // What a step starts (a press after its yes) serves the same run.
        let serving = tag.clone().map(Serving::start);
        step(op, &mut stepped);
        drop(serving);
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

/// Applies side effects emitted by [`PageOp::start`] or [`PageOp::step`] on the live browser.
fn apply_page_effects(
    s: &mut State,
    effects: Vec<OpEffect>,
    is_snapshot: bool,
    read_run: &Option<ReadRun>,
    reply: &mpsc::Sender<IpcResponse>,
) -> Option<Duration> {
    let mut wake: Option<Duration> = None;
    for eff in effects {
        match eff {
            OpEffect::SendCdp { id, tab, method, params } => {
                s.engine.send(Command::Cdp { id, tab: TabId(tab).into(), method, params });
            }
            OpEffect::WakeAfterMs(ms) => {
                let d = Duration::from_millis(ms);
                wake = Some(wake.map_or(d, |cur| cur.min(d)));
            }
            OpEffect::Complete(resp) => {
                // A click, a typing or a wait answers with the page's words: the run has now read
                // the page it was sent to, and the one it ends on.
                // Re-taint on completion for every read op (`Text`, `Screenshot`, `Snapshot`),
                // including error/exception answers (a thrown JS exception can carry page text),
                // when the tab moved to a different origin since dispatch (G2). A snapshot also
                // names the page it read, and that one is looked at again even on the same origin:
                // the page may have signed in while it was being read.
                if let Some(r) = read_run
                    && s.runs.folder(&r.tok, &s.b) == Some(r.fid)
                {
                    let tab_url = s.b.tab(r.tab).map(|t| t.url.clone()).unwrap_or_default();
                    let sent_to = lointain_core::agent_egress::origin_of(&r.url);
                    if r.when_answered {
                        note_agent_read_url(s, r.fid, r.tab, &r.tok, &r.url);
                    }
                    let moved = agent_policy::should_retaint_on_read_complete(sent_to.as_deref(), &tab_url);
                    if moved {
                        note_agent_read_url(s, r.fid, r.tab, &r.tok, &tab_url);
                    }
                    if is_snapshot
                        && let Some(snap_url) = resp.data.as_ref().and_then(|d| d["url"].as_str())
                        && !(moved && lointain_core::agent_egress::origin_of(snap_url) == lointain_core::agent_egress::origin_of(&tab_url))
                    {
                        note_agent_read_url(s, r.fid, r.tab, &r.tok, snap_url);
                    }
                }
                let _ = reply.send(resp);
            }
            OpEffect::CompleteGoto { tab } => {
                if s.pages.recovery(TabId(tab)).is_some_and(|r| r.kind == crate::recovery::RecoveryKind::Crashed) {
                    let _ = reply.send(IpcResponse::err(page_op::TAB_CRASHED));
                } else {
                    let info = tab_info(s, TabId(tab));
                    let _ = reply.send(IpcResponse::ok(info));
                }
            }
        }
    }
    wake
}

/// Starts a [`PageOp`] and executes its initial effects, returning any in-flight [`ActiveOp`] and
/// requested wakeup cadence.
fn start_page_op_raw(
    s: &mut State,
    tab: u64,
    req: PageRequest,
    action_guard: Option<ActionGuard>,
    caller: Option<Arc<AtomicBool>>,
    reply: mpsc::Sender<IpcResponse>,
) -> (Option<ActiveOp>, Option<Duration>) {
    let origin = Instant::now();
    let is_snapshot = matches!(req, PageRequest::Snapshot { .. });
    let when_answered = agent_policy::answer_carries_page_words(&req);
    let read_run = if when_answered || agent_policy::is_page_request_read(&req) {
        SERVING.with(|r| r.borrow().clone()).and_then(|Tag { token: tok, tab: t, .. }| {
            let fid = s.runs.folder(&tok, &s.b)?;
            let read_tab = t.unwrap_or(TabId(tab));
            let url = s.b.tab(read_tab).map(|tb| tb.url.clone()).unwrap_or_default();
            crate::agent_rows::is_task(s, fid).then(|| ReadRun { fid, tab: read_tab, tok, url, when_answered })
        })
    } else {
        None
    };
    let timeout_override = OP_TIMEOUT.get();
    let only_on = action_guard.as_ref().and_then(|g| g.pin.page.clone());
    let (next, effects) = PageOp::start_with_timeout(tab, req, timeout_override, only_on.as_deref(), 0, &mut next_cdp_id);
    let wake = apply_page_effects(s, effects, is_snapshot, &read_run, &reply);
    let active = next.map(|op| ActiveOp::Page { op, origin, read_run, action_guard, caller, reply });
    (active, wake)
}

/// Starts a [`PageOp`], pushes it onto `OPS` if still in flight, and arms `tx.wake_after`.
fn start_page_op(s: &mut State, tx: &mut Tx, tab: u64, req: PageRequest, reply: mpsc::Sender<IpcResponse>) {
    let caller = CALLER.with(|c| c.borrow().clone());
    let (active, wake) = start_page_op_raw(s, tab, req, None, caller, reply);
    if let Some(op) = active {
        push_op(op);
    }
    if let Some(d) = wake {
        tx.wake_after(d);
    }
}

/// Steps a single [`ActiveOp::Page`] with `event` at `now`, delegating action checkpoints
/// (`ClickResolve`, `TypeFocus`, `TypeInsert`, `StateReadback`) to [`agent_policy::check_action_guard`].
fn step_page_active(
    s: &mut State,
    op: PageOp,
    origin: Instant,
    read_run: Option<ReadRun>,
    mut action_guard: Option<ActionGuard>,
    caller: Option<Arc<AtomicBool>>,
    reply: mpsc::Sender<IpcResponse>,
    event: OpEvent<'_>,
    now: Instant,
) -> (Option<ActiveOp>, Option<Duration>) {
    if let OpEvent::CdpResult { id, ok, result } = event
        && let Some(stage) = op.action_guard_stage(id, ok)
        && let Some(guard) = action_guard.take()
    {
        let current_url = s.b.tab(TabId(op.tab())).map(|t| t.url.clone()).unwrap_or_default();
        let text = match &*guard.req {
            IpcRequest::Type { text, .. } => Some(text.as_str()),
            _ => None,
        };
        let click_already_done = stage == page_op::ActionGuardStage::BeforeClickDispatch
            && page_op::click_resolve_already_done(ok, result);
        let decision = match agent_policy::check_action_guard(
            stage,
            &guard.pin,
            &current_url,
            s.pages.pending(TabId(op.tab())),
            text,
            guard.caller.load(Ordering::Acquire),
            click_already_done,
            s.runs.egress(guard.fid),
        ) {
            ActionGuardDecision::Proceed => agent_policy::check_answer_address(stage, &guard.pin, op.answer_address(ok, result).as_deref()),
            no => no,
        };
        let decision = match decision {
            ActionGuardDecision::Proceed if guard.spoken && !click_already_done => ActionGuardDecision::FailClosed(agent_policy::spoken_since(stage)),
            other => other,
        };
        match decision {
            ActionGuardDecision::Cancelled => return (None, None),
            ActionGuardDecision::Proceed => {
                action_guard = Some(guard);
            }
            ActionGuardDecision::Rehold { hold, new_pin } => {
                let held = hold_egress_op(s, guard.fid, hold, Some(new_pin), guard.req, guard.caller, reply);
                return (Some(held), Some(Duration::from_millis(50)));
            }
            ActionGuardDecision::FailClosed(msg) => {
                // Refusing here says the press got this far, so the element was there: the page it
                // was found on is read, and so is the one the tab shows now.
                if let Some(Tag { token, .. }) = SERVING.with(|r| r.borrow().clone()) {
                    note_agent_read_url(s, guard.fid, TabId(op.tab()), &token, &guard.pin.expected_url);
                }
                note_refused_press(s, guard.fid, &guard.req);
                if guard.spoken {
                    reply_spoken(s, guard.fid, msg, &reply);
                } else {
                    let _ = reply.send(IpcResponse::err(msg));
                }
                return (None, None);
            }
        }
    }
    let now_ms = now.saturating_duration_since(origin).as_millis().min(u64::MAX as u128) as u64;
    let is_snapshot = op.is_snapshot();
    let (next, effects) = op.step(event, now_ms, &mut next_cdp_id);
    let wake = apply_page_effects(s, effects, is_snapshot, &read_run, &reply);
    let active = next.map(|op| ActiveOp::Page { op, origin, read_run, action_guard, caller, reply });
    (active, wake)
}

/// Forwards an engine event to every in-flight [`ActiveOp::Page`]. A press still being weighed or
/// asked about ends with its page too, and so does its question: nothing would come of a yes.
fn dispatch_page_event(s: &mut State, event: OpEvent<'_>) {
    if !HAS_ACTIVE_OPS.get() {
        return;
    }
    drop_lapsed_ops(s);
    let now = Instant::now();
    step_ops(|op, next_ops| match op {
        ActiveOp::Page { op, origin, read_run, action_guard, caller, reply } => {
            if let (Some(next), _) = step_page_active(s, op, origin, read_run, action_guard, caller, reply, event, now) {
                next_ops.push(next);
            }
        }
        ActiveOp::Weigh { fid, req, reply, .. } | ActiveOp::Held { fid, req, reply, .. } | ActiveOp::HeldEgress { fid, req, reply, .. }
            if page_gone(&req, event).is_some() =>
        {
            note_refused_press(s, fid, &req);
            let _ = reply.send(IpcResponse::err(page_gone(&req, event).unwrap_or_default()));
        }
        other => next_ops.push(other),
    });
}

/// Why a click or a typing that has not been made has no page to be made on any more. A `goto` has
/// none to lose: it is how a crashed tab comes back.
fn page_gone(req: &IpcRequest, event: OpEvent<'_>) -> Option<&'static str> {
    let (IpcRequest::Click { tab: Some(on), .. } | IpcRequest::Type { tab: Some(on), .. }) = req else { return None };
    match event {
        OpEvent::Crashed { tab } if tab == *on => Some(page_op::TAB_CRASHED),
        OpEvent::Slept { tab } if tab == *on => Some(page_op::TAB_SLEPT),
        _ => None,
    }
}

/// Called from `State::on_engine` when `Event::CdpResult` arrives.
pub fn on_cdp_result(s: &mut State, id: u64, ok: bool, result: &str) {
    if !HAS_ACTIVE_OPS.get() {
        return;
    }
    drop_lapsed_ops(s);
    let now = Instant::now();
    step_ops(|op, next_ops| match op {
        ActiveOp::Weigh { cdp_id, fid, req, origin_pin, approval, yes, agreed, caller, reply, .. } if cdp_id == id => {
            if let Some(next) = weighed(s, fid, req, origin_pin, approval, resolved_target(ok, result), yes, agreed, caller, reply) {
                next_ops.push(next);
            }
        }
        ActiveOp::Page { op, origin, read_run, action_guard, caller, reply } => {
            if let (Some(next), _) = step_page_active(s, op, origin, read_run, action_guard, caller, reply, OpEvent::CdpResult { id, ok, result }, now) {
                next_ops.push(next);
            }
        }
        other => next_ops.push(other),
    });
}

/// The URL being superseded on `id`: the in-flight `pending` navigation if one has not committed
/// yet, else the tab's currently committed URL. Matches headless `tab.url` for O -> A -> B navs.
fn superseded_url(s: &State, id: TabId) -> Option<String> {
    s.pages.pending(id).map(str::to_string).or_else(|| s.b.tab(id).map(|t| t.url.clone()))
}

/// Called from `State::on_engine` when `Event::Loading` arrives (after `tab.loading` is updated).
pub fn on_loading(s: &mut State, id: TabId, loading: bool) {
    dispatch_page_event(s, OpEvent::Loading { tab: id.0, loading });
}

/// Called from `State::on_engine` when `Event::LoadFailed` arrives.
pub fn on_load_failed(s: &mut State, id: TabId, url: &str) {
    dispatch_page_event(s, OpEvent::LoadFailed { tab: id.0, url });
}

/// Called from `State::on_engine` when `Event::LoadFailedDetail` arrives.
pub fn on_load_failed_detail(s: &mut State, id: TabId, url: &str, code: i32, error: &str) {
    if code != 0 && lointain_engine::is_ignored_load_error(code, error) {
        return;
    }
    dispatch_page_event(s, OpEvent::LoadFailedDetail { tab: id.0, url, error });
}

/// Called from `State::on_engine` when `Event::Crashed` arrives.
pub fn on_crashed(s: &mut State, id: TabId) {
    dispatch_page_event(s, OpEvent::Crashed { tab: id.0 });
}

/// Called from `State::forget_tab` whenever a tab's page closes (Cmd+W, tab X, Space delete,
/// End Private, folder close, IPC `Close`, or `Event::Closed` via `close_for_good`).
pub fn on_closed(s: &mut State, tab: u64) {
    dispatch_page_event(s, OpEvent::Closed { tab });
}

/// Called from `sleep::put_to_sleep` when a tab's Chromium page is released (sleeping or rehomed
/// to another cookie jar) while the tab itself remains open.
pub fn on_slept(s: &mut State, tab: u64) {
    dispatch_page_event(s, OpEvent::Slept { tab });
}

/// Asks the page what an agent's press would do.
#[allow(clippy::too_many_arguments)]
fn weigh_op(
    s: &mut State,
    fid: lointain_core::FolderId,
    req: Box<IpcRequest>,
    origin_pin: Option<TypeOriginPin>,
    approval: Option<LinkApproval>,
    yes: Option<HeldPress>,
    agreed: bool,
    caller: Arc<AtomicBool>,
    reply: mpsc::Sender<IpcResponse>,
) -> ActiveOp {
    let (tab, target, submit) = match &*req {
        IpcRequest::Click { tab: Some(t), target } => (*t, target, false),
        IpcRequest::Type { tab: Some(t), target, .. } => (*t, target, true),
        other => unreachable!("only a click or a typing is weighed: {other:?}"),
    };
    let cdp_id = send_eval_cdp(s.engine.as_mut(), tab, &lointain_core::cli::weigh_target_js(target, submit));
    ActiveOp::Weigh { cdp_id, fid, req, origin_pin, approval, yes, agreed, caller, deadline: Instant::now() + Duration::from_secs(15), reply }
}

/// Applies the pure [`agent_policy::decide_weigh`] decision for an agent `Click` or
/// `Type { submit: true }`: enforces caller liveness (G5), mid-weigh `Type` origin pinning (G4),
/// strict target parsing, cross-origin link egress, and post-approval risk revalidation.
#[allow(clippy::too_many_arguments)]
fn weighed(
    s: &mut State,
    fid: lointain_core::FolderId,
    req: Box<IpcRequest>,
    origin_pin: Option<TypeOriginPin>,
    approval: Option<LinkApproval>,
    said: Result<serde_json::Value, String>,
    yes: Option<HeldPress>,
    agreed: bool,
    caller: Arc<AtomicBool>,
    reply: mpsc::Sender<IpcResponse>,
) -> Option<ActiveOp> {
    let tab = match &*req {
        IpcRequest::Click { tab, .. } | IpcRequest::Type { tab, .. } => *tab,
        _ => None,
    };
    let current_url = tab.and_then(|t| s.b.tab(TabId(t))).map(|t| t.url.clone()).unwrap_or_default();
    let type_text = match &*req {
        IpcRequest::Type { text, .. } => Some(text.as_str()),
        _ => None,
    };
    let type_context = origin_pin.as_ref().zip(type_text);
    let egress = s.runs.egress(fid).map(|g| approval.as_ref().map_or_else(|| g.clone(), |a| a.seen_by(g)));
    let pending_url = tab.and_then(|t| s.pages.pending(TabId(t))).map(str::to_string);
    let decision = agent_policy::decide_weigh(
        caller.load(Ordering::Acquire),
        said,
        current_url.clone(),
        pending_url.as_deref(),
        type_context,
        yes.as_ref(),
        egress.as_ref(),
        |risk, page, target| crate::agent_task::take_grant(s, fid, risk, page, target),
    );
    match decision {
        WeighDecision::Cancelled => None,
        WeighDecision::FailClosed(msg) => {
            note_refused_press(s, fid, &req);
            let _ = reply.send(IpcResponse::err(msg));
            None
        }
        WeighDecision::HoldEgress { hold, pin } => Some(hold_egress_op(s, fid, hold, pin, req, caller, reply)),
        WeighDecision::HoldRisk { what, question, price } => {
            let (tell, answer) = mpsc::channel();
            let clock = s.agent_rows.now_ms as f64 / 1000.0;
            let asked = Asked(Arc::default());
            if !crate::agent_rows::hold(s, fid, &question, clock, tell.clone(), asked.0.clone()) {
                let _ = tell.send(IpcResponse::err("a question of yours is still open: wait for its answer first"));
            } else if let (Some(price), Some(id)) = (price, s.agent_rows.desk.on(fid).map(|q| q.id)) {
                s.agent_rows.desk.explain(fid, id, &price);
            }
            Some(ActiveOp::Held {
                answer,
                fid,
                what,
                origin_pin,
                approval,
                asked,
                req,
                caller,
                deadline: Instant::now() + Duration::from_secs(lointain_core::agent_row::MAX_WAIT_SECS + 5),
                reply,
            })
        }
        WeighDecision::Proceed { approved, page } => {
            // The page that was weighed, and shown to the person, not the one the command came in on.
            let pin = TypeOriginPin::weighed(&current_url, page, approved);
            let action_guard = Some(ActionGuard { fid, pin, req: req.clone(), caller, agreed: agreed || approved, spoken: false });
            Some(press_op(s, *req, action_guard, reply))
        }
    }
}

/// Holds a cross-origin outbound data transfer for the person's confirmation.
fn hold_egress_op(
    s: &mut State,
    fid: lointain_core::FolderId,
    hold: lointain_core::agent_egress::EgressHold,
    origin_pin: Option<TypeOriginPin>,
    req: Box<IpcRequest>,
    caller: Arc<AtomicBool>,
    reply: mpsc::Sender<IpcResponse>,
) -> ActiveOp {
    let (tell, answer) = mpsc::channel();
    let clock = s.agent_rows.now_ms as f64 / 1000.0;
    let asked = Asked(Arc::default());
    if !crate::agent_rows::hold_send(s, fid, &hold.question, &hold.details, clock, tell.clone(), asked.0.clone()) {
        let _ = tell.send(IpcResponse::err("a question of yours is still open: wait for its answer first"));
    }
    ActiveOp::HeldEgress {
        answer,
        fid,
        egress_key: hold.key,
        origin_pin,
        asked,
        req,
        caller,
        deadline: Instant::now() + Duration::from_secs(lointain_core::agent_row::MAX_WAIT_SECS + 5),
        reply,
    }
}

/// Starts a click or a typing that passed the policy gate.
fn press_op(s: &mut State, req: IpcRequest, action_guard: Option<ActionGuard>, reply: mpsc::Sender<IpcResponse>) -> ActiveOp {
    let Ok((Some(tab), page_req)) = PageRequest::try_from_ipc(req) else {
        unreachable!("only a click or a typing with a tab is weighed");
    };
    let caller = action_guard.as_ref().map(|g| g.caller.clone());
    start_page_op_raw(s, tab, page_req, action_guard, caller, reply).0.expect("Click and Type always start async PageOp")
}

fn tick_ops(s: &mut State, tx: &mut Tx) {
    drop_lapsed_ops(s);
    let now = Instant::now();
    let mut wake: Option<Duration> = None;
    let mut note_wake = |d: Duration| {
        wake = Some(wake.map_or(d, |cur| cur.min(d)));
    };
    step_ops(|op, next_ops| {
        if let ActiveOp::Page { op, origin, read_run, action_guard, caller, reply } = op {
            if caller.as_ref().is_some_and(|gone| gone.load(Ordering::Acquire)) {
                return;
            }
            let (next, w) = step_page_active(s, op, origin, read_run, action_guard, caller, reply, OpEvent::Tick, now);
            if let Some(d) = w {
                note_wake(d);
            }
            if let Some(op) = next {
                next_ops.push(op);
            }
            return;
        }
        if now >= op.deadline() {
            if let ActiveOp::Weigh { fid, req, .. } | ActiveOp::Held { fid, req, .. } = &op {
                note_refused_press(s, *fid, req);
            }
            op.reply_timeout();
            return;
        }
        match op {
            // The agent stopped waiting (including during Weigh — G5): drop cleanly so no action
            // executes behind its back and any `Asked` question comes off the desk.
            gone if gone.caller_gone() => {}
            ActiveOp::HeldEgress { answer, fid, egress_key, origin_pin, asked, req, caller, deadline, reply } => match answer.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    next_ops.push(ActiveOp::HeldEgress { answer, fid, egress_key, origin_pin, asked, req, caller, deadline, reply })
                }
                Ok(r) if is_yes(&r) => {
                    note_wake(Duration::from_millis(50));
                    // For `Type`, re-check the tab's current origin before typing (M7 + G4): if the
                    // tab navigated elsewhere while the question waited, re-hold or fail closed.
                    if let IpcRequest::Type { tab: Some(id), ref text, .. } = *req
                        && let Some(ref pin) = origin_pin
                    {
                        let current_url = s.b.tab(TabId(id)).map(|t| t.url.clone()).unwrap_or_default();
                        match agent_policy::check_type_origin_drift(pin, &current_url, text, s.runs.egress(fid)) {
                            OriginDrift::Unchanged => {}
                            OriginDrift::Rehold { hold, new_pin } => {
                                next_ops.push(hold_egress_op(s, fid, hold, Some(new_pin), req, caller, reply));
                                return;
                            }
                            OriginDrift::FailClosed(msg) => {
                                let _ = reply.send(IpcResponse::err(msg));
                                return;
                            }
                        }
                    }
                    // The yes covers one transfer. `Open`, `Goto` and `Type` make theirs right
                    // here; a link click has the page to look at again first, so it takes the
                    // approval along (`LinkApproval`). Nothing is written into the run's guard.
                    match *req {
                        IpcRequest::Folder { cmd } => {
                            if finish_agent_folder(s, fid, cmd, tx.clock(), reply) {
                                s.dirty = true;
                            }
                        }
                        IpcRequest::Goto { tab: Some(id), url, timeout_ms } => {
                            let nav_url = match agent_policy::resolve_agent_url_normalized(&url, &s.config().search.url) {
                                Ok(u) => u,
                                Err(e) => {
                                    let _ = reply.send(IpcResponse::err(e));
                                    return;
                                }
                            };
                            let prev_url = superseded_url(s, TabId(id));
                            navigate_out_of_view(s, TabId(id), &nav_url);
                            let (active, d) = start_page_op_raw(
                                s,
                                id,
                                PageRequest::Goto { timeout_ms, prev_url, target_url: Some(nav_url) },
                                None,
                                Some(caller),
                                reply,
                            );
                            if let Some(w) = d {
                                note_wake(w);
                            }
                            if let Some(op) = active {
                                next_ops.push(op);
                            }
                        }
                        req @ IpcRequest::Click { .. } => {
                            let approval = s.runs.egress(fid).map(|g| LinkApproval::new(egress_key, g));
                            next_ops.push(weigh_op(s, fid, Box::new(req), None, approval, None, true, caller, reply));
                        }
                        req @ IpcRequest::Type { submit: true, .. } => {
                            next_ops.push(weigh_op(s, fid, Box::new(req), origin_pin, None, None, true, caller, reply));
                        }
                        req @ IpcRequest::Type { submit: false, .. } => {
                            let action_guard = origin_pin.map(|pin| ActionGuard { fid, pin, req: Box::new(req.clone()), caller, agreed: true, spoken: false });
                            next_ops.push(press_op(s, req, action_guard, reply));
                        }
                        other => {
                            let _ = reply.send(IpcResponse::err(format!("unexpected held egress request: {other:?}")));
                        }
                    }
                }
                Ok(IpcResponse { data: Some(d), .. }) if d["answer"] == "words" => {
                    if matches!(*req, IpcRequest::Click { .. }) {
                        note_refused_press(s, fid, &req);
                    }
                    let _ = reply.send(IpcResponse::err(format!("not sent: the person was asked and answered {:?}. Do what that says", d["label"].as_str().unwrap_or_default())));
                }
                Ok(IpcResponse { error: Some(e), .. }) => {
                    if matches!(*req, IpcRequest::Click { .. }) {
                        note_refused_press(s, fid, &req);
                    }
                    let _ = reply.send(IpcResponse::err(format!("not sent: {e}")));
                }
                _ => {
                    if matches!(*req, IpcRequest::Click { .. }) {
                        note_refused_press(s, fid, &req);
                    }
                    let _ = reply.send(IpcResponse::err("not sent: the person was asked and said no. Do not try it another way: go on without it, or finish and say so"));
                }
            },
            // Nothing to look for between frames: what ends the wait wakes the app.
            ActiveOp::Held { answer, fid, what, origin_pin, approval, asked, req, caller, deadline, reply } => match answer.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    next_ops.push(ActiveOp::Held { answer, fid, what, origin_pin, approval, asked, req, caller, deadline, reply })
                }
                Ok(r) if is_yes(&r) => {
                    note_wake(Duration::from_millis(50));
                    next_ops.push(weigh_op(s, fid, req, origin_pin, approval, Some(what), true, caller, reply));
                }
                Ok(IpcResponse { data: Some(d), .. }) if d["answer"] == "words" => {
                    note_refused_press(s, fid, &req);
                    let _ = reply.send(IpcResponse::err(format!("not pressed: the person was asked and answered {:?}. Do what that says", d["label"].as_str().unwrap_or_default())));
                }
                Ok(IpcResponse { error: Some(e), .. }) => {
                    note_refused_press(s, fid, &req);
                    let _ = reply.send(IpcResponse::err(format!("not pressed: {e}")));
                }
                _ => {
                    note_refused_press(s, fid, &req);
                    let _ = reply.send(IpcResponse::err("not pressed: the person was asked and said no. Do not try it another way: go on without it, or finish and say so"));
                }
            },
            other => {
                note_wake(Duration::from_millis(50));
                next_ops.push(other);
            }
        }
    });
    if let Some(d) = wake {
        tx.wake_after_key(crate::wakes::COMMANDS, d);
    }
}

// ---- Request dispatch (shared between live socket & replay unit tests) -----------------------

fn dispatch_request(s: &mut State, tx: &mut Tx, req: IpcRequest, reply: mpsc::Sender<IpcResponse>) -> bool {
    match req {
        // Explicit `--timeout` wrapper around a page automation op.
        IpcRequest::WithTimeout { timeout_ms, req } => {
            let _timeout = OpTimeout::start(timeout_ms);
            dispatch_request(s, tx, *req, reply)
        }
        // An agent run: routed through the consolidated `lointain_core::agent_policy` gate.
        IpcRequest::AsAgent { token, req } => {
            let (inner, timeout_ms) = agent_policy::unwrap_agent_request(*req);
            let _timeout = timeout_ms.map(OpTimeout::start);
            let auth = match agent_policy::authorize(&s.runs, &s.b, &token, &inner) {
                Ok(auth) => auth,
                Err(e) => {
                    let _ = reply.send(IpcResponse::err(e));
                    return false;
                }
            };
            let (fid, tab) = (auth.fid, auth.tab);
            let is_task = crate::agent_rows::is_task(s, fid);
            // G3: Refuse disallowed bar-task commands (raw IPC `Press`) before logging or CDP.
            if let Err(e) = agent_policy::check_task_allowed(&inner, is_task) {
                let _ = reply.send(IpcResponse::err(e));
                return false;
            }
            // One command that acts on a page at a time in a tab. Before anything is noted of this one.
            if let Some(tab) = tab
                && agent_policy::waits_its_turn(&inner)
                && tab_is_busy(s, tx, tab)
            {
                let _ = reply.send(IpcResponse::err(agent_policy::TAB_BUSY));
                return false;
            }
            let tag = Tag { token: token.0.clone(), tab, acts: agent_policy::acts_on_page(&inner) };
            // What the run's row says it is doing while it has said nothing itself.
            if let Some(verb) = agent_policy::verb_of(&inner)
                && let Some(tab) = tab
            {
                if is_task {
                    crate::agent_task::block(s, tab, fid);
                }
                crate::agent_rows::note(s, fid, tab, verb, tx.clock());
            }
            // G2: Track read origins (and probe HttpOnly session cookies) on every read op
            // (`Text`, `Snapshot`, `Screenshot`; a bar task's `Eval` was refused above).
            if is_task
                && agent_policy::is_agent_read(&inner)
                && let Some(tab) = tab
            {
                note_agent_read(s, fid, tab, &token.0);
            }
            match inner {
                IpcRequest::Folder { cmd: FolderCmd::Ask { question, details, yes, no, wait_secs } } => {
                    let gone = CALLER.with(|c| c.borrow().clone()).unwrap_or_default();
                    crate::agent_rows::ask(s, fid, &question, yes.as_deref(), no.as_deref(), wait_secs, tx.clock(), reply, gone);
                    if let Some(d) = details {
                        crate::agent_rows::explain(s, fid, &d);
                    }
                    true
                }
                IpcRequest::Folder { cmd: FolderCmd::Open { url } } if is_task => {
                    if url.trim().is_empty() {
                        let _ = reply.send(IpcResponse::err("usage: lointain folders open <url> --token TOKEN: the address is empty"));
                        return false;
                    }
                    // G1: Reject dangerous explicit schemes before `resolve_url`.
                    let nav_url = match agent_policy::resolve_agent_url_normalized(&url, &s.config().search.url) {
                        Ok(u) => u,
                        Err(e) => {
                            let _ = reply.send(IpcResponse::err(e));
                            return false;
                        }
                    };
                    if let Err(e) = agent_policy::check_tab_limit(&s.runs, fid) {
                        let _ = reply.send(IpcResponse::err(e));
                        return false;
                    }
                    if let Some(egress) = agent_policy::check_open_egress(s.runs.egress(fid), &nav_url) {
                        let _serving = Serving::start(tag);
                        let caller = CALLER.with(|c| c.borrow().clone()).unwrap_or_default();
                        let op = hold_egress_op(s, fid, egress, None, Box::new(IpcRequest::Folder { cmd: FolderCmd::Open { url: nav_url } }), caller, reply);
                        push_op(op);
                        return true;
                    }
                    finish_agent_folder(s, fid, FolderCmd::Open { url: nav_url }, tx.clock(), reply)
                }
                IpcRequest::Folder { cmd } => finish_agent_folder(s, fid, cmd, tx.clock(), reply),
                IpcRequest::Goto { tab: Some(id), url, timeout_ms } => {
                    let _serving = Serving::start(tag);
                    // G1: Reject dangerous explicit schemes before `resolve_url`.
                    let nav_url = match agent_policy::resolve_agent_url_normalized(&url, &s.config().search.url) {
                        Ok(u) => u,
                        Err(e) => {
                            let _ = reply.send(IpcResponse::err(e));
                            return false;
                        }
                    };
                    if is_task
                        && let Some(egress) = agent_policy::check_open_egress(s.runs.egress(fid), &nav_url)
                    {
                        let caller = CALLER.with(|c| c.borrow().clone()).unwrap_or_default();
                        let op = hold_egress_op(s, fid, egress, None, Box::new(IpcRequest::Goto { tab: Some(id), url: nav_url, timeout_ms }), caller, reply);
                        push_op(op);
                        return true;
                    }
                    let prev_url = superseded_url(s, TabId(id));
                    navigate_out_of_view(s, TabId(id), &nav_url);
                    start_page_op(s, tx, id, PageRequest::Goto { timeout_ms, prev_url, target_url: Some(nav_url) }, reply);
                    true
                }
                // Typing into a field on a different origin after reading a sensitive origin can leak
                // via `oninput` even without `submit`; pin `expected_origin` through HeldEgress,
                // Weigh, TypeFocus, TypeInsert, and StateReadback (G4).
                IpcRequest::Type { tab: Some(id), target, text, clear, submit } if is_task => {
                    let _serving = Serving::start(tag);
                    if target_engine_tab(s, Some(id), &reply).is_none() {
                        return false;
                    }
                    let page_url = s.b.tab(TabId(id)).map(|t| t.url.clone()).unwrap_or_default();
                    if agent_policy::is_leaving(&page_url, s.pages.pending(TabId(id))) {
                        let _ = reply.send(IpcResponse::err(agent_policy::TYPE_PAGE_LEAVING));
                        return false;
                    }
                    let pin = TypeOriginPin::from_url(&page_url);
                    let caller = CALLER.with(|c| c.borrow().clone()).unwrap_or_default();
                    let req = IpcRequest::Type { tab: Some(id), target, text: text.clone(), clear, submit };
                    if let Some(egress) = agent_policy::check_type_egress(s.runs.egress(fid), &page_url, &text) {
                        let op = hold_egress_op(s, fid, egress, Some(pin), Box::new(req), caller, reply);
                        push_op(op);
                        return true;
                    }
                    if submit {
                        let op = weigh_op(s, fid, Box::new(req), Some(pin), None, None, false, caller, reply);
                        push_op(op);
                        tx.wake_after(Duration::from_millis(50));
                        false
                    } else {
                        let action_guard = Some(ActionGuard { fid, pin, req: Box::new(req.clone()), caller, agreed: false, spoken: false });
                        let op = press_op(s, req, action_guard, reply);
                        push_op(op);
                        tx.wake_after(Duration::from_millis(50));
                        false
                    }
                }
                // A press of a task's agent is looked at first; once weighed and approved,
                // `WeighDecision::Proceed` pins `ActionGuard` to the weighed page's URL/origin through `ClickResolve`.
                page @ IpcRequest::Click { .. } if is_task => {
                    let _serving = Serving::start(tag);
                    let Some(id) = target_engine_tab(s, tab.map(|t| t.0), &reply) else {
                        return false;
                    };
                    let page_url = s.b.tab(TabId(id)).map(|t| t.url.clone()).unwrap_or_default();
                    if agent_policy::is_leaving(&page_url, s.pages.pending(TabId(id))) {
                        let _ = reply.send(IpcResponse::err(agent_policy::CLICK_PAGE_LEAVING));
                        return false;
                    }
                    let caller = CALLER.with(|c| c.borrow().clone()).unwrap_or_default();
                    let op = weigh_op(s, fid, Box::new(page), None, None, None, false, caller, reply);
                    push_op(op);
                    tx.wake_after(Duration::from_millis(50));
                    false
                }
                page => {
                    // The ops this starts carry the run, and end with it.
                    let _serving = Serving::start(tag);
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
            let (target_tab, prev_url) = match tab {
                Some(id) => {
                    if s.b.tab(TabId(id)).is_none() {
                        let _ = reply.send(IpcResponse::err(format!("tab {id} not found")));
                        return false;
                    }
                    let prev = superseded_url(s, TabId(id));
                    s.select(TabId(id));
                    s.navigate_active(&resolved);
                    (s.b.current().active.map(|t| t.0).unwrap_or(id), prev)
                }
                None => {
                    let prev = s.b.current().active.and_then(|id| superseded_url(s, id));
                    s.navigate_active(&resolved);
                    match s.b.current().active {
                        Some(id) => (id.0, prev),
                        None => {
                            let _ = reply.send(IpcResponse::err("failed to open tab"));
                            return false;
                        }
                    }
                }
            };
            // Native Rune tabs (`lointain://settings`, `lointain://history`, redirected extension
            // manager addresses) load synchronously in Rune with zero Chromium navigation.
            if s.is_native_tab(TabId(target_tab)) {
                let _ = reply.send(IpcResponse::ok(tab_info(s, TabId(target_tab))));
                return true;
            }
            start_page_op(
                s,
                tx,
                target_tab,
                PageRequest::Goto { timeout_ms, prev_url, target_url: Some(resolved) },
                reply,
            );
            true
        }
        other => match PageRequest::try_from_ipc(other) {
            Ok((tab, page_req)) => {
                let tid = if page_req.needs_tab() {
                    let Some(tid) = target_engine_tab(s, tab, &reply) else { return false };
                    tid
                } else {
                    0
                };
                start_page_op(s, tx, tid, page_req, reply);
                false
            }
            Err(sync_req) => {
                let (resp, changed) = handle_sync_request(s, tx, sync_req);
                let _ = reply.send(resp);
                changed
            }
        },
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
                            if s.pages.is_live(t) {
                                s.engine.send(Command::CloseTab(t.into()));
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

/// Loads `url` in tab `id` without selecting it: an agent's page changes out of the person's way.
fn navigate_out_of_view(s: &mut State, id: TabId, url: &str) {
    let clean = url::strip_pdf_navpanes(url);
    s.leave_failed_load(id);
    s.ensure_engine_tab(id);
    s.engine.send(Command::Navigate { tab: id.into(), url: url::with_pdf_navpanes_hidden(&clean) });
    s.pages.set_pending(id, clean);
    if let Some(t) = s.b.tab_mut(id) {
        t.loading = true;
    }
    s.dirty = true;
}

/// Runs an agent folder command, attaches any late instructions added by the person, and sends the reply.
fn finish_agent_folder(
    s: &mut State,
    fid: lointain_core::FolderId,
    cmd: FolderCmd,
    clock: f64,
    reply: mpsc::Sender<IpcResponse>,
) -> bool {
    let (mut resp, changed) = agent_folder(s, fid, cmd, clock);
    if let Some(data) = resp.data.as_mut().filter(|d| d.is_object()) {
        let added = crate::agent_task::take_added(s, fid);
        if !added.is_empty() {
            data["added"] = serde_json::json!(added);
        }
    }
    let _ = reply.send(resp);
    changed
}

/// An agent run's own folder steps, on folder `fid` its token reaches (checked by `agent_policy::authorize`).
fn agent_folder(s: &mut State, fid: lointain_core::FolderId, cmd: FolderCmd, clock: f64) -> (IpcResponse, bool) {
    let Some(sid) = s.b.folder_space(fid) else { return (IpcResponse::err(lointain_core::agent_run::REFUSED), false) };
    match cmd {
        FolderCmd::Open { url } => {
            if url.trim().is_empty() {
                return (IpcResponse::err("usage: lointain folders open <url> --token TOKEN: the address is empty"), false);
            }
            // G1: Reject dangerous explicit schemes before `resolve_url` and enforce `may_visit`.
            let resolved = match agent_policy::resolve_agent_url(&url, &s.config().search.url) {
                Ok(u) => u,
                Err(e) => return (IpcResponse::err(e), false),
            };
            if let Err(e) = agent_policy::check_tab_limit(&s.runs, fid) {
                return (IpcResponse::err(e), false);
            }
            match s.b.new_tab_in_folder(sid, fid, &resolved) {
                Ok(id) => {
                    s.runs.opened(fid, id);
                    // Before its page is made: a first load that is a download is refused too.
                    crate::agent_task::block(s, id, fid);
                    crate::agent_rows::note(s, fid, id, lointain_core::agent_row::Verb::Open, clock);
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
            let is_task = crate::agent_rows::is_task(s, fid);
            let ids: Vec<_> = s.b.space(sid).into_iter().flat_map(|sp| sp.ordered())
                .filter(|&id| s.runs.accessible(fid, id, &s.b)).collect();
            let tabs: Vec<serde_json::Value> = ids.into_iter()
                .filter_map(|id| {
                    let t = id.0;
                    let mut tab = serde_json::to_value(tab_info(s, TabId(t))?).ok()?;
                    // M4: Redact path/query/fragment from unread pre-existing tabs for bar tasks.
                    if let Some(raw_url) = tab["url"].as_str()
                        && let Some(origin) = agent_policy::redact_unread_tab_url(
                            is_task,
                            s.runs.is_own_tab(fid, TabId(t)),
                            s.runs.egress(fid),
                            raw_url,
                        )
                    {
                        tab["url"] = serde_json::Value::String(origin);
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
        crashed: s.pages.recovery(id).is_some_and(|r| r.kind == crate::recovery::RecoveryKind::Crashed),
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
            let _ = reply.send(IpcResponse::err(page_op::NO_ACTIVE_TAB));
            return None;
        }
    };
    if let Some(url) = s.b.tab(id).map(|t| t.url.as_str())
        && let Err(msg) = page_op::check_automatable_tab(url)
    {
        let _ = reply.send(IpcResponse::err(msg));
        return None;
    }
    if s.pages.recovery(id).is_some_and(|r| r.kind == crate::recovery::RecoveryKind::Crashed) {
        let _ = reply.send(IpcResponse::err(page_op::TAB_CRASHED));
        return None;
    }
    s.ensure_engine_tab(id);
    Some(id.0)
}

// ---- CDP commands and decoding page answers --------------------------------------------------

pub fn send_eval_cdp(engine: &mut dyn lointain_engine::Engine, tab: u64, expression: &str) -> u64 {
    let (id, eff) = page_op::eval_cdp(tab, expression, &mut next_cdp_id);
    if let OpEffect::SendCdp { id, tab, method, params } = eff {
        engine.send(Command::Cdp { id, tab: TabId(tab).into(), method, params });
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;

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
