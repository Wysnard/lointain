//! Design tokens: Lointain's one look, Air, in the light (`defaults/themes/air.toml`) and in the
//! dark (`air-dark.toml`). The person picks each space's colour, light or dark, and the window's
//! transparency (config.toml); the rest is fixed. A look written
//! here may still say `extends = "air"` and change a few keys, as private browsing's night does.

use serde::Deserialize;

/// The bundled look, as shipped in `defaults/themes`: light, and dark.
pub const BUNDLED: [(&str, &str); 2] = [
    ("air", include_str!("../../../defaults/themes/air.toml")),
    ("air-dark", include_str!("../../../defaults/themes/air-dark.toml")),
];

/// Default palette index for the initial (Personal / first) Space: Air's neutral Grey.
/// Appended at index 6 so saved palette indices 0..=5 (Blue, Pink, Green, Sand, Lilac, Stone)
/// keep their exact colours and Work (1 = Pink) / Reading (2 = Green) never shift.
pub const DEFAULT_SPACE_HUE: usize = 6;

/// Palette swatch names in `defaults/themes/air.toml` `spaces` index order.
pub const SPACE_NAMES: [&str; 7] = ["Blue", "Pink", "Green", "Sand", "Lilac", "Stone", "Grey"];

/// Display order of palette swatches in UI pickers and the command bar: default neutral Grey
/// first, followed by the chromatic palette in Air's original order.
pub const SPACE_ORDER: [usize; 7] = [6, 0, 1, 2, 3, 4, 5];

/// Human-readable palette name for `hue` (wrapping cleanly across `SPACE_NAMES`).
pub fn space_name(hue: usize) -> &'static str {
    SPACE_NAMES[hue % SPACE_NAMES.len()]
}

/// Resolves a palette colour name (case-insensitive, accepting both `"grey"` and `"gray"`)
/// to its index in Air's `spaces` palette.
pub fn space_palette_index(name: &str) -> Option<usize> {
    let lower = name.trim().to_ascii_lowercase();
    if lower == "gray" {
        return Some(DEFAULT_SPACE_HUE);
    }
    SPACE_NAMES.iter().position(|n| n.eq_ignore_ascii_case(&lower))
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Theme {
    pub name: String,
    /// "dark" or "light": which way text and shadows go.
    pub appearance: String,
    pub colors: Colors,
    /// One colour per space, in order; spaces past the end wrap around.
    pub spaces: Vec<String>,
    pub radius: Radius,
    pub layout: Layout,
    pub motion: Motion,
    pub effects: Effects,
    pub font: Font,
    /// Edges: each element's line width and colour. Missing in an old theme file: Dusk's.
    #[serde(default)]
    pub borders: Borders,
    /// Drop shadows under the page card, the command bar, the selected tab and notices.
    #[serde(default)]
    pub shadows: Shadows,
}

/// A line around an element. `color` "" is the theme's `[colors] line`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Line {
    pub width: f32,
    #[serde(default)]
    pub color: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default)]
pub struct Borders {
    /// The hairline around the page card.
    pub page: Line,
    /// The command bar's and the find bar's edge.
    pub bar: Line,
    /// Notices and download cards in the sidebar.
    pub notice: Line,
    /// The selected tab's row.
    pub active_tab: Line,
}

/// A drop shadow: how far down it falls (`y`), how soft it is (`blur`, 0 = none) and its colour.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Shade {
    pub y: f32,
    pub blur: f32,
    pub color: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default)]
pub struct Shadows {
    pub page: Shade,
    pub bar: Shade,
    pub active_tab: Shade,
    pub notice: Shade,
}

fn line(width: f32, color: &str) -> Line {
    Line { width, color: color.into() }
}
fn shade(y: f32, blur: f32, color: &str) -> Shade {
    Shade { y, blur, color: color.into() }
}

