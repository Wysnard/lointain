//! Swiping sideways on the sidebar to change Space, as in Arc.
//!
//! A two-finger trackpad swipe over the sidebar drags the Space's content (its title, pins, kept
//! and regular tabs) along with the fingers, and the neighbouring Space slides in beside it: its
//! name and its tabs, while the window's colour blends from one Space's toward the other's. Let go
//! past a third of the sidebar, or with a flick, and the neighbour becomes the active Space and
//! finishes sliding in; let go before that and the content springs back. There is nothing past
//! the first and last Space: the content gives a little and comes back (no wrapping).
//!
//! The first few points of a gesture decide its axis: mostly sideways takes the gesture (its
//! momentum included), mostly up and down hands it to the scroll view under the pointer, so the
//! tab list scrolls as before. A mouse that scrolls sideways (a tilt wheel, Shift + wheel) steps
//! one Space per notch with the same slide. Under Reduce motion nothing slides: a swipe past the
//! threshold switches at once.
//!
//! `[sidebar] swipe_spaces = false` (Settings → Sidebar, the bar's "Swipe between spaces", `lointain
//! config set sidebar.swipe_spaces false`) turns it off. Cut hint: delete this file, its `mod`
//! line, the `on_wheel` and `pane` calls in `view/sidebar.rs`, the `blend` call in `view::look`, the
//! `step` call in `lib.rs::poll`, and the setting.
//!
//! Idle cost: `step` and `blend` are one `Option` check each; nothing is built while no swipe runs.

use lointain_core::SpaceId;
use rune::{El, GesturePhase, Tx, WheelEvent, col, el, row, text};

use crate::look::Look;
use crate::state::State;

// ---- Tuning -------------------------------------------------------------------------------------

/// Travel (points) before a gesture's axis is decided: small, so the content moves with the
/// fingers from the start.
const DECIDE_PTS: f32 = 4.0;
/// Sideways must beat up-and-down by this factor to count as a swipe.
const AXIS_BIAS: f32 = 1.15;
/// Share of the sidebar's width past which letting go switches Space.
const COMMIT_SHARE: f32 = 0.30;
/// Fingers leaving at least this fast (points a second) in the swipe's direction are a flick:
/// it switches from a short swipe.
const FLICK_SPEED: f32 = 500.0;
/// The least travel a flick needs (so a tap of the trackpad never switches).
const FLICK_MIN_PTS: f32 = 20.0;
/// Seconds after the fingers lift during which a new gesture is the trackpad's coasting, not a
/// second swipe. macOS starts its momentum right after the lift, but Rune tells it apart only
/// when it arrives within 50 ms, and switching Space keeps the main thread longer than that:
/// the coasting then looked like a fresh swipe and switched a second Space.
const COAST_SECS: f64 = 0.35;
/// The settle's spring: how fast it turns (radians a second) and how much it is held back (1 is
/// just enough not to overshoot; a little less lands with the faintest give, as Arc does).
const SPRING_OMEGA: f32 = 21.0;
const SPRING_DAMPING: f32 = 0.88;
/// The fastest the fingers' speed carries into the settle (points a second).
const MAX_CARRY: f32 = 2600.0;
/// A settle is done when this close (points) and this slow (points a second), or this old.
const REST_PTS: f32 = 0.4;
const REST_SPEED: f32 = 12.0;
const SETTLE_MAX_SECS: f64 = 1.2;
/// How much the outgoing Space fades as it slides out (0 none, 1 gone at the far edge).
const FADE: f32 = 0.35;
/// How far (share of the width) a notch of a sideways mouse wheel starts the new Space off.
const NOTCH_SLIDE_SHARE: f32 = 0.35;
/// Colour blend steps across the width (a new `Look` per step, cached per pair).
const BLEND_STEPS: f32 = 16.0;
/// Most tabs the incoming Space shows while it slides in.
const GHOST_ROWS: usize = 14;

