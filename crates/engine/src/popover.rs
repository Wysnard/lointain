//! The extension popup panel: one unified lifecycle state machine with Space jar isolation.
//!
//! Chrome opens an extension's popup only in a window with its own toolbar, and CEF makes every
//! browser it hosts in a view a toolbar-less "popup" window (`chrome_browser_host_impl.cc`), so
//! `chrome.action.openPopup()` refuses ("Browser window has no toolbar"). Lointain opens the popup
//! page itself, in a panel beside its sidebar tile or at the configured page corner, sized as Chrome
//! sizes popups. The helper process points the popup's "current window" questions
//! (`tabs.query({active, currentWindow})`, `windows.getCurrent`) at the page's window, found by
//! its bounds, which only the page on screen has (hidden tabs wait off screen).
//!
//! All lifecycle decisions (waiting for a Space's jar profile, opening, replacing, toggling, reveal
//! gating, Space jar isolation, stale-browser filtering, and closing) live in [`PopoverMachine`],
//! generic over the native handle `W` so every rule is tested directly without Chromium or AppKit.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use cef::{
    BrowserView, BrowserSettings, CefString, ImplBrowser, ImplBrowserHost, ImplBrowserView,
    ImplDictionaryValue, ImplView, ImplWindow, Rect, Window, browser_view_create,
    dictionary_value_create, request_context_get_global_context, window_create_top_level,
};

use crate::handlers::{LointainBrowserViewDelegate, LointainClient, LointainWindowDelegate};
use crate::page_key::{PageKey, SharedKey};
use crate::seam::PopoverOver;
use crate::{
    BACKGROUND, Event, HIDDEN, NsWindow, PageJar, SHOWN, TABS, debug, emit, ensure_anchor_window,
    is_held, is_waiting, jar_context, page_jar_of, parent, ready,
};

#[cfg(target_os = "macos")]
use crate::{app_active, mac};

/// Gap between the panel and the page card's edges.
const POP_INSET: f64 = 10.0;

/// Initial placeholder size before Chromium auto-resizes the popup to its document.
const INITIAL_SIZE: (i32, i32) = (360, 240);

/// The panel's look from the theme: corner radius, edge width, edge colour (sRGB 0..1), and how
/// long it takes to fade in (0 = at once).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopoverLook {
    pub radius: f64,
    pub edge: f64,
    pub edge_rgba: [f64; 4],
    pub fade: f64,
}

/// Anchor tile geometry when a popup is opened from a sidebar extension button.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopoverTile {
    pub rect: [f64; 4],
    pub on_right: bool,
    pub reduced_motion: bool,
}

// ---- Pure lifecycle state machine & geometry ----------------------------------------------------

/// How a Space's cookie-jar profile stands when a popup asks for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JarStatus {
    /// Jar is ready to host a popup right now (jar 0 or an open, unheld, non-waiting Space jar).
    Ready,
    /// Jar exists or was requested, and is still initializing or held until extension mirroring ends.
    Pending,
    /// Jar context is unavailable: never fall back to another Space's jar.
    Missing,
}

/// Reveal animation phase of an open extension popup.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Reveal {
    /// Hidden while its page loads and settles on a real size (avoids flashing 800x600 or 25x25).
    Waiting { since: f64, changed: f64, loaded: bool },
    /// Fading/sliding in since `started` (monotonic seconds).
    Showing { started: f64 },
    /// Fully visible at its final placement.
    Shown,
}

/// An open popup's metadata and native window handle.
#[derive(Debug)]
pub(crate) struct OpenPopup<W> {
    pub over: PopoverOver,
    pub jar: u64,
    pub url: String,
    pub tile: Option<PopoverTile>,
    pub size: (i32, i32),
    pub reveal: Reveal,
    pub browser_id: i32,
    pub handle: W,
}

impl<W> OpenPopup<W> {
    /// True when `id` belongs to this popup's browser (or when CEF passed no browser handle).
    fn matches_browser(&self, id: Option<i32>) -> bool {
        id.is_none_or(|got| got == self.browser_id)
    }
}

/// Unified extension popup lifecycle: closed, mid-open, waiting for a Space's jar profile, or open.
#[derive(Debug, Default)]
pub(crate) enum PopoverState<W> {
    #[default]
    Closed,
    /// Open is in flight between `prepare_open` and `install_open` / `abort_open` (no live window yet).
    Opening {
        tile: Option<PopoverTile>,
        had_previous: bool,
    },
    WaitingForJar {
        jar: u64,
        url: String,
        tile: Option<PopoverTile>,
    },
    Open(OpenPopup<W>),
}

/// Where an open request gets its sidebar anchor tile from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TileSource {
    /// Take any tile queued by `Host::PopoverTile` for a direct `open_popover` call.
    Queued,
    /// Use the exact tile saved with a `WaitingForJar` popup without consuming `next_tile`.
    Explicit(Option<PopoverTile>),
}

/// First phase of opening: decided before touching Space jars or page bounds.
#[derive(Debug)]
pub(crate) enum OpenPrep<W> {
    /// Toggled the same open/waiting popup closed, or Chromium is not ready yet.
    Stop { closing: Option<W>, emit_closed: bool },
    /// Machine is now in `Opening`; resolve target bounds and Space jar status, then call `resolve_open`.
    Continue { closing: Option<W> },
}

/// Second phase of opening: decided once page bounds and Space jar status are known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenPlan {
    /// Opening was refused (missing page bounds, private/unknown page jar, or missing Space jar).
    Refused { emit_closed: bool },
    /// Space jar is initializing/held: the machine is now in `WaitingForJar`.
    WaitForJar,
    /// Proceed to create the live Chromium popup window, then call `install_open` or `abort_open`.
    Launch,
}

/// Result of advancing a popup's reveal timer by one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TickStep {
    /// Just transitioned out of `Waiting`: unblank the window; `settled` is true when fade is 0.
    RevealNow { size: (i32, i32), waited_ms: u64, settled: bool },
    /// Still waiting or fading in: schedule another tick.
    KeepTicking,
    /// Reached `Shown` on this tick: place one final time and stop ticking.
    Settled,
    /// Already `Shown` or not open: no work needed.
    Idle,
}

impl PopoverOver {
    /// Whether a popup over this stays while `shown` is the page on screen.
    pub(crate) fn fits(self, shown: Option<PageKey>) -> bool {
        match self {
            PopoverOver::Page(k) => shown == Some(k),
            PopoverOver::Space(_) => shown.is_none(),
        }
    }
}

/// Pure, single-source lifecycle state machine for the extension popup panel.
#[derive(Debug)]
pub(crate) struct PopoverMachine<W> {
    state: PopoverState<W>,
    next_tile: Option<PopoverTile>,
    /// URL and mouse-down sequence number when an outside mouse-down dismissed the popup, so the
    /// matching mouse-up on any toggle button for the same extension completes the close instead
    /// of reopening it (with no timeout limit).
    dismissed_by_press: Option<(String, u64)>,
}

impl<W> Default for PopoverMachine<W> {
    fn default() -> Self {
        Self { state: PopoverState::Closed, next_tile: None, dismissed_by_press: None }
    }
}

impl<W> PopoverMachine<W> {
    pub fn set_next_tile(&mut self, tile: PopoverTile) {
        self.next_tile = Some(tile);
    }

