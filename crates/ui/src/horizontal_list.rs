//! The horizontal list: one line of items of the same size, as many as fit, with an arrow at each
//! end while there are more. `Fit` is what there is room for, `ListScroll` where it stands (the
//! caller keeps one), `HorizontalList` the whole row. An arrow moves a full set, a swipe carries the
//! row along with the fingers, and it always comes to rest on whole items. With everything in view it
//! is a plain row. While the current item is out of view, a dot on an arrow says which way it is, and
//! `item_for_key` walks the items by the keys. The browser's Space dots and its extensions are drawn with it.

use rune::{Color, Curve, Cursor, El, GesturePhase, Icon, Key, KeyEvent, Spring, Tx, WheelEvent, el, icon, row};

use crate::sidebar::{glyph_ink, hover};
use crate::{Look, icons};

/// Room left around the items inside the cut edge, for a focus ring: it is drawn this far out.
const RING: f32 = 4.0;
/// How far in from the edge an item fades while the row moves: hardly past the room for the ring, so
/// one that ends whole at the edge does not blink.
const FADE: f32 = 7.0;
/// Travel (points) of a finely turning mouse wheel for one item. A notch is one item too.
const WHEEL_STEP: f32 = 12.0;
/// How long after the last of a swipe (seconds) the row settles: just past the 0.05 in which macOS's
/// momentum follows the fingers lifting.
const REST: f64 = 0.06;
/// The same while the fingers are down: they may rest, but they may also never report lifting.
const HELD_REST: f64 = 3.0;
/// Travel (points) by which a swipe has shown whether it goes sideways or up and down.
const DECIDE: f32 = 4.0;
/// A flick this slow (points in one event) is as good as over: the row goes on to the next whole item
/// in one move, instead of stopping first.
const SLOW: f32 = 3.0;
/// A slide is over when it is this close (points) to its rest.
const CLOSE: f32 = 0.5;
/// The furthest the row gives (points) when fingers pull it past an end.
const GIVE: f32 = 14.0;
/// How it slides: quick, so it feels like the end of the swipe and not a second move.
const GLIDE: Spring = Spring::new(GLIDE_SECS as f32, 0.0);
const GLIDE_SECS: f64 = 0.22;

// ---- What fits ----------------------------------------------------------------------------------

/// How many items there are, how many show at once, and how far apart they stand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub total: usize,
    pub visible: usize,
    /// An item's width.
    pub side: f32,
    pub gap: f32,
    /// An item's height: its width, unless said otherwise.
    pub tall: f32,
}

impl Fit {
    /// `visible` of `total` items, at least one.
    pub fn new(total: usize, visible: usize, side: f32, gap: f32) -> Fit {
        Fit { total, visible: visible.max(1).min(total), side, gap, tall: side }
    }

    /// Items `tall` points high, when that is not their width.
    pub fn tall(self, tall: f32) -> Fit {
        Fit { tall, ..self }
    }

    /// As many whole items as `width` holds.
    pub fn within(total: usize, width: f32, side: f32, gap: f32) -> Fit {
        Fit::new(total, ((width + gap) / (side + gap)).floor().max(1.0) as usize, side, gap)
    }

    /// As many whole items as `width` holds, less the room of an arrow at each end when they don't
    /// all fit.
    pub fn with_arrows(total: usize, width: f32, side: f32, gap: f32) -> Fit {
        let all = Fit::within(total, width, side, gap);
        if all.overflows() { Fit::within(total, width - 2.0 * ARROW, side, gap) } else { all }
    }

    /// Whether some items are out of view.
    pub fn overflows(self) -> bool {
        self.total > self.visible
    }

    /// From one item to the next.
    pub fn pitch(self) -> f32 {
        self.side + self.gap
    }

    /// The furthest first item: the last ones are in view.
    pub fn last_first(self) -> usize {
        self.total.saturating_sub(self.visible)
    }

    /// The width of the items in view.
    pub fn width(self) -> f32 {
        (self.visible as f32 * self.pitch() - self.gap).max(0.0)
    }
}

// ---- Where it stands ----------------------------------------------------------------------------

/// What a person did to a list: hand it to [`ListScroll::go`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    /// An arrow was pressed: back (-1) or on (1).
    Page(isize),
    Wheel(WheelEvent),
    /// An item was pressed (true), or that press ended. A moving row stands still under it, so the
    /// item stays with the pointer.
    Press(bool),
}

/// Where a list is scrolled. The caller keeps it, and calls [`ListScroll::rest`] in its `poll`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ListScroll {
    /// The first item in view: at rest exactly, and the nearest one while the row moves.
    pub first: usize,
    /// How far (points) the row is past `first` under the fingers: at most half an item, 0 at rest.
    pull: f32,
    /// How far the fingers went on past an end: the row gives a little, and springs back.
    over: f32,
    /// Travel of a mouse wheel not yet spent on a step.
    wheel: f32,
    /// Under the fingers, or sliding.
    moving: bool,
    /// How far (points) the row was from its rest when it began to slide, and when that was.
    from: f32,
    since: f64,
    /// Fingers are down on it.
    held: bool,
    /// How far this swipe has gone, sideways and up or down, until that says which it is; then
    /// whether it is one up and down, which leaves the row alone to its end.
    gone: [f32; 2],
    upright: bool,
    /// When the row settles, or its slide is over.
    rest_at: Option<f64>,
    /// Whether it settles without sliding (reduce motion).
    still: bool,
    /// The first item in view once a flick is over, and whether the row is already on its way there:
    /// what is left of the flick is nothing to it then.
    land: Option<usize>,
    landed: bool,
    /// From one item to the next, for `rest`, which has no `Fit`.
    pitch: f32,
}