// ---- State --------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Gesture {
    /// No gesture over the sidebar.
    #[default]
    Idle,
    /// Fingers down, axis not decided yet: the travel so far.
    Undecided { x: f32, y: f32 },
    /// A sideways swipe the sidebar owns.
    Tracking,
    /// Up and down: handed to the scroll view under the pointer for the rest of the gesture.
    Declined,
    /// Fingers lifted after a swipe: the trackpad's coasting is swallowed until the next gesture.
    Coasting,
    /// A run that began within `COAST_SECS` of the lift: coasting Rune took for a new gesture,
    /// swallowed whole, to its end.
    Swallowing,
}

/// A running settle: the content springs from `from` to 0, setting off at `speed` (points a
/// second: the fingers' own, so the hand-off from the fingers to the spring does not jolt).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Settle {
    /// Clock at the first step (NaN until stamped).
    start: f64,
    from: f32,
    speed: f32,
}

/// `State::space_swipe`.
#[derive(Clone, Debug, Default)]
pub struct SpaceSwipe {
    gesture: Gesture,
    /// The fingers' travel since the swipe started (before the rubber band at the ends).
    pull: f32,
    /// Where the active Space's content is drawn, in points from its resting place.
    pub dx: f32,
    /// The Space drawn beside the content (on the side `dx` uncovers).
    pub toward: Option<SpaceId>,
    /// Which side of home `toward` belongs to (the sign of `dx` that uncovers it): a settle's
    /// faint overshoot past home never shows it on the wrong side.
    side: f32,
    /// The fingers' sideways speed (points a second), smoothed over the last few events.
    speed: f32,
    /// When the last sideways delta came (the event's time, seconds).
    last_at: Option<f64>,
    /// When the fingers last lifted from a swipe (the event's time, seconds).
    lifted_at: Option<f64>,
    settle: Option<Settle>,
}

impl SpaceSwipe {
    /// Whether anything is moving or held (a swipe under the fingers or a settle).
    pub fn is_active(&self) -> bool {
        self.dx != 0.0 || self.settle.is_some() || self.gesture == Gesture::Tracking
    }
}

// ---- Neighbours ---------------------------------------------------------------------------------

/// The Space beside the active one: `dir` -1 is the one before (to the left), +1 the one after.
/// None past either end: no wrapping, as in Arc.
pub fn neighbour(s: &State, dir: i8) -> Option<SpaceId> {
    let i = s.b.spaces.iter().position(|sp| sp.id == s.b.active_space)? as isize;
    let j = i + dir as isize;
    (j >= 0).then(|| s.b.spaces.get(j as usize)).flatten().map(|sp| sp.id)
}

/// The Space a content offset of `dx` uncovers: moved left (`dx < 0`) shows the next one.
fn uncovered(s: &State, dx: f32) -> Option<SpaceId> {
    if dx < 0.0 {
        neighbour(s, 1)
    } else if dx > 0.0 {
        neighbour(s, -1)
    } else {
        None
    }
}

/// The rubber band past an end: the content follows less and less, never past a third.
fn rubber(pull: f32, width: f32) -> f32 {
    let d = width / 3.0;
    let x = pull.abs();
    pull.signum() * (1.0 - 1.0 / (x * 0.55 / d + 1.0)) * d
}

fn width(s: &State) -> f32 {
    s.theme.layout.sidebar_width.max(1.0)
}

/// Whether a swipe may start now: on, and nothing else holds the pointer or the sidebar.
fn allowed(s: &State) -> bool {
    s.config.sidebar.swipe_spaces
        && s.drag.is_none()
        && !s.spaces_footer.is_reordering()
        && s.creating_space.is_none()
        && s.renaming.is_none()
        && !s.downloads_drawer.open
        && s.b.spaces.len() > 1
}

// ---- The gesture --------------------------------------------------------------------------------

