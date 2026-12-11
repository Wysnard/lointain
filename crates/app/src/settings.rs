//! The native Settings screen inside Lointain's page card (`⌘,`, sidebar gear button, or
//! "Settings" in the command bar). While open, Chromium's page windows stay hidden so Rune owns
//! the card cleanly; closing it restores the active page or split immediately.

use lointain_core::SpaceColor;
use lointain_core::commands::Action;
use lointain_core::config::{Config, TRANSPARENCY};
use lointain_core::config_edit::{
    SEARCH_PRESETS, TomlValue, save_config_key, save_key_binding, validate_home_url, validate_search_url,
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

/// Sections in the Settings navigation rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Appearance,
    General,
    Sidebar,
    Downloads,
    Shortcuts,
    Extensions,
}

impl Section {
    pub const ALL: [Section; 6] = [
        Section::Appearance,
        Section::General,
        Section::Sidebar,
        Section::Downloads,
        Section::Shortcuts,
        Section::Extensions,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Section::Appearance => "appearance",
            Section::General => "general",
            Section::Sidebar => "sidebar",
            Section::Downloads => "downloads",
            Section::Shortcuts => "shortcuts",
            Section::Extensions => "extensions",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Section::Appearance => "Appearance",
            Section::General => "General",
            Section::Sidebar => "Sidebar",
            Section::Downloads => "Downloads",
            Section::Shortcuts => "Shortcuts",
            Section::Extensions => "Extensions",
        }
    }

    pub fn short_title(self) -> &'static str {
        self.title()
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Section::Appearance => "Space tint, window glass, page scheme, and private look",
            Section::General => "Search engine, new tab page, session restore, and startup spaces",
            Section::Sidebar => "Sidebar visibility, extension buttons, and popup placement",
            Section::Downloads => "Save location and sidebar download cards",
            Section::Shortcuts => "Click Edit and press any key combination to rebind",
            Section::Extensions => "Luau mods, Chrome extensions, and Chromium privacy settings",
        }
    }

    pub fn icon(self) -> &'static rune::Icon {
        match self {
            Section::Appearance => &icons::PALETTE,
            Section::General => &icons::SEARCH,
            Section::Sidebar => &icons::SIDEBAR,
            Section::Downloads => &icons::DOWNLOAD,
            Section::Shortcuts => &icons::KEYBOARD,
            Section::Extensions => &icons::PUZZLE,
        }
    }
}

/// Visual spacing density for Settings rows (taste fork behind a switch).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

/// Transient UI state for the Settings tab (`lointain://settings`).
pub struct SettingsState {
    pub section: Section,
    pub search: TextEdit,
    pub density: Density,
    /// Inline custom hex input for the active space's colour.
    pub custom_hex: TextEdit,
    /// Draft buffers for free-text config fields (committed explicitly or on Enter).
    pub search_name: TextEdit,
    pub search_url: TextEdit,
    pub home_url: TextEdit,
    pub downloads_folder: TextEdit,
    pub new_space_name: TextEdit,
    /// Inline validation / status feedback shown inside Settings.
    pub feedback: Option<(String, bool)>,
    /// Command id currently waiting for a keyboard chord press.
    pub recording_key: Option<String>,
    /// Two-step confirmation for "Reset all settings to defaults".
    pub reset_armed: bool,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            section: Section::Appearance,
            search: TextEdit::new(""),
            density: Density::Comfortable,
            custom_hex: TextEdit::new(""),
            search_name: TextEdit::new(""),
            search_url: TextEdit::new(""),
            home_url: TextEdit::new(""),
            downloads_folder: TextEdit::new(""),
            new_space_name: TextEdit::new(""),
            feedback: None,
            recording_key: None,
            reset_armed: false,
        }
    }
}

impl SettingsState {
    /// Syncs draft text fields from the live `Config` and active space colour.
    pub fn sync_from(&mut self, cfg: &Config, space_hex: Option<&str>) {
        self.search_name = TextEdit::new(&cfg.search.name);
        self.search_url = TextEdit::new(&cfg.search.url);
        self.home_url = TextEdit::new(&cfg.home);
        self.downloads_folder = TextEdit::new(&cfg.downloads.folder);
        self.custom_hex = TextEdit::new(space_hex.unwrap_or(""));
    }
}

// ---- state transitions --------------------------------------------------------------------------

