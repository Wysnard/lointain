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
use rune::{Color, Cursor, El, Key, KeyEvent, ScrollSpec, TextEdit, Transition, Tx, col, el, icon, row, spacer, text, text_input};

use crate::appearance::{SWATCHES, title as cap_title};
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
            Section::Extensions => "Sidebar tiles, popups, Luau mods, and Chrome extensions",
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
        let hue = s.b.space(space_id).map(|sp| sp.hue).unwrap_or(0);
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
    persist_config(s, Some("sidebar"), "extensions", &TomlValue::Bool(on), if on { "Extension tiles shown in sidebar" } else { "Extension tiles hidden in sidebar" });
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

    for spec in SETTINGS {
        let haystack = format!("{} {} {}", spec.title, spec.key, spec.keywords).to_ascii_lowercase();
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
    let query = s.settings.search.text.trim().to_ascii_lowercase();
    let searching = !query.is_empty();

    let header = header_bar(s, l, compact, narrow);
    let body = if compact {
        let pills = compact_nav(s, l, narrow);
        let content = content_pane(s, l, reduced_transparency, &query, searching, true, narrow);
        col().w_full().min_w(0.0).grow(1.0).min_h(0.0).child(pills).child(el().w_full().h(1.0).fill(l.line)).child(content)
    } else {
        let rail = nav_rail(s, l);
        let content = content_pane(s, l, reduced_transparency, &query, searching, false, false);
        row().w_full().min_w(0.0).grow(1.0).min_h(0.0).child(rail).child(el().w(1.0).h_full().fill(l.line)).child(content)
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
        .child(el().w_full().h(1.0).fill(l.line))
        .child(body)
}

fn header_bar(s: &State, l: &Look, compact: bool, narrow: bool) -> El {
    let badge_bg = if l.dark { l.space.alpha(0.24) } else { mix_oklab(l.surface, l.space, 0.24) };
    let badge_fg = if l.dark { l.space } else { mix_oklab(l.space, l.ink, 0.45) };
    let badge = row().size(24.0, 24.0).center().radius(6.0).fill(badge_bg).child(icon(&icons::SETTINGS, 14.0).color(badge_fg));

    let mut search_box = row()
        .key("settings-search-box")
        .h(30.0)
        .px(9.0)
        .gap(6.0)
        .center_y()
        .radius(s.theme.radius.control)
        .fill(l.wash(0.055))
        .border(1.0, l.line)
        .child(icon(&icons::SEARCH, 13.0).color(muted_fg(l)))
        .child(
            text_input(&s.settings.search, l.small())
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
        let pill_bg = l.space.alpha(if l.dark { 0.22 } else { 0.14 });
        let pill_fg = if l.dark { l.ink } else { mix_oklab(l.space, l.ink, 0.55) };
        bar = bar.child(
            row()
                .key("settings-feedback")
                .h(24.0)
                .px(10.0)
                .center_y()
                .radius(12.0)
                .fill(pill_bg)
                .child(text(fb.msg.clone()).font(l.font(11.5, 550.0)).color(pill_fg).truncate()),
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
        .py(14.0)
        .gap(3.0)
        .fill(l.wash(0.024));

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
        let fg = if active { l.ink } else { l.ink.alpha(0.78) };
        let ic = if active {
            if l.dark { l.space } else { mix_oklab(l.space, l.ink, 0.45) }
        } else {
            muted_fg(l)
        };
        item = if active {
            item.fill(if l.dark { l.ink.alpha(0.11) } else { l.page }).shade(l.shadow_tab).edge(l.border_tab)
        } else {
            item.hover_fill(l.wash(0.06))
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
        .gap(8.0)
        .center_y()
        .radius(s.theme.radius.control)
        .hover_fill(l.wash(0.06))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| s.run(Action::OpenConfig, tx))
        .on_key(|_s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
            Key::Up => {
                tx.focus("settings-chrome-privacy", true);
                true
            }
            _ => false,
        })
        .child(icon(&icons::FOLDER, 14.0).color(muted_fg(l)))
        .child(text("Config folder").font(l.small()).color(muted_fg(l)));

    let chrome_btn = row()
        .key("settings-chrome-privacy")
        .role("button")
        .focusable(true)
        .label("Passwords, cookies and site permissions")
        .w_full()
        .h(32.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(s.theme.radius.control)
        .hover_fill(l.wash(0.06))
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
        .child(icon(&icons::LOCK, 14.0).color(muted_fg(l)))
        .child(text("Passwords & privacy").font(l.small()).color(muted_fg(l)).truncate());

    rail.child(spacer())
        .child(el().w_full().h(1.0).fill(l.line).my(4.0))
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

fn content_pane(s: &State, l: &Look, reduced_transparency: bool, query: &str, searching: bool, compact: bool, narrow: bool) -> El {
    let pad = if narrow { 10.0 } else if compact { 14.0 } else { 28.0 };
    let gap = if narrow { 10.0 } else if compact { 12.0 } else { 16.0 };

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
            let cards = section_cards(s, l, sec, reduced_transparency, Some(query), compact, narrow);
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
    } else {
        let sec = s.settings.section;
        if !compact {
            inner = inner.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(4.0)
                    .child(text(sec.title().to_string()).font(l.font(21.0, 620.0).tracking(-0.3)).color(l.ink))
                    .child(text(sec.subtitle().to_string()).font(l.small()).color(muted_fg(l)).wrap()),
            );
        } else if narrow {
            inner = inner.child(text(sec.title().to_string()).font(l.strong()).color(l.ink));
        }
        for card in section_cards(s, l, sec, reduced_transparency, None, compact, narrow) {
            inner = inner.child(card);
        }
    }

    let pane = col()
        .key("settings-content")
        .grow(1.0)
        .min_w(0.0)
        .scroll(ScrollSpec::default())
        .child(col().w_full().min_w(0.0).items_center().padding(pad).child(inner));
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

fn section_cards(s: &State, l: &Look, sec: Section, reduced_transparency: bool, query: Option<&str>, compact: bool, narrow: bool) -> Vec<El> {
    match sec {
        Section::Appearance => appearance_cards(s, l, reduced_transparency, query, compact, narrow),
        Section::General => general_cards(s, l, query, compact, narrow),
        Section::Shortcuts => shortcuts_cards(s, l, query, compact, narrow),
        Section::Extensions => extensions_cards(s, l, query, compact, narrow),
    }
}

// ---- Appearance section -------------------------------------------------------------------------

fn appearance_cards(s: &State, l: &Look, reduced_transparency: bool, query: Option<&str>, compact: bool, narrow: bool) -> Vec<El> {
    let mut out = vec![];
    let r = s.theme.radius.control;

    // Rich live miniature window preview (shown on desktop widths so compact opens straight onto controls).
    if query.is_none() && !compact {
        out.push(live_window_preview(s, l, reduced_transparency, r));
    }

    // Space colour card
    if matches_query(query, "space colour color tint swatch palette hex appearance") {
        if s.b.in_private() {
            out.push(group_card(
                s,
                l,
                Some("Space colour"),
                vec![text("Private browsing keeps its own look. Switch to a normal space to pick a space colour.").font(l.small()).color(muted_fg(l)).wrap()],
            ));
        } else {
            let space_id = target_space_id(s);
            let sp = s.b.space(space_id).unwrap_or_else(|| s.b.current());

            let mut card_items: Vec<El> = vec![text("Each space has its own colour.").font(l.small()).color(muted_fg(l)).wrap()];

            // Space switcher pills so any space can be recoloured without leaving Settings.
            let normal_spaces: Vec<&lointain_core::Space> = s.b.spaces.iter().filter(|sp| !sp.private).collect();
            if normal_spaces.len() > 1 {
                let mut picker = row().key("settings-space-picker").role("radiogroup").focus_group().label("Space to colour").w_full().min_w(0.0).gap(6.0).flex_wrap().center_y();
                for space in normal_spaces {
                    let sid = space.id;
                    let selected = sid == space_id;
                    let dot_col = l.space_of(space);
                    let hex_for_space = space.color.clone();
                    picker = picker.child(
                        row()
                            .key(format!("settings-pick-space-{}", sid.0))
                            .role("radio")
                            .checked(selected)
                            .focusable(true)
                            .focus_selected(selected)
                            .label(format!("Colour for {}", space.name))
                            .h(26.0)
                            .px(9.0)
                            .gap(6.0)
                            .center_y()
                            .radius(13.0)
                            .cursor(Cursor::Pointer)
                            .fill(if selected { l.wash(0.11) } else { l.wash(0.03) })
                            .border(1.0, if selected { l.ink.alpha(0.35) } else { l.line })
                            .hover_fill(l.wash(0.09))
                            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                                s.settings.colour_space = Some(sid);
                                s.settings.custom_hex = TextEdit::new(hex_for_space.as_deref().unwrap_or(""));
                                tx.animated();
                            })
                            .child(el().size(8.0, 8.0).radius(4.0).fill(dot_col))
                            .child(text(space.name.clone()).font(l.font(11.5, if selected { 650.0 } else { 500.0 })).color(l.ink)),
                    );
                }
                card_items.push(picker);
            }

            let show_labels = s.config.icon_labels;
            let mut swatches = row().key("settings-swatches").role("radiogroup").focus_group().label(format!("Colour for {}", sp.name)).w_full().min_w(0.0).gap(if show_labels { 6.0 } else { 10.0 }).center_y().flex_wrap();
            for (i, name) in SWATCHES.iter().enumerate() {
                let c = color(s.theme.space_color(i));
                let on = sp.color.is_none() && sp.hue % SWATCHES.len() == i;
                let ring = if on { l.ink } else { mix_oklab(c, l.ink, 0.34).alpha(0.55) };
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
                            .border(if on { 1.5 } else { 1.0 }, if on { ring } else { l.line })
                            .hover_fill(c.alpha(0.18))
                            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                                set_space_colour_for(s, space_id, SpaceColor::Palette(i), name);
                                s.settings.custom_hex = TextEdit::new("");
                                tx.animated();
                            })
                            .child(el().size(14.0, 14.0).radius(7.0).fill(c).border(1.0, l.line))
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
                            .size(30.0, 30.0)
                            .center()
                            .radius(15.0)
                            .cursor(Cursor::Pointer)
                            .fill(c)
                            .border(if on { 2.0 } else { 1.0 }, ring)
                            .hover_fill(mix_oklab(c, l.ink, 0.08))
                            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                                set_space_colour_for(s, space_id, SpaceColor::Palette(i), name);
                                s.settings.custom_hex = TextEdit::new("");
                                tx.animated();
                            })
                            .child(if on { icon(&icons::CHECK, 13.0).color(l.ink) } else { el() }),
                    );
                }
            }
            card_items.push(swatches);

            let hex_err = field_has_err(s, &FeedbackField::CustomHex);
            let saved_hex = sp.color.as_deref().unwrap_or("");
            let hex_dirty = !s.settings.custom_hex.text.trim().eq_ignore_ascii_case(saved_hex);
            let mut hex_row = row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .flex_wrap()
                .center_y()
                .child(text("Custom hex").font(l.small()).color(muted_fg(l)))
                .child(
                    row()
                        .w(if narrow { 104.0 } else { 124.0 })
                        .h(30.0)
                        .px(9.0)
                        .center_y()
                        .radius(r)
                        .fill(l.wash(0.05))
                        .border(1.0, if hex_err.is_some() { err_border(l) } else { l.line })
                        .child(
                            text_input(&s.settings.custom_hex, l.small())
                                .key("settings-hex-input")
                                .single_line()
                                .label("Custom space hex colour")
                                .placeholder("#RRGGBB", muted_fg(l))
                                .color(l.ink)
                                .caret(l.accent, l.accent.alpha(0.3))
                                .grow(1.0)
                                .min_w(0.0)
                                .h(26.0)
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
                hex_row = hex_row.child(text("Unsaved").font(l.font(11.0, 550.0)).color(muted_fg(l)));
            }
            card_items.push(hex_row);
            if let Some(msg) = hex_err {
                card_items.push(inline_err_text(l, msg));
            }

            out.push(group_card(s, l, Some(&format!("Space colour · {}", sp.name)), card_items));
        }
    }

    // Window & Pages card
    let mut rows = vec![];
    if matches_query(query, "transparency glass frost window frame desktop shows through blur opacity appearance") {
        let solid_private = s.b.in_private() && crate::private::is_night(s);
        let disabled = solid_private || reduced_transparency;
        let note = if solid_private {
            "Private night look stays solid; change transparency from a normal space."
        } else if reduced_transparency {
            "Reduce Transparency is enabled in macOS System Settings."
        } else {
            "How much of the desktop shows through the window frame across all spaces."
        };
        let effective_level = if solid_private || reduced_transparency { "none" } else { s.config.transparency.as_str() };
        let seg = glass_segmented(
            l,
            r,
            "settings-glass",
            effective_level,
            disabled,
            compact || narrow,
            s.config.icon_labels,
            |s, val, tx| {
                set_transparency(s, val);
                tx.animated();
            },
        );
        let label = if solid_private || reduced_transparency {
            "Window transparency · Solid".to_string()
        } else {
            format!("Window transparency · {}", cap_title(&s.config.transparency))
        };
        rows.push(setting_row(s, l, &label, note, seg, compact || narrow));
    }

    if matches_query(query, "page colour color scheme light dark mode system websites macos appearance") {
        let seg = icon_segmented(
            l,
            r,
            "settings-scheme",
            &[("light", "Light", &icons::SUN), ("system", "System", &icons::CONTRAST), ("dark", "Dark", &icons::MOON)],
            &s.config.pages.scheme,
            false,
            compact || narrow,
            s.config.icon_labels,
            |s, val, tx| {
                set_page_scheme(s, val);
                tx.animated();
            },
        );
        let label = format!("Page colour scheme · {}", cap_title(&s.config.pages.scheme));
        rows.push(setting_row(
            s,
            l,
            &label,
            "Light is the default; System follows macOS.",
            seg,
            compact || narrow,
        ));
    }

    if matches_query(query, "private browsing look night theme dark incognito appearance") {
        let seg = icon_segmented(
            l,
            r,
            "settings-private",
            &[("night", "Night", &icons::MASK), ("theme", "Air", &icons::AIR_LOOK)],
            &s.config.private.look,
            false,
            compact || narrow,
            s.config.icon_labels,
            |s, val, tx| {
                set_private_look(s, val);
                tx.animated();
            },
        );
        let look_name = if s.config.private.look.eq_ignore_ascii_case("theme") { "Air theme" } else { "Night" };
        let label = format!("Private browsing look · {look_name}");
        rows.push(setting_row(
            s,
            l,
            &label,
            "Night uses a solid dark frame for private sessions; Air theme keeps your light look.",
            seg,
            compact || narrow,
        ));
    }

    if matches_query(query, "icon labels minimalist compact captions text pickers appearance") {
        rows.push(setting_row(
            s,
            l,
            "Show labels on icon pickers",
            "Minimalist icons by default, or add short captions.",
            toggle_switch(l, "settings-toggle-icon-labels", "Show labels on icon pickers", s.config.icon_labels, |s, tx| {
                toggle_icon_labels(s);
                tx.animated();
            }),
            false,
        ));
    }

    if !rows.is_empty() {
        out.push(group_card(s, l, Some("Window & Pages"), rows));
    }
    out
}

