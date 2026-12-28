use lointain_core::TabId;
use lointain_core::history::{
    ClearRange, DateFilter, HistoryGroup, HistoryRow, HistorySort, LocalDate, TimelineGroup, TimelineItem, site_badge,
};
use lointain_ui::card::{EmptyState, hairline};
use lointain_ui::dialog::Dialog;
use lointain_ui::behaviour::{ListKeys, MENUS, Popup};
use lointain_ui::dropdown::Dropdown;
use lointain_ui::field::Field;
use lointain_ui::inputs::Checkbox;
use lointain_ui::labels::{Badge, Dot};
use lointain_ui::menu::{self, Menu, MenuItem};
use lointain_ui::button::{Button, IconButton, Size, Variant};
use rune::{
    Color, Cursor, El, GrowthSpec, Key, PointerEvent, ScrollSpec, TextEdit, Tx, col, el,
    icon, row, spacer, text,
};

use super::{
    ContextAct, HistoryModal, LIST_KEY, MenuEntry, Picked, RowContextMenu, SEARCH_KEY, Shown, apply_menu_entry, context_lines, ensure_history_active, filter_entries, on_context_key,
    pick_filter, run_context,
};
use crate::drag::{Drag, DragItem};
use crate::icons;
use crate::look::{Edges, Look, color};
use crate::state::State;

// ---- Visual helpers ----------------------------------------------------------------------------

fn quiet_line(l: &Look) -> Color {
    if l.dark { l.line } else { l.on_page(color("#ECECEE")) }
}

fn control_border(l: &Look) -> Color {
    if l.dark { l.line } else { l.on_page(color("#E5E5E6")) }
}

fn muted_ink(l: &Look) -> Color {
    l.quiet
}

fn row_hover_bg(l: &Look) -> Color {
    if l.dark { l.wash(0.08) } else { l.on_page(color("#F5F5F5")) }
}

fn row_selected_bg(l: &Look) -> Color {
    if l.dark { l.space.alpha(0.14) } else { l.on_page(color("#F2F2F3")) }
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
    let mut fit = Fit::of(card_w);
    if !s.history_ui.listing.shown.as_ref().is_some_and(Shown::has_spaces) {
        fit.space = 0.0;
    }
    let Fit { compact, narrow, stacked: stacked_toolbar, .. } = fit;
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
            let (theme, count) = (l.clone(), shown.len());
            let list = col()
                .key("history-rows")
                .w_full()
                .min_w(0.0)
                .growth(GrowthSpec::default())
                .virtual_rows(
                    count,
                    ROW_H,
                    |s: &State, i| match s.history_ui.listing.shown.as_ref().and_then(|sh| sh.line_key(i)) {
                        Some(key) => format!("item-{key}").into(),
                        None => format!("item-{i}").into(),
                    },
                    move |s: &State, i| list_item(s, &theme, i, fit),
                )
                .virtual_rows_version(shown.version)
                .virtual_rows_append_only()
                .virtual_sticky_headers(shown.headings())
                .scroll_anchor_off_top()
                .on_visible_rows(|s: &mut State, seen| {
                    s.history_ui.listing.seen = seen.end;
                    false
                });
            col().w_full().max_w(LIST_MAX_W).min_w(0.0).px(list_pad_x).pb(16.0).child(list)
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
        .min_h(0.0);
    if s.history_ui.on_shelf {
        body = body.child(super::shelf::view(s, l, Fit::of(card_w)));
    } else {
        body = body.child(toolbar).children(range_bar);
        if s.b.in_private() {
            body = body.child(private_notice(l, compact));
        }
        body = body.child(list_scroll);
        if s.history_ui.multi {
            body = body.child(bulk_footer(s, l, compact, stacked_toolbar, short));
        }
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
        root = context_menu(root, l, ctx, card_w);
    }
    if let Some(modal) = &s.history_ui.modal {
        root = root.child(modal_layer(s, l, modal, card_w, card_h));
    }
    root
}

