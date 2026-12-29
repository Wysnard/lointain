//! Comment-preserving TOML patching for `config.toml` and `keys.toml`, plus search presets and
//! field validation. Every edit validates the existing file before patching, validates the
//! resulting TOML before writing, and preserves comments, inline notes, key order, line endings
//! (LF or CRLF), file permissions, and dotfiles symlinks.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::commands::Action;
use crate::config::Config;
use crate::keys::{Chord, Keymap};

/// A typed TOML scalar or string array written into `config.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TomlValue {
    Str(String),
    Bool(bool),
    /// A whole number (minutes for `tabs.sleep_after`).
    Int(u32),
    StrArray(Vec<String>),
}

impl TomlValue {
    pub fn format(&self) -> String {
        match self {
            TomlValue::Str(s) => format!("\"{}\"", escape_toml_str(s)),
            TomlValue::Bool(b) => if *b { "true" } else { "false" }.to_string(),
            TomlValue::Int(n) => n.to_string(),
            TomlValue::StrArray(items) => {
                let inner: Vec<String> = items.iter().map(|s| format!("\"{}\"", escape_toml_str(s))).collect();
                format!("[{}]", inner.join(", "))
            }
        }
    }
}

fn escape_toml_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7F => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Curated search engine preset shown in Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchPreset {
    pub name: &'static str,
    pub url: &'static str,
    pub host: &'static str,
}

pub const SEARCH_PRESETS: &[SearchPreset] = &[
    SearchPreset { name: "DuckDuckGo", url: "https://duckduckgo.com/?q={}", host: "duckduckgo.com" },
    SearchPreset { name: "Kagi", url: "https://kagi.com/search?q={}", host: "kagi.com" },
    SearchPreset { name: "Google", url: "https://www.google.com/search?q={}", host: "google.com" },
    SearchPreset { name: "Brave", url: "https://search.brave.com/search?q={}", host: "search.brave.com" },
    SearchPreset { name: "Perplexity", url: "https://www.perplexity.ai/search?q={}", host: "perplexity.ai" },
    SearchPreset { name: "Startpage", url: "https://www.startpage.com/do/search?q={}", host: "startpage.com" },
];

/// Validates a search URL template: must use http/https (case-insensitive), have a host, and
/// include `{}` for the query.
pub fn validate_search_url(url: &str) -> Result<(), &'static str> {
    let t = url.trim();
    if t.is_empty() {
        return Err("Search URL cannot be empty.");
    }
    if t.chars().any(char::is_whitespace) {
        return Err("Search URL cannot contain spaces.");
    }
    let lower = t.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .ok_or("Search URL must start with https:// or http://.")?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() || host.contains('{') || host.contains('}') {
        return Err("Search URL must include a valid host name.");
    }
    if !t.contains("{}") {
        return Err("Search URL must include {} where the search words go.");
    }
    Ok(())
}

/// Any inline `# …` comment at the end of a TOML line (with its leading spaces), ignoring `#`
/// inside double- or single-quoted strings.
fn inline_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_double && !in_single => {
                let start = line[..idx].trim_end_matches([' ', '\t']).len();
                return &line[start..];
            }
            _ => {}
        }
    }
    ""
}

/// Counts unmatched `[` minus `]` outside double- or single-quoted strings and comments on a line.
fn bracket_delta(line: &str) -> i32 {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    let mut delta = 0i32;
    for ch in line.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_double && !in_single => break,
            '[' if !in_double && !in_single => delta += 1,
            ']' if !in_double && !in_single => delta -= 1,
            _ => {}
        }
    }
    delta
}

/// Parses a `[table]` header line, returning the trimmed table name (ignoring inline comments).
fn table_header(line: &str) -> Option<&str> {
    let t = line.trim_start();
    if !t.starts_with('[') || t.starts_with("[[") {
        return None;
    }
    let rest = &t[1..];
    let end = rest.find(']')?;
    let after = rest[end + 1..].trim();
    if !after.is_empty() && !after.starts_with('#') {
        return None;
    }
    Some(rest[..end].trim())
}

/// True if `line` assigns `key = ...` (exact bare or quoted key match).
fn is_key_assignment(line: &str, key: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with('#') || t.starts_with('[') {
        return false;
    }
    if let Some(rest) = t.strip_prefix('"').and_then(|s| s.strip_prefix(key)).and_then(|s| s.strip_prefix('"')) {
        return rest.trim_start().starts_with('=');
    }
    let Some(after) = t.strip_prefix(key) else { return false };
    let trimmed = after.trim_start();
    if !trimmed.starts_with('=') {
        return false;
    }
    after.starts_with('=') || after.starts_with(' ') || after.starts_with('\t')
}

/// Rewrites `key` in `src` (either top-level when `table` is `None`, or inside `[table]`).
/// Handles multi-line arrays cleanly, strips a leading UTF-8 BOM if present, and keeps every
/// other line, comment, inline comment, and LF/CRLF line ending untouched.
pub fn set_config_key(src: &str, table: Option<&str>, key: &str, value: &TomlValue) -> String {
    let src = src.strip_prefix('\u{FEFF}').unwrap_or(src);
    let eol = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let base = format!("{key} = {}", value.format());
    let mut out: Vec<String> = Vec::new();
    let mut current_table: Option<String> = None;
    let mut done = false;
    let mut target_table_found = false;
    let mut target_table_last_content: Option<usize> = None;
    let mut skip_brackets: i32 = 0;

    for l in src.lines() {
        if skip_brackets > 0 {
            skip_brackets += bracket_delta(l);
            continue;
        }
        if let Some(hdr) = table_header(l) {
            current_table = Some(hdr.to_string());
            if table.is_some_and(|t| t == hdr) {
                target_table_found = true;
                target_table_last_content = Some(out.len());
            }
            out.push(l.to_string());
            continue;
        }
        let in_target = current_table.as_deref() == table;
        if in_target && !done && is_key_assignment(l, key) {
            let rhs = l.split_once('=').map(|(_, r)| r).unwrap_or("");
            let delta = bracket_delta(rhs);
            if delta > 0 {
                skip_brackets = delta;
                out.push(base.clone());
            } else {
                out.push(format!("{base}{}", inline_comment(l)));
            }
            done = true;
            if table.is_some() {
                target_table_last_content = Some(out.len() - 1);
            }
        } else {
            out.push(l.to_string());
            if in_target && table.is_some() && !l.trim().is_empty() {
                target_table_last_content = Some(out.len() - 1);
            }
        }
    }

    if !done {
        match table {
            None => {
                let insert_at = out
                    .iter()
                    .take_while(|l| {
                        let t = l.trim();
                        t.is_empty() || t.starts_with('#')
                    })
                    .count();
                out.insert(insert_at, base);
            }
            Some(tbl) => {
                if target_table_found {
                    let at = target_table_last_content.map(|i| i + 1).unwrap_or(out.len());
                    out.insert(at, base);
                } else {
                    if !out.is_empty() && !out.last().is_some_and(|l| l.trim().is_empty()) {
                        out.push(String::new());
                    }
                    out.push(format!("[{tbl}]"));
                    out.push(base);
                }
            }
        }
    }

    let mut text = out.join(eol);
    if !text.is_empty() {
        text.push_str(eol);
    }
    text
}

