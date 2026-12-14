use lointain_core::TabId;
use rune::{Color, Cursor, El, Transition, Tx, el, icon, row, text};

use crate::drag::{self, Spot};
use crate::icons;
use crate::look::{Edges, Look};
use crate::state::State;

use super::pins::insert_line_color;
use super::{audio_button, favicon, hand, sidebar_active_fill, sidebar_hover, sidebar_icon, sidebar_ink, sidebar_regular};

/// A split's two tabs as one row, like the pair on screen: left (or top) page first, each half
/// its own tab (click to give it the keys, drag it out, close it). The half with the keys is lit.
pub(super) fn split_row(s: &State, l: &Look, sp: lointain_core::Split, active: Option<TabId>, is_first: bool) -> El {
    let pair_active = active.is_some_and(|a| sp.has(a));
    let (fill, edge) = if s.b.in_private() {
        let m = crate::private::mark(l);
        (m.alpha(if l.dark { 0.08 } else { 0.07 }), if pair_active { (1.0, m.alpha(0.40)) } else { (1.0, l.line) })
    } else if l.dark {
        (l.wash(0.05), if pair_active { (1.0, l.space.alpha(0.38)) } else { (1.0, l.line) })
    } else {
        (crate::split::tray_fill(l), (0.0, Color::TRANSPARENT))
    };
    let mut group = row()
        .key(format!("split-{}-{}", sp.a.0, sp.b.0))
        .role("group")
        .label("Split view")
        .w_full()
        .h(s.theme.layout.row_height)
        .padding(2.0)
        .gap(2.0)
        .center_y()
        .radius(s.theme.radius.control + 1.0)
        .fill(fill)
        .edge(edge)
        .child(tab_half(s, l, sp.a, active == Some(sp.a)));
    if !pair_active {
        group = group.child(el().w(1.0).h(16.0).fill(l.line.alpha(0.7)));
    }
    let mut group = group.child(tab_half(s, l, sp.b, active == Some(sp.b)));
    if s.hover_preview.needs_anchor(sp.a) {
        group = group.on_layout(move |s: &mut State, rect: [f32; 4]| {
            s.hover_preview.set_anchor(sp.a, crate::sidebar_peek::to_main_rect(s, rect));
        });
    }
    // No cross-fade transition so merging two tab rows into a split row never overlaps their labels.
    el().key(format!("tab-cell-{}", sp.a.0))
        .transition(Transition::none())
        .instant_changes()
        .w_full()
        .pt(if is_first { drag::ROW_TOP_FIRST } else { drag::ROW_PAD_Y })
        .pb(drag::ROW_PAD_Y)
        .child(group)
}

