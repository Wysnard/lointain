//! How private browsing looks: the night frame, the marks in the sidebar, the start screen.
//! The rules (what is kept, what is forgotten) live in `State::open_private`/`end_private` and
//! `Browser::open_private`/`end_private`; this file only draws.
//!
//! `[private] look` in config.toml picks "night" (the default: its own dark frame whatever the
//! theme) or "theme" (the theme's colours with the private marks only). Cut: drop this file,
//! its three calls in view.rs, and `Action::NewPrivate`/`EndPrivate`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, Once, OnceLock};

use lointain_core::theme::Theme;
use rune::{Color, Cursor, El, ImageCache, Pixels, SurfaceFit, Transition, col, el, icon, row, spacer, text};

use crate::icons;
use crate::look::{Look, color};
use crate::state::{BarMode, State};

/// Desktop alpine dusk horizon height as a fraction of window width (`min(38vw, 47%)`).
pub const HORIZON_WIDTH_RATIO: f32 = 0.38;
/// Desktop alpine dusk upper cap as a fraction of card height (`min(38vw, 47%)`).
pub const HORIZON_MAX_CARD_RATIO: f32 = 0.47;
/// Narrow-window (`<= 670pt`) alpine dusk height as a fraction of card height (`40%`).
pub const HORIZON_NARROW_RATIO: f32 = 0.40;
/// Compact-height (`<= 600pt`, including `720x480`) alpine dusk height (`30%`).
pub const HORIZON_COMPACT_RATIO: f32 = 0.30;
/// CSS `filter: grayscale(1) contrast(1.14)` contrast multiplier applied in sRGB space.
pub const HORIZON_CONTRAST: f32 = 1.14;
/// Violet backdrop (`#7666B5`) blended with the grayscale Alps via W3C `luminosity` blend mode.
pub const HORIZON_BASE_RGB: [u8; 3] = [0x76, 0x66, 0xB5];
/// Opacity of the luminosity-blended Alps over `#7666B5` (`opacity: 0.72`).
pub const HORIZON_LUMINOSITY_OPACITY: f32 = 0.72;
/// Bottom-edge horizon opacity in Private Night (`opacity: 0.44`).
pub const HORIZON_DARK_OPACITY: f32 = 0.44;
/// Softer bottom-edge horizon opacity when `[private] look = "theme"` renders on a light theme.
pub const HORIZON_LIGHT_OPACITY: f32 = 0.22;
/// Top linear fade mask stop (`mask-image: linear-gradient(transparent, #000 95%)`).
pub const HORIZON_MASK_STOP: f32 = 0.95;

/// Computes the Private Night alpine dusk horizon band height in points, matching the approved
/// responsive breakpoints (`30%` on compact heights `<= 600pt`, `40%` on narrow widths `<= 670pt`,
/// and `min(38vw, 47%)` on desktop).
pub fn horizon_height(window_w: f32, window_h: f32, card_h: f32) -> f32 {
    if !window_w.is_finite() || !window_h.is_finite() || !card_h.is_finite() || window_w <= 0.0 || window_h <= 0.0 || card_h <= 0.0 {
        return 0.0;
    }
    let h = if window_h <= 600.0 {
        card_h * HORIZON_COMPACT_RATIO
    } else if window_w <= 670.0 {
        card_h * HORIZON_NARROW_RATIO
    } else {
        (window_w * HORIZON_WIDTH_RATIO).min(card_h * HORIZON_MAX_CARD_RATIO)
    };
    h.max(0.0)
}

/// Applies the approved Alpine Dusk pixel pipeline in-place in sRGB space:
/// `grayscale(1) contrast(1.14)` composited with W3C `mix-blend-mode: luminosity` at `opacity: 0.72`
/// over `#7666B5`, preserving each pixel's alpha channel.
pub fn apply_alpine_dusk(rgba: &mut [u8]) {
    const BASE_R: f32 = HORIZON_BASE_RGB[0] as f32 / 255.0;
    const BASE_G: f32 = HORIZON_BASE_RGB[1] as f32 / 255.0;
    const BASE_B: f32 = HORIZON_BASE_RGB[2] as f32 / 255.0;
    const BASE_LUM: f32 = 0.30 * BASE_R + 0.59 * BASE_G + 0.11 * BASE_B;
    const INV_ALPHA: f32 = 1.0 - HORIZON_LUMINOSITY_OPACITY;

    for px in rgba.chunks_exact_mut(4) {
        let r = f32::from(px[0]) / 255.0;
        let g = f32::from(px[1]) / 255.0;
        let b = f32::from(px[2]) / 255.0;
        let gray = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let lum = ((gray - 0.5) * HORIZON_CONTRAST + 0.5).clamp(0.0, 1.0);

        // W3C Compositing and Blending Level 1: SetLum(Cb, lum) + ClipColor.
        let d = lum - BASE_LUM;
        let mut cr = BASE_R + d;
        let mut cg = BASE_G + d;
        let mut cb = BASE_B + d;
        let min_c = cr.min(cg).min(cb);
        let max_c = cr.max(cg).max(cb);
        if min_c < 0.0 {
            let denom = lum - min_c;
            if denom > 1e-6 {
                let k = lum / denom;
                cr = lum + (cr - lum) * k;
                cg = lum + (cg - lum) * k;
                cb = lum + (cb - lum) * k;
            }
        }
        if max_c > 1.0 {
            let denom = max_c - lum;
            if denom > 1e-6 {
                let k = (1.0 - lum) / denom;
                cr = lum + (cr - lum) * k;
                cg = lum + (cg - lum) * k;
                cb = lum + (cb - lum) * k;
            }
        }

        let out_r = INV_ALPHA * BASE_R + HORIZON_LUMINOSITY_OPACITY * cr;
        let out_g = INV_ALPHA * BASE_G + HORIZON_LUMINOSITY_OPACITY * cg;
        let out_b = INV_ALPHA * BASE_B + HORIZON_LUMINOSITY_OPACITY * cb;

        px[0] = (out_r * 255.0).round().clamp(0.0, 255.0) as u8;
        px[1] = (out_g * 255.0).round().clamp(0.0, 255.0) as u8;
        px[2] = (out_b * 255.0).round().clamp(0.0, 255.0) as u8;
    }
}

