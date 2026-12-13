//! First-run Welcome & Setup flow (`lointain` onboarding).
//!
//! 3-step Air Refined native Rune onboarding matching the approved design:
//! 1. Welcome — interactive Command bar, Sidebar, and Split view demonstrations
//! 2. Make it yours — real search engine, 7 Personal Space swatches (neutral Grey default),
//!    and optional real browser bookmarks/history import
//! 3. Ready to browse — live setup summary and explicit native macOS default-browser action
//!
//! Layout invariants:
//! - Fixed footer with zero button movement across all three steps (both desktop & 720×480).
//! - Persistent photographic Alps panel (`crates/app/assets/start/alps.jpg`) with subtle
//!   one-shot 320–400ms reveal + parallax motion, full reduced-motion support, and zero idle redraws.
//! - Zero simulated successes for browser import or macOS default browser changes.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex, Once, OnceLock};
use std::time::Duration;

use lointain_core::SpaceColor;
use lointain_core::config_edit::SEARCH_PRESETS;
use lointain_core::import::{BrowserKind, ImportBundle, ImportSummary, apply_import};
use lointain_core::theme::DEFAULT_SPACE_HUE;
use rune::{
    Color, Cursor, El, Icon, ImageCache, Key, KeyEvent, Pixels, ScrollSpec, SurfaceFit, Transition, Tx, col, el, icon,
    row, spacer, text,
};

use crate::appearance::{SWATCH_ORDER, SWATCHES};
use crate::default_browser::{self, DefaultBrowserStatus};
use crate::icons;
use crate::look::{Look, color, mix_oklab};
use crate::migrate::{self, DetectedBrowser};
use crate::state::State;

// ---- Bundled onboarding photography & emblem ----------------------------------------------------

const ALPS_JPG: &[u8] = include_bytes!("../assets/start/alps.jpg");
const PREVIEW_COMMAND_JPG: &[u8] = include_bytes!("../assets/welcome/Command.jpg");
const PREVIEW_ACTIVE_JPG: &[u8] = include_bytes!("../assets/welcome/Active.jpg");
const PREVIEW_SPLIT_JPG: &[u8] = include_bytes!("../assets/welcome/Split.jpg");
const PREVIEW_PERSONAL_JPG: &[u8] = include_bytes!("../assets/welcome/Personal.jpg");
const BEACON_PNG: &[u8] = include_bytes!("../assets/welcome/beacon.png");

/// CSS `filter: saturate(0.68)` on the Alps backdrop in the approved prototype.
const ALPS_SATURATION: f32 = 0.68;
/// Top-edge alpha of `mask-image: linear-gradient(#0005, #000 73%)` (0x55 / 0xFF).
const ALPS_TOP_MASK_ALPHA: f32 = 85.0 / 255.0;
/// Vertical ramp height where the Alps top mask reaches 100% opacity (`73%`).
const ALPS_MASK_SOLID_STOP: f32 = 0.73;

// Local onboarding UI stroke glyphs matching the approved prototype.
static CHEVRON_DOWN: Icon = Icon::svg(
    "welcome-chevron-down",
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6.5 9.5L12 15l5.5-5.5"/></svg>"##,
);
static ARROW_LEFT: Icon = Icon::svg(
    "welcome-arrow-left",
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M19 12H5.5M10.5 7L5.5 12l5 5"/></svg>"##,
);
static ARROW_RIGHT: Icon = Icon::svg(
    "welcome-arrow-right",
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h13.5M13.5 7l5 5-5 5"/></svg>"##,
);

/// Display order for import browser choices matching `design.html`.
const IMPORT_BROWSER_ORDER: [BrowserKind; 5] = [
    BrowserKind::Chrome,
    BrowserKind::Safari,
    BrowserKind::Arc,
    BrowserKind::Brave,
    BrowserKind::Firefox,
];

// ---- Steps, interactive demo views & one-shot motion --------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Welcome,
    MakeItYours,
    Ready,
}

impl Step {
    pub const ALL: [Step; 3] = [Step::Welcome, Step::MakeItYours, Step::Ready];

    pub fn index(self) -> usize {
        match self {
            Step::Welcome => 0,
            Step::MakeItYours => 1,
            Step::Ready => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Step::Welcome => "Welcome",
            Step::MakeItYours => "Make it yours",
            Step::Ready => "Start browsing",
        }
    }

    pub fn next(self) -> Option<Step> {
        match self {
            Step::Welcome => Some(Step::MakeItYours),
            Step::MakeItYours => Some(Step::Ready),
            Step::Ready => None,
        }
    }

