//! The native Settings tab (`lointain://settings`), opened with `⌘,`, the sidebar gear button,
//! or "Settings" in the command bar. Lives as a real browser tab in Rune's page card (including
//! side-by-side or stacked split view) without creating a Chromium process.

pub mod agent;
mod extensions;
mod view;
pub use extensions::add_typed_site;
pub use view::view;

use std::time::Instant;

use lointain_core::{SpaceColor, SpaceId};
use lointain_core::commands::Action;
use lointain_core::config::{Config, TRANSPARENCY};
use lointain_core::config_edit::{
    SEARCH_PRESETS, TomlValue, save_config_key, save_config_keys, save_key_binding, validate_search_url,
};
use lointain_core::keys::{BINDINGS, Chord, Keymap};
use lointain_core::settings::SettingSection;
use lointain_core::settings_events::{DraftField, SettingChange};
use lointain_engine::Command;
use rune::{Color, Cursor, El, GridTrack, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, icon, row, spacer, text};

use crate::appearance::{self, Place, title as cap_title};
use crate::files;
use crate::icons;
use crate::look::{Edges, Look, color, mix_oklab};
use crate::mods::Mods;
use crate::state::State;

// ---- Sections, feedback & settings state --------------------------------------------------------

/// Sections in the Settings navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    General,
    Look,
    Search,
    Tabs,
    Spaces,
    Agent,
    Shortcuts,
    Extensions,
}

impl Section {
    /// Every section, in the order of the rail.
    pub const ALL: [Section; 8] = [
        Section::General,
        Section::Look,
        Section::Search,
        Section::Tabs,
        Section::Spaces,
        Section::Agent,
        Section::Shortcuts,
        Section::Extensions,
    ];

    /// The part of the settings table this page draws; `None` for the shortcuts, which have a file
    /// of their own.
    pub fn settings(self) -> Option<SettingSection> {
        Some(match self {
            Section::General => SettingSection::General,
            Section::Look => SettingSection::Look,
            Section::Search => SettingSection::Search,
            Section::Tabs => SettingSection::Tabs,
            Section::Spaces => SettingSection::Spaces,
            Section::Agent => SettingSection::Agent,
            Section::Shortcuts => return None,
            Section::Extensions => SettingSection::Extensions,
        })
    }

    pub fn id(self) -> &'static str {
        self.settings().map_or("shortcuts", SettingSection::id)
    }

    /// The section a Settings address names, by its id now or the one it had before.
    pub fn from_id(id: &str) -> Option<Section> {
        match id {
            "appearance" => Some(Section::Look),
            _ => Self::ALL.into_iter().find(|s| s.id() == id),
        }
    }

    pub fn title(self) -> &'static str {
        self.settings().map_or("Shortcuts", SettingSection::title)
    }

    /// The name where there is little room.
    fn short_title(self) -> &'static str {
        if self == Section::Spaces { "Spaces" } else { self.title() }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Section::General => "Downloads, history, bookmarks, updates, and feedback",
            Section::Look => "Space colour, light or dark, transparency, and the sidebar",
            Section::Search => "The engine the command bar searches with, and its suggestions",
            Section::Tabs => "What comes back at the start, sleeping tabs, and the shelf",
            Section::Spaces => "Reset a Space’s logins, and choose what a new profile starts with",
            Section::Agent => "Hand a task to your own agent from the command bar",
            Section::Shortcuts => "Choose Edit and press any key combination to rebind",
            Section::Extensions => "Install, turn on and off, site access, the dock, popups, and Luau mods",
        }
    }

    pub fn icon(self) -> &'static rune::Icon {
        match self {
            Section::General => &icons::SETTINGS,
            Section::Look => &icons::PALETTE,
            Section::Search => &icons::SEARCH,
            Section::Tabs => &icons::STACK,
            Section::Spaces => &icons::SPACE,
            Section::Agent => &icons::SPARK,
            Section::Shortcuts => &icons::KEYBOARD,
            Section::Extensions => &icons::PUZZLE,
        }
    }

    /// Whether bookmarks are imported on this page.
    pub fn holds_import(self) -> bool {
        self == Section::General
    }

    /// `query` without the words that name this section: what is left is looked for in its cards.
    fn query_within(self, query: &str) -> String {
        let title = self.title().to_ascii_lowercase();
        let named = |w: &str| w == "settings" || w == self.id() || title.split_whitespace().any(|t| t == w);
        query.split_whitespace().filter(|w| !named(w)).collect::<Vec<_>>().join(" ")
    }

    fn step(self, delta: isize) -> Self {
        let all = Self::ALL;
        let idx = all.iter().position(|&s| s == self).unwrap_or(0) as isize;
        all[(idx + delta).rem_euclid(all.len() as isize) as usize]
    }
}

/// Which control an inline feedback message belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedbackField {
    Global,
    SearchName,
    SearchUrl,
    SearchSuggest,
    NewSpace,
    Downloads,
    AiEndpoint,
    Shortcut(String),
}

impl FeedbackField {
    /// The key of the box it is typed in.
    fn key(&self) -> Option<&'static str> {
        Some(match self {
            FeedbackField::SearchName => "settings-search-name",
            FeedbackField::SearchUrl => "settings-search-url",
            FeedbackField::SearchSuggest => "settings-search-suggest-url",
            FeedbackField::Downloads => "settings-downloads-folder",
            _ => return None,
        })
    }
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
    /// The picker under the Space colour swatches.
    pub picker: crate::appearance::PickerState,
    /// Draft buffers for free-text config fields, saved on Return or when they are left.
    pub search_name: TextEdit,
    pub search_url: TextEdit,
    pub search_suggest: TextEdit,
    pub downloads_folder: TextEdit,
    pub new_space_name: TextEdit,
    pub ai_model: TextEdit,
    pub ai_endpoint: TextEdit,
    /// Inline validation / status feedback shown inside Settings.
    pub feedback: Option<Feedback>,
    /// What is wrong with the text in a field. It stays with that text, whatever else is saved.
    pub errors: Vec<(FeedbackField, String)>,
    /// Since when the agent's card is on screen, and whether it was looked at since.
    agent_shown: Option<(f64, bool)>,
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
            section: Section::General,
            search: TextEdit::new(""),
            colour_space: None,
            picker: Default::default(),
            search_name: TextEdit::new(""),
            search_url: TextEdit::new(""),
            search_suggest: TextEdit::new(""),
            downloads_folder: TextEdit::new(""),
            new_space_name: TextEdit::new(""),
            ai_model: TextEdit::new(""),
            ai_endpoint: TextEdit::new(""),
            feedback: None,
            errors: vec![],
            agent_shown: None,
            recording_key: None,
            pending_conflict: None,
            reset_armed: false,
            hovered_engine: None,
        }
    }
}

impl SettingsState {
    fn clear_error(&mut self, field: &FeedbackField) {
        self.errors.retain(|(f, _)| f != field);
    }

