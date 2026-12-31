//! Single source of truth for every Lointain settings parameter (`config.toml`) and bindable
//! keyboard shortcut (`keys.toml`). Shared by the native Settings tab, the `lointain` CLI, and
//! the command bar so all three surfaces expose the exact same keys, validation, and defaults.

use crate::commands::Action;
use crate::config::{Config, Suggest};
use crate::config_edit::{TomlValue, validate_search_url};
use crate::keys::{BINDINGS, Chord, Key};

/// The page of Settings a parameter is on. The bar and the CLI group their lists by the same names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingSection {
    General,
    Look,
    Search,
    Tabs,
    Spaces,
    Agent,
    Extensions,
    Ai,
}

impl SettingSection {
    /// Its name in an address: `lointain://settings/<id>`.
    pub fn id(self) -> &'static str {
        match self {
            SettingSection::General => "general",
            SettingSection::Look => "look",
            SettingSection::Search => "search",
            SettingSection::Tabs => "tabs",
            SettingSection::Spaces => "spaces",
            SettingSection::Agent => "agent",
            SettingSection::Extensions => "extensions",
            SettingSection::Ai => "ai",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            SettingSection::General => "General",
            SettingSection::Look => "Look",
            SettingSection::Search => "Search",
            SettingSection::Tabs => "Tabs",
            SettingSection::Spaces => "Spaces and logins",
            SettingSection::Agent => "Agent",
            SettingSection::Extensions => "Extensions",
            SettingSection::Ai => "AI",
        }
    }

    /// The title as a heading over a group of rows.
    pub fn group_label(self) -> &'static str {
        match self {
            SettingSection::General => "GENERAL",
            SettingSection::Look => "LOOK",
            SettingSection::Search => "SEARCH",
            SettingSection::Tabs => "TABS",
            SettingSection::Spaces => "SPACES AND LOGINS",
            SettingSection::Agent => "AGENT",
            SettingSection::Extensions => "EXTENSIONS",
            SettingSection::Ai => "AI",
        }
    }
}

/// The switch for settings nothing uses yet. A section named here stays in [`SETTINGS`], so
/// config.toml still loads its keys, checks them and keeps their values, but no surface offers it:
/// Settings, its search, the bar and the CLI's list go through [`offered`]. Take a section out of
/// this line to bring it back everywhere.
///
/// `Ai`: hidden until the in-browser agent reads the provider, model and endpoint.
pub const HIDDEN_SECTIONS: &[SettingSection] = &[SettingSection::Ai];

impl SettingSection {
    /// Whether Settings, the bar and the CLI show this section ([`HIDDEN_SECTIONS`]).
    pub fn offered(self) -> bool {
        !HIDDEN_SECTIONS.contains(&self)
    }
}

/// The settings every surface lists, in display order: [`SETTINGS`] without [`HIDDEN_SECTIONS`].
pub fn offered() -> impl Iterator<Item = &'static SettingSpec> {
    SETTINGS.iter().filter(|s| s.section.offered())
}

/// A key written to config.toml: its table, its field and its value.
pub type ConfigEdit = (Option<&'static str>, &'static str, TomlValue);

/// Disk edits for "Reset settings to defaults": every offered setting except `extensions`, with
/// zero `Config` clone. Hidden settings and `extensions` stay untouched.
pub fn default_reset_edits() -> Vec<ConfigEdit> {
    let def = Config::default();
    offered()
        .filter(|s| s.id != SettingId::Extensions)
        .map(|spec| (spec.table, spec.field, value_of(&def, spec)))
        .collect()
}

/// Key/value pairs for "Reset settings to defaults" (every offered setting except `extensions`),
/// with zero `Config` clone.
pub fn default_reset_pairs() -> Vec<(&'static str, TomlValue)> {
    let def = Config::default();
    offered()
        .filter(|s| s.id != SettingId::Extensions)
        .map(|spec| (spec.key, value_of(&def, spec)))
        .collect()
}

/// Typed identifier for every parameter in [`SETTINGS`]. Matching on `SettingId` lets `value_of`
/// and `settings_events::reduce` fail to compile if a new setting is added without handling it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingId {
    DownloadsFolder,
    DownloadsSidebar,
    DownloadsPreviewPdfs,
    HistoryKeepDays,
    SavePasswords,
    Transparency,
    PagesScheme,
    TextSize,
    IconLabels,
    SidebarSide,
    SidebarVisible,
    SearchName,
    SearchUrl,
    SearchSuggest,
    RestoreSession,
    TabsSleepAfter,
    TabsMaxAwake,
    ShelfKeepDays,
    SidebarSwipeSpaces,
    AgentsAsk,
    AgentsProgram,
    SidebarExtensions,
    SidebarExtensionOpen,
    SidebarPopup,
    SidebarPinnedExtensions,
    Extensions,
    AiProvider,
    AiModel,
    AiEndpoint,
}

/// Value domain and validation rules for a `Config` parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingKind {
    Bool,
    /// Fixed set of `(canonical_value, human_label)` choices.
    Enum(&'static [(&'static str, &'static str)]),
    /// Free-text string (empty allowed).
    Text { placeholder: &'static str },
    /// Non-empty free-text string.
    NonEmptyText { placeholder: &'static str },
    /// Search URL template containing `{}` with `http://` or `https://`.
    SearchUrl,
    /// `auto` / `true`, `off` / `false` / `""`, or a search URL template containing `{}`.
    Suggest,
    /// Local folder path (non-empty; if starting with `~`, must be `~` or `~/...`).
    DownloadsFolder,
    /// Optional HTTP(S) endpoint URL (empty allowed).
    EndpointUrl,
    /// String array (e.g. unpacked `extensions`; empty allowed).
    StringList {
        max_item_len: usize,
        dedupe_ci: bool,
        item_noun: &'static str,
    },
    /// Whole minutes, with the `(minutes, label)` choices the pickers offer. Any whole number is
    /// valid (the file and the CLI take one freely); 0 means never.
    Minutes(&'static [(u32, &'static str)]),
    /// Whole tab count, with the `(count, label)` choices the pickers offer. Any whole number is
    /// valid; 0 means no limit.
    Count(&'static [(u32, &'static str)]),
    /// Whole days, with the `(days, label)` choices the pickers offer and the word for 0 ("Never"
    /// deleted, or kept "Forever"). Any whole number is valid.
    Days(&'static [(u32, &'static str)], &'static str),
}

/// Metadata and validation specification for one `config.toml` parameter.
#[derive(Clone, Copy, Debug)]
pub struct SettingSpec {
    pub id: SettingId,
    pub key: &'static str,
    pub table: Option<&'static str>,
    pub field: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub keywords: &'static str,
    pub section: SettingSection,
    pub kind: SettingKind,
}

pub const TRANSPARENCY_CHOICES: &[(&str, &str)] = &[
    ("none", "None"),
    ("low", "Low"),
    ("medium", "Medium"),
    ("high", "High"),
];

pub const PAGE_SCHEME_CHOICES: &[(&str, &str)] = &[
    ("system", "System"),
    ("light", "Light"),
    ("dark", "Dark"),
];