impl ListScroll {
    /// The items in view.
    pub fn range(&self, fit: Fit) -> std::ops::Range<usize> {
        let first = self.first.min(fit.last_first());
        first..first + fit.visible
    }

    /// Whether there are items out of view before (-1) or after (1).
    pub fn can(&self, fit: Fit, dir: isize) -> bool {
        let first = self.range(fit).start;
        if dir < 0 { first > 0 } else { first < fit.last_first() }
    }

    /// How far (points) the row is moved from its start.
    pub fn at(&self, fit: Fit) -> f32 {
        let end = fit.last_first() as f32 * fit.pitch();
        (self.first as f32 * fit.pitch() + self.pull).clamp(0.0, end)
    }

    /// How far (points) the row is drawn from resting on whole items.
    pub fn pull(&self) -> f32 {
        self.pull + self.over.signum() * GIVE * (1.0 - 1.0 / (self.over.abs() * 0.55 / GIVE + 1.0))
    }

    /// Whether the row is moving: under the fingers, or sliding to where it rests.
    pub fn moving(&self) -> bool {
        self.moving
    }

    /// Rests on whole items, now.
    pub fn settle(&mut self) {
        (self.pull, self.over, self.wheel, self.from, self.moving, self.rest_at, self.land) = (0.0, 0.0, 0.0, 0.0, false, None, None);
    }

    /// The row slides to where it now rests, from `from` points past it. When it began is for `glide`
    /// to say, or for the next `rest` when nobody at hand knows the time (a Space opened by a key).
    fn slide(&mut self, from: f32) {
        (self.from, self.since) = (from, f64::INFINITY);
        self.moving = true;
        self.rest_at = Some(f64::INFINITY);
    }

    /// How far (points) a sliding row still is from its rest: `GLIDE`, a spring with no bounce, so
    /// fingers that land on it catch it where it is drawn.
    fn left(&self, clock: f64) -> f32 {
        let t = std::f64::consts::TAU / GLIDE_SECS * (clock - self.since).max(0.0);
        self.from * ((1.0 + t) * (-t).exp()) as f32
    }

    /// How long (seconds) the slide takes to be `CLOSE` to its rest: that is where it is over.
    fn slide_secs(&self) -> f64 {
        let frames = (1..60).find(|n| self.left(self.since + f64::from(*n) / 60.0).abs() < CLOSE);
        f64::from(frames.unwrap_or(60)) / 60.0
    }

    /// Makes `first` the first item in view, as far as there are items. True when it moved.
    pub fn show(&mut self, fit: Fit, first: usize) -> bool {
        let before = self.range(fit).start;
        let drawn = before as f32 * fit.pitch() + self.pull();
        self.settle();
        self.first = first.min(fit.last_first());
        let moved = self.first != before;
        let from = drawn - self.first as f32 * fit.pitch();
        if from != 0.0 {
            self.slide(from);
        }
        moved
    }

    /// Moves `n` items. True when it moved.
    pub fn step(&mut self, fit: Fit, n: isize) -> bool {
        let first = self.range(fit).start;
        self.show(fit, first.saturating_add_signed(n))
    }

    /// Moves the least that brings item `i` into view. True when it moved.
    pub fn reveal(&mut self, fit: Fit, i: usize) -> bool {
        let r = self.range(fit);
        self.show(fit, if i < r.start { i } else if i >= r.end { i + 1 - fit.visible } else { r.start })
    }

    /// Does what the person did. False when the list has no use for it (everything is in view), so a
    /// wheel goes on to what is around. `still`: reduce motion, so an arrow's move is not animated.
    pub fn go(&mut self, fit: Fit, what: Move, still: bool, tx: &mut Tx) -> bool {
        if !fit.overflows() {
            self.settle();
            return false;
        }
        let left = self.left(tx.clock());
        match what {
            Move::Page(dir) => {
                if (self.can(fit, dir) || self.pull() != 0.0) && self.step(fit, dir * fit.visible as isize) {
                    self.from += left;
                    self.glide(still, tx);
                }
            }
            Move::Wheel(ev) => self.wheel(fit, ev, left, still, tx),
            Move::Press(down) if self.moving => {
                if left != 0.0 {
                    self.put(fit, self.at(fit) + left);
                    tx.instant();
                }
                (self.land, self.pitch) = (None, fit.pitch());
                self.still = still;
                self.rest_in(if down { HELD_REST } else { REST }, tx);
            }
            Move::Press(_) => {}
        }
        true
    }

