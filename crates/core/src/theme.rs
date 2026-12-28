//! Design tokens: Lointain's one look, Air, in the light (`defaults/themes/air.toml`) and in the
//! dark (`air-dark.toml`), and private browsing's night (`private-night.toml`). Every colour, edge and
//! shadow Lointain draws with is in those three files, and what each is for is said here. The person
//! picks each space's colour, light or dark, and the window's transparency (config.toml); the rest is
//! fixed. A look says `extends = "air"` and gives what is its own.

use serde::Deserialize;

/// The bundled look, as shipped in `defaults/themes`: light, dark, and private browsing's.
pub const BUNDLED: [(&str, &str); 3] = [
    ("air", include_str!("../../../defaults/themes/air.toml")),
    ("air-dark", include_str!("../../../defaults/themes/air-dark.toml")),
    ("private-night", include_str!("../../../defaults/themes/private-night.toml")),
];

/// The first Space's colour, for what has no theme at hand. `the_look_parses` holds it to the palette.
pub const DEFAULT_SPACE_COLOR: &str = "#C8C8C8";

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
    /// The tiles of sites with no icon, whose letter is white.
    pub badges: Vec<String>,
    pub radius: Radius,
    pub layout: Layout,
    pub motion: Motion,
    pub effects: Effects,
    pub font: Font,
    /// Edges: each element's line width and colour.
    pub borders: Borders,
    /// Drop shadows, by how far what casts one stands off what is under it.
    pub shadows: Shadows,
}

/// A line around an element. `color` "" is the theme's `[colors] line`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Line {
    pub width: f32,
    #[serde(default)]
    pub color: String,
}

/// A drop shadow: how far down it falls (`y`), how soft it is (`blur`, 0 = none) and its colour.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Shade {
    pub y: f32,
    pub blur: f32,
    pub color: String,
}

