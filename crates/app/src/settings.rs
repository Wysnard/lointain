//! The native Settings tab (`lointain://settings`), opened with `⌘,`, the sidebar gear button,
//! or "Settings" in the command bar. Lives as a real browser tab in Rune's page card (including
//! side-by-side or stacked split view) without creating a Chromium process.

use std::time::Instant;

use lointain_core::{SpaceColor, SpaceId};
use lointain_core::commands::Action;
use lointain_core::config::{Config, TRANSPARENCY};
use lointain_core::config_edit::{
    SEARCH_PRESETS, TomlValue, save_config_key, save_config_keys, save_key_binding, validate_search_url,
};
use lointain_core::keys::{BINDINGS, Chord, Keymap};
use lointain_engine::Command;
use rune::{Color, Cursor, El, GridTrack, Key, KeyEvent, ScrollSpec, SurfaceFit, TextEdit, Transition, Tx, col, el, icon, row, spacer, text, text_input};

use crate::appearance::{SWATCH_ORDER, SWATCHES, title as cap_title};
use crate::files;
use crate::icons;
use crate::look::{Edges, Look, color, mix_oklab};
use crate::mods::Mods;
use crate::state::State;

/// Sections in the Settings navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Appearance,
    General,
    Shortcuts,
    Extensions,
}

impl Section {
    pub const ALL: [Section; 4] = [
        Section::Appearance,
        Section::General,
        Section::Shortcuts,
        Section::Extensions,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Section::Appearance => "appearance",
            Section::General => "general",
            Section::Shortcuts => "shortcuts",
            Section::Extensions => "extensions",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Section::Appearance => "Appearance",
            Section::General => "General",
            Section::Shortcuts => "Shortcuts",
            Section::Extensions => "Extensions",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Section::Appearance => "Space colour, transparency, page scheme, and private look",
            Section::General => "Search engine, startup spaces, sidebar, downloads, and privacy",
            Section::Shortcuts => "Choose Edit and press any key combination to rebind",
            Section::Extensions => "Sidebar dock, popups, Luau mods, and Chrome extensions",
        }
    }

    pub fn icon(self) -> &'static rune::Icon {
        match self {
            Section::Appearance => &icons::PALETTE,
            Section::General => &icons::SETTINGS,
            Section::Shortcuts => &icons::KEYBOARD,
            Section::Extensions => &icons::PUZZLE,
        }
    }

    fn step(self, delta: isize) -> Self {
        let idx = Self::ALL.iter().position(|&s| s == self).unwrap_or(0) as isize;
        let len = Self::ALL.len() as isize;
        Self::ALL[(idx + delta).rem_euclid(len) as usize]
    }
}

/// Which control an inline feedback message belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedbackField {
    Global,
    CustomHex,
    SearchName,
    SearchUrl,
    SearchSuggest,
    HomeUrl,
    NewSpace,
    Downloads,
    AiEndpoint,
    Shortcut(String),
}

/// Status or validation feedback shown inside Settings.
#[derive(Clone, Debug)]
pub struct Feedback {
    pub field: FeedbackField,
    pub msg: String,
    pub is_err: bool,
    pub at: Instant,
}

/// A pending shortcut conflict waiting for the user to confirm "Replace" or "Cancel".
#[derive(Clone, Debug)]
pub struct ShortcutConflict {
    pub target_id: String,
    pub chord: Chord,
    pub other_id: String,
    pub other_title: String,
}

/// Transient UI state for the Settings tab (`lointain://settings`).
pub struct SettingsState {
    pub section: Section,
    pub search: TextEdit,
    /// Which normal space the Space colour card is editing (`None` = active space).
    pub colour_space: Option<SpaceId>,
    /// Inline custom hex input for the target space's colour.
    pub custom_hex: TextEdit,
    /// Draft buffers for free-text config fields (committed explicitly or on Enter).
    pub search_name: TextEdit,
    pub search_url: TextEdit,
    pub search_suggest: TextEdit,
    pub home_url: TextEdit,
    pub downloads_folder: TextEdit,
    pub new_space_name: TextEdit,
    pub ai_model: TextEdit,
    pub ai_endpoint: TextEdit,
    /// Inline validation / status feedback shown inside Settings.
    pub feedback: Option<Feedback>,
    /// Command id currently waiting for a keyboard chord press.
    pub recording_key: Option<String>,
    /// Conflict offered for one-click replacement while recording a shortcut.
    pub pending_conflict: Option<ShortcutConflict>,
    /// Two-step confirmation for "Reset settings to defaults".
    pub reset_armed: bool,
    /// Search engine preset currently hovered (shown live in the card header without changing config).
    pub hovered_engine: Option<&'static str>,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            section: Section::Appearance,
            search: TextEdit::new(""),
            colour_space: None,
            custom_hex: TextEdit::new(""),
            search_name: TextEdit::new(""),
            search_url: TextEdit::new(""),
            search_suggest: TextEdit::new(""),
            home_url: TextEdit::new(""),
            downloads_folder: TextEdit::new(""),
            new_space_name: TextEdit::new(""),
            ai_model: TextEdit::new(""),
            ai_endpoint: TextEdit::new(""),
            feedback: None,
            recording_key: None,
            pending_conflict: None,
            reset_armed: false,
            hovered_engine: None,
        }
    }
}

impl SettingsState {
    /// Syncs draft text fields from the live `Config` and target space colour.
    pub fn sync_from(&mut self, cfg: &Config, space_hex: Option<&str>) {
        self.search_name = TextEdit::new(&cfg.search.name);
        self.search_url = TextEdit::new(&cfg.search.url);
        self.search_suggest = TextEdit::new(match &cfg.search.suggest {
            lointain_core::config::Suggest::Url(u) => u.as_str(),
            _ => "",
        });
        self.home_url = TextEdit::new(&cfg.home);
        self.downloads_folder = TextEdit::new(&cfg.downloads.folder);
        self.ai_model = TextEdit::new(&cfg.ai.model);
        self.ai_endpoint = TextEdit::new(&cfg.ai.endpoint);
        self.custom_hex = TextEdit::new(space_hex.unwrap_or(""));
    }

    /// Updates only draft fields the user has not edited locally, so a file-watcher reload after
    /// toggling another setting never wipes in-progress text.
    pub fn sync_preserving_drafts(&mut self, old: &Config, new: &Config, space_hex: Option<&str>) {
        if self.search_name.text == old.search.name {
            self.search_name = TextEdit::new(&new.search.name);
        }
        if self.search_url.text == old.search.url {
            self.search_url = TextEdit::new(&new.search.url);
        }
        let old_sug = match &old.search.suggest {
            lointain_core::config::Suggest::Url(u) => u.as_str(),
            _ => "",
        };
        if self.search_suggest.text == old_sug {
            let new_sug = match &new.search.suggest {
                lointain_core::config::Suggest::Url(u) => u.as_str(),
                _ => "",
            };
            self.search_suggest = TextEdit::new(new_sug);
        }
        if self.home_url.text == old.home {
            self.home_url = TextEdit::new(&new.home);
        }
        if self.downloads_folder.text == old.downloads.folder {
            self.downloads_folder = TextEdit::new(&new.downloads.folder);
        }
        if self.ai_model.text == old.ai.model {
            self.ai_model = TextEdit::new(&new.ai.model);
        }
        if self.ai_endpoint.text == old.ai.endpoint {
            self.ai_endpoint = TextEdit::new(&new.ai.endpoint);
        }
        if self.custom_hex.text.is_empty() {
            self.custom_hex = TextEdit::new(space_hex.unwrap_or(""));
        }
    }
}

// ---- state transitions --------------------------------------------------------------------------

impl State {
    /// Opens or focuses the Settings tab (`lointain://settings`) in the current space; if it is
    /// already the active tab, closes it cleanly.
    pub fn open_settings(&mut self) {
        self.close_appearance();
        self.settings.colour_space = None;
        let existing = self.b.current().ordered().find(|&id| self.is_settings_tab(id));
        if let Some(existing) = existing {
            if self.b.current().active == Some(existing) {
                self.close(existing);
            } else {
                self.select(existing);
            }
            return;
        }
        self.engine.send(Command::ClosePopover);
        self.open_new_tab(lointain_core::url::SETTINGS_URL);
    }

    /// Opens or focuses the Settings tab (`lointain://settings`) in the current space and
    /// navigates directly to `section` (never toggling the tab closed if it is already active).
    pub fn open_settings_section(&mut self, section: Section) {
        self.close_appearance();
        self.settings.colour_space = None;
        self.settings.section = section;
        if section != Section::General {
            crate::bookmark_import::close(self);
        }
        self.settings.search = TextEdit::new("");
        self.settings.recording_key = None;
        self.settings.pending_conflict = None;
        self.settings.reset_armed = false;
        if self.settings.feedback.as_ref().is_some_and(|f| f.field != FeedbackField::Global) {
            self.settings.feedback = None;
        }
        let existing = self.b.current().ordered().find(|&id| self.is_settings_tab(id));
        if let Some(existing) = existing {
            if self.b.current().active != Some(existing) {
                self.select(existing);
            } else {
                let hex = self.b.current().color.clone();
                self.settings.sync_from(&self.config, hex.as_deref());
                self.engine.send(Command::FocusUi);
            }
            return;
        }
        self.engine.send(Command::ClosePopover);
        self.open_new_tab(lointain_core::url::SETTINGS_URL);
    }

    /// Closes the active Settings tab (if any), returning to the neighbour tab.
    pub fn close_settings(&mut self) -> bool {
        let Some(id) = self.b.current().active.filter(|&id| self.is_settings_tab(id)) else {
            return false;
        };
        self.close(id);
        true
    }
}

fn target_space_id(s: &State) -> SpaceId {
    if let Some(id) = s.settings.colour_space
        && s.b.space(id).is_some_and(|sp| !sp.private)
    {
        return id;
    }
    s.b.active_space
}

fn ensure_settings_active(s: &mut State) {
    if !s.settings_active() {
        let found = s.b.current().ordered().find(|&id| s.is_settings_tab(id));
        if let Some(id) = found {
            s.select(id);
        }
    }
}

fn switch_section(s: &mut State, sec: Section, tx: &mut Tx) {
    ensure_settings_active(s);
    s.settings.section = sec;
    if sec != Section::General {
        crate::bookmark_import::close(s);
    }
    s.settings.search = TextEdit::new("");
    s.settings.recording_key = None;
    s.settings.pending_conflict = None;
    s.settings.reset_armed = false;
    let hex = s.b.space(target_space_id(s)).and_then(|sp| sp.color.clone());
    s.settings.sync_from(&s.config, hex.as_deref());
    if s.settings.feedback.as_ref().is_some_and(|f| f.field != FeedbackField::Global) {
        s.settings.feedback = None;
    }
    tx.animated();
}

fn set_feedback(s: &mut State, field: FeedbackField, msg: impl Into<String>, is_err: bool) {
    s.settings.feedback = Some(Feedback {
        field,
        msg: msg.into(),
        is_err,
        at: Instant::now(),
    });
}

fn persist_config(s: &mut State, table: Option<&str>, key: &str, value: &TomlValue, ok_msg: &str) {
    let path = s.dir.join("config.toml");
    // Only write when `s.dir` is a real directory (demo state uses `/nonexistent`).
    if s.dir.as_os_str() == "/nonexistent" {
        set_feedback(s, FeedbackField::Global, ok_msg, false);
        return;
    }
    match save_config_key(&path, table, key, value) {
        Ok(_) => set_feedback(s, FeedbackField::Global, ok_msg, false),
        Err(reason) => set_feedback(s, FeedbackField::Global, format!("Applied live, but couldn't save config.toml ({reason})"), true),
    }
}

fn persist_config_batch(s: &mut State, edits: &[(Option<&str>, &str, TomlValue)], ok_msg: &str) {
    let path = s.dir.join("config.toml");
    if s.dir.as_os_str() == "/nonexistent" {
        set_feedback(s, FeedbackField::Global, ok_msg, false);
        return;
    }
    match save_config_keys(&path, edits) {
        Ok(_) => set_feedback(s, FeedbackField::Global, ok_msg, false),
        Err(reason) => set_feedback(s, FeedbackField::Global, format!("Applied live, but couldn't save config.toml ({reason})"), true),
    }
}

fn command_title(id: &str) -> &str {
    BINDINGS
        .iter()
        .find(|(b, _, _)| *b == id)
        .map(|(_, t, _)| *t)
        .or_else(|| Action::from_id(id).map(Action::title))
        .unwrap_or(id)
}

pub fn set_transparency(s: &mut State, level: &str) {
    s.config.transparency = level.to_string();
    persist_config(s, None, "transparency", &TomlValue::Str(level.into()), &format!("Transparency: {}", cap_title(level)));
}

pub fn set_page_scheme(s: &mut State, scheme: &str) {
    s.config.pages.scheme = scheme.to_string();
    s.apply_theme();
    s.apply_scheme();
    persist_config(s, Some("pages"), "scheme", &TomlValue::Str(scheme.into()), &format!("Page colour scheme: {}", cap_title(scheme)));
}

pub fn set_private_look(s: &mut State, look: &str) {
    s.config.private.look = look.to_string();
    let label = if look.eq_ignore_ascii_case("theme") { "Air theme" } else { "Night" };
    persist_config(s, Some("private"), "look", &TomlValue::Str(look.into()), &format!("Private look: {label}"));
}

pub fn set_space_colour_for(s: &mut State, space_id: SpaceId, c: SpaceColor, label: &str) {
    if s.b.set_color(space_id, c).is_ok() {
        s.dirty = true;
        let sp_name = s.b.space(space_id).map(|sp| sp.name.as_str()).unwrap_or("Space");
        set_feedback(s, FeedbackField::Global, format!("{sp_name} colour: {label}"), false);
    }
}

pub fn apply_custom_hex(s: &mut State) {
    let space_id = target_space_id(s);
    let raw = s.settings.custom_hex.text.trim();
    if raw.is_empty() {
        let hue = s.b.space(space_id).map(|sp| sp.hue).unwrap_or(lointain_core::theme::DEFAULT_SPACE_HUE);
        set_space_colour_for(s, space_id, SpaceColor::Palette(hue), SWATCHES[hue % SWATCHES.len()]);
        return;
    }
    let hex = if raw.starts_with('#') { raw.to_ascii_uppercase() } else { format!("#{}", raw.to_ascii_uppercase()) };
    if !matches!(hex.len(), 4 | 7) || lointain_core::theme::parse_hex(&hex).is_none() {
        set_feedback(s, FeedbackField::CustomHex, "Enter a 3- or 6-digit hex colour, such as #F2A65A", true);
        return;
    }
    s.settings.custom_hex = TextEdit::new(&hex);
    set_space_colour_for(s, space_id, SpaceColor::Own(hex.clone()), &hex);
}

pub fn select_search_preset(s: &mut State, name: &str, url: &str) {
    s.config.search.name = name.to_string();
    s.config.search.url = url.to_string();
    s.settings.search_name = TextEdit::new(name);
    s.settings.search_url = TextEdit::new(url);
    persist_config_batch(
        s,
        &[(Some("search"), "name", TomlValue::Str(name.into())), (Some("search"), "url", TomlValue::Str(url.into()))],
        &format!("Search engine: {name}"),
    );
}

pub fn apply_custom_search(s: &mut State) {
    let name = s.settings.search_name.text.trim().to_string();
    let url = s.settings.search_url.text.trim().to_string();
    if name.is_empty() {
        set_feedback(s, FeedbackField::SearchName, "Search engine name cannot be empty", true);
        return;
    }
    if let Err(err) = validate_search_url(&url) {
        set_feedback(s, FeedbackField::SearchUrl, err, true);
        return;
    }
    s.config.search.name = name.clone();
    s.config.search.url = url.clone();
    s.settings.search_name = TextEdit::new(&name);
    s.settings.search_url = TextEdit::new(&url);
    persist_config_batch(
        s,
        &[(Some("search"), "name", TomlValue::Str(name.clone())), (Some("search"), "url", TomlValue::Str(url))],
        &format!("Search engine saved: {name}"),
    );
}

pub fn set_search_suggest_mode(s: &mut State, mode: &str) {
    match mode {
        "auto" => {
            s.config.search.suggest = lointain_core::config::Suggest::Auto;
            s.settings.search_suggest = TextEdit::new("");
            persist_config(s, Some("search"), "suggest", &TomlValue::Bool(true), "Search suggestions: Auto");
        }
        "off" => {
            s.config.search.suggest = lointain_core::config::Suggest::Off;
            s.settings.search_suggest = TextEdit::new("");
            persist_config(s, Some("search"), "suggest", &TomlValue::Bool(false), "Search suggestions: Off");
        }
        _ => {}
    }
}

pub fn apply_custom_search_suggest(s: &mut State) {
    let raw = s.settings.search_suggest.text.trim().to_string();
    if raw.is_empty() {
        set_search_suggest_mode(s, "auto");
        return;
    }
    if let Err(err) = validate_search_url(&raw) {
        set_feedback(s, FeedbackField::SearchSuggest, err, true);
        return;
    }
    s.config.search.suggest = lointain_core::config::Suggest::Url(raw.clone());
    s.settings.search_suggest = TextEdit::new(&raw);
    persist_config(s, Some("search"), "suggest", &TomlValue::Str(raw), "Custom search suggest URL saved");
}

pub fn apply_home_url(s: &mut State) {
    let url = s.settings.home_url.text.trim().to_string();
    s.config.home = url.clone();
    s.settings.home_url = TextEdit::new(&url);
    let msg = if url.is_empty() { "Home page cleared (command bar only)" } else { "Home page saved" };
    persist_config(s, None, "home", &TomlValue::Str(url), msg);
}

pub fn set_sidebar_side(s: &mut State, side: &str) {
    let canon = if side.eq_ignore_ascii_case("right") { "right" } else { "left" };
    s.config.sidebar.side = canon.to_string();
    let label = if canon == "right" { "Right" } else { "Left" };
    persist_config(s, Some("sidebar"), "side", &TomlValue::Str(canon.into()), &format!("Sidebar side: {label}"));
}

pub fn set_ai_provider(s: &mut State, provider: &str) {
    let canon = if provider.eq_ignore_ascii_case("none") { "" } else { provider };
    s.config.ai.provider = canon.to_string();
    let label = match canon {
        "openrouter" => "OpenRouter",
        "chatgpt" => "ChatGPT",
        "ollama" => "Ollama",
        _ => "None",
    };
    persist_config(s, Some("ai"), "provider", &TomlValue::Str(canon.into()), &format!("AI provider: {label}"));
}

pub fn apply_ai_details(s: &mut State) {
    let model = s.settings.ai_model.text.trim().to_string();
    let endpoint = s.settings.ai_endpoint.text.trim().to_string();
    if let Err(err) = lointain_core::settings::parse_assignment("ai.endpoint", &endpoint) {
        set_feedback(s, FeedbackField::AiEndpoint, err, true);
        return;
    }
    s.config.ai.model = model.clone();
    s.config.ai.endpoint = endpoint.clone();
    s.settings.ai_model = TextEdit::new(&model);
    s.settings.ai_endpoint = TextEdit::new(&endpoint);
    persist_config_batch(
        s,
        &[
            (Some("ai"), "model", TomlValue::Str(model)),
            (Some("ai"), "endpoint", TomlValue::Str(endpoint)),
        ],
        "AI model and endpoint saved",
    );
}

pub fn toggle_restore_session(s: &mut State) {
    s.config.restore_session = !s.config.restore_session;
    let on = s.config.restore_session;
    persist_config(s, None, "restore_session", &TomlValue::Bool(on), if on { "Session restore enabled" } else { "Session restore disabled" });
}

/// "Sleep tabs after": the minutes a tab stays out of view before it sleeps (0 = never). It
/// takes effect at once: the sleep rules read the config each time and judge every tab afresh.
pub fn set_sleep_after(s: &mut State, minutes: u32) {
    s.config.tabs.sleep_after = minutes;
    let label = lointain_core::settings::minutes_label(minutes);
    persist_config(s, Some("tabs"), "sleep_after", &TomlValue::Int(minutes), &format!("Sleep tabs after: {label}"));
}

/// The "Sleep tabs after" choices as the segmented control keys them: the minutes, as text.
/// The same choices, in the same order, as `SLEEP_AFTER_CHOICES` (a test holds them together).
const SLEEP_AFTER_KEYS: [&str; 6] = ["0", "30", "60", "120", "240", "720"];

pub fn toggle_icon_labels(s: &mut State) {
    s.config.icon_labels = !s.config.icon_labels;
    let on = s.config.icon_labels;
    persist_config(s, None, "icon_labels", &TomlValue::Bool(on), if on { "Icon labels shown" } else { "Icon labels hidden" });
}

pub fn add_default_space(s: &mut State) {
    let name = s.settings.new_space_name.text.trim().to_string();
    if name.is_empty() {
        return;
    }
    if name.chars().count() > 48 {
        set_feedback(s, FeedbackField::NewSpace, "Space name must be 48 characters or fewer", true);
        return;
    }
    if s.config.spaces.iter().any(|sp| sp.eq_ignore_ascii_case(&name)) {
        set_feedback(s, FeedbackField::NewSpace, format!("Space \"{name}\" is already listed"), true);
        return;
    }
    s.config.spaces.push(name.clone());
    s.settings.new_space_name = TextEdit::new("");
    let list = s.config.spaces.clone();
    persist_config(s, None, "spaces", &TomlValue::StrArray(list), &format!("Added startup space \"{name}\""));
}

pub fn remove_default_space(s: &mut State, idx: usize) {
    if s.config.spaces.len() <= 1 || idx >= s.config.spaces.len() {
        set_feedback(s, FeedbackField::NewSpace, "Keep at least one default space", true);
        return;
    }
    let removed = s.config.spaces.remove(idx);
    let list = s.config.spaces.clone();
    persist_config(s, None, "spaces", &TomlValue::StrArray(list), &format!("Removed startup space \"{removed}\""));
}

