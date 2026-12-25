use lointain_core::TabId;
use lointain_core::history::{
    ClearRange, DateFilter, HistoryGroup, HistoryRow, HistorySort, LocalDate, TimelineGroup, site_badge,
};
use lointain_ui::dialog::Dialog;
use lointain_ui::dropdown::{Dropdown, MENUS};
use lointain_ui::field::Field;
use lointain_ui::inputs::Checkbox;
use lointain_ui::labels::Badge;
use lointain_ui::menu::{self, MenuItem};
use lointain_ui::button::{Button, IconButton, Size};
use rune::{
    Align, Color, Cursor, El, GrowthSpec, Key, PointerEvent, ScrollSpec, Side, TextEdit, Transition, Tx, col, el,
    icon, row, spacer, text,
};

use super::{
    HistoryModal, LIST_KEY, RowContextMenu, MenuEntry, SEARCH_KEY, Shown, apply_menu_entry, ensure_history_active, filter_entries,
};
use crate::drag::{Drag, DragItem};
use crate::icons;
use crate::look::{Edges, Look, color, mix_oklab};
use crate::state::State;

// ---- Visual helpers ----------------------------------------------------------------------------

fn quiet_line(l: &Look) -> Color {
    if l.dark { l.line } else { color("#ECECEE") }
}

fn control_border(l: &Look) -> Color {
    if l.dark { l.line } else { color("#E5E5E6") }
}

fn muted_ink(l: &Look) -> Color {
    if l.dark { mix_oklab(l.muted, l.ink, 0.22) } else { color("#72747A") }
}

fn row_hover_bg(l: &Look) -> Color {
    if l.dark { l.wash(0.08) } else { color("#F5F5F5") }
}

fn row_selected_bg(l: &Look) -> Color {
    if l.dark { l.space.alpha(0.14) } else { color("#F2F2F3") }
}

fn rail_color(l: &Look) -> Color {
    if l.dark { l.line } else { color("#E5E5E6") }
}

fn danger_hover_ink(l: &Look) -> Color {
    if l.dark { l.danger_tone().ink } else { color("#A1372A") }
}

/// Renders a 20×20 site glyph/favicon for a history row or drag badge.
pub(crate) fn site_glyph(s: &State, host: &str, size: f32) -> El {
    let radius = (size * 0.25).max(4.0);
    if let Some(px) = s.host_icons.get(host) {
        return el().size(size, size).radius(radius).pixels(px).shrink_by(0.0);
    }
    if let Some(px) = icons::host_pixels(host) {
        return icons::brand_el(px, size, radius).shrink_by(0.0);
    }
    let (letter, hex) = site_badge(host);
    row()
        .size(size, size)
        .center()
        .radius(radius)
        .fill(color(hex))
        .shrink_by(0.0)
        .child(text(letter).font(rune::TextStyle::new((size * 0.6).max(10.0), 650.0)).color(Color::WHITE))
}

// ---- Main view ---------------------------------------------------------------------------------

/// Renders the native History Timeline tab (`lointain://history`) inside the page card or split pane.
pub fn view(s: &State, l: &Look, width_override: Option<f32>, height_override: Option<f32>) -> El {
    let card_w = width_override.unwrap_or_else(|| {
        let measured = s.history_ui.card_size.get()[0];
        if measured > 100.0 {
            measured
        } else {
            s.slot.map(|r| r[2]).unwrap_or(1040.0)
        }
    });
    let card_h = height_override.unwrap_or_else(|| {
        let measured = s.history_ui.card_size.get()[1];
        if measured > 40.0 {
            measured
        } else {
            s.slot.map(|r| r[3]).unwrap_or(840.0)
        }
    });
    let compact = card_w < 580.0;
    let narrow = card_w < 440.0;
    let stacked_toolbar = card_w < 410.0;
    let short = card_h < 280.0;


    let divider = quiet_line(l);
    let header = header_bar(s, l, compact, narrow, stacked_toolbar, short);
    let toolbar = toolbar_bar(s, l, compact, stacked_toolbar, short);
    let range_bar = (s.history_ui.date == DateFilter::Custom).then(|| custom_range_bar(s, l, compact, stacked_toolbar, short));

    let list_pad_x = if compact { 8.0 } else { 20.0 };
    let list_content = match &s.history_ui.listing.shown {
        // Not read yet: neither rows nor a word about there being none.
        None => col().w_full(),
        Some(shown) if shown.timeline.rows.is_empty() => empty_state(s, l),
        Some(shown) => {
            let (theme, count) = (l.clone(), shown.timeline.items(shown.rows.len()));
            let row_h = if compact { 41.0 } else { 42.0 };
            let list = col()
                .key("history-rows")
                .w_full()
                .min_w(0.0)
                .growth(GrowthSpec::default())
                .virtual_rows(
                    count,
                    row_h,
                    |s: &State, i| match s.history_ui.listing.shown.as_ref().and_then(|sh| sh.at(i).map(|at| (sh, at))) {
                        Some((sh, (group, Some(row)))) => format!("item-{}", sh.row_key(group, row)).into(),
                        Some((sh, (group, None))) => format!("item-{}", sh.timeline.groups[group].key).into(),
                        None => format!("item-{i}").into(),
                    },
                    move |s: &State, i| list_item(s, &theme, i, compact, narrow, stacked_toolbar),
                )
                .virtual_rows_version(shown.version)
                .virtual_rows_append_only()
                .scroll_anchor_off_top()
                .on_visible_rows(|s: &mut State, seen| {
                    s.history_ui.listing.seen = seen.end;
                    false
                });
            col().w_full().min_w(0.0).px(list_pad_x).pb(16.0).child(list)
        }
    };

    let scroll_cell = s.history_ui.scroll_y.clone();
    let list_scroll = col()
        .key(LIST_KEY)
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .on_scroll_offset(move |pos| scroll_cell.set(pos.offset[1]))
        .child(list_content);

    let mut body = col()
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .min_h(0.0)
        .child(toolbar);
    if let Some(rb) = range_bar {
        body = body.child(rb);
    }
    if s.b.in_private() {
        body = body.child(private_notice(l, compact));
    }
    body = body.child(list_scroll);
    if s.history_ui.multi {
        body = body.child(bulk_footer(s, l, compact, stacked_toolbar, short));
    }

    let size_cell = s.history_ui.card_size.clone();
    let mut root = col()
        .key("history-root")
        .role("region")
        .label("History")
        .grow(1.0)
        .w_full()
        .min_w(0.0)
        .h_full()
        .radius(s.theme.radius.page)
        .clip_rounded(s.theme.radius.page)
        .fill(l.page)
        .shade(if s.b.in_private() { Some(crate::private::page_glow(l)) } else { l.shadow_page })
        .edge(if s.b.in_private() { crate::private::page_edge(l) } else { l.border_page })
        .on_layout(move |_s: &mut State, r: [f32; 4]| size_cell.set([r[2], r[3]]))
        .child(header)
        .child(el().w_full().h(1.0).fill(divider))
        .child(body);

    // Floating overlays inside the History card: toolbar dropdown, row context menu, modals.
    if let Some(ctx) = &s.history_ui.context {
        root = root.child(context_menu_layer(s, l, ctx));
    }
    if let Some(modal) = &s.history_ui.modal {
        root = root.child(modal_layer(s, l, modal, card_w, card_h));
    }
    root
}

