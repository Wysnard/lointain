use lointain_core::url;
use lointain_core::{FolderId, Section, TabId};
use rune::{Color, Cursor, El, Key, KeyEvent, Transition, Tx, col, el, icon, row, spacer, text, text_input};

use crate::drag::{self, DragItem, Spot};
use crate::icons;
use crate::look::Look;
use crate::state::{BarMode, State};

use super::pins::{insert_line_color, landing, pin_slot_style, pin_zone, pins, space_dot_near_item};
use super::rows::{kept_tab_row, row_slot, split_row};
use super::{address_cow, chord, hand, icon_button, nav_sidebar_button, sidebar_hover, sidebar_icon, sidebar_ink, sidebar_on_right, sidebar_regular};

// ---- Sidebar column -----------------------------------------------------------------------------

pub(super) fn sidebar(s: &State, l: &Look, reduced_transparency: bool, win_h: f32, reduced_motion: bool) -> El {
    sidebar_content(s, l, reduced_transparency, win_h, reduced_motion, false)
}

pub(crate) fn sidebar_content(s: &State, l: &Look, reduced_transparency: bool, win_h: f32, reduced_motion: bool, peeking: bool) -> El {
    let w = s.theme.layout.sidebar_width;
    let active = s.b.current().active;
    let nav = active.and_then(|t| s.nav.get(&t)).copied().unwrap_or_default();
    let loading = s.b.active_tab().is_some_and(|t| t.loading);

    // The top row, built again only when something it draws changed (`rune::memo`). The memo keys
    // it, and a keyed box is an accessibility group: `role("none")` keeps it out of the tree, so
    // its buttons stay the sidebar's own, as before the memo.
    let look_key = l.fingerprint();
    let on_right = sidebar_on_right(s);
    let back_exp = s.nav_history.is_expanded_for(active, crate::nav_history::NavDirection::Back);
    let fwd_exp = s.nav_history.is_expanded_for(active, crate::nav_history::NavDirection::Forward);
    let top = rune::memo(
        "sidebar-top",
        (look_key, on_right, active.is_some(), nav.back, nav.forward, loading, back_exp, fwd_exp, peeking),
        || {
            let mut top = row()
                .w_full()
                .h(38.0)
                .center_y()
                .gap(2.0)
                .window_drag()
                .role("none");
            if !on_right {
                top = top.child(el().w(74.0));
            }
            top
                .child(spacer())
                .child(icon_button(l, &icons::DOWNLOAD, "Downloads", true, |s, tx| {
                    if s.downloads_drawer.open {
                        s.close_downloads_drawer(tx);
                    } else {
                        s.open_downloads_drawer(tx);
                    }
                }).key("sidebar-downloads").size(26.0, 28.0))
                .child(icon_button(l, &icons::SIDEBAR, "Hide sidebar", true, |s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx)))
                .child(nav_sidebar_button(s, l, active, crate::nav_history::NavDirection::Back, nav.back, peeking))
                .child(nav_sidebar_button(s, l, active, crate::nav_history::NavDirection::Forward, nav.forward, peeking))
                .child(icon_button(l, if loading { &icons::STOP } else { &icons::RELOAD }, "Reload", active.is_some(), move |s, tx| {
                    if let Some(t) = s.b.current().active {
                        if s.b.tab(t).is_some_and(|t| t.loading) {
                            s.engine.send(lointain_engine::Command::Stop(t.0))
                        } else {
                            s.run(lointain_core::commands::Action::Reload, tx)
                        }
                    }
                }))
        },
    );

    if s.downloads_drawer.open {
        return crate::downloads_drawer::view(s, l, top, peeking, reduced_motion);
    }

    // `active_site`'s flags, without its strings.
    let (site_secure, site_not_secure) = crate::site_info::active_site_flags(s);
    let site_open = s.site_info.is_some();
    let (addr, secure, unsafe_page, is_doc, active_ext) = match s.b.active_tab() {
        Some(t) => {
            // While a typed address loads, the pill shows it; the page's own once it lands.
            let shown = s.pending.get(&t.id).filter(|_| t.loading).unwrap_or(&t.url);
            let secure = site_secure;
            // An http page, or https whose certificate Chromium did not accept, says so.
            let not_secure = site_not_secure;
            let is_doc = url::is_file(shown) || url::is_pdf_url(shown);
            let active_ext = crate::extensions::extension_id_of_url(shown).map(|eid| {
                let name = s.extensions.iter().find(|e| e.id == eid).map(|e| e.name.as_str()).unwrap_or("Extension");
                (eid, name)
            });
            (address_cow(s, shown), secure, not_secure, is_doc, active_ext)
        }
        None => (std::borrow::Cow::Borrowed("Search or type a URL"), false, false, false, None),
    };
    let copy_hint_active = s.copy_hint.is_active();
    let has_site_trigger = secure || unsafe_page;
    let zoom_key = crate::zoom::active_zoom(s)
        .filter(|(_, z)| z.percent != 100)
        .map(|(id, z)| (z.percent, s.zoom_popover.as_ref().is_some_and(|p| p.tab == id)));
    // The zoom badge shows exactly when the zoom is not 100%.
    let has_trailing = zoom_key.is_some();
    let build_address = || {
        let addr_icon_color = if l.dark { l.muted } else { sidebar_icon(l) };
        let warn_icon_color = if l.dark { crate::look::color("#F28BA8") } else { crate::look::color("#AA492F") };
        let leading = if has_site_trigger {
            let btn_label = if secure { "Site information" } else { "Site information — Not secure" };
            let glyph = if secure {
                let mut g = icon(&icons::LOCK, 14.0).color(addr_icon_color).label("Secure connection");
                if !l.dark {
                    g = g.group_color(l.ink);
                }
                g
            } else {
                icon(&icons::ALERT_TRIANGLE, 14.0).color(warn_icon_color).label("Connection is not secure")
            };
            let mut btn = row()
                .key("site-info-button")
                .role("button")
                .label(btn_label)
                .expanded(site_open)
                .controls("site-info")
                .focusable(true)
                .press_on_return()
                .size(26.0, 26.0)
                .center()
                .radius((s.theme.radius.control - 3.0).max(4.0))
                .hover_group()
                .hover_fill(if l.dark { l.wash(0.12) } else { sidebar_hover(l) })
                .cursor(hand(s, Cursor::Pointer))
                .shrink_by(0.0)
                .on_press(|s: &mut State, tx: &mut rune::Tx| s.toggle_site_info(tx))
                .child(glyph);
            if site_open {
                btn = btn.fill(if l.dark { l.wash(0.14) } else { l.ink.alpha(0.09) });
            }
            btn
        } else if let Some((ext_id, ext_name)) = active_ext {
            crate::extensions::glyph(s, l, ext_id, ext_name, 16.0)
        } else {
            let mut addr_icon = if is_doc {
                icon(&icons::DOCUMENT, 14.0).color(addr_icon_color).label("Document")
            } else {
                icon(&icons::SEARCH, 14.0).color(addr_icon_color)
            };
            if !l.dark {
                addr_icon = addr_icon.group_color(l.ink);
            }
            addr_icon
        };
        let zoom_badge = crate::zoom::badge(s, l);
        let has_trailing = zoom_badge.is_some();
        let mut addr_text = text(addr.as_ref())
            .key(crate::copy_hint::DOMAIN_TEXT_KEY)
            .font(if l.dark { l.body() } else { sidebar_regular(l) })
            .color(if active.is_some() {
                if l.dark { l.ink } else { sidebar_ink(l) }
            } else {
                l.muted
            })
            .truncate()
            .min_w(0.0)
            .shrink();
        if !l.dark && active.is_some() {
            addr_text = addr_text.group_color(l.ink);
        }
        if copy_hint_active {
            addr_text = addr_text.on_layout(move |s: &mut State, r: [f32; 4]| {
                s.copy_hint.record_text_width(active, r[2]);
            });
        }
        let mut domain_hit = row()
            .key(crate::copy_hint::DOMAIN_KEY)
            .role("button")
            .label("Address")
            .focusable(true)
            .press_on_return()
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .center_y()
            .cursor(hand(s, Cursor::Text))
            .on_hover_change(crate::copy_hint::on_hover)
            .on_focus_change(crate::copy_hint::on_focus)
            .on_press(|s: &mut State, tx: &mut rune::Tx| s.open_bar(BarMode::Edit, tx))
            .child(addr_text);
        if copy_hint_active {
            domain_hit = domain_hit.on_layout(|s: &mut State, r: [f32; 4]| {
                s.copy_hint.record_domain_width(r[2]);
            });
        }
        if let Some(inline_hint) = crate::copy_hint::inline_el(s, l, &addr, has_site_trigger, unsafe_page, has_trailing, reduced_motion) {
            domain_hit = domain_hit.child(inline_hint);
        }
        if s.copy_hint.is_visible() {
            domain_hit = domain_hit.described_by(crate::copy_hint::TOOLTIP_KEY);
        }
        let mut address = row()
            .key("address")
            .role("group")
            .label("Address")
            .w_full()
            .h(36.0)
            .pl(if has_site_trigger { 4.0 } else { 10.0 })
            .pr(if has_trailing { 5.0 } else { 10.0 })
            .gap(if has_site_trigger { 3.0 } else { 8.0 })
            .center_y()
            .radius(s.theme.radius.control)
            .fill(if l.dark { l.wash(0.065) } else { Color::WHITE.alpha(0.68) })
            .hover_fill(if l.dark { l.wash(0.10) } else { Color::WHITE.alpha(0.86) })
            .hover_group()
            .cursor(hand(s, Cursor::Text))
            .on_press(|s: &mut State, tx: &mut rune::Tx| s.open_bar(BarMode::Edit, tx))
            .child(leading)
            .child(domain_hit);
        if unsafe_page {
            address = address.child(
                row()
                    .key("site-info-not-secure")
                    .role("button")
                    .label("Not secure")
                    .h(22.0)
                    .px(5.0)
                    .center_y()
                    .radius(5.0)
                    .hover_fill(if l.dark { l.wash(0.10) } else { warn_icon_color.alpha(0.10) })
                    .cursor(hand(s, Cursor::Pointer))
                    .shrink_by(0.0)
                    .on_press(|s: &mut State, tx: &mut rune::Tx| s.toggle_site_info(tx))
                    .child(text("Not secure").font(l.font(11.0, 650.0)).color(warn_icon_color)),
            );
        }
        if let Some(zb) = zoom_badge {
            address = address.child(zb);
        }
        address
    };
    // Built again only when something it draws changed; the copy hint, an extension's glyph
    // and a drag read more of the state, so then it is built every time.
    let address = if !copy_hint_active && active_ext.is_none() && s.drag.is_none() && !s.copy_hint.is_visible() {
        rune::memo(
            "address",
            (look_key, s.theme.radius.control.to_bits(), active.is_some(), addr.as_ref(), secure, unsafe_page, is_doc, site_open, zoom_key),
            build_address,
        )
    } else {
        build_address()
    };

    let sp = s.b.current();
    let pins = pins(s, l);
    let ext_dock = crate::extensions::dock(s, l, reduced_motion);
    let tray_el = crate::tab_selection::tray(s, l, reduced_motion);
    let ext_dock = ext_dock.filter(|_| ext_dock_fits(s, win_h, peeking, tray_el.is_some()));
    let has_ext_dock = ext_dock.is_some();
    let has_kept = sp.has_kept_content()
        || s.folder_editor.as_ref().is_some_and(|ed| ed.folder.is_none() && ed.section == Section::Kept)
        || matches!(s.drag.map(|d| d.item), Some(DragItem::History(_)));
    let has_reg_folders = sp.folders_in(Section::Regular).next().is_some()
        || s.folder_editor.as_ref().is_some_and(|ed| ed.folder.is_none() && ed.section == Section::Regular);
    let in_private = s.b.in_private();
    let has_visible_downloads = s.config.downloads.sidebar
        && s.downloads.iter().any(|i| crate::downloads::is_visible(i, in_private));
    let (scroll_upper, downloads_budget) = sidebar_layout_plan(
        s,
        win_h,
        peeking,
        has_ext_dock,
        has_kept,
        has_reg_folders,
        tray_el.is_some(),
        has_visible_downloads,
    );

    let new_tab_hint = s.keymap.hint("bar.open");
    let build_new_tab = || {
        let mut plus_icon = icon(&icons::PLUS, 16.0).color(if l.dark { l.muted } else { sidebar_icon(l) });
        let mut new_tab_label = text("New tab")
            .font(if l.dark { l.body() } else { sidebar_regular(l) })
            .color(if l.dark { l.muted } else { sidebar_ink(l) })
            .grow(1.0);
        if !l.dark {
            plus_icon = plus_icon.group_color(l.ink);
            new_tab_label = new_tab_label.group_color(l.ink);
        }
        let mut new_tab = row()
            .key("new-tab")
            .role("button")
            .label("New tab")
            .w_full()
            .h(s.theme.layout.row_height)
            .px(10.0)
            .gap(10.0)
            .center_y()
            .radius(s.theme.radius.control)
            .hover_group()
            .hover_fill(if l.dark { l.wash(0.07) } else { sidebar_hover(l) })
            .cursor(hand(s, Cursor::Pointer))
            .on_press(|s: &mut State, tx: &mut rune::Tx| s.open_bar(BarMode::NewTab, tx))
            .on_secondary_press_local(|s: &mut State, p, tx| s.open_sidebar_menu(Some(Section::Regular), p, tx))
            .child(plus_icon)
            .child(new_tab_label);
        if l.dark {
            new_tab = new_tab.child(chord(l, &new_tab_hint));
        } else if !new_tab_hint.is_empty() {
            new_tab = new_tab.child(text(new_tab_hint.as_str()).font(l.font(11.0, 600.0)).color(l.muted.alpha(0.85)));
        }
        el().key("new-tab-zone").w_full().my(-10.0).py(10.0).child(new_tab)
    };
    // Dropped on the New tab row, a tab goes to the top of today's list; a dragged folder
    // converts into the Regular section at index 0.
    // With no drag it is no drop target and is built again only when something it draws changed.
    let new_tab = if s.drag.is_none() {
        rune::memo("new-tab-zone", (look_key, s.theme.layout.row_height.to_bits(), s.theme.radius.control.to_bits(), new_tab_hint.as_str()), build_new_tab)
    } else {
        drag::item_target(
            s,
            build_new_tab(),
            |s, it| match it {
                DragItem::History(_) => false,
                DragItem::Tabs { .. } => crate::selection_drag::can_drop_on_regular_gap(s, &s.drag_tabs),
                _ => true,
            },
            |s, it, _| match it {
                DragItem::Tab(_) => Some(Spot::Gap { pinned: false, gap: 0 }),
                DragItem::Tabs { .. } => {
                    let sp = s.b.current();
                    let any_in_split = s.drag_tabs.iter().any(|&id| sp.split_of(id).is_some());
                    crate::selection_drag::multi_place_index(&sp.tabs, &s.drag_tabs, 0, any_in_split)
                        .map(|_| Spot::Gap { pinned: false, gap: 0 })
                }
                DragItem::Folder(_) => Some(Spot::FolderOrder { section: Section::Regular, gap: 0 }),
                DragItem::History(_) => None,
            },
        )
    };

    let kept_el = kept_section(s, l, active, win_h, scroll_upper, reduced_motion);
    let reg_folders_el = regular_folders_section(s, l, active, win_h, scroll_upper, reduced_motion);

    let rendered_rows: Vec<(usize, TabId)> = drag::rendered_tab_rows(sp);
    // Open a real row-height slot where the dragged tab will land (mirroring `pins()`), so
    // neighbouring row titles part cleanly around the lifted card and are never covered.
    let own_row = s.dragging().filter(|t| sp.split_of(*t).is_none()).and_then(|t| rendered_rows.iter().position(|&(_, id)| id == t));
    let vis_gap_of = |g: usize| rendered_rows.iter().position(|&(raw, _)| raw >= g).unwrap_or(rendered_rows.len());
    let slot_vis = landing(s, false).map(|g| {
        let vg = vis_gap_of(g);
        match own_row {
            Some(j) if j < rendered_rows.len() => (if j < vg { vg.saturating_sub(1) } else { vg }).min(rendered_rows.len() - 1),
            _ => vg.min(rendered_rows.len()),
        }
    });
    let multi_gap = if s.is_multi_tab_drag() {
        match s.drag.and_then(|d| d.over) {
            Some(Spot::Gap { pinned: false, gap }) if crate::selection_drag::can_drop_on_regular_gap(s, &s.drag_tabs) => Some(gap),
            _ => None,
        }
    } else {
        None
    };
    let mut row_els: Vec<El> = Vec::with_capacity(rendered_rows.len() + 1);
    for (vis, &(raw, id)) in rendered_rows.iter().enumerate() {
        if own_row == Some(vis) && slot_vis.is_some() {
            continue;
        }
        // Only the element that lands at visual index 0 gets `ROW_TOP_FIRST`; when `row_slot`
        // occupies visual index 0, the first real row moves to index 1 with normal `ROW_PAD_Y`.
        let is_first = row_els.is_empty() && slot_vis != Some(0);
        // A split's two tabs share one row, in the cell of the first of them; a split with a
        // pinned tab is a tile among the pins instead.
        let mut cell = match sp.split_of(id) {
            Some(x) => split_row(s, l, *x, active, is_first),
            None => kept_tab_row(s, l, look_key, id, active == Some(id), is_first, false),
        };
        if let Some(g) = multi_gap {
            let line_c = insert_line_color(s, l);
            let before_here = (vis == 0 && g == 0) || (vis > 0 && g == raw);
            let after_last = vis + 1 == rendered_rows.len() && g == sp.tabs.len();
            if before_here {
                cell = cell.child(crate::selection_drag::reorder_insert_guide(
                    line_c,
                    format!("multi-line-{vis}"),
                    0.0,
                    false,
                ));
            } else if after_last {
                cell = cell.child(crate::selection_drag::reorder_insert_guide(
                    line_c,
                    "multi-line-end",
                    0.0,
                    true,
                ));
            }
        }
        row_els.push(cell);
    }
    if let Some(to) = slot_vis {
        let at = to.min(row_els.len());
        row_els.insert(at, row_slot(s, l, at == 0));
    }
    let row_count = row_els.len();
    let list = col().w_full().children(row_els);
    // When the list overflows (say Downloads opened at a short window), its viewport holds whole
    // rows only, so revealing the active tab never leaves a sliced title at the top.
    let snapped_h = if s.drag.is_none() { whole_rows_height(s.theme.layout.row_height, row_count, s.tab_list_room) } else { None };
    // Hit-test the entire today-list against the fixed visual cell grid (`drag::list_gap_for_drag`),
    // accounting for scroll offset, so rows part the instant the hand enters them without jitter.
    let mut tab_list = col()
        .key("tab-list")
        .multiselectable(true)
        .w_full()
        .min_h(if sp.tabs.is_empty() { 0.0 } else { 38.0 })
        .scroll(rune::ScrollSpec::default())
        .on_secondary_press_local(|s: &mut State, p, tx| s.open_sidebar_menu(Some(Section::Regular), p, tx))
        .child(list);
    tab_list = match snapped_h {
        Some(h) => tab_list.h(h).shrink_by(0.0),
        None => tab_list.grow(1.0),
    };
    if snapped_h.is_some() || s.tab_list_hidden_above {
        // Edge-triggered (never per frame): rows hidden above turn the overflow cue on.
        tab_list = tab_list.on_near_top_if(1.0, |s: &mut State, near: bool| {
            let hidden = !near;
            let changed = s.tab_list_hidden_above != hidden;
            s.tab_list_hidden_above = hidden;
            changed
        });
    }
    if s.drag.is_some() {
        let scroll = s.tab_list_scroll.clone();
        tab_list = tab_list
            .on_layout(|s: &mut State, r: [f32; 4]| s.tab_list_rect = Some(crate::sidebar_peek::to_main_rect(s, r)))
            .on_scroll_offset(move |pos| scroll.set(pos.offset[1]));
    } else if s.hover_preview.is_active() {
        let scroll = s.hover_preview.scroll_offsets[0].clone();
        tab_list = tab_list.on_scroll_offset(move |pos| scroll.set(pos.offset[1]));
    }
    let rest = drag::item_target(
        s,
        tab_list,
        |s, it| match it {
            DragItem::History(_) => false,
            DragItem::Tabs { .. } => crate::selection_drag::can_drop_on_regular_gap(s, &s.drag_tabs),
            _ => true,
        },
        move |s, it, p| match it {
            DragItem::Tab(t) => {
                let sp = s.b.current();
                let rows = drag::rendered_tab_rows(sp);
                let y_in_list = p.y + s.tab_list_scroll.get();
                drag::list_gap_for_drag(sp, &rows, t, s.theme.layout.row_height, y_in_list, landing(s, false))
                    .map(|gap| Spot::Gap { pinned: false, gap })
            }
            DragItem::Tabs { .. } => {
                let sp = s.b.current();
                let rows = drag::rendered_tab_rows(sp);
                let y_in_list = p.y + s.tab_list_scroll.get();
                crate::selection_drag::multi_list_gap_at(sp, &rows, &s.drag_tabs, s.theme.layout.row_height, y_in_list)
                    .map(|gap| Spot::Gap { pinned: false, gap })
            }
            DragItem::Folder(_) => {
                let count = s.b.current().folders_in(Section::Regular).count();
                Some(Spot::FolderOrder { section: Section::Regular, gap: count })
            }
            DragItem::History(_) => None,
        },
    );

    let zone_up = s.dragging().is_some_and(|t| s.b.is_private(t) == s.b.in_private())
        && s.drop_preview.is_none()
        && sp.pinned.is_empty();
    let header = if let Some(z) = pin_zone(s, l) {
        let h = if s.b.in_private() { 34.0 } else { 22.0 };
        row().key("space-title").w_full().h(h).child(z)
    } else {
        space_title(s, l).key("space-title")
    };
    let mut c = col()
        .key("sidebar")
        .w(w)
        .h_full()
        .px(10.0)
        .pb(if peeking { 6.0 } else { 10.0 })
        .gap(10.0)
        .on_wheel(move |s: &mut State, ev: rune::WheelEvent, tx: &mut Tx| crate::space_swipe::on_wheel(s, ev, reduced_motion, tx));
    if peeking {
        c = c.pt(8.0);
    } else {
        // The toolbar and the address take no drop: letting go there puts the item back.
        c = c.child(drag::nowhere(s, top));
    }
    c = c.child(drag::nowhere(s, address));

    // The divider hides under the pin zone while it shows (it would draw over it).
    // When the kept section is empty and a folder is dragged over the divider, it offers to convert
    // into Kept without shifting the tab list below.
    let divider_over_kept = matches!(s.drag.and_then(|d| d.over), Some(Spot::KeptGap(_) | Spot::FolderOrder { section: Section::Kept, .. }))
        && !sp.has_kept_content();
    let divider = el()
        .key("divider")
        .w_full()
        .px(4.0)
        .child(el().w_full().h(if divider_over_kept { 2.0 } else { 1.0 }).fill(if zone_up {
            l.line.alpha(0.0)
        } else if divider_over_kept {
            insert_line_color(s, l)
        } else {
            l.line
        }));
    let divider = drag::item_target(
        s,
        divider,
        |s, it| match it {
            DragItem::History(_) => false,
            DragItem::Tabs { .. } => crate::selection_drag::can_drop_on_regular_gap(s, &s.drag_tabs),
            _ => true,
        },
        |s, it, _| match it {
            DragItem::Tab(_) => Some(Spot::Gap { pinned: false, gap: 0 }),
            DragItem::Tabs { .. } => {
                let sp = s.b.current();
                let any_in_split = s.drag_tabs.iter().any(|&id| sp.split_of(id).is_some());
                crate::selection_drag::multi_place_index(&sp.tabs, &s.drag_tabs, 0, any_in_split)
                    .map(|_| Spot::Gap { pinned: false, gap: 0 })
            }
            DragItem::Folder(_) => {
                if !s.b.current().has_kept_content() {
                    Some(Spot::FolderOrder { section: Section::Kept, gap: 0 })
                } else {
                    Some(Spot::FolderOrder { section: Section::Regular, gap: 0 })
                }
            }
            DragItem::History(_) => None,
        },
    );

    // The Space's own part (title to tab list) in one pane, which a sideways swipe slides
    // aside to bring in the next Space (`space_swipe.rs`); what is profile-wide stays put.
    let mut pane = col().key("space-pane").w_full().min_h(0.0).grow(1.0).gap(10.0);
    if scroll_upper {
        // Dense compact height: scroll the upper workspace (Space header, pins,
        // kept tabs, New tab, and folders) so the tab list, compact Downloads card, selection tray,
        // and Spaces footer with its full bottom inset never overflow or get pushed off screen.
        let mut upper = col()
            .key("sidebar-upper")
            .w(w - 14.0)
            .min_h(0.0)
            .shrink_by(1.0)
            .mx(-3.0)
            .px(3.0)
            .my(-3.0)
            .py(3.0)
            .gap(10.0)
            .scroll(rune::ScrollSpec::default());
        upper = upper.child(header);
        upper = upper.child(pins.unwrap_or_else(el));
        if let Some(kept) = kept_el {
            if !sp.pinned.is_empty() {
                upper = upper.child(el().key("pins-divider").w_full().px(4.0).child(el().w_full().h(1.0).fill(l.line)));
            }
            upper = upper.child(kept);
        }
        upper = upper.child(divider).child(new_tab);
        if let Some(rf) = reg_folders_el {
            upper = upper.child(rf);
        }
        pane = pane.child(upper);
    } else {
        pane = pane.child(header);
        // Always a child, empty for a space with no pins, so switching spaces keeps every row after
        // it in its place (a child coming and going made the old rows ghost over the new ones).
        pane = pane.child(pins.unwrap_or_else(el));
        if let Some(kept) = kept_el {
            if !sp.pinned.is_empty() {
                pane = pane.child(el().key("pins-divider").w_full().px(4.0).child(el().w_full().h(1.0).fill(l.line)));
            }
            pane = pane.child(kept);
        }
        pane = pane.child(divider).child(new_tab);
        if let Some(rf) = reg_folders_el {
            pane = pane.child(rf);
        }
    }
    // The frame takes the room the sidebar leaves the list and reports it; the list inside keeps
    // to whole rows of it when it overflows, with a hairline over its top while rows hide above.
    let mut frame = col()
        .key("tab-list-frame")
        .w_full()
        .min_h(if sp.tabs.is_empty() { 0.0 } else { 38.0 })
        .grow(1.0)
        .on_layout_tx(move |s: &mut State, r: [f32; 4], tx: &mut Tx| {
            // Only a change in the snapped height asks for a new view: a room that grows or
            // shrinks within the same whole rows (or while everything fits) costs nothing.
            let row_h = s.theme.layout.row_height;
            let before = whole_rows_height(row_h, row_count, s.tab_list_room);
            s.tab_list_room = r[3];
            if whole_rows_height(row_h, row_count, r[3]) != before {
                // The viewport snaps to a new height: bring the active tab back into view
                // against it (the next poll reveals it again), so it settles on whole rows.
                s.revealed = None;
            } else {
                tx.live_only();
            }
        });
    if snapped_h.is_some() && s.tab_list_hidden_above {
        frame = frame.child(
            el().key("tab-list-more-above")
                .w_full()
                .h(1.0)
                .px(8.0)
                .shrink_by(0.0)
                .child(el().w_full().h(1.0).fill(l.line)),
        );
    }
    pane = pane.child(frame.child(rest));
    c = c.child(crate::space_swipe::pane(s, l, pane, win_h));
    if let Some(d) = crate::downloads::view(s, l, win_h, downloads_budget, reduced_motion) {
        c = c.child(drag::nowhere(s, d));
    }
    if let Some(tray) = tray_el {
        c = c.child(drag::nowhere(s, tray));
    }
    // The extension dock sits directly above the Spaces footer (profile-wide across spaces).
    if let Some(dock) = ext_dock {
        c = c.child(drag::nowhere(s, dock));
    }
    // The row of horizontal space dots keeps its exact resting geometry during drag; a generous
    // wrapper resolves the small gaps and vertical margins around eligible target dots without
    // shifting layout, while non-eligible areas return None so drops there go nowhere.
    let spaces_el = spaces_bar(s, l, reduced_motion, has_ext_dock);
    let dots = if s.drag.is_some() {
        drag::item_target(
            s,
            el().key("spaces-zone").w_full().mt(-2.0).pt(2.0).mb(-6.0).pb(6.0).child(spaces_el),
            |_, _| true,
            |s, it, p| space_dot_near_item(s, it, p.window_x, p.window_y).map(Spot::Space),
        )
    } else {
        spaces_el
    };
    let mut c = c.child(dots);
    if let Some(panel) = crate::appearance::panel(s, l, reduced_transparency, win_h, reduced_motion) {
        c = c.child(drag::nowhere(s, panel));
    }
    if let Some(panel) = crate::site_info::panel(s, l, win_h, reduced_motion, peeking) {
        c = c.child(drag::nowhere(s, panel));
    }
    if let Some(panel) = crate::zoom::panel(s, l, reduced_motion, peeking) {
        c = c.child(drag::nowhere(s, panel));
    }
    if let Some(panel) = crate::copy_hint::panel(s, l, &addr, has_site_trigger, unsafe_page, has_trailing, reduced_motion, peeking) {
        c = c.child(panel);
    }
    if let Some(tip) = crate::spaces_footer::reorder_tooltip(s, l, reduced_motion) {
        c = c.child(tip);
    }
    let c = if s.drag.is_some() || s.spaces_footer.is_reordering() {
        c.cursor(Cursor::Grabbing)
    } else {
        c
    };
    drag::fallback(s, c)
}