pub fn toggle_sidebar_visible(s: &mut State) {
    s.config.sidebar.visible = !s.config.sidebar.visible;
    let on = s.config.sidebar.visible;
    persist_config(s, Some("sidebar"), "visible", &TomlValue::Bool(on), if on { "Sidebar shown on launch" } else { "Sidebar hidden on launch" });
}

pub fn toggle_sidebar_extensions(s: &mut State) {
    s.config.sidebar.extensions = !s.config.sidebar.extensions;
    let on = s.config.sidebar.extensions;
    persist_config(s, Some("sidebar"), "extensions", &TomlValue::Bool(on), if on { "Extension dock shown in sidebar" } else { "Extension dock hidden in sidebar" });
}

pub fn set_sidebar_extension_open(s: &mut State, mode: &str) {
    s.config.sidebar.extension_open = mode.to_string();
    let label = if mode.eq_ignore_ascii_case("popover") { "Popup over page" } else { "Full tab" };
    persist_config(s, Some("sidebar"), "extension_open", &TomlValue::Str(mode.into()), &format!("Open extensions in: {label}"));
}

pub fn set_sidebar_popup(s: &mut State, side: &str) {
    s.config.sidebar.popup = side.to_string();
    s.apply_config();
    let label = if side.eq_ignore_ascii_case("left") { "Top left" } else { "Top right" };
    persist_config(s, Some("sidebar"), "popup", &TomlValue::Str(side.into()), &format!("Extension popup corner: {label}"));
}

pub fn apply_downloads_folder(s: &mut State) {
    let folder = s.settings.downloads_folder.text.trim().to_string();
    if folder.is_empty() {
        set_feedback(s, FeedbackField::Downloads, "Download folder cannot be empty", true);
        return;
    }
    if folder.starts_with('~') && folder != "~" && !folder.starts_with("~/") {
        set_feedback(s, FeedbackField::Downloads, "Use ~/ for your home folder, such as ~/Downloads", true);
        return;
    }
    if s.dir.as_os_str() != "/nonexistent" && !files::resolve(&s.dir, &folder).exists() {
        set_feedback(s, FeedbackField::Downloads, "That folder does not exist", true);
        return;
    }
    s.config.downloads.folder = folder.clone();
    s.settings.downloads_folder = TextEdit::new(&folder);
    s.apply_config();
    persist_config(s, Some("downloads"), "folder", &TomlValue::Str(folder), "Download folder saved");
}

pub fn toggle_downloads_sidebar(s: &mut State) {
    s.config.downloads.sidebar = !s.config.downloads.sidebar;
    let on = s.config.downloads.sidebar;
    persist_config(s, Some("downloads"), "sidebar", &TomlValue::Bool(on), if on { "Downloads shown in sidebar" } else { "Downloads hidden in sidebar" });
}

pub fn toggle_preview_pdfs(s: &mut State) {
    s.config.downloads.preview_pdfs = !s.config.downloads.preview_pdfs;
    let on = s.config.downloads.preview_pdfs;
    persist_config(
        s,
        Some("downloads"),
        "preview_pdfs",
        &TomlValue::Bool(on),
        if on { "Saved PDFs preview in Lointain" } else { "Saved PDFs open in your system app" },
    );
}

pub fn toggle_mods_enabled(s: &mut State) {
    s.config.mods.enabled = !s.config.mods.enabled;
    let on = s.config.mods.enabled;
    if on {
        s.mods = Mods::load(&s.dir.join("mods"));
    } else {
        s.mods = Mods::default();
    }
    s.mod_commands = s.mods.commands();
    persist_config(s, Some("mods"), "enabled", &TomlValue::Bool(on), if on { "Luau mods enabled" } else { "Luau mods disabled" });
}

fn is_macos_reserved(chord: &Chord) -> bool {
    lointain_core::settings::is_macos_reserved_chord(chord)
}

fn commit_chord(s: &mut State, id: &str, chord: Chord) {
    let chord_text = chord.text();
    let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();
    let title = command_title(id).to_string();
    if s.dir.as_os_str() == "/nonexistent" {
        let next_src = lointain_core::config_edit::set_key_binding("", id, Some(&[chord_text]));
        if let Ok(km) = Keymap::parse(&next_src, &actions) {
            s.set_keymap(km);
            s.settings.recording_key = None;
            s.settings.pending_conflict = None;
            set_feedback(s, FeedbackField::Global, format!("{title}: {}", chord.glyphs()), false);
        }
        return;
    }
    let path = s.dir.join("keys.toml");
    match save_key_binding(&path, id, Some(&[chord_text]), &actions) {
        Ok(km) => {
            s.set_keymap(km);
            s.settings.recording_key = None;
            s.settings.pending_conflict = None;
            set_feedback(s, FeedbackField::Global, format!("{title}: {}", chord.glyphs()), false);
        }
        Err(reason) => {
            set_feedback(s, FeedbackField::Shortcut(id.to_string()), format!("Couldn't save keys.toml ({reason})"), true);
        }
    }
}

/// Commits a recorded chord for `id`, updating `keys.toml` and `State.keymap` immediately.
/// Refuses system-reserved chords (`⌘Q`, `⌘H`, `⌘C`/`⌘V`/`⌘X`/`⌘A`/`⌘Z`) and offers one-click
/// replacement when another command already owns the chord.
pub fn record_chord(s: &mut State, id: &str, chord: Chord) {
    if is_macos_reserved(&chord) {
        set_feedback(s, FeedbackField::Shortcut(id.to_string()), format!("{} is reserved by macOS", chord.glyphs()), true);
        return;
    }
    if let Some(other) = s.keymap.lookup(&chord)
        && other != id
    {
        let other_title = command_title(other).to_string();
        s.settings.pending_conflict = Some(ShortcutConflict {
            target_id: id.to_string(),
            chord,
            other_id: other.to_string(),
            other_title: other_title.clone(),
        });
        set_feedback(
            s,
            FeedbackField::Shortcut(id.to_string()),
            format!("{} is already used by {other_title}", chord.glyphs()),
            true,
        );
        return;
    }
    commit_chord(s, id, chord);
}

/// Resolves a pending shortcut conflict by removing only the conflicting chord from the previous
/// owner (preserving any other chords it has) and assigning the chord to the target command.
pub fn replace_conflict_chord(s: &mut State) {
    let Some(conflict) = s.settings.pending_conflict.take() else { return };
    let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();
    let chord_text = conflict.chord.text();
    let target_title = command_title(&conflict.target_id).to_string();
    let remaining: Vec<String> = s
        .keymap
        .chords(&conflict.other_id)
        .into_iter()
        .filter(|c| *c != conflict.chord)
        .map(|c| c.text())
        .collect();
    if s.dir.as_os_str() == "/nonexistent" {
        let s1 = lointain_core::config_edit::set_key_binding("", &conflict.other_id, Some(&remaining));
        let s2 = lointain_core::config_edit::set_key_binding(&s1, &conflict.target_id, Some(&[chord_text]));
        if let Ok(km) = Keymap::parse(&s2, &actions) {
            s.set_keymap(km);
            s.settings.recording_key = None;
            set_feedback(s, FeedbackField::Global, format!("{target_title}: {}", conflict.chord.glyphs()), false);
        }
        return;
    }
    let path = s.dir.join("keys.toml");
    if let Err(reason) = save_key_binding(&path, &conflict.other_id, Some(&remaining), &actions) {
        set_feedback(s, FeedbackField::Shortcut(conflict.target_id), format!("Couldn't save keys.toml ({reason})"), true);
        return;
    }
    match save_key_binding(&path, &conflict.target_id, Some(&[chord_text]), &actions) {
        Ok(km) => {
            s.set_keymap(km);
            s.settings.recording_key = None;
            set_feedback(s, FeedbackField::Global, format!("{target_title}: {}", conflict.chord.glyphs()), false);
        }
        Err(reason) => {
            set_feedback(s, FeedbackField::Shortcut(conflict.target_id), format!("Couldn't save keys.toml ({reason})"), true);
        }
    }
}

pub fn unbind_key(s: &mut State, id: &str) {
    let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();
    let title = command_title(id).to_string();
    if s.dir.as_os_str() == "/nonexistent" {
        let next_src = lointain_core::config_edit::set_key_binding("", id, Some(&[]));
        if let Ok(km) = Keymap::parse(&next_src, &actions) {
            s.set_keymap(km);
            s.settings.recording_key = None;
            s.settings.pending_conflict = None;
            set_feedback(s, FeedbackField::Global, format!("Cleared shortcut for {title}"), false);
        }
        return;
    }
    let path = s.dir.join("keys.toml");
    match save_key_binding(&path, id, Some(&[]), &actions) {
        Ok(km) => {
            s.set_keymap(km);
            s.settings.recording_key = None;
            s.settings.pending_conflict = None;
            set_feedback(s, FeedbackField::Global, format!("Cleared shortcut for {title}"), false);
        }
        Err(reason) => {
            set_feedback(s, FeedbackField::Shortcut(id.to_string()), format!("Couldn't save keys.toml ({reason})"), true);
        }
    }
}

pub fn reset_key(s: &mut State, id: &str) {
    let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();
    let title = command_title(id).to_string();
    if s.dir.as_os_str() == "/nonexistent" {
        let next_src = lointain_core::config_edit::set_key_binding("", id, None);
        if let Ok(km) = Keymap::parse(&next_src, &actions) {
            s.set_keymap(km);
            s.settings.recording_key = None;
            s.settings.pending_conflict = None;
            set_feedback(s, FeedbackField::Global, format!("Reset {title} to default"), false);
        }
        return;
    }
    let path = s.dir.join("keys.toml");
    match save_key_binding(&path, id, None, &actions) {
        Ok(km) => {
            s.set_keymap(km);
            s.settings.recording_key = None;
            s.settings.pending_conflict = None;
            set_feedback(s, FeedbackField::Global, format!("Reset {title} to default"), false);
        }
        Err(reason) => {
            set_feedback(s, FeedbackField::Shortcut(id.to_string()), format!("Couldn't save keys.toml ({reason})"), true);
        }
    }
}

pub fn reset_all_defaults(s: &mut State) {
    let def = Config::default();
    let kept_extensions = s.config.extensions.clone();
    s.config = Config { extensions: kept_extensions, ..def.clone() };
    let hex = s.b.space(target_space_id(s)).and_then(|sp| sp.color.clone());
    s.settings.sync_from(&s.config, hex.as_deref());
    s.settings.reset_armed = false;
    if s.config.mods.enabled {
        s.mods = Mods::load(&s.dir.join("mods"));
    } else {
        s.mods = Mods::default();
    }
    s.mod_commands = s.mods.commands();
    s.apply_config();
    s.apply_theme();
    s.apply_scheme();
    let edits: Vec<(Option<&str>, &str, TomlValue)> = lointain_core::settings::SETTINGS
        .iter()
        .filter(|spec| spec.key != "extensions")
        .map(|spec| (spec.table, spec.field, lointain_core::settings::default_value(spec)))
        .collect();
    persist_config_batch(s, &edits, "Settings reset to defaults");
}

// ---- command bar settings parity ----------------------------------------------------------------

/// Applies and persists a `Config` parameter edited from the command bar, running any live side
/// effects (`pages.scheme`, `sidebar.popup`, `downloads.folder`, `mods.enabled`, and Settings UI
/// draft sync) and showing a confirmation or error toast.
pub fn apply_config_from_bar(s: &mut State, key: &str, raw: &str) -> Result<String, String> {
    let (spec, tv) = lointain_core::settings::parse_assignment(key, raw)?;
    // If changing downloads.folder on a real config dir, check the folder exists just like Settings UI.
    if spec.key == "downloads.folder"
        && let TomlValue::Str(ref folder) = tv
        && s.dir.as_os_str() != "/nonexistent"
        && !files::resolve(&s.dir, folder).exists()
    {
        let msg = "That folder does not exist".to_string();
        s.warn(&msg);
        return Err(msg);
    }
    let prev = s.config.clone();
    lointain_core::settings::apply_to_config(&mut s.config, spec, &tv)?;
    match spec.key {
        "pages.scheme" => {
            s.apply_theme();
            s.apply_scheme();
        }
        "sidebar.popup" | "downloads.folder" => {
            s.apply_config();
        }
        "mods.enabled" => {
            if s.config.mods.enabled {
                s.mods = Mods::load(&s.dir.join("mods"));
            } else {
                s.mods = Mods::default();
            }
            s.mod_commands = s.mods.commands();
        }
        _ => {}
    }
    let hex = s.b.space(target_space_id(s)).and_then(|sp| sp.color.clone());
    s.settings.sync_preserving_drafts(&prev, &s.config, hex.as_deref());

    let disp = lointain_core::settings::display_value(&s.config, spec);
    let ok_msg = if spec.key == "extensions" {
        format!("{}: {disp} (applies on next launch)", spec.title)
    } else {
        format!("{}: {disp}", spec.title)
    };
    if s.dir.as_os_str() != "/nonexistent" {
        let path = s.dir.join("config.toml");
        if let Err(reason) = save_config_key(&path, spec.table, spec.field, &tv) {
            let err = format!("Applied live, but couldn't save config.toml ({reason})");
            s.warn(&err);
            return Err(err);
        }
    }
    s.notify_success(&ok_msg);
    Ok(ok_msg)
}

/// Applies and persists a `keys.toml` shortcut change from the command bar (`None` = reset to
/// default, `Some([])` = unbind, `Some(chords)` = rebind).
pub fn apply_shortcut_from_bar(
    s: &mut State,
    id: &str,
    chords: Option<Vec<String>>,
    replace: bool,
) -> Result<String, String> {
    lointain_core::settings::validate_shortcut_id(id)?;
    let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();
    let title = lointain_core::settings::shortcut_title(id).to_string();

    let mut parsed_chords = Vec::new();
    if let Some(ref list) = chords {
        for raw in list {
            let chord = Chord::parse(raw).map_err(|e| format!("Invalid chord '{raw}': {e}"))?;
            if lointain_core::settings::is_macos_reserved_chord(&chord) {
                let err = format!("{} is reserved by macOS", chord.glyphs());
                s.warn(&err);
                return Err(err);
            }
            parsed_chords.push(chord);
        }
    }

    let mut cleared_owners: Vec<String> = Vec::new();
    for chord in &parsed_chords {
        if let Some(other) = s.keymap.lookup(chord)
            && other != id
        {
            if !replace {
                let other_title = lointain_core::settings::shortcut_title(other);
                let err = format!("{} is already used by {other_title}", chord.glyphs());
                s.warn(&err);
                return Err(err);
            }
            if !cleared_owners.iter().any(|o| o == other) {
                cleared_owners.push(other.to_string());
            }
        }
    }

    let chord_texts_opt: Option<Vec<String>> = chords.map(|_| parsed_chords.iter().map(|c| c.text()).collect());
    let km = if s.dir.as_os_str() == "/nonexistent" {
        let mut src = String::new();
        for owner in &cleared_owners {
            let remaining: Vec<String> = s
                .keymap
                .chords(owner)
                .into_iter()
                .filter(|c| !parsed_chords.contains(c))
                .map(|c| c.text())
                .collect();
            src = lointain_core::config_edit::set_key_binding(&src, owner, Some(&remaining));
        }
        let next = lointain_core::config_edit::set_key_binding(&src, id, chord_texts_opt.as_deref());
        Keymap::parse(&next, &actions)?
    } else {
        let path = s.dir.join("keys.toml");
        for owner in &cleared_owners {
            let remaining: Vec<String> = s
                .keymap
                .chords(owner)
                .into_iter()
                .filter(|c| !parsed_chords.contains(c))
                .map(|c| c.text())
                .collect();
            save_key_binding(&path, owner, Some(&remaining), &actions)?;
        }
        save_key_binding(&path, id, chord_texts_opt.as_deref(), &actions)?
    };
    s.set_keymap(km);
    let glyphs = s.keymap.hint(id);
    let msg = match chord_texts_opt {
        None => format!("Reset {title} shortcut to default"),
        Some(ref v) if v.is_empty() => format!("Unbound shortcut for {title}"),
        Some(_) => format!("{title}: {glyphs}"),
    };
    s.notify_success(&msg);
    Ok(msg)
}

/// Resets every shortcut override in `keys.toml` to Lointain's defaults and updates `State.keymap`.
pub fn reset_all_shortcuts_from_bar(s: &mut State) -> Result<String, String> {
    let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();
    if s.dir.as_os_str() != "/nonexistent" {
        let path = s.dir.join("keys.toml");
        let src = lointain_core::config_edit::read_existing(&path)?;
        if !src.trim().is_empty() {
            Keymap::parse(&src, &actions).map_err(|e| format!("keys.toml has an error ({e})"))?;
        }
        let mut updated = src;
        for (id, _) in lointain_core::settings::all_shortcut_commands() {
            updated = lointain_core::config_edit::set_key_binding(&updated, id, None);
        }
        let km = Keymap::parse(&updated, &actions)?;
        lointain_core::config_edit::write_preserving_symlink(&path, &updated)
            .map_err(|e| format!("Couldn't save keys.toml ({e})"))?;
        s.set_keymap(km);
    } else {
        s.set_keymap(Keymap::default());
    }
    let msg = "All shortcuts reset to defaults".to_string();
    s.notify_success(&msg);
    Ok(msg)
}

const SETTING_SET_PREFIX: &str = "setting:set:";
const SETTING_TOGGLE_PREFIX: &str = "setting:toggle:";
const SETTING_OPEN_PREFIX: &str = "setting:open:";
const SETTING_ERR_PREFIX: &str = "setting:err:";

/// Dynamic setting rows injected into the unscoped command bar:
/// - Inline `set <key> <value>` shorthand (e.g. `set pages.scheme dark`)
/// - Explicit `setting …` / `config …` queries or multi-word matches on a setting title/key
/// Everyday single-word queries (`"green"`, `"rust"`, `"medium"`, `"dark"`) return nothing so web
/// searches stay completely untouched.
pub fn bar_commands(s: &State) -> Vec<lointain_core::commands::ModCommand> {
    use lointain_core::commands::ModCommand;
    use lointain_core::settings::{SETTINGS, SettingKind, display_value, find, parse_value, value_of};

    let q = s.bar.query.text.trim();
    if q.is_empty() {
        return vec![];
    }
    let ql = q.to_ascii_lowercase();
    let mut out = Vec::new();

    // 1. Inline `set <key> <value>` shorthand.
    if let Some(rest) = ql.strip_prefix("set ") {
        let orig_rest = q[4..].trim();
        let mut parts = orig_rest.splitn(2, char::is_whitespace);
        if let (Some(key_tok), Some(val_tok)) = (parts.next(), parts.next())
            && let Some(spec) = find(key_tok)
        {
            let val_trimmed = val_tok.trim();
            match parse_value(spec, val_trimmed) {
                Ok(_) => {
                    out.push(ModCommand {
                        id: format!("{SETTING_SET_PREFIX}{}={val_trimmed}", spec.key),
                        title: format!("Set {}: {val_trimmed}", spec.title),
                        keywords: format!("set {} {} {q}", spec.key, spec.keywords),
                    });
                }
                Err(err) => {
                    out.push(ModCommand {
                        id: format!("{SETTING_ERR_PREFIX}{err}"),
                        title: format!("Invalid {}: {err}", spec.key),
                        keywords: format!("set {} {q}", spec.key),
                    });
                }
            }
            return out;
        }
        let _ = rest;
    }

    // 2. Direct setting matches when explicitly asking for a setting/config OR typing a
    //    multi-word phrase / dot-key (e.g. "pages.scheme", "preview pdf", "icon labels").
    let explicit_prefix = ql.starts_with("setting ") || ql.starts_with("settings ") || ql.starts_with("config ");
    let has_dot = ql.contains('.');
    let word_count = ql.split_whitespace().count();
    if !explicit_prefix && !has_dot && word_count < 2 {
        return out;
    }

    let filter = ql
        .strip_prefix("settings ")
        .or_else(|| ql.strip_prefix("setting "))
        .or_else(|| ql.strip_prefix("config "))
        .unwrap_or(&ql)
        .trim();
    if filter.is_empty() {
        return out;
    }

    static HAYSTACKS: std::sync::OnceLock<(String, Vec<String>)> = std::sync::OnceLock::new();
    let (all_haystacks, haystacks) = HAYSTACKS.get_or_init(|| {
        let each: Vec<String> = SETTINGS
            .iter()
            .map(|spec| format!("{} {} {}", spec.title, spec.key, spec.keywords).to_ascii_lowercase())
            .collect();
        let all = each.join("\n");
        (all, each)
    });
    // Quick exact reject: every filter word must appear somewhere in the combined settings table.
    if !filter.split_whitespace().all(|w| all_haystacks.contains(w)) {
        return out;
    }
    for (spec, haystack) in SETTINGS.iter().zip(haystacks.iter()) {
        let matches = filter.split_whitespace().all(|w| haystack.contains(w));
        if !matches {
            continue;
        }
        let cur = display_value(&s.config, spec);
        match spec.kind {
            // Only offer immediate one-press toggles when the user explicitly prefixed with
            // `setting` / `config`; free-text phrases like "show sidebar" open the edit view safely.
            SettingKind::Bool if explicit_prefix => {
                let on = matches!(value_of(&s.config, spec), TomlValue::Bool(true));
                let next = if on { "Off" } else { "On" };
                out.push(ModCommand {
                    id: format!("{SETTING_TOGGLE_PREFIX}{}", spec.key),
                    title: format!("{}: {next}", spec.title),
                    keywords: format!("setting settings config {} {} {}", spec.key, spec.keywords, cur),
                });
            }
            _ => {
                out.push(ModCommand {
                    id: format!("{SETTING_OPEN_PREFIX}{}", spec.key),
                    title: format!("{}: {cur}", spec.title),
                    keywords: format!("setting settings config {} {} {}", spec.key, spec.keywords, cur),
                });
            }
        }
    }
    out
}

/// True when `id` is a non-destructive validation hint from `set <key> <bad-value>`.
pub fn is_bar_error_row(id: &str) -> bool {
    id.starts_with(SETTING_ERR_PREFIX)
}