// ---- Header, toolbar & custom range bars --------------------------------------------------------

fn header_bar(s: &State, l: &Look, compact: bool, narrow: bool, stacked: bool, short: bool) -> El {
    let badge_bg = if l.dark { l.space.alpha(0.24) } else { color("#F2F2F2") };
    let badge_fg = if l.dark { l.space } else { l.ink };
    let badge_sz = if short { 23.0 } else { 25.0 };
    let badge = row()
        .key("history-header-badge")
        .size(badge_sz, badge_sz)
        .center()
        .radius(7.0)
        .fill(badge_bg)
        .shrink_by(0.0)
        .child(icon(&icons::HISTORY, if short { 14.0 } else { 15.0 }).color(badge_fg));

    let mut search_box = Field::new(l, SEARCH_KEY, "Search history", &s.history_ui.search)
        .placeholder("Search history")
        .small()
        .icon(&icons::SEARCH)
        .on_change(|s: &mut State, tx| {
            ensure_history_active(s);
            s.history_ui.on_filter_changed();
            tx.instant();
        })
        .on_key(|s: &mut State, ev, tx| {
            let clears = ev.key == Key::Escape && !s.history_ui.search.text.is_empty();
            if clears {
                s.history_ui.search = TextEdit::new("");
                s.history_ui.on_filter_changed();
                tx.animated();
            }
            clears
        })
        .edit(|s: &mut State| &mut s.history_ui.search)
        .key("history-search-box");
    search_box = if stacked {
        search_box.w_full().min_w(0.0)
    } else if narrow {
        search_box.grow(1.0).min_w(100.0).max_w(190.0)
    } else if compact {
        search_box.grow(1.0).min_w(130.0).max_w(215.0)
    } else {
        search_box.w(240.0)
    };
    if !s.history_ui.search.text.is_empty() {
        search_box = search_box.child(
            IconButton::new(l, &icons::CLOSE, "Clear search").small().press(|s: &mut State, tx: &mut rune::Tx| {
                s.history_ui.search = TextEdit::new("");
                s.history_ui.on_filter_changed();
                tx.animated();
            }).key("history-search-clear"),
        );
    }

    let mut clear_btn = row()
        .key("history-clear-btn")
        .role("button")
        .label("Clear history")
        .focusable(true)
        .press_on_return()
        .h(if short { 28.0 } else { 31.0 })
        .px(if compact { 8.0 } else { 9.0 })
        .gap(6.0)
        .center()
        .radius(7.0)
        .cursor(Cursor::Pointer)
        .hover_fill(l.wash(0.06))
        .shrink_by(0.0)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            ensure_history_active(s);
            s.history_ui.filters_open = false;
            s.history_ui.menu_sel = None;
            s.history_ui.context = None;
            s.history_ui.modal = Some(HistoryModal::ClearHistory {
                range: ClearRange::LastHour });
            tx.animated();
        })
        .child(icon(&icons::TRASH, 14.5).color(muted_ink(l)));
    if !compact {
        clear_btn = clear_btn.child(
            text("Clear history")
                .font(l.font(12.0, 450.0))
                .color(if l.dark { l.muted } else { color("#65666B") }),
        );
    }

    let title = text("History")
        .font(l.font(if compact { 14.0 } else { 15.0 }, 640.0).tracking(-0.25))
        .color(l.ink)
        .shrink_by(0.0);

    if stacked {
        let top_row = row()
            .w_full()
            .h(if short { 26.0 } else { 30.0 })
            .gap(7.0)
            .center_y()
            .child(badge)
            .child(title)
            .child(spacer())
            .child(clear_btn);
        return col()
            .key("history-header")
            .w_full()
            .px(10.0)
            .pt(if short { 6.0 } else { 10.0 })
            .pb(if short { 6.0 } else { 8.0 })
            .gap(if short { 5.0 } else { 8.0 })
            .shrink_by(0.0)
            .child(top_row)
            .child(search_box);
    }

    row()
        .key("history-header")
        .w_full()
        .h(if short { 40.0 } else { 53.0 })
        .px(if compact { 10.0 } else { 16.0 })
        .gap(if compact { 6.0 } else { 9.0 })
        .center_y()
        .shrink_by(0.0)
        .child(badge)
        .child(title)
        .child(spacer())
        .child(search_box)
        .child(clear_btn)
}

