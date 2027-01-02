//! Window, page, and floating overlay placement for the frame loop.
//!
//! Computes the page card's rect (including single-size sidebar sliding), syncs Chromium page and
//! preview windows, places child overlays in [`Overlay::PLACE_ORDER`], updates overlay color
//! schemes, and persists the main window's frame once it settles.

use std::sync::atomic::Ordering;
use std::time::Duration;

use lointain_engine::seam::Host;
use rune::Tx;

use crate::state::State;
use crate::{
    HAS_OVERLAY_WINDOWS, MAIN_WINDOW, OVERLAY_WINDOWS, Overlay, UI_PERF, UiPerf, WINDOW, agent_pill, hover_preview,
    link_preview, link_status, motion, nav_history, overlay, poke, report, sidebar_peek, spec, split, toast, view,
};

/// The window's frame as last seen, written once more as the process exits.
pub static LAST_FRAME: std::sync::Mutex<Option<[f64; 4]>> = std::sync::Mutex::new(None);

/// How long a lazily-opened secondary overlay stays allocated while hidden before closing its
/// native window and releasing its Metal swapchain back to macOS.
const OVERLAY_IDLE_CLOSE_SECS: f64 = 60.0;

// ---- Overlay window placement & registry glue ---------------------------------------------------

/// The app around the overlay windows. Without a `Tx` (the quiet closes) it only moves and hides them.
struct LivePlacer<'a> {
    tx: Option<&'a mut Tx>,
    bar_inline: bool,
    scheme: Option<(bool, bool)>,
    engine: &'a mut dyn lointain_engine::Engine,
}

impl overlay::OverlayPlacer<rune::WindowHandle> for LivePlacer<'_> {
    fn can_open(&self) -> bool {
        self.tx.is_some() && !self.bar_inline && HAS_OVERLAY_WINDOWS.load(Ordering::Relaxed)
    }

    fn window_bounds(&self) -> [f64; 4] {
        whole_window_of(self.engine)
    }

    fn open_window(&mut self, o: Overlay) -> Option<rune::WindowHandle> {
        let mut spec = o.spec();
        if o.is_full_window() {
            // As large from the first as it will be: it is laid over the whole browser window.
            let whole = self.window_bounds();
            spec = spec.size((whole[2] as f32, whole[3] as f32));
        }
        if o.is_child()
            && let Some(main) = MAIN_WINDOW.with(|m| m.borrow().clone())
        {
            spec = spec.options(o.frame().3.transient_for(main));
        }
        let handle = self.tx.as_mut()?.open_shared_window(spec);
        if let Some((dark, chrome_dark)) = self.scheme {
            apply_overlay_scheme(o, &handle, dark, chrome_dark);
        }
        Some(handle)
    }

    fn host(&mut self, call: Host) {
        self.engine.host(call); // sweep: allow, needs the overlay windows, which a headless run has none of
    }

    fn wake_after(&mut self, delay: Duration) {
        if let Some(tx) = &mut self.tx {
            tx.wake_after(delay);
        }
    }

    fn wake_at(&mut self, clock: f64) {
        if let Some(tx) = &mut self.tx {
            tx.wake_at(clock);
        }
    }
}

/// The overlay windows, with the app around them.
fn overlays<'a>(s: &'a mut State, tx: Option<&'a mut Tx>) -> (&'a mut overlay::OverlayRegistry, LivePlacer<'a>) {
    (&mut s.overlays, LivePlacer { tx, bar_inline: s.bar_inline, scheme: s.scheme, engine: s.engine.as_mut() })
}

pub(crate) fn place_hud_overlay(s: &mut State, o: Overlay, hud: overlay::Hud, tx: &mut Tx) {
    let (windows, mut placer) = overlays(s, Some(tx));
    windows.step_hud(o, hud, &mut placer);
}