/// If `id` is a `setting:open:<key>` command, returns the canonical key to open in `SettingEdit`.
pub fn bar_open_key(id: &str) -> Option<&'static str> {
    let k = id.strip_prefix(SETTING_OPEN_PREFIX)?;
    lointain_core::settings::find(k).map(|s| s.key)
}

/// Runs a `setting:set:` / `setting:toggle:` / `setting:err:` command from the bar.
pub fn run_bar_command(s: &mut State, id: &str) -> bool {
    if let Some(rest) = id.strip_prefix(SETTING_SET_PREFIX) {
        if let Some((key, raw)) = rest.split_once('=') {
            let _ = apply_config_from_bar(s, key, raw);
        }
        return true;
    }
    if let Some(key) = id.strip_prefix(SETTING_TOGGLE_PREFIX) {
        if let Some(spec) = lointain_core::settings::find(key) {
            let on = matches!(lointain_core::settings::value_of(&s.config, spec), TomlValue::Bool(true));
            let _ = apply_config_from_bar(s, spec.key, if on { "false" } else { "true" });
        }
        return true;
    }
    if let Some(err) = id.strip_prefix(SETTING_ERR_PREFIX) {
        s.warn(err);
        return true;
    }
    false
}

/// Handles keyboard events while the Settings tab is active or a shortcut row is armed for
/// recording (returns true if consumed).
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.settings_active() && s.settings.recording_key.is_none() {
        return false;
    }
    if let Some(id) = s.settings.recording_key.clone() {
        if ev.key == Key::Escape {
            s.settings.recording_key = None;
            s.settings.pending_conflict = None;
            if s.settings.feedback.as_ref().is_some_and(|f| matches!(f.field, FeedbackField::Shortcut(_))) {
                s.settings.feedback = None;
            }
            tx.animated();
            return true;
        }
        if let Some(chord) = crate::chord_of(ev) {
            record_chord(s, &id, chord);
            tx.animated();
            return true;
        }
        // Plain letter without modifier: tell the user cleanly right next to the shortcut.
        if matches!(ev.key, Key::Text(_) | Key::Enter | Key::Backspace) {
            set_feedback(s, FeedbackField::Shortcut(id), "Shortcuts need ⌘, ⌃, or ⌥ (only F1–F20 can stand alone)", true);
            tx.animated();
            return true;
        }
        return false;
    }
    if ev.key == Key::Escape {
        if s.settings.section == Section::General && crate::bookmark_import::on_key(s, ev, tx) {
            return true;
        }
        if !s.settings.search.text.is_empty() {
            s.settings.search = TextEdit::new("");
            tx.animated();
            return true;
        }
        if s.settings.reset_armed {
            s.settings.reset_armed = false;
            tx.animated();
            return true;
        }
    }
    false
}

// ---- colour helpers -----------------------------------------------------------------------------

fn err_fg(l: &Look) -> Color {
    if l.dark { color("#F28B82") } else { color("#C5221F") }
}

fn err_bg(l: &Look) -> Color {
    err_fg(l).alpha(if l.dark { 0.16 } else { 0.09 })
}

fn err_border(l: &Look) -> Color {
    err_fg(l).alpha(if l.dark { 0.55 } else { 0.45 })
}

/// Quiet structural hairline used for chrome dividers and inner row separators.
fn quiet_line(l: &Look) -> Color {
    if l.dark { l.line } else { l.ink.alpha(0.07) }
}

/// Crisp card outline matching `border-on-surface/10` on Air and theme line in dark mode.
fn card_border(l: &Look) -> Color {
    if l.dark { l.line } else { l.ink.alpha(0.10) }
}

/// Accent ink for selected controls and active status labels: harmonizes with coloured spaces and
/// falls back to Air's calm slate-blue on neutral (Grey/Stone) spaces.
fn active_accent(l: &Look) -> Color {
    if l.dark {
        return l.space;
    }
    let lab = l.space.to_oklab();
    let chroma = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
    if chroma < 0.04 {
        mix_oklab(color(&l.t.colors.query), l.ink, 0.52)
    } else {
        mix_oklab(l.space, l.ink, 0.35)
    }
}

/// Subtle fill wash paired with `active_accent(l)`.
fn active_tint_bg(l: &Look) -> Color {
    if l.dark {
        return l.space.alpha(0.20);
    }
    let lab = l.space.to_oklab();
    let chroma = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
    if chroma < 0.04 { color(&l.t.colors.query).alpha(0.18) } else { l.space.alpha(0.18) }
}

/// Formats a filesystem path cleanly for display, resolving `..` when possible and shortening
/// `$HOME` to `~`.
fn display_path(path: &std::path::Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
        && let Ok(rest) = resolved.strip_prefix(&home)
    {
        return format!("~/{}", rest.display());
    }
    resolved.display().to_string()
}

/// Lifted muted ink in Private night so unselected labels comfortably exceed 4.5:1 AA contrast.
fn muted_fg(l: &Look) -> Color {
    if l.dark { mix_oklab(l.muted, l.ink, 0.22) } else { l.muted }
}

fn field_has_err<'a>(s: &'a State, field: &FeedbackField) -> Option<&'a str> {
    s.settings.feedback.as_ref().filter(|f| f.is_err && &f.field == field).map(|f| f.msg.as_str())
}

// ---- view ---------------------------------------------------------------------------------------

/// Renders the Settings tab inside Lointain's page card (or inside one pane of a split).
pub fn view(s: &State, l: &Look, reduced_transparency: bool, width_override: Option<f32>) -> El {
    let card_w = width_override.unwrap_or_else(|| s.slot.map(|r| r[2]).unwrap_or(1040.0));
    let compact = card_w < 680.0;
    let narrow = card_w < 420.0;
    let content_w = if compact { card_w } else { (card_w - 204.0 - 1.0).max(0.0) };
    let query = s.settings.search.text.trim().to_ascii_lowercase();
    let searching = !query.is_empty();

    let divider = quiet_line(l);
    let header = header_bar(s, l, compact, narrow);
    let body = if compact {
        let pills = compact_nav(s, l, narrow);
        let content = content_pane(s, l, reduced_transparency, &query, searching, true, narrow, content_w);
        col().w_full().min_w(0.0).grow(1.0).min_h(0.0).child(pills).child(el().w_full().h(1.0).fill(divider)).child(content)
    } else {
        let rail = nav_rail(s, l);
        let content = content_pane(s, l, reduced_transparency, &query, searching, false, false, content_w);
        row().w_full().min_w(0.0).grow(1.0).min_h(0.0).child(rail).child(el().w(1.0).h_full().fill(divider)).child(content)
    };

    col()
        .key("settings-root")
        .role("region")
        .label("Lointain Settings")
        .grow(1.0)
        .w_full()
        .min_w(0.0)
        .h_full()
        .radius(s.theme.radius.page)
        .clip_rounded(s.theme.radius.page)
        .fill(l.page)
        .shade(if s.b.in_private() { Some(crate::private::page_glow(l)) } else { l.shadow_page })
        .edge(if s.b.in_private() { crate::private::page_edge(l) } else { l.border_page })
        .child(header)
        .child(el().w_full().h(1.0).fill(divider))
        .child(body)
}

fn header_bar(s: &State, l: &Look, compact: bool, narrow: bool) -> El {
    let badge_bg = if l.dark { l.space.alpha(0.24) } else { l.wash(0.105) };
    let badge_fg = if l.dark { l.space } else { l.ink.alpha(0.68) };
    let badge = row()
        .key("settings-header-badge")
        .size(24.0, 24.0)
        .center()
        .radius(6.0)
        .fill(badge_bg)
        .child(icon(&icons::SETTINGS, 14.5).color(badge_fg));

    let mut search_box = row()
        .key("settings-search-box")
        .h(30.0)
        .px(9.0)
        .gap(6.0)
        .center_y()
        .radius(s.theme.radius.control)
        .fill(if l.dark { l.wash(0.06) } else { l.wash(0.075) })
        .border(1.0, if l.dark { l.line } else { l.ink.alpha(0.09) })
        .child(icon(&icons::SEARCH, 14.0).color(muted_fg(l)))
        .child(
            text_input(&s.settings.search, l.font(12.0, 450.0))
                .key("settings-search")
                .autofocus()
                .single_line()
                .label("Search settings")
                .placeholder(if narrow { "Search…" } else { "Search settings…" }, muted_fg(l))
                .color(l.ink)
                .caret(l.accent, l.accent.alpha(0.3))
                .grow(1.0)
                .min_w(0.0)
                .h(26.0)
                .align_y(rune::Align::Center)
                .on_edit(|s: &mut State| &mut s.settings.search)
                .on_input_change(|s: &mut State, tx| {
                    ensure_settings_active(s);
                    s.settings.recording_key = None;
                    s.settings.pending_conflict = None;
                    tx.instant();
                })
                .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                    if ev.key == Key::Escape && !s.settings.search.text.is_empty() {
                        s.settings.search = TextEdit::new("");
                        tx.animated();
                        return true;
                    }
                    false
                }),
        );
    search_box = if narrow {
        search_box.grow(1.0).min_w(0.0)
    } else if compact {
        search_box.grow(1.0).min_w(0.0).max_w(220.0)
    } else {
        search_box.w(240.0)
    };
    if !s.settings.search.text.is_empty() {
        search_box = search_box.child(
            row()
                .key("settings-search-clear")
                .size(24.0, 24.0)
                .center()
                .radius(6.0)
                .role("button")
                .focusable(true)
                .label("Clear search")
                .cursor(Cursor::Pointer)
                .hover_fill(l.wash(0.10))
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    s.settings.search = TextEdit::new("");
                    tx.animated();
                })
                .child(icon(&icons::CLOSE, 11.0).color(muted_fg(l))),
        );
    }

    let mut bar = row()
        .key("settings-header")
        .w_full()
        .min_w(0.0)
        .h(if compact { 44.0 } else { 50.0 })
        .px(if narrow { 10.0 } else if compact { 12.0 } else { 20.0 })
        .gap(if narrow { 8.0 } else { 12.0 })
        .center_y()
        .fill(l.wash(0.025));

    if narrow {
        bar = bar.child(badge).child(search_box);
        return bar;
    }

    let title_group = row()
        .gap(8.0)
        .center_y()
        .child(badge)
        .child(text("Settings").font(l.font(if compact { 14.5 } else { 15.5 }, 650.0).tracking(-0.2)).color(l.ink));
    bar = bar.child(title_group);

    // Non-error confirmation pill in wide header (auto-fades after 3s in poll).
    if !compact
        && let Some(fb) = &s.settings.feedback
        && !fb.is_err
    {
        let pill_bg = if l.dark { l.space.alpha(0.22) } else { l.wash(0.105) };
        let pill_fg = l.ink;
        bar = bar.child(
            row()
                .key("settings-feedback")
                .h(24.0)
                .px(10.0)
                .gap(5.0)
                .center_y()
                .radius(12.0)
                .fill(pill_bg)
                .child(icon(&icons::CHECK, 11.5).color(if l.dark { l.space } else { muted_fg(l) }))
                .child(text(fb.msg.clone()).font(l.font(12.0, 500.0)).color(pill_fg).truncate()),
        );
    }

    bar.child(spacer()).child(search_box)
}

fn nav_rail(s: &State, l: &Look) -> El {
    let mut rail = col()
        .key("settings-nav")
        .role("tablist")
        .focus_group()
        .label("Settings sections")
        .w(204.0)
        .h_full()
        .px(10.0)
        .py(16.0)
        .gap(3.0)
        .fill(l.wash(0.025));

    let searching = !s.settings.search.text.trim().is_empty();
    for sec in Section::ALL {
        let active = !searching && s.settings.section == sec;
        let mut item = row()
            .key(format!("settings-nav-{}", sec.id()))
            .role("tab")
            .focusable(true)
            .focus_selected(active)
            .label(sec.title().to_string())
            .w_full()
            .h(34.0)
            .px(10.0)
            .gap(10.0)
            .center_y()
            .radius(s.theme.radius.control)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| switch_section(s, sec, tx))
            .on_key(move |s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                Key::Down => {
                    if sec == Section::Extensions {
                        tx.focus("settings-chrome-privacy", true);
                    } else {
                        let next = sec.step(1);
                        switch_section(s, next, tx);
                        tx.focus(format!("settings-nav-{}", next.id()), true);
                    }
                    true
                }
                Key::Up => {
                    let prev = sec.step(-1);
                    switch_section(s, prev, tx);
                    tx.focus(format!("settings-nav-{}", prev.id()), true);
                    true
                }
                _ => false,
            });
        let fg = if active { l.ink } else { l.ink.alpha(0.82) };
        let ic = if active {
            if l.dark { l.space } else { l.ink.alpha(0.72) }
        } else {
            muted_fg(l)
        };
        item = if active {
            item.fill(if l.dark { l.ink.alpha(0.11) } else { l.page })
                .shadow(1.0, 4.0, if l.dark { Color::BLACK.alpha(0.35) } else { Color::BLACK.alpha(0.065) })
                .edge(l.border_tab)
        } else {
            item.hover_fill(l.wash(0.055))
        };
        rail = rail.child(item.child(icon(sec.icon(), 15.0).color(ic)).child(text(sec.title().to_string()).font(if active { l.strong() } else { l.body() }).color(fg).truncate()));
    }

    let config_btn = row()
        .key("settings-open-folder")
        .role("button")
        .focusable(true)
        .label("Open config folder")
        .w_full()
        .h(32.0)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(s.theme.radius.control)
        .hover_fill(l.wash(0.055))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| s.run(Action::OpenConfig, tx))
        .on_key(|_s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
            Key::Up => {
                tx.focus("settings-chrome-privacy", true);
                true
            }
            _ => false,
        })
        .child(icon(&icons::FOLDER, 14.5).color(muted_fg(l)))
        .child(text("Config folder").font(l.font(12.0, 450.0)).color(if l.dark { muted_fg(l) } else { l.ink.alpha(0.78) }));

    let chrome_btn = row()
        .key("settings-chrome-privacy")
        .role("button")
        .focusable(true)
        .label("Passwords, cookies and site permissions")
        .w_full()
        .h(32.0)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(s.theme.radius.control)
        .hover_fill(l.wash(0.055))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| s.run(Action::ChromiumSettings, tx))
        .on_key(|_s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
            Key::Up => {
                tx.focus("settings-nav-extensions", true);
                true
            }
            Key::Down => {
                tx.focus("settings-open-folder", true);
                true
            }
            _ => false,
        })
        .child(icon(&icons::LOCK, 14.5).color(muted_fg(l)))
        .child(text("Passwords & privacy").font(l.font(12.0, 450.0)).color(if l.dark { muted_fg(l) } else { l.ink.alpha(0.78) }).truncate());

    rail.child(spacer())
        .child(el().w_full().h(1.0).fill(quiet_line(l)).mx(8.0).mb(5.0))
        .child(chrome_btn)
        .child(config_btn)
}

fn compact_nav(s: &State, l: &Look, narrow: bool) -> El {
    let mut bar = row()
        .key(if narrow { "settings-nav-narrow" } else { "settings-nav-compact" })
        .role("tablist")
        .focus_group()
        .label("Settings sections")
        .w_full()
        .min_w(0.0)
        .h(36.0)
        .px(6.0)
        .gap(4.0)
        .center_y()
        .fill(l.wash(0.024));
    let searching = !s.settings.search.text.trim().is_empty();
    for sec in Section::ALL {
        let active = !searching && s.settings.section == sec;
        let mut pill = row()
            .key(format!("settings-nav-{}", sec.id()))
            .role("tab")
            .focusable(true)
            .focus_selected(active)
            .label(sec.title().to_string())
            .grow(1.0)
            .w(0.0)
            .min_w(0.0)
            .h(26.0)
            .px(if narrow { 4.0 } else { 8.0 })
            .gap(5.0)
            .center()
            .radius(s.theme.radius.control)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| switch_section(s, sec, tx))
            .on_key(move |s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                Key::Right => {
                    let next = sec.step(1);
                    switch_section(s, next, tx);
                    tx.focus(format!("settings-nav-{}", next.id()), true);
                    true
                }
                Key::Left => {
                    let prev = sec.step(-1);
                    switch_section(s, prev, tx);
                    tx.focus(format!("settings-nav-{}", prev.id()), true);
                    true
                }
                _ => false,
            });
        pill = if narrow {
            let ic = if active {
                if l.dark { l.space } else { mix_oklab(l.space, l.ink, 0.45) }
            } else {
                muted_fg(l)
            };
            pill.child(icon(sec.icon(), 14.0).color(ic))
        } else {
            pill.child(
                text(sec.title().to_string())
                    .font(l.font(11.5, if active { 650.0 } else { 500.0 }))
                    .color(if active { l.ink } else { muted_fg(l) })
                    .truncate(),
            )
        };
        pill = if active {
            pill.fill(if l.dark { l.ink.alpha(0.14) } else { l.page }).border(1.0, l.line)
        } else {
            pill.hover_fill(l.wash(0.06))
        };
        bar = bar.child(pill);
    }
    bar
}

#[allow(clippy::too_many_arguments)]
fn content_pane(
    s: &State,
    l: &Look,
    reduced_transparency: bool,
    query: &str,
    searching: bool,
    compact: bool,
    narrow: bool,
    content_w: f32,
) -> El {
    let pad_x = if narrow { 10.0 } else if compact { 14.0 } else { 32.0 };
    let pad_y = if narrow { 10.0 } else if compact { 14.0 } else { 28.0 };
    let gap = if narrow { 10.0 } else if compact { 12.0 } else { 20.0 };
    let card_pad = if compact { 12.0 } else { 16.0 };
    let card_avail_w = (content_w - 2.0 * pad_x).min(680.0).max(0.0);
    let card_inner_w = (card_avail_w - 2.0 * card_pad).max(0.0);

    let mut inner = col()
        .key(if searching { "settings-search-results".to_string() } else { format!("settings-sec-{}", s.settings.section.id()) })
        .w_full()
        .min_w(0.0)
        .max_w(680.0)
        .gap(gap);

    // Global error banner (full width, wrapping, never truncated) or compact confirmation banner.
    if let Some(fb) = &s.settings.feedback
        && fb.field == FeedbackField::Global
        && (fb.is_err || compact)
    {
        let bg = if fb.is_err { err_bg(l) } else { l.space.alpha(if l.dark { 0.20 } else { 0.12 }) };
        let fg = if fb.is_err { err_fg(l) } else { l.ink };
        let bd = if fb.is_err { err_border(l) } else { l.line };
        let mut banner = row()
            .key("settings-global-feedback")
            .w_full()
            .min_w(0.0)
            .px(12.0)
            .py(8.0)
            .gap(8.0)
            .center_y()
            .radius(s.theme.radius.control)
            .fill(bg)
            .border(1.0, bd)
            .child(text(fb.msg.clone()).font(l.small()).color(fg).wrap().grow(1.0).min_w(0.0));
        if fb.is_err {
            banner = banner.child(
                row()
                    .key("settings-feedback-dismiss")
                    .role("button")
                    .focusable(true)
                    .label("Dismiss error")
                    .size(24.0, 24.0)
                    .center()
                    .radius(6.0)
                    .cursor(Cursor::Pointer)
                    .hover_fill(l.wash(0.10))
                    .on_press(|s: &mut State, tx: &mut rune::Tx| {
                        s.settings.feedback = None;
                        tx.animated();
                    })
                    .child(icon(&icons::CLOSE, 11.0).color(fg)),
            );
        }
        inner = inner.child(banner);
    }

    if searching {
        let mut any = false;
        for sec in Section::ALL {
            let cards = section_cards(s, l, sec, reduced_transparency, Some(query), compact, narrow, card_inner_w);
            if !cards.is_empty() {
                any = true;
                inner = inner.child(text(sec.title().to_uppercase()).font(l.label()).color(muted_fg(l)));
                for card in cards {
                    inner = inner.child(card);
                }
            }
        }
        if !any {
            inner = inner.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .py(36.0)
                    .items_center()
                    .gap(12.0)
                    .child(icon(&icons::SEARCH, 26.0).color(muted_fg(l).alpha(0.5)))
                    .child(text(format!("No settings match \"{}\"", s.settings.search.text.trim())).font(l.strong()).color(l.ink).wrap())
                    .child(text("Passwords, cookies, and site permissions live in Chromium settings.").font(l.small()).color(muted_fg(l)).wrap())
                    .child(
                        row()
                            .gap(8.0)
                            .flex_wrap()
                            .center()
                            .child(action_button(l, s.theme.radius.control, "Clear search", false, |s, tx| {
                                s.settings.search = TextEdit::new("");
                                tx.animated();
                            }))
                            .child(action_button(l, s.theme.radius.control, "Open Chromium settings", false, |s, tx| {
                                s.run(Action::ChromiumSettings, tx);
                            })),
                    ),
            );
        }
    } else if s.settings.section == Section::General && s.bookmark_import.active {
        inner = inner.child(crate::bookmark_import::view(s, l, compact, narrow));
    } else {
        let sec = s.settings.section;
        if !compact {
            inner = inner.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(3.0)
                    .child(text(sec.title().to_string()).font(l.font(22.0, 650.0).tracking(-0.5)).color(l.ink))
                    .child(text(sec.subtitle().to_string()).font(l.font(13.0, 450.0)).color(muted_fg(l)).wrap()),
            );
        } else if narrow {
            inner = inner.child(text(sec.title().to_string()).font(l.strong()).color(l.ink));
        }
        for card in section_cards(s, l, sec, reduced_transparency, None, compact, narrow, card_inner_w) {
            inner = inner.child(card);
        }
    }

    let pane = col()
        .key("settings-content")
        .grow(1.0)
        .min_w(0.0)
        .scroll(ScrollSpec::default())
        .child(col().w_full().min_w(0.0).items_center().px(pad_x).py(pad_y).child(inner));
    if compact {
        pane.w_full().h(0.0)
    } else {
        pane.w(0.0).h_full()
    }
}

fn matches_query(query: Option<&str>, haystack: &str) -> bool {
    let Some(q) = query else { return true };
    let h = haystack.to_ascii_lowercase();
    q.split_whitespace().all(|w| h.contains(w))
}

