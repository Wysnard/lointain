//! The theme's tokens as Rune colours and styles, built once per view run.

use std::cell::RefCell;
use std::rc::Rc;

use lointain_core::theme::{Theme, parse_hex};
use rune::{Color, TextStyle};

#[derive(Clone)]
pub struct Look {
    pub t: Rc<Theme>,
    pub dark: bool,
    pub frame: Color,
    pub surface: Color,
    pub ink: Color,
    pub muted: Color,
    pub line: Color,
    pub accent: Color,
    pub page: Color,
    pub scrim: Color,
    /// The active space's colour.
    pub space: Color,
    /// Normalized light pastel wash colour for the active space (clamped lightness and chroma on
    /// Air so dark or neon custom picks keep >= 4.5:1 WCAG AA contrast across all glass levels).
    pub wash: Color,
    pub size: f32,
    pub border_page: (f32, Color),
    pub border_bar: (f32, Color),
    pub border_notice: (f32, Color),
    pub border_tab: (f32, Color),
    pub shadow_page: Option<(f32, f32, Color)>,
    pub shadow_bar: Option<(f32, f32, Color)>,
    pub shadow_tab: Option<(f32, f32, Color)>,
    pub shadow_notice: Option<(f32, f32, Color)>,
    family: Option<rune::Family>,
    fp: u64,
    query_tone: ModeTone,
    command_tone: ModeTone,
    danger_tone: ModeTone,
}

