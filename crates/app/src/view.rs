//! The browser window: the tinted frame, the sidebar, and the page card the Chromium window
//! sits over.

use lointain_core::url;
use lointain_core::{SpaceId, TabId};
use rune::{Color, Cursor, Cx, El, Transition, Tx, col, el, icon, row, spacer, text};

use crate::drag::{self, Spot};
use crate::icons;
use crate::look::{Edges, Look};
use crate::state::{BarMode, State};

pub const PAGE: &str = "page";

/// True when the sidebar is configured on the right edge of the window (`[sidebar] side = "right"`).
pub(crate) fn sidebar_on_right(s: &State) -> bool {
    s.config.sidebar.side.eq_ignore_ascii_case("right")
}

/// True when `window_x` is at or past the boundary between the sidebar and the page card.
pub(crate) fn pointer_at_sidebar_edge(s: &State, window_x: f32) -> bool {
    let edge = sidebar_edge(s);
    if sidebar_on_right(s) {
        window_x <= edge + PULL_OUT_MARGIN
    } else {
        window_x >= edge - PULL_OUT_MARGIN
    }
}

pub fn look(s: &State) -> Look {
    if s.b.in_private() {
        return crate::private::look(s);
    }
    let space = crate::appearance::preview_colour(s).unwrap_or_else(|| s.b.current().color(&s.theme).to_string());
    Look::new(&s.theme, &space)
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let l = look(s);
    cx.focus_ring(2.0, 2.0, l.accent);
    let reduced_transparency = cx.system_reduced_transparency();
    if s.welcome.open {
        return crate::welcome::view(s, &l, reduced_transparency);
    }
    let g = s.theme.layout.gutter;
    let v = s.sidebar_shown.clamp(0.0, 1.0);
    let lerp = |a: f32, b: f32| a + (b - a) * v;
    // Glass: the frame lets the desktop show through, blurred by the system, under the theme's
    // tinted frame colour. The page card and the page stay solid.
    // The tint is its own layer over the material (as the bar's is): a fill on the element that
    // carries the material stands in for it instead of tinting it.
    let raw_glass = crate::appearance::preview_glass(s).unwrap_or_else(|| s.glass());
    let glass = if reduced_transparency { 0.0 } else { raw_glass.clamp(0.0, 1.0) };
    let mut root = row().w_full().h_full();
    root = if glass > 0.0 {
        if rune::tooling::headless_run().is_some() {
            // Headless snaps have no AppKit glass view behind a transparent window; stand
            // in for macOS light glass frost so Air's translucent wash reads honestly.
            root.fill(crate::look::color("#F5F5F3"))
        } else {
            // Liquid Glass (NSGlassEffectView) on macOS 26+, falling back to Popover on earlier macOS.
            root.system_material(rune::SystemMaterial::Glass)
        }
    } else {
        root.fill(l.frame)
    };
    // Always a child here, empty outside private browsing, so the window's children keep their
    // places when it starts or ends (a child coming and going would slide the sidebar out).
    // Always the window's full size too, only its colour changing: an empty child here grew from
    // the top-left corner when private browsing began.
    root = root.child(
        if s.b.in_private() {
            crate::private::frame(&l)
        } else if glass > 0.0 {
            // Keep a strong space-colour floor across Low (0.76), Medium (0.57), and High (0.38)
            // so the desktop blurs through Liquid Glass while each space keeps its own colour and
            // crisp dark-ink legibility even over vivid or dark wallpapers.
            let tint_alpha = (1.0 - glass * 0.95).clamp(0.38, 1.0);
            let tint = crate::look::mix_oklab(l.frame, l.wash, (glass * 0.90).min(0.60));
            el().w_full().h_full().fill(tint.alpha(tint_alpha))
        } else {
            el().w_full().h_full()
        }
        .absolute(0.0, 0.0),
    );
    let on_right = sidebar_on_right(s);
    let sidebar_slot = (v > 0.001).then(|| {
        // The sidebar keeps its full width inside a clip that grows and shrinks, sliding
        // out toward its window edge, so nothing in it reflows while it moves.
        let w = s.theme.layout.sidebar_width;
        let offset_x = if on_right { w * (1.0 - v) } else { -w * (1.0 - v) };
        el().w(w * v).h_full().clip_rounded(0.0).child(sidebar(s, &l, reduced_transparency).absolute(offset_x, 0.0).opacity(v.powf(2.0)))
    });
    // Hidden (or when the sidebar is on the right, leaving top-left for macOS traffic lights),
    // the page drops below the traffic lights and takes the outer gutter on its free edge.
    let mut page_area = if on_right {
        col().w(0.0).min_w(0.0).grow(1.0).h_full().pt(38.0).pb(g).pl(g).pr(lerp(g, 0.0))
    } else {
        col().w(0.0).min_w(0.0).grow(1.0).h_full().pt(lerp(38.0, g)).pb(g).pr(g).pl(lerp(g, 0.0))
    };
    if on_right && v >= 0.999 {
        // Keep the top-left titlebar area draggable while the sidebar sits on the right.
        root = root.child(row().key("right-drag-strip").absolute(0.0, 0.0).w_full().h(36.0).window_drag());
    }
    if v < 0.999 {
        // The traffic lights still need a home and something to drag.
        // And the active page's name, so a hidden sidebar still says where you are.
        let title = s.b.active_tab().map(|t| if t.title.is_empty() { url::display(&t.url) } else { t.title.clone() }).unwrap_or_default();
        // With the sidebar gone, its first controls move up here so the mouse can still bring it
        // back and go back and forward.
        let nav = s.b.current().active.and_then(|t| s.nav.get(&t)).copied().unwrap_or_default();
        let controls = row()
            .gap(2.0)
            .center_y()
            .child(icon_button(&l, &icons::SIDEBAR, "Show sidebar", true, |s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx)))
            .child(icon_button(&l, &icons::BACK, "Back", nav.back, |s, tx| s.run(lointain_core::commands::Action::Back, tx)))
            .child(icon_button(&l, &icons::FORWARD, "Forward", nav.forward, |s, tx| s.run(lointain_core::commands::Action::Forward, tx)));
        root = root.child(
            row()
                .absolute(0.0, 0.0)
                .w_full()
                .h(36.0)
                .center_y()
                .window_drag()
                .opacity((1.0 - v).powf(2.0))
                .child(el().w(78.0))
                .child(controls)
                .child(if s.b.in_private() { crate::private::strip_badge(s, &l) } else { crate::private::away_badge(s, &l) })
                .child(spacer())
                .child(strip_middle(s, &l, title))
                .child(spacer())
                // Compact extension buttons stay reachable by mouse when the sidebar is hidden.
                .child(row().gap(2.0).center_y().children(crate::extensions::strip_buttons(s, &l)))
                .child(el().w(78.0 + 90.0)),
        );
    }
    page_area = page_area.child(page_card(s, &l, reduced_transparency));
    if on_right {
        root = root.child(page_area);
        if let Some(sb) = sidebar_slot {
            root = root.child(sb);
        }
    } else {
        if let Some(sb) = sidebar_slot {
            root = root.child(sb);
        }
        root = root.child(page_area);
    }
    // In headless runs (no live drag_window), draw the lifted card on root so snapshots and
    // replay tests see it; in the live app, `drag_overlay` draws it in a click-through child
    // window above the native CEF page windows. Only read `cx.active_app_drag()` while a drag is
    // active so idle frames never rebuild.
    if s.drag.is_some() {
        let live_at = cx.active_app_drag().and_then(|d| d.pointer());
        let not_allowed = s.drop_preview.is_none()
            && s.drag.is_some_and(|d| {
                let d_live = drag::Drag { at: live_at.or(d.at), ..d };
                is_pulling_out_for(s, d_live) && !crate::split::can_accept(s, d.tab)
            });
        // Draw inline in headless mode (no drag_window) and until the click-through overlay window
        // is actually attached above CEF, so the floating card never flashes blank on handoff or
        // gets drawn twice.
        if (s.drag_window.is_none() || !s.drag_overlay_attached)
            && let Some(card) = lifted(s, &l, live_at)
        {
            root = root.child(card);
        }
        root = root.cursor(if not_allowed { Cursor::NotAllowed } else { Cursor::Grabbing });
    }
    root
}

