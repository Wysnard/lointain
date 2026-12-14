//! Sidebar tab hover preview (approved Proposal 05 from `target/polish-final/hover.html` and
//! `proposal.html`): hovering any non-active sidebar tab (regular, kept, pinned, or split pair)
//! shows a quiet, click-through preview card anchored beside the sidebar, floating above native
//! Chromium page windows without stealing keyboard focus or intercepting clicks.
//!
//! Thumbnails for open ordinary tabs are captured on demand through the existing engine seam
//! (`Command::Cdp` `Page.captureScreenshot` -> `Event::CdpResult`), decoded and downscaled off the
//! UI thread, and stored in a bounded, memory-only LRU cache. Closed kept/pinned links, lazy or
//! dormant tabs (`!s.created.contains(&id)`), native internal tabs, failed/loading tabs, and all
//! private tabs are never woken or screenshotted; they render cleanly as text-only cards.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use lointain_core::{Split, TabId};
use lointain_engine::Command;
use rune::{
    Align, Color, Cx, El, ImageCache, ImageLimits, Pixels, Shadow, Spring, SurfaceFit, Transition, Tx,
    col, el, icon, row, text,
};

use crate::look::{Edges, Look, color};
use crate::state::State;
use crate::view::{address_of, favicon, look, sidebar_on_right};

/// Desktop Snapshot 02 preview card width (`306pt`, matching `preview.html`).
pub const PREVIEW_W: f32 = 306.0;
/// Single-tab thumbnail height (`144pt`, matching `preview.html` `.shot`).
pub const SHOT_H: f32 = 144.0;
/// Split-pair twin thumbnail height (`100pt`, matching `preview.html` `.twins .shot`).
pub const TWIN_SHOT_H: f32 = 100.0;
/// Gap between the sidebar's page-side edge and the preview card (`6pt`, matching `preview.html`).
const SIDEBAR_GAP: f32 = 6.0;
/// Minimum horizontal and top edge margin inside the window (`9pt`).
const EDGE_PAD: f32 = 9.0;
/// Minimum bottom edge margin inside the window (`10pt`).
const BOTTOM_PAD: f32 = 10.0;
/// Cold hover delay before showing the preview card (`380ms`).
pub const DELAY_COLD_SECS: f64 = 0.380;
/// Warm rapid-switch delay when moving directly between eligible tabs (`75ms`).
pub const DELAY_WARM_SECS: f64 = 0.075;
/// Grace window after leaving a visible preview during which another eligible tab opens warm (`320ms`).
pub const HOT_WINDOW_SECS: f64 = 0.320;
/// Bounded memory-only thumbnail cache entry ceiling.
pub const MAX_CACHE_ENTRIES: usize = 24;
/// Bounded memory-only thumbnail cache decoded RGBA byte budget (16 MiB).
pub const MAX_CACHE_BYTES: usize = 16 * 1024 * 1024;
/// Maximum thumbnail decode width in device pixels (2× of `PREVIEW_W`).
const MAX_THUMB_PX: u32 = 612;
/// Upper ceiling on raw base64 screenshot payload size accepted from CDP (10 MiB).
const MAX_BASE64_BYTES: usize = 10 * 1024 * 1024;

static APP_WAKER: Mutex<Option<Arc<dyn Fn() + Send + Sync>>> = Mutex::new(None);

/// Registers the live app waker (called once from `main.rs`) so off-thread thumbnail decodes wake
/// the UI loop cleanly when a screenshot finishes decoding.
pub fn set_waker(wake: impl Fn() + Send + Sync + 'static) {
    *APP_WAKER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(wake));
}

fn current_waker() -> Arc<dyn Fn() + Send + Sync> {
    APP_WAKER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| Arc::new(|| {}))
}

/// What sidebar item the hover preview represents: one tab or a non-active split pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewTarget {
    Tab(TabId),
    Split(Split),
}

impl PreviewTarget {
    pub fn tabs(self) -> Vec<TabId> {
        match self {
            PreviewTarget::Tab(id) => vec![id],
            PreviewTarget::Split(sp) => vec![sp.a, sp.b],
        }
    }

    pub fn contains(self, id: TabId) -> bool {
        match self {
            PreviewTarget::Tab(t) => t == id,
            PreviewTarget::Split(sp) => sp.has(id),
        }
    }