// ---- Header, toolbar & custom range bars --------------------------------------------------------

fn header_bar(s: &State, l: &Look, compact: bool, narrow: bool, stacked: bool, short: bool) -> El {
    let badge_bg = if l.dark { l.space.alpha(0.24) } else { l.on_page(color("#F2F2F2")) };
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

    let what = if s.history_ui.on_shelf { "Search the shelf" } else { "Search history" };
    let mut search_box = Field::new(l, SEARCH_KEY, what, &s.history_ui.search)
        .placeholder(what)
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

    let clear = |s: &mut State, tx: &mut Tx| {
        ensure_history_active(s);
        s.history_ui.filters = None;
        s.history_ui.context = None;
        s.history_ui.modal = Some(HistoryModal::ClearHistory { range: ClearRange::LastHour });
        tx.animated();
    };
    let clear_btn = if compact {
        IconButton::new(l, &icons::TRASH, "Clear history").press(clear)
    } else {
        Button::new(l, "Clear history").small().quiet().icon(&icons::TRASH).press(clear)
    };
    // It is about the pages.
    let clear_btn = (!s.history_ui.on_shelf).then(|| clear_btn.key("history-clear-btn"));
    let switch = super::shelf::switch(s, l).shrink_by(0.0);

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
            // No room for the title beside it: the tab says History.
            .child(switch)
            .child(spacer())
            .children(clear_btn);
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
        .child(switch.ml(if compact { 2.0 } else { 6.0 }))
        .child(spacer())
        .child(search_box)
        .children(clear_btn)
}

