//! `config.toml`: the user's settings. Every key is optional; a missing file is the defaults.

use serde::{Deserialize, Serialize};

pub const DEFAULT_FILE: &str = include_str!("../../../defaults/config.toml");

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// How much of the desktop shows through the window frame, blurred: "none", "low", "medium"
    /// or "high". The page itself always stays solid.
    pub transparency: String,
    /// How large Lointain's own text is: "default", "large" or "largest". Websites keep theirs.
    pub text_size: String,
    pub search: Search,
    /// Unpacked extension folders loaded at startup. `~` is your home folder; relative paths are
    /// under the config folder.
    pub extensions: Vec<String>,
    pub sidebar: Sidebar,
    /// Bring back the loose tabs that were open. Everything else in the session (spaces, folders,
    /// pinned and kept tabs) always comes back.
    pub restore_session: bool,
    /// Show short text captions on icon-first pickers in Settings and Welcome (default false).
    pub icon_labels: bool,
    pub downloads: Downloads,
    pub pages: Pages,
    pub ai: Ai,
    pub tabs: Tabs,
    pub shelf: Shelf,
    pub history: History,
    pub privacy: Privacy,
    pub agents: Agents,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Agents {
    /// ⌥↵ in the command bar hands what you typed to your own agent.
    pub ask: bool,
    /// Which agent that is: "claude" (Claude Code, the default) or "codex".
    pub program: String,
}