    pub fn is_split(self) -> bool {
        matches!(self, PreviewTarget::Split(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Idle,
    Pending {
        target: PreviewTarget,
        hovered_tab: TabId,
        since: f64,
        delay: f64,
        anchor: Option<[f32; 4]>,
    },
    Visible {
        target: PreviewTarget,
        hovered_tab: TabId,
        anchor: Option<[f32; 4]>,
    },
}

struct ThumbEntry {
    url: String,
    nav_gen: u64,
    pixels: Pixels,
    bytes: usize,
    last_used: u64,
}

#[derive(Clone, Debug)]
struct InFlightCapture {
    cdp_id: u64,
    tab: TabId,
    url: String,
    nav_gen: u64,
}

struct DecodeJob {
    cdp_id: u64,
    tab: TabId,
    url: String,
    nav_gen: u64,
    raw_json: String,
}

struct DecodedThumb {
    cdp_id: u64,
    tab: TabId,
    url: String,
    nav_gen: u64,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

struct ThumbWorker {
    tx: mpsc::Sender<DecodeJob>,
    rx: mpsc::Receiver<DecodedThumb>,
    ready: Arc<AtomicBool>,
}

impl ThumbWorker {
    fn spawn() -> Option<Self> {
        let (job_tx, job_rx) = mpsc::channel::<DecodeJob>();
        let (res_tx, res_rx) = mpsc::channel::<DecodedThumb>();
        let ready = Arc::new(AtomicBool::new(false));
        let ready_worker = Arc::clone(&ready);
        let wake = current_waker();
        std::thread::Builder::new()
            .name("lointain-thumb-decode".into())
            .spawn(move || {
                let decode_cache = ImageCache::new(Arc::new(|| {}));
                while let Ok(job) = job_rx.recv() {
                    let Some((w, h, rgba)) = decode_cdp_screenshot_rgba(&decode_cache, &job.raw_json) else {
                        continue;
                    };
                    if res_tx
                        .send(DecodedThumb {
                            cdp_id: job.cdp_id,
                            tab: job.tab,
                            url: job.url,
                            nav_gen: job.nav_gen,
                            width: w,
                            height: h,
                            rgba,
                        })
                        .is_ok()
                    {
                        ready_worker.store(true, Ordering::Release);
                        wake();
                    }
                }
            })
            .ok()?;
        Some(ThumbWorker { tx: job_tx, rx: res_rx, ready })
    }
}

/// Bounded memory-only LRU cache for decoded tab preview thumbnails. Never persisted to disk and
/// never populated for private tabs.
pub struct ThumbnailCache {
    entries: HashMap<TabId, ThumbEntry>,
    total_bytes: usize,
    use_tick: u64,
    max_entries: usize,
    max_bytes: usize,
}

impl Default for ThumbnailCache {
    fn default() -> Self {
        Self::with_limits(MAX_CACHE_ENTRIES, MAX_CACHE_BYTES)
    }
}

impl ThumbnailCache {
    pub fn with_limits(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            total_bytes: 0,
            use_tick: 0,
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// Looks up a valid cached thumbnail matching exact `(tab, url, nav_gen)` without mutating LRU.
    pub fn peek(&self, tab: TabId, url: &str, nav_gen: u64) -> Option<&Pixels> {
        self.entries
            .get(&tab)
            .filter(|e| e.nav_gen == nav_gen && e.url == url)
            .map(|e| &e.pixels)
    }

    /// Touches `tab` as most-recently-used if present and valid for `(url, nav_gen)`.
    pub fn touch(&mut self, tab: TabId, url: &str, nav_gen: u64) -> bool {
        if let Some(e) = self.entries.get_mut(&tab)
            && e.nav_gen == nav_gen
            && e.url == url
        {
            self.use_tick = self.use_tick.wrapping_add(1);
            e.last_used = self.use_tick;
            return true;
        }
        false
    }

    /// Inserts a thumbnail for `(tab, url, nav_gen)`, evicting least-recently-used entries until
    /// both entry-count and total-byte caps are respected.
    pub fn insert(&mut self, tab: TabId, url: String, nav_gen: u64, pixels: Pixels, bytes: usize) {
        if bytes == 0 || bytes > self.max_bytes {
            return;
        }
        if let Some(old) = self.entries.remove(&tab) {
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes);
        }
        while !self.entries.is_empty()
            && (self.entries.len() >= self.max_entries || self.total_bytes + bytes > self.max_bytes)
        {
            let Some((&evict_id, _)) = self.entries.iter().min_by_key(|(_, e)| e.last_used) else {
                break;
            };
            if let Some(removed) = self.entries.remove(&evict_id) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
            }
        }
        self.use_tick = self.use_tick.wrapping_add(1);
        self.total_bytes += bytes;
        self.entries.insert(
            tab,
            ThumbEntry { url, nav_gen, pixels, bytes, last_used: self.use_tick },
        );
    }

    pub fn remove(&mut self, tab: TabId) -> bool {
        if let Some(old) = self.entries.remove(&tab) {
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes);
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
    }
}

/// Complete hover-preview controller held on [`State`].
pub struct HoverPreview {
    phase: Phase,
    hot_until: Option<f64>,
    /// When set, `enter(tab)` refuses to start a preview for this tab until `leave(tab)` clears
    /// it — preventing rebound on Escape (from `tab_menu` or from a visible preview) while the
    /// pointer remains stationary over the tab.
    suppress_rebound: Option<TabId>,
    /// Per-tab monotonic navigation generation; bumped on URL change, reload, back/forward,
    /// navigate, crash, load failure, return-to-original, or close.
    nav_gen: HashMap<TabId, u64>,
    /// Tabs for which a capture attempt has already been dispatched at their current `nav_gen`,
    /// preventing repeated or continuous CDP requests when a snapshot is unavailable.
    attempted: HashMap<TabId, u64>,
    /// Currently in-flight async CDP capture requests keyed by `cdp_id`.
    in_flight: HashMap<u64, InFlightCapture>,
    /// Cancelled/invalidated `cdp_id`s that were already sent to the decode worker.
    cancelled_decodes: HashSet<u64>,
    /// Bounded memory-only LRU thumbnail cache for open ordinary tabs.
    pub cache: ThumbnailCache,
    /// Lazy off-thread screenshot decoder (spawned only on first real CDP screenshot receipt).
    worker: Option<ThumbWorker>,
    /// Last scroll offset seen on sidebar scroll containers while hover preview was active.
    scroll_seen: Option<[f32; 3]>,
    /// Live scroll offsets written by sidebar scroll containers while hover preview is active.
    pub scroll_offsets: [std::rc::Rc<std::cell::Cell<f32>>; 3],
}

impl Default for HoverPreview {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            hot_until: None,
            suppress_rebound: None,
            nav_gen: HashMap::new(),
            attempted: HashMap::new(),
            in_flight: HashMap::new(),
            cancelled_decodes: HashSet::new(),
            cache: ThumbnailCache::default(),
            worker: None,
            scroll_seen: None,
            scroll_offsets: [
                std::rc::Rc::new(std::cell::Cell::new(0.0)),
                std::rc::Rc::new(std::cell::Cell::new(0.0)),
                std::rc::Rc::new(std::cell::Cell::new(0.0)),
            ],
        }
    }
}

impl HoverPreview {
    pub fn is_visible(&self) -> bool {
        matches!(self.phase, Phase::Visible { .. })
    }

    pub fn is_pending(&self) -> bool {
        matches!(self.phase, Phase::Pending { .. })
    }

    pub fn is_active(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }

    pub fn visible_target(&self) -> Option<PreviewTarget> {
        match self.phase {
            Phase::Visible { target, .. } => Some(target),
            _ => None,
        }
    }

    pub fn pending_target(&self) -> Option<PreviewTarget> {
        match self.phase {
            Phase::Pending { target, .. } => Some(target),
            _ => None,
        }
    }

    pub fn visible_anchor(&self) -> Option<[f32; 4]> {
        match self.phase {
            Phase::Visible { anchor, .. } => anchor,
            _ => None,
        }
    }

    pub fn is_rebound_suppressed(&self, id: TabId) -> bool {
        self.suppress_rebound == Some(id)
    }

    /// True when `id` is currently hovered by a pending or visible preview and needs its laid-out
    /// anchor rect recorded via `on_layout`. Idle tabs never attach `on_layout` (preserving 200-tab
    /// perf budget).
    pub fn needs_anchor(&self, id: TabId) -> bool {
        match self.phase {
            Phase::Pending { target, .. } | Phase::Visible { target, .. } => target.contains(id),
            Phase::Idle => false,
        }
    }

    /// True when `id` should show the subtle `.lit` hover-preview row accent (`preview.html`).
    pub fn highlights(&self, id: TabId) -> bool {
        match self.phase {
            Phase::Visible { target, .. } => target.contains(id),
            _ => false,
        }
    }

    /// Updates the laid-out window rect of the currently pending/visible anchor row or split row.
    pub fn set_anchor(&mut self, id: TabId, rect: [f32; 4]) {
        match &mut self.phase {
            Phase::Pending { target, anchor, .. } | Phase::Visible { target, anchor, .. }
                if target.contains(id) =>
            {
                if anchor.is_none_or(|a| a.iter().zip(rect).any(|(x, y)| (x - y).abs() > 0.5)) {
                    *anchor = Some(rect);
                }
            }
            _ => {}
        }
    }

    pub fn nav_gen(&self, id: TabId) -> u64 {
        self.nav_gen.get(&id).copied().unwrap_or(0)
    }

    pub fn in_flight_count(&self) -> usize {
        self.in_flight.len()
    }

