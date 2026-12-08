//! Chromium for Lointain. CEF in Chrome style (real extensions), one frameless CEF window per
//! tab, attached as a child of the Rune window and kept over the page slot.
//!
//! Everything here runs on the main thread: CEF uses a single-threaded message loop pumped
//! through libdispatch, and Rune drives the same run loop. CEF callbacks push [`Event`]s into a
//! queue the app drains each frame.

#![allow(unsafe_code)]

#[cfg(target_os = "macos")]
pub mod mac;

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

thread_local! {
    /// Stray browsers already handed over, by Chromium's browser id.
    static ADOPTED: RefCell<std::collections::HashSet<i32>> = RefCell::new(std::collections::HashSet::new());
}

/// Hands a stray browser's page to the app as a tab, once, and closes the stock window.
fn adopt_stray(browser: &mut Browser, url: &str) {
    if url.is_empty() || url == "about:blank" || url.starts_with("chrome-error:") {
        return;
    }
    let id = browser.identifier();
    if !ADOPTED.with(|a| a.borrow_mut().insert(id)) {
        return;
    }
    emit(Event::OpenTab { from: STRAY, url: url.to_string(), foreground: true });
    if let Some(h) = browser.host() {
        h.close_browser(1);
    }
}

thread_local! {
    /// The size a page asked for in `window.open`, from `on_before_popup` to the popup window's
    /// first bounds (both run on Chromium's UI thread, one right after the other).
    static NEXT_POPUP_SIZE: std::cell::Cell<(i32, i32)> = const { std::cell::Cell::new((0, 0)) };
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Url(TabKey, String),
    Title(TabKey, String),
    Loading { tab: TabKey, loading: bool, back: bool, forward: bool },
    Favicon(TabKey, String),
    /// A page's favicon as straight RGBA pixels: width, height, bytes.
    FaviconRgba(TabKey, u32, u32, Vec<u8>),
    /// The page asked for a new tab or window (target=_blank, window.open, middle click).
    OpenTab { from: TabKey, url: String, foreground: bool },
    /// A browser shortcut pressed while the page had focus.
    Shortcut(Shortcut),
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
    Ready,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    CommandBar,
    EditUrl,
    CloseTab,
    Reload,
    Back,
    Forward,
    ToggleSidebar,
    NextTab,
    PrevTab,
    NextSpace,
    PrevSpace,
    Number(u8),
    Find,
    ReopenTab,
    CopyUrl,
    MoveTabUp,
    MoveTabDown,
}

static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());
static WAKER: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);

fn emit(e: Event) {
    EVENTS.lock().unwrap().push(e);
    if let Some(w) = WAKER.lock().unwrap().as_ref() {
        w();
    }
}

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
}

static OPTIONS: Mutex<Option<Options>> = Mutex::new(None);

/// The first thing `main` calls. Loads the CEF framework, and when this process is one of
/// Chromium's helpers (renderer, GPU, …) runs it and exits. Returns in the browser process.
#[cfg(target_os = "macos")]
pub fn boot() -> library_loader::LibraryLoader {
    let loader = library_loader::LibraryLoader::new(&std::env::current_exe().expect("exe"), false);
    assert!(loader.load(), "could not load the Chromium Embedded Framework; run the bundled app (scripts/run.sh)");
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    mac::install_application();
    loader
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Starts Chromium. Call once, on the main thread, after [`boot`] and before the UI loop runs.
pub fn start(options: Options) -> Result<(), String> {
    *OPTIONS.lock().unwrap() = Some(options.clone());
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
static SCHEDULED: AtomicBool = AtomicBool::new(false);

extern "C" fn pump_now(_: *mut c_void) {
    SCHEDULED.store(false, Ordering::SeqCst);
    pump();
}

/// Lets Chromium do its pending work. Safe to call often; re-entrant calls are ignored.
pub fn pump() {
    if PUMPING.swap(true, Ordering::SeqCst) {
        return;
    }
    do_message_loop_work();
    PUMPING.store(false, Ordering::SeqCst);
}

fn schedule_pump(delay_ms: i64) {
    // Chromium asks for work from any thread; it always runs on the main queue.
    let delay = delay_ms.clamp(0, 1000 / 30);
    if delay == 0 || !SCHEDULED.swap(true, Ordering::SeqCst) {
        #[cfg(target_os = "macos")]
        mac::on_main_after(delay, pump_now);
    }
}

/// Keeps the pump turning even when Chromium forgets to ask (it sometimes relies on a timer).
pub fn heartbeat() {
    extern "C" fn beat(_: *mut c_void) {
        pump();
        #[cfg(target_os = "macos")]
        mac::on_main_after(1000 / 30, beat);
    }
    #[cfg(target_os = "macos")]
    mac::on_main_after(1000 / 30, beat);
}

pub fn shutdown() {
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
            // Browsers Lointain did not create (an extension opening a tab) get this client,
            // which turns them into Lointain tabs.
            Some(LointainClient::new(STRAY))
        }
    }
}

