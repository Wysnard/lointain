//! Themes by name in the command bar ("Theme: Moss"), and a theme choice that survives a
//! restart: picking one writes `theme = "…"` into config.toml.
//!
//! Cut: delete this file, its `mod themes;` line, and the two `themes::` calls in state.rs
//! (`results` and `choose`). "Switch theme" then cycles without saving, as before.

use std::path::Path;

use lointain_core::commands::ModCommand;

use crate::files;
use crate::state::State;

const PREFIX: &str = "theme:";

/// One command per theme, bundled ones first, then the files in themes/.
pub fn commands(s: &State) -> Vec<ModCommand> {
    s.theme_names
        .iter()
        .map(|n| ModCommand {
            id: format!("{PREFIX}{n}"),
            title: format!("Theme: {}", display(n)),
            keywords: "theme colors colours appearance look".into(),
        })
        .collect()
}

/// Runs `id` when it is a theme command. False for anything else.
pub fn run(s: &mut State, id: &str) -> bool {
    let Some(name) = id.strip_prefix(PREFIX) else { return false };
    set(s, name);
    true
}

/// Applies the theme `name` now and remembers it in config.toml.
pub fn set(s: &mut State, name: &str) {
    match files::load_theme(&s.dir, name) {
        Ok(t) => {
            s.theme = t;
            s.config.theme = name.to_string();
            s.apply_theme();
            s.notify(format!("Theme: {}", s.theme.name));
            if let Err(e) = remember(&s.dir.join("config.toml"), name) {
                s.notify(format!("Theme applied, not saved: {e}"));
            }
        }
        Err(e) => s.notify(e),
    }
}

/// "my-theme" → "My theme".
fn display(name: &str) -> String {
    let words = name.replace(['-', '_'], " ");
    let mut c = words.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Rewrites the `theme = …` line of config.toml, keeping every other line and comment as it
/// is; adds the line at the top when there is none.
pub fn remember(path: &Path, name: &str) -> std::io::Result<()> {
    let src = std::fs::read_to_string(path).unwrap_or_default();
    let line = format!("theme = \"{name}\"");
    let mut done = false;
    let mut in_table = false;
    let mut out: Vec<String> = Vec::new();
    for l in src.lines() {
        let t = l.trim_start();
        if t.starts_with('[') {
            in_table = true;
        }
        let is_theme = !in_table && t.starts_with("theme") && t["theme".len()..].trim_start().starts_with('=');
        if is_theme && !done {
            out.push(line.clone());
            done = true;
        } else {
            out.push(l.to_string());
        }
    }
    if !done {
        out.insert(0, line);
    }
    let mut text = out.join("\n");
    text.push('\n');
    if text == src {
        return Ok(());
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(src: &str, name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("lointain-theme-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.toml");
        std::fs::write(&p, src).unwrap();
        remember(&p, name).unwrap();
        let out = std::fs::read_to_string(&p).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        out
    }

    #[test]
    fn replaces_only_the_top_level_theme_line() {
        let src = "# my settings\ntheme = \"dusk\" # dark\ntheme_cycle = [\"dusk\"]\n\n[search]\ntheme = \"not this one\"\n";
        let out = roundtrip(src, "moss");
        assert_eq!(out, "# my settings\ntheme = \"moss\"\ntheme_cycle = [\"dusk\"]\n\n[search]\ntheme = \"not this one\"\n");
        assert_eq!(lointain_core::config::Config::parse(&out).unwrap().theme, "moss");
    }

    #[test]
    fn adds_the_line_when_missing() {
        let out = roundtrip("home = \"\"\n", "paper");
        assert!(out.starts_with("theme = \"paper\"\n"));
    }

    #[test]
    fn the_shipped_config_keeps_its_comments() {
        let out = roundtrip(lointain_core::config::DEFAULT_FILE, "ember");
        assert_eq!(lointain_core::config::Config::parse(&out).unwrap().theme, "ember");
        assert_eq!(out.lines().count(), lointain_core::config::DEFAULT_FILE.lines().count());
        assert!(out.contains("# A bundled theme"));
    }

    #[test]
    fn names_read_well() {
        assert_eq!(display("my-theme"), "My theme");
        assert_eq!(display("dusk"), "Dusk");
    }
}
