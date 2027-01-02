//! The seam between the app and Chromium, as data.
//!
//! The app sends [`Command`]s and drains [`Event`]s through the [`Engine`] trait. [`Cef`] is the
//! real one. [`Replay`] plays back a trace (what the app sent, what Chromium answered) so the
//! Rune side can be tested headlessly, with no Chromium and no window. [`Recorder`] wraps any
//! engine and writes the same trace format, so a live run produces the history a test replays.
//!
//! A trace is JSON lines, one step each, in the order they happened:
//!
//! ```text
//! {"got":"Ready"}
//! {"sent":{"CreateTab":{"tab":1,"url":"https://example.com/"}}}
//! {"got":{"Url":[1,"https://example.com/"]}}
//! {"got":{"Title":[1,"Example Domain"]}}
//! ```
//!
//! `got` lines before the first `sent` arrive at start. Each `sent` line is the command the app
//! must send next, and the `got` lines after it are Chromium's answer to it.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::{Event, PageKey, PermissionSetting, SitePermission};

// ---- Commands, host calls and the Engine trait -------------------------------------------------

/// What an extension's popup opens over: it runs with that page's or that Space's logins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PopoverOver {
    /// The page of a tab on screen, which the popup sees as its current tab.
    Page(PageKey),
    /// The place of the page in a Space with none on screen (Settings, History, no tab), by the
    /// Space's jar. The popup's current tab is a blank one.
    Space(u64),
}

/// What the app asks Chromium to do: every call that changes what a page does, in the order the
/// app makes them. A trace holds these.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    /// A page in a normal space's cookie jar (`jar`: `lointain_core::JarId`, 0 the original
    /// profile). Added without raising [`TRACE_FORMAT`]: jar 0 is left out of a trace line, so
    /// older traces read the same and a first space's flow writes the same line as before.
    CreateTab {
        tab: PageKey,
        url: String,
        #[serde(default, skip_serializing_if = "is_original_jar")]
        jar: u64,
    },
    /// A tab in the private session: its own in-memory cookie jar and cache, shared only with
    /// the other private tabs of the same session, never with normal tabs or a later session.
    CreatePrivateTab { tab: PageKey, url: String },
    /// Ends the private session: its pages are closed already; its cookie jar is let go, so
    /// the next private tab starts a fresh one.
    EndPrivate,
    /// Lets a space's cookie jar go (its space was deleted or started afresh, and its pages
    /// are closed already): its cookies are deleted at once, and its folder at the next start.
    /// Jar 0, the original profile, only loses its cookies.
    DropJar(u64),
    Navigate { tab: PageKey, url: String },
    CloseTab(PageKey),
    Back(PageKey),
    Forward(PageKey),
    Reload(PageKey),
    FetchFavicon { tab: PageKey, url: String },
    /// Light (`Some(false)`) or dark (`Some(true)`) pages, or `None` to follow the Mac.
    SetColorScheme(Option<bool>),
    /// Whether Chromium offers to save passwords, in every space's jar.
    SavePasswords(bool),
    /// Pages asked for in a space's jar wait, but Lointain's own hidden ones, until it is released.
    HoldJar(u64),
    ReleaseJar(u64),
    /// Find in page: a new search (`next: false`), or the next or previous match of the same
    /// one. Empty text stops finding.
    Find { tab: PageKey, text: String, forward: bool, next: bool },
    /// Ends find in page and clears its highlights.
    StopFinding(PageKey),
    /// Gives a page the keyboard (after the bar closes, a tab opens or is picked).
    FocusPage(PageKey),
    /// Gives the browser window the keyboard (no page to give it to).
    FocusUi,
    /// Zoom in (1), out (-1) or back to 100% (0).
    Zoom { tab: PageKey, dir: i32 },
    Print(PageKey),
    DevTools(PageKey),
    /// Stops a loading page.
    Stop(PageKey),
    CancelDownload(u32),
    PauseDownload(u32),
    ResumeDownload(u32),
    /// Starts a download of `url` through `tab`'s host without navigating the page.
    StartDownload { tab: PageKey, url: String },
    /// Brings Lointain to the front (a link from another app).
    Activate,
    /// An extension's popup over a page, or over a Space with none on screen. [`Engine::open_popover`]
    /// sends it and says if it opened.
    OpenPopover { over: PopoverOver, url: String },
    ClosePopover,
    /// A Chrome DevTools Protocol command for page automation (`Runtime.evaluate`, `Input.*`,
    /// `Page.captureScreenshot`, …). Answered by [`Event::CdpResult`].
    Cdp { id: u64, tab: PageKey, method: String, params: String },
    /// Inspects origin-bound permissions and real site data (cookies + origin storage) for `tab`
    /// in its own RequestContext (normal or private).
    InspectSite { tab: PageKey, origin: String, url: String, req: u64 },
    /// Sets one origin-bound permission in `tab`'s RequestContext and reads back the real state.
    SetSitePermission {
        tab: PageKey,
        origin: String,
        permission: SitePermission,
        setting: PermissionSetting,
        req: u64,
    },
    /// Resets Camera, Microphone, Location and Notifications for `origin` in `tab`'s RequestContext.
    ResetSitePermissions { tab: PageKey, origin: String, req: u64 },
    /// Clears real cookies and origin-bound site storage for `origin` in `tab`'s RequestContext.
    ClearSiteData { tab: PageKey, origin: String, url: String, req: u64 },
    /// Asks whether `tab`'s page is busy (playing sound or video, using the camera or the
    /// microphone, or the source of a running download), before the app lets it go to sleep.
    /// Answered by [`Event::Busy`] with the same `req`. A page that cannot answer (a dialog
    /// holds it) sends nothing, and the app leaves it awake.
    ///
    /// Added without raising [`TRACE_FORMAT`]: an older build refuses a trace line with a
    /// command or an event it does not know, with the line's number; it does not misread it.
    AskBusy { tab: PageKey, req: u64 },
    /// Which of `jars` (other Spaces' cookie jars) hold a cookie for `url`'s origin: answered by
    /// [`Event::CookiesElsewhere`] with the same `req`. Only presence is read; jars whose
    /// profile no page has opened this session are not looked at. Added without raising
    /// [`TRACE_FORMAT`].
    CookiesElsewhere { tab: PageKey, url: String, jars: Vec<u64>, req: u64 },
    /// Whether `jar` holds at least one `HttpOnly` cookie for `url`'s origin: answered by
    /// [`Event::SessionCookies`] with the same `req`. Used by the agent egress gate.
    HasSessionCookies { tab: PageKey, url: String, jar: u64, req: u64 },
    /// Mutes (`true`) or unmutes (`false`) `tab`'s audio output in Chromium
    /// (`CefBrowserHost::SetAudioMuted`). Answered with no event.
    SetAudioMuted { tab: PageKey, muted: bool },
    /// The person closed `tab`, and Undo may bring it back: its live page goes on under the key
    /// `hold` (a [`crate::PageKey::Held`]), out of sight and muted, and is asked if it is busy.
    /// Answered as [`Command::AskBusy`] is, for `hold`. Then the app lets the page go
    /// ([`Command::CloseTab`] of `hold`) or gives it back ([`Command::PromoteTab`] from `hold`).
    /// Added without raising [`TRACE_FORMAT`], as `AskBusy` was.
    HoldTab { tab: PageKey, hold: PageKey, req: u64 },
    /// Gives a live page another key without reloading, preserving its WebContents, scroll
    /// position, navigation history, and DOM state: an ephemeral preview (`from`) made a real tab
    /// (`to`), or a closed tab's page brought back by Undo ([`Command::HoldTab`]).
    PromoteTab { from: PageKey, to: PageKey },
    /// Reads the true per-tab Chromium navigation history stack for `tab` (`Page.getNavigationHistory`).
    /// Answered by [`Event::NavHistory`] with the same `req`.
    NavHistory { tab: PageKey, req: u64 },
    /// Jumps directly to a specific entry in `tab`'s Chromium navigation stack
    /// (`Page.navigateToHistoryEntry`), preserving both back and forward history in the same tab.
    NavHistoryJump { tab: PageKey, entry_id: i32 },
    /// Executes a native Chromium context-menu command (`RunContextMenuCallback::cont`) for the
    /// active page context menu request `req`.
    PageMenuCommand { req: u64, command_id: i32 },
    /// Cancels the pending CEF context-menu callback for request `req` without executing a
    /// Chromium command.
    PageMenuCancel { req: u64 },
    /// Opens DevTools inspecting the DOM element at `(x, y)` (page DIPs) inside `tab`.
    InspectElement { tab: PageKey, x: i32, y: i32 },
}

