use lointain_core::{SpaceId, TabId};
use rune::{Color, Cursor, El, Transition, el, icon, row, text};

use crate::drag::{self, Spot};
use crate::icons;
use crate::look::{Edges, Look};
use crate::state::State;

use super::{audio_button, favicon, hand, pointer_at_sidebar_edge, sidebar_active_fill, sidebar_hover, sidebar_on_right, sidebar_pin_fill};

/// Distance before the sidebar's page-side edge at which a horizontal drag transitions into split
/// pull-out mode. Strictly inside the 10pt outer padding so tab rows, pins, and space dots have
/// no dead zone at their edge.
pub(crate) const PULL_OUT_MARGIN: f32 = 8.0;
/// Size of the favicon-only floating drag preview badge (matches `horizontal.html` 30×30).
pub const LIFTED_SIZE: f32 = 30.0;

/// The x-coordinate where the sidebar meets the page area, derived from the laid-out page slot
/// when available (left edge of the page when sidebar is on the left; right edge of the page when
/// sidebar is on the right).
pub(crate) fn sidebar_edge(s: &State) -> f32 {
    if !s.sidebar && s.peek.is_visible() {
        let (win_w, win_h) = window_bounds(s);
        let [x, _, w, _] = crate::sidebar_peek::card_rect(win_w, win_h, s.theme.layout.sidebar_width, sidebar_on_right(s));
        return if sidebar_on_right(s) { x } else { x + w };
    }
    if sidebar_on_right(s) {
        s.slot.map(|r| r[0] + r[2]).unwrap_or(crate::WINDOW.0 - s.theme.layout.sidebar_width)
    } else {
        s.slot.map(|r| r[0]).unwrap_or(s.theme.layout.sidebar_width)
    }
}

/// The gap of the pinned or today list where the dragged tab would land, when a drop there
/// would move it (its own place shows nothing, and pulling out at the sidebar edge suppresses the
/// reorder line — matching `drag::target`, which also ignores the drop there).
pub(super) fn landing(s: &State, pinned: bool) -> Option<usize> {
    let d = s.drag?;
    let tab = d.tab_id()?;
    if is_pulling_out_for(s, d) {
        return None;
    }
    match d.over? {
        Spot::Gap { pinned: p, gap } if p == pinned => {
            if s.b.is_private(tab) != s.b.in_private() {
                return None;
            }
            let cur = s.b.current();
            let list = if pinned { &cur.pinned } else { &cur.tabs };
            let in_split = cur.split_of(tab).is_some();
            drag::place_index(list, tab, gap, in_split).map(|_| gap)
        }
        _ => None,
    }
}

/// Quiet slate colour for the thin insertion line and its 6pt leading dot (matching
/// `horizontal.html`'s `#73767c` on Air neutral grey, harmonized on tinted Spaces and lavender in
/// Private Night).
pub(super) fn insert_line_color(s: &State, l: &Look) -> Color {
    if s.b.in_private() {
        crate::private::mark(l).alpha(if l.dark { 0.85 } else { 0.78 })
    } else if l.dark {
        l.muted.alpha(0.90)
    } else {
        crate::look::mix_oklab(l.muted, l.frame, 0.22)
    }
}

/// Subtle dashed pin slot fill and border colour (matching `horizontal.html`'s `#17171704` fill
/// and `#999a9c` dashed border on Air, adapted for dark themes and Private Night).
pub(super) fn pin_slot_style(s: &State, l: &Look, over: bool) -> (Color, Color) {
    if s.b.in_private() {
        let m = crate::private::mark(l);
        (m.alpha(if over { 0.12 } else { 0.06 }), m.alpha(if over { 0.72 } else { 0.45 }))
    } else if l.dark {
        (l.ink.alpha(if over { 0.08 } else { 0.04 }), l.muted.alpha(if over { 0.75 } else { 0.50 }))
    } else {
        (l.ink.alpha(if over { 0.045 } else { 0.025 }), l.ink.alpha(if over { 0.50 } else { 0.34 }))
    }
}

