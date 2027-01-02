//! Lointain: Rune draws the browser; Chromium draws the page.

// Off macOS the app is compiled only for the headless tests (CI): what needs a Mac is left out.
#![cfg_attr(not(target_os = "macos"), allow(unused))]

pub mod agent_pill;
pub mod agent_proc;
mod agent_spawn;
pub mod agent_rows;
pub mod agent_task;
pub mod ai;
pub mod chatgpt;
pub mod answer;
pub mod appearance;
pub mod audio;
pub mod bar;
pub mod bar_modifiers;
pub mod bar_numbers;
pub mod bookmark_import;
pub mod browser_db;
pub mod cli;
pub mod confirm;
pub mod copy_hint;
pub mod default_browser;
pub mod downloads;
pub mod downloads_drawer;
pub mod drag;
pub mod ext_bridge;
pub mod ext_manager;
pub mod ext_mirror;
pub mod extensions;
pub mod file_drag;
pub mod files;
pub mod find;
pub mod held;
pub mod history;
pub mod history_expiry;
pub mod history_store;
pub mod history_sweep;
pub mod hover_preview;
pub mod icons;
pub mod ipc;
pub mod jars;
pub mod link_preview;
pub mod link_status;
pub mod look;
pub mod mcp;
pub mod migrate;
pub mod move_in;
mod motion;
pub mod moves;
pub mod native_apps;
pub mod nav_history;
pub mod overlay;
pub mod page_ground;
pub mod page_lifecycle;
pub mod page_menu;
pub mod pages;
pub mod poke;
pub mod private;
pub mod recovery;
pub mod report;
pub mod selection_drag;
pub mod settings;
pub mod shelf;
mod scenes;
pub mod sidebar_keys;
pub mod sidebar_peek;
pub mod signals;
pub mod site_info;
pub mod sleep;
pub mod space_swipe;
pub mod spaces_footer;
pub mod split;
pub mod start;
pub mod state;
#[cfg(feature = "tooling")]
pub mod stories;
pub mod suggest;
pub mod surfaces;
pub mod switcher;
pub mod tab_menu;
pub mod tab_numbers;
pub mod tab_selection;
pub mod toast;
pub mod view;
mod wakes;
pub mod welcome;
pub mod zoom;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use lointain_engine::seam::Host;
use rune::{AppSpec, Cx, El, KeyEvent, Tx};
use state::State;

pub use overlay::Overlay;
pub use scenes::SCENES;


pub const WINDOW: (f32, f32) = (1320.0, 860.0);

thread_local! {
    /// The state `init` hands to Rune: built in `main` before the window exists.
    pub static INITIAL: RefCell<Option<State>> = const { RefCell::new(None) };
    /// The overlay windows `main` made, one slot per `Overlay` (indexed `o as usize`), until
    /// `poll` takes each into `State`.
    pub static OVERLAY_WINDOWS: RefCell<[Option<rune::WindowHandle>; Overlay::ALL.len()]> =
        const { RefCell::new([const { None }; Overlay::ALL.len()]) };
    /// The browser window, which the overlay windows are children of. Set as it is made.
    pub static MAIN_WINDOW: RefCell<Option<rune::WindowHandle>> = const { RefCell::new(None) };
    pub static SUGGESTER: RefCell<Option<suggest::Suggester>> = const { RefCell::new(None) };
}

/// Set from `main` once the overlay windows above sit in their slots, so `poll` looks for them.
/// Headless runs have none: their idle frames skip the overlay slot takes.
pub static HAS_OVERLAY_WINDOWS: AtomicBool = AtomicBool::new(false);

/// Set from `main` once the live suggest worker is ready to be attached to `State`.
pub static HAS_SUGGESTER: AtomicBool = AtomicBool::new(false);

/// Set from the watcher thread when `config.toml` changed.
pub static CONFIG_CHANGED: AtomicBool = AtomicBool::new(false);

/// Set from the watcher thread when `keys.toml` changed.
pub static KEYS_CHANGED: AtomicBool = AtomicBool::new(false);

/// Translates a file-watcher delta into two independent atomic reload flags so a change to
/// one file (`config.toml` or `keys.toml`) never triggers reloading the other.
pub fn signal_file_changes_to(delta: files::FileChanges, config: &AtomicBool, keys: &AtomicBool) {
    if delta.config {
        config.store(true, Ordering::SeqCst);
    }
    if delta.keys {
        keys.store(true, Ordering::SeqCst);
    }
}

/// Raises the process-level reload flags for a file-watcher delta.
pub fn signal_file_changes(delta: files::FileChanges) {
    signal_file_changes_to(delta, &CONFIG_CHANGED, &KEYS_CHANGED);
}

/// Dispatches independent file-change flags to their respective reloaders.
pub(crate) fn poll_file_signals(s: &mut State, config: bool, keys: bool) -> bool {
    let mut changed = false;
    if config {
        changed |= s.reload_config();
    }
    if keys {
        changed |= s.reload_keys();
    }
    changed
}

/// Set from the watcher thread when Chromium's extension preferences changed.
pub static EXTENSIONS_CHANGED: AtomicBool = AtomicBool::new(false);

/// Latest pre-scanned extension snapshot built off the main thread by the watcher.
static PENDING_EXTENSIONS: std::sync::Mutex<Option<extensions::DiskSnapshot>> = std::sync::Mutex::new(None);

/// Stores a pre-scanned extension snapshot from the watcher thread and flags the main thread.
pub fn push_extension_snapshot(snap: extensions::DiskSnapshot) {
    if let Ok(mut slot) = PENDING_EXTENSIONS.lock() {
        *slot = Some(snap);
    }
    EXTENSIONS_CHANGED.store(true, Ordering::Release);
}

// ---- The frame loop: start, poll, quit ----------------------------------------------------------

fn init() -> State {
    INITIAL.with(|i| i.borrow_mut().take()).unwrap_or_else(State::demo)
}

fn root(s: &State, cx: &mut Cx<State>) -> El {
    let main = view::view(s, cx).key("main-layer");
    // With the bar inline (headless runs), the window is always this stack, the bar or not: a
    // root that became a wrapper only while the bar showed moved the whole window under a new
    // parent on every open and close, cross-fading it and painting every node afresh.
    if s.bar_inline {
        let want_bar = s.bar.open;
        let want_confirm = !s.bar.open && s.confirm.is_some();
        let want_switcher = !s.bar.open && !want_confirm && s.switcher.is_visible();
        let want_menu = !s.bar.open && !want_confirm && !want_switcher && s.tab_menu.is_some();
        let want_page_menu = !s.bar.open && !want_confirm && !want_switcher && s.tab_menu.is_none() && s.page_menu.is_some();
        let want_hover = !s.bar.open && !want_confirm && !want_switcher && s.tab_menu.is_none() && s.page_menu.is_none() && s.hover_preview.is_visible();
        let want_status = s.link_status.is_visible();
        let want_toast = s.visible_toast().is_some();
        let mut stack = rune::el().key("inline-root").w_full().h_full().child(main);
        if want_status
            && let Some(layer) = link_status::inline_layer(s, cx)
        {
            stack = stack.child(layer.absolute(0.0, 0.0));
        }
        if let Some(layer) = agent_pill::inline_layer(s, cx) {
            stack = stack.child(layer.absolute(0.0, 0.0));
        }
        if let Some(layer) = report::inline_layer(s, cx) {
            stack = stack.child(layer.absolute(0.0, 0.0));
        }
        // Always there, so that a notice leaving is still cut where it came from.
        let (_, win_h) = cx.window_size();
        let mut notices = rune::el().key("notices").absolute(0.0, 0.0).w_full().h((win_h - toast::edge(s).unwrap_or(0.0)).max(0.0)).frame_motion(agent_pill::GROW);
        if toast::edge(s).is_some() {
            notices = notices.clip_rounded(0.0);
        }
        if want_toast {
            let l = if s.b.in_private() {
                crate::private::look(s)
            } else {
                look::Look::new(&s.theme, s.b.current().color(&s.theme))
            };
            if let Some(layer) = toast::inline_layer(s, &l, cx) {
                notices = notices.child(layer.absolute(0.0, 0.0).h(win_h));
            }
        }
        stack = stack.child(notices);
        if want_hover
            && let Some(layer) = hover_preview::inline_layer(s, cx)
        {
            stack = stack.child(layer.absolute(0.0, 0.0));
        }
        if want_menu {
            stack = stack.child(tab_menu::view(s, cx).key("tab-menu-layer").absolute(0.0, 0.0));
        }
        if want_page_menu {
            stack = stack.child(page_menu::view(s, cx).key("page-menu-layer").absolute(0.0, 0.0));
        }
        if want_confirm {
            stack = stack.child(confirm::view(s, cx).key("confirm-layer").absolute(0.0, 0.0));
        }
        if want_switcher {
            stack = stack.child(switcher::view(s, cx).key("switcher-layer").absolute(0.0, 0.0));
        }
        if want_bar {
            // Headless snapshots draw the bar inside the main window (live, it has its own window).
            stack = stack.child(bar::view(s, cx).key("bar-layer").absolute(0.0, 0.0));
        }
        return stack;
    }
    main
}

pub fn spec() -> AppSpec<State> {
    AppSpec { min_size: Some((720.0, 480.0)), scenes: SCENES, poll: Some(poll), on_key: Some(on_key), ..AppSpec::new("Lointain", WINDOW, init, root) }
}

/// What the frame loop did this session (`LOINTAIN_PERF=1` prints it at quit): how often the
/// browser UI woke and redrew, and for which of Chromium's news. The perf check reads it.
#[derive(Default)]
pub struct UiPerf {
    pub polls: u64,
    pub redraws: u64,
    pub poll_us: u64,
    pub poll_max_us: u64,
    pub overlay_opens: u64,
    pub overlay_open_max_ms: f64,
    pub events: std::collections::BTreeMap<String, u64>,
}

thread_local! {
    /// The UI thread's counts (one per thread, so parallel tests keep their own).
    pub static UI_PERF: RefCell<Option<UiPerf>> = const { RefCell::new(None) };
}

/// One line on the frame loop's work, for the perf log.
pub fn ui_perf_line() -> String {
    UI_PERF.with(|g| {
    let g = g.borrow();
    let Some(p) = g.as_ref() else { return "perf: ui no polls".into() };
    let events: Vec<String> = p.events.iter().map(|(k, n)| format!("{k}:{n}")).collect();
    format!(
        "perf: ui polls={} redraws={} poll_ms={:.1} poll_max_ms={:.2} overlay_opens={} overlay_open_max_ms={:.2} events={}",
        p.polls,
        p.redraws,
        p.poll_us as f64 / 1000.0,
        p.poll_max_us as f64 / 1000.0,
        p.overlay_opens,
        p.overlay_open_max_ms,
        events.join(",")
    )
    })
}

/// Every frame: Chromium's news, file reloads, the page window's place, saving.
pub fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let start = std::time::Instant::now();
    let mut kinds: Vec<&'static str> = vec![];
    let changed = poll_inner(s, clock, tx, &mut kinds);
    let us = start.elapsed().as_micros() as u64;
    UI_PERF.with(|g| {
        let mut g = g.borrow_mut();
        let p = g.get_or_insert_with(UiPerf::default);
        p.polls += 1;
        p.redraws += changed as u64;
        p.poll_us += us;
        p.poll_max_us = p.poll_max_us.max(us);
        for k in kinds {
            *p.events.entry(k.to_string()).or_default() += 1;
        }
    });
    changed
}

fn event_kind(e: &lointain_engine::Event) -> &'static str {
    use lointain_engine::Event as E;
    match e {
        E::Url(..) => "Url",
        E::Title(..) => "Title",
        E::Loading { .. } => "Loading",
        E::Favicon(..) => "Favicon",
        E::FaviconRgba(..) => "FaviconRgba",
        E::OpenTab { .. } => "OpenTab",
        E::Shortcut(..) => "Shortcut",
        E::Found { .. } => "Found",
        E::PageFocused(..) => "PageFocused",
        E::LoadFailed(..) => "LoadFailed",
        E::LoadFailedDetail { .. } => "LoadFailedDetail",
        E::Crashed(..) => "Crashed",
        E::CrashedDetail { .. } => "CrashedDetail",
        E::Loaded(..) => "Loaded",
        E::OpenUrl(..) => "OpenUrl",
        E::Closed(..) => "Closed",
        E::PopoverClosed => "PopoverClosed",
        E::Download(..) => "Download",
        E::DownloadRefused { .. } => "DownloadRefused",
        E::CdpResult { .. } => "CdpResult",
        E::SitePermissions { .. } => "SitePermissions",
        E::SiteCookies { .. } => "SiteCookies",
        E::SiteStorage { .. } => "SiteStorage",
        E::SiteDataCleared { .. } => "SiteDataCleared",
        E::Peek(..) => "Peek",
        E::Busy { .. } => "Busy",
        E::BusyReason { .. } => "BusyReason",
        E::CookiesElsewhere { .. } => "CookiesElsewhere",
        E::SessionCookies { .. } => "SessionCookies",
        E::Audio { .. } => "Audio",
        E::Zoom { .. } => "Zoom",
        E::ZoomMenu { .. } => "ZoomMenu",
        E::ZoomDismiss => "ZoomDismiss",
        E::LinkPreview { .. } => "LinkPreview",
        E::LinkPreviewEscape { .. } => "LinkPreviewEscape",
        E::LinkStatus { .. } => "LinkStatus",
        E::LinkStatusDodge { .. } => "LinkStatusDodge",
        E::NavHistory { .. } => "NavHistory",
        E::NavHistoryDismiss => "NavHistoryDismiss",
        E::SwitcherStep { .. } => "SwitcherStep",
        E::SwitcherCommit => "SwitcherCommit",
        E::SwitcherCancel => "SwitcherCancel",
        E::CommandHeld { .. } => "CommandHeld",
        E::PageContextMenu(..) => "PageContextMenu",
        E::PageContextMenuDismiss { .. } => "PageContextMenuDismiss",
        E::Ready => "Ready",
    }
}