/// True if `line` in `keys.toml` assigns `id` (either `"id" = ...` or `id = ...`) at top level.
fn is_keys_assignment(line: &str, id: &str) -> bool {
    is_key_assignment(line, id)
}

/// Updates or removes a shortcut binding in `keys.toml` while preserving comments and other keys.
/// New bindings are inserted before the first `[table]` header so table sections never swallow them.
/// A line that names the command by an earlier id ([`crate::commands::OLD_IDS`]) is its line too.
pub fn set_key_binding(src: &str, id: &str, chords: Option<&[String]>) -> String {
    let src = src.strip_prefix('\u{FEFF}').unwrap_or(src);
    let eol = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let id = crate::commands::current_id(id);
    let names: Vec<&str> = std::iter::once(id).chain(crate::commands::OLD_IDS.iter().filter(|(_, now)| *now == id).map(|(old, _)| *old)).collect();
    let formatted = chords.map(|list| match list {
        [] => format!("\"{id}\" = \"\""),
        [one] => format!("\"{id}\" = \"{}\"", escape_toml_str(one)),
        many => {
            let items: Vec<String> = many.iter().map(|c| format!("\"{}\"", escape_toml_str(c))).collect();
            format!("\"{id}\" = [{}]", items.join(", "))
        }
    });

    let mut out: Vec<String> = Vec::new();
    let mut in_table = false;
    let mut first_table_idx: Option<usize> = None;
    let mut done = false;
    let mut skip_array_depth = 0i32;
    for l in src.lines() {
        if skip_array_depth > 0 {
            skip_array_depth = (skip_array_depth + bracket_delta(l)).max(0);
            continue;
        }
        if table_header(l).is_some() {
            if first_table_idx.is_none() {
                first_table_idx = Some(out.len());
            }
            in_table = true;
            out.push(l.to_string());
            continue;
        }
        if !in_table && names.iter().any(|n| is_keys_assignment(l, n)) {
            if !done {
                if let Some(ref line) = formatted {
                    out.push(format!("{line}{}", inline_comment(l)));
                }
                done = true;
            }
            if let Some((_, rhs)) = l.split_once('=') {
                skip_array_depth = bracket_delta(rhs).max(0);
            }
        } else {
            out.push(l.to_string());
        }
    }

    if !done
        && let Some(line) = formatted
    {
        if let Some(idx) = first_table_idx {
            out.insert(idx, line);
        } else {
            out.push(line);
        }
    }

    let mut text = out.join(eol);
    if !text.is_empty() {
        text.push_str(eol);
    }
    text
}

/// `src` with every shortcut back to its default: no command, listed or not, keeps a line.
pub fn reset_key_bindings(src: &str) -> String {
    let unlisted = crate::commands::Action::UNLISTED.map(|a| a.id());
    let ids = crate::settings::all_shortcut_commands().into_iter().map(|(id, _)| id).chain(unlisted);
    ids.fold(src.to_string(), |src, id| set_key_binding(&src, id, None))
}

/// Resolves symlinks so rewriting a config file edits the real target (preserving dotfiles
/// symlinks) and refuses cleanly when the target lives in a read-only store.
pub fn resolve_target(path: &Path) -> PathBuf {
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        if let Ok(real) = std::fs::canonicalize(path) {
            return real;
        }
        if let Ok(link) = std::fs::read_link(path) {
            return if link.is_absolute() {
                link
            } else {
                path.parent().map(|p| p.join(&link)).unwrap_or(link)
            };
        }
    }
    path.to_path_buf()
}

/// Reads an existing text file. Only `NotFound` is treated as an empty file; any other error
/// (invalid UTF-8, permission denied, I/O error) is returned so we never clobber unreadable files.
pub fn read_existing(path: &Path) -> Result<String, String> {
    let target = resolve_target(path);
    match std::fs::read_to_string(&target) {
        Ok(s) => Ok(s),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("could not read {}: {e}", target.file_name().unwrap_or_default().to_string_lossy())),
    }
}

/// Atomically writes `text` to `path` (following symlinks, preserving existing file permissions,
/// no-op if unchanged).
pub fn write_preserving_symlink(path: &Path, text: &str) -> io::Result<()> {
    let target = resolve_target(path);
    let existing_perms = std::fs::metadata(&target).ok().map(|m| m.permissions());
    if existing_perms.as_ref().is_some_and(|p| p.readonly()) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "file is read-only"));
    }
    if let Ok(existing) = std::fs::read_to_string(&target)
        && existing == text
    {
        return Ok(());
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = target.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    if let Some(perms) = existing_perms {
        let _ = std::fs::set_permissions(&tmp, perms);
    }
    std::fs::rename(&tmp, &target)
}

/// Safely patches one or more keys in `config.toml`:
/// 1. Refuses unreadable / non-UTF-8 files (never overwrites with a stub).
/// 2. Refuses an already-broken `config.toml` (never writes into a file with syntax errors).
/// 3. Validates the patched text with `Config::parse` before touching disk.
/// 4. Writes atomically preserving comments, CRLF/LF, permissions, and symlinks.
pub fn save_config_keys(path: &Path, edits: &[(Option<&str>, &str, TomlValue)]) -> Result<Config, String> {
    let src = read_existing(path)?;
    if !src.trim().is_empty() {
        Config::parse(&src).map_err(|e| format!("config.toml has an error ({e}); fix it before saving from Settings"))?;
    }
    let mut updated = src;
    for (table, key, value) in edits {
        updated = set_config_key(&updated, *table, key, value);
    }
    let parsed = Config::parse(&updated).map_err(|e| format!("config.toml uses a syntax Settings cannot patch safely ({e}); edit config.toml directly"))?;
    write_preserving_symlink(path, &updated).map_err(|e| match e.kind() {
        io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        io::ErrorKind::ReadOnlyFilesystem => "read-only file".to_string(),
        _ => format!("write failed ({e})"),
    })?;
    Ok(parsed)
}

/// Convenience wrapper for patching a single `config.toml` key safely.
pub fn save_config_key(path: &Path, table: Option<&str>, key: &str, value: &TomlValue) -> Result<Config, String> {
    save_config_keys(path, &[(table, key, value.clone())])
}