/// While a tab is dragged in a space with nothing pinned, a subtle dashed pin slot (no visible
/// overlay text, retaining its accessible name). It sits over the hidden space-title band so
/// nothing in the list shifts under the pointer when the drag begins.
pub(super) fn pin_zone(s: &State, l: &Look) -> Option<El> {
    let d = s.drag?;
    let tab = d.tab_id()?;
    if s.drop_preview.is_some() || !s.b.current().pinned.is_empty() || s.b.is_private(tab) != s.b.in_private() {
        return None;
    }
    let over = d.over == Some(Spot::Gap { pinned: true, gap: 0 });
    let (fill, border) = pin_slot_style(s, l, over);
    let h = match (s.b.in_private(), s.b.active_split().is_some()) {
        (true, true) => 34.0,
        (false, true) => 30.0,
        _ => 42.0,
    };
    let top = if s.b.in_private() {
        0.0
    } else if s.b.active_split().is_some() {
        -4.0
    } else {
        -2.0
    };
    let face = row()
        .key("pin-zone-face")
        .w_full()
        .h_full()
        .center()
        .radius(s.theme.radius.control)
        .fill(fill)
        .border(1.0, border)
        .border_dash(4.0, 3.0)
        .transition(Transition::none())
        .on_layout(|s: &mut State, r: [f32; 4]| {
            let r = crate::sidebar_peek::to_main_rect(s, r);
            if s.pin_slot_rect != Some(r) {
                s.pin_slot_rect = Some(r);
            }
        });
    let zone = el()
        .key("pin-zone")
        .role("region")
        .label("Drop here to pin")
        .pin(Some(0.0), Some(top), Some(0.0), None)
        .h(h)
        .radius(s.theme.radius.control)
        .transition(Transition::none())
        .child(face);
    Some(drag::target(s, zone, |_, _| true, |_, _, _| Some(Spot::Gap { pinned: true, gap: 0 })))
}