/// How long a lazily-opened secondary overlay stays allocated while hidden before closing its
/// native window and releasing its Metal swapchain back to macOS.
const OVERLAY_IDLE_CLOSE_SECS: f64 = 60.0;

/// Translates a centralized [`overlay::OverlayHostEffect`] into the engine's [`Host`] call.
pub(crate) fn apply_overlay_host_effect(engine: &mut dyn lointain_engine::Engine, effect: overlay::OverlayHostEffect) {
    use overlay::OverlayHostEffect as E;
    let call = match effect {
        E::ExcludeFromParent(n) => Host::ExcludeFromParent(n),
        E::DressOverlay(n) => Host::DressOverlay(n),
        E::BarOverlay(n, up) => Host::Overlay(n, up),
        E::AgentKeys(n) => Host::AgentKeys(n),
        E::PeekWindow(up) => Host::PeekWindow(up),
        E::NavHistoryWindow(up) => Host::NavHistoryWindow(up),
        E::QuickWindow(n, rect) => Host::QuickWindow(n, rect),
    };
    engine.host(call); // sweep: allow, centralized live overlay host seam; headless runs have no live overlay windows
}

/// Live macOS/Rune runtime implementation of [`overlay::OverlayPlacer`].
struct LivePlacer<'a> {
    tx: &'a mut Tx,
    bar_inline: bool,
    scheme: Option<(bool, bool)>,
    engine: &'a mut dyn lointain_engine::Engine,
}

impl<'a> LivePlacer<'a> {
    #[inline]
    fn new(tx: &'a mut Tx, bar_inline: bool, scheme: Option<(bool, bool)>, engine: &'a mut dyn lointain_engine::Engine) -> Self {
        Self { tx, bar_inline, scheme, engine }
    }
}

impl overlay::OverlayPlacer<rune::WindowHandle> for LivePlacer<'_> {
    fn can_open(&self) -> bool {
        !self.bar_inline && HAS_OVERLAY_WINDOWS.load(Ordering::Relaxed)
    }

    fn window_bounds(&self) -> [f64; 4] {
        whole_window_of(self.engine)
    }

    fn open_window(&mut self, o: Overlay) -> Option<rune::WindowHandle> {
        let mut spec = o.spec();
        if o.starts_full_window() {
            // As large from the first as it will be: it is laid over the whole browser window.
            let whole = self.window_bounds();
            spec = spec.size((whole[2] as f32, whole[3] as f32));
        }
        if o.is_child()
            && let Some(main) = MAIN_WINDOW.with(|m| m.borrow().clone())
        {
            spec = spec.options(o.frame().3.transient_for(main));
        }
        let handle = self.tx.open_shared_window(spec);
        if let Some((dark, chrome_dark)) = self.scheme {
            apply_overlay_scheme(o, &handle, dark, chrome_dark);
        }
        Some(handle)
    }

    fn host(&mut self, effect: overlay::OverlayHostEffect) {
        apply_overlay_host_effect(self.engine, effect);
    }

    fn wake_after(&mut self, delay: Duration) {
        self.tx.wake_after(delay);
    }

    fn wake_at(&mut self, clock: f64) {
        self.tx.wake_at(clock);
    }
}

/// No-`Tx` runtime placer for quiet dismissal paths (never opens windows or schedules wakes).
struct NoTxPlacer<'a> {
    engine: &'a mut dyn lointain_engine::Engine,
}

impl overlay::OverlayPlacer<rune::WindowHandle> for NoTxPlacer<'_> {
    fn can_open(&self) -> bool {
        false
    }

    fn window_bounds(&self) -> [f64; 4] {
        whole_window_of(self.engine)
    }

    fn open_window(&mut self, _o: Overlay) -> Option<rune::WindowHandle> {
        None
    }

    fn host(&mut self, effect: overlay::OverlayHostEffect) {
        apply_overlay_host_effect(self.engine, effect);
    }

    fn wake_after(&mut self, _delay: Duration) {}

    fn wake_at(&mut self, _clock: f64) {}
}

/// Executes one unified lifecycle step for a full-window click-through HUD (`Drag`, `Hover`, `Status`).
pub(crate) fn place_hud_overlay(s: &mut State, o: Overlay, pres: overlay::HudPresentation, tx: &mut Tx) {
    let mut placer = LivePlacer::new(tx, s.bar_inline, s.scheme, s.engine.as_mut());
    let _ = s.overlays.step_hud(o, pres, &mut placer);
}

/// Executes one unified lifecycle step for a positioned child panel (`Toast`, `Peek`, `Preview`,
/// `NavHistory`, `Agent`, `Report`).
pub(crate) fn place_panel_overlay(
    s: &mut State,
    o: Overlay,
    pres: overlay::PanelPresentation,
    clock: f64,
    tx: &mut Tx,
) -> overlay::PanelStep {
    let mut placer = LivePlacer::new(tx, s.bar_inline, s.scheme, s.engine.as_mut());
    s.overlays.step_panel(o, pres, clock, &mut placer)
}

/// Runs `place_one` for every overlay in [`Overlay::PLACE_ORDER`].
fn place_child_overlays_with(
    s: &mut State,
    clock: f64,
    tx: &mut Tx,
    mut place_one: impl FnMut(&mut State, Overlay, f64, &mut Tx) -> bool,
) -> bool {
    let mut changed = false;
    for o in Overlay::PLACE_ORDER {
        changed |= place_one(s, o, clock, tx);
    }
    changed
}

/// Places the child overlays in [`Overlay::PLACE_ORDER`]: what is shown on the same frame stacks in
/// that order, and the bar, synced here once more, goes back over what a page switch or a display
/// change raised. True when a panel whose view reads its place moved.
fn place_child_overlays(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    place_child_overlays_with(s, clock, tx, |s, o, clock, tx| match o {
        Overlay::Preview => { place_link_preview(s, clock, tx); false }
        Overlay::Peek => { sidebar_peek::place_overlay(s, clock, tx); false }
        Overlay::NavHistory => { place_nav_history_overlay(s, clock, tx); false }
        Overlay::Hover => { place_hover_overlay(s, tx); false }
        Overlay::Status => { link_status::place_overlay(s, tx); false }
        Overlay::Agent => place_agent(s, tx),
        Overlay::Report => place_report(s, clock, tx),
        Overlay::Toast => { place_toast(s, clock, tx); false }
        Overlay::Bar => { sync_bar_overlay(s, false, tx); false }
        Overlay::Drag | Overlay::Quick => unreachable!("placed outside PLACE_ORDER"),
    })
}

/// Grants opt-in keyboard focus (`Host::AgentKeys`) through [`OverlayRegistry::grant_panel_keys`],
/// checking modal `Bar` dominance before running `wants_keys` so refused requests are never consumed.
fn grant_overlay_keys(s: &mut State, o: Overlay, wants_keys: impl FnOnce(&mut State) -> bool, tx: &mut Tx) -> bool {
    let bar_active = want_bar_overlay(s);
    if !s.overlays.can_grant_keys(o, bar_active) {
        return false;
    }
    let wants = wants_keys(s);
    let mut placer = LivePlacer::new(tx, s.bar_inline, s.scheme, s.engine.as_mut());
    s.overlays.grant_panel_keys(o, bar_active, || wants, &mut placer)
}

fn apply_overlay_scheme(o: Overlay, w: &rune::WindowHandle, dark: bool, chrome_dark: bool) {
    let of = |d: bool| if d { rune::ColorScheme::Dark } else { rune::ColorScheme::Light };
    match o {
        Overlay::Bar | Overlay::Peek => w.set_color_scheme(of(dark)),
        // The rest draw every colour themselves, but what macOS draws in a window follows it.
        _ => w.set_color_scheme(of(chrome_dark)),
    }
}

/// Whether any modal sharing [`Overlay::Bar`] currently wants the overlay visible.
pub(crate) fn want_bar_overlay(s: &State) -> bool {
    s.bar.open
        || s.tab_menu.is_some()
        || s.page_menu.is_some()
        || s.confirm.is_some()
        || s.switcher.is_visible()
}

/// Puts the bar's window up or takes it away, as [`want_bar_overlay`] says. `refocus` gives it the
/// keys again though it is up.
pub(crate) fn sync_bar_overlay(s: &mut State, refocus: bool, tx: &mut Tx) {
    // A background run (live checks) must never become the active app, and the bar's launcher
    // panel takes the keys whenever it shows: there the bar and its menus run without a window.
    if s.bar_inline || !HAS_OVERLAY_WINDOWS.load(Ordering::Relaxed) || lointain_engine::is_background() {
        return;
    }
    let want = want_bar_overlay(s);
    let mut placer = LivePlacer::new(tx, s.bar_inline, s.scheme, s.engine.as_mut());
    let _ = s.overlays.sync_bar(want, refocus, &mut placer);
}

/// The same for paths without `&mut Tx` (e.g. `dismiss_*_quiet`), which only ever close or resize it.
pub(crate) fn sync_bar_overlay_no_tx(s: &mut State) {
    if s.bar_inline || !HAS_OVERLAY_WINDOWS.load(Ordering::Relaxed) || lointain_engine::is_background() {
        return;
    }
    let want = want_bar_overlay(s);
    let mut placer = NoTxPlacer { engine: s.engine.as_mut() };
    let _ = s.overlays.sync_bar(want, false, &mut placer);
}

/// Exhaustive logical-activity check used by [`reclaim_idle_overlays`] alongside each slot's
/// own presentation state (`is_overlay_shown_or_placed`).
fn overlay_logically_active(s: &State, o: Overlay) -> bool {
    match o {
        Overlay::Bar => want_bar_overlay(s),
        Overlay::Drag => s.drag.is_some(),
        Overlay::Hover => s.hover_preview.is_visible(),
        Overlay::Status => s.link_status.is_visible(),
        Overlay::Toast => s.visible_toast().is_some(),
        Overlay::Peek => s.peek.is_visible(),
        Overlay::Preview => s.link_preview.is_some(),
        Overlay::Quick => s.quick_preview.is_some(),
        Overlay::NavHistory => s.nav_history.is_visible() || s.split_hover.visible(),
        // `place_agent` and `place_report` run earlier in `poll_inner`; while visible or opening,
        // `is_overlay_shown_or_placed` keeps them active via their slot `rect` or `pending_show`.
        Overlay::Agent | Overlay::Report => false,
    }
}

/// Closes lazily-opened secondary overlay windows that have been hidden for
/// [`OVERLAY_IDLE_CLOSE_SECS`], freeing their Metal swapchains during long sessions.
fn reclaim_idle_overlays(s: &mut State, clock: f64, tx: &mut Tx) {
    if s.bar_inline || !HAS_OVERLAY_WINDOWS.load(Ordering::Relaxed) {
        return;
    }
    let active = Overlay::ALL.map(|o| overlay_logically_active(s, o));
    let mut placer = LivePlacer::new(tx, s.bar_inline, s.scheme, s.engine.as_mut());
    let _ = s.overlays.reclaim_idle(|o| active[o.index()], clock, OVERLAY_IDLE_CLOSE_SECS, &mut placer);
}

/// Takes the overlay windows `main` made into `State` and keeps them out of the page's window
/// group once each has a window number (some get one only after they first show).
fn attach_overlay_windows(s: &mut State) {
    let effects = s.overlays.attach_windows(
        |o| OVERLAY_WINDOWS.with(|w| w.borrow_mut()[o.index()].take()),
        |_o, elapsed| {
            let ms = elapsed.as_secs_f64() * 1000.0;
            UI_PERF.with(|g| {
                let mut g = g.borrow_mut();
                let p = g.get_or_insert_with(UiPerf::default);
                p.overlay_opens += 1;
                p.overlay_open_max_ms = p.overlay_open_max_ms.max(ms);
            });
        },
    );
    for fx in effects {
        apply_overlay_host_effect(s.engine.as_mut(), overlay::OverlayHostEffect::ExcludeFromParent(fx.window_number));
        // The bar takes the keys at any press.
        if fx.dress_overlay {
            apply_overlay_host_effect(s.engine.as_mut(), overlay::OverlayHostEffect::DressOverlay(fx.window_number));
        }
    }
}