// ---- Height planning: rows, chrome & dock fit ---------------------------------------------------

/// The regular tab list's viewport height when `rows` rows of `row_height` overflow `room`:
/// whole rows only (at least one, the active tab revealed in it), leaving a point for the
/// overflow hairline. `None` when every row fits or the room is not measured yet. Rows are
/// `row_height + 2 * ROW_PAD_Y` apart and the first carries `ROW_TOP_FIRST` above it.
pub fn whole_rows_height(row_height: f32, rows: usize, room: f32) -> Option<f32> {
    let pitch = row_height + 2.0 * drag::ROW_PAD_Y;
    let lead = drag::ROW_TOP_FIRST - drag::ROW_PAD_Y;
    let content = lead + rows as f32 * pitch;
    if rows == 0 || room <= 0.0 || content <= room + 0.5 {
        return None;
    }
    let fit = (((room - 1.0 - lead) / pitch).floor().max(1.0)) as usize;
    Some(lead + fit.min(rows) as f32 * pitch)
}

/// The height the sidebar plans for: the window's, else the page slot's bottom, else the default
/// window's.
fn sidebar_plan_height(s: &State, win_h: f32) -> f32 {
    if win_h.is_finite() && win_h > 0.0 {
        win_h
    } else {
        s.slot.map(|r| r[1] + r[3]).unwrap_or(crate::WINDOW.1)
    }
}