/// One tab's half of a split row.
fn tab_half(s: &State, l: &Look, id: TabId, active: bool) -> El {
    let Some(t) = s.b.tab(id) else { return el() };
    let dragging = s.dragging();
    let hovered = s.hovered == Some(id) && dragging.is_none();
    let focused = s.focused_tab == Some(id) && dragging.is_none();
    let chosen = s.tab_menu.as_ref().is_some_and(|m| m.targets_tab(id));
    let selected = s.is_tab_selected(id);
    let preserved = s.b.current().is_preserved(id);
    let show_close = t.open && (hovered || focused || chosen) && dragging.is_none();
    // A pair that is not on screen can be asleep, each half on its own.
    let asleep = !active && s.is_asleep(id);
    let base_label = if asleep { format!("{}, asleep", t.label()) } else { t.label() };
    let row_label = if selected { format!("{base_label}, selected") } else { base_label };
    let mut r = row()
        .key(format!("tab-{}", id.0))
        .role("tab")
        .label(row_label)
        .focusable(true)
        .press_on_return()
        .w(0.0)
        .grow(1.0)
        .h_full()
        .pl(7.0)
        .pr(if show_close { 3.0 } else { 7.0 })
        .gap(6.0)
        .center_y()
        .radius((s.theme.radius.control - 1.0).max(2.0))
        .focus_ring(2.0, 0.0, crate::split::focus_ring_color(l))
        .cursor(hand(s, Cursor::Pointer))
        .on_hover_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
            if inside {
                s.hovered = Some(id);
                crate::hover_preview::on_enter(s, id, tx);
            } else {
                if s.hovered == Some(id) {
                    s.hovered = None;
                }
                crate::hover_preview::on_leave(s, id, tx);
            }
        })
        .on_focus_within_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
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
        .on_press(move |s: &mut State, tx: &mut rune::Tx| s.click_sidebar_tab(id, tx.mods(), tx))
        .on_secondary_press_local(move |s: &mut State, p, tx| s.open_tab_menu(id, p, format!("tab-{}", id.0), tx));
    if selected {
        r = r.checked(true);
    }
    if chosen {
        r = r.on_layout(move |s: &mut State, rect: [f32; 4]| {
            if let Some(m) = &mut s.tab_menu
                && m.tab == id
                && m.anchor.iter().zip(rect).any(|(a, b)| (a - b).abs() > 0.5)
            {
                m.anchor = rect;
            }
        });
    }
    r = if active && s.b.in_private() {
        let m = crate::private::mark(l);
        r.fill(m.alpha(if l.dark { 0.22 } else { 0.16 })).border(1.0, m.alpha(0.45))
    } else if active {
        r.fill(if l.dark { l.ink.alpha(0.14) } else { sidebar_active_fill() }).shade(l.shadow_tab).edge(l.border_tab)
    } else if selected {
        r.fill(crate::tab_selection::selected_row_fill(s, l))
    } else if chosen {
        r.fill(if l.dark { l.wash(0.10) } else { Color::WHITE.alpha(0.55) })
    } else if s.hover_preview.highlights(id) {
        r.fill(if l.dark { l.wash(0.10) } else { Color::WHITE.alpha(0.75) })
    } else {
        r.hover_fill(if l.dark { l.wash(0.08) } else { Color::WHITE.alpha(0.52) })
    };
    if selected {
        r = r.child(crate::tab_selection::selected_marker(s, l, (s.theme.layout.row_height - 4.0).max(20.0)));
    }
    let failed = s.failed.contains(&id);
    let audio_ind = s.audio.indicator(s, id);
    let lead = if let Some(ind) = audio_ind {
        audio_button(s, l, id, ind, 20.0, 14.0, format!("tab-audio-{}", id.0))
    } else {
        let mut fav = favicon(s, l, id, 15.0);
        if t.loading || failed || asleep {
            fav = fav.opacity(if asleep { 0.48 } else { 0.45 });
        }
        fav
    };
    // Both pages are on screen: both titles read clearly, the one with the keys in semibold.
    let half_font = if active { l.font(12.0, 600.0) } else { l.font(12.0, 450.0) };
    let half_ink = if failed {
        l.muted
    } else if asleep {
        if l.dark { l.muted.alpha(0.76) } else { l.muted.alpha(0.84) }
    } else if active || (!l.dark && (hovered || chosen)) {
        if l.dark { l.ink.alpha(0.96) } else { l.ink }
    } else if l.dark {
        l.ink.alpha(0.78)
    } else {
        crate::split::tray_ink(l)
    };
    r = r.child(lead).child(text(t.label()).font(half_font).color(half_ink).truncate().grow(1.0));
    if show_close {
        let close_ic = if preserved { &icons::MINUS } else { &icons::CLOSE };
        let close_lbl = if preserved { "Close tab and keep link" } else { "Close tab" };
        let mut close_glyph = icon(close_ic, 11.0).color(l.muted);
        if !l.dark {
            close_glyph = close_glyph.group_color(l.ink);
        }
        r = r.child(
            row()
                .key(format!("tab-close-{}", id.0))
                .size(18.0, 18.0)
                .center()
                .radius(5.0)
                .role("button")
                .label(close_lbl)
                .focusable(true)
                .press_on_return()
                .hover_group()
                .hover_fill(if l.dark { l.wash(0.10) } else { sidebar_hover(l) })
                .on_press(move |s: &mut State| s.close(id))
                .child(close_glyph),
        );
    }
    if dragging == Some(id) {
        r = r.opacity(0.4);
    } else if s.is_in_drag_selection(id) {
        r = r.opacity(0.53);
    }
    drag::source(r, id)
}