/// A table of a look file whose every key is one kind of value: the struct, and its keys with their
/// values. The words over a name are what it is for, in the docs too.
macro_rules! tokens {
    ($(#[$meta:meta])* $table:ident: $value:ty $(, and $(#[$more:meta])* $other:ident: $kind:ty)?; $($(#[doc = $about:literal])+ $name:ident,)+) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Deserialize, PartialEq)]
        #[serde(deny_unknown_fields)]
        pub struct $table {
            $($(#[$more])* pub $other: $kind,)?
            $($(#[doc = $about])+ pub $name: $value,)+
        }

        impl $table {
            /// Each key with its value, in the order they are written.
            pub fn named(&self) -> Vec<(&'static str, &$value)> {
                vec![$((stringify!($name), &self.$name)),+]
            }

            /// What `name` is for.
            pub fn about(name: &str) -> &'static str {
                match name {
                    $(stringify!($name) => concat!($($about),+).trim(),)+
                    _ => "",
                }
            }
        }
    };
}

tokens! {
    /// `[borders]`: the lines around things.
    Borders: Line;
    /// The hairline around the page card.
    page,
    /// The command bar's and the find bar's edge.
    bar,
    /// Notices and download cards in the sidebar.
    notice,
    /// What floats over a page: menus, popovers, dialogs, previews.
    float,
    /// The selected tab's row.
    active_tab,
}

tokens! {
    /// `[shadows]`: the nearer to what is under it a thing is, the shorter its shadow.
    Shadows: Shade;
    /// The page card.
    page,
    /// The command bar.
    bar,
    /// The selected tab's row.
    active_tab,
    /// Notices and download cards in the sidebar.
    notice,
    /// The part of a control that is on: a segment, a raised row.
    control,
    /// A small label over the window: a tooltip, a link's address, a tag.
    chip,
    /// The tight one right under a floating card, with its wider one.
    near,
    /// A thing held by the mouse, with the tight one.
    lifted,
    /// A menu, a popover, a preview.
    float,
    /// A dialog, and what stands in the middle of the window.
    dialog,
}

tokens! {
    /// `[colors]`: every colour Lointain draws with, by what it is for.
    Colors: String, and
    /// How strongly the active space's colour tints the frame (0 to 1).
    tint: f32;
    /// The window around the page, before the Space tints it.
    frame,
    /// What the frame lies over where the desktop shows through, in a picture of the window.
    frost,
    /// The sheet one of Lointain's own pages is on, before the Space gives its hint of colour.
    page,
    /// The card a website lies on. It never takes the Space's colour.
    sheet,
    /// Dialogs, fields and cards, before the Space gives its hint of colour.
    surface,
    /// What floats: menus, popovers, tooltips.
    card,
    /// What stands off a card, or is held over the window.
    card_high,
    /// The row of a menu that is pointed at.
    card_lit,
    /// Over the page while a dialog is open.
    scrim,
    /// The lighter hairline just inside the edge of a floating card.
    rim,
    /// Words.
    ink,
    /// Quieter words.
    muted,
    /// Times, hosts and counts. Reads on a lit row too.
    quiet,
    /// Hairlines between things.
    line,
    /// The one main action.
    accent,
    /// The line between the rows of a list on a page.
    row_line,
    /// A row that is pointed at.
    row_hover,
    /// A row that is on, and a badge.
    row_lit,
    /// A tab picked with others.
    picked,
    /// Searching the web, in the command bar.
    query,
    /// Running a command.
    command,
    /// Destroying something, in the command bar. Its words there are a deeper red.
    danger,
    /// Red words, on a page, a card or a dialog.
    danger_ink,
    /// Behind red words.
    danger_fill,
    /// The button that destroys something.
    danger_solid,
    /// The same, pointed at.
    danger_solid_hover,
    /// The sign of a thing that failed.
    failed,
    /// The words of a warning.
    warn_ink,
    /// Behind the words of a warning.
    warn_fill,
    /// It worked, or it is safe.
    good_ink,
    /// Behind the sign that says so.
    good_fill,
    /// Private browsing, as a fill or an edge.
    private,
    /// Private browsing, in words and icons.
    private_ink,
    /// An archive or a disk image, in the downloads.
    file_archive,
    /// A PDF.
    file_pdf,
    /// Text and code.
    file_text,
    /// Tables, tracks and other data.
    file_data,
    /// A picture.
    file_image,
    /// The top of the sky behind the welcome's photograph.
    sky,
    /// The foot of that sky.
    sky_low,
    /// Words and signs on a deep colour.
    on_dark,
    /// Words and signs on a pale colour.
    on_light,
    /// White laid thinly on the light frame, for what is raised off it.
    gloss,
    /// The colour the private Space has in place of one that was picked.
    private_space,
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
    let theme: Theme = toml::Value::Table(merged).try_into().map_err(|e: toml::de::Error| ThemeError::Toml(e.message().to_string()))?;
    for (k, v) in theme.colors.named() {
        parse_hex(v).ok_or_else(|| ThemeError::BadColor(k.into(), v.clone()))?;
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
    for (i, v) in theme.badges.iter().enumerate() {
        parse_hex(v).ok_or_else(|| ThemeError::BadColor(format!("badges[{i}]"), v.clone()))?;
    }
    // A slipped digit must not blank the window: a number out of range is a mistake like a bad
    // colour, so the last good theme stays and the notice names the key.
    let ranges: [(&str, f32, f32, f32); 14] = [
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
        ("badges (how many)", theme.badges.len() as f32, 1.0, 64.0),
        ("[layout] sidebar_width + gutter", theme.layout.sidebar_width + theme.layout.gutter, 160.0, 520.0),
    ];
    for (k, v, lo, hi) in ranges {
        if !(lo..=hi).contains(&v) || v.is_nan() {
            return Err(ThemeError::OutOfRange(k.into(), v, lo, hi));
        }
    }
    Ok(theme)
}

/// A bundled theme as a table, its own `extends` chain resolved.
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

/// Private Night over `base`: its layout, type, motion and corners with the night's colours.
pub fn night(base: &Theme) -> Theme {
    static T: std::sync::OnceLock<Theme> = std::sync::OnceLock::new();
    let mut t = T.get_or_init(|| parse(bundled("private-night").unwrap()).expect("bundled private-night parses")).clone();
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
        assert_eq!(t.space_color(DEFAULT_SPACE_HUE), DEFAULT_SPACE_COLOR, "default index 6 is neutral Grey");
        assert_eq!(t.colors.query, "#8FB3E6", "semantic search blue stays intact");
        assert_eq!(space_palette_index("grey"), Some(6));
        assert_eq!(space_palette_index("Gray"), Some(6));
        assert_eq!(space_palette_index("blue"), Some(0));
        assert_eq!(space_palette_index("pink"), Some(1));
        assert_eq!(space_palette_index("unknown"), None);
    }

    /// A colour left out of a dark look would be the light one, which nobody would notice until it is
    /// drawn. Only what is the same everywhere may be.
    #[test]
    fn each_look_gives_every_colour_edge_and_shadow() {
        const SAME: [&str; 4] = ["on_dark", "on_light", "gloss", "private_space"];
        let light = Theme::default_theme();
        for name in ["air-dark", "private-night"] {
            let own = bundled(name).unwrap().parse::<toml::Table>().unwrap();
            for (key, _) in light.colors.named() {
                assert_eq!(own["colors"].get(key).is_some(), !SAME.contains(&key), "{name}: [colors] {key}");
            }
            for (key, _) in light.shadows.named() {
                assert!(own["shadows"].get(key).is_some(), "{name}: [shadows] {key}");
            }
            for key in ["bar", "float"] {
                assert!(own["borders"].get(key).is_some(), "{name}: [borders] {key}");
            }
        }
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
        assert!(matches!(parse("extends = \"air\"\n[colors]\nimk = \"#000\"").unwrap_err(), ThemeError::Toml(_)), "a name that is not one");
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