    /// Immediately cancels any pending timer and hides any visible preview, clearing the warm
    /// window (`hot = None`). Used on click, drag, space switch, overlay open, sidebar collapse,
    /// scroll, and right-click.
    pub fn dismiss_hard(&mut self) -> bool {
        let was_visible = self.is_visible();
        self.phase = Phase::Idle;
        self.hot_until = None;
        self.scroll_seen = None;
        was_visible
    }

    /// Immediately cancels timer & visible preview when opening a context menu (`tab_menu`).
    pub fn cancel_for_menu(&mut self) -> bool {
        self.suppress_rebound = None;
        self.dismiss_hard()
    }

    /// Called when `tab_menu` closes (Escape, ArrowLeft, outside click, or action): suppresses
    /// hover rebound on the target/hovered tab until the pointer leaves and re-enters fresh.
    pub fn on_menu_closed(&mut self, menu_tab: Option<TabId>, hovered: Option<TabId>) {
        self.phase = Phase::Idle;
        self.hot_until = None;
        self.scroll_seen = None;
        self.suppress_rebound = hovered.or(menu_tab);
    }

    /// Called when the user presses Escape directly while a hover preview is visible: hides the
    /// preview and suppresses rebound on that tab until the pointer leaves and enters fresh.
    pub fn dismiss_escape(&mut self, hovered: Option<TabId>) -> bool {
        let target_tab = match self.phase {
            Phase::Visible { hovered_tab, .. } | Phase::Pending { hovered_tab, .. } => Some(hovered_tab),
            Phase::Idle => None,
        };
        let was_active = self.is_active();
        self.phase = Phase::Idle;
        self.hot_until = None;
        self.scroll_seen = None;
        self.suppress_rebound = hovered.or(target_tab);
        was_active
    }

    /// Bumps `tab`'s navigation generation and invalidates its cached thumbnail, attempted marker,
    /// and any in-flight capture for `tab`.
    pub fn on_tab_navigated(&mut self, tab: TabId) {
        let next = self.nav_gen(tab).wrapping_add(1);
        self.nav_gen.insert(tab, next);
        self.attempted.remove(&tab);
        self.cache.remove(tab);
        self.cancel_in_flight_for_tab(tab);
    }

    /// Drops all cached and in-flight state for a closed/removed tab and dismisses preview if it
    /// targeted `tab`.
    pub fn on_tab_closed(&mut self, tab: TabId) {
        self.on_tab_navigated(tab);
        self.nav_gen.remove(&tab);
        if self.suppress_rebound == Some(tab) {
            self.suppress_rebound = None;
        }
        if matches!(self.phase, Phase::Pending { target, .. } | Phase::Visible { target, .. } if target.contains(tab)) {
            self.dismiss_hard();
        }
    }

    /// Cleans up preview state and any private-tab metadata when private browsing ends.
    pub fn on_private_ended(&mut self, closed_tabs: &[TabId]) {
        self.dismiss_hard();
        self.suppress_rebound = None;
        for &id in closed_tabs {
            self.on_tab_closed(id);
        }
    }

    fn cancel_in_flight_for_tab(&mut self, tab: TabId) {
        let stale: Vec<u64> = self
            .in_flight
            .iter()
            .filter_map(|(&cid, req)| (req.tab == tab).then_some(cid))
            .collect();
        for cid in stale {
            self.in_flight.remove(&cid);
            self.cancelled_decodes.insert(cid);
        }
    }

    /// Directly shows a preview at a known anchor rect (for deterministic headless scenes & tests).
    pub fn show_at(&mut self, target: PreviewTarget, hovered_tab: TabId, anchor: [f32; 4]) {
        self.phase = Phase::Visible { target, hovered_tab, anchor: Some(anchor) };
        self.hot_until = None;
        self.suppress_rebound = None;
    }

    /// Seeds a cached thumbnail directly for headless tooling scenes and tests (never called by
    /// production browsing code).
    pub fn seed_thumbnail(&mut self, tab: TabId, url: impl Into<String>, pixels: Pixels, bytes: usize) {
        let nav_gen = self.nav_gen(tab);
        self.cache.insert(tab, url.into(), nav_gen, pixels, bytes);
    }
}

/// Resolves the eligible [`PreviewTarget`] for hovering `id`, or `None` when hovering `id` must
/// not show a preview (active tab, active split pair, missing tab, not in current space, or
/// blocked by sidebar/overlay/drag/editor state).
pub fn eligible_target(s: &State, id: TabId) -> Option<PreviewTarget> {
    if !can_show_previews(s) {
        return None;
    }
    let sp = s.b.current();
    if !sp.contains(id) {
        return None;
    }
    let _ = s.b.tab(id)?;
    let active = sp.active;
    if let Some(split) = sp.split_of(id) {
        // Both panes of the active split are already live on screen.
        if active.is_some_and(|a| split.has(a)) {
            return None;
        }
        return Some(PreviewTarget::Split(*split));
    }
    if active == Some(id) {
        return None;
    }
    Some(PreviewTarget::Tab(id))
}

/// Global suppression gate: hover preview is strictly disabled whenever the sidebar is hidden or
/// collapsing (unless peeking open), Welcome is open, any overlay/menu/popover/editor is open, or
/// a drag is in progress.
pub fn can_show_previews(s: &State) -> bool {
    let sidebar_accessible = (s.sidebar && s.sidebar_shown >= 0.99) || (!s.sidebar && s.peek.is_visible());
    sidebar_accessible
        && !s.welcome.open
        && s.tab_menu.is_none()
        && !s.bar.open
        && s.drag.is_none()
        && !s.divider_held
        && !s.appearance_open
        && s.site_info.is_none()
        && s.zoom_popover.is_none()
        && !s.nav_history.is_visible()
        && s.popover.is_none()
        && s.folder_editor.is_none()
        && s.renaming.is_none()
        && s.creating_space.is_none()
        && s.engine.app_active()
}

/// True when `id` is an already-alive, loaded, open ordinary web tab eligible for a real cached
/// CDP screenshot capture (never private, never native, never closed, never lazy/uncreated, never
/// loading or failed).
pub fn can_capture_thumbnail(s: &State, id: TabId) -> bool {
    if !s.engine_live || s.b.in_private() || s.b.is_private(id) || s.is_native_tab(id) {
        return false;
    }
    if !s.created.contains(&id) || s.failed.contains(&id) {
        return false;
    }
    let Some(t) = s.b.tab(id) else { return false };
    t.open
        && !t.loading
        && !t.url.trim().is_empty()
        && !t.url.eq_ignore_ascii_case("about:blank")
}

/// Called from sidebar tab/split/pin `on_hover_change(..., true)`.
pub fn on_enter(s: &mut State, id: TabId, tx: &mut Tx) {
    if s.hover_preview.suppress_rebound == Some(id) {
        return;
    }
    // Entering a genuinely different tab clears any prior Escape suppression.
    s.hover_preview.suppress_rebound = None;
    let now = tx.clock();
    let Some(target) = eligible_target(s, id) else {
        // Hovering an ineligible tab (like the active tab) dismisses any open preview cleanly.
        if s.hover_preview.is_active() {
            let was_vis = s.hover_preview.is_visible();
            s.hover_preview.phase = Phase::Idle;
            if was_vis {
                s.hover_preview.hot_until = Some(now + HOT_WINDOW_SECS);
                tx.instant();
            }
        }
        return;
    };
    // Moving between the two halves of the same already-visible or pending split pair keeps it
    // steady without re-timing or flickering.
    match &mut s.hover_preview.phase {
        Phase::Visible { target: cur, hovered_tab, .. } if *cur == target => {
            *hovered_tab = id;
            return;
        }
        Phase::Pending { target: cur, hovered_tab, .. } if *cur == target => {
            *hovered_tab = id;
            return;
        }
        _ => {}
    }
    let warm = s.hover_preview.is_visible() || s.hover_preview.hot_until.is_some_and(|until| now < until);
    let delay = if warm { DELAY_WARM_SECS } else { DELAY_COLD_SECS };
    s.hover_preview.phase = Phase::Pending {
        target,
        hovered_tab: id,
        since: now,
        delay,
        anchor: None,
    };
    tx.wake_after(Duration::from_secs_f64(delay));
}

/// Called from sidebar tab/split/pin `on_hover_change(..., false)`.
pub fn on_leave(s: &mut State, id: TabId, tx: &mut Tx) {
    if s.hover_preview.suppress_rebound == Some(id) {
        s.hover_preview.suppress_rebound = None;
    }
    let now = tx.clock();
    match s.hover_preview.phase {
        Phase::Visible { hovered_tab, .. } if hovered_tab == id => {
            s.hover_preview.phase = Phase::Idle;
            s.hover_preview.hot_until = Some(now + HOT_WINDOW_SECS);
            tx.instant();
        }
        Phase::Pending { hovered_tab, .. } if hovered_tab == id => {
            s.hover_preview.phase = Phase::Idle;
        }
        _ => {}
    }
}

/// Suppresses or dismisses hover preview while the pointer is over a tab's speaker button so the
/// preview card never interferes with muting or reading the speaker tooltip.
pub fn on_audio_hover(s: &mut State, id: TabId, inside: bool, tx: &mut Tx) {
    if inside {
        if s.hover_preview.dismiss_hard() {
            tx.instant();
        }
        s.hover_preview.suppress_rebound = Some(id);
    } else if s.hover_preview.suppress_rebound == Some(id) {
        s.hover_preview.suppress_rebound = None;
    }
}

/// Dismisses hover preview immediately when a sidebar scroll container scrolls.
pub fn on_sidebar_scroll(s: &mut State, idx: usize, offset: f32) {
    if !s.hover_preview.is_active() {
        return;
    }
    let mut seen = s.hover_preview.scroll_seen.unwrap_or([offset; 3]);
    if (seen[idx] - offset).abs() > 0.5 {
        s.hover_preview.dismiss_hard();
    } else {
        seen[idx] = offset;
        s.hover_preview.scroll_seen = Some(seen);
    }
}

/// Advances pending hover timers, checks suppression invariants, drains completed off-thread
/// thumbnail decodes, and triggers on-demand CDP captures once a preview becomes visible.
///
/// Zero work when idle (no active hover, no armed hot window, no ready worker results).
pub fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let mut changed = false;