static READY: AtomicBool = AtomicBool::new(false);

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
}

thread_local! {
    static TABS: RefCell<HashMap<TabKey, TabWin>> = RefCell::new(HashMap::new());
    static PENDING: RefCell<Vec<(TabKey, String)>> = const { RefCell::new(Vec::new()) };
    static PARENT: RefCell<Option<objc2::rc::Retained<objc2_app_kit::NSWindow>>> = const { RefCell::new(None) };
    static CREATED: RefCell<Option<(TabKey, Window)>> = const { RefCell::new(None) };
}

/// Corner radius applied to page windows.
static RADIUS: Mutex<f64> = Mutex::new(10.0);

pub fn set_corner_radius(r: f64) {
    *RADIUS.lock().unwrap() = r;
    #[cfg(target_os = "macos")]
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
    if std::env::var_os("LOINTAIN_DEBUG").is_some() {
        eprintln!("[create_tab] key={key:?} ready={} url={url}", ready());
    }
    if !ready() {
        PENDING.with(|p| p.borrow_mut().push((key, url.into())));
        return;
    }
    let mut client = LointainClient::new(key);
    let mut delegate = LointainBrowserViewDelegate::new(key);
    let settings = BrowserSettings { background_color: 0xFF_FF_FF_FF, ..Default::default() };
    let Some(view) = browser_view_create(Some(&mut client), Some(&CefString::from(url)), Some(&settings), None, None, Some(&mut delegate)) else {
        return;
    };
    let mut wdel = LointainWindowDelegate::new(key, RefCell::new(Some(view.clone())));
    let Some(window) = window_create_top_level(Some(&mut wdel)) else { return };
    #[cfg(target_os = "macos")]
    let ns = {
        let ns = mac::window_of_view(window.window_handle() as *mut c_void);
        if let (Some(p), Some(n)) = (parent(), ns.as_ref()) {
            mac::adopt(&p, n, *RADIUS.lock().unwrap());
            mac::set_visible(n, false);
        }
        ns
    };
    TABS.with(|t| t.borrow_mut().insert(key, TabWin { view, window, ns, visible: false }));
}

/// Creates the tabs that were asked for before Chromium was ready. True when it made any,
/// so the caller places them again.
pub fn flush_pending() -> bool {
    if !ready() {
        return false;
    }
    let pending = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
    let made = !pending.is_empty();
    for (k, u) in pending {
        create_tab(k, &u);
    }
    made
}

pub fn has_tab(key: TabKey) -> bool {
    TABS.with(|t| t.borrow().contains_key(&key))
}

pub fn close_tab(key: TabKey) {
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
/// and shows it; hides every other tab window. `None` hides them all.
pub fn show(key: Option<TabKey>, rect: [f64; 4]) {
    #[cfg(target_os = "macos")]
    {
        let Some(p) = parent() else { return };
        {
            use std::sync::atomic::{AtomicU32, Ordering};
            static N: AtomicU32 = AtomicU32::new(0);
            let n = N.fetch_add(1, Ordering::Relaxed);
            if std::env::var_os("LOINTAIN_DEBUG").is_some() && (n < 3 || n == 200) {
                eprintln!("[show] key={key:?} rect={rect:?} parent=#{} tabs={}", p.windowNumber(), TABS.with(|t| t.borrow().len()));
                mac::dump_windows(&n.to_string());
            }
        }
        TABS.with(|t| {
            for (k, tab) in t.borrow_mut().iter_mut() {
                let Some(ns) = tab.ns.clone() else { continue };
                let want = Some(*k) == key;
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
                    mac::set_visible(&ns, want);
                    if let Some(b) = tab.view.browser()
                        && let Some(h) = b.host()
                    {
                        h.was_hidden(if want { 0 } else { 1 });
                    }
                    tab.visible = want;
                }
            }
        });
    }
}