impl Default for Agents {
    fn default() -> Self {
        Agents { ask: true, program: "claude".into() }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Shelf {
    /// Whole days a folder or Space let go stays on the shelf before it is deleted for good, with
    /// a Space's logins. 0 = never deleted.
    pub keep_days: u32,
}

impl Default for Shelf {
    fn default() -> Self {
        Shelf { keep_days: 30 }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct History {
    /// Whole days a visit is kept before it is deleted for good. 0 = forever.
    pub keep_days: u32,
}

impl Default for History {
    fn default() -> Self {
        History { keep_days: 365 }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Tabs {
    /// Minutes a tab stays out of view before it goes to sleep (its page is let go, its row
    /// stays). A whole number; 0 = never.
    pub sleep_after: u32,
    /// Maximum number of non-private tabs kept awake (with a live Chromium page) at once.
    /// Background tabs beyond this working set sleep in least-recently-used order after a
    /// grace period; 0 = no limit.
    pub max_awake: u32,
}

impl Default for Tabs {
    fn default() -> Self {
        Tabs { sleep_after: 120, max_awake: 0 }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Ai {
    /// Active AI provider: "", "openrouter", "chatgpt", or "ollama".
    /// Secrets (API keys and OAuth tokens) are never stored in config.toml.
    pub provider: String,
    /// Optional model identifier chosen for the active provider.
    pub model: String,
    /// Optional local endpoint (e.g. "http://127.0.0.1:11434" for Ollama).
    pub endpoint: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Pages {
    /// Light or dark for the whole of Lointain: its window, websites and extension popups.
    /// "system" (as the Mac is), "light" or "dark".
    ///
    /// The key is older than the window's dark mode, when it was for websites only. It kept its
    /// name so that a config.toml written then still loads, there is one place that says it, and an
    /// older Lointain can read the file too. Its fourth value, "theme", had websites match
    /// Lointain. They always do now, so it reads as "system" (`read_scheme`).
    #[serde(deserialize_with = "read_scheme")]
    pub scheme: String,
}

/// What `[pages] scheme` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    System,
    Light,
    Dark,
}

impl Appearance {
    /// As config.toml writes it.
    pub fn id(self) -> &'static str {
        match self {
            Appearance::System => "system",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }
}

impl Pages {
    /// Asked before every frame, so it makes no copy.
    pub fn appearance(&self) -> Appearance {
        match self.scheme.trim() {
            s if s.eq_ignore_ascii_case("light") => Appearance::Light,
            s if s.eq_ignore_ascii_case("dark") => Appearance::Dark,
            _ => Appearance::System,
        }
    }
}

fn read_scheme<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let written = String::deserialize(d)?;
    Ok(if written.trim().eq_ignore_ascii_case("theme") { Pages::default().scheme } else { written })
}

impl Default for Pages {
    fn default() -> Self {
        Pages { scheme: "system".into() }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Privacy {
    /// Chromium offers to save the passwords you type, in the Space you type them in. Off: that is
    /// a password manager's job. What it saved before stays, and is still filled in.
    pub save_passwords: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Downloads {
    /// Where downloads go. `~` is your home folder.
    pub folder: String,
    /// Show downloads as cards in the sidebar (else only chrome://downloads lists them).
    pub sidebar: bool,
    /// Preview web and downloaded PDFs inside Lointain tabs instead of opening Preview.app.
    pub preview_pdfs: bool,
}

impl Default for Downloads {
    fn default() -> Self {
        Downloads { folder: "~/Downloads".into(), sidebar: true, preview_pdfs: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Suggest {
    /// Use the built-in suggest URL for known engines (DuckDuckGo, Google, Kagi); off for others.
    #[default]
    Auto,
    /// Suggestions disabled (`suggest = false` or `suggest = ""`).
    Off,
    /// Custom suggest URL template with `{}` where the encoded query goes.
    Url(String),
}

impl<'de> Deserialize<'de> for Suggest {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Suggest;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a suggest URL template string or a boolean")
            }
            fn visit_bool<E>(self, v: bool) -> Result<Suggest, E> {
                Ok(if v { Suggest::Auto } else { Suggest::Off })
            }
            fn visit_str<E>(self, v: &str) -> Result<Suggest, E> {
                let s = v.trim();
                Ok(if s.is_empty() { Suggest::Off } else { Suggest::Url(s.to_string()) })
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

impl Serialize for Suggest {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Suggest::Auto => serializer.serialize_bool(true),
            Suggest::Off => serializer.serialize_bool(false),
            Suggest::Url(u) => serializer.serialize_str(u),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Search {
    pub name: String,
    /// The search URL with `{}` where the words go.
    pub url: String,
    /// Search suggestions endpoint: omitted or `true` uses the default for known engines
    /// (DuckDuckGo, Google, Kagi); a URL with `{}` sets a custom one; `false` or `""` turns
    /// suggestions off.
    pub suggest: Suggest,
}

impl Search {
    /// The resolved suggest URL template (`{}` where the words go), or `None` when off or unknown.
    pub fn suggest_template(&self) -> Option<&str> {
        match &self.suggest {
            Suggest::Off => None,
            Suggest::Url(u) => (!u.trim().is_empty()).then_some(u.as_str()),
            Suggest::Auto => crate::suggest::known_url(&self.url),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Sidebar {
    pub side: String,
    pub visible: bool,
    /// Show installed extensions in the sidebar's dock above the Spaces bar (and compact buttons when collapsed).
    pub extensions: bool,
    /// How clicking an extension button or running it from the command bar opens it:
    /// "popover" (Arc-style floating popup window over the active page, default) or
    /// "tab" (full extension page tab, reusing an open tab in this space).
    pub extension_open: String,
    /// Where an extension's popup opens over the page: "right" (the page's top-right corner,
    /// as Chrome's toolbar puts it) or "left" (its top-left, beside the sidebar's buttons).
    pub popup: String,
    /// Extension ids kept in the sidebar's dock (in display order). Empty puts every installed
    /// extension with a page in the dock; the collapsed strip then shows its first two.
    pub pinned_extensions: Vec<String>,
    /// Swipe sideways with two fingers on the sidebar to change Space (Arc's gesture).
    pub swipe_spaces: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            transparency: "medium".into(),
            text_size: "default".into(),
            search: Search::default(),
            extensions: vec![],
            sidebar: Sidebar::default(),
            restore_session: true,
            icon_labels: false,
            downloads: Downloads::default(),
            pages: Pages::default(),
            ai: Ai::default(),
            tabs: Tabs::default(),
            shelf: Shelf::default(),
            history: History::default(),
            privacy: Privacy::default(),
            agents: Agents::default(),
        }
    }
}
impl Default for Search {
    fn default() -> Self {
        Search { name: "DuckDuckGo".into(), url: "https://duckduckgo.com/?q={}".into(), suggest: Suggest::Auto }
    }
}
impl Default for Sidebar {
    fn default() -> Self {
        Sidebar {
            side: "left".into(),
            visible: true,
            extensions: true,
            extension_open: "popover".into(),
            popup: "right".into(),
            pinned_extensions: vec![],
            swipe_spaces: true,
        }
    }
}

/// The transparency levels, in order, and how much of the frame each lets through (0 = solid).
pub const TRANSPARENCY: [(&str, f32); 4] = [("none", 0.0), ("low", 0.25), ("medium", 0.45), ("high", 0.65)];

/// The sizes of Lointain's own text, in order, and how many times the default each is.
pub const TEXT_SIZES: [(&str, f32); 3] = [("default", 1.0), ("large", 1.15), ("largest", 1.3)];

impl Config {
    pub fn parse(src: &str) -> Result<Config, String> {
        let c: Config = toml::from_str(src).map_err(|e: toml::de::Error| e.message().to_string())?;
        if glass(&c.transparency).is_none() {
            return Err(format!("transparency = \"{}\" is not one of none, low, medium, high", c.transparency));
        }
        if text_size(&c.text_size).is_none() {
            return Err(format!("text_size = \"{}\" is not one of default, large, largest", c.text_size));
        }
        Ok(c)
    }

    /// How many times its default size Lointain's own text is.
    pub fn text_scale(&self) -> f32 {
        text_size(&self.text_size).map_or(1.0, |i| TEXT_SIZES[i].1)
    }

    /// The text size one step larger (`1`) or smaller (`-1`) than now, or the default (`0`). At an
    /// end it stays.
    pub fn text_size_step(&self, dir: i32) -> &'static str {
        let now = text_size(&self.text_size).unwrap_or(0);
        let to = if dir == 0 { 0 } else { now.saturating_add_signed(dir.signum() as isize).min(TEXT_SIZES.len() - 1) };
        TEXT_SIZES[to].0
    }

    /// How much of the desktop shows through the window frame: 0 (solid) to 1.
    pub fn glass(&self) -> f32 {
        glass(&self.transparency).unwrap_or(0.45)
    }
}

fn text_size(name: &str) -> Option<usize> {
    TEXT_SIZES.iter().position(|(n, _)| n.eq_ignore_ascii_case(name.trim()))
}

fn glass(level: &str) -> Option<f32> {
    TRANSPARENCY.iter().find(|(n, _)| n.eq_ignore_ascii_case(level.trim())).map(|(_, g)| *g)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_size_steps_stop_at_both_ends_and_zero_is_the_default() {
        let at = |name: &str| Config { text_size: name.into(), ..Config::default() };
        assert_eq!(["default", "large", "largest"].map(|n| at(n).text_size_step(1)), ["large", "largest", "largest"]);
        assert_eq!(["default", "large", "largest"].map(|n| at(n).text_size_step(-1)), ["default", "default", "large"]);
        assert_eq!(at("largest").text_size_step(0), "default");
        assert_eq!(Config::default().text_scale(), 1.0);
        assert!(Config::parse("text_size = \"huge\"").is_err());
    }

    /// Private browsing has one look now. A config.toml that still picks one loads, and says nothing.
    #[test]
    fn a_config_that_still_picks_a_private_look_loads() {
        for look in ["\"night\"", "\"theme\"", "3"] {
            assert_eq!(Config::parse(&format!("[private]\nlook = {look}\n")).unwrap(), Config::default(), "{look}");
        }
    }

    /// A config.toml written when `[pages] scheme` was for websites only still loads, and says the
    /// same about the whole of Lointain. "theme", which had websites match it, follows the Mac now.
    #[test]
    fn the_scheme_of_an_older_config_carries_over() {
        for (written, scheme, appearance) in [
            ("system", "system", Appearance::System),
            ("light", "light", Appearance::Light),
            ("dark", "dark", Appearance::Dark),
            ("Dark", "Dark", Appearance::Dark),
            ("theme", "system", Appearance::System),
            ("Theme", "system", Appearance::System),
        ] {
            let c = Config::parse(&format!("[pages]\nscheme = \"{written}\"\n")).unwrap();
            assert_eq!((c.pages.scheme.as_str(), c.pages.appearance()), (scheme, appearance), "{written}");
        }
        assert_eq!(Config::parse("").unwrap().pages.appearance(), Appearance::System);
    }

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
        assert!(Config::parse("icon_labels = 3").is_err());
        assert_eq!(Config::parse("transparency = \"lots\"").unwrap_err(), "transparency = \"lots\" is not one of none, low, medium, high");
    }

    #[test]
    fn a_file_from_before_the_colour_picker_still_loads() {
        let c = Config::parse("theme = \"paper\"\ntheme_cycle = [\"dusk\"]\n").unwrap();
        assert_eq!(c, Config::default());
    }

    /// `spaces` named the spaces a new profile started with. Every config.toml written then has it.
    #[test]
    fn a_file_that_still_names_the_first_spaces_loads() {
        let c = Config::parse("spaces = [\"Personal\", \"Work\", \"Reading\"]\nrestore_session = false\n").unwrap();
        assert_eq!(c, Config { restore_session: false, ..Config::default() });
    }

    #[test]
    fn search_suggest_settings_and_engine_defaults() {
        // Default: DuckDuckGo auto-resolves its suggest URL.
        let def = Config::default();
        assert_eq!(def.search.suggest_template(), Some("https://duckduckgo.com/ac/?q={}&type=list"));

        // Google and Kagi auto-resolve from [search] url.
        let g = Config::parse("[search]\nname = \"Google\"\nurl = \"https://www.google.com/search?q={}\"\n").unwrap();
        assert_eq!(g.search.suggest_template(), Some("https://suggestqueries.google.com/complete/search?client=firefox&q={}"));
        let k = Config::parse("[search]\nname = \"Kagi\"\nurl = \"https://kagi.com/search?q={}\"\n").unwrap();
        assert_eq!(k.search.suggest_template(), Some("https://kagi.com/api/autosuggest?q={}"));

        // Unknown engine gets no suggestions by default.
        let u = Config::parse("[search]\nname = \"Custom\"\nurl = \"https://search.example/?q={}\"\n").unwrap();
        assert_eq!(u.search.suggest_template(), None);

        // Explicit custom suggest URL works even on an unknown engine.
        let custom = Config::parse("[search]\nurl = \"https://search.example/?q={}\"\nsuggest = \"https://search.example/ac?q={}\"\n").unwrap();
        assert_eq!(custom.search.suggest_template(), Some("https://search.example/ac?q={}"));

        // Turning suggestions off via false or empty string.
        let off_bool = Config::parse("[search]\nsuggest = false\n").unwrap();
        assert_eq!(off_bool.search.suggest, Suggest::Off);
        assert_eq!(off_bool.search.suggest_template(), None);
        let off_empty = Config::parse("[search]\nsuggest = \"\"\n").unwrap();
        assert_eq!(off_empty.search.suggest, Suggest::Off);
        assert_eq!(off_empty.search.suggest_template(), None);
        let on_bool = Config::parse("[search]\nsuggest = true\n").unwrap();
        assert_eq!(on_bool.search.suggest, Suggest::Auto);
        assert!(on_bool.search.suggest_template().is_some());

        // Bad type is reported.
        assert!(Config::parse("[search]\nsuggest = 123\n").is_err());
    }

    #[test]
    fn sleep_after_is_whole_minutes_with_zero_for_never() {
        assert_eq!(Config::default().tabs.sleep_after, 120);
        assert_eq!(Config::parse("").unwrap().tabs.sleep_after, 120);
        assert_eq!(Config::parse("[tabs]\nsleep_after = 0\n").unwrap().tabs.sleep_after, 0);
        // Any whole number is valid, not only the choices Settings offers.
        assert_eq!(Config::parse("[tabs]\nsleep_after = 45\n").unwrap().tabs.sleep_after, 45);
        assert!(Config::parse("[tabs]\nsleep_after = -5\n").is_err());
        assert!(Config::parse("[tabs]\nsleep_after = 1.5\n").is_err());
        assert!(Config::parse("[tabs]\nsleep_after = \"2 h\"\n").is_err());
    }
}
