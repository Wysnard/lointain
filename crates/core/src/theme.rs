//! Lointain's one look, Air, in the light, in the dark, and in private browsing's night. The file
//! (`defaults/themes/air.toml`) holds what it is made from, and its sizes and motion; every colour, edge
//! and shadow is worked out from that by `derive`. The person picks each space's colour, light or dark,
//! and the window's transparency (config.toml). `CSS` is the same for what is not drawn by Rune.

use serde::Deserialize;

use crate::derive::{self, Borders, Colors, Inputs, Mode, Palette, Rgba, Scheme, Shadows};

const AIR: &str = include_str!("../../../defaults/themes/air.toml");

/// The looks as custom properties, for the website and the docs' HTML: `:root` in the light,
/// `.theme-dark` and `.theme-night`. Written by [`css`]; `theme_css_is_current` fails when it is old.
pub const CSS: &str = include_str!("../../../defaults/themes/theme.css");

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

/// The file as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    name: String,
    spaces: Vec<String>,
    inputs: Inputs,
    radius: Radius,
    layout: Layout,
    motion: Motion,
    effects: Effects,
    font: Font,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub name: String,
    pub mode: Mode,
    /// One colour per space, in order; spaces past the end wrap around.
    pub spaces: Vec<String>,
    pub inputs: Inputs,
    pub radius: Radius,
    pub layout: Layout,
    pub motion: Motion,
    pub effects: Effects,
    pub font: Font,
    /// What a grey Space is drawn with, for what has no Space: a page of the web, the window's own edge.
    /// `Look` asks [`Theme::palette`] for a Space's.
    pub colors: Colors,
    pub borders: Borders,
    pub shadows: Shadows,
    /// Colours put in place of the ones worked out, by name: a test's, to see what a bad one does.
    own: Vec<(String, Rgba)>,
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
    /// The six sizes of text, in points, by what it is for. Read them through [`Theme::enlarged`]'s
    /// scale (`Look::font`).
    pub note: f32,
    pub detail: f32,
    pub body: f32,
    pub title: f32,
    pub field: f32,
    pub heading: f32,
    /// How much larger the person asked text to be: Settings > Look > Text size. 1 at Default.
    #[serde(skip, default = "one")]
    pub scale: f32,
}

fn one() -> f32 {
    1.0
}

#[derive(Debug, PartialEq)]
pub enum ThemeError {
    Toml(String),
    BadColor(String, String),
    /// A number outside what the window can be drawn with: key, value, lowest, highest.
    OutOfRange(String, f32, f32, f32),
}

impl std::fmt::Display for ThemeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ThemeError::Toml(e) => write!(f, "theme file: {e}"),
            ThemeError::BadColor(k, v) => write!(f, "colour {k} = \"{v}\" is not #rgb, #rgba, #rrggbb or #rrggbbaa"),
            ThemeError::OutOfRange(k, v, lo, hi) => write!(f, "{k} = {v} is outside {lo} to {hi}"),
        }
    }
}