/// The pinned tiles.
pub(super) fn pins(s: &State, l: &Look) -> Option<El> {
    let sp = s.b.current();
    let active = sp.active;
    if sp.pinned.is_empty() {
        return None;
    }
    let n = sp.pinned.len();
    // The grid, as wide as the sidebar's content plus the cells' own padding on both sides.
    let width = s.theme.layout.sidebar_width - 20.0 + 6.0;
    let per = drag::pins_per_row(width);
    #[derive(Clone, Copy)]
    enum PinCell {
        Single(TabId),
        Pair(lointain_core::Split),
    }
    // A pinned tab in a split holds its partner in its own cell; with both pinned, the first
    // one's cell holds the pair and the second has none. Keep each rendered cell's raw index in
    // `sp.pinned` so hit-testing and slot drawing match the visual grid 1:1.
    let mut cell_meta: Vec<(usize, PinCell)> = Vec::with_capacity(n);
    let mut cells: Vec<El> = Vec::with_capacity(n);
    for (raw, &id) in sp.pinned.iter().enumerate() {
        match sp.split_of(id) {
            // Only skip the second pinned tab when BOTH tabs of the split are pinned; when the
            // partner is not pinned (`position` is `None`), `None < Some(_)` would falsely skip it.
            Some(x) if x.partner(id).is_some_and(|o| sp.pinned.iter().position(|p| *p == o).is_some_and(|oi| oi < raw)) => {}
            Some(x) => {
                cell_meta.push((raw, PinCell::Pair(*x)));
                cells.push(pin_pair(s, l, *x, active));
            }
            None => {
                cell_meta.push((raw, PinCell::Single(id)));
                cells.push(pin_tile(s, l, id, active == Some(id), false));
            }
        }
    }
    let cell_count = cells.len();
    // Where the dragged tab would land, the tiles part for it: a slot shaped like the tile it
    // will become. When the rows are full a slot would start a new row and push the list down
    // under the pointer, so a bar marks the place instead.
    let own_cell = s.dragging().and_then(|t| cell_meta.iter().position(|(_, c)| matches!(c, PinCell::Single(id) if *id == t)));
    let over_pins = matches!(s.drag.and_then(|d| d.over), Some(Spot::Gap { pinned: true, .. }));
    let vis_gap_of = |g: usize| cell_meta.iter().position(|(raw, _)| *raw >= g).unwrap_or(cell_count);
    if let (Some(j), true) = (own_cell, over_pins)
        && s.dragging().is_some()
        && j < cells.len()
    {
        // A pin moved among the pins: its own cell leaves and the slot takes the place it will
        // land, so the row shows the result (same count of cells, so the grid does not change).
        let to = landing(s, true)
            .map(|g| {
                let vg = vis_gap_of(g);
                if j < vg { vg.saturating_sub(1) } else { vg }
            })
            .unwrap_or(j)
            .min(cells.len() - 1);
        cells.remove(j);
        cells.insert(to, pin_slot(s, l));
    } else if let Some(g) = landing(s, true)
        && s.dragging().is_some()
    {
        let vg = vis_gap_of(g);
        if cell_count % per != 0 {
            cells.insert(vg.min(cells.len()), pin_slot(s, l));
        } else if !cells.is_empty() {
            let line_c = insert_line_color(s, l);
            let bar = |left: Option<f32>, right: Option<f32>| {
                el().key("slot")
                    .transition(Transition::none())
                    .pin(left, Some(4.0), right, None)
                    .size(6.0, 40.0)
                    .child(el().size(6.0, 6.0).radius(3.0).fill(line_c).absolute(0.0, 0.0))
                    .child(el().size(2.0, 38.0).radius(1.0).fill(line_c).absolute(2.0, 2.0))
            };
            if vg < cells.len() {
                cells[vg] = std::mem::replace(&mut cells[vg], el()).child(bar(Some(-3.0), None));
            } else {
                let last = cells.len() - 1;
                cells[last] = std::mem::replace(&mut cells[last], el()).child(bar(None, Some(-3.0)));
            }
        }
    }
    let pins = row().key("pins").w(width).flex_wrap().mx(-3.0).my(-3.0).children(cells);
    // Its drop area reaches down into the gap above the divider. The slot comes from the grid at
    // rest (the cells' padding is 3 outside the zone), not from tiles sliding to make room.
    // `instant_changes` when a split is active so the split controls header never collides with
    // pin tiles still sliding down on the first 40ms after a drop.
    let mut zone = el().key("pins-zone").w_full().mb(-10.0).pb(10.0).child(pins);
    if s.b.active_split().is_some() {
        zone = zone.instant_changes().transition(Transition::none());
    }
    let cell_starts: Vec<usize> = cell_meta.iter().map(|(raw, _)| *raw).collect();
    let pair_cells: Vec<(usize, lointain_core::Split)> = cell_meta
        .iter()
        .enumerate()
        .filter_map(|(ci, (_, c))| match c {
            PinCell::Pair(sp) => Some((ci, *sp)),
            PinCell::Single(_) => None,
        })
        .collect();
    Some(drag::target(s, zone, |_, _| true, move |_, t, p| {
        // Releasing one of a pinned split's own tabs back onto its own pin_pair cell keeps the
        // split intact (matching split_row's behavior).
        if let Some(ci) = drag::pin_cell_at(cell_count, per, width, 48.0, p.x + 3.0, p.y + 3.0)
            && pair_cells.iter().any(|&(idx, sp)| idx == ci && sp.has(t))
        {
            return None;
        }
        let cg = drag::pin_gap(cell_count, per, width, 48.0, p.x + 3.0, p.y + 3.0);
        let gap = if cg == 0 { 0 } else if cg < cell_starts.len() { cell_starts[cg] } else { n };
        Some(Spot::Gap { pinned: true, gap })
    }))
}