    pub fn prev(self) -> Option<Step> {
        match self {
            Step::Welcome => None,
            Step::MakeItYours => Some(Step::Welcome),
            Step::Ready => Some(Step::MakeItYours),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DemoView {
    #[default]
    Command,
    Sidebar,
    Split,
}

impl DemoView {
    pub const ALL: [DemoView; 3] = [DemoView::Command, DemoView::Sidebar, DemoView::Split];

    pub fn id(self) -> &'static str {
        match self {
            DemoView::Command => "command",
            DemoView::Sidebar => "sidebar",
            DemoView::Split => "split",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            DemoView::Command => "Search or run a command",
            DemoView::Sidebar => "Keep tabs in the sidebar",
            DemoView::Split => "Read two pages side by side",
        }
    }

    pub fn tip(self, bar_hint: &str) -> String {
        match self {
            DemoView::Command => {
                let key = if bar_hint.is_empty() { "⌘T" } else { bar_hint };
                format!("Press {key} to search, open a tab or find a command.")
            }
            DemoView::Sidebar => "Pin a tab to keep it at the top of your sidebar.".into(),
            DemoView::Split => "Drag a tab to the edge of a page to split the view.".into(),
        }
    }

    fn cycle(self, delta: isize) -> Self {
        let idx = match self {
            DemoView::Command => 0isize,
            DemoView::Sidebar => 1,
            DemoView::Split => 2,
        };
        let next = (idx + delta).rem_euclid(3);
        Self::ALL[next as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevealKind {
    Command,
    Sidebar,
    Split,
    StepCard,
}

impl RevealKind {
    /// Duration of the preview reveal in seconds (320–380ms, paired with 400ms Alps parallax).
    pub fn duration_secs(self) -> f64 {
        match self {
            RevealKind::Command => 0.36,
            RevealKind::Sidebar => 0.32,
            RevealKind::Split => 0.38,
            RevealKind::StepCard => 0.36,
        }
    }
}

/// Duration of the subtle Alps backdrop parallax settling alongside every reveal (`400ms`).
pub const PARALLAX_SECS: f64 = 0.40;
/// Duration of the sidebar colour wash transition (`320ms`).
pub const WASH_SECS: f64 = 0.32;

/// One-shot reveal animation driven by Rune's frame clock; clears itself to `None` when settled.
#[derive(Clone, Copy, Debug)]
pub struct RevealMotion {
    pub kind: RevealKind,
    /// Start timestamp (`f64::NAN` until stamped on the first `poll` frame).
    pub start: f64,
    /// Elapsed seconds since `start` (`0.0..=PARALLAX_SECS`).
    pub elapsed: f64,
}

/// One-shot OKLab colour transition for the preview sidebar wash (`320ms`).
#[derive(Clone, Copy, Debug)]
pub struct WashMotion {
    pub from: Color,
    pub to: Color,
    pub start: f64,
    pub progress: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropdown {
    Search,
    Source,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportState {
    Idle,
    Running,
    Done { summary: ImportSummary, bookmarks_only: bool },
    Failed(String),
}

enum BgMessage {
    Detected(Vec<DetectedBrowser>),
    Imported { kind: BrowserKind, bookmarks_only: bool, result: Result<ImportBundle, String> },
    DefaultBrowser(DefaultBrowserStatus, Option<(String, bool)>),
}

pub struct WelcomeState {
    pub open: bool,
    pub step: Step,
    pub demo: DemoView,
    pub open_dropdown: Option<Dropdown>,
    pub dropdown_sel: usize,
    pub selected_source: BrowserKind,
    pub source_picked_by_user: bool,
    pub browsers: Vec<DetectedBrowser>,
    pub scanned_browsers: bool,
    pub import_state: HashMap<BrowserKind, ImportState>,
    pub last_imported: Option<BrowserKind>,
    pub default_browser: DefaultBrowserStatus,
    pub checked_default_browser: bool,
    pub default_busy: bool,
    pub default_feedback: Option<(String, bool)>,
    pub reveal: Option<RevealMotion>,
    pub wash_anim: Option<WashMotion>,
    pub reduced_motion: AtomicBool,
    bg_jobs: Vec<Receiver<BgMessage>>,
}

impl Default for WelcomeState {
    fn default() -> Self {
        Self {
            open: false,
            step: Step::Welcome,
            demo: DemoView::Command,
            open_dropdown: None,
            dropdown_sel: 0,
            selected_source: BrowserKind::Chrome,
            source_picked_by_user: false,
            browsers: vec![],
            scanned_browsers: false,
            import_state: HashMap::new(),
            last_imported: None,
            default_browser: DefaultBrowserStatus::Checking,
            checked_default_browser: false,
            default_busy: false,
            default_feedback: None,
            reveal: None,
            wash_anim: None,
            reduced_motion: AtomicBool::new(false),
            bg_jobs: Vec::new(),
        }
    }
}

impl WelcomeState {
    fn add_job(&mut self) -> mpsc::Sender<BgMessage> {
        let (tx, rx) = mpsc::channel();
        self.bg_jobs.push(rx);
        tx
    }

    pub fn is_reduced_motion(&self) -> bool {
        self.reduced_motion.load(Ordering::Relaxed)
    }

    /// Triggers a one-shot 320–400ms reveal + parallax motion unless reduced motion is active.
    pub fn trigger_reveal(&mut self, kind: RevealKind) {
        if self.is_reduced_motion() {
            self.reveal = None;
            return;
        }
        self.reveal = Some(RevealMotion { kind, start: f64::NAN, elapsed: 0.0 });
    }

    /// Triggers a one-shot 320ms sidebar wash colour transition unless reduced motion is active.
    pub fn trigger_wash(&mut self, from: Color, to: Color) {
        if self.is_reduced_motion() || from == to {
            self.wash_anim = None;
            return;
        }
        self.wash_anim = Some(WashMotion { from, to, start: f64::NAN, progress: 0.0 });
    }

    /// Populates realistic macOS detection states for headless snapshots without touching disk/net.
    pub fn seed_demo(&mut self, step: Step) {
        self.open = true;
        self.step = step;
        self.demo = DemoView::Command;
        self.open_dropdown = None;
        self.selected_source = BrowserKind::Chrome;
        self.scanned_browsers = true;
        self.browsers = vec![
            DetectedBrowser {
                kind: BrowserKind::Chrome,
                installed: true,
                profile_path: None,
                needs_permission: false,
                note: "Bookmarks and history ready".into(),
            },
            DetectedBrowser {
                kind: BrowserKind::Safari,
                installed: true,
                profile_path: None,
                needs_permission: true,
                note: "Choose a bookmarks file".into(),
            },
            DetectedBrowser {
                kind: BrowserKind::Arc,
                installed: true,
                profile_path: None,
                needs_permission: false,
                note: "Bookmarks and history ready".into(),
            },
            DetectedBrowser {
                kind: BrowserKind::Brave,
                installed: false,
                profile_path: None,
                needs_permission: false,
                note: "Not found on this Mac".into(),
            },
            DetectedBrowser {
                kind: BrowserKind::Firefox,
                installed: false,
                profile_path: None,
                needs_permission: false,
                note: "Not found on this Mac".into(),
            },
        ];
        self.checked_default_browser = true;
        self.default_browser = DefaultBrowserStatus::Other { current_name: Some("Safari".into()) };
        self.default_busy = false;
        self.default_feedback = None;
        self.reveal = None;
        self.wash_anim = None;
    }

    fn detected(&self, kind: BrowserKind) -> Option<&DetectedBrowser> {
        self.browsers.iter().find(|b| b.kind == kind)
    }

    fn current_reveal_progress(&self) -> (f32, f32) {
        if self.is_reduced_motion() {
            return (1.0, 1.0);
        }
        match self.reveal {
            Some(r) => {
                let dur = r.kind.duration_secs().max(0.01);
                let t_scene = (r.elapsed / dur).clamp(0.0, 1.0) as f32;
                let t_alps = (r.elapsed / PARALLAX_SECS).clamp(0.0, 1.0) as f32;
                (ease_onboarding(t_scene), ease_onboarding(t_alps))
            }
            None => (1.0, 1.0),
        }
    }
}

/// Evaluates CSS `cubic-bezier(0.22, 0.72, 0.25, 1.0)` matching `design.html`.
pub fn ease_onboarding(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    // Solve B_x(u) = x with Newton-Raphson (5 iterations gives < 1e-6 accuracy on this monotonic curve).
    let (p1x, p1y, p2x, p2y) = (0.22f32, 0.72f32, 0.25f32, 1.0f32);
    let mut u = x;
    for _ in 0..6 {
        let inv = 1.0 - u;
        let bx = 3.0 * inv * inv * u * p1x + 3.0 * inv * u * u * p2x + u * u * u;
        let dbx = 3.0 * inv * inv * p1x + 6.0 * inv * u * (p2x - p1x) + 3.0 * u * u * (1.0 - p2x);
        if dbx.abs() < 1e-6 {
            break;
        }
        u = (u - (bx - x) / dbx).clamp(0.0, 1.0);
    }
    let inv = 1.0 - u;
    (3.0 * inv * inv * u * p1y + 3.0 * inv * u * u * p2y + u * u * u).clamp(0.0, 1.0)
}

// ---- Lazy off-thread image asset loader (zero startup cost, deterministic in headless) ----------

#[derive(Clone, Copy)]
enum AssetTransform {
    None,
    WelcomeAlps,
}

struct ImageLoader {
    bytes: &'static [u8],
    transform: AssetTransform,
    name: &'static str,
    pixels: Pixels,
    ready: Arc<(Mutex<bool>, Condvar)>,
    started: Once,
    triggered: AtomicBool,
}

impl ImageLoader {
    fn new(name: &'static str, bytes: &'static [u8], transform: AssetTransform) -> Self {
        Self {
            bytes,
            transform,
            name,
            pixels: Pixels::new(),
            ready: Arc::new((Mutex::new(false), Condvar::new())),
            started: Once::new(),
            triggered: AtomicBool::new(false),
        }
    }

    fn ensure_started(&self) {
        self.started.call_once(|| {
            self.triggered.store(true, Ordering::Release);
            let target = self.pixels.clone();
            let ready = Arc::clone(&self.ready);
            let bytes = self.bytes;
            let transform = self.transform;
            let spawned = std::thread::Builder::new()
                .name(format!("lointain-welcome-{}", self.name))
                .spawn(move || prepare_asset_into(bytes, transform, target, ready));
            if spawned.is_err() {
                mark_ready(&self.ready);
            }
        });
    }

    fn wait_ready(&self) {
        let (lock, cv) = &*self.ready;
        let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
        while !*done {
            done = cv.wait(done).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn pixels(&self) -> &Pixels {
        self.ensure_started();
        if rune::tooling::headless_run().is_some() {
            self.wait_ready();
        }
        &self.pixels
    }
}

fn mark_ready(ready: &(Mutex<bool>, Condvar)) {
    let mut done = ready.0.lock().unwrap_or_else(|e| e.into_inner());
    if !*done {
        *done = true;
        ready.1.notify_all();
    }
}

struct ReadyGuard(Arc<(Mutex<bool>, Condvar)>);

impl Drop for ReadyGuard {
    fn drop(&mut self) {
        mark_ready(&self.0);
    }
}

/// Applies the approved Alps backdrop filter: `saturate(0.68)` plus the vertical top fade mask
/// `linear-gradient(#0005, #000 73%)` in straight-alpha RGBA8 space.
pub fn apply_alps_backdrop_filter(rgba: &mut [u8], width: u32, height: u32) {
    crate::start::apply_saturation(rgba, ALPS_SATURATION);
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 {
        return;
    }
    let denom = (h.saturating_sub(1)).max(1) as f32;
    for y in 0..h {
        let y_frac = if h > 1 { y as f32 / denom } else { 1.0 };
        let t = (y_frac / ALPS_MASK_SOLID_STOP).clamp(0.0, 1.0);
        let mask = ALPS_TOP_MASK_ALPHA + (1.0 - ALPS_TOP_MASK_ALPHA) * t;
        let row_start = y * w * 4;
        let row_end = (row_start + w * 4).min(rgba.len());
        for px in rgba[row_start..row_end].chunks_exact_mut(4) {
            px[3] = (f32::from(px[3]) * mask).round().clamp(0.0, 255.0) as u8;
        }
    }
}

fn prepare_asset_into(
    bytes: &'static [u8],
    transform: AssetTransform,
    target: Pixels,
    ready: Arc<(Mutex<bool>, Condvar)>,
) {
    let mut guard = Some(ReadyGuard(Arc::clone(&ready)));
    let decode_cache = ImageCache::new(Arc::new(|| {}));
    let raw = decode_cache.load(bytes);
    if raw.wait().is_err() {
        return;
    }
    let Some((w, h, mut rgba)) = raw.to_rgba() else {
        return;
    };
    if matches!(transform, AssetTransform::WelcomeAlps) {
        apply_alps_backdrop_filter(&mut rgba, w, h);
    }
    let mip_guard = guard.take().expect("ready guard held");
    let mip_cache = ImageCache::new(Arc::new(move || mark_ready(&mip_guard.0)));
    if mip_cache.try_rgba_into(&target, w, h, rgba).is_err() {
        mark_ready(&ready);
    }
}

fn asset_alps() -> &'static Pixels {
    static CELL: OnceLock<ImageLoader> = OnceLock::new();
    CELL.get_or_init(|| ImageLoader::new("alps", ALPS_JPG, AssetTransform::WelcomeAlps)).pixels()
}

fn asset_command() -> &'static Pixels {
    static CELL: OnceLock<ImageLoader> = OnceLock::new();
    CELL.get_or_init(|| ImageLoader::new("command", PREVIEW_COMMAND_JPG, AssetTransform::None)).pixels()
}

fn asset_active() -> &'static Pixels {
    static CELL: OnceLock<ImageLoader> = OnceLock::new();
    CELL.get_or_init(|| ImageLoader::new("active", PREVIEW_ACTIVE_JPG, AssetTransform::None)).pixels()
}

fn asset_split() -> &'static Pixels {
    static CELL: OnceLock<ImageLoader> = OnceLock::new();
    CELL.get_or_init(|| ImageLoader::new("split", PREVIEW_SPLIT_JPG, AssetTransform::None)).pixels()
}

fn asset_personal() -> &'static Pixels {
    static CELL: OnceLock<ImageLoader> = OnceLock::new();
    CELL.get_or_init(|| ImageLoader::new("personal", PREVIEW_PERSONAL_JPG, AssetTransform::None)).pixels()
}

fn asset_beacon() -> &'static Pixels {
    static CELL: OnceLock<ImageLoader> = OnceLock::new();
    CELL.get_or_init(|| ImageLoader::new("beacon", BEACON_PNG, AssetTransform::None)).pixels()
}

/// Ensures all onboarding assets finish decoding (used in deterministic tests).
#[cfg(test)]
pub(crate) fn wait_assets_ready() {
    let _ = (asset_alps(), asset_command(), asset_active(), asset_split(), asset_personal(), asset_beacon());
}

// ---- State transitions & background polling -----------------------------------------------------

/// The Space configured by "Personal Space" in onboarding: the first space (Personal on first run),
/// falling back to the active space if somehow absent.
pub(crate) fn personal_space_id(s: &State) -> lointain_core::SpaceId {
    s.b.spaces
        .iter()
        .find(|sp| sp.name.eq_ignore_ascii_case("Personal"))
        .or_else(|| s.b.spaces.first())
        .map(|sp| sp.id)
        .unwrap_or(s.b.active_space)
}

/// Current display name and hex colour of Personal Space.
fn personal_space_colour_info(s: &State) -> (String, String, bool) {
    let id = personal_space_id(s);
    if let Some(sp) = s.b.space(id) {
        if let Some(hex) = &sp.color {
            return (hex.clone(), hex.clone(), false);
        }
        let idx = sp.hue % SWATCHES.len();
        let is_neutral_grey = idx == DEFAULT_SPACE_HUE;
        return (SWATCHES[idx].to_string(), s.theme.space_color(idx).to_string(), is_neutral_grey);
    }
    (SWATCHES[DEFAULT_SPACE_HUE].to_string(), s.theme.space_color(DEFAULT_SPACE_HUE).to_string(), true)
}

/// Target preview sidebar wash colour (`transparent` for neutral Grey default, soft tint otherwise).
fn sidebar_wash_target(s: &State) -> Color {
    let (_, hex, is_grey) = personal_space_colour_info(s);
    if is_grey {
        Color::TRANSPARENT
    } else {
        // Visually matches `mix-blend-mode: multiply` with `#{hex}66` over `#F3F3F2`.
        color(&hex).alpha(0.36)
    }
}

impl State {
    /// Opens the welcome & setup flow at Step 1 (Welcome).
    pub fn open_welcome(&mut self) {
        self.peek.hide_now();
        self.close_appearance();
        self.welcome.open = true;
        self.welcome.step = Step::Welcome;
        self.welcome.demo = DemoView::Command;
        self.welcome.open_dropdown = None;
        self.welcome.trigger_reveal(RevealKind::Command);
        self.engine.send(lointain_engine::Command::ClosePopover);
        self.engine.send(lointain_engine::Command::FocusUi);
    }

    /// Closes the welcome flow, persists `.welcome-done`, and returns to the browser.
    pub fn finish_welcome(&mut self) {
        self.welcome.open = false;
        self.welcome.open_dropdown = None;
        self.welcome.reveal = None;
        self.welcome.wash_anim = None;
        // A requested import can outlive setup. Keep its receiver until the
        // worker delivers the bundle, even when the user starts browsing.
        if !self.welcome.import_state.values().any(|s| matches!(s, ImportState::Running)) {
            self.welcome.bg_jobs.clear();
        }
        if self.dir.as_os_str() != "/nonexistent" {
            let marker = self.dir.join(".welcome-done");
            std::thread::spawn(move || {
                let _ = std::fs::write(marker, "1\n");
            });
        }
        self.shown = None;
        self.notify("You're all set. Press ⌘T anytime to go anywhere.");
    }
}

/// Polls any in-flight background job and steps active one-shot reveal/wash animations.
/// Costs a single branch and asks for zero redraws/wakes when idle.
pub fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    if !s.welcome.open && s.welcome.bg_jobs.is_empty() {
        return false;
    }

    let mut changed = false;

    // 1. Step one-shot reveal + Alps parallax motion (320–400ms, never loops).
    if s.welcome.open {
        if s.welcome.is_reduced_motion() {
            if s.welcome.reveal.take().is_some() {
                changed = true;
            }
            if s.welcome.wash_anim.take().is_some() {
                changed = true;
            }
        } else {
            if let Some(mut anim) = s.welcome.reveal {
                if anim.start.is_nan() {
                    anim.start = clock;
                }
                anim.elapsed = (clock - anim.start).max(0.0);
                let total = anim.kind.duration_secs().max(PARALLAX_SECS);
                if anim.elapsed >= total {
                    s.welcome.reveal = None;
                } else {
                    s.welcome.reveal = Some(anim);
                    tx.wake_after(Duration::ZERO);
                }
                changed = true;
            }
            if let Some(mut wash) = s.welcome.wash_anim {
                if wash.start.is_nan() {
                    wash.start = clock;
                }
                let t = ((clock - wash.start).max(0.0) / WASH_SECS).clamp(0.0, 1.0) as f32;
                wash.progress = ease_onboarding(t);
                if t >= 1.0 {
                    s.welcome.wash_anim = None;
                } else {
                    s.welcome.wash_anim = Some(wash);
                    tx.wake_after(Duration::ZERO);
                }
                changed = true;
            }
        }
    }

    // 2. Drain any active off-thread jobs (browser detection, import, default-browser check/prompt).
    if !s.welcome.bg_jobs.is_empty() {
        let mut msgs = Vec::new();
        s.welcome.bg_jobs.retain(|rx| {
            let mut keep = true;
            loop {
                match rx.try_recv() {
                    Ok(m) => msgs.push(m),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        keep = false;
                        break;
                    }
                }
            }
            keep
        });
        if !s.welcome.bg_jobs.is_empty() {
            tx.wake_after(Duration::from_millis(120));
        }
        for msg in msgs {
            changed = true;
            apply_bg_message(s, msg);
        }
    }

    changed
}

fn apply_bg_message(s: &mut State, msg: BgMessage) {
    match msg {
        BgMessage::Detected(list) => {
            s.welcome.browsers = list;
            s.welcome.scanned_browsers = true;
            if !s.welcome.source_picked_by_user {
                if let Some(first) = IMPORT_BROWSER_ORDER
                    .iter()
                    .copied()
                    .find(|k| s.welcome.browsers.iter().any(|b| b.kind == *k && b.installed))
                {
                    s.welcome.selected_source = first;
                }
            }
        }
        BgMessage::Imported { kind, bookmarks_only, result } => match result {
            Ok(bundle) => {
                let now = lointain_core::session::unix_now_secs();
                s.tick = s.tick.max(now);
                let space = personal_space_id(s);
                let summary = apply_import(&mut s.b, space, &mut s.history, &bundle, 4, 2000, now);
                s.dirty = true;
                s.welcome.last_imported = Some(kind);
                s.welcome.import_state.insert(kind, ImportState::Done { summary, bookmarks_only });
            }
            Err(err) => {
                s.welcome.import_state.insert(kind, ImportState::Failed(err));
            }
        },
        BgMessage::DefaultBrowser(status, feedback) => {
            s.welcome.default_busy = false;
            s.welcome.default_browser = status;
            s.welcome.checked_default_browser = true;
            if feedback.is_some() {
                s.welcome.default_feedback = feedback;
            }
        }
    }
}

fn commit_motion(s: &State, tx: &mut Tx) {
    if s.welcome.is_reduced_motion() {
        tx.instant();
    } else {
        tx.animated();
    }
}

fn go_step(s: &mut State, step: Step, tx: &mut Tx) {
    let prev = s.welcome.step;
    s.welcome.step = step;
    s.welcome.open_dropdown = None;
    if step == Step::MakeItYours && !s.welcome.scanned_browsers && s.dir.as_os_str() != "/nonexistent" {
        start_browser_scan(s);
    }
    if step == Step::Ready && !s.welcome.checked_default_browser && s.dir.as_os_str() != "/nonexistent" {
        start_default_browser_check(s);
    }
    if prev != step {
        let kind = match step {
            Step::Welcome => reveal_for_demo(s.welcome.demo),
            Step::MakeItYours | Step::Ready => RevealKind::StepCard,
        };
        s.welcome.trigger_reveal(kind);
    }
    commit_motion(s, tx);
}

fn reveal_for_demo(demo: DemoView) -> RevealKind {
    match demo {
        DemoView::Command => RevealKind::Command,
        DemoView::Sidebar => RevealKind::Sidebar,
        DemoView::Split => RevealKind::Split,
    }
}

fn select_demo(s: &mut State, demo: DemoView, tx: &mut Tx) {
    s.welcome.demo = demo;
    s.welcome.trigger_reveal(reveal_for_demo(demo));
    commit_motion(s, tx);
}

fn start_browser_scan(s: &mut State) {
    let sender = s.welcome.add_job();
    std::thread::spawn(move || {
        let found = migrate::detect_browsers();
        let _ = sender.send(BgMessage::Detected(found));
    });
}

fn start_import(s: &mut State, kind: BrowserKind) {
    if matches!(s.welcome.import_state.get(&kind), Some(ImportState::Running)) {
        return;
    }
    // Never simulate a successful import in headless/preview mode or without a real profile.
    if s.dir.as_os_str() == "/nonexistent" {
        s.welcome.import_state.insert(
            kind,
            ImportState::Failed("Import isn't available in preview mode.".into()),
        );
        return;
    }
    let Some(det) = s.welcome.detected(kind).cloned() else {
        s.welcome.import_state.insert(
            kind,
            ImportState::Failed(if s.welcome.scanned_browsers {
                format!("{} wasn't found on this Mac.", kind.short())
            } else {
                "Still checking installed browsers…".into()
            }),
        );
        return;
    };
    if !det.installed {
        s.welcome.import_state.insert(
            kind,
            ImportState::Failed(format!("{} wasn't found on this Mac.", kind.short())),
        );
        return;
    }
    s.welcome.import_state.insert(kind, ImportState::Running);
    let sender = s.welcome.add_job();
    std::thread::spawn(move || {
        let (bookmarks_only, result) = if det.needs_permission {
            match migrate::pick_bookmarks_file() {
                Ok(Some(bundle)) => (true, Ok(bundle)),
                Ok(None) => (true, Err("Import cancelled.".into())),
                Err(e) => (true, Err(e)),
            }
        } else if let Some(profile) = det.profile_path {
            (false, migrate::import_browser(kind, &profile))
        } else {
            (false, Err(format!("No {} profile found on this Mac.", kind.short())))
        };
        let _ = sender.send(BgMessage::Imported { kind, bookmarks_only, result });
    });
}

fn start_default_browser_check(s: &mut State) {
    s.welcome.default_browser = DefaultBrowserStatus::Checking;
    let sender = s.welcome.add_job();
    std::thread::spawn(move || {
        let status = default_browser::check_status();
        let _ = sender.send(BgMessage::DefaultBrowser(status, None));
    });
}

fn request_default_browser(s: &mut State) {
    if s.welcome.default_busy {
        return;
    }
    // Never simulate becoming default and never touch real macOS settings in headless/preview mode.
    if s.dir.as_os_str() == "/nonexistent" {
        s.welcome.default_feedback = Some((
            "Preview only — your Mac's default browser is unchanged.".into(),
            false,
        ));
        return;
    }
    s.welcome.default_busy = true;
    s.welcome.default_feedback = Some(("Asking macOS to set Lointain as default…".into(), false));
    let sender = s.welcome.add_job();
    std::thread::spawn(move || {
        let msg = match default_browser::request_default() {
            Ok(DefaultBrowserStatus::IsDefault) => BgMessage::DefaultBrowser(
                DefaultBrowserStatus::IsDefault,
                Some(("Lointain is now your default browser.".into(), false)),
            ),
            Ok(DefaultBrowserStatus::NotBundled) => BgMessage::DefaultBrowser(
                DefaultBrowserStatus::NotBundled,
                Some((
                    "Open Lointain.app to set it as default, or choose it in System Settings → Desktop & Dock.".into(),
                    false,
                )),
            ),
            Ok(other) => BgMessage::DefaultBrowser(
                other,
                Some(("Confirm the macOS prompt to finish switching your default browser.".into(), false)),
            ),
            Err(e) => BgMessage::DefaultBrowser(default_browser::check_status(), Some((e, true))),
        };
        let _ = sender.send(msg);
    });
}

// ---- Keyboard handling --------------------------------------------------------------------------

/// Keyboard navigation while onboarding is open:
/// - `Esc`: closes an open dropdown menu.
/// - `Up`/`Down`/`Enter`: navigates open dropdown menus; on Step 1 without a dropdown, `Up`/`Down`
///   and `1`/`2`/`3` switch the interactive Command / Sidebar / Split demonstrations.
/// - `⌘←`/`⌘→` or `Alt+←`/`Alt+→`: move between steps.
/// - `Enter` (unmodified, no open dropdown): advances to the next step or finishes on Step 3.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.welcome.open {
        return false;
    }
    let plain = !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt;

    if let Some(dd) = s.welcome.open_dropdown {
        let len = match dd {
            Dropdown::Search => SEARCH_PRESETS.len(),
            Dropdown::Source => IMPORT_BROWSER_ORDER.len(),
        };
        match ev.key {
            Key::Escape => {
                s.welcome.open_dropdown = None;
                tx.animated();
                return true;
            }
            Key::Down => {
                s.welcome.dropdown_sel = (s.welcome.dropdown_sel + 1) % len;
                tx.animated();
                return true;
            }
            Key::Up => {
                s.welcome.dropdown_sel = (s.welcome.dropdown_sel + len - 1) % len;
                tx.animated();
                return true;
            }
            Key::Enter => {
                match dd {
                    Dropdown::Search => {
                        if let Some(p) = SEARCH_PRESETS.get(s.welcome.dropdown_sel) {
                            crate::settings::select_search_preset(s, p.name, p.url);
                        }
                    }
                    Dropdown::Source => {
                        if let Some(&kind) = IMPORT_BROWSER_ORDER.get(s.welcome.dropdown_sel) {
                            s.welcome.selected_source = kind;
                            s.welcome.source_picked_by_user = true;
                        }
                    }
                }
                s.welcome.open_dropdown = None;
                tx.animated();
                return true;
            }
            _ => {}
        }
    }

    if ev.key == Key::Escape {
        return false;
    }

    if (ev.mods.cmd || ev.mods.alt) && !ev.mods.ctrl && !ev.mods.shift {
        if ev.key == Key::Left {
            if let Some(prev) = s.welcome.step.prev() {
                go_step(s, prev, tx);
            }
            return true;
        }
        if ev.key == Key::Right {
            if let Some(next) = s.welcome.step.next() {
                go_step(s, next, tx);
            }
            return true;
        }
    }

    if plain && s.welcome.step == Step::Welcome {
        match &ev.key {
            Key::Down => {
                let next = s.welcome.demo.cycle(1);
                select_demo(s, next, tx);
                return true;
            }
            Key::Up => {
                let prev = s.welcome.demo.cycle(-1);
                select_demo(s, prev, tx);
                return true;
            }
            Key::Text(t) if t == "1" => {
                select_demo(s, DemoView::Command, tx);
                return true;
            }
            Key::Text(t) if t == "2" => {
                select_demo(s, DemoView::Sidebar, tx);
                return true;
            }
            Key::Text(t) if t == "3" => {
                select_demo(s, DemoView::Split, tx);
                return true;
            }
            _ => {}
        }
    }

    if plain && ev.key == Key::Enter {
        if let Some(next) = s.welcome.step.next() {
            go_step(s, next, tx);
        } else {
            s.finish_welcome();
            tx.animated();
        }
        return true;
    }

    false
}

