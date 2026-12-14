//! Chromium for Lointain. CEF in Chrome style (real extensions), one frameless CEF window per
//! tab, attached as a child of the Rune window and kept over the page slot.
//!
//! Everything here runs on the main thread: CEF uses a single-threaded message loop pumped
//! through libdispatch, and Rune drives the same run loop. CEF callbacks push [`Event`]s into a
//! queue the app drains each frame.

#![allow(unsafe_code)]

#[cfg(target_os = "macos")]
pub mod mac;
pub mod pointer;
pub mod pump;
pub mod seam;

pub use pointer::PeekZone;
pub use seam::{Command, Engine};

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use cef::*;

/// A tab, as the app names it. The engine never invents these.
pub type TabKey = u64;

/// The key of every popup window (sign-in, DevTools, extension windows): not a tab, so the app
/// ignores what it reports.
pub const POPUP: TabKey = u64::MAX;

/// The key of a browser Chromium made on its own (an extension's `chrome.tabs.create`, a
/// "new window" from the page menu): its page becomes a Lointain tab and its stock window closes.
pub const STRAY: TabKey = u64::MAX - 1;

/// The key of the extension popup panel (see [`open_popover`]).
pub const POPOVER: TabKey = u64::MAX - 2;

/// Hidden `Browser::TYPE_NORMAL` Chrome window created lazily when an extension popover opens so
/// extensions checking `chrome.windows.getAll({ windowTypes: ["normal"] })` (e.g. NordVPN login)
/// see a normal window. Stays invisible (`orderOut` + `alpha 0`) until an extension opens a tab
/// inside it via `chrome.tabs.create`, then reveals centered and hides again when closed.
pub const ANCHOR: TabKey = u64::MAX - 3;

/// Base key for ephemeral Link Preview and external lightweight browser windows. Keys in
/// `[LINK_PREVIEW_BASE, POPOVER)` never collide with real `TabId`s and never appear in the
/// sidebar, session, or recents until promoted via [`seam::Command::PromoteTab`].
pub const LINK_PREVIEW_BASE: TabKey = 1 << 61;

/// True when `key` belongs to an ephemeral Link Preview or external lightweight window.
pub fn is_preview_key(key: TabKey) -> bool {
    (LINK_PREVIEW_BASE..POPOVER).contains(&key) && key != ANCHOR
}

type SharedKey = Arc<AtomicU64>;

fn shared_key(key: TabKey) -> SharedKey {
    Arc::new(AtomicU64::new(key))
}

fn key_of(key: &SharedKey) -> TabKey {
    key.load(Ordering::Relaxed)
}

thread_local! {
    /// Stray browsers already handed over, by Chromium's browser id.
    static ADOPTED: RefCell<std::collections::HashSet<i32>> = RefCell::new(std::collections::HashSet::new());
}

/// True when `url` is a blank or SPA loading-spinner placeholder (`about:blank`, `loading.html`,
/// etc.) that a site opens synchronously via `window.open(...)` while fetching a PDF or blob URL
/// to navigate the new window to once the fetch finishes.
fn is_spa_placeholder_url(url: &str) -> bool {
    let t = url.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("about:blank") {
        return true;
    }
    let path = t.split(['?', '#']).next().unwrap_or(t);
    let last = path.rsplit('/').next().unwrap_or("");
    matches!(
        last.to_ascii_lowercase().as_str(),
        "loading.html" | "loading.htm" | "loading" | "spinner.html" | "wait.html" | "blank.html"
    )
}

/// Hands a stray browser's page to the app as a tab, once, and closes the stock window.
fn adopt_stray(browser: &mut Browser, url: &str) {
    if is_spa_placeholder_url(url) || url.starts_with("chrome-error:") {
        return;
    }
    let id = browser.identifier();
    if !ADOPTED.with(|a| a.borrow_mut().insert(id)) {
        return;
    }
    let private = in_private(browser);
    if debug() {
        eprintln!("[stray] adopt id={id} private={private} url={url}");
    }
    emit(Event::OpenTab { from: STRAY, url: url.to_string(), foreground: true, private });
    if let Some(h) = browser.host() {
        h.close_browser(1);
    }
}

thread_local! {
    /// The size a page asked for in `window.open`, from `on_before_popup` to the popup window's
    /// first bounds (both run on Chromium's UI thread, one right after the other).
    static NEXT_POPUP_SIZE: std::cell::Cell<(i32, i32)> = const { std::cell::Cell::new((0, 0)) };
    /// True when the next popup created by `on_popup_browser_view_created` is a hidden `STRAY`
    /// placeholder (`about:blank`, `loading.html`) waiting to be adopted into a tab.
    static NEXT_POPUP_STRAY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Event {
    Url(TabKey, String),
    Title(TabKey, String),
    /// `secure`: the page came over a valid https connection (the lock), as the load stands
    /// now. Older traces have no `secure`, read as false.
    Loading {
        tab: TabKey,
        loading: bool,
        back: bool,
        forward: bool,
        #[serde(default)]
        secure: bool,
    },
    Favicon(TabKey, String),
    /// A page's favicon as straight RGBA pixels: width, height, bytes.
    FaviconRgba(TabKey, u32, u32, Vec<u8>),
    /// The page asked for a new tab or window (target=_blank, window.open, middle click).
    /// `private`: the page asking is in the private session's profile (older traces: false).
    OpenTab {
        from: TabKey,
        url: String,
        foreground: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        private: bool,
    },
    /// A browser shortcut pressed while the page had focus: its keys.toml id (`tab.close`).
    Shortcut(String),
    /// Find-in-page progress: `active` of `count` matches; `last` when the count is final.
    Found { tab: TabKey, count: u32, active: u32, last: bool },
    /// The page window was clicked and took focus.
    PageFocused(TabKey),
    /// The page's main frame failed to load (no such host, offline, refused).
    LoadFailed(TabKey, String),
    /// Truthful CEF error metadata accompanying [`Event::LoadFailed`].
    LoadFailedDetail { tab: TabKey, url: String, code: i32, error: String },
    /// The page's renderer stopped (crashed, killed, out of memory).
    Crashed(TabKey),
    /// Truthful CEF termination metadata accompanying [`Event::Crashed`].
    CrashedDetail { tab: TabKey, status: String, code: i32, error: String },
    /// The page's main frame finished loading from the network (an HTTP status came back).
    Loaded(TabKey),
    /// Another app asked to open this address (a clicked link, `open https://…`).
    OpenUrl(String),
    Closed(TabKey),
    /// The extension popup panel closed (clicked away, Escape, or the popup closed itself).
    PopoverClosed,
    /// A download started or moved on.
    Download(Download),
    /// The JSON response to a [`Command::Cdp`] call.
    CdpResult { id: u64, tab: TabKey, ok: bool, result: String },
    /// Real origin-bound permission state read from `tab`'s CEF RequestContext.
    SitePermissions {
        tab: TabKey,
        origin: String,
        req: u64,
        permissions: Option<SitePermissions>,
        error: Option<String>,
    },
    /// Real cookie count for `origin`/`url` inside `tab`'s RequestContext (`None` if unavailable).
    SiteCookies {
        tab: TabKey,
        origin: String,
        req: u64,
        count: Option<u32>,
    },
    /// Real origin storage usage in bytes from CDP `Storage.getUsageAndQuota` (`None` if unavailable).
    SiteStorage {
        tab: TabKey,
        origin: String,
        req: u64,
        bytes: Option<u64>,
    },
    /// Real completion result of clearing cookies and origin-bound site storage.
    SiteDataCleared {
        tab: TabKey,
        origin: String,
        req: u64,
        ok: bool,
        cookies_deleted: Option<u32>,
        storage_cleared: bool,
        error: Option<String>,
    },
    /// Native AppKit / CEF signal for hidden-sidebar auto-reveal (edge trigger, card enter/leave,
    /// outside click dismissal, Escape while a CEF page holds focus, or drag/blur cancel).
    Peek(PeekSignal),
    /// The answer to [`seam::Command::AskBusy`]: `busy` when the page is playing sound or video,
    /// uses the camera or the microphone, or is the source of a running download (see
    /// [`ask_busy`] for what it cannot see).
    Busy { tab: TabKey, req: u64, busy: bool },
    /// Chromium reports that `tab` started (`playing: true`) or stopped (`playing: false`)
    /// producing audio. Emitted only on state transitions.
    Audio { tab: TabKey, playing: bool },
    /// Actual page zoom level read back from Chromium (`CefBrowserHost::zoom_level`), emitted
    /// only when a tab's zoom percentage or zoom bounds change.
    Zoom {
        tab: TabKey,
        percent: u32,
        #[serde(default = "default_true")]
        can_in: bool,
        #[serde(default = "default_true")]
        can_out: bool,
    },
    /// User chose a Zoom item from `tab`'s native CEF right-click context menu.
    ZoomMenu { tab: TabKey },
    /// Plain Escape or a click on a CEF page while the zoom popover is open.
    ZoomDismiss,
    /// A web link requested Link Preview (outbound click from a pinned tab, Shift+click in any
    /// tab, or native link context menu "Preview link").
    LinkPreview {
        from: TabKey,
        url: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        private: bool,
    },
    /// Plain Escape pressed while a live Link Preview or lightweight external window had focus.
    LinkPreviewEscape { key: TabKey },
    /// Chromium reported a hovered link destination (`url` empty when leaving a link or page).
    /// `pointer` is the optional pointer position in browser-window top-left content points.
    LinkStatus {
        tab: TabKey,
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pointer: Option<[f32; 2]>,
    },
    /// Pointer crossed into (`dodge: true`) or out of (`dodge: false`) the bottom-left
    /// link-status overlap zone while a status pill is visible for `tab`.
    LinkStatusDodge { tab: TabKey, dodge: bool },
    /// True per-tab Chromium navigation history stack returned for [`seam::Command::NavHistory`].
    NavHistory { tab: TabKey, req: u64, current_index: usize, entries: Vec<NavHistoryEntry> },
    /// Plain Escape or a click on a CEF page while the Back/Forward history popover is open.
    NavHistoryDismiss,
    /// Lightweight Ctrl+Tab switcher stepped forward or backward while a CEF page had focus.
    SwitcherStep { reverse: bool },
    /// Control key released (or Enter pressed) while the Ctrl+Tab switcher is active.
    SwitcherCommit,
    /// Escape pressed while the Ctrl+Tab switcher is active and a CEF page had focus.
    SwitcherCancel,
    /// Native Lointain page/link context menu triggered by right-clicking a CEF web page.
    PageContextMenu(PageContextMenu),
    /// Chromium dismissed the active page context menu on its own (e.g. page navigated or closed).
    PageContextMenuDismiss { req: u64 },
    Ready,
}

/// One native Chromium context-menu item captured from CEF's `MenuModel`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ContextMenuItem {
    pub command_id: i32,
    pub label: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub checked: bool,
    #[serde(default)]
    pub separator: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub submenu: Vec<ContextMenuItem>,
}

/// Context captured from CEF when right-clicking a web page, link, selection, editable field, or
/// media element.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PageContextMenu {
    pub req: u64,
    pub tab: TabKey,
    /// Click position in browser-window top-left points.
    pub pos: [f32; 2],
    /// Click position in page-view DIPs (for `InspectElement`).
    pub page_x: i32,
    pub page_y: i32,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub can_back: bool,
    #[serde(default)]
    pub can_forward: bool,
    #[serde(default)]
    pub is_loading: bool,
    #[serde(default = "default_zoom_percent")]
    pub zoom_percent: u32,
    #[serde(default = "default_true")]
    pub zoom_can_in: bool,
    #[serde(default = "default_true")]
    pub zoom_can_out: bool,
    #[serde(default)]
    pub page_url: String,
    #[serde(default)]
    pub link_url: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub selection_text: String,
    #[serde(default)]
    pub is_editable: bool,
    #[serde(default)]
    pub has_image: bool,
    /// CEF media type (`0`=none, `1`=image, `2`=video, `3`=audio, `4`=canvas, `5`=file, `6`=plugin).
    #[serde(default)]
    pub media_type: u8,
    /// Native Chromium menu items preserved from CEF's `MenuModel` with their exact `command_id`s.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub native_items: Vec<ContextMenuItem>,
}

fn default_zoom_percent() -> u32 {
    100
}

/// One entry in a tab's real Chromium navigation history stack (`Page.getNavigationHistory`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NavHistoryEntry {
    pub id: i32,
    pub url: String,
    pub title: String,
}

fn default_true() -> bool {
    true
}

/// Native auto-reveal transitions emitted by AppKit / CEF only on real region/input changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PeekSignal {
    EdgeEnter,
    EdgeLeave,
    CardEnter,
    CardLeave,
    ToggleEnter,
    ToggleLeave,
    OutsidePress,
    Escape,
    Cancel,
}

/// Origin-bound site permission kinds exposed in Site Information.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum SitePermission {
    Camera,
    Microphone,
    Location,
    Notifications,
}

impl SitePermission {
    pub const ALL: [SitePermission; 4] = [
        SitePermission::Camera,
        SitePermission::Microphone,
        SitePermission::Location,
        SitePermission::Notifications,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SitePermission::Camera => "Camera",
            SitePermission::Microphone => "Microphone",
            SitePermission::Location => "Location",
            SitePermission::Notifications => "Notifications",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            SitePermission::Camera => "camera",
            SitePermission::Microphone => "microphone",
            SitePermission::Location => "location",
            SitePermission::Notifications => "notifications",
        }
    }
}

/// Per-origin setting for a [`SitePermission`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum PermissionSetting {
    #[default]
    Ask,
    Allow,
    Block,
}

impl PermissionSetting {
    pub const ALL: [PermissionSetting; 3] = [
        PermissionSetting::Ask,
        PermissionSetting::Allow,
        PermissionSetting::Block,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PermissionSetting::Ask => "Ask",
            PermissionSetting::Allow => "Allow",
            PermissionSetting::Block => "Block",
        }
    }
}

/// Snapshot of the four origin-bound permissions read from CEF's RequestContext.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SitePermissions {
    pub camera: PermissionSetting,
    pub microphone: PermissionSetting,
    pub location: PermissionSetting,
    pub notifications: PermissionSetting,
}

impl SitePermissions {
    pub fn get(self, p: SitePermission) -> PermissionSetting {
        match p {
            SitePermission::Camera => self.camera,
            SitePermission::Microphone => self.microphone,
            SitePermission::Location => self.location,
            SitePermission::Notifications => self.notifications,
        }
    }

    pub fn set(&mut self, p: SitePermission, v: PermissionSetting) {
        match p {
            SitePermission::Camera => self.camera = v,
            SitePermission::Microphone => self.microphone = v,
            SitePermission::Location => self.location = v,
            SitePermission::Notifications => self.notifications = v,
        }
    }

    pub fn all_ask(self) -> bool {
        self.camera == PermissionSetting::Ask
            && self.microphone == PermissionSetting::Ask
            && self.location == PermissionSetting::Ask
            && self.notifications == PermissionSetting::Ask
    }
}

/// A download, as the sidebar shows it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Download {
    pub id: u32,
    /// The file's name (the path's last part once Chromium picked it).
    pub name: String,
    pub path: String,
    pub received: i64,
    /// 0 when the server did not say.
    pub total: i64,
    /// Bytes per second.
    pub speed: i64,
    pub state: DownloadState,
    /// The address it came from.
    pub url: String,
    /// True when the download started from a private browsing tab (older traces: false).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DownloadState {
    Going,
    Paused,
    Done,
    Canceled,
    Failed,
}

static PAGE_KEYS: Mutex<Vec<(i32, u32, String)>> = Mutex::new(Vec::new());

/// The page side of keys.toml: (Windows key code, modifier bits, id). A page key event whose
/// code and modifiers match exactly is the browser's; every other key goes to the page.
pub fn set_page_keys(table: Vec<(i32, u32, String)>) {
    *PAGE_KEYS.lock().unwrap() = table;
}

static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());
static WAKER: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);

fn emit(e: Event) {
    EVENTS.lock().unwrap().push(e);
    if let Some(w) = WAKER.lock().unwrap().as_ref() {
        w();
    }
}

/// ⌘Q, wherever the keys are: Lointain's Quit (the same as the bar's), unless keys.toml gives ⌘Q
/// another job. Chromium must never get it: in a page it runs Chrome's own Quit, which makes
/// Chrome's `AppController` the app's delegate and starts Chrome's shutdown under Rune, and winit
/// aborts the app ("tried to get a delegate that was not the one Winit has registered").
/// `code` is the key's Windows code, `mods` Lointain's modifier bits. True when it quits.
pub(crate) fn quit_key(code: i32, mods: u32) -> bool {
    let quits = code == 'Q' as i32 && mods & (CMD | SHIFT | CTRL | ALT) == CMD && shortcut_for(code, mods).is_none_or(|id| id == QUIT);
    if quits {
        if debug() {
            eprintln!("[key] ⌘Q: Lointain quits");
        }
        emit(Event::Shortcut(QUIT.into()));
    }
    quits
}

/// The app's Quit command, as keys.toml names it.
const QUIT: &str = "app.quit";

/// A link from another app, from the "open URL" Apple event.
pub(crate) fn opened_url(url: String) {
    emit(Event::OpenUrl(url));
}

/// Makes Lointain receive links other apps open (macOS "open URL" events) as [`Event::OpenUrl`].
pub fn listen_for_urls() {
    #[cfg(target_os = "macos")]
    mac::listen_for_urls();
}

/// Drains what CEF reported since the last call.
pub fn take_events() -> Vec<Event> {
    std::mem::take(&mut *EVENTS.lock().unwrap())
}

/// Called (from any thread) when events arrive, so the UI can wake and drain them.
pub fn set_waker(f: impl Fn() + Send + 'static) {
    *WAKER.lock().unwrap() = Some(Box::new(f));
}

// ---------------------------------------------------------------------------------------------
// Process start

/// Startup choices that reach Chromium's command line.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Unpacked extension folders to load at startup.
    pub extensions: Vec<PathBuf>,
    /// Where profiles, cookies and caches live.
    pub data_dir: PathBuf,
    pub mute_audio: bool,
    /// Keeps cookie encryption keys out of the macOS keychain. Dev and test runs only: an
    /// ad-hoc signed build changes signature on every rebuild, and the keychain then asks
    /// for the login password, blocking Chromium's start-up until someone answers.
    pub mock_keychain: bool,
    /// Never shows a tab window (the trace check: Chromium with no UI, beside people working).
    pub hidden: bool,
    /// The perf bench: pages keep drawing while their window sits behind every other window.
    pub bench: bool,
    /// The live checks (`LOINTAIN_BACKGROUND=1`, scripts/check-live.sh): the whole app runs, but
    /// its window stays behind every other window, ignores the mouse, and never activates, so
    /// it takes no focus from the people and agents using the Mac. Pages keep drawing.
    pub background: bool,
}

static OPTIONS: Mutex<Option<Options>> = Mutex::new(None);
static HIDDEN: AtomicBool = AtomicBool::new(false);
static BACKGROUND: AtomicBool = AtomicBool::new(false);
/// A background run became the active app (it must not: see [`Options::background`]).
static INTRUDED: AtomicBool = AtomicBool::new(false);

/// The first thing `main` calls. Loads the CEF framework, and when this process is one of
/// Chromium's helpers (renderer, GPU, …) runs it and exits. Returns in the browser process.
#[cfg(target_os = "macos")]
pub fn boot() -> library_loader::LibraryLoader {
    let loader = library_loader::LibraryLoader::new(&std::env::current_exe().expect("exe"), false);
    assert!(loader.load(), "could not load the Chromium Embedded Framework; run the bundled app (scripts/run.sh)");
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    mac::install_application();
    mac::cursor_trace::install();
    loader
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Starts Chromium. Call once, on the main thread, after [`boot`] and before the UI loop runs.
pub fn start(options: Options) -> Result<(), String> {
    *OPTIONS.lock().unwrap() = Some(options.clone());
    HIDDEN.store(options.hidden, Ordering::SeqCst);
    BACKGROUND.store(options.background, Ordering::SeqCst);
    #[cfg(target_os = "macos")]
    if options.background {
        // Before the UI opens its window: macOS may hand a freshly launched app the focus.
        mac::stay_in_background();
        mac::no_app_nap();
    }
    LEGACY.store(std::env::var("LOINTAIN_PUMP").is_ok_and(|v| v == "legacy"), Ordering::SeqCst);
    #[cfg(target_os = "macos")]
    if std::env::var_os("LOINTAIN_PERF").is_some() {
        mac::stalls::start();
    }
    let args = args::Args::new();
    let mut app = LointainApp::new();
    let ret = execute_process(Some(args.as_main_args()), Some(&mut app), std::ptr::null_mut());
    if ret >= 0 {
        std::process::exit(ret);
    }
    let _ = std::fs::create_dir_all(&options.data_dir);
    // Chrome restores its own windows after an unclean exit; Lointain restores tabs itself.
    let _ = std::fs::remove_dir_all(options.data_dir.join("Default").join("Sessions"));
    let settings = Settings {
        no_sandbox: 0,
        external_message_pump: 1,
        root_cache_path: CefString::from(options.data_dir.to_string_lossy().as_ref()),
        cache_path: CefString::from(options.data_dir.join("Default").to_string_lossy().as_ref()),
        persist_session_cookies: 1,
        log_severity: LogSeverity::WARNING,
        // White, as the web expects: a page that sets no background of its own (plain HTML,
        // folder listings, old docs) is black text on this colour.
        background_color: 0xFF_FF_FF_FF,
        ..Default::default()
    };
    if initialize(Some(args.as_main_args()), Some(&settings), Some(&mut app), std::ptr::null_mut()) != 1 {
        return Err("Chromium failed to initialize".into());
    }
    APP.with(|a| *a.borrow_mut() = Some(app));
    schedule_pump(0);
    Ok(())
}

static PUMPING: AtomicBool = AtomicBool::new(false);
/// A pump was asked for while one was running (a nested run loop inside Chromium's work): run
/// one more as soon as it returns, instead of waiting for the next ask.
static MISSED: AtomicBool = AtomicBool::new(false);
static SCHEDULER: Mutex<pump::Scheduler> = Mutex::new(pump::Scheduler::new());
/// How late pumps ran against Chromium's deadlines (`LOINTAIN_PERF=1` logs it at quit).
static LATENESS: Mutex<pump::Lateness> = Mutex::new(pump::Lateness::new());
/// The deadline of the earliest unserved ask, for the lateness measure (ns on [`now_ns`]).
static DUE: Mutex<Option<u64>> = Mutex::new(None);
/// `LOINTAIN_PUMP=legacy`: the old scheduling (drops a sooner ask behind a pending timer, one
/// dispatch per "now" ask), kept for the perf audit's before/after.
static LEGACY: AtomicBool = AtomicBool::new(false);
static LEGACY_SCHEDULED: AtomicBool = AtomicBool::new(false);

fn now_ns() -> u64 {
    use std::sync::OnceLock;
    static T0: OnceLock<std::time::Instant> = OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_nanos() as u64
}

extern "C" fn pump_now(_: *mut c_void) {
    if LEGACY.load(Ordering::Relaxed) {
        LEGACY_SCHEDULED.store(false, Ordering::SeqCst);
        pump();
        return;
    }
    if SCHEDULER.lock().unwrap().on_now() {
        pump();
    }
}

extern "C" fn pump_timer(_: *mut c_void) {
    if SCHEDULER.lock().unwrap().on_timer(now_ns()) {
        pump();
    }
}

/// Lets Chromium do its pending work. Safe to call often; a re-entrant call runs once the
/// outer one returns.
pub fn pump() {
    if PUMPING.swap(true, Ordering::SeqCst) {
        MISSED.store(true, Ordering::SeqCst);
        return;
    }
    let start = now_ns();
    if let Some(due) = DUE.lock().unwrap().take() {
        let mut l = LATENESS.lock().unwrap();
        l.pumps += 1;
        l.record(start.saturating_sub(due) / 1000);
    }
    do_message_loop_work();
    LATENESS.lock().unwrap().took((now_ns() - start) / 1000);
    SCHEDULER.lock().unwrap().on_pumped(start);
    PUMPING.store(false, Ordering::SeqCst);
    if MISSED.swap(false, Ordering::SeqCst) {
        schedule_pump(0);
    }
}

fn schedule_pump(delay_ms: i64) {
    // Chromium asks for work from any thread; it always runs on the main queue.
    let now = now_ns();
    {
        let due = now + delay_ms.clamp(0, pump::MAX_DELAY_MS) as u64 * 1_000_000;
        let mut d = DUE.lock().unwrap();
        if d.is_none_or(|t| due < t) {
            *d = Some(due);
        }
        LATENESS.lock().unwrap().requests += 1;
    }
    if LEGACY.load(Ordering::Relaxed) {
        let delay = delay_ms.clamp(0, pump::MAX_DELAY_MS);
        if delay == 0 || !LEGACY_SCHEDULED.swap(true, Ordering::SeqCst) {
            #[cfg(target_os = "macos")]
            mac::on_main_after(delay, pump_now);
        }
        return;
    }
    let dispatch = SCHEDULER.lock().unwrap().request(now, delay_ms);
    #[cfg(target_os = "macos")]
    match dispatch {
        pump::Dispatch::Now => mac::on_main_after(0, pump_now),
        pump::Dispatch::After(ms) => mac::on_main_after(ms, pump_timer),
        pump::Dispatch::None => {}
    }
}

/// (pumps, asks, p50, p99, max lateness in µs) since start: how late Chromium's work ran.
pub fn pump_lateness() -> Option<(u64, u64, u32, u32, u32)> {
    let l = LATENESS.lock().unwrap();
    l.summary().map(|(a, b, c)| (l.pumps, l.requests, a, b, c))
}

/// Keeps the pump turning even when Chromium forgets to ask (it sometimes relies on a timer).
pub fn heartbeat() {
    extern "C" fn beat(_: *mut c_void) {
        pump();
        #[cfg(target_os = "macos")]
        if BACKGROUND.load(Ordering::Relaxed) {
            background_tick();
        }
        #[cfg(target_os = "macos")]
        mac::on_main_after(pump::MAX_DELAY_MS, beat);
    }
    #[cfg(target_os = "macos")]
    mac::on_main_after(pump::MAX_DELAY_MS, beat);
}

/// A background run, every heartbeat: keeps the process unable to become the active app, notes
/// whether it became active anyway, wakes the UI, and about every second puts the browser window (its page and bar windows go with it) back behind every other
/// window, where Rune's first open and any later `makeKeyAndOrderFront` may have lifted it.
#[cfg(target_os = "macos")]
fn background_tick() {
    use std::sync::atomic::AtomicU32;
    static BEATS: AtomicU32 = AtomicU32::new(0);
    // Nothing should change the policy `start` set, but if anything does, put it back.
    mac::stay_in_background();
    if mac::app_active() && !INTRUDED.swap(true, Ordering::SeqCst) {
        eprintln!("background: Lointain became the active app");
    }
    let beat = BEATS.fetch_add(1, Ordering::Relaxed);
    if beat.is_multiple_of(30)
        && let Some(p) = parent()
        && p.isVisible()
    {
        mac::order_back(&p);
    }
    // A window behind every other gets no frame callbacks, so the UI's timers (the poke steps)
    // would wait: wake it about ten times a second.
    if beat.is_multiple_of(3)
        && let Some(w) = WAKER.lock().unwrap().as_ref()
    {
        w();
    }
}

/// For a background run (`Options::background`), the line its check reads at quit: whether the
/// app ever became the active app. `None` otherwise.
pub fn background_line() -> Option<String> {
    BACKGROUND.load(Ordering::SeqCst).then(|| format!("background: took_focus={}", INTRUDED.load(Ordering::SeqCst)))
}

/// One line on how smoothly Chromium's work ran this session (`LOINTAIN_PERF=1` prints it at
/// quit; the perf audit reads it).
pub fn perf_line() -> String {
    #[cfg(target_os = "macos")]
    let (moves, stalls) = (mac::MOVES_DROPPED.load(Ordering::Relaxed), mac::stalls::line());
    #[cfg(not(target_os = "macos"))]
    let (moves, stalls) = (0, String::new());
    match pump_lateness() {
        Some((pumps, asks, p50, p99, max)) => format!(
            "perf: pump={} pumps={pumps} asks={asks} late_us_p50={p50} late_us_p99={p99} late_us_max={max} {} moves_dropped={moves} {stalls}",
            if LEGACY.load(Ordering::Relaxed) { "legacy" } else { "new" },
            LATENESS.lock().unwrap().work_line()
        ),
        None => format!("perf: no pumps moves_dropped={moves} {stalls}"),
    }
}

pub fn shutdown() {
    ANCHOR_WIN.with(|a| {
        if let Some(a) = a.borrow_mut().take()
            && let Some(h) = a.browser.host()
        {
            h.close_browser(1);
        }
    });
    TABS.with(|t| {
        for (_, tab) in t.borrow_mut().drain() {
            if let Some(b) = tab.view.browser()
                && let Some(h) = b.host()
            {
                h.close_browser(1);
            }
        }
    });
    for _ in 0..30 {
        do_message_loop_work();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    cef::shutdown();
}

wrap_app! {
    struct LointainApp;

    impl App {
        fn on_before_command_line_processing(&self, process_type: Option<&CefString>, command_line: Option<&mut CommandLine>) {
            let is_browser = process_type.map(|p| p.to_string().is_empty()).unwrap_or(true);
            let Some(cl) = command_line else { return };
            if !is_browser {
                return;
            }
            let opts = OPTIONS.lock().unwrap().clone().unwrap_or_default();
            if opts.mute_audio {
                cl.append_switch(Some(&CefString::from("mute-audio")));
            }
            if opts.mock_keychain {
                cl.append_switch(Some(&CefString::from("use-mock-keychain")));
            }
            cl.append_switch(Some(&CefString::from("disable-session-crashed-bubble")));
            cl.append_switch(Some(&CefString::from("no-default-browser-check")));
            cl.append_switch(Some(&CefString::from("no-first-run")));
            if opts.bench || opts.background {
                // The window sits behind the person's windows: keep it drawing at full rate.
                cl.append_switch(Some(&CefString::from("disable-backgrounding-occluded-windows")));
                cl.append_switch(Some(&CefString::from("disable-renderer-backgrounding")));
                cl.append_switch(Some(&CefString::from("disable-background-timer-throttling")));
            }
            // Live checks only: scripts can't click, and Chromium blocks a popup without a click.
            if std::env::var("LOINTAIN_TEST_POPUPS").is_ok_and(|v| v == "1") {
                cl.append_switch(Some(&CefString::from("disable-popup-blocking")));
            }
            if !opts.extensions.is_empty() {
                let list = opts.extensions.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join(",");
                cl.append_switch_with_value(Some(&CefString::from("load-extension")), Some(&CefString::from(list.as_str())));
                // Never set --disable-features here: it replaces CEF's own list and crashes
                // Chromium at startup (seen in the core spike). --load-extension works as is.
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(LointainBrowserProcess::new())
        }
    }
}

wrap_browser_process_handler! {
    struct LointainBrowserProcess;

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            READY.store(true, Ordering::SeqCst);
            emit(Event::Ready);
        }

        fn on_schedule_message_pump_work(&self, delay_ms: i64) {
            schedule_pump(delay_ms);
        }

        fn default_client(&self) -> Option<Client> {
            // Browsers Chromium creates on its own (such as an extension's `chrome.tabs.create`
            // for OAuth sign-in like NordVPN) must keep their Chromium tab id alive so
            // `chrome.tabs.onUpdated` and `chrome.tabs.onRemoved` work; keep them as framed popup
            // windows instead of destroying and recreating them via `STRAY`.
            Some(LointainClient::new(shared_key(POPUP)))
        }
    }
}

static READY: AtomicBool = AtomicBool::new(false);

/// Chromium's light or dark mode for every page and popup (`None` follows the Mac).
pub fn set_color_scheme(dark: Option<bool>) {
    let Some(ctx) = request_context_get_global_context() else { return };
    let v = match dark {
        Some(true) => ColorVariant::DARK,
        Some(false) => ColorVariant::LIGHT,
        None => ColorVariant::SYSTEM,
    };
    ctx.set_chrome_color_scheme(v, 0);
}


pub fn ready() -> bool {
    READY.load(Ordering::SeqCst)
}

// ---------------------------------------------------------------------------------------------
// Tabs

struct TabWin {
    view: BrowserView,
    #[allow(dead_code)]
    window: Window,
    #[cfg(target_os = "macos")]
    ns: Option<objc2::rc::Retained<objc2_app_kit::NSWindow>>,
    visible: bool,
    #[allow(dead_code)]
    cdp_reg: Option<Registration>,
    shared_key: SharedKey,
}

thread_local! {
    static TABS: RefCell<HashMap<TabKey, TabWin>> = RefCell::new(HashMap::new());
    static PENDING: RefCell<Vec<(TabKey, String, bool)>> = const { RefCell::new(Vec::new()) };
    /// Currently pinned tab keys (`Placement::Pinned`) reported by the app via `Host::PinnedTabs`.
    static PINNED_TABS: RefCell<std::collections::HashSet<TabKey>> = RefCell::new(std::collections::HashSet::new());
    /// Active preview tab key attached per host Rune window number (for cleanup/hiding).
    static PREVIEW_HOST_TAB: RefCell<HashMap<u32, TabKey>> = RefCell::new(HashMap::new());
    /// The private session's request context: an in-memory profile (no cache path), made with
    /// the first private tab and let go by [`end_private`].
    static PRIVATE: RefCell<Option<RequestContext>> = const { RefCell::new(None) };
    static PARENT: RefCell<Option<objc2::rc::Retained<objc2_app_kit::NSWindow>>> = const { RefCell::new(None) };
    static CREATED: RefCell<Option<(TabKey, Window)>> = const { RefCell::new(None) };
}

/// Corner radius applied to page windows.
static RADIUS: Mutex<f64> = Mutex::new(10.0);

pub fn set_corner_radius(r: f64) {
    *RADIUS.lock().unwrap() = r;
    #[cfg(target_os = "macos")]
    ANCHOR_WIN.with(|a| {
        if let Some(a) = a.borrow_mut().take()
            && let Some(h) = a.browser.host()
        {
            h.close_browser(1);
        }
    });
    TABS.with(|t| {
        for tab in t.borrow().values() {
            if let Some(ns) = &tab.ns {
                mac::set_radius(ns, r);
            }
        }
    });
}

fn parent() -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    PARENT.with(|p| {
        let mut p = p.borrow_mut();
        if p.is_none() {
            let mut ours: Vec<_> = TABS.with(|t| t.borrow().values().filter_map(|w| w.ns.as_ref().map(|n| mac::ptr(n))).collect());
            for n in NOT_PARENT.lock().unwrap().iter() {
                if let Some(w) = mac::window_numbered(*n) {
                    ours.push(mac::ptr(&w));
                }
            }
            *p = mac::main_window(&ours);
        }
        p.clone()
    })
}

