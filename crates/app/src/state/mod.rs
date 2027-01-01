//! The app's state and every method that changes it. Views read `State`; handlers call these.

mod actions;
mod bar;
mod events;
mod folders;
pub(crate) mod settings;
mod tabs;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use lointain_core::commands::{self, Action, HistoryEntry, Item, Sources, Target};
use lointain_core::config::{Appearance, Config};
use lointain_core::scope::{self, BarScope, CommandScope, FollowupItem, FollowupTarget, PickSearchOutcome};
use lointain_core::session;
use lointain_core::theme::Theme;
use lointain_core::url;
use lointain_core::{ArchiveId, Browser, CloseOutcome, FolderId, Placement, Section, SpaceId, TabId};
use lointain_engine as engine;
use lointain_engine::Command;
use lointain_engine::seam::Host;
use rune::{TextEdit, Tx};

use crate::files;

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
    /// The same in unix seconds; 0 before it first opened.
    pub opened_secs: u64,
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
    /// Swallows held-Backspace key-repeat events right after popping a scope until Backspace is
    /// released (or a fresh non-repeat tap arrives), so holding Backspace never eats the restored
    /// unscoped query regardless of wall-clock repeat speed.
    pub pop_swallow_repeat: bool,
    /// Escape returns to the sidebar when the Space picker was opened there.
    pub from_space_header: bool,
    /// Last window-space pointer position seen over the bar list, so a motionless resting pointer
    /// never steals selection when a new list opens underneath it.
    pub last_pointer: Option<[f32; 2]>,
    /// Last laid-out `[x, y, w, h]` of the open command bar card or Find pill (in browser-window
    /// top-left content coordinates), so scroll events outside it pass through to Chromium.
    pub card_rect: Option<[f32; 4]>,
    /// Last `Host::BarCardRect` sent to the engine (avoids idle host calls).
    pub sent_card_rect: Option<[f64; 4]>,
    /// How far the list is scrolled, as far as it changes which rows are in view.
    pub scrolled: f32,
    /// The rows wearing ⌘1 to ⌘9, as last drawn (`bar_numbers.rs`).
    pub drawn: crate::bar_numbers::Drawn,
    /// The modifier keys down, which change its hints (`bar_modifiers.rs`).
    pub held: crate::bar_modifiers::Held,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Nav {
    pub back: bool,
    pub forward: bool,
}

