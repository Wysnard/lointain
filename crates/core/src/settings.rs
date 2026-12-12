//! Single source of truth for every Lointain settings parameter (`config.toml`) and bindable
//! keyboard shortcut (`keys.toml`). Shared by the native Settings tab, the `lointain` CLI, and
//! the command bar so all three surfaces expose the exact same keys, validation, and defaults.

use crate::commands::Action;
use crate::config::{Config, Suggest};
use crate::config_edit::{TomlValue, validate_search_url};
use crate::keys::{BINDINGS, Chord, Key};

/// Logical grouping of settings parameters (used by CLI listings and the command bar).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingSection {
    Appearance,
    Search,
    Sidebar,
    Downloads,
    General,
    Ai,
    ExtensionsAndMods,
}

impl SettingSection {
    pub fn group_label(self) -> &'static str {
        match self {
            SettingSection::Appearance => "APPEARANCE",
            SettingSection::Search => "SEARCH",
            SettingSection::Sidebar => "SIDEBAR",
            SettingSection::Downloads => "DOWNLOADS",
            SettingSection::General => "GENERAL",
            SettingSection::Ai => "AI",
            SettingSection::ExtensionsAndMods => "EXTENSIONS & MODS",
        }
    }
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
    /// String array (e.g. startup `spaces` or unpacked `extensions`).
    StringList {
        min_items: usize,
        max_item_len: usize,
        dedupe_ci: bool,
        item_noun: &'static str,
    },
}

/// Metadata and validation specification for one `config.toml` parameter.
#[derive(Clone, Copy, Debug)]
pub struct SettingSpec {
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
    ("light", "Light"),
    ("dark", "Dark"),
    ("system", "System"),
    ("theme", "Theme"),
];

