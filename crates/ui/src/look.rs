//! The theme's tokens as Rune colours and styles, built once per view run.

use std::cell::RefCell;
use std::rc::Rc;

use lointain_core::derive::{self, Mode, Palette, Rgba};
use lointain_core::theme::Theme;
use rune::{Color, TextStyle};

use crate::wcag::wcag_contrast;
use crate::{color, mix_oklab};

/// The theme's tokens for one active space colour.
#[derive(Clone)]
pub struct Look {
    pub t: Rc<Theme>,
    pub dark: bool,
    /// Air in the dark, which takes the Space's colour everywhere. `dark` is true for it and for
    /// Private Night, which keeps a violet of its own.
    pub deep: bool,
    pub frame: Color,
    pub surface: Color,
    pub ink: Color,
    pub muted: Color,
    pub line: Color,
    pub accent: Color,
    pub page: Color,
    /// The card a website lies on: the theme's own page colour, never the Space's. A site is white
    /// until it says otherwise, so a tinted card would flash behind one that loads. In the dark, a
    /// grey between the two a site can be.
    pub sheet: Color,
    /// The quiet grey of a list's times, hosts and counts, on the page. Reads (>= 4.5:1) on a row
    /// that is lit or picked too, in every Space's colour.
    pub quiet: Color,
    pub scrim: Color,
    // What each of these is for is said once, in `Colors` (crates/core/src/theme.rs).
    pub card: Color,
    pub card_high: Color,
    pub card_lit: Color,
    pub rim: Color,
    pub row_line: Color,
    pub row_hover: Color,
    pub row_lit: Color,
    pub picked: Color,
    pub danger_ink: Color,
    pub danger_fill: Color,
    pub danger_solid: Color,
    pub danger_solid_hover: Color,
    pub failed: Color,
    pub warn_ink: Color,
    pub warn_fill: Color,
    pub good_ink: Color,
    pub good_fill: Color,
    pub private: Color,
    pub private_ink: Color,
    pub file_archive: Color,
    pub file_pdf: Color,
    pub file_text: Color,
    pub file_data: Color,
    pub file_image: Color,
    pub sky: Color,
    pub sky_low: Color,
    pub on_dark: Color,
    pub on_light: Color,
    pub gloss: Color,
    pub frost: Color,
    /// A control that is on, in a Space with no colour of its own.
    pub calm: Color,
    /// The active space's colour. In the dark a colour too deep to be seen there is lifted.
    pub space: Color,
    /// Normalized light pastel wash colour for the active space (clamped lightness and chroma on
    /// Air so dark or neon custom picks keep >= 4.5:1 WCAG AA contrast across all glass levels).
    pub wash: Color,
    pub size: f32,
    pub border_page: (f32, Color),
    pub border_bar: (f32, Color),
    pub border_notice: (f32, Color),
    pub border_float: (f32, Color),
    pub border_tab: (f32, Color),
    pub shadow_page: Option<(f32, f32, Color)>,
    pub shadow_bar: Option<(f32, f32, Color)>,
    pub shadow_tab: Option<(f32, f32, Color)>,
    pub shadow_notice: Option<(f32, f32, Color)>,
    pub shadow_control: Option<(f32, f32, Color)>,
    pub shadow_chip: Option<(f32, f32, Color)>,
    pub shadow_near: Option<(f32, f32, Color)>,
    pub shadow_lifted: Option<(f32, f32, Color)>,
    pub shadow_float: Option<(f32, f32, Color)>,
    pub shadow_dialog: Option<(f32, f32, Color)>,
    family: Option<rune::Family>,
    /// Air outside private browsing, which has a hint to give and words that must read on it.
    pub(crate) hinted: bool,
    fp: u64,
    query_tone: ModeTone,
    command_tone: ModeTone,
    danger_tone: ModeTone,
}

/// A colour of the theme as Rune draws it.
pub fn paint([r, g, b, a]: Rgba) -> Color {
    Color { r, g, b, a }
}

fn edge(l: derive::Line) -> (f32, Color) {
    (l.width, paint(l.color))
}