    pub fn is_open(&self) -> bool {
        matches!(self.state, PopoverState::Open(_))
    }

    #[cfg(test)]
    pub fn state(&self) -> &PopoverState<W> {
        &self.state
    }

    pub fn open_ref(&self) -> Option<&OpenPopup<W>> {
        match &self.state {
            PopoverState::Open(p) => Some(p),
            PopoverState::Closed | PopoverState::Opening { .. } | PopoverState::WaitingForJar { .. } => None,
        }
    }

    /// What the current waiting or open popup is anchored over, if any.
    pub fn over(&self) -> Option<PopoverOver> {
        match &self.state {
            PopoverState::Closed | PopoverState::Opening { .. } => None,
            PopoverState::WaitingForJar { jar, .. } => Some(PopoverOver::Space(*jar)),
            PopoverState::Open(p) => Some(p.over),
        }
    }

    /// The cookie jar owning the current waiting or open popup, if any.
    pub fn jar(&self) -> Option<u64> {
        match &self.state {
            PopoverState::Closed | PopoverState::Opening { .. } => None,
            PopoverState::WaitingForJar { jar, .. } => Some(*jar),
            PopoverState::Open(p) => Some(p.jar),
        }
    }

    /// True when closed or when the active/waiting popup still fits `shown`.
    pub fn fits_shown(&self, shown: Option<PageKey>) -> bool {
        self.over().is_none_or(|over| over.fits(shown))
    }

    fn is_same(&self, over: PopoverOver, url: &str) -> bool {
        match &self.state {
            PopoverState::Closed | PopoverState::Opening { .. } => false,
            PopoverState::WaitingForJar { jar, url: w_url, .. } => {
                w_url == url && PopoverOver::Space(*jar) == over
            }
            PopoverState::Open(p) => p.url == url && p.over == over,
        }
    }

    fn take_state(&mut self) -> (Option<W>, bool) {
        self.dismissed_by_press = None;
        match std::mem::replace(&mut self.state, PopoverState::Closed) {
            PopoverState::Closed => (None, false),
            PopoverState::Opening { had_previous, .. } => (None, had_previous),
            PopoverState::WaitingForJar { .. } => (None, true),
            PopoverState::Open(p) => (Some(p.handle), true),
        }
    }

    /// First phase of opening: checks toggle-same and `engine_ready`, closes any prior popup, and
    /// transitions to [`PopoverState::Opening`] holding `tile` and `had_previous`. Runs BEFORE
    /// touching Space jars so a refused or toggled-off call never lazily creates a Space profile.
    pub fn prepare_open(
        &mut self,
        over: PopoverOver,
        url: &str,
        tile_source: TileSource,
        engine_ready: bool,
    ) -> OpenPrep<W> {
        let tile = match tile_source {
            TileSource::Queued => self.next_tile.take(),
            TileSource::Explicit(t) => t,
        };
        let same = self.is_same(over, url);
        let (closing, had_previous) = self.take_state();
        if same || !engine_ready {
            OpenPrep::Stop { closing, emit_closed: had_previous }
        } else {
            self.state = PopoverState::Opening { tile, had_previous };
            OpenPrep::Continue { closing }
        }
    }

    /// Second phase of opening: validates target availability and Space/private jar isolation from
    /// [`PopoverState::Opening`]. Both page and Space popups require a known non-private jar.
    pub fn resolve_open(
        &mut self,
        over: PopoverOver,
        url: &str,
        jar_status: JarStatus,
        has_target: bool,
    ) -> OpenPlan {
        let (tile, had_previous) = match std::mem::replace(&mut self.state, PopoverState::Closed) {
            PopoverState::Opening { tile, had_previous } => (tile, had_previous),
            other => {
                debug_assert!(false, "resolve_open called outside Opening state");
                self.state = other;
                return OpenPlan::Refused { emit_closed: false };
            }
        };
        if !has_target {
            return OpenPlan::Refused { emit_closed: had_previous };
        }
        match (over, jar_status) {
            (PopoverOver::Page(_), JarStatus::Ready)
            | (PopoverOver::Space(_), JarStatus::Ready) => {
                self.state = PopoverState::Opening { tile, had_previous };
                OpenPlan::Launch
            }
            (PopoverOver::Space(n), JarStatus::Pending) if n > 0 => {
                self.state = PopoverState::WaitingForJar { jar: n, url: url.to_string(), tile };
                OpenPlan::WaitForJar
            }
            // Private, unknown, or missing jar: never fall back across jars or into jar 0.
            _ => OpenPlan::Refused { emit_closed: had_previous },
        }
    }

    /// Aborts an in-flight [`PopoverState::Opening`] when live Chromium window creation fails.
    pub fn abort_open(&mut self) -> (Option<W>, bool) {
        self.take_state()
    }

    /// Installs a newly created live popup handle from [`PopoverState::Opening`].
    /// Returns any unexpected prior handle to close (and fails in debug builds) so a live window
    /// can never be leaked silently.
    pub fn install_open(
        &mut self,
        over: PopoverOver,
        jar: u64,
        url: String,
        browser_id: i32,
        handle: W,
        now: f64,
    ) -> Option<W> {
        let (tile, displaced) = match std::mem::replace(&mut self.state, PopoverState::Closed) {
            PopoverState::Opening { tile, .. } => (tile, None),
            PopoverState::Open(old) => {
                debug_assert!(false, "install_open called while another popup was already Open");
                (None, Some(old.handle))
            }
            PopoverState::Closed | PopoverState::WaitingForJar { .. } => {
                debug_assert!(false, "install_open called outside Opening state");
                (None, None)
            }
        };
        self.state = PopoverState::Open(OpenPopup {
            over,
            jar,
            url,
            tile,
            size: INITIAL_SIZE,
            reveal: Reveal::Waiting { since: now, changed: now, loaded: false },
            browser_id,
            handle,
        });
        displaced
    }

    /// Explicitly closes any open or waiting popup. Returns `(handle_to_close, emit_closed)`.
    pub fn close(&mut self) -> (Option<W>, bool) {
        self.take_state()
    }

    /// Closes an open or waiting popup because of mouse-down `#press` outside the popup window,
    /// remembering `(url, press)` so releasing that exact press on any button for the same
    /// extension completes the toggle close instead of reopening it.
    pub fn close_from_press(&mut self, press: u64) -> (Option<W>, bool) {
        let url = match &self.state {
            PopoverState::Open(p) => Some(p.url.clone()),
            PopoverState::WaitingForJar { url, .. } => Some(url.clone()),
            PopoverState::Closed | PopoverState::Opening { .. } => None,
        };
        let res = self.take_state();
        if press > 0
            && let Some(url) = url
        {
            self.dismissed_by_press = Some((url, press));
        }
        res
    }

    /// Consumes and returns true when mouse-down `#press` dismissed the popup for `url`.
    pub fn take_dismissed_by_press(&mut self, url: &str, press: u64) -> bool {
        if press > 0 && self.dismissed_by_press.as_ref().is_some_and(|(u, p)| *p == press && u == url) {
            self.dismissed_by_press = None;
            true
        } else {
            false
        }
    }

    /// Clears any remembered mouse-down dismissal (e.g. on a fresh click elsewhere or key press).
    pub fn clear_dismissed_by_press(&mut self) {
        self.dismissed_by_press = None;
    }