fn poll_inner(s: &mut State, clock: f64, tx: &mut Tx, kinds: &mut Vec<&'static str>) -> bool {
    let mut changed = false;
    if HAS_OVERLAY_WINDOWS.load(Ordering::Relaxed) {
        attach_overlay_windows(s);
    }
    if let Some(d) = &mut s.drag
        && let Some(at) = tx.active_app_drag().and_then(|info| info.pointer())
        && d.at != Some(at)
    {
        d.at = Some(at);
        changed = true;
    }
    if s.drag_folder_hover.is_some() && s.step_drag_folder_hover(clock, tx) {
        changed = true;
    }
    if s.spaces_footer.drag_arrow.is_some() && spaces_footer::step_drag_arrow(s, clock, tx) {
        changed = true;
    }
    if s.spaces_footer.reorder.is_some_and(|r| r.active && r.edge_dir != 0)
        && spaces_footer::step_reorder_edge_scroll(s, clock, tx)
    {
        changed = true;
    }
    changed |= spaces_footer::rest(s, clock, tx);
    sync_bar_overlay(s, false, tx);
    place_hud_overlay(s, Overlay::Drag, drag_presentation(s), tx);
    // A plain load first: an idle frame reads the flags without writing to them.
    if HAS_SUGGESTER.load(Ordering::Relaxed) && HAS_SUGGESTER.swap(false, Ordering::Acquire) {
        s.suggester = SUGGESTER.with(|c| c.borrow_mut().take());
    }
    for e in s.engine.take_events() {
        kinds.push(event_kind(&e));
        let stray_close = matches!(&e, lointain_engine::Event::Closed(k) if k.tab().is_none_or(|id| s.b.tab(id).is_none()));
        if !stray_close
            && let Some(word) = report::word(&e)
        {
            s.reports.note(s.b.private_space().is_some(), word);
        }
        changed |= s.on_engine(e, tx);
    }
    if s.engine.flush_pending() {
        s.shown = None;
    }
    #[cfg(feature = "tooling")]
    scenes::dress(s);
    #[cfg(feature = "tooling")]
    scenes::text_size(s);
    changed |= s.follow_appearance();
    follow_theme_appearance(s, tx);
    bar_numbers::poll(s, clock);
    changed |= bar::settle_focus(s, clock, tx);
    bar::sync_card_rect(s);
    changed |= switcher::poll(s, clock, tx);
    changed |= tab_menu::settle_focus(s, clock, tx);
    changed |= page_menu::settle_focus(s, clock, tx);
    changed |= sidebar_peek::poll(s, clock, tx);
    changed |= sidebar_keys::poll(s, tx);
    changed |= s.poll_pending_move(clock, tx);
    changed |= hover_preview::poll(s, clock, tx);
    changed |= copy_hint::poll(s, clock, tx);
    changed |= zoom::poll(s, clock, tx);
    changed |= extensions::close_left_popup(s);
    changed |= extensions::follow_active(s);
    changed |= extensions::rest(s, clock, tx);
    changed |= extensions::poll_readout(s, clock, tx);
    changed |= nav_history::poll(s, clock, tx);
    changed |= sleep::poll(s, clock, tx);
    if let Some((key, ring)) = s.restore_focus.take() {
        tx.focus(key, ring);
    }
    changed |= ipc::poll(s, tx);
    changed |= agent_rows::poll(s, clock, tx);
    changed |= agent_task::poll(s, clock, tx);
    changed |= chatgpt::poll(s);
    changed |= agent_pill::poll(s, clock, tx);
    changed |= report::poll(s, tx);
    changed |= poke::poll(s, tx);
    changed |= find::poll(s);
    changed |= suggest::poll(s);
    changed |= history::poll(s, tx);
    changed |= welcome::poll(s, clock, tx);
    changed |= bookmark_import::poll(s, tx);
    settings::agent::poll(s, clock, tx);
    changed |= settings::poll(s);
    changed |= keychain_hint(s, tx);
    spaces_footer::sync(s);
    // Each Space's list opens at its top, as the swipe between Spaces draws it.
    if s.sidebar_scroll_space != Some(s.b.active_space) {
        if s.sidebar_scroll_space.replace(s.b.active_space).is_some() {
            tx.scroll_to_instant("sidebar-scroll", 0.0, 0.0);
        }
        s.revealed = None;
    }
    // With more tabs than fit, the one you are on is always in sight.
    let active = s.b.current().active;
    if active != s.revealed {
        s.revealed = active;
        if let Some(id) = active {
            tx.scroll_into_view(format!("tab-{}", id.0));
        }
    }
    // After everything that can toggle the sidebar this poll, so a toggle starts moving now.
    // A swipe's settle draws each frame where the clock says, not eased again by the commit.
    if space_swipe::step(s, clock) {
        changed = true;
        tx.instant();
        tx.wake_after(Duration::ZERO);
    }
    let sliding = s.step_sidebar(clock, s.peek.reduced_motion.get());
    if sliding {
        changed = true;
        tx.wake_after(Duration::ZERO);
    }
    if s.step_drop_preview(clock) {
        changed = true;
        tx.wake_after(Duration::ZERO);
    }
    let has_dir = s.dir.as_os_str() != "/nonexistent";
    let cfg_changed = has_dir && CONFIG_CHANGED.load(Ordering::Relaxed) && CONFIG_CHANGED.swap(false, Ordering::SeqCst);
    let keys_changed = has_dir && KEYS_CHANGED.load(Ordering::Relaxed) && KEYS_CHANGED.swap(false, Ordering::SeqCst);
    changed |= poll_file_signals(s, cfg_changed, keys_changed);
    if std::mem::take(&mut s.reload_files) {
        changed |= s.reload();
    }
    if EXTENSIONS_CHANGED.load(Ordering::Acquire) && EXTENSIONS_CHANGED.swap(false, Ordering::AcqRel) {
        let preloaded = PENDING_EXTENSIONS.lock().ok().and_then(|mut slot| slot.take());
        changed |= s.extensions_changed_on_disk(preloaded);
    }
    if s.ext_bridge.waiting() {
        if crate::ext_bridge::poll(s) {
            changed = true;
        }
        if let Some(wait) = crate::ext_bridge::wake_in(s) {
            tx.wake_after(wait);
        }
    }
    if s.bar.open
        && s.bar.first_frame_ms.is_none()
        && let Some(t) = s.bar.opened_at
    {
        // The first frame after the key: what the person waits for.
        s.bar.first_frame_ms = Some(t.elapsed().as_secs_f64() * 1000.0);
        changed = true;
    }
    if s.toast.active().is_some() {
        if let Some(prev) = s.toast_last_clock.replace(clock) {
            let dt_ms = ((clock - prev).max(0.0) * 1000.0).round() as u64;
            if dt_ms > 0 && s.toast.tick(dt_ms) {
                s.toast_measured_size = None;
                changed = true;
            }
        }
        if let Some(wake_ms) = s.toast.next_wake_ms() {
            tx.wake_after(Duration::from_millis(wake_ms.max(16)));
        }
    } else {
        s.toast_last_clock = None;
    }
    let waiting = s.held.len();
    if let Some(secs) = s.reap_held(clock) {
        tx.wake_after(Duration::from_secs_f64(secs));
    }
    // An open shelf says what is kept: only then is a page going worth a redraw.
    changed |= waiting != s.held.len() && s.on_shelf();
    shelf::poll(s, clock, tx);
    changed |= history_expiry::poll(s, clock, tx);
    changed |= history_store::poll(s);
    history_sweep::poll(s);
    if let Some(wait) = history_sweep::wake_in(s) {
        tx.wake_after(wait);
    }
    ext_mirror::poll(s);
    if let Some(wait) = ext_mirror::wake_in(s) {
        tx.wake_after(wait);
    }
    if let Some(fb) = &s.settings.feedback
        && !fb.is_err
    {
        if fb.at.elapsed() > Duration::from_secs(3) {
            s.settings.feedback = None;
            changed = true;
        } else {
            tx.wake_after_key(wakes::SETTINGS_NOTE, Duration::from_millis(500));
        }
    }
    changed |= link_status::reconcile(s);
    changed |= s.row_motion.get_mut().poll(clock, tx);
    keep_window_place(s, tx);
    sync_pinned_tabs(s);
    place_page(s);
    // Standalone external window (outside the main browser window's child stack).
    place_quick_preview(s, tx);
    changed |= place_child_overlays(s, clock, tx);
    step_shadows(s, clock, tx);
    reclaim_idle_overlays(s, clock, tx);
    // The file or a command changed it after the windows were told: told now, the glass turns in the
    // same frame as the words on it. One comparison when nothing did.
    follow_theme_appearance(s, tx);
    s.save_session();
    if changed && s.bar.open {
        // Rows that moved are stamped on the next frame (`bar_numbers::poll`).
        tx.wake_after(Duration::ZERO);
    }
    if sliding {
        // Drawn where the clock says: eased again, it trailed its own edge and came to rest late.
        tx.instant();
    } else if changed {
        tx.animated();
    }
    changed
}

/// The window's frame as last seen, written once more as the process exits.
pub static LAST_FRAME: std::sync::Mutex<Option<[f64; 4]>> = std::sync::Mutex::new(None);

/// Writes the session's last changes and the window's place as the app quits, however it quits
/// (⌘Q, the bar's Quit, the Dock, a script): Rune's quit hook runs before the process ends, so
/// what changed in its last half second is kept too.
pub fn on_quit(s: &mut State, _tx: &mut Tx) {
    settings::save_fields(s);
    s.flush_unsaved_config_edits();
    ipc::stop_server();
    agent_rows::quit(s);
    agent_task::quit(s);
    s.reports.quit(&s.dir);
    // The save thread ends with the process: what changed in the last half second goes now,
    // together with the window's final place, ordered and flushed atomically before exit.
    s.save_session();
    let frame = s.engine.window_frame().or(*LAST_FRAME.lock().unwrap());
    if let Some(saver) = &s.saver {
        if let Some(f) = frame {
            saver.save_window(lointain_core::window::Saved::from_rect(f));
            eprintln!("lointain: window place saved at quit {:?}", f.map(f64::round));
        }
        saver.flush();
    }
    // The process ends after this hook: cookies Chromium has not written yet go now.
    s.engine.flush_cookies(); // sweep: allow, writes to disk only, nothing a replay can see
    s.history_store.close(Duration::from_secs(3));
    if std::env::var_os("LOINTAIN_PERF").is_some() {
        eprintln!("{}", ui_perf_line());
        // Here, not in `engine::shutdown`: the process ends after this hook, before main's tail.
        eprintln!("{}", lointain_engine::perf_line());
    }
    if let Some(line) = lointain_engine::background_line() {
        eprintln!("{line}");
    }
}

/// Puts the window back where it was last run (made to fit today's screens), then keeps its
/// place in `window.json` once it has been still for half a second.
fn keep_window_place(s: &mut State, tx: &mut Tx) {
    let Some(now) = s.engine.window_frame() else { return };
    if let Some(saved) = s.saved_window.take() {
        let min = spec().min_size.map(|(w, h)| (w as f64, h as f64)).unwrap_or((720.0, 480.0));
        match lointain_core::window::fit(saved.rect(), &s.engine.screen_areas(), min) {
            Some(r) => {
                eprintln!("lointain: window placed {:?} (saved {:?})", r.map(f64::round), saved.rect().map(f64::round));
                s.engine.host(Host::SetWindowFrame(r));
                s.shown = None;
                s.window_seen = Some((r, std::time::Instant::now(), true));
            }
            None => eprintln!("lointain: saved window place {:?} not usable", saved.rect()),
        }
        return;
    }
    const STILL: Duration = Duration::from_millis(500);
    match &mut s.window_seen {
        Some((f, at, saved)) if *f == now => {
            if !*saved && at.elapsed() >= STILL {
                *saved = true;
                *LAST_FRAME.lock().unwrap() = Some(now);
                if let Some(saver) = &s.saver {
                    saver.save_window(lointain_core::window::Saved::from_rect(now));
                    eprintln!("lointain: window place saved {:?}", now.map(f64::round));
                }
            } else if !*saved {
                tx.wake_after(STILL - at.elapsed());
            }
        }
        _ => {
            // The first sighting is the restored or default place: nothing new to save yet.
            let first = s.window_seen.is_none();
            s.window_seen = Some((now, std::time::Instant::now(), first));
            *LAST_FRAME.lock().unwrap() = Some(now);
            if !first {
                tx.wake_after(STILL);
            }
        }
    }
}

/// If no page has loaded several seconds after the first one started, Chromium is most likely
/// waiting on the macOS keychain, whose password prompt can open on another display or behind
/// a window. Say so once, instead of leaving a blank page.
fn keychain_hint(s: &mut State, tx: &mut Tx) -> bool {
    const WAIT: Duration = Duration::from_secs(8);
    let Some(at) = s.first_load else { return false };
    if !s.real_keychain || !s.nothing_loaded {
        return false;
    }
    if at.elapsed() < WAIT {
        tx.wake_after(WAIT - at.elapsed());
        return false;
    }
    s.first_load = None;
    let hint = lointain_core::toast::Toast::persistent_info(
        "Waiting on macOS Keychain: choose Always Allow (the prompt may be on another display)",
    )
    .with_source(lointain_core::toast::ToastSource::Keychain);
    s.push_toast(hint);
    eprintln!("lointain: no page loaded {}s after the first started: keychain prompt hint shown", WAIT.as_secs());
    true
}

/// Light themes get the light system appearance and dark themes the dark one, so the bar's
/// frosted material reads as the theme's surface instead of the Mac's own setting. The toast
/// and the nav-history window (the split rail too) follow the chrome around them, which is
/// dark in Private Night as well: their native glass drops their own fill, so on a dark Mac a
/// light theme's dark ink would otherwise sit on dark glass.
fn follow_theme_appearance(s: &mut State, tx: &mut Tx) {
    let dark = s.theme.dark();
    let chrome_dark = toast::is_dark(s);
    if s.scheme == Some((dark, chrome_dark)) {
        return;
    }
    // The glass turns at once. Colours that faded behind it would pass the words on the way, both
    // the same grey.
    if s.scheme.is_some_and(|(was, _)| was != dark) {
        tx.color_motion(rune::Spring::NONE);
    }
    let of = |dark: bool| if dark { rune::ColorScheme::Dark } else { rune::ColorScheme::Light };
    tx.set_color_scheme(of(dark));
    for (o, w) in s.overlays.windows() {
        apply_overlay_scheme(o, w, dark, chrome_dark);
    }
    s.scheme = Some((dark, chrome_dark));
}

