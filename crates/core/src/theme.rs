//! Design tokens. A theme is a TOML file; a user theme names a bundled base with
//! `extends = "dusk"` and overrides only what it changes.

use serde::Deserialize;

/// The bundled themes, as shipped in `defaults/themes`.
pub const BUNDLED: [(&str, &str); 5] = [
    ("dusk", include_str!("../../../defaults/themes/dusk.toml")),
    ("paper", include_str!("../../../defaults/themes/paper.toml")),
    ("moss", include_str!("../../../defaults/themes/moss.toml")),
    ("ember", include_str!("../../../defaults/themes/ember.toml")),
    ("ink", include_str!("../../../defaults/themes/ink.toml")),
];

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
    /// Seconds for the command bar's spring; 0 turns motion off.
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
    pub fn named(&self) -> [(&'static str, &str); 8] {
        [
            ("frame", &self.frame),
            ("surface", &self.surface),
            ("ink", &self.ink),
            ("muted", &self.muted),
            ("line", &self.line),
            ("accent", &self.accent),
            ("page", &self.page),
            ("scrim", &self.scrim),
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
    pub fn default_dark() -> Theme {
        parse(bundled("dusk").unwrap()).expect("bundled dusk parses")
    }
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
    fn every_bundled_theme_parses() {
        for (name, src) in BUNDLED {
            let t = parse(src).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(t.name.to_lowercase(), name);
            assert!(t.spaces.len() >= 4);
        }
    }

    #[test]
    fn a_user_theme_overrides_one_key() {
        let t = parse("extends = \"dusk\"\n[colors]\naccent = \"#ff00aa\"\n").unwrap();
        let base = Theme::default_dark();
        assert_eq!(t.colors.accent, "#ff00aa");
        assert_eq!(t.colors.frame, base.colors.frame);
        assert_eq!(t.radius, base.radius);
    }

    #[test]
    fn errors_name_the_problem() {
        assert_eq!(parse("extends = \"nope\"").unwrap_err(), ThemeError::UnknownBase("nope".into()));
        assert!(matches!(parse("extends = \"dusk\"\n[colors]\nink = \"red\"").unwrap_err(), ThemeError::BadColor(k, _) if k == "ink"));
        assert!(matches!(parse("extends = \"dusk\"\n[colors\n").unwrap_err(), ThemeError::Toml(_)));
    }

    #[test]
    fn border_and_shadow_tokens_layer_and_check() {
        let base = Theme::default_dark();
        assert_eq!(base.borders, Borders::default());
        assert_eq!(base.shadows, Shadows::default());
        let t = parse("extends = \"dusk\"\n[borders]\npage = { width = 2.0, color = \"#ff00aa\" }\n[shadows]\npage = { y = 0, blur = 0, color = \"#0000\" }\n").unwrap();
        assert_eq!(t.borders.page, line(2.0, "#ff00aa"));
        assert_eq!(t.borders.bar, base.borders.bar);
        assert_eq!(t.shadows.page.blur, 0.0);
        assert_eq!(t.shadows.bar, base.shadows.bar);
        // A table with only width keeps the line colour.
        assert_eq!(parse("extends = \"dusk\"\n[borders]\nnotice = { width = 0.5 }\n").unwrap().borders.notice, line(0.5, ""));
        let e = parse("extends = \"dusk\"\n[shadows]\nbar = { y = 1, blur = 500, color = \"#000\" }\n").unwrap_err();
        assert_eq!(e.to_string(), "[shadows] bar blur = 500 is outside 0 to 120");
        assert!(matches!(parse("extends = \"dusk\"\n[borders]\npage = { width = 1, color = \"blue\" }\n").unwrap_err(), ThemeError::BadColor(k, _) if k == "[borders] page"));
        assert_eq!(parse("extends = \"dusk\"\n[borders]\nbar = { width = 20 }\n").unwrap_err().to_string(), "[borders] bar width = 20 is outside 0 to 8");
        assert!(matches!(parse("extends = \"dusk\"\n[shadows]\nnotice = { y = 1, blur = 2, color = \"soft\" }\n").unwrap_err(), ThemeError::BadColor(k, _) if k == "[shadows] notice"));
        // An old standalone light theme keeps light shadows, as Paper has them.
        let paper = parse(bundled("paper").unwrap()).unwrap();
        let old_light: String = bundled("dusk").unwrap().split("[borders]").next().unwrap().replace("appearance = \"dark\"", "appearance = \"light\"");
        let t = parse(&old_light).unwrap();
        assert_eq!(t.shadows, paper.shadows);
        assert_eq!(t.borders.bar, paper.borders.bar);
        // A theme file from before these keys (no extends, no tables) still loads.
        let old: String = bundled("dusk").unwrap().split("[borders]").next().unwrap().to_string();
        assert_eq!(parse(&old).unwrap().borders, Borders::default());
    }

    #[test]
    fn a_theme_can_extend_one_that_extends_another() {
        let ink = parse(bundled("ink").unwrap()).unwrap();
        assert_eq!(ink.borders.page.width, 1.5);
        assert_eq!(ink.layout, Theme::default_dark().layout, "layout comes from dusk, two levels down");
        let mine = parse("extends = \"ink\"\n[colors]\naccent = \"#00f\"\n").unwrap();
        assert_eq!(mine.colors.accent, "#00f");
        assert_eq!(mine.shadows, ink.shadows);
    }

    #[test]
    fn hex() {
        assert_eq!(parse_hex("#fff"), Some([1.0, 1.0, 1.0, 1.0]));
        assert_eq!(parse_hex("#00000080").map(|c| (c[3] * 255.0).round()), Some(128.0));
        assert_eq!(parse_hex("fff"), None);
    }

    #[test]
    fn a_number_out_of_range_is_a_mistake_named_by_its_key() {
        let e = parse("extends = \"dusk\"\n[layout]\nsidebar_width = -50\n").unwrap_err();
        assert_eq!(e.to_string(), "[layout] sidebar_width = -50 is outside 160 to 480");
        assert!(parse("extends = \"dusk\"\n[font]\nsize = 0\n").is_err());
        for (name, _) in BUNDLED {
            assert!(parse(bundled(name).unwrap()).is_ok(), "{name}");
        }
    }
}
