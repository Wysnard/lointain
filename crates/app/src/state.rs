//! The app's state and every method that changes it. Views read `State`; handlers call these.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use lointain_core::commands::{self, Action, HistoryEntry, Item, ModCommand, Sources, Target};
use lointain_core::config::Config;
use lointain_core::scope::{self, BarScope, CommandScope, FollowupItem, FollowupTarget, PickSearchOutcome};
use lointain_core::session;
use lointain_core::theme::Theme;
use lointain_core::url::{self, Typed};
use lointain_core::{Browser, SpaceId, TabId};
use lointain_engine as engine;
use lointain_engine::Command;
use lointain_engine::seam::Host;
use rune::{TextEdit, Tx};

use crate::files;
use crate::mods::{self, Mods};

/// The bar's "Keyboard shortcuts" command (opens Settings → Shortcuts).
const KEYS_COMMAND: &str = "lointain:keys";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarMode {
    /// Cmd+T: what you pick opens in a new tab (or switches to an open one).
    NewTab,
    /// Cmd+L: what you pick replaces the current tab's page.
    Edit,
    /// Cmd+F: find in page (see `find.rs`).
    Find,
    /// "Split with…": pick another tab of this space to show beside this one.
    SplitWith,
    /// ⌥⌘T: what you pick opens beside this tab, in a split.
    NewSplit,
}

pub struct Bar {
    pub open: bool,
    pub mode: BarMode,
    pub query: TextEdit,
    pub sel: usize,
    /// When it opened (app clock, seconds), for the key-to-frame timing.
    pub opened_at: Option<std::time::Instant>,
    pub first_frame_ms: Option<f64>,
    /// When the bar's window last lost focus while open. Chromium takes focus for itself while a
    /// page loads or a tab switches, so the bar waits a moment and then either takes focus back
    /// (Lointain is still the active app) or closes (the person went to another app).
    /// When the bar lost focus, on the app clock (seconds); NaN until the next poll stamps it,
    /// as callers that blur it have no clock. Settled in `bar::settle_focus`.
    pub blurred: Option<f64>,
    /// True after Backspace dismissed an inline host completion (or while deleting), until the
    /// user types forward again.
    pub completion_dismissed: bool,
    /// Byte length of `query.text` after the last edit, to distinguish typing from deleting.
    pub last_len: usize,
    /// Current search suggestions for the typed query (never shown in private browsing).
    pub suggestions: Vec<String>,
    /// Last suggest request URL sent to the background worker (avoids duplicate fetches).
    pub suggest_url: Option<String>,
    /// Generation id of the latest suggest request or cancel.
    pub suggest_gen: u64,
    /// Active Tab follow-up scope chip (`None` in the main command bar).
    pub scope: Option<BarScope>,
    /// Prior unscoped query restored when popping `scope` via Backspace or Escape.
    pub saved_query: String,
    /// Swallows held-Backspace key-repeat events right after popping a scope until Backspace is
    /// released (or a fresh non-repeat tap arrives), so holding Backspace never eats the restored
    /// unscoped query regardless of wall-clock repeat speed.
    pub pop_swallow_repeat: bool,
    /// Last window-space pointer position seen over the bar list, so a motionless resting pointer
    /// never steals selection when a new list opens underneath it.
    pub last_pointer: Option<[f32; 2]>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Nav {
    pub back: bool,
    pub forward: bool,
}

/// Where the page windows are: the active tab's (none: no page) and a split partner's.
pub type Shown = (Option<TabId>, [f32; 4], Option<(TabId, [f32; 4])>);

pub struct State {
    pub dir: PathBuf,
    pub config: Config,
    pub theme: Theme,
    pub b: Browser,
    pub history: Vec<HistoryEntry>,
    pub created: HashSet<TabId>,
    pub nav: HashMap<TabId, Nav>,
    pub favicons: HashMap<TabId, rune::Pixels>,
    /// Each site's last icon, kept on disk, so restored tabs show it before they load.
    pub host_icons: HashMap<String, rune::Pixels>,
    /// Tabs whose page failed to load (no such host, offline), until they load again.
    pub failed: std::collections::HashSet<TabId>,
    /// The tab last scrolled into view in the sidebar.
    pub revealed: Option<TabId>,
    /// Toast queue for bottom-center floating action feedback (completed actions auto-dismiss,
    /// errors stay until dismissed, and a passing note restores any held error).
    pub toast: lointain_core::toast::ToastQueue,
    /// Last Rune virtual clock (seconds) used to advance `toast` auto-dismiss timers (`None` when
    /// idle or freshly pushed).
    pub toast_last_clock: Option<f64>,
    /// Last laid-out `[width, height]` of the toast pill from `on_layout` (used to size the live
    /// overlay panel tightly around the pill's real bounds without character-count guessing).
    pub toast_measured_size: Option<[f32; 2]>,
    /// Last rect sent to `Host::ToastOverlay`, so idle frames send zero host calls.
    pub toast_overlay_rect: Option<[f64; 4]>,
    /// Whether the live toast overlay window has been registered and attached.
    pub toast_overlay_attached: bool,
    /// Whether `Host::ExcludeFromParent` has been sent for the toast window.
    pub toast_excluded: bool,
    /// Virtual clock deadline (seconds) to keep the live toast overlay panel visible while its
    /// ~220ms exit opacity fade finishes, before ordering it out.
    pub toast_exit_until: Option<f64>,
    /// An address typed into a tab that Chromium has not reported taking yet.
    pub pending: HashMap<TabId, String>,
    /// Tabs whose page Chromium says came over a valid secure connection (the lock).
    pub secure: HashMap<TabId, bool>,
    pub find: crate::find::Find,
    /// The origin each tab's favicon was last fetched for.
    pub favicon_origin: HashMap<TabId, String>,
    pub slot: Option<[f32; 4]>,
    /// The page windows last placed: the active tab's and its rect, and a split partner's.
    pub shown: Option<Shown>,
    /// A tab dragged over the page, and the edge it would land on.
    pub drop_preview: Option<(TabId, lointain_core::Side)>,
    /// The split's divider is being dragged.
    pub divider_held: bool,
    /// The split's share when a divider drag began, restored if the drag is cancelled (Escape).
    pub divider_start_share: Option<u16>,
    /// Laid-out rect and scroll offset of the sidebar's scrollable tab list while dragging, so
    /// wheel/trackpad scrolling updates `drag.over` and the insert line in lockstep.
    pub tab_list_rect: Option<[f32; 4]>,
    pub tab_list_scroll: std::rc::Rc<std::cell::Cell<f32>>,
    pub tab_list_scroll_seen: f32,
    /// How far the page has moved aside for a dragged tab, 0 (whole card) to 1 (its half), and
    /// when that started (NaN until the next poll stamps it).
    pub preview_t: f32,
    pub preview_start: Option<f64>,
    pub bar: Bar,
    pub hovered: Option<TabId>,
    /// Extension tile currently hovered in the sidebar (shows its close `×` when open).
    pub hovered_ext: Option<String>,
    /// A tab being dragged in the sidebar, and where it would land (`drag.rs`).
    pub drag: Option<crate::drag::Drag>,
    /// The tab the last drop landed, which alone animates in (a space switch redraws every
    /// row, and they must not slide or fade then).
    pub landed: Option<TabId>,
    /// The last move to another space, while its note can still undo it.
    pub undo: Option<crate::drag::Undo>,
    /// The spaces' row keeps its named chips after a drop on one, until the pointer leaves it.
    pub chips: bool,
    /// Cookies are kept with the real macOS keychain (not Chromium's mock one).
    pub real_keychain: bool,
    /// When the first page of this launch started loading, until any page finishes: Chromium
    /// waits on the keychain before it loads anything, and its prompt can open out of sight.
    pub first_load: Option<std::time::Instant>,
    /// No page has finished loading yet this launch.
    pub nothing_loaded: bool,
    pub mods: Mods,
    pub mod_commands: Vec<ModCommand>,
    pub closed: Vec<(SpaceId, String)>,
    pub sidebar: bool,
    /// How far the sidebar is out, 0 (hidden) to 1 (shown). Eases toward `sidebar`.
    pub sidebar_shown: f32,
    /// A running sidebar animation: (start clock, value at start). Start is NaN until the
    /// first poll of the animation stamps it.
    pub sidebar_anim: Option<(f64, f32)>,
    pub tick: u64,
    pub saver: Option<files::Saver>,
    pub suggester: Option<crate::suggest::Suggester>,
    pub dirty: bool,
    /// Lointain's Quit ran (⌘Q, the bar): the app is ending.
    pub quitting: bool,
    pub reload_files: bool,
    pub engine_live: bool,
    /// Chromium, as commands out and events in: the real one live, a replayed trace in tests.
    pub engine: Box<dyn engine::Engine>,
    pub bar_window: Option<rune::WindowHandle>,
    pub drag_window: Option<rune::WindowHandle>,
    pub toast_window: Option<rune::WindowHandle>,
    pub drag_overlay_shown: bool,
    pub drag_overlay_attached: bool,
    /// The light or dark system appearance last given to the windows (`true` = dark), so the
    /// bar's system blur and the traffic lights follow the theme, not the Mac's setting.
    pub scheme: Option<bool>,
    /// Loaded extensions (startup unpacked + Chromium profile), for address bar buttons and the bar.
    pub extensions: Vec<crate::extensions::Extension>,
    /// Validated unpacked extension folders passed to Chromium at startup (from config.toml / env).
    pub unpacked_extensions: Vec<PathBuf>,
    pub renaming: Option<(SpaceId, TextEdit)>,
    /// Headless snapshots draw the bar inside the main window.
    pub bar_inline: bool,
    /// keys.toml, laid over the defaults (the last good version when the file has a mistake).
    pub keymap: lointain_core::keys::Keymap,
    /// The extension whose popup is open over the page, by id.
    pub popover: Option<String>,
    /// Downloads this session, newest last, until dismissed.
    pub downloads: Vec<crate::downloads::Item>,
    /// Extension icons, by extension id.
    pub extension_icons: HashMap<String, rune::Pixels>,
    /// The window's place from the last run, until it has been put back.
    pub saved_window: Option<lointain_core::window::Saved>,
    /// The window's frame as last seen, when it last moved, and whether that place is saved.
    pub window_seen: Option<([f64; 4], std::time::Instant, bool)>,
    /// Pages opened in this private session, for the ending's "N pages closed".
    pub private_pages: usize,
    /// When End was first clicked with several private tabs open: a second click within a few
    /// seconds ends private browsing.
    pub end_armed: Option<std::time::Instant>,
    /// The colour and transparency panel at the foot of the sidebar is open.
    pub appearance_open: bool,
    /// True when opening the appearance panel temporarily revealed a hidden sidebar, so closing
    /// the panel restores it.
    pub appearance_revealed_sidebar: bool,
    /// True after clicking `#` in the appearance panel, so committing a custom hex reopens it.
    pub return_to_appearance: bool,
    /// Native Settings screen state (drawn inside the page card while `settings.open` is true).
    pub settings: crate::settings::SettingsState,
    /// First-run Welcome & Setup flow state.
    pub welcome: crate::welcome::WelcomeState,
}

impl State {
    /// A state with no files and no engine: headless snapshots and tests.
    pub fn demo() -> State {
        let theme = Theme::default_theme();
        let mut b = Browser::new("Personal");
        let s = b.active_space;
        let demo = [
            ("https://en.wikipedia.org/wiki/Lointain", "Lointain — Wikipedia"),
            ("https://news.ycombinator.com/", "Hacker News"),
            ("https://github.com/anomalyco/rune", "anomalyco/rune: a GPU UI framework"),
            ("https://www.figma.com/files", "Figma — Recent files"),
            ("https://music.example.com/", "Night drive — playlist"),
        ];
        for (u, t) in demo {
            let id = b.new_tab(s, u).unwrap();
            let tab = b.tab_mut(id).unwrap();
            tab.title = t.into();
            tab.loading = false;
        }
        let first = b.current().tabs[0];
        let second = b.current().tabs[1];
        b.pin(first).unwrap();
        b.pin(second).unwrap();
        let sel = b.current().tabs[1];
        b.select_tab(sel).unwrap();
        let w = b.new_space("Work");
        for (u, t) in [("https://linear.app/", "Linear — My issues"), ("https://docs.rs/", "Docs.rs")] {
            let id = b.new_tab(w, u).unwrap();
            let tab = b.tab_mut(id).unwrap();
            tab.title = t.into();
            tab.loading = false;
        }
        b.new_space("Reading");
        b.switch_space(s).unwrap();
        let mut history = vec![];
        for (i, (u, t)) in [("https://en.wikipedia.org/wiki/Arc_(web_browser)", "Arc (web browser) - Wikipedia"), ("https://www.rust-lang.org/", "Rust Programming Language")].iter().enumerate() {
            session::visit(&mut history, u, t, i as u64, 1000);
        }
        // Demo data for headless scenes: no Chromium, so an empty replay answers.
        let mut st = State::with(PathBuf::from("/nonexistent"), Config::default(), theme, b, history, Mods::default(), Box::new(engine::seam::Replay::new(vec![])));
        st.bar_inline = true;
        st
    }

