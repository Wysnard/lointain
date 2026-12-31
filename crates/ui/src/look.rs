//! The theme's tokens as Rune colours and styles, built once per view run.

use std::cell::RefCell;
use std::rc::Rc;

use lointain_core::derive::{self, Mode, Palette, Rgba};
use lointain_core::theme::Theme;
use rune::{Color, TextStyle};

use crate::wcag::wcag_contrast;
use crate::{color, mix_oklab};

/// What a piece of text is for, which says how large it is: six sizes and no other, each in
/// `[font]` of `defaults/themes/air.toml`. All of them follow Settings > Look > Text size.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Text {
    /// The smallest: a count, keys, a note under a setting, the word over a group.
    Note,
    /// A button, a line of a menu, what stands beside a title.
    Detail,
    /// The title of a row, a tab, a sentence to read.
    Body,
    /// The title of a card, a dialog or a pane.
    Title,
    /// What is typed in the command bar.
    Field,
    /// The title of a page.
    Heading,
}

impl Text {
    pub const ALL: [Text; 6] = [Text::Note, Text::Detail, Text::Body, Text::Title, Text::Field, Text::Heading];
}

/// The theme's tokens for one active space colour.
#[derive(Clone)]
pub struct Look {
    pub t: Rc<Theme>,
    pub dark: bool,
    /// Air in the dark, which takes the Space's colour everywhere. `dark` is true for it and for
    /// Private Night, which keeps a violet of its own.
    pub deep: bool,
    pub sidebar: Color,
    pub card: Color,
    pub foreground: Color,
    pub muted_foreground: Color,
    pub border: Color,
    pub primary: Color,
    pub background: Color,
    /// The card a website lies on: the theme's own page colour, never the Space's. A site is white
    /// until it says otherwise, so a tinted card would flash behind one that loads. In the dark, a
    /// grey between the two a site can be.
    pub sheet: Color,
    /// The quiet grey of a list's times, hosts and counts, on the page. Reads (>= 4.5:1) on a row
    /// that is lit or picked too, in every Space's colour.
    pub quiet: Color,
    pub scrim: Color,
    // What each of these is for is said once, in `Colors` (crates/core/src/theme.rs).
    pub popover: Color,
    pub popover_high: Color,
    pub rim: Color,
    pub muted: Color,
    pub accent: Color,
    pub secondary: Color,
    pub selected: Color,
    pub input: Color,
    pub raised: Color,
    pub raised_quiet: Color,
    pub primary_foreground: Color,
    /// The colour of what is on, and of the ring around what has the keys: the Space's, deep enough to be
    /// seen, or a calm blue in a Space with no colour.
    pub ring: Color,
    pub danger_ink: Color,
    pub danger_fill: Color,
    pub destructive: Color,
    pub destructive_hover: Color,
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
    pub frost: Color,
    /// The active space's colour. In the dark a colour too deep to be seen there is lifted.
    pub space: Color,
    /// Normalized light pastel wash colour for the active space (clamped lightness and chroma on
    /// Air so dark or neon custom picks keep >= 4.5:1 WCAG AA contrast across all glass levels).
    pub wash: Color,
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
        Self::cached(t, space)
    }

    fn cached(t: &Theme, space: &str) -> Look {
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

    pub(crate) fn build(t: &Theme, space: &str) -> Look {
        let Palette { colors: c, borders: b, shadows: s, space, wash } = t.palette(derive::read(space));
        let (dark, deep) = (t.dark(), t.mode == Mode::Dark);
        let bare = Color::TRANSPARENT;
        let plain = ModeTone { ink: bare, fill: bare, border: bare, row_fill: bare };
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
            sidebar: paint(c.sidebar),
            border: paint(c.border),
            card: paint(c.card),
            foreground: paint(c.foreground),
            muted_foreground: paint(c.muted_foreground),
            primary: paint(c.primary),
            background: paint(c.background),
            sheet: paint(c.sheet),
            quiet: paint(c.quiet),
            scrim: paint(c.scrim),
            popover: paint(c.popover),
            popover_high: paint(c.popover_high),
            rim: paint(c.rim),
            muted: paint(c.muted),
            accent: paint(c.accent),
            secondary: paint(c.secondary),
            selected: paint(c.selected),
            input: paint(c.input),
            raised: paint(c.raised),
            raised_quiet: paint(c.raised_quiet),
            primary_foreground: paint(c.primary_foreground),
            ring: ring(dark, paint(space), paint(c.foreground), paint(c.calm)),
            danger_ink: paint(c.danger_ink),
            danger_fill: paint(c.danger_fill),
            destructive: paint(c.destructive),
            destructive_hover: paint(c.destructive_hover),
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
            frost: paint(c.frost),
            space: paint(space),
            wash: paint(wash),
            family: family(&t.font.family),
            fp: 0,
            query_tone: plain,
            command_tone: plain,
            danger_tone: plain,
            t: Rc::new(t.clone()),
        };
        let tone = |ink: Color| ModeTone { ink, fill: look.tint(ink), border: look.tint_edge(ink), row_fill: look.tint(ink) };
        (look.query_tone, look.command_tone, look.danger_tone) = (tone(paint(c.query)), tone(paint(c.command)), tone(paint(c.danger)));
        look.fp = look.compute_fingerprint();
        look
    }

    /// A hash of what the look draws with, for a memo's version: its colours, borders, shadows,
    /// bar tones, text sizes (so every height [`Look::tall`] gives), font family, and the theme's name (the private mark reads it). Not the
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
        let f = &self.t.font;
        [f.note, f.detail, f.body, f.title, f.field, f.heading, f.scale].map(f32::to_bits).hash(&mut h);
        let colors = [self.sidebar, self.card, self.foreground, self.muted_foreground, self.border, self.primary, self.background, self.sheet, self.quiet, self.scrim, self.space, self.wash];
        let meant = [
            self.muted, self.accent, self.secondary, self.selected, self.input, self.raised, self.raised_quiet, self.primary_foreground,
            self.popover, self.popover_high, self.rim, 
            self.danger_ink, self.danger_fill, self.destructive, self.destructive_hover,
            self.failed, self.warn_ink, self.warn_fill, self.good_ink, self.good_fill, self.private,
            self.private_ink, self.file_archive, self.file_pdf, self.file_text, self.file_data, self.file_image,
            self.sky, self.sky_low, self.on_dark, self.on_light, self.frost, self.ring,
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

    /// A space's colour: the one it picked, else its palette colour.
    pub fn space_of(&self, sp: &lointain_core::Space) -> Color {
        self.seen(color(sp.color(&self.t)))
    }

    /// A Space's or a folder's colour as a dot, an icon or a line: in the dark one too deep to be
    /// seen there is lifted.
    pub fn seen(&self, colour: Color) -> Color {
        if self.deep { paint(derive::seen_in_the_dark([colour.r, colour.g, colour.b, colour.a])) } else { colour }
    }

    // ---- The one place that mixes a colour ------------------------------------------------------
    // A view takes a role, and these where the colour itself is somebody's: a Space's, a sign's,
    // private browsing's. `views_mix_no_colour_of_their_own` (lib.rs) holds it.

    /// Behind something in the colour `c`, as `muted` is behind plain things.
    pub fn tint(&self, c: Color) -> Color {
        c.alpha(0.14 * self.t.scheme().overlay)
    }

    /// The same, for what is on or pointed at.
    pub fn tint_lit(&self, c: Color) -> Color {
        c.alpha(0.27 * self.t.scheme().overlay)
    }

    /// The edge of what is filled with [`Look::tint`].
    pub fn tint_edge(&self, c: Color) -> Color {
        c.alpha(0.5 * self.t.scheme().overlay)
    }

    /// A pale colour as a sign or a ring: deep enough in the light to be seen. In the dark it is.
    pub fn deeper(&self, c: Color) -> Color {
        if self.dark { c } else { mix_oklab(c, self.foreground, 0.28) }
    }

    /// `c` as the fill of a card that floats, with the system's blur behind it.
    pub fn glass(&self, c: Color) -> Color {
        c.alpha(0.95)
    }

    /// The trail a moving caret leaves.
    pub fn caret_trail(&self) -> Color {
        self.primary.alpha(0.3)
    }

    /// The tile and the glyph of an icon in `colour`.
    pub fn tile(&self, colour: Color) -> (Color, Color) {
        if !self.dark {
            return (mix_oklab(self.card, colour, 0.27), mix_oklab(colour, self.foreground, 0.55));
        }
        if !self.deep {
            return (self.tint_lit(colour), colour);
        }
        let mut lab = colour.to_oklab();
        lab[0] = lab[0].max(0.82);
        let k = (0.11 / lab[1].hypot(lab[2]).max(1e-4)).min(1.0);
        (mix_oklab(self.card, colour, 0.18), Color::from_oklab([lab[0], lab[1] * k, lab[2] * k, 1.0]).alpha(colour.a))
    }

    /// The tile and the glyph of a page with no icon of its own, on Air in the dark.
    pub fn no_icon(&self) -> (Color, Color) {
        // A clear wash would show the Space through it: a grey of its own does not.
        let [light, a, b, ..] = mix_oklab(self.sidebar, self.foreground, 0.12).to_oklab();
        (Color::from_oklab([light, a * 0.25, b * 0.25, 1.0]), self.foreground.alpha(0.86))
    }

    /// How large the text of a role is now, in points.
    pub fn points(&self, text: Text) -> f32 {
        let f = &self.t.font;
        let at_default = match text {
            Text::Note => f.note,
            Text::Detail => f.detail,
            Text::Body => f.body,
            Text::Title => f.title,
            Text::Field => f.field,
            Text::Heading => f.heading,
        };
        at_default * f.scale
    }

    /// The height of what holds text, `at_default` at the Default text size: every row, field and
    /// bar with words in it. The compiler can't tell one that forgot; `text_fits_at_the_largest_size`
    /// (`crates/app/tests/ui_flows/text_size.rs`) reads every scene for it.
    pub fn tall(&self, at_default: f32) -> f32 {
        self.t.tall(at_default)
    }

    /// The size of a sign beside words. It grows half as much as they do, as a sign is seen and not
    /// read, and by whole points, to stay sharp.
    pub fn sign(&self, at_default: f32) -> f32 {
        at_default + (at_default * (self.t.font.scale - 1.0) * 0.5).round()
    }

    /// Text by what it is for, at `weight`, in the theme's `[font] family` (the system font when
    /// empty).
    pub fn font(&self, text: Text, weight: f32) -> TextStyle {
        self.fixed(self.points(text), weight)
    }

    /// Text at a size of its own, which the person's Text size does not change: a letter that is a
    /// picture, the one great title of a page, a page of the web (the docs, the site). A view that
    /// draws with it is in `FIXED` (lib.rs), with why.
    pub fn fixed(&self, size: f32, weight: f32) -> TextStyle {
        let t = TextStyle::new(size, weight);
        match self.family {
            Some(f) => t.family(f),
            None => t,
        }
    }

    pub fn body(&self) -> TextStyle {
        self.font(Text::Body, 450.0)
    }
    pub fn strong(&self) -> TextStyle {
        self.font(Text::Body, 600.0)
    }
    pub fn small(&self) -> TextStyle {
        self.font(Text::Note, 500.0)
    }
    pub fn label(&self) -> TextStyle {
        self.font(Text::Note, 650.0).tracking(0.06 * self.points(Text::Note))
    }
    pub fn big(&self) -> TextStyle {
        self.font(Text::Field, 500.0).tracking(-0.01 * self.points(Text::Field))
    }

    /// The colour of the window's frame, the sidebar's too, at the window's transparency (`0.0` to
    /// `0.65`), to lay over the blur. It keeps a strong floor of the Space's colour, 76% at Low,
    /// 57% at Medium and 38% at High, so the desktop shows through while each Space keeps its
    /// own colour and dark ink reads even over a vivid or dark wallpaper.
    pub fn frame_at(&self, transparency: f32) -> Color {
        let tint = mix_oklab(self.sidebar, self.wash, (transparency * 0.90).min(0.60));
        if self.deep {
            // Pale words over the desktop: a white wallpaper takes more covering than a dark one.
            return tint.alpha((1.0 - transparency * 0.50).clamp(0.67, 1.0));
        }
        tint.alpha((1.0 - transparency * 0.95).clamp(0.38, 1.0))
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
        ModeTone { ink: self.primary, fill: self.muted, border: self.border, row_fill: self.accent }
    }

    /// Semantic rose tone for destructive confirmations (Delete space) in the command bar.
    pub fn danger_tone(&self) -> ModeTone {
        self.danger_tone
    }
}