fn toolbar_bar(s: &State, l: &Look, compact: bool, stacked: bool, short: bool) -> El {
    let btn_h = if short { 28.0 } else { 30.0 };
    let size = Size::Small;
    let multi = s.history_ui.multi;
    let mut toggle_sel = row()
        .key("history-select-btn")
        .role("button")
        .label(if multi { "Done" } else { "Select" })
        .focusable(true)
        .press_on_return()
        .h(btn_h)
        .px(if compact { 8.0 } else { 10.0 })
        .center()
        .radius(7.0)
        .hover_fill(l.wash(0.07))
        .cursor(Cursor::Pointer)
        .shrink_by(0.0)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            ensure_history_active(s);
            s.history_ui.filters_open = false;
            s.history_ui.menu_sel = None;
            s.history_ui.context = None;
            s.history_ui.multi = !s.history_ui.multi;
            s.history_ui.selected.clear();
            tx.animated();
        })
        .child(
            text(if multi { "Done" } else { "Select" })
                .font(l.font(if compact { 11.0 } else { 12.0 }, 500.0))
                .color(if multi { l.ink } else if l.dark { l.muted } else { color("#505157") }),
        );
    if multi {
        toggle_sel = toggle_sel.fill(if l.dark { l.wash(0.12) } else { color("#EEEEEE") });
    }

    if stacked {
        let open = s.history_ui.filters_open;
        let active_count = usize::from(s.history_ui.date != DateFilter::All)
            + usize::from(s.history_ui.sort != HistorySort::MostRecent)
            + usize::from(s.history_ui.group != HistoryGroup::ByDate);
        let bg = if open {
            if l.dark { l.wash(0.10) } else { color("#F2F2F3") }
        } else {
            l.surface
        };
        let aria = format!(
            "Filters: {}, {}, {}",
            s.history_ui.date.label(),
            s.history_ui.sort.label(),
            s.history_ui.group.label()
        );
        let mut filters_btn = row()
            .key("history-filters-btn")
            .role("button")
            .label(aria)
            .expanded(open)
            .focusable(true)
            .press_on_return()
            .h(btn_h)
            .px(8.0)
            .gap(5.0)
            .center_y()
            .radius(7.0)
            .fill(bg)
            .border(1.0, control_border(l))
            .hover_fill(if l.dark { l.wash(0.08) } else { color("#F6F6F7") })
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .on_press(|s: &mut State, tx: &mut rune::Tx| {
                ensure_history_active(s);
                s.history_ui.context = None;
                s.history_ui.filters_open = !s.history_ui.filters_open;
                s.history_ui.menu_sel = None;
                if s.history_ui.filters_open && tx.focus_visible() {
                    s.history_ui.menu_sel = Some(0);
                    tx.focus_when_shown(filter_entries()[0].key(), true);
                }
                tx.animated();
            })
            .child(text("Filters").font(l.font(11.5, 500.0)).color(l.ink));
        if active_count > 0 {
            filters_btn = filters_btn.child(Badge::new(l, active_count.to_string()).view().key("history-filters-count").shrink_by(0.0));
        }
        filters_btn = filters_btn.child(icon(&icons::CHEVRON_DOWN, 12.0).color(muted_ink(l)));
        if open {
            let [away, card] = filters_menu(s, l);
            filters_btn = filters_btn.portal(MENUS, away).portal(MENUS, card);
        }

        return row()
            .key("history-toolbar")
            .w_full()
            .px(10.0)
            .pt(if short { 4.0 } else { 8.0 })
            .pb(if short { 4.0 } else { 6.0 })
            .gap(6.0)
            .center_y()
            .shrink_by(0.0)
            .child(filters_btn)
            .child(spacer())
            .child(toggle_sel);
    }

    row()
        .key("history-toolbar")
        .w_full()
        .px(if compact { 10.0 } else { 20.0 })
        .pt(if short { 4.0 } else if compact { 10.0 } else { 12.0 })
        .pb(if short { 4.0 } else if compact { 6.0 } else { 8.0 })
        .gap(if compact { 5.0 } else { 7.0 })
        .center_y()
        .shrink_by(0.0)
        .child(filter_dropdown(s, l, size, "history-date-btn", "Dates", s.history_ui.date.label(), DateFilter::ALL.map(MenuEntry::Date)))
        .child(filter_dropdown(s, l, size, "history-sort-btn", "Sort", s.history_ui.sort.label(), HistorySort::ALL.map(MenuEntry::Sort)))
        .child(filter_dropdown(s, l, size, "history-group-btn", "Group", s.history_ui.group.label(), HistoryGroup::ALL.map(MenuEntry::Group)))
        .child(spacer())
        .child(toggle_sel)
}

/// One of the three choices over the list: which dates, in what order, and in what groups.
fn filter_dropdown<const N: usize>(s: &State, l: &Look, size: Size, key: &'static str, label: &'static str, now: &'static str, entries: [MenuEntry; N]) -> El {
    Dropdown::new(l, key, label)
        .options(entries.map(|e| (e.label(), e.label())))
        .current(now)
        .size(size)
        .open(&s.open_menu)
        .within("history-root")
        .pick(|s: &mut State| &mut s.open_menu, move |s: &mut State, picked, _| {
            ensure_history_active(s);
            if let Some(e) = entries.into_iter().find(|e| e.label() == picked) {
                apply_menu_entry(s, e);
            }
        })
}

fn custom_range_bar(s: &State, l: &Look, compact: bool, stacked: bool, short: bool) -> El {
    let from_bad = !s.history_ui.from.text.trim().is_empty() && LocalDate::parse_iso(&s.history_ui.from.text).is_none();
    let to_bad = !s.history_ui.to.text.trim().is_empty() && LocalDate::parse_iso(&s.history_ui.to.text).is_none();
    let input_w = if compact { 102.0 } else { 116.0 };

    let make_field = |key: &'static str, label: &'static str, edit: &TextEdit, bad: bool, is_from: bool| {
        let f = Field::new(l, key, label, edit)
            .placeholder("YYYY-MM-DD")
            .small()
            .error(bad)
            .on_change(|s: &mut State, tx| {
                ensure_history_active(s);
                s.history_ui.on_filter_changed();
                tx.instant();
            })
            .edit(move |s: &mut State| if is_from { &mut s.history_ui.from } else { &mut s.history_ui.to });
        if stacked { f.grow(1.0) } else { f.w(input_w) }
    };

    if stacked {
        let inputs = row()
            .w_full()
            .gap(5.0)
            .center_y()
            .child(make_field("history-from-input", "From date", &s.history_ui.from, from_bad, true))
            .child(text("to").font(l.font(11.0, 450.0)).color(muted_ink(l)).shrink_by(0.0))
            .child(make_field("history-to-input", "To date", &s.history_ui.to, to_bad, false));
        let mut wrap = col()
            .key("history-range-bar")
            .w_full()
            .px(10.0)
            .pb(if short { 4.0 } else { 6.0 })
            .gap(4.0)
            .shrink_by(0.0)
            .child(inputs);
        if from_bad || to_bad {
            wrap = wrap.child(text("Use YYYY-MM-DD").font(l.font(11.0, 450.0)).color(danger_hover_ink(l)));
        }
        return wrap;
    }

    let mut bar = row()
        .key("history-range-bar")
        .w_full()
        .px(if compact { 10.0 } else { 20.0 })
        .pb(if short { 4.0 } else { 6.0 })
        .gap(8.0)
        .center_y()
        .shrink_by(0.0)
        .child(make_field("history-from-input", "From date", &s.history_ui.from, from_bad, true))
        .child(text("to").font(l.font(12.0, 450.0)).color(muted_ink(l)))
        .child(make_field("history-to-input", "To date", &s.history_ui.to, to_bad, false));
    if from_bad || to_bad {
        bar = bar.child(text("Use YYYY-MM-DD").font(l.font(11.0, 450.0)).color(danger_hover_ink(l)));
    }
    bar
}

// ---- Notices, sections & rows -------------------------------------------------------------------

fn private_notice(l: &Look, compact: bool) -> El {
    row()
        .key("history-private-note")
        .w_full()
        .px(if compact { 10.0 } else { 20.0 })
        .pb(6.0)
        .gap(6.0)
        .center_y()
        .shrink_by(0.0)
        .child(icon(&icons::MASK, 13.0).color(crate::private::mark(l)).shrink_by(0.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text("History from regular browsing")
                        .key("history-private-heading")
                        .font(l.font(12.0, 600.0))
                        .color(l.ink)
                        .wrap(),
                )
                .child(
                    text("Private visits aren’t saved.")
                        .key("history-private-sub")
                        .font(l.font(11.5, 450.0))
                        .color(muted_ink(l))
                        .wrap(),
                ),
        )
}

