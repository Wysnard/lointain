//! First-run Welcome & Setup flow (`lointain` onboarding).
//!
//! 4-step native Rune wizard styled in Lointain — Air:
//! 1. Welcome & Lointain overview (Spaces, Command bar, Split view)
//! 2. Look & Search (Search engine, Space colour, Transparency, Sidebar side, Page mode)
//! 3. Migrate from another browser (Chrome, Arc, Safari, Brave, Firefox)
//! 4. Connect AI (OpenRouter OAuth/key, ChatGPT OAuth/key, local Ollama auto-detect)

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use lointain_core::SpaceColor;
use lointain_core::config::TRANSPARENCY;
use lointain_core::config_edit::{SEARCH_PRESETS, TomlValue, save_config_key, save_config_keys};
use lointain_core::import::{BrowserKind, ImportBundle, ImportSummary, apply_import};
use rune::{Color, Cursor, El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, icon, row, spacer, text, text_input};

use crate::ai::{self, AiProvider, AiResult, OllamaStatus};
use crate::appearance::{SWATCHES, title as cap_title};
use crate::default_browser::{self, DefaultBrowserStatus};
use crate::icons;
use crate::look::{Look, color, mix_oklab};
use crate::migrate::{self, DetectedBrowser};
use crate::state::State;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Welcome,
    LookAndSearch,
    Migrate,
    Ai,
    DefaultBrowser,
}

impl Step {
    pub const ALL: [Step; 5] = [
        Step::Welcome,
        Step::LookAndSearch,
        Step::Migrate,
        Step::Ai,
        Step::DefaultBrowser,
    ];

    pub fn index(self) -> usize {
        match self {
            Step::Welcome => 0,
            Step::LookAndSearch => 1,
            Step::Migrate => 2,
            Step::Ai => 3,
            Step::DefaultBrowser => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Step::Welcome => "Welcome",
            Step::LookAndSearch => "Look & Search",
            Step::Migrate => "Migrate",
            Step::Ai => "AI",
            Step::DefaultBrowser => "Default",
        }
    }

    pub fn next(self) -> Option<Step> {
        match self {
            Step::Welcome => Some(Step::LookAndSearch),
            Step::LookAndSearch => Some(Step::Migrate),
            Step::Migrate => Some(Step::Ai),
            Step::Ai => Some(Step::DefaultBrowser),
            Step::DefaultBrowser => None,
        }
    }

