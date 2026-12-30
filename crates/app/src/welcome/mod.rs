//! First-run Welcome & Setup flow (`lointain` onboarding).
//!
//! 4-step Air Refined native Rune onboarding:
//! 1. Welcome — interactive Command bar, Sidebar, and Split view demonstrations
//! 2. Make it yours — real search engine, 7 Personal Space swatches (neutral Grey default),
//!    and optional real browser bookmarks/history import
//! 3. Your agent — Claude Code or Codex, whether it is on this Mac and signed in, and the one thing
//!    left to do, in Terminal (`lointain_core::agent_setup`); not there while "Ask your agent" is off
//! 4. Ready to browse — live setup summary, a password manager to get, and explicit native macOS default-browser action
//!
//! Layout invariants:
//! - Fixed footer with zero button movement across all steps (both desktop & 720×480).
//! - The website's paintings beside the words, one for each step and the night lake for a dark Mac, with subtle
//!   one-shot 320–400ms reveal + parallax motion, full reduced-motion support, and zero idle redraws.
//! - Zero simulated successes for browser import, the agent or macOS default browser changes.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex, Once, OnceLock};
use std::time::Duration;

use lointain_core::SpaceColor;
use lointain_core::agent_row::Provider;
use lointain_core::agent_setup::{Found, Need, Setup};
use lointain_core::config_edit::SEARCH_PRESETS;
use lointain_core::import::{BrowserKind, ImportBundle, ImportSummary, apply_import};
use lointain_core::theme::DEFAULT_SPACE_HUE;
use lointain_ui::wizard::{Move, move_for_key};
use rune::{
    Color, Cursor, El, ImageCache, Key, KeyEvent, Pixels, SurfaceFit, Transition, Tx, col, el, icon,
    row, spacer, text,
};

use crate::appearance::{SWATCH_ORDER, SWATCHES};
use crate::default_browser::{self, DefaultBrowserStatus};
use crate::icons;
use crate::look::{Look, color, mix_oklab};
use crate::migrate::{self, DetectedBrowser};
use crate::state::State;

mod night;
mod view;

pub(crate) use view::{agent_button, agent_needs, agent_note, agent_say};
pub use view::view;

// ---- Bundled onboarding pictures ---------------------------------------------------------------

const PREVIEW_COMMAND_JPG: &[u8] = include_bytes!("../../assets/welcome/Command.jpg");
const PREVIEW_ACTIVE_JPG: &[u8] = include_bytes!("../../assets/welcome/Active.jpg");
const PREVIEW_SPLIT_JPG: &[u8] = include_bytes!("../../assets/welcome/Split.jpg");
const PREVIEW_PERSONAL_JPG: &[u8] = include_bytes!("../../assets/welcome/Personal.jpg");
const PREVIEW_AGENT_JPG: &[u8] = include_bytes!("../../assets/welcome/Agent.jpg");
/// The same with Codex's mark.
const PREVIEW_CODEX_JPG: &[u8] = include_bytes!("../../assets/welcome/Agent-codex.jpg");
/// The website’s paintings (`site/horizon/landscapes.webp`), one for each part of the day, cut so their land shows over the browser.
const FAR_DAWN_JPG: &[u8] = include_bytes!("../../assets/welcome/far-dawn.jpg");
const FAR_ALPS_JPG: &[u8] = include_bytes!("../../assets/welcome/far-alps.jpg");
const FAR_COAST_JPG: &[u8] = include_bytes!("../../assets/welcome/far-coast.jpg");
const FAR_NIGHT_JPG: &[u8] = include_bytes!("../../assets/welcome/far-night.jpg");

/// Display order for import browser choices matching `design.html`.
const IMPORT_BROWSER_ORDER: [BrowserKind; 6] = [
    BrowserKind::Chrome,
    BrowserKind::Safari,
    BrowserKind::Arc,
    BrowserKind::Brave,
    BrowserKind::Firefox,
    BrowserKind::Search,
];

// ---- Steps, interactive demo views & one-shot motion --------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Welcome,
    MakeItYours,
    Agent,
    Ready,
}

impl Step {
    pub const ALL: [Step; 4] = [Step::Welcome, Step::MakeItYours, Step::Agent, Step::Ready];

    /// The steps offered: the agent's only while it can be asked (`agent`).
    pub fn offered(agent: bool) -> impl Iterator<Item = Step> {
        Self::ALL.into_iter().filter(move |s| agent || *s != Step::Agent)
    }

    pub fn label(self) -> &'static str {
        match self {
            Step::Welcome => "Welcome",
            Step::MakeItYours => "Make it yours",
            Step::Agent => "Your agent",
            Step::Ready => "Start browsing",
        }
    }
}

/// The password managers the last step offers: Lointain saves no passwords by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasswordManager {
    Bitwarden,
    OnePassword,
}

impl PasswordManager {
    pub const ALL: [PasswordManager; 2] = [PasswordManager::Bitwarden, PasswordManager::OnePassword];

    pub fn name(self) -> &'static str {
        match self {
            PasswordManager::Bitwarden => "Bitwarden",
            PasswordManager::OnePassword => "1Password",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            PasswordManager::Bitwarden => "bitwarden",
            PasswordManager::OnePassword => "1password",
        }
    }

    /// Its own page in the Chrome Web Store, by the extension's id.
    pub fn store_page(self) -> &'static str {
        match self {
            PasswordManager::Bitwarden => "https://chromewebstore.google.com/detail/bitwarden-password-manage/nngceckbapebfimnlniiiahkandclblb",
            PasswordManager::OnePassword => "https://chromewebstore.google.com/detail/1password-password-manage/aeblfdkhhhdcdjpifhhbdiojplfjncoa",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DemoView {
    #[default]
    Command,
    Sidebar,
    Split,
    /// Handing a task to the person's own agent (⌥↵ in the bar).
    Agent,
}

impl DemoView {
    pub const ALL: [DemoView; 4] = [DemoView::Command, DemoView::Sidebar, DemoView::Split, DemoView::Agent];

    pub fn id(self) -> &'static str {
        match self {
            DemoView::Command => "command",
            DemoView::Sidebar => "sidebar",
            DemoView::Split => "split",
            DemoView::Agent => "agent",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            DemoView::Command => "Search or run a command",
            DemoView::Sidebar => "Keep tabs in the sidebar",
            DemoView::Split => "Read two pages side by side",
            DemoView::Agent => "Ask your agent",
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
            DemoView::Agent => "You can set it up in a moment.".into(),
        }
    }

    /// The one `delta` places along among the `count` offered ones.
    fn cycle(self, delta: isize, count: usize) -> Self {
        let idx = Self::ALL.iter().position(|d| *d == self).unwrap_or(0) as isize;
        Self::ALL[(idx + delta).rem_euclid(count as isize) as usize]
    }
}

/// What statement the welcome makes about the person's own agent, wherever it offers it.
pub const AGENT_STATEMENT: &str = "Type a task and press ⌥↵ to hand it to your own agent. It works in your Space, with the accounts you are signed in to there. It can read and act on those pages, and send what it reads to other sites. It is told to ask before it pays, books or sends.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevealKind {
    Command,
    Sidebar,
    Split,
    StepCard,
}

impl RevealKind {
    /// Duration of the preview reveal in seconds (320–380ms, paired with 400ms backdrop parallax).
    pub fn duration_secs(self) -> f64 {
        match self {
            RevealKind::Command => 0.36,
            RevealKind::Sidebar => 0.32,
            RevealKind::Split => 0.38,
            RevealKind::StepCard => 0.36,
        }
    }
}