// ---- Responsive geometry ------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Layout {
    win_w: f32,
    win_h: f32,
    compact_w: bool,  // 700..=860
    single_col: bool, // < 700
    short_h: bool,    // <= 650
    tiny_h: bool,     // <= 550
    left_frac: f32,
    right_frac: f32,
    section_px: f32,
    footer_h: f32,
    content_fixed_h: Option<f32>,
    panel_h: f32,
    fig_w: f32,
    fig_h: f32,
}

impl Layout {
    fn compute(win_w: f32, win_h: f32) -> Self {
        let single_col = win_w < 700.0;
        let compact_w = (700.0..=860.0).contains(&win_w);
        let medium_w = win_w > 860.0 && win_w <= 1080.0;
        let short_h = win_h <= 650.0;
        let tiny_h = win_h <= 550.0;

        let (left_frac, right_frac, section_px, fig_width_frac) = if single_col {
            (1.0, 0.0, (win_w * 0.05).clamp(16.0, 32.0), 0.0)
        } else if compact_w {
            (0.60, 0.40, 17.0, 0.94)
        } else if medium_w {
            (0.54, 0.46, (win_w * 0.03).max(20.0), 0.86)
        } else {
            (0.49, 0.51, (win_w * 0.05).clamp(30.0, 95.0), 0.86)
        };

        let footer_h = if short_h { 62.0 } else { 82.0 };
        let card_w = (win_w - 16.0).max(0.0);
        let card_h = (win_h - 42.0 - 8.0).max(0.0);
        let content_fixed_h = if short_h { None } else { Some(490.0f32.min((card_h - footer_h).max(260.0))) };

        let right_col_w = card_w * right_frac;
        let panel_w = (right_col_w - 12.0).max(0.0);
        let panel_h = (card_h - 24.0).max(0.0);
        let max_fig_w = (panel_w * fig_width_frac).max(0.0);
        let max_fig_h = (panel_h - 24.0).max(0.0);
        let fig_w = if max_fig_w > 0.0 && max_fig_h > 0.0 {
            max_fig_w.min(max_fig_h * 1.25)
        } else {
            0.0
        };
        let fig_h = fig_w * 0.8;

        Self {
            win_w,
            win_h,
            compact_w,
            single_col,
            short_h,
            tiny_h,
            left_frac,
            right_frac,
            section_px,
            footer_h,
            content_fixed_h,
            panel_h,
            fig_w,
            fig_h,
        }
    }