    /// A browser state talking to Chromium through `engine`: the real one live (`seam::live()`),
    /// a replay in tests. Given here, before anything can send, so nothing reaches another engine.
    pub fn with(dir: PathBuf, config: Config, theme: Theme, b: Browser, history: Vec<HistoryEntry>, mods: Mods, engine: Box<dyn engine::Engine>) -> State {
        let mod_commands = mods.commands();
        let last_visit = history.iter().map(|h| h.last).max().unwrap_or(0);
        let mut settings = crate::settings::SettingsState::default();
        settings.sync_from(&config, b.current().color.as_deref());
        State {
            sidebar: config.sidebar.visible,
            sidebar_shown: if config.sidebar.visible { 1.0 } else { 0.0 },
            sidebar_anim: None,
            dir,
            config,
            theme,
            b,
            history,
            created: HashSet::new(),
            nav: HashMap::new(),
            favicons: HashMap::new(),
            host_icons: HashMap::new(),
            find: Default::default(),
            favicon_origin: HashMap::new(),
            slot: None,
            shown: None,
            drop_preview: None,
            divider_held: false,
            divider_start_share: None,
            tab_list_rect: None,
            tab_list_scroll: std::rc::Rc::new(std::cell::Cell::new(0.0)),
            tab_list_scroll_seen: 0.0,
            preview_t: 0.0,
            preview_start: None,
            bar: Bar {
                open: false,
                mode: BarMode::NewTab,
                query: TextEdit::new(""),
                sel: 0,
                opened_at: None,
                first_frame_ms: None,
                blurred: None,
                completion_dismissed: false,
                last_len: 0,
                suggestions: vec![],
                suggest_url: None,
                suggest_gen: 0,
                scope: None,
                saved_query: String::new(),
                pop_swallow_repeat: false,
                last_pointer: None,
            },
            hovered: None,
            hovered_ext: None,
            drag: None,
            landed: None,
            undo: None,
            chips: false,
            failed: Default::default(),
            revealed: None,
            toast: lointain_core::toast::ToastQueue::new(),
            toast_last_clock: None,
            toast_measured_size: None,
            toast_overlay_rect: None,
            toast_overlay_attached: false,
            toast_excluded: false,
            toast_exit_until: None,
            pending: HashMap::new(),
            secure: HashMap::new(),
            real_keychain: false,
            first_load: None,
            nothing_loaded: true,
            mods,
            mod_commands,
            closed: vec![],
            // History's order goes on from the last launch, so today's pages are the newest.
            tick: last_visit,
            saver: None,
            suggester: None,
            dirty: false,
            quitting: false,
            reload_files: false,
            engine_live: false,
            engine,
            bar_window: None,
            drag_window: None,
            toast_window: None,
            drag_overlay_shown: false,
            drag_overlay_attached: false,
            scheme: None,
            extensions: vec![],
            unpacked_extensions: vec![],
            renaming: None,
            bar_inline: false,
            keymap: Default::default(),
            popover: None,
            downloads: vec![],
            extension_icons: HashMap::new(),
            saved_window: None,
            window_seen: None,
            private_pages: 0,
            end_armed: None,
            appearance_open: false,
            appearance_revealed_sidebar: false,
            return_to_appearance: false,
            settings,
            welcome: Default::default(),
        }
    }

    /// True when `id` is Lointain's built-in native Settings tab (`lointain://settings`).
    pub fn is_settings_tab(&self, id: TabId) -> bool {
        self.b.tab(id).is_some_and(|t| url::is_settings(&t.url))
    }

    /// True when the active tab in the current space is Lointain's native Settings tab.
    pub fn settings_active(&self) -> bool {
        self.b.current().active.is_some_and(|id| self.is_settings_tab(id))
    }

    /// Closes the appearance panel and re-hides the sidebar if the panel had temporarily shown it.
    pub fn close_appearance(&mut self) -> bool {
        if !self.appearance_open {
            return false;
        }
        self.appearance_open = false;
        if std::mem::take(&mut self.appearance_revealed_sidebar) {
            self.landed = None;
            self.sidebar = false;
            self.sidebar_anim = None;
        }
        true
    }

    /// The tab's icon: its page's, else the last one its site had.
    pub fn icon(&self, id: TabId) -> Option<&rune::Pixels> {
        self.favicons.get(&id).or_else(|| self.b.tab(id).and_then(|t| url::host(&t.url)).and_then(|h| self.host_icons.get(&h)))
    }

    /// Pushes a fully constructed toast onto the queue, resetting its timer anchor and measured
    /// height so the next poll frames and times it cleanly.
    pub fn push_toast(&mut self, toast: lointain_core::toast::Toast) {
        if toast.kind == lointain_core::toast::ToastKind::Error {
            eprintln!("lointain: problem shown: {}", toast.message);
        }
        self.toast.push(toast);
        self.toast_last_clock = None;
        self.toast_measured_size = None;
        self.toast_exit_until = None;
    }

    pub fn notify(&mut self, text: impl Into<String>) {
        let priv_mode = self.b.in_private();
        self.push_toast(lointain_core::toast::Toast::info(text).with_private(priv_mode));
    }

    /// A completed-action confirmation toast (check icon, auto-dismisses after 4 s).
    pub fn notify_success(&mut self, text: impl Into<String>) {
        let priv_mode = self.b.in_private();
        self.push_toast(lointain_core::toast::Toast::success(text).with_private(priv_mode));
    }

    /// A completed-action confirmation toast with an Undo button (auto-dismisses after 7 s).
    pub fn notify_undo(&mut self, text: impl Into<String>) {
        let priv_mode = self.b.in_private();
        let toast = lointain_core::toast::Toast::success(text)
            .with_action(lointain_core::toast::ToastAction::Undo)
            .with_source(lointain_core::toast::ToastSource::MoveTab)
            .with_private(priv_mode);
        self.push_toast(toast);
    }

    /// Something went wrong: the toast stays until it is clicked away.
    pub fn warn(&mut self, text: impl Into<String>) {
        let priv_mode = self.b.in_private();
        self.push_toast(lointain_core::toast::Toast::error(text).with_private(priv_mode));
    }

    /// A config/keys/mods file error: persistent, tagged `ToastSource::Config`, with an Open
    /// action so the user can jump straight to the config folder.
    pub fn warn_config(&mut self, text: impl Into<String>) {
        let toast = lointain_core::toast::Toast::error(text)
            .with_source(lointain_core::toast::ToastSource::Config)
            .with_action(lointain_core::toast::ToastAction::OpenConfig);
        self.push_toast(toast);
    }

    /// Something went wrong, with an explicit recovery action button inside the persistent pill.
    pub fn warn_action(&mut self, text: impl Into<String>, action: lointain_core::toast::ToastAction) {
        let priv_mode = self.b.in_private();
        self.push_toast(lointain_core::toast::Toast::error(text).with_action(action).with_private(priv_mode));
    }

    /// The toast currently visible in the active space (hides private-session toasts while
    /// viewing a normal space so private file names never shoulder-surf or offer dead Retry).
    pub fn visible_toast(&self) -> Option<&lointain_core::toast::Toast> {
        self.toast.active_for(self.b.in_private())
    }

    /// Dismisses the toast visible in the active space (restoring any held persistent toast if
    /// the dismissed toast was transient). Never touches hidden private toasts from a normal space.
    pub fn dismiss_toast(&mut self) -> bool {
        let changed = self.toast.dismiss_for(self.b.in_private());
        self.toast_last_clock = None;
        self.toast_measured_size = None;
        changed
    }

    /// Runs the action button inside the active toast pill.
    pub fn run_toast_action(&mut self, action: &lointain_core::toast::ToastAction, tx: &mut Tx) {
        match action {
            lointain_core::toast::ToastAction::Undo => self.undo_move(),
            lointain_core::toast::ToastAction::RetryDownload(id) => {
                if !crate::downloads::retry(self, *id) {
                    self.dismiss_toast();
                }
            }
            lointain_core::toast::ToastAction::RevealDownload(id) => {
                if let Some(path) = self.downloads.iter().find(|i| i.id == *id).map(|i| i.path.clone())
                    && !path.is_empty()
                {
                    crate::downloads::reveal(&path);
                }
                self.dismiss_toast();
            }
            lointain_core::toast::ToastAction::ReloadPage(tab) => {
                self.toast.clear_source(lointain_core::toast::ToastSource::Tab(*tab));
                self.toast_last_clock = None;
                self.toast_measured_size = None;
                if self.b.tab(TabId(*tab)).is_some() {
                    self.failed.remove(&TabId(*tab));
                    self.engine.send(Command::Reload(*tab));
                }
            }
            lointain_core::toast::ToastAction::OpenConfig => {
                self.dismiss_toast();
                self.run(Action::OpenConfig, tx);
            }
        }
    }

    /// The first config/startup problem, tagged `ToastSource::Config` with Open action.
    pub fn warn_all(&mut self, problems: &[String]) {
        match problems {
            [] => {}
            [p] => self.warn_config(p.clone()),
            [p, rest @ ..] => self.warn_config(format!("{p} (and {} more)", rest.len())),
        }
    }

    // ---- command bar ------------------------------------------------------------------------

    /// The active inline host completion from visited history, if any.
    /// Active when typing at the end of the input with no selection, not dismissed by Backspace,
    /// and in a bar mode that opens pages/searches.
    pub fn inline_completion(&self) -> Option<commands::Completion> {
        if !self.bar.open
            || self.bar.scope.is_some()
            || self.bar.completion_dismissed
            || !matches!(self.bar.mode, BarMode::NewTab | BarMode::Edit | BarMode::NewSplit)
        {
            return None;
        }
        let q = &self.bar.query;
        if q.anchor != q.text.len() || q.focus != q.text.len() {
            return None;
        }
        commands::inline_completion(&q.text, &self.history)
    }