/// The list's item `i`: a group's heading or a row.
fn list_item(s: &State, l: &Look, i: usize, compact: bool, narrow: bool, stacked: bool) -> El {
    let Some(shown) = &s.history_ui.listing.shown else { return el() };
    match shown.at(i) {
        Some((g, Some(item))) => row_item(s, l, shown, i, g, item, compact, narrow),
        Some((g, None)) => group_heading(s, l, &shown.timeline.groups[g], g, compact, stacked),
        None => el(),
    }
}

fn group_heading(s: &State, l: &Look, sec: &TimelineGroup, group: usize, compact: bool, stacked: bool) -> El {
    let count = sec.count;
    let count_text = if count == 1 { "1 page".to_string() } else { format!("{count} pages") };

    let make_select_group = || {
        Button::new(l, "Select group").small().quiet().press(move |s: &mut State, tx: &mut rune::Tx| {
            s.pick_history(Some(group));
            tx.animated();
        }).key(format!("history-select-group-{}", sec.key)).label(format!("Select group {}", sec.label))
    };

    if s.history_ui.multi && stacked {
        // In narrow split panes (< 410pt), give the group/domain heading the full row width so
        // website hosts stay legible instead of truncating to a few characters beside "Select group".
        col()
            .key(format!("history-group-{}", sec.key))
            .w_full()
            .pt(12.0)
            .pb(6.0)
            .px(4.0)
            .gap(3.0)
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .child(
                        text(sec.label.clone())
                            .font(l.font(12.0, 620.0).tracking(-0.2))
                            .color(l.ink)
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(text(count_text).font(l.font(11.5, 400.0)).color(muted_ink(l)).shrink_by(0.0)),
            )
            .child(row().w_full().child(make_select_group().ml(-7.0)))
    } else {
        let mut h = row()
            .key(format!("history-group-{}", sec.key))
            .w_full()
            .pt(14.0)
            .pb(8.0)
            .px(4.0)
            .gap(8.0)
            .center_y()
            .child(
                text(sec.label.clone())
                    .font(l.font(if compact { 12.0 } else { 13.0 }, 620.0).tracking(-0.2))
                    .color(l.ink)
                    .truncate()
                    .min_w(0.0)
                    .shrink(),
            )
            .child(text(count_text).font(l.font(11.5, 400.0)).color(muted_ink(l)).shrink_by(0.0));
        if s.history_ui.multi {
            h = h.child(spacer()).child(make_select_group());
        }
        h
    }
}

/// A row, with its piece of the day's rail behind it.
#[allow(clippy::too_many_arguments)]
fn row_item(s: &State, l: &Look, shown: &Shown, i: usize, group: usize, item: &HistoryRow, compact: bool, narrow: bool) -> El {
    let sec = &shown.timeline.groups[group];
    let key = shown.row_key(group, item);
    let by_date = shown.query.group == HistoryGroup::ByDate;
    let show_rail = by_date && !s.history_ui.multi && !narrow && sec.count > 1;
    let mut wrap = col().w_full().min_w(0.0);
    if show_rail {
        // A 1px rail down the middle of the 41px time column (5px row left pad + 20.5px, rounded
        // to 25px as the prototype), unbroken from one row to the next.
        let first = shown.at(i - 1).is_some_and(|(_, row)| row.is_none());
        let last = i == sec.start + group + sec.count;
        let end = |is_end: bool| Some(if is_end { 14.0 } else { 0.0 });
        wrap = wrap.child(
            el().key(format!("history-rail-{key}"))
                .inert()
                .w(1.0)
                .pin(Some(25.0), end(first), None, end(last))
                .fill(rail_color(l)),
        );
    }
    wrap.child(history_row(s, l, item, key, by_date, compact, narrow, show_rail))
}