    fn h1_size(&self) -> f32 {
        if self.short_h {
            30.0
        } else {
            (self.win_w * 0.031).clamp(33.0, 48.0)
        }
    }

    fn logo_size(&self) -> f32 {
        if self.tiny_h {
            40.0
        } else if self.short_h {
            46.0
        } else {
            76.0
        }
    }

    fn subtitle_size(&self) -> f32 {
        if self.short_h { 14.0 } else { 16.0 }
    }
}

// ---- View ---------------------------------------------------------------------------------------

pub fn view(s: &State, l: &Look, win_w: f32, win_h: f32, reduced_transparency: bool, reduced_motion: bool) -> El {
    s.welcome.reduced_motion.store(reduced_motion, Ordering::Relaxed);
    let lay = Layout::compute(win_w, win_h);
    let raw_glass = s.glass();
    let glass = if reduced_transparency { 0.0 } else { raw_glass.clamp(0.0, 1.0) };

    // Air Refined shell background: crisp neutral `#F3F3F2` in headless & default Grey,
    // native macOS Liquid Glass + subtle frame tint when running live.
    let mut root = col().key("welcome-root").w_full().h_full();
    root = if glass > 0.0 && rune::tooling::headless_run().is_none() {
        root.system_material(rune::SystemMaterial::Glass)
    } else {
        root.fill(color("#F3F3F2"))
    };
    if glass > 0.0 && rune::tooling::headless_run().is_none() {
        let tint_alpha = (1.0 - glass * 0.95).clamp(0.55, 1.0);
        let tint = mix_oklab(color("#F3F3F2"), l.wash, (glass * 0.35).min(0.25));
        root = root.child(el().w_full().h_full().fill(tint.alpha(tint_alpha)).absolute(0.0, 0.0).inert());
    }

    let header = top_header(s, l, lay);

    // Left column: fixed-height content slot + fixed-height footer so buttons NEVER move across steps.
    let article_body = match s.welcome.step {
        Step::Welcome => step_welcome(s, l, lay),
        Step::MakeItYours => step_make_it_yours(s, l, lay),
        Step::Ready => step_ready(s, l, lay),
    };

    let mut article = col()
        .key("welcome-article")
        .w_full()
        .max_w(450.0)
        .px(5.0)
        .py(if lay.tiny_h {
            10.0
        } else if lay.short_h {
            15.0
        } else {
            12.0
        })
        .scroll(ScrollSpec::default())
        .child(article_body);

    article = match lay.content_fixed_h {
        Some(h) => article.h(h),
        None => article.grow(1.0).min_h(0.0),
    };

    let footer = step_footer(s, l, lay);

    let mut left_col = col()
        .key("welcome-left")
        .w(0.0)
        .min_w(0.0)
        .grow(lay.left_frac * 100.0)
        .h_full()
        .px(lay.section_px)
        .items_center();

    if !lay.short_h {
        left_col = left_col.child(el().grow(1.0));
    }
    left_col = left_col.child(article).child(footer);
    if !lay.short_h {
        left_col = left_col.child(el().grow(1.0));
    }

    let mut main_card = row()
        .key("welcome-card")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .radius(12.0)
        .fill(Color::WHITE)
        .shadow(1.0, 6.0, color("#00000018"))
        .clip_rounded(12.0)
        .child(left_col);

    if !lay.single_col {
        main_card = main_card.child(preview_panel(s, lay, reduced_motion));
    }

    // Anchored dropdown overlay rendered on top of main_card so it never shifts the fixed footer
    // or gets clipped by the scroll container.
    if let Some(dd) = s.welcome.open_dropdown {
        main_card = main_card.child(dropdown_overlay(s, l, lay, dd));
    }

    let body = col().w_full().grow(1.0).min_h(0.0).px(8.0).pb(8.0).child(main_card);

    root.child(header).child(body)
}

// ---- Top bar (42px) -----------------------------------------------------------------------------

fn top_header(s: &State, l: &Look, lay: Layout) -> El {
    let cur = s.welcome.step.index();
    let show_lines = lay.win_w > 550.0;

    let mut stepper = row().key("welcome-stepper").gap(10.0).center_y();
    for (idx, step) in Step::ALL.into_iter().enumerate() {
        if idx > 0 && show_lines {
            stepper = stepper.child(el().w(26.0).h(1.0).fill(color("#CCCCCC")));
        }
        let active = idx == cur;
        let item = row()
            .key(format!("welcome-step-{idx}"))
            .h(28.0)
            .px(6.0)
            .center_y()
            .radius(7.0)
            .hover_fill(color("#00000009"))
            .cursor(Cursor::Pointer)
            .role("tab")
            .focusable(true)
            .focus_selected(active)
            .label(step.label())
            .on_press(move |s: &mut State, tx: &mut rune::Tx| go_step(s, step, tx))
            .child(
                text(step.label())
                    .font(l.font(12.0, if active { 620.0 } else { 450.0 }))
                    .color(if active { color("#171717") } else { color("#767676") }),
            );
        stepper = stepper.child(item);
    }

    let skip_btn = row()
        .key("welcome-skip")
        .w(80.0)
        .h(30.0)
        .center()
        .radius(9.0)
        .hover_fill(color("#00000009"))
        .cursor(Cursor::Pointer)
        .role("button")
        .focusable(true)
        .label("Skip setup")
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.finish_welcome();
            tx.animated();
        })
        .child(text("Skip setup").font(l.font(13.0, 520.0)).color(color("#555555")));

    // 80px left balance slot clears macOS traffic lights and keeps the 3-step stepper dead center.
    let left_slot = if lay.win_w > 550.0 { el().w(80.0) } else { el().w(8.0) };

    row()
        .key("welcome-header")
        .w_full()
        .h(42.0)
        .px(18.0)
        .center_y()
        .window_drag()
        .child(left_slot)
        .child(spacer())
        .child(stepper)
        .child(spacer())
        .child(skip_btn)
}

// ---- Fixed footer (zero button movement across steps 1..3) --------------------------------------

fn step_footer(s: &State, l: &Look, lay: Layout) -> El {
    let step = s.welcome.step;
    let back_slot = match step.prev() {
        Some(prev) => row()
            .key("welcome-back")
            .w(90.0)
            .h(42.0)
            .gap(7.0)
            .center()
            .radius(9.0)
            .border(1.0, color("#DEDEDE"))
            .hover_fill(color("#00000009"))
            .cursor(Cursor::Pointer)
            .role("button")
            .focusable(true)
            .label("Back")
            .on_press(move |s: &mut State, tx: &mut rune::Tx| go_step(s, prev, tx))
            .child(icon(&ARROW_LEFT, 14.0).color(color("#171717")))
            .child(text("Back").font(l.font(14.0, 520.0)).color(color("#171717"))),
        None => el().key("welcome-back-placeholder").w(90.0).h(42.0),
    };

    let is_finish = step == Step::Ready;
    let next_label = if is_finish { "Start browsing" } else { "Continue" };
    let next_btn = row()
        .key("welcome-next")
        .w(166.0)
        .h(42.0)
        .gap(8.0)
        .center()
        .radius(9.0)
        .fill(color("#191919"))
        .hover_fill(color("#333333"))
        .cursor(Cursor::Pointer)
        .role("button")
        .focusable(true)
        .label(next_label)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            if is_finish {
                s.finish_welcome();
                tx.animated();
            } else if let Some(next) = s.welcome.step.next() {
                go_step(s, next, tx);
            }
        })
        .child(text(next_label).font(l.font(14.0, 550.0)).color(Color::WHITE))
        .child(icon(&ARROW_RIGHT, 15.0).color(Color::WHITE));

    col()
        .key("welcome-footer")
        .w_full()
        .max_w(450.0)
        .h(lay.footer_h)
        .child(el().w_full().h(1.0).fill(color("#E8E8E7")))
        .child(
            row()
                .w_full()
                .grow(1.0)
                .px(5.0)
                .center_y()
                .child(back_slot)
                .child(spacer())
                .child(next_btn),
        )
}

// ---- Step 1: Welcome (interactive Command / Sidebar / Split demos) ------------------------------

fn step_welcome(s: &State, l: &Look, lay: Layout) -> El {
    let logo_sz = lay.logo_size();
    let h1_sz = lay.h1_size();
    let sub_sz = lay.subtitle_size();
    let bar_hint = {
        let h = s.keymap.hint("bar.open");
        if h.is_empty() { "⌘T".to_string() } else { h }
    };
    let bar_kbd = format_kbd_spaced(&bar_hint);

    let logo = el()
        .key("welcome-logo")
        .size(logo_sz, logo_sz)
        .pixels_fit(asset_beacon(), SurfaceFit::Fit);

    let heading = text("Welcome to Lointain")
        .font(l.font(h1_sz, 520.0).tracking(-0.045 * h1_sz).lh(h1_sz * 1.09))
        .color(color("#171717"))
        .wrap();

    let subtitle = text("Explore the browser before you set it up. Choose a feature to see it in action.")
        .font(l.font(sub_sz, 420.0).tracking(-0.01 * sub_sz).lh(sub_sz * 1.55))
        .color(color("#646468"))
        .wrap()
        .w_full();

    let choice_py = if lay.tiny_h {
        8.0
    } else if lay.short_h {
        10.0
    } else {
        13.0
    };
    let choice_font = l.font(if lay.compact_w { 14.0 } else { 15.0 }, 520.0);

    let mut choices = col().key("welcome-demo-choices").role("radiogroup").label("Feature demonstrations").w_full().gap(2.0);
    for demo in DemoView::ALL {
        let active = s.welcome.demo == demo;
        let glyph = match demo {
            DemoView::Command => &icons::SEARCH,
            DemoView::Sidebar => &icons::SIDEBAR_LEFT,
            DemoView::Split => &icons::SPLIT,
        };
        let mut btn = row()
            .key(format!("welcome-demo-{}", demo.id()))
            .w_full()
            .px(14.0)
            .py(choice_py)
            .gap(13.0)
            .center_y()
            .radius(9.0)
            .fill(if active { color("#F3F3F2") } else { Color::TRANSPARENT })
            .hover_fill(if active { color("#F3F3F2") } else { color("#00000009") })
            .cursor(Cursor::Pointer)
            .role("radio")
            .checked(active)
            .focusable(true)
            .focus_selected(active)
            .label(demo.title())
            .on_press(move |s: &mut State, tx: &mut rune::Tx| select_demo(s, demo, tx))
            .child(icon(glyph, 20.0).color(color("#171717")))
            .child(text(demo.title()).font(choice_font).color(color("#171717")).grow(1.0).min_w(0.0).truncate());

        if demo == DemoView::Command {
            btn = btn.child(
                row()
                    .px(7.0)
                    .py(3.0)
                    .center_y()
                    .radius(5.0)
                    .fill(Color::WHITE)
                    .border(1.0, color("#DDDDDD"))
                    .child(text(bar_kbd.clone()).font(l.font(12.5, 450.0)).color(color("#171717"))),
            );
        }
        choices = choices.child(btn);
    }

    let tip = row()
        .key("welcome-tip")
        .w_full()
        .pl(14.0)
        .pt(if lay.tiny_h { 8.0 } else { 14.0 })
        .child(
            text(s.welcome.demo.tip(&bar_hint))
                .font(l.font(13.0, 420.0).lh(13.0 * 1.45))
                .color(color("#68686C"))
                .wrap()
                .w_full(),
        );

    col()
        .w_full()
        .child(el().pb(if lay.short_h { 9.0 } else { 21.0 }).child(logo))
        .child(heading)
        .child(
            el().w_full()
                .pt(if lay.short_h { 8.0 } else { 13.0 })
                .pb(if lay.tiny_h {
                    10.0
                } else if lay.short_h {
                    15.0
                } else {
                    29.0
                })
                .child(subtitle),
        )
        .child(choices)
        .child(tip)
}