    pub fn prev(self) -> Option<Step> {
        match self {
            Step::Welcome => None,
            Step::LookAndSearch => Some(Step::Welcome),
            Step::Migrate => Some(Step::LookAndSearch),
            Step::Ai => Some(Step::Migrate),
            Step::DefaultBrowser => Some(Step::Ai),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportState {
    Idle,
    Running,
    Done(ImportSummary),
    Failed(String),
}

enum BgMessage {
    Detected(Vec<DetectedBrowser>),
    Imported(BrowserKind, Result<ImportBundle, String>),
    Ai(AiResult),
    DefaultBrowser(DefaultBrowserStatus, Option<(String, bool)>),
}

pub struct WelcomeState {
    pub open: bool,
    pub step: Step,
    pub browsers: Vec<DetectedBrowser>,
    pub scanned_browsers: bool,
    pub import_state: HashMap<BrowserKind, ImportState>,
    pub ollama: OllamaStatus,
    pub probed_ollama: bool,
    pub connected_ai: Option<AiProvider>,
    pub ai_busy: Option<AiProvider>,
    pub ai_feedback: Option<(String, bool)>,
    pub key_entry: Option<AiProvider>,
    pub key_input: TextEdit,
    pub default_browser: DefaultBrowserStatus,
    pub checked_default_browser: bool,
    pub default_feedback: Option<(String, bool)>,
    pub hovered_browser: Option<BrowserKind>,
    pub hovered_engine: Option<&'static str>,
    bg_rx: Option<Receiver<BgMessage>>,
}

impl Default for WelcomeState {
    fn default() -> Self {
        Self {
            open: false,
            step: Step::Welcome,
            browsers: vec![],
            scanned_browsers: false,
            import_state: HashMap::new(),
            ollama: OllamaStatus::Checking,
            probed_ollama: false,
            connected_ai: None,
            ai_busy: None,
            ai_feedback: None,
            key_entry: None,
            key_input: TextEdit::new(""),
            default_browser: DefaultBrowserStatus::Checking,
            checked_default_browser: false,
            default_feedback: None,
            hovered_browser: None,
            hovered_engine: None,
            bg_rx: None,
        }
    }
}

impl WelcomeState {
    fn send_channel(&mut self) -> mpsc::Sender<BgMessage> {
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some(rx);
        tx
    }

    /// Populates realistic macOS detection states for headless snapshots without touching disk/net.
    pub fn seed_demo(&mut self, step: Step) {
        self.open = true;
        self.step = step;
        self.scanned_browsers = true;
        self.probed_ollama = true;
        self.browsers = vec![
            DetectedBrowser {
                kind: BrowserKind::Chrome,
                installed: true,
                profile_path: None,
                needs_permission: false,
                note: "Bookmarks and history ready".into(),
            },
            DetectedBrowser {
                kind: BrowserKind::Arc,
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
                note: "Grant Full Disk Access or import a Bookmarks.plist".into(),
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
        self.ollama = OllamaStatus::Running {
            models: vec!["llama3.2".into(), "qwen2.5-coder".into()],
        };
        self.checked_default_browser = true;
        self.default_browser = DefaultBrowserStatus::Other {
            current_name: Some("Safari".into()),
        };
    }
}

// ---- state transitions & background polling -----------------------------------------------------

impl State {
    /// Opens the welcome & setup flow from Step 1 (or any step).
    pub fn open_welcome(&mut self) {
        self.close_appearance();
        self.welcome.open = true;
        self.welcome.step = Step::Welcome;
        self.welcome.connected_ai = AiProvider::from_id(&self.config.ai.provider);
        self.engine.send(lointain_engine::Command::ClosePopover);
        self.engine.send(lointain_engine::Command::FocusUi);
    }

    /// Closes the welcome flow, persists `.welcome-done`, and returns to the browser.
    pub fn finish_welcome(&mut self) {
        self.welcome.open = false;
        self.welcome.key_entry = None;
        self.welcome.bg_rx = None;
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

/// Polls any in-flight background migration/AI job. Costs a single branch when idle.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    if !s.welcome.open && s.welcome.bg_rx.is_none() {
        return false;
    }
    let Some(rx) = &s.welcome.bg_rx else {
        return false;
    };
    let mut msgs = Vec::new();
    let mut disconnected = false;
    loop {
        match rx.try_recv() {
            Ok(m) => msgs.push(m),
            Err(mpsc::TryRecvError::Empty) => break,
            Err(mpsc::TryRecvError::Disconnected) => {
                disconnected = true;
                break;
            }
        }
    }
    if disconnected {
        s.welcome.bg_rx = None;
    } else if s.welcome.open {
        tx.wake_after(Duration::from_millis(120));
    }
    if msgs.is_empty() {
        return false;
    }
    for msg in msgs {
        match msg {
            BgMessage::Detected(list) => {
                s.welcome.browsers = list;
                s.welcome.scanned_browsers = true;
            }
            BgMessage::Imported(kind, res) => match res {
                Ok(bundle) => {
                    s.tick += 1;
                    let space = s.b.active_space;
                    let summary = apply_import(&mut s.b, space, &mut s.history, &bundle, 4, 2000, s.tick);
                    s.dirty = true;
                    s.welcome.import_state.insert(kind, ImportState::Done(summary));
                }
                Err(err) => {
                    s.welcome.import_state.insert(kind, ImportState::Failed(err));
                }
            },
            BgMessage::Ai(res) => match res {
                AiResult::Ollama(status) => {
                    s.welcome.ollama = status;
                    s.welcome.probed_ollama = true;
                }
                AiResult::Connected { provider, model, note } => {
                    s.welcome.ai_busy = None;
                    s.welcome.connected_ai = Some(provider);
                    s.welcome.key_entry = None;
                    s.welcome.key_input = TextEdit::new("");
                    s.welcome.ai_feedback = Some((note, false));
                    persist_ai_config(s, provider, &model);
                }
                AiResult::Failed { provider: _, error } => {
                    s.welcome.ai_busy = None;
                    s.welcome.ai_feedback = Some((error, true));
                }
            },
            BgMessage::DefaultBrowser(status, feedback) => {
                s.welcome.default_browser = status;
                s.welcome.checked_default_browser = true;
                if feedback.is_some() {
                    s.welcome.default_feedback = feedback;
                }
            }
        }
    }
    true
}

fn go_step(s: &mut State, step: Step, tx: &mut Tx) {
    s.welcome.step = step;
    s.welcome.key_entry = None;
    if step == Step::Migrate && !s.welcome.scanned_browsers && s.dir.as_os_str() != "/nonexistent" {
        start_browser_scan(s);
    }
    if step == Step::Ai && !s.welcome.probed_ollama && s.dir.as_os_str() != "/nonexistent" {
        start_ollama_probe(s);
    }
    if step == Step::DefaultBrowser && !s.welcome.checked_default_browser && s.dir.as_os_str() != "/nonexistent" {
        start_default_browser_check(s);
    }
    tx.animated();
}

fn start_default_browser_check(s: &mut State) {
    s.welcome.default_browser = DefaultBrowserStatus::Checking;
    let sender = s.welcome.send_channel();
    std::thread::spawn(move || {
        let status = default_browser::check_status();
        let _ = sender.send(BgMessage::DefaultBrowser(status, None));
    });
}

fn request_default_browser(s: &mut State) {
    if s.dir.as_os_str() == "/nonexistent" {
        s.welcome.default_browser = DefaultBrowserStatus::IsDefault;
        s.welcome.default_feedback = Some(("Lointain is now your default browser.".into(), false));
        return;
    }
    let sender = s.welcome.send_channel();
    std::thread::spawn(move || {
        let msg = match default_browser::request_default() {
            Ok(DefaultBrowserStatus::IsDefault) => BgMessage::DefaultBrowser(
                DefaultBrowserStatus::IsDefault,
                Some(("Lointain is now your default browser.".into(), false)),
            ),
            Ok(DefaultBrowserStatus::NotBundled) => BgMessage::DefaultBrowser(
                DefaultBrowserStatus::NotBundled,
                Some(("Launch Lointain.app to set it as default, or choose it in System Settings → Desktop & Dock.".into(), false)),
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

fn start_browser_scan(s: &mut State) {
    let sender = s.welcome.send_channel();
    std::thread::spawn(move || {
        let found = migrate::detect_browsers();
        let _ = sender.send(BgMessage::Detected(found));
    });
}

fn start_import(s: &mut State, kind: BrowserKind) {
    let Some(det) = s.welcome.browsers.iter().find(|b| b.kind == kind).cloned() else {
        return;
    };
    if s.dir.as_os_str() == "/nonexistent" {
        s.welcome.import_state.insert(
            kind,
            ImportState::Done(ImportSummary { bookmarks_added: 12, pinned_added: 4, history_added: 64 }),
        );
        return;
    }
    s.welcome.import_state.insert(kind, ImportState::Running);
    let sender = s.welcome.send_channel();
    std::thread::spawn(move || {
        let res = if det.needs_permission {
            match migrate::pick_bookmarks_file() {
                Ok(Some(bundle)) => Ok(bundle),
                Ok(None) => Err("Import cancelled.".into()),
                Err(e) => Err(e),
            }
        } else if let Some(profile) = det.profile_path {
            migrate::import_browser(kind, &profile)
        } else {
            Err("Profile not found.".into())
        };
        let _ = sender.send(BgMessage::Imported(kind, res));
    });
}

fn start_ollama_probe(s: &mut State) {
    s.welcome.ollama = OllamaStatus::Checking;
    let sender = s.welcome.send_channel();
    std::thread::spawn(move || {
        let status = ai::probe_ollama();
        let _ = sender.send(BgMessage::Ai(AiResult::Ollama(status)));
    });
}

fn connect_ollama(s: &mut State) {
    let model = match &s.welcome.ollama {
        OllamaStatus::Running { models } => models.first().cloned().unwrap_or_else(|| "llama3.2".into()),
        _ => "llama3.2".into(),
    };
    s.welcome.connected_ai = Some(AiProvider::Ollama);
    s.welcome.ai_feedback = Some((format!("Connected to local Ollama ({model})"), false));
    persist_ai_config(s, AiProvider::Ollama, &model);
}

fn start_oauth(s: &mut State, provider: AiProvider) {
    if s.dir.as_os_str() == "/nonexistent" {
        s.welcome.connected_ai = Some(provider);
        s.welcome.ai_feedback = Some((format!("Connected with {}", provider.name()), false));
        return;
    }
    s.welcome.ai_busy = Some(provider);
    s.welcome.ai_feedback = Some((format!("Waiting for {} sign-in in your browser…", provider.name()), false));
    let dir = s.dir.clone();
    let real_kc = s.real_keychain;
    let sender = s.welcome.send_channel();
    std::thread::spawn(move || {
        let res = match provider {
            AiProvider::OpenRouter => ai::run_openrouter_oauth(&dir, real_kc).map(|note| AiResult::Connected {
                provider,
                model: "anthropic/claude-sonnet-4".into(),
                note,
            }),
            AiProvider::ChatGpt => ai::run_chatgpt_oauth(&dir, real_kc).map(|note| AiResult::Connected {
                provider,
                model: "gpt-4o".into(),
                note,
            }),
            AiProvider::Ollama => Ok(AiResult::Connected {
                provider,
                model: "llama3.2".into(),
                note: "Connected to Ollama".into(),
            }),
        };
        let msg = match res {
            Ok(ok) => BgMessage::Ai(ok),
            Err(error) => BgMessage::Ai(AiResult::Failed { provider, error }),
        };
        let _ = sender.send(msg);
    });
}

fn submit_api_key(s: &mut State, provider: AiProvider) {
    let key = s.welcome.key_input.text.trim().to_string();
    if key.is_empty() {
        s.welcome.ai_feedback = Some(("Paste an API key first.".into(), true));
        return;
    }
    if s.dir.as_os_str() == "/nonexistent" {
        s.welcome.connected_ai = Some(provider);
        s.welcome.key_entry = None;
        s.welcome.key_input = TextEdit::new("");
        s.welcome.ai_feedback = Some((format!("{} API key saved", provider.name()), false));
        return;
    }
    s.welcome.ai_busy = Some(provider);
    s.welcome.ai_feedback = Some((format!("Verifying {} API key…", provider.name()), false));
    let dir = s.dir.clone();
    let real_kc = s.real_keychain;
    let sender = s.welcome.send_channel();
    std::thread::spawn(move || {
        let model = match provider {
            AiProvider::OpenRouter => "anthropic/claude-sonnet-4",
            AiProvider::ChatGpt => "gpt-4o",
            AiProvider::Ollama => "llama3.2",
        };
        let msg = match ai::validate_and_save_key(&dir, real_kc, provider, &key) {
            Ok(note) => BgMessage::Ai(AiResult::Connected { provider, model: model.into(), note }),
            Err(error) => BgMessage::Ai(AiResult::Failed { provider, error }),
        };
        let _ = sender.send(msg);
    });
}

fn persist_ai_config(s: &mut State, provider: AiProvider, model: &str) {
    s.config.ai.provider = provider.id().into();
    s.config.ai.model = model.into();
    s.config.ai.endpoint = if provider == AiProvider::Ollama {
        "http://127.0.0.1:11434".into()
    } else {
        String::new()
    };
    if s.dir.as_os_str() == "/nonexistent" {
        return;
    }
    let path = s.dir.join("config.toml");
    let edits = [
        (Some("ai"), "provider", TomlValue::Str(s.config.ai.provider.clone())),
        (Some("ai"), "model", TomlValue::Str(s.config.ai.model.clone())),
        (Some("ai"), "endpoint", TomlValue::Str(s.config.ai.endpoint.clone())),
    ];
    let _ = save_config_keys(&path, &edits);
}

fn set_sidebar_side(s: &mut State, side: &str) {
    s.config.sidebar.side = side.to_string();
    if s.dir.as_os_str() == "/nonexistent" {
        return;
    }
    let _ = save_config_key(&s.dir.join("config.toml"), Some("sidebar"), "side", &TomlValue::Str(side.into()));
}

/// Handles keyboard shortcuts while Welcome is open (Esc closes key entry or skips; Enter advances).
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.welcome.open {
        return false;
    }
    if ev.key == Key::Escape {
        if s.welcome.key_entry.is_some() {
            s.welcome.key_entry = None;
            s.welcome.key_input = TextEdit::new("");
            tx.animated();
            return true;
        }
        return false;
    }
    false
}

// ---- view ---------------------------------------------------------------------------------------

pub fn view(s: &State, l: &Look, reduced_transparency: bool) -> El {
    let raw_glass = s.glass();
    let glass = if reduced_transparency { 0.0 } else { raw_glass.clamp(0.0, 1.0) };

    let mut root = col().key("welcome-root").w_full().h_full();
    root = if glass > 0.0 {
        if rune::tooling::headless_run().is_some() {
            root.fill(color("#F5F5F3"))
        } else {
            root.system_material(rune::SystemMaterial::Glass)
        }
    } else {
        root.fill(l.frame)
    };

    // OKLab pastel space wash layer over the glass frame (identical to main window).
    if glass > 0.0 {
        let tint_alpha = (1.0 - glass * 0.95).clamp(0.38, 1.0);
        let tint = mix_oklab(l.frame, l.wash, (glass * 0.90).min(0.60));
        root = root.child(el().w_full().h_full().fill(tint.alpha(tint_alpha)).absolute(0.0, 0.0));
    }

    // Draggable top titlebar strip for traffic lights.
    let titlebar = row()
        .w_full()
        .h(40.0)
        .px(16.0)
        .center_y()
        .window_drag()
        .child(el().w(72.0))
        .child(spacer())
        .child(
            row()
                .h(26.0)
                .px(10.0)
                .center_y()
                .radius(7.0)
                .role("button")
                .label("Skip setup")
                .hover_fill(l.wash(0.08))
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    s.finish_welcome();
                    tx.animated();
                })
                .child(text("Skip setup").font(l.small()).color(l.muted)),
        );

    let card = col()
        .key("welcome-card")
        .w_full()
        .max_w(740.0)
        .grow(1.0)
        .min_h(0.0)
        .max_h(600.0)
        .radius(16.0)
        .fill(l.surface)
        .border(1.0, l.line)
        .shadow(16.0, 48.0, color("#0000001A"))
        .child(step_header(s, l))
        .child(el().w_full().h(1.0).fill(l.line))
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(32.0)
                .py(22.0)
                .scroll(ScrollSpec::default())
                .child(match s.welcome.step {
                    Step::Welcome => step_welcome(s, l),
                    Step::LookAndSearch => step_look_and_search(s, l),
                    Step::Migrate => step_migrate(s, l),
                    Step::Ai => step_ai(s, l),
                    Step::DefaultBrowser => step_default_browser(s, l),
                }),
        )
        .child(el().w_full().h(1.0).fill(l.line))
        .child(step_footer(s, l));

    root.child(titlebar)
        .child(col().w_full().grow(1.0).min_h(0.0).px(20.0).pb(20.0).center().child(card))
}

fn step_header(s: &State, l: &Look) -> El {
    let cur = s.welcome.step.index();
    let mut pills = row().gap(6.0).center_y();
    for step in Step::ALL {
        let idx = step.index();
        let active = idx == cur;
        let done = idx < cur;
        let dot_bg = if active {
            l.ink
        } else if done {
            mix_oklab(l.space, l.ink, 0.35)
        } else {
            l.wash(0.10)
        };
        let dot_fg = if active || done { Color::WHITE } else { l.muted };
        let num = if done { "✓".to_string() } else { format!("{}", idx + 1) };
        let pill = row()
            .key(format!("welcome-step-{}", idx))
            .h(28.0)
            .pl(6.0)
            .pr(11.0)
            .gap(7.0)
            .center_y()
            .radius(14.0)
            .fill(if active { l.wash(0.06) } else { Color::TRANSPARENT })
            .hover_fill(l.wash(0.07))
            .cursor(Cursor::Pointer)
            .role("tab")
            .label(step.label())
            .on_press(move |s: &mut State, tx: &mut rune::Tx| go_step(s, step, tx))
            .child(
                row()
                    .size(18.0, 18.0)
                    .center()
                    .radius(9.0)
                    .fill(dot_bg)
                    .child(text(num).font(l.font(10.5, 700.0)).color(dot_fg)),
            )
            .child(
                text(step.label())
                    .font(if active { l.strong() } else { l.small() })
                    .color(if active { l.ink } else { l.muted }),
            );
        pills = pills.child(pill);
    }

    row()
        .w_full()
        .h(54.0)
        .px(24.0)
        .center_y()
        .child(pills)
        .child(spacer())
        .child(text(format!("Step {} of {}", cur + 1, Step::ALL.len())).font(l.small()).color(l.muted))
}

fn step_footer(s: &State, l: &Look) -> El {
    let step = s.welcome.step;
    let back_btn = match step.prev() {
        Some(prev) => row()
            .key("welcome-back")
            .h(36.0)
            .px(14.0)
            .gap(6.0)
            .center_y()
            .radius(9.0)
            .border(1.0, l.line)
            .hover_fill(l.wash(0.06))
            .cursor(Cursor::Pointer)
            .role("button")
            .label("Back")
            .on_press(move |s: &mut State, tx: &mut rune::Tx| go_step(s, prev, tx))
            .child(icon(&icons::BACK, 14.0).color(l.muted))
            .child(text("Back").font(l.strong()).color(l.ink)),
        None => row()
            .key("welcome-skip-footer")
            .h(36.0)
            .px(12.0)
            .center_y()
            .radius(9.0)
            .hover_fill(l.wash(0.06))
            .cursor(Cursor::Pointer)
            .role("button")
            .label("Skip for now")
            .on_press(|s: &mut State, tx: &mut rune::Tx| {
                s.finish_welcome();
                tx.animated();
            })
            .child(text("Skip for now").font(l.body()).color(l.muted)),
    };

    let (primary_label, is_finish) = match step {
        Step::Welcome => ("Get started", false),
        Step::LookAndSearch => ("Continue", false),
        Step::Migrate => ("Continue", false),
        Step::Ai => ("Continue", false),
        Step::DefaultBrowser => ("Start browsing", true),
    };

    let primary = row()
        .key("welcome-next")
        .h(36.0)
        .px(18.0)
        .gap(7.0)
        .center_y()
        .radius(9.0)
        .fill(l.ink)
        .hover_fill(l.ink.alpha(0.86))
        .cursor(Cursor::Pointer)
        .role("button")
        .label(primary_label)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            if is_finish {
                s.finish_welcome();
                tx.animated();
            } else if let Some(next) = s.welcome.step.next() {
                go_step(s, next, tx);
            }
        })
        .child(text(primary_label).font(l.strong()).color(Color::WHITE))
        .child(icon(if is_finish { &icons::CHECK } else { &icons::FORWARD }, 14.0).color(Color::WHITE));

    let skip_step = if !is_finish && step != Step::Welcome {
        row()
            .h(36.0)
            .px(12.0)
            .center_y()
            .radius(9.0)
            .hover_fill(l.wash(0.06))
            .cursor(Cursor::Pointer)
            .role("button")
            .label("Skip this step")
            .on_press(|s: &mut State, tx: &mut rune::Tx| {
                if let Some(next) = s.welcome.step.next() {
                    go_step(s, next, tx);
                }
            })
            .child(text("Skip").font(l.body()).color(l.muted))
    } else {
        el()
    };

    row()
        .w_full()
        .h(62.0)
        .px(24.0)
        .center_y()
        .gap(10.0)
        .child(back_btn)
        .child(spacer())
        .child(skip_step)
        .child(primary)
}

// ---- Step 1: Welcome ----------------------------------------------------------------------------

fn step_welcome(s: &State, l: &Look) -> El {
    let emblem_bg = mix_oklab(l.surface, l.space, 0.28);
    let emblem_border = mix_oklab(l.space, l.ink, 0.25).alpha(0.45);
    let emblem_fg = mix_oklab(l.space, l.ink, 0.55);

    let hero = col()
        .w_full()
        .items_center()
        .gap(12.0)
        .pt(8.0)
        .pb(20.0)
        .child(
            row()
                .size(60.0, 60.0)
                .center()
                .radius(18.0)
                .fill(emblem_bg)
                .border(1.0, emblem_border)
                .child(icon(&icons::SPARK, 28.0).color(emblem_fg)),
        )
        .child(
            text("Welcome to Lointain")
                .font(l.font(34.0, 300.0).tracking(-0.6))
                .color(l.ink),
        )
        .child(
            text("A quiet macOS browser built around spaces, keyboard flow, and your own AI. Take a minute to make it yours.")
                .font(l.body())
                .color(l.muted)
                .wrap()
                .align(rune::Align::Center)
                .max_w(460.0),
        );

    let bar_hint = {
        let k = s.keymap.hint("bar.open");
        if k.is_empty() { "⌘T".to_string() } else { k }
    };

    let features = row()
        .w_full()
        .gap(12.0)
        .child(feature_card(
            l,
            &icons::SPACE,
            "Spaces",
            "Keep Personal and Work apart, each with its own pastel frame wash.",
        ))
        .child(feature_card(
            l,
            &icons::COMMAND,
            &format!("Command bar ({bar_hint})"),
            "Open pages, search, switch tabs, or run commands from one floating bar.",
        ))
        .child(feature_card(
            l,
            &icons::SPLIT,
            "Split view",
            "Drag any tab onto the page edge to read two sites side by side.",
        ));

    let note = row()
        .w_full()
        .pt(18.0)
        .justify_center()
        .child(
            text("Every setting here can be changed anytime in Settings (⌘,) or config.toml.")
                .font(l.small())
                .color(l.muted),
        );

    col().w_full().gap(6.0).child(hero).child(features).child(note)
}

fn feature_card(l: &Look, glyph: &'static rune::Icon, title: &str, desc: &str) -> El {
    col()
        .w(0.0)
        .min_w(0.0)
        .grow(1.0)
        .padding(16.0)
        .gap(8.0)
        .radius(12.0)
        .fill(l.wash(0.035))
        .border(1.0, l.line)
        .child(
            row()
                .size(30.0, 30.0)
                .center()
                .radius(8.0)
                .fill(l.surface)
                .border(1.0, l.line)
                .child(icon(glyph, 16.0).color(l.ink)),
        )
        .child(text(title.to_string()).font(l.strong()).color(l.ink).wrap().w_full())
        .child(text(desc.to_string()).font(l.small()).color(l.muted).wrap().w_full())
}

// ---- Step 2: Look & Search ----------------------------------------------------------------------

fn step_look_and_search(s: &State, l: &Look) -> El {
    let heading = col()
        .w_full()
        .gap(4.0)
        .pb(16.0)
        .child(text("Make it yours").font(l.font(22.0, 620.0).tracking(-0.3)).color(l.ink))
        .child(
            text("Watch the window frame respond as you pick your space colour and glass depth.")
                .font(l.body())
                .color(l.muted),
        );

    // 1. Search engine official full-colour favicon picker (all 6 presets, hover names engine without clicking)
    let show_labels = s.config.icon_labels;
    let mut engines = row().w_full().gap(8.0);
    for preset in SEARCH_PRESETS.iter() {
        let active = s.config.search.name.eq_ignore_ascii_case(preset.name);
        let name = preset.name;
        let url = preset.url;
        let mark = match icons::site_pixels(name) {
            Some(px) => icons::brand_el(px, if show_labels { 20.0 } else { 24.0 }, 6.0),
            None => icon(&icons::SEARCH, 22.0).color(l.ink),
        };
        let tile_inner = if show_labels {
            col()
                .items_center()
                .gap(3.0)
                .child(mark)
                .child(text(name.to_string()).font(l.font(10.5, if active { 650.0 } else { 550.0 })).color(if active { l.ink } else { l.muted }))
        } else {
            mark
        };
        let mut tile = row()
            .key(format!("welcome-search-{}", name.to_ascii_lowercase()))
            .w(0.0)
            .grow(1.0)
            .h(54.0)
            .center()
            .radius(11.0)
            .fill(if active { l.space.alpha(0.18) } else { l.wash(0.035) })
            .hover_fill(if active { l.space.alpha(0.22) } else { l.wash(0.075) })
            .border(if active { 1.5 } else { 1.0 }, if active { l.space.alpha(0.75) } else { l.line })
            .cursor(Cursor::Pointer)
            .role("radio")
            .focusable(true)
            .focus_selected(active)
            .checked(active)
            .label(name)
            .on_hover_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
                if inside {
                    s.welcome.hovered_engine = Some(name);
                } else if s.welcome.hovered_engine == Some(name) {
                    s.welcome.hovered_engine = None;
                }
                tx.instant();
            })
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                crate::settings::select_search_preset(s, name, url);
                tx.animated();
            })
            .child(tile_inner);
        if active {
            tile = tile.child(
                row()
                    .size(15.0, 15.0)
                    .center()
                    .radius(7.5)
                    .fill(mix_oklab(l.space, l.ink, 0.45))
                    .pin(None, Some(5.0), Some(5.0), None)
                    .child(icon(&icons::CHECK, 9.0).color(Color::WHITE)),
            );
        }
        engines = engines.child(tile);
    }
    let shown_engine = s.welcome.hovered_engine.unwrap_or(s.config.search.name.as_str());
    let search_title = format!("SEARCH ENGINE · {shown_engine}");
    let search_card = section_card(l, &search_title, "Used when you type in the command bar.", engines);