/// The click-through overlay window's view (live app only): renders just the lifted tab card over
/// a transparent canvas above the native CEF page windows, driven by `s.drag.at` written by the
/// main window (this window ignores mouse events so its own `cx.active_app_drag()` has no pointer).
pub fn drag_overlay(s: &State, _cx: &mut Cx<State>) -> El {
    let mut root = el().w_full().h_full();
    if s.drag_overlay_shown && s.drag.is_some() {
        let l = look(s);
        if let Some(card) = lifted(s, &l, None) {
            root = root.child(card);
        }
    }
    root
}

/// The middle of the top strip while the sidebar is hidden: the page's host and title.
/// Action feedback and errors float in the bottom-center toast pill regardless of sidebar state.
fn strip_middle(s: &State, l: &Look, title: String) -> El {
    let host = s.b.active_tab().map(|t| address_of(s, &t.url)).unwrap_or_default();
    let secure = s.b.active_tab().is_some_and(|t| s.secure.get(&t.id).copied().unwrap_or(false));
    let mut r = row().gap(6.0).center_y().max_w(620.0);
    if secure {
        r = r.child(icon(&icons::LOCK, 11.0).color(l.muted).label("Secure connection"));
    }
    r.child(text(host).font(l.font(l.size - 1.5, 650.0)).color(l.ink.alpha(0.8)))
        .child(text(title).font(l.small()).color(l.muted).truncate())
}

/// The card the page sits over, or a split's two (`split::cards` lays them out).
fn page_card(s: &State, l: &Look, reduced_transparency: bool) -> El {
    crate::split::cards(s, l, single_card(s, l, reduced_transparency), reduced_transparency)
}

fn single_card(s: &State, l: &Look, reduced_transparency: bool) -> El {
    if s.settings_active() {
        return col()
            .grow(1.0)
            .w_full()
            .min_w(0.0)
            .h_full()
            .child(crate::settings::view(s, l, reduced_transparency, None));
    }
    let card = col()
        .key("card")
        .grow(1.0)
        .w_full()
        .radius(s.theme.radius.page)
        .fill(l.page)
        .shade(if s.b.in_private() { Some(crate::private::page_glow(l)) } else { l.shadow_page })
        .edge(if s.b.in_private() { crate::private::page_edge(l) } else { l.border_page });
    if s.b.current().active.is_some() {
        return card;
    }
    if s.b.in_private() {
        return crate::private::start(s, l, card);
    }
    // No page in this space: a quiet start screen that points at the command bar.
    let hint = row()
        .gap(10.0)
        .center_y()
        .px(16.0)
        .h(44.0)
        .radius(s.theme.radius.control + 4.0)
        .fill(l.wash(0.06))
        .hover_fill(l.wash(0.10))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| s.open_bar(BarMode::NewTab, tx))
        .child(icon(&icons::SEARCH, 17.0).color(l.muted))
        .child(text("Go anywhere").font(l.body()).color(l.muted))
        .child(el().w(40.0))
        .child(chord(l, &s.keymap.hint("bar.open")));
    let mut recent = row().gap(8.0).flex_wrap().justify_center().max_w(560.0);
    let mut hist = s.history.clone();
    hist.sort_by_key(|h| std::cmp::Reverse(h.last));
    // Only pages that loaded (they have a title): a failed address is no place to go back to.
    for h in hist.into_iter().filter(|h| !h.title.is_empty()).take(6) {
        let u = h.url.clone();
        let label = if h.title.is_empty() { url::display(&h.url) } else { h.title.clone() };
        recent = recent.child(
            row()
                .h(30.0)
                .px(12.0)
                .center_y()
                .radius(15.0)
                .border(1.0, l.line)
                .hover_fill(l.wash(0.06))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State| s.open_tab(&u))
                .child(text(label).font(l.small()).color(l.muted).truncate().max_w(220.0)),
        );
    }
    card.items_center()
        .justify_center()
        .gap(22.0)
        .child(el().size(10.0, 10.0).radius(5.0).fill(l.space).border(1.0, if l.dark { l.space.alpha(0.0) } else { crate::look::mix_oklab(l.space, l.ink, 0.34) }))
        .child(text(s.b.current().name.clone()).font(l.font(34.0, 300.0).tracking(-0.6)).color(l.ink).max_w(480.0).truncate())
        .child(hint)
        .child(recent)
}

/// A key cap ("⌘T"); nothing when the command has no key (keys.toml unbound it).
pub fn chord(l: &Look, keys: &str) -> El {
    if keys.is_empty() {
        return el();
    }
    row()
        .h(20.0)
        .px(6.0)
        .center_y()
        .radius(5.0)
        .border(1.0, l.line)
        .child(text(keys.to_string()).font(l.font(11.0, 600.0)).color(l.muted))
}

fn icon_button(l: &Look, glyph: &'static rune::Icon, label: &str, enabled: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let b = row()
        .size(30.0, 28.0)
        .center()
        .radius(7.0)
        .role("button")
        .label(label.to_string())
        .child(icon(glyph, 17.0).color(if enabled { l.ink.alpha(0.82) } else { l.muted.alpha(0.45) }));
    if enabled {
        b.hover_fill(l.wash(0.08)).cursor(Cursor::Pointer).on_press(f)
    } else {
        b
    }
}