/// Reads a look file, for the light, the dark or private browsing's night.
pub fn parse(src: &str, mode: Mode) -> Result<Theme, ThemeError> {
    let f: File = toml::from_str(src).map_err(|e| ThemeError::Toml(e.message().to_string()))?;
    let i = &f.inputs;
    let seeds = [("private", &i.private), ("night_private", &i.night_private), ("dawn", &i.dawn), ("dusk", &i.dusk)];
    for (k, v) in seeds.into_iter().map(|(k, v)| (k.to_string(), v)).chain(f.spaces.iter().enumerate().map(|(n, v)| (format!("spaces[{n}]"), v))) {
        parse_hex(v).ok_or_else(|| ThemeError::BadColor(k, v.clone()))?;
    }
    let mut ranges = vec![
        ("[layout] sidebar_width".to_string(), f.layout.sidebar_width, 160.0, 480.0),
        ("[layout] gutter".into(), f.layout.gutter, 0.0, 40.0),
        ("[layout] row_height".into(), f.layout.row_height, 24.0, 64.0),
        ("[layout] bar_width".into(), f.layout.bar_width, 400.0, 1200.0),
        ("[radius] page".into(), f.radius.page, 0.0, 40.0),
        ("[radius] control".into(), f.radius.control, 0.0, 24.0),
        ("[radius] bar".into(), f.radius.bar, 0.0, 40.0),
        ("[font] note".into(), f.font.note, 11.0, 20.0),
        ("[font] detail".into(), f.font.detail, 11.0, 24.0),
        ("[font] body".into(), f.font.body, 11.0, 24.0),
        ("[font] title".into(), f.font.title, 11.0, 32.0),
        ("[font] field".into(), f.font.field, 11.0, 32.0),
        ("[font] heading".into(), f.font.heading, 11.0, 40.0),
        ("[motion] bar".into(), f.motion.bar, 0.0, 2.0),
        ("[motion] sidebar".into(), f.motion.sidebar, 0.0, 2.0),
        ("spaces (how many)".into(), f.spaces.len() as f32, 1.0, 64.0),
        ("[layout] sidebar_width + gutter".into(), f.layout.sidebar_width + f.layout.gutter, 160.0, 520.0),
    ];
    for (name, s) in [("light", &i.light), ("dark", &i.dark), ("night", &i.night)] {
        let Scheme { page, frame, wash, most, tint, hue, ink, read, overlay, shadow, edge } = *s;
        for (k, v, lo, hi) in [
            ("page", page, 0.0, 1.0), ("frame", frame, 0.0, 1.0), ("wash", wash, 0.0, 1.0), ("most", most, 0.0, 0.4), ("tint", tint, 0.0, 1.0), ("hue", hue, 0.0, 0.4),
            ("ink", ink, 7.0, 21.0), ("read", read, 1.0, 3.0), ("overlay", overlay, 0.0, 1.0), ("shadow", shadow, 0.0, 6.0), ("edge", edge, 0.0, 1.0),
        ] {
            ranges.push((format!("[inputs.{name}] {k}"), v, lo, hi));
        }
    }
    for (k, v) in [
        ("red", i.hues.red),
        ("amber", i.hues.amber),
        ("green", i.hues.green),
        ("blue", i.hues.blue),
        ("lilac", i.hues.lilac),
        ("rose", i.hues.rose),
    ] {
        ranges.push((format!("[inputs.hues] {k}"), v, -360.0, 360.0));
    }
    for (k, v, lo, hi) in ranges {
        if !v.is_finite() || !(lo..=hi).contains(&v) {
            return Err(ThemeError::OutOfRange(k, v, lo, hi));
        }
    }
    let (name, spaces) = match mode {
        Mode::Night => ("Private".to_string(), vec![f.inputs.night_private.clone()]),
        _ => (f.name, f.spaces),
    };
    let grey = if mode == Mode::Night { &f.inputs.night_private } else { DEFAULT_SPACE_COLOR };
    let Palette { colors, borders, shadows, .. } = derive::derive(&f.inputs, mode, derive::read(grey));
    Ok(Theme { name, mode, spaces, inputs: f.inputs, radius: f.radius, layout: f.layout, motion: f.motion, effects: f.effects, font: f.font, colors, borders, shadows, own: vec![] })
}

/// [`CSS`], from the look: `danger_ink` is `--danger-ink`, a float's shadow is `--shadow-float`, its line
/// `--border-float`, and a page's corner `--radius-page`. They are a grey Space's: a page of the web has
/// no Space.
pub fn css() -> String {
    let air = Theme::default_theme();
    let dark = Theme::dark_theme();
    let low = |c: Rgba| derive::hex(c).to_ascii_lowercase();
    let mut out = String::from("/* Written from defaults/themes/air.toml by `css` in crates/core/src/theme.rs. Change that, then:\n   LOINTAIN_WRITE_CSS=1 cargo test -p lointain-core theme_css */\n");
    for (selector, scheme, t) in [(":root", "light", &air), (".theme-dark", "dark", &dark), (".theme-night", "dark", &night(&air))] {
        out += &format!("{selector} {{\n  color-scheme: {scheme};\n");
        for (name, c) in t.colors.named() {
            out += &format!("  --{}: {};\n", name.replace('_', "-"), low(*c));
        }
        for (name, line) in t.borders.named() {
            out += &format!("  --border-{}: {}px solid {};\n", name.replace('_', "-"), line.width, low(line.color));
        }
        for (name, s) in t.shadows.named() {
            out += &format!("  --shadow-{}: 0 {}px {}px {};\n", name.replace('_', "-"), s.y, s.blur, low(s.color));
        }
        if selector == ":root" {
            // The website's one sky goes from dawn to dusk on a light page.
            out += &format!("  --dusk: {};\n  --dusk-haze: {};\n", low(dark.colors.horizon), low(dark.colors.haze));
            for (name, r) in [("page", t.radius.page), ("control", t.radius.control), ("bar", t.radius.bar)] {
                out += &format!("  --radius-{name}: {r}px;\n");
            }
        }
        out += "}\n";
    }
    out
}

