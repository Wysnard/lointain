//! Air Refined atmospheric start screen: bottom-anchored alpine horizon, misty over the light page
//! and moonlit over the dark one, keeping
//! the native Space title, "Go anywhere" command bar pill, the pages last visited in this Space
//! ([`State::recents`]) with the digits that open them, and all interactions.
//!
//! Cut: drop this file, `pub mod start;` in `lib.rs`, and the single call in `view::single_card`.

use crate::look::Text;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, Once, OnceLock};

use lointain_core::history::host_label;
use lointain_core::{TabId, duplicate, url};
use lointain_ui::labels::Dot;
use lointain_ui::result_row::ResultRow;
use rune::{Cursor, El, ImageCache, Key, KeyEvent, Pixels, SurfaceFit, Tx, col, el, icon, row, text};

use crate::history::site_glyph;
use crate::history_store::Recent;
use crate::icons;
use crate::look::Look;
use crate::state::{BarMode, State};

/// The alpine horizon behind the start screen.
pub(crate) const ALPS_JPG: &[u8] = include_bytes!("../assets/start/alps.jpg");

/// Height of the bottom-anchored horizon as a fraction of window width (`height: 29vw`).
pub const HORIZON_WIDTH_RATIO: f32 = 0.29;
/// Upper cap as a fraction of the page card height so short windows never let the horizon rise
/// over the upper half or crowd the Space title and controls.
pub const HORIZON_MAX_CARD_RATIO: f32 = 0.48;
/// CSS `filter: saturate(0.5)` saturation multiplier applied in sRGB space.
pub const HORIZON_SATURATION: f32 = 0.50;
/// Bottom-edge opacity (`opacity: 0.27`), ramping linearly from 0% at the top edge of the box.
pub const HORIZON_BOTTOM_OPACITY: f32 = 0.27;

/// How strong the moonlit landscape is at its bottom edge, on Air in the dark.
pub const NIGHT_OPACITY: f32 = 0.20;
/// How much of the Space's colour lies over it, like the light of the sky it is under.
const NIGHT_TINT: f32 = 0.035;
/// How far down its band the moonlit landscape is fully in, so the peaks stand clear of the fade.
const NIGHT_FADE: f32 = 0.62;

/// Computes the horizon band height in points: 29% of window width, capped at 48% of the card
/// height on short windows so the horizon stays anchored to the lower band.
pub fn horizon_height(window_w: f32, card_h: f32) -> f32 {
    if !window_w.is_finite() || !card_h.is_finite() || window_w <= 0.0 || card_h <= 0.0 {
        return 0.0;
    }
    (window_w * HORIZON_WIDTH_RATIO).min(card_h * HORIZON_MAX_CARD_RATIO).max(0.0)
}

/// Applies the CSS Filter Effects Level 1 `saturate(s)` matrix in sRGB space in-place, preserving
/// each pixel's alpha channel.
pub fn apply_saturation(rgba: &mut [u8], saturation: f32) {
    let s = if saturation.is_finite() { saturation.max(0.0) } else { 1.0 };
    let inv = 1.0 - s;
    for px in rgba.chunks_exact_mut(4) {
        let r = f32::from(px[0]);
        let g = f32::from(px[1]);
        let b = f32::from(px[2]);
        let lum = 0.213 * r + 0.715 * g + 0.072 * b;
        px[0] = (lum * inv + r * s).round().clamp(0.0, 255.0) as u8;
        px[1] = (lum * inv + g * s).round().clamp(0.0, 255.0) as u8;
        px[2] = (lum * inv + b * s).round().clamp(0.0, 255.0) as u8;
    }
}

/// Where the mountains of `alps.jpg` meet its sky, from left to right, in its own pixels. Traced by
/// hand: its clouds are the peach of the lit rock and its shadows the blue of the sky, so no colour
/// tells them apart. Another picture needs its own.
const RIDGE: [(f32, f32); 45] = [
    (0.0, 234.0), (40.0, 232.0), (80.0, 215.0), (110.0, 202.0), (150.0, 202.0), (190.0, 204.0), (230.0, 197.0), (270.0, 192.0), (320.0, 198.0),
    (370.0, 206.0), (385.0, 170.0), (400.0, 142.0), (420.0, 111.0), (445.0, 97.0), (470.0, 79.0), (500.0, 82.0), (522.0, 92.0), (545.0, 126.0),
    (575.0, 124.0), (605.0, 140.0), (620.0, 168.0), (632.0, 190.0), (650.0, 168.0), (672.0, 146.0), (697.0, 162.0), (714.0, 133.0), (735.0, 121.0),
    (760.0, 120.0), (790.0, 135.0), (806.0, 148.0), (829.0, 126.0), (836.0, 112.0), (850.0, 101.0), (880.0, 117.0), (920.0, 140.0), (960.0, 161.0),
    (1000.0, 185.0), (1040.0, 196.0), (1061.0, 191.0), (1090.0, 203.0), (1130.0, 222.0), (1170.0, 222.0), (1210.0, 235.0), (1250.0, 222.0), (1376.0, 214.0),
];
/// How wide the picture is that `RIDGE` was traced on.
const RIDGE_WIDTH: f32 = 1376.0;