/// The sidebar's `on_wheel`: true when the sidebar took the delta.
pub fn on_wheel(s: &mut State, ev: WheelEvent, reduced_motion: bool, tx: &mut Tx) -> bool {
    static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *TRACE.get_or_init(|| std::env::var_os("LOINTAIN_SWIPE_TRACE").is_some()) {
        eprintln!(
            "[swipe] {:?} dx={:.1} dy={:.1} precise={} momentum={} gesture={:?}",
            ev.phase, ev.dx, ev.dy, ev.precise, ev.momentum, s.space_swipe.gesture
        );
    }
    if ev.touch {
        return false;
    }
    if !ev.precise {
        return on_mouse_wheel(s, ev, reduced_motion, tx);
    }
    if ev.momentum {
        // Coasting after a swipe goes nowhere; after a declined gesture it is not ours.
        return s.space_swipe.gesture == Gesture::Coasting;
    }
    match s.space_swipe.gesture {
        Gesture::Swallowing => {
            if ev.phase == GesturePhase::Ended {
                s.space_swipe.gesture = Gesture::Idle;
            }
            return true;
        }
        // Momentum Rune did not recognise as such: still the last swipe's.
        Gesture::Coasting if coasting(&s.space_swipe, ev.time) => {
            if ev.phase == GesturePhase::Began {
                s.space_swipe.gesture = Gesture::Swallowing;
            }
            return true;
        }
        _ => {}
    }
    let fresh = if allowed(s) { Gesture::Undecided { x: 0.0, y: 0.0 } } else { Gesture::Declined };
    match ev.phase {
        GesturePhase::Began => s.space_swipe.gesture = fresh,
        GesturePhase::Ended => return end(s, ev.cancelled, ev.time, reduced_motion, tx),
        GesturePhase::Moved => {
            if matches!(s.space_swipe.gesture, Gesture::Idle | Gesture::Coasting) {
                // A precise wheel with no phases (or a gesture whose start we missed).
                s.space_swipe.gesture = fresh;
            }
        }
    }
    match s.space_swipe.gesture {
        Gesture::Undecided { x, y } => {
            let (x, y) = (x + ev.dx, y + ev.dy);
            if x.hypot(y) < DECIDE_PTS {
                s.space_swipe.gesture = Gesture::Undecided { x, y };
                s.space_swipe.last_at = ev.time;
                return true;
            }
            if x.abs() > y.abs() * AXIS_BIAS {
                start(s);
                s.space_swipe.last_at = ev.time;
                track(s, x, ev.time);
                tx.instant();
                return true;
            }
            s.space_swipe.gesture = Gesture::Declined;
            tx.release_wheel_owner();
            false
        }
        Gesture::Tracking => {
            track(s, ev.dx, ev.time);
            tx.instant();
            true
        }
        Gesture::Declined | Gesture::Idle | Gesture::Coasting | Gesture::Swallowing => false,
    }
}

/// Whether an event at `at` still belongs to the coasting after the last lift.
fn coasting(sw: &SpaceSwipe, at: Option<f64>) -> bool {
    matches!((sw.lifted_at, at), (Some(l), Some(t)) if t >= l && t - l < COAST_SECS)
}

/// Holds a swipe `pull` points along, fingers still down (scenes and tests).
pub fn pose(s: &mut State, pull: f32) {
    start(s);
    track(s, pull, None);
}

/// A swipe starts: grabbing a settle mid-way keeps the content where it is.
fn start(s: &mut State) {
    let sw = &mut s.space_swipe;
    sw.gesture = Gesture::Tracking;
    sw.settle = None;
    sw.pull = sw.dx;
    sw.speed = 0.0;
}

/// The fingers moved `d` points sideways, at `at` (the event's time, seconds).
fn track(s: &mut State, d: f32, at: Option<f64>) {
    let w = width(s);
    let pull = (s.space_swipe.pull + d).clamp(-w, w);
    let toward = uncovered(s, pull);
    let dx = if toward.is_some() { pull } else { rubber(pull, w) };
    let sw = &mut s.space_swipe;
    // Points a second, from the time between events (a trackpad sends 60 to 120 a second),
    // smoothed so one uneven event does not decide a flick.
    let dt = match (sw.last_at, at) {
        (Some(a), Some(b)) if b > a => ((b - a) as f32).clamp(1.0 / 240.0, 0.05),
        _ => 1.0 / 120.0,
    };
    sw.speed = sw.speed * 0.4 + (d / dt) * 0.6;
    sw.last_at = at.or(sw.last_at);
    sw.pull = pull;
    sw.side = pull.signum();
    sw.dx = dx;
    sw.toward = toward;
}