#[allow(clippy::too_many_arguments)]
fn section_cards(
    s: &State,
    l: &Look,
    sec: Section,
    reduced_transparency: bool,
    query: Option<&str>,
    compact: bool,
    narrow: bool,
    card_inner_w: f32,
) -> Vec<El> {
    match sec {
        Section::Appearance => appearance_cards(s, l, reduced_transparency, query, compact, narrow),
        Section::General => general_cards(s, l, query, compact, narrow),
        Section::Shortcuts => shortcuts_cards(s, l, query, compact, narrow),
        Section::Extensions => extensions_cards(s, l, query, compact, narrow, card_inner_w),
    }
}

// ---- Appearance section -------------------------------------------------------------------------

fn appearance_cards(s: &State, l: &Look, reduced_transparency: bool, query: Option<&str>, compact: bool, narrow: bool) -> Vec<El> {
    let mut out = vec![];
    let r = s.theme.radius.control;

    // Wide live miniature browser preview (shown on desktop widths so compact opens straight onto controls).
    if query.is_none() && !compact {
        out.push(live_window_preview(s, l, reduced_transparency));
    }

    // Space colour section (quiet divider, Space selector segmented switch, swatches, Custom hex/Apply).
    if matches_query(query, "space colour color tint swatch palette hex grey gray blue appearance") {
        let mut sec = col().key("settings-card-space-colour").w_full().min_w(0.0).gap(14.0);
        if !compact {
            sec = sec.child(el().key("settings-space-colour-divider").w_full().h(1.0).fill(quiet_line(l))).pt(2.0);
        }
        if s.b.in_private() {
            sec = sec
                .child(text("Space colour").font(l.font(15.5, 650.0).tracking(-0.2)).color(l.ink))
                .child(
                    text("Private browsing keeps its own look. Switch to a normal space to pick a space colour.")
                        .font(l.small())
                        .color(muted_fg(l))
                        .wrap(),
                );
            out.push(sec);
        } else {
            let space_id = target_space_id(s);
            let sp = s.b.space(space_id).unwrap_or_else(|| s.b.current());

            let normal_spaces: Vec<&lointain_core::Space> = s.b.spaces.iter().filter(|sp| !sp.private).collect();
            let space_picker = if normal_spaces.len() > 1 {
                let mut picker = row()
                    .key("settings-space-picker")
                    .role("radiogroup")
                    .focus_group()
                    .label("Space to colour")
                    .padding(2.0)
                    .gap(2.0)
                    .radius(r)
                    .fill(l.wash(0.055))
                    .border(1.0, quiet_line(l))
                    .center_y();
                if narrow {
                    picker = picker.w_full().min_w(0.0);
                }
                for space in normal_spaces {
                    let sid = space.id;
                    let selected = sid == space_id;
                    let hex_for_space = space.color.clone();
                    let mut seg = row()
                        .key(format!("settings-pick-space-{}", sid.0))
                        .role("radio")
                        .checked(selected)
                        .focusable(true)
                        .focus_selected(selected)
                        .label(format!("Colour for {}", space.name))
                        .h(26.0)
                        .px(if narrow { 6.0 } else { 11.0 })
                        .center()
                        .radius((r - 2.0).max(4.0))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                            s.settings.colour_space = Some(sid);
                            s.settings.custom_hex = TextEdit::new(hex_for_space.as_deref().unwrap_or(""));
                            tx.animated();
                        })
                        .child(
                            text(space.name.clone())
                                .font(l.font(if narrow { 11.0 } else { 12.0 }, if selected { 600.0 } else { 500.0 }))
                                .color(if selected { l.ink } else { muted_fg(l) })
                                .truncate(),
                        );
                    if narrow {
                        seg = seg.grow(1.0).w(0.0).min_w(0.0);
                    }
                    seg = if selected {
                        seg.fill(if l.dark { l.ink.alpha(0.16) } else { l.page })
                            .shadow(1.0, 3.0, if l.dark { Color::BLACK.alpha(0.35) } else { Color::BLACK.alpha(0.08) })
                    } else {
                        seg.hover_fill(l.wash(0.05))
                    };
                    picker = picker.child(seg);
                }
                Some(picker)
            } else {
                None
            };

            let heading = text("Space colour").font(l.font(15.5, 650.0).tracking(-0.2)).color(l.ink);
            let head_el = match space_picker {
                Some(picker) if narrow => col().key("settings-space-colour-head").w_full().min_w(0.0).gap(8.0).child(heading).child(picker),
                Some(picker) => row().key("settings-space-colour-head").w_full().min_w(0.0).gap(12.0).flex_wrap().center_y().child(heading).child(spacer()).child(picker),
                None => row().key("settings-space-colour-head").w_full().min_w(0.0).child(heading),
            };
            sec = sec.child(head_el);

            let show_labels = s.config.icon_labels;
            let mut swatches = row()
                .key("settings-swatches")
                .role("radiogroup")
                .focus_group()
                .label(format!("Colour for {}", sp.name))
                .w_full()
                .min_w(0.0)
                .gap(if show_labels { 6.0 } else { 8.0 })
                .center_y()
                .flex_wrap();
            let ring_col = if l.dark { l.ink } else { color("#273444") };
            let dot_hairline = if l.dark { Color::WHITE.alpha(0.14) } else { l.ink.alpha(0.11) };
            for &i in &SWATCH_ORDER {
                let name = SWATCHES[i];
                let c = color(s.theme.space_color(i));
                let on = sp.color.is_none() && sp.hue % SWATCHES.len() == i;
                if show_labels {
                    swatches = swatches.child(
                        row()
                            .key(format!("settings-swatch-{i}"))
                            .role("radio")
                            .checked(on)
                            .focusable(true)
                            .focus_selected(on)
                            .label(format!("Colour {name}"))
                            .h(30.0)
                            .pl(6.0)
                            .pr(10.0)
                            .gap(6.0)
                            .center_y()
                            .radius(15.0)
                            .cursor(Cursor::Pointer)
                            .fill(if on { c.alpha(0.24) } else { l.wash(0.04) })
                            .border(if on { 1.5 } else { 1.0 }, if on { ring_col } else { card_border(l) })
                            .hover_fill(c.alpha(0.18))
                            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                                set_space_colour_for(s, space_id, SpaceColor::Palette(i), name);
                                s.settings.custom_hex = TextEdit::new("");
                                tx.animated();
                            })
                            .child(el().size(14.0, 14.0).radius(7.0).fill(c).border(1.0, dot_hairline))
                            .child(text(name.to_string()).font(l.font(12.0, if on { 650.0 } else { 500.0 })).color(l.ink)),
                    );
                } else {
                    swatches = swatches.child(
                        row()
                            .key(format!("settings-swatch-{i}"))
                            .role("radio")
                            .checked(on)
                            .focusable(true)
                            .focus_selected(on)
                            .label(format!("Colour {name}"))
                            .size(36.0, 36.0)
                            .center()
                            .radius(18.0)
                            .cursor(Cursor::Pointer)
                            .border(2.0, if on { ring_col } else { Color::TRANSPARENT })
                            .hover_fill(l.wash(0.06))
                            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                                set_space_colour_for(s, space_id, SpaceColor::Palette(i), name);
                                s.settings.custom_hex = TextEdit::new("");
                                tx.animated();
                            })
                            .child(el().size(28.0, 28.0).radius(14.0).fill(c).border(1.0, dot_hairline)),
                    );
                }
            }
            sec = sec.child(swatches);

            let hex_err = field_has_err(s, &FeedbackField::CustomHex);
            let saved_hex = sp.color.as_deref().unwrap_or("");
            let hex_dirty = !s.settings.custom_hex.text.trim().eq_ignore_ascii_case(saved_hex);
            let hex_placeholder = sp.color(&s.theme).to_ascii_uppercase();
            let mut hex_controls = row()
                .gap(8.0)
                .center_y()
                .child(
                    row()
                        .w(if narrow { 98.0 } else { 114.0 })
                        .h(32.0)
                        .px(10.0)
                        .center_y()
                        .radius(r)
                        .fill(l.wash(0.045))
                        .border(1.0, if hex_err.is_some() { err_border(l) } else { card_border(l) })
                        .child(
                            text_input(&s.settings.custom_hex, l.body())
                                .key("settings-hex-input")
                                .single_line()
                                .label("Custom space hex colour")
                                .placeholder(&hex_placeholder, muted_fg(l))
                                .color(l.ink)
                                .caret(l.accent, l.accent.alpha(0.3))
                                .grow(1.0)
                                .min_w(0.0)
                                .h(28.0)
                                .align_y(rune::Align::Center)
                                .on_edit(|s: &mut State| &mut s.settings.custom_hex)
                                .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                                    if ev.key == Key::Enter {
                                        apply_custom_hex(s);
                                        tx.animated();
                                        return true;
                                    }
                                    false
                                }),
                        ),
                )
                .child(action_button(l, r, "Apply", hex_dirty, |s, tx| {
                    apply_custom_hex(s);
                    tx.animated();
                }));
            if hex_dirty {
                hex_controls = hex_controls.child(text("Unsaved").font(l.font(11.0, 550.0)).color(muted_fg(l)));
            }
            let hex_row = if narrow {
                col()
                    .key("settings-space-colour-hex")
                    .w_full()
                    .min_w(0.0)
                    .gap(6.0)
                    .child(text("Custom hex").font(l.body()).color(l.ink))
                    .child(hex_controls.flex_wrap())
            } else {
                row()
                    .key("settings-space-colour-hex")
                    .w_full()
                    .min_w(0.0)
                    .gap(12.0)
                    .flex_wrap()
                    .center_y()
                    .child(text("Custom hex").font(l.body()).color(l.ink))
                    .child(spacer())
                    .child(hex_controls)
            };
            sec = sec.child(hex_row);
            if let Some(msg) = hex_err {
                sec = sec.child(inline_err_text(l, msg));
            }
            out.push(sec);
        }
    }

    // All spaces section (quiet top divider, clean rows with hairlines matching Settings.png).
    let mut rows: Vec<El> = vec![];
    if matches_query(query, "transparency glass frost window frame desktop shows through blur opacity appearance") {
        let solid_private = s.b.in_private() && crate::private::is_night(s);
        let disabled = solid_private || reduced_transparency;
        let note = if solid_private {
            Some("Private night look stays solid; change transparency from a normal space.")
        } else if reduced_transparency {
            Some("Reduce Transparency is enabled in macOS System Settings.")
        } else {
            None
        };
        let effective_level = if solid_private || reduced_transparency { "none" } else { s.config.transparency.as_str() };
        let opts: Vec<(&'static str, String)> = TRANSPARENCY.iter().map(|&(v, _)| (v, cap_title(v))).collect();
        let seg = segmented(
            l,
            r,
            "settings-glass",
            &opts,
            effective_level,
            disabled,
            compact || narrow,
            |s, val, tx| {
                set_transparency(s, val);
                tx.animated();
            },
        );
        rows.push(appearance_row(l, "Window transparency", note, seg, compact || narrow));
    }

    if matches_query(query, "page colour color scheme light dark mode system websites macos appearance") {
        let seg = segmented(
            l,
            r,
            "settings-scheme",
            &[("light", "Light".into()), ("system", "System".into()), ("dark", "Dark".into())],
            &s.config.pages.scheme,
            false,
            compact || narrow,
            |s, val, tx| {
                set_page_scheme(s, val);
                tx.animated();
            },
        );
        rows.push(appearance_row(l, "Page colour scheme", None, seg, compact || narrow));
    }

    if matches_query(query, "private browsing look night theme dark incognito appearance") {
        let seg = segmented(
            l,
            r,
            "settings-private",
            &[("night", "Night".into()), ("theme", "Air".into())],
            &s.config.private.look,
            false,
            compact || narrow,
            |s, val, tx| {
                set_private_look(s, val);
                tx.animated();
            },
        );
        rows.push(appearance_row(l, "Private browsing look", None, seg, compact || narrow));
    }

    if matches_query(query, "icon labels minimalist compact captions text pickers appearance") {
        rows.push(appearance_row(
            l,
            "Show labels on icon pickers",
            None,
            toggle_switch(l, "settings-toggle-icon-labels", "Show labels on icon pickers", s.config.icon_labels, |s, tx| {
                toggle_icon_labels(s);
                tx.animated();
            }),
            false,
        ));
    }

    if !rows.is_empty() {
        let mut all_spaces = col()
            .key("settings-card-all-spaces")
            .w_full()
            .min_w(0.0)
            .gap(0.0)
            .child(el().w_full().h(1.0).fill(quiet_line(l)))
            .child(
                text("All spaces")
                    .font(l.font(15.5, 650.0).tracking(-0.2))
                    .color(l.ink)
                    .pt(14.0)
                    .pb(6.0),
            );
        for (idx, row_el) in rows.into_iter().enumerate() {
            if idx > 0 {
                all_spaces = all_spaces.child(el().w_full().h(1.0).fill(quiet_line(l)));
            }
            all_spaces = all_spaces.child(row_el);
        }
        out.push(all_spaces);
    }
    out
}

fn appearance_row(l: &Look, title: &str, note: Option<&str>, control: El, stack: bool) -> El {
    let info = match note {
        Some(desc) => col()
            .min_w(0.0)
            .gap(2.0)
            .child(text(title.to_string()).font(l.body()).color(l.ink).wrap())
            .child(text(desc.to_string()).font(l.small()).color(muted_fg(l)).wrap()),
        None => col().min_w(0.0).child(text(title.to_string()).font(l.body()).color(l.ink).wrap()),
    };
    if stack {
        col().w_full().min_w(0.0).py(10.0).gap(8.0).child(info.w_full()).child(control)
    } else {
        row().w_full().min_w(0.0).py(12.0).gap(16.0).center_y().child(info.grow(1.0).min_w(0.0)).child(control)
    }
}

/// Wide live miniature browser reflecting space colour, transparency level, page colour scheme
/// (Light / System / Dark), and the faded Alpine start screen via `start::horizon_pixels()`.
fn live_window_preview(s: &State, l: &Look, reduced_transparency: bool) -> El {
    let space_id = target_space_id(s);
    let sp = s.b.space(space_id).unwrap_or_else(|| s.b.current());
    let active_colour = if s.b.in_private() {
        if crate::private::is_night(s) { "Night".to_string() } else { "Air theme".to_string() }
    } else {
        sp.color.clone().unwrap_or_else(|| SWATCHES[sp.hue % SWATCHES.len()].to_string())
    };
    let solid_private = s.b.in_private() && crate::private::is_night(s);
    let trans_label = if solid_private {
        "Solid (Private night)".to_string()
    } else if reduced_transparency {
        "Solid (Reduce Transparency)".to_string()
    } else {
        format!("Transparency: {}", cap_title(&s.config.transparency))
    };

    // Strength mirrors the transparency levels (None strongest -> High lightest over white).
    let tint_strength: f32 = if solid_private || reduced_transparency {
        1.0
    } else {
        match s.config.transparency.to_ascii_lowercase().as_str() {
            "none" => 0.96,
            "low" => 0.80,
            "high" => 0.44,
            _ => 0.64,
        }
    };
    let preview_look = if s.b.in_private() {
        l.clone()
    } else {
        Look::new(&s.theme, sp.color(&s.theme))
    };
    let preview_space = preview_look.space;
    let (outer_fill, mini_sidebar_fill, outer_border, window_border) = if s.b.in_private() && crate::private::is_night(s) {
        let m = crate::private::mark(l);
        (
            mix_oklab(l.frame, m, 0.12),
            l.frame,
            m.alpha(0.32),
            m.alpha(0.45),
        )
    } else if l.dark {
        (
            mix_oklab(l.surface, preview_space, 0.14),
            preview_look.frame,
            l.line,
            l.ink.alpha(0.20),
        )
    } else {
        // Use Look::new's normalized frame so Grey (#F3F3F3), Stone, pastel swatches, and custom
        // hexes all match the real browser chrome while still responding to transparency level.
        let lab = preview_space.to_oklab();
        let neutral = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt() < 0.03;
        let mat_target = if neutral { mix_oklab(preview_look.frame, color("#EAEAE7"), 0.45) } else { preview_look.frame };
        let mat = mix_oklab(Color::WHITE, mat_target, tint_strength.clamp(0.45, 1.0));
        let sidebar = mix_oklab(Color::WHITE, preview_look.frame, tint_strength.clamp(0.42, 1.0));
        (mat, sidebar, l.ink.alpha(0.11), l.ink.alpha(0.10))
    };

    let dot_outline = if l.dark { Color::WHITE.alpha(0.24) } else { l.ink.alpha(0.22) };
    let mini_sidebar = col()
        .w(112.0)
        .h_full()
        .padding(8.0)
        .justify_between()
        .fill(mini_sidebar_fill)
        .border_sides([0.0, 1.0, 0.0, 0.0], quiet_line(l))
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    row()
                        .gap(4.0)
                        .child(el().size(6.0, 6.0).radius(3.0).fill(l.ink.alpha(0.24)))
                        .child(el().size(6.0, 6.0).radius(3.0).fill(l.ink.alpha(0.24)))
                        .child(el().size(6.0, 6.0).radius(3.0).fill(l.ink.alpha(0.24))),
                )
                .child(el().w_full().h(14.0).mt(4.0).radius(4.0).fill(l.ink.alpha(0.09)))
                .child(el().w(56.0).h(8.0).mt(4.0).radius(3.0).fill(l.ink.alpha(0.09)))
                .child(el().w_full().h(12.0).mt(2.0).radius(4.0).fill(if l.dark { l.ink.alpha(0.15) } else { Color::WHITE.alpha(0.85) }))
                .child(el().w(76.0).h(10.0).radius(3.0).fill(l.ink.alpha(0.055))),
        )
        .child(
            row()
                .gap(4.0)
                .center_y()
                .child(el().size(8.0, 8.0).radius(4.0).fill(preview_space).border(1.0, dot_outline))
                .child(el().size(6.0, 6.0).radius(3.0).fill(l.ink.alpha(0.20))),
        );

    let bar_hint = s.keymap.hint("bar.open");
    let go_label = if s.b.in_private() {
        if bar_hint.is_empty() { "Go anywhere, privately".to_string() } else { format!("Go anywhere, privately {bar_hint}") }
    } else if bar_hint.is_empty() {
        "Go anywhere".to_string()
    } else {
        format!("Go anywhere {bar_hint}")
    };

    const MINI_H: f32 = 192.0;
    const MINI_HORIZON_H: f32 = 119.0; // ~62% of 192px, matching Settings.html

    let scheme = s.config.pages.scheme.to_ascii_lowercase();
    let mini_page = if s.b.in_private() {
        let page_bg = l.page;
        let page_ink = l.ink;
        let page_muted = muted_fg(l);
        let mark_c = crate::private::mark_ink(l);
        col()
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .fill(page_bg)
            .items_center()
            .justify_center()
            .gap(8.0)
            .child(
                row()
                    .gap(6.0)
                    .center_y()
                    .child(icon(&icons::MASK, 15.0).color(mark_c))
                    .child(text("Private").font(l.font(13.0, 600.0)).color(page_ink)),
            )
            .child(
                row()
                    .h(24.0)
                    .px(10.0)
                    .center_y()
                    .radius(6.0)
                    .fill(page_ink.alpha(0.06))
                    .border(1.0, crate::private::mark(l).alpha(0.28))
                    .child(text(go_label).font(l.font(11.0, 500.0)).color(page_muted)),
            )
    } else if scheme == "dark" {
        let dark_bg = color("#18181D");
        let dark_ink = Color::WHITE.alpha(0.92);
        let dark_muted = Color::WHITE.alpha(0.65);
        col()
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .fill(dark_bg)
            .items_center()
            .justify_center()
            .gap(8.0)
            .child(
                row()
                    .gap(6.0)
                    .center_y()
                    .child(el().size(8.0, 8.0).radius(4.0).fill(preview_space).border(1.0, Color::WHITE.alpha(0.24)))
                    .child(text(sp.name.clone()).font(l.font(13.0, 600.0)).color(dark_ink)),
            )
            .child(
                row()
                    .h(24.0)
                    .w(160.0)
                    .px(9.0)
                    .center_y()
                    .radius(6.0)
                    .fill(Color::WHITE.alpha(0.07))
                    .border(1.0, Color::WHITE.alpha(0.14))
                    .child(text(go_label).font(l.font(11.0, 500.0)).color(dark_muted)),
            )
    } else if scheme == "system" {
        let mut light_half = col().grow(1.0).min_w(0.0).h_full().fill(Color::WHITE);
        if !l.dark {
            light_half = light_half.child(
                el().key("settings-preview-horizon")
                    .pin(Some(0.0), None, Some(0.0), Some(0.0))
                    .h(MINI_HORIZON_H)
                    .inert()
                    .clip_fade_linear(0.0, MINI_HORIZON_H, 0.0, 0.0)
                    .child(
                        el().key("settings-preview-horizon-image")
                            .w_full()
                            .h_full()
                            .pixels_fit(crate::start::horizon_pixels(), SurfaceFit::Fill)
                            .opacity(crate::start::HORIZON_BOTTOM_OPACITY),
                    ),
            );
        }
        let dark_half = col().grow(1.0).min_w(0.0).h_full().fill(color("#18181D"));
        let chip_ink = color("#171717");
        let chip_muted = color("#525257");
        el().grow(1.0)
            .min_w(0.0)
            .h_full()
            .child(row().w_full().h_full().child(light_half).child(dark_half))
            .child(
                col()
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .items_center()
                    .justify_center()
                    .gap(8.0)
                    .child(
                        row()
                            .h(24.0)
                            .px(10.0)
                            .gap(6.0)
                            .center_y()
                            .radius(12.0)
                            .fill(Color::WHITE.alpha(0.92))
                            .border(1.0, Color::BLACK.alpha(0.08))
                            .child(el().size(8.0, 8.0).radius(4.0).fill(preview_space).border(1.0, chip_ink.alpha(0.22)))
                            .child(text(sp.name.clone()).font(l.font(12.5, 600.0)).color(chip_ink)),
                    )
                    .child(
                        row()
                            .h(24.0)
                            .w(160.0)
                            .px(9.0)
                            .center_y()
                            .radius(6.0)
                            .fill(Color::WHITE.alpha(0.92))
                            .border(1.0, Color::BLACK.alpha(0.10))
                            .child(text(go_label).font(l.font(11.0, 500.0)).color(chip_muted)),
                    ),
            )
    } else {
        // Light scheme: crisp white start screen with bottom-anchored faded Alpine horizon.
        let page_ink = color("#171717");
        let page_muted = color("#525257").alpha(0.75);
        let mut page = el().grow(1.0).min_w(0.0).h_full().fill(Color::WHITE);
        if !l.dark {
            page = page.child(
                el().key("settings-preview-horizon")
                    .pin(Some(0.0), None, Some(0.0), Some(0.0))
                    .h(MINI_HORIZON_H)
                    .inert()
                    .clip_fade_linear(0.0, MINI_HORIZON_H, 0.0, 0.0)
                    .child(
                        el().key("settings-preview-horizon-image")
                            .w_full()
                            .h_full()
                            .pixels_fit(crate::start::horizon_pixels(), SurfaceFit::Fill)
                            .opacity(crate::start::HORIZON_BOTTOM_OPACITY),
                    ),
            );
        }
        page.child(
            col()
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .items_center()
                .justify_center()
                .gap(8.0)
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(el().size(8.0, 8.0).radius(4.0).fill(preview_space).border(1.0, page_ink.alpha(0.22)))
                        .child(text(sp.name.clone()).font(l.font(13.0, 600.0)).color(page_ink)),
                )
                .child(
                    row()
                        .h(24.0)
                        .w(160.0)
                        .px(9.0)
                        .center_y()
                        .radius(6.0)
                        .fill(page_ink.alpha(0.05))
                        .border(1.0, page_ink.alpha(0.10))
                        .child(text(go_label).font(l.font(11.0, 500.0)).color(page_muted)),
                ),
        )
    };

    let mini_browser = row()
        .w_full()
        .min_w(0.0)
        .h(MINI_H)
        .radius(8.0)
        .clip_rounded(8.0)
        .border(1.0, window_border)
        .shadow(1.0, 4.0, if l.dark { Color::BLACK.alpha(0.35) } else { Color::BLACK.alpha(0.06) })
        .child(mini_sidebar)
        .child(mini_page);

    let frame = col()
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .radius(12.0)
        .fill(outer_fill)
        .border(1.0, outer_border)
        .child(mini_browser);

    let caption = row()
        .w_full()
        .min_w(0.0)
        .px(4.0)
        .gap(12.0)
        .center_y()
        .child(
            text(format!("{} · {} · {} · Pages: {}", sp.name, active_colour, trans_label, cap_title(&s.config.pages.scheme)))
                .font(l.font(11.5, 500.0))
                .color(muted_fg(l))
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(text("Live preview").font(l.font(11.5, 500.0)).color(muted_fg(l).alpha(0.75)));

    col()
        .key("settings-appearance-preview")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(frame)
        .child(caption)
}