pub const TEXT_SIZE_CHOICES: &[(&str, &str)] = &[
    ("default", "Default"),
    ("large", "Large"),
    ("largest", "Largest"),
];

pub const SIDEBAR_SIDE_CHOICES: &[(&str, &str)] = &[
    ("left", "Left"),
    ("right", "Right"),
];

pub const SIDEBAR_EXTENSION_OPEN_CHOICES: &[(&str, &str)] = &[
    ("popover", "Popup over page"),
    ("tab", "Full tab"),
];

pub const SIDEBAR_POPUP_CHOICES: &[(&str, &str)] = &[
    ("right", "Top right"),
    ("left", "Top left"),
];

/// `agent_program::pick` says what each means.
pub const AGENT_PROGRAM_CHOICES: &[(&str, &str)] = &[
    ("claude", "Claude Code"),
    ("codex", "Codex"),
];

pub const AI_PROVIDER_CHOICES: &[(&str, &str)] = &[
    ("", "None"),
    ("openrouter", "OpenRouter"),
    ("chatgpt", "ChatGPT"),
    ("ollama", "Ollama"),
];

/// The choices Settings and the command bar offer for `tabs.sleep_after`, in minutes.
pub const SLEEP_AFTER_CHOICES: &[(u32, &str)] = &[
    (0, "Never"),
    (30, "30 min"),
    (60, "1 h"),
    (120, "2 h"),
    (240, "4 h"),
    (720, "12 h"),
];

/// The choices Settings and the command bar offer for `tabs.max_awake` (0 = no limit).
pub const MAX_AWAKE_CHOICES: &[(u32, &str)] = &[
    (0, "No limit"),
    (3, "3 tabs"),
    (5, "5 tabs"),
    (8, "8 tabs"),
    (12, "12 tabs"),
];

/// A count of awake tabs as people say it: "No limit" for 0, "1 tab", "5 tabs".
pub fn max_awake_label(count: u32) -> String {
    match count {
        0 => "No limit".into(),
        1 => "1 tab".into(),
        n => format!("{n} tabs"),
    }
}

/// Maximum accepted value for `tabs.max_awake` (0 = no limit).
pub const MAX_AWAKE_CEILING: u32 = 1000;

/// Parses a human-friendly awake-tab cap ("0", "no limit", "unlimited", "5", "5 tabs").
pub fn parse_max_awake(raw: &str) -> Option<u32> {
    let t = raw.trim().to_ascii_lowercase();
    if t.is_empty() {
        return None;
    }
    if matches!(t.as_str(), "no limit" | "unlimited" | "none" | "off" | "0") {
        return Some(0);
    }
    let num = t.strip_suffix("tabs").or_else(|| t.strip_suffix("tab")).unwrap_or(&t).trim();
    num.parse::<u32>().ok().filter(|&n| n <= MAX_AWAKE_CEILING)
}

/// A count of minutes as people say it: "Never" for 0, "45 min", "2 h", "1 h 30 min". The
/// choices' own labels read the same, so a value from the file shows truthfully beside them.
pub fn minutes_label(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, 0) => "Never".into(),
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// Minutes from what a person types: a whole number of minutes (`90`), `never` or `off` (0), or
/// a number with a unit (`30 min`, `2 h`, `1 d`). `None` for anything else.
pub fn parse_minutes(raw: &str) -> Option<u32> {
    let t = raw.trim().to_ascii_lowercase();
    if matches!(t.as_str(), "never" | "off") {
        return Some(0);
    }
    let digits = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
    let n: u32 = t[..digits].parse().ok()?;
    match t[digits..].trim() {
        "" | "m" | "min" | "mins" | "minute" | "minutes" => Some(n),
        "h" | "hr" | "hrs" | "hour" | "hours" => n.checked_mul(60),
        "d" | "day" | "days" => n.checked_mul(1440),
        _ => None,
    }
}

/// The choices Settings and the command bar offer for `shelf.keep_days`, in days.
pub const KEEP_DAYS_CHOICES: &[(u32, &str)] = &[
    (0, "Never"),
    (7, "7 days"),
    (30, "30 days"),
    (90, "90 days"),
    (365, "1 year"),
];

/// The choices Settings and the command bar offer for `history.keep_days`, in days.
pub const KEEP_HISTORY_CHOICES: &[(u32, &str)] = &[
    (30, "30 days"),
    (90, "90 days"),
    (180, "6 months"),
    (365, "1 year"),
    (0, "Forever"),
];

/// A count of days as people say it: `zero` for 0, "1 day", "30 days", "6 months", "1 year".
pub fn days_label(days: u32, zero: &str) -> String {
    match days {
        0 => zero.into(),
        1 => "1 day".into(),
        180 => "6 months".into(),
        365 => "1 year".into(),
        n => format!("{n} days"),
    }
}

/// Days from what a person types: a whole number of days (`30`), `zero` (0; `off` too where that
/// is "Never"), or a number with a unit (`30 days`, `2 weeks`, `6 months`, `1 year`). `None` for
/// anything else: "never" does not say how long to keep something.
pub fn parse_days(raw: &str, zero: &str) -> Option<u32> {
    let t = raw.trim().to_ascii_lowercase();
    if t.eq_ignore_ascii_case(zero) || (zero == "Never" && t == "off") {
        return Some(0);
    }
    let digits = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
    let n: u32 = t[..digits].parse().ok()?;
    match t[digits..].trim() {
        "" | "d" | "day" | "days" => Some(n),
        "w" | "week" | "weeks" => n.checked_mul(7),
        // Twelve are a year, not 360 days.
        "month" | "months" => (n / 12).checked_mul(365)?.checked_add(n % 12 * 30),
        "y" | "year" | "years" => n.checked_mul(365),
        _ => None,
    }
}