    // 2. Space colour (pure swatch circles) + Transparency (progressive glass icons)
    let active_space = s.b.active_space;
    let cur_hue = s.b.current().hue;
    let has_own = s.b.current().color.is_some();
    let cur_colour_name = s
        .b
        .current()
        .color
        .clone()
        .unwrap_or_else(|| SWATCHES[cur_hue % SWATCHES.len()].to_string());
    let mut swatches = row().h(40.0).gap(10.0).center_y();
    for (i, &name) in SWATCHES.iter().enumerate() {
        let hex = s.theme.space_color(i);
        let c = color(hex);
        let selected = !has_own && cur_hue % s.theme.spaces.len() == i;
        let ring = if selected { l.ink } else { mix_oklab(c, l.ink, 0.28).alpha(0.45) };
        swatches = swatches.child(
            row()
                .key(format!("welcome-swatch-{i}"))
                .size(32.0, 32.0)
                .center()
                .radius(16.0)
                .fill(c)
                .border(if selected { 2.0 } else { 1.0 }, ring)
                .cursor(Cursor::Pointer)
                .role("radio")
                .checked(selected)
                .label(name)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    crate::settings::set_space_colour_for(s, active_space, SpaceColor::Palette(i), name);
                    tx.animated();
                })
                .child(if selected {
                    icon(&icons::CHECK, 14.0).color(l.ink)
                } else {
                    el()
                }),
        );
    }

    let mut glass_seg = row().w_full().padding(3.0).gap(3.0).radius(9.0).fill(l.wash(0.06));
    for (level, _) in TRANSPARENCY {
        let active = s.config.transparency.eq_ignore_ascii_case(level);
        let stroke = if active { l.ink } else { l.muted };
        glass_seg = glass_seg.child(
            row()
                .key(format!("welcome-glass-{level}"))
                .w(0.0)
                .grow(1.0)
                .h(34.0)
                .center()
                .radius(7.0)
                .fill(if active { l.surface } else { Color::TRANSPARENT })
                .hover_fill(if active { l.surface } else { l.wash(0.06) })
                .cursor(Cursor::Pointer)
                .role("radio")
                .checked(active)
                .label(cap_title(level))
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    crate::settings::set_transparency(s, level);
                    tx.animated();
                })
                .child(icon(icons::for_glass(level), 17.0).color(stroke)),
        );
    }

    let colour_title = format!("SPACE COLOUR · {cur_colour_name}");
    let glass_title = format!("WINDOW GLASS · {}", cap_title(&s.config.transparency));
    let look_row = row()
        .w_full()
        .gap(12.0)
        .child(
            col()
                .w(0.0)
                .grow(1.1)
                .child(section_card(l, &colour_title, "Tints the window frame softly.", swatches)),
        )
        .child(
            col()
                .w(0.0)
                .grow(0.9)
                .child(section_card(l, &glass_title, "Desktop blur behind the frame.", glass_seg)),
        );

    // 3. Sidebar side (icon-only) + Page colour scheme (sun / contrast / moon icons)
    let sidebar_seg = icon_segmented(
        l,
        "welcome-sidebar-side",
        &[("left", "Left", &icons::SIDEBAR_LEFT), ("right", "Right", &icons::SIDEBAR_RIGHT)],
        &s.config.sidebar.side,
        |s, val, tx| {
            set_sidebar_side(s, val);
            tx.animated();
        },
    );
    let scheme_seg = icon_segmented(
        l,
        "welcome-page-scheme",
        &[("light", "Light", &icons::SUN), ("system", "System", &icons::CONTRAST), ("dark", "Dark", &icons::MOON)],
        &s.config.pages.scheme,
        |s, val, tx| {
            crate::settings::set_page_scheme(s, val);
            tx.animated();
        },
    );

    let side_title = format!("SIDEBAR · {}", cap_title(&s.config.sidebar.side));
    let scheme_title = format!("PAGES · {}", cap_title(&s.config.pages.scheme));
    let layout_row = row()
        .w_full()
        .gap(12.0)
        .child(col().w(0.0).grow(0.85).child(section_card(l, &side_title, "Where your tabs live.", sidebar_seg)))
        .child(col().w(0.0).grow(1.15).child(section_card(l, &scheme_title, "Light or dark mode for sites.", scheme_seg)));

    col().w_full().gap(12.0).child(heading).child(search_card).child(look_row).child(layout_row)
}