pub fn color(hex: &str) -> Color {
    debug_assert!(parse_hex(hex).is_some(), "theme colours are checked when the theme loads");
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

/// A theme `[borders]` line: (width, colour); the line colour when the theme gives none.
fn edge(l: &lointain_core::theme::Line, line: Color) -> (f32, Color) {
    (l.width, if l.color.is_empty() { line } else { color(&l.color) })
}

/// A theme `[shadows]` entry, `None` when it draws nothing (no blur and no offset, or clear).
fn shade(s: &lointain_core::theme::Shade) -> Option<(f32, f32, Color)> {
    let c = color(&s.color);
    (c.a > 0.0 && (s.blur > 0.0 || s.y != 0.0)).then_some((s.y, s.blur, c))
}

/// Semantic tint tokens for the command bar's Query, Command and Danger modes, derived from
/// Air's palette in OKLab so text/icons stay >= 4.5:1 WCAG AA on both Air light and Private Night.
#[derive(Clone, Copy)]
pub struct ModeTone {
    pub ink: Color,
    pub fill: Color,
    pub border: Color,
    pub row_fill: Color,
}

impl Look {
    /// The look with `space` (a checked `#…` colour) as the active space's colour.
    /// Cached per `(Theme, space)` in a tiny thread-local LRU so per-frame `view()` calls pay
    /// zero hex parsing, OKLab conversions, or `Theme` string clones.
    pub fn new(t: &Theme, space: &str) -> Look {
        struct Entry {
            space: String,
            look: Look,
        }
        thread_local! {
            static CACHE: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
        }
        CACHE.with(|c| {
            let mut entries = c.borrow_mut();
            if let Some(pos) = entries.iter().position(|e| e.space == space && *e.look.t == *t) {
                if pos > 0 {
                    let hit = entries.remove(pos);
                    entries.insert(0, hit);
                }
                return entries[0].look.clone();
            }
            let built = Self::build(t, space);
            if entries.len() >= 8 {
                entries.pop();
            }
            entries.insert(0, Entry { space: space.to_string(), look: built.clone() });
            built
        })
    }

    fn build(t: &Theme, space: &str) -> Look {
        let space = color(space);
        let base = color(&t.colors.frame);
        let line = color(&t.colors.line);
        let dark = t.dark();
        let wash = if !dark {
            // Normalize any typed space colour into a light pastel wash target (preserving its hue,
            // capping saturation, and keeping OKLab lightness >= 0.85) so dark or neon picks like
            // #000, #1B2A4A or #F00 stay airy and keep WCAG AA (>= 4.5:1) contrast with ink/muted
            // at every transparency level. Light achromatic greys (such as Air's default neutral
            // Grey swatch #C8C8C8) lift to L >= 0.953 so the frame renders crisp neutral ~#F3F3F3
            // at default medium transparency while keeping swatches and space dots clear on white.
            let mut lab = space.to_oklab();
            let chroma = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
            let min_l = if chroma < 0.004 && lab[0] >= 0.80 { 0.953 } else { 0.85 };
            lab[0] = lab[0].max(min_l);
            if chroma > 0.11 {
                let s = 0.11 / chroma;
                lab[1] *= s;
                lab[2] *= s;
            }
            Color::from_oklab(lab)
        } else {
            space
        };
        let frame = mix_oklab(base, wash, t.colors.tint.clamp(0.0, 1.0));
        let mut look = Look {
            border_page: edge(&t.borders.page, line),
            border_bar: edge(&t.borders.bar, line),
            border_notice: edge(&t.borders.notice, line),
            border_tab: edge(&t.borders.active_tab, line),
            shadow_page: shade(&t.shadows.page),
            shadow_bar: shade(&t.shadows.bar),
            shadow_tab: shade(&t.shadows.active_tab),
            shadow_notice: shade(&t.shadows.notice),
            dark,
            frame,
            surface: color(&t.colors.surface),
            ink: color(&t.colors.ink),
            muted: color(&t.colors.muted),
            line,
            accent: color(&t.colors.accent),
            page: color(&t.colors.page),
            scrim: color(&t.colors.scrim),
            space,
            wash,
            size: t.font.size,
            family: family(&t.font.family),
            fp: 0,
            query_tone: compute_semantic_tone(dark, &t.colors.query),
            command_tone: compute_semantic_tone(dark, &t.colors.command),
            danger_tone: compute_semantic_tone(dark, &t.colors.danger),
            t: Rc::new(t.clone()),
        };
        look.fp = look.compute_fingerprint();
        look
    }

    /// A hash of what the look draws with, for a memo's version: its colours, borders, shadows,
    /// bar tones, text size, font family, and the theme's name (the private mark reads it). Not the
    /// rest of the theme: a memo that reads another theme value (a radius, a row height, a space's
    /// palette colour) puts that in its own version. Worked out once, when the look is built.
    pub fn fingerprint(&self) -> u64 {
        self.fp
    }

    fn compute_fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&self.t.name, &self.t.font.family).hash(&mut h);
        self.dark.hash(&mut h);
        self.size.to_bits().hash(&mut h);
        let colors = [self.frame, self.surface, self.ink, self.muted, self.line, self.accent, self.page, self.scrim, self.space, self.wash];
        let edges = [self.border_page, self.border_bar, self.border_notice, self.border_tab];
        let shades = [self.shadow_page, self.shadow_bar, self.shadow_tab, self.shadow_notice];
        let tones = [self.query_tone, self.command_tone, self.danger_tone];
        let colors = colors
            .into_iter()
            .chain(edges.iter().map(|e| e.1))
            .chain(shades.iter().flatten().map(|s| s.2))
            .chain(tones.iter().flat_map(|t| [t.ink, t.fill, t.border, t.row_fill]));
        for c in colors {
            [c.r, c.g, c.b, c.a].map(f32::to_bits).hash(&mut h);
        }
        for e in edges {
            e.0.to_bits().hash(&mut h);
        }
        for s in shades {
            s.map(|s| (s.0.to_bits(), s.1.to_bits())).hash(&mut h);
        }
        h.finish()
    }

    /// A space's colour: the one it picked, else its palette colour.
    pub fn space_of(&self, sp: &lointain_core::Space) -> Color {
        color(sp.color(&self.t))
    }

    /// Text at `size` and `weight` in the theme's `[font] family` (the system font when empty).
    pub fn font(&self, size: f32, weight: f32) -> TextStyle {
        let t = TextStyle::new(size, weight);
        match self.family {
            Some(f) => t.family(f),
            None => t,
        }
    }

    pub fn body(&self) -> TextStyle {
        self.font(self.size, 450.0)
    }
    pub fn strong(&self) -> TextStyle {
        self.font(self.size, 600.0)
    }
    pub fn small(&self) -> TextStyle {
        self.font(self.size - 1.5, 500.0)
    }
    pub fn label(&self) -> TextStyle {
        self.font(self.size - 2.5, 650.0).tracking(0.06 * (self.size - 2.5))
    }
    pub fn big(&self) -> TextStyle {
        self.font(self.size + 5.0, 500.0).tracking(-0.01 * (self.size + 5.0))
    }

    /// A soft wash of ink for hover and selection.
    pub fn wash(&self, strength: f32) -> Color {
        self.ink.alpha(if self.dark { strength } else { strength * 0.8 })
    }

    /// The theme's bar border colour where the theme draws one, else `fallback`: the rim of the
    /// floating cards (menus, hover preview, sidebar peek) in dark themes.
    pub fn bar_border_or(&self, fallback: Color) -> Color {
        if self.border_bar.0 > 0.0 { self.border_bar.1 } else { fallback }
    }

    /// Text that sits on a filled space colour.
    pub fn on_space(&self) -> Color {
        if self.space.luminance() > 0.45 { color("#121016") } else { Color::WHITE }
    }

    /// Semantic blue tone for Query (Search) mode in the command bar.
    pub fn query_tone(&self) -> ModeTone {
        self.query_tone
    }

    /// Semantic lilac/violet tone for Command mode in the command bar.
    pub fn command_tone(&self) -> ModeTone {
        self.command_tone
    }

    /// The bar's quiet tone: plain ink on a soft ink wash, for everything that is not
    /// destructive (the bar keeps colour for Delete space and End private only).
    pub fn quiet_tone(&self) -> ModeTone {
        ModeTone { ink: if self.dark { self.accent } else { self.ink }, fill: self.wash(0.06), border: self.line, row_fill: self.wash(0.075) }
    }

    /// Semantic rose tone for destructive confirmations (Delete space) in the command bar.
    pub fn danger_tone(&self) -> ModeTone {
        self.danger_tone
    }
}