/// Every `Config` parameter in Lointain, in display order.
/// Tested exhaustively against `Config::default()` so no field can be added without registering it.
pub const SETTINGS: &[SettingSpec] = &[
    SettingSpec {
        id: SettingId::DownloadsFolder,
        key: "downloads.folder",
        table: Some("downloads"),
        field: "folder",
        title: "Download folder",
        description: "Folder where downloaded files are saved automatically",
        keywords: "downloads directory path save files",
        section: SettingSection::General,
        kind: SettingKind::DownloadsFolder,
    },
    SettingSpec {
        id: SettingId::DownloadsSidebar,
        key: "downloads.sidebar",
        table: Some("downloads"),
        field: "sidebar",
        title: "Show downloads in sidebar",
        description: "Show active and recent download cards at the foot of the sidebar",
        keywords: "downloads cards sidebar tray",
        section: SettingSection::General,
        kind: SettingKind::Bool,
    },
    SettingSpec {
        id: SettingId::DownloadsPreviewPdfs,
        key: "downloads.preview_pdfs",
        table: Some("downloads"),
        field: "preview_pdfs",
        title: "Open saved PDFs in Lointain",
        description: "Open local and downloaded PDFs in Lointain tabs instead of Preview.app",
        keywords: "pdf viewer preview downloads files",
        section: SettingSection::General,
        kind: SettingKind::Bool,
    },
    SettingSpec {
        id: SettingId::HistoryKeepDays,
        key: "history.keep_days",
        table: Some("history"),
        field: "keep_days",
        title: "Keep history for",
        description: "Older visits are deleted for good, at the next start or about a day later",
        keywords: "history visits pages delete expire old retention privacy days months year forever",
        section: SettingSection::General,
        kind: SettingKind::Days(KEEP_HISTORY_CHOICES, "Forever"),
    },
    SettingSpec {
        id: SettingId::Transparency,
        key: "transparency",
        table: None,
        field: "transparency",
        title: "Window transparency",
        description: "How much shows through the frame and right-click menus",
        keywords: "glass translucent opacity blur frame appearance",
        section: SettingSection::Look,
        kind: SettingKind::Enum(TRANSPARENCY_CHOICES),
    },
    SettingSpec {
        id: SettingId::PagesScheme,
        key: "pages.scheme",
        table: Some("pages"),
        field: "scheme",
        title: "Light or dark",
        description: "Light or dark for Lointain and websites, or as your Mac is",
        keywords: "dark mode light mode night system mac theme page colour color scheme appearance websites window",
        section: SettingSection::Look,
        kind: SettingKind::Enum(PAGE_SCHEME_CHOICES),
    },
    SettingSpec {
        id: SettingId::TextSize,
        key: "text_size",
        table: None,
        field: "text_size",
        title: "Text size",
        description: "How large Lointain's own text is. Websites keep their size",
        keywords: "font bigger larger smaller zoom enlarge read reading accessibility type letters interface",
        section: SettingSection::Look,
        kind: SettingKind::Enum(TEXT_SIZE_CHOICES),
    },
    SettingSpec {
        id: SettingId::IconLabels,
        key: "icon_labels",
        table: None,
        field: "icon_labels",
        title: "Show icon labels",
        description: "Show short text captions on icon pickers in Settings and Welcome",
        keywords: "captions text accessibility labels icons",
        section: SettingSection::Look,
        kind: SettingKind::Bool,
    },
    SettingSpec {
        id: SettingId::SidebarSide,
        key: "sidebar.side",
        table: Some("sidebar"),
        field: "side",
        title: "Sidebar side",
        description: "Place the sidebar on the left or right edge of the window",
        keywords: "sidebar position edge left right",
        section: SettingSection::Look,
        kind: SettingKind::Enum(SIDEBAR_SIDE_CHOICES),
    },
    SettingSpec {
        id: SettingId::SidebarVisible,
        key: "sidebar.visible",
        table: Some("sidebar"),
        field: "visible",
        title: "Show sidebar on launch",
        description: "Whether the sidebar starts visible when Lointain opens",
        keywords: "sidebar launch startup visible collapse hide",
        section: SettingSection::Look,
        kind: SettingKind::Bool,
    },
    SettingSpec {
        id: SettingId::SearchName,
        key: "search.name",
        table: Some("search"),
        field: "name",
        title: "Search engine name",
        description: "Label shown for your default search engine",
        keywords: "search engine preset duckduckgo google kagi brave perplexity startpage",
        section: SettingSection::Search,
        kind: SettingKind::NonEmptyText { placeholder: "DuckDuckGo" },
    },
    SettingSpec {
        id: SettingId::SearchUrl,
        key: "search.url",
        table: Some("search"),
        field: "url",
        title: "Search engine URL",
        description: "Where a search goes, with {} for your words",
        keywords: "search engine url query template custom",
        section: SettingSection::Search,
        kind: SettingKind::SearchUrl,
    },
    SettingSpec {
        id: SettingId::SearchSuggest,
        key: "search.suggest",
        table: Some("search"),
        field: "suggest",
        title: "Search suggestions",
        description: "Searches offered in the command bar as you type",
        keywords: "autocomplete autosuggest predictions search suggestions",
        section: SettingSection::Search,
        kind: SettingKind::Suggest,
    },
    SettingSpec {
        id: SettingId::RestoreSession,
        key: "restore_session",
        table: None,
        field: "restore_session",
        title: "Restore previous session",
        description: "Bring back open tabs. Spaces, folders, pinned and kept tabs always return",
        keywords: "session startup reopen tabs history",
        section: SettingSection::Tabs,
        kind: SettingKind::Bool,
    },
    SettingSpec {
        id: SettingId::TabsSleepAfter,
        key: "tabs.sleep_after",
        table: Some("tabs"),
        field: "sleep_after",
        title: "Sleep tabs after",
        description: "How long a tab stays out of view before its page is let go",
        keywords: "sleeping tabs asleep unload discard suspend memory idle minutes never wake",
        section: SettingSection::Tabs,
        kind: SettingKind::Minutes(SLEEP_AFTER_CHOICES),
    },
    SettingSpec {
        id: SettingId::TabsMaxAwake,
        key: "tabs.max_awake",
        table: Some("tabs"),
        field: "max_awake",
        title: "Tabs kept awake",
        description: "Past this many, the tab you left longest ago goes to sleep",
        keywords: "awake tabs limit memory ram sleep cap unlimited",
        section: SettingSection::Tabs,
        kind: SettingKind::Count(MAX_AWAKE_CHOICES),
    },
    SettingSpec {
        id: SettingId::ShelfKeepDays,
        key: "shelf.keep_days",
        table: Some("shelf"),
        field: "keep_days",
        title: "Delete shelved items after",
        description: "What you let go is then deleted for good, a Space with its logins",
        keywords: "shelf shelved let go archive delete expire keep days weeks forever never folders spaces",
        section: SettingSection::Tabs,
        kind: SettingKind::Days(KEEP_DAYS_CHOICES, "Never"),
    },
    SettingSpec {
        id: SettingId::SidebarSwipeSpaces,
        key: "sidebar.swipe_spaces",
        table: Some("sidebar"),
        field: "swipe_spaces",
        title: "Swipe between Spaces",
        description: "Two fingers sideways on the sidebar go to the next or previous Space",
        keywords: "swipe gesture trackpad two fingers horizontal scroll switch spaces arc",
        section: SettingSection::Spaces,
        kind: SettingKind::Bool,
    },
    SettingSpec {
        id: SettingId::SavePasswords,
        key: "privacy.save_passwords",
        table: Some("privacy"),
        field: "save_passwords",
        title: "Offer to save passwords",
        description: "Kept in the Space you type them in. A password manager does it better",
        keywords: "passwords password manager save remember login credentials keychain chromium bitwarden 1password privacy",
        section: SettingSection::Spaces,
        kind: SettingKind::Bool,
    },
    SettingSpec {
        id: SettingId::AgentsAsk,
        key: "agents.ask",
        table: Some("agents"),
        field: "ask",
        title: "Ask your agent from the command bar",
        description: "⌥↵ hands it what you typed. It works in your Space, with your accounts there",
        keywords: "agent agents claude code ask task hand automate assistant option return",
        section: SettingSection::Agent,
        kind: SettingKind::Bool,
    },
    SettingSpec {
        id: SettingId::AgentsProgram,
        key: "agents.program",
        table: Some("agents"),
        field: "program",
        title: "Agent for your tasks",
        description: "The agent your tasks go to: Claude Code or Codex",
        keywords: "agent agents claude code codex openai anthropic chatgpt program which switch choose",
        section: SettingSection::Agent,
        kind: SettingKind::Enum(AGENT_PROGRAM_CHOICES),
    },
    SettingSpec {
        id: SettingId::SidebarExtensions,
        key: "sidebar.extensions",
        table: Some("sidebar"),
        field: "extensions",
        title: "Extension dock in sidebar",
        description: "Show installed extensions in a dock above the Spaces bar",
        keywords: "extensions toolbar dock tiles buttons icons sidebar pinned",
        section: SettingSection::Extensions,
        kind: SettingKind::Bool,
    },
    SettingSpec {
        id: SettingId::SidebarExtensionOpen,
        key: "sidebar.extension_open",
        table: Some("sidebar"),
        field: "extension_open",
        title: "Open extensions in",
        description: "A small popup over the page, or a full tab",
        keywords: "extension open tab page popover popup bitwarden",
        section: SettingSection::Extensions,
        kind: SettingKind::Enum(SIDEBAR_EXTENSION_OPEN_CHOICES),
    },
    SettingSpec {
        id: SettingId::SidebarPopup,
        key: "sidebar.popup",
        table: Some("sidebar"),
        field: "popup",
        title: "Extension popup corner",
        description: "Open extension popups at top right or top left of the page",
        keywords: "extension popover popup corner left right",
        section: SettingSection::Extensions,
        kind: SettingKind::Enum(SIDEBAR_POPUP_CHOICES),
    },
    SettingSpec {
        id: SettingId::SidebarPinnedExtensions,
        key: "sidebar.pinned_extensions",
        table: Some("sidebar"),
        field: "pinned_extensions",
        title: "Pinned dock extensions",
        description: "The extensions the dock shows, in order, by their ids",
        keywords: "extensions pin dock toolbar sidebar buttons",
        section: SettingSection::Extensions,
        kind: SettingKind::StringList {
            max_item_len: 64,
            dedupe_ci: true,
            item_noun: "extension",
        },
    },
    SettingSpec {
        id: SettingId::Extensions,
        key: "extensions",
        table: None,
        field: "extensions",
        title: "Unpacked extensions",
        description: "Folders loaded when Lointain starts. A change waits for the next start",
        keywords: "chrome extensions addons unpacked folders",
        section: SettingSection::Extensions,
        kind: SettingKind::StringList {
            max_item_len: 512,
            dedupe_ci: false,
            item_noun: "extension",
        },
    },
    SettingSpec {
        id: SettingId::AiProvider,
        key: "ai.provider",
        table: Some("ai"),
        field: "provider",
        title: "AI provider",
        description: "Active AI provider (none, openrouter, chatgpt, or ollama)",
        keywords: "ai assistant llm openrouter chatgpt ollama model",
        section: SettingSection::Ai,
        kind: SettingKind::Enum(AI_PROVIDER_CHOICES),
    },
    SettingSpec {
        id: SettingId::AiModel,
        key: "ai.model",
        table: Some("ai"),
        field: "model",
        title: "AI model",
        description: "Optional model identifier for the active AI provider",
        keywords: "ai llm model name",
        section: SettingSection::Ai,
        kind: SettingKind::Text { placeholder: "e.g. gpt-4o or llama3.2" },
    },
    SettingSpec {
        id: SettingId::AiEndpoint,
        key: "ai.endpoint",
        table: Some("ai"),
        field: "endpoint",
        title: "AI endpoint URL",
        description: "Optional local endpoint URL (e.g. http://127.0.0.1:11434)",
        keywords: "ai ollama endpoint url server local",
        section: SettingSection::Ai,
        kind: SettingKind::EndpointUrl,
    },
];