fn section_card(l: &Look, label: &str, subtitle: &str, body: El) -> El {
    col()
        .w_full()
        .padding(14.0)
        .gap(10.0)
        .radius(12.0)
        .fill(l.wash(0.025))
        .border(1.0, l.line)
        .child(
            col()
                .gap(2.0)
                .child(text(label.to_string()).font(l.label()).color(l.muted))
                .child(text(subtitle.to_string()).font(l.small()).color(l.muted)),
        )
        .child(body)
}

fn icon_segmented(
    l: &Look,
    prefix: &'static str,
    options: &[(&'static str, &'static str, &'static rune::Icon)],
    current: &str,
    on_pick: fn(&mut State, &'static str, &mut Tx),
) -> El {
    let mut track = row().w_full().padding(3.0).gap(3.0).radius(9.0).fill(l.wash(0.06));
    for &(val, label, glyph) in options {
        let active = current.eq_ignore_ascii_case(val);
        track = track.child(
            row()
                .key(format!("{prefix}-{val}"))
                .w(0.0)
                .grow(1.0)
                .h(34.0)
                .center()
                .radius(7.0)
                .fill(if active { l.surface } else { Color::TRANSPARENT })
                .hover_fill(if active { l.surface } else { l.wash(0.06) })
                .cursor(Cursor::Pointer)
                .role("radio")
                .checked(active)
                .label(label)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| on_pick(s, val, tx))
                .child(icon(glyph, 17.0).color(if active { l.ink } else { l.muted })),
        );
    }
    track
}

// ---- Step 3: Migrate from another browser -------------------------------------------------------

fn step_migrate(s: &State, l: &Look) -> El {
    let heading = col()
        .w_full()
        .gap(4.0)
        .pb(14.0)
        .child(text("Bring your bookmarks & history").font(l.font(22.0, 620.0).tracking(-0.3)).color(l.ink))
        .child(
            text("Import from another browser on this Mac. Top bookmarks pin to your sidebar and everything becomes searchable in ⌘T.")
                .font(l.body())
                .color(l.muted)
                .wrap()
                .w_full(),
        );

    let list_items: Vec<DetectedBrowser> = if s.welcome.browsers.is_empty() {
        BrowserKind::ALL
            .into_iter()
            .map(|kind| DetectedBrowser {
                kind,
                installed: false,
                profile_path: None,
                needs_permission: false,
                note: if s.welcome.scanned_browsers { "Not found on this Mac".into() } else { "Checking…".into() },
            })
            .collect()
    } else {
        s.welcome.browsers.clone()
    };

    // Minimalist horizontal icon-only browser dock (Chrome, Arc, Safari, Brave, Firefox).
    // Neutral fill for all installed browsers; green is reserved strictly for Imported.
    let show_labels = s.config.icon_labels;
    let mut dock = row().key("welcome-browser-dock").w_full().gap(12.0).py(14.0);
    let mut status_summary: Option<(String, Color)> = None;
    let mut installed_names: Vec<&'static str> = Vec::new();
    let mut missing_names: Vec<&'static str> = Vec::new();
    for det in &list_items {
        let kind = det.kind;
        if det.installed {
            installed_names.push(kind.short());
        } else {
            missing_names.push(kind.short());
        }
        let state = s.welcome.import_state.get(&kind).cloned().unwrap_or(ImportState::Idle);
        let done = matches!(state, ImportState::Done(_));
        let running = matches!(state, ImportState::Running);
        let failed = matches!(state, ImportState::Failed(_));

        match &state {
            ImportState::Running => {
                status_summary = Some((format!("Importing from {}…", kind.name()), l.ink));
            }
            ImportState::Done(sum) => {
                status_summary = Some((
                    format!(
                        "{}: {} bookmarks ({} pinned) · {} history items",
                        kind.short(),
                        sum.bookmarks_added,
                        sum.pinned_added,
                        sum.history_added
                    ),
                    mix_oklab(color("#8CCB9B"), l.ink, 0.55),
                ));
            }
            ImportState::Failed(err) => {
                status_summary = Some((format!("{}: {err}", kind.short()), l.danger_tone().ink));
            }
            ImportState::Idle => {}
        }

        let tile_bg = if done {
            mix_oklab(l.surface, color("#8CCB9B"), 0.22)
        } else if det.installed {
            l.wash(0.035)
        } else {
            l.wash(0.015)
        };
        let tile_border = if done {
            mix_oklab(color("#8CCB9B"), l.ink, 0.30).alpha(0.55)
        } else if failed {
            l.danger_tone().border
        } else if det.installed {
            l.line
        } else {
            l.line.alpha(0.55)
        };
        let icon_el = icons::brand_el(icons::browser_pixels(kind), if show_labels || !det.installed { 32.0 } else { 38.0 }, 9.0);
        let tile_content = if !det.installed && !done {
            col()
                .items_center()
                .gap(5.0)
                .child(icon_el.opacity(0.55))
                .child(text("Not installed").font(l.font(10.0, 500.0)).color(l.muted.alpha(0.75)))
        } else if show_labels {
            col()
                .items_center()
                .gap(6.0)
                .child(icon_el)
                .child(text(kind.short().to_string()).font(l.font(11.0, 550.0)).color(l.ink))
        } else {
            icon_el
        };
        let mut tile = row()
            .key(format!("welcome-browser-{}", kind.id()))
            .w(0.0)
            .grow(1.0)
            .h(92.0)
            .center()
            .radius(16.0)
            .fill(tile_bg)
            .border(if done { 1.5 } else { 1.0 }, tile_border)
            .role("button")
            .focusable(det.installed)
            .aria_disabled(!det.installed)
            .label(if done {
                format!("Imported from {}", kind.name())
            } else if det.installed {
                format!("Import from {}", kind.name())
            } else {
                format!("{} (not installed)", kind.name())
            })
            .on_hover_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
                if inside {
                    s.welcome.hovered_browser = Some(kind);
                } else if s.welcome.hovered_browser == Some(kind) {
                    s.welcome.hovered_browser = None;
                }
                tx.instant();
            })
            .child(tile_content);

        // Corner badge only when imported or actively running.
        if done {
            tile = tile.child(
                row()
                    .size(20.0, 20.0)
                    .center()
                    .radius(10.0)
                    .fill(mix_oklab(color("#8CCB9B"), l.ink, 0.55))
                    .pin(None, Some(8.0), Some(8.0), None)
                    .child(icon(&icons::CHECK, 11.0).color(Color::WHITE)),
            );
        } else if running {
            tile = tile.child(
                el().size(8.0, 8.0)
                    .radius(4.0)
                    .fill(l.ink)
                    .pin(None, Some(10.0), Some(10.0), None),
            );
        }

        if det.installed && !done && !running {
            tile = tile
                .hover_fill(l.wash(0.08))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    start_import(s, kind);
                    tx.animated();
                });
        }

        dock = dock.child(tile);
    }

    let hover_summary = s.welcome.hovered_browser.and_then(|hk| {
        list_items.iter().find(|d| d.kind == hk).map(|d| {
            let col = if d.installed { l.ink } else { l.muted };
            let detail = if d.installed && d.needs_permission {
                "Click to choose a Bookmarks.plist file"
            } else {
                d.note.as_str()
            };
            (format!("{} — {detail}", d.kind.name()), col)
        })
    });
    let (status_line, status_col) = hover_summary.or(status_summary).unwrap_or_else(|| {
        if installed_names.is_empty() {
            (
                if s.welcome.scanned_browsers {
                    "No supported browsers detected on this Mac.".into()
                } else {
                    "Checking installed browsers…".into()
                },
                l.muted,
            )
        } else if missing_names.is_empty() {
            (format!("Ready to import: {} — click an icon to import.", installed_names.join(", ")), l.muted)
        } else {
            (
                format!(
                    "Ready to import: {} · Not installed: {}",
                    installed_names.join(", "),
                    missing_names.join(", ")
                ),
                l.muted,
            )
        }
    });

    let status_bar = row()
        .w_full()
        .px(14.0)
        .py(11.0)
        .gap(8.0)
        .center_y()
        .radius(11.0)
        .fill(l.wash(0.03))
        .border(1.0, l.line)
        .child(text(status_line).font(l.small()).color(status_col).wrap().grow(1.0).min_w(0.0));

    let privacy = row()
        .w_full()
        .pt(14.0)
        .gap(6.0)
        .center_y()
        .child(icon(&icons::LOCK, 13.0).color(l.muted))
        .child(
            text("Everything stays local on your Mac. Passwords and cookies are never copied.")
                .font(l.small())
                .color(l.muted),
        );

    col().w_full().gap(4.0).child(heading).child(dock).child(status_bar).child(privacy)
}

