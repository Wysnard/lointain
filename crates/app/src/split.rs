//! Split view: two tabs of a space on screen at once, side by side or stacked.
//!
//! The pair lives in the model (`Space::splits`); this file is where the app makes, flips and
//! ends one, where the two page windows go, and the drop zones a tab dragged from the sidebar
//! lands on. The page windows are native and cover whatever Rune draws under them, so a drop
//! zone is never drawn over the page: while a tab is dragged over the card, the page moves into
//! the half it will keep, and the empty half is the zone.

use lointain_core::{Axis, Side, Split, TabId};
use lointain_engine::Command;
use rune::{Cursor, El, PayloadHover, PointerEvent, Transition, Tx, col, el, icon, row, text};

use crate::icons;
use crate::look::{Edges, Look};
use crate::state::{BarMode, State};

/// Element keys of the two cards (left or top, right or bottom).
pub const PANE_A: &str = "pane-a";
pub const PANE_B: &str = "pane-b";
/// The empty half that takes a dragged tab.
pub const DROP: &str = "drop-zone";

/// The two parts of `r` (x, y, w, h) with `gap` between them: left then right, or top then
/// bottom, the first taking `share` thousandths of the room. Each is exactly what flex gives two
/// children growing by `share` and `1000 - share` around a divider `gap` wide.
pub fn panes(r: [f32; 4], axis: Axis, gap: f32, share: u16) -> ([f32; 4], [f32; 4]) {
    let [x, y, w, h] = r;
    // As flex does: no floor on either part (a page is never given less than 20% by a split;
    // only a drag preview starting out passes 0).
    let part = |len: f32| (len - gap).max(0.0) * share as f32 / 1000.0;
    match axis {
        Axis::Row => {
            let a = part(w);
            ([x, y, a, h], [x + a + gap, y, (w - gap - a).max(0.0), h])
        }
        Axis::Column => {
            let a = part(h);
            ([x, y, w, a], [x, y + a + gap, w, (h - gap - a).max(0.0)])
        }
    }
}

/// The share of the first page for a divider dragged to `at` along a card `len` long that
/// starts at `start` (window points), held to the range a split keeps.
pub fn share_at(at: f32, start: f32, len: f32, gap: f32) -> u16 {
    let room = (len - gap).max(1.0);
    let share = ((at - start - gap / 2.0) / room * 1000.0).round();
    (share.clamp(Split::MIN as f32, Split::MAX as f32)) as u16
}

/// The edge of a `w` by `h` card nearest to (`x`, `y`): where a dropped tab goes.
/// Side by side is the usual split, so a tab dragged across the card picks left or right by
/// which half it is over; top or bottom only in the card's outer quarter, and only where that
/// edge is nearer than the side edges (a corner goes to the nearer one).
pub fn side_at(x: f32, y: f32, w: f32, h: f32) -> Side {
    let (w, h) = (w.max(1.0), h.max(1.0));
    let (fx, fy) = (x / w, y / h);
    let side = fx.min(1.0 - fx);
    if fy < 0.25 && fy < side {
        Side::Top
    } else if 1.0 - fy < 0.25 && 1.0 - fy < side {
        Side::Bottom
    } else if fx < 0.5 {
        Side::Left
    } else {
        Side::Right
    }
}

/// Which page of `sp` is under (`x`, `y`) on a `w` by `h` card: as a side (left or top is the
/// first page).
pub fn pane_at(sp: Split, x: f32, y: f32, w: f32, h: f32, gap: f32) -> Side {
    let (ra, _) = panes([0.0, 0.0, w, h], sp.axis, gap, sp.share);
    match sp.axis {
        Axis::Row if x < ra[2] + gap / 2.0 => Side::Left,
        Axis::Row => Side::Right,
        Axis::Column if y < ra[3] + gap / 2.0 => Side::Top,
        Axis::Column => Side::Bottom,
    }
}

/// Which edge or pane a pointer at (`x`, `y`) on a `w` by `h` card targets: for an existing
/// split, the pane under the pointer; for a single page, the nearest split edge. Both hover
/// preview and drop call this so a drop always lands where the preview showed.
pub fn target_side(split: Option<Split>, x: f32, y: f32, w: f32, h: f32, gap: f32) -> Side {
    match split {
        Some(sp) => pane_at(sp, x, y, w, h, gap),
        None => side_at(x, y, w, h),
    }
}

/// Whether `id` already occupies the `side` pane of `sp`.
fn same_pane(sp: Split, id: TabId, side: Side) -> bool {
    if side.first() { sp.a == id } else { sp.b == id }
}

/// How long the page takes to move aside for a dragged tab.
const PREVIEW_SECS: f64 = 0.16;