/// A pinned tab's tile in its grid cell, or (`half`) its half of a split's tile.
fn pin_tile(s: &State, l: &Look, id: TabId, active: bool, half: bool) -> El {
    let Some(t) = s.b.tab(id) else {
        return el();
    };
    // A sleeping pinned tab dims as a resting tile does: no page is running behind either.
    let asleep = !active && s.is_asleep(id);
    let label = if asleep { format!("{}, asleep", t.label()) } else { t.label() };
    let resting = !t.open || asleep;
    let chosen = s.tab_menu.as_ref().is_some_and(|m| m.targets_tab(id));
    let hovered = s.hovered == Some(id);
    let focused = s.focused_tab == Some(id);
    let audio_ind = s.audio.indicator(s, id);
    let center_el = if let Some(ind) = audio_ind {
        let (btn_sz, ic_sz) = if half { (20.0, 14.0) } else { (24.0, 15.0) };
        audio_button(s, l, id, ind, btn_sz, ic_sz, format!("pin-audio-{}", id.0))
    } else {
        let mut fav = favicon(s, l, id, 20.0);
        if resting {
            fav = fav.opacity(0.45);
        }
        fav
    };
    let mut tile = row()
        .key(format!("pin-{}", id.0))
        .role("tab")
        .label(label)
        .focusable(true)
        .press_on_return()
        .center()
        .cursor(hand(s, Cursor::Pointer))
        .on_hover_change(move |s: &mut State, on, tx| {
            if on {
                if s.hovered != Some(id) {
                    s.hovered = Some(id);
                    tx.instant();
                }
                crate::hover_preview::on_enter(s, id, tx);
            } else {
                if s.hovered == Some(id) {
                    s.hovered = None;
                    tx.instant();
                }
                crate::hover_preview::on_leave(s, id, tx);
            }
        })
        .on_focus_within_change(move |s: &mut State, inside, tx| {
            if inside {
                if s.focused_tab != Some(id) {
                    s.focused_tab = Some(id);
                    tx.instant();
                }
            } else if s.focused_tab == Some(id) {
                s.focused_tab = None;
                tx.instant();
            }
        })
        .on_press(move |s: &mut State| s.select(id))
        .on_secondary_press_local(move |s: &mut State, p, tx| s.open_tab_menu(id, p, format!("pin-{}", id.0), tx))
        .child(center_el);
    if !half && t.open && (hovered || focused || chosen) && s.drag.is_none() {
        tile = tile.child(
            row()
                .key(format!("pin-close-{}", id.0))
                .pin(None, Some(2.0), Some(2.0), None)
                .size(17.0, 17.0)
                .center()
                .radius(5.0)
                .role("button")
                .label("Close tab and keep link")
                .focusable(true)
                .press_on_return()
                .fill(if l.dark { l.surface.alpha(0.92) } else { Color::WHITE.alpha(0.92) })
                .hover_fill(if l.dark { l.surface } else { Color::WHITE })
                .on_press(move |s: &mut State| s.close(id))
                .child(icon(&icons::MINUS, 12.0).color(l.muted)),
        );
    }
    let needs_hover_anchor = !half && s.hover_preview.needs_anchor(id);
    if chosen || needs_hover_anchor {
        tile = tile.on_layout(move |s: &mut State, rect: [f32; 4]| {
            let rect = crate::sidebar_peek::to_main_rect(s, rect);
            if let Some(m) = &mut s.tab_menu
                && m.targets_tab(id)
                && m.anchor.iter().zip(rect).any(|(a, b)| (a - b).abs() > 0.5)
            {
                m.anchor = rect;
            }
            if !half {
                s.hover_preview.set_anchor(id, rect);
            }
        });
    }
    tile = if half {
        tile.w(0.0).grow(1.0).h_full().radius((s.theme.radius.control - 1.0).max(2.0)).focus_ring(2.0, 0.0, crate::split::focus_ring_color(l))
    } else {
        let pin_bg = sidebar_pin_fill(l);
        tile.h(42.0)
            .w_full()
            .radius(s.theme.radius.control)
            .fill(if resting {
                if l.dark { l.wash(0.03) } else { pin_bg.alpha(pin_bg.a * 0.45) }
            } else if l.dark {
                l.wash(0.06)
            } else {
                pin_bg
            })
    };
    if active {
        if l.dark || s.b.in_private() {
            let m = if s.b.in_private() { crate::private::mark(l) } else { l.space };
            tile = tile.fill(m.alpha(0.22)).border(1.5, m.alpha(0.7));
        } else {
            tile = tile.fill(sidebar_active_fill()).shade(l.shadow_tab).edge(l.border_tab);
        }
    } else if chosen {
        let ring = if l.dark { l.accent.alpha(0.55) } else { l.ink.alpha(0.14) };
        tile = tile.fill(if l.dark { l.wash(0.10) } else { l.ink.alpha(0.06) }).border(1.0, ring);
    } else {
        tile = tile.hover_fill(if l.dark {
            l.wash(0.10)
        } else if half {
            Color::WHITE.alpha(0.52)
        } else {
            sidebar_hover(l)
        });
    }
    if s.dragging() == Some(id) {
        tile = tile.opacity(0.35);
    }
    // Rune fades new tiles in by default: the one a drop just pinned appears at full strength.
    let tile = if s.landed == Some(id) { tile.transition(Transition::none()) } else { tile };
    let tile = drag::source(tile, id);
    if half {
        return tile;
    }
    let cell = el().key(format!("pin-cell-{}", id.0)).grow(1.0).min_w(drag::PIN_CELL).padding(3.0).child(tile);
    // The tile a drop just pinned takes the slot's place in the same frame the slot goes: the
    // snap of the moment. (An entry animation here started near invisible and read as a fade.)
    // Rune fades new tiles in by default, so the landed one says it wants no transition.
    // instant_changes: its icon too, which otherwise faded in from nothing after the tile snapped.
    if s.landed == Some(id) { cell.transition(Transition::none()).instant_changes() } else { cell }
}

