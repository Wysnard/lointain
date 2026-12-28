//! The theme's tokens as Rune colours and styles, built once per view run.

use std::cell::RefCell;
use std::rc::Rc;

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
        let picked = color(space);
        let deep = (t.dark() && !t.is_private_night()).then(|| Deep::of(picked, hinted));
        let space = if deep.is_some() { seen_in_the_dark(picked) } else { picked };
        let base = color(&t.colors.frame);
        let line = color(&t.colors.line);
        let dark = t.dark();
        let wash = if let Some(d) = &deep {
            d.wash
        } else if !dark {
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
        let base = deep.as_ref().map_or(base, |d| d.on(base, DEEP_FRAME));
        let frame = mix_oklab(base, wash, t.colors.tint.clamp(0.0, 1.0));
        let hint = if dark || !hinted { [0.0; 2] } else { hint_of(space) };
        let page = color(&t.colors.page);
        let own = |plain: Color, light: (f32, f32), dark: f32| match &deep {
            Some(d) => d.on(plain, dark),
            None => hinted_white(plain, hint, light),
        };
        let surface = own(color(&t.colors.surface), SURFACE_HINT, DEEP_SURFACE);
        let muted = color(&t.colors.muted);
        // White laid on by the Space's hint in the light, and a plain grey deepened by its hue in the dark.
        let card = |plain: &str| own(color(plain), SURFACE_HINT, DEEP_SURFACE);
        let row = |plain: &str| hinted_white(color(plain), hint, PAGE_HINT);
        let night_only = |plain: &str, chroma: f32| deep.as_ref().map_or_else(|| color(plain), |d| d.on(color(plain), chroma));
        let mut look = Look {
            border_page: edge(&t.borders.page, line),
            border_bar: edge(&t.borders.bar, line),
            border_notice: edge(&t.borders.notice, line),
            border_float: edge(&t.borders.float, line),
            border_tab: edge(&t.borders.active_tab, line),
            shadow_page: shade(&t.shadows.page),
            shadow_bar: shade(&t.shadows.bar),
            shadow_tab: shade(&t.shadows.active_tab),
            shadow_notice: shade(&t.shadows.notice),
            shadow_control: shade(&t.shadows.control),
            shadow_chip: shade(&t.shadows.chip),
            shadow_near: shade(&t.shadows.near),
            shadow_lifted: shade(&t.shadows.lifted),
            shadow_float: shade(&t.shadows.float),
            shadow_dialog: shade(&t.shadows.dialog),
            dark,
            deep: deep.is_some(),
            frame,
            surface,
            ink: color(&t.colors.ink),
            muted,
            line,
            accent: color(&t.colors.accent),
            page: own(page, PAGE_HINT, DEEP_PAGE),
            sheet: color(&t.colors.sheet),
            quiet: color(&t.colors.quiet),
            hinted: hinted && !dark,
            scrim: color(&t.colors.scrim),
            card: card(&t.colors.card),
            card_high: card(&t.colors.card_high),
            card_lit: night_only(&t.colors.card_lit, DEEP_SURFACE),
            rim: color(&t.colors.rim),
            row_line: row(&t.colors.row_line),
            row_hover: row(&t.colors.row_hover),
            row_lit: row(&t.colors.row_lit),
            picked: color(&t.colors.picked),
            danger_ink: color(&t.colors.danger_ink),
            danger_fill: card(&t.colors.danger_fill),
            danger_solid: color(&t.colors.danger_solid),
            danger_solid_hover: color(&t.colors.danger_solid_hover),
            failed: color(&t.colors.failed),
            warn_ink: color(&t.colors.warn_ink),
            warn_fill: color(&t.colors.warn_fill),
            good_ink: color(&t.colors.good_ink),
            good_fill: color(&t.colors.good_fill),
            private: color(&t.colors.private),
            private_ink: color(&t.colors.private_ink),
            file_archive: color(&t.colors.file_archive),
            file_pdf: color(&t.colors.file_pdf),
            file_text: color(&t.colors.file_text),
            file_data: color(&t.colors.file_data),
            file_image: color(&t.colors.file_image),
            sky: night_only(&t.colors.sky, DEEP_PAGE),
            sky_low: night_only(&t.colors.sky_low, DEEP_PAGE),
            on_dark: color(&t.colors.on_dark),
            on_light: color(&t.colors.on_light),
            gloss: color(&t.colors.gloss),
            frost: color(&t.colors.frost),
            space,
            wash,
            size: t.font.size,
            family: family(&t.font.family),
            fp: 0,
            query_tone: compute_semantic_tone(dark, &t.colors.query),
            // The agent's mark and its questions: the Space's own colour in the dark, where Air's
            // lilac would say private browsing.
            command_tone: deep.as_ref().map_or_else(|| compute_semantic_tone(dark, &t.colors.command), |_| space_mode_tone(space)),
            danger_tone: compute_semantic_tone(dark, &t.colors.danger),
            t: Rc::new(t.clone()),
        };
        if look.deep {
            // As for a wash: what is a tint on a nearly black ground is a pale block on this one.
            for tone in [&mut look.query_tone, &mut look.command_tone, &mut look.danger_tone] {
                tone.fill.a *= DEEP_LIFT;
                tone.row_fill.a *= DEEP_WASH_INK;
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
            self.sky, self.sky_low, self.on_dark, self.on_light, self.gloss, self.frost,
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
        if self.deep { seen_in_the_dark(colour) } else { colour }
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
        self.ink.alpha(match (self.deep, self.dark) {
            (true, _) => strength * DEEP_WASH_INK,
            (_, true) => strength,
            _ => strength * 0.8,
        })
    }

    /// The fill of the one that is on, in a dark look: ink at `strength`. Air's dark frame and
    /// pages are lighter than Private Night's, so less of it does the same there.
    pub fn lift(&self, strength: f32) -> Color {
        self.ink.alpha(if self.deep { strength * DEEP_LIFT } else { strength })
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
        // The low bits alone put many sites on one tile.
        color(&self.t.badges[(hash ^ (hash >> 15)) as usize % self.t.badges.len()])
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

// ---- Air in the dark ----------------------------------------------------------------------------

/// How colourful the frame's base, the page and the cards get in a clear Space (OKLab chroma).
/// Their lightness is `air-dark.toml`'s.
const DEEP_FRAME: f32 = 0.030;
const DEEP_PAGE: f32 = 0.022;
const DEEP_SURFACE: f32 = 0.030;
/// The wash over the frame: one lightness for every colour, and as colourful as the picked one up
/// to a limit.
const DEEP_WASH: (f32, f32) = (0.34, 0.060);
const DEEP_LOUD: f32 = 0.022;
/// How much less ink a wash takes than on Private Night, whose ground is nearly black: pale ink over
/// a dark colour lightens it fast, and the quiet words on it stop reading. `lift` is for what is on,
/// whose words are in the ink itself, so it may stand out more.
const DEEP_WASH_INK: f32 = 0.40;
const DEEP_LIFT: f32 = 0.50;
/// How the hues turn in the dark, in degrees of OKLCH, straight from one pair to the next. A deep
/// yellow is olive, so yellows go to amber. A deep lilac is Private browsing's violet, so lilacs go
/// towards pink and violets hurry past. It only ever goes up, so no two colours meet or change places,
/// and one Space's colour blends into another's with no jump.
const DEEP_HUES: [(f32, f32); 9] =
    [(0.0, 0.0), (45.0, 45.0), (66.0, 57.0), (85.0, 71.0), (110.0, 88.0), (150.0, 150.0), (272.0, 266.0), (300.0, 315.0), (360.0, 360.0)];

/// A Space's colour, on its way to the dark.
struct Deep {
    /// Its hue in OKLab, 1 long for a clear colour and shorter for a dull one, 0 for a grey.
    hue: [f32; 2],
    wash: Color,
}

impl Deep {
    /// `turned` for a Space, by `DEEP_HUES`. Private browsing keeps the violet a Space turns from.
    fn of(space: Color, turned: bool) -> Deep {
        let [light, a, b, ..] = space.to_oklab();
        let chroma = a.hypot(b);
        // A colour with next to none, or nearly black, has no hue to go by: it comes in from nothing.
        let some = ((chroma - 0.002) / 0.006).clamp(0.0, 1.0) * ((light - 0.06) / 0.12).clamp(0.0, 1.0);
        let hue = b.atan2(a).to_degrees().rem_euclid(360.0);
        let hue = if turned { deep_hue(hue) } else { hue }.to_radians();
        let chroma = warmer(chroma) * some;
        let way = [hue.cos(), hue.sin()];
        let k = (chroma / 0.06).min(1.0);
        // A colour as loud as a pure red is a little stronger here too, or it would be a pink's twin.
        let c = chroma.min(DEEP_WASH.1) + ((chroma - 0.12) / 0.10).clamp(0.0, 1.0) * DEEP_LOUD;
        Deep { hue: way.map(|v| v * k), wash: Color::from_oklab([DEEP_WASH.0, way[0] * c, way[1] * c, 1.0]) }
    }

    /// `grey` with this hue, as light as it was.
    fn on(&self, grey: Color, chroma: f32) -> Color {
        let mut lab = grey.to_oklab();
        lab[1] += self.hue[0] * chroma;
        lab[2] += self.hue[1] * chroma;
        Color::from_oklab(lab).alpha(grey.a)
    }
}

/// A dull colour such as Stone needs more of its little colour to be told from a grey in the dark. A
/// clear one has enough.
fn warmer(chroma: f32) -> f32 {
    chroma * (1.0 + 0.9 * (1.0 - chroma / 0.06).clamp(0.0, 1.0))
}

fn deep_hue(h: f32) -> f32 {
    let i = DEEP_HUES.iter().skip(1).position(|(to, _)| h <= *to).unwrap_or(DEEP_HUES.len() - 2);
    let ((x0, y0), (x1, y1)) = (DEEP_HUES[i], DEEP_HUES[i + 1]);
    y0 + (h - x0) / (x1 - x0) * (y1 - y0)
}

/// A colour light enough to be seen on Air's dark frame, its hue kept: the palette is already. A dull
/// one, Stone, is a little warmer too, so that its dot and its folder are not a grey's.
fn seen_in_the_dark(colour: Color) -> Color {
    const LEAST: f32 = 0.68;
    let [light, a, b, ..] = colour.to_oklab();
    let chroma = a.hypot(b);
    if light >= LEAST && (chroma < 0.002 || chroma >= 0.06) {
        return colour;
    }
    // A colour this light holds less of a deep blue or red: past it the hue would turn.
    let lifted = ((LEAST - light) / 0.08).clamp(0.0, 1.0);
    let k = 1.0 + ((0.14 / chroma.max(1e-4)).min(1.0) - 1.0) * lifted;
    let k = k * warmer(chroma) / chroma.max(1e-4);
    Color::from_oklab([light.max(LEAST), a * k, b * k, 1.0]).alpha(colour.a)
}

fn space_mode_tone(space: Color) -> ModeTone {
    let [_, a, b, ..] = space.to_oklab();
    let k = (0.10 / a.hypot(b).max(1e-4)).min(1.0);
    tone_of(true, Color::from_oklab([0.87, a * k, b * k, 1.0]))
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
    tone_of(dark, Color::from_oklab(lab))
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
            for (on, bg) in [("page", l.page), ("card", l.surface), ("lit row", l.row_lit), ("lit row of a card", crate::wcag::blend(l.card_lit, l.card))] {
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