/// The page's share of the card while it moves aside: all of it, easing to half. `first` is
/// whether the page is the first part (left or top).
fn preview_share(t: f32, page_first: bool) -> u16 {
    let page = 1000.0 - 500.0 * t.clamp(0.0, 1.0);
    let page = page.round() as u16;
    if page_first { page } else { 1000 - page }
}

/// What the card area shows this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Layout {
    /// One page (or none) in the whole card.
    Single,
    /// The split the active tab is in.
    Pair(Split),
    /// A tab dragged over the card: the active page keeps one half, the other is the zone.
    Preview { dragged: TabId, side: Side },
    /// A tab dragged over a split's page: that page's place is the zone, the other page stays.
    Replace { sp: Split, dragged: TabId, first: bool },
}

pub fn layout(s: &State) -> Layout {
    let active = s.b.current().active;
    if let Some((dragged, side)) = s.drop_preview
        && active.is_some()
    {
        if let Some(sp) = s.b.active_split() {
            return Layout::Replace { sp, dragged, first: side.first() };
        }
        return Layout::Preview { dragged, side };
    }
    match s.b.active_split() {
        Some(sp) => Layout::Pair(sp),
        None => Layout::Single,
    }
}

/// Which page goes where in `card` (the whole card area): the first page (the active one,
/// whose window the popup follows) and its rect, and a split partner's. Rects stay whole cards:
/// the caller insets them by the border.
pub fn place(s: &State, card: [f32; 4]) -> (Option<TabId>, [f32; 4], Option<(TabId, [f32; 4])>) {
    let g = s.theme.layout.gutter;
    let active = s.b.current().active;
    let web = |t: TabId| (!s.is_settings_tab(t)).then_some(t);
    match layout(s) {
        Layout::Single => (active.and_then(web), card, None),
        Layout::Preview { side, .. } => {
            let (first, second) = panes(card, side.axis(), g, preview_share(s.preview_t, !side.first()));
            (active.and_then(web), if side.first() { second } else { first }, None)
        }
        Layout::Replace { sp, first, .. } => {
            // Only the page that stays is on screen, in its own place.
            let (ra, rb) = panes(card, sp.axis, g, sp.share);
            if first { (web(sp.b), rb, None) } else { (web(sp.a), ra, None) }
        }
        Layout::Pair(sp) => {
            let (ra, rb) = panes(card, sp.axis, g, sp.share);
            let Some(me) = active else { return (None, card, None) };
            let other = sp.partner(me).expect("active is in its split");
            let (mine, theirs) = if me == sp.a { (ra, rb) } else { (rb, ra) };
            // Native Settings tabs render in Rune; any web partner still gets its Chromium window.
            match (web(me), web(other).filter(|o| s.created.contains(o))) {
                (Some(m), o) => (Some(m), mine, o.map(|t| (t, theirs))),
                (None, Some(o)) => (Some(o), theirs, None),
                (None, None) => (None, card, None),
            }
        }
    }
}

impl State {
    /// Shows `other` beside the active tab, on `side`, and gives it the keys. With no tab on
    /// screen it is simply selected.
    pub fn split_with(&mut self, other: TabId, side: Side) {
        let Some(base) = self.b.current().active else {
            self.select(other);
            return;
        };
        if self.b.split(base, other, side).is_ok() {
            self.ensure_engine_tab(base);
            self.ensure_engine_tab(other);
            self.engine.send(Command::FocusPage(other.0));
            self.dirty = true;
        }
    }

    /// ⌥⌘T's pick: a new tab with `url`, opened beside the active one (on the right).
    pub fn open_in_split(&mut self, url: &str) {
        let base = self.b.current().active;
        let Some(id) = self.open_new_tab(url) else { return };
        if let Some(base) = base
            && self.b.split(base, id, Side::Right).is_ok()
        {
            self.ensure_engine_tab(base); // sweep: allow, defensive: the active tab's page is made at Ready, select, open and close; place_page also makes a split's partner (a_restored_split_makes_both_pages)
        }
    }

    /// A tab dropped on the card's `side`.
    pub fn drop_beside(&mut self, id: TabId, side: Side) {
        self.drop_preview = None;
        self.preview_start = None;
        self.preview_t = 0.0;
        if let Some(sp) = self.b.active_split() {
            if sp.has(id) {
                // Dragging a split's own tab onto the opposite pane swaps them; onto its own pane
                // changes nothing. Either way, return keyboard focus to the active page.
                if !same_pane(sp, id, side) {
                    self.swap_split();
                }
                if let Some(a) = self.b.current().active {
                    self.engine.send(Command::FocusPage(a.0));
                }
                return;
            }
            // On a split, it takes the place of the page it lands on.
            let keep = if side.first() { sp.b } else { sp.a };
            if self.b.replace_in_split(keep, id).is_ok() {
                self.ensure_engine_tab(id);
                self.engine.send(Command::FocusPage(id.0));
                self.dirty = true;
            }
            return;
        }
        self.split_with(id, side);
    }

