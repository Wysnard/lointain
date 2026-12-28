//! The theme's tokens as Rune colours and styles, built once per view run.

use std::cell::RefCell;
use std::rc::Rc;

use lointain_core::theme::Theme;
use rune::{Color, TextStyle};

use crate::{color, mix_oklab};

/// The theme's tokens for one active space colour.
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
    /// The card a website lies on: the theme's own page colour, never the Space's. A site is white
    /// until it says otherwise, so a tinted card would flash behind one that loads.
    pub sheet: Color,
    /// The quiet grey of a list's times, hosts and counts, on the page. Reads (>= 4.5:1) on a row
    /// that is lit or picked too, in every Space's colour.
    pub quiet: Color,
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
    /// The hue of the Space's hint in what Lointain draws, in OKLab, as long as it is strong: 1 for
    /// a clear colour, 0 for a grey, a dark look and private browsing.
    hint: [f32; 2],
    /// Air outside private browsing, which has a hint to give and words that must read on it.
    pub(crate) hinted: bool,
    fp: u64,
    query_tone: ModeTone,
    command_tone: ModeTone,
    danger_tone: ModeTone,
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
    /// On Air, the page and the cards take a hint of it too.
    /// Cached per `(Theme, space)` in a tiny thread-local LRU so per-frame `view()` calls pay
    /// zero hex parsing, OKLab conversions, or `Theme` string clones.
    pub fn new(t: &Theme, space: &str) -> Look {
        Self::cached(t, space, true)
    }

    /// The same with a plain page and plain cards: private browsing on Air, whose frame alone has a
    /// colour.
    pub fn plain(t: &Theme, space: &str) -> Look {
        Self::cached(t, space, false)
    }

    fn cached(t: &Theme, space: &str, hinted: bool) -> Look {
        struct Entry {
            space: String,
            hinted: bool,
            look: Look,
        }
        thread_local! {
            static CACHE: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
        }
        CACHE.with(|c| {
            let mut entries = c.borrow_mut();
            if let Some(pos) = entries.iter().position(|e| e.space == space && e.hinted == hinted && *e.look.t == *t) {
                if pos > 0 {
                    let hit = entries.remove(pos);
                    entries.insert(0, hit);
                }
                return entries[0].look.clone();
            }
            let built = Self::build(t, space, hinted);
            if entries.len() >= 8 {
                entries.pop();
            }
            entries.insert(0, Entry { space: space.to_string(), hinted, look: built.clone() });
            built
        })
    }

    pub(crate) fn build(t: &Theme, space: &str, hinted: bool) -> Look {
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
        let hint = if dark || !hinted { [0.0; 2] } else { hint_of(space) };
        let sheet = color(&t.colors.page);
        let muted = color(&t.colors.muted);
        let quiet = match (dark, hinted) {
            (true, _) => mix_oklab(muted, color(&t.colors.ink), 0.22),
            (false, true) => color("#67696F"),
            (false, false) => color("#72747A"),
        };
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
            surface: hinted_white(color(&t.colors.surface), hint, SURFACE_HINT),
            ink: color(&t.colors.ink),
            muted,
            line,
            accent: color(&t.colors.accent),
            page: hinted_white(sheet, hint, PAGE_HINT),
            sheet,
            quiet,
            hint,
            hinted: hinted && !dark,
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
        let colors = [self.frame, self.surface, self.ink, self.muted, self.line, self.accent, self.page, self.sheet, self.quiet, self.scrim, self.space, self.wash];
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

    /// A near-white made for a white page, as it is on this look's page: a lit row, a line, a badge.
    /// Itself in a grey Space, on a dark look and in private browsing.
    pub fn on_page(&self, white: Color) -> Color {
        hinted_white(white, self.hint, PAGE_HINT)
    }

    /// The same for what floats over a page, and for what is on it: a menu, a popover, a dialog.
    pub fn on_surface(&self, white: Color) -> Color {
        hinted_white(white, self.hint, SURFACE_HINT)
    }

    /// The quiet grey, in place of a `faint` ink too pale to read on a hinted page. A dark look and
    /// private browsing keep the faint one.
    pub fn quiet_for(&self, faint: Color) -> Color {
        if self.hinted { self.quiet } else { faint }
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

    /// The colour of the window's frame, the sidebar's too, at the window's transparency (`0.0` to
    /// `0.65`), to lay over the blur. It keeps a strong floor of the Space's colour, 76% at Low,
    /// 57% at Medium and 38% at High, so the desktop shows through while each Space keeps its
    /// own colour and dark ink reads even over a vivid or dark wallpaper.
    pub fn frame_at(&self, transparency: f32) -> Color {
        mix_oklab(self.frame, self.wash, (transparency * 0.90).min(0.60)).alpha((1.0 - transparency * 0.95).clamp(0.38, 1.0))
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

    /// Green ink for the one mark that says a thing is ready.
    pub fn good_ink(&self) -> Color {
        color(if self.dark { "#7FD1A0" } else { "#1F6E43" })
    }
}

/// How much darker than white, and how colourful, a clear Space's colour makes the page and the
/// cards (OKLab lightness and chroma).
const PAGE_HINT: (f32, f32) = (0.018, 0.009);
const SURFACE_HINT: (f32, f32) = (0.012, 0.007);

/// The direction of a Space's hue in OKLab, 1 long for a clear colour and shorter for a pale or dull
/// one, so Stone gives less than Blue. A grey has no hue to give: its page stays white.
fn hint_of(space: Color) -> [f32; 2] {
    let [_, a, b, ..] = space.to_oklab();
    let chroma = a.hypot(b);
    if chroma < 0.004 {
        return [0.0; 2];
    }
    let k = (chroma / 0.06).min(1.0);
    [a / chroma * k, b / chroma * k]
}

/// `white` with a hint of the Space's colour, its own alpha kept.
fn hinted_white(white: Color, hint: [f32; 2], (darker, chroma): (f32, f32)) -> Color {
    let strength = hint[0].hypot(hint[1]);
    if strength == 0.0 {
        return white;
    }
    let mut lab = white.to_oklab();
    lab[0] -= darker * strength;
    lab[1] += chroma * hint[0];
    lab[2] += chroma * hint[1];
    Color::from_oklab(lab).alpha(white.a)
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


#[cfg(test)]
mod tests {
    use super::*;
    use crate::wcag::wcag_contrast;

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

    /// The palette, the hard custom colours, and a 6x6x6 cube of every other.
    fn spaces(t: &Theme) -> Vec<String> {
        const STEPS: [u8; 6] = [0, 51, 102, 153, 204, 255];
        let mut all = t.spaces.clone();
        all.extend(["#1BA39C", "#F2A65A", "#1B2A4A", "#330000"].map(String::from));
        all.extend(STEPS.iter().flat_map(|r| STEPS.iter().flat_map(move |g| STEPS.iter().map(move |b| format!("#{r:02X}{g:02X}{b:02X}")))));
        all
    }

    #[test]
    fn words_read_on_the_page_and_the_cards_of_every_space() {
        let air = Theme::default_theme();
        for hex in spaces(&air) {
            let l = Look::new(&air, &hex);
            // The deepest a row of a list gets on each: the one that is picked.
            let lit = color("#F2F2F2");
            for (on, bg) in [("page", l.page), ("card", l.surface), ("lit row", l.on_page(lit)), ("lit row of a card", l.on_surface(lit))] {
                for (what, ink, least) in [("ink", l.ink, 7.0), ("muted", l.muted, 4.5), ("quiet", l.quiet, 4.5)] {
                    let got = wcag_contrast(ink, bg);
                    assert!(got >= least, "{hex}: {what} on the {on} is {got:.2}");
                }
            }
        }
    }

    #[test]
    fn a_space_gives_its_hue_to_the_page_and_the_cards_and_a_grey_gives_none() {
        let air = Theme::default_theme();
        let chroma = |c: Color| {
            let lab = c.to_oklab();
            lab[1].hypot(lab[2])
        };
        for grey in ["#C8C8C8", "#000000", "#FFFFFF", "#808080"] {
            let l = Look::new(&air, grey);
            assert_eq!((l.page, l.surface), (Color::WHITE, Color::WHITE), "{grey}");
        }
        for hex in spaces(&air) {
            let (l, plain) = (Look::new(&air, &hex), Look::plain(&air, &hex));
            assert_eq!(l.sheet, Color::WHITE, "{hex}: a website's sheet");
            assert_eq!((plain.page, plain.surface, plain.frame), (Color::WHITE, Color::WHITE, l.frame), "{hex}: private browsing");
            if chroma(l.space) < 0.06 {
                continue;
            }
            // Seen, the same hue as the Space, and still lighter than the frame around it.
            let (page, space) = (l.page.to_oklab(), l.space.to_oklab());
            let along = (page[1] * space[1] + page[2] * space[2]) / (chroma(l.page) * chroma(l.space));
            assert!(chroma(l.page) > 0.005 && along > 0.95, "{hex}: chroma {:.4}, hue {along:.2}", chroma(l.page));
            let frame = l.frame.to_oklab();
            let apart = (0..3).map(|c| (page[c] - frame[c]).powi(2)).sum::<f32>().sqrt();
            assert!(page[0] > frame[0] && apart > 0.02, "{hex}: the page merges with the sidebar");
        }
        let stone = Look::new(&air, air.space_color(5));
        assert!(chroma(stone.page) > 0.0005 && chroma(stone.page) < chroma(Look::new(&air, air.space_color(0)).page) * 0.5, "Stone gives less than Blue");
        let night = lointain_core::theme::night(&air);
        let l = Look::new(&night, night.space_color(0));
        assert_eq!((l.page, l.surface), (color(&night.colors.page), color(&night.colors.surface)), "a dark look keeps its own");
    }

    #[test]
    fn the_page_blends_smoothly_from_one_space_to_another() {
        let air = Theme::default_theme();
        // A swipe, or a drag in the colour picker, asks for a look per colour on the way.
        for (from, to) in [("#8FB3E6", "#E2C27F"), ("#C8C8C8", "#8CCB9B"), ("#FF0000", "#00FFFF"), ("#B8B3A8", "#B9A3E3")] {
            let (a, b) = (color(from), color(to));
            let mut last: Option<[f32; 3]> = None;
            for i in 0..=100 {
                let page = Look::new(&air, &mix_oklab(a, b, i as f32 / 100.0).hex()).page.to_oklab();
                let page = [page[0], page[1], page[2]];
                if let Some(last) = last {
                    let step = (0..3).map(|c| (page[c] - last[c]).powi(2)).sum::<f32>().sqrt();
                    assert!(step < 0.003, "{from} to {to}: a jump of {step:.4} at {i}%");
                }
                last = Some(page);
            }
        }
    }

    #[test]
    fn look_cache_matches_fresh_build_across_themes_colours_and_eviction() {
        let air = Theme::default_theme();
        // A dark theme (Private Night lives in the app; any dark appearance takes the dark path).
        let mut dark = air.clone();
        dark.appearance = "dark".into();
        dark.colors.frame = "#0B0A10".into();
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
            (&dark, "#8FB3E6"),
            (&custom, "#8FB3E6"),
            (&air, "#8FB3E6"),
            (&dark, "#B9A3E3"),
        ];
        for (theme, hex) in cases {
            let cached = Look::new(theme, hex);
            let fresh = Look::build(theme, hex, true);
            assert_eq!(cached.dark, fresh.dark);
            assert_eq!(cached.frame, fresh.frame);
            assert_eq!(cached.surface, fresh.surface);
            assert_eq!(cached.ink, fresh.ink);
            assert_eq!(cached.muted, fresh.muted);
            assert_eq!(cached.line, fresh.line);
            assert_eq!(cached.accent, fresh.accent);
            assert_eq!(cached.page, fresh.page);
            assert_eq!(cached.quiet, fresh.quiet);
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
