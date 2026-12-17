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
/// Where the platform does not count fingers' touchdowns (`Engine::finger_touchdowns`): seconds
/// after the fingers lift during which a new gesture is the trackpad's coasting, not a second
/// swipe. macOS starts its momentum right after the lift, but Rune tells it apart only
/// when it arrives within 50 ms, and switching Space keeps the main thread longer than that:
/// the coasting then looked like a fresh swipe and switched a second Space.
const COAST_SECS: f64 = 0.35;
/// The settle's spring, critically damped: it eases home once and never swings past it (a
/// springier one read as the Spaces bouncing back and forth). Radians a second: higher lands
/// sooner.
const SPRING_OMEGA: f32 = 17.0;
/// The fastest the fingers' speed carries into the settle (points a second).
const MAX_CARRY: f32 = 2600.0;
/// A settle is done when this close (points) and this slow (points a second), or this old.
const REST_PTS: f32 = 0.4;
const REST_SPEED: f32 = 12.0;
const SETTLE_MAX_SECS: f64 = 1.2;
/// How much the outgoing Space fades as it slides out (0 none, 1 gone at the far edge).
const FADE: f32 = 0.3;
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
    /// A run after a swipe that is the trackpad's coasting (macOS says so, or it began within
    /// `COAST_SECS` of the lift) though Rune took it for a new gesture: swallowed whole.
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
    /// The trackpad's touchdown count when the fingers began the last gesture (where the
    /// platform counts them): after a swipe, nothing is a new swipe until it grows.
    touchdowns: Option<u64>,
    /// Where the content was when this swipe took hold (mid-settle when it caught the last one):
    /// a flick goes the way the fingers travelled from there.
    pull_start: f32,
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
    // Fingers touching down since the last swipe began start the next one, whatever Rune
    // makes of their timing.
    let touched = touched_since(s);
    // A swipe under way is fingers, whatever Rune calls it: a touchdown within 50 ms of the last
    // lift (a quick chain) has Rune take the whole new swipe for that lift's coasting.
    let fingers = matches!(s.space_swipe.gesture, Gesture::Undecided { .. } | Gesture::Tracking);
    if ev.momentum && !touched && !fingers {
        // Coasting after a swipe goes nowhere; after a declined gesture it is not ours.
        return matches!(s.space_swipe.gesture, Gesture::Coasting | Gesture::Swallowing);
    }
    match s.space_swipe.gesture {
        Gesture::Swallowing if touched && ev.phase == GesturePhase::Began => {}
        Gesture::Swallowing => {
            if ev.phase == GesturePhase::Ended {
                // Back to waiting: a further run macOS still calls coasting is swallowed too.
                s.space_swipe.gesture = Gesture::Coasting;
            }
            return true;
        }
        // Momentum Rune did not recognise as such: still the last swipe's. Only fingers touching
        // down again start a swipe, at once, so swipes chain as fast as the hand goes.
        Gesture::Coasting if still_coasting(s, ev.time) => {
            if ev.phase == GesturePhase::Began {
                s.space_swipe.gesture = Gesture::Swallowing;
            }
            return true;
        }
        _ => {}
    }
    let fresh = if allowed(s) { Gesture::Undecided { x: 0.0, y: 0.0 } } else { Gesture::Declined };
    match ev.phase {
        GesturePhase::Began => {
            s.space_swipe.gesture = fresh;
            s.space_swipe.touchdowns = s.engine.finger_touchdowns();
        }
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

/// Fingers touched down again since the last gesture began (where the platform counts them).
fn touched_since(s: &State) -> bool {
    matches!((s.engine.finger_touchdowns(), s.space_swipe.touchdowns), (Some(now), Some(then)) if now != then)
}

/// Whether an event at `at` still belongs to the coasting after the last swipe: no touchdown
/// since its fingers began it, or, where the platform does not count touchdowns, it came within
/// `COAST_SECS` of the lift.
fn still_coasting(s: &State, at: Option<f64>) -> bool {
    let sw = &s.space_swipe;
    match (s.engine.finger_touchdowns(), sw.touchdowns) {
        (Some(now), Some(then)) => now == then,
        _ => matches!((sw.lifted_at, at), (Some(l), Some(t)) if t >= l && t - l < COAST_SECS),
    }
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
    sw.pull_start = sw.dx;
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
        // The end of a coasting run: still waiting, since only fingers touching down again
        // (a Began macOS does not call coasting) start the next swipe.
        Gesture::Coasting => return false,
        _ => {
            s.space_swipe.gesture = Gesture::Idle;
            return false;
        }
    }
    let w = width(s);
    let dx = sw.dx;
    let speed = sw.speed;
    // A flick goes the way the fingers travelled in this swipe, even when it caught the content
    // still landing from the last one on the other side of home: swipes chain.
    let travel = sw.pull - sw.pull_start;
    let flick = speed.abs() >= FLICK_SPEED && speed.signum() == travel.signum() && travel.abs() >= FLICK_MIN_PTS;
    // Content moving left (negative) brings the next Space; the last word is the fingers' speed.
    let dir: i8 = if flick { if speed < 0.0 { 1 } else { -1 } } else if dx < 0.0 { 1 } else { -1 };
    let target = neighbour(s, dir);
    let commit = !cancelled && target.is_some() && (flick || (dx.abs() >= w * COMMIT_SHARE && sw.toward.is_some()));
    s.space_swipe.gesture = Gesture::Coasting;
    s.space_swipe.lifted_at = at;
    if commit {
        let to = target.expect("checked above");
        let from_space = s.b.active_space;
        s.switch_space(to);
        // The new Space stands where it sits beside the content (a sidebar's width to the side
        // it comes from), and slides home keeping the fingers' speed toward home.
        let entered = if dir > 0 { dx + w } else { dx - w };
        let carry = -entered.signum() * speed.abs();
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
        // Only speed toward home carries (fingers still pulling outward as they lift would
        // send the content further out and back), at least half the spring's own pace so it
        // never stalls, and at most what a critically damped spring takes without passing
        // home: speed toward home at `omega` times the way left lands exactly, never beyond.
        let pace = from.abs() * SPRING_OMEGA;
        let most = pace.min(MAX_CARRY);
        let toward_home = (-speed * from.signum()).clamp((pace * 0.5).min(most), most);
        sw.side = from.signum();
        sw.settle = Some(Settle { start: f64::NAN, from, speed: -from.signum() * toward_home });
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
        // Landed: place the page once more, so the engine checks every page window against
        // AppKit and puts away one a quick run of switches left on screen.
        s.shown = None;
    }
    true
}