// ---- Step 4: Connect AI -------------------------------------------------------------------------

fn step_ai(s: &State, l: &Look) -> El {
    let heading = col()
        .w_full()
        .gap(4.0)
        .pb(14.0)
        .child(text("Connect your AI").font(l.font(22.0, 620.0).tracking(-0.3)).color(l.ink))
        .child(
            text("Link an account with one click, paste an API key, or use local Ollama. You can skip this and add one later.")
                .font(l.body())
                .color(l.muted)
                .wrap()
                .w_full(),
        );

    let openrouter_card = ai_provider_card(
        s,
        l,
        AiProvider::OpenRouter,
        "#B9A3E3",
        "OpenRouter",
        Some("1-click · All models"),
        "One sign-in for Claude, GPT, Gemini, and open models. Pay-as-you-go or bring your own keys.",
        "Sign in with OpenRouter",
        "sk-or-v1-…",
    );

    let chatgpt_card = ai_provider_card(
        s,
        l,
        AiProvider::ChatGpt,
        "#8CCB9B",
        "ChatGPT (OpenAI)",
        Some("Subscription or key"),
        "Use your ChatGPT Plus / Pro subscription via Sign in with ChatGPT, or paste an OpenAI API key.",
        "Sign in with ChatGPT",
        "sk-…",
    );

    let ollama_card = ollama_provider_card(s, l);

    let mut content = col()
        .w_full()
        .gap(10.0)
        .child(heading)
        .child(openrouter_card)
        .child(chatgpt_card)
        .child(ollama_card);

    if let Some((msg, is_err)) = &s.welcome.ai_feedback {
        let tone_color = if *is_err {
            l.danger_tone().ink
        } else {
            mix_oklab(color("#8CCB9B"), l.ink, 0.55)
        };
        content = content.child(
            row()
                .w_full()
                .px(12.0)
                .py(9.0)
                .gap(8.0)
                .center_y()
                .radius(9.0)
                .fill(if *is_err { l.danger_tone().fill } else { mix_oklab(l.surface, color("#8CCB9B"), 0.18) })
                .border(1.0, if *is_err { l.danger_tone().border } else { l.line })
                .child(text(msg.clone()).font(l.small()).color(tone_color)),
        );
    }

    content.child(
        row()
            .w_full()
            .pt(6.0)
            .gap(6.0)
            .center_y()
            .child(icon(&icons::LOCK, 13.0).color(l.muted))
            .child(
                text("API keys and tokens are stored in macOS Keychain — never written to config.toml.")
                    .font(l.small())
                    .color(l.muted),
            ),
    )
}