/// The fingers lifted: switch, or spring back.
fn end(s: &mut State, cancelled: bool, at: Option<f64>, reduced_motion: bool, tx: &mut Tx) -> bool {
    let sw = &s.space_swipe;
    match sw.gesture {
        Gesture::Tracking => {}
        Gesture::Undecided { .. } => {
            s.space_swipe.gesture = Gesture::Idle;
            return true;
        }
        _ => {
            s.space_swipe.gesture = Gesture::Idle;
            return false;
        }
    }
    let w = width(s);
    let dx = sw.dx;
    let speed = sw.speed;
    let flick = speed.abs() >= FLICK_SPEED && speed.signum() == dx.signum() && dx.abs() >= FLICK_MIN_PTS;
    let commit = !cancelled && sw.toward.is_some() && (dx.abs() >= w * COMMIT_SHARE || flick);
    s.space_swipe.gesture = Gesture::Coasting;
    s.space_swipe.lifted_at = at;
    if commit {
        let to = s.space_swipe.toward.expect("checked above");
        let from_space = s.b.active_space;
        s.switch_space(to);
        // The new Space's content stands where it was drawn beside the old one, and slides home.
        // It keeps the fingers' speed toward home, at least enough to land briskly.
        let entered = if dx < 0.0 { dx + w } else { dx - w };
        let carry = -entered.signum() * speed.abs().max(600.0);
        settle_from(s, if reduced_motion { 0.0 } else { entered }, carry, Some(from_space));
        tx.instant();
    } else {
        let toward = s.space_swipe.toward;
        settle_from(s, if reduced_motion { 0.0 } else { dx }, speed, toward);
        tx.instant();
    }
    true
}

fn settle_from(s: &mut State, from: f32, speed: f32, toward: Option<SpaceId>) {
    let sw = &mut s.space_swipe;
    sw.pull = 0.0;
    sw.speed = 0.0;
    sw.last_at = None;
    if from.abs() < 0.5 {
        sw.dx = 0.0;
        sw.toward = None;
        sw.settle = None;
    } else {
        sw.dx = from;
        sw.toward = toward;
        // Carried speed in proportion to the way left, so a fast flick near home lands
        // without overshooting it more than a point or two.
        let most = (from.abs() * SPRING_OMEGA * 1.3).min(MAX_CARRY);
        sw.side = from.signum();
        sw.settle = Some(Settle { start: f64::NAN, from, speed: speed.clamp(-most, most) });
    }
}

/// A mouse that scrolls sideways: a notch steps one Space, sliding in. Up and down is not ours.
fn on_mouse_wheel(s: &mut State, ev: WheelEvent, reduced_motion: bool, tx: &mut Tx) -> bool {
    if ev.dx == 0.0 || ev.dx.abs() <= ev.dy.abs() || !allowed(s) {
        return false;
    }
    if s.space_swipe.settle.is_some() {
        // One Space per slide: a held tilt wheel repeats faster than the eye follows.
        return true;
    }
    // Content moving left (the wheel's negative dx) brings the next Space, as the fingers do.
    let dir: i8 = if ev.dx < 0.0 { 1 } else { -1 };
    let Some(to) = neighbour(s, dir) else { return true };
    let from_space = s.b.active_space;
    s.switch_space(to);
    let w = width(s);
    let from = if reduced_motion { 0.0 } else { dir as f32 * w * NOTCH_SLIDE_SHARE };
    settle_from(s, from, 0.0, Some(from_space));
    tx.instant();
    true
}