/// Looks up a setting specification by its canonical dot-key (case-insensitive).
pub fn find(key: &str) -> Option<&'static SettingSpec> {
    let k = key.trim();
    SETTINGS.iter().find(|s| s.key.eq_ignore_ascii_case(k))
}

/// The error for a key no setting has.
pub fn unknown_key(key: &str) -> String {
    format!("unknown config key '{key}'. Run `lointain config list` to see all {} keys.", offered().count())
}

/// Parses and validates a string assignment for `key`, returning the spec and typed `TomlValue`.
pub fn parse_assignment(key: &str, raw: &str) -> Result<(&'static SettingSpec, TomlValue), String> {
    let spec = find(key).ok_or_else(|| unknown_key(key))?;
    let val = parse_value(spec, raw)?;
    Ok((spec, val))
}

/// Validates and canonicalizes a typed [`TomlValue`] against `spec.kind`.
/// Single source of truth used by both [`parse_value`] and `settings_events::reduce`.
pub fn validate_toml_value(spec: &SettingSpec, val: &TomlValue) -> Result<TomlValue, String> {
    match (spec.kind, val) {
        (SettingKind::Bool, TomlValue::Bool(b)) => Ok(TomlValue::Bool(*b)),
        (SettingKind::Enum(choices), TomlValue::Str(raw)) => {
            let trimmed = raw.trim();
            let lower = trimmed.to_ascii_lowercase();
            // Accept "none" as an alias for empty string when "" is a valid choice (e.g. ai.provider).
            if lower == "none" && choices.iter().any(|(c, _)| c.is_empty()) {
                return Ok(TomlValue::Str(String::new()));
            }
            if let Some((canon, _)) = choices.iter().find(|(c, _)| c.eq_ignore_ascii_case(&lower)) {
                return Ok(TomlValue::Str((*canon).to_string()));
            }
            let allowed: Vec<&str> = choices
                .iter()
                .map(|(c, _)| if c.is_empty() { "none" } else { *c })
                .collect();
            Err(format!("invalid value '{raw}' for '{}' (expected one of: {})", spec.key, allowed.join(", ")))
        }
        (SettingKind::Text { .. }, TomlValue::Str(raw)) => Ok(TomlValue::Str(raw.trim().to_string())),
        (SettingKind::NonEmptyText { .. }, TomlValue::Str(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(format!("'{}' cannot be empty", spec.key));
            }
            Ok(TomlValue::Str(trimmed.to_string()))
        }
        (SettingKind::SearchUrl, TomlValue::Str(raw)) => {
            let trimmed = raw.trim();
            validate_search_url(trimmed).map_err(str::to_string)?;
            Ok(TomlValue::Str(trimmed.to_string()))
        }
        (SettingKind::Suggest, TomlValue::Bool(b)) => Ok(TomlValue::Bool(*b)),
        (SettingKind::Suggest, TomlValue::Str(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(TomlValue::Bool(false));
            }
            validate_search_url(trimmed).map_err(|e| format!("invalid search.suggest value: {e} (or use 'auto' / 'off')"))?;
            Ok(TomlValue::Str(trimmed.to_string()))
        }
        (SettingKind::DownloadsFolder, TomlValue::Str(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err("download folder cannot be empty".into());
            }
            if trimmed.starts_with('~') && trimmed != "~" && !trimmed.starts_with("~/") {
                return Err("use ~/ for your home folder, such as ~/Downloads".into());
            }
            Ok(TomlValue::Str(trimmed.to_string()))
        }
        (SettingKind::EndpointUrl, TomlValue::Str(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(TomlValue::Str(String::new()));
            }
            if trimmed.chars().any(char::is_whitespace) {
                return Err("endpoint URL cannot contain spaces".into());
            }
            let lower = trimmed.to_ascii_lowercase();
            if !lower.starts_with("http://") && !lower.starts_with("https://") {
                return Err("endpoint URL must start with http:// or https://".into());
            }
            Ok(TomlValue::Str(trimmed.to_string()))
        }
        (SettingKind::StringList { max_item_len, dedupe_ci, item_noun }, TomlValue::StrArray(raw_items)) => {
            let items: Vec<String> = raw_items.iter().map(|s| s.trim().to_string()).collect();
            let mut seen: Vec<String> = Vec::with_capacity(items.len());
            for item in &items {
                if item.is_empty() {
                    return Err(format!("{item_noun} name cannot be empty"));
                }
                if item.chars().count() > max_item_len {
                    return Err(format!("{item_noun} \"{item}\" must be {max_item_len} characters or fewer"));
                }
                if dedupe_ci {
                    let low = item.to_ascii_lowercase();
                    if seen.contains(&low) {
                        return Err(format!("duplicate {item_noun} \"{item}\""));
                    }
                    seen.push(low);
                }
            }
            Ok(TomlValue::StrArray(items))
        }
        (SettingKind::Minutes(_) | SettingKind::Days(_, _), TomlValue::Int(n)) => Ok(TomlValue::Int(*n)),
        (SettingKind::Count(_), TomlValue::Int(n)) => {
            if *n > MAX_AWAKE_CEILING {
                return Err(format!("invalid value '{n}' for '{}' (expected 0..={MAX_AWAKE_CEILING} tabs, or 'no limit')", spec.key));
            }
            Ok(TomlValue::Int(*n))
        }
        _ => Err(format!("type mismatch applying value to '{}'", spec.key)),
    }
}