struct HorizonLoader {
    pixels: Pixels,
    ready: Arc<(Mutex<bool>, Condvar)>,
    started: Once,
    triggered: AtomicBool,
}

impl HorizonLoader {
    fn new() -> Self {
        Self {
            pixels: Pixels::new(),
            ready: Arc::new((Mutex::new(false), Condvar::new())),
            started: Once::new(),
            triggered: AtomicBool::new(false),
        }
    }

    fn pixels(&self) -> &Pixels {
        &self.pixels
    }

    fn ensure_started(&self) {
        self.started.call_once(|| {
            self.triggered.store(true, Ordering::Release);
            let target = self.pixels.clone();
            let ready = Arc::clone(&self.ready);
            let spawned = std::thread::Builder::new()
                .name("lointain-private-horizon".into())
                .spawn(move || prepare_horizon_into(target, ready));
            if spawned.is_err() {
                mark_ready(&self.ready);
            }
        });
    }

    #[cfg(test)]
    fn ensure_started_gated(&self, gate: std::sync::mpsc::Receiver<()>) {
        self.started.call_once(|| {
            self.triggered.store(true, Ordering::Release);
            let target = self.pixels.clone();
            let ready = Arc::clone(&self.ready);
            let spawned = std::thread::Builder::new()
                .name("lointain-private-horizon-test".into())
                .spawn(move || {
                    if gate.recv().is_ok() {
                        prepare_horizon_into(target, ready);
                    } else {
                        mark_ready(&ready);
                    }
                });
            if spawned.is_err() {
                mark_ready(&self.ready);
            }
        });
    }

    fn wait_ready(&self) {
        let (lock, cv) = &*self.ready;
        let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
        while !*done {
            done = cv.wait(done).unwrap_or_else(|e| e.into_inner());
        }
    }

    #[cfg(test)]
    fn is_started(&self) -> bool {
        self.triggered.load(Ordering::Acquire)
    }
}

fn mark_ready(ready: &(Mutex<bool>, Condvar)) {
    let mut done = ready.0.lock().unwrap_or_else(|e| e.into_inner());
    if !*done {
        *done = true;
        ready.1.notify_all();
    }
}

struct ReadyGuard(Arc<(Mutex<bool>, Condvar)>);

impl Drop for ReadyGuard {
    fn drop(&mut self) {
        mark_ready(&self.0);
    }
}

/// Decodes the shared bundled `assets/start/alps.jpg`, applies the violet Alpine Dusk tone, and
/// publishes its mip chain off the UI thread, waking subscribed windows once via `Pixels::source`.
fn prepare_horizon_into(target: Pixels, ready: Arc<(Mutex<bool>, Condvar)>) {
    let mut guard = Some(ReadyGuard(Arc::clone(&ready)));
    let decode_cache = ImageCache::new(Arc::new(|| {}));
    let raw = decode_cache.load(crate::start::ALPS_JPG);
    if raw.wait().is_err() {
        return;
    }
    let Some((w, h, mut rgba)) = raw.to_rgba() else {
        return;
    };
    apply_alpine_dusk(&mut rgba);

    let mip_guard = guard.take().expect("ready guard held");
    let mip_cache = ImageCache::new(Arc::new(move || mark_ready(&mip_guard.0)));
    if mip_cache.try_rgba_into(&target, w, h, rgba).is_err() {
        mark_ready(&ready);
    }
}

fn global_horizon() -> &'static HorizonLoader {
    static HORIZON: OnceLock<HorizonLoader> = OnceLock::new();
    HORIZON.get_or_init(HorizonLoader::new)
}

/// Returns the Private Night alpine dusk pixel handle without blocking the UI thread.
///
/// Preparation starts lazily on the first Private start-screen display so normal browsing, Air
/// start, and Private browsing with open tabs pay zero startup or background cost. Completion wakes
/// only subscribed windows once via Rune's `Pixels::source` live lane, with zero idle polling.
///
/// Headless CLI tooling runs (`--snap`, `--tree`, `--scene`) wait synchronously so snapshots
/// remain deterministic regardless of decode timing.
pub fn horizon_pixels() -> &'static Pixels {
    let loader = global_horizon();
    loader.ensure_started();
    if rune::tooling::headless_run().is_some() {
        loader.wait_ready();
    }
    loader.pixels()
}

/// The night look: a frame darker than any bundled theme, with a cold violet cast and one
/// lavender accent, so a glance says "private" before any word does.
const NIGHT: &str = r##"
extends = "air"
name = "Private"
appearance = "dark"
spaces = ["#B8A6FF"]

[colors]
frame = "#0B0A10"
tint = 0.06
surface = "#1A1724"
ink = "#ECE8F6"
muted = "#C4BED9"
line = "#B8A6FF1F"
accent = "#B8A6FF"
page = "#12101A"
scrim = "#05040866"
query = "#7BB8FF"
command = "#E5B869"
danger = "#F28BA8"

[borders]
page = { width = 1.0, color = "#B8A6FF40" }
bar = { width = 1.0, color = "#B8A6FF33" }
notice = { width = 1.0, color = "#B8A6FF2E" }
active_tab = { width = 0.0, color = "" }

[shadows]
page = { y = 0.0, blur = 28.0, color = "#7C5CFF29" }
bar = { y = 24.0, blur = 60.0, color = "#000000A6" }
active_tab = { y = 1.0, blur = 4.0, color = "#00000059" }
notice = { y = 0.0, blur = 0.0, color = "#00000000" }
"##;

pub(crate) fn night(base: &Theme) -> Theme {
    static T: OnceLock<Theme> = OnceLock::new();
    let mut t = T.get_or_init(|| lointain_core::theme::parse(NIGHT).expect("the night look parses")).clone();
    // The person's layout, type and motion stay: only the colours go dark.
    t.layout = base.layout.clone();
    t.font = base.font.clone();
    t.motion = base.motion.clone();
    t.radius = base.radius.clone();
    t
}

/// Whether the night look is on (else the theme's own colours).
pub fn is_night(s: &State) -> bool {
    !s.config.private.look.eq_ignore_ascii_case("theme")
}

/// The look of the private space.
pub fn look(s: &State) -> Look {
    if is_night(s) {
        let t = night(&s.theme);
        let space = t.space_color(0).to_string();
        Look::new(&t, &space)
    } else {
        Look::new(&s.theme, s.b.current().color(&s.theme))
    }
}