/// Duration of the subtle backdrop parallax settling alongside every reveal (`400ms`).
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportState {
    Idle,
    Running,
    /// `unread` is what the browser has but could not be read.
    Done { summary: ImportSummary, bookmarks_only: bool, unread: Vec<&'static str> },
    Failed(String),
}

enum BgMessage {
    Detected(Vec<DetectedBrowser>),
    Imported { kind: BrowserKind, bookmarks_only: bool, result: Result<ImportBundle, String> },
    DefaultBrowser(DefaultBrowserStatus, Option<(String, bool)>),
    /// The default browser read again while macOS's own prompt is up.
    DefaultRecheck(DefaultBrowserStatus),
    /// What a look at an agent of the person's found.
    Agent(Provider, Found),
}

/// macOS asks the person to confirm and never says what they chose, so the last step reads the
/// default again every second, for at most three minutes.
const CONFIRM_EVERY: f64 = 1.0;
const CONFIRM_FOR: f64 = 180.0;
const NOW_DEFAULT: &str = "Lointain is now your default browser.";

/// Waiting for the person to answer macOS's prompt. Both times are NaN until the first poll.
#[derive(Clone, Copy)]
struct ConfirmWait {
    next: f64,
    until: f64,
}

pub struct WelcomeState {
    pub open: bool,
    pub step: Step,
    pub demo: DemoView,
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
    /// The person's agent: what is known of it, and the wait for them in Terminal.
    pub agent: Setup,
    /// Which agent that is. When another is chosen, what was known is forgotten ([`follow_agent`]).
    pub(crate) agent_is: Provider,
    /// The person said which agent it is to be. Until then the agent's step asks, and goes no further.
    pub(crate) agent_chosen: bool,
    /// What each agent last said, shown when it is chosen again until it answers anew.
    agents_said: [Option<Found>; 2],
    /// Why Terminal could not be opened for it.
    pub agent_trouble: Option<&'static str>,
    /// The password manager whose store page opens as the setup ends.
    pub password_manager: Option<PasswordManager>,
    confirm_wait: Option<ConfirmWait>,
    bg_jobs: Vec<Receiver<BgMessage>>,
}

impl Default for WelcomeState {
    fn default() -> Self {
        Self {
            open: false,
            step: Step::Welcome,
            demo: DemoView::Command,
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
            agent: Setup::default(),
            agent_is: Provider::Claude,
            agent_chosen: true,
            agents_said: [None; 2],
            agent_trouble: None,
            password_manager: None,
            confirm_wait: None,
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
            DetectedBrowser {
                kind: BrowserKind::Search,
                installed: true,
                profile_path: None,
                needs_permission: false,
                note: "Bookmarks and history ready".into(),
            },
        ];
        self.checked_default_browser = true;
        self.default_browser = DefaultBrowserStatus::Other { current_name: Some("Safari".into()) };
        self.default_busy = false;
        self.default_feedback = None;
        self.agent = Setup::seeded(Some(Found::Ready), false);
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
                let t_far = (r.elapsed / PARALLAX_SECS).clamp(0.0, 1.0) as f32;
                (ease_onboarding(t_scene), ease_onboarding(t_far))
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
    /// The browser at night, from its picture by day.
    Night(&'static night::Picture),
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
    if let AssetTransform::Night(picture) = transform {
        night::turn(picture, &mut rgba, w as usize, h as usize);
    }
    let mip_guard = guard.take().expect("ready guard held");
    let mip_cache = ImageCache::new(Arc::new(move || mark_ready(&mip_guard.0)));
    if mip_cache.try_rgba_into(&target, w, h, rgba).is_err() {
        mark_ready(&ready);
    }
}

fn asset_command(night: bool) -> &'static Pixels {
    static CELLS: [OnceLock<ImageLoader>; 2] = [const { OnceLock::new() }; 2];
    let transform = if night { AssetTransform::Night(&night::COMMAND) } else { AssetTransform::None };
    CELLS[usize::from(night)].get_or_init(|| ImageLoader::new("command", PREVIEW_COMMAND_JPG, transform)).pixels()
}

fn asset_active(night: bool) -> &'static Pixels {
    static CELLS: [OnceLock<ImageLoader>; 2] = [const { OnceLock::new() }; 2];
    let transform = if night { AssetTransform::Night(&night::ACTIVE) } else { AssetTransform::None };
    CELLS[usize::from(night)].get_or_init(|| ImageLoader::new("active", PREVIEW_ACTIVE_JPG, transform)).pixels()
}

fn asset_split(night: bool) -> &'static Pixels {
    static CELLS: [OnceLock<ImageLoader>; 2] = [const { OnceLock::new() }; 2];
    let transform = if night { AssetTransform::Night(&night::SPLIT) } else { AssetTransform::None };
    CELLS[usize::from(night)].get_or_init(|| ImageLoader::new("split", PREVIEW_SPLIT_JPG, transform)).pixels()
}

fn asset_agent(agent: Provider, night: bool) -> &'static Pixels {
    static CELLS: [[OnceLock<ImageLoader>; 2]; 2] = [const { [const { OnceLock::new() }; 2] }; 2];
    let transform = if night { AssetTransform::Night(&night::AGENT) } else { AssetTransform::None };
    let (name, jpg) = match agent {
        Provider::Claude => ("agent", PREVIEW_AGENT_JPG),
        Provider::Codex => ("agent-codex", PREVIEW_CODEX_JPG),
    };
    CELLS[usize::from(agent == Provider::Codex)][usize::from(night)].get_or_init(|| ImageLoader::new(name, jpg, transform)).pixels()
}

fn asset_personal(night: bool) -> &'static Pixels {
    static CELLS: [OnceLock<ImageLoader>; 2] = [const { OnceLock::new() }; 2];
    let transform = if night { AssetTransform::Night(&night::PERSONAL) } else { AssetTransform::None };
    CELLS[usize::from(night)].get_or_init(|| ImageLoader::new("personal", PREVIEW_PERSONAL_JPG, transform)).pixels()
}

/// The far landscape of a step: a day from its dawn to its night, which on a dark Mac is there from
/// the start.
fn asset_far(step: Step, night: bool) -> &'static Pixels {
    static CELLS: [OnceLock<ImageLoader>; 4] = [const { OnceLock::new() }; 4];
    let (i, name, bytes) = match step {
        _ if night => (3, "far-night", FAR_NIGHT_JPG),
        Step::Welcome => (0, "far-dawn", FAR_DAWN_JPG),
        // The calmest of them, beside the colour that is being picked.
        Step::MakeItYours => (1, "far-alps", FAR_ALPS_JPG),
        Step::Agent => (2, "far-coast", FAR_COAST_JPG),
        Step::Ready => (3, "far-night", FAR_NIGHT_JPG),
    };
    CELLS[i].get_or_init(|| ImageLoader::new(name, bytes, AssetTransform::None)).pixels()
}

/// Ensures all onboarding assets finish decoding (used in deterministic tests).
#[cfg(test)]
pub(crate) fn wait_assets_ready() {
    let _ = (asset_command(false), asset_active(false), asset_split(false), asset_agent(Provider::Claude, false), asset_agent(Provider::Codex, false), asset_personal(false));
    for step in Step::ALL {
        let _ = asset_far(step, false);
    }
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
        if s.theme.dark() {
            return crate::look::Look::new(&s.theme, &hex).wash.alpha(0.55);
        }
        // Visually matches `mix-blend-mode: multiply` with `#{hex}66` over `#F3F3F2`.
        color(&hex).alpha(0.36)
    }
}