/// A shadow, `None` when it draws nothing (no blur and no offset, or clear).
fn shade(s: derive::Shade) -> Option<(f32, f32, Color)> {
    (s.color[3] > 0.0 && (s.blur > 0.0 || s.y != 0.0)).then_some((s.y, s.blur, paint(s.color)))
}

/// What the command bar's Query, Command and Danger modes are drawn with: the theme's colour as the ink,
/// and fainter as the fills and the edge.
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

    /// Private browsing on Air: a plain page and plain cards in the light, where the frame alone has a
    /// colour, and in the dark its own violet, which no Space's rule turns away from violet.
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
        let Palette { colors: c, borders: b, shadows: s, space, wash } = t.palette(derive::read(space), hinted);
        let (dark, deep) = (t.dark(), t.mode == Mode::Dark);
        let mut look = Look {
            border_page: edge(b.page),
            border_bar: edge(b.bar),
            border_notice: edge(b.notice),
            border_float: edge(b.float),
            border_tab: edge(b.active_tab),
            shadow_page: shade(s.page),
            shadow_bar: shade(s.bar),
            shadow_tab: shade(s.active_tab),
            shadow_notice: shade(s.notice),
            shadow_control: shade(s.control),
            shadow_chip: shade(s.chip),
            shadow_near: shade(s.near),
            shadow_lifted: shade(s.lifted),
            shadow_float: shade(s.float),
            shadow_dialog: shade(s.dialog),
            dark,
            deep,
            hinted: hinted && !dark,
            frame: paint(c.frame),
            line: paint(c.line),
            surface: paint(c.surface),
            ink: paint(c.ink),
            muted: paint(c.muted),
            accent: paint(c.accent),
            page: paint(c.page),
            sheet: paint(c.sheet),
            quiet: paint(c.quiet),
            scrim: paint(c.scrim),
            card: paint(c.card),
            card_high: paint(c.card_high),
            card_lit: paint(c.card_lit),
            rim: paint(c.rim),
            row_line: paint(c.row_line),
            row_hover: paint(c.row_hover),
            row_lit: paint(c.row_lit),
            picked: paint(c.picked),
            danger_ink: paint(c.danger_ink),
            danger_fill: paint(c.danger_fill),
            danger_solid: paint(c.danger_solid),
            danger_solid_hover: paint(c.danger_solid_hover),
            failed: paint(c.failed),
            warn_ink: paint(c.warn_ink),
            warn_fill: paint(c.warn_fill),
            good_ink: paint(c.good_ink),
            good_fill: paint(c.good_fill),
            private: paint(c.private),
            private_ink: paint(c.private_ink),
            file_archive: paint(c.file_archive),
            file_pdf: paint(c.file_pdf),
            file_text: paint(c.file_text),
            file_data: paint(c.file_data),
            file_image: paint(c.file_image),
            sky: paint(c.sky),
            sky_low: paint(c.sky_low),
            on_dark: paint(c.on_dark),
            on_light: paint(c.on_light),
            gloss: paint(c.gloss),
            frost: paint(c.frost),
            calm: paint(c.calm),
            space: paint(space),
            wash: paint(wash),
            size: t.font.size,
            family: family(&t.font.family),
            fp: 0,
            query_tone: tone_of(dark, paint(c.query)),
            command_tone: tone_of(dark, paint(c.command)),
            danger_tone: tone_of(dark, paint(c.danger)),
            t: Rc::new(t.clone()),
        };
        if dark {
            // As for a wash: what is a tint on a nearly black ground is a pale block on a lighter one.
            for tone in [&mut look.query_tone, &mut look.command_tone, &mut look.danger_tone] {
                tone.fill.a = look.t.lift(tone.fill.a);
                tone.row_fill.a *= look.t.scheme().overlay;
            }
        }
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
        (self.dark, self.deep).hash(&mut h);
        self.size.to_bits().hash(&mut h);
        let colors = [self.frame, self.surface, self.ink, self.muted, self.line, self.accent, self.page, self.sheet, self.quiet, self.scrim, self.space, self.wash];
        let meant = [
            self.card, self.card_high, self.card_lit, self.rim, self.row_line, self.row_hover,
            self.row_lit, self.picked, self.danger_ink, self.danger_fill, self.danger_solid, self.danger_solid_hover,
            self.failed, self.warn_ink, self.warn_fill, self.good_ink, self.good_fill, self.private,
            self.private_ink, self.file_archive, self.file_pdf, self.file_text, self.file_data, self.file_image,
            self.sky, self.sky_low, self.on_dark, self.on_light, self.gloss, self.frost, self.calm,
        ];
        let edges = [self.border_page, self.border_bar, self.border_notice, self.border_float, self.border_tab];
        let shades = [self.shadow_page, self.shadow_bar, self.shadow_tab, self.shadow_notice, self.shadow_control, self.shadow_chip, self.shadow_near, self.shadow_lifted, self.shadow_float, self.shadow_dialog];
        let tones = [self.query_tone, self.command_tone, self.danger_tone];
        let colors = colors
            .into_iter()
            .chain(meant)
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

    /// The quiet grey, in place of a `faint` ink too pale to read on a hinted page. A dark look and
    /// private browsing keep the faint one.
    pub fn quiet_for(&self, faint: Color) -> Color {
        if self.hinted { self.quiet } else { faint }
    }

    /// A space's colour: the one it picked, else its palette colour.
    pub fn space_of(&self, sp: &lointain_core::Space) -> Color {
        self.seen(color(sp.color(&self.t)))
    }

    /// A Space's or a folder's colour as a dot, an icon or a line: in the dark one too deep to be
    /// seen there is lifted.
    pub fn seen(&self, colour: Color) -> Color {
        if self.deep { paint(derive::seen_in_the_dark([colour.r, colour.g, colour.b, colour.a])) } else { colour }
    }

    /// The tile and the glyph of an icon in `colour`, in a dark look.
    pub fn tile(&self, colour: Color) -> (Color, Color) {
        if !self.deep {
            return (colour.alpha(0.24), colour);
        }
        let mut lab = colour.to_oklab();
        lab[0] = lab[0].max(0.82);
        let k = (0.11 / lab[1].hypot(lab[2]).max(1e-4)).min(1.0);
        (mix_oklab(self.surface, colour, 0.18), Color::from_oklab([lab[0], lab[1] * k, lab[2] * k, 1.0]).alpha(colour.a))
    }

    /// The tile and the glyph of a page with no icon of its own, on Air in the dark.
    pub fn no_icon(&self) -> (Color, Color) {
        // A clear wash would show the Space through it: a grey of its own does not.
        let [light, a, b, ..] = mix_oklab(self.frame, self.ink, 0.12).to_oklab();
        (Color::from_oklab([light, a * 0.25, b * 0.25, 1.0]), self.ink.alpha(0.86))
    }

    /// Private Night's `violet`, and `deep` on Air in the dark.
    pub fn night_or(&self, violet: Color, deep: Color) -> Color {
        if self.deep { deep } else { violet }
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
        let tint = mix_oklab(self.frame, self.wash, (transparency * 0.90).min(0.60));
        if self.deep {
            // Pale words over the desktop: a white wallpaper takes more covering than a dark one.
            return tint.alpha((1.0 - transparency * 0.50).clamp(0.67, 1.0));
        }
        tint.alpha((1.0 - transparency * 0.95).clamp(0.38, 1.0))
    }

    /// A soft wash of ink for hover and selection.
    pub fn wash(&self, strength: f32) -> Color {
        self.ink.alpha(strength * self.t.scheme().overlay)
    }

    /// The fill of the one that is on, in a dark look: ink at `strength`. Air's dark frame and
    /// pages are lighter than Private Night's, so less of it does the same there.
    pub fn lift(&self, strength: f32) -> Color {
        self.ink.alpha(self.t.lift(strength))
    }

    /// Text that sits on a filled space colour.
    pub fn on_space(&self) -> Color {
        if self.space.luminance() > 0.45 { self.on_light } else { self.on_dark }
    }

    /// Near-black or white, whichever reads better on `fill` (a theme may pick any accent), and pure
    /// black on the few mid greys where neither does.
    pub fn on_fill(&self, fill: Color) -> Color {
        let (dark, light) = (wcag_contrast(self.on_light, fill), wcag_contrast(self.on_dark, fill));
        if dark.max(light) < 4.5 {
            Color::BLACK
        } else if dark > light {
            self.on_light
        } else {
            self.on_dark
        }
    }

    /// The tile of a site with no icon, always the same for the same `site`. Its letter is `on_dark`.
    pub fn badge_for(&self, site: &str) -> Color {
        let hash = site.bytes().fold(2166136261u32, |h, b| (h ^ u32::from(b)).wrapping_mul(16777619));
        self.badge((hash ^ (hash >> 15)) as usize)
    }

    /// The `n`th of the tiles' colours, each far in hue from the one before.
    pub fn badge(&self, n: usize) -> Color {
        paint(derive::badge((n % 1000) as f32 * 0.618))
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

fn tone_of(dark: bool, ink: Color) -> ModeTone {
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
            for (on, bg) in [("page", l.page), ("card", l.surface), ("lit row", crate::wcag::blend(l.row_lit, l.page)), ("lit row of a card", crate::wcag::blend(l.card_lit, l.card))] {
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
        assert_eq!((l.page, l.surface), (paint(night.colors.page), paint(night.colors.surface)), "a dark look keeps its own");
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

    fn hue(c: Color) -> f32 {
        let [_, a, b, ..] = c.to_oklab();
        b.atan2(a).to_degrees().rem_euclid(360.0)
    }

    fn chroma(c: Color) -> f32 {
        let [_, a, b, ..] = c.to_oklab();
        a.hypot(b)
    }

    fn apart(a: Color, b: Color) -> f32 {
        let (a, b) = (a.to_oklab(), b.to_oklab());
        (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
    }

    /// The dark is worked out from the one colour a Space has, whichever it is: as deep for all of
    /// them, the words readable on the frame, the page and the cards, and what floats lighter than
    /// what it is over.
    #[test]
    fn every_space_colour_is_deep_and_readable_in_the_dark() {
        let dark = Theme::dark_theme();
        // macOS's dark glass, over a dim desktop and over a bright one.
        let glass = [color("#1C1C1E"), color("#3A3A3C")];
        for hex in spaces(&dark) {
            let l = Look::new(&dark, &hex);
            assert!(l.dark && l.deep);
            let light = |c: Color| c.to_oklab()[0];
            assert!((light(l.frame) - 0.316).abs() < 0.01 && (light(l.page) - 0.235).abs() < 0.01 && (light(l.surface) - 0.29).abs() < 0.01, "{hex}");
            let mut grounds = vec![("frame", l.frame), ("page", l.page), ("card", l.surface)];
            for (_, t) in lointain_core::config::TRANSPARENCY {
                grounds.extend(glass.map(|g| ("glass", crate::wcag::blend(l.frame_at(t), g))));
            }
            for (on, bg) in grounds {
                for (what, ink, least) in [("ink", l.ink, 7.0), ("muted", l.muted, 4.5), ("quiet", l.quiet, 4.5), ("a dot", l.space, 3.0), ("the agent", l.command_tone().ink, 4.5)] {
                    let got = wcag_contrast(ink, bg);
                    assert!(got >= least, "{hex}: {what} on the {on} is {got:.2}");
                }
            }
        }
    }

    /// What the plain rule got wrong, put right in the rule: a yellow is amber and not olive, Stone is
    /// warm, a grey has no hue, and lilac leans to pink.
    #[test]
    fn hues_turn_in_the_dark_so_that_each_space_is_still_itself() {
        let dark = Theme::dark_theme();
        let of = |hex: &str| Look::new(&dark, hex);
        let [blue, pink, green, sand, lilac, stone, grey] = std::array::from_fn(|i| of(dark.space_color(i)));
        for (hex, l) in [("Sand", &sand), ("yellow", &of("#FFFF00"))] {
            assert!((55.0..92.0).contains(&hue(l.frame)), "{hex}: {}", hue(l.frame));
        }
        for l in [&grey, &of("#000000"), &of("#FFFFFF")] {
            assert!([l.frame, l.page, l.surface].iter().all(|c| chroma(*c) < 0.002));
        }
        assert!(chroma(stone.frame) > 0.016 && apart(stone.frame, grey.frame) > 0.016, "{}", chroma(stone.frame));
        assert!(apart(stone.seen(color("#B8B3A8")), grey.space) > 0.03, "a Stone folder beside a Grey one");
        // The others keep the hue that was picked.
        for (l, i) in [(&blue, 0), (&pink, 1), (&green, 2)] {
            assert!((hue(l.frame) - hue(color(dark.space_color(i)))).abs() < 6.0, "{i}");
        }
        let all = [&blue, &pink, &green, &sand, &lilac, &stone, &grey];
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert!(apart(a.frame, b.frame) > 0.016, "{} and {} look alike", a.space.hex(), b.space.hex());
            }
        }
    }

    /// Private browsing's frame falls from a violet dawn to near black. No Space is close to it, not
    /// even one in its own violet, and dark Lilac is well over on the pink side.
    #[test]
    fn private_browsing_is_told_from_every_space_in_the_dark() {
        let dark = Theme::dark_theme();
        let night = lointain_core::theme::night(&dark);
        let private = Look::new(&night, night.space_color(0));
        assert!(!private.deep);
        for hex in spaces(&dark).iter().map(String::as_str).chain([night.space_color(0)]) {
            let l = Look::new(&dark, hex);
            assert!(apart(l.frame, private.frame) > 0.12 && apart(l.page, private.page) > 0.05, "{hex}");
        }
        // Private browsing in Air's look is deep too, in the violet the Spaces turn away from.
        let violet = color("#8E74F0");
        let air = Look::plain(&dark, &violet.hex());
        for (on, c) in [("frame", air.frame), ("page", air.page), ("card", air.surface)] {
            assert!((hue(c) - hue(violet)).abs() < 4.0 && chroma(c) > 0.018, "{on}: {}", hue(c));
        }
        let lilac = Look::new(&dark, dark.space_color(4));
        assert!(hue(lilac.frame) - hue(air.frame) > 15.0, "{} beside {}", hue(lilac.frame), hue(air.frame));
        assert!(hue(lilac.frame) - hue(color("#B8A6FF")) > 15.0, "{} beside {}", hue(lilac.frame), hue(color("#B8A6FF")));
    }

    /// As in the light, a swipe or a drag in the colour picker draws a look per colour on the way.
    #[test]
    fn the_dark_blends_smoothly_from_one_space_to_another() {
        let dark = Theme::dark_theme();
        for (from, to) in [("#8FB3E6", "#E2C27F"), ("#C8C8C8", "#8CCB9B"), ("#FF0000", "#00FFFF"), ("#B8B3A8", "#B9A3E3"), ("#000000", "#FFFF00")] {
            let (a, b) = (color(from), color(to));
            let mut last: Option<Look> = None;
            for i in 0..=100 {
                let l = Look::new(&dark, &mix_oklab(a, b, i as f32 / 100.0).hex());
                if let Some(last) = last.replace(l.clone()) {
                    for (what, step) in [("frame", apart(l.frame, last.frame)), ("page", apart(l.page, last.page)), ("card", apart(l.surface, last.surface))] {
                        assert!(step < 0.012, "{from} to {to}: the {what} jumps {step:.4} at {i}%");
                    }
                }
            }
        }
    }

    /// The card behind a website that loads has no hue, is hardly moved by a dark site, and is told
    /// from the frame around it in every Space, Grey too.
    #[test]
    fn the_card_behind_a_website_suits_a_dark_site_and_a_white_one() {
        let dark = Theme::dark_theme();
        for hex in spaces(&dark) {
            let l = Look::new(&dark, &hex);
            let sheet = l.sheet;
            assert!(chroma(sheet) < 0.008, "{hex}");
            assert!(apart(sheet, color("#121212")) < 0.10 && apart(sheet, l.frame) > 0.04, "{hex}: {}", apart(sheet, l.frame));
        }
    }

    #[test]
    fn look_cache_matches_fresh_build_across_themes_colours_and_eviction() {
        let air = Theme::default_theme();
        let dark = Theme::dark_theme();
        let custom = air.clone().with_own("accent", "#FF5500");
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
            assert_eq!((cached.dark, cached.deep), (fresh.dark, fresh.deep));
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