// ---- General section ----------------------------------------------------------------------------

fn general_cards(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool) -> Vec<El> {
    let mut out = vec![];
    let r = s.theme.radius.control;

    // 1. Search engine (3-column preset grid + custom template + suggestions)
    if matches_query(query, "search engine duckduckgo kagi google brave perplexity startpage custom url query general") {
        let cols = if narrow { 1 } else if compact { 2 } else { 3 };
        let tracks: Vec<GridTrack> = (0..cols).map(|_| GridTrack::new(0.0, 1.0)).collect();
        let mut grid = col()
            .key("settings-search-presets")
            .role("radiogroup")
            .focus_group()
            .label("Search engine presets")
            .w_full()
            .min_w(0.0)
            .grid_columns(&tracks)
            .gap(10.0);
        let accent = active_accent(l);
        for p in SEARCH_PRESETS {
            let active = s.config.search.url.eq_ignore_ascii_case(p.url);
            let name = p.name;
            let url = p.url;
            let host = p.host;
            let mut tile = row()
                .key(format!("settings-preset-{}", name.to_ascii_lowercase()))
                .role("radio")
                .checked(active)
                .focusable(true)
                .focus_selected(active)
                .label(format!("Search with {name}"))
                .w_full()
                .min_w(0.0)
                .h(46.0)
                .px(12.0)
                .gap(8.0)
                .center_y()
                .radius(r)
                .cursor(Cursor::Pointer)
                .on_hover_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
                    if inside {
                        s.settings.hovered_engine = Some(name);
                    } else if s.settings.hovered_engine == Some(name) {
                        s.settings.hovered_engine = None;
                    }
                    tx.instant();
                })
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    select_search_preset(s, name, url);
                    tx.animated();
                })
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(text(name.to_string()).font(l.font(12.5, if active { 650.0 } else { 500.0 })).color(l.ink).truncate())
                        .child(text(host.to_string()).font(l.font(11.0, 450.0)).color(muted_fg(l)).truncate()),
                );
            if active {
                tile = tile
                    .fill(active_tint_bg(l))
                    .border(1.5, accent)
                    .child(icon(&icons::CHECK, 14.0).color(accent));
            } else {
                tile = tile.fill(l.wash(0.032)).hover_fill(l.wash(0.068)).border(1.0, quiet_line(l));
            }
            grid = grid.child(tile);
        }

        let name_err = field_has_err(s, &FeedbackField::SearchName);
        let url_err = field_has_err(s, &FeedbackField::SearchUrl);
        let search_err = name_err.or(url_err);
        let search_dirty = s.settings.search_name.text.trim() != s.config.search.name
            || s.settings.search_url.text.trim() != s.config.search.url;
        let name_border = if name_err.is_some() { err_border(l) } else { card_border(l) };
        let url_border = if url_err.is_some() { err_border(l) } else { card_border(l) };

        let name_box = row()
            .w(if compact { 120.0 } else { 156.0 })
            .min_w(0.0)
            .h(34.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.04))
            .border(1.0, name_border)
            .child(
                text_input(&s.settings.search_name, l.body())
                    .key("settings-search-name")
                    .single_line()
                    .label("Search engine name")
                    .placeholder("Engine name", muted_fg(l))
                    .color(l.ink)
                    .caret(l.accent, l.accent.alpha(0.3))
                    .grow(1.0)
                    .min_w(0.0)
                    .h(28.0)
                    .align_y(rune::Align::Center)
                    .on_edit(|s: &mut State| &mut s.settings.search_name)
                    .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                        if ev.key == Key::Enter {
                            apply_custom_search(s);
                            tx.animated();
                            return true;
                        }
                        false
                    }),
            );
        let url_box = row()
            .grow(1.0)
            .min_w(0.0)
            .h(34.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.04))
            .border(1.0, url_border)
            .child(
                text_input(&s.settings.search_url, l.body())
                    .key("settings-search-url")
                    .single_line()
                    .label("Search URL template")
                    .placeholder("https://example.com/?q={}", muted_fg(l))
                    .color(l.ink)
                    .caret(l.accent, l.accent.alpha(0.3))
                    .grow(1.0)
                    .min_w(0.0)
                    .h(28.0)
                    .align_y(rune::Align::Center)
                    .on_edit(|s: &mut State| &mut s.settings.search_url)
                    .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                        if ev.key == Key::Enter {
                            apply_custom_search(s);
                            tx.animated();
                            return true;
                        }
                        false
                    }),
            );
        let save_btn = solid_button(l, r, "Save", |s, tx| {
            apply_custom_search(s);
            tx.animated();
        });
        let custom_inputs = if compact {
            col()
                .key("settings-custom-search-compact")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .gap(4.0)
                        .child(text("Engine name").font(l.font(11.5, 500.0)).color(muted_fg(l)))
                        .child(row().w_full().min_w(0.0).gap(8.0).center_y().child(name_box.grow(1.0)).child(save_btn)),
                )
                .child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .gap(4.0)
                        .child(text("Search URL template").font(l.font(11.5, 500.0)).color(muted_fg(l)))
                        .child(url_box.w_full()),
                )
        } else {
            row()
                .key("settings-custom-search-wide")
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .child(col().w(156.0).gap(4.0).child(text("Engine name").font(l.font(11.5, 500.0)).color(muted_fg(l))).child(name_box))
                .child(col().grow(1.0).min_w(0.0).gap(4.0).child(text("Search URL template").font(l.font(11.5, 500.0)).color(muted_fg(l))).child(url_box))
                .child(col().gap(4.0).child(text(" ").font(l.font(11.5, 500.0)).color(Color::TRANSPARENT)).child(save_btn))
        };
        let mut custom = col().w_full().min_w(0.0).gap(6.0).child(custom_inputs);
        if search_dirty {
            custom = custom.child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .center_y()
                    .child(text("Use {} where your search words go.").font(l.font(11.0, 450.0)).color(muted_fg(l)).wrap().grow(1.0).min_w(0.0))
                    .child(text("Unsaved").font(l.font(11.0, 550.0)).color(muted_fg(l))),
            );
        }
        if let Some(msg) = search_err {
            custom = custom.child(inline_err_text(l, msg));
        }

        // Search suggestions mode (Auto / Off / Custom URL)
        let sug_mode = match &s.config.search.suggest {
            lointain_core::config::Suggest::Auto => "auto",
            lointain_core::config::Suggest::Off => "off",
            lointain_core::config::Suggest::Url(_) => "custom",
        };
        let sug_seg = segmented(
            l,
            r,
            "settings-search-suggest-mode",
            &[("auto", "Auto".into()), ("off", "Off".into())],
            sug_mode,
            false,
            compact || narrow,
            |s, val, tx| {
                set_search_suggest_mode(s, val);
                tx.animated();
            },
        );
        let sug_err = field_has_err(s, &FeedbackField::SearchSuggest);
        let current_sug_url = match &s.config.search.suggest {
            lointain_core::config::Suggest::Url(u) => u.as_str(),
            _ => "",
        };
        let sug_dirty = s.settings.search_suggest.text.trim() != current_sug_url;
        let sug_input = row()
            .grow(1.0)
            .min_w(0.0)
            .h(34.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.04))
            .border(1.0, if sug_err.is_some() { err_border(l) } else { card_border(l) })
            .child(
                text_input(&s.settings.search_suggest, l.small())
                    .key("settings-search-suggest-url")
                    .single_line()
                    .label("Custom suggest URL template")
                    .placeholder("Custom suggest URL with {} (optional)", muted_fg(l))
                    .color(l.ink)
                    .caret(l.accent, l.accent.alpha(0.3))
                    .grow(1.0)
                    .min_w(0.0)
                    .h(28.0)
                    .align_y(rune::Align::Center)
                    .on_edit(|s: &mut State| &mut s.settings.search_suggest)
                    .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                        if ev.key == Key::Enter {
                            apply_custom_search_suggest(s);
                            tx.animated();
                            return true;
                        }
                        false
                    }),
            );
        let sug_save = action_button(l, r, "Save", sug_dirty, |s, tx| {
            apply_custom_search_suggest(s);
            tx.animated();
        });
        let mut suggest_block = col()
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .child(setting_row(
                s,
                l,
                "Search suggestions",
                "Autocomplete suggestions in the command bar (always off in private browsing).",
                sug_seg,
                compact || narrow,
            ))
            .child(row().w_full().min_w(0.0).gap(8.0).center_y().child(sug_input).child(sug_save));
        if let Some(msg) = sug_err {
            suggest_block = suggest_block.child(inline_err_text(l, msg));
        }

        out.push(general_card(
            s,
            l,
            "Search engine",
            compact,
            vec![
                grid,
                el().w_full().h(1.0).fill(quiet_line(l)),
                custom,
                el().w_full().h(1.0).fill(quiet_line(l)),
                suggest_block,
            ],
        ));
    }

    // 1b. Import bookmarks (Settings → General inline folder importer)
    if let Some(card) = crate::bookmark_import::general_entry_card(s, l, query, compact, narrow) {
        out.push(card);
    }

    // 2. Startup & Sidebar (matches 6.1.png top rows + preserves Sidebar side & Home page URL)
    let mut startup_rows: Vec<El> = vec![];
    if matches_query(query, "restore previous session bring back startup tabs spaces reopen general") {
        startup_rows.push(compact_toggle_row(
            l,
            "Restore previous session",
            toggle_switch(l, "settings-toggle-restore", "Restore previous session", s.config.restore_session, |s, tx| {
                toggle_restore_session(s);
                tx.animated();
            }),
        ));
    }

    if matches_query(query, "sidebar visible show hide launch default general") {
        startup_rows.push(compact_toggle_row(
            l,
            "Show sidebar on launch",
            toggle_switch(l, "settings-toggle-sidebar-visible", "Show sidebar on launch", s.config.sidebar.visible, |s, tx| {
                toggle_sidebar_visible(s);
                tx.animated();
            }),
        ));
    }

    if matches_query(query, "default spaces first run workspaces startup general") {
        let mut chips = row().w_full().min_w(0.0).gap(8.0).flex_wrap().center_y();
        for (i, name) in s.config.spaces.iter().enumerate() {
            let mut chip = row()
                .h(28.0)
                .pl(12.0)
                .pr(if s.config.spaces.len() > 1 { 4.0 } else { 12.0 })
                .gap(4.0)
                .center_y()
                .radius(14.0)
                .fill(l.wash(0.045))
                .border(1.0, card_border(l))
                .child(text(name.clone()).font(l.font(12.5, 500.0)).color(l.ink));
            if s.config.spaces.len() > 1 {
                chip = chip.child(
                    row()
                        .key(format!("settings-space-rm-{i}"))
                        .size(22.0, 22.0)
                        .center()
                        .radius(11.0)
                        .role("button")
                        .focusable(true)
                        .label(format!("Remove {name}"))
                        .cursor(Cursor::Pointer)
                        .hover_fill(l.wash(0.10))
                        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                            remove_default_space(s, i);
                            tx.animated();
                        })
                        .child(icon(&icons::CLOSE, 10.0).color(muted_fg(l))),
                );
            }
            chips = chips.child(chip);
        }
        let sp_err = field_has_err(s, &FeedbackField::NewSpace);
        let add_row = row()
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .center_y()
            .child(
                row()
                    .grow(1.0)
                    .min_w(0.0)
                    .h(34.0)
                    .px(10.0)
                    .center_y()
                    .radius(r)
                    .fill(l.wash(0.04))
                    .border(1.0, if sp_err.is_some() { err_border(l) } else { card_border(l) })
                    .child(
                        text_input(&s.settings.new_space_name, l.body())
                            .key("settings-new-space-input")
                            .single_line()
                            .label("Add space name")
                            .placeholder("Add space name…", muted_fg(l))
                            .color(l.ink)
                            .caret(l.accent, l.accent.alpha(0.3))
                            .grow(1.0)
                            .min_w(0.0)
                            .h(28.0)
                            .align_y(rune::Align::Center)
                            .on_edit(|s: &mut State| &mut s.settings.new_space_name)
                            .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                                if ev.key == Key::Enter {
                                    add_default_space(s);
                                    tx.animated();
                                    return true;
                                }
                                false
                            }),
                    ),
            )
            .child(action_button(l, r, "Add", false, |s, tx| {
                add_default_space(s);
                tx.animated();
            }));
        let mut block = col()
            .w_full()
            .min_w(0.0)
            .gap(10.0)
            .child(text("Spaces for a new profile").font(l.body()).color(l.ink))
            .child(chips)
            .child(add_row);
        if let Some(msg) = sp_err {
            block = block.child(inline_err_text(l, msg));
        }
        startup_rows.push(block);
    }

    if matches_query(query, "sidebar side position left right edge layout general") {
        let side_seg = segmented(
            l,
            r,
            "settings-sidebar-side",
            &[("left", "Left".into()), ("right", "Right".into())],
            &s.config.sidebar.side,
            false,
            compact || narrow,
            |s, val, tx| {
                set_sidebar_side(s, val);
                tx.animated();
            },
        );
        startup_rows.push(setting_row(
            s,
            l,
            "Sidebar side",
            "Place the sidebar along the left or right edge of the window.",
            side_seg,
            compact || narrow,
        ));
    }

    if matches_query(query, "home page homepage start url new tab general") {
        let home_dirty = s.settings.home_url.text.trim() != s.config.home;
        let home_input = row()
            .grow(1.0)
            .min_w(0.0)
            .h(34.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.04))
            .border(1.0, card_border(l))
            .child(
                text_input(&s.settings.home_url, l.small())
                    .key("settings-home-url")
                    .single_line()
                    .label("Home page URL")
                    .placeholder("Leave empty for command bar only", muted_fg(l))
                    .color(l.ink)
                    .caret(l.accent, l.accent.alpha(0.3))
                    .grow(1.0)
                    .min_w(0.0)
                    .h(28.0)
                    .align_y(rune::Align::Center)
                    .on_edit(|s: &mut State| &mut s.settings.home_url)
                    .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                        if ev.key == Key::Enter {
                            apply_home_url(s);
                            tx.animated();
                            return true;
                        }
                        false
                    }),
            );
        let home_save = action_button(l, r, "Save", home_dirty, |s, tx| {
            apply_home_url(s);
            tx.animated();
        });
        startup_rows.push(
            col()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .child(text("Home page URL").font(l.body()).color(l.ink))
                .child(text("Optional address opened in a new tab. Leave empty to open the command bar.").font(l.small()).color(muted_fg(l)).wrap())
                .child(row().w_full().min_w(0.0).gap(8.0).center_y().child(home_input).child(home_save)),
        );
    }

    if !startup_rows.is_empty() {
        out.push(general_card(s, l, "Startup & Sidebar", compact, interleave_dividers(l, startup_rows)));
    }

    // 2b. Tabs: sleeping tabs
    if matches_query(query, "tabs sleep tabs after sleeping asleep wake unload suspend memory idle never minutes hours general") {
        let minutes = s.config.tabs.sleep_after;
        let options: Vec<(&'static str, String)> = SLEEP_AFTER_KEYS
            .iter()
            .zip(lointain_core::settings::SLEEP_AFTER_CHOICES)
            .map(|(key, (_, label))| (*key, (*label).to_string()))
            .collect();
        let sleep_seg = segmented(
            l,
            r,
            "settings-sleep-after",
            &options,
            &minutes.to_string(),
            false,
            compact || narrow,
            |s, val, tx| {
                if let Ok(minutes) = val.parse::<u32>() {
                    set_sleep_after(s, minutes);
                }
                tx.animated();
            },
        );
        let mut block = col().w_full().min_w(0.0).gap(8.0).child(setting_row(
            s,
            l,
            "Sleep tabs after",
            "A tab out of view this long lets its page go and keeps its place. Waking it loads the page again. A page that is playing or in a call stays awake; private tabs never sleep.",
            sleep_seg,
            true,
        ));
        // A value from config.toml that is none of the choices is shown as it is.
        if !lointain_core::settings::SLEEP_AFTER_CHOICES.iter().any(|(m, _)| *m == minutes) {
            block = block.child(
                text(format!("Now {}, set in config.toml.", lointain_core::settings::minutes_label(minutes)))
                    .key("settings-sleep-after-custom")
                    .font(l.small())
                    .color(muted_fg(l))
                    .wrap(),
            );
        }
        out.push(general_card(s, l, "Tabs", compact, vec![block]));
    }

    // 3. Downloads
    let mut dl_rows: Vec<El> = vec![];
    if matches_query(query, "downloads folder path save location home folder dialog finder general") {
        let dl_err = field_has_err(s, &FeedbackField::Downloads);
        let dl_dirty = s.settings.downloads_folder.text.trim() != s.config.downloads.folder;
        let input_box = row()
            .grow(1.0)
            .min_w(0.0)
            .h(34.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.04))
            .border(1.0, if dl_err.is_some() { err_border(l) } else { card_border(l) })
            .child(
                text_input(&s.settings.downloads_folder, l.body())
                    .key("settings-downloads-folder")
                    .single_line()
                    .label("Download folder")
                    .placeholder("~/Downloads", muted_fg(l))
                    .color(l.ink)
                    .caret(l.accent, l.accent.alpha(0.3))
                    .grow(1.0)
                    .min_w(0.0)
                    .h(28.0)
                    .align_y(rune::Align::Center)
                    .on_edit(|s: &mut State| &mut s.settings.downloads_folder)
                    .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                        if ev.key == Key::Enter {
                            apply_downloads_folder(s);
                            tx.animated();
                            return true;
                        }
                        false
                    }),
            );
        let mut btns = row()
            .gap(8.0)
            .center_y()
            .child(solid_button(l, r, "Save", |s, tx| {
                apply_downloads_folder(s);
                tx.animated();
            }))
            .child(action_button(l, r, "Reveal", false, |s, _tx| {
                let raw = s.settings.downloads_folder.text.trim();
                let path_str = if raw.is_empty() { s.config.downloads.folder.as_str() } else { raw };
                let dir = files::resolve(&s.dir, path_str);
                let _ = std::process::Command::new("open").arg(dir).spawn();
            }));
        if dl_dirty {
            btns = btns.child(text("Unsaved").font(l.font(11.0, 550.0)).color(muted_fg(l)));
        }
        let folder_row = if narrow {
            col().w_full().min_w(0.0).gap(8.0).child(input_box.w_full()).child(btns.flex_wrap())
        } else {
            row().w_full().min_w(0.0).gap(8.0).center_y().child(input_box).child(btns)
        };
        let mut block = col()
            .w_full()
            .min_w(0.0)
            .gap(4.0)
            .child(text("Download folder").font(l.font(11.5, 500.0)).color(muted_fg(l)))
            .child(folder_row);
        if let Some(msg) = dl_err {
            block = block.child(inline_err_text(l, msg));
        }
        dl_rows.push(block);
    }

    if matches_query(query, "downloads sidebar cards progress show hide general") {
        dl_rows.push(compact_toggle_row(
            l,
            "Show downloads in sidebar",
            toggle_switch(l, "settings-toggle-downloads-sidebar", "Show downloads in sidebar", s.config.downloads.sidebar, |s, tx| {
                toggle_downloads_sidebar(s);
                tx.animated();
            }),
        ));
    }

    if matches_query(query, "downloads pdf preview viewer tab browser external general") {
        dl_rows.push(setting_row(
            s,
            l,
            "Open saved PDFs in Lointain",
            "PDFs you download or open from your Mac show in a tab. PDFs on websites always show in a tab.",
            toggle_switch(l, "settings-toggle-preview-pdfs", "Open saved PDFs in Lointain", s.config.downloads.preview_pdfs, |s, tx| {
                toggle_preview_pdfs(s);
                tx.animated();
            }),
            false,
        ));
    }

    if !dl_rows.is_empty() {
        out.push(general_card(s, l, "Downloads", compact, interleave_dividers(l, dl_rows)));
    }

    // 4. Privacy & site data (explicitly names passwords, cookies, and site permissions)
    if matches_query(query, "privacy passwords cookies site permissions security history cache chromium chrome://settings general") {
        let mut actions = row()
            .gap(8.0)
            .flex_wrap()
            .center_y()
            .child(action_button(l, r, "Open Chromium settings", false, |s, tx| {
                s.run(Action::ChromiumSettings, tx);
            }));
        if compact {
            actions = actions.child(action_button(l, r, "Config folder", false, |s, tx| {
                s.run(Action::OpenConfig, tx);
            }));
        }
        let body = if compact || narrow {
            col()
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .child(text("Privacy & site data").font(l.font(13.5, 650.0)).color(l.ink))
                .child(actions)
        } else {
            row()
                .w_full()
                .min_w(0.0)
                .gap(16.0)
                .center_y()
                .child(text("Privacy & site data").font(l.font(13.5, 650.0)).color(l.ink).grow(1.0).min_w(0.0))
                .child(actions)
        };
        out.push(
            col()
                .key("settings-card-privacy-&-site-data")
                .w_full()
                .min_w(0.0)
                .padding(if compact { 14.0 } else { 20.0 })
                .radius(r + 4.0)
                .fill(if l.dark { l.surface } else { l.page })
                .border(1.0, card_border(l))
                .child(body),
        );
    }

    // 5. AI Assistant (provider, model, local endpoint; secrets stay in keychain, never config.toml)
    if matches_query(query, "ai assistant provider model endpoint openrouter chatgpt ollama llm general") {
        let current_provider = if s.config.ai.provider.is_empty() { "none" } else { s.config.ai.provider.as_str() };
        let prov_seg = segmented(
            l,
            r,
            "settings-ai-provider",
            &[
                ("none", "None".into()),
                ("openrouter", "OpenRouter".into()),
                ("chatgpt", "ChatGPT".into()),
                ("ollama", "Ollama".into()),
            ],
            current_provider,
            false,
            compact || narrow,
            |s, val, tx| {
                set_ai_provider(s, val);
                tx.animated();
            },
        );
        let ep_err = field_has_err(s, &FeedbackField::AiEndpoint);
        let ai_dirty = s.settings.ai_model.text.trim() != s.config.ai.model
            || s.settings.ai_endpoint.text.trim() != s.config.ai.endpoint;
        let model_box = row()
            .w(if compact { 120.0 } else { 170.0 })
            .min_w(0.0)
            .h(34.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.04))
            .border(1.0, card_border(l))
            .child(
                text_input(&s.settings.ai_model, l.small())
                    .key("settings-ai-model")
                    .single_line()
                    .label("AI model")
                    .placeholder("e.g. gpt-4o or llama3.2", muted_fg(l))
                    .color(l.ink)
                    .caret(l.accent, l.accent.alpha(0.3))
                    .grow(1.0)
                    .min_w(0.0)
                    .h(28.0)
                    .align_y(rune::Align::Center)
                    .on_edit(|s: &mut State| &mut s.settings.ai_model)
                    .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                        if ev.key == Key::Enter {
                            apply_ai_details(s);
                            tx.animated();
                            return true;
                        }
                        false
                    }),
            );
        let endpoint_box = row()
            .grow(1.0)
            .min_w(0.0)
            .h(34.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.04))
            .border(1.0, if ep_err.is_some() { err_border(l) } else { card_border(l) })
            .child(
                text_input(&s.settings.ai_endpoint, l.small())
                    .key("settings-ai-endpoint")
                    .single_line()
                    .label("AI endpoint URL")
                    .placeholder("http://127.0.0.1:11434 (optional)", muted_fg(l))
                    .color(l.ink)
                    .caret(l.accent, l.accent.alpha(0.3))
                    .grow(1.0)
                    .min_w(0.0)
                    .h(28.0)
                    .align_y(rune::Align::Center)
                    .on_edit(|s: &mut State| &mut s.settings.ai_endpoint)
                    .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                        if ev.key == Key::Enter {
                            apply_ai_details(s);
                            tx.animated();
                            return true;
                        }
                        false
                    }),
            );
        let ai_save = action_button(l, r, "Save", ai_dirty, |s, tx| {
            apply_ai_details(s);
            tx.animated();
        });
        let ai_inputs = if compact {
            col()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .child(row().w_full().min_w(0.0).gap(8.0).center_y().child(model_box.grow(1.0)).child(ai_save))
                .child(endpoint_box.w_full())
        } else {
            row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .center_y()
                .child(model_box)
                .child(endpoint_box)
                .child(ai_save)
        };
        let mut ai_detail_block = col()
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .child(text("Model & local endpoint").font(l.body()).color(l.ink))
            .child(text("API keys and OAuth tokens stay in your keychain, never in config.toml.").font(l.small()).color(muted_fg(l)).wrap())
            .child(ai_inputs);
        if let Some(msg) = ep_err {
            ai_detail_block = ai_detail_block.child(inline_err_text(l, msg));
        }
        out.push(general_card(
            s,
            l,
            "AI Assistant",
            compact,
            interleave_dividers(
                l,
                vec![
                    setting_row(
                        s,
                        l,
                        "AI provider",
                        "Choose the active provider for Lointain AI features.",
                        prov_seg,
                        compact || narrow,
                    ),
                    ai_detail_block,
                ],
            ),
        ));
    }

    // 6. Reset defaults
    if matches_query(query, "reset defaults config restore factory general") {
        let reset_content = if s.settings.reset_armed {
            col()
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text("Reset settings to defaults?").font(l.font(13.5, 650.0)).color(l.ink))
                        .child(
                            text("Restores Lointain's default preferences. Extensions, comments, keyboard shortcuts, and space colours are not changed.")
                                .font(l.small())
                                .color(muted_fg(l))
                                .wrap(),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(8.0)
                        .flex_wrap()
                        .center_y()
                        .child(
                            row()
                                .key("settings-reset-confirm")
                                .role("button")
                                .focusable(true)
                                .label("Confirm reset defaults")
                                .h(34.0)
                                .px(14.0)
                                .center_y()
                                .radius(r)
                                .fill(err_fg(l))
                                .cursor(Cursor::Pointer)
                                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                                    reset_all_defaults(s);
                                    tx.animated();
                                })
                                .child(text("Confirm reset").font(l.font(12.5, 650.0)).color(if l.dark { color("#121016") } else { Color::WHITE })),
                        )
                        .child(action_button(l, r, "Cancel", false, |s, tx| {
                            s.settings.reset_armed = false;
                            tx.animated();
                        })),
                )
        } else {
            let reset_btn = row()
                .key("settings-reset-btn")
                .role("button")
                .focusable(true)
                .label("Reset settings to defaults")
                .h(34.0)
                .px(14.0)
                .center_y()
                .radius(r)
                .fill(err_bg(l))
                .hover_fill(err_fg(l).alpha(if l.dark { 0.24 } else { 0.16 }))
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    s.settings.reset_armed = true;
                    tx.animated();
                })
                .child(text("Reset defaults").font(l.font(12.5, 550.0)).color(err_fg(l)));
            if compact || narrow {
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(10.0)
                    .child(text("Reset").font(l.font(13.5, 650.0)).color(l.ink))
                    .child(reset_btn)
            } else {
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(16.0)
                    .center_y()
                    .child(text("Reset").font(l.font(13.5, 650.0)).color(l.ink).grow(1.0).min_w(0.0))
                    .child(reset_btn)
            }
        };
        out.push(
            col()
                .key("settings-card-reset")
                .w_full()
                .min_w(0.0)
                .padding(if compact { 14.0 } else { 20.0 })
                .radius(r + 4.0)
                .fill(if l.dark { l.surface } else { l.page })
                .border(1.0, card_border(l))
                .child(reset_content),
        );
    }

    out
}