    /// Closes the current waiting or open popup if it no longer fits `shown`.
    pub fn close_if_not_fitting(&mut self, shown: Option<PageKey>) -> (Option<W>, bool) {
        if self.fits_shown(shown) { (None, false) } else { self.take_state() }
    }

    /// Takes a popup waiting for `jar`'s profile once `jar` is ready or released.
    pub fn take_waiting_for_jar(&mut self, jar: u64) -> Option<(String, Option<PopoverTile>)> {
        let matches = matches!(&self.state, PopoverState::WaitingForJar { jar: w, .. } if *w == jar);
        if !matches {
            return None;
        }
        match std::mem::replace(&mut self.state, PopoverState::Closed) {
            PopoverState::WaitingForJar { url, tile, .. } => Some((url, tile)),
            PopoverState::Closed | PopoverState::Opening { .. } | PopoverState::Open(_) => None,
        }
    }

    /// Closes any waiting or open popup owned by `jar` (when `jar` failed to open or was dropped).
    /// Popups belonging to any other jar are left untouched.
    pub fn close_for_jar(&mut self, jar: u64) -> (Option<W>, bool) {
        if self.jar() == Some(jar) { self.take_state() } else { (None, false) }
    }

    fn open_matching_mut(&mut self, browser_id: Option<i32>) -> Option<&mut OpenPopup<W>> {
        match &mut self.state {
            PopoverState::Open(p) if p.matches_browser(browser_id) => Some(p),
            PopoverState::Open(_)
            | PopoverState::Closed
            | PopoverState::Opening { .. }
            | PopoverState::WaitingForJar { .. } => None,
        }
    }

    fn take_if_matching(&mut self, browser_id: Option<i32>) -> (Option<W>, bool) {
        if matches!(&self.state, PopoverState::Open(p) if p.matches_browser(browser_id)) {
            self.take_state()
        } else {
            (None, false)
        }
    }

    /// Handles CEF `on_before_close` for a popup browser. Mismatched browser IDs are ignored so
    /// tearing down an old popup never drops a replacement popup.
    pub fn on_browser_gone(&mut self, browser_id: Option<i32>) -> (Option<W>, bool) {
        self.take_if_matching(browser_id)
    }

    /// Handles CEF `on_render_process_terminated` for a popup browser.
    pub fn on_browser_crashed(&mut self, browser_id: Option<i32>) -> (Option<W>, bool) {
        self.take_if_matching(browser_id)
    }

    /// Handles CEF `on_auto_resize` for the active popup browser.
    pub fn on_resized(&mut self, browser_id: Option<i32>, w: i32, h: i32, now: f64) -> bool {
        let Some(p) = self.open_matching_mut(browser_id) else { return false };
        let size = (w.clamp(25, 800), h.clamp(25, 600));
        if size != p.size
            && let Reveal::Waiting { changed, .. } = &mut p.reveal
        {
            *changed = now;
        }
        p.size = size;
        true
    }

    /// Handles CEF `on_loading_state_change(is_loading == 0)` for the active popup browser.
    pub fn on_loaded(&mut self, browser_id: Option<i32>, now: f64) -> bool {
        let Some(p) = self.open_matching_mut(browser_id) else { return false };
        if let Reveal::Waiting { changed, loaded, .. } = &mut p.reveal {
            *changed = now;
            *loaded = true;
            true
        } else {
            false
        }
    }

    /// Advances the open popup's reveal state at `now` seconds.
    pub fn tick_reveal(&mut self, now: f64, look_fade: f64) -> TickStep {
        let PopoverState::Open(p) = &mut self.state else { return TickStep::Idle };
        match p.reveal {
            Reveal::Waiting { since, changed, loaded } => {
                let still = (now - changed).max(0.0);
                let waited = (now - since).max(0.0);
                if popup_ready(p.size, loaded, still, waited) {
                    let fade = popup_fade_secs(p.tile, look_fade);
                    let settled = fade <= 0.0;
                    p.reveal = if settled { Reveal::Shown } else { Reveal::Showing { started: now } };
                    TickStep::RevealNow {
                        size: p.size,
                        waited_ms: (waited * 1000.0).round() as u64,
                        settled,
                    }
                } else {
                    TickStep::KeepTicking
                }
            }
            Reveal::Showing { started } => {
                if (now - started).max(0.0) >= popup_fade_secs(p.tile, look_fade) {
                    p.reveal = Reveal::Shown;
                    TickStep::Settled
                } else {
                    TickStep::KeepTicking
                }
            }
            Reveal::Shown => TickStep::Idle,
        }
    }
}

/// Whether a popup can be shown: its page loaded, and its size is a real one (an empty page is
/// 25x25, one half laid out a sliver) that held for `still` seconds. After a second (`waited`) it is
/// shown as it is, so a click never seems to do nothing.
pub(crate) fn popup_ready(size: (i32, i32), loaded: bool, still: f64, waited: f64) -> bool {
    waited >= 1.0 || (loaded && size.0.min(size.1) >= 50 && still >= 0.06)
}

/// How long a popup takes to come in (0 = at once).
pub(crate) fn popup_fade_secs(tile: Option<PopoverTile>, look_fade: f64) -> f64 {
    if tile.is_some_and(|t| t.reduced_motion) { 0.0 } else { look_fade.max(0.0) }
}

/// Where the panel goes in the browser window's content: a top corner of the page card.
pub fn popover_rect(page: [f64; 4], size: (i32, i32), left: bool) -> [f64; 4] {
    let [x, y, w, h] = page;
    let pw = (size.0 as f64).min(w - 2.0 * POP_INSET).max(1.0);
    let ph = (size.1 as f64).min(h - 2.0 * POP_INSET).max(1.0);
    let px = if left { x + POP_INSET } else { (x + w - pw - POP_INSET).max(x) };
    [px, y + POP_INSET, pw, ph]
}

// Move the whole window, leaving Chromium's layout and auto-sizing untouched.
// One opened from a tile slides out of the sidebar; any other only fades.
fn popup_motion(mut rect: [f64; 4], tile: Option<PopoverTile>, progress: f64) -> ([f64; 4], f64) {
    let remaining = (1.0 - progress.clamp(0.0, 1.0)).powi(3);
    if let Some(tile) = tile {
        rect[0] += if tile.on_right { 22.0 } else { -22.0 } * remaining;
    }
    (rect, 1.0 - remaining)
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

/// Computes the popup's `(rect, alpha)` for `page`, `left`, `look_fade`, and monotonic `now`.
pub(crate) fn compute_placement<W>(
    open: &OpenPopup<W>,
    page: [f64; 4],
    left: bool,
    look_fade: f64,
    now: f64,
) -> ([f64; 4], f64) {
    let base = match open.tile {
        Some(tile) => popup_beside_tile(page, open.size, tile),
        None => popover_rect(page, open.size, left),
    };
    match open.reveal {
        Reveal::Waiting { .. } => popup_motion(base, open.tile, 0.0),
        Reveal::Showing { started } => {
            let secs = popup_fade_secs(open.tile, look_fade).max(0.001);
            popup_motion(base, open.tile, (now - started).max(0.0) / secs)
        }
        Reveal::Shown => (base, 1.0),
    }
}

// ---- Live Chromium & AppKit shell ---------------------------------------------------------------

struct LiveHandle {
    window: Window,
    #[allow(dead_code)]
    view: BrowserView,
    ns: Option<NsWindow>,
}

thread_local! {
    static MACHINE: RefCell<PopoverMachine<LiveHandle>> = RefCell::new(PopoverMachine::default());
}

static POP_STICKY: AtomicBool = AtomicBool::new(false);
static POP_LEFT: AtomicBool = AtomicBool::new(false);
static DISMISSING_PRESS: AtomicU64 = AtomicU64::new(0);
static POP_LOOK: Mutex<PopoverLook> =
    Mutex::new(PopoverLook { radius: 12.0, edge: 0.0, edge_rgba: [0.0; 4], fade: 0.14 });

fn now_secs() -> f64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64()
}