/// The sidebar's fixed chrome that always comes first: Spaces footer with its bottom inset,
/// selection tray, top toolbar, address and the minimum usable tab list, with their gaps.
fn sidebar_chrome_min(s: &State, peeking: bool, has_tray: bool) -> f32 {
    let gap = 10.0_f32;
    let pt = if peeking { 8.0 } else { 0.0 };
    let pb = if peeking { 6.0 } else { 10.0 };
    let mut outer = pt + pb + crate::spaces_footer::FOOTER_HEIGHT;
    if has_tray {
        outer += 36.0 + gap;
    }
    if !peeking {
        outer += 38.0 + gap; // top toolbar
    }
    outer += 36.0 + gap; // address bar
    let tab_min = if s.b.current().tabs.is_empty() { 0.0 } else { 38.0 };
    outer + tab_min + gap
}

/// Whether the extension dock fits beside the chrome that comes first (and the upper
/// workspace's gap). Only a window shorter than the 480pt minimum (under about 310pt) leaves it
/// out, which the impossible-budget case of `design_audit_fixes` reaches; the command bar's
/// Extensions scope still reaches every extension then.
fn ext_dock_fits(s: &State, win_h: f32, peeking: bool, has_tray: bool) -> bool {
    let gap = 10.0_f32;
    sidebar_chrome_min(s, peeking, has_tray) + gap + crate::extensions::DOCK_HEIGHT + gap <= sidebar_plan_height(s, win_h) + 0.5
}