    /// Follow-up rows when the command bar is locked inside a Tab `BarScope`.
    pub fn scope_items(&self) -> Vec<FollowupItem> {
        let Some(sc) = &self.bar.scope else { return vec![] };
        let filter = &self.bar.query.text;
        match sc {
            BarScope::SearchPicker => scope::search_picker_followups(
                filter,
                &self.bar.saved_query,
                &self.config.search.name,
                &self.config.search.url,
                self.b.in_private(),
                self.b.current().active.is_some(),
            ),
            BarScope::SearchQuery { target } => scope::search_query_followups(
                *target,
                filter,
                &self.config.search.name,
                &self.config.search.url,
            ),
            BarScope::Command(CommandScope::NewSpace) => scope::new_space_followups(&self.b, filter),
            BarScope::Command(CommandScope::Appearance) => crate::appearance::scope_items(self),
            BarScope::Command(CommandScope::SplitWith) => scope::split_with_followups(&self.b, filter),
            BarScope::Command(CommandScope::NewTabInSplit) => scope::new_tab_in_split_followups(filter, &self.config.search.name, &self.config.search.url),
            BarScope::Command(CommandScope::MoveTab) => scope::move_tab_followups(&self.b, filter),
            BarScope::Command(CommandScope::DeleteSpace) => scope::delete_space_followups(&self.b, filter),
            BarScope::Command(CommandScope::Zoom) => scope::zoom_followups(filter),
            BarScope::Command(CommandScope::Spaces) => scope::space_followups(&self.b, filter),
            BarScope::Command(CommandScope::Extensions) => {
                let popover_mode = self.config.sidebar.extension_open.eq_ignore_ascii_case("popover");
                let mut rows: Vec<FollowupItem> = crate::extensions::commands(self)
                    .into_iter()
                    .map(|m| {
                        let open_tab = crate::extensions::id_for_command(self, &m.id)
                            .and_then(|id| crate::extensions::existing_tab_in_space(self, id))
                            .is_some();
                        let subtitle = if open_tab {
                            "Switch to open extension tab"
                        } else if popover_mode {
                            "Open extension popup"
                        } else {
                            "Open extension page"
                        };
                        FollowupItem {
                            kind: commands::Kind::Command,
                            title: m.title,
                            subtitle: subtitle.into(),
                            action_label: if open_tab { "Switch" } else { "Open" },
                            target: FollowupTarget::Mod(m.id),
                            badge: open_tab.then_some("Tab open"),
                            group: Some("EXTENSIONS"),
                            danger: false,
                        }
                    })
                    .collect();
                if rows.is_empty() {
                    rows.push(FollowupItem {
                        kind: commands::Kind::Command,
                        title: "No extensions installed yet".into(),
                        subtitle: "Install from Chrome Web Store or load unpacked in chrome://extensions".into(),
                        action_label: "Manage",
                        target: FollowupTarget::Action(Action::Extensions),
                        badge: None,
                        group: Some("EXTENSIONS"),
                        danger: false,
                    });
                }
                rows.push(FollowupItem {
                    kind: commands::Kind::Command,
                    title: Action::Extensions.title().into(),
                    subtitle: "chrome://extensions".into(),
                    action_label: "Open",
                    target: FollowupTarget::Action(Action::Extensions),
                    badge: Some("Page"),
                    group: Some("MANAGE"),
                    danger: false,
                });
                rows.push(FollowupItem {
                    kind: commands::Kind::Command,
                    title: Action::LoadExtension.title().into(),
                    subtitle: "Install an unpacked Chrome extension".into(),
                    action_label: "Open",
                    target: FollowupTarget::Action(Action::LoadExtension),
                    badge: Some("Load"),
                    group: Some("MANAGE"),
                    danger: false,
                });
                scope::filter_followups(rows, filter)
            }
            BarScope::Command(CommandScope::Settings) => scope::settings_followups(&self.config, filter),
            BarScope::Command(CommandScope::SettingEdit(key)) => scope::setting_edit_followups(&self.config, *key, filter),
            BarScope::Command(CommandScope::Shortcuts) => scope::shortcuts_followups(&self.keymap, filter),
            BarScope::Command(CommandScope::ShortcutEdit(id)) => scope::shortcut_edit_followups(&self.keymap, *id, filter),
            BarScope::Command(CommandScope::ResetSettings) => scope::reset_settings_followups(filter),
        }
    }

    fn reset_bar_input(&mut self, text: &str, sel: usize) {
        let mut q = TextEdit::new(text);
        q.focused = true;
        self.bar.last_len = text.len();
        self.bar.query = q;
        self.bar.sel = sel;
        self.bar.completion_dismissed = false;
    }

    /// Enters a Tab follow-up scope for the currently selected follow-up Command (at any row) or
    /// opens `SearchPicker` when the bar is empty and no follow-up Command is selected.
    pub fn enter_bar_scope(&mut self) -> bool {
        if !matches!(self.bar.mode, BarMode::NewTab | BarMode::Edit | BarMode::NewSplit) {
            return false;
        }
        let items = self.results();
        let selected = items.get(self.bar.sel.min(items.len().saturating_sub(1)));
        let Some((sc, saved)) = scope::enter_scope(
            self.bar.scope.as_ref(),
            selected,
            &self.bar.query.text,
            self.bar.sel,
            self.bar.sel == 0 && self.inline_completion().is_some(),
        ) else {
            return false;
        };
        self.bar.scope = Some(sc.clone());
        self.bar.saved_query = saved;
        self.bar.pop_swallow_repeat = false;
        self.reset_bar_input("", 0);
        let followups = self.scope_items();
        self.bar.sel = scope::initial_scope_sel(&sc, &followups);
        crate::suggest::clear(self);
        true
    }

    /// Enters `BarScope::SearchQuery { target }` for editing (used when pressing Tab on a
    /// `SearchPicker` row, preserving any carried query in the field).
    pub fn enter_search_query_edit(&mut self, target: lointain_core::scope::SearchTarget) {
        self.bar.scope = Some(BarScope::SearchQuery { target });
        let carry = std::mem::take(&mut self.bar.saved_query);
        self.bar.pop_swallow_repeat = false;
        self.reset_bar_input(&carry, 0);
        crate::suggest::clear(self);
    }

    /// Pops one Tab scope level (or returns to unscoped and restores the prior query).
    /// When backing out of a `SearchQuery { target }` to `SearchPicker`, keeps `sel` on that same
    /// target so pressing Enter does not silently switch engines.
    pub fn pop_bar_scope(&mut self) -> bool {
        let prev_target = match &self.bar.scope {
            Some(BarScope::SearchQuery { target }) => Some(*target),
            _ => None,
        };
        let Some((next, restored, kept)) = scope::pop_scope(
            self.bar.scope.as_ref(),
            &self.bar.query.text,
            &self.bar.saved_query,
        ) else {
            return false;
        };
        self.bar.scope = next;
        self.bar.saved_query = kept;
        self.bar.pop_swallow_repeat = !restored.is_empty();
        self.reset_bar_input(&restored, 0);
        if self.bar.scope == Some(BarScope::SearchPicker) {
            let items = self.scope_items();
            self.bar.sel = scope::restore_picker_sel(&items, prev_target);
        }
        crate::suggest::sync(self);
        true
    }

    /// Transitions directly into a `CommandScope` without closing the command bar, clearing input
    /// and search suggestions cleanly.
    pub fn enter_command_scope(&mut self, next_cmd: CommandScope) {
        self.bar.scope = Some(BarScope::Command(next_cmd));
        self.bar.pop_swallow_repeat = false;
        self.reset_bar_input("", 0);
        crate::suggest::clear(self);
    }

    /// Executes a picked follow-up row from inside a locked `BarScope`.
    pub fn choose_followup(&mut self, item: Option<FollowupItem>, alt: bool, private: bool, tx: &mut Tx) {
        let Some(item) = item else { return };
        let in_zoom = self.bar.scope == Some(BarScope::Command(CommandScope::Zoom));
        let target = match item.target {
            FollowupTarget::Prompt => return,
            FollowupTarget::Cancel => {
                self.pop_bar_scope();
                tx.instant();
                return;
            }
            FollowupTarget::PickSearch(target) => {
                match scope::pick_search_step(target, &self.bar.saved_query, &self.config.search.name, &self.config.search.url) {
                    PickSearchOutcome::EnterQuery(next_scope) => {
                        self.bar.scope = Some(next_scope);
                        self.bar.saved_query.clear();
                        self.bar.pop_swallow_repeat = false;
                        self.reset_bar_input("", 0);
                        crate::suggest::clear(self);
                        tx.instant();
                        return;
                    }
                    PickSearchOutcome::Execute(exec) => exec,
                }
            }
            FollowupTarget::EnterScope(next_cmd) => {
                self.enter_command_scope(next_cmd);
                tx.instant();
                return;
            }
            other => other,
        };
        // Zoom follow-up stays open so you can step zoom several times without reopening the bar.
        if in_zoom && let FollowupTarget::Action(a @ (Action::ZoomIn | Action::ZoomOut | Action::ZoomReset)) = target {
            self.run(a, tx);
            tx.instant();
            return;
        }
        let mode = self.bar.mode;
        self.close_bar(tx);
        match target {
            FollowupTarget::Prompt | FollowupTarget::Cancel | FollowupTarget::PickSearch(_) | FollowupTarget::EnterScope(_) => {}
            FollowupTarget::Search(u) => {
                if private {
                    if !self.b.in_private() {
                        self.enter_private();
                    }
                    self.open_tab(&u);
                } else if matches!(mode, BarMode::SplitWith | BarMode::NewSplit) {
                    self.open_in_split(&u);
                } else if mode == BarMode::Edit && !alt {
                    self.navigate_active(&u);
                } else {
                    self.open_tab(&u);
                }
            }
            FollowupTarget::SearchSplit(u) => {
                if private {
                    if !self.b.in_private() {
                        self.enter_private();
                    }
                    self.open_tab(&u);
                } else {
                    self.open_in_split(&u);
                }
            }
            FollowupTarget::SearchPrivate(u) => {
                if !self.b.in_private() {
                    self.enter_private();
                }
                self.open_tab(&u);
            }
            FollowupTarget::CreateSpace(name) => {
                self.b.new_space(&name);
                self.engine.send(Command::FocusUi);
                self.dirty = true;
            }
            FollowupTarget::ConfirmDeleteSpace => self.run(Action::DeleteSpace, tx),
            FollowupTarget::SplitWithTab(id) => self.split_with(id, lointain_core::Side::Right),
            FollowupTarget::Action(a) => self.run(a, tx),
            FollowupTarget::Mod(id) => {
                if !crate::appearance::run(self, &id)
                    && !crate::moves::run(self, &id)
                    && !crate::extensions::run(self, &id)
                    && !crate::settings::run_bar_command(self, &id)
                {
                    self.run_mod(&id, tx);
                }
            }
            FollowupTarget::Space(id) => self.switch_space(id),
            FollowupTarget::SetConfig { key, raw } => {
                let _ = crate::settings::apply_config_from_bar(self, key, &raw);
            }
            FollowupTarget::SetSearchPreset { name, url } => {
                crate::settings::select_search_preset(self, name, url);
                self.notify_success(format!("Search engine: {name}"));
            }
            FollowupTarget::SetShortcut { id, chords, replace } => {
                let _ = crate::settings::apply_shortcut_from_bar(self, id, chords, replace);
            }
            FollowupTarget::ConfirmResetSettings => {
                crate::settings::reset_all_defaults(self);
                self.notify_success("Settings reset to defaults");
            }
            FollowupTarget::ResetAllShortcuts => {
                if let Err(err) = crate::settings::reset_all_shortcuts_from_bar(self) {
                    self.warn(err);
                }
            }
        }
    }