pub(crate) fn place_panel_overlay(s: &mut State, o: Overlay, pres: overlay::PanelPresentation, clock: f64, tx: &mut Tx) -> overlay::PanelStep {
    let (windows, mut placer) = overlays(s, Some(tx));
    windows.step_panel(o, pres, clock, &mut placer)
}

/// Places the child overlays in [`Overlay::PLACE_ORDER`]: what is shown on the same frame stacks in
/// that order, and the bar, synced here once more, goes back over what a page switch or a display
/// change raised. True when a panel whose view reads its place moved.
pub(crate) fn place_child_overlays(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    for o in Overlay::PLACE_ORDER {
        match o {
            Overlay::Preview => place_link_preview(s, clock, tx),
            Overlay::Peek => sidebar_peek::place_overlay(s, clock, tx),
            Overlay::NavHistory => place_nav_history_overlay(s, clock, tx),
            Overlay::Hover => place_hud_overlay(s, o, overlay::Hud::when(hover_visible(s)), tx),
            Overlay::Status => link_status::place_overlay(s, tx),
            Overlay::Agent => changed |= place_agent(s, tx),
            Overlay::Report => changed |= place_report(s, clock, tx),
            Overlay::Toast => place_toast(s, clock, tx),
            Overlay::Bar => sync_bar_overlay(s, false, tx),
            Overlay::Drag | Overlay::Quick => {}
        }
    }
    changed
}

/// Gives the card in `o` the keys it asked for. While the bar is up its request waits, unread.
fn grant_overlay_keys(s: &mut State, o: Overlay, asks: impl FnOnce(&mut State) -> bool) {
    if let Some(n) = s.overlays.keys_window(o, want_bar_overlay(s))
        && asks(s)
    {
        s.engine.host(Host::AgentKeys(n)); // sweep: allow, needs its overlay window, which a headless run has none of
    }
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
fn want_bar_overlay(s: &State) -> bool {
    s.bar.open
        || s.tab_menu.is_some()
        || s.page_menu.is_some()
        || s.confirm.is_some()
        || s.switcher.is_visible()
}

/// Puts the bar's window up or takes it away, as [`want_bar_overlay`] says. `refocus` gives it the
/// keys again though it is up.
pub(crate) fn sync_bar_overlay(s: &mut State, refocus: bool, tx: &mut Tx) {
    sync_bar_with(s, refocus, Some(tx));
}

/// The same for paths without `&mut Tx` (e.g. `dismiss_*_quiet`), which only ever close or move it.
pub(crate) fn sync_bar_overlay_no_tx(s: &mut State) {
    sync_bar_with(s, false, None);
}

fn sync_bar_with(s: &mut State, refocus: bool, tx: Option<&mut Tx>) {
    // A background run (live checks) must never become the active app, and the bar's launcher
    // panel takes the keys whenever it shows: there the bar and its menus run without a window.
    if s.bar_inline || !HAS_OVERLAY_WINDOWS.load(Ordering::Relaxed) || lointain_engine::is_background() {
        return;
    }
    let want = want_bar_overlay(s);
    let (windows, mut placer) = overlays(s, tx);
    windows.sync_bar(want, refocus, &mut placer);
}

/// Exhaustive logical-activity check used by [`reclaim_idle_overlays`] alongside each slot's
/// own state.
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
        // Placed earlier in the same poll: their own windows say it.
        Overlay::Agent | Overlay::Report => false,
    }
}

/// Closes lazily-opened secondary overlay windows that have been hidden for
/// [`OVERLAY_IDLE_CLOSE_SECS`], freeing their Metal swapchains during long sessions.
pub(crate) fn reclaim_idle_overlays(s: &mut State, clock: f64, tx: &mut Tx) {
    if s.bar_inline || !HAS_OVERLAY_WINDOWS.load(Ordering::Relaxed) {
        return;
    }
    let active = Overlay::ALL.map(|o| overlay_logically_active(s, o));
    let (windows, mut placer) = overlays(s, Some(tx));
    windows.reclaim_idle(|o| active[o.index()], clock, OVERLAY_IDLE_CLOSE_SECS, &mut placer);
}