/// Uses `window` (the Rune window) as the parent of every tab window.
pub fn set_parent_from_key_window() {
    PARENT.with(|p| *p.borrow_mut() = None);
    let _ = parent();
}

/// Finds the parent window the first time only.
pub fn set_parent_from_key_window_once() {
    let _ = parent();
}

/// Window numbers that must never be taken for the browser window (the command bar's).
static NOT_PARENT: Mutex<Vec<isize>> = Mutex::new(Vec::new());

pub fn exclude_from_parent(window_number: u32) {
    let n = window_number as isize;
    let mut list = NOT_PARENT.lock().unwrap();
    if !list.contains(&n) {
        list.push(n);
    }
}

pub(crate) fn is_excluded_window(window_number: isize) -> bool {
    NOT_PARENT.lock().unwrap().contains(&window_number)
}

thread_local! {
    static PEEK_ZONE: std::cell::Cell<Option<PeekZone>> = const { std::cell::Cell::new(None) };
    static PEEK_WINDOW: std::cell::Cell<Option<isize>> = const { std::cell::Cell::new(None) };
    static NAV_HISTORY_WINDOW: std::cell::Cell<Option<isize>> = const { std::cell::Cell::new(None) };
    static PEEK_REGION: std::cell::Cell<pointer::PeekRegion> = const { std::cell::Cell::new(pointer::PeekRegion::Outside) };
    static LAST_LINK_STATUS: RefCell<HashMap<TabKey, String>> = RefCell::new(HashMap::new());
    static STATUS_DODGE_ZONE: std::cell::Cell<Option<(TabKey, [f64; 4])>> = const { std::cell::Cell::new(None) };
    static STATUS_DODGING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn status_dodge_zone() -> Option<(TabKey, [f64; 4])> {
    STATUS_DODGE_ZONE.with(|z| z.get())
}

pub(crate) fn update_status_dodge(local: (f64, f64)) {
    let Some((tab, rect)) = STATUS_DODGE_ZONE.with(|z| z.get()) else { return };
    let inside = pointer::inside(local, rect);
    let prev = STATUS_DODGING.with(|d| d.replace(inside));
    if prev != inside {
        emit(Event::LinkStatusDodge { tab, dodge: inside });
    }
}

pub(crate) fn peek_zone() -> Option<PeekZone> {
    PEEK_ZONE.with(|z| z.get())
}

pub(crate) fn peek_window_number() -> Option<isize> {
    PEEK_WINDOW.with(|w| w.get())
}

pub(crate) fn nav_history_window_number() -> Option<isize> {
    NAV_HISTORY_WINDOW.with(|w| w.get())
}

pub(crate) fn peek_card_visible() -> bool {
    PEEK_ZONE.with(|z| z.get().is_some_and(|zone| zone.card.is_some()))
}

pub(crate) fn peek_region() -> pointer::PeekRegion {
    PEEK_REGION.with(|r| r.get())
}

pub(crate) fn set_peek_region(next: pointer::PeekRegion) -> pointer::PeekRegion {
    PEEK_REGION.with(|r| r.replace(next))
}

pub(crate) fn emit_peek(sig: PeekSignal) {
    emit(Event::Peek(sig));
}

pub(crate) fn parent_window() -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    #[cfg(target_os = "macos")]
    return parent();
    #[cfg(not(target_os = "macos"))]
    None
}

/// Opens a tab window for `key`, hidden until [`show`]. Queued until Chromium is ready.
pub fn create_tab(key: TabKey, url: &str) {
    create_tab_in(key, url, false)
}

/// [`create_tab`] in the private session's own in-memory profile (made on first use).
pub fn create_private_tab(key: TabKey, url: &str) {
    create_tab_in(key, url, true)
}

/// The private session's request context, made on first use. An empty cache path asks CEF for
/// an in-memory profile: cookies, storage and cache live only as long as the context does.
fn private_context() -> Option<RequestContext> {
    PRIVATE.with(|p| {
        let mut p = p.borrow_mut();
        if p.is_none() {
            let settings = RequestContextSettings { cache_path: CefString::from(""), persist_session_cookies: 0, ..Default::default() };
            *p = request_context_create_context(Some(&settings), None);
            if debug() {
                eprintln!("[private] new context: {}", p.is_some());
            }
        }
        p.clone()
    })
}

/// Whether `browser` runs in the private session's profile (its context is the private one,
/// or shares its storage, as a popup's does).
fn in_private(browser: &mut Browser) -> bool {
    let Some(ctx) = browser.host().and_then(|h| h.request_context()) else { return false };
    PRIVATE.with(|p| {
        p.borrow_mut().as_mut().is_some_and(|private| ctx.is_same(Some(private)) != 0 || ctx.is_sharing_with(Some(private)) != 0)
    })
}

thread_local! {
    /// Downloads private pages started, by Chromium's id: their address never reaches the app.
    static PRIVATE_DOWNLOADS: RefCell<std::collections::HashSet<u32>> = RefCell::new(std::collections::HashSet::new());
    /// Popup windows (sign-ins) private pages opened, closed when private browsing ends.
    static PRIVATE_POPUPS: RefCell<Vec<Browser>> = const { RefCell::new(Vec::new()) };
}

/// Lets the private session's context go (its tabs are closed first), so the next private tab
/// gets a fresh, empty one. Its popup windows close too.
pub fn end_private() {
    for b in PRIVATE_POPUPS.with(|p| std::mem::take(&mut *p.borrow_mut())) {
        if let Some(h) = b.host() {
            h.close_browser(1);
        }
    }
    let had = PRIVATE.with(|p| p.borrow_mut().take()).is_some();
    PENDING.with(|p| p.borrow_mut().retain(|(_, _, private)| !private));
    if debug() {
        eprintln!("[private] ended (had a context: {had})");
    }
}

fn create_tab_in(key: TabKey, url: &str, private: bool) {
    if std::env::var_os("LOINTAIN_DEBUG").is_some() {
        eprintln!("[create_tab] key={key:?} ready={} private={private} url={url}", ready());
    }
    if !ready() {
        PENDING.with(|p| p.borrow_mut().push((key, url.into(), private)));
        return;
    }
    let sk = shared_key(key);
    let mut client = LointainClient::new(sk.clone());
    let mut delegate = LointainBrowserViewDelegate::new(key);
    let settings = BrowserSettings { background_color: 0xFF_FF_FF_FF, ..Default::default() };
    let mut ctx = if private {
        match private_context() {
            Some(c) => Some(c),
            // Never fall back to the normal profile: a private page there would keep its cookies.
            None => {
                eprintln!("lointain: could not make a private profile; the private tab was not opened");
                // The app marks the tab as not loaded and says so.
                emit(Event::LoadFailed(key, url.to_string()));
                return;
            }
        }
    } else {
        None
    };
    let Some(view) = browser_view_create(Some(&mut client), Some(&CefString::from(url)), Some(&settings), None, ctx.as_mut(), Some(&mut delegate)) else {
        return;
    };
    let mut wdel = LointainWindowDelegate::new(key, RefCell::new(Some(view.clone())));
    let Some(window) = window_create_top_level(Some(&mut wdel)) else { return };
    #[cfg(target_os = "macos")]
    let ns = {
        let ns = mac::window_of_view(window.window_handle() as *mut c_void);
        if HIDDEN.load(Ordering::SeqCst) {
            // Hidden (trace check / headless CLI): no parent window, never shown, but sized to a
            // real desktop viewport off-screen so layout, rects, and screenshots work properly.
            window.set_bounds(Some(&Rect { x: -30000, y: 0, width: 1280, height: 800 }));
            if let Some(n) = ns.as_ref() {
                mac::set_visible(n, false);
            }
        } else if !is_preview_key(key)
            && let (Some(p), Some(n)) = (parent(), ns.as_ref())
        {
            mac::adopt(&p, n, *RADIUS.lock().unwrap());
            mac::set_visible(n, false);
        } else if let Some(n) = ns.as_ref() {
            mac::set_visible(n, false);
        }
        ns
    };
    if !private
        && let Some((shadow, initial_url)) = take_pending_shadow(url)
    {
        let sid = shadow.identifier();
        SHADOW_BY_TAB.with(|m| m.borrow_mut().insert(key, (shadow, initial_url)));
        TAB_BY_SHADOW.with(|m| m.borrow_mut().insert(sid, key));
        if debug() {
            eprintln!("[shadow] bound Lointain tab {key} <-> shadow browser id={sid}");
        }
    }
    TABS.with(|t| t.borrow_mut().insert(key, TabWin { view, window, ns, visible: false, cdp_reg: None, shared_key: sk }));
}

/// Updates the set of pinned tab keys so CEF's synchronous navigation handlers know which tabs
/// auto-preview outbound cross-site link clicks.
pub fn set_pinned_tabs(tabs: Vec<TabKey>) {
    PINNED_TABS.with(|p| {
        let mut set = p.borrow_mut();
        set.clear();
        set.extend(tabs);
    });
}

fn is_pinned_tab(key: TabKey) -> bool {
    PINNED_TABS.with(|p| p.borrow().contains(&key))
}

/// Promotes a live ephemeral preview browser (`from`) into a real browser tab (`to`) without
/// reloading, keeping its WebContents, scroll position, DOM state, and navigation history intact.
pub fn promote_tab(from: TabKey, to: TabKey) {
    // If the preview was still queued before Chromium became ready, rename the pending entry.
    PENDING.with(|p| {
        for (k, _, _) in p.borrow_mut().iter_mut() {
            if *k == from {
                *k = to;
            }
        }
    });
    PREVIEW_HOST_TAB.with(|m| {
        m.borrow_mut().retain(|_, k| *k != from);
    });
    TABS.with(|t| {
        let mut map = t.borrow_mut();
        if let Some(mut win) = map.remove(&from) {
            win.shared_key.store(to, Ordering::Relaxed);
            #[cfg(target_os = "macos")]
            if let Some(ns) = &win.ns {
                mac::detach_child(ns);
                mac::set_visible(ns, false);
            }
            win.visible = false;
            map.insert(to, win);
        }
    });
    TAB_ZOOM.with(|z| {
        let mut map = z.borrow_mut();
        if let Some(v) = map.remove(&from) {
            map.insert(to, v);
        }
    });
    PENDING_MUTE.with(|m| {
        let mut map = m.borrow_mut();
        if let Some(v) = map.remove(&from) {
            map.insert(to, v);
        }
    });
    AUDIO_CDP_REG.with(|r| {
        let mut map = r.borrow_mut();
        if let Some(v) = map.remove(&from) {
            map.insert(to, v);
        }
    });
    if let Ok(mut media) = MEDIA_ACCESS.lock()
        && media.remove(&from)
    {
        media.insert(to);
    }
}

/// Creates the tabs that were asked for before Chromium was ready. True when it made any,
/// so the caller places them again.
pub fn flush_pending() -> bool {
    if !ready() {
        return false;
    }
    let pending = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
    let made = !pending.is_empty();
    for (k, u, private) in pending {
        create_tab_in(k, &u, private);
    }
    made
}

/// The page windows on screen: the shown tab, and its partner in a split.
#[cfg(target_os = "macos")]
pub(crate) fn pages_on_screen() -> Vec<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    // `try_borrow`: AppKit can call back in (a cursor set, a crossing) while a tab is being made.
    TABS.with(|t| t.try_borrow().map(|t| t.values().filter(|w| w.visible).filter_map(|w| w.ns.clone()).collect()).unwrap_or_default())
}

/// The pointer went onto (`true`) or off the page. Times both, for the perf log.
pub(crate) fn pointer_over_page(over: bool) {
    if debug() {
        eprintln!("[pointer] over page: {over}");
    }
    if !over {
        STATUS_DODGING.with(|d| d.set(false));
        let stale: Vec<TabKey> = LAST_LINK_STATUS.with(|m| {
            let mut m = m.borrow_mut();
            let keys: Vec<TabKey> = m.keys().copied().collect();
            m.clear();
            keys
        });
        for tab in stale {
            emit(Event::LinkStatus { tab, url: String::new(), pointer: None });
        }
    }
}

static ZOOM_POPOVER_OPEN: AtomicBool = AtomicBool::new(false);
static NAV_HISTORY_OPEN: AtomicBool = AtomicBool::new(false);
static SWITCHER_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Updates whether the lightweight Ctrl+Tab switcher is armed or visible so AppKit `FlagsChanged`
/// (Control release) and CEF keyboard hooks work with zero idle polling.
pub fn set_switcher_active(active: bool) {
    SWITCHER_ACTIVE.store(active, Ordering::Release);
}

pub(crate) fn switcher_active() -> bool {
    SWITCHER_ACTIVE.load(Ordering::Acquire)
}

#[cfg(target_os = "macos")]
pub(crate) fn emit_switcher_commit() {
    emit(Event::SwitcherCommit);
}

#[cfg(target_os = "macos")]
pub(crate) fn emit_switcher_step(reverse: bool) {
    emit(Event::SwitcherStep { reverse });
}

#[cfg(target_os = "macos")]
pub(crate) fn emit_switcher_cancel() {
    emit(Event::SwitcherCancel);
}

#[cfg(target_os = "macos")]
pub(crate) fn is_page_window(window_number: isize) -> bool {
    TABS.with(|t| {
        t.try_borrow()
            .map(|t| {
                t.iter().any(|(&k, w)| {
                    k != POPOVER
                        && k != POPUP
                        && !is_preview_key(k)
                        && w.visible
                        && w.ns.as_ref().is_some_and(|ns| ns.windowNumber() == window_number)
                })
            })
            .unwrap_or(false)
    })
}

#[cfg(target_os = "macos")]
pub(crate) fn page_window_by_number(window_number: isize) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    TABS.with(|t| {
        t.try_borrow().ok().and_then(|t| {
            t.iter().find_map(|(&k, w)| {
                if k != POPOVER && k != POPUP && !is_preview_key(k) {
                    w.ns.as_ref().filter(|ns| ns.windowNumber() == window_number).cloned()
                } else {
                    None
                }
            })
        })
    })
}

/// Decision for a macOS `KeyDown` directed at a normal tab page window with respect to the
/// lightweight `Ctrl+Tab` MRU switcher. Intercepting at `NSApplication::sendEvent:` keeps
/// Chromium's `RenderWidgetHostImpl::PreHandleKeyboardEvent` from setting
/// `suppress_events_until_keydown_`, which would otherwise drop the subsequent `Control`/`Shift`
/// `FlagsChanged` keyup events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SwitcherKeyAction {
    Pass,
    StartAndStep { reverse: bool },
    Step { reverse: bool },
    Commit,
    Cancel,
}

/// macOS virtual key codes used by the switcher and modifier ledger.
pub(crate) const MAC_VK_RETURN: u16 = 36;
pub(crate) const MAC_VK_TAB: u16 = 48;
pub(crate) const MAC_VK_ESCAPE: u16 = 53;
pub(crate) const MAC_VK_SHIFT: u16 = 56;
pub(crate) const MAC_VK_CONTROL: u16 = 59;
pub(crate) const MAC_VK_RIGHT_SHIFT: u16 = 60;
pub(crate) const MAC_VK_RIGHT_CONTROL: u16 = 62;
pub(crate) const MAC_VK_LEFT: u16 = 123;
pub(crate) const MAC_VK_RIGHT: u16 = 124;
pub(crate) const MAC_VK_DOWN: u16 = 125;
pub(crate) const MAC_VK_UP: u16 = 126;

pub(crate) fn is_switcher_key_code(code: u16) -> bool {
    matches!(
        code,
        MAC_VK_TAB
            | MAC_VK_ESCAPE
            | MAC_VK_RETURN
            | MAC_VK_LEFT
            | MAC_VK_RIGHT
            | MAC_VK_UP
            | MAC_VK_DOWN
    )
}

/// Which page `NSWindow` currently believes a modifier key (`Control` or `Shift`) is held down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HeldMod {
    pub window: isize,
    pub key_code: u16,
}

/// Synthetic `NSEventType::FlagsChanged` event to send directly to an originating page window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SyntheticFlags {
    pub target_window: isize,
    pub key_code: u16,
    pub ctrl: bool,
    pub shift: bool,
}

/// Decision produced by [`ModifierLedger::on_flags_changed`] for one incoming AppKit
/// `FlagsChanged` event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FlagsDecision {
    pub synthesize: Vec<SyntheticFlags>,
    pub suppress_incoming: bool,
}

/// Pure per-page ledger tracking which Chromium page window currently believes `Control` or
/// `Shift` is pressed.
///
/// Guarantees that across `Ctrl+Tab` / `Ctrl+Shift+Tab` (releasing Control before Shift or Shift
/// before Control, pressing Shift while the overlay holds focus, committing with Return then
/// releasing Control, canceling with Escape, switching tabs/split panes, or the macOS app
/// resigning active):
/// 1. Every page that received a modifier keydown receives a matching keyup (never stuck).
/// 2. No page ever receives an orphan modifier keyup for a modifier it never saw pressed.
/// 3. Synthesized `FlagsChanged` events never invent a modifier flag that is `false` on the real
///    incoming OS event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ModifierLedger {
    pub ctrl: Option<HeldMod>,
    pub shift: Option<HeldMod>,
}

impl ModifierLedger {
    pub(crate) const fn new() -> Self {
        Self { ctrl: None, shift: None }
    }

    fn has_ctrl(&self, window: isize) -> bool {
        self.ctrl.is_some_and(|h| h.window == window)
    }

    fn has_shift(&self, window: isize) -> bool {
        self.shift.is_some_and(|h| h.window == window)
    }

    /// Processes an incoming `FlagsChanged` event directed at `target_window`.
    pub(crate) fn on_flags_changed(
        &mut self,
        target_window: isize,
        target_is_page: bool,
        key_code: u16,
        ctrl_flag: bool,
        shift_flag: bool,
    ) -> FlagsDecision {
        let mut synthesize = Vec::new();
        match key_code {
            MAC_VK_CONTROL | MAC_VK_RIGHT_CONTROL => {
                // Reconcile Shift first if the real OS event says Shift is no longer held.
                if !shift_flag && let Some(held) = self.shift.take() {
                    synthesize.push(SyntheticFlags {
                        target_window: held.window,
                        key_code: held.key_code,
                        ctrl: ctrl_flag && self.has_ctrl(held.window),
                        shift: false,
                    });
                }
                if ctrl_flag {
                    if target_is_page {
                        if let Some(prev) = self.ctrl.replace(HeldMod { window: target_window, key_code })
                            && prev.window != target_window
                        {
                            synthesize.push(SyntheticFlags {
                                target_window: prev.window,
                                key_code: prev.key_code,
                                ctrl: false,
                                shift: shift_flag && self.has_shift(prev.window),
                            });
                        }
                    }
                    FlagsDecision { synthesize, suppress_incoming: false }
                } else {
                    let prev = self.ctrl.take();
                    match prev {
                        Some(held) if target_is_page && held.window == target_window => {
                            // If Shift is physically held (e.g. pressed on the overlay) while this
                            // page never saw Shift keydown, synthesize with shift=false and suppress
                            // the raw event. Never invent shift=true when shift_flag is false.
                            let effective_shift = shift_flag && self.has_shift(target_window);
                            if shift_flag != effective_shift {
                                synthesize.push(SyntheticFlags {
                                    target_window,
                                    key_code: held.key_code,
                                    ctrl: false,
                                    shift: effective_shift,
                                });
                                FlagsDecision { synthesize, suppress_incoming: true }
                            } else {
                                FlagsDecision { synthesize, suppress_incoming: false }
                            }
                        }
                        Some(held) => {
                            synthesize.push(SyntheticFlags {
                                target_window: held.window,
                                key_code: held.key_code,
                                ctrl: false,
                                shift: shift_flag && self.has_shift(held.window),
                            });
                            FlagsDecision { synthesize, suppress_incoming: target_is_page }
                        }
                        None => FlagsDecision { synthesize, suppress_incoming: target_is_page },
                    }
                }
            }
            MAC_VK_SHIFT | MAC_VK_RIGHT_SHIFT => {
                // Reconcile Control first if the real OS event says Control is no longer held.
                if !ctrl_flag && let Some(held) = self.ctrl.take() {
                    synthesize.push(SyntheticFlags {
                        target_window: held.window,
                        key_code: held.key_code,
                        ctrl: false,
                        shift: shift_flag && self.has_shift(held.window),
                    });
                }
                if shift_flag {
                    if target_is_page {
                        if let Some(prev) = self.shift.replace(HeldMod { window: target_window, key_code })
                            && prev.window != target_window
                        {
                            synthesize.push(SyntheticFlags {
                                target_window: prev.window,
                                key_code: prev.key_code,
                                ctrl: ctrl_flag && self.has_ctrl(prev.window),
                                shift: false,
                            });
                        }
                    }
                    FlagsDecision { synthesize, suppress_incoming: false }
                } else {
                    let prev = self.shift.take();
                    match prev {
                        Some(held) if target_is_page && held.window == target_window => {
                            let effective_ctrl = ctrl_flag && self.has_ctrl(target_window);
                            if ctrl_flag != effective_ctrl {
                                synthesize.push(SyntheticFlags {
                                    target_window,
                                    key_code: held.key_code,
                                    ctrl: effective_ctrl,
                                    shift: false,
                                });
                                FlagsDecision { synthesize, suppress_incoming: true }
                            } else {
                                FlagsDecision { synthesize, suppress_incoming: false }
                            }
                        }
                        Some(held) => {
                            synthesize.push(SyntheticFlags {
                                target_window: held.window,
                                key_code: held.key_code,
                                ctrl: ctrl_flag && self.has_ctrl(held.window),
                                shift: false,
                            });
                            FlagsDecision { synthesize, suppress_incoming: target_is_page }
                        }
                        None => FlagsDecision { synthesize, suppress_incoming: target_is_page },
                    }
                }
            }
            _ => {
                // Another modifier changed (e.g. Command/Option/CapsLock): if Control or Shift was
                // cleared without its own FlagsChanged, release the owner cleanly without inventing
                // any flag absent on this event.
                if !shift_flag && let Some(held) = self.shift.take() {
                    synthesize.push(SyntheticFlags {
                        target_window: held.window,
                        key_code: held.key_code,
                        ctrl: ctrl_flag && self.has_ctrl(held.window),
                        shift: false,
                    });
                }
                if !ctrl_flag && let Some(held) = self.ctrl.take() {
                    synthesize.push(SyntheticFlags {
                        target_window: held.window,
                        key_code: held.key_code,
                        ctrl: false,
                        shift: shift_flag && self.has_shift(held.window),
                    });
                }
                FlagsDecision { synthesize, suppress_incoming: false }
            }
        }
    }

    /// Flushes any modifiers held on any page window (e.g. when macOS resigns active).
    pub(crate) fn flush_all(&mut self) -> Vec<SyntheticFlags> {
        self.flush_other_windows(None)
    }

    /// Flushes any modifiers currently held on `window` (called immediately before hiding a page
    /// window so Chromium delivers balanced keyups while the page is still visible and awake).
    pub(crate) fn flush_window(&mut self, window: isize) -> Vec<SyntheticFlags> {
        let mut out = Vec::new();
        if self.shift.is_some_and(|h| h.window == window) {
            let held = self.shift.take().unwrap();
            out.push(SyntheticFlags {
                target_window: window,
                key_code: held.key_code,
                ctrl: self.has_ctrl(window),
                shift: false,
            });
        }
        if self.ctrl.is_some_and(|h| h.window == window) {
            let held = self.ctrl.take().unwrap();
            out.push(SyntheticFlags {
                target_window: window,
                key_code: held.key_code,
                ctrl: false,
                shift: self.has_shift(window),
            });
        }
        out
    }

    /// Flushes any modifiers held on any page window OTHER than `keep_window` (e.g. when focus
    /// moves directly to another split pane).
    pub(crate) fn flush_other_windows(&mut self, keep_window: Option<isize>) -> Vec<SyntheticFlags> {
        let mut windows = Vec::new();
        if let Some(h) = self.shift
            && Some(h.window) != keep_window
        {
            windows.push(h.window);
        }
        if let Some(h) = self.ctrl
            && Some(h.window) != keep_window
            && !windows.contains(&h.window)
        {
            windows.push(h.window);
        }
        let mut out = Vec::new();
        for w in windows {
            out.extend(self.flush_window(w));
        }
        out
    }

    /// Drops tracking for a closing window without sending synthetic events to a dead window.
    pub(crate) fn drop_window(&mut self, window: isize) {
        if self.ctrl.is_some_and(|h| h.window == window) {
            self.ctrl = None;
        }
        if self.shift.is_some_and(|h| h.window == window) {
            self.shift = None;
        }
    }
}

/// Compact 128-bit set of macOS virtual key codes whose `KeyDown` was consumed by the switcher
/// so their matching `KeyUp` never leaks an orphan `keyup` into any Chromium page window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SwitcherKeyupGuard(u128);

impl SwitcherKeyupGuard {
    pub(crate) const fn new() -> Self {
        Self(0)
    }

    pub(crate) fn record_down(&mut self, key_code: u16) {
        if key_code < 128 {
            self.0 |= 1u128 << key_code;
        }
    }

    /// Consumes a tracked `KeyUp`. Returns `true` iff `key_code` was recorded and `target_is_page`
    /// (meaning the `KeyUp` must be dropped before reaching the page).
    pub(crate) fn take_up(&mut self, key_code: u16, target_is_page: bool) -> bool {
        if key_code >= 128 {
            return false;
        }
        let bit = 1u128 << key_code;
        if (self.0 & bit) != 0 {
            self.0 &= !bit;
            target_is_page
        } else {
            false
        }
    }
}

pub(crate) fn classify_switcher_key_down(
    active: bool,
    key_code: u16,
    ctrl: bool,
    shift: bool,
    cmd_or_alt: bool,
    ctrl_tab_bound: bool,
) -> SwitcherKeyAction {
    if cmd_or_alt {
        return SwitcherKeyAction::Pass;
    }
    if active {
        return match key_code {
            MAC_VK_ESCAPE => SwitcherKeyAction::Cancel,
            MAC_VK_RETURN => SwitcherKeyAction::Commit,
            MAC_VK_LEFT | MAC_VK_UP => SwitcherKeyAction::Step { reverse: true },
            MAC_VK_RIGHT | MAC_VK_DOWN => SwitcherKeyAction::Step { reverse: false },
            MAC_VK_TAB => SwitcherKeyAction::Step { reverse: shift },
            _ => SwitcherKeyAction::Pass,
        };
    }
    if key_code == MAC_VK_TAB && ctrl && ctrl_tab_bound {
        return SwitcherKeyAction::StartAndStep { reverse: shift };
    }
    SwitcherKeyAction::Pass
}

/// Arms the macOS source-side file-drag pasteboard guard immediately before Rune starts an
/// outgoing file drag so even a renamed `NSDraggingSource` class is sanitized and diagnosed.
pub fn arm_file_drag_guard() {
    #[cfg(target_os = "macos")]
    mac::file_drag_guard::arm_file_drag();
}

/// Updates whether the sidebar zoom popover is open so CEF keyboard/click hooks can dismiss it
/// cleanly when a page holds focus, with zero idle polling.
pub fn set_zoom_popover_open(open: bool) {
    ZOOM_POPOVER_OPEN.store(open, Ordering::Relaxed);
}

pub(crate) fn zoom_popover_open() -> bool {
    ZOOM_POPOVER_OPEN.load(Ordering::Relaxed)
}

/// Updates whether the Back/Forward history popover is open so CEF keyboard/click hooks can
/// dismiss it cleanly when a page holds focus, with zero idle polling.
pub fn set_nav_history_open(open: bool) {
    NAV_HISTORY_OPEN.store(open, Ordering::Relaxed);
}

pub(crate) fn nav_history_open() -> bool {
    NAV_HISTORY_OPEN.load(Ordering::Relaxed)
}

/// Converts a Chromium/Blink zoom level (`0.0` = 100%, base `1.2`) to the integer percentage
/// Chromium displays (e.g. `1.2239` -> `125`, `-1.2239` -> `80`).
pub fn zoom_level_to_percent(level: f64) -> u32 {
    if !level.is_finite() {
        return 100;
    }
    (1.2_f64.powf(level) * 100.0).round().clamp(1.0, 1000.0) as u32
}

thread_local! {
    /// Last emitted `(percent, can_in, can_out)` per tab. Unseen tabs default to `(100, true, true)`
    /// so normal 100% pages emit zero zoom events and zero idle work.
    static TAB_ZOOM: RefCell<HashMap<TabKey, (u32, bool, bool)>> = RefCell::new(HashMap::new());
}

fn read_browser_zoom(b: &Browser) -> Option<(u32, bool, bool)> {
    let h = b.host()?;
    let percent = zoom_level_to_percent(h.zoom_level());
    let can_in = h.can_zoom(ZoomCommand::IN) != 0;
    let can_out = h.can_zoom(ZoomCommand::OUT) != 0;
    Some((percent, can_in, can_out))
}

fn sync_tab_zoom(key: TabKey, b: &Browser) {
    if key == POPOVER || key == POPUP || key == STRAY {
        return;
    }
    let Some(next) = read_browser_zoom(b) else { return };
    let changed = TAB_ZOOM.with(|z| {
        let mut map = z.borrow_mut();
        let prev = map.get(&key).copied().unwrap_or((100, true, true));
        if prev == next {
            false
        } else {
            map.insert(key, next);
            true
        }
    });
    if changed {
        emit(Event::Zoom { tab: key, percent: next.0, can_in: next.1, can_out: next.2 });
    }
}

fn sync_all_tabs_zoom() {
    let browsers: Vec<(TabKey, Browser)> = TABS.with(|t| {
        t.borrow()
            .iter()
            .filter_map(|(&k, tab)| tab.view.browser().map(|b| (k, b)))
            .collect()
    });
    for (k, b) in browsers {
        sync_tab_zoom(k, &b);
    }
}

#[cfg(target_os = "macos")]
extern "C" fn sync_all_tabs_zoom_later(_: *mut c_void) {
    sync_all_tabs_zoom();
}

pub fn has_tab(key: TabKey) -> bool {
    TABS.with(|t| t.borrow().contains_key(&key))
}

