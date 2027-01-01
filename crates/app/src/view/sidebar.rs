use crate::look::Text;
use lointain_core::url;
use lointain_core::{FolderId, Section, TabId};
use lointain_ui::button::IconButton;
use lointain_ui::horizontal_list::Move;
use lointain_ui::labels::Dot;
use lointain_ui::folder_row::FolderRow;
use lointain_ui::sidebar::{self as ui_sidebar, Sidebar};
use lointain_ui::tab_row;
use rune::{Cursor, El, Key, KeyEvent, Transition, Tx, col, el, icon, row, text, text_input};

use crate::drag::{self, DragItem, Spot};
use crate::icons;
use crate::look::Look;
use crate::state::{BarMode, State};

use super::agent_row;
use super::row_motion;
use super::pins::{insert_line_color, landing, pin_slot_style, pin_zone, pins, space_dot_near_item};
use super::rows::{kept_tab_row, row_slot, split_row};
use super::{address_cow, folder_holds, folder_peek, hand, icon_button, nav_sidebar_button, sidebar_on_right};

// ---- Sidebar column -----------------------------------------------------------------------------

pub(super) fn sidebar(s: &State, l: &Look, win_h: f32, reduced_motion: bool) -> El {
    sidebar_content(s, l, win_h, reduced_motion, false)
}