    // 1. Drain completed off-thread thumbnail decodes (1 atomic load when idle).
    if s.hover_preview
        .worker
        .as_ref()
        .is_some_and(|w| w.ready.swap(false, Ordering::AcqRel))
    {
        changed |= drain_decoded_thumbnails(s);
    }

    if !s.hover_preview.is_active() {
        return changed;
    }

    // 2b. Dismiss immediately if any sidebar scroll container scrolled while preview is active.
    let cur_scroll = [
        s.hover_preview.scroll_offsets[0].get(),
        s.hover_preview.scroll_offsets[1].get(),
        s.hover_preview.scroll_offsets[2].get(),
    ];
    match s.hover_preview.scroll_seen {
        Some(prev) if prev.iter().zip(cur_scroll).any(|(a, b)| (a - b).abs() > 0.5) => {
            if s.hover_preview.dismiss_hard() {
                changed = true;
            }
            return changed;
        }
        None => {
            s.hover_preview.scroll_seen = Some(cur_scroll);
        }
        _ => {}
    }

    // 3. Enforce global suppression and target validity (tab closed, became active, moved space,
    //    overlay opened, sidebar collapsed, app blurred, etc.).
    let current_hovered = match s.hover_preview.phase {
        Phase::Pending { hovered_tab, .. } | Phase::Visible { hovered_tab, .. } => hovered_tab,
        Phase::Idle => return changed,
    };
    let Some(valid_target) = eligible_target(s, current_hovered) else {
        if s.hover_preview.dismiss_hard() {
            changed = true;
        }
        return changed;
    };

    // Keep split/single target synced if a tab was split/unsplit while hovered.
    match &mut s.hover_preview.phase {
        Phase::Pending { target, .. } | Phase::Visible { target, .. } if *target != valid_target => {
            *target = valid_target;
            changed = true;
        }
        _ => {}
    }

    // 4. Advance pending hover timer on Rune's virtual clock.
    if let Phase::Pending { target, hovered_tab, since, delay, anchor } = s.hover_preview.phase {
        let elapsed = (clock - since).max(0.0);
        if elapsed + 1e-6 < delay {
            let rem = (delay - elapsed).max(0.001);
            tx.wake_after(Duration::from_secs_f64(rem));
            return changed;
        }
        s.hover_preview.phase = Phase::Visible { target, hovered_tab, anchor };
        s.hover_preview.hot_until = None;
        request_missing_thumbnails(s, target);
        changed = true;
    }

    changed
}

/// Requests at most one on-demand CDP screenshot per eligible open ordinary tab in `target` whose
/// current `(url, nav_gen)` is neither cached nor already attempted.
fn request_missing_thumbnails(s: &mut State, target: PreviewTarget) {
    for id in target.tabs() {
        if !can_capture_thumbnail(s, id) {
            continue;
        }
        let Some(url) = s.b.tab(id).map(|t| t.url.clone()) else { continue };
        let nav_gen = s.hover_preview.nav_gen(id);
        if s.hover_preview.cache.touch(id, &url, nav_gen) {
            continue;
        }
        if s.hover_preview.attempted.get(&id) == Some(&nav_gen) {
            continue;
        }
        dispatch_capture(s, id, url, nav_gen);
    }
}

/// Asks Chromium for one screenshot of `id`'s page and remembers the request. The caller has
/// checked the tab can be captured and has no fresh thumbnail.
fn dispatch_capture(s: &mut State, id: TabId, url: String, nav_gen: u64) -> u64 {
    s.hover_preview.attempted.insert(id, nav_gen);
    let cdp_id = crate::ipc::next_cdp_id();
    s.hover_preview.in_flight.insert(
        cdp_id,
        InFlightCapture { cdp_id, tab: id, url, nav_gen },
    );
    let params = serde_json::json!({
        "format": "jpeg",
        "quality": 75,
        "fromSurface": true,
        "optimizeForSpeed": true,
    })
    .to_string();
    s.engine.send(Command::Cdp {
        id: cdp_id,
        tab: id.0,
        method: "Page.captureScreenshot".into(),
        params,
    });
    cdp_id
}