/// Inline sidebar folder create or rename editor state.
#[derive(Clone, Debug)]
pub struct FolderEditor {
    /// Space this editor belongs to, so quiet commits never save into another Space.
    pub space: SpaceId,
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
    config: settings::ConfigCell,
    setting_queue: lointain_core::settings_events::SettingQueue,
    /// Last parse problems per config file (`0 = config.toml`, `1 = keys.toml`).
    file_problems: [Vec<String>; 2],
    /// Combined file problems last surfaced to `ToastSource::Config`, so no-op reloads while
    /// another file has a problem neither redraw nor re-pop the same pill.
    last_file_problems: Vec<String>,
    /// True only when the user explicitly dismissed the active file-problem pill (stays false
    /// when another error toast merely displaced it).
    file_problem_dismissed: bool,
    /// Live setting edits that could not be saved to `config.toml` (e.g. read-only file or
    /// syntax error). Flushed with the next save that succeeds, and preserved across reloads
    /// whenever `config.toml` did not deliberately set those keys to another value.
    unsaved_config_edits: Vec<settings::UnsavedEdit>,
    /// False while `config.toml` has never been read cleanly since launch (e.g. syntax error at
    /// startup), so any unsaved choice made before the first clean read has an unknown disk base
    /// and wins when the file is repaired.
    config_ever_read: bool,
    /// Keys whose values on disk were refused by per-key validation, so their live values are only
    /// fallbacks and any unsaved choice made for them has an unknown disk base.
    disk_unknown_keys: HashSet<&'static str>,
    pub theme: Theme,
    pub b: Browser,
    /// The newest pages visited, as the database has them. Changed only in `history_store.rs`.
    pub history: Vec<HistoryEntry>,
    /// The newest picks in the bar, as the database has them. Changed only in `history_store.rs`.
    pub picks: Vec<lointain_core::picks::Pick>,
    pub history_store: crate::history_store::HistoryStore,
    pub created: HashSet<TabId>,
    /// The cookie jar each page was made in (`None`: the private session's), to reopen a page
    /// whose tab moved to a space with another jar (`jars.rs`).
    pub page_jars: HashMap<TabId, Option<lointain_core::JarId>>,
    /// Closed tabs' pages that hold something, waiting to come back (`held.rs`).
    pub held: crate::held::HeldPages,
    pub nav: HashMap<TabId, Nav>,
    pub favicons: HashMap<TabId, rune::Pixels>,
    /// Each site's last icon, kept on disk, so restored tabs show it before they load.
    pub host_icons: HashMap<String, rune::Pixels>,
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
    /// Where the toast's window was last placed, so an idle frame moves nothing.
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
    pub split_hover: crate::split::SplitHover,
    /// The split's share when a divider drag began, restored if the drag is cancelled (Escape).
    pub divider_start_share: Option<u16>,
    /// Where the sidebar's one list shows, from its last layout, and the Space it last showed.
    pub sidebar_scroll_rect: Option<[f32; 4]>,
    pub sidebar_scroll_space: Option<SpaceId>,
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
    /// The folder the bar's Folder colour picker colours, when its menu opened it (else the
    /// active tab's folder).
    pub colour_folder: Option<FolderId>,
    /// Live agent runs and their tokens (`ipc.rs`): memory only, never saved or logged.
    pub runs: lointain_core::agent_run::Runs,
    /// What the runs' rows show, and the `folders ask` commands waiting on a click.
    pub agent_rows: crate::agent_rows::AgentRows,
    /// Tasks handed to the person's own agent from the bar.
    pub tasks: crate::agent_task::Tasks,
    /// The ChatGPT account connected for Codex's tasks (`chatgpt.rs`).
    pub chatgpt: crate::chatgpt::ChatGpt,
    /// Each Space's agent as its pill shows it (`agent_pill.rs`).
    pub pills: crate::agent_pill::Pills,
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
    pub(crate) page_ground: crate::page_ground::PageGround,
    /// The windows whose shadow follows what moves in them, and until when (`step_shadows`).
    pub(crate) shadows: Vec<(crate::Overlay, f64)>,
    /// Subtle page-corner hovered link destination status pill state (`link_status.rs`).
    pub link_status: crate::link_status::LinkStatus,
    /// Element key in the main browser window to restore keyboard focus to on the next frame, and
    /// whether it shows its ring (only when the keyboard was driving, never after a click).
    pub restore_focus: Option<(String, bool)>,
    /// A tab being dragged in the sidebar, and where it would land (`drag.rs`).
    pub drag: Option<crate::drag::Drag>,
    /// The tab the last drop landed, which alone animates in (a space switch redraws every
    /// row, and they must not slide or fade then).
    pub landed: Option<TabId>,
    /// The sidebar's rows as last drawn, and when each sets off (`view/row_motion.rs`).
    pub row_motion: std::cell::RefCell<crate::view::row_motion::RowMotion>,
    /// The last move to another space, while its note can still undo it.
    pub undo: Option<crate::drag::Undo>,
    /// Compact confirmation popup for letting a Space go or deleting something for good.
    /// The card that sends a crash report or feedback (`report.rs`).
    pub reports: crate::report::Reports,
    pub confirm: Option<crate::confirm::SpaceConfirm>,
    /// Origin of the currently executing surface-open call (`ChromiumEvent` inside `on_engine`,
    /// `WindowUi` everywhere else) so every opener refuses late page races by default.
    pub(crate) surface_origin: crate::surfaces::OpenOrigin,
    /// A move between Spaces waiting for its pages to say whether they are busy (`jars.rs`).
    pub pending_move: Option<crate::jars::PendingMove>,
    /// Moves made while another waited on its busy question: run in order once it settles.
    pub queued_moves: std::collections::VecDeque<crate::jars::MoveOp>,
    /// The queue is replaying a move: it is not queued again.
    pub(crate) draining_moves: bool,
    /// The next move runs without asking (it was answered, or confirmed).
    pub move_approved: bool,
    pub(crate) next_move_req: u64,
    /// The sign-in hint's open questions (`jars.rs`): each req and the tab it is about.
    pub hint_questions: HashMap<u64, TabId>,
    /// Pages already hinted about, by tab and host: a hint shows once per page.
    pub(crate) hinted: HashSet<(TabId, String)>,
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
    /// Closed tabs, oldest first, for ⇧⌘T (`shelf.rs`): memory only, never saved.
    pub closed: Vec<lointain_core::shelf::ClosedTab>,
    pub(crate) closed_seq: u64,
    /// When what has been on the shelf too long is looked for next (`shelf.rs`).
    pub(crate) shelf_time: crate::shelf::ShelfTime,
    pub sidebar: bool,
    /// How far the sidebar is out, 0 (hidden) to 1 (shown). Travels toward `sidebar`.
    pub sidebar_shown: f32,
    /// A running sidebar animation: (start clock, value at start). Start is NaN until the
    /// first poll of the animation stamps it.
    pub sidebar_anim: Option<(f64, f32)>,
    /// How fast it is going, a second, now and when `sidebar_anim` set off: turned back on its
    /// way, it slows down first instead of stopping dead.
    pub(crate) sidebar_speed: (f32, f32),
    pub saver: Option<files::Saver>,
    /// `Profile/jars.json` as this start wrote it, kept up to date: every save of the session
    /// rewrites it, a drop or a forgotten jar at once (`jars.rs`).
    pub jar_map: lointain_core::JarMap,
    pub(crate) jar_map_version: u64,
    pub suggester: Option<crate::suggest::Suggester>,
    pub dirty: bool,
    /// Lointain's Quit ran (⌘Q, the bar): the app is ending.
    pub quitting: bool,
    pub reload_files: bool,
    pub engine_live: bool,
    /// Chromium, as commands out and events in: the real one live, a replayed trace in tests.
    pub engine: Box<dyn engine::Engine>,
    pub bar_window: Option<rune::WindowHandle>,
    /// Visibility/lifecycle state machine for the shared `bar_window` overlay (`overlay.rs`).
    pub bar_overlay: crate::overlay::BarOverlayState,
    /// Rune clock timestamp when each lazily-opened overlay became hidden (`INFINITY` when visible
    /// or not allocated), so idle overlays release their Metal swapchains after a quiet period.
    pub overlay_idle_since: [f64; crate::Overlay::ALL.len()],
    /// Wall-clock start when a lazy overlay was requested, cleared once `window_number()` binds
    /// so `LOINTAIN_PERF=1` reports lazy overlay first-open latency.
    pub overlay_open_started: [Option<std::time::Instant>; crate::Overlay::ALL.len()],
    pub drag_window: Option<rune::WindowHandle>,
    pub hover_window: Option<rune::WindowHandle>,
    pub toast_window: Option<rune::WindowHandle>,
    pub peek_window: Option<rune::WindowHandle>,
    pub drag_overlay_shown: bool,
    pub drag_overlay_attached: bool,
    pub hover_overlay_shown: bool,
    pub hover_overlay_attached: bool,
    pub drag_excluded: bool,
    pub hover_excluded: bool,
    /// The light or dark system appearance last given to the windows (`true` = dark): the
    /// theme's, for the browser window, the bar and the peek, and the chrome's (dark in Private
    /// Night too), for the toast and nav-history windows. So system blur and the traffic lights
    /// follow the theme, not the Mac's setting.
    pub scheme: Option<(bool, bool)>,
    /// Loaded extensions (startup unpacked + Chromium profile), for address bar buttons and the bar.
    pub extensions: Vec<crate::extensions::Extension>,
    /// Extensions seen on disk in this session, keyed by id, so a transient disk gap or a
    /// Chromium prefs reset / garbage-collect never drops a live extension's dock entry while
    /// Chromium still has it loaded and enabled.
    pub(crate) known_extensions: HashMap<String, crate::extensions::Extension>,
    /// Site-access metadata seen for extensions in this session, preserved alongside
    /// `known_extensions` if the on-disk folder is transiently absent while Chromium runs it.
    pub(crate) known_extension_access: HashMap<String, crate::ext_manager::ExtensionAccess>,
    /// Validated unpacked extension folders passed to Chromium at startup (from config.toml / env).
    pub unpacked_extensions: Vec<PathBuf>,
    /// Extensions loaded from config folders (`--load-extension`): they run in every Space's
    /// cookie jar. One from the Web Store runs in the jars [`State::ext_mirror`] says, one from
    /// Load unpacked in the original profile only (`extensions::runs_here`).
    /// `None` when unknown (headless scenes and tests): every extension shows.
    pub everywhere_extensions: Option<std::collections::HashSet<String>>,
    /// The Web Store ones in the other Spaces (see `ext_mirror`).
    pub ext_mirror: crate::ext_mirror::ExtMirror,
    /// Settings → Extensions: what is open in it, and site access read from manifests and prefs.
    pub ext_manager: crate::ext_manager::ExtManagerState,
    /// The line to Chromium's own extension manager, which makes every change (see `ext_bridge`).
    pub ext_bridge: crate::ext_bridge::Bridge,
    /// Cleared history on its way out of Chromium's own copy (see `history_sweep`).
    pub history_sweeps: crate::history_sweep::HistorySweeps,
    /// When visits past `[history] keep_days` go next (see `history_expiry`).
    pub history_expiry: crate::history_expiry::HistoryExpiry,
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
    pub(super) keymap: lointain_core::keys::Keymap,
    /// The extension whose popup is open over the page, by id.
    pub popover: Option<String>,
    /// The Space and tab the open popup was opened from, when no page was on screen there
    /// (`extensions::close_left_popup`).
    pub(crate) popover_from: Option<(lointain_core::SpaceId, Option<TabId>)>,
    /// Downloads this session, newest last, until dismissed.
    pub downloads: Vec<crate::downloads::Item>,
    /// Last CEF-confirmed download state per download id, so Paused / Resumed toasts only appear
    /// after Chromium confirms the state transition (never optimistically on click).
    pub download_confirmed: HashMap<u32, lointain_engine::DownloadState>,
    /// In-flight pause/resume requests awaiting CEF confirmation so row status, controls, and
    /// toasts stay strictly consistent with Chromium's confirmed download state.
    pub download_pending: HashMap<u32, crate::downloads::PendingOp>,
    /// Cookie jar of the Space where each non-private download originated, so retries stay
    /// inside that Space's jar instead of borrowing another Space's live tab.
    pub download_jars: HashMap<u32, lointain_core::JarId>,
    /// Tabs opened automatically by a `target="_blank"` link or a download Retry that have not yet
    /// loaded a real page; if they immediately start a download, they close automatically so no
    /// empty untitled tab is left behind.
    pub transient_download_tabs: HashSet<TabId>,
    /// In-place Downloads sidebar view state.
    pub downloads_drawer: crate::downloads_drawer::DownloadsDrawerState,
    /// Extension icons, by extension id.
    pub extension_icons: HashMap<String, rune::Pixels>,
    /// Decoded extension PNG icons seen in this session, preserved if the on-disk folder is
    /// removed while Chromium still runs the extension.
    pub(crate) known_extension_icons: HashMap<String, rune::Pixels>,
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
    /// When the config folder was last opened: a second press within a moment (a double click,
    /// or one click the window delivers twice) opens no second Finder window.
    pub config_opened_at: Option<std::time::Instant>,
    /// Whether the Private start screen's "Who can see my activity?" disclosure is expanded.
    /// Transient UI state only; never persisted and resets on navigation, bar open, space switch,
    /// Escape, or ending private browsing.
    pub private_info_open: bool,
    /// Transient custom-colour picker state inside a Space's menu (`tab_menu.rs`).
    pub appearance: crate::appearance::PickerState,
    /// Where the Space's name is in the sidebar, for its menu when a key opens it.
    pub space_name_rect: Option<[f32; 4]>,
    /// Native Settings screen state (drawn inside the page card while `settings.open` is true).
    pub settings: crate::settings::SettingsState,
    /// Inline bookmark-folder importer inside Settings → General (`bookmark_import.rs`).
    pub bookmark_import: crate::bookmark_import::BookmarkImportState,
    /// The one open dropdown of the window, by its key.
    pub open_menu: lointain_ui::dropdown::OpenMenu,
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
    /// A sideways swipe on the sidebar changing Space (`space_swipe.rs`).
    pub space_swipe: crate::space_swipe::SpaceSwipe,
    /// The keys in the sidebar: the selected row, and where they go back to (`sidebar_keys.rs`).
    pub sidebar_keys: crate::sidebar_keys::SidebarKeys,
    /// The tabs' numbers while ⌘ is held (`tab_numbers.rs`).
    pub tab_numbers: crate::tab_numbers::TabNumbers,
    /// Hidden-sidebar auto-reveal ("peek") floating overlay state.
    pub peek: crate::sidebar_peek::SidebarPeek,
    /// The window was in full screen when last drawn: its buttons stay until macOS has put its own
    /// back (`view::window_buttons`).
    pub full_screen: std::cell::Cell<bool>,
    /// Draws the window as in full screen, for a scene: a headless run has no window to put there.
    pub full_screen_scene: bool,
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
        let mut st = State::with(PathBuf::from("/nonexistent"), Config::default(), theme, b, history, Box::new(engine::seam::Replay::new(vec![])));
        st.bar_inline = true;
        st
    }

    /// A browser state talking to Chromium through `engine`: the real one live (`seam::live()`),
    /// a replay in tests. Given here, before anything can send, so nothing reaches another engine.
    pub fn with(dir: PathBuf, config: Config, theme: Theme, b: Browser, history: Vec<HistoryEntry>, engine: Box<dyn engine::Engine>) -> State {
        let mut settings = crate::settings::SettingsState::default();
        settings.sync_from(&config);
        let copy_hint_learned = files::read_copy_hint_learned(&dir);
        State {
            sidebar: config.sidebar.visible,
            sidebar_shown: if config.sidebar.visible { 1.0 } else { 0.0 },
            sidebar_anim: None,
            sidebar_speed: (0.0, 0.0),
            dir,
            config: settings::ConfigCell::new(config),
            setting_queue: Default::default(),
            file_problems: [Vec::new(), Vec::new()],
            last_file_problems: Vec::new(),
            file_problem_dismissed: false,
            unsaved_config_edits: Vec::new(),
            config_ever_read: true,
            disk_unknown_keys: HashSet::new(),
            theme,
            b,
            history_store: crate::history_store::HistoryStore::in_memory(&history),
            history,
            picks: vec![],
            created: HashSet::new(),
            page_jars: HashMap::new(),
            held: Default::default(),
            nav: HashMap::new(),
            favicons: HashMap::new(),
            host_icons: HashMap::new(),
            find: Default::default(),
            favicon_origin: HashMap::new(),
            slot: None,
            shown: None,
            drop_preview: None,
            divider_held: false,
            split_hover: Default::default(),
            divider_start_share: None,
            sidebar_scroll_rect: None,
            sidebar_scroll_space: None,
            preview_t: 0.0,
            preview_start: None,
            bar: Bar {
                open: false,
                mode: BarMode::NewTab,
                query: TextEdit::new(""),
                sel: 0,
                opened_at: None,
                opened_secs: 0,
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
                pop_swallow_repeat: false,
                from_space_header: false,
                last_pointer: None,
                card_rect: None,
                sent_card_rect: None,
                scrolled: 0.0,
                drawn: Default::default(),
                held: Default::default(),
            },
            hovered: None,
            hovered_folder: None,
            focused_tab: None,
            focused_folder: None,
            folder_editor: None,
            drag_folder_hover: None,
            colour_folder: None,
            runs: Default::default(),
            agent_rows: Default::default(),
            tasks: Default::default(),
            chatgpt: Default::default(),
            pills: Default::default(),
            tab_menu: None,
            page_menu: None,
            switcher: Default::default(),
            hover_preview: Default::default(),
            page_ground: Default::default(),
            shadows: Vec::new(),
            link_status: Default::default(),
            restore_focus: None,
            drag: None,
            landed: None,
            row_motion: Default::default(),
            undo: None,
            reports: Default::default(),
            confirm: None,
            surface_origin: crate::surfaces::OpenOrigin::WindowUi,
            pending_move: None,
            queued_moves: std::collections::VecDeque::new(),
            draining_moves: false,
            move_approved: false,
            next_move_req: 0,
            hint_questions: HashMap::new(),
            hinted: HashSet::new(),
            space_dot_rects: HashMap::new(),
            pin_slot_rect: None,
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
            closed: vec![],
            closed_seq: 0,
            shelf_time: Default::default(),
            saver: None,
            jar_map: Default::default(),
            jar_map_version: 0,
            suggester: None,
            dirty: false,
            quitting: false,
            reload_files: false,
            engine_live: false,
            engine,
            bar_window: None,
            bar_overlay: crate::overlay::BarOverlayState::default(),
            overlay_idle_since: [f64::INFINITY; crate::Overlay::ALL.len()],
            overlay_open_started: [None; crate::Overlay::ALL.len()],
            drag_window: None,
            hover_window: None,
            toast_window: None,
            peek_window: None,
            drag_overlay_shown: false,
            drag_overlay_attached: false,
            hover_overlay_shown: false,
            hover_overlay_attached: false,
            drag_excluded: false,
            hover_excluded: false,
            scheme: None,
            extensions: vec![],
            known_extensions: HashMap::new(),
            known_extension_access: HashMap::new(),
            unpacked_extensions: vec![],
            everywhere_extensions: Default::default(),
            ext_mirror: Default::default(),
            ext_manager: Default::default(),
            ext_bridge: Default::default(),
            history_sweeps: Default::default(),
            history_expiry: Default::default(),
            renaming: None,
            renaming_dead: TextEdit::new(""),
            renaming_focused: false,
            creating_space: None,
            creating_space_dead: TextEdit::new(""),
            creating_space_empty_tried: false,
            bar_inline: false,
            keymap: Default::default(),
            popover: None,
            popover_from: None,
            downloads: vec![],
            download_confirmed: HashMap::new(),
            download_pending: HashMap::new(),
            download_jars: HashMap::new(),
            transient_download_tabs: HashSet::new(),
            downloads_drawer: Default::default(),
            extension_icons: HashMap::new(),
            known_extension_icons: HashMap::new(),
            extension_buttons: HashMap::new(),
            ext_dock: crate::extensions::Dock::default(),
            saved_window: None,
            window_seen: None,
            private_pages: 0,
            end_armed: None,
            config_opened_at: None,
            private_info_open: false,
            appearance: Default::default(),
            space_name_rect: None,
            settings,
            history_ui: Default::default(),
            history_drag: vec![],
            drag_tabs: vec![],
            site_info: None,
            site_info_req: 0,
            welcome: Default::default(),
            bookmark_import: Default::default(),
            open_menu: Default::default(),
            spaces_footer: Default::default(),
            space_swipe: Default::default(),
            tab_selection: Default::default(),
            sidebar_keys: Default::default(),
            tab_numbers: Default::default(),
            peek: Default::default(),
            full_screen: Default::default(),
            full_screen_scene: false,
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

    /// True when `id`'s page failed to load or crashed (has an active recovery state).
    pub fn is_failed(&self, id: TabId) -> bool {
        self.recovery.contains_key(&id)
    }

    /// True when `id` currently owns a live Chromium page (or, when running headlessly with
    /// `engine_live == false`, is an open non-native tab so scenes and unit tests keep working).
    pub(crate) fn has_live_page(&self, id: TabId) -> bool {
        if self.is_native_tab(id) {
            return false;
        }
        if self.engine_live {
            self.created.contains(&id)
        } else {
            self.b.tab(id).is_some_and(|t| t.open)
        }
    }

    /// Forgets `id`'s failed load, now that it was sent somewhere else. A crash screen stays: the
    /// dead page is still there until another takes its place (`Event::Loaded`, or `Event::Url`
    /// with another address), and a download, an empty answer or Stop never brings one.
    pub(crate) fn leave_failed_load(&mut self, id: TabId) {
        if self.created.contains(&id) && self.recovery.get(&id).is_some_and(|r| r.kind == crate::recovery::RecoveryKind::Crashed) {
            return;
        }
        self.recovery.remove(&id);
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
        self.dismiss_for_teardown(crate::surfaces::Teardown::TabNavigate);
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

    /// Closes the custom-colour picker, the Space menu's or the one in Settings, and discards its draft,
    /// releasing mouse capture if a picker drag was in flight.
    pub fn close_appearance_picker(&mut self) {
        if self.appearance.close() | self.settings.picker.close() {
            self.engine.host(Host::PagesIgnoreMouse(false));
        }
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

    /// Lowercased hosts still referenced by non-private open, sleeping, pinned, kept, or archived
    /// tabs (including pinned/kept tabs' original `saved_url`). Used when pruning orphaned favicons
    /// so active/kept tabs and archived Spaces keep their icons.
    pub(crate) fn kept_icon_hosts(&self) -> HashSet<String> {
        let mut hosts = HashSet::new();
        let mut push = |u: &str| {
            if let Some(h) = url::host_str(u) {
                hosts.insert(h.to_ascii_lowercase());
            }
        };
        for (&id, tab) in &self.b.tabs {
            if self.b.is_private(id) {
                continue;
            }
            push(&tab.url);
            if let Some(saved) = &tab.saved_url {
                push(saved);
            }
        }
        let mut push_archived = |t: &lointain_core::ArchivedTab| {
            push(&t.url);
            if let Some(saved) = &t.saved_url {
                push(saved);
            }
        };
        for sp in &self.b.archived {
            for t in sp.pinned.iter().chain(&sp.kept).chain(&sp.tabs).chain(sp.folders.iter().flat_map(|f| &f.tabs)) {
                push_archived(t);
            }
        }
        for entry in &self.b.archived_folders {
            for t in &entry.folder.tabs {
                push_archived(t);
            }
        }
        hosts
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
        self.claim_held();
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
        let in_private = self.b.in_private();
        if let Some(expected) = self.current_file_problem_text()
            && self.toast.active_for(in_private).is_some_and(|t| {
                t.source == lointain_core::toast::ToastSource::Config && t.message == expected
            })
        {
            self.file_problem_dismissed = true;
        }
        let changed = self.toast.dismiss_for(in_private);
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
                        self.engine.send(Command::Reload(*tab));
                    }
                }
            }
            lointain_core::toast::ToastAction::OpenConfig => {
                self.dismiss_toast();
                self.run(Action::OpenConfig, tx);
            }
            lointain_core::toast::ToastAction::OpenSettings => {
                // Its one toast is about the tabs kept awake.
                self.dismiss_toast();
                self.open_settings_section(crate::settings::Section::Tabs);
                tx.animated();
            }
            lointain_core::toast::ToastAction::OpenInSpace { space, url } => {
                self.dismiss_toast();
                self.open_in_space(lointain_core::SpaceId(*space), url, tx);
            }
            lointain_core::toast::ToastAction::ReadAnswer(folder) => {
                crate::agent_task::open_answer(self, lointain_core::FolderId(*folder), tx);
            }
            lointain_core::toast::ToastAction::AlwaysUse(agent) => crate::settings::set_agent_program(self, agent.key()),
            lointain_core::toast::ToastAction::CopyAnswer(folder) => {
                crate::agent_task::seen(self, lointain_core::FolderId(*folder));
                self.copy_answer(lointain_core::FolderId(*folder), tx);
            }
            lointain_core::toast::ToastAction::ShowQuestion(folder) => {
                self.dismiss_toast();
                crate::agent_rows::show(self, lointain_core::FolderId(*folder), tx);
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
    /// Steps the sidebar animation from the frame clock. True while it moves. Under Reduce Motion
    /// it is there, or gone, at once.
    pub fn step_sidebar(&mut self, clock: f64, reduced_motion: bool) -> bool {
        let target = if self.sidebar { 1.0 } else { 0.0 };
        if self.sidebar_anim.is_none() {
            if (self.sidebar_shown - target).abs() < 1e-3 {
                self.sidebar_speed.0 = 0.0;
                return false;
            }
            self.sidebar_anim = Some((f64::NAN, self.sidebar_shown));
            self.sidebar_speed.1 = self.sidebar_speed.0;
            crate::page_ground::ask(self);
        }
        let (start, from) = self.sidebar_anim.as_mut().expect("set above");
        if start.is_nan() {
            *start = clock;
        }
        let dur = f64::from(self.theme.motion.sidebar.max(0.01));
        let at = ((clock - *start) / dur).clamp(0.0, 1.0) as f32;
        (self.sidebar_shown, self.sidebar_speed.0) = crate::motion::travel(*from, target, self.sidebar_speed.1, dur as f32, at);
        // Under a point from its place it is there: Rune does not report so small a last step.
        if reduced_motion || at >= 1.0 || (at > 0.5 && (self.sidebar_shown - target).abs() < 0.003) {
            (self.sidebar_shown, self.sidebar_speed.0) = (target, 0.0);
            self.sidebar_anim = None;
        }
        true
    }
}

#[cfg(test)]
mod sidebar_tests {
    use super::State;

    #[test]
    fn the_sidebar_slides_out_turns_back_without_a_jolt_and_stops() {
        let mut s = State::demo();
        let d = s.theme.motion.sidebar as f64;
        assert_eq!(s.sidebar_shown, 1.0);
        s.sidebar = false;
        assert!(s.step_sidebar(10.0, false)); // stamps the start
        assert!(s.step_sidebar(10.0 + d * 0.3, false));
        let (mid, going) = (s.sidebar_shown, s.sidebar_speed.0);
        assert!(mid > 0.1 && mid < 0.9 && going < -1.0, "on its way: {mid} {going}");
        // Turn back mid-way: from where it is, still going the way it went, and slowing.
        s.sidebar = true;
        s.sidebar_anim = None;
        assert!(s.step_sidebar(20.0, false));
        assert!((s.sidebar_shown - mid).abs() < 1e-6 && (s.sidebar_speed.0 - going).abs() < 1e-3);
        assert!(s.step_sidebar(20.004, false));
        assert!(s.sidebar_speed.0 > going);
        assert!(s.step_sidebar(20.0 + d, false));
        assert_eq!(s.sidebar_shown, 1.0, "there on time, with nothing left to creep");
        assert!(!s.step_sidebar(30.0, false), "settled: no more frames asked for");
    }

    /// At 60 frames a second a slide that went half its way in three of them was seen as a jump.
    #[test]
    fn no_frame_of_the_slide_takes_more_than_a_tenth_of_the_way() {
        let mut s = State::demo();
        s.sidebar = false;
        let (mut at, mut was, mut most) = (10.0, 1.0_f32, 0.0_f32);
        while s.step_sidebar(at, false) {
            most = most.max(was - s.sidebar_shown);
            assert!(s.sidebar_shown <= was, "one way");
            (was, at) = (s.sidebar_shown, at + 1.0 / 60.0);
        }
        assert!(most < 0.1, "{most}");
    }

    #[test]
    fn under_reduce_motion_the_sidebar_is_there_or_gone_at_once() {
        let mut s = State::demo();
        s.sidebar = false;
        assert!(s.step_sidebar(10.0, true));
        assert_eq!((s.sidebar_shown, s.sidebar_anim), (0.0, None));
        assert!(!s.step_sidebar(10.1, true));
    }
}