/// Fades the visible page (0 = invisible, 1 = opaque), e.g. under the command bar.
pub fn set_page_alpha(a: f64) {
    #[cfg(target_os = "macos")]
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

/// Gives keyboard focus to the page.
pub fn focus_page(key: TabKey) {
    #[cfg(target_os = "macos")]
    TABS.with(|t| {
        if let Some(tab) = t.borrow().get(&key)
            && let Some(ns) = &tab.ns
        {
            mac::focus(ns);
        }
    });
    with_browser(key, |b| {
        if let Some(h) = b.host() {
            h.set_focus(1);
        }
    });
}

/// Gives keyboard focus back to the Rune window.
pub fn focus_ui() {
    #[cfg(target_os = "macos")]
    if let Some(p) = parent() {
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
    }
}

wrap_display_handler! {
    struct LointainDisplay {
        key: TabKey,
    }
    impl DisplayHandler {
        fn on_address_change(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, url: Option<&CefString>) {
            let main = frame.map(|f| f.is_main() != 0).unwrap_or(false);
            if self.key == STRAY {
                if main && let (Some(b), Some(u)) = (_browser, url) {
                    adopt_stray(b, &u.to_string());
                }
                return;
            }
            if main {
                emit(Event::Url(self.key, url.map(|u| u.to_string()).unwrap_or_default()));
            }
        }
        fn on_title_change(&self, browser: Option<&mut Browser>, title: Option<&CefString>) {
            let title = title.map(|t| t.to_string()).unwrap_or_default();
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
            emit(Event::Title(self.key, title));
        }
        fn on_favicon_urlchange(&self, _browser: Option<&mut Browser>, icon_urls: Option<&mut CefStringList>) {
            if let Some(list) = icon_urls {
                if let Some(u) = list.clone().into_iter().next() {
                    if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) {
                        eprintln!("[favicon] url {u}");
                    }
                    emit(Event::Favicon(self.key, u.to_string()));
                }
            }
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
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: i32,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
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
            if url.is_empty() {
                return 0;
            }
            // A real popup (window.open with a size: "Sign in with Google", payment and OAuth
            // windows) opens as its own small window and keeps `window.opener`, so it can report
            // back to the page and close itself. Links and plain window.open become tabs.
            if target_disposition == WindowOpenDisposition::NEW_POPUP {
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
            emit(Event::OpenTab { from: self.key, url, foreground });
            1
        }
        fn on_before_close(&self, _browser: Option<&mut Browser>) {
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
            if is_loading == 0
                && let Some(u) = browser.and_then(|b| b.main_frame()).map(|f| CefString::from(&f.url()).to_string())
                && !u.is_empty()
                && !u.starts_with("chrome-error:")
            {
                emit(Event::Url(self.key, u));
            }
            emit(Event::Loading { tab: self.key, loading: is_loading != 0, back: can_go_back != 0, forward: can_go_forward != 0 });
        }
        fn on_load_end(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, http_status_code: i32) {
            if http_status_code > 0 && frame.map(|f| f.is_main() != 0).unwrap_or(false) {
                emit(Event::Loaded(self.key));
            }
        }
        fn on_load_error(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, error_code: Errorcode, _error_text: Option<&CefString>, failed_url: Option<&CefString>) {
            // A stopped or replaced load (ERR_ABORTED) is not a failure.
            let aborted = error_code == Errorcode::from(cef::sys::cef_errorcode_t::ERR_ABORTED);
            if aborted || !frame.map(|f| f.is_main() != 0).unwrap_or(false) {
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
            emit(Event::PageFocused(self.key));
        }
    }
}

const CMD: u32 = 128;
const SHIFT: u32 = 2;
const CTRL: u32 = 4;
const ALT: u32 = 8;

/// The browser's own shortcuts, read from a page key event (Windows virtual key codes).
pub fn shortcut_for(code: i32, mods: u32) -> Option<Shortcut> {
    let cmd = mods & CMD != 0;
    let shift = mods & SHIFT != 0;
    let ctrl = mods & CTRL != 0;
    let alt = mods & ALT != 0;
    let key = |c: char| code == c as i32;
    Some(match () {
        _ if cmd && !shift && key('T') => Shortcut::CommandBar,
        _ if cmd && !shift && key('F') => Shortcut::Find,
        _ if cmd && shift && key('T') => Shortcut::ReopenTab,
        _ if cmd && !shift && key('L') => Shortcut::EditUrl,
        _ if cmd && !shift && key('W') => Shortcut::CloseTab,
        _ if cmd && !shift && key('R') => Shortcut::Reload,
        _ if cmd && !shift && key('S') => Shortcut::ToggleSidebar,
        _ if cmd && shift && key('C') => Shortcut::CopyUrl,
        _ if cmd && !shift && code == 0xDB => Shortcut::Back,   // [
        _ if cmd && !shift && code == 0xDD => Shortcut::Forward, // ]
        _ if cmd && alt && shift && code == 0x28 => Shortcut::MoveTabDown,
        _ if cmd && alt && shift && code == 0x26 => Shortcut::MoveTabUp,
        _ if cmd && alt && code == 0x28 => Shortcut::NextTab,    // down
        _ if cmd && alt && code == 0x26 => Shortcut::PrevTab,    // up
        _ if ctrl && code == 0x09 && !shift => Shortcut::NextTab,
        _ if ctrl && code == 0x09 && shift => Shortcut::PrevTab,
        _ if cmd && alt && code == 0x27 => Shortcut::NextSpace,  // right
        _ if cmd && alt && code == 0x25 => Shortcut::PrevSpace,  // left
        _ if cmd && (0x31..=0x39).contains(&code) => Shortcut::Number((code - 0x30) as u8),
        _ => return None,
    })
}

wrap_keyboard_handler! {
    struct LointainKeys {
        key: TabKey,
    }
    impl KeyboardHandler {
        fn on_pre_key_event(&self, _browser: Option<&mut Browser>, event: Option<&KeyEvent>, _os_event: *mut u8, _is_shortcut: Option<&mut i32>) -> i32 {
            let Some(e) = event else { return 0 };
            if e.type_ != KeyEventType::RAWKEYDOWN {
                return 0;
            }
            if self.key == POPUP {
                // In a popup, ⌘W closes the popup; the browser's own keys stay with the browser.
                if shortcut_for(e.windows_key_code, e.modifiers) == Some(Shortcut::CloseTab) {
                    if let Some(h) = _browser.and_then(|b| b.host()) {
                        h.close_browser(0);
                    }
                    return 1;
                }
                return 0;
            }
            match shortcut_for(e.windows_key_code, e.modifiers) {
                Some(s) => {
                    let _ = self.key;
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
            // Sign-in popups, DevTools and extension windows get their own framed window.
            let mut wdel = LointainWindowDelegate::new(POPUP, RefCell::new(popup.cloned()));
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
            window.show();
        }
        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            *self.view.borrow_mut() = None;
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
            1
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
                Rect { x: 0, y: 0, width: 800, height: 600 }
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

    #[test]
    fn shortcuts() {
        assert_eq!(shortcut_for('T' as i32, CMD), Some(Shortcut::CommandBar));
        assert_eq!(shortcut_for('T' as i32, CMD | SHIFT), Some(Shortcut::ReopenTab));
        assert_eq!(shortcut_for('T' as i32, 0), None);
        assert_eq!(shortcut_for(0x33, CMD), Some(Shortcut::Number(3)));
        assert_eq!(shortcut_for('A' as i32, CMD), None);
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

/// Whether Lointain is the frontmost app.
pub fn app_active() -> bool {
    #[cfg(target_os = "macos")]
    return mac::app_active();
    #[cfg(not(target_os = "macos"))]
    true
}

/// Brings Lointain to the front (test runs only).
pub fn activate() {
    #[cfg(target_os = "macos")]
    mac::activate();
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