impl State {
    /// Opens or focuses the Settings tab (`lointain://settings`) in the current space; if it is
    /// already the active tab, closes it cleanly.
    pub fn open_settings(&mut self) {
        self.close_appearance();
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

    /// Closes the active Settings tab (if any), returning to the neighbour tab.
    pub fn close_settings(&mut self) -> bool {
        let Some(id) = self.b.current().active.filter(|&id| self.is_settings_tab(id)) else {
            return false;
        };
        self.close(id);
        true
    }
}

fn set_feedback(s: &mut State, msg: impl Into<String>, is_err: bool) {
    s.settings.feedback = Some((msg.into(), is_err));
}

fn persist_config(s: &mut State, table: Option<&str>, key: &str, value: &TomlValue, ok_msg: &str) {
    let path = s.dir.join("config.toml");
    // Only write when `s.dir` exists or can be created (demo state uses `/nonexistent`).
    if s.dir.as_os_str() == "/nonexistent" {
        set_feedback(s, ok_msg, false);
        return;
    }
    match save_config_key(&path, table, key, value) {
        Ok(()) => set_feedback(s, ok_msg, false),
        Err(e) => {
            let reason = match e.kind() {
                std::io::ErrorKind::PermissionDenied => "permission denied",
                std::io::ErrorKind::ReadOnlyFilesystem => "read-only file",
                _ => "write failed",
            };
            set_feedback(s, format!("Applied live, but couldn't save config.toml ({reason})."), true);
        }
    }
}

pub fn set_page_scheme(s: &mut State, scheme: &str) {
    s.config.pages.scheme = scheme.to_string();
    s.apply_theme();
    s.apply_scheme();
    persist_config(s, Some("pages"), "scheme", &TomlValue::Str(scheme.into()), &format!("Page colour scheme: {}", cap_title(scheme)));
}

pub fn set_private_look(s: &mut State, look: &str) {
    s.config.private.look = look.to_string();
    persist_config(s, Some("private"), "look", &TomlValue::Str(look.into()), &format!("Private look: {}", cap_title(look)));
}

pub fn apply_custom_hex(s: &mut State) {
    let raw = s.settings.custom_hex.text.trim();
    if raw.is_empty() {
        let hue = s.b.current().hue;
        crate::appearance::set_colour(s, SpaceColor::Palette(hue));
        set_feedback(s, "Space colour reset to palette.", false);
        return;
    }
    let hex = if raw.starts_with('#') { raw.to_ascii_uppercase() } else { format!("#{}", raw.to_ascii_uppercase()) };
    if !matches!(hex.len(), 4 | 7) || lointain_core::theme::parse_hex(&hex).is_none() {
        set_feedback(s, "Write a 3- or 6-digit hex colour, e.g. #F2A65A.", true);
        return;
    }
    s.settings.custom_hex = TextEdit::new(&hex);
    crate::appearance::set_colour(s, SpaceColor::Own(hex.clone()));
    set_feedback(s, format!("Space colour set to {hex}."), false);
}

pub fn select_search_preset(s: &mut State, name: &str, url: &str) {
    s.config.search.name = name.to_string();
    s.config.search.url = url.to_string();
    s.settings.search_name = TextEdit::new(name);
    s.settings.search_url = TextEdit::new(url);
    persist_config(s, Some("search"), "name", &TomlValue::Str(name.into()), &format!("Search engine: {name}"));
    persist_config(s, Some("search"), "url", &TomlValue::Str(url.into()), &format!("Search engine: {name}"));
}

pub fn apply_custom_search(s: &mut State) {
    let name = s.settings.search_name.text.trim().to_string();
    let url = s.settings.search_url.text.trim().to_string();
    if name.is_empty() {
        set_feedback(s, "Search engine name cannot be empty.", true);
        return;
    }
    if let Err(err) = validate_search_url(&url) {
        set_feedback(s, err, true);
        return;
    }
    s.config.search.name = name.clone();
    s.config.search.url = url.clone();
    persist_config(s, Some("search"), "name", &TomlValue::Str(name.clone()), &format!("Search engine saved: {name}"));
    persist_config(s, Some("search"), "url", &TomlValue::Str(url), &format!("Search engine saved: {name}"));
}

pub fn apply_home_url(s: &mut State) {
    let url = s.settings.home_url.text.trim().to_string();
    if let Err(err) = validate_home_url(&url) {
        set_feedback(s, err, true);
        return;
    }
    s.config.home = url.clone();
    let msg = if url.is_empty() { "New tab opens command bar only." } else { "Home page saved." };
    persist_config(s, None, "home", &TomlValue::Str(url), msg);
}

pub fn toggle_restore_session(s: &mut State) {
    s.config.restore_session = !s.config.restore_session;
    let on = s.config.restore_session;
    persist_config(s, None, "restore_session", &TomlValue::Bool(on), if on { "Session restore enabled." } else { "Session restore disabled." });
}

pub fn add_default_space(s: &mut State) {
    let name = s.settings.new_space_name.text.trim().to_string();
    if name.is_empty() {
        return;
    }
    if s.config.spaces.iter().any(|sp| sp.eq_ignore_ascii_case(&name)) {
        set_feedback(s, format!("Space \"{name}\" is already listed."), true);
        return;
    }
    s.config.spaces.push(name.clone());
    s.settings.new_space_name = TextEdit::new("");
    let list = s.config.spaces.clone();
    persist_config(s, None, "spaces", &TomlValue::StrArray(list), &format!("Added startup space \"{name}\"."));
}

pub fn remove_default_space(s: &mut State, idx: usize) {
    if s.config.spaces.len() <= 1 || idx >= s.config.spaces.len() {
        set_feedback(s, "Keep at least one default space.", true);
        return;
    }
    let removed = s.config.spaces.remove(idx);
    let list = s.config.spaces.clone();
    persist_config(s, None, "spaces", &TomlValue::StrArray(list), &format!("Removed startup space \"{removed}\"."));
}

pub fn toggle_sidebar_visible(s: &mut State) {
    s.config.sidebar.visible = !s.config.sidebar.visible;
    let on = s.config.sidebar.visible;
    persist_config(s, Some("sidebar"), "visible", &TomlValue::Bool(on), if on { "Sidebar shown by default on launch." } else { "Sidebar hidden by default on launch." });
}

pub fn toggle_sidebar_extensions(s: &mut State) {
    s.config.sidebar.extensions = !s.config.sidebar.extensions;
    let on = s.config.sidebar.extensions;
    persist_config(s, Some("sidebar"), "extensions", &TomlValue::Bool(on), if on { "Extension buttons shown in address pill." } else { "Extension buttons hidden in address pill." });
}

pub fn set_sidebar_popup(s: &mut State, side: &str) {
    s.config.sidebar.popup = side.to_string();
    s.apply_config();
    persist_config(s, Some("sidebar"), "popup", &TomlValue::Str(side.into()), &format!("Extension popup corner: {}", cap_title(side)));
}

pub fn apply_downloads_folder(s: &mut State) {
    let folder = s.settings.downloads_folder.text.trim().to_string();
    if folder.is_empty() {
        set_feedback(s, "Downloads folder cannot be empty.", true);
        return;
    }
    s.config.downloads.folder = folder.clone();
    s.apply_config();
    persist_config(s, Some("downloads"), "folder", &TomlValue::Str(folder), "Downloads folder saved.");
}

pub fn toggle_downloads_sidebar(s: &mut State) {
    s.config.downloads.sidebar = !s.config.downloads.sidebar;
    let on = s.config.downloads.sidebar;
    persist_config(s, Some("downloads"), "sidebar", &TomlValue::Bool(on), if on { "Download cards shown in sidebar." } else { "Download cards hidden in sidebar." });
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
    persist_config(s, Some("mods"), "enabled", &TomlValue::Bool(on), if on { "Luau mods enabled." } else { "Luau mods disabled." });
}

/// Commits a recorded chord for `id`, updating `keys.toml` and `State.keymap` immediately.
/// Refuses if another command already owns `chord` so bindings are never silently stolen.
pub fn record_chord(s: &mut State, id: &str, chord: Chord) {
    if let Some(other) = s.keymap.lookup(&chord)
        && other != id
    {
        let other_name = BINDINGS.iter().find(|(b, _, _)| *b == other).map(|(_, t, _)| *t).unwrap_or(other);
        set_feedback(s, format!("{} is already used by {other_name}. Unbind it first.", chord.glyphs()), true);
        return;
    }
    let chord_text = chord.text();
    let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();
    let path = s.dir.join("keys.toml");
    let src = if s.dir.as_os_str() == "/nonexistent" {
        String::new()
    } else {
        std::fs::read_to_string(&path).unwrap_or_default()
    };
    let next_src = lointain_core::config_edit::set_key_binding(&src, id, Some(&[chord_text.clone()]));
    match Keymap::parse(&next_src, &actions) {
        Ok(km) => {
            s.set_keymap(km);
            s.settings.recording_key = None;
            if s.dir.as_os_str() != "/nonexistent" {
                let _ = save_key_binding(&path, id, Some(&[chord_text]));
            }
            set_feedback(s, format!("Shortcut updated to {}.", chord.glyphs()), false);
        }
        Err(e) => {
            set_feedback(s, e, true);
        }
    }
}

pub fn unbind_key(s: &mut State, id: &str) {
    let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();
    let path = s.dir.join("keys.toml");
    let src = if s.dir.as_os_str() == "/nonexistent" {
        String::new()
    } else {
        std::fs::read_to_string(&path).unwrap_or_default()
    };
    let next_src = lointain_core::config_edit::set_key_binding(&src, id, Some(&[]));
    if let Ok(km) = Keymap::parse(&next_src, &actions) {
        s.set_keymap(km);
        s.settings.recording_key = None;
        if s.dir.as_os_str() != "/nonexistent" {
            let _ = save_key_binding(&path, id, Some(&[]));
        }
        set_feedback(s, format!("Unbound {id}."), false);
    }
}

pub fn reset_key(s: &mut State, id: &str) {
    let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();
    let path = s.dir.join("keys.toml");
    let src = if s.dir.as_os_str() == "/nonexistent" {
        String::new()
    } else {
        std::fs::read_to_string(&path).unwrap_or_default()
    };
    let next_src = lointain_core::config_edit::set_key_binding(&src, id, None);
    if let Ok(km) = Keymap::parse(&next_src, &actions) {
        s.set_keymap(km);
        s.settings.recording_key = None;
        if s.dir.as_os_str() != "/nonexistent" {
            let _ = save_key_binding(&path, id, None);
        }
        set_feedback(s, format!("Reset {id} to default."), false);
    }
}

pub fn reset_all_defaults(s: &mut State) {
    let def = Config::default();
    s.config = def.clone();
    s.settings.sync_from(&def, s.b.current().color.as_deref());
    s.settings.reset_armed = false;
    s.apply_config();
    s.apply_theme();
    if s.dir.as_os_str() != "/nonexistent" {
        let path = s.dir.join("config.toml");
        let _ = lointain_core::config_edit::write_preserving_symlink(&path, lointain_core::config::DEFAULT_FILE);
    }
    set_feedback(s, "All settings reset to defaults.", false);
}

/// Handles keyboard events while the Settings tab is active (returns true if consumed).
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.settings_active() {
        return false;
    }
    if let Some(id) = s.settings.recording_key.clone() {
        if ev.key == Key::Escape {
            s.settings.recording_key = None;
            set_feedback(s, "Shortcut recording cancelled.", false);
            tx.animated();
            return true;
        }
        if let Some(chord) = crate::chord_of(ev) {
            record_chord(s, &id, chord);
            tx.animated();
            return true;
        }
        // Plain letter without modifier: tell the user cleanly.
        if matches!(ev.key, Key::Text(_) | Key::Enter | Key::Backspace) {
            set_feedback(s, "Shortcuts need ⌘, ⌃, or ⌥ (only F1–F20 can stand alone).", true);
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

// ---- view ---------------------------------------------------------------------------------------

/// Renders the Settings tab inside Lointain's page card (or inside one pane of a split).
pub fn view(s: &State, l: &Look, reduced_transparency: bool, width_override: Option<f32>) -> El {
    let card_w = width_override.unwrap_or_else(|| s.slot.map(|r| r[2]).unwrap_or(1040.0));
    let compact_layout = card_w < 680.0;
    let query = s.settings.search.text.trim().to_ascii_lowercase();
    let searching = !query.is_empty();

    let header = header_bar(s, l, compact_layout);
    let body = if compact_layout {
        let pills = compact_nav(s, l);
        let content = content_pane(s, l, reduced_transparency, &query, searching, true);
        col().w_full().grow(1.0).min_h(0.0).child(pills).child(el().w_full().h(1.0).fill(l.line)).child(content)
    } else {
        let rail = nav_rail(s, l);
        let content = content_pane(s, l, reduced_transparency, &query, searching, false);
        row().w_full().grow(1.0).min_h(0.0).child(rail).child(el().w(1.0).h_full().fill(l.line)).child(content)
    };

    let mut root = col()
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
        .child(body);

    // On compact widths, float feedback at the bottom so clicking a swatch never shifts controls.
    if compact_layout
        && let Some((msg, is_err)) = &s.settings.feedback
    {
        let pill_bg = if *is_err { l.accent } else { l.surface };
        let pill_fg = if *is_err { Color::WHITE } else { l.ink };
        let edge = if *is_err { (1.0, l.accent) } else { (1.0, l.line) };
        root = root.child(
            row()
                .key("settings-feedback")
                .pin(Some(12.0), None, Some(12.0), Some(12.0))
                .px(12.0)
                .py(8.0)
                .radius(s.theme.radius.control)
                .fill(pill_bg)
                .edge(edge)
                .shade(l.shadow_page)
                .child(text(msg.clone()).font(l.small()).color(pill_fg).wrap()),
        );
    }
    root
}

fn header_bar(s: &State, l: &Look, compact: bool) -> El {
    let badge_bg = if l.dark { l.space.alpha(0.24) } else { mix_oklab(l.surface, l.space, 0.24) };
    let badge_fg = if l.dark { l.space } else { mix_oklab(l.space, l.ink, 0.45) };
    let mut title_group = row()
        .gap(9.0)
        .center_y()
        .child(row().size(26.0, 26.0).center().radius(7.0).fill(badge_bg).child(icon(&icons::SETTINGS, 15.0).color(badge_fg)))
        .child(text("Settings").font(l.font(if compact { 15.0 } else { 16.0 }, 650.0).tracking(-0.2)).color(l.ink));
    if !compact {
        let hint = s.keymap.hint("settings.open");
        if !hint.is_empty() {
            title_group = title_group.child(crate::view::chord(l, &hint));
        }
    }

    let mut search_box = row()
        .key("settings-search-box")
        .w(if compact { 150.0 } else { 260.0 })
        .min_w(110.0)
        .h(30.0)
        .px(9.0)
        .gap(6.0)
        .center_y()
        .radius(s.theme.radius.control)
        .fill(l.wash(0.055))
        .border(1.0, l.line)
        .child(icon(&icons::SEARCH, 13.0).color(l.muted))
        .child(
            text_input(&s.settings.search, l.small())
                .key("settings-search")
                .label("Search settings")
                .placeholder(if compact { "Search…" } else { "Search settings…" }, l.muted)
                .color(l.ink)
                .caret(l.accent, l.accent.alpha(0.3))
                .grow(1.0)
                .h(26.0)
                .align_y(rune::Align::Center)
                .on_edit(|s: &mut State| &mut s.settings.search)
                .on_input_change(|_s: &mut State, tx| tx.instant()),
        );
    if !s.settings.search.text.is_empty() {
        search_box = search_box.child(
            row()
                .key("settings-search-clear")
                .size(20.0, 20.0)
                .center()
                .radius(5.0)
                .role("button")
                .label("Clear search")
                .cursor(Cursor::Pointer)
                .hover_fill(l.wash(0.10))
                .on_press_tx(|s: &mut State, tx| {
                    s.settings.search = TextEdit::new("");
                    tx.animated();
                })
                .child(icon(&icons::CLOSE, 11.0).color(l.muted)),
        );
    }

    let mut done = row()
        .key("settings-done")
        .role("button")
        .label("Close settings tab")
        .h(30.0)
        .px(if compact { 10.0 } else { 11.0 })
        .gap(7.0)
        .center_y()
        .radius(s.theme.radius.control)
        .fill(l.wash(0.06))
        .hover_fill(l.wash(0.11))
        .cursor(Cursor::Pointer)
        .on_press_tx(|s: &mut State, tx| {
            s.close_settings();
            tx.animated();
        })
        .child(text("Close").font(l.font(12.5, 600.0)).color(l.ink));
    if !compact {
        let close_hint = s.keymap.hint("tab.close");
        if !close_hint.is_empty() {
            done = done.child(crate::view::chord(l, &close_hint));
        }
    }

    let mut bar = row()
        .w_full()
        .h(if compact { 46.0 } else { 52.0 })
        .px(if compact { 12.0 } else { 20.0 })
        .gap(if compact { 8.0 } else { 12.0 })
        .center_y()
        .fill(l.wash(0.025))
        .child(title_group);

    if !compact
        && let Some((msg, is_err)) = &s.settings.feedback
    {
        let pill_bg = if *is_err { l.accent.alpha(0.14) } else { l.space.alpha(if l.dark { 0.22 } else { 0.14 }) };
        let pill_fg = if *is_err { l.accent } else if l.dark { l.ink } else { mix_oklab(l.space, l.ink, 0.55) };
        bar = bar.child(
            row()
                .key("settings-feedback")
                .h(24.0)
                .px(10.0)
                .center_y()
                .radius(12.0)
                .fill(pill_bg)
                .child(text(msg.clone()).font(l.font(11.5, 550.0)).color(pill_fg).truncate().max_w(300.0)),
        );
    }

    bar.child(spacer()).child(search_box).child(done)
}

fn nav_rail(s: &State, l: &Look) -> El {
    let mut rail = col()
        .key("settings-nav")
        .role("tablist")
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
            .label(sec.title().to_string())
            .w_full()
            .h(34.0)
            .px(10.0)
            .gap(10.0)
            .center_y()
            .radius(s.theme.radius.control)
            .cursor(Cursor::Pointer)
            .on_press_tx(move |s: &mut State, tx| {
                s.settings.section = sec;
                s.settings.search = TextEdit::new("");
                s.settings.recording_key = None;
                tx.animated();
            });
        let fg = if active { l.ink } else { l.ink.alpha(0.76) };
        let ic = if active {
            if l.dark { l.space } else { mix_oklab(l.space, l.ink, 0.45) }
        } else {
            l.muted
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
        .label("Open config folder")
        .w_full()
        .h(32.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(s.theme.radius.control)
        .hover_fill(l.wash(0.06))
        .cursor(Cursor::Pointer)
        .on_press_tx(|s: &mut State, tx| s.run(Action::OpenConfig, tx))
        .child(icon(&icons::FOLDER, 14.0).color(l.muted))
        .child(text("Config folder").font(l.small()).color(l.muted));

    let chrome_btn = row()
        .key("settings-chrome-privacy")
        .role("button")
        .label("Passwords and privacy")
        .w_full()
        .h(32.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(s.theme.radius.control)
        .hover_fill(l.wash(0.06))
        .cursor(Cursor::Pointer)
        .on_press_tx(|s: &mut State, tx| {
            s.close_settings();
            s.run(Action::ChromiumSettings, tx);
        })
        .child(icon(&icons::LOCK, 14.0).color(l.muted))
        .child(text("Passwords & privacy").font(l.small()).color(l.muted).truncate());

    rail.child(spacer())
        .child(el().w_full().h(1.0).fill(l.line).my(4.0))
        .child(chrome_btn)
        .child(config_btn)
}

fn compact_nav(s: &State, l: &Look) -> El {
    let mut bar = row()
        .key("settings-nav-compact")
        .role("tablist")
        .label("Settings sections")
        .w_full()
        .h(36.0)
        .px(8.0)
        .gap(2.0)
        .justify_between()
        .center_y()
        .fill(l.wash(0.024));
    let searching = !s.settings.search.text.trim().is_empty();
    for sec in Section::ALL {
        let active = !searching && s.settings.section == sec;
        let mut pill = row()
            .key(format!("settings-nav-{}", sec.id()))
            .role("tab")
            .label(sec.title().to_string())
            .h(26.0)
            .px(7.0)
            .center()
            .radius(s.theme.radius.control)
            .cursor(Cursor::Pointer)
            .on_press_tx(move |s: &mut State, tx| {
                s.settings.section = sec;
                s.settings.search = TextEdit::new("");
                s.settings.recording_key = None;
                tx.animated();
            })
            .child(
                text(sec.short_title().to_string())
                    .font(l.font(11.0, if active { 650.0 } else { 500.0 }))
                    .color(if active { l.ink } else { l.muted }),
            );
        pill = if active {
            pill.fill(if l.dark { l.ink.alpha(0.14) } else { l.page }).border(1.0, l.line)
        } else {
            pill.hover_fill(l.wash(0.06))
        };
        bar = bar.child(pill);
    }
    bar
}

fn content_pane(s: &State, l: &Look, reduced_transparency: bool, query: &str, searching: bool, compact: bool) -> El {
    let pad = if compact { 16.0 } else { 28.0 };
    let gap = match s.settings.density {
        Density::Comfortable => 16.0,
        Density::Compact => 10.0,
    };

    let mut inner = col()
        .key(if searching { "settings-search-results".to_string() } else { format!("settings-sec-{}", s.settings.section.id()) })
        .w_full()
        .min_w(0.0)
        .max_w(680.0)
        .gap(gap);

    if searching {
        let mut any = false;
        for sec in Section::ALL {
            let cards = section_cards(s, l, sec, reduced_transparency, Some(query), compact);
            if !cards.is_empty() {
                any = true;
                inner = inner.child(text(sec.title().to_uppercase()).font(l.label()).color(l.muted));
                for card in cards {
                    inner = inner.child(card);
                }
            }
        }
        if !any {
            inner = inner.child(
                col()
                    .w_full()
                    .py(48.0)
                    .items_center()
                    .gap(12.0)
                    .child(icon(&icons::SEARCH, 26.0).color(l.muted.alpha(0.5)))
                    .child(text(format!("No settings match \"{}\"", s.settings.search.text.trim())).font(l.strong()).color(l.ink))
                    .child(
                        action_button(l, s.theme.radius.control, "Clear search", false, |s, tx| {
                            s.settings.search = TextEdit::new("");
                            tx.animated();
                        }),
                    ),
            );
        }
    } else {
        let sec = s.settings.section;
        inner = inner.child(
            col()
                .w_full()
                .gap(4.0)
                .child(text(sec.title().to_string()).font(l.font(21.0, 620.0).tracking(-0.3)).color(l.ink))
                .child(text(sec.subtitle().to_string()).font(l.small()).color(l.muted)),
        );
        for card in section_cards(s, l, sec, reduced_transparency, None, compact) {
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

fn section_cards(s: &State, l: &Look, sec: Section, reduced_transparency: bool, query: Option<&str>, compact: bool) -> Vec<El> {
    match sec {
        Section::Appearance => appearance_cards(s, l, reduced_transparency, query, compact),
        Section::General => general_cards(s, l, query, compact),
        Section::Sidebar => sidebar_cards(s, l, query, compact),
        Section::Downloads => downloads_cards(s, l, query, compact),
        Section::Shortcuts => shortcuts_cards(s, l, query, compact),
        Section::Extensions => extensions_cards(s, l, query, compact),
    }
}

// ---- Appearance section -------------------------------------------------------------------------

fn appearance_cards(s: &State, l: &Look, reduced_transparency: bool, query: Option<&str>, compact: bool) -> Vec<El> {
    let mut out = vec![];
    let r = s.theme.radius.control;

    // Live frame preview card
    if query.is_none() {
        let sp = s.b.current();
        let active_colour = if s.b.in_private() {
            if crate::private::is_night(s) { "Night".to_string() } else { "Air theme".to_string() }
        } else {
            sp.color.clone().unwrap_or_else(|| SWATCHES[sp.hue % SWATCHES.len()].to_string())
        };
        let glass_label = if s.b.in_private() && crate::private::is_night(s) {
            "Solid (Private night)".to_string()
        } else if reduced_transparency {
            "Solid (macOS Reduce Transparency)".to_string()
        } else {
            format!("Glass: {}", cap_title(&s.config.transparency))
        };
        let thumb_border = if l.dark { l.ink.alpha(0.24) } else { l.line };
        let thumb_page = if l.dark { l.ink.alpha(0.11) } else { l.page };
        let preview_sub = if s.b.in_private() && crate::private::is_night(s) {
            format!("{glass_label}  ·  Web pages: {}", cap_title(&s.config.pages.scheme))
        } else {
            format!("{glass_label}  ·  Pages: {}", cap_title(&s.config.pages.scheme))
        };
        let preview = row()
            .key("settings-appearance-preview")
            .w_full()
            .min_w(0.0)
            .padding(14.0)
            .gap(14.0)
            .center_y()
            .radius(r + 4.0)
            .fill(l.frame)
            .border(1.0, thumb_border)
            .child(
                // Mini browser frame diagram
                row()
                    .size(72.0, 46.0)
                    .padding(4.0)
                    .gap(4.0)
                    .radius(8.0)
                    .fill(l.frame)
                    .border(1.0, thumb_border)
                    .child(col().w(18.0).h_full().gap(3.0).child(el().w_full().h(6.0).radius(2.0).fill(l.wash(0.18))).child(el().w_full().h(5.0).radius(2.0).fill(l.space.alpha(0.75))).child(spacer()).child(el().size(6.0, 6.0).radius(3.0).fill(l.space)))
                    .child(el().grow(1.0).h_full().radius(5.0).fill(thumb_page).border(1.0, thumb_border)),
            )
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(
                        row()
                            .gap(7.0)
                            .center_y()
                            .child(el().size(9.0, 9.0).radius(4.5).fill(l.space))
                            .child(text(format!("{} · {}", sp.name, active_colour)).font(l.strong()).color(l.ink).truncate()),
                    )
                    .child(text(preview_sub).font(l.small()).color(l.muted).truncate()),
            );
        out.push(preview);
    }

    // Space colour card
    if matches_query(query, "space colour color tint swatch palette hex appearance") {
        if s.b.in_private() {
            out.push(group_card(
                s,
                l,
                "Space colour",
                vec![text("Private browsing keeps its own look. Switch to a normal space to pick a space colour.").font(l.small()).color(l.muted).wrap()],
            ));
        } else {
            let sp = s.b.current();
            let mut swatches = row().key("settings-swatches").gap(8.0).center_y().flex_wrap();
            for (i, name) in SWATCHES.iter().enumerate() {
                let c = color(s.theme.space_color(i));
                let on = sp.color.is_none() && sp.hue % SWATCHES.len() == i;
                let ring = mix_oklab(c, l.ink, 0.48);
                swatches = swatches.child(
                    row()
                        .key(format!("settings-swatch-{i}"))
                        .role("radio")
                        .checked(on)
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
                        .on_press_tx(move |s: &mut State, tx| {
                            crate::appearance::set_colour(s, SpaceColor::Palette(i));
                            s.settings.custom_hex = TextEdit::new("");
                            set_feedback(s, format!("Space colour: {name}."), false);
                            tx.animated();
                        })
                        .child(el().size(14.0, 14.0).radius(7.0).fill(c).border(1.0, l.line))
                        .child(text(name.to_string()).font(l.font(12.0, if on { 650.0 } else { 500.0 })).color(l.ink)),
                );
            }

            let hex_row = row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(text("Custom hex").font(l.small()).color(l.muted))
                .child(
                    row()
                        .w(124.0)
                        .h(30.0)
                        .px(9.0)
                        .center_y()
                        .radius(r)
                        .fill(l.wash(0.05))
                        .border(1.0, l.line)
                        .child(
                            text_input(&s.settings.custom_hex, l.small())
                                .key("settings-hex-input")
                                .label("Custom space hex colour")
                                .placeholder("#F2A65A", l.muted)
                                .color(l.ink)
                                .caret(l.accent, l.accent.alpha(0.3))
                                .grow(1.0)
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
                .child(action_button(l, r, "Apply", true, |s, tx| {
                    apply_custom_hex(s);
                    tx.animated();
                }));

            out.push(group_card(
                s,
                l,
                &format!("Space colour · {}", sp.name),
                vec![
                    text("Each space tints the window frame in Oklab while keeping sidebar contrast crisp.").font(l.small()).color(l.muted).wrap(),
                    swatches,
                    hex_row,
                ],
            ));
        }
    }

    // Transparency + Page scheme + Private look + Density
    let mut rows = vec![];
    if matches_query(query, "transparency glass frost window frame blur opacity appearance") {
        let solid_private = s.b.in_private() && crate::private::is_night(s);
        let disabled = solid_private || reduced_transparency;
        let note = if solid_private {
            "Private night look stays solid; change transparency from a normal space."
        } else if reduced_transparency {
            "Reduce Transparency is enabled in macOS System Settings."
        } else {
            "How much of the desktop blurs through the window frame across all spaces."
        };
        let seg = segmented(
            l,
            r,
            "settings-glass",
            &TRANSPARENCY.map(|(n, _)| (n, cap_title(n))),
            &s.config.transparency,
            disabled,
            compact,
            |s, val, tx| {
                crate::appearance::set_transparency(s, val);
                set_feedback(s, format!("Transparency: {}.", cap_title(val)), false);
                tx.animated();
            },
        );
        rows.push(setting_row(s, l, "Window transparency", note, seg, compact));
    }

    if matches_query(query, "page colour color scheme light dark system websites appearance") {
        let seg = segmented(
            l,
            r,
            "settings-scheme",
            &[("light", "Light".into()), ("system", "System".into()), ("dark", "Dark".into())],
            &s.config.pages.scheme,
            false,
            compact,
            |s, val, tx| {
                set_page_scheme(s, val);
                tx.animated();
            },
        );
        rows.push(setting_row(
            s,
            l,
            "Page colour scheme",
            "Light is the default; System follows macOS (unstyled pages may render dark-on-dark in Chromium).",
            seg,
            compact,
        ));
    }

    if matches_query(query, "private browsing look night theme dark incognito appearance") {
        let seg = segmented(
            l,
            r,
            "settings-private",
            &[("night", "Night".into()), ("theme", "Air theme".into())],
            &s.config.private.look,
            false,
            compact,
            |s, val, tx| {
                set_private_look(s, val);
                tx.animated();
            },
        );
        rows.push(setting_row(
            s,
            l,
            "Private browsing look",
            "Night uses a solid dark frame so private sessions are unmistakable; Air keeps your light look.",
            seg,
            compact,
        ));
    }

    if matches_query(query, "density compact comfortable spacing settings layout appearance") {
        let current = match s.settings.density {
            Density::Comfortable => "comfortable",
            Density::Compact => "compact",
        };
        let seg = segmented(
            l,
            r,
            "settings-density",
            &[("comfortable", "Comfortable".into()), ("compact", "Compact".into())],
            current,
            false,
            compact,
            |s, val, tx| {
                s.settings.density = if val == "compact" { Density::Compact } else { Density::Comfortable };
                tx.animated();
            },
        );
        rows.push(setting_row(s, l, "Settings density", "Adjust row spacing inside this Settings screen.", seg, compact));
    }

    if !rows.is_empty() {
        out.push(group_card(s, l, "Window & Pages", rows));
    }
    out
}

// ---- General & Search section -------------------------------------------------------------------

fn general_cards(s: &State, l: &Look, query: Option<&str>, compact: bool) -> Vec<El> {
    let mut out = vec![];
    let r = s.theme.radius.control;

    if matches_query(query, "search engine duckduckgo kagi google brave perplexity startpage custom url query general") {
        let mut grid = row().key("settings-search-presets").w_full().gap(8.0).flex_wrap();
        for p in SEARCH_PRESETS {
            let active = s.config.search.url.eq_ignore_ascii_case(p.url);
            let name = p.name;
            let url = p.url;
            let mut tile = row()
                .key(format!("settings-preset-{}", name.to_ascii_lowercase()))
                .role("radio")
                .checked(active)
                .label(format!("Search with {name}"))
                .h(46.0)
                .min_w(168.0)
                .grow(1.0)
                .px(12.0)
                .gap(8.0)
                .center_y()
                .radius(r + 1.0)
                .cursor(Cursor::Pointer)
                .on_press_tx(move |s: &mut State, tx| {
                    select_search_preset(s, name, url);
                    tx.animated();
                });
            tile = if active {
                tile.fill(l.space.alpha(if l.dark { 0.22 } else { 0.14 })).border(1.5, l.space.alpha(0.75))
            } else {
                tile.fill(l.wash(0.035)).hover_fill(l.wash(0.075)).border(1.0, l.line)
            };
            tile = tile.child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(text(name.to_string()).font(l.font(13.0, if active { 650.0 } else { 550.0 })).color(l.ink))
                    .child(text(p.host.to_string()).font(l.font(11.0, 450.0)).color(l.muted).truncate()),
            );
            if active {
                tile = tile.child(icon(&icons::CHECK, 14.0).color(if l.dark { l.space } else { mix_oklab(l.space, l.ink, 0.45) }));
            }
            grid = grid.child(tile);
        }

        let name_box = row()
            .w(if compact { 120.0 } else { 150.0 })
            .h(32.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.05))
            .border(1.0, l.line)
            .child(
                text_input(&s.settings.search_name, l.small())
                    .key("settings-search-name")
                    .label("Search engine name")
                    .placeholder("Engine name", l.muted)
                    .color(l.ink)
                    .caret(l.accent, l.accent.alpha(0.3))
                    .grow(1.0)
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
            .border(1.0, l.line)
            .child(
                text_input(&s.settings.search_url, l.small())
                    .key("settings-search-url")
                    .label("Search URL template")
                    .placeholder("https://example.com/?q={}", l.muted)
                    .color(l.ink)
                    .caret(l.accent, l.accent.alpha(0.3))
                    .grow(1.0)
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
        let save_btn = action_button(l, r, "Save", true, |s, tx| {
            apply_custom_search(s);
            tx.animated();
        });
        let custom_inputs = if compact {
            col()
                .key("settings-custom-search-compact")
                .w_full()
                .gap(8.0)
                .child(
                    col()
                        .w_full()
                        .gap(4.0)
                        .child(text("Engine name").font(l.font(11.0, 550.0)).color(l.muted))
                        .child(row().w_full().gap(8.0).center_y().child(name_box.grow(1.0)).child(save_btn)),
                )
                .child(
                    col()
                        .w_full()
                        .gap(4.0)
                        .child(text("Search URL template").font(l.font(11.0, 550.0)).color(l.muted))
                        .child(url_box.w_full()),
                )
        } else {
            row()
                .key("settings-custom-search-wide")
                .w_full()
                .gap(8.0)
                .child(col().w(150.0).gap(4.0).child(text("Engine name").font(l.font(11.0, 550.0)).color(l.muted)).child(name_box))
                .child(col().grow(1.0).min_w(0.0).gap(4.0).child(text("Search URL template").font(l.font(11.0, 550.0)).color(l.muted)).child(url_box))
                .child(col().gap(4.0).child(text(" ").font(l.font(11.0, 550.0)).color(Color::TRANSPARENT)).child(save_btn))
        };
        let custom = col()
            .w_full()
            .gap(8.0)
            .child(custom_inputs)
            .child(text("Use {} where your search words go.").font(l.font(11.0, 450.0)).color(l.muted));

        out.push(group_card(s, l, "Search engine", vec![grid, el().w_full().h(1.0).fill(l.line), custom]));
    }

    let mut startup_rows = vec![];
    if matches_query(query, "home page new tab url startup general") {
        let home_input = row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                row()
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
                            .key("settings-home-input")
                            .label("New tab home URL")
                            .placeholder("Leave empty for command bar only", l.muted)
                            .color(l.ink)
                            .caret(l.accent, l.accent.alpha(0.3))
                            .grow(1.0)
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
                    ),
            )
            .child(action_button(l, r, "Save", true, |s, tx| {
                apply_home_url(s);
                tx.animated();
            }));
        startup_rows.push(col().w_full().gap(6.0).child(text("New tab home page").font(l.strong()).color(l.ink)).child(home_input));
    }

    if matches_query(query, "restore session startup tabs spaces reopen general") {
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

    if matches_query(query, "default spaces first run workspaces startup general") {
        let mut chips = row().w_full().gap(6.0).flex_wrap().center_y();
        for (i, name) in s.config.spaces.iter().enumerate() {
            let mut chip = row()
                .h(28.0)
                .pl(10.0)
                .pr(if s.config.spaces.len() > 1 { 6.0 } else { 10.0 })
                .gap(6.0)
                .center_y()
                .radius(14.0)
                .fill(l.wash(0.06))
                .border(1.0, l.line)
                .child(text(name.clone()).font(l.small()).color(l.ink));
            if s.config.spaces.len() > 1 {
                chip = chip.child(
                    row()
                        .key(format!("settings-space-rm-{i}"))
                        .size(18.0, 18.0)
                        .center()
                        .radius(9.0)
                        .role("button")
                        .label(format!("Remove {name}"))
                        .cursor(Cursor::Pointer)
                        .hover_fill(l.wash(0.12))
                        .on_press_tx(move |s: &mut State, tx| {
                            remove_default_space(s, i);
                            tx.animated();
                        })
                        .child(icon(&icons::CLOSE, 10.0).color(l.muted)),
                );
            }
            chips = chips.child(chip);
        }
        let add_row = row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                row()
                    .w(180.0)
                    .h(30.0)
                    .px(10.0)
                    .center_y()
                    .radius(r)
                    .fill(l.wash(0.05))
                    .border(1.0, l.line)
                    .child(
                        text_input(&s.settings.new_space_name, l.small())
                            .key("settings-new-space-input")
                            .label("Add default space name")
                            .placeholder("Add space name…", l.muted)
                            .color(l.ink)
                            .caret(l.accent, l.accent.alpha(0.3))
                            .grow(1.0)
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
        startup_rows.push(
            col()
                .w_full()
                .gap(8.0)
                .child(
                    col()
                        .w_full()
                        .gap(2.0)
                        .child(text("Default first-run spaces").font(l.strong()).color(l.ink))
                        .child(text("Spaces created on a fresh profile when no saved session exists.").font(l.small()).color(l.muted).wrap()),
                )
                .child(chips)
                .child(add_row),
        );
    }

    if !startup_rows.is_empty() {
        out.push(group_card(s, l, "Startup & Spaces", startup_rows));
    }
    out
}

// ---- Sidebar section ----------------------------------------------------------------------------

fn sidebar_cards(s: &State, l: &Look, query: Option<&str>, compact: bool) -> Vec<El> {
    let mut rows = vec![];
    let r = s.theme.radius.control;

    if matches_query(query, "sidebar visible show hide launch default") {
        rows.push(setting_row(
            s,
            l,
            "Show sidebar on launch",
            "You can still toggle the sidebar anytime with ⌘S.",
            toggle_switch(l, "settings-toggle-sidebar-visible", "Show sidebar on launch", s.config.sidebar.visible, |s, tx| {
                toggle_sidebar_visible(s);
                tx.animated();
            }),
            false,
        ));
    }
    if matches_query(query, "sidebar extensions buttons address pill toolbar") {
        rows.push(setting_row(
            s,
            l,
            "Extension buttons in address pill",
            "Show installed extension icons inside the address bar.",
            toggle_switch(l, "settings-toggle-sidebar-ext", "Extension buttons in address pill", s.config.sidebar.extensions, |s, tx| {
                toggle_sidebar_extensions(s);
                tx.animated();
            }),
            false,
        ));
    }
    if matches_query(query, "sidebar extension popup corner left right position") {
        let seg = segmented(
            l,
            r,
            "settings-popup-side",
            &[("right", "Top right".into()), ("left", "Top left".into())],
            &s.config.sidebar.popup,
            false,
            compact,
            |s, val, tx| {
                set_sidebar_popup(s, val);
                tx.animated();
            },
        );
        rows.push(setting_row(
            s,
            l,
            "Extension popup placement",
            "Which corner of the page an extension popup opens from.",
            seg,
            compact,
        ));
    }

    if rows.is_empty() { vec![] } else { vec![group_card(s, l, "Sidebar behaviour", rows)] }
}

// ---- Downloads section --------------------------------------------------------------------------

fn downloads_cards(s: &State, l: &Look, query: Option<&str>, _compact: bool) -> Vec<El> {
    let mut rows = vec![];
    let r = s.theme.radius.control;

    if matches_query(query, "downloads folder path save location finder") {
        let folder_row = row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                row()
                    .grow(1.0)
                    .min_w(0.0)
                    .h(32.0)
                    .px(10.0)
                    .center_y()
                    .radius(r)
                    .fill(l.wash(0.05))
                    .border(1.0, l.line)
                    .child(
                        text_input(&s.settings.downloads_folder, l.small())
                            .key("settings-downloads-folder")
                            .label("Downloads folder")
                            .placeholder("~/Downloads", l.muted)
                            .color(l.ink)
                            .caret(l.accent, l.accent.alpha(0.3))
                            .grow(1.0)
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
                    ),
            )
            .child(action_button(l, r, "Save", true, |s, tx| {
                apply_downloads_folder(s);
                tx.animated();
            }))
            .child(action_button(l, r, "Reveal", false, |s, _tx| {
                let dir = files::resolve(&s.dir, &s.config.downloads.folder);
                let _ = std::process::Command::new("open").arg(dir).spawn();
            }));
        rows.push(
            col()
                .w_full()
                .gap(6.0)
                .child(text("Download folder").font(l.strong()).color(l.ink))
                .child(text("Files save straight here without a dialog. ~ is your home folder.").font(l.small()).color(l.muted).wrap())
                .child(folder_row),
        );
    }

    if matches_query(query, "downloads sidebar cards progress show hide") {
        rows.push(setting_row(
            s,
            l,
            "Show downloads in sidebar",
            "Display active and recent downloads as cards at the bottom of the sidebar.",
            toggle_switch(l, "settings-toggle-downloads-sidebar", "Show downloads in sidebar", s.config.downloads.sidebar, |s, tx| {
                toggle_downloads_sidebar(s);
                tx.animated();
            }),
            false,
        ));
    }

    if rows.is_empty() { vec![] } else { vec![group_card(s, l, "Downloads", rows)] }
}

// ---- Shortcuts section --------------------------------------------------------------------------

fn shortcuts_cards(s: &State, l: &Look, query: Option<&str>, compact: bool) -> Vec<El> {
    let r = s.theme.radius.control;
    let defaults = Keymap::default();
    let mut rows = vec![];

    let mut entries: Vec<(&'static str, &'static str)> = BINDINGS.iter().map(|&(id, title, _)| (id, title)).collect();
    for a in Action::ALL {
        let aid = a.id();
        if !entries.iter().any(|&(id, _)| id == aid) {
            entries.push((aid, a.title()));
        }
    }

    for (id, title) in entries {
        let current = s.keymap.chords(id);
        let glyphs: String = current.iter().map(Chord::glyphs).collect::<Vec<_>>().join(" ");
        if !matches_query(query, &format!("shortcuts keys keybindings {id} {title} {glyphs}")) {
            continue;
        }
        let default_chords = defaults.chords(id);
        let modified = current != default_chords;
        let recording = s.settings.recording_key.as_deref() == Some(id);
        let id_owned = id.to_string();

        let mut keys_view = row().gap(4.0).center_y();
        if recording {
            keys_view = keys_view.child(
                row()
                    .h(24.0)
                    .px(9.0)
                    .center_y()
                    .radius(6.0)
                    .fill(l.space.alpha(if l.dark { 0.30 } else { 0.18 }))
                    .border(1.0, l.space.alpha(0.7))
                    .child(text("Press shortcut…").font(l.font(11.0, 600.0)).color(l.ink)),
            );
        } else if current.is_empty() {
            keys_view = keys_view.child(text("Unbound").font(l.small()).color(l.muted));
        } else {
            for ch in &current {
                keys_view = keys_view.child(crate::view::chord(l, &ch.glyphs()));
            }
        }

        let mut actions_row = row().gap(4.0).center_y();
        let rec_id = id_owned.clone();
        actions_row = actions_row.child(
            small_chip_btn(
                l,
                format!("settings-key-record-{id}"),
                if recording { "Cancel" } else { "Edit" },
                recording,
                move |s, tx| {
                    if s.settings.recording_key.as_deref() == Some(rec_id.as_str()) {
                        s.settings.recording_key = None;
                    } else {
                        s.settings.recording_key = Some(rec_id.clone());
                        s.settings.feedback = None;
                    }
                    tx.animated();
                },
            ),
        );
        if !current.is_empty() && !recording {
            let unb_id = id_owned.clone();
            actions_row = actions_row.child(
                row()
                    .key(format!("settings-key-unbind-{id}"))
                    .role("button")
                    .label(format!("Unbind {title}"))
                    .size(22.0, 22.0)
                    .center()
                    .radius(5.0)
                    .hover_fill(l.wash(0.10))
                    .cursor(Cursor::Pointer)
                    .on_press_tx(move |s: &mut State, tx| {
                        unbind_key(s, &unb_id);
                        tx.animated();
                    })
                    .child(icon(&icons::CLOSE, 11.0).color(l.muted)),
            );
        }
        if modified && !recording {
            let rst_id = id_owned.clone();
            actions_row = actions_row.child(small_chip_btn(l, format!("settings-key-reset-{id}"), "Reset", false, move |s, tx| {
                reset_key(s, &rst_id);
                tx.animated();
            }));
        }

        let label_col = if compact {
            col().grow(1.0).min_w(0.0).child(text(title.to_string()).font(l.small()).color(l.ink).truncate())
        } else {
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(title.to_string()).font(l.body()).color(l.ink).truncate())
                .child(text(id.to_string()).font(l.font(10.5, 450.0)).color(l.muted).truncate())
        };

        let r_el = row()
            .key(format!("settings-key-row-{id}-{}", if compact { "c" } else { "w" }))
            .w_full()
            .min_w(0.0)
            .min_h(match (compact, s.settings.density) {
                (true, _) => 32.0,
                (false, Density::Comfortable) => 38.0,
                (false, Density::Compact) => 30.0,
            })
            .py(if compact { 4.0 } else { 6.0 })
            .gap(if compact { 6.0 } else { 10.0 })
            .center_y()
            .radius(r)
            .fill(if recording { l.space.alpha(if l.dark { 0.16 } else { 0.10 }) } else { Color::TRANSPARENT })
            .hover_fill(if recording { l.space.alpha(if l.dark { 0.18 } else { 0.12 }) } else { l.wash(0.04) })
            .child(label_col)
            .child(keys_view)
            .child(actions_row);
        if !rows.is_empty() {
            rows.push(el().w_full().h(1.0).fill(l.line));
        }
        rows.push(r_el);
    }

    if rows.is_empty() {
        return vec![];
    }

    let list_col = col().w_full().min_w(0.0).gap(0.0).children(rows);
    let footer = row()
        .w_full()
        .min_w(0.0)
        .pt(2.0)
        .gap(10.0)
        .center_y()
        .child(text("Changes write directly to keys.toml and apply immediately.").font(l.small()).color(l.muted).wrap().grow(1.0).min_w(0.0))
        .child(action_button(l, r, "Open keys.toml", false, |s, tx| {
            s.open_keys();
            tx.animated();
        }));
    vec![group_card(s, l, "Keyboard shortcuts", vec![list_col, el().w_full().h(1.0).fill(l.line), footer])]
}

// ---- Extensions & Mods section ------------------------------------------------------------------

fn extensions_cards(s: &State, l: &Look, query: Option<&str>, compact: bool) -> Vec<El> {
    let mut out = vec![];
    let r = s.theme.radius.control;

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
            mod_rows.push(text("No mod commands loaded. Add .luau files in mods/ to register custom commands.").font(l.small()).color(l.muted).wrap());
        } else {
            let mut list = row().w_full().gap(6.0).flex_wrap();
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
        out.push(group_card(s, l, "Luau mods", mod_rows));
    }

    if matches_query(query, "extensions chrome unpacked addon plugin privacy passwords chromium") {
        let mut ext_rows: Vec<El> = vec![];
        if s.extensions.is_empty() {
            ext_rows.push(
                text("No unpacked extensions loaded. Startup extensions listed in config.toml apply at the next launch.")
                    .font(l.small())
                    .color(l.muted)
                    .wrap(),
            );
        } else {
            for e in &s.extensions {
                let status = if e.popup { "Popup ready" } else { "Background" };
                ext_rows.push(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .h(34.0)
                        .px(10.0)
                        .gap(10.0)
                        .center_y()
                        .radius(r)
                        .fill(l.wash(0.04))
                        .child(icon(&icons::PUZZLE, 14.0).color(l.muted))
                        .child(text(e.name.clone()).font(l.strong()).color(l.ink).truncate().grow(1.0).min_w(0.0))
                        .child(text(status.to_string()).font(l.small()).color(l.muted)),
                );
            }
            ext_rows.push(
                text("Startup extension list changes in config.toml apply at the next launch.")
                    .font(l.small())
                    .color(l.muted)
                    .wrap(),
            );
        }

        let mut links = row().w_full().gap(8.0).flex_wrap().child(action_button(l, r, "Manage extensions", false, |s, tx| {
            s.close_settings();
            s.run(Action::Extensions, tx);
        }));
        if compact {
            links = links
                .child(action_button(l, r, "Passwords & privacy", false, |s, tx| {
                    s.close_settings();
                    s.run(Action::ChromiumSettings, tx);
                }))
                .child(action_button(l, r, "Config folder", false, |s, tx| s.run(Action::OpenConfig, tx)));
        }
        ext_rows.push(links);
        out.push(group_card(s, l, "Chrome extensions", ext_rows));
    }

    if matches_query(query, "reset defaults config restore factory") {
        let reset_row = if s.settings.reset_armed {
            row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .flex_wrap()
                .center_y()
                .child(text("Reset config.toml to Lointain's defaults?").font(l.small()).color(l.accent).wrap().grow(1.0).min_w(0.0))
                .child(
                    row()
                        .key("settings-reset-confirm")
                        .role("button")
                        .label("Confirm reset defaults")
                        .h(28.0)
                        .px(11.0)
                        .center_y()
                        .radius(r)
                        .fill(l.accent)
                        .cursor(Cursor::Pointer)
                        .on_press_tx(|s: &mut State, tx| {
                            reset_all_defaults(s);
                            tx.animated();
                        })
                        .child(text("Confirm reset").font(l.font(12.0, 650.0)).color(Color::WHITE)),
                )
                .child(action_button(l, r, "Cancel", false, |s, tx| {
                    s.settings.reset_armed = false;
                    tx.animated();
                }))
        } else {
            setting_row(
                s,
                l,
                "Reset settings to defaults",
                "Restores default config.toml values (your tabs and spaces stay untouched).",
                row()
                    .key("settings-reset-btn")
                    .role("button")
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
                    .on_press_tx(|s: &mut State, tx| {
                        s.settings.reset_armed = true;
                        tx.animated();
                    })
                    .child(icon(&icons::ROTATE_CCW, 13.0).color(l.muted))
                    .child(text("Reset defaults").font(l.font(12.0, 550.0)).color(l.ink)),
                compact,
            )
        };
        out.push(group_card(s, l, "Reset", vec![reset_row]));
    }
    out
}

// ---- reusable primitives ------------------------------------------------------------------------

fn group_card(s: &State, l: &Look, heading: &str, children: Vec<El>) -> El {
    let pad = match s.settings.density {
        Density::Comfortable => 16.0,
        Density::Compact => 11.0,
    };
    let gap = match s.settings.density {
        Density::Comfortable => 13.0,
        Density::Compact => 8.0,
    };
    let mut c = col()
        .key(format!("settings-card-{}", heading.to_ascii_lowercase().replace(' ', "-")))
        .w_full()
        .min_w(0.0)
        .padding(pad)
        .gap(gap)
        .radius(s.theme.radius.control + 4.0)
        .fill(l.surface)
        .border(1.0, l.line)
        .child(text(heading.to_uppercase()).font(l.label()).color(l.muted));
    for ch in children {
        c = c.child(ch);
    }
    c
}

fn setting_row(s: &State, l: &Look, title: &str, desc: &str, control: El, stack: bool) -> El {
    let _ = s;
    let info = col()
        .gap(2.0)
        .child(text(title.to_string()).font(l.strong()).color(l.ink))
        .child(text(desc.to_string()).font(l.small()).color(l.muted).wrap());
    if stack {
        col().w_full().gap(8.0).child(info.w_full()).child(control)
    } else {
        row().w_full().gap(16.0).center_y().child(info.grow(1.0).min_w(0.0)).child(control)
    }
}

fn toggle_switch(l: &Look, key: &'static str, label: &'static str, on: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let track = if on {
        if l.dark { l.space } else { mix_oklab(l.space, l.ink, 0.25) }
    } else {
        l.wash(0.18)
    };
    let thumb_x = if on { 18.0 } else { 2.0 };
    el()
        .key(key)
        .role("switch")
        .checked(on)
        .label(label.to_string())
        .size(38.0, 22.0)
        .radius(11.0)
        .fill(track)
        .cursor(Cursor::Pointer)
        .on_press_tx(f)
        .child(
            el()
                .size(18.0, 18.0)
                .radius(9.0)
                .fill(Color::WHITE)
                .shadow(0.0, 2.0, Color::BLACK.alpha(0.22))
                .pin(Some(thumb_x), Some(2.0), None, None)
                .transition(Transition::none()),
        )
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
    let mut bar = row().padding(2.0).gap(2.0).radius(r).fill(l.wash(0.06));
    if stretch {
        bar = bar.w_full();
    }
    for &(val, ref label) in options {
        let on = current.eq_ignore_ascii_case(val) && !disabled;
        let mut b = row()
            .key(format!("{key_prefix}-{val}"))
            .role("radio")
            .checked(on)
            .aria_disabled(disabled)
            .label(label.clone())
            .h(26.0)
            .px(if stretch { 6.0 } else { 10.0 })
            .center()
            .radius((r - 2.0).max(3.0))
            .child(text(label.clone()).font(l.font(12.0, if on { 650.0 } else { 500.0 })).color(if on { l.ink } else { l.muted }).truncate());
        if stretch {
            b = b.grow(1.0).w(0.0).min_w(0.0);
        }
        if !disabled {
            b = b.cursor(Cursor::Pointer).on_press_tx(move |s: &mut State, tx| on_pick(s, val, tx));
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
        .label(label.to_string())
        .h(30.0)
        .px(12.0)
        .center()
        .radius(r)
        .fill(bg)
        .hover_fill(hover)
        .border(1.0, if primary { l.space.alpha(0.45) } else { l.line })
        .cursor(Cursor::Pointer)
        .on_press_tx(f)
        .child(text(label.to_string()).font(l.font(12.0, if primary { 650.0 } else { 550.0 })).color(fg))
}

fn small_chip_btn(l: &Look, key: String, label: &str, active: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row()
        .key(key)
        .role("button")
        .label(label.to_string())
        .h(22.0)
        .px(7.0)
        .center()
        .radius(5.0)
        .fill(if active { l.space.alpha(0.24) } else { Color::TRANSPARENT })
        .hover_fill(l.wash(0.09))
        .cursor(Cursor::Pointer)
        .on_press_tx(f)
        .child(text(label.to_string()).font(l.font(11.0, if active { 650.0 } else { 500.0 })).color(if active { l.ink } else { l.muted }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn settings_renders_without_overflow_at_desktop_and_minimum_sizes() {
        for size in [(1320.0, 860.0), (720.0, 480.0)] {
            for sec in Section::ALL {
                let mut s = State::demo();
                s.open_settings();
                s.settings.section = sec;
                let mut rt = Runtime::new(s, crate::view::view, size, Env::new(true, 1.0));
                rt.frame(0.0);
                rt.frame(1.0);
                let elems = rt.elements();
                let root = elems.iter().find(|e| e.path.ends_with("/settings-root") && !e.exiting).expect("settings-root").rect;
                let content = elems.iter().find(|e| e.path.ends_with("/settings-content") && !e.exiting).expect("settings-content").rect;
                assert!(root[2] > 300.0 && root[3] > 300.0, "{sec:?} {size:?}: tiny settings card {root:?}");
                assert!(root[0] + root[2] <= size.0 + 0.5, "{sec:?} {size:?}: settings-root {root:?} overflows window width {}", size.0);
                assert!(content[2] > 300.0 && content[3] > 180.0, "{sec:?} {size:?}: collapsed content pane {content:?}");
                for el in elems.iter().filter(|e| e.path.contains("/settings-root/") && !e.exiting) {
                    assert!(
                        el.rect[0] >= root[0] - 1.0 && el.rect[0] + el.rect[2] <= root[0] + root[2] + 1.0,
                        "{sec:?} {size:?}: {} {:?} overflows settings-root {:?}",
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
        select_search_preset(&mut s, "Kagi", "https://kagi.com/search?q={}");
        set_page_scheme(&mut s, "dark");
        set_private_look(&mut s, "theme");
        toggle_restore_session(&mut s);
        toggle_sidebar_extensions(&mut s);
        set_sidebar_popup(&mut s, "left");
        toggle_downloads_sidebar(&mut s);
        toggle_mods_enabled(&mut s);

        let raw = std::fs::read_to_string(dir.join("config.toml")).unwrap();
        assert!(raw.starts_with("# Lointain settings."), "comments preserved");
        let parsed = Config::parse(&raw).expect("persisted config parses");
        assert_eq!(parsed.search.name, "Kagi");
        assert_eq!(parsed.search.url, "https://kagi.com/search?q={}");
        assert_eq!(parsed.pages.scheme, "dark");
        assert_eq!(parsed.private.look, "theme");
        assert!(!parsed.restore_session);
        assert!(!parsed.sidebar.extensions);
        assert_eq!(parsed.sidebar.popup, "left");
        assert!(!parsed.downloads.sidebar);
        assert!(!parsed.mods.enabled);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keybind_record_unbind_and_reset_update_keymap_and_keys_toml() {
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

        // Attempting to bind an already-owned chord (⌘T owned by bar.open) is refused cleanly.
        let taken = Chord::parse("cmd+t").unwrap();
        record_chord(&mut s, "find.open", taken);
        assert_eq!(s.keymap.hint("bar.open"), "⌘T");
        assert_eq!(s.keymap.hint("find.open"), "⌘F");
        assert!(s.settings.feedback.as_ref().is_some_and(|(m, err)| *err && m.contains("Command bar")));

        unbind_key(&mut s, "sidebar.toggle");
        assert_eq!(s.keymap.hint("sidebar.toggle"), "");

        reset_key(&mut s, "sidebar.toggle");
        assert_eq!(s.keymap.hint("sidebar.toggle"), "⌘S");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