#[allow(clippy::too_many_arguments)]
fn history_row(s: &State, l: &Look, item: &HistoryRow, key: String, by_date: bool, compact: bool, narrow: bool, has_rail: bool) -> El {
    let multi = s.history_ui.multi;
    let checked = multi && s.history_ui.selected.contains_key(&item.url);
    let targeted = s.history_ui.context.as_ref().is_some_and(|c| c.primary_url == item.url);
    let hovered = s.history_ui.hovered_row.as_deref() == Some(key.as_str()) && s.drag.is_none();
    let dragging_this = s.drag.is_some_and(|d| matches!(d.item, DragItem::History(_)))
        && s.history_drag.iter().any(|(u, _)| u == &item.url);

    let bg = if checked || targeted {
        row_selected_bg(l)
    } else if hovered {
        row_hover_bg(l)
    } else {
        l.page
    };

    let focused = s.history_ui.focused_row.as_deref() == Some(key.as_str());
    let clicked = item.clone();
    let key_hover = key.clone();
    let key_focus = key.clone();
    let url_ctx = item.url.clone();
    let title_ctx = item.title.clone();
    let url_remove = item.url.clone();
    let url_drag_payload = item.url.clone();
    let url_drag_start = item.url.clone();
    let title_drag_start = item.title.clone();

    let mut r = row()
        .key(key.clone())
        .role("button")
        .label(format!("{} — {}", item.title, item.host))
        .focusable(true)
        .press_on_return()
        .w_full()
        .min_w(0.0)
        .h(if compact { 41.0 } else { 42.0 })
        .px(5.0)
        .gap(if compact { 5.0 } else { 7.0 })
        .center_y()
        .radius(8.0)
        .cursor(if s.drag.is_some() { Cursor::Grabbing } else { Cursor::Pointer })
        .on_hover_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
            if inside {
                if s.history_ui.hovered_row.as_deref() != Some(key_hover.as_str()) {
                    s.history_ui.hovered_row = Some(key_hover.clone());
                    tx.instant();
                }
            } else if s.history_ui.hovered_row.as_deref() == Some(key_hover.as_str()) {
                s.history_ui.hovered_row = None;
                tx.instant();
            }
        })
        .on_focus_within_change(move |s: &mut State, inside: bool, _tx: &mut Tx| {
            if inside {
                s.history_ui.focused_row = Some(key_focus.clone());
            } else if s.history_ui.focused_row.as_deref() == Some(key_focus.as_str()) {
                s.history_ui.focused_row = None;
            }
        })
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            ensure_history_active(s);
            s.history_ui.filters_open = false;
            s.history_ui.context = None;
            if s.history_ui.multi {
                if s.history_ui.selected.remove(&clicked.url).is_none() {
                    s.history_ui.pick(&clicked);
                }
                tx.animated();
            } else {
                // Regular click opens a NEW regular tab in the current Space (no return button).
                s.open_new_tab(&clicked.url);
                tx.animated();
            }
        })
        .on_secondary_press_local(move |s: &mut State, p: PointerEvent, tx: &mut Tx| {
            ensure_history_active(s);
            s.history_ui.filters_open = false;
            let entries = s.history_batch_for(&url_ctx, &title_ctx);
            let card_origin = s.slot.map(|r| [r[0], r[1]]).unwrap_or([0.0, 0.0]);
            let pos = [(p.window_x - card_origin[0]).max(8.0), (p.window_y - card_origin[1]).max(8.0)];
            s.history_ui.context = Some(RowContextMenu {
                entries,
                primary_url: url_ctx.clone(),
                pos,
            });
            tx.animated();
        });

    if checked || targeted {
        r = r.fill(row_selected_bg(l));
    } else if hovered {
        r = r.fill(row_hover_bg(l));
    } else {
        r = r.hover_fill(row_hover_bg(l));
    }

    // 1. Multi-select checkbox (only in Select mode).
    if multi {
        let cb = Checkbox::new(l, "").on(checked).face().key(format!("history-check-{key}")).mx(1.0);
        r = r.child(cb);
    }

    // 2. Timestamp column (sits on top of the vertical timeline rail with solid chip bg).
    if !narrow {
        let time_str = item.stamp.map(|st| st.time_hhmm()).unwrap_or_default();
        let mut time_el = row()
            .w(41.0)
            .h(20.0)
            .center()
            .radius(4.0)
            .shrink_by(0.0)
            .child(text(time_str).font(l.font(11.0, 450.0)).color(muted_ink(l)));
        if has_rail {
            time_el = time_el.fill(bg);
        }
        r = r.child(time_el);
    }

    // 3. Site glyph / cached favicon (20×20 desktop, 18×18 compact).
    let glyph_sz = if compact { 18.0 } else { 20.0 };
    r = r.child(site_glyph(s, &item.host, glyph_sz));

    // 4. Title + optional host (By date only, omitted in By website & compact). NO bookmark icon!
    let show_host = by_date && !compact && !item.host.is_empty();
    let mut link = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(9.0)
        .center_y()
        .child(
            text(item.title.clone())
                .font(l.font(if compact { 12.0 } else { 12.5 }, 480.0))
                .color(l.ink)
                .truncate()
                .shrink(),
        );
    if show_host {
        link = link.child(
            text(item.host.clone())
                .font(l.font(11.5, 400.0))
                .color(muted_ink(l))
                .truncate()
                .shrink_by(0.5),
        );
    }
    r = r.child(link);

    // 5. Direct remove `×` action (hidden at rest, revealed on hover/focus/context-target like prototype).
    let show_remove = hovered || targeted || focused;
    let remove_btn = IconButton::new(l, &icons::CLOSE, "Remove from history").danger().press(move |s: &mut State, tx: &mut rune::Tx| {
        ensure_history_active(s);
        s.remove_history_urls(vec![url_remove.clone()]);
        tx.animated();
    }).key(format!("history-remove-{key}")).opacity(if show_remove { 1.0 } else { 0.0 });
    r = r.child(remove_btn);

    if dragging_this {
        r = r.opacity(0.45);
    }

    // Drag source: drag history entry (or selected batch) onto horizontal Space dots, Kept section,
    // or Kept folders in the sidebar.
    r.drag_threshold(crate::drag::THRESHOLD)
        .on_drag_payload(move |s: &State| {
            let count = if s.history_ui.multi && s.history_ui.selected.contains_key(&url_drag_payload) {
                s.history_ui.selected.len().max(1)
            } else {
                1
            };
            Some(rune::DragPayload::new(DragItem::History(count)))
        })
        .drag_preview_opacity(0.0)
        .on_payload_drag_start(move |s: &mut State, _p: &rune::DragPayload, tx: &mut Tx| {
            let entries = s.history_batch_for(&url_drag_start, &title_drag_start);
            let count = entries.len().max(1);
            s.history_drag = entries;
            let info = tx.active_app_drag();
            let at = info.as_ref().and_then(|d| d.pointer());
            let grab = info.map(|d| d.grab_offset()).unwrap_or([0.0, 0.0]);
            s.drag = Some(Drag {
                item: DragItem::History(count),
                tab: TabId(0),
                over: None,
                last: None,
                at,
                grab,
            });
            s.history_ui.context = None;
            s.history_ui.filters_open = false;
            s.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(true));
            s.dismiss_tab_menu_quiet();
            s.space_dot_rects.clear();
            s.spaces_footer.on_drag_start();
            s.pin_slot_rect = None;
            s.hovered = None;
            s.hovered_folder = None;
            s.landed = None;
            s.drag_folder_hover = None;
            tx.animated();
        })
        .on_payload_drag_end(|s: &mut State, _o, tx: &mut Tx| {
            s.cancel_drag();
            tx.animated();
        })
}

// ---- Bulk footer & empty state ------------------------------------------------------------------

fn bulk_footer(s: &State, l: &Look, compact: bool, stacked: bool, short: bool) -> El {
    let sel_count = s.history_ui.selected.len();
    let all_selected = s.history_ui.all_picked();

    let select_all_btn = Button::new(l, if all_selected { "Deselect all" } else { "Select all" }).size(if short { Size::Small } else { Size::Medium }).quiet().press(move |s: &mut State, tx: &mut rune::Tx| {
        if all_selected {
            s.history_ui.selected.clear();
        } else {
            s.pick_history(None);
        }
        tx.animated();
    }).key("history-select-all");
    let count_lbl = text(format!("{sel_count} selected"))
        .font(l.font(12.0, 450.0))
        .color(muted_ink(l))
        .shrink_by(0.0);

    let make_actions = || {
        let remove_btn = IconButton::new(l, &icons::TRASH, "Remove selected").danger().press(|s: &mut State, tx: &mut rune::Tx| {
            let urls: Vec<String> = s.history_ui.selected.keys().cloned().collect();
            if !urls.is_empty() {
                s.history_ui.modal = Some(HistoryModal::ConfirmRemove { urls });
                tx.animated();
            }
        }).key("history-bulk-remove");
        let mut keep_btn = Button::new(l, "Keep in Space").size(if short { Size::Small } else { Size::Medium }).primary().press(|s: &mut State, tx: &mut rune::Tx| {
            // The oldest first: each is kept after the one before it.
            let entries: Vec<(String, String)> = s.history_ui.picked().into_iter().rev().collect();
            if !entries.is_empty() {
                s.history_ui.modal = Some(HistoryModal::KeepInSpace { entries });
                tx.animated();
            }
        }).key("history-bulk-keep");
        if stacked {
            keep_btn = keep_btn.grow(1.0).min_w(0.0);
        } else {
            keep_btn = keep_btn.shrink_by(0.0);
        }
        (remove_btn, keep_btn)
    };

    let foot = if stacked {
        let mut c = col()
            .key("history-bulk-foot")
            .w_full()
            .px(10.0)
            .py(if short { 5.0 } else { 7.0 })
            .gap(if short { 4.0 } else { 6.0 })
            .fill(l.page)
            .shrink_by(0.0)
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .child(select_all_btn)
                    .child(spacer())
                    .child(count_lbl),
            );
        if sel_count > 0 {
            let (remove_btn, keep_btn) = make_actions();
            c = c.child(row().w_full().gap(6.0).center_y().child(remove_btn).child(keep_btn));
        }
        c
    } else {
        let mut r = row()
            .key("history-bulk-foot")
            .w_full()
            .min_h(if short { 36.0 } else { 44.0 })
            .px(if compact { 10.0 } else { 15.0 })
            .py(if short { 4.0 } else { 6.0 })
            .gap(8.0)
            .center_y()
            .fill(l.page)
            .shrink_by(0.0)
            .child(select_all_btn)
            .child(count_lbl)
            .child(spacer());
        if sel_count > 0 {
            let (remove_btn, keep_btn) = make_actions();
            r = r.child(remove_btn).child(keep_btn);
        }
        r
    };
    col()
        .w_full()
        .shrink_by(0.0)
        .child(el().w_full().h(1.0).fill(quiet_line(l)))
        .child(foot)
}

