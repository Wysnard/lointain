//! Every colour Lointain draws with, worked out from a few inputs: [`derive`] takes the inputs of
//! `defaults/themes/air.toml`, whether it is light, dark or private browsing's night, and the one colour a
//! person picked for the Space. No finished colour is written anywhere, in the light or in the dark: each
//! is a rule here, and the rule is the same for the three.
//!
//! Three rules make nearly all of them:
//! - **A ground** (the page, a card, a menu) is the page's lightness and so much more. In the light that
//!   stops at white, so they are all white there; in the dark each stands off the one under it.
//! - **Words and signs** are as light as they must be to be read: each has a contrast, on the ground
//!   where it is hardest, and its lightness comes from that. So a dark one turns pale by itself.
//! - **A wash** (a lit row, a line) is the ink, thin. There are few of them, each a step you can see from
//!   the next: two greys a hair apart, side by side, look like a mistake.

use serde::Deserialize;

/// Linear red, green, blue, and alpha: what a colour is before it is written as a hex.
pub type Rgba = [f32; 4];

/// Which of the looks: the browser is light or dark as the person picked, and private browsing has a
/// night of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Light,
    Dark,
    /// Dark, and in the private colour whatever the Space.
    Night,
}

/// What everything is worked out from (`air.toml`).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Inputs {
    /// Private browsing's colour on Air, and in its own night.
    pub private: String,
    pub night_private: String,
    /// The website's sky, at its two ends.
    pub dawn: String,
    pub dusk: String,
    pub hues: Hues,
    pub light: Scheme,
    pub dark: Scheme,
    pub night: Scheme,
}

/// `[inputs.hues]`: the hues that mean something, in degrees of OKLCH. They are the same in every Space: Delete is
/// red in a green one too.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Hues {
    pub red: f32,
    pub amber: f32,
    pub green: f32,
    pub blue: f32,
    pub lilac: f32,
    pub rose: f32,
}

/// `[inputs.light]`, `[inputs.dark]` and `[inputs.night]`: what makes one another. Lightness goes from 0 (black) to 1 (white),
/// in OKLCH.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Scheme {
    /// How light a page is. Every card and menu follows.
    pub page: f32,
    /// How light the window's frame is, before the Space's colour is laid on it.
    pub frame: f32,
    /// That colour: how light it is made, how colourful at most, and how much of it the frame takes.
    pub wash: f32,
    pub most: f32,
    pub tint: f32,
    /// How much of the Space's hue the pages and cards take, for how light they are.
    pub hue: f32,
    /// The contrast of plain words, where they are hardest to read.
    pub ink: f32,
    /// The contrast of quieter words and of signs, as a share of the usual one.
    pub read: f32,
    /// How strong a thin wash of ink is.
    pub overlay: f32,
    /// How strong shadows are, and the lines around what floats.
    pub shadow: f32,
    pub edge: f32,
}

/// A line around an element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub width: f32,
    pub color: Rgba,
}

/// A drop shadow: how far down it falls (`y`), how soft it is (`blur`, 0 = none) and its colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shade {
    pub y: f32,
    pub blur: f32,
    pub color: Rgba,
}

/// Everything [`derive`] works out.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub colors: Colors,
    pub borders: Borders,
    pub shadows: Shadows,
    /// The Space's own colour as a dot or an icon, and as the wash the frame takes.
    pub space: Rgba,
    pub wash: Rgba,
}