fn compute_semantic_tone(dark: bool, hex: &str) -> ModeTone {
    let base = color(hex);
    let mut lab = base.to_oklab();
    // Boost chroma slightly from the pastel swatch so the semantic cue reads unmistakably
    // while staying harmonious with Air's palette, then pin lightness for >= 4.5:1 contrast.
    let chroma = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
    let target_chroma = if dark { 0.115 } else { 0.155 };
    if chroma > 1e-4 {
        let s = target_chroma / chroma;
        lab[1] *= s;
        lab[2] *= s;
    }
    lab[0] = if dark { 0.87 } else { 0.42 };
    let ink = Color::from_oklab(lab);
    let fill = ink.alpha(if dark { 0.13 } else { 0.10 });
    let border = ink.alpha(if dark { 0.36 } else { 0.26 });
    let row_fill = ink.alpha(if dark { 0.10 } else { 0.095 });
    ModeTone { ink, fill, border, row_fill }
}

/// A named family for Rune, which keeps family names for the life of the app: each distinct name
/// is kept once, so editing the theme back and forth does not grow memory.
fn family(name: &str) -> Option<rune::Family> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    thread_local! { static NAMES: RefCell<HashMap<String, &'static str>> = RefCell::new(HashMap::new()); }
    let kept = NAMES.with(|n| *n.borrow_mut().entry(name.to_string()).or_insert_with(|| Box::leak(name.to_string().into_boxed_str())));
    Some(rune::Family::Named(kept))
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

/// Colour arithmetic the palette tests share to check WCAG contrast in Air and Private Night.
#[cfg(test)]
pub(crate) mod wcag {
    use rune::Color;

    /// WCAG 2 contrast ratio between two colours (`1.0..=21.0`), in either order; alpha is ignored,
    /// so [`blend`] a translucent colour over its background first.
    pub(crate) fn wcag_contrast(a: Color, b: Color) -> f32 {
        let la = a.luminance();
        let lb = b.luminance();
        let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    /// `fg` drawn over an opaque `bg` at `fg`'s alpha: the opaque colour a reader sees.
    pub(crate) fn blend(fg: Color, bg: Color) -> Color {
        Color {
            r: fg.r * fg.a + bg.r * (1.0 - fg.a),
            g: fg.g * fg.a + bg.g * (1.0 - fg.a),
            b: fg.b * fg.a + bg.b * (1.0 - fg.a),
            a: 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::wcag::{blend, wcag_contrast};

    #[test]
    fn every_space_colour_keeps_wcag_aa_contrast_on_air() {
        let theme = Theme::default_theme();
        let mut samples: Vec<String> = theme.spaces.clone();
        samples.extend(["#000000", "#FFFFFF", "#1B2A4A", "#FF0000", "#00FF00", "#0000FF", "#FFFF00", "#F2A65A", "#330000", "#112233"].into_iter().map(String::from));
        // Sweep a 6×6×6 sRGB cube to guarantee no typed custom colour breaks sidebar readability.
        for r in (0..=255).step_by(51) {
            for g in (0..=255).step_by(51) {
                for b in (0..=255).step_by(51) {
                    samples.push(format!("#{r:02X}{g:02X}{b:02X}"));
                }
            }
        }
        for hex in &samples {
            let l = Look::new(&theme, hex);
            let ink_cr = wcag_contrast(l.ink, l.frame);
            let muted_cr = wcag_contrast(l.muted, l.frame);
            assert!(ink_cr >= 7.0, "{hex}: ink contrast {ink_cr:.2} < 7.0");
            assert!(muted_cr >= 4.5, "{hex}: muted contrast {muted_cr:.2} < 4.5");
            // Also verify the glass tint colour itself keeps >= 4.5:1 at every transparency level.
            for (_, g) in lointain_core::config::TRANSPARENCY {
                let tint = mix_oklab(l.frame, l.wash, (g * 1.15).min(0.85));
                let cr = wcag_contrast(l.muted, tint);
                assert!(cr >= 4.5, "{hex} @ glass={g}: muted contrast {cr:.2} < 4.5");
            }
        }
    }

    #[test]
    fn query_command_and_danger_tones_keep_wcag_aa_on_light_and_dark() {
        let air = Theme::default_theme();
        // Test against the REAL Private Night theme used in private browsing, plus a 1-colour
        // custom theme to prove tones never collapse when spaces[] has a single colour.
        let night = crate::private::night(&air);
        let mut single_red = air.clone();
        single_red.spaces = vec!["#E04040".into()];

        for (label, theme) in [("air", &air), ("private-night", &night), ("single-space-colour", &single_red)] {
            let l = Look::new(theme, theme.space_color(0));
            let qt = l.query_tone();
            let ct = l.command_tone();
            let dt = l.danger_tone();
            for (name, tone) in [("query", qt), ("command", ct), ("danger", dt)] {
                let cr_surface = wcag_contrast(tone.ink, l.surface);
                let pill_bg = blend(tone.fill, l.surface);
                let cr_pill = wcag_contrast(tone.ink, pill_bg);
                let row_bg = blend(tone.row_fill, l.surface);
                let cr_sub = wcag_contrast(l.muted, row_bg);
                assert!(cr_surface >= 4.5, "{label}/{name}: ink vs surface contrast {cr_surface:.2} < 4.5");
                assert!(cr_pill >= 4.5, "{label}/{name}: ink vs pill fill contrast {cr_pill:.2} < 4.5");
                assert!(cr_sub >= 4.5, "{label}/{name}: muted subtitle on selected row contrast {cr_sub:.2} < 4.5");
            }
            // Also verify muted text on Back button fill and footer fill meets >= 4.5:1.
            let back_bg = blend(l.ink.alpha(0.06), l.surface);
            let foot_bg = blend(l.ink.alpha(0.035), l.surface);
            assert!(wcag_contrast(l.muted, back_bg) >= 4.5, "{label}: Back button contrast < 4.5");
            assert!(wcag_contrast(l.muted, foot_bg) >= 4.5, "{label}: Footer hint contrast < 4.5");
            // All three modes must be visually distinct hues (pairwise OKLab chroma distance).
            let lab = |t: ModeTone| t.ink.to_oklab();
            let dist = |a: [f32; 4], b: [f32; 4]| ((a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
            let (q, c, d) = (lab(qt), lab(ct), lab(dt));
            assert!(dist(q, c) > 0.08, "{label}: query vs command hues too close ({:.3})", dist(q, c));
            assert!(dist(q, d) > 0.08, "{label}: query vs danger hues too close ({:.3})", dist(q, d));
            assert!(dist(c, d) > 0.08, "{label}: command vs danger hues too close ({:.3})", dist(c, d));
        }
    }

    #[test]
    fn neutral_grey_default_renders_airy_neutral_without_shifting_other_palettes() {
        let air = Theme::default_theme();
        let grey = Look::new(&air, air.space_color(lointain_core::theme::DEFAULT_SPACE_HUE));
        // Neutral Grey washes to crisp light neutral (~#F3F3F2 solid, ~#F3F3F3 over light frost).
        let to_u8 = |v: f32| (rune::color::srgb_encode(v.clamp(0.0, 1.0)) * 255.0).round() as i32;
        assert!(
            (to_u8(grey.frame.r) - 243).abs() <= 2 && (to_u8(grey.frame.g) - 243).abs() <= 2 && (to_u8(grey.frame.b) - 243).abs() <= 2,
            "grey.frame sRGB = ({}, {}, {})",
            to_u8(grey.frame.r),
            to_u8(grey.frame.g),
            to_u8(grey.frame.b)
        );
        // Stone (#B8B3A8, warm taupe) keeps its original warm wash and is NOT lifted like neutral Grey.
        let stone = Look::new(&air, air.space_color(5));
        assert!(stone.wash.luminance() < grey.wash.luminance() - 0.15, "Stone stays warm/deeper than neutral Grey");
        // Blue (#8FB3E6), Pink (#E7A3B1), and Green (#8CCB9B) remain distinctly chromatic.
        for idx in [0usize, 1, 2] {
            let l = Look::new(&air, air.space_color(idx));
            let lab = l.frame.to_oklab();
            let chroma = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
            assert!(chroma > 0.02, "palette index {idx} must stay chromatic (got chroma {chroma:.4})");
        }
        // Dark theme extending Air never applies light wash normalization.
        let night = crate::private::night(&air);
        let nl = Look::new(&night, night.space_color(0));
        assert_eq!(nl.wash, nl.space);
    }

    #[test]
    fn look_cache_matches_fresh_build_across_themes_colours_and_eviction() {
        let air = Theme::default_theme();
        let night = crate::private::night(&air);
        let mut custom = air.clone();
        custom.colors.accent = "#FF5500".into();
        // Nine distinct (theme, colour) pairs overflow the 8 slots, then earlier ones come back.
        let cases: Vec<(&Theme, &str)> = vec![
            (&air, "#8FB3E6"),
            (&air, "#E7A3B1"),
            (&air, "#8CCB9B"),
            (&air, "#E6CFA0"),
            (&air, "#B9A3E3"),
            (&air, "#B8B3A8"),
            (&air, "#C8C8C8"),
            (&air, "#F2A65A"),
            (&night, "#8FB3E6"),
            (&custom, "#8FB3E6"),
            (&air, "#8FB3E6"),
            (&night, "#B9A3E3"),
        ];
        for (theme, hex) in cases {
            let cached = Look::new(theme, hex);
            let fresh = Look::build(theme, hex);
            assert_eq!(cached.dark, fresh.dark);
            assert_eq!(cached.frame, fresh.frame);
            assert_eq!(cached.surface, fresh.surface);
            assert_eq!(cached.ink, fresh.ink);
            assert_eq!(cached.muted, fresh.muted);
            assert_eq!(cached.line, fresh.line);
            assert_eq!(cached.accent, fresh.accent);
            assert_eq!(cached.page, fresh.page);
            assert_eq!(cached.space, fresh.space);
            assert_eq!(cached.wash, fresh.wash);
            assert_eq!(cached.fingerprint(), fresh.fingerprint());
            assert_eq!(cached.query_tone().ink, fresh.query_tone().ink);
            assert_eq!(cached.command_tone().ink, fresh.command_tone().ink);
            assert_eq!(cached.danger_tone().ink, fresh.danger_tone().ink);
            assert_eq!(*cached.t, *fresh.t);
        }
    }
}