fn format_kbd_spaced(hint: &str) -> String {
    if hint == "⌘T" {
        "⌘ T".into()
    } else {
        hint.to_string()
    }
}

// ---- Step 2: Make it yours (real search, 7 swatches incl neutral Grey, optional real import) ----

fn step_make_it_yours(s: &State, l: &Look, lay: Layout) -> El {
    let h1_sz = lay.h1_size();
    let sub_sz = lay.subtitle_size();
    let row_py = if lay.tiny_h {
        8.0
    } else if lay.short_h {
        10.0
    } else {
        18.0
    };
    let label_font = l.font(if lay.compact_w { 14.0 } else { 15.0 }, 560.0);
    let ctrl_px = if lay.compact_w { 8.0 } else { 12.0 };

    let heading = text("Make it yours")
        .font(l.font(h1_sz, 520.0).tracking(-0.045 * h1_sz).lh(h1_sz * 1.09))
        .color(color("#171717"))
        .wrap();

    let subtitle = text("Choose how you search and give your Personal Space a colour. You can change both in Settings.")
        .font(l.font(sub_sz, 420.0).tracking(-0.01 * sub_sz).lh(sub_sz * 1.55))
        .color(color("#646468"))
        .wrap()
        .w_full();

    // 1. Real Search Engine selector
    let cur_engine = s.config.search.name.clone();
    let engine_icon = match icons::site_pixels(&cur_engine) {
        Some(px) => icons::brand_el(px, 18.0, 4.0),
        None => icon(&icons::SEARCH, 16.0).color(color("#171717")),
    };
    let search_open = s.welcome.open_dropdown == Some(Dropdown::Search);
    let search_trigger = row()
        .key("welcome-search-picker")
        .h(37.0)
        .px(ctrl_px)
        .gap(7.0)
        .center_y()
        .radius(8.0)
        .fill(if search_open { color("#F3F3F2") } else { Color::WHITE })
        .hover_fill(color("#00000009"))
        .border(1.0, if search_open { color("#486987") } else { color("#DEDEDE") })
        .cursor(Cursor::Pointer)
        .role("button")
        .focusable(true)
        .label(format!("Search engine: {cur_engine}"))
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            if s.welcome.open_dropdown == Some(Dropdown::Search) {
                s.welcome.open_dropdown = None;
            } else {
                s.welcome.dropdown_sel = SEARCH_PRESETS
                    .iter()
                    .position(|p| p.name.eq_ignore_ascii_case(&s.config.search.name))
                    .unwrap_or(0);
                s.welcome.open_dropdown = Some(Dropdown::Search);
            }
            tx.animated();
        })
        .child(engine_icon)
        .child(text(cur_engine).font(l.font(13.0, 500.0)).color(color("#171717")))
        .child(icon(&CHEVRON_DOWN, 13.0).color(color("#555555")));

    let search_row = col()
        .w_full()
        .child(el().w_full().h(1.0).fill(color("#EEEEEE")))
        .child(
            row()
                .w_full()
                .py(row_py)
                .gap(8.0)
                .center_y()
                .child(text("Search engine").font(label_font).color(color("#171717")))
                .child(spacer())
                .child(search_trigger),
        );

    // 2. Personal Space colour (7 swatches in SWATCH_ORDER: Grey neutral default first)
    let target_space = personal_space_id(s);
    let (cur_colour_name, _, _) = personal_space_colour_info(s);
    let sp_hue = s.b.space(target_space).map(|sp| sp.hue).unwrap_or(DEFAULT_SPACE_HUE);
    let sp_has_own = s.b.space(target_space).is_some_and(|sp| sp.color.is_some());

    let dot_sz = if lay.compact_w { 19.0 } else { 22.0 };
    let ring_pad = 3.0;
    let ring_sz = dot_sz + ring_pad * 2.0 + 3.2;
    let sw_gap = if lay.compact_w { 1.0 } else { 3.0 };

    let mut swatches = row()
        .key("welcome-swatches")
        .role("radiogroup")
        .label("Personal Space colour")
        .gap(sw_gap)
        .center_y();
    for &i in &SWATCH_ORDER {
        let name = SWATCHES[i];
        let hex = s.theme.space_color(i);
        let c = color(hex);
        let selected = !sp_has_own && sp_hue % s.theme.spaces.len() == i;
        let ring_color = if selected { color("#333333") } else { Color::TRANSPARENT };
        swatches = swatches.child(
            row()
                .key(format!("welcome-swatch-{i}"))
                .size(ring_sz, ring_sz)
                .center()
                .radius(ring_sz * 0.5)
                .border(1.6, ring_color)
                .cursor(Cursor::Pointer)
                .role("radio")
                .checked(selected)
                .focusable(true)
                .focus_selected(selected)
                .label(name)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    let prev_wash = sidebar_wash_target(s);
                    crate::settings::set_space_colour_for(s, target_space, SpaceColor::Palette(i), name);
                    let next_wash = sidebar_wash_target(s);
                    s.welcome.trigger_wash(prev_wash, next_wash);
                    tx.animated();
                })
                .child(el().size(dot_sz, dot_sz).radius(dot_sz * 0.5).fill(c)),
        );
    }

    let space_row = col()
        .w_full()
        .child(el().w_full().h(1.0).fill(color("#EEEEEE")))
        .child(
            row()
                .w_full()
                .py(row_py)
                .gap(8.0)
                .center_y()
                .child(
                    col()
                        .gap(4.0)
                        .child(text("Personal Space").font(label_font).color(color("#171717")))
                        .child(text(cur_colour_name).key("welcome-colour-name").font(l.font(13.0, 420.0)).color(color("#68686C"))),
                )
                .child(spacer())
                .child(swatches),
        );

    // 3. Optional real Bookmarks and history import
    let source = s.welcome.selected_source;
    let source_det = s.welcome.detected(source);
    let source_state = s.welcome.import_state.get(&source).cloned().unwrap_or(ImportState::Idle);
    let (note_text, note_color) = import_note_for(source, source_det, &source_state, s.welcome.scanned_browsers, l);

    let source_open = s.welcome.open_dropdown == Some(Dropdown::Source);
    let source_trigger = row()
        .key("welcome-source-picker")
        .h(37.0)
        .px(ctrl_px)
        .gap(7.0)
        .center_y()
        .radius(8.0)
        .fill(if source_open { color("#F3F3F2") } else { Color::WHITE })
        .hover_fill(color("#00000009"))
        .border(1.0, if source_open { color("#486987") } else { color("#DEDEDE") })
        .cursor(Cursor::Pointer)
        .role("button")
        .focusable(true)
        .label(format!("Import from: {}", source.short()))
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            if s.welcome.open_dropdown == Some(Dropdown::Source) {
                s.welcome.open_dropdown = None;
            } else {
                s.welcome.dropdown_sel = IMPORT_BROWSER_ORDER
                    .iter()
                    .position(|&k| k == s.welcome.selected_source)
                    .unwrap_or(0);
                s.welcome.open_dropdown = Some(Dropdown::Source);
            }
            tx.animated();
        })
        .child(icons::brand_el(icons::browser_pixels(source), 18.0, 4.0))
        .child(text(source.short().to_string()).font(l.font(13.0, 500.0)).color(color("#171717")))
        .child(icon(&CHEVRON_DOWN, 13.0).color(color("#555555")));

    let is_running = matches!(source_state, ImportState::Running);
    let is_done = matches!(source_state, ImportState::Done { .. });
    let can_import = !is_running && !is_done;
    let import_label = if is_running {
        "Importing…"
    } else if is_done {
        "Imported"
    } else {
        "Import"
    };
    let mut import_btn = row()
        .key("welcome-import-btn")
        .h(37.0)
        .px(ctrl_px)
        .gap(6.0)
        .center()
        .radius(8.0)
        .border(1.0, if is_done { color("#8CCB9B") } else { color("#DEDEDE") })
        .fill(if is_done { color("#F2FAF4") } else { Color::WHITE })
        .role("button")
        .focusable(can_import)
        .aria_disabled(!can_import)
        .label(format!("Import from {}", source.name()))
        .child(text(import_label).font(l.font(13.0, 520.0)).color(if is_done {
            color("#1F6E43")
        } else if is_running {
            color("#68686C")
        } else {
            color("#171717")
        }));
    if can_import {
        import_btn = import_btn
            .hover_fill(color("#00000009"))
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                s.welcome.open_dropdown = None;
                start_import(s, source);
                tx.animated();
            });
    }

    let import_row = col()
        .w_full()
        .child(el().w_full().h(1.0).fill(color("#EEEEEE")))
        .child(
            row()
                .w_full()
                .py(row_py)
                .gap(8.0)
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(text("Bookmarks and history").font(label_font).color(color("#171717")))
                        .child(
                            text(note_text)
                                .key("welcome-import-note")
                                .font(l.font(13.0, 420.0))
                                .color(note_color)
                                .wrap()
                                .w_full(),
                        ),
                )
                .child(row().gap(8.0).center_y().child(source_trigger).child(import_btn)),
        );

    col()
        .w_full()
        .child(heading)
        .child(
            el().w_full()
                .pt(if lay.short_h { 8.0 } else { 13.0 })
                .pb(if lay.tiny_h {
                    10.0
                } else if lay.short_h {
                    15.0
                } else {
                    29.0
                })
                .child(subtitle),
        )
        .child(search_row)
        .child(space_row)
        .child(import_row)
}

fn import_note_for(
    source: BrowserKind,
    det: Option<&DetectedBrowser>,
    state: &ImportState,
    scanned: bool,
    l: &Look,
) -> (String, Color) {
    match state {
        ImportState::Running => (format!("Importing from {}…", source.short()), color("#171717")),
        ImportState::Done { summary, bookmarks_only } => {
            let text = if *bookmarks_only {
                format!("Imported {} bookmarks from {}", summary.bookmarks_added, source.short())
            } else {
                format!(
                    "Imported {} bookmarks · {} history",
                    summary.bookmarks_added, summary.history_added
                )
            };
            (text, color("#1F6E43"))
        }
        ImportState::Failed(err) => (err.clone(), l.danger_tone().ink),
        ImportState::Idle => {
            if let Some(d) = det {
                if !d.installed {
                    ("Not found on this Mac".into(), color("#68686C"))
                } else if d.needs_permission {
                    ("Choose a bookmarks file".into(), color("#68686C"))
                } else {
                    ("Optional import".into(), color("#68686C"))
                }
            } else if !scanned {
                ("Optional import".into(), color("#68686C"))
            } else {
                ("Not found on this Mac".into(), color("#68686C"))
            }
        }
    }
}

// ---- Dropdown popover overlay (Step 2 search engine & import source) ----------------------------

