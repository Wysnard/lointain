//! Lointain's design tokens as Rune colours and text styles, shared by the browser
//! (`crates/app`) and the site (`site/`). Wasm-safe: no engine, no Chromium, no native-only
//! dependency, and Rune without its default features.

#![forbid(unsafe_code)]

pub mod agent_pill;
pub mod bar;
pub mod behaviour;
pub mod button;
pub mod card;
pub mod code;
pub mod color_picker;
pub mod dialog;
pub mod dropdown;
pub mod field;
pub mod folder_row;
pub mod horizon;
pub mod horizontal_list;
pub mod icons;
pub mod inputs;
pub mod labels;
mod look;
pub mod menu;
pub mod notice;
pub mod pin_tile;
pub mod popover;
pub mod result_row;
pub mod sidebar;
pub mod space_dot;
pub mod tab_row;
pub mod window_buttons;
pub mod wizard;

pub use look::{Look, ModeTone, Text, paint};

use rune::Color;

/// A checked theme colour (`#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`) as a Rune colour.
pub fn color(hex: &str) -> Color {
    debug_assert!(lointain_core::theme::parse_hex(hex).is_some(), "theme colours are checked when the theme loads");
    // Rune reads #rgb, #rrggbb and #rrggbbaa; a theme may also write #rgba.
    let long;
    let hex = match hex.strip_prefix('#') {
        Some(h) if h.len() == 4 => {
            long = format!("#{}", h.chars().flat_map(|c| [c, c]).collect::<String>());
            long.as_str()
        }
        _ => hex,
    };
    rune::color::hex(hex).unwrap_or(Color { r: 1.0, g: 0.0, b: 1.0, a: 1.0 })
}

/// Mixes in Oklab, so a tint keeps its hue instead of going muddy.
pub fn mix_oklab(a: Color, b: Color, t: f32) -> Color {
    let (x, y) = (a.to_oklab(), b.to_oklab());
    Color::from_oklab(std::array::from_fn(|i| x[i] + (y[i] - x[i]) * t))
}

/// Draws a theme border or shadow on an element (nothing for a zero width or no shadow).
pub trait Edges: Sized {
    fn edge(self, e: (f32, Color)) -> Self;
    fn shade(self, s: Option<(f32, f32, Color)>) -> Self;
}

impl Edges for rune::El {
    fn edge(self, (w, c): (f32, Color)) -> Self {
        if w > 0.0 { self.border(w, c) } else { self }
    }
    fn shade(self, s: Option<(f32, f32, Color)>) -> Self {
        match s {
            Some((y, blur, c)) => self.shadow(y, blur, c),
            None => self,
        }
    }
}

/// Colour arithmetic for checking WCAG contrast (the palette tests in Air and Private Night).
pub mod wcag {
    use rune::Color;

    /// WCAG 2 contrast ratio between two colours (`1.0..=21.0`), in either order; alpha is ignored,
    /// so [`blend`] a translucent colour over its background first.
    pub fn wcag_contrast(a: Color, b: Color) -> f32 {
        a.contrast(b)
    }

    /// `fg` drawn over an opaque `bg` at `fg`'s alpha: the opaque colour a reader sees.
    pub fn blend(fg: Color, bg: Color) -> Color {
        Color {
            r: fg.r * fg.a + bg.r * (1.0 - fg.a),
            g: fg.g * fg.a + bg.g * (1.0 - fg.a),
            b: fg.b * fg.a + bg.b * (1.0 - fg.a),
            a: 1.0,
        }
    }
}

#[cfg(test)]
mod headless_guard {
    use std::path::{Path, PathBuf};

    /// Interactive roles that must come from `rune-headless` primitives rather than raw `.role(...)`
    /// calls in `crates/ui/src/`.
    const HEADLESS_ROLES: &[&str] = &["button", "checkbox", "switch", "dialog", "radiogroup", "slider", "textbox"];

    /// Explicit allowlist of `(relative_path, role, expected_count, reason)` for controls where a
    /// `rune-headless` primitive does not yet fit (with the upstream `anomalyco/rune` issue).
    const ALLOW_RAW_ROLE: &[(&str, &str, usize, &str)] = &[];

    fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect_rs(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    /// Strips `#[cfg(test)]` tail and `//` line comments so only production code is scanned.
    fn production_code(src: &str) -> String {
        let mut out = String::with_capacity(src.len());
        for line in src.lines() {
            if line.trim_start().starts_with("#[cfg(test)]") {
                break;
            }
            let code = line.split("//").next().unwrap_or("");
            out.push_str(code);
            out.push('\n');
        }
        out
    }

    fn find_focusable_false_refocus(src: &str) -> Vec<String> {
        let prod = production_code(src);
        let mut hits = Vec::new();
        for stmt in prod.split(';') {
            if stmt.contains(".focusable(false)") && stmt.contains(".on_press") && stmt.contains("tx.focus(") {
                hits.push(stmt.split_whitespace().collect::<Vec<_>>().join(" "));
            }
        }
        hits
    }

    fn count_raw_roles(src: &str) -> Vec<(&'static str, usize)> {
        let prod = production_code(src);
        HEADLESS_ROLES
            .iter()
            .filter_map(|&role| {
                let needle = format!(".role(\"{role}\")");
                let count = prod.matches(&needle).count();
                (count > 0).then_some((role, count))
            })
            .collect()
    }

    #[test]
    fn ui_controls_use_rune_headless_and_avoid_focus_refocus_footgun() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_rs(&root, &mut files);
        files.sort();
        assert!(files.len() > 20, "expected crates/ui/src files, got {}", files.len());

        let mut focus_violations = Vec::new();
        let mut role_violations = Vec::new();
        let mut seen_allow: Vec<(&str, &str, usize)> = Vec::new();

        for path in files {
            let rel = path.strip_prefix(&root).unwrap().to_str().unwrap().replace('\\', "/");
            let src = std::fs::read_to_string(&path).unwrap();

            for stmt in find_focusable_false_refocus(&src) {
                focus_violations.push(format!("{rel}: `.focusable(false)` with `.on_press(...tx.focus(...))` blurs on pointer_down before refocusing on pointer_up: {stmt}"));
            }

            for (role, count) in count_raw_roles(&src) {
                match ALLOW_RAW_ROLE.iter().find(|&&(f, r, _, _)| f == rel && r == role) {
                    Some(&(f, r, expected, _)) => {
                        seen_allow.push((f, r, count));
                        if count != expected {
                            role_violations.push(format!(
                                "{rel}: raw `.role(\"{role}\")` count is {count}, allowlist expects {expected} (update ALLOW_RAW_ROLE or migrate to rune-headless)"
                            ));
                        }
                    }
                    None => role_violations.push(format!(
                        "{rel}: raw `.role(\"{role}\")` ({count}x) — use a `rune_headless` primitive, or file an upstream issue and add an entry to ALLOW_RAW_ROLE"
                    )),
                }
            }
        }

        for &(f, r, _, _) in ALLOW_RAW_ROLE {
            if !seen_allow.iter().any(|&(sf, sr, _)| sf == f && sr == r) {
                role_violations.push(format!("{f}: stale ALLOW_RAW_ROLE entry for `.role(\"{r}\")` — remove it"));
            }
        }

        assert!(focus_violations.is_empty(), "focusable(false) + on_press(tx.focus) footguns found:\n  {}", focus_violations.join("\n  "));
        assert!(role_violations.is_empty(), "raw interactive roles found in crates/ui/src:\n  {}", role_violations.join("\n  "));
    }

    #[test]
    fn guard_catches_footguns_and_raw_roles() {
        let bad_focus = "let b = row().focusable(false).on_press(|_: &mut S, tx: &mut Tx| tx.focus(\"k\", false));";
        assert_eq!(find_focusable_false_refocus(bad_focus).len(), 1);
        let ok_focus = "let b = TextField::textbox_container(row());";
        assert!(find_focusable_false_refocus(ok_focus).is_empty());
        let bad_roles = "let a = el().role(\"button\"); let b = el().role(\"textbox\"); // .role(\"switch\")";
        assert_eq!(count_raw_roles(bad_roles), vec![("button", 1), ("textbox", 1)]);
    }
}