    fn wheel(&mut self, fit: Fit, ev: WheelEvent, left: f32, still: bool, tx: &mut Tx) {
        // Positive moves the content right or down, so negative goes on to later items.
        if !ev.precise {
            // Most mice only turn up and down.
            let on = -if ev.dx.abs() >= ev.dy.abs() { ev.dx } else { ev.dy };
            self.wheel += on;
            let n = if on > 0.0 { 1 } else if on < 0.0 { -1 } else { 0 };
            if (ev.notch || self.wheel.abs() >= WHEEL_STEP) && self.step(fit, n) {
                self.from += left;
                self.glide(still, tx);
            } else {
                tx.live_only();
            }
            return;
        }
        // Fingers move it sideways only.
        let on = -ev.dx;
        if ev.momentum && self.landed || on == 0.0 && left != 0.0 && ev.phase != GesturePhase::Began {
            // The tail of a swipe the row already settles from.
            return tx.live_only();
        }
        if ev.phase == GesturePhase::Began && !ev.momentum {
            (self.gone, self.upright) = ([0.0; 2], false);
        }
        if self.gone[0].hypot(self.gone[1]) < DECIDE {
            self.gone = [self.gone[0] + ev.dx, self.gone[1] + ev.dy];
            self.upright = self.gone[1].abs() > self.gone[0].abs();
        }
        let on = if self.upright { 0.0 } else { on };
        self.still = still;
        let was = (self.at(fit) + left, self.over);
        let to = was.0 + was.1 + on;
        let at = self.put(fit, to);
        match ev.phase {
            GesturePhase::Began => self.held = !ev.momentum,
            GesturePhase::Moved => self.held &= !ev.momentum,
            GesturePhase::Ended => self.held = false,
        }
        self.over = to - at;
        self.moving = self.pull() != 0.0 || ev.momentum;
        if ev.momentum {
            // The way it is going, so it never turns back; past an end it gives and springs back.
            self.land = Some(if on > 0.0 { (at / fit.pitch() - 0.01).ceil() } else { (at / fit.pitch() + 0.01).floor() } as usize);
            self.landed = on.abs() <= SLOW || self.over != 0.0;
            if self.landed && self.over == 0.0 {
                return self.come_to_rest(fit.pitch(), tx);
            }
        } else {
            (self.land, self.landed) = (None, false);
        }
        self.pitch = fit.pitch();
        self.rest_at = None;
        if self.moving {
            self.rest_in(if self.held { HELD_REST } else { REST }, tx);
        }
        if (at, self.over) != was {
            tx.instant();
        } else {
            tx.live_only();
        }
    }

    /// Slides to whole items: where a flick was going, else the nearest.
    fn come_to_rest(&mut self, pitch: f32, tx: &mut Tx) {
        let drawn = self.first as f32 * pitch + self.pull();
        let first = self.land.take().unwrap_or(self.first);
        let landed = self.landed;
        self.settle();
        (self.first, self.landed) = (first, landed);
        let from = drawn - first as f32 * pitch;
        if from != 0.0 {
            self.slide(from);
            self.glide(self.still, tx);
        }
    }

    /// Puts the row `to` points from its start, or at the end nearest to that, and says where.
    fn put(&mut self, fit: Fit, to: f32) -> f32 {
        let at = to.clamp(0.0, fit.last_first() as f32 * fit.pitch());
        self.first = (at / fit.pitch()).round() as usize;
        self.pull = at - self.first as f32 * fit.pitch();
        self.from = 0.0;
        at
    }

    fn rest_in(&mut self, secs: f64, tx: &mut Tx) {
        let due = tx.clock() + secs;
        self.rest_at = Some(due);
        tx.wake_at(due);
    }

    /// Settles the row on whole items a moment after a swipe. For the app's `poll`: true when
    /// there is something to draw. One check while nothing is scrolling.
    pub fn rest(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let Some(mut due) = self.rest_at else { return false };
        if due == f64::INFINITY {
            self.since = clock;
            due = clock + self.slide_secs();
            self.rest_at = Some(due);
        }
        if clock + 1e-6 < due {
            tx.wake_at(due);
            return false;
        }
        self.come_to_rest(self.pitch, tx);
        true
    }

    fn glide(&mut self, still: bool, tx: &mut Tx) {
        if still {
            self.settle();
            tx.instant();
        } else {
            tx.animated();
            self.since = tx.clock();
            self.rest_in(self.slide_secs(), tx);
        }
    }
}

/// The item an arrow key, Home or End leads to from item `at`: give it the focus and `reveal` it.
/// None for any other key, and with a modifier held.
pub fn item_for_key(ev: &KeyEvent, at: usize, total: usize) -> Option<usize> {
    if ev.mods.cmd || ev.mods.ctrl || ev.mods.alt || ev.mods.shift {
        return None;
    }
    let last = total.checked_sub(1)?;
    match ev.key {
        Key::Left => Some(at.saturating_sub(1)),
        Key::Right => Some((at + 1).min(last)),
        Key::Home => Some(0),
        Key::End => Some(last),
        _ => None,
    }
}