impl State {
    /// Opens the welcome & setup flow at Step 1 (Welcome).
    pub fn open_welcome(&mut self) {
        self.peek.hide_now();
        self.close_appearance_picker();
        self.welcome.open = true;
        self.welcome.step = Step::Welcome;
        self.welcome.demo = DemoView::Command;
        // What it knew may be long past: a sign-out since then would still read as ready.
        self.welcome.agent = Setup::default();
        self.welcome.agents_said = [None; 2];
        // Asked the first time. Later the choice made then, or in Settings, is there to change.
        self.welcome.agent_chosen = self.dir.join(".welcome-done").exists();
        self.welcome.agent_trouble = None;
        self.open_menu.close();
        self.welcome.trigger_reveal(RevealKind::Command);
        self.engine.send(lointain_engine::Command::ClosePopover);
        self.engine.send(lointain_engine::Command::FocusUi);
    }

    /// Closes the welcome flow, persists `.welcome-done`, and returns to the browser.
    pub fn finish_welcome(&mut self) {
        self.welcome.open = false;
        self.open_menu.close();
        self.welcome.reveal = None;
        self.welcome.wash_anim = None;
        self.welcome.agent.leave();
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

    // 1. Step one-shot reveal + backdrop parallax motion (320–400ms, never loops).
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

    // 2. While macOS's default-browser prompt is up, read the default again now and then.
    poll_confirm_wait(s, clock, tx);

    changed |= poll_agent(s, clock, tx);

    // 3. Drain any active off-thread jobs (browser detection, import, the agent, default-browser).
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
        let was_ready = s.welcome.agent.ready();
        for msg in msgs {
            changed |= apply_bg_message(s, msg);
        }
        // The button that had the keys is gone: they go to Continue, not to its neighbour, Back.
        if s.welcome.open && s.welcome.step == Step::Agent && s.welcome.agent_chosen && s.welcome.agent.ready() && !was_ready {
            tx.focus("welcome-next", false);
        }
    }

    changed
}

fn poll_confirm_wait(s: &mut State, clock: f64, tx: &mut Tx) {
    if !s.welcome.open || s.welcome.step != Step::Ready {
        return;
    }
    let Some(mut wait) = s.welcome.confirm_wait else { return };
    if wait.until.is_nan() {
        wait = ConfirmWait { next: clock + CONFIRM_EVERY, until: clock + CONFIRM_FOR };
    }
    if clock >= wait.until {
        s.welcome.confirm_wait = None;
        return;
    }
    if clock >= wait.next {
        wait.next = clock + CONFIRM_EVERY;
        let sender = s.welcome.add_job();
        std::thread::spawn(move || {
            let _ = sender.send(BgMessage::DefaultRecheck(default_browser::check_status()));
        });
    }
    s.welcome.confirm_wait = Some(wait);
    tx.wake_after(Duration::from_secs_f64(wait.next - clock));
}

/// While the person is in Terminal for their agent, looks at it again now and then.
fn poll_agent(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    if !s.welcome.open && !crate::settings::agent::shown(s) {
        return false;
    }
    if follow_agent(s) {
        look_at_agent(s);
        return true;
    }
    let tick = s.welcome.agent.tick(clock);
    if tick.look {
        start_agent_look(s, s.welcome.agent_is);
    }
    if let Some(wake) = tick.wake {
        tx.wake_after(Duration::from_secs_f64(wake));
    }
    tick.changed
}

/// Maps the macOS default browser display name to a supported `BrowserKind` when importable.
fn default_browser_kind(status: &DefaultBrowserStatus) -> Option<BrowserKind> {
    let DefaultBrowserStatus::Other { current_name: Some(name) } = status else {
        return None;
    };
    let lower = name.trim().to_ascii_lowercase();
    if lower.contains("chrome") {
        Some(BrowserKind::Chrome)
    } else if lower == "search" || lower == "search.app" || lower.contains("search browser") || lower.contains("searchbrowser") {
        Some(BrowserKind::Search)
    } else if lower.contains("arc") {
        Some(BrowserKind::Arc)
    } else if lower.contains("safari") {
        Some(BrowserKind::Safari)
    } else if lower.contains("brave") {
        Some(BrowserKind::Brave)
    } else if lower.contains("firefox") {
        Some(BrowserKind::Firefox)
    } else {
        None
    }
}

fn pick_default_import_source(s: &mut State) {
    if s.welcome.source_picked_by_user || !s.welcome.scanned_browsers {
        return;
    }
    if let Some(def) = default_browser_kind(&s.welcome.default_browser)
        && s.welcome.browsers.iter().any(|b| b.kind == def && b.installed && !b.needs_permission)
    {
        s.welcome.selected_source = def;
        return;
    }
    if let Some(first) = IMPORT_BROWSER_ORDER
        .iter()
        .copied()
        .find(|k| s.welcome.browsers.iter().any(|b| b.kind == *k && b.installed))
    {
        s.welcome.selected_source = first;
    }
}

/// Returns whether anything on screen changed.
fn apply_bg_message(s: &mut State, msg: BgMessage) -> bool {
    match msg {
        // An answer about the agent that was chosen before says nothing of this one.
        BgMessage::Agent(about, found) if about != s.welcome.agent_is => {
            s.welcome.agents_said[about as usize] = Some(found);
            // Its line on the page where the two stand side by side.
            return s.welcome.open && s.welcome.step == Step::Agent;
        }
        BgMessage::Agent(about, found) => {
            s.welcome.agents_said[about as usize] = Some(found);
            // A look may have found that the connected account's connection ended.
            if crate::chatgpt::pays_for(s, about) && found == Found::SignedOut {
                let dir = s.dir.clone();
                s.chatgpt.reload(&dir);
            }
            let news = s.welcome.agent.waiting() && found == Found::Ready;
            if found == Found::Ready {
                s.welcome.agent_trouble = None;
            }
            if news && s.welcome.open && s.welcome.step == Step::Agent {
                // The person is back from Terminal: the picture becomes the agent's, sliding in.
                s.welcome.trigger_reveal(RevealKind::Sidebar);
            }
            return s.welcome.agent.answered(found);
        }
        BgMessage::Detected(list) => {
            s.welcome.browsers = list;
            s.welcome.scanned_browsers = true;
            pick_default_import_source(s);
        }
        BgMessage::Imported { kind, bookmarks_only, result } => match result {
            Ok(bundle) => {
                let space = personal_space_id(s);
                // Search Browser carries explicit pins in `pins.json`, so never invent pins from
                // ordinary bookmarks; for other browsers, don't invent extra pins on retry.
                let has_pins_already = s.b.space(space).is_some_and(|sp| !sp.pinned.is_empty());
                let max_pins = if kind == BrowserKind::Search || has_pins_already { 0 } else { 4 };
                let (summary, pages) = apply_import(&mut s.b, space, &bundle, max_pins);
                s.import_history(pages);
                s.dirty = true;
                s.welcome.last_imported = Some(kind);
                s.welcome.import_state.insert(kind, ImportState::Done { summary, bookmarks_only, unread: bundle.unread });
            }
            Err(err) => {
                s.welcome.import_state.insert(kind, ImportState::Failed(err));
            }
        },
        BgMessage::DefaultBrowser(status, feedback) => {
            let asked = matches!(feedback, Some((_, false))) && matches!(status, DefaultBrowserStatus::Other { .. });
            s.welcome.confirm_wait = asked.then_some(ConfirmWait { next: f64::NAN, until: f64::NAN });
            s.welcome.default_busy = false;
            s.welcome.default_browser = status;
            s.welcome.checked_default_browser = true;
            pick_default_import_source(s);
            if feedback.is_some() {
                s.welcome.default_feedback = feedback;
            }
        }
        BgMessage::DefaultRecheck(status) => {
            // Only the switch itself is news; an answer that comes after the wait ended is not.
            if s.welcome.confirm_wait.is_none() || status != DefaultBrowserStatus::IsDefault {
                return false;
            }
            s.welcome.confirm_wait = None;
            s.welcome.default_browser = status;
            s.welcome.default_feedback = Some((NOW_DEFAULT.into(), false));
        }
    }
    true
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
    s.open_menu.close();
    if step == Step::MakeItYours && !s.welcome.scanned_browsers && s.dir.as_os_str() != "/nonexistent" {
        start_browser_scan(s);
    }
    if matches!(step, Step::MakeItYours | Step::Ready) && !s.welcome.checked_default_browser && s.dir.as_os_str() != "/nonexistent" {
        start_default_browser_check(s);
    }
    // From a step early, so the agent's own step opens with the answer; and each time, because a
    // sign-in or a sign-out happens elsewhere.
    if step != Step::Welcome {
        if s.config().agents.ask {
            look_at_agent(s);
        }
    }
    if prev != step {
        let kind = match step {
            Step::Welcome => reveal_for_demo(s.welcome.demo),
            Step::MakeItYours | Step::Agent | Step::Ready => RevealKind::StepCard,
        };
        s.welcome.trigger_reveal(kind);
    }
    commit_motion(s, tx);
}