#[cfg(test)]
mod colour_guard {
    use std::path::{Path, PathBuf};

    /// Colours that are not the look's to choose: `(file, how many lines, why)`. Anything else belongs
    /// in `crates/core/src/derive.rs`, as a rule with a name.
    const ALLOW: &[(&str, usize, &str)] = &[
        ("ui/src/lib.rs", 1, "the magenta of a colour that could not be read"),
        ("ui/src/look.rs", 2, "a derived colour as Rune's, and pure black for a mid grey on which neither ink reads"),
        ("ui/src/window_buttons.rs", 3, "macOS's own window buttons"),
        ("ui/src/color_picker.rs", 1, "an example of what to type"),
        ("app/src/link_preview.rs", 4, "a made-up website, in the scenes"),
        ("app/src/stories.rs", 3, "made-up Spaces, in the stories"),
    ];

    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    /// Text at a size of its own, which the person's Text size leaves alone: `(file, how many lines,
    /// why)`. Everything else takes a [`crate::Text`], which `Look::font` asks for.
    const FIXED: &[(&str, usize, &str)] = &[
        ("ui/src/look.rs", 3, "`Look::font` and `Look::fixed` themselves"),
        ("ui/src/horizon.rs", 1, "the wordmark, and the serif titles, as large as their picture asks"),
        ("ui/src/wizard.rs", 1, "a step's great title, as large as the window allows"),
        ("ui/src/code.rs", 1, "code on the docs' pages: the browser shows none"),
        ("ui/src/color_picker.rs", 1, "the # that is the sign of a swatch"),
        ("ui/src/folder_row.rs", 1, "the letter that stands for a page's icon"),
        ("ui/src/tab_row.rs", 1, "the ! that stands for a page's icon"),
        ("app/src/downloads.rs", 1, "the kind of a file, in its icon"),
        ("app/src/downloads_drawer.rs", 1, "the kind of a file, in its icon"),
        ("app/src/ext_manager.rs", 1, "the letter that stands for an extension's icon"),
        ("app/src/extensions.rs", 1, "the letter that stands for an extension's icon"),
        ("app/src/history/view.rs", 1, "the letter that stands for a site's icon"),
        ("app/src/hover_preview.rs", 2, "the ! that stands for a page's icon"),
        ("app/src/link_preview.rs", 4, "a made-up website, in the scenes"),
        ("app/src/private.rs", 1, "the great title of the private page"),
        ("app/src/start.rs", 1, "the Space's name, the great title of an empty Space"),
        ("app/src/switcher.rs", 1, "a small picture of a page"),
        ("app/src/welcome/view.rs", 1, "a small picture of the browser"),
    ];

    /// Whether `line` gives text a size that is no role.
    fn sizes_its_own_text(line: &str) -> bool {
        ["fixed(", "TextStyle::new(", "TextStyle { size"].iter().any(|c| line.contains(c)) || line.contains("size:") && line.contains("..") && line.contains(".font(")
    }

