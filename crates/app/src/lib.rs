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
mod placement;
pub mod poke;
pub mod private;
pub mod recovery;
mod reloads;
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
mod timers;
pub mod toast;
pub mod view;
mod wakes;
pub mod welcome;
pub mod zoom;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rune::{AppSpec, Cx, El, KeyEvent, Tx};
use state::State;

pub use overlay::Overlay;
pub use placement::LAST_FRAME;
pub(crate) use placement::{
    bare_page, card_rect, initial_card_rect, page_without_card, place_agent,
    place_hud_overlay, place_panel_overlay, sync_bar_overlay, sync_bar_overlay_no_tx,
};
pub use reloads::{
    CONFIG_CHANGED, EXTENSIONS_CHANGED, KEYS_CHANGED, push_extension_snapshot,
    signal_file_changes, signal_file_changes_to,
};
#[cfg(test)]
pub(crate) use reloads::poll_file_signals;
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

fn poll_inner(s: &mut State, clock: f64, tx: &mut Tx, kinds: &mut Vec<&'static str>) -> bool {
    let mut changed = false;
    // 1. Attach any pre-created overlay windows, step active drags, and sync bar/drag overlays.
    if HAS_OVERLAY_WINDOWS.load(Ordering::Relaxed) {
        placement::attach_overlay_windows(s);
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
    place_hud_overlay(s, Overlay::Drag, placement::drag_hud(s), tx);
    // A plain load first: an idle frame reads the flags without writing to them.
    if HAS_SUGGESTER.load(Ordering::Relaxed) && HAS_SUGGESTER.swap(false, Ordering::Acquire) {
        s.suggester = SUGGESTER.with(|c| c.borrow_mut().take());
    }
    // 2. Drain Chromium events and note recent crash-report words.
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
    // 3. Step UI subsystems, sidebar scroll/reveal, and swipe/slide animations.
    changed |= s.follow_appearance();
    placement::follow_theme_appearance(s, tx);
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
    changed |= timers::keychain_hint(s, tx);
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
    // 4. Drain file-watcher reloads and frame timers/deferred sweeps.
    changed |= reloads::poll(s, tx);
    changed |= timers::poll(s, clock, tx);
    changed |= link_status::reconcile(s);
    changed |= s.row_motion.get_mut().poll(clock, tx);
    // 5. Place window, pages, and floating overlays; refresh theme glass; persist session.
    placement::keep_window_place(s, tx);
    placement::sync_pinned_tabs(s);
    placement::place_page(s);
    // Standalone external window (outside the main browser window's child stack).
    placement::place_quick_preview(s, tx);
    changed |= placement::place_child_overlays(s, clock, tx);
    placement::step_shadows(s, clock, tx);
    placement::reclaim_idle_overlays(s, clock, tx);
    // The file or a command changed it after the windows were told: told now, the glass turns in the
    // same frame as the words on it. One comparison when nothing did.
    placement::follow_theme_appearance(s, tx);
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

/// How an overlay window behaves with AppKit focus, pointer hit-testing, sizing, and shadows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum OverlayWindowKind {
    /// Command bar, Find, menus, confirmations, and switcher: launcher panel with Rune-drawn
    /// shadows (a native shadow would double-trace translucent edges).
    Launcher,
    /// Passive click-through HUD over live Chromium pages (never steals focus or blocks clicks).
    ClickThroughHud,
    /// Non-activating floating panel with rounded corners and native shadow.
    NonActivatingPanel { radius: f32 },
    /// Full-window borderless overlay (in-app Link Preview).
    BorderlessOverlay,
    /// Standalone resizable window outside the main window's child stack (Quick Preview).
    StandaloneResizable { min_size: (f32, f32), radius: f32 },
}

impl OverlayWindowKind {
    fn options(self) -> rune::WindowOptions {
        let base = || {
            rune::WindowOptions::default()
                .visible(false)
                .borderless(true)
                .transparent(true)
                .resizable(false)
                .min_size((0.0, 0.0))
                .macos(|m| m.shadow(false))
        };
        match self {
            Self::Launcher => rune::WindowOptions::launcher_panel().macos(|m| m.shadow(false)),
            Self::ClickThroughHud => base().click_through(true),
            Self::NonActivatingPanel { radius } => {
                base().macos(|m| m.nonactivating_panel(true).corner_radius(radius).shadow(true))
            }
            Self::BorderlessOverlay => base(),
            Self::StandaloneResizable { min_size, radius } => base()
                .resizable(true)
                .min_size(min_size)
                .macos(|m| m.corner_radius(radius).shadow(true)),
        }
    }
}

/// Complete declarative definition of one overlay window's chrome, view, and key/focus hooks.
struct OverlayDescriptor {
    title: &'static str,
    size: (f32, f32),
    kind: OverlayWindowKind,
    view: fn(&State, &mut Cx<State>) -> El,
    on_key: Option<fn(&mut State, &KeyEvent, &mut Tx) -> bool>,
    on_focus: Option<fn(&mut State, bool, &mut Tx)>,
}

impl Overlay {
    /// Single source of truth for every overlay window's title, initial size, AppKit focus/hit-test
    /// policy, view, and optional key/focus callbacks.
    fn descriptor(self) -> OverlayDescriptor {
        use OverlayWindowKind as K;
        match self {
            Overlay::Bar => OverlayDescriptor {
                title: "Lointain command bar",
                size: WINDOW,
                kind: K::Launcher,
                view: bar::view,
                on_key: Some(bar::on_key),
                on_focus: Some(bar::on_focus),
            },
            // Must stay click-through whenever shown so AppKit hit-testing reaches the browser window.
            Overlay::Drag => OverlayDescriptor {
                title: "Lointain drag overlay",
                size: WINDOW,
                kind: K::ClickThroughHud,
                view: view::drag_overlay,
                on_key: None,
                on_focus: None,
            },
            Overlay::Hover => OverlayDescriptor {
                title: "Lointain hover preview",
                size: WINDOW,
                kind: K::ClickThroughHud,
                view: hover_preview::overlay_view,
                on_key: None,
                on_focus: None,
            },
            Overlay::Status => OverlayDescriptor {
                title: "Lointain link status",
                size: WINDOW,
                kind: K::ClickThroughHud,
                view: link_status::overlay_view,
                on_key: None,
                on_focus: None,
            },
            Overlay::Toast => OverlayDescriptor {
                title: "Lointain toast",
                size: (360.0, 40.0),
                kind: K::NonActivatingPanel { radius: toast::RADIUS },
                view: toast::overlay_view,
                on_key: None,
                on_focus: None,
            },
            Overlay::Peek => OverlayDescriptor {
                title: "Lointain sidebar peek",
                size: (252.0, WINDOW.1 - sidebar_peek::TOP_INSET - sidebar_peek::BOTTOM_INSET),
                kind: K::NonActivatingPanel { radius: sidebar_peek::CARD_RADIUS },
                view: sidebar_peek::overlay_view,
                on_key: Some(sidebar_peek::on_key),
                on_focus: Some(sidebar_peek::on_focus),
            },
            Overlay::Preview => OverlayDescriptor {
                title: "Lointain link preview",
                size: WINDOW,
                kind: K::BorderlessOverlay,
                view: link_preview::overlay_view,
                on_key: Some(link_preview::on_overlay_key),
                on_focus: None,
            },
            Overlay::Quick => OverlayDescriptor {
                title: "Lointain",
                size: (link_preview::QUICK_DEFAULT_W as f32, link_preview::QUICK_DEFAULT_H as f32),
                kind: K::StandaloneResizable { min_size: (360.0, 320.0), radius: link_preview::CARD_RADIUS },
                view: link_preview::quick_window_view,
                on_key: Some(link_preview::on_quick_key),
                on_focus: None,
            },
            Overlay::NavHistory => OverlayDescriptor {
                title: "Lointain navigation history",
                size: (nav_history::PANEL_WIDTH, 260.0),
                kind: K::NonActivatingPanel { radius: nav_history::PANEL_RADIUS },
                view: nav_history::overlay_view,
                on_key: Some(nav_history::on_key),
                on_focus: None,
            },
            // Non-activating so appearing or clicking buttons never steals keys from the page;
            // only explicit user opens or field presses request keys (`agent_pill::take_keys`).
            Overlay::Agent => OverlayDescriptor {
                title: "Lointain agent",
                size: (420.0, 42.0),
                kind: K::NonActivatingPanel { radius: agent_pill::RADIUS },
                view: agent_pill::overlay_view,
                on_key: Some(on_key),
                on_focus: Some(agent_pill::on_focus),
            },
            Overlay::Report => OverlayDescriptor {
                title: "Lointain report",
                size: (report::WIDTH, 160.0),
                kind: K::NonActivatingPanel { radius: report::RADIUS },
                view: report::overlay_view,
                on_key: Some(report::on_window_key),
                on_focus: Some(report::on_focus),
            },
        }
    }

    /// Its window spec, assembled from [`Self::descriptor`] with optional full-window size and
    /// transient parent window overrides.
    pub(crate) fn spec_for(
        self,
        size_override: Option<(f32, f32)>,
        transient_for: Option<rune::WindowHandle>,
    ) -> rune::SharedWindowSpec<State> {
        let d = self.descriptor();
        let size = size_override.unwrap_or(d.size);
        let mut options = d.kind.options();
        if let Some(main) = transient_for {
            options = options.transient_for(main);
        }
        let mut spec = rune::SharedWindowSpec::new(self.key(), d.title, size, d.view).options(options);
        if let Some(f) = d.on_key {
            spec = spec.on_key(f);
        }
        if let Some(f) = d.on_focus {
            spec = spec.on_focus(f);
        }
        spec
    }

    /// Its window spec, assembled from [`Self::descriptor`].
    pub fn spec(self) -> rune::SharedWindowSpec<State> {
        self.spec_for(None, None)
    }

    /// Its window key, title, first size and options, derived from [`Self::descriptor`].
    pub fn frame(self) -> (&'static str, &'static str, (f32, f32), rune::WindowOptions) {
        let d = self.descriptor();
        (self.key(), d.title, d.size, d.kind.options())
    }

    /// Its window, once made.
    pub(crate) fn window(self, s: &State) -> Option<rune::WindowHandle> {
        s.overlays.window(self).cloned()
    }
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod overlay_window_tests {
    use super::*;

    #[test]
    fn every_overlay_window_satisfies_structural_invariants() {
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
            // Key/focus handler and color-scheme routing invariants.
            let desc = o.descriptor();
            assert_eq!(
                desc.on_key.is_some(),
                matches!(o, Overlay::Bar | Overlay::Peek | Overlay::Preview | Overlay::Quick | Overlay::NavHistory | Overlay::Agent | Overlay::Report),
                "{o:?}: key handler attachment must match interactive overlays"
            );
            assert_eq!(
                desc.on_focus.is_some(),
                matches!(o, Overlay::Bar | Overlay::Peek | Overlay::Agent | Overlay::Report),
                "{o:?}: focus handler attachment must match focus-aware overlays"
            );
            assert_eq!(
                o.uses_main_scheme(),
                matches!(o, Overlay::Bar | Overlay::Peek),
                "{o:?}: only Bar and Peek follow the main theme appearance"
            );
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

    /// Both the workspace `Cargo.lock` and `crates/trial/Cargo.lock` (built with `--locked` in
    /// CI) must list `lointain-core` at the current workspace version, and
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