/// Parses and validates `raw` according to `spec.kind`.
pub fn parse_value(spec: &SettingSpec, raw: &str) -> Result<TomlValue, String> {
    let trimmed = raw.trim();
    let parsed = match spec.kind {
        SettingKind::Bool => TomlValue::Bool(parse_bool(spec.key, trimmed)?),
        // A choice by the name it has on screen too: "Full tab" is `tab`.
        SettingKind::Enum(choices) => {
            let named = choices.iter().find(|(_, label)| label.eq_ignore_ascii_case(trimmed));
            TomlValue::Str(named.map_or(raw, |(canon, _)| *canon).to_string())
        }
        SettingKind::Text { .. }
        | SettingKind::NonEmptyText { .. }
        | SettingKind::SearchUrl
        | SettingKind::DownloadsFolder
        | SettingKind::EndpointUrl => TomlValue::Str(raw.to_string()),
        SettingKind::Suggest => match trimmed.to_ascii_lowercase().as_str() {
            "auto" | "true" | "on" | "yes" | "1" => TomlValue::Bool(true),
            "off" | "false" | "no" | "0" | "" => TomlValue::Bool(false),
            _ => TomlValue::Str(trimmed.to_string()),
        },
        SettingKind::StringList { .. } => TomlValue::StrArray(parse_string_list(trimmed)?),
        SettingKind::Minutes(_) => {
            let n = parse_minutes(trimmed).ok_or_else(|| {
                format!("invalid value '{raw}' for '{}' (expected whole minutes, such as 120, or 'never')", spec.key)
            })?;
            TomlValue::Int(n)
        }
        SettingKind::Days(_, zero) => {
            let n = parse_days(trimmed, zero).ok_or_else(|| {
                format!("invalid value '{raw}' for '{}' (expected whole days, such as 30, or '{}')", spec.key, zero.to_lowercase())
            })?;
            TomlValue::Int(n)
        }
        SettingKind::Count(_) => {
            let n = parse_max_awake(trimmed).ok_or_else(|| {
                format!("invalid value '{raw}' for '{}' (expected 0..={MAX_AWAKE_CEILING} tabs, or 'no limit')", spec.key)
            })?;
            TomlValue::Int(n)
        }
    };
    validate_toml_value(spec, &parsed)
}

fn parse_bool(key: &str, v: &str) -> Result<bool, String> {
    match v.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => Err(format!("expected boolean (true/false) for '{key}', got '{v}'")),
    }
}