pub fn close_tab(key: TabKey) {
    if let Some((shadow, _)) = SHADOW_BY_TAB.with(|m| m.borrow_mut().remove(&key)) {
        TAB_BY_SHADOW.with(|m| m.borrow_mut().remove(&shadow.identifier()));
        if let Some(h) = shadow.host() {
            h.close_browser(1);
        }
    }
    let tab = TABS.with(|t| t.borrow_mut().remove(&key));
    // The page is gone: a later page under the same key (a tab woken from sleep) starts clean.
    MEDIA_ACCESS.lock().unwrap().remove(&key);
    forget_busy_questions(key);
    clear_tab_audio(key, false);
    PENDING_MUTE.with(|m| m.borrow_mut().remove(&key));
    AUDIO_CDP_REG.with(|r| r.borrow_mut().remove(&key));
    TAB_ZOOM.with(|z| z.borrow_mut().remove(&key));
    cancel_page_menu_for_tab(key);
    if let Some(tab) = tab {
        #[cfg(target_os = "macos")]
        if let Some(ns) = &tab.ns {
            mac::drop_page_modifiers_for_window(ns.windowNumber());
            mac::set_visible(ns, false);
            mac::close(ns);
        }
        if let Some(b) = tab.view.browser()
            && let Some(h) = b.host()
        {
            h.close_browser(1);
        }
        tab.window.close();
    }
}

/// Puts `key`'s window over `rect` (points, top-left origin, in the Rune window's content area)
/// and shows it, with a split's `partner` at its own rect beside it; hides every other tab
/// window. `None` hides them all.
pub fn show(key: Option<TabKey>, rect: [f64; 4], partner: Option<(TabKey, [f64; 4])>) {
    #[cfg(target_os = "macos")]
    {
        let Some(p) = parent() else { return };
        if BACKGROUND.load(Ordering::Relaxed) {
            // Chromium activates the app when it shows a page's widget: make sure it cannot be.
            mac::stay_in_background();
        }
        {
            use std::sync::atomic::{AtomicU32, Ordering};
            static N: AtomicU32 = AtomicU32::new(0);
            let n = N.fetch_add(1, Ordering::Relaxed);
            if std::env::var_os("LOINTAIN_DEBUG").is_some() && (n < 3 || n == 200) {
                eprintln!("[show] key={key:?} rect={rect:?} parent=#{} tabs={}", p.windowNumber(), TABS.with(|t| t.borrow().len()));
                mac::dump_windows(&n.to_string());
            }
        }
        if POP.with(|pop| pop.borrow().as_ref().is_some_and(|pop| Some(pop.tab) != key)) {
            close_popover();
        }
        // A native recovery card still occupies the page slot while CEF is parked offscreen.
        SHOWN.with(|s| s.set(Some((key, rect))));
        ANCHOR_WIN.with(|a| {
            if let Some(a) = a.borrow_mut().take()
                && let Some(h) = a.browser.host()
            {
                h.close_browser(1);
            }
        });
        // Collect visible page windows about to hide BEFORE taking a mutable borrow of `TABS`,
        // then flush held modifiers outside any `TABS` borrow so AppKit `sendEvent:` cannot hit
        // a reentrant `RefCell` borrow panic.
        let hiding_windows: Vec<_> = TABS.with(|t| {
            t.borrow()
                .iter()
                .filter_map(|(k, tab)| {
                    if is_preview_key(*k) || !tab.visible {
                        return None;
                    }
                    let want = Some(*k) == key || partner.is_some_and(|(pk, _)| pk == *k);
                    (!want).then(|| tab.ns.clone()).flatten()
                })
                .collect()
        });
        for ns in &hiding_windows {
            mac::flush_page_modifiers_on_window(ns);
        }
        TABS.with(|t| {
            for (k, tab) in t.borrow_mut().iter_mut() {
                // Ephemeral preview tabs are owned by `show_preview` (either the in-app Link
                // Preview overlay or the standalone lightweight external window), never by `show`.
                if is_preview_key(*k) {
                    continue;
                }
                let Some(ns) = tab.ns.clone() else { continue };
                let rect = match partner {
                    Some((pk, pr)) if pk == *k => pr,
                    _ => rect,
                };
                let want = Some(*k) == key || partner.is_some_and(|(pk, _)| pk == *k);
                // Hidden tabs stay ordered out; the shown one is a child of the browser window.
                if want && ns.parentWindow().is_none() {
                    mac::adopt(&p, &ns, *RADIUS.lock().unwrap());
                }
                if want && let Some([x, y, w, h]) = mac::screen_rect(&p, rect) {
                    let r = Rect { x: x.round() as i32, y: y.round() as i32, width: w.round() as i32, height: h.round() as i32 };
                    let now = tab.window.bounds();
                    if (now.x, now.y, now.width, now.height) != (r.x, r.y, r.width, r.height) {
                        tab.window.set_bounds(Some(&r));
                        if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) {
                            let b = tab.window.bounds();
                            eprintln!(
                                "[bounds] rect={rect:?} want=({},{} {}x{}) was=({},{} {}x{}) now=({},{} {}x{}) ns={:?}",
                                r.x, r.y, r.width, r.height, now.x, now.y, now.width, now.height, b.x, b.y, b.width, b.height,
                                ns.frame()
                            );
                        }
                    }
                }
                if want != tab.visible {
                    if !want {
                        // Off screen while hidden, so only the page on screen has its bounds
                        // (the popup panel finds its page that way). Its size stays, so
                        // coming back costs no relayout.
                        let b = tab.window.bounds();
                        tab.window.set_bounds(Some(&Rect { x: -30000, ..b }));
                    }
                    mac::set_visible(&ns, want);
                    if want && pages_ignore_mouse() {
                        mac::set_ignores_mouse(&ns, true);
                    }
                    if let Some(b) = tab.view.browser()
                        && let Some(h) = b.host()
                    {
                        h.was_hidden(if want { 0 } else { 1 });
                    }
                    tab.visible = want;
                }
                // The keys it asked for before it was on screen.
                if want && tab.visible && FOCUS_ON_SHOW.with(|f| f.get()) == Some(*k) {
                    FOCUS_ON_SHOW.with(|f| f.set(None));
                    mac::focus(&ns);
                    if let Some(b) = tab.view.browser()
                        && let Some(h) = b.host()
                    {
                        h.set_focus(1);
                    }
                    if debug() {
                        eprintln!("[focus] tab {k} took the keys it asked for once shown");
                    }
                }
            }
        });
        if key.is_none() || !TABS.with(|t| t.borrow().values().any(|w| w.visible)) {
            mac::page_left_screen(&p);
        }
        for k in key.into_iter().chain(partner.map(|(t, _)| t)) {
            with_browser(k, |b| sync_tab_zoom(k, b));
        }
        place_popover();
    }
}

// ---------------------------------------------------------------------------------------------
// The extension popup panel
//
// Chrome opens an extension's popup only in a window with its own toolbar, and CEF makes every
// browser it hosts in a view a toolbar-less "popup" window (chrome_browser_host_impl.cc), so
// `chrome.action.openPopup()` refuses ("Browser window has no toolbar"). Lointain opens the popup
// page itself, in a panel beside its sidebar tile or at the configured page corner, sized as Chrome
// sizes popups. The helper process points the popup's "current window" questions
// (`tabs.query({active, currentWindow})`, `windows.getCurrent`) at the page's window, found by
// its bounds, which only the page on screen has (hidden tabs wait off screen).

struct Pop {
    window: Window,
    #[allow(dead_code)]
    view: BrowserView,
    #[cfg(target_os = "macos")]
    ns: Option<objc2::rc::Retained<objc2_app_kit::NSWindow>>,
    tab: TabKey,
    size: (i32, i32),
    tile: Option<PopoverTile>,
    opening: Option<(std::time::Instant, f64)>,
    url: String,
}

struct AnchorWin {
    browser: Browser,
    #[cfg(target_os = "macos")]
    ns: Option<objc2::rc::Retained<objc2_app_kit::NSWindow>>,
}

thread_local! {
    static POP: RefCell<Option<Pop>> = const { RefCell::new(None) };
    static NEXT_TILE: std::cell::Cell<Option<PopoverTile>> = const { std::cell::Cell::new(None) };
    static ANCHOR_WIN: RefCell<Option<AnchorWin>> = const { RefCell::new(None) };
    static ANCHOR_PENDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Extension-created tabs inside hidden `ANCHOR` waiting to be bound to a Lointain tab.
    static PENDING_SHADOWS: RefCell<std::collections::VecDeque<(String, Browser)>> = const { RefCell::new(std::collections::VecDeque::new()) };
    /// Shadow browsers already handed off to Lointain via `Event::OpenTab`.
    static ADOPTED_SHADOWS: RefCell<std::collections::HashSet<i32>> = RefCell::new(std::collections::HashSet::new());
    /// Lointain `TabKey` -> `(hidden shadow Browser, last mirrored URL)`.
    static SHADOW_BY_TAB: RefCell<HashMap<TabKey, (Browser, String)>> = RefCell::new(HashMap::new());
    /// Shadow `browser.identifier()` -> Lointain `TabKey`.
    static TAB_BY_SHADOW: RefCell<HashMap<i32, TabKey>> = RefCell::new(HashMap::new());
    /// The tab on screen and its rect (content points), from the last [`show`].
    static SHOWN: std::cell::Cell<Option<(Option<TabKey>, [f64; 4])>> = const { std::cell::Cell::new(None) };
    /// Visible page windows are click-through while the browser UI drags a tab from the sidebar.
    static PAGES_IGNORE_MOUSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn take_pending_shadow(url: &str) -> Option<(Browser, String)> {
    PENDING_SHADOWS.with(|q| {
        let mut q = q.borrow_mut();
        let pos = q.iter().position(|(u, _)| u == url)?;
        let (u, b) = q.remove(pos)?;
        Some((b, u))
    })
}

fn handoff_shadow_tab(browser: &mut Browser, url: &str) {
    if is_spa_placeholder_url(url) || url.starts_with("chrome-error:") {
        return;
    }
    let id = browser.identifier();
    let is_initial = ANCHOR_WIN.with(|a| a.borrow().as_ref().is_some_and(|w| w.browser.identifier() == id));
    if is_initial || !ADOPTED_SHADOWS.with(|s| s.borrow_mut().insert(id)) {
        return;
    }
    // Keep the shadow tab parked quietly inside the hidden anchor window so its Chromium `tabId`
    // stays alive for `chrome.tabs.onUpdated` / `onRemoved`, while opening the real page in Lointain.
    browser.stop_load();
    PENDING_SHADOWS.with(|q| q.borrow_mut().push_back((url.to_string(), browser.clone())));
    if debug() {
        eprintln!("[shadow] handoff id={id} url={url} -> Lointain tab");
    }
    emit(Event::OpenTab { from: STRAY, url: url.to_string(), foreground: true, private: false });
}

fn mirror_url_to_shadow(key: TabKey, url: &str) {
    if url.is_empty() || url.starts_with("chrome-error:") {
        return;
    }
    let target = SHADOW_BY_TAB.with(|m| {
        let mut m = m.borrow_mut();
        let (b, last) = m.get_mut(&key)?;
        if last == url {
            return None;
        }
        *last = url.to_string();
        Some(b.clone())
    });
    if let Some(b) = target
        && let Some(f) = b.main_frame()
    {
        if debug() {
            eprintln!("[shadow] mirror tab {key} -> shadow id={} url={url}", b.identifier());
        }
        f.load_url(Some(&CefString::from(url)));
    }
}

fn ensure_anchor_window() {
    if HIDDEN.load(Ordering::SeqCst) || !ready() {
        return;
    }
    if ANCHOR_WIN.with(|a| a.borrow().is_some()) || ANCHOR_PENDING.with(|p| p.replace(true)) {
        return;
    }
    let wi = WindowInfo {
        bounds: Rect { x: -30000, y: 0, width: 960, height: 720 },
        hidden: 1,
        runtime_style: RuntimeStyle::CHROME,
        ..Default::default()
    };
    let mut client = LointainClient::new(shared_key(ANCHOR));
    let settings = BrowserSettings { background_color: 0xFF_FF_FF_FF, ..Default::default() };
    let ok = browser_host_create_browser(
        Some(&wi),
        Some(&mut client),
        Some(&CefString::from("about:blank")),
        Some(&settings),
        None,
        None,
    );
    if ok == 0 {
        ANCHOR_PENDING.with(|p| p.set(false));
    } else if debug() {
        eprintln!("[anchor] requested hidden normal Chrome window");
    }
}

#[cfg(target_os = "macos")]
fn anchor_resolve_ns(a: &mut AnchorWin) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    if a.ns.is_none() {
        a.ns = a.browser.host().and_then(|h| mac::window_of_view(h.window_handle()));
    }
    a.ns.clone()
}

#[cfg(target_os = "macos")]
extern "C" fn keep_anchor_hidden(_: *mut c_void) {
    ANCHOR_WIN.with(|a| {
        let mut a = a.borrow_mut();
        let Some(a) = a.as_mut() else { return };
        if let Some(ns) = anchor_resolve_ns(a) {
            let was_vis = ns.isVisible();
            mac::set_visible(&ns, false);
            if was_vis {
                if debug() {
                    eprintln!("[anchor] ordered out Chrome window #{}", ns.windowNumber());
                }
                if !HIDDEN.load(Ordering::SeqCst)
                    && !BACKGROUND.load(Ordering::Relaxed)
                    && let Some(pop_ns) = POP.with(|p| p.borrow().as_ref().and_then(|p| p.ns.clone()))
                {
                    pop_ns.makeKeyAndOrderFront(None);
                }
            }
        }
    });
}

pub(crate) fn pages_ignore_mouse() -> bool {
    PAGES_IGNORE_MOUSE.with(|p| p.get())
}

/// Makes visible page windows ignore mouse events (`true`) while a sidebar tab is being dragged,
/// so AppKit window hit-testing sees the browser window underneath instead of Chromium.
pub fn set_pages_ignore_mouse(ignore: bool) {
    let was = PAGES_IGNORE_MOUSE.with(|p| p.replace(ignore));
    if was == ignore {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        if BACKGROUND.load(Ordering::Relaxed) {
            return;
        }
        // Re-enable the browser window's cursor rects if the pointer was over a page when a drag
        // began (e.g. grabbing the split divider), so Grabbing / Resize / NotAllowed cursors work.
        if ignore
            && let Some(p) = parent()
        {
            mac::page_left_screen(&p);
        }
        ANCHOR_WIN.with(|a| {
        if let Some(a) = a.borrow_mut().take()
            && let Some(h) = a.browser.host()
        {
            h.close_browser(1);
        }
    });
    TABS.with(|t| {
            for tab in t.borrow().values() {
                if tab.visible
                    && let Some(ns) = &tab.ns
                {
                    mac::set_ignores_mouse(ns, ignore);
                }
            }
        });
    }
}

/// Gap between the panel and the page card's edges.
const POP_INSET: f64 = 10.0;

/// Opens `url` (an extension's popup page) in the panel over `tab`'s page. Opening the one that
/// is already open closes it, as clicking a toolbar button twice does.
pub fn open_popover(tab: TabKey, url: &str) -> bool {
    let tile = NEXT_TILE.with(|t| t.take());
    let same = POP.with(|p| p.borrow().as_ref().is_some_and(|p| p.url == url && p.tab == tab));
    close_popover();
    if same || !ready() {
        return false;
    }
    ensure_anchor_window();
    let Some(target) = TABS.with(|t| t.borrow().get(&tab).map(|w| w.window.bounds())) else { return false };
    let mut extra = dictionary_value_create();
    if let Some(d) = extra.as_mut() {
        let b = format!("[{},{},{},{}]", target.x, target.y, target.width, target.height);
        d.set_string(Some(&CefString::from("lointain_target")), Some(&CefString::from(b.as_str())));
    }
    let mut client = LointainClient::new(shared_key(POPOVER));
    let mut delegate = LointainBrowserViewDelegate::new(POPOVER);
    let settings = BrowserSettings { background_color: 0xFF_FF_FF_FF, ..Default::default() };
    let Some(view) = browser_view_create(Some(&mut client), Some(&CefString::from(url)), Some(&settings), extra.as_mut(), None, Some(&mut delegate)) else {
        return false;
    };
    let mut wdel = LointainWindowDelegate::new(POPOVER, RefCell::new(Some(view.clone())));
    let Some(window) = window_create_top_level(Some(&mut wdel)) else { return false };
    #[cfg(target_os = "macos")]
    let ns = {
        let ns = mac::window_of_view(window.window_handle() as *mut c_void);
        let look = *POP_LOOK.lock().unwrap();
        if let (Some(p), Some(n)) = (parent(), ns.as_ref()) {
            mac::adopt(&p, n, look.radius);
            mac::set_shadow(n, true);
            mac::set_edge(n, look.edge, look.edge_rgba);
        }
        ns
    };
    if debug() {
        eprintln!("[popover] open {url} over tab {tab} target={target:?}");
    }
    let fade = POP_LOOK.lock().unwrap().fade;
    // Wait for the first content size so the empty startup window doesn't slide in.
    // Fixed-size extensions that never resize still appear after a short grace period.
    let opening = tile.filter(|t| !t.reduced_motion && fade > 0.0).map(|_| {
        (std::time::Instant::now() + std::time::Duration::from_millis(150), fade)
    });
    POP.with(|p| *p.borrow_mut() = Some(Pop { window, view, ns, tab, size: (360, 240), tile, opening, url: url.to_string() }));
    place_popover();
    #[cfg(target_os = "macos")]
    if opening.is_some() {
        schedule_popup_frame();
    }
    #[cfg(target_os = "macos")]
    POP.with(|p| {
        if let (false, false, Some(n)) = (HIDDEN.load(Ordering::SeqCst), BACKGROUND.load(Ordering::Relaxed), p.borrow().as_ref().and_then(|p| p.ns.clone())) {
            n.makeKeyAndOrderFront(None);
            if tile.is_none() && fade > 0.0 {
                mac::fade_in(&n, fade);
            }
        }
    });
    true
}

pub fn popover_open() -> bool {
    POP.with(|p| p.borrow().is_some())
}

/// Closes the panel, if open.
pub fn close_popover() {
    let Some(pop) = POP.with(|p| p.borrow_mut().take()) else { return };
    if debug() {
        eprintln!("[popover] close");
    }
    #[cfg(target_os = "macos")]
    if let Some(ns) = &pop.ns {
        mac::set_visible(ns, false);
    }
    if let Some(h) = pop.view.browser().and_then(|b| b.host()) {
        h.close_browser(1);
    }
    pop.window.close();
    emit(Event::PopoverClosed);
}

static POP_STICKY: AtomicBool = AtomicBool::new(false);

/// Test runs only: the panel stays open when focus leaves it (the machine may be in use, or
/// locked, while a check runs). Escape and a second click still close it.
pub fn keep_popover_open(on: bool) {
    POP_STICKY.store(on, Ordering::SeqCst);
}

/// A mouse button went down in the window numbered `n` (from the app's `sendEvent:`, so it
/// is a click, a person's or a test's). Clicking anywhere but the popup panel closes it, as
/// clicking away from Chrome's popup does.
pub(crate) fn mouse_down_in(n: isize) {
    #[cfg(target_os = "macos")]
    {
        let inside = POP.with(|p| p.borrow().as_ref().and_then(|p| p.ns.as_ref().map(|ns| ns.windowNumber() == n)));
        if inside == Some(false) {
            if debug() {
                eprintln!("[popover] click in window #{n}: closing");
            }
            // Not inside the event dispatch: the click goes on to its window first.
            mac::on_main_after(0, close_popover_now);
        }
        if zoom_popover_open() {
            let on_page = TABS.with(|t| {
                t.try_borrow()
                    .map(|t| t.values().any(|w| w.visible && w.ns.as_ref().is_some_and(|ns| ns.windowNumber() == n)))
                    .unwrap_or(false)
            });
            if on_page {
                emit(Event::ZoomDismiss);
            }
        }
        if nav_history_open() && nav_history_window_number() != Some(n) {
            let on_page = TABS.with(|t| {
                t.try_borrow()
                    .map(|t| t.values().any(|w| w.visible && w.ns.as_ref().is_some_and(|ns| ns.windowNumber() == n)))
                    .unwrap_or(false)
            });
            if on_page {
                emit(Event::NavHistoryDismiss);
            }
        }
    }
}

extern "C" fn close_popover_now(_: *mut c_void) {
    close_popover();
}

extern "C" fn close_popover_soon(_: *mut c_void) {
    #[cfg(target_os = "macos")]
    {
        let Some(ns) = POP.with(|p| p.borrow().as_ref().and_then(|p| p.ns.clone())) else { return };
        if ns.isKeyWindow() || POP_STICKY.load(Ordering::SeqCst) {
            return;
        }
        // Leaving the app closes it. Inside the app, a click elsewhere already closed it (see
        // `mouse_down_in`); focus Chromium moves on its own (a page finishing a load focuses
        // itself) is not the person leaving, so the panel takes the keys back.
        if !app_active() {
            close_popover();
        } else {
            if debug() {
                eprintln!("[popover] focus taken without a click: taking it back");
            }
            ns.makeKeyWindow();
        }
    }
}

/// The popup closed itself (`window.close()`) or its window went away.
fn popover_gone() {
    if debug() {
        eprintln!("[popover] gone");
    }
    if POP.with(|p| p.borrow_mut().take()).is_some() {
        emit(Event::PopoverClosed);
    }
}

fn popover_resized(w: i32, h: i32) {
    POP.with(|p| {
        if let Some(p) = p.borrow_mut().as_mut() {
            p.size = (w.clamp(25, 800), h.clamp(25, 600));
            if let Some((start, _)) = &mut p.opening {
                *start = (*start).min(std::time::Instant::now());
            }
        }
    });
    if debug() {
        eprintln!("[popover] size {w}x{h}");
    }
    // Not from inside Chromium's layout pass: moving the window there lays it out again.
    #[cfg(target_os = "macos")]
    mac::on_main_after(0, place_popover_later);
}

extern "C" fn place_popover_later(_: *mut c_void) {
    place_popover();
}

static POP_LEFT: AtomicBool = AtomicBool::new(false);

/// The panel's look from the theme: corner radius, edge width, edge colour (sRGB 0..1), and how
/// long it takes to fade in (0 = at once).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopoverLook {
    pub radius: f64,
    pub edge: f64,
    pub edge_rgba: [f64; 4],
    pub fade: f64,
}

static POP_LOOK: Mutex<PopoverLook> = Mutex::new(PopoverLook { radius: 12.0, edge: 0.0, edge_rgba: [0.0; 4], fade: 0.14 });

/// Sets the panel's look (and restyles an open one).
pub fn set_popover_look(look: PopoverLook) {
    *POP_LOOK.lock().unwrap() = look;
    #[cfg(target_os = "macos")]
    POP.with(|p| {
        if let Some(ns) = p.borrow().as_ref().and_then(|p| p.ns.clone()) {
            mac::set_radius(&ns, look.radius);
            mac::set_edge(&ns, look.edge, look.edge_rgba);
        }
    });
}

/// Opens popups at the page's top-left corner (`true`) or its top-right (the default).
pub fn set_popover_left(left: bool) {
    POP_LEFT.store(left, Ordering::SeqCst);
    place_popover();
}

/// Where the panel goes in the browser window's content: a top corner of the page card.
pub fn popover_rect(page: [f64; 4], size: (i32, i32), left: bool) -> [f64; 4] {
    let [x, y, w, h] = page;
    let pw = (size.0 as f64).min(w - 2.0 * POP_INSET).max(1.0);
    let ph = (size.1 as f64).min(h - 2.0 * POP_INSET).max(1.0);
    let px = if left { x + POP_INSET } else { (x + w - pw - POP_INSET).max(x) };
    [px, y + POP_INSET, pw, ph]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopoverTile {
    pub rect: [f64; 4],
    pub on_right: bool,
    pub reduced_motion: bool,
}

// Move the whole window, leaving Chromium's layout and auto-sizing untouched.
fn popup_motion(mut rect: [f64; 4], tile: PopoverTile, progress: f64) -> ([f64; 4], f64) {
    let remaining = (1.0 - progress.clamp(0.0, 1.0)).powi(3);
    let offset = if tile.on_right { 22.0 } else { -22.0 };
    rect[0] += offset * remaining;
    (rect, 1.0 - remaining)
}

#[cfg(target_os = "macos")]
fn schedule_popup_frame() {
    thread_local! { static PENDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
    extern "C" fn tick(_: *mut c_void) {
        PENDING.with(|p| p.set(false));
        let Some((start, duration)) = POP.with(|p| p.borrow().as_ref()?.opening) else { return };
        if std::time::Instant::now() < start {
            schedule_popup_frame();
            return;
        }
        if start.elapsed().as_secs_f64() < duration {
            schedule_popup_frame();
        } else {
            POP.with(|p| {
                if let Some(pop) = p.borrow_mut().as_mut() {
                    pop.opening = None;
                }
            });
        }
        place_popover();
    }
    if !PENDING.with(|p| p.replace(true)) {
        mac::on_main_after(8, tick);
    }
}

fn popup_beside_tile(page: [f64; 4], size: (i32, i32), tile: PopoverTile) -> [f64; 4] {
    let [x, y, w, h] = popover_rect(page, size, true);
    // A peek sidebar can overlap the page. Keep its trigger clear when space permits.
    let right = page[0] + page[2] - POP_INSET - w;
    let bottom = page[1] + page[3] - POP_INSET - h;
    let [tx, ty, tw, _] = tile.rect;
    let px = if tile.on_right { tx - POP_INSET - w } else { tx + tw + POP_INSET };
    [px.clamp(x, right.max(x)), ty.clamp(y, bottom.max(y)), w, h]
}

#[test]
fn sidebar_popup_follows_its_row_and_fits_after_resize() {
    let page = [260., 10., 800., 500.];
    let tile = PopoverTile { rect: [80., 154., 52., 42.], on_right: false, reduced_motion: false };
    assert_eq!(popup_beside_tile(page, (360, 240), tile), [270., 154., 360., 240.]);
    assert_eq!(popup_beside_tile(page, (800, 600), tile), [270., 20., 780., 480.]);
    assert_eq!(popup_beside_tile([0., 0., 800., 500.], (360, 240), tile), [142., 154., 360., 240.]);
    let right = PopoverTile { rect: [1100., 200., 52., 42.], on_right: true, ..tile };
    assert_eq!(popup_beside_tile(page, (360, 240), right), [690., 200., 360., 240.]);
    let end = popup_beside_tile(page, (360, 240), tile);
    assert_eq!(popup_motion(end, tile, 0.0), ([248., 154., 360., 240.], 0.0));
    assert_eq!(popup_motion(end, right, 0.5), ([272.75, 154., 360., 240.], 0.875));
    assert_eq!(popup_motion(end, tile, 1.0), (end, 1.0));
}

/// Where the panel is now, in the browser window's content (for checks), and its page's key.
pub fn popover_place() -> Option<(TabKey, [f64; 4])> {
    #[cfg(target_os = "macos")]
    return POP.with(|p| {
        let p = p.borrow();
        let p = p.as_ref()?;
        let par = parent()?;
        let r = mac::rect_in_parent(&par, p.ns.as_ref()?)?;
        Some((p.tab, r))
    });
    #[cfg(not(target_os = "macos"))]
    None
}

fn place_popover() {
    thread_local! { static PLACING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
    if PLACING.with(|p| p.replace(true)) {
        return;
    }
    place_popover_now();
    PLACING.with(|p| p.set(false));
}

fn place_popover_now() {
    #[cfg(target_os = "macos")]
    {
        let Some((key, page)) = SHOWN.with(|s| s.get()) else { return };
        let Some(p) = parent() else { return };
        POP.with(|pop| {
            let pop = pop.borrow();
            let Some(pop) = pop.as_ref() else { return };
            if key.is_some_and(|key| pop.tab != key) {
                return;
            }
            let r = match pop.tile {
                Some(tile) => popup_beside_tile(page, pop.size, tile),
                None => popover_rect(page, pop.size, POP_LEFT.load(Ordering::SeqCst)),
            };
            let (r, alpha) = match (pop.tile, pop.opening) {
                (Some(tile), Some((start, duration))) => popup_motion(r, tile, start.elapsed().as_secs_f64() / duration),
                _ => (r, 1.0),
            };
            if let Some([x, y, w, h]) = mac::screen_rect(&p, r) {
                let want = Rect { x: x.round() as i32, y: y.round() as i32, width: w.round() as i32, height: h.round() as i32 };
                let now = pop.window.bounds();
                if debug() {
                    eprintln!("[popover] place page={page:?} want={want:?} now={now:?}");
                }
                if (now.x, now.y, now.width, now.height) != (want.x, want.y, want.width, want.height) {
                    pop.window.set_bounds(Some(&want));
                }
            }
            if let Some(ns) = &pop.ns {
                if pop.opening.is_some() {
                    mac::set_alpha(ns, alpha);
                } else {
                    mac::set_visible(ns, true);
                }
            }
        });
    }
}

/// Fades the visible page (0 = invisible, 1 = opaque), e.g. under the command bar.
pub fn set_page_alpha(a: f64) {
    #[cfg(target_os = "macos")]
    ANCHOR_WIN.with(|a| {
        if let Some(a) = a.borrow_mut().take()
            && let Some(h) = a.browser.host()
        {
            h.close_browser(1);
        }
    });
    TABS.with(|t| {
        for tab in t.borrow().values() {
            if tab.visible
                && let Some(ns) = &tab.ns
            {
                mac::set_alpha(ns, a);
            }
        }
    });
}

fn with_browser(key: TabKey, f: impl FnOnce(&Browser)) {
    ANCHOR_WIN.with(|a| {
        if let Some(a) = a.borrow_mut().take()
            && let Some(h) = a.browser.host()
        {
            h.close_browser(1);
        }
    });
    TABS.with(|t| {
        if let Some(tab) = t.borrow().get(&key)
            && let Some(b) = tab.view.browser()
        {
            f(&b);
        }
    });
}

pub fn navigate(key: TabKey, url: &str) {
    with_browser(key, |b| {
        if let Some(f) = b.main_frame() {
            f.load_url(Some(&CefString::from(url)));
        }
    });
}
pub fn back(key: TabKey) {
    with_browser(key, |b| b.go_back());
}
pub fn forward(key: TabKey) {
    with_browser(key, |b| b.go_forward());
}

/// Queries the true per-tab Chromium navigation history stack via CDP `Page.getNavigationHistory`.
/// Answered by [`Event::NavHistory`] with the same `req`.
pub fn nav_history(key: TabKey, req: u64) {
    // Drop older unanswered nav-history queries for the same tab so they cannot pile up.
    PENDING_SITE_CDP
        .lock()
        .unwrap()
        .retain(|_, op| !matches!(op, SiteCdpOp::NavHistory { tab, .. } if *tab == key));
    if !send_internal_site_cdp(key, "Page.getNavigationHistory", serde_json::json!({}), SiteCdpOp::NavHistory { tab: key, req }) {
        emit(Event::NavHistory { tab: key, req, current_index: 0, entries: Vec::new() });
    }
}

/// Jumps directly to `entry_id` in `key`'s Chromium navigation history stack via CDP
/// `Page.navigateToHistoryEntry`, preserving both back and forward history in the same tab.
pub fn nav_history_jump(key: TabKey, entry_id: i32) {
    let _ = send_internal_site_cdp(
        key,
        "Page.navigateToHistoryEntry",
        serde_json::json!({ "entryId": entry_id }),
        SiteCdpOp::NavHistoryJump,
    );
}
pub fn reload(key: TabKey) {
    with_browser(key, |b| b.reload());
}

/// Zooms the page in (`1`), out (`-1`) or back to 100 % (`0`), as Chrome's ⌘+ / ⌘- / ⌘0.
/// Reads back the actual Chromium zoom level for `key` and any other open tabs on the same host.
pub fn zoom(key: TabKey, dir: i32) {
    let cmd = match dir {
        d if d > 0 => ZoomCommand::IN,
        d if d < 0 => ZoomCommand::OUT,
        _ => ZoomCommand::RESET,
    };
    with_browser(key, |b| {
        if let Some(h) = b.host() {
            h.zoom(cmd);
        }
    });
    sync_all_tabs_zoom();
    #[cfg(target_os = "macos")]
    mac::on_main_after(50, sync_all_tabs_zoom_later);
}

/// Whether the page on screen came over a valid secure connection: https with a certificate
/// Chromium accepted. A certificate error the person clicked through is not secure.
pub fn secure(key: TabKey) -> bool {
    // Chromium's CERT_STATUS_ALL_ERRORS less the two minor revocation flags.
    const ERRORS: u32 = 1 | 2 | 4 | 64 | 128 | 256 | 1024 | 2048 | 8192 | 16384 | 32768 | 1048576;
    let mut ok = false;
    with_browser(key, |b| {
        let Some(status) = b.host().and_then(|h| h.visible_navigation_entry()).and_then(|e| e.sslstatus()) else { return };
        let cert = status.cert_status();
        // The flags arrive OR'ed together in Chromium's enum type; read them as the bits they are.
        let bits: u32 = unsafe { std::mem::transmute::<cef::sys::cef_cert_status_t, u32>(*cert.as_ref()) };
        ok = status.is_secure_connection() != 0 && bits & ERRORS == 0;
    });
    ok
}

/// Chromium's print dialog for the page.
pub fn print(key: TabKey) {
    with_browser(key, |b| {
        if let Some(h) = b.host() {
            h.print();
        }
    });
}

/// Chromium's developer tools for the page, in their own window.
pub fn dev_tools(key: TabKey) {
    with_browser(key, |b| {
        if let Some(h) = b.host() {
            h.show_dev_tools(None, None, None, None);
        }
    });
}

/// Opens Chromium's developer tools targeting the DOM element at `(x, y)` (page DIPs) inside `key`.
pub fn inspect_element(key: TabKey, x: i32, y: i32) {
    with_browser(key, |b| {
        if let Some(h) = b.host() {
            let pt = Point { x, y };
            h.show_dev_tools(None, None, None, Some(&pt));
        }
    });
}
pub fn stop(key: TabKey) {
    with_browser(key, |b| b.stop_load());
}

/// Starts a download of `url` through `key`'s browser host without navigating the active page.
pub fn start_download(key: TabKey, url: &str) {
    with_browser(key, |b| {
        if let Some(h) = b.host() {
            let s = CefString::from(url);
            h.start_download(Some(&s));
        }
    });
}

thread_local! {
    /// A page asked for the keys while its window was not on screen yet (a new tab: it shows on
    /// the next frame). macOS cannot make a hidden window key, so [`show`] gives it the keys then.
    static FOCUS_ON_SHOW: std::cell::Cell<Option<TabKey>> = const { std::cell::Cell::new(None) };
}

/// Gives keyboard focus to the page, now or as soon as its window is on screen.
pub fn focus_page(key: TabKey) {
    // Hidden (the trace check): Chromium's focus only, no window made key.
    #[cfg(target_os = "macos")]
    if !HIDDEN.load(Ordering::SeqCst) {
        let target_ns = TABS.with(|t| {
            let t = t.borrow();
            let tab = t.get(&key)?;
            let ns = tab.ns.as_ref()?;
            tab.visible.then(|| ns.clone())
        });
        let shown = if let Some(ns) = target_ns {
            mac::flush_other_page_modifiers(Some(ns.windowNumber()));
            mac::focus(&ns);
            Some(())
        } else {
            None
        };
        let legacy = std::env::var("LOINTAIN_FOCUS").is_ok_and(|v| v == "legacy");
        FOCUS_ON_SHOW.with(|f| f.set(if shown.is_some() || legacy { None } else { Some(key) }));
    }
    with_browser(key, |b| {
        if let Some(h) = b.host() {
            h.set_focus(1);
        }
    });
}

/// Gives keyboard focus back to the Rune window.
pub fn focus_ui() {
    FOCUS_ON_SHOW.with(|f| f.set(None));
    #[cfg(target_os = "macos")]
    if let (false, Some(p)) = (HIDDEN.load(Ordering::SeqCst), parent()) {
        mac::focus(&p);
    }
}

/// Runs JavaScript in the page (used by tests and mods' read-only probes).
pub fn eval(key: TabKey, js: &str) {
    with_browser(key, |b| {
        if let Some(f) = b.main_frame() {
            f.execute_java_script(Some(&CefString::from(js)), Some(&CefString::from("lointain://eval")), 0);
        }
    });
}

pub fn fetch_favicon(key: TabKey, url: &str) {
    with_browser(key, |b| {
        if let Some(h) = b.host() {
            let mut cb = FaviconCallback::new(key);
            h.download_image(Some(&CefString::from(url)), 1, 32, 0, Some(&mut cb));
        }
    });
}

wrap_download_image_callback! {
    struct FaviconCallback {
        key: TabKey,
    }
    impl DownloadImageCallback {
        fn on_download_image_finished(&self, url: Option<&CefString>, status: i32, image: Option<&mut Image>) {
            let dbg = std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty());
            let Some(image) = image else {
                if dbg { eprintln!("[favicon] no image status={status} url={:?}", url.map(|u| u.to_string())); }
                return;
            };
            if image.is_empty() != 0 {
                if dbg { eprintln!("[favicon] empty status={status}"); }
                return;
            }
            // The 2x bitmap when the icon has one, else the 1x one.
            for scale in [2.0, 1.0] {
                let mut w = 0;
                let mut h = 0;
                if let Some(px) = image.as_bitmap(scale, ColorType::RGBA_8888, AlphaType::POSTMULTIPLIED, Some(&mut w), Some(&mut h)) {
                    let n = px.size();
                    let mut buf = vec![0u8; n];
                    px.data(Some(&mut buf), 0);
                    if dbg { eprintln!("[favicon] scale={scale} {w}x{h} bytes={n}"); }
                    if w > 0 && h > 0 && buf.len() == (w * h * 4) as usize {
                        emit(Event::FaviconRgba(self.key, w as u32, h as u32, buf));
                        return;
                    }
                }
            }
            if dbg { eprintln!("[favicon] no bitmap"); }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// CEF handlers

wrap_client! {
    struct LointainClient {
        key: SharedKey,
    }
    impl Client {
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(LointainDisplay::new(self.key.clone()))
        }
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(LointainLifeSpan::new(self.key.clone()))
        }
        fn load_handler(&self) -> Option<LoadHandler> {
            Some(LointainLoad::new(self.key.clone()))
        }
        fn keyboard_handler(&self) -> Option<KeyboardHandler> {
            Some(LointainKeys::new(self.key.clone()))
        }
        fn find_handler(&self) -> Option<FindHandler> {
            Some(LointainFind::new(self.key.clone()))
        }
        fn request_handler(&self) -> Option<RequestHandler> {
            Some(LointainRequests::new(self.key.clone()))
        }
        fn focus_handler(&self) -> Option<FocusHandler> {
            Some(LointainFocus::new(self.key.clone()))
        }
        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(LointainDownloads::new(self.key.clone()))
        }
        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            let k = key_of(&self.key);
            if k == POPOVER || k == POPUP || k == STRAY {
                None
            } else {
                Some(LointainContextMenu::new(self.key.clone()))
            }
        }
    }
}

const MENU_ID_ZOOM_IN: i32 = cef::sys::cef_menu_id_t::MENU_ID_USER_FIRST as i32 + 11;
const MENU_ID_ZOOM_OUT: i32 = cef::sys::cef_menu_id_t::MENU_ID_USER_FIRST as i32 + 12;
const MENU_ID_ZOOM_RESET: i32 = cef::sys::cef_menu_id_t::MENU_ID_USER_FIRST as i32 + 13;
const MENU_ID_ZOOM_CONTROLS: i32 = cef::sys::cef_menu_id_t::MENU_ID_USER_FIRST as i32 + 14;
const MENU_ID_LINK_PREVIEW: i32 = cef::sys::cef_menu_id_t::MENU_ID_USER_FIRST as i32 + 20;

static NEXT_PAGE_MENU_REQ: AtomicU64 = AtomicU64::new(1);

struct PendingPageMenu {
    req: u64,
    tab: TabKey,
    callback: RunContextMenuCallback,
    allowed_commands: std::collections::HashSet<i32>,
}

/// Decision for dispatching a `Command::PageMenuCommand` against the currently pending CEF menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageMenuDispatch {
    /// Forward `command_id` to `RunContextMenuCallback::cont`.
    Execute(i32),
    /// Reject an invalid/disabled/fabricated command by calling `RunContextMenuCallback::cancel`.
    Cancel,
    /// `req` does not match the active pending menu (already dismissed/cancelled/superseded).
    IgnoreStale,
}