/// For a tab about to go to sleep (`crate::sleep`): makes sure its Snapshot exists while the
/// page still does, so the sleeping row has a picture to show. `Some(request)` when a capture
/// is on its way (one already in flight, or one asked for now): the page must stay until that
/// request is answered. `None` when there is nothing to wait for: a fresh thumbnail is already
/// cached (it is marked recently used), the page cannot be captured (private, failed, loading),
/// or a capture of this very page was already tried and gave nothing.
pub fn capture_before_sleep(s: &mut State, id: TabId) -> Option<u64> {
    if !can_capture_thumbnail(s, id) {
        return None;
    }
    let url = s.b.tab(id).map(|t| t.url.clone())?;
    let nav_gen = s.hover_preview.nav_gen(id);
    if s.hover_preview.cache.touch(id, &url, nav_gen) {
        return None;
    }
    if let Some(req) = s.hover_preview.in_flight.values().find(|r| r.tab == id && r.nav_gen == nav_gen) {
        return Some(req.cdp_id);
    }
    if s.hover_preview.attempted.get(&id) == Some(&nav_gen) {
        return None;
    }
    Some(dispatch_capture(s, id, url, nav_gen))
}

/// Handles `Event::CdpResult` on the UI thread. Returns `Some(changed)` if `cdp_id` belonged to a
/// hover-preview screenshot capture (so `ipc::on_cdp_result` is skipped), or `None` if unrelated.
pub fn on_cdp_result(s: &mut State, cdp_id: u64, tab: TabId, ok: bool, result: &str) -> Option<bool> {
    let req = s.hover_preview.in_flight.remove(&cdp_id)?;
    if !ok || req.tab != tab {
        return Some(false);
    }
    if !validate_capture_freshness(s, req.tab, &req.url, req.nav_gen) {
        return Some(false);
    }
    if result.len() > MAX_BASE64_BYTES + 256 {
        return Some(false);
    }
    if s.hover_preview.worker.is_none() {
        s.hover_preview.worker = ThumbWorker::spawn();
    }
    if let Some(w) = &s.hover_preview.worker {
        let _ = w.tx.send(DecodeJob {
            cdp_id: req.cdp_id,
            tab: req.tab,
            url: req.url,
            nav_gen: req.nav_gen,
            raw_json: result.to_string(),
        });
    }
    Some(false)
}

/// Re-validates every freshness and privacy invariant before dispatching decode or committing a
/// decoded thumbnail into the in-memory cache.
fn validate_capture_freshness(s: &State, tab: TabId, url: &str, nav_gen: u64) -> bool {
    if s.b.is_private(tab) || s.is_native_tab(tab) || s.failed.contains(&tab) {
        return false;
    }
    if s.hover_preview.nav_gen(tab) != nav_gen {
        return false;
    }
    s.b.tab(tab)
        .is_some_and(|t| t.open && !t.loading && t.url == url)
}

fn drain_decoded_thumbnails(s: &mut State) -> bool {
    let mut ready_items = Vec::new();
    if let Some(w) = &s.hover_preview.worker {
        while let Ok(item) = w.rx.try_recv() {
            ready_items.push(item);
        }
    }
    let mut changed = false;
    for item in ready_items {
        if s.hover_preview.cancelled_decodes.remove(&item.cdp_id) {
            continue;
        }
        if !validate_capture_freshness(s, item.tab, &item.url, item.nav_gen) {
            continue;
        }
        let bytes = item.rgba.len();
        let pixels = Pixels::from_rgba(item.width, item.height, item.rgba);
        s.hover_preview
            .cache
            .insert(item.tab, item.url, item.nav_gen, pixels, bytes);
        if s.hover_preview
            .visible_target()
            .is_some_and(|t| t.contains(item.tab))
        {
            changed = true;
        }
    }
    // Bound cancelled_decodes set cleanly if captures were cancelled while never returning.
    if s.hover_preview.cancelled_decodes.len() > 64 {
        s.hover_preview.cancelled_decodes.clear();
    }
    changed
}

/// Decodes a CDP `Page.captureScreenshot` JSON payload (`{"data":"<base64>"}`) off the UI thread
/// into bounded straight-alpha RGBA8 pixels (`<= MAX_THUMB_PX` on the long edge).
fn decode_cdp_screenshot_rgba(cache: &ImageCache, raw_json: &str) -> Option<(u32, u32, Vec<u8>)> {
    let v: serde_json::Value = serde_json::from_str(raw_json).ok()?;
    let b64 = v.get("data").and_then(|d| d.as_str())?;
    if b64.is_empty() || b64.len() > MAX_BASE64_BYTES {
        return None;
    }
    let encoded = lointain_core::cli::decode_base64(b64).ok()?;
    if encoded.is_empty() {
        return None;
    }
    let limits = ImageLimits::new()
        .with_max_side(MAX_THUMB_PX)
        .with_max_pixels(u64::from(MAX_THUMB_PX) * u64::from(MAX_THUMB_PX))
        .with_max_alloc(4 * 1024 * 1024)
        .with_max_source_side(4096)
        .with_max_source_pixels(4096 * 4096);
    let img = cache.load_scaled_with_limits(encoded, PREVIEW_W, 2.0, limits);
    img.wait().ok()?;
    let (w, h, rgba) = img.to_rgba()?;
    if w == 0 || h == 0 || rgba.len() != (w as usize) * (h as usize) * 4 {
        return None;
    }
    Some((w, h, rgba))
}

// ---- Geometry & Placement ---------------------------------------------------------------------

/// Computes `[left, top, width, height]` (window points) for the Snapshot 02 preview card anchored
/// beside the sidebar, respecting both left and right sidebar placement and clamping cleanly inside
/// compact windows (`720×480`) and very narrow windows.
pub fn card_rect(
    anchor: [f32; 4],
    sidebar_w: f32,
    on_right: bool,
    est_h: f32,
    win_w: f32,
    win_h: f32,
) -> [f32; 4] {
    let card_h = est_h.min((win_h - EDGE_PAD - BOTTOM_PAD).max(60.0));
    let avail = if on_right {
        (win_w - sidebar_w - SIDEBAR_GAP - EDGE_PAD).max(0.0)
    } else {
        (win_w - (sidebar_w + SIDEBAR_GAP) - EDGE_PAD).max(0.0)
    };
    if avail < 175.0 {
        let w = (win_w - 20.0).clamp(160.0, PREVIEW_W);
        let left = ((win_w - w) * 0.5).clamp(EDGE_PAD, (win_w - w - EDGE_PAD).max(EDGE_PAD));
        let above = anchor[1] - card_h - 4.0;
        let top = if above >= EDGE_PAD {
            above
        } else {
            (anchor[1] + anchor[3] + 4.0).clamp(EDGE_PAD, (win_h - card_h - BOTTOM_PAD).max(EDGE_PAD))
        };
        return [left, top, w, card_h];
    }
    let w = PREVIEW_W.min(avail);
    let raw_left = if on_right {
        win_w - sidebar_w - SIDEBAR_GAP - w
    } else {
        sidebar_w + SIDEBAR_GAP
    };
    let max_left = (win_w - w - EDGE_PAD).max(EDGE_PAD);
    let left = raw_left.clamp(EDGE_PAD, max_left);
    let max_top = (win_h - card_h - BOTTOM_PAD).max(EDGE_PAD);
    let top = (anchor[1] - 6.0).clamp(EDGE_PAD, max_top);
    [left, top, w, card_h]
}