/// Full-width live miniature of the Lointain window reflecting space colour, transparency level,
/// and page colour scheme (Light / System / Dark).
fn live_window_preview(s: &State, l: &Look, reduced_transparency: bool, r: f32) -> El {
    let space_id = target_space_id(s);
    let sp = s.b.space(space_id).unwrap_or_else(|| s.b.current());
    let active_colour = if s.b.in_private() {
        if crate::private::is_night(s) { "Night".to_string() } else { "Air theme".to_string() }
    } else {
        sp.color.clone().unwrap_or_else(|| SWATCHES[sp.hue % SWATCHES.len()].to_string())
    };
    let solid_private = s.b.in_private() && crate::private::is_night(s);
    let effective_glass = if solid_private || reduced_transparency { 0.0 } else { s.config.glass() };
    let trans_label = if solid_private {
        "Solid (Private night)".to_string()
    } else if reduced_transparency {
        "Solid (Reduce Transparency)".to_string()
    } else {
        format!("Transparency: {}", cap_title(&s.config.transparency))
    };

    // Frame opacity scales inversely with transparency so the wallpaper behind shows through.
    let frame_alpha = (1.0 - effective_glass * 0.62).clamp(0.42, 1.0);
    let preview_space = if s.b.in_private() { l.space } else { l.space_of(sp) };
    let preview_frame = if s.b.in_private() {
        l.frame.alpha(frame_alpha)
    } else {
        let base = color(&s.theme.colors.frame);
        mix_oklab(base, preview_space, s.theme.colors.tint.clamp(0.0, 1.0)).alpha(frame_alpha)
    };
    let thumb_border = if l.dark { l.ink.alpha(0.24) } else { l.line };

    // Mini web page inside the miniature window reflects `pages.scheme` (Light / Dark / System).
    let scheme = s.config.pages.scheme.to_ascii_lowercase();
    let mini_page = match scheme.as_str() {
        "dark" => col()
            .grow(1.0)
            .h_full()
            .padding(8.0)
            .gap(5.0)
            .radius(6.0)
            .fill(color("#1C1D22"))
            .border(1.0, Color::WHITE.alpha(0.14))
            .child(el().w(64.0).h(6.0).radius(3.0).fill(Color::WHITE.alpha(0.75)))
            .child(el().w_full().h(4.0).radius(2.0).fill(Color::WHITE.alpha(0.28)))
            .child(el().w(84.0).h(4.0).radius(2.0).fill(Color::WHITE.alpha(0.22))),
        "system" => row()
            .grow(1.0)
            .h_full()
            .radius(6.0)
            .clip_rounded(6.0)
            .border(1.0, thumb_border)
            .child(
                col()
                    .grow(1.0)
                    .h_full()
                    .padding(7.0)
                    .gap(5.0)
                    .fill(Color::WHITE)
                    .child(el().w(34.0).h(5.0).radius(2.5).fill(color("#1F2328").alpha(0.72)))
                    .child(el().w_full().h(3.5).radius(2.0).fill(color("#1F2328").alpha(0.22))),
            )
            .child(
                col()
                    .grow(1.0)
                    .h_full()
                    .padding(7.0)
                    .gap(5.0)
                    .fill(color("#1C1D22"))
                    .child(el().w(34.0).h(5.0).radius(2.5).fill(Color::WHITE.alpha(0.75)))
                    .child(el().w_full().h(3.5).radius(2.0).fill(Color::WHITE.alpha(0.25))),
            ),
        _ => col()
            .grow(1.0)
            .h_full()
            .padding(8.0)
            .gap(5.0)
            .radius(6.0)
            .fill(Color::WHITE)
            .border(1.0, thumb_border)
            .child(el().w(64.0).h(6.0).radius(3.0).fill(color("#1F2328").alpha(0.72)))
            .child(el().w_full().h(4.0).radius(2.0).fill(color("#1F2328").alpha(0.22)))
            .child(el().w(84.0).h(4.0).radius(2.0).fill(color("#1F2328").alpha(0.16))),
    };

    // Soft desktop wallpaper backdrop behind the miniature window so transparency is immediately visible.
    let wallpaper = row()
        .w_full()
        .h(92.0)
        .radius(r + 2.0)
        .clip_rounded(r + 2.0)
        .border(1.0, thumb_border)
        .child(
            // Wallpaper bands behind the floating window frame
            row()
                .w_full()
                .h_full()
                .fill(if l.dark { color("#161A24") } else { color("#DCE4EE") })
                .child(el().grow(1.0).h_full().fill(if l.dark { color("#252B3B") } else { color("#C8D8EA") }))
                .child(el().grow(1.0).h_full().fill(if l.dark { color("#31263B") } else { color("#E6D2C5") }))
                .child(el().grow(1.0).h_full().fill(if l.dark { color("#1F3033") } else { color("#CBE0D4") })),
        )
        .child(
            // Miniature Lointain window floating over the wallpaper
            row()
                .pin(Some(14.0), Some(10.0), Some(14.0), Some(10.0))
                .padding(6.0)
                .gap(6.0)
                .radius(8.0)
                .fill(preview_frame)
                .border(1.0, thumb_border)
                .child(
                    col()
                        .w(54.0)
                        .h_full()
                        .gap(4.0)
                        .child(el().w_full().h(10.0).radius(4.0).fill(l.wash(0.14)))
                        .child(el().w_full().h(8.0).radius(3.0).fill(preview_space.alpha(0.75)))
                        .child(el().w(36.0).h(6.0).radius(3.0).fill(l.wash(0.14)))
                        .child(spacer())
                        .child(
                            row()
                                .gap(4.0)
                                .child(el().size(7.0, 7.0).radius(3.5).fill(preview_space))
                                .child(el().size(7.0, 7.0).radius(3.5).fill(l.wash(0.22))),
                        ),
                )
                .child(mini_page),
        );

    let caption = row()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .child(el().size(9.0, 9.0).radius(4.5).fill(preview_space))
        .child(text(format!("{} · {}", sp.name, active_colour)).font(l.strong()).color(l.ink))
        .child(spacer())
        .child(text(format!("{trans_label}  ·  Pages: {}", cap_title(&s.config.pages.scheme))).font(l.small()).color(muted_fg(l)).truncate());

    col()
        .key("settings-appearance-preview")
        .w_full()
        .min_w(0.0)
        .padding(14.0)
        .gap(10.0)
        .radius(r + 4.0)
        .fill(l.surface)
        .border(1.0, l.line)
        .child(wallpaper)
        .child(caption)
}