fn sidebar(s: &State, l: &Look, reduced_transparency: bool) -> El {
    let w = s.theme.layout.sidebar_width;
    let active = s.b.current().active;
    let nav = active.and_then(|t| s.nav.get(&t)).copied().unwrap_or_default();
    let loading = s.b.active_tab().is_some_and(|t| t.loading);

    let mut top = row()
        .w_full()
        .h(38.0)
        .center_y()
        .gap(2.0)
        .window_drag();
    if !sidebar_on_right(s) {
        top = top.child(el().w(74.0));
    }
    let top = top
        .child(spacer())
        .child(icon_button(l, &icons::SIDEBAR, "Hide sidebar", true, |s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx)))
        .child(icon_button(l, &icons::BACK, "Back", nav.back, |s, tx| s.run(lointain_core::commands::Action::Back, tx)))
        .child(icon_button(l, &icons::FORWARD, "Forward", nav.forward, |s, tx| s.run(lointain_core::commands::Action::Forward, tx)))
        .child(icon_button(l, if loading { &icons::STOP } else { &icons::RELOAD }, "Reload", active.is_some(), move |s, tx| {
            if let Some(t) = s.b.current().active {
                if s.b.tab(t).is_some_and(|t| t.loading) {
                    s.engine.send(lointain_engine::Command::Stop(t.0))
                } else {
                    s.run(lointain_core::commands::Action::Reload, tx)
                }
            }
        }));

    let (addr, secure, unsafe_page, is_doc, active_ext) = match s.b.active_tab() {
        Some(t) => {
            // While a typed address loads, the pill shows it; the page's own once it lands.
            let shown = s.pending.get(&t.id).filter(|_| t.loading).unwrap_or(&t.url);
            let secure = s.secure.get(&t.id).copied().unwrap_or(false) && shown == &t.url;
            // An http page, or https whose certificate Chromium did not accept, says so.
            let web = shown.starts_with("http://") || shown.starts_with("https://");
            let not_secure = web && !t.loading && !secure && s.secure.contains_key(&t.id);
            let is_doc = url::is_file(shown) || url::is_pdf_url(shown);
            let active_ext = crate::extensions::extension_id_of_url(shown).map(|eid| {
                let name = s.extensions.iter().find(|e| e.id == eid).map(|e| e.name.clone()).unwrap_or_else(|| "Extension".into());
                (eid.to_string(), name)
            });
            (address_of(s, shown), secure, not_secure, is_doc, active_ext)
        }
        None => ("Search or type a URL".to_string(), false, false, false, None),
    };
    let address = row()
        .key("address")
        .role("button")
        .label("Address")
        .w_full()
        .h(36.0)
        .px(11.0)
        .gap(8.0)
        .center_y()
        .radius(s.theme.radius.control)
        .fill(l.wash(0.065))
        .hover_fill(l.wash(0.10))
        .cursor(hand(s, Cursor::Text))
        .on_press(|s: &mut State, tx: &mut rune::Tx| s.open_bar(BarMode::Edit, tx))
        .child(if secure {
            icon(&icons::LOCK, 14.0).color(l.muted).label("Secure connection")
        } else if let Some((ref ext_id, ref ext_name)) = active_ext {
            crate::extensions::glyph(s, l, ext_id, ext_name, 16.0)
        } else if is_doc {
            icon(&icons::DOCUMENT, 14.0).color(l.muted).label("Document")
        } else {
            icon(&icons::SEARCH, 14.0).color(l.muted)
        })
        .child(text(addr).font(l.body()).color(if active.is_some() { l.ink } else { l.muted }).truncate().grow(1.0));
    let address = if unsafe_page { address.child(text("Not secure").font(l.font(11.0, 650.0)).color(l.accent)) } else { address };

    let sp = s.b.current();
    let pins = pins(s, l);

    let new_tab = row()
        .key("new-tab")
        .w_full()
        .h(s.theme.layout.row_height)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(s.theme.radius.control)
        .hover_fill(l.wash(0.07))
        .cursor(hand(s, Cursor::Pointer))
        .on_press(|s: &mut State, tx: &mut rune::Tx| s.open_bar(BarMode::NewTab, tx))
        .child(icon(&icons::PLUS, 16.0).color(l.muted))
        .child(text("New tab").font(l.body()).color(l.muted).grow(1.0))
        .child(chord(l, &s.keymap.hint("bar.open")));
    // Dropped on the New tab row, a tab goes to the top of today's list.
    // Its drop area reaches into the gaps above and below it, so no point between the pins and
    // the list drops nowhere.
    let new_tab = drag::target(
        s,
        el().key("new-tab-zone").w_full().my(-10.0).py(10.0).child(new_tab),
        |_, _| true,
        |_, _, _| Some(Spot::Gap { pinned: false, gap: 0 }),
    );

    let rendered_rows: Vec<(usize, TabId)> = drag::rendered_tab_rows(sp)
        .into_iter()
        .filter(|&(_, id)| !crate::extensions::is_tile_owned_tab(s, id))
        .collect();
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
    let mut row_els: Vec<El> = Vec::with_capacity(rendered_rows.len() + 1);
    let look_key = l.fingerprint();
    for (vis, &(_raw, id)) in rendered_rows.iter().enumerate() {
        if own_row == Some(vis) && slot_vis.is_some() {
            continue;
        }
        // Only the element that lands at visual index 0 gets `ROW_TOP_FIRST`; when `row_slot`
        // occupies visual index 0, the first real row moves to index 1 with normal `ROW_PAD_Y`.
        let is_first = row_els.is_empty() && slot_vis != Some(0);
        // A split's two tabs share one row, in the cell of the first of them; a split with a
        // pinned tab is a tile among the pins instead.
        match sp.split_of(id) {
            Some(x) => row_els.push(split_row(s, l, *x, active, is_first)),
            None => row_els.push(kept_tab_row(s, l, look_key, id, active == Some(id), is_first)),
        }
    }
    if let Some(to) = slot_vis {
        let at = to.min(row_els.len());
        row_els.insert(at, row_slot(s, l, at == 0));
    }
    let list = col().w_full().children(row_els);
    // Hit-test the entire today-list against the fixed visual cell grid (`drag::list_gap_for_drag`),
    // accounting for scroll offset, so rows part the instant the hand enters them without jitter.
    let mut tab_list = col().key("tab-list").w_full().grow(1.0).scroll(rune::ScrollSpec::default()).child(list);
    if s.drag.is_some() {
        let scroll = s.tab_list_scroll.clone();
        tab_list = tab_list
            .on_layout(|s: &mut State, r: [f32; 4]| s.tab_list_rect = Some(r))
            .on_scroll_offset(move |pos| scroll.set(pos.offset[1]));
    }
    let rest = drag::target(
        s,
        tab_list,
        |_, _| true,
        move |s, t, p| {
            let sp = s.b.current();
            let rows = drag::rendered_tab_rows(sp);
            let y_in_list = p.y + s.tab_list_scroll.get();
            drag::list_gap_for_drag(sp, &rows, t, s.theme.layout.row_height, y_in_list, landing(s, false))
                .map(|gap| Spot::Gap { pinned: false, gap })
        },
    );

    let mut c = col()
        .key("sidebar")
        .w(w)
        .h_full()
        .px(10.0)
        .pb(10.0)
        .gap(10.0)
        // The toolbar and the address take no drop: letting go there puts the tab back.
        .child(drag::nowhere(s, top))
        .child(drag::nowhere(s, address));
    // Phi-style pinned extension tiles sit right below the address pill (profile-wide across spaces).
    if let Some(ext_tiles) = crate::extensions::tiles(s, l) {
        c = c.child(drag::nowhere(s, ext_tiles));
    }
    c = c.child(match pin_zone(s, l, PIN_ZONE_H) {
        Some(z) => space_title(s, l).key("space-title").child(z),
        None => space_title(s, l).key("space-title"),
    });
    // Always a child, empty for a space with no pins, so switching spaces keeps every row after
    // it in its place (a child coming and going made the old rows ghost over the new ones).
    if let Some(bar) = crate::split::controls(s, l) {
        c = c.child(drag::nowhere(s, bar));
    }
    c = c.child(pins.unwrap_or_else(el));
    // The divider hides under the pin zone while it shows (it would draw over it).
    let zone_up = s.drag.is_some() && s.drop_preview.is_none() && sp.pinned.is_empty();
    let divider = el().key("divider").w_full().h(1.0).fill(if zone_up { l.line.alpha(0.0) } else { l.line }).mx(4.0);
    let divider = drag::target(s, divider, |_, _| true, |_, _, _| Some(Spot::Gap { pinned: false, gap: 0 }));
    c = c.child(divider).child(new_tab).child(rest);
    if let Some(d) = crate::downloads::view(s, l) {
        c = c.child(drag::nowhere(s, d));
    }
    // The row of dots takes no drop itself (only another space's dot does), so a tab let go on
    // its own space's dot or beside the dots goes nowhere.
    let dots = drag::target(s, spaces_bar(s, l), |_, _| true, |_, _, _| None);
    let mut c = c;
    if let Some(panel) = crate::appearance::panel(s, l, reduced_transparency) {
        c = c.child(drag::nowhere(s, panel));
    }
    let c = c.child(dots);
    let c = if s.drag.is_some() { c.cursor(Cursor::Grabbing) } else { c };
    drag::fallback(s, c)
}