fn tab_cell_key(id: u64) -> std::borrow::Cow<'static, str> {
    use std::borrow::Cow;
    use std::sync::OnceLock;
    static KEYS: OnceLock<Vec<String>> = OnceLock::new();
    let table = KEYS.get_or_init(|| (0..512).map(|i| format!("tab-cell-{i}")).collect());
    table.get(id as usize).map(|s| Cow::Borrowed(s.as_str())).unwrap_or_else(|| Cow::Owned(format!("tab-cell-{id}")))
}

/// `tab_row`, built again only when something it draws changed (`rune::memo`). Every key typed in
/// the bar or title update rebuilds the window while unchanged rows are reused in O(1), keeping
/// 200-tab redraws and bar typing fast (`RUNE_VERIFY_MEMO=strict` checks version completeness).
pub(super) fn kept_tab_row(s: &State, l: &Look, look_key: u64, id: TabId, active: bool, is_first: bool, nested: bool) -> El {
    let Some(t) = s.b.tab(id) else { return el() };
    let sp = s.b.current();
    let preserved = sp.is_preserved(id);
    let drag_active = s.drag.is_some();
    let hovered = !drag_active && s.hovered == Some(id);
    let focused = !drag_active && s.focused_tab == Some(id);
    let chosen = s.tab_menu.as_ref().is_some_and(|m| m.targets_tab(id));
    let audio_ind = s.audio.indicator(s, id);
    let audio_code = match audio_ind {
        None => 0u8,
        Some(crate::audio::Indicator::Playing) => 1,
        Some(crate::audio::Indicator::Muted { by_site: false }) => 2,
        Some(crate::audio::Indicator::Muted { by_site: true }) => 3,
    };
    let audio_lbl = audio_ind.map(|_| s.audio.button_label(s, id));
    let ext = (!s.extensions.is_empty()).then(|| {
        crate::extensions::extension_id_of_url(&t.url).map(|e| {
            let name = s.extensions.iter().find(|x| x.id == e).map(|x| x.name.as_str());
            (e, name, s.extension_icons.get(e).map(rune::Pixels::signature))
        })
    }).flatten();
    let tab_space_color = (!s.b.is_private(id)).then(|| s.b.space(t.space).map(|sp| sp.color(&l.t)));
    let flags: u32 = (u32::from(s.b.in_private()))
        | (u32::from(s.b.is_private(id)) << 1)
        | (u32::from(active) << 2)
        | (u32::from(is_first) << 3)
        | (u32::from(nested) << 4)
        | (u32::from(preserved) << 5)
        | (u32::from(t.open) << 6)
        | (u32::from(t.loading) << 7)
        | (u32::from(!active && s.is_asleep(id)) << 8)
        | (u32::from(hovered) << 9)
        | (u32::from(focused) << 10)
        | (u32::from(chosen) << 11)
        | (u32::from(s.is_tab_selected(id)) << 12)
        | (u32::from(s.drag.and_then(|d| d.over) == Some(Spot::PairKept(id))) << 13)
        | (u32::from(s.dragging() == Some(id)) << 14)
        | (u32::from(s.is_in_drag_selection(id)) << 15)
        | (u32::from(drag_active) << 16)
        | (u32::from(s.landed == Some(id)) << 17)
        | (u32::from(s.hover_preview.needs_anchor(id)) << 18)
        | (u32::from(s.hover_preview.highlights(id)) << 19)
        | (u32::from(s.failed.contains(&id)) << 20);
    let version = (
        look_key,
        s.theme.layout.row_height.to_bits(),
        s.theme.radius.control.to_bits(),
        flags,
        tab_space_color,
        &t.url,
        &t.title,
        t.saved_url.as_deref(),
        t.saved_title.as_deref(),
        s.icon(id).map(|px| px.signature()),
        (ext, audio_code, audio_lbl),
    );
    rune::memo(tab_cell_key(id.0), version, || tab_row(s, l, id, active, is_first, nested))
}