// ---- General section ----------------------------------------------------------------------------

fn general_cards(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool) -> Vec<El> {
    let mut out = vec![];
    let r = s.theme.radius.control;

    // 1. Search engine (minimalist brand icon tiles; active name shown quietly in header)
    if matches_query(query, "search engine duckduckgo kagi google brave perplexity startpage custom url query general") {
        let mut grid = row().key("settings-search-presets").role("radiogroup").focus_group().label("Search engine presets").w_full().min_w(0.0).gap(8.0).flex_wrap();
        for p in SEARCH_PRESETS {
            let active = s.config.search.url.eq_ignore_ascii_case(p.url);
            let name = p.name;
            let url = p.url;
            let fg = if active {
                if l.dark { l.space } else { mix_oklab(l.space, l.ink, 0.55) }
            } else {
                l.ink.alpha(0.80)
            };
            let mut tile = row()
                .key(format!("settings-preset-{}", name.to_ascii_lowercase()))
                .role("radio")
                .checked(active)
                .focusable(true)
                .focus_selected(active)
                .label(format!("Search with {name}"))
                .h(48.0)
                .min_w(if narrow { 44.0 } else { 72.0 })
                .grow(1.0)
                .center()
                .radius(r + 2.0)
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
                });
            tile = if active {
                tile.fill(l.space.alpha(if l.dark { 0.24 } else { 0.16 })).border(1.5, l.space.alpha(0.75))
            } else {
                tile.fill(l.wash(0.035)).hover_fill(l.wash(0.075)).border(1.0, l.line)
            };
            let mark = match icons::site_pixels(name) {
                Some(px) => icons::brand_el(px, if s.config.icon_labels { 20.0 } else { 24.0 }, 6.0),
                None => icon(&icons::SEARCH, 21.0).color(fg),
            };
            let tile_inner = if s.config.icon_labels {
                col()
                    .items_center()
                    .gap(3.0)
                    .child(mark)
                    .child(text(name.to_string()).font(l.font(10.5, if active { 650.0 } else { 500.0 })).color(if active { l.ink } else { muted_fg(l) }).truncate())
            } else {
                mark
            };
            tile = tile.child(tile_inner);
            if active {
                tile = tile.child(
                    row()
                        .size(14.0, 14.0)
                        .center()
                        .radius(7.0)
                        .fill(if l.dark { l.space } else { mix_oklab(l.space, l.ink, 0.45) })
                        .pin(None, Some(5.0), Some(5.0), None)
                        .child(icon(&icons::CHECK, 8.5).color(if l.dark { color("#121016") } else { Color::WHITE })),
                );
            }
            grid = grid.child(tile);
        }

        let name_err = field_has_err(s, &FeedbackField::SearchName);
        let url_err = field_has_err(s, &FeedbackField::SearchUrl);
        let search_err = name_err.or(url_err);
        let search_dirty = s.settings.search_name.text.trim() != s.config.search.name
            || s.settings.search_url.text.trim() != s.config.search.url;
        let name_border = if name_err.is_some() { err_border(l) } else { l.line };
        let url_border = if url_err.is_some() { err_border(l) } else { l.line };

        let name_box = row()
            .w(if compact { 120.0 } else { 150.0 })
            .min_w(0.0)
            .h(32.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.05))
            .border(1.0, name_border)
            .child(
                text_input(&s.settings.search_name, l.small())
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
            .h(32.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.05))
            .border(1.0, url_border)
            .child(
                text_input(&s.settings.search_url, l.small())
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
        let save_btn = action_button(l, r, "Save", search_dirty, |s, tx| {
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
                        .child(text("Engine name").font(l.font(11.0, 550.0)).color(muted_fg(l)))
                        .child(row().w_full().min_w(0.0).gap(8.0).center_y().child(name_box.grow(1.0)).child(save_btn)),
                )
                .child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .gap(4.0)
                        .child(text("Search URL template").font(l.font(11.0, 550.0)).color(muted_fg(l)))
                        .child(url_box.w_full()),
                )
        } else {
            row()
                .key("settings-custom-search-wide")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .child(col().w(150.0).gap(4.0).child(text("Engine name").font(l.font(11.0, 550.0)).color(muted_fg(l))).child(name_box))
                .child(col().grow(1.0).min_w(0.0).gap(4.0).child(text("Search URL template").font(l.font(11.0, 550.0)).color(muted_fg(l))).child(url_box))
                .child(col().gap(4.0).child(text(" ").font(l.font(11.0, 550.0)).color(Color::TRANSPARENT)).child(save_btn))
        };
        let mut hint_row = row()
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .center_y()
            .child(text("Use {} where your search words go.").font(l.font(11.0, 450.0)).color(muted_fg(l)).wrap().grow(1.0).min_w(0.0));
        if search_dirty {
            hint_row = hint_row.child(text("Unsaved").font(l.font(11.0, 550.0)).color(muted_fg(l)));
        }
        let mut custom = col().w_full().min_w(0.0).gap(8.0).child(custom_inputs).child(hint_row);
        if let Some(msg) = search_err {
            custom = custom.child(inline_err_text(l, msg));
        }

        let shown_engine = s.settings.hovered_engine.unwrap_or(s.config.search.name.as_str());
        let card_title = format!("Search engine · {shown_engine}");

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
            .h(32.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.05))
            .border(1.0, if sug_err.is_some() { err_border(l) } else { l.line })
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

        out.push(group_card(
            s,
            l,
            Some(&card_title),
            vec![
                grid,
                el().w_full().h(1.0).fill(l.line),
                custom,
                el().w_full().h(1.0).fill(l.line),
                suggest_block,
            ],
        ));
    }

    // 2. Startup, Spaces & Sidebar
    let mut startup_rows = vec![];
    if matches_query(query, "restore previous session bring back startup tabs spaces reopen general") {
        startup_rows.push(setting_row(
            s,
            l,
            "Restore previous session",
            "Bring back your open tabs and spaces when Lointain starts.",
            toggle_switch(l, "settings-toggle-restore", "Restore previous session", s.config.restore_session, |s, tx| {
                toggle_restore_session(s);
                tx.animated();
            }),
            false,
        ));
    }

    if matches_query(query, "home page homepage start url new tab general") {
        let home_dirty = s.settings.home_url.text.trim() != s.config.home;
        let home_input = row()
            .grow(1.0)
            .min_w(0.0)
            .h(32.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.05))
            .border(1.0, l.line)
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
                .child(text("Home page URL").font(l.strong()).color(l.ink))
                .child(text("Optional address opened in a new tab. Leave empty to open the command bar.").font(l.small()).color(muted_fg(l)).wrap())
                .child(row().w_full().min_w(0.0).gap(8.0).center_y().child(home_input).child(home_save)),
        );
    }

    if matches_query(query, "sidebar visible show hide launch default general") {
        let toggle_hint = s.keymap.hint("sidebar.toggle");
        let desc = if toggle_hint.is_empty() {
            "You can still toggle the sidebar anytime from the command bar.".to_string()
        } else {
            format!("You can still toggle the sidebar anytime with {toggle_hint}.")
        };
        startup_rows.push(setting_row(
            s,
            l,
            "Show sidebar on launch",
            &desc,
            toggle_switch(l, "settings-toggle-sidebar-visible", "Show sidebar on launch", s.config.sidebar.visible, |s, tx| {
                toggle_sidebar_visible(s);
                tx.animated();
            }),
            false,
        ));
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

    if matches_query(query, "default spaces first run workspaces startup general") {
        let mut chips = row().w_full().min_w(0.0).gap(6.0).flex_wrap().center_y();
        for (i, name) in s.config.spaces.iter().enumerate() {
            let mut chip = row()
                .h(28.0)
                .pl(10.0)
                .pr(if s.config.spaces.len() > 1 { 4.0 } else { 10.0 })
                .gap(4.0)
                .center_y()
                .radius(14.0)
                .fill(l.wash(0.06))
                .border(1.0, l.line)
                .child(text(name.clone()).font(l.small()).color(l.ink));
            if s.config.spaces.len() > 1 {
                chip = chip.child(
                    row()
                        .key(format!("settings-space-rm-{i}"))
                        .size(24.0, 24.0)
                        .center()
                        .radius(12.0)
                        .role("button")
                        .focusable(true)
                        .label(format!("Remove {name}"))
                        .cursor(Cursor::Pointer)
                        .hover_fill(l.wash(0.12))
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
            .flex_wrap()
            .center_y()
            .child(
                row()
                    .w(if narrow { 130.0 } else { 180.0 })
                    .min_w(0.0)
                    .h(30.0)
                    .px(10.0)
                    .center_y()
                    .radius(r)
                    .fill(l.wash(0.05))
                    .border(1.0, if sp_err.is_some() { err_border(l) } else { l.line })
                    .child(
                        text_input(&s.settings.new_space_name, l.small())
                            .key("settings-new-space-input")
                            .single_line()
                            .label("Add space name")
                            .placeholder("Add space name…", muted_fg(l))
                            .color(l.ink)
                            .caret(l.accent, l.accent.alpha(0.3))
                            .grow(1.0)
                            .min_w(0.0)
                            .h(26.0)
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
            .gap(8.0)
            .child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text("Spaces for a new profile").font(l.strong()).color(l.ink))
                    .child(text("Created when Lointain starts without a saved session.").font(l.small()).color(muted_fg(l)).wrap()),
            )
            .child(chips)
            .child(add_row);
        if let Some(msg) = sp_err {
            block = block.child(inline_err_text(l, msg));
        }
        startup_rows.push(block);
    }

    if !startup_rows.is_empty() {
        out.push(group_card(s, l, Some("Startup & Sidebar"), startup_rows));
    }

    // 3. Downloads
    let mut dl_rows = vec![];
    if matches_query(query, "downloads folder path save location home folder dialog finder general") {
        let dl_err = field_has_err(s, &FeedbackField::Downloads);
        let dl_dirty = s.settings.downloads_folder.text.trim() != s.config.downloads.folder;
        let input_box = row()
            .grow(1.0)
            .min_w(0.0)
            .h(32.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.05))
            .border(1.0, if dl_err.is_some() { err_border(l) } else { l.line })
            .child(
                text_input(&s.settings.downloads_folder, l.small())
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
            .child(action_button(l, r, "Save", dl_dirty, |s, tx| {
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
            col().w_full().min_w(0.0).gap(8.0).child(input_box.w_full()).child(btns)
        } else {
            row().w_full().min_w(0.0).gap(8.0).center_y().child(input_box).child(btns)
        };
        let mut block = col()
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .child(text("Download folder").font(l.strong()).color(l.ink))
            .child(text("Files save straight here without a dialog. ~ is your home folder.").font(l.small()).color(muted_fg(l)).wrap())
            .child(folder_row);
        if let Some(msg) = dl_err {
            block = block.child(inline_err_text(l, msg));
        }
        dl_rows.push(block);
    }

    if matches_query(query, "downloads sidebar cards progress show hide general") {
        dl_rows.push(setting_row(
            s,
            l,
            "Show downloads in sidebar",
            "Show active and recent downloads at the bottom of the sidebar.",
            toggle_switch(l, "settings-toggle-downloads-sidebar", "Show downloads in sidebar", s.config.downloads.sidebar, |s, tx| {
                toggle_downloads_sidebar(s);
                tx.animated();
            }),
            false,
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
        out.push(group_card(s, l, Some("Downloads"), dl_rows));
    }

    // 4. AI Assistant (provider, model, local endpoint; secrets stay in keychain, never config.toml)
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
            .h(32.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.05))
            .border(1.0, l.line)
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
            .h(32.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.05))
            .border(1.0, if ep_err.is_some() { err_border(l) } else { l.line })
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
            .child(text("Model & local endpoint").font(l.strong()).color(l.ink))
            .child(text("API keys and OAuth tokens stay in your keychain, never in config.toml.").font(l.small()).color(muted_fg(l)).wrap())
            .child(ai_inputs);
        if let Some(msg) = ep_err {
            ai_detail_block = ai_detail_block.child(inline_err_text(l, msg));
        }
        out.push(group_card(
            s,
            l,
            Some("AI Assistant"),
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
        ));
    }

    // 5. Privacy & site data (explicitly names passwords, cookies, and site permissions)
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
        out.push(group_card(
            s,
            l,
            Some("Privacy & site data"),
            vec![setting_row(
                s,
                l,
                "Passwords, cookies, and site permissions",
                "Managed in Chromium settings (chrome://settings). Opens in a new tab without closing Settings.",
                actions,
                compact || narrow,
            )],
        ));
    }

    // 5. Reset defaults
    if matches_query(query, "reset defaults config restore factory general") {
        let reset_row = if s.settings.reset_armed {
            col()
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text("Reset settings to defaults?").font(l.strong()).color(l.ink))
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
                                .h(30.0)
                                .px(12.0)
                                .center_y()
                                .radius(r)
                                .fill(err_fg(l))
                                .cursor(Cursor::Pointer)
                                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                                    reset_all_defaults(s);
                                    tx.animated();
                                })
                                .child(text("Confirm reset").font(l.font(12.0, 650.0)).color(if l.dark { color("#121016") } else { Color::WHITE })),
                        )
                        .child(action_button(l, r, "Cancel", false, |s, tx| {
                            s.settings.reset_armed = false;
                            tx.animated();
                        })),
                )
        } else {
            setting_row(
                s,
                l,
                "Reset settings to defaults",
                "Restores Lointain's default preferences. Extensions, comments, keyboard shortcuts, and space colours are not changed.",
                row()
                    .key("settings-reset-btn")
                    .role("button")
                    .focusable(true)
                    .label("Reset settings to defaults")
                    .h(30.0)
                    .px(11.0)
                    .gap(6.0)
                    .center_y()
                    .radius(r)
                    .fill(l.wash(0.06))
                    .hover_fill(l.wash(0.11))
                    .border(1.0, l.line)
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut State, tx: &mut rune::Tx| {
                        s.settings.reset_armed = true;
                        tx.animated();
                    })
                    .child(icon(&icons::ROTATE_CCW, 13.0).color(muted_fg(l)))
                    .child(text("Reset defaults").font(l.font(12.0, 550.0)).color(l.ink)),
                compact || narrow,
            )
        };
        out.push(group_card(s, l, Some("Reset"), vec![reset_row]));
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