fn estimate_card_height(tabs: &[TabId], has_shot: bool, is_split: bool, status_lines: usize) -> f32 {
    // Card has 6pt outer padding (12pt vertical).
    if is_split && has_shot {
        // Side-by-side twin previews (`TWIN_SHOT_H`) with paired captions directly beneath.
        let caption_h = 62.0 + if status_lines > 0 { 17.5 } else { 0.0 };
        12.0 + TWIN_SHOT_H + caption_h
    } else {
        // Heading block: 6pt top + 7pt bottom + ~18-36pt title + 1.5pt gap + 15.5pt domain (~52pt avg).
        let info_h = 12.0
            + tabs.len() as f32 * 52.0
            + tabs.len().saturating_sub(1) as f32 * 5.0
            + status_lines as f32 * 17.5;
        let shot_h = if has_shot { SHOT_H } else { 0.0 };
        info_h + shot_h
    }
}

// ---- Palette & View ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub bg: Color,
    pub border: Color,
    pub rim: Color,
    pub sep: Color,
    pub ink: Color,
    pub muted: Color,
    pub shot_bg: Color,
    pub shot_border: Color,
    pub shadow_far: (f32, f32, Color),
    pub shadow_near: Shadow,
}

/// Proposal 05 surface tokens harmonized with Air light and Private Night / dark themes.
pub fn palette(l: &Look, blur: bool) -> Palette {
    if l.dark {
        Palette {
            bg: if blur { color("#1E1B2A").alpha(0.96) } else { color("#1E1B2A") },
            border: if l.border_bar.0 > 0.0 { l.border_bar.1 } else { l.line },
            rim: l.ink.alpha(0.06),
            sep: l.line,
            ink: l.ink,
            muted: l.muted,
            shot_bg: l.page,
            shot_border: Color::WHITE.alpha(0.10),
            shadow_far: (8.0, 24.0, Color::BLACK.alpha(0.52)),
            shadow_near: Shadow {
                x: 0.0,
                y: 2.0,
                blur: 6.0,
                spread: 0.0,
                color: Color::BLACK.alpha(0.30),
                inset: false,
            },
        }
    } else {
        Palette {
            bg: if blur { color("#FCFDFF").alpha(0.97) } else { color("#FCFDFF") },
            border: Color::BLACK.alpha(0.086),
            rim: Color::WHITE.alpha(if blur { 0.65 } else { 0.45 }),
            sep: Color::BLACK.alpha(0.08),
            ink: color("#1A1B1D"),
            muted: color("#61636A"),
            shot_bg: Color::WHITE,
            shot_border: Color::BLACK.alpha(0.08),
            shadow_far: (6.0, 22.0, color("#142135").alpha(0.12)),
            shadow_near: Shadow {
                x: 0.0,
                y: 2.0,
                blur: 5.0,
                spread: 0.0,
                color: color("#142135").alpha(0.05),
                inset: false,
            },
        }
    }
}

/// Cached real thumbnail for `id` if it is an open ordinary tab and its cache entry matches its
/// current URL and navigation generation. Always `None` for private, closed, or native tabs.
pub(crate) fn cached_thumbnail<'a>(s: &'a State, id: TabId) -> Option<&'a Pixels> {
    if s.b.in_private() || s.b.is_private(id) || s.is_native_tab(id) || s.failed.contains(&id) {
        return None;
    }
    let t = s.b.tab(id)?;
    if !t.open || t.loading {
        return None;
    }
    let nav_gen = s.hover_preview.nav_gen(id);
    s.hover_preview.cache.peek(id, &t.url, nav_gen)
}

/// A sleeping tab's Snapshot is the page as it was last seen, not as it is: shown faded.
fn shot_opacity(asleep: bool) -> f32 {
    if asleep { 0.62 } else { 1.0 }
}

fn is_closed_kept(s: &State, id: TabId) -> bool {
    s.b.tab(id).is_some_and(|t| !t.open) && s.b.current().is_preserved(id)
}

fn subtitle_for(s: &State, id: TabId) -> String {
    let Some(t) = s.b.tab(id) else { return String::new() };
    address_of(s, &t.url)
}

fn kept_closed_cue(l: &Look, pal: Palette, idx: usize) -> El {
    row()
        .key(format!("hover-preview-kept-cue-{idx}"))
        .align_y(Align::Center)
        .gap(4.0)
        .shrink_by(0.0)
        .child(
            icon(&crate::icons::BOOKMARK_FILLED, 12.0)
                .key(format!("hover-preview-kept-icon-{idx}"))
                .color(pal.muted),
        )
        .child(
            text("Kept · Closed")
                .key(format!("hover-preview-kept-label-{idx}"))
                .font(rune::TextStyle { line_height: 14.0, ..l.font(11.0, 400.0) })
                .color(pal.muted)
                .shrink_by(0.0),
        )
}