/// The room the pins open for a dragged tab at `gap`: a subtle dashed pin slot (matching
/// `horizontal.html`'s `.slot.pin`, with no visible text).
fn pin_slot(s: &State, l: &Look) -> El {
    let (fill, border) = pin_slot_style(s, l, true);
    let slot = row()
        .key("slot")
        .w_full()
        .h(42.0)
        .center()
        .radius(s.theme.radius.control)
        .fill(fill)
        .border(1.0, border)
        .border_dash(4.0, 3.0)
        .transition(Transition::none())
        .on_layout(|s: &mut State, r: [f32; 4]| {
            let r = crate::sidebar_peek::to_main_rect(s, r);
            if s.pin_slot_rect != Some(r) {
                s.pin_slot_rect = Some(r);
            }
        });
    // It goes at once when the tab lands (no fade): the tile takes its place in the same frame.
    el().key("pin-slot").grow(1.0).min_w(drag::PIN_CELL).padding(3.0).transition(Transition::none()).child(slot)
}

/// True when the pointer has reached the sidebar's page-side boundary to pull a tab out toward
/// the page. Only activates near or past the boundary so normal horizontal drift during a sidebar
/// reorder never hides the insertion line.
#[cfg(test)]
pub(crate) fn is_pulling_out(d: drag::Drag, edge_x: f32) -> bool {
    let Some([x, _]) = d.at else { return false };
    if matches!(d.over, Some(Spot::Space(_))) {
        return false;
    }
    x >= edge_x - PULL_OUT_MARGIN
}

pub(crate) fn is_pulling_out_for(s: &State, d: drag::Drag) -> bool {
    if d.is_multi_tabs() {
        return false;
    }
    let Some([x, _]) = d.at else { return false };
    if matches!(d.over, Some(Spot::Space(_))) {
        return false;
    }
    pointer_at_sidebar_edge(s, x)
}

/// Whether `tab` can be dropped onto `space_id`: another normal space (never the tab's own space,
/// and never crossing the private browsing boundary).
pub(crate) fn can_drop_on_space(s: &State, tab: TabId, space_id: SpaceId) -> bool {
    if s.b.is_private(tab) {
        return false;
    }
    let Some(t) = s.b.tab(tab) else { return false };
    if t.space == space_id {
        return false;
    }
    s.b.space(space_id).is_some_and(|sp| !sp.private)
}

/// Whether a dragged tab, folder, or history entry can be dropped onto `space_id`.
pub(crate) fn can_drop_item_on_space(s: &State, item: drag::DragItem, space_id: SpaceId) -> bool {
    match item {
        drag::DragItem::Tab(tab) => can_drop_on_space(s, tab, space_id),
        drag::DragItem::Tabs { .. } => crate::selection_drag::can_drop_on_space(s, &s.drag_tabs, space_id),
        drag::DragItem::Folder(fid) => {
            let Some(src) = s.b.spaces.iter().find(|sp| sp.folder(fid).is_some()) else {
                return false;
            };
            if src.private || src.id == space_id {
                return false;
            }
            s.b.space(space_id).is_some_and(|sp| !sp.private)
        }
        drag::DragItem::History(_) => s.b.space(space_id).is_some_and(|sp| sp.private == s.b.in_private()),
    }
}