/// The private mark's colour: the night accent, or a fixed lavender over a theme's colours.
pub fn mark(l: &Look) -> Color {
    if l.t.name == "Private" { l.accent } else { color("#8E74F0") }
}

/// The mark's colour for text and icons: on a light theme's own colours the lavender is too
/// pale to read, so it goes to a deep violet (the fills and edges keep the lavender).
pub fn mark_ink(l: &Look) -> Color {
    if l.t.name != "Private" && !l.dark { color("#4B32B8") } else { mark(l) }
}

/// The frame behind the private space: a faint violet dawn at the top, falling to the night.
pub fn frame(l: &Look) -> El {
    let m = mark(l);
    el().w_full().h_full().gradient(crate::look::mix_oklab(l.frame, m, if l.dark { 0.30 } else { 0.34 }), crate::look::mix_oklab(l.frame, m, 0.04))
}

/// The page card's edge in private browsing: a violet hairline you see from across the room.
pub fn page_edge(l: &Look) -> (f32, Color) {
    (1.5, mark(l).alpha(0.6))
}

/// And its glow, the same violet, soft.
pub fn page_glow(l: &Look) -> (f32, f32, Color) {
    (0.0, 30.0, mark(l).alpha(if l.dark { 0.30 } else { 0.22 }))
}

/// The sidebar's title in the private space: the mask, PRIVATE, and the way out.
pub fn title(s: &State, l: &Look) -> El {
    let sp = s.b.current();
    let n = sp.ordered().count();
    let m = mark(l);
    row()
        .key("private-title")
        .w_full()
        .h(34.0)
        .pl(10.0)
        .pr(5.0)
        .gap(7.0)
        .center_y()
        .radius(s.theme.radius.control + 2.0)
        .fill(m.alpha(0.13))
        .border(1.0, m.alpha(0.22))
        .child(icon(&icons::MASK, 15.0).color(mark_ink(l)))
        .child(text("PRIVATE").font(l.label()).color(mark_ink(l)))
        .child(text(match n { 0 => String::new(), 1 => "· 1 tab".into(), _ => format!("· {n} tabs") }).font(l.small()).color(l.ink.alpha(0.7)))
        .child(spacer())
        .child(end_button(s, l))
}

/// How long End waits for its second click, with several tabs open.
const ARMED: std::time::Duration = std::time::Duration::from_secs(3);

/// "End" / "End private browsing": closes every private page and forgets them. With more than
/// one tab, the first click asks ("Close 3?") and a second within three seconds ends it.
fn end_button(s: &State, l: &Look) -> El {
    let hint = s.keymap.hint("private.end");
    let sp = s.b.current();
    let n = sp.ordered().count();
    let armed = s.end_armed.is_some_and(|t| t.elapsed() < ARMED);
    // Short either way, so it fits the PRIVATE pill at any tab count.
    let label = if armed { format!("Close {}?", if n > 9 { "all".to_string() } else { n.to_string() }) } else { "End".to_string() };
    let ink = mark_ink(l);
    row()
        .key("private-end")
        .role("button")
        .label("End private browsing")
        .h(24.0)
        .px(9.0)
        .gap(5.0)
        .center_y()
        .radius(12.0)
        .border(1.0, mark(l).alpha(if armed { 0.9 } else { 0.45 }))
        .fill(mark(l).alpha(if armed { 0.22 } else { 0.0 }))
        .hover_fill(mark(l).alpha(0.16))
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            let n = s.b.current().ordered().count();
            if n > 1 && !s.end_armed.is_some_and(|t| t.elapsed() < ARMED) {
                s.end_armed = Some(std::time::Instant::now());
                tx.wake_after(ARMED);
                tx.animated();
            } else {
                s.run(lointain_core::commands::Action::EndPrivate, tx)
            }
        })
        .child(icon(&icons::CLOSE, 11.0).color(ink))
        .child(text(label).font(l.font(11.5, 650.0)).color(ink))
        .child(if hint.is_empty() { el() } else { text(hint).font(l.font(11.0, 600.0)).color(l.muted) })
}

/// The private space's dot in the spaces bar: the mask itself.
pub fn dot(l: &Look, current: bool) -> El {
    let m = mark(l);
    let r = row().size(18.0, 18.0).center().radius(9.0);
    // Away from it, the session is still open: a filled disc and a ring say so.
    if current { r.fill(m.alpha(0.22)).child(icon(&icons::MASK, 13.0).color(m)) } else { r.fill(m.alpha(if l.dark { 0.16 } else { 0.30 })).border(1.4, mark_ink(l).alpha(0.8)).child(icon(&icons::MASK, 12.0).color(mark_ink(l))) }
}

/// The private space with no page: Private Night Alpine Dusk — subtle violet Alps fading up from
/// the bottom, fixed centered hierarchy, command bar trigger, and a keyboard-accessible
/// "Who can see my activity?" disclosure that expands without shifting any controls.
pub fn start(s: &State, l: &Look, card: El, window_w: f32, window_h: f32, card_h: f32, reduced_motion: bool) -> El {
    start_with_horizon(s, l, card, window_w, window_h, card_h, reduced_motion, horizon_pixels)
}

