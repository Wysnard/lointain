use lointain_core::TabId;
use rune::{Color, Cursor, El, Transition, Tx, el, row, text};

use crate::drag::{self, Spot};
use crate::icons;
use crate::look::{Edges, Look};
use lointain_ui::tab_row::{self, Mark, TabRow};
use crate::state::State;

use super::pins::insert_line_color;
use super::row_motion::{self, Arrival};
use super::{audio_button, favicon, hand, sidebar_on_right};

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
    tab_row::cell(group, is_first, false).key(format!("tab-cell-{}", sp.a.0)).transition(Transition::none()).instant_changes()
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
    let number = crate::tab_numbers::of(s, id);
    // A pair that is not on screen can be asleep, each half on its own.
    let asleep = !active && s.is_asleep(id);
    let base_label = if asleep { format!("{}, asleep", t.label()) } else { t.label() };
    let row_label = if selected { format!("{base_label}, selected") } else { base_label };
    let line = TabRow::new(l)
        .half(true)
        .active(active)
        .pointed(hovered)
        .focused(focused)
        .chosen(chosen)
        .previewed(s.hover_preview.highlights(id))
        .has_keys(s.sidebar_keys.on_tab(id))
        .kept(preserved)
        .open(t.open)
        .busy(dragging.is_some())
        .asleep(asleep)
        .loading(t.loading)
        .failed(s.failed.contains(&id))
        .picked(selected)
        .private(s.b.in_private());
    let title = if crate::agent_task::working(s, id) {
        line.title_after(icons::agent_el(l, lointain_core::claude_code::NAME, 14.0), t.label())
    } else if let Some(ind) = s.audio.indicator(s, id) {
        line.title_after(audio_button(s, l, id, ind, 20.0, 14.0, format!("tab-audio-{}", id.0)), t.label())
    } else {
        line.title(favicon(s, l, id, 15.0), t.label())
    };
    let close = if number.is_some() { None } else { line.close() };
    let close = close.map(|b| b.key(format!("tab-close-{}", id.0)).label("Close tab").on_press(move |s: &mut State| s.close(id)));
    let end = if close.is_some() { 3.0 } else { 7.0 };
    let r = line.view([Some(title), number.map(|keys| line.number(&keys)), close]).pr(end).focus_ring(2.0, 0.0, crate::split::focus_ring_color(l));
    let mut r = opens_tab(s, r, id).label(row_label);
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
    if dragging == Some(id) {
        r = r.opacity(0.4);
    } else if s.is_in_drag_selection(id) {
        r = r.opacity(0.53);
    }
    drag::source(r, id)
}