fn toolbar_bar(s: &State, l: &Look, compact: bool, stacked: bool, short: bool) -> El {
    let btn_h = if short { 28.0 } else { 30.0 };
    let size = Size::Small;
    let multi = s.history_ui.multi;
    let variant = if multi { Variant::Secondary } else { Variant::Quiet };
    let toggle_sel = Button::new(l, if multi { "Done" } else { "Select" })
        .small()
        .variant(variant)
        .press(|s: &mut State, tx: &mut Tx| {
            ensure_history_active(s);
            s.history_ui.filters = None;
            s.history_ui.context = None;
            s.history_ui.select_mode(!s.history_ui.multi);
            tx.animated();
        })
        .key("history-select-btn");

    if stacked {
        let open = s.history_ui.filters.is_some();
        let active_count = usize::from(s.history_ui.date != DateFilter::All)
            + usize::from(s.history_ui.sort != HistorySort::MostRecent)
            + usize::from(s.history_ui.group != HistoryGroup::ByDate);
        let bg = if open {
            if l.dark { l.wash(0.10) } else { l.on_page(color("#F2F2F3")) }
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
            .hover_fill(if l.dark { l.wash(0.08) } else { l.on_page(color("#F6F6F7")) })
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .on_press(|s: &mut State, tx: &mut rune::Tx| {
                ensure_history_active(s);
                s.history_ui.context = None;
                s.history_ui.filters = match s.history_ui.filters {
                    Some(_) => None,
                    None if tx.focus_visible() => {
                        tx.focus_when_shown(filter_entries()[0].key(), true);
                        Some(ListKeys::on(0))
                    }
                    None => Some(ListKeys::default()),
                };
                tx.animated();
            })
            .child(text("Filters").font(l.font(11.5, 500.0)).color(l.ink));
        if active_count > 0 {
            filters_btn = filters_btn.child(Badge::new(l, active_count.to_string()).view().key("history-filters-count").shrink_by(0.0));
        }
        filters_btn = filters_btn.child(icon(&icons::CHEVRON_DOWN, 12.0).color(muted_ink(l)));
        if open {
            filters_btn = filters_menu(s, l, filters_btn);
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

/// The list's line `i`: a group's heading, which stays at the top while its rows pass, a row, or
/// a fold's one line.
fn list_item(s: &State, l: &Look, i: usize, fit: Fit) -> El {
    let Some(shown) = &s.history_ui.listing.shown else { return el() };
    // The list names what it is given after the line: a line keeps its own key inside.
    // One that comes or goes (a fold, Select) opens or shuts on one spring, the lines under it with
    // it: left to itself the list keeps the place of what left until it has faded, then closes.
    let whole = |line: El| col().w_full().min_w(0.0).fold_glide(FOLD).child(line);
    match shown.line(i) {
        Some(TimelineItem::Heading(g)) => whole(group_heading(s, l, &shown.timeline.groups[g], g, fit.compact, fit.stacked)).fill(l.page).sticky_top(0.0),
        Some(TimelineItem::Row { row, folded, .. }) => {
            let item = &shown.rows[row];
            let line = whole(history_row(s, l, item, shown.row_key(item), shown.query.group == HistoryGroup::ByDate, folded, fit));
            match &s.history_ui.unfolding {
                Some(u) if shown.is_unfolding(row, u) => line.live_height(u.height.smooth(FOLD)).live_opacity(u.seen.smooth(FOLD)).clip_rounded(0.0),
                _ => line,
            }
        }
        Some(TimelineItem::Fold { fold, open }) => whole(fold_line(s, l, shown, fold, open, fit)),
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
            // The same with and without its button: Select moves no row.
            .h(38.0)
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

/// The quiet ink of a row and its fill under the pointer, for the Shelf view's rows (`shelf.rs`).
pub(super) fn row_colours(l: &Look) -> (Color, Color) {
    (muted_ink(l), row_hover_bg(l))
}

/// How much of a line a pane has room for.
#[derive(Clone, Copy)]
pub(super) struct Fit {
    pub(super) compact: bool,
    pub(super) narrow: bool,
    stacked: bool,
    /// How wide the site's column is, and the Space's: none when there is no room for it.
    site: f32,
    pub(super) space: f32,
}

impl Fit {
    fn of(card_w: f32) -> Fit {
        Fit {
            compact: card_w < 580.0,
            narrow: card_w < 440.0,
            stacked: card_w < 410.0,
            site: if card_w >= 900.0 { 200.0 } else if card_w >= 580.0 { 150.0 } else if card_w >= 440.0 { 110.0 } else { 0.0 },
            space: if card_w >= 740.0 { SPACE_W } else if card_w >= 440.0 { 26.0 } else { 0.0 },
        }
    }
}

pub(super) const ROW_H: f32 = 38.0;
/// How lines make room for others, and close over them.
const FOLD: rune::Spring = rune::Spring::new(0.24, 0.0);
/// The Space's column, with room for its name.
pub(super) const SPACE_W: f32 = 128.0;
/// How wide the list gets: past it the columns would stand too far from their titles.
pub(super) const LIST_MAX_W: f32 = 1060.0;
/// The room of the × at the end of a row, which a fold's line leaves empty.
const END_W: f32 = 28.0;

/// The Spaces these visits were made in, that are still there: name and colour, each once.
fn spaces_of(s: &State, items: &[HistoryRow]) -> Vec<(String, Color)> {
    let of = |jar| s.b.spaces.iter().find(|sp| !sp.private && Some(sp.jar) == jar);
    let mut jars: Vec<_> = items.iter().filter_map(|r| r.jar).collect();
    jars.dedup();
    let mut out: Vec<(String, Color)> = vec![];
    for sp in jars.into_iter().filter_map(|j| of(Some(j))) {
        if !out.iter().any(|(name, _)| *name == sp.name) {
            out.push((sp.name.clone(), color(sp.color(&s.theme))));
        }
    }
    out
}

/// The columns at the right of a line: the site (By website, when it was), and the Space, as its
/// dot alone where there is no room for the name.
fn columns(s: &State, l: &Look, items: &[HistoryRow], by_date: bool, fit: Fit) -> El {
    let quiet = |words: String| text(words).font(l.font(11.5, 400.0)).color(muted_ink(l)).truncate().shrink();
    let first = match items[0].stamp {
        _ if by_date => items[0].host.clone(),
        Some(st) => {
            let (_, today) = super::now_and_today(s.history_ui.fixed_clock);
            format!("{}, {}", st.date.day_short(today), st.time_hhmm())
        }
        None => String::new(),
    };
    let mut out = row().key("columns").shrink_by(0.0).gap(16.0).center_y().child(row().key("site").w(fit.site).shrink_by(0.0).child(quiet(first)));
    if fit.space > 0.0 {
        let spaces = spaces_of(s, items);
        let mut space = row().key("space").w(fit.space).shrink_by(0.0).gap(7.0).center_y();
        for (_, ink) in spaces.iter().take(3) {
            space = space.child(Dot::new(l, *ink).view());
        }
        out = out.child(match &spaces[..] {
            // Imported, or its Space is gone.
            [] => space.child(quiet("—".into())),
            _ if fit.space < SPACE_W => space,
            [(name, _)] => space.child(quiet(name.clone())),
            many => space.child(quiet(format!("{} Spaces", many.len()))),
        });
    }
    out
}

/// The time at the start of a line.
fn time_of(l: &Look, item: &HistoryRow) -> El {
    let words = item.stamp.map(|st| st.time_hhmm()).unwrap_or_default();
    row().key("time").w(41.0).pr(5.0).center_y().justify_end().shrink_by(0.0).child(text(words).font(l.font(11.0, 450.0)).color(muted_ink(l)))
}

/// Where a right click fell, in points of the History card.
fn in_card(s: &State, p: &PointerEvent) -> [f32; 2] {
    let origin = s.slot.map(|r| [r[0], r[1]]).unwrap_or([0.0, 0.0]);
    [(p.window_x - origin[0]).max(8.0), (p.window_y - origin[1]).max(8.0)]
}

/// Back-to-back visits to one site, as one line: how many, then their titles, quieter than a
/// page's own. A press shows them under it, or puts them away.
fn fold_line(s: &State, l: &Look, shown: &Shown, fold: usize, open: bool, fit: Fit) -> El {
    let f = &shown.timeline.folds[fold];
    let key = f.key.clone();
    let rows = shown.of_fold(f);
    let count = format!("{} pages", f.count);
    let titles = rows.iter().take(8).map(|r| r.title.as_str()).collect::<Vec<_>>().join(", ");
    let (on_press, on_menu, on_focus) = (key.clone(), key.clone(), key.clone());
    let mut r = row()
        .key(key.clone())
        .role("button")
        .label(format!("{} pages on {}", f.count, rows[0].host))
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .w_full()
        .min_w(0.0)
        .h(ROW_H)
        .px(5.0)
        .gap(if fit.compact { 5.0 } else { 7.0 })
        .center_y()
        .radius(8.0)
        .cursor(if s.drag.is_some() { Cursor::Grabbing } else { Cursor::Pointer })
        .on_focus_within_change(move |s: &mut State, inside: bool, _tx: &mut Tx| {
            if inside {
                s.history_ui.focused_row = Some(on_focus.clone());
            } else if s.history_ui.focused_row.as_deref() == Some(on_focus.as_str()) {
                s.history_ui.focused_row = None;
            }
        })
        .on_press(move |s: &mut State, tx: &mut Tx| {
            ensure_history_active(s);
            s.history_ui.filters = None;
            s.history_ui.context = None;
            s.history_ui.toggle_fold(&on_press);
            tx.animated();
        })
        .on_secondary_press_local(move |s: &mut State, p: PointerEvent, tx: &mut Tx| {
            ensure_history_active(s);
            let pos = in_card(s, &p);
            s.history_ui.open_menu(&on_menu, pos, tx.by_keys());
            tx.animated();
        });
    r = if s.history_ui.context.as_ref().is_some_and(|c| c.on == key) { r.fill(row_selected_bg(l)) } else { r.hover_fill(row_hover_bg(l)) };
    if !fit.narrow {
        // Open, its first row says when.
        r = r.child(if open { el().w(41.0).shrink_by(0.0) } else { time_of(l, &rows[0]) });
    }
    let size = if fit.compact { 12.0 } else { 12.5 };
    let mut link = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(6.0)
        .pr(9.0)
        .center_y()
        .child(icon(if open { &icons::CHEVRON_DOWN } else { &icons::CHEVRON_RIGHT }, 12.0).color(muted_ink(l)).shrink_by(0.0))
        .child(text(count).font(l.font(size, 560.0)).color(l.ink).shrink_by(0.0));
    if fit.site == 0.0 {
        // It has no column to stand in.
        link = link.child(text(rows[0].host.clone()).font(l.font(size, 480.0)).color(l.ink).truncate().shrink_by(0.2).ml(3.0));
    }
    if !open {
        link = link.child(text(titles).key("fold-titles").font(l.font(size, 420.0)).color(muted_ink(l)).truncate().shrink().ml(3.0));
    }
    r = r.child(site_glyph(s, &rows[0].host, if fit.compact { 18.0 } else { 20.0 })).child(link);
    if fit.site > 0.0 {
        r = r.child(columns(s, l, rows, true, fit));
    }
    r.child(el().w(END_W).shrink_by(0.0))
}

/// What a screen reader says of a row: all that stands on it.
fn said(s: &State, item: &HistoryRow, by_date: bool) -> String {
    let mut out = format!("{} — {}", item.title, item.host);
    if let Some(st) = item.stamp {
        if !by_date {
            let (_, today) = super::now_and_today(s.history_ui.fixed_clock);
            out += &format!(", {}", st.date.day_heading(today));
        }
        out += &format!(", {}", st.time_hhmm());
    }
    for (space, _) in spaces_of(s, std::slice::from_ref(item)) {
        out += &format!(", {space}");
    }
    out
}

/// A row. One of an open fold stands in from the fold's line.
fn history_row(s: &State, l: &Look, item: &HistoryRow, key: String, by_date: bool, folded: bool, fit: Fit) -> El {
    let Fit { compact, narrow, .. } = fit;
    let multi = s.history_ui.multi;
    let checked = multi && s.history_ui.selected.contains_key(&key);
    let targeted = s.history_ui.context.as_ref().is_some_and(|c| c.on == key);
    let hovered = s.history_ui.hovered_row.as_deref() == Some(key.as_str()) && s.drag.is_none();
    let dragged = s.history_ui.dragged.as_ref().filter(|_| s.drag.is_some_and(|d| matches!(d.item, DragItem::History(_))));
    let dragging_this = dragged.is_some_and(|d| *d == key || (checked && s.history_ui.selected.contains_key(d)));

    let focused = s.history_ui.focused_row.as_deref() == Some(key.as_str());
    let clicked = item.clone();
    let key_hover = key.clone();
    let key_focus = key.clone();
    let (key_press, key_menu, key_remove, key_payload, key_drag) = (key.clone(), key.clone(), key.clone(), key.clone(), key.clone());

    let mut r = row()
        .key(key.clone())
        .role("button")
        .label(said(s, item, by_date))
        // Each piece has its name: the tick box of Select mode comes in before them, and they
        // slide over for it.
        .animate_layout()
        .focusable(true)
        .press_on_return()
        .w_full()
        .min_w(0.0)
        .h(ROW_H)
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
            s.history_ui.filters = None;
            s.history_ui.context = None;
            if s.history_ui.multi {
                if s.history_ui.selected.remove(&key_press).is_none() {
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
            let pos = in_card(s, &p);
            s.history_ui.open_menu(&key_menu, pos, tx.by_keys());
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

    // 2. The time. By website it stands with the day, where there is room for both.
    if !narrow && (by_date || fit.site == 0.0) {
        r = r.child(time_of(l, item));
    }

    // 3. Site glyph / cached favicon (20×20 desktop, 18×18 compact).
    let glyph_sz = if compact { 18.0 } else { 20.0 };
    r = r.child(site_glyph(s, &item.host, glyph_sz).key("icon"));

    // 4. The title, then the columns. NO bookmark icon!
    let link = row()
        .key("title")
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
    r = r.child(link);
    if fit.site > 0.0 {
        r = r.child(columns(s, l, std::slice::from_ref(item), by_date, fit));
    }

    // 5. Direct remove `×` action (hidden at rest, revealed on hover/focus/context-target like prototype).
    let show_remove = hovered || targeted || focused;
    let remove_btn = IconButton::new(l, &icons::CLOSE, if by_date { "Remove from history" } else { "Remove this page from history" }).danger().press(move |s: &mut State, tx: &mut rune::Tx| {
        ensure_history_active(s);
        let rows = s.history_ui.listing.shown.as_ref().map(|sh| sh.rows_of(&key_remove)).unwrap_or_default();
        s.remove_history_rows(&rows);
        tx.animated();
    }).key(format!("history-remove-{key}")).focusable(false).opacity(if show_remove { 1.0 } else { 0.0 });
    r = r.child(remove_btn);

    if dragging_this {
        r = r.opacity(0.45);
    }
    if folded {
        // In from the fold's line.
        r = r.pl(if narrow { 23.0 } else { 32.0 });
    }

    // Drag source: drag history entry (or selected batch) onto horizontal Space dots, Kept section,
    // or Kept folders in the sidebar.
    r.drag_threshold(crate::drag::THRESHOLD)
        .on_drag_payload(move |s: &State| {
            let count = if s.history_ui.multi && s.history_ui.selected.contains_key(&key_payload) {
                super::links(&s.history_ui.picked()).len().max(1)
            } else {
                1
            };
            Some(rune::DragPayload::new(DragItem::History(count)))
        })
        .drag_preview_opacity(0.0)
        .on_payload_drag_start(move |s: &mut State, _p: &rune::DragPayload, tx: &mut Tx| {
            let entries = super::links(&s.history_ui.batch(&key_drag));
            s.history_ui.dragged = Some(key_drag.clone());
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
            s.history_ui.filters = None;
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
            let rows = s.history_ui.picked();
            if !rows.is_empty() {
                s.history_ui.modal = Some(HistoryModal::ConfirmRemove { rows });
                tx.animated();
            }
        }).key("history-bulk-remove");
        let mut keep_btn = Button::new(l, "Keep in Space").size(if short { Size::Small } else { Size::Medium }).primary().press(|s: &mut State, tx: &mut rune::Tx| {
            // The oldest first: each is kept after the one before it.
            let mut entries = super::links(&s.history_ui.picked());
            entries.reverse();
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
        .child(hairline(l))
        .child(foot)
}

fn empty_state(s: &State, l: &Look) -> El {
    let truly_empty = s.history.is_empty();
    let has_search = !s.history_ui.search.text.trim().is_empty();
    let has_date_filter = s.history_ui.date != DateFilter::All;

    let empty = if truly_empty {
        EmptyState::new(l, "No browsing history yet.").icon(&icons::HISTORY).words("Pages you visit outside private browsing appear here.")
    } else {
        let clear = has_search.then(|| {
            Button::new(l, "Clear search").press(|s: &mut State, tx| {
                s.history_ui.search = TextEdit::new("");
                s.history_ui.on_filter_changed();
                tx.animated();
            }).key("history-clear-search")
        });
        let reset = (has_date_filter || !has_search).then(|| {
            Button::new(l, "Reset filters").press(|s: &mut State, tx| {
                s.history_ui.reset_filters();
                tx.animated();
            }).key("history-reset-filters")
        });
        EmptyState::new(l, "No pages found").icon(if has_search { &icons::SEARCH } else { &icons::HISTORY }).actions(clear.into_iter().chain(reset))
    };
    empty.view().key("history-empty").pt(88.0).pb(40.0).px(24.0)
}

// ---- Floating overlays: toolbar dropdown & context menu -----------------------------------------

/// The Filters button with its menu open: the three choices in one, for a narrow pane.
fn filters_menu(s: &State, l: &Look, button: El) -> El {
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
        rows.push(MenuItem::new(l, e.label()).checked(picked).press(move |s: &mut State, tx: &mut Tx| pick_filter(s, e, tx)).key(e.key()));
    }
    Popup::under("history-filters-btn").within("history-root").mount(button.on_key(super::on_key), menu::card(l, rows, None).w(210.0), |s: &mut State, tx: &mut Tx| {
        s.history_ui.filters = None;
        if tx.by_keys() {
            // Opened with the mouse too: the keys go on from the button.
            tx.focus("history-filters-btn", true);
        }
        tx.animated();
    })
}

/// The right-click menu of a row, at the point that was pressed, or under the row the keys were on.
fn context_menu(root: El, l: &Look, ctx: &RowContextMenu, card_w: f32) -> El {
    let said = ctx.said();
    let mut card = Menu::new(l, "history-menu", "Page options", context_lines(&said), &ctx.keys, |s: &mut State, _| Some(&mut s.history_ui.context.as_mut()?.keys));
    for &act in ctx.acts() {
        let glyph = match act {
            ContextAct::Open => &icons::OPEN_IN_TAB,
            ContextAct::Keep => &icons::PLUS,
            ContextAct::Remove | ContextAct::RemovePage => &icons::TRASH,
        };
        if act == ContextAct::Remove {
            card = card.line();
        }
        card = card.item(|r| r.icon(glyph).danger(matches!(act, ContextAct::Remove | ContextAct::RemovePage)), move |s: &mut State, tx: &mut Tx| run_context(s, act, tx));
    }
    let close = |s: &mut State, tx: &mut Tx| {
        s.history_ui.context = None;
        tx.animated();
    };
    let card = card.view(on_context_key, close).modal_scope("history-root").w((card_w - 20.0).min(248.0));
    if let Some(row) = &ctx.row {
        return root.portal(MENUS, Popup::under(row.clone()).within("history-root").place(card));
    }
    let at = el().key("history-menu-at").pin(Some(ctx.pos[0]), Some(ctx.pos[1]), None, None).size(0.0, 0.0);
    root.child(at).portal(MENUS, Popup::at("history-menu-at").within("history-root").place(card))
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
        HistoryModal::ConfirmRemove { rows } => confirm_remove_dialog(l, rows, btn),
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

fn confirm_remove_dialog(l: &Look, rows: &[Picked], btn: Size) -> Asked {
    let n = rows.len();
    let title = if n == 1 { "Remove 1 page?".to_string() } else { format!("Remove {n} pages?") };
    let by_day = rows.iter().any(|r| r.day.is_some());
    let words = if by_day { "Their visits on other days stay. Kept links stay in their Spaces." } else { "Kept links stay in their Spaces." };
    let to_remove = rows.to_vec();
    let remove = Button::new(l, "Remove")
        .size(btn)
        .primary()
        .danger()
        .press(move |s: &mut State, tx: &mut Tx| {
            s.remove_history_rows(&to_remove);
            tx.animated();
        })
        .key("history-confirm-remove");
    (title, note(l, words), vec![modal_cancel_btn(l, btn), remove])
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

    // By Space, from its first: the trip, work, reading.
    let jars: Vec<_> = s.b.spaces.iter().filter(|sp| !sp.private).map(|sp| sp.jar).collect();
    let space = |host: &str| match host {
        "notion.so" | "figma.com" | "developer.apple.com" | "github.com" => 1,
        "are.na" | "fonts.google.com" => 2,
        _ => 0,
    };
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
    let mut store = crate::history_store::HistoryStore::in_memory(&[]);
    for (u, t, hh, mm, visits, d) in rows {
        // Its earlier visits only count.
        if visits > 1 {
            store.add(vec![lointain_core::commands::HistoryEntry { url: u.into(), title: t.into(), visits: visits - 1, last: 1 }]);
        }
        let jar = jars.get(space(&lointain_core::history::host_label(u))).or(jars.first()).copied().unwrap_or_default();
        store.add_visit(u, t, epoch(d, hh, mm), jar);
    }
    s.use_history(store);
}

/// The first fold of [`seed_busy_scene`]: four pages of one site.
pub const BUSY_FOLD: &str = "fold-day-2026-12-13-komoot.com-1";

/// A busier history over three Spaces, with runs of visits to one site.
pub fn seed_busy_scene(s: &mut State) {
    let jar = |s: &State, i: usize| s.b.spaces.iter().filter(|sp| !sp.private).nth(i).map(|sp| sp.jar).unwrap_or_default();
    let (a, b, c) = (jar(s, 0), jar(s, 1), jar(s, 2));
    let at = |day: i64, hh: u64, mm: u64| (LocalDate::new(2026, 12, 13).unwrap().sub_days(day).days_since_epoch() * 86_400) as u64 + hh * 3600 + mm * 60;
    let visits = [
        ("https://fieldwork.press/dolomites", "The Dolomites — Fieldwork", at(0, 15, 42), a),
        ("https://sbb.ch/bolzano", "Zürich HB to Bolzano", at(0, 15, 35), a),
        ("https://komoot.com/braies", "Lago di Braies loop", at(0, 15, 28), a),
        ("https://komoot.com/tre-cime", "Tre Cime di Lavaredo", at(0, 15, 24), a),
        ("https://komoot.com/alta-via", "Alta Via 1", at(0, 15, 21), a),
        ("https://komoot.com/seceda", "Seceda ridgeline", at(0, 15, 16), a),
        ("https://notion.so/trip", "Trip notes · December", at(0, 15, 9), a),
        ("https://figma.com/air", "Air · Component library", at(0, 10, 24), b),
        ("https://developer.apple.com/hig", "Human Interface Guidelines", at(0, 10, 10), b),
        ("https://developer.apple.com/lists", "Lists and tables", at(0, 10, 4), b),
        ("https://fonts.google.com/inter", "Inter — Google Fonts", at(0, 9, 55), b),
        ("https://forestis.it/rooms", "Forestis — Rooms and suites", at(1, 18, 54), a),
        ("https://schgaguler.com/", "Hotel Schgaguler", at(1, 18, 43), a),
        ("https://sbb.ch/brixen", "Train timetable to Brixen", at(1, 18, 24), a),
        ("https://github.com/lointain/issues", "Lointain · Issues", at(1, 11, 16), b),
        ("https://github.com/lointain/pull/190", "Right-click menus take the sidebar’s colour", at(1, 11, 12), b),
        ("https://github.com/lointain/pull/189", "Show the agent pill alone", at(1, 11, 8), b),
        ("https://github.com/lointain/pull/188", "Wait for an agent’s question", at(1, 11, 7), b),
        ("https://github.com/lointain/pull/186", "Move Space switching", at(1, 11, 6), b),
        ("https://github.com/lointain/actions", "Lointain · Actions", at(1, 11, 5), b),
        ("https://notion.so/spatial", "Spatial browsing notes", at(1, 11, 3), b),
        ("https://are.na/sidebar", "Sidebar patterns", at(1, 10, 52), c),
        ("https://fieldwork.press/dolomites", "The Dolomites — Fieldwork", at(1, 9, 40), a),
        ("https://komoot.com/tre-cime", "Tre Cime di Lavaredo", at(3, 13, 5), a),
        ("https://komoot.com/alta-via", "Alta Via 1", at(3, 12, 48), a),
        ("https://fieldwork.press/guide", "A guide to the Alps", at(3, 12, 23), a),
        ("https://are.na/focus", "Designing for focus", at(8, 17, 11), c),
        ("https://fonts.google.com/web", "Typography on the web", at(8, 17, 3), c),
    ];
    let mut store = crate::history_store::HistoryStore::in_memory(&[]);
    for (url, title, at, jar) in visits.into_iter().rev() {
        store.add_visit(url, title, at, jar);
    }
    s.use_history(store);
}