// ---- Where the page goes: the card, pages and overlays ------------------------------------------

/// Where the card is this frame. The laid-out slot is a frame old while the sidebar slides, so
/// the card is worked out from this frame's slide, as the view lays it out; the page then moves
/// with the card instead of trailing it. At rest it equals the laid-out slot; debug runs log
/// `[place] mismatch` when it does not.
pub(crate) fn card_rect(s: &State, laid: [f32; 4]) -> [f32; 4] {
    card_rect_at(s, laid, s.sidebar_shown)
}

/// Whether the page slides at one size while the sidebar moves (the default) or is resized on
/// every frame of the slide (`LOINTAIN_SIDEBAR_RESIZE=live`, the old way, kept for a comparison).
fn live_sidebar_resize() -> bool {
    static LIVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LIVE.get_or_init(|| std::env::var("LOINTAIN_SIDEBAR_RESIZE").is_ok_and(|v| v == "live"))
}

/// The rect the page windows get this frame. At rest it is the card. While the sidebar slides,
/// a new size would make Chromium lay out and paint the page again on every frame, a frame or
/// more behind its window: the page flickers, trails the card and its edge ripples. So the page
/// keeps one size for the whole slide, the smaller of where the slide started and where it
/// ends, and only moves with the card's edge next to the sidebar: opening resizes it once at
/// the start, closing once at the end. The strip left over is the page's colour (`page_ground`).
pub(crate) fn page_card_rect(s: &State, laid: [f32; 4]) -> [f32; 4] {
    page_card_rect_with(s, laid, live_sidebar_resize())
}

fn page_card_rect_with(s: &State, laid: [f32; 4], live: bool) -> [f32; 4] {
    let card = card_rect(s, laid);
    let Some((_, from)) = s.sidebar_anim.filter(|_| !live) else { return card };
    let to = if s.sidebar { 1.0 } else { 0.0 };
    let [_, _, fw, fh] = card_rect_at(s, laid, from);
    let [_, _, tw, th] = card_rect_at(s, laid, to);
    let (w, h) = (fw.min(tw).min(card[2]), fh.min(th).min(card[3]));
    let [x, y, cw, _] = card;
    // Anchored to the edge the sidebar pushes, so the page moves with it.
    let x = if view::sidebar_on_right(s) { x + cw - w } else { x };
    [x, y, w, h]
}

/// Whether a web page is alone on screen, with no card drawn behind it: it fills the card's
/// place and its window's rounded corners are its edge. Rune's frames reach the screen a frame
/// or two after a page window moves, so a card drawn behind the page trailed it (a ripple at
/// its edge while the sidebar slid). Native tabs, the start screen, a crashed page and a split
/// keep their cards. `LOINTAIN_PAGE_CARD=rune` keeps the card, for a comparison.
pub(crate) fn page_without_card(s: &State) -> bool {
    matches!(split::layout(s), split::Layout::Single) && s.b.current().active.is_some_and(|t| bare_page(s, t))
}

/// Whether `t` is a web page whose window is made, so it fills its place with no card behind
/// it: alone ([`page_without_card`]) or as a split's half (`split::pane` draws no card there).
pub(crate) fn bare_page(s: &State, t: lointain_core::TabId) -> bool {
    static RUNE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *RUNE.get_or_init(|| std::env::var("LOINTAIN_PAGE_CARD").is_ok_and(|v| v == "rune")) {
        return false;
    }
    s.engine_live && !s.welcome.open && !s.is_native_tab(t) && !s.is_recovery_tab(t) && s.pages.is_live(t)
}

fn card_rect_at(s: &State, laid: [f32; 4], shown: f32) -> [f32; 4] {
    let g = s.theme.layout.gutter;
    let v = shown.clamp(0.0, 1.0);
    let lerp = |a: f32, b: f32| a + (b - a) * v;
    let on_right = view::sidebar_on_right(s);
    let right_pad = if on_right { s.theme.layout.sidebar_width * v + lerp(g, 0.0) } else { g };
    // The window's real size when known: right after a resize (the restored place, say) the
    // laid-out slot is a frame old, and Rune draws no frame at all while the screen is locked.
    let (win_w, win_h) = match s.engine.window_frame() {
        Some([_, _, w, h]) => (w as f32, h as f32),
        None => (laid[0] + laid[2] + right_pad, laid[1] + laid[3] + g),
    };
    if on_right {
        let x = g;
        let y = 38.0;
        [x, y, (win_w - x - right_pad).max(1.0), (win_h - y - g).max(1.0)]
    } else {
        let x = s.theme.layout.sidebar_width * v + lerp(g, 0.0);
        let y = lerp(38.0, g);
        [x, y, (win_w - x - g).max(1.0), (win_h - y - g).max(1.0)]
    }
}

/// Geometry for overlays rendered before the first page layout has reported its slot.
fn initial_card_rect(s: &State, win_size: (f32, f32)) -> [f32; 4] {
    let g = s.theme.layout.gutter;
    let v = s.sidebar_shown.clamp(0.0, 1.0);
    let lerp = |a: f32, b: f32| a + (b - a) * v;
    let on_right = crate::view::sidebar_on_right(s);
    let (win_w, win_h) = win_size;
    if on_right {
        let right_pad = s.theme.layout.sidebar_width * v + lerp(g, 0.0);
        [g, 38.0, (win_w - g - right_pad).max(1.0), (win_h - 38.0 - g).max(1.0)]
    } else {
        let x = s.theme.layout.sidebar_width * v + lerp(g, 0.0);
        let y = lerp(38.0, g);
        [x, y, (win_w - x - g).max(1.0), (win_h - y - g).max(1.0)]
    }
}

fn sync_pinned_tabs(s: &mut State) {
    let mut count = 0usize;
    let mut same = true;
    for sp in &s.b.spaces {
        for id in &sp.pinned {
            if s.pinned_tabs_sent.get(count) != Some(&(*id).into()) {
                same = false;
                break;
            }
            count += 1;
        }
        if !same {
            break;
        }
    }
    if same && count == s.pinned_tabs_sent.len() {
        return;
    }
    let next: Vec<lointain_engine::PageKey> = s.b.spaces.iter().flat_map(|sp| sp.pinned.iter().map(|&id| id.into())).collect();
    s.pinned_tabs_sent = next.clone();
    s.engine.host(Host::PinnedTabs(next));
}

fn clear_preview_cef(engine: &mut dyn lointain_engine::Engine, slot: &mut Option<(u32, lointain_engine::PageKey, [f64; 4])>) {
    if let Some((host_window, _, _)) = slot.take() {
        engine.host(Host::ShowPreview {
            host_window,
            tab: None,
            rect: [0.0; 4],
            corner_radius: link_preview::CARD_RADIUS as f64,
        });
    }
}

fn sync_preview_cef(
    engine: &mut dyn lointain_engine::Engine,
    slot: &mut Option<(u32, lointain_engine::PageKey, [f64; 4])>,
    target: (u32, lointain_engine::PageKey, [f64; 4]),
) {
    if *slot != Some(target) {
        *slot = Some(target);
        engine.host(Host::ShowPreview {
            host_window: target.0,
            tab: Some(target.1),
            rect: target.2,
            corner_radius: link_preview::CARD_RADIUS as f64,
        });
    }
}

fn place_link_preview(s: &mut State, clock: f64, tx: &mut Tx) {
    if s.bar_inline {
        return;
    }
    let want_overlay = s.link_preview.as_ref().map(|p| {
        let laid = s.slot.unwrap_or([0.0, 0.0, WINDOW.0, WINDOW.1]);
        let card = card_rect(s, laid);
        let area = [card[0] as f64, card[1] as f64, card[2] as f64, card[3] as f64];
        let win_w = whole_window(s)[2];
        let cef = link_preview::cef_rect_in_overlay(area, win_w);
        (p.key, area, cef)
    });
    if want_overlay.is_none() {
        clear_preview_cef(s.engine.as_mut(), &mut s.preview_cef_rect);
    }
    let area = want_overlay.map(|(_, area, _)| area);
    let step = place_panel_overlay(s, Overlay::Preview, overlay::PanelPresentation::plain(area), clock, tx);
    if let Some((key, _, cef)) = want_overlay
        && step.attached
        && let Some(n) = step.window_number
    {
        sync_preview_cef(s.engine.as_mut(), &mut s.preview_cef_rect, (n, key, cef));
    }
}

fn place_quick_preview(s: &mut State, tx: &mut Tx) {
    if s.bar_inline {
        return;
    }
    let want = s.quick_preview.as_ref().map(|q| (q.key, q.frame, link_preview::quick_cef_rect(q.frame)));
    if want.is_none() {
        clear_preview_cef(s.engine.as_mut(), &mut s.quick_cef_rect);
    }
    let want_frame = want.map(|(_, frame, _)| frame);
    let step = {
        let mut placer = LivePlacer::new(tx, s.bar_inline, s.scheme, s.engine.as_mut());
        s.overlays.step_standalone(Overlay::Quick, want_frame, &mut placer)
    };
    if let Some((key, _, cef)) = want
        && let Some(n) = step.window_number
    {
        sync_preview_cef(s.engine.as_mut(), &mut s.quick_cef_rect, (n, key, cef));
    }
}

// ---- Placing the notices: the agent's pill and the toast -------------------------------------------

/// Pure presentation builder for `Overlay::Agent` so caller geometry and shadow deadlines are
/// testable headlessly with `bar_inline = false`.
fn agent_presentation(s: &State) -> overlay::PanelPresentation {
    let want = (!s.bar_inline).then(|| agent_pill::overlay_rect(s, card_rect(s, s.slot.unwrap_or([0.0, 0.0, WINDOW.0, WINDOW.1])))).flatten();
    overlay::PanelPresentation {
        rect: want,
        exit_secs: None,
        shadow_secs: Some(motion::LEAVES),
        shadow_until: agent_pill::growing_until(s),
    }
}

/// The agent's pill or its card: where the person put it over the page, or nowhere. Called on every
/// step of a drag too, so it goes with the hand and not a frame after it. True when its window
/// changed: what is in it is laid out from the window's corner, so it is drawn again.
pub(crate) fn place_agent(s: &mut State, tx: &mut Tx) -> bool {
    let pres = agent_presentation(s);
    let clock = tx.clock();
    let step = place_panel_overlay(s, Overlay::Agent, pres, clock, tx);
    grant_overlay_keys(s, Overlay::Agent, agent_pill::asks_for_keys, tx);
    step.rect_changed
}

/// Takes the shadows again on every frame of what moves, and for a few more: a frame is on screen a
/// little after it is drawn. macOS draws the shadow of a transparent window from a picture it took
/// of it when the window last changed size: the card's stayed around the pill it closed to, and
/// went all at once.
fn step_shadows(s: &mut State, clock: f64, tx: &mut Tx) {
    const LATER: f64 = 0.1;
    if !s.overlays.has_shadows() {
        return;
    }
    let mut numbers = [0u32; Overlay::ALL.len()];
    let mut count = 0usize;
    let more = s.overlays.step_shadows(clock, LATER, |_, number| {
        if let Some(n) = number
            && count < numbers.len()
        {
            numbers[count] = n;
            count += 1;
        }
    });
    for &n in &numbers[..count] {
        s.engine.host(Host::Reshadow(n)); // sweep: allow, needs its overlay window, which a headless run has none of
    }
    if more && !s.bar_inline {
        tx.wake_after(Duration::ZERO);
    }
}

/// Pure presentation builder for `Overlay::Report`.
fn report_presentation(s: &State) -> overlay::PanelPresentation {
    let want = (!s.bar_inline).then(|| report::overlay_rect(s, card_rect(s, s.slot.unwrap_or([0.0, 0.0, WINDOW.0, WINDOW.1])))).flatten();
    overlay::PanelPresentation::plain(want)
}

/// The report's card, in the page's corner. True when its window changed: it is drawn again.
fn place_report(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let step = place_panel_overlay(s, Overlay::Report, report_presentation(s), clock, tx);
    grant_overlay_keys(s, Overlay::Report, report::asks_for_keys, tx);
    step.rect_changed
}

/// Pure presentation builder for `Overlay::Toast` plus whether the agent pill is mid-growth and
/// needs an immediate frame wake.
fn toast_presentation(s: &State, clock: f64) -> (overlay::PanelPresentation, bool) {
    let mut need_wake = false;
    let active_want = if s.visible_toast().is_some() && !s.bar_inline && !s.welcome.open {
        let laid = s.slot.unwrap_or([0.0, 0.0, WINDOW.0, WINDOW.1]);
        let mut card = card_rect(s, laid);
        card[3] -= agent_pill::clearance_at(s, clock);
        card[2] -= report::beside(s, card[2]);
        need_wake = agent_pill::growing(s);
        Some(toast::overlay_rect(card, s.toast_measured_size, toast::cap(s)))
    } else {
        None
    };
    let pres = overlay::PanelPresentation {
        rect: active_want,
        exit_secs: Some(motion::LEAVES),
        shadow_secs: Some(motion::LEAVES),
        shadow_until: None,
    };
    (pres, need_wake)
}

fn place_toast(s: &mut State, clock: f64, tx: &mut Tx) {
    let (pres, need_wake) = toast_presentation(s, clock);
    if need_wake {
        tx.wake_after(Duration::ZERO);
    }
    place_panel_overlay(s, Overlay::Toast, pres, clock, tx);
}