    /// Syncs draft text fields from the live `Config`.
    pub fn sync_from(&mut self, cfg: &Config) {
        self.errors.clear();
        self.search_name = TextEdit::new(&cfg.search.name);
        self.search_url = TextEdit::new(&cfg.search.url);
        self.search_suggest = TextEdit::new(match &cfg.search.suggest {
            lointain_core::config::Suggest::Url(u) => u.as_str(),
            _ => "",
        });
        self.downloads_folder = TextEdit::new(&cfg.downloads.folder);
        self.ai_model = TextEdit::new(&cfg.ai.model);
        self.ai_endpoint = TextEdit::new(&cfg.ai.endpoint);
    }

    /// Updates one draft text field only if the user has not edited it locally, so a change from
    /// the command bar or a `config.toml` reload never wipes in-progress text and never clones `Config`.
    pub fn sync_draft_field(&mut self, field: DraftField, old: &str, new: &str) {
        let draft = match field {
            DraftField::SearchName => &mut self.search_name,
            DraftField::SearchUrl => &mut self.search_url,
            DraftField::SearchSuggest => &mut self.search_suggest,
            DraftField::DownloadsFolder => &mut self.downloads_folder,
            DraftField::AiModel => &mut self.ai_model,
            DraftField::AiEndpoint => &mut self.ai_endpoint,
        };
        if draft.text == old {
            *draft = TextEdit::new(new);
        }
    }
}

// ---- state transitions --------------------------------------------------------------------------