fn start_with_horizon<'a>(
    s: &State,
    l: &Look,
    mut card: El,
    window_w: f32,
    window_h: f32,
    card_h: f32,
    reduced_motion: bool,
    pixels: impl FnOnce() -> &'a Pixels,
) -> El {
    let m = mark(l);
    let ink = mark_ink(l);
    let compact = window_h <= 600.0;
    let short = window_h <= 650.0;

    // Subtle bottom violet Alps fading up behind all foreground controls (inert, never blocks input).
    let h = horizon_height(window_w, window_h, card_h);
    if h > 0.0 {
        let inner_r = (s.theme.radius.page - 1.5).max(0.0);
        let opacity = if l.dark { HORIZON_DARK_OPACITY } else { HORIZON_LIGHT_OPACITY };
        card = card.child(
            el().key("private-horizon")
                .pin(Some(0.0), None, Some(0.0), Some(0.0))
                .h(h)
                .inert()
                .clip_fade_linear(0.0, h * HORIZON_MASK_STOP, 0.0, 0.0)
                .child(
                    el().key("private-horizon-image")
                        .w_full()
                        .h_full()
                        .corners([0.0, 0.0, inner_r, inner_r])
                        .pixels_fit(pixels(), SurfaceFit::Fill)
                        .opacity(opacity),
                ),
        );
    }

    let badge_size = if compact { 48.0 } else { 70.0 };
    let badge_icon = if compact { 26.0 } else { 36.0 };
    let badge = row()
        .key("private-badge")
        .transition(if reduced_motion { Transition::none() } else { Transition::scale(0.82).combined(Transition::opacity()) })
        .size(badge_size, badge_size)
        .center()
        .radius(badge_size * 0.5)
        .fill(m.alpha(if l.dark { 0.08 } else { 0.12 }))
        .border(1.0, m.alpha(if l.dark { 0.28 } else { 0.35 }))
        .shadow(0.0, 38.0, m.alpha(if l.dark { 0.13 } else { 0.18 }))
        .child(icon(&icons::MASK, badge_icon).color(ink));

    let heading = text("Private browsing")
        .key("private-heading")
        .role("heading")
        .font(l.font(if compact { 28.0 } else { 34.0 }, 350.0).tracking(-0.6).lh(if compact { 33.6 } else { 40.8 }))
        .color(l.ink)
        .mt(if compact { 10.0 } else { 18.0 })
        .mb(if compact { 7.0 } else { 10.0 });

    let subtitle = text("Private tabs stay out of your history.\nSign-ins are separate and clear when you end the session.")
        .key("private-subtitle")
        .font(l.body().lh(l.size * 1.55))
        .color(l.muted)
        .wrap()
        .align(rune::Align::Center)
        .max_w(440.0);

    let go_keys = s.keymap.hint("bar.open");
    let go_cap = if go_keys.is_empty() {
        el()
    } else {
        row()
            .h(22.0)
            .px(6.0)
            .center_y()
            .radius(5.0)
            .fill(l.wash(0.06))
            .border(1.0, l.line)
            .child(text(go_keys).font(l.font(11.0, 600.0)).color(l.muted))
    };

    let go = row()
        .key("private-go")
        .role("button")
        .label("Go anywhere, privately")
        .focusable(true)
        .press_on_return()
        .tab_always(true)
        .w_full()
        .max_w(360.0)
        .h(46.0)
        .px(14.0)
        .gap(11.0)
        .mt(if compact { 16.0 } else { 26.0 })
        .mb(if compact { 8.0 } else { 17.0 })
        .center_y()
        .radius(s.theme.radius.control + 5.0)
        .fill(if l.dark { Color::WHITE.alpha(0.055) } else { l.wash(0.06) })
        .border(1.0, m.alpha(if l.dark { 0.25 } else { 0.28 }))
        .shadow(3.0, 12.0, Color::BLACK.alpha(if l.dark { 0.08 } else { 0.05 }))
        .hover_fill(m.alpha(if l.dark { 0.11 } else { 0.10 }))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| s.open_bar(BarMode::NewTab, tx))
        .child(icon(&icons::SEARCH, 16.0).color(ink))
        .child(text("Go anywhere, privately").font(l.body()).color(l.ink))
        .child(spacer())
        .child(go_cap);

    let info_open = s.private_info_open;
    let downloads_note = text("Downloads stay on your Mac.")
        .key("private-downloads-note")
        .font(l.font(if compact { 11.5 } else { 12.0 }, 450.0))
        .color(l.muted)
        .align(rune::Align::Center);

    let details_btn = row()
        .key("private-details")
        .role("button")
        .label("Who can see my activity?")
        .expanded(info_open)
        .controls("private-extra")
        .focusable(true)
        .press_on_return()
        .tab_always(true)
        .h(27.0)
        .px(10.0)
        .gap(5.0)
        .mt(4.0)
        .mb(4.0)
        .center_y()
        .radius(s.theme.radius.control)
        .hover_fill(l.wash(0.05))
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            s.private_info_open = !s.private_info_open;
            if reduced_motion {
                tx.instant();
            } else {
                tx.animated();
            }
        })
        .child(text("Who can see my activity?").font(l.font(12.0, 500.0)).color(ink))
        .child(icon(if info_open { &icons::CHEVRON_UP } else { &icons::CHEVRON_DOWN }, 13.0).color(ink));

    // Out-of-flow disclosure card anchored below the trigger inside a zero-height slot so toggling
    // never moves the badge, heading, command bar button, or trigger button by even 1 pixel.
    let mut extra_anchor = col().key("private-extra-anchor").w_full().h(0.0).items_center();
    if info_open {
        let extra_card = col()
            .key("private-extra")
            .role("region")
            .label("Who can see my activity")
            .w_full()
            .max_w(320.0)
            .mt(4.0)
            .px(if short { 10.0 } else { 12.0 })
            .py(if short { 7.0 } else { 12.0 })
            .radius(10.0)
            .fill(l.page)
            .border(1.0, if l.dark { m.alpha(0.20) } else { l.line })
            .shadow(6.0, 18.0, Color::BLACK.alpha(if l.dark { 0.25 } else { 0.14 }))
            .transition(if reduced_motion { Transition::none() } else { Transition::opacity() })
            .child(
                text("Sites you visit can still identify you. Your network provider or employer may also see which sites you visit.")
                    .font(l.font(12.0, 450.0).lh(if short { 17.0 } else { 19.2 }))
                    .color(l.muted)
                    .wrap()
                    .align(rune::Align::Start)
                    .w_full(),
            );
        extra_anchor = extra_anchor.child(
            col()
                .key("private-extra-wrap")
                .pin(Some(0.0), Some(0.0), Some(0.0), None)
                .items_center()
                .child(extra_card),
        );
    }

    let note = col()
        .key("private-note")
        .w_full()
        .max_w(355.0)
        .items_center()
        .child(downloads_note)
        .child(details_btn)
        .child(extra_anchor);

    // Gentle upward optical lift: 6vh on desktop (`card_h * 0.06`), and 54pt on short windows
    // (`<= 650pt`, matching `@media(max-height:650px)`) so the expanded disclosure stays cleanly
    // inside the card above the bottom edge.
    let lift = if short {
        54.0
    } else if card_h.is_finite() && card_h > 0.0 {
        card_h * 0.06
    } else {
        0.0
    };

    card.child(
        col()
            .key("private-content")
            .w_full()
            .grow(1.0)
            .px(24.0)
            .pb(lift)
            .items_center()
            .justify_center()
            .child(
                col()
                    .key("private-article")
                    .w_full()
                    .max_w(460.0)
                    .items_center()
                    .child(badge)
                    .child(heading)
                    .child(subtitle)
                    .child(go)
                    .child(note),
            ),
    )
}