    pub fn results(&self) -> Vec<Item> {
        let mut mods = self.mod_commands.clone();
        mods.extend(crate::appearance::commands(self));
        mods.extend(crate::moves::commands(self));
        mods.extend(crate::extensions::commands(self));
        mods.extend(crate::settings::bar_commands(self));
        mods.push(ModCommand { id: KEYS_COMMAND.into(), title: "Keyboard shortcuts".into(), keywords: "keys.toml rebind hotkeys shortcuts keyboard bindings".into() });
        let src = Sources {
            browser: &self.b,
            history: &self.history,
            mods: &mods,
            search_template: &self.config.search.url,
            search_name: &self.config.search.name,
            preview_pdfs: self.config.downloads.preview_pdfs,
        };
        if self.bar.mode == BarMode::SplitWith {
            return self.split_candidates(&src);
        }
        let mut items = commands::rank(&self.bar.query.text, &src);
        // Clean up and rank extension rows in the command bar:
        // 1. Replace raw `chrome-extension://<hash>/...` subtitles on any `Target::Tab` row with
        //    `"Extension"` (or `"<Space> · Extension"` for tabs in another space).
        // 2. Deduplicate open extension tabs in the CURRENT space against their canonical `ext:`
        //    command row, promoting the `ext:` row into the removed tab's slot.
        // 3. When a `Target::Tab` from another space sits above its `ext:` command, promote the
        //    `ext:` command above it so Enter opens/reuses in the current space (matching the tile).
        // 4. When the query is a prefix of `"extensions"` (e.g. `"ext"`), rank installed `ext:`
        //    commands at the top in sidebar order (with any open/active extension first), above Search.
        if !self.extensions.is_empty() && !self.bar.query.text.trim().is_empty() {
            // Rewrite raw extension URL subtitles on all Tab rows.
            for it in &mut items {
                if let Target::Tab(id) = it.target
                    && let Some(t) = self.b.tab(id)
                    && crate::extensions::extension_id_of_url(&t.url).is_some()
                {
                    if t.space == self.b.active_space {
                        it.subtitle = "Extension".into();
                    } else {
                        let sp = self.b.space(t.space).map(|s| s.name.as_str()).unwrap_or("Other");
                        it.subtitle = format!("{sp} · Extension");
                    }
                }
            }
            // Deduplicate current-space extension tabs and keep `ext:` above other-space tabs.
            let mut i = 0;
            while i < items.len() {
                let tab_ext = match items[i].target {
                    Target::Tab(id) => self
                        .b
                        .tab(id)
                        .and_then(|t| crate::extensions::extension_id_of_url(&t.url).map(|eid| (eid.to_string(), t.space == self.b.active_space)))
                        .filter(|(eid, _)| self.extensions.iter().any(|e| e.id == *eid && e.page.is_some())),
                    _ => None,
                };
                if let Some((eid, in_cur)) = tab_ext {
                    if in_cur {
                        items.remove(i);
                        if let Some(cmd_pos) = items
                            .iter()
                            .position(|it| matches!(&it.target, Target::Mod(m) if crate::extensions::id_for_command(self, m) == Some(eid.as_str())))
                            && cmd_pos > i
                        {
                            let cmd = items.remove(cmd_pos);
                            items.insert(i, cmd);
                            i += 1;
                        }
                    } else if let Some(cmd_pos) = items
                        .iter()
                        .position(|it| matches!(&it.target, Target::Mod(m) if crate::extensions::id_for_command(self, m) == Some(eid.as_str())))
                        && cmd_pos > i
                    {
                        let cmd = items.remove(cmd_pos);
                        items.insert(i, cmd);
                        i += 2;
                    } else {
                        i += 1;
                    }
                } else {
                    i += 1;
                }
            }
            // Query prefix of "extensions" (e.g. "ext", "extension"): surface installed extensions
            // first in sidebar order (active/open in current space first), above Search.
            let ql = self.bar.query.text.trim().to_lowercase();
            if ql.len() >= 3 && "extensions".starts_with(&ql) {
                let mut ext_rows: Vec<(usize, bool, bool, Item)> = vec![];
                let mut rest: Vec<Item> = Vec::with_capacity(items.len());
                for it in items {
                    if let Target::Mod(ref m) = it.target
                        && let Some(eid) = crate::extensions::id_for_command(self, m)
                    {
                        let sidebar_idx = self.extensions.iter().position(|e| e.id == eid).unwrap_or(usize::MAX);
                        let active = crate::extensions::is_active(self, eid);
                        let open = crate::extensions::existing_tab_in_space(self, eid).is_some();
                        ext_rows.push((sidebar_idx, active, open, it));
                    } else {
                        rest.push(it);
                    }
                }
                ext_rows.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)).then(a.0.cmp(&b.0)));
                let mut merged: Vec<Item> = ext_rows.into_iter().map(|(_, _, _, it)| it).collect();
                merged.extend(rest);
                merged.truncate(9);
                items = merged;
            }
        } else {
            for it in &mut items {
                if let Target::Tab(id) = it.target
                    && self.b.tab(id).and_then(|t| crate::extensions::extension_id_of_url(&t.url)).is_some()
                {
                    it.subtitle = "Extension".into();
                }
            }
        }
        // Hide toast commands when no toast (or no toast action) is active, and title the action
        // row after the live toast (e.g. "Retry report.pdf", "Undo: Moved to Work").
        let active_toast = self.visible_toast().cloned();
        items.retain(|it| match &it.target {
            Target::Action(Action::DismissToast) => active_toast.is_some(),
            Target::Action(Action::ToastAction) => active_toast.as_ref().and_then(|t| t.action.as_ref()).is_some(),
            _ => true,
        });
        if let Some(t) = &active_toast
            && let Some(act) = &t.action
        {
            let label = match act {
                lointain_core::toast::ToastAction::Undo => format!("Undo: {}", t.message),
                lointain_core::toast::ToastAction::RetryDownload(_) => format!("Retry: {}", t.message.trim_start_matches("Download failed — ")),
                lointain_core::toast::ToastAction::RevealDownload(_) => format!("Show in Finder: {}", t.message.trim_start_matches("Downloaded ")),
                lointain_core::toast::ToastAction::ReloadPage(_) => "Reload crashed page".into(),
                lointain_core::toast::ToastAction::OpenConfig => "Open config folder".into(),
            };
            for it in &mut items {
                if matches!(it.target, Target::Action(Action::ToastAction)) {
                    it.title = label.clone();
                }
            }
        }
        // Keep equal-scoring appearance rows in panel order (Blue, Pink, Green, Sand, Lilac,
        // Stone; None, Low, Medium, High) instead of alphabetical order.
        let mut i = 0;
        while i < items.len() {
            let order_of = |it: &Item| match &it.target {
                Target::Mod(m) => crate::appearance::order_key(m),
                _ => None,
            };
            if order_of(&items[i]).is_some() {
                let sc = items[i].score;
                let mut j = i + 1;
                while j < items.len() && items[j].score == sc && order_of(&items[j]).is_some() {
                    j += 1;
                }
                items[i..j].sort_by_key(order_of);
                i = j;
            } else {
                i += 1;
            }
        }
        // The private space is reached by its own command (Private browsing, ⇧⌘N), not as a
        // space named "Private" beside it.
        if let Some(p) = self.b.private_space() {
            items.retain(|it| it.target != Target::Space(p));
        }
        // Ending closes every private page at once: offered only when the words ask for it,
        // never as the top hit for "priv".
        let q = self.bar.query.text.to_lowercase();
        let asks_to_end = ["end", "close", "stop", "leave", "exit", "forget"].iter().any(|w| q.split_whitespace().any(|t| t.len() >= 2 && w.starts_with(t)));
        let open = self.b.private_space().is_some();
        // Inside, a longer query that matches the command ("private", "incognito") offers it
        // too, below everything else.
        let inside_match = self.b.in_private() && q.trim().chars().count() >= 5;
        items.retain(|it| it.target != Target::Action(Action::EndPrivate) || (open && (asks_to_end || inside_match)));
        if inside_match && !asks_to_end && let Some(i) = items.iter().position(|it| it.target == Target::Action(Action::EndPrivate)) {
            let end = items.remove(i);
            items.push(end);
        }
        if self.b.in_private() {
            // Inside, "Private browsing" would only step back out.
            items.retain(|it| it.target != Target::Action(Action::NewPrivate));
        } else if let Some(p) = self.b.private_space().and_then(|p| self.b.space(p)) {
            let n = p.pinned.len() + p.tabs.len();
            for it in items.iter_mut().filter(|it| it.target == Target::Action(Action::NewPrivate)) {
                it.title = "Back to private browsing".into();
                it.subtitle = it.subtitle.replacen("Command", &format!("{n} private tab{}", if n == 1 { "" } else { "s" }), 1);
            }
        }
        if self.bar.query.text.trim().is_empty() {
            // Nothing typed: the tabs you were just on, then a few things to do.
            for a in [Action::Appearance, Action::NewSpace, Action::OpenConfig] {
                items.push(Item { kind: commands::Kind::Command, title: a.title().into(), subtitle: "Command".into(), target: Target::Action(a), score: 0, hits: vec![] });
            }
            items.truncate(9);
        } else {
            if !self.bar.suggestions.is_empty() && !self.b.in_private() {
                commands::insert_suggestions(&mut items, &self.bar.suggestions, &self.config.search.url, &self.config.search.name);
            }
            if let Some(comp) = self.inline_completion() {
                let same = |t: &str| url::display(t).trim_end_matches('/').eq_ignore_ascii_case(&comp.host);
                let private = self.b.private_space();
                let inside = private.is_some_and(|p| p == self.b.active_space);
                let open_tab = self
                    .b
                    .tabs
                    .values()
                    .filter(|t| (Some(t.space) == private) == inside && same(&t.url))
                    .max_by_key(|t| (t.space == self.b.active_space, t.last_active))
                    .map(|t| t.id);
                let row0 = match open_tab {
                    Some(id) => match items.iter().position(|it| it.target == Target::Tab(id)) {
                        Some(idx) => items.remove(idx),
                        None => {
                            let t = self.b.tab(id).expect("listed tab exists");
                            Item { kind: commands::Kind::Tab, title: t.label(), subtitle: url::display(&t.url), target: Target::Tab(id), score: i64::MAX, hits: vec![] }
                        }
                    },
                    None => {
                        items.retain(|it| !matches!(&it.target, Target::Open(u) if same(u)));
                        Item { kind: commands::Kind::Open, title: comp.host, subtitle: "Open".into(), target: Target::Open(comp.url), score: i64::MAX, hits: vec![] }
                    }
                };
                items.insert(0, row0);
                items.truncate(9);
            }
        }
        // Promote explicit inline `set <key> <value>` commands (and their validation hints) to
        // row 0 so pressing Enter applies the setting instead of running a web search.
        if let Some(pos) = items
            .iter()
            .position(|it| matches!(&it.target, Target::Mod(m) if m.starts_with("setting:set:") || m.starts_with("setting:err:")))
            && pos > 0
        {
            let row = items.remove(pos);
            items.insert(0, row);
        }
        // One heading per kind in the bar: rows of a kind sit together, under the top hit.
        commands::group_by_kind(items, self.bar_top_hit())
    }

    /// Whether the bar's first row stands apart as the top hit: when something is typed (with
    /// nothing typed the rows are simply the recent tabs, then commands).
    pub fn bar_top_hit(&self) -> bool {
        !self.bar.query.text.trim().is_empty()
    }

    /// A command's key, as keys.toml has it now ("⇧⌘N"), shown beside the row; empty for rows
    /// that are not commands or have no key.
    pub fn item_keys(&self, it: &Item) -> String {
        let id = match &it.target {
            Target::Action(a) => Some(a.id()),
            Target::Mod(m) if m == KEYS_COMMAND => Some("keys.open"),
            _ => None,
        };
        id.map(|id| self.keymap.hint(id)).unwrap_or_default()
    }

    /// "Split with…": this space's tabs but the one on screen, the most recent first, narrowed
    /// by what is typed.
    fn split_candidates(&self, src: &Sources) -> Vec<Item> {
        let active = self.b.current().active;
        let here = |t: TabId| Some(t) != active && self.b.current().contains(t);
        if self.bar.query.text.trim().is_empty() {
            let mut tabs: Vec<_> = self.b.current().ordered().filter(|t| here(*t)).filter_map(|t| self.b.tab(t)).collect();
            tabs.sort_by_key(|t| std::cmp::Reverse(t.last_active));
            return tabs
                .into_iter()
                .map(|t| Item { kind: commands::Kind::Tab, title: t.label(), subtitle: url::display(&t.url), target: Target::Tab(t.id), score: 0, hits: vec![] })
                .collect();
        }
        commands::rank(&self.bar.query.text, src).into_iter().filter(|it| matches!(it.target, Target::Tab(t) if here(t))).collect()
    }

    pub fn open_bar(&mut self, mode: BarMode, tx: &mut Tx) {
        self.close_appearance();
        self.return_to_appearance = false;
        let start = match mode {
            BarMode::Edit => self.b.active_tab().map(|t| t.url.clone()).unwrap_or_default(),
            BarMode::NewTab | BarMode::Find | BarMode::SplitWith | BarMode::NewSplit => String::new(),
        };
        self.engine.send(Command::ClosePopover);
        let mut q = TextEdit::new(&start);
        q.set_selection(0, start.len());
        crate::suggest::clear(self);
        self.bar = Bar {
            open: true,
            mode,
            query: q,
            sel: 0,
            opened_at: Some(std::time::Instant::now()),
            first_frame_ms: None,
            blurred: None,
            completion_dismissed: false,
            last_len: start.len(),
            suggestions: vec![],
            suggest_url: None,
            suggest_gen: self.bar.suggest_gen,
            scope: None,
            saved_query: String::new(),
            pop_swallow_repeat: false,
            last_pointer: self.bar.last_pointer,
        };
        if let Some(w) = &self.bar_window {
            crate::overlay::show(self.engine.as_mut(), w, true); // sweep: allow, needs the bar's own window (bar_window), which a headless run has none of; check-live-focus.sh run 2 opens the bar over the page
        }
        tx.animated();
    }

    pub fn close_bar(&mut self, tx: &mut Tx) {
        if !self.bar.open {
            return;
        }
        self.bar.open = false;
        self.bar.scope = None;
        self.bar.saved_query.clear();
        self.bar.pop_swallow_repeat = false;
        crate::suggest::clear(self);
        if std::mem::take(&mut self.return_to_appearance) {
            self.appearance_open = true;
        } else if std::mem::take(&mut self.appearance_revealed_sidebar) {
            self.landed = None;
            self.sidebar = false;
            self.sidebar_anim = None;
        }
        if let Some(w) = &self.bar_window {
            crate::overlay::show(self.engine.as_mut(), w, false); // sweep: allow, needs the bar's own window (bar_window), which a headless run has none of; check-live-focus.sh run 2 opens the bar over the page
        }
        if let Some(t) = self.b.current().active
            && !self.is_settings_tab(t)
        {
            self.engine.send(Command::FocusPage(t.0));
        } else {
            self.engine.send(Command::FocusUi);
        }
        tx.animated();
    }

    pub fn choose(&mut self, item: Option<Item>, alt: bool, tx: &mut Tx) {
        let mode = self.bar.mode;
        // Choosing a `setting:open:<key>` row enters that setting's edit scope in place without closing the bar.
        if let Some(ref it) = item
            && let Target::Mod(ref id) = it.target
            && let Some(key) = crate::settings::bar_open_key(id)
        {
            self.bar.saved_query = self.bar.query.text.clone();
            self.enter_command_scope(CommandScope::SettingEdit(key));
            tx.instant();
            return;
        }
        let reopen_panel = self.return_to_appearance && item.as_ref().is_some_and(|it| matches!(&it.target, Target::Mod(id) if id.starts_with("look:own:")));
        if !reopen_panel {
            self.return_to_appearance = false;
        }
        self.close_bar(tx);
        let Some(item) = item else { return };
        let splitting = matches!(mode, BarMode::SplitWith | BarMode::NewSplit);
        match item.target {
            Target::Tab(id) if splitting && Some(id) != self.b.current().active => self.split_with(id, lointain_core::Side::Right),
            Target::Tab(id) => self.select(id),
            Target::Open(u)
                if !self.config.downloads.preview_pdfs
                    && url::is_file(&u)
                    && url::is_pdf_url(&u) =>
            {
                if let Some(path) = url::file_path_from_url(&u) {
                    crate::downloads::open(&path);
                }
            }
            Target::Open(u) | Target::Search(u) if splitting => self.open_in_split(&u),
            Target::Open(u) | Target::Search(u) => {
                if mode == BarMode::Edit && !alt {
                    self.navigate_active(&u)
                } else {
                    self.open_tab(&u)
                }
            }
            Target::Action(a) => self.run(a, tx),
            Target::Mod(id) if id == KEYS_COMMAND => {
                self.open_settings_section(crate::settings::Section::Shortcuts);
                tx.focus_when_shown("settings-search", false);
            }
            Target::Mod(id) => {
                if !crate::appearance::run(self, &id)
                    && !crate::moves::run(self, &id)
                    && !crate::extensions::run(self, &id)
                    && !crate::settings::run_bar_command(self, &id)
                {
                    self.run_mod(&id, tx)
                }
            }
            Target::Space(id) => self.switch_space(id),
        }
    }

    // ---- tabs -------------------------------------------------------------------------------

    pub fn open_tab(&mut self, url: &str) {
        self.open_new_tab(url);
    }

    /// Opens `url` in a new tab of this space and gives it the keys; its id.
    pub fn open_new_tab(&mut self, url: &str) -> Option<TabId> {
        let space = self.b.active_space;
        if url::is_settings(url) {
            let existing = self.b.current().ordered().find(|&id| self.is_settings_tab(id));
            if let Some(existing) = existing {
                self.select(existing);
                return Some(existing);
            }
            let id = self.b.new_tab(space, url::SETTINGS_URL).ok()?;
            if let Some(t) = self.b.tab_mut(id) {
                t.title = "Settings".into();
                t.loading = false;
            }
            let hex = self.b.current().color.clone();
            self.settings.sync_from(&self.config, hex.as_deref());
            self.settings.feedback = None;
            self.settings.recording_key = None;
            self.settings.reset_armed = false;
            self.engine.send(Command::FocusUi);
            self.dirty = true;
            return Some(id);
        }
        let clean = url::strip_pdf_navpanes(url);
        let id = self.b.new_tab(space, &clean).ok()?;
        self.settings.recording_key = None;
        self.settings.pending_conflict = None;
        self.settings.reset_armed = false;
        if !self.b.is_private(id) && crate::extensions::extension_id_of_url(&clean).is_none() {
            self.tick += 1;
            session::visit(&mut self.history, &clean, "", self.tick, 5000);
        }
        self.ensure_engine_tab(id);
        self.engine.send(Command::FocusPage(id.0));
        self.dirty = true;
        Some(id)
    }

    pub fn navigate_active(&mut self, url: &str) {
        if url::is_settings(url) {
            self.open_settings();
            return;
        }
        let clean = url::strip_pdf_navpanes(url);
        let engine_url = url::with_pdf_navpanes_hidden(&clean);
        match self.b.current().active {
            Some(id) if self.is_settings_tab(id) => {
                if let Some(t) = self.b.tab_mut(id) {
                    t.url = clean.clone();
                    t.title = String::new();
                    t.loading = true;
                }
                if !self.b.is_private(id) {
                    self.tick += 1;
                    session::visit(&mut self.history, &clean, "", self.tick, 5000);
                }
                self.ensure_engine_tab(id);
                self.engine.send(Command::FocusPage(id.0));
                self.dirty = true;
            }
            Some(id) => {
                self.ensure_engine_tab(id); // sweep: allow, defensive: the active tab has its page once Chromium is ready (Ready, select, open, close, switch, delete make it)
                self.engine.send(Command::Navigate { tab: id.0, url: engine_url });
                // The tab's address changes when Chromium reports the page took it (that is
                // also when it counts as a visit). A download link or a refused load leaves the
                // page and its address as they were; the pill shows the typed one meanwhile.
                self.pending.insert(id, clean);
                if let Some(t) = self.b.tab_mut(id) {
                    t.loading = true;
                }
                self.engine.send(Command::FocusPage(id.0));
                self.dirty = true;
            }
            None => self.open_tab(&clean),
        }
    }

    pub fn select(&mut self, id: TabId) {
        self.close_appearance();
        if !self.is_settings_tab(id) {
            self.settings.recording_key = None;
            self.settings.reset_armed = false;
        }
        if self.b.select_tab(id).is_ok() {
            if self.is_settings_tab(id) {
                let hex = self.b.current().color.clone();
                self.settings.sync_from(&self.config, hex.as_deref());
                self.engine.send(Command::FocusUi);
            } else {
                self.ensure_engine_tab(id);
                self.engine.send(Command::FocusPage(id.0));
            }
            self.dirty = true;
        }
    }

    pub fn close(&mut self, id: TabId) {
        let was_private = self.b.is_private(id);
        let was_settings = self.is_settings_tab(id);
        if let Some(t) = self.b.tab(id) {
            self.closed.push((t.space, t.url.clone()));
        }
        if self.b.close_tab(id).is_ok() {
            self.toast.clear_source(lointain_core::toast::ToastSource::Tab(id.0));
            self.interrupt_drag(crate::drag::DragInterrupt::TabClosed(id));
            if !was_settings {
                self.engine.send(Command::CloseTab(id.0));
            } else {
                self.settings.recording_key = None;
                self.settings.reset_armed = false;
                self.settings.feedback = None;
            }
            self.created.remove(&id);
            self.favicons.remove(&id);
            self.favicon_origin.remove(&id);
            self.nav.remove(&id);
            self.forget_tab(id);
            // The last private page closed: the private session ends with it (closing a Settings
            // tab in an empty private space returns to the private start screen instead).
            if was_private && !was_settings && self.b.private_space().and_then(|p| self.b.space(p)).is_some_and(|p| p.pinned.is_empty() && p.tabs.is_empty()) {
                self.end_private();
                return;
            }
            if let Some(next) = self.b.current().active {
                if self.is_settings_tab(next) {
                    self.engine.send(Command::FocusUi);
                } else {
                    self.ensure_engine_tab(next);
                    if was_settings {
                        self.engine.send(Command::FocusPage(next.0));
                    }
                }
            }
            self.dirty = true;
        }
    }

    /// Drops what the app kept about a tab that is gone (the lock, a failed load, a typed address).
    fn forget_tab(&mut self, id: TabId) {
        self.secure.remove(&id);
        self.failed.remove(&id);
        self.pending.remove(&id);
        if self.hovered == Some(id) {
            self.hovered = None;
        }
    }

    // ---- private browsing ------------------------------------------------------------------

    /// Goes to the private session (⇧⌘N), opening one when none is open: a space whose pages
    /// have their own cookie jar and leave nothing behind.
    /// ⇧⌘N again, from inside, goes back to the space it was opened from (the session stays).
    pub fn open_private(&mut self) {
        self.settings.recording_key = None;
        self.settings.pending_conflict = None;
        self.settings.reset_armed = false;
        if self.b.in_private() && self.b.current().pinned.is_empty() && self.b.current().tabs.is_empty() {
            // Nothing opened: stepping out ends it, with nothing to say, while preserving any unread
            // normal-space error that `end_private` tucked into `held`.
            self.end_private();
            self.toast.dismiss_for(false);
            self.toast_last_clock = None;
            return;
        }
        if self.b.in_private() {
            let back = self.b.private_return.or_else(|| self.b.spaces.iter().find(|s| !s.private).map(|s| s.id));
            if let Some(back) = back {
                self.switch_space(back);
            }
            return;
        }
        // The empty private space says what it is on its own: no notice over it.
        crate::suggest::clear(self);
        self.b.open_private("Private");
        if let Some(t) = self.b.current().active {
            self.ensure_engine_tab(t); // sweep: allow, defensive: a private tab gets its page when it opens (open_tab, OpenTab)
            self.engine.send(Command::FocusPage(t.0));
        } else {
            self.engine.send(Command::FocusUi);
        }
        self.dirty = true;
    }

    /// Goes into the private session (made when none is open) with no focus handed over: the
    /// caller opens or shows a page next.
    fn enter_private(&mut self) {
        let (_, new) = self.b.open_private("Private");
        if new {
            self.notify("Private browsing: Lointain keeps nothing you do here");
        }
    }

    /// ⇧⌘↵ in the bar: the choice opens as a private page (an address, a search, an open
    /// tab's page or a history entry), whatever space you are in.
    pub fn choose_private(&mut self, item: Option<Item>, tx: &mut Tx) {
        let url = match item.as_ref().map(|i| &i.target) {
            Some(Target::Open(u) | Target::Search(u)) => Some(u.clone()),
            Some(Target::Tab(id)) => self.b.tab(*id).map(|t| t.url.clone()),
            _ => None,
        };
        let Some(url) = url else {
            // Commands, spaces and mods have no page to open privately: run them as Enter does.
            return self.choose(item, false, tx);
        };
        self.close_bar(tx);
        if !self.b.in_private() {
            self.enter_private();
        }
        self.open_tab(&url);
    }

    /// Ends the private session: closes its pages, lets Chromium drop its cookie jar, forgets
    /// its closed tabs, and goes back to the space it was opened from.
    pub fn end_private(&mut self) {
        self.settings.recording_key = None;
        self.settings.pending_conflict = None;
        self.settings.reset_armed = false;
        let Some(pid) = self.b.private_space() else { return };
        let Ok(closed) = self.b.end_private() else { return };
        self.interrupt_drag(crate::drag::DragInterrupt::Cancel);
        for t in &closed {
            if self.created.remove(t) {
                self.engine.send(Command::CloseTab(t.0));
            }
            self.favicons.remove(t);
            self.favicon_origin.remove(t);
            self.nav.remove(t);
            self.forget_tab(*t);
        }
        self.engine.send(Command::EndPrivate);
        self.closed.retain(|(sp, _)| *sp != pid);
        // Words typed into find on a private page are not kept for the next ⌘F.
        self.find = Default::default();
        // The bar may show a private address (⌘L on a private page): it closes, emptied.
        crate::suggest::clear(self);
        self.bar.scope = None;
        self.bar.saved_query.clear();
        self.bar.pop_swallow_repeat = false;
        if self.bar.open {
            self.bar.open = false;
            if let Some(w) = &self.bar_window {
                crate::overlay::show(self.engine.as_mut(), w, false); // sweep: allow, needs the bar's own window, which a headless run has none of
            }
        }
        self.bar.query = TextEdit::new("");

        if let Some(t) = self.b.current().active {
            self.ensure_engine_tab(t); // sweep: allow, defensive: the space ended into was shown before, so its active page exists
            self.engine.send(Command::FocusPage(t.0));
        } else {
            self.engine.send(Command::FocusUi);
        }
        let n = std::mem::take(&mut self.private_pages).max(closed.len());
        self.end_armed = None;
        // Private leaves nothing behind: drop any private downloads and private toasts (including
        // held private errors) before posting the non-private confirmation.
        self.downloads.retain(|i| !i.private);
        self.toast.clear_private();
        let ended = lointain_core::toast::Toast::success(match n {
            0 => "Private browsing ended. Nothing kept".to_string(),
            1 => "Private browsing ended: 1 page closed, nothing kept".to_string(),
            _ => format!("Private browsing ended: {n} pages closed, nothing kept"),
        })
        .with_private(false);
        self.push_toast(ended);
        self.dirty = true;
    }

    pub fn reopen(&mut self) {
        if let Some((space, url)) = self.closed.pop() {
            self.landed = None;
            // Back where it was closed. A normal page whose space is gone comes back in a
            // normal space, never in the private one (private pages leave this list as
            // private browsing ends, so they always find theirs).
            let home = Some(space).filter(|s| self.b.space(*s).is_some()).or_else(|| {
                if self.b.in_private() { self.b.private_return.or_else(|| self.b.spaces.iter().find(|s| !s.private).map(|s| s.id)) } else { None }
            });
            if let Some(home) = home {
                let _ = self.b.switch_space(home);
            }
            self.open_tab(&url);
        }
    }

    /// Creates the Chromium window for a tab the first time it is shown: restored sessions
    /// load lazily, like a browser that saves memory. Native internal tabs (`lointain://settings`)
    /// never create a Chromium window.
    pub fn ensure_engine_tab(&mut self, id: TabId) {
        if !self.engine_live || self.created.contains(&id) || self.is_settings_tab(id) {
            return;
        }
        if let Some(t) = self.b.tab(id) {
            let url = url::with_pdf_navpanes_hidden(&t.url);
            if self.b.is_private(id) {
                self.private_pages += 1;
                self.engine.send(Command::CreatePrivateTab { tab: id.0, url });
            } else {
                self.engine.send(Command::CreateTab { tab: id.0, url });
            }
            self.created.insert(id);
        }
    }

    /// Tabs in the current space that appear in the sidebar's pinned/today lists (skipping
    /// tile-owned extension tabs so ⌘1–9 and ⌃Tab match what the user sees).
    pub fn visible_ordered(&self) -> Vec<TabId> {
        self.b
            .current()
            .ordered()
            .filter(|&id| !crate::extensions::is_tile_owned_tab(self, id))
            .collect()
    }

    pub fn cycle_tab(&mut self, dir: isize) {
        let order = self.visible_ordered();
        if order.is_empty() {
            return;
        }
        let i = self.b.current().active.and_then(|a| order.iter().position(|t| *t == a)).unwrap_or(0) as isize;
        let next = order[(i + dir).rem_euclid(order.len() as isize) as usize];
        self.select(next);
    }

    pub fn nth_tab(&mut self, n: u8) {
        let order = self.visible_ordered();
        let pick = if n == 9 { order.last() } else { order.get(n as usize - 1) };
        if let Some(&id) = pick {
            self.select(id);
        }
    }

    pub fn switch_space(&mut self, id: SpaceId) {
        self.settings.recording_key = None;
        self.settings.pending_conflict = None;
        self.settings.reset_armed = false;
        if self.b.switch_space(id).is_ok() {
            self.interrupt_drag(crate::drag::DragInterrupt::SwitchSpace);
            self.landed = None;
            // The keys go with the space: to its page, or to the browser when it has none
            // (they stayed with the last space's page, so typing went nowhere you could see).
            if let Some(t) = self.b.current().active {
                if self.is_settings_tab(t) {
                    let hex = self.b.current().color.clone();
                    self.settings.sync_from(&self.config, hex.as_deref());
                    self.engine.send(Command::FocusUi);
                } else {
                    self.ensure_engine_tab(t);
                    self.engine.send(Command::FocusPage(t.0));
                }
            } else {
                self.engine.send(Command::FocusUi);
            }
            self.dirty = true;
        }
    }

    pub fn cycle_space(&mut self, dir: isize) {
        self.b.cycle_space(dir);
        let id = self.b.active_space;
        self.switch_space(id);
    }

    // ---- actions ----------------------------------------------------------------------------

    pub fn run(&mut self, a: Action, tx: &mut Tx) {
        let active = self.b.current().active;
        match a {
            Action::NewSpace => {
                let n = self.b.spaces.iter().filter(|s| !s.private).count() + 1;
                self.b.new_space(&format!("Space {n}"));
                self.dirty = true;
            }
            Action::NewPrivate => self.open_private(),
            Action::EndPrivate => {
                if self.b.private_space().is_some() {
                    self.end_private()
                } else {
                    self.notify("No private browsing to end")
                }
            }
            Action::DeleteSpace if self.b.in_private() => self.end_private(),
            Action::DeleteSpace => {
                let id = self.b.active_space;
                let name = self.b.current().name.clone();
                // Its pages go on the reopen list, so ⇧⌘T brings them back one by one.
                let urls: Vec<String> = self.b.current().ordered().filter_map(|t| self.b.tab(t)).map(|t| t.url.clone()).collect();
                match self.b.close_space(id) {
                    Ok(closed) => {
                        self.interrupt_drag(crate::drag::DragInterrupt::Cancel);
                        self.closed.extend(urls.into_iter().rev().map(|u| (id, u)));
                        closed.iter().for_each(|t| self.engine.send(Command::CloseTab(t.0)));
                        self.created.retain(|t| !closed.contains(t));
                        if let Some(t) = self.b.current().active {
                            self.ensure_engine_tab(t);
                        }
                        let n = closed.len();
                        self.notify(if n == 0 { // sweep: allow, spans lines (a notice's wording); the space closing is what the delete tests check
                            format!("Deleted {name}")
                        } else {
                            format!("Deleted {name} and its {n} tab{}. ⇧⌘T reopens them here, one at a time", if n == 1 { "" } else { "s" })
                        });
                        self.dirty = true;
                    }
                    Err(_) => self.notify("The last space stays: make another one first"),
                }
            }
            Action::NextSpace => self.cycle_space(1),
            Action::PrevSpace => self.cycle_space(-1),
            Action::ToggleSidebar => {
                self.landed = None;
                self.sidebar = !self.sidebar;
                if !self.sidebar {
                    self.interrupt_drag(crate::drag::DragInterrupt::Cancel);
                }
                self.sidebar_anim = None;
                self.appearance_revealed_sidebar = false;
            }
            Action::Appearance => {
                if !self.sidebar {
                    self.landed = None;
                    self.sidebar = true;
                    self.sidebar_anim = None;
                    self.appearance_open = true;
                    self.appearance_revealed_sidebar = true;
                } else if self.appearance_open {
                    self.close_appearance();
                } else {
                    self.appearance_open = true;
                }
            }
            Action::Settings => {
                if self.bar.open && self.bar.mode == BarMode::Find {
                    crate::find::close(self, tx);
                }
                self.open_settings();
                if self.settings_active() {
                    tx.focus_when_shown("settings-search", false);
                }
            }
            Action::Welcome => {
                if self.bar.open && self.bar.mode == BarMode::Find {
                    crate::find::close(self, tx);
                }
                self.open_welcome();
                tx.animated();
            }
            Action::CloseTab => {
                if let Some(t) = active {
                    self.close(t);
                }
            }
            Action::PinTab => {
                if let Some(t) = active {
                    if self.b.pin(t).is_err() {
                        let _ = self.b.unpin(t);
                    }
                    self.dirty = true;
                }
            }
            Action::MoveTabUp | Action::MoveTabDown => {
                if let Some(t) = active
                    && self.b.nudge_tab(t, if a == Action::MoveTabUp { -1 } else { 1 }).is_ok()
                {
                    self.dirty = true;
                }
            }
            Action::Reload => {
                if let Some(t) = active.filter(|t| !self.is_settings_tab(*t)) {
                    self.engine.send(Command::Reload(t.0));
                }
            }
            Action::Back => {
                if let Some(t) = active.filter(|t| !self.is_settings_tab(*t)) {
                    self.engine.send(Command::Back(t.0));
                }
            }
            Action::Forward => {
                if let Some(t) = active.filter(|t| !self.is_settings_tab(*t)) {
                    self.engine.send(Command::Forward(t.0));
                }
            }
            Action::CopyUrl => {
                if let Some(t) = self.b.active_tab() {
                    let u = t.url.clone();
                    tx.copy(u);
                    self.notify_success("Copied the page address");
                }
            }
            Action::OpenConfig => {
                let _ = std::process::Command::new("open").arg(&self.dir).spawn();
                self.notify_success("Opened the config folder. Edits apply as you save.");
            }
            Action::LoadExtension => {
                self.open_tab("chrome://extensions");
                self.notify("Turn on Developer mode, then Load unpacked");
            }
            Action::Extensions => self.open_tab("chrome://extensions"),
            Action::History => self.open_tab("chrome://history"),
            Action::Downloads => self.open_tab("chrome://downloads"),
            Action::ChromiumSettings => self.open_tab("chrome://settings"),
            Action::ZoomIn | Action::ZoomOut | Action::ZoomReset => {
                if let Some(id) = self.b.current().active.filter(|t| !self.is_settings_tab(*t)) {
                    self.engine.send(Command::Zoom { tab: id.0, dir: match a { Action::ZoomIn => 1, Action::ZoomOut => -1, _ => 0 } });
                }
            }
            Action::Print => {
                if let Some(id) = self.b.current().active.filter(|t| !self.is_settings_tab(*t)) {
                    self.engine.send(Command::Print(id.0));
                }
            }
            Action::DevTools => {
                if let Some(id) = self.b.current().active.filter(|t| !self.is_settings_tab(*t)) {
                    self.engine.send(Command::DevTools(id.0));
                }
            }
            Action::SplitWith => self.open_split_bar(tx),
            Action::NewTabInSplit => self.open_bar(BarMode::NewSplit, tx),
            Action::FlipSplit => self.flip_split(),
            Action::SwapSplit => self.swap_split(),
            Action::Unsplit => self.end_split(),
            Action::DismissToast => {
                if self.visible_toast().is_some() {
                    self.dismiss_toast();
                }
            }
            Action::ToastAction => {
                if let Some(act) = self.visible_toast().and_then(|t| t.action.clone()) {
                    self.run_toast_action(&act, tx);
                }
            }
            Action::Quit => {
                self.quitting = true;
                tx.quit()
            }
        }
        tx.animated();
    }

    pub fn run_mod(&mut self, id: &str, tx: &mut Tx) {
        let snapshot = mods::Snapshot {
            tabs: self
                .b
                .current()
                .ordered()
                .filter_map(|t| self.b.tab(t))
                .map(|t| (t.label(), t.url.clone(), Some(t.id) == self.b.current().active))
                .collect(),
            space: self.b.current().name.clone(),
        };
        match self.mods.run(id, snapshot) {
            Ok(effects) => {
                for e in effects {
                    match e {
                        mods::Effect::Open(u) => {
                            let u = match url::interpret(&u) {
                                Some(Typed::Url(u)) => u,
                                _ => u,
                            };
                            self.open_tab(&u)
                        }
                        mods::Effect::Search(q) => {
                            let u = url::search_url(&self.config.search.url, &q);
                            self.open_tab(&u)
                        }
                        mods::Effect::Run(a) => match Action::from_id(&a) {
                            Some(a) => self.run(a, tx),
                            None => self.warn(format!("A mod asked for \"{a}\", which is not a command")),
                        },
                        mods::Effect::Notify(t) => self.notify(t),
                    }
                }
            }
            Err(e) => self.warn(e),
        }
    }

    /// How much of the desktop shows through the window frame now: the config's transparency,
    /// except in private browsing's night look, which stays solid.
    pub fn glass(&self) -> f32 {
        if self.b.in_private() && crate::private::is_night(self) { 0.0 } else { self.config.glass() }
    }

    pub fn apply_theme(&mut self) {
        self.engine.host(Host::CornerRadius(self.theme.radius.page as f64));
        // The extension popup panel takes the command bar's corners and edge, so it belongs
        // to the theme like the bar does; it fades in at half the bar's spring.
        let edge = &self.theme.borders.bar;
        let line = if edge.color.is_empty() { &self.theme.colors.line } else { &edge.color };
        let mut rgba = lointain_core::theme::parse_hex(line).unwrap_or([0.0; 4]).map(|c| c as f64);
        // The popup page is light when pages are (see [pages] scheme): a faint border would
        // vanish against a white popup and a white page under it, so a light popup gets a dark
        // hairline unless the bar's border is already strong on its own.
        let popup_light = match self.config.pages.scheme.to_ascii_lowercase().as_str() {
            "dark" => false,
            "theme" => !self.theme.dark(),
            "system" => false,
            _ => true,
        };
        if popup_light && rgba[3] < 0.5 {
            rgba = [0.0, 0.0, 0.0, 0.18];
        }
        self.engine.host(Host::PopoverLook(engine::PopoverLook { // sweep: allow, spans lines; settings_reach_the_engine asserts the PopoverLook host call
            radius: (self.theme.radius.bar as f64).min(16.0),
            edge: (edge.width as f64).max(if popup_light { 1.0 } else { 0.0 }),
            edge_rgba: rgba,
            fade: (self.theme.motion.bar as f64 * 0.55).min(0.3),
        }));
        if self.config.pages.scheme.eq_ignore_ascii_case("theme") {
            self.apply_scheme();
        }
        self.shown = None;
    }

    /// Re-reads config, keys and mods after a file changed.
    pub fn reload(&mut self) {
        let loaded = files::load(&self.dir);
        let mut problems = loaded.problems;
        // A file that fails to parse keeps the last good values: a typo while editing never
        // drops the browser back to the defaults.
        let prev_config = self.config.clone();
        if loaded.config_ok {
            // The sidebar follows config.toml only when that setting itself changes, so another
            // edit never brings back a sidebar hidden with ⌘S.
            if loaded.config.sidebar.visible != self.config.sidebar.visible {
                self.sidebar = loaded.config.sidebar.visible;
            }
            self.config = loaded.config;
        }
        if self.config.mods.enabled {
            self.mods = Mods::load(&self.dir.join("mods"));
            problems.extend(self.mods.problems.clone());
        } else {
            self.mods = Mods::default();
        }
        self.mod_commands = self.mods.commands();
        match files::load_keys(&self.dir) {
            Ok(k) => self.set_keymap(k),
            Err(e) => problems.push(e),
        }
        self.apply_config();
        self.apply_theme();
        if self.settings_active() {
            let hex = self.b.current().color.clone();
            self.settings.sync_preserving_drafts(&prev_config, &self.config, hex.as_deref());
        }
        if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) {
            eprintln!("lointain: files reloaded: transparency {:?}", self.config.transparency);
        }
        if !problems.is_empty() {
            self.warn_all(&problems);
        } else {
            // The config file that was wrong is fine now: clear only config errors (active or held),
            // leaving unrelated errors like a failed download untouched.
            if self.toast.clear_source(lointain_core::toast::ToastSource::Config) {
                self.toast_last_clock = None;
                self.toast_measured_size = None;
            }
        }
    }

    /// Re-reads installed extensions (startup unpacked + Chromium profile) after Chromium updates
    /// its extension preferences. Returns true only when the visible extension list changed.
    pub fn reload_extensions(&mut self) -> bool {
        let next = crate::extensions::read_all(&self.unpacked_extensions, &self.dir.join("Profile"));
        if next == self.extensions {
            return false;
        }
        self.extension_icons = crate::extensions::load_icons(&next);
        self.extensions = next;
        true
    }

    // ---- engine events ----------------------------------------------------------------------

    pub fn on_engine(&mut self, e: engine::Event, tx: &mut Tx) -> bool {
        use engine::Event as E;
        match e {
            E::Ready => {
                // Chromium's start-up may install its own link handler: take it back.
                self.engine.host(Host::ListenForUrls);
                self.engine_live = true;
                self.apply_scheme();
                if let Some(t) = self.b.current().active {
                    self.ensure_engine_tab(t);
                }
            }
            E::Url(k, u) => {
                let id = TabId(k);
                let u = url::strip_pdf_navpanes(&u);
                if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) { // sweep: allow, debug logging only
                    eprintln!("[url] tab={k} {u}");
                }
                self.pending.remove(&id);
                if let Some(t) = self.b.tab_mut(id)
                    && t.url != u
                {
                    // Another site: the last one's icon no longer belongs to this tab.
                    if url::host(&t.url) != url::host(&u) {
                        self.favicons.remove(&id);
                        self.favicon_origin.remove(&id);
                    }
                    t.url = u.clone();
                    if !self.b.is_private(id) {
                        self.tick += 1;
                        session::visit(&mut self.history, &u, "", self.tick, 5000);
                    }
                    self.dirty = true;
                }
            }
            E::Title(k, title) => {
                let id = TabId(k);
                // Pages repeat their title (players, feeds, chat counters): the same one again
                // changes nothing, so it costs no redraw and no session save.
                // A new address keeps the last page's title until this news: history must
                // still get it for the new address.
                let private = self.b.is_private(id);
                if self.b.tab(id).is_some_and(|t| t.title == title && (private || session::titled(&self.history, &t.url, &title))) {
                    return false;
                }
                if let Some(t) = self.b.tab_mut(id) {
                    t.title = title.clone();
                    let u = t.url.clone();
                    if !private {
                        session::retitle(&mut self.history, &u, &title);
                    }
                    self.dirty = true;
                }
            }
            E::Loading { tab, loading, back, forward, secure } => {
                let id = TabId(tab);
                let cleared_toast = if loading {
                    self.toast.clear_source(lointain_core::toast::ToastSource::Tab(tab))
                } else {
                    self.toast.clear_source(lointain_core::toast::ToastSource::Keychain)
                };
                crate::ipc::on_loading(self, tab, loading);
                // The same state again (pages report it on every frame load and history push)
                // changes nothing on screen.
                if !cleared_toast
                    && self.b.tab(id).is_some_and(|t| t.loading == loading)
                    && self.nav.get(&id).is_some_and(|n| n.back == back && n.forward == forward)
                    && self.secure.get(&id) == Some(&secure)
                    && (loading || self.pending.get(&id).is_none())
                    && !(loading && self.nothing_loaded && self.first_load.is_none())
                {
                    return false;
                }
                if let Some(t) = self.b.tab_mut(id) {
                    t.loading = loading;
                }

                if !loading {
                    // The load ended without taking the typed address (a download, say).
                    self.pending.remove(&id);
                }
                self.secure.insert(id, secure);
                if loading && self.nothing_loaded && self.first_load.is_none() {
                    self.first_load = Some(std::time::Instant::now());
                } else if !loading {
                    self.nothing_loaded = false;
                    self.first_load = None;
                }
                self.nav.insert(id, Nav { back, forward });
                // Chrome-style CEF does not report favicon URLs, so fetch the site's
                // /favicon.ico once per origin after a load.
                if !loading
                    && let Some(origin) = self.b.tab(id).and_then(|t| origin(&t.url))
                    && self.favicon_origin.get(&id) != Some(&origin)
                {
                    self.engine.send(Command::FetchFavicon { tab, url: format!("{origin}/favicon.ico") });
                    self.favicon_origin.insert(id, origin);
                }
            }
            E::Favicon(k, u) => self.engine.send(Command::FetchFavicon { tab: k, url: u }),
            E::FaviconRgba(k, w, h, rgba) => {
                // A private page's icon is drawn, never kept: no file, no icon for its site.
                if let Some(host) = self.b.tab(TabId(k)).filter(|_| !self.b.is_private(TabId(k))).and_then(|t| url::host(&t.url)) {
                    crate::files::save_icon(&self.dir, &host, w, h, &rgba);
                    self.host_icons.insert(host, rune::Pixels::from_rgba(w, h, rgba.clone()));
                }
                self.favicons.insert(TabId(k), rune::Pixels::from_rgba(w, h, rgba));
            }
            E::OpenTab { from, url, foreground, private } => {
                // Web pages cannot open Lointain's internal `lointain://` tabs.
                if url::is_internal(&url) {
                    return false;
                }
                // Placed by the profile the asking page runs in (Chromium says), never by the
                // space on screen: a private popup's link stays private, a normal page's stays
                // normal. A private page asking after private browsing ended gets nothing.
                let opener = self.b.tab(TabId(from)).map(|t| t.space).filter(|sp| self.b.space(*sp).is_some_and(|sp| sp.private == private));
                let space = if private {
                    opener.or(self.b.private_space())
                } else {
                    opener
                        .or(Some(self.b.active_space).filter(|_| !self.b.in_private()))
                        .or(self.b.private_return)
                        .or_else(|| self.b.spaces.iter().find(|sp| !sp.private).map(|sp| sp.id))
                };
                let Some(space) = space else {
                    eprintln!("lointain: a private page asked for a tab after private browsing ended; dropped");
                    return false;
                };
                let clean = url::strip_pdf_navpanes(&url);
                let before = self.b.current().active;
                if let Ok(id) = self.b.new_tab(space, &clean) {
                    self.ensure_engine_tab(id);
                    if !foreground && let Some(b) = before {
                        let _ = self.b.select_tab(b);
                    }
                    self.dirty = true;
                }
            }
            E::Shortcut(s) => self.shortcut(&s, tx),
            E::PopoverClosed => self.popover = None,
            E::Download(d) => crate::downloads::on_event(self, d),
            E::CdpResult { id, ok, result, .. } => {
                crate::ipc::on_cdp_result(self, id, ok, &result);
                return false;
            }
            E::Found { tab, count, active, last } => crate::find::on_found(self, tab, count, active, last),
            E::PageFocused(k) => {
                // The bar covers the page, so a page taking focus while it is open is Chromium
                // grabbing it for a load: let the bar settle it (take it back or close).
                if self.bar.open && self.bar.blurred.is_none() && self.engine.page_is_key(k) {
                    self.bar.blurred = Some(f64::NAN);
                    tx.wake_after(std::time::Duration::ZERO);
                } else if !self.bar.open && self.engine.page_is_key(k) {
                    let closed_panel = self.close_appearance();
                    // A click in the other page of a split: it takes the keys and the sidebar.
                    // Only when its window has them: Chromium also focuses a page it has just
                    // made (a restored split's second page), which must not take them.
                    return self.page_focused(TabId(k)) || closed_panel;
                } else {
                    // Chromium's focus news alone changes nothing on screen: no redraw.
                    return false;
                }
            }
            E::Crashed(k) => {
                let id = TabId(k);
                if let Some(t) = self.b.tab_mut(id) {
                    t.loading = false;
                    self.failed.insert(id);
                    if self.b.current().active == Some(id) {
                        let crashed = lointain_core::toast::Toast::error("This page stopped working")
                            .with_source(lointain_core::toast::ToastSource::Tab(k))
                            .with_action(lointain_core::toast::ToastAction::ReloadPage(k))
                            .with_private(self.b.is_private(TabId(k)));
                        self.push_toast(crashed);
                    }
                }
            }
            E::Loaded(k) => {
                self.failed.remove(&TabId(k));
            }
            E::LoadFailed(k, u) => {
                // Not a page worth finding again: keep it out of history, and mark the tab.
                if !self.b.is_private(TabId(k)) {
                    session::forget(&mut self.history, &u);
                }
                self.failed.insert(TabId(k));
                self.dirty = true;
            }
            E::OpenUrl(u) => {
                eprintln!("lointain: link from another app: {u}");
                // Another app's link is not private: it opens in the space you came from.
                if self.b.in_private()
                    && let Some(back) = self.b.private_return.or_else(|| self.b.spaces.iter().find(|s| !s.private).map(|s| s.id))
                {
                    let _ = self.b.switch_space(back);
                }
                self.open_tab(&u);
                self.engine.send(Command::Activate);
            }
            E::Closed(k) => {
                // A page that closed itself (window.close() after a sign-in, say) closes its tab.
                // Not while the app quits: the page on screen closes with the browser window
                // then, and closing its tab would save a session without it.
                if !self.quitting && !rune::quitting() && self.b.tab(TabId(k)).is_some() {
                    self.close(TabId(k));
                }
            }
        }
        true
    }

    /// Runs a key's command by its keys.toml id (`bar.open`, `tab.3`, or any bar action id).
    pub fn shortcut(&mut self, id: &str, tx: &mut Tx) {
        match id {
            "bar.open" => {
                if self.bar.open {
                    self.close_bar(tx)
                } else {
                    self.open_bar(BarMode::NewTab, tx)
                }
            }
            "bar.edit" => self.open_bar(BarMode::Edit, tx),
            "find.open" => {
                if self.settings_active() {
                    tx.focus("settings-search", false);
                } else {
                    crate::find::open(self, tx);
                }
            }
            "tab.reopen" => self.reopen(),
            "tab.next" => self.cycle_tab(1),
            "tab.prev" => self.cycle_tab(-1),
            "extension.popup" => {
                if let Some(e) = self.extensions.iter().find(|e| e.page.is_some()).map(|e| e.id.clone()) {
                    crate::extensions::toggle_popup(self, &e);
                }
            }
            "keys.open" => {
                if self.bar.open && self.bar.mode == BarMode::Find {
                    crate::find::close(self, tx);
                }
                self.open_settings_section(crate::settings::Section::Shortcuts);
                tx.focus_when_shown("settings-search", false);
            }
            n if n.starts_with("tab.") && n[4..].parse::<u8>().is_ok_and(|n| (1..=9).contains(&n)) => self.nth_tab(n[4..].parse().unwrap()), // sweep: allow, the argument's type comes from the call, so it cannot be planted; three_tabs_next_previous_and_last checks ⌘1 and ⌘9
            other => match Action::from_id(other) {
                Some(a) => self.run(a, tx),
                None => eprintln!("lointain: no command {other:?} for a key"),
            },
        }
        tx.animated();
    }

    /// Hands the engine the settings it keeps itself: the download folder, the popup's corner.
    pub fn apply_config(&mut self) {
        let dir = files::resolve(&self.dir, &self.config.downloads.folder);
        self.engine.host(Host::DownloadDir(dir));
        self.engine.host(Host::PopoverLeft(self.config.sidebar.popup.eq_ignore_ascii_case("left")));
        self.apply_scheme();
    }

    /// Light or dark mode for pages and popups, from `[pages] scheme`.
    pub fn apply_scheme(&mut self) {
        if !self.engine_live && !self.engine.ready() {
            return;
        }
        let dark = match self.config.pages.scheme.to_ascii_lowercase().as_str() {
            "light" => Some(false),
            "dark" => Some(true),
            "theme" => Some(self.theme.dark()),
            _ => None,
        };
        self.engine.send(Command::SetColorScheme(dark));
    }

    /// Takes a new keymap: the window side reads it from `self`, the page side gets its table.
    pub fn set_keymap(&mut self, k: lointain_core::keys::Keymap) {
        self.engine.host(Host::PageKeys(k.page_table()));
        if k.chords("bar.open").is_empty() && !self.keymap.chords("bar.open").is_empty() {
            self.notify("keys.toml leaves the command bar with no key. The New tab row still opens it.");
        }
        self.keymap = k;
    }

    /// Opens keys.toml in the default editor.
    pub fn open_keys(&mut self) {
        let f = self.dir.join("keys.toml");
        files::ensure_keys_file(&self.dir);
        let _ = std::process::Command::new("open").arg("-t").arg(&f).spawn();
        self.notify("Opened keys.toml. Save it and the new keys work at once.");
    }

    pub fn save_session(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        if let Some(s) = &self.saver {
            s.save(session::save(&self.b, &self.history));
        }
    }
}