fn space_title(s: &State, l: &Look) -> El {
    if s.b.in_private() {
        return crate::private::title(s, l);
    }
    let sp = s.b.current();
    let n = sp.pinned.len() + sp.tabs.iter().filter(|&&id| !crate::extensions::is_tile_owned_tab(s, id)).count();
    let dot_ring = if l.dark { l.space.alpha(0.0) } else { crate::look::mix_oklab(l.space, l.ink, 0.34) };
    row()
        .w_full()
        .h(22.0)
        .px(6.0)
        .gap(8.0)
        .center_y()
        .child(el().size(8.0, 8.0).radius(4.0).fill(l.space).border(1.0, dot_ring))
        .child(text(sp.name.to_uppercase()).font(l.label()).color(l.ink.alpha(0.78)).truncate().shrink())
        .child(spacer())
        .child(text(match n { 0 => String::new(), 1 => "1 tab".into(), _ => format!("{n} tabs") }).font(l.small()).color(l.muted))
}

/// A favicon, or the host's first letter on the space colour when the page gave none.
pub(crate) fn favicon(s: &State, l: &Look, id: TabId, size: f32) -> El {
    if s.is_settings_tab(id) {
        let bg = if l.dark { l.space.alpha(0.24) } else { crate::look::mix_oklab(l.surface, l.space, 0.24) };
        let fg = if l.dark { l.space } else { crate::look::mix_oklab(l.space, l.ink, 0.48) };
        return row()
            .size(size, size)
            .center()
            .radius(size * 0.28)
            .fill(bg)
            .child(icon(&icons::SETTINGS, (size * 0.72).max(11.0)).color(fg));
    }
    if let Some(t) = s.b.tab(id)
        && let Some(ext_id) = crate::extensions::extension_id_of_url(&t.url)
    {
        let name = s.extensions.iter().find(|e| e.id == ext_id).map(|e| e.name.as_str()).unwrap_or("Extension");
        return crate::extensions::glyph(s, l, ext_id, name, size);
    }
    if let Some(px) = s.icon(id) {
        return el().size(size, size).radius(3.0).pixels(px);
    }
    let c = if s.b.is_private(id) {
        crate::private::mark(l)
    } else {
        s.b.tab(id).and_then(|t| s.b.space(t.space)).map_or(l.space, |sp| l.space_of(sp))
    };
    let (bg, glyph) = if l.dark {
        (c.alpha(0.24), c)
    } else {
        (crate::look::mix_oklab(l.surface, c, 0.30).alpha(0.88), crate::look::mix_oklab(c, l.ink, 0.58))
    };
    if s.b.tab(id).is_some_and(|t| url::is_pdf_url(&t.url)) {
        return row()
            .size(size, size)
            .center()
            .radius(size * 0.28)
            .fill(bg)
            .child(icon(&icons::DOCUMENT, (size * 0.78).max(12.0)).color(glyph));
    }
    let host = s.b.tab(id).and_then(|t| url::host(&t.url));
    if let Some(px) = host.as_deref().and_then(icons::host_pixels) {
        return icons::brand_el(px, size, (size * 0.22).max(3.0));
    }
    row()
        .size(size, size)
        .center()
        .radius(size * 0.28)
        .fill(bg)
        .child(icon(&icons::GLOBE, (size * 0.72).max(11.0)).color(glyph))
}

/// What the address pill says: the site's host, Chromium's own pages in full
/// ("chrome://version"), and an extension's pages by the extension's name.
pub(crate) fn address_of(s: &State, u: &str) -> String {
    if let Some(rest) = u.strip_prefix("chrome-extension://") {
        let id = rest.split('/').next().unwrap_or("");
        return s.extensions.iter().find(|e| e.id == id).map(|e| e.name.clone()).unwrap_or_else(|| "Extension".into());
    }
    if url::is_file(u) {
        return url::decode_file_name(u).unwrap_or_else(|| u.trim_end_matches('/').to_string());
    }
    if u.starts_with("chrome://") || u.starts_with("lointain://") || u.starts_with("about:") {
        return u.trim_end_matches('/').to_string();
    }
    url::host(u).unwrap_or_else(|| url::display(u))
}

/// A split's two tabs as one row, like the pair on screen: left (or top) page first, each half
/// its own tab (click to give it the keys, drag it out, close it). The half with the keys is lit.
fn split_row(s: &State, l: &Look, sp: lointain_core::Split, active: Option<TabId>, is_first: bool) -> El {
    let group = row()
        .key(format!("split-{}-{}", sp.a.0, sp.b.0))
        .role("group")
        .label("Split view")
        .w_full()
        .h(s.theme.layout.row_height)
        .padding(2.0)
        .gap(2.0)
        .radius(s.theme.radius.control)
        .fill(l.wash(0.05))
        .edge(if active.is_some_and(|a| sp.has(a)) { (1.0, l.space.alpha(0.45)) } else { (1.0, l.line) })
        .child(tab_half(s, l, sp.a, active == Some(sp.a)))
        .child(el().w(1.0).h(18.0).fill(l.line))
        .child(tab_half(s, l, sp.b, active == Some(sp.b)));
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
    let hovered = s.hovered == Some(id) && s.dragging().is_none();
    let mut r = row()
        .key(format!("tab-{}", id.0))
        .role("tab")
        .label(t.label())
        .w(0.0)
        .grow(1.0)
        .h_full()
        .pl(8.0)
        .pr(2.0)
        .gap(8.0)
        .center_y()
        .radius((s.theme.radius.control - 2.0).max(2.0))
        .cursor(hand(s, Cursor::Pointer))
        .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut Tx| {
            if inside {
                s.hovered = Some(id)
            } else if s.hovered == Some(id) {
                s.hovered = None
            }
        })
        .on_press(move |s: &mut State| s.select(id));
    r = if active {
        r.fill(if l.dark { l.ink.alpha(0.11) } else { Color::WHITE.alpha(0.85) }).shade(l.shadow_tab).edge(l.border_tab)
    } else {
        r.hover_fill(l.wash(0.06))
    };
    let failed = s.failed.contains(&id);
    let mut fav = favicon(s, l, id, 16.0);
    if t.loading || failed {
        fav = fav.opacity(0.45);
    }
    // Both pages are on screen: both titles read in full ink, the one with the keys in bold.
    r = r.child(fav).child(text(t.label()).font(if active { l.strong() } else { l.body() }).color(if failed { l.muted } else { l.ink.alpha(0.92) }).truncate().grow(1.0));
    if hovered {
        r = r.child(
            row()
                .size(20.0, 20.0)
                .center()
                .radius(5.0)
                .role("button")
                .label("Close tab")
                .hover_fill(l.wash(0.10))
                .on_press(move |s: &mut State| s.close(id))
                .child(icon(&icons::CLOSE, 12.0).color(l.muted)),
        );
    }
    if s.dragging() == Some(id) {
        r = r.opacity(0.4);
    }
    drag::source(r, id)
}

/// `tab_row`, built again only when something it draws changed (`rune::memo`). Every key typed in
/// the bar rebuilds the window while the tab list stays as it was; reusing the rows keeps that
/// cheap (`opening_a_new_tab_is_cheap` in `tests/perf_gate.rs`). Whatever `tab_row` and
/// `favicon` read belongs in the version: with `RUNE_VERIFY_MEMO=strict` a debug build panics
/// on a reused row that a fresh build would draw differently (`tab_rows_never_go_stale`).
fn kept_tab_row(s: &State, l: &Look, look_key: u64, id: TabId, active: bool, is_first: bool) -> El {
    let Some(t) = s.b.tab(id) else { return el() };
    let ext = crate::extensions::extension_id_of_url(&t.url).map(|e| {
        let name = s.extensions.iter().find(|x| x.id == e).map(|x| x.name.as_str());
        (e, name, s.extension_icons.get(e).map(rune::Pixels::signature))
    });
    let version = (
        (look_key, id, active, is_first, s.theme.layout.row_height.to_bits(), s.theme.radius.control.to_bits()),
        (t.label(), t.url.as_str(), t.loading, s.b.space(t.space).map(|sp| l.space_of(sp)).map(|c| [c.r, c.g, c.b, c.a].map(f32::to_bits))),
        (s.failed.contains(&id), s.hovered == Some(id), s.dragging(), s.drag.is_some(), s.landed == Some(id)),
        (s.b.in_private(), s.b.is_private(id), s.icon(id).map(rune::Pixels::signature), ext),
    );
    rune::memo(format!("tab-cell-{}", id.0), version, || tab_row(s, l, id, active, is_first))
}