fn empty_state(s: &State, l: &Look) -> El {
    let truly_empty = s.history.is_empty();
    let has_search = !s.history_ui.search.text.trim().is_empty();
    let has_date_filter = s.history_ui.date != DateFilter::All;

    let mut box_el = col()
        .key("history-empty")
        .w_full()
        .pt(88.0)
        .pb(40.0)
        .px(24.0)
        .items_center()
        .gap(10.0)
        .child(
            icon(
                if !truly_empty && has_search { &icons::SEARCH } else { &icons::HISTORY },
                26.0,
            )
            .color(muted_ink(l).alpha(0.68)),
        )
        .child(
            text(if truly_empty { "No browsing history yet." } else { "No pages found" })
                .font(l.font(14.0, 560.0))
                .color(if truly_empty { muted_ink(l) } else { l.ink }),
        );
    if truly_empty {
        box_el = box_el.child(
            text("Pages you visit outside private browsing appear here.")
                .font(l.font(12.0, 400.0))
                .color(muted_ink(l).alpha(0.85)),
        );
    } else {
        let mut actions = row().gap(8.0).pt(4.0).flex_wrap().justify_center().center_y();
        if has_search {
            actions = actions.child(Button::new(l, "Clear search").press(|s: &mut State, tx| {
                s.history_ui.search = TextEdit::new("");
                s.history_ui.on_filter_changed();
                tx.animated();
            }).key("history-clear-search"));
        }
        if has_date_filter || !has_search {
            actions = actions.child(Button::new(l, "Reset filters").press(|s: &mut State, tx| {
                s.history_ui.reset_filters();
                tx.animated();
            }).key("history-reset-filters"));
        }
        box_el = box_el.child(actions);
    }
    box_el
}

// ---- Floating overlays: toolbar dropdown & context menu -----------------------------------------

/// The three choices in one menu, for a narrow pane, and what closes it.
fn filters_menu(s: &State, l: &Look) -> [El; 2] {
    let h = &s.history_ui;
    let mut rows = Vec::new();
    let mut group = "";
    for e in filter_entries() {
        let (words, picked) = match e {
            MenuEntry::Date(o) => ("DATE", h.date == o),
            MenuEntry::Sort(o) => ("SORT", h.sort == o),
            MenuEntry::Group(o) => ("GROUP", h.group == o),
        };
        if words != group {
            if !group.is_empty() {
                rows.push(menu::line(l));
            }
            rows.push(menu::heading(l, words));
            group = words;
        }
        let pick = move |s: &mut State, tx: &mut Tx| {
            apply_menu_entry(s, e);
            s.history_ui.filters_open = false;
            s.history_ui.menu_sel = None;
            tx.focus("history-filters-btn", tx.focus_visible());
            tx.animated();
        };
        rows.push(MenuItem::new(l, e.label()).checked(picked).press(pick).key(e.key()));
    }
    let card = menu::card(l, rows, None)
        .key("history-toolbar-menu")
        .w(210.0)
        .transition(Transition::none())
        .anchored_fit("history-filters-btn", Side::Bottom, Align::Start, 4.0)
        .anchored_in("history-root");
    let away = el().key("history-filters-away").absolute(0.0, 0.0).w_full().h_full().anchored_backdrop("history-filters-btn").on_press(|s: &mut State, tx: &mut Tx| {
        s.history_ui.filters_open = false;
        s.history_ui.menu_sel = None;
        tx.animated();
    });
    [away, card]
}

fn context_menu_layer(s: &State, l: &Look, ctx: &RowContextMenu) -> El {
    let menu_w = 208.0f32;
    let count = ctx.entries.len();
    let single = count == 1;
    let est_h = if single { 118.0 } else { 86.0 };
    let [cw, ch] = s.history_ui.card_size.get();
    let left = ctx.pos[0].clamp(6.0, (cw - menu_w - 6.0).max(6.0));
    let top = ctx.pos[1].clamp(6.0, (ch - est_h - 6.0).max(6.0));

    let open_url = ctx.primary_url.clone();
    let keep_entries = ctx.entries.clone();
    let remove_urls: Vec<String> = ctx.entries.iter().map(|(u, _)| u.clone()).collect();

    let mut items: Vec<El> = Vec::new();
    if single {
        items.push(context_item(
            l,
            "history-ctx-open",
            "Open page",
            &icons::CHEVRON_RIGHT,
            false,
            move |s, tx| {
                s.history_ui.context = None;
                s.open_new_tab(&open_url);
                tx.animated();
            },
        ));
    }
    let keep_label = if count > 1 {
        format!("Keep {count} in Space…")
    } else {
        "Keep in Space…".to_string()
    };
    items.push(context_item(
        l,
        "history-ctx-keep",
        &keep_label,
        &icons::PLUS,
        false,
        move |s, tx| {
            s.history_ui.context = None;
            s.history_ui.modal = Some(HistoryModal::KeepInSpace { entries: keep_entries.clone() });
            tx.animated();
        },
    ));
    items.push(menu::line(l));
    items.push(context_item(
        l,
        "history-ctx-remove",
        "Remove from history",
        &icons::TRASH,
        true,
        move |s, tx| {
            s.history_ui.context = None;
            if remove_urls.len() > 1 {
                s.history_ui.modal = Some(HistoryModal::ConfirmRemove { urls: remove_urls.clone() });
            } else {
                s.remove_history_urls(remove_urls.clone());
            }
            tx.animated();
        },
    ));

    let card = menu::card(l, items, None)
        .key("history-context-menu")
        .w(menu_w)
        .transition(Transition::none())
        .pin(Some(left), Some(top), None, None);

    el().key("history-context-backdrop")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.history_ui.context = None;
            tx.animated();
        })
        .child(card)
}

fn context_item(l: &Look, key: &'static str, label: &str, glyph: &'static rune::Icon, danger: bool, on_press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    MenuItem::new(l, label).icon(glyph).danger(danger).press(on_press).key(key)
}