    /// A page clicked in a split takes the keys: it becomes the active tab, the pair stays.
    pub fn page_focused(&mut self, id: TabId) -> bool {
        let Some(sp) = self.b.active_split() else { return false };
        if !sp.has(id) || self.b.current().active == Some(id) {
            return false;
        }
        let _ = self.b.select_tab(id);
        self.dirty = true;
        true
    }

    pub fn flip_split(&mut self) {
        match self.b.current().active.map(|t| self.b.flip_split(t)) {
            Some(Ok(())) => self.dirty = true,
            _ => self.notify("No split here. ⌥⌘T opens a tab beside this one"),
        }
    }

    pub fn swap_split(&mut self) {
        match self.b.current().active.map(|t| self.b.swap_split(t)) {
            Some(Ok(())) => self.dirty = true,
            _ => self.notify("No split here"),
        }
    }

    pub fn end_split(&mut self) {
        match self.b.current().active.map(|t| self.b.unsplit(t)) {
            Some(Ok(())) => {
                self.interrupt_drag(crate::drag::DragInterrupt::SplitEnded);
                // The page with the keys stays, full size; its partner waits in the sidebar.
                if let Some(t) = self.b.current().active {
                    self.engine.send(Command::FocusPage(t.0));
                }
                self.dirty = true;
            }
            _ => self.notify("No split here"),
        }
    }

    /// "Split with…": the bar, listing this space's other tabs.
    pub fn open_split_bar(&mut self, tx: &mut Tx) {
        if self.b.current().ordered().count() < 2 {
            // Nothing to pair with: a new tab beside this one is the only split there is.
            self.open_bar(BarMode::NewSplit, tx);
        } else {
            self.open_bar(BarMode::SplitWith, tx);
        }
    }

    fn on_drag_hover(&mut self, h: &PayloadHover, tx: &mut Tx) {
        let Some(&id) = h.downcast_ref::<TabId>() else { return };
        if !self.drag.is_some_and(|d| d.tab == id) {
            return;
        }
        let g = self.theme.layout.gutter;
        let split = self.b.active_split();
        if h.over()
            && let Some(d) = &mut self.drag
        {
            if let Some(p) = h.point() {
                d.at = Some([p.window_x, p.window_y]);
            }
            d.over = None;
            d.last = None;
        }
        let next = h.point().filter(|_| h.over()).and_then(|p| {
            let side = target_side(split, p.x, p.y, p.w, p.h, g);
            // Hovering a split's own tab over the pane it already occupies previews nothing.
            if split.is_some_and(|sp| same_pane(sp, id, side)) {
                return None;
            }
            Some((id, side))
        });
        if next != self.drop_preview {
            // The tab just came over the card: the page starts moving aside (a side change
            // keeps its place in that move). Leaving clears the preview state at once.
            if self.drop_preview.is_none() && next.is_some() {
                self.preview_t = 0.0;
                self.preview_start = Some(f64::NAN);
                tx.wake_after(std::time::Duration::ZERO);
            } else if next.is_none() {
                self.preview_start = None;
                self.preview_t = 0.0;
            }
            self.drop_preview = next;
            tx.animated();
        }
    }

    /// Steps the page's move aside for a dragged tab from the frame clock. True while it moves.
    pub fn step_drop_preview(&mut self, clock: f64) -> bool {
        let Some(start) = self.preview_start.as_mut() else { return false };
        if self.drop_preview.is_none() {
            self.preview_start = None;
            self.preview_t = 0.0;
            return true;
        }
        if start.is_nan() {
            *start = clock;
        }
        let t = ((clock - *start) / PREVIEW_SECS).clamp(0.0, 1.0) as f32;
        self.preview_t = 1.0 - (1.0 - t).powi(3);
        if t >= 1.0 {
            self.preview_t = 1.0;
            self.preview_start = None;
        }
        true
    }
}

/// Whether a dragged tab can land on the card: any tab of this space except the active tab on
/// a single page (over a split, even either partner is accepted so it can swap onto the other pane).
pub(crate) fn can_accept(s: &State, id: TabId) -> bool {
    if !s.b.current().contains(id) {
        return false;
    }
    if s.b.active_split().is_some() {
        return true;
    }
    s.b.current().active.is_some_and(|a| a != id)
}

fn accepts(s: &State, id: &TabId) -> bool {
    can_accept(s, *id)
}

