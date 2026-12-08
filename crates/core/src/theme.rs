//! Design tokens. A theme is a TOML file; a user theme names a bundled base with
//! `extends = "dusk"` and overrides only what it changes.

use serde::Deserialize;

/// The bundled themes, as shipped in `defaults/themes`.
pub const BUNDLED: [(&str, &str); 4] = [
    ("dusk", include_str!("../../../defaults/themes/dusk.toml")),
    ("paper", include_str!("../../../defaults/themes/paper.toml")),
    ("moss", include_str!("../../../defaults/themes/moss.toml")),
    ("ember", include_str!("../../../defaults/themes/ember.toml")),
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
            ThemeError::BadColor(k, v) => write!(f, "colour {k} = \"{v}\" is not #rgb, #rrggbb or #rrggbbaa"),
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
        Some(b) => bundled(b).ok_or_else(|| ThemeError::UnknownBase(b.clone()))?.parse::<toml::Table>().map_err(|e| ThemeError::Toml(e.to_string()))?,
        None => toml::Table::new(),
    };
    merge(&mut merged, user);
    let theme: Theme = toml::Value::Table(merged).try_into().map_err(|e: toml::de::Error| ThemeError::Toml(e.message().to_string()))?;
    for (k, v) in theme.colors.named() {
        parse_hex(v).ok_or_else(|| ThemeError::BadColor(k.into(), v.into()))?;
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

/// `#rgb`, `#rrggbb` or `#rrggbbaa` to sRGB channels in 0..=1.
pub fn parse_hex(s: &str) -> Option<[f32; 4]> {
    let h = s.strip_prefix('#')?;
    let n = |i: usize, len: usize| u8::from_str_radix(h.get(i..i + len)?, 16).ok();
    let (r, g, b, a) = match h.len() {
        3 => (n(0, 1)? * 17, n(1, 1)? * 17, n(2, 1)? * 17, 255),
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