/// A struct whose every field is one kind of value, with its names. The words over a name are what it is
/// for, in the docs too.
macro_rules! tokens {
    ($(#[$meta:meta])* $table:ident: $value:ty; $($(#[doc = $about:literal])+ $name:ident,)+) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $table {
            $($(#[doc = $about])+ pub $name: $value,)+
        }

        impl $table {
            /// Each with its name, in the order they are written.
            pub fn named(&self) -> Vec<(&'static str, &$value)> {
                vec![$((stringify!($name), &self.$name)),+]
            }

            pub fn get_mut(&mut self, name: &str) -> Option<&mut $value> {
                match name {
                    $(stringify!($name) => Some(&mut self.$name),)+
                    _ => None,
                }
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
    /// The lines around things.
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
    /// The nearer to what is under it a thing is, the shorter its shadow.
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
    /// Every colour Lointain draws with, by what it is for.
    Colors: Rgba;
    /// The window around the page.
    sidebar,
    /// What the frame lies over where the desktop shows through, in a picture of the window.
    frost,
    /// The sheet one of Lointain's own pages is on.
    background,
    /// The card a website lies on. It never takes the Space's colour.
    sheet,
    /// Cards, dialogs and the command bar: what lies on a page or over it.
    card,
    /// What floats: menus, popovers, tooltips.
    popover,
    /// What stands off a popover, or is held over the window.
    popover_high,
    /// Over the page while a dialog is open.
    scrim,
    /// The lighter hairline just inside the edge of a floating card.
    rim,
    /// What shadows are made of.
    shade,
    /// Words.
    foreground,
    /// Quieter words, and the icons beside them.
    muted_foreground,
    /// Times, hosts and counts. Reads on a lit row too.
    quiet,
    /// The first step of ink on a ground: a field, a chip, the track of a segmented control, a quiet box.
    muted,
    /// The next step: what is pointed at, and the row a list's keys are on.
    accent,
    /// The same step at rest: a button that is not the main one.
    secondary,
    /// The deepest step: what is on or picked.
    selected,
    /// Every line: around a card or a field, and between two rows.
    border,
    /// The edge of a control that is all edge, a checkbox, and the track of a switch that is off.
    input,
    /// What is raised off the window: the open tab, the picked half of a segmented control.
    raised,
    /// The same, less so: the address, a key's cap.
    raised_quiet,
    /// The one main action.
    primary,
    /// The words on it.
    primary_foreground,
    /// Searching the web, in the command bar.
    query,
    /// Running a command.
    command,
    /// Destroying something, in the command bar.
    danger,
    /// A control that is on, in a Space with no colour of its own to say so.
    calm,
    /// Red words, on a page, a card or a dialog.
    danger_ink,
    /// Behind red words.
    danger_fill,
    /// The button that destroys something.
    destructive,
    /// The same, pointed at.
    destructive_hover,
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
    /// Over the website, at dawn and at dusk.
    horizon,
    /// The haze at its top, and the dark at its foot.
    haze,
    /// Words and signs on a deep colour.
    on_dark,
    /// Words and signs on a pale colour.
    on_light,
}

// ---- The Space's colour -------------------------------------------------------------------------

/// A colour this strong gives its whole hue; a duller one less, so Stone gives less than Blue.
const CLEAR: f32 = 0.06;
/// The palest wash the light frame takes. A paler one, from a white or a yellow, would make the frame
/// lighter than the page on it.
const PALEST: f32 = 0.953;
/// A dot or an icon in the dark is at least this light.
const DOT: f32 = 0.68;
/// How the hues turn in the dark, from one to the other, straight from each pair to the next. A deep
/// yellow is olive, so yellows go to amber. A deep lilac is Private browsing's violet, so lilacs go
/// towards pink and violets hurry past. It only ever goes up, so no two colours meet or change places,
/// and one Space's colour blends into another's with no jump.
const TURNS: [(f32, f32); 9] =
    [(0.0, 0.0), (45.0, 45.0), (66.0, 57.0), (85.0, 71.0), (110.0, 88.0), (150.0, 150.0), (272.0, 266.0), (300.0, 315.0), (360.0, 360.0)];

/// The hue of the picked colour, on its way to a look.
struct Seed {
    /// Its direction in OKLab: 1 long for a clear colour, shorter for a dull one, 0 for a grey.
    way: [f32; 2],
    wash: [f32; 3],
}

impl Seed {
    /// `turned`: a Space's in the dark. Private browsing keeps the violet a Space turns from.
    fn of(picked: Rgba, s: &Scheme, light: bool, turned: bool) -> Seed {
        let [l, a, b] = to_oklab(picked);
        let chroma = a.hypot(b);
        if light {
            // Any typed colour becomes a pastel, its hue kept. A pale grey goes nearly white.
            let k = if chroma < 0.004 { 0.0 } else { (chroma / CLEAR).min(1.0) / chroma };
            let to = if chroma < 0.004 && l >= 0.80 { PALEST } else { s.wash };
            let c = (s.most / chroma.max(1e-4)).min(1.0);
            return Seed { way: [a * k, b * k], wash: [l.max(to).min(PALEST), a * c, b * c] };
        }
        // A colour with next to none, or nearly black, has no hue to go by: it comes in from nothing.
        let some = ((chroma - 0.002) / 0.006).clamp(0.0, 1.0) * ((l - 0.06) / 0.12).clamp(0.0, 1.0);
        let hue = b.atan2(a).to_degrees().rem_euclid(360.0);
        let hue = if turned { turn(hue) } else { hue }.to_radians();
        let chroma = warmer(chroma) * some;
        let k = (chroma / CLEAR).min(1.0);
        // A colour as loud as a pure red is a little stronger here too, or it would be a pink's twin.
        let c = chroma.min(s.most) + ((chroma - 0.12) / 0.10).clamp(0.0, 1.0) * 0.022;
        Seed { way: [hue.cos() * k, hue.sin() * k], wash: [s.wash, hue.cos() * c, hue.sin() * c] }
    }
}

/// A dull colour such as Stone needs more of its little colour to be told from a grey in the dark. A
/// clear one has enough.
fn warmer(chroma: f32) -> f32 {
    chroma * (1.0 + 0.9 * (1.0 - chroma / CLEAR).clamp(0.0, 1.0))
}

fn turn(hue: f32) -> f32 {
    let i = TURNS.iter().skip(1).position(|(to, _)| hue <= *to).unwrap_or(TURNS.len() - 2);
    let ((x0, y0), (x1, y1)) = (TURNS[i], TURNS[i + 1]);
    y0 + (hue - x0) / (x1 - x0) * (y1 - y0)
}

/// A colour light enough to be seen on Air's dark frame, its hue kept: the palette is already. A dull
/// one, Stone, is a little warmer too, so that its dot and its folder are not a grey's.
pub fn seen_in_the_dark(colour: Rgba) -> Rgba {
    let [light, a, b] = to_oklab(colour);
    let chroma = a.hypot(b);
    if light >= DOT && (chroma < 0.002 || chroma >= CLEAR) {
        return colour;
    }
    // A colour this light holds less of a deep blue or red: past it the hue would turn.
    let lifted = ((DOT - light) / 0.08).clamp(0.0, 1.0);
    let k = 1.0 + ((0.14 / chroma.max(1e-4)).min(1.0) - 1.0) * lifted;
    let k = k * warmer(chroma) / chroma.max(1e-4);
    with_alpha(from_oklab([light.max(DOT), a * k, b * k]), colour[3])
}

// ---- The rules ----------------------------------------------------------------------------------

/// Every colour of a look, for the Space whose colour is `picked`.
pub fn derive(inputs: &Inputs, mode: Mode, picked: Rgba) -> Palette {
    let light = mode == Mode::Light;
    let night = mode == Mode::Night;
    let s = match mode {
        Mode::Light => &inputs.light,
        Mode::Dark => &inputs.dark,
        Mode::Night => &inputs.night,
    };
    let h = &inputs.hues;
    let seed = Seed::of(picked, s, light, !night);

    // ---- Grounds
    let hue = s.hue;
    let ground = |more: f32| {
        let l = (s.page * (1.0 + more)).min(1.0);
        let c = hue * l;
        // White holds no colour, so a hint of one makes it a little darker, or it would not be seen.
        let l = if light { l - 2.0 * c * seed.way[0].hypot(seed.way[1]) } else { l };
        [l, c * seed.way[0], c * seed.way[1]]
    };
    let under = if light { 0.0 } else { hue * s.frame };
    let frame = mix([s.frame, under * seed.way[0], under * seed.way[1]], seed.wash, s.tint);
    let (page, card, popover) = (ground(0.0), ground(0.23), ground(0.37));

    // ---- Words and signs
    // Where they are hardest to read: the darkest ground in the light, the lightest in the dark. It is
    // the same in every Space, so the words are too.
    let frame_l = s.frame + (s.wash - s.frame) * s.tint;
    let card_l = (s.page * 1.37).min(1.0);
    let hardest = if light { frame_l.min(card_l) } else { frame_l.max(card_l) }.powi(3);
    let on_ground = |contrast: f32| if light { (hardest + 0.05) / contrast - 0.05 } else { (hardest + 0.05) * contrast - 0.05 };
    // A grey, a little cool. Private browsing's night has its violet in the words too.
    let words = |contrast: f32, strength: f32| {
        let l = on_ground(contrast).clamp(0.0, 1.0).cbrt();
        let (c, way) = if night { (0.045 * l * strength, seed.way) } else { (0.010 * strength, polar(286.0)) };
        from_oklab([l, c * way[0], c * way[1]])
    };
    // The paler a colour is, the less of it there is to have.
    let sign = |hue: f32, contrast: f32, strength: f32| at_luminance(on_ground(contrast * s.read), hue, strength);
    // White words on it reach this contrast.
    let solid = |hue: f32, contrast: f32, strength: f32| at_luminance(1.05 / contrast - 0.05, hue, strength);

    let ink = words(s.ink, if light { 0.0 } else { 0.3 });
    let (on_dark, on_light) = ([1.0; 4], from_oklab([0.115, 0.002, -0.006]));
    let accent = if night { picked } else { ink };
    let private_seed = read(if night { &inputs.night_private } else { &inputs.private });
    let private_hue = {
        let [_, a, b] = to_oklab(private_seed);
        b.atan2(a).to_degrees()
    };
    let private_ink = sign(private_hue, 6.0, 0.19);
    let danger_ink = sign(h.red, 5.4, RED);
    // Amber, and not an orange: a warning is not an error.
    let warn_ink = sign(h.amber, 5.4, RED);
    let good_ink = sign(h.green, 5.4, RED);

    // ---- Washes
    let wash = |strength: f32| with_alpha(ink, strength * s.overlay);
    // Behind a sign: the card with a little of it.
    let behind = |sign: Rgba| from_oklab(mix(card, to_oklab(sign), 0.12));
    let sky = |sign: Rgba| from_oklab(mix(page, to_oklab(sign), 0.075 * s.overlay));
    let shade = from_oklab([(s.page - 0.75).max(0.0), 0.0, if light { -0.043 } else { 0.0 }]);
    let (muted, lit, selected) = (wash(0.06), wash(0.10), wash(0.145));
    // Violet in private browsing's night, and darker than the ink: it takes more of it to be as clear.
    let line = with_alpha(accent, if night { 0.27 } else { 0.19 } * s.overlay);
    let dawn = read(if light { &inputs.dawn } else { &inputs.dusk });

    let colors = Colors {
        sidebar: from_oklab(frame),
        frost: from_oklab([s.page * 0.97, 0.0, 0.0]),
        background: from_oklab(page),
        // Lighter than the dark page a site is asked for, and darker than the frame, so that the card's
        // edge still shows. Private browsing's is its own page.
        sheet: from_oklab(if night { page } else { [(s.page * 1.13).min(1.0), 0.0, 0.0] }),
        card: from_oklab(card),
        popover: from_oklab(popover),
        popover_high: from_oklab(ground(0.515)),
        scrim: with_alpha(shade, 0.12 * s.shadow),
        rim: if light { with_alpha(on_dark, 0.55) } else { with_alpha(ink, 0.06) },
        shade,
        foreground: ink,
        muted_foreground: words(6.1 * s.read, 1.0),
        quiet: words(5.5 * s.read, 1.0),
        muted,
        accent: lit,
        secondary: lit,
        selected,
        border: line,
        input: wash(0.27),
        // On the frame, which has the Space's colour, white stands out. A dark one has no lighter ground
        // to give: there it is a step of ink.
        raised: if light { with_alpha(on_dark, 0.94) } else { selected },
        raised_quiet: if light { with_alpha(on_dark, 0.62) } else { muted },
        primary: accent,
        primary_foreground: if light { on_dark } else { on_light },
        query: sign(h.blue, 6.2, 0.18),
        command: match mode {
            Mode::Light => sign(h.lilac, 6.2, 0.18),
            // The Space's own colour: lilac would say private browsing, and there it would say nothing.
            Mode::Dark => {
                let l = on_ground(6.2 * s.read).clamp(0.0, 1.0).cbrt();
                from_oklab([l, 0.085 * seed.way[0], 0.085 * seed.way[1]])
            }
            Mode::Night => sign(h.amber, 6.2, 0.18),
        },
        danger: sign(h.rose, 6.2, 0.18),
        calm: sign(h.blue, 5.4, 0.04),
        danger_ink,
        danger_fill: behind(danger_ink),
        destructive: solid(h.red, 5.6, 0.16),
        destructive_hover: solid(h.red, 7.0, 0.16),
        failed: sign(h.red, 5.0, 0.17),
        warn_ink,
        warn_fill: behind(warn_ink),
        good_ink,
        good_fill: behind(good_ink),
        // Laid under words, so not as pale as the words of its own colour.
        private: if light || night { private_seed } else { sign(private_hue, 4.5, 0.19) },
        private_ink,
        file_archive: sign(h.amber, 4.8, 0.10),
        file_pdf: sign(h.red, 4.8, 0.13),
        file_text: sign(h.blue, 4.8, 0.08),
        file_data: sign(h.green, 4.8, 0.09),
        // Lilac would say private browsing in the dark.
        file_image: sign(if mode == Mode::Dark { h.rose } else { h.lilac }, 4.8, 0.10),
        sky: sky(sign(h.blue, 5.0, RED)),
        sky_low: sky(with_alpha(sign(h.amber, 1.5, 0.06), 1.0)),
        horizon: dawn,
        haze: if light { with_alpha(from_oklab(mix(to_oklab(dawn), [1.0, 0.0, 0.0], 0.6)), 0.6) } else { with_alpha(dawn, 0.33) },
        on_dark,
        on_light,
    };
    let edge = |width: f32, color: Rgba| Line { width, color };
    let float = edge(1.0, with_alpha(accent, s.edge));
    let fall = |y: f32, blur: f32, strength: f32| Shade { y, blur, color: with_alpha(shade, (strength * s.shadow).min(1.0)) };
    Palette {
        colors,
        borders: Borders {
            // Private browsing's page glows on its frame, where Air's lies on it.
            page: if night { edge(1.0, with_alpha(accent, 0.25)) } else { edge(0.0, line) },
            bar: float,
            notice: if night { float } else { edge(1.0, line) },
            float,
            active_tab: edge(0.0, line),
        },
        shadows: Shadows {
            page: if night { Shade { y: 0.0, blur: 28.0, color: with_alpha(accent, 0.13) } } else { fall(1.0, 6.0, 0.085) },
            bar: fall(18.0, 55.0, 0.15),
            active_tab: fall(1.0, 3.0, 0.085),
            notice: fall(0.0, 0.0, 0.0),
            control: fall(1.0, 3.0, 0.085),
            chip: fall(2.0, 10.0, 0.105),
            near: fall(2.0, 6.0, 0.07),
            lifted: fall(6.0, 14.0, 0.075),
            float: fall(9.0, 27.0, 0.13),
            dialog: fall(19.0, 54.0, 0.17),
        },
        space: if mode == Mode::Dark { seen_in_the_dark(picked) } else { picked },
        wash: from_oklab(seed.wash),
    }
}

/// How colourful a sign is.
const RED: f32 = 0.147;

/// The tile of a site with no icon, or a bar that stands for its page: white reads on it. `turn` goes round
/// the hues from 0 to 1, but for the violets, which would say private browsing.
pub fn badge(turn: f32) -> Rgba {
    at_luminance(1.05 / 5.8 - 0.05, 330.0 + turn.rem_euclid(1.0) * 290.0, 0.08)
}

// ---- Colour arithmetic --------------------------------------------------------------------------

fn polar(hue: f32) -> [f32; 2] {
    [hue.to_radians().cos(), hue.to_radians().sin()]
}

/// The colour of this hue whose luminance is `y`, `strength` colourful for a mid lightness, less for a
/// pale one, and never more than a screen can show.
fn at_luminance(y: f32, hue: f32, strength: f32) -> Rgba {
    let y = y.clamp(0.0, 1.0);
    let way = polar(hue);
    let mut l = y.cbrt();
    let mut out = [0.0; 4];
    for _ in 0..3 {
        let mut c = strength * (1.5 - l);
        while c > 0.004 && linear([l, c * way[0], c * way[1]]).iter().any(|v| !(-0.001..=1.001).contains(v)) {
            c -= 0.004;
        }
        out = from_oklab([l, c * way[0], c * way[1]]);
        l = (l * (y / luminance(out).max(1e-4)).cbrt()).clamp(0.0, 1.0);
    }
    out
}

pub fn luminance([r, g, b, _]: Rgba) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn with_alpha([r, g, b, _]: Rgba, a: f32) -> Rgba {
    [r, g, b, a]
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn to_oklab([r, g, b, _]: Rgba) -> [f32; 3] {
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn linear([l, a, b]: [f32; 3]) -> [f32; 3] {
    let x = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let y = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let z = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z,
        -1.268_438 * x + 2.609_757_4 * y - 0.341_319_4 * z,
        -0.004_196_086_3 * x - 0.703_418_6 * y + 1.707_614_7 * z,
    ]
}

fn from_oklab(lab: [f32; 3]) -> Rgba {
    // White itself, and not a hair under it: a website's sheet is compared with it.
    let [r, g, b] = linear(lab).map(|v| if v > 0.9999 { 1.0 } else { v.max(0.0) });
    [r, g, b, 1.0]
}

/// A checked hex as a colour. `Theme` checks each of the inputs when it reads them.
pub fn read(hex: &str) -> Rgba {
    let [r, g, b, a] = crate::theme::parse_hex(hex).unwrap_or([1.0, 0.0, 1.0, 1.0]);
    let decode = |c: f32| if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    [decode(r), decode(g), decode(b), a]
}

/// Red, green and blue as a screen takes them, in 0..=1, and alpha.
pub fn srgb([r, g, b, a]: Rgba) -> [f32; 4] {
    let encode = |c: f32| if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    [encode(r.clamp(0.0, 1.0)), encode(g.clamp(0.0, 1.0)), encode(b.clamp(0.0, 1.0)), a.clamp(0.0, 1.0)]
}

/// `#RRGGBB`, or `#RRGGBBAA` when it lets something through.
pub fn hex(c: Rgba) -> String {
    let [r, g, b, a] = srgb(c).map(|v| (v * 255.0).round() as u8);
    if a == 255 { format!("#{r:02X}{g:02X}{b:02X}") } else { format!("#{r:02X}{g:02X}{b:02X}{a:02X}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;

    fn assert_valid_rgba(c: Rgba, label: &str) {
        for (i, ch) in c.into_iter().enumerate() {
            assert!(ch.is_finite(), "{label}[{i}] is not finite: {ch}");
            assert!((0.0..=1.0).contains(&ch), "{label}[{i}] out of [0, 1]: {ch}");
        }
    }

    #[test]
    fn read_srgb_hex_roundtrip_and_invalid_fallback() {
        for sample in ["#000000", "#FFFFFF", "#3B7BE8", "#1BA39C", "#D6455080"] {
            let linear = read(sample);
            assert_valid_rgba(linear, sample);
            assert_eq!(hex(linear), sample);
        }
        // Invalid hex falls back to opaque magenta without panicking.
        assert_eq!(hex(read("not-a-hex")), "#FF00FF");
    }

    #[test]
    fn derive_produces_finite_in_range_tokens_for_all_modes_and_extreme_seeds() {
        let air = Theme::default_theme();
        let inputs = &air.inputs;
        let seeds = [
            read("#000000"),
            read("#FFFFFF"),
            read("#808080"),
            read("#FF0000"),
            read("#00FF00"),
            read("#0000FF"),
            read("#FFCC00"),
            read("#8B5CF6"),
            read("#6C6E74"),
        ];
        for mode in [Mode::Light, Mode::Dark, Mode::Night] {
            for (idx, seed) in seeds.into_iter().enumerate() {
                let p = derive(inputs, mode, seed);
                assert_valid_rgba(p.space, &format!("{mode:?}/{idx}/space"));
                assert_valid_rgba(p.wash, &format!("{mode:?}/{idx}/wash"));
                for (name, c) in p.colors.named() {
                    assert_valid_rgba(*c, &format!("{mode:?}/{idx}/color/{name}"));
                    assert!(!Colors::about(name).is_empty(), "color {name} has doc");
                }
                for (name, line) in p.borders.named() {
                    assert!(line.width.is_finite() && line.width >= 0.0, "{name} width");
                    assert_valid_rgba(line.color, &format!("{mode:?}/{idx}/border/{name}"));
                    assert!(!Borders::about(name).is_empty(), "border {name} has doc");
                }
                for (name, shade) in p.shadows.named() {
                    assert!(shade.y.is_finite() && shade.blur.is_finite() && shade.blur >= 0.0, "{name}");
                    assert_valid_rgba(shade.color, &format!("{mode:?}/{idx}/shadow/{name}"));
                    assert!(!Shadows::about(name).is_empty(), "shadow {name} has doc");
                }
            }
        }
    }

    #[test]
    fn dark_mode_command_color_clamps_negative_luminance_without_nan() {
        let mut inputs = Theme::default_theme().inputs;
        // Negative `on_ground(6.2 * read)` must clamp to L=0 (keeping seed chroma), not take
        // a negative cube root that zeroes out the blue channel to pure black.
        inputs.dark.read = -2.0;
        let p = derive(&inputs, Mode::Dark, read("#3B7BE8"));
        assert_valid_rgba(p.colors.command, "dark command negative read");
        assert_ne!(p.colors.command, [0.0, 0.0, 0.0, 1.0], "clamped L=0 keeps chroma instead of collapsing to black");

        // Excessively large `on_ground` must clamp to L=1 (keeping chroma tint), not blow out to pure white.
        inputs.dark.read = 10.0;
        let p2 = derive(&inputs, Mode::Dark, read("#3B7BE8"));
        assert_valid_rgba(p2.colors.command, "dark command huge read");
        assert_ne!(p2.colors.command, [1.0, 1.0, 1.0, 1.0], "clamped L=1 keeps chroma tint instead of blowing out to white");
    }

    #[test]
    fn on_light_and_on_dark_cover_all_srgb_colors_at_wcag_aa() {
        let contrast = |a: Rgba, b: Rgba| {
            let (la, lb) = (luminance(a), luminance(b));
            (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
        };
        let p = derive(&Theme::default_theme().inputs, Mode::Light, read("#3B7BE8"));
        assert!(contrast(p.colors.on_light, [1.0, 1.0, 1.0, 1.0]) >= 15.0, "on_light must be deeply dark ink");
        assert!(contrast(p.colors.on_dark, [0.0, 0.0, 0.0, 1.0]) >= 15.0, "on_dark must be bright ink");
        let mid_magenta = read("#C841AF");
        let best_mid = contrast(p.colors.on_light, mid_magenta).max(contrast(p.colors.on_dark, mid_magenta));
        assert!(best_mid >= 4.5, "worst-case mid-luminance #C841AF must reach WCAG AA: {best_mid:.3}");
        for r in (0..=255).step_by(51) {
            for g in (0..=255).step_by(51) {
                for b in (0..=255).step_by(51) {
                    let c = read(&format!("#{r:02X}{g:02X}{b:02X}"));
                    let best = contrast(p.colors.on_light, c).max(contrast(p.colors.on_dark, c));
                    assert!(best >= 4.5, "rgb({r},{g},{b}) best contrast {best:.3} < 4.5");
                }
            }
        }
    }

    #[test]
    fn seen_in_the_dark_lifts_dark_colors_and_badge_stays_high_contrast() {
        let deep_blue = read("#102050");
        let lifted = seen_in_the_dark(deep_blue);
        assert_valid_rgba(lifted, "lifted");
        assert!(luminance(lifted) > luminance(deep_blue), "dark seed must be lifted for dark frames");

        for step in 0..16 {
            let b = badge(step as f32 / 16.0);
            assert_valid_rgba(b, &format!("badge/{step}"));
            let white_contrast = (1.0 + 0.05) / (luminance(b) + 0.05);
            assert!(white_contrast >= 4.5, "badge {step} contrast with white is {white_contrast:.2}");
        }
    }

    #[test]
    fn tokens_get_mut_updates_named_slot_and_ignores_unknown() {
        let air = Theme::default_theme();
        let mut p = derive(&air.inputs, Mode::Light, read("#3B7BE8"));
        let custom = [0.2, 0.4, 0.6, 1.0];
        *p.colors.get_mut("sidebar").unwrap() = custom;
        assert_eq!(p.colors.sidebar, custom);
        assert!(p.colors.get_mut("nonexistent_color").is_none());
    }
}