fn dropdown_overlay(s: &State, l: &Look, lay: Layout, dd: Dropdown) -> El {
    // Position the floating menu inside the left column aligned cleanly with the right edge of
    // the 450px content track, never shifting the fixed footer.
    let left_col_w = (lay.win_w - 16.0) * lay.left_frac;
    let inner_w = (left_col_w - lay.section_px * 2.0).min(450.0).max(200.0);
    let content_left = (left_col_w - inner_w) * 0.5;
    let menu_w = 210.0f32.min(inner_w);
    let menu_x = (content_left + inner_w - menu_w - 5.0).max(12.0);
    let card_h = (lay.win_h - 50.0).max(200.0);
    let article_top = match lay.content_fixed_h {
        Some(h) => ((card_h - h - lay.footer_h) * 0.5).max(8.0),
        None => 8.0,
    };
    let menu_y = match dd {
        Dropdown::Search => (article_top + if lay.short_h { 130.0 } else { 196.0 }).min(card_h - 240.0).max(12.0),
        Dropdown::Source => (article_top + if lay.short_h { 145.0 } else { 215.0 }).min(card_h - 220.0).max(12.0),
    };

    let mut menu = col()
        .key(match dd {
            Dropdown::Search => "welcome-search-menu",
            Dropdown::Source => "welcome-source-menu",
        })
        .role("listbox")
        .label(match dd {
            Dropdown::Search => "Search engines",
            Dropdown::Source => "Import browsers",
        })
        .absolute(menu_x, menu_y)
        .w(menu_w)
        .padding(5.0)
        .gap(2.0)
        .radius(10.0)
        .fill(Color::WHITE)
        .border(1.0, color("#DEDEDE"))
        .shadow(10.0, 28.0, color("#00000024"));

    match dd {
        Dropdown::Search => {
            for (idx, preset) in SEARCH_PRESETS.iter().enumerate() {
                let active = s.config.search.name.eq_ignore_ascii_case(preset.name);
                let highlighted = s.welcome.dropdown_sel == idx;
                let name = preset.name;
                let url = preset.url;
                let mark = match icons::site_pixels(name) {
                    Some(px) => icons::brand_el(px, 16.0, 4.0),
                    None => icon(&icons::SEARCH, 15.0).color(color("#171717")),
                };
                let mut item = row()
                    .key(format!("welcome-search-{}", name.to_ascii_lowercase()))
                    .w_full()
                    .h(32.0)
                    .px(9.0)
                    .gap(8.0)
                    .center_y()
                    .radius(7.0)
                    .fill(if highlighted { color("#F3F3F2") } else { Color::TRANSPARENT })
                    .hover_fill(color("#F3F3F2"))
                    .cursor(Cursor::Pointer)
                    .role("option")
                    .focusable(true)
                    .checked(active)
                    .label(name)
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        crate::settings::select_search_preset(s, name, url);
                        s.welcome.open_dropdown = None;
                        tx.animated();
                    })
                    .child(mark)
                    .child(text(name).font(l.font(13.0, if active { 600.0 } else { 460.0 })).color(color("#171717")).grow(1.0));
                if active {
                    item = item.child(icon(&icons::CHECK, 13.0).color(color("#171717")));
                }
                menu = menu.child(item);
            }
        }
        Dropdown::Source => {
            for (idx, &kind) in IMPORT_BROWSER_ORDER.iter().enumerate() {
                let active = s.welcome.selected_source == kind;
                let highlighted = s.welcome.dropdown_sel == idx;
                let installed = s.welcome.detected(kind).map(|d| d.installed).unwrap_or(true);
                let mut item = row()
                    .key(format!("welcome-browser-{}", kind.id()))
                    .w_full()
                    .h(32.0)
                    .px(9.0)
                    .gap(8.0)
                    .center_y()
                    .radius(7.0)
                    .fill(if highlighted { color("#F3F3F2") } else { Color::TRANSPARENT })
                    .hover_fill(color("#F3F3F2"))
                    .cursor(Cursor::Pointer)
                    .role("option")
                    .focusable(true)
                    .checked(active)
                    .label(kind.name())
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        s.welcome.selected_source = kind;
                        s.welcome.source_picked_by_user = true;
                        s.welcome.open_dropdown = None;
                        tx.animated();
                    })
                    .child(icons::brand_el(icons::browser_pixels(kind), 16.0, 4.0).opacity(if installed { 1.0 } else { 0.5 }))
                    .child(
                        text(kind.short())
                            .font(l.font(13.0, if active { 600.0 } else { 460.0 }))
                            .color(if installed { color("#171717") } else { color("#68686C") })
                            .grow(1.0),
                    );
                if !installed && s.welcome.scanned_browsers {
                    item = item.child(text("Not found").font(l.font(11.0, 450.0)).color(color("#767676")));
                } else if active {
                    item = item.child(icon(&icons::CHECK, 13.0).color(color("#171717")));
                }
                menu = menu.child(item);
            }
        }
    }

    // Transparent dismiss backdrop behind the menu so clicking anywhere outside closes it cleanly.
    el().key("welcome-dropdown-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.welcome.open_dropdown = None;
            tx.animated();
        })
        .child(menu)
}

// ---- Step 3: Ready to browse (real setup summary + explicit native default browser action) ------

fn step_ready(s: &State, l: &Look, lay: Layout) -> El {
    let h1_sz = lay.h1_size();
    let sub_sz = lay.subtitle_size();
    let line_py = if lay.tiny_h {
        8.0
    } else if lay.short_h {
        10.0
    } else {
        15.0
    };

    let heading = text("Ready to browse")
        .font(l.font(h1_sz, 520.0).tracking(-0.045 * h1_sz).lh(h1_sz * 1.09))
        .color(color("#171717"))
        .wrap();

    let subtitle = text("Here’s your setup. Make Lointain your default if you’d like links from other apps to open here.")
        .font(l.font(sub_sz, 420.0).tracking(-0.01 * sub_sz).lh(sub_sz * 1.55))
        .color(color("#646468"))
        .wrap()
        .w_full();

    let engine_name = s.config.search.name.clone();
    let engine_icon = match icons::site_pixels(&engine_name) {
        Some(px) => icons::brand_el(px, 18.0, 4.0),
        None => icon(&icons::SEARCH, 16.0).color(color("#171717")),
    };

    let (colour_name, colour_hex, _) = personal_space_colour_info(s);
    let colour_dot = el()
        .size(16.0, 16.0)
        .radius(8.0)
        .fill(color(&colour_hex));

    // Only show Imported row when a real import succeeded in this onboarding session.
    let imported_line = s.welcome.last_imported.and_then(|kind| {
        if let Some(ImportState::Done { bookmarks_only, .. }) = s.welcome.import_state.get(&kind) {
            let left = if *bookmarks_only { "Bookmarks from" } else { "Imported from" };
            Some(summary_line(
                l,
                "welcome-summary-imported",
                left,
                kind.short().to_string(),
                icons::brand_el(icons::browser_pixels(kind), 18.0, 4.0),
                line_py,
                true,
            ))
        } else {
            None
        }
    });

    let is_default = s.welcome.default_browser == DefaultBrowserStatus::IsDefault;
    let (default_name, default_icon): (String, El) = match &s.welcome.default_browser {
        DefaultBrowserStatus::Checking => ("Checking…".into(), el()),
        DefaultBrowserStatus::IsDefault => (
            "Lointain".into(),
            el().size(18.0, 18.0).radius(4.0).pixels_fit(asset_beacon(), SurfaceFit::Fit),
        ),
        DefaultBrowserStatus::Other { current_name: Some(name) } => {
            let ic = match icons::browser_name_pixels(name) {
                Some(px) => icons::brand_el(px, 18.0, 4.0),
                None => icon(&icons::GLOBE, 16.0).color(color("#68686C")),
            };
            (name.clone(), ic)
        }
        DefaultBrowserStatus::Other { current_name: None } => ("Not set".into(), icon(&icons::GLOBE, 16.0).color(color("#68686C"))),
        DefaultBrowserStatus::NotBundled => ("Lointain.app required".into(), icon(&icons::GLOBE, 16.0).color(color("#68686C"))),
    };

    let mut list = col()
        .w_full()
        .child(summary_line(l, "welcome-summary-search", "Search engine", engine_name, engine_icon, line_py, true))
        .child(summary_line(l, "welcome-summary-space", "Personal Space", colour_name, colour_dot, line_py, true));
    if let Some(imp) = imported_line {
        list = list.child(imp);
    }
    list = list.child(summary_line(
        l,
        "welcome-summary-default",
        "Default browser",
        default_name,
        default_icon,
        line_py,
        false,
    ));

    let mut content = col()
        .w_full()
        .child(heading)
        .child(
            el().w_full()
                .pt(if lay.short_h { 8.0 } else { 13.0 })
                .pb(if lay.tiny_h {
                    10.0
                } else if lay.short_h {
                    15.0
                } else {
                    29.0
                })
                .child(subtitle),
        )
        .child(list);

    if !is_default {
        let busy = s.welcome.default_busy;
        let btn_label = if busy { "Asking macOS…" } else { "Make Lointain default…" };
        let mut make_btn = row()
            .key("welcome-set-default")
            .h(40.0)
            .px(14.0)
            .center_y()
            .radius(8.0)
            .border(1.0, color("#DEDEDE"))
            .fill(Color::WHITE)
            .role("button")
            .focusable(!busy)
            .aria_disabled(busy)
            .label("Make Lointain default")
            .child(text(btn_label).font(l.font(13.5, 520.0)).color(if busy { color("#68686C") } else { color("#171717") }));
        if !busy {
            make_btn = make_btn
                .hover_fill(color("#00000009"))
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    request_default_browser(s);
                    tx.animated();
                });
        }

        let mut action_row = row()
            .w_full()
            .pt(if lay.short_h { 6.0 } else { 15.0 })
            .gap(8.0)
            .center_y()
            .child(make_btn);

        if s.welcome.default_browser == DefaultBrowserStatus::NotBundled {
            action_row = action_row.child(
                row()
                    .key("welcome-open-sys-settings")
                    .h(40.0)
                    .px(12.0)
                    .center_y()
                    .radius(8.0)
                    .hover_fill(color("#00000009"))
                    .cursor(Cursor::Pointer)
                    .role("button")
                    .focusable(true)
                    .label("Open System Settings")
                    .on_press(|s: &mut State, tx: &mut rune::Tx| {
                        if s.dir.as_os_str() == "/nonexistent" {
                            s.welcome.default_feedback = Some((
                                "Preview only — System Settings is not opened in preview mode.".into(),
                                false,
                            ));
                        } else if let Err(e) = default_browser::open_system_settings() {
                            s.welcome.default_feedback = Some((e, true));
                        }
                        tx.animated();
                    })
                    .child(text("System Settings…").font(l.font(13.0, 500.0)).color(color("#555555"))),
            );
        }

        content = content.child(action_row);
    }

    if let Some((msg, is_err)) = &s.welcome.default_feedback {
        content = content.child(
            el().key("welcome-default-feedback")
                .w_full()
                .pt(8.0)
                .child(
                    text(msg.clone())
                        .font(l.font(13.0, 420.0))
                        .color(if *is_err { l.danger_tone().ink } else { color("#68686C") })
                        .wrap()
                        .w_full(),
                ),
        );
    }

    content
}

fn summary_line(l: &Look, key: &'static str, left: &str, right: String, badge: El, py: f32, divider: bool) -> El {
    let mut c = col().key(key).w_full().child(
        row()
            .w_full()
            .py(py)
            .gap(10.0)
            .center_y()
            .child(text(left.to_string()).font(l.font(14.0, 450.0)).color(color("#171717")))
            .child(spacer())
            .child(text(right).font(l.font(14.0, 450.0)).color(color("#171717")))
            .child(badge),
    );
    if divider {
        c = c.child(el().w_full().h(1.0).fill(color("#EEEEEE")));
    }
    c
}

// ---- Right photographic Alps panel & animated preview card --------------------------------------

