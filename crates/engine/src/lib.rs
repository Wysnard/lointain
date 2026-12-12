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

pub use seam::{Command, Engine};

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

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
    /// The page's renderer stopped (crashed, killed, out of memory).
    Crashed(TabKey),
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
    Ready,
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
            Some(LointainClient::new(POPUP))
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
}

thread_local! {
    static TABS: RefCell<HashMap<TabKey, TabWin>> = RefCell::new(HashMap::new());
    static PENDING: RefCell<Vec<(TabKey, String, bool)>> = const { RefCell::new(Vec::new()) };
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
    NOT_PARENT.lock().unwrap().push(window_number as isize);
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
    let mut client = LointainClient::new(key);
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
        } else if let (Some(p), Some(n)) = (parent(), ns.as_ref()) {
            mac::adopt(&p, n, *RADIUS.lock().unwrap());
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
    TABS.with(|t| t.borrow_mut().insert(key, TabWin { view, window, ns, visible: false, cdp_reg: None }));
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
    if let Some(tab) = tab {
        #[cfg(target_os = "macos")]
        if let Some(ns) = &tab.ns {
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
        SHOWN.with(|s| s.set(key.map(|k| (k, rect))));
        ANCHOR_WIN.with(|a| {
        if let Some(a) = a.borrow_mut().take()
            && let Some(h) = a.browser.host()
        {
            h.close_browser(1);
        }
    });
    TABS.with(|t| {
            for (k, tab) in t.borrow_mut().iter_mut() {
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
        place_popover();
    }
}

// ---------------------------------------------------------------------------------------------
// The extension popup panel
//
// Chrome opens an extension's popup only in a window with its own toolbar, and CEF makes every
// browser it hosts in a view a toolbar-less "popup" window (chrome_browser_host_impl.cc), so
// `chrome.action.openPopup()` refuses ("Browser window has no toolbar"). Lointain opens the popup
// page itself, in a panel pinned to the page's top-right corner and sized to the page as Chrome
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
    url: String,
}

struct AnchorWin {
    browser: Browser,
    #[cfg(target_os = "macos")]
    ns: Option<objc2::rc::Retained<objc2_app_kit::NSWindow>>,
}

thread_local! {
    static POP: RefCell<Option<Pop>> = const { RefCell::new(None) };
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
    static SHOWN: std::cell::Cell<Option<(TabKey, [f64; 4])>> = const { std::cell::Cell::new(None) };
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
    let mut client = LointainClient::new(ANCHOR);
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
    let mut client = LointainClient::new(POPOVER);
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
    POP.with(|p| *p.borrow_mut() = Some(Pop { window, view, ns, tab, size: (360, 240), url: url.to_string() }));
    place_popover();
    #[cfg(target_os = "macos")]
    POP.with(|p| {
        if let (false, false, Some(n)) = (HIDDEN.load(Ordering::SeqCst), BACKGROUND.load(Ordering::Relaxed), p.borrow().as_ref().and_then(|p| p.ns.clone())) {
            n.makeKeyAndOrderFront(None);
            let fade = POP_LOOK.lock().unwrap().fade;
            if fade > 0.0 {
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
            if pop.tab != key {
                return;
            }
            let r = popover_rect(page, pop.size, POP_LEFT.load(Ordering::SeqCst));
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
                mac::set_visible(ns, true);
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
pub fn reload(key: TabKey) {
    with_browser(key, |b| b.reload());
}

/// Zooms the page in (`1`), out (`-1`) or back to 100 % (`0`), as Chrome's ⌘+ / ⌘- / ⌘0.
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
        let shown = TABS.with(|t| {
            let t = t.borrow();
            let tab = t.get(&key)?;
            let ns = tab.ns.as_ref()?;
            tab.visible.then(|| mac::focus(ns))
        });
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
        key: TabKey,
    }
    impl Client {
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(LointainDisplay::new(self.key))
        }
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(LointainLifeSpan::new(self.key))
        }
        fn load_handler(&self) -> Option<LoadHandler> {
            Some(LointainLoad::new(self.key))
        }
        fn keyboard_handler(&self) -> Option<KeyboardHandler> {
            Some(LointainKeys::new(self.key))
        }
        fn find_handler(&self) -> Option<FindHandler> {
            Some(LointainFind::new(self.key))
        }
        fn request_handler(&self) -> Option<RequestHandler> {
            Some(LointainRequests::new(self.key))
        }
        fn focus_handler(&self) -> Option<FocusHandler> {
            Some(LointainFocus::new(self.key))
        }
        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(LointainDownloads::new(self.key))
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

/// Stops a running download.
pub fn cancel_download(id: u32) {
    if let Some(cb) = DOWNLOADS.with(|d| d.borrow_mut().remove(&id)) {
        cb.cancel();
    }
}

wrap_download_handler! {
    struct LointainDownloads {
        key: TabKey,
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
            } else {
                DownloadState::Going
            };
            if state == DownloadState::Going {
                if let Some(cb) = callback {
                    DOWNLOADS.with(|d| d.borrow_mut().insert(id, cb.clone()));
                }
            } else {
                DOWNLOADS.with(|d| d.borrow_mut().remove(&id));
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
        key: TabKey,
    }
    impl DisplayHandler {
        fn on_address_change(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, url: Option<&CefString>) {
            if self.key == POPOVER {
                if debug() && frame.map(|f| f.is_main() != 0).unwrap_or(false) {
                    eprintln!("[popover] url {}", url.map(|u| u.to_string()).unwrap_or_default());
                }
                return;
            }
            if self.key == POPUP {
                return;
            }
            let main = frame.map(|f| f.is_main() != 0).unwrap_or(false);
            if self.key == ANCHOR {
                if main && let (Some(b), Some(u)) = (_browser, url) {
                    handoff_shadow_tab(b, &u.to_string());
                }
                return;
            }
            if self.key == STRAY {
                if main && let (Some(b), Some(u)) = (_browser, url) {
                    adopt_stray(b, &u.to_string());
                }
                return;
            }
            if main {
                let u = url.map(|u| u.to_string()).unwrap_or_default();
                mirror_url_to_shadow(self.key, &u);
                emit(Event::Url(self.key, u));
            }
        }
        fn on_cursor_change(&self, _browser: Option<&mut Browser>, cursor: *mut u8, _type: CursorType, _custom: Option<&CursorInfo>) -> ::std::os::raw::c_int {
            #[cfg(target_os = "macos")]
            if self.key != POPOVER && self.key != POPUP && self.key != STRAY && self.key != ANCHOR {
                mac::page_cursor(cursor.cast());
            }
            // Chromium still sets it itself whenever the page's window is key.
            0
        }
        fn on_title_change(&self, browser: Option<&mut Browser>, title: Option<&CefString>) {
            let title = title.map(|t| t.to_string()).unwrap_or_default();
            if self.key == POPOVER {
                if debug() {
                    eprintln!("[popover] title {title}");
                }
                return;
            }
            if self.key == ANCHOR {
                return;
            }
            if self.key == POPUP {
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
            emit(Event::Title(self.key, title));
        }
        fn on_favicon_urlchange(&self, _browser: Option<&mut Browser>, icon_urls: Option<&mut CefStringList>) {
            if self.key == POPOVER || self.key == POPUP || self.key == ANCHOR {
                return;
            }
            if let Some(list) = icon_urls {
                if let Some(u) = list.clone().into_iter().next() {
                    if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) {
                        eprintln!("[favicon] url {u}");
                    }
                    emit(Event::Favicon(self.key, u.to_string()));
                }
            }
        }
        fn on_auto_resize(&self, _browser: Option<&mut Browser>, new_size: Option<&Size>) -> i32 {
            if self.key != POPOVER {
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
                eprintln!("[console key={} {:?}] {src}:{line} {msg}", self.key, level);
            }
            0
        }
    }
}

wrap_life_span_handler! {
    struct LointainLifeSpan {
        key: TabKey,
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
            _user_gesture: i32,
            popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut i32>,
        ) -> i32 {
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
                    *c = Some(LointainClient::new(STRAY));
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
                    *c = Some(LointainClient::new(POPUP));
                }
                return 0;
            }
            let foreground = target_disposition != WindowOpenDisposition::NEW_BACKGROUND_TAB;
            // Which side of the private line the asking page is on, from its own profile: the
            // app places the new tab by this, never by the space on screen.
            let private = browser.is_some_and(|b| in_private(b));
            emit(Event::OpenTab { from: self.key, url, foreground, private });
            1
        }
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if self.key == ANCHOR {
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
            if self.key == POPUP
                && let Some(b) = browser.as_deref()
                && in_private(&mut b.clone())
            {
                PRIVATE_POPUPS.with(|p| p.borrow_mut().push(b.clone()));
            }
            if self.key == POPOVER
                && let Some(h) = browser.and_then(|b| b.host())
            {
                // Chrome sizes a popup to its page, from 25x25 to 800x600.
                h.set_auto_resize_enabled(1, Some(&Size { width: 25, height: 25 }), Some(&Size { width: 800, height: 600 }));
            }
        }
        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            if self.key == POPOVER {
                popover_gone();
                return;
            }
            if self.key == ANCHOR {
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
            if self.key == STRAY || self.key == POPUP {
                return;
            }
            emit(Event::Closed(self.key));
        }
    }
}

wrap_request_handler! {
    struct LointainRequests {
        key: TabKey,
    }
    impl RequestHandler {
        fn on_render_process_terminated(&self, _browser: Option<&mut Browser>, _status: TerminationStatus, _error_code: i32, _error_string: Option<&CefString>) {
            if self.key == POPOVER {
                close_popover();
                return;
            }
            emit(Event::Crashed(self.key));
        }
    }
}

wrap_load_handler! {
    struct LointainLoad {
        key: TabKey,
    }
    impl LoadHandler {
        fn on_loading_state_change(&self, browser: Option<&mut Browser>, is_loading: i32, can_go_back: i32, can_go_forward: i32) {
            // Chromium skips the address-change call for some pages (plain http after an
            // https-first try, certificate error pages): when a load ends, the main frame's
            // address is the truth.
            if self.key == STRAY {
                if let Some(b) = browser
                    && let Some(u) = b.main_frame().map(|f| CefString::from(&f.url()).to_string())
                {
                    adopt_stray(b, &u);
                }
                return;
            }
            if self.key == POPOVER {
                if debug() {
                    let u = browser.and_then(|b| b.main_frame()).map(|f| CefString::from(&f.url()).to_string()).unwrap_or_default();
                    eprintln!("[popover] loading={} url={u}", is_loading != 0);
                }
                return;
            }
            if self.key == ANCHOR {
                if let Some(b) = browser
                    && let Some(u) = b.main_frame().map(|f| CefString::from(&f.url()).to_string())
                {
                    handoff_shadow_tab(b, &u);
                }
                return;
            }
            if self.key == POPUP {
                return;
            }
            if is_loading == 0
                && let Some(u) = browser.and_then(|b| b.main_frame()).map(|f| CefString::from(&f.url()).to_string())
                && !u.is_empty()
                && !u.starts_with("chrome-error:")
            {
                emit(Event::Url(self.key, u));
            }
            emit(Event::Loading { tab: self.key, loading: is_loading != 0, back: can_go_back != 0, forward: can_go_forward != 0, secure: secure(self.key) });
        }
        fn on_load_end(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, http_status_code: i32) {
            if self.key == POPOVER || self.key == POPUP || self.key == ANCHOR {
                return;
            }
            if http_status_code > 0 && frame.map(|f| f.is_main() != 0).unwrap_or(false) {
                emit(Event::Loaded(self.key));
            }
        }
        fn on_load_error(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, error_code: Errorcode, _error_text: Option<&CefString>, failed_url: Option<&CefString>) {
            // A stopped or replaced load (ERR_ABORTED) is not a failure.
            let aborted = error_code == Errorcode::from(cef::sys::cef_errorcode_t::ERR_ABORTED);
            if aborted || self.key == POPOVER || self.key == POPUP || self.key == ANCHOR || !frame.map(|f| f.is_main() != 0).unwrap_or(false) {
                return;
            }
            emit(Event::LoadFailed(self.key, failed_url.map(|u| u.to_string()).unwrap_or_default()));
        }
    }
}

wrap_find_handler! {
    struct LointainFind {
        key: TabKey,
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
            emit(Event::Found { tab: self.key, count: count.max(0) as u32, active: active_match_ordinal.max(0) as u32, last: final_update != 0 });
        }
    }
}

wrap_focus_handler! {
    struct LointainFocus {
        key: TabKey,
    }
    impl FocusHandler {
        fn on_got_focus(&self, _browser: Option<&mut Browser>) {
            if self.key == POPOVER {
                return;
            }
            emit(Event::PageFocused(self.key));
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
        key: TabKey,
    }
    impl KeyboardHandler {
        fn on_pre_key_event(&self, _browser: Option<&mut Browser>, event: Option<&KeyEvent>, _os_event: *mut u8, _is_shortcut: Option<&mut i32>) -> i32 {
            let Some(e) = event else { return 0 };
            if debug() {
                eprintln!("[key] page={} type={:?} code={:#x} mods={}", self.key, e.type_, e.windows_key_code, e.modifiers);
            }
            if e.type_ != KeyEventType::RAWKEYDOWN {
                return 0;
            }
            if self.key == POPOVER {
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
            if self.key == POPUP {
                // In a popup, ⌘W closes the popup; the browser's own keys stay with the browser.
                if shortcut_for(e.windows_key_code, e.modifiers).as_deref() == Some("tab.close") {
                    if let Some(h) = _browser.and_then(|b| b.host()) {
                        h.close_browser(0);
                    }
                    return 1;
                }
                return 0;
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
    impl ViewDelegate {}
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

/// Shows (or hides) the non-activating toast overlay window at `rect` (top-left content-view
/// coordinates) above every page window without taking keyboard focus.
pub fn toast_overlay(window_number: u32, rect: Option<[f64; 4]>) {
    #[cfg(target_os = "macos")]
    {
        let (Some(p), Some(w)) = (parent(), mac::window_numbered(window_number as isize)) else { return };
        mac::toast_overlay(&p, &w, rect);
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
            emit(Event::CdpResult { id: message_id as u64, tab: self.key, ok: success != 0, result: text });
        }
    }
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