/// The height of the ridge at each column of the picture, `width` pixels wide.
fn ridge(width: usize) -> Vec<f32> {
    let scale = width as f32 / RIDGE_WIDTH;
    (0..width)
        .map(|x| {
            let x = x as f32 / scale;
            let i = RIDGE.partition_point(|p| p.0 <= x).clamp(1, RIDGE.len() - 1);
            let ((x0, y0), (x1, y1)) = (RIDGE[i - 1], RIDGE[i]);
            (y0 + (y1 - y0) * (x - x0) / (x1 - x0)) * scale
        })
        .collect()
}

/// The same landscape at night, in place: white, as opaque as the moon would light it, so it takes
/// the hue of the page it lies on and every Space has its own. The sky, brighter than the rock by
/// day, goes dark, with a few stars in it.
pub fn moonlight(rgba: &mut [u8], width: usize) {
    let smooth = |v: f32, from: f32, to: f32| {
        let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let height = rgba.len() / 4 / width.max(1);
    let ridge = ridge(width);
    for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
        let y = (i / width) as f32 / height as f32;
        let [r, g, b] = [px[0], px[1], px[2]].map(|v| f32::from(v) / 255.0);
        let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        // The sky is what stands over the ridge, with an edge a brush wide.
        let sky = 1.0 - smooth((i / width) as f32 - ridge[i % width], -1.0, 3.0);
        // Grass and flowers near the eye are flat by moonlight.
        let near = smooth(y, 0.60, 0.95);
        let lit = smooth(lum, 0.30, 0.90) * (1.0 - 0.55 * near);
        let alpha = lit * (1.0 - sky) + 0.04 * sky;
        px[0] = 255;
        px[1] = 255;
        px[2] = 255;
        px[3] = (alpha * 255.0).round() as u8;
    }
    stars(rgba, width, height);
}

/// A few stars, always the same ones, where the sky is.
fn stars(rgba: &mut [u8], width: usize, height: usize) {
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 40) as usize
    };
    for _ in 0..240 {
        let (x, y, bright) = (next() % width.max(1), next() % (height * 2 / 5).max(1), 110 + next() % 145);
        let clear = |x: usize, y: usize| x + 1 < width && y + 1 < height && rgba[(y * width + x) * 4 + 3] < 16;
        if !(clear(x, y) && clear(x + 1, y) && clear(x, y + 1) && clear(x + 1, y + 1)) {
            continue;
        }
        for (dx, dy, share) in [(0, 0, 1.0), (1, 0, 0.45), (0, 1, 0.45)] {
            rgba[((y + dy) * width + x + dx) * 4 + 3] = (bright as f32 * share) as u8;
        }
    }
}

/// How a horizon's picture is changed once it is decoded, given its width.
type Tone = fn(&mut [u8], usize);

struct HorizonLoader {
    tone: Tone,
    pixels: Pixels,
    ready: Arc<(Mutex<bool>, Condvar)>,
    started: Once,
    triggered: AtomicBool,
}

impl HorizonLoader {
    fn new() -> Self {
        Self::toned(|rgba, _| apply_saturation(rgba, HORIZON_SATURATION))
    }