/// With the sidebar hidden, the top strip still says where you are and how to leave: the
/// mask, PRIVATE, the tab count and End.
pub fn strip_badge(s: &State, l: &Look) -> El {
    let m = mark(l);
    let sp = s.b.current();
    let n = sp.ordered().count();
    row()
        .key("private-strip")
        .ml(8.0)
        .mr(10.0)
        .h(28.0)
        .pl(9.0)
        .pr(3.0)
        .gap(7.0)
        .center_y()
        .radius(14.0)
        .fill(m.alpha(0.14))
        .border(1.0, m.alpha(0.25))
        .child(icon(&icons::MASK, 14.0).color(mark_ink(l)))
        .child(text("PRIVATE").font(l.label()).color(mark_ink(l)))
        .child(text(match n { 0 => String::new(), 1 => "· 1 tab".into(), _ => format!("· {n} tabs") }).font(l.small()).color(l.ink.alpha(0.7)))
        .child(end_button(s, l))
}

/// Outside the private space while a session is still open (sidebar hidden): a small pill in
/// the top strip says so and goes back to it.
pub fn away_badge(s: &State, l: &Look) -> El {
    let Some(p) = s.b.private_space().and_then(|p| s.b.space(p)) else { return el() };
    let n = p.ordered().count();
    let m = color("#8E74F0");
    row()
        .key("private-away")
        .role("button")
        .label("Back to private browsing")
        .ml(8.0)
        .mr(10.0)
        .h(26.0)
        .px(9.0)
        .gap(6.0)
        .center_y()
        .radius(13.0)
        .fill(m.alpha(0.14))
        .border(1.0, m.alpha(0.4))
        .hover_fill(m.alpha(0.24))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State| s.open_private())
        .child(icon(&icons::MASK, 13.0).color(if l.dark { m } else { color("#4B32B8") }))
        .child(text(match n { 0 => "Private".to_string(), 1 => "Private · 1 tab".into(), _ => format!("Private · {n} tabs") }).font(l.font(11.5, 650.0)).color(l.ink.alpha(0.8)))
}

/// The ending's own notice, in place of the plain one: the mask, "Private browsing ended",
/// and what went ("3 pages closed, nothing kept"). `None` for any other message.
pub fn ended_notice(s: &State, l: &Look, msg: &str) -> Option<El> {
    let rest = msg.strip_prefix("Private browsing ended")?;
    let detail = rest.trim_start_matches([':', '.', ' ']);
    let detail = if detail.is_empty() { "Nothing kept".to_string() } else { upper_first(detail) };
    let m = mark(l);
    Some(
        row()
            .key("notice")
            .role("status")
            .label(msg.to_string())
            .w_full()
            .padding(10.0)
            .gap(10.0)
            .center_y()
            .radius(s.theme.radius.control + 2.0)
            .fill(l.surface)
            .border(1.0, m.alpha(0.45))
            .shadow(0.0, 24.0, m.alpha(0.22))
            .transition(Transition::offset(0.0, 8.0).combined(Transition::opacity()))
            .child(row().size(30.0, 30.0).center().radius(15.0).fill(m.alpha(0.16)).child(icon(&icons::MASK, 16.0).color(m)))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(text("Private browsing ended").font(l.font(l.size - 0.5, 650.0)).color(l.ink))
                    .child(text(detail).font(l.small()).color(l.muted).wrap_anywhere().w_full()),
            ),
    )
}