pub(crate) fn sidebar_content(s: &State, l: &Look, win_h: f32, reduced_motion: bool, peeking: bool) -> El {
    let active = s.b.current().active;
    row_motion::look(s, reduced_motion);
    let nav = active.and_then(|t| s.nav.get(&t)).copied().unwrap_or_default();
    let loading = s.b.active_tab().is_some_and(|t| t.loading);

    // The top row, built again only when something it draws changed (`rune::memo`). The memo keys
    // it, and a keyed box is an accessibility group: `role("none")` keeps it out of the tree, so
    // its buttons stay the sidebar's own, as before the memo.
    let look_key = l.fingerprint();
    crate::tab_numbers::draw(s);
    let on_right = sidebar_on_right(s);
    let back_exp = s.nav_history.is_expanded_for(active, crate::nav_history::NavDirection::Back);
    let fwd_exp = s.nav_history.is_expanded_for(active, crate::nav_history::NavDirection::Forward);
    let top = rune::memo(
        "sidebar-top",
        (look_key, on_right, active.is_some(), nav.back, nav.forward, loading, back_exp, fwd_exp, peeking),
        || {
            ui_sidebar::toolbar(!on_right)
                .window_drag()
                .role("none")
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
        let warn_icon_color = l.warn_ink;
        let leading = if has_site_trigger {
            let btn_label = if secure { "Site information" } else { "Site information — Not secure" };
            let glyph = if secure {
                ui_sidebar::address_icon(l, &icons::LOCK).label("Secure connection")
            } else {
                icon(&icons::ALERT_TRIANGLE, 14.0).color(warn_icon_color).label("Connection is not secure")
            };
            ui_sidebar::site_button(l, glyph, site_open)
                .key("site-info-button")
                .role("button")
                .label(btn_label)
                .expanded(site_open)
                .controls("site-info")
                .focusable(true)
                .press_on_return()
                .cursor(hand(s, Cursor::Pointer))
                .on_press(|s: &mut State, tx: &mut rune::Tx| s.toggle_site_info(tx))
        } else if let Some((ext_id, ext_name)) = active_ext {
            crate::extensions::glyph(s, l, ext_id, ext_name, 16.0)
        } else {
            if is_doc { ui_sidebar::address_icon(l, &icons::DOCUMENT).label("Document") } else { ui_sidebar::address_icon(l, &icons::SEARCH) }
        };
        let zoom_badge = crate::zoom::badge(s, l);
        let has_trailing = zoom_badge.is_some();
        let mut addr_text = ui_sidebar::address_words(l, addr.as_ref(), active.is_some()).key(crate::copy_hint::DOMAIN_TEXT_KEY);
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
        if let Some(inline_hint) = crate::copy_hint::inline_el(s, l, &addr, has_site_trigger, unsafe_page, has_trailing) {
            domain_hit = domain_hit.child(inline_hint);
        }
        if s.copy_hint.is_visible() {
            domain_hit = domain_hit.described_by(crate::copy_hint::TOOLTIP_KEY);
        }
        let mut address = ui_sidebar::address(l, has_site_trigger, has_trailing)
            .key("address")
            .role("group")
            .label("Address")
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
                    .h(l.tall(22.0))
                    .px(5.0)
                    .center_y()
                    .radius(5.0)
                    .hover_fill(l.accent)
                    .cursor(hand(s, Cursor::Pointer))
                    .shrink_by(0.0)
                    .on_press(|s: &mut State, tx: &mut rune::Tx| s.toggle_site_info(tx))
                    .child(text("Not secure").font(l.font(Text::Note, 650.0)).color(warn_icon_color)),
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
    let has_reg_folders = sp.own_folders().next().is_some()
        || s.folder_editor.as_ref().is_some_and(|ed| ed.folder.is_none() && ed.section == Section::Regular);
    let in_private = s.b.in_private();
    let has_visible_downloads = s.config().downloads.sidebar
        && s.downloads.iter().any(|i| crate::downloads::is_visible(i, in_private));
    let (pins_scroll, downloads_budget) = sidebar_layout_plan(
        s,
        win_h,
        peeking,
        has_ext_dock,
        has_kept,
        has_reg_folders,
        tray_el.is_some(),
        has_visible_downloads,
    );

    let new_tab_hint = s.keymap().hint("bar.open");
    let build_new_tab = || {
        // In the row's own place, so the list stays where it is as the drag begins.
        if new_tab_keeps(s) {
            return el().key("new-tab-zone").w_full().my(-10.0).py(10.0).child(keep_slot(s, l, s.theme.layout.row_height).key("new-tab"));
        }
        let new_tab = ui_sidebar::new_tab(l, &new_tab_hint)
            .key("new-tab")
            .role("button")
            .label("New tab")
            .cursor(hand(s, Cursor::Pointer))
            .on_press(|s: &mut State, tx: &mut rune::Tx| s.open_bar(BarMode::NewTab, tx))
            .on_secondary_press_local(|s: &mut State, p, tx| s.open_sidebar_menu(Section::Regular, p, tx));
        el().key("new-tab-zone").w_full().my(-10.0).py(10.0).child(new_tab)
    };
    // Dropped on the New tab row, a tab goes to the top of today's list, or is kept while the Space
    // keeps nothing (dropped on the first row's upper half, it goes to the top); a dragged folder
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
                DragItem::Tab(_) if new_tab_keeps(s) => Some(Spot::KeptGap(0)),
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

    let kept_el = kept_section(s, l, active, reduced_motion);
    let reg_folders_el = regular_folders_section(s, l, active, reduced_motion);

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
    // The loose tabs and the empty space under them, down to the bottom of the scroll: a drop or a
    // secondary click there is the list's. It scrolls with the rest, so a point in it is a point
    // among its rows (`drag::list_gap_for_drag`), whatever the scroll. `grow` alone would give it
    // only the room left over, so its rows' height is its least.
    let rows_h = drag::list_h(s.theme.layout.row_height, row_els.len());
    let tab_list = col()
        .key("tab-list")
        .multiselectable(true)
        .w_full()
        .grow(1.0)
        .min_h(rows_h)
        .on_secondary_press_local(|s: &mut State, p, tx| s.open_sidebar_menu(Section::Regular, p, tx))
        .child({
            let motion = s.row_motion.borrow();
            motion.leaving(col().w_full().frame_motion(motion.part())).children(row_els)
        });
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
                drag::list_gap_for_drag(sp, &rows, t, s.theme.layout.row_height, p.y, landing(s, false))
                    .map(|gap| Spot::Gap { pinned: false, gap })
            }
            DragItem::Tabs { .. } => {
                let sp = s.b.current();
                let rows = drag::rendered_tab_rows(sp);
                crate::selection_drag::multi_list_gap_at(sp, &rows, &s.drag_tabs, s.theme.layout.row_height, p.y)
                    .map(|gap| Spot::Gap { pinned: false, gap })
            }
            DragItem::Folder(_) => {
                let count = s.b.current().own_folders().count();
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
    // The toolbar and the address take no drop: letting go there puts the item back.
    let mut c = Sidebar::new(l).floating(peeking).toolbar(drag::nowhere(s, top)).address(drag::nowhere(s, address));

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
            rune::Color::TRANSPARENT
        } else if divider_over_kept {
            insert_line_color(s, l)
        } else {
            l.border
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
            DragItem::Tab(_) if new_tab_keeps(s) => Some(Spot::KeptGap(0)),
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
    let mut pane = ui_sidebar::space_pane().key("space-pane");
    if s.row_motion.borrow().whole() {
        pane = pane.instant_entrances();
    }
    pane = pane.child(header.instant_entrances().child_exit(Transition::none()));
    // Everything under the Space's name and pins is one list with one scroll: kept rows, New tab,
    // the folders and the loose tabs. No part has a height or a scroll of its own, so a short
    // window shows less of the list, never a folder cut down to a sliver. Its edges fade while
    // rows hide under them.
    let mut list = s.row_motion.borrow().leaving(ui_sidebar::list())
        .key("sidebar-scroll")
        .motion(row_motion::ROW)
        .on_layout_tx(|s: &mut State, r: [f32; 4], tx: &mut Tx| {
            // Less room (Downloads opened, a shorter window) may hide the tab you are on: the
            // next poll reveals it again. The view itself reads none of this.
            let r = crate::sidebar_peek::to_main_rect(s, r);
            if s.sidebar_scroll_rect.is_none_or(|was| r[3] < was[3] - 0.5) {
                s.revealed = None;
                tx.wake_after(std::time::Duration::ZERO);
            }
            s.sidebar_scroll_rect = Some(r);
            tx.live_only();
        });
    if s.hover_preview.is_active() {
        let scroll = s.hover_preview.scroll_offset.clone();
        list = list.on_scroll_offset(move |pos| scroll.set(pos.offset[1]));
    }
    // Always a child, empty for a space with no pins, so switching spaces keeps every row after
    // it in its place (a child coming and going made the old rows ghost over the new ones).
    let pins = pins.unwrap_or_else(el);
    if pins_scroll {
        list = list.child(pins);
    } else {
        pane = pane.child(pins);
    }
    if let Some(kept) = kept_el {
        if !sp.pinned.is_empty() {
            list = list.child(ui_sidebar::rule(l).key("pins-divider").shrink_by(0.0));
        }
        list = list.child(kept);
    }
    let part = s.row_motion.borrow().part();
    list = list.child(divider.frame_motion(part)).child(new_tab.frame_motion(part));
    if let Some(rf) = reg_folders_el {
        list = list.child(rf.frame_motion(part));
    }
    list = list.child(rest.frame_motion(part));
    if let Some(agents) = agent_folders_section(s, l, active, reduced_motion) {
        list = list.child(agents.frame_motion(part));
    }
    pane = pane.child(list);
    c = c.space(crate::space_swipe::pane(s, l, pane));
    c = c.under(crate::downloads::view(s, l, win_h, downloads_budget, reduced_motion).map(|d| {
        // It comes up from behind what is under it, and goes back there.
        drag::nowhere(s, d).transition(if reduced_motion { Transition::none() } else { crate::motion::up_from_behind() })
    }));
    c = c.under(tray_el.map(|tray| drag::nowhere(s, tray)));
    // The extension dock sits directly above the Spaces footer (profile-wide across spaces).
    c = c.under(ext_dock.map(|dock| drag::nowhere(s, dock)));
    // The row of horizontal space dots keeps its exact resting geometry during drag; a generous
    // wrapper resolves the small gaps and vertical margins around eligible target dots without
    // shifting layout, while non-eligible areas return None so drops there go nowhere.
    // While the sidebar has the keys, its foot lists them.
    let spaces_el = if s.sidebar_keys.is_on() { crate::sidebar_keys::legend(s, l) } else { spaces_bar(s, l, reduced_motion, has_ext_dock) };
    // In the same box with or without a drag, so that it stays where it is as one starts.
    let dots = drag::item_target(
        s,
        el().key("spaces-zone").w_full().mt(-2.0).pt(2.0).mb(-6.0).pb(6.0).child(spaces_el),
        |_, _| true,
        |s, it, p| space_dot_near_item(s, it, p.window_x, p.window_y).map(Spot::Space),
    );
    // While the dots don't all fit, a swipe anywhere on the foot slides them, down to the window's
    // edge: a hair above or below them it would change the Space instead. With the extension dock
    // above, up to the dock, and what the dots have no use for is the dock's.
    let foot_top = sidebar_plan_height(s, win_h) - if peeking { 6.0 } else { 10.0 } - crate::spaces_footer::FOOTER_HEIGHT - if has_ext_dock { 10.0 } else { 4.0 };
    let mut c = c
        .foot(dots)
        .over(crate::site_info::panel(s, l, win_h, peeking).map(|p| drag::nowhere(s, p)))
        .over(crate::zoom::panel(s, l, peeking).map(|p| drag::nowhere(s, p)))
        .over(crate::copy_hint::panel(s, l, &addr, has_site_trigger, unsafe_page, has_trailing, peeking))
        .over(crate::spaces_footer::reorder_tooltip(s, l))
        .view()
        .key("sidebar")
        .on_wheel(move |s: &mut State, ev: rune::WheelEvent, tx: &mut Tx| {
            let on_foot = ev.y >= foot_top && !s.sidebar_keys.is_on();
            on_foot && crate::spaces_footer::on_move(s, Move::Wheel(ev), reduced_motion, tx)
                || on_foot && has_ext_dock && ev.y < foot_top + 10.0 && crate::extensions::on_dock_move(s, Move::Wheel(ev), reduced_motion, tx)
                || crate::space_swipe::on_wheel(s, ev, reduced_motion, tx)
        });
    if s.sidebar_keys.is_on() {
        c = c.on_key(crate::sidebar_keys::on_key);
    }
    let c = if s.drag.is_some() || s.spaces_footer.is_reordering() {
        c.cursor(Cursor::Grabbing)
    } else {
        c
    };
    drag::fallback(s, c)
}

// ---- Height planning: rows, chrome & dock fit ---------------------------------------------------

/// Where a panel that hangs from the address starts, `6pt` under it: below the toolbar, which a
/// peeking sidebar does not have.
pub(crate) fn under_address(l: &Look, peeking: bool) -> f32 {
    (if peeking { 8.0 } else { 38.0 + 10.0 }) + l.tall(36.0) + 6.0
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
    let foot = if s.sidebar_keys.is_on() { crate::sidebar_keys::legend_height(&s.theme) } else { crate::spaces_footer::FOOTER_HEIGHT };
    let mut outer = pt + pb + foot;
    if has_tray {
        outer += s.theme.tall(36.0) + gap;
    }
    if !peeking {
        outer += 38.0 + gap; // top toolbar
    }
    outer += s.theme.tall(36.0) + gap; // address bar
    let tab_min = if s.b.current().tabs.is_empty() { 0.0 } else { s.theme.tall(38.0) };
    outer + tab_min + gap
}

/// Whether the extension dock fits beside the chrome that comes first (and the upper
/// workspace's gap). Only a window shorter than the 480pt minimum (under about 310pt) leaves it
/// out, which the impossible-budget case of `ui_flows/downloads_panel.rs` reaches; the command bar's
/// Extensions scope still reaches every extension then.
fn ext_dock_fits(s: &State, win_h: f32, peeking: bool, has_tray: bool) -> bool {
    let gap = 10.0_f32;
    sidebar_chrome_min(s, peeking, has_tray) + gap + crate::extensions::dock_height(&s.theme) + gap <= sidebar_plan_height(s, win_h) + 0.5
}

/// Plans the vertical sidebar layout for `win_h`: returns `(pins_scroll, downloads_budget)`.
///
/// Guarantees that the Spaces footer (with its full bottom inset), selection tray (when shown),
/// a usable list, and—whenever downloads are visible—at least the 44pt compact Downloads card
/// stay inside the window in both docked and peeking sidebars. The pins keep their place over the
/// list while there is room for it; when they would crowd out the list or the compact card,
/// `pins_scroll` puts them at the top of the list's own scroll and caps downloads to the summary.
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
    let row_min = s.theme.layout.row_height.min(s.theme.tall(34.0));

    // 1. Fixed outer chrome (see `sidebar_chrome_min`), plus the extension dock when it shows.
    let mut outer = sidebar_chrome_min(s, peeking, has_tray);
    if has_ext_dock {
        outer += crate::extensions::dock_height(&s.theme) + gap;
    }

    // 2. The least the Space's own part asks for with its pins in place: a row of each section of
    //    the list in view.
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
    upper_min += s.theme.tall(header_h) + gap;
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

    // The pins scroll whenever that would overflow the window (even with no downloads) or leave
    // less room than the 44pt compact Downloads card when downloads exist.
    let crowded = if has_visible_downloads {
        direct_dl_budget + 0.5 < s.theme.tall(crate::downloads::COMPACT_SUMMARY_H)
    } else {
        direct_min_no_dl > h + 0.5
    };

    if crowded {
        // Reserve a comfortable viewport for the list (this, over the minimum tab row already in
        // `outer`) and cap downloads to the compact summary card so it never steals rows from it.
        const LIST_MIN_H: f32 = 80.0;
        let scroll_budget = (h - outer - (s.theme.tall(LIST_MIN_H) + gap) - gap)
            .max(0.0)
            .min(s.theme.tall(crate::downloads::COMPACT_SUMMARY_H));
        (true, scroll_budget)
    } else {
        (false, direct_dl_budget)
    }
}

// ---- Space title: name, rename & create-space editor --------------------------------------------

/// The menu of the Space on screen is open.
pub(crate) fn space_menu_open(s: &State) -> bool {
    s.tab_menu.as_ref().is_some_and(|m| m.target == crate::tab_menu::MenuTarget::Space(s.b.active_space))
}

fn space_title(s: &State, l: &Look) -> El {
    if let Some(edit) = &s.creating_space {
        let next_hue = s.b.spaces.iter().filter(|sp| !sp.private).count();
        let next_color = crate::look::color(s.theme.space_color(next_hue));
        let empty = edit.text.trim().is_empty();
        let field = text_input(edit, l.font(Text::Detail, 600.0))
            .key("space-create-input")
            .single_line()
            .max_len(lointain_core::model::MAX_SPACE_NAME)
            .label("New Space name")
            .placeholder("New Space", l.muted_foreground)
            .color(l.foreground)
            .caret(l.primary, l.caret_trail())
            .grow(1.0)
            .min_w(0.0)
            .h(l.tall(24.0))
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
        let save = IconButton::new(l, &icons::CHECK, "Create Space").small().secondary().disabled(empty).press(|s: &mut State, tx: &mut rune::Tx| {
            s.commit_new_space(tx);
        }).key("space-create-save");
        return ui_sidebar::name_box(l, empty && s.creating_space_empty_tried)
            .on_background_press(|_: &mut State| {})
            .child(Dot::new(l, next_color).view())
            .child(field)
            .child(save);
    }
    if s.b.in_private() {
        return crate::private::title(s, l);
    }
    let sp = s.b.current();
    if let Some((ren_id, edit)) = &s.renaming
        && *ren_id == sp.id
    {
        let empty = edit.text.trim().is_empty();
        let field = text_input(edit, l.font(Text::Detail, 600.0))
            .key("space-rename-input")
            .single_line()
            .max_len(lointain_core::model::MAX_SPACE_NAME)
            .label("Space name")
            .placeholder("Space name", l.muted_foreground)
            .color(l.foreground)
            .caret(l.primary, l.caret_trail())
            .grow(1.0)
            .min_w(0.0)
            .h(l.tall(24.0))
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
        let save = IconButton::new(l, &icons::CHECK, "Save Space name").small().secondary().disabled(empty).press(|s: &mut State, tx: &mut rune::Tx| {
            s.commit_space_rename(tx);
        }).key("space-rename-save");
        return ui_sidebar::name_box(l, empty)
            .on_background_press(|_: &mut State| {})
            .on_focus_within_change(|s: &mut State, inside: bool, tx: &mut Tx| {
                if inside {
                    s.renaming_focused = true;
                } else if s.renaming_focused {
                    s.renaming_focused = false;
                    s.commit_space_rename_from_blur(tx);
                }
            })
            .child(Dot::new(l, l.space).view())
            .child(field)
            .child(save);
    }
    let name_btn = ui_sidebar::space_name(l, &sp.name)
        .key("space-name")
        .role("button")
        .label(format!("Space {}", sp.name))
        .focusable(true)
        .cursor(hand(s, Cursor::Pointer))
        .help(format!("{} · Double-click to rename", sp.name))
        .expanded(space_menu_open(s))
        .on_layout(|s: &mut State, r: [f32; 4]| {
            if s.space_name_rect != Some(r) {
                s.space_name_rect = Some(r);
            }
        })
        .press_on_return()
        .on_press(|s: &mut State, tx: &mut Tx| s.press_space_name("space-name", s.space_name_rect, tx))
        .on_double_press(|s: &mut State, tx: &mut Tx| s.start_space_rename(s.b.active_space, tx))
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            let rename = ev.key == Key::Function(2) && !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt;
            if rename {
                s.start_space_rename(s.b.active_space, tx);
            }
            rename
        });
    let header = ui_sidebar::space_title(l, l.space)
        .on_secondary_press_local(|s: &mut State, p, tx| s.open_space_menu(s.b.active_space, p, "space-name".into(), tx))
        .child(name_btn);
    let window = s.spaces_footer.window(&s.b, s.theme.layout.sidebar_width);
    if !window.overflowing || s.b.in_private() {
        return header;
    }
    header.child(
        ui_sidebar::spaces_count(l, s.b.normal_space_count())
            .key("show-all-spaces")
            .role("button")
            .label("Show all Spaces")
            .help("Show all Spaces")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.open_bar(BarMode::NewTab, tx);
                s.enter_command_scope(lointain_core::scope::CommandScope::Spaces);
                s.bar.from_space_header = true;
                tx.instant();
            }),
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
    let field = text_input(&ed.input, l.body())
        .key("folder-editor-input")
        .single_line()
        .label("Folder name")
        .placeholder("Folder name", l.muted_foreground)
        .color(l.foreground)
        .caret(l.primary, l.caret_trail())
        .grow(1.0)
        .min_w(0.0)
        .h(l.tall(28.0))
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
                if s.folder_editor.as_ref().is_some_and(|ed| ed.input.preedit().is_some()) {
                    return false;
                }
                s.commit_folder_editor(tx);
                true
            }
            Key::Escape => {
                if s.folder_editor.as_ref().is_some_and(|ed| ed.input.preedit().is_some()) {
                    return false;
                }
                s.cancel_folder_editor();
                tx.animated();
                true
            }
            _ => false,
        });
    let confirm = IconButton::new(l, &icons::CHECK, "Save folder").small().secondary().press(|s: &mut State, tx: &mut rune::Tx| {
        s.commit_folder_editor(tx);
    }).key("folder-editor-save");
    let sp = s.b.current();
    let renamed = ed.folder.and_then(|fid| sp.folder(fid));
    let own = renamed.filter(|f| f.color.is_some()).map(|f| crate::look::color(f.color(sp, &s.theme)));
    let bar = FolderRow::new(l).colour(own).open(renamed.is_some_and(|f| f.open)).private(s.b.in_private()).naming(err.is_some())
        .key("folder-editor")
        .child(field)
        .child(confirm);
    let mut wrap = col().w_full().py(drag::ROW_PAD_Y).child(bar);
    if let Some(msg) = err {
        wrap = wrap.child(
            text(msg.to_string())
                .key("folder-editor-error")
                .font(l.font(Text::Note, 500.0))
                .color(l.danger_tone().ink)
                .pl(10.0)
                .pt(3.0),
        );
    }
    wrap
}