impl State {
    /// Opens or focuses the Settings tab (`lointain://settings`) in the current space; if it is
    /// already the active tab, closes it cleanly.
    pub fn open_settings(&mut self) {
        self.close_appearance_picker();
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
        self.close_appearance_picker();
        self.settings.colour_space = None;
        self.settings.section = section;
        if !section.holds_import() {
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
                self.sync_settings_drafts();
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

/// What a search finds the Space colour part by.
const SPACE_COLOUR_WORDS: &str = "space colour color tint swatch palette hex grey gray blue appearance";

/// Whether the Space colour part of Settings is on screen, by its page or by a search.
pub(crate) fn space_colour_shows(s: &State) -> bool {
    let query = s.settings.search.text.trim().to_ascii_lowercase();
    s.settings_active() && if query.is_empty() { s.settings.section == Section::Look } else { view::matches_query(Some(&Section::Look.query_within(&query)), SPACE_COLOUR_WORDS) }
}

pub(crate) fn target_space_id(s: &State) -> SpaceId {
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
    s.close_appearance_picker();
    s.settings.section = sec;
    if !sec.holds_import() {
        crate::bookmark_import::close(s);
    }
    s.settings.search = TextEdit::new("");
    s.settings.recording_key = None;
    s.settings.pending_conflict = None;
    s.settings.reset_armed = false;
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

/// Says under `field` why what is in it was not saved.
fn refuse(s: &mut State, field: FeedbackField, why: impl Into<String>) {
    s.settings.clear_error(&field);
    s.settings.errors.push((field, why.into()));
}

/// The fields that save by themselves.
const SAVED_FIELDS: [FeedbackField; 4] =
    [FeedbackField::SearchName, FeedbackField::SearchUrl, FeedbackField::SearchSuggest, FeedbackField::Downloads];

/// Saves what is in `field` when it is not what is saved already. A value that can't be used stays
/// in the field with the reason under it, and the saved one stays in use.
pub fn save_field(s: &mut State, field: &FeedbackField) {
    let mut saved = SettingsState::default();
    saved.sync_from(s.config());
    let same = |a: &TextEdit, b: &TextEdit| a.text.trim() == b.text;
    match field {
        FeedbackField::SearchName | FeedbackField::SearchUrl
            if !same(&s.settings.search_name, &saved.search_name) || !same(&s.settings.search_url, &saved.search_url) =>
        {
            apply_search_engine(s)
        }
        FeedbackField::SearchSuggest if !same(&s.settings.search_suggest, &saved.search_suggest) => apply_custom_search_suggest(s),
        FeedbackField::Downloads if !same(&s.settings.downloads_folder, &saved.downloads_folder) => apply_downloads_folder(s),
        // Nothing new: the reason goes, and so do spaces typed around the saved value.
        _ => {
            revert_field(s, field);
        }
    }
}

/// A refused value goes with the Settings tab it was typed in: this says so, once it is closed.
pub(crate) fn poll(s: &mut State) -> bool {
    if s.settings.errors.is_empty() || s.b.tabs.keys().any(|&id| s.is_settings_tab(id)) {
        return false;
    }
    let why = s.settings.errors.swap_remove(0).1;
    s.sync_settings_drafts();
    s.warn(&format!("Not saved. {why}"));
    true
}

/// Quitting is leaving a field too.
pub fn save_fields(s: &mut State) {
    if s.settings_active() {
        for f in &SAVED_FIELDS {
            save_field(s, f);
        }
    }
}

/// Puts what is saved back in `field`. Returns whether that changed anything.
fn revert_field(s: &mut State, field: &FeedbackField) -> bool {
    let mut saved = SettingsState::default();
    saved.sync_from(s.config());
    let st = &mut s.settings;
    let (draft, was) = match field {
        FeedbackField::SearchName => (&mut st.search_name, saved.search_name),
        FeedbackField::SearchUrl => (&mut st.search_url, saved.search_url),
        FeedbackField::SearchSuggest => (&mut st.search_suggest, saved.search_suggest),
        FeedbackField::Downloads => (&mut st.downloads_folder, saved.downloads_folder),
        _ => return false,
    };
    let changed = draft.text != was.text;
    if changed {
        *draft = was;
    }
    st.clear_error(field);
    changed
}

fn persist_config(s: &mut State, table: Option<&str>, key: &str, value: &TomlValue, ok_msg: &str) {
    let path = s.dir.join("config.toml");
    // Only write when `s.dir` is a real directory (demo state uses `/nonexistent`).
    if s.dir.as_os_str() == "/nonexistent" {
        set_feedback(s, FeedbackField::Global, ok_msg, false);
        return;
    }
    match save_config_key(&path, table, key, value) {
        Ok(_) => {
            s.mark_config_saved();
            set_feedback(s, FeedbackField::Global, ok_msg, false);
        }
        Err(reason) => {
            s.mark_config_save_failed();
            set_feedback(s, FeedbackField::Global, format!("Applied live, but couldn't save config.toml ({reason})"), true);
        }
    }
}

fn persist_config_batch(s: &mut State, edits: &[(Option<&str>, &str, TomlValue)], ok_msg: &str) {
    let path = s.dir.join("config.toml");
    if s.dir.as_os_str() == "/nonexistent" {
        set_feedback(s, FeedbackField::Global, ok_msg, false);
        return;
    }
    match save_config_keys(&path, edits) {
        Ok(_) => {
            s.mark_config_saved();
            set_feedback(s, FeedbackField::Global, ok_msg, false);
        }
        Err(reason) => {
            s.mark_config_save_failed();
            set_feedback(s, FeedbackField::Global, format!("Applied live, but couldn't save config.toml ({reason})"), true);
        }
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

// ---- Appearance & search setters ----------------------------------------------------------------

pub fn set_transparency(s: &mut State, level: &str) {
    let val = TomlValue::Str(level.into());
    if s.apply_setting(SettingChange::Set { key: "transparency", value: val.clone() }).is_err() {
        return;
    }
    persist_config(s, None, "transparency", &val, &format!("Transparency: {}", cap_title(level)));
}

pub fn set_page_scheme(s: &mut State, scheme: &str) {
    let val = TomlValue::Str(scheme.into());
    if s.apply_setting(SettingChange::Set { key: "pages.scheme", value: val.clone() }).is_err() {
        return;
    }
    persist_config(s, Some("pages"), "scheme", &val, &format!("Light or dark: {}", cap_title(scheme)));
}

pub fn set_space_colour_for(s: &mut State, space_id: SpaceId, c: SpaceColor, label: &str) {
    if s.b.set_color(space_id, c).is_ok() {
        s.dirty = true;
        let sp_name = s.b.space(space_id).map(|sp| sp.name.as_str()).unwrap_or("Space");
        set_feedback(s, FeedbackField::Global, format!("{sp_name} colour: {label}"), false);
    }
}

pub fn select_search_preset(s: &mut State, name: &str, url: &str) {
    let edits = [
        (Some("search"), "name", TomlValue::Str(name.into())),
        (Some("search"), "url", TomlValue::Str(url.into())),
    ];
    if s.apply_setting(SettingChange::SetBatch(vec![
        ("search.name", TomlValue::Str(name.into())),
        ("search.url", TomlValue::Str(url.into())),
    ]))
    .is_err()
    {
        return;
    }
    s.settings.search_name = TextEdit::new(name);
    s.settings.search_url = TextEdit::new(url);
    s.settings.clear_error(&FeedbackField::SearchName);
    s.settings.clear_error(&FeedbackField::SearchUrl);
    persist_config_batch(s, &edits, &format!("Search engine: {name}"));
}


/// The engine's name and its address are saved together, or neither is: a name never stands over
/// another engine's address because the new one was refused.
fn apply_search_engine(s: &mut State) {
    let name = s.settings.search_name.text.trim().to_string();
    let url = s.settings.search_url.text.trim().to_string();
    s.settings.clear_error(&FeedbackField::SearchName);
    s.settings.clear_error(&FeedbackField::SearchUrl);
    if name.is_empty() {
        refuse(s, FeedbackField::SearchName, "Search engine name cannot be empty.");
    }
    if let Err(err) = validate_search_url(&url) {
        refuse(s, FeedbackField::SearchUrl, err);
    }
    if s.settings.errors.iter().any(|(f, _)| matches!(f, FeedbackField::SearchName | FeedbackField::SearchUrl)) {
        return;
    }
    if s.apply_setting(SettingChange::SetBatch(vec![
        ("search.name", TomlValue::Str(name.clone())),
        ("search.url", TomlValue::Str(url.clone())),
    ]))
    .is_err()
    {
        return;
    }
    s.settings.search_name = TextEdit::new(&name);
    s.settings.search_url = TextEdit::new(&url);
    persist_config_batch(
        s,
        &[(Some("search"), "name", TomlValue::Str(name.clone())), (Some("search"), "url", TomlValue::Str(url))],
        &format!("Search engine: {name}"),
    );
}

pub fn set_search_suggest_mode(s: &mut State, mode: &str) {
    s.settings.clear_error(&FeedbackField::SearchSuggest);
    match mode {
        "auto" => {
            let _ = s.apply_setting(SettingChange::Set { key: "search.suggest", value: TomlValue::Bool(true) });
            s.settings.search_suggest = TextEdit::new("");
            persist_config(s, Some("search"), "suggest", &TomlValue::Bool(true), "Search suggestions: Auto");
        }
        "off" => {
            let _ = s.apply_setting(SettingChange::Set { key: "search.suggest", value: TomlValue::Bool(false) });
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
        refuse(s, FeedbackField::SearchSuggest, err.replace("Search URL", "Suggestions URL"));
        return;
    }
    s.settings.clear_error(&FeedbackField::SearchSuggest);
    let _ = s.apply_setting(SettingChange::Set { key: "search.suggest", value: TomlValue::Str(raw.clone()) });
    s.settings.search_suggest = TextEdit::new(&raw);
    persist_config(s, Some("search"), "suggest", &TomlValue::Str(raw), "Custom search suggest URL saved");
}

// ---- Sidebar, AI, session & downloads setters ---------------------------------------------

pub fn set_sidebar_side(s: &mut State, side: &str) {
    let canon = if side.eq_ignore_ascii_case("right") { "right" } else { "left" };
    let val = TomlValue::Str(canon.into());
    let _ = s.apply_setting(SettingChange::Set { key: "sidebar.side", value: val.clone() });
    let label = if canon == "right" { "Right" } else { "Left" };
    persist_config(s, Some("sidebar"), "side", &val, &format!("Sidebar side: {label}"));
}

pub fn set_ai_provider(s: &mut State, provider: &str) {
    let canon = if provider.eq_ignore_ascii_case("none") { "" } else { provider };
    let val = TomlValue::Str(canon.into());
    let _ = s.apply_setting(SettingChange::Set { key: "ai.provider", value: val.clone() });
    let label = match canon {
        "openrouter" => "OpenRouter",
        "chatgpt" => "ChatGPT",
        "ollama" => "Ollama",
        _ => "None",
    };
    persist_config(s, Some("ai"), "provider", &val, &format!("AI provider: {label}"));
}

pub fn apply_ai_details(s: &mut State) {
    let model = s.settings.ai_model.text.trim().to_string();
    let endpoint = s.settings.ai_endpoint.text.trim().to_string();
    if let Err(err) = lointain_core::settings::parse_assignment("ai.endpoint", &endpoint) {
        set_feedback(s, FeedbackField::AiEndpoint, err, true);
        return;
    }
    let _ = s.apply_setting(SettingChange::SetBatch(vec![
        ("ai.model", TomlValue::Str(model.clone())),
        ("ai.endpoint", TomlValue::Str(endpoint.clone())),
    ]));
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
    let on = !s.config().restore_session;
    let _ = s.apply_setting(SettingChange::Set { key: "restore_session", value: TomlValue::Bool(on) });
    persist_config(s, None, "restore_session", &TomlValue::Bool(on), if on { "Session restore enabled" } else { "Session restore disabled" });
}

/// "Sleep tabs after": the minutes a tab stays out of view before it sleeps (0 = never). It
/// takes effect at once: the sleep rules read the config each time and judge every tab afresh.
pub fn set_sleep_after(s: &mut State, minutes: u32) {
    let _ = s.apply_setting(SettingChange::Set { key: "tabs.sleep_after", value: TomlValue::Int(minutes) });
    let label = lointain_core::settings::minutes_label(minutes);
    persist_config(s, Some("tabs"), "sleep_after", &TomlValue::Int(minutes), &format!("Sleep tabs after: {label}"));
}

/// "Tabs kept awake": maximum viewed, non-kept tabs kept awake at once (0 = no limit).
pub fn set_max_awake(s: &mut State, count: u32) {
    if s.apply_setting(SettingChange::Set { key: "tabs.max_awake", value: TomlValue::Int(count) }).is_err() {
        return;
    }
    let label = lointain_core::settings::max_awake_label(count);
    persist_config(s, Some("tabs"), "max_awake", &TomlValue::Int(count), &format!("Tabs kept awake: {label}"));
}

/// "Delete shelved items after": whole days (0 = never). It counts from the shelf's next look
/// (`shelf.rs`), never while it is being changed.
pub fn set_keep_days(s: &mut State, days: u32) {
    let _ = s.apply_setting(SettingChange::Set { key: "shelf.keep_days", value: TomlValue::Int(days) });
    let label = lointain_core::settings::days_label(days, "Never");
    persist_config(s, Some("shelf"), "keep_days", &TomlValue::Int(days), &format!("Delete shelved items after: {label}"));
}

/// The "Delete shelved items after" choices as the segmented control keys them, matching
/// `KEEP_DAYS_CHOICES`.
const KEEP_DAYS_KEYS: [&str; 5] = ["0", "7", "30", "90", "365"];

/// "Keep history for": whole days (0 = forever). It counts from the next start, or a day later
/// (`history_expiry.rs`), never at once.
pub fn set_keep_history(s: &mut State, days: u32) {
    let _ = s.apply_setting(SettingChange::Set { key: "history.keep_days", value: TomlValue::Int(days) });
    let label = lointain_core::settings::days_label(days, "Forever");
    persist_config(s, Some("history"), "keep_days", &TomlValue::Int(days), &format!("Keep history for: {label}"));
}

/// The "Keep history for" choices as the segmented control keys them, matching
/// `KEEP_HISTORY_CHOICES`.
const KEEP_HISTORY_KEYS: [&str; 5] = ["30", "90", "180", "365", "0"];

/// The "Sleep tabs after" choices as the segmented control keys them: the minutes, as text.
/// The same choices, in the same order, as `SLEEP_AFTER_CHOICES` (a test holds them together).
const SLEEP_AFTER_KEYS: [&str; 6] = ["0", "30", "60", "120", "240", "720"];

/// The "Keep awake tabs" choices as the segmented control keys them, matching `MAX_AWAKE_CHOICES`.
const MAX_AWAKE_KEYS: [&str; 5] = ["0", "3", "5", "8", "12"];

pub fn toggle_ask_agent(s: &mut State) {
    let on = !s.config().agents.ask;
    let _ = s.apply_setting(SettingChange::Set { key: "agents.ask", value: TomlValue::Bool(on) });
    persist_config(s, Some("agents"), "ask", &TomlValue::Bool(on), if on { "Ask your agent is on" } else { "Ask your agent is off" });
}

/// Which agent tasks go to, from now on; one at work goes on. What is known of the one before says
/// nothing of this one, so it is looked at afresh where that shows.
pub fn set_agent_program(s: &mut State, program: &str) {
    if s.apply_setting(SettingChange::ChooseAgentProgram(program.to_string())).is_err() {
        return;
    }
    let chosen = s.config().agents.program.clone();
    let label = lointain_core::settings::display_value(s.config(), lointain_core::settings::find("agents.program").expect("a setting"));
    persist_config(s, Some("agents"), "program", &TomlValue::Str(chosen), &format!("Your agent: {label}"));
}

pub fn toggle_icon_labels(s: &mut State) {
    let on = !s.config().icon_labels;
    let _ = s.apply_setting(SettingChange::Set { key: "icon_labels", value: TomlValue::Bool(on) });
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
    if s.config().spaces.iter().any(|sp| sp.eq_ignore_ascii_case(&name)) {
        set_feedback(s, FeedbackField::NewSpace, format!("Space \"{name}\" is already listed"), true);
        return;
    }
    let mut list = s.config().spaces.clone();
    list.push(name.clone());
    let _ = s.apply_setting(SettingChange::Set { key: "spaces", value: TomlValue::StrArray(list.clone()) });
    s.settings.new_space_name = TextEdit::new("");
    persist_config(s, None, "spaces", &TomlValue::StrArray(list), &format!("Added startup space \"{name}\""));
}

pub fn remove_default_space(s: &mut State, idx: usize) {
    if s.config().spaces.len() <= 1 || idx >= s.config().spaces.len() {
        set_feedback(s, FeedbackField::NewSpace, "Keep at least one default space", true);
        return;
    }
    let mut list = s.config().spaces.clone();
    let removed = list.remove(idx);
    let _ = s.apply_setting(SettingChange::Set { key: "spaces", value: TomlValue::StrArray(list.clone()) });
    persist_config(s, None, "spaces", &TomlValue::StrArray(list), &format!("Removed startup space \"{removed}\""));
}

pub fn toggle_sidebar_visible(s: &mut State) {
    let on = !s.config().sidebar.visible;
    let _ = s.apply_setting(SettingChange::Set { key: "sidebar.visible", value: TomlValue::Bool(on) });
    persist_config(s, Some("sidebar"), "visible", &TomlValue::Bool(on), if on { "Sidebar shown on launch" } else { "Sidebar hidden on launch" });
}

pub fn toggle_swipe_spaces(s: &mut State) {
    let on = !s.config().sidebar.swipe_spaces;
    let _ = s.apply_setting(SettingChange::Set { key: "sidebar.swipe_spaces", value: TomlValue::Bool(on) });
    persist_config(s, Some("sidebar"), "swipe_spaces", &TomlValue::Bool(on), if on { "Swipe between spaces on" } else { "Swipe between spaces off" });
}

pub fn toggle_sidebar_extensions(s: &mut State) {
    let on = !s.config().sidebar.extensions;
    let _ = s.apply_setting(SettingChange::Set { key: "sidebar.extensions", value: TomlValue::Bool(on) });
    persist_config(s, Some("sidebar"), "extensions", &TomlValue::Bool(on), if on { "Extension dock shown in sidebar" } else { "Extension dock hidden in sidebar" });
}

pub fn set_sidebar_extension_open(s: &mut State, mode: &str) {
    let val = TomlValue::Str(mode.into());
    if s.apply_setting(SettingChange::Set { key: "sidebar.extension_open", value: val.clone() }).is_err() {
        return;
    }
    let label = if mode.eq_ignore_ascii_case("popover") { "Popup over page" } else { "Full tab" };
    persist_config(s, Some("sidebar"), "extension_open", &val, &format!("Open extensions in: {label}"));
}

pub fn set_sidebar_popup(s: &mut State, side: &str) {
    let val = TomlValue::Str(side.into());
    if s.apply_setting(SettingChange::Set { key: "sidebar.popup", value: val.clone() }).is_err() {
        return;
    }
    let label = if side.eq_ignore_ascii_case("left") { "Top left" } else { "Top right" };
    persist_config(s, Some("sidebar"), "popup", &val, &format!("Extension popup corner: {label}"));
}

pub fn apply_downloads_folder(s: &mut State) {
    let folder = s.settings.downloads_folder.text.trim().to_string();
    if folder.is_empty() {
        refuse(s, FeedbackField::Downloads, "Download folder cannot be empty.");
        return;
    }
    if folder.starts_with('~') && folder != "~" && !folder.starts_with("~/") {
        refuse(s, FeedbackField::Downloads, "Use ~/ for your home folder, such as ~/Downloads.");
        return;
    }
    if s.dir.as_os_str() != "/nonexistent"
        && let Err(why) = files::check_folder(&s.dir, &folder)
    {
        refuse(s, FeedbackField::Downloads, why);
        return;
    }
    s.settings.clear_error(&FeedbackField::Downloads);
    let _ = s.apply_setting(SettingChange::Set { key: "downloads.folder", value: TomlValue::Str(folder.clone()) });
    s.settings.downloads_folder = TextEdit::new(&folder);
    persist_config(s, Some("downloads"), "folder", &TomlValue::Str(folder), "Download folder saved");
}

pub fn toggle_downloads_sidebar(s: &mut State) {
    let on = !s.config().downloads.sidebar;
    let _ = s.apply_setting(SettingChange::Set { key: "downloads.sidebar", value: TomlValue::Bool(on) });
    persist_config(s, Some("downloads"), "sidebar", &TomlValue::Bool(on), if on { "Downloads shown in sidebar" } else { "Downloads hidden in sidebar" });
}

pub fn toggle_preview_pdfs(s: &mut State) {
    let on = !s.config().downloads.preview_pdfs;
    let _ = s.apply_setting(SettingChange::Set { key: "downloads.preview_pdfs", value: TomlValue::Bool(on) });
    persist_config(
        s,
        Some("downloads"),
        "preview_pdfs",
        &TomlValue::Bool(on),
        if on { "Saved PDFs preview in Lointain" } else { "Saved PDFs open in your system app" },
    );
}

pub fn toggle_mods_enabled(s: &mut State) {
    let on = !s.config().mods.enabled;
    let _ = s.apply_setting(SettingChange::Set { key: "mods.enabled", value: TomlValue::Bool(on) });
    persist_config(s, Some("mods"), "enabled", &TomlValue::Bool(on), if on { "Luau mods enabled" } else { "Luau mods disabled" });
}

// ---- Shortcuts & resetting defaults -------------------------------------------------------------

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
    let (_, edits) = lointain_core::settings::reset_to_defaults(s.config());
    let _ = s.apply_setting(SettingChange::ResetToDefaults);
    s.sync_settings_drafts();
    s.settings.reset_armed = false;
    persist_config_batch(s, &edits, "Settings reset to defaults");
}

// ---- command bar settings parity ----------------------------------------------------------------

/// Applies and persists a `Config` parameter edited from the command bar through the single
/// `SettingChange -> apply_setting()` path, showing a confirmation or error toast.
pub fn apply_config_from_bar(s: &mut State, key: &str, raw: &str) -> Result<String, String> {
    let (spec, tv) = lointain_core::settings::parse_assignment(key, raw)?;
    // If changing downloads.folder on a real config dir, check the folder exists just like Settings UI.
    if spec.key == "downloads.folder"
        && let TomlValue::Str(ref folder) = tv
        && s.dir.as_os_str() != "/nonexistent"
        && let Err(why) = files::check_folder(&s.dir, folder)
    {
        s.warn(why);
        return Err(why.into());
    }
    let change = if spec.key == "agents.program"
        && let TomlValue::Str(ref program) = tv
    {
        SettingChange::ChooseAgentProgram(program.clone())
    } else {
        SettingChange::Set { key: spec.key, value: tv.clone() }
    };
    s.apply_setting(change)?;

    let disp = lointain_core::settings::display_value(s.config(), spec);
    let ok_msg = if spec.key == "extensions" {
        format!("{}: {disp} (applies on next launch)", spec.title)
    } else {
        format!("{}: {disp}", spec.title)
    };
    if s.dir.as_os_str() != "/nonexistent" {
        let path = s.dir.join("config.toml");
        match save_config_key(&path, spec.table, spec.field, &tv) {
            Ok(_) => s.mark_config_saved(),
            Err(reason) => {
                s.mark_config_save_failed();
                let err = format!("Applied live, but couldn't save config.toml ({reason})");
                s.warn(&err);
                return Err(err);
            }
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
        let updated = lointain_core::config_edit::reset_key_bindings(&src);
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

// ---- Settings rows in the command bar -----------------------------------------------------------

const SETTING_SET_PREFIX: &str = "setting:set:";
const SETTING_TOGGLE_PREFIX: &str = "setting:toggle:";
const SETTING_OPEN_PREFIX: &str = "setting:open:";
const SETTING_ERR_PREFIX: &str = "setting:err:";
const SETTING_PAGE_PREFIX: &str = "setting:page:";

/// Dynamic setting rows injected into the unscoped command bar:
/// - Inline `set <key> <value>` shorthand (e.g. `set pages.scheme dark`)
/// - Explicit `setting …` / `config …` queries or multi-word matches on a setting title/key
/// Everyday single-word queries (`"green"`, `"rust"`, `"medium"`, `"dark"`) return nothing so web
/// searches stay completely untouched.
pub fn bar_commands(s: &State) -> Vec<lointain_core::commands::ModCommand> {
    use lointain_core::commands::ModCommand;
    use lointain_core::settings::{SettingKind, display_value, find, offered, parse_value, value_of};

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
            && let Some(spec) = find(key_tok).filter(|spec| spec.section.offered())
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
        // One word finds no setting, but for the agents' own names: whoever wants Codex types that.
        // It opens the choice and never makes it, so Return still searches for the word.
        if ["agent", "codex", "claude"].contains(&&*ql)
            && let Some(spec) = find("agents.program")
        {
            out.push(ModCommand { id: format!("{SETTING_OPEN_PREFIX}{}", spec.key), title: format!("{}: {}", spec.title, display_value(s.config(), spec)), keywords: format!("agent codex claude {q}") });
        }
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

    // "settings agent" goes to that page of Settings, before the settings on it.
    if explicit_prefix {
        let old = Section::from_id(filter);
        let named = |sec: &Section| {
            let title = sec.title().to_ascii_lowercase();
            filter.split_whitespace().all(|w| title.split_whitespace().any(|t| t.starts_with(w) && (t != "and" || w == "and")))
        };
        for sec in Section::ALL.into_iter().filter(|sec| old == Some(*sec) || named(sec)) {
            out.push(ModCommand {
                id: format!("{SETTING_PAGE_PREFIX}{}", sec.id()),
                title: format!("Open Settings: {}", sec.title()),
                keywords: format!("setting settings config {q}"),
            });
        }
    }

    static HAYSTACKS: std::sync::OnceLock<(String, Vec<String>)> = std::sync::OnceLock::new();
    let (all_haystacks, haystacks) = HAYSTACKS.get_or_init(|| {
        let each: Vec<String> = offered()
            .map(|spec| format!("{} {} {}", spec.title, spec.key, spec.keywords).to_ascii_lowercase())
            .collect();
        let all = each.join("\n");
        (all, each)
    });
    // Quick exact reject: every filter word must appear somewhere in the combined settings table.
    if !filter.split_whitespace().all(|w| all_haystacks.contains(w)) {
        return out;
    }
    for (spec, haystack) in offered().zip(haystacks.iter()) {
        let matches = filter.split_whitespace().all(|w| haystack.contains(w));
        if !matches {
            continue;
        }
        let cur = display_value(s.config(), spec);
        match spec.kind {
            // Only offer immediate one-press toggles when the user explicitly prefixed with
            // `setting` / `config`; free-text phrases like "show sidebar" open the edit view safely.
            SettingKind::Bool if explicit_prefix => {
                let on = matches!(value_of(s.config(), spec), TomlValue::Bool(true));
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

/// Runs a `setting:page:` / `setting:set:` / `setting:toggle:` / `setting:err:` command from the bar.
pub fn run_bar_command(s: &mut State, id: &str) -> bool {
    if let Some(rest) = id.strip_prefix(SETTING_SET_PREFIX) {
        if let Some((key, raw)) = rest.split_once('=') {
            let _ = apply_config_from_bar(s, key, raw);
        }
        return true;
    }
    if let Some(sec) = id.strip_prefix(SETTING_PAGE_PREFIX).and_then(Section::from_id) {
        s.open_settings_section(sec);
        return true;
    }
    if let Some(key) = id.strip_prefix(SETTING_TOGGLE_PREFIX) {
        if let Some(spec) = lointain_core::settings::find(key) {
            let on = matches!(lointain_core::settings::value_of(s.config(), spec), TomlValue::Bool(true));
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

// ---- Keys & field errors ------------------------------------------------------------------------

/// Handles keyboard events while the Settings tab is active or a shortcut row is armed for
/// recording (returns true if consumed).
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.settings_active() && s.settings.recording_key.is_none() {
        return false;
    }
    if s.ext_manager.recording_shortcut.is_some() && extensions::record_key(s, ev, tx) {
        return true;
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
        if s.settings.section.holds_import() && crate::bookmark_import::on_key(s, ev, tx) {
            return true;
        }
        if s.settings.picker.open && space_colour_shows(s) {
            Place::Settings.cancel(s, tx);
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

fn field_has_err<'a>(s: &'a State, field: &FeedbackField) -> Option<&'a str> {
    if let Some((_, why)) = s.settings.errors.iter().find(|(f, _)| f == field) {
        return Some(why);
    }
    s.settings.feedback.as_ref().filter(|f| f.is_err && &f.field == field).map(|f| f.msg.as_str())
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod sleep_after_tests {
    /// The segmented control's keys are the registry's choices, minute for minute, in order.
    #[test]
    fn the_sleep_after_keys_are_the_registry_choices() {
        let minutes: Vec<String> = lointain_core::settings::SLEEP_AFTER_CHOICES.iter().map(|(m, _)| m.to_string()).collect();
        assert_eq!(minutes, super::SLEEP_AFTER_KEYS);
        let days: Vec<String> = lointain_core::settings::KEEP_DAYS_CHOICES.iter().map(|(d, _)| d.to_string()).collect();
        assert_eq!(days, super::KEEP_DAYS_KEYS);
        let history: Vec<String> = lointain_core::settings::KEEP_HISTORY_CHOICES.iter().map(|(d, _)| d.to_string()).collect();
        assert_eq!(history, super::KEEP_HISTORY_KEYS);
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
        toggle_restore_session(&mut s);
        toggle_sidebar_extensions(&mut s);
        toggle_swipe_spaces(&mut s);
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
        assert!(!parsed.restore_session);
        assert!(!parsed.sidebar.extensions);
        assert!(!parsed.sidebar.swipe_spaces);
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
            s.settings.section = Section::Look;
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

        // 2. Every setting on offer can be modified via the command bar (`set <key> <value>`).
        let updates: Vec<(&str, String)> = vec![
            ("transparency", "high".into()),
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
            ("sidebar.swipe_spaces", "false".into()),
            ("sidebar.extension_open", "tab".into()),
            ("sidebar.popup", "left".into()),
            ("sidebar.pinned_extensions", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into()),
            ("pages.scheme", "dark".into()),
            ("downloads.folder", downloads_str.clone()),
            ("downloads.sidebar", "false".into()),
            ("downloads.preview_pdfs", "false".into()),
            ("mods.enabled", "false".into()),
            ("tabs.sleep_after", "45".into()),
            ("tabs.max_awake", "8".into()),
            ("shelf.keep_days", "14".into()),
            ("history.keep_days", "3 months".into()),
            ("agents.ask", "false".into()),
            ("agents.program", "codex".into()),
        ];
        assert_eq!(updates.len(), lointain_core::settings::offered().count());

        // The AI settings do nothing yet: no way of asking for them in the bar offers one.
        for q in ["set ai.provider ollama", "set ai.endpoint nowhere", "setting ollama", "config ai.model", "ai provider"] {
            rt.update(|s, tx| {
                s.open_bar(crate::state::BarMode::NewTab, tx);
                s.bar.query = TextEdit::new(q);
                assert!(
                    !s.results().iter().any(|i| matches!(&i.target, lointain_core::commands::Target::Mod(m) if m.starts_with("setting:"))),
                    "{q:?} offers a hidden setting"
                );
            });
        }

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
        assert_eq!(&parsed, rt.state.config());
        assert_eq!(parsed.transparency, "high");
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
        assert!(!parsed.sidebar.swipe_spaces);
        assert_eq!(parsed.sidebar.extension_open, "tab");
        assert_eq!(parsed.sidebar.popup, "left");
        assert_eq!(parsed.sidebar.pinned_extensions, vec!["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"]);
        assert_eq!(parsed.pages.scheme, "dark");
        assert_eq!(parsed.downloads.folder, downloads_str);
        assert!(!parsed.downloads.sidebar);
        assert!(!parsed.downloads.preview_pdfs);
        assert!(!parsed.mods.enabled);
        assert_eq!(parsed.tabs.sleep_after, 45);
        assert_eq!(parsed.tabs.max_awake, 8);
        assert_eq!(parsed.shelf.keep_days, 14);
        assert_eq!(parsed.history.keep_days, 90);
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
        assert_eq!(rt.state.config().pages.scheme, "dark");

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

    /// The AI settings do nothing yet: General has no card for them, and the search finds none,
    /// even with a config.toml that sets them.
    #[test]
    fn settings_shows_no_ai_card_while_nothing_reads_it() {
        let mut st = State::demo();
        let _ = st.set_setting("ai.provider", TomlValue::Str("ollama".into()));
        st.open_settings_section(Section::General);
        let mut rt = Runtime::new(st, crate::view::view, (1280.0, 6000.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let shows = |rt: &Runtime<State>, key: &str| rt.elements().iter().any(|e| e.key.as_deref().is_some_and(|k| k.starts_with(key)));
        assert!(shows(&rt, "settings-card-import-bookmarks"), "General is drawn, down to the card before it");
        assert!(!shows(&rt, "settings-ai-"));
        for q in ["ai", "assistant", "ollama", "chatgpt"] {
            rt.update(|s, _| s.settings.search = TextEdit::new(q));
            rt.frame(1.0);
            assert!(!shows(&rt, "settings-ai-"), "{q:?} finds a hidden setting");
        }
    }

    #[test]
    fn native_settings_edits_remaining_fields_and_sidebar_right_places_page_left() {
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

        // Edit the newly surfaced native Settings controls.
        rt.update(|s, _tx| {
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
        assert_eq!(rt.state.config().ai.endpoint, "http://127.0.0.1:11434");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_bar_opens_a_page_of_settings_by_its_name() {
        let ids = |q: &str| {
            let mut s = State::demo();
            s.bar.query = TextEdit::new(q);
            bar_commands(&s).into_iter().map(|c| c.id).filter(|id| id.starts_with(SETTING_PAGE_PREFIX)).collect::<Vec<_>>()
        };
        assert_eq!(ids("settings agent"), ["setting:page:agent"]);
        assert_eq!(ids("settings logins"), ["setting:page:spaces"]);
        assert_eq!(ids("settings spaces and logins"), ["setting:page:spaces"]);
        assert_eq!(ids("settings appearance"), ["setting:page:look"], "its name before");
        let mut s = State::demo();
        s.bar.query = TextEdit::new("settings agent");
        assert!(matches!(&s.results()[0].target, lointain_core::commands::Target::Mod(m) if m == "setting:page:agent"), "Return opens it");
        assert!(ids("agent").is_empty() && ids("best agent").is_empty(), "a search stays a search");
        let mut s = State::demo();
        assert!(run_bar_command(&mut s, "setting:page:agent"));
        assert!(s.settings_active() && s.settings.section == Section::Agent);
    }

    /// A field saves on Return and when the keys leave it; a value that can't be used says why and never replaces the saved one.
    #[test]
    fn fields_save_when_left_and_a_bad_value_never_replaces_the_saved_one() {
        let mut s = State::demo();
        s.open_settings_section(Section::Search);
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
        let mut rt = rune::App::new(crate::spec()).headless_runtime((1320.0, 1200.0), Env::new(true, 1.0));
        let mut clock = 0.0;
        let mut settle = |rt: &mut Runtime<State>| {
            for _ in 0..4 {
                clock += 0.5;
                rt.frame(clock);
            }
        };
        let shows = |rt: &Runtime<State>, words: &str| rt.elements().iter().any(|e| !e.exiting && e.text.as_deref() == Some(words));
        settle(&mut rt);
        assert!(!shows(&rt, "Save"), "no Save button");
        let was = rt.state.config().search.url.clone();

        rt.click("settings-search-name");
        settle(&mut rt);
        rt.state.settings.search_name = TextEdit::new("Mine");
        rt.click("settings-search-url");
        settle(&mut rt);
        assert_eq!((rt.state.config().search.name.as_str(), &rt.state.config().search.url), ("Mine", &was), "saved as it is left");
        rt.state.settings.search_url = TextEdit::new("https://mine.example/search");
        rt.click("settings-search-suggest-url");
        settle(&mut rt);
        assert_eq!(rt.state.config().search.url, was, "the saved engine stays");
        assert!(shows(&rt, "Search URL must include {} where the search words go."));

        // A name typed over a refused address waits for it; both say why when both are wrong.
        rt.click("settings-search-name");
        settle(&mut rt);
        rt.state.settings.search_name = TextEdit::new("Half");
        rt.click("settings-search-suggest-url");
        settle(&mut rt);
        assert_eq!((rt.state.config().search.name.as_str(), &rt.state.config().search.url), ("Mine", &was), "never half an engine");
        rt.click("settings-search-name");
        settle(&mut rt);
        rt.state.settings.search_name = TextEdit::new(" ");
        rt.click("settings-search-suggest-url");
        settle(&mut rt);
        assert!(shows(&rt, "Search engine name cannot be empty.") && shows(&rt, "Search URL must include {} where the search words go."));
        rt.state.settings.search_name = TextEdit::new("Mine");

        // Another setting saved meanwhile leaves the reason where it is.
        rt.click("settings-search-suggest-mode-off");
        settle(&mut rt);
        assert_eq!(rt.state.config().search.suggest, lointain_core::config::Suggest::Off);
        assert!(shows(&rt, "Search URL must include {} where the search words go."));
        // Leaving the empty suggest field never turns Off back into Auto.
        rt.click("settings-search-suggest-url");
        settle(&mut rt);
        rt.click("settings-search-url");
        settle(&mut rt);
        assert_eq!(rt.state.config().search.suggest, lointain_core::config::Suggest::Off);

        rt.state.settings.search_url = TextEdit::new("https://mine.example/?q={}");
        rt.click("settings-nav-tabs");
        settle(&mut rt);
        assert_eq!((rt.state.config().search.name.as_str(), rt.state.config().search.url.as_str()), ("Mine", "https://mine.example/?q={}"));

        // Closing Settings on a value that can't be used says it was not saved.
        rt.update(|s, _| {
            s.settings.search_url = TextEdit::new("https://bad.example");
            save_field(s, &FeedbackField::SearchUrl);
            assert!(s.close_settings());
        });
        settle(&mut rt);
        assert_eq!(rt.state.config().search.url, "https://mine.example/?q={}");
        assert!(rt.state.settings.errors.is_empty());
        assert!(rt.state.toast.active().is_some_and(|t| t.message.starts_with("Not saved. Search URL must include {}")), "{:?}", rt.state.toast.active());
        rt.update(|s, _| {
            s.dismiss_toast();
            s.open_settings_section(Section::Tabs);
        });
        settle(&mut rt);

        // Return saves, and keeps the keys on a value that can't be used; Escape puts back the
        // saved one.
        let key = |rt: &mut Runtime<State>, key: Key| rt.key(KeyEvent { key, mods: Default::default() });
        rt.click("settings-nav-general");
        settle(&mut rt);
        let was = rt.state.config().downloads.folder.clone();
        rt.click("settings-downloads-folder");
        settle(&mut rt);
        rt.state.settings.downloads_folder = TextEdit::new("~someone/else");
        key(&mut rt, Key::Enter);
        settle(&mut rt);
        assert_eq!(rt.state.config().downloads.folder, was);
        assert!(shows(&rt, "Use ~/ for your home folder, such as ~/Downloads."));
        key(&mut rt, Key::Escape);
        settle(&mut rt);
        assert_eq!(rt.state.settings.downloads_folder.text, was);
        assert!(rt.state.settings.errors.is_empty());
        rt.click("settings-downloads-folder");
        settle(&mut rt);
        rt.state.settings.downloads_folder = TextEdit::new(" ~/Desktop ");
        key(&mut rt, Key::Enter);
        settle(&mut rt);
        assert_eq!(rt.state.config().downloads.folder, "~/Desktop");

        // Escape alone never saves; Tab and quitting do.
        rt.click("settings-downloads-folder");
        settle(&mut rt);
        rt.state.settings.downloads_folder = TextEdit::new("~/Nope");
        key(&mut rt, Key::Escape);
        settle(&mut rt);
        assert_eq!(rt.state.config().downloads.folder, "~/Desktop");
        rt.click("settings-downloads-folder");
        settle(&mut rt);
        rt.state.settings.downloads_folder = TextEdit::new("~/Tabbed");
        key(&mut rt, Key::Tab);
        settle(&mut rt);
        assert_eq!(rt.state.config().downloads.folder, "~/Tabbed");
        rt.state.settings.downloads_folder = TextEdit::new("~/Quit");
        rt.update(|s, tx| crate::on_quit(s, tx));
        assert_eq!(rt.state.config().downloads.folder, "~/Quit");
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
            assert!((search[2] - 240.0).abs() < 0.5 && (search[3] - 28.0).abs() < 0.5, "{sec:?}: search {search:?} != 240x28");
            assert!((nav[2] - 204.0).abs() < 0.5, "{sec:?}: nav rail width {} != 204", nav[2]);
        }

        // The live preview is the window as it is: the horizon, on the page's own colour, light or
        // dark all over. Private Night has none.
        let mut s = State::demo();
        s.open_settings_section(Section::Look);
        let mut rt = Runtime::new(s, crate::view::view, (1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);
        assert!(rect_of(&rt, "settings-appearance-preview").is_some());
        assert!(rect_of(&rt, "settings-preview-horizon").is_some(), "Light scheme shows Alpine horizon");

        rt.click("settings-scheme-system");
        rt.frame(1.2);
        assert!(rect_of(&rt, "settings-preview-horizon").is_some(), "System shows the Alpine horizon");

        rt.click("settings-scheme-dark");
        rt.frame(1.4);
        assert!(rt.state.theme.dark());
        assert!(rect_of(&rt, "settings-preview-horizon").is_some(), "Dark shows it by moonlight");
        let page = crate::view::look(&rt.state).background;
        assert!(rt.elements().iter().any(|e| e.path.contains("settings-appearance-preview") && e.fill == page), "the preview's page is the dark page");

        let mut priv_s = State::demo();
        priv_s.b.open_private("Private");
        priv_s.open_settings_section(Section::Look);
        let mut priv_rt = Runtime::new(priv_s, crate::view::view, (1320.0, 860.0), Env::new(true, 1.0));
        priv_rt.frame(0.0);
        priv_rt.frame(1.0);
        assert!(rect_of(&priv_rt, "settings-appearance-preview").is_some());
        assert!(rect_of(&priv_rt, "settings-preview-horizon").is_none(), "Private Night omits light Alpine horizon");
    }

    #[test]
    fn appearance_space_selector_hex_validation_and_extensions_order_work_interactively() {
        let mut s = State::demo();
        s.open_settings_section(Section::Look);
        let work_id = s.b.spaces[1].id;
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
        let mut rt = rune::App::new(crate::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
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

        // The # opens the picker on that space. A swatch is then only tried: the picture shows it.
        let words = |rt: &Runtime<State>, key: &str| rt.elements().iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).and_then(|e| e.text.clone());
        let press = |rt: &mut Runtime<State>, key| {
            rt.key(KeyEvent { key, mods: rune::Mods::default() });
            rt.frame(1.25);
        };
        let colour = |rt: &Runtime<State>| rt.state.b.space(work_id).map(|sp| (sp.hue, sp.color.clone())).unwrap();
        rt.click("settings-swatch-own");
        rt.frame(1.2);
        rt.frame(1.2);
        rt.click("settings-swatch-0");
        rt.frame(1.2);
        assert_eq!((rt.state.settings.picker.picked.hex(), colour(&rt)), ("#8FB3E6", (2, None)));
        assert!(words(&rt, "settings-preview-words").unwrap().contains("Blue"), "the picture follows");
        assert_eq!(appearance::preview_colour(&rt.state), None, "another space's draft does not colour this window");
        press(&mut rt, Key::Escape);
        assert!(!rt.state.settings.picker.open && rt.state.settings_active(), "Escape closes the picker only");
        assert_eq!(colour(&rt), (2, None));

        // What is no colour is said, and changes nothing. A colour is kept by Apply.
        rt.click("settings-swatch-own");
        rt.frame(1.2);
        rt.frame(1.2);
        for (typed, error, kept) in [("#ZZZZZZ", true, None), ("#f2a65a", false, Some("#F2A65A".to_string()))] {
            rt.state.settings.picker.picked.typed = TextEdit::new(typed);
            rt.frame(1.2);
            rt.click("settings-colour-apply");
            rt.frame(1.2);
            assert_eq!((rt.state.settings.picker.picked.error, colour(&rt).1), (error, kept));
        }
        assert!(!rt.state.settings.picker.open, "Apply closes it");

        // On this window's own space the draft colours the window, until its page is left.
        rt.click(&format!("settings-pick-space-{}", rt.state.b.active_space.0));
        rt.frame(1.2);
        rt.click("settings-swatch-own");
        rt.frame(1.2);
        rt.frame(1.2);
        rt.click("settings-swatch-1");
        rt.frame(1.2);
        assert_eq!(appearance::preview_colour(&rt.state).as_deref(), Some("#E7A3B1"));
        rt.state.settings.search = TextEdit::new("downloads");
        assert_eq!(appearance::preview_colour(&rt.state), None, "a search that hides the picker hides its draft");
        rt.state.settings.search = TextEdit::new("");
        // The picker in the Space's menu takes over: one draft at a time.
        rt.click("space-name");
        rt.frame(1.2);
        rt.click("swatch-own");
        rt.frame(1.2);
        assert!(rt.state.appearance.open && !rt.state.settings.picker.open);
        rt.update(|s, tx| s.close_tab_menu(tx, false));
        rt.frame(1.2);
        rt.click("settings-swatch-own");
        rt.frame(1.2);
        assert!(rt.state.settings.picker.open);
        rt.click("settings-nav-general");
        rt.frame(1.2);
        assert!(!rt.state.settings.picker.open, "another page of Settings closes it");
        rt.click("settings-nav-look");
        rt.frame(1.25);

        // Toggle icon labels and verify swatches keep working without overflow.
        rt.click("settings-toggle-icon-labels");
        rt.frame(1.3);
        assert!(rt.state.config().icon_labels);

        // Extensions section renders Toolbar & Popups -> Chrome Extensions -> Luau Mods in order.
        rt.click("settings-nav-extensions");
        rt.frame(1.4);
        let elems = rt.elements();
        let y_of = |key: &str| elems.iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect[1]).expect(key);
        assert!(y_of("settings-card-toolbar-&-popups") < y_of("settings-card-chrome-extensions"));
        assert!(y_of("settings-card-chrome-extensions") < y_of("settings-card-luau-mods"));
    }
}