    #[test]
    fn views_size_no_text_of_their_own() {
        assert!(sizes_its_own_text("text(a).font(l.fixed(12.0, 400.0))") && sizes_its_own_text("TextStyle::new(11.0, 450.0)") && !sizes_its_own_text("l.font(Text::Note, 450.0)"));
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut files = Vec::new();
        for dir in ["ui/src", "app/src"] {
            sources(&crates.join(dir), &mut files);
        }
        let mut wrong = Vec::new();
        for path in files {
            let name = path.strip_prefix(crates).unwrap().to_str().unwrap().to_string();
            if name == "ui/src/lib.rs" {
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            let found = lines_that(&src, sizes_its_own_text);
            let allowed = FIXED.iter().find(|(f, ..)| *f == name).map_or(0, |(_, n, _)| *n);
            if found.len() != allowed {
                let lines: Vec<_> = found.iter().map(|(n, l)| format!("  {n}: {l}")).collect();
                wrong.push(format!("crates/{name}: {} lines size their own text, FIXED says {allowed}\n{}", found.len(), lines.join("\n")));
            }
        }
        assert!(wrong.is_empty(), "say what the text is for, `l.font(Text::Body, ..)`, so that it follows the person's Text size:\n{}", wrong.join("\n"));
    }

    /// Whether `line` writes a colour out: a hex string, plain white or black, or red, green and blue.
    fn names_a_colour(line: &str) -> bool {
        let hex = line.split("\"#").skip(1).any(|rest| {
            let digits = rest.chars().take_while(char::is_ascii_hexdigit).count();
            [3, 4, 6, 8].contains(&digits) && rest[digits..].starts_with('"')
        });
        hex || ["Color::WHITE", "Color::BLACK", "Color { r", "Color::rgb", "Color::hex(", "color::hex("].iter().any(|c| line.contains(c))
    }

    /// The lines of `src` that name a colour.
    fn colours(src: &str) -> Vec<(usize, &str)> {
        lines_that(src, names_a_colour)
    }

    /// The lines of `src` that `are`, its comments and its tests left out.
    fn lines_that(src: &str, are: fn(&str) -> bool) -> Vec<(usize, &str)> {
        let lines: Vec<&str> = src.lines().collect();
        let end = lines.windows(2).position(|w| w[0].starts_with("#[cfg(") && w[0].contains("test") && w[1].starts_with("mod ") && w[1].ends_with('{')).unwrap_or(lines.len());
        lines[..end].iter().enumerate().filter(|(_, l)| !l.trim_start().starts_with("//") && are(l)).map(|(i, l)| (i + 1, l.trim())).collect()
    }

    /// The website, the docs' HTML and the board take the theme's custom properties (`theme::CSS`).
    #[test]
    fn pages_of_the_web_name_no_colour_of_their_own() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for file in ["site/horizon/style.css", "site/index.html", "site/tour.html", "crates/docs/index.html", "design/board.html"] {
            let src = std::fs::read_to_string(root.join(file)).unwrap();
            for (i, line) in src.lines().enumerate() {
                // The board tells its nine paths apart by a colour each, and a mask's black is no colour.
                if file == "design/board.html" && (line.starts_with(".p") && line.contains("{ --c: light-dark(") || line.contains("mask-image:")) {
                    continue;
                }
                let hex = line.split('#').skip(1).any(|rest| {
                    let digits = rest.chars().take_while(char::is_ascii_hexdigit).count();
                    [3, 4, 6, 8].contains(&digits) && rest[digits..].starts_with([';', ' ', ',', ')', '}'])
                });
                let named = ["rgb(", "rgba(", "hsl(", ": white", ": black"].iter().any(|c| line.contains(c));
                assert!(!hex && !named, "{file}:{}: take it from the theme, var(--…): {}", i + 1, line.trim());
            }
        }
    }

    /// Files that mix a colour by hand, how many lines do, and why the look has no role for it.
    const MIXES: &[(&str, usize, &str)] = &[
        ("crates/ui/src/lib.rs", 2, "`mix_oklab` itself"),
        ("crates/ui/src/inputs.rs", 2, "the Space's colour, deep enough for words and for the switch's white knob"),
        ("crates/ui/src/button.rs", 1, "the main button, pointed at"),
        ("crates/ui/src/code.rs", 1, "code's colours, pulled to the ink"),
        ("crates/ui/src/menu.rs", 5, "a menu in the window's own glass, and words that read on it"),
        ("crates/ui/src/notice.rs", 4, "a notice in the Space's colour, over any page, as clear as the window"),
        ("crates/ui/src/agent_pill.rs", 1, "the light that passes over the pill"),
        ("crates/ui/src/tab_row.rs", 1, "a fill nobody sees, which puts half a row on whole pixels"),
        ("crates/ui/src/window_buttons.rs", 1, "macOS's own window buttons"),
        ("crates/app/src/answer.rs", 1, "a glass card made solid"),
        ("crates/app/src/bar.rs", 1, "a lighter scrim, while the bar shows a colour on the window"),
        ("crates/app/src/settings/view.rs", 6, "the small window that shows the transparency"),
        ("crates/app/src/sidebar_peek.rs", 3, "the sidebar's glass, over a page"),
        ("crates/app/src/space_swipe.rs", 1, "one Space's colour on its way to the next"),
        ("crates/app/src/start.rs", 1, "the Space's colour over the landscape"),
        ("crates/app/src/welcome/mod.rs", 2, "the Space's colour over the landscape"),
        ("crates/app/src/welcome/view.rs", 4, "the welcome's landscape and its haze"),
        ("crates/docs/src/foundations.rs", 1, "a drawn hill"),
        ("crates/docs/src/live_wizard.rs", 2, "a drawn landscape"),
        ("site/src/hero.rs", 9, "drawn icons"),
        ("site/src/lib.rs", 1, "the window's glass"),
        ("site/src/sections.rs", 5, "a drawn desktop, and the glass over it"),
    ];