/// The card area: one card, a split's two, or a drag's preview; always a drop target for tabs.
pub fn cards(s: &State, l: &Look, single: El, reduced_transparency: bool) -> El {
    let g = s.theme.layout.gutter;
    let card_w = s.slot.map(|r| r[2]).unwrap_or(DEFAULT_CARD_W);
    let base = match layout(s) {
        // No wrapper: the card itself is the drop target (one element less on every frame).
        Layout::Single => single,
        Layout::Pair(sp) => {
            let active = s.b.current().active;
            let (wa, wb) = match sp.axis {
                Axis::Row => {
                    let a_w = ((card_w - g).max(0.0) * sp.share as f32 / 1000.0).max(0.0);
                    (Some(a_w), Some(((card_w - g).max(0.0) - a_w).max(0.0)))
                }
                Axis::Column => (Some(card_w), Some(card_w)),
            };
            let a = pane(s, l, PANE_A, Some(sp.a), active == Some(sp.a), sp.axis, wa, reduced_transparency).grow(sp.share as f32);
            let b = pane(s, l, PANE_B, Some(sp.b), active == Some(sp.b), sp.axis, wb, reduced_transparency).grow((1000 - sp.share) as f32);
            match sp.axis {
                Axis::Row => row().grow(1.0).w_full().child(a).child(divider(s, l, sp)).child(b),
                Axis::Column => col().grow(1.0).w_full().child(a).child(divider(s, l, sp)).child(b),
            }
        }
        Layout::Replace { sp, dragged, first } => {
            let side = match (sp.axis, first) {
                (Axis::Row, true) => Side::Left,
                (Axis::Row, false) => Side::Right,
                (Axis::Column, true) => Side::Top,
                (Axis::Column, false) => Side::Bottom,
            };
            let kind = if sp.has(dragged) { DropKind::Swap } else { DropKind::Replace };
            let other = Some(if first { sp.a } else { sp.b });
            let kept = if first { sp.b } else { sp.a };
            let zone_share = if first { sp.share } else { 1000 - sp.share } as f32;
            let page_share = if first { 1000 - sp.share } else { sp.share } as f32;
            let zone = drop_zone(s, l, dragged, side, kind, zone_share, other).grow(zone_share);
            let page = pane(s, l, PANE_A, Some(kept), true, sp.axis, Some(drop_pane_width(s, side, page_share)), reduced_transparency).grow(page_share);
            let (a, b) = if first { (zone, page) } else { (page, zone) };
            match sp.axis {
                Axis::Row => row().grow(1.0).w_full().gap(g).child(a).child(b),
                Axis::Column => col().grow(1.0).w_full().gap(g).child(a).child(b),
            }
        }
        Layout::Preview { dragged, side } => {
            // The same shares as the page window's (see `place`), so the card moves with it.
            let page_share = preview_share(s.preview_t, true) as f32;
            let zone_share = (1000.0 - page_share).max(0.001);
            let page = pane(s, l, PANE_A, s.b.current().active, true, side.axis(), Some(drop_pane_width(s, side, page_share)), reduced_transparency).grow(page_share);
            let zone = drop_zone(s, l, dragged, side, DropKind::New, zone_share, None).grow(zone_share);
            let (first, second) = if side.first() { (zone, page) } else { (page, zone) };
            match side.axis() {
                Axis::Row => row().grow(1.0).w_full().gap(g).child(first).child(second),
                Axis::Column => col().grow(1.0).w_full().gap(g).child(first).child(second),
            }
        }
    };
    // The page windows move at once (they are native, not drawn here), so the cards do too:
    // a split, a flip or a dragged divider never shows a card easing behind its page.
    let single = matches!(layout(s), Layout::Single);
    let base = if single { base } else { base.instant_changes() };
    base.key(crate::view::PAGE)
        .on_layout(|s: &mut State, r: [f32; 4]| s.slot = Some(r))
        .accepts_payload(|s: &State, p: &rune::DragPayload| {
            p.downcast_ref::<TabId>().is_some_and(|id| s.drag.is_some_and(|d| d.tab == *id) && accepts(s, id))
        })
        .on_payload_hover(|s: &mut State, h: &PayloadHover, tx: &mut Tx| s.on_drag_hover(h, tx))
        .on_payload_drop(|s: &mut State, p: &rune::DragPayload, at: PointerEvent, tx: &mut Tx| {
            if let Some(&id) = p.downcast_ref::<TabId>()
                && s.drag.is_some_and(|d| d.tab == id)
            {
                let side = target_side(s.b.active_split(), at.x, at.y, at.w, at.h, s.theme.layout.gutter);
                s.drop_beside(id, side);
                tx.animated();
            }
        })
}

/// One page's card in a split. The one with the keys wears the space's colour on its edge.
/// A half: no size of its own along the split, so both halves grow to the same size whatever
/// they hold.
fn half(e: El, axis: Axis) -> El {
    match axis {
        Axis::Row => e.w(0.0).grow(1.0).h_full(),
        Axis::Column => e.h(0.0).grow(1.0).w_full(),
    }
}