/// Plans the vertical sidebar layout for `win_h`: returns `(scroll_upper, downloads_budget)`.
///
/// Guarantees that the Spaces footer (with its full bottom inset), selection tray (when shown),
/// usable tab list, and—whenever downloads are visible—at least the 44pt compact Downloads card
/// stay inside the window in both docked and peeking sidebars. When dense upper content
/// (multiple pin rows, kept tabs, folders) would otherwise overflow
/// or crowd out the compact card, `scroll_upper` wraps the upper workspace in a scrollable region
/// while capping downloads to the compact summary so content stays reachable without oscillation.
#[allow(clippy::too_many_arguments)]
fn sidebar_layout_plan(
    s: &State,
    win_h: f32,
    peeking: bool,
    has_ext_dock: bool,
    has_kept: bool,
    has_reg_folders: bool,
    has_tray: bool,
    has_visible_downloads: bool,
) -> (bool, f32) {
    let h = sidebar_plan_height(s, win_h);
    let gap = 10.0_f32;
    let grid_w = s.theme.layout.sidebar_width - 20.0 + 6.0;
    let per = drag::pins_per_row(grid_w).max(1);
    let sp = s.b.current();
    let row_min = s.theme.layout.row_height.min(34.0);

    // 1. Fixed outer chrome (see `sidebar_chrome_min`), plus the extension dock when it shows.
    let mut outer = sidebar_chrome_min(s, peeking, has_tray);
    if has_ext_dock {
        outer += crate::extensions::DOCK_HEIGHT + gap;
    }

    // 2. Minimum height required by the upper workspace if laid out directly (no upper scroll).
    let mut upper_min = 0.0_f32;
    let header_h = if s.creating_space.is_some()
        || (!s.b.in_private() && s.renaming.as_ref().is_some_and(|(id, _)| *id == sp.id))
    {
        28.0
    } else if s.b.in_private() {
        34.0
    } else {
        22.0
    };
    upper_min += header_h + gap;
    if sp.pinned.is_empty() {
        upper_min += gap; // empty pin placeholder still occupies a flex slot
    } else {
        let mut pin_cells = 0usize;
        for (raw, &id) in sp.pinned.iter().enumerate() {
            let skip = sp.split_of(id).is_some_and(|x| {
                x.partner(id)
                    .is_some_and(|o| sp.pinned.iter().position(|p| *p == o).is_some_and(|oi| oi < raw))
            });
            if !skip {
                pin_cells += 1;
            }
        }
        let rows = pin_cells.max(1).div_ceil(per);
        upper_min += rows as f32 * 48.0 - 6.0 + gap;
    }
    if has_kept {
        if !sp.pinned.is_empty() {
            upper_min += 1.0 + gap; // pins-divider
        }
        upper_min += row_min + gap; // minimum unclipped kept row
    }
    upper_min += 1.0 + gap; // divider
    upper_min += s.theme.layout.row_height + gap; // new-tab row
    if has_reg_folders {
        upper_min += row_min + gap; // minimum unclipped regular folder row
    }

    let direct_min_no_dl = outer + upper_min;
    let direct_dl_budget = (h - direct_min_no_dl - gap).max(0.0);

    // Trigger upper scrolling whenever direct layout would overflow the window (even with no
    // downloads) or leave less room than the 44pt compact Downloads card when downloads exist.
    let needs_upper_scroll = if has_visible_downloads {
        direct_dl_budget + 0.5 < crate::downloads::COMPACT_SUMMARY_H
    } else {
        direct_min_no_dl > h + 0.5
    };

    if needs_upper_scroll {
        // Reserve a comfortable scrollable viewport for upper chrome (`UPPER_MIN_SCROLL_H`) and
        // cap downloads to the compact summary card so it never steals rows while upper is scrolled.
        const UPPER_MIN_SCROLL_H: f32 = 80.0;
        let scroll_budget = (h - outer - (UPPER_MIN_SCROLL_H + gap) - gap)
            .max(0.0)
            .min(crate::downloads::COMPACT_SUMMARY_H);
        (true, scroll_budget)
    } else {
        (false, direct_dl_budget)
    }
}

// ---- Space title: name, rename & create-space editor --------------------------------------------