fn look_fade() -> f64 {
    POP_LOOK.lock().unwrap().fade
}

fn close_live_handle(handle: Option<LiveHandle>) {
    let Some(h) = handle else { return };
    if debug() {
        eprintln!("[popover] close");
    }
    #[cfg(target_os = "macos")]
    if let Some(ns) = &h.ns {
        mac::set_visible(ns, false);
    }
    if let Some(host) = h.view.browser().and_then(|b| b.host()) {
        host.close_browser(1);
    }
    h.window.close();
}

fn finish_close((closing, emit_closed): (Option<LiveHandle>, bool)) {
    close_live_handle(closing);
    if emit_closed {
        emit(Event::PopoverClosed);
    }
}

pub(crate) fn set_next_tile(tile: PopoverTile) {
    MACHINE.with(|m| m.borrow_mut().set_next_tile(tile));
}

/// Opens `url` (an extension's popup page) in the panel over a page, or where the page goes in a
/// Space with none on screen. Opening the one that is already open (or waiting) closes it, as
/// clicking a toolbar button twice does.
pub fn open_popover(over: PopoverOver, url: &str) -> bool {
    open_popover_with_tile(over, url, TileSource::Queued)
}

fn open_popover_with_tile(over: PopoverOver, url: &str, tile_source: TileSource) -> bool {
    // Check toggle-same and engine readiness BEFORE resolving Space jars or page bounds so a
    // refused or toggled-off open can never lazily create a Space's profile.
    let closing = match MACHINE.with(|m| {
        m.borrow_mut().prepare_open(over, url, tile_source, ready())
    }) {
        OpenPrep::Stop { closing, emit_closed } => {
            finish_close((closing, emit_closed));
            return false;
        }
        OpenPrep::Continue { closing } => closing,
    };
    close_live_handle(closing);

    let (jar_id, jar_ctx, jar_status, has_target, target_str) = match over {
        PopoverOver::Page(tab) => {
            let bounds = TABS.with(|t| t.borrow().get(&tab).map(|w| w.window.bounds()));
            let has_bounds = bounds.is_some();
            let target = bounds
                .map(|b| format!("[{},{},{},{}]", b.x, b.y, b.width, b.height))
                .unwrap_or_default();
            let (id, ctx, status) = if !has_bounds {
                (0, None, JarStatus::Missing)
            } else {
                match page_jar_of(tab) {
                    PageJar::Original => (0, None, JarStatus::Ready),
                    PageJar::Space(n, c) => (n, Some(c), JarStatus::Ready),
                    // Never fall back to jar 0 for a private or unknown page.
                    PageJar::Private | PageJar::Unknown => (0, None, JarStatus::Missing),
                }
            };
            (id, ctx, status, has_bounds, target)
        }
        PopoverOver::Space(n) => {
            let has_slot = SHOWN.with(|s| s.get()).is_some();
            let (ctx, status) = if !has_slot {
                (None, JarStatus::Missing)
            } else if n == 0 {
                (None, JarStatus::Ready)
            } else {
                match jar_context(n) {
                    Some(_) if is_held(n) || is_waiting(n) => (None, JarStatus::Pending),
                    Some(c) => (Some(c), JarStatus::Ready),
                    // Never fall back to another jar: the popup would act on another Space's logins.
                    None => (None, JarStatus::Missing),
                }
            };
            // No page: the popup is told its current tab is a blank one.
            (n, ctx, status, has_slot, "[]".to_string())
        }
    };

    match MACHINE.with(|m| m.borrow_mut().resolve_open(over, url, jar_status, has_target)) {
        OpenPlan::Refused { emit_closed } => {
            finish_close((None, emit_closed));
            return false;
        }
        OpenPlan::WaitForJar => return true,
        OpenPlan::Launch => {}
    }

    let Some((browser_id, handle, ns)) = create_live_popup(over, jar_id, jar_ctx, url, &target_str) else {
        finish_close(MACHINE.with(|m| m.borrow_mut().abort_open()));
        return false;
    };
    let displaced = MACHINE.with(|m| {
        m.borrow_mut().install_open(over, jar_id, url.to_string(), browser_id, handle, now_secs())
    });
    close_live_handle(displaced);
    place_popover();
    #[cfg(target_os = "macos")]
    schedule_popup_frame();
    #[cfg(target_os = "macos")]
    if !HIDDEN.load(Ordering::SeqCst)
        && !BACKGROUND.load(Ordering::Relaxed)
        && let Some(n) = ns
    {
        n.makeKeyAndOrderFront(None);
    }
    true
}

fn create_live_popup(
    over: PopoverOver,
    jar_id: u64,
    jar_ctx: Option<cef::RequestContext>,
    url: &str,
    target_str: &str,
) -> Option<(i32, LiveHandle, Option<NsWindow>)> {
    ensure_anchor_window(jar_id, jar_ctx.clone());
    let mut extra = dictionary_value_create();
    if let Some(d) = extra.as_mut() {
        d.set_string(
            Some(&CefString::from("lointain_target")),
            Some(&CefString::from(target_str)),
        );
    }
    let mut client = LointainClient::new(SharedKey::new(PageKey::Popover));
    let mut delegate = LointainBrowserViewDelegate::new(PageKey::Popover);
    let settings = BrowserSettings { background_color: 0xFF_FF_FF_FF, ..Default::default() };
    // With no jar of its own, the original profile, named (see `create_tab_in`: no context means
    // the profile Chrome used last).
    let mut ctx = jar_ctx.or_else(request_context_get_global_context);
    let view = browser_view_create(
        Some(&mut client),
        Some(&CefString::from(url)),
        Some(&settings),
        extra.as_mut(),
        ctx.as_mut(),
        Some(&mut delegate),
    )?;
    let mut wdel = LointainWindowDelegate::new(PageKey::Popover, RefCell::new(Some(view.clone())));
    let window = window_create_top_level(Some(&mut wdel))?;
    let Some(browser_id) = view.browser().map(|b| b.identifier()) else {
        debug_assert!(false, "extension popup window created without a Chromium browser");
        eprintln!("lointain: refusing extension popup without a Chromium browser");
        window.close();
        return None;
    };
    #[cfg(target_os = "macos")]
    let ns = {
        let ns = mac::window_of_view(window.window_handle() as *mut c_void);
        let look = *POP_LOOK.lock().unwrap();
        if let Some(n) = &ns {
            // Before it is moved on screen: it is empty and white until its page is ready.
            mac::set_alpha(n, 0.0);
            mac::set_blank(n, true);
        }
        if let (Some(p), Some(n)) = (parent(), ns.as_ref()) {
            mac::adopt(&p, n, look.radius);
            mac::set_edge(n, look.edge, look.edge_rgba);
        }
        ns
    };
    #[cfg(not(target_os = "macos"))]
    let ns = None;
    if debug() {
        eprintln!("[popover] open {url} over {over:?} target={target_str}");
    }
    Some((browser_id, LiveHandle { window, view, ns: ns.clone() }, ns))
}

