//! Single event-driven write path for Lointain's settings (`SettingChange` -> `apply_setting` ->
//! `SettingFact` -> fixed reactions) plus split reloads for `config.toml`, `keys.toml`, and `mods/`.
//!
//! `ConfigCell` keeps `Config` private behind `apply_setting` across the entire crate: no external
//! module can access `State.config`, and `ConfigCell` exposes no `&mut Config` anywhere (inside
//! `state/`, only `State::with` constructs a `ConfigCell` by convention, checked by unit test).

use lointain_core::config::Config;
use lointain_core::config_edit::{TomlValue, save_config_keys};
use lointain_core::settings as core_settings;
use lointain_core::settings_events::{self, SettingChange, SettingFact};
use lointain_engine::seam::Host;

use crate::files;
use crate::mods::Mods;
use crate::state::State;

// ---- Core ConfigCell & helpers -----------------------------------------------------------------

/// Private owner of `Config`: only [`State::apply_setting`] may reduce changes into it.
pub(crate) struct ConfigCell(Config);

impl ConfigCell {
    /// Constructs a `ConfigCell` during `State::with` initialization.
    pub(super) fn new(config: Config) -> Self {
        Self(config)
    }

    pub(crate) fn get(&self) -> &Config {
        &self.0
    }

    fn reduce(&mut self, change: SettingChange) -> Result<Vec<SettingFact>, String> {
        settings_events::reduce(&mut self.0, change)
    }
}

/// One live setting edit that could not be persisted to `config.toml` (e.g. read-only file or
/// syntax error). Flushed together with the next save that succeeds, and preserved across reloads
/// whenever `config.toml` did not deliberately set `key` to another value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct UnsavedEdit {
    pub(crate) key: &'static str,
    pub(crate) table: Option<&'static str>,
    pub(crate) field: &'static str,
    pub(crate) value: TomlValue,
    /// Known value `key` held on disk before this unsaved chain began, or `None` when disk's value
    /// for `key` was unknown (e.g. a syntax error or refused key at launch). When `None`, the
    /// person's choice wins on the first clean read and is written to disk; when `Some(base)`, a
    /// disk value differing from both `base` and `value` is a deliberate external edit.
    pub(crate) base: Option<TomlValue>,
}

/// Outcome of applying a setting change and persisting it to `config.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SaveOutcome {
    /// Applied live and written to `config.toml` (or demo state with `/nonexistent`).
    Saved,
    /// Applied live, but `config.toml` could not be written; recorded in `unsaved_config_edits`.
    AppliedLiveSaveFailed(String),
}

/// Formats a failed `config.toml` write reason into one short, plain message shared by Settings,
/// the command bar, the Look menu, and extension pins.
pub(crate) fn format_save_error(reason: &str) -> String {
    let trimmed = reason.trim();
    if let Some(inner) = trimmed
        .strip_prefix("config.toml has an error (")
        .and_then(|s| s.strip_suffix("); fix it before saving from Settings"))
    {
        return format!("Not saved yet. config.toml has an error: {inner}.");
    }
    let clean = trimmed.trim_end_matches('.');
    format!("Not saved yet. Couldn't write config.toml: {clean}.")
}

/// Formats active file problems the exact same way `State::warn_all` displays them.
fn format_file_problems(problems: &[String]) -> Option<String> {
    match problems {
        [] => None,
        [p] => Some(p.clone()),
        [p, rest @ ..] => Some(format!("{p} (and {} more)", rest.len())),
    }
}