impl Theme {
    pub fn dark(&self) -> bool {
        self.mode != Mode::Light
    }
    pub fn space_color(&self, hue: usize) -> &str {
        &self.spaces[hue % self.spaces.len().max(1)]
    }
    /// Lointain's look: Air.
    pub fn default_theme() -> Theme {
        parse(AIR, Mode::Light).expect("air.toml parses")
    }
    /// The same look in the dark.
    pub fn dark_theme() -> Theme {
        parse(AIR, Mode::Dark).expect("air.toml parses")
    }
    /// This look with text `scale` times as large, and the sidebar's rows as much taller.
    pub fn enlarged(mut self, scale: f32) -> Theme {
        self.layout.row_height = grown(self.layout.row_height / self.font.scale, scale);
        self.font.scale = scale;
        self
    }

    /// The height of what holds text, `at_default` at the Default text size.
    pub fn tall(&self, at_default: f32) -> f32 {
        grown(at_default, self.font.scale)
    }

    /// Private Night ([`night`]): a dark look that keeps its own violet, whatever the Space.
    pub fn is_private_night(&self) -> bool {
        self.mode == Mode::Night
    }

    /// The inputs of this mode.
    pub fn scheme(&self) -> &Scheme {
        match self.mode {
            Mode::Light => &self.inputs.light,
            Mode::Dark => &self.inputs.dark,
            Mode::Night => &self.inputs.night,
        }
    }

    /// Everything a Space of this colour is drawn with.
    pub fn palette(&self, space: Rgba) -> Palette {
        let mut p = derive::derive(&self.inputs, self.mode, space);
        for (name, c) in &self.own {
            *p.colors.get_mut(name).expect("a colour's name") = *c;
        }
        p
    }

    /// Puts a colour in place of the one worked out, to see what a bad one does. For tests: nothing the
    /// browser draws is set by hand.
    pub fn with_own(mut self, name: &str, hex: &str) -> Theme {
        self.own.push((name.into(), derive::read(hex)));
        self
    }
}

/// The private Space's own colour: no palette place, no pick and no theme changes it.
pub const PRIVATE_COLOUR: &str = "#B8A6FF";
/// Private Night over `base`: its layout, type, motion and corners with the night's colours.
pub fn night(base: &Theme) -> Theme {
    static T: std::sync::OnceLock<Theme> = std::sync::OnceLock::new();
    let mut t = T.get_or_init(|| parse(AIR, Mode::Night).expect("air.toml parses")).clone();
    // The person's layout, type and motion stay: only the colours go dark.
    t.layout = base.layout.clone();
    t.font = base.font.clone();
    t.motion = base.motion.clone();
    t.radius = base.radius.clone();
    t
}