#[allow(clippy::too_many_arguments)]
fn pane(s: &State, l: &Look, key: &'static str, tab: Option<TabId>, focused: bool, axis: Axis, width_hint: Option<f32>, reduced_transparency: bool) -> El {
    let edge = if focused && matches!(layout(s), Layout::Pair(_)) { (l.border_page.0.max(1.5), l.space.alpha(0.75)) } else { l.border_page };
    let mut c = col().key(key).radius(s.theme.radius.page).fill(l.page).shade(l.shadow_page).edge(edge);
    if let Some(id) = tab
        && s.is_settings_tab(id)
    {
        c = c
            .clip_rounded(s.theme.radius.page)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                if s.b.current().active != Some(id) {
                    s.select(id);
                    tx.animated();
                }
            })
            .child(crate::settings::view(s, l, reduced_transparency, width_hint));
    }
    half(c, axis)
}

/// The gap between a split's pages: drag it to give one page more room; a double click evens
/// them out again.
pub const DIVIDER: &str = "split-divider";

fn divider(s: &State, l: &Look, sp: Split) -> El {
    let g = s.theme.layout.gutter;
    let held = s.divider_held;
    let (bar, cursor) = match sp.axis {
        Axis::Row => (el().w(2.0).h(36.0), Cursor::ResizeColumn),
        Axis::Column => (el().w(36.0).h(2.0), Cursor::ResizeRow),
    };
    let grip = bar.radius(1.0).fill(if held { l.space } else { l.muted.alpha(0.28) }).hover_fill(l.muted.alpha(0.7));
    let e = match sp.axis {
        Axis::Row => row().w(g).h_full(),
        Axis::Column => row().h(g).w_full(),
    };
    e.key(DIVIDER)
        .center()
        .role("separator")
        .label("Resize the split")
        .cursor(cursor)
        .child(grip)
        .on_drag(move |s: &mut State, d: &mut rune::Drag, tx: &mut Tx| {
            let Some(card) = s.slot else { return };
            let Some(me) = s.b.current().active else { return };
            let Some(now) = s.b.active_split() else { return };
            let g = s.theme.layout.gutter;
            let (len, moved) = match sp.axis {
                Axis::Row => (card[2], d.dx),
                Axis::Column => (card[3], d.dy),
            };
            if d.phase == rune::Phase::Down {
                // Where the divider's middle was when grabbed, from the card's start.
                d.data = (len - g).max(1.0) * now.share as f32 / 1000.0 + g / 2.0;
                s.divider_start_share = Some(now.share);
                s.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(true));
            }
            if d.phase == rune::Phase::Up && d.cancelled() {
                if let Some(orig) = s.divider_start_share.take() {
                    let _ = s.b.resize_split(me, orig);
                }
            } else if d.clicks >= 2 {
                // A double click: even again.
                let _ = s.b.resize_split(me, Split::EVEN);
            } else if d.phase != rune::Phase::Down {
                let _ = s.b.resize_split(me, share_at(d.data + moved, 0.0, len, g));
            }
            let was_held = s.divider_held;
            s.divider_held = d.phase != rune::Phase::Up;
            if !s.divider_held {
                s.divider_start_share = None;
                if was_held {
                    s.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(false));
                }
                if !d.cancelled() {
                    s.dirty = true;
                }
            }
            tx.animated();
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DropKind {
    New,
    Replace,
    Swap,
}

fn drop_label(side: Side, kind: DropKind) -> &'static str {
    match (kind, side) {
        (DropKind::New, Side::Left) => "Split left",
        (DropKind::New, Side::Right) => "Split right",
        (DropKind::New, Side::Top) => "Split top",
        (DropKind::New, Side::Bottom) => "Split bottom",
        (DropKind::Replace, Side::Left) => "Replace left",
        (DropKind::Replace, Side::Right) => "Replace right",
        (DropKind::Replace, Side::Top) => "Replace top",
        (DropKind::Replace, Side::Bottom) => "Replace bottom",
        (DropKind::Swap, Side::Left) => "Swap to left",
        (DropKind::Swap, Side::Right) => "Swap to right",
        (DropKind::Swap, Side::Top) => "Swap to top",
        (DropKind::Swap, Side::Bottom) => "Swap to bottom",
    }
}

/// Minimum horizontal room for the wide full-pane ghost preview (header strip + large emblem).
const WIDE_PANE_MIN_W: f32 = 280.0;
/// Live pane width at which the inner ghost content starts fading in during the 160ms slide
/// (prevents ever clipping content against the growing pane's edges in the first ~60ms).
const FADE_IN_START_W: f32 = 210.0;
const FADE_IN_SPAN_W: f32 = 90.0;
/// Default card width before layout has run (1320pt window minus sidebar and gutters).
const DEFAULT_CARD_W: f32 = 1040.0;