/// The steps the wizard goes through. The agent's stays for as long as it is on screen, when the
/// setting goes off meanwhile (config.toml is read again as it changes).
fn steps(s: &State) -> impl Iterator<Item = Step> + use<> {
    Step::offered(s.config().agents.ask || s.welcome.step == Step::Agent)
}

/// Where the step on screen is among them, and how many they are.
fn step_at(s: &State) -> (usize, usize) {
    (steps(s).position(|x| x == s.welcome.step).unwrap_or(0), steps(s).count())
}

/// What the person asked the wizard for.
fn go(s: &mut State, what: Move, tx: &mut Tx) {
    match what {
        Move::To(i) => {
            let Some(step) = steps(s).nth(i) else { return };
            // Past the agent's step only once one is chosen: until then every way on leads there.
            let asks = !s.welcome.agent_chosen && steps(s).any(|x| x == Step::Agent);
            let step = if asks && step == Step::Ready { Step::Agent } else { step };
            if step != s.welcome.step || !asks {
                go_step(s, step, tx);
            }
        }
        // At either end the key is taken, and nothing moves.
        Move::Stay => {}
        Move::Finish | Move::Skip => {
            let get = s.welcome.password_manager.take().filter(|_| what == Move::Finish);
            s.finish_welcome();
            if let Some(manager) = get {
                crate::settings::open_store(s, manager.store_page());
            }
            tx.animated();
        }
    }
}

/// How many demonstrations are offered: the agent's only while it can be asked.
fn demos(s: &State) -> usize {
    if s.config().agents.ask { DemoView::ALL.len() } else { DemoView::ALL.len() - 1 }
}

fn reveal_for_demo(demo: DemoView) -> RevealKind {
    match demo {
        DemoView::Command => RevealKind::Command,
        DemoView::Sidebar => RevealKind::Sidebar,
        DemoView::Split => RevealKind::Split,
        DemoView::Agent => RevealKind::Sidebar,
    }
}

fn select_demo(s: &mut State, demo: DemoView, tx: &mut Tx) {
    s.welcome.demo = demo;
    s.welcome.trigger_reveal(reveal_for_demo(demo));
    commit_motion(s, tx);
}

/// Lointain has the keys again: the person may have set their agent up meanwhile.
pub(crate) fn came_back(s: &mut State) {
    if s.welcome.open && s.config().agents.ask && matches!(s.welcome.step, Step::Agent | Step::Ready) || crate::settings::agent::shown(s) {
        look_at_agent(s);
    }
}

/// ↑ and ↓ on the agent's step: the other one, or the first and the last while none is chosen.
fn agent_beside(s: &State, down: bool) -> Provider {
    match s.welcome.agent_chosen {
        true => s.welcome.agent_is.other(),
        false if down => Provider::ALL[0],
        false => Provider::ALL[1],
    }
}

/// Looks at the person's agent unless a look is under way. Previews and tests have no agent.
pub(crate) fn look_at_agent(s: &mut State) {
    if s.tasks.starter.is_some() {
        // One may have been installed since.
        crate::agent_task::look_for_agents(s);
        follow_agent(s);
        if s.welcome.agent.look() {
            start_agent_look(s, s.welcome.agent_is);
            // Asked to choose, the person sees of both what is there.
            if s.welcome.open && !s.welcome.agent_chosen {
                start_agent_look(s, s.welcome.agent_is.other());
            }
        }
    }
}

/// Starts afresh when what is known is of another agent than the one tasks go to. Returns whether it
/// did.
fn follow_agent(s: &mut State) -> bool {
    let agent = crate::agent_task::agent(s);
    let other = std::mem::replace(&mut s.welcome.agent_is, agent) != agent;
    if other {
        s.welcome.agent = Setup::seeded(s.welcome.agents_said[agent as usize], false);
        s.welcome.agent_trouble = None;
    }
    other
}

fn start_agent_look(s: &mut State, agent: Provider) {
    let Some(starter) = &s.tasks.starter else { return };
    let program = starter.find(agent);
    let plan = crate::chatgpt::pays_for(s, agent).then(|| (s.dir.clone(), s.chatgpt.server.clone()));
    let sender = s.welcome.add_job();
    std::thread::spawn(move || {
        let _ = sender.send(BgMessage::Agent(agent, crate::agent_proc::check(agent, program, plan)));
    });
}

/// The person chose which agent their tasks go to, here or in Settings.
pub(crate) fn choose_agent(s: &mut State, program: &str) {
    s.welcome.agent_chosen = true;
    crate::settings::set_agent_program(s, program);
    follow_agent(s);
    look_at_agent(s);
}