/// [`Look::ring`]. A Space with next to no colour has the theme's own calm blue.
fn ring(dark: bool, space: Color, ink: Color, calm: Color) -> Color {
    let lab = space.to_oklab();
    if dark {
        space
    } else if lab[1].hypot(lab[2]) < 0.04 {
        calm
    } else {
        mix_oklab(space, ink, 0.35)
    }
}

/// The theme's font family; none when it names none. Rune keeps each distinct name once, so editing
/// the theme back and forth does not grow memory.
fn family(name: &str) -> Option<rune::Family> {
    let name = name.trim();
    if name.is_empty() { None } else { rune::Family::try_intern(name) }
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
            let ink_cr = wcag_contrast(l.foreground, l.sidebar);
            let muted_cr = wcag_contrast(l.muted_foreground, l.sidebar);
            assert!(ink_cr >= 7.0, "{hex}: ink contrast {ink_cr:.2} < 7.0");
            assert!(muted_cr >= 4.5, "{hex}: muted contrast {muted_cr:.2} < 4.5");
            // Also verify the glass tint colour itself keeps >= 4.5:1 at every transparency level.
            for (_, g) in lointain_core::config::TRANSPARENCY {
                let tint = mix_oklab(l.sidebar, l.wash, (g * 1.15).min(0.85));
                let cr = wcag_contrast(l.muted_foreground, tint);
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
            for (on, bg) in [("page", l.background), ("card", l.card), ("picked row", crate::wcag::blend(l.selected, l.background)), ("picked row of a menu", crate::wcag::blend(l.selected, l.popover)), ("picked row of the sidebar", crate::wcag::blend(l.selected, l.sidebar))] {
                for (what, ink, least) in [("ink", l.foreground, 7.0), ("muted", l.muted_foreground, 4.5), ("quiet", l.quiet, 4.5)] {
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
            assert_eq!(l.card, Color::WHITE, "{grey}");
            assert!(chroma(l.background) < 0.0005, "{grey}: the page has a hue");
        }
        for hex in spaces(&air) {
            let l = Look::new(&air, &hex);
            assert_eq!(l.sheet, Color::WHITE, "{hex}: a website's sheet");
            assert!(l.background.to_oklab()[0] > l.sidebar.to_oklab()[0], "{hex}: the frame is lighter than the page on it");
            if chroma(l.space) < 0.06 {
                continue;
            }
            // Seen, the same hue as the Space, and still lighter than the frame around it.
            let (page, space) = (l.background.to_oklab(), l.space.to_oklab());
            let along = (page[1] * space[1] + page[2] * space[2]) / (chroma(l.background) * chroma(l.space));
            assert!(chroma(l.background) > 0.005 && along > 0.95, "{hex}: chroma {:.4}, hue {along:.2}", chroma(l.background));
            let frame = l.sidebar.to_oklab();
            let apart = (0..3).map(|c| (page[c] - frame[c]).powi(2)).sum::<f32>().sqrt();
            assert!(page[0] > frame[0] && apart > 0.02, "{hex}: the page merges with the sidebar");
        }
        let stone = Look::new(&air, air.space_color(5));
        assert!(chroma(stone.background) > 0.0005 && chroma(stone.background) < chroma(Look::new(&air, air.space_color(0)).background) * 0.5, "Stone gives less than Blue");
        let night = lointain_core::theme::night(&air);
        let l = Look::new(&night, night.space_color(0));
        assert_eq!((l.background, l.card), (paint(night.colors.background), paint(night.colors.card)), "a dark look keeps its own");
    }

    /// A card the colour of its page is only a thin line, and looks like nothing.
    #[test]
    fn a_card_stands_off_the_page_in_every_look() {
        let (air, dark) = (Theme::default_theme(), Theme::dark_theme());
        let night = lointain_core::theme::night(&air);
        for (name, t) in [("light", &air), ("dark", &dark), ("night", &night)] {
            for hex in spaces(t) {
                let l = Look::new(t, &hex);
                let step = l.card.to_oklab()[0] - l.background.to_oklab()[0];
                assert!(step > 0.015, "{name}, {hex}: a card is {step:.4} lighter than its page");
            }
        }
    }

    /// Two greys a hair apart, side by side, look like a mistake: each step of ink is seen from the next,
    /// on a page and on a card.
    #[test]
    fn each_step_of_ink_is_seen_from_the_next() {
        // As the screen mixes them, in sRGB.
        let drawn = |ink: Color, on: Color| {
            let mix = |i: f32, o: f32| rune::color::srgb_decode(rune::color::srgb_encode(i) * ink.a + rune::color::srgb_encode(o) * (1.0 - ink.a));
            Color { r: mix(ink.r, on.r), g: mix(ink.g, on.g), b: mix(ink.b, on.b), a: 1.0 }
        };
        let (air, dark) = (Theme::default_theme(), Theme::dark_theme());
        let night = lointain_core::theme::night(&air);
        for (name, t) in [("light", &air), ("dark", &dark), ("night", &night)] {
            // Private browsing has one colour, whatever the Space.
            for hex in if name == "night" { vec![t.space_color(0).to_string()] } else { spaces(t) } {
                let l = Look::new(t, &hex);
                assert_eq!(l.accent, l.secondary, "one grey, by two names");
                for (on, ground) in [("the page", l.background), ("a card", l.card)] {
                    let mut last = ("nothing", ground);
                    for (what, ink) in [("muted", l.muted), ("accent", l.accent), ("selected", l.selected), ("border", l.border), ("input", l.input)] {
                        let (a, b) = (drawn(ink, ground), last.1);
                        let step = (a.to_oklab()[0] - b.to_oklab()[0]).abs();
                        assert!(step > 0.012, "{name}, {hex}: {what} on {on} is {step:.4} from {}", last.0);
                        last = (what, a);
                    }
                }
            }
        }
    }

    #[test]
    fn the_page_blends_smoothly_from_one_space_to_another() {
        let air = Theme::default_theme();
        // A swipe, or a drag in the colour picker, asks for a look per colour on the way.
        for (from, to) in [("#8FB3E6", "#E2C27F"), ("#C8C8C8", "#8CCB9B"), ("#FF0000", "#00FFFF"), ("#B8B3A8", "#B9A3E3")] {
            let (a, b) = (color(from), color(to));
            let mut last: Option<[f32; 3]> = None;
            for i in 0..=100 {
                let page = Look::new(&air, &mix_oklab(a, b, i as f32 / 100.0).hex()).background.to_oklab();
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
            assert!((light(l.sidebar) - 0.316).abs() < 0.01 && (light(l.background) - 0.235).abs() < 0.01 && (light(l.card) - 0.29).abs() < 0.01, "{hex}");
            let mut grounds = vec![("frame", l.sidebar), ("page", l.background), ("card", l.card)];
            for (_, t) in lointain_core::config::TRANSPARENCY {
                grounds.extend(glass.map(|g| ("glass", crate::wcag::blend(l.frame_at(t), g))));
            }
            for (on, bg) in grounds {
                for (what, ink, least) in [("ink", l.foreground, 7.0), ("muted", l.muted_foreground, 4.5), ("quiet", l.quiet, 4.5), ("a dot", l.space, 3.0), ("the agent", l.command_tone().ink, 4.5)] {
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
            assert!((55.0..92.0).contains(&hue(l.sidebar)), "{hex}: {}", hue(l.sidebar));
        }
        for l in [&grey, &of("#000000"), &of("#FFFFFF")] {
            assert!([l.sidebar, l.background, l.card].iter().all(|c| chroma(*c) < 0.002));
        }
        assert!(chroma(stone.sidebar) > 0.016 && apart(stone.sidebar, grey.sidebar) > 0.016, "{}", chroma(stone.sidebar));
        assert!(apart(stone.seen(color("#B8B3A8")), grey.space) > 0.03, "a Stone folder beside a Grey one");
        // The others keep the hue that was picked.
        for (l, i) in [(&blue, 0), (&pink, 1), (&green, 2)] {
            assert!((hue(l.sidebar) - hue(color(dark.space_color(i)))).abs() < 6.0, "{i}");
        }
        let all = [&blue, &pink, &green, &sand, &lilac, &stone, &grey];
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert!(apart(a.sidebar, b.sidebar) > 0.016, "{} and {} look alike", a.space.hex(), b.space.hex());
            }
        }
    }

    /// Private browsing's frame is nearly black. No Space is close to it, not even one in its own
    /// violet, and dark Lilac is well over on the pink side of its marks.
    #[test]
    fn private_browsing_is_told_from_every_space_in_the_dark() {
        let dark = Theme::dark_theme();
        let night = lointain_core::theme::night(&dark);
        let private = Look::new(&night, night.space_color(0));
        assert!(!private.deep);
        for hex in spaces(&dark).iter().map(String::as_str).chain([night.space_color(0)]) {
            let l = Look::new(&dark, hex);
            assert!(apart(l.sidebar, private.sidebar) > 0.12 && apart(l.background, private.background) > 0.05, "{hex}");
        }
        let lilac = Look::new(&dark, dark.space_color(4));
        assert!(hue(lilac.sidebar) - hue(private.primary) > 15.0, "{} beside {}", hue(lilac.sidebar), hue(private.primary));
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
                    for (what, step) in [("frame", apart(l.sidebar, last.sidebar)), ("page", apart(l.background, last.background)), ("card", apart(l.card, last.card))] {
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
            assert!(apart(sheet, color("#121212")) < 0.10 && apart(sheet, l.sidebar) > 0.04, "{hex}: {}", apart(sheet, l.sidebar));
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
            let fresh = Look::build(theme, hex);
            assert_eq!((cached.dark, cached.deep), (fresh.dark, fresh.deep));
            assert_eq!(cached.sidebar, fresh.sidebar);
            assert_eq!(cached.card, fresh.card);
            assert_eq!(cached.foreground, fresh.foreground);
            assert_eq!(cached.muted_foreground, fresh.muted_foreground);
            assert_eq!(cached.border, fresh.border);
            assert_eq!(cached.primary, fresh.primary);
            assert_eq!(cached.background, fresh.background);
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

    /// Authoritative WCAG AA/AAA palette check across Air (light), Dark (`Theme::dark_theme()`),
    /// and Private Night (`theme::night(&air)`), covering all surfaces, mode tones, badges, and
    /// space colours so individual app views do not duplicate `Look` token contrast tests.
    #[test]
    fn all_looks_and_mode_tones_meet_wcag_aa_in_light_dark_and_private_night() {
        let air = Theme::default_theme();
        let dark = Theme::dark_theme();
        let night = lointain_core::theme::night(&air);
        let mut single_red = air.clone();
        single_red.spaces = vec!["#E04040".into()];

        for (label, theme) in [("air", &air), ("dark", &dark), ("private-night", &night), ("single-space", &single_red)] {
            let night_bg = Look::new(&night, night.space_color(0)).background;
            for hex in theme.spaces.iter().map(String::as_str).chain(["#000000", "#1B2A4A", "#F2A65A"]) {
                let l = Look::new(theme, hex);
                // Primary surfaces: main text must reach WCAG AAA (>= 7.0), muted text >= 4.5.
                for (surf_name, bg) in [
                    ("background", l.background),
                    ("card", l.card),
                    ("popover", l.popover),
                    ("sidebar", l.sidebar),
                ] {
                    let fg_cr = wcag_contrast(l.foreground, bg);
                    let muted_cr = wcag_contrast(l.muted_foreground, bg);
                    assert!(fg_cr >= 7.0, "{label}/{hex}/{surf_name}: foreground contrast {fg_cr:.2} < 7.0");
                    assert!(muted_cr >= 4.5, "{label}/{hex}/{surf_name}: muted_foreground contrast {muted_cr:.2} < 4.5");
                }
                // Tinted/hover/selected washes and notice action buttons: Air (light) and
                // single-space reach WCAG AAA >= 7.0 on every pair (matching the original
                // per-view guards); Dark and Private Night lift dark grounds with ink washes,
                // so their real measured floors are pinned explicitly per mode.
                let wash_min = |surf: &str| match (label, surf) {
                    ("air" | "single-space", _) => 7.0,
                    ("dark", "raised-on-sidebar") => 6.3, // measured 6.39 on dark/#8FB3E6
                    ("dark", "selected-on-card") => 6.6,  // measured 6.68 on dark/#8CCB9B
                    ("private-night", "raised-on-sidebar") => 5.6, // measured 5.68 on private-night/#B8A6FF
                    ("private-night", "accent-on-card") => 6.9,    // measured 6.91 on private-night/#B8A6FF
                    ("private-night", "selected-on-card") => 5.5,  // measured 5.54 on private-night/#B8A6FF
                    _ => 7.0,
                };
                for (surf_name, bg) in [
                    ("raised-on-sidebar", crate::wcag::blend(l.raised, l.sidebar)),
                    ("muted-on-card", crate::wcag::blend(l.muted, l.card)),
                    ("accent-on-card", crate::wcag::blend(l.accent, l.card)),
                    ("selected-on-card", crate::wcag::blend(l.selected, l.card)),
                    ("muted-on-sidebar", crate::wcag::blend(l.muted, l.sidebar)),
                ] {
                    let fg_cr = wcag_contrast(l.foreground, bg);
                    let muted_cr = wcag_contrast(l.muted_foreground, bg);
                    let min_fg = wash_min(surf_name);
                    assert!(fg_cr >= min_fg, "{label}/{hex}/{surf_name}: foreground contrast {fg_cr:.2} < {min_fg}");
                    assert!(muted_cr >= 4.5, "{label}/{hex}/{surf_name}: muted_foreground contrast {muted_cr:.2} < 4.5");
                }
                // Translucent `l.glass(...)` panels (hover preview, link status, confirm, toast)
                // blended over both a bright white web page and a dark/night page.
                for (surf_name, bg, min_fg) in [
                    ("glass-card-on-white", crate::wcag::blend(l.glass(l.card), Color::WHITE), 7.0),
                    ("glass-card-on-night", crate::wcag::blend(l.glass(l.card), night_bg), 7.0),
                    ("glass-popover-on-white", crate::wcag::blend(l.glass(l.popover), Color::WHITE), if label == "dark" { 6.5 } else { 7.0 }),
                    ("glass-popover-on-night", crate::wcag::blend(l.glass(l.popover), night_bg), 7.0),
                ] {
                    let fg_cr = wcag_contrast(l.foreground, bg);
                    let muted_cr = wcag_contrast(l.muted_foreground, bg);
                    assert!(fg_cr >= min_fg, "{label}/{hex}/{surf_name}: foreground contrast {fg_cr:.2} < {min_fg}");
                    assert!(muted_cr >= 4.5, "{label}/{hex}/{surf_name}: muted_foreground contrast {muted_cr:.2} < 4.5");
                }
                // Action button fill/text and failure icon readability (toast action button, hover,
                // and download failure icon >= 3.0 non-text UI contrast). Private Night always uses
                // its own palette accent rather than arbitrary user hex colours.
                if label != "private-night" || theme.spaces.iter().any(|s| s == hex) {
                    assert!(
                        wcag_contrast(l.primary_foreground, l.primary) >= 4.5,
                        "{label}/{hex}: primary button foreground vs fill < 4.5"
                    );
                }
                assert!(
                    wcag_contrast(l.on_fill(l.primary), l.primary) >= 4.5,
                    "{label}/{hex}: on_fill(primary) vs primary < 4.5"
                );
                for (surf_name, bg) in [("card", l.card), ("sidebar", l.sidebar)] {
                    assert!(
                        wcag_contrast(l.failed, bg) >= 3.0,
                        "{label}/{hex}/{surf_name}: failed icon contrast < 3.0"
                    );
                    assert!(
                        wcag_contrast(l.danger_ink, bg) >= 4.5,
                        "{label}/{hex}/{surf_name}: danger_ink contrast < 4.5"
                    );
                }
                // Query, Command, and Danger tones on card + pill + selected row.
                let (qt, ct, dt) = (l.query_tone(), l.command_tone(), l.danger_tone());
                for (name, tone) in [("query", qt), ("command", ct), ("danger", dt)] {
                    let cr_surface = wcag_contrast(tone.ink, l.card);
                    let cr_pill = wcag_contrast(tone.ink, crate::wcag::blend(tone.fill, l.card));
                    let cr_sub = wcag_contrast(l.muted_foreground, crate::wcag::blend(tone.row_fill, l.card));
                    assert!(cr_surface >= 4.5, "{label}/{hex}/{name}: ink vs card {cr_surface:.2} < 4.5");
                    assert!(cr_pill >= 4.5, "{label}/{hex}/{name}: ink vs pill {cr_pill:.2} < 4.5");
                    assert!(cr_sub >= 4.5, "{label}/{hex}/{name}: muted on row {cr_sub:.2} < 4.5");
                }
                // Distinct OKLab chroma separation between mode tones (in Dark Mode, `command`
                // intentionally adopts the Space's own hue, so it may sit near blue `query` or
                // rose `danger` depending on the Space's colour).
                let lab = |t: ModeTone| t.ink.to_oklab();
                let dist = |a: [f32; 4], b: [f32; 4]| (a[1] - b[1]).hypot(a[2] - b[2]);
                assert!(dist(lab(qt), lab(dt)) > 0.08, "{label}/{hex}: query vs danger too close");
                if label != "dark" {
                    assert!(dist(lab(qt), lab(ct)) > 0.08, "{label}/{hex}: query vs command too close");
                    assert!(dist(lab(ct), lab(dt)) > 0.08, "{label}/{hex}: command vs danger too close");
                }
            }
        }
        // Badge hues across the full 360° circle keep >= 4.5:1 against white text.
        let air_look = Look::new(&air, air.space_color(0));
        for n in 0..360 {
            let tile = air_look.badge(n);
            assert!(wcag_contrast(Color::WHITE, tile) >= 4.5, "badge({n}) vs white < 4.5");
        }
    }
}