fn space_title(s: &State, l: &Look) -> El {
    if let Some(edit) = &s.creating_space {
        let next_hue = s.b.spaces.iter().filter(|sp| !sp.private).count();
        let next_color = crate::look::color(s.theme.space_color(next_hue));
        let dot_ring = if l.dark { next_color.alpha(0.0) } else { crate::look::mix_oklab(next_color, l.ink, 0.34) };
        let dot = el().size(8.0, 8.0).radius(4.0).fill(next_color).border(1.0, dot_ring).shrink_by(0.0);
        let empty = edit.text.trim().is_empty();
        let border = if empty && s.creating_space_empty_tried {
            l.danger_tone().ink
        } else if l.dark {
            l.accent.alpha(0.65)
        } else {
            crate::look::color("#81858A")
        };
        let field = text_input(edit, l.font(12.5, 600.0))
            .key("space-create-input")
            .single_line()
            .max_len(lointain_core::model::MAX_SPACE_NAME)
            .label("New space name")
            .placeholder("New space", l.muted)
            .color(l.ink)
            .caret(l.accent, l.accent.alpha(0.28))
            .grow(1.0)
            .min_w(0.0)
            .h(24.0)
            .align_y(rune::Align::Center)
            .autofocus()
            .on_edit(|s: &mut State| match &mut s.creating_space {
                Some(ed) => ed,
                None => &mut s.creating_space_dead,
            })
            .on_input_change(|s: &mut State, tx| {
                s.creating_space_empty_tried = false;
                tx.instant();
            })
            .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                if s.creating_space.as_ref().is_some_and(|ed| ed.preedit().is_some()) {
                    return false;
                }
                match ev.key {
                    Key::Enter => {
                        s.commit_new_space(tx);
                        true
                    }
                    Key::Escape => {
                        s.cancel_new_space(tx);
                        true
                    }
                    _ => false,
                }
            });
        let confirm_bg = if l.dark { l.wash(0.10) } else { l.ink.alpha(0.065) };
        let mut save = row()
            .key("space-create-save")
            .role("button")
            .label("Create space")
            .size(21.0, 21.0)
            .center()
            .radius(5.0)
            .fill(confirm_bg)
            .shrink_by(0.0)
            .child(icon(&icons::CHECK, 12.0).color(l.ink));
        if empty {
            save = save.disabled(true).opacity(0.35);
        } else {
            save = save
                .focusable(true)
                .press_on_return()
                .hover_fill(if l.dark { l.wash(0.16) } else { sidebar_hover(l) })
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    s.commit_new_space(tx);
                });
        }
        let mut bar = row()
            .w_full()
            .h(28.0)
            .pl(6.0)
            .pr(3.0)
            .gap(6.0)
            .center_y()
            .radius(s.theme.radius.control)
            .fill(l.surface)
            .border(1.0, border)
            .on_background_press(|_: &mut State| {})
            .child(dot)
            .child(field)
            .child(save);
        if !l.dark {
            bar = bar.shadow(1.0, 4.0, Color::BLACK.alpha(0.06));
        }
        return bar;
    }
    if s.b.in_private() {
        return crate::private::title(s, l);
    }
    let sp = s.b.current();
    let dot_ring = if l.dark { l.space.alpha(0.0) } else { crate::look::mix_oklab(l.space, l.ink, 0.34) };
    let dot = el().size(8.0, 8.0).radius(4.0).fill(l.space).border(1.0, dot_ring).shrink_by(0.0);
    if let Some((ren_id, edit)) = &s.renaming
        && *ren_id == sp.id
    {
        let empty = edit.text.trim().is_empty();
        let border = if empty {
            l.danger_tone().ink
        } else if l.dark {
            l.accent.alpha(0.65)
        } else {
            crate::look::color("#81858A")
        };
        let field = text_input(edit, l.font(12.5, 600.0))
            .key("space-rename-input")
            .single_line()
            .max_len(lointain_core::model::MAX_SPACE_NAME)
            .label("Space name")
            .placeholder("Space name", l.muted)
            .color(l.ink)
            .caret(l.accent, l.accent.alpha(0.28))
            .grow(1.0)
            .min_w(0.0)
            .h(24.0)
            .align_y(rune::Align::Center)
            .autofocus()
            .on_edit(|s: &mut State| match &mut s.renaming {
                Some((_, ed)) => ed,
                None => &mut s.renaming_dead,
            })
            .on_input_change(|_s: &mut State, tx| tx.instant())
            .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                if s.renaming.as_ref().is_some_and(|(_, ed)| ed.preedit().is_some()) {
                    return false;
                }
                match ev.key {
                    Key::Enter => {
                        s.commit_space_rename(tx);
                        true
                    }
                    Key::Escape => {
                        s.cancel_space_rename(tx);
                        true
                    }
                    _ => false,
                }
            });
        let confirm_bg = if l.dark { l.wash(0.10) } else { l.ink.alpha(0.065) };
        let mut save = row()
            .key("space-rename-save")
            .role("button")
            .label("Save Space name")
            .size(21.0, 21.0)
            .center()
            .radius(5.0)
            .fill(confirm_bg)
            .shrink_by(0.0)
            .child(icon(&icons::CHECK, 12.0).color(l.ink));
        if empty {
            save = save.disabled(true).opacity(0.35);
        } else {
            save = save
                .focusable(true)
                .press_on_return()
                .hover_fill(if l.dark { l.wash(0.16) } else { sidebar_hover(l) })
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    s.commit_space_rename(tx);
                });
        }
        let mut bar = row()
            .w_full()
            .h(28.0)
            .pl(6.0)
            .pr(3.0)
            .gap(6.0)
            .center_y()
            .radius(s.theme.radius.control)
            .fill(l.surface)
            .border(1.0, border)
            .on_background_press(|_: &mut State| {})
            .on_focus_within_change(|s: &mut State, inside: bool, tx: &mut Tx| {
                if inside {
                    s.renaming_focused = true;
                } else if s.renaming_focused {
                    s.renaming_focused = false;
                    s.commit_space_rename_from_blur(tx);
                }
            })
            .child(dot)
            .child(field)
            .child(save);
        if !l.dark {
            bar = bar.shadow(1.0, 4.0, Color::BLACK.alpha(0.06));
        }
        return bar;
    }
    let name_btn = row()
        .key("space-name")
        .role("button")
        .label(format!("Space {}", sp.name))
        .focusable(true)
        .grow(1.0)
        .min_w(0.0)
        .h(22.0)
        .px(3.0)
        .center_y()
        .radius(5.0)
        .hover_fill(if l.dark { l.wash(0.06) } else { l.ink.alpha(0.045) })
        .cursor(hand(s, Cursor::Text))
        .help(format!("{} · Double-click to rename", sp.name))
        .on_double_press(|s: &mut State, tx: &mut Tx| s.start_space_rename(s.b.active_space, tx))
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            let plain = !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt;
            if plain && matches!(ev.key, Key::Enter | Key::Function(2)) {
                s.start_space_rename(s.b.active_space, tx);
                return true;
            }
            if plain && matches!(&ev.key, Key::Text(t) if t == " ") {
                s.start_space_rename(s.b.active_space, tx);
                return true;
            }
            false
        })
        .child(text(sp.name.to_uppercase()).font(l.label()).color(l.ink.alpha(0.78)).truncate().shrink());
    let header = row()
        .w_full()
        .h(22.0)
        .pl(6.0)
        .pr(3.0)
        .gap(5.0)
        .center_y()
        .on_secondary_press_local(|s: &mut State, p, tx| s.open_space_header_menu(p, "space-name".into(), tx))
        .child(dot)
        .child(name_btn);
    let window = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
    if !window.overflowing || s.b.in_private() {
        return header;
    }
    header.child(
        row()
            .key("show-all-spaces")
            .role("button")
            .label("Show all Spaces")
            .help("Show all Spaces")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .h(22.0)
            .px(6.0)
            .gap(3.0)
            .center_y()
            .shrink_by(0.0)
            .radius(6.0)
            .fill(l.wash(0.045))
            .hover_fill(l.wash(0.09))
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.open_bar(BarMode::NewTab, tx);
                s.enter_command_scope(lointain_core::scope::CommandScope::Spaces);
                s.bar.from_space_header = true;
                tx.instant();
            })
            .child(text(s.b.normal_space_count().to_string()).font(l.font(11.5, 550.0)).color(l.ink))
            .child(icon(&icons::CHEVRON_DOWN, 12.0).color(l.ink)),
    )
}

// ---- Insert lines & the folder editor -----------------------------------------------------------

/// Subtle 2pt horizontal insertion indicator used inside kept links and folders during drag.
fn thin_insert_line(s: &State, l: &Look, key: impl Into<String>, indent: f32) -> El {
    let c = insert_line_color(s, l);
    el().key(key.into())
        .w_full()
        .pl(indent + 3.0)
        .pr(3.0)
        .py(1.0)
        .transition(Transition::none())
        .child(el().w_full().h(2.0).radius(1.0).fill(c))
}

/// Inline folder name editor (for creating a new folder or renaming an existing one).
fn folder_editor_row(s: &State, l: &Look) -> El {
    let Some(ed) = &s.folder_editor else { return el() };
    let err = ed.error.as_deref();
    let border = if err.is_some() {
        l.danger_tone().ink
    } else if s.b.in_private() {
        crate::private::mark(l).alpha(0.75)
    } else if l.dark {
        l.accent.alpha(0.6)
    } else {
        crate::look::color("#606777")
    };
    let field = text_input(&ed.input, l.body())
        .key("folder-editor-input")
        .single_line()
        .label("Folder name")
        .placeholder("Folder name", l.muted)
        .color(l.ink)
        .caret(l.accent, l.accent.alpha(0.28))
        .grow(1.0)
        .min_w(0.0)
        .h(28.0)
        .align_y(rune::Align::Center)
        .autofocus()
        .on_edit(|s: &mut State| &mut s.folder_editor.as_mut().expect("editor active").input)
        .on_input_change(|s: &mut State, tx| {
            if let Some(ed) = &mut s.folder_editor {
                if ed.input.text.chars().count() > lointain_core::model::MAX_FOLDER_NAME {
                    let trimmed: String = ed.input.text.chars().take(lointain_core::model::MAX_FOLDER_NAME).collect();
                    let len = trimmed.len();
                    ed.input = rune::TextEdit::new(&trimmed);
                    ed.input.set_selection(len, len);
                    ed.input.focused = true;
                }
                ed.error = None;
            }
            tx.instant();
        })
        .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
            Key::Enter => {
                s.commit_folder_editor(tx);
                true
            }
            Key::Escape => {
                s.cancel_folder_editor();
                tx.animated();
                true
            }
            _ => false,
        });
    let confirm_bg = if l.dark { l.wash(0.10) } else { l.ink.alpha(0.065) };
    let confirm = row()
        .key("folder-editor-save")
        .role("button")
        .label("Save folder")
        .size(23.0, 23.0)
        .center()
        .radius(6.0)
        .fill(confirm_bg)
        .hover_fill(if l.dark { l.wash(0.16) } else { sidebar_hover(l) })
        .cursor(Cursor::Pointer)
        .shrink_by(0.0)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.commit_folder_editor(tx);
        })
        .child(icon(&icons::CHECK, 13.0).color(l.ink));
    let bar = row()
        .key("folder-editor")
        .w_full()
        .h(s.theme.layout.row_height)
        .pl(10.0)
        .pr(5.0)
        .gap(8.0)
        .center_y()
        .radius(s.theme.radius.control)
        .fill(l.surface)
        .border(1.0, border)
        .child(icon(&icons::FOLDER, 15.0).color(if l.dark { l.muted } else { sidebar_icon(l) }).shrink_by(0.0))
        .child(field)
        .child(confirm);
    let mut wrap = col().w_full().py(drag::ROW_PAD_Y).child(bar);
    if let Some(msg) = err {
        wrap = wrap.child(
            text(msg.to_string())
                .key("folder-editor-error")
                .font(l.font(11.0, 500.0))
                .color(l.danger_tone().ink)
                .pl(10.0)
                .pt(3.0),
        );
    }
    wrap
}