/// Chromium `RuntimeStyle::CHROME` extension context-menu command ID range
/// (`chrome/app/chrome_command_ids.h`: `IDC_EXTENSIONS_CONTEXT_CUSTOM_FIRST = 49000`,
/// `chrome/browser/extensions/context_menu_matcher.cc`: `kMaxExtensionCustomCommands = 1000`,
/// `IDC_EXTENSIONS_CONTEXT_CUSTOM_LAST = 50000`, verified against pinned Chromium 158.0.8127.108).
pub const IDC_EXTENSIONS_CONTEXT_CUSTOM_FIRST: i32 = 49000;
pub const IDC_EXTENSIONS_CONTEXT_CUSTOM_LAST: i32 = 50000;

/// Returns `true` iff `command_id` lies in Chromium's `ContextMenuMatcher` extension command range.
///
/// In pinned Chromium 158.0.8127.108 + CEF 158.0.7:
/// - `CefContextMenuObserver::ExecuteCommandCallback` invokes `RenderViewContextMenu::ExecuteCommand`
///   on the root menu model.
/// - `ContextMenuMatcher` creates every extension submenu with `delegate_ = RenderViewContextMenu`
///   and records all nested leaves in a flat `extension_item_map_`.
/// - `RenderViewContextMenu::ExecuteCommand` checks `ContextMenuMatcher::IsExtensionsCustomCommandId`
///   (`49000..=50000`) and dispatches directly to `extension_items_.ExecuteCommand(...)`, never
///   reaching `DUMP_WILL_BE_NOTREACHED()`.
/// - By contrast, non-extension submenus backed by separate `ui::SimpleMenuModel::Delegate`s
///   (e.g. macOS `TextServicesContextMenu` Writing Direction `103 -> 104..=106` and Speech
///   `100 -> 101..=102`) are outside this range and trap (`SIGTRAP`) if dispatched on the root menu.
pub fn is_extension_menu_command(command_id: i32) -> bool {
    (IDC_EXTENSIONS_CONTEXT_CUSTOM_FIRST..=IDC_EXTENSIONS_CONTEXT_CUSTOM_LAST).contains(&command_id)
}

/// Collects every executable, enabled leaf `command_id` offered by `items` that can be safely
/// dispatched through CEF's root `RunContextMenuCallback::cont(command_id, event_flags)`.
///
/// Allows:
/// - Enabled root-level leaf commands (`command_id > 0`).
/// - Enabled nested leaf commands inside enabled Chromium extension submenus (every ancestor
///   submenu container and the leaf itself must be enabled and satisfy [`is_extension_menu_command`]).
///
/// Rejects separators, disabled items, descendants of any disabled submenu, submenu container IDs,
/// and all non-extension submenus (such as macOS Writing Direction and Speech).
pub fn collect_allowed_menu_commands(items: &[ContextMenuItem]) -> std::collections::HashSet<i32> {
    fn visit_extension_submenu(items: &[ContextMenuItem], out: &mut std::collections::HashSet<i32>) {
        for item in items {
            if item.separator || !item.enabled || !is_extension_menu_command(item.command_id) {
                continue;
            }
            if !item.submenu.is_empty() {
                visit_extension_submenu(&item.submenu, out);
            } else {
                out.insert(item.command_id);
            }
        }
    }

    let mut out = std::collections::HashSet::new();
    for item in items {
        if item.separator || !item.enabled {
            continue;
        }
        if !item.submenu.is_empty() {
            if is_extension_menu_command(item.command_id) {
                visit_extension_submenu(&item.submenu, &mut out);
            }
        } else if item.command_id > 0 {
            out.insert(item.command_id);
        }
    }
    out
}

/// Returns `true` iff `command_id` is in [`collect_allowed_menu_commands`].
pub fn is_valid_menu_command(items: &[ContextMenuItem], command_id: i32) -> bool {
    command_id > 0 && collect_allowed_menu_commands(items).contains(&command_id)
}

pub(crate) fn resolve_page_menu_command(
    active: Option<(u64, &std::collections::HashSet<i32>)>,
    req: u64,
    command_id: i32,
) -> PageMenuDispatch {
    let Some((active_req, allowed)) = active else {
        return PageMenuDispatch::IgnoreStale;
    };
    if active_req != req {
        return PageMenuDispatch::IgnoreStale;
    }
    if allowed.contains(&command_id) {
        PageMenuDispatch::Execute(command_id)
    } else {
        PageMenuDispatch::Cancel
    }
}

thread_local! {
    static PENDING_PAGE_MENU: RefCell<Option<PendingPageMenu>> = const { RefCell::new(None) };
}

/// Executes a native Chromium context-menu command (`command_id`) for the active menu `req`.
///
/// Only enabled root-level leaves and enabled nested extension submenu leaves (validated via
/// [`collect_allowed_menu_commands`]) are forwarded to `RunContextMenuCallback::cont`; fabricated,
/// disabled, disabled-ancestor, submenu-container, and unsupported non-extension submenu IDs cancel
/// the callback cleanly instead.
pub fn page_menu_command(req: u64, command_id: i32) {
    let (dispatch, cb) = PENDING_PAGE_MENU.with(|cell| {
        let mut slot = cell.borrow_mut();
        let active = slot.as_ref().map(|p| (p.req, &p.allowed_commands));
        let dispatch = resolve_page_menu_command(active, req, command_id);
        let cb = match dispatch {
            PageMenuDispatch::Execute(_) | PageMenuDispatch::Cancel => slot.take().map(|p| p.callback),
            PageMenuDispatch::IgnoreStale => None,
        };
        (dispatch, cb)
    });
    match (dispatch, cb) {
        (PageMenuDispatch::Execute(id), Some(cb)) => {
            cb.cont(id, EventFlags::default());
        }
        (PageMenuDispatch::Cancel, Some(cb)) => {
            if debug() {
                eprintln!(
                    "[page-menu] refused invalid/disabled command_id={command_id} for req={req}; cancelling callback"
                );
            }
            cb.cancel();
        }
        _ => {}
    }
}

/// Cancels the pending CEF context-menu callback for `req` without executing a Chromium command.
pub fn page_menu_cancel(req: u64) {
    let cb = PENDING_PAGE_MENU.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.as_ref().is_some_and(|p| p.req == req) {
            slot.take().map(|p| p.callback)
        } else {
            None
        }
    });
    if let Some(cb) = cb {
        cb.cancel();
    }
}

fn cancel_page_menu_for_tab(tab: TabKey) {
    let prev = PENDING_PAGE_MENU.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.as_ref().is_some_and(|p| p.tab == tab) {
            slot.take()
        } else {
            None
        }
    });
    if let Some(p) = prev {
        p.callback.cancel();
        emit(Event::PageContextMenuDismiss { req: p.req });
    }
}

fn strip_menu_mnemonic(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            if let Some(&next) = chars.peek() {
                if next == '&' {
                    out.push('&');
                    chars.next();
                }
                continue;
            }
        }
        out.push(c);
    }
    out.trim().to_string()
}

fn capture_menu_model(model: &MenuModel, depth: u8) -> Vec<ContextMenuItem> {
    let mut items = Vec::new();
    let count = model.count();
    for i in 0..count {
        if model.is_visible_at(i) == 0 {
            continue;
        }
        let kind = model.type_at(i);
        if kind == MenuItemType::SEPARATOR {
            if !items.is_empty() && !items.last().is_some_and(|x: &ContextMenuItem| x.separator) {
                items.push(ContextMenuItem {
                    command_id: -1,
                    label: String::new(),
                    enabled: false,
                    checked: false,
                    separator: true,
                    submenu: Vec::new(),
                });
            }
            continue;
        }
        let command_id = model.command_id_at(i);
        let label = strip_menu_mnemonic(&CefString::from(&model.label_at(i)).to_string());
        if label.is_empty() {
            continue;
        }
        let enabled = model.is_enabled_at(i) != 0;
        let checked = matches!(kind, MenuItemType::CHECK | MenuItemType::RADIO) && model.is_checked_at(i) != 0;
        let submenu = if kind == MenuItemType::SUBMENU {
            if depth >= 6 {
                continue;
            }
            let sub = model.sub_menu_at(i).map(|sub| capture_menu_model(&sub, depth + 1)).unwrap_or_default();
            if sub.is_empty() {
                continue;
            }
            sub
        } else {
            if command_id <= 0 {
                continue;
            }
            Vec::new()
        };
        items.push(ContextMenuItem {
            command_id,
            label,
            enabled,
            checked,
            separator: false,
            submenu,
        });
    }
    while items.last().is_some_and(|x| x.separator) {
        items.pop();
    }
    items
}

fn media_type_code(m: ContextMenuMediaType) -> u8 {
    if m == ContextMenuMediaType::IMAGE {
        1
    } else if m == ContextMenuMediaType::VIDEO {
        2
    } else if m == ContextMenuMediaType::AUDIO {
        3
    } else if m == ContextMenuMediaType::CANVAS {
        4
    } else if m == ContextMenuMediaType::FILE {
        5
    } else if m == ContextMenuMediaType::PLUGIN {
        6
    } else {
        0
    }
}

wrap_context_menu_handler! {
    struct LointainContextMenu {
        key: SharedKey,
    }
    impl ContextMenuHandler {
        fn on_before_context_menu(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
        ) {
            let key = key_of(&self.key);
            if key == POPOVER || key == POPUP || key == STRAY || is_preview_key(key) {
                return;
            }
            // Keep Chromium's native MenuModel intact (edit, spellcheck, selection, media, frame,
            // extensions); `run_context_menu` intercepts display and renders the native Lointain
            // Air / Private Night menu above CEF while forwarding Chromium commands through
            // `RunContextMenuCallback::cont`.
            if let Some(b) = browser {
                sync_tab_zoom(key, b);
            }
            let _ = (params, model);
        }
        fn run_context_menu(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
            callback: Option<&mut RunContextMenuCallback>,
        ) -> ::std::os::raw::c_int {
            let key = key_of(&self.key);
            if key == POPOVER || key == POPUP || key == STRAY || is_preview_key(key) {
                return 0;
            }
            let (Some(params), Some(callback)) = (params, callback) else {
                return 0;
            };
            let req = NEXT_PAGE_MENU_REQ.fetch_add(1, Ordering::Relaxed);
            let native_items = model.map(|m| capture_menu_model(m, 0)).unwrap_or_default();
            let allowed_commands = collect_allowed_menu_commands(&native_items);
            if debug() {
                let format_item = |it: &ContextMenuItem| -> String {
                    if it.submenu.is_empty() {
                        format!("{}:{:?}(en={})", it.command_id, it.label, it.enabled)
                    } else {
                        let kids: Vec<String> = it
                            .submenu
                            .iter()
                            .filter(|c| !c.separator)
                            .map(|c| format!("{}:{:?}(en={},sub={})", c.command_id, c.label, c.enabled, c.submenu.len()))
                            .collect();
                        format!("{}:{:?}(en={},sub=[{}])", it.command_id, it.label, it.enabled, kids.join(", "))
                    }
                };
                let summary: Vec<String> = native_items
                    .iter()
                    .filter(|it| !it.separator)
                    .map(format_item)
                    .collect();
                eprintln!(
                    "[page-menu] req={req} tab={key} editable={} sel={} link={} items=[{}]",
                    params.is_editable() != 0,
                    !CefString::from(&params.selection_text()).to_string().is_empty(),
                    !CefString::from(&params.link_url()).to_string().is_empty(),
                    summary.join(", "),
                );
            }
            let prev = PENDING_PAGE_MENU.with(|cell| {
                cell.borrow_mut().replace(PendingPageMenu {
                    req,
                    tab: key,
                    callback: callback.clone(),
                    allowed_commands,
                })
            });
            if let Some(old) = prev {
                old.callback.cancel();
                emit(Event::PageContextMenuDismiss { req: old.req });
            }

            let page_x = params.xcoord();
            let page_y = params.ycoord();
            let pos = if let Some([rx, ry, _, _]) = page_rect(key) {
                [(rx + page_x as f64) as f32, (ry + page_y as f64) as f32]
            } else {
                #[cfg(target_os = "macos")]
                let fallback = mac::pointer_in_parent_top_left().unwrap_or([page_x as f32, page_y as f32]);
                #[cfg(not(target_os = "macos"))]
                let fallback = [page_x as f32, page_y as f32];
                fallback
            };

            let (private, can_back, can_forward, is_loading, zoom_percent, zoom_can_in, zoom_can_out) =
                match browser {
                    Some(b) => {
                        sync_tab_zoom(key, b);
                        let (zp, ci, co) = read_browser_zoom(b).unwrap_or((100, true, true));
                        (
                            in_private(b),
                            b.can_go_back() != 0,
                            b.can_go_forward() != 0,
                            b.is_loading() != 0,
                            zp,
                            ci,
                            co,
                        )
                    }
                    None => (false, false, false, false, 100, true, true),
                };

            let ctx = PageContextMenu {
                req,
                tab: key,
                pos,
                page_x,
                page_y,
                private,
                can_back,
                can_forward,
                is_loading,
                zoom_percent,
                zoom_can_in,
                zoom_can_out,
                page_url: CefString::from(&params.page_url()).to_string(),
                link_url: CefString::from(&params.link_url()).to_string(),
                source_url: CefString::from(&params.source_url()).to_string(),
                selection_text: CefString::from(&params.selection_text()).to_string(),
                is_editable: params.is_editable() != 0,
                has_image: params.has_image_contents() != 0,
                media_type: media_type_code(params.media_type()),
                native_items,
            };
            emit(Event::PageContextMenu(ctx));
            1
        }
        fn on_context_menu_dismissed(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>) {
            let key = key_of(&self.key);
            let dropped = PENDING_PAGE_MENU.with(|cell| {
                let mut slot = cell.borrow_mut();
                if slot.as_ref().is_some_and(|p| p.tab == key) {
                    slot.take().map(|p| p.req)
                } else {
                    None
                }
            });
            if let Some(req) = dropped {
                emit(Event::PageContextMenuDismiss { req });
            }
        }
        fn on_context_menu_command(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            command_id: ::std::os::raw::c_int,
            _event_flags: EventFlags,
        ) -> ::std::os::raw::c_int {
            let key = key_of(&self.key);
            match command_id {
                MENU_ID_LINK_PREVIEW => {
                    if let Some(p) = params {
                        let url = CefString::from(&p.link_url()).to_string();
                        if lointain_core::link_preview::is_web_url(&url) {
                            let private = browser.is_some_and(|b| in_private(b));
                            emit(Event::LinkPreview { from: key, url, private });
                            return 1;
                        }
                    }
                    0
                }
                MENU_ID_ZOOM_IN => {
                    zoom(key, 1);
                    emit(Event::ZoomMenu { tab: key });
                    1
                }
                MENU_ID_ZOOM_OUT => {
                    zoom(key, -1);
                    emit(Event::ZoomMenu { tab: key });
                    1
                }
                MENU_ID_ZOOM_RESET => {
                    zoom(key, 0);
                    emit(Event::ZoomMenu { tab: key });
                    1
                }
                MENU_ID_ZOOM_CONTROLS => {
                    emit(Event::ZoomMenu { tab: key });
                    1
                }
                _ => 0,
            }
        }
    }
}

thread_local! {
    /// Running downloads' cancel handles, by Chromium's download id.
    static DOWNLOADS: RefCell<HashMap<u32, DownloadItemCallback>> = RefCell::new(HashMap::new());
}

static DOWNLOAD_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Where downloads go from now on (config.toml `[downloads] folder`).
pub fn set_download_dir(dir: PathBuf) {
    *DOWNLOAD_DIR.lock().unwrap() = Some(dir);
}

/// Where downloads go: `LOINTAIN_DOWNLOADS` (test runs), the configured folder, else
/// `~/Downloads`; made if missing.
fn downloads_dir() -> PathBuf {
    let dir = std::env::var("LOINTAIN_DOWNLOADS")
        .map(PathBuf::from)
        .ok()
        .or_else(|| DOWNLOAD_DIR.lock().unwrap().clone())
        .unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into())).join("Downloads"));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// `name` in `dir`, or `name (1)`, `name (2)`… when a file already has it, as Safari and Chrome do.
pub fn unique_path(dir: &std::path::Path, name: &str) -> PathBuf {
    let name = name.replace(['/', ':'], "_");
    let name = if name.trim().is_empty() || name.starts_with('.') { format!("download{name}") } else { name };
    let first = dir.join(&name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.clone(), String::new()),
    };
    (1..10_000).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).unwrap_or(first)
}

/// Stops a running or paused download.
pub fn cancel_download(id: u32) {
    if let Some(cb) = DOWNLOADS.with(|d| d.borrow_mut().remove(&id)) {
        cb.cancel();
    }
}

/// Pauses a running download (keeps its callback so it can be resumed or canceled).
pub fn pause_download(id: u32) {
    let cb = DOWNLOADS.with(|d| d.borrow().get(&id).cloned());
    if let Some(cb) = cb {
        cb.pause();
    }
}

/// Resumes a paused download.
pub fn resume_download(id: u32) {
    let cb = DOWNLOADS.with(|d| d.borrow().get(&id).cloned());
    if let Some(cb) = cb {
        cb.resume();
    }
}

wrap_download_handler! {
    struct LointainDownloads {
        key: SharedKey,
    }
    impl DownloadHandler {
        fn can_download(&self, _browser: Option<&mut Browser>, _url: Option<&CefString>, _request_method: Option<&CefString>) -> i32 {
            1
        }
        fn on_before_download(&self, browser: Option<&mut Browser>, item: Option<&mut DownloadItem>, suggested_name: Option<&CefString>, callback: Option<&mut BeforeDownloadCallback>) -> i32 {
            let (Some(item), Some(cb)) = (item, callback) else { return 0 };
            if browser.is_some_and(|b| in_private(b)) {
                PRIVATE_DOWNLOADS.with(|d| d.borrow_mut().insert(item.id()));
            }
            let name = suggested_name.map(|n| n.to_string()).unwrap_or_default();
            let path = unique_path(&downloads_dir(), &name);
            if debug() {
                eprintln!("[download] start id={} -> {}", item.id(), path.display());
            }
            // Straight to the folder, no dialog: the sidebar shows it, not Chromium's bubble.
            cb.cont(Some(&CefString::from(path.to_string_lossy().as_ref())), 0);
            let _ = self.key;
            1
        }
        fn on_download_updated(&self, _browser: Option<&mut Browser>, item: Option<&mut DownloadItem>, callback: Option<&mut DownloadItemCallback>) {
            let Some(item) = item else { return };
            let id = item.id();
            let state = if item.is_complete() != 0 {
                DownloadState::Done
            } else if item.is_canceled() != 0 {
                DownloadState::Canceled
            } else if item.is_interrupted() != 0 {
                DownloadState::Failed
            } else if item.is_paused() != 0 {
                DownloadState::Paused
            } else {
                DownloadState::Going
            };
            if matches!(state, DownloadState::Going | DownloadState::Paused) {
                if let Some(cb) = callback {
                    DOWNLOADS.with(|d| d.borrow_mut().insert(id, cb.clone()));
                }
                // The page it came from stays awake while it runs (see `ask_busy`).
                DOWNLOAD_TABS.lock().unwrap().insert(id, key_of(&self.key));
            } else {
                DOWNLOADS.with(|d| d.borrow_mut().remove(&id));
                DOWNLOAD_TABS.lock().unwrap().remove(&id);
            }
            let path = CefString::from(&item.full_path()).to_string();
            let name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| CefString::from(&item.suggested_file_name()).to_string());
            // A private page's download never tells the app where it came from: the file is the
            // person's, the address is not kept ("Retry" is not offered for it).
            let private = PRIVATE_DOWNLOADS.with(|d| d.borrow().contains(&id));
            let url = if private { String::new() } else { CefString::from(&item.original_url()).to_string() };
            emit(Event::Download(Download { id, name, path, received: item.received_bytes(), total: item.total_bytes().max(0), speed: item.current_speed(), state, url, private }));
            // Chrome opens its download bubble over the page as a download starts and ends; the
            // sidebar shows it instead. No setting turns the bubble off in this CEF, so it is
            // ordered out as it appears.
            #[cfg(target_os = "macos")]
            for ms in [0, 16, 40, 80, 150, 250, 400, 900, 1600, 2500, 4000, 6500] {
                mac::on_main_after(ms, hide_download_bubbles);
            }
        }
    }
}

extern "C" fn hide_download_bubbles(_: *mut c_void) {
    // Chrome hangs the bubble on whichever of its windows is active: a tab's, or the extension
    // popup panel's. Every window of the app is checked.
    #[cfg(target_os = "macos")]
    if mac::hide_download_bubbles() && debug() {
        eprintln!("[download] hid Chromium's bubble");
    }
}

fn debug() -> bool {
    std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty())
}

wrap_display_handler! {
    struct LointainDisplay {
        key: SharedKey,
    }
    impl DisplayHandler {
        fn on_address_change(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, url: Option<&CefString>) {
            let key = key_of(&self.key);
            if key == POPOVER {
                if debug() && frame.map(|f| f.is_main() != 0).unwrap_or(false) {
                    eprintln!("[popover] url {}", url.map(|u| u.to_string()).unwrap_or_default());
                }
                return;
            }
            if key == POPUP {
                return;
            }
            let main = frame.map(|f| f.is_main() != 0).unwrap_or(false);
            if key == ANCHOR {
                if main && let (Some(b), Some(u)) = (_browser, url) {
                    handoff_shadow_tab(b, &u.to_string());
                }
                return;
            }
            if key == STRAY {
                if main && let (Some(b), Some(u)) = (_browser, url) {
                    adopt_stray(b, &u.to_string());
                }
                return;
            }
            if main {
                let u = url.map(|u| u.to_string()).unwrap_or_default();
                mirror_url_to_shadow(key, &u);
                emit(Event::Url(key, u));
                if let Some(b) = _browser {
                    sync_tab_zoom(key, b);
                }
            }
        }
        fn on_cursor_change(&self, _browser: Option<&mut Browser>, cursor: *mut u8, _type: CursorType, _custom: Option<&CursorInfo>) -> ::std::os::raw::c_int {
            let key = key_of(&self.key);
            #[cfg(target_os = "macos")]
            if key != POPOVER && key != POPUP && key != STRAY && key != ANCHOR {
                mac::page_cursor(cursor.cast());
            }
            // Chromium still sets it itself whenever the page's window is key.
            0
        }
        fn on_title_change(&self, browser: Option<&mut Browser>, title: Option<&CefString>) {
            let key = key_of(&self.key);
            let title = title.map(|t| t.to_string()).unwrap_or_default();
            if key == POPOVER {
                if debug() {
                    eprintln!("[popover] title {title}");
                }
                return;
            }
            if key == ANCHOR {
                return;
            }
            if key == POPUP {
                // A popup's window says what it is and where it really is: "Sign in — github.com".
                if let Some(b) = browser {
                    let url = b.main_frame().map(|f| CefString::from(&f.url()).to_string()).unwrap_or_default();
                    let host = url.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or("").to_string();
                    let line = match (title.is_empty() || title == host, host.is_empty()) {
                        (true, _) => host,
                        (false, true) => title.clone(),
                        (false, false) => format!("{title} — {host}"),
                    };
                    if let Some(w) = browser_view_get_for_browser(Some(b)).and_then(|v| v.window()) {
                        w.set_title(Some(&CefString::from(line.as_str())));
                    }
                }
                return;
            }
            if title.starts_with("BENCH:") && std::env::var_os("LOINTAIN_PERF").is_some() {
                eprintln!("perf: page {}", &title[6..]);
            }
            emit(Event::Title(key, title));
        }
        fn on_favicon_urlchange(&self, _browser: Option<&mut Browser>, icon_urls: Option<&mut CefStringList>) {
            let key = key_of(&self.key);
            if key == POPOVER || key == POPUP || key == ANCHOR {
                return;
            }
            if let Some(list) = icon_urls {
                if let Some(u) = list.clone().into_iter().next() {
                    if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) {
                        eprintln!("[favicon] url {u}");
                    }
                    emit(Event::Favicon(key, u.to_string()));
                }
            }
        }
        fn on_media_access_change(&self, _browser: Option<&mut Browser>, has_video_access: ::std::os::raw::c_int, has_audio_access: ::std::os::raw::c_int) {
            let key = key_of(&self.key);
            // A page using the camera or the microphone (a call) is busy: kept for `ask_busy`.
            if key == POPOVER || key == POPUP || key == STRAY {
                return;
            }
            let using = has_video_access != 0 || has_audio_access != 0;
            if debug() {
                eprintln!("[media] tab={} camera={} microphone={}", key, has_video_access != 0, has_audio_access != 0);
            }
            let mut tabs = MEDIA_ACCESS.lock().unwrap();
            if using {
                tabs.insert(key);
            } else {
                tabs.remove(&key);
            }
        }
        fn on_auto_resize(&self, _browser: Option<&mut Browser>, new_size: Option<&Size>) -> i32 {
            if key_of(&self.key) != POPOVER {
                return 0;
            }
            if let Some(sz) = new_size {
                popover_resized(sz.width, sz.height);
            }
            1
        }
        fn on_console_message(
            &self,
            _browser: Option<&mut Browser>,
            level: LogSeverity,
            message: Option<&CefString>,
            source: Option<&CefString>,
            line: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            if debug() {
                let msg = message.map(|m| m.to_string()).unwrap_or_default();
                let src = source.map(|s| s.to_string()).unwrap_or_default();
                eprintln!("[console key={} {:?}] {src}:{line} {msg}", key_of(&self.key), level);
            }
            0
        }
        fn on_status_message(&self, _browser: Option<&mut Browser>, value: Option<&CefString>) {
            let key = key_of(&self.key);
            if key == POPOVER || key == POPUP || key == STRAY || key == ANCHOR || is_preview_key(key) {
                return;
            }
            let url = value.map(|v| v.to_string()).unwrap_or_default();
            let changed = LAST_LINK_STATUS.with(|m| {
                let mut m = m.borrow_mut();
                if url.is_empty() {
                    m.remove(&key).is_some()
                } else if m.get(&key).is_some_and(|prev| prev == &url) {
                    false
                } else {
                    m.insert(key, url.clone());
                    true
                }
            });
            if !changed {
                return;
            }
            #[cfg(target_os = "macos")]
            let pointer = if url.is_empty() { None } else { mac::pointer_in_parent_top_left() };
            #[cfg(not(target_os = "macos"))]
            let pointer = None;
            emit(Event::LinkStatus { tab: key, url, pointer });
        }
    }
}