/// Builds a full-config edit list for recreating a deleted `config.toml` so no live setting is
/// silently reset to defaults on the next reload or launch.
fn full_live_config_edits(
    cfg: &Config,
    override_key: Option<(&'static str, &TomlValue)>,
) -> Vec<(Option<&'static str>, &'static str, TomlValue)> {
    core_settings::SETTINGS
        .iter()
        .map(|spec| {
            let val = match override_key {
                Some((k, v)) if k == spec.key => v.clone(),
                _ => core_settings::value_of(cfg, spec),
            };
            (spec.table, spec.field, val)
        })
        .collect()
}

/// Persists `edits` to an existing `config.toml` (via `save_config_keys`), or recreates a
/// deleted `config.toml` starting from the commented `DEFAULT_FILE` patched with every live
/// setting so no setting is lost and comments stay intact.
fn write_config_or_recreate(
    path: &std::path::Path,
    cfg: &Config,
    override_key: Option<(&'static str, &TomlValue)>,
    edits: &[(Option<&'static str>, &'static str, TomlValue)],
) -> Result<(), String> {
    if !path.exists() {
        let mut src = lointain_core::config::DEFAULT_FILE.to_string();
        for (table, field, val) in full_live_config_edits(cfg, override_key) {
            src = lointain_core::config_edit::set_config_key(&src, table, field, &val);
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("couldn't create config directory: {e}"))?;
        }
        std::fs::write(path, src).map_err(|e| e.to_string())?;
        return Ok(());
    }
    save_config_keys(path, edits).map(|_| ())
}

/// Slot indices in `State::file_problems`.
const PROB_CONFIG: usize = 0;
const PROB_KEYS: usize = 1;
const PROB_MODS: usize = 2;

// ---- Applying & reacting to setting changes ----------------------------------------------------

impl State {
    /// Read-only view of Lointain's active settings. Every mutation goes through
    /// [`State::apply_setting`] (or [`State::set_setting`]).
    pub fn config(&self) -> &Config {
        self.config.get()
    }

    /// Syncs Settings' free-text draft buffers from the live `Config` without cloning `Config`.
    pub(crate) fn sync_settings_drafts(&mut self) {
        self.settings.sync_from(self.config.get());
    }

    /// Convenience wrapper for applying a single key/value [`SettingChange::Set`].
    pub fn set_setting(&mut self, key: &'static str, value: TomlValue) -> Result<bool, String> {
        self.apply_setting(SettingChange::Set { key, value })
    }

    /// Applies `change` through the sole event-driven settings path:
    /// `SettingChange` -> `core::settings_events::reduce` -> `SettingFact` -> fixed reactions.
    ///
    /// One change runs to completion before the next begins: a change asked for while another is
    /// running waits in `setting_queue` and drains in FIFO order (with a debug cycle limit).
    /// Returns `Ok(true)` when anything changed, `Ok(false)` on a no-op (or when queued behind
    /// an active outer call), and `Err` when the initial change is invalid (leaving `Config`
    /// untouched).
    pub fn apply_setting(&mut self, change: SettingChange) -> Result<bool, String> {
        if !self.setting_queue.begin(change) {
            return Ok(false);
        }
        let mut any_changed = false;
        let mut steps = 0usize;
        while let Some(next) = self.setting_queue.next(steps) {
            let is_first = steps == 0;
            steps += 1;
            match self.config.reduce(next) {
                Ok(facts) => {
                    if !facts.is_empty() {
                        any_changed = true;
                    }
                    for fact in facts {
                        self.react_to_setting_fact(fact);
                    }
                }
                Err(err) => {
                    if is_first {
                        self.setting_queue.finish();
                        return Err(err);
                    }
                    eprintln!("lointain: queued setting change refused: {err}");
                }
            }
        }
        Ok(any_changed)
    }

    #[cfg(test)]
    fn apply_setting_with_hook(
        &mut self,
        change: SettingChange,
        on_fact: &mut dyn FnMut(&mut State, &SettingFact),
    ) -> Result<bool, String> {
        if !self.setting_queue.begin(change) {
            return Ok(false);
        }
        let mut any_changed = false;
        let mut steps = 0usize;
        while let Some(next) = self.setting_queue.next(steps) {
            let is_first = steps == 0;
            steps += 1;
            match self.config.reduce(next) {
                Ok(facts) => {
                    if !facts.is_empty() {
                        any_changed = true;
                    }
                    for fact in facts {
                        on_fact(self, &fact);
                        self.react_to_setting_fact(fact);
                    }
                }
                Err(err) => {
                    if is_first {
                        self.setting_queue.finish();
                        return Err(err);
                    }
                    eprintln!("lointain: queued setting change refused: {err}");
                }
            }
        }
        Ok(any_changed)
    }

    /// Fixed, compiler-checked reactions to each [`SettingFact`], in deterministic order.
    /// Chromium commands stay synchronous per change so recorded traces stay exact.
    fn react_to_setting_fact(&mut self, fact: SettingFact) {
        match fact {
            SettingFact::PageSchemeChanged(_) => {
                // `follow_appearance` calls `apply_theme` when dark/light flips; when only
                // System <-> Light (or System <-> Dark) changes without flipping the window,
                // `apply_theme` still updates the popup border look.
                if !self.follow_appearance() {
                    self.apply_theme();
                }
                self.apply_scheme();
            }
            SettingFact::DownloadFolderChanged(folder) => {
                let dir = files::resolve(&self.dir, &folder);
                self.engine.host(Host::DownloadDir(dir));
            }
            SettingFact::PopoverCornerChanged { left } => {
                self.engine.host(Host::PopoverLeft(left));
            }
            SettingFact::ModsEnabledChanged(enabled) => {
                if enabled {
                    let loaded = Mods::load(&self.dir.join("mods"));
                    self.file_problems[PROB_MODS] = loaded.problems.clone();
                    self.mods = loaded;
                } else {
                    self.file_problems[PROB_MODS].clear();
                    self.mods = Mods::default();
                }
                self.mod_commands = self.mods.commands();
                self.sync_file_problem_toast(Some(PROB_MODS));
            }
            SettingFact::AgentProgramChosen(_) => {
                crate::agent_task::back_to_chosen(self);
            }
            SettingFact::DraftFieldChanged { field, old, new } => {
                self.settings.sync_draft_field(field, &old, &new);
            }
            SettingFact::ValueChanged("sidebar.pinned_extensions") => {
                if !self.config().sidebar.pinned_extensions.is_empty() {
                    self.ext_manager.pins_cleared = false;
                }
            }
            SettingFact::ValueChanged(_) => {
                // Read on demand by views and timers (transparency, sidebar.side,
                // sidebar.visible [next launch only], tabs.*, shelf.*, history.*, etc.).
            }
        }
    }

    // ---- Persistence & split file reloads ------------------------------------------------------

    /// Applies `change` and persists `disk_keys` to `config.toml` together with any previously
    /// unsaved live edits. Refused changes return `Err` without touching disk; re-entrant calls
    /// while another change is already running return `Err` rather than dropping persistence.
    /// If `config.toml` was deleted, recreates it from `DEFAULT_FILE` + the full live config so
    /// no other setting is lost and comments stay intact.
    pub(crate) fn apply_and_save(
        &mut self,
        change: SettingChange,
        disk_keys: &[(&'static str, TomlValue)],
    ) -> Result<SaveOutcome, String> {
        if self.setting_queue.is_active() {
            return Err("another setting change is already running".into());
        }
        let bases: Vec<(&'static core_settings::SettingSpec, Option<TomlValue>)> = disk_keys
            .iter()
            .filter_map(|(k, _)| core_settings::find(k))
            .map(|spec| {
                let base = if self.config_ever_read && !self.disk_unknown_keys.contains(spec.key) {
                    Some(core_settings::value_of(self.config(), spec))
                } else {
                    None
                };
                (spec, base)
            })
            .collect();

        self.apply_setting(change)?;

        if self.dir.as_os_str() == "/nonexistent" {
            return Ok(SaveOutcome::Saved);
        }

        let path = self.dir.join("config.toml");
        let recreated = !path.exists();
        let mut combined: Vec<(Option<&'static str>, &'static str, TomlValue)> = self
            .unsaved_config_edits
            .iter()
            .filter(|e| !bases.iter().any(|(spec, _)| spec.key == e.key))
            .map(|e| (e.table, e.field, e.value.clone()))
            .collect();
        for (spec, _) in &bases {
            let canonical = core_settings::value_of(self.config(), spec);
            combined.push((spec.table, spec.field, canonical));
        }

        match write_config_or_recreate(&path, self.config(), None, &combined) {
            Ok(()) => {
                self.config_ever_read = true;
                if recreated {
                    self.disk_unknown_keys.clear();
                } else {
                    for e in &self.unsaved_config_edits {
                        self.disk_unknown_keys.remove(e.key);
                    }
                    for (spec, _) in &bases {
                        self.disk_unknown_keys.remove(spec.key);
                    }
                }
                self.unsaved_config_edits.clear();
                Ok(SaveOutcome::Saved)
            }
            Err(reason) => {
                for (spec, base) in bases {
                    let canonical = core_settings::value_of(self.config(), spec);
                    if let Some(pos) = self.unsaved_config_edits.iter().position(|e| e.key == spec.key) {
                        self.unsaved_config_edits[pos].value = canonical;
                    } else {
                        self.unsaved_config_edits.push(UnsavedEdit {
                            key: spec.key,
                            table: spec.table,
                            field: spec.field,
                            value: canonical,
                            base,
                        });
                    }
                }
                Ok(SaveOutcome::AppliedLiveSaveFailed(format_save_error(&reason)))
            }
        }
    }

    /// Convenience wrapper around [`State::apply_and_save`] for a single key/value change.
    pub(crate) fn apply_and_save_one(&mut self, key: &'static str, value: TomlValue) -> Result<SaveOutcome, String> {
        self.apply_and_save(SettingChange::Set { key, value: value.clone() }, &[(key, value)])
    }

    /// Persists a single validated key to `config.toml` while flushing any pending unsaved edits,
    /// used by disk-first callers (`add_unpacked`, `forget_unpacked`) that refuse to mutate live
    /// state if `config.toml` cannot be written.
    pub(crate) fn save_config_key_flushing_unsaved(&mut self, key: &'static str, value: &TomlValue) -> Result<(), String> {
        if self.dir.as_os_str() == "/nonexistent" {
            return Ok(());
        }
        let spec = core_settings::find(key).ok_or_else(|| core_settings::unknown_key(key))?;
        let path = self.dir.join("config.toml");
        let recreated = !path.exists();
        let mut combined: Vec<(Option<&'static str>, &'static str, TomlValue)> = self
            .unsaved_config_edits
            .iter()
            .filter(|e| e.key != spec.key)
            .map(|e| (e.table, e.field, e.value.clone()))
            .collect();
        combined.push((spec.table, spec.field, value.clone()));
        write_config_or_recreate(&path, self.config(), Some((spec.key, value)), &combined)?;
        self.config_ever_read = true;
        if recreated {
            self.disk_unknown_keys.clear();
        } else {
            for e in &self.unsaved_config_edits {
                self.disk_unknown_keys.remove(e.key);
            }
            self.disk_unknown_keys.remove(spec.key);
        }
        self.unsaved_config_edits.clear();
        Ok(())
    }

    /// Shows a failed-save pill with the `Open` config-folder button. Uses `ToastSource::Other`
    /// (not `ToastSource::Config`) so reloading a parseable read-only `config.toml` never wipes
    /// the "Not saved yet." notice while edits are still waiting.
    pub(crate) fn warn_save_error(&mut self, msg: impl Into<String>) {
        self.warn_action(msg, lointain_core::toast::ToastAction::OpenConfig);
    }

    /// Attempts to write any pending unsaved live setting edits back to `config.toml` (called when
    /// `config.toml` becomes valid again on reload, and once more on quit). Clears any stale
    /// save-failed banner or pill on success.
    pub fn flush_unsaved_config_edits(&mut self) -> bool {
        if self.unsaved_config_edits.is_empty() || self.dir.as_os_str() == "/nonexistent" {
            return false;
        }
        let path = self.dir.join("config.toml");
        let recreated = !path.exists();
        let edits: Vec<(Option<&'static str>, &'static str, TomlValue)> = self
            .unsaved_config_edits
            .iter()
            .map(|e| (e.table, e.field, e.value.clone()))
            .collect();
        if write_config_or_recreate(&path, self.config(), None, &edits).is_ok() {
            self.config_ever_read = true;
            if recreated {
                self.disk_unknown_keys.clear();
            } else {
                for e in &self.unsaved_config_edits {
                    self.disk_unknown_keys.remove(e.key);
                }
            }
            self.unsaved_config_edits.clear();
            crate::settings::clear_save_failed_banner(self, true);
            if self.toast.active().is_some_and(|t| t.message.starts_with("Not saved yet.")) {
                self.dismiss_toast();
            }
            return true;
        }
        false
    }

    /// Records whether startup `config.toml` parsed cleanly and which keys (if any) were refused
    /// by per-key validation, so any unsaved choice made before a clean read has an unknown base
    /// and wins when the file is repaired.
    pub fn seed_config_load(&mut self, config_ok: bool, rejected_keys: Vec<&'static str>) {
        self.config_ever_read = config_ok;
        self.disk_unknown_keys = rejected_keys.into_iter().collect();
    }

    /// Seeds startup file-parse problems for `config.toml`, `keys.toml`, and `mods/` so later
    /// independent reloads of one file never clear an error pill belonging to another broken file.
    pub fn seed_file_problems(&mut self, config: Vec<String>, keys: Vec<String>, mods: Vec<String>) {
        self.file_problems = [config, keys, mods];
        self.last_file_problems = self.file_problems.iter().flatten().cloned().collect();
        self.file_problem_dismissed = false;
    }

    /// The combined file-problem toast text currently tracked across `config.toml`, `keys.toml`,
    /// and `mods/`, matching `State::warn_all`.
    pub(crate) fn current_file_problem_text(&self) -> Option<String> {
        let problems: Vec<String> = self.file_problems.iter().flatten().cloned().collect();
        format_file_problems(&problems)
    }

    /// Reloads `config.toml` only (never touches `keys.toml` or `mods/`).
    /// Validates and canonicalizes every key against the same rules as Settings and the bar,
    /// keeping live values for any single bad key without discarding the rest of the file.
    /// Returns `true` only when a setting value, theme, or config-error toast actually changed.
    pub fn reload_config(&mut self) -> bool {
        let mut loaded = files::load_with_fallback(&self.dir, self.config());
        self.file_problems[PROB_CONFIG] = loaded.problems;
        let mut changed = false;
        let mut disk_overrode: Vec<(&'static str, String)> = Vec::new();
        if loaded.config_ok && !loaded.config_missing {
            self.history_expiry.config_read();
            // Reconcile pending unsaved live edits against disk before diffing:
            // - key still refused on disk: keep live edit and retain the entry.
            // - disk == edit.value: reached disk, drop the pending entry.
            // - edit.base is None (unknown at launch due to typo/refusal) OR disk == base:
            //   the person's choice wins; keep it in `loaded.config` and retain so we write it.
            // - otherwise (known base differed from both disk and choice): deliberate external
            //   edit; drop, let disk win, and note every overridden key.
            self.unsaved_config_edits.retain(|edit| {
                let Some(spec) = core_settings::find(edit.key) else {
                    return false;
                };
                if loaded.rejected_keys.contains(&edit.key) {
                    let _ = settings_events::reduce(
                        &mut loaded.config,
                        SettingChange::Set { key: edit.key, value: edit.value.clone() },
                    );
                    return true;
                }
                let disk_val = core_settings::value_of(&loaded.config, spec);
                if disk_val == edit.value {
                    false
                } else if edit.base.is_none() || edit.base.as_ref() == Some(&disk_val) {
                    let _ = settings_events::reduce(
                        &mut loaded.config,
                        SettingChange::Set { key: edit.key, value: edit.value.clone() },
                    );
                    true
                } else {
                    disk_overrode.push((spec.key, core_settings::display_value(&loaded.config, spec)));
                    false
                }
            });
            self.config_ever_read = true;
            self.disk_unknown_keys = loaded.rejected_keys.iter().copied().collect();
            changed |= self.apply_setting(SettingChange::Reload(Box::new(loaded.config))).unwrap_or(false);
            // If `config.toml` is now valid/writable and edits are still waiting, persist them now
            // and clear the stale save-failed banner so the next launch keeps what is on screen.
            if !self.unsaved_config_edits.is_empty() {
                changed |= self.flush_unsaved_config_edits();
            } else if !disk_overrode.is_empty() {
                changed |= crate::settings::clear_save_failed_banner(self, false);
            }
        }
        if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) && changed {
            eprintln!("lointain: config reloaded: transparency {:?}", self.config().transparency);
        }
        changed |= self.sync_file_problem_toast(Some(PROB_CONFIG));
        if !disk_overrode.is_empty() && self.file_problems.iter().all(Vec::is_empty) {
            let note = match disk_overrode.as_slice() {
                [(key, disp)] => format!("config.toml sets {key} to {disp}"),
                [(k1, _), (k2, _)] => format!("config.toml sets {k1} and {k2}"),
                many => {
                    let keys: Vec<&str> = many.iter().map(|(k, _)| *k).collect();
                    format!("config.toml sets {}", keys.join(", "))
                }
            };
            self.notify(note);
            changed = true;
        }
        changed
    }

    /// Reloads `keys.toml` only (never touches `config.toml` or `mods/`).
    /// Returns `true` only when the keymap or config-error toast actually changed.
    pub fn reload_keys(&mut self) -> bool {
        let mut changed = false;
        match files::load_keys(&self.dir) {
            Ok(k) => {
                self.file_problems[PROB_KEYS].clear();
                if k != self.keymap {
                    self.set_keymap(k);
                    changed = true;
                }
            }
            Err(e) => {
                self.file_problems[PROB_KEYS] = vec![e];
            }
        }
        changed |= self.sync_file_problem_toast(Some(PROB_KEYS));
        changed
    }

    /// Reloads `mods/*.luau` only (never touches `config.toml` or `keys.toml`).
    /// Returns `true` only when loaded mods or mod problems changed.
    pub fn reload_mods(&mut self) -> bool {
        let prev_cmds = self.mod_commands.clone();
        let prev_probs = self.file_problems[PROB_MODS].clone();
        if self.config().mods.enabled {
            let loaded = Mods::load(&self.dir.join("mods"));
            self.file_problems[PROB_MODS] = loaded.problems.clone();
            self.mods = loaded;
        } else {
            self.file_problems[PROB_MODS].clear();
            self.mods = Mods::default();
        }
        self.mod_commands = self.mods.commands();
        let mut changed = self.mod_commands != prev_cmds || self.file_problems[PROB_MODS] != prev_probs;
        changed |= self.sync_file_problem_toast(Some(PROB_MODS));
        changed
    }

    /// Reloads `config.toml`, `keys.toml`, and `mods/` (used by tests via `reload_files = true`).
    /// Each subsystem is independent; returns `true` only when something actually changed.
    pub fn reload(&mut self) -> bool {
        let c = self.reload_config();
        let k = self.reload_keys();
        let m = self.reload_mods();
        c || k || m
    }

    /// Keeps the `ToastSource::Config` error pill in sync with the combined file problems across
    /// `config.toml`, `keys.toml`, and `mods/`. Returns `false` (0 redraws) when the exact same
    /// pill is already visible on screen; re-raises it when problems change, when the reloaded
    /// file itself is still broken, or when another toast displaced it without the user closing it.
    fn sync_file_problem_toast(&mut self, reloaded_slot: Option<usize>) -> bool {
        let problems: Vec<String> = self.file_problems.iter().flatten().cloned().collect();
        let Some(msg) = format_file_problems(&problems) else {
            self.last_file_problems.clear();
            self.file_problem_dismissed = false;
            if self.toast.clear_source(lointain_core::toast::ToastSource::Config) {
                self.toast_last_clock = None;
                self.toast_measured_size = None;
                return true;
            }
            return false;
        };
        let same_pill_visible = self.toast.active().is_some_and(|t| {
            t.is_persistent()
                && t.source == lointain_core::toast::ToastSource::Config
                && t.message == msg
        });
        if same_pill_visible {
            self.last_file_problems = problems;
            self.file_problem_dismissed = false;
            return false;
        }
        let reloaded_is_broken = reloaded_slot.is_some_and(|slot| !self.file_problems[slot].is_empty());
        let problems_changed = problems != self.last_file_problems;
        if problems_changed || reloaded_is_broken || !self.file_problem_dismissed {
            self.last_file_problems = problems.clone();
            self.file_problem_dismissed = false;
            self.warn_all(&problems);
            return true;
        }
        false
    }
}

// ---- Tests -------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_apply_setting_runs_strictly_fifo_after_outer_change_finishes() {
        let mut s = State::demo();
        let mut order: Vec<String> = Vec::new();
        let changed = s
            .apply_setting_with_hook(
                SettingChange::Set { key: "transparency", value: TomlValue::Str("low".into()) },
                &mut |st: &mut State, fact: &SettingFact| {
                    order.push(format!("fact:{fact:?}"));
                    if *fact == SettingFact::ValueChanged("transparency") {
                        // Queue two nested changes during the outer reaction: neither executes until
                        // the outer reaction returns, and then they drain in FIFO order.
                        let nested_1 = st.apply_setting(SettingChange::Set { key: "icon_labels", value: TomlValue::Bool(true) }).unwrap();
                        let nested_2 = st.apply_setting(SettingChange::Set { key: "restore_session", value: TomlValue::Bool(false) }).unwrap();
                        assert!(!nested_1 && !nested_2, "nested calls enqueue without re-entering");
                        assert!(!st.config().icon_labels, "nested change 1 has not mutated state mid-outer-reaction");
                        assert!(st.config().restore_session, "nested change 2 has not mutated state mid-outer-reaction");
                        order.push("outer-done".into());
                    }
                },
            )
            .unwrap();

        assert!(changed);
        assert_eq!(s.config().transparency, "low");
        assert!(s.config().icon_labels);
        assert!(!s.config().restore_session);
        assert_eq!(
            order,
            vec![
                "fact:ValueChanged(\"transparency\")",
                "outer-done",
                "fact:ValueChanged(\"icon_labels\")",
                "fact:ValueChanged(\"restore_session\")",
            ]
        );
    }

    #[test]
    fn sidebar_visible_never_moves_live_sidebar_on_set_or_reload() {
        let dir = std::env::temp_dir().join(format!("lointain-sidebar-visible-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        files::ensure_defaults(&dir);

        let mut s = State::demo();
        s.dir = dir.clone();
        assert!(s.sidebar && s.config().sidebar.visible);

        // Via SettingChange::Set
        assert!(s.set_setting("sidebar.visible", TomlValue::Bool(false)).unwrap());
        assert!(!s.config().sidebar.visible);
        assert!(s.sidebar, "Set must not hide live sidebar");

        // Via config.toml reload back to true while live sidebar is hidden with ⌘S
        s.sidebar = false;
        let cfg_path = dir.join("config.toml");
        let src = std::fs::read_to_string(&cfg_path).unwrap();
        assert!(src.contains("visible = true"));
        assert!(s.reload_config());
        assert!(s.config().sidebar.visible);
        assert!(!s.sidebar, "Reload must not move live sidebar");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn noop_config_reload_returns_false_and_leaves_keys_and_mods_untouched() {
        let dir = std::env::temp_dir().join(format!("lointain-noop-reload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        files::ensure_defaults(&dir);
        // Write a broken keys.toml so we can verify reload_config never reads keys.toml.
        std::fs::write(dir.join("keys.toml"), "\"not.a.command\" = \"cmd+k\"\n").unwrap();

        let mut s = State::demo();
        s.dir = dir.clone();
        // Config on disk matches Config::default(): reload_config is a pure no-op and ignores keys.toml.
        assert!(!s.reload_config(), "identical config.toml must cause no redraw");
        assert!(s.toast.active().is_none(), "reload_config must not read keys.toml");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_only_config_keeps_live_setting_across_keys_mods_and_config_reloads() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir = std::env::temp_dir().join(format!("lointain-ro-config-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            files::ensure_defaults(&dir);
            let cfg_path = dir.join("config.toml");
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o444)).unwrap();

            let mut s = State::demo();
            s.dir = dir.clone();
            // Change transparency live: save fails because config.toml is read-only.
            crate::settings::set_transparency(&mut s, "high");
            assert_eq!(s.config().transparency, "high");
            assert!(s.settings.feedback.as_ref().is_some_and(|f| f.is_err), "save failure reported");

            // Edit keys.toml and reload keys: live transparency must stay "high".
            std::fs::write(dir.join("keys.toml"), "\"sidebar.toggle\" = \"cmd+b\"\n").unwrap();
            assert!(s.reload_keys());
            assert_eq!(s.keymap.hint("sidebar.toggle"), "⌘B");
            assert_eq!(s.config().transparency, "high", "keys reload must not undo live setting");

            // Edit mods/ and reload mods: live transparency must stay "high".
            std::fs::write(dir.join("mods/hello.luau"), "lointain.command({ id = \"hi\", title = \"Hi\", keywords = \"hi\" }, function() end)\n").unwrap();
            assert!(s.reload_mods());
            assert_eq!(s.config().transparency, "high", "mods reload must not undo live setting");

            // Even a spurious config reload while the read-only file is untouched keeps "high".
            assert!(!s.reload_config());
            assert_eq!(s.config().transparency, "high", "untouched read-only config must not undo live setting");

            // Once the person makes config.toml writable and edits it deliberately, reload applies it.
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o644)).unwrap();
            let text = std::fs::read_to_string(&cfg_path).unwrap().replace("transparency = \"medium\"", "transparency = \"low\"");
            std::fs::write(&cfg_path, text).unwrap();
            assert!(s.reload_config());
            assert_eq!(s.config().transparency, "low");

            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn toggle_pin_reports_save_error_on_read_only_config_and_keeps_live_pin() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir = std::env::temp_dir().join(format!("lointain-ro-pin-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            files::ensure_defaults(&dir);
            let cfg_path = dir.join("config.toml");
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o444)).unwrap();

            let mut s = State::demo();
            s.dir = dir.clone();
            let ext_id = "a".repeat(32);
            s.extensions = vec![crate::extensions::Extension {
                id: ext_id.clone(),
                name: "Demo".into(),
                page: Some("popup.html".into()),
                popup: true,
                icon: None,
            }];
            // Pin ext_id from cleared state on read-only config.toml -> save fails and warns via
            // pill with OpenConfig when outside Settings, and via Settings banner inside Settings.
            s.ext_manager.pins_cleared = true;
            let pinned = crate::ext_manager::toggle_pin(&mut s, &ext_id);
            assert!(pinned);
            assert_eq!(s.config().sidebar.pinned_extensions, vec![ext_id.clone()]);
            assert!(
                s.toast.active().is_some_and(|t| {
                    t.is_persistent()
                        && t.message.starts_with("Not saved yet.")
                        && t.action == Some(lointain_core::toast::ToastAction::OpenConfig)
                }),
                "dock toggle_pin must surface save error with OpenConfig: {:?}",
                s.toast.active()
            );

            // Unrelated keys.toml reload must not undo the live pin.
            std::fs::write(dir.join("keys.toml"), "\"sidebar.toggle\" = \"cmd+b\"\n").unwrap();
            assert!(s.reload_keys());
            assert_eq!(s.config().sidebar.pinned_extensions, vec![ext_id.clone()]);

            // Inside Settings, a failed pin save reports through the Settings top banner (F6), not a floating pill.
            s.dismiss_toast();
            s.open_settings_section(crate::settings::Section::Extensions);
            let ext_id2 = "b".repeat(32);
            s.extensions.push(crate::extensions::Extension {
                id: ext_id2.clone(),
                name: "Demo2".into(),
                page: Some("popup.html".into()),
                popup: true,
                icon: None,
            });
            assert!(crate::ext_manager::toggle_pin(&mut s, &ext_id2));
            assert!(s.toast.active().is_none(), "pin inside Settings must not float a toast pill");
            assert!(
                s.settings.feedback.as_ref().is_some_and(|f| f.is_err && f.msg.starts_with("Not saved yet.")),
                "pin inside Settings must report through the Settings banner: {:?}",
                s.settings.feedback
            );

            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o644)).unwrap();
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn reselecting_same_agent_program_clears_standins_from_settings_and_bar() {
        use lointain_core::agent_row::Provider;
        let mut s = State::demo();
        let sp = s.b.active_space;
        let fid = s.b.create_agent_folder(sp, "Check", "claude").unwrap();
        crate::agent_task::set_stand_in_for_test(&mut s, fid, Provider::Codex);
        assert_eq!(crate::agent_task::agent_for_test(&s, fid), Provider::Codex);

        // Re-picking "claude" (already the active program) from Settings clears stand-ins.
        crate::settings::set_agent_program(&mut s, "claude");
        assert_eq!(crate::agent_task::agent_for_test(&s, fid), Provider::Claude, "Settings re-pick must clear stand-ins");

        // Re-picking "claude" from the command bar does the exact same thing.
        crate::agent_task::set_stand_in_for_test(&mut s, fid, Provider::Codex);
        assert_eq!(crate::agent_task::agent_for_test(&s, fid), Provider::Codex);
        crate::settings::apply_config_from_bar(&mut s, "agents.program", "claude").unwrap();
        assert_eq!(crate::agent_task::agent_for_test(&s, fid), Provider::Claude, "Command bar re-pick must clear stand-ins");
    }

    // ---- Route parity & regression tests -------------------------------------------------------

    /// Every offered setting produces the exact same `Config`, `Theme`, Chromium `Command`s,
    /// `Host` calls, live `sidebar` visibility, and loaded `mod_commands` across Settings UI,
    /// Command Bar, and `config.toml` reload.
    #[test]
    fn every_offered_setting_matches_across_settings_bar_and_reload() {
        use lointain_core::config_edit::set_config_key;
        use lointain_core::settings::{find, offered, parse_assignment};
        use lointain_engine::seam::{Replay, Step};
        use rune::{App, Env};

        let root = std::env::temp_dir().join(format!("lointain-route-parity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dl_dir = root.join("downloads-alt");
        let ext_dir = root.join("unpacked-ext");
        std::fs::create_dir_all(&dl_dir).unwrap();
        std::fs::create_dir_all(&ext_dir).unwrap();
        std::fs::write(ext_dir.join("manifest.json"), r#"{"name":"ParityExt","manifest_version":3,"version":"1.0"}"#).unwrap();

        let dl_str = dl_dir.to_string_lossy().into_owned();
        let ext_str = ext_dir.to_string_lossy().into_owned();
        let pin_id = "b".repeat(32);

        let fresh = |tag: &str, key: &str| {
            let dir = root.join(format!("{tag}-{}", key.replace('.', "_")));
            let _ = std::fs::remove_dir_all(&dir);
            files::ensure_defaults(&dir);
            std::fs::write(
                dir.join("mods/sample.luau"),
                "lointain.command({ id = \"sample\", title = \"Sample\", keywords = \"sample\" }, function() end)\n",
            )
            .unwrap();
            let (engine, replay) = Replay::shared(vec![Step::Got(lointain_engine::Event::Ready)]);
            let loaded_mods = Mods::load(&dir.join("mods"));
            let mut s = State::with(
                dir.clone(),
                Config::default(),
                lointain_core::theme::Theme::default_theme(),
                lointain_core::Browser::first_run(&Config::default().spaces),
                vec![],
                loaded_mods,
                engine,
            );
            s.engine_live = true;
            s.extensions = vec![crate::extensions::Extension {
                id: pin_id.clone(),
                name: "PinDemo".into(),
                page: Some("popup.html".into()),
                popup: true,
                icon: None,
            }];
            // Drain Ready so only commands/host calls from the setting change itself are compared.
            let _ = s.engine.take_events();
            replay.borrow_mut().sent.clear();
            replay.borrow_mut().host.clear();
            (s, replay, dir)
        };

        let cases: Vec<(&'static str, String)> = vec![
            ("downloads.folder", dl_str.clone()),
            ("downloads.sidebar", "false".into()),
            ("downloads.preview_pdfs", "false".into()),
            ("history.keep_days", "90".into()),
            ("transparency", "high".into()),
            ("pages.scheme", "dark".into()),
            ("icon_labels", "true".into()),
            ("sidebar.side", "right".into()),
            ("sidebar.visible", "false".into()),
            ("search.name", "Kagi".into()),
            ("search.url", "https://kagi.com/search?q={}".into()),
            ("search.suggest", "off".into()),
            ("restore_session", "false".into()),
            ("tabs.sleep_after", "60".into()),
            ("tabs.max_awake", "5".into()),
            ("shelf.keep_days", "90".into()),
            ("sidebar.swipe_spaces", "false".into()),
            ("spaces", "Personal, Work, Lab".into()),
            ("agents.ask", "false".into()),
            ("agents.program", "codex".into()),
            ("sidebar.extensions", "false".into()),
            ("sidebar.extension_open", "tab".into()),
            ("sidebar.popup", "left".into()),
            ("sidebar.pinned_extensions", pin_id.clone()),
            ("extensions", ext_str.clone()),
            ("mods.enabled", "false".into()),
        ];

        let offered_keys: Vec<&'static str> = offered().map(|s| s.key).collect();
        let case_keys: Vec<&'static str> = cases.iter().map(|(k, _)| *k).collect();
        assert_eq!(case_keys, offered_keys, "parity test must cover every offered setting");

        for (key, raw) in &cases {
            // 1. Settings UI route
            let (mut s_ui, r_ui, _) = fresh("ui", key);
            match *key {
                "downloads.folder" => {
                    s_ui.settings.downloads_folder = rune::TextEdit::new(raw);
                    crate::settings::apply_downloads_folder(&mut s_ui);
                }
                "downloads.sidebar" => crate::settings::toggle_downloads_sidebar(&mut s_ui),
                "downloads.preview_pdfs" => crate::settings::toggle_preview_pdfs(&mut s_ui),
                "history.keep_days" => crate::settings::set_keep_history(&mut s_ui, 90),
                "transparency" => crate::settings::set_transparency(&mut s_ui, raw),
                "pages.scheme" => crate::settings::set_page_scheme(&mut s_ui, raw),
                "icon_labels" => crate::settings::toggle_icon_labels(&mut s_ui),
                "sidebar.side" => crate::settings::set_sidebar_side(&mut s_ui, raw),
                "sidebar.visible" => crate::settings::toggle_sidebar_visible(&mut s_ui),
                "search.name" => {
                    s_ui.settings.search_name = rune::TextEdit::new(raw);
                    crate::settings::save_field(&mut s_ui, &crate::settings::FeedbackField::SearchName);
                }
                "search.url" => {
                    s_ui.settings.search_url = rune::TextEdit::new(raw);
                    crate::settings::save_field(&mut s_ui, &crate::settings::FeedbackField::SearchUrl);
                }
                "search.suggest" => crate::settings::set_search_suggest_mode(&mut s_ui, raw),
                "restore_session" => crate::settings::toggle_restore_session(&mut s_ui),
                "tabs.sleep_after" => crate::settings::set_sleep_after(&mut s_ui, 60),
                "tabs.max_awake" => crate::settings::set_max_awake(&mut s_ui, 5),
                "shelf.keep_days" => crate::settings::set_keep_days(&mut s_ui, 90),
                "sidebar.swipe_spaces" => crate::settings::toggle_swipe_spaces(&mut s_ui),
                "spaces" => {
                    s_ui.settings.new_space_name = rune::TextEdit::new("Lab");
                    crate::settings::add_default_space(&mut s_ui);
                }
                "agents.ask" => crate::settings::toggle_ask_agent(&mut s_ui),
                "agents.program" => crate::settings::set_agent_program(&mut s_ui, raw),
                "sidebar.extensions" => crate::settings::toggle_sidebar_extensions(&mut s_ui),
                "sidebar.extension_open" => crate::settings::set_sidebar_extension_open(&mut s_ui, raw),
                "sidebar.popup" => crate::settings::set_sidebar_popup(&mut s_ui, raw),
                "sidebar.pinned_extensions" => {
                    s_ui.ext_manager.pins_cleared = true;
                    assert!(crate::ext_manager::toggle_pin(&mut s_ui, raw));
                }
                "extensions" => {
                    crate::ext_manager::add_unpacked(&mut s_ui, raw).unwrap();
                }
                "mods.enabled" => crate::settings::toggle_mods_enabled(&mut s_ui),
                other => unreachable!("unhandled offered setting {other}"),
            }

            // 2. Command bar route
            let (mut s_bar, r_bar, _) = fresh("bar", key);
            crate::settings::apply_config_from_bar(&mut s_bar, key, raw).unwrap_or_else(|e| panic!("bar {key}={raw}: {e}"));

            // 3. File reload route (config.toml edited on disk -> reload_config)
            let (mut s_file, r_file, dir_file) = fresh("file", key);
            let (spec, tv) = parse_assignment(key, raw).unwrap();
            let cfg_path = dir_file.join("config.toml");
            let updated = set_config_key(&std::fs::read_to_string(&cfg_path).unwrap(), spec.table, spec.field, &tv);
            std::fs::write(&cfg_path, updated).unwrap();
            assert!(s_file.reload_config(), "{key}: reload_config must report changed");

            // All three routes must end with identical Config, full Theme, Commands, Host calls,
            // sidebar, dock_extensions, and mod_commands!
            assert_eq!(s_ui.config(), s_bar.config(), "{key}: Config differs (Settings vs Bar)");
            assert_eq!(s_ui.config(), s_file.config(), "{key}: Config differs (Settings vs Reload)");
            assert_eq!(s_ui.theme, s_bar.theme, "{key}: Theme differs (Settings vs Bar)");
            assert_eq!(s_ui.theme, s_file.theme, "{key}: Theme differs (Settings vs Reload)");
            assert_eq!(r_ui.borrow().sent, r_bar.borrow().sent, "{key}: Commands differ (Settings vs Bar)");
            assert_eq!(r_ui.borrow().sent, r_file.borrow().sent, "{key}: Commands differ (Settings vs Reload)");
            assert_eq!(r_ui.borrow().host, r_bar.borrow().host, "{key}: Host calls differ (Settings vs Bar)");
            assert_eq!(r_ui.borrow().host, r_file.borrow().host, "{key}: Host calls differ (Settings vs Reload)");
            assert_eq!(s_ui.sidebar, s_bar.sidebar, "{key}: live sidebar differs (Settings vs Bar)");
            assert_eq!(s_ui.sidebar, s_file.sidebar, "{key}: live sidebar differs (Settings vs Reload)");
            let dock_ids = |s: &State| -> Vec<String> { crate::extensions::dock_extensions(s).into_iter().map(|e| e.id.clone()).collect() };
            assert_eq!(dock_ids(&s_ui), dock_ids(&s_bar), "{key}: dock_extensions differ (Settings vs Bar)");
            assert_eq!(dock_ids(&s_ui), dock_ids(&s_file), "{key}: dock_extensions differ (Settings vs Reload)");
            assert_eq!(s_ui.mod_commands, s_bar.mod_commands, "{key}: mod_commands differ (Settings vs Bar)");
            assert_eq!(s_ui.mod_commands, s_file.mod_commands, "{key}: mod_commands differ (Settings vs Reload)");

            // Positive side-effect checks so dropping a reaction across all routes cannot hide behind equality.
            match *key {
                "downloads.folder" => {
                    assert_eq!(r_ui.borrow().host, vec![Host::DownloadDir(dl_dir.clone())], "downloads.folder must emit Host::DownloadDir");
                }
                "sidebar.popup" => {
                    assert_eq!(r_ui.borrow().host, vec![Host::PopoverLeft(true)], "sidebar.popup must emit Host::PopoverLeft(true)");
                }
                "pages.scheme" => {
                    assert!(s_ui.theme.dark(), "pages.scheme=dark must switch theme to dark");
                    assert!(
                        r_ui.borrow().sent.contains(&lointain_engine::Command::SetColorScheme(Some(true))),
                        "pages.scheme=dark must emit Command::SetColorScheme(Some(true))"
                    );
                }
                "mods.enabled" => {
                    assert!(s_ui.mod_commands.is_empty(), "mods.enabled=false must clear mod commands");
                }
                "sidebar.visible" => {
                    assert!(s_ui.sidebar, "sidebar.visible=false must not hide the live sidebar");
                }
                _ => {}
            }

            // A subsequent no-op reload_config after saving returns false and sends nothing more.
            let sent_before = r_file.borrow().sent.len();
            let host_before = r_file.borrow().host.len();
            assert!(!s_file.reload_config(), "{key}: second identical reload_config must be a no-op");
            assert_eq!(r_file.borrow().sent.len(), sent_before, "{key}: no-op reload sent commands");
            assert_eq!(r_file.borrow().host.len(), host_before, "{key}: no-op reload sent host calls");
            assert!(find(key).is_some());
        }

        // Also check poll_inner causes 0 redraws when a reload fires on unchanged files
        // (uses per-state `reload_files` rather than process-global `CONFIG_CHANGED` so parallel
        // tests in this binary never steal the signal).
        let (s_poll, _, _) = fresh("poll", "noop");
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(s_poll));
        let mut rt = App::new(crate::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        let redraws_before = crate::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws));
        rt.state.reload_files = true;
        rt.frame(1.0 / 60.0);
        let redraws_after = crate::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws));
        assert_eq!(redraws_after, redraws_before, "no-op reload in poll_inner must cause 0 redraws");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// F1 (R1, R7, CLI edit) + M1/M2/M3/M14/M17: unsaved live edits from every save route survive
    /// `reload_config`, survive fixing a typo or another key changing on disk, flush on the next
    /// successful save, and yield only when disk deliberately sets that key to another value.
    #[test]
    fn unsaved_edits_survive_reloads_and_flush_on_next_save_across_all_routes() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let root = std::env::temp_dir().join(format!("lointain-unsaved-all-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);

            let make_state = |tag: &str| {
                let dir = root.join(tag);
                files::ensure_defaults(&dir);
                let mut s = State::with(
                    dir.clone(),
                    Config::default(),
                    lointain_core::theme::Theme::default_theme(),
                    lointain_core::Browser::first_run(&Config::default().spaces),
                    vec![],
                    Mods::default(),
                    Box::new(lointain_engine::seam::Replay::new(vec![])),
                );
                s.extensions = vec![crate::extensions::Extension {
                    id: "c".repeat(32),
                    name: "PinExt".into(),
                    page: Some("popup.html".into()),
                    popup: true,
                    icon: None,
                }];
                (s, dir)
            };

            // R1: read-only -> transparency=high fails -> chmod 644 -> toggle icon_labels succeeds
            // -> flush writes BOTH keys -> reload_config keeps transparency="high" and returns false!
            let (mut s, dir) = make_state("r1");
            let cfg_path = dir.join("config.toml");
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o444)).unwrap();
            crate::settings::set_transparency(&mut s, "high");
            assert_eq!(s.config().transparency, "high");
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o644)).unwrap();
            crate::settings::toggle_icon_labels(&mut s);
            assert!(s.config().icon_labels);
            let disk_after = Config::parse(&std::fs::read_to_string(&cfg_path).unwrap()).unwrap();
            assert_eq!(disk_after.transparency, "high", "pending unsaved edit must flush with next save");
            assert!(disk_after.icon_labels);
            assert!(!s.reload_config(), "reloading our own flushed write is a no-op");
            assert_eq!(s.config().transparency, "high");

            // R7 + Round 2 F1 (Q1): config.toml has a syntax typo -> transparency=high fails ->
            // user fixes typo -> reload_config keeps transparency="high", flushes it to disk right
            // away, clears the stale red banner, and next launch sees "high"!
            let (mut s, dir) = make_state("r7");
            let cfg_path = dir.join("config.toml");
            let clean_src = std::fs::read_to_string(&cfg_path).unwrap();
            std::fs::write(&cfg_path, format!("broken = = =\n{clean_src}")).unwrap();
            crate::settings::set_transparency(&mut s, "high");
            assert_eq!(s.config().transparency, "high");
            assert!(s.settings.feedback.as_ref().is_some_and(|f| f.is_err && f.msg.starts_with("Not saved yet.")));
            std::fs::write(&cfg_path, &clean_src).unwrap();
            assert!(s.reload_config());
            assert_eq!(s.config().transparency, "high", "fixing typo must not undo unsaved live setting");
            assert!(s.unsaved_config_edits.is_empty(), "fixing typo must flush waiting unsaved edits");
            assert!(
                s.settings.feedback.as_ref().is_some_and(|f| !f.is_err),
                "flushing waiting edits must clear the stale red banner: {:?}",
                s.settings.feedback
            );
            let on_disk = Config::parse(&std::fs::read_to_string(&cfg_path).unwrap()).unwrap();
            assert_eq!(on_disk.transparency, "high", "next launch must see flushed setting on disk");
            assert!(!s.reload_config(), "reloading flushed write is a no-op");

            // Round 2 F1 (Q1b): read-only -> toggle icon_labels fails -> chmod 644 -> flush on quit
            // writes icon_labels=true to disk for next launch.
            let (mut s, dir) = make_state("q1b");
            let cfg_path = dir.join("config.toml");
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o444)).unwrap();
            crate::settings::toggle_icon_labels(&mut s);
            assert!(s.config().icon_labels && !s.unsaved_config_edits.is_empty());
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert!(s.flush_unsaved_config_edits());
            assert!(s.unsaved_config_edits.is_empty());
            let on_disk = Config::parse(&std::fs::read_to_string(&cfg_path).unwrap()).unwrap();
            assert!(on_disk.icon_labels, "on_quit flush must persist waiting edits");

            // Fix 2: a failed write ALWAYS reports AppliedLiveSaveFailed and keeps the choice
            // waiting even when it equals the live value (e.g. broken file has transparency="low",
            // launch falls back to default "medium", user picks "medium" in Settings).
            let (_unused_f2, dir) = make_state("fix2-same-as-live");
            let cfg_path = dir.join("config.toml");
            let low_src_f2 = lointain_core::config_edit::set_config_key(
                &std::fs::read_to_string(&cfg_path).unwrap(),
                None,
                "transparency",
                &TomlValue::Str("low".into()),
            );
            std::fs::write(&cfg_path, format!("broken = = =\n{low_src_f2}")).unwrap();
            let loaded_f2 = files::load(&dir);
            assert!(!loaded_f2.config_ok);
            let mut s = State::with(
                dir.clone(),
                loaded_f2.config,
                lointain_core::theme::Theme::default_theme(),
                lointain_core::Browser::first_run(&Config::default().spaces),
                vec![],
                Mods::default(),
                Box::new(lointain_engine::seam::Replay::new(vec![])),
            );
            s.seed_config_load(loaded_f2.config_ok, loaded_f2.rejected_keys.clone());
            s.seed_file_problems(loaded_f2.problems.clone(), vec![], vec![]);
            assert_eq!(s.config().transparency, "medium");
            crate::settings::set_transparency(&mut s, "medium");
            assert!(
                s.settings.feedback.as_ref().is_some_and(|f| f.is_err && f.msg.starts_with("Not saved yet.")),
                "Fix 2: failed save must never report success when chosen value equals live value: {:?}",
                s.settings.feedback
            );
            assert!(
                s.unsaved_config_edits.iter().any(|e| e.key == "transparency" && e.value == TomlValue::Str("medium".into())),
                "Fix 2: failed save must keep choice waiting even when equal to live value"
            );
            // Fixing the typo must keep the person's choice ("medium") and write it to disk, not revert to "low".
            std::fs::write(&cfg_path, &low_src_f2).unwrap();
            assert!(s.reload_config());
            assert_eq!(s.config().transparency, "medium", "Fix 2: fixing typo must not bring back low");
            let disk_f2 = Config::parse(&std::fs::read_to_string(&cfg_path).unwrap()).unwrap();
            assert_eq!(disk_f2.transparency, "medium", "Fix 2: disk must be updated to medium after typo fix");

            // Also verify command bar route fails & queues waiting edit when write fails on same-as-live value.
            let (mut s_bar_ro, dir_bar_ro) = make_state("fix2-bar-same");
            let cfg_bar_ro = dir_bar_ro.join("config.toml");
            std::fs::set_permissions(&cfg_bar_ro, std::fs::Permissions::from_mode(0o444)).unwrap();
            assert!(
                crate::settings::apply_config_from_bar(&mut s_bar_ro, "transparency", "medium").is_err(),
                "Fix 2: bar route must report save failure even when value equals live value"
            );
            assert!(!s_bar_ro.unsaved_config_edits.is_empty());
            std::fs::set_permissions(&cfg_bar_ro, std::fs::Permissions::from_mode(0o644)).unwrap();

            // Fix 3a (typo at launch -> unknown base -> person's choice wins over hidden file value):
            // config.toml has a typo + transparency="low" at launch; user picks "high" -> fails ->
            // user fixes typo -> "high" wins and is written to disk!
            let (_unused, dir_f3a) = make_state("fix3-typo-launch");
            let cfg_f3a = dir_f3a.join("config.toml");
            let low_src_f3a = lointain_core::config_edit::set_config_key(
                &std::fs::read_to_string(&cfg_f3a).unwrap(),
                None,
                "transparency",
                &TomlValue::Str("low".into()),
            );
            std::fs::write(&cfg_f3a, format!("broken = = =\n{low_src_f3a}")).unwrap();
            let loaded_f3a = files::load(&dir_f3a);
            assert!(!loaded_f3a.config_ok);
            let mut s_f3a = State::with(
                dir_f3a.clone(),
                loaded_f3a.config,
                lointain_core::theme::Theme::default_theme(),
                lointain_core::Browser::first_run(&Config::default().spaces),
                vec![],
                Mods::default(),
                Box::new(lointain_engine::seam::Replay::new(vec![])),
            );
            s_f3a.seed_config_load(loaded_f3a.config_ok, loaded_f3a.rejected_keys.clone());
            s_f3a.seed_file_problems(loaded_f3a.problems.clone(), vec![], vec![]);
            crate::settings::set_transparency(&mut s_f3a, "high");
            assert!(s_f3a.settings.feedback.as_ref().is_some_and(|f| f.is_err && f.msg.starts_with("Not saved yet.")));
            std::fs::write(&cfg_f3a, &low_src_f3a).unwrap();
            assert!(s_f3a.reload_config());
            assert_eq!(s_f3a.config().transparency, "high", "Fix 3a: person's choice must win after typo at launch");
            let disk_f3a = Config::parse(&std::fs::read_to_string(&cfg_f3a).unwrap()).unwrap();
            assert_eq!(disk_f3a.transparency, "high", "Fix 3a: winning choice must be written to disk");

            // Fix 3b (key refused at launch -> unknown base for that key -> person's choice wins):
            // `pages.scheme = "bogus"` parses cleanly in Config::parse (`config_ok = true`) and is
            // refused by per-key validation (`rejected_keys = ["pages.scheme"]`, fallback "system").
            // User picks "dark" while read-only, then disk is repaired to "light" -> "dark" wins!
            let (_unused2, dir_f3b) = make_state("fix3-refused-key-launch");
            let cfg_f3b = dir_f3b.join("config.toml");
            let base_f3b = std::fs::read_to_string(&cfg_f3b).unwrap();
            let bogus_f3b = lointain_core::config_edit::set_config_key(&base_f3b, Some("pages"), "scheme", &TomlValue::Str("bogus".into()));
            std::fs::write(&cfg_f3b, &bogus_f3b).unwrap();
            let loaded_f3b = files::load(&dir_f3b);
            assert!(loaded_f3b.config_ok);
            assert_eq!(loaded_f3b.rejected_keys, vec!["pages.scheme"]);
            assert_eq!(loaded_f3b.config.pages.scheme, "system");
            let mut s_f3b = State::with(
                dir_f3b.clone(),
                loaded_f3b.config,
                lointain_core::theme::Theme::default_theme(),
                lointain_core::Browser::first_run(&Config::default().spaces),
                vec![],
                Mods::default(),
                Box::new(lointain_engine::seam::Replay::new(vec![])),
            );
            s_f3b.seed_config_load(loaded_f3b.config_ok, loaded_f3b.rejected_keys.clone());
            s_f3b.seed_file_problems(loaded_f3b.problems.clone(), vec![], vec![]);
            std::fs::set_permissions(&cfg_f3b, std::fs::Permissions::from_mode(0o444)).unwrap();
            crate::settings::set_page_scheme(&mut s_f3b, "dark");
            std::fs::set_permissions(&cfg_f3b, std::fs::Permissions::from_mode(0o644)).unwrap();
            let light_f3b = lointain_core::config_edit::set_config_key(&base_f3b, Some("pages"), "scheme", &TomlValue::Str("light".into()));
            std::fs::write(&cfg_f3b, &light_f3b).unwrap();
            assert!(s_f3b.reload_config());
            assert_eq!(s_f3b.config().pages.scheme, "dark", "Fix 3b: person's choice must win for key refused at launch");
            let disk_f3b = Config::parse(&std::fs::read_to_string(&cfg_f3b).unwrap()).unwrap();
            assert_eq!(disk_f3b.pages.scheme, "dark", "Fix 3b: winning choice must be written to disk");

            // Known-base case (Round 2 F8 / Q4): file WAS read fine at launch ("medium"), then
            // became broken with transparency="low"; user picks "high" in Settings, then fixes
            // typo -> disk's deliberate "low" still wins and notifies the user!
            let (mut s, dir) = make_state("q4");
            let cfg_path = dir.join("config.toml");
            let low_src = lointain_core::config_edit::set_config_key(
                &std::fs::read_to_string(&cfg_path).unwrap(),
                None,
                "transparency",
                &TomlValue::Str("low".into()),
            );
            std::fs::write(&cfg_path, format!("broken = = =\n{low_src}")).unwrap();
            crate::settings::set_transparency(&mut s, "high");
            std::fs::write(&cfg_path, &low_src).unwrap();
            assert!(s.reload_config());
            assert_eq!(s.config().transparency, "low");
            assert!(s.toast.active().is_some_and(|t| t.message.contains("transparency")));

            // Round 2 B7: add_unpacked flushes pending unsaved edits when config.toml becomes writable.
            let (mut s, dir) = make_state("b7");
            let cfg_path = dir.join("config.toml");
            let ext_dir = dir.join("my-ext");
            std::fs::create_dir_all(&ext_dir).unwrap();
            std::fs::write(ext_dir.join("manifest.json"), r#"{"name":"FlushExt","manifest_version":3,"version":"1.0"}"#).unwrap();
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o444)).unwrap();
            crate::settings::set_transparency(&mut s, "high");
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o644)).unwrap();
            crate::ext_manager::add_unpacked(&mut s, &ext_dir.to_string_lossy()).unwrap();
            let on_disk = Config::parse(&std::fs::read_to_string(&cfg_path).unwrap()).unwrap();
            assert_eq!(on_disk.transparency, "high", "add_unpacked must flush pending unsaved edits");

            // Unrelated external/CLI edit to another key while config.toml is read-only/unwritable
            // via reload_config preserves waiting edits (tested with read-only file that changes another key).
            let (mut s, dir) = make_state("cli-ro");
            let cfg_path = dir.join("config.toml");
            let base_src = std::fs::read_to_string(&cfg_path).unwrap();
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o444)).unwrap();
            crate::settings::set_transparency(&mut s, "high");
            // Simulate external write of another key while file remains read-only to Settings.
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o644)).unwrap();
            let other_key = lointain_core::config_edit::set_config_key(&base_src, None, "icon_labels", &TomlValue::Bool(true));
            std::fs::write(&cfg_path, &other_key).unwrap();
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o444)).unwrap();
            assert!(s.reload_config());
            assert_eq!(s.config().transparency, "high");
            assert!(s.config().icon_labels);
            // Deliberate external edit to transparency="low" takes over.
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o644)).unwrap();
            let delib = lointain_core::config_edit::set_config_key(&other_key, None, "transparency", &TomlValue::Str("low".into()));
            std::fs::write(&cfg_path, &delib).unwrap();
            assert!(s.reload_config());
            assert_eq!(s.config().transparency, "low");

            // M1, M2, M3, M14: every other save route records unsaved edits on read-only config.toml
            // and survives reload_config()!
            // M1: toggle_pin
            let (mut s, dir) = make_state("m1");
            let cfg_path = dir.join("config.toml");
            let ext_id = "c".repeat(32);
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o444)).unwrap();
            s.ext_manager.pins_cleared = true;
            assert!(crate::ext_manager::toggle_pin(&mut s, &ext_id));
            assert!(!s.reload_config());
            assert_eq!(s.config().sidebar.pinned_extensions, vec![ext_id]);
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o644)).unwrap();

            // M2: apply_config_from_bar
            let (mut s, dir) = make_state("m2");
            let cfg_path = dir.join("config.toml");
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o444)).unwrap();
            assert!(crate::settings::apply_config_from_bar(&mut s, "transparency", "low").is_err());
            assert!(!s.reload_config());
            assert_eq!(s.config().transparency, "low");
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o644)).unwrap();

            // M3: appearance::set_transparency
            let (mut s, dir) = make_state("m3");
            let cfg_path = dir.join("config.toml");
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o444)).unwrap();
            crate::appearance::set_transparency(&mut s, "high");
            assert!(!s.reload_config());
            assert_eq!(s.config().transparency, "high");
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o644)).unwrap();

            // M14: batch save (select_search_preset)
            let (mut s, dir) = make_state("m14");
            let cfg_path = dir.join("config.toml");
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o444)).unwrap();
            crate::settings::select_search_preset(&mut s, "Kagi", "https://kagi.com/search?q={}");
            assert!(!s.reload_config());
            assert_eq!(s.config().search.name, "Kagi");
            assert_eq!(s.config().search.url, "https://kagi.com/search?q={}");
            std::fs::set_permissions(&cfg_path, std::fs::Permissions::from_mode(0o644)).unwrap();

            let _ = std::fs::remove_dir_all(&root);
        }
    }

    /// F2 (R2 & R2b) + F5 (R4): startup file problems stay visible when another file reloads,
    /// and a no-op reload while another file is broken returns `false` (0 redraws).
    #[test]
    fn startup_file_problems_persist_across_other_reloads_and_noop_causes_no_redraw() {
        let root = std::env::temp_dir().join(format!("lointain-file-probs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);

        // R2: broken config.toml at startup -> saving keys.toml must NOT clear the config pill.
        let dir1 = root.join("r2");
        files::ensure_defaults(&dir1);
        std::fs::write(dir1.join("config.toml"), "transparency = unquoted\n").unwrap();
        let loaded = files::load(&dir1);
        assert!(!loaded.config_ok && !loaded.problems.is_empty());
        let mut s = State::with(
            dir1.clone(),
            loaded.config,
            lointain_core::theme::Theme::default_theme(),
            lointain_core::Browser::first_run(&Config::default().spaces),
            vec![],
            Mods::default(),
            Box::new(lointain_engine::seam::Replay::new(vec![])),
        );
        s.seed_file_problems(loaded.problems.clone(), vec![], vec![]);
        s.warn_all(&loaded.problems);
        assert!(s.toast.active().is_some());
        std::fs::write(dir1.join("keys.toml"), "\"sidebar.toggle\" = \"cmd+b\"\n").unwrap();
        assert!(s.reload_keys());
        assert!(
            s.toast.active().is_some_and(|t| t.message.contains("config.toml")),
            "saving keys.toml must not clear startup config.toml error pill: {:?}",
            s.toast.active()
        );

        // R2b: broken mod at startup -> valid config.toml edit must NOT clear the mod pill.
        let dir2 = root.join("r2b");
        files::ensure_defaults(&dir2);
        std::fs::write(dir2.join("mods/bad.luau"), "function broken(").unwrap();
        let mods = Mods::load(&dir2.join("mods"));
        assert!(!mods.problems.is_empty());
        let mod_probs = mods.problems.clone();
        let mut s2 = State::with(
            dir2.clone(),
            Config::default(),
            lointain_core::theme::Theme::default_theme(),
            lointain_core::Browser::first_run(&Config::default().spaces),
            vec![],
            mods,
            Box::new(lointain_engine::seam::Replay::new(vec![])),
        );
        s2.warn_all(&mod_probs);
        let updated = lointain_core::config_edit::set_config_key(
            &std::fs::read_to_string(dir2.join("config.toml")).unwrap(),
            None,
            "icon_labels",
            &TomlValue::Bool(true),
        );
        std::fs::write(dir2.join("config.toml"), updated).unwrap();
        assert!(s2.reload_config());
        assert!(
            s2.toast.active().is_some_and(|t| t.message.contains("bad.luau")),
            "valid config.toml reload must not clear broken mod pill: {:?}",
            s2.toast.active()
        );

        // F5 (R4): broken keys.toml -> two no-op reload_config() calls both return false (0 redraws).
        let dir3 = root.join("r4");
        files::ensure_defaults(&dir3);
        std::fs::write(dir3.join("keys.toml"), "\"sidebar.toggle\" = [123\n").unwrap();
        let mut s3 = State::with(
            dir3.clone(),
            Config::default(),
            lointain_core::theme::Theme::default_theme(),
            lointain_core::Browser::first_run(&Config::default().spaces),
            vec![],
            Mods::default(),
            Box::new(lointain_engine::seam::Replay::new(vec![])),
        );
        assert!(s3.reload_keys());
        assert!(s3.toast.active().is_some());
        assert!(!s3.reload_config(), "first no-op config reload while keys.toml is broken must return false");
        assert!(!s3.reload_config(), "second no-op config reload while keys.toml is broken must return false");

        // Round 2 F2 (Q2): close pill, save the broken file again -> pill MUST return!
        assert!(s3.dismiss_toast());
        assert!(s3.toast.active().is_none());
        assert!(s3.reload_keys(), "re-saving still-broken keys.toml after dismiss must re-show pill");
        assert!(s3.toast.active().is_some_and(|t| t.message.contains("keys.toml")));

        // Round 2 F2 (Q3): another error takes the pill slot, user closes that error -> next reload
        // restores the broken file's pill!
        let dir4 = root.join("q3");
        files::ensure_defaults(&dir4);
        std::fs::write(dir4.join("config.toml"), "broken = = =\n").unwrap();
        let mut s4 = State::with(
            dir4.clone(),
            Config::default(),
            lointain_core::theme::Theme::default_theme(),
            lointain_core::Browser::first_run(&Config::default().spaces),
            vec![],
            Mods::default(),
            Box::new(lointain_engine::seam::Replay::new(vec![])),
        );
        assert!(s4.reload_config());
        assert!(s4.toast.active().is_some_and(|t| t.message.contains("config.toml")));
        // Another error replaces the pill slot; user dismisses that replacement pill.
        s4.warn_save_error("Not saved yet. config.toml has an error: extra `=`.");
        assert!(s4.dismiss_toast());
        assert!(s4.toast.active().is_none());
        assert!(s4.reload_keys(), "displaced config error pill must return after replacement is closed");
        assert!(
            s4.toast.active().is_some_and(|t| t.message.contains("config.toml:") && t.action == Some(lointain_core::toast::ToastAction::OpenConfig)),
            "expected config parse pill back: {:?}",
            s4.toast.active()
        );

        // Round 2 F3 (Q10): hand-edited invalid list (>48-char space name or duplicate pin) in
        // config.toml is rejected with a config error pill on reload rather than silently loaded.
        let dir5 = root.join("q10");
        files::ensure_defaults(&dir5);
        std::fs::write(
            dir5.join("config.toml"),
            "spaces = [\"Personal\", \"A space with a long descriptive name for my reading and research\"]\n",
        )
        .unwrap();
        let mut s5 = State::with(
            dir5.clone(),
            Config::default(),
            lointain_core::theme::Theme::default_theme(),
            lointain_core::Browser::first_run(&Config::default().spaces),
            vec![],
            Mods::default(),
            Box::new(lointain_engine::seam::Replay::new(vec![])),
        );
        assert!(s5.reload_config());
        assert_eq!(s5.config().spaces, Config::default().spaces, "invalid spaces list must not load live");
        assert!(s5.toast.active().is_some_and(|t| t.message.contains("48 characters")));

        let _ = std::fs::remove_dir_all(&root);
    }

    /// F3 (R3): after unpinning the last extension in Settings, pinning it again via Settings,
    /// command bar, or config.toml reload yields the exact same non-empty dock.
    #[test]
    fn repinning_after_clearing_pins_matches_dock_across_all_routes() {
        let root = std::env::temp_dir().join(format!("lointain-repin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ext_id = "d".repeat(32);

        let cleared_state = |tag: &str| {
            let dir = root.join(tag);
            files::ensure_defaults(&dir);
            let mut s = State::with(
                dir.clone(),
                Config::default(),
                lointain_core::theme::Theme::default_theme(),
                lointain_core::Browser::first_run(&Config::default().spaces),
                vec![],
                Mods::default(),
                Box::new(lointain_engine::seam::Replay::new(vec![])),
            );
            s.extensions = vec![crate::extensions::Extension {
                id: ext_id.clone(),
                name: "OneExt".into(),
                page: Some("popup.html".into()),
                popup: true,
                icon: None,
            }];
            assert!(!crate::ext_manager::toggle_pin(&mut s, &ext_id));
            assert!(crate::extensions::dock_extensions(&s).is_empty());
            (s, dir)
        };

        let (mut s_ui, _) = cleared_state("ui");
        assert!(crate::ext_manager::toggle_pin(&mut s_ui, &ext_id));

        let (mut s_bar, _) = cleared_state("bar");
        crate::settings::apply_config_from_bar(&mut s_bar, "sidebar.pinned_extensions", &ext_id).unwrap();

        let (mut s_file, dir_file) = cleared_state("file");
        let cfg_path = dir_file.join("config.toml");
        let updated = lointain_core::config_edit::set_config_key(
            &std::fs::read_to_string(&cfg_path).unwrap(),
            Some("sidebar"),
            "pinned_extensions",
            &TomlValue::StrArray(vec![ext_id.clone()]),
        );
        std::fs::write(&cfg_path, updated).unwrap();
        assert!(s_file.reload_config());

        assert_eq!(crate::extensions::dock_extensions(&s_ui).len(), 1);
        assert_eq!(crate::extensions::dock_extensions(&s_bar).len(), 1);
        assert_eq!(crate::extensions::dock_extensions(&s_file).len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// F4 (R6) + F6 (R5): refused setter writes nothing to disk and reports no success; missing or
    /// unreadable config.toml during reload never wipes live settings to defaults.
    #[test]
    fn refused_setter_writes_nothing_and_missing_or_unreadable_config_keeps_live_settings() {
        let dir = std::env::temp_dir().join(format!("lointain-refused-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        files::ensure_defaults(&dir);
        let cfg_path = dir.join("config.toml");
        let mut s = State::with(
            dir.clone(),
            Config::default(),
            lointain_core::theme::Theme::default_theme(),
            lointain_core::Browser::first_run(&Config::default().spaces),
            vec![],
            Mods::default(),
            Box::new(lointain_engine::seam::Replay::new(vec![])),
        );

        // F4 (R6) + F3 (B6): bogus enum value leaves live config and disk untouched, and shows an
        // error banner (never silent, never success).
        crate::settings::set_ai_provider(&mut s, "bogus");
        assert_eq!(s.config().ai.provider, "");
        assert!(!std::fs::read_to_string(&cfg_path).unwrap().contains("bogus"));
        assert!(
            s.settings.feedback.as_ref().is_some_and(|f| f.is_err && f.msg.contains("bogus")),
            "refused setter must report error in Settings banner: {:?}",
            s.settings.feedback
        );

        // F6 (R5) + R2 F4 (Q9): delete config.toml -> reload_config keeps live settings and shows
        // no error pill; then flipping another setting recreates config.toml with ALL live settings
        // so the next reload and next launch keep transparency="high" and pages.scheme="dark".
        crate::settings::set_transparency(&mut s, "high");
        crate::settings::set_page_scheme(&mut s, "dark");
        std::fs::remove_file(&cfg_path).unwrap();
        assert!(!s.reload_config());
        assert_eq!(s.config().transparency, "high");
        assert_eq!(s.config().pages.scheme, "dark");
        assert!(s.toast.active().is_none(), "missing config.toml must not raise an error pill");
        crate::settings::toggle_icon_labels(&mut s);
        assert!(cfg_path.exists());
        assert!(!s.reload_config(), "reloading recreated full config.toml must be a no-op");
        assert_eq!(s.config().transparency, "high");
        assert_eq!(s.config().pages.scheme, "dark");
        assert!(s.config().icon_labels);
        let reloaded_disk = Config::parse(&std::fs::read_to_string(&cfg_path).unwrap()).unwrap();
        assert_eq!(reloaded_disk.transparency, "high");
        assert_eq!(reloaded_disk.pages.scheme, "dark");
        assert!(reloaded_disk.icon_labels);

        // Unreadable (invalid UTF-8) config.toml -> keeps live settings AND shows config error pill.
        std::fs::write(&cfg_path, [0xffu8, 0xfe, 0xfd]).unwrap();
        assert!(s.reload_config());
        assert_eq!(s.config().transparency, "high");
        assert_eq!(s.config().pages.scheme, "dark");
        assert!(s.toast.active().is_some_and(|t| t.message.contains("config.toml")));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// F7 (M5, M6, M9, M10, M11, M12, M16) + F9 (M20): covers every reaction, split signal
    /// dispatch, mods-on reload, refused queued change, non-flipping scheme theme sync, draft sync,
    /// live reset_all_defaults, and ConfigCell::new confinement.
    #[test]
    fn reactions_split_signals_reset_and_queue_error_handling_hold() {
        use lointain_engine::seam::{Replay, Step};

        let dir = std::env::temp_dir().join(format!("lointain-reactions-m-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        files::ensure_defaults(&dir);
        std::fs::write(
            dir.join("mods/hello.luau"),
            "lointain.command({ id = \"hello\", title = \"Hello\", keywords = \"hello\" }, function() end)\n",
        )
        .unwrap();

        let (engine, replay) = Replay::shared(vec![Step::Got(lointain_engine::Event::Ready)]);
        let mut s = State::with(
            dir.clone(),
            Config::default(),
            lointain_core::theme::Theme::default_theme(),
            lointain_core::Browser::first_run(&Config::default().spaces),
            vec![],
            Mods::default(),
            engine,
        );
        s.engine_live = true;
        let _ = s.engine.take_events();
        replay.borrow_mut().sent.clear();
        replay.borrow_mut().host.clear();

        // M11: System -> Light on a light Mac does not flip dark(), but MUST still call apply_theme
        // (emitting Host::PopoverLook with the light popup border) and SetColorScheme(Some(false)).
        assert!(!s.theme.dark());
        crate::settings::set_page_scheme(&mut s, "light");
        assert!(
            replay.borrow().host.iter().any(|h| matches!(h, Host::PopoverLook(_))),
            "non-flipping scheme change must still call apply_theme: {:?}",
            replay.borrow().host
        );
        assert!(replay.borrow().sent.contains(&lointain_engine::Command::SetColorScheme(Some(false))));

        // M6: turning mods.enabled OFF then ON reloads mods/hello.luau into mod_commands.
        crate::settings::toggle_mods_enabled(&mut s);
        assert!(!s.config().mods.enabled && s.mod_commands.is_empty());
        crate::settings::toggle_mods_enabled(&mut s);
        assert!(
            s.config().mods.enabled && s.mod_commands.iter().any(|c| c.title == "Hello"),
            "enabling mods must load mods/: {:?}",
            s.mod_commands
        );

        // M12: bar/file change updates untouched Settings drafts while preserving locally edited ones.
        s.settings.search_url = rune::TextEdit::new("https://typing.example/?q={}");
        crate::settings::apply_config_from_bar(&mut s, "search.name", "Kagi").unwrap();
        crate::settings::apply_config_from_bar(&mut s, "search.url", "https://kagi.com/search?q={}").unwrap();
        assert_eq!(s.settings.search_name.text, "Kagi", "untouched draft must follow bar/file change");
        assert_eq!(s.settings.search_url.text, "https://typing.example/?q={}", "dirty user draft must be preserved");

        // M16: reset_all_defaults updates live Config, Theme, and disk (preserving extensions).
        s.set_setting("extensions", TomlValue::StrArray(vec!["/tmp/keep-ext".into()])).unwrap();
        crate::settings::set_transparency(&mut s, "high");
        crate::settings::set_page_scheme(&mut s, "dark");
        crate::settings::toggle_icon_labels(&mut s);
        crate::settings::reset_all_defaults(&mut s);
        assert_eq!(s.config().transparency, Config::default().transparency);
        assert_eq!(s.config().pages.scheme, Config::default().pages.scheme);
        assert!(!s.config().icon_labels);
        assert!(!s.theme.dark());
        assert_eq!(s.config().extensions, vec!["/tmp/keep-ext"]);

        // M10 + R3 F5: a refused queued change during a reaction does not fail the outer call or
        // abort later items, and re-entrant `apply_and_save` returns Err rather than dropping disk writes.
        let mut reentrant_save_err = false;
        let ok = s
            .apply_setting_with_hook(
                SettingChange::Set { key: "transparency", value: TomlValue::Str("low".into()) },
                &mut |st: &mut State, fact: &SettingFact| {
                    if *fact == SettingFact::ValueChanged("transparency") {
                        reentrant_save_err = st.apply_and_save_one("icon_labels", TomlValue::Bool(true)).is_err();
                        let _ = st.apply_setting(SettingChange::Set { key: "transparency", value: TomlValue::Str("bogus".into()) });
                        let _ = st.apply_setting(SettingChange::Set { key: "icon_labels", value: TomlValue::Bool(true) });
                    }
                },
            )
            .expect("refused queued change must not fail outer apply_setting");
        assert!(ok);
        assert!(reentrant_save_err, "apply_and_save must refuse re-entrant calls out loud");
        assert_eq!(s.config().transparency, "low");
        assert!(s.config().icon_labels, "subsequent valid queued change must still run");

        // M5 & M9: poll_file_signals(s, true, false, false) reloads ONLY config.toml, leaving modified
        // keys.toml and mods/ untouched; signal_file_changes_to raises only the matching flag.
        let (f_cfg, f_keys, f_mods) = (
            std::sync::atomic::AtomicBool::new(false),
            std::sync::atomic::AtomicBool::new(false),
            std::sync::atomic::AtomicBool::new(false),
        );
        crate::signal_file_changes_to(files::FileChanges { config: true, keys: false, mods: false }, &f_cfg, &f_keys, &f_mods);
        assert!(f_cfg.load(std::sync::atomic::Ordering::SeqCst));
        assert!(!f_keys.load(std::sync::atomic::Ordering::SeqCst));
        assert!(!f_mods.load(std::sync::atomic::Ordering::SeqCst));

        std::fs::write(dir.join("keys.toml"), "\"sidebar.toggle\" = \"cmd+k\"\n").unwrap();
        std::fs::write(
            dir.join("mods/added.luau"),
            "lointain.command({ id = \"added\", title = \"Added\", keywords = \"added\" }, function() end)\n",
        )
        .unwrap();
        let keys_before = s.keymap.clone();
        let mods_before = s.mod_commands.clone();
        // First config signal syncs `config.toml` (reverting the unsaved in-memory M10 test edits)
        // without touching `keys.toml` or `mods/`; second identical config signal is a no-op.
        assert!(crate::poll_file_signals(&mut s, true, false, false));
        assert!(!crate::poll_file_signals(&mut s, true, false, false));
        assert_eq!(s.keymap, keys_before, "config signal must not reload keys.toml");
        assert_eq!(s.mod_commands, mods_before, "config signal must not reload mods/");

        // M20 (F9): ConfigCell::new is confined to state/mod.rs (State::with) and state/settings.rs.
        let state_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/state");
        for entry in std::fs::read_dir(&state_dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let name = path.file_name().unwrap().to_str().unwrap();
            if name == "mod.rs" || name == "settings.rs" {
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            assert!(!src.contains("ConfigCell::new"), "{name} must not construct ConfigCell::new");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- Round 3 regression & edge-case tests --------------------------------------------------

    /// Round 3 F1 & F2: per-key validation & canonicalization on launch and reload keep every valid
    /// setting even when one key (like `spaces = []`, a >48-char space name, `sidebar.side = "top"`,
    /// `downloads.folder = ""`, or a nonexistent download folder) is invalid, and canonicalize
    /// mixed-case spellings like `"HIGH"` and `"Dark"` identically to Settings and the bar.
    #[test]
    fn per_key_file_validation_and_canonicalization_preserve_other_settings() {
        let root = std::env::temp_dir().join(format!("lointain-per-key-val-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("launch");
        files::ensure_defaults(&dir);
        let cfg_path = dir.join("config.toml");

        // F1: spaces=[] + valid search/restore/transparency -> valid keys MUST still load!
        std::fs::write(
            &cfg_path,
            "transparency = \"HIGH\"\nrestore_session = false\nspaces = []\n\n[search]\nname = \"Kagi\"\nurl = \"https://kagi.com/search?q={}\"\n\n[pages]\nscheme = \"Dark\"\n",
        )
        .unwrap();
        let loaded = files::load(&dir);
        assert!(loaded.config_ok, "valid TOML with one bad key keeps config_ok=true");
        assert_eq!(loaded.config.transparency, "high", "mixed-case transparency canonicalized");
        assert_eq!(loaded.config.pages.scheme, "dark", "mixed-case pages.scheme canonicalized");
        assert!(!loaded.config.restore_session, "restore_session preserved despite bad spaces");
        assert_eq!(loaded.config.search.name, "Kagi", "search.name preserved despite bad spaces");
        assert_eq!(loaded.config.spaces, Config::default().spaces, "only invalid key falls back");
        assert!(loaded.problems.iter().any(|p| p.contains("spaces")), "pill names the bad key: {:?}", loaded.problems);

        // F2: on reload, bad keys (`sidebar.side = "top"`, `tabs.max_awake = 99999`,
        // `downloads.folder = ""`, nonexistent download folder, `agents.program = "bogus"`) keep
        // their current live values and report problems while valid keys in the same file apply.
        let mut s = State::with(
            dir.clone(),
            loaded.config,
            lointain_core::theme::Theme::default_theme(),
            lointain_core::Browser::first_run(&Config::default().spaces),
            vec![],
            Mods::default(),
            Box::new(lointain_engine::seam::Replay::new(vec![])),
        );
        std::fs::write(
            &cfg_path,
            "icon_labels = true\n\n[sidebar]\nside = \"top\"\n\n[tabs]\nmax_awake = 99999\n\n[downloads]\nfolder = \"\"\n\n[agents]\nprogram = \"bogus\"\n",
        )
        .unwrap();
        assert!(s.reload_config());
        assert!(s.config().icon_labels, "valid key in same file applied");
        assert_eq!(s.config().sidebar.side, "left", "invalid sidebar.side kept live value");
        assert_eq!(s.config().tabs.max_awake, 0, "out-of-range max_awake kept live value");
        assert_eq!(s.config().downloads.folder, "~/Downloads", "empty downloads.folder kept live value");
        assert_eq!(s.config().agents.program, "claude", "invalid agents.program kept live value");
        assert!(s.toast.active().is_some_and(|t| t.message.contains("config.toml:")));

        // Fix 1: a custom download folder that does not exist yet is accepted on launch and reload
        // with no pill (engine's `downloads_dir()` creates it on the first download), while empty
        // folders and malformed `~` paths are still refused from the file.
        std::fs::write(&cfg_path, "[downloads]\nfolder = \"/no/such/lointain/folder\"\n").unwrap();
        let loaded_missing_dl = files::load(&dir);
        assert!(loaded_missing_dl.problems.is_empty(), "Fix 1: launch must accept missing download folder with no pill: {:?}", loaded_missing_dl.problems);
        assert_eq!(loaded_missing_dl.config.downloads.folder, "/no/such/lointain/folder");
        assert!(s.reload_config());
        assert_eq!(s.config().downloads.folder, "/no/such/lointain/folder", "Fix 1: reload must accept missing download folder");
        assert!(s.toast.active().is_none(), "Fix 1: missing download folder must not raise a pill: {:?}", s.toast.active());

        // Bad `~` form is still refused from the file, keeping the live download folder.
        std::fs::write(&cfg_path, "[downloads]\nfolder = \"~other/Downloads\"\n").unwrap();
        assert!(s.reload_config());
        assert_eq!(s.config().downloads.folder, "/no/such/lointain/folder");
        assert!(s.toast.active().is_some_and(|t| t.message.contains("~/")));

        let _ = std::fs::remove_dir_all(&root);
    }

    /// Round 3 F3 (X1, X5, X6, X7, X8, X9, X15, X17) + F4 + F6 + F7:
    /// proves `poll_inner` reads `CONFIG_CHANGED`/`KEYS_CHANGED`/`MODS_CHANGED`, `on_quit` flushes
    /// waiting edits, missing-file recreation preserves comments & live settings across all 3 paths,
    /// refused `apply_and_persist` & `toggle_pin` surface errors, dismissed file pills stay quiet
    /// on unrelated reloads, disk-wins clears `"Not saved yet."` without saying `"Settings saved"`
    /// while preserving unrelated validation banners, and `add_unpacked`/`forget_unpacked` use
    /// unified save error formatting.
    #[test]
    fn watcher_flags_on_quit_and_edge_cases_hold() {
        use rune::{App, Env};

        let root = std::env::temp_dir().join(format!("lointain-r3-edges-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);

        // X17: real `CONFIG_CHANGED`, `KEYS_CHANGED`, `MODS_CHANGED` flags driven through `poll_inner`!
        let dir_flags = root.join("flags");
        files::ensure_defaults(&dir_flags);
        std::fs::write(
            dir_flags.join("mods/m1.luau"),
            "lointain.command({ id = \"m1\", title = \"M1\", keywords = \"m1\" }, function() end)\n",
        )
        .unwrap();
        let s_flags = State::with(
            dir_flags.clone(),
            Config::default(),
            lointain_core::theme::Theme::default_theme(),
            lointain_core::Browser::first_run(&Config::default().spaces),
            vec![],
            Mods::default(),
            Box::new(lointain_engine::seam::Replay::new(vec![])),
        );
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(s_flags));
        let mut rt = App::new(crate::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);

        // Edit config.toml + keys.toml + mods/, raise ONLY CONFIG_CHANGED -> only config reloads!
        let cfg_text = lointain_core::config_edit::set_config_key(
            &std::fs::read_to_string(dir_flags.join("config.toml")).unwrap(),
            None,
            "transparency",
            &TomlValue::Str("high".into()),
        );
        std::fs::write(dir_flags.join("config.toml"), cfg_text).unwrap();
        std::fs::write(dir_flags.join("keys.toml"), "\"sidebar.toggle\" = \"cmd+k\"\n").unwrap();
        let keys_before = rt.state.keymap.clone();
        crate::signal_file_changes(files::FileChanges { config: true, keys: false, mods: false });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.config().transparency, "high", "CONFIG_CHANGED must reload config.toml in poll_inner");
        assert_eq!(rt.state.keymap, keys_before, "CONFIG_CHANGED alone must not reload keys.toml");
        assert!(rt.state.mod_commands.is_empty(), "CONFIG_CHANGED alone must not reload mods/");

        // Raise KEYS_CHANGED -> keys.toml reloads; mods/ still untouched!
        crate::signal_file_changes(files::FileChanges { config: false, keys: true, mods: false });
        rt.frame(1.0 / 60.0);
        assert_ne!(rt.state.keymap, keys_before, "KEYS_CHANGED must reload keys.toml in poll_inner");
        assert!(rt.state.mod_commands.is_empty(), "KEYS_CHANGED alone must not reload mods/");

        // Raise MODS_CHANGED -> mods/ reloads!
        crate::signal_file_changes(files::FileChanges { config: false, keys: false, mods: true });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.mod_commands.iter().any(|c| c.title == "M1"), "MODS_CHANGED must reload mods/ in poll_inner");

        // X1: on_quit flushes pending unsaved edits when config.toml becomes writable!
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let cfg_p = dir_flags.join("config.toml");
            std::fs::set_permissions(&cfg_p, std::fs::Permissions::from_mode(0o444)).unwrap();
            crate::settings::toggle_icon_labels(&mut rt.state);
            assert!(rt.state.config().icon_labels && !rt.state.unsaved_config_edits.is_empty());
            std::fs::set_permissions(&cfg_p, std::fs::Permissions::from_mode(0o644)).unwrap();
            rt.update(|s, tx| crate::on_quit(s, tx));
            assert!(rt.state.unsaved_config_edits.is_empty(), "on_quit must flush pending edits");
            let on_disk = Config::parse(&std::fs::read_to_string(&cfg_p).unwrap()).unwrap();
            assert!(on_disk.icon_labels, "on_quit must write waiting icon_labels=true to disk");
        }

        // X8 & X7: refused change through shared `apply_and_persist` (not `set_ai_provider`) AND
        // refused `toggle_pin` (id > 64 chars) both surface errors instead of reporting success/silence.
        let dir_err = root.join("refused");
        files::ensure_defaults(&dir_err);
        let mut s = State::with(
            dir_err.clone(),
            Config::default(),
            lointain_core::theme::Theme::default_theme(),
            lointain_core::Browser::first_run(&Config::default().spaces),
            vec![],
            Mods::default(),
            Box::new(lointain_engine::seam::Replay::new(vec![])),
        );
        crate::settings::set_transparency(&mut s, "bogus");
        assert!(
            s.settings.feedback.as_ref().is_some_and(|f| f.is_err && f.msg.contains("bogus")),
            "apply_and_persist refusal must report error, never success: {:?}",
            s.settings.feedback
        );
        let long_id = "z".repeat(65);
        s.ext_manager.pins_cleared = true;
        assert!(!crate::ext_manager::toggle_pin(&mut s, &long_id));
        assert!(
            s.toast.active().is_some_and(|t| t.message.contains("64 characters")),
            "refused toggle_pin must surface error: {:?}",
            s.toast.active()
        );

        // X9: closing the broken-file pill is remembered across an unrelated reload of another file.
        s.dismiss_toast();
        std::fs::write(dir_err.join("keys.toml"), "\"sidebar.toggle\" = [123\n").unwrap();
        assert!(s.reload_keys());
        assert!(s.toast.active().is_some());
        assert!(s.dismiss_toast());
        assert!(s.toast.active().is_none());
        assert!(!s.reload_config(), "unrelated clean config reload must respect dismissed keys pill");
        assert!(s.toast.active().is_none(), "dismissed keys pill must stay dismissed on unrelated reload");

        // X15 + F4: when disk overrides 2 unsaved keys, banner clears (NOT "Settings saved"),
        // pill names both keys, and an unrelated validation banner is NOT wiped by flush!
        let dir_win = root.join("disk-win");
        files::ensure_defaults(&dir_win);
        let cfg_win = dir_win.join("config.toml");
        let base_win = std::fs::read_to_string(&cfg_win).unwrap();
        let disk_two = lointain_core::config_edit::set_config_key(
            &lointain_core::config_edit::set_config_key(&base_win, None, "transparency", &TomlValue::Str("low".into())),
            Some("tabs"),
            "sleep_after",
            &TomlValue::Int(15),
        );
        std::fs::write(&cfg_win, format!("broken = = =\n{disk_two}")).unwrap();
        let mut s_win = State::with(
            dir_win.clone(),
            Config::default(),
            lointain_core::theme::Theme::default_theme(),
            lointain_core::Browser::first_run(&Config::default().spaces),
            vec![],
            Mods::default(),
            Box::new(lointain_engine::seam::Replay::new(vec![])),
        );
        crate::settings::set_transparency(&mut s_win, "high");
        crate::settings::set_sleep_after(&mut s_win, 60);
        assert!(s_win.settings.feedback.as_ref().is_some_and(|f| f.is_err && f.msg.starts_with("Not saved yet.")));
        std::fs::write(&cfg_win, &disk_two).unwrap();
        assert!(s_win.reload_config());
        assert_eq!(s_win.config().transparency, "low");
        assert_eq!(s_win.config().tabs.sleep_after, 15);
        assert!(s_win.settings.feedback.is_none(), "disk-wins must clear red banner without saying Settings saved: {:?}", s_win.settings.feedback);
        assert!(
            s_win.toast.active().is_some_and(|t| t.message.contains("transparency") && t.message.contains("tabs.sleep_after")),
            "pill must name all overridden keys: {:?}",
            s_win.toast.active()
        );

        // Unrelated validation banner is NOT wiped when a waiting edit later flushes!
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir_keep = root.join("keep-err");
            files::ensure_defaults(&dir_keep);
            let cfg_keep = dir_keep.join("config.toml");
            let mut s_keep = State::with(
                dir_keep.clone(),
                Config::default(),
                lointain_core::theme::Theme::default_theme(),
                lointain_core::Browser::first_run(&Config::default().spaces),
                vec![],
                Mods::default(),
                Box::new(lointain_engine::seam::Replay::new(vec![])),
            );
            std::fs::set_permissions(&cfg_keep, std::fs::Permissions::from_mode(0o444)).unwrap();
            crate::settings::toggle_icon_labels(&mut s_keep);
            // Trigger an unrelated validation error banner.
            crate::settings::set_transparency(&mut s_keep, "bogus");
            assert!(s_keep.settings.feedback.as_ref().is_some_and(|f| f.is_err && f.msg.contains("bogus")));
            std::fs::set_permissions(&cfg_keep, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert!(s_keep.flush_unsaved_config_edits());
            assert!(
                s_keep.settings.feedback.as_ref().is_some_and(|f| f.is_err && f.msg.contains("bogus")),
                "flushing waiting edits must not overwrite an unrelated validation error banner"
            );

            // F6: add_unpacked & forget_unpacked use unified "Not saved yet." wording and Settings banner/pill.
            let ext_dir = dir_keep.join("ext1");
            std::fs::create_dir_all(&ext_dir).unwrap();
            std::fs::write(ext_dir.join("manifest.json"), r#"{"name":"E1","manifest_version":3,"version":"1.0"}"#).unwrap();
            let ext_str = ext_dir.to_string_lossy().into_owned();
            std::fs::set_permissions(&cfg_keep, std::fs::Permissions::from_mode(0o444)).unwrap();
            let err = crate::ext_manager::add_unpacked(&mut s_keep, &ext_str).unwrap_err();
            assert!(err.starts_with("Not saved yet."), "add_unpacked error must use unified format: {err}");
            std::fs::set_permissions(&cfg_keep, std::fs::Permissions::from_mode(0o644)).unwrap();
            crate::ext_manager::add_unpacked(&mut s_keep, &ext_str).unwrap();
            std::fs::set_permissions(&cfg_keep, std::fs::Permissions::from_mode(0o444)).unwrap();
            crate::ext_manager::forget_unpacked(&mut s_keep, &ext_str);
            assert!(
                s_keep.toast.active().is_some_and(|t| t.is_persistent() && t.message.starts_with("Not saved yet.") && t.action == Some(lointain_core::toast::ToastAction::OpenConfig)),
                "forget_unpacked must use persistent save-error pill with OpenConfig: {:?}",
                s_keep.toast.active()
            );
            std::fs::set_permissions(&cfg_keep, std::fs::Permissions::from_mode(0o644)).unwrap();

            // X5, X6 & F7: missing-file recreation via `add_unpacked` AND via `flush_unsaved_config_edits`
            // writes the full commented config (not 1 key, and keeps DEFAULT_FILE comments).
            let dir_miss = root.join("missing-all");
            files::ensure_defaults(&dir_miss);
            let cfg_miss = dir_miss.join("config.toml");
            let ext2 = dir_miss.join("ext2");
            std::fs::create_dir_all(&ext2).unwrap();
            std::fs::write(ext2.join("manifest.json"), r#"{"name":"E2","manifest_version":3,"version":"1.0"}"#).unwrap();
            let mut s_miss = State::with(
                dir_miss.clone(),
                Config::default(),
                lointain_core::theme::Theme::default_theme(),
                lointain_core::Browser::first_run(&Config::default().spaces),
                vec![],
                Mods::default(),
                Box::new(lointain_engine::seam::Replay::new(vec![])),
            );
            crate::settings::set_transparency(&mut s_miss, "high");
            crate::settings::set_page_scheme(&mut s_miss, "dark");
            // X5: add_unpacked into deleted config.toml preserves transparency="high" and comments.
            std::fs::remove_file(&cfg_miss).unwrap();
            crate::ext_manager::add_unpacked(&mut s_miss, &ext2.to_string_lossy()).unwrap();
            let recreated1 = std::fs::read_to_string(&cfg_miss).unwrap();
            assert!(recreated1.contains("# Lointain settings."), "recreated file must keep DEFAULT_FILE comments");
            let parsed1 = Config::parse(&recreated1).unwrap();
            assert_eq!((parsed1.transparency.as_str(), parsed1.pages.scheme.as_str()), ("high", "dark"));

            // X6: flush_unsaved_config_edits into deleted config.toml preserves all live settings.
            std::fs::set_permissions(&cfg_miss, std::fs::Permissions::from_mode(0o444)).unwrap();
            crate::settings::toggle_icon_labels(&mut s_miss);
            std::fs::set_permissions(&cfg_miss, std::fs::Permissions::from_mode(0o644)).unwrap();
            std::fs::remove_file(&cfg_miss).unwrap();
            assert!(s_miss.flush_unsaved_config_edits());
            let recreated2 = std::fs::read_to_string(&cfg_miss).unwrap();
            assert!(recreated2.contains("# Lointain settings."));
            let parsed2 = Config::parse(&recreated2).unwrap();
            assert_eq!((parsed2.transparency.as_str(), parsed2.pages.scheme.as_str(), parsed2.icon_labels), ("high", "dark", true));
        }

        let _ = std::fs::remove_dir_all(&root);
    }
}