/// Keeps the focus on the list when the item that has it leaves the view: it goes to the nearest one
/// shown. `focused` is that item, `key` an item's key.
pub fn keep_focus(shown: std::ops::Range<usize>, focused: Option<usize>, key: impl Fn(usize) -> String, tx: &mut Tx) {
    if let Some(i) = focused.filter(|i| !shown.is_empty() && !shown.contains(i)) {
        let ring = tx.focus_visible();
        tx.focus(key(i.clamp(shown.start, shown.end - 1)), ring);
    }
}

// ---- The row ------------------------------------------------------------------------------------

/// The width of an arrow.
pub const ARROW: f32 = 24.0;

/// How an arrow looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrowLook {
    /// There is nothing more that way.
    Spent,
    Ready,
    /// Something being dragged is held over it.
    Held,
}

/// The button at an end of a list: back (`dir` -1) or on (1). The caller adds the key and the press.
/// Spent, it keeps the focus it has, so the next Return does not land on the other arrow and walk
/// back, but Tab passes it by.
pub fn arrow(l: &Look, dir: isize, label: &str, look: ArrowLook) -> El {
    let ready = look != ArrowLook::Spent;
    let glyph: &'static Icon = if dir < 0 { &icons::CHEVRON_LEFT } else { &icons::CHEVRON_RIGHT };
    let ink = match look {
        ArrowLook::Spent => l.muted.alpha(if l.dark { 0.28 } else { 0.26 }),
        ArrowLook::Held => l.ink,
        ArrowLook::Ready if l.dark => l.ink.alpha(0.76),
        ArrowLook::Ready => glyph_ink(l),
    };
    let mut g = icon(glyph, 13.5).color(ink);
    if ready && !l.dark {
        g = g.group_color(l.ink);
    }
    let b = row()
        .role("button")
        .label(label)
        .size(ARROW, 28.0)
        .center()
        .radius(6.0)
        .shrink_by(0.0)
        .focusable(true)
        .tab_index(if ready { 0 } else { -1 })
        .press_on_return()
        .aria_disabled(!ready)
        .child(g);
    match look {
        ArrowLook::Spent => b,
        ArrowLook::Held => b.fill(if l.dark { l.wash(0.12) } else { l.ink.alpha(0.08) }),
        ArrowLook::Ready => b.hover_group().hover_fill(if l.dark { l.wash(0.08) } else { hover(l) }).cursor(Cursor::Pointer),
    }
}

/// The items in view, cut at both ends. The others are there to slide in and out, and nothing
/// reaches them at rest.
/// `keep` is one more that stays within reach. It is 4 points wider than the items at each end, for
/// a focus ring.
pub fn window(fit: Fit, scroll: &ListScroll, keep: Option<usize>, items: Vec<El>) -> El {
    let r = scroll.range(fit);
    let items = items.into_iter().enumerate().map(|(i, item)| {
        if r.contains(&i) || keep == Some(i) {
            return item.opacity_motion(Curve::Instant);
        }
        // On its way out or in, what is seen can be pressed. At rest it is not drawn at all: a wide
        // one would show in the room for the ring.
        let item = item.opacity_motion(Curve::Instant).a11y_hidden();
        if scroll.moving { item } else { item.opacity(0.0).inert() }
    });
    let mut strip = row().key("strip").pin(Some(RING - scroll.range(fit).start as f32 * fit.pitch() - scroll.pull()), Some(0.0), None, None).h_full().center_y().gap(fit.gap).children(items.collect::<Vec<_>>());
    if scroll.moving {
        strip = strip.motion(GLIDE);
    }
    // At rest the edge is hard: nothing is cut there, and a focus ring shows whole.
    let soft = if scroll.moving { FADE } else { 0.0 };
    // Over the arrows, whose hover would cover the room for the ring.
    el().w(fit.width() + RING * 2.0).h(fit.tall).mx(-RING).shrink_by(0.0).clip_fade_x_edges(soft, soft).paint_order(1).child(strip)
}

type Around<'a> = Box<dyn Fn(isize, El) -> El + 'a>;

/// One line of items, with an arrow at each end while they don't all fit.
pub struct HorizontalList<'a> {
    l: &'a Look,
    key: String,
    what: String,
    fit: Fit,
    scroll: ListScroll,
    items: Vec<El>,
    keep: Option<usize>,
    still: bool,
    held: Option<isize>,
    here: Option<(usize, Color)>,
    around: Option<Around<'a>>,
}

impl<'a> HorizontalList<'a> {
    /// A list of `what` (a plural, for the arrows' names: "Next Spaces"), standing at `scroll`.
    pub fn new(l: &'a Look, key: &str, what: &str, fit: Fit, scroll: &ListScroll) -> Self {
        HorizontalList { l, key: key.into(), what: what.into(), fit, scroll: *scroll, items: Vec::new(), keep: None, still: false, held: None, here: None, around: None }
    }

    /// Every item, in order, those out of view too: each `Fit::side` wide, with a key of its own.
    pub fn items(mut self, items: impl IntoIterator<Item = El>) -> Self {
        self.items = items.into_iter().collect();
        self
    }