/// A keyboard shortcut edit applied to `keys.toml` via [`change_keys`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyChange {
    /// Assign `chords` to `id` (an empty list unbinds `id`). When `replace` is true, conflicting
    /// chords are removed from their current owners in the same atomic edit.
    Bind { id: String, chords: Vec<String>, replace: bool },
    /// Explicitly unbind `id` (`"id" = ""`).
    Unbind { id: String },
    /// Reset `id` to its default chord(s) by removing its custom line. When `replace` is true, any
    /// other command currently owning one of `id`'s default chords loses that chord atomically.
    Reset { id: String, replace: bool },
    /// Remove all custom shortcut overrides so every command returns to its default.
    ResetAll,
}

/// One conflicting chord currently owned by another command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyConflict {
    pub chord: Chord,
    pub owner_id: String,
    pub owner_title: String,
}

/// Why [`change_keys`] refused an edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyChangeError {
    /// Existing `keys.toml` could not be parsed.
    BrokenFile(String),
    /// Unknown shortcut command id.
    UnknownCommand(String),
    /// Invalid chord syntax.
    InvalidChord { raw: String, reason: String },
    /// Chord is reserved by macOS (e.g. `⌘Q`, `⌘C`).
    ReservedChord(Chord),
    /// One or more target chords are already owned by another command and `replace` was false.
    Conflict {
        target_id: &'static str,
        target_title: &'static str,
        conflicts: Vec<KeyConflict>,
        is_reset: bool,
    },
    /// The patched `keys.toml` failed post-parse verification.
    InvalidResult(String),
}

impl KeyChangeError {
    /// Formats a conflict for human-facing surfaces (Settings / command bar).
    pub fn format_conflict_summary(conflicts: &[KeyConflict]) -> String {
        match conflicts {
            [c] => format!("{} is already used by {}", c.chord.glyphs(), c.owner_title),
            many => {
                let parts: Vec<String> = many.iter().map(|c| format!("{} ({})", c.chord.glyphs(), c.owner_title)).collect();
                format!("{} are already in use", parts.join(", "))
            }
        }
    }

    /// Formats an error for CLI output (includes chord text, owner command ids, and `--replace`).
    pub fn to_cli_message(&self) -> String {
        match self {
            KeyChangeError::BrokenFile(e) => {
                let inner = e.strip_prefix("keys.toml: ").unwrap_or(e);
                format!("keys.toml has an error ({inner}); fix it before saving")
            }
            KeyChangeError::UnknownCommand(id) => {
                format!("unknown shortcut command '{id}'. Run `lointain keys list` to see all commands.")
            }
            KeyChangeError::InvalidChord { raw, reason } => {
                format!("invalid shortcut chord '{raw}': {reason} (use e.g. cmd+b, ctrl+shift+k, f5)")
            }
            KeyChangeError::ReservedChord(c) => format!("{} ({}) is reserved by macOS", c.glyphs(), c.text()),
            KeyChangeError::Conflict { conflicts, .. } => match conflicts.as_slice() {
                [c] => format!(
                    "{} ({}) is already used by {} ({}); pass --replace to reassign",
                    c.chord.glyphs(),
                    c.chord.text(),
                    c.owner_id,
                    c.owner_title
                ),
                many => {
                    let parts: Vec<String> = many
                        .iter()
                        .map(|c| format!("{} ({}) by {} ({})", c.chord.glyphs(), c.chord.text(), c.owner_id, c.owner_title))
                        .collect();
                    format!("already used: {}; pass --replace to reassign", parts.join(", "))
                }
            },
            KeyChangeError::InvalidResult(e) => e.clone(),
        }
    }
}

impl fmt::Display for KeyChangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyChangeError::BrokenFile(e) => {
                let inner = e.strip_prefix("keys.toml: ").unwrap_or(e);
                write!(f, "keys.toml has an error ({inner}); fix it before saving")
            }
            KeyChangeError::UnknownCommand(id) => {
                write!(f, "unknown shortcut command '{id}'. Run `lointain keys list` to see all commands.")
            }
            KeyChangeError::InvalidChord { raw, reason } => write!(f, "Invalid chord '{raw}': {reason}"),
            KeyChangeError::ReservedChord(c) => write!(f, "{} is reserved by macOS", c.glyphs()),
            KeyChangeError::Conflict { conflicts, .. } => f.write_str(&Self::format_conflict_summary(conflicts)),
            KeyChangeError::InvalidResult(e) => f.write_str(e),
        }
    }
}

/// What [`change_keys`] performed on success.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyOutcome {
    Bound {
        id: &'static str,
        chords: Vec<Chord>,
        replaced: Vec<String>,
    },
    Unbound {
        id: &'static str,
    },
    Reset {
        id: &'static str,
        chords: Vec<Chord>,
        replaced: Vec<String>,
    },
    ResetAll,
}

/// Output of a successful [`change_keys`] call: one patched `keys.toml`, its parsed `Keymap`,
/// and the structured outcome.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyChangeResult {
    pub text: String,
    pub keymap: Keymap,
    pub outcome: KeyOutcome,
}

/// Error returned by [`save_keys_change`] when reading, validating, or writing `keys.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeySaveError {
    Read(String),
    Change(KeyChangeError),
    Write(String),
}

impl KeySaveError {
    pub fn to_cli_message(&self) -> String {
        match self {
            KeySaveError::Read(e) | KeySaveError::Write(e) => e.clone(),
            KeySaveError::Change(e) => e.to_cli_message(),
        }
    }
}

impl fmt::Display for KeySaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeySaveError::Read(e) | KeySaveError::Write(e) => f.write_str(e),
            KeySaveError::Change(e) => write!(f, "{e}"),
        }
    }
}

/// Normalizes a shortcut command id (including legacy ids in `OLD_IDS`) to its canonical
/// `&'static str`, or `None` if unknown.
pub fn canonical_shortcut_id(id: &str) -> Option<&'static str> {
    let now = crate::commands::current_id(id);
    if let Some((cmd, _)) = crate::settings::all_shortcut_commands().into_iter().find(|(cmd, _)| *cmd == now) {
        return Some(cmd);
    }
    Action::from_id(now).map(|a| a.id())
}

fn format_io_error(e: io::Error) -> String {
    match e.kind() {
        io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        io::ErrorKind::ReadOnlyFilesystem => "read-only file".to_string(),
        _ => format!("write failed ({e})"),
    }
}