/// Steps a running settle from the frame clock. True while the content moves.
pub fn step(s: &mut State, clock: f64) -> bool {
    let Some(st) = s.space_swipe.settle.as_mut() else { return false };
    if st.start.is_nan() {
        st.start = clock;
    }
    let age = clock - st.start;
    let (x, v) = spring(st.from, st.speed, age.max(0.0) as f32);
    let sw = &mut s.space_swipe;
    sw.dx = x;
    if (x.abs() < REST_PTS && v.abs() < REST_SPEED) || age >= SETTLE_MAX_SECS {
        sw.dx = 0.0;
        sw.toward = None;
        sw.settle = None;
    }
    true
}

/// Where a damped spring released at `x0` with speed `v0` is after `t` seconds, and its speed.
fn spring(x0: f32, v0: f32, t: f32) -> (f32, f32) {
    let (w, z) = (SPRING_OMEGA, SPRING_DAMPING);
    let wd = w * (1.0 - z * z).sqrt();
    let decay = (-z * w * t).exp();
    let b = (v0 + z * w * x0) / wd;
    let (sin, cos) = (wd * t).sin_cos();
    let x = decay * (x0 * cos + b * sin);
    let v = decay * ((b * wd - z * w * x0) * cos - (x0 * wd + z * w * b) * sin);
    (x, v)
}

// ---- Drawing ------------------------------------------------------------------------------------

/// The window's colour while a swipe shows two Spaces: the active one's blended toward the one
/// sliding in, as far as it is in. None when nothing slides, or either Space is private (the
/// night frame is not a colour to blend).
pub fn blend(s: &State) -> Option<String> {
    let sw = &s.space_swipe;
    let toward = sw.toward?;
    if sw.dx == 0.0 || sw.dx.signum() != sw.side || s.b.in_private() {
        return None;
    }
    let other = s.b.space(toward).filter(|sp| !sp.private)?;
    let p = (sw.dx.abs() / width(s)).clamp(0.0, 1.0);
    let p = (p * BLEND_STEPS).round() / BLEND_STEPS;
    if p == 0.0 {
        return None;
    }
    let a = crate::look::color(s.b.current().color(&s.theme));
    let b = crate::look::color(other.color(&s.theme));
    let c = crate::look::mix_oklab(a, b, p);
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Some(format!("#{:02X}{:02X}{:02X}", byte(c.r), byte(c.g), byte(c.b)))
}

/// Wraps the Space's own part of the sidebar: while a swipe runs it is drawn `dx` aside, fading a
/// little, with the Space it uncovers beside it. At rest the wrapper draws nothing of its own.
pub fn pane(s: &State, l: &Look, pane: El) -> El {
    let sw = &s.space_swipe;
    let mut area = col().key("space-pane-area").w_full().min_h(0.0).grow(1.0);
    if sw.dx == 0.0 {
        return area.child(pane);
    }
    let w = width(s);
    let p = (sw.dx.abs() / w).clamp(0.0, 1.0);
    area = area.child(pane.offset(sw.dx, 0.0).opacity(1.0 - p * FADE));
    if let Some(id) = sw.toward.filter(|_| sw.dx.signum() == sw.side) {
        // Content padded 10 on each side: one sidebar width apart leaves the usual 20 between.
        let x = if sw.dx < 0.0 { sw.dx + w } else { sw.dx - w };
        area = area.child(ghost(s, l, id, w - 20.0).absolute(x, 0.0).opacity(0.45 + p * 0.55));
    }
    area
}