fn tab_row(s: &State, l: &Look, id: TabId, active: bool, is_first: bool, nested: bool) -> El {
    let Some(t) = s.b.tab(id) else { return el() };
    let sp = s.b.current();
    let preserved = sp.is_preserved(id);
    let away = preserved && t.is_away();
    let resting = preserved && !t.open;
    // Asleep (open, out of view, no page) dims as a resting link does: dim means no page is
    // running, and the bookmark glyph alone means kept.
    let asleep = !active && s.is_asleep(id);
    let dim = resting || asleep;
    let dragging = s.dragging();
    let hovered = s.hovered == Some(id) && s.drag.is_none();
    let focused = s.focused_tab == Some(id) && s.drag.is_none();
    let chosen = s.tab_menu.as_ref().is_some_and(|m| m.targets_tab(id));
    let selected = s.is_tab_selected(id);
    let pairing_over = s.drag.and_then(|d| d.over) == Some(Spot::PairKept(id));

    let base_label = if asleep { format!("{}, asleep", t.label()) } else { t.label() };
    let row_label = if selected { format!("{base_label}, selected") } else { base_label };
    let mut r = row()
        .key(format!("tab-{}", id.0))
        .role("tab")
        .label(row_label)
        .focusable(true)
        .press_on_return()
        .w_full()
        .h(s.theme.layout.row_height)
        .pl(4.0)
        .pr(5.0)
        .gap(3.0)
        .center_y()
        .radius(s.theme.radius.control)
        .cursor(hand(s, Cursor::Pointer))
        .on_hover_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
            if inside {
                s.hovered = Some(id);
                crate::hover_preview::on_enter(s, id, tx);
            } else {
                if s.hovered == Some(id) {
                    s.hovered = None;
                }
                crate::hover_preview::on_leave(s, id, tx);
            }
        })
        .on_focus_within_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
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
        .on_press(move |s: &mut State, tx: &mut rune::Tx| s.click_sidebar_tab(id, tx.mods(), tx))
        .on_secondary_press_local(move |s: &mut State, p, tx| s.open_tab_menu(id, p, format!("tab-{}", id.0), tx));
    if selected {
        r = r.checked(true);
    }
    let needs_hover_anchor = s.hover_preview.needs_anchor(id);
    if chosen || needs_hover_anchor {
        r = r.on_layout(move |s: &mut State, rect: [f32; 4]| {
            let rect = crate::sidebar_peek::to_main_rect(s, rect);
            if let Some(m) = &mut s.tab_menu
                && m.targets_tab(id)
                && m.anchor.iter().zip(rect).any(|(a, b)| (a - b).abs() > 0.5)
            {
                m.anchor = rect;
            }
            s.hover_preview.set_anchor(id, rect);
        });
    }
    if pairing_over {
        r = r
            .fill(if l.dark { l.wash(0.11) } else { l.ink.alpha(0.06) })
            .border(1.0, insert_line_color(s, l));
    } else if active && s.b.in_private() {
        let m = crate::private::mark(l);
        r = r.fill(m.alpha(0.16)).border(1.0, m.alpha(0.35));
    } else if active {
        r = r.fill(if l.dark { l.ink.alpha(0.11) } else { sidebar_active_fill() }).shade(l.shadow_tab).edge(l.border_tab);
    } else if selected {
        r = r.fill(crate::tab_selection::selected_row_fill(s, l));
    } else if chosen {
        r = r.fill(if l.dark { l.wash(0.08) } else { l.ink.alpha(0.05) });
    } else if s.hover_preview.highlights(id) {
        r = r.fill(if l.dark { l.wash(0.08) } else { l.ink.alpha(0.055) });
    } else {
        r = r.hover_fill(if l.dark { l.wash(0.06) } else { sidebar_hover(l) });
    }
    if selected {
        r = r.child(crate::tab_selection::selected_marker(s, l, s.theme.layout.row_height));
    }

    // Left 21×23 marker slot:
    // - Kept navigated away: return arrow (`RETURN_ORIGIN`), click returns to original URL.
    // - Kept at original (open or muted): persistent small filled bookmark (`BOOKMARK_FILLED`), click releases to regular.
    // - Regular: outline bookmark (`BOOKMARK`) on hover/focus/chosen only (zero-cost spacer at rest for 200-tab perf).
    let mark_el = if away {
        let c = if s.b.in_private() {
            crate::private::mark_ink(l)
        } else if l.dark {
            l.ink
        } else {
            l.ink.alpha(0.85)
        };
        row()
            .key(format!("tab-mark-{}", id.0))
            .size(21.0, 23.0)
            .center()
            .radius(6.0)
            .role("button")
            .label("Return to original URL")
            .focusable(true)
            .press_on_return()
            .hover_fill(if l.dark { l.wash(0.10) } else { sidebar_hover(l) })
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .on_press(move |s: &mut State| s.return_to_original(id))
            .child(icon(&icons::RETURN_ORIGIN, 13.5).color(c))
    } else if preserved {
        let base_c = if s.b.in_private() {
            crate::private::mark_ink(l)
        } else if l.dark {
            l.muted
        } else {
            sidebar_icon(l)
        };
        let alpha = if hovered || focused || chosen {
            1.0
        } else if dim {
            0.55
        } else {
            0.72
        };
        let mut g = icon(&icons::BOOKMARK_FILLED, 13.0).color(base_c.alpha(alpha));
        if !l.dark {
            g = g.group_color(l.ink);
        }
        row()
            .key(format!("tab-mark-{}", id.0))
            .size(21.0, 23.0)
            .center()
            .radius(6.0)
            .role("button")
            .label("Move to regular tabs")
            .focusable(true)
            .press_on_return()
            .hover_group()
            .hover_fill(if l.dark { l.wash(0.10) } else { sidebar_hover(l) })
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .on_press(move |s: &mut State| s.release_tab(id))
            .child(g)
    } else if (hovered || focused || chosen) && s.drag.is_none() {
        let mut g = icon(&icons::BOOKMARK, 13.0).color(if l.dark { l.muted } else { sidebar_icon(l) });
        if !l.dark {
            g = g.group_color(l.ink);
        }
        row()
            .key(format!("tab-mark-{}", id.0))
            .size(21.0, 23.0)
            .center()
            .radius(6.0)
            .role("button")
            .label("Keep link")
            .focusable(true)
            .press_on_return()
            .hover_group()
            .hover_fill(if l.dark { l.wash(0.10) } else { sidebar_hover(l) })
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .on_press(move |s: &mut State| s.keep_tab(id))
            .child(g)
    } else {
        el().size(21.0, 23.0).shrink_by(0.0)
    };

    let failed = s.failed.contains(&id);
    let mut fav = if failed {
        // The page didn't load: say so where the icon would be.
        row().size(16.0, 16.0).center().radius(4.0).fill(l.accent.alpha(0.2)).child(text("!").font(l.font(11.0, 800.0)).color(l.accent))
    } else {
        favicon(s, l, id, 16.0)
    };
    if t.loading || dim {
        fav = fav.opacity(if dim { 0.48 } else { 0.45 });
    }
    let ink = if failed {
        l.muted
    } else if dim {
        if l.dark { l.muted.alpha(0.76) } else { l.muted.alpha(0.84) }
    } else if active || (!l.dark && (hovered || chosen)) {
        l.ink
    } else if l.dark {
        l.ink.alpha(0.78)
    } else {
        sidebar_ink(l)
    };
    let row_font = if active {
        l.strong()
    } else if l.dark {
        l.body()
    } else {
        sidebar_regular(l)
    };
    r = r
        .child(mark_el)
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .gap(8.0)
                .center_y()
                .child(fav.shrink_by(0.0))
                .child(text(t.label()).font(row_font).color(ink).truncate().grow(1.0)),
        );
    if failed {
        r = r.label(format!("{} (did not load)", t.label()));
    }
    let audio_ind = s.audio.indicator(s, id);
    let show_close = t.open && (hovered || active || focused || chosen) && s.drag.is_none();
    if let Some(ind) = audio_ind {
        r = r.child(audio_button(s, l, id, ind, 22.0, 14.5, format!("tab-audio-{}", id.0)));
    }
    if show_close {
        let close_color = if !l.dark && !hovered && !focused && !chosen { l.muted.alpha(0.68) } else { l.muted };
        let close_ic = if preserved { &icons::MINUS } else { &icons::CLOSE };
        let close_lbl = if preserved { "Close tab and keep link" } else { "Close tab" };
        let mut close_glyph = icon(close_ic, 14.0).color(close_color);
        if !l.dark {
            close_glyph = close_glyph.group_color(l.ink);
        }
        r = r.child(
            row()
                .key(format!("tab-close-{}", id.0))
                .size(22.0, 23.0)
                .center()
                .radius(6.0)
                .role("button")
                .label(close_lbl)
                .focusable(true)
                .press_on_return()
                .hover_group()
                .hover_fill(if l.dark { l.wash(0.10) } else { sidebar_hover(l) })
                .on_press(move |s: &mut State| s.close(id))
                .child(close_glyph),
        );
    } else if audio_ind.is_some() {
        // Reserve the close button's width when a speaker is shown so hovering the row never
        // shifts the speaker horizontally (silent unmuted rows have zero trailing gutter).
        r = r.child(el().size(22.0, 23.0).shrink_by(0.0));
    }
    if dragging == Some(id) {
        // Its place stays, faint, so the list does not jump while the tab is lifted.
        r = r.opacity(0.4).fill(l.wash(0.04));
    } else if s.is_in_drag_selection(id) {
        // Dim every selected source tab in place during a multi-tab drag (`.moving .selected`).
        r = r.opacity(0.53);
    }
    let r = drag::source(r, id);
    let mut cell = el()
        .w_full()
        .pt(if is_first { drag::ROW_TOP_FIRST } else { drag::ROW_PAD_Y })
        .pb(drag::ROW_PAD_Y)
        .child(r);
    if nested {
        cell = cell.pl(16.0);
    }
    let cell = if s.drag.is_some() { cell.instant_changes() } else { cell };
    // Only the tab a drop just landed slides in: a space switch or split merge snaps cleanly
    // without cross-fading overlapping labels.
    if s.landed == Some(id) { cell.transition(Transition::offset(0.0, -6.0).combined(Transition::opacity())) } else { cell.transition(Transition::none()) }
}

/// The open row-height slot where a dragged tab will land in today's list: transparent room so
/// neighbouring rows part cleanly, with a thin 2pt horizontal insertion line and a 6pt circular
/// leading dot on the left (no box fill, no border, no visible text).
pub(super) fn row_slot(s: &State, l: &Look, is_first: bool) -> El {
    let line_c = insert_line_color(s, l);
    let row_h = s.theme.layout.row_height;
    let dot = el()
        .key("slot-dot")
        .size(6.0, 6.0)
        .radius(3.0)
        .fill(line_c)
        .absolute(0.0, (row_h - 6.0) / 2.0)
        .transition(Transition::none());
    let line = el()
        .key("slot-line")
        .w_full()
        .h(2.0)
        .radius(1.0)
        .fill(line_c)
        .transition(Transition::none());
    let box_el = row()
        .key("slot")
        .w_full()
        .h(row_h)
        .center_y()
        .transition(Transition::none())
        .child(line)
        .child(dot);
    el().key("row-slot")
        .w_full()
        .pt(if is_first { drag::ROW_TOP_FIRST } else { drag::ROW_PAD_Y })
        .pb(drag::ROW_PAD_Y)
        .transition(Transition::none())
        .child(box_el)
}