fn all_known_shortcut_ids() -> Vec<&'static str> {
    let mut ids: Vec<&'static str> = crate::settings::all_shortcut_commands().into_iter().map(|(id, _)| id).collect();
    for a in Action::UNLISTED {
        let id = a.id();
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

fn unpatchable_syntax_error() -> KeyChangeError {
    KeyChangeError::InvalidResult(
        "keys.toml uses a syntax Lointain cannot patch safely; edit keys.toml directly".to_string(),
    )
}

/// Verifies that the patched `keymap` has the exact expected chords for `target_id`, every
/// `replaced` owner (losing only `removed_from_owners`), and leaves every other command unchanged
/// except for regaining its own default chord(s) that the edit released.
fn verify_keys_postcondition(
    before: &Keymap,
    after: &Keymap,
    target_id: &'static str,
    expected_target: &[Chord],
    replaced: &[String],
    removed_from_owners: &[Chord],
) -> Result<(), KeyChangeError> {
    let defaults = Keymap::default();
    let released: Vec<Chord> = before
        .chords(target_id)
        .into_iter()
        .filter(|c| !expected_target.contains(c))
        .collect();
    for id in all_known_shortcut_ids() {
        let actual = after.chords(id);
        if id == target_id {
            if actual != expected_target {
                return Err(unpatchable_syntax_error());
            }
        } else if replaced.iter().any(|o| o == id) {
            let expected: Vec<Chord> = before
                .chords(id)
                .into_iter()
                .filter(|c| !removed_from_owners.contains(c))
                .collect();
            if actual != expected {
                return Err(unpatchable_syntax_error());
            }
        } else {
            let prev = before.chords(id);
            if actual != prev {
                let def = defaults.chords(id);
                let all_prev_kept = prev.iter().all(|c| actual.contains(c));
                let all_new_are_released_defaults = actual
                    .iter()
                    .filter(|c| !prev.contains(c))
                    .all(|c| def.contains(c) && released.contains(c));
                if !all_prev_kept || !all_new_are_released_defaults {
                    return Err(unpatchable_syntax_error());
                }
            }
        }
    }
    Ok(())
}

/// Pure single-source-of-truth transition for all `keys.toml` edits (Settings, command bar, CLI).
///
/// Validates existing `keys.toml`, normalizes legacy command ids via `current_id`, validates
/// chords and macOS-reserved bindings, detects conflicts for both `Bind` and `Reset`, and returns
/// one patched `keys.toml` string (preserving comments, CRLF/LF, and unrelated keys) alongside
/// the parsed [`Keymap`].
pub fn change_keys(text: &str, change: KeyChange) -> Result<KeyChangeResult, KeyChangeError> {
    let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();
    let current_km = if text.trim().is_empty() {
        Keymap::default()
    } else {
        Keymap::parse(text, &actions).map_err(KeyChangeError::BrokenFile)?
    };

    match change {
        KeyChange::ResetAll => {
            let updated = reset_key_bindings(text);
            let keymap = Keymap::parse(&updated, &actions).map_err(KeyChangeError::InvalidResult)?;
            let defaults = Keymap::default();
            if all_known_shortcut_ids().into_iter().any(|id| keymap.chords(id) != defaults.chords(id)) {
                return Err(unpatchable_syntax_error());
            }
            Ok(KeyChangeResult { text: updated, keymap, outcome: KeyOutcome::ResetAll })
        }
        KeyChange::Unbind { id } => {
            let id = canonical_shortcut_id(&id).ok_or_else(|| KeyChangeError::UnknownCommand(id))?;
            let updated = set_key_binding(text, id, Some(&[]));
            let keymap = Keymap::parse(&updated, &actions).map_err(KeyChangeError::InvalidResult)?;
            verify_keys_postcondition(&current_km, &keymap, id, &[], &[], &[])?;
            Ok(KeyChangeResult { text: updated, keymap, outcome: KeyOutcome::Unbound { id } })
        }
        KeyChange::Bind { id, chords, replace } => {
            let id = canonical_shortcut_id(&id).ok_or_else(|| KeyChangeError::UnknownCommand(id))?;
            if chords.is_empty() {
                let updated = set_key_binding(text, id, Some(&[]));
                let keymap = Keymap::parse(&updated, &actions).map_err(KeyChangeError::InvalidResult)?;
                verify_keys_postcondition(&current_km, &keymap, id, &[], &[], &[])?;
                return Ok(KeyChangeResult { text: updated, keymap, outcome: KeyOutcome::Unbound { id } });
            }

            let mut parsed_chords: Vec<Chord> = Vec::with_capacity(chords.len());
            for raw in &chords {
                let chord = Chord::parse(raw).map_err(|reason| KeyChangeError::InvalidChord { raw: raw.clone(), reason })?;
                if crate::settings::is_macos_reserved_chord(&chord) {
                    return Err(KeyChangeError::ReservedChord(chord));
                }
                if !parsed_chords.contains(&chord) {
                    parsed_chords.push(chord);
                }
            }

            let mut conflicts: Vec<KeyConflict> = Vec::new();
            for &chord in &parsed_chords {
                if let Some(other) = current_km.lookup(&chord)
                    && other != id
                {
                    conflicts.push(KeyConflict {
                        chord,
                        owner_id: other.to_string(),
                        owner_title: crate::settings::shortcut_title(other).to_string(),
                    });
                }
            }

            if !conflicts.is_empty() && !replace {
                return Err(KeyChangeError::Conflict {
                    target_id: id,
                    target_title: crate::settings::shortcut_title(id),
                    conflicts,
                    is_reset: false,
                });
            }

            let mut replaced: Vec<String> = Vec::new();
            let mut updated = text.to_string();
            for c in &conflicts {
                if !replaced.iter().any(|o| o == &c.owner_id) {
                    replaced.push(c.owner_id.clone());
                }
            }
            for owner in &replaced {
                let remaining: Vec<String> = current_km
                    .chords(owner)
                    .into_iter()
                    .filter(|c| !parsed_chords.contains(c))
                    .map(|c| c.text())
                    .collect();
                updated = set_key_binding(&updated, owner, Some(&remaining));
            }
            let chord_texts: Vec<String> = parsed_chords.iter().map(|c| c.text()).collect();
            updated = set_key_binding(&updated, id, Some(&chord_texts));
            let keymap = Keymap::parse(&updated, &actions).map_err(KeyChangeError::InvalidResult)?;
            verify_keys_postcondition(&current_km, &keymap, id, &parsed_chords, &replaced, &parsed_chords)?;
            Ok(KeyChangeResult {
                text: updated,
                keymap,
                outcome: KeyOutcome::Bound { id, chords: parsed_chords, replaced },
            })
        }
        KeyChange::Reset { id, replace } => {
            let id = canonical_shortcut_id(&id).ok_or_else(|| KeyChangeError::UnknownCommand(id))?;
            let defaults = Keymap::default().chords(id);

            let mut conflicts: Vec<KeyConflict> = Vec::new();
            for &chord in &defaults {
                if let Some(other) = current_km.lookup(&chord)
                    && other != id
                {
                    conflicts.push(KeyConflict {
                        chord,
                        owner_id: other.to_string(),
                        owner_title: crate::settings::shortcut_title(other).to_string(),
                    });
                }
            }

            if !conflicts.is_empty() && !replace {
                return Err(KeyChangeError::Conflict {
                    target_id: id,
                    target_title: crate::settings::shortcut_title(id),
                    conflicts,
                    is_reset: true,
                });
            }

            let mut replaced: Vec<String> = Vec::new();
            let mut updated = text.to_string();
            for c in &conflicts {
                if !replaced.iter().any(|o| o == &c.owner_id) {
                    replaced.push(c.owner_id.clone());
                }
            }
            for owner in &replaced {
                let remaining: Vec<String> = current_km
                    .chords(owner)
                    .into_iter()
                    .filter(|c| !defaults.contains(c))
                    .map(|c| c.text())
                    .collect();
                updated = set_key_binding(&updated, owner, Some(&remaining));
            }
            updated = set_key_binding(&updated, id, None);
            let keymap = Keymap::parse(&updated, &actions).map_err(KeyChangeError::InvalidResult)?;
            verify_keys_postcondition(&current_km, &keymap, id, &defaults, &replaced, &defaults)?;
            let chords = keymap.chords(id);
            Ok(KeyChangeResult {
                text: updated,
                keymap,
                outcome: KeyOutcome::Reset { id, chords, replaced },
            })
        }
    }
}

/// Serializes `km`'s effective overrides against [`Keymap::default()`] as valid `keys.toml` text.
/// Used in `/nonexistent` (headless tests/scenes) mode so consecutive edits compose cleanly.
pub fn keymap_overrides_toml(km: &Keymap) -> String {
    let defaults = Keymap::default();
    let unlisted = Action::UNLISTED.map(|a| a.id());
    let ids = crate::settings::all_shortcut_commands().into_iter().map(|(id, _)| id).chain(unlisted);
    let mut out = String::new();
    for id in ids {
        let cur = km.chords(id);
        let def = defaults.chords(id);
        if cur != def {
            let texts: Vec<String> = cur.into_iter().map(|c| c.text()).collect();
            out = set_key_binding(&out, id, Some(&texts));
        }
    }
    out
}

/// Reads `keys.toml`, applies `change` via [`change_keys`], and writes the resulting text in one
/// atomic operation preserving symlinks, permissions, comments, and line endings.
pub fn save_keys_change(path: &Path, change: KeyChange) -> Result<KeyChangeResult, KeySaveError> {
    let src = read_existing(path).map_err(KeySaveError::Read)?;
    let res = change_keys(&src, change).map_err(KeySaveError::Change)?;
    write_preserving_symlink(path, &res.text).map_err(|e| KeySaveError::Write(format_io_error(e)))?;
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Action;
    use crate::config::{Config, DEFAULT_FILE};
    use crate::keys::{DEFAULT_FILE as DEFAULT_KEYS, Keymap};

    #[test]
    fn patches_top_level_and_nested_table_keys_preserving_comments_and_crlf() {
        let src = "# User settings\r\ntransparency = \"medium\" # my glass\r\nrestore_session = true\r\n\r\n[search]\r\n# Preferred engine\r\nname = \"DuckDuckGo\"\r\nurl = \"https://duckduckgo.com/?q={}\" # query\r\n\r\n[sidebar]\r\nvisible = true\r\npopup = \"right\"\r\n";

        let s1 = set_config_key(src, None, "transparency", &TomlValue::Str("high".into()));
        let s2 = set_config_key(&s1, None, "restore_session", &TomlValue::Bool(false));
        let s3 = set_config_key(&s2, Some("search"), "name", &TomlValue::Str("Kagi".into()));
        let s4 = set_config_key(&s3, Some("search"), "url", &TomlValue::Str("https://kagi.com/search?q={}".into()));
        let s5 = set_config_key(&s4, Some("sidebar"), "popup", &TomlValue::Str("left".into()));
        let s6 = set_config_key(&s5, Some("pages"), "scheme", &TomlValue::Str("dark".into()));

        assert!(s6.contains("\r\n"), "CRLF preserved");
        assert!(s6.contains("# User settings\r\n"));
        assert!(s6.contains("transparency = \"high\" # my glass\r\n"));
        assert!(s6.contains("# Preferred engine\r\n"));
        assert!(s6.contains("url = \"https://kagi.com/search?q={}\" # query\r\n"));

        let cfg = Config::parse(&s6).expect("patched config parses");
        assert_eq!(cfg.transparency, "high");
        assert!(!cfg.restore_session);
        assert_eq!(cfg.search.name, "Kagi");
        assert_eq!(cfg.search.url, "https://kagi.com/search?q={}");
        assert_eq!(cfg.sidebar.popup, "left");
        assert_eq!(cfg.pages.scheme, "dark");
    }

    #[test]
    fn handles_multiline_arrays_and_control_chars_and_refuses_broken_or_non_utf8_files() {
        // Multi-line array patched cleanly.
        let ml = "spaces = [\n  \"Personal\", # home\n  \"Work\",\n]\ntransparency = \"low\"\n";
        let patched = set_config_key(ml, None, "spaces", &TomlValue::StrArray(vec!["Personal".into(), "Work".into(), "Reading".into()]));
        let cfg = Config::parse(&patched).expect("multi-line array patched cleanly");
        assert_eq!(cfg.spaces, vec!["Personal", "Work", "Reading"]);
        assert_eq!(cfg.transparency, "low");

        // Control chars escaped cleanly.
        let esc = set_config_key("", Some("search"), "name", &TomlValue::Str("Bad\x1bName".into()));
        assert!(Config::parse(&esc).is_ok());

        // Non-UTF-8 file is refused and untouched on disk.
        let dir = std::env::temp_dir().join(format!("lointain-cfg-edit-safety-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bad_utf8 = dir.join("bad_utf8.toml");
        let raw_bytes = b"# caf\xe9\ntransparency = \"low\"\n";
        std::fs::write(&bad_utf8, raw_bytes).unwrap();
        assert!(save_config_key(&bad_utf8, None, "transparency", &TomlValue::Str("high".into())).is_err());
        assert_eq!(std::fs::read(&bad_utf8).unwrap(), raw_bytes, "non-UTF-8 file untouched");

        // Broken syntax file is refused and untouched on disk.
        let broken = dir.join("broken.toml");
        let broken_src = "transparency = \"unclosed\n";
        std::fs::write(&broken, broken_src).unwrap();
        assert!(save_config_key(&broken, None, "restore_session", &TomlValue::Bool(false)).is_err());
        assert_eq!(std::fs::read_to_string(&broken).unwrap(), broken_src, "broken file untouched");

        // Inline table conflict is caught by post-parse check and file stays untouched.
        let inline = dir.join("inline.toml");
        let inline_src = "search = { name = \"Kagi\", url = \"https://kagi.com/search?q={}\" }\n";
        std::fs::write(&inline, inline_src).unwrap();
        assert!(save_config_key(&inline, Some("search"), "name", &TomlValue::Str("Google".into())).is_err());
        assert_eq!(std::fs::read_to_string(&inline).unwrap(), inline_src, "inline-table file untouched");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shipped_default_config_round_trips_every_section() {
        let mut s = DEFAULT_FILE.to_string();
        let edits: &[(Option<&str>, &str, TomlValue)] = &[
            (None, "transparency", TomlValue::Str("low".into())),
            (None, "restore_session", TomlValue::Bool(false)),
            (None, "spaces", TomlValue::StrArray(vec!["Home".into(), "Code".into(), "Read".into()])),
            (Some("search"), "name", TomlValue::Str("Brave".into())),
            (Some("search"), "url", TomlValue::Str("https://search.brave.com/search?q={}".into())),
            (Some("sidebar"), "visible", TomlValue::Bool(false)),
            (Some("sidebar"), "extensions", TomlValue::Bool(false)),
            (Some("sidebar"), "popup", TomlValue::Str("left".into())),
            (Some("pages"), "scheme", TomlValue::Str("system".into())),
            (Some("downloads"), "folder", TomlValue::Str("~/Desktop".into())),
            (Some("downloads"), "sidebar", TomlValue::Bool(false)),
            (Some("mods"), "enabled", TomlValue::Bool(false)),
        ];
        for (tbl, key, val) in edits {
            s = set_config_key(&s, *tbl, key, val);
        }
        let cfg = Config::parse(&s).expect("all edits parse cleanly");
        assert_eq!(cfg.transparency, "low");
        assert!(!cfg.restore_session);
        assert_eq!(cfg.spaces, vec!["Home", "Code", "Read"]);
        assert_eq!(cfg.search.name, "Brave");
        assert_eq!(cfg.search.url, "https://search.brave.com/search?q={}");
        assert!(!cfg.sidebar.visible);
        assert!(!cfg.sidebar.extensions);
        assert_eq!(cfg.sidebar.popup, "left");
        assert_eq!(cfg.pages.scheme, "system");
        assert_eq!(cfg.downloads.folder, "~/Desktop");
        assert!(!cfg.downloads.sidebar);
        assert!(!cfg.mods.enabled);
        assert!(s.starts_with("# Lointain settings."));
    }

    #[test]
    fn key_bindings_set_unbind_reset_and_table_header_safety() {
        let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();
        let s1 = set_key_binding(DEFAULT_KEYS, "sidebar.toggle", Some(&["cmd+b".into()]));
        let km1 = Keymap::parse(&s1, &actions).expect("rebound keymap parses");
        assert_eq!(km1.hint("sidebar.toggle"), "⌘B");
        assert!(s1.starts_with("# Lointain keyboard shortcuts."));

        // Unbind
        let s2 = set_key_binding(&s1, "sidebar.toggle", Some(&[]));
        let km2 = Keymap::parse(&s2, &actions).expect("unbound keymap parses");
        assert_eq!(km2.hint("sidebar.toggle"), "");

        // Reset removes explicit line and restores default ⌘S
        let s3 = set_key_binding(&s2, "sidebar.toggle", None);
        let km3 = Keymap::parse(&s3, &actions).expect("reset keymap parses");
        assert_eq!(km3.hint("sidebar.toggle"), "⌘S");
        assert!(!s3.lines().any(|l| l.trim_start().starts_with("\"sidebar.toggle\"")));

        // A line under a command's earlier id is its line: replaced, never left beside a second one.
        let s5 = set_key_binding("\"folder.archive\" = \"ctrl+a\"\n", "folder.let_go", Some(&["ctrl+b".into()]));
        assert_eq!(s5, "\"folder.let_go\" = \"ctrl+b\"\n");

        // Inserting into a keys.toml that uses a [table] section puts new keys before [table].
        let tabled = "[tab]\nclose = \"cmd+shift+w\"\n";
        let s4 = set_key_binding(tabled, "bar.open", Some(&["cmd+k".into()]));
        let km4 = Keymap::parse(&s4, &actions).expect("tabled keys.toml stays valid");
        assert_eq!(km4.hint("bar.open"), "⌘K");
        assert_eq!(km4.hint("tab.close"), "⇧⌘W");
    }

    #[test]
    fn symlink_and_permissions_are_preserved_when_saving() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir = std::env::temp_dir().join(format!("lointain-cfg-edit-symlink-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("dotfiles")).unwrap();
            std::fs::create_dir_all(dir.join("cfg")).unwrap();
            let real = dir.join("dotfiles/config.toml");
            let link = dir.join("cfg/config.toml");
            std::fs::write(&real, "# Dotfiles\n[search]\nname = \"DuckDuckGo\"\n").unwrap();
            std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
            std::os::unix::fs::symlink(&real, &link).unwrap();

            save_config_key(&link, Some("search"), "name", &TomlValue::Str("Kagi".into())).unwrap();
            assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
            assert_eq!(std::fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600, "permissions preserved");
            assert_eq!(std::fs::read_to_string(&real).unwrap(), "# Dotfiles\n[search]\nname = \"Kagi\"\n");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn validates_search_urls() {
        assert!(validate_search_url("https://kagi.com/search?q={}").is_ok());
        assert!(validate_search_url("HTTPS://kagi.com/search?q={}").is_ok());
        assert!(validate_search_url("https://{}").is_err());
        assert!(validate_search_url("https://kagi.com/search").is_err());
        assert!(validate_search_url("kagi.com/?q={}").is_err());
        for p in SEARCH_PRESETS {
            assert!(validate_search_url(p.url).is_ok(), "preset {} invalid", p.name);
        }
    }

    #[test]
    fn change_keys_bind_conflict_replace_unbind_reset_and_reset_all() {
        let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();

        // Bind a free chord preserving comments.
        let r1 = change_keys(
            DEFAULT_KEYS,
            KeyChange::Bind { id: "sidebar.toggle".into(), chords: vec!["cmd+b".into()], replace: false },
        )
        .expect("bind free chord");
        assert!(r1.text.starts_with("# Lointain keyboard shortcuts."));
        assert_eq!(r1.keymap.hint("sidebar.toggle"), "⌘B");
        assert_eq!(Keymap::parse(&r1.text, &actions).unwrap(), r1.keymap);
        assert_eq!(
            r1.outcome,
            KeyOutcome::Bound {
                id: "sidebar.toggle",
                chords: vec![Chord::parse("cmd+b").unwrap()],
                replaced: vec![],
            }
        );

        // Conflicting bind without replace is refused and names owner.
        let err = change_keys(
            &r1.text,
            KeyChange::Bind { id: "find.open".into(), chords: vec!["cmd+b".into()], replace: false },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            KeyChangeError::Conflict { target_id: "find.open", is_reset: false, ref conflicts, .. }
            if conflicts.len() == 1 && conflicts[0].owner_id == "sidebar.toggle" && conflicts[0].chord == Chord::parse("cmd+b").unwrap()
        ));

        // Conflicting bind with replace atomically unbinds previous owner (which had only ⌘B) and binds target.
        let r2 = change_keys(
            &r1.text,
            KeyChange::Bind { id: "find.open".into(), chords: vec!["cmd+b".into()], replace: true },
        )
        .expect("replace conflict");
        assert_eq!(r2.keymap.hint("find.open"), "⌘B");
        assert_eq!(r2.keymap.hint("sidebar.toggle"), "");
        assert_eq!(Keymap::parse(&r2.text, &actions).unwrap(), r2.keymap);
        assert_eq!(
            r2.outcome,
            KeyOutcome::Bound {
                id: "find.open",
                chords: vec![Chord::parse("cmd+b").unwrap()],
                replaced: vec!["sidebar.toggle".into()],
            }
        );

        // Unbind clears the command.
        let r3 = change_keys(&r2.text, KeyChange::Unbind { id: "find.open".into() }).expect("unbind");
        assert_eq!(r3.keymap.hint("find.open"), "");
        assert_eq!(r3.outcome, KeyOutcome::Unbound { id: "find.open" });

        // Reset restores default when default is free.
        let r4 = change_keys(&r3.text, KeyChange::Reset { id: "sidebar.toggle".into(), replace: false }).expect("reset");
        assert_eq!(r4.keymap.hint("sidebar.toggle"), "⌘S");
        assert_eq!(
            r4.outcome,
            KeyOutcome::Reset {
                id: "sidebar.toggle",
                chords: vec![Chord::parse("cmd+s").unwrap()],
                replaced: vec![],
            }
        );

        // Reset all restores every command to defaults.
        let r5 = change_keys(&r2.text, KeyChange::ResetAll).expect("reset all");
        assert_eq!(r5.keymap, Keymap::default());
        assert_eq!(r5.outcome, KeyOutcome::ResetAll);
    }

    #[test]
    fn change_keys_reset_stolen_default_single_and_multi_chord() {
        let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();

        // Steal sidebar.toggle's default (cmd+s) for find.open.
        let r1 = change_keys(
            "",
            KeyChange::Bind { id: "find.open".into(), chords: vec!["cmd+s".into()], replace: true },
        )
        .unwrap();
        assert_eq!(r1.keymap.hint("sidebar.toggle"), "");
        assert_eq!(r1.keymap.hint("find.open"), "⌘S");

        // Resetting sidebar.toggle without replace refuses and reports is_reset = true.
        let err = change_keys(
            &r1.text,
            KeyChange::Reset { id: "sidebar.toggle".into(), replace: false },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            KeyChangeError::Conflict { target_id: "sidebar.toggle", is_reset: true, ref conflicts, .. }
            if conflicts.len() == 1 && conflicts[0].owner_id == "find.open" && conflicts[0].chord == Chord::parse("cmd+s").unwrap()
        ));

        // Resetting sidebar.toggle with replace strips cmd+s from find.open (leaving it explicitly
        // unbound so its own default cmd+f does not resurface) and restores cmd+s to sidebar.toggle.
        let r2 = change_keys(
            &r1.text,
            KeyChange::Reset { id: "sidebar.toggle".into(), replace: true },
        )
        .expect("reset with replace");
        assert_eq!(r2.keymap.hint("sidebar.toggle"), "⌘S");
        assert_eq!(r2.keymap.hint("find.open"), "");
        assert_eq!(Keymap::parse(&r2.text, &actions).unwrap(), r2.keymap);
        assert_eq!(
            r2.outcome,
            KeyOutcome::Reset {
                id: "sidebar.toggle",
                chords: vec![Chord::parse("cmd+s").unwrap()],
                replaced: vec!["find.open".into()],
            }
        );

        // Multi-chord default (tab.next has ctrl+cmd+down and ctrl+tab): two different commands
        // steal each default chord, one with an extra chord that must be preserved.
        let m1 = change_keys(
            "",
            KeyChange::Bind { id: "find.open".into(), chords: vec!["ctrl+cmd+down".into(), "cmd+b".into()], replace: true },
        )
        .unwrap();
        let m2 = change_keys(
            &m1.text,
            KeyChange::Bind { id: "bar.edit".into(), chords: vec!["ctrl+tab".into()], replace: true },
        )
        .unwrap();
        assert_eq!(m2.keymap.chords("tab.next"), vec![]);

        let merr = change_keys(&m2.text, KeyChange::Reset { id: "tab.next".into(), replace: false }).unwrap_err();
        match merr {
            KeyChangeError::Conflict { target_id, is_reset, conflicts, .. } => {
                assert_eq!(target_id, "tab.next");
                assert!(is_reset);
                assert_eq!(conflicts.len(), 2);
                assert_eq!(conflicts[0].owner_id, "find.open");
                assert_eq!(conflicts[1].owner_id, "bar.edit");
            }
            other => panic!("expected Conflict, got {other:?}"),
        }

        let m3 = change_keys(&m2.text, KeyChange::Reset { id: "tab.next".into(), replace: true }).unwrap();
        assert_eq!(m3.keymap.chords("tab.next"), Keymap::default().chords("tab.next"));
        assert_eq!(m3.keymap.chords("find.open"), vec![Chord::parse("cmd+b").unwrap()], "non-conflicting chord preserved");
        assert_eq!(m3.keymap.chords("bar.edit"), vec![], "emptied owner stays unbound");
        assert_eq!(Keymap::parse(&m3.text, &actions).unwrap(), m3.keymap);
    }

    #[test]
    fn change_keys_validates_legacy_ids_reserved_chords_unknown_and_broken_toml() {
        // Legacy ID normalized across bind, unbind, and reset.
        let b = change_keys(
            "",
            KeyChange::Bind { id: "folder.archive".into(), chords: vec!["cmd+b".into()], replace: false },
        )
        .expect("legacy bind");
        assert_eq!(b.keymap.hint("folder.let_go"), "⌘B");
        assert!(b.text.contains("\"folder.let_go\" = \"cmd+b\""));

        let u = change_keys(&b.text, KeyChange::Unbind { id: "folder.archive".into() }).expect("legacy unbind");
        assert_eq!(u.keymap.hint("folder.let_go"), "");
        assert_eq!(u.outcome, KeyOutcome::Unbound { id: "folder.let_go" });

        let r = change_keys(&u.text, KeyChange::Reset { id: "folder.archive".into(), replace: false }).expect("legacy reset");
        assert_eq!(r.keymap.chords("folder.let_go"), Keymap::default().chords("folder.let_go"));

        // macOS-reserved chords refused.
        assert!(matches!(
            change_keys("", KeyChange::Bind { id: "sidebar.toggle".into(), chords: vec!["cmd+q".into()], replace: false }),
            Err(KeyChangeError::ReservedChord(_))
        ));
        assert!(matches!(
            change_keys("", KeyChange::Bind { id: "sidebar.toggle".into(), chords: vec!["cmd+c".into()], replace: false }),
            Err(KeyChangeError::ReservedChord(_))
        ));

        // Unknown command refused.
        assert!(matches!(
            change_keys("", KeyChange::Bind { id: "nope.cmd".into(), chords: vec!["cmd+b".into()], replace: false }),
            Err(KeyChangeError::UnknownCommand(_))
        ));
        assert!(matches!(
            change_keys("", KeyChange::Unbind { id: "nope.cmd".into() }),
            Err(KeyChangeError::UnknownCommand(_))
        ));
        assert!(matches!(
            change_keys("", KeyChange::Reset { id: "nope.cmd".into(), replace: false }),
            Err(KeyChangeError::UnknownCommand(_))
        ));

        // Invalid chord syntax refused.
        assert!(matches!(
            change_keys("", KeyChange::Bind { id: "sidebar.toggle".into(), chords: vec!["notachord".into()], replace: false }),
            Err(KeyChangeError::InvalidChord { .. })
        ));

        // Broken keys.toml refused for every operation including ResetAll.
        let broken = "\"sidebar.toggle\" = \"unclosed\n";
        assert!(matches!(
            change_keys(broken, KeyChange::Bind { id: "sidebar.toggle".into(), chords: vec!["cmd+b".into()], replace: false }),
            Err(KeyChangeError::BrokenFile(_))
        ));
        assert!(matches!(
            change_keys(broken, KeyChange::ResetAll),
            Err(KeyChangeError::BrokenFile(_))
        ));
    }

    #[test]
    fn keymap_overrides_toml_round_trips_consecutive_edits() {
        let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();
        let r1 = change_keys(
            &keymap_overrides_toml(&Keymap::default()),
            KeyChange::Bind { id: "sidebar.toggle".into(), chords: vec!["cmd+b".into()], replace: false },
        )
        .unwrap();
        let r2 = change_keys(
            &keymap_overrides_toml(&r1.keymap),
            KeyChange::Bind { id: "find.open".into(), chords: vec!["cmd+j".into()], replace: false },
        )
        .unwrap();
        assert_eq!(r2.keymap.hint("sidebar.toggle"), "⌘B", "first edit preserved");
        assert_eq!(r2.keymap.hint("find.open"), "⌘J", "second edit applied");

        let parsed = Keymap::parse(&keymap_overrides_toml(&r2.keymap), &actions).unwrap();
        assert_eq!(parsed.hint("sidebar.toggle"), "⌘B");
        assert_eq!(parsed.hint("find.open"), "⌘J");
        assert_eq!(keymap_overrides_toml(&Keymap::default()), "");
    }

    #[test]
    fn change_keys_handles_single_quoted_brackets_and_refuses_unpatchable_tables() {
        // Single-quoted value with '[' must not eat subsequent bindings.
        let src = "\"page.back\" = 'cmd+['\n\"find.open\" = \"cmd+j\"\n\"sidebar.toggle\" = \"cmd+b\"\n";
        let r = change_keys(
            src,
            KeyChange::Bind { id: "page.back".into(), chords: vec!["cmd+alt+left".into()], replace: false },
        )
        .expect("single-quoted bracket value patched safely");
        assert_eq!(r.keymap.hint("page.back"), "⌥⌘←");
        assert_eq!(r.keymap.hint("find.open"), "⌘J", "following binding preserved");
        assert_eq!(r.keymap.hint("sidebar.toggle"), "⌘B", "second following binding preserved");

        // Table-section bindings that set_key_binding cannot remove fail with InvalidResult instead
        // of silently reporting success (or stripping another command on reset --replace).
        let tabled = "[tab]\nclose = \"cmd+shift+x\"\n";
        assert!(matches!(
            change_keys(tabled, KeyChange::Reset { id: "tab.close".into(), replace: false }),
            Err(KeyChangeError::InvalidResult(_))
        ));
        assert!(matches!(
            change_keys(tabled, KeyChange::ResetAll),
            Err(KeyChangeError::InvalidResult(_))
        ));

        let tabled_stolen = "\"find.open\" = \"cmd+w\"\n[tab]\nclose = \"cmd+shift+x\"\n";
        assert!(matches!(
            change_keys(tabled_stolen, KeyChange::Reset { id: "tab.close".into(), replace: true }),
            Err(KeyChangeError::InvalidResult(_))
        ));

        // Legacy id inside a table is also caught by postcondition verification.
        let legacy_table = "[folder]\narchive = \"ctrl+a\"\n";
        assert!(matches!(
            change_keys(legacy_table, KeyChange::Unbind { id: "folder.let_go".into() }),
            Err(KeyChangeError::InvalidResult(_))
        ));
        assert!(matches!(
            change_keys(legacy_table, KeyChange::Bind { id: "folder.let_go".into(), chords: vec!["ctrl+b".into()], replace: false }),
            Err(KeyChangeError::InvalidResult(_))
        ));

        // Hand-edited one-line file where find.open took sidebar.toggle's default (cmd+s) without
        // naming sidebar.toggle: releasing cmd+s via reset, unbind, or rebind naturally restores
        // sidebar.toggle's default and must succeed.
        let one_line = "\"find.open\" = \"cmd+s\"\n";
        let r_reset = change_keys(one_line, KeyChange::Reset { id: "find.open".into(), replace: false })
            .expect("resetting hand-edited override restores released default");
        assert_eq!(r_reset.keymap.hint("find.open"), "⌘F");
        assert_eq!(r_reset.keymap.hint("sidebar.toggle"), "⌘S");

        let r_unbind = change_keys(one_line, KeyChange::Unbind { id: "find.open".into() })
            .expect("unbinding hand-edited override restores released default");
        assert_eq!(r_unbind.keymap.hint("find.open"), "");
        assert_eq!(r_unbind.keymap.hint("sidebar.toggle"), "⌘S");

        let r_bind = change_keys(
            one_line,
            KeyChange::Bind { id: "find.open".into(), chords: vec!["cmd+j".into()], replace: false },
        )
        .expect("rebinding hand-edited override restores released default");
        assert_eq!(r_bind.keymap.hint("find.open"), "⌘J");
        assert_eq!(r_bind.keymap.hint("sidebar.toggle"), "⌘S");
    }
}