pub const PRIVATE_LOOK_CHOICES: &[(&str, &str)] = &[
    ("night", "Night"),
    ("theme", "Air theme"),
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

pub const AI_PROVIDER_CHOICES: &[(&str, &str)] = &[
    ("", "None"),
    ("openrouter", "OpenRouter"),
    ("chatgpt", "ChatGPT"),
    ("ollama", "Ollama"),
];

/// Every `Config` parameter in Lointain, in display order.
/// Tested exhaustively against `Config::default()` so no field can be added without registering it.
pub const SETTINGS: &[SettingSpec] = &[
    SettingSpec {
        key: "transparency",
        table: None,
        field: "transparency",
        title: "Window transparency",
        description: "How much desktop glass shows through the frame",
        keywords: "glass translucent opacity blur frame appearance",
        section: SettingSection::Appearance,
        kind: SettingKind::Enum(TRANSPARENCY_CHOICES),
    },
    SettingSpec {
        key: "pages.scheme",
        table: Some("pages"),
        field: "scheme",
        title: "Page colour scheme",
        description: "Light, dark, system, or theme appearance for web pages",
        keywords: "dark mode light mode theme color appearance websites",
        section: SettingSection::Appearance,
        kind: SettingKind::Enum(PAGE_SCHEME_CHOICES),
    },
    SettingSpec {
        key: "private.look",
        table: Some("private"),
        field: "look",
        title: "Private browsing look",
        description: "Dark Night frame or Air theme in private browsing",
        keywords: "incognito private night theme appearance",
        section: SettingSection::Appearance,
        kind: SettingKind::Enum(PRIVATE_LOOK_CHOICES),
    },
    SettingSpec {
        key: "icon_labels",
        table: None,
        field: "icon_labels",
        title: "Show icon labels",
        description: "Show short text captions on icon pickers in Settings and Welcome",
        keywords: "captions text accessibility labels icons",
        section: SettingSection::Appearance,
        kind: SettingKind::Bool,
    },
    SettingSpec {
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
        key: "search.url",
        table: Some("search"),
        field: "url",
        title: "Search engine URL",
        description: "Search URL template with {} where query words go",
        keywords: "search engine url query template custom",
        section: SettingSection::Search,
        kind: SettingKind::SearchUrl,
    },
    SettingSpec {
        key: "search.suggest",
        table: Some("search"),
        field: "suggest",
        title: "Search suggestions",
        description: "Autocomplete suggestions in the command bar (auto, off, or URL with {})",
        keywords: "autocomplete autosuggest predictions search suggestions",
        section: SettingSection::Search,
        kind: SettingKind::Suggest,
    },
    SettingSpec {
        key: "sidebar.visible",
        table: Some("sidebar"),
        field: "visible",
        title: "Show sidebar on launch",
        description: "Whether the sidebar starts visible when Lointain opens",
        keywords: "sidebar launch startup visible collapse hide",
        section: SettingSection::Sidebar,
        kind: SettingKind::Bool,
    },
    SettingSpec {
        key: "sidebar.side",
        table: Some("sidebar"),
        field: "side",
        title: "Sidebar side",
        description: "Place the sidebar on the left or right edge of the window",
        keywords: "sidebar position edge left right",
        section: SettingSection::Sidebar,
        kind: SettingKind::Enum(SIDEBAR_SIDE_CHOICES),
    },
    SettingSpec {
        key: "sidebar.extensions",
        table: Some("sidebar"),
        field: "extensions",
        title: "Extension tiles in sidebar",
        description: "Show installed extensions as pinned tiles in the sidebar",
        keywords: "extensions toolbar tiles buttons icons sidebar pinned",
        section: SettingSection::Sidebar,
        kind: SettingKind::Bool,
    },
    SettingSpec {
        key: "sidebar.extension_open",
        table: Some("sidebar"),
        field: "extension_open",
        title: "Open extensions in",
        description: "Open extensions in a small popup window over the page (default) or a full tab",
        keywords: "extension open tab page popover popup bitwarden",
        section: SettingSection::Sidebar,
        kind: SettingKind::Enum(SIDEBAR_EXTENSION_OPEN_CHOICES),
    },
    SettingSpec {
        key: "sidebar.popup",
        table: Some("sidebar"),
        field: "popup",
        title: "Extension popup corner",
        description: "Open extension popups at top right or top left of the page",
        keywords: "extension popover popup corner left right",
        section: SettingSection::Sidebar,
        kind: SettingKind::Enum(SIDEBAR_POPUP_CHOICES),
    },
    SettingSpec {
        key: "downloads.folder",
        table: Some("downloads"),
        field: "folder",
        title: "Downloads folder",
        description: "Folder where downloaded files are saved automatically",
        keywords: "downloads directory path save files",
        section: SettingSection::Downloads,
        kind: SettingKind::DownloadsFolder,
    },
    SettingSpec {
        key: "downloads.sidebar",
        table: Some("downloads"),
        field: "sidebar",
        title: "Downloads in sidebar",
        description: "Show active and recent download cards at the foot of the sidebar",
        keywords: "downloads cards sidebar tray",
        section: SettingSection::Downloads,
        kind: SettingKind::Bool,
    },
    SettingSpec {
        key: "downloads.preview_pdfs",
        table: Some("downloads"),
        field: "preview_pdfs",
        title: "Preview PDFs in Lointain",
        description: "Open local and downloaded PDFs in Lointain tabs instead of Preview.app",
        keywords: "pdf viewer preview downloads files",
        section: SettingSection::Downloads,
        kind: SettingKind::Bool,
    },
    SettingSpec {
        key: "restore_session",
        table: None,
        field: "restore_session",
        title: "Restore previous session",
        description: "Bring back your spaces and tabs when Lointain starts",
        keywords: "session startup reopen tabs history",
        section: SettingSection::General,
        kind: SettingKind::Bool,
    },
    SettingSpec {
        key: "home",
        table: None,
        field: "home",
        title: "Home page URL",
        description: "Optional page opened in a new tab (empty = command bar only)",
        keywords: "homepage start page new tab url",
        section: SettingSection::General,
        kind: SettingKind::Text { placeholder: "https://… (leave empty for command bar)" },
    },
    SettingSpec {
        key: "spaces",
        table: None,
        field: "spaces",
        title: "Startup spaces",
        description: "Spaces created on first run (at least one required)",
        keywords: "default spaces workspaces first run startup",
        section: SettingSection::General,
        kind: SettingKind::StringList {
            min_items: 1,
            max_item_len: 48,
            dedupe_ci: true,
            item_noun: "space",
        },
    },
    SettingSpec {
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
        key: "ai.endpoint",
        table: Some("ai"),
        field: "endpoint",
        title: "AI endpoint URL",
        description: "Optional local endpoint URL (e.g. http://127.0.0.1:11434)",
        keywords: "ai ollama endpoint url server local",
        section: SettingSection::Ai,
        kind: SettingKind::EndpointUrl,
    },
    SettingSpec {
        key: "mods.enabled",
        table: Some("mods"),
        field: "enabled",
        title: "Enable Luau mods",
        description: "Load Luau scripts from mods/ into the command bar",
        keywords: "mods luau scripts plugins automation",
        section: SettingSection::ExtensionsAndMods,
        kind: SettingKind::Bool,
    },
    SettingSpec {
        key: "extensions",
        table: None,
        field: "extensions",
        title: "Unpacked extensions",
        description: "Chrome extension folders loaded at startup (applies on next launch)",
        keywords: "chrome extensions addons unpacked folders",
        section: SettingSection::ExtensionsAndMods,
        kind: SettingKind::StringList {
            min_items: 0,
            max_item_len: 512,
            dedupe_ci: false,
            item_noun: "extension",
        },
    },
];

/// Looks up a setting specification by its canonical dot-key (case-insensitive).
pub fn find(key: &str) -> Option<&'static SettingSpec> {
    let k = key.trim();
    SETTINGS.iter().find(|s| s.key.eq_ignore_ascii_case(k))
}