fn preview_panel(s: &State, lay: Layout, reduced_motion: bool) -> El {
    let (e_scene, e_alps) = if reduced_motion { (1.0, 1.0) } else { s.welcome.current_reveal_progress() };
    let reveal_kind = if reduced_motion { None } else { s.welcome.reveal.map(|r| r.kind) };

    // Subtle Alps parallax over 400ms (`scale(1.022) translateY(0.55%)` -> `none`).
    let alps_scale = 1.0 + 0.022 * (1.0 - e_alps);
    let alps_dy = lay.panel_h * 0.0055 * (1.0 - e_alps);

    let alps_layer = el()
        .key("welcome-alps")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .transition(Transition::none())
        .instant_changes()
        .scale(alps_scale)
        .offset(0.0, alps_dy)
        .inert()
        .pixels_fit(asset_alps(), SurfaceFit::Fill);

    let figure = preview_figure(s, lay, reveal_kind, e_scene, reduced_motion);

    let panel = col()
        .key("welcome-preview-panel")
        .w_full()
        .h_full()
        .radius(9.0)
        .clip_rounded(9.0)
        .gradient(color("#E6EDF3"), color("#FAF6EE"))
        .center()
        .child(alps_layer)
        .child(figure);

    col()
        .w(0.0)
        .min_w(0.0)
        .grow(lay.right_frac * 100.0)
        .h_full()
        .pt(12.0)
        .pr(12.0)
        .pb(12.0)
        .child(panel)
}

fn preview_figure(s: &State, lay: Layout, reveal_kind: Option<RevealKind>, e: f32, reduced_motion: bool) -> El {
    let fig_w = lay.fig_w;
    let fig_h = lay.fig_h;
    if fig_w <= 1.0 || fig_h <= 1.0 {
        return el();
    }

    let target_px = match s.welcome.step {
        Step::Welcome => match s.welcome.demo {
            DemoView::Command => asset_command(),
            DemoView::Sidebar => asset_active(),
            DemoView::Split => asset_split(),
        },
        Step::MakeItYours => asset_personal(),
        Step::Ready => asset_active(),
    };

    // Active sidebar tint wash (`320ms` OKLab transition unless reduced motion).
    let wash_color = if reduced_motion {
        sidebar_wash_target(s)
    } else if let Some(wm) = s.welcome.wash_anim {
        let p = wm.progress.clamp(0.0, 1.0);
        Color {
            r: wm.from.r + (wm.to.r - wm.from.r) * p,
            g: wm.from.g + (wm.to.g - wm.from.g) * p,
            b: wm.from.b + (wm.to.b - wm.from.b) * p,
            a: wm.from.a + (wm.to.a - wm.from.a) * p,
        }
    } else {
        sidebar_wash_target(s)
    };

    let mut stage = el()
        .key("welcome-preview-stage")
        .size(fig_w, fig_h)
        .radius(11.0)
        .clip_rounded(11.0)
        .fill(color("#F3F3F2"))
        .transition(Transition::none())
        .instant_changes();

    let animating = reveal_kind.is_some() && e < 0.999;
    if !animating {
        stage = stage.child(
            el().key("welcome-preview-img")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .transition(Transition::none())
                .instant_changes()
                .pixels_fit(target_px, SurfaceFit::Fill),
        );
    } else {
        match reveal_kind.expect("checked animating") {
            RevealKind::Command => {
                // Command bar opens over Active page: base dims slightly while clipped command bar drops in.
                stage = stage
                    .child(
                        el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                            .transition(Transition::none())
                            .instant_changes()
                            .pixels_fit(asset_command(), SurfaceFit::Fill),
                    )
                    .child(
                        el().key("welcome-reveal-base")
                            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                            .transition(Transition::none())
                            .instant_changes()
                            .opacity((1.0 - 0.13 * e).clamp(0.0, 1.0))
                            .pixels_fit(asset_active(), SurfaceFit::Fill),
                    )
                    .child(clipped_layer(
                        "welcome-reveal-command",
                        asset_command(),
                        fig_w,
                        fig_h,
                        [0.3325, 0.08, 0.5315, 0.375],
                        fig_w * 0.021,
                        0.0,
                        -fig_h * 0.03 * (1.0 - e),
                        0.97 + 0.03 * e,
                        e,
                    ));
            }
            RevealKind::Sidebar => {
                // Sidebar slides out from left edge while page area glides into place.
                stage = stage
                    .child(clipped_layer(
                        "welcome-reveal-page",
                        asset_active(),
                        fig_w,
                        fig_h,
                        [0.197, 0.0, 0.803, 1.0],
                        0.0,
                        -fig_w * 0.18 * (1.0 - e),
                        0.0,
                        1.0,
                        1.0,
                    ))
                    .child(clipped_layer(
                        "welcome-reveal-sidebar",
                        asset_active(),
                        fig_w,
                        fig_h,
                        [0.0, 0.0, 0.197, 1.0],
                        0.0,
                        -fig_w * 0.197 * (1.0 - e),
                        0.0,
                        1.0,
                        1.0,
                    ));
            }
            RevealKind::Split => {
                // Left 64% cross-fades cleanly into Split's left pane while Split's right 36% pane
                // slides in from the right edge (no ghosting behind the incoming right pane).
                let active_vis_w = 1.0 - 0.36 * e;
                stage = stage
                    .child(clipped_layer(
                        "welcome-reveal-split-left",
                        asset_split(),
                        fig_w,
                        fig_h,
                        [0.0, 0.0, 0.64, 1.0],
                        0.0,
                        0.0,
                        0.0,
                        1.0,
                        e,
                    ))
                    .child(clipped_layer(
                        "welcome-reveal-split-old",
                        asset_active(),
                        fig_w,
                        fig_h,
                        [0.0, 0.0, active_vis_w, 1.0],
                        0.0,
                        0.0,
                        0.0,
                        1.0,
                        (1.0 - e).clamp(0.0, 1.0),
                    ))
                    .child(clipped_layer(
                        "welcome-reveal-split-pane",
                        asset_split(),
                        fig_w,
                        fig_h,
                        [0.64, 0.0, 0.36, 1.0],
                        0.0,
                        fig_w * 0.36 * (1.0 - e),
                        0.0,
                        1.0,
                        1.0,
                    ));
            }
            RevealKind::StepCard => {
                stage = stage.child(
                    el().key("welcome-preview-img")
                        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .transition(Transition::none())
                        .instant_changes()
                        .pixels_fit(target_px, SurfaceFit::Fill),
                );
            }
        }
    }

    // Sidebar tint overlay (left 19.7% of figure, transparent for neutral Grey).
    if wash_color.a > 0.001 {
        stage = stage.child(
            el().key("welcome-preview-wash")
                .absolute(0.0, 0.0)
                .size(fig_w * 0.197, fig_h)
                .transition(Transition::none())
                .instant_changes()
                .fill(wash_color)
                .inert(),
        );
    }

    let mut card = el()
        .key("welcome-preview-card")
        .size(fig_w, fig_h)
        .radius(11.0)
        .transition(Transition::none())
        .instant_changes()
        .shadow(26.0, 65.0, color("#17212D42"))
        .child(stage);

    if reveal_kind == Some(RevealKind::StepCard) && animating {
        card = card
            .offset(0.0, 10.0 * (1.0 - e))
            .scale(0.985 + 0.015 * e)
            .opacity(0.4 + 0.6 * e);
    }

    card
}

