//! Event-driven settings transitions: `SettingChange` (request) -> `reduce` -> `SettingFact`
//! (what happened), plus a re-entrancy-safe FIFO queue (`SettingQueue`).
//!
//! Pure data and rules only: no drawing, no filesystem I/O, and no Chromium. Every runtime writer
//! in `crates/app` translates its action into a `SettingChange` and hands it to `State::apply_setting`,
//! which reduces it here and runs a fixed, compiler-checked list of reactions on the resulting facts.

use std::collections::VecDeque;

use crate::config::{Appearance, Config, Suggest};
use crate::config_edit::{TomlValue, validate_search_url};
use crate::settings::{self, MAX_AWAKE_CEILING, SettingKind, SettingSpec};

/// Maximum number of chained `SettingChange` steps drained in a single `apply()` call before
/// treating the chain as a reaction cycle (asserts in debug builds, halts safely in release).
pub const MAX_CHAINED_CHANGES: usize = 32;

/// One of Settings' free-text draft buffers that syncs when its underlying `Config` field changes
/// from another route (command bar, preset, reset, or `config.toml` reload), without cloning `Config`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftField {
    SearchName,
    SearchUrl,
    SearchSuggest,
    DownloadsFolder,
    AiModel,
    AiEndpoint,
}

/// A request to change Lointain's runtime settings.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingChange {
    /// Set one `config.toml` key (validated against [`settings::SETTINGS`]).
    Set { key: &'static str, value: TomlValue },
    /// Set several `config.toml` keys atomically (all validated before any field mutates).
    SetBatch(Vec<(&'static str, TomlValue)>),
    /// Explicitly choose an agent program (`agents.program`). Emits
    /// [`SettingFact::AgentProgramChosen`] even when the program string is unchanged so
    /// re-picking the same agent still clears per-task stand-ins.
    ChooseAgentProgram(String),
    /// Reset every offered setting (except `extensions`) to its default value.
    ResetToDefaults,
    /// Apply a freshly parsed `config.toml` from disk. Only fields that actually differ from the
    /// current `Config` emit facts; an identical reload emits nothing.
    Reload(Box<Config>),
}

/// A compact fact describing what actually changed in `Config`.
///
/// Facts carry only the data their reactions need and never clone the whole `Config`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingFact {
    /// `[pages] scheme` changed its effective light/dark/system [`Appearance`].
    PageSchemeChanged(Appearance),
    /// `[downloads] folder` changed.
    DownloadFolderChanged(String),
    /// `[sidebar] popup` corner changed (`true` = left, `false` = right).
    PopoverCornerChanged { left: bool },
    /// `[mods] enabled` changed.
    ModsEnabledChanged(bool),
    /// `agents.program` changed, or the person explicitly chose an agent program.
    AgentProgramChosen(String),
    /// One of the six free-text Settings draft fields changed (`old` and `new` draft text).
    DraftFieldChanged { field: DraftField, old: String, new: String },
    /// Another setting value changed (read on demand by views or timers; triggers a redraw only).
    ValueChanged(&'static str),
}

/// Re-entrancy-safe FIFO queue for [`SettingChange`] requests.
///
/// One change reduces and runs its reactions completely before the next begins. A change asked
/// for while another is in progress waits in `pending` and is drained in FIFO order by the outer
/// call, with a cycle guard at [`MAX_CHAINED_CHANGES`].
#[derive(Clone, Debug, Default)]
pub struct SettingQueue {
    active: bool,
    pending: VecDeque<SettingChange>,
}

impl SettingQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// True while an outer `apply()` loop is currently draining changes.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Number of queued changes waiting behind the current step.
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Enqueues `change`. Returns `true` if this call owns the outer drain loop, or `false` if an
    /// outer drain is already active (in which case the caller returns immediately and lets the
    /// outer loop process `change` in FIFO order).
    pub fn begin(&mut self, change: SettingChange) -> bool {
        self.pending.push_back(change);
        if self.active {
            return false;
        }
        self.active = true;
        true
    }

    /// Pops the next queued change for the outer drain loop, enforcing [`MAX_CHAINED_CHANGES`].
    /// Clears `active` when the queue empties or when the cycle limit is hit.
    pub fn next(&mut self, steps_done: usize) -> Option<SettingChange> {
        if self.pending.is_empty() {
            self.active = false;
            return None;
        }
        if steps_done >= MAX_CHAINED_CHANGES {
            self.pending.clear();
            self.active = false;
            debug_assert!(false, "setting change cycle exceeded {MAX_CHAINED_CHANGES} chained steps");
            return None;
        }
        self.pending.pop_front()
    }

    /// Ends an active drain early (e.g. if the initial change failed validation).
    pub fn finish(&mut self) {
        self.pending.clear();
        self.active = false;
    }

    /// Pure FIFO drain helper for testing and core callers: runs `step` on each queued change,
    /// allowing `step` to enqueue follow-up changes onto the same queue. Returns the number of
    /// steps drained.
    pub fn drain<F>(&mut self, change: SettingChange, mut step: F) -> usize
    where
        F: FnMut(&mut Self, SettingChange),
    {
        if !self.begin(change) {
            return 0;
        }
        let mut steps = 0;
        while let Some(next) = self.next(steps) {
            steps += 1;
            step(self, next);
        }
        steps
    }
}

/// Validates and canonicalizes a typed [`TomlValue`] against `spec.kind`.
///
/// Mirrors [`settings::parse_value`] so typed `SettingChange::Set` / `SetBatch` requests uphold
/// the exact same invariants as string-parsed CLI and command bar edits.
pub fn validate_toml_value(spec: &SettingSpec, val: &TomlValue) -> Result<TomlValue, String> {
    match (spec.kind, val) {
        (SettingKind::Bool, TomlValue::Bool(b)) => Ok(TomlValue::Bool(*b)),
        (SettingKind::Enum(choices), TomlValue::Str(raw)) => {
            let trimmed = raw.trim();
            let lower = trimmed.to_ascii_lowercase();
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
        (SettingKind::StringList { min_items, max_item_len, dedupe_ci, item_noun }, TomlValue::StrArray(raw_items)) => {
            let items: Vec<String> = raw_items.iter().map(|s| s.trim().to_string()).collect();
            if items.len() < min_items {
                return Err(format!("'{}' requires at least {min_items} {item_noun}", spec.key));
            }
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

/// Applies `change` to `config` and returns the compact [`SettingFact`]s describing what changed.
///
/// Atomic on error: if any key or value in `Set`, `SetBatch`, or `ChooseAgentProgram` is invalid,
/// `config` is left completely untouched and `Err` is returned. Never clones the whole `Config`.
pub fn reduce(config: &mut Config, change: SettingChange) -> Result<Vec<SettingFact>, String> {
    match change {
        SettingChange::Set { key, value } => {
            let spec = settings::find(key).ok_or_else(|| settings::unknown_key(key))?;
            let valid = validate_toml_value(spec, &value)?;
            let mut facts = Vec::new();
            apply_one(config, spec, &valid, false, &mut facts);
            Ok(facts)
        }
        SettingChange::SetBatch(edits) => {
            // Validate every edit before mutating any field (all-or-nothing).
            let mut validated: Vec<(&'static SettingSpec, TomlValue)> = Vec::with_capacity(edits.len());
            for (key, value) in edits {
                let spec = settings::find(key).ok_or_else(|| settings::unknown_key(key))?;
                let valid = validate_toml_value(spec, &value)?;
                validated.push((spec, valid));
            }
            let mut facts = Vec::new();
            for (spec, valid) in validated {
                apply_one(config, spec, &valid, false, &mut facts);
            }
            Ok(facts)
        }
        SettingChange::ChooseAgentProgram(raw) => {
            let spec = settings::find("agents.program").expect("agents.program is in SETTINGS");
            let valid = validate_toml_value(spec, &TomlValue::Str(raw))?;
            let mut facts = Vec::new();
            apply_one(config, spec, &valid, true, &mut facts);
            Ok(facts)
        }
        SettingChange::ResetToDefaults => {
            let mut facts = Vec::new();
            for spec in settings::offered().filter(|s| s.key != "extensions") {
                let dv = settings::default_value(spec);
                apply_one(config, spec, &dv, false, &mut facts);
            }
            Ok(facts)
        }
        SettingChange::Reload(next) => {
            let mut facts = Vec::new();
            diff_and_swap(config, *next, &mut facts);
            Ok(facts)
        }
    }
}

fn suggest_draft(s: &Suggest) -> String {
    match s {
        Suggest::Url(u) => u.clone(),
        Suggest::Auto | Suggest::Off => String::new(),
    }
}

/// Applies one already-validated `(spec, val)` to `config` and pushes any resulting facts.
fn apply_one(config: &mut Config, spec: &SettingSpec, val: &TomlValue, force_agent_fact: bool, facts: &mut Vec<SettingFact>) {
    match (spec.key, val) {
        ("transparency", TomlValue::Str(v)) => {
            if config.transparency != *v {
                config.transparency = v.clone();
                facts.push(SettingFact::ValueChanged("transparency"));
            }
        }
        ("extensions", TomlValue::StrArray(v)) => {
            if config.extensions != *v {
                config.extensions = v.clone();
                facts.push(SettingFact::ValueChanged("extensions"));
            }
        }
        ("spaces", TomlValue::StrArray(v)) => {
            if config.spaces != *v {
                config.spaces = v.clone();
                facts.push(SettingFact::ValueChanged("spaces"));
            }
        }
        ("restore_session", TomlValue::Bool(v)) => {
            if config.restore_session != *v {
                config.restore_session = *v;
                facts.push(SettingFact::ValueChanged("restore_session"));
            }
        }
        ("icon_labels", TomlValue::Bool(v)) => {
            if config.icon_labels != *v {
                config.icon_labels = *v;
                facts.push(SettingFact::ValueChanged("icon_labels"));
            }
        }
        ("agents.ask", TomlValue::Bool(v)) => {
            if config.agents.ask != *v {
                config.agents.ask = *v;
                facts.push(SettingFact::ValueChanged("agents.ask"));
            }
        }
        ("agents.program", TomlValue::Str(v)) => {
            let changed = config.agents.program != *v;
            if changed {
                config.agents.program = v.clone();
            }
            if changed || force_agent_fact {
                facts.push(SettingFact::AgentProgramChosen(config.agents.program.clone()));
            }
        }
        ("search.name", TomlValue::Str(v)) => {
            if config.search.name != *v {
                let old = std::mem::replace(&mut config.search.name, v.clone());
                facts.push(SettingFact::DraftFieldChanged { field: DraftField::SearchName, old, new: v.clone() });
            }
        }
        ("search.url", TomlValue::Str(v)) => {
            if config.search.url != *v {
                let old = std::mem::replace(&mut config.search.url, v.clone());
                facts.push(SettingFact::DraftFieldChanged { field: DraftField::SearchUrl, old, new: v.clone() });
            }
        }
        ("search.suggest", v) => {
            let next = match v {
                TomlValue::Bool(true) => Suggest::Auto,
                TomlValue::Bool(false) => Suggest::Off,
                TomlValue::Str(s) if s.trim().is_empty() => Suggest::Off,
                TomlValue::Str(s) => Suggest::Url(s.clone()),
                _ => return,
            };
            if config.search.suggest != next {
                let old_draft = suggest_draft(&config.search.suggest);
                let new_draft = suggest_draft(&next);
                config.search.suggest = next;
                if old_draft != new_draft {
                    facts.push(SettingFact::DraftFieldChanged { field: DraftField::SearchSuggest, old: old_draft, new: new_draft });
                } else {
                    facts.push(SettingFact::ValueChanged("search.suggest"));
                }
            }
        }
        ("sidebar.side", TomlValue::Str(v)) => {
            if config.sidebar.side != *v {
                config.sidebar.side = v.clone();
                facts.push(SettingFact::ValueChanged("sidebar.side"));
            }
        }
        ("sidebar.visible", TomlValue::Bool(v)) => {
            if config.sidebar.visible != *v {
                config.sidebar.visible = *v;
                facts.push(SettingFact::ValueChanged("sidebar.visible"));
            }
        }
        ("sidebar.extensions", TomlValue::Bool(v)) => {
            if config.sidebar.extensions != *v {
                config.sidebar.extensions = *v;
                facts.push(SettingFact::ValueChanged("sidebar.extensions"));
            }
        }
        ("sidebar.swipe_spaces", TomlValue::Bool(v)) => {
            if config.sidebar.swipe_spaces != *v {
                config.sidebar.swipe_spaces = *v;
                facts.push(SettingFact::ValueChanged("sidebar.swipe_spaces"));
            }
        }
        ("sidebar.extension_open", TomlValue::Str(v)) => {
            if config.sidebar.extension_open != *v {
                config.sidebar.extension_open = v.clone();
                facts.push(SettingFact::ValueChanged("sidebar.extension_open"));
            }
        }
        ("sidebar.popup", TomlValue::Str(v)) => {
            let old_left = config.sidebar.popup.eq_ignore_ascii_case("left");
            let new_left = v.eq_ignore_ascii_case("left");
            if config.sidebar.popup != *v {
                config.sidebar.popup = v.clone();
                if old_left != new_left {
                    facts.push(SettingFact::PopoverCornerChanged { left: new_left });
                } else {
                    facts.push(SettingFact::ValueChanged("sidebar.popup"));
                }
            }
        }
        ("sidebar.pinned_extensions", TomlValue::StrArray(v)) => {
            if config.sidebar.pinned_extensions != *v {
                config.sidebar.pinned_extensions = v.clone();
                facts.push(SettingFact::ValueChanged("sidebar.pinned_extensions"));
            }
        }
        ("pages.scheme", TomlValue::Str(v)) => {
            let old_app = config.pages.appearance();
            if config.pages.scheme != *v {
                config.pages.scheme = v.clone();
                let new_app = config.pages.appearance();
                if old_app != new_app {
                    facts.push(SettingFact::PageSchemeChanged(new_app));
                } else {
                    facts.push(SettingFact::ValueChanged("pages.scheme"));
                }
            }
        }
        ("downloads.folder", TomlValue::Str(v)) => {
            if config.downloads.folder != *v {
                let old = std::mem::replace(&mut config.downloads.folder, v.clone());
                facts.push(SettingFact::DownloadFolderChanged(v.clone()));
                facts.push(SettingFact::DraftFieldChanged { field: DraftField::DownloadsFolder, old, new: v.clone() });
            }
        }
        ("downloads.sidebar", TomlValue::Bool(v)) => {
            if config.downloads.sidebar != *v {
                config.downloads.sidebar = *v;
                facts.push(SettingFact::ValueChanged("downloads.sidebar"));
            }
        }
        ("downloads.preview_pdfs", TomlValue::Bool(v)) => {
            if config.downloads.preview_pdfs != *v {
                config.downloads.preview_pdfs = *v;
                facts.push(SettingFact::ValueChanged("downloads.preview_pdfs"));
            }
        }
        ("mods.enabled", TomlValue::Bool(v)) => {
            if config.mods.enabled != *v {
                config.mods.enabled = *v;
                facts.push(SettingFact::ModsEnabledChanged(*v));
            }
        }
        ("ai.provider", TomlValue::Str(v)) => {
            if config.ai.provider != *v {
                config.ai.provider = v.clone();
                facts.push(SettingFact::ValueChanged("ai.provider"));
            }
        }
        ("ai.model", TomlValue::Str(v)) => {
            if config.ai.model != *v {
                let old = std::mem::replace(&mut config.ai.model, v.clone());
                facts.push(SettingFact::DraftFieldChanged { field: DraftField::AiModel, old, new: v.clone() });
            }
        }
        ("ai.endpoint", TomlValue::Str(v)) => {
            if config.ai.endpoint != *v {
                let old = std::mem::replace(&mut config.ai.endpoint, v.clone());
                facts.push(SettingFact::DraftFieldChanged { field: DraftField::AiEndpoint, old, new: v.clone() });
            }
        }
        ("tabs.sleep_after", TomlValue::Int(v)) => {
            if config.tabs.sleep_after != *v {
                config.tabs.sleep_after = *v;
                facts.push(SettingFact::ValueChanged("tabs.sleep_after"));
            }
        }
        ("tabs.max_awake", TomlValue::Int(v)) => {
            if config.tabs.max_awake != *v {
                config.tabs.max_awake = *v;
                facts.push(SettingFact::ValueChanged("tabs.max_awake"));
            }
        }
        ("shelf.keep_days", TomlValue::Int(v)) => {
            if config.shelf.keep_days != *v {
                config.shelf.keep_days = *v;
                facts.push(SettingFact::ValueChanged("shelf.keep_days"));
            }
        }
        ("history.keep_days", TomlValue::Int(v)) => {
            if config.history.keep_days != *v {
                config.history.keep_days = *v;
                facts.push(SettingFact::ValueChanged("history.keep_days"));
            }
        }
        (other, _) => panic!("unhandled SettingSpec key in settings_events::apply_one: {other}"),
    }
}

/// Diffs `next` against `config` field-by-field and moves `next` into `config` without cloning
/// the whole `Config`. Emits facts in the same order as `SETTINGS`.
fn diff_and_swap(config: &mut Config, next: Config, facts: &mut Vec<SettingFact>) {
    if *config == next {
        return;
    }
    let old = std::mem::replace(config, next);
    let cur = &*config;

    if old.downloads.folder != cur.downloads.folder {
        facts.push(SettingFact::DownloadFolderChanged(cur.downloads.folder.clone()));
        facts.push(SettingFact::DraftFieldChanged {
            field: DraftField::DownloadsFolder,
            old: old.downloads.folder,
            new: cur.downloads.folder.clone(),
        });
    }
    if old.downloads.sidebar != cur.downloads.sidebar {
        facts.push(SettingFact::ValueChanged("downloads.sidebar"));
    }
    if old.downloads.preview_pdfs != cur.downloads.preview_pdfs {
        facts.push(SettingFact::ValueChanged("downloads.preview_pdfs"));
    }
    if old.history.keep_days != cur.history.keep_days {
        facts.push(SettingFact::ValueChanged("history.keep_days"));
    }
    if old.transparency != cur.transparency {
        facts.push(SettingFact::ValueChanged("transparency"));
    }
    if old.pages.scheme != cur.pages.scheme {
        if old.pages.appearance() != cur.pages.appearance() {
            facts.push(SettingFact::PageSchemeChanged(cur.pages.appearance()));
        } else {
            facts.push(SettingFact::ValueChanged("pages.scheme"));
        }
    }
    if old.icon_labels != cur.icon_labels {
        facts.push(SettingFact::ValueChanged("icon_labels"));
    }
    if old.sidebar.side != cur.sidebar.side {
        facts.push(SettingFact::ValueChanged("sidebar.side"));
    }
    if old.sidebar.visible != cur.sidebar.visible {
        facts.push(SettingFact::ValueChanged("sidebar.visible"));
    }
    if old.search.name != cur.search.name {
        facts.push(SettingFact::DraftFieldChanged {
            field: DraftField::SearchName,
            old: old.search.name,
            new: cur.search.name.clone(),
        });
    }
    if old.search.url != cur.search.url {
        facts.push(SettingFact::DraftFieldChanged {
            field: DraftField::SearchUrl,
            old: old.search.url,
            new: cur.search.url.clone(),
        });
    }
    if old.search.suggest != cur.search.suggest {
        let old_draft = suggest_draft(&old.search.suggest);
        let new_draft = suggest_draft(&cur.search.suggest);
        if old_draft != new_draft {
            facts.push(SettingFact::DraftFieldChanged {
                field: DraftField::SearchSuggest,
                old: old_draft,
                new: new_draft,
            });
        } else {
            facts.push(SettingFact::ValueChanged("search.suggest"));
        }
    }
    if old.restore_session != cur.restore_session {
        facts.push(SettingFact::ValueChanged("restore_session"));
    }
    if old.tabs.sleep_after != cur.tabs.sleep_after {
        facts.push(SettingFact::ValueChanged("tabs.sleep_after"));
    }
    if old.tabs.max_awake != cur.tabs.max_awake {
        facts.push(SettingFact::ValueChanged("tabs.max_awake"));
    }
    if old.shelf.keep_days != cur.shelf.keep_days {
        facts.push(SettingFact::ValueChanged("shelf.keep_days"));
    }
    if old.sidebar.swipe_spaces != cur.sidebar.swipe_spaces {
        facts.push(SettingFact::ValueChanged("sidebar.swipe_spaces"));
    }
    if old.spaces != cur.spaces {
        facts.push(SettingFact::ValueChanged("spaces"));
    }
    if old.agents.ask != cur.agents.ask {
        facts.push(SettingFact::ValueChanged("agents.ask"));
    }
    if old.agents.program != cur.agents.program {
        facts.push(SettingFact::AgentProgramChosen(cur.agents.program.clone()));
    }
    if old.sidebar.extensions != cur.sidebar.extensions {
        facts.push(SettingFact::ValueChanged("sidebar.extensions"));
    }
    if old.sidebar.extension_open != cur.sidebar.extension_open {
        facts.push(SettingFact::ValueChanged("sidebar.extension_open"));
    }
    if old.sidebar.popup != cur.sidebar.popup {
        let old_left = old.sidebar.popup.eq_ignore_ascii_case("left");
        let new_left = cur.sidebar.popup.eq_ignore_ascii_case("left");
        if old_left != new_left {
            facts.push(SettingFact::PopoverCornerChanged { left: new_left });
        } else {
            facts.push(SettingFact::ValueChanged("sidebar.popup"));
        }
    }
    if old.sidebar.pinned_extensions != cur.sidebar.pinned_extensions {
        facts.push(SettingFact::ValueChanged("sidebar.pinned_extensions"));
    }
    if old.extensions != cur.extensions {
        facts.push(SettingFact::ValueChanged("extensions"));
    }
    if old.mods.enabled != cur.mods.enabled {
        facts.push(SettingFact::ModsEnabledChanged(cur.mods.enabled));
    }
    if old.ai.provider != cur.ai.provider {
        facts.push(SettingFact::ValueChanged("ai.provider"));
    }
    if old.ai.model != cur.ai.model {
        facts.push(SettingFact::DraftFieldChanged {
            field: DraftField::AiModel,
            old: old.ai.model,
            new: cur.ai.model.clone(),
        });
    }
    if old.ai.endpoint != cur.ai.endpoint {
        facts.push(SettingFact::DraftFieldChanged {
            field: DraftField::AiEndpoint,
            old: old.ai.endpoint,
            new: cur.ai.endpoint.clone(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{SETTINGS, apply_to_config, find, offered, parse_assignment, reset_to_defaults};

    /// Every offered setting produces the exact same `Config` and exact same `SettingFact`s
    /// whether applied via `SettingChange::Set` or via `SettingChange::Reload`.
    #[test]
    fn set_and_reload_produce_identical_config_and_facts_for_every_setting() {
        let samples: &[(&str, &str)] = &[
            ("transparency", "high"),
            ("extensions", "/tmp/ext-a, /tmp/ext-b"),
            ("spaces", "Personal, Work, Lab"),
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
            ("mods.enabled", "false"),
            ("ai.provider", "ollama"),
            ("ai.model", "llama3.2"),
            ("ai.endpoint", "http://127.0.0.1:11434"),
            ("tabs.sleep_after", "45"),
            ("tabs.max_awake", "8"),
            ("shelf.keep_days", "14"),
            ("history.keep_days", "90"),
        ];
        assert_eq!(samples.len(), SETTINGS.len(), "sample list covers every Config leaf");

        for &(key, raw) in samples {
            let (spec, tv) = parse_assignment(key, raw).unwrap();
            let mut by_set = Config::default();
            let facts_set = reduce(&mut by_set, SettingChange::Set { key: spec.key, value: tv.clone() }).unwrap();
            assert!(!facts_set.is_empty(), "{key}: changing from default must emit a fact");

            let mut target = Config::default();
            apply_to_config(&mut target, spec, &tv).unwrap();
            let mut by_reload = Config::default();
            let facts_reload = reduce(&mut by_reload, SettingChange::Reload(Box::new(target))).unwrap();

            assert_eq!(by_set, by_reload, "{key}: resulting Config differs");
            assert_eq!(facts_set, facts_reload, "{key}: facts differ between Set and Reload");

            // Re-applying the same value via Set or Reload is a complete no-op.
            let noop_set = reduce(&mut by_set, SettingChange::Set { key: spec.key, value: tv }).unwrap();
            assert!(noop_set.is_empty(), "{key}: re-setting same value must emit no facts");
            let noop_reload = reduce(&mut by_reload, SettingChange::Reload(Box::new(by_set.clone()))).unwrap();
            assert!(noop_reload.is_empty(), "{key}: reloading identical config must emit no facts");
        }
    }

    #[test]
    fn choose_agent_program_emits_fact_even_when_unchanged() {
        let mut cfg = Config::default();
        assert_eq!(cfg.agents.program, "claude");
        let facts = reduce(&mut cfg, SettingChange::ChooseAgentProgram("claude".into())).unwrap();
        assert_eq!(facts, vec![SettingFact::AgentProgramChosen("claude".into())]);
        assert_eq!(cfg.agents.program, "claude");

        let facts_codex = reduce(&mut cfg, SettingChange::ChooseAgentProgram("Codex".into())).unwrap();
        assert_eq!(facts_codex, vec![SettingFact::AgentProgramChosen("codex".into())]);
        assert_eq!(cfg.agents.program, "codex");

        assert!(reduce(&mut cfg, SettingChange::ChooseAgentProgram("invalid".into())).is_err());
        assert_eq!(cfg.agents.program, "codex", "invalid choice leaves config untouched");
    }

    #[test]
    fn invalid_set_and_batch_are_atomic_and_leave_config_untouched() {
        let mut cfg = Config::default();
        let before = cfg.clone();

        // Single invalid key/value
        assert!(reduce(&mut cfg, SettingChange::Set { key: "nope", value: TomlValue::Bool(true) }).is_err());
        assert!(reduce(&mut cfg, SettingChange::Set { key: "transparency", value: TomlValue::Str("ultra".into()) }).is_err());
        assert!(reduce(&mut cfg, SettingChange::Set { key: "tabs.max_awake", value: TomlValue::Int(MAX_AWAKE_CEILING + 1) }).is_err());
        assert!(reduce(&mut cfg, SettingChange::Set { key: "spaces", value: TomlValue::StrArray(vec![]) }).is_err());
        assert_eq!(cfg, before);

        // Batch where first edit is valid and second is invalid: neither applies.
        let res = reduce(
            &mut cfg,
            SettingChange::SetBatch(vec![
                ("search.name", TomlValue::Str("Kagi".into())),
                ("search.url", TomlValue::Str("not-a-valid-url".into())),
            ]),
        );
        assert!(res.is_err());
        assert_eq!(cfg, before, "failed SetBatch must not partially mutate Config");
    }

    #[test]
    fn reset_to_defaults_matches_settings_reset_and_preserves_extensions_and_hidden() {
        let mut cfg = Config::default();
        cfg.transparency = "high".into();
        cfg.pages.scheme = "dark".into();
        cfg.sidebar.popup = "left".into();
        cfg.downloads.folder = "~/Desktop".into();
        cfg.mods.enabled = false;
        cfg.extensions = vec!["/tmp/my-ext".into()];
        cfg.ai.provider = "ollama".into();
        cfg.ai.model = "llama3.2".into();

        let (expected, _) = reset_to_defaults(&cfg);
        let facts = reduce(&mut cfg, SettingChange::ResetToDefaults).unwrap();
        assert_eq!(cfg, expected);
        assert!(facts.contains(&SettingFact::PageSchemeChanged(Appearance::System)));
        assert!(facts.contains(&SettingFact::PopoverCornerChanged { left: false }));
        assert!(facts.contains(&SettingFact::DownloadFolderChanged("~/Downloads".into())));
        assert!(facts.contains(&SettingFact::ModsEnabledChanged(true)));
        assert_eq!(cfg.extensions, vec!["/tmp/my-ext".to_string()]);
        assert_eq!(cfg.ai.provider, "ollama");
        assert_eq!(cfg.ai.model, "llama3.2");

        // Second reset is a complete no-op.
        assert!(reduce(&mut cfg, SettingChange::ResetToDefaults).unwrap().is_empty());
    }

    #[test]
    fn queue_drains_nested_changes_in_strict_fifo_order() {
        let mut q = SettingQueue::new();
        let mut log = Vec::new();
        let steps = q.drain(
            SettingChange::Set { key: "transparency", value: TomlValue::Str("low".into()) },
            |q, ch| {
                if let SettingChange::Set { key, .. } = &ch {
                    log.push(*key);
                    if *key == "transparency" {
                        // Enqueue two nested changes during step 1: neither runs until step 1 finishes.
                        assert!(!q.begin(SettingChange::Set { key: "icon_labels", value: TomlValue::Bool(true) }));
                        assert!(!q.begin(SettingChange::Set { key: "restore_session", value: TomlValue::Bool(false) }));
                        log.push("after-enqueue-in-step-1");
                    } else if *key == "icon_labels" {
                        assert!(!q.begin(SettingChange::Set { key: "sidebar.visible", value: TomlValue::Bool(false) }));
                    }
                }
            },
        );
        assert_eq!(steps, 4);
        assert!(!q.is_active() && q.is_empty());
        assert_eq!(log, vec!["transparency", "after-enqueue-in-step-1", "icon_labels", "restore_session", "sidebar.visible"]);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "setting change cycle exceeded")]
    fn queue_debug_guard_catches_infinite_cycle() {
        let mut q = SettingQueue::new();
        q.drain(
            SettingChange::Set { key: "icon_labels", value: TomlValue::Bool(true) },
            |q, _| {
                q.begin(SettingChange::Set { key: "icon_labels", value: TomlValue::Bool(false) });
            },
        );
    }

    #[test]
    fn suggest_auto_to_off_emits_value_changed_while_url_emits_draft_changed() {
        let mut cfg = Config::default();
        assert_eq!(cfg.search.suggest, Suggest::Auto);
        let f1 = reduce(&mut cfg, SettingChange::Set { key: "search.suggest", value: TomlValue::Bool(false) }).unwrap();
        assert_eq!(f1, vec![SettingFact::ValueChanged("search.suggest")]);
        assert_eq!(cfg.search.suggest, Suggest::Off);

        let f2 = reduce(&mut cfg, SettingChange::Set { key: "search.suggest", value: TomlValue::Str("https://x.example/?q={}".into()) }).unwrap();
        assert_eq!(
            f2,
            vec![SettingFact::DraftFieldChanged {
                field: DraftField::SearchSuggest,
                old: String::new(),
                new: "https://x.example/?q={}".into(),
            }]
        );
        assert!(offered().any(|s| s.key == "search.suggest") && find("search.suggest").is_some());
    }
}