fn mark_overlays_unattached(s: &mut State) {
    s.overlays.mark_all_child_unattached();
}

/// Marks child overlays unattached on display configuration changes, requesting a one-shot
/// keyboard refocus on `Overlay::Bar` only when an active confirm dialog is open while Lointain
/// is the frontmost app (other `Bar` modals already recover focus via `settle_focus`).
fn handle_display_resync(s: &mut State) {
    s.overlays.mark_display_resync(s.confirm.is_some() && s.engine.app_active());
}

fn place_page(s: &mut State) {
    if !s.engine_live {
        return;
    }
    if lointain_engine::take_overlays_need_resync() {
        handle_display_resync(s);
    }
    if s.welcome.open {
        let hidden = (None, [0.0, 0.0, 1.0, 1.0], None);
        if s.shown != Some(hidden) {
            s.engine.host(Host::Show(None, [0.0, 0.0, 1.0, 1.0], None));
            s.shown = Some(hidden);
        }
        return;
    }
    let Some(laid) = s.slot else { return };
    // A split's other page is made when it first comes on screen, as the active one is (a
    // restored split, or switching back to a space with one).
    if let Some(p) = s.b.active_split().zip(s.b.current().active).and_then(|(sp, a)| sp.partner(a)) {
        s.ensure_engine_tab(p);
    }
    let [x, y, w, h] = page_card_rect(s, laid);
    if s.sidebar_anim.is_none()
        && [x, y, w, h].iter().zip(laid).any(|(a, b)| (a - b).abs() > 0.5)
        && std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty())
    {
        eprintln!("[place] mismatch card={:?} laid={laid:?}", [x, y, w, h]);
    }
    // A web page fills its place (no card behind it). Otherwise inside the card's border (1 pt
    // for the usual hairline, more for a thicker theme edge), so the edge stays visible.
    let edge = s.theme.borders.page.width.max(1.0);
    let inset = |t: Option<lointain_core::TabId>, [x, y, w, h]: [f32; 4]| {
        let i = if t.is_some_and(|t| bare_page(s, t)) { 0.0 } else { edge };
        [x + i, y + i, w - 2.0 * i, h - 2.0 * i]
    };
    // A split shares the card between two pages; a dragged tab's preview leaves one half empty.
    // Native Settings tabs (`lointain://settings`) are filtered out by `split::place`.
    let (main, mine, partner) = split::place(s, [x, y, w, h]);
    let rect = inset(main, mine);
    let partner = partner.map(|(t, r)| (t, inset(Some(t), r)));
    let target = (main.filter(|t| s.pages.is_live(*t)), rect, partner);
    if s.shown != Some(target) {
        if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) {
            eprintln!("[place] sidebar={:.3} rect={:?} partner={partner:?}", s.sidebar_shown, rect.map(|v| v.round()));
        }
        let switched_page = s.shown.as_ref().map(|p| (p.0, p.2.map(|x| x.0))) != Some((target.0, target.2.map(|x| x.0)));
        s.engine.host(Host::ParentFromKeyWindowOnce);
        s.engine.host(Host::Show(target.0.map(Into::into), rect.map(|v| v as f64), partner.map(|(t, r)| (t.into(), r.map(|v| v as f64)))));
        s.shown = Some(target);
        // Switching to a different page window re-adopts it above sibling child windows; mark the
        // floating overlays for re-raising on the same frame (without re-parenting on sidebar slide).
        if switched_page {
            mark_overlays_unattached(s);
        }
    }
}

// These two popovers are mutually exclusive and share one non-activating panel above CEF.
fn place_nav_history_overlay(s: &mut State, clock: f64, tx: &mut Tx) {
    if s.split_hover.visible() && split::controls_rect(s).is_none() {
        s.split_hover = Default::default();
    }
    let want_rect = if s.nav_history.is_visible() && !s.bar_inline {
        s.nav_history.open.as_ref().map(|m| {
            let r = nav_history::compute_panel_rect(m.anchor, m.items.len(), s.nav_history.win_size.get(), &s.theme);
            [r[0] as f64, r[1] as f64, r[2] as f64, r[3] as f64]
        })
    } else if !s.bar_inline {
        split::controls_rect(s).map(|r| r.map(f64::from))
    } else {
        None
    };
    let _ = place_panel_overlay(s, Overlay::NavHistory, overlay::PanelPresentation::plain(want_rect), clock, tx);
}

fn whole_window_of(engine: &dyn lointain_engine::Engine) -> [f64; 4] {
    let [w, h] = engine.window_size().unwrap_or([f64::from(WINDOW.0), f64::from(WINDOW.1)]);
    [0.0, 0.0, w, h]
}

/// The browser window from corner to corner: where an overlay that floats anywhere over it goes.
pub(crate) fn whole_window(s: &State) -> [f64; 4] {
    whole_window_of(s.engine.as_ref())
}

fn drag_presentation(s: &State) -> overlay::HudPresentation {
    let want_drag_overlay = s.drag.is_some_and(|d| view::lifted_crosses_sidebar(s, d)) && s.drop_preview.is_none();
    overlay::HudPresentation::with_prewarm(want_drag_overlay, s.drag.is_some())
}

fn hover_presentation(s: &State) -> overlay::HudPresentation {
    let want = ((s.hover_preview.is_visible() && hover_preview::can_show_previews(s)) || poke::overlay_forced(Overlay::Hover)) && !s.bar_inline;
    overlay::HudPresentation::visible(want)
}

fn place_hover_overlay(s: &mut State, tx: &mut Tx) {
    place_hud_overlay(s, Overlay::Hover, hover_presentation(s), tx);
}

// ---- Keys and focus -----------------------------------------------------------------------------

/// The keys.toml chord for a key pressed in a Lointain window.
pub fn chord_of(ev: &KeyEvent) -> Option<lointain_core::keys::Chord> {
    use lointain_core::keys::{Chord, Key as K, unshift};
    let key = match &ev.key {
        // The US shifted pairs only apply with shift held: on another layout ⌘& (the 1 key on
        // AZERTY) is not ⌘7, and matches nothing, as before keys.toml.
        rune::Key::Command(c) => K::Char(if ev.mods.shift { unshift(*c) } else { c.to_ascii_lowercase() }),
        rune::Key::Text(t) if t == " " => K::Space,
        rune::Key::Text(t) if t.chars().count() == 1 => {
            let c = t.chars().next()?;
            K::Char(if ev.mods.shift { unshift(c) } else { c.to_ascii_lowercase() })
        }
        rune::Key::Up => K::Up,
        rune::Key::Down => K::Down,
        rune::Key::Left => K::Left,
        rune::Key::Right => K::Right,
        rune::Key::Tab => K::Tab,
        rune::Key::Enter => K::Enter,
        rune::Key::Escape => K::Escape,
        rune::Key::Backspace => K::Backspace,
        rune::Key::Delete => K::Delete,
        rune::Key::Home => K::Home,
        rune::Key::End => K::End,
        rune::Key::PageUp => K::PageUp,
        rune::Key::PageDown => K::PageDown,
        rune::Key::Function(n) if (1..=20).contains(n) => K::F(*n),
        _ => return None,
    };
    let m = ev.mods;
    let c = Chord { cmd: m.cmd, ctrl: m.ctrl, alt: m.alt, shift: m.shift, key };
    // Letters and digits only count as shortcuts with a modifier (typing in a field is not one).
    (c.cmd || c.ctrl || c.alt || matches!(key, K::F(_))).then_some(c)
}

/// Keys that reach the browser window itself (the page has its own handler in the engine).
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    use lointain_core::keys;
    if s.confirm.is_some() && confirm::on_key(s, ev, tx) {
        return true;
    }
    if s.switcher.is_active() && switcher::on_key(s, ev, tx) {
        return true;
    }
    // The bar's or Find's own Escape, also when its field lost the keys.
    if ev.key == rune::Key::Escape && s.bar.open {
        return s.bar.query.preedit().is_none() && bar::on_key(s, ev, tx);
    }
    // An input method composing on the agent's card keeps Escape: nothing under it closes.
    if ev.key == rune::Key::Escape && s.tab_menu.is_none() && s.page_menu.is_none() && agent_pill::composing(s) {
        return false;
    }
    if ev.key == rune::Key::Escape && s.link_preview.is_some() {
        s.dismiss_link_preview(tx);
        return true;
    }
    if s.tab_menu.is_none() && s.page_menu.is_none() && agent_pill::key_beside(s, ev, tx) {
        return true;
    }
    if s.tab_menu.is_some() && tab_menu::on_key(s, ev, tx) {
        return true;
    }
    if s.page_menu.is_some() && page_menu::on_key(s, ev, tx) {
        return true;
    }
    // An inline name field: Escape cancels it, and nothing else passes while it is open.
    let name_field = (s.renaming.as_ref().map(|(_, ed)| ed))
        .or(s.creating_space.as_ref())
        .or(s.folder_editor.as_ref().map(|ed| &ed.input));
    if let Some(field) = name_field {
        if ev.key != rune::Key::Escape || field.preedit().is_some() {
            return false;
        }
        if s.renaming.is_some() {
            s.cancel_space_rename(tx);
        } else if s.creating_space.is_some() {
            s.cancel_new_space(tx);
        } else {
            s.cancel_folder_editor();
            tx.animated();
        }
        return true;
    }
    if welcome::on_key(s, ev, tx) {
        return true;
    }
    // Recording a shortcut (keys.toml's, or an extension's): the keys go to it before the keymap.
    if (s.settings.recording_key.is_some() || s.ext_manager.recording_shortcut.is_some()) && settings::on_key(s, ev, tx) {
        return true;
    }
    if sidebar_keys::on_key(s, ev, tx) {
        return true;
    }
    if site_info::on_key(s, ev, tx) {
        return true;
    }
    if zoom::on_key(s, ev, tx) {
        return true;
    }
    if nav_history::on_key(s, ev, tx) {
        return true;
    }
    if ev.key == rune::Key::Escape && s.downloads_drawer.open {
        if s.downloads_drawer.query.preedit().is_some() {
            return false;
        }
        s.close_downloads_drawer(tx);
        return true;
    }
    if ev.key == rune::Key::Escape && s.copy_hint.is_active() {
        let was_visible = s.copy_hint.dismiss_escape();
        if was_visible {
            tx.animated();
            return true;
        }
    }
    if ev.key == rune::Key::Escape && s.hover_preview.is_visible() {
        s.hover_preview.dismiss_escape(s.hovered);
        tx.animated();
        return true;
    }
    if ev.key == rune::Key::Escape && (s.drag.is_some() || s.spaces_footer.reorder.is_some()) {
        s.cancel_drag();
        tx.animated();
        return true;
    }
    if ev.key == rune::Key::Escape && !s.tab_selection.is_empty() {
        s.clear_tab_selection();
        tx.animated();
        return true;
    }
    if ev.key == rune::Key::Escape && s.peek.is_visible() {
        sidebar_peek::dismiss(s, tx);
        return true;
    }
    if settings::on_key(s, ev, tx) {
        return true;
    }
    if history::on_key(s, ev, tx) {
        return true;
    }
    if ev.key == rune::Key::Escape && s.visible_toast().is_some() {
        s.dismiss_toast();
        tx.animated();
        return true;
    }
    if ev.key == rune::Key::Escape && s.private_info_open && s.b.in_private() && s.b.current().active.is_none() {
        s.private_info_open = false;
        tx.animated();
        return true;
    }
    if ev.mods.alt
        && !ev.mods.cmd
        && !ev.mods.ctrl
        && !ev.mods.shift
        && let Some(id) = s.spaces_footer.focused_space
    {
        let dir: isize = match ev.key {
            rune::Key::Left => -1,
            rune::Key::Right => 1,
            _ => 0,
        };
        if dir != 0 {
            let _ = s.cancel_space_reorder();
            if spaces_footer::reorder_space_step(s, id, dir, false, tx) {
                tx.focus(format!("space-{}", id.0), true);
            }
            return true;
        }
    }
    if let Some(reverse) = switcher::is_ctrl_tab_chord(s, ev) {
        switcher::step(s, reverse, tx);
        return true;
    }
    let bound = |c: lointain_core::keys::Chord| s.keymap().lookup(&c).map(str::to_string);
    // On a layout whose digits need shift (AZERTY), a ⌘ digit with no command under what it types
    // goes by where it sits, as Chromium reads it in a page.
    let by_place = || {
        let (m, n) = (ev.mods, bar_numbers::physical_digit(tx)?);
        let key = keys::Key::Char(char::from(b'0' + n as u8));
        (m.cmd && !m.shift).then_some(keys::Chord { cmd: true, ctrl: m.ctrl, alt: m.alt, shift: false, key })
    };
    let Some(id) = chord_of(ev).and_then(bound).or_else(|| by_place().and_then(bound)) else { return start::on_key(s, ev, tx) };
    // A page-first key belongs to the text field it is typed in, as to a page's (⌃D deletes
    // forward): nothing of Lointain's runs while someone types.
    if keys::page_first(&id) && tx.text_focused() {
        return false;
    }
    if (keys::once_per_press(&id) || id == "find.open") && tx.key_repeat() {
        return true;
    }
    s.shortcut(&id, tx);
    true
}

