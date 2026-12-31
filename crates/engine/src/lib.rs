//! Chromium for Lointain. CEF in Chrome style (real extensions), one frameless CEF window per
//! tab, attached as a child of the Rune window and kept over the page slot.
//!
//! Everything here runs on the main thread: CEF uses a single-threaded message loop pumped
//! through libdispatch, and Rune drives the same run loop. CEF callbacks push [`Event`]s into a
//! queue the app drains each frame.

#![allow(unsafe_code)]
// Off macOS the crate is compiled only for the headless tests: what drives AppKit is left out.
#![cfg_attr(not(target_os = "macos"), allow(unused, dead_code))]

#[cfg(target_os = "macos")]
pub mod mac;
pub mod display_sync;
pub mod pointer;
pub mod pump;
pub mod seam;
mod audio;
mod bench;
mod handlers;
mod loading;
mod jars;

/// The space jars that have a folder under a profile root (see `jars::on_disk`).
pub fn jars_on_disk(root: &std::path::Path) -> Vec<u64> {
    jars::on_disk(root)
}

/// The profiles under a profile root that hold a history of Chromium's (see `jars::with_history`).
pub fn jars_with_history(root: &std::path::Path) -> Vec<u64> {
    jars::with_history(root)
}

/// The space jars whose copy of the original logins failed as Chromium started (see `jars::tidy`).
pub fn jar_seed_failures() -> Vec<u64> {
    jars::take_seed_failures()
}
mod page_menu;
mod recovery;
mod site_cdp;
mod site_scripts;
mod switcher;

pub use pointer::PeekZone;
pub use seam::{Command, Engine, PopoverOver};
pub use audio::*;
pub use bench::*;
pub use handlers::*;
pub use page_menu::*;
pub use recovery::*;
pub use site_cdp::*;
use switcher::*;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use lointain_core::keys::{once_per_press, page_first};
use cef::*;

// ---- Tab keys, reserved keys & stray popups -----------------------------------------------------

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

/// Chromium's own extension manager (`chrome://extensions`), loaded in a page that is never
/// shown: Settings → Extensions calls its `chrome.developerPrivate` / `chrome.management` API
/// through DevTools (`Command::Cdp`), so every change is made and enforced by Chromium while the
/// person only ever sees Lointain's screen. Its window stays off screen, with no parent.
pub const MANAGER: TabKey = u64::MAX - 4;

/// The page that clears Chromium's own history, in one profile after another
/// (`lointain_core::history_sweep`). Never shown, as [`MANAGER`].
pub const SWEEPER: TabKey = u64::MAX - 5;

/// Chromium's extension manager in another space's jar, where the first Space's extensions are
/// made to match (`lointain_core::ext_mirror`). Never shown, as [`MANAGER`].
pub const MIRROR: TabKey = u64::MAX - 6;

/// Whether `key` is a page of Lointain's own that nobody sees: its driver opens one, waits for
/// its `Closed`, and may open the next under the same key.
pub(crate) fn is_hidden_helper(key: TabKey) -> bool {
    matches!(key, MANAGER | SWEEPER | MIRROR)
}

/// Base key for ephemeral Link Preview and external lightweight browser windows. Keys in
/// `[LINK_PREVIEW_BASE, POPOVER)` never collide with real `TabId`s and never appear in the
/// sidebar, session, or recents until promoted via [`seam::Command::PromoteTab`].
pub const LINK_PREVIEW_BASE: TabKey = 1 << 61;

/// Base key for closed tabs' pages kept until their downloads end (`close_tab`): below the held
/// and preview ranges, far above any tab's id.
const LINGERING_BASE: TabKey = 1 << 60;

/// Sentinel key assigned to an app-closed page in [`close_tab`] before destroying it so no late
/// Chromium callback or `on_before_close` cleanup can act on the tab's key (or a newly opened page
/// reusing that key). Below [`LINK_PREVIEW_BASE`] so `beforeunload` still answers Leave cleanly.
pub(crate) const CLOSING: TabKey = LINGERING_BASE - 1;

/// Base key for the pages of closed tabs that hold something, kept while they can come back
/// ([`seam::Command::HoldTab`]): between the lingering downloads' range and the previews'. The
/// app picks the keys. No tab uses one, so whatever such a page reports lands on no row.
pub const HELD_BASE: TabKey = 3 << 59;

/// True when `key` belongs to a closed tab's kept page.
pub fn is_held_key(key: TabKey) -> bool {
    (HELD_BASE..LINK_PREVIEW_BASE).contains(&key)
}

pub(crate) fn is_lingering_key(key: TabKey) -> bool {
    (LINGERING_BASE..HELD_BASE).contains(&key)
}

/// True for any page that the app has already closed (`CLOSING` or `LINGERING`): its callbacks
/// must never emit page events or touch another page's engine state under its old tab key.
pub(crate) fn is_silenced_key(key: TabKey) -> bool {
    key == CLOSING || is_lingering_key(key)
}

/// The pages an agent's run works in ([`seam::Host::RunTabs`]): they download nothing, open no
/// window of their own, and out of view ask the person for nothing. The second set holds the
/// kept pages of closed ones, which the app's list does not name.
static RUN_TABS: Mutex<std::collections::BTreeSet<TabKey>> = Mutex::new(std::collections::BTreeSet::new());
static HELD_RUN_TABS: Mutex<std::collections::BTreeSet<TabKey>> = Mutex::new(std::collections::BTreeSet::new());
/// The pages a run left that the person has been shown since ([`seam::Host::RunLeft`]): a download
/// the run started may still be on its way, so they save nothing until the person clicks or types
/// in them, or sends them somewhere (`true` once they have).
static LEFT_TABS: Mutex<std::collections::BTreeMap<TabKey, bool>> = Mutex::new(std::collections::BTreeMap::new());
/// Last protected security/policy main-frame load error per tab (e.g. certificate error or unsafe
/// port) that Chromium handles with its own interstitial instead of Lointain's recovery screen.
/// Cleared on next navigation, load end, or tab close so `poke`'s `wait-loaded` gate can fail loudly.
static LAST_LOAD_ERROR: Mutex<std::collections::BTreeMap<TabKey, String>> = Mutex::new(std::collections::BTreeMap::new());

pub(crate) fn record_load_error(key: TabKey, err: String) {
    LAST_LOAD_ERROR.lock().unwrap().insert(key, err);
}

pub(crate) fn clear_load_error(key: TabKey) {
    LAST_LOAD_ERROR.lock().unwrap().remove(&key);
}

/// Last Chromium main-frame security/policy load error on `key`, if any (dev/test gate helper).
pub fn last_load_error(key: TabKey) -> Option<String> {
    LAST_LOAD_ERROR.lock().unwrap().get(&key).cloned()
}

pub(crate) fn set_left_tabs(tabs: Vec<TabKey>) {
    let mut left = LEFT_TABS.lock().unwrap();
    left.retain(|k, _| tabs.contains(k));
    for t in tabs {
        left.entry(t).or_insert(false);
    }
}

/// The person did something with `key`'s page: what it saves from here on is theirs.
pub(crate) fn person_acted(key: TabKey) {
    if let Some(acted) = LEFT_TABS.lock().unwrap().get_mut(&key) {
        *acted = true;
    }
}

fn ns_number(ns: &Option<NsWindow>) -> Option<isize> {
    #[cfg(target_os = "macos")]
    return ns.as_ref().map(|ns| ns.windowNumber());
    #[cfg(not(target_os = "macos"))]
    None
}

/// A click or a key press in the window numbered `n`: the person's (or a test's), never an
/// agent's, whose clicks do not pass through AppKit.
pub(crate) fn person_acted_in(n: isize) {
    if LEFT_TABS.lock().unwrap().values().all(|&acted| acted) {
        return;
    }
    let key = TABS.with(|t| t.try_borrow().ok().and_then(|t| t.iter().find(|(_, w)| w.visible && ns_number(&w.ns) == Some(n)).map(|(&k, _)| k)));
    if let Some(key) = key {
        person_acted(key);
    }
}

/// Whether `key`'s page may save nothing: a run works in it, one did and the person has not
/// taken it over, or it is already closing (`CLOSING`). `LINGERING` pages stay allowed so
/// downloads that were already running when the tab closed can finish.
pub(crate) fn saves_nothing(key: TabKey) -> bool {
    key == CLOSING || is_run_tab(key) || LEFT_TABS.lock().unwrap().get(&key) == Some(&false)
}

pub(crate) fn set_run_tabs(tabs: Vec<TabKey>) {
    *RUN_TABS.lock().unwrap() = tabs.into_iter().collect();
}

/// Whether an agent's run works in `key`'s page.
pub fn is_run_tab(key: TabKey) -> bool {
    RUN_TABS.lock().unwrap().contains(&key) || HELD_RUN_TABS.lock().unwrap().contains(&key)
}

/// A page that takes another key takes being a run's with it.
fn rekey_run_tab(from: TabKey, to: TabKey) {
    let was = saves_nothing(from);
    HELD_RUN_TABS.lock().unwrap().remove(&from);
    if was && is_held_key(to) {
        HELD_RUN_TABS.lock().unwrap().insert(to);
    }
}

/// Whether `key`'s page is off screen, or has no page window yet.
pub(crate) fn out_of_view(key: TabKey) -> bool {
    TABS.with(|t| t.try_borrow().ok().and_then(|t| t.get(&key).map(|w| !w.visible))).unwrap_or(true)
}

/// True when `key` belongs to an ephemeral Link Preview or external lightweight window.
pub fn is_preview_key(key: TabKey) -> bool {
    (LINK_PREVIEW_BASE..POPOVER).contains(&key) && key != ANCHOR && !is_hidden_helper(key)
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
        use std::io::Write;
        let line = format!("[stray] adopt id={id} private={private} url={url}\n");
        let _ = std::io::stderr().lock().write_all(line.as_bytes());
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

// ---- Events & page types ------------------------------------------------------------------------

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
    /// A page an agent's run works in tried to download a file, and was refused.
    DownloadRefused {
        tab: TabKey,
    },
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
    /// Why `tab` is busy, sent just before a busy [`Event::Busy`] for the same `req` when it is
    /// known: `"in a call"`, `"downloading"`, `"playing"` or `"typing"` (a form holds typed
    /// text). Added without raising the trace format.
    BusyReason { tab: TabKey, req: u64, why: String },
    /// The answer to [`seam::Command::CookiesElsewhere`]: the jars among those asked that hold
    /// a cookie for the page's origin (only presence; nothing is read out or copied).
    CookiesElsewhere { tab: TabKey, req: u64, jars: Vec<u64> },
    /// The answer to [`seam::Command::HasSessionCookies`]: whether the Space's cookie jar holds
    /// at least one `HttpOnly` session cookie for `origin` (`None` if the store could not be read).
    /// Not tied to a tab so closing the tab never drops the answer.
    SessionCookies { req: u64, origin: String, has_httponly: Option<bool> },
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
    /// ⌘ is now the only modifier down in one of the app's windows (`held`), or no longer is.
    CommandHeld { held: bool },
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

fn is_zero_tab(tab: &TabKey) -> bool {
    *tab == 0
}

/// A download, as the sidebar shows it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Download {
    pub id: u32,
    /// The tab that initiated this download (0 when unknown, e.g. legacy recorded traces).
    #[serde(default, skip_serializing_if = "is_zero_tab")]
    pub tab: TabKey,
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

// ---- Event queue, page keys & quit --------------------------------------------------------------

static PAGE_KEYS: Mutex<Vec<(i32, u32, String)>> = Mutex::new(Vec::new());

/// The page side of keys.toml: (Windows key code, modifier bits, id). A page key event whose
/// code and modifiers match exactly is the browser's; every other key goes to the page.
pub fn set_page_keys(table: Vec<(i32, u32, String)>) {
    *PAGE_KEYS.lock().unwrap() = table;
}

static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());
static WAKER: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);

/// The page key an [`Event`] belongs to, when it reports news of one page.
/// Global events (downloads, shortcuts, window switcher, popover) return `None`.
pub(crate) fn event_tab_key(e: &Event) -> Option<TabKey> {
    use Event as E;
    match e {
        E::Url(k, _)
        | E::Title(k, _)
        | E::Favicon(k, _)
        | E::FaviconRgba(k, ..)
        | E::PageFocused(k)
        | E::LoadFailed(k, _)
        | E::Crashed(k)
        | E::Loaded(k)
        | E::Closed(k) => Some(*k),
        E::OpenTab { from, .. } | E::LinkPreview { from, .. } => Some(*from),
        E::LinkPreviewEscape { key } => Some(*key),
        E::Loading { tab, .. }
        | E::Found { tab, .. }
        | E::LoadFailedDetail { tab, .. }
        | E::CrashedDetail { tab, .. }
        | E::DownloadRefused { tab }
        | E::CdpResult { tab, .. }
        | E::SitePermissions { tab, .. }
        | E::SiteCookies { tab, .. }
        | E::SiteStorage { tab, .. }
        | E::SiteDataCleared { tab, .. }
        | E::Busy { tab, .. }
        | E::BusyReason { tab, .. }
        | E::CookiesElsewhere { tab, .. }
        | E::Audio { tab, .. }
        | E::Zoom { tab, .. }
        | E::ZoomMenu { tab }
        | E::NavHistory { tab, .. }
        | E::LinkStatus { tab, .. }
        | E::LinkStatusDodge { tab, .. } => Some(*tab),
        E::PageContextMenu(ctx) => Some(ctx.tab),
        E::Ready
        | E::SessionCookies { .. }
        | E::Shortcut(_)
        | E::OpenUrl(_)
        | E::PopoverClosed
        | E::Download(_)
        | E::Peek(_)
        | E::ZoomDismiss
        | E::NavHistoryDismiss
        | E::SwitcherStep { .. }
        | E::SwitcherCommit
        | E::SwitcherCancel
        | E::CommandHeld { .. }
        | E::PageContextMenuDismiss { .. } => None,
    }
}

/// Drops any already-queued per-page events for `key` from [`EVENTS`] (used when a page closes
/// or moves off `key` so stale news never lands on a new page reusing `key`).
pub(crate) fn purge_queued_events(key: TabKey) {
    EVENTS.lock().unwrap().retain(|e| event_tab_key(e) != Some(key));
}

