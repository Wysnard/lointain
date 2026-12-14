//! The app's state and every method that changes it. Views read `State`; handlers call these.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use lointain_core::commands::{self, Action, HistoryEntry, Item, ModCommand, Sources, Target};
use lointain_core::config::Config;
use lointain_core::scope::{self, BarScope, CommandScope, FollowupItem, FollowupTarget, PickSearchOutcome};
use lointain_core::session;
use lointain_core::theme::Theme;
use lointain_core::url::{self, Typed};
use lointain_core::{ArchiveId, Browser, CloseOutcome, FolderId, Placement, Section, SpaceId, TabId};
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
    /// Prior unscoped highlighted row index restored when popping back to the main command bar.
    pub saved_sel: usize,
    /// Saved filter text from `CommandScope::ArchivedSpaces` while confirming a permanent delete,
    /// restored on Cancel/Escape and cleared after permanent deletion.
    pub archived_filter: String,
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

/// Inline sidebar folder create or rename editor state.
#[derive(Clone, Debug)]
pub struct FolderEditor {
    /// `Some(fid)` when renaming an existing folder; `None` when creating a new folder.
    pub folder: Option<FolderId>,
    /// Target section when creating a new folder.
    pub section: Section,
    /// Tabs to move into the newly created folder on commit (e.g. pairing two kept links).
    pub initial_tabs: Vec<TabId>,
    pub input: TextEdit,
    /// Inline validation error (cleared on edit).
    pub error: Option<String>,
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
    /// Native in-pane recovery state for tabs whose main frame failed to load or renderer crashed.
    pub recovery: HashMap<TabId, crate::recovery::RecoveryState>,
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
    /// Height the sidebar leaves the regular tab list (points, from its last layout), so an
    /// overflowing list can show whole rows only.
    pub tab_list_room: f32,
    /// Whether the regular tab list hides rows above its viewport (its overflow cue shows).
    pub tab_list_hidden_above: bool,
    /// How far the page has moved aside for a dragged tab, 0 (whole card) to 1 (its half), and
    /// when that started (NaN until the next poll stamps it).
    pub preview_t: f32,
    pub preview_start: Option<f64>,
    pub bar: Bar,
    pub hovered: Option<TabId>,
    pub hovered_folder: Option<FolderId>,
    /// Sidebar tab row or split half currently holding keyboard focus (shows direct `×` on inactive rows).
    pub focused_tab: Option<TabId>,
    pub focused_folder: Option<FolderId>,
    /// Inline sidebar folder create/rename editor, when active.
    pub folder_editor: Option<FolderEditor>,
    /// Collapsed folder currently hovered during a tab drag (`(fid, start_clock)` for 480ms auto-expand).
    pub drag_folder_hover: Option<(FolderId, f64)>,
    /// Open sidebar tab/folder/section right-click or keyboard context menu.
    pub tab_menu: Option<crate::tab_menu::TabMenu>,
    /// Open web page or link context menu (`page_menu.rs`).
    pub page_menu: Option<crate::page_menu::PageMenu>,
    /// Lightweight Ctrl+Tab MRU tab switcher (`switcher.rs`).
    pub switcher: crate::switcher::Switcher,
    /// Multi-tab sidebar selection state (`tab_selection.rs`).
    pub tab_selection: crate::tab_selection::TabSelection,
    /// Sidebar tab hover preview state and bounded memory-only thumbnail cache.
    pub hover_preview: crate::hover_preview::HoverPreview,
    /// Subtle page-corner hovered link destination status pill state (`link_status.rs`).
    pub link_status: crate::link_status::LinkStatus,
    /// Element key in the main browser window to restore keyboard focus to on the next frame.
    pub restore_focus: Option<String>,
    /// A tab being dragged in the sidebar, and where it would land (`drag.rs`).
    pub drag: Option<crate::drag::Drag>,
    /// The tab the last drop landed, which alone animates in (a space switch redraws every
    /// row, and they must not slide or fade then).
    pub landed: Option<TabId>,
    /// The last move to another space, while its note can still undo it.
    pub undo: Option<crate::drag::Undo>,
    /// Compact confirmation popup for Space archive or permanent Space deletion.
    pub confirm: Option<crate::confirm::SpaceConfirm>,
    /// Laid-out rects of Space dots during an active drag (window points), used for generous
    /// cross-gap hit-testing and centering the floating favicon above the hovered target dot.
    pub space_dot_rects: HashMap<SpaceId, [f32; 4]>,
    /// Laid-out rect of the active pin slot or empty pin zone during a drag, so the floating
    /// favicon centers inside it cleanly.
    pub pin_slot_rect: Option<[f32; 4]>,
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
    pub hover_window: Option<rune::WindowHandle>,
    pub toast_window: Option<rune::WindowHandle>,
    pub peek_window: Option<rune::WindowHandle>,
    pub drag_overlay_shown: bool,
    pub drag_overlay_attached: bool,
    pub hover_overlay_shown: bool,
    pub hover_overlay_attached: bool,
    pub hover_excluded: bool,
    /// The light or dark system appearance last given to the windows (`true` = dark), so the
    /// bar's system blur and the traffic lights follow the theme, not the Mac's setting.
    pub scheme: Option<bool>,
    /// Loaded extensions (startup unpacked + Chromium profile), for address bar buttons and the bar.
    pub extensions: Vec<crate::extensions::Extension>,
    /// Validated unpacked extension folders passed to Chromium at startup (from config.toml / env).
    pub unpacked_extensions: Vec<PathBuf>,
    /// Native Extension Management (`lointain://extensions`) state and inspected site access.
    pub ext_manager: crate::ext_manager::ExtManagerState,
    pub renaming: Option<(SpaceId, TextEdit)>,
    pub(crate) renaming_dead: TextEdit,
    pub(crate) renaming_focused: bool,
    /// Inline new-Space name editor in the sidebar header (opened by footer `+`), holding the
    /// draft `TextEdit` until Enter/Check commits so Escape/blur never leaves a phantom Space.
    pub creating_space: Option<TextEdit>,
    pub(crate) creating_space_dead: TextEdit,
    pub(crate) creating_space_empty_tried: bool,
    /// Headless snapshots draw the bar inside the main window.
    pub bar_inline: bool,
    /// keys.toml, laid over the defaults (the last good version when the file has a mistake).
    pub keymap: lointain_core::keys::Keymap,
    /// The extension whose popup is open over the page, by id.
    pub popover: Option<String>,
    /// Downloads this session, newest last, until dismissed.
    pub downloads: Vec<crate::downloads::Item>,
    /// Last CEF-confirmed download state per download id, so Paused / Resumed toasts only appear
    /// after Chromium confirms the state transition (never optimistically on click).
    pub download_confirmed: HashMap<u32, lointain_engine::DownloadState>,
    /// In-flight pause/resume requests awaiting CEF confirmation so row status, controls, and
    /// toasts stay strictly consistent with Chromium's confirmed download state.
    pub download_pending: HashMap<u32, crate::downloads::PendingOp>,
    /// In-place Downloads sidebar view state.
    pub downloads_drawer: crate::downloads_drawer::DownloadsDrawerState,
    /// Extension icons, by extension id.
    pub extension_icons: HashMap<String, rune::Pixels>,
    pub(crate) extension_buttons: HashMap<String, [f32; 4]>,
    /// The sidebar's bottom extension dock: first visible icon and unspent wheel travel.
    pub ext_dock: crate::extensions::Dock,
    /// The window's place from the last run, until it has been put back.
    pub saved_window: Option<lointain_core::window::Saved>,
    /// The window's frame as last seen, when it last moved, and whether that place is saved.
    pub window_seen: Option<([f64; 4], std::time::Instant, bool)>,
    /// Pages opened in this private session, for the ending's "N pages closed".
    pub private_pages: usize,
    /// When End was first clicked with several private tabs open: a second click within a few
    /// seconds ends private browsing.
    pub end_armed: Option<std::time::Instant>,
    /// Whether the Private start screen's "Who can see my activity?" disclosure is expanded.
    /// Transient UI state only; never persisted and resets on navigation, bar open, space switch,
    /// Escape, or ending private browsing.
    pub private_info_open: bool,
    /// The colour and transparency panel at the foot of the sidebar is open.
    pub appearance_open: bool,
    /// Optional normal Space targeted by the Appearance panel (e.g. a background Space opened
    /// from its Space dot context menu without switching active Space). `None` edits the active Space.
    pub appearance_space: Option<SpaceId>,
    /// Transient inline custom-colour picker state inside the Appearance popover.
    pub appearance: crate::appearance::PickerState,
    /// True when opening the appearance panel temporarily revealed a hidden sidebar, so closing
    /// the panel restores it.
    pub appearance_revealed_sidebar: bool,
    /// True after clicking `#` in the appearance panel, so committing a custom hex reopens it.
    pub return_to_appearance: bool,
    /// Native Settings screen state (drawn inside the page card while `settings.open` is true).
    pub settings: crate::settings::SettingsState,
    /// Inline bookmark-folder importer inside Settings → General (`bookmark_import.rs`).
    pub bookmark_import: crate::bookmark_import::BookmarkImportState,
    /// Native History Timeline tab UI state (`lointain://history`). Retained across tab switches.
    pub history_ui: crate::history::HistoryUi,
    /// Active history drag batch `(url, title)` while dragging entries from History to sidebar.
    pub history_drag: Vec<(String, String)>,
    /// Active multi-tab drag batch in sidebar display order while dragging selected sidebar tabs.
    pub drag_tabs: Vec<TabId>,
    /// Open Site Information & Permissions panel anchored inside the sidebar below the address pill.
    pub site_info: Option<crate::site_info::SiteInfo>,
    /// Monotonic request generation for Site Information engine commands/events.
    pub site_info_req: u64,
    /// First-run Welcome & Setup flow state.
    pub welcome: crate::welcome::WelcomeState,
    /// Horizontal Spaces footer windowing, wheel scroll, and drag-over-arrow auto-scroll state.
    pub spaces_footer: crate::spaces_footer::SpacesFooterState,
    /// Hidden-sidebar auto-reveal ("peek") floating overlay state.
    pub peek: crate::sidebar_peek::SidebarPeek,
    /// Sleeping tabs: when each tab left view, and what the sleep rules wait for (`sleep.rs`).
    pub sleep: crate::sleep::Sleep,
    /// Session-only tab audio playback, per-tab mute, and isolated site-mute state (`audio.rs`).
    pub audio: crate::audio::AudioState,
    /// Actual per-tab page zoom levels reported by Chromium (`zoom.rs`).
    pub zoom: HashMap<TabId, crate::zoom::ZoomLevel>,
    /// Open compact Zoom popover anchored below the sidebar address field (`zoom.rs`).
    pub zoom_popover: Option<crate::zoom::ZoomPopover>,
    /// Quiet, noninteractive `"Copy link"` shortcut discovery tooltip below the address (`copy_hint.rs`).
    pub copy_hint: crate::copy_hint::CopyHint,
    /// Last `Host::ZoomPopoverOpen` state sent to the engine (avoids idle host calls).
    pub zoom_host_open: bool,
    /// Hover-driven Back/Forward tab navigation history popover state (`nav_history.rs`).
    pub nav_history: crate::nav_history::NavHistoryState,
    /// Active in-app floating Link Preview (never in `Browser.tabs`, session, or recents).
    pub link_preview: Option<crate::link_preview::LinkPreview>,
    /// Active standalone lightweight window for external macOS HTTP(S) Open URLs (always normal profile).
    pub quick_preview: Option<crate::link_preview::QuickPreview>,
    /// Monotonic sequence for ephemeral preview `TabKey`s (`LINK_PREVIEW_BASE + seq`).
    pub next_preview_key: u64,
    /// Native overlay window handle for in-app Link Preview.
    pub preview_window: Option<rune::WindowHandle>,
    /// Native standalone window handle for external lightweight HTTP(S) preview.
    pub quick_window: Option<rune::WindowHandle>,
    pub preview_excluded: bool,
    pub quick_excluded: bool,
    pub preview_overlay_rect: Option<[f64; 4]>,
    pub preview_cef_rect: Option<(u32, engine::TabKey, [f64; 4])>,
    pub quick_window_rect: Option<[f64; 4]>,
    pub quick_cef_rect: Option<(u32, engine::TabKey, [f64; 4])>,
    /// Last `Host::PinnedTabs` list sent to the engine (avoids idle host calls).
    pub pinned_tabs_sent: Vec<engine::TabKey>,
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
        let copy_hint_learned = files::read_copy_hint_learned(&dir);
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
            tab_list_room: 0.0,
            tab_list_hidden_above: false,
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
                saved_sel: 0,
                archived_filter: String::new(),
                pop_swallow_repeat: false,
                last_pointer: None,
            },
            hovered: None,
            hovered_folder: None,
            focused_tab: None,
            focused_folder: None,
            folder_editor: None,
            drag_folder_hover: None,
            tab_menu: None,
            page_menu: None,
            switcher: Default::default(),
            hover_preview: Default::default(),
            link_status: Default::default(),
            restore_focus: None,
            drag: None,
            landed: None,
            undo: None,
            confirm: None,
            space_dot_rects: HashMap::new(),
            pin_slot_rect: None,
            failed: Default::default(),
            recovery: HashMap::new(),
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
            hover_window: None,
            toast_window: None,
            peek_window: None,
            drag_overlay_shown: false,
            drag_overlay_attached: false,
            hover_overlay_shown: false,
            hover_overlay_attached: false,
            hover_excluded: false,
            scheme: None,
            extensions: vec![],
            unpacked_extensions: vec![],
            ext_manager: Default::default(),
            renaming: None,
            renaming_dead: TextEdit::new(""),
            renaming_focused: false,
            creating_space: None,
            creating_space_dead: TextEdit::new(""),
            creating_space_empty_tried: false,
            bar_inline: false,
            keymap: Default::default(),
            popover: None,
            downloads: vec![],
            download_confirmed: HashMap::new(),
            download_pending: HashMap::new(),
            downloads_drawer: Default::default(),
            extension_icons: HashMap::new(),
            extension_buttons: HashMap::new(),
            ext_dock: crate::extensions::Dock::default(),
            saved_window: None,
            window_seen: None,
            private_pages: 0,
            end_armed: None,
            private_info_open: false,
            appearance_open: false,
            appearance_space: None,
            appearance: Default::default(),
            appearance_revealed_sidebar: false,
            return_to_appearance: false,
            settings,
            history_ui: Default::default(),
            history_drag: vec![],
            drag_tabs: vec![],
            site_info: None,
            site_info_req: 0,
            welcome: Default::default(),
            bookmark_import: Default::default(),
            spaces_footer: Default::default(),
            tab_selection: Default::default(),
            peek: Default::default(),
            sleep: Default::default(),
            audio: Default::default(),
            zoom: HashMap::new(),
            zoom_popover: None,
            copy_hint: crate::copy_hint::CopyHint::with_learned(copy_hint_learned),
            zoom_host_open: false,
            nav_history: Default::default(),
            link_preview: None,
            quick_preview: None,
            next_preview_key: 0,
            preview_window: None,
            quick_window: None,
            preview_excluded: false,
            quick_excluded: false,
            preview_overlay_rect: None,
            preview_cef_rect: None,
            quick_window_rect: None,
            quick_cef_rect: None,
            pinned_tabs_sent: vec![],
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

    /// True when `id` is Lointain's built-in native History tab (`lointain://history`).
    pub fn is_history_tab(&self, id: TabId) -> bool {
        self.b.tab(id).is_some_and(|t| url::is_history(&t.url))
    }

    /// True when the active tab in the current space is Lointain's native History tab.
    pub fn history_active(&self) -> bool {
        self.b.current().active.is_some_and(|id| self.is_history_tab(id))
    }

    /// True when `id` is any Lointain-rendered native tab (`lointain://settings` or `lointain://history`).
    pub fn is_native_tab(&self, id: TabId) -> bool {
        self.b.tab(id).is_some_and(|t| url::is_native(&t.url))
    }

    /// True when the active tab in the current space is a Lointain-rendered native tab.
    pub fn native_active(&self) -> bool {
        self.b.current().active.is_some_and(|id| self.is_native_tab(id))
    }

    /// True when `id` is showing Lointain's native in-pane recovery view (load failure, offline,
    /// or renderer crash). Its Chromium window stays hidden while recovery is shown.
    pub fn is_recovery_tab(&self, id: TabId) -> bool {
        !self.is_native_tab(id) && self.recovery.contains_key(&id)
    }

    /// Retries a failed or crashed tab in place using a real engine reload/navigation.
    /// Keeps the recovery view visible in a `Loading…` state until Chromium actually succeeds.
    pub fn retry_recovery(&mut self, id: TabId) {
        if self.is_native_tab(id) || self.b.tab(id).is_none() {
            return;
        }
        let Some(rec) = self.recovery.get_mut(&id) else {
            return;
        };
        if rec.retrying {
            return;
        }
        rec.retrying = true;
        let failed_url = rec.url.clone();
        self.hover_preview.on_tab_navigated(id);
        self.close_site_info();
        if let Some(t) = self.b.tab_mut(id) {
            t.loading = true;
        }
        let had_page = self.created.contains(&id);
        if !had_page {
            self.ensure_engine_tab(id);
            return;
        }
        let cur_url = self.b.tab(id).map(|t| t.url.clone()).unwrap_or_default();
        if !failed_url.is_empty() && !cur_url.is_empty() && !crate::recovery::urls_match(&cur_url, &failed_url) {
            let engine_url = url::with_pdf_navpanes_hidden(&failed_url);
            self.pending.insert(id, failed_url);
            self.engine.send(Command::Navigate { tab: id.0, url: engine_url });
        } else {
            self.engine.send(Command::Reload(id.0));
        }
    }

    /// Toggles the technical details disclosure on a recovery tab without shifting layout.
    pub fn toggle_recovery_details(&mut self, id: TabId) {
        if let Some(rec) = self.recovery.get_mut(&id) {
            rec.details_open = !rec.details_open;
        }
    }

    /// Records a real non-private visit with a Unix epoch timestamp.
    pub(crate) fn record_visit(&mut self, url: &str, title: &str) {
        let now = session::unix_now_secs();
        self.tick = self.tick.max(now);
        session::visit(&mut self.history, url, title, now, 5000);
    }

    /// Closes the inline custom picker and discards any transient draft, releasing mouse capture
    /// if a picker drag was in flight.
    pub fn close_appearance_picker(&mut self) {
        if self.appearance.close() {
            self.engine.host(Host::PagesIgnoreMouse(false));
        }
    }

    /// Closes the appearance panel, discards any transient custom-colour draft, and re-hides the
    /// sidebar if the panel had temporarily shown it.
    pub fn close_appearance(&mut self) -> bool {
        self.close_appearance_picker();
        self.appearance_space = None;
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

    /// Opens the persistent Appearance picker targeting `sid` (active or background normal Space)
    /// without switching the active Space or active page.
    pub fn open_appearance_for(&mut self, sid: SpaceId, tx: &mut Tx) {
        if self.b.in_private() || !self.b.space(sid).is_some_and(|sp| !sp.private) {
            return;
        }
        self.hover_preview.dismiss_hard();
        self.dismiss_tab_menu_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        self.close_appearance_picker();
        self.renaming = None;
        self.folder_editor = None;
        if !self.sidebar && !self.peek.is_visible() {
            self.landed = None;
            self.sidebar = true;
            self.sidebar_anim = None;
            self.appearance_revealed_sidebar = true;
        }
        self.appearance_space = (sid != self.b.active_space).then_some(sid);
        self.appearance_open = true;
        tx.animated();
    }

    /// The tab's icon: its page's, else the last one its site had.
    pub fn icon(&self, id: TabId) -> Option<&rune::Pixels> {
        self.favicons.get(&id).or_else(|| {
            if self.host_icons.is_empty() {
                return None;
            }
            self.b.tab(id).and_then(|t| url::host(&t.url)).and_then(|h| self.host_icons.get(&h))
        })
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
        if let Some(crate::drag::UndoKind::Snapshot { expected, .. }) = self.undo.as_mut().map(|u| &mut u.kind) {
            *expected = Some(Box::new(self.b.clone()));
        }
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
                let in_private = self.b.in_private();
                if let Some(path) = self
                    .downloads
                    .iter()
                    .find(|i| i.id == *id && crate::downloads::is_visible(i, in_private))
                    .map(|i| i.path.clone())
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
                    if self.is_recovery_tab(TabId(*tab)) {
                        self.retry_recovery(TabId(*tab));
                    } else {
                        self.failed.remove(&TabId(*tab));
                        self.engine.send(Command::Reload(*tab));
                    }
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
        // An exact Space name (e.g. "Work") always keeps Web Search selected on row 0 and the
        // matching Space on row 1 rather than hijacking row 0 with a history host completion.
        if self.b.spaces.iter().any(|s| !s.private && s.name.trim().eq_ignore_ascii_case(q.text.trim())) {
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
            BarScope::Command(CommandScope::RenameSpace { space, .. }) => scope::rename_space_followups(&self.b, *space, filter),
            BarScope::Command(CommandScope::NewKeptFolder) => scope::new_folder_followups(&self.b, true, filter),
            BarScope::Command(CommandScope::NewRegularFolder) => scope::new_folder_followups(&self.b, false, filter),
            BarScope::Command(CommandScope::Appearance) => crate::appearance::scope_items(self),
            BarScope::Command(CommandScope::SplitWith) => scope::split_with_followups(&self.b, filter),
            BarScope::Command(CommandScope::NewTabInSplit) => scope::new_tab_in_split_followups(filter, &self.config.search.name, &self.config.search.url),
            BarScope::Command(CommandScope::MoveTab) => scope::move_tab_followups(&self.b, filter),
            BarScope::Command(CommandScope::DeleteSpace) => scope::delete_space_followups(&self.b, filter),
            BarScope::Command(CommandScope::ArchiveSpace { space, .. }) => scope::archive_space_followups(&self.b, *space, filter),
            BarScope::Command(CommandScope::ArchivedSpaces) => scope::archived_spaces_followups(&self.b, filter),
            BarScope::Command(CommandScope::DeleteArchivedSpace(id)) => scope::delete_archived_space_followups(&self.b, *id, filter),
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
                    title: "Extension toolbar & access".into(),
                    subtitle: "lointain://extensions".into(),
                    action_label: "Open",
                    target: FollowupTarget::Mod(format!("ext:{}", url::EXTENSIONS_URL)),
                    badge: Some("Page"),
                    group: Some("MANAGE"),
                    danger: false,
                });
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
            BarScope::Space(id) => scope::space_scope_followups(&self.b, *id, filter),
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
        if self.b.in_private() && selected.is_some_and(|it| it.kind == commands::Kind::Space) {
            return false;
        }
        let prev_sel = self.bar.sel;
        let Some((sc, saved)) = scope::enter_scope(
            self.bar.scope.as_ref(),
            selected,
            &self.bar.query.text,
            self.bar.sel,
            self.bar.sel == 0 && self.inline_completion().is_some(),
        ) else {
            return false;
        };
        if let BarScope::Space(id) = sc
            && !self.b.space(id).is_some_and(|s| !s.private)
        {
            return false;
        }
        if self.b.in_private()
            && matches!(
                sc,
                BarScope::Command(
                    CommandScope::RenameSpace { .. }
                        | CommandScope::ArchivedSpaces
                        | CommandScope::ArchiveSpace { .. }
                        | CommandScope::DeleteArchivedSpace(_)
                )
            )
        {
            return false;
        }
        self.bar.scope = Some(sc.clone());
        self.bar.saved_query = saved;
        self.bar.saved_sel = prev_sel;
        self.bar.pop_swallow_repeat = false;
        if let BarScope::Command(CommandScope::RenameSpace { space, .. }) = sc {
            let sid = space.unwrap_or(self.b.active_space);
            let cur = self.b.space(sid).filter(|s| !s.private).map(|s| s.name.clone()).unwrap_or_default();
            self.reset_bar_input(&cur, 0);
            self.bar.query.set_selection(0, cur.len());
        } else {
            self.reset_bar_input("", 0);
        }
        let followups = self.scope_items();
        self.bar.sel = scope::initial_scope_sel(&sc, &followups);
        crate::suggest::clear(self);
        true
    }

    /// Enters `BarScope::Space(id)` for a non-private Space (saving the current query and selection
    /// so Escape / Backspace returns to the exact same state).
    pub fn enter_space_scope(&mut self, id: SpaceId) -> bool {
        if self.b.in_private() || !self.b.space(id).is_some_and(|s| !s.private) {
            return false;
        }
        self.bar.saved_query = self.bar.query.text.clone();
        self.bar.saved_sel = self.bar.sel;
        self.bar.scope = Some(BarScope::Space(id));
        self.bar.pop_swallow_repeat = false;
        self.reset_bar_input("", 0);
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
        let returning_to_archived = matches!(self.bar.scope, Some(BarScope::Command(CommandScope::DeleteArchivedSpace(_))));
        let Some((next, restored, kept)) = scope::pop_scope(
            self.bar.scope.as_ref(),
            &self.bar.query.text,
            &self.bar.saved_query,
        ) else {
            return false;
        };
        self.bar.scope = next;
        self.bar.saved_query = kept;
        let restored = if returning_to_archived {
            std::mem::take(&mut self.bar.archived_filter)
        } else {
            restored
        };
        self.bar.pop_swallow_repeat = !restored.is_empty();
        self.reset_bar_input(&restored, 0);
        if self.bar.scope == Some(BarScope::SearchPicker) {
            let items = self.scope_items();
            self.bar.sel = scope::restore_picker_sel(&items, prev_target);
        } else if self.bar.scope.is_none() {
            let prev_sel = std::mem::take(&mut self.bar.saved_sel);
            let n = self.results().len();
            self.bar.sel = prev_sel.min(n.saturating_sub(1));
        }
        crate::suggest::sync(self);
        true
    }

    /// Transitions directly into a `CommandScope` without closing the command bar, clearing input
    /// and search suggestions cleanly.
    pub fn enter_command_scope(&mut self, next_cmd: CommandScope) {
        if self.b.in_private()
            && matches!(
                next_cmd,
                CommandScope::RenameSpace { .. }
                    | CommandScope::ArchivedSpaces
                    | CommandScope::ArchiveSpace { .. }
                    | CommandScope::DeleteArchivedSpace(_)
            )
        {
            return;
        }
        self.bar.scope = Some(BarScope::Command(next_cmd));
        self.bar.pop_swallow_repeat = false;
        if let CommandScope::RenameSpace { space, .. } = next_cmd {
            let sid = space.unwrap_or(self.b.active_space);
            let cur = self.b.space(sid).filter(|s| !s.private).map(|s| s.name.clone()).unwrap_or_default();
            self.reset_bar_input(&cur, 0);
            self.bar.query.set_selection(0, cur.len());
        } else {
            self.reset_bar_input("", 0);
        }
        crate::suggest::clear(self);
    }

    /// Enters the separate permanent-delete confirmation scope for an archived Space, preserving
    /// any active Archived Spaces filter text so Cancel/Escape returns to the exact filtered list.
    pub fn enter_delete_archived_scope(&mut self, id: ArchiveId) -> bool {
        if self.b.in_private() || self.b.archived_space(id).is_none() {
            return false;
        }
        self.bar.archived_filter = self.bar.query.text.clone();
        self.enter_command_scope(CommandScope::DeleteArchivedSpace(id));
        true
    }

    /// Opens the command bar directly into the Rename Space scope for `space` (used for background
    /// Spaces from the footer context menu, or when the sidebar is hidden in Focused Mode).
    pub fn open_rename_space_bar(&mut self, space: SpaceId, tx: &mut Tx) {
        if self.b.in_private() || !self.b.space(space).is_some_and(|s| !s.private) {
            return;
        }
        self.open_bar(BarMode::NewTab, tx);
        self.enter_command_scope(CommandScope::RenameSpace { space: Some(space), from_space_scope: false });
        tx.instant();
    }

    /// Opens the command bar directly into the Archive confirmation for `space` (used by sidebar
    /// Space actions and `Action::ArchiveSpace`).
    pub fn open_archive_space_confirm(&mut self, space: SpaceId, tx: &mut Tx) {
        if self.b.in_private() || !self.b.space(space).is_some_and(|s| !s.private) {
            return;
        }
        if !self.b.can_archive_normal() {
            self.notify("The last space stays: make another one first");
            return;
        }
        self.open_bar(BarMode::NewTab, tx);
        self.enter_command_scope(CommandScope::ArchiveSpace { space: Some(space), from_space_scope: false });
        tx.instant();
    }

    /// Opens the command bar directly into the searchable Archived Spaces picker.
    pub fn open_archived_spaces_picker(&mut self, tx: &mut Tx) {
        if self.b.in_private() {
            return;
        }
        self.open_bar(BarMode::NewTab, tx);
        self.enter_command_scope(CommandScope::ArchivedSpaces);
        tx.instant();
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
            FollowupTarget::ConfirmDeleteArchivedSpace(id) => {
                self.delete_archived_space(id);
                self.bar.archived_filter.clear();
                self.enter_command_scope(CommandScope::ArchivedSpaces);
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
                crate::spaces_footer::reveal_active(self);
                self.engine.send(Command::FocusUi);
                self.dirty = true;
            }
            FollowupTarget::RenameSpace { space, name } => {
                self.rename_space_to(space, &name);
            }
            FollowupTarget::CreateFolder { name, kept } => {
                let sp = self.b.active_space;
                let section = if kept { Section::Kept } else { Section::Regular };
                let snap = self.snapshot_undo("Folder saved", None);
                match self.b.create_folder(sp, &name, section, &[]) {
                    Ok(_) => {
                        self.undo = Some(snap);
                        self.notify_undo("Folder saved");
                        self.dirty = true;
                    }
                    Err(lointain_core::Refused::DuplicateFolderName) => {
                        self.notify("Choose a different folder name");
                    }
                    Err(_) => {}
                }
            }
            FollowupTarget::ConfirmDeleteSpace => self.run(Action::DeleteSpace, tx),
            FollowupTarget::ConfirmArchiveSpace(id) => self.archive_space(id),
            FollowupTarget::RestoreArchivedSpace(id) => self.restore_archived_space(id),
            FollowupTarget::ConfirmDeleteArchivedSpace(_) => {}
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
            FollowupTarget::Space(id) => {
                if self.b.space(id).is_some_and(|s| !s.private) {
                    self.switch_space(id);
                }
            }
            FollowupTarget::KeepCurrentInSpace(id) => self.keep_current_in_space(id),
            FollowupTarget::MoveActiveTabToSpace(id) => self.move_active_regular_to_space(id),
            FollowupTarget::SelectTab(id) => {
                if self.b.tab(id).is_some() && self.b.is_private(id) == self.b.in_private() {
                    self.select(id);
                }
            }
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
        self.results_with_completion().0
    }

    /// The bar's rows and, when the first row completes a visited host, that completion: what
    /// `inline_completion` would give, worked out once for both.
    pub(crate) fn results_with_completion(&self) -> (Vec<Item>, Option<commands::Completion>) {
        let q = self.bar.query.text.trim();
        let mut mods = Vec::new();
        if !q.is_empty() && self.bar.mode != BarMode::SplitWith {
            if !self.mod_commands.is_empty() {
                mods.extend(self.mod_commands.iter().cloned());
            }
            mods.extend(crate::appearance::commands(self));
            mods.extend(crate::moves::commands(self));
            if !self.extensions.is_empty() {
                mods.extend(crate::extensions::commands(self));
            }
            mods.extend(crate::settings::bar_commands(self));
            mods.push(ModCommand { id: KEYS_COMMAND.into(), title: "Keyboard shortcuts".into(), keywords: "keys.toml rebind hotkeys shortcuts keyboard bindings".into() });
        }
        let src = Sources {
            browser: &self.b,
            history: &self.history,
            mods: &mods,
            search_template: &self.config.search.url,
            search_name: &self.config.search.name,
            preview_pdfs: self.config.downloads.preview_pdfs,
        };
        if self.bar.mode == BarMode::SplitWith {
            return (self.split_candidates(&src), None);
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
                            && cmd_pos >= i
                        {
                            let cmd = items.remove(cmd_pos);
                            let dest = if i == 1
                                && items.first().is_some_and(|it| it.kind == lointain_core::commands::Kind::Search)
                                && cmd.score >= lointain_core::commands::WORD
                            {
                                0
                            } else {
                                i
                            };
                            items.insert(dest, cmd);
                            i += 1;
                        }
                    } else if let Some(cmd_pos) = items
                        .iter()
                        .position(|it| matches!(&it.target, Target::Mod(m) if crate::extensions::id_for_command(self, m) == Some(eid.as_str())))
                        && cmd_pos > i
                    {
                        let cmd = items.remove(cmd_pos);
                        let dest = if i == 1
                            && items.first().is_some_and(|it| it.kind == lointain_core::commands::Kind::Search)
                            && cmd.score >= lointain_core::commands::WORD
                        {
                            0
                        } else {
                            i
                        };
                        items.insert(dest, cmd);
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
        let active_tab_id = self.b.current().active;
        let active_tab = active_tab_id.and_then(|id| self.b.tab(id));
        let active_preserved = active_tab_id.is_some_and(|id| self.b.current().is_preserved(id));
        let active_away = active_tab.is_some_and(|t| t.is_away());
        let active_kept_loose = active_tab_id.is_some_and(|id| self.b.current().kept.contains(&id));
        items.retain(|it| match &it.target {
            Target::Action(Action::DismissToast) => active_toast.is_some(),
            Target::Action(Action::ToastAction) => active_toast.as_ref().and_then(|t| t.action.as_ref()).is_some(),
            Target::Action(Action::KeepTab) => active_tab_id.is_some() && !active_kept_loose,
            Target::Action(Action::ReleaseTab) => active_preserved,
            Target::Action(Action::ReturnToOriginal) => active_away,
            Target::Action(Action::UpdateSavedUrl) => active_away,
            // Private tabs never sleep, so the private space does not offer it.
            Target::Action(Action::SleepOthers) => !self.b.in_private(),
            _ => true,
        });
        if let Some(t) = &active_toast
            && let Some(act) = &t.action
        {
            let label = match act {
                lointain_core::toast::ToastAction::Undo => format!("Undo: {}", t.message),
                lointain_core::toast::ToastAction::RetryDownload(_) => {
                    let name = t.message.trim_start_matches("Download failed · ").trim_start_matches("Download failed — ");
                    format!("Retry: {name}")
                }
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
        // Keep equal-scoring appearance rows in panel order (Grey, Blue, Pink, Green, Sand, Lilac,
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
        let open = self.b.private_space().is_some();
        if open {
            // Ending closes every private page at once: offered only when the words ask for it,
            // never as the top hit for "priv".
            let q = self.bar.query.text.to_lowercase();
            let asks_to_end = ["end", "close", "stop", "leave", "exit", "forget"].iter().any(|w| q.split_whitespace().any(|t| t.len() >= 2 && w.starts_with(t)));
            // Inside, a longer query that matches the command ("private", "incognito") offers it
            // too, below everything else.
            let inside_match = self.b.in_private() && q.trim().chars().count() >= 5;
            items.retain(|it| it.target != Target::Action(Action::EndPrivate) || asks_to_end || inside_match);
            if inside_match && !asks_to_end && let Some(i) = items.iter().position(|it| it.target == Target::Action(Action::EndPrivate)) {
                let end = items.remove(i);
                items.push(end);
            }
        } else {
            // With no private space there is nothing to end.
            items.retain(|it| it.target != Target::Action(Action::EndPrivate));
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
        let mut completion = None;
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
                let same = |t: &str| url::display_str(t).trim_end_matches('/').eq_ignore_ascii_case(&comp.host);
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
                        Item { kind: commands::Kind::Open, title: comp.host.clone(), subtitle: "Open".into(), target: Target::Open(comp.url.clone()), score: i64::MAX, hits: vec![] }
                    }
                };
                completion = Some(comp);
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
        if self.bar.mode == BarMode::Edit {
            lointain_core::duplicate::adapt_for_edit(&self.b, &self.bar.query.text, &mut items);
        }
        (commands::group_by_kind(items, self.bar_top_hit()), completion)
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
        self.close_link_preview_quiet();
        self.peek.hide_now();
        self.hover_preview.dismiss_hard();
        self.dismiss_tab_menu_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        self.renaming = None;
        self.clear_new_space();
        self.focused_tab = None;
        self.close_appearance();
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        self.copy_hint.dismiss();
        self.return_to_appearance = false;
        self.private_info_open = false;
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
            saved_sel: 0,
            archived_filter: String::new(),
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
        self.bar.saved_sel = 0;
        self.bar.archived_filter.clear();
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
            && !self.is_native_tab(t)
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
            self.bar.saved_sel = self.bar.sel;
            self.enter_command_scope(CommandScope::SettingEdit(key));
            tx.instant();
            return;
        }
        if let Some(ref it) = item
            && let Target::Action(Action::NewKeptFolder | Action::NewRegularFolder) = it.target
        {
            self.bar.saved_query = self.bar.query.text.clone();
            self.bar.saved_sel = self.bar.sel;
            let cs = if matches!(it.target, Target::Action(Action::NewKeptFolder)) {
                CommandScope::NewKeptFolder
            } else {
                CommandScope::NewRegularFolder
            };
            self.enter_command_scope(cs);
            tx.instant();
            return;
        }
        if let Some(ref it) = item
            && let Target::Action(Action::ArchivedSpaces) = it.target
            && !self.b.in_private()
        {
            self.bar.saved_query = self.bar.query.text.clone();
            self.bar.saved_sel = self.bar.sel;
            self.enter_command_scope(CommandScope::ArchivedSpaces);
            tx.instant();
            return;
        }
        if let Some(ref it) = item
            && let Target::Action(Action::RenameSpace) = it.target
            && !self.b.in_private()
        {
            self.bar.saved_query = self.bar.query.text.clone();
            self.bar.saved_sel = self.bar.sel;
            let cur = self.b.active_space;
            self.enter_command_scope(CommandScope::RenameSpace { space: Some(cur), from_space_scope: false });
            tx.instant();
            return;
        }
        if let Some(ref it) = item
            && let Target::Action(Action::ArchiveSpace) = it.target
            && !self.b.in_private()
        {
            self.bar.saved_query = self.bar.query.text.clone();
            self.bar.saved_sel = self.bar.sel;
            let cur = self.b.active_space;
            self.enter_command_scope(CommandScope::ArchiveSpace { space: Some(cur), from_space_scope: false });
            tx.instant();
            return;
        }
        if let Some(ref it) = item
            && let Target::Space(id) = it.target
            && id == self.b.active_space
            && self.enter_space_scope(id)
        {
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
            Target::Space(id) => {
                if self.b.space(id).is_some_and(|s| !s.private) {
                    self.switch_space(id);
                }
            }
        }
    }

    /// Keeps the current space's active page in `target` (preserving the original tab in its
    /// space when keeping into another Space, promoting in-place when keeping a regular tab in the
    /// current Space, never duplicating an existing kept link, never crossing the private line, and
    /// refusing internal/non-keepable URLs or stale targets safely).
    pub fn keep_current_in_space(&mut self, target: SpaceId) {
        let Some(sp_name) = self
            .b
            .space(target)
            .filter(|s| !s.private && s.private == self.b.in_private())
            .map(|s| s.name.clone())
        else {
            return;
        };
        let Some(active_id) = self.b.current().active else { return };
        let Some((url, title)) = self.b.tab(active_id).map(|t| (t.url.clone(), t.label())) else { return };
        if !scope::is_keepable_url(&url) || self.b.has_kept_url(target, &url) {
            return;
        }
        if target == self.b.active_space && self.b.current().tab_kind(active_id) == Some(lointain_core::TabKind::Regular) {
            self.keep_tab(active_id);
            return;
        }
        let note = format!("Kept in {sp_name}");
        let snap = self.snapshot_undo(note.clone(), None);
        if self.b.add_kept_link(target, &url, &title, None, None).is_ok() {
            self.undo = Some(snap);
            self.notify_undo(note);
            self.dirty = true;
        }
    }

    /// Moves the current space's active regular tab to `target` (preserving Regular tier and
    /// offering Undo, refusing non-regular tabs, same-space, cross-private, or stale targets).
    pub fn move_active_regular_to_space(&mut self, target: SpaceId) {
        if target == self.b.active_space {
            return;
        }
        if !self.b.space(target).is_some_and(|s| !s.private && s.private == self.b.in_private()) {
            return;
        }
        let Some(tab_id) = self.b.current().active else { return };
        if self.b.current().tab_kind(tab_id) != Some(lointain_core::TabKind::Regular) {
            return;
        }
        self.drop_tab(tab_id, crate::drag::Spot::Space(target));
    }

    // ---- archived spaces --------------------------------------------------------------------

    /// Archives a normal space (current or background), closing its running Chromium pages,
    /// removing it from active navigation and stale reopen queues, and offering immediate Undo.
    pub fn archive_space(&mut self, id: SpaceId) {
        if self.b.in_private() {
            return;
        }
        let Some(name) = self.b.space(id).filter(|s| !s.private).map(|s| s.name.clone()) else {
            return;
        };
        let was_active_space = self.b.active_space == id;
        let now = session::unix_now_secs();
        let Ok((archive_id, closed, restore_index)) = self.b.archive_space(id, now) else {
            self.notify("The last space stays: make another one first");
            return;
        };
        for t in &closed {
            self.toast.clear_source(lointain_core::toast::ToastSource::Tab(t.0));
            if self.created.remove(t) {
                self.engine.send(Command::CloseTab(t.0));
            }
            self.favicons.remove(t);
            self.favicon_origin.remove(t);
            self.nav.remove(t);
            self.forget_tab(*t);
        }
        // Archived tabs stay inside the archive, never in ⇧⌘T reopen history.
        self.closed.retain(|(sp, _)| *sp != id);
        self.space_dot_rects.remove(&id);
        if self.renaming.as_ref().is_some_and(|(sid, _)| *sid == id) {
            self.renaming = None;
        }
        if was_active_space {
            self.hover_preview.dismiss_hard();
            self.dismiss_tab_menu_quiet();
            self.close_appearance();
            self.close_site_info();
            self.folder_editor = None;
            self.focused_tab = None;
            self.focused_folder = None;
            self.hovered_folder = None;
            self.interrupt_drag(crate::drag::DragInterrupt::Cancel);
            if let Some(t) = self.b.current().active {
                if self.is_settings_tab(t) {
                    let hex = self.b.current().color.clone();
                    self.settings.sync_from(&self.config, hex.as_deref());
                    self.engine.send(Command::FocusUi);
                } else if self.is_history_tab(t) {
                    self.history_ui.open_menu = None;
                    self.history_ui.context = None;
                    self.queue_history_scroll_restore();
                    self.engine.send(Command::FocusUi);
                } else {
                    self.ensure_engine_tab(t);
                    self.engine.send(Command::FocusPage(t.0));
                }
            } else {
                self.engine.send(Command::FocusUi);
            }
        }
        crate::spaces_footer::reveal_active(self);
        let note = format!("{name} archived");
        self.undo = Some(crate::drag::Undo {
            kind: crate::drag::UndoKind::ArchiveSpace { archive_id, restore_index, was_active_space },
            note: note.clone(),
            landed: None,
        });
        self.notify_undo(note);
        self.dirty = true;
    }

    /// Restores an archived space back to active browsing, switching to it with safe lazy loading
    /// (only its active web tab — and split partner when drawn — loads in Chromium) and offering
    /// immediate Undo.
    pub fn restore_archived_space(&mut self, id: ArchiveId) {
        if self.b.in_private() {
            return;
        }
        let Some(archive_index) = self.b.archived.iter().position(|a| a.id == id) else {
            return;
        };
        let name = self.b.archived[archive_index].name.clone();
        let archived_at = self.b.archived[archive_index].archived_at;
        let Ok(new_space_id) = self.b.restore_archived_space_at(id, None, true) else {
            return;
        };
        let expected_space = self.b.space(new_space_id).expect("restored space exists").clone();
        let expected_tabs: Vec<lointain_core::Tab> = expected_space
            .ordered()
            .filter_map(|tid| self.b.tab(tid).cloned())
            .collect();

        self.hover_preview.dismiss_hard();
        self.dismiss_tab_menu_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        self.close_appearance_picker();
        self.close_site_info();
        self.folder_editor = None;
        self.renaming = None;
        self.clear_new_space();
        self.focused_tab = None;
        self.focused_folder = None;
        self.hovered_folder = None;
        self.private_info_open = false;
        self.interrupt_drag(crate::drag::DragInterrupt::SwitchSpace);
        crate::spaces_footer::reveal_active(self);

        if let Some(t) = self.b.current().active {
            if self.is_settings_tab(t) {
                let hex = self.b.current().color.clone();
                self.settings.sync_from(&self.config, hex.as_deref());
                self.engine.send(Command::FocusUi);
            } else if self.is_history_tab(t) {
                self.history_ui.open_menu = None;
                self.history_ui.context = None;
                self.queue_history_scroll_restore();
                self.engine.send(Command::FocusUi);
            } else {
                self.ensure_engine_tab(t);
                self.engine.send(Command::FocusPage(t.0));
            }
        } else {
            self.engine.send(Command::FocusUi);
        }

        let note = format!("{name} restored");
        self.undo = Some(crate::drag::Undo {
            kind: crate::drag::UndoKind::RestoreArchivedSpace {
                space_id: new_space_id,
                archive_id: id,
                archive_index,
                archived_at,
                expected_space: Box::new(expected_space),
                expected_tabs,
            },
            note: note.clone(),
            landed: None,
        });
        self.notify_undo(note);
        self.dirty = true;
    }

    /// Permanently deletes an archived space without touching browsing history, invalidating any
    /// stale Undo toast/state so the deleted archive can never be resurrected.
    pub fn delete_archived_space(&mut self, id: ArchiveId) -> bool {
        if self.b.in_private() {
            return false;
        }
        if self.b.delete_archived_space(id).is_err() {
            return false;
        }
        self.undo = None;
        self.toast.clear_source(lointain_core::toast::ToastSource::MoveTab);
        self.notify_success("Archive deleted");
        self.dirty = true;
        true
    }

    // ---- tabs -------------------------------------------------------------------------------

    pub fn open_tab(&mut self, url: &str) {
        self.open_new_tab(url);
    }

    /// Opens `url` in a new tab of this space and gives it the keys; its id.
    pub fn open_new_tab(&mut self, url: &str) -> Option<TabId> {
        self.peek.hide_now();
        self.hover_preview.dismiss_hard();
        self.close_site_info();
        self.private_info_open = false;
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
        if url::is_history(url) {
            let existing = self.b.current().ordered().find(|&id| self.is_history_tab(id));
            if let Some(existing) = existing {
                self.select(existing);
                return Some(existing);
            }
            let id = self.b.new_tab(space, url::HISTORY_URL).ok()?;
            if let Some(t) = self.b.tab_mut(id) {
                t.title = "History".into();
                t.loading = false;
            }
            self.history_ui.open_menu = None;
            self.history_ui.context = None;
            self.queue_history_scroll_restore();
            self.engine.send(Command::FocusUi);
            self.dirty = true;
            return Some(id);
        }
        if url::is_extensions(url) {
            let existing = self.b.current().ordered().find(|&id| self.is_extensions_tab(id));
            if let Some(existing) = existing {
                self.select(existing);
                return Some(existing);
            }
            if let Some(u) = crate::ext_manager::active_web_url(self) {
                self.ext_manager.active_site_hint = Some(u);
            }
            let id = self.b.new_tab(space, url::EXTENSIONS_URL).ok()?;
            if let Some(t) = self.b.tab_mut(id) {
                t.title = "Extensions".into();
                t.loading = false;
            }
            self.refresh_extension_access();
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
            self.record_visit(&clean, "");
        }
        self.ensure_engine_tab(id);
        self.engine.send(Command::FocusPage(id.0));
        self.dirty = true;
        Some(id)
    }

    pub fn navigate_active(&mut self, url: &str) {
        self.link_status.clear();
        self.close_site_info();
        self.close_nav_history();
        if url::is_settings(url) {
            self.open_settings();
            return;
        }
        if url::is_history(url) {
            self.open_history();
            return;
        }
        if url::is_extensions(url) {
            self.open_extensions_page();
            return;
        }
        let clean = url::strip_pdf_navpanes(url);
        let engine_url = url::with_pdf_navpanes_hidden(&clean);
        match self.b.current().active {
            Some(id) if self.is_native_tab(id) => {
                self.hover_preview.on_tab_navigated(id);
                if let Some(t) = self.b.tab_mut(id) {
                    t.url = clean.clone();
                    t.title = String::new();
                    t.loading = true;
                }
                if !self.b.is_private(id) {
                    self.record_visit(&clean, "");
                }
                self.ensure_engine_tab(id);
                self.engine.send(Command::FocusPage(id.0));
                self.dirty = true;
            }
            Some(id) => {
                self.hover_preview.on_tab_navigated(id);
                self.failed.remove(&id);
                self.recovery.remove(&id);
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
        self.link_status.clear();
        self.tab_selection.clear();
        self.tab_selection.anchor = Some(id);
        self.close_link_preview_quiet();
        self.peek.hide_now();
        self.hover_preview.dismiss_hard();
        self.dismiss_tab_menu_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        self.renaming = None;
        self.clear_new_space();
        self.close_appearance();
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        self.copy_hint.on_private_ended();
        self.private_info_open = false;
        if !self.is_settings_tab(id) {
            self.settings.recording_key = None;
            self.settings.reset_armed = false;
        }
        if self.b.select_tab(id).is_ok() {
            if self.is_settings_tab(id) {
                let hex = self.b.current().color.clone();
                self.settings.sync_from(&self.config, hex.as_deref());
                self.engine.send(Command::FocusUi);
            } else if self.is_history_tab(id) {
                self.history_ui.open_menu = None;
                self.history_ui.context = None;
                self.queue_history_scroll_restore();
                self.engine.send(Command::FocusUi);
            } else {
                self.ensure_engine_tab(id);
                self.engine.send(Command::FocusPage(id.0));
            }
            self.dirty = true;
        }
    }

    /// Closes `id`'s running page (`Cmd+W`, direct `×` / `−`):
    /// - Regular tabs are removed completely and pushed onto `self.closed` for `⇧⌘T`.
    /// - Pinned and kept tabs close their running CEF page, reset to original URL/title, and
    ///   remain in the sidebar as muted links (with Undo toast).
    pub fn close(&mut self, id: TabId) {
        if self.link_preview.as_ref().is_some_and(|p| p.source_tab == Some(id)) {
            self.close_link_preview_quiet();
        }
        let was_private = self.b.is_private(id);
        let was_settings = self.is_settings_tab(id);
        let was_native = self.is_native_tab(id);
        let is_preserved = self.b.tab(id).and_then(|t| self.b.space(t.space)).is_some_and(|s| s.is_preserved(id));
        let capture = crate::confirm::capture_single_close(self, id);
        let url_for_reopen = if !is_preserved {
            self.b.tab(id).map(|t| (t.space, t.url.clone()))
        } else {
            None
        };
        match self.b.close_page(id) {
            Ok(CloseOutcome::Removed) => {
                if let Some(entry) = url_for_reopen {
                    self.closed.push(entry);
                }
                self.toast.clear_source(lointain_core::toast::ToastSource::Tab(id.0));
                self.interrupt_drag(crate::drag::DragInterrupt::TabClosed(id));
                if !was_native {
                    self.engine.send(Command::CloseTab(id.0));
                } else if was_settings {
                    self.settings.recording_key = None;
                    self.settings.reset_armed = false;
                    self.settings.feedback = None;
                }
                self.created.remove(&id);
                self.favicons.remove(&id);
                self.favicon_origin.remove(&id);
                self.nav.remove(&id);
                self.forget_tab(id);
                self.prune_tab_selection();
                // The last private page closed (and no kept/pinned links left): end private session.
                if was_private && !was_native && self.b.private_space().and_then(|p| self.b.space(p)).is_some_and(|p| p.is_empty()) {
                    self.end_private();
                    return;
                }
                if let Some(cap) = capture {
                    let (undo, note) = crate::confirm::single_close_undo(cap, false);
                    self.undo = Some(undo);
                    self.notify_undo(note);
                }
                self.sync_focus_after_close(was_native);
                self.dirty = true;
            }
            Ok(CloseOutcome::KeptClosed) => {
                self.toast.clear_source(lointain_core::toast::ToastSource::Tab(id.0));
                self.interrupt_drag(crate::drag::DragInterrupt::TabClosed(id));
                if !was_native && (self.created.remove(&id) || !self.engine_live) {
                    self.engine.send(Command::CloseTab(id.0));
                }
                self.nav.remove(&id);
                self.forget_tab(id);
                if let Some(cap) = capture {
                    let (undo, note) = crate::confirm::single_close_undo(cap, true);
                    self.undo = Some(undo);
                    self.notify_undo(note);
                }
                self.sync_focus_after_close(was_native);
                self.dirty = true;
            }
            Err(_) => {}
        }
    }

    /// Explicitly removes any tab (regular, kept, or pinned — open or closed) from its Space,
    /// closing its CEF page if open and offering Undo.
    pub fn remove_tab(&mut self, id: TabId) {
        let was_private = self.b.is_private(id);
        let was_native = self.is_native_tab(id);
        let was_open = self.b.tab(id).is_some_and(|t| t.open);
        let snap = self.snapshot_undo("Removed from Space", Some(id));
        if self.b.close_tab(id).is_ok() {
            self.toast.clear_source(lointain_core::toast::ToastSource::Tab(id.0));
            self.interrupt_drag(crate::drag::DragInterrupt::TabClosed(id));
            if !was_native && (self.created.remove(&id) || (was_open && !self.engine_live)) {
                self.engine.send(Command::CloseTab(id.0));
            }
            self.favicons.remove(&id);
            self.favicon_origin.remove(&id);
            self.nav.remove(&id);
            self.forget_tab(id);
            self.prune_tab_selection();
            if was_private && !was_native && self.b.private_space().and_then(|p| self.b.space(p)).is_some_and(|p| p.is_empty()) {
                self.end_private();
                return;
            }
            self.undo = Some(snap);
            self.notify_undo("Removed from Space");
            self.sync_focus_after_close(was_native);
            self.dirty = true;
        }
    }

    pub(crate) fn sync_focus_after_close(&mut self, was_native: bool) {
        if let Some(next) = self.b.current().active {
            if self.is_native_tab(next) {
                if self.is_history_tab(next) {
                    self.queue_history_scroll_restore();
                }
                self.engine.send(Command::FocusUi);
            } else {
                self.ensure_engine_tab(next);
                if was_native {
                    self.engine.send(Command::FocusPage(next.0));
                }
            }
        }
    }

    // ---- markers: kept links & folders ------------------------------------------------------

    /// Explicitly keeps `id` as a preserved link in its space (with Undo toast).
    pub fn keep_tab(&mut self, id: TabId) {
        let Some(sp_id) = self.b.tab(id).map(|t| t.space) else { return };
        let sp_name = self.b.space(sp_id).map(|s| s.name.clone()).unwrap_or_default();
        let note = format!("Kept in {sp_name}");
        let snap = self.snapshot_undo(note.clone(), Some(id));
        if self.b.keep_tab(id).is_ok() {
            self.undo = Some(snap);
            self.notify_undo(note);
            self.landed = Some(id);
            self.dirty = true;
        }
    }

    /// Releases a pinned or kept tab back to regular tabs (opening it if closed, with Undo toast).
    pub fn release_tab(&mut self, id: TabId) {
        let snap = self.snapshot_undo("Moved to regular tabs", Some(id));
        if self.b.release_tab(id).is_ok() {
            self.undo = Some(snap);
            self.notify_undo("Moved to regular tabs");
            self.landed = Some(id);
            self.dirty = true;
        }
    }

    /// Returns a navigated-away kept or pinned tab back to its saved original URL.
    pub fn return_to_original(&mut self, id: TabId) {
        let Ok(orig) = self.b.return_to_original(id) else { return };
        self.hover_preview.on_tab_navigated(id);
        self.failed.remove(&id);
        self.recovery.remove(&id);
        self.close_site_info();
        if self.created.contains(&id) {
            let engine_url = url::with_pdf_navpanes_hidden(&orig);
            self.engine.send(Command::Navigate { tab: id.0, url: engine_url });
            if let Some(t) = self.b.tab_mut(id) {
                t.loading = true;
            }
        }
        self.dirty = true;
    }

    /// Updates a navigated-away kept or pinned tab's saved URL/title to its current page (with Undo).
    pub fn update_saved_url(&mut self, id: TabId) {
        let snap = self.snapshot_undo("Saved URL updated", None);
        if self.b.update_saved_url(id).is_ok() {
            self.undo = Some(snap);
            self.notify_undo("Saved URL updated");
            self.dirty = true;
        }
    }

    /// Moves `id` into folder `fid` (inheriting the folder's kept/regular section, with Undo).
    pub fn place_tab_in_folder(&mut self, id: TabId, fid: FolderId) {
        let cur_id = self.b.active_space;
        let Some(end) = self.b.current().folder(fid).map(|f| f.tabs.len()) else { return };
        let in_same = self.b.current().folder(fid).is_some_and(|f| f.tabs.contains(&id));
        if in_same {
            return;
        }
        let snap = self.snapshot_undo("Moved to folder", Some(id));
        if self.b.place_tab_at(id, cur_id, Placement::Folder(fid), end).is_ok() {
            self.undo = Some(snap);
            self.notify_undo("Moved to folder");
            self.landed = Some(id);
            self.dirty = true;
        }
    }

    /// Opens the inline folder create or rename editor in the sidebar and focuses its text input.
    pub fn start_folder_editor(&mut self, folder: Option<FolderId>, section: Section, initial_tabs: Vec<TabId>, tx: &mut Tx) {
        self.hover_preview.dismiss_hard();
        self.dismiss_tab_menu_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        self.renaming = None;
        self.clear_new_space();
        self.close_appearance();
        self.close_site_info();
        if !self.sidebar && !self.peek.is_visible() {
            self.sidebar = true;
            self.sidebar_anim = None;
        }
        let initial_text = folder
            .and_then(|fid| self.b.current().folder(fid))
            .map(|f| f.name.clone())
            .unwrap_or_default();
        let mut input = TextEdit::new(&initial_text);
        input.set_selection(0, initial_text.len());
        input.focused = true;
        self.folder_editor = Some(FolderEditor {
            folder,
            section,
            initial_tabs,
            input,
            error: None,
        });
        tx.focus_when_shown("folder-editor-input", false);
        tx.animated();
    }

    /// Commits the inline sidebar folder editor. Returns `true` on success, `false` on validation error.
    pub fn commit_folder_editor(&mut self, tx: &mut Tx) -> bool {
        let Some(ed) = self.folder_editor.clone() else { return false };
        let name = ed.input.text.trim();
        if name.is_empty() {
            if let Some(cur) = &mut self.folder_editor {
                cur.error = Some("Enter a folder name.".into());
            }
            tx.focus("folder-editor-input", false);
            return false;
        }
        let sp = self.b.active_space;
        let is_private = self.b.current().private;
        let origins: Vec<crate::drag::MovedTabOrigin> = if ed.folder.is_none() && !ed.initial_tabs.is_empty() {
            let cur = self.b.current();
            ed.initial_tabs
                .iter()
                .filter_map(|&tid| {
                    let (placement, index) = cur.placement_of(tid)?;
                    let fallback_section = if cur.is_preserved(tid) { Section::Kept } else { Section::Regular };
                    Some(crate::drag::MovedTabOrigin { tab: tid, placement, index, fallback_section })
                })
                .collect()
        } else {
            Vec::new()
        };
        let initial_set: HashSet<TabId> = ed.initial_tabs.iter().copied().collect();
        let splits: Vec<lointain_core::Split> = if ed.folder.is_none() && !ed.initial_tabs.is_empty() {
            self.b
                .current()
                .splits
                .iter()
                .copied()
                .filter(|s| initial_set.contains(&s.a) || initial_set.contains(&s.b))
                .collect()
        } else {
            Vec::new()
        };
        let snap = self.snapshot_undo("Folder saved", None);
        let res = match ed.folder {
            Some(fid) => self.b.rename_folder(sp, fid, name).map(|_| fid),
            None => {
                let res = self.b.create_folder(sp, name, ed.section, &ed.initial_tabs);
                if res.is_ok() {
                    for &tid in &ed.initial_tabs {
                        let _ = self.b.unsplit(tid);
                    }
                }
                res
            }
        };
        match res {
            Ok(fid) => {
                self.folder_editor = None;
                self.clear_tab_selection();
                if ed.folder.is_none() && !origins.is_empty() {
                    self.undo = Some(crate::drag::Undo {
                        kind: crate::drag::UndoKind::BulkCreateFolder {
                            space: sp,
                            folder: fid,
                            private: is_private,
                            origins,
                            splits,
                        },
                        note: "Folder saved".into(),
                        landed: None,
                    });
                } else {
                    self.undo = Some(snap);
                }
                self.notify_undo("Folder saved");
                self.dirty = true;
                tx.scroll_into_view(format!("folder-{}", fid.0));
                tx.animated();
                true
            }
            Err(lointain_core::Refused::DuplicateFolderName) => {
                if let Some(cur) = &mut self.folder_editor {
                    cur.error = Some("Choose a different folder name.".into());
                }
                tx.focus("folder-editor-input", false);
                tx.animated();
                false
            }
            Err(_) => {
                self.folder_editor = None;
                tx.animated();
                false
            }
        }
    }

    pub fn cancel_folder_editor(&mut self) {
        self.folder_editor = None;
    }

    /// Starts inline Space rename in the sidebar header for the current normal Space, preselecting
    /// its existing name and focusing the input.
    pub fn start_space_rename(&mut self, sid: SpaceId, tx: &mut Tx) {
        if self.b.in_private() || sid != self.b.active_space {
            return;
        }
        let Some(sp) = self.b.space(sid).filter(|s| !s.private) else {
            return;
        };
        let current_name = sp.name.clone();
        self.hover_preview.dismiss_hard();
        self.dismiss_tab_menu_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        self.close_appearance();
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        self.folder_editor = None;
        self.clear_new_space();
        if !self.sidebar && !self.peek.is_visible() {
            self.sidebar = true;
            self.sidebar_anim = None;
        }
        let mut edit = TextEdit::new(&current_name);
        edit.set_selection(0, current_name.len());
        edit.focused = true;
        self.renaming = Some((sid, edit));
        self.renaming_focused = false;
        self.engine.send(Command::FocusUi);
        tx.focus_when_shown("space-rename-input", false);
        tx.animated();
    }

    /// Renames a normal Space by id with targeted Undo (preserving identity, order, active page,
    /// colours, tabs, folders, and unrelated edits). Returns `true` when valid (including no-op
    /// when unchanged), `false` if refused (empty, missing, or private).
    pub fn rename_space_to(&mut self, sid: SpaceId, raw_name: &str) -> bool {
        if self.b.in_private() {
            return false;
        }
        let Some(prev_name) = self.b.space(sid).filter(|s| !s.private).map(|s| s.name.clone()) else {
            return false;
        };
        let Ok(clean) = lointain_core::Browser::normalize_space_name(raw_name) else {
            return false;
        };
        if clean == prev_name {
            return true;
        }
        if self.b.rename_space(sid, &clean).is_err() {
            return false;
        }
        self.undo = Some(crate::drag::Undo {
            kind: crate::drag::UndoKind::RenameSpace {
                space: sid,
                prev_name,
                expected_name: clean,
            },
            note: "Space renamed".into(),
            landed: None,
        });
        self.notify_undo("Space renamed");
        self.dirty = true;
        true
    }

    /// Commits an active inline Space rename (Enter or compact check button). Refuses empty names
    /// while keeping edit mode open so the user can type a valid name or press Escape.
    pub fn commit_space_rename(&mut self, tx: &mut Tx) -> bool {
        let Some((sid, edit)) = self.renaming.as_ref() else { return false };
        let sid = *sid;
        if self.b.in_private() || self.b.active_space != sid || !self.b.space(sid).is_some_and(|s| !s.private) {
            self.renaming = None;
            tx.animated();
            return false;
        }
        if edit.text.trim().is_empty() {
            tx.focus("space-rename-input", false);
            tx.animated();
            return false;
        }
        let raw = edit.text.clone();
        self.renaming = None;
        self.renaming_focused = false;
        let ok = self.rename_space_to(sid, &raw);
        tx.focus("space-name", false);
        tx.animated();
        ok
    }

    /// Commits an active inline Space rename on outside click / focus loss when the trimmed name is
    /// valid, or cleanly cancels edit mode without changing the Space name if empty or stale.
    pub fn commit_space_rename_from_blur(&mut self, tx: &mut Tx) {
        self.renaming_focused = false;
        let Some((sid, edit)) = self.renaming.take() else { return };
        if !self.b.in_private()
            && self.b.active_space == sid
            && self.b.space(sid).is_some_and(|s| !s.private)
            && !edit.text.trim().is_empty()
        {
            self.rename_space_to(sid, &edit.text);
        }
        tx.animated();
    }

    /// Cancels an active inline Space rename without modifying the Space name.
    pub fn cancel_space_rename(&mut self, tx: &mut Tx) {
        self.renaming_focused = false;
        if self.renaming.take().is_some() {
            tx.focus("space-name", false);
            tx.animated();
        }
    }

    /// Quietly clears any active inline New Space editor without creating a Space.
    pub(crate) fn clear_new_space(&mut self) -> bool {
        self.creating_space_empty_tried = false;
        self.creating_space.take().is_some()
    }

    /// Starts inline New Space creation in the sidebar header (opened by footer `+`).
    /// Creates no Space until committed so Escape or blur leaves zero phantom Spaces.
    pub fn start_new_space(&mut self, tx: &mut Tx) {
        self.hover_preview.dismiss_hard();
        self.dismiss_tab_menu_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        self.close_appearance();
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        self.folder_editor = None;
        self.renaming = None;
        self.renaming_focused = false;
        if !self.sidebar && !self.peek.is_visible() {
            self.sidebar = true;
            self.sidebar_anim = None;
        }
        let mut edit = TextEdit::new("");
        edit.focused = true;
        self.creating_space = Some(edit);
        self.creating_space_empty_tried = false;
        self.engine.send(Command::FocusUi);
        tx.focus_when_shown("space-create-input", false);
        tx.animated();
    }

    /// Commits an active inline New Space creation (Enter or compact check button) using the
    /// next automatic palette colour. Refuses empty names while keeping the editor open so no
    /// phantom Space is ever created.
    pub fn commit_new_space(&mut self, tx: &mut Tx) -> bool {
        let Some(edit) = self.creating_space.as_ref() else { return false };
        let Ok(clean) = lointain_core::Browser::normalize_space_name(&edit.text) else {
            self.creating_space_empty_tried = true;
            tx.focus("space-create-input", false);
            tx.animated();
            return false;
        };
        self.clear_new_space();
        self.link_status.clear();
        self.close_link_preview_quiet();
        self.hover_preview.dismiss_hard();
        self.dismiss_tab_menu_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        self.close_appearance_picker();
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        self.tab_selection.reset_all();
        self.private_info_open = false;
        self.end_armed = None;
        self.b.new_space(&clean);
        crate::spaces_footer::reveal_active(self);
        self.dirty = true;
        tx.focus("space-name", false);
        tx.animated();
        true
    }

    /// Cancels an active inline New Space creation without creating any Space.
    pub fn cancel_new_space(&mut self, tx: &mut Tx) {
        if self.clear_new_space() {
            tx.focus("new-space-button", false);
            tx.animated();
        }
    }

    pub fn toggle_folder(&mut self, fid: FolderId) {
        let sp = self.b.active_space;
        if self.b.toggle_folder(sp, fid).is_ok() {
            self.prune_tab_selection();
            self.dirty = true;
        }
    }

    /// Double-clicking a folder header starts inline rename. Because Rune runs `on_press` on both
    /// clicks of a double-click, the two toggles (`open -> !open -> open`) have already restored
    /// the folder's original open/collapsed state.
    pub fn double_click_rename_folder(&mut self, fid: FolderId, tx: &mut Tx) {
        let section = self.b.current().folder(fid).map(|f| f.section).unwrap_or(Section::Kept);
        self.start_folder_editor(Some(fid), section, vec![], tx);
    }

    pub fn convert_folder(&mut self, fid: FolderId, target: Section) {
        let sp = self.b.active_space;
        let note = if target == Section::Kept { "Folder preserved" } else { "Moved to regular tabs" };
        let snap = self.snapshot_undo(note, None);
        if self.b.convert_folder(sp, fid, target).is_ok() {
            self.undo = Some(snap);
            self.notify_undo(note);
            self.dirty = true;
        }
    }

    pub fn move_folder_to_space(&mut self, fid: FolderId, dst: SpaceId) {
        let Some(dst_name) = self.b.space(dst).map(|s| s.name.clone()) else { return };
        let note = format!("Moved to {dst_name}");
        let snap = self.snapshot_undo(note.clone(), None);
        let had_page = self.b.current().active.is_some();
        if self.b.move_folder_to_space(fid, dst).is_ok() {
            self.undo = Some(snap);
            self.notify_undo(note);
            self.dirty = true;
            self.keys_to_page(had_page);
        }
    }

    pub fn dissolve_folder(&mut self, fid: FolderId) {
        let sp = self.b.active_space;
        let snap = self.snapshot_undo("Folder removed · Contents kept", None);
        if self.b.dissolve_folder(sp, fid).is_ok() {
            self.undo = Some(snap);
            self.notify_undo("Folder removed · Contents kept");
            self.dirty = true;
        }
    }

    pub fn open_all_in_folder(&mut self, fid: FolderId) {
        let sp = self.b.active_space;
        let snap = self.snapshot_undo("Folder opened", None);
        if let Ok(members) = self.b.open_all_in_folder(sp, fid)
            && !members.is_empty()
        {
            for id in members {
                if !self.is_native_tab(id) {
                    self.ensure_engine_tab(id);
                }
            }
            self.undo = Some(snap);
            self.notify_undo("Folder opened");
            if let Some(active) = self.b.current().active {
                if self.is_native_tab(active) {
                    self.engine.send(Command::FocusUi);
                } else {
                    self.ensure_engine_tab(active);
                    self.engine.send(Command::FocusPage(active.0));
                }
            }
            self.dirty = true;
        }
    }

    pub fn close_all_keeping_links(&mut self, fid: FolderId) {
        let sp = self.b.active_space;
        let snap = self.snapshot_undo("Tabs closed · Links kept", None);
        if let Ok(closed) = self.b.close_all_keeping_links(sp, fid)
            && !closed.is_empty()
        {
            for id in closed {
                self.toast.clear_source(lointain_core::toast::ToastSource::Tab(id.0));
                if !self.is_native_tab(id) && (self.created.remove(&id) || !self.engine_live) {
                    self.engine.send(Command::CloseTab(id.0));
                }
                self.favicons.remove(&id);
                self.favicon_origin.remove(&id);
                self.nav.remove(&id);
                self.forget_tab(id);
            }
            self.undo = Some(snap);
            self.notify_undo("Tabs closed · Links kept");
            self.sync_focus_after_close(false);
            self.dirty = true;
        }
    }

    pub fn close_all_regular_in_folder(&mut self, fid: FolderId) {
        let sp = self.b.active_space;
        let was_private = self.b.in_private();
        let snap = self.snapshot_undo("Tabs closed", None);
        if let Ok(removed) = self.b.close_all_regular_in_folder(sp, fid)
            && !removed.is_empty()
        {
            for id in removed {
                self.toast.clear_source(lointain_core::toast::ToastSource::Tab(id.0));
                if !self.is_native_tab(id) && (self.created.remove(&id) || !self.engine_live) {
                    self.engine.send(Command::CloseTab(id.0));
                }
                self.favicons.remove(&id);
                self.favicon_origin.remove(&id);
                self.nav.remove(&id);
                self.forget_tab(id);
            }
            if was_private && self.b.private_space().and_then(|p| self.b.space(p)).is_some_and(|p| p.is_empty()) {
                self.end_private();
                return;
            }
            self.undo = Some(snap);
            self.notify_undo("Tabs closed");
            self.sync_focus_after_close(false);
            self.dirty = true;
        }
    }

    /// Drops what the app kept about a tab that is gone (the lock, a failed load, a typed address).
    pub(crate) fn forget_tab(&mut self, id: TabId) {
        self.secure.remove(&id);
        self.failed.remove(&id);
        self.recovery.remove(&id);
        self.pending.remove(&id);
        if self.hovered == Some(id) {
            self.hovered = None;
        }
        if self.focused_tab == Some(id) {
            self.focused_tab = None;
        }
        if self.tab_menu.as_ref().is_some_and(|m| m.targets_tab(id)) {
            self.dismiss_tab_menu_quiet();
        }
        if self.site_info.as_ref().is_some_and(|i| i.tab == id) {
            self.close_site_info();
        }
        self.zoom.remove(&id);
        if self.zoom_popover.as_ref().is_some_and(|p| p.tab == id) {
            self.close_zoom_popover();
        }
        self.nav_history.forget_tab(id);
        self.sync_nav_history_host();
        self.hover_preview.on_tab_closed(id);
        self.sleep.forget(id);
        self.audio.forget_tab(id);
    }

    // ---- private browsing ------------------------------------------------------------------

    /// Goes to the private session (⇧⌘N), opening one when none is open: a space whose pages
    /// have their own cookie jar and leave nothing behind.
    /// ⇧⌘N again, from inside, goes back to the space it was opened from (the session stays).
    pub fn open_private(&mut self) {
        self.link_status.clear();
        self.hover_preview.dismiss_hard();
        self.dismiss_tab_menu_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        self.renaming = None;
        self.clear_new_space();
        self.focused_tab = None;
        self.focused_folder = None;
        self.hovered_folder = None;
        self.folder_editor = None;
        self.renaming = None;
        self.clear_new_space();
        self.drag_folder_hover = None;
        self.tab_selection.reset_all();
        self.undo = None;
        self.dismiss_confirm_quiet();
        self.close_appearance_picker();
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        self.copy_hint.on_private_ended();
        self.private_info_open = false;
        self.settings.recording_key = None;
        self.settings.pending_conflict = None;
        self.settings.reset_armed = false;
        if self.b.in_private() && self.b.current().is_empty() {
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
        crate::spaces_footer::reveal_active(self);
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
        self.close_appearance_picker();
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        self.copy_hint.on_private_ended();
        self.private_info_open = false;
        let (_, new) = self.b.open_private("Private");
        crate::spaces_footer::reveal_active(self);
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
        self.link_status.clear();
        self.nav_history.clear_private_icons();
        self.close_nav_history();
        if self.link_preview.as_ref().is_some_and(|p| p.private) {
            self.close_link_preview_quiet();
        }
        self.peek.hide_now();
        self.dismiss_tab_menu_quiet();
        self.focused_tab = None;
        self.focused_folder = None;
        self.hovered_folder = None;
        self.folder_editor = None;
        self.renaming = None;
        self.clear_new_space();
        self.drag_folder_hover = None;
        self.tab_selection.reset_all();
        self.undo = None;
        self.dismiss_confirm_quiet();
        self.close_appearance_picker();
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        self.copy_hint.on_private_ended();
        self.private_info_open = false;
        self.settings.recording_key = None;
        self.settings.pending_conflict = None;
        self.settings.reset_armed = false;
        let Some(pid) = self.b.private_space() else { return };
        let Ok(closed) = self.b.end_private() else { return };
        crate::spaces_footer::reveal_active(self);
        self.hover_preview.on_private_ended(&closed);
        self.audio.on_private_ended(&closed);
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
        self.bar.saved_sel = 0;
        self.bar.archived_filter.clear();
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
        self.download_confirmed.retain(|id, _| self.downloads.iter().any(|i| i.id == *id));
        self.download_pending.retain(|id, _| self.downloads.iter().any(|i| i.id == *id));
        self.downloads_drawer.reset_transient();
        self.toast.clear_private();
        let ended = lointain_core::toast::Toast::success(match n {
            0 => "Private browsing ended".to_string(),
            1 => "Private browsing ended · 1 page closed".to_string(),
            _ => format!("Private browsing ended · {n} pages closed"),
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
                crate::spaces_footer::reveal_active(self);
            }
            self.open_tab(&url);
        }
    }

    /// Creates the Chromium window for a tab the first time it is shown: restored sessions
    /// load lazily, like a browser that saves memory. Native internal tabs (`lointain://settings`,
    /// `lointain://history`) never create a Chromium window.
    pub fn ensure_engine_tab(&mut self, id: TabId) {
        if !self.engine_live || self.created.contains(&id) || self.is_native_tab(id) {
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
            // A sleeping tab wakes here; a page made out of view starts counting toward sleep.
            self.sleep.woke(id);
            // Re-apply per-tab or site mute immediately on tab creation/wake (sends nothing for unmuted tabs).
            self.sync_tab_audio_mute(id);
        }
    }

    /// Tabs in the current space in the sidebar's order: what ⌘1–9 and ⌃Tab walk. An open
    /// extension page is a row like any other tab (its dock button shows it too), so the numbers
    /// never shift when the dock scrolls.
    pub fn visible_ordered(&self) -> Vec<TabId> {
        self.b.current().ordered().collect()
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
        self.link_status.clear();
        self.close_link_preview_quiet();
        self.hover_preview.dismiss_hard();
        self.dismiss_tab_menu_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        self.renaming = None;
        self.clear_new_space();
        self.focused_tab = None;
        self.focused_folder = None;
        self.hovered_folder = None;
        self.folder_editor = None;
        self.renaming = None;
        self.clear_new_space();
        self.drag_folder_hover = None;
        self.tab_selection.reset_all();
        if self.b.in_private() || self.b.space(id).is_some_and(|s| s.private) {
            self.undo = None;
        }
        self.close_appearance_picker();
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        self.copy_hint.on_private_ended();
        self.private_info_open = false;
        self.settings.recording_key = None;
        self.settings.pending_conflict = None;
        self.settings.reset_armed = false;
        if self.b.switch_space(id).is_ok() {
            crate::spaces_footer::reveal_active(self);
            self.interrupt_drag(crate::drag::DragInterrupt::SwitchSpace);
            self.landed = None;
            // The keys go with the space: to its page, or to the browser when it has none
            // (they stayed with the last space's page, so typing went nowhere you could see).
            if let Some(t) = self.b.current().active {
                if self.is_settings_tab(t) {
                    let hex = self.b.current().color.clone();
                    self.settings.sync_from(&self.config, hex.as_deref());
                    self.engine.send(Command::FocusUi);
                } else if self.is_history_tab(t) {
                    self.history_ui.open_menu = None;
                    self.history_ui.context = None;
                    self.queue_history_scroll_restore();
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
                self.close_appearance_picker();
                let n = self.b.spaces.iter().filter(|s| !s.private).count() + 1;
                self.b.new_space(&format!("Space {n}"));
                crate::spaces_footer::reveal_active(self);
                self.dirty = true;
            }
            Action::RenameSpace => {
                if !self.b.in_private() {
                    let cur = self.b.active_space;
                    if self.sidebar || self.peek.is_visible() {
                        self.start_space_rename(cur, tx);
                    } else {
                        self.open_rename_space_bar(cur, tx);
                    }
                }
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
                self.close_appearance_picker();
                self.close_site_info();
                let id = self.b.active_space;
                let name = self.b.current().name.clone();
                // Its pages go on the reopen list, so ⇧⌘T brings them back one by one.
                let urls: Vec<String> = self.b.current().ordered().filter_map(|t| self.b.tab(t)).map(|t| t.url.clone()).collect();
                match self.b.close_space(id) {
                    Ok(closed) => {
                        crate::spaces_footer::reveal_active(self);
                        self.hover_preview.dismiss_hard();
                        for &t in &closed {
                            self.hover_preview.on_tab_closed(t);
                        }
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
            Action::ArchiveSpace => {
                if !self.b.in_private() {
                    let cur = self.b.active_space;
                    self.open_archive_space_confirm(cur, tx);
                }
            }
            Action::ArchivedSpaces => {
                if !self.b.in_private() {
                    self.open_archived_spaces_picker(tx);
                }
            }
            Action::NextSpace => self.cycle_space(1),
            Action::PrevSpace => self.cycle_space(-1),
            Action::ToggleSidebar => {
                self.landed = None;
                let was_peeking = !self.sidebar && self.peek.is_visible();
                self.peek.hide_now();
                self.close_nav_history();
                self.nav_history.suppress_until_leave = true;
                self.sidebar = if was_peeking { true } else { !self.sidebar };
                if !self.sidebar {
                    self.hover_preview.dismiss_hard();
                    self.interrupt_drag(crate::drag::DragInterrupt::Cancel);
                    self.appearance_open = false;
                    self.appearance_space = None;
                    self.close_appearance_picker();
                    self.close_site_info();
                    self.renaming = None;
                    self.clear_new_space();
                }
                self.sidebar_anim = None;
                self.appearance_revealed_sidebar = false;
            }
            Action::Appearance => {
                self.hover_preview.dismiss_hard();
                self.close_site_info();
                self.close_nav_history();
                if !self.sidebar && !self.peek.is_visible() {
                    self.landed = None;
                    self.sidebar = true;
                    self.sidebar_anim = None;
                    self.appearance_space = None;
                    self.appearance_open = true;
                    self.appearance_revealed_sidebar = true;
                } else if self.appearance_open {
                    self.close_appearance();
                } else {
                    self.appearance_space = None;
                    self.appearance_open = true;
                }
            }
            Action::Settings => {
                self.close_appearance();
                self.close_site_info();
                if self.bar.open && self.bar.mode == BarMode::Find {
                    crate::find::close(self, tx);
                }
                self.open_settings();
                if self.settings_active() {
                    tx.focus_when_shown("settings-search", false);
                }
            }
            Action::Welcome => {
                self.close_appearance();
                self.close_site_info();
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
            Action::KeepTab => {
                if let Some(t) = active {
                    self.keep_tab(t);
                }
            }
            Action::ReleaseTab => {
                if let Some(t) = active {
                    self.release_tab(t);
                }
            }
            Action::ReturnToOriginal => {
                if let Some(t) = active {
                    self.return_to_original(t);
                }
            }
            Action::UpdateSavedUrl => {
                if let Some(t) = active {
                    self.update_saved_url(t);
                }
            }
            Action::NewKeptFolder => {
                self.start_folder_editor(None, Section::Kept, vec![], tx);
            }
            Action::NewRegularFolder => {
                self.start_folder_editor(None, Section::Regular, vec![], tx);
            }
            Action::MoveTabUp | Action::MoveTabDown => {
                if let Some(t) = active
                    && self.b.nudge_tab(t, if a == Action::MoveTabUp { -1 } else { 1 }).is_ok()
                {
                    self.dirty = true;
                }
            }
            Action::Reload => {
                self.close_nav_history();
                if let Some(t) = active.filter(|t| !self.is_native_tab(*t)) {
                    if self.is_recovery_tab(t) {
                        self.retry_recovery(t);
                    } else {
                        self.hover_preview.on_tab_navigated(t);
                        self.engine.send(Command::Reload(t.0));
                    }
                }
            }
            Action::Back => {
                if let Some(t) = active.filter(|t| !self.is_native_tab(*t)) {
                    self.hover_preview.on_tab_navigated(t);
                    self.close_site_info();
                    self.close_nav_history();
                    self.engine.send(Command::Back(t.0));
                }
            }
            Action::Forward => {
                if let Some(t) = active.filter(|t| !self.is_native_tab(*t)) {
                    self.hover_preview.on_tab_navigated(t);
                    self.close_site_info();
                    self.close_nav_history();
                    self.engine.send(Command::Forward(t.0));
                }
            }
            Action::CopyUrl => self.copy_active_url(false, tx),
            Action::OpenConfig => {
                let _ = std::process::Command::new("open").arg(&self.dir).spawn();
                self.notify_success("Opened the config folder. Edits apply as you save.");
            }
            Action::LoadExtension => {
                self.open_tab("chrome://extensions");
                self.notify("Turn on Developer mode, then Load unpacked");
            }
            Action::Extensions => self.open_tab("chrome://extensions"),
            Action::History => {
                self.close_appearance();
                self.close_site_info();
                if self.bar.open && self.bar.mode == BarMode::Find {
                    crate::find::close(self, tx);
                }
                self.open_history();
                if self.history_active() {
                    tx.focus_when_shown(crate::history::SEARCH_KEY, false);
                }
            }
            Action::Downloads => self.open_downloads_drawer(tx),
            Action::ChromiumSettings => self.open_tab("chrome://settings"),
            Action::ZoomIn | Action::ZoomOut | Action::ZoomReset => {
                let dir = match a {
                    Action::ZoomIn => 1,
                    Action::ZoomOut => -1,
                    _ => 0,
                };
                self.step_zoom(dir, false, tx);
            }
            Action::Print => {
                if let Some(id) = self.b.current().active.filter(|t| !self.is_native_tab(*t)) {
                    self.engine.send(Command::Print(id.0));
                }
            }
            Action::DevTools => {
                if let Some(id) = self.b.current().active.filter(|t| !self.is_native_tab(*t)) {
                    self.engine.send(Command::DevTools(id.0));
                }
            }
            Action::SplitWith => self.open_split_bar(tx),
            Action::NewTabInSplit => self.open_bar(BarMode::NewSplit, tx),
            Action::FlipSplit => self.flip_split(),
            Action::SwapSplit => self.swap_split(),
            Action::Unsplit => self.end_split(),
            Action::SleepOthers => {
                // Private tabs never sleep: the private space is short-lived as it is.
                if !self.b.in_private() {
                    match self.sleep_others(tx.clock()) {
                        0 => self.notify("No other tab is awake here"),
                        1 => self.notify_success("1 tab asleep"),
                        n => self.notify_success(format!("{n} tabs asleep")),
                    }
                }
            }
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
                if self.sidebar {
                    self.peek.hide_now();
                }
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
        let next_access = crate::ext_manager::inspect_all(&next, &self.unpacked_extensions, &self.dir.join("Profile"));
        if next == self.extensions && next_access == self.ext_manager.access {
            return false;
        }
        if next != self.extensions {
            self.extension_icons = crate::extensions::load_icons(&next);
            self.extensions = next;
        }
        self.ext_manager.access = next_access;
        true
    }

    // ---- link preview & external lightweight window -----------------------------------------

    fn alloc_preview_key(&mut self) -> engine::TabKey {
        let key = engine::LINK_PREVIEW_BASE + self.next_preview_key;
        self.next_preview_key = self.next_preview_key.wrapping_add(1);
        key
    }

    /// Closes an active in-app Link Preview silently (without changing focus), used when another
    /// navigation or overlay takes over (tab switch, space switch, command bar, end private).
    pub fn close_link_preview_quiet(&mut self) {
        if let Some(preview) = self.link_preview.take() {
            self.engine.send(Command::CloseTab(preview.key));
        }
        self.hide_preview_overlay();
    }

    fn hide_preview_overlay(&mut self) {
        if let Some((win_num, _, _)) = self.preview_cef_rect.take() {
            self.engine.host(Host::ShowPreview { host_window: win_num, tab: None, rect: [0.0; 4], corner_radius: crate::link_preview::CARD_RADIUS as f64 });
        }
        if self.preview_overlay_rect.take().is_some()
            && let Some(w) = &self.preview_window
        {
            let _ = crate::overlay::show_preview_overlay(self.engine.as_mut(), w, None);
        }
    }

    fn hide_quick_window(&mut self) {
        if let Some((win_num, _, _)) = self.quick_cef_rect.take() {
            self.engine.host(Host::ShowPreview { host_window: win_num, tab: None, rect: [0.0; 4], corner_radius: crate::link_preview::CARD_RADIUS as f64 });
        }
        if self.quick_window_rect.take().is_some()
            && let Some(w) = &self.quick_window
        {
            let _ = crate::overlay::show_quick_window(self.engine.as_mut(), w, None);
        }
    }

    /// Opens a live floating Link Preview above the originating content area.
    /// Never creates a sidebar tab, history visit, or session entry until promoted.
    pub fn open_link_preview(&mut self, from: Option<TabId>, url: &str, private: bool, tx: &mut Tx) {
        if url::is_internal(url) || !lointain_core::link_preview::is_web_url(url) {
            return;
        }
        let opener = from
            .and_then(|id| self.b.tab(id))
            .map(|t| t.space)
            .filter(|sp| self.b.space(*sp).is_some_and(|s| s.private == private));
        let source_space = if private {
            opener.or(self.b.private_space())
        } else {
            opener
                .or(Some(self.b.active_space).filter(|_| !self.b.in_private()))
                .or(self.b.private_return)
                .or_else(|| self.b.spaces.iter().find(|s| !s.private).map(|s| s.id))
        };
        let Some(source_space) = source_space else {
            return;
        };

        // Replace any existing in-app preview cleanly without leaking its CEF browser.
        self.close_link_preview_quiet();
        self.peek.hide_now();
        self.hover_preview.dismiss_hard();
        self.dismiss_tab_menu_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        self.close_site_info();
        self.close_zoom_popover();

        let key = self.alloc_preview_key();
        let clean = url::strip_pdf_navpanes(url);
        let nav_url = url::with_pdf_navpanes_hidden(&clean);
        if private {
            self.engine.send(Command::CreatePrivateTab { tab: key, url: nav_url });
        } else {
            self.engine.send(Command::CreateTab { tab: key, url: nav_url });
        }
        self.engine.send(Command::FocusPage(key));

        self.link_preview = Some(crate::link_preview::LinkPreview {
            key,
            source_tab: from,
            source_space,
            private,
            url: clean.clone(),
            title: String::new(),
            loading: true,
            secure: clean.starts_with("https://"),
            failed: false,
            demo: None,
        });
        tx.animated();
    }

    /// Dismisses the active in-app Link Preview and restores focus to the originating tab/page.
    pub fn dismiss_link_preview(&mut self, tx: &mut Tx) -> bool {
        let Some(preview) = self.link_preview.take() else {
            return false;
        };
        self.engine.send(Command::CloseTab(preview.key));
        self.hide_preview_overlay();

        // Restore focus to the originating tab (or active page in the current space).
        let target = preview
            .source_tab
            .filter(|id| self.b.tab(*id).is_some_and(|t| t.open && t.space == self.b.active_space))
            .or(self.b.current().active);
        if let Some(id) = target {
            if self.is_native_tab(id) {
                self.engine.send(Command::FocusUi);
            } else {
                self.engine.send(Command::FocusPage(id.0));
            }
        } else {
            self.engine.send(Command::FocusUi);
        }
        tx.animated();
        true
    }

    /// Promotes the active in-app Link Preview into a real tab in its originating space, keeping
    /// the live CEF WebContents (scroll position, DOM, history) via `Command::PromoteTab`.
    pub fn promote_link_preview(&mut self, tx: &mut Tx) -> Option<TabId> {
        let preview = self.link_preview.take()?;
        self.hide_preview_overlay();

        // Enforce private isolation: a private preview can ONLY promote into the private space.
        let target_space = if preview.private {
            self.b.private_space()
        } else {
            Some(preview.source_space)
                .filter(|sp| self.b.space(*sp).is_some_and(|s| !s.private))
                .or(Some(self.b.active_space).filter(|_| !self.b.in_private()))
                .or(self.b.private_return)
                .or_else(|| self.b.spaces.iter().find(|s| !s.private).map(|s| s.id))
        };
        let Some(space) = target_space else {
            self.engine.send(Command::CloseTab(preview.key));
            return None;
        };

        let clean = url::strip_pdf_navpanes(&preview.url);
        let Ok(id) = self.b.new_tab(space, &clean) else {
            self.engine.send(Command::CloseTab(preview.key));
            return None;
        };
        if let Some(t) = self.b.tab_mut(id) {
            if !preview.title.is_empty() {
                t.title = preview.title.clone();
            }
            t.loading = preview.loading;
        }
        self.secure.insert(id, preview.secure);
        self.created.insert(id);
        self.engine.send(Command::PromoteTab { from: preview.key, to: id.0 });
        if space != self.b.active_space {
            let _ = self.b.switch_space(space);
        }
        let _ = self.b.select_tab(id);
        if !preview.private {
            self.record_visit(&clean, &preview.title);
            self.dirty = true;
        } else {
            self.private_pages += 1;
        }
        self.engine.send(Command::FocusPage(id.0));
        tx.animated();
        Some(id)
    }

    /// Opens an HTTP(S) URL received from another macOS app in the standalone lightweight browser
    /// window, always in the normal (non-private) profile so it stays isolated from Private Night.
    pub fn open_quick_preview(&mut self, url: &str, tx: &mut Tx) {
        if url::is_internal(url) || !lointain_core::link_preview::is_web_url(url) {
            return;
        }
        if let Some(old) = self.quick_preview.take() {
            self.engine.send(Command::CloseTab(old.key));
        }
        self.hide_quick_window();

        let key = self.alloc_preview_key();
        let clean = url::strip_pdf_navpanes(url);
        let nav_url = url::with_pdf_navpanes_hidden(&clean);
        let frame = crate::link_preview::default_quick_frame(&self.engine.screen_areas(), self.engine.window_frame());
        self.engine.send(Command::CreateTab { tab: key, url: nav_url });
        self.engine.send(Command::FocusPage(key));
        self.engine.send(Command::Activate);

        self.quick_preview = Some(crate::link_preview::QuickPreview {
            key,
            url: clean.clone(),
            title: String::new(),
            loading: true,
            secure: clean.starts_with("https://"),
            failed: false,
            frame,
            demo: None,
        });
        tx.animated();
    }

    /// Closes the standalone lightweight external window without touching the main browser's tabs,
    /// spaces, session, or recents.
    pub fn dismiss_quick_preview(&mut self, tx: &mut Tx) -> bool {
        let Some(quick) = self.quick_preview.take() else {
            return false;
        };
        self.engine.send(Command::CloseTab(quick.key));
        self.hide_quick_window();
        tx.animated();
        true
    }

    /// Promotes the standalone lightweight external window into a real tab in a normal (non-private)
    /// space of the main browser window, leaving any open Private session isolated and intact.
    pub fn promote_quick_preview(&mut self, tx: &mut Tx) -> Option<TabId> {
        let quick = self.quick_preview.take()?;
        self.hide_quick_window();

        let space = if self.b.in_private() {
            self.b
                .private_return
                .filter(|sp| self.b.space(*sp).is_some_and(|s| !s.private))
                .or_else(|| self.b.spaces.iter().find(|s| !s.private).map(|s| s.id))
        } else {
            Some(self.b.active_space)
        };
        let Some(space) = space else {
            self.engine.send(Command::CloseTab(quick.key));
            return None;
        };

        let clean = url::strip_pdf_navpanes(&quick.url);
        let Ok(id) = self.b.new_tab(space, &clean) else {
            self.engine.send(Command::CloseTab(quick.key));
            return None;
        };
        if let Some(t) = self.b.tab_mut(id) {
            if !quick.title.is_empty() {
                t.title = quick.title.clone();
            }
            t.loading = quick.loading;
        }
        self.secure.insert(id, quick.secure);
        self.created.insert(id);
        self.engine.send(Command::PromoteTab { from: quick.key, to: id.0 });
        if space != self.b.active_space {
            let _ = self.b.switch_space(space);
        }
        let _ = self.b.select_tab(id);
        self.record_visit(&clean, &quick.title);
        self.dirty = true;
        self.engine.send(Command::FocusPage(id.0));
        self.engine.send(Command::Activate);
        tx.animated();
        Some(id)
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
                let u = url::strip_pdf_navpanes(&u);
                if let Some(p) = &mut self.link_preview
                    && p.key == k
                {
                    if p.url != u && !u.is_empty() && !u.starts_with("chrome-error:") {
                        p.url = u;
                        p.failed = false;
                        return true;
                    }
                    return false;
                }
                if let Some(q) = &mut self.quick_preview
                    && q.key == k
                {
                    if q.url != u && !u.is_empty() && !u.starts_with("chrome-error:") {
                        q.url = u;
                        q.failed = false;
                        return true;
                    }
                    return false;
                }
                let id = TabId(k);
                if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) { // sweep: allow, debug logging only
                    eprintln!("[url] tab={k} {u}");
                }
                self.pending.remove(&id);
                if self.nav_history.open.as_ref().is_some_and(|m| m.tab == id)
                    || self.nav_history.pending_open.as_ref().is_some_and(|p| p.tab == id)
                {
                    self.close_nav_history();
                }
                if !u.is_empty()
                    && !u.starts_with("chrome-error:")
                    && self.recovery.get(&id).is_some_and(|r| !r.url.is_empty() && !crate::recovery::urls_match(&r.url, &u))
                {
                    self.recovery.remove(&id);
                    self.failed.remove(&id);
                }
                if let Some(t) = self.b.tab_mut(id)
                    && t.url != u
                {
                    let old_host = url::host(&t.url);
                    let new_host = url::host(&u);
                    // Another site: the last one's icon no longer belongs to this tab.
                    if old_host != new_host {
                        self.favicons.remove(&id);
                        self.favicon_origin.remove(&id);
                    }
                    t.url = u.clone();
                    self.hover_preview.on_tab_navigated(id);
                    self.copy_hint.dismiss();
                    self.link_status.clear_tab(id);
                    self.on_tab_audio_navigated(id, old_host.as_deref(), new_host.as_deref());
                    if !self.b.is_private(id) {
                        self.record_visit(&u, "");
                    }
                    self.dirty = true;
                }
                self.sync_site_info_on_navigation(id, &u);
            }
            E::Title(k, title) => {
                if let Some(p) = &mut self.link_preview
                    && p.key == k
                {
                    if p.title != title {
                        p.title = title;
                        return true;
                    }
                    return false;
                }
                if let Some(q) = &mut self.quick_preview
                    && q.key == k
                {
                    if q.title != title {
                        q.title = title;
                        return true;
                    }
                    return false;
                }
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
                    if t.saved_url.is_some() && !t.is_away() && t.saved_title.is_none() && !title.trim().is_empty() {
                        t.saved_title = Some(title.clone());
                    }
                    let u = t.url.clone();
                    if !private {
                        session::retitle(&mut self.history, &u, &title);
                    }
                    self.dirty = true;
                }
            }
            E::Loading { tab, loading, back, forward, secure } => {
                if let Some(p) = &mut self.link_preview
                    && p.key == tab
                {
                    let changed = p.loading != loading || p.secure != secure;
                    p.loading = loading;
                    p.secure = secure;
                    return changed;
                }
                if let Some(q) = &mut self.quick_preview
                    && q.key == tab
                {
                    let changed = q.loading != loading || q.secure != secure;
                    q.loading = loading;
                    q.secure = secure;
                    return changed;
                }
                let id = TabId(tab);
                let cleared_toast = if loading {
                    self.toast.clear_source(lointain_core::toast::ToastSource::Tab(tab))
                } else {
                    self.toast.clear_source(lointain_core::toast::ToastSource::Keychain)
                };
                let cleared_status = if loading { self.link_status.clear_tab(id) } else { false };
                crate::ipc::on_loading(self, tab, loading);
                // The same state again (pages report it on every frame load and history push)
                // changes nothing on screen.
                if !cleared_toast
                    && !cleared_status
                    && self.b.tab(id).is_some_and(|t| t.loading == loading)
                    && self.nav.get(&id).is_some_and(|n| n.back == back && n.forward == forward)
                    && self.secure.get(&id) == Some(&secure)
                    && (loading || self.pending.get(&id).is_none())
                    && !(!loading && self.recovery.get(&id).is_some_and(|r| r.retrying))
                    && !(loading && self.nothing_loaded && self.first_load.is_none())
                {
                    return false;
                }
                if let Some(t) = self.b.tab_mut(id) {
                    t.loading = loading;
                }
                if !loading
                    && let Some(r) = self.recovery.get_mut(&id)
                {
                    r.retrying = false;
                }
                if loading { // sweep: allow, thumbnail cache invalidation only; tested in hover_preview integration suite
                    self.hover_preview.on_tab_navigated(id);
                }

                if !loading {
                    // The load ended without taking the typed address (a download, say).
                    self.pending.remove(&id);
                if self.nav_history.open.as_ref().is_some_and(|m| m.tab == id)
                    || self.nav_history.pending_open.as_ref().is_some_and(|p| p.tab == id)
                {
                    self.close_nav_history();
                }
                }
                self.secure.insert(id, secure);
                self.sync_site_info_security(id, secure);
                if loading && self.nothing_loaded && self.first_load.is_none() {
                    self.first_load = Some(std::time::Instant::now());
                } else if !loading {
                    self.nothing_loaded = false;
                    self.first_load = None;
                }
                self.nav.insert(id, Nav { back, forward });
                if self.nav_history.open.as_ref().is_some_and(|m| {
                    m.tab == id
                        && (loading
                            || matches!(m.dir, crate::nav_history::NavDirection::Back) && !back
                            || matches!(m.dir, crate::nav_history::NavDirection::Forward) && !forward)
                }) {
                    self.close_nav_history();
                }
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
                let px = rune::Pixels::from_rgba(w, h, rgba.clone());
                if let Some(host) = self.b.tab(TabId(k)).and_then(|t| url::host(&t.url)) {
                    if self.b.is_private(TabId(k)) {
                        let clean = host.strip_prefix("www.").unwrap_or(&host).to_string();
                        self.nav_history.record_private_icon(TabId(k), clean, px.clone());
                    } else {
                        crate::files::save_icon(&self.dir, &host, w, h, &rgba);
                        self.host_icons.insert(host, px.clone());
                    }
                }
                self.favicons.insert(TabId(k), px);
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
                    if foreground && space == self.b.active_space {
                        self.close_site_info();
                        self.close_zoom_popover();
                    } else if !foreground && let Some(b) = before {
                        let _ = self.b.select_tab(b);
                    }
                    self.dirty = true;
                }
            }
            E::Shortcut(s) => self.shortcut(&s, tx),
            E::PopoverClosed => self.popover = None,
            E::Download(d) => {
                // Chromium may deliver a final update after End Private cleared the list.
                if d.private && self.b.private_space().is_none() {
                    return false;
                }
                crate::downloads::on_event(self, d);
            }
            E::CdpResult { id, tab, ok, result } => {
                let snapshot = crate::hover_preview::on_cdp_result(self, id, TabId(tab), ok, &result);
                // A tab on its way to sleep was waiting for this picture of its page.
                let slept = crate::sleep::on_snapshot(self, id, ok, result.len(), tx.clock());
                if let Some(changed) = snapshot {
                    return changed || slept;
                }
                crate::ipc::on_cdp_result(self, id, ok, &result);
                return slept;
            }
            E::SitePermissions { tab, origin, req, permissions, error } => {
                return self.on_site_permissions(tab, &origin, req, permissions, error);
            }
            E::SiteCookies { tab, origin, req, count } => {
                return self.on_site_cookies(tab, &origin, req, count);
            }
            E::SiteStorage { tab, origin, req, bytes } => {
                return self.on_site_storage(tab, &origin, req, bytes);
            }
            E::SiteDataCleared { tab, origin, req, ok, cookies_deleted, storage_cleared, error } => {
                return self.on_site_data_cleared(tab, &origin, req, ok, cookies_deleted, storage_cleared, error);
            }
            E::Found { tab, count, active, last } => crate::find::on_found(self, tab, count, active, last),
            E::PageFocused(k) => {
                if engine::is_preview_key(k) {
                    return false;
                }
                // The bar covers the page, so a page taking focus while it is open is Chromium
                // grabbing it for a load: let the bar settle it (take it back or close).
                if self.bar.open && self.bar.blurred.is_none() && self.engine.page_is_key(k) {
                    self.bar.blurred = Some(f64::NAN);
                    tx.wake_after(std::time::Duration::ZERO);
                } else if let Some(m) = &mut self.tab_menu && m.blurred.is_none() && self.engine.page_is_key(k) {
                    m.blurred = Some(f64::NAN);
                    tx.wake_after(std::time::Duration::ZERO);
                } else if let Some(m) = &mut self.page_menu && m.blurred.is_none() && self.engine.page_is_key(k) {
                    m.blurred = Some(f64::NAN);
                    tx.wake_after(std::time::Duration::ZERO);
                } else if !self.bar.open && self.tab_menu.is_none() && self.page_menu.is_none() && self.engine.page_is_key(k) {
                    // Only dismiss peek when the pointer is outside the peeking card: programmatic
                    // `FocusPage` calls from sidebar controls (e.g. clicking a Space dot or closing
                    // a tab) must keep peek open while the pointer remains on the sidebar.
                    let dismissed_peek = !self.peek.in_card && self.peek.hide_now();
                    let dismissed_hover = self.hover_preview.dismiss_hard();
                    let dismissed_copy_hint = self.copy_hint.dismiss_clear_interaction();
                    let cleared_focus = self.focused_tab.take().is_some();
                    let closed_panel = self.close_appearance();
                    let closed_site = self.close_site_info();
                    let closed_zoom = self.close_zoom_popover();
                    // A click in the other page of a split: it takes the keys and the sidebar.
                    // Only when its window has them: Chromium also focuses a page it has just
                    // made (a restored split's second page), which must not take them.
                    return self.page_focused(TabId(k))
                        || closed_panel
                        || closed_site
                        || closed_zoom
                        || cleared_focus
                        || dismissed_hover
                        || dismissed_copy_hint
                        || dismissed_peek;
                } else {
                    // Chromium's focus news alone changes nothing on screen: no redraw.
                    return false;
                }
            }
            E::Crashed(k) => {
                if let Some(p) = &mut self.link_preview
                    && p.key == k
                {
                    p.loading = false;
                    p.failed = true;
                    return true;
                }
                if let Some(q) = &mut self.quick_preview
                    && q.key == k
                {
                    q.loading = false;
                    q.failed = true;
                    return true;
                }
                let id = TabId(k);
                if self.b.tab(id).is_none() || self.is_native_tab(id) {
                    return false;
                }
                self.hover_preview.on_tab_navigated(id);
                self.audio.on_tab_crashed(id);
                self.toast.clear_source(lointain_core::toast::ToastSource::Tab(k));
                if self.site_info.as_ref().is_some_and(|i| i.tab == id) {
                    self.close_site_info();
                }
                if self.zoom_popover.as_ref().is_some_and(|p| p.tab == id) {
                    self.close_zoom_popover();
                }
                if let Some(t) = self.b.tab_mut(id) {
                    let url = t.url.clone();
                    t.loading = false;
                    self.failed.insert(id);
                    let mut next = crate::recovery::RecoveryState::crashed(url);
                    if let Some(prev) = self.recovery.get(&id) {
                        next.details_open = prev.details_open;
                    }
                    self.recovery.insert(id, next);
                }
            }
            E::CrashedDetail { tab, status, code, error } => {
                let id = TabId(tab);
                if let Some(rec) = self.recovery.get_mut(&id) {
                    return rec.apply_crash_detail(&status, code, &error);
                }
                return false;
            }
            E::Loaded(k) => {
                if let Some(p) = &mut self.link_preview
                    && p.key == k
                {
                    p.failed = false;
                    return false;
                }
                if let Some(q) = &mut self.quick_preview
                    && q.key == k
                {
                    q.failed = false;
                    return false;
                }
                let id = TabId(k);
                self.failed.remove(&id);
                self.recovery.remove(&id);
            }
            E::LoadFailed(k, u) => {
                if let Some(p) = &mut self.link_preview
                    && p.key == k
                {
                    p.loading = false;
                    p.failed = true;
                    return true;
                }
                if let Some(q) = &mut self.quick_preview
                    && q.key == k
                {
                    q.loading = false;
                    q.failed = true;
                    return true;
                }
                let id = TabId(k);
                if self.b.tab(id).is_none() || self.is_native_tab(id) {
                    return false;
                }
                if !u.is_empty() {
                    let cur_url = self.b.tab(id).map(|t| t.url.as_str()).unwrap_or("");
                    let loading = self.b.tab(id).is_some_and(|t| t.loading);
                    let pend = self.pending.get(&id).map(String::as_str);
                    let matches_cur = crate::recovery::urls_match(cur_url, &u);
                    let matches_pend = pend.is_some_and(|p| crate::recovery::urls_match(p, &u));
                    let stale_idle = !loading && pend.is_none() && !cur_url.is_empty() && !matches_cur;
                    let stale_superseded = pend.is_some() && matches_cur && !matches_pend;
                    if stale_idle || stale_superseded {
                        return false;
                    }
                }
                self.hover_preview.on_tab_navigated(id);
                // Not a page worth finding again: keep it out of history, and mark the tab.
                if self.site_info.as_ref().is_some_and(|i| i.tab == id) {
                    self.close_site_info();
                }
                if self.zoom_popover.as_ref().is_some_and(|p| p.tab == id) {
                    self.close_zoom_popover();
                }
                if !self.b.is_private(id) {
                    session::forget(&mut self.history, &u);
                }
                let target_url = if !u.is_empty() {
                    u
                } else {
                    self.pending
                        .get(&id)
                        .cloned()
                        .or_else(|| self.b.tab(id).map(|t| t.url.clone()))
                        .unwrap_or_default()
                };
                if let Some(t) = self.b.tab_mut(id) {
                    t.loading = false;
                }
                self.failed.insert(id);
                let mut next = crate::recovery::RecoveryState::unavailable(target_url);
                if let Some(prev) = self.recovery.get(&id) {
                    next.details_open = prev.details_open;
                }
                self.recovery.insert(id, next);
                self.dirty = true;
            }
            E::LoadFailedDetail { tab, url, code, error } => {
                let id = TabId(tab);
                if let Some(rec) = self.recovery.get_mut(&id) {
                    return rec.apply_load_detail(&url, code, &error);
                }
                return false;
            }
            E::OpenUrl(u) => {
                eprintln!("lointain: link from another app: {u}");
                match lointain_core::link_preview::route_external_url(&u) {
                    lointain_core::link_preview::ExternalUrlRoute::LightweightWindow => {
                        self.open_quick_preview(&u, tx);
                    }
                    lointain_core::link_preview::ExternalUrlRoute::NormalTab => {
                        // Non-web external opens (e.g. Finder "Open With" file:// PDFs) open as a
                        // normal tab in the main window, outside Private browsing.
                        if self.b.in_private()
                            && let Some(back) = self.b.private_return.or_else(|| self.b.spaces.iter().find(|s| !s.private).map(|s| s.id))
                        {
                            let _ = self.b.switch_space(back);
                        }
                        self.open_tab(&u);
                        self.engine.send(Command::Activate);
                    }
                }
            }
            E::LinkPreview { from, url, private } => {
                self.open_link_preview(Some(TabId(from)), &url, private, tx);
            }
            E::LinkPreviewEscape { key } => {
                if self.link_preview.as_ref().is_some_and(|p| p.key == key) {
                    return self.dismiss_link_preview(tx);
                }
                if self.quick_preview.as_ref().is_some_and(|q| q.key == key) {
                    return self.dismiss_quick_preview(tx);
                }
                return false;
            }
            E::LinkStatus { tab, url, pointer } => {
                return crate::link_status::on_status(self, TabId(tab), url, pointer);
            }
            E::LinkStatusDodge { tab, dodge } => {
                return crate::link_status::on_dodge(self, TabId(tab), dodge);
            }
            E::Closed(k) => {
                self.link_status.clear_tab(TabId(k));
                if self.link_preview.as_ref().is_some_and(|p| p.key == k) {
                    self.link_preview = None;
                    self.hide_preview_overlay();
                    if let Some(id) = self.b.current().active
                        && !self.is_native_tab(id)
                    {
                        self.engine.send(Command::FocusPage(id.0));
                    }
                    return true;
                }
                if self.quick_preview.as_ref().is_some_and(|q| q.key == k) {
                    self.quick_preview = None;
                    self.hide_quick_window();
                    return true;
                }
                // A page the app closed to put its tab to sleep: the tab keeps its row, and
                // nothing on screen changes.
                if crate::sleep::took_closed(self, TabId(k)) {
                    return false;
                }
                // A page that closed itself (window.close() after a sign-in, say) closes its tab.
                // Not while the app quits: the page on screen closes with the browser window
                // then, and closing its tab would save a session without it.
                if !self.quitting && !rune::quitting() && self.b.tab(TabId(k)).is_some() {
                    self.close(TabId(k));
                }
            }
            E::Peek(sig) => {
                return crate::sidebar_peek::on_signal(self, sig, tx);
            }
            E::Busy { tab, req, busy } => {
                return crate::sleep::on_busy(self, tab, req, busy, tx.clock());
            }
            E::Audio { tab, playing } => {
                return self.on_audio_event(tab, playing);
            }
            E::Zoom { tab, percent, can_in, can_out } => {
                return self.on_zoom_event(tab, percent, can_in, can_out);
            }
            E::ZoomMenu { tab } => {
                return self.on_zoom_menu(tab, tx);
            }
            E::ZoomDismiss => {
                return self.close_zoom_popover_with_tx(tx);
            }
            E::NavHistory { tab, req, current_index, entries } => {
                return self.on_nav_history_event(tab, req, current_index, entries);
            }
            E::NavHistoryDismiss => {
                return self.close_nav_history();
            }
            E::SwitcherStep { reverse } => {
                crate::switcher::step(self, reverse, tx);
            }
            E::SwitcherCommit => {
                crate::switcher::commit(self, tx);
            }
            E::SwitcherCancel => {
                crate::switcher::cancel(self, tx);
            }
            E::PageContextMenu(ctx) => {
                return self.open_page_menu(ctx, tx);
            }
            E::PageContextMenuDismiss { req } => {
                return self.on_page_menu_dismissed(req, tx);
            }
        }
        true
    }

    /// Copies the active tab's valid URL and shows the existing brief confirmation.
    /// Retires the automatic copy-shortcut discovery hint only when invoked via the real keyboard
    /// shortcut (`from_shortcut == true`) on a valid URL. Private use never writes persistent state.
    pub fn copy_active_url(&mut self, from_shortcut: bool, tx: &mut Tx) {
        let Some(u) = crate::copy_hint::active_copyable_url(self) else {
            return;
        };
        tx.copy(u);
        self.notify_success("Link copied");
        if from_shortcut {
            self.retire_copy_hint();
        } else {
            self.copy_hint.dismiss();
        }
    }

    /// Permanently retires the automatic copy-link shortcut hint for normal browsing (writing a
    /// minimal local UI marker with no URL), or for the current private session only (no disk write).
    pub fn retire_copy_hint(&mut self) {
        self.copy_hint.dismiss();
        if self.b.in_private() {
            self.copy_hint.learned_private = true;
        } else if !self.copy_hint.learned {
            self.copy_hint.learned = true;
            files::save_copy_hint_learned(&self.dir);
        }
    }

    /// Runs a key's command by its keys.toml id (`bar.open`, `tab.3`, or any bar action id).
    pub fn shortcut(&mut self, id: &str, tx: &mut Tx) {
        match id {
            "page.copy_url" => self.copy_active_url(true, tx),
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
                } else if self.history_active() {
                    tx.focus(crate::history::SEARCH_KEY, false);
                } else {
                    crate::find::open(self, tx);
                }
            }
            "tab.reopen" => self.reopen(),
            "tab.next" => self.cycle_tab(1),
            "tab.prev" => self.cycle_tab(-1),
            "page.zoom_in" => self.step_zoom(1, true, tx),
            "page.zoom_out" => self.step_zoom(-1, true, tx),
            "page.zoom_reset" => self.step_zoom(0, true, tx),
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

    /// Opens the in-place Downloads sidebar view without leaving the current web page.
    pub fn open_downloads_drawer(&mut self, tx: &mut rune::Tx) {
        self.close_appearance();
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        if !self.sidebar {
            self.sidebar = true;
            self.sidebar_shown = 1.0;
        }
        self.downloads_drawer.open = true;
        tx.animated();
    }

    /// Closes the in-place Downloads sidebar view and returns to the tabs sidebar.
    pub fn close_downloads_drawer(&mut self, tx: &mut rune::Tx) {
        if !self.downloads_drawer.open {
            return;
        }
        self.downloads_drawer.open = false;
        self.downloads_drawer.reset_transient();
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