fn map_disposition(d: WindowOpenDisposition) -> lointain_core::link_preview::NavigationDisposition {
    use lointain_core::link_preview::NavigationDisposition as N;
    if d == WindowOpenDisposition::CURRENT_TAB {
        N::CurrentTab
    } else if d == WindowOpenDisposition::NEW_FOREGROUND_TAB {
        N::NewForegroundTab
    } else if d == WindowOpenDisposition::NEW_BACKGROUND_TAB {
        N::NewBackgroundTab
    } else if d == WindowOpenDisposition::NEW_WINDOW {
        N::NewWindow
    } else if d == WindowOpenDisposition::NEW_POPUP {
        N::NewPopup
    } else {
        N::Other
    }
}

fn current_modifiers() -> lointain_core::link_preview::ClickModifiers {
    #[cfg(target_os = "macos")]
    return mac::current_modifiers();
    #[cfg(not(target_os = "macos"))]
    lointain_core::link_preview::ClickModifiers::default()
}

wrap_life_span_handler! {
    struct LointainLifeSpan {
        key: SharedKey,
    }
    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: i32,
            target_url: Option<&CefString>,
            target_frame_name: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            user_gesture: i32,
            popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut i32>,
        ) -> i32 {
            let key = key_of(&self.key);
            let url = target_url.map(|u| u.to_string()).unwrap_or_default();
            let frame_name = target_frame_name.map(|n| n.to_string()).unwrap_or_default();
            let unnamed_blank = frame_name.is_empty() || frame_name.eq_ignore_ascii_case("_blank");
            // SPAs (e.g. ticket and invoice portals) open an unnamed blank tab synchronously in a
            // click handler (`window.open("", "_blank")` or `window.open("about:blank", "_blank")`),
            // fetch a PDF with auth headers, and then navigate `w.location.href = blobUrl`.
            // Cancelling `about:blank` makes `window.open` return `null` and breaks that flow.
            // Let Chromium create the window under `STRAY` so `window.open` returns a real handle;
            // once the page navigates it off `about:blank`, `adopt_stray` opens it as a Lointain
            // tab and closes the temporary window. Named targets (e.g. form POSTs to `pay`) stay
            // untouched.
            if is_spa_placeholder_url(&url)
                && unnamed_blank
                && target_disposition != WindowOpenDisposition::NEW_POPUP
            {
                NEXT_POPUP_STRAY.with(|s| s.set(true));
                if let Some(c) = client {
                    *c = Some(LointainClient::new(shared_key(STRAY)));
                }
                return 0;
            }
            // A real popup (window.open with a size: "Sign in with Google", payment and OAuth
            // windows) opens as its own small window and keeps `window.opener`, so it can report
            // back to the page and close itself. Links and plain window.open become tabs.
            if target_disposition == WindowOpenDisposition::NEW_POPUP {
                NEXT_POPUP_STRAY.with(|s| s.set(false));
                let size = popup_features.map(|f| {
                    let w = if f.width_set != 0 { f.width } else { 0 };
                    let h = if f.height_set != 0 { f.height } else { 0 };
                    (w, h)
                });
                NEXT_POPUP_SIZE.with(|s| s.set(size.unwrap_or((0, 0))));
                if let Some(c) = client {
                    // Its own client, so its title and closing never reach the tab that opened it.
                    *c = Some(LointainClient::new(shared_key(POPUP)));
                }
                return 0;
            }
            // Inside a Link Preview or lightweight window, plain target=_blank web links navigate
            // inside the preview itself instead of spawning a surprise background tab.
            if is_preview_key(key)
                && target_disposition == WindowOpenDisposition::NEW_FOREGROUND_TAB
                && current_modifiers().is_plain()
                && lointain_core::link_preview::is_web_url(&url)
            {
                if let Some(f) = browser.and_then(|b| b.main_frame()) {
                    f.load_url(Some(&CefString::from(url.as_str())));
                }
                return 1;
            }
            let source_url = browser
                .as_deref()
                .and_then(|b| b.main_frame())
                .map(|f| CefString::from(&f.url()).to_string())
                .unwrap_or_default();
            let private = browser.is_some_and(in_private);
            if !is_preview_key(key) && key != POPOVER && key != POPUP && key != STRAY {
                let source_kind = if is_pinned_tab(key) {
                    lointain_core::link_preview::SourceTabKind::Pinned
                } else {
                    lointain_core::link_preview::SourceTabKind::Regular
                };
                let req = lointain_core::link_preview::LinkRequest {
                    source_kind,
                    source_url: &source_url,
                    target_url: &url,
                    disposition: map_disposition(target_disposition),
                    modifiers: current_modifiers(),
                    user_gesture: user_gesture != 0,
                    is_redirect: false,
                    is_link_transition: true,
                    is_get_or_head: true,
                    is_main_frame: true,
                    is_spa_placeholder: is_spa_placeholder_url(&url),
                    from_context_menu: false,
                };
                if lointain_core::link_preview::route_link(&req) == lointain_core::link_preview::LinkRoute::Preview {
                    emit(Event::LinkPreview { from: key, url, private });
                    return 1;
                }
            }
            let foreground = target_disposition != WindowOpenDisposition::NEW_BACKGROUND_TAB;
            // Which side of the private line the asking page is on, from its own profile: the
            // app places the new tab by this, never by the space on screen.
            emit(Event::OpenTab { from: key, url, foreground, private });
            1
        }
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let key = key_of(&self.key);
            if key == ANCHOR {
                ANCHOR_PENDING.with(|p| p.set(false));
                if let Some(b) = browser {
                    let is_initial = ANCHOR_WIN.with(|a| a.borrow().is_none());
                    if is_initial {
                        #[cfg(target_os = "macos")]
                        let ns = b.host().and_then(|h| mac::window_of_view(h.window_handle()));
                        #[cfg(target_os = "macos")]
                        {
                            if let Some(n) = ns.as_ref() {
                                mac::set_visible(n, false);
                            }
                            for ms in [0, 16, 50, 150, 400] {
                                mac::on_main_after(ms, keep_anchor_hidden);
                            }
                        }
                        if debug() {
                            #[cfg(target_os = "macos")]
                            eprintln!("[anchor] initial ready id={} ns_some={} vis={:?}", b.identifier(), ns.is_some(), ns.as_ref().map(|n| n.isVisible()));
                        }
                        ANCHOR_WIN.with(|a| *a.borrow_mut() = Some(AnchorWin { browser: b.clone(), ns }));
                    } else {
                        // Keep the anchor window hidden even when Chromium opens a new tab inside it.
                        #[cfg(target_os = "macos")]
                        for ms in [0, 16, 50, 150] {
                            mac::on_main_after(ms, keep_anchor_hidden);
                        }
                        if let Some(u) = b.main_frame().map(|f| CefString::from(&f.url()).to_string()) {
                            handoff_shadow_tab(b, &u);
                        }
                    }
                }
                return;
            }
            // A private page's popup window (a sign-in) closes when private browsing ends.
            if key == POPUP
                && let Some(b) = browser.as_deref()
                && in_private(&mut b.clone())
            {
                PRIVATE_POPUPS.with(|p| p.borrow_mut().push(b.clone()));
            }
            if key == POPOVER
                && let Some(h) = browser.as_deref().and_then(|b| b.host())
            {
                // Chrome sizes a popup to its page, from 25x25 to 800x600.
                h.set_auto_resize_enabled(1, Some(&Size { width: 25, height: 25 }), Some(&Size { width: 800, height: 600 }));
            }
            if key != POPUP && key != POPOVER && key != STRAY
                && let Some(h) = browser.and_then(|b| b.host())
            {
                if PENDING_MUTE.with(|m| m.borrow().get(&key).copied()).unwrap_or(false) {
                    h.set_audio_muted(1);
                }
                subscribe_audio_events(key, &h);
            }
        }
        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            let key = key_of(&self.key);
            if key == POPOVER {
                popover_gone();
                return;
            }
            if key == ANCHOR {
                let closing_id = _browser.map(|b| b.identifier());
                let is_initial = ANCHOR_WIN.with(|a| a.borrow().as_ref().is_some_and(|w| Some(w.browser.identifier()) == closing_id));
                if is_initial {
                    ANCHOR_WIN.with(|a| *a.borrow_mut() = None);
                    ANCHOR_PENDING.with(|p| p.set(false));
                } else if let Some(sid) = closing_id {
                    ADOPTED_SHADOWS.with(|s| s.borrow_mut().remove(&sid));
                    if let Some(lointain_key) = TAB_BY_SHADOW.with(|m| m.borrow_mut().remove(&sid)) {
                        SHADOW_BY_TAB.with(|m| m.borrow_mut().remove(&lointain_key));
                        if debug() {
                            eprintln!("[shadow] extension closed shadow id={sid} -> closing Lointain tab {lointain_key}");
                        }
                        close_tab(lointain_key);
                        emit(Event::Closed(lointain_key));
                    }
                }
                return;
            }
            if key == STRAY || key == POPUP {
                return;
            }
            clear_tab_audio(key, false);
            PENDING_MUTE.with(|m| m.borrow_mut().remove(&key));
            AUDIO_CDP_REG.with(|r| r.borrow_mut().remove(&key));
            TAB_ZOOM.with(|z| z.borrow_mut().remove(&key));
            emit(Event::Closed(key));
        }
    }
}

wrap_request_handler! {
    struct LointainRequests {
        key: SharedKey,
    }
    impl RequestHandler {
        fn on_before_browse(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            user_gesture: ::std::os::raw::c_int,
            is_redirect: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            let key = key_of(&self.key);
            if is_preview_key(key) || key == POPOVER || key == POPUP || key == STRAY {
                return 0;
            }
            let (Some(frame), Some(request)) = (frame, request) else { return 0 };
            let is_main = frame.is_main() != 0;
            if !is_main || user_gesture == 0 || is_redirect != 0 {
                return 0;
            }
            let target_url = CefString::from(&request.url()).to_string();
            let method = CefString::from(&request.method()).to_string();
            let is_get_or_head = method.eq_ignore_ascii_case("GET") || method.eq_ignore_ascii_case("HEAD");
            let tt_raw: u32 = request.transition_type().get_raw() as u32;
            let source_type = tt_raw & (cef::sys::cef_transition_type_t::TT_SOURCE_MASK as u32);
            let is_redirect_flag = (tt_raw & (cef::sys::cef_transition_type_t::TT_IS_REDIRECT_MASK as u32)) != 0;
            let is_link_transition = source_type == (cef::sys::cef_transition_type_t::TT_LINK as u32) && !is_redirect_flag;
            let source_url = CefString::from(&frame.url()).to_string();
            let source_kind = if is_pinned_tab(key) {
                lointain_core::link_preview::SourceTabKind::Pinned
            } else {
                lointain_core::link_preview::SourceTabKind::Regular
            };
            let req = lointain_core::link_preview::LinkRequest {
                source_kind,
                source_url: &source_url,
                target_url: &target_url,
                disposition: lointain_core::link_preview::NavigationDisposition::CurrentTab,
                modifiers: current_modifiers(),
                user_gesture: true,
                is_redirect: false,
                is_link_transition,
                is_get_or_head,
                is_main_frame: true,
                is_spa_placeholder: is_spa_placeholder_url(&target_url),
                from_context_menu: false,
            };
            if lointain_core::link_preview::route_link(&req) == lointain_core::link_preview::LinkRoute::Preview {
                let private = browser.is_some_and(in_private);
                emit(Event::LinkPreview { from: key, url: target_url, private });
                return 1;
            }
            0
        }
        fn on_open_urlfrom_tab(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            target_url: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            user_gesture: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            let key = key_of(&self.key);
            if is_preview_key(key) || key == POPOVER || key == POPUP || key == STRAY {
                return 0;
            }
            let Some(target) = target_url.map(|u| u.to_string()) else { return 0 };
            let is_main = frame.as_deref().map(|f| f.is_main() != 0).unwrap_or(true);
            let source_url = frame
                .map(|f| CefString::from(&f.url()).to_string())
                .or_else(|| browser.as_deref().and_then(|b| b.main_frame()).map(|f| CefString::from(&f.url()).to_string()))
                .unwrap_or_default();
            let source_kind = if is_pinned_tab(key) {
                lointain_core::link_preview::SourceTabKind::Pinned
            } else {
                lointain_core::link_preview::SourceTabKind::Regular
            };
            let req = lointain_core::link_preview::LinkRequest {
                source_kind,
                source_url: &source_url,
                target_url: &target,
                disposition: map_disposition(target_disposition),
                modifiers: current_modifiers(),
                user_gesture: user_gesture != 0,
                is_redirect: false,
                is_link_transition: true,
                is_get_or_head: true,
                is_main_frame: is_main,
                is_spa_placeholder: is_spa_placeholder_url(&target),
                from_context_menu: false,
            };
            if lointain_core::link_preview::route_link(&req) == lointain_core::link_preview::LinkRoute::Preview {
                let private = browser.is_some_and(in_private);
                emit(Event::LinkPreview { from: key, url: target, private });
                return 1;
            }
            0
        }
        fn on_render_process_terminated(&self, _browser: Option<&mut Browser>, status: TerminationStatus, error_code: i32, error_string: Option<&CefString>) {
            let key = key_of(&self.key);
            if key == POPOVER {
                close_popover();
                return;
            }
            if key == POPUP || key == STRAY {
                return;
            }
            clear_tab_audio(key, true);
            emit(Event::Crashed(key));
            emit(Event::CrashedDetail {
                tab: key,
                status: termination_status_summary(status).to_string(),
                code: error_code,
                error: error_string.map(|s| s.to_string()).unwrap_or_default(),
            });
        }
    }
}

wrap_load_handler! {
    struct LointainLoad {
        key: SharedKey,
    }
    impl LoadHandler {
        fn on_loading_state_change(&self, browser: Option<&mut Browser>, is_loading: i32, can_go_back: i32, can_go_forward: i32) {
            let key = key_of(&self.key);
            // Chromium skips the address-change call for some pages (plain http after an
            // https-first try, certificate error pages): when a load ends, the main frame's
            // address is the truth.
            if key == STRAY {
                if let Some(b) = browser
                    && let Some(u) = b.main_frame().map(|f| CefString::from(&f.url()).to_string())
                {
                    adopt_stray(b, &u);
                }
                return;
            }
            if key == POPOVER {
                if debug() {
                    let u = browser.and_then(|b| b.main_frame()).map(|f| CefString::from(&f.url()).to_string()).unwrap_or_default();
                    eprintln!("[popover] loading={} url={u}", is_loading != 0);
                }
                return;
            }
            if key == ANCHOR {
                if let Some(b) = browser
                    && let Some(u) = b.main_frame().map(|f| CefString::from(&f.url()).to_string())
                {
                    handoff_shadow_tab(b, &u);
                }
                return;
            }
            if key == POPUP {
                return;
            }
            if is_loading == 0
                && let Some(b) = browser.as_deref()
            {
                if let Some(u) = b.main_frame().map(|f| CefString::from(&f.url()).to_string())
                    && !u.is_empty()
                    && !u.starts_with("chrome-error:")
                {
                    emit(Event::Url(key, u));
                }
                sync_tab_zoom(key, b);
            }
            emit(Event::Loading { tab: key, loading: is_loading != 0, back: can_go_back != 0, forward: can_go_forward != 0, secure: secure(key) });
        }
        fn on_load_start(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, _transition_type: TransitionType) {
            let key = key_of(&self.key);
            if key != POPOVER && key != POPUP && key != STRAY
                && frame.map(|f| f.is_main() != 0).unwrap_or(false)
            {
                clear_tab_audio(key, true);
            }
        }
        fn on_load_end(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, http_status_code: i32) {
            let key = key_of(&self.key);
            if key == POPOVER || key == POPUP || key == ANCHOR {
                return;
            }
            if http_status_code > 0 && frame.map(|f| f.is_main() != 0).unwrap_or(false) {
                emit(Event::Loaded(key));
                if let Some(b) = _browser {
                    sync_tab_zoom(key, b);
                }
            }
        }
        fn on_load_error(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, error_code: Errorcode, error_text: Option<&CefString>, failed_url: Option<&CefString>) {
            let key = key_of(&self.key);
            if key == POPOVER || key == POPUP || key == STRAY || key == ANCHOR || !frame.map(|f| f.is_main() != 0).unwrap_or(false) {
                return;
            }
            let code = error_code.get_raw() as i32;
            let text = error_text.map(|s| s.to_string()).unwrap_or_default();
            if is_ignored_load_error(code, &text) {
                return;
            }
            let url = failed_url.map(|u| u.to_string()).unwrap_or_default();
            let error = error_code_name(code, &text);
            emit(Event::LoadFailed(key, url.clone()));
            emit(Event::LoadFailedDetail { tab: key, url, code, error });
        }
    }
}

wrap_find_handler! {
    struct LointainFind {
        key: SharedKey,
    }
    impl FindHandler {
        fn on_find_result(
            &self,
            _browser: Option<&mut Browser>,
            _identifier: i32,
            count: i32,
            _selection_rect: Option<&Rect>,
            active_match_ordinal: i32,
            final_update: i32,
        ) {
            emit(Event::Found { tab: key_of(&self.key), count: count.max(0) as u32, active: active_match_ordinal.max(0) as u32, last: final_update != 0 });
        }
    }
}

wrap_focus_handler! {
    struct LointainFocus {
        key: SharedKey,
    }
    impl FocusHandler {
        fn on_got_focus(&self, browser: Option<&mut Browser>) {
            let key = key_of(&self.key);
            if key == POPOVER {
                return;
            }
            if let Some(b) = browser {
                sync_tab_zoom(key, b);
            }
            emit(Event::PageFocused(key));
        }
    }
}

const CMD: u32 = 128;
const SHIFT: u32 = 2;
const CTRL: u32 = 4;
const ALT: u32 = 8;

/// The browser's own shortcut for a page key event (Windows key code, Chromium's modifier bits),
/// from the table [`set_page_keys`] gave.
pub fn shortcut_for(code: i32, mods: u32) -> Option<String> {
    let mods = mods & (CMD | SHIFT | CTRL | ALT);
    PAGE_KEYS.lock().unwrap().iter().find(|(c, m, _)| *c == code && *m == mods).map(|(_, _, id)| id.clone())
}

wrap_keyboard_handler! {
    struct LointainKeys {
        key: SharedKey,
    }
    impl KeyboardHandler {
        fn on_pre_key_event(&self, browser: Option<&mut Browser>, event: Option<&KeyEvent>, _os_event: *mut u8, _is_shortcut: Option<&mut i32>) -> i32 {
            let key = key_of(&self.key);
            let Some(e) = event else { return 0 };
            if debug() {
                eprintln!("[key] page={} type={:?} code={:#x} mods={}", key, e.type_, e.windows_key_code, e.modifiers);
            }
            if e.type_ != KeyEventType::RAWKEYDOWN {
                return 0;
            }
            if key == POPOVER {
                // Escape, ⌘W or the popup's own key closes the extension popup. Any other browser
                // key closes it too and then does its job (⌘T opens the bar, ⌘2 goes to a tab);
                // the rest are the popup's.
                if e.windows_key_code == 0x1B {
                    close_popover();
                    return 1;
                }
                return match shortcut_for(e.windows_key_code, e.modifiers) {
                    Some(id) => {
                        close_popover();
                        if id != "tab.close" && id != "extension.popup" {
                            emit(Event::Shortcut(id));
                        }
                        1
                    }
                    None => 0,
                };
            }
            if key == POPUP {
                // In a popup, ⌘W closes the popup; the browser's own keys stay with the browser.
                if shortcut_for(e.windows_key_code, e.modifiers).as_deref() == Some("tab.close") {
                    if let Some(h) = browser.and_then(|b| b.host()) {
                        h.close_browser(0);
                    }
                    return 1;
                }
                return 0;
            }
            // In a Link Preview or lightweight external window, Escape or ⌘W dismisses the
            // preview without closing the originating browser tab.
            if is_preview_key(key) {
                if (e.windows_key_code == 0x1B && (e.modifiers & (CMD | CTRL | ALT)) == 0)
                    || shortcut_for(e.windows_key_code, e.modifiers).as_deref() == Some("tab.close")
                {
                    emit(Event::LinkPreviewEscape { key });
                    return 1;
                }
                return 0;
            }
            // Plain Escape while the Back/Forward history popover is open above a focused CEF page
            // dismisses it instead of leaking to the web page.
            if e.windows_key_code == 0x1B && (e.modifiers & (CMD | CTRL | ALT)) == 0 && nav_history_open() {
                emit(Event::NavHistoryDismiss);
                return 1;
            }
            // Plain Escape while the zoom popover is open above/beside a focused CEF page
            // dismisses it instead of leaking to the web page.
            if e.windows_key_code == 0x1B && (e.modifiers & (CMD | CTRL | ALT)) == 0 && zoom_popover_open() {
                emit(Event::ZoomDismiss);
                return 1;
            }
            // Plain Escape while the floating sidebar peek card is visible above a focused CEF page
            // dismisses peek (or its nested sidebar overlay) instead of leaking to the web page.
            if e.windows_key_code == 0x1B && (e.modifiers & (CMD | CTRL | ALT)) == 0 && peek_card_visible() {
                emit(Event::Peek(PeekSignal::Escape));
                return 1;
            }
            // While the lightweight Ctrl+Tab switcher is armed or visible above a focused CEF page,
            // intercept navigation, commit, and cancel keys so they never leak to the web page.
            if switcher_active() {
                let no_cmd_alt = (e.modifiers & (CMD | ALT)) == 0;
                if e.windows_key_code == 0x1B && no_cmd_alt {
                    set_switcher_active(false);
                    emit(Event::SwitcherCancel);
                    return 1;
                }
                if e.windows_key_code == 0x0D && no_cmd_alt {
                    set_switcher_active(false);
                    emit(Event::SwitcherCommit);
                    return 1;
                }
                if matches!(e.windows_key_code, 0x25 | 0x26) && no_cmd_alt {
                    emit(Event::SwitcherStep { reverse: true });
                    return 1;
                }
                if matches!(e.windows_key_code, 0x27 | 0x28) && no_cmd_alt {
                    emit(Event::SwitcherStep { reverse: false });
                    return 1;
                }
                if e.windows_key_code == 0x09 && no_cmd_alt {
                    emit(Event::SwitcherStep { reverse: (e.modifiers & SHIFT) != 0 });
                    return 1;
                }
            }
            // Ctrl+Tab / Ctrl+Shift+Tab invokes the lightweight MRU tab switcher when bound to
            // tab.next / tab.prev (keeping Cmd+Opt+Down/Up as direct sidebar-order cycling).
            if e.windows_key_code == 0x09
                && (e.modifiers & CTRL) != 0
                && (e.modifiers & (CMD | ALT)) == 0
                && matches!(shortcut_for(e.windows_key_code, e.modifiers).as_deref(), Some("tab.next" | "tab.prev"))
            {
                set_switcher_active(true);
                emit(Event::SwitcherStep { reverse: (e.modifiers & SHIFT) != 0 });
                return 1;
            }
            match shortcut_for(e.windows_key_code, e.modifiers) {
                Some(s) => {
                    emit(Event::Shortcut(s));
                    1
                }
                None => 0,
            }
        }
    }
}

wrap_browser_view_delegate! {
    struct LointainBrowserViewDelegate {
        key: TabKey,
    }
    impl ViewDelegate {
        fn on_theme_changed(&self, view: Option<&mut View>) {
            // On every theme change (a dark Mac, a dark page scheme) CEF swaps the view's
            // background for the theme's grey, and a page with no background of its own shows
            // through as black text on dark grey. Keep it white, as the web expects; pages that
            // support dark mode paint their own.
            if let Some(v) = view {
                v.set_background_color(0xFF_FF_FF_FF);
            }
        }
    }
    impl BrowserViewDelegate {
        fn browser_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::CHROME
        }
        fn chrome_toolbar_type(&self, browser_view: Option<&mut BrowserView>) -> ChromeToolbarType {
            // A popup shows Chromium's own address bar, so a sign-in form says where it is.
            if self.key == POPUP || browser_view.and_then(|v| v.browser()).is_some_and(|b| b.is_popup() != 0) {
                return ChromeToolbarType::LOCATION;
            }
            match std::env::var("LOINTAIN_TOOLBAR").as_deref() {
                Ok("normal") => ChromeToolbarType::NORMAL,
                Ok("location") => ChromeToolbarType::LOCATION,
                _ => ChromeToolbarType::NONE,
            }
        }
        fn on_popup_browser_view_created(&self, _bv: Option<&mut BrowserView>, popup: Option<&mut BrowserView>, _is_devtools: i32) -> i32 {
            // Sign-in popups, DevTools and extension windows get their own framed window;
            // temporary `STRAY` placeholders (`about:blank`, `loading.html`) stay hidden off-screen
            // until `adopt_stray` opens their real target URL in a Lointain tab.
            let key = if NEXT_POPUP_STRAY.with(|s| s.replace(false)) { STRAY } else { POPUP };
            let mut wdel = LointainWindowDelegate::new(key, RefCell::new(popup.cloned()));
            window_create_top_level(Some(&mut wdel));
            1
        }
    }
}