/// Renders a clipped fractional sub-rectangle `[x, y, w, h]` of a preview image with animated
/// offset, scale, and opacity.
#[allow(clippy::too_many_arguments)]
fn clipped_layer(
    key: &'static str,
    px: &'static Pixels,
    fig_w: f32,
    fig_h: f32,
    frac: [f32; 4],
    radius: f32,
    dx: f32,
    dy: f32,
    scale: f32,
    opacity: f32,
) -> El {
    let cx = fig_w * frac[0];
    let cy = fig_h * frac[1];
    let cw = (fig_w * frac[2]).max(1.0);
    let ch = (fig_h * frac[3]).max(1.0);
    el().key(key)
        .absolute(cx, cy)
        .size(cw, ch)
        .clip_rounded(radius)
        .transition(Transition::none())
        .instant_changes()
        .offset(dx, dy)
        .scale(scale)
        .opacity(opacity.clamp(0.0, 1.0))
        .inert()
        .child(el().absolute(-cx, -cy).size(fig_w, fig_h).pixels_fit(px, SurfaceFit::Fill))
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use lointain_core::config::Config;
    use rune::{App, Env, Mods, Runtime};

    fn rect_of(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .map(|e| e.rect)
    }

    fn text_of(rt: &Runtime<State>, key: &str) -> Option<String> {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .and_then(|e| e.text)
    }

    fn all_texts(rt: &Runtime<State>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    fn click_key(rt: &mut Runtime<State>, key: &str) {
        let r = rect_of(rt, key).unwrap_or_else(|| panic!("missing element {key}"));
        let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    fn welcome_runtime(size: (f32, f32), step: Step) -> Runtime<State> {
        let mut s = State::demo();
        s.welcome.seed_demo(step);
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
        let mut rt = App::new(crate::spec()).headless_runtime(size, Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        rt
    }

    #[test]
    fn welcome_renders_without_overflow_and_keeps_fixed_footer_across_all_steps() {
        wait_assets_ready();
        for size in [(1320.0, 860.0), (720.0, 480.0)] {
            let mut footer_rects: Vec<[f32; 4]> = Vec::new();
            let mut next_rects: Vec<[f32; 4]> = Vec::new();
            let mut panel_rects: Vec<[f32; 4]> = Vec::new();

            for step in Step::ALL {
                let rt = welcome_runtime(size, step);
                let card = rect_of(&rt, "welcome-card").expect("welcome-card");
                let footer = rect_of(&rt, "welcome-footer").expect("welcome-footer");
                let next = rect_of(&rt, "welcome-next").expect("welcome-next");
                let panel = rect_of(&rt, "welcome-preview-panel").expect("welcome-preview-panel");
                let fig = rect_of(&rt, "welcome-preview-card").expect("welcome-preview-card");

                assert!(
                    card[0] >= -0.5 && card[0] + card[2] <= size.0 + 0.5 && card[1] >= -0.5 && card[1] + card[3] <= size.1 + 0.5,
                    "{step:?} {size:?}: card {card:?} overflows window"
                );
                assert!(
                    next[1] + next[3] <= size.1 + 0.5,
                    "{step:?} {size:?}: next button {next:?} clipped below window height {}",
                    size.1
                );
                assert!(
                    fig[2] > 100.0 && fig[3] > 80.0 && (fig[2] / fig[3] - 1.25).abs() < 0.05,
                    "{step:?} {size:?}: preview card must keep 5:4 aspect ratio, got {fig:?}"
                );
                footer_rects.push(footer);
                next_rects.push(next);
                panel_rects.push(panel);
            }

            // Fixed footer invariant: zero movement between Welcome, Make it yours, and Ready to browse.
            for idx in 1..Step::ALL.len() {
                for axis in 0..4 {
                    assert!(
                        (footer_rects[idx][axis] - footer_rects[0][axis]).abs() < 0.5,
                        "{size:?}: footer moved at step {idx}: {:?} vs {:?}",
                        footer_rects[idx],
                        footer_rects[0]
                    );
                    assert!(
                        (next_rects[idx][axis] - next_rects[0][axis]).abs() < 0.5,
                        "{size:?}: Continue/Start browsing button moved at step {idx}: {:?} vs {:?}",
                        next_rects[idx],
                        next_rects[0]
                    );
                    assert!(
                        (panel_rects[idx][axis] - panel_rects[0][axis]).abs() < 0.5,
                        "{size:?}: photographic Alps panel shifted at step {idx}: {:?} vs {:?}",
                        panel_rects[idx],
                        panel_rects[0]
                    );
                }
            }
        }
    }

    #[test]
    fn step1_interactive_demos_switch_via_click_and_keyboard_and_update_tip() {
        let mut rt = welcome_runtime((1320.0, 860.0), Step::Welcome);
        assert_eq!(rt.state.welcome.demo, DemoView::Command);
        assert!(all_texts(&rt).iter().any(|t| t.contains("search, open a tab or find a command")));

        click_key(&mut rt, "welcome-demo-sidebar");
        assert_eq!(rt.state.welcome.demo, DemoView::Sidebar);
        assert!(rt.state.welcome.reveal.is_some_and(|r| r.kind == RevealKind::Sidebar));
        assert!(all_texts(&rt).iter().any(|t| t.contains("Pin a tab")));

        click_key(&mut rt, "welcome-demo-split");
        assert_eq!(rt.state.welcome.demo, DemoView::Split);
        assert!(rt.state.welcome.reveal.is_some_and(|r| r.kind == RevealKind::Split));
        assert!(all_texts(&rt).iter().any(|t| t.contains("Drag a tab")));

        // Keyboard number shortcuts and arrows switch demos cleanly.
        rt.key(KeyEvent { key: Key::Text("1".into()), mods: Mods::default() });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.welcome.demo, DemoView::Command);

        rt.key(KeyEvent { key: Key::Down, mods: Mods::default() });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.welcome.demo, DemoView::Sidebar);
    }

    #[test]
    fn step2_persists_real_search_and_7_swatches_with_neutral_grey_default() {
        let dir = std::env::temp_dir().join(format!("lointain-welcome-persist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        crate::files::ensure_defaults(&dir);

        let mut s = State::demo();
        s.dir = dir.clone();
        s.open_welcome();
        s.welcome.scanned_browsers = true;
        s.welcome.step = Step::MakeItYours;
        s.welcome.reveal = None;
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
        let mut rt = App::new(crate::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(0.0);

        // Neutral Grey is default and all 7 swatches are mounted in SWATCH_ORDER with accessible labels.
        assert_eq!(text_of(&rt, "welcome-colour-name").as_deref(), Some("Grey"));
        assert!(rect_of(&rt, "welcome-preview-wash").is_none(), "Grey default must not tint sidebar");
        for &i in &SWATCH_ORDER {
            let key = format!("welcome-swatch-{i}");
            let el = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key.as_str())).expect(&key);
            assert_eq!(el.label.as_deref(), Some(SWATCHES[i]));
        }

        // Clicking Blue swatch updates Personal Space, marks session dirty (saved by poll), and tints preview wash.
        click_key(&mut rt, "welcome-swatch-0");
        assert_eq!(rt.state.b.space(personal_space_id(&rt.state)).unwrap().hue, 0);
        assert_eq!(text_of(&rt, "welcome-colour-name").as_deref(), Some("Blue"));
        // Step through wash transition to settled state.
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rect_of(&rt, "welcome-preview-wash").is_some(), "Blue swatch must tint preview sidebar");

        // Opening Search Engine dropdown and choosing Kagi updates config & writes config.toml.
        click_key(&mut rt, "welcome-search-picker");
        assert!(rect_of(&rt, "welcome-search-menu").is_some());
        for preset in SEARCH_PRESETS {
            let key = format!("welcome-search-{}", preset.name.to_ascii_lowercase());
            let el = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key.as_str())).expect(&key);
            assert_eq!(el.label.as_deref(), Some(preset.name));
        }
        click_key(&mut rt, "welcome-search-kagi");
        assert_eq!(rt.state.config.search.name, "Kagi");
        let saved = Config::parse(&std::fs::read_to_string(dir.join("config.toml")).unwrap()).unwrap();
        assert_eq!(saved.search.name, "Kagi");
        assert_eq!(saved.search.url, "https://kagi.com/search?q={}");

        // Advance to Step 3: summary reflects Kagi + Blue truthfully.
        click_key(&mut rt, "welcome-next");
        assert_eq!(rt.state.welcome.step, Step::Ready);
        let texts = all_texts(&rt);
        assert!(texts.iter().any(|t| t == "Kagi"));
        assert!(texts.iter().any(|t| t == "Blue"));

        // Finish writes `.welcome-done` and closes onboarding.
        click_key(&mut rt, "welcome-next");
        assert!(!rt.state.welcome.open);
        for _ in 0..50 {
            if dir.join(".welcome-done").exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(dir.join(".welcome-done").exists(), "finishing welcome must persist .welcome-done");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn real_import_succeeds_from_temp_profile_and_errors_are_never_simulated_as_success() {
        let dir = std::env::temp_dir().join(format!("lointain-welcome-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let profile = dir.join("chrome-profile");
        std::fs::create_dir_all(&profile).unwrap();
        let bookmarks_json = r#"{
            "roots": {
                "bookmark_bar": {
                    "type": "folder",
                    "children": [
                        { "type": "url", "name": "Rust Lang", "url": "https://www.rust-lang.org/" },
                        { "type": "url", "name": "Lointain Docs", "url": "https://example.com/docs" }
                    ]
                }
            }
        }"#;
        std::fs::write(profile.join("Bookmarks"), bookmarks_json).unwrap();

        // Hold a real bundle until after the last step to exercise a slow worker.
        let mut late = welcome_runtime((1320.0, 860.0), Step::Ready);
        let kind = BrowserKind::Chrome;
        late.state.welcome.import_state.insert(kind, ImportState::Running);
        let sender = late.state.welcome.add_job();
        click_key(&mut late, "welcome-next");
        assert!(!late.state.welcome.open);
        late.frame(0.15);
        sender.send(BgMessage::Imported {
            kind,
            bookmarks_only: false,
            result: migrate::import_browser(kind, &profile),
        }).unwrap();
        drop(sender);
        late.frame(0.15);
        assert!(late.state.history.iter().any(|h| h.url == "https://www.rust-lang.org/"));
        assert!(late.state.welcome.bg_jobs.is_empty());

        // 1. Preview mode (/nonexistent) MUST NOT simulate import or default-browser success.
        let mut preview_rt = welcome_runtime((1320.0, 860.0), Step::MakeItYours);
        click_key(&mut preview_rt, "welcome-import-btn");
        assert!(
            matches!(preview_rt.state.welcome.import_state.get(&BrowserKind::Chrome), Some(ImportState::Failed(_))),
            "preview mode must never simulate a successful import"
        );
        click_key(&mut preview_rt, "welcome-next"); // -> Ready
        let before_status = preview_rt.state.welcome.default_browser.clone();
        click_key(&mut preview_rt, "welcome-set-default");
        assert_eq!(
            preview_rt.state.welcome.default_browser, before_status,
            "preview mode must never simulate becoming default browser"
        );
        assert!(preview_rt.state.welcome.default_feedback.is_some());

        // 2. Real profile on disk performs actual off-thread import, applies to model, and shows on Ready.
        let mut s = State::demo();
        s.dir = dir.clone();
        s.open_welcome();
        s.welcome.step = Step::MakeItYours;
        s.welcome.scanned_browsers = true;
        s.welcome.browsers = vec![
            DetectedBrowser {
                kind: BrowserKind::Chrome,
                installed: true,
                profile_path: Some(profile.clone()),
                needs_permission: false,
                note: "Bookmarks ready".into(),
            },
            DetectedBrowser {
                kind: BrowserKind::Firefox,
                installed: false,
                profile_path: None,
                needs_permission: false,
                note: "Not found on this Mac".into(),
            },
        ];
        s.welcome.selected_source = BrowserKind::Chrome;
        s.welcome.reveal = None;
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
        let mut rt = App::new(crate::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(0.0);

        click_key(&mut rt, "welcome-import-btn");
        for _ in 0..100 {
            rt.frame(0.02);
            if matches!(rt.state.welcome.import_state.get(&BrowserKind::Chrome), Some(ImportState::Done { .. })) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        match rt.state.welcome.import_state.get(&BrowserKind::Chrome) {
            Some(ImportState::Done { summary, bookmarks_only }) => {
                assert_eq!(summary.bookmarks_added, 2);
                assert!(!bookmarks_only);
            }
            other => panic!("expected real import Done, got {other:?}"),
        }
        assert!(rt.state.history.iter().any(|h| h.url == "https://www.rust-lang.org/"));

        // Ready step shows Imported from Chrome.
        click_key(&mut rt, "welcome-next");
        assert!(rect_of(&rt, "welcome-summary-imported").is_some());

        // Attempting import on uninstalled Firefox reports Failed honestly.
        click_key(&mut rt, "welcome-back");
        rt.state.welcome.selected_source = BrowserKind::Firefox;
        rt.frame(1.0 / 60.0);
        click_key(&mut rt, "welcome-import-btn");
        assert!(matches!(
            rt.state.welcome.import_state.get(&BrowserKind::Firefox),
            Some(ImportState::Failed(_))
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reveal_motion_progresses_then_settles_with_zero_idle_redraws_and_respects_reduced_motion() {
        wait_assets_ready();

        // 1. Normal motion: reveal runs ~360–400ms, then settles cleanly with zero idle redraws.
        let mut rt = welcome_runtime((1320.0, 860.0), Step::Welcome);
        click_key(&mut rt, "welcome-demo-split");
        assert!(rt.state.welcome.reveal.is_some());

        // Mid-motion frame (~120ms): reveal layers exist and animation is still active.
        for _ in 0..7 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.state.welcome.reveal.is_some(), "reveal should still be running at ~120ms");
        assert!(
            rect_of(&rt, "welcome-reveal-split-pane").is_some(),
            "split reveal pane must render during active transition"
        );

        // Advance past 400ms so both split reveal (380ms) and Alps parallax (400ms) settle.
        for _ in 0..40 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.state.welcome.reveal.is_none(), "one-shot reveal must clear after 400ms");
        assert!(rect_of(&rt, "welcome-reveal-split-pane").is_none(), "transient reveal layers must unmount");

        // Zero idle redraws once settled.
        crate::UI_PERF.with(|g| *g.borrow_mut() = None);
        for _ in 0..120 {
            assert!(!rt.frame(1.0 / 120.0), "settled onboarding must not animate");
        }
        let (polls, redraws) = crate::UI_PERF.with(|g| {
            let p = g.borrow();
            let p = p.as_ref().expect("polls ran");
            (p.polls, p.redraws)
        });
        assert_eq!(polls, 120);
        assert_eq!(redraws, 0, "settled onboarding must ask for zero idle redraws");

        // 2. Reduced motion: switching demos and steps snaps immediately with zero motion frames.
        let mut rm_rt = welcome_runtime((1320.0, 860.0), Step::Welcome);
        rm_rt.set_system_reduced_motion(true);
        rm_rt.frame(1.0 / 60.0);
        click_key(&mut rm_rt, "welcome-demo-sidebar");
        assert!(rm_rt.state.welcome.reveal.is_none(), "reduced motion must not start reveal animation");
        assert!(rect_of(&rm_rt, "welcome-reveal-sidebar").is_none());
        for _ in 0..30 {
            assert!(!rm_rt.frame(1.0 / 60.0), "reduced motion must stay completely still");
        }
    }

    #[test]
    fn skip_setup_and_keyboard_navigation_work_end_to_end() {
        let mut rt = welcome_runtime((1320.0, 860.0), Step::Welcome);
        // Enter advances Welcome -> Make it yours -> Ready -> finishes.
        rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.welcome.step, Step::MakeItYours);

        // Cmd+Left steps back to Welcome.
        rt.key(KeyEvent { key: Key::Left, mods: Mods { cmd: true, ..Default::default() } });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.welcome.step, Step::Welcome);

        // Skip setup closes onboarding immediately.
        click_key(&mut rt, "welcome-skip");
        assert!(!rt.state.welcome.open);
    }

    #[test]
    fn alps_backdrop_filter_desaturates_and_applies_top_alpha_ramp() {
        let mut rgba = [
            255u8, 0, 0, 255, // y = 0 (top: alpha ~ 85)
            255, 0, 0, 255,   // y = 1 (50%: alpha ~ 197)
            255, 0, 0, 255,   // y = 2 (100% >= 73%: alpha = 255)
        ];
        apply_alps_backdrop_filter(&mut rgba, 1, 3);
        assert!((i32::from(rgba[3]) - 85).abs() <= 2, "top alpha got {}", rgba[3]);
        assert!(rgba[7] > rgba[3] && rgba[7] < 255, "mid alpha got {}", rgba[7]);
        assert_eq!(rgba[11], 255, "bottom alpha must reach 255");
        // Desaturated red keeps R > G == B.
        assert!(rgba[0] < 255 && rgba[0] > rgba[1] && rgba[1] == rgba[2]);
    }
}