fn general_card(s: &State, l: &Look, heading: &str, compact: bool, children: Vec<El>) -> El {
    let pad = if compact { 14.0 } else { 20.0 };
    let key = format!("settings-card-{}", heading.to_ascii_lowercase().replace(' ', "-"));
    let mut c = col()
        .key(key)
        .w_full()
        .min_w(0.0)
        .padding(pad)
        .gap(14.0)
        .radius(s.theme.radius.control + 4.0)
        .fill(if l.dark { l.surface } else { l.page })
        .border(1.0, card_border(l))
        .child(text(heading.to_string()).font(l.font(13.5, 650.0)).color(l.ink));
    for ch in children {
        c = c.child(ch);
    }
    c
}

fn compact_toggle_row(l: &Look, title: &str, control: El) -> El {
    row()
        .w_full()
        .min_w(0.0)
        .gap(16.0)
        .center_y()
        .child(text(title.to_string()).font(l.body()).color(l.ink).wrap().grow(1.0).min_w(0.0))
        .child(control)
}

fn interleave_dividers(l: &Look, items: Vec<El>) -> Vec<El> {
    let mut out = Vec::with_capacity(items.len() * 2);
    for (idx, item) in items.into_iter().enumerate() {
        if idx > 0 {
            out.push(el().w_full().h(1.0).fill(quiet_line(l)));
        }
        out.push(item);
    }
    out
}

// ---- Shortcuts section --------------------------------------------------------------------------

fn shortcut_group(id: &str) -> &'static str {
    if id.starts_with("tab.") || id.starts_with("bar.") {
        "Tabs & Command bar"
    } else if id.starts_with("page.") || id.starts_with("find.") || id.starts_with("zoom.") {
        "Page & Find"
    } else if id.starts_with("space.") || id.starts_with("split.") {
        "Spaces & Split"
    } else {
        "Window & Tools"
    }
}

fn shortcut_cap(l: &Look, keys: &str, conflict: bool) -> El {
    row()
        .h(22.0)
        .px(7.0)
        .center_y()
        .radius(5.0)
        .fill(if conflict { err_bg(l) } else { l.wash(0.045) })
        .border(1.0, if conflict { err_border(l) } else { card_border(l) })
        .child(text(keys.to_string()).font(l.font(11.5, 600.0)).color(if conflict { err_fg(l) } else { l.ink }))
}

fn shortcuts_cards(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool) -> Vec<El> {
    let r = s.theme.radius.control;
    let defaults = Keymap::default();
    let accent = active_accent(l);

    let mut entries: Vec<(&'static str, &'static str)> = BINDINGS.iter().map(|&(id, title, _)| (id, title)).collect();
    for a in Action::ALL {
        let aid = a.id();
        if !entries.iter().any(|&(id, _)| id == aid) {
            entries.push((aid, a.title()));
        }
    }

    let groups = ["Tabs & Command bar", "Page & Find", "Spaces & Split", "Window & Tools"];
    let mut cards: Vec<El> = vec![];
    let row_px = if compact { 12.0 } else { 16.0 };

    for group_name in groups {
        let mut rows: Vec<El> = vec![];
        for &(id, title) in &entries {
            if shortcut_group(id) != group_name {
                continue;
            }
            let is_builtin_quit = id == "app.quit";
            let current = s.keymap.chords(id);
            let glyphs: String = if is_builtin_quit {
                "⌘Q".to_string()
            } else {
                current.iter().map(Chord::glyphs).collect::<Vec<_>>().join(" ")
            };
            let chord_texts: String = if is_builtin_quit {
                "cmd+q".to_string()
            } else {
                current.iter().map(Chord::text).collect::<Vec<_>>().join(" ")
            };
            if !matches_query(query, &format!("shortcuts keys keybindings {group_name} {id} {title} {glyphs} {chord_texts}")) {
                continue;
            }
            let default_chords = defaults.chords(id);
            let modified = !is_builtin_quit && current != default_chords;
            let recording = s.settings.recording_key.as_deref() == Some(id);
            let id_owned = id.to_string();
            let pending = s.settings.pending_conflict.as_ref().filter(|c| c.target_id == id);
            let has_conflict = pending.is_some();

            let mut keys_view = row().gap(5.0).center_y();
            if is_builtin_quit {
                keys_view = keys_view.child(shortcut_cap(l, "⌘Q", false));
            } else if let Some(conflict) = pending {
                keys_view = keys_view.child(shortcut_cap(l, &conflict.chord.glyphs(), true));
            } else if recording {
                // Keep existing chord visible (dimmed) while recording.
                for ch in &current {
                    keys_view = keys_view.child(shortcut_cap(l, &ch.glyphs(), false).opacity(0.45));
                }
                keys_view = keys_view.child(
                    row()
                        .h(26.0)
                        .px(11.0)
                        .center_y()
                        .radius(13.0)
                        .fill(if l.dark { l.surface } else { l.page })
                        .border(1.0, accent)
                        .shadow(1.0, 3.0, if l.dark { Color::BLACK.alpha(0.30) } else { Color::BLACK.alpha(0.06) })
                        .child(text(if narrow { "Press…" } else { "Press shortcut…" }).font(l.font(11.5, 550.0)).color(accent)),
                );
            } else if current.is_empty() {
                keys_view = keys_view.child(text("Unbound").font(l.small()).color(muted_fg(l).alpha(0.80)));
            } else {
                for ch in &current {
                    keys_view = keys_view.child(shortcut_cap(l, &ch.glyphs(), false));
                }
            }

            let mut actions_row = row().gap(6.0).center_y();
            if is_builtin_quit {
                actions_row = actions_row.child(text("Built-in").font(l.font(11.5, 500.0)).color(muted_fg(l)));
            } else if recording && !has_conflict {
                if !current.is_empty() {
                    let unb_id = id_owned.clone();
                    actions_row = actions_row.child(shortcut_btn(
                        l,
                        format!("settings-key-unbind-{id}"),
                        "Clear",
                        format!("Clear shortcut for {title}"),
                        true,
                        move |s, tx| {
                            ensure_settings_active(s);
                            unbind_key(s, &unb_id);
                            tx.animated();
                        },
                    ));
                }
                let rec_id = id_owned.clone();
                actions_row = actions_row.child(shortcut_btn(
                    l,
                    format!("settings-key-record-{id}"),
                    "Cancel",
                    format!("Cancel editing {title}"),
                    true,
                    move |s, tx| {
                        ensure_settings_active(s);
                        if s.settings.recording_key.as_deref() == Some(rec_id.as_str()) {
                            s.settings.recording_key = None;
                            s.settings.pending_conflict = None;
                        }
                        tx.animated();
                    },
                ));
            } else {
                let rec_id = id_owned.clone();
                actions_row = actions_row.child(shortcut_btn(
                    l,
                    format!("settings-key-record-{id}"),
                    "Edit",
                    format!("Edit {title}"),
                    false,
                    move |s, tx| {
                        ensure_settings_active(s);
                        s.settings.recording_key = Some(rec_id.clone());
                        s.settings.pending_conflict = None;
                        s.settings.feedback = None;
                        tx.animated();
                    },
                ));
                if modified {
                    let rst_id = id_owned.clone();
                    actions_row = actions_row.child(shortcut_btn(
                        l,
                        format!("settings-key-reset-{id}"),
                        "Reset",
                        format!("Reset {title} to default"),
                        false,
                        move |s, tx| {
                            reset_key(s, &rst_id);
                            tx.animated();
                        },
                    ));
                }
            }

            // Show raw command id only while actively searching.
            let label_col = if query.is_some() && !narrow {
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(text(title.to_string()).font(l.font(13.0, 500.0)).color(l.ink).truncate())
                    .child(text(id.to_string()).font(l.font(10.5, 450.0)).color(muted_fg(l)).truncate())
            } else {
                col().grow(1.0).min_w(0.0).child(text(title.to_string()).font(if compact { l.small() } else { l.font(13.0, 500.0) }).color(l.ink).truncate())
            };

            let row_main = if narrow {
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(6.0)
                    .child(label_col)
                    .child(row().w_full().min_w(0.0).gap(6.0).flex_wrap().center_y().child(keys_view).child(spacer()).child(actions_row))
            } else {
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(if compact { 8.0 } else { 10.0 })
                    .center_y()
                    .child(label_col)
                    .child(keys_view)
                    .child(actions_row)
            };

            let row_bg = if recording && !has_conflict { active_tint_bg(l) } else { Color::TRANSPARENT };
            let row_hover = if recording && !has_conflict { active_tint_bg(l) } else { l.wash(0.03) };
            let mut item_col = col()
                .key(format!("settings-key-row-{id}-{}", if narrow { "n" } else if compact { "c" } else { "w" }))
                .w_full()
                .min_w(0.0)
                .px(row_px)
                .py(if compact { 8.0 } else { 11.0 })
                .gap(8.0)
                .fill(row_bg)
                .hover_fill(row_hover)
                .child(row_main);

            // Inline conflict prompt (with one-click Replace) or inline shortcut validation error.
            if let Some(conflict) = pending {
                let replace_btn = row()
                    .key(format!("settings-key-replace-{id}"))
                    .role("button")
                    .focusable(true)
                    .label(format!("Replace shortcut for {}", conflict.other_title))
                    .h(26.0)
                    .px(10.0)
                    .center()
                    .radius(7.0)
                    .fill(err_fg(l))
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut State, tx: &mut rune::Tx| {
                        replace_conflict_chord(s);
                        tx.animated();
                    })
                    .child(text("Replace").font(l.font(11.5, 650.0)).color(if l.dark { color("#121016") } else { Color::WHITE }));
                let cancel_btn = shortcut_btn(
                    l,
                    format!("settings-key-conflict-cancel-{id}"),
                    "Cancel",
                    "Cancel shortcut replacement".into(),
                    true,
                    |s, tx| {
                        s.settings.pending_conflict = None;
                        s.settings.feedback = None;
                        tx.animated();
                    },
                );
                item_col = item_col.child(
                    row()
                        .key(format!("settings-key-conflict-{id}"))
                        .w_full()
                        .min_w(0.0)
                        .px(12.0)
                        .py(8.0)
                        .gap(8.0)
                        .flex_wrap()
                        .center_y()
                        .radius(r)
                        .fill(err_bg(l))
                        .border(1.0, err_border(l))
                        .child(icon(&icons::ALERT, 14.5).color(err_fg(l)))
                        .child(
                            text(format!("{} is already used by {}.", conflict.chord.glyphs(), conflict.other_title))
                                .font(l.font(12.0, 500.0))
                                .color(err_fg(l))
                                .wrap()
                                .grow(1.0)
                                .min_w(0.0),
                        )
                        .child(row().gap(6.0).center_y().child(replace_btn).child(cancel_btn)),
                );
            } else if let Some(msg) = field_has_err(s, &FeedbackField::Shortcut(id_owned)) {
                item_col = item_col.child(inline_err_text(l, msg));
            }

            if !rows.is_empty() {
                rows.push(el().w_full().h(1.0).fill(quiet_line(l)));
            }
            rows.push(item_col);
        }
        if !rows.is_empty() {
            let group_key = format!("settings-card-{}", group_name.to_ascii_lowercase().replace(' ', "-"));
            cards.push(
                col()
                    .key(group_key)
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .child(text(group_name.to_uppercase()).font(l.label()).color(muted_fg(l)).px(4.0))
                    .child(
                        col()
                            .w_full()
                            .min_w(0.0)
                            .gap(0.0)
                            .radius(r + 4.0)
                            .clip_rounded(r + 4.0)
                            .fill(if l.dark { l.surface } else { l.page })
                            .border(1.0, card_border(l))
                            .children(rows),
                    ),
            );
        }
    }

    if cards.is_empty() {
        return vec![];
    }

    let open_keys_btn = row()
        .role("button")
        .focusable(true)
        .label("Open keys.toml")
        .h(30.0)
        .px(12.0)
        .gap(6.0)
        .center_y()
        .radius(r)
        .fill(l.wash(0.04))
        .hover_fill(l.wash(0.09))
        .border(1.0, card_border(l))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.open_keys();
            tx.animated();
        })
        .child(icon(&icons::ARROW_UP_RIGHT, 13.5).color(muted_fg(l)))
        .child(text("Open keys.toml").font(l.font(12.0, 550.0)).color(l.ink));

    let footer = row()
        .w_full()
        .min_w(0.0)
        .pt(4.0)
        .gap(10.0)
        .flex_wrap()
        .center_y()
        .child(text("Changes save automatically and apply right away.").font(l.font(12.0, 450.0)).color(muted_fg(l)).wrap().grow(1.0).min_w(0.0))
        .child(open_keys_btn);
    cards.push(footer);
    cards
}

fn shortcut_btn(l: &Look, key: String, label: &str, aria_label: String, elevated: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let fill = if elevated {
        if l.dark { l.surface } else { l.page }
    } else {
        l.wash(0.04)
    };
    row()
        .key(key)
        .role("button")
        .focusable(true)
        .label(aria_label)
        .h(26.0)
        .px(10.0)
        .center()
        .radius(7.0)
        .fill(fill)
        .hover_fill(l.wash(0.09))
        .border(1.0, card_border(l))
        .cursor(Cursor::Pointer)
        .on_press(f)
        .child(text(label.to_string()).font(l.font(11.5, 500.0)).color(if elevated { l.ink } else { muted_fg(l) }))
}

// ---- Extensions & Mods section ------------------------------------------------------------------

/// Minimum inner card width (points) needed for "CHROME EXTENSIONS" (~128pt),
/// "Dock & access" (~120pt), and "Manage extensions" (~152pt) plus gaps to sit on one row.
const CHROME_EXT_HEAD_INLINE_MIN_W: f32 = 450.0;

