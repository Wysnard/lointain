//! Comment-preserving TOML patching for `config.toml` and `keys.toml`, plus search presets and
//! field validation. Every edit validates the existing file before patching, validates the
//! resulting TOML before writing, and preserves comments, inline notes, key order, line endings
//! (LF or CRLF), file permissions, and dotfiles symlinks.

use std::io;
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::keys::Keymap;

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

/// Counts unmatched `[` minus `]` outside double-quoted strings and comments on a line.
fn bracket_delta(line: &str) -> i32 {
    let mut in_quotes = false;
    let mut escaped = false;
    let mut delta = 0i32;
    for ch in line.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => break,
            '[' if !in_quotes => delta += 1,
            ']' if !in_quotes => delta -= 1,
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

/// Safely patches a shortcut binding in `keys.toml`: refuses unreadable or broken `keys.toml`,
/// validates the patched text with `Keymap::parse` before writing, and preserves permissions/symlinks.
pub fn save_key_binding(path: &Path, id: &str, chords: Option<&[String]>, actions: &[&str]) -> Result<Keymap, String> {
    let src = read_existing(path)?;
    if !src.trim().is_empty() {
        Keymap::parse(&src, actions).map_err(|e| format!("keys.toml has an error ({e}); fix it before saving from Settings"))?;
    }
    let updated = set_key_binding(&src, id, chords);
    let parsed = Keymap::parse(&updated, actions)?;
    write_preserving_symlink(path, &updated).map_err(|e| match e.kind() {
        io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        io::ErrorKind::ReadOnlyFilesystem => "read-only file".to_string(),
        _ => format!("write failed ({e})"),
    })?;
    Ok(parsed)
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
            (Some("private"), "look", TomlValue::Str("theme".into())),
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
        assert_eq!(cfg.private.look, "theme");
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
}