wrap_window_delegate! {
    struct LointainWindowDelegate {
        key: TabKey,
        view: RefCell<Option<BrowserView>>,
    }
    impl ViewDelegate {}
    impl PanelDelegate {}
    impl WindowDelegate {
        fn on_window_created(&self, window: Option<&mut Window>) {
            let (Some(window), Some(view)) = (window, self.view.borrow().clone()) else { return };
            let mut v = View::from(&view);
            window.add_child_view(Some(&mut v));
            if !HIDDEN.load(Ordering::SeqCst) && self.key != STRAY {
                window.show();
            }
        }
        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            *self.view.borrow_mut() = None;
        }
        fn on_window_activation_changed(&self, _window: Option<&mut Window>, active: i32) {
            // The popup is a dropdown: clicking anywhere else closes it, as Chrome's does.
            if self.key == POPOVER && active == 0 {
                #[cfg(target_os = "macos")]
                mac::on_main_after(0, close_popover_soon);
            }
        }
        fn with_standard_window_buttons(&self, _window: Option<&mut Window>) -> i32 {
            // Popups get close, minimise and zoom buttons; tab windows have none.
            (self.key == POPUP) as i32
        }
        fn is_frameless(&self, _window: Option<&mut Window>) -> i32 {
            // Tab windows are frameless; popups (devtools, extension windows) get a frame.
            (self.key != POPUP) as i32
        }
        fn can_resize(&self, _window: Option<&mut Window>) -> i32 {
            // Only standalone popups (devtools, sign-in, extension windows) are user-resizable;
            // tab and popover child windows are sized by Lointain so macOS never puts native
            // resize borders over the split divider or lets a user drag a page out of its card.
            (self.key == POPUP) as i32
        }
        fn initial_bounds(&self, _window: Option<&mut Window>) -> Rect {
            if self.key == POPUP {
                let (w, h) = NEXT_POPUP_SIZE.with(|s| s.replace((0, 0)));
                let (w, h) = if w > 0 && h > 0 { (w.clamp(320, 1400), h.clamp(240, 1000)) } else { (900, 700) };
                // Centred over the browser window, as Chrome places a sign-in popup.
                let (cx, cy) = parent().map(|p| { let f = p.frame(); ((f.origin.x + f.size.width / 2.0) as i32, (f.origin.y + f.size.height / 2.0) as i32) }).unwrap_or((w / 2 + 200, h / 2 + 200));
                let screen_h = parent().and_then(|p| p.screen()).map(|s| s.frame().size.height as i32).unwrap_or(1000);
                Rect { x: cx - w / 2, y: screen_h - cy - h / 2, width: w, height: h }
            } else {
                Rect { x: -30000, y: 0, width: 800, height: 600 }
            }
        }
        fn window_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::CHROME
        }
        fn can_close(&self, _window: Option<&mut Window>) -> i32 {
            let view = self.view.borrow();
            match view.as_ref().and_then(|v| v.browser()).and_then(|b| b.host()) {
                Some(h) => h.try_close_browser(),
                None => 1,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page keys and the event queue are globals: tests that use them take turns.
    static KEYS: Mutex<()> = Mutex::new(());

    #[test]
    fn page_keys_match_exactly_and_ignore_lock_bits() {
        let _turn = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        set_page_keys(vec![('T' as i32, CMD, "bar.open".into()), ('T' as i32, CMD | SHIFT, "tab.reopen".into())]);
        assert_eq!(shortcut_for('T' as i32, CMD).as_deref(), Some("bar.open"));
        assert_eq!(shortcut_for('T' as i32, CMD | 1 | 256).as_deref(), Some("bar.open"));
        assert_eq!(shortcut_for('T' as i32, CMD | SHIFT).as_deref(), Some("tab.reopen"));
        assert_eq!(shortcut_for('T' as i32, CMD | ALT), None);
        assert_eq!(shortcut_for('T' as i32, 0), None);
    }

    /// The page's answer to "is anything playing?": only a boolean counts; a script that threw
    /// or an answer of another shape is no answer.
    #[test]
    fn the_playing_answer_is_read_from_a_runtime_evaluate_result() {
        assert_eq!(page_says_playing(r#"{"result":{"type":"boolean","value":true}}"#), Some(true));
        assert_eq!(page_says_playing(r#"{"result":{"type":"boolean","value":false}}"#), Some(false));
        assert_eq!(page_says_playing(r#"{"result":{"type":"object","subtype":"error"},"exceptionDetails":{"text":"Uncaught"}}"#), None);
        assert_eq!(page_says_playing(r#"{"result":{"type":"boolean","value":false},"exceptionDetails":{}}"#), None);
        assert_eq!(page_says_playing(r#"{"result":{"type":"string","value":"false"}}"#), None);
        assert_eq!(page_says_playing("{}"), None);
        assert_eq!(page_says_playing("not json"), None);
        // The question reaches the page's own frames and reports media that is not paused.
        assert!(PLAYING_JS.contains("video, audio") && PLAYING_JS.contains("!m.paused && !m.ended") && PLAYING_JS.contains("contentDocument"));
    }

    /// The busy answer errs on the side of awake: busy unless the page clearly said nothing is
    /// playing. A tab with no page is not busy, and a question asked again drops the one before.
    #[test]
    fn a_page_is_busy_unless_it_clearly_says_nothing_plays() {
        let _turn = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        take_events();
        let answer = |id: i32, ok: bool, text: &str| {
            assert!(handle_site_cdp_result(id, ok, text), "the answer belongs to the busy question");
            let mut got = take_events();
            assert_eq!(got.len(), 1, "{got:?}");
            got.remove(0)
        };
        let ask = |id: i32, tab: TabKey, req: u64| {
            PENDING_SITE_CDP.lock().unwrap().insert(id, SiteCdpOp::Busy { tab, req });
        };
        let (a, b, c, d) = (SITE_CDP_BASE + 900_001, SITE_CDP_BASE + 900_002, SITE_CDP_BASE + 900_003, SITE_CDP_BASE + 900_004);
        ask(a, 71, 1);
        assert_eq!(answer(a, true, r#"{"result":{"type":"boolean","value":false}}"#), Event::Busy { tab: 71, req: 1, busy: false });
        ask(b, 71, 2);
        assert_eq!(answer(b, true, r#"{"result":{"type":"boolean","value":true}}"#), Event::Busy { tab: 71, req: 2, busy: true });
        ask(c, 71, 3);
        assert_eq!(answer(c, false, r#"{"code":-32000,"message":"Cannot find context"}"#), Event::Busy { tab: 71, req: 3, busy: true });
        ask(d, 71, 4);
        assert_eq!(answer(d, true, r#"{"result":{"type":"undefined"}}"#), Event::Busy { tab: 71, req: 4, busy: true });
        // Answered once: the same id again is not a busy answer.
        assert!(!handle_site_cdp_result(a, true, "{}"));

        // A tab Chromium has no page for has nothing to keep awake.
        ask_busy(72, 9);
        assert_eq!(take_events(), vec![Event::Busy { tab: 72, req: 9, busy: false }]);

        // A page that never answered: its question is dropped when the tab closes, and a late
        // answer then says nothing.
        ask(a, 73, 5);
        ask(b, 74, 6);
        close_tab(73);
        assert!(!handle_site_cdp_result(a, true, r#"{"result":{"type":"boolean","value":false}}"#));
        assert_eq!(take_events(), vec![]);
        assert_eq!(answer(b, true, r#"{"result":{"type":"boolean","value":false}}"#), Event::Busy { tab: 74, req: 6, busy: false });
    }

    /// The camera or the microphone in use, and a running download, are remembered per tab and
    /// forgotten when the page closes or the download ends.
    #[test]
    fn calls_and_downloads_are_kept_per_tab() {
        let _turn = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        MEDIA_ACCESS.lock().unwrap().insert(81);
        assert!(MEDIA_ACCESS.lock().unwrap().contains(&81));
        close_tab(81);
        assert!(!MEDIA_ACCESS.lock().unwrap().contains(&81), "a closed page holds no camera");
        DOWNLOAD_TABS.lock().unwrap().insert(5, 82);
        assert!(DOWNLOAD_TABS.lock().unwrap().values().any(|t| *t == 82));
        DOWNLOAD_TABS.lock().unwrap().remove(&5);
    }

    #[test]
    fn spa_placeholder_urls_are_recognized() {
        assert!(is_spa_placeholder_url(""));
        assert!(is_spa_placeholder_url("about:blank"));
        assert!(is_spa_placeholder_url("https://shop.sbb.ch/customer/fr/alw/loading.html"));
        assert!(is_spa_placeholder_url("https://example.com/spinner.html?t=1"));
        assert!(!is_spa_placeholder_url("https://shop.sbb.ch/customer/fr/alw/order?orderId=123"));
        assert!(!is_spa_placeholder_url("blob:https://shop.sbb.ch/6c143fa4-057c-4f9c-aeb9-34abccb1b95e"));
        assert!(!is_spa_placeholder_url("https://example.com/report.pdf"));
    }

    #[test]
    fn command_q_quits_lointain_and_never_reaches_chromium_unless_rebound() {
        let _turn = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        let q = 'Q' as i32;
        let quits = |code, mods| {
            EVENTS.lock().unwrap().clear();
            let taken = quit_key(code, mods);
            let asked = take_events().iter().any(|e| matches!(e, Event::Shortcut(id) if id == QUIT));
            assert_eq!(taken, asked, "it asks the app to quit exactly when it takes the key");
            taken
        };
        set_page_keys(vec![]);
        assert!(quits(q, CMD));
        assert!(quits(q, CMD | 1 | 256), "lock bits do not matter");
        assert!(!quits(q, CMD | SHIFT));
        assert!(!quits(q, CMD | ALT));
        assert!(!quits(q, CTRL));
        assert!(!quits(q, 0), "a plain q is typing");
        assert!(!quits('W' as i32, CMD));
        set_page_keys(vec![(q, CMD, QUIT.into())]);
        assert!(quits(q, CMD), "bound to app.quit itself");
        set_page_keys(vec![(q, CMD, "bar.open".into())]);
        assert!(!quits(q, CMD), "keys.toml gave ⌘Q another job: the keymap has it");
        set_page_keys(vec![]);
    }

    #[test]
    fn site_origin_and_insecure_permission_guards() {
        assert_eq!(canonical_origin("https://Fieldwork.Press/docs/alps?a=1"), Some("https://fieldwork.press".into()));
        assert_eq!(canonical_origin("http://localhost:8080/app"), Some("http://localhost:8080".into()));
        assert_eq!(canonical_origin("file:///Users/me/doc.pdf"), None);
        assert_eq!(canonical_origin("lointain://settings"), None);
        assert_eq!(canonical_origin("chrome://version"), None);
        assert!(same_origin("https://Example.COM/a", "https://example.com/b"));
        assert!(!same_origin("http://example.com/a", "https://example.com/a"));
        assert!(!same_origin("https://example.com:8443/a", "https://example.com/a"));

        // Never grant Allow on insecure pages (http or invalid-cert https).
        assert!(!can_grant_permission("http://example.com", false, PermissionSetting::Allow));
        assert!(!can_grant_permission("http://example.com", true, PermissionSetting::Allow));
        assert!(!can_grant_permission("https://self-signed.test", false, PermissionSetting::Allow));
        assert!(can_grant_permission("https://fieldwork.press", true, PermissionSetting::Allow));
        assert!(can_grant_permission("http://example.com", false, PermissionSetting::Block));
        assert!(can_grant_permission("http://example.com", false, PermissionSetting::Ask));

        assert_eq!(parse_cdp_usage_bytes(r#"{"usage": 2516582.4, "quota": 10000000}"#), Some(2516582));
        assert_eq!(parse_cdp_usage_bytes(r#"{"usage": 0}"#), Some(0));
        assert_eq!(parse_cdp_usage_bytes(r#"{"usage": -5}"#), None);
        assert_eq!(parse_cdp_usage_bytes(r#"{}"#), None);

        // Origin-wide cookie matching across all paths without touching sibling domains or HTTPS-only cookies from HTTP.
        assert!(cookie_matches_origin("fieldwork.press", true, "https://fieldwork.press"));
        assert!(cookie_matches_origin("fieldwork.press", false, "https://fieldwork.press"));
        assert!(cookie_matches_origin(".fieldwork.press", true, "https://fieldwork.press"));
        assert!(cookie_matches_origin(".fieldwork.press", true, "https://docs.fieldwork.press:8443"));
        assert!(!cookie_matches_origin("fieldwork.press", true, "https://docs.fieldwork.press"));
        assert!(!cookie_matches_origin(".fieldwork.press", true, "https://evilfieldwork.press"));
        assert!(!cookie_matches_origin("fieldwork.press", true, "http://fieldwork.press"));
        assert!(cookie_matches_origin("fieldwork.press", false, "http://fieldwork.press"));
        assert!(cookie_matches_origin("::1", false, "http://[::1]:8080"));
        assert!(!cookie_matches_origin("", false, "https://fieldwork.press"));
    }
}

/// Shows (or hides) a UI window, by its window number, over the whole browser window and above
/// every page: the command bar.
pub fn overlay(window_number: u32, visible: bool) {
    #[cfg(target_os = "macos")]
    {
        let (Some(p), Some(w)) = (parent(), mac::window_numbered(window_number as isize)) else { return };
        mac::overlay(&p, &w, visible);
    }
}

pub fn drag_overlay(window_number: u32, visible: bool) {
    #[cfg(target_os = "macos")]
    {
        let (Some(p), Some(w)) = (parent(), mac::window_numbered(window_number as isize)) else { return };
        mac::drag_overlay(&p, &w, visible);
    }
}

/// Shows or hides the click-through hover preview overlay above every page window without taking
/// keyboard focus or intercepting pointer events.
pub fn hover_overlay(window_number: u32, visible: bool) {
    #[cfg(target_os = "macos")]
    {
        let (Some(p), Some(w)) = (parent(), mac::window_numbered(window_number as isize)) else { return };
        mac::drag_overlay(&p, &w, visible);
    }
}

/// Shows or hides the click-through link-status overlay above every page window without taking
/// keyboard focus or intercepting pointer events.
pub fn status_overlay(window_number: u32, visible: bool) {
    #[cfg(target_os = "macos")]
    {
        let (Some(p), Some(w)) = (parent(), mac::window_numbered(window_number as isize)) else { return };
        mac::drag_overlay(&p, &w, visible);
    }
}

/// Updates the active bottom-left dodge zone for the hovered link status pill (`None` when hidden).
pub fn set_status_dodge_zone(zone: Option<(TabKey, [f64; 4])>) {
    STATUS_DODGE_ZONE.with(|z| z.set(zone));
    match zone {
        None => STATUS_DODGING.with(|d| d.set(false)),
        Some((_, rect)) => {
            #[cfg(target_os = "macos")]
            let inside = mac::pointer_in_parent_top_left()
                .is_some_and(|[px, py]| pointer::inside((px as f64, py as f64), rect));
            #[cfg(not(target_os = "macos"))]
            let inside = false;
            STATUS_DODGING.with(|d| d.set(inside));
        }
    }
}

/// Shows (or hides) the non-activating toast overlay window at `rect` (top-left content-view
/// coordinates) above every page window without taking keyboard focus.
pub fn toast_overlay(window_number: u32, rect: Option<[f64; 4]>) {
    #[cfg(target_os = "macos")]
    {
        let (Some(p), Some(w)) = (parent(), mac::window_numbered(window_number as isize)) else { return };
        mac::toast_overlay(&p, &w, rect);
    }
}

/// Shows (or hides) the non-activating interactive sidebar peek panel at `rect` (top-left
/// content-view coordinates) above every CEF page window without stealing keyboard focus.
pub fn peek_overlay(window_number: u32, rect: Option<[f64; 4]>) {
    PEEK_WINDOW.with(|w| w.set(rect.map(|_| window_number as isize)));
    #[cfg(target_os = "macos")]
    {
        let (Some(p), Some(w)) = (parent(), mac::window_numbered(window_number as isize)) else { return };
        mac::peek_overlay(&p, &w, rect);
    }
}

/// Shows (or hides) the non-activating interactive Back/Forward history popover at `rect`
/// (top-left content-view coordinates) above every CEF page window without stealing keyboard focus.
pub fn nav_history_overlay(window_number: u32, rect: Option<[f64; 4]>) {
    NAV_HISTORY_WINDOW.with(|w| w.set(rect.map(|_| window_number as isize)));
    #[cfg(target_os = "macos")]
    {
        let (Some(p), Some(w)) = (parent(), mac::window_numbered(window_number as isize)) else { return };
        mac::nav_history_overlay(&p, &w, rect);
    }
}

/// Places (or hides) the in-app Link Preview overlay window above every normal CEF page window.
pub fn preview_overlay(window_number: u32, rect: Option<[f64; 4]>) {
    #[cfg(target_os = "macos")]
    {
        let (Some(p), Some(w)) = (parent(), mac::window_numbered(window_number as isize)) else { return };
        mac::preview_overlay(&p, &w, rect);
    }
}

/// Attaches a live CEF preview browser (`tab`) as a bottom-rounded child of `host_window` (either
/// the in-app Link Preview overlay or the standalone lightweight external window) at `rect`.
pub fn show_preview(host_window: u32, key: Option<TabKey>, rect: [f64; 4], corner_radius: f64) {
    #[cfg(target_os = "macos")]
    {
        let prev = PREVIEW_HOST_TAB.with(|m| m.borrow().get(&host_window).copied());
        if let Some(old_k) = prev
            && Some(old_k) != key
        {
            TABS.with(|t| {
                if let Some(tab) = t.borrow_mut().get_mut(&old_k)
                    && let Some(ns) = tab.ns.clone()
                {
                    let b = tab.window.bounds();
                    tab.window.set_bounds(Some(&Rect { x: -30000, ..b }));
                    mac::set_visible(&ns, false);
                    if let Some(h) = tab.view.browser().and_then(|b| b.host()) {
                        h.was_hidden(1);
                    }
                    tab.visible = false;
                }
            });
        }
        let Some(k) = key else {
            PREVIEW_HOST_TAB.with(|m| m.borrow_mut().remove(&host_window));
            return;
        };
        let Some(host) = mac::window_numbered(host_window as isize) else { return };
        PREVIEW_HOST_TAB.with(|m| m.borrow_mut().insert(host_window, k));
        TABS.with(|t| {
            let mut map = t.borrow_mut();
            let Some(tab) = map.get_mut(&k) else { return };
            let Some(ns) = tab.ns.clone() else { return };
            if ns.parentWindow().as_deref() != Some(&*host) {
                mac::adopt_bottom_rounded(&host, &ns, corner_radius);
            }
            if let Some([x, y, w, h]) = mac::screen_rect(&host, rect) {
                let r = Rect { x: x.round() as i32, y: y.round() as i32, width: w.round() as i32, height: h.round() as i32 };
                let now = tab.window.bounds();
                if (now.x, now.y, now.width, now.height) != (r.x, r.y, r.width, r.height) {
                    tab.window.set_bounds(Some(&r));
                }
            }
            if !tab.visible {
                mac::set_visible(&ns, true);
                if let Some(h) = tab.view.browser().and_then(|b| b.host()) {
                    h.was_hidden(0);
                }
                tab.visible = true;
            }
            if FOCUS_ON_SHOW.with(|f| f.get()) == Some(k) {
                FOCUS_ON_SHOW.with(|f| f.set(None));
                mac::focus(&ns);
                if let Some(h) = tab.view.browser().and_then(|b| b.host()) {
                    h.set_focus(1);
                }
            }
        });
    }
}

/// Shows (or hides) the standalone lightweight browser window for external macOS HTTP(S) URLs.
pub fn quick_window(window_number: u32, rect: Option<[f64; 4]>) {
    #[cfg(target_os = "macos")]
    {
        let Some(w) = mac::window_numbered(window_number as isize) else { return };
        mac::quick_window(&w, rect);
    }
}

/// Brings a specific Rune window to the front and gives it keyboard focus.
pub fn focus_window(window_number: u32) {
    #[cfg(target_os = "macos")]
    {
        let Some(w) = mac::window_numbered(window_number as isize) else { return };
        mac::focus_window(&w);
    }
}

/// Updates the active hidden-sidebar auto-reveal hit zones (`None` when the sidebar is docked).
pub fn set_peek_zone(zone: Option<PeekZone>) {
    let was_some = PEEK_ZONE.with(|z| z.replace(zone).is_some());
    if zone.is_none() && was_some {
        PEEK_REGION.with(|r| r.set(pointer::PeekRegion::Outside));
    }
}

/// Whether macOS is currently using a dark system appearance.
pub fn system_dark() -> bool {
    #[cfg(target_os = "macos")]
    return mac::system_dark();
    #[cfg(not(target_os = "macos"))]
    false
}

/// Whether Lointain is the frontmost app.
pub fn app_active() -> bool {
    #[cfg(target_os = "macos")]
    return mac::app_active();
    #[cfg(not(target_os = "macos"))]
    true
}

/// Plays a trace's commands into real Chromium and checks its events still come back (see
/// [`seam::check`]). Call after [`boot`], instead of starting the app. The bool says if it
/// ever became the active app or showed a window (it should not: see [`hidden`]).
#[cfg(target_os = "macos")]
pub fn check_trace(steps: &[seam::Step], data_dir: PathBuf, timeout: std::time::Duration) -> Result<(seam::CheckReport, bool), String> {
    hidden(data_dir, |engine, turn| seam::check(steps, engine, turn, timeout))
}

/// Runs `f` against Chromium started hidden: no tab window ever shows, and the process cannot
/// become the active app, so it takes no focus from the people and agents using the Mac.
#[cfg(target_os = "macos")]
pub fn run_hidden<R>(data_dir: PathBuf, f: impl FnOnce(&mut dyn seam::Engine, &mut dyn FnMut()) -> R) -> Result<(R, bool), String> {
    hidden(data_dir, f)
}

wrap_dev_tools_message_observer! {
    struct LointainDevToolsObserver {
        key: TabKey,
    }
    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(&self, _browser: Option<&mut Browser>, message_id: i32, success: i32, result: Option<&[u8]>) {
            let text = result.map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_else(|| "{}".into());
            if handle_site_cdp_result(message_id, success != 0, &text) {
                return;
            }
            emit(Event::CdpResult { id: message_id as u64, tab: self.key, ok: success != 0, result: text });
        }
        fn on_dev_tools_event(&self, _browser: Option<&mut Browser>, method: Option<&CefString>, params: Option<&[u8]>) {
            let Some(m) = method.map(|s| s.to_string()) else { return };
            if !m.starts_with("Media.") && !m.starts_with("WebAudio.") {
                return;
            }
            let text = params.map(|b| String::from_utf8_lossy(b)).unwrap_or_default();
            if let Some(playing) = on_audio_cdp_event(self.key, &m, &text) {
                emit(Event::Audio { tab: self.key, playing });
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Origin-bound site permissions & site data (RequestContext + CookieManager + internal CDP)

/// Internal CDP message-id base for Site Info storage queries/clearing, disjoint from IPC CDP IDs.
const SITE_CDP_BASE: i32 = 1_000_000_000;

enum SiteCdpOp {
    Usage { tab: TabKey, origin: String, req: u64 },
    ClearStorage { req: u64 },
    /// The page's answer to "is anything playing?" for [`ask_busy`].
    Busy { tab: TabKey, req: u64 },
    /// Fire-and-forget `Media.enable` / `WebAudio.enable` subscription acknowledgement.
    AudioSubscribe,
    /// Per-tab `Page.getNavigationHistory` query for Back/Forward history popover.
    NavHistory { tab: TabKey, req: u64 },
    /// Fire-and-forget `Page.navigateToHistoryEntry` direct jump acknowledgement.
    NavHistoryJump,
}

struct PendingClearOp {
    tab: TabKey,
    origin: String,
    req: u64,
    cookies_done: bool,
    cookies_deleted: Option<u32>,
    storage_done: bool,
    storage_cleared: bool,
    error: Option<String>,
}

static PENDING_SITE_CDP: LazyLock<Mutex<HashMap<i32, SiteCdpOp>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static PENDING_CLEAR_OPS: LazyLock<Mutex<HashMap<u64, PendingClearOp>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

thread_local! {
    static NEXT_SITE_CDP_ID: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

fn next_site_cdp_id() -> i32 {
    NEXT_SITE_CDP_ID.with(|c| {
        let n = c.get().wrapping_add(1) & 0x1FFF_FFFF;
        c.set(n);
        SITE_CDP_BASE + n
    })
}

/// Extracts canonical `scheme://host[:port]` for `http://` or `https://` URLs.
pub fn canonical_origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let scheme_l = scheme.to_ascii_lowercase();
    if scheme_l != "http" && scheme_l != "https" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().filter(|h| !h.is_empty())?;
    let host_port = authority.rsplit('@').next().filter(|h| !h.is_empty())?;
    Some(format!("{scheme_l}://{}", host_port.to_ascii_lowercase()))
}

fn same_origin(a: &str, b: &str) -> bool {
    match (canonical_origin(a), canonical_origin(b)) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

/// Security invariant: `Allow` may only be granted on a verified HTTPS origin (`secure == true`).
pub fn can_grant_permission(origin: &str, is_secure: bool, setting: PermissionSetting) -> bool {
    if setting != PermissionSetting::Allow {
        return true;
    }
    is_secure && canonical_origin(origin).is_some_and(|o| o.starts_with("https://"))
}

/// Extracts `(is_https, host_without_port_or_brackets)` from a canonical `http://` or `https://` origin.
fn origin_host_parts(origin: &str) -> Option<(bool, String)> {
    let canon = canonical_origin(origin)?;
    let (scheme, authority) = canon.split_once("://")?;
    let host = if let Some(rest) = authority.strip_prefix('[') {
        rest.split(']').next().filter(|h| !h.is_empty())?
    } else {
        authority.split(':').next().filter(|h| !h.is_empty())?
    };
    Some((scheme == "https", host.trim_end_matches('.').to_ascii_lowercase()))
}

/// True when a CEF cookie (`domain`, `secure`) applies to `origin` across any path on that host.
/// Domain cookies (`.example.com`) match the bare domain and subdomains; host cookies match only
/// the exact host; `Secure` cookies are never matched for plain `http://` origins.
pub fn cookie_matches_origin(cookie_domain: &str, cookie_secure: bool, origin: &str) -> bool {
    let Some((is_https, host)) = origin_host_parts(origin) else { return false };
    if cookie_secure && !is_https {
        return false;
    }
    let dom = cookie_domain.trim().trim_end_matches('.').to_ascii_lowercase();
    if dom.is_empty() {
        return false;
    }
    if let Some(bare) = dom.strip_prefix('.') {
        !bare.is_empty() && (host == bare || host.ends_with(&dom))
    } else {
        host == dom
    }
}

fn content_setting_type(p: SitePermission) -> ContentSettingTypes {
    match p {
        SitePermission::Camera => ContentSettingTypes::MEDIASTREAM_CAMERA,
        SitePermission::Microphone => ContentSettingTypes::MEDIASTREAM_MIC,
        SitePermission::Location => ContentSettingTypes::GEOLOCATION,
        SitePermission::Notifications => ContentSettingTypes::NOTIFICATIONS,
    }
}

fn from_cef_setting(v: ContentSettingValues) -> PermissionSetting {
    if v == ContentSettingValues::ALLOW {
        PermissionSetting::Allow
    } else if v == ContentSettingValues::BLOCK {
        PermissionSetting::Block
    } else {
        PermissionSetting::Ask
    }
}

fn to_cef_setting(s: PermissionSetting) -> ContentSettingValues {
    match s {
        PermissionSetting::Ask => ContentSettingValues::DEFAULT,
        PermissionSetting::Allow => ContentSettingValues::ALLOW,
        PermissionSetting::Block => ContentSettingValues::BLOCK,
    }
}

fn read_permissions(ctx: &RequestContext, origin: &str) -> SitePermissions {
    let o = CefString::from(origin);
    let mut perms = SitePermissions::default();
    for p in SitePermission::ALL {
        let v = ctx.content_setting(Some(&o), Some(&o), content_setting_type(p));
        perms.set(p, from_cef_setting(v));
    }
    perms
}

fn parse_cdp_usage_bytes(json_text: &str) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_str(json_text).ok()?;
    let usage = v.get("usage")?;
    if let Some(n) = usage.as_u64() {
        return Some(n);
    }
    usage.as_f64().filter(|f| f.is_finite() && *f >= 0.0).map(|f| f.round() as u64)
}

fn send_internal_site_cdp(key: TabKey, method: &str, params: serde_json::Value, op: SiteCdpOp) -> bool {
    let id = next_site_cdp_id();
    let msg = serde_json::json!({
        "id": id,
        "method": method,
        "params": params,
    })
    .to_string();
    PENDING_SITE_CDP.lock().unwrap().insert(id, op);
    let sent = TABS.with(|t| {
        let mut map = t.borrow_mut();
        let Some(tab) = map.get_mut(&key) else { return false };
        let Some(browser) = tab.view.browser() else { return false };
        let Some(host) = browser.host() else { return false };
        if tab.cdp_reg.is_none() {
            let mut obs = LointainDevToolsObserver::new(key);
            tab.cdp_reg = host.add_dev_tools_message_observer(Some(&mut obs));
        }
        host.send_dev_tools_message(Some(msg.as_bytes())) != 0
    });
    if !sent {
        PENDING_SITE_CDP.lock().unwrap().remove(&id);
    }
    sent
}

fn finish_clear_if_ready(req: u64) {
    let ready = {
        let mut map = PENDING_CLEAR_OPS.lock().unwrap();
        if map.get(&req).is_some_and(|op| op.cookies_done && op.storage_done) {
            map.remove(&req)
        } else {
            None
        }
    };
    if let Some(op) = ready {
        let ok = op.cookies_deleted.is_some() && op.storage_cleared;
        let error = if ok {
            None
        } else {
            op.error.or_else(|| {
                if op.cookies_deleted.is_none() && !op.storage_cleared {
                    Some("Could not clear cookies or site storage".into())
                } else if op.cookies_deleted.is_none() {
                    Some("Cleared site storage, but could not access cookies".into())
                } else {
                    Some("Cleared cookies, but Chromium could not clear site storage".into())
                }
            })
        };
        emit(Event::SiteDataCleared {
            tab: op.tab,
            origin: op.origin,
            req: op.req,
            ok,
            cookies_deleted: op.cookies_deleted,
            storage_cleared: op.storage_cleared,
            error,
        });
    }
}

fn handle_site_cdp_result(message_id: i32, ok: bool, text: &str) -> bool {
    let Some(op) = PENDING_SITE_CDP.lock().unwrap().remove(&message_id) else {
        return false;
    };
    match op {
        SiteCdpOp::Usage { tab, origin, req } => {
            let bytes = if ok { parse_cdp_usage_bytes(text) } else { None };
            emit(Event::SiteStorage { tab, origin, req, bytes });
        }
        SiteCdpOp::ClearStorage { req } => {
            if let Some(st) = PENDING_CLEAR_OPS.lock().unwrap().get_mut(&req) {
                st.storage_done = true;
                st.storage_cleared = ok;
                if !ok && st.error.is_none() {
                    st.error = Some("Chromium rejected clearing origin storage".into());
                }
            }
            finish_clear_if_ready(req);
        }
        SiteCdpOp::Busy { tab, req } => {
            // A page that answered with an error is left awake: only a clear "nothing is
            // playing" lets it sleep.
            let busy = !ok || page_says_playing(text) != Some(false);
            if debug() {
                eprintln!("[busy] tab={tab} req={req} ok={ok} busy={busy} {text}");
            }
            emit(Event::Busy { tab, req, busy });
        }
        SiteCdpOp::AudioSubscribe => {}
        SiteCdpOp::NavHistory { tab, req } => {
            let (current_index, entries) = if ok {
                parse_nav_history_result(text).unwrap_or_default()
            } else {
                (0, Vec::new())
            };
            emit(Event::NavHistory { tab, req, current_index, entries });
        }
        SiteCdpOp::NavHistoryJump => {}
    }
    true
}

// ---------------------------------------------------------------------------------------------
// Busy pages (asked before a tab goes to sleep)

/// Tabs whose page uses the camera or the microphone now (`on_media_access_change`).
static MEDIA_ACCESS: LazyLock<Mutex<std::collections::HashSet<TabKey>>> = LazyLock::new(|| Mutex::new(std::collections::HashSet::new()));
/// Running downloads, by id, and the tab each came from.
static DOWNLOAD_TABS: LazyLock<Mutex<HashMap<u32, TabKey>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// What the page is asked: true when a `video` or `audio` element is playing (not paused, not
/// ended), in the page or in a frame of its own origin. A frame of another origin cannot be
/// read from here and counts as not playing.
const PLAYING_JS: &str = r#"(() => {
  const playing = (doc) => {
    for (const m of doc.querySelectorAll('video, audio')) {
      if (!m.paused && !m.ended) return true;
    }
    for (const f of doc.querySelectorAll('iframe, frame')) {
      try {
        if (f.contentDocument && playing(f.contentDocument)) return true;
      } catch (e) {}
    }
    return false;
  };
  return playing(document);
})()"#;

/// Reads the page's answer to [`PLAYING_JS`] from a `Runtime.evaluate` result: `Some(true)`
/// playing, `Some(false)` not, `None` when the page gave no boolean (the script threw).
fn page_says_playing(result_json: &str) -> Option<bool> {
    let v: serde_json::Value = serde_json::from_str(result_json).ok()?;
    if v.get("exceptionDetails").is_some() {
        return None;
    }
    v.get("result")?.get("value")?.as_bool()
}

/// Drops the questions `key`'s page has not answered, so they do not pile up behind a page that
/// never answers. A late answer to one of them is then no busy answer at all.
fn forget_busy_questions(key: TabKey) {
    PENDING_SITE_CDP.lock().unwrap().retain(|_, op| !matches!(op, SiteCdpOp::Busy { tab, .. } if *tab == key));
}

/// Answers [`seam::Command::AskBusy`] with an [`Event::Busy`]: is `key`'s page doing something
/// a person would miss if the page were let go?
///
/// Busy at once when the page uses the camera or the microphone, or a download that came from
/// it is still running. Otherwise the page itself is asked, over the DevTools channel, whether
/// a `video` or `audio` element is playing. CEF has no "audible" callback, and its audio handler
/// mutes the page's sound while it listens, so this is the only way to know.
///
/// Known limits, accepted: a player inside a frame of another origin (an embedded video from
/// another site) is not seen, nor is sound made without a media element (Web Audio), nor an
/// element inside a shadow root. A page that cannot run script now (a JavaScript dialog is
/// open) does not answer, and the app leaves a tab that did not answer awake.
pub fn ask_busy(key: TabKey, req: u64) {
    if !has_tab(key) {
        // No page to keep: nothing is busy.
        emit(Event::Busy { tab: key, req, busy: false });
        return;
    }
    let in_call = MEDIA_ACCESS.lock().unwrap().contains(&key);
    let downloading = DOWNLOAD_TABS.lock().unwrap().values().any(|t| *t == key);
    if in_call || downloading {
        if debug() {
            eprintln!("[busy] tab={key} req={req} in_call={in_call} downloading={downloading}");
        }
        emit(Event::Busy { tab: key, req, busy: true });
        return;
    }
    // One question a page: an earlier one it never answered is dropped.
    forget_busy_questions(key);
    let asked = send_internal_site_cdp(
        key,
        "Runtime.evaluate",
        serde_json::json!({ "expression": PLAYING_JS, "returnByValue": true }),
        SiteCdpOp::Busy { tab: key, req },
    );
    if !asked {
        // The question could not be put: leave the page awake.
        emit(Event::Busy { tab: key, req, busy: true });
    }
}

struct CookieCountGuard {
    tab: TabKey,
    origin: String,
    req: u64,
    armed: AtomicBool,
    count: std::sync::atomic::AtomicU32,
}

impl Drop for CookieCountGuard {
    fn drop(&mut self) {
        if self.armed.swap(false, Ordering::SeqCst) {
            emit(Event::SiteCookies {
                tab: self.tab,
                origin: self.origin.clone(),
                req: self.req,
                count: Some(self.count.load(Ordering::SeqCst)),
            });
        }
    }
}

wrap_cookie_visitor! {
    struct SiteCookieCounter {
        guard: std::sync::Arc<CookieCountGuard>,
    }
    impl CookieVisitor {
        fn visit(&self, cookie: Option<&Cookie>, _count: i32, _total: i32, _delete_cookie: Option<&mut i32>) -> i32 {
            if let Some(c) = cookie
                && cookie_matches_origin(&c.domain.to_string(), c.secure != 0, &self.guard.origin)
            {
                self.guard.count.fetch_add(1, Ordering::SeqCst);
            }
            1
        }
    }
}

struct CookieDeleteGuard {
    origin: String,
    req: u64,
    armed: AtomicBool,
    deleted: std::sync::atomic::AtomicU32,
    flush: Mutex<Option<CookieManager>>,
}

impl Drop for CookieDeleteGuard {
    fn drop(&mut self) {
        if self.armed.swap(false, Ordering::SeqCst) {
            if let Some(cm) = self.flush.lock().unwrap().take() {
                cm.flush_store(None);
            }
            let deleted = self.deleted.load(Ordering::SeqCst);
            if let Some(st) = PENDING_CLEAR_OPS.lock().unwrap().get_mut(&self.req) {
                st.cookies_done = true;
                st.cookies_deleted = Some(deleted);
            }
            finish_clear_if_ready(self.req);
        }
    }
}

wrap_cookie_visitor! {
    struct SiteCookieDeleter {
        guard: std::sync::Arc<CookieDeleteGuard>,
    }
    impl CookieVisitor {
        fn visit(&self, cookie: Option<&Cookie>, _count: i32, _total: i32, delete_cookie: Option<&mut i32>) -> i32 {
            if let (Some(c), Some(del)) = (cookie, delete_cookie)
                && cookie_matches_origin(&c.domain.to_string(), c.secure != 0, &self.guard.origin)
            {
                *del = 1;
                self.guard.deleted.fetch_add(1, Ordering::SeqCst);
            }
            1
        }
    }
}

fn tab_context_for_origin(key: TabKey, origin: &str) -> Result<(RequestContext, bool), String> {
    let mut found: Result<(RequestContext, bool), String> = Err("Tab not ready in Chromium".into());
    with_browser(key, |b| {
        let Some(frame_url) = b.main_frame().map(|f| CefString::from(&f.url()).to_string()) else {
            found = Err("Page is not loaded".into());
            return;
        };
        if !same_origin(&frame_url, origin) {
            found = Err("Page navigated to another site".into());
            return;
        }
        let Some(ctx) = b.host().and_then(|h| h.request_context()) else {
            found = Err("Browser profile context unavailable".into());
            return;
        };
        let is_priv = in_private(&mut b.clone());
        found = Ok((ctx, is_priv));
    });
    found
}

/// Inspects real origin-bound permissions, cookie count, and origin storage usage for `key`.
pub fn inspect_site(key: TabKey, origin: &str, url: &str, req: u64) {
    let Some(canon) = canonical_origin(origin) else {
        emit(Event::SitePermissions {
            tab: key,
            origin: origin.to_string(),
            req,
            permissions: None,
            error: Some("Site settings are available for http and https pages only".into()),
        });
        emit(Event::SiteCookies { tab: key, origin: origin.to_string(), req, count: None });
        emit(Event::SiteStorage { tab: key, origin: origin.to_string(), req, bytes: None });
        return;
    };
    let (ctx, _is_priv) = match tab_context_for_origin(key, &canon) {
        Ok(v) => v,
        Err(err) => {
            emit(Event::SitePermissions { tab: key, origin: canon.clone(), req, permissions: None, error: Some(err) });
            emit(Event::SiteCookies { tab: key, origin: canon.clone(), req, count: None });
            emit(Event::SiteStorage { tab: key, origin: canon, req, bytes: None });
            return;
        }
    };
    let perms = read_permissions(&ctx, &canon);
    emit(Event::SitePermissions { tab: key, origin: canon.clone(), req, permissions: Some(perms), error: None });

    // Real origin-wide cookie count from this tab's own RequestContext (private tabs read only the
    // private jar; visit_all_cookies catches path-scoped cookies on other paths of the same origin).
    let _ = url;
    if let Some(cm) = ctx.cookie_manager(None) {
        let guard = std::sync::Arc::new(CookieCountGuard {
            tab: key,
            origin: canon.clone(),
            req,
            armed: AtomicBool::new(true),
            count: std::sync::atomic::AtomicU32::new(0),
        });
        let mut visitor = SiteCookieCounter::new(guard.clone());
        if cm.visit_all_cookies(Some(&mut visitor)) == 0 {
            guard.armed.store(false, Ordering::SeqCst);
            emit(Event::SiteCookies { tab: key, origin: canon.clone(), req, count: None });
        }
    } else {
        emit(Event::SiteCookies { tab: key, origin: canon.clone(), req, count: None });
    }

    // Real origin storage usage from Chromium's QuotaManager via internal CDP on this tab's host.
    let ok = send_internal_site_cdp(
        key,
        "Storage.getUsageAndQuota",
        serde_json::json!({ "origin": canon }),
        SiteCdpOp::Usage { tab: key, origin: canon.clone(), req },
    );
    if !ok {
        emit(Event::SiteStorage { tab: key, origin: canon, req, bytes: None });
    }
}

/// Applies one origin-bound permission setting to `key`'s RequestContext and reads back the truth.
pub fn set_site_permission(key: TabKey, origin: &str, permission: SitePermission, setting: PermissionSetting, req: u64) {
    let Some(canon) = canonical_origin(origin) else {
        emit(Event::SitePermissions {
            tab: key,
            origin: origin.to_string(),
            req,
            permissions: None,
            error: Some("Site permissions require an http or https origin".into()),
        });
        return;
    };
    let (ctx, _is_priv) = match tab_context_for_origin(key, &canon) {
        Ok(v) => v,
        Err(err) => {
            emit(Event::SitePermissions { tab: key, origin: canon, req, permissions: None, error: Some(err) });
            return;
        }
    };
    if !can_grant_permission(&canon, secure(key), setting) {
        let perms = read_permissions(&ctx, &canon);
        emit(Event::SitePermissions {
            tab: key,
            origin: canon,
            req,
            permissions: Some(perms),
            error: Some("Permissions cannot be allowed on an insecure connection".into()),
        });
        return;
    }
    let o = CefString::from(canon.as_str());
    ctx.set_content_setting(Some(&o), Some(&o), content_setting_type(permission), to_cef_setting(setting));
    let perms = read_permissions(&ctx, &canon);
    let actual = perms.get(permission);
    let error = if actual != setting {
        Some(format!("{} remained {} for this site", permission.label(), actual.label()))
    } else {
        None
    };
    emit(Event::SitePermissions { tab: key, origin: canon, req, permissions: Some(perms), error });
}

/// Resets Camera, Microphone, Location and Notifications for `origin` back to Chromium's default (Ask).
pub fn reset_site_permissions(key: TabKey, origin: &str, req: u64) {
    let Some(canon) = canonical_origin(origin) else {
        emit(Event::SitePermissions {
            tab: key,
            origin: origin.to_string(),
            req,
            permissions: None,
            error: Some("Site permissions require an http or https origin".into()),
        });
        return;
    };
    let (ctx, _is_priv) = match tab_context_for_origin(key, &canon) {
        Ok(v) => v,
        Err(err) => {
            emit(Event::SitePermissions { tab: key, origin: canon, req, permissions: None, error: Some(err) });
            return;
        }
    };
    let o = CefString::from(canon.as_str());
    for p in SitePermission::ALL {
        ctx.set_content_setting(Some(&o), Some(&o), content_setting_type(p), ContentSettingValues::DEFAULT);
    }
    let perms = read_permissions(&ctx, &canon);
    emit(Event::SitePermissions { tab: key, origin: canon, req, permissions: Some(perms), error: None });
}

/// Clears real cookies (host + domain matching `url`) and origin-bound storage in `key`'s RequestContext.
pub fn clear_site_data(key: TabKey, origin: &str, url: &str, req: u64) {
    let Some(canon) = canonical_origin(origin) else {
        emit(Event::SiteDataCleared {
            tab: key,
            origin: origin.to_string(),
            req,
            ok: false,
            cookies_deleted: None,
            storage_cleared: false,
            error: Some("Site data can only be cleared for web origins".into()),
        });
        return;
    };
    let (ctx, is_priv) = match tab_context_for_origin(key, &canon) {
        Ok(v) => v,
        Err(err) => {
            emit(Event::SiteDataCleared {
                tab: key,
                origin: canon,
                req,
                ok: false,
                cookies_deleted: None,
                storage_cleared: false,
                error: Some(err),
            });
            return;
        }
    };
    PENDING_CLEAR_OPS.lock().unwrap().insert(
        req,
        PendingClearOp {
            tab: key,
            origin: canon.clone(),
            req,
            cookies_done: false,
            cookies_deleted: None,
            storage_done: false,
            storage_cleared: false,
            error: None,
        },
    );

    // Leg 1: delete all matching host & domain cookies for this origin across all paths via
    // CookieVisitor in this tab's own RequestContext (normal vs. private jar isolated).
    let _ = url;
    if let Some(cm) = ctx.cookie_manager(None) {
        let guard = std::sync::Arc::new(CookieDeleteGuard {
            origin: canon.clone(),
            req,
            armed: AtomicBool::new(true),
            deleted: std::sync::atomic::AtomicU32::new(0),
            flush: Mutex::new((!is_priv).then(|| cm.clone())),
        });
        let mut visitor = SiteCookieDeleter::new(guard.clone());
        if cm.visit_all_cookies(Some(&mut visitor)) == 0 {
            guard.armed.store(false, Ordering::SeqCst);
            if let Some(st) = PENDING_CLEAR_OPS.lock().unwrap().get_mut(&req) {
                st.cookies_done = true;
                st.cookies_deleted = None;
            }
        }
    } else if let Some(st) = PENDING_CLEAR_OPS.lock().unwrap().get_mut(&req) {
        st.cookies_done = true;
        st.cookies_deleted = None;
    }

    // Leg 2: clear origin-bound web storage (localStorage, IndexedDB, CacheStorage, ServiceWorkers,
    // cookies, storage buckets, etc.) via internal CDP on this tab's StoragePartition.
    let cdp_sent = send_internal_site_cdp(
        key,
        "Storage.clearDataForOrigin",
        serde_json::json!({ "origin": canon, "storageTypes": "all" }),
        SiteCdpOp::ClearStorage { req },
    );
    if !cdp_sent {
        if let Some(st) = PENDING_CLEAR_OPS.lock().unwrap().get_mut(&req) {
            st.storage_done = true;
            st.storage_cleared = false;
            if st.error.is_none() {
                st.error = Some("Chromium could not run origin storage clearing".into());
            }
        }
    }
    finish_clear_if_ready(req);
}

/// Sends a Chrome DevTools Protocol method to `key`'s tab. The JSON result arrives as
/// [`Event::CdpResult`] with the same `id`.
pub fn send_cdp(id: u64, key: TabKey, method: &str, params_json: &str) {
    let params: serde_json::Value = serde_json::from_str(params_json).unwrap_or_else(|_| serde_json::json!({}));
    let msg = serde_json::json!({
        "id": id as i32,
        "method": method,
        "params": params,
    })
    .to_string();
    let sent = TABS.with(|t| {
        let mut map = t.borrow_mut();
        let Some(tab) = map.get_mut(&key) else {
            return Err("tab not found in Chromium".to_string());
        };
        let Some(browser) = tab.view.browser() else {
            return Err("tab browser not ready".to_string());
        };
        let Some(host) = browser.host() else {
            return Err("tab host not ready".to_string());
        };
        if tab.cdp_reg.is_none() {
            let mut obs = LointainDevToolsObserver::new(key);
            tab.cdp_reg = host.add_dev_tools_message_observer(Some(&mut obs));
        }
        if host.send_dev_tools_message(Some(msg.as_bytes())) != 0 {
            Ok(())
        } else {
            Err("Chromium rejected DevTools message".to_string())
        }
    });
    if let Err(err) = sent {
        let body = serde_json::json!({ "error": err }).to_string();
        emit(Event::CdpResult { id, tab: key, ok: false, result: body });
    }
}

/// Records what real Chromium answers to `commands` (see [`seam::record`]), hidden, as
/// [`check_trace`] runs it. Call after [`boot`], instead of starting the app.
#[cfg(target_os = "macos")]
pub fn record_trace(commands: &[seam::Command], data_dir: PathBuf, quiet: std::time::Duration, max: std::time::Duration, failing_url: Option<&str>) -> Result<(seam::Recording, bool), String> {
    hidden(data_dir, |engine, turn| seam::record_expecting(commands, engine, turn, quiet, max, failing_url))
}

/// Runs `f` against Chromium started hidden: no tab window ever shows, and the process cannot
/// become the active app, so it takes no focus from the people and agents using the Mac.
/// `f` gets the engine and a `turn` that lets Chromium work. Also returns whether the process
/// became active or showed a window anyway.
#[cfg(target_os = "macos")]
fn hidden<R>(data_dir: PathBuf, f: impl FnOnce(&mut dyn seam::Engine, &mut dyn FnMut()) -> R) -> Result<(R, bool), String> {
    mac::stay_in_background();
    start(Options { data_dir, mute_audio: true, mock_keychain: true, hidden: true, extensions: vec![], bench: false, background: false })?;
    let mut intruded = false;
    let r = {
        let mut turn = || {
            mac::run_loop_for(0.01);
            pump();
            intruded |= app_active();
        };
        f(&mut seam::Cef, &mut turn)
    };
    ANCHOR_WIN.with(|a| {
        if let Some(a) = a.borrow_mut().take()
            && let Some(h) = a.browser.host()
        {
            h.close_browser(1);
        }
    });
    TABS.with(|t| {
        for tab in t.borrow().values() {
            intruded |= tab.ns.as_ref().is_some_and(|n| n.isVisible());
        }
    });
    shutdown();
    Ok((r, intruded))
}

/// What one perf bench run measured.
#[derive(Clone, Debug, Default)]
pub struct BenchRun {
    /// The page's own report: rAF gaps (p50/p95/p99/max ms), janky frames, wheels, moves.
    pub page: String,
    /// [`perf_line`] at the end: how late Chromium's work ran.
    pub pump: String,
    /// It became the active app or took the key window (it must not).
    pub intruded: bool,
}

/// The perf bench: loads `url` in a real, drawing page window placed behind every other window
/// (the app never activates, so it takes no focus), then for `secs` scrolls it with wheel
/// events and moves the pointer over it at 120 Hz, as a trackpad does, through Chromium's
/// browser-side input path, while `ui_load_ms` of work per 16 ms frame stands in for the
/// browser UI drawing on the same thread. The page measures its own animation frames.
/// Call after [`boot`], instead of starting the app.
#[cfg(target_os = "macos")]
pub fn bench(url: &str, data_dir: PathBuf, secs: f64, ui_load_ms: f64) -> Result<BenchRun, String> {
    use std::time::{Duration, Instant};
    mac::bench_policy();
    mac::stalls::start();
    start(Options { data_dir, mute_audio: true, mock_keychain: true, hidden: true, extensions: vec![], bench: true, background: false })?;
    heartbeat();
    let turn = |d: f64| mac::run_loop_for(d);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !ready() {
        turn(0.01);
        if Instant::now() > deadline {
            return Err("Chromium did not start within 20 s".into());
        }
    }
    const KEY: TabKey = 1;
    create_tab(KEY, url);
    let (w, h) = (1100.0, 760.0);
    let Some(ns) = TABS.with(|t| t.borrow().get(&KEY).and_then(|w| w.ns.clone())) else {
        return Err("no page window".into());
    };
    if let Some(r) = mac::screen_areas().first() {
        let rect = Rect { x: r[0] as i32 + 40, y: r[1] as i32 + 40, width: w as i32, height: h as i32 };
        TABS.with(|t| t.borrow().get(&KEY).map(|tab| tab.window.set_bounds(Some(&rect))));
    }
    mac::order_back(&ns);
    with_browser(KEY, |b| {
        if let Some(h) = b.host() {
            h.was_hidden(0);
        }
    });
    // Wait for the load, then let it settle.
    let mut loaded = false;
    let deadline = Instant::now() + Duration::from_secs(15);
    while !loaded && Instant::now() < deadline {
        turn(0.01);
        loaded = take_events().iter().any(|e| matches!(e, Event::Loading { loading: false, .. }));
    }
    if !loaded {
        return Err(format!("{url} did not load within 15 s"));
    }
    // `LOINTAIN_BENCH_SPLIT=1`: a split view, a second heavy page (its video and canvas running)
    // beside the one scrolled, both drawing. The scrolled page keeps its size, so the numbers
    // compare with a single page's.
    const OTHER: TabKey = 2;
    let split = std::env::var("LOINTAIN_BENCH_SPLIT").is_ok_and(|v| v == "1");
    if split {
        create_tab(OTHER, url);
        if let (Some(r), Some(other)) = (mac::screen_areas().first(), TABS.with(|t| t.borrow().get(&OTHER).and_then(|w| w.ns.clone()))) {
            let rect = Rect { x: r[0] as i32 + 40 + w as i32 + 8, y: r[1] as i32 + 40, width: w as i32, height: h as i32 };
            TABS.with(|t| t.borrow().get(&OTHER).map(|tab| tab.window.set_bounds(Some(&rect))));
            mac::order_back(&other);
        }
        with_browser(OTHER, |b| {
            if let Some(h) = b.host() {
                h.was_hidden(0);
            }
        });
        let mut loaded = false;
        let deadline = Instant::now() + Duration::from_secs(15);
        while !loaded && Instant::now() < deadline {
            turn(0.01);
            loaded = take_events().iter().any(|e| matches!(e, Event::Loading { tab: OTHER, loading: false, .. }));
        }
        if !loaded {
            return Err(format!("{url} did not load beside within 15 s"));
        }
        eprintln!("bench: split, a second page beside the scrolled one");
    }
    let settle = Instant::now() + Duration::from_millis(800);
    while Instant::now() < settle {
        turn(0.01);
    }
    if split {
        // The page beside plays its video and animates, as the scrolled one does.
        with_browser(OTHER, |b| {
            if let Some(f) = b.main_frame() {
                f.execute_java_script(Some(&CefString::from("window.__benchStart()")), Some(&CefString::from("")), 0);
            }
        });
    }
    let js = |code: &str| {
        with_browser(KEY, |b| {
            if let Some(f) = b.main_frame() {
                f.execute_java_script(Some(&CefString::from(code)), Some(&CefString::from("")), 0);
            }
        })
    };
    // Measure from here: reset the pump's lateness so page load does not count.
    *LATENESS.lock().unwrap() = pump::Lateness::new();
    mac::MOVES_DROPPED.store(0, Ordering::Relaxed);
    mac::stalls::reset();
    js("window.__benchStart()");
    let start = Instant::now();
    let mut next_input = start;
    let mut next_frame = start;
    let mut n = 0u64;
    let mut intruded = false;
    while start.elapsed().as_secs_f64() < secs {
        let now = Instant::now();
        if now >= next_input {
            // A trackpad flick through a feed: 1.5 s down, then 1.5 s up, 120 events a second,
            // each a gesture phase (began, changed..., ended), the pointer drifting with it.
            let step = n % 180;
            let down = (n / 180) % 2 == 0;
            let phase = match step {
                0 => 1,
                179 => 4,
                _ => 2,
            };
            let at = (300.0 + ((n * 7) % 500) as f64, 200.0 + ((n * 3) % 300) as f64);
            mac::post_move(&ns, at);
            mac::post_scroll(&ns, at, if down { -12 } else { 12 }, phase);
            n += 1;
            next_input += Duration::from_micros(8_333);
        }
        if ui_load_ms > 0.0 && now >= next_frame {
            // The browser UI's frame: busy on the main thread, as a draw is.
            let until = Instant::now() + Duration::from_secs_f64(ui_load_ms / 1000.0);
            while Instant::now() < until {
                std::hint::spin_loop();
            }
            next_frame += Duration::from_micros(16_667);
        }
        intruded |= app_active() || ns.isKeyWindow();
        turn(0.001);
    }
    let pump = perf_line();
    js("window.__benchStop()");
    let mut page = String::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    while page.is_empty() && Instant::now() < deadline {
        turn(0.01);
        for e in take_events() {
            // The scrolled page's report only (a split's other page never stops measuring).
            if let Event::Title(k, t) = e
                && k == KEY
                && let Some(r) = t.strip_prefix("BENCH:")
            {
                page = r.to_string();
            }
        }
    }
    shutdown();
    if page.is_empty() {
        return Err("the page sent no report".into());
    }
    Ok(BenchRun { page, pump, intruded })
}

/// Brings Lointain to the front. Never in a hidden or background run, which must not take focus.
pub fn activate() {
    if BACKGROUND.load(Ordering::SeqCst) {
        eprintln!("background: activate skipped");
        return;
    }
    #[cfg(target_os = "macos")]
    if !HIDDEN.load(Ordering::SeqCst) {
        mac::activate();
    }
}

/// Whether `key`'s page window is the key window right now. Chromium reports focus late and
/// sometimes for focus it only meant to take, so a `PageFocused` event is checked against this.
pub fn page_is_key(key: TabKey) -> bool {
    #[cfg(target_os = "macos")]
    return TABS.with(|t| t.borrow().get(&key).and_then(|w| w.ns.as_ref().map(|n| n.isKeyWindow())).unwrap_or(false));
    #[cfg(not(target_os = "macos"))]
    true
}

/// Prints every app window and its content view (debugging aid).
pub fn dump_windows(tag: &str) {
    #[cfg(target_os = "macos")]
    mac::dump_windows(tag);
}

/// Where `key`'s page window really is, as a top-left rect in the browser window's content.
pub fn page_rect(key: TabKey) -> Option<[f64; 4]> {
    #[cfg(target_os = "macos")]
    return TABS.with(|t| {
        let t = t.borrow();
        let ns: objc2::rc::Retained<objc2_app_kit::NSWindow> = t.get(&key)?.ns.clone()?;
        let p: objc2::rc::Retained<objc2_app_kit::NSWindow> = parent()?;
        mac::rect_in_parent(&p, &ns)
    });
    #[cfg(not(target_os = "macos"))]
    None
}

/// Finds `text` in `key`'s page (`next` continues the current search, else starts a new one).
pub fn find(key: TabKey, text: &str, forward: bool, next: bool) {
    with_browser(key, |b| {
        if let Some(h) = b.host() {
            if text.is_empty() {
                h.stop_finding(1);
            } else {
                h.find(Some(&CefString::from(text)), forward as i32, 0, next as i32);
            }
        }
    });
}

/// Ends find-in-page and clears its highlights.
pub fn stop_finding(key: TabKey) {
    with_browser(key, |b| {
        if let Some(h) = b.host() {
            h.stop_finding(1);
        }
    });
}

/// The browser window's frame, top-left rect in screen points; `None` while it is full screen or
/// minimised (not a place to come back to) or not yet found.
pub fn window_frame() -> Option<[f64; 4]> {
    #[cfg(target_os = "macos")]
    {
        let p = parent()?;
        if mac::is_full_screen_or_minimized(&p) {
            return None;
        }
        return mac::frame_top_left(&p);
    }
    #[cfg(not(target_os = "macos"))]
    None
}

/// Moves and sizes the browser window (top-left rect in screen points).
pub fn set_window_frame(r: [f64; 4]) {
    #[cfg(target_os = "macos")]
    if let Some(p) = parent() {
        mac::set_frame_top_left(&p, r);
    }
}

/// The screens' visible areas, top-left rects in screen points.
pub fn screen_areas() -> Vec<[f64; 4]> {
    #[cfg(target_os = "macos")]
    return mac::screen_areas();
    #[cfg(not(target_os = "macos"))]
    vec![]
}

/// Sends a key press to `key`'s page as if typed (test runs): through AppKit's event path, so
/// the browser's own shortcuts get it first, exactly as with a real keyboard. `mac` is the macOS
/// key code, `ch` the character, `mods` Chromium's modifier bits.
pub fn send_key(key: TabKey, mac: u16, ch: char, mods: u32) {
    focus_page(key);
    // Chromium gives its view the keys a moment after the focus call; a key sent at once can
    // reach the bare window instead and be lost.
    PENDING_KEY.with(|p| p.set(Some((key, mac, ch, mods))));
    #[cfg(target_os = "macos")]
    mac::on_main_after(150, send_pending_key);
}

thread_local! {
    static PENDING_KEY: std::cell::Cell<Option<(TabKey, u16, char, u32)>> = const { std::cell::Cell::new(None) };
}

extern "C" fn send_pending_key(_: *mut c_void) {
    let Some((key, code, ch, mods)) = PENDING_KEY.with(|p| p.take()) else { return };
    #[cfg(target_os = "macos")]
    ANCHOR_WIN.with(|a| {
        if let Some(a) = a.borrow_mut().take()
            && let Some(h) = a.browser.host()
        {
            h.close_browser(1);
        }
    });
    TABS.with(|t| {
        if let Some(ns) = t.borrow().get(&key).and_then(|w| w.ns.clone()) {
            ns.makeKeyWindow();
            mac::post_key(&ns, code, ch, mods);
        }
    });
}

thread_local! {
    /// The live scroll drive: (tab, events left, events sent).
    static DRIVE: std::cell::Cell<Option<(TabKey, u32, u32)>> = const { std::cell::Cell::new(None) };
    /// When the drive's next event is due: ticks keep to a 120 Hz grid instead of drifting.
    static DRIVE_DUE: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// Scrolls `key`'s page for `secs` as a trackpad flick through a feed does (120 events a
/// second, 1.5 s down then up, with gesture phases), from a main-queue timer, so the browser UI
/// runs as it does for a person. The page's `__benchStart`/`__benchStop` (tests/pages/bench.html)
/// run around it; with `LOINTAIN_PERF=1` the page's report and [`perf_line`] are printed at the
/// end. Live perf checks only (`LOINTAIN_POKE=…:scroll=6`).
pub fn drive_scroll(key: TabKey, secs: f64) {
    #[cfg(target_os = "macos")]
    mac::stalls::reset();
    *LATENESS.lock().unwrap() = pump::Lateness::new();
    #[cfg(target_os = "macos")]
    mac::MOVES_DROPPED.store(0, Ordering::Relaxed);
    eval(key, "window.__benchStart && window.__benchStart()");
    DRIVE.with(|d| d.set(Some((key, (secs * 120.0) as u32, 0))));
    DRIVE_DUE.with(|d| d.set(None));
    #[cfg(target_os = "macos")]
    mac::on_main_after(8, drive_tick);
}

#[cfg(target_os = "macos")]
extern "C" fn drive_tick(_: *mut c_void) {
    let Some((key, left, n)) = DRIVE.with(|d| d.get()) else { return };
    if left == 0 {
        DRIVE.with(|d| d.set(None));
        eprintln!("{}", perf_line());
        eval(key, "window.__benchStop && window.__benchStop()");
        return;
    }
    let step = n % 180;
    let phase = match step {
        0 => 1,
        179 => 4,
        _ => 2,
    };
    let down = (n / 180) % 2 == 0;
    ANCHOR_WIN.with(|a| {
        if let Some(a) = a.borrow_mut().take()
            && let Some(h) = a.browser.host()
        {
            h.close_browser(1);
        }
    });
    TABS.with(|t| {
        if let Some(ns) = t.borrow().get(&key).and_then(|w| w.ns.clone()) {
            let f = ns.frame();
            let at = (f.size.width * 0.3 + ((n * 7) % 300) as f64, f.size.height * 0.3 + ((n * 3) % 200) as f64);
            if std::env::var_os("LOINTAIN_PERF_PARENT_MOVES").is_some() {
                mac::post_parent_move(&ns, at);
            } else if std::env::var_os("LOINTAIN_PERF_REAL_POINTER").is_some() {
                mac::post_real_move(&ns, at);
            } else {
                mac::post_move(&ns, at);
            }
            mac::post_scroll(&ns, at, if down { -12 } else { 12 }, phase);
        }
    });
    DRIVE.with(|d| d.set(Some((key, left - 1, n + 1))));
    let now = std::time::Instant::now();
    let due = DRIVE_DUE.with(|d| d.get()).unwrap_or(now) + std::time::Duration::from_micros(8_333);
    DRIVE_DUE.with(|d| d.set(Some(due)));
    // Whole milliseconds: libdispatch's own rounding is spread over the grid by the due time.
    mac::on_main_after(due.saturating_duration_since(now).as_millis() as i64, drive_tick);
}

/// Clicks the middle of `key`'s page window through AppKit (test runs): what clicking the page
/// does to an open extension popup.
pub fn click_page(key: TabKey) {
    #[cfg(target_os = "macos")]
    ANCHOR_WIN.with(|a| {
        if let Some(a) = a.borrow_mut().take()
            && let Some(h) = a.browser.host()
        {
            h.close_browser(1);
        }
    });
    TABS.with(|t| {
        if let Some(ns) = t.borrow().get(&key).and_then(|w| w.ns.clone()) {
            let f = ns.frame();
            mac::post_click(&ns, objc2_foundation::NSPoint::new(f.size.width / 2.0, f.size.height / 2.0));
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Tab audio mute & event-driven audio signals (CefBrowserHost::SetAudioMuted + CDP Media/WebAudio)

thread_local! {
    /// Desired mute state for tabs before `on_after_created` finishes (or while queued in `PENDING`).
    static PENDING_MUTE: RefCell<HashMap<TabKey, bool>> = RefCell::new(HashMap::new());
    /// DevTools observer registrations created on `on_after_created` for event-driven audio signals.
    static AUDIO_CDP_REG: RefCell<HashMap<TabKey, Registration>> = RefCell::new(HashMap::new());
}

static AUDIO_TRACKERS: LazyLock<Mutex<HashMap<TabKey, TabAudioTracker>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Mutes (`true`) or unmutes (`false`) `key`'s Chromium page via `CefBrowserHost::SetAudioMuted`.
/// If the browser is still starting, the state is remembered and applied in `on_after_created`.
pub fn set_audio_muted(key: TabKey, muted: bool) {
    PENDING_MUTE.with(|m| {
        if muted {
            m.borrow_mut().insert(key, true);
        } else {
            m.borrow_mut().remove(&key);
        }
    });
    with_browser(key, |b| {
        if let Some(h) = b.host() {
            h.set_audio_muted(if muted { 1 } else { 0 });
        }
    });
    if debug() {
        eprintln!("[audio] tab={key} set_audio_muted={muted}");
    }
}

/// Attaches the DevTools observer and subscribes to `Media.enable` and `WebAudio.enable` so
/// Chromium pushes real audio-playback transitions without any polling.
fn subscribe_audio_events(key: TabKey, host: &BrowserHost) {
    AUDIO_CDP_REG.with(|regs| {
        if regs.borrow().contains_key(&key) {
            return;
        }
        let mut obs = LointainDevToolsObserver::new(key);
        if let Some(reg) = host.add_dev_tools_message_observer(Some(&mut obs)) {
            regs.borrow_mut().insert(key, reg);
            for method in ["Media.enable", "WebAudio.enable"] {
                let id = next_site_cdp_id();
                PENDING_SITE_CDP.lock().unwrap().insert(id, SiteCdpOp::AudioSubscribe);
                let msg = serde_json::json!({ "id": id, "method": method, "params": {} }).to_string();
                if host.send_dev_tools_message(Some(msg.as_bytes())) == 0 {
                    PENDING_SITE_CDP.lock().unwrap().remove(&id);
                }
            }
        }
    });
}

/// Clears tracked audio state for `key` (navigation, crash, or close). When `emit_stop` is true
/// and the tab was previously reported as playing, emits `Event::Audio { tab: key, playing: false }`.
fn clear_tab_audio(key: TabKey, emit_stop: bool) {
    let was_playing = AUDIO_TRACKERS.lock().unwrap().remove(&key).is_some_and(|t| t.emitted_playing);
    if emit_stop && was_playing {
        emit(Event::Audio { tab: key, playing: false });
    }
}

fn on_audio_cdp_event(key: TabKey, method: &str, params_json: &str) -> Option<bool> {
    let mut map = AUDIO_TRACKERS.lock().unwrap();
    let tracker = map.entry(key).or_default();
    let changed = tracker.handle_event(method, params_json);
    if let Some(playing) = changed && debug() {
        eprintln!("[audio] tab={key} playing={playing} ({method})");
    }
    changed
}

#[derive(Default)]
struct MediaPlayerState {
    playing: bool,
    /// `Some(true)` once audio tracks/codec are reported, `Some(false)` for confirmed video-only
    /// players with empty audio tracks, `None` before track metadata arrives.
    has_audio: Option<bool>,
}

/// Pure, event-driven per-tab tracker combining Chromium's CDP `Media` and `WebAudio` events.
/// Returns `Some(playing)` strictly when the tab's aggregate audible state transitions.
#[derive(Default)]
struct TabAudioTracker {
    players: HashMap<String, MediaPlayerState>,
    webaudio_running: std::collections::HashSet<String>,
    emitted_playing: bool,
}

impl TabAudioTracker {
    fn is_playing(&self) -> bool {
        !self.webaudio_running.is_empty()
            || self.players.values().any(|p| p.playing && p.has_audio != Some(false))
    }

    fn handle_event(&mut self, method: &str, params_json: &str) -> Option<bool> {
        let v: serde_json::Value = serde_json::from_str(params_json).ok()?;
        match method {
            "Media.playerEventsAdded" => {
                let pid = v.get("playerId")?.as_str()?;
                let events = v.get("events")?.as_array()?;
                let mut destroyed = false;
                let entry = self.players.entry(pid.to_string()).or_default();
                for ev in events {
                    let raw = ev.get("value").and_then(|x| x.as_str()).unwrap_or("");
                    let val = raw.trim().trim_matches('"');
                    match val {
                        "kPlay" => entry.playing = true,
                        "kPause" | "kEnded" | "kSuspended" => entry.playing = false,
                        "kWebMediaPlayerDestroyed" => {
                            entry.playing = false;
                            destroyed = true;
                        }
                        _ => {}
                    }
                }
                if destroyed {
                    self.players.remove(pid);
                }
            }
            "Media.playerPropertiesChanged" => {
                let pid = v.get("playerId")?.as_str()?;
                let props = v.get("properties")?.as_array()?;
                let entry = self.players.entry(pid.to_string()).or_default();
                for prop in props {
                    let name = prop.get("name").and_then(|x| x.as_str()).unwrap_or("");
                    let val = prop.get("value").and_then(|x| x.as_str()).unwrap_or("").trim();
                    match name {
                        "kAudioTracks" => {
                            let empty = val.is_empty() || val == "[]" || val == "null";
                            entry.has_audio = Some(!empty);
                        }
                        "kAudioCodecName" | "kAudioDecoderName" => {
                            if !val.is_empty() && val != "unknown" && val != "\"\"" {
                                entry.has_audio = Some(true);
                            }
                        }
                        "kIsAudioDecodingUnsupported" if val == "true" => {
                            entry.has_audio = Some(false);
                        }
                        _ => {}
                    }
                }
            }
            "Media.playerErrorsRaised" => {
                if let Some(pid) = v.get("playerId").and_then(|x| x.as_str())
                    && let Some(p) = self.players.get_mut(pid)
                {
                    p.playing = false;
                }
            }
            "WebAudio.contextCreated" | "WebAudio.contextChanged" => {
                let ctx = v.get("context")?;
                let cid = ctx.get("contextId")?.as_str()?;
                let state = ctx.get("contextState").and_then(|x| x.as_str()).unwrap_or("");
                if state == "running" {
                    self.webaudio_running.insert(cid.to_string());
                } else {
                    self.webaudio_running.remove(cid);
                }
            }
            "WebAudio.contextWillBeDestroyed" => {
                if let Some(cid) = v.get("contextId").and_then(|x| x.as_str()) {
                    self.webaudio_running.remove(cid);
                }
            }
            _ => return None,
        }
        let now = self.is_playing();
        if now != self.emitted_playing {
            self.emitted_playing = now;
            Some(now)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod audio_tracker_tests {
    use super::TabAudioTracker;

    #[test]
    fn media_play_pause_ended_and_dedup_emit_only_on_transitions() {
        let mut t = TabAudioTracker::default();
        assert_eq!(
            t.handle_event(
                "Media.playerEventsAdded",
                r#"{"playerId":"p1","events":[{"value":"\"kPlay\""}]}"#,
            ),
            Some(true)
        );
        // Repeated kPlay does not emit a duplicate event.
        assert_eq!(
            t.handle_event(
                "Media.playerEventsAdded",
                r#"{"playerId":"p1","events":[{"value":"\"kPlay\""}]}"#,
            ),
            None
        );
        assert_eq!(
            t.handle_event(
                "Media.playerEventsAdded",
                r#"{"playerId":"p1","events":[{"value":"\"kPause\""}]}"#,
            ),
            Some(false)
        );
        // Repeated pause does not emit.
        assert_eq!(
            t.handle_event(
                "Media.playerEventsAdded",
                r#"{"playerId":"p1","events":[{"value":"\"kEnded\""}]}"#,
            ),
            None
        );
    }

    #[test]
    fn video_only_player_with_empty_audio_tracks_is_not_audible() {
        let mut t = TabAudioTracker::default();
        assert_eq!(
            t.handle_event(
                "Media.playerPropertiesChanged",
                r#"{"playerId":"v1","properties":[{"name":"kAudioTracks","value":"[]"}]}"#,
            ),
            None
        );
        assert_eq!(
            t.handle_event(
                "Media.playerEventsAdded",
                r#"{"playerId":"v1","events":[{"value":"\"kPlay\""}]}"#,
            ),
            None
        );
    }

    #[test]
    fn webaudio_running_and_suspended_transitions() {
        let mut t = TabAudioTracker::default();
        assert_eq!(
            t.handle_event(
                "WebAudio.contextCreated",
                r#"{"context":{"contextId":"c1","contextState":"suspended"}}"#,
            ),
            None
        );
        assert_eq!(
            t.handle_event(
                "WebAudio.contextChanged",
                r#"{"context":{"contextId":"c1","contextState":"running"}}"#,
            ),
            Some(true)
        );
        assert_eq!(
            t.handle_event("WebAudio.contextWillBeDestroyed", r#"{"contextId":"c1"}"#),
            Some(false)
        );
    }
}

#[cfg(test)]
mod zoom_tests {
    use super::{Event, zoom_level_to_percent};

    #[test]
    fn zoom_level_to_percent_matches_chromium_steps() {
        assert_eq!(zoom_level_to_percent(0.0), 100);
        // Blink kTextSizeMultiplierRatio = 1.2: log_1.2(factor)
        let lvl = |factor: f64| factor.ln() / 1.2_f64.ln();
        for pct in [25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500] {
            assert_eq!(zoom_level_to_percent(lvl(pct as f64 / 100.0)), pct);
        }
        assert_eq!(zoom_level_to_percent(f64::NAN), 100);
        assert_eq!(zoom_level_to_percent(f64::INFINITY), 100);
    }

    #[test]
    fn zoom_events_round_trip_in_trace_format() {
        let ev = Event::Zoom { tab: 3, percent: 125, can_in: true, can_out: true };
        let json = serde_json::to_string(&ev).unwrap();
        assert_eq!(serde_json::from_str::<Event>(&json).unwrap(), ev);
        let menu = Event::ZoomMenu { tab: 4 };
        assert_eq!(serde_json::from_str::<Event>(&serde_json::to_string(&menu).unwrap()).unwrap(), menu);
        assert_eq!(serde_json::from_str::<Event>(&serde_json::to_string(&Event::ZoomDismiss).unwrap()).unwrap(), Event::ZoomDismiss);
    }

    #[test]
    fn nav_history_parse_and_round_trip() {
        let json = r#"{"currentIndex":2,"entries":[{"id":10,"url":"https://a.example/","title":"Alpha"},{"id":11,"url":"https://b.example/path","title":""},{"id":12,"url":"https://c.example/","title":"Gamma"},{"id":13,"url":"https://d.example/","title":"Delta"}]}"#;
        let (idx, entries) = crate::parse_nav_history_result(json).expect("valid CDP nav history");
        assert_eq!(idx, 2);
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0], crate::NavHistoryEntry { id: 10, url: "https://a.example/".into(), title: "Alpha".into() });
        assert_eq!(entries[1], crate::NavHistoryEntry { id: 11, url: "https://b.example/path".into(), title: "".into() });
        assert_eq!(entries[3].id, 13);

        // Out-of-bounds or negative currentIndex clamps safely.
        assert!(crate::parse_nav_history_result(r#"{"currentIndex":-1,"entries":[]}"#).is_none());
        let (clamped, _) = crate::parse_nav_history_result(r#"{"currentIndex":99,"entries":[{"id":1,"url":"https://x.test","title":"X"}]}"#).unwrap();
        assert_eq!(clamped, 0);

        let ev = Event::NavHistory { tab: 7, req: 3, current_index: idx, entries };
        assert_eq!(serde_json::from_str::<Event>(&serde_json::to_string(&ev).unwrap()).unwrap(), ev);
        assert_eq!(
            serde_json::from_str::<Event>(&serde_json::to_string(&Event::NavHistoryDismiss).unwrap()).unwrap(),
            Event::NavHistoryDismiss
        );
    }
}

/// Parses CDP `Page.getNavigationHistory` JSON into `(current_index, entries)`.
pub fn parse_nav_history_result(json_text: &str) -> Option<(usize, Vec<NavHistoryEntry>)> {
    let v: serde_json::Value = serde_json::from_str(json_text).ok()?;
    let raw_entries = v.get("entries")?.as_array()?;
    let mut entries = Vec::with_capacity(raw_entries.len());
    for item in raw_entries {
        let id = item.get("id")?.as_i64().and_then(|n| i32::try_from(n).ok())?;
        let url = item.get("url").and_then(|u| u.as_str()).unwrap_or_default().to_string();
        let title = item.get("title").and_then(|t| t.as_str()).unwrap_or_default().to_string();
        entries.push(NavHistoryEntry { id, url, title });
    }
    if entries.is_empty() {
        return None;
    }
    let idx = v.get("currentIndex")?.as_u64()? as usize;
    Some((idx.min(entries.len() - 1), entries))
}

/// True when a Chromium `cef_errorcode_t` represents a certificate, TLS/SSL, or security/policy
/// interstitial that must remain owned by Chromium rather than replaced by Lointain's recovery UI.
pub fn is_protected_security_error(code: i32, error_text: &str) -> bool {
    // Certificate errors (-200..-299) and certificate verifier/database changes.
    if (-299..=-200).contains(&code) || matches!(code, -714 | -716) {
        return true;
    }
    // SSL/TLS protocol, handshake, cipher, pinning, and CT errors.
    if matches!(
        code,
        -107 | -110 | -113 | -114 | -123 | -125 | -126 | -134 | -135 | -136 | -141 | -150 | -153
            | -156 | -159 | -164 | -167 | -168 | -169 | -171 | -172 | -177 | -181 | -182
    ) {
        return true;
    }
    // Security/policy blocks (HSTS/cleartext, unsafe port/redirect, CSP/ORB/admin blocks, insecure response).
    if matches!(code, -22 | -27 | -29 | -30 | -32 | -34 | -35 | -311 | -312 | -385 | -501) {
        return true;
    }
    let upper = error_text.trim().to_ascii_uppercase();
    upper.starts_with("ERR_CERT_")
        || upper.starts_with("ERR_SSL_")
        || upper.starts_with("ERR_INSECURE_")
        || upper.starts_with("ERR_BLOCKED_BY_")
        || upper.starts_with("ERR_UNSAFE_")
        || upper.starts_with("ERR_CLEARTEXT_")
        || upper.starts_with("ERR_CERTIFICATE_")
}

/// True when a Chromium load error should NOT trigger Lointain's page recovery view:
/// - `ERR_NONE` (0)
/// - `ERR_ABORTED` (-3): intentional user stop, replaced navigation, or navigation handed off to a download
/// - Any certificate / TLS / security interstitial ([`is_protected_security_error`]).
pub fn is_ignored_load_error(code: i32, error_text: &str) -> bool {
    code == 0 || code == -3 || is_protected_security_error(code, error_text)
}

/// True ONLY when Chromium reported genuine offline evidence (`ERR_INTERNET_DISCONNECTED` / `-106`).
pub fn is_offline_error(code: i32, error_text: &str) -> bool {
    code == -106 || error_text.trim().eq_ignore_ascii_case("ERR_INTERNET_DISCONNECTED")
}

/// Canonical Chromium error symbol for truthful technical details.
pub fn error_code_name(code: i32, error_text: &str) -> String {
    let known = match code {
        -2 => Some("ERR_FAILED"),
        -6 => Some("ERR_FILE_NOT_FOUND"),
        -7 => Some("ERR_TIMED_OUT"),
        -20 => Some("ERR_BLOCKED_BY_CLIENT"),
        -21 => Some("ERR_NETWORK_CHANGED"),
        -33 => Some("ERR_NETWORK_ACCESS_REVOKED"),
        -100 => Some("ERR_CONNECTION_CLOSED"),
        -101 => Some("ERR_CONNECTION_RESET"),
        -102 => Some("ERR_CONNECTION_REFUSED"),
        -103 => Some("ERR_CONNECTION_ABORTED"),
        -104 => Some("ERR_CONNECTION_FAILED"),
        -105 => Some("ERR_NAME_NOT_RESOLVED"),
        -106 => Some("ERR_INTERNET_DISCONNECTED"),
        -108 => Some("ERR_ADDRESS_INVALID"),
        -109 => Some("ERR_ADDRESS_UNREACHABLE"),
        -111 => Some("ERR_TUNNEL_CONNECTION_FAILED"),
        -118 => Some("ERR_CONNECTION_TIMED_OUT"),
        -130 => Some("ERR_PROXY_CONNECTION_FAILED"),
        -137 => Some("ERR_NAME_RESOLUTION_FAILED"),
        -138 => Some("ERR_NETWORK_ACCESS_DENIED"),
        -300 => Some("ERR_INVALID_URL"),
        -301 => Some("ERR_DISALLOWED_URL_SCHEME"),
        -302 => Some("ERR_UNKNOWN_URL_SCHEME"),
        -310 => Some("ERR_TOO_MANY_REDIRECTS"),
        -320 => Some("ERR_INVALID_RESPONSE"),
        -324 => Some("ERR_EMPTY_RESPONSE"),
        -331 => Some("ERR_NETWORK_IO_SUSPENDED"),
        -370 => Some("ERR_INVALID_HTTP_RESPONSE"),
        -379 => Some("ERR_HTTP_RESPONSE_CODE_FAILURE"),
        -800 => Some("ERR_DNS_MALFORMED_RESPONSE"),
        -803 => Some("ERR_DNS_TIMED_OUT"),
        -817 => Some("ERR_DNS_SERVER_FAILURE"),
        -819 => Some("ERR_DNS_REFUSED"),
        _ => None,
    };
    if let Some(name) = known {
        return name.to_string();
    }
    let trimmed = error_text.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    if code != 0 {
        return format!("ERR_CODE_{code}");
    }
    String::new()
}

fn termination_status_summary(status: TerminationStatus) -> &'static str {
    use cef::sys::cef_termination_status_t as T;
    match *status.as_ref() {
        T::TS_PROCESS_WAS_KILLED => "The page process was terminated.",
        T::TS_PROCESS_CRASHED => "The page process crashed.",
        T::TS_PROCESS_OOM => "The page ran out of memory.",
        T::TS_LAUNCH_FAILED => "The page process failed to start.",
        T::TS_INTEGRITY_FAILURE => "The page process was terminated due to an integrity failure.",
        T::TS_EVICTED_FOR_MEMORY => "The page process was terminated to reclaim memory.",
        _ => "The page process ended unexpectedly.",
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

    #[test]
    fn certificate_and_security_interstitials_are_protected() {
        for code in [-200, -201, -202, -206, -207, -214, -107, -113, -150, -501, -29, -30, -312] {
            assert!(is_protected_security_error(code, ""), "code {code} must be protected");
            assert!(is_ignored_load_error(code, ""), "code {code} must not trigger Lointain recovery");
        }
        assert!(is_protected_security_error(-999, "ERR_CERT_AUTHORITY_INVALID"));
        assert!(is_protected_security_error(-999, "ERR_SSL_PROTOCOL_ERROR"));
        assert!(is_ignored_load_error(-3, "ERR_ABORTED"), "ERR_ABORTED (cancel/download) must be ignored");
        assert!(is_ignored_load_error(0, "ERR_NONE"), "ERR_NONE must be ignored");
    }

    #[test]
    fn ordinary_network_errors_trigger_recovery_and_only_disconnected_is_offline() {
        for (code, expected) in [
            (-105, "ERR_NAME_NOT_RESOLVED"),
            (-102, "ERR_CONNECTION_REFUSED"),
            (-118, "ERR_CONNECTION_TIMED_OUT"),
            (-109, "ERR_ADDRESS_UNREACHABLE"),
            (-324, "ERR_EMPTY_RESPONSE"),
        ] {
            assert!(!is_ignored_load_error(code, ""), "code {code} should trigger recovery");
            assert!(!is_offline_error(code, expected), "code {code} must not be classified as offline");
            assert_eq!(error_code_name(code, ""), expected);
        }
        assert!(!is_ignored_load_error(-106, ""));
        assert!(is_offline_error(-106, ""));
        assert!(is_offline_error(0, "ERR_INTERNET_DISCONNECTED"));
        assert_eq!(error_code_name(-106, ""), "ERR_INTERNET_DISCONNECTED");
    }

    #[test]
    fn recovery_detail_events_round_trip_without_breaking_legacy_traces() {
        let d = Event::LoadFailedDetail {
            tab: 3,
            url: "https://fieldnotes.travel/".into(),
            code: -105,
            error: "ERR_NAME_NOT_RESOLVED".into(),
        };
        assert_eq!(serde_json::from_str::<Event>(&serde_json::to_string(&d).unwrap()).unwrap(), d);

        let c = Event::CrashedDetail {
            tab: 3,
            status: "The page process crashed.".into(),
            code: 11,
            error: String::new(),
        };
        assert_eq!(serde_json::from_str::<Event>(&serde_json::to_string(&c).unwrap()).unwrap(), c);

        // Legacy trace events still deserialize cleanly.
        assert_eq!(
            serde_json::from_str::<Event>(r#"{"LoadFailed":[3,"http://127.0.0.1:1/nothing.html"]}"#).unwrap(),
            Event::LoadFailed(3, "http://127.0.0.1:1/nothing.html".into())
        );
        assert_eq!(serde_json::from_str::<Event>(r#"{"Crashed":3}"#).unwrap(), Event::Crashed(3));
    }

    #[test]
    fn page_menu_command_validation_allows_root_and_extension_submenus_but_rejects_unsupported_submenus() {
        // Uses real Chromium 158.0.8127.108 RuntimeStyle::CHROME IDs observed on macOS editable
        // fields: root edit commands (50154 Undo, 50156 Select All, 50164 Language Settings),
        // extension root (49000) and nested submenus (49001 -> 49002..49007), plus macOS
        // TextServicesContextMenu submenus (103 Writing Direction, 100 Speech) whose separate
        // submenu delegates SIGTRAP if dispatched via root RunContextMenuCallback::cont(id).
        let items = vec![
            ContextMenuItem {
                command_id: 50154,
                label: "Undo".into(),
                enabled: false,
                checked: false,
                separator: false,
                submenu: vec![],
            },
            ContextMenuItem {
                command_id: 50156,
                label: "Select All".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![],
            },
            ContextMenuItem {
                command_id: 50164,
                label: "Language Settings".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![],
            },
            ContextMenuItem {
                command_id: -1,
                label: String::new(),
                enabled: false,
                checked: false,
                separator: true,
                submenu: vec![],
            },
            ContextMenuItem {
                command_id: 49000,
                label: "Single Ext Root".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![],
            },
            ContextMenuItem {
                command_id: 49001,
                label: "Multi Ext Submenu".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![
                    ContextMenuItem {
                        command_id: 49002,
                        label: "Ext Leaf One".into(),
                        enabled: true,
                        checked: false,
                        separator: false,
                        submenu: vec![],
                    },
                    ContextMenuItem {
                        command_id: 49003,
                        label: "Ext Leaf Disabled".into(),
                        enabled: false,
                        checked: false,
                        separator: false,
                        submenu: vec![],
                    },
                    ContextMenuItem {
                        command_id: 49004,
                        label: "Ext Nested Group".into(),
                        enabled: true,
                        checked: false,
                        separator: false,
                        submenu: vec![ContextMenuItem {
                            command_id: 49005,
                            label: "Ext Deep Leaf".into(),
                            enabled: true,
                            checked: true,
                            separator: false,
                            submenu: vec![],
                        }],
                    },
                    ContextMenuItem {
                        command_id: 49006,
                        label: "Ext Disabled Nested Group".into(),
                        enabled: false,
                        checked: false,
                        separator: false,
                        submenu: vec![ContextMenuItem {
                            command_id: 49007,
                            label: "Child Of Disabled Group".into(),
                            enabled: true,
                            checked: false,
                            separator: false,
                            submenu: vec![],
                        }],
                    },
                    // Non-extension command spoofed inside an extension submenu must still be rejected.
                    ContextMenuItem {
                        command_id: 105,
                        label: "Spoofed Non-Ext Child".into(),
                        enabled: true,
                        checked: false,
                        separator: false,
                        submenu: vec![],
                    },
                ],
            },
            ContextMenuItem {
                command_id: 49010,
                label: "Disabled Root Ext Submenu".into(),
                enabled: false,
                checked: false,
                separator: false,
                submenu: vec![ContextMenuItem {
                    command_id: 49011,
                    label: "Child Of Disabled Root Ext".into(),
                    enabled: true,
                    checked: false,
                    separator: false,
                    submenu: vec![],
                }],
            },
            ContextMenuItem {
                command_id: 103,
                label: "Writing Direction".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![
                    ContextMenuItem {
                        command_id: 104,
                        label: "Default".into(),
                        enabled: true,
                        checked: true,
                        separator: false,
                        submenu: vec![],
                    },
                    ContextMenuItem {
                        command_id: 105,
                        label: "Left to Right".into(),
                        enabled: true,
                        checked: false,
                        separator: false,
                        submenu: vec![],
                    },
                    ContextMenuItem {
                        command_id: 106,
                        label: "Right to Left".into(),
                        enabled: true,
                        checked: false,
                        separator: false,
                        submenu: vec![],
                    },
                    // Extension-range ID inside a non-extension submenu must still be rejected.
                    ContextMenuItem {
                        command_id: 49099,
                        label: "Spoofed Ext Inside Native Submenu".into(),
                        enabled: true,
                        checked: false,
                        separator: false,
                        submenu: vec![],
                    },
                ],
            },
            ContextMenuItem {
                command_id: 100,
                label: "Speech".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![
                    ContextMenuItem {
                        command_id: 101,
                        label: "Start Speaking".into(),
                        enabled: true,
                        checked: false,
                        separator: false,
                        submenu: vec![],
                    },
                    ContextMenuItem {
                        command_id: 102,
                        label: "Stop Speaking".into(),
                        enabled: false,
                        checked: false,
                        separator: false,
                        submenu: vec![],
                    },
                ],
            },
        ];

        let allowed = collect_allowed_menu_commands(&items);
        assert!(allowed.contains(&50156), "enabled root Chrome Select All must be allowed");
        assert!(allowed.contains(&50164), "enabled root Language Settings must be allowed");
        assert!(allowed.contains(&49000), "enabled root extension leaf must be allowed");
        assert!(allowed.contains(&49002), "enabled nested extension leaf must be allowed");
        assert!(allowed.contains(&49005), "enabled deeply nested extension leaf must be allowed");

        assert!(!allowed.contains(&50154), "disabled root item must be rejected");
        assert!(!allowed.contains(&49001), "extension submenu container must never execute as leaf");
        assert!(!allowed.contains(&49003), "disabled nested extension leaf must be rejected");
        assert!(!allowed.contains(&49004), "nested extension submenu container must never execute as leaf");
        assert!(!allowed.contains(&49006), "disabled nested extension container must be rejected");
        assert!(!allowed.contains(&49007), "child of disabled nested extension submenu must be rejected");
        assert!(!allowed.contains(&49010), "disabled root extension submenu container must be rejected");
        assert!(!allowed.contains(&49011), "child of disabled root extension submenu must be rejected");
        assert!(!allowed.contains(&49099), "extension-range child inside non-extension submenu must be rejected");
        assert!(!allowed.contains(&103), "Writing Direction submenu container must be rejected");
        assert!(!allowed.contains(&104), "Writing Direction submenu leaf must be rejected");
        assert!(!allowed.contains(&105), "Writing Direction / spoofed non-ext leaf must be rejected");
        assert!(!allowed.contains(&106), "Writing Direction > Right to Left must be rejected");
        assert!(!allowed.contains(&100), "Speech submenu container must be rejected");
        assert!(!allowed.contains(&101), "Speech > Start Speaking must be rejected");
        assert!(!allowed.contains(&102), "Speech > Stop Speaking must be rejected");
        assert!(!allowed.contains(&117), "fabricated Alloy MENU_ID_SELECT_ALL must be rejected");
        assert!(!allowed.contains(&-1), "separator sentinel must be rejected");

        // Matching req + allowed root or extension leaf -> Execute.
        for ok_id in [50156, 50164, 49000, 49002, 49005] {
            assert_eq!(resolve_page_menu_command(Some((7, &allowed)), 7, ok_id), PageMenuDispatch::Execute(ok_id));
            assert!(is_valid_menu_command(&items, ok_id));
        }
        // Matching req + fabricated/disabled/disabled-ancestor/submenu-container/non-ext-submenu -> Cancel.
        for bad in [117, 50154, 49001, 49003, 49004, 49006, 49007, 49010, 49011, 49099, 103, 104, 105, 106, 100, 101, 102] {
            assert_eq!(
                resolve_page_menu_command(Some((7, &allowed)), 7, bad),
                PageMenuDispatch::Cancel,
                "command {bad} must cancel instead of executing"
            );
            assert!(!is_valid_menu_command(&items, bad));
        }
        // Stale req or already dismissed/consumed -> IgnoreStale.
        assert_eq!(resolve_page_menu_command(Some((8, &allowed)), 7, 49002), PageMenuDispatch::IgnoreStale);
        assert_eq!(resolve_page_menu_command(None, 7, 49002), PageMenuDispatch::IgnoreStale);
    }

    #[test]
    fn switcher_key_down_classification_intercepts_before_cef_suppresses_keyup() {
        assert_eq!(
            classify_switcher_key_down(false, MAC_VK_TAB, true, false, false, true),
            SwitcherKeyAction::StartAndStep { reverse: false }
        );
        assert_eq!(
            classify_switcher_key_down(false, MAC_VK_TAB, true, true, false, true),
            SwitcherKeyAction::StartAndStep { reverse: true }
        );
        assert_eq!(
            classify_switcher_key_down(false, MAC_VK_TAB, true, false, false, false),
            SwitcherKeyAction::Pass,
            "unbound Ctrl+Tab must pass through to the page"
        );
        assert_eq!(
            classify_switcher_key_down(false, MAC_VK_TAB, false, false, false, true),
            SwitcherKeyAction::Pass,
            "plain Tab must pass through to the page"
        );
        assert_eq!(
            classify_switcher_key_down(true, MAC_VK_TAB, true, true, false, false),
            SwitcherKeyAction::Step { reverse: true }
        );
        assert_eq!(
            classify_switcher_key_down(true, MAC_VK_ESCAPE, true, false, false, false),
            SwitcherKeyAction::Cancel
        );
        assert_eq!(
            classify_switcher_key_down(true, MAC_VK_RETURN, true, false, false, false),
            SwitcherKeyAction::Commit
        );
        assert_eq!(
            classify_switcher_key_down(true, MAC_VK_LEFT, true, false, false, false),
            SwitcherKeyAction::Step { reverse: true }
        );
        assert_eq!(
            classify_switcher_key_down(true, MAC_VK_RIGHT, true, false, false, false),
            SwitcherKeyAction::Step { reverse: false }
        );
        assert_eq!(
            classify_switcher_key_down(true, MAC_VK_TAB, true, false, true, true),
            SwitcherKeyAction::Pass,
            "Cmd/Alt chords must not hijack switcher"
        );
    }

    #[test]
    fn modifier_ledger_balances_ctrl_and_shift_across_all_switcher_and_focus_sequences() {
        const P1: isize = 101;
        const P2: isize = 102;
        const OVERLAY: isize = 200;

        // T5: Ctrl+Shift+Tab on P1, release Ctrl BEFORE Shift, switch to P2, then release Shift.
        let mut m = ModifierLedger::default();
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_CONTROL, true, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_SHIFT, true, true),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );
        // Ctrl released on P1 while Shift still held -> P1 gets native Ctrl keyup.
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_CONTROL, false, true),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );
        // Commit hides P1 -> flushes held Shift cleanly to P1 before hiding.
        assert_eq!(
            m.flush_window(P1),
            vec![SyntheticFlags { target_window: P1, key_code: MAC_VK_SHIFT, ctrl: false, shift: false }]
        );
        // Physical Shift release arrives at newly focused P2 -> suppressed (zero orphan on P2!).
        assert_eq!(
            m.on_flags_changed(P2, true, MAC_VK_SHIFT, false, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: true }
        );
        assert_eq!(m, ModifierLedger::default());

        // T5 variant (split view, P1 NOT hidden when Shift releases on P2): forwards Shift up to P1, suppresses P2.
        let mut m = ModifierLedger::default();
        m.on_flags_changed(P1, true, MAC_VK_CONTROL, true, false);
        m.on_flags_changed(P1, true, MAC_VK_SHIFT, true, true);
        m.on_flags_changed(P1, true, MAC_VK_CONTROL, false, true);
        assert_eq!(
            m.on_flags_changed(P2, true, MAC_VK_SHIFT, false, false),
            FlagsDecision {
                synthesize: vec![SyntheticFlags { target_window: P1, key_code: MAC_VK_SHIFT, ctrl: false, shift: false }],
                suppress_incoming: true,
            }
        );

        // T6: Hold Ctrl on P2, overlay opens, press Shift on overlay, release Ctrl on overlay,
        // commit returns to P2, release Shift on P2.
        let mut m = ModifierLedger::default();
        assert_eq!(
            m.on_flags_changed(P2, true, MAC_VK_CONTROL, true, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );
        // Shift pressed while overlay holds focus -> P2 never saw Shift down.
        assert_eq!(
            m.on_flags_changed(OVERLAY, false, MAC_VK_SHIFT, true, true),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );
        // Ctrl released while overlay holds focus -> synthesizes Ctrl up to P2 with shift=false!
        assert_eq!(
            m.on_flags_changed(OVERLAY, false, MAC_VK_CONTROL, false, true),
            FlagsDecision {
                synthesize: vec![SyntheticFlags { target_window: P2, key_code: MAC_VK_CONTROL, ctrl: false, shift: false }],
                suppress_incoming: false,
            }
        );
        // Shift released after focus returns to P2 -> suppressed (zero orphan Shift up on P2!).
        assert_eq!(
            m.on_flags_changed(P2, true, MAC_VK_SHIFT, false, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: true }
        );

        // T7: Hold Ctrl on P2, overlay opens, Return commits to P1 (hiding P2), then release Ctrl on P1.
        let mut m = ModifierLedger::default();
        m.on_flags_changed(P2, true, MAC_VK_CONTROL, true, false);
        // P2 hides on commit -> flushes Ctrl up to P2 while P2 is still visible.
        assert_eq!(
            m.flush_window(P2),
            vec![SyntheticFlags { target_window: P2, key_code: MAC_VK_CONTROL, ctrl: false, shift: false }]
        );
        // Ctrl released later over newly focused P1 -> suppressed (zero orphan Ctrl up on P1!).
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_CONTROL, false, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: true }
        );

        // Cancel (Escape): Ctrl down on P1, overlay opens, Shift pressed on overlay, Esc cancels
        // back to P1, then Shift released on P1 (suppressed!), then Ctrl released on P1 (balanced!).
        let mut m = ModifierLedger::default();
        m.on_flags_changed(P1, true, MAC_VK_CONTROL, true, false);
        m.on_flags_changed(OVERLAY, false, MAC_VK_SHIFT, true, true);
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_SHIFT, true, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: true }
        );
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_CONTROL, false, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );

        // KeyUp guard: overlapping Tab + Return consumed by switcher never leak to page windows.
        let mut guard = SwitcherKeyupGuard::default();
        guard.record_down(MAC_VK_TAB);
        guard.record_down(MAC_VK_RETURN);
        assert!(guard.take_up(MAC_VK_TAB, true), "consumed Tab keyup must not leak to page");
        assert!(guard.take_up(MAC_VK_RETURN, true), "consumed Return keyup must not leak to page");
        assert!(!guard.take_up(MAC_VK_TAB, true), "subsequent normal Tab keyup must pass");

        // T14: Control held on P1, app resigns active (Finder in front), Control released in Finder,
        // user returns to P1 and presses Shift+P -> resign-active flushed Control cleanly, so Shift
        // down/up sees zero stale Control and zero invented flags.
        let mut m = ModifierLedger::default();
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_CONTROL, true, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );
        assert_eq!(
            m.flush_all(),
            vec![SyntheticFlags { target_window: P1, key_code: MAC_VK_CONTROL, ctrl: false, shift: false }]
        );
        assert_eq!(m, ModifierLedger::default());
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_SHIFT, false, true),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_SHIFT, false, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );
        assert_eq!(m, ModifierLedger::default());

        // Stale-modifier reconciliation without resign-active: even if Control was somehow cleared
        // outside Lointain without resign-active firing, a subsequent Shift down/up with ctrl_flag=false
        // reconciles Control up cleanly and NEVER invents ctrl=true on any synthetic event.
        let mut m = ModifierLedger::default();
        m.on_flags_changed(P1, true, MAC_VK_CONTROL, true, false);
        let d_down = m.on_flags_changed(P1, true, MAC_VK_SHIFT, false, true);
        assert_eq!(
            d_down,
            FlagsDecision {
                synthesize: vec![SyntheticFlags { target_window: P1, key_code: MAC_VK_CONTROL, ctrl: false, shift: false }],
                suppress_incoming: false,
            }
        );
        let d_up = m.on_flags_changed(P1, true, MAC_VK_SHIFT, false, false);
        assert_eq!(d_up, FlagsDecision { synthesize: vec![], suppress_incoming: false });
        assert_eq!(m, ModifierLedger::default());

        // Never-invent-flags property: if a real event has ctrl_flag=false (or shift_flag=false),
        // no synthesized event may ever set ctrl=true (or shift=true).
        for &(ctrl_owner, shift_owner) in &[(None, None), (Some(P1), None), (None, Some(P1)), (Some(P1), Some(P1)), (Some(P1), Some(P2))] {
            for &(target, is_page) in &[(P1, true), (P2, true), (OVERLAY, false)] {
                for &vk in &[MAC_VK_CONTROL, MAC_VK_RIGHT_CONTROL, MAC_VK_SHIFT, MAC_VK_RIGHT_SHIFT, 55 /* Cmd */] {
                    for &cf in &[false, true] {
                        for &sf in &[false, true] {
                            let mut ledger = ModifierLedger {
                                ctrl: ctrl_owner.map(|window| HeldMod { window, key_code: MAC_VK_CONTROL }),
                                shift: shift_owner.map(|window| HeldMod { window, key_code: MAC_VK_SHIFT }),
                            };
                            let dec = ledger.on_flags_changed(target, is_page, vk, cf, sf);
                            for syn in &dec.synthesize {
                                if !cf {
                                    assert!(!syn.ctrl, "must never invent ctrl=true when real ctrl_flag=false: {syn:?}");
                                }
                                if !sf {
                                    assert!(!syn.shift, "must never invent shift=true when real shift_flag=false: {syn:?}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