/// `h` at a text size, on a whole point so that lines stay sharp.
fn grown(h: f32, scale: f32) -> f32 {
    if scale == 1.0 { h } else { (h * scale).round() }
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
    use crate::derive::{hex, luminance, read};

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
        assert_eq!(space_palette_index("grey"), Some(6));
        assert_eq!(space_palette_index("Gray"), Some(6));
        assert_eq!(space_palette_index("blue"), Some(0));
        assert_eq!(space_palette_index("pink"), Some(1));
        assert_eq!(space_palette_index("unknown"), None);
    }

    #[test]
    fn theme_css_is_current() {
        if std::env::var_os("LOINTAIN_WRITE_CSS").is_some() {
            std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/../../defaults/themes/theme.css"), css()).unwrap();
        } else {
            assert_eq!(CSS, css(), "run: LOINTAIN_WRITE_CSS=1 cargo test -p lointain-core theme_css");
        }
    }

    fn contrast(a: Rgba, b: Rgba) -> f32 {
        let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
        (a / b).max(b / a)
    }

    /// The point of deriving them: change an input, and both the light and the dark follow, and still read.
    #[test]
    fn every_look_follows_its_inputs() {
        for (what, from, to) in [("a paler dark page", "page = 0.235", "page = 0.27"), ("a darker light frame", "frame = 0.976", "frame = 0.94"), ("another red", "red = 29.0", "red = 15.0")] {
            let src = AIR.replacen(from, to, 1);
            assert_ne!(src, AIR, "{what}: air.toml has no {from}");
            for mode in [Mode::Light, Mode::Dark, Mode::Night] {
                let t = parse(&src, mode).unwrap();
                for space in &t.spaces {
                    let c = t.palette(read(space)).colors;
                    for (name, sign) in [("ink", c.foreground), ("muted", c.muted_foreground), ("quiet", c.quiet), ("danger_ink", c.danger_ink), ("good_ink", c.good_ink), ("warn_ink", c.warn_ink)] {
                        for (on, ground) in [("page", c.background), ("card", c.card), ("popover", c.popover)] {
                            assert!(contrast(sign, ground) >= 4.5, "{what}, {mode:?}, {space}: {name} on the {on} is {:.2}", contrast(sign, ground));
                        }
                    }
                }
            }
        }
        let red = |src: &str, mode| parse(src, mode).unwrap().colors.danger_ink;
        for mode in [Mode::Light, Mode::Dark, Mode::Night] {
            assert_ne!(red(AIR, mode), red(&AIR.replacen("red = 29.0", "red = 15.0", 1), mode), "{mode:?}: one red for every look");
        }
    }

    /// What the owner knows the looks by.
    #[test]
    fn the_looks_are_the_ones_we_know() {
        let near = |c: Rgba, want: &str| {
            let (a, b) = (derive::srgb(c), parse_hex(want).unwrap());
            assert!((0..4).all(|i| (a[i] - b[i]).abs() < 0.035), "{} is not {want}", hex(c));
        };
        let (light, dark) = (Theme::default_theme(), Theme::dark_theme());
        assert_eq!([light.colors.sheet, light.colors.card, light.colors.popover].map(hex), ["#FFFFFF"; 3]);
        near(light.colors.background, "#F9F9F9");
        near(light.colors.foreground, "#171717");
        near(light.colors.muted_foreground, "#525257");
        near(light.colors.danger_ink, "#A6372A");
        near(dark.colors.background, "#1E1E1E");
        near(dark.colors.card, "#2B2B2B");
        near(dark.colors.foreground, "#EDEDEF");
        let night = night(&light);
        near(night.colors.background, "#08060F");
        near(night.colors.card, "#1A1628");
        near(night.colors.foreground, "#ECE8F6");
        near(night.colors.primary, "#B8A6FF");
    }

    /// A rule for a colour nothing draws would be changed one day with no effect, and nobody would know.
    #[test]
    fn every_colour_is_drawn() {
        fn read(dir: &std::path::Path, out: &mut String) {
            for path in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
                if path.is_dir() {
                    read(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs" || e == "css" || e == "html") && !path.ends_with("ui/src/look.rs") {
                    *out += &std::fs::read_to_string(&path).unwrap();
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut drawn = String::new();
        for dir in ["crates/ui/src", "crates/app/src", "site"] {
            read(&root.join(dir), &mut drawn);
        }
        let word = |after: &str| !after.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '-');
        let used = |what: &str| drawn.match_indices(what).any(|(i, w)| word(&drawn[i + w.len()..]));
        for (name, _) in Theme::default_theme().colors.named() {
            // The shadows' own colour, the calm blue and the bar's three modes are read under other names.
            let by = match name {
                "shade" => ".shadow_float".to_string(),
                "calm" => ".ring".to_string(),
                "query" | "command" | "danger" => format!(".{name}_tone()"),
                _ => format!(".{name}"),
            };
            assert!(used(&by) || used(&format!("var(--{}", name.replace('_', "-"))), "nothing draws {name}: take its rule out, or use it");
        }
    }

    #[test]
    fn errors_name_the_problem() {
        let with = |from: &str, to: &str| {
            let src = AIR.replacen(from, to, 1);
            assert_ne!(src, AIR, "air.toml has no {from}");
            parse(&src, Mode::Dark).unwrap_err().to_string()
        };
        assert_eq!(with("dawn = \"#F7DDC7\"", "dawn = \"peach\""), "colour dawn = \"peach\" is not #rgb, #rgba, #rrggbb or #rrggbbaa");
        assert_eq!(with("page = 0.235", "page = 23.5"), "[inputs.dark] page = 23.5 is outside 0 to 1");
        assert_eq!(with("sidebar_width = 252.0", "sidebar_width = -50.0"), "[layout] sidebar_width = -50 is outside 160 to 480");
        assert!(with("red = 29.0", "").contains("missing field `red`"));
        assert!(with("red = 29.0", "red = 29.0\nred_dark = 27.0").contains("unknown field `red_dark`"), "nothing is said that nothing reads");
        // NaN and Inf are refused everywhere (including hues).
        assert!(with("red = 29.0", "red = nan").contains("[inputs.hues] red"));
        assert!(with("red = 29.0", "red = inf").contains("[inputs.hues] red"));
        assert!(with("page = 0.235", "page = nan").contains("[inputs.dark] page"));
        assert!(with("sidebar_width = 252.0", "sidebar_width = inf").contains("[layout] sidebar_width"));
    }

    #[test]
    fn hexes() {
        assert_eq!(parse_hex("#fff"), Some([1.0, 1.0, 1.0, 1.0]));
        assert_eq!(parse_hex("#00000080").map(|c| (c[3] * 255.0).round()), Some(128.0));
        assert_eq!(parse_hex("fff"), None);
        for there in ["#8FB3E6", "#12101A", "#FF000080"] {
            assert_eq!(hex(read(there)), there);
        }
    }
}