fn shortcuts_cards(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool) -> Vec<El> {
    let r = s.theme.radius.control;
    let defaults = Keymap::default();

    let mut entries: Vec<(&'static str, &'static str)> = BINDINGS.iter().map(|&(id, title, _)| (id, title)).collect();
    for a in Action::ALL {
        let aid = a.id();
        if !entries.iter().any(|&(id, _)| id == aid) {
            entries.push((aid, a.title()));
        }
    }

    let groups = ["Tabs & Command bar", "Page & Find", "Spaces & Split", "Window & Tools"];
    let mut cards: Vec<El> = vec![];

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

            let mut keys_view = row().gap(4.0).center_y();
            if is_builtin_quit {
                keys_view = keys_view.child(crate::view::chord(l, "⌘Q"));
            } else if recording {
                // Keep existing chord visible (dimmed) while recording.
                for ch in &current {
                    keys_view = keys_view.child(crate::view::chord(l, &ch.glyphs()).opacity(0.45));
                }
                keys_view = keys_view.child(
                    row()
                        .h(24.0)
                        .px(8.0)
                        .center_y()
                        .radius(6.0)
                        .fill(l.space.alpha(if l.dark { 0.30 } else { 0.18 }))
                        .border(1.0, l.space.alpha(0.7))
                        .child(text(if narrow { "Press…" } else { "Press shortcut…" }).font(l.font(11.0, 600.0)).color(l.ink)),
                );
            } else if current.is_empty() {
                keys_view = keys_view.child(text("Unbound").font(l.small()).color(muted_fg(l)));
            } else {
                for ch in &current {
                    keys_view = keys_view.child(crate::view::chord(l, &ch.glyphs()));
                }
            }

            let has_conflict = s.settings.pending_conflict.as_ref().is_some_and(|c| c.target_id == id);
            let mut actions_row = row().gap(4.0).center_y();
            if is_builtin_quit {
                actions_row = actions_row.child(text("Built-in").font(l.font(11.0, 500.0)).color(muted_fg(l)));
            } else if recording {
                if !current.is_empty() && !has_conflict {
                    let unb_id = id_owned.clone();
                    actions_row = actions_row.child(small_chip_btn(
                        l,
                        format!("settings-key-unbind-{id}"),
                        "Clear",
                        format!("Clear shortcut for {title}"),
                        false,
                        move |s, tx| {
                            ensure_settings_active(s);
                            unbind_key(s, &unb_id);
                            tx.animated();
                        },
                    ));
                }
                if !has_conflict {
                    let rec_id = id_owned.clone();
                    actions_row = actions_row.child(small_chip_btn(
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
                }
            } else {
                let rec_id = id_owned.clone();
                actions_row = actions_row.child(small_chip_btn(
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
                    actions_row = actions_row.child(small_chip_btn(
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
                    .child(text(title.to_string()).font(l.body()).color(l.ink).truncate())
                    .child(text(id.to_string()).font(l.font(10.5, 450.0)).color(muted_fg(l)).truncate())
            } else {
                col().grow(1.0).min_w(0.0).child(text(title.to_string()).font(if compact { l.small() } else { l.body() }).color(l.ink).truncate())
            };

            let row_main = if narrow {
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(4.0)
                    .child(label_col)
                    .child(row().w_full().min_w(0.0).gap(6.0).center_y().child(keys_view).child(spacer()).child(actions_row))
            } else {
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(if compact { 6.0 } else { 10.0 })
                    .center_y()
                    .child(label_col)
                    .child(keys_view)
                    .child(actions_row)
            };

            let mut item_col = col()
                .key(format!("settings-key-row-{id}-{}", if narrow { "n" } else if compact { "c" } else { "w" }))
                .w_full()
                .min_w(0.0)
                .py(if compact { 5.0 } else { 6.0 })
                .gap(6.0)
                .radius(r)
                .fill(if recording { l.space.alpha(if l.dark { 0.16 } else { 0.10 }) } else { Color::TRANSPARENT })
                .hover_fill(if recording { l.space.alpha(if l.dark { 0.18 } else { 0.12 }) } else { l.wash(0.04) })
                .child(row_main);

            // Inline conflict prompt (with one-click Replace) or inline shortcut validation error.
            if let Some(conflict) = &s.settings.pending_conflict
                && conflict.target_id == id
            {
                item_col = item_col.child(
                    row()
                        .key(format!("settings-key-conflict-{id}"))
                        .w_full()
                        .min_w(0.0)
                        .px(8.0)
                        .py(6.0)
                        .gap(8.0)
                        .flex_wrap()
                        .center_y()
                        .radius(r)
                        .fill(err_bg(l))
                        .border(1.0, err_border(l))
                        .child(
                            text(format!("{} is already used by {}.", conflict.chord.glyphs(), conflict.other_title))
                                .font(l.small())
                                .color(err_fg(l))
                                .wrap()
                                .grow(1.0)
                                .min_w(0.0),
                        )
                        .child(small_chip_btn(l, format!("settings-key-replace-{id}"), "Replace", format!("Replace shortcut for {}", conflict.other_title), true, |s, tx| {
                            replace_conflict_chord(s);
                            tx.animated();
                        }))
                        .child(small_chip_btn(l, format!("settings-key-conflict-cancel-{id}"), "Cancel", "Cancel shortcut replacement".into(), false, |s, tx| {
                            s.settings.pending_conflict = None;
                            s.settings.feedback = None;
                            tx.animated();
                        })),
                );
            } else if let Some(msg) = field_has_err(s, &FeedbackField::Shortcut(id_owned)) {
                item_col = item_col.child(inline_err_text(l, msg));
            }

            if !rows.is_empty() {
                rows.push(el().w_full().h(1.0).fill(l.line));
            }
            rows.push(item_col);
        }
        if !rows.is_empty() {
            cards.push(group_card(s, l, Some(group_name), vec![col().w_full().min_w(0.0).gap(0.0).children(rows)]));
        }
    }

    if cards.is_empty() {
        return vec![];
    }

    let footer = row()
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .flex_wrap()
        .center_y()
        .child(text("Changes save automatically and apply right away.").font(l.small()).color(muted_fg(l)).wrap().grow(1.0).min_w(0.0))
        .child(action_button(l, r, "Open keys.toml", false, |s, tx| {
            s.open_keys();
            tx.animated();
        }));
    cards.push(footer);
    cards
}

// ---- Extensions & Mods section ------------------------------------------------------------------

fn extensions_cards(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool) -> Vec<El> {
    let mut out = vec![];
    let r = s.theme.radius.control;

    // 1. Extension tiles & opening behaviour
    let mut toolbar_rows = vec![];
    if matches_query(query, "sidebar extensions tiles buttons icons address bar toolbar pinned") {
        toolbar_rows.push(setting_row(
            s,
            l,
            "Show extension tiles in the sidebar",
            "Keep installed extensions as pinned tiles under the address bar.",
            toggle_switch(l, "settings-toggle-sidebar-ext", "Show extension tiles in the sidebar", s.config.sidebar.extensions, |s, tx| {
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
        out.push(group_card(s, l, Some("Sidebar & Opening"), toolbar_rows));
    }

    // 2. Luau mods
    if matches_query(query, "mods luau scripts commands enable disable extensions") {
        let mut mod_rows = vec![setting_row(
            s,
            l,
            "Enable Luau mods",
            "Load custom command-bar scripts from the mods/ folder in your config directory.",
            toggle_switch(l, "settings-toggle-mods", "Enable Luau mods", s.config.mods.enabled, |s, tx| {
                toggle_mods_enabled(s);
                tx.animated();
            }),
            false,
        )];
        if s.mod_commands.is_empty() {
            mod_rows.push(text("No mod commands loaded. Add .luau files in mods/ to register custom commands.").font(l.small()).color(muted_fg(l)).wrap());
        } else {
            let mut list = row().w_full().min_w(0.0).gap(6.0).flex_wrap();
            for m in &s.mod_commands {
                list = list.child(
                    row()
                        .h(24.0)
                        .px(9.0)
                        .center_y()
                        .radius(12.0)
                        .fill(l.wash(0.06))
                        .child(text(m.title.clone()).font(l.font(11.5, 500.0)).color(l.ink)),
                );
            }
            mod_rows.push(list);
        }
        out.push(group_card(s, l, Some("Luau mods"), mod_rows));
    }

    // 3. Chrome extensions
    if matches_query(query, "extensions chrome unpacked addon plugin chromium") {
        let mut ext_rows: Vec<El> = vec![];
        if s.extensions.is_empty() {
            ext_rows.push(
                text("No extensions loaded yet. Startup extensions listed in config.toml apply on next launch.")
                    .font(l.small())
                    .color(muted_fg(l))
                    .wrap(),
            );
        } else {
            for e in &s.extensions {
                let is_open = crate::extensions::existing_tab_in_space(s, &e.id).is_some();
                let id = e.id.clone();
                let mut r_el = row()
                    .key(format!("settings-ext-{}", e.id))
                    .w_full()
                    .min_w(0.0)
                    .h(38.0)
                    .px(10.0)
                    .gap(10.0)
                    .center_y()
                    .radius(r)
                    .fill(l.wash(0.04))
                    .child(crate::extensions::glyph(s, l, &e.id, &e.name, 18.0))
                    .child(text(e.name.clone()).font(l.strong()).color(l.ink).truncate().grow(1.0).min_w(0.0));
                if e.page.is_some() {
                    let pill = if is_open {
                        let c = if s.b.in_private() { crate::private::mark(l) } else { l.space };
                        let fg = if l.dark { c } else { crate::look::mix_oklab(c, l.ink, 0.50) };
                        row()
                            .h(22.0)
                            .px(8.0)
                            .gap(5.0)
                            .center_y()
                            .radius(11.0)
                            .fill(c.alpha(0.18))
                            .child(el().size(6.0, 6.0).radius(3.0).fill(fg))
                            .child(text("Tab open").font(l.font(11.0, 650.0)).color(fg))
                    } else {
                        row()
                            .h(22.0)
                            .px(6.0)
                            .center_y()
                            .child(text("Open").font(l.font(11.5, 500.0)).color(muted_fg(l)))
                    };
                    r_el = r_el
                        .role("button")
                        .label(format!("Open {}", e.name))
                        .hover_fill(l.wash(0.08))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                            crate::extensions::open(s, &id);
                            tx.animated();
                        })
                        .child(pill);
                } else {
                    r_el = r_el.child(text("Background").font(l.small()).color(muted_fg(l)));
                }
                ext_rows.push(r_el);
            }
            ext_rows.push(
                text("Startup extension list changes in config.toml apply on next launch.")
                    .font(l.small())
                    .color(muted_fg(l))
                    .wrap(),
            );
        }

        let links = row().w_full().min_w(0.0).gap(8.0).flex_wrap().child(action_button(l, r, "Manage extensions", false, |s, tx| {
            s.run(Action::Extensions, tx);
        }));
        ext_rows.push(links);
        out.push(group_card(s, l, Some("Chrome extensions"), ext_rows));
    }

    out
}

// ---- reusable primitives ------------------------------------------------------------------------

fn inline_err_text(l: &Look, msg: &str) -> El {
    text(msg.to_string()).font(l.font(11.5, 550.0)).color(err_fg(l)).wrap()
}

fn group_card(s: &State, l: &Look, heading: Option<&str>, children: Vec<El>) -> El {
    let pad = 15.0;
    let gap = 12.0;
    let key = heading
        .map(|h| format!("settings-card-{}", h.to_ascii_lowercase().replace(' ', "-")))
        .unwrap_or_else(|| "settings-card".to_string());
    let mut c = col()
        .key(key)
        .w_full()
        .min_w(0.0)
        .padding(pad)
        .gap(gap)
        .radius(s.theme.radius.control + 4.0)
        .fill(l.surface)
        .border(1.0, l.line);
    if let Some(h) = heading {
        c = c.child(text(h.to_uppercase()).font(l.label()).color(muted_fg(l)));
    }
    for ch in children {
        c = c.child(ch);
    }
    c
}

fn setting_row(s: &State, l: &Look, title: &str, desc: &str, control: El, stack: bool) -> El {
    let _ = s;
    let info = col()
        .min_w(0.0)
        .gap(2.0)
        .child(text(title.to_string()).font(l.strong()).color(l.ink).wrap())
        .child(text(desc.to_string()).font(l.small()).color(muted_fg(l)).wrap());
    if stack {
        col().w_full().min_w(0.0).gap(8.0).child(info.w_full()).child(control)
    } else {
        row().w_full().min_w(0.0).gap(16.0).center_y().child(info.grow(1.0).min_w(0.0)).child(control)
    }
}

fn toggle_switch(l: &Look, key: &'static str, label: &'static str, on: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let track = if on {
        if l.dark {
            l.space
        } else {
            let lab = l.space.to_oklab();
            let chroma = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
            if chroma < 0.04 {
                // Stone (neutral grey) blends toward accent so the "on" track is clearly distinct.
                mix_oklab(l.space, l.accent, 0.55)
            } else {
                mix_oklab(l.space, l.ink, 0.28)
            }
        }
    } else {
        l.wash(0.18)
    };
    let thumb_x = if on { 17.0 } else { 3.0 };
    el()
        .key(key)
        .role("switch")
        .checked(on)
        .focusable(true)
        .label(label.to_string())
        .size(38.0, 24.0)
        .radius(12.0)
        .fill(track)
        .cursor(Cursor::Pointer)
        .on_press(f)
        .child(
            el()
                .size(18.0, 18.0)
                .radius(9.0)
                .fill(Color::WHITE)
                .shadow(0.0, 2.0, Color::BLACK.alpha(0.22))
                .pin(Some(thumb_x), Some(3.0), None, None)
                .transition(Transition::none()),
        )
}

#[allow(clippy::too_many_arguments)]
fn icon_segmented(
    l: &Look,
    r: f32,
    key_prefix: &'static str,
    options: &[(&'static str, &'static str, &'static rune::Icon)],
    current: &str,
    disabled: bool,
    stretch: bool,
    show_labels: bool,
    on_pick: fn(&mut State, &'static str, &mut Tx),
) -> El {
    let mut bar = row().role("radiogroup").focus_group().padding(2.0).gap(2.0).radius(r).fill(l.wash(0.06));
    if stretch {
        bar = bar.w_full().min_w(0.0);
    }
    let vals: Vec<&'static str> = options.iter().map(|&(v, _, _)| v).collect();
    for (idx, &(val, label, glyph)) in options.iter().enumerate() {
        let on = current.eq_ignore_ascii_case(val) && !disabled;
        let fg = if on { l.ink } else { muted_fg(l) };
        let mut b = row()
            .key(format!("{key_prefix}-{val}"))
            .role("radio")
            .checked(on)
            .aria_disabled(disabled)
            .focusable(!disabled)
            .focus_selected(on)
            .label(label.to_string())
            .h(28.0)
            .px(if stretch { 6.0 } else if show_labels { 9.0 } else { 12.0 })
            .gap(5.0)
            .center()
            .radius((r - 2.0).max(3.0))
            .child(icon(glyph, if show_labels { 13.5 } else { 15.0 }).color(fg));
        if show_labels {
            b = b.child(text(label.to_string()).font(l.font(11.5, if on { 650.0 } else { 500.0 })).color(fg).truncate());
        }
        if stretch {
            b = b.grow(1.0).w(0.0).min_w(0.0);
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
            b = b.fill(if l.dark { l.ink.alpha(0.16) } else { l.page }).shade(l.shadow_tab);
        } else if !disabled {
            b = b.hover_fill(l.wash(0.06));
        }
        bar = bar.child(b);
    }
    if disabled { bar.opacity(0.55) } else { bar }
}

#[allow(clippy::too_many_arguments)]
fn glass_segmented(
    l: &Look,
    r: f32,
    key_prefix: &'static str,
    current: &str,
    disabled: bool,
    stretch: bool,
    show_labels: bool,
    on_pick: fn(&mut State, &'static str, &mut Tx),
) -> El {
    let mut bar = row().role("radiogroup").focus_group().padding(2.0).gap(2.0).radius(r).fill(l.wash(0.06));
    if stretch {
        bar = bar.w_full().min_w(0.0);
    }
    let vals: Vec<&'static str> = TRANSPARENCY.iter().map(|&(v, _)| v).collect();
    for (idx, &(val, _)) in TRANSPARENCY.iter().enumerate() {
        let on = current.eq_ignore_ascii_case(val);
        let stroke = if on && !disabled { l.ink } else { muted_fg(l) };
        let mut b = row()
            .key(format!("{key_prefix}-{val}"))
            .role("radio")
            .checked(on)
            .aria_disabled(disabled)
            .focusable(!disabled)
            .focus_selected(on)
            .label(cap_title(val))
            .h(28.0)
            .px(if stretch { 6.0 } else if show_labels { 8.0 } else { 11.0 })
            .gap(4.0)
            .center()
            .radius((r - 2.0).max(3.0))
            .child(icon(icons::for_glass(val), if show_labels { 13.5 } else { 15.0 }).color(stroke));
        if show_labels {
            b = b.child(text(cap_title(val)).font(l.font(11.0, if on { 650.0 } else { 500.0 })).color(stroke).truncate());
        }
        if stretch {
            b = b.grow(1.0).w(0.0).min_w(0.0);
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
            b = b.fill(if l.dark { l.ink.alpha(0.16) } else { l.page }).shade(l.shadow_tab);
        } else if !disabled {
            b = b.hover_fill(l.wash(0.06));
        }
        bar = bar.child(b);
    }
    if disabled { bar.opacity(0.55) } else { bar }
}

#[allow(clippy::too_many_arguments)]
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
    let mut bar = row().role("radiogroup").focus_group().padding(2.0).gap(2.0).radius(r).fill(l.wash(0.06));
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
            .px(if stretch { 6.0 } else { 10.0 })
            .center()
            .radius((r - 2.0).max(3.0))
            .child(text(label.clone()).font(l.font(12.0, if on { 650.0 } else { 500.0 })).color(if on { l.ink } else { muted_fg(l) }).truncate());
        if stretch {
            b = b.grow(1.0).w(0.0).min_w(0.0);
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
            b = b.fill(if l.dark { l.ink.alpha(0.16) } else { l.page }).shade(l.shadow_tab);
        } else if !disabled {
            b = b.hover_fill(l.wash(0.06));
        }
        bar = bar.child(b);
    }
    if disabled { bar.opacity(0.55) } else { bar }
}

fn action_button(l: &Look, r: f32, label: &str, primary: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let bg = if primary {
        if l.dark { l.space.alpha(0.30) } else { mix_oklab(l.surface, l.space, 0.25) }
    } else {
        l.wash(0.06)
    };
    let hover = if primary {
        if l.dark { l.space.alpha(0.42) } else { mix_oklab(l.surface, l.space, 0.36) }
    } else {
        l.wash(0.11)
    };
    let fg = if primary && !l.dark { mix_oklab(l.space, l.ink, 0.55) } else { l.ink };
    row()
        .role("button")
        .focusable(true)
        .label(label.to_string())
        .h(30.0)
        .px(12.0)
        .center()
        .radius(r)
        .fill(bg)
        .hover_fill(hover)
        .border(1.0, if primary { l.space.alpha(0.45) } else { l.line })
        .cursor(Cursor::Pointer)
        .on_press(f)
        .child(text(label.to_string()).font(l.font(12.0, if primary { 650.0 } else { 550.0 })).color(fg))
}

fn small_chip_btn(l: &Look, key: String, label: &str, aria_label: String, active: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row()
        .key(key)
        .role("button")
        .focusable(true)
        .label(aria_label)
        .h(24.0)
        .px(8.0)
        .center()
        .radius(5.0)
        .fill(if active { l.space.alpha(0.24) } else { Color::TRANSPARENT })
        .hover_fill(l.wash(0.09))
        .cursor(Cursor::Pointer)
        .on_press(f)
        .child(text(label.to_string()).font(l.font(11.0, if active { 650.0 } else { 500.0 })).color(if active { l.ink } else { muted_fg(l) }))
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
            ("pages.scheme", "dark".into()),
            ("private.look", "theme".into()),
            ("downloads.folder", downloads_str.clone()),
            ("downloads.sidebar", "false".into()),
            ("downloads.preview_pdfs", "false".into()),
            ("mods.enabled", "false".into()),
            ("ai.provider", "ollama".into()),
            ("ai.model", "llama3.2".into()),
            ("ai.endpoint", "http://127.0.0.1:11434".into()),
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
        assert_eq!(parsed.pages.scheme, "dark");
        assert_eq!(parsed.private.look, "theme");
        assert_eq!(parsed.downloads.folder, downloads_str);
        assert!(!parsed.downloads.sidebar);
        assert!(!parsed.downloads.preview_pdfs);
        assert!(!parsed.mods.enabled);
        assert_eq!(parsed.ai.provider, "ollama");
        assert_eq!(parsed.ai.model, "llama3.2");
        assert_eq!(parsed.ai.endpoint, "http://127.0.0.1:11434");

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
}