pub fn popover_open() -> bool {
    MACHINE.with(|m| m.borrow().is_open())
}

/// Closes the panel, if open or waiting for its Space's jar profile.
pub fn close_popover() {
    finish_close(MACHINE.with(|m| m.borrow_mut().close()));
}

/// Called from `show`: closes an open or waiting popup if it no longer fits the page on screen.
pub(crate) fn on_shown_changed(shown: Option<PageKey>) {
    finish_close(MACHINE.with(|m| m.borrow_mut().close_if_not_fitting(shown)));
}

/// Opens the popup waiting for `jar`'s profile once that jar is ready or released.
pub(crate) fn on_jar_ready(jar: u64) {
    let waiting = MACHINE.with(|m| m.borrow_mut().take_waiting_for_jar(jar));
    if let Some((url, tile)) = waiting
        && !open_popover_with_tile(PopoverOver::Space(jar), &url, TileSource::Explicit(tile))
    {
        emit(Event::PopoverClosed);
    }
}

/// Jar `jar` failed to open or was dropped: close any waiting or open popup belonging to it.
pub(crate) fn on_jar_gone(jar: u64) {
    finish_close(MACHINE.with(|m| m.borrow_mut().close_for_jar(jar)));
}

/// Test runs only: the panel stays open when focus leaves it (the machine may be in use, or
/// locked, while a check runs). Escape and a second click still close it.
pub fn keep_popover_open(on: bool) {
    POP_STICKY.store(on, Ordering::SeqCst);
}

#[cfg(target_os = "macos")]
pub(crate) fn is_window(window_number: isize) -> Option<bool> {
    MACHINE.with(|m| {
        m.borrow()
            .open_ref()
            .and_then(|p| p.handle.ns.as_ref().map(|ns| ns.windowNumber() == window_number))
    })
}

#[cfg(target_os = "macos")]
pub(crate) fn ns_window() -> Option<NsWindow> {
    MACHINE.with(|m| m.borrow().open_ref().and_then(|p| p.handle.ns.clone()))
}

#[cfg(target_os = "macos")]
pub(crate) fn set_dismissing_press(press: u64) {
    DISMISSING_PRESS.store(press, Ordering::Relaxed);
}

#[cfg(target_os = "macos")]
pub(crate) fn clear_dismissed_by_press() {
    DISMISSING_PRESS.store(0, Ordering::Relaxed);
    MACHINE.with(|m| m.borrow_mut().clear_dismissed_by_press());
}

pub(crate) fn take_dismissed_by_press(url: &str, press: u64) -> bool {
    MACHINE.with(|m| m.borrow_mut().take_dismissed_by_press(url, press))
}

pub(crate) extern "C" fn close_popover_now(_: *mut c_void) {
    let press = DISMISSING_PRESS.swap(0, Ordering::Relaxed);
    finish_close(MACHINE.with(|m| m.borrow_mut().close_from_press(press)));
}