/// The windows and settings around the pages: where the page window sits, the bar's overlay,
/// the window's own frame, and settings Chromium keeps (download folder, popup look, page keys).
/// The app sends these through the engine too, so a test sees them, but they are not in a
/// trace: they depend on the screen and the machine, not on the flow.
#[derive(Clone, Debug, PartialEq)]
pub enum Host {
    /// Shows this tab's page window at this rect of the browser window (`None`: no page), and
    /// with a split its partner's beside it. The first is the focused page (the popup's).
    Show(Option<PageKey>, [f64; 4], Option<(PageKey, [f64; 4])>),
    /// The command bar's window was put over the browser window, and takes the keys (`true`), or taken
    /// away.
    Overlay(u32, bool),
    /// Laid-out rect (`[x, y, w, h]` in browser-window top-left content points) of the open
    /// command bar or Find pill (`None` when closed), so scroll events outside the card pass
    /// through the full-window overlay to the Chromium page underneath.
    BarCardRect(Option<[f64; 4]>),
    /// An overlay window of the app's own was made: keeps it out of the Window menu, and a panel from
    /// taking the keys at a press on what types nothing. The app places it itself.
    DressOverlay(u32),
    /// Active bottom-left dodge zone `(tab, [x, y, w, h])` in browser-window top-left content
    /// coordinates while a hovered link status pill is visible (`None` when hidden). Used by
    /// AppKit `pointer_moved` to emit `Event::LinkStatusDodge` only on overlap transitions.
    StatusDodgeZone(Option<(PageKey, [f64; 4])>),
    /// Gives the keyboard to the agent's window: the person opened its card.
    AgentKeys(u32),
    /// What is drawn in this overlay window has moved: macOS takes its shadow again. It takes one by
    /// itself only when the window is shown or changes size.
    Reshadow(u32),
    /// The sidebar peek's window while it is up over the pages, for where the pointer is.
    PeekWindow(Option<u32>),
    /// Active hidden-sidebar auto-reveal hit zones (`Some(zone)` while sidebar is hidden, `None`
    /// while docked), used by AppKit `sendEvent:` for native edge trigger, input routing, page
    /// click dismissal, and reliable leave detection above live CEF child windows.
    PeekZone(Option<crate::pointer::PeekZone>),
    /// Makes visible page windows click-through (`true`) while a tab is dragged from the
    /// sidebar, so AppKit hit-testing (`windowNumberAtPoint:`) sees the browser window under
    /// the pointer instead of Chromium's child window.
    PagesIgnoreMouse(bool),
    /// A window of the app's own that page windows must not attach to.
    ExcludeFromParent(u32),
    /// Page windows attach to the key window, once it exists.
    ParentFromKeyWindowOnce,
    /// The pages agents' runs work in (all of them, each time): downloads refused, no window of
    /// their own, and nothing asked of the person while out of view. A page that leaves the
    /// list still saves nothing until the person clicks or types in it, or sends it somewhere.
    RunTabs(Vec<PageKey>),
    /// Moves the browser window (a restored place).
    SetWindowFrame([f64; 4]),
    CornerRadius(f64),
    /// What a new page shows until its site arrives (`None`: Chromium's white).
    LoadingColour(Option<[u8; 3]>),
    PopoverLook(crate::PopoverLook),
    PopoverLeft(bool),
    /// Sidebar button in window points, consumed by the next popup attempt.
    PopoverTile(crate::PopoverTile),
    DownloadDir(std::path::PathBuf),
    /// keys.toml's page side: (Windows key code, modifier bits, id).
    PageKeys(Vec<(i32, u32, String)>),
    /// Takes back the "open this link" handler from Chromium.
    ListenForUrls,
    /// Whether the sidebar zoom popover is currently open (sent only on open/close transitions
    /// so Escape and clicks on a focused CEF page can dismiss it without idle polling).
    ZoomPopoverOpen(bool),
    /// Whether the Back/Forward navigation history popover is currently open (sent only on
    /// open/close transitions so Escape and clicks on a focused CEF page can dismiss it).
    NavHistoryOpen(bool),
    /// The Back/Forward list's window while it is up over the pages, for where the pointer is.
    NavHistoryWindow(Option<u32>),
    /// Currently pinned tab keys (`Placement::Pinned`), sent only when the pinned set changes so
    /// CEF's synchronous navigation handlers can route outbound pinned-tab clicks to Link Preview
    /// without flashing or navigating the source page.
    PinnedTabs(Vec<PageKey>),
    /// Attaches a live CEF preview browser (`tab`) as a child of `host_window` (either the in-app
    /// Link Preview overlay or the standalone lightweight external window) at `rect` (top-left
    /// content-view coordinates of `host_window`) with bottom-rounded `corner_radius`.
    ShowPreview { host_window: u32, tab: Option<PageKey>, rect: [f64; 4], corner_radius: f64 },
    /// Shows (or hides) the standalone lightweight browser window for external macOS HTTP(S) URLs.
    QuickWindow(u32, Option<[f64; 4]>),
    /// Brings a specific Rune window to the front and gives it keyboard focus.
    FocusWindow(u32),
    /// Whether the lightweight Ctrl+Tab switcher is armed or visible (sent only on open/close
    /// transitions so AppKit Control-release and CEF key hooks run with zero idle polling).
    SwitcherActive(bool),
    /// While Chromium asks the person to confirm a change made from its hidden extension manager
    /// page (removing an extension), lays that page's window, invisible and deaf to the mouse,
    /// over the browser window and gives it the keys, so Chromium's own dialog shows centred over
    /// Lointain (`true`); then puts it back out of sight and gives the keys back (`false`).
    ManagerConsent(bool),
    /// The folder the hidden extension manager page's next file dialog answers with (Chromium's
    /// "Load unpacked" asks for one): the one the person picked in Lointain. `None` cancels any
    /// dialog it opens. Machine-specific, so not in a trace.
    ManagerFolder(Option<std::path::PathBuf>),
}

/// Chromium as the app sees it: commands out, events in, a few answers on the spot, and the
/// windows around the pages. The app calls nothing else in `lointain_engine` while it runs.
pub trait Engine {
    fn send(&mut self, command: Command);
    /// What Chromium reported since the last call.
    fn take_events(&mut self) -> Vec<Event>;
    /// Opens an extension's popup ([`Command::OpenPopover`]); false when it did not
    /// (the tab has no window yet, Chromium is not ready, or that popup was already open).
    fn open_popover(&mut self, over: PopoverOver, url: &str) -> bool;
    fn host(&mut self, call: Host);
    /// Chromium has started.
    fn ready(&self) -> bool;
    /// Creates tabs asked for before Chromium was ready; true when it made any.
    fn flush_pending(&mut self) -> bool;
    /// Lointain is the active app.
    fn app_active(&self) -> bool;
    /// This tab's page window has the keyboard.
    fn page_is_key(&self, tab: PageKey) -> bool;
    /// Seconds since a mouse button last went down in one of the app's windows, or None when none
    /// has. It tells a page that took the keys because the person clicked it from one Chromium
    /// focused by itself.
    fn pressed_ago(&self) -> Option<f64> {
        None
    }
    /// Consumes and returns true when the mouse release currently being handled belongs to the
    /// press whose mouse-down dismissed `url`'s popup panel.
    fn take_popover_dismissed_by_release(&self, _url: &str) -> bool {
        false
    }
    /// Whether a window of Lointain's lets the mouse through, for the live checks.
    fn ignores_mouse(&self, _window_number: u32) -> bool {
        false
    }
    /// A mouse button is down now.
    fn button_held(&self) -> bool {
        false
    }
    /// Where the pointer is now, in the browser window's top-left content coordinates, whatever
    /// window it is over: a window dragged by the hand cannot go by its own coordinates, which
    /// move with it. `None` where there is no window.
    fn pointer(&self) -> Option<[f32; 2]> {
        None
    }
    /// The browser window's frame on screen, top-left origin: the place to put it back to, so `None`
    /// in full screen and while minimized. For how large it is now, ask [`Engine::window_size`].
    fn window_frame(&self) -> Option<[f64; 4]>;
    /// How large the browser window is inside, in points, in full screen too.
    fn window_size(&self) -> Option<[f64; 2]> {
        self.window_frame().map(|[_, _, w, h]| [w, h])
    }
    /// The screens' usable areas, the main one first.
    fn screen_areas(&self) -> Vec<[f64; 4]>;
    /// Whether the host OS is currently in dark appearance (`[pages] scheme = "system"`).
    fn system_dark(&self) -> bool {
        false
    }
    /// Whether the app may open the Mac's own dialogs (Load unpacked's folder picker): only
    /// the real app. A replay answers no, so `cargo test` never opens one.
    fn shows_dialogs(&self) -> bool {
        false
    }
    /// Writes every profile's cookies to disk now (the app is quitting). A replay has none.
    fn flush_cookies(&mut self) {}
}

/// The real Chromium: each command is the same call into this crate the app made before.
#[derive(Default)]
pub struct Cef;

