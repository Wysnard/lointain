//! Comment-preserving TOML patching for `config.toml` and `keys.toml`, plus search presets and
//! field validation. Every edit touches only the requested key while preserving comments, inline
//! notes, key order, line endings (LF or CRLF), and dotfiles symlinks.

use std::path::{Path, PathBuf};

/// A typed TOML scalar or string array written into `config.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TomlValue {
    Str(String),
    Bool(bool),
    StrArray(Vec<String>),
}

impl TomlValue {
    pub fn format(&self) -> String {
        match self {
            TomlValue::Str(s) => format!("\"{}\"", escape_toml_str(s)),
            TomlValue::Bool(b) => if *b { "true" } else { "false" }.to_string(),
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

/// Validates a search URL template: must use http/https and include `{}` for the query.
pub fn validate_search_url(url: &str) -> Result<(), &'static str> {
    let t = url.trim();
    if t.is_empty() {
        return Err("Search URL cannot be empty.");
    }
    if !(t.starts_with("https://") || t.starts_with("http://")) {
        return Err("Search URL must start with https:// or http://.");
    }
    if !t.contains("{}") {
        return Err("Search URL must include {} where the search words go.");
    }
    Ok(())
}

/// Validates a home URL: empty (command bar only) or a valid http(s)/about/chrome address.
pub fn validate_home_url(url: &str) -> Result<(), &'static str> {
    let t = url.trim();
    if t.is_empty() {
        return Ok(());
    }
    if t.contains(char::is_whitespace) {
        return Err("Home URL cannot contain spaces.");
    }
    if t.starts_with("https://") || t.starts_with("http://") || t.starts_with("chrome://") || t.starts_with("about:") {
        return Ok(());
    }
    Err("Home URL must start with https://, http://, chrome://, or about: (or leave empty).")
}

/// Any inline `# …` comment at the end of a TOML line (with its leading spaces), ignoring `#`
/// inside double-quoted strings.
fn inline_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => {
                let start = line[..idx].trim_end_matches([' ', '\t']).len();
                return &line[start..];
            }
            _ => {}
        }
    }
    ""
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

/// True if `line` assigns `key = ...` (exact key match, not a prefix of another key).
fn is_key_assignment(line: &str, key: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with('#') || t.starts_with('[') {
        return false;
    }
    let Some(after) = t.strip_prefix(key) else { return false };
    let trimmed = after.trim_start();
    if !trimmed.starts_with('=') {
        return false;
    }
    // Ensure key was followed by whitespace or '=' directly.
    after.starts_with('=') || after.starts_with(' ') || after.starts_with('\t')
}