/// Resolves a pointer inside `spaces-zone` to the nearest eligible **visible** Space dot without
/// matching hidden dots or spilling into chevron arrows.
pub(super) fn space_dot_near_item(s: &State, item: drag::DragItem, wx: f32, wy: f32) -> Option<SpaceId> {
    let (win_w, win_h) = window_bounds(s);
    crate::spaces_footer::space_dot_near_item(s, item, wx, wy, win_w, win_h)
}

/// Whether `pins()` currently renders a full tile-shaped pin slot (as opposed to a full-row
/// vertical insertion bar) when `landing(s, true)` is active.
fn has_tile_pin_slot(s: &State, tab: TabId) -> bool {
    let sp = s.b.current();
    if sp.pinned.is_empty() {
        return true;
    }
    let width = s.theme.layout.sidebar_width - 20.0 + 6.0;
    let per = drag::pins_per_row(width);
    let mut cell_count = 0usize;
    let mut own_single = false;
    for (raw, &id) in sp.pinned.iter().enumerate() {
        match sp.split_of(id) {
            Some(x) if x.partner(id).is_some_and(|o| sp.pinned.iter().position(|p| *p == o).is_some_and(|oi| oi < raw)) => {}
            Some(_) => cell_count += 1,
            None => {
                if id == tab {
                    own_single = true;
                }
                cell_count += 1;
            }
        }
    }
    own_single || cell_count % per != 0
}

/// Shared bounding rect `[x, y, w, h]` (window points) of the 30×30 favicon-only floating drag
/// preview, used identically by inline `view()`, the live click-through `drag_overlay()`, and
/// `lifted_crosses_sidebar()`.
pub(crate) fn lifted_rect(s: &State, d: drag::Drag, live_at: Option<[f32; 2]>) -> Option<[f32; 4]> {
    lifted_rect_in(s, d, live_at, window_bounds(s))
}

fn lifted_rect_in(s: &State, d: drag::Drag, live_at: Option<[f32; 2]>, (win_w, win_h): (f32, f32)) -> Option<[f32; 4]> {
    if s.drop_preview.is_some() {
        return None;
    }
    let [x, y] = live_at.or(d.at)?;
    let sz = LIFTED_SIZE;
    let half = sz / 2.0;
    let clamp_x = |v: f32| v.clamp(4.0, (win_w - sz - 4.0).max(4.0));
    let clamp_y = |v: f32| v.clamp(4.0, (win_h - sz - 4.0).max(4.0));

    // Over an eligible visible Space dot: center horizontally just above the target dot with a crisp 6pt
    // gap (`dot_top - 36`) so the dot and its subtle halo are never covered.
    if let Some(Spot::Space(id)) = d.over
        && can_drop_item_on_space(s, d.item, id)
        && let Some(dot) = crate::spaces_footer::visible_space_dot_rect(s, id, win_w, win_h)
    {
        let left = clamp_x(dot[0] + dot[2] / 2.0 - half);
        let gap = if d.is_multi_tabs() { 8.0 } else { 6.0 };
        let top = clamp_y(dot[1] - sz - gap);
        return Some([left, top, sz, sz]);
    }

    let d_live = drag::Drag { at: Some([x, y]), ..d };
    let pulling_out = is_pulling_out_for(s, d_live);

    // Over a tile-shaped pin slot (including empty pins) inside the sidebar: center cleanly
    // inside the subtle dashed slot.
    if !pulling_out
        && let Some(tab) = d.tab_id()
        && landing(s, true).is_some()
        && has_tile_pin_slot(s, tab)
        && let Some(slot) = s.pin_slot_rect
        && slot[2] >= 36.0
        && (y - (slot[1] + slot[3] / 2.0)).abs() <= slot[3]
    {
        let left = clamp_x(slot[0] + slot[2] / 2.0 - half);
        let top = clamp_y(slot[1] + (slot[3] - sz) / 2.0);
        return Some([left, top, sz, sz]);
    }

    // Over a today-list insertion slot inside the sidebar: follow the pointer horizontally while
    // clearing the 6pt leading dot on the left of the insertion line (and staying free to cross
    // out of the sidebar toward the page for split view).
    let mut left = x - half;
    if !pulling_out && landing(s, false).is_some() {
        let sb_w = s.theme.layout.sidebar_width;
        let on_right = sidebar_on_right(s);
        let side_inset = if !s.sidebar && s.peek.is_visible() { crate::sidebar_peek::SIDE_INSET } else { 0.0 };
        let sb_x = if on_right { (win_w - side_inset - sb_w).max(side_inset) } else { side_inset };
        let slot_left = sb_x + 10.0;
        if !on_right || x > sidebar_edge(s) + 24.0 {
            left = left.max(slot_left + 7.0);
        }
    }
    Some([clamp_x(left), clamp_y(y - half), sz, sz])
}