impl Engine for Cef {
    fn send(&mut self, command: Command) {
        match command {
            Command::CreateTab { tab, url, jar } => crate::create_tab_in_jar(tab, &url, jar),
            Command::CreatePrivateTab { tab, url } => crate::create_private_tab(tab, &url),
            Command::EndPrivate => crate::end_private(),
            Command::DropJar(jar) => crate::drop_jar(jar),
            Command::Navigate { tab, url } => {
                crate::person_acted(tab);
                crate::navigate(tab, &url)
            }
            Command::CloseTab(tab) => crate::close_tab(tab),
            Command::Back(tab) => {
                crate::person_acted(tab);
                crate::back(tab)
            }
            Command::Forward(tab) => {
                crate::person_acted(tab);
                crate::forward(tab)
            }
            Command::Reload(tab) => {
                crate::person_acted(tab);
                crate::reload(tab)
            }
            Command::FetchFavicon { tab, url } => crate::fetch_favicon(tab, &url),
            Command::SetColorScheme(dark) => crate::set_color_scheme(dark),
            Command::SavePasswords(on) => crate::set_save_passwords(on),
            Command::HoldJar(jar) => crate::hold_jar(jar),
            Command::ReleaseJar(jar) => crate::release_jar(jar),
            Command::Find { tab, text, forward, next } => crate::find(tab, &text, forward, next),
            Command::StopFinding(tab) => crate::stop_finding(tab),
            Command::FocusPage(tab) => {
                crate::bench::focus_asked(Some(tab));
                crate::focus_page(tab);
            }
            Command::FocusUi => {
                crate::bench::focus_asked(None);
                crate::focus_ui();
            }
            Command::Zoom { tab, dir } => crate::zoom(tab, dir),
            Command::Print(tab) => crate::print(tab),
            Command::DevTools(tab) => crate::dev_tools(tab),
            Command::Stop(tab) => crate::stop(tab),
            Command::CancelDownload(id) => crate::cancel_download(id),
            Command::PauseDownload(id) => crate::pause_download(id),
            Command::ResumeDownload(id) => crate::resume_download(id),
            Command::StartDownload { tab, url } => crate::start_download(tab, &url),
            Command::Activate => crate::activate(),
            // The app opens popups with `Engine::open_popover`, which answers; this arm is for a
            // trace played into Chromium, where the answer is not checked (no extension loaded).
            Command::OpenPopover { over, url } => {
                crate::open_popover(over, &url);
            }
            Command::ClosePopover => crate::close_popover(),
            Command::Cdp { id, tab, method, params } => crate::send_cdp(id, tab, &method, &params),
            Command::InspectSite { tab, origin, url, req } => crate::inspect_site(tab, &origin, &url, req),
            Command::SetSitePermission { tab, origin, permission, setting, req } => {
                crate::set_site_permission(tab, &origin, permission, setting, req);
            }
            Command::ResetSitePermissions { tab, origin, req } => crate::reset_site_permissions(tab, &origin, req),
            Command::ClearSiteData { tab, origin, url, req } => crate::clear_site_data(tab, &origin, &url, req),
            Command::AskBusy { tab, req } => crate::ask_busy(tab, req),
            Command::CookiesElsewhere { tab, url, jars, req } => crate::site_cdp::cookies_elsewhere(tab, &url, &jars, req),
            Command::HasSessionCookies { tab, url, jar, req } => crate::site_cdp::has_session_cookies(tab, &url, jar, req),
            Command::SetAudioMuted { tab, muted } => crate::set_audio_muted(tab, muted),
            Command::HoldTab { tab, hold, req } => crate::hold_tab(tab, hold, req),
            Command::PromoteTab { from, to } => crate::promote_tab(from, to),
            Command::NavHistory { tab, req } => crate::nav_history(tab, req),
            Command::NavHistoryJump { tab, entry_id } => crate::nav_history_jump(tab, entry_id),
            Command::PageMenuCommand { req, command_id } => crate::page_menu_command(req, command_id),
            Command::PageMenuCancel { req } => crate::page_menu_cancel(req),
            Command::InspectElement { tab, x, y } => crate::inspect_element(tab, x, y),
        }
    }

    fn open_popover(&mut self, over: PopoverOver, url: &str) -> bool {
        crate::open_popover(over, url)
    }

    fn host(&mut self, call: Host) {
        match call {
            Host::Show(tab, rect, partner) => crate::show(tab, rect, partner),
            Host::Overlay(n, visible) => crate::overlay(n, visible),
            Host::BarCardRect(rect) => crate::set_bar_card_rect(rect),
            Host::DressOverlay(n) => crate::dress_overlay(n),
            Host::StatusDodgeZone(zone) => crate::set_status_dodge_zone(zone),
            Host::AgentKeys(n) => crate::agent_keys(n),
            Host::Reshadow(n) => crate::reshadow(n),
            Host::PeekWindow(n) => crate::set_peek_window(n),
            Host::PeekZone(zone) => crate::set_peek_zone(zone),
            Host::PagesIgnoreMouse(ignore) => crate::set_pages_ignore_mouse(ignore),
            Host::ExcludeFromParent(n) => crate::exclude_from_parent(n),
            Host::ParentFromKeyWindowOnce => crate::set_parent_from_key_window_once(),
            Host::SetWindowFrame(r) => crate::set_window_frame(r),
            Host::CornerRadius(r) => crate::set_corner_radius(r),
            Host::LoadingColour(c) => crate::loading::set_loading_colour(c),
            Host::PopoverLook(l) => crate::set_popover_look(l),
            Host::PopoverLeft(left) => crate::set_popover_left(left),
            Host::PopoverTile(rect) => crate::popover::set_next_tile(rect),
            Host::DownloadDir(d) => crate::set_download_dir(d),
            Host::PageKeys(t) => crate::set_page_keys(t),
            Host::ListenForUrls => crate::listen_for_urls(),
            Host::ZoomPopoverOpen(open) => crate::set_zoom_popover_open(open),
            Host::NavHistoryOpen(open) => crate::set_nav_history_open(open),
            Host::NavHistoryWindow(n) => crate::set_nav_history_window(n),
            Host::PinnedTabs(tabs) => crate::set_pinned_tabs(tabs),
            Host::ShowPreview { host_window, tab, rect, corner_radius } => {
                crate::show_preview(host_window, tab, rect, corner_radius);
            }
            Host::QuickWindow(n, rect) => crate::quick_window(n, rect),
            Host::FocusWindow(n) => crate::focus_window(n),
            Host::SwitcherActive(active) => crate::set_switcher_active(active),
            Host::ManagerConsent(on) => crate::manager_consent(on),
            Host::ManagerFolder(folder) => crate::set_manager_folder(folder),
            Host::RunTabs(tabs) => crate::set_run_tabs(tabs),
        }
    }

    fn ready(&self) -> bool {
        crate::ready()
    }

    fn flush_pending(&mut self) -> bool {
        crate::flush_pending()
    }

    fn flush_cookies(&mut self) {
        crate::flush_cookies()
    }

    fn app_active(&self) -> bool {
        crate::app_active()
    }

    fn page_is_key(&self, tab: PageKey) -> bool {
        crate::page_is_key(tab)
    }

    fn pressed_ago(&self) -> Option<f64> {
        crate::pressed_ago()
    }

    fn take_popover_dismissed_by_release(&self, url: &str) -> bool {
        crate::take_popover_dismissed_by_release(url)
    }

    fn pointer(&self) -> Option<[f32; 2]> {
        crate::pointer_at()
    }

    fn button_held(&self) -> bool {
        crate::button_held()
    }

    fn ignores_mouse(&self, window_number: u32) -> bool {
        crate::ignores_mouse(window_number)
    }

    fn window_frame(&self) -> Option<[f64; 4]> {
        crate::window_frame()
    }

    fn window_size(&self) -> Option<[f64; 2]> {
        crate::window_size()
    }

    fn screen_areas(&self) -> Vec<[f64; 4]> {
        crate::screen_areas()
    }

    fn system_dark(&self) -> bool {
        crate::system_dark()
    }

    fn shows_dialogs(&self) -> bool {
        true
    }

    fn take_events(&mut self) -> Vec<Event> {
        crate::take_events()
    }
}

// ---- Trace format and Replay -------------------------------------------------------------------

/// One line of a trace.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    Sent(Command),
    Got(Event),
}

/// The trace format this build writes and reads. A trace says its format on a `{"format":N}`
/// line before its steps; one with none is format 1. Raise it when a change would make an
/// older build misread a trace (a field it would drop or read wrongly), not for an added field
/// with a default, which older traces read as before.
pub const TRACE_FORMAT: u32 = 1;

fn is_original_jar(jar: &u64) -> bool {
    *jar == 0
}

/// The line a trace starts with.
pub fn format_line() -> String {
    format!("{{\"format\":{TRACE_FORMAT}}}")
}

/// Reads a trace: one [`Step`] per line, blank lines and `#` comments skipped. A trace in a
/// newer format than [`TRACE_FORMAT`] is refused, not misread.
pub fn parse_trace(text: &str) -> Result<Vec<Step>, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Format {
        format: u32,
    }
    let mut steps = Vec::new();
    for (i, l) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#')) {
        if let Ok(f) = serde_json::from_str::<Format>(l) {
            if f.format > TRACE_FORMAT {
                return Err(format!("line {}: trace format {} is newer than this build reads ({TRACE_FORMAT})", i + 1, f.format));
            }
            continue;
        }
        steps.push(serde_json::from_str(l).map_err(|e| format!("line {}: {e}", i + 1))?);
    }
    Ok(steps)
}