/// Where a critically damped spring released at `x0` with speed `v0` is after `t` seconds, and
/// its speed. With `v0` toward home and no faster than `omega * x0`, it never passes home.
fn spring(x0: f32, v0: f32, t: f32) -> (f32, f32) {
    let w = SPRING_OMEGA;
    let decay = (-w * t).exp();
    let b = v0 + w * x0;
    ((x0 + b * t) * decay, (v0 - w * b * t) * decay)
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
pub fn pane(s: &State, l: &Look, pane: El, win_h: f32) -> El {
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
        area = area.child(ghost(s, l, id, w - 20.0, win_h).absolute(x, 0.0).opacity(1.0 - (1.0 - p) * FADE));
    }
    area
}

/// The incoming Space as it slides in, laid out as the sidebar lays out a Space (title, pins, kept
/// tabs, the divider, New tab, the tab list) so nothing jumps when it lands. Drawn only, no
/// handlers: it becomes the real thing the moment the swipe lands.
fn ghost(s: &State, l: &Look, id: SpaceId, w: f32, win_h: f32) -> El {
    use lointain_core::{Folder, Section, TabId};
    use lointain_ui::sidebar as ui;
    let Some(sp) = s.b.space(id) else { return el() };
    let colour = crate::look::color(sp.color(&s.theme));
    let dot_ring = if l.dark { colour.alpha(0.0) } else { crate::look::mix_oklab(colour, l.ink, 0.34) };
    let row_h = s.theme.layout.row_height;
    let radius = s.theme.radius.control;
    let icon_c = if l.dark { l.muted } else { ui::icon_ink(l) };
    // No page running behind it: a resting kept link, or a tab gone to sleep.
    let resting = |tid: TabId| sp.active != Some(tid) && (s.b.tab(tid).is_some_and(|t| !t.open) || s.is_asleep(tid));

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
        let cells = sp.pinned.iter().map(|&tid| {
            let mut fav = crate::view::favicon(s, l, tid, 20.0);
            if resting(tid) {
                fav = fav.opacity(0.45);
            }
            let mut tile = ui::pin_tile(row().center().child(fav), l, radius, resting(tid));
            if sp.active == Some(tid) {
                tile = ui::pin_active(tile, l, None);
            }
            el().grow(1.0).min_w(crate::drag::PIN_CELL).padding(3.0).child(tile)
        });
        c = c.child(row().w(w + 6.0).flex_wrap().mx(-3.0).my(-3.0).children(cells));
    }

    // A tab row as `view::rows` draws it at rest, with the kept link's mark.
    let row_of = |tid: TabId, first: bool, nested: bool| -> Option<El> {
        let t = s.b.tab(tid)?;
        let active = sp.active == Some(tid);
        let dim = resting(tid);
        let ink = ui::title_ink(l, if active { ui::TitleInk::Strong } else if dim { ui::TitleInk::Dim } else { ui::TitleInk::Rest });
        let mark = if sp.is_preserved(tid) && t.is_away() {
            ui::mark_button(l, rune::icon(&crate::icons::RETURN_ORIGIN, 13.5).color(if l.dark { l.ink } else { l.ink.alpha(0.85) }))
        } else if sp.is_preserved(tid) {
            let alpha = if dim { 0.55 } else { 0.72 };
            ui::mark_button(l, rune::icon(&crate::icons::BOOKMARK_FILLED, 13.0).color(icon_c.alpha(alpha)))
        } else {
            ui::mark_spacer()
        };
        let mut fav = crate::view::favicon(s, l, tid, 16.0);
        if dim {
            fav = fav.opacity(0.48);
        }
        let mut r = ui::tab_row(row_h, radius).child(mark).child(ui::tab_body(fav, t.label(), ui::title_font(l, active), ink));
        r = ui::tab_row_fill(r, l, if active { ui::RowFill::Active } else { ui::RowFill::Rest });
        if active {
            r = r.child(ui::close_button(l, &crate::icons::CLOSE, true));
        }
        let mut cell = el()
            .w_full()
            .pt(if first { crate::drag::ROW_TOP_FIRST } else { crate::drag::ROW_PAD_Y })
            .pb(crate::drag::ROW_PAD_Y)
            .child(r);
        if nested {
            cell = cell.pl(16.0);
        }
        Some(cell)
    };

    // A folder as `folder_block` draws it at rest: its header (a count when closed), and its
    // tabs under it along the guide line when open.
    let folder = |f: &Folder| -> El {
        let own = f.color.as_ref().map(|_| crate::look::color(f.color(sp, &s.theme)));
        let folder_c = own.map_or(icon_c, |c| crate::look::mix_oklab(c, if l.dark { l.ink } else { ui::ink(l) }, if l.dark { 0.10 } else { 0.22 }));
        let chev = if f.open { &crate::icons::CHEVRON_DOWN } else { &crate::icons::CHEVRON_RIGHT };
        let mut header = row()
            .w_full()
            .h(row_h)
            .pl(4.0)
            .pr(5.0)
            .gap(3.0)
            .center_y()
            .child(row().size(21.0, 23.0).center().shrink_by(0.0).child(rune::icon(chev, 13.0).color(icon_c)))
            .child(
                row()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(8.0)
                    .center_y()
                    .child(rune::icon(&crate::icons::FOLDER, 15.0).color(folder_c).shrink_by(0.0))
                    .child(text(f.name.clone()).font(l.font(l.size, 550.0)).color(if l.dark { l.ink.alpha(0.86) } else { ui::ink(l) }).truncate().grow(1.0)),
            );
        if let Some(o) = &f.owner {
            header = header.child(text(o.agent.clone()).font(l.font(11.0, 450.0)).color(l.muted).max_w(64.0).truncate().mr(6.0));
        } else if !f.open {
            header = header.child(text(f.tabs.len().to_string()).font(l.font(11.5, 400.0).features("'tnum' 1")).color(l.muted).mr(6.0).shrink_by(0.0));
        }
        let mut block = col().w_full().child(el().w_full().py(crate::drag::ROW_PAD_Y).child(header));
        if f.open {
            if f.tabs.is_empty() {
                block = block.child(row().w_full().h(28.0).pl(32.0).center_y().child(text("Drag tabs here").font(l.font(11.5, 440.0)).color(l.muted.alpha(0.75))));
            } else {
                let guide = match own {
                    Some(c) => c.alpha(if l.dark { 0.55 } else { 0.85 }),
                    None if l.dark => rune::Color::WHITE.alpha(0.12),
                    None => l.line,
                };
                let rows = f.tabs.iter().take(GHOST_ROWS).filter_map(|&t| row_of(t, false, true));
                block = block.child(col().w_full().children(rows).child(el().pin(Some(13.0), Some(3.0), None, Some(3.0)).w(1.0).fill(guide)));
            }
        }
        block
    };
    // The kept and regular folder zones keep to the heights the sidebar gives them (they scroll
    // past it), as `kept_section` and `regular_folders_section` work them out.
    let has_reg_folders = sp.folders_in(Section::Regular).next().is_some();
    let zone = |children: Vec<El>, max_h: f32| col().w_full().min_h(row_h.min(34.0)).max_h(max_h).scroll(rune::ScrollSpec::default()).children(children);

    // Kept links (never the list's first row: the tighter top is the tab list's) then kept folders.
    let mut kept: Vec<El> = sp.kept.iter().take(GHOST_ROWS).filter_map(|&t| row_of(t, false, false)).collect();
    kept.extend(sp.folders_in(Section::Kept).map(folder));
    if !kept.is_empty() {
        if !sp.pinned.is_empty() {
            c = c.child(el().w_full().px(4.0).child(el().w_full().h(1.0).fill(l.line)));
        }
        let cap = (win_h * 0.42).max(160.0);
        let max_h = if has_reg_folders { 72.0 + (win_h - 480.0).max(0.0) * 0.75 } else { 104.0 + (win_h - 480.0).max(0.0) * 0.75 }.min(cap);
        c = c.child(zone(kept, max_h));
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
        .child(rune::icon(&crate::icons::PLUS, 16.0).color(icon_c))
        .child(text("New tab").font(if l.dark { l.body() } else { ui::regular(l) }).color(if l.dark { l.muted } else { ui::ink(l) }).grow(1.0));
    if !hint.is_empty() {
        new_tab = new_tab.child(text(hint.as_str()).font(l.font(11.0, 600.0)).color(l.muted.alpha(0.85)));
    }
    c = c.child(new_tab);
    let regular: Vec<El> = sp.folders_in(Section::Regular).map(folder).collect();
    if !regular.is_empty() {
        let max_h = (52.0 + (win_h - 480.0).max(0.0) * 0.50).min((win_h * 0.28).max(120.0));
        c = c.child(zone(regular, max_h));
    }

    let rows: Vec<El> = sp.tabs.iter().take(GHOST_ROWS).enumerate().filter_map(|(i, &t)| row_of(t, i == 0, false)).collect();
    if !rows.is_empty() {
        c = c.child(col().w_full().children(rows));
    }
    c
}