/// `scheme://host[:port]` of a web URL, None for anything else (chrome://, about:, files).
fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next().filter(|h| !h.is_empty())?;
    Some(format!("{scheme}://{host}"))
}

#[cfg(test)]
mod origin_tests {
    #[test]
    fn origins() {
        assert_eq!(super::origin("https://en.wikipedia.org/wiki/Arc"), Some("https://en.wikipedia.org".into()));
        assert_eq!(super::origin("http://localhost:8080?x"), Some("http://localhost:8080".into()));
        assert_eq!(super::origin("chrome://version"), None);
        assert_eq!(super::origin("about:blank"), None);
    }
}

impl State {
    /// Steps the sidebar animation from the frame clock. True while it moves.
    pub fn step_sidebar(&mut self, clock: f64) -> bool {
        let target = if self.sidebar { 1.0 } else { 0.0 };
        if self.sidebar_anim.is_none() {
            if (self.sidebar_shown - target).abs() < 1e-3 {
                return false;
            }
            self.sidebar_anim = Some((f64::NAN, self.sidebar_shown));
        }
        let (start, from) = self.sidebar_anim.as_mut().expect("set above");
        if start.is_nan() {
            *start = clock;
        }
        let dur = (self.theme.motion.sidebar as f64).max(0.01);
        let t = ((clock - *start) / dur).clamp(0.0, 1.0) as f32;
        // Ease out cubic, from wherever the sidebar was (a toggle mid-way turns it smoothly).
        let e = 1.0 - (1.0 - t).powi(3);
        self.sidebar_shown = *from + (target - *from) * e;
        if t >= 1.0 {
            self.sidebar_shown = target;
            self.sidebar_anim = None;
        }
        true
    }
}

#[cfg(test)]
mod sidebar_tests {
    use super::State;

    #[test]
    fn sidebar_eases_out_and_back_and_stops() {
        let mut s = State::demo();
        let d = s.theme.motion.sidebar as f64;
        assert_eq!(s.sidebar_shown, 1.0);
        s.sidebar = false;
        assert!(s.step_sidebar(10.0)); // stamps the start
        assert!(s.step_sidebar(10.0 + d * 0.5));
        let mid = s.sidebar_shown;
        assert!(mid > 0.0 && mid < 0.5, "ease-out is past half way at half time: {mid}");
        // Turn back mid-way: it reverses from where it is, no jump.
        s.sidebar = true;
        s.sidebar_anim = None;
        assert!(s.step_sidebar(20.0));
        assert!((s.sidebar_shown - mid).abs() < 1e-6);
        assert!(s.step_sidebar(20.0 + d));
        assert_eq!(s.sidebar_shown, 1.0);
        assert!(!s.step_sidebar(30.0), "settled: no more frames asked for");
    }
}
