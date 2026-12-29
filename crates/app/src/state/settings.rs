//! Single event-driven write path for Lointain's settings (`SettingChange` -> `apply_setting` ->
//! `SettingFact` -> fixed reactions) plus split reloads for `config.toml`, `keys.toml`, and `mods/`.
//!
//! `ConfigCell` wraps `Config` privately inside this module so the compiler forbids every other
//! mutation across `crates/app`, including sibling `state::*` modules.

use lointain_core::config::Config;
use lointain_core::config_edit::TomlValue;
use lointain_core::settings_events::{self, SettingChange, SettingFact};
use lointain_engine::seam::Host;

use crate::files;
use crate::mods::Mods;
use crate::state::State;

/// Private owner of `Config`: only [`State::apply_setting`] may reduce changes into it.
pub(crate) struct ConfigCell(Config);

impl ConfigCell {
    pub(crate) fn new(config: Config) -> Self {
        Self(config)
    }

    pub(crate) fn get(&self) -> &Config {
        &self.0
    }

    fn reduce(&mut self, change: SettingChange) -> Result<Vec<SettingFact>, String> {
        settings_events::reduce(&mut self.0, change)
    }
}

/// Slot indices in `State::file_problems`.
const PROB_CONFIG: usize = 0;
const PROB_KEYS: usize = 1;
const PROB_MODS: usize = 2;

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
        self.apply_setting_inner(change, None)
    }

    fn apply_setting_inner(&mut self, change: SettingChange, mut on_fact: Option<&mut dyn FnMut(&mut State, &SettingFact)>) -> Result<bool, String> {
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
                        if let Some(hook) = on_fact.as_deref_mut() {
                            hook(self, &fact);
                        }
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
                self.sync_file_problem_toast();
            }
            SettingFact::AgentProgramChosen(_) => {
                crate::agent_task::back_to_chosen(self);
            }
            SettingFact::DraftFieldChanged { field, old, new } => {
                self.settings.sync_draft_field(field, &old, &new);
            }
            SettingFact::ValueChanged(_) => {
                // Read on demand by views and timers (transparency, sidebar.side,
                // sidebar.visible [next launch only], tabs.*, shelf.*, history.*, etc.).
            }
        }
    }

    /// Notes that `config.toml` was saved cleanly, clearing any unsaved-live-setting guard.
    pub(crate) fn mark_config_saved(&mut self) {
        self.unsaved_config_disk = None;
    }

    /// Notes that a live setting could not be written to `config.toml` (e.g. read-only file).
    /// Remembers the unchanged disk text so unrelated or rescan reloads never undo the live
    /// setting while `config.toml` on disk remains untouched.
    pub(crate) fn mark_config_save_failed(&mut self) {
        if self.dir.as_os_str() == "/nonexistent" {
            return;
        }
        let disk = std::fs::read_to_string(self.dir.join("config.toml")).ok();
        self.unsaved_config_disk = Some(disk);
    }

    /// Reloads `config.toml` only (never touches `keys.toml` or `mods/`).
    /// Returns `true` only when a setting value, theme, or config-error toast actually changed.
    pub fn reload_config(&mut self) -> bool {
        if let Some(ref guarded) = self.unsaved_config_disk {
            let current_disk = std::fs::read_to_string(self.dir.join("config.toml")).ok();
            if &current_disk == guarded {
                // `config.toml` on disk is still the exact same unwritable file: keep live settings.
                return false;
            }
            // The file on disk was edited externally; let the deliberate disk edit take over.
            self.unsaved_config_disk = None;
        }
        let loaded = files::load(&self.dir);
        self.file_problems[PROB_CONFIG] = loaded.problems;
        let mut changed = false;
        if loaded.config_ok {
            self.history_expiry.config_read();
            changed |= self.apply_setting(SettingChange::Reload(Box::new(loaded.config))).unwrap_or(false);
        }
        if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) && changed {
            eprintln!("lointain: config reloaded: transparency {:?}", self.config().transparency);
        }
        changed |= self.sync_file_problem_toast();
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
        changed |= self.sync_file_problem_toast();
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
        changed |= self.sync_file_problem_toast();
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
    /// `config.toml`, `keys.toml`, and `mods/`. Returns `true` when the toast state changed.
    fn sync_file_problem_toast(&mut self) -> bool {
        let problems: Vec<String> = self.file_problems.iter().flatten().cloned().collect();
        if !problems.is_empty() {
            self.warn_all(&problems);
            return true;
        }
        if self.toast.clear_source(lointain_core::toast::ToastSource::Config) {
            self.toast_last_clock = None;
            self.toast_measured_size = None;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_apply_setting_runs_strictly_fifo_after_outer_change_finishes() {
        let mut s = State::demo();
        let mut order: Vec<String> = Vec::new();
        let changed = s
            .apply_setting_inner(
                SettingChange::Set { key: "transparency", value: TomlValue::Str("low".into()) },
                Some(&mut |st: &mut State, fact: &SettingFact| {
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
                }),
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
            // Unpin the only extension -> save fails on read-only config.toml and warns!
            let pinned = crate::ext_manager::toggle_pin(&mut s, &ext_id);
            assert!(!pinned);
            assert!(s.ext_manager.pins_cleared);
            assert!(s.config().sidebar.pinned_extensions.is_empty());
            assert!(
                s.toast.active().is_some_and(|t| t.is_persistent() && t.message.contains("config.toml")),
                "toggle_pin must surface save error instead of dropping it: {:?}",
                s.toast.active()
            );

            // Re-pin -> live pin applies, and an unrelated keys.toml reload must not undo it.
            let pinned2 = crate::ext_manager::toggle_pin(&mut s, &ext_id);
            assert!(pinned2);
            assert_eq!(s.config().sidebar.pinned_extensions, vec![ext_id.clone()]);
            std::fs::write(dir.join("keys.toml"), "\"sidebar.toggle\" = \"cmd+b\"\n").unwrap();
            assert!(s.reload_keys());
            assert_eq!(s.config().sidebar.pinned_extensions, vec![ext_id]);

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

            // All three routes must end with identical Config, Theme, Commands, Host calls, sidebar, and mods!
            assert_eq!(s_ui.config(), s_bar.config(), "{key}: Config differs (Settings vs Bar)");
            assert_eq!(s_ui.config(), s_file.config(), "{key}: Config differs (Settings vs Reload)");
            assert_eq!(s_ui.theme.dark(), s_bar.theme.dark(), "{key}: Theme differs (Settings vs Bar)");
            assert_eq!(s_ui.theme.dark(), s_file.theme.dark(), "{key}: Theme differs (Settings vs Reload)");
            assert_eq!(r_ui.borrow().sent, r_bar.borrow().sent, "{key}: Commands differ (Settings vs Bar)");
            assert_eq!(r_ui.borrow().sent, r_file.borrow().sent, "{key}: Commands differ (Settings vs Reload)");
            assert_eq!(r_ui.borrow().host, r_bar.borrow().host, "{key}: Host calls differ (Settings vs Bar)");
            assert_eq!(r_ui.borrow().host, r_file.borrow().host, "{key}: Host calls differ (Settings vs Reload)");
            assert_eq!(s_ui.sidebar, s_bar.sidebar, "{key}: live sidebar differs (Settings vs Bar)");
            assert_eq!(s_ui.sidebar, s_file.sidebar, "{key}: live sidebar differs (Settings vs Reload)");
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
}