/// True when the floating drag preview reaches or crosses the sidebar boundary (so it would clip
/// behind the native CEF page window unless drawn in the click-through drag overlay).
pub(crate) fn lifted_crosses_sidebar(s: &State, d: drag::Drag) -> bool {
    if matches!(d.item, drag::DragItem::History(_)) && s.b.active_split().is_none() {
        return false;
    }
    if is_pulling_out_for(s, d) {
        return true;
    }
    if matches!(d.over, Some(Spot::Space(_))) {
        return false;
    }
    let Some([left, _, w, _]) = lifted_rect(s, d, None) else { return false };
    let edge = sidebar_edge(s);
    if sidebar_on_right(s) {
        left < edge + 2.0
    } else {
        left + w > edge - 2.0
    }
}

/// Window bounds (width, height) in points, derived from the laid-out page slot when known.
fn window_bounds(s: &State) -> (f32, f32) {
    let g = s.theme.layout.gutter;
    let v = s.sidebar_shown.clamp(0.0, 1.0);
    let right_pad = if sidebar_on_right(s) { s.theme.layout.sidebar_width * v + g * (1.0 - v) } else { g };
    match s.slot {
        Some([x, y, w, h]) => (x + w + right_pad, y + h + g),
        None => crate::WINDOW,
    }
}

/// The lifted tab, drawn as a small 30×30 favicon-only floating badge with a subtle shadow and no
/// visible overlay text (matching `horizontal.html`). Drawn in the click-through drag overlay
/// above live pages (or at root headlessly), handing off instantaneously to the page's split drop
/// preview once `drop_preview` is active.
pub(super) fn lifted(s: &State, l: &Look, live_at: Option<[f32; 2]>, win_size: (f32, f32)) -> Option<El> {
    let d = s.drag?;
    let [left, top, sz, _] = lifted_rect_in(s, d, live_at, win_size)?;
    let d_live = drag::Drag { at: live_at.or(d.at), ..d };
    if let drag::DragItem::Tabs { lead, count } = d.item {
        let n = count.max(s.drag_tabs.len()).max(2);
        return Some(crate::selection_drag::stacked_lifted_badge(
            s,
            l,
            favicon(s, l, lead, 17.0),
            n,
            left,
            top,
        ));
    }
    let (label, glyph, already_open) = match d.item {
        drag::DragItem::Tab(tab) => {
            let t = s.b.tab(tab)?;
            let ao = is_pulling_out_for(s, d_live) && !crate::split::can_accept(s, tab);
            (t.label(), favicon(s, l, tab, 17.0), ao)
        }
        drag::DragItem::Tabs { .. } => unreachable!(),
        drag::DragItem::Folder(fid) => {
            let f = s.b.current().folder(fid)?;
            (f.name.clone(), icon(&icons::FOLDER, 16.0).color(l.ink), false)
        }
        drag::DragItem::History(count) => {
            let n = count.max(s.history_drag.len()).max(1);
            if n > 1 {
                (
                    format!("{n} history pages"),
                    text(n.to_string()).font(l.font(12.0, 700.0)).color(l.ink),
                    false,
                )
            } else if let Some((u, title)) = s.history_drag.first() {
                let host = lointain_core::history::host_label(u);
                (title.clone(), crate::history::site_glyph(s, &host, 18.0), false)
            } else {
                ("History page".into(), icon(&icons::HISTORY, 16.0).color(l.ink), false)
            }
        }
    };
    let border = if already_open {
        l.line
    } else if s.b.in_private() {
        crate::private::mark(l).alpha(if l.dark { 0.32 } else { 0.36 })
    } else if l.dark {
        Color::WHITE.alpha(0.14)
    } else {
        Color::BLACK.alpha(0.05)
    };
    let (sh1, sh2) = if l.dark {
        ((2.0, 6.0, Color::BLACK.alpha(0.34)), (6.0, 14.0, Color::BLACK.alpha(0.24)))
    } else {
        let ink = crate::look::color("#161820");
        ((2.0, 5.0, ink.alpha(0.08)), (6.0, 14.0, ink.alpha(0.06)))
    };
    let mut badge = row()
        .key("lifted")
        .label(label)
        .inert()
        // Every move lands at once: on the layout spring the badge trailed the hand.
        .instant_changes()
        // Gone the frame the tab lands, with no fade over the place it took.
        .transition(Transition::none())
        .size(sz, sz)
        .center()
        .radius(s.theme.radius.control)
        .fill(l.surface)
        .border(1.0, border)
        .shadow(sh1.0, sh1.1, sh1.2)
        .shadow(sh2.0, sh2.1, sh2.2)
        .child(glyph);
    if already_open {
        badge = badge.opacity(0.75);
    }
    Some(badge.pin(Some(left), Some(top), None, None))
}