/// Parses and validates a string assignment for `key`, returning the spec and typed `TomlValue`.
pub fn parse_assignment(key: &str, raw: &str) -> Result<(&'static SettingSpec, TomlValue), String> {
    let spec = find(key).ok_or_else(|| {
        format!(
            "unknown config key '{key}'. Run `lointain config list` to see all {} keys.",
            SETTINGS.len()
        )
    })?;
    let val = parse_value(spec, raw)?;
    Ok((spec, val))
}

/// Parses and validates `raw` according to `spec.kind`.
pub fn parse_value(spec: &SettingSpec, raw: &str) -> Result<TomlValue, String> {
    let trimmed = raw.trim();
    match spec.kind {
        SettingKind::Bool => parse_bool(spec.key, trimmed).map(TomlValue::Bool),
        SettingKind::Enum(choices) => {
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
            Err(format!(
                "invalid value '{raw}' for '{}' (expected one of: {})",
                spec.key,
                allowed.join(", ")
            ))
        }
        SettingKind::Text { .. } => Ok(TomlValue::Str(trimmed.to_string())),
        SettingKind::NonEmptyText { .. } => {
            if trimmed.is_empty() {
                return Err(format!("'{}' cannot be empty", spec.key));
            }
            Ok(TomlValue::Str(trimmed.to_string()))
        }
        SettingKind::SearchUrl => {
            validate_search_url(trimmed).map_err(str::to_string)?;
            Ok(TomlValue::Str(trimmed.to_string()))
        }
        SettingKind::Suggest => match trimmed.to_ascii_lowercase().as_str() {
            "auto" | "true" | "on" | "yes" | "1" => Ok(TomlValue::Bool(true)),
            "off" | "false" | "no" | "0" | "" => Ok(TomlValue::Bool(false)),
            _ => {
                validate_search_url(trimmed).map_err(|e| {
                    format!("invalid search.suggest value: {e} (or use 'auto' / 'off')")
                })?;
                Ok(TomlValue::Str(trimmed.to_string()))
            }
        },
        SettingKind::DownloadsFolder => {
            if trimmed.is_empty() {
                return Err("download folder cannot be empty".into());
            }
            if trimmed.starts_with('~') && trimmed != "~" && !trimmed.starts_with("~/") {
                return Err("use ~/ for your home folder, such as ~/Downloads".into());
            }
            Ok(TomlValue::Str(trimmed.to_string()))
        }
        SettingKind::EndpointUrl => {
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
        SettingKind::StringList { min_items, max_item_len, dedupe_ci, item_noun } => {
            let items = parse_string_list(trimmed)?;
            if items.len() < min_items {
                return Err(format!("'{}' requires at least {min_items} {item_noun}", spec.key));
            }
            let mut seen: Vec<String> = Vec::with_capacity(items.len());
            for item in &items {
                if item.is_empty() {
                    return Err(format!("{} name cannot be empty", item_noun));
                }
                if item.chars().count() > max_item_len {
                    return Err(format!(
                        "{} \"{item}\" must be {max_item_len} characters or fewer",
                        item_noun
                    ));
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
    }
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
    match spec.key {
        "transparency" => TomlValue::Str(cfg.transparency.clone()),
        "home" => TomlValue::Str(cfg.home.clone()),
        "extensions" => TomlValue::StrArray(cfg.extensions.clone()),
        "spaces" => TomlValue::StrArray(cfg.spaces.clone()),
        "restore_session" => TomlValue::Bool(cfg.restore_session),
        "icon_labels" => TomlValue::Bool(cfg.icon_labels),
        "search.name" => TomlValue::Str(cfg.search.name.clone()),
        "search.url" => TomlValue::Str(cfg.search.url.clone()),
        "search.suggest" => match &cfg.search.suggest {
            Suggest::Auto => TomlValue::Bool(true),
            Suggest::Off => TomlValue::Bool(false),
            Suggest::Url(u) => TomlValue::Str(u.clone()),
        },
        "sidebar.side" => TomlValue::Str(cfg.sidebar.side.clone()),
        "sidebar.visible" => TomlValue::Bool(cfg.sidebar.visible),
        "sidebar.extensions" => TomlValue::Bool(cfg.sidebar.extensions),
        "sidebar.extension_open" => TomlValue::Str(cfg.sidebar.extension_open.clone()),
        "sidebar.popup" => TomlValue::Str(cfg.sidebar.popup.clone()),
        "pages.scheme" => TomlValue::Str(cfg.pages.scheme.clone()),
        "private.look" => TomlValue::Str(cfg.private.look.clone()),
        "downloads.folder" => TomlValue::Str(cfg.downloads.folder.clone()),
        "downloads.sidebar" => TomlValue::Bool(cfg.downloads.sidebar),
        "downloads.preview_pdfs" => TomlValue::Bool(cfg.downloads.preview_pdfs),
        "mods.enabled" => TomlValue::Bool(cfg.mods.enabled),
        "ai.provider" => TomlValue::Str(cfg.ai.provider.clone()),
        "ai.model" => TomlValue::Str(cfg.ai.model.clone()),
        "ai.endpoint" => TomlValue::Str(cfg.ai.endpoint.clone()),
        other => panic!("unhandled SettingSpec key: {other}"),
    }
}

/// Applies a validated `TomlValue` to `cfg` in memory.
pub fn apply_to_config(cfg: &mut Config, spec: &SettingSpec, val: &TomlValue) -> Result<(), String> {
    match (spec.key, val) {
        ("transparency", TomlValue::Str(s)) => cfg.transparency = s.clone(),
        ("home", TomlValue::Str(s)) => cfg.home = s.clone(),
        ("extensions", TomlValue::StrArray(v)) => cfg.extensions = v.clone(),
        ("spaces", TomlValue::StrArray(v)) => cfg.spaces = v.clone(),
        ("restore_session", TomlValue::Bool(b)) => cfg.restore_session = *b,
        ("icon_labels", TomlValue::Bool(b)) => cfg.icon_labels = *b,
        ("search.name", TomlValue::Str(s)) => cfg.search.name = s.clone(),
        ("search.url", TomlValue::Str(s)) => cfg.search.url = s.clone(),
        ("search.suggest", TomlValue::Bool(true)) => cfg.search.suggest = Suggest::Auto,
        ("search.suggest", TomlValue::Bool(false)) => cfg.search.suggest = Suggest::Off,
        ("search.suggest", TomlValue::Str(s)) => {
            cfg.search.suggest = if s.trim().is_empty() { Suggest::Off } else { Suggest::Url(s.clone()) };
        }
        ("sidebar.side", TomlValue::Str(s)) => cfg.sidebar.side = s.clone(),
        ("sidebar.visible", TomlValue::Bool(b)) => cfg.sidebar.visible = *b,
        ("sidebar.extensions", TomlValue::Bool(b)) => cfg.sidebar.extensions = *b,
        ("sidebar.extension_open", TomlValue::Str(s)) => cfg.sidebar.extension_open = s.clone(),
        ("sidebar.popup", TomlValue::Str(s)) => cfg.sidebar.popup = s.clone(),
        ("pages.scheme", TomlValue::Str(s)) => cfg.pages.scheme = s.clone(),
        ("private.look", TomlValue::Str(s)) => cfg.private.look = s.clone(),
        ("downloads.folder", TomlValue::Str(s)) => cfg.downloads.folder = s.clone(),
        ("downloads.sidebar", TomlValue::Bool(b)) => cfg.downloads.sidebar = *b,
        ("downloads.preview_pdfs", TomlValue::Bool(b)) => cfg.downloads.preview_pdfs = *b,
        ("mods.enabled", TomlValue::Bool(b)) => cfg.mods.enabled = *b,
        ("ai.provider", TomlValue::Str(s)) => cfg.ai.provider = s.clone(),
        ("ai.model", TomlValue::Str(s)) => cfg.ai.model = s.clone(),
        ("ai.endpoint", TomlValue::Str(s)) => cfg.ai.endpoint = s.clone(),
        _ => return Err(format!("type mismatch applying value to '{}'", spec.key)),
    }
    Ok(())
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
        TomlValue::StrArray(items) => {
            if items.is_empty() {
                "None".into()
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
        SettingKind::StringList { min_items, .. } => {
            if min_items > 0 { "list (1+ items)".into() } else { "list".into() }
        }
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
    if all_shortcut_commands().iter().any(|(cmd, _)| *cmd == id) {
        Ok(())
    } else {
        Err(format!("unknown shortcut command '{id}'. Run `lointain keys list` to see all commands."))
    }
}

/// Human title for a bindable shortcut command id.
pub fn shortcut_title(id: &str) -> &str {
    all_shortcut_commands()
        .into_iter()
        .find(|(cmd, _)| *cmd == id)
        .map(|(_, title)| title)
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

    #[test]
    fn every_setting_round_trips_through_config_edit_and_config_parse() {
        let samples: &[(&str, &str)] = &[
            ("transparency", "high"),
            ("home", "https://example.com"),
            ("extensions", "/tmp/ext-a, /tmp/ext-b"),
            ("spaces", "Personal, Work, Research"),
            ("restore_session", "false"),
            ("icon_labels", "true"),
            ("search.name", "Kagi"),
            ("search.url", "https://kagi.com/search?q={}"),
            ("search.suggest", "https://kagi.com/api/autosuggest?q={}"),
            ("sidebar.side", "right"),
            ("sidebar.visible", "false"),
            ("sidebar.extensions", "false"),
            ("sidebar.extension_open", "tab"),
            ("sidebar.popup", "left"),
            ("pages.scheme", "dark"),
            ("private.look", "theme"),
            ("downloads.folder", "~/Desktop"),
            ("downloads.sidebar", "false"),
            ("downloads.preview_pdfs", "false"),
            ("mods.enabled", "false"),
            ("ai.provider", "ollama"),
            ("ai.model", "llama3.2"),
            ("ai.endpoint", "http://127.0.0.1:11434"),
        ];
        assert_eq!(samples.len(), SETTINGS.len(), "sample list must cover every setting");

        let mut toml_src = DEFAULT_FILE.to_string();
        let mut expected = Config::default();
        for (key, raw) in samples {
            let (spec, tv) = parse_assignment(key, raw).unwrap_or_else(|e| panic!("failed {key}={raw}: {e}"));
            apply_to_config(&mut expected, spec, &tv).unwrap();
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
            ("pages.scheme", "neon"),
            ("private.look", "midnight"),
            ("sidebar.side", "top"),
            ("sidebar.extension_open", "window"),
            ("sidebar.popup", "bottom"),
            ("ai.provider", "claude-invalid"),
            ("restore_session", "maybe"),
            ("icon_labels", "2"),
            ("sidebar.visible", "nah"),
            ("sidebar.extensions", "yep"),
            ("downloads.sidebar", "nope"),
            ("downloads.preview_pdfs", "sometimes"),
            ("mods.enabled", "invalid"),
            ("search.name", "   "),
            ("search.url", "https://example.com/search"),
            ("search.url", "ftp://example.com/?q={}"),
            ("search.suggest", "not-a-url"),
            ("downloads.folder", ""),
            ("downloads.folder", "~otheruser/Downloads"),
            ("ai.endpoint", "localhost:11434"),
            ("ai.endpoint", "http://127.0.0.1:11434/a b"),
            ("spaces", ""),
            ("spaces", "[]"),
            ("spaces", "Work, work"),
            ("spaces", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"), // 49 chars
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
        let (_, v_json) = parse_assignment("spaces", r#"["Home", "Lab"]"#).unwrap();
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
