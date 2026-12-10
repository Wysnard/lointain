//! `config.toml`: the user's settings. Every key is optional; a missing file is the defaults.

use serde::{Deserialize, Serialize};

pub const DEFAULT_FILE: &str = include_str!("../../../defaults/config.toml");

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// How much of the desktop shows through the window frame, blurred: "none", "low", "medium"
    /// or "high". The page itself always stays solid.
    pub transparency: String,
    pub search: Search,
    /// What a new tab opens before you type ("" = the command bar only).
    pub home: String,
    /// Unpacked extension folders loaded at startup. `~` is your home folder; relative paths are
    /// under the config folder.
    pub extensions: Vec<String>,
    pub sidebar: Sidebar,
    /// Names of the spaces created on first run.
    pub spaces: Vec<String>,
    /// Restore tabs and spaces from the last session.
    pub restore_session: bool,
    pub mods: Mods,
    pub downloads: Downloads,
    pub pages: Pages,
    pub private: Private,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Private {
    /// How the private space looks: "night" (its own dark frame, whatever the theme) or "theme"
    /// (the theme's own colours, with the private marks only).
    pub look: String,
}

impl Default for Private {
    fn default() -> Self {
        Private { look: "night".into() }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Pages {
    /// Light or dark mode for pages and extension popups: "system" (the Mac's), "light", "dark",
    /// or "theme" (the Lointain theme's appearance).
    pub scheme: String,
}

impl Default for Pages {
    fn default() -> Self {
        Pages { scheme: "light".into() }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Downloads {
    /// Where downloads go. `~` is your home folder.
    pub folder: String,
    /// Show downloads as cards in the sidebar (else only chrome://downloads lists them).
    pub sidebar: bool,
}

impl Default for Downloads {
    fn default() -> Self {
        Downloads { folder: "~/Downloads".into(), sidebar: true }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Search {
    pub name: String,
    /// The search URL with `{}` where the words go.
    pub url: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Sidebar {
    pub side: String,
    pub visible: bool,
    /// The row of extension buttons under the address.
    pub extensions: bool,
    /// Where an extension's popup opens over the page: "right" (the page's top-right corner,
    /// as Chrome's toolbar puts it) or "left" (its top-left, beside the sidebar's buttons).
    pub popup: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Mods {
    pub enabled: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            transparency: "medium".into(),
            search: Search::default(),
            home: String::new(),
            extensions: vec![],
            sidebar: Sidebar::default(),
            spaces: vec!["Personal".into(), "Work".into()],
            restore_session: true,
            mods: Mods { enabled: true },
            downloads: Downloads::default(),
            pages: Pages::default(),
            private: Private::default(),
        }
    }
}
impl Default for Search {
    fn default() -> Self {
        Search { name: "DuckDuckGo".into(), url: "https://duckduckgo.com/?q={}".into() }
    }
}
impl Default for Sidebar {
    fn default() -> Self {
        Sidebar { side: "left".into(), visible: true, extensions: true, popup: "right".into() }
    }
}
impl Default for Mods {
    fn default() -> Self {
        Mods { enabled: true }
    }
}

/// The transparency levels, in order, and how much of the frame each lets through (0 = solid).
pub const TRANSPARENCY: [(&str, f32); 4] = [("none", 0.0), ("low", 0.25), ("medium", 0.45), ("high", 0.65)];

impl Config {
    pub fn parse(src: &str) -> Result<Config, String> {
        let c: Config = toml::from_str(src).map_err(|e: toml::de::Error| e.message().to_string())?;
        if glass(&c.transparency).is_none() {
            return Err(format!("transparency = \"{}\" is not one of none, low, medium, high", c.transparency));
        }
        Ok(c)
    }

    /// How much of the desktop shows through the window frame: 0 (solid) to 1.
    pub fn glass(&self) -> f32 {
        glass(&self.transparency).unwrap_or(0.45)
    }
}

fn glass(level: &str) -> Option<f32> {
    TRANSPARENCY.iter().find(|(n, _)| n.eq_ignore_ascii_case(level.trim())).map(|(_, g)| *g)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_file_is_the_defaults() {
        assert_eq!(Config::parse(DEFAULT_FILE).unwrap(), Config::default());
    }

    #[test]
    fn partial_files_keep_defaults() {
        let c = Config::parse("transparency = \"high\"\n[search]\nname = \"Kagi\"\n").unwrap();
        assert_eq!(c.glass(), 0.65);
        assert_eq!(c.search.name, "Kagi");
        assert_eq!(c.search.url, Search::default().url);
        assert!(c.restore_session);
    }

    #[test]
    fn errors_are_reported() {
        assert!(Config::parse("home = 3").is_err());
        assert_eq!(Config::parse("transparency = \"lots\"").unwrap_err(), "transparency = \"lots\" is not one of none, low, medium, high");
    }

    #[test]
    fn a_file_from_before_the_colour_picker_still_loads() {
        let c = Config::parse("theme = \"paper\"\ntheme_cycle = [\"dusk\"]\n").unwrap();
        assert_eq!(c, Config::default());
    }
}