// ---- Kept & regular sections, folder blocks & the spaces bar ------------------------------------

/// The Kept section between pinned tiles and the divider: loose kept links and kept folders.
fn kept_section(s: &State, l: &Look, active: Option<TabId>, win_h: f32, in_upper_scroll: bool, reduced_motion: bool) -> Option<El> {
    let sp = s.b.current();
    let creating_kept = s.folder_editor.as_ref().is_some_and(|ed| ed.folder.is_none() && ed.section == Section::Kept);
    let dragging_history = matches!(s.drag.map(|d| d.item), Some(DragItem::History(_)));
    if !sp.has_kept_content() && !creating_kept {
        if dragging_history {
            let over = matches!(s.drag.and_then(|d| d.over), Some(Spot::KeptGap(_)));
            let (fill, border) = pin_slot_style(s, l, over);
            let slot = row()
                .key("history-kept-drop")
                .role("region")
                .label("Keep in this Space")
                .w_full()
                .h(34.0)
                .px(10.0)
                .center()
                .radius(s.theme.radius.control)
                .fill(fill)
                .border(1.0, border)
                .border_dash(4.0, 3.0)
                .transition(Transition::none())
                .child(
                    text("Drop to keep in this Space")
                        .font(l.font(11.5, 500.0))
                        .color(if over { l.ink } else { l.muted }),
                );
            return Some(drag::item_target(
                s,
                slot,
                |_, it| matches!(it, DragItem::History(_)),
                |_, _, _| Some(Spot::KeptGap(0)),
            ));
        }
        return None;
    }
    let drag_over = s.drag.and_then(|d| d.over);
    let multi_drag = s.is_multi_tab_drag();
    let look_key = l.fingerprint();
    let mut children: Vec<El> = Vec::new();
    for (idx, &id) in sp.kept.iter().enumerate() {
        if !multi_drag && drag_over == Some(Spot::KeptGap(idx)) && s.dragging() != Some(id) {
            children.push(thin_insert_line(s, l, format!("kept-line-{idx}"), 0.0));
        }
        let mut r = kept_tab_row(s, l, look_key, id, active == Some(id), false, false);
        if multi_drag {
            if drag_over == Some(Spot::KeptGap(idx)) {
                r = r.child(crate::selection_drag::reorder_insert_guide(
                    insert_line_color(s, l),
                    format!("kept-multi-line-{idx}"),
                    0.0,
                    false,
                ));
            } else if idx + 1 == sp.kept.len() && drag_over == Some(Spot::KeptGap(sp.kept.len())) {
                r = r.child(crate::selection_drag::reorder_insert_guide(
                    insert_line_color(s, l),
                    "kept-multi-line-end",
                    0.0,
                    true,
                ));
            }
        }
        let r = drag::item_target(
            s,
            r,
            |s, it| match it {
                DragItem::Tabs { .. } => crate::selection_drag::can_drop_on_kept_gap(s, &s.drag_tabs),
                _ => true,
            },
            move |s, it, p| match it {
                DragItem::Tab(drag_id) => {
                    if drag_id == id {
                        return None;
                    }
                    let sp = s.b.current();
                    // Dragging one loose kept link onto the middle band of another pairs them into a new folder!
                    if sp.kept.contains(&drag_id) && (p.y - p.h * 0.5).abs() < 9.0 {
                        return Some(Spot::PairKept(id));
                    }
                    let gap = if p.y < p.h * 0.5 { idx } else { idx + 1 };
                    Some(Spot::KeptGap(gap))
                }
                DragItem::Tabs { .. } => {
                    let sp = s.b.current();
                    let gap = if p.y < p.h * 0.5 { idx } else { idx + 1 };
                    let any_in_split = s.drag_tabs.iter().any(|&t| sp.split_of(t).is_some());
                    crate::selection_drag::multi_place_index(&sp.kept, &s.drag_tabs, gap, any_in_split)
                        .map(|_| Spot::KeptGap(gap))
                }
                DragItem::Folder(_) => Some(Spot::FolderOrder { section: Section::Kept, gap: 0 }),
                DragItem::History(_) => {
                    let gap = if p.y < p.h * 0.5 { idx } else { idx + 1 };
                    Some(Spot::KeptGap(gap))
                }
            },
        );
        children.push(r);
    }
    if !multi_drag && drag_over == Some(Spot::KeptGap(sp.kept.len())) {
        children.push(thin_insert_line(s, l, "kept-line-end", 0.0));
    }

    let kept_folders: Vec<FolderId> = sp.folders_in(Section::Kept).map(|f| f.id).collect();
    for (f_idx, fid) in kept_folders.iter().copied().enumerate() {
        if drag_over == Some(Spot::FolderOrder { section: Section::Kept, gap: f_idx }) && s.dragging_folder() != Some(fid) {
            children.push(thin_insert_line(s, l, format!("kept-folder-line-{f_idx}"), 0.0));
        }
        children.push(folder_block(s, l, fid, f_idx, active, reduced_motion));
    }
    if drag_over == Some(Spot::FolderOrder { section: Section::Kept, gap: kept_folders.len() }) {
        children.push(thin_insert_line(s, l, "kept-folder-line-end", 0.0));
    }
    if creating_kept {
        children.push(folder_editor_row(s, l));
    }

    let has_reg_folders = sp.folders_in(Section::Regular).next().is_some();
    let base_min = s.theme.layout.row_height.min(34.0);
    let max_h = if in_upper_scroll {
        if has_reg_folders { 104.0 } else { 136.0 }
    } else {
        let cap = (win_h * 0.42).max(160.0);
        let smooth = if has_reg_folders {
            72.0 + (win_h - 480.0).max(0.0) * 0.75
        } else {
            104.0 + (win_h - 480.0).max(0.0) * 0.75
        };
        smooth.min(cap)
    };
    let mut zone = col()
        .key("kept-zone")
        .multiselectable(true)
        .w_full()
        .min_h(base_min)
        .max_h(max_h)
        .shrink_by(if in_upper_scroll { 0.0 } else { 1.0 })
        .scroll(rune::ScrollSpec::default())
        .on_secondary_press_local(|s: &mut State, p, tx| s.open_sidebar_menu(Some(Section::Kept), p, tx))
        .children(children);
    if s.hover_preview.is_active() {
        let scroll = s.hover_preview.scroll_offsets[1].clone();
        zone = zone.on_scroll_offset(move |pos| scroll.set(pos.offset[1]));
    }
    let kept_len = sp.kept.len();
    let folder_len = kept_folders.len();
    Some(drag::item_target(
        s,
        zone,
        |s, it| match it {
            DragItem::Tabs { .. } => crate::selection_drag::can_drop_on_kept_gap(s, &s.drag_tabs),
            _ => true,
        },
        move |s, it, _| match it {
            DragItem::Tab(_) | DragItem::History(_) => Some(Spot::KeptGap(kept_len)),
            DragItem::Tabs { .. } => {
                let sp = s.b.current();
                let any_in_split = s.drag_tabs.iter().any(|&t| sp.split_of(t).is_some());
                crate::selection_drag::multi_place_index(&sp.kept, &s.drag_tabs, kept_len, any_in_split)
                    .map(|_| Spot::KeptGap(kept_len))
            }
            DragItem::Folder(_) => Some(Spot::FolderOrder { section: Section::Kept, gap: folder_len }),
        },
    ))
}

/// Regular-section folders rendered between `New tab` and loose regular tabs.
fn regular_folders_section(s: &State, l: &Look, active: Option<TabId>, win_h: f32, in_upper_scroll: bool, reduced_motion: bool) -> Option<El> {
    let sp = s.b.current();
    let creating_reg = s.folder_editor.as_ref().is_some_and(|ed| ed.folder.is_none() && ed.section == Section::Regular);
    let reg_folders: Vec<FolderId> = sp.folders_in(Section::Regular).map(|f| f.id).collect();
    if reg_folders.is_empty() && !creating_reg {
        return None;
    }
    let drag_over = s.drag.and_then(|d| d.over);
    let mut children: Vec<El> = Vec::new();
    for (f_idx, fid) in reg_folders.iter().copied().enumerate() {
        if drag_over == Some(Spot::FolderOrder { section: Section::Regular, gap: f_idx }) && s.dragging_folder() != Some(fid) {
            children.push(thin_insert_line(s, l, format!("reg-folder-line-{f_idx}"), 0.0));
        }
        children.push(folder_block(s, l, fid, f_idx, active, reduced_motion));
    }
    if drag_over == Some(Spot::FolderOrder { section: Section::Regular, gap: reg_folders.len() }) {
        children.push(thin_insert_line(s, l, "reg-folder-line-end", 0.0));
    }
    if creating_reg {
        children.push(folder_editor_row(s, l));
    }
    let base_min = s.theme.layout.row_height.min(34.0);
    let max_h = if in_upper_scroll {
        72.0
    } else {
        let cap = (win_h * 0.28).max(120.0);
        (52.0 + (win_h - 480.0).max(0.0) * 0.50).min(cap)
    };
    let mut zone = col()
        .key("regular-folders")
        .multiselectable(true)
        .w_full()
        .min_h(base_min)
        .max_h(max_h)
        .shrink_by(if in_upper_scroll { 0.0 } else { 1.0 })
        .scroll(rune::ScrollSpec::default())
        .on_secondary_press_local(|s: &mut State, p, tx| s.open_sidebar_menu(Some(Section::Regular), p, tx))
        .children(children);
    if s.hover_preview.is_active() {
        let scroll = s.hover_preview.scroll_offsets[2].clone();
        zone = zone.on_scroll_offset(move |pos| scroll.set(pos.offset[1]));
    }
    Some(zone)
}

