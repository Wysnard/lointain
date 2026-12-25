//! Split view: two tabs of a space on screen at once, side by side or stacked.
//!
//! The pair lives in the model (`Space::splits`); this file is where the app makes, flips and
//! ends one, where the two page windows go, and the drop zones a tab dragged from the sidebar
//! lands on. The page windows are native and cover whatever Rune draws under them, so a drop
//! zone is never drawn over the page: while a tab is dragged over the card, the page moves into
//! the half it will keep, and the empty half is the zone.

use std::time::Duration;

use lointain_core::{Axis, Side, Split, TabId};

use rune::{Color, Cursor, El, PayloadHover, PointerEvent, Transition, Tx, col, el, icon, row, text};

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
    let g = gap(s);
    let active = s.b.current().active;
    let web = |t: TabId| (!s.is_native_tab(t) && !s.is_recovery_tab(t)).then_some(t);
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
            self.close_site_info();
            self.ensure_engine_tab(base);
            self.ensure_engine_tab(other);
            self.focus_tab_surface(other);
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
                    self.focus_tab_surface(a);
                }
                return;
            }
            // On a split, it takes the place of the page it lands on.
            let keep = if side.first() { sp.b } else { sp.a };
            if self.b.replace_in_split(keep, id).is_ok() {
                self.close_site_info();
                self.ensure_engine_tab(id);
                self.focus_tab_surface(id);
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
        self.close_site_info();
        self.close_nav_history();
        self.dirty = true;
        true
    }

    pub fn flip_split(&mut self) {
        match self.b.current().active.map(|t| self.b.flip_split(t)) {
            Some(Ok(())) => self.dirty = true,
            _ => self.notify("No split here. ⌥⌘T opens a tab beside this one"),
        }
    }

    /// Sets the active split's layout axis (`Axis::Row` side by side, `Axis::Column` stacked),
    /// leaving focus, pane share, and pane identity unchanged when already on `axis`.
    pub fn set_split_axis(&mut self, axis: Axis) {
        let Some(sp) = self.b.active_split() else {
            self.notify("No split here. ⌥⌘T opens a tab beside this one");
            return;
        };
        if sp.axis != axis {
            self.flip_split();
        }
    }

    pub fn swap_split(&mut self) {
        match self.b.current().active.map(|t| self.b.swap_split(t)) {
            Some(Ok(())) => self.dirty = true,
            _ => self.notify("No split here"),
        }
    }

    /// The keys go to the other page of the split in view, as a click on it would.
    pub fn focus_other_split(&mut self) {
        match self.b.current().active.and_then(|t| self.b.current().split_of(t).and_then(|x| x.partner(t))) {
            Some(other) => self.select(other),
            None => self.notify("No split here"),
        }
    }

    pub fn end_split(&mut self) {
        match self.b.current().active.map(|t| self.b.unsplit(t)) {
            Some(Ok(())) => {
                self.interrupt_drag(crate::drag::DragInterrupt::SplitEnded);
                // The page with the keys stays, full size; its partner waits in the sidebar.
                if let Some(t) = self.b.current().active {
                    self.focus_tab_surface(t);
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
        let Some(id) = crate::drag::tab_of(h.payload()) else { return };
        if self.dragging() != Some(id) {
            return;
        }
        let g = gap(self);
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
pub fn cards(s: &State, l: &Look, single: El, reduced_transparency: bool, window_w: f32, card_h: f32) -> El {
    let g = gap(s);
    let fallback_w = (window_w - s.theme.layout.sidebar_width * s.sidebar_shown.clamp(0.0, 1.0) - s.theme.layout.gutter).max(0.0);
    let card_w = s.slot.map(|r| r[2]).unwrap_or(fallback_w);
    let card_h = s.slot.map(|r| r[3]).unwrap_or(card_h);
    let base = match layout(s) {
        // No wrapper: the card itself is the drop target (one element less on every frame).
        Layout::Single => single,
        Layout::Pair(sp) => {
            let active = s.b.current().active;
            let ((wa, ha), (wb, hb)) = match sp.axis {
                Axis::Row => {
                    let a_w = ((card_w - g).max(0.0) * sp.share as f32 / 1000.0).max(0.0);
                    let b_w = ((card_w - g).max(0.0) - a_w).max(0.0);
                    ((Some(a_w), Some(card_h)), (Some(b_w), Some(card_h)))
                }
                Axis::Column => {
                    let a_h = ((card_h - g).max(0.0) * sp.share as f32 / 1000.0).max(0.0);
                    let b_h = ((card_h - g).max(0.0) - a_h).max(0.0);
                    ((Some(card_w), Some(a_h)), (Some(card_w), Some(b_h)))
                }
            };
            let a = pane(s, l, PANE_A, Some(sp.a), active == Some(sp.a), sp.axis, wa, ha, reduced_transparency).grow(sp.share as f32);
            let b = pane(s, l, PANE_B, Some(sp.b), active == Some(sp.b), sp.axis, wb, hb, reduced_transparency).grow((1000 - sp.share) as f32);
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
            let page_h = match sp.axis {
                Axis::Row => card_h,
                Axis::Column => ((card_h - g).max(0.0) * (page_share / 1000.0)).max(0.0),
            };
            let zone = drop_zone(s, l, dragged, side, kind, zone_share, other, card_w).grow(zone_share);
            let page = pane(s, l, PANE_A, Some(kept), true, sp.axis, Some(drop_pane_width(card_w, g, side, page_share)), Some(page_h), reduced_transparency).grow(page_share);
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
            let page_h = match side.axis() {
                Axis::Row => card_h,
                Axis::Column => ((card_h - g).max(0.0) * (page_share / 1000.0)).max(0.0),
            };
            let page = pane(s, l, PANE_A, s.b.current().active, true, side.axis(), Some(drop_pane_width(card_w, g, side, page_share)), Some(page_h), reduced_transparency).grow(page_share);
            let zone = drop_zone(s, l, dragged, side, DropKind::New, zone_share, None, card_w).grow(zone_share);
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
            crate::drag::tab_of(p).is_some_and(|id| s.dragging() == Some(id) && accepts(s, &id))
        })
        .on_payload_hover(|s: &mut State, h: &PayloadHover, tx: &mut Tx| s.on_drag_hover(h, tx))
        .on_payload_drop(|s: &mut State, p: &rune::DragPayload, at: PointerEvent, tx: &mut Tx| {
            if let Some(id) = crate::drag::tab_of(p)
                && s.dragging() == Some(id)
            {
                let side = target_side(s.b.active_split(), at.x, at.y, at.w, at.h, gap(s));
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

/// Derives a space-harmonized colour at calibrated OKLab lightness `target_l` with chroma
/// clamped to `max_c`, preserving the active space's hue without going muddy on dark/neon picks
/// or tinting achromatic spaces.
fn space_tone(space: Color, target_l: f32, max_c: f32) -> Color {
    let mut lab = space.to_oklab();
    let chroma = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
    if chroma > max_c && chroma > 1e-5 {
        let scale = max_c / chroma;
        lab[1] *= scale;
        lab[2] *= scale;
    }
    lab[0] = target_l;
    Color::from_oklab(lab)
}

/// Recessed space-tinted tray fill for the sidebar paired tab row.
pub(crate) fn tray_fill(l: &Look) -> Color {
    if l.dark { l.wash(0.06) } else { space_tone(l.space, 0.289, 0.060).alpha(0.055) }
}

/// Space-harmonized slate ink for `split::controls` and inactive halves of a paired tab row.
pub(crate) fn tray_ink(l: &Look) -> Color {
    if l.dark { l.ink.alpha(0.88) } else { space_tone(l.space, 0.328, 0.034) }
}

/// Stronger keyboard focus cue (`:focus-visible` ring) for split panes and controls.
pub(crate) fn focus_ring_color(l: &Look) -> Color {
    if l.dark { l.space } else { space_tone(l.space, 0.565, 0.080) }
}

/// Outer active-pane outline drawn outside the pane's border box so it stays completely visible
/// around the 1pt-inset real Chromium page window without changing pane rects or drag geometry.
pub(crate) fn focused_pane_outline(s: &State, l: &Look) -> (f32, Color) {
    if s.b.in_private() {
        let m = crate::private::mark(l);
        return (1.5, m.alpha(if l.dark { 0.85 } else { 0.72 }));
    }
    if l.dark {
        return (1.5, l.space.alpha(0.78));
    }
    // Air: calm 1.5pt space-harmonized slate outline (matching #5b6674 on Personal Blue / neutral).
    (1.5, space_tone(l.space, 0.451, 0.065).alpha(0.62))
}

fn focused_pane_shadow(s: &State, l: &Look) -> Option<(f32, f32, Color)> {
    if s.b.in_private() {
        return Some(crate::private::page_glow(l));
    }
    if l.dark {
        return l.shadow_page;
    }
    // Air Refined: soft elevation shadow (0 2px 8px rgba(33,59,89,.085) on Personal Blue).
    Some((2.0, 8.0, space_tone(l.space, 0.347, 0.062).alpha(0.085)))
}

fn unfocused_pane_edge(s: &State, l: &Look) -> (f32, Color) {
    if s.b.in_private() && !l.dark {
        return (1.0, crate::private::mark(l).alpha(0.25));
    }
    l.border_page
}

fn grip_colors(s: &State, l: &Look) -> (Color, Color) {
    if s.b.in_private() {
        let m = crate::private::mark(l);
        return if l.dark { (m.alpha(0.45), m.alpha(0.92)) } else { (m.alpha(0.55), crate::private::mark_ink(l)) };
    }
    if l.dark {
        return (l.space.alpha(0.42), l.space.alpha(0.90));
    }
    (space_tone(l.space, 0.663, 0.062), space_tone(l.space, 0.434, 0.080))
}

#[allow(clippy::too_many_arguments)]
fn pane(s: &State, l: &Look, key: &'static str, tab: Option<TabId>, focused: bool, axis: Axis, width_hint: Option<f32>, height_hint: Option<f32>, reduced_transparency: bool) -> El {
    // A web page's window fills its half with no card behind it: a card drawn by Rune reaches
    // the screen a frame or two after the page window moves, and trailed it.
    if tab.is_some_and(|t| crate::bare_page(s, t)) {
        return half(col().key(key), axis);
    }
    let show_focus = focused && !matches!(layout(s), Layout::Single);
    let edge = unfocused_pane_edge(s, l);
    let shade = if show_focus { focused_pane_shadow(s, l) } else { l.shadow_page };
    let mut c = col().key(key).radius(s.theme.radius.page).fill(l.page).shade(shade).edge(edge);
    if show_focus {
        let (ow, oc) = focused_pane_outline(s, l);
        c = c.outline(ow, 0.0, oc).focus_visible_within_ring(2.0, 0.0, focus_ring_color(l));
    }
    if let Some(id) = tab {
        if s.is_native_tab(id) {
            let native = if s.b.tab(id).is_some_and(|t| t.url == "lointain://agent") {
                crate::answer::conversation(s, l, id)
            } else if s.is_settings_tab(id) {
                crate::settings::view(s, l, reduced_transparency, width_hint)
            } else {
                crate::history::view(s, l, width_hint, height_hint)
            };
            c = c
                .clip_rounded(s.theme.radius.page)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    if s.b.current().active != Some(id) {
                        s.select(id);
                        tx.animated();
                    }
                })
                .child(native);
        } else if s.is_recovery_tab(id) {
            c = c
                .clip_rounded(s.theme.radius.page)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    if s.b.current().active != Some(id) {
                        s.select(id);
                        tx.animated();
                    }
                })
                .child(crate::recovery::view(s, l, id, width_hint, height_hint));
        }
    }
    half(c, axis)
}

/// The gap between a split's pages: drag it to give one page more room; a double click evens
/// them out again.
pub const DIVIDER: &str = "split-divider";
/// Element key of the centred grip handle inside the split divider.
pub const DIVIDER_GRIP: &str = "split-divider-grip";

/// CEF covers the page rectangles, so the entire resize target must sit between them.
pub fn gap(s: &State) -> f32 {
    s.theme.layout.gutter.max(12.0)
}

#[derive(Default)]
pub struct SplitHover {
    pub(crate) grip: bool,
    panel: bool,
}

impl SplitHover {
    pub(crate) fn visible(&self) -> bool {
        self.grip || self.panel
    }
}

fn divider(s: &State, l: &Look, sp: Split) -> El {
    let g = gap(s);
    let held = s.divider_held;
    let thickness = if held { 3.5 } else { 2.0 };
    let (bar, cursor) = match sp.axis {
        Axis::Row => (el().w(thickness).h(36.0), Cursor::ResizeColumn),
        Axis::Column => (el().w(36.0).h(thickness), Cursor::ResizeRow),
    };
    let (rest, active) = grip_colors(s, l);
    let grip = bar
        .key(DIVIDER_GRIP)
        .radius(thickness / 2.0)
        .fill(if held { active } else { rest })
        .group_fill(active);
    // Hover only the middle of the separator. The full length still owns the drag.
    let handle = match sp.axis {
        Axis::Row => el().size(g, 56.0),
        Axis::Column => el().size(56.0, g),
    }
    .key("split-handle")
    .center()
    .child(grip)
    .hover_delays(Duration::from_millis(250), Duration::from_millis(180))
    .on_hover_change(|s: &mut State, inside: bool, tx: &mut Tx| {
        s.split_hover.grip = inside && !s.divider_held && s.drag.is_none();
        tx.animated();
    });
    let e = match sp.axis {
        Axis::Row => row().w(g).h_full(),
        Axis::Column => row().h(g).w_full(),
    };
    e.key(DIVIDER)
        .center()
        .hover_group()
        .role("separator")
        .label("Resize the split")
        .cursor(cursor)
        .focus_ring(2.0, 0.0, focus_ring_color(l))
        .child(handle)
        .on_drag(move |s: &mut State, d: &mut rune::Drag, tx: &mut Tx| {
            let Some(card) = s.slot else { return };
            let Some(me) = s.b.current().active else { return };
            let Some(now) = s.b.active_split() else { return };
            let g = gap(s);
            let (len, moved) = match sp.axis {
                Axis::Row => (card[2], d.dx),
                Axis::Column => (card[3], d.dy),
            };
            if d.phase == rune::Phase::Down {
                s.split_hover = SplitHover::default();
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

/// Live pane width at which the inner drop-preview content starts fading in during the 160ms slide
/// (prevents ever clipping content against the growing pane's edges in the first ~40ms).
const FADE_IN_START_W: f32 = 130.0;
const FADE_IN_SPAN_W: f32 = 80.0;

/// Available width of the drop-zone pane in window points (used to keep inner preview content
/// padded cleanly inside narrow panes without inflating the flex item's 0 min-width).
fn drop_pane_width(card_w: f32, g: f32, side: Side, share: f32) -> f32 {
    match side.axis() {
        Axis::Row => ((card_w - g).max(0.0) * (share / 1000.0)).max(0.0),
        Axis::Column => card_w.max(0.0),
    }
}

/// Short directional headline for the incoming page drop preview.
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

fn drop_icon(side: Side, kind: DropKind) -> &'static rune::Icon {
    match (kind, side.axis()) {
        (DropKind::Swap, Axis::Row) => &icons::SWAP,
        (DropKind::Swap, Axis::Column) => &icons::SWAP_VERTICAL,
        (_, Axis::Row) => &icons::SPLIT,
        (_, Axis::Column) => &icons::SPLIT_STACK,
    }
}

/// The empty half a dragged tab will fill: a soft translucent dashed drop zone with a centred
/// directional cue and floating tab preview card.
#[allow(clippy::too_many_arguments)]
fn drop_zone(s: &State, l: &Look, dragged: TabId, side: Side, kind: DropKind, zone_share: f32, other: Option<TabId>, card_w: f32) -> El {
    let tab = s.b.tab(dragged);
    let name = tab.map(|t| t.label()).unwrap_or_default();
    let other_title = other.and_then(|id| s.b.tab(id)).map(|t| t.label());
    let g = gap(s);

    let final_share = match layout(s) {
        Layout::Preview { .. } => 500.0,
        _ => zone_share,
    };
    let settled_w = drop_pane_width(card_w, g, side, final_share);
    let live_w = drop_pane_width(card_w, g, side, zone_share);
    let content_alpha = ((live_w - FADE_IN_START_W) / FADE_IN_SPAN_W).clamp(0.0, 1.0);

    let (zone_fill, border_color, cue_ink, caption_ink, pill_fill, pill_border, pill_shadow) = if s.b.in_private() {
        let m = crate::private::mark(l);
        if l.dark {
            (
                m.alpha(0.11),
                m.alpha(0.68),
                l.ink,
                l.muted,
                l.surface.alpha(0.96),
                (1.0, m.alpha(0.35)),
                (6.0, 24.0, Color::BLACK.alpha(0.45)),
            )
        } else {
            let ink = crate::private::mark_ink(l);
            (
                Color::WHITE.alpha(0.35),
                m.alpha(0.75),
                ink,
                ink.alpha(0.76),
                Color::WHITE,
                (0.0, Color::TRANSPARENT),
                (6.0, 24.0, m.alpha(0.18)),
            )
        }
    } else if l.dark {
        (
            l.space.alpha(0.11),
            l.space.alpha(0.68),
            l.ink,
            l.muted,
            l.surface.alpha(0.96),
            (1.0, l.space.alpha(0.35)),
            (6.0, 24.0, Color::BLACK.alpha(0.45)),
        )
    } else {
        let ink = space_tone(l.space, 0.411, 0.070);
        (
            Color::WHITE.alpha(0.35),
            space_tone(l.space, 0.673, 0.079),
            ink,
            ink.alpha(0.74),
            Color::WHITE,
            (0.0, Color::TRANSPARENT),
            (6.0, 24.0, space_tone(l.space, 0.358, 0.075).alpha(0.125)),
        )
    };

    let mut zone = col()
        .key(DROP)
        .radius(s.theme.radius.page)
        .clip_rounded(s.theme.radius.page)
        .fill(zone_fill)
        .border(1.5, border_color)
        .border_dash(5.0, 4.0)
        .items_center()
        .justify_center()
        .transition(Transition::none());

    if content_alpha > 0.01 {
        let avail_w = live_w.min(settled_w);
        let pill_text_max = (avail_w - 110.0).clamp(50.0, 280.0);
        let caption_max = (avail_w - 36.0).clamp(80.0, 320.0);
        let headline = drop_headline(side, kind, other_title.as_deref());

        let tab_card = row()
            .key("drop-preview-card")
            .transition(Transition::none())
            .px(16.0)
            .py(10.0)
            .gap(10.0)
            .center_y()
            .radius(s.theme.radius.control + 1.0)
            .fill(pill_fill)
            .edge(pill_border)
            .shadow(pill_shadow.0, pill_shadow.1, pill_shadow.2)
            .child(crate::view::favicon(s, l, dragged, 16.0))
            .child(text(name).font(l.font(13.5, 500.0)).color(l.ink).truncate().max_w(pill_text_max));

        let body = col()
            .key("drop-ghost")
            .transition(Transition::none())
            .px(16.0)
            .items_center()
            .justify_center()
            .gap(11.0)
            .opacity(content_alpha)
            .child(icon(drop_icon(side, kind), 22.0).color(cue_ink))
            .child(text(drop_label(side, kind)).font(l.font(14.0, 600.0)).color(cue_ink))
            .child(tab_card)
            .child(text(headline).font(l.small()).color(caption_ink).truncate().max_w(caption_max));

        zone = zone.child(body);
    }
    half(zone, side.axis())
}

/// Floating controls beside the grip, shared by the live panel and headless view.
pub const CONTROLS: &str = "split-controls";
/// Element keys for the four split toolbar buttons.
pub const BTN_SIDE_BY_SIDE: &str = "split-side-by-side";
pub const BTN_STACK: &str = "split-stack";
pub const BTN_SWAP: &str = "split-swap";
pub const BTN_SEPARATE: &str = "split-separate";

pub(crate) fn controls_rect(s: &State) -> Option<[f32; 4]> {
    if !s.split_hover.visible() || s.divider_held || s.drag.is_some() || s.bar.open || s.nav_history.is_open() {
        return None;
    }
    let sp = s.b.active_split()?;
    let [x, y, w, h] = s.slot.unwrap_or_else(|| crate::initial_card_rect(s, s.nav_history.win_size.get()));
    let (a, b) = panes([x, y, w, h], sp.axis, gap(s), sp.share);
    // Use the roomier pane at extreme ratios and leave the entire gutter unobstructed.
    Some(match sp.axis {
        Axis::Row => [if a[2] > b[2] + 0.5 { x + a[2] - 42.0 } else { b[0] + 4.0 }, y + (h - 137.0) / 2.0, 38.0, 137.0],
        Axis::Column => [x + (w - 145.0) / 2.0, if a[3] > b[3] + 0.5 { y + a[3] - 40.0 } else { b[1] + 4.0 }, 145.0, 36.0],
    })
}

pub(crate) fn controls(s: &State, l: &Look, inline: bool, reduced_motion: bool, opaque: bool) -> Option<El> {
    let [x, y, w, h] = controls_rect(s)?;
    let sp = s.b.active_split()?;
    let in_private = s.b.in_private();

    let ink = if in_private {
        if l.dark { l.ink.alpha(0.92) } else { crate::private::mark_ink(l) }
    } else {
        tray_ink(l)
    };
    let active_ink = if in_private {
        if l.dark { l.ink } else { crate::private::mark_ink(l) }
    } else {
        l.ink
    };
    let btn_hover = if l.dark { l.wash(0.10) } else { Color::WHITE.alpha(0.55) };
    let ring = focus_ring_color(l);
    let btn_radius = (s.theme.radius.control - 1.0).max(4.0);
    let button = |key: &'static str, glyph: &'static rune::Icon, label: &'static str, pressed: Option<bool>, f: fn(&mut State)| {
        let is_on = pressed == Some(true);
        let mut g = icon(glyph, 15.5).color(if is_on { active_ink } else { ink });
        if !l.dark && !is_on {
            g = g.group_color(l.ink);
        }
        let mut b = row()
            .key(key)
            .size(30.0, 28.0)
            .shrink_by(0.0)
            .center()
            .radius(btn_radius)
            .role("button")
            .label(label)
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .hover_group()
            .focus_ring(2.0, 0.0, ring)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                f(s);
                tx.animated();
            })
            .child(g);
        if let Some(on) = pressed {
            b = b.checked(on);
        }
        if is_on {
            b = if in_private {
                let m = crate::private::mark(l);
                b.fill(m.alpha(if l.dark { 0.24 } else { 0.16 })).border(1.0, m.alpha(0.45))
            } else if l.dark {
                b.fill(l.ink.alpha(0.14)).shade(l.shadow_tab).edge(l.border_tab)
            } else {
                b.fill(Color::WHITE).shade(l.shadow_tab).edge(l.border_tab)
            };
        } else {
            b = b.hover_fill(btn_hover);
        }
        b.help(label).help_side(rune::Side::Bottom)
    };
    let swap_icon = match sp.axis {
        Axis::Row => &icons::SWAP,
        Axis::Column => &icons::SWAP_VERTICAL,
    };
    let (mut rail, separator) = match sp.axis {
        Axis::Row => (col(), el().size(15.0, 1.0).my(2.0)),
        Axis::Column => (row(), el().size(1.0, 15.0).mx(2.0)),
    };
    let tint = l.surface.alpha(if opaque { 1.0 } else { 0.90 });
    if inline {
        rail = rail.absolute(x, y).shadow(4.0, 14.0, Color::BLACK.alpha(0.14)).fill(tint).border(1.0, l.line);
    } else if !opaque {
        // A native material drops its element's own fill, so the tint (and the rim over it) is
        // a layer of its own over the material, under the buttons.
        rail = rail.system_material(rune::SystemMaterial::Popover).child(
            el().key("split-controls-tint")
                .w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .radius(12.0)
                .fill(tint)
                .border(1.0, l.line),
        );
    } else {
        rail = rail.fill(tint).border(1.0, l.line);
    }
    Some(
        rail.key(CONTROLS)
            .role("toolbar")
            .label("Split view")
            .transition(if reduced_motion { Transition::none() } else { Transition::opacity() })
            .size(w, h)
            .padding(4.0)
            .gap(2.0)
            .center()
            .radius(12.0)
            .hover_delays(Duration::ZERO, Duration::from_millis(300))
            .on_hover_change(|s: &mut State, inside: bool, tx: &mut Tx| {
                s.split_hover.panel = inside;
                tx.animated();
            })
            .child(button(BTN_SIDE_BY_SIDE, &icons::SPLIT, "Side by side", Some(sp.axis == Axis::Row), |s| s.set_split_axis(Axis::Row)))
            .child(button(BTN_STACK, &icons::SPLIT_STACK, "Stack vertically", Some(sp.axis == Axis::Column), |s| s.set_split_axis(Axis::Column)))
            .child(separator.key("split-controls-divider").shrink_by(0.0).fill(l.line))
            .child(button(BTN_SWAP, swap_icon, "Swap panes", None, State::swap_split))
            .child(button(BTN_SEPARATE, &icons::SPLIT_SEPARATE, "Separate tabs", None, State::end_split)),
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

    #[test]
    fn air_refined_split_geometry_and_controls_work() {
        use rune::{Env, Runtime};
        let mut s = State::demo();
        let tabs: Vec<_> = s.b.current().tabs.clone();
        s.b.split(tabs[1], tabs[0], Side::Left).unwrap();
        let (a, b) = (tabs[0], tabs[1]);
        let mut rt = Runtime::new(s, crate::view::view, crate::WINDOW, Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);

        let rect = |rt: &Runtime<State>, key: &str| {
            let (r, _) = rt.presented(key).unwrap_or_else(|| panic!("missing element {key}"));
            r
        };

        // 12pt vertical divider with centered 2x36 grip.
        let div = rect(&rt, DIVIDER);
        let grip = rect(&rt, DIVIDER_GRIP);
        assert_eq!(div[2], 12.0, "resize target");
        assert_eq!((grip[2], grip[3]), (2.0, 36.0), "side-by-side grip must be 2x36pt");

        assert!(rt.presented(CONTROLS).is_none());
        rt.pointer_move(grip[0] + 1.0, grip[1] + 18.0);
        rt.frame(0.0);
        rt.frame(0.20);
        assert!(rt.presented(CONTROLS).is_none());
        rt.frame(0.06);
        rt.frame(0.4);
        let ctrl = rect(&rt, CONTROLS);
        assert!(ctrl[0] >= div[0] + div[2]);
        let pair_key = format!("split-{}-{}", a.0, b.0);
        let pair = rect(&rt, &pair_key);
        assert_eq!((pair[0], pair[2], pair[3]), (10.0, 232.0, 34.0));

        // Pane geometry agrees with `place` (so live CEF windows match card rects).
        let slot = rt.state.slot.expect("page slot laid out");
        let (main, mine, partner) = place(&rt.state, slot);
        assert_eq!(main, Some(a));
        assert_eq!(partner.map(|(id, _)| id), None, "uncreated demo partner not placed");
        let pa = rect(&rt, PANE_A);
        let pb = rect(&rt, PANE_B);
        for i in 0..4 {
            assert!((pa[i] - mine[i]).abs() < 0.6, "pane-a[{i}] {} != mine {}", pa[i], mine[i]);
        }
        assert!((pa[0] + pa[2] + 12.0 - pb[0]).abs() < 0.6, "12pt gap between panes");

        // Clicking Stack vertically in the rail stacks the panes and rotates the grip to 36x2.
        let stack = rt.elements().into_iter().find(|e| e.label.as_deref() == Some("Stack vertically")).expect("stack button").rect;
        rt.pointer_move(stack[0] + stack[2] / 2.0, stack[1] + stack[3] / 2.0);
        rt.pointer_down(stack[0] + stack[2] / 2.0, stack[1] + stack[3] / 2.0);
        rt.pointer_up(stack[0] + stack[2] / 2.0, stack[1] + stack[3] / 2.0);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.b.active_split().map(|sp| sp.axis), Some(Axis::Column));
        let div = rect(&rt, DIVIDER);
        let grip = rect(&rt, DIVIDER_GRIP);
        assert_eq!(div[3], 12.0, "stacked resize target");
        assert_eq!((grip[2], grip[3]), (36.0, 2.0), "stacked grip must be 36x2pt");

        // Clicking Swap panes swaps pane order.
        let swap = rt.elements().into_iter().find(|e| e.label.as_deref() == Some("Swap panes")).expect("swap button").rect;
        rt.pointer_move(swap[0] + swap[2] / 2.0, swap[1] + swap[3] / 2.0);
        rt.pointer_down(swap[0] + swap[2] / 2.0, swap[1] + swap[3] / 2.0);
        rt.pointer_up(swap[0] + swap[2] / 2.0, swap[1] + swap[3] / 2.0);
        rt.frame(1.0 / 60.0);
        let sp = rt.state.b.active_split().expect("still split after swap");
        assert_eq!((sp.a, sp.b), (b, a));

        // Clicking Separate tabs ends the split and keeps both tabs open.
        let sep = rt.elements().into_iter().find(|e| e.label.as_deref() == Some("Separate tabs")).expect("separate button").rect;
        rt.pointer_move(sep[0] + sep[2] / 2.0, sep[1] + sep[3] / 2.0);
        rt.pointer_down(sep[0] + sep[2] / 2.0, sep[1] + sep[3] / 2.0);
        rt.pointer_up(sep[0] + sep[2] / 2.0, sep[1] + sep[3] / 2.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.b.active_split().is_none());
        assert!(rt.state.b.tab(a).is_some() && rt.state.b.tab(b).is_some(), "both tabs stay open");
    }

    #[test]
    fn air_refined_split_tokens_preserve_contrast_across_spaces_and_private() {
        use crate::look::wcag::{blend, wcag_contrast as contrast};
        let s = State::demo();
        let theme = lointain_core::theme::Theme::default_theme();

        // Personal Blue matches the approved subtle 1.5pt outer active outline & soft elevation shadow.
        let blue = Look::new(&theme, theme.space_color(0));
        let (w, outline_c) = focused_pane_outline(&s, &blue);
        assert_eq!(w, 1.5);
        assert!((outline_c.a - 0.62).abs() < 1e-3);
        let (sy, sb, sc) = focused_pane_shadow(&s, &blue).expect("focused pane has subtle shadow");
        assert_eq!((sy, sb), (2.0, 8.0));
        assert!((sc.a - 0.085).abs() < 1e-3);

        // Every Air space and extreme custom hex preserves WCAG AA/AAA legibility for split controls & drop preview.
        for hex in theme.spaces.iter().map(String::as_str).chain(["#000000", "#FFFFFF", "#1B2A4A", "#F2A65A", "#FF0000"]) {
            let l = Look::new(&theme, hex);
            let tray_bg = blend(tray_fill(&l), l.frame);
            assert!(contrast(tray_ink(&l), tray_bg) >= 7.0, "{hex}: split tray ink contrast < 7.0");
            let drop_bg = blend(Color::WHITE.alpha(0.35), l.frame);
            let drop_ink = space_tone(l.space, 0.411, 0.070);
            assert!(contrast(drop_ink, drop_bg) >= 4.5, "{hex}: drop zone ink contrast < 4.5");
        }

        // Private Night keeps crisp lavender 1.5pt outer outline on its dark frame.
        let mut ps = State::demo();
        ps.b.open_private("Private");
        let pl = crate::private::look(&ps);
        let (pw, pc) = focused_pane_outline(&ps, &pl);
        assert!(pw >= 1.5 && pc.a >= 0.80, "private night focused outline must stay crisp");
        assert!(contrast(tray_ink(&pl), pl.frame) >= 7.0, "private night split tray ink contrast < 7.0");
    }

    #[test]
    fn drop_preview_card_stays_inset_at_minimum_window_size() {
        use rune::{Env, Runtime};
        let mut s = State::demo();
        let dragged = s.b.current().tabs[0];
        s.drag = Some(crate::drag::Drag { item: crate::drag::DragItem::Tab(dragged), tab: dragged, over: None, last: None, at: Some([600.0, 240.0]), grab: [110.0, 17.0] });
        s.drop_preview = Some((dragged, Side::Right));
        s.preview_t = 1.0;
        let mut rt = Runtime::new(s, crate::view::view, (720.0, 480.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);
        let (zone, _) = rt.presented(DROP).expect("drop zone presented");
        let (card, _) = rt.presented("drop-preview-card").expect("preview card presented");
        assert!(card[0] >= zone[0] + 12.0, "card left {} must stay inset inside zone left {}", card[0], zone[0]);
        assert!(card[0] + card[2] <= zone[0] + zone[2] - 12.0, "card right {} must stay inset inside zone right {}", card[0] + card[2], zone[0] + zone[2]);
    }

    /// The live rail's native material drops the rail's own fill, so the tint and rim must be a
    /// layer of their own, painted before (under) the buttons.
    #[test]
    fn live_rail_keeps_its_tint_on_a_layer_under_the_buttons() {
        use rune::{Env, Runtime};
        let mut s = State::demo();
        let tabs = s.b.current().tabs.clone();
        s.b.split(tabs[0], tabs[1], Side::Right).unwrap();
        s.split_hover.grip = true;
        let mut rt = Runtime::new(s, crate::nav_history::overlay_view, crate::WINDOW, Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);
        let els = rt.elements();
        let at = |key: &str| els.iter().position(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key}"));
        let (rail, tint) = (&els[at(CONTROLS)], &els[at("split-controls-tint")]);
        assert_eq!(rail.fill.a, 0.0, "the material element carries no fill of its own");
        assert!(tint.fill.a > 0.0 && tint.border_color.is_some());
        assert_eq!(tint.rect, rail.rect);
        assert!(at("split-controls-tint") < at(BTN_SIDE_BY_SIDE), "the tint draws under the buttons");
    }
}