    /// Whether `line` makes a colour of its own from the look's: thinner, or mixed with another.
    fn mixes_a_colour(line: &str) -> bool {
        [".alpha(", "mix_oklab(", "from_oklab("].iter().any(|c| line.contains(c)) && !line.trim_start().starts_with("use ")
    }

    /// A view takes the role (`l.muted`, `l.accent`, `l.border`) or, for somebody's own colour, `l.tint` and
    /// its kin. One that thins the ink itself makes one more grey, nearly like the others.
    #[test]
    fn views_mix_no_colour_of_their_own() {
        assert!(mixes_a_colour("b.fill(l.foreground.alpha(0.05))") && !mixes_a_colour("b.fill(l.muted)"));
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut files = Vec::new();
        for dir in ["crates/ui/src", "crates/app/src", "crates/docs/src", "site/src"] {
            sources(&root.join(dir), &mut files);
        }
        let mut wrong = Vec::new();
        for path in files {
            let name = path.strip_prefix(&root).unwrap().to_str().unwrap().to_string();
            // Where the look is made, and the scenes' made-up content.
            if name == "crates/ui/src/look.rs" || name == "crates/app/src/scenes.rs" {
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            let found = lines_that(&src, mixes_a_colour);
            let allowed = MIXES.iter().find(|m| m.0 == name).map_or(0, |m| m.1);
            if found.len() != allowed {
                wrong.push(format!("{name}: {} lines mix a colour, {allowed} allowed:\n{}", found.len(), found.iter().map(|(n, l)| format!("    {n}: {l}")).collect::<Vec<_>>().join("\n")));
            }
        }
        assert!(wrong.is_empty(), "take a role from the look, or `l.tint(..)` (crates/ui/AGENTS.md):\n  {}", wrong.join("\n  "));
    }

    #[test]
    fn views_name_no_colour_of_their_own() {
        assert!(names_a_colour("color(\"#1A2B3C\")") && names_a_colour("Color::BLACK.alpha(0.1)") && !names_a_colour("\"#general\" l.ink"));
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut files = Vec::new();
        for dir in ["ui/src", "app/src"] {
            sources(&crates.join(dir), &mut files);
        }
        assert!(files.len() > 60, "expected the sources, got {}", files.len());
        let mut wrong = Vec::new();
        for path in files {
            let name = path.strip_prefix(crates).unwrap().to_str().unwrap().to_string();
            // Demo content: the colours of made-up Spaces and sites.
            if name == "app/src/scenes.rs" {
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            let found = colours(&src);
            let allowed = ALLOW.iter().find(|(f, ..)| *f == name).map_or(0, |(_, n, _)| *n);
            if found.len() != allowed {
                let lines: Vec<_> = found.iter().map(|(n, l)| format!("  {n}: {l}")).collect();
                wrong.push(format!("crates/{name}: {} lines name a colour, ALLOW says {allowed}\n{}", found.len(), lines.join("\n")));
            }
        }
        assert!(wrong.is_empty(), "take the colour from `Look` by what it is for, or give it a rule in crates/core/src/derive.rs:\n{}", wrong.join("\n"));
    }
}