// ---- Modals & dialogs ---------------------------------------------------------------------------

fn modal_layer(s: &State, l: &Look, modal: &HistoryModal, card_w: f32, card_h: f32) -> El {
    let dialog_w = 330.0f32.min((card_w - 16.0).max(180.0));
    let short_modal = card_h < 320.0;
    let max_dialog_h = (card_h - 12.0).max(120.0);
    // Two buttons side by side fit a narrow pane only when small.
    let btn = if short_modal || card_w < 300.0 { Size::Small } else { Size::Medium };
    let (title, body, buttons) = match modal {
        HistoryModal::KeepInSpace { entries } => keep_in_space_dialog(s, l, entries, short_modal, max_dialog_h, btn),
        HistoryModal::NewSpace { entries, name, error } => new_space_dialog(l, entries, name, error.as_deref(), btn),
        HistoryModal::ConfirmRemove { urls } => confirm_remove_dialog(l, urls, btn),
        HistoryModal::ClearHistory { range } => clear_history_dialog(s, l, *range, btn),
    };
    Dialog::new(l, "history", title)
        .width(dialog_w)
        .compact(short_modal || card_w < 300.0)
        .body(body)
        .actions(buttons)
        .over(|s: &mut State, tx: &mut Tx| {
            s.history_ui.modal = None;
            tx.animated();
        })
        .absolute(0.0, 0.0)
}

/// What a dialog says, and its buttons.
type Asked = (String, El, Vec<El>);

fn note(l: &Look, words: impl Into<String>) -> El {
    text(words.into()).font(l.font(12.5, 440.0)).color(muted_ink(l)).wrap().w_full()
}

fn keep_in_space_dialog(s: &State, l: &Look, entries: &[(String, String)], short_modal: bool, max_dialog_h: f32, btn: Size) -> Asked {
    let title = if entries.len() == 1 {
        "Keep page in Space".to_string()
    } else {
        format!("Keep {} pages in Space", entries.len())
    };
    let row_h = if short_modal { 28.0 } else { 36.0 };
    let spaces = s.history_keep_spaces();
    let mut list = col().w_full().gap(2.0);
    for sp_id in spaces {
        let Some(sp) = s.b.space(sp_id) else { continue };
        let dot_c = if sp.private { crate::private::mark(l) } else { l.space_of(sp) };
        let all_kept = !entries.is_empty() && entries.iter().all(|(u, _)| s.b.has_kept_url(sp_id, u));
        let batch = entries.to_vec();
        let mut r = row()
            .key(format!("history-keep-space-{}", sp_id.0))
            .role("button")
            .label(sp.name.clone())
            .focusable(true)
            .press_on_return()
            .w_full()
            .h(row_h)
            .px(9.0)
            .gap(10.0)
            .center_y()
            .radius(7.0)
            .hover_fill(l.wash(0.06))
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                s.keep_history_entries(&batch, sp_id, None, None);
                tx.animated();
            })
            .child(
                el().size(11.0, 11.0)
                    .radius(5.5)
                    .fill(dot_c)
                    .border(1.0, l.ink.alpha(0.12))
                    .shrink_by(0.0),
            )
            .child(text(sp.name.clone()).font(l.font(if short_modal { 12.5 } else { 13.0 }, 480.0)).color(l.ink).truncate().grow(1.0));
        if all_kept {
            r = r.child(text("Kept").font(l.font(11.5, 450.0)).color(muted_ink(l)).shrink_by(0.0));
        }
        list = list.child(r);
    }

    if !s.b.in_private() {
        let batch = entries.to_vec();
        list = list.child(
            row()
                .key("history-keep-new-space")
                .role("button")
                .label("New Space…")
                .focusable(true)
                .press_on_return()
                .w_full()
                .h(row_h)
                .px(9.0)
                .gap(10.0)
                .center_y()
                .radius(7.0)
                .hover_fill(l.wash(0.06))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    let mut name = TextEdit::new("");
                    name.focused = true;
                    s.history_ui.modal = Some(HistoryModal::NewSpace {
                        entries: batch.clone(),
                        name,
                        error: None,
                    });
                    tx.focus_when_shown("history-new-space-input", false);
                    tx.animated();
                })
                .child(icon(&icons::PLUS, 14.0).color(muted_ink(l)))
                .child(text("New Space…").font(l.font(if short_modal { 12.5 } else { 13.0 }, 480.0)).color(l.ink)),
        );
    }

    if short_modal {
        list = list
            .min_h(0.0)
            .max_h((max_dialog_h - 86.0).max(56.0))
            .shrink_by(1.0)
            .scroll(ScrollSpec::default());
    }

    (title, list, vec![modal_cancel_btn(l, btn)])
}

fn new_space_dialog(l: &Look, entries: &[(String, String)], name: &TextEdit, error: Option<&str>, btn: Size) -> Asked {
    let batch_submit = entries.to_vec();
    let batch_btn = entries.to_vec();

    let input_box = Field::new(l, "history-new-space-input", "Space name", name)
        .placeholder("Space name")
        .size(btn)
        .error(error.is_some())
        .autofocus(true)
        .on_change(|s: &mut State, tx| {
            if let Some(HistoryModal::NewSpace { name, error, .. }) = &mut s.history_ui.modal {
                if name.text.chars().count() > 24 {
                    let clipped: String = name.text.chars().take(24).collect();
                    let len = clipped.len();
                    *name = TextEdit::new(&clipped);
                    name.set_selection(len, len);
                    name.focused = true;
                }
                *error = None;
            }
            tx.instant();
        })
        .on_enter(move |s: &mut State, tx| {
            let typed = match &s.history_ui.modal {
                Some(HistoryModal::NewSpace { name, .. }) => name.text.clone(),
                _ => String::new(),
            };
            s.create_space_and_keep_history(&typed, &batch_submit);
            tx.animated();
        })
        .on_key(|s: &mut State, ev, tx| {
            let leaves = ev.key == Key::Escape;
            if leaves {
                s.history_ui.modal = None;
                tx.animated();
            }
            leaves
        })
        .edit(|s: &mut State| match &mut s.history_ui.modal {
            Some(HistoryModal::NewSpace { name, .. }) => name,
            _ => &mut s.history_ui.search,
        })
        .w_full();

    let mut c = col().w_full().gap(6.0).child(input_box);
    if let Some(err) = error {
        c = c.child(text(err.to_string()).font(l.font(11.5, 450.0)).color(danger_hover_ink(l)));
    }
    let create = Button::new(l, "Create and keep")
        .size(btn)
        .primary()
        .press(move |s: &mut State, tx: &mut Tx| {
            let typed = match &s.history_ui.modal {
                Some(HistoryModal::NewSpace { name, .. }) => name.text.clone(),
                _ => String::new(),
            };
            s.create_space_and_keep_history(&typed, &batch_btn);
            tx.animated();
        })
        .key("history-new-space-submit");
    ("New Space".into(), c, vec![modal_cancel_btn(l, btn), create])
}