/// Available width of the drop-zone pane in window points (used to keep inner preview content
/// padded cleanly inside narrow panes without inflating the flex item's 0 min-width).
fn drop_pane_width(s: &State, side: Side, share: f32) -> f32 {
    let card_w = s.slot.map(|r| r[2]).unwrap_or(DEFAULT_CARD_W);
    let g = s.theme.layout.gutter;
    match side.axis() {
        Axis::Row => ((card_w - g).max(0.0) * (share / 1000.0)).max(0.0),
        Axis::Column => card_w.max(0.0),
    }
}

/// Short directional headline for the incoming page ghost.
fn drop_headline(side: Side, kind: DropKind, other_title: Option<&str>) -> String {
    match (kind, side) {
        (DropKind::New, Side::Left) => "Opens in left half".into(),
        (DropKind::New, Side::Right) => "Opens in right half".into(),
        (DropKind::New, Side::Top) => "Stacks on top".into(),
        (DropKind::New, Side::Bottom) => "Stacks on bottom".into(),
        (DropKind::Replace, _) => match other_title {
            Some(t) if !t.is_empty() => format!("Replaces {t}"),
            _ => "Replaces this pane".into(),
        },
        (DropKind::Swap, s) => {
            let dest = match s {
                Side::Left => "right",
                Side::Right => "left",
                Side::Top => "bottom",
                Side::Bottom => "top",
            };
            match other_title {
                Some(t) if !t.is_empty() => format!("{t} moves {dest}"),
                _ => format!("Other pane moves {dest}"),
            }
        }
    }
}

/// A compact two-pane diagram showing where the dropped tab will land.
fn mini_layout(l: &Look, side: Side, kind: DropKind) -> El {
    let active_pane = el().radius(3.0).fill(l.space.alpha(0.88));
    let other_pane = el().radius(3.0).fill(l.wash(0.14)).border(1.0, l.line);
    let (a, b) = if side.first() { (active_pane, other_pane) } else { (other_pane, active_pane) };
    let inner = match side.axis() {
        Axis::Row => row().w_full().h_full().gap(3.0).child(a.w(0.0).grow(1.0).h_full()).child(b.w(0.0).grow(1.0).h_full()),
        Axis::Column => col().w_full().h_full().gap(3.0).child(a.h(0.0).grow(1.0).w_full()).child(b.h(0.0).grow(1.0).w_full()),
    };
    let mut frame = el().size(52.0, 34.0).padding(3.0).radius(6.0).fill(l.surface.alpha(0.92)).border(1.0, l.space.alpha(0.50)).child(inner);
    if kind == DropKind::Swap {
        frame = frame.child(
            row()
                .size(18.0, 18.0)
                .center()
                .radius(9.0)
                .fill(l.surface)
                .border(1.0, l.space.alpha(0.65))
                .pin(Some(17.0), Some(8.0), None, None)
                .child(icon(&icons::SWAP, 11.0).color(l.space)),
        );
    }
    frame
}

/// Available height of the drop-zone pane in window points (used to keep top/bottom previews
/// uncramped at the 720×480 minimum window size).
fn drop_pane_height(s: &State, side: Side, share: f32) -> f32 {
    let card_h = s.slot.map(|r| r[3]).unwrap_or(844.0);
    let g = s.theme.layout.gutter;
    match side.axis() {
        Axis::Row => card_h.max(0.0),
        Axis::Column => ((card_h - g).max(0.0) * (share / 1000.0)).max(0.0),
    }
}