/// What pointing at a tab's row, moving the focus to it and pressing it do, whole or half.
fn opens_tab(s: &State, r: El, id: TabId) -> El {
    r.key(format!("tab-{}", id.0))
        .role("tab")
        .focusable(true)
        .press_on_return()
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
        .on_secondary_press_local(move |s: &mut State, p, tx| s.open_tab_menu(id, p, format!("tab-{}", id.0), tx))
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
        | (u32::from(s.failed.contains(&id)) << 20)
        | (u32::from(s.sidebar_keys.on_tab(id)) << 21)
        | (u32::from(crate::agent_task::working(s, id)) << 22)
        | (u32::from(s.row_motion.borrow().beat_of_tab(id)) << 23)
        | ((s.row_motion.borrow().arrival_of(id) as u32) << 26)
        | (u32::from(s.row_motion.borrow().went_out(id)) << 28);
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
        crate::tab_numbers::of(s, id),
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
    let failed = s.failed.contains(&id);
    let line = TabRow::new(l)
        .active(active)
        .pointed(hovered)
        .focused(focused)
        .chosen(chosen)
        .previewed(s.hover_preview.highlights(id))
        .has_keys(s.sidebar_keys.on_tab(id))
        .kept(preserved)
        .away(away)
        .open(t.open)
        .busy(s.drag.is_some())
        .asleep(dim)
        .loading(t.loading)
        .failed(failed)
        .picked(selected)
        .over(pairing_over)
        .private(s.b.in_private());

    let mark = line.mark();
    let does = |e: El, label: &str| e.key(format!("tab-mark-{}", id.0)).label(label.to_string());
    let mark = match line.marks() {
        Mark::Back => does(mark, "Return to original URL").on_press(move |s: &mut State| s.return_to_original(id)),
        Mark::Release => does(mark, "Stop keeping").on_press(move |s: &mut State| s.release_tab(id)),
        Mark::Keep => does(mark, "Keep").on_press(move |s: &mut State| s.keep_tab(id)),
        Mark::None => mark,
    };
    let fav = if failed {
        // The page didn't load: say so where the icon would be.
        row().size(16.0, 16.0).center().radius(4.0).fill(l.accent.alpha(0.2)).child(text("!").font(l.font(11.0, 800.0)).color(l.accent))
    } else {
        favicon(s, l, id, 16.0)
    };
    let audio = s.audio.indicator(s, id).map(|ind| audio_button(s, l, id, ind, 22.0, 14.5, format!("tab-audio-{}", id.0)));
    let end = if let Some(keys) = crate::tab_numbers::of(s, id) {
        Some(line.number(&keys))
    } else if crate::agent_task::working(s, id) && !line.lit() {
        // The agent is on this page: its mark, in the close button's place until that is wanted.
        Some(row().key(format!("tab-agent-{}", id.0)).size(22.0, 23.0).center().shrink_by(0.0).child(icons::agent_el(l, lointain_core::claude_code::NAME, 12.0)))
    } else if let Some(close) = line.close() {
        Some(close.key(format!("tab-close-{}", id.0)).label("Close tab").on_press(move |s: &mut State| s.close(id)))
    } else {
        // With a speaker shown, the button's room stays, so pointing at the row never shifts it.
        audio.is_some().then(|| line.no_close())
    };

    let r = line.view([Some(mark), Some(line.title(fav, t.label())), audio, end]);
    let mut r = opens_tab(s, r, id).label(row_label);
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
    if failed {
        r = r.label(format!("{} (did not load)", t.label()));
    }
    if dragging == Some(id) {
        // Its place stays, faint, so the list does not jump while the tab is lifted.
        r = r.opacity(0.4).fill(l.wash(0.04));
    } else if s.is_in_drag_selection(id) {
        // Dim every selected source tab in place during a multi-tab drag (`.moving .selected`).
        r = r.opacity(0.53);
    }
    // Its icon, title and buttons are there with it: left alone, Rune fades each of them in.
    let mut r = drag::source(r, id).instant_entrances().child_exit(Transition::none());
    if active || s.row_motion.borrow().went_out(id) {
        r = r.motion(rune::Spring::NONE);
    }
    let cell = tab_row::cell(r, is_first, nested);
    let cell = if s.drag.is_some() { cell.instant_changes() } else { cell };
    // A row sets off a beat after the one above it, and a new one arrives in its own way: a drop,
    // a space switch and a split merge are simply there (`row_motion.rs`).
    let motion = s.row_motion.borrow();
    let arrival = if s.drag.is_some() { Arrival::Whole } else { motion.arrival_of(id) };
    let cell = cell
        .frame_motion(row_motion::after(motion.beat_of_tab(id)))
        .transition(row_motion::arrive(arrival, s.theme.layout.sidebar_width, sidebar_on_right(s)));
    // Moved to a folder or another section without the mouse, it travels there from its old
    // place. A dragged row does not: the hand has already brought it.
    if s.drag.is_some() { cell } else { cell.matched(format!("row-{}", id.0)).matched_motion(row_motion::ROW) }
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
    tab_row::cell(box_el, is_first, false).key("row-slot").transition(Transition::none())
}