pub(crate) extern "C" fn close_popover_soon(_: *mut c_void) {
    #[cfg(target_os = "macos")]
    {
        let Some(ns) = ns_window() else { return };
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

/// The popup closed itself (`window.close()`) or its browser went away.
pub(crate) fn on_browser_gone(browser_id: Option<i32>) {
    if debug() {
        eprintln!("[popover] gone id={browser_id:?}");
    }
    let (_handle, emit_closed) = MACHINE.with(|m| m.borrow_mut().on_browser_gone(browser_id));
    if emit_closed {
        emit(Event::PopoverClosed);
    }
}

/// The popup's render process terminated.
pub(crate) fn on_browser_crashed(browser_id: Option<i32>) {
    finish_close(MACHINE.with(|m| m.borrow_mut().on_browser_crashed(browser_id)));
}

pub(crate) fn on_resized(browser_id: Option<i32>, w: i32, h: i32) {
    let applied = MACHINE.with(|m| m.borrow_mut().on_resized(browser_id, w, h, now_secs()));
    if !applied {
        return;
    }
    if debug() {
        eprintln!("[popover] size {w}x{h}");
    }
    // Not from inside Chromium's layout pass: moving the window there lays it out again.
    #[cfg(target_os = "macos")]
    mac::on_main_after(0, place_popover_later);
}

/// The popup's page finished loading.
pub(crate) fn on_loaded(browser_id: Option<i32>) {
    MACHINE.with(|m| {
        let _ = m.borrow_mut().on_loaded(browser_id, now_secs());
    });
}

#[cfg(target_os = "macos")]
extern "C" fn place_popover_later(_: *mut c_void) {
    place_popover();
}

/// Sets the panel's look (and restyles an open one).
pub fn set_popover_look(look: PopoverLook) {
    *POP_LOOK.lock().unwrap() = look;
    #[cfg(target_os = "macos")]
    if let Some(ns) = ns_window() {
        mac::set_radius(&ns, look.radius);
        mac::set_edge(&ns, look.edge, look.edge_rgba);
    }
}

/// Opens popups at the page's top-left corner (`true`) or its top-right (the default).
pub fn set_popover_left(left: bool) {
    POP_LEFT.store(left, Ordering::SeqCst);
    place_popover();
}

#[cfg(target_os = "macos")]
fn schedule_popup_frame() {
    thread_local! { static PENDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
    extern "C" fn tick(_: *mut c_void) {
        PENDING.with(|p| p.set(false));
        let (step, ns) = MACHINE.with(|m| {
            let mut m = m.borrow_mut();
            let step = m.tick_reveal(now_secs(), look_fade());
            let ns = m.open_ref().and_then(|p| p.handle.ns.clone());
            (step, ns)
        });
        match step {
            TickStep::RevealNow { size, waited_ms, settled } => {
                if debug() {
                    eprintln!("[popover] show {}x{} after {waited_ms} ms", size.0, size.1);
                }
                if let Some(n) = &ns {
                    mac::set_alpha(n, 0.0);
                    mac::set_blank(n, false);
                }
                if !settled {
                    schedule_popup_frame();
                }
                place_popover();
            }
            TickStep::KeepTicking => {
                schedule_popup_frame();
                place_popover();
            }
            TickStep::Settled => {
                place_popover();
            }
            TickStep::Idle => {}
        }
    }
    if !PENDING.with(|p| p.replace(true)) {
        mac::on_main_after(8, tick);
    }
}

/// Where the panel is now, in the browser window's content (for checks), and the page it is over.
pub fn popover_place() -> Option<(Option<PageKey>, [f64; 4])> {
    #[cfg(target_os = "macos")]
    {
        let (over, ns) = MACHINE.with(|m| {
            let m = m.borrow();
            let p = m.open_ref()?;
            Some((p.over, p.handle.ns.clone()?))
        })?;
        let par = parent()?;
        let r = mac::rect_in_parent(&par, &ns)?;
        let key = match over {
            PopoverOver::Page(k) => Some(k),
            PopoverOver::Space(_) => None,
        };
        Some((key, r))
    }
    #[cfg(not(target_os = "macos"))]
    None
}

pub(crate) fn place_popover() {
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
        let snapshot = MACHINE.with(|m| {
            let m = m.borrow();
            let open = m.open_ref()?;
            if key.is_some() && !open.over.fits(key) {
                return None;
            }
            let (rect, alpha) =
                compute_placement(open, page, POP_LEFT.load(Ordering::SeqCst), look_fade(), now_secs());
            let opening = open.reveal != Reveal::Shown;
            Some((open.handle.window.clone(), open.handle.ns.clone(), rect, alpha, opening))
        });
        let Some((window, ns, rect, alpha, opening)) = snapshot else { return };
        if let Some([x, y, w, h]) = mac::screen_rect(&p, rect) {
            let want = Rect {
                x: x.round() as i32,
                y: y.round() as i32,
                width: w.round() as i32,
                height: h.round() as i32,
            };
            let now = window.bounds();
            if debug() {
                eprintln!("[popover] place page={page:?} want={want:?} now={now:?}");
            }
            if (now.x, now.y, now.width, now.height) != (want.x, want.y, want.width, want.height) {
                window.set_bounds(Some(&want));
            }
        }
        if let Some(ns) = &ns {
            if opening {
                mac::set_alpha(ns, alpha);
            } else {
                mac::set_visible(ns, true);
            }
        }
    }
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tab_page as tab;

    fn sample_tile() -> PopoverTile {
        PopoverTile { rect: [80., 154., 52., 42.], on_right: false, reduced_motion: false }
    }

    #[test]
    fn a_popup_stays_only_while_what_it_opened_over_is_on_screen() {
        assert!(PopoverOver::Page(tab(3)).fits(Some(tab(3))));
        assert!(!PopoverOver::Page(tab(3)).fits(Some(tab(4))));
        assert!(!PopoverOver::Page(tab(3)).fits(None), "its page left the screen");
        assert!(PopoverOver::Space(0).fits(None));
        assert!(!PopoverOver::Space(0).fits(Some(tab(3))), "a page came on screen");
    }

    #[test]
    fn a_popup_shows_once_its_page_has_a_size_that_holds() {
        let full = (480, 600);
        assert!(popup_ready(full, true, 0.06, 0.2));
        assert!(!popup_ready(full, false, 0.5, 0.5), "still loading");
        assert!(!popup_ready(full, true, 0.02, 0.2), "it just changed size");
        assert!(!popup_ready((25, 25), true, 0.5, 0.5), "nothing drawn yet");
        assert!(!popup_ready((33, 600), true, 0.5, 0.5), "half laid out");
        assert!(popup_ready((25, 25), false, 0.0, 1.0), "never kept waiting for more than a second");
    }

    #[test]
    fn sidebar_popup_follows_its_row_and_fits_after_resize() {
        let page = [260., 10., 800., 500.];
        let tile = sample_tile();
        assert_eq!(popup_beside_tile(page, (360, 240), tile), [270., 154., 360., 240.]);
        assert_eq!(popup_beside_tile(page, (800, 600), tile), [270., 20., 780., 480.]);
        assert_eq!(popup_beside_tile([0., 0., 800., 500.], (360, 240), tile), [142., 154., 360., 240.]);
        let right = PopoverTile { rect: [1100., 200., 52., 42.], on_right: true, ..tile };
        assert_eq!(popup_beside_tile(page, (360, 240), right), [690., 200., 360., 240.]);
        let end = popup_beside_tile(page, (360, 240), tile);
        assert_eq!(popup_motion(end, Some(tile), 0.0), ([248., 154., 360., 240.], 0.0));
        assert_eq!(popup_motion(end, Some(right), 0.5), ([272.75, 154., 360., 240.], 0.875));
        assert_eq!(popup_motion(end, Some(tile), 1.0), (end, 1.0));
        assert_eq!(popup_motion(end, None, 0.5), (end, 0.875), "no tile to slide out of");
    }

    fn open_step(
        m: &mut PopoverMachine<u32>,
        over: PopoverOver,
        url: &str,
        tile_source: TileSource,
        ready: bool,
        jar_status: JarStatus,
        has_target: bool,
    ) -> Result<(Option<u32>, OpenPlan), (Option<u32>, bool)> {
        match m.prepare_open(over, url, tile_source, ready) {
            OpenPrep::Stop { closing, emit_closed } => Err((closing, emit_closed)),
            OpenPrep::Continue { closing } => {
                Ok((closing, m.resolve_open(over, url, jar_status, has_target)))
            }
        }
    }

    fn open_and_install(
        m: &mut PopoverMachine<u32>,
        over: PopoverOver,
        jar: u64,
        url: &str,
        tile_source: TileSource,
        browser_id: i32,
        handle: u32,
        now: f64,
    ) -> Option<u32> {
        let (closing, plan) =
            open_step(m, over, url, tile_source, true, JarStatus::Ready, true).expect("continue");
        assert_eq!(plan, OpenPlan::Launch);
        assert_eq!(m.install_open(over, jar, url.into(), browser_id, handle, now), None);
        closing
    }

    #[test]
    fn space_isolation_refuses_missing_jar_and_scopes_ready_and_drop_to_matching_jar() {
        let mut m: PopoverMachine<u32> = PopoverMachine::default();

        // Missing Space jar (> 0) must be refused and never fall back to jar 0 or queue.
        assert_eq!(
            open_step(&mut m, PopoverOver::Space(2), "chrome-extension://ext/pop.html", TileSource::Queued, true, JarStatus::Missing, true),
            Ok((None, OpenPlan::Refused { emit_closed: false }))
        );
        assert!(matches!(m.state(), PopoverState::Closed));

        // Private or unknown page jar must ALSO be refused and never fall back to jar 0.
        assert_eq!(
            open_step(&mut m, PopoverOver::Page(tab(9)), "chrome-extension://ext/pop.html", TileSource::Queued, true, JarStatus::Missing, true),
            Ok((None, OpenPlan::Refused { emit_closed: false }))
        );
        assert_eq!(
            open_step(&mut m, PopoverOver::Page(tab(9)), "chrome-extension://ext/pop.html", TileSource::Queued, true, JarStatus::Pending, true),
            Ok((None, OpenPlan::Refused { emit_closed: false }))
        );
        assert!(matches!(m.state(), PopoverState::Closed));

        // Pending Space jar queues WaitingForJar with the tile preserved.
        let tile = sample_tile();
        m.set_next_tile(tile);
        assert_eq!(
            open_step(&mut m, PopoverOver::Space(2), "chrome-extension://ext/pop.html", TileSource::Queued, true, JarStatus::Pending, true),
            Ok((None, OpenPlan::WaitForJar))
        );
        assert_eq!(m.jar(), Some(2));
        assert_eq!(m.over(), Some(PopoverOver::Space(2)));

        // Unrelated jar becoming ready or dropping must NOT touch Space 2's waiting popup.
        assert_eq!(m.take_waiting_for_jar(3), None);
        assert_eq!(m.close_for_jar(3), (None, false));
        assert_eq!(m.jar(), Some(2));

        // Matching jar becoming ready hands back (url, tile) and leaves machine Closed ready to launch.
        let taken = m.take_waiting_for_jar(2);
        assert_eq!(taken, Some(("chrome-extension://ext/pop.html".to_string(), Some(tile))));
        assert!(matches!(m.state(), PopoverState::Closed));

        // Install an open popup in jar 2; dropping jar 3 leaves it alone, dropping jar 2 closes it.
        assert_eq!(
            open_and_install(&mut m, PopoverOver::Space(2), 2, "chrome-extension://ext/pop.html", TileSource::Explicit(Some(tile)), 20, 200, 0.0),
            None
        );
        assert_eq!(m.close_for_jar(3), (None, false));
        assert!(m.is_open());
        assert_eq!(m.close_for_jar(2), (Some(200), true));
        assert!(!m.is_open());
    }

    #[test]
    fn toggle_same_works_for_both_waiting_and_open_popups() {
        let mut m: PopoverMachine<u32> = PopoverMachine::default();
        let url = "chrome-extension://ext/pop.html";

        // Clicking same tile while waiting stops in prepare_open (before touching any jar) and emits closed.
        assert_eq!(
            open_step(&mut m, PopoverOver::Space(4), url, TileSource::Queued, true, JarStatus::Pending, true),
            Ok((None, OpenPlan::WaitForJar))
        );
        assert!(matches!(
            m.prepare_open(PopoverOver::Space(4), url, TileSource::Queued, true),
            OpenPrep::Stop { closing: None, emit_closed: true }
        ));
        assert!(matches!(m.state(), PopoverState::Closed));

        // Clicking same tile while open stops in prepare_open and returns its handle + emit_closed = true.
        assert_eq!(open_and_install(&mut m, PopoverOver::Page(tab(5)), 0, url, TileSource::Queued, 50, 500, 1.0), None);
        assert!(matches!(
            m.prepare_open(PopoverOver::Page(tab(5)), url, TileSource::Queued, true),
            OpenPrep::Stop { closing: Some(500), emit_closed: true }
        ));
        assert!(matches!(m.state(), PopoverState::Closed));
    }

    #[test]
    fn waiting_popup_closes_when_a_page_comes_on_screen() {
        let mut m: PopoverMachine<u32> = PopoverMachine::default();
        assert_eq!(
            open_step(&mut m, PopoverOver::Space(2), "chrome-extension://ext/pop.html", TileSource::Queued, true, JarStatus::Pending, true),
            Ok((None, OpenPlan::WaitForJar))
        );
        // Still over empty space: stays waiting.
        assert_eq!(m.close_if_not_fitting(None), (None, false));
        assert_eq!(m.jar(), Some(2));
        // A page comes on screen: waiting Space popup closes and emits PopoverClosed once.
        assert_eq!(m.close_if_not_fitting(Some(tab(7))), (None, true));
        assert!(matches!(m.state(), PopoverState::Closed));
    }

    #[test]
    fn replacing_a_popup_filters_stale_browser_callbacks_from_the_old_one() {
        let mut m: PopoverMachine<u32> = PopoverMachine::default();
        let url_a = "chrome-extension://a/pop.html";
        let url_b = "chrome-extension://b/pop.html";

        // Open popup A with browser_id 10.
        assert_eq!(open_and_install(&mut m, PopoverOver::Page(tab(1)), 0, url_a, TileSource::Queued, 10, 100, 0.0), None);

        // Open popup B over the same page: closes A (handle 100) and launches B (browser_id 11).
        assert_eq!(open_and_install(&mut m, PopoverOver::Page(tab(1)), 0, url_b, TileSource::Queued, 11, 200, 0.1), Some(100));

        // Late resize, load, crash, and on_before_close from old browser 10 must NEVER affect B.
        assert!(!m.on_resized(Some(10), 123, 456, 0.2));
        assert!(!m.on_loaded(Some(10), 0.2));
        assert_eq!(m.on_browser_crashed(Some(10)), (None, false));
        assert_eq!(m.on_browser_gone(Some(10)), (None, false));
        assert!(m.is_open());
        assert_eq!(m.open_ref().unwrap().handle, 200);
        assert_eq!(m.open_ref().unwrap().size, INITIAL_SIZE);

        // Matching browser id closes cleanly.
        assert_eq!(m.on_browser_gone(Some(11)), (Some(200), true));
        assert!(!m.is_open());
    }

    #[test]
    fn reveal_lifecycle_progresses_waiting_to_showing_to_shown_and_honors_reduced_motion() {
        let mut m: PopoverMachine<u32> = PopoverMachine::default();
        assert_eq!(open_and_install(&mut m, PopoverOver::Page(tab(1)), 0, "chrome-extension://a/pop.html", TileSource::Queued, 1, 10, 10.0), None);

        // Not loaded yet: keeps ticking.
        assert_eq!(m.tick_reveal(10.05, 0.14), TickStep::KeepTicking);
        // Load finishes and resizes to a real size: still needs 0.06s stability.
        assert!(m.on_loaded(Some(1), 10.10));
        assert!(m.on_resized(Some(1), 400, 320, 10.12));
        assert_eq!(m.tick_reveal(10.15, 0.14), TickStep::KeepTicking);
        // After 0.06s stillness -> RevealNow and enters Showing.
        assert_eq!(
            m.tick_reveal(10.19, 0.14),
            TickStep::RevealNow { size: (400, 320), waited_ms: 190, settled: false }
        );
        assert!(matches!(m.open_ref().unwrap().reveal, Reveal::Showing { .. }));
        // Mid-fade keeps ticking, then settles after look_fade (0.14s).
        assert_eq!(m.tick_reveal(10.25, 0.14), TickStep::KeepTicking);
        assert_eq!(m.tick_reveal(10.35, 0.14), TickStep::Settled);
        assert_eq!(m.open_ref().unwrap().reveal, Reveal::Shown);
        assert_eq!(m.tick_reveal(10.40, 0.14), TickStep::Idle);

        // Reduced motion skips Showing and jumps straight to Shown on RevealNow.
        assert_eq!(m.close(), (Some(10), true));
        let tile = PopoverTile { reduced_motion: true, ..sample_tile() };
        assert_eq!(
            open_and_install(&mut m, PopoverOver::Page(tab(1)), 0, "chrome-extension://a/pop.html", TileSource::Explicit(Some(tile)), 2, 20, 20.0),
            None
        );
        assert!(m.on_loaded(Some(2), 20.0));
        assert_eq!(
            m.tick_reveal(20.08, 0.14),
            TickStep::RevealNow { size: INITIAL_SIZE, waited_ms: 80, settled: true }
        );
        assert_eq!(m.open_ref().unwrap().reveal, Reveal::Shown);
    }

    #[test]
    fn jar_drop_or_fail_while_waiting_emits_closed_once_and_never_reopens() {
        let mut m: PopoverMachine<u32> = PopoverMachine::default();
        assert_eq!(
            open_step(&mut m, PopoverOver::Space(5), "chrome-extension://a/pop.html", TileSource::Queued, true, JarStatus::Pending, true),
            Ok((None, OpenPlan::WaitForJar))
        );
        assert_eq!(m.close_for_jar(5), (None, true));
        assert_eq!(m.close_for_jar(5), (None, false), "second drop emits nothing");
        assert_eq!(m.take_waiting_for_jar(5), None, "late jar_ready finds nothing waiting");
    }

    #[test]
    fn open_guards_engine_ready_target_bounds_and_explicit_none_tile() {
        let mut m: PopoverMachine<u32> = PopoverMachine::default();
        let tile = sample_tile();
        let url = "chrome-extension://a/pop.html";

        // Engine not ready stops in prepare_open and consumes any queued tile so it cannot leak.
        m.set_next_tile(tile);
        assert!(matches!(
            m.prepare_open(PopoverOver::Page(tab(1)), url, TileSource::Queued, false),
            OpenPrep::Stop { closing: None, emit_closed: false }
        ));
        // Next open with engine ready must NOT inherit the consumed tile.
        assert_eq!(open_and_install(&mut m, PopoverOver::Page(tab(1)), 0, url, TileSource::Queued, 1, 10, 0.0), None);
        assert_eq!(m.open_ref().unwrap().tile, None);
        assert_eq!(m.close(), (Some(10), true));

        // Explicit(None) from a waiting popup must NOT steal a later queued tile.
        m.set_next_tile(tile);
        assert_eq!(open_and_install(&mut m, PopoverOver::Space(2), 2, url, TileSource::Explicit(None), 2, 20, 0.0), None);
        assert_eq!(m.open_ref().unwrap().tile, None);
        assert_eq!(m.close(), (Some(20), true));
        // That queued tile is still intact for the next direct open.
        assert_eq!(open_and_install(&mut m, PopoverOver::Page(tab(1)), 0, url, TileSource::Queued, 3, 30, 0.0), None);
        assert_eq!(m.open_ref().unwrap().tile, Some(tile));

        // Missing target bounds refuses and closes any previously open popup.
        assert_eq!(
            open_step(&mut m, PopoverOver::Page(tab(2)), "chrome-extension://b/pop.html", TileSource::Queued, true, JarStatus::Ready, false),
            Ok((Some(30), OpenPlan::Refused { emit_closed: true }))
        );
        assert!(matches!(m.state(), PopoverState::Closed));

        // Aborting an in-flight replacement emits PopoverClosed because a previous popup was closed.
        assert_eq!(open_and_install(&mut m, PopoverOver::Page(tab(1)), 0, url, TileSource::Queued, 4, 40, 0.0), None);
        assert_eq!(
            open_step(&mut m, PopoverOver::Page(tab(1)), "chrome-extension://b/pop.html", TileSource::Queued, true, JarStatus::Ready, true),
            Ok((Some(40), OpenPlan::Launch))
        );
        assert!(matches!(m.state(), PopoverState::Opening { had_previous: true, .. }));
        assert_eq!(m.abort_open(), (None, true));
        assert!(matches!(m.state(), PopoverState::Closed));

        // Space(0) launches when Ready (original profile) and refuses when Missing.
        assert_eq!(
            open_step(&mut m, PopoverOver::Space(0), url, TileSource::Queued, true, JarStatus::Ready, true),
            Ok((None, OpenPlan::Launch))
        );
        assert_eq!(m.abort_open(), (None, false));
    }

    #[test]
    fn replacing_waiting_popup_in_another_space_switches_jar_cleanly_without_spurious_closed() {
        let mut m: PopoverMachine<u32> = PopoverMachine::default();
        assert_eq!(
            open_step(&mut m, PopoverOver::Space(2), "chrome-extension://a/pop.html", TileSource::Queued, true, JarStatus::Pending, true),
            Ok((None, OpenPlan::WaitForJar))
        );
        // Switching to a different Space's pending jar replaces the wait without emitting PopoverClosed.
        assert_eq!(
            open_step(&mut m, PopoverOver::Space(3), "chrome-extension://a/pop.html", TileSource::Queued, true, JarStatus::Pending, true),
            Ok((None, OpenPlan::WaitForJar))
        );
        assert_eq!(m.jar(), Some(3));
        assert_eq!(m.take_waiting_for_jar(2), None, "old Space 2 wait is gone");
        // Stale browser-gone callback while waiting for a jar must not disturb WaitingForJar.
        assert_eq!(m.on_browser_gone(Some(99)), (None, false));
        assert!(m.take_waiting_for_jar(3).is_some(), "new Space 3 wait is active");
        // Space(n > 0) with no page slot (has_target = false) must refuse without entering WaitingForJar.
        assert_eq!(
            open_step(&mut m, PopoverOver::Space(3), "chrome-extension://a/pop.html", TileSource::Queued, true, JarStatus::Pending, false),
            Ok((None, OpenPlan::Refused { emit_closed: false }))
        );
        assert!(matches!(m.state(), PopoverState::Closed));
    }

    #[test]
    fn compute_placement_matches_reveal_phases_and_clamps_within_page() {
        let mut m: PopoverMachine<u32> = PopoverMachine::default();
        let tile = sample_tile();
        let page = [260., 10., 800., 500.];
        assert_eq!(
            open_and_install(&mut m, PopoverOver::Page(tab(1)), 0, "chrome-extension://a/pop.html", TileSource::Explicit(Some(tile)), 1, 10, 5.0),
            None
        );

        // While Waiting: starts offset by -22px and alpha 0.0.
        let (r0, a0) = compute_placement(m.open_ref().unwrap(), page, false, 0.14, 5.02);
        assert_eq!(a0, 0.0);
        assert_eq!(r0, [248., 154., 360., 240.]);

        // Advance to Showing, verify midpoint alpha is strictly between 0 and 1.
        assert!(m.on_loaded(Some(1), 5.0));
        assert!(matches!(m.tick_reveal(5.07, 0.14), TickStep::RevealNow { .. }));
        let (_rmid, amid) = compute_placement(m.open_ref().unwrap(), page, false, 0.14, 5.14);
        assert!(amid > 0.5 && amid < 1.0, "expected eased midpoint alpha, got {amid}");

        // Settle to Shown: exact target rect and alpha 1.0.
        assert_eq!(m.tick_reveal(5.22, 0.14), TickStep::Settled);
        let (r1, a1) = compute_placement(m.open_ref().unwrap(), page, false, 0.14, 5.25);
        assert_eq!(a1, 1.0);
        assert_eq!(r1, [270., 154., 360., 240.]);
    }

    #[test]
    fn close_from_press_matches_only_same_url_and_press_without_timeout() {
        let mut m: PopoverMachine<u32> = PopoverMachine::default();
        let url_a = "chrome-extension://a/pop.html";
        let url_b = "chrome-extension://b/pop.html";
        assert_eq!(
            open_and_install(&mut m, PopoverOver::Page(tab(1)), 0, url_a, TileSource::Queued, 1, 10, 1.0),
            None
        );

        // Press #7 closes popup A: same (url_a, 7) matches regardless of elapsed time.
        assert_eq!(m.close_from_press(7), (Some(10), true));
        assert!(!m.take_dismissed_by_press(url_b, 7), "different extension must still open");
        assert!(!m.take_dismissed_by_press(url_a, 8), "next mouse press must reopen");
        assert!(!m.take_dismissed_by_press(url_a, 0), "non-mouse release (0) must never match");

        // Stale browser-gone callback after close_from_press must not wipe the record before mouse-up.
        assert_eq!(m.on_browser_gone(Some(1)), (None, false));
        assert!(m.take_dismissed_by_press(url_a, 7));
        assert!(!m.take_dismissed_by_press(url_a, 7), "consumed once on release");

        // Explicit non-press close or clear_dismissed_by_press clears the record.
        assert_eq!(
            open_and_install(&mut m, PopoverOver::Page(tab(1)), 0, url_a, TileSource::Queued, 2, 20, 2.0),
            None
        );
        assert_eq!(m.close_from_press(9), (Some(20), true));
        m.clear_dismissed_by_press();
        assert!(!m.take_dismissed_by_press(url_a, 9));
    }
}
