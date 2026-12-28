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

pub use look::{Look, ModeTone};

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

/// The tight contact shadow right under a floating card (menus, hover preview, sidebar peek,
/// find): 2 pt down, no spread, `blur` wide, paired with the card's wider ambient shadow.
pub fn contact_shadow(blur: f32, color: Color) -> rune::Shadow {
    rune::Shadow { x: 0.0, y: 2.0, blur, spread: 0.0, color, inset: false }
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
        let la = a.luminance();
        let lb = b.luminance();
        let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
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
    const HEADLESS_ROLES: &[&str] = &["button", "checkbox", "switch", "dialog", "radiogroup", "textbox"];

    /// Explicit allowlist of `(relative_path, role, expected_count, reason)` for controls where a
    /// `rune-headless` primitive does not yet fit (with the upstream `anomalyco/rune` issue).
    const ALLOW_RAW_ROLE: &[(&str, &str, usize, &str)] = &[
        ("agent_pill.rs", "button", 1, "Pointer-clickable choice inside keyboard-driven agent card; unfocusable so keys stay in the text input (anomalyco/rune#13049)."),
        ("bar.rs", "dialog", 1, "Standalone command bar card; not a modal overlay layer (anomalyco/rune#13048)."),
        ("bar.rs", "button", 2, "Pointer-clickable scope chip and agent line inside command bar; unfocusable so keys stay in the text input (anomalyco/rune#13049)."),
        ("dialog.rs", "dialog", 1, "Standalone card + single-El scrim; Escape is handled centrally by crates/app panel close order (anomalyco/rune#13048)."),
        ("popover.rs", "dialog", 1, "Standalone floating panel placed by behaviour::Popup or an overlay window; rune_headless::Popover wraps the trigger (anomalyco/rune#13050)."),
        ("result_row.rs", "button", 1, "Pointer-clickable Options cue inside keyboard-driven result row; unfocusable so keys stay in the command bar (anomalyco/rune#13049)."),
        ("window_buttons.rs", "button", 1, "macOS traffic-light buttons are deliberately focusable(false) to match AppKit (anomalyco/rune#13049)."),
    ];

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