fn extensions_cards(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, card_inner_w: f32) -> Vec<El> {
    let mut out = vec![];
    let r = s.theme.radius.control;
    let pad = if compact { 12.0 } else { 16.0 };
    let soft_bg = if l.dark { l.surface } else { l.wash(0.025) };

    // 1. Extension dock & opening behaviour
    let mut toolbar_rows: Vec<El> = vec![];
    if matches_query(query, "sidebar extensions dock tiles buttons icons spaces toolbar pinned") {
        toolbar_rows.push(setting_row(
            s,
            l,
            "Show the extension dock in the sidebar",
            "Keep installed extensions in a scrolling dock above the Spaces bar.",
            toggle_switch(l, "settings-toggle-sidebar-ext", "Show the extension dock in the sidebar", s.config.sidebar.extensions, |s, tx| {
                toggle_sidebar_extensions(s);
                tx.animated();
            }),
            false,
        ));
    }
    if matches_query(query, "sidebar extension open tab page popover popup bitwarden") {
        let seg = segmented(
            l,
            r,
            "settings-extension-open",
            &[("popover", "Popup over page".into()), ("tab", "Full tab".into())],
            &s.config.sidebar.extension_open,
            false,
            compact || narrow,
            |s, val, tx| {
                set_sidebar_extension_open(s, val);
                tx.animated();
            },
        );
        toolbar_rows.push(setting_row(
            s,
            l,
            "Open extensions in",
            "Popup opens a small floating window pointed at the active page (like Arc); full tab keeps logins and vaults open in a dedicated tab.",
            seg,
            compact || narrow,
        ));
    }
    if matches_query(query, "sidebar extension popup corner left right placement position") {
        let seg = segmented(
            l,
            r,
            "settings-popup-side",
            &[("right", "Top right".into()), ("left", "Top left".into())],
            &s.config.sidebar.popup,
            false,
            compact || narrow,
            |s, val, tx| {
                set_sidebar_popup(s, val);
                tx.animated();
            },
        );
        toolbar_rows.push(setting_row(
            s,
            l,
            "Extension popup placement",
            "Which corner of the page an extension popup opens from when using popup mode.",
            seg,
            compact || narrow,
        ));
    }
    if !toolbar_rows.is_empty() {
        let mut card = col()
            .key("settings-card-toolbar-&-popups")
            .w_full()
            .min_w(0.0)
            .padding(pad)
            .gap(14.0)
            .radius(r + 4.0)
            .fill(soft_bg)
            .border(1.0, card_border(l))
            .child(text("TOOLBAR & POPUPS").font(l.label()).color(muted_fg(l)));
        for ch in interleave_dividers(l, toolbar_rows) {
            card = card.child(ch);
        }
        out.push(card);
    }

    // 2. Chrome extensions (matches 6.4.png card order: Chrome Extensions above Luau Mods)
    if matches_query(query, "extensions chrome unpacked addon plugin chromium") {
        let manage_btn = row()
            .key("settings-manage-extensions")
            .role("button")
            .focusable(true)
            .label("Manage extensions")
            .h(28.0)
            .px(10.0)
            .gap(6.0)
            .center_y()
            .radius(7.0)
            .fill(if l.dark { l.wash(0.06) } else { l.page })
            .hover_fill(l.wash(0.09))
            .border(1.0, card_border(l))
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .on_press(|s: &mut State, tx: &mut rune::Tx| s.run(Action::Extensions, tx))
            .child(icon(&icons::ARROW_UP_RIGHT, 13.5).color(muted_fg(l)))
            .child(text("Manage extensions").font(l.font(12.0, 550.0)).color(l.ink));

        let stack_head = narrow || card_inner_w < CHROME_EXT_HEAD_INLINE_MIN_W;
        let head = if stack_head {
            col()
                .key("settings-chrome-ext-head")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .child(text("CHROME EXTENSIONS").font(l.label()).color(muted_fg(l)).shrink_by(0.0))
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(6.0)
                        .flex_wrap()
                        .center_y()
                        .child(crate::ext_manager::settings_toolbar_access_button(l))
                        .child(manage_btn),
                )
        } else {
            row()
                .key("settings-chrome-ext-head")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .center_y()
                .child(text("CHROME EXTENSIONS").font(l.label()).color(muted_fg(l)).shrink_by(0.0))
                .child(spacer())
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .shrink_by(0.0)
                        .child(crate::ext_manager::settings_toolbar_access_button(l))
                        .child(manage_btn),
                )
        };

        let mut card = col()
            .key("settings-card-chrome-extensions")
            .w_full()
            .min_w(0.0)
            .padding(pad)
            .gap(12.0)
            .radius(r + 4.0)
            .fill(soft_bg)
            .border(1.0, card_border(l))
            .child(head);

        if s.extensions.is_empty() {
            card = card.child(
                text("No extensions loaded yet. Startup extensions listed in config.toml apply on next launch.")
                    .font(l.small())
                    .color(muted_fg(l))
                    .wrap(),
            );
        } else {
            let mut list_rows: Vec<El> = vec![];
            for e in &s.extensions {
                let badge = if e.popup {
                    "Popup"
                } else if e.page.is_some() {
                    "Options"
                } else {
                    "Background"
                };
                let glyph = match s.extension_icons.get(&e.id) {
                    Some(px) => el().size(18.0, 18.0).radius(4.0).pixels(px),
                    None => icon(&icons::PUZZLE, 15.0).color(muted_fg(l)),
                };
                let icon_box = row()
                    .size(28.0, 28.0)
                    .center()
                    .radius(7.0)
                    .fill(l.wash(0.06))
                    .shrink_by(0.0)
                    .child(glyph);
                let title_line = row()
                    .w_full()
                    .min_w(0.0)
                    .gap(7.0)
                    .center_y()
                    .child(text(e.name.clone()).font(l.font(13.0, 550.0)).color(l.ink).truncate().min_w(0.0).shrink())
                    .child(
                        row()
                            .h(18.0)
                            .px(6.0)
                            .center_y()
                            .radius(4.0)
                            .fill(l.wash(0.06))
                            .shrink_by(0.0)
                            .child(text(badge.to_string()).font(l.font(10.5, 500.0)).color(muted_fg(l))),
                    );
                let mut info = col().grow(1.0).min_w(0.0).gap(1.0).child(title_line);
                if let Some(dir_path) = e.icon.as_ref().and_then(|p| p.parent()) {
                    info = info.child(
                        text(display_path(dir_path))
                            .font(l.font(11.0, 450.0))
                            .color(muted_fg(l).alpha(0.80))
                            .truncate(),
                    );
                }
                let mut row_ctrls = crate::ext_manager::settings_row_controls(s, e, l);
                if e.page.is_some() {
                    let ext_id = e.id.clone();
                    let ext_name = e.name.clone();
                    row_ctrls.push(
                        row()
                            .key(format!("settings-ext-{}", e.id))
                            .role("button")
                            .focusable(true)
                            .label(format!("Open {ext_name}"))
                            .h(28.0)
                            .px(12.0)
                            .center()
                            .radius(7.0)
                            .fill(l.wash(0.04))
                            .hover_fill(l.wash(0.09))
                            .border(1.0, card_border(l))
                            .cursor(Cursor::Pointer)
                            .shrink_by(0.0)
                            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                                crate::extensions::open(s, &ext_id);
                                tx.animated();
                            })
                            .child(text("Open").font(l.font(12.0, 500.0)).color(l.ink)),
                    );
                }
                let ext_row = if stack_head {
                    // Below 450pt inner width (including 940–1012px with the side rail), place row
                    // controls below the title line so extension names remain readable instead of
                    // truncating to a few characters.
                    let mut action_line = row()
                        .w_full()
                        .min_w(0.0)
                        .pl(if narrow { 0.0 } else { 38.0 })
                        .gap(6.0)
                        .flex_wrap()
                        .center_y();
                    for ctrl in row_ctrls {
                        action_line = action_line.child(ctrl);
                    }
                    col()
                        .w_full()
                        .min_w(0.0)
                        .px(if narrow { 10.0 } else { 14.0 })
                        .py(10.0)
                        .gap(8.0)
                        .hover_fill(l.wash(0.03))
                        .child(row().w_full().min_w(0.0).gap(10.0).center_y().child(icon_box).child(info))
                        .child(action_line)
                } else {
                    let mut r_el = row()
                        .w_full()
                        .min_w(0.0)
                        .px(if narrow { 10.0 } else { 14.0 })
                        .py(10.0)
                        .gap(10.0)
                        .center_y()
                        .hover_fill(l.wash(0.03))
                        .child(icon_box)
                        .child(info);
                    for ctrl in row_ctrls {
                        r_el = r_el.child(ctrl);
                    }
                    r_el
                };
                list_rows.push(ext_row);
            }
            card = card
                .child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .gap(0.0)
                        .radius(r)
                        .clip_rounded(r)
                        .fill(l.page)
                        .border(1.0, card_border(l))
                        .children(interleave_dividers(l, list_rows)),
                )
                .child(
                    text("Startup extension list changes in config.toml apply on next launch.")
                        .font(l.small())
                        .color(muted_fg(l))
                        .wrap(),
                );
        }
        out.push(card);
    }

    // 3. Luau mods
    if matches_query(query, "mods luau scripts commands enable disable extensions") {
        let header = row()
            .w_full()
            .min_w(0.0)
            .gap(12.0)
            .center_y()
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text("LUAU MODS").font(l.label()).color(muted_fg(l)))
                    .child(
                        text("Load custom command-bar scripts from the mods/ folder in your config directory.")
                            .font(l.small())
                            .color(muted_fg(l))
                            .wrap(),
                    ),
            )
            .child(toggle_switch(l, "settings-toggle-mods", "Enable Luau mods", s.config.mods.enabled, |s, tx| {
                toggle_mods_enabled(s);
                tx.animated();
            }));

        let mut card = col()
            .key("settings-card-luau-mods")
            .w_full()
            .min_w(0.0)
            .padding(pad)
            .gap(12.0)
            .radius(r + 4.0)
            .fill(soft_bg)
            .border(1.0, card_border(l))
            .child(header);

        if s.mod_commands.is_empty() {
            card = card.child(
                text("No mod commands loaded. Add .luau files in mods/ to register custom commands.")
                    .font(l.small())
                    .color(muted_fg(l))
                    .wrap(),
            );
        } else {
            let accent = active_accent(l);
            let mut mod_list_rows: Vec<El> = vec![];
            for m in &s.mod_commands {
                let label = match m.id.split_once(':') {
                    Some((stem, _)) if !stem.is_empty() => format!("{} · {stem}.luau", m.title),
                    _ => m.title.clone(),
                };
                mod_list_rows.push(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .px(if narrow { 10.0 } else { 14.0 })
                        .py(10.0)
                        .gap(10.0)
                        .center_y()
                        .child(icon(&icons::TERMINAL, 15.0).color(muted_fg(l)))
                        .child(text(label).font(l.font(13.0, 500.0)).color(l.ink).truncate().grow(1.0).min_w(0.0))
                        .child(text("Active").font(l.font(11.5, 550.0)).color(accent)),
                );
            }
            card = card.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(0.0)
                    .radius(r)
                    .clip_rounded(r)
                    .fill(l.page)
                    .border(1.0, card_border(l))
                    .children(interleave_dividers(l, mod_list_rows)),
            );
        }

        let mod_actions = row()
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .flex_wrap()
            .center_y()
            .child(
                row()
                    .key("settings-reload-mods")
                    .role("button")
                    .focusable(true)
                    .label("Reload mods")
                    .h(28.0)
                    .px(11.0)
                    .gap(6.0)
                    .center_y()
                    .radius(7.0)
                    .fill(if l.dark { l.wash(0.06) } else { l.page })
                    .hover_fill(l.wash(0.09))
                    .border(1.0, card_border(l))
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut State, tx: &mut rune::Tx| {
                        if s.config.mods.enabled {
                            s.mods = Mods::load(&s.dir.join("mods"));
                        } else {
                            s.mods = Mods::default();
                        }
                        s.mod_commands = s.mods.commands();
                        set_feedback(s, FeedbackField::Global, "Reloaded Luau mods", false);
                        tx.animated();
                    })
                    .child(icon(&icons::RELOAD, 13.5).color(muted_fg(l)))
                    .child(text("Reload mods").font(l.font(12.0, 550.0)).color(l.ink)),
            )
            .child(
                row()
                    .key("settings-open-mods-folder")
                    .role("button")
                    .focusable(true)
                    .label("Open mods folder")
                    .h(28.0)
                    .px(11.0)
                    .gap(6.0)
                    .center_y()
                    .radius(7.0)
                    .fill(if l.dark { l.wash(0.06) } else { l.page })
                    .hover_fill(l.wash(0.09))
                    .border(1.0, card_border(l))
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut State, _tx: &mut rune::Tx| {
                        if s.dir.as_os_str() != "/nonexistent" {
                            let dir = s.dir.join("mods");
                            let _ = std::fs::create_dir_all(&dir);
                            let _ = std::process::Command::new("open").arg(dir).spawn();
                        }
                    })
                    .child(icon(&icons::FOLDER, 13.5).color(muted_fg(l)))
                    .child(text("Open mods folder").font(l.font(12.0, 550.0)).color(l.ink)),
            );
        card = card.child(mod_actions);
        out.push(card);
    }

    out
}

// ---- reusable primitives ------------------------------------------------------------------------

fn inline_err_text(l: &Look, msg: &str) -> El {
    text(msg.to_string()).font(l.font(11.5, 550.0)).color(err_fg(l)).wrap()
}

fn setting_row(s: &State, l: &Look, title: &str, desc: &str, control: El, stack: bool) -> El {
    let _ = s;
    let info = col()
        .min_w(0.0)
        .gap(2.0)
        .child(text(title.to_string()).font(l.font(13.0, 550.0)).color(l.ink).wrap())
        .child(text(desc.to_string()).font(l.small()).color(muted_fg(l)).wrap());
    if stack {
        col().w_full().min_w(0.0).gap(8.0).child(info.w_full()).child(control)
    } else {
        row().w_full().min_w(0.0).gap(16.0).center_y().child(info.grow(1.0).min_w(0.0)).child(control)
    }
}

fn toggle_switch(l: &Look, key: &'static str, label: &'static str, on: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let track = if on { active_accent(l) } else { l.wash(0.18) };
    let thumb_x = if on { 18.0 } else { 2.0 };
    el()
        .key(key)
        .role("switch")
        .checked(on)
        .focusable(true)
        .label(label.to_string())
        .size(38.0, 22.0)
        .radius(11.0)
        .fill(track)
        .cursor(Cursor::Pointer)
        .on_press(f)
        .child(
            el()
                .size(18.0, 18.0)
                .radius(9.0)
                .fill(Color::WHITE)
                .shadow(0.0, 2.0, Color::BLACK.alpha(0.20))
                .pin(Some(thumb_x), Some(2.0), None, None)
                .transition(Transition::none()),
        )
}

#[allow(clippy::too_many_arguments)]
/// How much of a stretched segmented control a segment takes: 1 for labels of up to four
/// characters, more for longer ones, at most 1.5 ("Medium" gets 1.5, "Low" 1).
fn segment_weight(label: &str) -> f32 {
    (label.chars().count() as f32 / 4.0).clamp(1.0, 1.5)
}