/// Parses a string list from either a JSON array (`["Personal", "Work"]`) or comma-separated values
/// (`Personal, Work`). Empty input or `[]` yields an empty vector.
fn parse_string_list(raw: &str) -> Result<Vec<String>, String> {
    let t = raw.trim();
    if t.is_empty() {
        return Ok(vec![]);
    }
    if t.starts_with('[') {
        let parsed: Vec<String> = serde_json::from_str(t)
            .map_err(|e| format!("invalid JSON string array: {e}"))?;
        return Ok(parsed.into_iter().map(|s| s.trim().to_string()).collect());
    }
    Ok(t.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
}

/// Returns the default `TomlValue` for `spec` from `Config::default()`.
pub fn default_value(spec: &SettingSpec) -> TomlValue {
    let def = Config::default();
    value_of(&def, spec)
}

/// Extracts the current `TomlValue` of `spec` from `cfg`.
pub fn value_of(cfg: &Config, spec: &SettingSpec) -> TomlValue {
    match spec.id {
        SettingId::Transparency => TomlValue::Str(cfg.transparency.clone()),
        SettingId::TextSize => TomlValue::Str(cfg.text_size.clone()),
        SettingId::Extensions => TomlValue::StrArray(cfg.extensions.clone()),
        SettingId::RestoreSession => TomlValue::Bool(cfg.restore_session),
        SettingId::IconLabels => TomlValue::Bool(cfg.icon_labels),
        SettingId::AgentsAsk => TomlValue::Bool(cfg.agents.ask),
        SettingId::AgentsProgram => TomlValue::Str(cfg.agents.program.clone()),
        SettingId::SearchName => TomlValue::Str(cfg.search.name.clone()),
        SettingId::SearchUrl => TomlValue::Str(cfg.search.url.clone()),
        SettingId::SearchSuggest => match &cfg.search.suggest {
            Suggest::Auto => TomlValue::Bool(true),
            Suggest::Off => TomlValue::Bool(false),
            Suggest::Url(u) => TomlValue::Str(u.clone()),
        },
        SettingId::SidebarSide => TomlValue::Str(cfg.sidebar.side.clone()),
        SettingId::SidebarVisible => TomlValue::Bool(cfg.sidebar.visible),
        SettingId::SidebarExtensions => TomlValue::Bool(cfg.sidebar.extensions),
        SettingId::SidebarSwipeSpaces => TomlValue::Bool(cfg.sidebar.swipe_spaces),
        SettingId::SidebarExtensionOpen => TomlValue::Str(cfg.sidebar.extension_open.clone()),
        SettingId::SidebarPopup => TomlValue::Str(cfg.sidebar.popup.clone()),
        SettingId::SidebarPinnedExtensions => TomlValue::StrArray(cfg.sidebar.pinned_extensions.clone()),
        SettingId::PagesScheme => TomlValue::Str(cfg.pages.scheme.clone()),
        SettingId::DownloadsFolder => TomlValue::Str(cfg.downloads.folder.clone()),
        SettingId::DownloadsSidebar => TomlValue::Bool(cfg.downloads.sidebar),
        SettingId::DownloadsPreviewPdfs => TomlValue::Bool(cfg.downloads.preview_pdfs),
        SettingId::AiProvider => TomlValue::Str(cfg.ai.provider.clone()),
        SettingId::AiModel => TomlValue::Str(cfg.ai.model.clone()),
        SettingId::AiEndpoint => TomlValue::Str(cfg.ai.endpoint.clone()),
        SettingId::TabsSleepAfter => TomlValue::Int(cfg.tabs.sleep_after),
        SettingId::TabsMaxAwake => TomlValue::Int(cfg.tabs.max_awake),
        SettingId::ShelfKeepDays => TomlValue::Int(cfg.shelf.keep_days),
        SettingId::HistoryKeepDays => TomlValue::Int(cfg.history.keep_days),
        SettingId::SavePasswords => TomlValue::Bool(cfg.privacy.save_passwords),
    }
}

/// Human-friendly summary of the current value of `spec` in `cfg` (for UI rows and CLI listings).
pub fn display_value(cfg: &Config, spec: &SettingSpec) -> String {
    match value_of(cfg, spec) {
        TomlValue::Bool(b) => match spec.kind {
            SettingKind::Suggest => if b { "Auto".into() } else { "Off".into() },
            _ => if b { "On".into() } else { "Off".into() },
        },
        TomlValue::Str(s) => match spec.kind {
            SettingKind::Enum(choices) => choices
                .iter()
                .find(|(c, _)| c.eq_ignore_ascii_case(&s))
                .map(|(_, label)| (*label).to_string())
                .unwrap_or_else(|| if s.is_empty() { "None".into() } else { s }),
            _ => if s.is_empty() { "None".into() } else { s },
        },
        TomlValue::Int(n) => match spec.kind {
            SettingKind::Minutes(_) => minutes_label(n),
            SettingKind::Count(_) => max_awake_label(n),
            SettingKind::Days(_, zero) => days_label(n, zero),
            _ => n.to_string(),
        },
        TomlValue::StrArray(items) => {
            if items.is_empty() {
                // With none chosen, the dock shows every extension that has a page.
                if spec.id == SettingId::SidebarPinnedExtensions { "All".into() } else { "None".into() }
            } else {
                items.join(", ")
            }
        }
    }
}

/// Short type description for CLI `config list` and help output.
pub fn type_summary(kind: SettingKind) -> String {
    match kind {
        SettingKind::Bool => "bool (true|false)".into(),
        SettingKind::Enum(choices) => {
            let names: Vec<&str> = choices
                .iter()
                .map(|(c, _)| if c.is_empty() { "none" } else { *c })
                .collect();
            names.join("|")
        }
        SettingKind::Text { .. } => "string".into(),
        SettingKind::NonEmptyText { .. } => "string (non-empty)".into(),
        SettingKind::SearchUrl => "url with {}".into(),
        SettingKind::Suggest => "auto|off|url with {}".into(),
        SettingKind::DownloadsFolder => "folder path".into(),
        SettingKind::EndpointUrl => "http(s) url|empty".into(),
        SettingKind::StringList { .. } => "list".into(),
        SettingKind::Minutes(_) => "minutes (whole number, 0 = never)".into(),
        SettingKind::Count(_) => "tabs (whole number, 0 = no limit)".into(),
        SettingKind::Days(_, zero) => format!("days (whole number, 0 = {})", zero.to_lowercase()),
    }
}

/// A setting's value as the text [`parse_value`] reads back to the same value (what a command
/// bar row or the CLI passes on).
pub fn raw_value(val: &TomlValue) -> String {
    match val {
        TomlValue::Str(s) => s.clone(),
        TomlValue::Bool(b) => b.to_string(),
        TomlValue::Int(n) => n.to_string(),
        TomlValue::StrArray(v) => serde_json::to_string(v).unwrap_or_default(),
    }
}

/// True when `chord` is reserved by macOS and must not be rebound (`⌘Q`, `⌘H`, `⌘M`, `⌘C`, `⌘V`,
/// `⌘X`, `⌘A`, `⌘Z`).
pub fn is_macos_reserved_chord(chord: &Chord) -> bool {
    chord.cmd
        && !chord.ctrl
        && !chord.alt
        && !chord.shift
        && matches!(chord.key, Key::Char('q' | 'h' | 'm' | 'c' | 'v' | 'x' | 'a' | 'z'))
}

/// All bindable shortcut command ids with their human titles, in a stable order: default bindings
/// first, then `extension.popup` and `keys.open`, then every remaining `Action::ALL`.
pub fn all_shortcut_commands() -> Vec<(&'static str, &'static str)> {
    let mut out: Vec<(&'static str, &'static str)> = BINDINGS
        .iter()
        .map(|(id, title, _)| (*id, *title))
        .collect();
    for (id, title) in [("extension.popup", "Open extension popup"), ("keys.open", "Keyboard shortcuts")] {
        if !out.iter().any(|(existing, _)| *existing == id) {
            out.push((id, title));
        }
    }
    for a in Action::ALL {
        let id = a.id();
        if !out.iter().any(|(existing, _)| *existing == id) {
            out.push((id, a.title()));
        }
    }
    out
}

/// Returns `Ok(())` if `id` is a valid bindable shortcut command id.
pub fn validate_shortcut_id(id: &str) -> Result<(), String> {
    if all_shortcut_commands().iter().any(|(cmd, _)| *cmd == crate::commands::current_id(id)) || Action::from_id(id).is_some() {
        Ok(())
    } else {
        Err(format!("unknown shortcut command '{id}'. Run `lointain keys list` to see all commands."))
    }
}

/// Human title for a bindable shortcut command id.
pub fn shortcut_title(id: &str) -> &str {
    all_shortcut_commands()
        .into_iter()
        .find(|(cmd, _)| *cmd == crate::commands::current_id(id))
        .map(|(_, title)| title)
        .or_else(|| Action::from_id(id).map(Action::title))
        .unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DEFAULT_FILE;
    use crate::config_edit::set_config_key;
    use std::collections::BTreeSet;

    fn collect_leaf_keys(val: &serde_json::Value, prefix: &str, out: &mut BTreeSet<String>) {
        match val {
            serde_json::Value::Object(map) => {
                for (k, v) in map {
                    let next = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                    collect_leaf_keys(v, &next, out);
                }
            }
            _ => {
                out.insert(prefix.to_string());
            }
        }
    }

    #[test]
    fn every_config_field_is_in_settings_registry() {
        let val = serde_json::to_value(Config::default()).expect("Config serializes");
        let mut config_keys = BTreeSet::new();
        collect_leaf_keys(&val, "", &mut config_keys);

        let registry_keys: BTreeSet<String> = SETTINGS.iter().map(|s| s.key.to_string()).collect();
        assert_eq!(
            registry_keys.len(),
            SETTINGS.len(),
            "duplicate keys in SETTINGS registry"
        );
        assert_eq!(
            config_keys, registry_keys,
            "SETTINGS registry must match every leaf field of Config"
        );
    }

    /// The AI settings do nothing yet, so no list has them; a config.toml that sets them still
    /// loads, and its values come through an edit and a reset of everything on show.
    #[test]
    fn a_hidden_section_is_offered_nowhere_and_keeps_its_values() {
        assert_eq!(HIDDEN_SECTIONS, [SettingSection::Ai]);
        let hidden: Vec<&str> = SETTINGS.iter().filter(|s| !s.section.offered()).map(|s| s.key).collect();
        assert_eq!(hidden, ["ai.provider", "ai.model", "ai.endpoint"]);
        assert!(offered().all(|s| !hidden.contains(&s.key)));
        assert_eq!(offered().count() + hidden.len(), SETTINGS.len());
        assert!(unknown_key("x").contains(&format!("all {} keys", offered().count())));

        let src = "icon_labels = true\n\n[ai] # mine\nprovider = \"ollama\"\nmodel = \"llama3.2\"\nendpoint = \"http://127.0.0.1:11434\"\n";
        let cfg = Config::parse(src).expect("a file with [ai] loads");
        assert_eq!((cfg.ai.provider.as_str(), cfg.ai.model.as_str()), ("ollama", "llama3.2"));

        let edited = set_config_key(src, Some("pages"), "scheme", &TomlValue::Str("dark".into()));
        assert_eq!(Config::parse(&edited).unwrap().ai, cfg.ai);
        assert!(edited.contains("[ai] # mine"));

        let mut reset = cfg.clone();
        crate::settings_events::reduce(&mut reset, crate::settings_events::SettingChange::ResetToDefaults).unwrap();
        let edits = default_reset_edits();
        assert_eq!(reset, Config { ai: cfg.ai.clone(), ..Config::default() });
        let written = edits.iter().fold(edited, |t, (table, field, v)| set_config_key(&t, *table, field, v));
        assert_eq!(Config::parse(&written).unwrap(), reset, "the file says what the app runs with");
    }

    /// The home page setting did nothing and is gone. A file that still has it loads, and keeps it.
    #[test]
    fn an_old_home_page_in_the_file_is_left_alone() {
        assert!(find("home").is_none() && parse_assignment("home", "https://a.example").is_err());
        let src = "home = \"https://a.example\" # mine\nicon_labels = true\n";
        assert!(Config::parse(src).expect("loads").icon_labels);
        let edited = set_config_key(src, None, "icon_labels", &TomlValue::Bool(false));
        assert!(edited.contains("home = \"https://a.example\" # mine") && Config::parse(&edited).is_ok());
    }

    #[test]
    fn a_section_s_heading_is_its_title() {
        for spec in SETTINGS {
            assert_eq!(spec.section.group_label(), spec.section.title().to_uppercase());
        }
    }

    #[test]
    fn settings_sections_are_contiguous() {
        let mut seen: Vec<SettingSection> = Vec::new();
        let mut current: Option<SettingSection> = None;
        for spec in SETTINGS {
            if current != Some(spec.section) {
                assert!(
                    !seen.contains(&spec.section),
                    "SettingSection::{:?} appears in multiple non-contiguous blocks (at '{}')",
                    spec.section,
                    spec.key,
                );
                seen.push(spec.section);
                current = Some(spec.section);
            }
        }
    }

    #[test]
    fn every_setting_round_trips_through_config_edit_and_config_parse() {
        let samples: &[(&str, &str)] = &[
            ("transparency", "high"),
            ("text_size", "largest"),
            ("extensions", "/tmp/ext-a, /tmp/ext-b"),
            ("restore_session", "false"),
            ("icon_labels", "true"),
            ("agents.ask", "false"),
            ("agents.program", "codex"),
            ("search.name", "Kagi"),
            ("search.url", "https://kagi.com/search?q={}"),
            ("search.suggest", "https://kagi.com/api/autosuggest?q={}"),
            ("sidebar.side", "right"),
            ("sidebar.visible", "false"),
            ("sidebar.extensions", "false"),
            ("sidebar.swipe_spaces", "false"),
            ("sidebar.extension_open", "tab"),
            ("sidebar.popup", "left"),
            ("sidebar.pinned_extensions", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
            ("pages.scheme", "dark"),
            ("downloads.folder", "~/Desktop"),
            ("downloads.sidebar", "false"),
            ("downloads.preview_pdfs", "false"),
            ("ai.provider", "ollama"),
            ("ai.model", "llama3.2"),
            ("ai.endpoint", "http://127.0.0.1:11434"),
            ("tabs.sleep_after", "45"),
            ("tabs.max_awake", "8"),
            ("shelf.keep_days", "14"),
            ("history.keep_days", "90"),
            ("privacy.save_passwords", "true"),
        ];
        assert_eq!(samples.len(), SETTINGS.len(), "sample list must cover every setting");

        let mut toml_src = DEFAULT_FILE.to_string();
        let mut expected = Config::default();
        for (key, raw) in samples {
            let (spec, tv) = parse_assignment(key, raw).unwrap_or_else(|e| panic!("failed {key}={raw}: {e}"));
            crate::settings_events::reduce(&mut expected, crate::settings_events::SettingChange::Set { key: spec.key, value: tv.clone() }).unwrap();
            toml_src = set_config_key(&toml_src, spec.table, spec.field, &tv);
        }

        let parsed = Config::parse(&toml_src).expect("patched config parses cleanly");
        assert_eq!(parsed, expected);
        assert!(toml_src.starts_with("# Lointain settings."), "top comment preserved");
    }

    #[test]
    fn defaults_round_trip_to_config_default() {
        let mut toml_src = String::new();
        for spec in SETTINGS {
            let dv = default_value(spec);
            toml_src = set_config_key(&toml_src, spec.table, spec.field, &dv);
        }
        let parsed = Config::parse(&toml_src).expect("all default values parse");
        assert_eq!(parsed, Config::default());
    }

    #[test]
    fn invalid_values_are_refused_for_every_validated_setting() {
        let bad_cases: &[(&str, &str)] = &[
            ("unknown.key", "1"),
            ("transparency", "ultra"),
            ("text_size", "18"),
            ("pages.scheme", "neon"),
            ("private.look", "night"),
            ("sidebar.side", "top"),
            ("sidebar.extension_open", "window"),
            ("sidebar.popup", "bottom"),
            ("ai.provider", "claude-invalid"),
            ("restore_session", "maybe"),
            ("icon_labels", "2"),
            ("agents.ask", "sometimes"),
            ("agents.program", "gemini"),
            ("agents.program", "auto"),
            ("sidebar.visible", "nah"),
            ("sidebar.extensions", "yep"),
            ("downloads.sidebar", "nope"),
            ("downloads.preview_pdfs", "sometimes"),
            ("privacy.save_passwords", "ask"),
            ("search.name", "   "),
            ("search.url", "https://example.com/search"),
            ("search.url", "ftp://example.com/?q={}"),
            ("search.suggest", "not-a-url"),
            ("downloads.folder", ""),
            ("downloads.folder", "~otheruser/Downloads"),
            ("ai.endpoint", "localhost:11434"),
            ("ai.endpoint", "http://127.0.0.1:11434/a b"),
            ("spaces", "Home, Work"), // no longer a setting
            ("sidebar.pinned_extensions", "abc, ABC"),
            ("sidebar.pinned_extensions", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"), // 65 chars
            ("tabs.sleep_after", ""),
            ("tabs.sleep_after", "-5"),
            ("tabs.sleep_after", "1.5"),
            ("tabs.sleep_after", "soon"),
            ("tabs.sleep_after", "2 weeks"),
            ("tabs.sleep_after", "99999999999"),
            ("shelf.keep_days", ""),
            ("shelf.keep_days", "-1"),
            ("shelf.keep_days", "0.5"),
            ("shelf.keep_days", "forever"),
            ("shelf.keep_days", "99999999 years"),
            ("history.keep_days", ""),
            ("history.keep_days", "-1"),
            ("history.keep_days", "never"),
            ("history.keep_days", "off"),
            ("history.keep_days", "4294967295 months"),
        ];
        for (key, raw) in bad_cases {
            assert!(
                parse_assignment(key, raw).is_err(),
                "expected error for {key} = {raw:?}"
            );
        }
    }

    #[test]
    fn string_list_accepts_json_and_csv_and_suggest_modes() {
        let (_, v_json) = parse_assignment("extensions", r#"["Home", "Lab"]"#).unwrap();
        assert_eq!(v_json, TomlValue::StrArray(vec!["Home".into(), "Lab".into()]));

        let (_, v_csv) = parse_assignment("extensions", "").unwrap();
        assert_eq!(v_csv, TomlValue::StrArray(vec![]));

        let (_, v_auto) = parse_assignment("search.suggest", "auto").unwrap();
        assert_eq!(v_auto, TomlValue::Bool(true));

        let (_, v_off) = parse_assignment("search.suggest", "off").unwrap();
        assert_eq!(v_off, TomlValue::Bool(false));

        let (_, v_none) = parse_assignment("ai.provider", "none").unwrap();
        assert_eq!(v_none, TomlValue::Str(String::new()));
    }

    /// `tabs.sleep_after`: whole minutes, default 120, 0 = never. Any whole number is valid; the
    /// six choices are only what the pickers offer, and a value outside them shows as it is.
    #[test]
    fn sleep_after_takes_any_whole_minutes_and_shows_them_truthfully() {
        let spec = find("tabs.sleep_after").expect("registered");
        assert_eq!(spec.section, SettingSection::Tabs);
        assert_eq!(spec.title, "Sleep tabs after");
        assert_eq!(default_value(spec), TomlValue::Int(120));
        assert_eq!(SLEEP_AFTER_CHOICES.iter().map(|(_, l)| *l).collect::<Vec<_>>(), ["Never", "30 min", "1 h", "2 h", "4 h", "12 h"]);

        for (raw, minutes) in [("0", 0), ("never", 0), ("Off", 0), ("120", 120), ("45", 45), (" 30 min ", 30), ("2h", 120), ("2 H", 120), ("12 hours", 720), ("1 d", 1440), ("7", 7)] {
            assert_eq!(parse_assignment("tabs.sleep_after", raw).unwrap().1, TomlValue::Int(minutes), "{raw:?}");
        }
        // Hours that overflow the number are refused, not wrapped.
        assert!(parse_assignment("tabs.sleep_after", "4294967295 h").is_err());

        // Every choice's label is what a value of that many minutes shows as, so a file value
        // that happens to equal a choice lights it, and any other shows in the same words.
        let mut cfg = Config::default();
        for (minutes, label) in SLEEP_AFTER_CHOICES {
            cfg.tabs.sleep_after = *minutes;
            assert_eq!(display_value(&cfg, spec), *label);
        }
        for (minutes, shown) in [(45, "45 min"), (90, "1 h 30 min"), (1, "1 min"), (1440, "24 h"), (61, "1 h 1 min")] {
            cfg.tabs.sleep_after = minutes;
            assert_eq!(display_value(&cfg, spec), shown);
            // What a row passes on reads back to the same value.
            assert_eq!(parse_value(spec, &raw_value(&value_of(&cfg, spec))).unwrap(), TomlValue::Int(minutes));
        }

        // Written to the file as a bare TOML integer under [tabs], and read back.
        let (_, tv) = parse_assignment("tabs.sleep_after", "never").unwrap();
        let src = set_config_key(DEFAULT_FILE, spec.table, spec.field, &tv);
        assert!(src.contains("[tabs]") && src.contains("sleep_after = 0"), "{src}");
        assert_eq!(Config::parse(&src).unwrap().tabs.sleep_after, 0);
        // A file without the table gets it.
        let fresh = set_config_key("transparency = \"low\"\n", spec.table, spec.field, &TomlValue::Int(30));
        assert_eq!(Config::parse(&fresh).unwrap().tabs.sleep_after, 30);
    }

    /// `shelf.keep_days`: whole days, default 30, 0 = never, any number valid and shown as it is.
    #[test]
    fn keep_days_takes_any_whole_days() {
        let spec = find("shelf.keep_days").expect("registered");
        assert_eq!(default_value(spec), TomlValue::Int(30));
        for (raw, days) in [("0", 0), ("never", 0), ("30", 30), ("45 days", 45), ("1 day", 1), ("2 weeks", 14), ("1 year", 365)] {
            assert_eq!(parse_assignment(spec.key, raw).unwrap().1, TomlValue::Int(days), "{raw:?}");
        }
        for (days, label) in KEEP_DAYS_CHOICES.iter().copied().chain([(1, "1 day"), (45, "45 days")]) {
            assert_eq!(days_label(days, "Never"), label);
            assert_eq!(parse_days(label, "Never"), Some(days), "what a row shows reads back");
        }
    }

    /// `history.keep_days`: 0 keeps history forever, and says so; "never" could mean the opposite,
    /// so it is refused (`invalid_values_are_refused_for_every_validated_setting`).
    #[test]
    fn keep_history_for_takes_months_and_forever() {
        let spec = find("history.keep_days").expect("registered");
        assert_eq!(default_value(spec), TomlValue::Int(365));
        for (raw, days) in [("0", 0), ("Forever", 0), ("1 month", 30), ("6 months", 180), ("12 months", 365), ("18 months", 545), ("45", 45)] {
            assert_eq!(parse_assignment(spec.key, raw).unwrap().1, TomlValue::Int(days), "{raw:?}");
        }
        let mut cfg = Config::default();
        for (days, label) in KEEP_HISTORY_CHOICES {
            cfg.history.keep_days = *days;
            assert_eq!(display_value(&cfg, spec), *label);
            assert_eq!(parse_days(label, "Forever"), Some(*days), "what a row shows reads back");
        }
    }

    #[test]
    fn shortcut_validation_and_macos_reserved_chords() {
        assert!(validate_shortcut_id("sidebar.toggle").is_ok());
        assert!(validate_shortcut_id("settings.open").is_ok());
        assert!(validate_shortcut_id("extension.popup").is_ok());
        assert!(validate_shortcut_id("keys.open").is_ok());
        assert!(validate_shortcut_id("nope.invalid").is_err());

        assert!(is_macos_reserved_chord(&Chord::parse("cmd+q").unwrap()));
        assert!(is_macos_reserved_chord(&Chord::parse("cmd+c").unwrap()));
        assert!(!is_macos_reserved_chord(&Chord::parse("cmd+shift+q").unwrap()));
        assert!(!is_macos_reserved_chord(&Chord::parse("cmd+b").unwrap()));
    }
}