    /// An item that stays within reach when it scrolls out of view: the one being dragged.
    pub fn keep(mut self, i: Option<usize>) -> Self {
        self.keep = i;
        self
    }

    /// Moves at once instead of sliding: while something is dragged, so it can be aimed at an item.
    pub fn still(mut self, on: bool) -> Self {
        self.still = on;
        self
    }

    /// Something being dragged is held over the arrow at this end: back (-1) or on (1).
    pub fn held(mut self, dir: Option<isize>) -> Self {
        self.held = dir;
        self
    }

    /// The current item and its colour. While it is out of view, a small dot on an arrow says which
    /// way it is.
    pub fn here(mut self, i: Option<usize>, ink: Color) -> Self {
        self.here = i.map(|i| (i, ink));
        self
    }

    /// What the caller adds to an arrow: a tooltip, or what dragging over it does.
    pub fn arrows(mut self, around: impl Fn(isize, El) -> El + 'a) -> Self {
        self.around = Some(Box::new(around));
        self
    }

    /// Finishes it. `f` hears what the person did, and gives it to [`ListScroll::go`] with a `Fit`
    /// made from the state as it is then.
    pub fn on_move<S: 'static>(self, f: impl Fn(&mut S, Move, &mut Tx) -> bool + Clone + 'static) -> El {
        let HorizontalList { l, key, what, fit, mut scroll, items, keep, still, held, here, around } = self;
        let wheel = f.clone();
        let mut name: String = what.chars().take(1).flat_map(char::to_uppercase).chain(what.chars().skip(1)).collect();
        if fit.overflows() {
            name += &format!(", {} of {} shown", fit.visible, fit.total);
        }
        let line = row().key(key.clone()).role("group").label(name).center_y().shrink_by(0.0).on_wheel(move |s: &mut S, ev, tx| wheel(s, Move::Wheel(ev), tx));
        if !fit.overflows() {
            return line.gap(fit.gap).children(items);
        }
        // It moves at once then, so nothing is on its way.
        scroll.moving &= !still;
        let items = items.into_iter().map(|item| {
            let press = f.clone();
            item.on_pressing_change(move |s: &mut S, down, tx| {
                press(s, Move::Press(down), tx);
            })
        });
        let end = |dir: isize| {
            let (side, name) = if dir < 0 { ("prev", "Previous") } else { ("next", "Next") };
            let look = match scroll.can(fit, dir) {
                false => ArrowLook::Spent,
                true if held == Some(dir) => ArrowLook::Held,
                true => ArrowLook::Ready,
            };
            let press = f.clone();
            let range = scroll.range(fit);
            let there = here.filter(|(i, _)| if dir < 0 { *i < range.start } else { *i >= range.end });
            let more = if there.is_some() { ", the current one among them" } else { "" };
            let b = arrow(l, dir, &format!("{name} {what}{more}"), look).key(format!("{key}-{side}")).on_press(move |s: &mut S, tx: &mut Tx| {
                press(s, Move::Page(dir), tx);
            });
            let b = match there {
                Some((_, ink)) => b.child(el().key("here").pin(None, None, None, Some(2.0)).size(4.0, 4.0).radius(2.0).fill(ink)),
                None => b,
            };
            match &around {
                Some(add) => add(dir, b),
                None => b,
            }
        };
        let mut items = window(fit, &scroll, keep, items.collect()).key(format!("{key}-window"));
        if still {
            items = items.instant_changes();
        }
        line.child(end(-1)).child(items).child(end(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: f32 = 28.0;

    /// Every list of up to 9 items, 1 to 5 in view, close together or apart.
    fn lists() -> impl Iterator<Item = Fit> {
        (0..=9).flat_map(|total| (1..=5).flat_map(move |visible| [0.0, 4.0].map(move |gap| Fit::new(total, visible, SIDE, gap))))
    }

    /// Every place a list can stand: each first item, and pulled each way as far as it goes.
    fn places(fit: Fit) -> Vec<ListScroll> {
        let half = fit.pitch() / 2.0;
        let mut all = Vec::new();
        for first in 0..=fit.last_first() {
            for pull in [-half, -5.0, 0.0, 5.0, half] {
                let s = ListScroll { first, pull, ..ListScroll::default() };
                if s.at(fit) == first as f32 * fit.pitch() + pull {
                    all.push(s);
                }
            }
        }
        all
    }

    fn whole(fit: Fit, s: &ListScroll) {
        let r = s.range(fit);
        assert!(r.end <= fit.total && r.len() == fit.visible, "{fit:?} {s:?}: shows a full set of items that are there");
        assert!(s.pull.abs() <= fit.pitch() / 2.0 + 0.001, "{fit:?} {s:?}: the first item is the nearest one");
        let end = fit.last_first() as f32 * fit.pitch();
        assert!((0.0..=end).contains(&(s.first as f32 * fit.pitch() + s.pull)), "{fit:?} {s:?}: never past an end");
    }

    fn swipe(dx: f32, phase: GesturePhase, momentum: bool) -> Move {
        Move::Wheel(WheelEvent::new(dx, 0.0).precise(true).phase(phase).momentum(momentum))
    }

    #[test]
    fn arrows_and_steps_go_a_full_set_and_stop_at_the_ends() {
        for fit in lists() {
            for from in places(fit) {
                for dir in [-1, 1] {
                    let mut s = from;
                    let mut tx = Tx::default();
                    let used = s.go(fit, Move::Page(dir), false, &mut tx);
                    whole(fit, &s);
                    assert_eq!(used, fit.overflows());
                    let want = (from.first as isize + dir * fit.visible as isize).clamp(0, fit.last_first() as isize) as usize;
                    assert_eq!((s.first, s.pull), (want, 0.0), "{fit:?} {from:?} {dir}");
                    assert_eq!(s.can(fit, dir), if dir < 0 { want > 0 } else { want < fit.last_first() });
                }
                // Pressing Next enough shows every item.
                let mut s = from;
                let mut seen: Vec<usize> = (0..=from.first).chain(s.range(fit)).collect();
                while s.can(fit, 1) {
                    s.go(fit, Move::Page(1), false, &mut Tx::default());
                    seen.extend(s.range(fit));
                }
                seen.sort_unstable();
                seen.dedup();
                assert!(fit.total == 0 || seen == (0..fit.total).collect::<Vec<_>>(), "{fit:?} {from:?}: none is passed over");
            }
        }
    }

    #[test]
    fn a_swipe_moves_the_row_with_the_fingers_and_comes_to_rest() {
        use GesturePhase::{Began, Ended, Moved};
        for fit in lists() {
            let end = fit.last_first() as f32 * fit.pitch();
            for from in places(fit) {
                for dx in [-900.0, -40.0, -14.0, -0.5, 0.0, 0.5, 14.0, 40.0, 900.0] {
                    for phase in [Began, Moved, Ended] {
                        let mut s = from;
                        assert_eq!(s.go(fit, swipe(dx, phase, false), false, &mut Tx::default()), fit.overflows(), "a list with everything in view lets the wheel by");
                        whole(fit, &s);
                        if !fit.overflows() {
                            assert_eq!((s.first, s.pull), (0, 0.0));
                            continue;
                        }
                        assert!((s.at(fit) - (from.at(fit) - dx).clamp(0.0, end)).abs() < 0.001, "{fit:?} {from:?} {dx}: point for point");
                        // Whatever came last, even with no word of the fingers lifting.
                        let first = s.first;
                        let wait = if phase == Began { HELD_REST } else { REST };
                        let moving = s.moving;
                        assert_eq!(moving, s.pull() != 0.0);
                        assert!(!s.rest(wait - 0.01, &mut Tx::default()), "not while it may go on");
                        assert_eq!(s.rest(wait, &mut Tx::default()), moving);
                        assert_eq!((s.first, s.pull, s.moving), (first, 0.0, moving), "{fit:?} {from:?} {dx}: slides to whole items");
                        // The slide begins at the time of the `Tx`, which stands at 0 in a test.
                        let due = s.rest_at.unwrap_or(0.0);
                        assert!(due < 0.3 && (!moving || due > 0.0) && !s.rest(due - 0.01, &mut Tx::default()), "still sliding");
                        assert_eq!(s.rest(due, &mut Tx::default()), moving);
                        assert_eq!((s.first, s.moving, s.rest_at), (first, false, None), "{fit:?} {from:?} {dx}: and is done");
                    }
                }
            }
        }
    }

    /// A swipe that sets out up or down leaves the row alone to its end, however it drifts. One that
    /// sets out sideways keeps the row.
    #[test]
    fn a_swipe_is_sideways_or_it_is_not() {
        use GesturePhase::{Began, Ended, Moved};
        let fit = Fit::new(10, 4, SIDE, 0.0);
        let swipe = |s: &mut ListScroll, dx: f32, dy: f32, phase, momentum| {
            s.go(fit, Move::Wheel(WheelEvent::new(dx, dy).precise(true).phase(phase).momentum(momentum)), false, &mut Tx::default());
        };
        let mut s = ListScroll::default();
        swipe(&mut s, -1.0, -9.0, Began, false);
        swipe(&mut s, -20.0, -9.0, Moved, false);
        swipe(&mut s, 0.0, 0.0, Ended, false);
        swipe(&mut s, -20.0, -4.0, Moved, true);
        assert_eq!((s.first, s.pull(), s.rest_at), (0, 0.0, None));
        swipe(&mut s, -9.0, 1.0, Began, false);
        swipe(&mut s, -6.0, -40.0, Moved, false);
        assert_eq!(s.at(fit), 15.0);
    }

    /// Fingers that lie still keep the row where they have it, and lifting them settles it.
    #[test]
    fn resting_fingers_keep_the_row() {
        use GesturePhase::{Began, Ended, Moved};
        let fit = Fit::new(10, 4, SIDE, 0.0);
        let mut s = ListScroll::default();
        let mut tx = Tx::default();
        s.go(fit, swipe(-20.0, Began, false), false, &mut tx);
        s.go(fit, swipe(-2.0, Moved, false), false, &mut tx);
        assert!(!s.rest(1.0, &mut tx) && s.at(fit) == 22.0);
        s.go(fit, swipe(0.0, Ended, false), false, &mut tx);
        assert!(s.rest(REST, &mut tx) && s.at(fit) == 28.0);
    }

    /// Past an end the row gives under the fingers, less and less, and the way back starts at once.
    /// Momentum just stops there.
    #[test]
    fn the_ends_give_a_little() {
        use GesturePhase::{Began, Ended, Moved};
        let fit = Fit::new(6, 4, SIDE, 0.0);
        let mut s = ListScroll::default();
        let mut tx = Tx::default();
        s.go(fit, swipe(10.0, Began, false), false, &mut tx);
        let a = s.pull();
        s.go(fit, swipe(30.0, Moved, false), false, &mut tx);
        let b = s.pull();
        assert!(-GIVE < b && b < a && a < 0.0 && (b - a).abs() < 30.0 && s.range(fit) == (0..4), "{a} {b}");
        s.go(fit, swipe(-45.0, Moved, false), false, &mut tx);
        assert_eq!(s.pull(), 5.0, "40 back to the end, and 5 on");
        s.go(fit, swipe(500.0, Moved, false), false, &mut tx);
        s.go(fit, swipe(0.0, Ended, false), false, &mut tx);
        assert!(s.pull() < b, "it does not jump back as they lift");
        s.go(fit, swipe(60.0, Moved, true), false, &mut tx);
        assert_eq!(s.rest_at, Some(REST));
        assert!(s.rest(REST, &mut tx) && s.moving && s.pull() == 0.0 && s.first == 0, "it springs back, whatever comes after");
        // A flick gives too, once: what is left of it does not push again.
        s.go(fit, swipe(-1.0, Began, false), false, &mut tx);
        s.go(fit, swipe(-900.0, Moved, true), false, &mut tx);
        assert!(s.first == 2 && s.pull() > 0.0);
        s.go(fit, swipe(-300.0, Moved, true), false, &mut tx);
        assert!(s.rest(REST, &mut tx) && s.pull() == 0.0);
        s.go(fit, swipe(-200.0, Moved, true), false, &mut tx);
        assert_eq!((s.first, s.pull()), (2, 0.0));
    }

    /// A flick never turns back: it lands on the next whole item the way it was going, in one move
    /// as it slows down, and what is left of it does nothing.
    #[test]
    fn a_flick_lands_the_way_it_was_going() {
        use GesturePhase::{Began, Ended, Moved};
        let fit = Fit::new(12, 4, SIDE, 0.0);
        for (way, start) in [(1.0_f32, 0), (-1.0, 8)] {
            for lift in [4.0, 12.0, 20.0, 29.0] {
                let mut s = ListScroll { first: start, ..ListScroll::default() };
                let mut tx = Tx::default();
                s.go(fit, swipe(-lift * way, Began, false), false, &mut tx);
                s.go(fit, swipe(0.0, Ended, false), false, &mut tx);
                let mut speed = 14.0;
                let (mut furthest, mut rested) = (0.0_f32, None);
                while speed > 0.3 {
                    s.go(fit, swipe(-speed * way, Moved, true), false, &mut tx);
                    if s.landed && rested.is_none() {
                        rested = Some(s.first);
                    }
                    if rested.is_none() {
                        furthest = furthest.max((s.at(fit) - start as f32 * SIDE).abs());
                    }
                    speed *= 0.8;
                }
                let rested = rested.expect("it lands before the flick is over");
                assert_eq!((s.first, s.pull()), (rested, 0.0), "the tail moves nothing");
                let gone = rested.abs_diff(start) as f32 * SIDE;
                assert!(gone >= furthest && gone < furthest + SIDE + SLOW, "on, not back: {furthest} then {gone}");
                // A new touch is a new swipe.
                s.go(fit, swipe(5.0 * way, Began, false), false, &mut tx);
                assert!(!s.landed);
            }
            // One that stops dead, with no slow end to it.
            let mut s = ListScroll { first: start, ..ListScroll::default() };
            s.go(fit, swipe(-34.0 * way, Moved, true), false, &mut Tx::default());
            assert!(s.rest(REST, &mut Tx::default()));
            assert_eq!(s.first.abs_diff(start), 2);
        }
    }

    /// The lift was never reported, but momentum says it happened.
    #[test]
    fn momentum_past_an_end_does_not_wait_for_a_lift() {
        use GesturePhase::{Began, Moved};
        let fit = Fit::new(6, 4, SIDE, 0.0);
        let mut s = ListScroll::default();
        let mut tx = Tx::default();
        s.go(fit, swipe(40.0, Began, false), false, &mut tx);
        s.go(fit, swipe(9.0, Moved, true), false, &mut tx);
        assert!(s.rest(REST, &mut tx) && s.pull() == 0.0);
    }

    /// A press stops a sliding row where it is drawn, and letting go sends it to rest.
    #[test]
    fn a_press_holds_a_sliding_row() {
        let fit = Fit::new(10, 4, SIDE, 0.0);
        let mut s = ListScroll::default();
        s.go(fit, Move::Page(1), false, &mut Tx::default());
        // It began 0.08 s ago: a test's clock stands at 0.
        s.since = -0.08;
        s.go(fit, Move::Press(true), false, &mut Tx::default());
        let held = s.at(fit);
        assert!(held > 28.0 && held < 111.0, "part of the way: {held}");
        whole(fit, &s);
        assert!(!s.rest(1.0, &mut Tx::default()) && s.at(fit) == held);
        s.go(fit, Move::Press(false), false, &mut Tx::default());
        assert!(s.rest(REST, &mut Tx::default()) && s.pull() == 0.0);
    }

    /// Reduce motion: the row is on whole items at once, with nothing left to do.
    #[test]
    fn it_does_not_slide_when_motion_is_reduced() {
        let fit = Fit::new(10, 4, SIDE, 0.0);
        let mut s = ListScroll::default();
        s.go(fit, Move::Page(1), true, &mut Tx::default());
        assert_eq!((s.first, s.moving, s.rest_at), (4, false, None));
        s.go(fit, swipe(-20.0, GesturePhase::Ended, false), true, &mut Tx::default());
        assert!(s.rest(REST, &mut Tx::default()));
        assert_eq!((s.first, s.pull, s.moving), (5, 0.0, false));
    }

    #[test]
    fn reveal_moves_the_least_that_shows_an_item() {
        for fit in lists().filter(|f| f.total > 0) {
            for from in places(fit) {
                for i in 0..fit.total {
                    let mut s = from;
                    let moved = s.reveal(fit, i);
                    whole(fit, &s);
                    assert!(s.range(fit).contains(&i) && s.pull == 0.0);
                    let least = (0..=fit.last_first()).filter(|f| (*f..*f + fit.visible).contains(&i)).map(|f| f.abs_diff(from.first)).min().unwrap();
                    assert_eq!(s.first.abs_diff(from.first), least, "{fit:?} {from:?} {i}");
                    assert_eq!(moved, least > 0);
                }
            }
        }
    }

    #[test]
    fn a_mouse_wheel_moves_one_item() {
        let fit = Fit::new(10, 4, SIDE, 0.0);
        let mut s = ListScroll::default();
        let mut turn = |ev: WheelEvent| {
            s.go(fit, Move::Wheel(ev), false, &mut Tx::default());
            // Its slide is over.
            s.rest(1.0, &mut Tx::default());
            s.first
        };
        assert_eq!(turn(WheelEvent::new(0.0, -3.0).notch(true)), 1, "a notch, however short");
        assert_eq!(turn(WheelEvent::new(0.0, -40.0)), 2, "one item, however long");
        assert_eq!(turn(WheelEvent::new(0.0, -5.0)), 2);
        assert_eq!(turn(WheelEvent::new(0.0, -5.0)), 2);
        assert_eq!(turn(WheelEvent::new(0.0, -5.0)), 3, "15 points of a finely turning one");
        assert_eq!(turn(WheelEvent::new(0.0, 0.0)), 3);
        assert_eq!(turn(WheelEvent::new(30.0, 2.0)), 2, "sideways and back");
        assert_eq!(turn(WheelEvent::new(-3.0, -90.0).precise(true)), 2, "fingers going up leave it alone");
    }

    #[test]
    fn the_keys_walk_the_items_and_stop_at_the_ends() {
        let to = |key: Key, at| item_for_key(&KeyEvent { key, mods: rune::Mods::default() }, at, 5);
        assert_eq!([to(Key::Left, 0), to(Key::Left, 3), to(Key::Right, 3), to(Key::Right, 4), to(Key::Home, 2), to(Key::End, 2), to(Key::Tab, 2)], [Some(0), Some(2), Some(4), Some(4), Some(0), Some(4), None]);
        assert_eq!(item_for_key(&KeyEvent { key: Key::Right, mods: rune::Mods::default() }, 0, 0), None);
    }

    #[test]
    fn fewer_items_leave_nothing_blank() {
        let mut s = ListScroll { first: 6, pull: -9.0, ..ListScroll::default() };
        let fewer = Fit::new(7, 4, SIDE, 0.0);
        assert_eq!(s.range(fewer), 3..7);
        assert!(s.at(fewer) <= 3.0 * SIDE && !s.can(fewer, 1));
        assert!(s.step(fewer, -1));
        assert_eq!(s.first, 2);
    }

    #[test]
    fn the_arrows_take_room_only_when_there_is_more() {
        let n = |f: Fit| (f.visible, f.overflows());
        assert_eq!(n(Fit::with_arrows(4, 124.0, SIDE, 4.0)), (4, false), "4 items and 3 gaps");
        assert_eq!(n(Fit::with_arrows(5, 124.0, SIDE, 4.0)), (2, true));
        assert_eq!(n(Fit::with_arrows(5, 10.0, SIDE, 4.0)), (1, true), "always one");
        assert_eq!(Fit::new(9, 3, SIDE, 4.0).width(), 92.0);
        assert_eq!((n(Fit::new(5, 0, SIDE, 4.0)), n(Fit::new(0, 3, SIDE, 4.0))), ((1, true), (0, false)), "one shows whatever is asked, unless there is none");
    }
}