pub fn read_trace(path: &Path) -> Result<Vec<Step>, String> {
    parse_trace(&std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?)
}

/// A command the app sent that the trace did not expect next.
#[derive(Clone, Debug, PartialEq)]
pub struct Mismatch {
    /// The `sent` step the trace expected, or `None` past the trace's end.
    pub expected: Option<Command>,
    pub got: Command,
}

/// Chromium played back from a trace. A command that matches the trace's next `sent` step
/// releases the `got` steps after it; any other command is kept as a [`Mismatch`] and moves
/// nothing, so a test sees exactly where the app went off script.
pub struct Replay {
    steps: Vec<Step>,
    /// Index of the next step not yet played.
    cursor: usize,
    queue: VecDeque<Event>,
    pub sent: Vec<Command>,
    pub mismatches: Vec<Mismatch>,
    /// The window and settings calls the app made, in order (not part of the trace).
    pub host: Vec<Host>,
    /// What the on-the-spot answers say. A test changes it to play focus or a window size.
    pub world: World,
    /// `Ready` was handed to the app.
    ready: bool,
    /// How many times the app asked for every profile's cookies to be written (at quit).
    pub cookies_flushed: usize,
}

/// The answers a [`Replay`] gives on the spot, as a test sets them.
#[derive(Clone, Debug)]
pub struct World {
    /// Lointain is the active app (default yes).
    pub app_active: bool,
    /// The tab whose page window has the keyboard.
    pub key_page: Option<PageKey>,
    /// The browser window's frame; `None` (default) as when there is no window.
    pub window_frame: Option<[f64; 4]>,
    /// The browser window's size in full screen, where it has no `window_frame` (default: not in it).
    pub full_screen: Option<[f64; 2]>,
    pub screens: Vec<[f64; 4]>,
    /// What [`Engine::open_popover`] answers (default yes).
    pub popover_opens: bool,
    /// Whether the host OS is in dark appearance (default false).
    pub system_dark: bool,
    /// What [`Engine::pressed_ago`] answers (default None: no button pressed).
    pub pressed_ago: Option<f64>,
    /// Popup URL dismissed by the mouse-down currently being released (default None).
    pub popover_dismissed_url: Option<String>,
    /// What [`Engine::button_held`] answers (default no).
    pub button_held: bool,
}

impl Default for World {
    fn default() -> World {
        World { app_active: true, key_page: None, window_frame: None, full_screen: None, screens: vec![], popover_opens: true, system_dark: false, pressed_ago: None, popover_dismissed_url: None, button_held: false }
    }
}

impl Replay {
    pub fn new(steps: Vec<Step>) -> Replay {
        let mut r = Replay { steps, cursor: 0, queue: VecDeque::new(), sent: vec![], mismatches: vec![], host: vec![], world: World::default(), ready: false, cookies_flushed: 0 };
        r.release();
        r
    }

    /// Queues the `got` steps from the cursor up to the next `sent` step.
    fn release(&mut self) {
        while let Some(Step::Got(e)) = self.steps.get(self.cursor) {
            self.queue.push_back(e.clone());
            self.cursor += 1;
        }
    }

    /// The command the trace expects next, if any.
    pub fn expected(&self) -> Option<&Command> {
        match self.steps.get(self.cursor) {
            Some(Step::Sent(c)) => Some(c),
            _ => None,
        }
    }

    /// Every step played and every event taken.
    pub fn finished(&self) -> bool {
        self.cursor == self.steps.len() && self.queue.is_empty()
    }

    /// Hands the app an event the trace does not hold, at its next poll: what a test plays
    /// that only the Mac or a person makes happen (a page taking focus, a popup closed by a click).
    pub fn deliver(&mut self, e: Event) {
        self.queue.push_back(e);
    }

    /// A replay to hand the app as its engine, and a handle the test keeps to read what the
    /// app sent.
    pub fn shared(steps: Vec<Step>) -> (Box<dyn Engine>, Rc<RefCell<Replay>>) {
        let r = Rc::new(RefCell::new(Replay::new(steps)));
        (Box::new(SharedReplay(r.clone())), r)
    }
}

struct SharedReplay(Rc<RefCell<Replay>>);

/// `LOINTAIN_REPLAY_SCRIPT=<dir>`: when a test's app goes away (passing or not), what it sent is
/// written to `<dir>/<test name>.jsonl`, the script `lointain --record-trace` turns into a trace.
/// The folder is made if missing; a test that builds several apps gets `<test name>-2.jsonl` and
/// so on for the second and later. A failed write says so.
impl Drop for SharedReplay {
    fn drop(&mut self) {
        thread_local! {
            static APPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        }
        let Some(dir) = std::env::var_os("LOINTAIN_REPLAY_SCRIPT").filter(|d| !d.is_empty()) else { return };
        let name = std::thread::current().name().unwrap_or("replay").rsplit("::").next().unwrap_or("replay").to_string();
        let n = APPS.with(|a| {
            a.set(a.get() + 1);
            a.get()
        });
        let file = Path::new(&dir).join(if n == 1 { format!("{name}.jsonl") } else { format!("{name}-{n}.jsonl") });
        let lines: String = self.0.borrow().sent.iter().filter_map(|c| serde_json::to_string(&Step::Sent(c.clone())).ok()).map(|l| l + "\n").collect();
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&file, lines)) {
            eprintln!("LOINTAIN_REPLAY_SCRIPT: could not write {}: {e}", file.display());
        }
    }
}

impl Engine for SharedReplay {
    fn send(&mut self, command: Command) {
        self.0.borrow_mut().send(command)
    }

    fn take_events(&mut self) -> Vec<Event> {
        self.0.borrow_mut().take_events()
    }

    fn open_popover(&mut self, over: PopoverOver, url: &str) -> bool {
        self.0.borrow_mut().open_popover(over, url)
    }

    fn host(&mut self, call: Host) {
        self.0.borrow_mut().host(call)
    }

    fn ready(&self) -> bool {
        self.0.borrow().ready()
    }

    fn flush_pending(&mut self) -> bool {
        self.0.borrow_mut().flush_pending()
    }

    fn app_active(&self) -> bool {
        self.0.borrow().app_active()
    }

    fn page_is_key(&self, tab: PageKey) -> bool {
        self.0.borrow().page_is_key(tab)
    }

    fn pressed_ago(&self) -> Option<f64> {
        self.0.borrow().pressed_ago()
    }

    fn take_popover_dismissed_by_release(&self, url: &str) -> bool {
        let mut r = self.0.borrow_mut();
        if r.world.popover_dismissed_url.as_deref() == Some(url) {
            r.world.popover_dismissed_url = None;
            true
        } else {
            false
        }
    }

    fn pointer(&self) -> Option<[f32; 2]> {
        self.0.borrow().pointer()
    }

    fn button_held(&self) -> bool {
        self.0.borrow().world.button_held
    }

    fn window_frame(&self) -> Option<[f64; 4]> {
        self.0.borrow().window_frame()
    }

    fn window_size(&self) -> Option<[f64; 2]> {
        self.0.borrow().window_size()
    }

    fn screen_areas(&self) -> Vec<[f64; 4]> {
        self.0.borrow().screen_areas()
    }

    fn system_dark(&self) -> bool {
        self.0.borrow().system_dark()
    }

    fn shows_dialogs(&self) -> bool {
        self.0.borrow().shows_dialogs()
    }

    fn flush_cookies(&mut self) {
        self.0.borrow_mut().flush_cookies()
    }
}

impl Engine for Replay {
    fn flush_cookies(&mut self) {
        self.cookies_flushed += 1;
    }

    fn send(&mut self, command: Command) {
        self.sent.push(command.clone());
        if self.expected() == Some(&command) {
            self.cursor += 1;
            self.release();
        } else {
            self.mismatches.push(Mismatch { expected: self.expected().cloned(), got: command });
        }
    }

    fn take_events(&mut self) -> Vec<Event> {
        let events: Vec<Event> = self.queue.drain(..).collect();
        self.ready |= events.contains(&Event::Ready);
        events
    }

    fn open_popover(&mut self, over: PopoverOver, url: &str) -> bool {
        self.send(Command::OpenPopover { over, url: url.to_string() });
        self.world.popover_opens
    }

    fn host(&mut self, call: Host) {
        self.host.push(call);
    }

    fn ready(&self) -> bool {
        self.ready
    }

    fn flush_pending(&mut self) -> bool {
        false
    }

    fn app_active(&self) -> bool {
        self.world.app_active
    }

    fn page_is_key(&self, tab: PageKey) -> bool {
        self.world.key_page == Some(tab)
    }

    fn pressed_ago(&self) -> Option<f64> {
        self.world.pressed_ago
    }

    fn take_popover_dismissed_by_release(&self, url: &str) -> bool {
        self.world.popover_dismissed_url.as_deref() == Some(url)
    }

    fn window_frame(&self) -> Option<[f64; 4]> {
        self.world.window_frame
    }