/// Builds the Snapshot 02 preview card for `s.hover_preview` if visible, positioned inside
/// `(win_w, win_h)`. Shared identically by the live click-through overlay window and the headless
/// inline layer.
pub fn card_view(s: &State, cx: &mut Cx<State>, inline: bool) -> Option<El> {
    if !can_show_previews(s) {
        return None;
    }
    let target = s.hover_preview.visible_target()?;
    let tabs = target.tabs();
    if tabs.iter().any(|&id| s.b.tab(id).is_none()) {
        return None;
    }

    let l = look(s);
    let (win_w, win_h) = cx.window_size();
    let reduced_transparency = cx.system_reduced_transparency();
    let reduced_motion = cx.system_reduced_motion();
    let blur = s.theme.effects.bar_blur && !reduced_transparency;
    let pal = palette(&l, blur);
    let on_right = sidebar_on_right(s);

    let thumbs: Vec<Option<&Pixels>> = tabs.iter().map(|&id| cached_thumbnail(s, id)).collect();
    let is_split = target.is_split();
    let has_shot = !s.b.in_private()
        && if is_split {
            thumbs.iter().any(Option::is_some)
        } else {
            thumbs.first().and_then(|o| *o).is_some()
        };

    let peeking = !s.sidebar && s.peek.is_visible();
    let effective_sidebar_w = if peeking {
        s.theme.layout.sidebar_width + crate::sidebar_peek::SIDE_INSET
    } else {
        s.theme.layout.sidebar_width
    };
    let anchor = s
        .hover_preview
        .visible_anchor()
        .unwrap_or([
            if peeking { crate::sidebar_peek::SIDE_INSET + 10.0 } else { 10.0 },
            220.0,
            s.theme.layout.sidebar_width - 20.0,
            s.theme.layout.row_height,
        ]);
    // A sleeping tab is never woken for a preview: it shows what is still cached, and says so.
    let statuses: Vec<Option<String>> = tabs.iter().map(|&id| crate::sleep::status_line(s, id)).collect();
    let est_h = estimate_card_height(&tabs, has_shot, is_split, statuses.iter().flatten().count());
    let [left, top, card_w, _] = card_rect(
        anchor,
        effective_sidebar_w,
        on_right,
        est_h,
        win_w,
        win_h,
    );

    let mut content = col().w_full().px(6.0).py(6.0);
    if is_split && has_shot {
        // Proposal 05 split layout: pair each pane's preview directly above its own caption.
        let mut twins = row().key("hover-preview-twins").w_full().gap(6.0);
        for (idx, &id) in tabs.iter().enumerate() {
            let Some(t) = s.b.tab(id) else { continue };
            let failed = s.failed.contains(&id);
            let closed_kept = is_closed_kept(s, id);
            let pane_shot = if let Some(px) = thumbs[idx] {
                el().key(format!("hover-preview-shot-{idx}"))
                    .w_full()
                    .h(TWIN_SHOT_H)
                    .radius(8.0)
                    .clip_rounded(8.0)
                    .fill(pal.shot_bg)
                    .border(1.0, pal.shot_border)
                    .child(
                        el().w_full()
                            .h_full()
                            .pixels_fit(px, SurfaceFit::Fill)
                            .surface_anchor(Align::Center, Align::Start)
                            .opacity(shot_opacity(statuses[idx].is_some())),
                    )
            } else {
                let fallback = if failed {
                    row()
                        .size(20.0, 20.0)
                        .center()
                        .radius(5.0)
                        .fill(l.accent.alpha(0.2))
                        .child(text("!").font(l.font(12.0, 800.0)).color(l.accent))
                } else {
                    favicon(s, &l, id, 20.0).opacity(0.65)
                };
                row()
                    .key(format!("hover-preview-pane-empty-{idx}"))
                    .w_full()
                    .h(TWIN_SHOT_H)
                    .center()
                    .radius(8.0)
                    .fill(l.wash(0.04))
                    .border(1.0, pal.shot_border)
                    .child(fallback)
            };

            let mut caption = col()
                .key(format!("hover-preview-info-{idx}"))
                .w_full()
                .pt(8.0)
                .px(5.0)
                .pb(4.0)
                .min_w(0.0)
                .child(
                    text(t.label())
                        .key(format!("hover-preview-title-{idx}"))
                        .font(rune::TextStyle { line_height: 16.0, ..l.font(12.0, 550.0) })
                        .color(pal.ink)
                        .wrap()
                        .max_lines(2)
                        .min_w(0.0),
                )
                .child(
                    text(subtitle_for(s, id))
                        .key(format!("hover-preview-domain-{idx}"))
                        .font(rune::TextStyle { line_height: 15.5, ..l.font(11.5, 400.0) })
                        .color(pal.muted)
                        .truncate()
                        .mt(2.0)
                        .min_w(0.0),
                );
            if let Some(status) = &statuses[idx] {
                caption = caption.child(
                    text(status.clone())
                        .key(format!("hover-preview-status-{idx}"))
                        .font(rune::TextStyle { line_height: 15.0, ..l.font(11.0, 400.0) })
                        .color(pal.muted)
                        .truncate()
                        .mt(2.0)
                        .min_w(0.0),
                );
            }
            if closed_kept {
                caption = caption.child(kept_closed_cue(&l, pal, idx).mt(3.0));
            }

            let figure = col()
                .key(format!("hover-preview-pane-{idx}"))
                .grow(1.0)
                .min_w(0.0)
                .child(pane_shot)
                .child(caption);
            twins = twins.child(figure);
        }
        content = content.child(twins);
    } else {
        for (idx, &id) in tabs.iter().enumerate() {
            let Some(t) = s.b.tab(id) else { continue };
            let resting = !t.open;
            let failed = s.failed.contains(&id);
            let closed_kept = is_closed_kept(s, id);
            let mut fav = if failed {
                row()
                    .size(16.0, 16.0)
                    .center()
                    .radius(4.0)
                    .fill(l.accent.alpha(0.2))
                    .child(text("!").font(l.font(11.0, 800.0)).color(l.accent))
            } else {
                favicon(s, &l, id, 16.0)
            };
            let asleep = statuses[idx].is_some();
            if t.loading || resting || asleep {
                fav = fav.opacity(if t.loading && !resting && !asleep { 0.45 } else { 0.48 });
            }
            let mut info_text = col()
                .grow(1.0)
                .min_w(0.0)
                .child(
                    text(t.label())
                        .key(format!("hover-preview-title-{idx}"))
                        .font(rune::TextStyle { line_height: 18.0, ..l.font(13.0, 550.0) })
                        .color(pal.ink)
                        .wrap()
                        .max_lines(2)
                        .min_w(0.0),
                )
                .child(
                    text(subtitle_for(s, id))
                        .key(format!("hover-preview-domain-{idx}"))
                        .font(rune::TextStyle { line_height: 15.5, ..l.font(11.5, 400.0) })
                        .color(pal.muted)
                        .truncate()
                        .mt(1.5)
                        .min_w(0.0),
                );
            if let Some(status) = &statuses[idx] {
                info_text = info_text.child(
                    text(status.clone())
                        .key(format!("hover-preview-status-{idx}"))
                        .font(rune::TextStyle { line_height: 15.5, ..l.font(11.5, 400.0) })
                        .color(pal.muted)
                        .truncate()
                        .mt(2.0)
                        .min_w(0.0),
                );
            }
            if idx > 0 {
                content = content.child(el().w_full().h(1.0).my(2.0).fill(pal.sep));
            }
            let mut heading = row()
                .key(format!("hover-preview-info-{idx}"))
                .w_full()
                .pt(6.0)
                .pb(7.0)
                .px(8.0)
                .gap(10.0)
                .child(fav.mt(2.0).shrink_by(0.0))
                .child(info_text);
            if closed_kept {
                heading = heading.child(kept_closed_cue(&l, pal, idx).mt(2.0));
            }
            content = content.child(heading);
        }

        if has_shot && let Some(px) = thumbs[0] {
            content = content.child(
                el().key("hover-preview-shot")
                    .w_full()
                    .h(SHOT_H)
                    .radius(8.0)
                    .clip_rounded(8.0)
                    .fill(pal.shot_bg)
                    .border(1.0, pal.shot_border)
                    .child(
                        el().w_full()
                            .h_full()
                            .pixels_fit(px, SurfaceFit::Fill)
                            .surface_anchor(Align::Center, Align::Start)
                            .opacity(shot_opacity(statuses[0].is_some())),
                    ),
            );
        }
    }

    let r = 14.0_f32;
    let mut surface = col()
        .w_full()
        .radius(r)
        .clip_rounded(r)
        .fill(pal.bg)
        .border(1.0, pal.rim)
        .child(content);
    if blur && inline {
        surface = surface.backdrop_blur(18.0);
    }

    let mut card = col()
        .key("hover-preview")
        .role("tooltip")
        .label(
            tabs.iter()
                .filter_map(|&id| s.b.tab(id).map(|t| t.label()))
                .collect::<Vec<_>>()
                .join(" · "),
        )
        .inert()
        .w(card_w)
        .radius(r)
        .shade(Some(pal.shadow_far))
        .box_shadow(pal.shadow_near)
        .outline(1.0, 0.0, pal.border)
        .child(surface);

    let dur = s.theme.motion.bar;
    if dur > 0.0 && !reduced_motion {
        let dx = if on_right { 3.0 } else { -3.0 };
        let enter = Transition::offset(dx, 0.0).combined(Transition::opacity());
        card = card
            .transition(Transition::asymmetric(enter, Transition::opacity()))
            .transition_motion(Spring::new(0.12, 0.0), Spring::new(0.08, 0.0));
    } else {
        card = card.transition(Transition::none());
    }

    Some(card.absolute(left, top))
}