/// A single-level collapsible folder header + its indented children when expanded.
fn folder_block(s: &State, l: &Look, fid: FolderId, section_idx: usize, active: Option<TabId>, reduced_motion: bool) -> El {
    let sp = s.b.current();
    let Some(f) = sp.folder(fid) else { return el() };
    let renaming_this = s.folder_editor.as_ref().is_some_and(|ed| ed.folder == Some(fid));
    let section = f.section;
    let is_open = f.open;
    let member_count = f.tabs.len();
    let dragging = s.drag.is_some();
    let dragging_this = s.dragging_folder() == Some(fid);
    let hovered = s.hovered_folder == Some(fid) && !dragging;
    let focused = s.focused_folder == Some(fid) && !dragging;
    let chosen = s.tab_menu.as_ref().is_some_and(|m| m.targets_folder(fid));
    let drop_on_header = matches!(
        s.drag.and_then(|d| d.over),
        Some(Spot::FolderTab { folder, on_header: true, .. }) if folder == fid
    );

    let header = if renaming_this {
        folder_editor_row(s, l)
    } else {
        let chev_ic = if is_open { &icons::CHEVRON_DOWN } else { &icons::CHEVRON_RIGHT };
        let icon_c = if l.dark { l.muted } else { sidebar_icon(l) };
        // A colour of its own tints the folder glyph, pulled toward the ink so pastels still read.
        let folder_c = match &f.color {
            Some(_) => {
                let c = crate::look::color(f.color(sp, &s.theme));
                crate::look::mix_oklab(c, if l.dark { l.ink } else { sidebar_ink(l) }, if l.dark { 0.10 } else { 0.22 })
            }
            None => icon_c,
        };
        let label = match &f.owner {
            Some(o) if o.done => format!("{}, handed back by {}: keep it or let it go", f.name, o.agent),
            Some(o) => format!("{}, {} is working in it", f.name, o.agent),
            None => f.name.clone(),
        };
        let ink = if l.dark {
            if hovered || chosen { l.ink } else { l.ink.alpha(0.86) }
        } else if hovered || chosen {
            l.ink
        } else {
            sidebar_ink(l)
        };
        let chev_btn = row()
            .key(format!("folder-chev-{}", fid.0))
            .role("button")
            .label(if is_open { "Collapse folder" } else { "Expand folder" })
            .size(21.0, 23.0)
            .center()
            .radius(6.0)
            .hover_fill(if l.dark { l.wash(0.10) } else { sidebar_hover(l) })
            .cursor(hand(s, Cursor::Pointer))
            .shrink_by(0.0)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.toggle_folder(fid);
                if reduced_motion { tx.instant(); } else { tx.animated(); }
            })
            .child(icon(chev_ic, 13.0).color(icon_c));

        let mut row_el = row()
            .key(format!("folder-{}", fid.0))
            .role("button")
            .label(label)
            .expanded(is_open)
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
            .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut Tx| {
                if inside {
                    s.hovered_folder = Some(fid);
                } else if s.hovered_folder == Some(fid) {
                    s.hovered_folder = None;
                }
            })
            .on_focus_within_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
                if inside {
                    if s.focused_folder != Some(fid) {
                        s.focused_folder = Some(fid);
                        tx.instant();
                    }
                } else if s.focused_folder == Some(fid) {
                    s.focused_folder = None;
                    tx.instant();
                }
            })
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.toggle_folder(fid);
                if reduced_motion { tx.instant(); } else { tx.animated(); }
            })
            .on_double_press(move |s: &mut State, tx: &mut Tx| s.double_click_rename_folder(fid, tx))
            .on_secondary_press_local(move |s: &mut State, p, tx| s.open_folder_menu(fid, p, format!("folder-{}", fid.0), tx));

        if chosen {
            row_el = row_el.on_layout(move |s: &mut State, rect: [f32; 4]| {
                if let Some(m) = &mut s.tab_menu
                    && m.targets_folder(fid)
                    && m.anchor.iter().zip(rect).any(|(a, b)| (a - b).abs() > 0.5)
                {
                    m.anchor = rect;
                }
            });
        }

        if drop_on_header {
            row_el = row_el
                .fill(if l.dark { l.wash(0.10) } else { l.ink.alpha(0.06) })
                .border(1.0, insert_line_color(s, l));
            if s.is_multi_tab_drag() {
                row_el = row_el.border_dash(4.0, 3.0);
            }
        } else if chosen {
            row_el = row_el.fill(if l.dark { l.wash(0.08) } else { l.ink.alpha(0.055) });
        } else {
            row_el = row_el.hover_fill(if l.dark { l.wash(0.06) } else { sidebar_hover(l) });
        }

        row_el = row_el
            .child(chev_btn)
            .child(
                row()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(8.0)
                    .center_y()
                    .child(icon(&icons::FOLDER, 15.0).color(folder_c).shrink_by(0.0))
                    .child(text(f.name.clone()).font(l.font(l.size, 550.0)).color(ink).truncate().grow(1.0)),
            );
        // An agent's folder: while the run is on, a spark in the command tone (the same in every
        // space) and the agent's name; once handed back, the question is asked right on the row,
        // with Keep and Let go.
        if let Some(o) = &f.owner {
            let edge = if hovered || chosen || (focused && is_open) || !is_open { 0.0 } else { 6.0 };
            // Handed back: a quiet check and the agent's name; on hover or keyboard focus, the two
            // answers. The name stays readable and two waiting folders stay apart.
            let answering = (hovered || chosen || focused) && !dragging;
            if o.done && !answering {
                let mut mark = row()
                    .key(format!("folder-agent-{}", fid.0))
                    .label(format!("Handed back: {}", o.agent))
                    .gap(3.0)
                    .center_y()
                    .shrink_by(0.0)
                    .mr(if is_open { edge } else { 8.0 })
                    .child(icon(&icons::CHECK, 11.0).color(l.command_tone().ink).shrink_by(0.0));
                if is_open {
                    mark = mark.child(text(o.agent.clone()).font(l.font(11.0, 450.0)).color(l.muted).max_w(64.0).truncate());
                }
                row_el = row_el.child(mark);
            } else if o.done {
                let pill = |key: String, label: String, word: &'static str, keep: bool| {
                    row()
                        .key(key)
                        .role("button")
                        .focusable(true)
                        .press_on_return()
                        .label(label)
                        .h(20.0)
                        .px(7.0)
                        .center()
                        .radius(6.0)
                        .shrink_by(0.0)
                        .fill(l.ink.alpha(if keep { 0.075 } else { 0.04 }))
                        .hover_fill(l.ink.alpha(0.12))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            if keep {
                                s.convert_folder(fid, Section::Kept);
                            } else {
                                s.let_go_folder(fid);
                            }
                            tx.animated();
                        })
                        .child(text(word).font(l.font(11.0, if keep { 600.0 } else { 500.0 })).color(if keep { ink } else { l.muted }))
                };
                row_el = row_el.child(
                    row()
                        .key(format!("folder-answer-{}", fid.0))
                        .label(format!("Handed back: {}", o.agent))
                        .gap(4.0)
                        .center_y()
                        .shrink_by(0.0)
                        .mr(edge)
                        .child(pill(format!("folder-keep-{}", fid.0), format!("Keep “{}”", f.name), "Keep", true))
                        .child(pill(format!("folder-let-go-{}", fid.0), format!("Let go of “{}”", f.name), "Let go", false)),
                );
            } else {
                let mut mark = row()
                    .key(format!("folder-agent-{}", fid.0))
                    .label(format!("Agent working: {}", o.agent))
                    .gap(3.0)
                    .center_y()
                    .shrink_by(0.0)
                    .mr(if is_open { edge } else { 8.0 })
                    .child(icon(&icons::SPARK, 11.0).color(l.command_tone().ink).shrink_by(0.0));
                // Collapsed, the spark alone: the name would run into the tab count.
                if is_open {
                    mark = mark.child(text(o.agent.clone()).font(l.font(11.0, 450.0)).color(l.muted).max_w(64.0).truncate());
                }
                row_el = row_el.child(mark);
            }
        }

        // While a handed-back folder shows its two answers on hover, its menu is a right-click
        // away; from the keyboard, focus still brings the "…" button.
        let asks = f.owner.as_ref().is_some_and(|o| o.done) && (hovered || chosen) && !focused;
        if (hovered || chosen || (focused && is_open)) && !dragging && !asks {
            let more = row()
                .key(format!("folder-more-{}", fid.0))
                .role("button")
                .label("Folder options")
                .size(22.0, 23.0)
                .center()
                .radius(6.0)
                .focusable(true)
                .press_on_return()
                .hover_fill(if l.dark { l.wash(0.10) } else { sidebar_hover(l) })
                .cursor(Cursor::Pointer)
                .shrink_by(0.0)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| s.open_folder_menu_button(fid, format!("folder-{}", fid.0), tx))
                .child(icon(&icons::MORE_HORIZONTAL, 14.0).color(l.muted));
            row_el = row_el.child(more);
        } else if !is_open {
            row_el = row_el.child(
                text(member_count.to_string())
                    .key(format!("folder-count-{}", fid.0))
                    .font(l.font(11.5, 400.0).features("'tnum' 1"))
                    .color(l.muted)
                    .mr(6.0)
                    .shrink_by(0.0)
                    .transition(if reduced_motion { Transition::none() } else { Transition::opacity() }),
            );
        }

        if dragging_this {
            row_el = row_el.opacity(0.4);
        }

        let row_el = drag::folder_source(row_el, fid);
        let row_el = drag::item_target(
            s,
            row_el,
            move |s, it| match it {
                DragItem::History(_) => section == Section::Kept,
                DragItem::Tabs { .. } => crate::selection_drag::can_drop_on_folder(s, &s.drag_tabs, fid),
                _ => true,
            },
            move |s, it, p| match it {
                DragItem::Tab(_) => {
                    let len = s.b.current().folder(fid).map(|f| f.tabs.len()).unwrap_or(0);
                    Some(Spot::FolderTab { folder: fid, gap: len, on_header: true })
                }
                DragItem::Tabs { .. } => {
                    if !crate::selection_drag::can_drop_on_folder(s, &s.drag_tabs, fid) {
                        return None;
                    }
                    let len = s.b.current().folder(fid).map(|f| f.tabs.len()).unwrap_or(0);
                    Some(Spot::FolderTab { folder: fid, gap: len, on_header: true })
                }
                DragItem::History(_) if section == Section::Kept => {
                    let len = s.b.current().folder(fid).map(|f| f.tabs.len()).unwrap_or(0);
                    Some(Spot::FolderTab { folder: fid, gap: len, on_header: true })
                }
                DragItem::History(_) => None,
                DragItem::Folder(other) => {
                    if other == fid {
                        return None;
                    }
                    let gap = if p.y < p.h * 0.5 { section_idx } else { section_idx + 1 };
                    Some(Spot::FolderOrder { section, gap })
                }
            },
        );
        el().w_full().py(drag::ROW_PAD_Y).child(row_el)
    };

    let mut block = col().key(format!("folder-block-{}", fid.0)).w_full().child(header);
    if is_open {
        let drag_over = s.drag.and_then(|d| d.over);
        let mut child_els: Vec<El> = Vec::new();
        if f.tabs.is_empty() {
            let empty_over = matches!(drag_over, Some(Spot::FolderTab { folder, .. }) if folder == fid);
            let empty_body_over = matches!(drag_over, Some(Spot::FolderTab { folder, on_header: false, .. }) if folder == fid);
            let hint_color = if empty_over {
                if l.dark { l.ink.alpha(0.86) } else { sidebar_ink(l) }
            } else if l.dark {
                l.muted.alpha(0.75)
            } else {
                sidebar_icon(l).alpha(0.78)
            };
            let mut empty = row()
                .key(format!("folder-empty-{}", fid.0))
                .w_full()
                .h(28.0)
                .pl(32.0)
                .center_y()
                .radius(6.0)
                .child(text("Drag tabs here").font(l.font(11.5, 440.0)).color(hint_color));
            if empty_body_over {
                empty = empty
                    .fill(if l.dark { l.wash(0.10) } else { l.ink.alpha(0.06) })
                    .border(1.0, insert_line_color(s, l));
                if s.is_multi_tab_drag() {
                    empty = empty.border_dash(4.0, 3.0);
                }
            } else if empty_over {
                empty = empty.fill(if l.dark { l.wash(0.06) } else { l.ink.alpha(0.035) });
            }
            child_els.push(empty);
        } else {
            let look_key = l.fingerprint();
            let multi_drag = s.is_multi_tab_drag();
            for (c_idx, &tid) in f.tabs.iter().enumerate() {
                if !multi_drag
                    && matches!(drag_over, Some(Spot::FolderTab { folder, gap, on_header: false }) if folder == fid && gap == c_idx)
                    && s.dragging() != Some(tid)
                {
                    child_els.push(thin_insert_line(s, l, format!("fline-{}-{c_idx}", fid.0), 16.0));
                }
                let mut r = kept_tab_row(s, l, look_key, tid, active == Some(tid), false, true);
                if multi_drag {
                    if matches!(drag_over, Some(Spot::FolderTab { folder, gap, on_header: false }) if folder == fid && gap == c_idx) {
                        r = r.child(crate::selection_drag::reorder_insert_guide(
                            insert_line_color(s, l),
                            format!("fmulti-{}-{c_idx}", fid.0),
                            16.0,
                            false,
                        ));
                    } else if c_idx + 1 == f.tabs.len()
                        && matches!(drag_over, Some(Spot::FolderTab { folder, gap, on_header: false }) if folder == fid && gap == f.tabs.len())
                    {
                        r = r.child(crate::selection_drag::reorder_insert_guide(
                            insert_line_color(s, l),
                            format!("fmulti-{}-end", fid.0),
                            16.0,
                            true,
                        ));
                    }
                }
                let r = drag::item_target(
                    s,
                    r,
                    move |s, it| match it {
                        DragItem::History(_) => section == Section::Kept,
                        DragItem::Tabs { .. } => crate::selection_drag::can_drop_on_folder(s, &s.drag_tabs, fid),
                        _ => true,
                    },
                    move |s, it, p| match it {
                        DragItem::Tab(drag_id) => {
                            if drag_id == tid {
                                return None;
                            }
                            let gap = if p.y < p.h * 0.5 { c_idx } else { c_idx + 1 };
                            Some(Spot::FolderTab { folder: fid, gap, on_header: false })
                        }
                        DragItem::Tabs { .. } => {
                            if !crate::selection_drag::can_drop_on_folder(s, &s.drag_tabs, fid) {
                                return None;
                            }
                            let sp = s.b.current();
                            let f = sp.folder(fid)?;
                            let gap = if p.y < p.h * 0.5 { c_idx } else { c_idx + 1 };
                            let any_in_split = s.drag_tabs.iter().any(|&t| sp.split_of(t).is_some());
                            crate::selection_drag::multi_place_index(&f.tabs, &s.drag_tabs, gap, any_in_split)
                                .map(|_| Spot::FolderTab { folder: fid, gap, on_header: false })
                        }
                        DragItem::History(_) if section == Section::Kept => {
                            let gap = if p.y < p.h * 0.5 { c_idx } else { c_idx + 1 };
                            Some(Spot::FolderTab { folder: fid, gap, on_header: false })
                        }
                        DragItem::Folder(other) if other != fid => {
                            let gap = if p.y < p.h * 0.5 { section_idx } else { section_idx + 1 };
                            Some(Spot::FolderOrder { section, gap })
                        }
                        _ => None,
                    },
                );
                child_els.push(r);
            }
            if !multi_drag
                && matches!(drag_over, Some(Spot::FolderTab { folder, gap, on_header: false }) if folder == fid && gap == f.tabs.len())
            {
                child_els.push(thin_insert_line(s, l, format!("fline-{}-end", fid.0), 16.0));
            }
        }
        let len = f.tabs.len();
        let mut children_box = col()
            .key(format!("folder-children-{}", fid.0))
            .w_full()
            .transition(if reduced_motion || dragging {
                Transition::none()
            } else {
                Transition::offset(0.0, -4.0).combined(Transition::opacity())
            })
            .children(child_els);
        if !f.tabs.is_empty() {
            // A folder with a colour of its own carries it down its guide line too.
            let guide_color = match &f.color {
                Some(_) => crate::look::color(f.color(sp, &s.theme)).alpha(if l.dark { 0.55 } else { 0.85 }),
                None if l.dark => Color::WHITE.alpha(0.12),
                None => l.line,
            };
            children_box = children_box.child(
                el().key(format!("folder-guide-{}", fid.0))
                    .inert()
                    .pin(Some(13.0), Some(3.0), None, Some(3.0))
                    .w(1.0)
                    .fill(guide_color),
            );
        }
        let children_box = drag::item_target(
            s,
            children_box,
            move |s, it| match it {
                DragItem::History(_) => section == Section::Kept,
                DragItem::Tabs { .. } => crate::selection_drag::can_drop_on_folder(s, &s.drag_tabs, fid),
                _ => true,
            },
            move |s, it, _| match it {
                DragItem::Tab(_) => Some(Spot::FolderTab { folder: fid, gap: len, on_header: false }),
                DragItem::Tabs { .. } => {
                    if !crate::selection_drag::can_drop_on_folder(s, &s.drag_tabs, fid) {
                        return None;
                    }
                    let sp = s.b.current();
                    let f = sp.folder(fid)?;
                    let any_in_split = s.drag_tabs.iter().any(|&t| sp.split_of(t).is_some());
                    crate::selection_drag::multi_place_index(&f.tabs, &s.drag_tabs, len, any_in_split)
                        .map(|_| Spot::FolderTab { folder: fid, gap: len, on_header: false })
                }
                DragItem::History(_) if section == Section::Kept => Some(Spot::FolderTab { folder: fid, gap: len, on_header: false }),
                DragItem::Folder(other) if other != fid => Some(Spot::FolderOrder { section, gap: section_idx + 1 }),
                _ => None,
            },
        );
        block = block.child(children_box);
    }
    block
}

fn spaces_bar(s: &State, l: &Look, reduced_motion: bool, dock_above: bool) -> El {
    crate::spaces_footer::view(s, l, reduced_motion, dock_above)
}