    fn window_size(&self) -> Option<[f64; 2]> {
        self.world.full_screen.or(self.world.window_frame.map(|[_, _, w, h]| [w, h]))
    }

    fn screen_areas(&self) -> Vec<[f64; 4]> {
        self.world.screens.clone()
    }

    fn system_dark(&self) -> bool {
        self.world.system_dark
    }

    fn button_held(&self) -> bool {
        self.world.button_held
    }
}

// ---- Live recorder and trace checker -----------------------------------------------------------

/// Wraps an engine and writes every command and event to a trace, as they pass.
pub struct Recorder<E> {
    inner: E,
    out: Box<dyn Write>,
    /// A write already failed (and said so once).
    failed: bool,
}

impl<E: Engine> Recorder<E> {
    pub fn new(inner: E, out: Box<dyn Write>) -> Recorder<E> {
        let mut r = Recorder { inner, out, failed: false };
        r.write_line(&format_line());
        r
    }

    fn write(&mut self, step: &Step) {
        // Favicon pixels are large and say nothing about the flow: leave them out of the trace.
        if matches!(step, Step::Got(Event::FaviconRgba(..))) {
            return;
        }
        let Ok(line) = serde_json::to_string(step) else { return };
        self.write_line(&line);
    }

    fn write_line(&mut self, line: &str) {
        if let Err(e) = writeln!(self.out, "{line}").and_then(|_| self.out.flush())
            && !std::mem::replace(&mut self.failed, true)
        {
            eprintln!("lointain: the trace is incomplete from here, a write failed: {e}");
        }
    }
}

impl<E: Engine> Engine for Recorder<E> {
    fn send(&mut self, command: Command) {
        self.write(&Step::Sent(command.clone()));
        self.inner.send(command);
    }

    fn take_events(&mut self) -> Vec<Event> {
        let events = self.inner.take_events();
        for e in &events {
            self.write(&Step::Got(e.clone()));
        }
        events
    }

    // The trace keeps the attempt: the app sent it whatever Chromium answered, and a replay
    // answers from its `World` (`popover_opens`), as it does any on-the-spot answer.
    fn open_popover(&mut self, over: PopoverOver, url: &str) -> bool {
        self.write(&Step::Sent(Command::OpenPopover { over, url: url.to_string() }));
        self.inner.open_popover(over, url)
    }

    // Window and settings calls and the on-the-spot answers are not in a trace.
    fn host(&mut self, call: Host) {
        self.inner.host(call)
    }

    fn ready(&self) -> bool {
        self.inner.ready()
    }

    fn flush_pending(&mut self) -> bool {
        self.inner.flush_pending()
    }

    fn app_active(&self) -> bool {
        self.inner.app_active()
    }

    fn page_is_key(&self, tab: PageKey) -> bool {
        self.inner.page_is_key(tab)
    }

    fn pressed_ago(&self) -> Option<f64> {
        self.inner.pressed_ago()
    }

    fn take_popover_dismissed_by_release(&self, url: &str) -> bool {
        self.inner.take_popover_dismissed_by_release(url)
    }

    fn pointer(&self) -> Option<[f32; 2]> {
        self.inner.pointer()
    }

    fn button_held(&self) -> bool {
        self.inner.button_held()
    }

    fn ignores_mouse(&self, window_number: u32) -> bool {
        self.inner.ignores_mouse(window_number)
    }

    fn window_frame(&self) -> Option<[f64; 4]> {
        self.inner.window_frame()
    }

    fn window_size(&self) -> Option<[f64; 2]> {
        self.inner.window_size()
    }

    fn screen_areas(&self) -> Vec<[f64; 4]> {
        self.inner.screen_areas()
    }

    fn system_dark(&self) -> bool {
        self.inner.system_dark()
    }

    fn shows_dialogs(&self) -> bool {
        self.inner.shows_dialogs()
    }

    fn flush_cookies(&mut self) {
        self.inner.flush_cookies()
    }
}

/// The live engine: [`Cef`], recorded to the file `LOINTAIN_TRACE` names when it is set. The
/// file must not exist yet, so a second run never overwrites a trace. A trace holds every
/// address visited, every page title, the text typed into find, downloads' local paths (with
/// the home folder's name) and extension ids: check it before committing it.
pub fn live() -> Box<dyn Engine> {
    match std::env::var_os("LOINTAIN_TRACE").filter(|v| !v.is_empty()) {
        Some(path) => match std::fs::File::create_new(&path) {
            Ok(f) => Box::new(Recorder::new(Cef, Box::new(std::io::BufWriter::new(f)))),
            Err(e) => {
                eprintln!("lointain: cannot write trace {}: {e}", Path::new(&path).display());
                Box::new(Cef)
            }
        },
        None => Box::new(Cef),
    }
}

/// Events a trace check does not ask for: they come from a window being shown and clicked,
/// and the check keeps every window hidden.
pub fn window_only(e: &Event) -> bool {
    matches!(
        e,
        Event::PageFocused(_)
            | Event::Peek(_)
            | Event::ZoomDismiss
            | Event::NavHistoryDismiss
            | Event::CommandHeld { .. }
            | Event::ZoomMenu { .. }
            | Event::LinkPreviewEscape { .. }
            | Event::LinkStatus { .. }
            | Event::LinkStatusDodge { .. }
            | Event::PageContextMenu(..)
            | Event::PageContextMenuDismiss { .. }
    )
}

/// Where a trace check stopped: the event Chromium did not send (in time).
#[derive(Debug, Clone, PartialEq)]
pub struct Missing {
    /// The command it answers (`None`: what arrives before the first command).
    pub after: Option<Command>,
    pub expected: Event,
}

/// What a trace check found. `missing` is `None` when every event of the trace came back.
#[derive(Debug, Default)]
pub struct CheckReport {
    pub missing: Option<Missing>,
    /// An event that means trouble (a failed load, a crash) which came between the trace's
    /// events but is not in the trace. The check fails on it: it is never noise.
    pub trouble: Option<Event>,
    /// Everything the engine sent, in order, including events the trace does not have.
    pub received: Vec<Event>,
}

impl Command {
    /// Chromium answers this command with no event (focus, zoom, the colour scheme, a favicon,
    /// whose pixels a trace leaves out, ...): a trace check can send it but not check it.
    pub fn has_no_answer(&self) -> bool {
        !matches!(
            self,
            Command::CreateTab { .. }
                | Command::CreatePrivateTab { .. }
                | Command::Navigate { .. }
                | Command::CloseTab(_)
                | Command::Back(_)
                | Command::Forward(_)
                | Command::Reload(_)
                | Command::Find { .. }
                | Command::Stop(_)
                | Command::Cdp { .. }
                | Command::InspectSite { .. }
                | Command::SetSitePermission { .. }
                | Command::ResetSitePermissions { .. }
                | Command::ClearSiteData { .. }
                | Command::AskBusy { .. }
                | Command::HoldTab { .. }
                | Command::CookiesElsewhere { .. }
                | Command::HasSessionCookies { .. }
                | Command::NavHistory { .. }
                | Command::NavHistoryJump { .. }
                | Command::Zoom { .. }
        )
    }
}

/// The commands in a trace that Chromium answers with no event ([`Command::has_no_answer`]),
/// by kind, with how many times each was sent, so a trace check names what it did not check.
/// By kind, not by place: a zoom before a page load is no more checked than one after it.
pub fn unanswered(steps: &[Step]) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for s in steps {
        let Step::Sent(c) = s else { continue };
        if !c.has_no_answer() {
            continue;
        }
        let kind = match serde_json::to_value(c) {
            Ok(serde_json::Value::String(k)) => k,
            Ok(serde_json::Value::Object(m)) => m.keys().next().cloned().unwrap_or_default(),
            _ => continue,
        };
        match out.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, n)) => *n += 1,
            None => out.push((kind, 1)),
        }
    }
    out
}