fn emit(e: Event) {
    if event_tab_key(&e).is_some_and(is_silenced_key) {
        return;
    }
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

/// A page key Lointain takes before Chromium (`mac::page_shortcut_key`): runs the keys.toml
/// binding for `code` (Windows key code) and `mods` (Lointain's modifier bits), if there is one.
/// True when there was. Key-repeats of what runs once a press (`bar.open`) are consumed without
/// running it again. A page-first command's key is left to the page ([`left_by_page`]).
pub(crate) fn page_shortcut(code: i32, mods: u32, repeat: bool) -> bool {
    let Some(id) = shortcut_for(code, mods).filter(|id| !page_first(id)) else { return false };
    if repeat && once_per_press(&id) {
        return true;
    }
    if debug() {
        eprintln!("[key] page shortcut {id}, taken before Chromium");
    }
    emit(Event::Shortcut(id));
    true
}

/// A key press as macOS reported it, read back when the page has answered.
pub(crate) struct KeyPress {
    /// Its (Windows key code, modifier bits), when keys.toml can name it.
    pub chord: Option<(i32, u32)>,
    pub repeat: bool,
    /// When it was pressed, and now, in seconds since the Mac started.
    pub pressed: f64,
    pub now: f64,
}

/// How long a page may take over a key before its press no longer counts: past this the person
/// has seen nothing happen and moved on, and a folder going then would come from nowhere.
const PAGE_ANSWER_SECS: f64 = 2.0;

/// When the last page-first command ran (seconds since the Mac started).
static LEFT_AT: Mutex<f64> = Mutex::new(0.0);

/// Whether a page-first key the page left unused runs its command. Not for a held key's repeats,
/// not when the page answered too late, and not for a press made before the last such command ran
/// (⌃W pressed twice at a slow page means one folder, not the next one too). `in_field`: a text
/// field of the page has the keys. Chromium has no use for ⌃W there, but someone typing may well
/// mean "delete a word", so nothing is let go of.
pub(crate) fn left_by_page(id: &str, in_field: bool, press: &KeyPress) -> bool {
    let mut last = LEFT_AT.lock().unwrap();
    let runs = !press.repeat
        && press.now - press.pressed <= PAGE_ANSWER_SECS
        && press.pressed > *last
        && !(in_field && id == "folder.let_go");
    if runs {
        *last = press.now;
    }
    if debug() {
        let held = if runs { "" } else { ", not run" };
        eprintln!("[key] page left {id} (field={in_field} repeat={} after {:.2} s){held}", press.repeat, press.now - press.pressed);
    }
    runs
}

/// The app's Quit command, as keys.toml names it.
const QUIT: &str = "app.quit";

/// Asks for Lointain's Quit from any thread, as ⌘Q does (a signal asked the process to end).
pub fn ask_quit() {
    emit(Event::Shortcut(QUIT.into()));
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

// ---- Process start ------------------------------------------------------------------------------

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
    /// its windows stay under the desktop picture (on no display to see), ignore the mouse, and never activate, so
    /// it takes no focus from the people and agents using the Mac. Pages keep drawing.
    pub background: bool,
    /// Chromium offers to save passwords, in every space's jar ([`set_save_passwords`]).
    pub save_passwords: bool,
    /// Space cookie jars to tidy before Chromium starts (`None`: leave every jar folder alone,
    /// as the hidden checks and a run whose session could not be read do).
    pub jars: Option<Jars>,
}

/// The jars a session names, told to Chromium before it starts (see `lointain_core::JarPlan`).
#[derive(Clone, Debug, Default)]
pub struct Jars {
    /// The jars let go on purpose (a deleted space or archive, a space reset onto a new jar), as
    /// `Profile/jars.json` records them: only their folders are removed (0: the original
    /// profile's site logins go, its folder stays). A folder no space names is never removed for
    /// that alone.
    pub dropped: Vec<u64>,
    /// Jars to start as a copy of the original profile's logins and site storage (an upgraded
    /// session), when their folder does not exist yet.
    pub seed: Vec<u64>,
    /// Empty the original profile's site data, passwords and autofill (its space was reset).
    pub wipe_original: bool,
}

/// Tidies the jar folders under `root` as `jars` says, before Chromium starts (see `jars::tidy`):
/// the app calls it itself, so it can record in jars.json that the drops and the wipe are done
/// before Chromium runs. Returns the jars removed and the jars seeded.
pub fn tidy_jars(root: &std::path::Path, jars: &Jars) -> (Vec<u64>, Vec<u64>) {
    jars::tidy(root, &jars.dropped, &jars.seed, jars.wipe_original)
}

static OPTIONS: Mutex<Option<Options>> = Mutex::new(None);
static HIDDEN: AtomicBool = AtomicBool::new(false);
static BACKGROUND: AtomicBool = AtomicBool::new(false);
/// A background run became the active app (it must not: see [`Options::background`]).
static INTRUDED: AtomicBool = AtomicBool::new(false);
/// A background run had a window above the desktop picture, where a person could see it.
static SHOWED: AtomicBool = AtomicBool::new(false);

/// The first thing `main` calls. Loads the CEF framework, and when this process is one of
/// Chromium's helpers (renderer, GPU, …) runs it and exits. Returns in the browser process.
#[cfg(target_os = "macos")]
pub fn boot() -> library_loader::LibraryLoader {
    let loader = library_loader::LibraryLoader::new(&std::env::current_exe().expect("exe"), false);
    assert!(loader.load(), "could not load the Chromium Embedded Framework; run the bundled app (scripts/run.sh)");
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    mac::install_application();
    mac::keep_chrome_windows_out_of_full_screen();
    mac::refuse_to_show_unshown_windows();
    mac::cursor_trace::install();
    loader
}

/// Lointain runs on macOS only: elsewhere the binary builds for the headless tests, which use its
/// CLI and never start Chromium.
#[cfg(not(target_os = "macos"))]
pub fn boot() {
    eprintln!("Lointain runs on macOS only");
    std::process::exit(1);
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
        mac::keep_windows_under_desktop();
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
    if let Some(j) = &options.jars {
        jars::tidy(&options.data_dir, &j.dropped, &j.seed, j.wipe_original);
    }
    // Chrome restores its own windows after an unclean exit, in every profile; Lointain restores
    // tabs itself.
    jars::forget_chrome_sessions(&options.data_dir);
    let settings = Settings {
        no_sandbox: 0,
        external_message_pump: 1,
        root_cache_path: CefString::from(options.data_dir.to_string_lossy().as_ref()),
        cache_path: CefString::from(jars::folder(&options.data_dir, 0).to_string_lossy().as_ref()),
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

// ---- Pumping Chromium's work --------------------------------------------------------------------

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
/// whether it became active or showed a window anyway (`mac::keep_windows_under_desktop` keeps
/// them under the desktop picture), wakes the UI, and about every second makes the browser window
/// deaf to the mouse and last in its level (its page and bar windows go with it).
#[cfg(target_os = "macos")]
fn background_tick() {
    use std::sync::atomic::AtomicU32;
    static BEATS: AtomicU32 = AtomicU32::new(0);
    // Nothing should change the policy `start` set, but if anything does, put it back.
    mac::stay_in_background();
    if mac::app_active() && !INTRUDED.swap(true, Ordering::SeqCst) {
        eprintln!("background: Lointain became the active app");
    }
    if !SHOWED.load(Ordering::SeqCst)
        && let Some(w) = mac::window_over_desktop()
    {
        SHOWED.store(true, Ordering::SeqCst);
        eprintln!("background: a window showed above the desktop: {w}");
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

/// Whether this is a background run (`Options::background`): it must never become the active app.
pub fn is_background() -> bool {
    BACKGROUND.load(Ordering::Relaxed)
}

/// For a background run (`Options::background`), the line its check reads at quit: whether the
/// app ever became the active app, and whether a window ever showed above the desktop picture.
/// `None` otherwise.
pub fn background_line() -> Option<String> {
    BACKGROUND.load(Ordering::SeqCst).then(|| format!("background: took_focus={} showed_window={}", INTRUDED.load(Ordering::SeqCst), SHOWED.load(Ordering::SeqCst)))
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

// ---- Shutdown, colour scheme & readiness --------------------------------------------------------

/// Space jars still writing their cookies to disk at quit (see [`shutdown`]).
static JAR_FLUSHES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

// One space jar's cookies are on disk.
wrap_completion_callback! {
    struct JarFlushed;
    impl CompletionCallback {
        fn on_complete(&self) {
            JAR_FLUSHES.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// Writes the cookies of the original profile and of every open space jar to disk, and waits
/// for it (up to two seconds). Chromium writes cookies in batches (about every 30 s), and the
/// app's process ends right after Rune's quit hook, before [`shutdown`] runs, so nothing else
/// writes them out: a sign-in made in the last half minute before quit was lost (seen live:
/// a Work cookie gone at the next start). Called from the app's quit hook.
pub fn flush_cookies() {
    let jars: Vec<RequestContext> = JARS.with(|j| j.borrow().values().cloned().chain(request_context_get_global_context()).collect());
    for ctx in &jars {
        if let Some(cookies) = ctx.cookie_manager(None) {
            JAR_FLUSHES.fetch_add(1, Ordering::SeqCst);
            let mut done = JarFlushed::new();
            if cookies.flush_store(Some(&mut done)) == 0 {
                JAR_FLUSHES.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while JAR_FLUSHES.load(Ordering::SeqCst) > 0 && std::time::Instant::now() < until {
        do_message_loop_work();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    if std::env::var_os("LOINTAIN_DEBUG").is_some() {
        eprintln!("[jar] cookies written for {} profile(s) at quit, {} left", jars.len(), JAR_FLUSHES.load(Ordering::SeqCst));
    }
}

pub fn shutdown() {
    flush_cookies();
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
    // Closed tabs' pages kept for a running download (`close_tab`) go too: quitting ends the
    // download, as it does for an open tab's.
    for tab in LINGERING.with(|l| l.borrow_mut().drain().map(|(_, t)| t).collect::<Vec<_>>()) {
        destroy_page(tab);
    }
    for _ in 0..30 {
        do_message_loop_work();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // Let the space jars' contexts go before Chromium shuts down, so their profiles close as
    // the original one does (site storage written out).
    JARS.with(|j| j.borrow_mut().clear());
    ORIGINAL_READY.with(|c| c.borrow_mut().take());
    for _ in 0..10 {
        do_message_loop_work();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    cef::shutdown();
    jars::wait_for_trash_cleanup();
}

/// Reads `LOINTAIN_MEM_AUDIT_PLANT` once for the process (comma-separated planted regression
/// modes for `scripts/mem-audit.sh`: `"all"`, `"no_cap"`, `"eager_overlays"`, `"no_engine_flags"`).
pub fn planted_memory_regression(kind: &str) -> bool {
    static PLANT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let v = PLANT.get_or_init(|| {
        let val = std::env::var("LOINTAIN_MEM_AUDIT_PLANT").unwrap_or_default();
        if !val.is_empty() {
            eprintln!("[mem-audit] LOINTAIN_MEM_AUDIT_PLANT={val} active (test-only regression mode)");
        }
        val
    });
    if v.is_empty() {
        return false;
    }
    v.split(',').any(|tok| {
        let t = tok.trim();
        t == "all" || t == kind
    })
}

/// What sends Chromium's web traffic to the checks' own pages on this Mac, from
/// `LOINTAIN_TEST_SITES` ("HTTPS_PORT,HTTP_PORT,KEY", `scripts/test-sites.py`): every address on
/// the usual ports goes to those, and the certificate with that one key is taken as valid. `None`
/// for anything else.
fn test_sites_switches(sites: &str) -> Option<[(&'static str, String); 2]> {
    let mut parts = sites.trim().splitn(3, ',');
    let (https, http) = (parts.next()?.parse::<u16>().ok()?, parts.next()?.parse::<u16>().ok()?);
    let key = parts.next().filter(|k| k.len() == 44 && !k.contains(','))?;
    Some([
        ("host-resolver-rules", format!("MAP *:443 127.0.0.1:{https}, MAP *:80 127.0.0.1:{http}")),
        ("ignore-certificate-errors-spki-list", key.to_string()),
    ])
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
            // The original profile, always. Without it CEF's global context (jar 0) is the profile
            // whose window was in use last (`last_used` in `Local State`), whatever `cache_path`
            // says: after a quit from Work, Personal ran on Work's logins and extensions.
            cl.append_switch_with_value(Some(&CefString::from("profile-directory")), Some(&CefString::from(jars::ORIGINAL)));
            // Memory-footprint tuning (only zero-speed-loss switches; never use --disable-features
            // here because CEF crashes at startup).
            if !planted_memory_regression("no_engine_flags") {
                // Prevents Chromium's built-in component extensions from spawning an idle ~35-55 MiB
                // background `--extension-process` renderer when no user extension needs one.
                cl.append_switch(Some(&CefString::from("disable-component-extensions-with-background-pages")));
                cl.append_switch(Some(&CefString::from("disable-sync")));
                cl.append_switch_with_value(Some(&CefString::from("gpu-program-cache-size-kb")), Some(&CefString::from("2048")));
            }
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
            // Checks only, and never in a released app: it would let whoever sets the environment
            // stand in for any site.
            if cfg!(debug_assertions)
                && let Ok(sites) = std::env::var("LOINTAIN_TEST_SITES")
            {
                match test_sites_switches(&sites) {
                    Some(switches) => {
                        for (name, value) in switches {
                            cl.append_switch_with_value(Some(&CefString::from(name)), Some(&CefString::from(value.as_str())));
                        }
                    }
                    None => eprintln!("lointain: LOINTAIN_TEST_SITES is not HTTPS_PORT,HTTP_PORT,KEY: the real sites are used"),
                }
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
            if let Some(o) = OPTIONS.lock().unwrap().as_ref() {
                SAVE_PASSWORDS.store(o.save_passwords, Ordering::Relaxed);
            }
            // The original profile comes up a moment later: `jar_ready` then sets it up.
            ORIGINAL_READY.with(|c| {
                *c.borrow_mut() = request_context_cef_create_context_shared(request_context_get_global_context().as_mut(), Some(&mut JarReady::new(0)));
            });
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
    let v = match dark {
        Some(true) => ColorVariant::DARK,
        Some(false) => ColorVariant::LIGHT,
        None => ColorVariant::SYSTEM,
    };
    SCHEME.with(|c| c.set(Some(v)));
    if let Some(ctx) = request_context_get_global_context() {
        ctx.set_chrome_color_scheme(v, 0);
    }
    // Each space's jar is a profile of its own, with its own scheme.
    JARS.with(|j| j.borrow().values().for_each(|ctx| ctx.set_chrome_color_scheme(v, 0)));
}

/// Whether Chromium offers to save passwords: given to each jar as its profile comes up.
static SAVE_PASSWORDS: AtomicBool = AtomicBool::new(false);

/// Has Chromium offer to save passwords, or not, in every space's jar. What it saved before stays.
pub fn set_save_passwords(on: bool) {
    SAVE_PASSWORDS.store(on, Ordering::Relaxed);
    let jars: Vec<RequestContext> = JARS.with(|j| j.borrow().values().cloned().collect());
    for ctx in request_context_get_global_context().into_iter().chain(jars) {
        set_bool_pref(&ctx, "credentials_enable_service", on);
    }
}

/// The preferences Lointain decides in jar `jar`'s profile, once it is up.
fn set_up_profile(ctx: &RequestContext, jar: u64) {
    set_bool_pref(ctx, "credentials_enable_service", SAVE_PASSWORDS.load(Ordering::Relaxed));
    // The files in `External Extensions` bring the original profile's extensions to the other
    // jars: its own stay as the person added them. Chromium reads this as the profile opens, so
    // it counts from the next start.
    set_bool_pref(ctx, "extensions.block_external_extensions", jar == 0);
}

fn set_bool_pref(ctx: &RequestContext, name: &str, on: bool) {
    let Some(mut value) = value_create() else { return };
    value.set_bool(on as _);
    // Not `default()`: that is a null string, and CEF turns the whole call down for it.
    let mut why = CefString::from("");
    if ctx.set_preference(Some(&CefString::from(name)), Some(&mut value), Some(&mut why)) == 0 {
        eprintln!("lointain: Chromium did not take {name} = {on}: {why}");
    }
}

thread_local! {
    /// Shares the global context: made only to be told when that is ready ([`JarReady`]).
    static ORIGINAL_READY: RefCell<Option<RequestContext>> = const { RefCell::new(None) };
    /// The last colour scheme asked for, given to each jar as it is made.
    static SCHEME: std::cell::Cell<Option<ColorVariant>> = const { std::cell::Cell::new(None) };
    /// Each space's cookie jar that has a page made, by jar number (never 0: the original
    /// profile is Chromium's global context). Made on first use, kept until the jar is dropped.
    static JARS: RefCell<HashMap<u64, RequestContext>> = RefCell::new(HashMap::new());
    /// Pages asked for in a jar whose profile Chromium is still setting up, by jar: a page made
    /// before its profile is ready never loads its first address. Made when it is
    /// ([`JarReady`]). A jar is listed here from the moment its context is asked for.
    static JAR_WAIT: RefCell<HashMap<u64, Vec<(TabKey, String)>>> = RefCell::new(HashMap::new());
    /// Pages asked for in a jar that is held ([`hold_jar`]), by jar.
    static HELD: RefCell<HashMap<u64, Vec<(TabKey, String)>>> = RefCell::new(HashMap::new());
    /// When each jar in [`JAR_WAIT`] was asked for: a profile not up within [`JAR_READY_WITHIN`]
    /// fails its waiting pages ([`expire_jar_waits`]) instead of leaving them loading for ever.
    static JAR_ASKED: RefCell<HashMap<u64, std::time::Instant>> = RefCell::new(HashMap::new());
    /// Pages were made after their jar's profile came up: [`flush_pending`] says so once.
    static LATE_MADE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// Tells `jar_ready` when a space jar's profile is set up.
wrap_request_context_handler! {
    struct JarReady {
        jar: u64,
    }
    impl RequestContextHandler {
        fn on_request_context_initialized(&self, _ctx: Option<&mut RequestContext>) {
            jar_ready(self.jar);
        }
    }
}

/// How long a space jar's profile may take to come up before its waiting pages fail.
const JAR_READY_WITHIN: std::time::Duration = std::time::Duration::from_secs(15);

/// Fails the pages waiting for a jar whose profile never came up (an unwritable folder, a
/// profile Chromium refuses), as a jar that cannot be made does, and forgets that context so
/// the next page tries afresh. Nothing to do (one check) when no page waits.
fn expire_jar_waits() {
    if JAR_ASKED.with(|a| a.borrow().is_empty()) {
        return;
    }
    let now = std::time::Instant::now();
    let late: Vec<u64> = JAR_ASKED.with(|a| a.borrow().iter().filter(|(_, t)| now.duration_since(**t) > JAR_READY_WITHIN).map(|(j, _)| *j).collect());
    for jar in late {
        JAR_ASKED.with(|a| a.borrow_mut().remove(&jar));
        JARS.with(|j| j.borrow_mut().remove(&jar));
        let waiting = JAR_WAIT.with(|w| w.borrow_mut().remove(&jar)).unwrap_or_default();
        eprintln!("lointain: the cookie jar {jar} did not open in time; its pages were not opened");
        for (key, url) in waiting {
            emit(Event::LoadFailed(key, url));
        }
        drop_waiting_popover(jar);
    }
}

/// Jar `jar`'s profile is ready: makes the pages that waited for it.
fn jar_ready(jar: u64) {
    JAR_ASKED.with(|a| a.borrow_mut().remove(&jar));
    if let Some(ctx) = live_jar_context(jar) {
        set_up_profile(&ctx, jar);
    }
    let waiting = JAR_WAIT.with(|w| w.borrow_mut().remove(&jar)).unwrap_or_default();
    if debug() {
        eprintln!("[jar] ready jar={jar} waiting={}", waiting.len());
    }
    if !waiting.is_empty() {
        LATE_MADE.with(|l| l.set(true));
    }
    for (key, url) in waiting {
        create_tab_in(key, &url, Jar::Space(jar));
    }
    if !is_held(jar) {
        open_waiting_popover(jar);
    }
}

/// Opens the popup that waited for jar `jar`.
fn open_waiting_popover(jar: u64) {
    if let Some(w) = take_waiting_popover(jar) {
        NEXT_TILE.with(|t| t.set(w.tile));
        if !open_popover(PopoverOver::Space(jar), &w.url) {
            emit(Event::PopoverClosed);
        }
    }
}


pub fn ready() -> bool {
    READY.load(Ordering::SeqCst)
}

// ---- Tabs: page windows & the parent window -----------------------------------------------------

/// An AppKit window. Lointain runs on macOS only; this crate also compiles on Linux, where CI runs
/// the headless tests (`.github/workflows/test.yml`): there no such window ever exists.
#[cfg(target_os = "macos")]
pub(crate) type NsWindow = objc2::rc::Retained<objc2_app_kit::NSWindow>;
#[cfg(not(target_os = "macos"))]
#[derive(Clone)]
pub(crate) enum NsWindow {}

/// What CEF hands its handlers of the system's own cursor and key event, typed per system.
#[cfg(target_os = "macos")]
pub(crate) type OsCursor = *mut u8;
#[cfg(not(target_os = "macos"))]
pub(crate) type OsCursor = std::ffi::c_ulong;
#[cfg(target_os = "macos")]
pub(crate) type OsKeyEvent<'a> = *mut u8;
#[cfg(not(target_os = "macos"))]
pub(crate) type OsKeyEvent<'a> = Option<&'a mut sys::XEvent>;

struct TabWin {
    view: BrowserView,
    #[allow(dead_code)]
    window: Window,
    ns: Option<NsWindow>,
    visible: bool,
    shared_key: SharedKey,
}

thread_local! {
    static TABS: RefCell<HashMap<TabKey, TabWin>> = RefCell::new(HashMap::new());
    static PENDING: RefCell<Vec<(TabKey, String, Jar)>> = const { RefCell::new(Vec::new()) };
    /// Currently pinned tab keys (`Placement::Pinned`) reported by the app via `Host::PinnedTabs`.
    static PINNED_TABS: RefCell<std::collections::HashSet<TabKey>> = RefCell::new(std::collections::HashSet::new());
    /// Active preview tab key attached per host Rune window number (for cleanup/hiding).
    static PREVIEW_HOST_TAB: RefCell<HashMap<u32, TabKey>> = RefCell::new(HashMap::new());
    /// The private session's request context: an in-memory profile (no cache path), made with
    /// the first private tab and let go by [`end_private`].
    static PRIVATE: RefCell<Option<RequestContext>> = const { RefCell::new(None) };
    static PARENT: RefCell<Option<NsWindow>> = const { RefCell::new(None) };
    static CREATED: RefCell<Option<(TabKey, Window)>> = const { RefCell::new(None) };
}

/// Corner radius applied to page windows.
static RADIUS: Mutex<f64> = Mutex::new(10.0);

pub fn set_corner_radius(r: f64) {
    if std::mem::replace(&mut *RADIUS.lock().unwrap(), r) == r {
        return;
    }
    #[cfg(target_os = "macos")]
    TABS.with(|t| {
        let fs_key = fullscreen_tab();
        for (&k, tab) in t.borrow().iter() {
            if let Some(ns) = &tab.ns {
                mac::set_radius(ns, if fs_key == Some(k) { 0.0 } else { r });
            }
        }
    });
}

#[cfg(not(target_os = "macos"))]
fn parent() -> Option<NsWindow> {
    None
}

#[cfg(target_os = "macos")]
fn parent() -> Option<NsWindow> {
    // Fast path: already cached (or currently mutably borrowed re-entrantly -> None).
    match PARENT.with(|p| p.try_borrow().ok().map(|p| p.clone())) {
        Some(Some(win)) => return Some(win),
        None => return None,
        Some(None) => {}
    }
    // Discover the browser window without holding `PARENT`, `TABS`, or `NOT_PARENT` across AppKit
    // calls. If `TABS` is mutably borrowed right now (e.g. a re-entrant AppKit hook during tab
    // creation), return `None` without caching so we never mistake a tab window for the parent.
    let mut ours: Vec<_> = match TABS.with(|t| {
        t.try_borrow()
            .ok()
            .map(|t| t.values().filter_map(|w| w.ns.as_ref().map(|n| mac::ptr(n))).collect())
    }) {
        Some(v) => v,
        None => return None,
    };
    let excluded: Vec<isize> = NOT_PARENT.lock().unwrap().clone();
    for n in excluded {
        if let Some(w) = mac::window_numbered(n) {
            ours.push(mac::ptr(&w));
        }
    }
    let found = mac::main_window(&ours);
    if let Some(ref w) = found {
        let _old = PARENT.with(|p| p.try_borrow_mut().ok().and_then(|mut slot| slot.replace(w.clone())));
        mac::observe_parent_display(w);
        SMALL_WINDOW_BUTTONS.store(mac::full_screen_strip::small_buttons(w), Ordering::Relaxed);
    }
    found
}

static SMALL_WINDOW_BUTTONS: AtomicBool = AtomicBool::new(false);

/// Whether this Mac draws a window's three buttons in the size from before macOS 26.
pub fn small_window_buttons() -> bool {
    SMALL_WINDOW_BUTTONS.load(Ordering::Relaxed)
}

/// Uses `window` (the Rune window) as the parent of every tab window.
pub fn set_parent_from_key_window() {
    let _old = PARENT.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.take()));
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
    static BAR_OVERLAY_WINDOW: std::cell::Cell<Option<isize>> = const { std::cell::Cell::new(None) };
    static BAR_CARD_RECT: std::cell::Cell<Option<[f64; 4]>> = const { std::cell::Cell::new(None) };
    static PEEK_REGION: std::cell::Cell<pointer::PeekRegion> = const { std::cell::Cell::new(pointer::PeekRegion::Outside) };
    static LAST_LINK_STATUS: RefCell<HashMap<TabKey, String>> = RefCell::new(HashMap::new());
    static STATUS_DODGE_ZONE: std::cell::Cell<Option<(TabKey, [f64; 4])>> = const { std::cell::Cell::new(None) };
    static STATUS_DODGING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// ---- Status dodge, peek & nav-history zones -----------------------------------------------------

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

pub(crate) fn bar_overlay_window() -> Option<isize> {
    BAR_OVERLAY_WINDOW.with(|w| w.get())
}

pub(crate) fn bar_card_rect() -> Option<[f64; 4]> {
    BAR_CARD_RECT.with(|r| r.get())
}

pub fn set_bar_card_rect(rect: Option<[f64; 4]>) {
    BAR_CARD_RECT.with(|r| r.set(rect));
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

pub(crate) fn parent_window() -> Option<NsWindow> {
    #[cfg(target_os = "macos")]
    return parent();
    #[cfg(not(target_os = "macos"))]
    None
}

// ---- Creating, private & pinned tabs ------------------------------------------------------------

/// Which cookie jar a page is made in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Jar {
    /// A normal space's jar: 0 is the original profile (Chromium's global context), any other
    /// number a profile of its own under the profile folder.
    Space(u64),
    /// The private session's in-memory jar.
    Private,
}

/// Opens a tab window for `key`, hidden until [`show`]. Queued until Chromium is ready.
pub fn create_tab(key: TabKey, url: &str) {
    create_tab_in(key, url, Jar::Space(0))
}

/// [`create_tab`] in a space's own cookie jar (`jar`; 0 is the original profile).
pub fn create_tab_in_jar(key: TabKey, url: &str, jar: u64) {
    create_tab_in(key, url, Jar::Space(jar))
}

/// [`create_tab`] in the private session's own in-memory profile (made on first use).
pub fn create_private_tab(key: TabKey, url: &str) {
    create_tab_in(key, url, Jar::Private)
}

/// The persistent request context of space jar `jar` (not 0), made on first use with its own
/// folder under the profile root (`Jar-N`, a sibling of `Default`: CEF wants a profile's cache
/// path inside the root cache path).
fn jar_context(jar: u64) -> Option<RequestContext> {
    if let Some(c) = JARS.with(|j| j.borrow().get(&jar).cloned()) {
        return Some(c);
    }
    let root = OPTIONS.lock().unwrap().as_ref().map(|o| o.data_dir.clone())?;
    let path = jars::folder(&root, jar);
    let settings = RequestContextSettings { cache_path: CefString::from(path.to_string_lossy().as_ref()), persist_session_cookies: 1, ..Default::default() };
    // Waiting from now: Chromium may say the profile is ready before this returns.
    JAR_WAIT.with(|w| w.borrow_mut().insert(jar, vec![]));
    JAR_ASKED.with(|a| a.borrow_mut().insert(jar, std::time::Instant::now()));
    let mut handler = JarReady::new(jar);
    let Some(ctx) = request_context_create_context(Some(&settings), Some(&mut handler)) else {
        JAR_WAIT.with(|w| w.borrow_mut().remove(&jar));
        JAR_ASKED.with(|a| a.borrow_mut().remove(&jar));
        return None;
    };
    if let Some(v) = SCHEME.with(|c| c.get()) {
        ctx.set_chrome_color_scheme(v, 0);
    }
    if debug() {
        eprintln!("[jar] new context jar={jar} path={}", path.display());
    }
    JARS.with(|j| j.borrow_mut().insert(jar, ctx.clone()));
    Some(ctx)
}

/// Keeps pages out of jar `jar` until [`release_jar`]: its extensions are about to change, and
/// must not see a page before. Its profile opens, and the hidden helpers' pages are made.
pub fn hold_jar(jar: u64) {
    HELD.with(|h| {
        h.borrow_mut().entry(jar).or_default();
    });
}

/// Makes the pages that waited, and the popup.
pub fn release_jar(jar: u64) {
    let pages = HELD.with(|h| h.borrow_mut().remove(&jar)).unwrap_or_default();
    if !pages.is_empty() {
        LATE_MADE.with(|l| l.set(true));
    }
    for (key, url) in pages {
        create_tab_in(key, &url, Jar::Space(jar));
    }
    open_waiting_popover(jar);
}

fn is_held(jar: u64) -> bool {
    HELD.with(|h| h.borrow().contains_key(&jar))
}

/// Lets jar `jar` go: its cookies are deleted now (Chromium keeps its folder open, so the
/// folder goes at the next start, when the session no longer names it). Jar 0, the original
/// profile, loses its cookies and stays.
pub fn drop_jar(jar: u64) {
    HELD.with(|h| h.borrow_mut().remove(&jar));
    PENDING.with(|p| p.borrow_mut().retain(|(_, _, j)| *j != Jar::Space(jar)));
    JAR_WAIT.with(|w| w.borrow_mut().remove(&jar));
    JAR_ASKED.with(|a| a.borrow_mut().remove(&jar));
    drop_waiting_popover(jar);
    let ctx = if jar == 0 { request_context_get_global_context() } else { JARS.with(|j| j.borrow_mut().remove(&jar)) };
    if let Some(ctx) = ctx
        && let Some(cookies) = ctx.cookie_manager(None)
    {
        cookies.delete_cookies(None, None, None);
    }
    if debug() {
        eprintln!("[jar] dropped jar={jar}");
    }
}

/// Jar `jar`'s request context when its profile is open this session (jar 0, the original
/// profile, always is); `None` for a jar no page has opened yet.
pub(crate) fn live_jar_context(jar: u64) -> Option<RequestContext> {
    if jar == 0 { request_context_get_global_context() } else { JARS.with(|j| j.borrow().get(&jar).cloned()) }
}

/// The space jar `tab`'s page lives in, when it is one of its own (not the original profile,
/// not the private session's).
fn space_jar_of(tab: TabKey) -> Option<(u64, RequestContext)> {
    let ctx = TABS.with(|t| t.borrow().get(&tab).and_then(|w| w.view.browser()).and_then(|b| b.host()).and_then(|h| h.request_context()))?;
    let mine = |c: &mut RequestContext| ctx.is_same(Some(c)) != 0 || ctx.is_sharing_with(Some(c)) != 0;
    JARS.with(|j| j.borrow_mut().iter_mut().find_map(|(n, c)| mine(c).then(|| (*n, c.clone()))))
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

static PRIVATE_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

thread_local! {
    /// Settled `(is_private, scope_id)` per CEF browser identifier, recorded once when a browser
    /// is created (or first starts a download) so ending private browsing while a download is
    /// still running NEVER reclassifies subsequent `on_download_updated` events as normal.
    static BROWSER_DOWNLOAD_SCOPES: RefCell<HashMap<i32, (bool, u64)>> = RefCell::new(HashMap::new());
}

/// Identifies which Chromium `RequestContext` owns `browser`, as `(is_private, scope_id)`.
fn compute_download_scope(browser: &mut Browser) -> (bool, u64) {
    if in_private(browser) {
        return (true, PRIVATE_GEN.load(std::sync::atomic::Ordering::Acquire));
    }
    let Some(ctx) = browser.host().and_then(|h| h.request_context()) else {
        return (false, 0);
    };
    JARS.with(|j| {
        for (&jar, jctx) in j.borrow_mut().iter_mut() {
            if ctx.is_same(Some(jctx)) != 0 || ctx.is_sharing_with(Some(jctx)) != 0 {
                return (false, jar);
            }
        }
        (false, 0)
    })
}

/// Settles and caches the `(is_private, scope_id)` for `browser`'s identifier once, returning the
/// settled scope on every subsequent download callback even after `end_private()` drops `PRIVATE`.
pub(crate) fn settled_download_scope(browser: &mut Browser) -> (bool, u64) {
    let bid = browser.identifier();
    if let Some(scope) = BROWSER_DOWNLOAD_SCOPES.with(|m| m.borrow().get(&bid).copied()) {
        return scope;
    }
    let scope = compute_download_scope(browser);
    BROWSER_DOWNLOAD_SCOPES.with(|m| m.borrow_mut().insert(bid, scope));
    scope
}

/// Drops the cached download scope when CEF closes a browser.
pub(crate) fn forget_download_scope(browser_id: i32) {
    BROWSER_DOWNLOAD_SCOPES.with(|m| m.borrow_mut().remove(&browser_id));
}

/// Lets the private session's context go (its tabs are closed first), so the next private tab
/// gets a fresh, empty one. Its popup windows close too.
pub fn end_private() {
    PRIVATE_GEN.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    for b in PRIVATE_POPUPS.with(|p| std::mem::take(&mut *p.borrow_mut())) {
        if let Some(h) = b.host() {
            h.close_browser(1);
        }
    }
    let had = PRIVATE.with(|p| p.borrow_mut().take()).is_some();
    PENDING.with(|p| p.borrow_mut().retain(|(_, _, jar)| *jar != Jar::Private));
    if debug() {
        eprintln!("[private] ended (had a context: {had})");
    }
}

fn create_tab_in(key: TabKey, url: &str, jar: Jar) {
    if std::env::var_os("LOINTAIN_DEBUG").is_some() {
        eprintln!("[create_tab] key={key:?} ready={} jar={jar:?} url={url}", ready());
    }
    if !ready() {
        PENDING.with(|p| p.borrow_mut().push((key, url.into(), jar)));
        return;
    }
    let sk = shared_key(key);
    let mut client = LointainClient::new(sk.clone());
    let mut delegate = LointainBrowserViewDelegate::new(key);
    let settings = BrowserSettings { background_color: 0xFF_FF_FF_FF, ..Default::default() };
    let mut ctx = match jar {
        // The original profile, named: with no context, Chrome's runtime makes the page in the
        // profile it used last, which after a page in a space's jar is that jar (seen live: a
        // Personal page read and wrote Work's cookies). Never leave it to Chromium.
        Jar::Space(0) => request_context_get_global_context(),
        Jar::Private => match private_context() {
            Some(c) => Some(c),
            // Never fall back to the normal profile: a private page there would keep its cookies.
            None => {
                eprintln!("lointain: could not make a private profile; the private tab was not opened");
                // The app marks the tab as not loaded and says so.
                emit(Event::LoadFailed(key, url.to_string()));
                return;
            }
        },
        Jar::Space(n) => match jar_context(n) {
            // Its profile is still being set up: the page is made when it is ready.
            Some(_) if JAR_WAIT.with(|w| w.borrow().contains_key(&n)) => {
                JAR_WAIT.with(|w| w.borrow_mut().get_mut(&n).expect("checked").push((key, url.to_string())));
                return;
            }
            Some(_) if is_held(n) && !is_hidden_helper(key) => {
                HELD.with(|h| h.borrow_mut().entry(n).or_default().push((key, url.to_string())));
                return;
            }
            Some(c) => Some(c),
            // Never fall back to another jar: the page would read another space's logins.
            None => {
                eprintln!("lointain: could not open the cookie jar {n}; the tab was not opened");
                emit(Event::LoadFailed(key, url.to_string()));
                return;
            }
        },
    };
    let Some(view) = browser_view_create(Some(&mut client), Some(&CefString::from(url)), Some(&settings), None, ctx.as_mut(), Some(&mut delegate)) else {
        return;
    };
    loading::begin(key, &view);
    let mut wdel = LointainWindowDelegate::new(key, RefCell::new(Some(view.clone())));
    let Some(window) = window_create_top_level(Some(&mut wdel)) else { return };
    #[cfg(target_os = "macos")]
    let ns = {
        let ns = mac::window_of_view(window.window_handle() as *mut c_void);
        if HIDDEN.load(Ordering::SeqCst) || is_hidden_helper(key) {
            // Hidden (trace check / headless CLI, or the extension manager's and history sweeper's pages): no parent window, never shown, but sized to a
            // real desktop viewport off-screen so layout, rects, and screenshots work properly.
            window.set_bounds(Some(&Rect { x: -30000, y: 0, width: 1280, height: 800 }));
            if let Some(n) = ns.as_ref() {
                mac::set_visible(n, false);
            }
        } else if !is_preview_key(key)
            && let (Some(p), Some(n)) = (parent(), ns.as_ref())
        {
            mac::adopt_page(&p, n, *RADIUS.lock().unwrap());
            mac::set_visible(n, false);
        } else if let Some(n) = ns.as_ref() {
            mac::set_visible(n, false);
        }
        ns
    };
    #[cfg(not(target_os = "macos"))]
    let ns = None;
    // An extension's shadow tab lives in the anchor's profile: only a page in that jar takes
    // it over.
    if let Jar::Space(n) = jar
        && let Some((shadow, initial_url)) = take_pending_shadow(url, n)
    {
        let sid = shadow.identifier();
        SHADOW_BY_TAB.with(|m| m.borrow_mut().insert(key, (shadow, initial_url)));
        TAB_BY_SHADOW.with(|m| m.borrow_mut().insert(sid, key));
        if debug() {
            eprintln!("[shadow] bound Lointain tab {key} <-> shadow browser id={sid}");
        }
    }
    TABS.with(|t| t.borrow_mut().insert(key, TabWin { view, window, ns, visible: false, shared_key: sk }));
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

/// Gives a live page (`from`) another key (`to`) without reloading, keeping its WebContents,
/// scroll position, DOM state, and navigation history intact: a preview made a real tab, a closed
/// tab's page brought back by Undo. The page is off screen after it, until the next [`show`].
pub fn promote_tab(from: TabKey, to: TabKey) {
    // If the preview was still queued before Chromium became ready, rename the pending entry.
    PENDING.with(|p| {
        for (k, _, _) in p.borrow_mut().iter_mut() {
            if *k == from {
                *k = to;
            }
        }
    });
    for waits in [&JAR_WAIT, &HELD] {
        waits.with(|w| w.borrow_mut().values_mut().flatten().filter(|(k, _)| *k == from).for_each(|(k, _)| *k = to));
    }
    PREVIEW_HOST_TAB.with(|m| {
        m.borrow_mut().retain(|_, k| *k != from);
    });
    // A question asked under the old key would be answered with it.
    forget_busy_questions(from);
    rekey_run_tab(from, to);
    if is_held_key(from) {
        set_frozen(from, false);
        eval(from, LET_PRINT);
    }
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
    fn rekey<V>(map: &mut HashMap<TabKey, V>, from: TabKey, to: TabKey) {
        if let Some(v) = map.remove(&from) {
            map.insert(to, v);
        }
    }
    TAB_ZOOM.with(|z| rekey(&mut z.borrow_mut(), from, to));
    PENDING_MUTE.with(|m| rekey(&mut m.borrow_mut(), from, to));
    AUDIO_CDP_REG.with(|r| rekey(&mut r.borrow_mut(), from, to));
    LAST_LINK_STATUS.with(|m| rekey(&mut m.borrow_mut(), from, to));
    {
        let mut errs = LAST_LOAD_ERROR.lock().unwrap();
        if let Some(err) = errs.remove(&from) {
            errs.insert(to, err);
        }
    }
    {
        let mut left = LEFT_TABS.lock().unwrap();
        if let Some(acted) = left.remove(&from) {
            left.insert(to, acted);
        }
    }
    rekey_site_cdp(from, to);
    rekey_tab_audio(from, to);
    loading::rekey(from, to);
    // The hidden tab an extension sees for this page, and the page's running downloads.
    SHADOW_BY_TAB.with(|m| rekey(&mut m.borrow_mut(), from, to));
    TAB_BY_SHADOW.with(|m| m.borrow_mut().values_mut().filter(|k| **k == from).for_each(|k| *k = to));
    DOWNLOAD_TABS.lock().unwrap().values_mut().filter(|k| **k == from).for_each(|k| *k = to);
    if let Ok(mut media) = MEDIA_ACCESS.lock()
        && media.remove(&from)
    {
        media.insert(to);
    }
}

/// Creates the tabs that were asked for before Chromium was ready. True when it made any, or
/// when a space jar's profile came up and made the pages that waited for it ([`jar_ready`]),
/// so the caller places them again (the app's show for them came while they did not exist).
pub fn flush_pending() -> bool {
    if !ready() {
        return false;
    }
    expire_jar_waits();
    let late = LATE_MADE.with(|l| l.replace(false));
    let pending = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
    let made = late || !pending.is_empty();
    for (k, u, jar) in pending {
        create_tab_in(k, &u, jar);
    }
    made
}

// ---- Page windows, switcher & popover flags -----------------------------------------------------

/// The page windows on screen: the shown tab, and its partner in a split.
#[cfg(target_os = "macos")]
pub(crate) fn pages_on_screen() -> Vec<NsWindow> {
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

/// Tells the app when ⌘ alone goes down or up.
#[cfg(target_os = "macos")]
pub(crate) fn emit_command(held: bool) {
    emit(Event::CommandHeld { held });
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

/// True when `window_number` belongs to any Lointain tab `CefNSWindow` (visible or not, excluding
/// standalone `POPUP` windows). Used by macOS fullscreen guards so tab windows never start a
/// native macOS Full Screen Space transition on their own.
#[cfg(target_os = "macos")]
pub(crate) fn is_tab_window(window_number: isize) -> bool {
    TABS.with(|t| {
        t.try_borrow()
            .map(|t| {
                t.iter().any(|(&k, w)| {
                    k != POPUP && w.ns.as_ref().is_some_and(|ns| ns.windowNumber() == window_number)
                })
            })
            .unwrap_or(false)
    })
}

#[cfg(target_os = "macos")]
pub(crate) fn page_window_by_number(window_number: isize) -> Option<NsWindow> {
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

// ---- Zoom levels --------------------------------------------------------------------------------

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
    if key == POPOVER || key == POPUP || key == STRAY || is_silenced_key(key) {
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

// ---- Showing & closing tabs ---------------------------------------------------------------------

pub fn has_tab(key: TabKey) -> bool {
    TABS.with(|t| t.borrow().contains_key(&key))
}

/// `key`'s page is no longer the one on screen (nor its split partner, nor the one a site made
/// full screen). True when it was full screen.
fn leave_page_slot(key: TabKey) -> bool {
    let fullscreen = HTML_FULLSCREEN.with(|f| f.get()).filter(|fs| fs.key == key);
    if let Some(_fs) = fullscreen {
        HTML_FULLSCREEN.with(|f| f.set(None));
        #[cfg(target_os = "macos")]
        if !_fs.parent_was_fullscreen {
            mac::set_fullscreen_chrome_hidden(false);
        }
    }
    if let Some((Some(k), rect)) = SHOWN.with(|s| s.get())
        && k == key
    {
        SHOWN.with(|s| s.set(Some((None, rect))));
    }
    if SHOWN_PARTNER.with(|s| s.get().is_some_and(|(k, _)| k == key)) {
        SHOWN_PARTNER.with(|s| s.set(None));
    }
    sync_has_shown_page();
    fullscreen.is_some()
}

/// `window.print()` in a page kept out of sight does nothing: Chromium has no say in it to give,
/// and its print window would stop the page and come up once the page is shown again. The rest of
/// what a page can ask the person for is refused by the handlers (`HeldPermissions` and beside it).
const HUSH_PRINT: &str = "(() => { const k = Symbol.for('lointain.print'); if (!window[k]) { window[k] = window.print; window.print = () => {}; } })()";
/// Gives a page shown again its `window.print` back.
const LET_PRINT: &str = "(() => { const k = Symbol.for('lointain.print'); if (window[k]) { window.print = window[k]; delete window[k]; } })()";

/// Answers [`seam::Command::HoldTab`]: the person closed tab `key`, and may want it back.
/// Its live page moves off the tab's key to `hold` (the tab's key may get a new page at once),
/// out of sight and silent, and is asked whether it holds anything worth keeping ([`ask_busy`]).
/// The app then lets it go ([`close_tab`] on `hold`) or gives it back ([`promote_tab`]).
pub fn hold_tab(key: TabKey, hold: TabKey, req: u64) {
    if !has_tab(key) {
        close_tab(key);
        emit(Event::Busy { tab: hold, req, busy: false });
        return;
    }
    let was_fullscreen = leave_page_slot(key);
    cancel_page_menu_for_tab(key);
    #[cfg(target_os = "macos")]
    if let Some(ns) = TABS.with(|t| t.borrow().get(&key).and_then(|w| w.ns.clone())) {
        // Outside the `TABS` borrow, as in `show`.
        mac::flush_page_modifiers_on_window(&ns);
        TABS.with(|t| {
            let t = t.borrow();
            let Some(tab) = t.get(&key) else { return };
            let b = tab.window.bounds();
            tab.window.set_bounds(Some(&Rect { x: -30000, ..b }));
        });
        if was_fullscreen {
            mac::set_radius(&ns, *RADIUS.lock().unwrap());
        }
    }
    with_browser(key, |b| {
        if let Some(h) = b.host() {
            if was_fullscreen {
                h.exit_fullscreen(1);
            }
            h.was_hidden(1);
        }
    });
    purge_queued_events(key);
    promote_tab(key, hold);
    set_audio_muted(hold, true);
    eval(hold, HUSH_PRINT);
    if debug() {
        eprintln!("[hold] tab {key} closed: its page waits as {hold}");
    }
    ask_busy(hold, req);
}

pub fn close_tab(key: TabKey) {
    loading::closed(key);
    // A page still waiting for Chromium or its jar's profile is never made.
    PENDING.with(|p| p.borrow_mut().retain(|(k, _, _)| *k != key));
    for waits in [&JAR_WAIT, &HELD] {
        waits.with(|w| w.borrow_mut().values_mut().for_each(|v| v.retain(|(k, _)| *k != key)));
    }
    PREVIEW_HOST_TAB.with(|m| m.borrow_mut().retain(|_, k| *k != key));
    LAST_LINK_STATUS.with(|m| m.borrow_mut().remove(&key));
    HELD_RUN_TABS.lock().unwrap().remove(&key);
    if let Some((shadow, _)) = SHADOW_BY_TAB.with(|m| m.borrow_mut().remove(&key)) {
        TAB_BY_SHADOW.with(|m| m.borrow_mut().remove(&shadow.identifier()));
        if let Some(h) = shadow.host() {
            h.close_browser(1);
        }
    }
    let tab = TABS.with(|t| t.borrow_mut().remove(&key));
    leave_page_slot(key);
    // The page is gone: a later page under the same key (a tab woken from sleep) starts clean.
    MEDIA_ACCESS.lock().unwrap().remove(&key);
    forget_site_cdp_for_tab(key);
    clear_tab_audio(key, false);
    clear_load_error(key);
    PENDING_MUTE.with(|m| m.borrow_mut().remove(&key));
    AUDIO_CDP_REG.with(|r| r.borrow_mut().remove(&key));
    TAB_ZOOM.with(|z| z.borrow_mut().remove(&key));
    cancel_page_menu_for_tab(key);
    // Drop events already queued for this page so they can never land on a reopened tab reusing
    // the same key. Internal singletons (`is_hidden_helper`) still report their own `Closed`.
    if !is_hidden_helper(key) {
        purge_queued_events(key);
    }
    if let Some(tab) = tab {
        #[cfg(target_os = "macos")]
        if let Some(ns) = &tab.ns {
            mac::drop_page_modifiers_for_window(ns.windowNumber());
            mac::set_visible(ns, false);
            mac::close(ns);
        }
        // A download belongs to the page that started it: closing that page now would stop the
        // download (it froze, said "Going" forever and kept no file). The page stays, hidden and
        // out of every list, until its last download ends (`let_lingering_page_go`), as in Chrome
        // a download outlives its tab.
        // The kept page takes a key of its own, from a range no tab uses: the tab's key may
        // get a new page at once (a move to another Space's jar makes one under the same key),
        // whose own close must not overwrite this one, and the kept page's title, address and
        // sound must not land on that tab's row. Its running downloads follow it to the new key.
        if DOWNLOAD_TABS.lock().unwrap().values().any(|k| *k == key) {
            let kept = NEXT_LINGERING.fetch_add(1, Ordering::Relaxed);
            tab.shared_key.store(kept, Ordering::Relaxed);
            DOWNLOAD_TABS.lock().unwrap().values_mut().filter(|k| **k == key).for_each(|k| *k = kept);
            if let Some(h) = tab.view.browser().and_then(|b| b.host()) {
                h.set_audio_muted(1);
            }
            if debug() {
                eprintln!("[download] tab {key} closed while downloading: its page stays (as {kept}) until the download ends");
            }
            LINGERING.with(|l| l.borrow_mut().insert(kept, tab));
            return;
        }
        // Detach the closing browser from `key` before destroying it so no late CEF callback or
        // `on_before_close` cleanup can touch a new page reusing `key` or emit a stale `Closed`.
        // Hidden helpers keep their key because their drivers wait for `Event::Closed`.
        if !is_hidden_helper(key) {
            tab.shared_key.store(CLOSING, Ordering::Relaxed);
        }
        destroy_page(tab);
    }
}

static NEXT_LINGERING: AtomicU64 = AtomicU64::new(LINGERING_BASE);

thread_local! {
    /// Pages of closed tabs kept until their downloads end (see `close_tab`), by their own key.
    static LINGERING: RefCell<HashMap<TabKey, TabWin>> = RefCell::new(HashMap::new());
}

fn destroy_page(tab: TabWin) {
    if let Some(b) = tab.view.browser()
        && let Some(h) = b.host()
    {
        h.close_browser(1);
    }
    tab.window.close();
}

thread_local! {
    static LINGERING_DUE: RefCell<Vec<TabKey>> = const { RefCell::new(Vec::new()) };
}

/// `let_lingering_page_go` on the next turn of the main loop: never from inside the download
/// callback of the very page it may close.
pub(crate) fn let_lingering_page_go_later(key: TabKey) {
    if !LINGERING.with(|l| l.borrow().contains_key(&key)) {
        return;
    }
    LINGERING_DUE.with(|d| d.borrow_mut().push(key));
    extern "C" fn due(_: *mut c_void) {
        for key in LINGERING_DUE.with(|d| std::mem::take(&mut *d.borrow_mut())) {
            let_lingering_page_go(key);
        }
    }
    #[cfg(target_os = "macos")]
    mac::on_main_after(0, due);
    #[cfg(not(target_os = "macos"))]
    due(std::ptr::null_mut());
}

/// A download of `key`'s page ended: a closed tab's page kept for its downloads goes once none runs.
pub(crate) fn let_lingering_page_go(key: TabKey) {
    if DOWNLOAD_TABS.lock().unwrap().values().any(|k| *k == key) {
        return;
    }
    if let Some(tab) = LINGERING.with(|l| l.borrow_mut().remove(&key)) {
        if debug() {
            eprintln!("[download] kept page {key}'s last download ended: it goes");
        }
        destroy_page(tab);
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
        if POP.with(|pop| pop.borrow().as_ref().is_some_and(|pop| !pop.over.fits(key))) {
            close_popover();
        }
        // A native recovery card still occupies the page slot while CEF is parked offscreen.
        SHOWN.with(|s| s.set(Some((key, rect))));
        SHOWN_PARTNER.with(|s| s.set(partner));
        sync_has_shown_page();
        if let Some(fs) = HTML_FULLSCREEN.with(|f| f.get()) {
            if key == Some(fs.key) {
                place_html_fullscreen(&p, fs);
                return;
            }
            // Switched away from the fullscreen tab (another tab, empty space, or welcome):
            // exit HTML5 fullscreen cleanly before showing the new tab.
            let _ = HTML_FULLSCREEN.with(|f| f.take());
            if !fs.parent_was_fullscreen {
                mac::set_fullscreen_chrome_hidden(false);
            }
            with_browser(fs.key, |b| {
                if let Some(h) = b.host() {
                    h.exit_fullscreen(1);
                }
            });
            TABS.with(|t| {
                if let Some(tab) = t.borrow().get(&fs.key)
                    && let Some(ns) = tab.ns.as_ref()
                {
                    mac::set_radius(ns, *RADIUS.lock().unwrap());
                }
            });
        }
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
        let mut frame_syncs: Vec<(NsWindow, [f64; 4])> = Vec::new();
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
                // AppKit's word over the flag: a page on screen that should not be, put there
                // behind the flag's back, goes. (Only that way: a shown page whose browser
                // window is minimised is not on screen either, and must not be ordered in.)
                if !want && !tab.visible && mac::on_screen(&ns) {
                    if debug() {
                        eprintln!("[show] tab {k} was on screen though hidden: hidden again");
                    }
                    tab.visible = true;
                }
                // Hidden tabs stay ordered out; the shown one is a child of the browser window.
                if want && ns.parentWindow().is_none() {
                    mac::adopt_page(&p, &ns, *RADIUS.lock().unwrap());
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
                    frame_syncs.push((ns.clone(), [x, y, w, h]));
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
        for (ns, rect) in frame_syncs {
            mac::sync_frame_top_left(&ns, rect);
        }
        if key.is_none() || !TABS.with(|t| t.borrow().values().any(|w| w.visible)) {
            mac::page_left_screen(&p);
        }
        for k in key.into_iter().chain(partner.map(|(t, _)| t)) {
            with_browser(k, |b| sync_tab_zoom(k, b));
        }
        place_popover();
    }
}

// ---- The extension popup panel ------------------------------------------------------------------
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
    ns: Option<NsWindow>,
    over: PopoverOver,
    size: (i32, i32),
    tile: Option<PopoverTile>,
    opening: Option<PopOpening>,
    url: String,
}

/// How far a panel that is not fully shown yet has come.
#[derive(Clone, Copy)]
enum PopOpening {
    /// Unseen while its page loads and finds its size: Chromium reports a full 800x600, then a sliver
    /// or 25x25, before the real one, and each would flash by.
    Waiting { since: std::time::Instant, changed: std::time::Instant, loaded: bool },
    /// Coming in, since then.
    Showing(std::time::Instant),
}

struct PopWaits {
    jar: u64,
    url: String,
    tile: Option<PopoverTile>,
}

struct AnchorWin {
    browser: Browser,
    ns: Option<NsWindow>,
}

thread_local! {
    static POP: RefCell<Option<Pop>> = const { RefCell::new(None) };
    /// A popup that waits for its Space's profile to be set up (`jar_ready` opens it).
    static POP_WAITS: RefCell<Option<PopWaits>> = const { RefCell::new(None) };
    static NEXT_TILE: std::cell::Cell<Option<PopoverTile>> = const { std::cell::Cell::new(None) };
    static ANCHOR_WIN: RefCell<Option<AnchorWin>> = const { RefCell::new(None) };
    static ANCHOR_PENDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The jar the anchor window is (or is being) made in: 0 for the original profile.
    static ANCHOR_JAR: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Extension-created tabs inside hidden `ANCHOR` waiting to be bound to a Lointain tab.
    static PENDING_SHADOWS: RefCell<std::collections::VecDeque<(String, Browser, u64)>> = const { RefCell::new(std::collections::VecDeque::new()) };
    /// Shadow browsers already handed off to Lointain via `Event::OpenTab`.
    static ADOPTED_SHADOWS: RefCell<std::collections::HashSet<i32>> = RefCell::new(std::collections::HashSet::new());
    /// Lointain `TabKey` -> `(hidden shadow Browser, last mirrored URL)`.
    static SHADOW_BY_TAB: RefCell<HashMap<TabKey, (Browser, String)>> = RefCell::new(HashMap::new());
    /// Shadow `browser.identifier()` -> Lointain `TabKey`.
    static TAB_BY_SHADOW: RefCell<HashMap<i32, TabKey>> = RefCell::new(HashMap::new());
    /// The tab on screen and its rect (content points), from the last [`show`].
    static SHOWN: std::cell::Cell<Option<(Option<TabKey>, [f64; 4])>> = const { std::cell::Cell::new(None) };
    /// The split partner on screen and its rect, from the last [`show`].
    static SHOWN_PARTNER: std::cell::Cell<Option<(TabKey, [f64; 4])>> = const { std::cell::Cell::new(None) };
    /// Active HTML5 fullscreen tab (e.g. a YouTube video), managed in-place so the tab's
    /// `CefNSWindow` never triggers a conflicting native macOS Space transition.
    static HTML_FULLSCREEN: std::cell::Cell<Option<HtmlFullscreen>> = const { std::cell::Cell::new(None) };
    /// Visible page windows are click-through while the browser UI drags a tab from the sidebar.
    static PAGES_IGNORE_MOUSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Pure display/Space/fullscreen resync state machine for macOS parent notifications.
    static DISPLAY_SYNC: RefCell<display_sync::DisplaySyncState> = const { RefCell::new(display_sync::DisplaySyncState::new()) };
    /// Whether macOS's full-screen strip is hidden.
    static STRIP_GATE: std::cell::Cell<display_sync::StripGate> = const { std::cell::Cell::new(display_sync::StripGate::new()) };
}

/// Coalesces the single bounded post-transition settle pass scheduled after a display/Space switch.
static DISPLAY_SETTLE_PENDING: AtomicBool = AtomicBool::new(false);
/// Set when the parent window moved or changed screen/Space so floating overlays re-sync on the
/// next app frame.
static OVERLAYS_NEED_RESYNC: AtomicBool = AtomicBool::new(false);

/// Returns `true` once if the parent window moved or changed monitor/Space since the last check.
pub fn take_overlays_need_resync() -> bool {
    OVERLAYS_NEED_RESYNC.swap(false, Ordering::AcqRel)
}

/// Single source of truth for whether any Chromium page (normal, split, or HTML5 fullscreen)
/// is currently shown, keeping `DISPLAY_SYNC` consistent across `show`, `close_tab`, and
/// `set_tab_html_fullscreen`.
fn sync_has_shown_page() {
    let has_page = HTML_FULLSCREEN.with(|f| f.get().is_some())
        || SHOWN.with(|s| s.get().is_some_and(|(k, _)| k.is_some()))
        || SHOWN_PARTNER.with(|s| s.get().is_some());
    let _ = DISPLAY_SYNC.with(|d| d.try_borrow_mut().ok().map(|mut s| s.set_has_shown_page(has_page)));
}

#[cfg(target_os = "macos")]
extern "C" fn settle_display_resync(_: *mut c_void) {
    if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        DISPLAY_SETTLE_PENDING.store(false, Ordering::Release);
        if HIDDEN.load(Ordering::SeqCst) {
            return;
        }
        let Some(p) = parent() else { return };
        let snap = mac::parent_snapshot(&p);
        let has_page = DISPLAY_SYNC.with(|d| d.try_borrow().ok().is_some_and(|s| s.has_shown_page()));
        if !has_page {
            return;
        }
        // Even while occluded/off-Space, settle geometry so any frame drift is corrected
        // immediately; defer only the Chromium screen/occlusion refresh until visible.
        let plan = if snap.occluded || !snap.on_active_space {
            display_sync::ResyncPlan::geometry_only()
        } else {
            display_sync::ResyncPlan {
                reposition: true,
                ensure_z_order: true,
                refresh_screen: true,
                refresh_occlusion: true,
                schedule_settle: false,
                reposition_popover: true,
                mark_overlays_dirty: true,
            }
        };
        resync_shown_pages(&p, plan);
    })) {
        mac::log_hook_panic("settle_display_resync", payload);
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn on_parent_display_trigger(trigger: display_sync::DisplayTrigger) {
    if HIDDEN.load(Ordering::SeqCst) {
        return;
    }
    let Some(p) = parent() else { return };
    if STRIP_GATE.with(|g| {
        let mut gate = g.get();
        let hidden = gate.on_trigger(trigger);
        g.set(gate);
        hidden
    }) {
        mac::full_screen_strip::hide(&p);
    } else {
        mac::full_screen_strip::show();
    }
    if mac::hosted::on() && !HTML_FULLSCREEN.with(|f| f.get()).is_some_and(|fs| !fs.parent_was_fullscreen) {
        // AppKit resizes, moves and shows the pages with the window they are in.
        place_popover();
        return;
    }
    let snap = mac::parent_snapshot(&p);
    let plan = DISPLAY_SYNC.with(|d| {
        let Ok(mut s) = d.try_borrow_mut() else {
            return display_sync::ResyncPlan::NONE;
        };
        let p = s.on_trigger(trigger, snap);
        let _ = s.take_pending();
        p
    });
    if plan.is_empty() {
        return;
    }
    if debug() {
        eprintln!(
            "[display-sync] trigger={trigger:?} screen={} scale={} fs={} occluded={} active_space={} plan={plan:?}",
            snap.screen_id, snap.scale_milli, snap.full_screen, snap.occluded, snap.on_active_space
        );
    }
    resync_shown_pages(&p, plan);
}

#[cfg(target_os = "macos")]
fn resync_shown_pages(p: &objc2_app_kit::NSWindow, plan: display_sync::ResyncPlan) {
    let mut reordered_any = false;
    if let Some(fs) = HTML_FULLSCREEN.with(|f| f.get()) {
        // Geometry/compositor resync only: never steal keyboard focus (e.g. from the command bar
        // or a confirm dialog) and never hold a `TABS` borrow across AppKit calls.
        let target = TABS.with(|t| {
            t.try_borrow().ok().and_then(|t| {
                let tab = t.get(&fs.key)?;
                Some((tab.window.clone(), tab.ns.clone()?))
            })
        });
        if let Some((window, ns)) = target {
            if plan.ensure_z_order && fs.parent_was_fullscreen {
                reordered_any |= mac::ensure_child_above(p, &ns, 0.0);
            }
            if plan.reposition {
                let bounds = if fs.parent_was_fullscreen {
                    mac::frame_top_left(p)
                } else {
                    mac::screen_frame_top_left(p)
                };
                if let Some([x, y, w, h]) = bounds {
                    let r = Rect {
                        x: x.round() as i32,
                        y: y.round() as i32,
                        width: w.round() as i32,
                        height: h.round() as i32,
                    };
                    let now = window.bounds();
                    if (now.x, now.y, now.width, now.height) != (r.x, r.y, r.width, r.height) {
                        window.set_bounds(Some(&r));
                    }
                    mac::sync_frame_top_left(&ns, [x, y, w, h]);
                }
            }
            if plan.needs_refresh() {
                mac::refresh_page_window(&ns, plan.refresh_screen, plan.refresh_occlusion);
            }
        }
        if reordered_any && plan.mark_overlays_dirty {
            OVERLAYS_NEED_RESYNC.store(true, Ordering::Release);
        }
        if plan.needs_refresh() {
            pump();
        }
        if plan.schedule_settle
            && DISPLAY_SETTLE_PENDING
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            mac::on_main_after(50, settle_display_resync);
        }
        return;
    }

    let shown = SHOWN.with(|s| s.get());
    let partner = SHOWN_PARTNER.with(|s| s.get());
    let mut want_keys: Vec<(TabKey, [f64; 4])> = Vec::with_capacity(2);
    if let Some((Some(k), rect)) = shown {
        want_keys.push((k, rect));
    }
    if let Some((pk, pr)) = partner
        && !want_keys.iter().any(|(k, _)| *k == pk)
    {
        want_keys.push((pk, pr));
    }
    if want_keys.is_empty() {
        return;
    }

    // Collect clones outside any `TABS` borrow so AppKit and CEF calls can never hit a
    // re-entrant `RefCell` borrow panic.
    let targets: Vec<_> = TABS.with(|t| {
        let Ok(tabs) = t.try_borrow() else {
            return Vec::new();
        };
        want_keys
            .iter()
            .filter_map(|&(k, rect)| {
                let tab = tabs.get(&k)?;
                if !tab.visible || is_preview_key(k) {
                    return None;
                }
                let ns = tab.ns.clone()?;
                Some((rect, tab.window.clone(), ns))
            })
            .collect()
    });
    if targets.is_empty() {
        return;
    }

    let radius = *RADIUS.lock().unwrap();
    let ignore_mouse = pages_ignore_mouse();
    for (rect, window, ns) in &targets {
        if plan.ensure_z_order {
            reordered_any |= mac::ensure_child_above(p, ns, radius);
            if ignore_mouse {
                mac::set_ignores_mouse(ns, true);
            }
        }
        if plan.reposition
            && let Some([x, y, w, h]) = mac::screen_rect(p, *rect)
        {
            let r = Rect {
                x: x.round() as i32,
                y: y.round() as i32,
                width: w.round() as i32,
                height: h.round() as i32,
            };
            let now = window.bounds();
            if (now.x, now.y, now.width, now.height) != (r.x, r.y, r.width, r.height) {
                window.set_bounds(Some(&r));
            }
            mac::sync_frame_top_left(ns, [x, y, w, h]);
        }
        if plan.needs_refresh() {
            mac::refresh_page_window(ns, plan.refresh_screen, plan.refresh_occlusion);
        }
    }

    if plan.reposition_popover {
        place_popover();
    }
    if reordered_any && plan.mark_overlays_dirty {
        OVERLAYS_NEED_RESYNC.store(true, Ordering::Release);
    }
    if plan.needs_refresh() {
        pump();
    }
    if plan.schedule_settle
        && DISPLAY_SETTLE_PENDING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    {
        mac::on_main_after(50, settle_display_resync);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HtmlFullscreen {
    key: TabKey,
    parent_was_fullscreen: bool,
}

#[cfg(target_os = "macos")]
pub(crate) fn fullscreen_tab() -> Option<TabKey> {
    HTML_FULLSCREEN.with(|f| f.get().map(|fs| fs.key))
}

#[cfg(target_os = "macos")]
pub(crate) fn exit_html_fullscreen() {
    let Some(fs) = HTML_FULLSCREEN.with(|f| f.get()) else { return };
    with_browser(fs.key, |b| {
        if let Some(h) = b.host() {
            h.exit_fullscreen(1);
        }
    });
}

#[cfg(target_os = "macos")]
fn place_html_fullscreen(p: &objc2_app_kit::NSWindow, fs: HtmlFullscreen) {
    let bounds = if fs.parent_was_fullscreen { mac::frame_top_left(p) } else { mac::screen_frame_top_left(p) };
    TABS.with(|t| {
        for (&k, tab) in t.borrow_mut().iter_mut() {
            if is_preview_key(k) {
                continue;
            }
            let Some(ns) = tab.ns.clone() else { continue };
            if k == fs.key {
                mac::set_radius(&ns, 0.0);
                if fs.parent_was_fullscreen {
                    let _ = mac::ensure_child_above(p, &ns, 0.0);
                } else {
                    // The browser window does not fill the screen, so the page needs its own.
                    mac::hosted::unhost(&ns);
                    mac::detach_child(&ns);
                }
                if let Some([x, y, w, h]) = bounds {
                    let r = Rect { x: x.round() as i32, y: y.round() as i32, width: w.round() as i32, height: h.round() as i32 };
                    let now = tab.window.bounds();
                    if (now.x, now.y, now.width, now.height) != (r.x, r.y, r.width, r.height) {
                        tab.window.set_bounds(Some(&r));
                    }
                    mac::sync_frame_top_left(&ns, [x, y, w, h]);
                }
                if !tab.visible {
                    mac::set_visible(&ns, true);
                    if let Some(b) = tab.view.browser()
                        && let Some(h) = b.host()
                    {
                        h.was_hidden(0);
                    }
                    tab.visible = true;
                }
                if fs.parent_was_fullscreen {
                    mac::focus(&ns);
                } else {
                    ns.makeKeyAndOrderFront(None);
                }
                if let Some(b) = tab.view.browser()
                    && let Some(h) = b.host()
                {
                    h.set_focus(1);
                }
            } else if tab.visible {
                let b = tab.window.bounds();
                tab.window.set_bounds(Some(&Rect { x: -30000, ..b }));
                mac::set_visible(&ns, false);
                if let Some(b) = tab.view.browser()
                    && let Some(h) = b.host()
                {
                    h.was_hidden(1);
                }
                tab.visible = false;
            }
        }
    });
}

#[cfg(target_os = "macos")]
pub(crate) fn set_tab_html_fullscreen(key: TabKey, on: bool) {
    if HIDDEN.load(Ordering::SeqCst) {
        return;
    }
    let Some(p) = parent() else { return };
    if debug() {
        eprintln!("[fullscreen] tab={key} on={on} parent_fs={}", mac::is_full_screen(&p));
    }
    if on {
        let parent_was_fullscreen = mac::is_full_screen(&p);
        let fs = HtmlFullscreen { key, parent_was_fullscreen };
        if let Some(prev) = HTML_FULLSCREEN.with(|f| f.replace(Some(fs)))
            && prev.key != key
            && !prev.parent_was_fullscreen
        {
            mac::set_fullscreen_chrome_hidden(false);
        }
        if !parent_was_fullscreen {
            mac::set_fullscreen_chrome_hidden(true);
        }
        sync_has_shown_page();
        place_html_fullscreen(&p, fs);
    } else {
        let Some(fs) = HTML_FULLSCREEN.with(|f| {
            let cur = f.get()?;
            (cur.key == key).then(|| {
                f.set(None);
                cur
            })
        }) else {
            return;
        };
        if !fs.parent_was_fullscreen {
            mac::set_fullscreen_chrome_hidden(false);
        }
        let radius = *RADIUS.lock().unwrap();
        TABS.with(|t| {
            if let Some(tab) = t.borrow().get(&key)
                && let Some(ns) = tab.ns.as_ref()
            {
                mac::set_radius(ns, radius);
                if ns.parentWindow().is_none() {
                    mac::adopt_page(&p, ns, radius);
                }
            }
        });
        if let Some((shown_key, rect)) = SHOWN.with(|s| s.get()) {
            let partner = SHOWN_PARTNER.with(|s| s.get());
            show(shown_key, rect, partner);
        }
        // Keep keyboard focus on the page after exiting HTML5 fullscreen.
        TABS.with(|t| {
            if let Some(tab) = t.borrow().get(&key)
                && tab.visible
                && let Some(ns) = tab.ns.as_ref()
            {
                mac::focus(ns);
                if let Some(b) = tab.view.browser()
                    && let Some(h) = b.host()
                {
                    h.set_focus(1);
                }
            }
        });
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn set_tab_html_fullscreen(_key: TabKey, _on: bool) {}

fn take_pending_shadow(url: &str, jar: u64) -> Option<(Browser, String)> {
    PENDING_SHADOWS.with(|q| {
        let mut q = q.borrow_mut();
        let pos = q.iter().position(|(u, _, j)| u == url && *j == jar)?;
        let (u, b, _) = q.remove(pos)?;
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
    // Parked in the anchor's profile: the page made for it must be in the same jar.
    let jar = ANCHOR_JAR.with(|j| j.get());
    PENDING_SHADOWS.with(|q| q.borrow_mut().push_back((url.to_string(), browser.clone(), jar)));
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

/// Makes the hidden anchor window in jar `jar`'s profile (`ctx`; 0 and `None` for the original
/// profile): an extension's `chrome.tabs.create` needs a normal Chrome window in its own
/// profile, or Chrome drops the tab (seen live: a popup over a Work page opened nothing). One
/// popup is open at a time, so one anchor: one in another jar is closed first.
fn ensure_anchor_window(jar: u64, ctx: Option<RequestContext>) {
    if HIDDEN.load(Ordering::SeqCst) || !ready() {
        return;
    }
    if ANCHOR_WIN.with(|a| a.borrow().is_some()) {
        if ANCHOR_JAR.with(|j| j.get()) == jar {
            return;
        }
        ANCHOR_WIN.with(|a| {
            if let Some(a) = a.borrow_mut().take()
                && let Some(h) = a.browser.host()
            {
                h.close_browser(1);
            }
        });
        ANCHOR_PENDING.with(|p| p.set(false));
    }
    if ANCHOR_PENDING.with(|p| p.replace(true)) {
        return;
    }
    ANCHOR_JAR.with(|j| j.set(jar));
    if !make_hidden_window(ANCHOR, ctx) {
        ANCHOR_PENDING.with(|p| p.set(false));
    } else if debug() {
        eprintln!("[anchor] requested hidden normal Chrome window");
    }
}

/// Asks Chromium for a normal tabbed Chrome window on a blank page, never shown, in `ctx`'s
/// profile (`None`: the original one). Its handlers get `key`. False when Chromium refuses.
pub(crate) fn make_hidden_window(key: TabKey, ctx: Option<RequestContext>) -> bool {
    let mut ctx = ctx.or_else(request_context_get_global_context);
    let wi = WindowInfo {
        bounds: Rect { x: -30000, y: 0, width: 960, height: 720 },
        #[cfg(target_os = "macos")]
        hidden: 1,
        runtime_style: RuntimeStyle::CHROME,
        ..Default::default()
    };
    let mut client = LointainClient::new(shared_key(key));
    let settings = BrowserSettings { background_color: 0xFF_FF_FF_FF, ..Default::default() };
    browser_host_create_browser(
        Some(&wi),
        Some(&mut client),
        Some(&CefString::from("about:blank")),
        Some(&settings),
        None,
        ctx.as_mut(),
    ) != 0
}

#[cfg(target_os = "macos")]
fn anchor_resolve_ns(a: &mut AnchorWin) -> Option<NsWindow> {
    if a.ns.is_none() {
        a.ns = a.browser.host().and_then(|h| mac::window_of_view(h.window_handle()));
    }
    a.ns.clone()
}

/// The anchor window is on its way out of a full-screen Space (see [`keep_anchor_hidden`]).
#[cfg(target_os = "macos")]
static ANCHOR_LEAVING_FULL_SCREEN: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "macos")]
extern "C" fn anchor_left_full_screen(p: *mut c_void) {
    ANCHOR_LEAVING_FULL_SCREEN.store(false, Ordering::Relaxed);
    keep_anchor_hidden(p);
}

#[cfg(target_os = "macos")]
extern "C" fn keep_anchor_hidden(_: *mut c_void) {
    ANCHOR_WIN.with(|a| {
        let mut a = a.borrow_mut();
        let Some(a) = a.as_mut() else { return };
        if let Some(ns) = anchor_resolve_ns(a) {
            // Shown before it could be kept out, it took a full-screen Space: leave it first, or
            // ordering it out leaves that Space empty and black in front of the person. Nothing
            // else changes mid-transition; a later pass, once it is out, hides it.
            if ANCHOR_LEAVING_FULL_SCREEN.load(Ordering::Relaxed) {
                return;
            }
            if mac::is_full_screen(&ns) {
                if debug() {
                    eprintln!("[anchor] leaving the full-screen Space it took");
                }
                ANCHOR_LEAVING_FULL_SCREEN.store(true, Ordering::Relaxed);
                ns.toggleFullScreen(None);
                mac::on_main_after(1200, anchor_left_full_screen);
                return;
            }
            mac::keep_out_of_full_screen(&ns);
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

impl PopoverOver {
    /// Whether a popup over this stays while `shown` is the page on screen.
    fn fits(self, shown: Option<TabKey>) -> bool {
        match self {
            PopoverOver::Page(k) => shown == Some(k),
            PopoverOver::Space(_) => shown.is_none(),
        }
    }
}

#[test]
fn a_popup_stays_only_while_what_it_opened_over_is_on_screen() {
    assert!(PopoverOver::Page(3).fits(Some(3)));
    assert!(!PopoverOver::Page(3).fits(Some(4)));
    assert!(!PopoverOver::Page(3).fits(None), "its page left the screen");
    assert!(PopoverOver::Space(0).fits(None));
    assert!(!PopoverOver::Space(0).fits(Some(3)), "a page came on screen");
}

/// The popup waiting for jar `jar`'s profile, if one is.
fn take_waiting_popover(jar: u64) -> Option<PopWaits> {
    POP_WAITS.with(|w| {
        let mut w = w.borrow_mut();
        if w.as_ref().is_some_and(|w| w.jar == jar) { w.take() } else { None }
    })
}

/// Jar `jar` will not come up: the popup waiting for it is not going to open.
fn drop_waiting_popover(jar: u64) {
    if take_waiting_popover(jar).is_some() {
        emit(Event::PopoverClosed);
    }
}

/// Opens `url` (an extension's popup page) in the panel over a page, or where the page goes in a
/// Space with none on screen. Opening the one that is already open closes it, as clicking a
/// toolbar button twice does.
pub fn open_popover(over: PopoverOver, url: &str) -> bool {
    let tile = NEXT_TILE.with(|t| t.take());
    let same = POP.with(|p| p.borrow().as_ref().is_some_and(|p| p.url == url && p.over == over));
    close_popover();
    if same || !ready() {
        return false;
    }
    // Over a page in a space's own jar, or a space with no page, the popup runs in that jar's
    // profile, where the extension's instance sees that space's logins and storage.
    let (jar, target) = match over {
        PopoverOver::Page(tab) => {
            let Some(b) = TABS.with(|t| t.borrow().get(&tab).map(|w| w.window.bounds())) else { return false };
            (space_jar_of(tab), format!("[{},{},{},{}]", b.x, b.y, b.width, b.height))
        }
        PopoverOver::Space(n) => {
            // The panel is placed by the page's slot: before there is one it would never show.
            if SHOWN.with(|s| s.get()).is_none() {
                return false;
            }
            let jar = match n {
                0 => None,
                _ => match jar_context(n) {
                    // Its profile is still being set up: `jar_ready` opens the popup.
                    Some(_) if is_held(n) || JAR_WAIT.with(|w| w.borrow().contains_key(&n)) => {
                        POP_WAITS.with(|w| *w.borrow_mut() = Some(PopWaits { jar: n, url: url.into(), tile }));
                        return true;
                    }
                    Some(c) => Some((n, c)),
                    // Never fall back to another jar: the popup would act on another space's logins.
                    None => return false,
                },
            };
            // No page: the popup is told its current tab is a blank one.
            (jar, "[]".to_string())
        }
    };
    ensure_anchor_window(jar.as_ref().map_or(0, |(n, _)| *n), jar.as_ref().map(|(_, c)| c.clone()));
    let mut extra = dictionary_value_create();
    if let Some(d) = extra.as_mut() {
        d.set_string(Some(&CefString::from("lointain_target")), Some(&CefString::from(target.as_str())));
    }
    let mut client = LointainClient::new(shared_key(POPOVER));
    let mut delegate = LointainBrowserViewDelegate::new(POPOVER);
    let settings = BrowserSettings { background_color: 0xFF_FF_FF_FF, ..Default::default() };
    // With no jar of its own, the original profile, named (see `create_tab_in`: no context means
    // the profile Chrome used last).
    let mut ctx = jar.map(|(_, c)| c).or_else(request_context_get_global_context);
    let Some(view) = browser_view_create(Some(&mut client), Some(&CefString::from(url)), Some(&settings), extra.as_mut(), ctx.as_mut(), Some(&mut delegate)) else {
        return false;
    };
    let mut wdel = LointainWindowDelegate::new(POPOVER, RefCell::new(Some(view.clone())));
    let Some(window) = window_create_top_level(Some(&mut wdel)) else { return false };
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
        eprintln!("[popover] open {url} over {over:?} target={target}");
    }
    let now = std::time::Instant::now();
    let opening = Some(PopOpening::Waiting { since: now, changed: now, loaded: false });
    POP.with(|p| *p.borrow_mut() = Some(Pop { window, view, ns, over, size: (360, 240), tile, opening, url: url.to_string() }));
    place_popover();
    #[cfg(target_os = "macos")]
    schedule_popup_frame();
    #[cfg(target_os = "macos")]
    POP.with(|p| {
        if let (false, false, Some(n)) = (HIDDEN.load(Ordering::SeqCst), BACKGROUND.load(Ordering::Relaxed), p.borrow().as_ref().and_then(|p| p.ns.clone())) {
            n.makeKeyAndOrderFront(None);
        }
    });
    true
}

pub fn popover_open() -> bool {
    POP.with(|p| p.borrow().is_some())
}

/// Closes the panel, if open (or waiting to open).
pub fn close_popover() {
    if POP_WAITS.with(|w| w.borrow_mut().take()).is_some() {
        emit(Event::PopoverClosed);
    }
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

/// When a mouse button last went down in one of the app's windows.
static PRESSED_AT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// Seconds since then (see [`seam::Engine::pressed_ago`]).
pub fn pressed_ago() -> Option<f64> {
    PRESSED_AT.lock().unwrap().map(|t| t.elapsed().as_secs_f64())
}

/// A mouse button went down in the window numbered `n` (from the app's `sendEvent:`, so it
/// is a click, a person's or a test's). Clicking anywhere but the popup panel closes it, as
/// clicking away from Chrome's popup does.
pub(crate) fn mouse_down_in(n: isize) {
    *PRESSED_AT.lock().unwrap() = Some(std::time::Instant::now());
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
                    .map(|t| t.values().any(|w| w.visible && ns_number(&w.ns) == Some(n)))
                    .unwrap_or(false)
            });
            if on_page {
                emit(Event::ZoomDismiss);
            }
        }
        if nav_history_open() && nav_history_window_number() != Some(n) {
            let on_page = TABS.with(|t| {
                t.try_borrow()
                    .map(|t| t.values().any(|w| w.visible && ns_number(&w.ns) == Some(n)))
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
            let size = (w.clamp(25, 800), h.clamp(25, 600));
            if size != p.size
                && let Some(PopOpening::Waiting { changed, .. }) = &mut p.opening
            {
                *changed = std::time::Instant::now();
            }
            p.size = size;
        }
    });
    if debug() {
        eprintln!("[popover] size {w}x{h}");
    }
    // Not from inside Chromium's layout pass: moving the window there lays it out again.
    #[cfg(target_os = "macos")]
    mac::on_main_after(0, place_popover_later);
}

/// The popup's page finished loading.
fn popover_loaded() {
    POP.with(|p| {
        if let Some(PopOpening::Waiting { changed, loaded, .. }) = p.borrow_mut().as_mut().and_then(|p| p.opening.as_mut()) {
            *changed = std::time::Instant::now();
            *loaded = true;
        }
    });
}

/// Whether a popup can be shown: its page loaded, and its size is a real one (an empty page is
/// 25x25, one half laid out a sliver) that held for `still` seconds. After a second (`waited`) it is
/// shown as it is, so a click never seems to do nothing.
fn popup_ready(size: (i32, i32), loaded: bool, still: f64, waited: f64) -> bool {
    waited >= 1.0 || (loaded && size.0.min(size.1) >= 50 && still >= 0.06)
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
// One opened from a tile slides out of the sidebar; any other only fades.
fn popup_motion(mut rect: [f64; 4], tile: Option<PopoverTile>, progress: f64) -> ([f64; 4], f64) {
    let remaining = (1.0 - progress.clamp(0.0, 1.0)).powi(3);
    if let Some(tile) = tile {
        rect[0] += if tile.on_right { 22.0 } else { -22.0 } * remaining;
    }
    (rect, 1.0 - remaining)
}

/// How long a popup takes to come in (0 = at once).
#[cfg(target_os = "macos")]
fn popup_seconds(tile: Option<PopoverTile>) -> f64 {
    if tile.is_some_and(|t| t.reduced_motion) { 0.0 } else { POP_LOOK.lock().unwrap().fade }
}

#[cfg(target_os = "macos")]
fn schedule_popup_frame() {
    thread_local! { static PENDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
    extern "C" fn tick(_: *mut c_void) {
        PENDING.with(|p| p.set(false));
        let more = POP.with(|p| {
            let mut p = p.borrow_mut();
            let Some(pop) = p.as_mut() else { return false };
            match pop.opening {
                Some(PopOpening::Waiting { since, changed, loaded }) => {
                    if popup_ready(pop.size, loaded, changed.elapsed().as_secs_f64(), since.elapsed().as_secs_f64()) {
                        if debug() {
                            eprintln!("[popover] show {}x{} after {} ms", pop.size.0, pop.size.1, since.elapsed().as_millis());
                        }
                        if let Some(n) = &pop.ns {
                            mac::set_alpha(n, 0.0);
                            mac::set_blank(n, false);
                        }
                        pop.opening = Some(PopOpening::Showing(std::time::Instant::now()));
                    }
                }
                Some(PopOpening::Showing(start)) if start.elapsed().as_secs_f64() >= popup_seconds(pop.tile) => pop.opening = None,
                Some(PopOpening::Showing(_)) => {}
                None => return false,
            }
            pop.opening.is_some()
        });
        if more {
            schedule_popup_frame();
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
    assert_eq!(popup_motion(end, Some(tile), 0.0), ([248., 154., 360., 240.], 0.0));
    assert_eq!(popup_motion(end, Some(right), 0.5), ([272.75, 154., 360., 240.], 0.875));
    assert_eq!(popup_motion(end, Some(tile), 1.0), (end, 1.0));
    assert_eq!(popup_motion(end, None, 0.5), (end, 0.875), "no tile to slide out of");
}

/// Where the panel is now, in the browser window's content (for checks), and its page's key (0 with no page).
pub fn popover_place() -> Option<(TabKey, [f64; 4])> {
    #[cfg(target_os = "macos")]
    return POP.with(|p| {
        let p = p.borrow();
        let p = p.as_ref()?;
        let par = parent()?;
        let r = mac::rect_in_parent(&par, p.ns.as_ref()?)?;
        let key = match p.over {
            PopoverOver::Page(k) => k,
            PopoverOver::Space(_) => 0,
        };
        Some((key, r))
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
            if key.is_some() && !pop.over.fits(key) {
                return;
            }
            let r = match pop.tile {
                Some(tile) => popup_beside_tile(page, pop.size, tile),
                None => popover_rect(page, pop.size, POP_LEFT.load(Ordering::SeqCst)),
            };
            let (r, alpha) = match pop.opening {
                Some(PopOpening::Waiting { .. }) => popup_motion(r, pop.tile, 0.0),
                Some(PopOpening::Showing(start)) => popup_motion(r, pop.tile, start.elapsed().as_secs_f64() / popup_seconds(pop.tile).max(0.001)),
                None => (r, 1.0),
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

// ---- Page commands: alpha, navigation, zoom, print, downloads & focus ---------------------------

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
        SiteCdpOp::NavHistoryJump { tab: key },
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
        // Not on screen yet: Chromium's focus waits for `show` too (FOCUS_ON_SHOW gives both).
        // Focused while hidden, Chromium could make its window key later, after a quick run of
        // Space switches had moved on, and leave a Space's page that is no longer shown on top
        // of the one that is.
        if shown.is_none() && !legacy {
            return;
        }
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
    let sk = TABS.with(|t| t.borrow().get(&key).map(|w| w.shared_key.clone()));
    let Some(sk) = sk else { return };
    with_browser(key, |b| {
        if let Some(h) = b.host() {
            let mut cb = FaviconCallback::new(sk.clone());
            h.download_image(Some(&CefString::from(url)), 1, 32, 0, Some(&mut cb));
        }
    });
}

wrap_download_image_callback! {
    struct FaviconCallback {
        key: SharedKey,
    }
    impl DownloadImageCallback {
        fn on_download_image_finished(&self, url: Option<&CefString>, status: i32, image: Option<&mut Image>) {
            let key = key_of(&self.key);
            if is_silenced_key(key) {
                return;
            }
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
                        emit(Event::FaviconRgba(key, w as u32, h as u32, buf));
                        return;
                    }
                }
            }
            if dbg { eprintln!("[favicon] no bitmap"); }
        }
    }
}

// ---- Tests: page keys, audio, downloads & permissions -------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// The page keys and the event queue are globals: tests that use them take turns.
    pub(crate) static KEYS: Mutex<()> = Mutex::new(());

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

    /// A bound chord pressed in a page is taken before Chromium (whose Chrome runtime claims
    /// ⌥⌘←/→ for its own tabs) and runs its binding; one keys.toml leaves unbound stays the page's.
    #[test]
    fn bound_page_keys_are_taken_before_chromium() {
        let _turn = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        set_page_keys(vec![
            (0x27, CMD | ALT, "space.next".into()),
            (0x25, CMD | ALT, "space.prev".into()),
            ('T' as i32, CMD, "bar.open".into()),
        ]);
        let _ = take_events();
        assert!(page_shortcut(0x25, CMD | ALT, false));
        assert!(page_shortcut(0x27, CMD | ALT, false));
        assert!(!page_shortcut(0x25, CMD, false), "⌘← alone is the page's (start of the line in a field)");
        // Key-repeat of bar.open is consumed without emitting another shortcut event.
        assert!(page_shortcut('T' as i32, CMD, true));
        let got: Vec<_> = take_events().into_iter().filter_map(|e| if let Event::Shortcut(id) = e { Some(id) } else { None }).collect();
        assert_eq!(got, ["space.prev", "space.next"]);
        set_page_keys(vec![]);
    }

    /// A page-first command's key is never taken before the page, on any chord; one the page left
    /// runs once a press, soon after it, and lets go of nothing while someone types.
    #[test]
    fn page_first_keys_wait_for_the_page() {
        let _turn = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        set_page_keys(vec![
            ('W' as i32, CTRL, "folder.let_go".into()),
            ('K' as i32, CMD | SHIFT, "folder.keep".into()),
            ('W' as i32, CMD | SHIFT, "space.let_go".into()),
        ]);
        let _ = take_events();
        assert!(!page_shortcut('W' as i32, CTRL, false) && !page_shortcut('K' as i32, CMD | SHIFT, false));
        assert!(page_shortcut('W' as i32, CMD | SHIFT, false) && page_shortcut('W' as i32, CMD | SHIFT, true));
        let got = take_events().into_iter().filter(|e| matches!(e, Event::Shortcut(_))).count();
        assert_eq!(got, 1, "a held ⇧⌘W asks once");
        set_page_keys(vec![]);

        let press = |pressed: f64, now: f64, repeat: bool| KeyPress { chord: None, repeat, pressed, now };
        *LEFT_AT.lock().unwrap() = 0.0;
        assert!(!left_by_page("folder.let_go", false, &press(10.0, 10.1, true)), "held down");
        assert!(!left_by_page("folder.let_go", false, &press(10.0, 13.0, false)), "a page that hung for 3 s");
        assert!(!left_by_page("folder.let_go", true, &press(10.0, 10.1, false)), "typing");
        assert!(left_by_page("tab.keep", true, &press(10.0, 10.1, false)), "keeping takes nothing away");
        assert!(left_by_page("folder.let_go", false, &press(20.0, 21.0, false)));
        assert!(!left_by_page("folder.let_go", false, &press(20.5, 21.1, false)), "pressed again while the page was slow");
        assert!(left_by_page("folder.let_go", false, &press(21.5, 21.6, false)));
        *LEFT_AT.lock().unwrap() = 0.0;
    }

    /// The page's answer to "is anything playing?": only a boolean counts; a script that threw
    /// or an answer of another shape is no answer.
    #[test]
    fn the_playing_answer_is_read_from_a_runtime_evaluate_result() {
        assert_eq!(page_busy_reason(r#"{"result":{"type":"boolean","value":true}}"#), Some(Some("playing")));
        assert_eq!(page_busy_reason(r#"{"result":{"type":"boolean","value":false}}"#), Some(None));
        // The page's own words: playing media, or a form holding typed text.
        assert_eq!(page_busy_reason(r#"{"result":{"type":"string","value":"playing"}}"#), Some(Some("playing")));
        assert_eq!(page_busy_reason(r#"{"result":{"type":"string","value":"typing"}}"#), Some(Some("typing")));
        assert_eq!(page_busy_reason(r#"{"result":{"type":"string","value":"guarded"}}"#), Some(Some("guarded")));
        assert_eq!(page_busy_reason(r#"{"result":{"type":"object","subtype":"error"},"exceptionDetails":{"text":"Uncaught"}}"#), None);
        assert_eq!(page_busy_reason(r#"{"result":{"type":"boolean","value":false},"exceptionDetails":{}}"#), None);
        assert_eq!(page_busy_reason(r#"{"result":{"type":"string","value":"false"}}"#), None);
        assert_eq!(page_busy_reason("{}"), None);
        assert_eq!(page_busy_reason("not json"), None);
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
            // A page that says why it is busy sends the reason just before (playing here).
            if let Some(Event::BusyReason { why, .. }) = got.first() {
                assert_eq!(why, "playing", "{got:?}");
                got.remove(0);
            }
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

    /// Per-tab engine metadata (media access, zoom, mute, load error, left-page flag, link status,
    /// preview host mapping, queued creation tables `PENDING`/`JAR_WAIT`/`HELD`, `DOWNLOAD_TABS`,
    /// audio trackers, and non-busy `PENDING_SITE_CDP` ops) transfers cleanly across `promote_tab`
    /// and cleans up on `close_tab`.
    /// Note: CEF-handle tables (`AUDIO_CDP_REG`, `SHADOW_BY_TAB`) require live CEF objects;
    /// `loading::WAITING` rekey and close cleanup are verified in `loading::tests`. On `close_tab`,
    /// `LEFT_TABS` is owned by `Host::RunLeft`, and `DOWNLOAD_TABS` stays under `to` here only
    /// because no live `TabWin` exists in `TABS` (with a live `TabWin`, `close_tab` moves the page
    /// to `LINGERING` and rekeys `DOWNLOAD_TABS` to that `LINGERING` key).
    #[test]
    fn calls_and_per_tab_maps_follow_close_and_promote() {
        let _turn = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        MEDIA_ACCESS.lock().unwrap().insert(81);
        close_tab(81);
        assert!(!MEDIA_ACCESS.lock().unwrap().contains(&81), "a closed page holds no camera");

        // Promote tab 82 -> 83 and confirm all pure-Rust per-tab tables rekey cleanly.
        let from: TabKey = 82;
        let to: TabKey = 83;
        let jar: u64 = 77;
        PENDING.with(|p| p.borrow_mut().push((from, "https://pending.example/".into(), Jar::Space(jar))));
        JAR_WAIT.with(|w| w.borrow_mut().insert(jar, vec![(from, "https://wait.example/".into())]));
        HELD.with(|h| h.borrow_mut().insert(jar, vec![(from, "https://held-jar.example/".into())]));
        PREVIEW_HOST_TAB.with(|m| m.borrow_mut().insert(999, from));
        LAST_LINK_STATUS.with(|m| m.borrow_mut().insert(from, "https://hover.example/".into()));
        MEDIA_ACCESS.lock().unwrap().insert(from);
        PENDING_MUTE.with(|m| m.borrow_mut().insert(from, true));
        TAB_ZOOM.with(|z| z.borrow_mut().insert(from, (125, true, true)));
        record_load_error(from, "ERR_TEST".into());
        LEFT_TABS.lock().unwrap().insert(from, false);
        DOWNLOAD_TABS.lock().unwrap().insert(9901, from);
        assert_eq!(on_audio_cdp_event(from, "Media.playerEventsAdded", r#"{"playerId":"p1","events":[{"value":"\"kPlay\""}]}"#), Some(true));
        let usage_id = SITE_CDP_BASE + 910_001;
        let busy_id = SITE_CDP_BASE + 910_002;
        PENDING_SITE_CDP.lock().unwrap().insert(usage_id, SiteCdpOp::Usage { tab: from, origin: "https://a.example".into(), req: 11 });
        PENDING_SITE_CDP.lock().unwrap().insert(busy_id, SiteCdpOp::Busy { tab: from, req: 12 });

        promote_tab(from, to);

        PENDING.with(|p| assert!(p.borrow().iter().any(|(k, _, _)| *k == to) && !p.borrow().iter().any(|(k, _, _)| *k == from)));
        JAR_WAIT.with(|w| assert_eq!(w.borrow().get(&jar).map(|v| v[0].0), Some(to)));
        HELD.with(|h| assert_eq!(h.borrow().get(&jar).map(|v| v[0].0), Some(to)));
        PREVIEW_HOST_TAB.with(|m| assert!(!m.borrow().contains_key(&999), "promote_tab detaches preview host mapping"));
        LAST_LINK_STATUS.with(|m| assert!(!m.borrow().contains_key(&from) && m.borrow().get(&to).map(String::as_str) == Some("https://hover.example/")));
        assert!(!MEDIA_ACCESS.lock().unwrap().contains(&from) && MEDIA_ACCESS.lock().unwrap().contains(&to));
        assert!(PENDING_MUTE.with(|m| !m.borrow().contains_key(&from) && m.borrow().get(&to) == Some(&true)));
        assert!(TAB_ZOOM.with(|z| !z.borrow().contains_key(&from) && z.borrow().get(&to) == Some(&(125, true, true))));
        assert_eq!(last_load_error(from), None);
        assert_eq!(last_load_error(to).as_deref(), Some("ERR_TEST"));
        assert!(!LEFT_TABS.lock().unwrap().contains_key(&from) && LEFT_TABS.lock().unwrap().get(&to) == Some(&false));
        assert_eq!(DOWNLOAD_TABS.lock().unwrap().get(&9901).copied(), Some(to), "running downloads follow promote_tab");
        assert!(!PENDING_SITE_CDP.lock().unwrap().contains_key(&busy_id), "promote_tab drops in-flight Busy questions");
        assert!(matches!(PENDING_SITE_CDP.lock().unwrap().get(&usage_id), Some(SiteCdpOp::Usage { tab, .. }) if *tab == to));
        assert_eq!(on_audio_cdp_event(to, "Media.playerEventsAdded", r#"{"playerId":"p1","events":[{"value":"\"kPause\""}]}"#), Some(false));

        // Seed PREVIEW_HOST_TAB again to verify close_tab clears it too.
        PREVIEW_HOST_TAB.with(|m| m.borrow_mut().insert(998, to));
        close_tab(to);

        let mut leftovers = Vec::new();
        if PENDING.with(|p| p.borrow().iter().any(|(k, _, _)| *k == to)) {
            leftovers.push("PENDING");
        }
        if JAR_WAIT.with(|w| w.borrow().get(&jar).is_some_and(|v| !v.is_empty())) {
            leftovers.push("JAR_WAIT");
        }
        if HELD.with(|h| h.borrow().get(&jar).is_some_and(|v| !v.is_empty())) {
            leftovers.push("HELD");
        }
        if PREVIEW_HOST_TAB.with(|m| m.borrow().contains_key(&998)) {
            leftovers.push("PREVIEW_HOST_TAB");
        }
        if LAST_LINK_STATUS.with(|m| m.borrow().contains_key(&to)) {
            leftovers.push("LAST_LINK_STATUS");
        }
        if TAB_ZOOM.with(|z| z.borrow().contains_key(&to)) {
            leftovers.push("TAB_ZOOM");
        }
        if PENDING_MUTE.with(|m| m.borrow().contains_key(&to)) {
            leftovers.push("PENDING_MUTE");
        }
        if MEDIA_ACCESS.lock().unwrap().contains(&to) {
            leftovers.push("MEDIA_ACCESS");
        }
        if last_load_error(to).is_some() {
            leftovers.push("LAST_LOAD_ERROR");
        }
        if PENDING_SITE_CDP.lock().unwrap().contains_key(&usage_id) {
            leftovers.push("PENDING_SITE_CDP");
        }
        assert_eq!(leftovers, Vec::<&str>::new(), "close_tab leaked engine per-tab tables");
        // Current parity (PR A4): LEFT_TABS is managed by Host::RunLeft (not close_tab).
        // DOWNLOAD_TABS stays keyed to `to` ONLY in this headless unit test because `TABS` has no
        // live `TabWin`; with a live `TabWin`, `close_tab` moves the page to `LINGERING` and rekeys
        // DOWNLOAD_TABS.
        assert!(
            LEFT_TABS.lock().unwrap().contains_key(&to),
            "This A4 parity note looks updated: close_tab now cleans LEFT_TABS directly. Flip this assertion to assert!(!contains_key) and update verify/ledger.tsv."
        );
        assert_eq!(DOWNLOAD_TABS.lock().unwrap().get(&9901).copied(), Some(to), "headless no-TabWin path does not delete DOWNLOAD_TABS");

        // Clean up global/thread-local test state.
        JAR_WAIT.with(|w| w.borrow_mut().remove(&jar));
        HELD.with(|h| h.borrow_mut().remove(&jar));
        LEFT_TABS.lock().unwrap().remove(&to);
        DOWNLOAD_TABS.lock().unwrap().remove(&9901);
    }

    /// Closing a tab purges events already queued for that tab while keeping other tabs' events
    /// and download updates intact.
    #[test]
    fn close_tab_purges_queued_events_for_that_tab_only() {
        let _turn = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        take_events();
        emit(Event::Loading { tab: 91, loading: true, back: false, forward: false, secure: false });
        emit(Event::Url(91, "https://old.example/".into()));
        emit(Event::Crashed(91));
        emit(Event::Closed(91));
        emit(Event::Audio { tab: 91, playing: true });
        emit(Event::Zoom { tab: 91, percent: 150, can_in: true, can_out: true });
        emit(Event::Title(92, "Keep me".into()));
        emit(Event::Download(Download {
            id: 7,
            tab: 91,
            name: "file.pdf".into(),
            path: "/tmp/file.pdf".into(),
            received: 10,
            total: 100,
            speed: 50,
            state: DownloadState::Going,
            url: "https://old.example/file.pdf".into(),
            private: false,
        }));
        close_tab(91);
        let got = take_events();
        assert_eq!(got.len(), 2, "only the other tab's event and download survive: {got:?}");
        assert!(matches!(&got[0], Event::Title(92, t) if t == "Keep me"));
        assert!(matches!(&got[1], Event::Download(d) if d.id == 7));
    }

    /// Once a closing page is detached to `CLOSING` (or `LINGERING`), its late `on_before_close`
    /// and callbacks emit nothing and never wipe a new page's mute/zoom state under the old key,
    /// while a real self-close (or `SWEEPER`/`MANAGER` close) still emits `Event::Closed`.
    #[test]
    fn silenced_closing_page_does_not_corrupt_reused_tab_key_or_emit_closed() {
        let _turn = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        take_events();

        // Simulate sleep/broken-close followed by immediate reopen on tab 93:
        // new page sets mute and zoom under key 93; old page's `shared_key` was detached to `CLOSING`.
        let old_key = shared_key(93);
        old_key.store(CLOSING, Ordering::Relaxed);
        PENDING_MUTE.with(|m| m.borrow_mut().insert(93, true));
        TAB_ZOOM.with(|z| z.borrow_mut().insert(93, (150, true, true)));

        // Old page's late callbacks + `on_before_close` must emit nothing and leave tab 93 intact.
        emit(Event::Loading { tab: key_of(&old_key), loading: true, back: false, forward: false, secure: false });
        emit(Event::Crashed(key_of(&old_key)));
        emit(Event::Url(key_of(&old_key), "https://old.example/".into()));
        on_page_before_close(key_of(&old_key));
        on_page_before_close(LINGERING_BASE + 1);

        assert_eq!(take_events(), vec![], "silenced closing/lingering pages must emit no events");
        assert_eq!(PENDING_MUTE.with(|m| m.borrow().get(&93).copied()), Some(true), "new page's mute preserved");
        assert_eq!(TAB_ZOOM.with(|z| z.borrow().get(&93).copied()), Some((150, true, true)), "new page's zoom preserved");

        // A real self-close (`window.close()`) on the new page (key 93) cleans up and emits `Closed(93)`.
        on_page_before_close(93);
        assert_eq!(take_events(), vec![Event::Closed(93)]);
        assert_eq!(PENDING_MUTE.with(|m| m.borrow().get(&93).copied()), None);
        assert_eq!(TAB_ZOOM.with(|z| z.borrow().get(&93).copied()), None);

        // Internal singletons (`SWEEPER`, `MANAGER`) still report `Closed` when destroyed.
        on_page_before_close(SWEEPER);
        on_page_before_close(MANAGER);
        assert_eq!(take_events(), vec![Event::Closed(SWEEPER), Event::Closed(MANAGER)]);

        // `CLOSING` stays below `LINK_PREVIEW_BASE` so `beforeunload` answers Leave even if a new
        // page now occupies the original tab key.
        assert!(!is_preview_key(CLOSING) && !is_held_key(CLOSING));
        assert!(CLOSING < LINK_PREVIEW_BASE);
    }

    /// Reserved numeric key ranges must be strictly ordered and pairwise disjoint so normal tabs,
    /// closing/lingering pages, held pages, previews, hidden helpers, and system sentinels never
    /// collide or misclassify.
    #[test]
    fn reserved_key_ranges_are_disjoint_and_classify_every_sentinel() {
        assert!(CLOSING < LINGERING_BASE);
        assert!(LINGERING_BASE < HELD_BASE);
        assert!(HELD_BASE < LINK_PREVIEW_BASE);
        assert!(LINK_PREVIEW_BASE < MIRROR);
        assert!(MIRROR < SWEEPER);
        assert!(SWEEPER < MANAGER);
        assert!(MANAGER < ANCHOR);
        assert!(ANCHOR < POPOVER);
        assert!(POPOVER < STRAY);
        assert!(STRAY < POPUP);

        // Normal tab key.
        for k in [0, 1, 3, CLOSING - 1] {
            assert!(!is_silenced_key(k) && !is_lingering_key(k) && !is_held_key(k) && !is_preview_key(k) && !is_hidden_helper(k), "normal key {k}");
        }
        // CLOSING sentinel.
        assert!(is_silenced_key(CLOSING) && !is_lingering_key(CLOSING) && !is_held_key(CLOSING) && !is_preview_key(CLOSING) && !is_hidden_helper(CLOSING));
        // LINGERING range.
        for k in [LINGERING_BASE, LINGERING_BASE + 1, HELD_BASE - 1] {
            assert!(is_silenced_key(k) && is_lingering_key(k) && !is_held_key(k) && !is_preview_key(k) && !is_hidden_helper(k), "lingering key {k}");
        }
        // HELD range.
        for k in [HELD_BASE, HELD_BASE + 1, LINK_PREVIEW_BASE - 1] {
            assert!(!is_silenced_key(k) && !is_lingering_key(k) && is_held_key(k) && !is_preview_key(k) && !is_hidden_helper(k), "held key {k}");
        }
        // LINK_PREVIEW range (stops before hidden helpers and ANCHOR/POPOVER).
        for k in [LINK_PREVIEW_BASE, LINK_PREVIEW_BASE + 1, MIRROR - 1] {
            assert!(
                !is_silenced_key(k) && !is_lingering_key(k) && !is_held_key(k) && is_preview_key(k) && !is_hidden_helper(k),
                "preview key {k} misclassified (silenced={}, lingering={}, held={}, preview={}, helper={})",
                is_silenced_key(k),
                is_lingering_key(k),
                is_held_key(k),
                is_preview_key(k),
                is_hidden_helper(k),
            );
        }
        // Hidden helpers.
        for k in [MIRROR, SWEEPER, MANAGER] {
            assert!(!is_silenced_key(k) && !is_lingering_key(k) && !is_held_key(k) && !is_preview_key(k) && is_hidden_helper(k), "helper key {k}");
        }
        // Non-helper system sentinels.
        for k in [ANCHOR, POPOVER, STRAY, POPUP] {
            assert!(!is_silenced_key(k) && !is_lingering_key(k) && !is_held_key(k) && !is_preview_key(k) && !is_hidden_helper(k), "sentinel key {k}");
        }
    }

    /// Agent-owned page restrictions (`RUN_TABS`, `HELD_RUN_TABS`, `LEFT_TABS`, `saves_nothing`)
    /// transfer into `HELD_RUN_TABS` when a tab is held, clear on `close_tab`, and unlock when
    /// `person_acted` fires on an open left page. (Promoting a held page back drops `HELD_RUN_TABS`
    /// without re-adding to `RUN_TABS`/`LEFT_TABS`; pinned separately in
    /// `known_bug_promote_tab_drops_run_and_left_restrictions_after_hold` for PR A4.)
    #[test]
    fn run_tab_restrictions_follow_hold_promote_and_close() {
        let _turn = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        let tab: TabKey = 501;
        let held_key: TabKey = HELD_BASE + 501;

        // 1. Active run tab -> held -> app removes original from RUN_TABS -> held page stays
        //    protected by HELD_RUN_TABS until closed.
        set_run_tabs(vec![tab]);
        assert!(is_run_tab(tab) && saves_nothing(tab));
        promote_tab(tab, held_key);
        set_run_tabs(vec![]);
        assert!(!is_run_tab(tab) && !saves_nothing(tab));
        assert!(is_run_tab(held_key) && saves_nothing(held_key), "HELD_RUN_TABS keeps held run page restricted");
        close_tab(held_key);
        assert!(!is_run_tab(held_key) && !saves_nothing(held_key), "close_tab clears HELD_RUN_TABS");

        // 2. Open left page stays restricted until `person_acted` unlocks downloads.
        set_left_tabs(vec![tab]);
        assert!(saves_nothing(tab) && !is_run_tab(tab));
        person_acted(tab);
        assert!(!saves_nothing(tab), "person_acted unlocks downloads on an open left page");
        set_left_tabs(vec![]);
        set_run_tabs(vec![]);
    }

    /// Known P0 bug (owner: PR A4): promoting a held agent-owned or untouched left page back to a
    /// regular tab key drops `HELD_RUN_TABS` without restoring `RUN_TABS` or `LEFT_TABS`. For an
    /// active run this opens a transient unprotected window until the next `Host::RunTabs` poll;
    /// for a finished run's untouched left page, `set_left_tabs(vec![])` already erased `held_key`
    /// while held so `saves_nothing(restored)` is permanently `false` after Undo.
    #[test]
    fn known_bug_promote_tab_drops_run_and_left_restrictions_after_hold() {
        let _turn = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        let tab: TabKey = 505;
        let held_key: TabKey = HELD_BASE + 505;
        let restored: TabKey = 506;

        // 1. Active run tab -> held -> promoted back: transient unprotected gap until Host::RunTabs.
        set_run_tabs(vec![tab]);
        promote_tab(tab, held_key);
        set_run_tabs(vec![]);
        promote_tab(held_key, restored);
        assert!(!is_run_tab(held_key), "HELD_RUN_TABS cleared when promoted off held key");
        assert!(
            !saves_nothing(restored),
            "This A4 bug looks fixed! Active run tab kept saves_nothing across promote_tab. Flip this assertion to assert!(saves_nothing(restored)), rename this test, and update verify/ledger.tsv."
        );

        // 2. Finished run's untouched left page -> held -> app sends Host::RunLeft([]) -> promoted
        //    back -> download protection is permanently lost.
        set_left_tabs(vec![tab]);
        promote_tab(tab, held_key);
        assert!(is_run_tab(held_key) && saves_nothing(held_key));
        set_left_tabs(vec![]);
        assert!(is_run_tab(held_key) && saves_nothing(held_key), "HELD_RUN_TABS keeps held key protected even after RunLeft([])");
        promote_tab(held_key, restored);
        assert!(
            !saves_nothing(restored),
            "This A4 P0 bug looks fixed! Finished-run untouched page kept saves_nothing after Close+Undo. Flip this assertion to assert!(saves_nothing(restored)), rename this test, and update verify/ledger.tsv."
        );
        set_left_tabs(vec![]);
        set_run_tabs(vec![]);
    }

    /// Calling `hold_tab` for a key with no live page cleans up queued state and immediately
    /// answers `Busy(false)` under the held key so the app releases the held record instead of
    /// stranding it.
    #[test]
    fn hold_tab_on_missing_page_emits_not_busy_immediately() {
        let _turn = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        take_events();
        let tab: TabKey = 610;
        let held_key: TabKey = HELD_BASE + 610;
        PENDING.with(|p| p.borrow_mut().push((tab, "https://missing.example/".into(), Jar::Space(0))));
        hold_tab(tab, held_key, 42);
        PENDING.with(|p| assert!(!p.borrow().iter().any(|(k, _, _)| *k == tab)));
        assert_eq!(take_events(), vec![Event::Busy { tab: held_key, req: 42, busy: false }]);
    }

    /// `drop_jar` purges only that jar's queued pages (`PENDING`, `JAR_WAIT`, `HELD`), leaving
    /// other spaces and private pages untouched; `end_private` bumps `PRIVATE_GEN` and purges
    /// only `Jar::Private` pending pages.
    #[test]
    fn drop_jar_and_end_private_purge_only_matching_pending_queues() {
        let _turn = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        let (j1, j2) = (81u64, 82u64);
        PENDING.with(|p| {
            let mut p = p.borrow_mut();
            p.push((701, "https://j1.example/".into(), Jar::Space(j1)));
            p.push((702, "https://j2.example/".into(), Jar::Space(j2)));
            p.push((703, "https://priv.example/".into(), Jar::Private));
        });
        JAR_WAIT.with(|w| {
            let mut w = w.borrow_mut();
            w.insert(j1, vec![(704, "https://w1.example/".into())]);
            w.insert(j2, vec![(705, "https://w2.example/".into())]);
        });
        HELD.with(|h| {
            let mut h = h.borrow_mut();
            h.insert(j1, vec![(706, "https://h1.example/".into())]);
            h.insert(j2, vec![(707, "https://h2.example/".into())]);
        });

        drop_jar(j1);
        PENDING.with(|p| {
            let keys: Vec<TabKey> = p.borrow().iter().map(|(k, _, _)| *k).collect();
            assert!(!keys.contains(&701) && keys.contains(&702) && keys.contains(&703), "{keys:?}");
        });
        JAR_WAIT.with(|w| assert!(!w.borrow().contains_key(&j1) && w.borrow().contains_key(&j2)));
        HELD.with(|h| assert!(!h.borrow().contains_key(&j1) && h.borrow().contains_key(&j2)));

        let gen_before = PRIVATE_GEN.load(Ordering::Acquire);
        end_private();
        assert_eq!(PRIVATE_GEN.load(Ordering::Acquire), gen_before + 1);
        PENDING.with(|p| {
            let keys: Vec<TabKey> = p.borrow().iter().map(|(k, _, _)| *k).collect();
            assert!(!keys.contains(&703) && keys.contains(&702), "{keys:?}");
        });

        // Clean up remaining test entries.
        drop_jar(j2);
    }

    /// `emit()` drops per-page events addressed to `CLOSING` or `LINGERING` keys while letting
    /// `Event::Download` through so lingering pages keep reporting download progress and
    /// completion after their tab closed.
    #[test]
    fn lingering_page_silences_page_events_but_delivers_download_updates() {
        let _turn = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        take_events();
        let lingering = LINGERING_BASE + 99;
        emit(Event::Url(lingering, "https://dl.example/file".into()));
        emit(Event::Title(lingering, "Downloading...".into()));
        emit(Event::Loading { tab: lingering, loading: true, back: false, forward: false, secure: true });
        emit(Event::Closed(lingering));
        emit(Event::Url(CLOSING, "https://closing.example/".into()));
        emit(Event::Download(Download {
            id: 9902,
            tab: lingering,
            name: "archive.tar.gz".into(),
            path: "/tmp/archive.tar.gz".into(),
            received: 512,
            total: 1024,
            speed: 256,
            state: DownloadState::Going,
            url: "https://dl.example/archive.tar.gz".into(),
            private: false,
        }));
        let got = take_events();
        assert_eq!(got.len(), 1, "only Event::Download passes through silencing: {got:?}");
        assert!(matches!(&got[0], Event::Download(d) if d.id == 9902 && d.tab == lingering));
    }

    /// `purge_queued_events` and `emit` silencing rely on `event_tab_key`: verify every per-page
    /// `Event` variant as of A1 is keyed to its page and purged on `close_tab`, while global
    /// events (`Shortcut`, `OpenUrl`, `PopoverClosed`, `CommandHeld`) and `Event::Download`
    /// (which intentionally carries `None` so transfers survive tab closure) survive untouched.
    #[test]
    fn event_tab_key_purges_all_per_page_event_kinds_and_spares_global_events() {
        let _turn = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        take_events();
        let tab: TabKey = 720;
        let per_page = vec![
            Event::Url(tab, "https://a.example/".into()),
            Event::Title(tab, "Title".into()),
            Event::Favicon(tab, "https://a.example/favicon.ico".into()),
            Event::FaviconRgba(tab, 1, 1, vec![0, 0, 0, 255]),
            Event::PageFocused(tab),
            Event::Loading { tab, loading: false, back: true, forward: false, secure: true },
            Event::Loaded(tab),
            Event::LoadFailed(tab, "https://a.example/".into()),
            Event::LoadFailedDetail { tab, url: "https://a.example/".into(), code: -105, error: "ERR".into() },
            Event::Crashed(tab),
            Event::CrashedDetail { tab, status: "crashed".into(), code: 11, error: String::new() },
            Event::Closed(tab),
            Event::Audio { tab, playing: true },
            Event::Zoom { tab, percent: 125, can_in: true, can_out: true },
            Event::ZoomMenu { tab },
            Event::NavHistory { tab, req: 1, current_index: 0, entries: vec![] },
            Event::SitePermissions { tab, origin: "https://a.example".into(), req: 2, permissions: None, error: None },
            Event::SiteCookies { tab, origin: "https://a.example".into(), req: 3, count: Some(1) },
            Event::SiteStorage { tab, origin: "https://a.example".into(), req: 4, bytes: Some(10) },
            Event::SiteDataCleared { tab, origin: "https://a.example".into(), req: 5, ok: true, cookies_deleted: Some(1), storage_cleared: true, error: None },
            Event::CookiesElsewhere { tab, req: 6, jars: vec![0] },
            Event::Found { tab, count: 1, active: 1, last: true },
            Event::LinkStatus { tab, url: "https://a.example/x".into(), pointer: None },
            Event::LinkStatusDodge { tab, dodge: true },
            Event::CdpResult { id: 7, tab, ok: true, result: "{}".into() },
            Event::BusyReason { tab, req: 8, why: "typing".into() },
            Event::Busy { tab, req: 8, busy: true },
            Event::DownloadRefused { tab },
            Event::OpenTab { from: tab, url: "https://a.example/pop".into(), foreground: true, private: false },
            Event::LinkPreview { from: tab, url: "https://a.example/prev".into(), private: false },
            Event::LinkPreviewEscape { key: tab },
            Event::PageContextMenu(PageContextMenu {
                req: 9,
                tab,
                pos: [10.0, 20.0],
                page_x: 10,
                page_y: 20,
                private: false,
                can_back: false,
                can_forward: false,
                is_loading: false,
                zoom_percent: 100,
                zoom_can_in: true,
                zoom_can_out: true,
                page_url: "https://a.example/".into(),
                link_url: String::new(),
                source_url: String::new(),
                selection_text: String::new(),
                is_editable: false,
                has_image: false,
                media_type: 0,
                native_items: vec![],
            }),
        ];
        for ev in per_page {
            assert_eq!(event_tab_key(&ev), Some(tab), "missing event_tab_key arm: {ev:?}");
            emit(ev);
        }
        let global = vec![
            Event::Shortcut("bar.open".into()),
            Event::OpenUrl("https://ext.example/".into()),
            Event::PopoverClosed,
            Event::CommandHeld { held: true },
            // `Event::Download` carries a `tab` field yet intentionally returns `None` from
            // `event_tab_key` so active downloads are never purged when their originating tab closes.
            Event::Download(Download {
                id: 7200,
                tab,
                name: "keep.bin".into(),
                path: "/tmp/keep.bin".into(),
                received: 1,
                total: 2,
                speed: 1,
                state: DownloadState::Going,
                url: "https://a.example/keep.bin".into(),
                private: false,
            }),
        ];
        for ev in &global {
            assert_eq!(event_tab_key(ev), None, "global event must not carry a tab key: {ev:?}");
            emit(ev.clone());
        }
        close_tab(tab);
        assert_eq!(take_events(), global, "close_tab purges all per-page events and spares global events");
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
    fn test_sites_take_every_web_address_and_trust_one_key() {
        let key = "A".repeat(43) + "=";
        let [(rules, to), (trust, only)] = super::test_sites_switches(&format!("4431,8081,{key}\n")).expect("a full line");
        assert_eq!((rules, to.as_str()), ("host-resolver-rules", "MAP *:443 127.0.0.1:4431, MAP *:80 127.0.0.1:8081"));
        assert_eq!((trust, only), ("ignore-certificate-errors-spki-list", key.clone()));
        for bad in ["", "4431", "4431,8081", "4431,8081,", "x,8081,k", &format!("4431,8081,{key},{key}")] {
            assert!(super::test_sites_switches(bad).is_none(), "{bad}");
        }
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

// ---- UI overlay windows & previews --------------------------------------------------------------

/// The command bar's window was put over the pages, and takes the keys, or was taken away.
pub fn overlay(window_number: u32, visible: bool) {
    BAR_OVERLAY_WINDOW.with(|w| w.set(visible.then_some(window_number as isize)));
    #[cfg(target_os = "macos")]
    {
        if visible && let Some(w) = mac::window_numbered(window_number as isize) {
            w.makeKeyWindow();
        }
    }
}

/// An overlay window of the app's own was made (see [`seam::Host::DressOverlay`]).
pub fn dress_overlay(window_number: u32) {
    #[cfg(target_os = "macos")]
    if let Some(w) = mac::window_numbered(window_number as isize) {
        mac::dress_overlay(&w);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = window_number;
}

/// What an overlay window of the app's own shows has moved in it (see [`seam::Host::Reshadow`]).
pub fn reshadow(window_number: u32) {
    #[cfg(target_os = "macos")]
    if let Some(w) = mac::window_numbered(window_number as isize) {
        w.invalidateShadow();
        if debug() {
            eprintln!("[shadow] #{window_number}");
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = window_number;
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

/// Whether a mouse button is down now (see [`seam::Engine::button_held`]).
pub fn button_held() -> bool {
    #[cfg(target_os = "macos")]
    return objc2_app_kit::NSEvent::pressedMouseButtons() != 0;
    #[cfg(not(target_os = "macos"))]
    false
}

/// Whether the window lets the mouse through to what is under it (see
/// [`seam::Engine::ignores_mouse`]).
pub fn ignores_mouse(window_number: u32) -> bool {
    #[cfg(target_os = "macos")]
    return mac::window_numbered(window_number as isize).is_some_and(|w| w.ignoresMouseEvents());
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window_number;
        false
    }
}

/// Gives the agent's window the keyboard. Chromium keeps no page waiting to take it back.
pub fn agent_keys(window_number: u32) {
    FOCUS_ON_SHOW.with(|f| f.set(None));
    // In a background run (the live checks) it would take what the person types in another app.
    #[cfg(target_os = "macos")]
    if !HIDDEN.load(Ordering::SeqCst)
        && !BACKGROUND.load(Ordering::SeqCst)
        && let Some(w) = mac::window_numbered(window_number as isize)
    {
        mac::flush_other_page_modifiers(None);
        mac::focus(&w);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = window_number;
}

/// Where the pointer is (see [`seam::Engine::pointer`]).
pub fn pointer_at() -> Option<[f32; 2]> {
    #[cfg(target_os = "macos")]
    return mac::pointer_in_parent_top_left();
    #[cfg(not(target_os = "macos"))]
    None
}

/// The sidebar peek's window while it is up (see [`seam::Host::PeekWindow`]).
pub fn set_peek_window(window_number: Option<u32>) {
    PEEK_WINDOW.with(|w| w.set(window_number.map(|n| n as isize)));
}

/// The Back/Forward list's window while it is up (see [`seam::Host::NavHistoryWindow`]).
pub fn set_nav_history_window(window_number: Option<u32>) {
    NAV_HISTORY_WINDOW.with(|w| w.set(window_number.map(|n| n as isize)));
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
/// The folder the extension manager page's next file dialog gets (see `Host::ManagerFolder`).
static MANAGER_FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn set_manager_folder(folder: Option<PathBuf>) {
    *MANAGER_FOLDER.lock().unwrap() = folder;
}

/// Takes the folder for the manager page's file dialog (once: a second dialog is cancelled).
pub(crate) fn take_manager_folder() -> Option<PathBuf> {
    MANAGER_FOLDER.lock().unwrap().take()
}

/// See `Host::ManagerConsent`. The manager page itself never shows: its window stays at alpha 0
/// and lets the mouse through; only Chromium's dialog, a child window of it, is seen.
pub fn manager_consent(on: bool) {
    #[cfg(target_os = "macos")]
    {
        let ns = TABS.with(|t| t.try_borrow().ok().and_then(|t| t.get(&MANAGER).and_then(|w| w.ns.clone())));
        let (Some(p), Some(ns)) = (parent(), ns) else { return };
        mac::consent_host(&p, &ns, on);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = on;
}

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

// ---- AppKit queries, find & the window frame ----------------------------------------------------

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
    return TABS.with(|t| t.borrow().get(&key).and_then(|w| w.ns.as_ref().map(|n| mac::is_key(n))).unwrap_or(false));
    #[cfg(not(target_os = "macos"))]
    true
}

/// Prints every app window and its content view (debugging aid).
pub fn dump_windows(tag: &str) {
    #[cfg(target_os = "macos")]
    mac::dump_windows(tag);
}

/// An overlay window in one line (live checks): on screen, a child of the browser window, over every
/// page, through to the mouse, and where it is from the browser window's top left.
pub fn describe_overlay(window_number: u32) -> String {
    #[cfg(target_os = "macos")]
    if let (Some(p), Some(w)) = (parent(), mac::window_numbered(window_number as isize)) {
        let pages: Vec<isize> = window_numbers().1.into_iter().map(|(_, n)| n).collect();
        return mac::describe_overlay(&p, &w, &pages);
    }
    let _ = window_number;
    "none".into()
}

/// The page windows on screen now (live checks: they must be the active tab's).
pub fn visible_pages() -> Vec<TabKey> {
    let mut v: Vec<TabKey> = TABS.with(|t| t.borrow().iter().filter(|(_, w)| w.visible).map(|(k, _)| *k).collect());
    v.sort_unstable();
    v
}

/// Puts `key`'s page window on screen without telling the engine's own flag (live checks): the
/// stray page a quick run of Space switches could leave, which the next `show` must put away.
pub fn stray_page(key: TabKey) {
    #[cfg(target_os = "macos")]
    TABS.with(|t| {
        if let (Some(ns), Some(p)) = (t.borrow().get(&key).and_then(|w| w.ns.clone()), parent()) {
            mac::adopt_page(&p, &ns, *RADIUS.lock().unwrap());
            mac::set_visible(&ns, true);
        }
    });
}

/// The window-server numbers of the browser window and of each page window on screen (live
/// break checks: `screencapture -l` takes each one even while the window is behind others).
pub fn window_numbers() -> (Option<isize>, Vec<(TabKey, isize)>) {
    #[cfg(target_os = "macos")]
    {
        let p = parent().map(|p| p.windowNumber());
        let mut v: Vec<_> =
            TABS.with(|t| t.borrow().iter().filter_map(|(k, w)| w.ns.as_ref().filter(|ns| ns.isVisible()).map(|ns| (*k, ns.windowNumber()))).collect());
        v.sort_unstable();
        (p, v)
    }
    #[cfg(not(target_os = "macos"))]
    (None, vec![])
}

/// Every visible window of the app: (window-server number, title, frame), for live break checks
/// that capture dialogs and overlays as well as the browser window and its pages.
pub fn visible_windows() -> Vec<(isize, String, [f64; 4])> {
    #[cfg(target_os = "macos")]
    {
        let Some(mtm) = objc2::MainThreadMarker::new() else { return vec![] };
        objc2_app_kit::NSApp(mtm)
            .windows()
            .iter()
            .filter(|w| w.isVisible() && w.alphaValue() > 0.01)
            .map(|w| {
                let f = w.frame();
                (w.windowNumber(), w.title().to_string(), [f.origin.x, f.origin.y, f.size.width, f.size.height])
            })
            .collect()
    }
    #[cfg(not(target_os = "macos"))]
    vec![]
}

/// Every page window as AppKit has it (live checks): key, the engine's flag, whether the window
/// is really on screen, its x on screen, and whether it is a child of the browser window.
pub fn page_windows() -> Vec<(TabKey, bool, bool, i64, bool)> {
    #[cfg(target_os = "macos")]
    {
        let p = parent();
        let mut v: Vec<_> = TABS.with(|t| {
            t.borrow()
                .iter()
                .filter_map(|(k, w)| {
                    let ns = w.ns.as_ref()?;
                    let child = p.as_ref().is_some_and(|p| ns.parentWindow().as_deref() == Some(&**p));
                    Some((*k, w.visible, ns.isVisible(), ns.frame().origin.x as i64, child))
                })
                .collect()
        });
        v.sort_unstable_by_key(|x| x.0);
        v
    }
    #[cfg(not(target_os = "macos"))]
    vec![]
}

/// Where `key`'s page window really is, as a top-left rect in the browser window's content.
pub fn page_rect(key: TabKey) -> Option<[f64; 4]> {
    #[cfg(target_os = "macos")]
    return TABS.with(|t| {
        let t = t.borrow();
        let ns: NsWindow = t.get(&key)?.ns.clone()?;
        let p: NsWindow = parent()?;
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

/// How large the browser window is inside, in points, in full screen too (see
/// [`seam::Engine::window_size`]).
pub fn window_size() -> Option<[f64; 2]> {
    #[cfg(target_os = "macos")]
    return parent().and_then(|p| mac::content_size(&p));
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

/// Starts Sparkle's background update checker when running inside a configured macOS app bundle.
pub fn start_updater() {
    #[cfg(target_os = "macos")]
    mac::updater::start();
}

/// Triggers an explicit Sparkle "Check for Updates" check, or returns a user-facing reason when
/// running outside a Sparkle-enabled bundle.
pub fn check_for_updates() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return mac::updater::check_for_updates();
    #[cfg(not(target_os = "macos"))]
    Err("Updates are only supported on macOS.".into())
}

// ---- Zoom & nav-history tests -------------------------------------------------------------------

#[cfg(test)]
mod left_page_tests {
    use super::*;

    #[test]
    fn a_page_a_run_left_saves_nothing_until_the_person_acts_in_it() {
        let _turn = crate::tests::KEYS.lock().unwrap_or_else(|e| e.into_inner());
        let key: TabKey = 987_654;
        set_left_tabs(vec![key]);
        assert!(saves_nothing(key));
        person_acted(key);
        assert!(!saves_nothing(key));
        // Told again, it stays the person's.
        set_left_tabs(vec![key]);
        assert!(!saves_nothing(key));
        set_left_tabs(vec![]);
        assert!(!saves_nothing(key));
    }

    #[test]
    fn closing_page_saves_nothing_while_lingering_page_can_finish_downloads() {
        assert!(saves_nothing(CLOSING), "a closing page must refuse new downloads");
        assert!(!saves_nothing(LINGERING_BASE), "a lingering page keeps its download allowance");
        assert!(!saves_nothing(LINGERING_BASE + 1), "a lingering page keeps its download allowance");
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

    #[cfg(target_os = "macos")]
    #[test]
    fn parent_window_is_reentrant_safe_while_parent_or_tabs_borrowed() {
        use super::{PARENT, TABS, parent_window};

        // 1. Holding a mutable borrow on PARENT must not panic on re-entrant `parent_window()`.
        PARENT.with(|p| {
            let _guard = p.borrow_mut();
            assert!(parent_window().is_none());
        });

        // 2. Holding a mutable borrow on TABS while PARENT is None must not panic on `parent_window()`.
        let _old = PARENT.with(|p| p.borrow_mut().take());
        TABS.with(|t| {
            let _guard = t.borrow_mut();
            assert!(parent_window().is_none());
        });
    }
}