// ---- Kept & regular sections, folder blocks & the spaces bar ------------------------------------

/// The dashed place that keeps what is dropped on it, `h` tall, while a Space keeps nothing yet.
fn keep_slot(s: &State, l: &Look, h: f32) -> El {
    let over = matches!(s.drag.and_then(|d| d.over), Some(Spot::KeptGap(_)));
    let (fill, border) = pin_slot_style(s, l, over);
    row()
        .role("region")
        .label("Keep in this Space")
        .w_full()
        .h(h)
        .px(10.0)
        .center()
        .radius(s.theme.radius.control)
        .fill(fill)
        .border(1.0, border)
        .border_dash(4.0, 3.0)
        .transition(Transition::none())
        .child(text("Drop to keep in this Space").font(l.font(Text::Note, 500.0)).color(if over { l.foreground } else { l.muted_foreground }))
}

/// Whether the New tab row is that place: a tab is dragged, and there is no kept row to drop it by.
fn new_tab_keeps(s: &State) -> bool {
    let sp = s.b.current();
    !sp.has_kept_content() && s.drag.and_then(|d| d.tab_id()).is_some_and(|t| s.b.is_private(t) == sp.private)
}

/// The Kept section between pinned tiles and the divider: loose kept links and kept folders.
fn kept_section(s: &State, l: &Look, active: Option<TabId>, reduced_motion: bool) -> Option<El> {
    let sp = s.b.current();
    let creating_kept = s.folder_editor.as_ref().is_some_and(|ed| ed.folder.is_none() && ed.section == Section::Kept);
    let dragging_history = matches!(s.drag.map(|d| d.item), Some(DragItem::History(_)));
    if !sp.has_kept_content() && !creating_kept {
        if dragging_history {
            let slot = keep_slot(s, l, 34.0).key("history-kept-drop");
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

    let zone = s.row_motion.borrow().leaving(col().key("kept-zone").transition(Transition::none()))
        .multiselectable(true)
        .w_full()
        .shrink_by(0.0)
        .on_secondary_press_local(|s: &mut State, p, tx| s.open_sidebar_menu(Section::Kept, p, tx))
        .children(children);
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

/// The folders agents work in, at the foot of the list: they push none of the person's tabs down.
fn agent_folders_section(s: &State, l: &Look, active: Option<TabId>, reduced_motion: bool) -> Option<El> {
    let sp = s.b.current();
    let own = sp.own_folders().count();
    let blocks: Vec<El> = sp.agent_folders().enumerate().map(|(i, f)| folder_block(s, l, f.id, own + i, active, reduced_motion)).collect();
    (!blocks.is_empty()).then(|| s.row_motion.borrow().leaving(col().key("agent-folders").transition(Transition::none())).multiselectable(true).w_full().shrink_by(0.0).children(blocks))
}

/// Regular-section folders rendered between `New tab` and loose regular tabs.
fn regular_folders_section(s: &State, l: &Look, active: Option<TabId>, reduced_motion: bool) -> Option<El> {
    let sp = s.b.current();
    let creating_reg = s.folder_editor.as_ref().is_some_and(|ed| ed.folder.is_none() && ed.section == Section::Regular);
    let reg_folders: Vec<FolderId> = sp.own_folders().map(|f| f.id).collect();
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
    let zone = s.row_motion.borrow().leaving(col().key("regular-folders").transition(Transition::none()))
        .multiselectable(true)
        .w_full()
        .shrink_by(0.0)
        .on_secondary_press_local(|s: &mut State, p, tx| s.open_sidebar_menu(Section::Regular, p, tx))
        .children(children);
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

    let own_color = f.color.as_ref().map(|_| crate::look::color(f.color(sp, &s.theme)));
    let line = FolderRow::new(l).colour(own_color).open(is_open).pointed(hovered).focused(focused).chosen(chosen).busy(dragging).has_keys(s.sidebar_keys.on_folder(fid)).private(s.b.in_private());
    let header = if renaming_this {
        folder_editor_row(s, l)
    } else {
        use lointain_core::agent_row::called_within;
        let label = match &f.owner {
            // A finished task asks nothing of its folder.
            Some(o) if o.done && f.task.is_some() => match crate::agent_rows::unanswered(f) {
                Some(lointain_core::agent_task::Outcome::Stopped) => format!("{}, stopped", f.name),
                Some(_) => format!("{}, {} did not finish", f.name, called_within(&o.agent)),
                None => format!("{}, answered by {}", f.name, called_within(&o.agent)),
            },
            Some(o) if o.done => match crate::agent_rows::unanswered(f) {
                Some(lointain_core::agent_task::Outcome::Stopped) => format!("{}, stopped", f.name),
                Some(_) => format!("{}, {} did not finish", f.name, called_within(&o.agent)),
                None => format!("{}, handed back by {}", f.name, called_within(&o.agent)),
            },
            Some(o) => format!("{}, {} is working in it", f.name, called_within(&o.agent)),
            None => f.name.clone(),
        };
        // An agent's folder: the time and a spark while its run is on, a check once handed back.
        // What it does, asks and found is its pill's (`agent_pill.rs`).
        let run = crate::agent_rows::running(s, f);
        let going = run.is_some();
        let mark = agent_row::mark(l, fid, f, run.as_ref()).map(|mark| mark.mr(if is_open && line.lit() { 0.0 } else { 6.0 }));
        let more = line.more().map(|more| {
            more.key(format!("folder-more-{}", fid.0))
                .role("button")
                .label("Folder options")
                .focusable(true)
                .press_on_return()
                .on_press(move |s: &mut State, tx: &mut rune::Tx| s.open_folder_menu_button(fid, format!("folder-{}", fid.0), tx))
        });
        // After the menu's button, so the icons stay where they are when it comes, and still fold.
        let room = s.theme.layout.sidebar_width - 2.0 * ui_sidebar::PAD - if f.owner.is_some() { agent_row::MARK_W } else { 0.0 };
        let peek = (!going).then(|| folder_peek(s, l, f, line, room)).flatten().map(|peek| {
            let holds = folder_holds(s, f);
            (holds.clone(), peek.key(format!("folder-peek-{}", fid.0))
                .label(if member_count == 1 { "1 tab".to_string() } else { format!("{member_count} tabs") })
                .help(holds)
                .transition(Transition::none()))
        });
        let (holds, peek) = peek.unzip();
        let line = line.over(drop_on_header);
        let mut row_el = line.view([line.name(f.name.clone()), mark, more, peek])
            .key(format!("folder-{}", fid.0))
            .role("button")
            .label(label)
            .expanded(is_open)
            .focusable(true)
            .press_on_return()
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

        if drop_on_header && s.is_multi_tab_drag() {
            row_el = row_el.border_dash(4.0, 3.0);
        }
        if let Some(holds) = holds {
            row_el = row_el.description(holds);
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
        tab_row::cell(row_el, false, false)
    };
    // The row and the field that renames it take each other's place on one frame.
    let header = header.instant_entrances().child_exit(Transition::none());

    let motion = s.row_motion.borrow();
    let mut block = col()
        .key(format!("folder-block-{}", fid.0))
        .w_full()
        .frame_motion(motion.part())
        .transition(if dragging { Transition::none() } else { motion.open() })
        .child(header);
    block = motion.leaving(block);
    if is_open {
        let drag_over = s.drag.and_then(|d| d.over);
        let mut child_els: Vec<El> = Vec::new();
        if f.tabs.is_empty() {
            let empty_over = matches!(drag_over, Some(Spot::FolderTab { folder, .. }) if folder == fid);
            let empty_body_over = matches!(drag_over, Some(Spot::FolderTab { folder, on_header: false, .. }) if folder == fid);
            let mut empty = line.over(empty_over).empty().key(format!("folder-empty-{}", fid.0));
            if empty_body_over {
                empty = empty
                    .fill(l.secondary)
                    .border(1.0, insert_line_color(s, l));
                if s.is_multi_tab_drag() {
                    empty = empty.border_dash(4.0, 3.0);
                }
            } else if empty_over {
                empty = empty.fill(l.muted);
            }
            // A task's folder with no page has its own words above; the place to drop a tab
            // shows once one is dragged.
            if f.task.is_none() || f.owner.is_none() || s.drag.is_some() {
                child_els.push(empty);
            }
        } else {
            let look_key = l.fingerprint();
            let multi_drag = s.is_multi_tab_drag();
            for (c_idx, &tid) in f.tabs.iter().enumerate() {
                if !multi_drag
                    && matches!(drag_over, Some(Spot::FolderTab { folder, gap, on_header: false }) if folder == fid && gap == c_idx)
                    && s.dragging() != Some(tid)
                {
                    child_els.push(thin_insert_line(s, l, format!("fline-{}-{c_idx}", fid.0), tab_row::NESTED));
                }
                let mut r = kept_tab_row(s, l, look_key, tid, active == Some(tid), false, true);
                if multi_drag {
                    if matches!(drag_over, Some(Spot::FolderTab { folder, gap, on_header: false }) if folder == fid && gap == c_idx) {
                        r = r.child(crate::selection_drag::reorder_insert_guide(
                            insert_line_color(s, l),
                            format!("fmulti-{}-{c_idx}", fid.0),
                            tab_row::NESTED,
                            false,
                        ));
                    } else if c_idx + 1 == f.tabs.len()
                        && matches!(drag_over, Some(Spot::FolderTab { folder, gap, on_header: false }) if folder == fid && gap == f.tabs.len())
                    {
                        r = r.child(crate::selection_drag::reorder_insert_guide(
                            insert_line_color(s, l),
                            format!("fmulti-{}-end", fid.0),
                            tab_row::NESTED,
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
                child_els.push(thin_insert_line(s, l, format!("fline-{}-end", fid.0), tab_row::NESTED));
            }
        }
        let len = f.tabs.len();
        let children_box = if f.tabs.is_empty() { col().w_full().children(child_els) } else { line.tabs(child_els) };
        let children_box = children_box
            .key(format!("folder-children-{}", fid.0))
            .transition(if dragging { Transition::none() } else { motion.open() });
        let mut children_box = motion.leaving(children_box);
        if motion.opening(fid) {
            // Opened again before it had closed, it is not uncovered but grows back: nothing of
            // it shows past its lower edge. At rest a lit row's shadow does.
            children_box = children_box.clip_rounded(0.0);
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
    // Moved to another section without the mouse, the folder travels there with its rows.
    if dragging { block } else { block.matched(format!("folder-{}", fid.0)).matched_motion(row_motion::ROW) }
}

fn spaces_bar(s: &State, l: &Look, reduced_motion: bool, dock_above: bool) -> El {
    crate::spaces_footer::view(s, l, reduced_motion, dock_above)
}