fn tab_row(s: &State, l: &Look, id: TabId, active: bool, is_first: bool) -> El {
    let Some(t) = s.b.tab(id) else { return el() };
    let dragging = s.dragging();
    let hovered = s.hovered == Some(id) && dragging.is_none();
    let mut r = row()
        .key(format!("tab-{}", id.0))
        .role("tab")
        .label(t.label())
        .w_full()
        .h(s.theme.layout.row_height)
        .pl(10.0)
        .pr(4.0)
        .gap(10.0)
        .center_y()
        .radius(s.theme.radius.control)
        .cursor(hand(s, Cursor::Pointer))
        .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut Tx| {
            if inside {
                s.hovered = Some(id)
            } else if s.hovered == Some(id) {
                s.hovered = None
            }
        })
        .on_press(move |s: &mut State| s.select(id));
    if active && s.b.in_private() {
        let m = crate::private::mark(l);
        r = r.fill(m.alpha(0.16)).border(1.0, m.alpha(0.35));
    } else if active {
        r = r.fill(if l.dark { l.ink.alpha(0.11) } else { Color::WHITE.alpha(0.85) }).shade(l.shadow_tab).edge(l.border_tab);
    } else {
        r = r.hover_fill(l.wash(0.06));
    }
    let failed = s.failed.contains(&id);
    let mut fav = if failed {
        // The page didn't load: say so where the icon would be.
        row().size(16.0, 16.0).center().radius(4.0).fill(l.accent.alpha(0.2)).child(text("!").font(l.font(11.0, 800.0)).color(l.accent))
    } else {
        favicon(s, l, id, 16.0)
    };
    if t.loading {
        fav = fav.opacity(0.45);
    }
    let ink = if failed { l.muted } else if active { l.ink } else { l.ink.alpha(0.78) };
    r = r.child(fav).child(text(t.label()).font(if active { l.strong() } else { l.body() }).color(ink).truncate().grow(1.0));
    if failed {
        r = r.label(format!("{} (did not load)", t.label()));
    }
    if (hovered || active) && dragging.is_none() {
        r = r.child(
            row()
                .size(24.0, 24.0)
                .center()
                .radius(6.0)
                .role("button")
                .label("Close tab")
                .hover_fill(l.wash(0.10))
                .on_press(move |s: &mut State| s.close(id))
                .child(icon(&icons::CLOSE, 14.0).color(l.muted)),
        );
    }
    if dragging == Some(id) {
        // Its place stays, faint, so the list does not jump while the tab is lifted.
        r = r.opacity(0.4).fill(l.wash(0.04));
    }
    let r = drag::source(r, id);
    let cell = el()
        .key(format!("tab-cell-{}", id.0))
        .w_full()
        .pt(if is_first { drag::ROW_TOP_FIRST } else { drag::ROW_PAD_Y })
        .pb(drag::ROW_PAD_Y)
        .child(r);
    let cell = if s.drag.is_some() { cell.instant_changes() } else { cell };
    // Only the tab a drop just landed slides in: a space switch or split merge snaps cleanly
    // without cross-fading overlapping labels.
    if s.landed == Some(id) { cell.transition(Transition::offset(0.0, -6.0).combined(Transition::opacity())) } else { cell.transition(Transition::none()) }
}

/// The closed hand while a tab is held, over anything in the sidebar; `normal` otherwise.
fn hand(s: &State, normal: Cursor) -> Cursor {
    if s.drag.is_some() { Cursor::Grabbing } else { normal }
}

/// Distance before the sidebar's right edge at which a horizontal drag transitions into split
/// pull-out mode. Strictly inside the 10pt outer padding so tab rows, pins, and space chips have
/// no dead zone at their right edge.
pub(crate) const PULL_OUT_MARGIN: f32 = 8.0;
const PULL_OUT_CARD_W: f32 = 224.0;
const PULL_OUT_CARD_H: f32 = 38.0;

/// The x-coordinate where the sidebar meets the page area, derived from the laid-out page slot
/// when available (left edge of the page when sidebar is on the left; right edge of the page when
/// sidebar is on the right).
pub(crate) fn sidebar_edge(s: &State) -> f32 {
    if sidebar_on_right(s) {
        s.slot.map(|r| r[0] + r[2]).unwrap_or(crate::WINDOW.0 - s.theme.layout.sidebar_width)
    } else {
        s.slot.map(|r| r[0]).unwrap_or(s.theme.layout.sidebar_width)
    }
}

/// The gap of the pinned or today list where the dragged tab would land, when a drop there
/// would move it (its own place shows nothing, and pulling out at the sidebar edge suppresses the
/// reorder line — matching `drag::target`, which also ignores the drop there).
fn landing(s: &State, pinned: bool) -> Option<usize> {
    let d = s.drag?;
    if is_pulling_out_for(s, d) {
        return None;
    }
    match d.over? {
        Spot::Gap { pinned: p, gap } if p == pinned => {
            if s.b.is_private(d.tab) != s.b.in_private() {
                return None;
            }
            let cur = s.b.current();
            let list = if pinned { &cur.pinned } else { &cur.tabs };
            let in_split = cur.split_of(d.tab).is_some();
            drag::place_index(list, d.tab, gap, in_split).map(|_| gap)
        }
        _ => None,
    }
}

/// Vivid, high-contrast space colour for drop slots (row slots and pin slots): rich space hue
/// in light mode (slightly deepened for legibility, never muddy slate), bright space hue in dark.
fn slot_color(l: &Look) -> Color {
    if l.dark { l.space } else { crate::look::mix_oklab(l.space, l.ink, 0.18) }
}

/// The open row-height slot where a dragged tab will land in today's list (mirroring `pin_slot`),
/// parting neighbouring rows cleanly so both neighbours and the target slot stay visible.
fn row_slot(s: &State, l: &Look, is_first: bool) -> El {
    let c = slot_color(l);
    let box_el = row()
        .key("slot")
        .w_full()
        .h(s.theme.layout.row_height)
        .radius(s.theme.radius.control)
        .fill(l.space.alpha(if l.dark { 0.20 } else { 0.14 }))
        .border(1.5, c.alpha(0.85))
        .transition(Transition::none());
    el().key("row-slot")
        .w_full()
        .pt(if is_first { drag::ROW_TOP_FIRST } else { drag::ROW_PAD_Y })
        .pb(drag::ROW_PAD_Y)
        .transition(Transition::none())
        .child(box_el)
}

/// The pin zone's height: the space title (22), the gap and divider under it (10 + 1 + 10),
/// less a little so it clears the New tab row.
const PIN_ZONE_H: f32 = 22.0 + 10.0 + 1.0 + 10.0 - 2.0;