/// Renders the lifted drag badge inside the live `peek_window` overlay, translating main-window
/// coordinates back into `peek_window`-local space.
pub(crate) fn lifted_in_peek_overlay(s: &State, l: &Look, live_local: Option<[f32; 2]>) -> Option<El> {
    let [dx, dy] = crate::sidebar_peek::overlay_offset(s);
    let live_main = live_local.map(|[x, y]| [x + dx, y + dy]);
    let win_size = crate::sidebar_peek::window_size(s);
    let badge = lifted(s, l, live_main, win_size)?;
    let d = s.drag?;
    let [left, top, _, _] = lifted_rect_in(s, d, live_main, win_size)?;
    Some(badge.pin(Some(left - dx), Some(top - dy), None, None))
}

/// A split with a pinned tab: one wide tile, its two tabs side by side as on screen.
fn pin_pair(s: &State, l: &Look, sp: lointain_core::Split, active: Option<TabId>) -> El {
    let on = active.is_some_and(|a| sp.has(a));
    let (fill, edge) = if s.b.in_private() {
        let m = crate::private::mark(l);
        (m.alpha(if l.dark { 0.08 } else { 0.07 }), if on { (1.0, m.alpha(0.45)) } else { (1.0, l.line) })
    } else if l.dark {
        (l.wash(0.06), if on { (1.0, l.space.alpha(0.40)) } else { (1.0, l.line) })
    } else {
        (crate::split::tray_fill(l), (0.0, Color::TRANSPARENT))
    };
    let mut pair = row()
        .key(format!("split-{}-{}", sp.a.0, sp.b.0))
        .role("group")
        .label("Split view")
        .h(42.0)
        .w_full()
        .padding(2.0)
        .gap(2.0)
        .center_y()
        .radius(s.theme.radius.control + 1.0)
        .fill(fill)
        .edge(edge)
        .child(pin_tile(s, l, sp.a, active == Some(sp.a), true));
    if !on {
        pair = pair.child(el().w(1.0).h(18.0).fill(l.line.alpha(0.7)));
    }
    let mut pair = pair.child(pin_tile(s, l, sp.b, active == Some(sp.b), true));
    if s.hover_preview.needs_anchor(sp.a) {
        pair = pair.on_layout(move |s: &mut State, rect: [f32; 4]| {
            s.hover_preview.set_anchor(sp.a, crate::sidebar_peek::to_main_rect(s, rect));
        });
    }
    // One grid cell, as wide as a pinned tab's, so the pins' drop places stay where they are.
    el().key(format!("pin-cell-{}", sp.a.0)).grow(1.0).min_w(drag::PIN_CELL).padding(3.0).child(pair)
}