/// Takes the overlay windows `main` made into `State` and keeps them out of the page's window
/// group once each has a window number (some get one only after they first show).
pub(crate) fn attach_overlay_windows(s: &mut State) {
    let engine = s.engine.as_mut();
    s.overlays.attach_windows(
        |o| OVERLAY_WINDOWS.with(|w| w.borrow_mut()[o.index()].take()),
        |took| {
            let ms = took.as_secs_f64() * 1000.0;
            UI_PERF.with(|g| {
                let mut g = g.borrow_mut();
                let p = g.get_or_insert_with(UiPerf::default);
                p.overlay_opens += 1;
                p.overlay_open_max_ms = p.overlay_open_max_ms.max(ms);
            });
        },
        |call| engine.host(call), // sweep: allow, needs the overlay windows, which a headless run has none of
    );
}

// ---- Window frame persistence & theme appearance ------------------------------------------------

/// Puts the window back where it was last run (made to fit today's screens), then keeps its
/// place in `window.json` once it has been still for half a second.
pub(crate) fn keep_window_place(s: &mut State, tx: &mut Tx) {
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

/// Light themes get the light system appearance and dark themes the dark one, so the bar's
/// frosted material reads as the theme's surface instead of the Mac's own setting. The toast
/// and the nav-history window (the split rail too) follow the chrome around them, which is
/// dark in Private Night as well: their native glass drops their own fill, so on a dark Mac a
/// light theme's dark ink would otherwise sit on dark glass.
pub(crate) fn follow_theme_appearance(s: &mut State, tx: &mut Tx) {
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
fn page_card_rect(s: &State, laid: [f32; 4]) -> [f32; 4] {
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
pub(crate) fn initial_card_rect(s: &State, win_size: (f32, f32)) -> [f32; 4] {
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

pub(crate) fn sync_pinned_tabs(s: &mut State) {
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
        && let Some(n) = step.window
    {
        sync_preview_cef(s.engine.as_mut(), &mut s.preview_cef_rect, (n, key, cef));
    }
}

pub(crate) fn place_quick_preview(s: &mut State, tx: &mut Tx) {
    if s.bar_inline {
        return;
    }
    let want = s.quick_preview.as_ref().map(|q| (q.key, q.frame, link_preview::quick_cef_rect(q.frame)));
    if want.is_none() {
        clear_preview_cef(s.engine.as_mut(), &mut s.quick_cef_rect);
    }
    let want_frame = want.map(|(_, frame, _)| frame);
    let (windows, mut placer) = overlays(s, Some(tx));
    let window = windows.step_quick(want_frame, &mut placer);
    if let Some((key, _, cef)) = want
        && let Some(n) = window
    {
        sync_preview_cef(s.engine.as_mut(), &mut s.quick_cef_rect, (n, key, cef));
    }
}

// ---- Placing the notices: the agent's pill and the toast ----------------------------------------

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
    grant_overlay_keys(s, Overlay::Agent, agent_pill::asks_for_keys);
    step.rect_changed
}

/// Takes the shadows again on every frame of what moves, and for a few more: a frame is on screen a
/// little after it is drawn. macOS draws the shadow of a transparent window from a picture it took
/// of it when the window last changed size: the card's stayed around the pill it closed to, and
/// went all at once.
pub(crate) fn step_shadows(s: &mut State, clock: f64, tx: &mut Tx) {
    const LATER: f64 = 0.1;
    let engine = s.engine.as_mut();
    let more = s.overlays.step_shadows(clock, LATER, |n| engine.host(Host::Reshadow(n))); // sweep: allow, needs its overlay window, which a headless run has none of
    if more && !s.bar_inline {
        tx.wake_after(Duration::ZERO);
    }
}

fn report_presentation(s: &State) -> overlay::PanelPresentation {
    let want = (!s.bar_inline).then(|| report::overlay_rect(s, card_rect(s, s.slot.unwrap_or([0.0, 0.0, WINDOW.0, WINDOW.1])))).flatten();
    overlay::PanelPresentation::plain(want)
}

/// The report's card, in the page's corner. True when its window changed: it is drawn again.
fn place_report(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let step = place_panel_overlay(s, Overlay::Report, report_presentation(s), clock, tx);
    grant_overlay_keys(s, Overlay::Report, report::asks_for_keys);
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

/// Marks child overlays unattached on display configuration changes, requesting a one-shot
/// keyboard refocus on `Overlay::Bar` only when an active confirm dialog is open while Lointain
/// is the frontmost app (other `Bar` modals already recover focus via `settle_focus`).
fn handle_display_resync(s: &mut State) {
    s.overlays.mark_display_resync(s.confirm.is_some() && s.engine.app_active());
}

pub(crate) fn place_page(s: &mut State) {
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
            s.overlays.mark_all_child_unattached();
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
fn whole_window(s: &State) -> [f64; 4] {
    whole_window_of(s.engine.as_ref())
}

/// The lifted card is drawn over the page once it leaves the sidebar, in a window made as the drag
/// starts.
pub(crate) fn drag_hud(s: &State) -> overlay::Hud {
    match s.drag {
        Some(d) if view::lifted_crosses_sidebar(s, d) && s.drop_preview.is_none() => overlay::Hud::Shown,
        Some(_) => overlay::Hud::Ready,
        None => overlay::Hud::Away,
    }
}

fn hover_visible(s: &State) -> bool {
    ((s.hover_preview.is_visible() && hover_preview::can_show_previews(s)) || poke::overlay_forced(Overlay::Hover)) && !s.bar_inline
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
            s.overlays.seed(o, Some(r));
        }
        for o in [Overlay::Toast, Overlay::Peek, Overlay::NavHistory, Overlay::Agent, Overlay::Report, Overlay::Preview] {
            s.overlays.seed(o, Some(r));
        }
        s.overlays.seed(Overlay::Quick, Some(r));

        // Sliding the sidebar without switching pages keeps every overlay attached.
        s.sidebar_shown = 0.25;
        place_page(&mut s);
        for o in Overlay::ALL {
            if o.is_child() && o != Overlay::Bar {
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
    use crate::{confirm, drag};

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

        // 4. HUD callers: Status & Hover show when active and respect bar_inline; Drag
        //    shows once the lifted card crosses the sidebar edge.
        let tab = s.b.current().active.expect("demo space has an active tab");
        assert!(link_status::overlay_visible(&s, true), "Status shows over active pane");
        assert!(!link_status::overlay_visible(&s, false), "Status hides without active pane");
        s.bar_inline = true;
        assert!(!link_status::overlay_visible(&s, true), "bar_inline suppresses Status HUD");
        s.bar_inline = false;

        s.sidebar = true;
        s.sidebar_shown = 1.0;
        assert!(!hover_visible(&s), "Hover hides when no preview is visible");
        s.hover_preview.show_at(hover_preview::PreviewTarget::Tab(tab), tab, [12.0, 120.0, 220.0, 34.0]);
        assert!(hover_visible(&s), "Hover shows when preview is visible and eligible");
        s.bar_inline = true;
        assert!(!hover_visible(&s), "bar_inline suppresses Hover HUD");
        s.bar_inline = false;
        s.hover_preview.dismiss_hard();

        assert_eq!(drag_hud(&s), overlay::Hud::Away);
        s.drag = Some(drag::Drag {
            item: drag::DragItem::Tab(tab),
            tab,
            over: None,
            last: None,
            at: Some([40.0, 120.0]),
            grab: [10.0, 10.0],
        });
        assert_eq!(drag_hud(&s), overlay::Hud::Ready, "a card in the sidebar is drawn there");
        s.drag.as_mut().unwrap().at = Some([s.theme.layout.sidebar_width + 40.0, 120.0]);
        assert_eq!(drag_hud(&s), overlay::Hud::Shown, "one that left it is drawn over the page");
        s.drag = None;
    }

    /// What is placed last is in front. The peek and the link's address each tell the engine where
    /// they are as they are placed, which shows the order in a run without windows.
    #[test]
    fn the_overlays_are_placed_in_their_order() {
        let (engine, replay) = lointain_engine::seam::Replay::shared(vec![]);
        let mut s = State::demo();
        s.engine = engine;
        s.slot = Some([0.0, 0.0, 1310.0, 840.0]);
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        let tab = s.b.current().active.expect("a page on screen");
        let mut rt = rune::Runtime::new(s, agent_pill::overlay_view, (700.0, 480.0), rune::Env::new(true, 1.0));
        rt.update(|s, tx| {
            link_status::on_status(s, tab, "https://example.org/".into(), None);
            replay.borrow_mut().host.clear();
            place_child_overlays(s, 1.0, tx);
        });
        let r = replay.borrow();
        let at = |f: fn(&Host) -> bool| r.host.iter().position(f).expect("told");
        assert!(at(|h| matches!(h, Host::PeekZone(Some(_)))) < at(|h| matches!(h, Host::StatusDodgeZone(Some(_)))), "{:?}", r.host);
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
    fn a_refused_key_request_waits_and_the_quick_window_and_a_display_change_are_told() {
        let mut rt = rune::Runtime::new(State::demo(), agent_pill::overlay_view, (700.0, 480.0), rune::Env::new(true, 1.0));
        // While the bar is up, or the card has no window, its request stays unread.
        rt.state.bar_inline = false;
        rt.update(|st, tx| report::open_feedback(st, tx));
        assert!(rt.state.reports.card.is_some());
        rt.state.bar.open = true;
        rt.update(|st, _| {
            grant_overlay_keys(st, Overlay::Report, report::asks_for_keys);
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

        // Closed at once, the external links' window lets its page go.
        let (engine, replay) = lointain_engine::seam::Replay::shared(vec![]);
        let mut s = State::demo();
        s.engine = engine;
        let q_rect = [200.0, 120.0, 560.0, 680.0];
        s.quick_cef_rect = Some((77, tab_page(9), [0.0, 40.0, 560.0, 640.0]));
        s.overlays.seed(Overlay::Quick, Some(q_rect));
        s.hide_quick_window();
        assert!(s.quick_cef_rect.is_none());
        assert!(s.overlays.rect(Overlay::Quick).is_none());
        assert!(
            replay.borrow().host.iter().any(|h| matches!(h, Host::ShowPreview { host_window: 77, tab: None, .. })),
            "hide_quick_window detaches Quick CEF preview host"
        );

        // A display change asks for the keys again only under a dialog, and only in the front app.
        let (engine, replay) = lointain_engine::seam::Replay::shared(vec![]);
        let mut s = State::demo();
        s.engine = engine;
        s.confirm = Some(confirm::SpaceConfirm::EndPrivate { return_focus: None });
        replay.borrow_mut().world.app_active = false;
        handle_display_resync(&mut s);
        assert!(
            !s.overlays.asks_for_the_bars_keys(),
            "background display resync with confirm open must NOT request keyboard focus"
        );
        replay.borrow_mut().world.app_active = true;
        handle_display_resync(&mut s);
        assert!(
            s.overlays.asks_for_the_bars_keys(),
            "active display resync with confirm open must request one-shot Bar refocus"
        );
        let (engine2, replay2) = lointain_engine::seam::Replay::shared(vec![]);
        let mut s2 = State::demo();
        s2.engine = engine2;
        s2.bar.open = true;
        replay2.borrow_mut().world.app_active = true;
        handle_display_resync(&mut s2);
        assert!(
            !s2.overlays.asks_for_the_bars_keys(),
            "display resync without confirm open leaves focus recovery to bar/menu settle_focus"
        );
    }
}