/// Main window focus changes: cancels any pending peek reveal or hides a visible peek card when
/// Lointain loses app activation. The welcome looks at the person's agent when they come back.
pub fn on_focus(s: &mut State, focused: bool, tx: &mut Tx) {
    if focused {
        welcome::came_back(s);
    } else {
        sidebar_keys::on_window_blur(s, tx);
        if s.link_status.clear() {
            tx.instant();
        }
        if s.close_nav_history() {
            tx.instant();
        }
        if s.copy_hint.dismiss_clear_interaction() {
            tx.instant();
        }
        if s.drag.is_some() || s.divider_held || s.spaces_footer.reorder.is_some() {
            s.cancel_drag();
            tx.instant();
        }
    }
    sidebar_peek::on_main_focus(s, focused, tx);
}

// ---- Overlay windows ----------------------------------------------------------------------------

impl Overlay {
    /// Its window spec, from the factory below (each says why its window is set up that way).
    pub fn spec(self) -> rune::SharedWindowSpec<State> {
        match self {
            Overlay::Bar => bar_window(),
            Overlay::Drag => drag_window(),
            Overlay::Hover => hover_window(),
            Overlay::Status => status_window(),
            Overlay::Toast => toast_window(),
            Overlay::Peek => peek_window(),
            Overlay::Preview => preview_window(),
            Overlay::Quick => quick_window(),
            Overlay::NavHistory => nav_history_window(),
            Overlay::Agent => agent_window(),
            Overlay::Report => report_window(),
        }
    }

    /// Its window key, title, first size and options: what its factory builds the spec from.
    pub fn frame(self) -> (&'static str, &'static str, (f32, f32), rune::WindowOptions) {
        match self {
            // Rune shadows the individual menus and bar. A native shadow would trace
            // their translucent edges again across the transparent overlay.
            Overlay::Bar => (
                self.key(),
                "Lointain command bar",
                WINDOW,
                rune::WindowOptions::launcher_panel().macos(|m| m.shadow(false)),
            ),
            Overlay::Drag => (self.key(), "Lointain drag overlay", WINDOW, hidden_overlay().click_through(true)),
            Overlay::Hover => (self.key(), "Lointain hover preview", WINDOW, hidden_overlay().click_through(true)),
            Overlay::Status => (self.key(), "Lointain link status", WINDOW, hidden_overlay().click_through(true)),
            Overlay::Toast => (self.key(), "Lointain toast", (360.0, 40.0), hidden_panel(toast::RADIUS)),
            Overlay::Peek => (
                self.key(),
                "Lointain sidebar peek",
                (252.0, WINDOW.1 - sidebar_peek::TOP_INSET - sidebar_peek::BOTTOM_INSET),
                hidden_panel(sidebar_peek::CARD_RADIUS),
            ),
            Overlay::Preview => (self.key(), "Lointain link preview", WINDOW, hidden_overlay()),
            Overlay::Quick => (
                self.key(),
                "Lointain",
                (link_preview::QUICK_DEFAULT_W as f32, link_preview::QUICK_DEFAULT_H as f32),
                hidden_overlay()
                    .resizable(true)
                    .min_size((360.0, 320.0))
                    .macos(|m| m.corner_radius(link_preview::CARD_RADIUS).shadow(true)),
            ),
            Overlay::NavHistory => (
                self.key(),
                "Lointain navigation history",
                (nav_history::PANEL_WIDTH, 260.0),
                hidden_panel(nav_history::PANEL_RADIUS),
            ),
            Overlay::Agent => (self.key(), "Lointain agent", (420.0, 42.0), hidden_panel(agent_pill::RADIUS)),
            Overlay::Report => (self.key(), "Lointain report", (report::WIDTH, 160.0), hidden_panel(report::RADIUS)),
        }
    }

    /// Its window, once made.
    pub(crate) fn window(self, s: &State) -> Option<rune::WindowHandle> {
        s.overlays.window(self).cloned()
    }

    /// A spec of its window drawing `view`, from `frame`.
    fn drawing(self, view: fn(&State, &mut Cx<State>) -> El) -> rune::SharedWindowSpec<State> {
        let (key, title, size, options) = self.frame();
        rune::SharedWindowSpec::new(key, title, size, view).options(options)
    }
}

/// A hidden, borderless, transparent, fixed-size window with no minimum size: what every
/// overlay window but the bar starts from. No shadow of macOS's: what floats in it draws its own.
fn hidden_overlay() -> rune::WindowOptions {
    rune::WindowOptions::default().visible(false).borderless(true).transparent(true).resizable(false).min_size((0.0, 0.0)).macos(|m| m.shadow(false))
}

/// `hidden_overlay` as a non-activating panel with a shadow and `radius` rounded corners.
fn hidden_panel(radius: f32) -> rune::WindowOptions {
    hidden_overlay().macos(|m| m.nonactivating_panel(true).corner_radius(radius).shadow(true))
}

/// The command bar's window, sharing the browser's state.
pub fn bar_window() -> rune::SharedWindowSpec<State> {
    Overlay::Bar.drawing(bar::view).on_key(bar::on_key).on_focus(bar::on_focus)
}

/// The click-through drag overlay window, sharing the browser's state so a dragged tab card floats
/// visibly above live Chromium page windows without taking focus.
///
/// It must stay click-through each time it is shown, or it would block AppKit's
/// `windowNumberAtPoint:` hit-test for the entire browser window on the next drag move.
pub fn drag_window() -> rune::SharedWindowSpec<State> {
    Overlay::Drag.drawing(view::drag_overlay)
}

/// The click-through hover preview overlay window, sharing the browser's state so Snapshot 02
/// preview cards float above live Chromium page windows without stealing keyboard focus or
/// intercepting pointer events.
pub fn hover_window() -> rune::SharedWindowSpec<State> {
    Overlay::Hover.drawing(hover_preview::overlay_view)
}

/// The click-through link-status overlay window, sharing the browser's state so the subtle
/// page-corner hovered link destination pill floats above live Chromium page windows without
/// stealing keyboard focus or intercepting pointer events.
pub fn status_window() -> rune::SharedWindowSpec<State> {
    Overlay::Status.drawing(link_status::overlay_view)
}

/// The non-activating toast overlay panel, sharing the browser's state so the bottom-center
/// Space-tinted toast floats above live Chromium page windows without stealing keyboard focus
/// or blocking pointer events outside its rounded bounds.
pub fn toast_window() -> rune::SharedWindowSpec<State> {
    Overlay::Toast.drawing(toast::overlay_view)
}

/// The non-activating interactive sidebar peek panel, sharing the browser's state so the floating
/// 252pt sidebar card floats cleanly above live Chromium page windows without altering page
/// geometry or stealing focus on hover.
pub fn peek_window() -> rune::SharedWindowSpec<State> {
    Overlay::Peek.drawing(sidebar_peek::overlay_view).on_key(sidebar_peek::on_key).on_focus(sidebar_peek::on_focus)
}

/// The in-app floating Link Preview overlay window, sitting above normal CEF page windows.
pub fn preview_window() -> rune::SharedWindowSpec<State> {
    Overlay::Preview.drawing(link_preview::overlay_view).on_key(link_preview::on_overlay_key)
}

/// The standalone lightweight browser window for HTTP(S) links opened from other macOS apps.
pub fn quick_window() -> rune::SharedWindowSpec<State> {
    Overlay::Quick.drawing(link_preview::quick_window_view).on_key(link_preview::on_quick_key)
}

/// The non-activating floating Back/Forward history popover window, sitting above live Chromium
/// page windows so the 275pt list never clips behind CEF in left/right sidebar, strip, peek, or split.
pub fn nav_history_window() -> rune::SharedWindowSpec<State> {
    Overlay::NavHistory.drawing(nav_history::overlay_view).on_key(nav_history::on_key)
}

/// The agent's pill or card over the page: a non-activating panel, so neither its coming nor a click
/// on its buttons takes the keys from the page. Only the person's opening it, or a press on its
/// field, does (`agent_pill::take_keys`).
pub fn agent_window() -> rune::SharedWindowSpec<State> {
    Overlay::Agent.drawing(agent_pill::overlay_view).on_key(on_key).on_focus(agent_pill::on_focus)
}

/// The report's card in the page's corner: a non-activating panel, as the agent's is.
pub fn report_window() -> rune::SharedWindowSpec<State> {
    Overlay::Report.drawing(report::overlay_view).on_key(report::on_window_key).on_focus(report::on_focus)
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod sidebar_slide_tests {
    use super::*;

    /// A demo state in a 1260 × 846 window, the sidebar on `side`.
    fn in_window(side: &str) -> (State, [f32; 4]) {
        let mut s = State::demo();
        let mut replay = lointain_engine::seam::Replay::new(vec![]);
        replay.world.window_frame = Some([0.0, 0.0, 1260.0, 846.0]);
        s.engine = Box::new(replay);
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str(side.into()));
        let laid = card_rect(&s, [0.0; 4]);
        (s, laid)
    }

    /// Every page rect of one slide of the sidebar, frame by frame, from rest to rest.
    fn slide(s: &mut State, laid: [f32; 4], live: bool) -> Vec<[f32; 4]> {
        let mut out = vec![page_card_rect_with(s, laid, live)];
        s.sidebar = !s.sidebar;
        let mut clock = 0.0;
        while s.step_sidebar(clock, false) && s.sidebar_anim.is_some() {
            out.push(page_card_rect_with(s, laid, live));
            clock += 1.0 / 60.0;
        }
        out.push(page_card_rect_with(s, laid, live));
        out
    }

    #[test]
    fn the_page_keeps_one_size_while_the_sidebar_slides() {
        for on_right in [false, true] {
            let (mut s, laid) = in_window(if on_right { "right" } else { "left" });
            for (closing, rects) in [(true, slide(&mut s, laid, false)), (false, slide(&mut s, laid, false))] {
                let (first, last) = (rects[0], *rects.last().unwrap());
                let inner = &rects[1..rects.len() - 1];
                // One size for the whole slide, inside both ends: the page is resized at most
                // twice (where the slide starts and where it ends), never on every frame.
                let size = (inner[0][2], inner[0][3]);
                for r in inner {
                    assert_eq!((r[2], r[3]), size, "on_right={on_right} closing={closing}: {rects:?}");
                }
                assert_eq!(size, (first[2].min(last[2]), first[3].min(last[3])));
                // It moves with the edge next to the sidebar, so the slide still shows.
                let edge = |r: [f32; 4]| if on_right { r[0] + r[2] } else { r[0] };
                assert_ne!(edge(rects[1]), edge(rects[rects.len() - 2]), "the page moves with the sidebar");
            }
        }
    }

    #[test]
    fn web_pages_fill_their_places_alone_and_split() {
        let (mut s, laid) = in_window("left");
        let (engine, replay) = lointain_engine::seam::Replay::shared(vec![]);
        s.engine = engine;
        replay.borrow_mut().world.window_frame = Some([0.0, 0.0, 1260.0, 846.0]);
        s.engine_live = true;
        s.slot = Some(laid);
        let tabs = s.b.current().tabs.clone();
        let (a, b) = (tabs[0], tabs[1]);
        s.b.select_tab(a).unwrap();
        let last_show = |r: &std::cell::RefCell<lointain_engine::seam::Replay>| {
            r.borrow().host.iter().rev().find_map(|h| if let Host::Show(_, rect, p) = h { Some((*rect, p.map(|p| p.1))) } else { None })
        };
        // Not made yet: the card holds the place.
        assert!(!page_without_card(&s));
        s.pages.attach_live(a, s.b.tab_jar(a));
        s.pages.attach_live(b, s.b.tab_jar(b));
        assert!(page_without_card(&s));
        place_page(&mut s);
        assert_eq!(last_show(&replay), Some((laid.map(f64::from), None)), "a page alone fills the card's place");
        s.b.split(a, b, lointain_core::Side::Right).unwrap();
        place_page(&mut s);
        let (mine, theirs) = last_show(&replay).unwrap();
        let theirs = theirs.expect("both halves on screen");
        let (left, right) = if mine[0] < theirs[0] { (mine, theirs) } else { (theirs, mine) };
        let [x, y, w, h] = laid.map(f64::from);
        assert_eq!((left[0], left[1], left[3]), (x, y, h), "the first half starts at the card's corner: {left:?}");
        assert!((right[0] + right[2] - (x + w)).abs() < 0.01 && right[3] == h, "the second ends at its edge: {right:?}");
        // A native tab in a split keeps its card, and its page window none.
        s.pages.take_live(b);
        assert!(!bare_page(&s, b) && bare_page(&s, a));
    }

    /// Full screen has no `window_frame`: the bar, find and the other floating windows kept the
    /// default window's size there, in the screen's top left corner.
    #[test]
    fn what_floats_over_the_window_covers_all_of_a_full_screen_one() {
        let (mut s, _) = in_window("left");
        assert_eq!(whole_window(&s), [0.0, 0.0, 1260.0, 846.0]);
        let mut replay = lointain_engine::seam::Replay::new(vec![]);
        (replay.world.window_frame, replay.world.full_screen) = (None, Some([2560.0, 1080.0]));
        s.engine = Box::new(replay);
        assert_eq!(whole_window(&s), [0.0, 0.0, 2560.0, 1080.0]);
    }

    #[test]
    fn the_live_switch_resizes_on_every_frame() {
        let (mut s, laid) = in_window("left");
        let rects = slide(&mut s, laid, true);
        let widths: std::collections::BTreeSet<_> = rects.iter().map(|r| r[2].to_bits()).collect();
        assert!(widths.len() > 5, "{rects:?}");
    }
}

#[cfg(test)]
mod toast_overlay_tests {
    use super::*;