#[allow(clippy::too_many_arguments)]
fn ai_provider_card(
    s: &State,
    l: &Look,
    provider: AiProvider,
    swatch_hex: &str,
    title: &str,
    pill: Option<&str>,
    desc: &str,
    oauth_label: &str,
    placeholder: &str,
) -> El {
    let connected = s.welcome.connected_ai == Some(provider);
    let busy = s.welcome.ai_busy == Some(provider);
    let editing_key = s.welcome.key_entry == Some(provider);
    let _ = swatch_hex;

    let mut title_row = row().gap(8.0).center_y().child(text(title.to_string()).font(l.strong()).color(l.ink));
    if let Some(p) = pill {
        title_row = title_row.child(
            row()
                .h(20.0)
                .px(7.0)
                .center_y()
                .radius(10.0)
                .fill(l.wash(0.06))
                .child(text(p.to_string()).font(l.font(10.5, 600.0)).color(l.muted)),
        );
    }

    let controls = if connected {
        row()
            .h(30.0)
            .px(12.0)
            .gap(5.0)
            .center_y()
            .radius(8.0)
            .fill(mix_oklab(l.surface, color("#8CCB9B"), 0.25))
            .child(icon(&icons::CHECK, 13.0).color(mix_oklab(color("#8CCB9B"), l.ink, 0.55)))
            .child(text("Connected").font(l.small()).color(mix_oklab(color("#8CCB9B"), l.ink, 0.55)))
    } else {
        row()
            .gap(6.0)
            .center_y()
            .child(
                row()
                    .key(format!("welcome-ai-key-toggle-{}", provider.id()))
                    .h(30.0)
                    .px(10.0)
                    .center_y()
                    .radius(8.0)
                    .border(1.0, l.line)
                    .hover_fill(l.wash(0.07))
                    .cursor(Cursor::Pointer)
                    .role("button")
                    .label(format!("Use API key for {title}"))
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        if s.welcome.key_entry == Some(provider) {
                            s.welcome.key_entry = None;
                        } else {
                            s.welcome.key_entry = Some(provider);
                            s.welcome.key_input = TextEdit::new("");
                        }
                        tx.animated();
                    })
                    .child(text(if editing_key { "Cancel" } else { "API key" }).font(l.small()).color(l.muted)),
            )
            .child(
                row()
                    .key(format!("welcome-ai-oauth-{}", provider.id()))
                    .h(30.0)
                    .px(12.0)
                    .center_y()
                    .radius(8.0)
                    .fill(l.ink)
                    .hover_fill(l.ink.alpha(0.86))
                    .cursor(Cursor::Pointer)
                    .role("button")
                    .label(oauth_label)
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        start_oauth(s, provider);
                        tx.animated();
                    })
                    .child(text(if busy { "Waiting…" } else { oauth_label }).font(l.small()).color(Color::WHITE)),
            )
    };

    let mut card = col()
        .key(format!("welcome-ai-{}", provider.id()))
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(10.0)
        .radius(12.0)
        .fill(if connected { mix_oklab(l.surface, color("#8CCB9B"), 0.08) } else { l.wash(0.025) })
        .border(1.0, if connected { mix_oklab(color("#8CCB9B"), l.ink, 0.25).alpha(0.45) } else { l.line })
        .child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(
                    row()
                        .size(38.0, 38.0)
                        .center()
                        .radius(10.0)
                        .fill(l.surface)
                        .border(1.0, l.line)
                        .child(icons::brand_el(icons::ai_pixels(provider), 24.0, 6.0)),
                )
                .child(
                    col()
                        .w(0.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .child(title_row)
                        .child(text(desc.to_string()).font(l.small()).color(l.muted).wrap().w_full()),
                )
                .child(controls),
        );

    if editing_key {
        let input_row = row()
            .w_full()
            .gap(8.0)
            .center_y()
            .pt(2.0)
            .child(
                row()
                    .grow(1.0)
                    .h(34.0)
                    .px(10.0)
                    .center_y()
                    .radius(8.0)
                    .fill(l.surface)
                    .border(1.0, l.line)
                    .child(
                        text_input(&s.welcome.key_input, l.body())
                            .key(format!("welcome-ai-key-input-{}", provider.id()))
                            .autofocus()
                            .single_line()
                            .label(format!("{} API key", provider.name()))
                            .placeholder(placeholder, l.muted)
                            .color(l.ink)
                            .caret(l.accent, l.accent.alpha(0.24))
                            .grow(1.0)
                            .min_w(0.0)
                            .h(30.0)
                            .align_y(rune::Align::Center)
                            .on_edit(|s: &mut State| &mut s.welcome.key_input)
                            .on_input_key(move |s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                                if ev.key == Key::Enter {
                                    submit_api_key(s, provider);
                                    tx.animated();
                                    true
                                } else {
                                    false
                                }
                            }),
                    ),
            )
            .child(
                row()
                    .key(format!("welcome-ai-key-save-{}", provider.id()))
                    .h(34.0)
                    .px(14.0)
                    .center_y()
                    .radius(8.0)
                    .fill(l.ink)
                    .hover_fill(l.ink.alpha(0.86))
                    .cursor(Cursor::Pointer)
                    .role("button")
                    .label("Verify and save key")
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        submit_api_key(s, provider);
                        tx.animated();
                    })
                    .child(text(if busy { "Checking…" } else { "Verify & save" }).font(l.small()).color(Color::WHITE)),
            );
        card = card.child(input_row);
    }

    card
}