/// While a tab is dragged in a space with nothing pinned, a place to pin it. It lies over the
/// space's title and the line under it (`h` points tall from the title's top), so nothing in
/// the list moves under the pointer when the drag begins.
fn pin_zone(s: &State, l: &Look, h: f32) -> Option<El> {
    let d = s.drag?;
    if s.drop_preview.is_some() || !s.b.current().pinned.is_empty() || s.b.is_private(d.tab) != s.b.in_private() {
        return None;
    }
    let over = d.over == Some(Spot::Gap { pinned: true, gap: 0 });
    let r = s.theme.radius.control + 1.0;
    let c = slot_color(l);
    // A solid base under the tint, so the title under the zone never shows through.
    let face = row()
        .w_full()
        .h_full()
        .gap(8.0)
        .center()
        .radius(r)
        .border(1.5, if over { c } else { c.alpha(0.45) })
        .fill(if over { l.space.alpha(0.18) } else { l.wash(0.04) })
        .child(icon(&icons::PIN, 15.0).color(if over { c } else { l.muted }))
        .child(text("Drop here to pin").font(l.small()).color(if over { l.ink } else { l.muted }));
    let zone = el()
        .key("pin-zone")
        .pin(Some(0.0), Some(-4.0), Some(0.0), None)
        .h(h)
        .radius(r)
        .fill(l.frame.alpha(1.0))
        .transition(Transition::asymmetric(Transition::scale(0.96).combined(Transition::opacity()), Transition::none()))
        .child(face);
    Some(drag::target(s, zone, |_, _| true, |_, _, _| Some(Spot::Gap { pinned: true, gap: 0 })))
}