fn upper_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// The ending's notice in the top strip, when the sidebar is hidden: the mask in its disc and
/// the same words, on one line.
pub fn ended_strip(l: &Look, msg: &str) -> Option<El> {
    let rest = msg.strip_prefix("Private browsing ended")?;
    let detail = rest.trim_start_matches([':', '.', ' ']);
    let m = mark(l);
    Some(
        row()
            .key("notice-strip")
            .h(28.0)
            .pl(4.0)
            .pr(12.0)
            .gap(8.0)
            .center_y()
            .radius(14.0)
            .fill(l.surface)
            .border(1.0, m.alpha(0.45))
            .transition(Transition::offset(0.0, -6.0).combined(Transition::opacity()))
            .child(row().size(20.0, 20.0).center().radius(10.0).fill(m.alpha(0.18)).child(icon(&icons::MASK, 12.0).color(m)))
            .child(text("Private browsing ended").font(l.font(l.size - 1.0, 650.0)).color(l.ink))
            .child(if detail.is_empty() { el() } else { text(format!("· {detail}")).font(l.small()).color(l.muted) }),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;
    use crate::state::State;
    use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

    fn rect_of<S: 'static>(rt: &Runtime<S>, key: &str) -> Option<[f32; 4]> {
        rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect)
    }

    fn info_of<S: 'static>(rt: &Runtime<S>, key: &str) -> Option<rune::ElementInfo> {
        rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting)
    }

    fn focused_key<S: 'static>(rt: &Runtime<S>) -> Option<String> {
        rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key)
    }

    fn texts_in_all<S: 'static>(rt: &Runtime<S>) -> Vec<String> {
        rt.elements().into_iter().filter(|e| !e.exiting).filter_map(|e| e.text).collect()
    }

    fn click_key(rt: &mut Runtime<State>, key: &str) {
        let r = rect_of(rt, key).unwrap_or_else(|| panic!("expected element {key:?}"));
        let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    fn send_key(rt: &mut Runtime<State>, key: Key, mods: Mods) {
        rt.key(KeyEvent { key, mods });
        rt.frame(1.0 / 60.0);
    }

    fn private_start_state(sidebar: bool, look_mode: &str) -> State {
        let mut s = State::demo();
        s.config.private.look = look_mode.into();
        s.b.open_private("Private");
        s.sidebar = sidebar;
        s.sidebar_shown = if sidebar { 1.0 } else { 0.0 };
        s.bar_inline = true;
        s
    }

    fn private_runtime(size: (f32, f32), sidebar: bool, look_mode: &str) -> Runtime<State> {
        let s = private_start_state(sidebar, look_mode);
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
        let mut rt = App::new(crate::spec()).headless_runtime(size, Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        rt
    }

    fn ui_perf_counts() -> (u64, u64) {
        crate::UI_PERF.with(|g| {
            let g = g.borrow();
            let p = g.as_ref().expect("UI_PERF must be populated by poll frames");
            (p.polls, p.redraws)
        })
    }

    #[test]
    fn horizon_height_matches_desktop_narrow_and_compact_breakpoints() {
        // Desktop (1320x860, card_h=844): min(38% * 1320 = 501.6, 47% * 844 = 396.68) = 396.68.
        assert!((horizon_height(1320.0, 860.0, 844.0) - 396.68).abs() < 0.05);
        // Narrow tall window (640x860, card_h=844): 40% of 844 = 337.6.
        assert!((horizon_height(640.0, 860.0, 844.0) - 337.6).abs() < 0.05);
        // Compact window (720x480, card_h=464): 30% of 464 = 139.2.
        assert!((horizon_height(720.0, 480.0, 464.0) - 139.2).abs() < 0.05);
        // Degenerate dimensions never produce NaN or negative values.
        assert_eq!(horizon_height(0.0, 860.0, 844.0), 0.0);
        assert_eq!(horizon_height(1320.0, 0.0, 844.0), 0.0);
        assert_eq!(horizon_height(1320.0, 860.0, -5.0), 0.0);
        assert_eq!(horizon_height(f32::NAN, 860.0, 844.0), 0.0);
    }

    #[test]
    fn alpine_dusk_pixel_math_produces_violet_luminosity_and_preserves_alpha() {
        // Dark, mid, and bright test pixels with distinct alpha values.
        let mut px = [
            20u8, 25, 30, 128, // dark shadow -> deep violet
            128, 128, 128, 200, // mid-gray -> near #7666B5 violet
            245, 220, 180, 255, // warm sunlit peak -> luminous lavender-violet
        ];
        apply_alpine_dusk(&mut px);
        // Alpha channels are untouched.
        assert_eq!([px[3], px[7], px[11]], [128, 200, 255]);
        // Every pixel stays in the cool violet hue family (B > R > G).
        for chunk in px.chunks_exact(4) {
            assert!(chunk[2] > chunk[0] && chunk[0] > chunk[1], "expected violet B > R > G, got {:?}", chunk);
        }
        // Brightness order is monotonically preserved (shadow < mid < peak).
        assert!(px[2] < px[6] && px[6] < px[10], "expected monotonic blue luminance: {:?}", [px[2], px[6], px[10]]);
    }

    #[test]
    fn bundled_alps_decodes_to_violet_dusk_at_full_resolution() {
        let loader = HorizonLoader::new();
        loader.ensure_started();
        loader.wait_ready();
        let px = loader.pixels();
        assert_eq!(px.size(), (1376, 768), "bundled alps.jpg must decode at full 1376x768 resolution");
        let (w, h, rgba) = px.to_rgba().expect("published private horizon pixels readable");
        assert_eq!((w, h), (1376, 768));
        // Average channel order across the violet dusk image must be B > R > G.
        let count = (rgba.len() / 4) as f64;
        let (sr, sg, sb) = rgba.chunks_exact(4).fold((0.0, 0.0, 0.0), |(r, g, b), c| {
            (r + f64::from(c[0]), g + f64::from(c[1]), b + f64::from(c[2]))
        });
        let (mr, mg, mb) = (sr / count, sg / count, sb / count);
        assert!(mb > mr && mr > mg, "expected dusk violet channel order B > R > G, got R={mr:.1} G={mg:.1} B={mb:.1}");
    }

    struct IsolatedPrivateState {
        app: State,
        loader: Arc<HorizonLoader>,
        gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    }

    fn isolated_private_view(s: &IsolatedPrivateState, cx: &mut rune::Cx<IsolatedPrivateState>) -> El {
        let (win_w, win_h) = cx.window_size();
        let l = crate::view::look(&s.app);
        let card = col()
            .key(crate::view::PAGE)
            .w_full()
            .h_full()
            .radius(s.app.theme.radius.page)
            .fill(l.page);
        if s.app.b.current().active.is_some() {
            return card;
        }
        if !s.app.b.in_private() {
            return card;
        }
        start_with_horizon(&s.app, &l, card, win_w, win_h, win_h, cx.system_reduced_motion(), || {
            let gate = s.gate.lock().unwrap().take();
            match gate {
                Some(rx) => s.loader.ensure_started_gated(rx),
                None => s.loader.ensure_started(),
            }
            s.loader.pixels()
        })
    }

    #[test]
    fn first_frame_does_not_block_and_wakes_once_when_private_horizon_completes() {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let loader = Arc::new(HorizonLoader::new());
        let state = IsolatedPrivateState {
            app: private_start_state(true, "night"),
            loader: Arc::clone(&loader),
            gate: Mutex::new(Some(rx)),
        };

        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_w = Arc::clone(&wakes);
        let mut rt = Runtime::new(state, isolated_private_view, (1320.0, 860.0), Env::new(true, 1.0));
        rt.set_live_waker(Arc::new(move || {
            wakes_w.fetch_add(1, Ordering::Relaxed);
        }));

        // Frame 0 renders immediately while decode is still gated (never blocks UI thread).
        rt.frame(0.0);
        assert!(loader.is_started(), "Private start must trigger lazy off-thread preparation");
        assert_eq!(loader.pixels().size(), (0, 0), "frame 0 must not block on JPEG decode");
        assert_eq!(rt.images.copies, 0);
        assert_eq!(wakes.load(Ordering::Relaxed), 0);
        assert!(!rt.live_pending());

        let horizon_before = rect_of(&rt, "private-horizon").expect("private-horizon laid out on frame 0");
        let go_before = rect_of(&rt, "private-go").expect("private-go laid out on frame 0");

        tx.send(()).unwrap();
        loader.wait_ready();

        assert_eq!(loader.pixels().size(), (1376, 768));
        assert_eq!(wakes.load(Ordering::Relaxed), 1, "completion must trigger exactly one live redraw wake");
        assert!(rt.live_pending());

        rt.frame(1.0 / 60.0);
        assert!(!rt.live_pending());
        assert!(rt.images.copies > 0, "private horizon image must upload to the image atlas");
        assert_eq!(rect_of(&rt, "private-horizon"), Some(horizon_before), "horizon rect must not shift");
        assert_eq!(rect_of(&rt, "private-go"), Some(go_before), "controls must not shift when image arrives");

        let copies_after = rt.images.copies;
        for _ in 0..120 {
            assert!(!rt.frame(1.0 / 120.0), "idle private start must not animate");
            assert!(!rt.live_pending());
        }
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        assert_eq!(rt.images.copies, copies_after);
    }

    #[test]
    fn normal_browsing_air_start_and_private_with_tab_never_start_private_horizon() {
        let check_no_work = |state: State, label: &str| {
            let loader = Arc::new(HorizonLoader::new());
            let isolated = IsolatedPrivateState {
                app: state,
                loader: Arc::clone(&loader),
                gate: Mutex::new(None),
            };
            let mut rt = Runtime::new(isolated, isolated_private_view, (1320.0, 860.0), Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(1.0 / 60.0);
            assert!(!loader.is_started(), "{label}: must never start private horizon preparation");
            assert_eq!(loader.pixels().size(), (0, 0));
            assert!(rect_of(&rt, "private-horizon").is_none());
        };

        // 1. Normal browsing with an open tab.
        check_no_work(State::demo(), "normal browsing");

        // 2. Empty non-private Air start screen.
        let mut air_empty = State::demo();
        if let Some(id) = air_empty.b.spaces.iter().find(|sp| sp.tabs.is_empty() && sp.pinned.is_empty()).map(|sp| sp.id) {
            let _ = air_empty.b.switch_space(id);
        }
        check_no_work(air_empty, "Air start screen");

        // 3. Private browsing with an open tab.
        let mut priv_tab = private_start_state(true, "night");
        let p = priv_tab.b.active_space;
        let _ = priv_tab.b.new_tab(p, "https://example.com/");
        check_no_work(priv_tab, "Private with open tab");
    }

    #[test]
    fn toggling_disclosure_moves_zero_controls_across_desktop_compact_and_collapsed_sidebar() {
        let keys = [
            "private-badge",
            "private-heading",
            "private-subtitle",
            "private-go",
            "private-downloads-note",
            "private-details",
            "private-horizon",
        ];

        for (size, sidebar) in [
            ((1320.0, 860.0), true),
            ((1320.0, 860.0), false),
            ((720.0, 480.0), true),
            ((720.0, 480.0), false),
        ] {
            let mut rt = private_runtime(size, sidebar, "night");
            let card = rect_of(&rt, crate::view::PAGE).expect("page card laid out");
            assert!(rect_of(&rt, "private-extra").is_none(), "disclosure starts collapsed");

            let before: Vec<(&str, [f32; 4])> = keys
                .iter()
                .map(|&k| (k, rect_of(&rt, k).unwrap_or_else(|| panic!("size={size:?} sidebar={sidebar}: missing {k}"))))
                .collect();

            // Horizon sits flush to the bottom of the page card inside the 1.5pt violet edge.
            let horizon = before.iter().find(|(k, _)| *k == "private-horizon").unwrap().1;
            assert!((horizon[1] + horizon[3] - (card[1] + card[3])).abs() <= 2.5, "horizon anchored to card bottom");

            // Expand disclosure via pointer click.
            click_key(&mut rt, "private-details");
            assert!(rt.state.private_info_open, "clicking trigger opens disclosure");
            assert_eq!(info_of(&rt, "private-details").and_then(|e| e.expanded), Some(true));

            let extra = rect_of(&rt, "private-extra").expect("expanded disclosure card laid out");
            // Expanded disclosure card must stay strictly inside the page card bounds with no clipping.
            assert!(
                extra[0] >= card[0] && extra[0] + extra[2] <= card[0] + card[2] + 0.5,
                "size={size:?} sidebar={sidebar}: disclosure {extra:?} horizontally outside card {card:?}"
            );
            assert!(
                extra[1] >= card[1] && extra[1] + extra[3] <= card[1] + card[3] + 0.5,
                "size={size:?} sidebar={sidebar}: disclosure {extra:?} vertically outside card {card:?}"
            );

            // ZERO layout shift on every foreground control and the horizon.
            for (k, r0) in &before {
                let r1 = rect_of(&rt, k).unwrap_or_else(|| panic!("missing {k} after expand"));
                for i in 0..4 {
                    assert!(
                        (r0[i] - r1[i]).abs() < 0.01,
                        "size={size:?} sidebar={sidebar}: {k} shifted on expand: before={r0:?} after={r1:?}"
                    );
                }
            }

            // Collapse again and verify controls stay locked in place.
            click_key(&mut rt, "private-details");
            assert!(!rt.state.private_info_open);
            assert_eq!(info_of(&rt, "private-details").and_then(|e| e.expanded), Some(false));
            assert!(rect_of(&rt, "private-extra").is_none());
            for (k, r0) in &before {
                let r2 = rect_of(&rt, k).unwrap();
                for i in 0..4 {
                    assert!(
                        (r0[i] - r2[i]).abs() < 0.01,
                        "size={size:?} sidebar={sidebar}: {k} shifted on collapse: before={r0:?} after={r2:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn disclosure_is_keyboard_accessible_via_tab_enter_space_and_escape() {
        let mut rt = private_runtime((1320.0, 860.0), true, "night");
        // Verify keyboard accessibility even with macOS Full Keyboard Access turned off.
        rt.set_full_keyboard_access(false);

        let details = info_of(&rt, "private-details").expect("details trigger exists");
        assert_eq!(details.role, "button");
        assert_eq!(details.expanded, Some(false));

        // Tab reaches private-go first, then private-details.
        send_key(&mut rt, Key::Tab, Mods::default());
        assert_eq!(focused_key(&rt).as_deref(), Some("private-go"));
        send_key(&mut rt, Key::Tab, Mods::default());
        assert_eq!(focused_key(&rt).as_deref(), Some("private-details"));

        // Enter expands the disclosure.
        send_key(&mut rt, Key::Enter, Mods::default());
        assert!(rt.state.private_info_open, "Enter must expand focused disclosure");
        assert!(rect_of(&rt, "private-extra").is_some());
        assert_eq!(info_of(&rt, "private-details").and_then(|e| e.expanded), Some(true));

        // Space collapses the disclosure.
        send_key(&mut rt, Key::Text(" ".into()), Mods::default());
        assert!(!rt.state.private_info_open, "Space must collapse focused disclosure");
        assert!(rect_of(&rt, "private-extra").is_none());
        assert_eq!(info_of(&rt, "private-details").and_then(|e| e.expanded), Some(false));

        // Re-open with Space, then Escape dismisses while focused.
        send_key(&mut rt, Key::Text(" ".into()), Mods::default());
        assert!(rt.state.private_info_open);
        send_key(&mut rt, Key::Escape, Mods::default());
        assert!(!rt.state.private_info_open, "Escape must dismiss expanded disclosure while focused");

        // Re-open via pointer and dismiss via Escape while unfocused.
        click_key(&mut rt, "private-details");
        assert!(rt.state.private_info_open);
        rt.update(|_, tx| tx.blur());
        rt.frame(1.0 / 60.0);
        send_key(&mut rt, Key::Escape, Mods::default());
        assert!(!rt.state.private_info_open, "Escape must dismiss expanded disclosure while unfocused");

        // Shift+Tab / Tab to private-go and Enter opens the real command bar.
        rt.update(|_, tx| tx.focus("private-go", true));
        rt.frame(1.0 / 60.0);
        send_key(&mut rt, Key::Enter, Mods::default());
        assert!(rt.state.bar.open, "Enter on focused Go anywhere, privately opens command bar");
    }

    #[test]
    fn disclosure_resets_on_bar_open_tab_open_space_switch_and_end_private() {
        let mut rt = private_runtime((1320.0, 860.0), true, "night");

        // 1. Opening command bar resets disclosure.
        click_key(&mut rt, "private-details");
        assert!(rt.state.private_info_open);
        click_key(&mut rt, "private-go");
        assert!(rt.state.bar.open);
        assert!(!rt.state.private_info_open, "opening bar must reset disclosure");
        send_key(&mut rt, Key::Escape, Mods::default());
        assert!(!rt.state.bar.open);

        // 2. Switching spaces resets disclosure.
        click_key(&mut rt, "private-details");
        assert!(rt.state.private_info_open);
        let personal = rt.state.b.spaces[0].id;
        rt.update(|s, _| s.switch_space(personal));
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.private_info_open, "switching space must reset disclosure");

        // 3. Returning to private and opening a tab resets disclosure.
        rt.update(|s, _| s.open_private());
        rt.frame(1.0 / 60.0);
        click_key(&mut rt, "private-details");
        assert!(rt.state.private_info_open);
        rt.update(|s, _| s.open_tab("https://example.com/"));
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.private_info_open, "opening a tab must reset disclosure");

        // 4. Ending private browsing resets disclosure.
        let mut rt2 = private_runtime((1320.0, 860.0), true, "night");
        click_key(&mut rt2, "private-details");
        assert!(rt2.state.private_info_open);
        rt2.update(|s, _| s.end_private());
        rt2.frame(1.0 / 60.0);
        assert!(!rt2.state.private_info_open, "ending private browsing must reset disclosure");
        assert!(rt2.state.b.private_space().is_none());
    }

    #[test]
    fn private_start_shows_no_history_or_recents_and_supports_theme_look() {
        // Seed normal browsing history so any accidental recents leak would be immediately visible.
        let rt = private_runtime((1320.0, 860.0), true, "night");
        assert!(!rt.state.history.is_empty(), "demo state has normal history");
        assert!(rect_of(&rt, "start-recents").is_none(), "private start must never render recents");
        assert!(rect_of(&rt, "start-horizon").is_none(), "private start must not mount Air start-horizon");
        let all_text = texts_in_all(&rt);
        assert!(all_text.iter().any(|t| t == "Private browsing"));
        assert!(all_text.iter().any(|t| t.contains("Downloads stay on your Mac.")));
        assert!(all_text.iter().any(|t| t == "Who can see my activity?"));
        assert!(
            all_text.iter().all(|t| !t.contains("Arc (web browser)") && !t.contains("Rust Programming Language")),
            "private start must never leak normal history titles: {all_text:?}"
        );

        // Private `[private] look = "theme"` renders with the user's light Air colours and the
        // softer lavender-dusk horizon while preserving all controls and End button.
        let mut rt_theme = private_runtime((1320.0, 860.0), true, "theme");
        assert!(!is_night(&rt_theme.state));
        assert!(rect_of(&rt_theme, "private-horizon").is_some());
        assert!(rect_of(&rt_theme, "private-end").is_some());
        click_key(&mut rt_theme, "private-details");
        assert!(rect_of(&rt_theme, "private-extra").is_some());
    }

    #[test]
    fn private_start_respects_reduced_motion_and_idles_with_zero_redraws_and_zero_wakes() {
        let s = private_start_state(true, "night");
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
        crate::UI_PERF.with(|g| *g.borrow_mut() = None);
        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_w = Arc::clone(&wakes);
        let mut rt = App::new(crate::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
        rt.set_system_reduced_motion(true);
        rt.set_live_waker(Arc::new(move || {
            wakes_w.fetch_add(1, Ordering::Relaxed);
        }));
        rt.frame(0.0);

        // Wait for the off-thread decode to publish and settle.
        global_horizon().wait_ready();
        for _ in 0..5 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(global_horizon().pixels().size(), (1376, 768));

        // Expanding disclosure under reduced motion lands immediately without lingering animation frames.
        click_key(&mut rt, "private-details");
        assert!(rt.state.private_info_open);
        assert!(rect_of(&rt, "private-extra").is_some());
        assert!(!rt.frame(1.0 / 60.0), "reduced motion must settle without animated travel frames");

        // 120 idle frames ask for zero poll redraws and zero live wakes.
        let (polls_before, redraws_before) = ui_perf_counts();
        let wakes_before = wakes.load(Ordering::Relaxed);
        for _ in 0..120 {
            assert!(!rt.frame(1.0 / 120.0), "idle private start must not animate");
            assert!(!rt.live_pending(), "idle private start must have no pending live wake");
        }
        let (polls_after, redraws_after) = ui_perf_counts();
        assert_eq!(polls_after - polls_before, 120, "all 120 idle frames must run poll");
        assert_eq!(redraws_after - redraws_before, 0, "idle private start must ask for zero poll redraws");
        assert_eq!(wakes.load(Ordering::Relaxed) - wakes_before, 0, "idle private start must trigger zero live wakes");
    }
}