/// The other side of [`Replay`]: plays a trace's commands into a real engine, and checks that
/// its events still come back. Each command is sent once the events before it have arrived.
/// The trace's events must arrive in their order; events between them are allowed (Chromium
/// sends a title twice, or a focus event), since a stricter rule fails on noise. `turn` lets
/// the engine work (pump Chromium) between polls; each answer gets `timeout` to arrive.
pub fn check(steps: &[Step], engine: &mut dyn Engine, mut turn: impl FnMut(), timeout: std::time::Duration) -> CheckReport {
    let mut report = CheckReport::default();
    let mut seen = 0; // events of `received` already matched or skipped
    let mut after = None;
    let mut i = 0;
    while i < steps.len() {
        match &steps[i] {
            Step::Sent(c) => {
                // Only commands that elicit an answer create a causality boundary. Fire-and-forget
                // commands (`has_no_answer()`, e.g. `SetColorScheme` before `Ready` or `FocusPage`
                // right after `CreateTab` in `open-page-live.jsonl`) must not discard queued events
                // such as startup `Ready` or an already-arrived `Loading` from the preceding command.
                if !c.has_no_answer() {
                    report.received.extend(engine.take_events().into_iter().filter(|e| !matches!(e, Event::FaviconRgba(..))));
                    if let Some(bad) = report.received[seen..].iter().find(|e| matches!(e, Event::LoadFailed(..) | Event::Crashed(_))) {
                        report.trouble = Some(bad.clone());
                        return report;
                    }
                    seen = report.received.len();
                }
                engine.send(c.clone());
                after = Some(c.clone());
            }
            Step::Got(want) if window_only(want) => {}
            // App-initiated `CloseTab` silences the closing page so live Chromium no longer echoes
            // `Event::Closed(k)` (except internal singletons `PageKey::Sweeper` and `PageKey::Manager`). Recorded
            // traces that predate silencing still keep their `Closed` line unedited.
            Step::Got(Event::Closed(k))
                if matches!(after, Some(Command::CloseTab(t)) if t == *k)
                    && !k.is_hidden_helper() => {}
            // Non-final Find progress (`last: false`) is timing-dependent in Chromium's PDFium
            // plugin (under load it can skip `count: 0, last: false` and emit the final match
            // directly). When the trace checks the final `last: true` result for the same tab
            // before the next command, don't fail on a skipped intermediate progress frame.
            Step::Got(Event::Found { tab, last: false, .. })
                if steps[i + 1..]
                    .iter()
                    .take_while(|s| matches!(s, Step::Got(_)))
                    .any(|s| matches!(s, Step::Got(Event::Found { tab: t, last: true, .. }) if t == tab)) => {}
            Step::Got(want) => {
                let start = std::time::Instant::now();
                loop {
                    if let Some(at) = report.received[seen..].iter().position(|e| e == want) {
                        if let Some(bad) = report.received[seen..seen + at].iter().find(|e| matches!(e, Event::LoadFailed(..) | Event::Crashed(_))) {
                            report.trouble = Some(bad.clone());
                            return report;
                        }
                        seen += at + 1;
                        break;
                    }
                    if start.elapsed() > timeout {
                        report.missing = Some(Missing { after, expected: want.clone() });
                        return report;
                    }
                    turn();
                    report.received.extend(engine.take_events().into_iter().filter(|e| !matches!(e, Event::FaviconRgba(..))));
                }
            }
        }
        i += 1;
    }
    // A failed load or a crash after the trace's last event is trouble too: look a moment more.
    let start = std::time::Instant::now();
    while start.elapsed() < timeout.min(std::time::Duration::from_secs(1)) {
        turn();
        report.received.extend(engine.take_events().into_iter().filter(|e| !matches!(e, Event::FaviconRgba(..))));
    }
    if let Some(bad) = report.received[seen..].iter().find(|e| matches!(e, Event::LoadFailed(..) | Event::Crashed(_))) {
        report.trouble = Some(bad.clone());
    }
    report
}

/// The tab whose page this command starts loading, if it starts a load.
fn starts_load(c: &Command) -> Option<PageKey> {
    match c {
        Command::CreateTab { tab, .. } | Command::CreatePrivateTab { tab, .. } | Command::Navigate { tab, .. } | Command::Back(tab) | Command::Forward(tab) | Command::Reload(tab) => Some(*tab),
        _ => None,
    }
}

/// A trace [`record`] made, and what went wrong while making it. A trace with problems is not
/// one to commit: it holds a failed or unfinished load the app would be tested against.
#[derive(Debug, Default)]
pub struct Recording {
    pub steps: Vec<Step>,
    pub problems: Vec<String>,
}

/// Writes a trace from a real engine: sends `commands` in order and keeps what comes back.
/// It waits for `Ready` first. After a command that starts a load, it waits for that tab's
/// load to end (`Loading` with `loading: false`); after any command it then waits until no
/// event has come for `quiet`. All within `max` per command, so every answer lands after the
/// command it answers. A load that fails (`LoadFailed`) or does not end in time is a problem.
/// `turn` lets the engine work between polls. With the hidden Chromium of the trace check this
/// records a flow with no window and no focus taken; the replay test then proves the app sends
/// these commands.
pub fn record(commands: &[Command], engine: &mut dyn Engine, turn: impl FnMut(), quiet: std::time::Duration, max: std::time::Duration) -> Recording {
    record_expecting(commands, engine, turn, quiet, max, None)
}

/// [`record`], for a flow that means to fail one load (an address nothing answers): a
/// `LoadFailed` of `failing_url` is kept as Chromium's answer, not a problem. Any other failed
/// load, and a load that never ends, still is one.
pub fn record_expecting(commands: &[Command], engine: &mut dyn Engine, mut turn: impl FnMut(), quiet: std::time::Duration, max: std::time::Duration, failing_url: Option<&str>) -> Recording {
    struct Wait {
        ready: bool,
        load: Option<PageKey>,
    }
    #[allow(clippy::too_many_arguments)]
    fn settle(rec: &mut Recording, engine: &mut dyn Engine, turn: &mut impl FnMut(), mut wait: Wait, after: &str, quiet: std::time::Duration, max: std::time::Duration, failing_url: Option<&str>) {
        let start = std::time::Instant::now();
        let mut last = start;
        while start.elapsed() < max && (!wait.ready || wait.load.is_some() || last.elapsed() < quiet) {
            turn();
            for e in engine.take_events() {
                match &e {
                    Event::FaviconRgba(..) => continue,
                    Event::Ready => wait.ready = true,
                    Event::Loading { tab, loading: false, .. } if wait.load == Some(*tab) => wait.load = None,
                    Event::LoadFailed(tab, url) if failing_url != Some(url.as_str()) => rec.problems.push(format!("after {after}: tab {tab} failed to load {url}")),
                    _ => {}
                }
                last = std::time::Instant::now();
                rec.steps.push(Step::Got(e));
            }
        }
        if !wait.ready {
            rec.problems.push(format!("Chromium did not start within {}s", max.as_secs_f64()));
        }
        if let Some(tab) = wait.load {
            rec.problems.push(format!("after {after}: tab {tab}'s load did not end within {}s", max.as_secs_f64()));
        }
    }
    let mut rec = Recording::default();
    settle(&mut rec, engine, &mut turn, Wait { ready: false, load: None }, "start", quiet, max, failing_url);
    for c in commands {
        rec.steps.push(Step::Sent(c.clone()));
        engine.send(c.clone());
        let after = serde_json::to_string(c).unwrap_or_default();
        settle(&mut rec, engine, &mut turn, Wait { ready: true, load: starts_load(c) }, &after, quiet, max, failing_url);
    }
    rec
}

// ---- Tests -------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use crate::tab_page as tab;
    use super::*;

    const TRACE: &str = r#"