fn segmented(
    l: &Look,
    r: f32,
    key_prefix: &'static str,
    options: &[(&'static str, String)],
    current: &str,
    disabled: bool,
    stretch: bool,
    on_pick: fn(&mut State, &'static str, &mut Tx),
) -> El {
    let mut bar = row()
        .role("radiogroup")
        .focus_group()
        .padding(2.0)
        .gap(2.0)
        .radius(r)
        .fill(l.wash(0.055))
        .border(1.0, quiet_line(l));
    if stretch {
        bar = bar.w_full().min_w(0.0);
    }
    let vals: Vec<&'static str> = options.iter().map(|&(v, _)| v).collect();
    for (idx, &(val, ref label)) in options.iter().enumerate() {
        let on = current.eq_ignore_ascii_case(val) && !disabled;
        let mut b = row()
            .key(format!("{key_prefix}-{val}"))
            .role("radio")
            .checked(on)
            .aria_disabled(disabled)
            .focusable(!disabled)
            .focus_selected(on)
            .label(label.clone())
            .h(26.0)
            .px(if stretch { 5.0 } else { 11.0 })
            .center()
            .radius((r - 2.0).max(4.0))
            .child(
                text(label.clone())
                    .font(l.font(if stretch { 11.0 } else { 12.0 }, if on { 600.0 } else { 500.0 }))
                    .color(if on { l.ink } else { muted_fg(l) })
                    .truncate(),
            );
        if stretch {
            // Like the Appearance popover's transparency levels: a longer label ("Medium") takes
            // width from its shorter neighbours ("Low", "High") so it never truncates.
            b = b.grow(segment_weight(label)).w(0.0).min_w(0.0);
        }
        if !disabled {
            let next_val = vals[(idx + 1) % vals.len()];
            let prev_val = vals[(idx + vals.len() - 1) % vals.len()];
            b = b
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| on_pick(s, val, tx))
                .on_key(move |s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                    Key::Right => {
                        on_pick(s, next_val, tx);
                        tx.focus(format!("{key_prefix}-{next_val}"), true);
                        true
                    }
                    Key::Left => {
                        on_pick(s, prev_val, tx);
                        tx.focus(format!("{key_prefix}-{prev_val}"), true);
                        true
                    }
                    _ => false,
                });
        }
        if on {
            b = b
                .fill(if l.dark { l.ink.alpha(0.16) } else { l.page })
                .shadow(1.0, 3.0, if l.dark { Color::BLACK.alpha(0.35) } else { Color::BLACK.alpha(0.08) });
        } else if !disabled {
            b = b.hover_fill(l.wash(0.05));
        }
        bar = bar.child(b);
    }
    if disabled { bar.opacity(0.55) } else { bar }
}

fn solid_button(l: &Look, r: f32, label: &str, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let fg = if l.dark { color("#121016") } else { Color::WHITE };
    row()
        .role("button")
        .focusable(true)
        .label(label.to_string())
        .h(34.0)
        .px(15.0)
        .center()
        .radius(r)
        .fill(l.ink)
        .hover_fill(l.ink.alpha(0.88))
        .cursor(Cursor::Pointer)
        .on_press(f)
        .child(text(label.to_string()).font(l.font(12.5, 550.0)).color(fg))
}

fn action_button(l: &Look, r: f32, label: &str, primary: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let bg = if primary {
        if l.dark { l.space.alpha(0.30) } else { active_tint_bg(l) }
    } else {
        l.wash(0.06)
    };
    let hover = if primary {
        if l.dark { l.space.alpha(0.42) } else { active_accent(l).alpha(0.20) }
    } else {
        l.wash(0.11)
    };
    let fg = if primary && !l.dark { active_accent(l) } else { l.ink };
    row()
        .role("button")
        .focusable(true)
        .label(label.to_string())
        .h(32.0)
        .px(13.0)
        .center()
        .radius(r)
        .fill(bg)
        .hover_fill(hover)
        .border(1.0, if primary { active_accent(l).alpha(0.45) } else { card_border(l) })
        .cursor(Cursor::Pointer)
        .on_press(f)
        .child(text(label.to_string()).font(l.font(12.5, if primary { 600.0 } else { 550.0 })).color(fg))
}

#[cfg(test)]
mod sleep_after_tests {
    /// The segmented control's keys are the registry's choices, minute for minute, in order.
    #[test]
    fn the_sleep_after_keys_are_the_registry_choices() {
        let minutes: Vec<String> = lointain_core::settings::SLEEP_AFTER_CHOICES.iter().map(|(m, _)| m.to_string()).collect();
        assert_eq!(minutes, super::SLEEP_AFTER_KEYS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn settings_renders_without_overflow_at_desktop_minimum_and_split_sizes() {
        // Full card at desktop and minimum sizes, light Air and Private night.
        for size in [(1320.0, 860.0), (720.0, 480.0)] {
            for private in [false, true] {
                for sec in Section::ALL {
                    let mut s = State::demo();
                    if private {
                        s.b.open_private("Private");
                    }
                    s.open_settings();
                    s.settings.section = sec;
                    let mut rt = Runtime::new(s, crate::view::view, size, Env::new(true, 1.0));
                    rt.frame(0.0);
                    rt.frame(1.0);
                    let elems = rt.elements();
                    let root = elems.iter().find(|e| e.path.ends_with("/settings-root") && !e.exiting).expect("settings-root").rect;
                    let content = elems.iter().find(|e| e.path.ends_with("/settings-content") && !e.exiting).expect("settings-content").rect;
                    assert!(root[2] > 300.0 && root[3] > 300.0, "private={private} {sec:?} {size:?}: tiny settings card {root:?}");
                    assert!(root[0] + root[2] <= size.0 + 0.5, "private={private} {sec:?} {size:?}: settings-root {root:?} overflows window width {}", size.0);
                    assert!(content[2] > 300.0 && content[3] > 180.0, "private={private} {sec:?} {size:?}: collapsed content pane {content:?}");
                    for el in elems.iter().filter(|e| e.path.contains("/settings-root/") && !e.exiting) {
                        assert!(
                            el.rect[0] >= root[0] - 1.0 && el.rect[0] + el.rect[2] <= root[0] + root[2] + 1.0,
                            "private={private} {sec:?} {size:?}: {} {:?} overflows settings-root {:?}",
                            el.path,
                            el.rect,
                            root
                        );
                    }
                }
            }
        }

        // Side-by-side split view at 720x480 and 900x600: every section fits inside its split pane.
        for size in [(720.0, 480.0), (900.0, 600.0)] {
            for sec in Section::ALL {
                let mut s = State::demo();
                let page = s.b.current().active.unwrap();
                s.open_settings();
                let settings_tab = s.b.current().active.unwrap();
                s.b.split(page, settings_tab, lointain_core::Side::Right).unwrap();
                s.settings.section = sec;
                let mut rt = Runtime::new(s, crate::view::view, size, Env::new(true, 1.0));
                rt.frame(0.0);
                rt.frame(1.0);
                let elems = rt.elements();
                let root = elems.iter().find(|e| e.path.ends_with("/settings-root") && !e.exiting).expect("settings-root").rect;
                assert!(root[0] + root[2] <= size.0 + 0.5, "split {sec:?} {size:?}: settings-root {root:?} overflows window");
                for el in elems.iter().filter(|e| e.path.contains("/settings-root/") && !e.exiting) {
                    assert!(
                        el.rect[0] >= root[0] - 1.0 && el.rect[0] + el.rect[2] <= root[0] + root[2] + 1.0,
                        "split {sec:?} {size:?}: {} {:?} overflows split settings-root {:?}",
                        el.path,
                        el.rect,
                        root
                    );
                }
            }
        }
    }

    #[test]
    fn search_preset_and_toggles_persist_to_config_toml_preserving_comments() {
        let dir = std::env::temp_dir().join(format!("lointain-settings-persist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.toml"), lointain_core::config::DEFAULT_FILE).unwrap();

        let mut s = State::demo();
        s.dir = dir.clone();
        s.open_settings();
        set_transparency(&mut s, "high");
        select_search_preset(&mut s, "Kagi", "https://kagi.com/search?q={}");
        set_page_scheme(&mut s, "dark");
        set_private_look(&mut s, "theme");
        toggle_restore_session(&mut s);
        toggle_sidebar_extensions(&mut s);
        set_sidebar_extension_open(&mut s, "tab");
        set_sidebar_popup(&mut s, "left");
        toggle_downloads_sidebar(&mut s);
        toggle_preview_pdfs(&mut s);
        toggle_mods_enabled(&mut s);

        let raw = std::fs::read_to_string(dir.join("config.toml")).unwrap();
        assert!(raw.starts_with("# Lointain settings."), "comments preserved");
        let parsed = Config::parse(&raw).expect("persisted config parses");
        assert_eq!(parsed.transparency, "high");
        assert_eq!(parsed.search.name, "Kagi");
        assert_eq!(parsed.search.url, "https://kagi.com/search?q={}");
        assert_eq!(parsed.pages.scheme, "dark");
        assert_eq!(parsed.private.look, "theme");
        assert!(!parsed.restore_session);
        assert!(!parsed.sidebar.extensions);
        assert_eq!(parsed.sidebar.extension_open, "tab");
        assert_eq!(parsed.sidebar.popup, "left");
        assert!(!parsed.downloads.sidebar);
        assert!(!parsed.downloads.preview_pdfs);
        assert!(!parsed.mods.enabled);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keybind_record_conflict_replace_unbind_and_reset_update_keymap_and_keys_toml() {
        let dir = std::env::temp_dir().join(format!("lointain-settings-keys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("keys.toml"), lointain_core::keys::DEFAULT_FILE).unwrap();

        let mut s = State::demo();
        s.dir = dir.clone();
        s.open_settings();

        let chord = Chord::parse("cmd+b").unwrap();
        record_chord(&mut s, "sidebar.toggle", chord);
        assert_eq!(s.keymap.hint("sidebar.toggle"), "⌘B");

        // Attempting to bind an already-owned chord (⌘T owned by bar.open) offers conflict replace.
        let taken = Chord::parse("cmd+t").unwrap();
        record_chord(&mut s, "find.open", taken);
        assert_eq!(s.keymap.hint("bar.open"), "⌘T");
        assert_eq!(s.keymap.hint("find.open"), "⌘F");
        assert!(s.settings.pending_conflict.is_some());

        // One-click Replace transfers ⌘T to find.open and unbinds bar.open.
        replace_conflict_chord(&mut s);
        assert_eq!(s.keymap.hint("find.open"), "⌘T");
        assert_eq!(s.keymap.hint("bar.open"), "");

        // macOS reserved shortcuts (⌘Q, ⌘V) are refused.
        record_chord(&mut s, "sidebar.toggle", Chord::parse("cmd+v").unwrap());
        assert_eq!(s.keymap.hint("sidebar.toggle"), "⌘B");

        unbind_key(&mut s, "sidebar.toggle");
        assert_eq!(s.keymap.hint("sidebar.toggle"), "");

        reset_key(&mut s, "sidebar.toggle");
        assert_eq!(s.keymap.hint("sidebar.toggle"), "⌘S");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn command_bar_shortcut_opens_settings_shortcuts_section() {
        let mut rt = Runtime::new(State::demo(), crate::view::view, (1280.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);

        // 1. Typing "shortcut" in the command bar and picking the top result opens Settings → Shortcuts.
        rt.update(|s, tx| {
            s.open_bar(crate::state::BarMode::NewTab, tx);
            s.bar.query = TextEdit::new("shortcut");
            let items = s.results();
            assert_eq!(items[0].title, "Keyboard shortcuts");
            let top = items.into_iter().next();
            s.choose(top, false, tx);
        });
        assert!(rt.state.settings_active(), "Settings tab should be active");
        assert_eq!(rt.state.settings.section, Section::Shortcuts);
        assert!(rt.state.toast.is_empty(), "must not open keys.toml or show an editor toast");

        // 2. When Settings is already active on another section, picking "Keyboard shortcuts" switches
        // to Shortcuts instead of toggling Settings closed.
        rt.update(|s, tx| {
            s.settings.section = Section::Appearance;
            s.open_bar(crate::state::BarMode::NewTab, tx);
            s.bar.query = TextEdit::new("shortcut");
            let top = s.results().into_iter().next();
            s.choose(top, false, tx);
        });
        assert!(rt.state.settings_active(), "Settings tab must stay open");
        assert_eq!(rt.state.settings.section, Section::Shortcuts);

        // 3. When Settings is an inactive tab on another section, picking "Keyboard shortcuts"
        // focuses it and switches to Shortcuts.
        rt.update(|s, tx| {
            s.settings.section = Section::General;
            let other = s.b.current().ordered().find(|&id| !s.is_settings_tab(id)).unwrap();
            s.select(other);
            assert!(!s.settings_active());
            s.shortcut("keys.open", tx);
        });
        assert!(rt.state.settings_active(), "keys.open shortcut should focus Settings");
        assert_eq!(rt.state.settings.section, Section::Shortcuts);
    }

    #[test]
    fn command_bar_modifies_every_config_parameter_and_shortcut_preserving_comments() {
        let dir = std::env::temp_dir().join(format!("lointain-bar-settings-parity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let downloads_dir = dir.join("custom-dl");
        std::fs::create_dir_all(&downloads_dir).unwrap();
        let downloads_str = downloads_dir.display().to_string();
        std::fs::write(dir.join("config.toml"), lointain_core::config::DEFAULT_FILE).unwrap();
        std::fs::write(dir.join("keys.toml"), lointain_core::keys::DEFAULT_FILE).unwrap();

        let mut st = State::with(
            dir.clone(),
            Config::default(),
            lointain_core::theme::Theme::default_theme(),
            lointain_core::Browser::new("Personal"),
            vec![],
            Mods::default(),
            Box::new(lointain_engine::seam::Replay::new(vec![])),
        );
        st.bar_inline = true;
        let mut rt = Runtime::new(st, crate::view::view, (1280.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);

        // 1. Everyday single-word queries are NEVER hijacked by settings rows.
        for word in ["green", "rust", "medium", "dark", "home"] {
            rt.update(|s, tx| {
                s.open_bar(crate::state::BarMode::NewTab, tx);
                s.bar.query = TextEdit::new(word);
                let items = s.results();
                assert!(
                    !items.iter().any(|i| matches!(&i.target, lointain_core::commands::Target::Mod(m) if m.starts_with("setting:"))),
                    "word {word:?} must not surface setting: rows"
                );
            });
        }

        // 2. Every single one of the 22 Config keys can be modified via the command bar (`set <key> <value>`).
        let updates: Vec<(&str, String)> = vec![
            ("transparency", "high".into()),
            ("home", "https://example.com".into()),
            ("extensions", "/tmp/ext-1".into()),
            ("spaces", "Personal, Work, Lab".into()),
            ("restore_session", "false".into()),
            ("icon_labels", "true".into()),
            ("search.name", "Kagi".into()),
            ("search.url", "https://kagi.com/search?q={}".into()),
            ("search.suggest", "off".into()),
            ("sidebar.side", "right".into()),
            ("sidebar.visible", "false".into()),
            ("sidebar.extensions", "false".into()),
            ("sidebar.extension_open", "tab".into()),
            ("sidebar.popup", "left".into()),
            ("sidebar.pinned_extensions", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into()),
            ("pages.scheme", "dark".into()),
            ("private.look", "theme".into()),
            ("downloads.folder", downloads_str.clone()),
            ("downloads.sidebar", "false".into()),
            ("downloads.preview_pdfs", "false".into()),
            ("mods.enabled", "false".into()),
            ("ai.provider", "ollama".into()),
            ("ai.model", "llama3.2".into()),
            ("ai.endpoint", "http://127.0.0.1:11434".into()),
            ("tabs.sleep_after", "45".into()),
        ];
        assert_eq!(updates.len(), lointain_core::settings::SETTINGS.len());

        for (key, val) in &updates {
            rt.update(|s, tx| {
                s.open_bar(crate::state::BarMode::NewTab, tx);
                s.bar.query = TextEdit::new(&format!("set {key} {val}"));
                let items = s.results();
                assert!(
                    matches!(&items[0].target, lointain_core::commands::Target::Mod(m) if m.starts_with("setting:set:")),
                    "top row for `set {key} {val}` must be setting:set (not Search), got {:?}",
                    items[0]
                );
                let pick = items.into_iter().next();
                s.choose(pick, false, tx);
            });
        }

        let raw_toml = std::fs::read_to_string(dir.join("config.toml")).unwrap();
        assert!(raw_toml.starts_with("# Lointain settings."), "comments preserved");
        let parsed = Config::parse(&raw_toml).expect("persisted config.toml parses");
        assert_eq!(parsed, rt.state.config);
        assert_eq!(parsed.transparency, "high");
        assert_eq!(parsed.home, "https://example.com");
        assert_eq!(parsed.extensions, vec!["/tmp/ext-1"]);
        assert_eq!(parsed.spaces, vec!["Personal", "Work", "Lab"]);
        assert!(!parsed.restore_session);
        assert!(parsed.icon_labels);
        assert_eq!(parsed.search.name, "Kagi");
        assert_eq!(parsed.search.url, "https://kagi.com/search?q={}");
        assert_eq!(parsed.search.suggest, lointain_core::config::Suggest::Off);
        assert_eq!(parsed.sidebar.side, "right");
        assert!(!parsed.sidebar.visible);
        assert!(!parsed.sidebar.extensions);
        assert_eq!(parsed.sidebar.extension_open, "tab");
        assert_eq!(parsed.sidebar.popup, "left");
        assert_eq!(parsed.sidebar.pinned_extensions, vec!["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"]);
        assert_eq!(parsed.pages.scheme, "dark");
        assert_eq!(parsed.private.look, "theme");
        assert_eq!(parsed.downloads.folder, downloads_str);
        assert!(!parsed.downloads.sidebar);
        assert!(!parsed.downloads.preview_pdfs);
        assert!(!parsed.mods.enabled);
        assert_eq!(parsed.ai.provider, "ollama");
        assert_eq!(parsed.ai.model, "llama3.2");
        assert_eq!(parsed.ai.endpoint, "http://127.0.0.1:11434");
        assert_eq!(parsed.tabs.sleep_after, 45);
        assert!(raw_toml.contains("sleep_after = 45"), "written as a bare whole number");

        // 3. Invalid inline `set` refuses cleanly without modifying config.toml.
        rt.update(|s, tx| {
            s.open_bar(crate::state::BarMode::NewTab, tx);
            s.bar.query = TextEdit::new("set pages.scheme neon");
            let items = s.results();
            let err_row = items
                .into_iter()
                .find(|i| matches!(&i.target, lointain_core::commands::Target::Mod(m) if is_bar_error_row(m)))
                .expect("invalid set should surface error hint row");
            s.choose(Some(err_row), false, tx);
        });
        assert_eq!(rt.state.config.pages.scheme, "dark");

        // 4. Settings Tab scope -> ShortcutEdit rebinds, unbinds, and resets in keys.toml.
        rt.update(|s, tx| {
            s.open_bar(crate::state::BarMode::NewTab, tx);
            s.bar.query = TextEdit::new("settings");
            assert!(s.enter_bar_scope());
            assert_eq!(
                s.bar.scope,
                Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::Settings))
            );
            let shortcuts_row = s
                .scope_items()
                .into_iter()
                .find(|r| r.title == "Keyboard shortcuts")
                .unwrap();
            s.choose_followup(Some(shortcuts_row), false, false, tx);
            assert_eq!(
                s.bar.scope,
                Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::Shortcuts))
            );
            s.bar.query = TextEdit::new("sidebar.toggle");
            let row = s.scope_items().into_iter().next().unwrap();
            s.choose_followup(Some(row), false, false, tx);
            assert_eq!(
                s.bar.scope,
                Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::ShortcutEdit("sidebar.toggle")))
            );
            s.bar.query = TextEdit::new("cmd+b");
            let bind_row = s.scope_items().into_iter().next().unwrap();
            s.choose_followup(Some(bind_row), false, false, tx);
        });
        assert_eq!(rt.state.keymap.hint("sidebar.toggle"), "⌘B");
        let keys_toml = std::fs::read_to_string(dir.join("keys.toml")).unwrap();
        assert!(keys_toml.contains("\"sidebar.toggle\" = \"cmd+b\""));

        // 5. ConfirmResetSettings resets all 21 non-extension keys on disk (preserving extensions).
        rt.update(|s, tx| {
            s.open_bar(crate::state::BarMode::NewTab, tx);
            s.enter_command_scope(lointain_core::scope::CommandScope::ResetSettings);
            let confirm = s.scope_items().into_iter().next().unwrap();
            assert_eq!(confirm.target, lointain_core::scope::FollowupTarget::ConfirmResetSettings);
            s.choose_followup(Some(confirm), false, false, tx);
        });
        let reset_toml = std::fs::read_to_string(dir.join("config.toml")).unwrap();
        let reset_cfg = Config::parse(&reset_toml).expect("reset config.toml parses");
        assert_eq!(reset_cfg.extensions, vec!["/tmp/ext-1"], "extensions preserved on reset");
        assert_eq!(Config { extensions: vec![], ..reset_cfg }, Config::default(), "every other key reset on disk");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn native_settings_edits_remaining_six_fields_and_sidebar_right_places_page_left() {
        let dir = std::env::temp_dir().join(format!("lointain-native-settings-6-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.toml"), lointain_core::config::DEFAULT_FILE).unwrap();

        let mut st = State::with(
            dir.clone(),
            Config::default(),
            lointain_core::theme::Theme::default_theme(),
            lointain_core::Browser::new("Personal"),
            vec![],
            Mods::default(),
            Box::new(lointain_engine::seam::Replay::new(vec![])),
        );
        st.open_settings_section(Section::General);
        let mut rt = Runtime::new(st, crate::view::view, (1280.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);

        // Page sits to the right of the left sidebar by default.
        let left_rect = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("settings-root")).expect("settings-root laid out").rect;
        assert!(left_rect[0] >= 240.0, "default left sidebar pushes page right: {left_rect:?}");

        // Edit all 6 newly surfaced native Settings controls.
        rt.update(|s, _tx| {
            s.settings.home_url = TextEdit::new("https://lointain.app");
            apply_home_url(s);
            s.settings.search_suggest = TextEdit::new("https://kagi.com/api/autosuggest?q={}");
            apply_custom_search_suggest(s);
            set_sidebar_side(s, "right");
            set_ai_provider(s, "ollama");
            s.settings.ai_model = TextEdit::new("llama3.2");
            s.settings.ai_endpoint = TextEdit::new("http://127.0.0.1:11434");
            apply_ai_details(s);
        });
        rt.frame(2.0);

        // With sidebar on the right, the page card sits at the left gutter (g = 10pt) and the
        // sidebar sits on the right edge.
        let right_rect = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("settings-root")).expect("settings-root laid out with right sidebar").rect;
        assert!(right_rect[0] <= 16.0, "right sidebar places page card at left gutter: {right_rect:?}");
        assert!(right_rect[0] + right_rect[2] < 1100.0, "right sidebar reserves width on right: {right_rect:?}");

        // All 6 values persisted cleanly to config.toml preserving comments.
        let raw = std::fs::read_to_string(dir.join("config.toml")).unwrap();
        assert!(raw.starts_with("# Lointain settings."));
        let parsed = Config::parse(&raw).expect("config.toml parses");
        assert_eq!(parsed.home, "https://lointain.app");
        assert_eq!(parsed.search.suggest, lointain_core::config::Suggest::Url("https://kagi.com/api/autosuggest?q={}".into()));
        assert_eq!(parsed.sidebar.side, "right");
        assert_eq!(parsed.ai.provider, "ollama");
        assert_eq!(parsed.ai.model, "llama3.2");
        assert_eq!(parsed.ai.endpoint, "http://127.0.0.1:11434");

        // Invalid AI endpoint is refused and keeps previous value.
        rt.update(|s, _tx| {
            s.settings.ai_endpoint = TextEdit::new("not-a-url");
            apply_ai_details(s);
        });
        assert_eq!(rt.state.config.ai.endpoint, "http://127.0.0.1:11434");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn common_shell_geometry_and_appearance_horizon_gating_hold_across_sections() {
        let rect_of = |rt: &Runtime<State>, key: &str| -> Option<[f32; 4]> {
            rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect)
        };

        for sec in Section::ALL {
            let mut s = State::demo();
            s.open_settings_section(sec);
            let mut rt = Runtime::new(s, crate::view::view, (1320.0, 860.0), Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(1.0);
            let hdr = rect_of(&rt, "settings-header").expect("settings-header");
            let badge = rect_of(&rt, "settings-header-badge").expect("settings-header-badge");
            let search = rect_of(&rt, "settings-search-box").expect("settings-search-box");
            let nav = rect_of(&rt, "settings-nav").expect("settings-nav");
            assert!((hdr[3] - 50.0).abs() < 0.5, "{sec:?}: header height {} != 50", hdr[3]);
            assert!((badge[2] - 24.0).abs() < 0.5 && (badge[3] - 24.0).abs() < 0.5, "{sec:?}: badge {badge:?} != 24x24");
            assert!((search[2] - 240.0).abs() < 0.5 && (search[3] - 30.0).abs() < 0.5, "{sec:?}: search {search:?} != 240x30");
            assert!((nav[2] - 204.0).abs() < 0.5, "{sec:?}: nav rail width {} != 204", nav[2]);
        }

        // Appearance live miniature preview mounts the Alpine horizon on Air Light and System,
        // and omits it on Dark page scheme and Private Night.
        let mut s = State::demo();
        s.open_settings_section(Section::Appearance);
        let mut rt = Runtime::new(s, crate::view::view, (1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);
        assert!(rect_of(&rt, "settings-appearance-preview").is_some());
        assert!(rect_of(&rt, "settings-preview-horizon").is_some(), "Light scheme shows Alpine horizon");

        rt.click("settings-scheme-system");
        rt.frame(1.2);
        assert!(rect_of(&rt, "settings-preview-horizon").is_some(), "System scheme shows Alpine horizon in light half");

        rt.click("settings-scheme-dark");
        rt.frame(1.4);
        assert!(rect_of(&rt, "settings-preview-horizon").is_none(), "Dark scheme omits light Alpine horizon");

        let mut priv_s = State::demo();
        priv_s.b.open_private("Private");
        priv_s.open_settings_section(Section::Appearance);
        let mut priv_rt = Runtime::new(priv_s, crate::view::view, (1320.0, 860.0), Env::new(true, 1.0));
        priv_rt.frame(0.0);
        priv_rt.frame(1.0);
        assert!(rect_of(&priv_rt, "settings-appearance-preview").is_some());
        assert!(rect_of(&priv_rt, "settings-preview-horizon").is_none(), "Private Night omits light Alpine horizon");
    }

    #[test]
    fn appearance_space_selector_hex_validation_and_extensions_order_work_interactively() {
        let mut s = State::demo();
        s.open_settings_section(Section::Appearance);
        let work_id = s.b.spaces[1].id;
        let mut rt = Runtime::new(s, crate::view::view, (1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);

        // Select Work space in the Space selector, then pick Green swatch (index 2).
        rt.click(&format!("settings-pick-space-{}", work_id.0));
        rt.frame(1.1);
        assert_eq!(rt.state.settings.colour_space, Some(work_id));
        rt.click("settings-swatch-2");
        rt.frame(1.2);
        assert_eq!(rt.state.b.space(work_id).unwrap().hue, 2);
        assert_eq!(rt.state.b.space(work_id).unwrap().color, None);

        // Invalid custom hex shows inline error without changing space colour; valid hex applies.
        rt.update(|s, _| {
            s.settings.custom_hex = TextEdit::new("#ZZZZZZ");
            apply_custom_hex(s);
        });
        assert!(field_has_err(&rt.state, &FeedbackField::CustomHex).is_some());
        assert_eq!(rt.state.b.space(work_id).unwrap().color, None);

        rt.update(|s, _| {
            s.settings.custom_hex = TextEdit::new("#F2A65A");
            apply_custom_hex(s);
        });
        assert!(field_has_err(&rt.state, &FeedbackField::CustomHex).is_none());
        assert_eq!(rt.state.b.space(work_id).unwrap().color.as_deref(), Some("#F2A65A"));

        // Toggle icon labels and verify swatches keep working without overflow.
        rt.click("settings-toggle-icon-labels");
        rt.frame(1.3);
        assert!(rt.state.config.icon_labels);

        // Extensions section renders Toolbar & Popups -> Chrome Extensions -> Luau Mods in order.
        rt.click("settings-nav-extensions");
        rt.frame(1.4);
        let elems = rt.elements();
        let y_of = |key: &str| elems.iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect[1]).expect(key);
        assert!(y_of("settings-card-toolbar-&-popups") < y_of("settings-card-chrome-extensions"));
        assert!(y_of("settings-card-chrome-extensions") < y_of("settings-card-luau-mods"));
    }
}