/// The empty half a dragged tab will fill: a full-pane incoming-page ghost with a top header
/// strip (favicon, title, host) and a centered visual landing cue (emblem, mini-layout, directional
/// headline, and stacking hint) with no duplicated titles or direction labels.
fn drop_zone(s: &State, l: &Look, dragged: TabId, side: Side, kind: DropKind, zone_share: f32, other: Option<TabId>) -> El {
    let tab = s.b.tab(dragged);
    let name = tab.map(|t| t.label()).unwrap_or_default();
    let host = tab.map(|t| crate::view::address_of(s, &t.url)).unwrap_or_default();
    let other_title = other.and_then(|id| s.b.tab(id)).map(|t| t.label());

    let final_share = match layout(s) {
        Layout::Preview { .. } => 500.0,
        _ => zone_share,
    };
    let settled_w = drop_pane_width(s, side, final_share);
    let settled_h = drop_pane_height(s, side, final_share);
    let live_w = drop_pane_width(s, side, zone_share);
    let wide = settled_w >= WIDE_PANE_MIN_W;
    let tall = settled_h >= 260.0;
    // Fade inner content in smoothly only once the growing pane is wide enough to hold it cleanly
    // (never clipping content against the growing pane's edges during the first ~60ms).
    let fade_start = if wide { FADE_IN_START_W } else { 150.0 };
    let content_alpha = ((live_w - fade_start) / FADE_IN_SPAN_W).clamp(0.0, 1.0);

    let badge_fg = if l.dark { l.ink } else { crate::look::mix_oklab(l.space, l.ink, 0.58) };
    let badge = row()
        .h(24.0)
        .px(10.0)
        .center_y()
        .radius(12.0)
        .fill(l.space.alpha(if l.dark { 0.30 } else { 0.16 }))
        .border(1.0, l.space.alpha(0.45))
        .child(text(drop_label(side, kind)).font(l.font(12.0, 650.0)).color(badge_fg));

    let headline = drop_headline(side, kind, other_title.as_deref());
    let sub_hint = match (kind, side.axis()) {
        (DropKind::New, Axis::Row) => Some("Drag near top or bottom to stack"),
        (DropKind::New, Axis::Column) => Some("Drag left or right for side by side"),
        _ => None,
    };

    let mut zone = col()
        .key(DROP)
        .radius(s.theme.radius.page)
        .clip_rounded(s.theme.radius.page)
        .fill(l.space.alpha(if l.dark { 0.14 } else { 0.09 }))
        .border(1.5, l.space.alpha(0.68))
        .transition(Transition::none());

    if content_alpha > 0.01 {
        let header_text_max = (live_w.min(settled_w) - if wide { 160.0 } else { 54.0 }).max(70.0);
        let mut header = row()
            .key("drop-ghost-header")
            .transition(Transition::none())
            .w_full()
            .h(38.0)
            .px(14.0)
            .gap(10.0)
            .center_y()
            .fill(l.surface.alpha(if l.dark { 0.72 } else { 0.78 }))
            .child(crate::view::favicon(s, l, dragged, 16.0))
            .child(text(name).font(l.strong()).color(l.ink).truncate().max_w(header_text_max));
        if wide && !host.is_empty() && settled_w >= 400.0 {
            header = header.child(text(host).font(l.small()).color(l.muted).truncate().max_w(160.0));
        }

        let body_text_max = (live_w.min(settled_w) - 40.0).clamp(100.0, 440.0);
        let mut body = col()
            .key("drop-ghost-body")
            .transition(Transition::none())
            .w_full()
            .grow(1.0)
            .items_center()
            .justify_center()
            .gap(if tall { 12.0 } else { 8.0 });

        if tall {
            let emblem_size = if wide { 56.0 } else { 42.0 };
            let icon_size = if wide { 30.0 } else { 22.0 };
            let emblem = row()
                .size(emblem_size, emblem_size)
                .center()
                .radius(if wide { 14.0 } else { 11.0 })
                .fill(l.surface.alpha(if l.dark { 0.90 } else { 0.96 }))
                .edge((1.0, l.space.alpha(0.38)))
                .shade(l.shadow_tab)
                .child(crate::view::favicon(s, l, dragged, icon_size));
            body = body.child(emblem);
        }

        // Consistent structure at every window width: verb pill (+ mini-layout when wide),
        // consequence line, and axis hint for new splits (even at 720x480).
        let cue = if wide {
            row().gap(10.0).center_y().child(mini_layout(l, side, kind)).child(badge)
        } else {
            badge
        };
        body = body
            .child(cue)
            .child(
                text(headline)
                    .font(if wide { l.font(15.0, 600.0) } else { l.small() })
                    .color(if wide { l.ink } else { l.ink.alpha(0.86) })
                    .truncate()
                    .max_w(body_text_max),
            );
        if let Some(hint) = sub_hint {
            body = body.child(text(hint).font(l.small()).color(l.muted).truncate().max_w(body_text_max));
        }

        let ghost = col()
            .key("drop-ghost")
            .transition(Transition::none())
            .w_full()
            .grow(1.0)
            .opacity(content_alpha)
            .child(header)
            .child(el().w_full().h(1.0).fill(l.space.alpha(0.22)))
            .child(body);

        zone = zone.child(ghost);
    }
    half(zone, side.axis())
}


/// While a split is on screen, a strip in the sidebar says so and holds its three controls:
/// flip (with its key), swap, and separate. Each is also a bar command.
pub const CONTROLS: &str = "split-controls";