/// The one button of the step, and of Settings → Agent: sends the person to Terminal for what is missing, and looks for it from
/// then on. What they do there is theirs; only the agent's own answer changes the step.
pub(crate) fn set_up_agent(s: &mut State, clock: f64) {
    let Some(need) = s.welcome.agent.need() else { return };
    let agent = s.welcome.agent_is;
    if need == Need::SignIn && crate::chatgpt::pays_for(s, agent) {
        return crate::chatgpt::connect(s, false);
    }
    let opened = match need {
        Need::Install => crate::agent_task::open_install(s, agent),
        Need::SignIn => crate::agent_task::open_sign_in(s, agent),
    };
    s.welcome.agent_trouble = opened.err();
    if opened.is_ok() {
        s.welcome.agent.sent(clock);
    } else {
        look_at_agent(s);
    }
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
                Some((NOW_DEFAULT.into(), false)),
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
/// - `Up`/`Down` on the agent's step choose one. While none is chosen, `Enter` presses what has the
///   focus and nothing leads past the step.
/// - `Enter` (unmodified, no open dropdown): sets the agent up while its step says something is
///   missing, else advances to the next step or finishes on the last.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.welcome.open {
        return false;
    }
    let plain = !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt;

    // An open dropdown has the keys itself: Return picks there, and steps nowhere.
    if s.open_menu.is("welcome-search") || s.open_menu.is("welcome-browser") {
        return false;
    }

    if ev.key == Key::Escape {
        return false;
    }

    if plain && s.welcome.step == Step::Agent {
        if let Key::Up | Key::Down = ev.key {
            let other = agent_beside(s, ev.key == Key::Down);
            choose_agent(s, other.key());
            tx.animated();
            return true;
        }
        if ev.key == Key::Enter && !s.welcome.agent_chosen {
            return false;
        }
    }

    // Return is the black button's, and that is the agent's while something is missing.
    if plain && ev.key == Key::Enter && view::agent_first(s) {
        if !tx.key_repeat() {
            set_up_agent(s, tx.clock());
            tx.animated();
        }
        return true;
    }

    let (at, total) = step_at(s);
    if let Some(what) = move_for_key(ev, at, total) {
        go(s, what, tx);
        return true;
    }

    if plain && s.welcome.step == Step::Welcome {
        match &ev.key {
            Key::Down => {
                let next = s.welcome.demo.cycle(1, demos(s));
                select_demo(s, next, tx);
                return true;
            }
            Key::Up => {
                let prev = s.welcome.demo.cycle(-1, demos(s));
                select_demo(s, prev, tx);
                return true;
            }
            Key::Text(t) if t == "1" => {
                select_demo(s, DemoView::Command, tx);
                return true;
            }
            Key::Text(t) if t == "4" && s.config().agents.ask => {
                select_demo(s, DemoView::Agent, tx);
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

    false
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
                let panel = rect_of(&rt, "welcome-picture").expect("welcome-picture");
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

            // Every state of the agent's step fits its page, with the footer where it was.
            let mut states: Vec<(Setup, Option<&'static str>)> = vec![(Setup::default(), None)];
            for f in [Found::NotInstalled, Found::SignedOut, Found::Unsure, Found::Ready] {
                states.extend([(Setup::seeded(Some(f), false), None), (Setup::seeded(Some(f), f != Found::Ready), None)]);
            }
            for f in [Found::Ready, Found::NotInstalled] {
                let mut s = State::demo();
                s.welcome.seed_demo(Step::Agent);
                s.welcome.agent = Setup::seeded(Some(f), false);
                s.welcome.agent_chosen = false;
                crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
                let mut rt = App::new(crate::spec()).headless_runtime(size, Env::new(true, 1.0));
                rt.frame(0.0);
                rt.frame(1.0 / 60.0);
                let (body, article) = (rect_of(&rt, "welcome-setup").unwrap(), rect_of(&rt, "welcome-article").unwrap());
                assert!(body[1] + body[3] <= article[1] + article[3] + 0.5, "asking {size:?}: {body:?} in {article:?}");
            }
            states.push((Setup::seeded(Some(Found::NotInstalled), false), Some(crate::agent_task::no_terminal_install(Provider::Claude))));
            for (agent, trouble) in states {
                let mut s = State::demo();
                s.welcome.seed_demo(Step::Agent);
                (s.welcome.agent, s.welcome.agent_trouble) = (agent.clone(), trouble);
                crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
                let mut rt = App::new(crate::spec()).headless_runtime(size, Env::new(true, 1.0));
                rt.frame(0.0);
                rt.frame(1.0 / 60.0);
                let (body, article) = (rect_of(&rt, "welcome-setup").unwrap(), rect_of(&rt, "welcome-article").unwrap());
                assert!(body[1] + body[3] <= article[1] + article[3] + 0.5, "{agent:?} {size:?}: {body:?} in {article:?}");
                assert_eq!(rect_of(&rt, "welcome-footer").unwrap(), footer_rects[0], "{agent:?} {size:?}");
                let title = text_of(&rt, "welcome-setup-title").unwrap();
                assert_eq!(title == "Your agent is ready", agent.ready());
                assert_eq!(rect_of(&rt, "welcome-setup-btn").is_some(), agent.need().is_some(), "one button while something is missing");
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
                        "{size:?}: landscape panel shifted at step {idx}: {:?} vs {:?}",
                        panel_rects[idx],
                        panel_rects[0]
                    );
                }
            }
        }
    }

    /// Measured in Georgia, which only a Mac has.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_first_title_stays_on_one_line_in_every_window() {
        for size in [(720.0, 480.0), (900.0, 600.0), (1320.0, 860.0), (1520.0, 950.0), (1920.0, 1200.0), (2560.0, 1440.0)] {
            let [_, _, _, h] = rect_of(&welcome_runtime(size, Step::Welcome), "welcome-title").unwrap();
            assert!(h < 60.0, "{size:?}: the title is {h} tall, which is two lines");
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
    fn a_picked_password_manager_opens_in_the_store_as_the_setup_ends() {
        for (skip, pick, opens) in [(false, Some("bitwarden"), true), (false, Some("1password"), true), (false, None, false), (true, Some("bitwarden"), false)] {
            let mut rt = welcome_runtime((1320.0, 860.0), Step::Ready);
            if let Some(id) = pick {
                click_key(&mut rt, &format!("welcome-passwords-{id}"));
            }
            let picked = rt.state.welcome.password_manager;
            assert_eq!(picked.map(|m| m.id()), pick);
            // From another Space: extensions are added in the first one.
            let other = rt.state.b.spaces[1].id;
            rt.update(move |s, tx| {
                s.switch_space(other);
                super::go(s, if skip { Move::Skip } else { Move::Finish }, tx);
            });
            let active = rt.state.b.current().active.and_then(|t| rt.state.b.tab(t)).map(|t| t.url.clone());
            assert!(!rt.state.welcome.open);
            assert_eq!(active.as_deref() == picked.map(|m| m.store_page()) && picked.is_some(), opens, "{pick:?}: {active:?}");
            assert_eq!(rt.state.b.current().jar == lointain_core::JarId::ORIGINAL, opens);
        }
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
        assert!(text_of(&rt, "welcome-space-logins").unwrap().contains("Each Space has its own logins"));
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
        click_key(&mut rt, "welcome-search");
        assert!(rect_of(&rt, "welcome-search-menu").is_some());
        for preset in SEARCH_PRESETS {
            let key = format!("welcome-search-{}", preset.name.to_ascii_lowercase());
            let el = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key.as_str())).expect(&key);
            assert_eq!(el.label.as_deref(), Some(preset.name));
        }
        click_key(&mut rt, "welcome-search-kagi");
        assert_eq!(rt.state.config().search.name, "Kagi");
        let saved = Config::parse(&std::fs::read_to_string(dir.join("config.toml")).unwrap()).unwrap();
        assert_eq!(saved.search.name, "Kagi");
        assert_eq!(saved.search.url, "https://kagi.com/search?q={}");

        // Advance to the last step: summary reflects Kagi + Blue truthfully.
        click_key(&mut rt, "welcome-next");
        assert_eq!(rt.state.welcome.step, Step::Agent);
        click_key(&mut rt, "welcome-agent-program-claude");
        let saved = Config::parse(&std::fs::read_to_string(dir.join("config.toml")).unwrap()).unwrap();
        assert_eq!(saved.agents.program, "claude");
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

    /// The last step kept naming the old browser after the person said yes to macOS's prompt.
    #[test]
    fn confirming_the_macos_prompt_updates_the_last_step() {
        let safari = || DefaultBrowserStatus::Other { current_name: Some("Safari".into()) };
        let mut rt = welcome_runtime((1320.0, 860.0), Step::Ready);
        apply_bg_message(&mut rt.state, BgMessage::DefaultBrowser(safari(), Some(("Confirm the macOS prompt".into(), false))));
        rt.frame(0.1);
        let first = rt.state.welcome.confirm_wait.expect("waits for the answer").next;
        rt.frame(CONFIRM_EVERY + 0.1);
        assert!(rt.state.welcome.confirm_wait.unwrap().next > first, "reads the default again each second");

        // Not answered yet: nothing to draw, and the button stays.
        assert!(!apply_bg_message(&mut rt.state, BgMessage::DefaultRecheck(safari())));
        assert!(rect_of(&rt, "welcome-set-default").is_some());

        let sender = rt.state.welcome.add_job();
        sender.send(BgMessage::DefaultRecheck(DefaultBrowserStatus::IsDefault)).unwrap();
        drop(sender);
        rt.frame(0.15);
        rt.frame(0.15);
        assert!(rect_of(&rt, "welcome-set-default").is_none(), "the button goes once Lointain is the default");
        assert!(all_texts(&rt).iter().any(|t| t == NOW_DEFAULT));
        assert!(rt.state.welcome.confirm_wait.is_none(), "and the checks stop");

        // Never answered: the checks stop by themselves.
        apply_bg_message(&mut rt.state, BgMessage::DefaultBrowser(safari(), Some(("Confirm the macOS prompt".into(), false))));
        rt.frame(0.1);
        rt.frame(CONFIRM_FOR + 1.0);
        assert!(rt.state.welcome.confirm_wait.is_none());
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
        assert!(late.state.history_store.pages().iter().any(|h| h.url == "https://www.rust-lang.org/"), "and in the database");
        assert!(late.state.welcome.bg_jobs.is_empty());

        // 1. Preview mode (/nonexistent) MUST NOT simulate import or default-browser success.
        let mut preview_rt = welcome_runtime((1320.0, 860.0), Step::MakeItYours);
        click_key(&mut preview_rt, "welcome-import-btn");
        assert!(
            matches!(preview_rt.state.welcome.import_state.get(&BrowserKind::Chrome), Some(ImportState::Failed(_))),
            "preview mode must never simulate a successful import"
        );
        click_key(&mut preview_rt, "welcome-next"); // -> Agent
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
            DetectedBrowser {
                kind: BrowserKind::Search,
                installed: true,
                profile_path: None,
                needs_permission: false,
                note: "Bookmarks and history ready".into(),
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
            Some(ImportState::Done { summary, bookmarks_only, .. }) => {
                assert_eq!(summary.bookmarks_added, 2);
                assert!(!bookmarks_only);
            }
            other => panic!("expected real import Done, got {other:?}"),
        }
        assert!(rt.state.history.iter().any(|h| h.url == "https://www.rust-lang.org/"));

        // History that is there but cannot be read is said, beside what did come (using two fresh bookmarks).
        std::fs::write(
            profile.join("Bookmarks"),
            r#"{"roots":{"bookmark_bar":{"name":"Bookmarks Bar","type":"folder","children":[
                {"type":"url","name":"Crate","url":"https://crates.io/"},
                {"type":"url","name":"Cargo","url":"https://doc.rust-lang.org/cargo/"}
            ]}}}"#,
        )
        .unwrap();
        std::fs::write(profile.join("History"), "not a database ".repeat(100)).unwrap();
        let sender = rt.state.welcome.add_job();
        sender.send(BgMessage::Imported { kind, bookmarks_only: false, result: migrate::import_browser(kind, &profile) }).unwrap();
        drop(sender);
        rt.frame(0.02);
        rt.frame(0.02);
        assert_eq!(text_of(&rt, "welcome-import-note").as_deref(), Some("Imported 2 bookmarks · history could not be read"));

        // Ready step shows Imported from Chrome.
        click_key(&mut rt, "welcome-next");
        click_key(&mut rt, "welcome-agent-program-claude");
        click_key(&mut rt, "welcome-next");
        assert!(rect_of(&rt, "welcome-summary-imported").is_some());

        // Attempting import on uninstalled Firefox reports Failed honestly.
        click_key(&mut rt, "welcome-back");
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

        // Advance past 400ms so both split reveal (380ms) and the parallax (400ms) settle.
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

    /// A stand-in for the person's `claude` whose sign-in the test turns on and off, counting how
    /// often it is asked.
    struct Stub(std::path::PathBuf);

    impl Stub {
        fn new(tag: &str) -> Stub {
            let dir = std::env::temp_dir().join(format!("lointain-welcome-agent-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Stub(dir)
        }

        fn install(&self) {
            use std::os::unix::fs::PermissionsExt;
            let d = self.0.display();
            let text = format!("#!/bin/sh\necho x >> '{d}/asked'\nif [ -e '{d}/in' ]; then echo '{{\"loggedIn\":true}}'; else echo '{{\"loggedIn\":false}}'; exit 1; fi\n");
            let tmp = self.0.join("new");
            std::fs::write(&tmp, text).unwrap();
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::rename(tmp, self.0.join("claude")).unwrap();
        }

        fn asked(&self) -> usize {
            std::fs::read_to_string(self.0.join("asked")).unwrap_or_default().lines().count()
        }

        fn runtime(&self) -> Runtime<State> {
            let mut rt = welcome_runtime((1320.0, 860.0), Step::Welcome);
            rt.state.welcome.agent = Setup::default();
            rt.state.tasks.starter = Some(crate::agent_task::Starter { programs: vec![(Provider::Claude, self.0.join("claude"))], lointain: "/bin/false".into(), terminal: false });
            rt
        }
    }

    impl Drop for Stub {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Lets the look under way end, with next to no time passing for the welcome.
    fn looked(rt: &mut Runtime<State>) {
        for _ in 0..2_000 {
            rt.frame(0.001);
            if !rt.state.welcome.agent.looking() {
                rt.frame(0.001);
                rt.frame(0.5); // the rows settle
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the look never ended");
    }

    /// Goes to `step` by its name in the header, and waits for the look that starts.
    fn go(rt: &mut Runtime<State>, step: Step) {
        let i = Step::ALL.iter().position(|s| *s == step).unwrap();
        rt.frame(1.0 / 60.0);
        click_key(rt, &format!("welcome-step-{i}"));
        looked(rt);
        assert_eq!(rt.state.welcome.step, step);
    }

    #[test]
    fn return_sets_the_agent_up_and_a_task_handed_over_from_the_step_shows_the_browser() {
        let stub = Stub::new("return");
        stub.install();
        let mut rt = stub.runtime();
        go(&mut rt, Step::Agent);
        let enter = |rt: &mut Runtime<State>| {
            rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
            rt.frame(1.0 / 60.0);
        };
        enter(&mut rt);
        let first = rt.state.tasks.sign_in.clone();
        assert!(first.is_some());
        click_key(&mut rt, "welcome-setup-btn");
        assert_eq!(rt.state.tasks.sign_in, first, "its window is still open: that one comes back");
        script(&mut rt, " auth login;");
        assert_eq!(rt.state.welcome.step, Step::Agent);
        // The picture changes and moves when the wait ends in ready.
        rt.state.welcome.reveal = None;
        let sender = rt.state.welcome.add_job();
        sender.send(BgMessage::Agent(Provider::Claude, Found::Ready)).unwrap();
        drop(sender);
        rt.frame(0.15);
        assert!(rt.state.welcome.reveal.is_some_and(|r| r.kind == RevealKind::Sidebar));
        rt.frame(0.5);
        enter(&mut rt);
        looked(&mut rt);
        assert_eq!(rt.state.welcome.step, Step::Ready, "ready, Return goes on");

        // ⌘T, a task, ⌥↵, as the page says.
        rt.state.tasks.starter = None;
        rt.update(|s, tx| s.open_bar(crate::state::BarMode::NewTab, tx));
        rt.update(|s, tx| {
            s.bar.query.text = "Find the last train".into();
            crate::agent_task::ask_from_bar(s, false, tx);
        });
        assert!(!rt.state.welcome.open && rt.state.tasks.handed.len() == 1);
    }

    /// The script the button had made, checked and thrown away.
    fn script(rt: &mut Runtime<State>, has: &str) {
        let (_, path) = rt.state.tasks.sign_in.take().expect("a script, and no Terminal in a test");
        assert!(std::fs::read_to_string(&path).unwrap().contains(has));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_agent_step_follows_an_install_and_a_sign_in_made_in_terminal() {
        let stub = Stub::new("follow");
        let mut rt = stub.runtime();
        assert!(!rt.state.welcome.agent.looking(), "nothing is asked on the first page");
        click_key(&mut rt, "welcome-next");
        looked(&mut rt);
        click_key(&mut rt, "welcome-next");
        looked(&mut rt);
        assert_eq!(rt.state.welcome.step, Step::Agent);
        assert_eq!(rt.state.welcome.agent.found(), Some(Found::NotInstalled));
        assert_eq!(text_of(&rt, "welcome-setup-title").as_deref(), Some("Set up your agent"));

        click_key(&mut rt, "welcome-setup-btn");
        script(&mut rt, "https://claude.ai/install.sh");
        assert!(text_of(&rt, "welcome-setup-say").unwrap().contains("updates by itself"));
        assert!(!rt.state.welcome.agent.ready(), "a press proves nothing");

        // It is installed, not signed in: the next look says so.
        stub.install();
        rt.frame(3.1);
        looked(&mut rt);
        assert_eq!(rt.state.welcome.agent.found(), Some(Found::SignedOut));
        assert!(rt.state.welcome.agent.waiting(), "the sign-in comes in the same window");
        click_key(&mut rt, "welcome-setup-btn");
        script(&mut rt, " auth login;");
        rt.frame(3.1);
        looked(&mut rt);
        assert_eq!(text_of(&rt, "welcome-setup-title").as_deref(), Some("Set up your agent"), "still signed out, whatever was pressed");

        std::fs::write(stub.0.join("in"), "").unwrap();
        rt.frame(3.1);
        looked(&mut rt);
        assert_eq!(text_of(&rt, "welcome-setup-title").as_deref(), Some("Your agent is ready"));
        assert!(rect_of(&rt, "welcome-setup-btn").is_none() && rect_of(&rt, "welcome-setup-try").is_some());
        let asked = stub.asked();
        for _ in 0..20 {
            assert!(!rt.frame(3.1), "ready, it is still");
        }
        assert_eq!(stub.asked(), asked, "and asks no more");
        click_key(&mut rt, "welcome-next");
        assert!(rect_of(&rt, "welcome-summary-agent").is_some());
        assert!(all_texts(&rt).iter().any(|t| t == "Ready"));
    }

    #[test]
    fn the_agent_step_stops_looking_by_itself_and_looks_again_when_asked() {
        let stub = Stub::new("stops");
        stub.install();
        let mut rt = stub.runtime();
        click_key(&mut rt, "welcome-next");
        click_key(&mut rt, "welcome-next");
        looked(&mut rt);
        assert_eq!(rt.state.welcome.agent.found(), Some(Found::SignedOut));

        // The last page tells what is so, not what was hoped.
        click_key(&mut rt, "welcome-next");
        looked(&mut rt);
        let said = |rt: &Runtime<State>| ["Ready", "Installed", "Not signed in", "Not set up"].into_iter().filter(|w| all_texts(rt).iter().any(|t| t == w)).collect::<Vec<_>>();
        assert_eq!(said(&rt), ["Not signed in"]);
        for (found, word) in [(Found::NotInstalled, "Not set up"), (Found::Unsure, "Installed"), (Found::Ready, "Ready"), (Found::SignedOut, "Not signed in")] {
            assert_eq!(view::agent_summary(&Setup::seeded(Some(found), false)), word);
        }
        click_key(&mut rt, "welcome-back");
        looked(&mut rt);

        // Nobody waits: no process and no redraw.
        let asked = stub.asked();
        for _ in 0..40 {
            rt.frame(1.0 / 60.0);
        }
        for _ in 0..20 {
            assert!(!rt.frame(3.1));
        }
        assert_eq!(stub.asked(), asked);

        click_key(&mut rt, "welcome-setup-btn");
        script(&mut rt, " auth login;");
        rt.frame(lointain_core::agent_setup::WAIT + 1.0);
        looked(&mut rt);
        assert!(!rt.state.welcome.agent.waiting(), "it gives up");
        // They signed in after that: it looks as soon as they are back in its window.
        std::fs::write(stub.0.join("in"), "").unwrap();
        rt.update(|s, tx| crate::on_focus(s, false, tx));
        assert!(!rt.state.welcome.agent.looking());
        rt.update(|s, tx| crate::on_focus(s, true, tx));
        looked(&mut rt);
        assert_eq!(text_of(&rt, "welcome-setup-title").as_deref(), Some("Your agent is ready"));

        // Signed out since: opened again, it does not go by what it knew.
        std::fs::remove_file(stub.0.join("in")).unwrap();
        rt.state.open_welcome();
        assert_eq!(rt.state.welcome.agent.found(), None);
        go(&mut rt, Step::Agent);
        click_key(&mut rt, "welcome-agent-program-claude");
        looked(&mut rt);
        assert_eq!(rt.state.welcome.agent.found(), Some(Found::SignedOut));
        // And signed in, then out, with the page open: entering a step looks again.
        std::fs::write(stub.0.join("in"), "").unwrap();
        go(&mut rt, Step::Ready);
        assert!(rt.state.welcome.agent.ready());
        std::fs::remove_file(stub.0.join("in")).unwrap();
        go(&mut rt, Step::Agent);
        assert!(!rt.state.welcome.agent.ready());

        // Closing the welcome in the middle of a wait ends it.
        rt.state.welcome.agent.sent(0.0);
        click_key(&mut rt, "welcome-skip");
        assert!(!rt.state.welcome.agent.waiting() && rt.state.welcome.bg_jobs.is_empty());
    }

    /// Settings → Agent makes the same look with the same words, each time it is opened, with the
    /// switch off too, and stops waiting for Terminal when it is left.
    #[test]
    fn settings_agent_follows_the_same_setup() {
        let stub = Stub::new("settings");
        let mut rt = stub.runtime();
        rt.update(|s, _| {
            s.finish_welcome();
            let _ = s.set_setting("agents.ask", lointain_core::config_edit::TomlValue::Bool(false));
            s.open_settings_section(crate::settings::Section::Agent);
        });
        let settle = |rt: &mut Runtime<State>| {
            rt.frame(0.001);
            looked(rt);
        };
        settle(&mut rt);
        assert_eq!(text_of(&rt, "settings-agent-note").as_deref(), Some("Not on this Mac yet"));
        click_key(&mut rt, "settings-agent-setup");
        assert!(rt.state.welcome.agent.waiting());
        assert_eq!(text_of(&rt, "settings-agent-say").as_deref(), Some("Finish in the Terminal window. This page updates by itself."));

        rt.update(|s, _| s.open_settings_section(crate::settings::Section::Tabs));
        rt.frame(0.001);
        assert!(!rt.state.welcome.agent.waiting(), "nothing waits once the page is left");

        stub.install();
        rt.update(|s, _| s.open_settings_section(crate::settings::Section::Agent));
        settle(&mut rt);
        assert_eq!(text_of(&rt, "settings-agent-note").as_deref(), Some("Installed, not signed in yet"));
        std::fs::write(stub.0.join("in"), "").unwrap();
        rt.update(|s, _| came_back(s));
        settle(&mut rt);
        assert_eq!(text_of(&rt, "settings-agent-note").as_deref(), Some("Installed and signed in"));
        assert!(rect_of(&rt, "settings-agent-setup").is_none() && rect_of(&rt, "settings-agent-say").is_none());
        // The keys show only while they do something.
        assert!(rect_of(&rt, "settings-agent-keys").is_none());
        click_key(&mut rt, "settings-toggle-ask-agent");
        rt.frame(0.001);
        assert!(rt.state.config().agents.ask && rect_of(&rt, "settings-agent-keys").is_some());
        // It rests: no look by itself once nothing is awaited.
        let asked = stub.asked();
        rt.frame(30.0);
        assert_eq!(stub.asked(), asked);
    }

    /// The first time neither agent is chosen for the person: the page says what is there of both,
    /// and no button, key or name at the top leads past it before they chose.
    #[test]
    fn the_welcome_goes_no_further_until_an_agent_is_chosen() {
        let stub = Stub::new("which");
        std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fake_codex.py"), stub.0.join("codex")).unwrap();
        let mut rt = stub.runtime();
        rt.state.tasks.starter.as_mut().unwrap().programs.push((Provider::Codex, stub.0.join("codex")));
        rt.state.open_welcome();
        assert!(!rt.state.welcome.agent_chosen);
        rt.frame(0.001);
        // Straight to the end: it asks on the way.
        click_key(&mut rt, "welcome-step-3");
        assert_eq!(rt.state.welcome.step, Step::Agent);
        looked(&mut rt);
        for _ in 0..500 {
            if rt.state.welcome.agents_said.iter().all(Option::is_some) {
                break;
            }
            rt.frame(0.001);
            std::thread::sleep(Duration::from_millis(10));
        }
        rt.frame(0.5);
        assert_eq!(text_of(&rt, "welcome-setup-title").as_deref(), Some("Choose your agent"));
        assert_eq!(text_of(&rt, "welcome-agent-note-codex").as_deref(), Some("Installed and signed in"));
        assert!(text_of(&rt, "welcome-agent-note-claude").unwrap().contains("Anthropic"));
        assert!(rect_of(&rt, "welcome-setup-btn").is_none(), "nothing to set up of an agent nobody chose");
        let cmd = Mods { cmd: true, ..Default::default() };
        for (key, mods) in [(Key::Enter, Mods::default()), (Key::Right, cmd)] {
            rt.key(KeyEvent { key, mods });
            rt.frame(0.01);
        }
        click_key(&mut rt, "welcome-next");
        click_key(&mut rt, "welcome-step-3");
        assert_eq!((rt.state.welcome.step, rt.state.welcome.agent_chosen), (Step::Agent, false));
        // Back is not on.
        click_key(&mut rt, "welcome-back");
        assert_eq!(rt.state.welcome.step, Step::MakeItYours);
        click_key(&mut rt, "welcome-next");
        looked(&mut rt);

        click_key(&mut rt, "welcome-agent-program-codex");
        assert_eq!(rt.state.config().agents.program, "codex");
        looked(&mut rt);
        assert_eq!(text_of(&rt, "welcome-setup-title").as_deref(), Some("Your agent is ready"));
        rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
        rt.frame(0.01);
        assert_eq!(rt.state.welcome.step, Step::Ready);
        go(&mut rt, Step::Agent);

        // The arrow keys choose too, and what was known of one says nothing of the other.
        rt.key(KeyEvent { key: Key::Up, mods: Mods::default() });
        rt.frame(0.001);
        assert_eq!(rt.state.config().agents.program, "claude");
        assert!(!rt.state.welcome.agent.ready(), "Codex's answer is not Claude Code's");
        looked(&mut rt);
        assert_eq!(rt.state.welcome.agent.found(), Some(Found::NotInstalled));
        assert!(all_texts(&rt).iter().any(|t| t.contains("by Anthropic")));
        click_key(&mut rt, "welcome-setup-btn");
        script(&mut rt, " auth login;");
        assert!(rt.state.welcome.agent.waiting());

        // Chosen elsewhere (the bar, the file), it follows; the wait for the other is over, and an
        // answer about it that comes late is let go.
        let _ = rt.state.set_setting("agents.program", lointain_core::config_edit::TomlValue::Str("codex".into()));
        rt.frame(0.001);
        assert!(!rt.state.welcome.agent.waiting());
        apply_bg_message(&mut rt.state, BgMessage::Agent(Provider::Claude, Found::SignedOut));
        assert_ne!(rt.state.welcome.agent.found(), Some(Found::SignedOut));
        std::fs::write(stub.0.join("FAKE_SIGNED_OUT"), "").unwrap();
        looked(&mut rt);
        go(&mut rt, Step::Agent);
        assert_eq!(rt.state.welcome.agent.found(), Some(Found::SignedOut));
        click_key(&mut rt, "welcome-setup-btn");
        script(&mut rt, "codex' login;");
    }

    /// Opened again later, the welcome has the choice that was made; skipped, nothing was asked.
    #[test]
    fn the_choice_is_asked_the_first_time_only() {
        let stub = Stub::new("once");
        let mut rt = stub.runtime();
        rt.state.dir = stub.0.clone();
        rt.state.open_welcome();
        assert!(!rt.state.welcome.agent_chosen);
        rt.frame(0.001);
        click_key(&mut rt, "welcome-skip");
        assert!(!rt.state.welcome.open && crate::agent_task::agent(&rt.state) == Provider::Claude);
        rt.state.open_welcome();
        assert!(rt.state.welcome.agent_chosen);
    }

    #[test]
    fn with_your_agent_turned_off_there_is_no_step_for_it() {
        let mut s = State::demo();
        s.welcome.seed_demo(Step::Welcome);
        let _ = s.set_setting("agents.ask", lointain_core::config_edit::TomlValue::Bool(false));
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
        let mut rt = App::new(crate::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(1.0 / 60.0);
        assert!(!all_texts(&rt).iter().any(|t| t == "Your agent"));
        click_key(&mut rt, "welcome-next");
        click_key(&mut rt, "welcome-next");
        assert_eq!(rt.state.welcome.step, Step::Ready);
        assert!(rect_of(&rt, "welcome-summary-agent").is_none());
        click_key(&mut rt, "welcome-back");
        assert_eq!(rt.state.welcome.step, Step::MakeItYours);

        // Turned off while its step is on screen: Back and Continue still lead to its neighbours.
        for (key, to) in [("welcome-back", Step::MakeItYours), ("welcome-next", Step::Ready)] {
            let mut rt = welcome_runtime((1320.0, 860.0), Step::Agent);
            let _ = rt.state.set_setting("agents.ask", lointain_core::config_edit::TomlValue::Bool(false));
            rt.frame(1.0 / 60.0);
            click_key(&mut rt, key);
            assert_eq!(rt.state.welcome.step, to, "{key}");
            assert!(!all_texts(&rt).iter().any(|t| t == "Your agent"), "and then it is gone");
        }
    }

    /// In the light the wizard's own buttons stay grey, whichever colour is tried on the rest.
    #[test]
    fn the_wizards_buttons_keep_their_grey() {
        let fills = |hue: usize| {
            let mut s = State::demo();
            s.welcome.seed_demo(Step::MakeItYours);
            let id = personal_space_id(&s);
            let _ = s.b.set_color(id, SpaceColor::Palette(hue));
            crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
            let mut rt = App::new(crate::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
            (0..3).for_each(|_| _ = rt.frame(1.0));
            ["welcome-back", "welcome-next"].map(|k| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(k)).unwrap().fill)
        };
        assert_eq!(fills(DEFAULT_SPACE_HUE), fills(0));
    }
}