    #[test]
    fn place_page_reraises_toast_only_on_real_page_switch() {
        let mut s = State::demo();
        s.engine_live = true;
        s.slot = Some([252.0, 10.0, 1058.0, 840.0]);
        let tabs: Vec<lointain_core::TabId> = s.b.current().tabs.clone();
        assert!(tabs.len() >= 2, "demo state has at least two tabs");
        let t1 = tabs[0];
        let t2 = tabs[1];
        s.pages.attach_live(t1, s.b.tab_jar(t1));
        s.pages.attach_live(t2, s.b.tab_jar(t2));
        s.b.select_tab(t1).unwrap();

        // First placement establishes shown tab t1.
        place_page(&mut s);
        s.overlays.set_panel(Overlay::Toast, Some([500.0, 790.0, 260.0, 40.0]), true);

        // Sidebar slide changes rect while staying on t1: must NOT mark toast for re-parenting (M3).
        s.sidebar_shown = 0.5;
        place_page(&mut s);
        assert!(s.overlays.is_attached(Overlay::Toast), "sidebar slide must not re-parent toast overlay");

        // Switching to a different page tab t2 MUST mark toast for re-raising above the new page (M2).
        s.b.select_tab(t2).unwrap();
        place_page(&mut s);
        assert!(!s.overlays.is_attached(Overlay::Toast), "switching page tab must mark toast overlay to re-raise");
    }

    #[test]
    fn place_page_switch_unattaches_all_child_overlays_and_preserves_quick() {
        let mut s = State::demo();
        s.engine_live = true;
        s.slot = Some([252.0, 10.0, 1058.0, 840.0]);
        let tabs: Vec<lointain_core::TabId> = s.b.current().tabs.clone();
        let (t1, t2) = (tabs[0], tabs[1]);
        s.pages.attach_live(t1, s.b.tab_jar(t1));
        s.pages.attach_live(t2, s.b.tab_jar(t2));
        s.b.select_tab(t1).unwrap();
        place_page(&mut s);

        let r = [100.0, 100.0, 300.0, 200.0];
        for o in [Overlay::Drag, Overlay::Hover, Overlay::Status] {
            s.overlays.set_hud(o, true, true);
        }
        for o in [Overlay::Toast, Overlay::Peek, Overlay::NavHistory, Overlay::Agent, Overlay::Report, Overlay::Preview] {
            s.overlays.set_panel(o, Some(r), true);
        }
        s.overlays.set_rect(Overlay::Quick, Some(r));

        // Sliding the sidebar without switching pages keeps every overlay attached.
        s.sidebar_shown = 0.25;
        place_page(&mut s);
        for o in Overlay::ALL {
            if o.is_child() && !o.is_bar() {
                assert!(s.overlays.is_attached(o), "{o:?} must stay attached during sidebar slide");
            }
        }

        // Switching to t2 marks all child overlays unattached (all six child panels including Preview
        // keep their rect so quiet hides still order them out), and keeps Quick intact.
        s.b.select_tab(t2).unwrap();
        place_page(&mut s);
        for o in [Overlay::Drag, Overlay::Hover, Overlay::Status] {
            assert!(s.overlays.is_shown(o), "{o:?} stays shown");
            assert!(!s.overlays.is_attached(o), "{o:?} must re-raise after page switch");
        }
        for o in [Overlay::Toast, Overlay::Peek, Overlay::Preview, Overlay::NavHistory, Overlay::Agent, Overlay::Report] {
            assert_eq!(s.overlays.rect(o), Some(r), "{o:?} keeps its rect");
            assert!(!s.overlays.is_attached(o), "{o:?} must re-raise after page switch");
        }
        assert_eq!(s.overlays.rect(Overlay::Quick), Some(r), "Quick standalone window keeps its rect on page switch");
    }
}

#[cfg(test)]
mod overlay_caller_tests {
    use lointain_engine::tab_page;
    use super::*;

    #[test]
    fn caller_presentations_preserve_exit_fade_shadows_inline_gates_and_reraise_policy() {
        let mut s = State::demo();
        s.bar_inline = false;
        s.slot = Some([252.0, 10.0, 1058.0, 840.0]);

        // 1. Toast presentation: exit_secs and shadow_secs stay armed, respects bar_inline and welcome.
        s.notify("Saved");
        let (tp, wake) = toast_presentation(&s, 5.0);
        assert!(tp.rect.is_some(), "visible toast produces a placement rect");
        assert_eq!(tp.exit_secs, Some(motion::LEAVES), "toast keeps LEAVES exit-fade");
        assert_eq!(tp.shadow_secs, Some(motion::LEAVES), "toast keeps LEAVES shadow window");
        assert!(!wake);
        s.bar_inline = true;
        assert!(toast_presentation(&s, 5.0).0.rect.is_none(), "bar_inline suppresses toast panel rect");
        s.bar_inline = false;
        s.welcome.open = true;
        assert!(toast_presentation(&s, 5.0).0.rect.is_none(), "welcome suppresses toast panel rect");
        s.welcome.open = false;

        // 2. Agent presentation: propagates growing_until shadow deadline and LEAVES shadow window.
        let mut s_agent = State::demo();
        s_agent.bar_inline = false;
        s_agent.slot = Some([252.0, 10.0, 1058.0, 840.0]);
        let sp = s_agent.b.active_space;
        let fid = s_agent.b.create_agent_folder(sp, "Check flights", "claude").unwrap();
        s_agent.runs.start(fid, &[3; 32]);
        s_agent.pills.begin(sp, fid);
        let mut rt = rune::Runtime::new(s_agent, agent_pill::overlay_view, (700.0, 480.0), rune::Env::new(true, 1.0));
        rt.set_system_reduced_motion(false);
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        rt.update(|st, tx| agent_pill::open(st, tx));
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        let expected_grow = agent_pill::growing_until(&rt.state);
        assert!(expected_grow.is_some(), "opening agent card arms growing_until");
        let ap = agent_presentation(&rt.state);
        assert!(ap.rect.is_some(), "working agent pill produces a placement rect");
        assert_eq!(ap.exit_secs, None);
        assert_eq!(ap.shadow_secs, Some(motion::LEAVES));
        assert_eq!(ap.shadow_until, expected_grow, "agent presentation must forward growing_until");

        // 3. Peek presentation: respects reduced motion for exit_secs and bar_inline gate.
        s.sidebar = false;
        s.peek.phase = sidebar_peek::Phase::Visible;
        s.peek.reduced_motion.set(false);
        let pp = sidebar_peek::panel_presentation(&s);
        assert!(pp.rect.is_some(), "visible peek produces a card rect");
        assert_eq!(pp.exit_secs, Some(sidebar_peek::EXIT_SECS), "peek keeps EXIT_SECS fade without reduced motion");
        assert_eq!(pp.shadow_secs, Some(sidebar_peek::EXIT_SECS));
        s.peek.reduced_motion.set(true);
        assert_eq!(sidebar_peek::panel_presentation(&s).exit_secs, None, "reduced motion clears peek exit_secs");
        s.bar_inline = true;
        assert!(sidebar_peek::panel_presentation(&s).rect.is_none(), "bar_inline suppresses peek panel rect");
        s.bar_inline = false;

        // 4. HUD callers: Status & Hover show when active and respect bar_inline; Drag prewarms
        //    while dragging and shows once the lifted card crosses the sidebar edge.
        let tab = s.b.current().active.expect("demo space has an active tab");
        assert!(link_status::hud_presentation(&s, true).visible, "Status shows over active pane");
        assert!(!link_status::hud_presentation(&s, false).visible, "Status hides without active pane");
        s.bar_inline = true;
        assert!(!link_status::hud_presentation(&s, true).visible, "bar_inline suppresses Status HUD");
        s.bar_inline = false;

        s.sidebar = true;
        s.sidebar_shown = 1.0;
        assert!(!hover_presentation(&s).visible, "Hover hides when no preview is visible");
        s.hover_preview.show_at(hover_preview::PreviewTarget::Tab(tab), tab, [12.0, 120.0, 220.0, 34.0]);
        assert!(hover_presentation(&s).visible, "Hover shows when preview is visible and eligible");
        s.bar_inline = true;
        assert!(!hover_presentation(&s).visible, "bar_inline suppresses Hover HUD");
        s.bar_inline = false;
        s.hover_preview.dismiss_hard();

        assert!(!drag_presentation(&s).visible && !drag_presentation(&s).prewarm);
        s.drag = Some(drag::Drag {
            item: drag::DragItem::Tab(tab),
            tab,
            over: None,
            last: None,
            at: Some([40.0, 120.0]),
            grab: [10.0, 10.0],
        });
        let drag_inside = drag_presentation(&s);
        assert!(!drag_inside.visible && drag_inside.prewarm, "sidebar drag prewarms without showing HUD");
        s.drag.as_mut().unwrap().at = Some([s.theme.layout.sidebar_width + 40.0, 120.0]);
        let drag_outside = drag_presentation(&s);
        assert!(drag_outside.visible && drag_outside.prewarm, "drag crossing sidebar edge shows Drag HUD");
        s.drag = None;

        // 5. Centralized Overlay::policy agrees with every overlay's window spec options.
        for o in Overlay::ALL {
            let options = o.frame().3;
            assert_eq!(options.click_through, o.is_click_through(), "{o:?}: click-through option matches FocusPolicy");
            assert_eq!(options.resizable, matches!(o.focus_policy(), overlay::FocusPolicy::Standalone), "{o:?}: standalone policy matches resizable");
        }
    }

    #[test]
    fn overlay_logically_active_tracks_each_overlays_live_feature_state() {
        let mut s = State::demo();
        s.bar_inline = false;
        assert!(!overlay_logically_active(&s, Overlay::Bar));
        assert!(!overlay_logically_active(&s, Overlay::Toast));
        assert!(!overlay_logically_active(&s, Overlay::Peek));
        assert!(!overlay_logically_active(&s, Overlay::NavHistory));

        s.bar.open = true;
        assert!(overlay_logically_active(&s, Overlay::Bar));
        s.bar.open = false;

        s.notify("Copied");
        assert!(overlay_logically_active(&s, Overlay::Toast), "queued toast keeps Toast overlay warm");

        s.peek.phase = sidebar_peek::Phase::Visible;
        assert!(overlay_logically_active(&s, Overlay::Peek), "visible peek keeps Peek overlay warm");

        s.split_hover.grip = true;
        assert!(overlay_logically_active(&s, Overlay::NavHistory), "split hover keeps shared NavHistory overlay warm");
    }

    #[test]
    fn apply_overlay_host_effect_maps_every_effect_to_exact_host_call() {
        use overlay::OverlayHostEffect as E;
        let mut replay = lointain_engine::seam::Replay::new(vec![]);
        let q_rect = [120.0, 80.0, 560.0, 680.0];
        let effects = [
            E::ExcludeFromParent(10),
            E::DressOverlay(11),
            E::BarOverlay(12, true),
            E::BarOverlay(12, false),
            E::AgentKeys(13),
            E::PeekWindow(Some(14)),
            E::PeekWindow(None),
            E::NavHistoryWindow(Some(15)),
            E::NavHistoryWindow(None),
            E::QuickWindow(16, Some(q_rect)),
            E::QuickWindow(16, None),
        ];
        for fx in effects {
            apply_overlay_host_effect(&mut replay, fx);
        }
        assert_eq!(
            replay.host,
            vec![
                Host::ExcludeFromParent(10),
                Host::DressOverlay(11),
                Host::Overlay(12, true),
                Host::Overlay(12, false),
                Host::AgentKeys(13),
                Host::PeekWindow(Some(14)),
                Host::PeekWindow(None),
                Host::NavHistoryWindow(Some(15)),
                Host::NavHistoryWindow(None),
                Host::QuickWindow(16, Some(q_rect)),
                Host::QuickWindow(16, None),
            ]
        );
    }