    fn toned(tone: Tone) -> Self {
        Self {
            tone,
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
            let tone = self.tone;
            let target = self.pixels.clone();
            let ready = Arc::clone(&self.ready);
            let spawned = std::thread::Builder::new()
                .name("lointain-start-horizon".into())
                .spawn(move || prepare_horizon_into(tone, target, ready));
            if spawned.is_err() {
                mark_ready(&self.ready);
            }
        });
    }

    #[cfg(test)]
    fn ensure_started_gated(&self, gate: std::sync::mpsc::Receiver<()>) {
        self.started.call_once(|| {
            self.triggered.store(true, Ordering::Release);
            let tone = self.tone;
            let target = self.pixels.clone();
            let ready = Arc::clone(&self.ready);
            let spawned = std::thread::Builder::new()
                .name("lointain-start-horizon-test".into())
                .spawn(move || {
                    if gate.recv().is_ok() {
                        prepare_horizon_into(tone, target, ready);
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

/// Releases any waiter on drop even if decoding fails, panics, or an image job is aborted.
struct ReadyGuard(Arc<(Mutex<bool>, Condvar)>);

impl Drop for ReadyGuard {
    fn drop(&mut self) {
        mark_ready(&self.0);
    }
}

/// Decodes, tones (`saturate(0.50)`, or `moonlight`), and submits mipmap generation into `target` off the UI
/// thread. When Rune's decoder worker finishes `try_rgba_into`, `target` publishes the mip chain
/// and calls `target.source.notify()` for a single one-shot live redraw on any window showing it.
fn prepare_horizon_into(tone: Tone, target: Pixels, ready: Arc<(Mutex<bool>, Condvar)>) {
    let mut guard = Some(ReadyGuard(Arc::clone(&ready)));
    let decode_cache = ImageCache::new(Arc::new(|| {}));
    let raw = decode_cache.load(ALPS_JPG);
    if raw.wait().is_err() {
        return;
    }
    let Some((w, h, mut rgba)) = raw.to_rgba() else {
        return;
    };
    tone(&mut rgba, w as usize);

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

/// Returns the alpine horizon pixel handle without blocking the UI thread.
///
/// Preparation starts lazily on the first Air start-screen display in the light (`night_pixels` in
/// the dark) so normal browsing and Private Night pay zero startup or background cost. Completion wakes only subscribed
/// windows once via Rune's `Pixels::source` live lane, with zero idle polling.
///
/// Headless CLI tooling runs (`--snap`, `--tree`, `--scene`) wait synchronously so snapshots
/// remain deterministic regardless of decode timing.
pub fn horizon_pixels() -> &'static Pixels {
    ready_pixels(global_horizon())
}

/// The same landscape by moonlight, for Air in the dark.
pub fn night_pixels() -> &'static Pixels {
    static NIGHT: OnceLock<HorizonLoader> = OnceLock::new();
    ready_pixels(NIGHT.get_or_init(|| HorizonLoader::toned(moonlight)))
}

fn ready_pixels(loader: &'static HorizonLoader) -> &'static Pixels {
    loader.ensure_started();
    if rune::tooling::headless_run().is_some() {
        loader.wait_ready();
    }
    loader.pixels()
}

/// Renders the normal-space start screen inside `card` (solid, in the page's colour, no glass).
pub fn view(s: &State, l: &Look, card: El, window_w: f32, card_h: f32) -> El {
    view_with_horizon(s, l, card, window_w, card_h, if l.deep { night_pixels } else { horizon_pixels })
}

/// The landscape along the bottom of a page `l` colours: `h` tall, `r` its lower corners.
pub(crate) fn landscape(l: &Look, key: &'static str, h: f32, r: f32) -> El {
    landscape_of(l, key, h, r, if l.deep { night_pixels() } else { horizon_pixels() })
}

fn landscape_of(l: &Look, key: &'static str, h: f32, r: f32, pixels: &Pixels) -> El {
    let (fade, opacity) = if l.deep { (h * NIGHT_FADE, NIGHT_OPACITY) } else { (h, HORIZON_BOTTOM_OPACITY) };
    el().key(key)
        .pin(Some(0.0), None, Some(0.0), Some(0.0))
        .h(h)
        .inert()
        .clip_fade_linear(0.0, fade, 0.0, 0.0)
        .child(el().key(format!("{key}-image")).w_full().h_full().corners([0.0, 0.0, r, r]).pixels_fit(pixels, SurfaceFit::Fill).opacity(opacity))
        .children(l.deep.then(|| el().absolute(0.0, 0.0).w_full().h_full().corners([0.0, 0.0, r, r]).fill(l.space.alpha(NIGHT_TINT))))
}

fn view_with_horizon<'a>(
    s: &State,
    l: &Look,
    mut card: El,
    window_w: f32,
    card_h: f32,
    pixels: impl FnOnce() -> &'a Pixels,
) -> El {
    // Bottom-anchored cover horizon sits behind all foreground controls and never intercepts input.
    let h = horizon_height(window_w, card_h);
    if h > 0.0 {
        card = card.child(landscape_of(l, "start-horizon", h, s.theme.radius.page, pixels()));
    }

    let quiet = l.muted_foreground;
    // Native foreground controls: Space dot, Space title, "Go anywhere" command bar pill, recents.
    let hint = row()
        .key("start-go")
        .gap(10.0)
        .center_y()
        .px(16.0)
        .h(l.tall(44.0))
        .radius(s.theme.radius.control + 4.0)
        .fill(l.muted)
        .hover_fill(l.accent)
        .cursor(Cursor::Pointer)
        .role("button")
        .label("Go anywhere")
        .focusable(true).press_on_return()
        .on_press(|s: &mut State, tx: &mut rune::Tx| s.open_bar(BarMode::NewTab, tx))
        .child(icon(&icons::SEARCH, 17.0).color(l.muted_foreground))
        .child(text("Go anywhere").font(l.body()).color(quiet))
        .child(el().w(40.0))
        .child(lointain_ui::sidebar::chord(l, &s.keymap().hint("bar.open")));
    // Gentle upward optical lift (up to 48pt padding-bottom -> 24pt center shift, matching the
    // approved reference's `-mt-12`) so the controls rest calmly above the lower mist.
    let lift = if card_h.is_finite() && card_h > 0.0 { (card_h * 0.06).min(48.0) } else { 0.0 };
    card.child(
        col()
            .key("start-content")
            .w_full()
            .grow(1.0)
            .px(24.0)
            .pb(lift)
            .items_center()
            .justify_center()
            .gap(22.0)
            .child(Dot::new(l, l.space).size(10.0).view())
            .child({
                let name = text(s.b.current().name.clone()).font(l.fixed(34.0, 300.0).tracking(-0.6)).color(l.foreground).max_w(480.0).truncate();
                // Each Space is its own cookie jar: say so where a Space is met, quietly.
                if s.b.in_private() {
                    name
                } else {
                    col()
                        .items_center()
                        .gap(8.0)
                        .child(name)
                        .child(text(format!("{} keeps its own logins", s.b.current().name)).key("start-logins").font(l.font(Text::Detail, 450.0)).color(quiet).max_w(480.0).truncate())
                }
            })
            .child(hint)
            .children(recents(s, l)),
    )
}

/// The key of the `n`th recent page, from 1.
fn recent_key(n: usize) -> String {
    format!("start-recent-{n}")
}

/// The tab of this Space that has `url` open.
fn open_here(s: &State, url: &str) -> Option<TabId> {
    duplicate::matching_open_tabs(&s.b, url).into_iter().find(|t| t.space == s.b.active_space).map(|t| t.id)
}

/// Goes to a recent page: to its tab when it is open in this Space, else in a new one.
fn go(s: &mut State, url: &str) {
    match open_here(s, url) {
        Some(tab) => s.select(tab),
        None => s.open_tab(url),
    }
}

/// 1 to 6, with nothing held, open the recent page that wears the number. ⌘1 to ⌘9 stay the
/// tabs': a Space can show this screen and have pins and kept links.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let m = ev.mods;
    let covered = s.bar.open || s.confirm.is_some() || s.tab_menu.is_some() || s.page_menu.is_some();
    if m.cmd || m.ctrl || m.alt || covered || s.b.current().active.is_some() || tx.text_focused() {
        return false;
    }
    let Key::Text(typed) = &ev.key else { return false };
    // On a layout whose digits need shift (AZERTY), by where the key sits.
    let digit = typed.parse().ok().or_else(|| crate::bar_numbers::physical_digit(tx).filter(|_| !m.shift));
    let Some(url) = digit.and_then(|n: usize| s.recents().get(n.checked_sub(1)?)).map(|r| r.url.clone()) else { return false };
    if !tx.key_repeat() {
        go(s, &url);
        tx.animated();
    }
    true
}

/// The pages last visited in this Space, in the command bar's rows. Nothing before the first one.
fn recents(s: &State, l: &Look) -> Option<El> {
    let line = |(n, r): (usize, &Recent)| {
        let host = url::host(&r.url).unwrap_or_default();
        let line = ResultRow::new(l, r.title.clone()).height(38.0);
        let note = open_here(s, &r.url).map(|_| "Switch to tab");
        let to = r.url.clone();
        line.face([line.lead(site_glyph(s, l, &host, 18.0)), line.words(&host_label(&r.url)), line.note(note), line.keys(&n.to_string())])
            .key(recent_key(n))
            .role("button")
            .label(r.title.clone())
            .shortcut_hint(n.to_string())
            .focusable(true)
            .press_on_return()
            .hover_fill(l.accent)
            .on_press(move |s: &mut State| go(s, &to))
    };
    let rows: Vec<El> = (1..).zip(s.recents()).map(line).collect();
    (!rows.is_empty()).then(|| col().key("start-recents").w_full().max_w(480.0).children(rows))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;
    use crate::state::State;
    use rune::{App, Env, Runtime};

    #[test]
    fn horizon_height_is_29_percent_of_window_width_and_caps_on_short_windows() {
        // Default desktop window: 29% of 1320 = 382.8 (< 48% of 844 = 405.12).
        assert!((horizon_height(1320.0, 844.0) - 382.8).abs() < 0.01);
        // Minimum window: 29% of 720 = 208.8 (< 48% of 464 = 222.72).
        assert!((horizon_height(720.0, 464.0) - 208.8).abs() < 0.01);
        // Wide short window: 29% of 1320 = 382.8, capped at 48% of 464 = 222.72.
        assert!((horizon_height(1320.0, 464.0) - 222.72).abs() < 0.01);
        // Degenerate dimensions never produce NaN or negative heights.
        assert_eq!(horizon_height(0.0, 800.0), 0.0);
        assert_eq!(horizon_height(1200.0, 0.0), 0.0);
        assert_eq!(horizon_height(f32::NAN, 800.0), 0.0);
        assert_eq!(horizon_height(1200.0, -10.0), 0.0);
    }

    #[test]
    fn saturation_matches_css_filter_spec_and_preserves_alpha() {
        // Pure red at saturate(0.5): lum = 0.213 * 255 = 54.315;
        // r' = 54.315*0.5 + 255*0.5 = 154.6575 -> 155, g'=b'= 27.1575 -> 27.
        let mut px = [255u8, 0, 0, 128, 120, 120, 120, 255];
        apply_saturation(&mut px, 0.5);
        assert_eq!(&px[0..4], &[155, 27, 27, 128]);
        // Neutral gray stays identical at any saturation.
        assert_eq!(&px[4..8], &[120, 120, 120, 255]);
    }

    fn mean_chroma(buf: &[u8]) -> f64 {
        buf.chunks_exact(4)
            .map(|c| {
                let max = c[0].max(c[1]).max(c[2]) as f64;
                let min = c[0].min(c[1]).min(c[2]) as f64;
                max - min
            })
            .sum::<f64>()
            / (buf.len() / 4) as f64
    }

    #[test]
    fn bundled_alps_decodes_to_expected_dimensions_and_reduces_chroma() {
        let loader = HorizonLoader::new();
        loader.ensure_started();
        loader.wait_ready();
        let px = loader.pixels();
        assert_eq!(px.size(), (1376, 768), "bundled alps JPEG must decode at full 1376x768 resolution");

        // Verify the actual published mipmapped pixels are desaturated to ~50% of the raw JPEG.
        let (pw, ph, published_rgba) = px.to_rgba().expect("published horizon pixels readable as RGBA");
        assert_eq!((pw, ph), (1376, 768));

        let cache = ImageCache::new(Arc::new(|| {}));
        let raw = cache.load(ALPS_JPG);
        assert_eq!(raw.wait(), Ok([1376, 768]));
        let (_, _, raw_rgba) = raw.to_rgba().unwrap();

        let raw_c = mean_chroma(&raw_rgba);
        let pub_c = mean_chroma(&published_rgba);
        assert!(raw_c > 20.0, "source image should have colour");
        assert!(
            (pub_c / raw_c - 0.5).abs() < 0.03,
            "expected ~50% chroma ratio in published pixels, got {:.3}",
            pub_c / raw_c
        );
    }

    fn empty_space_state(private: bool) -> State {
        let mut s = State::demo();
        if private {
            s.b.open_private("Private");
        } else if let Some(id) = s.b.spaces.iter().find(|sp| sp.tabs.is_empty() && sp.pinned.is_empty()).map(|sp| sp.id) {
            let _ = s.b.switch_space(id);
        }
        crate::scenes::start_visits(&mut s);
        s.bar_inline = true;
        s
    }

    fn start_runtime(size: (f32, f32), private: bool) -> Runtime<State> {
        let s = empty_space_state(private);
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

    fn rect_of<S: 'static>(rt: &Runtime<S>, key: &str) -> Option<[f32; 4]> {
        rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect)
    }

    fn click_point(rt: &mut Runtime<State>, x: f32, y: f32) {
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    struct IsolatedStartState {
        app: State,
        loader: Arc<HorizonLoader>,
        gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    }

    fn isolated_start_view(s: &IsolatedStartState, cx: &mut rune::Cx<IsolatedStartState>) -> El {
        let (win_w, win_h) = cx.window_size();
        let l = crate::view::look(&s.app);
        let card = col()
            .key(crate::view::PAGE)
            .w_full()
            .h_full()
            .radius(s.app.theme.radius.page)
            .fill(l.background);
        if s.app.b.current().active.is_some() {
            return card;
        }
        if s.app.b.in_private() {
            return crate::private::start(&s.app, &l, card, win_w, win_h, win_h, false);
        }
        view_with_horizon(&s.app, &l, card, win_w, win_h, || {
            let gate = s.gate.lock().unwrap().take();
            match gate {
                Some(rx) => s.loader.ensure_started_gated(rx),
                None => s.loader.ensure_started(),
            }
            s.loader.pixels()
        })
    }

    #[test]
    fn first_frame_does_not_block_and_wakes_once_when_horizon_completes() {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let loader = Arc::new(HorizonLoader::new());
        let state = IsolatedStartState {
            app: empty_space_state(false),
            loader: Arc::clone(&loader),
            gate: Mutex::new(Some(rx)),
        };

        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_w = Arc::clone(&wakes);
        let mut rt = Runtime::new(state, isolated_start_view, (1320.0, 860.0), Env::new(true, 1.0));
        rt.set_live_waker(Arc::new(move || {
            wakes_w.fetch_add(1, Ordering::Relaxed);
        }));

        // Frame 0 renders immediately while the background worker is still gated (never blocks).
        rt.frame(0.0);
        assert!(loader.is_started(), "Air start screen must trigger async horizon preparation");
        assert_eq!(loader.pixels().size(), (0, 0), "first frame must not block waiting for decode");
        assert_eq!(rt.images.copies, 0, "no texture uploaded before decode finishes");
        assert_eq!(wakes.load(Ordering::Relaxed), 0, "no live wake before pixels publish");
        assert!(!rt.live_pending());

        let horizon_before = rect_of(&rt, "start-horizon").expect("horizon container laid out on frame 0");
        let image_before = rect_of(&rt, "start-horizon-image").expect("horizon image box laid out on frame 0");

        // Release the background worker: decode + saturate + mip chain finish off-thread and
        // notify Rune once via `Pixels::source`.
        tx.send(()).unwrap();
        loader.wait_ready();

        assert_eq!(loader.pixels().size(), (1376, 768), "eventual horizon image must reach full resolution");
        assert_eq!(wakes.load(Ordering::Relaxed), 1, "completion must trigger exactly one live redraw wake");
        assert!(rt.live_pending(), "Rune runtime must have live_pending armed for the woken redraw");

        // The single woken redraw uploads and paints the mipmapped horizon with zero layout shift.
        rt.frame(1.0 / 60.0);
        assert!(!rt.live_pending(), "woken redraw must clear live_pending");
        assert!(rt.images.copies > 0, "eventual horizon image must upload to the image atlas");
        assert_eq!(rect_of(&rt, "start-horizon"), Some(horizon_before), "horizon layout must not shift");
        assert_eq!(rect_of(&rt, "start-horizon-image"), Some(image_before), "image rect must not shift");

        // Steady state: 120 idle frames ask for zero extra wakes, zero uploads, zero animations.
        let copies_after = rt.images.copies;
        for _ in 0..120 {
            assert!(!rt.frame(1.0 / 120.0), "idle start screen must not animate");
            assert!(!rt.live_pending(), "idle start screen must keep live_pending false");
        }
        assert_eq!(wakes.load(Ordering::Relaxed), 1, "idle start screen must trigger zero further live wakes");
        assert_eq!(rt.images.copies, copies_after, "idle start screen must not re-upload horizon pixels");
    }

    #[test]
    fn leaving_start_screen_before_completion_skips_wake_and_reuses_ready_image_on_return() {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let loader = Arc::new(HorizonLoader::new());
        let state = IsolatedStartState {
            app: empty_space_state(false),
            loader: Arc::clone(&loader),
            gate: Mutex::new(Some(rx)),
        };

        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_w = Arc::clone(&wakes);
        let mut rt = Runtime::new(state, isolated_start_view, (1320.0, 860.0), Env::new(true, 1.0));
        rt.set_live_waker(Arc::new(move || {
            wakes_w.fetch_add(1, Ordering::Relaxed);
        }));

        rt.frame(0.0);
        assert!(loader.is_started());
        assert_eq!(loader.pixels().size(), (0, 0));

        // User opens a tab before decode completes: start screen unmounts and finishes exiting.
        rt.update(|s, tx| {
            let sp = s.app.b.active_space;
            let _ = s.app.b.new_tab(sp, "https://example.com/");
            tx.settle();
        });
        rt.frame(1.0 / 60.0);
        assert!(
            !rt.elements().iter().any(|e| e.key.as_deref() == Some("start-horizon-image")),
            "opening a tab removes start-horizon-image from the scene"
        );

        // Completing while browsing must not wake the browsing window.
        tx.send(()).unwrap();
        loader.wait_ready();
        assert_eq!(loader.pixels().size(), (1376, 768));
        assert_eq!(wakes.load(Ordering::Relaxed), 0, "completion after leaving start screen must not wake browsing view");
        assert!(!rt.live_pending());

        // Returning to the empty space paints the already-ready image immediately.
        rt.update(|s, _| {
            if let Some(tab) = s.app.b.current().active {
                let _ = s.app.b.close_tab(tab);
            }
        });
        rt.frame(1.0 / 60.0);
        assert!(rect_of(&rt, "start-horizon").is_some());
        assert!(rt.images.copies > 0, "returning to start screen immediately paints the ready horizon");
    }

    #[test]
    fn normal_browsing_private_night_and_dark_theme_never_start_horizon_work() {
        let check_no_work = |state: State, label: &str| {
            let loader = Arc::new(HorizonLoader::new());
            let isolated = IsolatedStartState {
                app: state,
                loader: Arc::clone(&loader),
                gate: Mutex::new(None),
            };
            let mut rt = Runtime::new(isolated, isolated_start_view, (1320.0, 860.0), Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(1.0 / 60.0);
            assert!(!loader.is_started(), "{label}: must never start horizon preparation");
            assert_eq!(loader.pixels().size(), (0, 0), "{label}: horizon pixels must stay empty");
            assert!(rect_of(&rt, "start-horizon").is_none(), "{label}: must not mount start-horizon");
        };

        // 1. Normal browsing with an open active tab (`State::demo()`).
        check_no_work(State::demo(), "normal browsing");

        // 2. Private Night empty start screen.
        check_no_work(empty_space_state(true), "Private Night start");

        // 3. Degenerate zero-size viewport.
        let loader = Arc::new(HorizonLoader::new());
        let s = empty_space_state(false);
        let l = crate::view::look(&s);
        let _ = view_with_horizon(&s, &l, col(), 0.0, 0.0, || {
            loader.ensure_started();
            loader.pixels()
        });
        assert!(!loader.is_started(), "zero-size viewport must never start horizon preparation");
    }

    #[test]
    fn start_screen_horizon_is_bottom_anchored_clipped_and_absent_in_private_night() {
        for (size, expected_h) in [((1320.0, 860.0), 382.8f32), ((720.0, 480.0), 208.8), ((1320.0, 480.0), 222.72)] {
            let rt = start_runtime(size, false);
            let card = rect_of(&rt, crate::view::PAGE).expect("page card laid out");
            let horizon = rect_of(&rt, "start-horizon").expect("air start horizon laid out");
            let content = rect_of(&rt, "start-content").expect("start content laid out");
            // Anchored flush to left, right, and bottom of the page card.
            assert!((horizon[0] - card[0]).abs() < 0.5, "horizon left {horizon:?} vs card {card:?}");
            assert!((horizon[2] - card[2]).abs() < 0.5, "horizon width {horizon:?} vs card {card:?}");
            assert!(((horizon[1] + horizon[3]) - (card[1] + card[3])).abs() < 0.5, "horizon bottom {horizon:?} vs card {card:?}");
            assert!((horizon[3] - expected_h).abs() < 1.0, "size {size:?}: horizon height {} != expected {expected_h}", horizon[3]);
            // Content fills card and stays inside bounds.
            assert!(content[1] >= card[1] - 0.5 && content[1] + content[3] <= card[1] + card[3] + 0.5);
        }
        // Private Night keeps its own start screen with no alpine horizon.
        let priv_rt = start_runtime((1320.0, 860.0), true);
        assert!(rect_of(&priv_rt, "start-horizon").is_none(), "Private Night must not draw Air horizon");
        assert!(rect_of(&priv_rt, "private-badge").is_some(), "Private Night badge must remain");
    }

    #[test]
    fn start_screen_stays_idle_with_zero_redraws() {
        // Hidden sidebar still anchors the horizon flush to the full-width card bottom.
        let mut no_sb = empty_space_state(false);
        no_sb.sidebar = false;
        no_sb.sidebar_shown = 0.0;
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(no_sb));
        crate::UI_PERF.with(|g| *g.borrow_mut() = None);
        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_w = Arc::clone(&wakes);
        let mut no_sb_rt = App::new(crate::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
        no_sb_rt.set_live_waker(Arc::new(move || {
            wakes_w.fetch_add(1, Ordering::Relaxed);
        }));
        no_sb_rt.frame(0.0);
        let card = rect_of(&no_sb_rt, crate::view::PAGE).expect("page card laid out");
        let horizon = rect_of(&no_sb_rt, "start-horizon").expect("horizon laid out with hidden sidebar");
        assert!((horizon[2] - card[2]).abs() < 0.5, "horizon covers full card width with sidebar hidden");
        assert!(((horizon[1] + horizon[3]) - (card[1] + card[3])).abs() < 0.5, "horizon stays bottom-anchored");

        // Let the async horizon finish and consume its one-shot live redraw before measuring idle.
        global_horizon().wait_ready();
        for _ in 0..5 {
            no_sb_rt.frame(1.0 / 60.0);
        }
        assert_eq!(global_horizon().pixels().size(), (1376, 768), "global horizon must finish preparing");

        // Idle start screen genuinely runs poll on every frame and asks for zero redraws or live wakes.
        let (polls_before, redraws_before) = ui_perf_counts();
        let wakes_before = wakes.load(Ordering::Relaxed);
        for _ in 0..120 {
            assert!(!no_sb_rt.frame(1.0 / 120.0), "idle Air start screen must not animate");
            assert!(!no_sb_rt.live_pending(), "idle Air start screen must have no pending live wake");
        }
        let (polls_after, redraws_after) = ui_perf_counts();
        assert_eq!(polls_after - polls_before, 120, "all 120 idle frames must run poll");
        assert_eq!(redraws_after - redraws_before, 0, "idle Air start screen must ask for zero poll redraws");
        assert_eq!(wakes.load(Ordering::Relaxed) - wakes_before, 0, "idle Air start screen must trigger zero live wakes");

        // Negative check: a real change increments both polls and redraws, proving the gate cannot trivially pass.
        no_sb_rt.state.sidebar = true;
        no_sb_rt.frame(1.0 / 120.0);
        let (polls_mut, redraws_mut) = ui_perf_counts();
        assert_eq!(polls_mut - polls_after, 1, "mutation frame must run poll once");
        assert_eq!(redraws_mut - redraws_after, 1, "a real change must increment UI_PERF.redraws");
    }

    /// By night the landscape is its own picture: white, so it takes the Space's hue, with a dark
    /// sky that has stars in it, and none of Private browsing's violet.
    #[test]
    fn the_start_screen_has_a_moonlit_landscape_in_the_dark() {
        let mut s = empty_space_state(false);
        let _ = s.set_setting("pages.scheme", lointain_core::config_edit::TomlValue::Str("dark".into()));
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
        let mut rt = App::new(crate::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.state.theme.dark());
        assert!(rect_of(&rt, "start-horizon").is_some(), "the landscape is there in the dark too");
        assert!(rect_of(&rt, "private-horizon").is_none());
        // Once its picture is there, it asks for nothing more.
        let _ = night_pixels();
        while night_pixels().size() == (0, 0) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        for _ in 0..10 {
            rt.frame(1.0 / 60.0);
        }
        let (_, redraws) = ui_perf_counts();
        for _ in 0..120 {
            assert!(!rt.frame(1.0 / 120.0), "an idle dark start screen must not animate");
        }
        assert_eq!(ui_perf_counts().1, redraws);

        let loader = HorizonLoader::toned(moonlight);
        loader.ensure_started();
        loader.wait_ready();
        let (w, h, rgba) = loader.pixels().to_rgba().expect("the night picture is ready");
        assert_eq!((w, h), (1376, 768));
        assert!(rgba.chunks_exact(4).all(|p| p[0] == p[1] && p[1] == p[2]), "it has no hue of its own");
        let mean = |x: std::ops::Range<usize>, y: std::ops::Range<usize>| {
            let n = x.len() * y.len();
            y.flat_map(|y| x.clone().map(move |x| (y * w as usize + x) * 4 + 3)).map(|i| rgba[i] as f32).sum::<f32>() / n as f32
        };
        let (sky, peak, mist) = (mean(1100..1300, 150..210), mean(420..580, 140..240), mean(480..900, 370..390));
        assert!(sky < 30.0 && peak > sky * 2.5 && mist > sky * 2.5, "sky {sky:.0}, peak {peak:.0}, mist {mist:.0}");
        // Its brightest clouds go dark with the rest, and the rock right under them does not.
        let (clouds, shoulder) = (mean(880..1000, 30..90), mean(860..960, 170..200));
        assert!(clouds < 30.0 && shoulder > clouds * 2.5, "clouds {clouds:.0}, rock {shoulder:.0}");
    }

    #[test]
    fn start_screen_interactions_still_work_over_horizon() {
        // 1. Interactions work immediately on frame 0 while the horizon is still decoding (gated).
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let loader = Arc::new(HorizonLoader::new());
        let gated_state = IsolatedStartState {
            app: empty_space_state(false),
            loader: Arc::clone(&loader),
            gate: Mutex::new(Some(rx)),
        };
        let mut gated_rt = Runtime::new(gated_state, isolated_start_view, (1320.0, 860.0), Env::new(true, 1.0));
        gated_rt.frame(0.0);
        assert_eq!(loader.pixels().size(), (0, 0), "horizon is still pending on frame 0");
        let go0 = rect_of(&gated_rt, "start-go").expect("Go anywhere pill laid out before decode");
        assert!(go0[2] > 0.0 && go0[3] > 0.0);
        tx.send(()).unwrap();
        loader.wait_ready();

        // 2. Full AppSpec interactions work over the loaded horizon.
        let mut rt = start_runtime((1320.0, 860.0), false);
        global_horizon().wait_ready();
        rt.frame(1.0 / 60.0);
        // Clicking "Go anywhere" opens the command bar in NewTab mode.
        let go = rect_of(&rt, "start-go").expect("Go anywhere pill laid out");
        click_point(&mut rt, go[0] + go[2] * 0.5, go[1] + go[3] * 0.5);
        assert!(rt.state.bar.open, "clicking Go anywhere must open the command bar");
        // Close bar and verify a recent chip opens its tab.
        rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.bar.open, "Escape must dismiss the command bar");
        let recents = rect_of(&rt, "start-recents").expect("recents laid out");
        assert!(recents[2] > 0.0 && recents[3] > 0.0, "demo recents must be visible");
        // Click near the left chip inside recents.
        click_point(&mut rt, recents[0] + 40.0, recents[1] + recents[3] * 0.5);
        assert!(rt.state.b.current().active.is_some(), "clicking a recent chip must open a tab");
        assert!(rect_of(&rt, "start-horizon").is_none(), "opening a tab must hide the start screen horizon");
    }

    #[test]
    fn cold_start_first_frame_does_not_wait_for_jpeg_decode() {
        // Measure an isolated cold-start first frame against an isolated browsing first frame
        // using the real ALPS_JPG background preparation path (no gate).
        let browsing_loader = Arc::new(HorizonLoader::new());
        let browsing_state = IsolatedStartState {
            app: State::demo(),
            loader: Arc::clone(&browsing_loader),
            gate: Mutex::new(None),
        };
        let mut browsing_rt = Runtime::new(browsing_state, isolated_start_view, (1320.0, 860.0), Env::new(true, 1.0));
        let tb = std::time::Instant::now();
        browsing_rt.frame(0.0);
        let browsing_ms = tb.elapsed().as_secs_f64() * 1000.0;
        assert!(!browsing_loader.is_started(), "browsing must not start horizon preparation");

        let loader = Arc::new(HorizonLoader::new());
        let start_state = IsolatedStartState {
            app: empty_space_state(false),
            loader: Arc::clone(&loader),
            gate: Mutex::new(None),
        };
        let mut start_rt = Runtime::new(start_state, isolated_start_view, (1320.0, 860.0), Env::new(true, 1.0));
        let t0 = std::time::Instant::now();
        start_rt.frame(0.0);
        let first_frame_ms = t0.elapsed().as_secs_f64() * 1000.0;
        eprintln!("cold start first frame: {first_frame_ms:.2} ms vs browsing: {browsing_ms:.2} ms");
        assert!(loader.is_started(), "cold start must kick off background decode");
        assert!(
            first_frame_ms < 25.0,
            "cold Air start first frame took {first_frame_ms:.2} ms (must not block on synchronous decode)"
        );

        // Eventual image still finishes cleanly and uploads on the next frame.
        loader.wait_ready();
        assert_eq!(loader.pixels().size(), (1376, 768));
        start_rt.frame(1.0 / 60.0);
        assert!(start_rt.images.copies > 0, "eventual image must upload to the atlas");
    }
}