/// Inline hover preview layer for headless snapshots and tests (`s.bar_inline`).
pub fn inline_layer(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let card = card_view(s, cx, true)?;
    Some(el().key("hover-preview-layer").w_full().h_full().inert().child(card))
}

/// Click-through overlay window view (live app only): renders just the preview card over a
/// transparent canvas above native Chromium page windows without stealing focus or mouse events.
pub fn overlay_view(s: &State, cx: &mut Cx<State>) -> El {
    let mut root = el().w_full().h_full().inert();
    if s.hover_overlay_shown
        && let Some(card) = card_view(s, cx, false)
    {
        root = root.child(card);
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wcag_contrast(a: Color, b: Color) -> f32 {
        let la = a.luminance();
        let lb = b.luminance();
        let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    fn blend(fg: Color, bg: Color) -> Color {
        Color {
            r: fg.r * fg.a + bg.r * (1.0 - fg.a),
            g: fg.g * fg.a + bg.g * (1.0 - fg.a),
            b: fg.b * fg.a + bg.b * (1.0 - fg.a),
            a: 1.0,
        }
    }

    #[test]
    fn hover_preview_palettes_meet_wcag_aa_in_air_and_private_night() {
        let air = lointain_core::theme::Theme::default_theme();
        let night = crate::private::night(&air);
        for (name, theme, page_bg) in [
            ("air", &air, Color::WHITE),
            ("private-night", &night, color("#12101A")),
        ] {
            let l = Look::new(theme, theme.space_color(0));
            let p = palette(&l, true);
            let surf = blend(p.bg, page_bg);
            assert!(wcag_contrast(p.ink, surf) >= 7.0, "{name}: title ink contrast < 7.0");
            assert!(wcag_contrast(p.muted, surf) >= 4.5, "{name}: domain muted contrast < 4.5");
        }
    }

    #[test]
    fn card_rect_anchors_both_sidebar_sides_and_clamps_compact_and_narrow() {
        // Left sidebar (252pt) on 1280×1024: opens at x = 258, width 306, top = anchor_y - 6.
        let r = card_rect([10.0, 260.0, 232.0, 34.0], 252.0, false, 214.0, 1280.0, 1024.0);
        assert_eq!(r, [258.0, 254.0, PREVIEW_W, 214.0]);

        // Right sidebar (252pt) on 1280×1024: opens to the left of sidebar at x = 1280 - 252 - 6 - 306 = 716.
        let rr = card_rect([1038.0, 260.0, 232.0, 34.0], 252.0, true, 214.0, 1280.0, 1024.0);
        assert_eq!(rr, [716.0, 254.0, PREVIEW_W, 214.0]);

        // Compact 720×480 bottom tab: clamps cleanly inside [9 .. 480 - 10].
        let sm = card_rect([10.0, 420.0, 232.0, 34.0], 252.0, false, 214.0, 720.0, 480.0);
        assert!(sm[0] >= EDGE_PAD);
        assert!(sm[0] + sm[2] <= 720.0 - EDGE_PAD + 0.01);
        assert!(sm[1] >= EDGE_PAD);
        assert!(sm[1] + sm[3] <= 480.0 - BOTTOM_PAD + 0.01);

        // Right sidebar on compact 720×480: stays inside left edge and clear of right sidebar.
        let sm_r = card_rect([478.0, 420.0, 232.0, 34.0], 252.0, true, 214.0, 720.0, 480.0);
        assert!(sm_r[0] >= EDGE_PAD);
        assert!(sm_r[0] + sm_r[2] <= 720.0 - 252.0 - SIDEBAR_GAP + 0.01);
        assert!(sm_r[1] + sm_r[3] <= 480.0 - BOTTOM_PAD + 0.01);

        // Ultra-narrow fallback (< 175pt beside sidebar): spans window width and stays inside bounds.
        let narrow = card_rect([10.0, 300.0, 232.0, 34.0], 252.0, false, 214.0, 400.0, 480.0);
        assert!(narrow[0] >= EDGE_PAD);
        assert!(narrow[0] + narrow[2] <= 400.0 - EDGE_PAD + 0.01);
        assert!(narrow[1] >= EDGE_PAD);
        assert!(narrow[1] + narrow[3] <= 480.0 - BOTTOM_PAD + 0.01);
    }

    #[test]
    fn thumbnail_cache_enforces_entry_and_byte_lru_bounds() {
        let mut cache = ThumbnailCache::with_limits(2, 100);
        let px = || Pixels::from_rgba(2, 2, vec![255; 16]);

        cache.insert(TabId(1), "https://a.example".into(), 0, px(), 40);
        cache.insert(TabId(2), "https://b.example".into(), 0, px(), 40);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.total_bytes(), 80);

        // Touch tab 1 so tab 2 becomes least-recently-used.
        assert!(cache.touch(TabId(1), "https://a.example", 0));

        // Inserting tab 3 evicts tab 2 (entry cap 2).
        cache.insert(TabId(3), "https://c.example".into(), 0, px(), 40);
        assert_eq!(cache.len(), 2);
        assert!(cache.peek(TabId(1), "https://a.example", 0).is_some());
        assert!(cache.peek(TabId(2), "https://b.example", 0).is_none());
        assert!(cache.peek(TabId(3), "https://c.example", 0).is_some());

        // Inserting a 70-byte entry evicts until total_bytes <= 100.
        cache.insert(TabId(4), "https://d.example".into(), 0, px(), 70);
        assert!(cache.total_bytes() <= 100);
        assert!(cache.peek(TabId(4), "https://d.example", 0).is_some());

        // Mismatched URL or nav_gen is rejected.
        assert!(cache.peek(TabId(4), "https://d.example/other", 0).is_none());
        assert!(cache.peek(TabId(4), "https://d.example", 1).is_none());
    }
}