    #[test]
    fn placement_loop_order_report_keys_and_quick_hide_hold() {
        // 1. `place_child_overlays_with` visits `PLACE_ORDER` in order and OR-combines changed
        //    flags.
        let mut rt = rune::Runtime::new(State::demo(), agent_pill::overlay_view, (700.0, 480.0), rune::Env::new(true, 1.0));
        let mut visited = Vec::new();
        let mut changed = false;
        rt.update(|st, tx| {
            changed = place_child_overlays_with(st, 1.0, tx, |_s, o, _clock, _tx| {
                visited.push(o);
                o == Overlay::Report
            });
        });
        assert_eq!(visited.as_slice(), &Overlay::PLACE_ORDER, "child placement loop must follow PLACE_ORDER");
        assert!(changed);

        // 2. `grant_overlay_keys` refuses without consuming `report::asks_for_keys` when ineligible
        //    (e.g. Bar open or no window), and `report::asks_for_keys` consumes `wants_keys` only
        //    when a report card is open.
        rt.state.bar_inline = false;
        rt.update(|st, tx| report::open_feedback(st, tx));
        assert!(rt.state.reports.card.is_some());
        rt.state.bar.open = true;
        rt.update(|st, tx| {
            assert!(!grant_overlay_keys(st, Overlay::Report, report::asks_for_keys, tx));
        });
        rt.state.bar.open = false;
        assert!(
            report::asks_for_keys(&mut rt.state),
            "refused grant_overlay_keys must leave report key request unconsumed until Bar closes"
        );
        assert!(!report::asks_for_keys(&mut rt.state), "second call observes consumed request");
        rt.update(|st, tx| report::open_feedback(st, tx));
        rt.state.reports.card = None;
        assert!(!report::asks_for_keys(&mut rt.state), "asks_for_keys returns false when no card is open");

        // 3. `State::hide_quick_window` clears CEF preview rect (emitting ShowPreview None) and
        //    clears Overlay::Quick rect via OverlayRegistry::hide_standalone.
        let (engine, replay) = lointain_engine::seam::Replay::shared(vec![]);
        let mut s = State::demo();
        s.engine = engine;
        let q_rect = [200.0, 120.0, 560.0, 680.0];
        s.quick_cef_rect = Some((77, tab_page(9), [0.0, 40.0, 560.0, 640.0]));
        s.overlays.set_rect(Overlay::Quick, Some(q_rect));
        s.hide_quick_window();
        assert!(s.quick_cef_rect.is_none(), "hide_quick_window clears quick_cef_rect");
        assert!(s.overlays.rect(Overlay::Quick).is_none(), "hide_quick_window clears Quick rect via hide_standalone");
        assert!(
            replay.borrow().host.iter().any(|h| matches!(h, Host::ShowPreview { host_window: 77, tab: None, .. })),
            "hide_quick_window detaches Quick CEF preview host"
        );

        // 4. `handle_display_resync` requests one-shot Bar refocus ONLY when a confirm dialog is
        //    open AND Lointain is the active app (never in the background or for non-confirm modals).
        let (engine, replay) = lointain_engine::seam::Replay::shared(vec![]);
        let mut s = State::demo();
        s.engine = engine;
        s.confirm = Some(confirm::SpaceConfirm::EndPrivate { return_focus: None });
        replay.borrow_mut().world.app_active = false;
        handle_display_resync(&mut s);
        assert!(
            !s.overlays.bar_refocus_on_resync(),
            "background display resync with confirm open must NOT request keyboard focus"
        );
        replay.borrow_mut().world.app_active = true;
        handle_display_resync(&mut s);
        assert!(
            s.overlays.bar_refocus_on_resync(),
            "active display resync with confirm open must request one-shot Bar refocus"
        );
        let (engine2, replay2) = lointain_engine::seam::Replay::shared(vec![]);
        let mut s2 = State::demo();
        s2.engine = engine2;
        s2.bar.open = true;
        replay2.borrow_mut().world.app_active = true;
        handle_display_resync(&mut s2);
        assert!(
            !s2.overlays.bar_refocus_on_resync(),
            "display resync without confirm open leaves focus recovery to bar/menu settle_focus"
        );
    }
}

#[cfg(test)]
mod overlay_window_tests {
    use super::*;

    #[test]
    fn every_overlay_window_satisfies_structural_invariants() {
        assert_eq!(Overlay::ALL.len(), 11, "all 11 Overlay variants must be listed in Overlay::ALL");
        let mut keys = std::collections::HashSet::new();
        for o in Overlay::ALL {
            let spec = o.spec();
            let (key, title, size, options) = o.frame();
            assert_eq!(spec.key(), key, "{o:?}: the spec is built from its frame");
            assert!(keys.insert(key), "{o:?}: overlay keys must be unique");
            assert!(!title.is_empty(), "{o:?}: title must be non-empty");
            assert!(size.0 > 0.0 && size.1 > 0.0, "{o:?}: initial window size must be positive ({size:?})");
            assert_eq!(Overlay::ALL[o as usize], o, "{o:?}: its slot index must match its place in ALL");
            assert!(!options.visible && options.borderless && options.transparent, "{o:?}: starts hidden, borderless, transparent");
            assert_eq!(
                options.click_through,
                matches!(o, Overlay::Drag | Overlay::Hover | Overlay::Status),
                "{o:?}: only passive HUD overlays may be click-through"
            );
            assert_eq!(options.resizable, o == Overlay::Quick, "{o:?}: only Quick Preview is resizable");
            if o == Overlay::Quick {
                assert_eq!(options.min_size, Some((360.0, 320.0)), "Quick Preview enforces min size");
            } else {
                assert_eq!(options.min_size, Some((0.0, 0.0)), "{o:?}: non-resizable overlays keep zero min size");
            }
            let opts_dbg = format!("{options:?}");
            let panel = opts_dbg.contains("nonactivating_panel: true");
            assert_eq!(
                panel,
                matches!(o, Overlay::Bar | Overlay::Toast | Overlay::Peek | Overlay::NavHistory | Overlay::Agent | Overlay::Report),
                "{o:?}: interactive floating panels must be nonactivating"
            );
            // Floating cards with system shadows must NOT be click-through.
            if options.click_through {
                assert!(
                    opts_dbg.contains("shadow: Some(false)") || opts_dbg.contains("shadow: false"),
                    "{o:?}: click-through HUD must not cast a system window shadow ({opts_dbg})"
                );
            }
        }
    }
}

#[cfg(test)]
mod section_banner_tests {
    use std::path::{Path, PathBuf};

    fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                rust_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    /// AGENTS.md tells agents to jump through files over 1,500 lines by their `// ----` banners:
    /// each such file needs one named banner per 400 lines or so.
    #[test]
    fn long_files_have_named_section_banners() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        for krate in ["core", "engine", "app"] {
            rust_files(&crates.join(krate), &mut files);
        }
        files.sort();
        let mut offending = Vec::new();
        for path in &files {
            let text = std::fs::read_to_string(path).unwrap();
            let lines = text.lines().count();
            if lines <= 1500 {
                continue;
            }
            let need = lines.div_ceil(400);
            let have = text
                .lines()
                .filter(|l| l.trim().strip_prefix("// ----").is_some_and(|rest| rest.chars().any(|c| c.is_alphanumeric())))
                .count();
            if have < need {
                offending.push(format!("{} ({lines} lines: {have} named banners, needs {need})", path.display()));
            }
        }
        assert!(offending.is_empty(), "files over 1,500 lines need a named `// ---- Section ----` banner per 400 lines:\n{}", offending.join("\n"));
    }

    /// `token` in `text`, not as part of a longer name: no word character, `.` or `-` just before
    /// it, no word character or `-` just after (the rule of `scripts/code-map-gaps.sh`).
    fn mentions(text: &str, token: &str) -> bool {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        text.match_indices(token).any(|(i, _)| {
            let before = text[..i].chars().next_back();
            let after = text[i + token.len()..].chars().next();
            !before.is_some_and(|c| word(c) || c == '.' || c == '-') && !after.is_some_and(|c| word(c) || c == '-')
        })
    }

    /// The code map (`docs/agents/code-map.md`) names every source file under `crates/*/src`, by the same rule as
    /// `scripts/code-map-gaps.sh`: its path inside src (`state/bar.rs`), its file name (`bar.rs`)
    /// or, for a mod.rs, its folder (`state/`) in its own crate's part of the map, or its path from
    /// the crate (`app/src/cli.rs`) anywhere in the map.
    #[test]
    fn every_source_file_is_named_in_the_code_map() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let doc = std::fs::read_to_string(crates.join("../docs/agents/code-map.md")).unwrap();
        let start = doc.find("**Code map**").expect("docs/agents/code-map.md has a **Code map**");
        let end = doc[start + 1..].find("\n**").map_or(doc.len(), |i| start + 1 + i);
        let code_map = &doc[start..end];

        // Each crate's part of the map: from its "- `crates/<name>`" bullet to the next top-level bullet.
        let mut parts: std::collections::BTreeMap<String, String> = Default::default();
        let mut current: Option<String> = None;
        for line in code_map.lines() {
            if let Some(rest) = line.strip_prefix("- `crates/") {
                let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                if !name.is_empty() {
                    current = Some(name);
                }
            } else if line.starts_with("- ") {
                current = None;
            }
            if let Some(c) = &current {
                let part = parts.entry(c.clone()).or_default();
                part.push_str(line);
                part.push('\n');
            }
        }

        let mut krates: Vec<PathBuf> = std::fs::read_dir(&crates).unwrap().map(|e| e.unwrap().path()).filter(|p| p.join("src").is_dir()).collect();
        krates.sort();
        let mut missing = Vec::new();
        for krate in &krates {
            let name = krate.file_name().unwrap().to_str().unwrap();
            let src = krate.join("src");
            let mut files = Vec::new();
            rust_files(&src, &mut files);
            files.sort();
            let part = parts.get(name).map_or("", String::as_str);
            for path in files {
                let rel = path.strip_prefix(&src).unwrap().components().map(|c| c.as_os_str().to_str().unwrap()).collect::<Vec<_>>().join("/");
                let file = path.file_name().unwrap().to_str().unwrap();
                if mentions(part, &rel) || code_map.contains(&format!("{name}/src/{rel}")) {
                    continue;
                }
                if !rel.contains('/') && mentions(part, file) {
                    continue;
                }
                if let Some((folder, _)) = rel.rsplit_once('/') {
                    // A file in a folder: the folder, then (on the same line) its file name, or for
                    // a mod.rs the folder alone.
                    let folder = format!("`{folder}/`");
                    if part.lines().filter_map(|l| l.find(&folder).map(|i| &l[i..])).any(|l| file == "mod.rs" || mentions(l, file)) {
                        continue;
                    }
                }
                missing.push(format!("crates/{name}/src/{rel}"));
            }
        }
        assert!(missing.is_empty(), "source files not named in docs/agents/code-map.md (add a clause for each):\n{}", missing.join("\n"));
    }

    /// A planted defect in `verify/edits` whose text has moved on proves nothing, and `100x verify`
    /// says so only when someone next runs that list: so each one names one place in a file its
    /// rows cover. Those rows build through `verify/cargo-test.sh`, which never counts a defect
    /// that does not compile as caught.
    #[test]
    fn every_planted_defect_still_names_one_place() {
        // In a `100x verify mutate` copy one of the files holds a defect on purpose.
        if std::env::var("CARGO_MANIFEST_DIR").is_ok_and(|dir| dir.contains("verify-mutate-")) {
            return;
        }
        // Lists that are not named after their row.
        const ROWS_OF: [(&str, &[&str]); 6] = [
            ("cmd-t-bar-overlay", &["cmd-t-bar-overlay-and-battle-invariants"]),
            ("import-merge", &["duplicate-and-import"]),
            ("pointer", &["pointer-owner", "split-pointer-pick"]),
            ("pump", &["pump-liveness", "pump-transitions"]),
            ("seam-sweep-sample", &["seam-sweep"]),
            ("ui-idle", &["ui-idle-no-work"]),
        ];
        // Wrong already when this check came in, in lists then being changed elsewhere: delete
        // each line with its repair.
        const KNOWN: [&str; 3] = ["agent-card-stays 13:", "agent-words-kept 11:", "agent-spawn: its command"];
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let ledger = std::fs::read_to_string(root.join("verify/ledger.tsv")).unwrap();
        let rows: std::collections::HashMap<&str, Vec<&str>> = ledger.lines().skip(1).map(|l| l.split('\t').collect::<Vec<_>>()).map(|r| (r[0], r)).collect();
        let mut lists: Vec<PathBuf> = std::fs::read_dir(root.join("verify/edits")).unwrap().map(|e| e.unwrap().path()).collect();
        lists.sort();
        let mut wrong = Vec::new();
        for list in &lists {
            let name = list.file_stem().unwrap().to_str().unwrap();
            let own = [name];
            let named = ROWS_OF.iter().find(|(l, _)| *l == name).map_or(&own[..], |(_, rows)| rows);
            let of: Vec<&Vec<&str>> = named.iter().filter_map(|id| rows.get(id)).collect();
            if of.len() != named.len() {
                wrong.push(format!("{name}: no ledger row of that name"));
                continue;
            }
            for row in &of {
                let command = row[5];
                if command.replace("verify/cargo-test.sh", "").contains("cargo ") {
                    wrong.push(format!("{name}: its command runs cargo past verify/cargo-test.sh (row {})", row[0]));
                }
            }
            let edits: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(list).unwrap()).unwrap();
            for (i, edit) in edits.iter().enumerate() {
                let (file, find) = (edit["file"].as_str().unwrap(), edit["find"].as_str().unwrap());
                let places = std::fs::read_to_string(root.join(file)).map_or(0, |text| text.matches(find).count());
                let covered = of.iter().any(|row| row[3].split(',').any(|c| file == c || file.starts_with(&format!("{c}/"))));
                if places != 1 || !covered {
                    wrong.push(format!("{name} {}: {places} places in {file}{}: {find:?}", i + 1, if covered { "" } else { ", which its row does not cover" }));
                }
            }
        }
        wrong.retain(|w| !KNOWN.iter().any(|k| w.starts_with(k)));
        assert!(wrong.is_empty(), "planted defects in verify/edits that prove nothing (re-aim each, or drop it where the code is gone):\n{}", wrong.join("\n"));
    }

    /// Both the workspace `Cargo.lock` and `crates/trial/Cargo.lock` (tested with `--locked` in
    /// `scripts/ci-test.sh`) must list `lointain-core` at the current workspace version, and
    /// `scripts/next-release.py` must update both when cutting a release.
    #[test]
    fn workspace_and_trial_lockfiles_match_workspace_version() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let ver = env!("CARGO_PKG_VERSION");
        let needle = format!("[[package]]\nname = \"lointain-core\"\nversion = \"{ver}\"\n");
        for lock in ["Cargo.lock", "crates/trial/Cargo.lock"] {
            let text = std::fs::read_to_string(root.join(lock)).expect(lock);
            assert!(text.contains(&needle), "{lock} must pin lointain-core at {ver} so --locked CI stays green");
        }
        let release_py = std::fs::read_to_string(root.join("scripts/next-release.py")).expect("next-release.py");
        assert!(
            release_py.contains("crates/trial/Cargo.lock"),
            "scripts/next-release.py must bump crates/trial/Cargo.lock on release"
        );
    }
}