fn ollama_provider_card(s: &State, l: &Look) -> El {
    let connected = s.welcome.connected_ai == Some(AiProvider::Ollama);

    let (status_line, is_running) = match &s.welcome.ollama {
        OllamaStatus::Checking => ("Checking localhost:11434…".to_string(), false),
        OllamaStatus::Running { models } if models.is_empty() => (
            "Running on localhost:11434 (pull a model with `ollama pull llama3.2`)".to_string(),
            true,
        ),
        OllamaStatus::Running { models } => {
            let preview: Vec<&str> = models.iter().take(3).map(String::as_str).collect();
            (format!("Running locally · {}", preview.join(", ")), true)
        }
        OllamaStatus::NotRunning => (
            "Not running on localhost:11434. Start Ollama to use local models with zero keys.".to_string(),
            false,
        ),
    };

    let action = if connected {
        row()
            .h(30.0)
            .px(12.0)
            .gap(5.0)
            .center_y()
            .radius(8.0)
            .fill(mix_oklab(l.surface, color("#8CCB9B"), 0.25))
            .child(icon(&icons::CHECK, 13.0).color(mix_oklab(color("#8CCB9B"), l.ink, 0.55)))
            .child(text("Connected").font(l.small()).color(mix_oklab(color("#8CCB9B"), l.ink, 0.55)))
    } else if is_running {
        row()
            .key("welcome-ai-ollama-use")
            .h(30.0)
            .px(14.0)
            .center_y()
            .radius(8.0)
            .fill(l.ink)
            .hover_fill(l.ink.alpha(0.86))
            .cursor(Cursor::Pointer)
            .role("button")
            .label("Use Ollama")
            .on_press(|s: &mut State, tx: &mut rune::Tx| {
                connect_ollama(s);
                tx.animated();
            })
            .child(text("Use Ollama").font(l.small()).color(Color::WHITE))
    } else {
        row()
            .key("welcome-ai-ollama-retry")
            .h(30.0)
            .px(12.0)
            .center_y()
            .radius(8.0)
            .border(1.0, l.line)
            .hover_fill(l.wash(0.07))
            .cursor(Cursor::Pointer)
            .role("button")
            .label("Check again")
            .on_press(|s: &mut State, tx: &mut rune::Tx| {
                start_ollama_probe(s);
                tx.animated();
            })
            .child(text("Check again").font(l.small()).color(l.ink))
    };

    row()
        .key("welcome-ai-ollama")
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(12.0)
        .center_y()
        .radius(12.0)
        .fill(if connected { mix_oklab(l.surface, color("#8CCB9B"), 0.08) } else { l.wash(0.025) })
        .border(1.0, if connected { mix_oklab(color("#8CCB9B"), l.ink, 0.25).alpha(0.45) } else { l.line })
        .child(
            row()
                .size(38.0, 38.0)
                .center()
                .radius(10.0)
                .fill(l.surface)
                .border(1.0, l.line)
                .child(icons::brand_el(icons::ai_pixels(AiProvider::Ollama), 24.0, 6.0)),
        )
        .child(
            col()
                .w(0.0)
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(text("Ollama").font(l.strong()).color(l.ink))
                        .child(
                            row()
                                .h(20.0)
                                .px(7.0)
                                .center_y()
                                .radius(10.0)
                                .fill(l.wash(0.06))
                                .child(text("Local · Zero key").font(l.font(10.5, 600.0)).color(l.muted)),
                        ),
                )
                .child(text(status_line).font(l.small()).color(l.muted).wrap().w_full()),
        )
        .child(action)
}

// ---- Step 5: Default browser --------------------------------------------------------------------