pub fn controls(s: &State, l: &Look) -> Option<El> {
    let sp = s.b.active_split()?;
    let (what, flip_to) = match sp.axis {
        Axis::Row => ("Side by side", "Stack them"),
        Axis::Column => ("Stacked", "Side by side"),
    };
    let button = |glyph: &'static rune::Icon, label: &str, f: fn(&mut State)| {
        row()
            .size(28.0, 26.0)
            .center()
            .radius(6.0)
            .role("button")
            .label(label.to_string())
            .cursor(Cursor::Pointer)
            .hover_fill(l.wash(0.10))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                f(s);
                tx.animated();
            })
            .child(icon(glyph, 15.0).color(l.ink.alpha(0.8)))
    };
    let flip_icon = match sp.axis {
        Axis::Row => &icons::SPLIT_STACK,
        Axis::Column => &icons::SPLIT,
    };
    Some(
        row()
            .key(CONTROLS)
            .transition(Transition::none())
            .w_full()
            .h(34.0)
            .pl(10.0)
            .pr(3.0)
            .gap(4.0)
            .center_y()
            .radius(s.theme.radius.control)
            .fill(l.space.alpha(0.10))
            .child(icon(if sp.axis == Axis::Row { &icons::SPLIT } else { &icons::SPLIT_STACK }, 15.0).color(l.space))
            .child(text(what).font(l.small()).color(l.ink.alpha(0.85)).grow(1.0))
            .child(crate::view::chord(l, &s.keymap.hint("split.flip")))
            .child(button(flip_icon, flip_to, State::flip_split))
            .child(button(&icons::SWAP, "Swap sides", State::swap_split))
            .child(button(&icons::CLOSE, "Separate the tabs", State::end_split)),
    )
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panes_split_the_card_with_the_gutter_between() {
        let (a, b) = panes([10.0, 20.0, 810.0, 600.0], Axis::Row, 10.0, 500);
        assert_eq!(a, [10.0, 20.0, 400.0, 600.0]);
        assert_eq!(b, [420.0, 20.0, 400.0, 600.0]);
        let (a, b) = panes([0.0, 0.0, 800.0, 610.0], Axis::Column, 10.0, 500);
        assert_eq!((a, b), ([0.0, 0.0, 800.0, 300.0], [0.0, 310.0, 800.0, 300.0]));
        // A dragged divider: the first page takes 30%, the second the rest, the gap between.
        let (a, b) = panes([0.0, 0.0, 1010.0, 600.0], Axis::Row, 10.0, 300);
        assert_eq!((a, b), ([0.0, 0.0, 300.0, 600.0], [310.0, 0.0, 700.0, 600.0]));
    }

    #[test]
    fn dragging_the_divider_sets_the_share_and_stops_at_the_limits() {
        // A card 1010 long from x=0, gap 10: the divider's middle at 305 is a 30% share.
        assert_eq!(share_at(305.0, 0.0, 1010.0, 10.0), 300);
        assert_eq!(share_at(505.0, 0.0, 1010.0, 10.0), 500);
        assert_eq!(share_at(5.0, 0.0, 1010.0, 10.0), Split::MIN, "never thinner than the limit");
        assert_eq!(share_at(2000.0, 0.0, 1010.0, 10.0), Split::MAX);
    }

    #[test]
    fn a_drop_goes_to_the_nearest_edge() {
        assert_eq!(side_at(10.0, 300.0, 800.0, 600.0), Side::Left);
        assert_eq!(side_at(790.0, 300.0, 800.0, 600.0), Side::Right);
        assert_eq!(side_at(400.0, 10.0, 800.0, 600.0), Side::Top);
        assert_eq!(side_at(400.0, 590.0, 800.0, 600.0), Side::Bottom);
        // Near a corner, the nearer edge as a share of the card's size wins.
        assert_eq!(side_at(700.0, 590.0, 800.0, 600.0), Side::Bottom);
        // Across the middle of the card's upper third: still a side-by-side split, not top
        // (a drag straight from a sidebar row flipped to top half way across).
        assert_eq!(side_at(390.0, 200.0, 800.0, 600.0), Side::Left);
        assert_eq!(side_at(410.0, 200.0, 800.0, 600.0), Side::Right);
        assert_eq!(side_at(400.0, 100.0, 800.0, 600.0), Side::Top, "the outer quarter is top");
    }

    #[test]
    fn target_side_matches_pane_on_stacked_and_uneven_splits() {
        let stacked = Split { a: TabId(1), b: TabId(2), axis: Axis::Column, share: 500 };
        // Near the left edge of the bottom pane: side_at would say Left, but target_side must
        // pick Bottom so hover preview and drop agree.
        assert_eq!(side_at(40.0, 420.0, 800.0, 600.0), Side::Left);
        assert_eq!(target_side(Some(stacked), 40.0, 420.0, 800.0, 600.0, 8.0), Side::Bottom);
        assert_eq!(target_side(Some(stacked), 40.0, 180.0, 800.0, 600.0, 8.0), Side::Top);
        // Uneven horizontal split (70/30): x = 480 is still in the left pane.
        let uneven = Split { a: TabId(1), b: TabId(2), axis: Axis::Row, share: 700 };
        assert_eq!(target_side(Some(uneven), 480.0, 300.0, 800.0, 600.0, 8.0), Side::Left);
        assert_eq!(target_side(Some(uneven), 620.0, 300.0, 800.0, 600.0, 8.0), Side::Right);
        // Single page delegates to side_at.
        assert_eq!(target_side(None, 40.0, 300.0, 800.0, 600.0, 8.0), Side::Left);
        assert_eq!(target_side(None, 760.0, 300.0, 800.0, 600.0, 8.0), Side::Right);
    }
}