/// The incoming Space as it slides in, laid out as the sidebar lays out a Space (title, pins, kept
/// tabs, the divider, New tab, the tab list) so nothing jumps when it lands. Drawn only, no
/// handlers: it becomes the real thing the moment the swipe lands.
fn ghost(s: &State, l: &Look, id: SpaceId, w: f32) -> El {
    use lointain_ui::sidebar as ui;
    let Some(sp) = s.b.space(id) else { return el() };
    let colour = crate::look::color(sp.color(&s.theme));
    let dot_ring = if l.dark { colour.alpha(0.0) } else { crate::look::mix_oklab(colour, l.ink, 0.34) };
    // As `space_title` draws it.
    let name = row()
        .grow(1.0)
        .min_w(0.0)
        .h(22.0)
        .px(3.0)
        .center_y()
        .child(text(sp.name.to_uppercase()).font(l.label()).color(l.ink.alpha(0.78)).truncate().shrink());
    let title = row()
        .w_full()
        .h(22.0)
        .pl(6.0)
        .pr(3.0)
        .gap(5.0)
        .center_y()
        .child(el().size(8.0, 8.0).radius(4.0).fill(colour).border(1.0, dot_ring).shrink_by(0.0))
        .child(name);
    let mut c = col().key("space-swipe-ghost").w(w).gap(10.0).role("none").child(title);

    // Pins, as `view::pins` lays its grid out.
    if sp.pinned.is_empty() {
        c = c.child(el());
    } else {
        let grid_w = w + 6.0;
        let cells = sp.pinned.iter().map(|&tid| {
            let mut tile = ui::pin_tile(row().center().child(crate::view::favicon(s, l, tid, 20.0)), l, s.theme.radius.control, false);
            if sp.active == Some(tid) {
                tile = ui::pin_active(tile, l, None);
            }
            el().grow(1.0).min_w(crate::drag::PIN_CELL).padding(3.0).child(tile)
        });
        c = c.child(row().w(grid_w).flex_wrap().mx(-3.0).my(-3.0).children(cells));
    }

    let row_h = s.theme.layout.row_height;
    let radius = s.theme.radius.control;
    let row_of = |tid: lointain_core::TabId, first: bool| -> Option<El> {
        let t = s.b.tab(tid)?;
        let active = sp.active == Some(tid);
        let ink = ui::title_ink(l, if active { ui::TitleInk::Strong } else { ui::TitleInk::Rest });
        let mut r = ui::tab_row(row_h, radius)
            .child(ui::mark_spacer())
            .child(ui::tab_body(crate::view::favicon(s, l, tid, 16.0), t.label(), ui::title_font(l, active), ink));
        r = ui::tab_row_fill(r, l, if active { ui::RowFill::Active } else { ui::RowFill::Rest });
        if active {
            r = r.child(ui::close_button(l, &crate::icons::CLOSE, true));
        }
        Some(
            el().w_full()
                .pt(if first { crate::drag::ROW_TOP_FIRST } else { crate::drag::ROW_PAD_Y })
                .pb(crate::drag::ROW_PAD_Y)
                .child(r),
        )
    };
    let rows_of = |ids: &[lointain_core::TabId], most: usize| -> Vec<El> {
        ids.iter().take(most).enumerate().filter_map(|(i, &tid)| row_of(tid, i == 0)).collect()
    };
    let kept = rows_of(&sp.kept, GHOST_ROWS / 2);
    if !kept.is_empty() {
        if !sp.pinned.is_empty() {
            c = c.child(el().w_full().px(4.0).child(el().w_full().h(1.0).fill(l.line)));
        }
        c = c.child(col().w_full().children(kept));
    }
    c = c.child(el().w_full().px(4.0).child(el().w_full().h(1.0).fill(l.line)));

    // New tab, as the sidebar draws it at rest.
    let hint = s.keymap.hint("bar.open");
    let mut new_tab = row()
        .w_full()
        .h(row_h)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(radius)
        .child(rune::icon(&crate::icons::PLUS, 16.0).color(if l.dark { l.muted } else { ui::icon_ink(l) }))
        .child(text("New tab").font(if l.dark { l.body() } else { ui::regular(l) }).color(if l.dark { l.muted } else { ui::ink(l) }).grow(1.0));
    if !hint.is_empty() {
        new_tab = new_tab.child(text(hint.as_str()).font(l.font(11.0, 600.0)).color(l.muted.alpha(0.85)));
    }
    c = c.child(new_tab);

    let rows = rows_of(&sp.tabs, GHOST_ROWS);
    if !rows.is_empty() {
        c = c.child(col().w_full().children(rows));
    }
    c
}