fn step_default_browser(s: &State, l: &Look) -> El {
    let is_default = s.welcome.default_browser == DefaultBrowserStatus::IsDefault;
    let emblem_tint = if is_default { color("#8CCB9B") } else { l.space };
    let emblem_bg = mix_oklab(l.surface, emblem_tint, 0.28);
    let emblem_border = mix_oklab(emblem_tint, l.ink, 0.25).alpha(0.45);
    let emblem_fg = mix_oklab(emblem_tint, l.ink, 0.55);

    let current_browser_px = match &s.welcome.default_browser {
        DefaultBrowserStatus::Other { current_name: Some(name) } => icons::browser_name_pixels(name),
        _ => None,
    };
    let emblem = if let Some(prev_px) = current_browser_px {
        row()
            .gap(14.0)
            .center_y()
            .child(
                row()
                    .size(56.0, 56.0)
                    .center()
                    .radius(16.0)
                    .fill(l.wash(0.04))
                    .border(1.0, l.line)
                    .child(icons::brand_el(prev_px, 32.0, 8.0)),
            )
            .child(icon(&icons::FORWARD, 16.0).color(l.muted.alpha(0.65)))
            .child(
                row()
                    .size(56.0, 56.0)
                    .center()
                    .radius(16.0)
                    .fill(emblem_bg)
                    .border(1.0, emblem_border)
                    .child(icon(&icons::SPARK, 26.0).color(emblem_fg)),
            )
    } else {
        row()
            .size(60.0, 60.0)
            .center()
            .radius(18.0)
            .fill(emblem_bg)
            .border(1.0, emblem_border)
            .child(icon(if is_default { &icons::CHECK } else { &icons::SPARK }, 28.0).color(emblem_fg))
    };

    let hero = col()
        .w_full()
        .items_center()
        .gap(12.0)
        .pt(14.0)
        .pb(22.0)
        .child(emblem)
        .child(
            text(if is_default { "Lointain is your default browser" } else { "Make Lointain your default browser" })
                .font(l.font(24.0, 620.0).tracking(-0.35))
                .color(l.ink),
        )
        .child(
            text("Links you click in Mail, Slack, Messages, and Terminal will open straight in Lointain.")
                .font(l.body())
                .color(l.muted)
                .wrap()
                .align(rune::Align::Center)
                .max_w(440.0),
        );

    let (status_title, status_sub) = match &s.welcome.default_browser {
        DefaultBrowserStatus::Checking => (
            "Checking your current default browser…".to_string(),
            "This only takes a moment.".to_string(),
        ),
        DefaultBrowserStatus::IsDefault => (
            "All set".to_string(),
            "Web links (http and https) open in Lointain.".to_string(),
        ),
        DefaultBrowserStatus::Other { current_name: Some(name) } => (
            format!("Currently set to {name}"),
            "macOS will show a quick confirmation prompt when you switch.".to_string(),
        ),
        DefaultBrowserStatus::Other { current_name: None } => (
            "Not set as default yet".to_string(),
            "macOS will show a quick confirmation prompt when you switch.".to_string(),
        ),
        DefaultBrowserStatus::NotBundled => (
            "Running outside Lointain.app".to_string(),
            "Open Lointain.app or pick Lointain in System Settings → Desktop & Dock.".to_string(),
        ),
    };

    let mut actions = row().gap(10.0).center_y().justify_center().pt(6.0);
    if !is_default {
        actions = actions.child(
            row()
                .key("welcome-set-default")
                .h(38.0)
                .px(18.0)
                .gap(7.0)
                .center_y()
                .radius(10.0)
                .fill(l.ink)
                .hover_fill(l.ink.alpha(0.86))
                .cursor(Cursor::Pointer)
                .role("button")
                .label("Set as default browser")
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    request_default_browser(s);
                    tx.animated();
                })
                .child(icon(&icons::GLOBE, 15.0).color(Color::WHITE))
                .child(text("Set as default browser").font(l.strong()).color(Color::WHITE)),
        );
    }
    actions = actions.child(
        row()
            .key("welcome-open-sys-settings")
            .h(38.0)
            .px(14.0)
            .center_y()
            .radius(10.0)
            .border(1.0, l.line)
            .hover_fill(l.wash(0.07))
            .cursor(Cursor::Pointer)
            .role("button")
            .label("Open System Settings")
            .on_press(|s: &mut State, tx: &mut rune::Tx| {
                if s.dir.as_os_str() != "/nonexistent" {
                    if let Err(e) = default_browser::open_system_settings() {
                        s.welcome.default_feedback = Some((e, true));
                    }
                }
                tx.animated();
            })
            .child(text("Open System Settings").font(l.strong()).color(l.ink)),
    );

    let status_card = col()
        .w_full()
        .max_w(500.0)
        .padding(18.0)
        .gap(10.0)
        .items_center()
        .radius(14.0)
        .fill(if is_default { mix_oklab(l.surface, color("#8CCB9B"), 0.09) } else { l.wash(0.025) })
        .border(1.0, if is_default { mix_oklab(color("#8CCB9B"), l.ink, 0.25).alpha(0.45) } else { l.line })
        .child(text(status_title).font(l.strong()).color(l.ink))
        .child(text(status_sub).font(l.small()).color(l.muted).wrap().align(rune::Align::Center).max_w(420.0))
        .child(actions);

    let mut content = col().w_full().items_center().gap(12.0).child(hero).child(status_card);

    if let Some((msg, is_err)) = &s.welcome.default_feedback {
        let tone_color = if *is_err {
            l.danger_tone().ink
        } else {
            mix_oklab(color("#8CCB9B"), l.ink, 0.55)
        };
        content = content.child(
            row()
                .w_full()
                .max_w(500.0)
                .px(12.0)
                .py(9.0)
                .justify_center()
                .radius(9.0)
                .fill(if *is_err { l.danger_tone().fill } else { mix_oklab(l.surface, color("#8CCB9B"), 0.18) })
                .border(1.0, if *is_err { l.danger_tone().border } else { l.line })
                .child(text(msg.clone()).font(l.small()).color(tone_color).wrap().align(rune::Align::Center)),
        );
    }

    content
}

#[cfg(test)]
mod tests {
    use super::*;
    use lointain_core::config::Config;

    #[test]
    fn welcome_flow_steps_and_persists_settings_and_ai() {
        let dir = std::env::temp_dir().join(format!("lointain-welcome-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        crate::files::ensure_defaults(&dir);

        let mut s = State::demo();
        s.dir = dir.clone();
        s.open_welcome();
        assert!(s.welcome.open);
        assert_eq!(s.welcome.step, Step::Welcome);

        assert_eq!(s.welcome.step.next(), Some(Step::LookAndSearch));
        s.welcome.step = Step::LookAndSearch;
        crate::settings::select_search_preset(&mut s, "Kagi", "https://kagi.com/search?q={}");
        crate::settings::set_transparency(&mut s, "high");
        set_sidebar_side(&mut s, "right");

        s.welcome.ollama = OllamaStatus::Running { models: vec!["llama3.2".into()] };
        connect_ollama(&mut s);
        assert_eq!(s.welcome.connected_ai, Some(AiProvider::Ollama));

        let saved = Config::parse(&std::fs::read_to_string(dir.join("config.toml")).unwrap()).unwrap();
        assert_eq!(saved.search.name, "Kagi");
        assert_eq!(saved.transparency, "high");
        assert_eq!(saved.sidebar.side, "right");
        assert_eq!(saved.ai.provider, "ollama");
        assert_eq!(saved.ai.model, "llama3.2");
        assert_eq!(saved.ai.endpoint, "http://127.0.0.1:11434");

        s.finish_welcome();
        assert!(!s.welcome.open);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn welcome_renders_without_overflow_at_desktop_and_minimum_sizes() {
        use rune::{Env, Runtime};

        for size in [(1320.0, 860.0), (720.0, 480.0)] {
            for step in Step::ALL {
                let mut s = State::demo();
                s.welcome.seed_demo(step);
                let mut rt = Runtime::new(s, crate::view::view, size, Env::new(true, 1.0));
                rt.frame(0.0);
                rt.frame(1.0);
                let elems = rt.elements();
                let card = elems.iter().find(|e| e.key.as_deref() == Some("welcome-card")).expect("welcome-card").rect;
                let next = elems.iter().find(|e| e.key.as_deref() == Some("welcome-next")).expect("welcome-next").rect;
                assert!(
                    card[0] >= -1.0 && card[0] + card[2] <= size.0 + 1.0 && card[1] >= -1.0 && card[1] + card[3] <= size.1 + 1.0,
                    "{step:?} {size:?}: welcome-card {card:?} overflows window"
                );
                assert!(
                    next[1] + next[3] <= size.1 + 1.0,
                    "{step:?} {size:?}: welcome-next footer button {next:?} clipped below window height {}",
                    size.1
                );
                if step == Step::Migrate {
                    for kind in BrowserKind::ALL {
                        let key = format!("welcome-browser-{}", kind.id());
                        let el = elems.iter().find(|e| e.key.as_deref() == Some(key.as_str())).expect(&key);
                        assert!(el.label.as_deref().is_some_and(|l| !l.is_empty()), "{key} must keep accessible label");
                    }
                }
                if step == Step::LookAndSearch {
                    for preset in SEARCH_PRESETS {
                        let key = format!("welcome-search-{}", preset.name.to_ascii_lowercase());
                        let el = elems.iter().find(|e| e.key.as_deref() == Some(key.as_str())).expect(&key);
                        assert!(el.label.as_deref().is_some_and(|l| !l.is_empty()), "{key} must keep accessible label");
                    }
                }
            }
        }
    }
}