fn confirm_remove_dialog(l: &Look, urls: &[String], btn: Size) -> Asked {
    let n = urls.len();
    let title = if n == 1 { "Remove 1 page?".to_string() } else { format!("Remove {n} pages?") };
    let to_remove = urls.to_vec();
    let remove = Button::new(l, "Remove")
        .size(btn)
        .primary()
        .danger()
        .press(move |s: &mut State, tx: &mut Tx| {
            s.remove_history_urls(to_remove.clone());
            tx.animated();
        })
        .key("history-confirm-remove");
    (title, note(l, "Kept links stay in their Spaces."), vec![modal_cancel_btn(l, btn), remove])
}

#[allow(clippy::too_many_arguments)]
fn clear_history_dialog(s: &State, l: &Look, range: ClearRange, btn: Size) -> Asked {
    let reach = s.history_ui.clear_count.as_ref().filter(|c| c.range == range).and_then(|c| c.reach);
    let count = reach.map_or(0, |r| r.pages);
    let noun = match reach {
        // Being counted.
        None => "… pages".to_string(),
        Some(r) if r.pages == 1 => "1 page".to_string(),
        Some(r) => format!("{} pages", r.pages),
    };
    let when = match range {
        ClearRange::LastHour => " from the last hour",
        ClearRange::Today => " from today",
        ClearRange::Last7Days => " from the last 7 days",
        ClearRange::All => "",
    };
    // From a private Space the list is regular browsing's: say which history goes, and that
    // there are no private visits to clear.
    let (what, private) = if s.b.in_private() { (" of regular browsing history", " Private visits aren’t saved.") } else { ("", "") };
    let stay = match reach.map_or(0, |r| r.stay) {
        0 => String::new(),
        _ if count == 1 => " Its older visits stay.".into(),
        n => format!(" Older visits to {n} of them stay."),
    };
    let summary = format!("Remove {noun}{what}{when}, across all websites, regardless of filters?{stay}{private} Kept links stay in their Spaces.");

    let ranges = Dropdown::new(l, "history-clear-range-btn", "Clear range")
        .options(ClearRange::ALL.map(|r| (r.label(), r.label())))
        .current(range.label())
        .size(btn)
        .open(&s.open_menu)
        .within("history-root")
        .pick(|s: &mut State| &mut s.open_menu, |s: &mut State, picked, _| {
            if let Some(range) = ClearRange::ALL.into_iter().find(|r| r.label() == picked) {
                s.history_ui.modal = Some(HistoryModal::ClearHistory { range });
            }
        })
        .w_full();

    let enabled = count > 0;
    let confirm_btn = Button::new(l, "Clear history")
        .size(btn)
        .primary()
        .danger()
        .disabled(!enabled)
        .press(move |s: &mut State, tx: &mut rune::Tx| {
            s.clear_history(range);
            tx.animated();
        })
        .key("history-clear-confirm");

    let body = col().w_full().gap(8.0).child(ranges).child(note(l, summary).key("history-clear-summary"));
    ("Clear history".into(), body, vec![modal_cancel_btn(l, btn), confirm_btn])
}

fn modal_cancel_btn(l: &Look, btn: Size) -> El {
    Button::new(l, "Cancel").size(btn).press(|s: &mut State, tx: &mut rune::Tx| {
        s.history_ui.modal = None;
        tx.animated();
    }).key("history-modal-cancel")
}

// ---- Demo data for scenes -----------------------------------------------------------------------

/// Seeds the exact reference Timeline dataset (from `target/history-review/integrated.html`)
/// into a headless tooling scene ONLY. Never called in normal runtime.
pub fn seed_demo_scene(s: &mut State) {
    // Fixed deterministic clock: 2026-12-13 16:00:00 UTC (offset 0), matching integrated.html.
    let epoch = |day_offset: i64, hh: u8, mm: u8| -> u64 {
        let d = LocalDate::new(2026, 12, 13).unwrap().sub_days(day_offset);
        (d.days_since_epoch() * 86_400 + hh as i64 * 3600 + mm as i64 * 60) as u64
    };
    let now = epoch(0, 16, 0);
    s.history_ui.fixed_clock = Some((now, 0));
    s.history_ui.from = TextEdit::new("2026-12-06");
    s.history_ui.to = TextEdit::new("2026-12-13");

    let rows: [(&str, &str, u8, u8, u32, i64); 18] = [
        ("https://fieldwork.press/the-dolomites-fieldwork", "The Dolomites — Fieldwork", 15, 42, 3, 0),
        ("https://sbb.ch/zurich-hb-to-bolzano", "Zürich HB to Bolzano", 15, 35, 5, 0),
        ("https://komoot.com/lago-di-braies-loop", "Lago di Braies loop", 15, 28, 2, 0),
        ("https://notion.so/trip-notes-december", "Trip notes · December", 15, 9, 12, 0),
        ("https://figma.com/air-component-library", "Air · Component library", 10, 24, 17, 0),
        ("https://developer.apple.com/human-interface-guidelines", "Human Interface Guidelines", 10, 10, 8, 0),
        ("https://fonts.google.com/inter-google-fonts", "Inter — Google Fonts", 9, 55, 4, 0),
        ("https://forestis.it/forestis-rooms-and-suites", "Forestis — Rooms and suites", 18, 54, 3, 1),
        ("https://schgaguler.com/hotel-schgaguler", "Hotel Schgaguler", 18, 43, 2, 1),
        ("https://sbb.ch/train-timetable-to-brixen", "Train timetable to Brixen", 18, 24, 7, 1),
        ("https://github.com/lointain-issues", "Lointain · Issues", 11, 16, 21, 1),
        ("https://notion.so/spatial-browsing-notes", "Spatial browsing notes", 11, 3, 5, 1),
        ("https://are.na/sidebar-patterns", "Sidebar patterns", 10, 52, 2, 1),
        ("https://komoot.com/tre-cime-di-lavaredo", "Tre Cime di Lavaredo", 13, 5, 4, 3),
        ("https://komoot.com/alta-via-1", "Alta Via 1", 12, 48, 6, 3),
        ("https://fieldwork.press/a-guide-to-the-alps", "A guide to the Alps", 12, 23, 1, 3),
        ("https://are.na/designing-for-focus", "Designing for focus", 17, 11, 2, 8),
        ("https://fonts.google.com/typography-on-the-web", "Typography on the web", 17, 3, 3, 8),
    ];
    let pages: Vec<_> = rows
        .into_iter()
        .map(|(u, t, hh, mm, visits, d)| lointain_core::commands::HistoryEntry {
            url: u.into(),
            title: t.into(),
            visits,
            last: epoch(d, hh, mm),
        })
        .collect();
    s.use_history(crate::history_store::HistoryStore::in_memory(&pages));
}