/// The pinned tiles.
fn pins(s: &State, l: &Look) -> Option<El> {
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
            let bar = |left: Option<f32>, right: Option<f32>| el().key("slot").transition(Transition::none()).pin(left, Some(5.0), right, None).size(4.0, 38.0).radius(2.0).fill(l.accent);
            if vg < cells.len() {
                cells[vg] = std::mem::replace(&mut cells[vg], el()).child(bar(Some(-2.0), None));
            } else {
                let last = cells.len() - 1;
                cells[last] = std::mem::replace(&mut cells[last], el()).child(bar(None, Some(-2.0)));
            }
        }
    }
    let mut pins = row().key("pins").w_full().flex_wrap().mx(-3.0).my(-3.0).children(cells);
    if landing(s, true).is_some() {
        let c = slot_color(l);
        pins = pins.radius(s.theme.radius.control + 4.0).fill(l.space.alpha(0.10)).border(1.0, c.alpha(0.42));
    }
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
    let label = s.b.tab(id).map(|t| t.label()).unwrap_or_default();
    let mut tile = row()
        .key(format!("pin-{}", id.0))
        .role("tab")
        .label(label)
        .center()
        .cursor(hand(s, Cursor::Pointer))
        .on_press(move |s: &mut State| s.select(id))
        .child(favicon(s, l, id, 20.0));
    tile = if half {
        tile.w(0.0).grow(1.0).h_full().radius(s.theme.radius.control - 1.0)
    } else {
        tile.h(42.0).w_full().radius(s.theme.radius.control + 1.0).fill(l.wash(0.06))
    };
    if active {
        tile = tile.fill(l.space.alpha(0.22)).border(1.5, l.space.alpha(0.7));
    } else {
        tile = tile.hover_fill(l.wash(0.10));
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

/// The room the pins open for a dragged tab at `gap`: a clean space-tinted tile slot (the lifted
/// tile itself carries the favicon under the pointer, avoiding doubled letters).
fn pin_slot(s: &State, l: &Look) -> El {
    let c = slot_color(l);
    let slot = row()
        .key("slot")
        .w_full()
        .h(42.0)
        .center()
        .radius(s.theme.radius.control + 1.0)
        .fill(l.space.alpha(if l.dark { 0.22 } else { 0.16 }))
        .border(1.5, c.alpha(0.85));
    // It goes at once when the tab lands (no fade): the tile takes its place in the same frame.
    el().key("pin-slot").grow(1.0).min_w(drag::PIN_CELL).padding(3.0).transition(Transition::none()).child(slot)
}

/// Horizontal position of the lifted tab card (window points): tracks the pointer freely out
/// of the sidebar instead of locking to a vertical rail, clamped only at the window's left edge.
pub(crate) fn lifted_left(x: f32, grab_x: f32, card_w: f32, pinned: bool, from_tile: bool) -> f32 {
    let gx = if pinned == from_tile { grab_x.clamp(0.0, card_w) } else { card_w / 2.0 };
    (x - gx).max(6.0)
}

/// True when the pointer has reached the sidebar's right boundary to pull a tab out toward the
/// page. Only activates near or past the boundary so normal horizontal drift during a sidebar
/// reorder never hides the reorder line or swaps into the split pill.
#[cfg(test)]
pub(crate) fn is_pulling_out(d: drag::Drag, edge_x: f32) -> bool {
    let Some([x, _]) = d.at else { return false };
    if matches!(d.over, Some(Spot::Space(_))) {
        return false;
    }
    x >= edge_x - PULL_OUT_MARGIN
}

pub(crate) fn is_pulling_out_for(s: &State, d: drag::Drag) -> bool {
    let Some([x, _]) = d.at else { return false };
    if matches!(d.over, Some(Spot::Space(_))) {
        return false;
    }
    pointer_at_sidebar_edge(s, x)
}

/// Effective horizontal grab offset within a full-width row card: converts a `split_row` half's
/// local grab offset into full-row coordinates so lifting either half of a split row keeps the
/// card aligned with the sidebar instead of jumping sideways over the page.
fn row_grab_x(s: &State, tab: TabId, grab_x: f32, card_w: f32) -> f32 {
    let sp = s.b.current();
    if let Some(split) = sp.split_of(tab)
        && !sp.pinned.contains(&split.a)
        && !sp.pinned.contains(&split.b)
    {
        // `split_row` has 2pt outer padding, two equal halves, a 1pt divider, and 2pt gaps.
        let half_w = ((card_w - 9.0) / 2.0).max(1.0);
        let local = grab_x.clamp(0.0, half_w);
        let offset = if tab == split.b { 2.0 + half_w + 5.0 } else { 2.0 };
        return (offset + local).clamp(0.0, card_w);
    }
    grab_x.clamp(0.0, card_w)
}

/// True when `tab` is drawn inside the pins grid (either pinned itself, or the unpinned partner
/// of a pinned tab in a mixed pin pair).
fn in_pins_grid(sp: &lointain_core::Space, tab: TabId) -> bool {
    sp.pinned.contains(&tab) || sp.split_of(tab).is_some_and(|x| sp.pinned.contains(&x.a) || sp.pinned.contains(&x.b))
}

/// Shared horizontal placement for `lifted` and `lifted_crosses_sidebar` so overlay activation
/// and card rendering always agree.
fn lifted_card_left(s: &State, d: drag::Drag, x: f32, card_w: f32, pinned: bool, from_tile: bool, pulling_out: bool) -> f32 {
    if pulling_out {
        return x - card_w / 2.0;
    }
    // Unpinning a pin tile (or pulling either half of a mixed pin pair) into today's list snaps
    // the full-width row card flush with `row_slot` at x=10 so it never overhangs the page.
    if from_tile && !pinned && matches!(d.over, Some(Spot::Gap { pinned: false, .. })) {
        return 10.0;
    }
    let gx = if !pinned && !from_tile { row_grab_x(s, d.tab, d.grab[0], card_w) } else { d.grab[0] };
    let left = lifted_left(x, gx, card_w, pinned, from_tile);
    // Absorb minor sideways trackpad drift (<= 20pt) during a vertical today-list reorder so the
    // card stays flush with its open slot and does not trigger the native overlay prematurely.
    if !pinned && matches!(d.over, Some(Spot::Gap { pinned: false, .. })) && (left - 10.0).abs() <= 20.0 {
        return 10.0;
    }
    left
}

/// True when the lifted card's right edge reaches or crosses the sidebar boundary (so it would
/// clip behind the native CEF page window unless drawn in the click-through drag overlay).
pub(crate) fn lifted_crosses_sidebar(s: &State, d: drag::Drag) -> bool {
    let edge = sidebar_edge(s);
    if is_pulling_out_for(s, d) {
        return true;
    }
    if matches!(d.over, Some(Spot::Space(_))) {
        return false;
    }
    let Some([x, _]) = d.at else { return false };
    let from_tile = in_pins_grid(s.b.current(), d.tab);
    let pinned = match d.over {
        Some(Spot::Gap { pinned, .. }) => pinned,
        _ => from_tile,
    };
    let card_w = if pinned { 54.0 } else { s.theme.layout.sidebar_width - 20.0 };
    let left = lifted_card_left(s, d, x, card_w, pinned, from_tile, false);
    if sidebar_on_right(s) {
        left < edge + 2.0
    } else {
        left + card_w > edge - 2.0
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

/// The lifted tab, drawn in the click-through drag overlay above live pages (or at root headlessly)
/// while it is dragged so it moves freely out of the sidebar toward the page. Once the page's drop
/// preview takes over (`drop_preview.is_some()`), it hands off instantaneously to the drop zone.
fn lifted(s: &State, l: &Look, live_at: Option<[f32; 2]>) -> Option<El> {
    let d = s.drag?;
    // Hand off cleanly to the page's directional drop preview once it is active.
    if s.drop_preview.is_some() {
        return None;
    }
    let [x, y] = live_at.or(d.at)?;
    let t = s.b.tab(d.tab)?;
    let w = s.theme.layout.sidebar_width;
    let (win_w, win_h) = window_bounds(s);
    let from_tile = in_pins_grid(s.b.current(), d.tab);
    let d_live = drag::Drag { at: Some([x, y]), ..d };
    let pulling_out = is_pulling_out_for(s, d_live);
    let already_open = pulling_out && !crate::split::can_accept(s, d.tab);
    // The card takes the shape of where it would land: a pin tile over the pins (or the pin
    // zone), a row over the list, a compact split badge when pulling across the sidebar edge,
    // and its own shape elsewhere.
    let pinned = match d.over {
        Some(Spot::Gap { pinned, .. }) => pinned,
        _ => from_tile,
    };
    let card = |h: f32| {
        row()
            .key("lifted")
            .inert()
            // Every move lands at once: on the layout spring the card trailed the hand by ~50 pt.
            .instant_changes()
            // Gone the frame the tab lands, with no fade over the place it took.
            .transition(Transition::none())
            .h(h)
            .radius(s.theme.radius.control + 1.0)
            .fill(l.surface)
            .edge((
                1.5,
                if already_open {
                    l.line
                } else {
                    slot_color(l).alpha(0.85)
                },
            ))
            .shadow(0.0, 18.0, Color::BLACK.alpha(0.26))
    };
    // Over a space chip, shrink to a compact icon floating cleanly ABOVE the chip so the
    // "Move to <Space>" label directly under the pointer stays 100% legible.
    if matches!(d.over, Some(Spot::Space(_))) {
        let sq = 30.0;
        let chip = card(sq).w(sq).center().child(favicon(s, l, d.tab, 16.0));
        let left = (x - sq / 2.0).clamp(10.0, (w - 10.0 - sq).max(10.0));
        let top = (y - sq - 18.0).clamp(6.0, (win_h - sq - 6.0).max(6.0));
        return Some(chip.pin(Some(left), Some(top), None, None));
    }
    // Over an empty space's "Drop here to pin" zone, tuck the compact pin token at the zone's
    // right edge at hand height so "Drop here to pin" in the centre and "New tab" below both stay
    // 100% legible.
    if d.over == Some(Spot::Gap { pinned: true, gap: 0 }) && s.b.current().pinned.is_empty() {
        let sq = 32.0;
        let chip = card(sq).w(sq).center().child(favicon(s, l, d.tab, 18.0));
        let left = (w - 16.0 - sq).clamp(10.0, (w - 10.0 - sq).max(10.0));
        let top = (y - sq / 2.0).clamp(6.0, (win_h - sq - 6.0).max(6.0));
        return Some(chip.pin(Some(left), Some(top), None, None));
    }
    let (h, card_w, el) = if already_open {
        let h = 48.0;
        let cw = 256.0;
        (
            h,
            cw,
            card(h)
                .w(cw)
                .px(10.0)
                .gap(9.0)
                .center_y()
                .child(favicon(s, l, d.tab, 16.0))
                .child(
                    col()
                        .gap(1.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .child(text(t.label()).font(l.strong()).color(l.ink).truncate())
                        .child(text("Already on screen · drag another tab").font(l.font(11.0, 500.0)).color(l.muted).truncate()),
                ),
        )
    } else if pulling_out {
        let h = PULL_OUT_CARD_H;
        let cw = PULL_OUT_CARD_W;
        let split_chip = row()
            .size(22.0, 22.0)
            .center()
            .radius(6.0)
            .fill(l.space.alpha(if l.dark { 0.24 } else { 0.15 }))
            .child(icon(&icons::SPLIT, 13.0).color(l.space));
        (
            h,
            cw,
            card(h)
                .w(cw)
                .pl(10.0)
                .pr(8.0)
                .gap(8.0)
                .center_y()
                .child(favicon(s, l, d.tab, 16.0))
                .child(text(t.label()).font(l.strong()).color(l.ink).truncate().grow(1.0))
                .child(split_chip),
        )
    } else if pinned {
        let h = 42.0;
        let cw = 54.0;
        (h, cw, card(h).w(cw).center().child(favicon(s, l, d.tab, 20.0)))
    } else {
        let h = s.theme.layout.row_height;
        // Match the sidebar's content width (w - 20) so the lifted card fits its open row slot
        // edge-to-edge.
        let cw = w - 20.0;
        (
            h,
            cw,
            card(h)
                .w(cw)
                .pl(10.0)
                .pr(12.0)
                .gap(10.0)
                .center_y()
                .child(favicon(s, l, d.tab, 16.0))
                .child(text(t.label()).font(l.strong()).color(l.ink).truncate().grow(1.0)),
        )
    };
    let raw_left = lifted_card_left(s, d_live, x, card_w, pinned, from_tile, pulling_out);
    let left = raw_left.clamp(6.0, (win_w - card_w - 6.0).max(6.0));
    let gy = if !pulling_out && pinned == from_tile { d.grab[1].clamp(0.0, h) } else { h / 2.0 };
    let top = (y - gy).clamp(6.0, (win_h - h - 6.0).max(6.0));
    Some(el.pin(Some(left), Some(top), None, None))
}

/// A split with a pinned tab: one wide tile, its two tabs side by side as on screen.
fn pin_pair(s: &State, l: &Look, sp: lointain_core::Split, active: Option<TabId>) -> El {
    let on = active.is_some_and(|a| sp.has(a));
    let pair = row()
        .key(format!("split-{}-{}", sp.a.0, sp.b.0))
        .role("group")
        .label("Split view")
        .h(42.0)
        .w_full()
        .padding(2.0)
        .gap(2.0)
        .center_y()
        .radius(s.theme.radius.control + 1.0)
        .fill(l.wash(0.06))
        .edge(if on { (1.0, l.space.alpha(0.45)) } else { (1.0, l.line) })
        .child(pin_tile(s, l, sp.a, active == Some(sp.a), true))
        .child(el().w(1.0).h(20.0).fill(l.line))
        .child(pin_tile(s, l, sp.b, active == Some(sp.b), true));
    // One grid cell, as wide as a pinned tab's, so the pins' drop places stay where they are.
    el().key(format!("pin-cell-{}", sp.a.0)).grow(1.0).min_w(drag::PIN_CELL).padding(3.0).child(pair)
}

fn spaces_bar(s: &State, l: &Look) -> El {
    let mut r = row().key("spaces").w_full().h(32.0).gap(6.0).px(4.0).center_y();
    // The other spaces keep their own colours, even under the private night look.
    // Built only then: a Look clones the theme, and this runs on every frame.
    let night;
    let theirs = if s.b.in_private() && crate::private::is_night(s) {
        night = Look::new(&s.theme, s.theme.space_color(0));
        &night
    } else {
        l
    };
    // Only expand other spaces into drop chips when a tab can actually move to them (not in
    // private browsing, where keeping the normal dot bar prevents the footer from reflowing).
    if s.chips || (s.drag.is_some() && !s.b.in_private()) {
        if s.drag.is_none() {
            // Kept after a drop on a chip, so the pointer is not suddenly on another space's dot:
            // they go back to dots when the pointer leaves the row, and a press follows the tab.
            r = r.on_hover_change(|s: &mut State, inside: bool, tx: &mut Tx| {
                if !inside && s.chips {
                    s.chips = false;
                    tx.animated();
                }
            });
        }
        // While a tab is held, every other space becomes a named chip sharing the row (the
        // buttons step aside): a big target, and it says where a drop goes.
        r = r.transition(Transition::none()).instant_changes();
        for sp in &s.b.spaces {
            let id: SpaceId = sp.id;
            let c = theirs.space_of(sp);
            if sp.private != s.b.in_private() && id != s.b.active_space {
                // No tab crosses the private line: normal spaces never appear as drop chips in
                // private browsing, and the private space never appears in a normal space.
                continue;
            }
            if id == s.b.active_space {
                r = r.child(row().key(format!("space-{}", id.0)).size(20.0, 26.0).center().child(el().size(10.0, 10.0).radius(5.0).fill(c)));
                continue;
            }
            let over = s.drag.is_some_and(|d| d.over == Some(Spot::Space(id)));
            let chip = row()
                .key(format!("space-{}", id.0))
                .role("button")
                .label(if s.drag.is_some() { format!("Move to {}", sp.name) } else { format!("Space {}", sp.name) })
                .cursor(hand(s, Cursor::Pointer))
                .on_press(move |s: &mut State| {
                    s.chips = false;
                    s.switch_space(id)
                })
                .h(26.0)
                .grow(if over { 2.0 } else { 1.0 })
                .min_w(0.0)
                .px(9.0)
                .gap(6.0)
                .center_y()
                .radius(13.0)
                .border(1.5, if over { c } else { c.alpha(0.55) })
                .fill(c.alpha(if over { 0.28 } else { 0.10 }))
                .child(el().size(7.0, 7.0).radius(3.5).fill(c))
                .child(
                    text(if over { format!("Move to {}", sp.name) } else { sp.name.clone() })
                        .font(l.font(12.0, if over { 650.0 } else { 550.0 }))
                        .color(if over { l.ink } else { l.ink.alpha(0.8) })
                        .truncate()
                        .min_w(0.0),
                );
            r = r.child(drag::target(s, chip, move |s, t| s.b.tab(t).is_some_and(|t| t.space != id) && !s.b.is_private(t), move |_, _, _| Some(Spot::Space(id))));
        }
        return r;
    }
    r = r.transition(Transition::none()).instant_changes();
    for sp in &s.b.spaces {
        let id: SpaceId = sp.id;
        let c = theirs.space_of(sp);
        let current = id == s.b.active_space;
        let dot = row()
            .key(format!("space-{}", id.0))
            .role("button")
            .label(if sp.private { "Private browsing".to_string() } else { format!("Space {}", sp.name) })
            .size(26.0, 26.0)
            .center()
            .radius(13.0)
            .cursor(Cursor::Pointer)
            .hover_fill(l.wash(0.08))
            .on_press(move |s: &mut State| s.switch_space(id))
            .child(if sp.private {
                crate::private::dot(l, current)
            } else if current {
                let ring = if l.dark { c.alpha(0.0) } else { crate::look::mix_oklab(c, l.ink, 0.34) };
                el().size(12.0, 12.0).radius(6.0).fill(c).border(1.0, ring).shadow(0.0, 8.0, c.alpha(0.7))
            } else {
                let ring = if l.dark { c.alpha(0.8) } else { crate::look::mix_oklab(c, l.ink, 0.34) };
                el().size(10.0, 10.0).radius(5.0).fill(c.alpha(if l.dark { 0.0 } else { 0.45 })).border(1.5, ring)
            });
        r = r.child(dot);
    }
    let mut palette = icon_button(l, &icons::PALETTE, "Colour and transparency", true, |s, tx| s.run(lointain_core::commands::Action::Appearance, tx)).key("appearance-button");
    if s.appearance_open {
        palette = palette.fill(if l.dark { l.ink.alpha(0.14) } else { l.surface.alpha(0.85) }).shade(l.shadow_tab);
    }
    let mut gear = icon_button(l, &icons::SETTINGS, "Settings", true, |s, tx| s.run(lointain_core::commands::Action::Settings, tx)).key("settings-button");
    if s.settings_active() {
        gear = gear.fill(if l.dark { l.ink.alpha(0.14) } else { l.surface.alpha(0.85) }).shade(l.shadow_tab);
    }
    r.child(icon_button(l, &icons::PLUS, "New space", true, |s, tx| s.run(lointain_core::commands::Action::NewSpace, tx)))
        .child(spacer())
        .child(palette)
        .child(gear)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifted_card_moves_freely_out_of_sidebar() {
        // Grabbed at x = 80 inside a 236pt row; dragging to x = 250 moves left to 170 (crossing
        // out of the 252pt sidebar instead of locking to 10.0).
        let left = lifted_left(250.0, 80.0, 236.0, false, false);
        assert_eq!(left, 170.0);
        // Clamped only at the window's left edge.
        assert_eq!(lifted_left(10.0, 80.0, 236.0, false, false), 6.0);
        // Normal rightward drift inside the sidebar (x = 190 vs edge 252) stays in reorder mode;
        // pull-out mode activates only near or past the sidebar's right edge.
        let drifted = drag::Drag { tab: TabId(1), over: Some(Spot::Gap { pinned: false, gap: 0 }), last: None, at: Some([190.0, 220.0]), grab: [60.0, 17.0] };
        assert!(!is_pulling_out(drifted, 252.0));
        let at_edge = drag::Drag { at: Some([244.0, 220.0]), ..drifted };
        assert!(is_pulling_out(at_edge, 252.0));
    }

    #[test]
    fn lifted_crosses_sidebar_activates_overlay_before_cef_clip() {
        let s = State::demo();
        let tab = s.b.current().tabs[0];
        // Centered vertical reorder: card spans [10..242], strictly inside 252pt sidebar.
        let vertical = drag::Drag { tab, over: Some(Spot::Gap { pinned: false, gap: 0 }), last: None, at: Some([126.0, 220.0]), grab: [116.0, 17.0] };
        assert!(!lifted_crosses_sidebar(&s, vertical));
        // Grabbed near left edge (grab_x=20) and moved to x=180: card spans [160..392], crossing
        // the 252pt sidebar edge even though pointer x=180 < 244 (PULL_OUT_MARGIN).
        let wide_drift = drag::Drag { at: Some([180.0, 220.0]), grab: [20.0, 17.0], ..vertical };
        assert!(lifted_crosses_sidebar(&s, wide_drift));
    }
}