# an open-page flow
{"got":"Ready"}
{"sent":{"CreateTab":{"tab":1,"url":"https://example.com/"}}}
{"got":{"Url":[1,"https://example.com/"]}}
{"got":{"Title":[1,"Example Domain"]}}
{"sent":{"Reload":1}}
{"got":{"Loading":{"tab":1,"loading":false,"back":false,"forward":false}}}
"#;

    fn create() -> Command {
        Command::CreateTab { tab: tab(1), url: "https://example.com/".into(), jar: 0 }
    }

    #[test]
    fn events_before_the_first_command_arrive_at_start() {
        let mut r = Replay::new(parse_trace(TRACE).unwrap());
        assert_eq!(r.take_events(), vec![Event::Ready]);
        assert_eq!(r.take_events(), vec![]);
        assert_eq!(r.expected(), Some(&create()));
    }

    #[test]
    fn the_expected_command_releases_exactly_its_answer_in_order() {
        let mut r = Replay::new(parse_trace(TRACE).unwrap());
        r.take_events();
        r.send(create());
        assert_eq!(r.take_events(), vec![Event::Url(tab(1), "https://example.com/".into()), Event::Title(tab(1), "Example Domain".into())]);
        assert!(!r.finished());
        r.send(Command::Reload(tab(1)));
        assert!(!r.finished(), "not finished while an answer waits to be taken");
        assert_eq!(r.take_events(), vec![Event::Loading { tab: tab(1), loading: false, back: false, forward: false, secure: false }]);
        assert!(r.finished(), "every step played");
        assert!(r.mismatches.is_empty());
    }

    #[test]
    fn an_unexpected_command_is_a_mismatch_and_moves_nothing() {
        let mut r = Replay::new(parse_trace(TRACE).unwrap());
        r.take_events();
        r.send(Command::Back(tab(1)));
        assert_eq!(r.mismatches, vec![Mismatch { expected: Some(create()), got: Command::Back(tab(1)) }]);
        assert_eq!(r.take_events(), vec![], "nothing released");
        assert_eq!(r.expected(), Some(&create()), "cursor did not move");
        // Past the end, every command is a mismatch too.
        r.send(create());
        r.send(Command::Reload(tab(1)));
        r.send(Command::Reload(tab(1)));
        assert_eq!(r.mismatches.last(), Some(&Mismatch { expected: None, got: Command::Reload(tab(1)) }));
        assert_eq!(r.sent.len(), 4, "every command is kept");
    }

    #[test]
    fn a_recording_replays_to_the_same_steps() {
        // Record a replay of the trace, then read the recording back: the same steps.
        #[derive(Clone, Default)]
        struct Buf(std::rc::Rc<std::cell::RefCell<Vec<u8>>>);
        impl Write for Buf {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.borrow_mut().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let steps = parse_trace(TRACE).unwrap();
        let buf = Buf::default();
        let mut rec = Recorder::new(Replay::new(steps.clone()), Box::new(buf.clone()));
        rec.take_events();
        rec.send(create());
        rec.take_events();
        rec.send(Command::Reload(tab(1)));
        rec.take_events();
        let text = String::from_utf8(buf.0.borrow().clone()).unwrap();
        assert_eq!(parse_trace(&text).unwrap(), steps);
    }

    #[test]
    fn a_bad_line_names_its_line_number() {
        let e = parse_trace("{\"got\":\"Ready\"}\n{\"sent\":{\"Fly\":1}}").unwrap_err();
        assert!(e.starts_with("line 2:"), "{e}");
    }

    fn ms(n: u64) -> std::time::Duration {
        std::time::Duration::from_millis(n)
    }

    /// The engine under check gives back the trace itself: everything matches.
    #[test]
    fn check_passes_when_the_engine_answers_as_recorded() {
        let steps = parse_trace(TRACE).unwrap();
        let mut engine = Replay::new(steps.clone());
        let r = check(&steps, &mut engine, || {}, ms(50));
        assert_eq!(r.missing, None, "{:?}", r.received);
        assert!(engine.finished());
    }

    /// Extra events in between (a repeated title, a focus event) are noise, not a failure.
    #[test]
    fn check_allows_extra_events() {
        let steps = parse_trace(TRACE).unwrap();
        let mut noisy = steps.clone();
        noisy.insert(3, Step::Got(Event::PageFocused(tab(1))));
        noisy.insert(3, Step::Got(Event::Title(tab(1), "loading…".into())));
        let mut engine = Replay::new(noisy);
        assert_eq!(check(&steps, &mut engine, || {}, ms(50)).missing, None);
    }

    /// Chromium changed what it sends: the check names the event that never came, and after
    /// which command.
    #[test]
    fn check_names_the_event_that_did_not_come() {
        let steps = parse_trace(TRACE).unwrap();
        let mut changed = steps.clone();
        for s in &mut changed {
            if let Step::Got(Event::Title(_, t)) = s {
                *t = "Renamed".into();
            }
        }
        let mut engine = Replay::new(changed);
        let r = check(&steps, &mut engine, || {}, ms(50));
        let m = r.missing.expect("a changed title is caught");
        assert!(matches!(m.expected, Event::Title(PageKey::Tab(lointain_core::TabId(1)), ref t) if t == "Example Domain"));
        assert!(matches!(m.after, Some(Command::CreateTab { tab: PageKey::Tab(lointain_core::TabId(1)), .. })));
        assert!(r.received.contains(&Event::Title(tab(1), "Renamed".into())));
    }

    /// Events out of the trace's order do not count as matching it.
    #[test]
    fn check_holds_the_order() {
        let steps = parse_trace(TRACE).unwrap();
        let mut swapped = steps.clone();
        let (u, t) = (swapped.iter().position(|s| matches!(s, Step::Got(Event::Url(..)))).unwrap(), swapped.iter().position(|s| matches!(s, Step::Got(Event::Title(..)))).unwrap());
        swapped.swap(u, t);
        let mut engine = Replay::new(swapped);
        assert!(check(&steps, &mut engine, || {}, ms(50)).missing.is_some());
    }

    /// A focus event in the trace is not asked for: the check keeps windows hidden.
    #[test]
    fn check_does_not_ask_for_focus_events() {
        let mut steps = parse_trace(TRACE).unwrap();
        steps.push(Step::Got(Event::PageFocused(tab(1))));
        let mut engine = Replay::new(parse_trace(TRACE).unwrap());
        assert_eq!(check(&steps, &mut engine, || {}, ms(50)).missing, None);
    }

    /// Recording a replayed trace gives the same trace back: each answer after its command.
    #[test]
    fn record_keeps_each_answer_after_its_command() {
        // Each load ends in its own answer, as Chromium's do.
        let full = format!("{TRACE}{{\"got\":{{\"Loading\":{{\"tab\":1,\"loading\":false,\"back\":false,\"forward\":false}}}}}}\n");
        let full = full.replacen("{\"got\":{\"Title\":[1,\"Example Domain\"]}}\n", "{\"got\":{\"Title\":[1,\"Example Domain\"]}}\n{\"got\":{\"Loading\":{\"tab\":1,\"loading\":false,\"back\":false,\"forward\":false}}}\n", 1);
        let steps = parse_trace(&full).unwrap();
        let commands: Vec<Command> = steps.iter().filter_map(|s| if let Step::Sent(c) = s { Some(c.clone()) } else { None }).collect();
        let mut engine = Replay::new(steps.clone());
        let rec = record(&commands, &mut engine, || {}, ms(5), ms(200));
        assert_eq!(rec.steps, steps);
        assert!(rec.problems.is_empty(), "{:?}", rec.problems);
    }

    /// A trace says its format; a newer one is refused with its line, an older or unmarked one
    /// reads as before.
    #[test]
    fn a_newer_trace_format_is_refused() {
        let ok = format!("{}\n{TRACE}", format_line());
        assert_eq!(parse_trace(&ok).unwrap(), parse_trace(TRACE).unwrap());
        let newer = format!("# header\n{{\"format\":{}}}\n{TRACE}", TRACE_FORMAT + 1);
        let e = parse_trace(&newer).unwrap_err();
        assert!(e.starts_with("line 2: trace format"), "{e}");
    }

    /// A load that fails, or never ends, is a problem of the recording, named with its command;
    /// the recorder does not move on after a quiet moment while the page still loads.
    #[test]
    fn record_waits_for_loads_and_names_a_failed_one() {
        let commands = vec![create()];
        // After CreateTab the trace answers Url and Title but never ends the load: with 1 ms of
        // quiet allowed, a recorder that waits only for quiet would move on at once.
        let mut engine = Replay::new(parse_trace(TRACE).unwrap());
        let start = std::time::Instant::now();
        let rec = record(&commands, &mut engine, || {}, ms(1), ms(100));
        assert!(start.elapsed() >= ms(100), "it waited for the load, up to max, not for a quiet moment");
        assert_eq!(rec.problems.len(), 1, "{:?}", rec.problems);
        assert!(rec.problems[0].ends_with("tab 1's load did not end within 0.1s"), "{:?}", rec.problems);

        let failing = "{\"got\":\"Ready\"}\n{\"sent\":{\"CreateTab\":{\"tab\":1,\"url\":\"https://example.com/\"}}}\n{\"got\":{\"LoadFailed\":[1,\"https://example.com/\"]}}\n{\"got\":{\"Loading\":{\"tab\":1,\"loading\":false,\"back\":false,\"forward\":false}}}\n";
        let mut engine = Replay::new(parse_trace(failing).unwrap());
        let rec = record(&commands, &mut engine, || {}, ms(1), ms(100));
        assert_eq!(rec.problems, vec!["after {\"CreateTab\":{\"tab\":1,\"url\":\"https://example.com/\"}}: tab 1 failed to load https://example.com/".to_string()]);
    }

    /// Commands Chromium answers with no event are named by kind, wherever they sit (before a
    /// load too); commands with an answer (including `Zoom`, which emits `Event::Zoom`) are not.
    #[test]
    fn unanswered_commands_are_named() {
        let steps = parse_trace(TRACE).unwrap();
        assert!(unanswered(&steps).is_empty(), "{:?}", unanswered(&steps));
        assert!(!Command::Zoom { tab: tab(1), dir: 1 }.has_no_answer());
        let mut more = vec![steps[0].clone(), Step::Sent(Command::FocusPage(tab(1))), Step::Sent(Command::Zoom { tab: tab(1), dir: 1 })];
        more.extend(steps[1..].iter().cloned()); // a FocusPage right before CreateTab and its load
        more.push(Step::Sent(Command::FocusPage(tab(1))));
        more.push(Step::Sent(Command::FocusUi));
        more.push(Step::Got(Event::PageFocused(tab(1))));
        assert_eq!(unanswered(&more), vec![("FocusPage".to_string(), 2), ("FocusUi".to_string(), 1)]);
    }

    /// Causality: an event delivered BEFORE `Step::Sent(c)` must never satisfy a `Step::Got`
    /// expected AFTER `c`.
    #[test]
    fn check_does_not_match_pre_command_events_after_command() {
        let want = vec![
            Step::Got(Event::Ready),
            Step::Sent(Command::Reload(tab(1))),
            Step::Got(Event::Title(tab(1), "After".into())),
        ];
        // Engine emits Title("After") BEFORE Reload is even sent, and emits nothing after Reload.
        let premature = vec![
            Step::Got(Event::Ready),
            Step::Got(Event::Title(tab(1), "After".into())),
            Step::Sent(Command::Reload(tab(1))),
        ];
        let mut engine = Replay::new(premature);
        let r = check(&want, &mut engine, || {}, ms(20));
        assert_eq!(
            r.missing.as_ref().map(|m| &m.expected),
            Some(&Event::Title(tab(1), "After".into())),
            "pre-command Title must not satisfy post-command expectation"
        );
    }

    /// Fire-and-forget (`has_no_answer`) commands such as `SetColorScheme` before `Ready` or
    /// `FocusPage` right after `CreateTab` (the exact order recorded in `open-page-live.jsonl`)
    /// must not discard queued `Ready` or in-flight events from the preceding answering command.
    #[test]
    fn check_preserves_ready_and_in_flight_events_across_no_answer_commands() {
        let want = vec![
            Step::Sent(Command::SetColorScheme(None)),
            Step::Got(Event::Ready),
            Step::Sent(Command::CreateTab { tab: tab(3), url: "https://www.gnu.org".into(), jar: 0 }),
            Step::Sent(Command::FocusPage(tab(3))),
            Step::Got(Event::Title(tab(3), "GNU".into())),
        ];
        // Engine queues Ready before SetColorScheme, and queues Title right after CreateTab
        // before FocusPage is sent — matching real Chromium timing on `open-page-live.jsonl`.
        let actual = vec![
            Step::Got(Event::Ready),
            Step::Sent(Command::SetColorScheme(None)),
            Step::Sent(Command::CreateTab { tab: tab(3), url: "https://www.gnu.org".into(), jar: 0 }),
            Step::Got(Event::Title(tab(3), "GNU".into())),
            Step::Sent(Command::FocusPage(tab(3))),
        ];
        let mut engine = Replay::new(actual);
        let r = check(&want, &mut engine, || {}, ms(50));
        assert_eq!(r.missing, None, "no-answer commands must not drop Ready or in-flight events");
        assert_eq!(r.trouble, None);
    }

    /// In a trace from the real app, CreateTab is followed at once by FocusPage, then the page's
    /// events: CreateTab is not named (its load is checked), FocusPage is.
    #[test]
    fn a_real_app_trace_names_only_what_has_no_answer() {
        let live = "{\"got\":\"Ready\"}\n{\"sent\":{\"CreateTab\":{\"tab\":1,\"url\":\"https://example.com/\"}}}\n{\"sent\":{\"FocusPage\":1}}\n{\"got\":{\"Title\":[1,\"Example Domain\"]}}\n";
        assert_eq!(unanswered(&parse_trace(live).unwrap()), vec![("FocusPage".to_string(), 1)]);
    }

    /// A failed load or a crash between the trace's events fails the check; other extras do not.
    #[test]
    fn check_fails_on_a_failed_load_it_was_not_shown() {
        let steps = parse_trace(TRACE).unwrap();
        let mut bad = steps.clone();
        bad.insert(3, Step::Got(Event::LoadFailed(tab(1), "https://example.com/".into())));
        let mut engine = Replay::new(bad);
        let r = check(&steps, &mut engine, || {}, ms(50));
        assert_eq!(r.trouble, Some(Event::LoadFailed(tab(1), "https://example.com/".into())));
        let mut crash = steps.clone();
        crash.insert(3, Step::Got(Event::Crashed(tab(1))));
        let mut engine = Replay::new(crash);
        assert_eq!(check(&steps, &mut engine, || {}, ms(50)).trouble, Some(Event::Crashed(tab(1))));
    }

    /// A crash after the trace's last event is seen too.
    #[test]
    fn check_sees_a_crash_after_the_last_event() {
        let steps = parse_trace(TRACE).unwrap();
        let mut late = steps.clone();
        late.push(Step::Got(Event::Crashed(tab(1))));
        let mut engine = Replay::new(late);
        assert_eq!(check(&steps, &mut engine, || {}, ms(50)).trouble, Some(Event::Crashed(tab(1))));
    }

    /// The busy question and its answer are trace steps like any other: a replay releases the
    /// answer on the matching question (the same tab and request), a recording writes both, and
    /// the question counts as answered (a trace check would wait for its `Busy`).
    #[test]
    fn the_busy_question_and_its_answer_replay_and_record() {
        let text = "{\"got\":\"Ready\"}\n{\"sent\":{\"AskBusy\":{\"tab\":4,\"req\":7}}}\n{\"got\":{\"Busy\":{\"tab\":4,\"req\":7,\"busy\":true}}}\n";
        let steps = parse_trace(text).unwrap();
        let ask = Command::AskBusy { tab: tab(4), req: 7 };
        assert_eq!(steps[1], Step::Sent(ask.clone()));
        assert!(!ask.has_no_answer());
        assert!(unanswered(&steps).is_empty());

        let mut r = Replay::new(steps.clone());
        r.take_events();
        // Another request's number is not the expected question: nothing is released.
        r.send(Command::AskBusy { tab: tab(4), req: 8 });
        assert_eq!(r.mismatches.len(), 1);
        assert_eq!(r.take_events(), vec![]);
        r.send(ask.clone());
        assert_eq!(r.take_events(), vec![Event::Busy { tab: tab(4), req: 7, busy: true }]);
        assert!(r.finished());

        // Written as read: the same lines come back from a recording of the replay.
        let lines: Vec<String> = steps.iter().map(|s| serde_json::to_string(s).unwrap()).collect();
        assert_eq!(parse_trace(&lines.join("\n")).unwrap(), steps);
        assert_eq!(lines[1], "{\"sent\":{\"AskBusy\":{\"tab\":4,\"req\":7}}}");
        assert_eq!(lines[2], "{\"got\":{\"Busy\":{\"tab\":4,\"req\":7,\"busy\":true}}}");
        // The format did not move: these are new lines, not a new meaning for old ones.
        assert_eq!(TRACE_FORMAT, 1);
    }

    /// A flow that means to fail a load keeps Chromium's LoadFailed as its answer.
    #[test]
    fn an_expected_failed_load_is_recorded() {
        let failing = "{\"got\":\"Ready\"}\n{\"sent\":{\"CreateTab\":{\"tab\":1,\"url\":\"http://127.0.0.1:1/\"}}}\n{\"got\":{\"LoadFailed\":[1,\"http://127.0.0.1:1/\"]}}\n{\"got\":{\"Loading\":{\"tab\":1,\"loading\":false,\"back\":false,\"forward\":false}}}\n";
        let commands = vec![Command::CreateTab { tab: tab(1), url: "http://127.0.0.1:1/".into(), jar: 0 }];
        let rec = record_expecting(&commands, &mut Replay::new(parse_trace(failing).unwrap()), || {}, ms(1), ms(100), Some("http://127.0.0.1:1/"));
        assert!(rec.problems.is_empty(), "{:?}", rec.problems);
        assert!(rec.steps.contains(&Step::Got(Event::LoadFailed(tab(1), "http://127.0.0.1:1/".into()))));
        // Only that address may fail: another failed load is still a problem.
        let rec = record_expecting(&commands, &mut Replay::new(parse_trace(failing).unwrap()), || {}, ms(1), ms(100), Some("http://127.0.0.1:2/"));
        assert_eq!(rec.problems.len(), 1, "{:?}", rec.problems);
    }

    #[test]
    fn check_allows_skipped_non_final_find_progress_when_final_matches() {
        let trace = vec![
            Step::Got(Event::Ready),
            Step::Sent(Command::Find { tab: tab(3), text: "ALPHA".into(), forward: true, next: false }),
            Step::Got(Event::Found { tab: tab(3), count: 0, active: 0, last: false }),
            Step::Got(Event::Found { tab: tab(3), count: 1, active: 0, last: false }),
            Step::Got(Event::Found { tab: tab(3), count: 1, active: 0, last: true }),
        ];
        // Engine skips the intermediate count:0 progress frame and emits only the final match.
        let mut ok_engine = Replay::new(vec![
            Step::Got(Event::Ready),
            Step::Sent(Command::Find { tab: tab(3), text: "ALPHA".into(), forward: true, next: false }),
            Step::Got(Event::Found { tab: tab(3), count: 1, active: 0, last: true }),
        ]);
        let r = check(&trace, &mut ok_engine, || {}, ms(50));
        assert!(r.missing.is_none() && r.trouble.is_none(), "skipped non-final Find must still pass when final matches: {r:?}");

        // Wrong final count still fails.
        let mut wrong_engine = Replay::new(vec![
            Step::Got(Event::Ready),
            Step::Sent(Command::Find { tab: tab(3), text: "ALPHA".into(), forward: true, next: false }),
            Step::Got(Event::Found { tab: tab(3), count: 2, active: 0, last: true }),
        ]);
        let r = check(&trace, &mut wrong_engine, || {}, ms(20));
        assert!(
            matches!(r.missing, Some(Missing { expected: Event::Found { tab: PageKey::Tab(lointain_core::TabId(3)), count: 1, active: 0, last: true }, .. })),
            "mismatched final Find result must fail: {r:?}"
        );
    }
}