impl Default for Borders {
    /// Dusk's: what every dark theme had before these keys existed.
    fn default() -> Self {
        Borders { page: line(1.0, ""), bar: line(1.0, "#FFFFFF1A"), notice: line(1.0, ""), active_tab: line(0.0, "") }
    }
}
impl Default for Shadows {
    fn default() -> Self {
        Shadows { page: shade(2.0, 14.0, "#00000059"), bar: shade(24.0, 60.0, "#0000008C"), active_tab: shade(1.0, 4.0, "#00000040"), notice: shade(0.0, 0.0, "#00000000") }
    }
}

impl Shadows {
    /// Paper's: what every light theme had before these keys existed.
    pub fn light() -> Self {
        Shadows { page: shade(2.0, 14.0, "#0000001A"), bar: shade(24.0, 60.0, "#00000038"), active_tab: shade(1.0, 4.0, "#00000014"), notice: shade(0.0, 0.0, "#00000000") }
    }
}

impl Borders {
    pub fn named(&self) -> [(&'static str, &Line); 4] {
        [("page", &self.page), ("bar", &self.bar), ("notice", &self.notice), ("active_tab", &self.active_tab)]
    }
}
impl Shadows {
    pub fn named(&self) -> [(&'static str, &Shade); 4] {
        [("page", &self.page), ("bar", &self.bar), ("active_tab", &self.active_tab), ("notice", &self.notice)]
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Colors {
    /// The window frame around the page.
    pub frame: String,
    /// How strongly the active space's colour tints the frame (0 to 1).
    pub tint: f32,
    /// Raised things: the command bar, hovered rows.
    pub surface: String,
    pub ink: String,
    pub muted: String,
    pub line: String,
    pub accent: String,
    /// What shows in the page card before a page paints.
    pub page: String,
    pub scrim: String,
    /// Semantic mode tones for the command bar (optional in older/custom themes; missing keys
    /// fall back to the bundled Air theme in `parse`).
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub danger: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Radius {
    pub page: f32,
    pub control: f32,
    pub bar: f32,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Layout {
    pub sidebar_width: f32,
    /// Space between the page card and the window edge.
    pub gutter: f32,
    pub row_height: f32,
    pub bar_width: f32,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Motion {
    /// Seconds an extension's popup takes to come up, about twice over; 0 turns that off. The
    /// command bar, which it was named for, is there at once.
    pub bar: f32,
    pub sidebar: f32,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Effects {
    /// Blur what is behind the command bar (the page) with the system material.
    pub bar_blur: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Font {
    /// A family name the system knows ("" = the app default).
    pub family: String,
    pub size: f32,
}

#[derive(Debug, PartialEq)]
pub enum ThemeError {
    Toml(String),
    UnknownBase(String),
    BadColor(String, String),
    /// A number outside what the window can be drawn with: key, value, lowest, highest.
    OutOfRange(String, f32, f32, f32),
}

impl std::fmt::Display for ThemeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ThemeError::Toml(e) => write!(f, "theme file: {e}"),
            ThemeError::UnknownBase(b) => write!(f, "theme extends \"{b}\", which is not a bundled theme"),
            ThemeError::BadColor(k, v) => write!(f, "colour {k} = \"{v}\" is not #rgb, #rgba, #rrggbb or #rrggbbaa"),
            ThemeError::OutOfRange(k, v, lo, hi) => write!(f, "{k} = {v} is outside {lo} to {hi}"),
        }
    }
}

pub fn bundled(name: &str) -> Option<&'static str> {
    BUNDLED.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
}

/// Reads a theme. A file with `extends` is laid over that bundled theme, key by key.
pub fn parse(src: &str) -> Result<Theme, ThemeError> {
    let user: toml::Table = src.parse().map_err(|e: toml::de::Error| ThemeError::Toml(e.message().to_string()))?;
    let base_name = user.get("extends").and_then(|v| v.as_str()).map(str::to_string);
    let mut merged = match &base_name {
        Some(b) => bundled_table(b, 0)?,
        None => toml::Table::new(),
    };
    merge(&mut merged, user);
    let (has_borders, has_shadows) = (merged.contains_key("borders"), merged.contains_key("shadows"));
    let mut theme: Theme = toml::Value::Table(merged).try_into().map_err(|e: toml::de::Error| ThemeError::Toml(e.message().to_string()))?;
    // Fill any missing semantic bar tones from the bundled Air theme rather than hardcoded hexes.
    if theme.colors.query.is_empty() || theme.colors.command.is_empty() || theme.colors.danger.is_empty() {
        let air = bundled_table("air", 0)?;
        if let Some(c) = air.get("colors").and_then(|v| v.as_table()) {
            let pick = |k: &str| c.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_string();
            if theme.colors.query.is_empty() {
                theme.colors.query = pick("query");
            }
            if theme.colors.command.is_empty() {
                theme.colors.command = pick("command");
            }
            if theme.colors.danger.is_empty() {
                theme.colors.danger = pick("danger");
            }
        }
    }
    // A light theme written before these tables existed keeps the light edges and shadows it had.
    if !theme.dark() {
        if !has_borders {
            theme.borders.bar.color = "#00000014".into();
        }
        if !has_shadows {
            theme.shadows = Shadows::light();
        }
    }
    for (k, v) in theme.colors.named() {
        parse_hex(v).ok_or_else(|| ThemeError::BadColor(k.into(), v.into()))?;
    }
    for (k, l) in theme.borders.named() {
        if !l.color.is_empty() {
            parse_hex(&l.color).ok_or_else(|| ThemeError::BadColor(format!("[borders] {k}"), l.color.clone()))?;
        }
        if !(0.0..=8.0).contains(&l.width) || l.width.is_nan() {
            return Err(ThemeError::OutOfRange(format!("[borders] {k} width"), l.width, 0.0, 8.0));
        }
    }
    for (k, sh) in theme.shadows.named() {
        parse_hex(&sh.color).ok_or_else(|| ThemeError::BadColor(format!("[shadows] {k}"), sh.color.clone()))?;
        if !(0.0..=120.0).contains(&sh.blur) || sh.blur.is_nan() {
            return Err(ThemeError::OutOfRange(format!("[shadows] {k} blur"), sh.blur, 0.0, 120.0));
        }
        if !(-40.0..=60.0).contains(&sh.y) || sh.y.is_nan() {
            return Err(ThemeError::OutOfRange(format!("[shadows] {k} y"), sh.y, -40.0, 60.0));
        }
    }
    for (i, v) in theme.spaces.iter().enumerate() {
        parse_hex(v).ok_or_else(|| ThemeError::BadColor(format!("spaces[{i}]"), v.clone()))?;
    }
    // A slipped digit must not blank the window: a number out of range is a mistake like a bad
    // colour, so the last good theme stays and the notice names the key.
    let ranges: [(&str, f32, f32, f32); 13] = [
        ("[layout] sidebar_width", theme.layout.sidebar_width, 160.0, 480.0),
        ("[layout] gutter", theme.layout.gutter, 0.0, 40.0),
        ("[layout] row_height", theme.layout.row_height, 24.0, 64.0),
        ("[layout] bar_width", theme.layout.bar_width, 400.0, 1200.0),
        ("[radius] page", theme.radius.page, 0.0, 40.0),
        ("[radius] control", theme.radius.control, 0.0, 24.0),
        ("[radius] bar", theme.radius.bar, 0.0, 40.0),
        ("[font] size", theme.font.size, 10.0, 20.0),
        ("[colors] tint", theme.colors.tint, 0.0, 1.0),
        ("[motion] bar", theme.motion.bar, 0.0, 2.0),
        ("[motion] sidebar", theme.motion.sidebar, 0.0, 2.0),
        ("spaces (how many)", theme.spaces.len() as f32, 1.0, 64.0),
        ("[layout] sidebar_width + gutter", theme.layout.sidebar_width + theme.layout.gutter, 160.0, 520.0),
    ];
    for (k, v, lo, hi) in ranges {
        if !(lo..=hi).contains(&v) || v.is_nan() {
            return Err(ThemeError::OutOfRange(k.into(), v, lo, hi));
        }
    }
    Ok(theme)
}

/// A bundled theme as a table, its own `extends` chain resolved (Ink extends Paper extends Dusk).
fn bundled_table(name: &str, depth: u8) -> Result<toml::Table, ThemeError> {
    let src = bundled(name).ok_or_else(|| ThemeError::UnknownBase(name.to_string()))?;
    let table = src.parse::<toml::Table>().map_err(|e| ThemeError::Toml(e.to_string()))?;
    match table.get("extends").and_then(|v| v.as_str()) {
        Some(base) if base != name && depth < 4 => {
            let mut under = bundled_table(base, depth + 1)?;
            merge(&mut under, table);
            Ok(under)
        }
        _ => Ok(table),
    }
}

fn merge(into: &mut toml::Table, from: toml::Table) {
    for (k, v) in from {
        match (into.get_mut(&k), v) {
            (Some(toml::Value::Table(a)), toml::Value::Table(b)) => merge(a, b),
            (_, v) => {
                into.insert(k, v);
            }
        }
    }
}

impl Colors {
    pub fn named(&self) -> [(&'static str, &str); 11] {
        [
            ("frame", &self.frame),
            ("surface", &self.surface),
            ("ink", &self.ink),
            ("muted", &self.muted),
            ("line", &self.line),
            ("accent", &self.accent),
            ("page", &self.page),
            ("scrim", &self.scrim),
            ("query", &self.query),
            ("command", &self.command),
            ("danger", &self.danger),
        ]
    }
}

impl Theme {
    pub fn dark(&self) -> bool {
        self.appearance != "light"
    }
    pub fn space_color(&self, hue: usize) -> &str {
        &self.spaces[hue % self.spaces.len().max(1)]
    }
    /// Lointain's look: Air.
    pub fn default_theme() -> Theme {
        parse(bundled("air").unwrap()).expect("bundled air parses")
    }
    /// The same look in the dark.
    pub fn dark_theme() -> Theme {
        parse(bundled("air-dark").unwrap()).expect("bundled air-dark parses")
    }
    /// Private Night ([`night`]): a dark look that keeps its own violet, whatever the Space.
    pub fn is_private_night(&self) -> bool {
        self.dark() && self.name == "Private"
    }
}

/// The private Space's own colour: no palette place, no pick and no theme changes it.
pub const PRIVATE_COLOUR: &str = "#B8A6FF";

/// Private browsing's one look, on a light and on a dark Mac: the lights are off. A frame far darker
/// than any Space's, with a cold violet cast, and violet only in its marks and edges, so a glance
/// says that nothing here is kept before any word does.
const NIGHT: &str = r##"
extends = "air"
name = "Private"
appearance = "dark"
spaces = ["#B8A6FF"]

[colors]
frame = "#0E0A1A"
tint = 0.0
surface = "#1A1628"
ink = "#ECE8F6"
muted = "#C4BED9"
line = "#B8A6FF1F"
accent = "#B8A6FF"
page = "#08060F"
scrim = "#05040866"
query = "#7BB8FF"
command = "#E5B869"
danger = "#F28BA8"

[borders]
page = { width = 1.0, color = "#B8A6FF40" }
bar = { width = 1.0, color = "#B8A6FF33" }
notice = { width = 1.0, color = "#B8A6FF2E" }
active_tab = { width = 0.0, color = "" }

[shadows]
page = { y = 0.0, blur = 28.0, color = "#7C5CFF29" }
bar = { y = 24.0, blur = 60.0, color = "#000000A6" }
active_tab = { y = 1.0, blur = 4.0, color = "#00000059" }
notice = { y = 0.0, blur = 0.0, color = "#00000000" }
"##;

/// Private Night over `base`: its layout, type, motion and corners with the night's colours.
pub fn night(base: &Theme) -> Theme {
    static T: std::sync::OnceLock<Theme> = std::sync::OnceLock::new();
    let mut t = T.get_or_init(|| parse(NIGHT).expect("the night look parses")).clone();
    // The person's layout, type and motion stay: only the colours go dark.
    t.layout = base.layout.clone();
    t.font = base.font.clone();
    t.motion = base.motion.clone();
    t.radius = base.radius.clone();
    t
}

/// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa` to sRGB channels in 0..=1.
pub fn parse_hex(s: &str) -> Option<[f32; 4]> {
    let h = s.strip_prefix('#')?;
    let n = |i: usize, len: usize| u8::from_str_radix(h.get(i..i + len)?, 16).ok();
    let (r, g, b, a) = match h.len() {
        3 => (n(0, 1)? * 17, n(1, 1)? * 17, n(2, 1)? * 17, 255),
        4 => (n(0, 1)? * 17, n(1, 1)? * 17, n(2, 1)? * 17, n(3, 1)? * 17),
        6 => (n(0, 2)?, n(2, 2)?, n(4, 2)?, 255),
        8 => (n(0, 2)?, n(2, 2)?, n(4, 2)?, n(6, 2)?),
        _ => return None,
    };
    Some([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_look_parses() {
        let t = Theme::default_theme();
        assert_eq!(t.name, "Air");
        assert!(!t.dark());
        assert_eq!(t.spaces.len(), 7, "seven colours to pick from");
        assert_eq!(t.space_color(0), "#8FB3E6", "index 0 stays Blue");
        assert_eq!(t.space_color(1), "#E7A3B1", "index 1 stays Pink");
        assert_eq!(t.space_color(2), "#8CCB9B", "index 2 stays Green");
        assert_eq!(t.space_color(DEFAULT_SPACE_HUE), "#C8C8C8", "default index 6 is neutral Grey");
        assert_eq!(t.colors.query, "#8FB3E6", "semantic search blue stays intact");
        assert_eq!(space_palette_index("grey"), Some(6));
        assert_eq!(space_palette_index("Gray"), Some(6));
        assert_eq!(space_palette_index("blue"), Some(0));
        assert_eq!(space_palette_index("pink"), Some(1));
        assert_eq!(space_palette_index("unknown"), None);
    }

    #[test]
    fn a_look_overrides_one_key() {
        let t = parse("extends = \"air\"\n[colors]\naccent = \"#ff00aa\"\n").unwrap();
        let base = Theme::default_theme();
        assert_eq!(t.colors.accent, "#ff00aa");
        assert_eq!(t.colors.frame, base.colors.frame);
        assert_eq!(t.radius, base.radius);
        assert_eq!(t.shadows, base.shadows);
    }

    #[test]
    fn errors_name_the_problem() {
        assert_eq!(parse("extends = \"dusk\"").unwrap_err(), ThemeError::UnknownBase("dusk".into()));
        assert!(matches!(parse("extends = \"air\"\n[colors]\nink = \"red\"").unwrap_err(), ThemeError::BadColor(k, _) if k == "ink"));
        assert!(matches!(parse("extends = \"air\"\n[colors\n").unwrap_err(), ThemeError::Toml(_)));
        assert_eq!(parse("extends = \"air\"\n[shadows]\nbar = { y = 1, blur = 500, color = \"#000\" }\n").unwrap_err().to_string(), "[shadows] bar blur = 500 is outside 0 to 120");
        assert_eq!(parse("extends = \"air\"\n[borders]\nbar = { width = 20 }\n").unwrap_err().to_string(), "[borders] bar width = 20 is outside 0 to 8");
        assert_eq!(parse("extends = \"air\"\n[layout]\nsidebar_width = -50\n").unwrap_err().to_string(), "[layout] sidebar_width = -50 is outside 160 to 480");
    }

    #[test]
    fn hex() {
        assert_eq!(parse_hex("#fff"), Some([1.0, 1.0, 1.0, 1.0]));
        assert_eq!(parse_hex("#00000080").map(|c| (c[3] * 255.0).round()), Some(128.0));
        assert_eq!(parse_hex("fff"), None);
    }
}