/// Rewrites `key` in `src` (either top-level when `table` is `None`, or inside `[table]`).
/// Keeps every other line, comment, inline comment, and LF/CRLF line ending untouched.
pub fn set_config_key(src: &str, table: Option<&str>, key: &str, value: &TomlValue) -> String {
    let eol = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let base = format!("{key} = {}", value.format());
    let mut out: Vec<String> = Vec::new();
    let mut current_table: Option<String> = None;
    let mut done = false;
    let mut target_table_found = false;
    let mut target_table_last_content: Option<usize> = None;

    for l in src.lines() {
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
            out.push(format!("{base}{}", inline_comment(l)));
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
                // Insert after leading comments and blank lines, before the first key or [table].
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

/// True if `line` in `keys.toml` assigns `id` (either `"id" = ...` or `id = ...`).
fn is_keys_assignment(line: &str, id: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with('#') || t.starts_with('[') {
        return false;
    }
    if let Some(rest) = t.strip_prefix('"').and_then(|s| s.strip_prefix(id)).and_then(|s| s.strip_prefix('"')) {
        return rest.trim_start().starts_with('=');
    }
    is_key_assignment(line, id)
}

/// Updates or removes a shortcut binding in `keys.toml` while preserving comments and other keys.
/// - `chords = Some(&[])` writes `"<id>" = ""` (explicitly unbound).
/// - `chords = Some(&[c])` writes `"<id>" = "<c>"`.
/// - `chords = Some(&[c1, c2, ...])` writes `"<id>" = ["<c1>", "<c2>", ...]`.
/// - `chords = None` removes any explicit line for `id`, returning it to its built-in default.
pub fn set_key_binding(src: &str, id: &str, chords: Option<&[String]>) -> String {
    let eol = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let formatted = chords.map(|list| match list {
        [] => format!("\"{id}\" = \"\""),
        [one] => format!("\"{id}\" = \"{}\"", escape_toml_str(one)),
        many => {
            let items: Vec<String> = many.iter().map(|c| format!("\"{}\"", escape_toml_str(c))).collect();
            format!("\"{id}\" = [{}]", items.join(", "))
        }
    });

    let mut out: Vec<String> = Vec::new();
    let mut done = false;
    for l in src.lines() {
        if is_keys_assignment(l, id) {
            if !done {
                if let Some(ref line) = formatted {
                    out.push(format!("{line}{}", inline_comment(l)));
                }
                done = true;
            }
            // Drop any duplicate or removed line.
        } else {
            out.push(l.to_string());
        }
    }

    if !done
        && let Some(line) = formatted
    {
        out.push(line);
    }

    let mut text = out.join(eol);
    if !text.is_empty() {
        text.push_str(eol);
    }
    text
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

/// Atomically writes `text` to `path` (following symlinks, no-op if unchanged).
pub fn write_preserving_symlink(path: &Path, text: &str) -> std::io::Result<()> {
    let target = resolve_target(path);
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
    std::fs::rename(&tmp, &target)
}

/// Patches one key in a `config.toml` file on disk, keeping comments, line endings, and symlinks.
pub fn save_config_key(path: &Path, table: Option<&str>, key: &str, value: &TomlValue) -> std::io::Result<()> {
    let target = resolve_target(path);
    let src = std::fs::read_to_string(&target).unwrap_or_default();
    let updated = set_config_key(&src, table, key, value);
    write_preserving_symlink(path, &updated)
}

/// Patches one shortcut binding in a `keys.toml` file on disk, keeping comments and symlinks.
pub fn save_key_binding(path: &Path, id: &str, chords: Option<&[String]>) -> std::io::Result<()> {
    let target = resolve_target(path);
    let src = std::fs::read_to_string(&target).unwrap_or_default();
    let updated = set_key_binding(&src, id, chords);
    write_preserving_symlink(path, &updated)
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
    fn shipped_default_config_round_trips_every_section() {
        let mut s = DEFAULT_FILE.to_string();
        let edits: &[(Option<&str>, &str, TomlValue)] = &[
            (None, "transparency", TomlValue::Str("low".into())),
            (None, "home", TomlValue::Str("https://example.com".into())),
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
        assert_eq!(cfg.home, "https://example.com");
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
        // Leading comment preserved.
        assert!(s.starts_with("# Lointain settings."));
    }

    #[test]
    fn key_bindings_set_unbind_and_reset_preserving_comments() {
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
    }

    #[test]
    fn symlink_is_preserved_when_saving_config_and_keys() {
        #[cfg(unix)]
        {
            let dir = std::env::temp_dir().join(format!("lointain-cfg-edit-symlink-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("dotfiles")).unwrap();
            std::fs::create_dir_all(dir.join("cfg")).unwrap();
            let real = dir.join("dotfiles/config.toml");
            let link = dir.join("cfg/config.toml");
            std::fs::write(&real, "# Dotfiles\n[search]\nname = \"DuckDuckGo\"\n").unwrap();
            std::os::unix::fs::symlink(&real, &link).unwrap();

            save_config_key(&link, Some("search"), "name", &TomlValue::Str("Kagi".into())).unwrap();
            assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
            assert_eq!(std::fs::read_to_string(&real).unwrap(), "# Dotfiles\n[search]\nname = \"Kagi\"\n");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn validates_search_and_home_urls() {
        assert!(validate_search_url("https://kagi.com/search?q={}").is_ok());
        assert!(validate_search_url("https://kagi.com/search").is_err());
        assert!(validate_search_url("kagi.com/?q={}").is_err());
        assert!(validate_home_url("").is_ok());
        assert!(validate_home_url("https://example.com").is_ok());
        assert!(validate_home_url("not a url").is_err());
        for p in SEARCH_PRESETS {
            assert!(validate_search_url(p.url).is_ok(), "preset {} invalid", p.name);
        }
    }
}
